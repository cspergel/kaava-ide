//! The composer's messages' contract ([`FEATURE_COMPOSE`]), shared with the frontend
//! (`apps/desktop/src/compose.test.ts`) through `fixtures/compose_msgs.json`: each entry parses to
//! exactly the value here, and that value serializes to exactly the entry. In a file of its own,
//! so the other fixture files' counts stay as they are.
use kaava_ipc::{ClientMsg, FEATURE_COMPOSE, ReceiptReason, ReceiptState, ServerMsg};
use serde_json::{Value, json};

fn entries(side: &str) -> Vec<(String, Value)> {
    let raw: Value = serde_json::from_str(include_str!("../fixtures/compose_msgs.json")).unwrap();
    raw[side].as_array().unwrap().iter().map(|e| (e["name"].as_str().unwrap().to_owned(), e["json"].clone())).collect()
}

fn client(name: &str) -> ClientMsg {
    match name {
        "compose" => ClientMsg::Compose { id: "m1".into(), to: vec![1, 3], text: "Plan this first and wait for my go-ahead before editing: add offline reading".into(), hold: true },
        "compose_now" => ClientMsg::Compose { id: "card-7.review".into(), to: vec![2], text: "/effort low".into(), hold: false },
        "cancel_held" => ClientMsg::CancelHeld { id: "m1".into(), session_id: 3 },
        "send_held" => ClientMsg::SendHeld { id: "m1".into(), session_id: 3 },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

fn server(name: &str) -> ServerMsg {
    let r = |id: &str, session_id, state, reason| ServerMsg::Receipt { id: id.into(), session_id, state, reason };
    match name {
        "receipt_sent" => r("m1", 1, ReceiptState::Sent, None),
        "receipt_held" => r("m1", 3, ReceiptState::Held, Some(ReceiptReason::Working)),
        "receipt_skipped" => r("m1", 2, ReceiptState::Skipped, Some(ReceiptReason::NeedsYou)),
        "receipt_cancelled" => r("m1", 3, ReceiptState::Cancelled, None),
        "receipt_delivered" => r("card-7.review", u32::MAX, ReceiptState::Delivered, None),
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

#[test]
fn the_composer_messages_match_the_shared_fixture_both_ways() {
    assert_eq!(FEATURE_COMPOSE, "compose");
    for (name, j) in entries("client") {
        assert_eq!(serde_json::from_value::<ClientMsg>(j.clone()).unwrap_or_else(|e| panic!("{name}: {e}")), client(&name), "{name}: parse");
        assert_eq!(serde_json::to_value(client(&name)).unwrap(), j, "{name}: serialize");
    }
    for (name, j) in entries("server") {
        assert_eq!(serde_json::from_value::<ServerMsg>(j.clone()).unwrap_or_else(|e| panic!("{name}: {e}")), server(&name), "{name}: parse");
        assert_eq!(serde_json::to_value(server(&name)).unwrap(), j, "{name}: serialize");
    }
}

/// `hold` is required (no default: a client says whether a Working tab's copy may wait), and a
/// receipt's reason is one of the listed words. A state this build doesn't know reads as `unknown`
/// (the forward compatibility, crate docs: that assertion was `is_err`); a reason doesn't (it is also a refusal's).
#[test]
fn a_compose_without_hold_or_a_receipt_with_an_unknown_word_is_refused() {
    assert!(serde_json::from_value::<ClientMsg>(json!({"type": "compose", "id": "m", "to": [1], "text": "hi"})).is_err());
    assert!(serde_json::from_value::<ClientMsg>(json!({"type": "compose", "id": "m", "to": 1, "text": "hi", "hold": true})).is_err());
    assert!(matches!(serde_json::from_value::<ServerMsg>(json!({"type": "receipt", "id": "m", "session_id": 1, "state": "typed"})).unwrap(), ServerMsg::Receipt { state: kaava_ipc::ReceiptState::Unknown, .. }));
    assert!(serde_json::from_value::<ServerMsg>(json!({"type": "receipt", "id": "m", "session_id": 1, "state": "skipped", "reason": "busy"})).is_err());
    assert!(serde_json::from_value::<ServerMsg>(json!({"type": "receipt", "id": "m", "session_id": -1, "state": "sent"})).is_err());
    // Every reason word round-trips.
    for r in ["not_claude", "ended", "no_session", "not_linked", "starting", "no_bracketed_paste", "needs_you", "working", "settling", "draft", "typing", "command_to_many", "already_holding", "watch_only", "client_gone", "trust_folder"] {
        let v: ReceiptReason = serde_json::from_value(json!(r)).unwrap_or_else(|e| panic!("{r}: {e}"));
        assert_eq!(serde_json::to_value(v).unwrap(), json!(r));
    }
}
