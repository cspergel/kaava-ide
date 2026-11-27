//! Gate E5, second half (Phase 1 plan, Task 13): the real `kaava-supervisor`, on a scratch state
//! folder, under the agents load (8 claude-like sessions and a flood, plus 4 shells that write a
//! burst every few seconds, so that saves are frequent), is ended by `TerminateProcess` (on this
//! test's own child handle) at a random moment, 40 times. After each kill:
//! - `PRAGMA integrity_check` is ok;
//! - every saved screen is one the supervisor was committing: its bytes' hash is one the test-only
//!   commit log named for that session (`KAAVA_TEST_COMMITS=1`: ids and hashes only);
//! - no session's row disagrees with its screen: its `last_saved_offset` is the screen's offset
//!   (one transaction writes both), and the screen opens (its seal covers the record's columns).
//!
//! Then the supervisor starts again on the same folder (it settles the killed run's sessions as
//! lost) and the next round runs. Ignored by default (about 20 minutes): run it by name,
//! `cargo test -p kaava-supervisor --test state_supervisor_kill -- --ignored --nocapture`.
mod common;

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use common::{Client, Frame, Proc, process_tree};
use kaava_ipc::{ClientMsg, Endpoint, Program, ServerMsg, endpoint};
use kaava_supervisor::state::{Db, snapshots, system_clock};

const EXE: &str = env!("CARGO_BIN_EXE_kaava-supervisor");
const LOADGEN: &str = env!("CARGO_BIN_EXE_kaava-loadgen");
const ROUNDS: usize = 40;
const START: Duration = Duration::from_secs(15);

fn stop(state: &Path) {
    let _ = Command::new(EXE).arg("stop").env("KAAVA_STATE_DIR", state).env("KAAVA_TEST", "1").stdin(Stdio::null()).output();
}

/// Never leave a supervisor behind, even when an assertion fails.
struct StopOnDrop(PathBuf);
impl Drop for StopOnDrop {
    fn drop(&mut self) {
        stop(&self.0);
    }
}

/// A supervisor of its own on `state`, its stderr (the commit log among it) appended to
/// `supervisor.log` there.
fn start(state: &Path) -> (Child, Endpoint) {
    let log = std::fs::OpenOptions::new().create(true).append(true).open(state.join("supervisor.log")).unwrap();
    let mut child = Command::new(EXE)
        .arg("run")
        .env("KAAVA_STATE_DIR", state)
        .env("KAAVA_TEST", "1")
        .env("KAAVA_TEST_COMMITS", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(log)
        .spawn()
        .unwrap();
    let deadline = Instant::now() + START;
    loop {
        if let Some(ep) = endpoint::read_live(state)
            && ep.pid == child.id()
        {
            return (child, ep);
        }
        assert!(child.try_wait().unwrap().is_none(), "the supervisor exited at start");
        assert!(Instant::now() < deadline, "no endpoint within {START:?}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

async fn connect(ep: &Endpoint) -> Client {
    let mut c = Client::connect_raw(ep.port).await;
    c.send(&ClientMsg::Hello { token: ep.token.clone(), role: None }).await;
    match c.next().await {
        Frame::Msg(ServerMsg::Welcome { .. }) => c,
        other => panic!("expected welcome, got {other:?}"),
    }
}

/// Ends what is left of the supervisor's process tree (its sessions' consoles and programs), by
/// pid, while its handle keeps the pid from being reused.
fn end_leftovers(tree: &[Proc]) {
    use windows_sys::Win32::{
        Foundation::CloseHandle,
        System::Threading::{OpenProcess, PROCESS_TERMINATE, TerminateProcess},
    };
    for p in tree {
        if !p.exited_within(Duration::from_secs(10)) {
            // SAFETY: a handle opened and closed here, to a process this test started.
            unsafe {
                let h = OpenProcess(PROCESS_TERMINATE, 0, p.pid);
                if !h.is_null() {
                    TerminateProcess(h, 1);
                    CloseHandle(h);
                }
            }
        }
    }
}

/// The agents load, and the burst shells: what each of the 13 shells runs.
fn load_commands() -> Vec<String> {
    let mut v: Vec<String> = (1..=8).map(|seed| format!("& '{LOADGEN}' claude-like 3600 --seed {seed}\r")).collect();
    v.push(format!("& '{LOADGEN}' flood 3600 --seed 9\r"));
    for seed in 10..14 {
        v.push(format!("while ($true) {{ & '{LOADGEN}' flood 1 --kibps 256 --seed {seed}; Start-Sleep -Milliseconds 2500 }}\r"));
    }
    v
}

/// The hashes the commit log named for each session, from `supervisor.log`.
fn committed(state: &Path) -> HashMap<String, HashSet<String>> {
    let log = std::fs::read_to_string(state.join("supervisor.log")).unwrap_or_default();
    let mut out: HashMap<String, HashSet<String>> = HashMap::new();
    for line in log.lines() {
        let Some(rest) = line.strip_prefix("test: committing screen ") else { continue };
        let mut parts = rest.split(' ');
        if let (Some(uuid), Some(hash), None) = (parts.next(), parts.next(), parts.next()) {
            out.entry(uuid.to_owned()).or_default().insert(hash.to_owned());
        }
    }
    out
}

/// After a kill: the file is sound, and every saved screen is a committed one whose session row
/// agrees with it. Returns how many screens were checked.
fn check(state: &Path, round: usize) -> usize {
    let logged = committed(state);
    let (mut db, _) = Db::open(state, system_clock()).unwrap_or_else(|e| panic!("round {round}: the state does not open: {e:#}"));
    let integrity: Vec<String> = db.conn().prepare("PRAGMA integrity_check").unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
    assert_eq!(integrity, ["ok"], "round {round}: the file is damaged");
    let rows: Vec<(String, i64, Option<i64>, Vec<u8>)> = {
        let mut stmt = db.conn().prepare("SELECT s.session_uuid, s.stream_offset, x.last_saved_offset, s.data FROM snapshots s LEFT JOIN sessions x ON x.uuid = s.session_uuid").unwrap();
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).unwrap().map(Result::unwrap).collect()
    };
    for (uuid, offset, saved_offset, data) in &rows {
        let hash = format!("{:016x}", snapshots::record_hash(data));
        assert!(logged.get(uuid).is_some_and(|h| h.contains(&hash)), "round {round}: session {uuid}'s screen ({hash}) is not one the supervisor committed");
        assert_eq!(Some(*offset), *saved_offset, "round {round}: session {uuid}'s row disagrees with its screen");
        let loaded = snapshots::load(&mut db, uuid).unwrap_or_else(|e| panic!("round {round}: session {uuid}'s screen does not open: {e:?}"));
        assert!(loaded.is_some_and(|s| s.stream_offset as i64 == *offset), "round {round}: session {uuid}'s screen");
    }
    rows.len()
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "about 20 minutes: gate E5's 40 kills of the real supervisor, run by name"]
async fn killed_forty_times_under_the_agents_load_every_saved_screen_is_a_committed_one() {
    let state = tempfile::tempdir().unwrap();
    let _guard = StopOnDrop(state.path().to_path_buf());
    let mut x = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos() as u64 | 1;
    let mut random = move || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };
    let (mut checked, mut rounds_with_screens, mut new_screens) = (0, 0, 0);
    let mut seen: HashSet<String> = HashSet::new();
    for round in 0..ROUNDS {
        let (mut child, ep) = start(state.path());
        let mut c = connect(&ep).await;
        for cmd in load_commands() {
            c.send(&ClientMsg::Spawn { program: Program::Shell, cwd: None, cols: 160, rows: 45, profile: None }).await;
            let ServerMsg::Spawned { session } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
            c.input(session.session_id, &cmd).await;
        }
        // Killed at a random moment from 2 to 40 s in: before the first periodic save of the
        // claude-like sessions (30 s) and after it, among the bursts' saves (one every few seconds).
        let at = Duration::from_millis(2_000 + random() % 38_000);
        tokio::time::sleep(at).await;
        let tree = process_tree(child.id());
        child.kill().unwrap();
        child.wait().unwrap();
        end_leftovers(&tree);
        drop(c);
        let n = check(state.path(), round);
        let logged = committed(state.path());
        let fresh = logged.values().flatten().filter(|h| seen.insert((*h).clone())).count();
        println!("round {round}: killed at {:.1} s; {n} screens checked; {fresh} new commits logged", at.as_secs_f64());
        checked += n;
        new_screens += fresh;
        rounds_with_screens += usize::from(n > 0);
    }
    println!("{ROUNDS} kills: {checked} screens checked in all, {new_screens} commits logged");
    assert!(rounds_with_screens >= ROUNDS / 2, "too few rounds had saved screens to check: {rounds_with_screens}");
    assert!(new_screens >= ROUNDS, "too few saves happened: {new_screens}");
}
