//! The hook feed under a flood (M8 S2a, R-G21): many events from one tab, each through its own
//! forwarder as Claude Code runs it. A watcher is sent the tab's state at most 4 times a second
//! (each the newest: nothing is lost, a state is whole), and a permission request sent at the end
//! reaches it within 300 ms of its pace.
mod common;

use std::{path::Path, sync::Arc, time::Instant};

use common::Client;
use kaava_ipc::{ClientMsg, Program, ServerMsg};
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

#[tokio::test(flavor = "multi_thread")]
async fn a_flood_reaches_a_watcher_at_most_4_times_a_second() {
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
    }
    common::bundled_conpty();
    let (port, manager, server) = serve(&dir.path().join("state")).await;
    let mut c = Client::connect(port, TOKEN).await;
    let mut w = Client::connect(port, TOKEN).await;
    w.send(&ClientMsg::WatchHooks).await;
    c.send(&ClientMsg::Spawn { program: Program::Shell, cwd: Some(work.to_string_lossy().into_owned()), cols: 160, rows: 30, profile: None, command: None }).await;
    let ServerMsg::Spawned { session } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
    let id = session.session_id;
    c.attach(id).await;
    c.input(id, &format!("& '{}'\r", fake.display())).await;
    c.output_until(id, "fake-claude ready ").await;

    // The flood: 300 PostToolUse, each through a new forwarder, as fast as it can.
    let t0 = Instant::now();
    c.input(id, "hook-flood 300 PostToolUse Edit src/a.rs\r").await;
    c.output_until(id, "fake-claude hook PostToolUse ").await;
    let flood = t0.elapsed().as_secs_f64();
    // Then a permission request: its state comes, after the flood's last.
    c.input(id, "hook PermissionRequest Bash\r").await;
    let asked = Instant::now();
    w.expect(|m| matches!(m, ServerMsg::Hook { session_id, hook } if *session_id == id && !hook.asks.is_empty())).await;
    let ask_ms = asked.elapsed().as_millis();
    let span = t0.elapsed().as_secs_f64();
    let states = w.take_passed().iter().filter(|m| matches!(m, ServerMsg::Hook { session_id, .. } if *session_id == id)).count() + 1;
    println!("M8 flood: 300 events in {flood:.2} s; {states} states in {span:.2} s; the ask's state after {ask_ms} ms");
    assert!(states as f64 <= 4.0 * span + 2.0, "{states} states in {span:.2} s: more than 4 a second");
    assert!(ask_ms <= 300 + 250, "the ask's state came {ask_ms} ms after it (the pace is 250 ms)");

    c.input(id, "exit\r").await;
    manager.kill_all();
    server.abort();
}
