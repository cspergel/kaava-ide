//! The hook feed's message (M8 spike): its wire shape, and that a supervisor adding fields to
//! `HookSignal` later still reads at a client built now (every field but `event` is optional, and
//! an unknown one is ignored).
use kaava_ipc::{HookSignal, ServerMsg};
use serde_json::json;

#[test]
fn a_hook_message_reads_as_written_and_only_its_names_are_sent() {
    let m = ServerMsg::Hook { session_id: 4, hook: HookSignal { event: "SubagentStop".into(), agent_id: Some("a1".into()), ..Default::default() } };
    let v = serde_json::to_value(&m).unwrap();
    assert_eq!(v, json!({"type": "hook", "session_id": 4, "hook": {"event": "SubagentStop", "agent_id": "a1"}}));
    assert_eq!(serde_json::from_value::<ServerMsg>(v).unwrap(), m);
}

#[test]
fn a_later_supervisors_extra_field_is_ignored() {
    let v = json!({"type": "hook", "session_id": 4, "hook": {"event": "Stop", "added_in_a_later_build": {"x": 1}}});
    let ServerMsg::Hook { hook, .. } = serde_json::from_value::<ServerMsg>(v).unwrap() else { panic!() };
    assert_eq!(hook, HookSignal { event: "Stop".into(), ..Default::default() });
}
