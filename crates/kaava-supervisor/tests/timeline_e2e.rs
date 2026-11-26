//! The timeline end to end (the review cards plan, §2.5 and §4; [`FEATURE_TIMELINE`]): the real
//! supervisor with the fake Claude (no real Claude) in a scratch repository.
//!
//! A shown timeline gets its events live: a git point when the repo watcher sees the worktree
//! change (counts only, no git run for it), a turn-end frame, then the turn end's point with the
//! files changed since the tab started (`diff-index --numstat` through `git.rs`), the repository's
//! `.git` byte-identical across it all (S1). `timeline_open` lists them; `timeline_at` gives the
//! frame as Peek's screen and the point; a closed timeline gets nothing more.
mod common;
mod scratch_git;

use std::{
    path::PathBuf,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use common::{Client, Frame};
use kaava_ipc::{ClientMsg, Endpoint, FEATURE_TIMELINE, Program, ServerMsg, SessionId, TimelineKind, endpoint};
use scratch_git::Repo;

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
    c.send(&ClientMsg::Hello { token: ep.token.clone() }).await;
    match c.next().await {
        Frame::Msg(ServerMsg::Welcome { features, .. }) => assert!(features.iter().any(|f| f == FEATURE_TIMELINE), "{features:?}"),
        other => panic!("expected welcome, got {other:?}"),
    }
    c
}

/// The next live event of session `id` whose kind `pred` accepts.
async fn event(c: &mut Client, id: SessionId, pred: impl Fn(TimelineKind) -> bool) -> kaava_ipc::TimelineEvent {
    let ServerMsg::TimelineEvent { event, .. } = c.expect(|m| matches!(m, ServerMsg::TimelineEvent { session_id, event } if *session_id == id && pred(event.kind))).await else { unreachable!() };
    event
}

/// The answer to `timeline_at` for session `id`.
async fn at(c: &mut Client, id: SessionId, frame: Option<u64>, git: Option<u64>) -> (Option<kaava_ipc::TimelineFrame>, Option<kaava_ipc::TimelineGit>) {
    c.send(&ClientMsg::TimelineAt { session_id: id, frame, git }).await;
    let ServerMsg::TimelineAt { frame, git, .. } = c.expect(|m| matches!(m, ServerMsg::TimelineAt { session_id, .. } if *session_id == id)).await else { unreachable!() };
    (frame, git)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shown_timeline_gets_its_frames_and_git_points_live_and_lists_them() {
    let w = World::new();
    let _stop = StopOnDrop(w.state.clone());
    let repo = Repo::new(&[("a.rs", b"fn a() {}\n"), ("b.rs", b"fn b() {}\n")]);
    let work = repo.path.to_string_lossy().into_owned();
    let (child, ep) = w.start();
    let mut c = connect(&ep).await;
    c.send(&ClientMsg::LoadState { client: "desktop".into() }).await;
    c.send(&ClientMsg::Spawn { program: Program::Claude, cwd: Some(work.clone()), cols: 100, rows: 30 }).await;
    let ServerMsg::Spawned { session } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
    let id = session.session_id;
    c.attach(id).await;
    c.output_until(id, "fake-claude ready ").await;

    // The card shows the timeline; the desktop watches the tab's folder (the status bar): its first
    // status is the session's first point, counts only, live.
    let mut t = connect(&ep).await;
    t.send(&ClientMsg::TimelineOpen { session_id: id }).await;
    let ServerMsg::Timeline { events, .. } = t.expect(|m| matches!(m, ServerMsg::Timeline { session_id, .. } if *session_id == id)).await else { unreachable!() };
    assert!(events.iter().all(|e| e.kind != TimelineKind::TurnEnd), "a turn end before any turn: {events:?}");
    t.send(&ClientMsg::WatchRepo { path: work.clone() }).await;
    let counts = event(&mut t, id, |k| k == TimelineKind::Status).await;
    let (_, g) = at(&mut t, id, None, Some(counts.reference)).await;
    let g = g.expect("the counts point");
    assert_eq!(g.point.dirty.map(|d| d.changed), Some(0));
    assert_eq!(g.point.head.as_deref(), Some(&repo.head()[..7]));
    assert_eq!((g.point.files, g.point.commits), (None, None), "a point between turn ends claims files");

    // The agent edits a file, and its turn ends: the frame comes live, then the turn end's point
    // with the files changed since the tab started.
    repo.write("a.rs", b"fn a() { MARKER_EDIT(); }\n");
    let before = scratch_git::snapshot(&repo.git_dir());
    c.input(id, "busy\r").await;
    std::thread::sleep(Duration::from_millis(800)); // the signals settle (300 ms) as working
    c.input(id, "idle\r").await;
    let turn = event(&mut t, id, |k| k == TimelineKind::TurnEnd).await;
    let full = event(&mut t, id, |k| !k.is_frame()).await;
    let (f, g) = at(&mut t, id, Some(turn.reference), Some(full.reference)).await;
    let f = f.expect("the turn end's frame");
    let text: String = f.screen.lines.iter().flatten().map(|r| r.3.as_str()).collect();
    assert!(text.contains("fake-claude ready"), "the frame is not the tab's screen: {text:?}");
    assert_eq!(f.kind, TimelineKind::TurnEnd);
    let g = g.expect("the turn end's point");
    let files: Vec<String> = g.point.files.clone().expect("a turn end's point lists its files").into_iter().map(|f| f.path).collect();
    assert_eq!(files, ["a.rs"]);
    assert_eq!(g.point.commits, Some(0));
    assert_eq!(g.point.head.as_deref(), Some(&repo.head()[..7]));
    let changed = scratch_git::changes(&before, &scratch_git::snapshot(&repo.git_dir()));
    assert!(changed.is_empty(), "the timeline's reads changed .git: {changed:?}");

    // Listed: the events seen live, oldest first, each kind naming its track.
    t.send(&ClientMsg::TimelineOpen { session_id: id }).await;
    let ServerMsg::Timeline { events, .. } = t.expect(|m| matches!(m, ServerMsg::Timeline { session_id, .. } if *session_id == id)).await else { unreachable!() };
    for e in [counts, turn, full] {
        assert!(events.contains(&e), "{e:?} not listed in {events:?}");
    }
    assert!(events.windows(2).all(|p| p[0].at <= p[1].at), "not oldest first: {events:?}");
    // A frame that is not there.
    assert_eq!(at(&mut t, id, Some(999), None).await, (None, None));

    // Closed: no more events (a new turn end goes unseen by this connection).
    t.send(&ClientMsg::TimelineClose { session_id: id }).await;
    c.input(id, "busy\r").await;
    std::thread::sleep(Duration::from_millis(800));
    c.input(id, "idle\r").await;
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut seen = 0;
    while Instant::now() < deadline {
        match tokio::time::timeout(Duration::from_millis(200), t.next()).await {
            Ok(Frame::Msg(ServerMsg::TimelineEvent { .. })) => seen += 1,
            Ok(Frame::Closed) => break,
            _ => {}
        }
    }
    assert_eq!(seen, 0, "a closed timeline was sent events");

    for x in [t, c] {
        x.close().await;
    }
    w.stop(child);
}
