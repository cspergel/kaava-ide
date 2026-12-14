//! Claude Code started inside a shell tab (`agents::claude::shell_claude`): an in-process
//! supervisor runs a shell tab, and the fake Claude (`kaava-test-fake-claude`, no real Claude) is
//! started in it as a user types `claude`. The tab is linked as a Claude tab is (`link`), its
//! agents reach `watch_spy` with their job, goal, model and effort, and when the fake exits the
//! tab is a shell again (`not_linked`); started again, it is linked again. A fake started outside
//! any tab (by the test itself) links nothing. After a relaunch (a state database kept), the tab
//! continued (`reopen`, every tab's case after a restart) is followed as well.
//!
//! One test, its steps in turn: it sets the supervisor's own environment
//! (`KAAVA_CLAUDE_CONFIG_DIR`) before anything else runs in this binary.
mod common;

use std::{
    io::{BufRead, BufReader},
    path::Path,
    sync::Arc,
    time::Duration,
};

use common::{Client, Frame};
use kaava_ipc::{ChildState, ClientMsg, LinkState, Program, ServerMsg, SessionId, TabRecord};
use kaava_supervisor::{
    server::{ServerConfig, serve_with},
    session::SessionManager,
    state::Store,
};
use tokio::{net::TcpListener, sync::Notify};

const FAKE: &str = env!("CARGO_BIN_EXE_kaava-test-fake-claude");
const TOKEN: &str = "secret";

/// The next `link` of session `id` in `state`.
async fn link(c: &mut Client, id: SessionId, state: LinkState) -> kaava_ipc::AgentLink {
    let ServerMsg::Link { link, .. } = c.expect(|m| matches!(m, ServerMsg::Link { session_id, link } if *session_id == id && link.state == state)).await else { unreachable!() };
    link
}

/// Every `link` that comes within `d`.
async fn links_within(c: &mut Client, d: Duration) -> Vec<(SessionId, LinkState)> {
    let deadline = tokio::time::Instant::now() + d;
    let mut out = Vec::new();
    while let Ok(f) = tokio::time::timeout_at(deadline, c.next()).await {
        if let Frame::Msg(ServerMsg::Link { session_id, link }) = f {
            out.push((session_id, link.state));
        }
    }
    out
}

/// Starts the fake in shell tab `id`, as a user types `claude`, and waits for it to be ready.
async fn start_fake(c: &mut Client, id: SessionId, fake: &Path) {
    c.input(id, &format!("& '{}'\r", fake.display())).await;
    c.output_until(id, "fake-claude ready ").await;
}

/// A supervisor in this process, its state in `state`: its port, manager and server task.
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
async fn a_claude_started_in_a_shell_tab_is_followed_until_it_exits() {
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
        std::env::set_var("KAAVA_CLAUDE_CONFIG_DIR", &claude);
    }
    common::bundled_conpty();
    let state = dir.path().join("state");
    let (port, manager, server) = serve(&state).await;
    let mut c = Client::connect(port, TOKEN).await;
    let mut links = Client::connect(port, TOKEN).await;
    links.send(&ClientMsg::WatchLinks).await;
    let mut spy = Client::connect(port, TOKEN).await;
    spy.send(&ClientMsg::WatchSpy).await;

    // A fake started outside any tab (the test's own child): nobody's.
    let mut outside = std::process::Command::new(&fake).current_dir(&work).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).spawn().unwrap();
    let mut ready = String::new();
    let mut out = BufReader::new(outside.stdout.take().unwrap());
    while !ready.contains("fake-claude ready") {
        ready.clear();
        assert!(out.read_line(&mut ready).unwrap() > 0, "the outside fake ended");
    }

    // The shell tab, then the fake typed in it: linked as a Claude tab is.
    c.send(&ClientMsg::Spawn { program: Program::Shell, cwd: Some(work.to_string_lossy().into_owned()), cols: 120, rows: 30, profile: None, command: None }).await;
    let ServerMsg::Spawned { session } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
    let id = session.session_id;
    c.attach(id).await;
    assert!(links_within(&mut links, Duration::from_secs(2)).await.is_empty(), "the outside fake, and a shell with no Claude: no link");
    start_fake(&mut c, id, &fake).await;
    let linked = link(&mut links, id, LinkState::Linked).await;
    assert!(linked.conversation_id.is_some());

    // Its agent: job, goal, model and effort.
    c.input(id, "agent a1 Explore the reader\r").await;
    c.output_until(id, "fake-claude agent a1").await;
    let ServerMsg::Spy { spy: s, .. } = spy.expect(|m| matches!(m, ServerMsg::Spy { session_id, spy } if *session_id == id && spy.children.iter().any(|c| c.id == "a1"))).await else { unreachable!() };
    let a1 = s.children.iter().find(|c| c.id == "a1").unwrap();
    assert_eq!(a1.name, "Explore the reader");
    assert_eq!(a1.goal.as_deref(), Some("Do the made-up job."));
    assert_eq!((a1.model.as_deref(), a1.effort.as_deref()), (Some("claude-fake-1"), Some("medium")));
    assert_eq!(a1.state, ChildState::Working);

    // It exits: the tab is a shell again; its unfinished agent is lost.
    c.input(id, "exit\r").await;
    link(&mut links, id, LinkState::NotLinked).await;
    spy.expect(|m| matches!(m, ServerMsg::Spy { session_id, spy } if *session_id == id && spy.children.iter().any(|c| c.id == "a1" && c.state == ChildState::Lost))).await;
    c.run_marker(id, "shell-", "again").await;

    // Started again in the same tab: linked again.
    start_fake(&mut c, id, &fake).await;
    link(&mut links, id, LinkState::Linked).await;
    c.input(id, "exit\r").await;
    link(&mut links, id, LinkState::NotLinked).await;

    // The outside fake still runs, and never linked.
    assert!(outside.try_wait().unwrap().is_none());
    let _ = outside.kill();
    let _ = outside.wait();
    assert!(!links_within(&mut links, Duration::from_millis(500)).await.iter().any(|(s, _)| *s != id), "only the tab's own");

    // ---- A relaunch: the tab saved, the supervisor stopped and started again on its state; the
    // tab continued (`reopen`), then `claude` typed in it: followed as a new tab's is.
    let key = session.key.clone().expect("a key");
    c.send(&ClientMsg::SaveLayout { client: "desktop".into(), tabs: vec![TabRecord { position: 0, session_key: key.clone(), project: None }], layout: serde_json::json!({}) }).await;
    c.send(&ClientMsg::Kill { session_id: id }).await;
    c.expect(|m| matches!(m, ServerMsg::Exited { session_id, .. } if *session_id == id)).await;
    c.send(&ClientMsg::Flush).await;
    c.expect(|m| matches!(m, ServerMsg::Flushed)).await;
    let m = Arc::clone(&manager);
    tokio::task::spawn_blocking(move || m.kill_all()).await.unwrap();
    server.abort();
    let _ = server.await;
    drop(manager);
    let (port, _manager, _server) = serve(&state).await;
    let mut c = Client::connect(port, TOKEN).await;
    let mut links = Client::connect(port, TOKEN).await;
    links.send(&ClientMsg::WatchLinks).await;
    c.send(&ClientMsg::LoadState { client: "desktop".into() }).await;
    c.expect(|m| matches!(m, ServerMsg::State { .. })).await;
    c.send(&ClientMsg::List).await;
    let ServerMsg::Sessions { sessions } = c.expect(|m| matches!(m, ServerMsg::Sessions { .. })).await else { unreachable!() };
    let restored = sessions.iter().find(|s| s.key.as_deref() == Some(key.as_str()) && s.restored.is_some()).unwrap_or_else(|| panic!("restored: {sessions:?}"));
    let rid = restored.session_id;
    c.send(&ClientMsg::Reopen { session_id: rid }).await;
    let ServerMsg::Spawned { session: again } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
    assert!(again.alive && again.restored.is_none());
    c.attach(rid).await;
    start_fake(&mut c, rid, &fake).await;
    link(&mut links, rid, LinkState::Linked).await;
    c.input(rid, "exit\r").await;
    link(&mut links, rid, LinkState::NotLinked).await;
}
