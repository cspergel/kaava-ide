//! Pairing's messages (the phone companion plan, Task 6; `phone_pair.rs`) against
//! `fixtures/pair_msgs.json`, both ways: each of the desktop's, the supervisor's, the pipe's and the
//! phone channel's round-trips byte for byte; an unknown reason or suite is no message; secrets
//! never print in `Debug`; and the bridge's role is refused every pairing message (bridge::rule).
use kaava_ipc::{ClientMsg, FromBridge, PhoneServerMsg, Rule, ServerMsg, ToBridge, bridge::rule};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;

const FILE: &str = include_str!("../fixtures/pair_msgs.json");

fn round_trip<T: Serialize + DeserializeOwned + std::fmt::Debug>(v: &Value) -> T {
    let m: T = serde_json::from_value(v.clone()).unwrap_or_else(|e| panic!("{v}: {e}"));
    assert_eq!(serde_json::to_value(&m).unwrap(), *v, "{v} did not round-trip");
    m
}

#[test]
fn every_message_round_trips_the_fixture() {
    let f: Value = serde_json::from_str(FILE).unwrap();
    for e in f["client"].as_array().unwrap() {
        let m: ClientMsg = round_trip(&e["json"]);
        assert_eq!(rule(&m), Rule::Refused, "{}: the bridge's role may send no pairing message", e["name"]);
    }
    for e in f["server"].as_array().unwrap() {
        let _: ServerMsg = round_trip(&e["json"]);
    }
    for e in f["control"].as_array().unwrap() {
        if e["to_bridge"].as_bool().unwrap() {
            let _: ToBridge = round_trip(&e["json"]);
        } else {
            let _: FromBridge = round_trip(&e["json"]);
        }
    }
    for e in f["phone"].as_array().unwrap() {
        let _: PhoneServerMsg = round_trip(&e["json"]);
    }
    assert_eq!(f["client"].as_array().unwrap().len(), 6, "one of each of the desktop's six");
}

#[test]
fn an_unknown_reason_or_suite_is_no_message() {
    let f: Value = serde_json::from_str(FILE).unwrap();
    for v in f["strict"].as_array().unwrap() {
        assert!(serde_json::from_value::<ServerMsg>(v.clone()).is_err(), "{v} was read");
    }
}

#[test]
fn secrets_never_print() {
    let f: Value = serde_json::from_str(FILE).unwrap();
    let offer: ServerMsg = serde_json::from_value(f["server"][2]["json"].clone()).unwrap();
    let keys: ToBridge = serde_json::from_value(f["control"][0]["json"].clone()).unwrap();
    let made: FromBridge = serde_json::from_value(f["control"][6]["json"].clone()).unwrap();
    for (what, text) in [("offer", format!("{offer:?}")), ("keys", format!("{keys:?}")), ("keys_made", format!("{made:?}"))] {
        for secret in ["pc3hxgTOHIqP9Rw3ZkwZ9A", "ABCDEFGHJK", "c2VjcmV0"] {
            assert!(!text.contains(secret), "{what} prints {secret}: {text}");
        }
    }
}
