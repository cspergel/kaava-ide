//! Launch profiles' and the key store's messages' contract ([`FEATURE_PROFILES`]; the adapters
//! plan, §4), shared with the frontend through `fixtures/profiles_msgs.json`: each entry parses to
//! exactly the value here, and that value serializes to exactly the entry. In a file of its own, so
//! the other fixture files' counts stay as they are. And P12's schema test: no message to a client
//! can carry a key's value.
use kaava_ipc::{
    ClientMsg, FEATURE_PROFILES, Profile, ProfileRefusal, ProfileTemplate, ProfileVar, ProjectProfile, Program, ResumeMode, ResumeRefusal, SecretInfo, SecretText, ServerMsg, SessionInfo, TabProfile, TemplateConfig, TemplateVar,
    YOUR_ENVIRONMENT,
};
use serde_json::{Value, json};

fn entries(side: &str) -> Vec<(String, Value)> {
    let raw: Value = serde_json::from_str(include_str!("../fixtures/profiles_msgs.json")).unwrap();
    raw[side].as_array().unwrap().iter().map(|e| (e["name"].as_str().unwrap().to_owned(), e["json"].clone())).collect()
}

const DS: &str = "5d0e3c1b-2a4f-4e6d-9b8c-7a6f5e4d3c2b";
const BR: &str = "8a7b6c5d-4e3f-4a1b-8c9d-0e1f2a3b4c5d";
const SHOP: &str = r"C:\Work\Shop";

fn deepseek(id: &str) -> Profile {
    Profile {
        id: id.into(),
        name: "DeepSeek".into(),
        agent: "claude".into(),
        set: vec![ProfileVar::plain("ANTHROPIC_BASE_URL", "https://api.deepseek.com/anthropic"), ProfileVar::secret("ANTHROPIC_AUTH_TOKEN", 3), ProfileVar::plain("ANTHROPIC_MODEL", "deepseek-v4-pro")],
        unset: vec!["ANTHROPIC_API_KEY".into()],
        used_by: 0,
        overridden: vec![],
        shell: None,
    }
}

fn client(name: &str) -> ClientMsg {
    match name {
        "profiles" => ClientMsg::Profiles,
        "profile_save_new" => ClientMsg::ProfileSave { profile: deepseek("") },
        "profile_delete" => ClientMsg::ProfileDelete { id: DS.into() },
        "project_profile" => ClientMsg::ProjectProfile { project: SHOP.into(), profile_id: Some(DS.into()) },
        "project_profile_clear" => ClientMsg::ProjectProfile { project: SHOP.into(), profile_id: None },
        "secret_set" => ClientMsg::SecretSet { name: "DeepSeek key".into(), value: SecretText::new("sk-fixture-0000".into()) },
        "secret_delete" => ClientMsg::SecretDelete { id: 3 },
        "profile_templates" => ClientMsg::ProfileTemplates,
        "profile_folder" => ClientMsg::ProfileFolder { profile_id: DS.into(), template_id: "codex-deepseek".into() },
        "spawn_profiled" => ClientMsg::Spawn { program: Program::Claude, cwd: Some(SHOP.into()), cols: 120, rows: 30, profile: Some(DS.into()), command: None },
        "spawn_your_environment" => ClientMsg::Spawn { program: Program::Shell, cwd: None, cols: 80, rows: 24, profile: Some(YOUR_ENVIRONMENT.into()), command: None },
        "spawn_isolated_profiled" => ClientMsg::SpawnIsolated { cwd: SHOP.into(), name: None, cols: 120, rows: 30, profile: Some(DS.into()) },
        "resume_with_profile" => ClientMsg::ResumeAgent { session_id: 4, mode: ResumeMode::Resume, folder: None, profile: Some(YOUR_ENVIRONMENT.into()), conversation: None },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

fn server(name: &str) -> ServerMsg {
    match name {
        "profiles" => ServerMsg::Profiles {
            profiles: vec![
                Profile { set: deepseek("").set[..2].to_vec(), used_by: 2, overridden: vec!["ANTHROPIC_BASE_URL".into()], ..deepseek(DS) },
                Profile { id: BR.into(), name: "Bedrock".into(), agent: "claude".into(), set: vec![ProfileVar::plain("CLAUDE_CODE_USE_BEDROCK", "1")], unset: vec![], used_by: 0, overridden: vec![], shell: None },
            ],
            project_defaults: vec![ProjectProfile { project: SHOP.into(), profile_id: DS.into() }],
            secrets: vec![
                SecretInfo { id: 3, name: "DeepSeek key".into(), set_at: 1_795_700_000_000, used_at: Some(1_795_700_100_000) },
                SecretInfo { id: 4, name: "Spare".into(), set_at: 1_795_700_000_500, used_at: None },
            ],
        },
        "profile_saved" => ServerMsg::ProfileSaved { id: DS.into() },
        "profile_refused" => ServerMsg::ProfileRefused { reason: ProfileRefusal::SignInToHost, message: "Claude would send your Claude sign-in to this host: set ANTHROPIC_AUTH_TOKEN too".into() },
        "secret_saved" => ServerMsg::SecretSaved { secret: SecretInfo { id: 3, name: "DeepSeek key".into(), set_at: 1_795_700_000_000, used_at: None } },
        "profile_templates" => ServerMsg::ProfileTemplates {
            templates: vec![
                ProfileTemplate {
                    id: "claude-deepseek".into(),
                    name: "DeepSeek".into(),
                    agent: "claude".into(),
                    doc: "https://api-docs.deepseek.com/quick_start/agent_integrations/claude_code".into(),
                    set: vec![
                        TemplateVar { name: "ANTHROPIC_BASE_URL".into(), value: Some("https://api.deepseek.com/anthropic".into()), edit: false, secret: false, folder: false },
                        TemplateVar { name: "ANTHROPIC_AUTH_TOKEN".into(), value: None, edit: false, secret: true, folder: false },
                        TemplateVar { name: "ANTHROPIC_MODEL".into(), value: Some("deepseek-v4-pro".into()), edit: true, secret: false, folder: false },
                    ],
                    unset: vec!["ANTHROPIC_API_KEY".into()],
                    notes: "Claude Code on DeepSeek.".into(),
                    config: None,
                    waits: None,
                },
                ProfileTemplate {
                    id: "codex-deepseek".into(),
                    name: "Codex · DeepSeek".into(),
                    agent: "codex".into(),
                    doc: "https://api-docs.deepseek.com/quick_start/agent_integrations/codex".into(),
                    set: vec![
                        TemplateVar { name: "CODEX_HOME".into(), value: None, edit: false, secret: false, folder: true },
                        TemplateVar { name: "DEEPSEEK_API_KEY".into(), value: None, edit: false, secret: true, folder: false },
                    ],
                    unset: vec![],
                    notes: "A Codex folder of its own.".into(),
                    config: Some(TemplateConfig { file: "config.toml".into(), text: "model = \"deepseek-flash\"\n".into() }),
                    waits: Some("Codex CLI".into()),
                },
            ],
        },
        "profile_folder_made" => ServerMsg::ProfileFolderMade { profile_id: DS.into(), path: format!(r"C:\Kaava\state\profiles\{DS}") },
        "spawned_profiled" => ServerMsg::Spawned {
            session: SessionInfo {
                session_id: 4,
                title: "S04 · Claude Code".into(),
                program: Program::Claude,
                alive: true,
                exit_code: None,
                cwd: Some(SHOP.into()),
                key: Some("0b6f2c1e-8d1a-4c3e-9f00-1234567890ab".into()),
                restored: None,
                save_screen: None,
                worktree: None,
                held: None,
                profile: Some(TabProfile { id: DS.into(), name: "DeepSeek".into() }), started_from: None, agent: None,
            },
        },
        "resume_refused_profile_gone" => ServerMsg::ResumeRefused { session_id: 4, reason: ResumeRefusal::ProfileGone, live_session: None, folder: None },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

#[test]
fn every_client_entry_parses_to_its_value_and_back() {
    let e = entries("client");
    assert_eq!(e.len(), 13);
    for (name, j) in e {
        assert_eq!(serde_json::from_value::<ClientMsg>(j.clone()).unwrap(), client(&name), "{name}: parse");
        assert_eq!(serde_json::to_value(client(&name)).unwrap(), j, "{name}: serialize");
    }
}

#[test]
fn every_server_entry_parses_to_its_value_and_back() {
    let e = entries("server");
    assert_eq!(e.len(), 8);
    for (name, j) in e {
        assert_eq!(serde_json::from_value::<ServerMsg>(j.clone()).unwrap(), server(&name), "{name}: parse");
        assert_eq!(serde_json::to_value(server(&name)).unwrap(), j, "{name}: serialize");
    }
}

#[test]
fn the_feature_and_every_refusal_have_their_names() {
    assert_eq!(FEATURE_PROFILES, "profiles");
    assert_eq!(YOUR_ENVIRONMENT, "default");
    for (r, j) in [
        (ProfileRefusal::BadName, "bad_name"),
        (ProfileRefusal::Reserved, "reserved"),
        (ProfileRefusal::BadValue, "bad_value"),
        (ProfileRefusal::MissingKey, "missing_key"),
        (ProfileRefusal::SignInToHost, "sign_in_to_host"),
        (ProfileRefusal::TooMany, "too_many"),
        (ProfileRefusal::Unknown, "unknown"),
    ] {
        assert_eq!(serde_json::to_value(r).unwrap(), json!(j));
    }
    assert!(serde_json::from_value::<ProfileRefusal>(json!("busy")).is_err());
    assert_eq!(serde_json::to_value(ResumeRefusal::ProfileGone).unwrap(), json!("profile_gone"));
}

/// P12: no message to a client can carry a key's value. `SecretInfo` has exactly its four fields;
/// the only type that holds a value (`SecretText`) is in no server message (checked over the
/// fixtures: a marker in every client message's value reaches no server fixture), and its `Debug`
/// shows nothing of it.
#[test]
fn no_server_message_carries_a_keys_value() {
    let info = serde_json::to_value(SecretInfo { id: 1, name: "n".into(), set_at: 2, used_at: Some(3) }).unwrap();
    let mut keys: Vec<_> = info.as_object().unwrap().keys().cloned().collect();
    keys.sort();
    assert_eq!(keys, ["id", "name", "set_at", "used_at"], "SecretInfo gained a field");
    let set = ClientMsg::SecretSet { name: "n".into(), value: SecretText::new("sk-never-printed-123".into()) };
    assert!(!format!("{set:?}").contains("sk-never-printed-123"), "a key's value in a Debug: it could reach the log");
    for (name, j) in entries("server") {
        assert!(!j.to_string().contains("sk-fixture-0000"), "{name} carries the fixture's key");
    }
    // A server message never has a `value` beside a `secret_id` or under `secret(s)`.
    fn walk(v: &Value, path: &str, out: &mut Vec<String>) {
        match v {
            Value::Object(m) => {
                if m.contains_key("secret_id") && m.contains_key("value") {
                    out.push(path.to_owned());
                }
                for (k, x) in m {
                    if (k == "secret" || k == "secrets") && x.to_string().contains("\"value\"") {
                        out.push(format!("{path}.{k}"));
                    }
                    walk(x, &format!("{path}.{k}"), out);
                }
            }
            Value::Array(a) => a.iter().enumerate().for_each(|(i, x)| walk(x, &format!("{path}[{i}]"), out)),
            _ => {}
        }
    }
    let mut found = Vec::new();
    for (name, j) in entries("server") {
        walk(&j, &name, &mut found);
    }
    assert!(found.is_empty(), "{found:?}");
}

/// A client that knows nothing of profiles (protocol-v1, kaava-native M1) still reads every
/// session: `profile` is an optional field it ignores, and a spawn without `profile` is the same
/// message as before.
#[test]
fn a_protocol_v1_client_reads_a_profiled_session_and_its_spawn_is_unchanged() {
    #[derive(Debug, serde::Deserialize)]
    struct V1Session {
        session_id: u32,
        program: String,
    }
    let (_, j) = entries("server").into_iter().find(|(n, _)| n == "spawned_profiled").unwrap();
    let s: V1Session = serde_json::from_value(j["session"].clone()).unwrap();
    assert_eq!((s.session_id, s.program.as_str()), (4, "claude"));
    let old = ClientMsg::Spawn { program: Program::Claude, cwd: None, cols: 80, rows: 24, profile: None, command: None };
    assert_eq!(serde_json::to_value(old).unwrap(), json!({"type": "spawn", "program": "claude", "cwd": null, "cols": 80, "rows": 24}));
    let parsed: ClientMsg = serde_json::from_value(json!({"type": "spawn", "program": "shell", "cwd": null, "cols": 80, "rows": 24})).unwrap();
    assert!(matches!(parsed, ClientMsg::Spawn { profile: None, .. }));
    assert!(serde_json::from_value::<ClientMsg>(json!({"type": "secret_set", "name": "n"})).is_err(), "a key's value is required");
}
