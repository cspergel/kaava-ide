//! The agents' messages' contract ([`FEATURE_AGENTS`]; the adapters plan, §4), shared with the
//! frontend through `fixtures/agents_msgs.json`: each entry parses to exactly the value here, and
//! that value serializes to exactly the entry. And P11: a Codex tab is a shell to a client that
//! knows no agents (an old `SessionInfo` parses it, no enum value is new).
use kaava_ipc::{AgentCaps, AgentInfo, ClientMsg, FEATURE_AGENTS, Program, ServerMsg, SessionInfo};
use serde_json::Value;

fn entries(side: &str) -> Vec<(String, Value)> {
    let raw: Value = serde_json::from_str(include_str!("../fixtures/agents_msgs.json")).unwrap();
    raw[side].as_array().unwrap().iter().map(|e| (e["name"].as_str().unwrap().to_owned(), e["json"].clone())).collect()
}

fn codex_tab() -> SessionInfo {
    SessionInfo { session_id: 3, title: "S03 · Codex CLI".into(), program: Program::Shell, alive: true, exit_code: None, cwd: Some(r"C:\Work\Shop".into()), key: None, restored: None, save_screen: None, worktree: None, held: None, profile: None, started_from: None, agent: Some("codex".into()) }
}

fn client(name: &str) -> ClientMsg {
    match name {
        "agents" => ClientMsg::Agents,
        "spawn_agent" => ClientMsg::SpawnAgent { agent: "codex".into(), cwd: Some(r"C:\Work\Shop".into()), cols: 120, rows: 30, profile: None, text: None, model: None },
        "spawn_agent_profiled" => ClientMsg::SpawnAgent { agent: "codex".into(), cwd: None, cols: 80, rows: 24, profile: Some("default".into()), text: None, model: None },
        "spawn_agent_first" => ClientMsg::SpawnAgent { agent: "claude".into(), cwd: None, cols: 80, rows: 24, profile: None, text: Some("Fix it.".into()), model: Some("claude-opus-5-6".into()) },
        "spawn_review" => ClientMsg::SpawnReview { agent: "codex".into(), cwd: Some(r"C:\Work\Shop".into()), cols: 60, rows: 30, text: "Review this.".into() },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

#[test]
fn a_reviews_question_is_no_flag_and_fits_a_command_line() {
    use kaava_ipc::{MAX_REVIEW_ASK, review_ask_ok};
    assert!(review_ask_ok("Review this.\n- a list is fine after the first words"));
    for bad in ["", " \n", "--dangerously-skip-permissions", "  -c x=1", "a\0b"] {
        assert!(!review_ask_ok(bad), "{bad:?}");
    }
    assert!(review_ask_ok(&"x".repeat(MAX_REVIEW_ASK)));
    assert!(!review_ask_ok(&"x".repeat(MAX_REVIEW_ASK + 1)));
    assert!(!review_ask_ok(&"\u{1f600}".repeat(MAX_REVIEW_ASK / 2 + 1)), "counted as Windows counts");
}

#[test]
fn a_new_tabs_model_is_a_name_and_no_flag() {
    assert_eq!(kaava_ipc::FEATURE_SPAWN_FIRST, "spawn_first");
    for ok in ["m", "claude-opus-5-6", "gpt-6.3", "a_B", &"x".repeat(64)] {
        assert!(kaava_ipc::spawn_model_ok(ok), "{ok}");
    }
    for bad in ["", "-m", "--model", "a b", "a\n", "a/b", "a\"b", "opus[1m]", "é", &"x".repeat(65)] {
        assert!(!kaava_ipc::spawn_model_ok(bad), "{bad:?}");
    }
}

fn server(name: &str) -> ServerMsg {
    let caps = |all: bool| AgentCaps { link: true, transcript: all, children: all, composer: all, isolate: all, resume: true, fork: true, review: false, task: false };
    match name {
        "agents" => ServerMsg::Agents {
            list: vec![
                AgentInfo { id: "claude".into(), label: "Claude Code".into(), caps: caps(true), installed: true, kind: None, found: None },
                AgentInfo { id: "codex".into(), label: "Codex CLI".into(), caps: caps(false), installed: false, kind: None, found: None },
            ],
        },
        "spawned_codex" => ServerMsg::Spawned { session: codex_tab() },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

#[test]
fn every_entry_parses_to_its_value_and_back() {
    for (name, json) in entries("client") {
        assert_eq!(serde_json::from_value::<ClientMsg>(json.clone()).unwrap(), client(&name), "{name}");
        assert_eq!(serde_json::to_value(client(&name)).unwrap(), json, "{name}");
    }
    for (name, json) in entries("server") {
        assert_eq!(serde_json::from_value::<ServerMsg>(json.clone()).unwrap(), server(&name), "{name}");
        assert_eq!(serde_json::to_value(server(&name)).unwrap(), json, "{name}");
    }
}

/// P11: a Codex tab to a client that knows no agents: `program: "shell"`, its `agent` an unknown
/// field it ignores. A Claude tab and a shell send no `agent` at all (their bytes as before).
#[test]
fn a_codex_tab_is_a_shell_to_an_old_client_and_others_send_no_agent() {
    #[derive(serde::Deserialize, Debug, PartialEq)]
    struct V1SessionInfo {
        session_id: u32,
        title: String,
        program: Program,
        alive: bool,
        exit_code: Option<u32>,
    }
    let wire = serde_json::to_value(codex_tab()).unwrap();
    let old: V1SessionInfo = serde_json::from_value(wire.clone()).unwrap();
    assert_eq!(old.program, Program::Shell);
    assert_eq!(wire["program"], "shell");
    let claude = SessionInfo { program: Program::Claude, agent: None, title: "S01 · Claude Code".into(), ..codex_tab() };
    assert!(serde_json::to_value(claude).unwrap().get("agent").is_none());
    assert_eq!(FEATURE_AGENTS, "agents");
}
