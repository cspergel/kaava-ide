//! A Codex tab end to end (the adapters plan, Tasks C1, C2, C4, C6), with the fake Codex
//! (`kaava-test-fake-codex`: no real Codex runs) and a scratch Codex home, through an in-process
//! supervisor and its wire:
//! - `agents` lists Codex, installed (its program resolves), with its caps;
//! - `spawn_agent` starts it with **no argument** (P2), as `program: shell` with `agent: codex`
//!   (AP14), labelled by its adapter; its own linker is made;
//! - its first prompt makes its rollout, which links it (K1, live);
//! - while it runs, its conversation is refused a Resume as held here; once it ended, Resume runs
//!   exactly `codex resume <id>`, linked from the start, and the old tab is then held by the new;
//!   Fork runs exactly `codex fork <id>` even while it is held.
//!
//! One test: it sets the supervisor's own environment (`KAAVA_CODEX_PATH`, `KAAVA_CODEX_HOME`)
//! before anything else runs in this binary. Every wait is bounded (the client's own timeout).
mod common;

use std::{sync::Arc, time::Duration};

use common::{Client, Frame};
use kaava_ipc::{ClientMsg, LinkState, Program, ResumeMode, ResumeRefusal, ServerMsg, SessionId, SessionInfo};
use kaava_supervisor::{
    server::{ServerConfig, serve_with},
    session::SessionManager,
};
use tokio::{net::TcpListener, sync::Notify};

const FAKE: &str = env!("CARGO_BIN_EXE_kaava-test-fake-codex");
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
    let ServerMsg::Spawned { session } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
    session
}

#[tokio::test(flavor = "multi_thread")]
async fn a_codex_tab_starts_as_typed_links_by_its_rollout_and_resumes_by_its_id() {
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
        std::env::set_var("KAAVA_CODEX_PATH", &fake);
        std::env::set_var("KAAVA_CODEX_HOME", &home);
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
    assert_eq!(list.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), ["claude", "codex", "grok"]);
    let codex = &list[1];
    assert!(codex.installed, "KAAVA_CODEX_PATH resolves");
    assert_eq!((codex.label.as_str(), codex.caps.link, codex.caps.resume, codex.caps.composer, codex.caps.isolate), ("Codex CLI", true, true, false, false));

    let cwd = work.to_string_lossy().into_owned();
    c.send(&ClientMsg::SpawnAgent { agent: "codex".into(), cwd: Some(cwd.clone()), cols: 100, rows: 30, profile: None, text: None, model: None }).await;
    let tab = spawned(&mut c).await;
    assert_eq!((tab.program, tab.agent.as_deref(), tab.title.as_str()), (Program::Shell, Some("codex"), "S01 · Codex CLI"));
    assert_eq!(manager.linkers(), 1, "Codex's own linker");
    let a = tab.session_id;
    c.attach(a).await;
    c.output_until(a, "fake-codex argv: []").await;
    c.output_until(a, "fake-codex ready ").await;

    // Its first prompt makes its rollout: linked to that session.
    c.send(&ClientMsg::Input { session_id: a, data: "prompt fix the lint\r".into() }).await;
    let conv = linked(&mut c, a).await;
    assert!(c.output(a).contains(&format!("fake-codex ready {conv}")), "linked to its own session: {}", c.output(a));

    // Its conversation as Chat shows it: the desktop's with Remote off too, a phone's only while it is on;
    // what was said, then nothing it already has.
    let talk = |conv: Option<String>, from| ClientMsg::Talk { session_id: a, conv, from, most: 80 };
    c.send(&talk(None, None)).await;
    let ServerMsg::Talk { talk: Some(desk), .. } = c.expect(|m| matches!(m, ServerMsg::Talk { .. })).await else { panic!("no conversation for the desktop") };
    // Its last answer, for the desktop's "Send answer to…": the desktop has it with Remote off, a
    // phone (the bridge's role) does not.
    // (The fake never ends a turn: its end is written as Codex writes it.)
    let rollout = kaava_supervisor::agents::codex::rollout::find(&home, &conv).expect("its rollout");
    let end = serde_json::json!({ "timestamp": "2026-12-26T10:00:00.000Z", "type": "event_msg", "payload": { "type": "task_complete", "turn_id": "t1", "last_agent_message": "The lint is fixed." } });
    std::io::Write::write_all(&mut std::fs::OpenOptions::new().append(true).open(rollout).unwrap(), format!("{end}\n").as_bytes()).unwrap();
    let ask = ClientMsg::LastAnswer { session_id: a };
    c.send(&ask).await;
    let ServerMsg::LastAnswer { answer: Some(said), .. } = c.expect(|m| matches!(m, ServerMsg::LastAnswer { .. })).await else { panic!("no answer for the desktop") };
    assert_eq!(said.prompt.as_deref(), Some("fix the lint"));
    assert_eq!(said.text, "The lint is fixed.");
    let mut phone = Client::connect_raw(port).await;
    phone.send(&ClientMsg::Hello { token: TOKEN.into(), role: Some(kaava_ipc::Role::Bridge) }).await;
    phone.send(&ask).await;
    assert!(matches!(phone.expect(|m| matches!(m, ServerMsg::LastAnswer { .. } | ServerMsg::Error { .. } | ServerMsg::RemoteOff)).await, ServerMsg::LastAnswer { answer: None, .. } | ServerMsg::RemoteOff), "a phone, Remote off");
    phone.send(&talk(None, None)).await;
    phone.send(&ClientMsg::TalkStep { session_id: a, conv: conv.clone(), step: "x".into() }).await;
    for _ in 0..2 {
        let m = phone.expect(|m| matches!(m, ServerMsg::Talk { .. } | ServerMsg::TalkStep { .. } | ServerMsg::RemoteOff)).await;
        assert!(matches!(m, ServerMsg::Talk { talk: None, .. } | ServerMsg::TalkStep { detail: None, .. } | ServerMsg::RemoteOff), "a phone, Remote off: {m:?}");
    }
    manager.set_phone_remote(true);
    c.send(&talk(None, None)).await;
    let ServerMsg::Talk { talk: Some(t), .. } = c.expect(|m| matches!(m, ServerMsg::Talk { .. })).await else { panic!("no conversation") };
    assert_eq!(t.conv, conv);
    assert_eq!(desk.items[0], t.items[0], "the desktop had it with Remote off");
    assert!(t.items.iter().any(|i| matches!(i, kaava_ipc::TalkItem::You { text, .. } if text == "fix the lint")), "{:?}", t.items);
    c.send(&talk(Some(conv.clone()), Some(t.to))).await;
    let ServerMsg::Talk { talk: Some(n), .. } = c.expect(|m| matches!(m, ServerMsg::Talk { .. })).await else { panic!("no conversation") };
    assert_eq!((n.from, n.items.len()), (t.to, 0), "only what is new");
    c.send(&talk(Some("another".into()), Some(t.to))).await;
    let ServerMsg::Talk { talk: Some(o), .. } = c.expect(|m| matches!(m, ServerMsg::Talk { .. })).await else { panic!("no conversation") };
    assert_eq!(o.items, t.items, "another conversation's place is no place in this one");

    // A review: read-only, its question its first message, whole (quotes, lines); a flag for a question
    // starts nothing.
    let review = |text: &str| ClientMsg::SpawnReview { agent: "codex".into(), cwd: Some(cwd.clone()), cols: 200, rows: 30, text: text.into() };
    let before = manager.list().len();
    c.send(&review("--dangerously-bypass-approvals-and-sandbox")).await;
    assert!(matches!(c.expect(|m| matches!(m, ServerMsg::Error { .. } | ServerMsg::Spawned { .. })).await, ServerMsg::Error { .. }));
    assert_eq!(manager.list().len(), before);
    c.send(&review("Say \"why\".\nThen stop.")).await;
    let h = spawned(&mut c).await;
    assert_eq!((h.program, h.agent.as_deref()), (Program::Shell, Some("codex")));
    c.attach(h.session_id).await;
    c.output_until(h.session_id, r#"fake-codex argv: ["--sandbox", "read-only", "--ask-for-approval", "never", "Say \"why\".\nThen stop."]"#).await;
    // Its answer is read as any agent's: what goes back to the tab it reviews.
    linked(&mut c, h.session_id).await;
    c.send(&ClientMsg::Input { session_id: h.session_id, data: "answer One bug.|Line 3.\r".into() }).await;
    c.output_until(h.session_id, "fake-codex answered").await;
    c.send(&ClientMsg::LastAnswer { session_id: h.session_id }).await;
    let ServerMsg::LastAnswer { answer: Some(said), .. } = c.expect(|m| matches!(m, ServerMsg::LastAnswer { .. })).await else { panic!("no answer from the review") };
    assert_eq!(said.text, "One bug.\nLine 3.");
    c.send(&ClientMsg::Kill { session_id: h.session_id }).await;

    // Held while it runs.
    c.send(&ClientMsg::ResumeCheck { session_id: a }).await;
    let m = c.expect(|m| matches!(m, ServerMsg::ResumeRefused { .. } | ServerMsg::ResumeReady { .. })).await;
    assert!(matches!(m, ServerMsg::ResumeRefused { reason: ResumeRefusal::LiveHere, live_session: Some(s), .. } if s == a), "{m:?}");

    // Ended: resumed by its id, exactly.
    c.send(&ClientMsg::Input { session_id: a, data: "exit\r".into() }).await;
    c.expect(|m| matches!(m, ServerMsg::Exited { session_id, .. } if *session_id == a)).await;
    // 2026-12-29, must fail: asked several times at once, each passed the checks and Codex ran as often on
    // one conversation. One runs, the others are told where. Each is answered by its own id, and so is
    // one that can't start.
    let resume = |conversation: Option<String>| Box::new(ClientMsg::ResumeAgent { session_id: a, mode: ResumeMode::Resume, folder: None, profile: None, conversation });
    for req in 1..=5 {
        c.send(&ClientMsg::Request { req, key: None, msg: resume((req == 5).then(|| conv.clone())) }).await;
    }
    let (mut resumed, mut refused, mut asked) = (vec![], vec![], vec![]);
    for _ in 0..5 {
        let ServerMsg::Answer { req, msg } = c.expect(|m| matches!(m, ServerMsg::Answer { .. })).await else { unreachable!() };
        asked.push(req);
        match *msg {
            ServerMsg::Resumed { session, from } if from == a => resumed.push(session),
            ServerMsg::ResumeRefused { reason: ResumeRefusal::LiveHere, live_session, .. } => refused.push(live_session),
            ServerMsg::Error { message } if req == 5 && message.contains("does not run Claude") => {}
            m => panic!("{req}: {m:?}"),
        }
    }
    asked.sort_unstable();
    assert_eq!((asked, resumed.len()), (vec![1, 2, 3, 4, 5], 1), "one winner, each answered");
    let b = resumed.remove(0);
    assert_eq!(refused, vec![Some(b.session_id); 3]);
    // 2026-12-29: one that comes now is told every link, then that this was all.
    let mut late = Client::connect(port, TOKEN).await;
    late.send(&ClientMsg::WatchLinks).await;
    let mut known = vec![];
    loop {
        match late.next().await {
            Frame::Msg(ServerMsg::Link { session_id, .. }) => known.push(session_id),
            Frame::Msg(ServerMsg::LinksTold) => break,
            _ => {}
        }
    }
    assert!(known.contains(&a) && known.contains(&b.session_id), "{known:?}");
    assert_eq!(b.agent.as_deref(), Some("codex"));
    c.attach(b.session_id).await;
    c.output_until(b.session_id, &format!("fake-codex argv: [\"resume\", \"{conv}\"]")).await;
    c.send(&ClientMsg::ResumeCheck { session_id: a }).await;
    let m = c.expect(|m| matches!(m, ServerMsg::ResumeRefused { .. } | ServerMsg::ResumeReady { .. })).await;
    assert!(matches!(m, ServerMsg::ResumeRefused { reason: ResumeRefusal::LiveHere, live_session: Some(s), .. } if s == b.session_id), "the resumed tab holds it: {m:?}");

    // Fork, though it is held: a new session from it.
    c.send(&ClientMsg::ResumeAgent { session_id: a, mode: ResumeMode::Fork, folder: None, profile: None, conversation: None }).await;
    let ServerMsg::Resumed { session: f, .. } = c.expect(|m| matches!(m, ServerMsg::Resumed { .. })).await else { unreachable!() };
    c.attach(f.session_id).await;
    c.output_until(f.session_id, &format!("fake-codex argv: [\"fork\", \"{conv}\"]")).await;

    // 2026-12-20: resumed by its id in a new tab (Reopen closed tab), by Codex when `resume_in`
    // names it: held by the resumed tab first, then, that one ended, exactly `codex resume <id>`.
    c.send(&ClientMsg::ResumeIn { cwd: cwd.clone(), conversation: conv.clone(), mode: ResumeMode::Resume, cols: 100, rows: 30, agent: Some("codex".into()) }).await;
    let m = c.expect(|m| matches!(m, ServerMsg::ResumeRefused { .. } | ServerMsg::Spawned { .. })).await;
    assert!(matches!(m, ServerMsg::ResumeRefused { reason: ResumeRefusal::LiveHere, live_session: Some(s), .. } if s == b.session_id), "Codex's own checks: {m:?}");
    c.send(&ClientMsg::Input { session_id: b.session_id, data: "exit\r".into() }).await;
    c.expect(|m| matches!(m, ServerMsg::Exited { session_id, .. } if *session_id == b.session_id)).await;
    c.send(&ClientMsg::ResumeIn { cwd: cwd.clone(), conversation: conv.clone(), mode: ResumeMode::Resume, cols: 100, rows: 30, agent: Some("codex".into()) }).await;
    let ServerMsg::Spawned { session: r } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. } | ServerMsg::ResumeRefused { .. } | ServerMsg::Error { .. })).await else { panic!("not spawned") };
    assert_eq!((r.program, r.agent.as_deref()), (Program::Shell, Some("codex")));
    c.attach(r.session_id).await;
    c.output_until(r.session_id, &format!("fake-codex argv: [\"resume\", \"{conv}\"]")).await;
    // An agent that resumes nothing, or none by that name: an error, nothing started.
    c.send(&ClientMsg::ResumeIn { cwd: cwd.clone(), conversation: conv.clone(), mode: ResumeMode::Resume, cols: 100, rows: 30, agent: Some("gemini".into()) }).await;
    let m = c.expect(|m| matches!(m, ServerMsg::Error { .. } | ServerMsg::Spawned { .. })).await;
    assert!(matches!(&m, ServerMsg::Error { message } if message.contains("gemini")), "{m:?}");
    manager.kill_all();
}
