//! Codex typed at a plain shell tab's prompt (2026-12-20), with the fake Codex
//! (`kaava-test-fake-codex`, which reports its state as Codex CLI 0.179 does: OSC 7501) and a
//! scratch Codex home, through an in-process supervisor and its wire:
//! - its report reaches the client in `signals` (`agent`: Codex, its state);
//! - the shell tab is followed by Codex's linker from that report: pending, then linked to the
//!   session its first prompt makes;
//! - when Codex leaves (`state=clear`), the tab is `not_linked` again, and is still a live shell.
//!
//! One test: it sets the supervisor's own environment (`KAAVA_CODEX_HOME`) before anything else
//! runs in this binary. Every wait is bounded.
mod common;

use std::{sync::Arc, time::Duration};

use common::{Client, Frame};
use kaava_ipc::{ClientMsg, LinkState, Program, ResumeMode, ResumeRefusal, ServerMsg, SessionId};
use kaava_supervisor::{
    server::{ServerConfig, serve_with},
    session::SessionManager,
};
use tokio::{net::TcpListener, sync::Notify};

const FAKE: &str = env!("CARGO_BIN_EXE_kaava-test-fake-codex");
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

/// Waits (at most 20 s) for tab `id`'s `signals` to carry Codex's report `state` (`None`: none).
async fn reported(c: &mut Client, id: SessionId, state: Option<&str>) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    loop {
        match tokio::time::timeout_at(deadline, c.next()).await {
            Ok(Frame::Msg(ServerMsg::Signals { session_id, agent, .. })) if session_id == id && agent.as_ref().map(|a| (a.app.as_str(), a.state.as_str())) == state.map(|s| ("codex", s)) => return,
            Ok(Frame::Output(sid, data)) => c.record(sid, &data),
            Ok(_) => {}
            Err(_) => panic!("tab {id}'s report never {state:?} within 20 s; output: {}", c.output(id)),
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn codex_typed_in_a_shell_is_followed_while_it_reports_itself() {
    let dir = tempfile::tempdir().unwrap();
    let (home, bin, work) = (dir.path().join("codex"), dir.path().join("bin"), dir.path().join("work"));
    for d in [&home, &bin, &work] {
        std::fs::create_dir_all(d).unwrap();
    }
    let fake = bin.join("codex.exe");
    std::fs::copy(FAKE, &fake).unwrap();
    std::fs::write(format!("{}.codex-home", fake.display()), home.to_string_lossy().as_bytes()).unwrap();
    // SAFETY: the only test in this binary, and nothing else runs yet.
    unsafe {
        std::env::set_var("KAAVA_CODEX_HOME", &home);
        std::env::set_var("KAAVA_CODEX_PATH", &fake);
    }
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    common::bundled_conpty();
    let manager = Arc::new(SessionManager::new(1 << 20));
    let _server = tokio::spawn(serve_with(listener, TOKEN.into(), Arc::clone(&manager), Arc::new(Notify::new()), ServerConfig::default()));
    let mut c = Client::connect(port, TOKEN).await;
    c.send(&ClientMsg::WatchLinks).await;
    c.send(&ClientMsg::WatchSignals).await;

    let cwd = work.to_string_lossy().into_owned();
    let resume = |conv: &str| ClientMsg::ResumeIn { cwd: cwd.clone(), conversation: conv.into(), mode: ResumeMode::Resume, cols: 100, rows: 30, agent: Some("codex".into()) };
    c.send(&ClientMsg::Spawn { program: Program::Shell, cwd: Some(cwd.clone()), cols: 100, rows: 30, profile: None, command: None }).await;
    let ServerMsg::Spawned { session: tab } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
    let a = tab.session_id;
    assert_eq!((tab.program, tab.agent.as_deref()), (Program::Shell, None));
    c.attach(a).await;
    c.output_until(a, "work>").await;

    // Codex, typed at the prompt: its report says what it is, and the tab is followed.
    c.send(&ClientMsg::Input { session_id: a, data: format!("& '{}'\r", fake.display()) }).await;
    c.output_until(a, "fake-codex ready ").await;
    reported(&mut c, a, Some("idle")).await;
    link(&mut c, a, LinkState::Pending).await;

    // Its first prompt makes its session: the shell tab is linked to it.
    c.send(&ClientMsg::Input { session_id: a, data: "prompt fix the lint\r".into() }).await;
    let conv = link(&mut c, a, LinkState::Linked).await.expect("a conversation");
    assert!(c.output(a).contains(&format!("fake-codex ready {conv}")), "linked to its own session: {}", c.output(a));
    // 2026-12-29, must fail: it held nothing (its process is not known), so its conversation could be
    // resumed in a second tab while it ran here.
    c.send(&resume(&conv)).await;
    let m = c.expect(|m| matches!(m, ServerMsg::ResumeRefused { .. } | ServerMsg::Spawned { .. } | ServerMsg::Error { .. })).await;
    assert!(matches!(m, ServerMsg::ResumeRefused { reason: ResumeRefusal::LiveHere, live_session: Some(s), .. } if s == a), "{m:?}");
    c.send(&ClientMsg::Input { session_id: a, data: "approve\r".into() }).await;
    reported(&mut c, a, Some("blocked")).await;

    // 2026-12-20: the agents card's line: while it works, the command it runs, from its rollout.
    c.send(&ClientMsg::WatchSpy).await;
    c.send(&ClientMsg::Input { session_id: a, data: "busy\r".into() }).await;
    reported(&mut c, a, Some("working")).await;
    c.send(&ClientMsg::Input { session_id: a, data: "tool cargo test --workspace\r".into() }).await;
    let m = c.expect(|m| matches!(m, ServerMsg::Spy { session_id, spy } if *session_id == a && spy.lead.tool.is_some())).await;
    let ServerMsg::Spy { spy, .. } = m else { unreachable!() };
    let now = spy.lead.tool.clone().unwrap();
    assert_eq!((now.name.as_str(), now.target.as_deref(), spy.lead.tools), ("exec_command", Some("cargo test --workspace"), 1));

    // Codex leaves: its report clears, its link is undone, nothing runs now, and the shell lives on.
    c.send(&ClientMsg::Input { session_id: a, data: "exit\r".into() }).await;
    reported(&mut c, a, None).await;
    // Both, in either order: the Spy tells the end from its own thread (90f808b), so the link's
    // undoing may come first.
    let (mut idle, mut unlinked) = (false, false);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    while !(idle && unlinked) {
        match tokio::time::timeout_at(deadline, c.next()).await {
            Ok(Frame::Msg(ServerMsg::Spy { session_id, spy })) if session_id == a && spy.lead.tool.is_none() => idle = true,
            Ok(Frame::Msg(ServerMsg::Link { session_id, link })) if session_id == a && link.state == LinkState::NotLinked => unlinked = true,
            Ok(Frame::Output(sid, data)) => c.record(sid, &data),
            Ok(_) => {}
            Err(_) => panic!("after exit: no tool {idle}, not linked {unlinked} within 20 s"),
        }
    }
    c.send(&ClientMsg::Input { session_id: a, data: "echo still-here\r".into() }).await;
    c.output_until(a, "still-here").await;

    // 2026-12-22, the user's iPhone: `codex resume --last` had no chat. It makes no new file, so it is
    // linked by its arguments, before anything is typed into it.
    c.send(&ClientMsg::Input { session_id: a, data: format!("& '{}' resume --last\r", fake.display()) }).await;
    assert_eq!(link(&mut c, a, LinkState::Linked).await.as_deref(), Some(conv.as_str()));
    let (m, id) = (Arc::clone(&manager), a);
    let talk = tokio::task::spawn_blocking(move || m.talk(id, None, None, 80)).await.unwrap().expect("its chat");
    assert!(talk.conv == conv && talk.items.iter().any(|i| matches!(i, kaava_ipc::TalkItem::You { text, .. } if text == "fix the lint")), "{:?}", talk.items);
    c.send(&ClientMsg::Input { session_id: a, data: "exit\r".into() }).await;
    link(&mut c, a, LinkState::NotLinked).await;

    // Its picker: told by the first line it writes.
    c.send(&ClientMsg::Input { session_id: a, data: format!("& '{}' resume\r", fake.display()) }).await;
    link(&mut c, a, LinkState::Pending).await;
    c.send(&ClientMsg::Input { session_id: a, data: "prompt and again\r".into() }).await;
    assert_eq!(link(&mut c, a, LinkState::Linked).await.as_deref(), Some(conv.as_str()));
    c.send(&ClientMsg::Input { session_id: a, data: "exit\r".into() }).await;
    link(&mut c, a, LinkState::NotLinked).await;

    // Codex again at once, in the same folder: the session of a moment ago is not this one's.
    c.send(&ClientMsg::Input { session_id: a, data: format!("& '{}'\r", fake.display()) }).await;
    link(&mut c, a, LinkState::Pending).await;
    c.send(&ClientMsg::Input { session_id: a, data: "prompt another\r".into() }).await;
    assert_ne!(link(&mut c, a, LinkState::Linked).await.as_deref(), Some(conv.as_str()));
    c.send(&ClientMsg::Input { session_id: a, data: "exit\r".into() }).await;
    link(&mut c, a, LinkState::NotLinked).await;

    // The shell moved to another folder first: a new session there is this tab's too.
    let moved = dir.path().join("moved");
    std::fs::create_dir_all(&moved).unwrap();
    c.send(&ClientMsg::Input { session_id: a, data: format!("cd '{}'; & '{}'\r", moved.display(), fake.display()) }).await;
    link(&mut c, a, LinkState::Pending).await;
    c.send(&ClientMsg::Input { session_id: a, data: "prompt somewhere else\r".into() }).await;
    assert_ne!(link(&mut c, a, LinkState::Linked).await.as_deref(), Some(conv.as_str()));
    c.send(&ClientMsg::Input { session_id: a, data: "exit\r".into() }).await;
    link(&mut c, a, LinkState::NotLinked).await;
    // Left by its Codex, it is free.
    c.send(&resume(&conv)).await;
    let m = c.expect(|m| matches!(m, ServerMsg::ResumeRefused { .. } | ServerMsg::Spawned { .. } | ServerMsg::Error { .. })).await;
    let ServerMsg::Spawned { session } = m else { panic!("{m:?}") };
    c.send(&ClientMsg::Kill { session_id: session.session_id }).await;
    c.send(&ClientMsg::Kill { session_id: a }).await;
}
