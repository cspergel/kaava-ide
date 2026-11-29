//! The collision radar live (its plan, Task 5): an in-process supervisor runs the fake Claude
//! (`kaava-test-fake-claude`, no real Claude) in two Claude tabs in one folder, with a scratch
//! Claude folder, and a connection that sent `watch_collisions` sees:
//! - M1: both edit one file: one `both_edited` collision, within a second of the second edit (X3,
//!   one debug-build sample);
//! - M2: the file clean (a repo status, handed to the radar as the repo watcher would): cleared
//!   (`clean`);
//! - X2: an idle stretch with a collision up: no wake of the radar's thread, no message, no run;
//! - a status that changes nothing shown sends nothing;
//! - the coalescing: a burst of edits runs the model at most 2 times a second;
//! - `collision_dismiss` (cleared, `dismissed`), then a new edit (shown again);
//! - `touched_files`.
//!
//! One test, its steps in turn: it sets the supervisor's own environment (`KAAVA_CLAUDE_PATH`,
//! `KAAVA_CLAUDE_CONFIG_DIR`) before anything else runs in this binary.
mod common;

use std::{
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

use common::{Client, Frame};
use kaava_ipc::{ClearReason, ClientMsg, CollisionLevel, FEATURE_COLLISIONS, Program, ServerMsg, SessionId};
use kaava_supervisor::{
    server::{ServerConfig, serve_with},
    session::SessionManager,
};
use tokio::{net::TcpListener, sync::Notify};

const FAKE: &str = env!("CARGO_BIN_EXE_kaava-test-fake-claude");
const TOKEN: &str = "secret";

async fn spawn_claude(c: &mut Client, cwd: &Path) -> SessionId {
    c.send(&ClientMsg::Spawn { program: Program::Claude, cwd: Some(cwd.to_string_lossy().into_owned()), cols: 100, rows: 30, profile: None, command: None }).await;
    let ServerMsg::Spawned { session } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
    c.attach(session.session_id).await;
    c.output_until(session.session_id, "fake-claude ready ").await;
    session.session_id
}

/// Types `line` into the fake and waits for its answer `done`.
async fn say(c: &mut Client, id: SessionId, line: &str, done: &str) {
    c.input(id, &format!("{line}\r")).await;
    c.output_until(id, done).await;
}

/// Session `id`'s lead edits `path` (an `Edit` call and its result).
async fn edit(c: &mut Client, id: SessionId, path: &Path) {
    say(c, id, &format!("tool Edit {}", path.display()), "fake-claude tool").await;
    say(c, id, "result", "fake-claude result").await;
}

/// The radar's messages that come within `d`.
async fn radar_msgs(c: &mut Client, d: Duration) -> Vec<ServerMsg> {
    let deadline = tokio::time::Instant::now() + d;
    let mut out = Vec::new();
    while let Ok(f) = tokio::time::timeout_at(deadline, c.next()).await {
        if let Frame::Msg(m @ (ServerMsg::Collision { .. } | ServerMsg::CollisionCleared { .. })) = f {
            out.push(m);
        }
    }
    out
}

#[tokio::test(flavor = "multi_thread")]
async fn the_radar_live() {
    let dir = tempfile::tempdir().unwrap();
    let (claude, bin, work) = (dir.path().join("claude"), dir.path().join("bin"), dir.path().join("work"));
    for d in [&claude.join("projects"), &claude.join("sessions"), &bin, &work.join("src")] {
        std::fs::create_dir_all(d).unwrap();
    }
    let fake = bin.join("claude.exe");
    std::fs::copy(FAKE, &fake).unwrap();
    std::fs::write(format!("{}.claude-dir", fake.display()), claude.to_string_lossy().as_bytes()).unwrap();
    // SAFETY: the only test in this binary, and nothing else runs yet: no thread reads the
    // environment while it is set.
    unsafe {
        std::env::set_var("KAAVA_CLAUDE_PATH", &fake);
        std::env::set_var("KAAVA_CLAUDE_CONFIG_DIR", &claude);
    }
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    common::bundled_conpty();
    let manager = Arc::new(SessionManager::new(1 << 20));
    let _server = tokio::spawn(serve_with(listener, TOKEN.into(), Arc::clone(&manager), Arc::new(Notify::new()), ServerConfig::default()));
    let mut c = Client::connect_raw(port).await;
    c.send(&ClientMsg::Hello { token: TOKEN.into(), role: None }).await;
    match c.expect(|m| matches!(m, ServerMsg::Welcome { .. })).await {
        ServerMsg::Welcome { features, .. } => assert!(features.iter().any(|f| f == FEATURE_COLLISIONS), "{features:?}"),
        _ => unreachable!(),
    }
    let mut w = Client::connect(port, TOKEN).await;
    w.send(&ClientMsg::WatchCollisions).await;
    w.send(&ClientMsg::WatchCollisions).await; // a second one doubles nothing

    let a = spawn_claude(&mut c, &work).await;
    let b = spawn_claude(&mut c, &work).await;
    for s in [a, b] {
        say(&mut c, s, "prompt", "fake-claude now ").await;
    }
    let file = work.join("src").join("a.rs");
    // The pid file's status reaches the radar (L2's "another session working").
    say(&mut c, b, "busy", "fake-claude now ").await;
    let deadline = Instant::now() + Duration::from_secs(5);
    while manager.radar().activity_of(b) != Some(kaava_supervisor::radar::model::Activity::Working) {
        assert!(Instant::now() < deadline, "the radar never heard S{b} is busy: {:?}", manager.radar().activity_of(b));
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    say(&mut c, b, "idle", "fake-claude now ").await;

    // ---- M1 and X3: both edit one file.
    edit(&mut c, a, &file).await;
    assert!(radar_msgs(&mut w, Duration::from_millis(1500)).await.is_empty(), "one session alone collides with nothing");
    let written = Instant::now();
    edit(&mut c, b, &file).await;
    let m = w.expect(|m| matches!(m, ServerMsg::Collision { .. })).await;
    let latency = written.elapsed();
    eprintln!("X3: the second edit's records written to the collision message in {latency:?}");
    assert!(latency < Duration::from_millis(1500), "{latency:?}");
    let ServerMsg::Collision { id, level, sessions, files, more, .. } = m else { unreachable!() };
    assert_eq!((level, sessions.as_slice(), files.len(), more), (CollisionLevel::BothEdited, &[a.min(b), a.max(b)][..], 1, 0));
    assert_eq!(files[0].path, file.to_string_lossy());
    assert!(radar_msgs(&mut w, Duration::from_millis(800)).await.is_empty(), "sent once, not twice (one watch per connection)");

    // ---- touched_files.
    w.send(&ClientMsg::TouchedFiles { session_id: a }).await;
    let ServerMsg::TouchedFiles { session_id, files } = w.expect(|m| matches!(m, ServerMsg::TouchedFiles { .. })).await else { unreachable!() };
    assert_eq!((session_id, files.len(), files[0].also_by.as_slice()), (a, 1, &[b][..]));

    // ---- X2: idle with the collision up: no wake, no run, no message.
    let (runs, wakes, sent) = manager.radar().counts();
    assert!(radar_msgs(&mut w, Duration::from_secs(4)).await.is_empty());
    assert_eq!(manager.radar().counts(), (runs, wakes, sent), "the radar woke while nothing changed");

    // A status that shows the file changed: the collision says so (`dirty`), once. The same status
    // again: the model runs, and nothing is sent.
    let root = work.to_string_lossy().into_owned();
    let common = work.join(".git").to_string_lossy().into_owned();
    let dirty = "1 .M N... 100644 100644 100644 x y src/a.rs\n";
    manager.radar().status(&root, &common, kaava_supervisor::agents::claude::clock::now_ms(), Some(dirty));
    let m = w.expect(|m| matches!(m, ServerMsg::Collision { .. })).await;
    assert!(matches!(&m, ServerMsg::Collision { id: i, dirty: true, .. } if *i == id), "{m:?}");
    let (runs, _, sent) = manager.radar().counts();
    manager.radar().status(&root, &common, kaava_supervisor::agents::claude::clock::now_ms(), Some(dirty));
    let deadline = Instant::now() + Duration::from_secs(5);
    while manager.radar().counts().0 == runs {
        assert!(Instant::now() < deadline, "the model never ran for the status");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(radar_msgs(&mut w, Duration::from_millis(800)).await.is_empty(), "a message while nothing shown changed");
    assert_eq!(manager.radar().counts().2, sent);

    // ---- Dismiss: cleared, then warns again on a new edit.
    w.send(&ClientMsg::CollisionDismiss { id: id.clone() }).await;
    let m = w.expect(|m| matches!(m, ServerMsg::CollisionCleared { .. })).await;
    assert_eq!(m, ServerMsg::CollisionCleared { id: id.clone(), reason: ClearReason::Dismissed });
    edit(&mut c, a, &file).await;
    let m = w.expect(|m| matches!(m, ServerMsg::Collision { .. })).await;
    assert!(matches!(&m, ServerMsg::Collision { id: i, .. } if *i == id), "{m:?}");

    // ---- The coalescing: a burst of edits, at most 2 runs a second.
    let (runs, _, _) = manager.radar().counts();
    let burst = Instant::now();
    for i in 0..10 {
        let f = work.join("src").join(format!("f{i}.rs"));
        edit(&mut c, if i % 2 == 0 { a } else { b }, &f).await;
    }
    tokio::time::sleep(Duration::from_millis(700)).await;
    let took = burst.elapsed().as_secs_f64();
    let ran = manager.radar().counts().0 - runs;
    assert!(ran as f64 <= 2.0 * took + 2.0, "{ran} runs in {took:.2} s");

    // ---- M2: the files clean (committed): cleared, `clean`.
    let started = kaava_supervisor::agents::claude::clock::now_ms() + 1;
    tokio::time::sleep(Duration::from_millis(5)).await;
    manager.radar().status(&root, &common, started, Some("# branch.head main\n"));
    let m = w.expect(|m| matches!(m, ServerMsg::CollisionCleared { .. })).await;
    assert_eq!(m, ServerMsg::CollisionCleared { id: id.clone(), reason: ClearReason::Clean });
    assert!(manager.radar().touched_files(a).is_empty());

    // A late watcher gets what is shown now: nothing.
    let mut late = Client::connect(port, TOKEN).await;
    late.send(&ClientMsg::WatchCollisions).await;
    assert!(radar_msgs(&mut late, Duration::from_millis(800)).await.is_empty());

    for s in [a, b] {
        say(&mut c, s, "exit", "fake-claude bye").await;
    }
    late.close().await;
    w.close().await;
    c.close().await;
    manager.kill_all();
}
