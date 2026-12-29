//! Kaava Remote's messages on the wire (docs/design/phone-remote, section 10): the phone app is
//! written against these exact shapes.
use kaava_ipc::{ClientMsg, GuardRow, RemoteGuard, RemoteInput, RemoteItem, RemoteKey, RemoteRefusal};
use serde_json::json;

fn both_ways(m: RemoteInput, j: serde_json::Value) {
    let m = ClientMsg::RemoteInput(m);
    assert_eq!(serde_json::to_value(&m).unwrap(), j);
    assert_eq!(serde_json::from_value::<ClientMsg>(j).unwrap(), m);
}

#[test]
fn typing_and_its_guard() {
    both_ways(
        RemoteInput {
            session_id: 3,
            id: "r1".into(),
            items: vec![RemoteItem::Key { name: RemoteKey::Down }, RemoteItem::Key { name: RemoteKey::ShiftTab }, RemoteItem::Key { name: RemoteKey::CtrlC }, RemoteItem::Text { text: "y".into() }],
            guard: RemoteGuard { rows: vec![GuardRow { row: 4, text: "Proceed?".into() }], not_asking: false },
            photos: vec![],
        },
        json!({ "type": "remote_input", "session_id": 3, "id": "r1", "items": [{ "kind": "key", "name": "down" }, { "kind": "key", "name": "shift_tab" }, { "kind": "key", "name": "ctrl_c" }, { "kind": "text", "text": "y" }], "guard": { "rows": [{ "row": 4, "text": "Proceed?" }] } }),
    );
    both_ways(
        RemoteInput { session_id: 3, id: "r2".into(), items: vec![RemoteItem::Paste { text: "a\nb".into(), enter: true, lines: false }], guard: RemoteGuard { rows: vec![], not_asking: true }, photos: vec![] },
        json!({ "type": "remote_input", "session_id": 3, "id": "r2", "items": [{ "kind": "paste", "text": "a\nb", "enter": true }], "guard": { "not_asking": true } }),
    );
    both_ways(
        RemoteInput { session_id: 3, id: "r3".into(), items: vec![RemoteItem::Key { name: RemoteKey::Enter }], guard: RemoteGuard::default(), photos: vec!["20261229-160000-0a1b2c3d.jpg".into()] },
        json!({ "type": "remote_input", "session_id": 3, "id": "r3", "items": [{ "kind": "key", "name": "enter" }], "photos": ["20261229-160000-0a1b2c3d.jpg"] }),
    );
}

/// A key or an item this build doesn't know is no message at all: never typed as something else.
#[test]
fn an_unknown_key_or_item_is_refused() {
    for item in [json!({ "kind": "key", "name": "f1" }), json!({ "kind": "bytes", "data": "x" }), json!({ "kind": "text" })] {
        assert!(serde_json::from_value::<ClientMsg>(json!({ "type": "remote_input", "session_id": 3, "id": "r", "items": [item] })).is_err());
    }
}

#[test]
fn every_refusal_has_its_word() {
    use RemoteRefusal as R;
    let words: Vec<_> = [R::Off, R::NoSession, R::Ended, R::Asking, R::Changed, R::Lines, R::Bad, R::NoProject, R::Limit, R::Failed, R::NoPhoto].iter().map(|r| serde_json::to_value(r).unwrap()).collect();
    assert_eq!(words, ["off", "no_session", "ended", "asking", "changed", "lines", "bad", "no_project", "limit", "failed", "no_photo"]);
}
