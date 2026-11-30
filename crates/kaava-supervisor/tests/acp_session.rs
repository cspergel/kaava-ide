//! An ACP session against the fake ACP agent (`tests/helpers/fake_acp.rs`; the ACP plan, Tasks
//! X1-X4): the framing and its failures (AA12), the lifecycle and its states (AA7), the client's
//! capabilities (AA5), the start's argv and environment (AA6), and permission requests: never
//! answered without the user's answer, answered once, `cancelled` only on Stop (AA4). No real agent.

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

use kaava_ipc::{
    ServerMsg,
    acp::{AcpActRefusal, AcpAnswerRefusal, AcpEvent, AcpOutcome, AcpReceiptState, AcpState, AcpStopReason},
};
use kaava_supervisor::agents::{
    Adapter,
    acp::{
        answer::Who,
        process::Spec,
        session::{Change, Open, Params, Session},
    },
};
use serde_json::{Value, json};

fn fake() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_kaava-test-fake-acp"))
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64
}

struct Run {
    s: Arc<Session>,
    changes: Arc<Mutex<Vec<Change>>>,
    replies: Arc<Mutex<Vec<ServerMsg>>>,
    log: PathBuf,
    dir: tempfile::TempDir,
}

fn env_with(dir: &Path, script: &Value) -> Vec<(std::ffi::OsString, std::ffi::OsString)> {
    let sp = dir.join("script.json");
    std::fs::write(&sp, serde_json::to_vec(script).unwrap()).unwrap();
    let mut env: Vec<_> = std::env::vars_os().filter(|(k, _)| !k.to_string_lossy().starts_with("KAAVA_FAKE_ACP")).collect();
    env.push(("KAAVA_FAKE_ACP_SCRIPT".into(), sp.into_os_string()));
    env.push(("KAAVA_FAKE_ACP_LOG".into(), dir.join("log.jsonl").into_os_string()));
    env
}

fn start_with(script: Value, open: Open, exe: PathBuf, args: Vec<String>) -> Run {
    let dir = tempfile::tempdir().unwrap();
    let work = dir.path().join("work");
    std::fs::create_dir_all(&work).unwrap();
    let env = env_with(dir.path(), &script);
    let changes: Arc<Mutex<Vec<Change>>> = Arc::default();
    let c = Arc::clone(&changes);
    let p = Params {
        id: 7,
        agent: "acp:opencode".into(),
        label: "OpenCode".into(),
        cwd: work.to_string_lossy().into_owned(),
        profile: None,
        row: None,
        open,
        secrets: vec![],
        on: Arc::new(move |_, ch| c.lock().unwrap().push(ch)),
        now,
    };
    let s = Session::start(p, &Spec { exe, args, cwd: work, env }).unwrap();
    Run { s, changes, replies: Arc::default(), log: dir.path().join("log.jsonl"), dir }
}

fn start(script: Value) -> Run {
    start_with(script, Open::New, fake(), vec!["acp".into()])
}

impl Run {
    fn reply(&self) -> kaava_supervisor::agents::acp::session::Reply {
        let r = Arc::clone(&self.replies);
        Arc::new(move |m| r.lock().unwrap().push(m))
    }

    fn state(&self) -> AcpState {
        self.s.info().state
    }

    fn wait<T>(&self, what: &str, mut f: impl FnMut(&Run) -> Option<T>) -> T {
        let until = Instant::now() + Duration::from_secs(15);
        loop {
            if let Some(v) = f(self) {
                return v;
            }
            assert!(Instant::now() < until, "timed out waiting for {what}: state {:?}, log {:#?}", self.state(), self.log());
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn wait_state(&self, s: AcpState) {
        self.wait(&format!("{s:?}"), |r| (r.state() == s).then_some(()));
    }

    /// What the fake received (its first line is its argv and environment).
    fn log(&self) -> Vec<Value> {
        std::fs::read_to_string(&self.log).unwrap_or_default().lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
    }

    fn sent(&self, method: &str) -> Vec<Value> {
        self.log().into_iter().filter(|v| v["method"] == method).collect()
    }

    /// The client's answers to the agent's requests (no method).
    fn answers(&self) -> Vec<Value> {
        self.log().into_iter().skip(1).filter(|v| v.get("method").is_none() && v.get("id").is_some()).collect()
    }

    fn events(&self) -> Vec<AcpEvent> {
        self.s.events_since(0, 100_000).1
    }

    fn turns(&self) -> Vec<AcpState> {
        self.events().into_iter().filter_map(|e| if let AcpEvent::Turn { state, .. } = e { Some(state) } else { None }).collect()
    }
}

fn init() -> Value {
    json!({"init": {"agentCapabilities": {"loadSession": true, "sessionCapabilities": {"list": {}, "close": {}}}}})
}

fn opts() -> Value {
    json!([{"optionId": "allow", "name": "Allow once", "kind": "allow_once"}, {"optionId": "always", "name": "Always allow pnpm test", "kind": "allow_always"}, {"optionId": "no", "name": "Reject", "kind": "reject_once"}])
}

fn ask(id: i64) -> Value {
    json!({"ask": {"id": id, "toolCall": {"toolCallId": format!("call_{id}"), "title": "Run the tests", "kind": "execute", "rawInput": {"command": "pnpm test --filter api"}}, "options": opts()}})
}

/// The lifecycle (AA7), the start's argv and environment (AA6), what Kaava advertises and sends
/// (AA5), and the surfaces a turn feeds: the radar's edits and the review's checks.
#[test]
fn a_turn_runs_from_idle_through_working_to_done_and_feeds_the_radar_and_the_checks() {
    let r = start(json!([
        init(),
        {"new": {"sessionId": "ses_1", "modes": {"currentModeId": "build", "availableModes": [{"id": "build", "name": "Build"}, {"id": "plan", "name": "Plan"}]}}},
        {"recv": "session/prompt"},
        {"update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "On it."}}},
        {"update": {"sessionUpdate": "tool_call", "toolCallId": "e1", "title": "Edit user.ts", "kind": "edit", "status": "in_progress", "locations": [{"path": "C:\\Work\\Shop\\Api\\User.ts"}]}},
        {"update": {"sessionUpdate": "tool_call_update", "toolCallId": "e1", "status": "completed"}},
        {"update": {"sessionUpdate": "tool_call", "toolCallId": "x1", "title": "Tests", "kind": "execute", "status": "in_progress", "rawInput": {"command": "cargo test"}}},
        {"update": {"sessionUpdate": "tool_call_update", "toolCallId": "x1", "status": "completed", "content": [{"type": "content", "content": {"type": "text", "text": "test result: ok. 3 passed; 0 failed"}}]}},
        {"update": {"sessionUpdate": "usage_update", "used": 100, "size": 1000}},
        {"update": {"sessionUpdate": "subagent_update", "x": 1}},
        {"sleep_ms": 50},
        {"reply": {"stopReason": "end_turn"}}
    ]));
    r.wait_state(AcpState::Idle);
    let info = r.s.info();
    assert_eq!((info.conv_id.as_deref(), info.current_mode.as_deref(), info.modes.len()), (Some("ses_1"), Some("build"), 2));
    assert!(!info.modes[0].asks_less && info.modes[1].asks_less, "a mode not picked before needs the sheet");
    r.s.prompt("p1".into(), "Fix the API".into(), r.reply());
    r.wait_state(AcpState::Done);
    assert_eq!(r.turns(), [AcpState::Idle, AcpState::Working, AcpState::Done]);
    assert!(r.events().iter().any(|e| matches!(e, AcpEvent::Turn { state: AcpState::Done, stop_reason: Some(AcpStopReason::EndTurn) })));
    assert_eq!(r.s.ignored(), 1, "the unknown variant is counted and ignored");
    // What the fake was started with: exactly [exe, ...its args], and the environment given.
    let log = r.log();
    assert_eq!(log[0]["argv"].as_array().unwrap().len(), 2);
    assert_eq!(log[0]["argv"][1], "acp");
    let names: Vec<String> = log[0]["env"].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_ascii_uppercase()).collect();
    assert!(names.contains(&"KAAVA_FAKE_ACP_SCRIPT".to_owned()) && names.contains(&"PATH".to_owned()));
    // AA5: no file system, no terminal; no MCP server, no system prompt; one text block; no mode set.
    let init = &r.sent("initialize")[0]["params"];
    assert_eq!(init["protocolVersion"], 1);
    assert_eq!(init["clientCapabilities"], json!({"fs": {"readTextFile": false, "writeTextFile": false}, "terminal": false, "auth": {"terminal": false}}));
    let new = &r.sent("session/new")[0]["params"];
    assert_eq!(new["mcpServers"], json!([]));
    assert!(new.get("systemPrompt").is_none());
    assert_eq!(r.sent("session/prompt")[0]["params"]["prompt"], json!([{"type": "text", "text": "Fix the API"}]));
    assert!(r.sent("session/set_mode").is_empty(), "Kaava never picks a mode");
    // Receipts: sent.
    assert!(matches!(&r.replies.lock().unwrap()[0], ServerMsg::AcpReceipt { state: AcpReceiptState::Sent, .. }));
    // The surfaces: the edit call's file (absolute, as written) and its end; the test run.
    let ch = r.changes.lock().unwrap();
    let touched: Vec<_> = ch.iter().filter_map(|c| if let Change::Touched(t) = c { Some(t.clone()) } else { None }).flatten().collect();
    assert!(touched.iter().any(|t| matches!(t, kaava_supervisor::agents::claude::spy_watch::Touched::Edit { path, .. } if path == r"C:\Work\Shop\Api\User.ts")), "{touched:?}");
    assert!(touched.iter().any(|t| matches!(t, kaava_supervisor::agents::claude::spy_watch::Touched::Done { id, failed: false, .. } if id == "e1")));
    let runs: Vec<_> = ch.iter().filter_map(|c| if let Change::Checks(r) = c { Some(r.clone()) } else { None }).flatten().collect();
    assert_eq!(runs.first().map(|r| r.outcome.state), Some(kaava_ipc::CheckState::Running));
    assert_eq!(runs.last().map(|r| (r.outcome.state, r.runner.as_str(), r.outcome.passed)), Some((kaava_ipc::CheckState::Passed, "cargo test", Some(3))));
    assert!(ch.iter().any(|c| matches!(c, Change::Opened { conv, .. } if conv == "ses_1")));
    drop(ch);
    // A prompt that is too long, or empty, is refused and nothing is sent.
    r.s.prompt("p2".into(), "   ".into(), r.reply());
    assert!(matches!(r.replies.lock().unwrap().last(), Some(ServerMsg::AcpReceipt { state: AcpReceiptState::Refused, reason: Some(AcpActRefusal::BadPrompt), .. })));
    r.s.close();
    r.wait_state(AcpState::Ended);
    assert_eq!(r.sent("session/close").len(), 1, "advertised: sent on close");
    assert!(r.s.is_gone());
}

/// AX1: a v2 answer is refused, named; the agent is stopped.
#[test]
fn an_agent_that_speaks_only_acp_2_is_refused_named() {
    let r = start(json!([{"init": {"version": 2}}]));
    r.wait_state(AcpState::Failed);
    assert_eq!(r.s.info().detail.as_deref(), Some("This agent speaks ACP 2 only."));
    assert!(r.sent("session/new").is_empty());
}

/// `auth_required` is named with the agent's methods; the user's click signs in, then the session
/// opens.
#[test]
fn auth_required_lists_the_methods_and_a_click_signs_in() {
    let r = start(json!([
        {"init": {"authMethods": [{"id": "opencode-login", "name": "Log in"}]}},
        {"recv": "session/new"},
        {"reply_error": {"code": -32000, "message": "Authentication required"}},
        {"recv": "authenticate"},
        {"reply": {}},
        {"new": "ses_2"}
    ]));
    r.wait_state(AcpState::SignIn);
    assert_eq!(r.s.info().auth_methods[0].id, "opencode-login");
    assert_eq!(r.s.authenticate("other".into(), r.reply()), Err(AcpActRefusal::Unknown));
    r.s.authenticate("opencode-login".into(), r.reply()).unwrap();
    r.wait_state(AcpState::Idle);
    assert_eq!(r.sent("authenticate")[0]["params"], json!({"methodId": "opencode-login"}));
    assert_eq!(r.s.info().conv_id.as_deref(), Some("ses_2"));
}

/// AA4: a permission request stays open with no client answer (no timer answers it), is answered
/// only with the user's click on one of its own options, once; a phone's answer is refused.
#[test]
fn a_permission_is_never_answered_without_the_users_click_and_only_once() {
    let r = start(json!([init(), {"new": "ses_1"}, {"recv": "session/prompt"}, ask(40), {"recv_response": 40}, {"reply": {"stopReason": "end_turn"}}]));
    r.wait_state(AcpState::Idle);
    r.s.prompt("p".into(), "go".into(), r.reply());
    r.wait_state(AcpState::NeedsYou);
    assert_eq!(r.s.open_requests(), ["40"]);
    std::thread::sleep(Duration::from_millis(1500));
    assert!(r.answers().is_empty(), "nothing answered it: {:?}", r.answers());
    assert_eq!(r.state(), AcpState::NeedsYou, "still open");
    assert_eq!(r.s.answer("40", "allow", Who::Phone), Err(AcpAnswerRefusal::NotAllowed));
    assert_eq!(r.s.answer("40", "nope", Who::Desktop), Err(AcpAnswerRefusal::UnknownOption));
    assert_eq!(r.s.answer("41", "allow", Who::Desktop), Err(AcpAnswerRefusal::Stale));
    assert!(r.answers().is_empty());
    r.s.answer("40", "always", Who::Desktop).unwrap();
    assert_eq!(r.s.answer("40", "allow", Who::Desktop), Err(AcpAnswerRefusal::Stale), "a second click");
    r.wait_state(AcpState::Done);
    let a = r.answers();
    assert_eq!(a, [json!({"jsonrpc": "2.0", "id": 40, "result": {"outcome": {"outcome": "selected", "optionId": "always"}}})], "the one answer, the clicked option");
    let tool = r.events().into_iter().find_map(|e| if let AcpEvent::Permission { tool, options, .. } = e { Some((tool, options)) } else { None }).unwrap();
    assert_eq!(tool.0.command.as_deref(), Some("pnpm test --filter api"), "the command in full");
    assert_eq!(tool.1.len(), 3);
    assert!(r.turns().contains(&AcpState::NeedsYou));
}

/// Stop during a permission request: `session/cancel`, then `cancelled` for it, and nothing else;
/// a held prompt is dropped; the agent's `cancelled` makes it Stopped (never Done).
#[test]
fn stop_cancels_the_turn_and_answers_open_requests_cancelled() {
    let r = start(json!([init(), {"new": "ses_1"}, {"recv": "session/prompt"}, ask(5), ask(6), {"recv": "session/cancel"}, {"recv_response": 6}, {"reply": {"stopReason": "cancelled"}}]));
    r.wait_state(AcpState::Idle);
    r.s.prompt("p1".into(), "go".into(), r.reply());
    r.wait("two requests", |r| (r.s.open_requests().len() == 2).then_some(()));
    r.s.prompt("p2".into(), "and then".into(), r.reply());
    assert!(matches!(r.replies.lock().unwrap().last(), Some(ServerMsg::AcpReceipt { state: AcpReceiptState::Held, .. })));
    r.s.cancel();
    r.wait_state(AcpState::Stopped);
    let a = r.answers();
    assert_eq!(a.len(), 2, "{a:?}");
    assert!(a.iter().all(|v| v["result"] == json!({"outcome": {"outcome": "cancelled"}})));
    assert_eq!(r.sent("session/cancel").len(), 1);
    assert_eq!(r.sent("session/prompt").len(), 1, "the held prompt was dropped, never sent");
    assert!(r.replies.lock().unwrap().iter().any(|m| matches!(m, ServerMsg::AcpReceipt { prompt_id, state: AcpReceiptState::Refused, reason: Some(AcpActRefusal::Stopped), .. } if prompt_id == "p2")));
    assert!(r.events().iter().any(|e| matches!(e, AcpEvent::PermissionClosed { outcome: AcpOutcome::Cancelled, .. })));
    assert!(!r.turns().contains(&AcpState::Done));
}

/// MC3: a prompt sent while a turn runs is held, then sent when the turn ends.
#[test]
fn a_second_prompt_is_held_until_the_turn_ends() {
    let r = start(json!([init(), {"new": "ses_1"}, {"recv": "session/prompt"}, {"sleep_ms": 300}, {"reply": {"stopReason": "end_turn"}}, {"recv": "session/prompt"}, {"reply": {"stopReason": "end_turn"}}]));
    r.wait_state(AcpState::Idle);
    r.s.prompt("a".into(), "one".into(), r.reply());
    r.s.prompt("b".into(), "two".into(), r.reply());
    assert_eq!(r.sent("session/prompt").len(), 1);
    r.wait("the held prompt sent", |r| (r.sent("session/prompt").len() == 2).then_some(()));
    r.wait_state(AcpState::Done);
    let replies = r.replies.lock().unwrap();
    let states: Vec<_> = replies.iter().filter_map(|m| if let ServerMsg::AcpReceipt { prompt_id, state, .. } = m { Some((prompt_id.clone(), *state)) } else { None }).collect();
    assert_eq!(states, [("a".into(), AcpReceiptState::Sent), ("b".into(), AcpReceiptState::Held), ("b".into(), AcpReceiptState::Sent)]);
    assert_eq!(r.sent("session/prompt")[1]["params"]["prompt"][0]["text"], "two");
}

/// AA5: `fs/*`, `terminal/*`, `elicitation/create` and an unknown method get `-32601`; nothing is
/// written or run for the agent. A notification is never answered.
#[test]
fn file_system_terminal_and_unknown_methods_are_refused_and_nothing_is_done() {
    let target = std::env::temp_dir().join(format!("kaava-acp-never-{}.txt", std::process::id()));
    let _ = std::fs::remove_file(&target);
    let t = target.to_string_lossy().into_owned();
    let r = start(json!([
        init(), {"new": "ses_1"},
        {"request": {"id": 1, "method": "fs/write_text_file", "params": {"sessionId": "ses_1", "path": t, "content": "x"}}},
        {"request": {"id": 2, "method": "fs/read_text_file", "params": {"sessionId": "ses_1", "path": t}}},
        {"request": {"id": 3, "method": "terminal/create", "params": {"sessionId": "ses_1", "command": "cmd.exe", "args": ["/c", "echo hi > x.txt"]}}},
        {"request": {"id": 4, "method": "elicitation/create", "params": {}}},
        {"request": {"id": 5, "method": "x/unknown", "params": {}}},
        {"notify": {"method": "x/whatever", "params": {}}},
        {"recv_response": 5}
    ]));
    r.wait("five answers", |r| (r.answers().len() >= 5).then_some(()));
    std::thread::sleep(Duration::from_millis(200));
    let a = r.answers();
    assert_eq!(a.len(), 5, "the notification is not answered: {a:?}");
    assert!(a.iter().all(|v| v["error"]["code"] == -32601), "{a:?}");
    assert!(!target.exists(), "no file written for the agent");
    assert!(!r.dir.path().join("work").join("x.txt").exists(), "no command run for the agent");
    assert_eq!(r.state(), AcpState::Idle);
}

/// AA12: what isn't ACP fails the session, named; never a panic, no request left open.
#[test]
fn garbage_huge_lines_and_bad_json_fail_the_session_named() {
    let r = start(json!([{"raw": "Starting server on port 4096..."}]));
    r.wait_state(AcpState::Failed);
    assert_eq!(r.s.info().detail.as_deref(), Some("OpenCode wrote something that isn't ACP"));
    let r = start(json!([init(), {"new": "ses_1"}, {"big": (8 << 20) + 1}]));
    r.wait_state(AcpState::Failed);
    assert_eq!(r.s.info().detail.as_deref(), Some("OpenCode wrote a line longer than 8 MiB"));
    let r = start(json!([init(), {"new": "ses_1"}, {"raw": "{\"jsonrpc\":\"2.0\",\"method\":"}]));
    r.wait_state(AcpState::Failed);
    let r = start(json!([init(), {"new": "ses_1"}, {"raw": "[{\"jsonrpc\":\"2.0\",\"method\":\"x\"}]"}]));
    r.wait_state(AcpState::Failed);
}

/// AA12: a line at exactly 8 MiB is read; a torn line, an unknown update, a response to an unknown
/// id are ignored and counted.
#[test]
fn a_line_at_the_cap_a_stray_response_and_an_unknown_update_are_ignored() {
    let at_cap = format!("{{\"jsonrpc\":\"2.0\",\"method\":\"x/pad\",\"params\":\"{}\"}}", "a".repeat((8 << 20) - 50));
    assert!(at_cap.len() <= 8 << 20);
    let r = start(json!([
        init(), {"new": "ses_1"},
        {"raw": at_cap},
        {"send": {"jsonrpc": "2.0", "id": 999, "result": {}}},
        {"update": {"sessionUpdate": "brand_new_thing"}},
        {"update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "still here"}}}
    ]));
    r.wait("the message", |r| r.events().iter().any(|e| matches!(e, AcpEvent::Message { text, .. } if text == "still here")).then_some(()));
    assert_eq!(r.state(), AcpState::Idle);
    assert_eq!(r.s.stray(), 1);
    assert_eq!(r.s.ignored(), 3, "the stray response, the unknown notification and the unknown update");
}

/// AA12: the agent's exit (code 1) with a permission open: Failed, named, its stderr shown, no
/// request left open; and a torn last line is no panic.
#[test]
fn an_exit_mid_turn_fails_named_with_its_stderr_and_closes_open_requests() {
    let r = start(json!([init(), {"new": "ses_1"}, {"recv": "session/prompt"}, ask(3), {"stderr": "panic: boom"}, {"sleep_ms": 100}, {"raw_no_nl": "{\"jsonrpc\""}, {"exit": 1}]));
    r.wait_state(AcpState::Idle);
    r.s.prompt("p".into(), "go".into(), r.reply());
    r.wait_state(AcpState::Failed);
    let info = r.s.info();
    assert_eq!(info.detail.as_deref(), Some("OpenCode exited with code 1"));
    assert!(info.ended.is_some());
    assert!(r.s.open_requests().is_empty());
    assert!(r.events().iter().any(|e| matches!(e, AcpEvent::Stderr { text } if text.contains("panic: boom"))));
    assert!(r.events().iter().any(|e| matches!(e, AcpEvent::PermissionClosed { outcome: AcpOutcome::Withdrawn, .. })));
    assert!(r.events().iter().any(|e| matches!(e, AcpEvent::Ended { exit_code: Some(1), .. })));
    assert_eq!(r.s.answer("3", "allow", Who::Desktop), Err(AcpAnswerRefusal::Stale));
    assert!(r.answers().is_empty(), "nothing was answered for the user");
    // A clean exit after the user's close is an end, not a failure.
    let r = start(json!([init(), {"new": "ses_1"}]));
    r.wait_state(AcpState::Idle);
    r.s.close();
    r.wait_state(AcpState::Ended);
    assert_eq!(r.s.info().detail, None);
}

/// `$/cancel_request`: an open request withdrawn is answered `-32800`, and a click on it is stale.
#[test]
fn a_withdrawn_request_is_answered_request_cancelled_and_a_click_on_it_is_stale() {
    let r = start(json!([init(), {"new": "ses_1"}, {"recv": "session/prompt"}, ask(8), {"sleep_ms": 100}, {"notify": {"method": "$/cancel_request", "params": {"requestId": 8}}}, {"recv_response": 8}, {"reply": {"stopReason": "end_turn"}}]));
    r.wait_state(AcpState::Idle);
    r.s.prompt("p".into(), "go".into(), r.reply());
    r.wait_state(AcpState::Done);
    assert_eq!(r.answers(), [json!({"jsonrpc": "2.0", "id": 8, "error": {"code": -32800, "message": "request cancelled"}})]);
    assert_eq!(r.s.answer("8", "allow", Who::Desktop), Err(AcpAnswerRefusal::Stale));
}

/// A mode only from the user's click: one of the agent's own; one that asks less (or not picked
/// before) only confirmed.
#[test]
fn a_mode_changes_only_on_the_users_click_and_one_that_asks_less_needs_the_sheet() {
    let r = start(json!([
        init(),
        {"new": {"sessionId": "ses_1", "modes": {"currentModeId": "default", "availableModes": [{"id": "default", "name": "Default"}, {"id": "auto-approve", "name": "Auto approve"}]}}},
        {"recv": "session/set_mode"},
        {"reply": {}},
        {"update": {"sessionUpdate": "current_mode_update", "currentModeId": "auto-approve"}}
    ]));
    r.wait_state(AcpState::Idle);
    assert_eq!(r.s.set_mode("yolo".into(), true, r.reply()), Err(AcpActRefusal::Unknown));
    assert_eq!(r.s.set_mode("auto-approve".into(), false, r.reply()), Err(AcpActRefusal::Confirm));
    assert!(r.sent("session/set_mode").is_empty());
    r.s.set_mode("auto-approve".into(), true, r.reply()).unwrap();
    r.wait("the mode", |r| (r.s.info().current_mode.as_deref() == Some("auto-approve")).then_some(()));
    assert_eq!(r.sent("session/set_mode")[0]["params"], json!({"sessionId": "ses_1", "modeId": "auto-approve"}));
    assert!(r.s.info().modes[1].asks_less, "its words still say so");
}

/// Resume by id: `session/load` when advertised, else `session/resume`, else refused; never
/// `session/new`.
#[test]
fn resume_loads_by_id_else_resumes_else_is_refused() {
    let r = start_with(json!([init(), {"recv": "session/load"}, {"update": {"sessionUpdate": "user_message_chunk", "content": {"type": "text", "text": "earlier"}}}, {"reply": {}}]), Open::Continue("ses_9".into()), fake(), vec![]);
    r.wait_state(AcpState::Idle);
    assert_eq!(r.sent("session/load")[0]["params"]["sessionId"], "ses_9");
    assert!(r.sent("session/new").is_empty());
    assert_eq!(r.s.info().conv_id.as_deref(), Some("ses_9"));
    assert!(r.events().iter().any(|e| matches!(e, AcpEvent::Message { text, .. } if text == "earlier")), "replayed");
    let r = start_with(json!([{"init": {"agentCapabilities": {"sessionCapabilities": {"resume": {}}}}}, {"recv": "session/resume"}, {"reply": {}}]), Open::Continue("ses_9".into()), fake(), vec![]);
    r.wait_state(AcpState::Idle);
    assert_eq!(r.sent("session/resume").len(), 1);
    let r = start_with(json!([{"init": {}}]), Open::Continue("ses_9".into()), fake(), vec![]);
    r.wait_state(AcpState::Failed);
    assert!(r.s.info().detail.unwrap().contains("can't resume"));
    assert!(r.sent("session/new").is_empty() && r.sent("session/load").is_empty());
}

/// Choose conversation…: `session/list` for the folder, answered, then the probe stops.
#[test]
fn a_list_probe_lists_the_folders_conversations_then_stops() {
    let (tx, rx) = mpsc::channel();
    let dir = tempfile::tempdir().unwrap();
    let work = dir.path().join("work");
    std::fs::create_dir_all(&work).unwrap();
    let w = work.to_string_lossy().into_owned();
    let script = json!([init(), {"recv": "session/list"}, {"reply": {"sessions": [{"sessionId": "a", "cwd": w, "title": "t"}, {"sessionId": "b", "cwd": "C:\\Elsewhere"}]}}]);
    let env = env_with(dir.path(), &script);
    let p = Params { id: 0, agent: "acp:opencode".into(), label: "OpenCode".into(), cwd: w.clone(), profile: None, row: None, open: Open::List(Box::new(move |r| tx.send(r).unwrap())), secrets: vec![], on: Arc::new(|_, _| {}), now };
    let s = Session::start(p, &Spec { exe: fake(), args: vec![], cwd: work, env }).unwrap();
    let got = rx.recv_timeout(Duration::from_secs(15)).unwrap().unwrap();
    assert_eq!(got.iter().map(|c| c.conv_id.as_str()).collect::<Vec<_>>(), ["a"]);
    let until = Instant::now() + Duration::from_secs(10);
    while !s.is_gone() {
        assert!(Instant::now() < until, "the probe stops");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Kaava's shutdown: the open requests answered `cancelled` (the spec's internal cancellation), the
/// agent stopped; nothing `selected`.
#[test]
fn kaavas_shutdown_answers_open_requests_cancelled_and_stops_the_agent() {
    let r = start(json!([init(), {"new": "ses_1"}, {"recv": "session/prompt"}, ask(2), {"sleep_ms": 60000}]));
    r.wait_state(AcpState::Idle);
    r.s.prompt("p".into(), "go".into(), r.reply());
    r.wait_state(AcpState::NeedsYou);
    r.s.shutdown();
    r.wait("the agent gone", |r| r.s.is_gone().then_some(()));
    assert_eq!(r.answers(), [json!({"jsonrpc": "2.0", "id": 2, "result": {"outcome": {"outcome": "cancelled"}}})]);
    assert_eq!(r.state(), AcpState::Ended, "an end Kaava chose, not the agent's failure");
}

/// The user's close of a tab with a request open: `cancelled` for it (never `selected`), then the
/// agent's stdin closed and the agent gone.
#[test]
fn closing_a_tab_with_a_request_open_answers_it_cancelled() {
    let r = start(json!([init(), {"new": "ses_1"}, {"recv": "session/prompt"}, ask(4)]));
    r.wait_state(AcpState::Idle);
    r.s.prompt("p".into(), "go".into(), r.reply());
    r.wait_state(AcpState::NeedsYou);
    r.s.close();
    r.wait("the agent gone", |r| r.s.is_gone().then_some(()));
    assert_eq!(r.answers(), [json!({"jsonrpc": "2.0", "id": 4, "result": {"outcome": {"outcome": "cancelled"}}})]);
    assert_eq!(r.sent("session/cancel").len(), 1);
}

/// AA6 for every known agent: its override starts the fake with exactly `[exe, …its ACP arguments]`.
#[test]
fn every_known_agent_starts_as_exactly_its_exe_and_its_acp_arguments() {
    for a in kaava_supervisor::agents::acp::ACP_ADAPTERS.iter() {
        let var = kaava_supervisor::agents::acp::known::override_var(a.0);
        let env: Vec<(std::ffi::OsString, std::ffi::OsString)> = vec![(var.into(), fake().into_os_string())];
        let l = a.resolve(&env).unwrap();
        assert_eq!(l.exe, fake());
        let r = start_with(json!([]), Open::New, l.exe.clone(), l.args.clone());
        let argv = r.wait("argv", |r| r.log().first().cloned());
        let got: Vec<String> = argv["argv"].as_array().unwrap().iter().skip(1).map(|v| v.as_str().unwrap().to_owned()).collect();
        assert_eq!(got, kaava_supervisor::agents::acp::launch::acp_args(a.0.key).unwrap(), "{}", a.0.id);
        r.s.shutdown();
    }
}

/// AA4's source half: a permission request's outcome is built only in `answer.rs` (and the Chief of
/// Staff's report field, which is no permission).
#[test]
fn the_outcome_is_built_only_in_answer_rs() {
    let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    fn walk(d: &Path, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out)
            } else if p.extension().is_some_and(|x| x == "rs") {
                out.push(p)
            }
        }
    }
    walk(&src, &mut files);
    let mut found: Vec<String> = Vec::new();
    for f in &files {
        let rel = f.strip_prefix(&src).unwrap().to_string_lossy().replace('\\', "/");
        let text = std::fs::read_to_string(f).unwrap();
        if text.contains("\"outcome\"") {
            found.push(rel);
        }
    }
    found.sort();
    assert_eq!(found, ["agents/acp/answer.rs", "cos/reports.rs"]);
    // And no timer in it: nothing there waits, sleeps or counts time.
    let answer = std::fs::read_to_string(src.join("agents/acp/answer.rs")).unwrap();
    for t in ["sleep", "Instant", "Duration", "timeout", "interval", "SystemTime"] {
        assert!(!answer.split("#[cfg(test)]").next().unwrap().contains(t), "answer.rs has {t}");
    }
}
