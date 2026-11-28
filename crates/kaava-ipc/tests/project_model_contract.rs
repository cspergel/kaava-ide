//! A project's model and effort, and the approved settings write ([`FEATURE_PROJECT_MODEL`]; the
//! adapters plan, "Decided 2026-11-27"): the messages' contract, shared with the frontend through
//! `fixtures/project_model_msgs.json`. Each entry parses to exactly the value here, and that value
//! serializes to exactly the entry.
use kaava_ipc::{
    ClientMsg, FEATURE_PROJECT_MODEL, ServerMsg,
    project_model::{ClaudeSettingKey, DiffLine, GitIgnore, ModelChoice, ProjectModel, ProjectModelRefusal, SettingPreview, SettingWrite},
};
use serde_json::{Value, json};

fn entries(side: &str) -> Vec<(String, Value)> {
    let raw: Value = serde_json::from_str(include_str!("../fixtures/project_model_msgs.json")).unwrap();
    raw[side].as_array().unwrap().iter().map(|e| (e["name"].as_str().unwrap().to_owned(), e["json"].clone())).collect()
}

const SHOP: &str = r"C:\Work\Shop";
const FILE: &str = r"C:\Work\Shop\.claude\settings.local.json";
const TOKEN: &str = "0b6f2c1e-8d1a-4c3e-9f00-1234567890ab";

fn line(op: &str, text: &str) -> DiffLine {
    DiffLine { op: op.into(), text: text.into() }
}

fn client(name: &str) -> ClientMsg {
    match name {
        "project_models" => ClientMsg::ProjectModels { project: None },
        "project_models_for" => ClientMsg::ProjectModels { project: Some(SHOP.into()) },
        "project_model_set" => ClientMsg::ProjectModelSet { project: SHOP.into(), model: Some("opus".into()), effort: Some("high".into()) },
        "project_model_clear" => ClientMsg::ProjectModelSet { project: SHOP.into(), model: None, effort: None },
        "claude_setting_preview" => ClientMsg::ClaudeSettingPreview { project: SHOP.into(), key: ClaudeSettingKey::EffortLevel, value: Some("high".into()), undo: None },
        "claude_setting_remove" => ClientMsg::ClaudeSettingPreview { project: SHOP.into(), key: ClaudeSettingKey::EffortLevel, value: None, undo: None },
        "claude_setting_undo" => ClientMsg::ClaudeSettingPreview { project: SHOP.into(), key: ClaudeSettingKey::EffortLevel, value: None, undo: Some(1) },
        "claude_setting_write" => ClientMsg::ClaudeSettingWrite { token: TOKEN.into() },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

fn server(name: &str) -> ServerMsg {
    match name {
        "project_models" => ServerMsg::ProjectModels {
            list: vec![
                ProjectModel { profile_sets: vec!["ANTHROPIC_MODEL".into()], settings_win: vec!["CLAUDE_CODE_EFFORT_LEVEL".into()], local_effort: Some("medium".into()), ..ProjectModel::new(SHOP, Some("opus"), Some("high")) },
                ProjectModel::new(r"C:\Work\Blog", None, None),
            ],
            models: vec![ModelChoice { id: "opus".into(), label: "Opus: the latest Opus, for complex reasoning".into() }, ModelChoice { id: "claude-opus-5-5".into(), label: "Opus 5.5, pinned".into() }],
            efforts: ["low", "medium", "high", "xhigh", "max"].map(String::from).to_vec(),
            writes: vec![SettingWrite { id: 1, project: SHOP.into(), file: FILE.into(), key: ClaudeSettingKey::EffortLevel, before: None, after: Some("\"high\"".into()), at: 1_795_700_000_000, undoable: true, undoes: None }],
        },
        "project_model_refused" => ServerMsg::ProjectModelRefused { reason: ProjectModelRefusal::Malformed, message: format!("{FILE} isn't valid JSON (line 3, column 1): Kaava leaves it as it is") },
        "claude_setting_preview" => ServerMsg::ClaudeSettingPreview {
            preview: SettingPreview {
                token: TOKEN.into(),
                project: SHOP.into(),
                file: FILE.into(),
                key: ClaudeSettingKey::EffortLevel,
                value: Some("high".into()),
                creates: false,
                diff: vec![line(" ", "  \"permissions\": { \"allow\": [] },"), line("-", "  \"effortLevel\": \"low\""), line("+", "  \"effortLevel\": \"high\"")],
                undo: None,
                removes: false,
                git: GitIgnore::NotIgnored,
                expires_at: 1_795_700_300_000,
            },
        },
        "claude_setting_preview_new" => ServerMsg::ClaudeSettingPreview {
            preview: SettingPreview {
                token: "8a7b6c5d-4e3f-4a1b-8c9d-0e1f2a3b4c5d".into(),
                project: r"C:\Work\Blog".into(),
                file: r"C:\Work\Blog\.claude\settings.local.json".into(),
                key: ClaudeSettingKey::EffortLevel,
                value: Some("medium".into()),
                creates: true,
                diff: vec![line("+", "{"), line("+", "  \"effortLevel\": \"medium\""), line("+", "}")],
                undo: None,
                removes: false,
                git: GitIgnore::Ignored,
                expires_at: 1_795_700_300_000,
            },
        },
        "claude_setting_preview_undo" => ServerMsg::ClaudeSettingPreview {
            preview: SettingPreview {
                token: "5c4b3a29-1807-4f6e-9d5c-4b3a29180716".into(),
                project: SHOP.into(),
                file: FILE.into(),
                key: ClaudeSettingKey::EffortLevel,
                value: None,
                creates: false,
                diff: vec![line("-", "{"), line("-", "  \"effortLevel\": \"high\""), line("-", "}")],
                undo: Some(1),
                removes: true,
                git: GitIgnore::Ignored,
                expires_at: 1_795_700_300_000,
            },
        },
        "claude_setting_written" => ServerMsg::ClaudeSettingWritten { write: SettingWrite { id: 2, project: SHOP.into(), file: FILE.into(), key: ClaudeSettingKey::EffortLevel, before: Some("\"low\"".into()), after: Some("\"high\"".into()), at: 1_795_700_100_000, undoable: false, undoes: None } },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

#[test]
fn every_client_entry_parses_to_its_value_and_back() {
    let e = entries("client");
    assert_eq!(e.len(), 8);
    for (name, j) in e {
        assert_eq!(serde_json::from_value::<ClientMsg>(j.clone()).unwrap(), client(&name), "{name}: parse");
        assert_eq!(serde_json::to_value(client(&name)).unwrap(), j, "{name}: serialize");
    }
}

#[test]
fn every_server_entry_parses_to_its_value_and_back() {
    let e = entries("server");
    assert_eq!(e.len(), 6);
    for (name, j) in e {
        assert_eq!(serde_json::from_value::<ServerMsg>(j.clone()).unwrap(), server(&name), "{name}: parse");
        assert_eq!(serde_json::to_value(server(&name)).unwrap(), j, "{name}: serialize");
    }
}

/// The one key that can be asked for is `effortLevel`; any other key is no message at all, so a
/// client can't ask for a write of `model`, `env` or `permissions`.
#[test]
fn only_effort_level_can_be_asked_for_and_every_refusal_has_its_name() {
    assert_eq!(FEATURE_PROJECT_MODEL, "project_model");
    assert_eq!(ClaudeSettingKey::EffortLevel.json_key(), "effortLevel");
    for key in ["model", "env", "permissions", "effort_level", "EffortLevel", "hooks"] {
        let m = json!({ "type": "claude_setting_preview", "project": SHOP, "key": key, "value": "high" });
        assert!(serde_json::from_value::<ClientMsg>(m).is_err(), "{key} parsed");
    }
    for (r, j) in [
        (ProjectModelRefusal::BadValue, "bad_value"),
        (ProjectModelRefusal::NotAFolder, "not_a_folder"),
        (ProjectModelRefusal::Malformed, "malformed"),
        (ProjectModelRefusal::Committed, "committed"),
        (ProjectModelRefusal::NotProjectLocal, "not_project_local"),
        (ProjectModelRefusal::Stale, "stale"),
        (ProjectModelRefusal::WriteFailed, "write_failed"),
    ] {
        assert_eq!(serde_json::to_value(r).unwrap(), json!(j));
    }
    assert!(serde_json::from_value::<ProjectModelRefusal>(json!("busy")).is_err(), "a refusal stays strict");
    // Git's answer is descriptive: a value this build doesn't know reads as unknown.
    assert_eq!(serde_json::from_value::<GitIgnore>(json!("sparse")).unwrap(), GitIgnore::Unknown);
}
