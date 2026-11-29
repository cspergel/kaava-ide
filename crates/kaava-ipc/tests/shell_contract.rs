//! Shell profiles' contract ([`FEATURE_SHELL_COMMAND`]; approved 2026-11-29), shared with the
//! frontend through `fixtures/shell_msgs.json`: each entry parses to exactly the value here, and
//! that value serializes to exactly the entry. And the feature gate: a client that knows nothing
//! of it sends exactly the spawn it sent before, and reads every reply.
use kaava_ipc::{ClientMsg, FEATURE_SHELL_COMMAND, Profile, Program, ServerMsg, SessionInfo, ShellCommand, ShellSource, ShellSpec, ShellSuggestion};
use serde_json::{Value, json};

fn entries(side: &str) -> Vec<(String, Value)> {
    let raw: Value = serde_json::from_str(include_str!("../fixtures/shell_msgs.json")).unwrap();
    raw[side].as_array().unwrap().iter().map(|e| (e["name"].as_str().unwrap().to_owned(), e["json"].clone())).collect()
}

const PROFILE: &str = "9e8d7c6b-5a4f-4e3d-8c2b-1a0f9e8d7c6b";
const SHOP: &str = r"C:\Work\Shop";
const BASH: &str = r"C:\Program Files\Git\bin\bash.exe";

fn spec(exe: &str, args: &[&str]) -> ShellSpec {
    ShellSpec { command: ShellCommand::new(exe, args), cwd: None, icon: None, color: None }
}

fn client(name: &str) -> ClientMsg {
    match name {
        "spawn_command" => ClientMsg::Spawn {
            program: Program::Shell,
            cwd: Some(SHOP.into()),
            cols: 120,
            rows: 30,
            profile: Some(PROFILE.into()),
            command: Some(Box::new(ShellCommand::new("cmd.exe", &["/k", r#"echo "hi there""#, r"C:\Program Files\"]))),
        },
        "spawn_command_bare" => ClientMsg::Spawn { program: Program::Shell, cwd: None, cols: 80, rows: 24, profile: None, command: Some(Box::new(ShellCommand::new("wsl", &[]))) },
        "shell_suggestions" => ClientMsg::ShellSuggestions,
        "profile_save_shell" => ClientMsg::ProfileSave {
            profile: Profile {
                id: String::new(),
                name: "Git Bash".into(),
                agent: "shell".into(),
                set: vec![],
                unset: vec![],
                used_by: 0,
                overridden: vec![],
                shell: Some(Box::new(ShellSpec { cwd: Some(r"C:\Work".into()), icon: Some("🐚".into()), color: Some("#F05133".into()), ..spec(BASH, &["--login", "-i"]) })),
            },
        },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

fn server(name: &str) -> ServerMsg {
    match name {
        "shell_suggestions" => ServerMsg::ShellSuggestions {
            list: vec![
                ShellSuggestion { name: "Ubuntu".into(), source: ShellSource::WindowsTerminal, spec: spec("wsl.exe", &["-d", "Ubuntu"]) },
                ShellSuggestion {
                    name: "Command Prompt".into(),
                    source: ShellSource::WindowsTerminal,
                    spec: ShellSpec { cwd: Some(r"C:\Users\u".into()), icon: Some(">_".into()), color: Some("#0C0C0C".into()), ..spec(r"C:\Windows\System32\cmd.exe", &[]) },
                },
                ShellSuggestion { name: "Git Bash".into(), source: ShellSource::Detected, spec: spec(BASH, &["--login", "-i"]) },
            ],
        },
        "spawned_command" => ServerMsg::Spawned {
            session: SessionInfo {
                session_id: 5,
                title: "S05 · cmd".into(),
                program: Program::Shell,
                alive: true,
                exit_code: None,
                cwd: Some(SHOP.into()),
                key: Some("1c7e3d2f-9e2b-4d4f-8a11-234567890abc".into()),
                restored: None,
                save_screen: None,
                worktree: None,
                held: None,
                profile: None,
                started_from: None,
                agent: None,
            },
        },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

#[test]
fn every_client_entry_parses_to_its_value_and_back() {
    let e = entries("client");
    assert_eq!(e.len(), 4);
    for (name, j) in e {
        assert_eq!(serde_json::from_value::<ClientMsg>(j.clone()).unwrap(), client(&name), "{name}: parse");
        assert_eq!(serde_json::to_value(client(&name)).unwrap(), j, "{name}: serialize");
    }
}

#[test]
fn every_server_entry_parses_to_its_value_and_back() {
    let e = entries("server");
    assert_eq!(e.len(), 2);
    for (name, j) in e {
        assert_eq!(serde_json::from_value::<ServerMsg>(j.clone()).unwrap(), server(&name), "{name}: parse");
        assert_eq!(serde_json::to_value(server(&name)).unwrap(), j, "{name}: serialize");
    }
}

/// The command is a program and an argument list on the wire, never one string: a string where
/// the list is, or a `command` that is a string, does not parse (nothing is split to start it).
#[test]
fn a_command_is_never_one_string() {
    assert_eq!(FEATURE_SHELL_COMMAND, "shell_command");
    let spawn = |command: Value| serde_json::from_value::<ClientMsg>(json!({"type": "spawn", "program": "shell", "cwd": null, "cols": 80, "rows": 24, "command": command}));
    assert!(spawn(json!("cmd.exe /c echo hi")).is_err());
    assert!(spawn(json!({"exe": "cmd.exe", "args": "/c echo hi"})).is_err());
    assert!(spawn(json!({"args": ["/c"]})).is_err(), "a program is required");
    // `args` may be left out: none.
    assert!(matches!(spawn(json!({"exe": "cmd.exe"})).unwrap(), ClientMsg::Spawn { command: Some(ref c), .. } if c.exe == "cmd.exe" && c.args.is_empty()));
    // A source a newer supervisor names reads as unknown, and the rest of the suggestion is kept.
    let s: ShellSuggestion = serde_json::from_value(json!({"name": "x", "source": "winget", "command": {"exe": "x.exe"}})).unwrap();
    assert_eq!(s.source, ShellSource::Unknown);
}

/// The feature gate: a client that does not know it (protocol v1, kaava-native M1, an older
/// desktop) sends the spawn it always sent, byte for byte, and its spawn is read with no command.
/// A profile without a shell part serializes with no `shell` key. And an older supervisor's reader
/// (no `command` in its `Spawn`) reads a new client's spawn as a plain shell spawn: which is why a
/// client sends `command` only to a supervisor whose `welcome` lists the feature.
#[test]
fn an_old_client_is_unchanged_and_the_field_is_only_for_a_supervisor_that_lists_it() {
    let old = ClientMsg::Spawn { program: Program::Shell, cwd: None, cols: 80, rows: 24, profile: None, command: None };
    assert_eq!(serde_json::to_value(&old).unwrap(), json!({"type": "spawn", "program": "shell", "cwd": null, "cols": 80, "rows": 24}));
    let parsed: ClientMsg = serde_json::from_value(json!({"type": "spawn", "program": "claude", "cwd": null, "cols": 80, "rows": 24})).unwrap();
    assert!(matches!(parsed, ClientMsg::Spawn { command: None, .. }));
    let p = Profile { id: "p".into(), name: "n".into(), agent: "shell".into(), set: vec![], unset: vec![], used_by: 0, overridden: vec![], shell: None };
    assert!(!serde_json::to_value(&p).unwrap().as_object().unwrap().contains_key("shell"));
    #[derive(serde::Deserialize)]
    #[allow(dead_code)]
    struct OldSpawn {
        program: String,
        cols: u16,
    }
    let (_, new) = entries("client").into_iter().find(|(n, _)| n == "spawn_command").unwrap();
    let read: OldSpawn = serde_json::from_value(new).unwrap();
    assert_eq!(read.program, "shell", "an older supervisor would start PowerShell: never sent to one");
}
