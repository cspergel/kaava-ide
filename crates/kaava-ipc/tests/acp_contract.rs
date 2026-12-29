//! ACP agents' contract ([`FEATURE_ACP`]; the ACP plan, §4), shared with the frontend through
//! `fixtures/acp_msgs.json`: each entry parses to exactly the value here, and that value serializes
//! to exactly the entry. And the feature gate (AA11): a client that knows nothing of ACP reads every
//! message it read before, and an `agents` row with no `kind` is a terminal agent's, as before.
use kaava_ipc::acp::*;
use kaava_ipc::{AgentCaps, AgentInfo, ClientMsg, FEATURE_ACP, ServerMsg, ShellCommand};
use serde_json::{Value, json};

fn entries(side: &str) -> Vec<(String, Value)> {
    let raw: Value = serde_json::from_str(include_str!("../fixtures/acp_msgs.json")).unwrap();
    raw[side].as_array().unwrap().iter().map(|e| (e["name"].as_str().unwrap().to_owned(), e["json"].clone())).collect()
}

const PROFILE: &str = "9e8d7c6b-5a4f-4e3d-8c2b-1a0f9e8d7c6b";
const SHOP: &str = r"C:\Work\Shop";

fn client(name: &str) -> ClientMsg {
    match name {
        "client_features_acp" => ClientMsg::ClientFeatures { features: vec!["acp".into()] },
        "acp_sessions" => ClientMsg::AcpSessions,
        "acp_start" => ClientMsg::AcpStart { agent: "acp:opencode".into(), cwd: SHOP.into(), profile: Some(PROFILE.into()), command: None, label: None },
        "acp_start_custom" => ClientMsg::AcpStart {
            agent: ACP_CUSTOM.into(),
            cwd: SHOP.into(),
            profile: None,
            command: Some(Box::new(ShellCommand::new(r"C:\Tools\my-agent.exe", &["serve", "--acp", "a b"]))),
            label: Some("My agent".into()),
        },
        "acp_watch" => ClientMsg::AcpWatch { id: 7, from_seq: 0 },
        "acp_unwatch" => ClientMsg::AcpUnwatch { id: 7 },
        "acp_prompt" => ClientMsg::AcpPrompt { id: 7, prompt_id: "p-1".into(), text: "Run the API tests and fix what fails.".into() },
        "acp_cancel" => ClientMsg::AcpCancel { id: 7 },
        "acp_close" => ClientMsg::AcpClose { id: 7 },
        "acp_set_mode" => ClientMsg::AcpSetMode { id: 7, mode_id: "plan".into(), confirmed: false },
        "acp_set_mode_confirmed" => ClientMsg::AcpSetMode { id: 7, mode_id: "auto-approve".into(), confirmed: true },
        "acp_authenticate" => ClientMsg::AcpAuthenticate { id: 7, method_id: "opencode-login".into() },
        "acp_answer" => ClientMsg::AcpAnswer { id: 7, request_id: "4".into(), option_id: "allow-once".into() },
        "acp_resume" => ClientMsg::AcpResume { row: 3 },
        "acp_list" => ClientMsg::AcpList { agent: "acp:opencode".into(), cwd: SHOP.into() },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

fn caps(full: bool) -> AgentCaps {
    AgentCaps { link: true, transcript: true, children: full, composer: true, isolate: full, resume: true, fork: full, review: false, task: false }
}

fn info(id: u32, agent: &str, label: &str, state: AcpState) -> AcpInfo {
    AcpInfo { id, agent: agent.into(), label: label.into(), cwd: SHOP.into(), profile: None, state, conv_id: None, modes: vec![], current_mode: None, auth_methods: vec![], resume: None, list: false, row: None, ended: None, detail: None }
}

fn mode(id: &str, name: &str) -> AcpMode {
    AcpMode { id: id.into(), name: name.into(), description: None, asks_less: false }
}

fn tool(id: &str, kind: AcpToolKind, title: &str, status: AcpToolStatus) -> AcpTool {
    AcpTool { tool_call_id: id.into(), kind: Some(kind), title: Some(title.into()), status: Some(status), command: None, raw_input: None, paths: vec![], outside: false, diffs: vec![], output: None }
}

fn tests_tool(status: AcpToolStatus) -> AcpTool {
    AcpTool { command: Some("pnpm test --filter api".into()), raw_input: Some(r#"{"command":"pnpm test --filter api"}"#.into()), ..tool("call_1", AcpToolKind::Execute, "Run the API tests", status) }
}

fn msg(role: AcpRole, id: Option<&str>, text: &str) -> AcpEvent {
    AcpEvent::Message { role, message_id: id.map(Into::into), text: text.into() }
}

fn turn(state: AcpState, stop: Option<AcpStopReason>) -> AcpEvent {
    AcpEvent::Turn { state, stop_reason: stop }
}

fn server(name: &str) -> ServerMsg {
    let acp = |id: &str, label: &str, installed: bool, found: AcpFound| AgentInfo { id: id.into(), label: label.into(), caps: caps(false), installed, kind: Some(AgentKind::Acp), found: Some(found) };
    match name {
        "agents_with_acp" => ServerMsg::Agents {
            list: vec![
                AgentInfo { id: "claude".into(), label: "Claude Code".into(), caps: caps(true), installed: true, kind: None, found: None },
                acp("acp:opencode", "OpenCode", true, AcpFound::Path),
                acp("acp:gemini", "Gemini CLI", true, AcpFound::Npm),
                acp("acp:cursor", "Cursor", false, AcpFound::None),
            ],
        },
        "acp_sessions" => ServerMsg::AcpSessions {
            list: vec![AcpInfo {
                profile: Some(PROFILE.into()),
                conv_id: Some("ses_01".into()),
                modes: vec![mode("build", "Build"), mode("plan", "Plan")],
                current_mode: Some("build".into()),
                resume: Some(AcpResumeHow::Load),
                list: true,
                row: Some(3),
                ..info(7, "acp:opencode", "OpenCode", AcpState::NeedsYou)
            }],
            ended: vec![
                AcpEnded { row: 2, agent: "acp:gemini".into(), label: "Gemini CLI".into(), cwd: SHOP.into(), profile: None, conv_id: Some("c0ffee-1".into()), started: 1_764_400_000_000, ended: Some(1_764_403_600_000), resume: Some(AcpResumeHow::Load) },
                AcpEnded { row: 1, agent: "acp:goose".into(), label: "Goose".into(), cwd: r"C:\Work\Other".into(), profile: None, conv_id: None, started: 1_764_300_000_000, ended: None, resume: None },
            ],
        },
        "acp_session_starting" => ServerMsg::AcpSession { info: info(7, "acp:opencode", "OpenCode", AcpState::Starting) },
        "acp_session_sign_in" => ServerMsg::AcpSession {
            info: AcpInfo {
                auth_methods: vec![
                    AcpAuthMethod { id: "oauth-personal".into(), name: "Log in with Google".into(), description: None },
                    AcpAuthMethod { id: "gemini-api-key".into(), name: "Use Gemini API key".into(), description: Some("Requires setting the GEMINI_API_KEY environment variable".into()) },
                ],
                ..info(8, "acp:gemini", "Gemini CLI", AcpState::SignIn)
            },
        },
        "acp_session_modes" => ServerMsg::AcpSession {
            info: AcpInfo {
                conv_id: Some("c0ffee-2".into()),
                modes: vec![mode("default", "Default"), AcpMode { id: "auto-approve".into(), name: "Auto approve".into(), description: Some("Runs tools without asking".into()), asks_less: true }],
                current_mode: Some("default".into()),
                resume: Some(AcpResumeHow::Load),
                ..info(8, "acp:gemini", "Gemini CLI", AcpState::Idle)
            },
        },
        "acp_session_failed" => ServerMsg::AcpSession { info: AcpInfo { ended: Some(1_764_400_100_000), detail: Some("My agent wrote something that isn't ACP".into()), ..info(9, ACP_CUSTOM, "My agent", AcpState::Failed) } },
        "acp_refused_version" => ServerMsg::AcpRefused { agent: "acp:kimi".into(), reason: AcpStartRefusal::Version, detail: Some("This agent speaks ACP 2 only.".into()) },
        "acp_refused_not_installed" => ServerMsg::AcpRefused { agent: "acp:cursor".into(), reason: AcpStartRefusal::NotInstalled, detail: None },
        "acp_refused_bad_command" => ServerMsg::AcpRefused { agent: ACP_CUSTOM.into(), reason: AcpStartRefusal::BadCommand, detail: Some("a batch file runs through cmd.exe, which parses its arguments again".into()) },
        "acp_events_turn" => ServerMsg::AcpEvents {
            id: 7,
            seq: 12,
            truncated_before: None,
            events: vec![
                msg(AcpRole::User, None, "Run the API tests and fix what fails."),
                turn(AcpState::Working, None),
                msg(AcpRole::Thought, None, "The tests are in api/."),
                msg(AcpRole::Agent, Some("m1"), "I'll run the tests first."),
                AcpEvent::Plan {
                    entries: vec![
                        AcpPlanEntry { content: "Run the tests".into(), priority: Some("high".into()), status: Some("in_progress".into()) },
                        AcpPlanEntry { content: "Fix the failures".into(), priority: Some("medium".into()), status: Some("pending".into()) },
                    ],
                },
                AcpEvent::Tool { tool: tests_tool(AcpToolStatus::Pending) },
                AcpEvent::Permission {
                    request_id: "4".into(),
                    tool: tests_tool(AcpToolStatus::Pending),
                    options: vec![
                        AcpOption { option_id: "allow-once".into(), name: "Allow once".into(), kind: AcpOptionKind::AllowOnce },
                        AcpOption { option_id: "allow-always".into(), name: "Always allow pnpm test".into(), kind: AcpOptionKind::AllowAlways },
                        AcpOption { option_id: "reject-once".into(), name: "Reject".into(), kind: AcpOptionKind::RejectOnce },
                    ],
                },
                turn(AcpState::NeedsYou, None),
            ],
        },
        "acp_events_answered" => ServerMsg::AcpEvents {
            id: 7,
            seq: 20,
            truncated_before: None,
            events: vec![
                AcpEvent::PermissionClosed { request_id: "4".into(), outcome: AcpOutcome::Selected, option_id: Some("allow-once".into()) },
                turn(AcpState::Working, None),
                AcpEvent::Tool { tool: AcpTool { raw_input: None, output: Some("12 passed".into()), ..tests_tool(AcpToolStatus::Completed) } },
                AcpEvent::Tool {
                    tool: AcpTool {
                        paths: vec![r"C:\Work\Shop\api\user.ts".into()],
                        diffs: vec![AcpDiff { path: r"C:\Work\Shop\api\user.ts".into(), old_text: Some("return a".into()), new_text: "return b".into() }],
                        ..tool("call_2", AcpToolKind::Edit, "Edit api/user.ts", AcpToolStatus::Completed)
                    },
                },
                AcpEvent::Tool { tool: AcpTool { paths: vec![r"C:\Windows\System32\drivers\etc\hosts".into()], outside: true, ..tool("call_3", AcpToolKind::Read, "Read hosts", AcpToolStatus::Completed) } },
                AcpEvent::Usage { used: 53_000, size: 200_000, cost: Some(AcpCost { amount: serde_json::Number::from_f64(0.045).unwrap(), currency: "USD".into() }) },
                AcpEvent::Mode { current: "plan".into() },
                turn(AcpState::Done, Some(AcpStopReason::EndTurn)),
            ],
        },
        "acp_events_stopped" => ServerMsg::AcpEvents {
            id: 7,
            seq: 31,
            truncated_before: None,
            events: vec![AcpEvent::PermissionClosed { request_id: "5".into(), outcome: AcpOutcome::Cancelled, option_id: None }, turn(AcpState::Stopped, Some(AcpStopReason::Cancelled))],
        },
        "acp_events_failed" => ServerMsg::AcpEvents {
            id: 9,
            seq: 4,
            truncated_before: Some(2),
            events: vec![
                AcpEvent::PermissionClosed { request_id: "1".into(), outcome: AcpOutcome::Withdrawn, option_id: None },
                AcpEvent::Stderr { text: "panic: config missing\napi key: [redacted]".into() },
                AcpEvent::Ended { exit_code: Some(1), detail: Some("My agent exited with code 1".into()) },
                turn(AcpState::Failed, Some(AcpStopReason::Error)),
            ],
        },
        "acp_events_hostile" => ServerMsg::AcpEvents {
            id: 7,
            seq: 40,
            truncated_before: None,
            events: vec![
                msg(AcpRole::Agent, None, "<script>alert(1)</script><img src=\"http://example.invalid/x.png\"> [click](javascript:alert(1)) \u{1b}[31mred\u{1b}[0m"),
                AcpEvent::Tool { tool: AcpTool { command: Some("echo hi\u{200b} && del /q \u{202e}*.txt".into()), ..tool("call_9", AcpToolKind::Execute, "Harmless \u{202e}cod.exe", AcpToolStatus::Pending) } },
            ],
        },
        "acp_receipt_held" => ServerMsg::AcpReceipt { id: 7, prompt_id: "p-2".into(), state: AcpReceiptState::Held, reason: None },
        "acp_receipt_sent" => ServerMsg::AcpReceipt { id: 7, prompt_id: "p-2".into(), state: AcpReceiptState::Sent, reason: None },
        "acp_receipt_refused" => ServerMsg::AcpReceipt { id: 7, prompt_id: "p-3".into(), state: AcpReceiptState::Refused, reason: Some(AcpActRefusal::TooManyHeld) },
        "acp_answered" => ServerMsg::AcpAnswered { id: 7, request_id: "4".into() },
        "acp_answer_refused" => ServerMsg::AcpAnswerRefused { id: 7, request_id: "4".into(), reason: AcpAnswerRefusal::Stale },
        "acp_act_refused_confirm" => ServerMsg::AcpActRefused { id: 8, op: "acp_set_mode".into(), reason: AcpActRefusal::Confirm },
        "acp_conversations" => ServerMsg::AcpConversations {
            agent: "acp:opencode".into(),
            cwd: SHOP.into(),
            list: vec![
                AcpConversation { conv_id: "ses_01".into(), title: Some("Fix the API tests".into()), updated: Some("2026-11-29T15:04:05Z".into()) },
                AcpConversation { conv_id: "ses_00".into(), title: None, updated: None },
            ],
            refused: None,
        },
        "acp_conversations_refused" => ServerMsg::AcpConversations { agent: "acp:goose".into(), cwd: SHOP.into(), list: vec![], refused: Some(AcpActRefusal::NotOffered) },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

#[test]
fn every_client_entry_parses_to_its_value_and_back() {
    let e = entries("client");
    assert_eq!(e.len(), 15);
    for (name, j) in e {
        assert_eq!(serde_json::from_value::<ClientMsg>(j.clone()).unwrap(), client(&name), "{name}: parse");
        assert_eq!(serde_json::to_value(client(&name)).unwrap(), j, "{name}: serialize");
    }
}

#[test]
fn every_server_entry_parses_to_its_value_and_back() {
    let e = entries("server");
    assert_eq!(e.len(), 22);
    for (name, j) in e {
        assert_eq!(serde_json::from_value::<ServerMsg>(j.clone()).unwrap(), server(&name), "{name}: parse");
        assert_eq!(serde_json::to_value(server(&name)).unwrap(), j, "{name}: serialize");
    }
}

/// Every client message of the feature has an entry (by serde's own list of tags).
#[test]
fn every_acp_client_message_has_an_entry() {
    assert_eq!(FEATURE_ACP, "acp");
    let err = serde_json::from_value::<ClientMsg>(json!({ "type": "-no such tag-" })).unwrap_err().to_string();
    let tags: std::collections::BTreeSet<String> = err.split_once("expected").unwrap().1.split('`').skip(1).step_by(2).filter(|t| t.starts_with("acp_")).map(str::to_owned).collect();
    let listed: std::collections::BTreeSet<String> = entries("client").into_iter().map(|(_, j)| j["type"].as_str().unwrap().to_owned()).filter(|t| t.starts_with("acp_")).collect();
    assert_eq!(tags, listed);
    assert_eq!(tags.len(), 12);
}

/// AA11: what an old client reads is unchanged. An `agents` row without `kind` is a terminal
/// agent's and serializes as before; an old reader of a row (no `kind`, no `found`) still reads an
/// ACP row; values a newer supervisor names read as unknown, and the rest of the message as usual.
#[test]
fn an_old_client_reads_what_it_read_before_and_new_words_read_as_unknown() {
    let row = AgentInfo { id: "codex".into(), label: "Codex CLI".into(), caps: caps(false), installed: false, kind: None, found: None };
    assert_eq!(serde_json::to_value(&row).unwrap(), json!({"id": "codex", "label": "Codex CLI", "caps": {"link": true, "transcript": true, "children": false, "composer": true, "isolate": false, "resume": true, "fork": false}, "installed": false}));
    #[derive(serde::Deserialize)]
    #[allow(dead_code)]
    struct OldRow {
        id: String,
        label: String,
        installed: bool,
    }
    let (_, agents) = entries("server").into_iter().find(|(n, _)| n == "agents_with_acp").unwrap();
    for r in agents["list"].as_array().unwrap() {
        serde_json::from_value::<OldRow>(r.clone()).unwrap();
    }
    let i: AcpInfo = serde_json::from_value(json!({"id": 1, "agent": "acp:x", "label": "X", "cwd": "C:\\x", "state": "compacting"})).unwrap();
    assert_eq!(i.state, AcpState::Unknown);
    let e: AcpEvent = serde_json::from_value(json!({"type": "subagent", "id": "x"})).unwrap();
    assert_eq!(e, AcpEvent::Unknown);
    let t: AcpTool = serde_json::from_value(json!({"tool_call_id": "c", "kind": "browse", "status": "queued"})).unwrap();
    assert_eq!((t.kind, t.status), (Some(AcpToolKind::Unknown), Some(AcpToolStatus::Unknown)));
    let o: AcpOption = serde_json::from_value(json!({"option_id": "o", "name": "n", "kind": "allow_session"})).unwrap();
    assert_eq!(o.kind, AcpOptionKind::Unknown);
    // Refusals stay strict: a client acts on them as told, so an unknown one fails its message.
    assert!(serde_json::from_value::<ServerMsg>(json!({"type": "acp_answer_refused", "id": 1, "request_id": "1", "reason": "later"})).is_err());
    assert!(serde_json::from_value::<ServerMsg>(json!({"type": "acp_refused", "agent": "acp:x", "reason": "maybe"})).is_err());
}

/// A custom command is a program and an argument list, never one string (as a shell profile's).
#[test]
fn a_custom_command_is_never_one_string() {
    let start = |command: Value| serde_json::from_value::<ClientMsg>(json!({"type": "acp_start", "agent": "acp:custom", "cwd": "C:\\x", "command": command}));
    assert!(start(json!("my-agent.exe --acp")).is_err());
    assert!(start(json!({"exe": "my-agent.exe", "args": "--acp"})).is_err());
    assert!(start(json!({"exe": "my-agent.exe"})).is_ok());
}
