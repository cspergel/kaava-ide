//! A Grok tab end to end, with the fake Grok (`kaava-test-fake-grok`: no real Grok runs) and a scratch Grok
//! folder, through an in-process supervisor and its wire: listed, started with no argument, linked by its
//! session, read as a conversation, resumed and forked by its id, asked for a review and a task; and Claude's
//! hooks, which Grok runs too, are never taken for a Claude in its tab.
//!
//! One test: it sets the supervisor's own environment before anything else runs in this binary. Every wait is
//! bounded.
mod common;

use std::{sync::Arc, time::Duration};

use common::{Client, Frame};
use kaava_ipc::{ClientMsg, LinkState, Program, RemoteKind, RemoteProject, RemoteRefusal, RemoteWorkspace, ResumeMode, ResumeRefusal, ServerMsg, SessionId, SessionInfo, TalkItem};
use kaava_supervisor::{
    server::{ServerConfig, serve_with},
    session::SessionManager,
};
use tokio::{net::TcpListener, sync::Notify};

const FAKE: &str = env!("CARGO_BIN_EXE_kaava-test-fake-grok");
const HOOK: &str = env!("CARGO_BIN_EXE_kaava-test-hook");
const TOKEN: &str = "secret";

/// Waits (at most 20 s) for tab `id`'s link to be `Linked`: its conversation.
async fn linked(c: &mut Client, id: SessionId) -> String {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    loop {
        match tokio::time::timeout_at(deadline, c.next()).await {
            Ok(Frame::Msg(ServerMsg::Link { session_id, link })) if session_id == id && link.state == LinkState::Linked => return link.conversation_id.unwrap(),
            Ok(Frame::Output(sid, data)) => c.record(sid, &data),
            Ok(_) => {}
            Err(_) => panic!("tab {id} not linked within 20 s; output: {}", c.output(id)),
        }
    }
}

async fn spawned(c: &mut Client) -> SessionInfo {
    match c.expect(|m| matches!(m, ServerMsg::Spawned { .. } | ServerMsg::Error { .. })).await {
        ServerMsg::Spawned { session } => session,
        m => panic!("{m:?}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_grok_tab_is_linked_read_and_resumed_by_its_id_and_never_taken_for_claude() {
    let dir = tempfile::tempdir().unwrap();
    let (home, bin, work) = (dir.path().join("grok"), dir.path().join("bin"), dir.path().join("work"));
    for d in [&home, &bin, &work] {
        std::fs::create_dir_all(d).unwrap();
    }
    let fake = bin.join("grok.exe");
    std::fs::copy(FAKE, &fake).unwrap();
    std::fs::write(format!("{}.grok-home", fake.display()), home.to_string_lossy().as_bytes()).unwrap();
    std::fs::write(format!("{}.hook", fake.display()), HOOK).unwrap();
    // SAFETY: the only test in this binary, and nothing else runs yet.
    unsafe {
        std::env::set_var("KAAVA_GROK_PATH", &fake);
        std::env::set_var("KAAVA_GROK_HOME", &home);
        std::env::set_var("KAAVA_HOOKS", "1");
    }
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    common::bundled_conpty();
    let manager = Arc::new(SessionManager::new(1 << 20));
    let _server = tokio::spawn(serve_with(listener, TOKEN.into(), Arc::clone(&manager), Arc::new(Notify::new()), ServerConfig::default()));
    let mut c = Client::connect(port, TOKEN).await;
    c.send(&ClientMsg::WatchLinks).await;

    c.send(&ClientMsg::Agents).await;
    let ServerMsg::Agents { list } = c.expect(|m| matches!(m, ServerMsg::Agents { .. })).await else { unreachable!() };
    let grok = list.iter().find(|a| a.id == "grok").expect("listed");
    assert!(grok.installed, "KAAVA_GROK_PATH resolves");
    assert_eq!((grok.label.as_str(), grok.caps.link, grok.caps.resume, grok.caps.fork, grok.caps.review, grok.caps.task, grok.caps.composer), ("Grok", true, true, true, true, true, false));

    let cwd = work.to_string_lossy().into_owned();
    c.send(&ClientMsg::SpawnAgent { agent: "grok".into(), cwd: Some(cwd.clone()), cols: 160, rows: 30, profile: None, text: None, model: None }).await;
    let tab = spawned(&mut c).await;
    assert_eq!((tab.program, tab.agent.as_deref(), tab.title.as_str()), (Program::Shell, Some("grok"), "S01 · Grok"));
    let a = tab.session_id;
    c.attach(a).await;
    c.output_until(a, "fake-grok argv: []").await;
    c.input(a, "prompt fix the lint\r").await;
    let conv = linked(&mut c, a).await;
    assert!(c.output(a).contains(&format!("fake-grok ready {conv}")), "its own session: {}", c.output(a));

    // Its conversation, and its last answer.
    c.input(a, "tool npm test\r").await;
    c.output_until(a, "fake-grok tool npm test").await;
    c.input(a, "again\r").await;
    c.input(a, "answer The lint is|fixed.\r").await;
    c.output_until(a, "fake-grok answered").await;
    c.send(&ClientMsg::Talk { session_id: a, conv: None, from: None, most: 80 }).await;
    let ServerMsg::Talk { talk: Some(t), .. } = c.expect(|m| matches!(m, ServerMsg::Talk { .. })).await else { panic!("no conversation") };
    assert_eq!(t.conv, conv);
    let [TalkItem::You { text: you, .. }, TalkItem::Said { .. }, TalkItem::Did { tool, what, .. }, TalkItem::Ended { .. }, TalkItem::Said { text: last, .. }] = &t.items[..] else { panic!("{:?}", t.items) };
    assert_eq!((you.as_str(), tool.as_str(), what.as_deref(), last.as_str()), ("fix the lint", "Shell", Some("npm test"), "The lint is\nfixed."));
    c.send(&ClientMsg::LastAnswer { session_id: a }).await;
    let ServerMsg::LastAnswer { answer: Some(said), .. } = c.expect(|m| matches!(m, ServerMsg::LastAnswer { .. })).await else { panic!("no answer") };
    assert_eq!((said.text.as_str(), said.prompt.as_deref()), ("The lint is\nfixed.", Some("fix the lint")));

    // Claude's hooks, run by Grok in this tab with the tab's own environment: no Claude's state, no other
    // conversation, whether or not the event says it is Grok's.
    let mut w = Client::connect(port, TOKEN).await;
    w.send(&ClientMsg::WatchHooks).await;
    w.send(&ClientMsg::WatchLinks).await;
    let before = manager.hooks().status().foreign;
    c.input(a, "hook PermissionRequest\r").await;
    c.output_until(a, "fake-grok hooked PermissionRequest").await;
    c.input(a, "plainhook SessionStart\r").await;
    c.output_until(a, "fake-grok hooked SessionStart").await;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while manager.hooks().status().foreign < before + 2 {
        assert!(tokio::time::Instant::now() < deadline, "both came and were told apart: {:?}", manager.hooks().status());
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    while let Ok(f) = tokio::time::timeout(Duration::from_millis(500), w.next()).await {
        match f {
            Frame::Msg(ServerMsg::Hook { session_id, hook }) if session_id == a => assert!(hook.asks.is_empty() && hook.conversation.is_none(), "taken for Claude's: {hook:?}"),
            Frame::Msg(ServerMsg::Link { session_id, link }) if session_id == a => assert_eq!(link.conversation_id.as_deref(), Some(conv.as_str())),
            _ => {}
        }
    }

    // A review and a task: its first message whole, the review held to reading.
    c.send(&ClientMsg::SpawnReview { agent: "grok".into(), cwd: Some(cwd.clone()), cols: 400, rows: 30, text: "Say \"why\".\nThen stop.".into() }).await;
    let h = spawned(&mut c).await;
    c.attach(h.session_id).await;
    c.output_until(h.session_id, r#"fake-grok argv: ["--tools", "read_file,grep,list_dir", "--disallowed-tools", "#).await;
    c.output_until(h.session_id, r#""--no-memory", "Say \"why\".\nThen stop."]"#).await;
    linked(&mut c, h.session_id).await;
    c.input(h.session_id, "answer One bug.\r").await;
    c.output_until(h.session_id, "fake-grok answered").await;
    c.send(&ClientMsg::LastAnswer { session_id: h.session_id }).await;
    let ServerMsg::LastAnswer { answer: Some(said), .. } = c.expect(|m| matches!(m, ServerMsg::LastAnswer { .. })).await else { panic!("no answer from the review") };
    assert_eq!(said.text, "One bug.");
    c.send(&ClientMsg::Kill { session_id: h.session_id }).await;

    // Its first message and its model, each whole on its command line, the message last; a flag starts nothing.
    let first = |text: &str, model: &str| ClientMsg::SpawnAgent { agent: "grok".into(), cwd: Some(cwd.clone()), cols: 400, rows: 30, profile: None, text: Some(text.into()), model: Some(model.into()) };
    let tabs = manager.list().len();
    for (text, model) in [("--always-approve", "grok-4.6"), ("Fix it", "-m")] {
        c.send(&first(text, model)).await;
        let m = c.expect(|m| matches!(m, ServerMsg::Spawned { .. } | ServerMsg::Error { .. })).await;
        assert!(matches!(m, ServerMsg::Error { .. }) && manager.list().len() == tabs, "{m:?}");
    }
    c.send(&first("Fix \"it\".\nThen stop.", "grok-4.6")).await;
    let t = spawned(&mut c).await;
    c.attach(t.session_id).await;
    c.output_until(t.session_id, r#"fake-grok argv: ["--model", "grok-4.6", "Fix \"it\".\nThen stop."]"#).await;
    linked(&mut c, t.session_id).await;
    c.send(&ClientMsg::Kill { session_id: t.session_id }).await;

    // Resumed by its id: refused while it runs here, then exactly that. Its bare form is never run.
    c.send(&ClientMsg::ResumeCheck { session_id: a }).await;
    let m = c.expect(|m| matches!(m, ServerMsg::ResumeRefused { .. } | ServerMsg::ResumeReady { .. })).await;
    assert!(matches!(m, ServerMsg::ResumeRefused { reason: ResumeRefusal::LiveHere, live_session: Some(s), .. } if s == a), "{m:?}");
    c.input(a, "exit\r").await;
    c.expect(|m| matches!(m, ServerMsg::Exited { session_id, .. } if *session_id == a)).await;
    let resume = |mode| ClientMsg::ResumeAgent { session_id: a, mode, folder: None, profile: None, conversation: None };
    let tabs = manager.list().len();
    c.send(&resume(ResumeMode::Choose)).await;
    let m = c.expect(|m| matches!(m, ServerMsg::Resumed { .. } | ServerMsg::Error { .. } | ServerMsg::ResumeRefused { .. })).await;
    assert!(!matches!(m, ServerMsg::Resumed { .. }) && manager.list().len() == tabs, "{m:?}");
    c.send(&resume(ResumeMode::Resume)).await;
    let ServerMsg::Resumed { session: b, .. } = c.expect(|m| matches!(m, ServerMsg::Resumed { .. })).await else { unreachable!() };
    c.attach(b.session_id).await;
    c.output_until(b.session_id, &format!("fake-grok argv: [\"--resume\", \"{conv}\"]")).await;
    c.send(&resume(ResumeMode::Fork)).await;
    let ServerMsg::Resumed { session: f, .. } = c.expect(|m| matches!(m, ServerMsg::Resumed { .. })).await else { unreachable!() };
    c.attach(f.session_id).await;
    c.output_until(f.session_id, &format!("fake-grok argv: [\"--fork\", \"{conv}\"]")).await;
    c.input(f.session_id, "prompt another way\r").await;
    let forked = linked(&mut c, f.session_id).await;
    assert!(forked != conv && c.output(f.session_id).contains(&format!("ready {forked}")), "a new one of its own");

    // Its model and effort, by its session's own files; one chosen since, with its next turn.
    let mut s = Client::connect(port, TOKEN).await;
    s.send(&ClientMsg::WatchSpy).await;
    for (model, effort) in [("model-a", "high"), ("model-b", "low")] {
        if model == "model-b" {
            c.input(f.session_id, "model model-b low\r").await;
            c.output_until(f.session_id, "fake-grok model model-b low").await;
            c.input(f.session_id, "busy\r").await;
        }
        s.expect(|m| matches!(m, ServerMsg::Spy { session_id, spy } if *session_id == f.session_id && (spy.lead.model.as_deref(), spy.lead.effort.as_deref()) == (Some(model), Some(effort)))).await;
    }

    // A phone starts one by its id; an id no adapter has starts nothing.
    let shop = RemoteProject { id: "p1".into(), name: "shop".into(), folder: Some(cwd), color: None, tabs: vec![] };
    c.send(&ClientMsg::Workspace(RemoteWorkspace { projects: vec![shop], ..RemoteWorkspace::default() })).await;
    manager.set_phone_remote(true);
    let tabs = manager.list().len();
    for (kind, starts) in [("gemini", false), ("grok", true)] {
        c.send(&ClientMsg::RemoteStart { id: kind.into(), project: "p1".into(), kind: RemoteKind::Agent(kind.into()), cols: 80, rows: 30 }).await;
        match c.expect(|m| matches!(m, ServerMsg::RemoteStarted { .. } | ServerMsg::RemoteStartRefused { .. })).await {
            ServerMsg::RemoteStarted { id, session, .. } if starts => assert_eq!((id.as_str(), session.agent.as_deref()), ("grok", Some("grok"))),
            ServerMsg::RemoteStartRefused { id, reason } if !starts => assert_eq!((id.as_str(), reason, manager.list().len()), ("gemini", RemoteRefusal::Failed, tabs)),
            m => panic!("{kind}: {m:?}"),
        }
    }
    manager.kill_all();
}

#[test]
fn a_phone_names_an_agent_by_its_id() {
    for (kind, word) in [(RemoteKind::Shell, "shell"), (RemoteKind::Claude, "claude"), (RemoteKind::Agent("codex".into()), "codex"), (RemoteKind::Agent("grok".into()), "grok")] {
        assert_eq!(serde_json::to_value(&kind).unwrap(), word);
        assert_eq!(serde_json::from_value::<RemoteKind>(word.into()).unwrap(), kind);
    }
}
