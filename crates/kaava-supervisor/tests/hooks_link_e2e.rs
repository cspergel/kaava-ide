//! The hook feed and the link (M8 S2a): the hook brings the conversation, the pid file the
//! process. A typed `claude` (the fake, in a shell tab) is linked, and its hook state names the
//! same conversation; a `/clear` (`SessionStart` with another conversation id, while the pid file
//! still names the old one) moves the tab's link to the new conversation at once: only the hooks
//! say so. The fake's exit makes the tab a shell again (hooks never release a tab).
mod common;

use std::{path::Path, sync::Arc, time::Duration};

use common::Client;
use kaava_ipc::{ClientMsg, LinkState, Program, ServerMsg, SessionId, hooks::Turn};
use kaava_supervisor::{
    server::{ServerConfig, serve_with},
    session::SessionManager,
    state::Store,
};
use tokio::{net::TcpListener, sync::Notify};

const FAKE: &str = env!("CARGO_BIN_EXE_kaava-test-fake-claude");
const HOOK: &str = env!("CARGO_BIN_EXE_kaava-test-hook");
const TOKEN: &str = "secret";

async fn serve(state: &Path) -> (u16, Arc<SessionManager>, tokio::task::JoinHandle<anyhow::Result<()>>) {
    std::fs::create_dir_all(state).unwrap();
    let store = Arc::new(Store::open(state).unwrap());
    let manager = Arc::new(SessionManager::new(1 << 20).with_store(store).unwrap());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let task = tokio::spawn(serve_with(listener, TOKEN.into(), Arc::clone(&manager), Arc::new(Notify::new()), ServerConfig::default()));
    (port, manager, task)
}

async fn linked_to(c: &mut Client, id: SessionId, conv: &str) {
    c.expect(|m| matches!(m, ServerMsg::Link { session_id, link } if *session_id == id && link.state == LinkState::Linked && link.conversation_id.as_deref() == Some(conv))).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_hook_brings_the_conversation_and_a_clear_moves_the_link() {
    let dir = tempfile::tempdir().unwrap();
    let (claude, bin, work) = (dir.path().join("claude"), dir.path().join("bin"), dir.path().join("work"));
    for d in [&claude.join("projects"), &claude.join("sessions"), &bin, &work] {
        std::fs::create_dir_all(d).unwrap();
    }
    let fake = bin.join("claude.exe");
    std::fs::copy(FAKE, &fake).unwrap();
    std::fs::write(format!("{}.claude-dir", fake.display()), claude.to_string_lossy().as_bytes()).unwrap();
    std::fs::write(format!("{}.hook", fake.display()), HOOK.as_bytes()).unwrap();
    // SAFETY: the only test in this binary, and nothing else runs yet.
    unsafe {
        std::env::set_var("KAAVA_CLAUDE_CONFIG_DIR", &claude);
        std::env::set_var("KAAVA_HOOKS", "1");
        // A Claude tab Kaava starts runs the fake (the last step).
        std::env::set_var("KAAVA_CLAUDE_PATH", &fake);
    }
    common::bundled_conpty();
    let (port, manager, server) = serve(&dir.path().join("state")).await;
    let mut c = Client::connect(port, TOKEN).await;
    let mut w = Client::connect(port, TOKEN).await;
    w.send(&ClientMsg::WatchLinks).await;
    w.send(&ClientMsg::WatchHooks).await;
    c.send(&ClientMsg::Spawn { program: Program::Shell, cwd: Some(work.to_string_lossy().into_owned()), cols: 160, rows: 30, profile: None, command: None }).await;
    let ServerMsg::Spawned { session } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
    let id = session.session_id;
    c.attach(id).await;

    c.input(id, &format!("& '{}'\r", fake.display())).await;
    c.output_until(id, "fake-claude ready ").await;
    let seen = c.output(id).to_owned();
    let conv = seen[seen.rfind("fake-claude ready ").unwrap() + 18..].split_whitespace().next().unwrap().to_owned();

    // The hook names the conversation; the link (pid file and process) agrees.
    c.input(id, "hook SessionStart startup\r").await;
    linked_to(&mut w, id, &conv).await;
    let ServerMsg::Hook { hook, .. } = w.expect_kept(|m| matches!(m, ServerMsg::Hook { session_id, hook } if *session_id == id && hook.conversation.is_some())).await else { unreachable!() };
    assert_eq!(hook.conversation.as_deref(), Some(conv.as_str()));

    // `/clear`: another conversation, which only the hook says (must fail without the hook's
    // conversation reaching the link).
    c.input(id, "hook SessionStart clear\r").await;
    let cleared = format!("{conv}-clear");
    tokio::time::timeout(Duration::from_secs(3), linked_to(&mut w, id, &cleared)).await.expect("the link follows the hook's new conversation");

    // The exit: the tab is a shell again; its hook turn is Ended.
    c.input(id, "exit\r").await;
    w.expect(|m| matches!(m, ServerMsg::Link { session_id, link } if *session_id == id && link.state == LinkState::NotLinked)).await;
    w.expect(|m| matches!(m, ServerMsg::Hook { session_id, hook } if *session_id == id && hook.turn == Turn::Ended)).await;

    // A Claude tab Kaava started (the fake is the tab's own process): it asks, then its process
    // ends. Must fail without record_exit's claude_ended: the ask would stay open forever.
    c.send(&ClientMsg::Spawn { program: Program::Claude, cwd: Some(work.to_string_lossy().into_owned()), cols: 160, rows: 30, profile: None, command: None }).await;
    let ServerMsg::Spawned { session } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
    let lead = session.session_id;
    c.attach(lead).await;
    c.output_until(lead, "fake-claude ready ").await;
    c.input(lead, "hook PermissionRequest Bash\r").await;
    w.expect(|m| matches!(m, ServerMsg::Hook { session_id, hook } if *session_id == lead && !hook.asks.is_empty())).await;
    c.input(lead, "exit\r").await;
    tokio::time::timeout(Duration::from_secs(5), w.expect(|m| matches!(m, ServerMsg::Hook { session_id, hook } if *session_id == lead && hook.asks.is_empty() && hook.turn == Turn::Ended)))
        .await
        .expect("the process's end closes its asks");

    manager.kill_all();
    server.abort();
}
