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
use kaava_ipc::{AgentLink, ClientMsg, Endpoint, FEATURE_AGENT_LINK, LinkState, Program, ServerMsg, SessionId, endpoint};

const EXE: &str = env!("CARGO_BIN_EXE_kaava-supervisor");
const FAKE: &str = env!("CARGO_BIN_EXE_kaava-test-fake-claude");
const START: Duration = Duration::from_secs(15);

/// Stops the world's supervisor even when an assertion fails (its sessions, the fakes, end with it).
struct StopOnDrop(PathBuf);
impl Drop for StopOnDrop {
    fn drop(&mut self) {
        let _ = Command::new(EXE).arg("stop").env("KAAVA_STATE_DIR", &self.0).env("KAAVA_TEST", "1").stdin(Stdio::null()).output();
    }
}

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
    c.send(&ClientMsg::Hello { token: ep.token.clone() }).await;
    match c.next().await {
        Frame::Msg(ServerMsg::Welcome { features, .. }) => assert!(features.iter().any(|f| f == FEATURE_AGENT_LINK), "{features:?}"),
        other => panic!("expected welcome, got {other:?}"),
    }
    c
}

async fn spawn_claude(c: &mut Client, cwd: &Path) -> (SessionId, String) {
    c.send(&ClientMsg::Spawn { program: Program::Claude, cwd: Some(cwd.to_string_lossy().into_owned()), cols: 100, rows: 30 }).await;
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
