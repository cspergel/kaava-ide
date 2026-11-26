//! The review messages' contract ([`FEATURE_REVIEW`]; the review cards plan, §4), shared with the
//! frontend through `fixtures/review_msgs.json`: each entry parses to exactly the value here, and
//! that value serializes to exactly the entry. In a file of their own, so the other fixture files'
//! counts stay as they are.
use kaava_ipc::{ClientMsg, FEATURE_REVIEW, ServerMsg};
use serde_json::{Value, json};

fn entries(side: &str) -> Vec<(String, Value)> {
    let raw: Value = serde_json::from_str(include_str!("../fixtures/review_msgs.json")).unwrap();
    raw[side].as_array().unwrap().iter().map(|e| (e["name"].as_str().unwrap().to_owned(), e["json"].clone())).collect()
}

fn client(name: &str) -> ClientMsg {
    match name {
        "review_approve" => ClientMsg::ReviewApprove { session_id: 2 },
        "watch_reviews" => ClientMsg::WatchReviews,
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

fn server(name: &str) -> ServerMsg {
    let mark = |session_id, reviewed_at, unreviewed_since| ServerMsg::ReviewMark { session_id, reviewed_at, unreviewed_since };
    match name {
        "reviewed" => ServerMsg::Reviewed { session_id: 2, at: 1_764_166_200_000 },
        "review_mark_reviewed" => mark(2, Some(1_764_166_200_000), None),
        "review_mark_new_turn" => mark(2, Some(1_764_166_200_000), Some(1_764_166_500_000)),
        "review_mark_never" => mark(3, None, Some(1_764_160_000_000)),
        "review_mark_nothing" => mark(4, None, None),
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

#[test]
fn review_client_messages_match_the_fixture_both_ways() {
    let fx = entries("client");
    assert_eq!(fx.len(), 2);
    for (name, json) in fx {
        let want = client(&name);
        assert_eq!(serde_json::from_value::<ClientMsg>(json.clone()).unwrap_or_else(|e| panic!("{name}: {e}")), want, "{name}: deserialize");
        assert_eq!(serde_json::to_value(&want).unwrap(), json, "{name}: serialize");
    }
}

#[test]
fn review_server_messages_match_the_fixture_both_ways() {
    let fx = entries("server");
    assert_eq!(fx.len(), 5);
    for (name, json) in fx {
        let want = server(&name);
        assert_eq!(serde_json::from_value::<ServerMsg>(json.clone()).unwrap_or_else(|e| panic!("{name}: {e}")), want, "{name}: deserialize");
        assert_eq!(serde_json::to_value(&want).unwrap(), json, "{name}: serialize");
    }
}

/// Bad values never parse: a negative or text time, a missing session.
#[test]
fn a_bad_review_message_is_rejected() {
    for bad in [json!({"type": "reviewed", "session_id": 2, "at": -1}), json!({"type": "reviewed", "session_id": 2}), json!({"type": "review_mark", "reviewed_at": 1}), json!({"type": "review_mark", "session_id": 2, "unreviewed_since": "now"})] {
        assert!(serde_json::from_value::<ServerMsg>(bad.clone()).is_err(), "{bad}");
    }
    assert!(serde_json::from_value::<ClientMsg>(json!({"type": "review_approve"})).is_err());
}

/// A client from before the review (its own copy of the messages it knows, as kaava-native keeps)
/// skips a review message it does not know instead of failing on the stream: the messages are
/// additive, sent only to a client that asked (`watch_reviews`, `review_approve`).
#[test]
fn an_older_client_ignores_the_review_messages() {
    #[derive(serde::Deserialize, Debug)]
    #[serde(tag = "type", rename_all = "snake_case")]
    enum Old {
        Welcome {},
        #[serde(other)]
        Unknown,
    }
    for (_, json) in entries("server") {
        assert!(matches!(serde_json::from_value::<Old>(json).unwrap(), Old::Unknown));
    }
}

#[test]
fn the_feature_is_called_review() {
    assert_eq!(FEATURE_REVIEW, "review");
}
