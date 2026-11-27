//! Approve and the review marks (the review cards plan, Task 5; RV2, RV6):
//! - in process: Approve on a real session (a shell tab in a scratch repository, so no transcript:
//!   the window from spawn) writes one row with the worktree's `HEAD`, runs no git (git.rs's spawn
//!   counter), and the mark survives a relaunch of the store;
//! - end to end: the real supervisor with the fake Claude (no real Claude): a never-approved tab is
//!   unreviewed, Approve makes it reviewed, a new turn makes it unreviewed again from that turn,
//!   and after a relaunch the last Approve is still there.
mod common;
mod scratch_git;

use std::{
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::Arc,
    time::{Duration, Instant},
};

use common::{Client, Frame};
use kaava_ipc::{ClientMsg, Endpoint, FEATURE_REVIEW, LinkState, Program, ServerMsg, SessionId, endpoint};
use kaava_supervisor::{
    git,
    pty::SpawnSpec,
    review::{self, marks},
    session::SessionManager,
    state::Store,
};
use scratch_git::Repo;

const AT: u64 = 1_764_166_200_000;

/// git.rs's spawn counter is the process's: the tests that read it, or run git through git.rs,
/// take turns.
static GIT: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn wait(limit: Duration, mut done: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + limit;
    while Instant::now() < end {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    done()
}

#[test]
fn approve_writes_one_row_runs_no_git_and_survives_a_relaunch() {
    let _git = GIT.lock().unwrap_or_else(|e| e.into_inner());
    let repo = Repo::new(&[("a.rs", b"fn a() {}\n")]);
    repo.write("b.rs", b"x\n");
    repo.commit("second");
    let head = repo.head();
    let dir = tempfile::tempdir().unwrap();
    common::bundled_conpty();
    let store = Arc::new(Store::open(dir.path()).unwrap());
    let m = SessionManager::new(1 << 20).with_store(Arc::clone(&store)).unwrap();
    let spec = SpawnSpec { program: "cmd.exe".into(), args: vec!["/c".into(), "ping -n 30 127.0.0.1 >nul".into()], cwd: repo.path.clone(), cols: 80, rows: 24, env: None, restored: None };
    let info = m.spawn(Program::Shell, spec).unwrap();
    let (id, key) = (info.session_id, info.key.clone().unwrap());
    let hub = marks::Hub::default();
    let spawns = git::spawns();
    let (reply, mark) = review::approve(&m, &hub, id, AT).unwrap();
    assert_eq!(reply, ServerMsg::Reviewed { session_id: id, at: AT });
    assert_eq!(mark, marks::Mark { reviewed_at: Some(AT), unreviewed_since: None });
    assert_eq!(git::spawns(), spawns, "Approve ran git");
    let rows = |store: &Store| {
        let k = key.clone();
        store.exec(move |db| Ok(db.conn().query_row("SELECT count(*) FROM reviews WHERE session_uuid = ?1", [k], |r| r.get::<_, u32>(0))?)).unwrap()
    };
    assert_eq!(rows(&store), 1, "one Approve, one row");
    let k = key.clone();
    let cp = store.exec(move |db| marks::latest(db, &k)).unwrap().expect("a checkpoint");
    assert_eq!(cp, marks::Checkpoint { conversation_id: None, transcript_offset: None, head: Some(head.clone()), at: AT }, "no transcript: the window from spawn");
    assert_eq!(hub.checkpoint(id), Some(cp.clone()), "the hub keeps the checkpoint for the Spy's changes");
    // A second Approve moves the window: a second row, the latest.
    review::approve(&m, &hub, id, AT + 1000).unwrap();
    assert_eq!(rows(&store), 2);
    m.kill_all();
    assert!(wait(Duration::from_secs(10), || m.list().iter().all(|s| !s.alive)));
    drop(m);
    drop(store);
    // A relaunch: the mark is a plain row, still there.
    let store = Store::open(dir.path()).unwrap();
    let k = key.clone();
    let cp = store.exec(move |db| marks::latest(db, &k)).unwrap().expect("kept across a relaunch");
    assert_eq!((cp.at, cp.head.as_deref()), (AT + 1000, Some(head.as_str())));
    let all = store.exec(marks::latest_all).unwrap();
    assert_eq!(all.get(&key).map(|c| c.at), Some(AT + 1000));
}

/// The review of a real session (Task 3), in process: before any Approve there is no base (a shell
/// tab records no `HEAD` at spawn) and git is not asked; after it, the base is the checkpoint's;
/// an untracked file no edit call named is listed, never claimed; a commit since is seen (the
/// cache is keyed on `HEAD`), and the same state again is the cached review.
#[test]
fn a_review_of_a_real_session_follows_its_repository() {
    let _git = GIT.lock().unwrap_or_else(|e| e.into_inner());
    use kaava_ipc::review::{BaseKind, ChangesUnknown, Missing};
    let repo = Repo::new(&[("a.rs", b"fn a() {}\n")]);
    let dir = tempfile::tempdir().unwrap();
    common::bundled_conpty();
    let store = Arc::new(Store::open(dir.path()).unwrap());
    let m = SessionManager::new(1 << 20).with_store(Arc::clone(&store)).unwrap();
    let spec = SpawnSpec { program: "cmd.exe".into(), args: vec!["/c".into(), "ping -n 30 127.0.0.1 >nul".into()], cwd: repo.path.clone(), cols: 80, rows: 24, env: None, restored: None };
    let id = m.spawn(Program::Shell, spec).unwrap().session_id;
    let hub = marks::Hub::default();
    let none = review::sources::NoTouches;
    let r = review::review(&m, &hub, &none, id, AT).unwrap();
    assert_eq!((r.asked.missing, r.changes.unknown, r.window.base_kind), (Some(Missing::NotLinked), Some(ChangesUnknown::NoBase), None));
    review::approve(&m, &hub, id, AT).unwrap();
    repo.write("stray.txt", b"12345");
    let r = review::review(&m, &hub, &none, id, AT + 1).unwrap();
    assert_eq!((r.window.base.as_deref(), r.window.base_kind), (Some(repo.head().as_str()), Some(BaseKind::Checkpoint)));
    assert_eq!(r.changes.untracked.iter().map(|u| (u.path.as_str(), u.bytes)).collect::<Vec<_>>(), [("stray.txt", Some(5))]);
    assert!(r.changes.edited.is_empty(), "no edit call named it");
    assert_eq!(r.changes.commits, Some(0));
    repo.commit("the stray file, committed");
    let r = review::review(&m, &hub, &none, id, AT + 2).unwrap();
    assert_eq!(r.changes.commits, Some(1), "a commit since: the cache was not invalidated");
    assert_eq!(r.changes.also.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["stray.txt"]);
    let spawns = git::spawns();
    let again = review::review(&m, &hub, &none, id, AT + 3).unwrap();
    assert_eq!((again, git::spawns()), (r, spawns), "nothing changed: the cached review, no git");
    // The radar's index names a new file as this session's: claimed, as new, with who else
    // edited it; another session's entry in the index is not this one's.
    struct Index(SessionId, String);
    impl review::sources::Touches for Index {
        fn touched_files(&self, s: SessionId) -> Vec<kaava_ipc::TouchedFile> {
            if s != self.0 {
                return Vec::new();
            }
            vec![kaava_ipc::TouchedFile { path: self.1.clone(), at: AT + 4, edits: 2, dirty: Some(true), also_by: vec![s + 7], also_elsewhere: vec![] }]
        }
    }
    repo.write("mine.rs", b"fn mine() {}\n");
    let index = Index(id, repo.path.join("mine.rs").to_string_lossy().into_owned());
    let r = review::review(&m, &hub, &index, id, AT + 5).unwrap();
    let mine = r.changes.edited.iter().find(|f| f.path == "mine.rs").expect("the index's file is this session's");
    assert!(mine.new && mine.also_by == [id + 7]);
    let other = Index(id + 1, index.1.clone());
    let r = review::review(&m, &hub, &other, id, AT + 6).unwrap();
    assert!(r.changes.edited.is_empty() && r.changes.untracked.iter().any(|u| u.path == "mine.rs"), "another session's touches claimed");
    // The Spy plan's Task 11: a test run this session made in the window is its review's check
    // (a cached review is built again for it); another session's is not.
    assert!(r.checks.is_empty(), "no run seen: none");
    use kaava_supervisor::checks::{Kind, Outcome, Run};
    let run = |call: &str, at: u64, state| Run {
        call: call.into(),
        kind: Kind::Tests,
        runner: "cargo test".into(),
        command: "cargo test".into(),
        cwd: Some(repo.path.to_string_lossy().into_owned()),
        started: Some(at),
        ended: Some(at + 1),
        outcome: Outcome { state, passed: Some(2), failed: Some(1), total: None },
    };
    m.checks().record(id, &[run("t1", AT + 7, kaava_ipc::CheckState::Failed)]);
    m.checks().record(id + 1, &[run("t2", AT + 8, kaava_ipc::CheckState::Passed)]);
    let r = review::review(&m, &hub, &other, id, AT + 9).unwrap();
    assert_eq!(r.checks.iter().map(|c| (c.check.session_id, c.check.state, c.check.failed)).collect::<Vec<_>>(), [(id, kaava_ipc::CheckState::Failed, Some(1))]);
    assert!(r.risks.iter().any(|k| k.kind == kaava_ipc::review::RiskKind::ChecksFailed), "{:?}", r.risks);
    m.kill_all();
}

/// Approve on a session Kaava does not know, or with nothing saved, is refused (never a mark of
/// nothing).
#[test]
fn approve_needs_a_saved_session() {
    let dir = tempfile::tempdir().unwrap();
    common::bundled_conpty();
    let store = Arc::new(Store::open(dir.path()).unwrap());
    let m = SessionManager::new(1 << 20).with_store(store).unwrap();
    assert!(review::approve(&m, &marks::Hub::default(), 99, AT).is_err());
    let bare = SessionManager::new(1 << 20);
    let spec = SpawnSpec { program: "cmd.exe".into(), args: vec!["/c".into(), "ping -n 5 127.0.0.1 >nul".into()], cwd: std::env::temp_dir(), cols: 80, rows: 24, env: None, restored: None };
    let id = bare.spawn(Program::Shell, spec).unwrap().session_id;
    assert!(review::approve(&bare, &marks::Hub::default(), id, AT).is_err(), "no state database: nothing to mark");
    bare.kill_all();
    m.kill_all();
}

// ---- End to end, with the fake Claude ----

const EXE: &str = env!("CARGO_BIN_EXE_kaava-supervisor");
const FAKE: &str = env!("CARGO_BIN_EXE_kaava-test-fake-claude");
const START: Duration = Duration::from_secs(15);

struct World {
    _dir: tempfile::TempDir,
    state: PathBuf,
    claude: PathBuf,
    fake: PathBuf,
}

struct StopOnDrop(PathBuf);
impl Drop for StopOnDrop {
    fn drop(&mut self) {
        let _ = Command::new(EXE).arg("stop").env("KAAVA_STATE_DIR", &self.0).env("KAAVA_TEST", "1").stdin(Stdio::null()).output();
    }
}

impl World {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let (state, claude, bin) = (dir.path().join("state"), dir.path().join("claude"), dir.path().join("bin"));
        for d in [&state, &claude, &bin] {
            std::fs::create_dir_all(d).unwrap();
        }
        let fake = bin.join("claude.exe");
        std::fs::copy(FAKE, &fake).unwrap();
        std::fs::write(format!("{}.claude-dir", fake.display()), claude.to_string_lossy().as_bytes()).unwrap();
        World { _dir: dir, state, claude, fake }
    }

    fn start(&self) -> (Child, Endpoint) {
        let mut child = Command::new(EXE)
            .arg("run")
            .env("KAAVA_STATE_DIR", &self.state)
            .env("KAAVA_TEST", "1")
            .env("KAAVA_CLAUDE_PATH", &self.fake)
            .env("KAAVA_CLAUDE_CONFIG_DIR", &self.claude)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let deadline = Instant::now() + START;
        loop {
            if let Some(ep) = endpoint::read_live(&self.state)
                && ep.pid == child.id()
            {
                return (child, ep);
            }
            assert!(child.try_wait().unwrap().is_none(), "the supervisor exited at start");
            assert!(Instant::now() < deadline, "no endpoint within {START:?}");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn stop(&self, mut child: Child) {
        let out = Command::new(EXE).arg("stop").env("KAAVA_STATE_DIR", &self.state).env("KAAVA_TEST", "1").stdin(Stdio::null()).output().unwrap();
        assert!(out.status.success());
        let deadline = Instant::now() + START;
        while child.try_wait().unwrap().is_none() {
            assert!(Instant::now() < deadline, "the supervisor did not exit");
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

async fn connect(ep: &Endpoint) -> Client {
    let mut c = Client::connect_raw(ep.port).await;
    c.send(&ClientMsg::Hello { token: ep.token.clone(), role: None }).await;
    match c.next().await {
        Frame::Msg(ServerMsg::Welcome { features, .. }) => assert!(features.iter().any(|f| f == FEATURE_REVIEW), "{features:?}"),
        other => panic!("expected welcome, got {other:?}"),
    }
    c
}

/// The next mark of session `id` that `pred` accepts.
async fn mark(c: &mut Client, id: SessionId, pred: impl Fn(Option<u64>, Option<u64>) -> bool) -> (Option<u64>, Option<u64>) {
    let ServerMsg::ReviewMark { reviewed_at, unreviewed_since, .. } =
        c.expect(|m| matches!(m, ServerMsg::ReviewMark { session_id, reviewed_at, unreviewed_since } if *session_id == id && pred(*reviewed_at, *unreviewed_since))).await
    else {
        unreachable!()
    };
    (reviewed_at, unreviewed_since)
}

/// Types `line` into tab `id` and waits for the fake to say it was done (`ack`, after the last
/// match: `output_until`'s cursor).
async fn say(c: &mut Client, id: SessionId, line: &str, ack: &str) {
    c.input(id, &format!("{line}\r")).await;
    c.output_until(id, ack).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tab_is_unreviewed_then_reviewed_then_unreviewed_after_a_new_turn_and_kept_across_a_relaunch() {
    let w = World::new();
    let _stop = StopOnDrop(w.state.clone());
    let repo = Repo::new(&[("a.rs", b"fn a() {}\n")]);
    let work: &Path = &repo.path;
    let (child, ep) = w.start();
    let mut c = connect(&ep).await;
    c.send(&ClientMsg::LoadState { client: "desktop".into() }).await;
    // A connection per stream, so waiting on one never reads past another's message.
    let mut lw = connect(&ep).await;
    lw.send(&ClientMsg::WatchLinks).await;
    let mut sw = connect(&ep).await;
    sw.send(&ClientMsg::WatchSpy).await;
    c.send(&ClientMsg::Spawn { program: Program::Claude, cwd: Some(work.to_string_lossy().into_owned()), cols: 100, rows: 30, profile: None }).await;
    let ServerMsg::Spawned { session } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
    let id = session.session_id;
    // Its tab is saved, so the session (and its marks) come back after a relaunch.
    let tab = kaava_ipc::TabRecord { position: 0, session_key: session.key.clone().unwrap(), project: None };
    c.send(&ClientMsg::SaveLayout { client: "desktop".into(), tabs: vec![tab], layout: serde_json::json!({"preset": "focus"}) }).await;
    c.attach(id).await;
    c.output_until(id, "fake-claude ready ").await;
    let ServerMsg::Link { link: first, .. } = lw.expect(|m| matches!(m, ServerMsg::Link { session_id, link } if *session_id == id && link.state == LinkState::Linked)).await else { unreachable!() };
    say(&mut c, id, "prompt", "fake-claude now ").await;
    say(&mut c, id, "tool Edit src/a.rs", "fake-claude tool").await;
    say(&mut c, id, "result", "fake-claude result").await;
    // The Spy has read the turn (its state shows the tool count), so the transcript is there.
    sw.expect(|m| matches!(m, ServerMsg::Spy { session_id, spy } if *session_id == id && spy.lead.tools >= 1 && spy.lead.tool.is_none())).await;

    let mut r = connect(&ep).await;
    r.send(&ClientMsg::WatchReviews).await;
    let (reviewed, since) = mark(&mut r, id, |_, _| true).await;
    assert_eq!(reviewed, None, "never approved");
    assert!(since.is_some(), "a transcript no Approve covers is unreviewed");

    r.send(&ClientMsg::ReviewApprove { session_id: id, seen_to: None }).await;
    let ServerMsg::Reviewed { at, .. } = r.expect(|m| matches!(m, ServerMsg::Reviewed { session_id, .. } if *session_id == id)).await else { unreachable!() };
    assert_eq!(mark(&mut r, id, |a, _| a.is_some()).await, (Some(at), None), "Approve: reviewed, nothing after it");

    // A new turn: the Spy sees it, and the mark turns unreviewed from it.
    say(&mut c, id, "tool Bash cargo test", "fake-claude tool").await;
    say(&mut c, id, "result", "fake-claude result").await;
    let (reviewed, since) = mark(&mut r, id, |_, u| u.is_some()).await;
    assert_eq!(reviewed, Some(at));
    assert!(since.is_some_and(|s| s + 5_000 >= at), "the new turn's time, not the conversation's start: {since:?} vs {at}");

    // The card opens: its review covers the window since the Approve: no prompt in it, the base
    // the Approve's HEAD, the tab in its shared folder; nothing claimed (the fake's edit calls
    // name a file it never wrote).
    r.send(&ClientMsg::ReviewOpen { session_id: id }).await;
    let ServerMsg::Review { review, .. } = r.expect(|m| matches!(m, ServerMsg::Review { session_id, .. } if *session_id == id)).await else { unreachable!() };
    assert_eq!((review.window.from_at, review.window.base.as_deref()), (Some(at), Some(repo.head().as_str())));
    assert_eq!(review.window.base_kind, Some(kaava_ipc::review::BaseKind::Checkpoint));
    assert_eq!((review.asked.first.as_deref(), review.asked.missing), (None, None), "the prompt came before the Approve");
    assert_eq!(review.changes.place, kaava_ipc::review::Place::Shared);
    assert!(review.changes.edited.is_empty(), "{review:?}");
    // The Spy plan's Task 11 (this assertion said `checks.is_empty()` while checks were never
    // filled): the fake's `cargo test` after the Approve is this review's check, passed from its
    // exit (`is_error: false`), with no counts (its output prints no summary).
    let seen: Vec<_> = review.checks.iter().map(|c| (c.check.session_id, c.check.runner.as_str(), c.check.state, c.check.passed, c.edits_after)).collect();
    assert_eq!(seen, [(id, "cargo test", kaava_ipc::CheckState::Passed, None, 0)], "{review:?}");
    r.send(&ClientMsg::ReviewClose { session_id: id }).await;

    // A `/clear`: a new conversation in the tab. The old Approve covers nothing of it: the window
    // is the new conversation's, its base the tab's HEAD at spawn.
    say(&mut c, id, "clear", "fake-claude now ").await;
    lw.expect(|m| matches!(m, ServerMsg::Link { session_id, link } if *session_id == id && link.state == LinkState::Linked && link.conversation_id.is_some() && link.conversation_id != first.conversation_id)).await;
    say(&mut c, id, "prompt", "fake-claude now ").await;
    r.send(&ClientMsg::ReviewOpen { session_id: id }).await;
    let ServerMsg::Review { review, .. } = r.expect(|m| matches!(m, ServerMsg::Review { session_id, .. } if *session_id == id)).await else { unreachable!() };
    assert_eq!(review.window.base_kind, Some(kaava_ipc::review::BaseKind::Spawn), "the old conversation's checkpoint was used: {review:?}");
    assert_ne!(review.window.from_at, Some(at));
    assert_eq!(review.asked.first.as_deref(), Some("hello"), "the new conversation's prompt");
    r.send(&ClientMsg::ReviewClose { session_id: id }).await;

    for x in [r, sw, lw, c] {
        x.close().await;
    }
    w.stop(child);

    // A relaunch: the last Approve is still there (a plain row), and the turn after it still unreviewed.
    let (child, ep) = w.start();
    let mut c = connect(&ep).await;
    c.send(&ClientMsg::LoadState { client: "desktop".into() }).await;
    c.expect(|m| matches!(m, ServerMsg::State { .. })).await;
    c.send(&ClientMsg::WatchReviews).await;
    let ServerMsg::ReviewMark { reviewed_at, .. } = c.expect(|m| matches!(m, ServerMsg::ReviewMark { reviewed_at: Some(_), .. })).await else { unreachable!() };
    assert_eq!(reviewed_at, Some(at), "the mark was lost on relaunch");
    c.close().await;
    w.stop(child);
}
