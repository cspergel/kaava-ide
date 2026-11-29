//! The Claude link live (Phase 1 plan, Task 10, E11's e2e cases): the real supervisor runs the fake
//! Claude (`kaava-test-fake-claude`, no real Claude) in Claude tabs, with a scratch Claude folder
//! (`KAAVA_CLAUDE_CONFIG_DIR`), and a client that sent `watch_links` sees each tab linked to the
//! conversation in its own pid file. Read-only: the fake writes Claude's folder, the supervisor
//! never does.
mod common;

use std::{
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use common::{Client, Frame};
use common::guard::{self, StopOnDrop};
use kaava_ipc::{AgentLink, ClientMsg, Endpoint, FEATURE_AGENT_LINK, LinkState, Program, ServerMsg, SessionId, endpoint};

const EXE: &str = env!("CARGO_BIN_EXE_kaava-supervisor");
const FAKE: &str = env!("CARGO_BIN_EXE_kaava-test-fake-claude");
const START: Duration = Duration::from_secs(15);

/// A scratch world: a state folder, a Claude folder, and the fake copied beside its sidecar.
struct World {
    _dir: tempfile::TempDir,
    state: PathBuf,
    claude: PathBuf,
    fake: PathBuf,
}

impl World {
    fn new(sidecars: &[&str]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let (state, claude, bin) = (dir.path().join("state"), dir.path().join("claude"), dir.path().join("bin"));
        for d in [&state, &claude, &bin] {
            std::fs::create_dir_all(d).unwrap();
        }
        let fake = bin.join("claude.exe");
        std::fs::copy(FAKE, &fake).unwrap();
        std::fs::write(format!("{}.claude-dir", fake.display()), claude.to_string_lossy().as_bytes()).unwrap();
        for s in sidecars {
            std::fs::write(format!("{}.{s}", fake.display()), b"").unwrap();
        }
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
        guard::started(&self.state, child.id());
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

    /// The rows the supervisor wrote of `key`'s conversations, oldest first.
    fn link_rows(&self, key: &str) -> Vec<String> {
        let db = rusqlite::Connection::open(self.state.join("state.db")).unwrap();
        let mut stmt = db.prepare("SELECT conversation_id FROM agent_links WHERE session_uuid = ?1 ORDER BY seq").unwrap();
        stmt.query_map([key], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
    }
}

async fn connect(ep: &Endpoint) -> Client {
    let mut c = Client::connect_raw(ep.port).await;
    c.send(&ClientMsg::Hello { token: ep.token.clone(), role: None }).await;
    match c.next().await {
        Frame::Msg(ServerMsg::Welcome { features, .. }) => assert!(features.iter().any(|f| f == FEATURE_AGENT_LINK), "{features:?}"),
        other => panic!("expected welcome, got {other:?}"),
    }
    c
}

async fn spawn_claude(c: &mut Client, cwd: &Path) -> (SessionId, String) {
    c.send(&ClientMsg::Spawn { program: Program::Claude, cwd: Some(cwd.to_string_lossy().into_owned()), cols: 100, rows: 30, profile: None, command: None }).await;
    let ServerMsg::Spawned { session } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
    c.attach(session.session_id).await;
    (session.session_id, session.key.unwrap())
}

/// The conversation id the fake printed it registered.
async fn fake_id(c: &mut Client, id: SessionId) -> String {
    c.output_until(id, "fake-claude ready ").await;
    let out = c.output(id).to_owned();
    let at = out.rfind("fake-claude ready ").unwrap() + "fake-claude ready ".len();
    out[at..at + 36].to_owned()
}

/// A connection that only watches links: it attaches to nothing, so no output frame or other
/// message is read past one of its links while waiting for something else.
async fn watcher(ep: &Endpoint) -> Client {
    let mut l = connect(ep).await;
    l.send(&ClientMsg::WatchLinks).await;
    l
}

/// The next link of session `id` in `state`.
async fn link(c: &mut Client, id: SessionId, state: LinkState) -> AgentLink {
    let ServerMsg::Link { link, .. } = c.expect(|m| matches!(m, ServerMsg::Link { session_id, link } if *session_id == id && link.state == state)).await else { unreachable!() };
    link
}

/// L1, L5, L13: pending, then linked to the fake's conversation; `/clear` links the new id (a
/// second row); a hard kill keeps the last link, and nothing is ever written under Claude's folder
/// by the supervisor.
#[tokio::test(flavor = "multi_thread")]
async fn l1_l5_l13_a_tab_is_linked_its_clear_relinked_and_its_death_keeps_the_last_link() {
    let w = World::new(&[]);
    let _stop = StopOnDrop(w.state.clone());
    let (child, ep) = w.start();
    let mut c = connect(&ep).await;
    c.send(&ClientMsg::LoadState { client: "desktop".into() }).await;
    let mut lw = watcher(&ep).await;
    let work = w.claude.parent().unwrap().join("work");
    std::fs::create_dir_all(&work).unwrap();
    let (id, key) = spawn_claude(&mut c, &work).await;
    let first = fake_id(&mut c, id).await;
    let l = link(&mut lw, id, LinkState::Linked).await;
    assert_eq!((l.conversation_id.as_deref(), l.cwd.as_deref()), (Some(first.as_str()), Some(work.to_string_lossy().as_ref())));

    c.input(id, "clear\r").await;
    c.output_until(id, "fake-claude now ").await;
    let second = {
        let out = c.output(id).to_owned();
        let at = out.rfind("fake-claude now ").unwrap() + "fake-claude now ".len();
        out[at..at + 36].to_owned()
    };
    assert_ne!(second, first);
    let l = link(&mut lw, id, LinkState::Linked).await;
    assert_eq!(l.conversation_id.as_deref(), Some(second.as_str()), "/clear's new id");

    c.input(id, "die\r").await;
    c.expect(|m| matches!(m, ServerMsg::Exited { session_id, .. } if *session_id == id)).await;
    // A connection that watches now is told the last link: kept (L13).
    let mut d = connect(&ep).await;
    d.send(&ClientMsg::WatchLinks).await;
    let l = link(&mut d, id, LinkState::Linked).await;
    assert_eq!(l.conversation_id.as_deref(), Some(second.as_str()));
    d.close().await;
    lw.close().await;
    c.close().await;
    w.stop(child);
    assert_eq!(w.link_rows(&key), [first, second], "one row a conversation, in order");
}

/// L4: two tabs in one folder, started together, each linked to its own conversation.
#[tokio::test(flavor = "multi_thread")]
async fn l4_two_tabs_in_one_folder_each_get_their_own() {
    let w = World::new(&[]);
    let _stop = StopOnDrop(w.state.clone());
    let (child, ep) = w.start();
    let mut c = connect(&ep).await;
    let mut lw = watcher(&ep).await;
    let work = w.claude.parent().unwrap().join("work");
    std::fs::create_dir_all(&work).unwrap();
    let (a, _) = spawn_claude(&mut c, &work).await;
    let (b, _) = spawn_claude(&mut c, &work).await;
    let (ia, ib) = (fake_id(&mut c, a).await, fake_id(&mut c, b).await);
    assert_ne!(ia, ib);
    let deadline = Instant::now() + Duration::from_secs(20);
    let (mut la, mut lb) = (None, None);
    while la.is_none() || lb.is_none() {
        assert!(Instant::now() < deadline, "not both linked: {la:?} {lb:?}");
        if let ServerMsg::Link { session_id, link } = lw.expect(|m| matches!(m, ServerMsg::Link { link, .. } if link.state == LinkState::Linked)).await {
            if session_id == a {
                la = link.conversation_id;
            } else if session_id == b {
                lb = link.conversation_id;
            }
        }
    }
    assert_eq!((la.as_deref(), lb.as_deref()), (Some(ia.as_str()), Some(ib.as_str())));
    c.input(a, "exit\r").await;
    c.input(b, "exit\r").await;
    lw.close().await;
    c.close().await;
    w.stop(child);
}

/// L14: a stale pid file (this PID, another creation time, another id) is there first: never
/// linked; the tab's own file is. L15: half a file first: read again, and linked.
#[tokio::test(flavor = "multi_thread")]
async fn l14_l15_a_stale_or_torn_file_never_links_the_wrong_conversation() {
    for sidecar in ["stale-first", "torn-first"] {
        let w = World::new(&[sidecar]);
        let _stop = StopOnDrop(w.state.clone());
        let (child, ep) = w.start();
        let mut c = connect(&ep).await;
        let mut lw = watcher(&ep).await;
        let work = w.claude.parent().unwrap().join("work");
        std::fs::create_dir_all(&work).unwrap();
        let (id, _) = spawn_claude(&mut c, &work).await;
        let real = fake_id(&mut c, id).await;
        let l = link(&mut lw, id, LinkState::Linked).await;
        assert_eq!(l.conversation_id.as_deref(), Some(real.as_str()), "{sidecar}: linked to another conversation");
        c.input(id, "exit\r").await;
        lw.close().await;
        c.close().await;
        w.stop(child);
    }
}

/// The rest of the line of session `id`'s output after the last `prefix` (to the line's end).
async fn line_after(c: &mut Client, id: SessionId, prefix: &str) -> String {
    // Searched in everything received (an earlier wait may have read past it).
    if !c.output(id).contains(prefix) {
        c.output_until(id, prefix).await;
    }
    while !c.output(id).rsplit(prefix).next().is_some_and(|rest| rest.contains('\n')) {
        c.output_until(id, "\n").await;
    }
    let out = c.output(id).to_owned();
    let at = out.rfind(prefix).unwrap() + prefix.len();
    out[at..].split(['\r', '\n']).next().unwrap().to_owned()
}

/// Every file under `dir`: its path, size and write time.
fn tree(dir: &Path) -> Vec<(PathBuf, u64, std::time::SystemTime)> {
    let mut out = Vec::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            let m = e.metadata().unwrap();
            if m.is_dir() {
                todo.push(e.path());
            } else {
                out.push((e.path(), m.len(), m.modified().unwrap()));
            }
        }
    }
    out.sort();
    out
}

/// Resumes session `id` with `mode`; the fresh tab's id, attached.
async fn resume(c: &mut Client, id: SessionId, mode: kaava_ipc::ResumeMode) -> SessionId {
    resume_keyed(c, id, mode).await.0
}

/// As [`resume`], with the fresh tab's key.
async fn resume_keyed(c: &mut Client, id: SessionId, mode: kaava_ipc::ResumeMode) -> (SessionId, Option<String>) {
    c.send(&ClientMsg::ResumeAgent { session_id: id, mode, folder: None, profile: None, conversation: None }).await;
    let ServerMsg::Resumed { from, session } = c.expect(|m| matches!(m, ServerMsg::Resumed { .. } | ServerMsg::ResumeRefused { .. })).await else { panic!("refused") };
    assert_eq!(from, id);
    c.attach(session.session_id).await;
    (session.session_id, session.key)
}

/// E13 and L7: the checks (live in a Kaava tab, no transcript, ready in the start folder), then
/// Resume runs exactly `claude --resume <id>` in that folder, with the environment a new Claude tab
/// gets, linked to that id from the start; Fork exactly `--resume <id> --fork-session`; Choose
/// exactly `--resume`.
#[tokio::test(flavor = "multi_thread")]
async fn e13_resume_runs_exactly_claude_resume_id_in_its_folder() {
    use kaava_ipc::{ResumeMode, ResumeRefusal};
    let w = World::new(&[]);
    let _stop = StopOnDrop(w.state.clone());
    let (child, ep) = w.start();
    let mut c = connect(&ep).await;
    let mut lw = watcher(&ep).await;
    let work = w.claude.parent().unwrap().join("work");
    std::fs::create_dir_all(&work).unwrap();
    let (id, _) = spawn_claude(&mut c, &work).await;
    let conv = fake_id(&mut c, id).await;
    let env = line_after(&mut c, id, "fake-claude env: ").await;
    let argv = line_after(&mut c, id, "fake-claude argv: ").await;
    assert!(argv.starts_with('[') && !argv.contains("\", \""), "a new Claude tab got arguments: {argv}");
    link(&mut lw, id, LinkState::Linked).await;
    c.input(id, "prompt\r").await;
    c.output_until(id, "fake-claude now ").await;

    // Live in this very tab: refused, naming it.
    c.send(&ClientMsg::ResumeCheck { session_id: id }).await;
    let r = c.expect(|m| matches!(m, ServerMsg::ResumeRefused { .. } | ServerMsg::ResumeReady { .. })).await;
    assert_eq!(r, ServerMsg::ResumeRefused { session_id: id, reason: ResumeRefusal::LiveHere, live_session: Some(id), folder: None });

    // A tab that never got a prompt: nothing to resume.
    let (other, _) = spawn_claude(&mut c, &work).await;
    fake_id(&mut c, other).await;
    link(&mut lw, other, LinkState::Linked).await;
    c.input(other, "exit\r").await;
    c.expect(|m| matches!(m, ServerMsg::Exited { session_id, .. } if *session_id == other)).await;
    c.send(&ClientMsg::ResumeCheck { session_id: other }).await;
    let r = c.expect(|m| matches!(m, ServerMsg::ResumeRefused { .. } | ServerMsg::ResumeReady { .. })).await;
    assert!(matches!(r, ServerMsg::ResumeRefused { reason: ResumeRefusal::NoTranscript, .. }), "{r:?}");

    c.input(id, "exit\r").await;
    c.expect(|m| matches!(m, ServerMsg::Exited { session_id, .. } if *session_id == id)).await;
    // The checks read Claude's folder and write nothing in it (E14).
    let before = tree(&w.claude);
    c.send(&ClientMsg::ResumeCheck { session_id: id }).await;
    let r = c.expect(|m| matches!(m, ServerMsg::ResumeRefused { .. } | ServerMsg::ResumeReady { .. })).await;
    assert_eq!(r, ServerMsg::ResumeReady { session_id: id, folder: work.to_string_lossy().into_owned(), start_folder: true });
    assert_eq!(tree(&w.claude), before, "the checks changed Claude's folder");

    let (resumed, resumed_key) = resume_keyed(&mut c, id, ResumeMode::Resume).await;
    let argv = line_after(&mut c, resumed, "fake-claude argv: ").await;
    assert!(argv.ends_with(&format!(r#", "--resume", "{conv}"]"#)) && argv.matches("\", \"").count() == 2, "{argv}");
    assert_eq!(line_after(&mut c, resumed, "fake-claude cwd: ").await, format!("{}|", work.display()), "not the checked folder");
    assert_eq!(line_after(&mut c, resumed, "fake-claude env: ").await, env, "the environment differs from a new Claude tab's");
    // Linked to that id from the start (L7): its first link is the conversation, not pending.
    let ServerMsg::Link { link: first, .. } = lw.expect(|m| matches!(m, ServerMsg::Link { session_id, .. } if *session_id == resumed)).await else { unreachable!() };
    assert_eq!((first.state, first.conversation_id.as_deref()), (LinkState::Linked, Some(conv.as_str())));

    // The checks run again at the spawn: the resumed tab now holds the conversation, so a second
    // Resume of the old tab is refused (never a second writer, D8).
    c.send(&ClientMsg::ResumeAgent { session_id: id, mode: ResumeMode::Resume, folder: None, profile: None, conversation: None }).await;
    let r = c.expect(|m| matches!(m, ServerMsg::Resumed { .. } | ServerMsg::ResumeRefused { .. })).await;
    assert_eq!(r, ServerMsg::ResumeRefused { session_id: id, reason: ResumeRefusal::LiveHere, live_session: Some(resumed), folder: None });

    let fork = resume(&mut c, id, ResumeMode::Fork).await;
    let argv = line_after(&mut c, fork, "fake-claude argv: ").await;
    assert!(argv.ends_with(&format!(r#", "--resume", "{conv}", "--fork-session"]"#)) && argv.matches("\", \"").count() == 3, "{argv}");
    let choose = resume(&mut c, id, ResumeMode::Choose).await;
    let argv = line_after(&mut c, choose, "fake-claude argv: ").await;
    assert!(argv.ends_with(r#", "--resume"]"#) && argv.matches("\", \"").count() == 1, "{argv}");
    for t in [resumed, fork, choose] {
        c.input(t, "exit\r").await;
    }
    lw.close().await;
    c.close().await;
    w.stop(child);
    // E2E run 3: the resumed tab has its own link row (its conversation and folder), so its own
    // next Resume, after a clean exit, knows where it worked.
    assert_eq!(w.link_rows(&resumed_key.expect("a resumed tab is saved")), [conv], "a resumed tab recorded no link");
}

/// git, run by the test itself in its own scratch repository (the supervisor's git is read-only).
fn git(repo: &Path, args: &[&str]) -> String {
    let out = Command::new("git").arg("-C").arg(repo).args(args).env("GIT_TERMINAL_PROMPT", "0").stdin(Stdio::null()).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// The brief's kept row: its sealed bytes and when it was kept.
fn kept_brief(w: &World, key: &str) -> (Option<Vec<u8>>, Option<i64>) {
    let db = rusqlite::Connection::open(w.state.join("state.db")).unwrap();
    db.query_row("SELECT brief_sealed, brief_at FROM agent_links WHERE session_uuid = ?1 ORDER BY seq DESC LIMIT 1", [key], |r| Ok((r.get(0)?, r.get(1)?))).unwrap()
}

/// Task 12 (E9, E14): an ended Claude tab's brief, in a scratch repository: what changed since the
/// tab started (a commit, an edit) in its log, diffstat and status; its last prompt; kept sealed
/// and built again only when the transcript has grown; and `index.lock` never taken.
#[tokio::test(flavor = "multi_thread")]
async fn the_brief_tells_what_changed_since_the_start_and_takes_no_lock() {
    let w = World::new(&[]);
    let _stop = StopOnDrop(w.state.clone());
    let repo = w.claude.parent().unwrap().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["config", "user.email", "t@example.invalid"]);
    git(&repo, &["config", "user.name", "t"]);
    std::fs::write(repo.join("a.txt"), "one\n").unwrap();
    std::fs::write(repo.join("stale.txt"), "same\n").unwrap();
    git(&repo, &["add", "a.txt", "stale.txt"]);
    git(&repo, &["commit", "-q", "-m", "first commit"]);
    let (child, ep) = w.start();
    let mut c = connect(&ep).await;
    c.send(&ClientMsg::LoadState { client: "desktop".into() }).await;
    let mut lw = watcher(&ep).await;
    let (id, key) = spawn_claude(&mut c, &repo).await;
    fake_id(&mut c, id).await;
    link(&mut lw, id, LinkState::Linked).await;
    // The spawn's HEAD is read off the spawn path: let it land before the repository moves on.
    tokio::time::sleep(Duration::from_millis(1500)).await;
    std::fs::write(repo.join("b.txt"), "two\n").unwrap();
    git(&repo, &["add", "b.txt"]);
    git(&repo, &["commit", "-q", "-m", "second commit after the spawn"]);
    std::fs::write(repo.join("a.txt"), "one\nedited\n").unwrap();
    c.input(id, "prompt\r").await;
    c.output_until(id, "fake-claude now ").await;
    c.input(id, "die\r").await;
    c.expect(|m| matches!(m, ServerMsg::Exited { session_id, .. } if *session_id == id)).await;

    // Stale stat info, content unchanged (a checkout, a build, an editor's save): porcelain `git diff`
    // rewrites the index on this, whatever --no-optional-locks says (repo-safety S1p).
    let later = std::time::SystemTime::now() + Duration::from_secs(10);
    std::fs::File::options().write(true).open(repo.join("stale.txt")).unwrap().set_modified(later).unwrap();
    let index_mtime = std::fs::metadata(repo.join(".git/index")).unwrap().modified().unwrap();
    let index_bytes = std::fs::read(repo.join(".git/index")).unwrap();
    let lock = repo.join(".git/index.lock");
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let seen = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let watch = {
        let (stop, seen, lock) = (stop.clone(), seen.clone(), lock.clone());
        std::thread::spawn(move || {
            while !stop.load(std::sync::atomic::Ordering::SeqCst) {
                if lock.exists() {
                    seen.store(true, std::sync::atomic::Ordering::SeqCst);
                }
                std::thread::sleep(Duration::from_millis(1));
            }
        })
    };
    c.send(&ClientMsg::Brief { session_id: id }).await;
    let ServerMsg::Brief { brief: b, .. } = c.expect(|m| matches!(m, ServerMsg::Brief { .. })).await else { unreachable!() };
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    watch.join().unwrap();
    assert!(!seen.load(std::sync::atomic::Ordering::SeqCst), "index.lock appeared while the brief ran");
    assert_eq!(std::fs::metadata(repo.join(".git/index")).unwrap().modified().unwrap(), index_mtime, "the index was refreshed");
    assert!(std::fs::read(repo.join(".git/index")).unwrap() == index_bytes, "the index was rewritten");

    assert!(b.saved, "{b:?}");
    assert_eq!(b.last_prompt.as_deref(), Some("hello"));
    let g = b.git.clone().expect("a git part");
    assert_eq!((g.branch_then.as_deref(), g.branch_now.as_deref()), (Some("main"), Some("main")));
    assert_eq!(g.log.len(), 1, "{:?}", g.log);
    assert!(g.log[0].ends_with(" second commit after the spawn"), "{:?}", g.log);
    assert!(g.diff_stat.iter().any(|l| l.contains("a.txt")) && g.diff_stat.iter().any(|l| l.contains("b.txt")), "{:?}", g.diff_stat);
    assert!(!g.diff_stat.iter().any(|l| l.contains("stale.txt")), "a file with only stale stat info listed: {:?}", g.diff_stat);
    assert!(g.status.iter().any(|l| l.ends_with(" a.txt")), "{:?}", g.status);

    // Kept sealed, and not built again while the transcript has not grown.
    let _ = c.send(&ClientMsg::LoadState { client: "desktop".into() }).await;
    c.expect(|m| matches!(m, ServerMsg::State { .. })).await;
    let (sealed, at) = kept_brief(&w, &key);
    let sealed = sealed.expect("kept");
    assert!(!sealed.windows(11).any(|x| x == b"last_prompt"), "the brief is kept in the clear");
    tokio::time::sleep(Duration::from_millis(20)).await;
    c.send(&ClientMsg::Brief { session_id: id }).await;
    let ServerMsg::Brief { brief: again, .. } = c.expect(|m| matches!(m, ServerMsg::Brief { .. })).await else { unreachable!() };
    assert_eq!(again.last_prompt, b.last_prompt);
    c.send(&ClientMsg::LoadState { client: "desktop".into() }).await;
    c.expect(|m| matches!(m, ServerMsg::State { .. })).await;
    assert_eq!(kept_brief(&w, &key).1, at, "built and kept again with the transcript unchanged");
    lw.close().await;
    c.close().await;
    w.stop(child);
}
