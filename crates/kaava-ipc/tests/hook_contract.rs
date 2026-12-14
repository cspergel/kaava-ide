//! The hook feed's messages (M8): each reads as written, an added field is ignored, and a value
//! this build does not know reads as `Unknown` (the crate's forward-compatibility rule).
use kaava_ipc::{
    ClientMsg, ServerMsg,
    hooks::{Ask, AskKind, HookState, ReportGone, Turn},
};
use serde_json::json;

#[test]
fn a_hook_state_reads_as_written_and_carries_labels_only() {
    let m = ServerMsg::Hook {
        session_id: 4,
        hook: HookState { seq: 7, turn: Turn::NeedsYou, asks: vec![Ask { id: 1, kind: AskKind::Permission, tool: "Bash".into(), label: Some("npm test".into()), more: 1, detail: true, ..Default::default() }], ..Default::default() },
    };
    let v = serde_json::to_value(&m).unwrap();
    assert_eq!(v, json!({"type": "hook", "session_id": 4, "hook": {"seq": 7, "turn": "needs_you", "turn_at": 0, "asks": [{"id": 1, "kind": "permission", "tool": "Bash", "label": "npm test", "more": 1, "at": 0, "detail": true}]}}));
    assert_eq!(serde_json::from_value::<ServerMsg>(v).unwrap(), m);
}

#[test]
fn a_later_supervisors_extra_field_is_ignored() {
    let v = json!({"type": "hook", "session_id": 4, "hook": {"seq": 1, "turn": "idle", "added_later": {"x": 1}, "asks": [{"id": 2, "new_field": 3}]}});
    let ServerMsg::Hook { hook, .. } = serde_json::from_value::<ServerMsg>(v).unwrap() else { panic!() };
    assert_eq!(hook.turn, Turn::Idle);
    assert_eq!(hook.asks[0].id, 2);
}

#[test]
fn a_turn_an_ask_kind_or_a_gone_this_build_does_not_know_reads_as_unknown() {
    let v = json!({"type": "hook", "session_id": 4, "hook": {"seq": 1, "turn": "thinking_hard", "asks": [{"id": 2, "kind": "telepathy"}]}});
    let ServerMsg::Hook { hook, .. } = serde_json::from_value::<ServerMsg>(v).unwrap() else { panic!() };
    assert_eq!(hook.turn, Turn::Unknown);
    assert_eq!(hook.asks[0].kind, AskKind::Unknown);
    let r: ServerMsg = serde_json::from_value(json!({"type": "agent_report", "session_id": 1, "result_bytes": 0, "gone": "evaporated"})).unwrap();
    let ServerMsg::AgentReport(r) = r else { panic!() };
    assert_eq!(r.gone, Some(ReportGone::Unknown));
}

#[test]
fn the_client_messages_read_as_written() {
    for (v, want) in [
        (json!({"type": "watch_hooks"}), ClientMsg::WatchHooks),
        (json!({"type": "agent_report", "session_id": 3}), ClientMsg::AgentReport { session_id: 3, agent: None }),
        (json!({"type": "ask_detail", "session_id": 3, "ask": 9}), ClientMsg::AskDetail { session_id: 3, ask: 9 }),
        (json!({"type": "hooks_status"}), ClientMsg::HooksStatus),
        (json!({"type": "hooks_test"}), ClientMsg::HooksTest),
    ] {
        assert_eq!(serde_json::from_value::<ClientMsg>(v).unwrap(), want);
    }
}
