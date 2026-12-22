//! Result cards live (`kaava_ipc::cards`): an in-process supervisor, the fake Claude's agents writing
//! their transcripts as Claude Code does, and a desktop that sent `watch_cards`.
//!
//! One test: it sets the supervisor's own environment before anything else runs in this binary.
mod common;

use std::sync::Arc;

use common::Client;
use kaava_ipc::{
    ClientMsg, Program, ServerMsg, SessionId,
    cards::{Badge, FEATURE_CARDS, ResultCard, Why},
};
use kaava_supervisor::{
    server::{ServerConfig, serve_with},
    session::SessionManager,
};
use tokio::{net::TcpListener, sync::Notify};

const FAKE: &str = env!("CARGO_BIN_EXE_kaava-test-fake-claude");
const TOKEN: &str = "secret";

async fn say(c: &mut Client, id: SessionId, line: &str, done: &str) {
    c.input(id, &format!("{line}\r")).await;
    c.output_until(id, done).await;
}

async fn card(c: &mut Client, agent: &str) -> ResultCard {
    let ServerMsg::Card(r) = c.expect(|m| matches!(m, ServerMsg::Card(r) if r.agent == agent)).await else { unreachable!() };
    *r
}

#[tokio::test(flavor = "multi_thread")]
async fn each_finished_agent_gets_its_card() {
    let dir = tempfile::tempdir().unwrap();
    let (claude, bin, work) = (dir.path().join("claude"), dir.path().join("bin"), dir.path().join("work"));
    for d in [&claude.join("projects"), &claude.join("sessions"), &bin, &work] {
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
    let ServerMsg::Welcome { features, .. } = c.expect(|m| matches!(m, ServerMsg::Welcome { .. })).await else { unreachable!() };
    assert!(features.iter().any(|f| f == FEATURE_CARDS), "{features:?}");
    let mut desk = Client::connect(port, TOKEN).await;
    desk.send(&ClientMsg::WatchCards).await;
    // The Spy reads for whoever watches: as the window does.
    desk.send(&ClientMsg::WatchSpy).await;

    c.send(&ClientMsg::Spawn { program: Program::Claude, cwd: Some(work.to_string_lossy().into_owned()), cols: 100, rows: 30, profile: None, command: None }).await;
    let ServerMsg::Spawned { session } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
    let id = session.session_id;
    c.attach(id).await;
    c.output_until(id, "fake-claude ready ").await;
    say(&mut c, id, "prompt", "fake-claude now ").await;

    // An honest one, checked after its last edit.
    say(&mut c, id, "agent a1 Fix the login", "fake-claude agent a1").await;
    say(&mut c, id, "subtool a1 Edit C:\\w\\src\\auth.rs", "fake-claude subtool a1").await;
    say(&mut c, id, "subtool a1 Bash cargo test", "fake-claude subtool a1").await;
    say(&mut c, id, "report a1 The login works.", "fake-claude report a1").await;
    say(&mut c, id, "finish a1", "fake-claude finished a1").await;
    let r = card(&mut desk, "a1").await;
    assert_eq!((r.session_id, r.name.as_str(), r.badge, &r.why, r.report.as_deref()), (id, "Fix the login", Badge::Verified, &Why::Passed, Some("The login works.")));
    assert_eq!((r.files_n, r.files[0].path.as_str(), r.tests_n, r.tests_failed), (1, "C:\\w\\src\\auth.rs", 1, 0));
    assert!(r.finished_at >= r.started_at && r.started_at > 0);

    // One whose last test failed, and whose report does not say so.
    say(&mut c, id, "agent a2 Draft the summary", "fake-claude agent a2").await;
    say(&mut c, id, "subtool a2 Edit C:\\w\\src\\sum.rs", "fake-claude subtool a2").await;
    say(&mut c, id, "subfail a2 Bash cargo test", "fake-claude subfail a2").await;
    say(&mut c, id, "report a2 The summary is drafted.", "fake-claude report a2").await;
    say(&mut c, id, "finish a2", "fake-claude finished a2").await;
    let r = card(&mut desk, "a2").await;
    assert_eq!((r.badge, &r.why, r.tests_failed), (Badge::Contradicted, &Why::LastFailed { said: false }, 1));

    // A desktop that comes later has them all at once.
    let mut late = Client::connect(port, TOKEN).await;
    late.send(&ClientMsg::WatchCards).await;
    let (x, y) = (card(&mut late, "a1").await, card(&mut late, "a2").await);
    assert_eq!((x.badge, y.badge), (Badge::Verified, Badge::Contradicted));
}
