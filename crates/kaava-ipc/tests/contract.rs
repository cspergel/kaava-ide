use kaava_ipc::{ClientMsg, Program, ServerMsg, SessionInfo};
use serde_json::{Value, json};

fn fixture() -> Vec<(String, Value)> {
    let raw: Value = serde_json::from_str(include_str!("../fixtures/client_msgs.json")).unwrap();
    raw.as_array()
        .unwrap()
        .iter()
        .map(|e| (e["name"].as_str().unwrap().to_string(), e["json"].clone()))
        .collect()
}

fn expected(name: &str) -> ClientMsg {
    match name {
        "hello" => ClientMsg::Hello { token: "t0k".into() },
        "spawn" => ClientMsg::Spawn { program: Program::Claude, cwd: Some("C:\\work".into()), cols: 120, rows: 40 },
        "spawn_no_cwd" => ClientMsg::Spawn { program: Program::Shell, cwd: None, cols: 80, rows: 24 },
        "list" => ClientMsg::List,
        "attach" => ClientMsg::Attach { session_id: 3 },
        "detach" => ClientMsg::Detach { session_id: 3 },
        "input" => ClientMsg::Input { session_id: 3, data: "\u{3}".into() },
        "resize" => ClientMsg::Resize { session_id: 3, cols: 100, rows: 30 },
        "kill" => ClientMsg::Kill { session_id: 3 },
        "shutdown" => ClientMsg::Shutdown,
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

#[test]
fn client_messages_match_shared_fixture_in_both_directions() {
    let fx = fixture();
    assert_eq!(fx.len(), 10, "every ClientMsg variant needs a fixture entry");
    for (name, json) in fx {
        let want = expected(&name);
        let parsed: ClientMsg =
            serde_json::from_value(json.clone()).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(parsed, want, "{name}: deserialize");
        assert_eq!(serde_json::to_value(&want).unwrap(), json, "{name}: serialize");
    }
}

#[test]
fn unknown_message_type_is_rejected() {
    assert!(serde_json::from_str::<ClientMsg>(r#"{"type":"format_disk"}"#).is_err());
}

#[test]
fn spawn_with_wrong_field_type_is_rejected() {
    let bad = r#"{"type":"spawn","program":"claude","cwd":null,"cols":-1,"rows":24}"#;
    assert!(serde_json::from_str::<ClientMsg>(bad).is_err());
}

#[test]
fn server_messages_have_the_shape_the_frontend_switches_on() {
    let info = SessionInfo {
        session_id: 2,
        title: "S02 · Shell".into(),
        program: Program::Shell,
        alive: false,
        exit_code: Some(7),
    };
    assert_eq!(
        serde_json::to_value(ServerMsg::Spawned { session: info }).unwrap(),
        json!({"type":"spawned","session":{"session_id":2,"title":"S02 · Shell","program":"shell","alive":false,"exit_code":7}})
    );
    assert_eq!(
        serde_json::to_value(ServerMsg::Exited { session_id: 3, exit_code: None }).unwrap(),
        json!({"type":"exited","session_id":3,"exit_code":null})
    );
    assert_eq!(
        serde_json::to_value(ServerMsg::Error { message: "x".into() }).unwrap(),
        json!({"type":"error","message":"x"})
    );
}
