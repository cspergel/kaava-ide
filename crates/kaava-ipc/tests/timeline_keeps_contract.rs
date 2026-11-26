//! The timelines' switches' contract (the review cards plan, RV10; `FEATURE_TIMELINE`), shared
//! with the frontend through `fixtures/timeline_keeps_msgs.json`: each entry parses to exactly the
//! value here, and that value serializes to exactly the entry. In a file of their own, so the other
//! fixture files' counts stay as they are.
use kaava_ipc::{ClientMsg, MAX_KEEPS_PATH, ServerMsg};
use serde_json::{Value, json};

fn entries(side: &str) -> Vec<(String, Value)> {
    let raw: Value = serde_json::from_str(include_str!("../fixtures/timeline_keeps_msgs.json")).unwrap();
    raw[side].as_array().unwrap().iter().map(|e| (e["name"].as_str().unwrap().to_owned(), e["json"].clone())).collect()
}

fn client(name: &str) -> ClientMsg {
    match name {
        "timeline_keeps" => ClientMsg::TimelineKeeps { path: r"C:\Work\App".into() },
        "set_timeline_keeps" => ClientMsg::SetTimelineKeeps { path: r"C:\Work\App".into(), agents: false, shells: true },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

fn server(name: &str) -> ServerMsg {
    match name {
        "timeline_keeps" => ServerMsg::TimelineKeeps { path: r"C:\Work\App".into(), agents: true, shells: false, bytes: 3_250_585, days: 7 },
        "timeline_keeps_set" => ServerMsg::TimelineKeeps { path: r"C:\Work\App".into(), agents: false, shells: true, bytes: 0, days: 3 },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

#[test]
fn the_switches_client_messages_match_the_fixture_both_ways() {
    let fx = entries("client");
    assert_eq!(fx.len(), 2);
    for (name, json) in fx {
        let want = client(&name);
        assert_eq!(serde_json::from_value::<ClientMsg>(json.clone()).unwrap_or_else(|e| panic!("{name}: {e}")), want, "{name}: deserialize");
        assert_eq!(serde_json::to_value(&want).unwrap(), json, "{name}: serialize");
    }
}

#[test]
fn the_switches_server_messages_match_the_fixture_both_ways() {
    let fx = entries("server");
    assert_eq!(fx.len(), 2);
    for (name, json) in fx {
        let want = server(&name);
        assert_eq!(serde_json::from_value::<ServerMsg>(json.clone()).unwrap_or_else(|e| panic!("{name}: {e}")), want, "{name}: deserialize");
        assert_eq!(serde_json::to_value(&want).unwrap(), json, "{name}: serialize");
    }
}

/// Nothing is guessed: a switch left out, a switch as text, no folder, a negative or text size, no
/// days.
#[test]
fn a_bad_switches_message_is_rejected() {
    for bad in [
        json!({"type": "set_timeline_keeps", "path": "C:\\A", "agents": true}),
        json!({"type": "set_timeline_keeps", "path": "C:\\A", "agents": "yes", "shells": false}),
        json!({"type": "set_timeline_keeps", "agents": true, "shells": false}),
        json!({"type": "timeline_keeps"}),
    ] {
        assert!(serde_json::from_value::<ClientMsg>(bad.clone()).is_err(), "{bad}");
    }
    for bad in [
        json!({"type": "timeline_keeps", "path": "C:\\A", "agents": true, "shells": false, "bytes": -1, "days": 7}),
        json!({"type": "timeline_keeps", "path": "C:\\A", "agents": true, "shells": false, "bytes": "3 MB", "days": 7}),
        json!({"type": "timeline_keeps", "path": "C:\\A", "agents": true, "shells": false, "bytes": 0}),
    ] {
        assert!(serde_json::from_value::<ServerMsg>(bad.clone()).is_err(), "{bad}");
    }
    assert_eq!(MAX_KEEPS_PATH, 4096);
}
