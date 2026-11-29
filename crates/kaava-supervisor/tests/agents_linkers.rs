//! The adapters plan, Task A3: an adapter's linker is made at its first tab, never before and never
//! twice. An in-process supervisor with the fake Claude (`kaava-test-fake-claude`, no real Claude)
//! and a scratch Claude folder: with no tab, and with a shell tab, there is no linker and no pid
//! file is read; the first Claude tab makes Claude's one linker, which links it; a second Claude tab
//! shares it.
//!
//! One test: it sets the supervisor's own environment (`KAAVA_CLAUDE_PATH`,
//! `KAAVA_CLAUDE_CONFIG_DIR`) before anything else runs in this binary.
mod common;

use std::{
    path::Path,
    sync::Arc,
    time::Duration,
};

use common::{Client, Frame};
use kaava_ipc::{ClientMsg, LinkState, Program, ServerMsg, SessionId};
use kaava_supervisor::{
    server::{ServerConfig, serve_with},
    session::SessionManager,
};
use tokio::{net::TcpListener, sync::Notify};

const FAKE: &str = env!("CARGO_BIN_EXE_kaava-test-fake-claude");
const TOKEN: &str = "secret";

async fn spawn(c: &mut Client, program: Program, cwd: &Path) -> SessionId {
    c.send(&ClientMsg::Spawn { program, cwd: Some(cwd.to_string_lossy().into_owned()), cols: 100, rows: 30, profile: None, command: None }).await;
    let ServerMsg::Spawned { session } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
    session.session_id
}

/// Waits (at most 20 s) for tab `id`'s link to be `Linked`.
async fn linked(c: &mut Client, id: SessionId) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    loop {
        match tokio::time::timeout_at(deadline, c.next()).await {
            Ok(Frame::Msg(ServerMsg::Link { session_id, link })) if session_id == id && link.state == LinkState::Linked => return,
            Ok(_) => {}
            Err(_) => panic!("tab {id} not linked within 20 s"),
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_linker_is_made_at_its_adapters_first_tab_and_shared() {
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
    assert_eq!((manager.linkers(), manager.pid_file_reads()), (0, 0), "a linker before any tab");
    let _server = tokio::spawn(serve_with(listener, TOKEN.into(), Arc::clone(&manager), Arc::new(Notify::new()), ServerConfig::default()));
    let mut c = Client::connect(port, TOKEN).await;
    c.send(&ClientMsg::WatchLinks).await;

    // A shell tab: no linker, nothing read.
    let shell = spawn(&mut c, Program::Shell, &work).await;
    c.attach(shell).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!((manager.linkers(), manager.pid_file_reads()), (0, 0), "a shell tab made a linker");

    // The first Claude tab: Claude's linker, which links it.
    let a = spawn(&mut c, Program::Claude, &work).await;
    assert_eq!(manager.linkers(), 1);
    linked(&mut c, a).await;
    assert!(manager.pid_file_reads() > 0, "the linker read no pid file");

    // A second Claude tab shares it.
    let b = spawn(&mut c, Program::Claude, &work).await;
    linked(&mut c, b).await;
    assert_eq!(manager.linkers(), 1, "a second linker for the same adapter");
    manager.kill_all();
}
