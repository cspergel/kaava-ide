//! The Tailscale check's messages (the phone companion plan, Task 7; `phone_serve.rs`) against
//! `fixtures/serve_msgs.json`, both ways: the desktop's ask, the supervisor's answer in each state
//! and the pipe's two lines round-trip byte for byte; an unknown state or reason is no message; the
//! bridge's role is refused the ask (bridge::rule); and the command is the one Tailscale documents.
use kaava_ipc::{ClientMsg, FromBridge, Rule, ServerMsg, ToBridge, bridge::rule, serve_command};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;

const FILE: &str = include_str!("../fixtures/serve_msgs.json");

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
        assert_eq!(rule(&m), Rule::Refused, "{}: the bridge's role may not check Tailscale", e["name"]);
    }
    let mut states = std::collections::BTreeSet::new();
    for e in f["server"].as_array().unwrap() {
        let m: ServerMsg = round_trip(&e["json"]);
        let ServerMsg::PhoneServe { serve, .. } = m else { panic!("{}", e["name"]) };
        states.insert(serde_json::to_value(&serve).unwrap()["state"].as_str().unwrap().to_owned());
    }
    assert_eq!(states.len(), 7, "every state: {states:?}");
    for e in f["control"].as_array().unwrap() {
        if e["to_bridge"].as_bool().unwrap() {
            let _: ToBridge = round_trip(&e["json"]);
        } else {
            let _: FromBridge = round_trip(&e["json"]);
        }
    }
}

#[test]
fn an_unknown_state_or_reason_is_no_message() {
    let f: Value = serde_json::from_str(FILE).unwrap();
    for v in f["strict"].as_array().unwrap() {
        assert!(serde_json::from_value::<ServerMsg>(v.clone()).is_err(), "{v} was read");
    }
}

#[test]
fn the_command_in_the_fixture_is_the_one_made_for_its_port() {
    let f: Value = serde_json::from_str(FILE).unwrap();
    for e in f["server"].as_array().unwrap() {
        if let Some(c) = e["json"]["serve"]["command"].as_str() {
            assert_eq!(c, serve_command(e["json"]["port"].as_u64().unwrap() as u16));
        }
    }
}
