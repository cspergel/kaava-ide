//! ACP agents through the real server, in-process, with a state database (the ACP plan, Task X5):
//! the feature gate and old clients (AA11), a start, a turn, a permission answered by the user's
//! click, close, the row kept with ids only (AA9), Resume by its id, Choose conversation…, the
//! refusals of bad agent commands, and the bridge refused every ACP message. The agent is the fake
//! (`tests/helpers/fake_acp.rs`) as `acp:opencode`, through `KAAVA_ACP_OPENCODE_PATH`: no real agent.
//!
//! One test: it sets the supervisor's own environment (`KAAVA_ACP_OPENCODE_PATH`,
//! `KAAVA_ACP_KIMI_PATH`) before anything runs.
mod common;

use std::{path::Path, sync::Arc, time::Duration};

use common::{Client, Frame};
use kaava_ipc::{
    ClientMsg, Role, ServerMsg, ShellCommand,
    acp::{ACP_CUSTOM, AcpAnswerRefusal, AcpEvent, AcpInfo, AcpReceiptState, AcpStartRefusal, AcpState},
};
use kaava_supervisor::{
    server::{ServerConfig, serve_with},
    session::SessionManager,
    state::Store,
};
use serde_json::{Value, json};
use tokio::{net::TcpListener, sync::Notify};

const FAKE: &str = env!("CARGO_BIN_EXE_kaava-test-fake-acp");
const TOKEN: &str = "secret";
const MARK: &str = "kaava-acp-marker-5d1e";

fn script(work: &Path, steps: Value) {
    let d = work.join(".kaava-fake-acp");
    std::fs::create_dir_all(&d).unwrap();
    let _ = std::fs::remove_file(d.join("log.jsonl"));
    std::fs::write(d.join("script.json"), serde_json::to_vec(&steps).unwrap()).unwrap();
}

fn log(work: &Path) -> Vec<Value> {
    std::fs::read_to_string(work.join(".kaava-fake-acp").join("log.jsonl")).unwrap_or_default().lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
}

async fn hello(port: u16, role: Option<Role>) -> Client {
    let mut c = Client::connect_raw(port).await;
    c.send(&ClientMsg::Hello { token: TOKEN.into(), role }).await;
    match c.next().await {
        Frame::Msg(ServerMsg::Welcome { features, .. }) => assert!(features.iter().any(|f| f == "acp"), "{features:?}"),
        other => panic!("expected welcome, got {other:?}"),
    }
    c
}

/// The next `acp_session` of `id` in state `state`.
async fn state_of(c: &mut Client, id: u32, state: AcpState) -> AcpInfo {
    let ServerMsg::AcpSession { info } = c.expect_kept(|m| matches!(m, ServerMsg::AcpSession { info } if info.id == id && info.state == state)).await else { unreachable!() };
    info
}

/// Events of `id` until one matches `pred`.
async fn event(c: &mut Client, id: u32, pred: impl Fn(&AcpEvent) -> bool) -> AcpEvent {
    loop {
        let ServerMsg::AcpEvents { events, .. } = c.expect_kept(|m| matches!(m, ServerMsg::AcpEvents { id: i, .. } if *i == id)).await else { unreachable!() };
        if let Some(e) = events.into_iter().find(|e| pred(e)) {
            return e;
        }
    }
}

fn start(agent: &str, work: &Path) -> ClientMsg {
    ClientMsg::AcpStart { agent: agent.into(), cwd: work.to_string_lossy().into_owned(), profile: None, command: None, label: None }
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

#[tokio::test(flavor = "multi_thread")]
async fn acp_agents_through_the_server() {
    let dir = tempfile::tempdir().unwrap();
    let (state, work) = (dir.path().join("state"), dir.path().join("work"));
    std::fs::create_dir_all(&work).unwrap();
    std::fs::create_dir_all(&state).unwrap();
    // SAFETY: the only test in this binary, and nothing else runs yet.
    unsafe {
        std::env::set_var("KAAVA_ACP_OPENCODE_PATH", FAKE);
        std::env::set_var("KAAVA_ACP_KIMI_PATH", dir.path().join("no-such-kimi.exe"));
    }
    common::bundled_conpty();
    let store = Arc::new(Store::open(&state).unwrap());
    let manager = Arc::new(SessionManager::new(1 << 20).with_store(Arc::clone(&store)).unwrap());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let task = tokio::spawn(serve_with(listener, TOKEN.into(), Arc::clone(&manager), Arc::new(Notify::new()), ServerConfig::default()));

    // ---- AA11: an old client (no `client_features`) sees no ACP agent in `agents`. ----
    let mut old = hello(port, None).await;
    old.send(&ClientMsg::Agents).await;
    let ServerMsg::Agents { list } = old.expect(|m| matches!(m, ServerMsg::Agents { .. })).await else { unreachable!() };
    assert!(list.iter().all(|a| a.kind.is_none() && a.found.is_none() && !a.id.starts_with("acp:")), "{list:?}");
    let mut pc = hello(port, None).await;
    pc.send(&ClientMsg::ClientFeatures { features: vec!["acp".into()] }).await;
    pc.send(&ClientMsg::Agents).await;
    let ServerMsg::Agents { list } = pc.expect(|m| matches!(m, ServerMsg::Agents { .. })).await else { unreachable!() };
    let oc = list.iter().find(|a| a.id == "acp:opencode").expect("listed to a client that reads them");
    assert!(oc.installed && oc.kind == Some(kaava_ipc::acp::AgentKind::Acp));
    assert!(!list.iter().any(|a| a.id.contains("claude") && a.kind.is_some()), "Claude is never an ACP agent");

    // ---- A start, a turn, a permission answered by the user's click. ----
    script(&work, json!([
        {"init": {"agentCapabilities": {"loadSession": true, "sessionCapabilities": {"list": {}, "close": {}}}}},
        {"new": "ses_e2e"},
        {"recv": "session/prompt"},
        {"update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": format!("{MARK}-message")}}},
        {"update": {"sessionUpdate": "tool_call", "toolCallId": "c1", "title": "Run", "kind": "execute", "rawInput": {"command": format!("echo {MARK}-command")}, "locations": [{"path": format!("C:\\{MARK}\\path.txt")}]}},
        {"stderr": format!("{MARK}-stderr")},
        {"ask": {"id": 11, "toolCall": {"toolCallId": "c1"}, "options": [{"optionId": "ok", "name": "Allow once", "kind": "allow_once"}, {"optionId": "no", "name": "Reject", "kind": "reject_once"}]}},
        {"recv_response": 11},
        {"flood": {"count": 300, "per_sec": 1000}},
        {"reply": {"stopReason": "end_turn"}},
        {"recv": "session/list"},
        {"reply": {"sessions": [{"sessionId": "ses_e2e", "cwd": work.to_string_lossy(), "title": "t"}, {"sessionId": "other", "cwd": "C:\\Elsewhere"}]}}
    ]));
    pc.send(&ClientMsg::AcpSessions).await;
    let ServerMsg::AcpSessions { list, ended } = pc.expect(|m| matches!(m, ServerMsg::AcpSessions { .. })).await else { unreachable!() };
    assert!(list.is_empty() && ended.is_empty());
    pc.send(&start("acp:opencode", &work)).await;
    let ServerMsg::AcpSession { info } = pc.expect(|m| matches!(m, ServerMsg::AcpSession { .. })).await else { unreachable!() };
    let id = info.id;
    assert_eq!((info.label.as_str(), info.agent.as_str()), ("OpenCode", "acp:opencode"));
    let info = state_of(&mut pc, id, AcpState::Idle).await;
    assert_eq!(info.conv_id.as_deref(), Some("ses_e2e"));
    let row = info.row.expect("kept in state.db");
    pc.send(&ClientMsg::AcpWatch { id, from_seq: 0 }).await;
    pc.send(&ClientMsg::AcpPrompt { id, prompt_id: "p1".into(), text: format!("{MARK}-prompt") }).await;
    pc.expect(|m| matches!(m, ServerMsg::AcpReceipt { state: AcpReceiptState::Sent, .. })).await;
    let AcpEvent::Permission { request_id, tool, .. } = event(&mut pc, id, |e| matches!(e, AcpEvent::Permission { .. })).await else { unreachable!() };
    assert_eq!(tool.command.as_deref(), Some(format!("echo {MARK}-command").as_str()));
    state_of(&mut pc, id, AcpState::NeedsYou).await;
    // An ACP session is never in `sessions` (AA11).
    pc.send(&ClientMsg::List).await;
    let ServerMsg::Sessions { sessions } = pc.expect(|m| matches!(m, ServerMsg::Sessions { .. })).await else { unreachable!() };
    assert!(sessions.iter().all(|s| s.session_id != id), "{sessions:?}");
    // The bridge's role: every ACP message refused, nothing done.
    let mut phone = hello(port, Some(Role::Bridge)).await;
    for m in [ClientMsg::AcpSessions, ClientMsg::AcpWatch { id, from_seq: 0 }, ClientMsg::AcpAnswer { id, request_id: request_id.clone(), option_id: "ok".into() }, ClientMsg::AcpCancel { id }, start("acp:opencode", &work)] {
        phone.send(&m).await;
        let e = phone.expect_error().await;
        assert!(e.starts_with(kaava_ipc::NOT_ALLOWED_FOR_ROLE), "{e}");
    }
    assert!(answered(&work).is_empty(), "the phone's answer was not sent");
    // The user's click.
    pc.send(&ClientMsg::AcpAnswer { id, request_id: "999".into(), option_id: "ok".into() }).await;
    pc.expect(|m| matches!(m, ServerMsg::AcpAnswerRefused { reason: AcpAnswerRefusal::Stale, .. })).await;
    pc.send(&ClientMsg::AcpAnswer { id, request_id: request_id.clone(), option_id: "ok".into() }).await;
    pc.expect(|m| matches!(m, ServerMsg::AcpAnswered { .. })).await;
    // AA3: the flood comes coalesced (far fewer messages than updates).
    let mut batches = 0;
    let mut chunks = 0;
    loop {
        let m = pc.expect(|m| matches!(m, ServerMsg::AcpEvents { .. } | ServerMsg::AcpSession { .. })).await;
        match m {
            ServerMsg::AcpEvents { events, .. } => {
                batches += 1;
                chunks += events.iter().filter(|e| matches!(e, AcpEvent::Message { text, .. } if text.starts_with("chunk "))).count();
            }
            ServerMsg::AcpSession { info } if info.state == AcpState::Done => break,
            _ => {}
        }
    }
    assert!(chunks <= 300 && batches < 20, "{batches} batches for {chunks} chunks");
    let answers: Vec<Value> = log(&work).into_iter().filter(|v| v.get("method").is_none() && v.get("id") == Some(&json!(11))).collect();
    assert_eq!(answers, [json!({"jsonrpc": "2.0", "id": 11, "result": {"outcome": {"outcome": "selected", "optionId": "ok"}}})]);

    // ---- Choose conversation…: the folder's only. ----
    pc.send(&ClientMsg::AcpList { agent: "acp:opencode".into(), cwd: work.to_string_lossy().into_owned() }).await;
    let ServerMsg::AcpConversations { list, refused, .. } = pc.expect(|m| matches!(m, ServerMsg::AcpConversations { .. })).await else { unreachable!() };
    assert_eq!((list.iter().map(|c| c.conv_id.as_str()).collect::<Vec<_>>(), refused), (vec!["ses_e2e"], None));

    // ---- Refusals: bad agent commands, unknown agents, not installed. Nothing starts. ----
    let bin = dir.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    for f in ["run.cmd", "run.bat", "claude.exe", "codex.exe"] {
        std::fs::write(bin.join(f), b"").unwrap();
    }
    let custom = |exe: String, args: &[&str]| ClientMsg::AcpStart { agent: ACP_CUSTOM.into(), cwd: work.to_string_lossy().into_owned(), profile: None, command: Some(Box::new(ShellCommand::new(&exe, args))), label: Some("Mine".into()) };
    for (m, why) in [
        (custom(bin.join("run.cmd").to_string_lossy().into_owned(), &[]), AcpStartRefusal::BadCommand),
        (custom(bin.join("run.bat").to_string_lossy().into_owned(), &[]), AcpStartRefusal::BadCommand),
        (custom(bin.join("claude.exe").to_string_lossy().into_owned(), &[]), AcpStartRefusal::BadCommand),
        (custom(bin.join("codex.exe").to_string_lossy().into_owned(), &["--acp"]), AcpStartRefusal::BadCommand),
        (custom("agent.exe".into(), &["a\u{7}b"]), AcpStartRefusal::BadCommand),
        (custom(r"bin\agent.exe".into(), &[]), AcpStartRefusal::BadCommand),
        (ClientMsg::AcpStart { agent: ACP_CUSTOM.into(), cwd: work.to_string_lossy().into_owned(), profile: None, command: None, label: None }, AcpStartRefusal::UnknownAgent),
        (ClientMsg::AcpStart { agent: "acp:opencode".into(), cwd: work.to_string_lossy().into_owned(), profile: None, command: Some(Box::new(ShellCommand::new("x.exe", &[]))), label: None }, AcpStartRefusal::BadCommand),
        (start("acp:claude", &work), AcpStartRefusal::UnknownAgent),
        (start("claude", &work), AcpStartRefusal::UnknownAgent),
        (start("acp:kimi", &work), AcpStartRefusal::NotInstalled),
        (start("acp:opencode", Path::new("relative")), AcpStartRefusal::BadFolder),
    ] {
        pc.send(&m).await;
        let ServerMsg::AcpRefused { reason, .. } = pc.expect(|m| matches!(m, ServerMsg::AcpRefused { .. })).await else { unreachable!() };
        assert_eq!(reason, why, "{m:?}");
    }
    // `spawn_agent` never starts an ACP agent as a terminal tab.
    pc.send(&ClientMsg::SpawnAgent { agent: "acp:opencode".into(), cwd: None, cols: 80, rows: 24, profile: None, text: None, model: None }).await;
    let message = pc.expect_error().await;
    assert!(message.contains("no agent"), "{message}");

    // ---- Close: ended, the row kept with ids only (AA9). ----
    pc.send(&ClientMsg::AcpClose { id }).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    pc.send(&ClientMsg::AcpSessions).await;
    let mut tries = 0;
    let ended = loop {
        let ServerMsg::AcpSessions { list, ended } = pc.expect(|m| matches!(m, ServerMsg::AcpSessions { .. })).await else { unreachable!() };
        if list.iter().all(|i| i.id != id) && ended.iter().any(|e| e.row == row && e.ended.is_some()) {
            break ended;
        }
        tries += 1;
        assert!(tries < 100, "the closed session's row never ended: {ended:?}");
        tokio::time::sleep(Duration::from_millis(100)).await;
        pc.send(&ClientMsg::AcpSessions).await;
    };
    let e = ended.iter().find(|e| e.row == row).unwrap();
    assert_eq!((e.conv_id.as_deref(), e.agent.as_str(), e.resume), (Some("ses_e2e"), "acp:opencode", Some(kaava_ipc::acp::AcpResumeHow::Load)));
    store.exec(|db| db.conn().execute_batch("PRAGMA wal_checkpoint(PASSIVE);").map_err(Into::into)).ok();
    for f in std::fs::read_dir(&state).unwrap().flatten() {
        let bytes = std::fs::read(f.path()).unwrap_or_default();
        let utf16: Vec<u8> = MARK.encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert!(!contains(&bytes, MARK.as_bytes()) && !contains(&bytes, &utf16), "{} holds the conversation", f.path().display());
    }

    // ---- Resume by its id: `session/load`, the conversation replayed. ----
    script(&work, json!([
        {"init": {"agentCapabilities": {"loadSession": true}}},
        {"recv": "session/load"},
        {"update": {"sessionUpdate": "user_message_chunk", "content": {"type": "text", "text": "the earlier prompt"}}},
        {"reply": {}}
    ]));
    pc.send(&ClientMsg::AcpResume { row }).await;
    let ServerMsg::AcpSession { info } = pc.expect(|m| matches!(m, ServerMsg::AcpSession { info } if info.row == Some(row))).await else { unreachable!() };
    let id2 = info.id;
    assert_ne!(id2, id);
    let info = state_of(&mut pc, id2, AcpState::Idle).await;
    assert_eq!(info.conv_id.as_deref(), Some("ses_e2e"));
    let loads: Vec<Value> = log(&work).into_iter().filter(|v| v["method"] == "session/load").collect();
    assert_eq!(loads[0]["params"]["sessionId"], "ses_e2e");
    assert!(log(&work).iter().all(|v| v["method"] != "session/new"), "resumed, never new");
    pc.send(&ClientMsg::AcpResume { row }).await;
    let ServerMsg::AcpRefused { reason, .. } = pc.expect(|m| matches!(m, ServerMsg::AcpRefused { .. })).await else { unreachable!() };
    assert_eq!(reason, AcpStartRefusal::NotResumable, "it is open already");
    pc.send(&ClientMsg::AcpResume { row: 9999 }).await;
    let ServerMsg::AcpRefused { reason, .. } = pc.expect(|m| matches!(m, ServerMsg::AcpRefused { .. })).await else { unreachable!() };
    assert_eq!(reason, AcpStartRefusal::NotResumable);

    // The old client was told nothing of any of it.
    old.send(&ClientMsg::List).await;
    old.expect(|m| matches!(m, ServerMsg::Sessions { .. })).await;
    let passed = old.take_passed();
    assert!(!passed.iter().any(|m| serde_json::to_value(m).unwrap()["type"].as_str().unwrap().starts_with("acp_")), "{passed:?}");

    pc.send(&ClientMsg::AcpClose { id: id2 }).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    manager.kill_all();
    task.abort();
}

/// The answers the fake got to its requests (results only).
fn answered(work: &Path) -> Vec<Value> {
    log(work).into_iter().filter(|v| v.get("method").is_none() && v.get("id").is_some() && v.get("result").is_some()).collect()
}
