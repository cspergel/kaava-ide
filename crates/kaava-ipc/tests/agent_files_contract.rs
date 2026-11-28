//! Per-agent models through approved subagent files ([`FEATURE_AGENT_FILES`]; "Decided 2026-11-28
//! (the user)"): the messages' contract, shared with the frontend through
//! `fixtures/agent_files_msgs.json`. Each entry parses to exactly the value here, and that value
//! serializes to exactly the entry (but a reason this build doesn't know, which reads `unknown`).
use kaava_ipc::{
    ClientMsg, FEATURE_AGENT_FILES, ServerMsg,
    agent_files::{AgentFileChange, AgentFilesPreview, AgentFilesRefusal, AgentFilesWrite, ApprovedFile, FileAction},
    playbooks::{Effort, SubagentPick, TeamLimits, TeamNode, TeamSpec},
    project_model::{ClaudeSettingKey, DiffLine, GitIgnore, SettingPreview},
};
use serde_json::Value;

fn entries(side: &str) -> Vec<(String, Value)> {
    let raw: Value = serde_json::from_str(include_str!("../fixtures/agent_files_msgs.json")).unwrap();
    raw[side].as_array().unwrap().iter().map(|e| (e["name"].as_str().unwrap().to_owned(), e["json"].clone())).collect()
}

const SHOP: &str = r"C:\Work\Shop";
const TOKEN: &str = "0b6f2c1e-8d1a-4c3e-9f00-1234567890ab";
const TEXT: &str = "---\nname: kaava-researcher\n---\n";

fn line(op: &str, text: &str) -> DiffLine {
    DiffLine { op: op.into(), text: text.into() }
}

fn client(name: &str) -> ClientMsg {
    match name {
        "agent_files" => ClientMsg::AgentFiles { project: SHOP.into() },
        "agent_files_preview" => ClientMsg::AgentFilesPreview {
            project: SHOP.into(),
            team: Some(Box::new(TeamSpec {
                name: "Shop".into(),
                lead: TeamNode {
                    label: "Lead".into(),
                    model: Some("opus".into()),
                    effort: Some(Effort::High),
                    subagent_model: Some("opus".into()),
                    subagent_effort: Some(Effort::Medium),
                    subagents: vec!["Researcher".into()],
                    picks: vec![SubagentPick { model: Some("haiku".into()), effort: Some(Effort::Low), ..Default::default() }],
                    tab: true,
                    worktree: false,
                    role: None,
                    notes: None,
                    models: None,
                    budget: None,
                    allowed: vec![],
                },
                teams: vec![],
                limits: TeamLimits { total: 6, parallel: 3 },
                agent_files: true,
                architect: None,
                leeway: None,
                cos: None,
            })),
            isolate: true,
            undo: None,
            effort_only: false,
            lead: None,
        },
        "agent_files_undo" => ClientMsg::AgentFilesPreview { project: SHOP.into(), team: None, isolate: false, undo: Some(4), effort_only: false, lead: None },
        "agent_files_effort_back" => ClientMsg::AgentFilesPreview { project: SHOP.into(), team: None, isolate: false, undo: Some(4), effort_only: true, lead: None },
        "agent_files_write" => ClientMsg::AgentFilesWrite { token: TOKEN.into(), files: vec![ApprovedFile { file: "kaava-researcher.md".into(), text: TEXT.into() }, ApprovedFile { file: "kaava-old.md".into(), text: String::new() }], mirror_files: vec![] },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

fn server(name: &str) -> ServerMsg {
    match name {
        "agent_files" => ServerMsg::AgentFiles {
            project: SHOP.into(),
            files: vec![".gitignore".into(), "kaava-researcher.md".into()],
            writes: vec![AgentFilesWrite { id: 4, project: SHOP.into(), files: vec![".gitignore".into(), "kaava-researcher.md".into()], at: 1_795_700_100_000, undoable: true, undoes: None }],
            setting: Some(r"effortLevel is now high in C:\Work\Shop\.claude\settings.local.json".into()),
            effort_back: Some(4),
        },
        // An undo: the files and the lead's effortLevel back, one preview (its setting the undo of
        // the Approve's settings write).
        "agent_files_undo_preview" => ServerMsg::AgentFilesPreview {
            preview: Box::new(AgentFilesPreview {
                token: "2b6f2c1e-8d1a-4c3e-9f00-1234567890ab".into(),
                project: SHOP.into(),
                folder: r"C:\Work\Shop\.claude\agents\kaava".into(),
                files: vec![AgentFileChange { file: "kaava-researcher.md".into(), agent: Some("kaava-researcher".into()), action: FileAction::Remove, text: String::new(), diff: vec![line("-", "---")] }],
                unchanged: vec![],
                setting: Some(SettingPreview {
                    token: "3b6f2c1e-8d1a-4c3e-9f00-1234567890ab".into(),
                    project: SHOP.into(),
                    file: r"C:\Work\Shop\.claude\settings.local.json".into(),
                    key: ClaudeSettingKey::EffortLevel,
                    value: Some("low".into()),
                    creates: false,
                    diff: vec![line("-", "  \"effortLevel\": \"high\""), line("+", "  \"effortLevel\": \"low\"")],
                    undo: Some(9),
                    removes: false,
                    git: GitIgnore::Ignored,
                    expires_at: 1_795_700_400_000,
                }),
                setting_note: None,
                undo: Some(4),
                git: GitIgnore::Ignored,
                expires_at: 1_795_700_400_000,
                mirror: None,
            }),
        },
        "agent_files_preview" => ServerMsg::AgentFilesPreview {
            preview: Box::new(AgentFilesPreview {
                token: TOKEN.into(),
                project: SHOP.into(),
                folder: r"C:\Work\Shop\.claude\agents\kaava".into(),
                files: vec![
                    AgentFileChange { file: "kaava-researcher.md".into(), agent: Some("kaava-researcher".into()), action: FileAction::Create, text: TEXT.into(), diff: vec![line("+", "---"), line("+", "name: kaava-researcher"), line("+", "---")] },
                    AgentFileChange { file: "kaava-old.md".into(), agent: Some("kaava-old".into()), action: FileAction::Remove, text: String::new(), diff: vec![line("-", "---")] },
                ],
                unchanged: vec![".gitignore".into()],
                setting: Some(SettingPreview {
                    token: "1b6f2c1e-8d1a-4c3e-9f00-1234567890ab".into(),
                    project: SHOP.into(),
                    file: r"C:\Work\Shop\.claude\settings.local.json".into(),
                    key: ClaudeSettingKey::EffortLevel,
                    value: Some("high".into()),
                    creates: true,
                    diff: vec![line("+", "{")],
                    undo: None,
                    removes: false,
                    git: GitIgnore::Ignored,
                    expires_at: 1_795_700_400_000,
                }),
                setting_note: None,
                undo: None,
                git: GitIgnore::NotIgnored,
                expires_at: 1_795_700_400_000,
                mirror: None,
            }),
        },
        "agent_files_refused" => ServerMsg::AgentFilesRefused { reason: AgentFilesRefusal::Foreign, message: r"C:\Work\Shop\.claude\agents\kaava\kaava-api.md is there and Kaava didn't write it".into() },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

#[test]
fn the_agent_files_messages_match_the_shared_fixture_both_ways() {
    assert_eq!(FEATURE_AGENT_FILES, "agent_files");
    for (name, j) in entries("client") {
        assert_eq!(serde_json::from_value::<ClientMsg>(j.clone()).unwrap_or_else(|e| panic!("{name}: {e}")), client(&name), "{name}: parse");
        assert_eq!(serde_json::to_value(client(&name)).unwrap(), j, "{name}: serialize");
    }
    for (name, j) in entries("server") {
        if name == "agent_files_refused_unknown" {
            // A reason a newer supervisor adds reads `unknown`, never an error.
            assert_eq!(serde_json::from_value::<ServerMsg>(j).unwrap(), ServerMsg::AgentFilesRefused { reason: AgentFilesRefusal::Unknown, message: "m".into() });
            continue;
        }
        assert_eq!(serde_json::from_value::<ServerMsg>(j.clone()).unwrap_or_else(|e| panic!("{name}: {e}")), server(&name), "{name}: parse");
        assert_eq!(serde_json::to_value(server(&name)).unwrap(), j, "{name}: serialize");
    }
}

/// The new team fields are optional and absent when empty: an older team reads as before, and a
/// team without them writes none of them.
#[test]
fn a_team_without_picks_or_agent_files_reads_and_writes_as_before() {
    let t: TeamSpec = serde_json::from_value(serde_json::json!({"name": "T", "lead": {"label": "L", "subagents": ["a"]}, "limits": {"total": 1, "parallel": 1}})).unwrap();
    assert!(t.lead.picks.is_empty() && !t.agent_files);
    let back = serde_json::to_value(&t).unwrap();
    assert!(back.get("agent_files").is_none() && back["lead"].get("picks").is_none(), "{back}");
}
