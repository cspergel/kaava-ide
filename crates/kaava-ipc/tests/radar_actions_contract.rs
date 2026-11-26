//! The collision radar's actions' contract (docs/plans/2026-11-27-collision-radar.md, Tasks 6-7),
//! shared with the frontend (`apps/desktop/src/state/radarActions.test.ts`) through
//! `fixtures/radar_actions_msgs.json`: each entry parses to exactly the value here, and that value
//! serializes to exactly the entry. In a file of its own, so the other fixture files' counts stay.
use kaava_ipc::{ClientMsg, FEATURE_INTERRUPT, Program, ReceiptReason, ReceiptState, ServerMsg, SessionInfo};
use serde_json::{Value, json};

fn entries(side: &str) -> Vec<(String, Value)> {
    let raw: Value = serde_json::from_str(include_str!("../fixtures/radar_actions_msgs.json")).unwrap();
    raw[side].as_array().unwrap().iter().map(|e| (e["name"].as_str().unwrap().to_owned(), e["json"].clone())).collect()
}

fn client(name: &str) -> ClientMsg {
    match name {
        "interrupt" => ClientMsg::Interrupt { session_id: 3 },
        "set_hold" => ClientMsg::SetHold { session_id: 3, on: true },
        "release" => ClientMsg::SetHold { session_id: u32::MAX, on: false },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

fn server(name: &str) -> ServerMsg {
    match name {
        "interrupted" => ServerMsg::Interrupted { session_id: 3 },
        "interrupt_refused" => ServerMsg::InterruptRefused { session_id: 2, reason: ReceiptReason::NotWorking },
        "receipt_on_hold" => ServerMsg::Receipt { id: "m1".into(), session_id: 3, state: ReceiptState::Held, reason: Some(ReceiptReason::OnHold) },
        "spawned_held" => ServerMsg::Spawned {
            session: SessionInfo { session_id: 3, title: "S03 · Claude Code".into(), program: Program::Claude, alive: true, exit_code: None, cwd: None, key: None, restored: None, save_screen: None, worktree: None, held: Some(true) },
        },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

#[test]
fn the_radar_action_messages_match_the_shared_fixture_both_ways() {
    assert_eq!(FEATURE_INTERRUPT, "interrupt");
    for (name, j) in entries("client") {
        assert_eq!(serde_json::from_value::<ClientMsg>(j.clone()).unwrap_or_else(|e| panic!("{name}: {e}")), client(&name), "{name}: parse");
        assert_eq!(serde_json::to_value(client(&name)).unwrap(), j, "{name}: serialize");
    }
    for (name, j) in entries("server") {
        assert_eq!(serde_json::from_value::<ServerMsg>(j.clone()).unwrap_or_else(|e| panic!("{name}: {e}")), server(&name), "{name}: parse");
        assert_eq!(serde_json::to_value(server(&name)).unwrap(), j, "{name}: serialize");
    }
}

/// `on` is required, a session id is a u32, a refusal's reason is one of the listed words, and a
/// session that isn't held says nothing about it (a v1 client never sees the field).
#[test]
fn a_bad_action_message_is_refused_and_an_unheld_session_has_no_held_field() {
    assert!(serde_json::from_value::<ClientMsg>(json!({"type": "set_hold", "session_id": 3})).is_err());
    assert!(serde_json::from_value::<ClientMsg>(json!({"type": "interrupt", "session_id": -1})).is_err());
    assert!(serde_json::from_value::<ClientMsg>(json!({"type": "interrupt", "session_id": 4294967296u64})).is_err());
    assert!(serde_json::from_value::<ServerMsg>(json!({"type": "interrupt_refused", "session_id": 1, "reason": "busy"})).is_err());
    assert!(serde_json::from_value::<ServerMsg>(json!({"type": "interrupt_refused", "session_id": 1})).is_err());
    for r in ["on_hold", "not_working"] {
        let v: ReceiptReason = serde_json::from_value(json!(r)).unwrap_or_else(|e| panic!("{r}: {e}"));
        assert_eq!(serde_json::to_value(v).unwrap(), json!(r));
    }
    let info = SessionInfo { session_id: 1, title: "S01".into(), program: Program::Shell, alive: true, exit_code: None, cwd: None, key: None, restored: None, save_screen: None, worktree: None, held: None };
    assert!(serde_json::to_value(&info).unwrap().get("held").is_none());
}
