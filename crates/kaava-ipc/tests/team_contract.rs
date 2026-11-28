//! Team Builder's messages and fields ("Decided 2026-11-27 (the user): Team Builder and the Opus team
//! preset"), through `fixtures/team_msgs.json`: each entry parses to exactly the value here, and
//! that value serializes to exactly the entry. The new fields of existing messages are optional
//! and absent when empty, so a client that knows none of them reads every older message as before.
use kaava_ipc::{
    ClientMsg, ServerMsg,
    playbooks::{Effort, EnvLine, NewTab, PlannedStep, PlaybookInfo, PlaybookStep, Recipient, StepMode, SubagentPick, TeamLimits, TeamNode, TeamSpec},
};
use serde_json::{Value, json};

fn entries(side: &str) -> Vec<(String, Value)> {
    let raw: Value = serde_json::from_str(include_str!("../fixtures/team_msgs.json")).unwrap();
    raw[side].as_array().unwrap().iter().map(|e| (e["name"].as_str().unwrap().to_owned(), e["json"].clone())).collect()
}

fn node(label: &str) -> TeamNode {
    TeamNode { label: label.into(), model: None, effort: None, subagent_model: None, subagent_effort: None, subagents: vec![], picks: vec![], tab: false, worktree: false, role: None, notes: None, models: None, budget: None, allowed: vec![] }
}

fn opus(label: &str, effort: Effort, sub: Effort) -> TeamNode {
    TeamNode { model: Some("opus".into()), effort: Some(effort), subagent_model: Some("opus".into()), subagent_effort: Some(sub), tab: true, ..node(label) }
}

fn client(name: &str) -> ClientMsg {
    match name {
        "team_reply" => ClientMsg::TeamReply { session_id: 3, after: 1_795_700_000_000 },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

fn lead_step() -> PlaybookStep {
    PlaybookStep { id: "lead".into(), to: "new".into(), mode: StepMode::Ask, effort: Effort::High, when: "now".into(), text: "You lead.".into(), count: None, root: None, profile: None, model: Some("opus".into()), subagent_model: Some("opus".into()), subagent_effort: Some(Effort::Medium), agent_files: false }
}

fn server(name: &str) -> ServerMsg {
    match name {
        "team_reply" => ServerMsg::TeamReply {
            session_id: 3,
            text: Some(r#"{"schema": "kaava.team/1"}"#.into()),
            at: Some(1_795_700_060_000),
            team: Some(Box::new(TeamSpec {
                name: "Opus lead + Opus team".into(),
                lead: TeamNode { subagents: vec!["Researcher".into()], ..opus("Lead", Effort::High, Effort::Medium) },
                teams: vec![
                    TeamNode { subagents: vec!["API".into(), "Database".into()], picks: vec![SubagentPick { model: Some("haiku".into()), effort: Some(Effort::Xhigh), ..Default::default() }], worktree: true, ..opus("Backend lead", Effort::Xhigh, Effort::Low) },
                    node("Planning lead"),
                ],
                limits: TeamLimits { total: 8, parallel: 3 },
                agent_files: true,
                architect: None,
                leeway: None,
                cos: None,
            })),
            line: None,
            column: None,
            message: None,
        },
        "team_reply_refused" => ServerMsg::TeamReply { session_id: 3, text: Some(r#"{"schema": "kaava.team/1", "name": "T"}"#.into()), at: Some(1_795_700_060_000), team: None, line: Some(1), column: Some(40), message: Some("missing field `lead`".into()) },
        "team_reply_none" => ServerMsg::TeamReply { session_id: 3, text: None, at: None, team: None, line: None, column: None, message: None },
        "playbooks" => ServerMsg::Playbooks {
            list: vec![PlaybookInfo {
                id: "pb-0a1b2c3d4e5f".into(),
                name: "Opus lead + Opus team".into(),
                steps: vec![lead_step()],
                builtin: false,
                updated: 1_795_700_000_000,
                project: Some(r"C:\Work\App".into()),
                team: Some(Box::new(TeamSpec { name: "Opus lead + Opus team".into(), lead: opus("Lead", Effort::High, Effort::Medium), teams: vec![], limits: TeamLimits { total: 6, parallel: 3 }, agent_files: false, architect: None, leeway: None, cos: None })),
            }],
        },
        "run_plan" => {
            let s = lead_step();
            let line = |n: &str, v: Option<&str>| EnvLine { name: n.into(), value: v.map(Into::into) };
            ServerMsg::RunPlan {
                plan_id: "p0123456789ab".into(),
                project: r"C:\Work\App".into(),
                name: "Opus lead + Opus team".into(),
                goal: String::new(),
                new_tabs: 1,
                steps: vec![PlannedStep {
                    id: s.id,
                    to: vec![Recipient { session_id: None, new: Some(NewTab { root: r"C:\Work\App".into(), profile: None, isolated: None }), permission_mode: None }],
                    mode: s.mode,
                    effort: s.effort,
                    when: s.when,
                    text: s.text,
                    refused: None,
                    model: s.model,
                    subagent_model: s.subagent_model,
                    subagent_effort: s.subagent_effort,
                    env: vec![line("ANTHROPIC_MODEL", Some("opus")), line("CLAUDE_CODE_EFFORT_LEVEL", None), line("CLAUDE_CODE_SUBAGENT_MODEL", Some("opus")), line("CLAUDE_CODE_SUBAGENT_EFFORT", Some("medium"))],
                }],
                shared_copy: vec![],
            }
        }
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

#[test]
fn the_team_messages_match_the_shared_fixture_both_ways() {
    for (name, j) in entries("client") {
        assert_eq!(serde_json::from_value::<ClientMsg>(j.clone()).unwrap_or_else(|e| panic!("{name}: {e}")), client(&name), "{name}: parse");
        assert_eq!(serde_json::to_value(client(&name)).unwrap(), j, "{name}: serialize");
    }
    for (name, j) in entries("server") {
        assert_eq!(serde_json::from_value::<ServerMsg>(j.clone()).unwrap_or_else(|e| panic!("{name}: {e}")), server(&name), "{name}: parse");
        assert_eq!(serde_json::to_value(server(&name)).unwrap(), j, "{name}: serialize");
    }
}

/// `xhigh` is a word on the wire now; an effort a newer supervisor adds still reads `unknown`; a
/// node's team fields are optional, so an older playbook list reads as before.
#[test]
fn xhigh_is_taken_and_new_words_still_read_as_unknown() {
    assert_eq!(serde_json::from_value::<Effort>(json!("xhigh")).unwrap(), Effort::Xhigh);
    assert_eq!(serde_json::to_value(Effort::Xhigh).unwrap(), json!("xhigh"));
    assert_eq!(serde_json::from_value::<Effort>(json!("ultra")).unwrap(), Effort::Unknown);
    let n: TeamNode = serde_json::from_value(json!({"label": "Lead"})).unwrap();
    assert_eq!(n, node("Lead"));
    assert!(serde_json::from_value::<TeamSpec>(json!({"name": "T", "lead": {"label": "L"}})).is_err(), "limits are required");
    let step: PlaybookStep = serde_json::from_value(json!({"id": "a", "to": "lead", "mode": "ask", "effort": "low", "when": "now", "text": "t"})).unwrap();
    assert_eq!((step.subagent_model, step.subagent_effort), (None, None));
}
