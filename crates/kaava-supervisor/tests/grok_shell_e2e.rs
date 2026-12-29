//! Grok typed at a plain shell tab's prompt, with the fake Grok, which says nothing of itself (as the real one
//! in Kaava): found by its title and its process, followed as a Grok tab is, and let go when it exits. One
//! test: it sets the supervisor's own environment. Every wait is bounded.
mod common;

use std::{sync::Arc, time::Duration};

use common::{Client, Frame};
use kaava_ipc::{ClientMsg, LinkState, Program, ServerMsg, SessionId};
use kaava_supervisor::{
    server::{ServerConfig, serve_with},
    session::SessionManager,
};
use tokio::{net::TcpListener, sync::Notify};

const FAKE: &str = env!("CARGO_BIN_EXE_kaava-test-fake-grok");
const TOKEN: &str = "secret";

/// Waits (at most 20 s) for tab `id`'s link to be `state`; its conversation, if any.
async fn link(c: &mut Client, id: SessionId, state: LinkState) -> Option<String> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    loop {
        match tokio::time::timeout_at(deadline, c.next()).await {
            Ok(Frame::Msg(ServerMsg::Link { session_id, link })) if session_id == id && link.state == state => return link.conversation_id,
            Ok(Frame::Output(sid, data)) => c.record(sid, &data),
            Ok(_) => {}
            Err(_) => panic!("tab {id} not {state:?} within 20 s; output: {}", c.output(id)),
        }
    }
}

/// Waits (at most 20 s) for tab `id`'s `signals` to name Grok in `state` (`None`: no agent).
async fn seen(c: &mut Client, id: SessionId, state: Option<&str>) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    loop {
        match tokio::time::timeout_at(deadline, c.next()).await {
            Ok(Frame::Msg(ServerMsg::Signals { session_id, agent, .. })) if session_id == id && agent.as_ref().map(|a| (a.app.as_str(), a.state.as_str(), a.kind.as_deref())) == state.map(|s| ("grok", s, Some(kaava_ipc::AGENT_SEEN))) => return,
            Ok(Frame::Output(sid, data)) => c.record(sid, &data),
            Ok(_) => {}
            Err(_) => panic!("tab {id} never {state:?} within 20 s; output: {}", c.output(id)),
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn grok_typed_in_a_shell_is_found_and_followed_until_it_exits() {
    let dir = tempfile::tempdir().unwrap();
    let (home, bin, work) = (dir.path().join("grok"), dir.path().join("bin"), dir.path().join("work"));
    for d in [&home, &bin, &work] {
        std::fs::create_dir_all(d).unwrap();
    }
    let fake = bin.join("grok.exe");
    std::fs::copy(FAKE, &fake).unwrap();
    std::fs::write(format!("{}.grok-home", fake.display()), home.to_string_lossy().as_bytes()).unwrap();
    // SAFETY: the only test in this binary, and nothing else runs yet.
    unsafe {
        std::env::set_var("KAAVA_GROK_HOME", &home);
        std::env::set_var("KAAVA_GROK_PATH", &fake);
    }
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    common::bundled_conpty();
    let manager = Arc::new(SessionManager::new(1 << 20));
    let _server = tokio::spawn(serve_with(listener, TOKEN.into(), Arc::clone(&manager), Arc::new(Notify::new()), ServerConfig::default()));
    let mut c = Client::connect(port, TOKEN).await;
    c.send(&ClientMsg::WatchLinks).await;
    c.send(&ClientMsg::WatchSignals).await;
    c.send(&ClientMsg::WatchSpy).await;
    c.send(&ClientMsg::Spawn { program: Program::Shell, cwd: Some(work.to_string_lossy().into_owned()), cols: 120, rows: 30, profile: None, command: None }).await;
    let ServerMsg::Spawned { session: tab } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
    let a = tab.session_id;
    c.attach(a).await;
    c.output_until(a, "work>").await;

    // A title of its kind with no Grok behind it is no Grok.
    c.input(a, "$host.UI.RawUI.WindowTitle = 'notes | grok'; Start-Sleep 2; echo no-grok\r").await;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(4);
    while let Ok(f) = tokio::time::timeout_at(deadline, c.next()).await {
        match f {
            Frame::Msg(ServerMsg::Signals { session_id, agent, .. }) if session_id == a => assert!(agent.is_none(), "{agent:?}"),
            Frame::Output(sid, data) => c.record(sid, &data),
            _ => {}
        }
    }

    // In a folder the shell moved to.
    let moved = dir.path().join("moved");
    std::fs::create_dir_all(&moved).unwrap();
    c.input(a, &format!("cd '{}'; & '{}'\r", moved.display(), fake.display())).await;
    seen(&mut c, a, Some("idle")).await;
    c.input(a, "prompt fix the lint\r").await;
    let conv = link(&mut c, a, LinkState::Linked).await.expect("a conversation");
    assert!(c.output(a).contains(&format!("fake-grok ready {conv}")), "its own session: {}", c.output(a));
    c.input(a, "busy\r").await;
    seen(&mut c, a, Some("working")).await;
    c.input(a, "tool cargo test --workspace\r").await;
    let m = c.expect(|m| matches!(m, ServerMsg::Spy { session_id, spy } if *session_id == a && spy.lead.tool.is_some())).await;
    let ServerMsg::Spy { spy, .. } = m else { unreachable!() };
    let now = spy.lead.tool.clone().unwrap();
    assert_eq!((now.name.as_str(), now.target.as_deref()), ("Shell", Some("cargo test --workspace")));
    c.input(a, "approve\r").await;
    seen(&mut c, a, Some("blocked")).await;
    // Gone: a shell again, whatever its title.
    c.input(a, "exit\r").await;
    link(&mut c, a, LinkState::NotLinked).await;
    c.input(a, "echo still-here\r").await;
    c.output_until(a, "still-here").await;

    // Gone on with by its id: linked before a word is typed. As the last: at its first sign of life.
    c.input(a, &format!("& '{}' --resume {conv}\r", fake.display())).await;
    assert_eq!(link(&mut c, a, LinkState::Linked).await.as_deref(), Some(conv.as_str()));
    c.input(a, "exit\r").await;
    link(&mut c, a, LinkState::NotLinked).await;
    c.input(a, &format!("& '{}' -c\r", fake.display())).await;
    link(&mut c, a, LinkState::Pending).await;
    c.input(a, "prompt and again\r").await;
    assert_eq!(link(&mut c, a, LinkState::Linked).await.as_deref(), Some(conv.as_str()));
    manager.kill_all();
}
