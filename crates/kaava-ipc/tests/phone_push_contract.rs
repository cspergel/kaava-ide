//! Web Push's messages (the phone companion plan, Task 10; `phone_push.rs`) against
//! `fixtures/phone_push_msgs.json`, both ways: each round-trips byte for byte; an unknown field or
//! op is no message; `phone_push` is the role's own and Send test the desktop's alone.
use kaava_ipc::{ClientMsg, PushPayload, Rule, ServerMsg, bridge::rule};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;

const FILE: &str = include_str!("../fixtures/phone_push_msgs.json");

fn round_trip<T: Serialize + DeserializeOwned + std::fmt::Debug>(v: &Value) -> T {
    let m: T = serde_json::from_value(v.clone()).unwrap_or_else(|e| panic!("{v}: {e}"));
    assert_eq!(serde_json::to_value(&m).unwrap(), *v, "{v} did not round-trip");
    m
}

#[test]
fn every_message_round_trips_the_fixture_with_its_rule() {
    let f: Value = serde_json::from_str(FILE).unwrap();
    for e in f["client"].as_array().unwrap() {
        let m: ClientMsg = round_trip(&e["json"]);
        let want = if matches!(m, ClientMsg::PhonePushTest { .. }) { Rule::Refused } else { Rule::Own };
        assert_eq!(rule(&m), want, "{}", e["name"]);
    }
    for e in f["server"].as_array().unwrap() {
        let _: ServerMsg = round_trip(&e["json"]);
    }
    for e in f["payload"].as_array().unwrap() {
        let _: PushPayload = round_trip(&e["json"]);
    }
}

#[test]
fn another_field_or_op_is_no_message() {
    let f: Value = serde_json::from_str(FILE).unwrap();
    for e in f["not_messages"].as_array().unwrap() {
        assert!(serde_json::from_value::<ClientMsg>(e["json"].clone()).is_err(), "{}: {}", e["why"], e["json"]);
    }
}
