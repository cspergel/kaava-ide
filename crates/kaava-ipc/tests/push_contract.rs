//! Push channels' and the trigger feed's messages' contract ([`FEATURE_PUSH`], [`FEATURE_TRIGGERS`];
//! the phone companion plan, §4.1), shared with the frontend through `fixtures/push_msgs.json`:
//! each entry parses to exactly the value here, and that value serializes to exactly the entry. In
//! a file of its own, so the other fixture files' counts stay as they are. And the key's schema
//! test: no message to a client can carry a key's value or a webhook's URL.
use kaava_ipc::{ClientMsg, FEATURE_PUSH, FEATURE_TRIGGERS, PushChannel, PushEdit, PushKeySlot, PushKind, PushLast, PushLevel, PushState, SecretText, ServerMsg, TriggerKind};
use serde_json::Value;

fn entries(side: &str) -> Vec<(String, Value)> {
    let raw: Value = serde_json::from_str(include_str!("../fixtures/push_msgs.json")).unwrap();
    raw[side].as_array().unwrap().iter().map(|e| (e["name"].as_str().unwrap().to_owned(), e["json"].clone())).collect()
}

const TOPIC: &str = "kaava-0123456789abcdef0123456789abcdef";

fn client(name: &str) -> ClientMsg {
    let edit = |kind, on, level| PushEdit { kind, on, level, url: None, header: None, new_topic: false, quiet: None };
    match name {
        "watch_triggers" => ClientMsg::WatchTriggers,
        "push_channels" => ClientMsg::PushChannels,
        "push_save_ntfy" => ClientMsg::PushSave { channel: PushEdit { url: Some("https://ntfy.sh".into()), quiet: Some([1320, 420]), ..edit(PushKind::Ntfy, true, PushLevel::Minimal) } },
        "push_save_new_topic" => ClientMsg::PushSave { channel: PushEdit { new_topic: true, ..edit(PushKind::Ntfy, false, PushLevel::Summary) } },
        "push_save_webhook" => ClientMsg::PushSave { channel: PushEdit { header: Some("Authorization".into()), ..edit(PushKind::Webhook, true, PushLevel::Detailed) } },
        "push_key_token" => ClientMsg::PushKey { kind: PushKind::Ntfy, slot: PushKeySlot::Token, value: Some(SecretText::new("tk-fixture-0000".into())) },
        "push_key_url" => ClientMsg::PushKey { kind: PushKind::Webhook, slot: PushKeySlot::Url, value: Some(SecretText::new("https://hooks.example.com/x".into())) },
        "push_key_clear" => ClientMsg::PushKey { kind: PushKind::Webhook, slot: PushKeySlot::Token, value: None },
        "push_test" => ClientMsg::PushTest { kind: PushKind::Webhook },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

fn off(kind: PushKind, url: &str) -> PushChannel {
    PushChannel { kind, on: false, level: PushLevel::Minimal, url: url.into(), topic: None, header: None, key_set: false, url_set: false, paused: false, last: None, quiet: None, preview: "{}".into() }
}

fn server(name: &str) -> ServerMsg {
    match name {
        "trigger_done" => ServerMsg::Trigger { session_id: 2, kind: TriggerKind::Done, at: 1_795_700_000_000 },
        "trigger_needs_you" => ServerMsg::Trigger { session_id: 3, kind: TriggerKind::NeedsYou, at: 1_795_700_060_000 },
        "trigger_failed" => ServerMsg::Trigger { session_id: 4, kind: TriggerKind::Failed, at: 1_795_700_000_500 },
        "push_channels" => ServerMsg::PushChannels {
            channels: vec![
                PushChannel {
                    on: true,
                    topic: Some(TOPIC.into()),
                    key_set: true,
                    last: Some(PushLast { state: PushState::Sent, at: 1_795_700_000_000, detail: None }),
                    quiet: Some([1320, 420]),
                    preview: format!(r#"{{"topic":"{TOPIC}","title":"Kaava","message":"App · S02 Done"}}"#),
                    ..off(PushKind::Ntfy, "https://ntfy.sh")
                },
                PushChannel {
                    on: true,
                    level: PushLevel::Summary,
                    header: Some("Authorization".into()),
                    url_set: true,
                    paused: true,
                    last: Some(PushLast { state: PushState::Failed, at: 1_795_700_000_100, detail: Some("HTTP 500".into()) }),
                    ..off(PushKind::Webhook, "hooks.example.com")
                },
            ],
        },
        "push_channels_off" => ServerMsg::PushChannels { channels: vec![off(PushKind::Ntfy, "https://ntfy.sh"), off(PushKind::Webhook, "")] },
        "push_refused" => ServerMsg::PushRefused { kind: PushKind::Webhook, message: "set the webhook's URL first".into() },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

#[test]
fn client_messages_round_trip_the_fixtures() {
    let e = entries("client");
    assert_eq!(e.len(), 9);
    for (name, json) in e {
        let want = client(&name);
        assert_eq!(serde_json::from_value::<ClientMsg>(json.clone()).unwrap(), want, "{name}");
        assert_eq!(serde_json::to_value(&want).unwrap(), json, "{name}");
    }
}

#[test]
fn server_messages_round_trip_the_fixtures() {
    let e = entries("server");
    assert_eq!(e.len(), 6);
    for (name, json) in e {
        let want = server(&name);
        assert_eq!(serde_json::from_value::<ServerMsg>(json.clone()).unwrap(), want, "{name}");
        assert_eq!(serde_json::to_value(&want).unwrap(), json, "{name}");
    }
}

#[test]
fn the_features_are_named() {
    assert_eq!((FEATURE_PUSH, FEATURE_TRIGGERS), ("push", "triggers"));
}

/// No server message has a field that could carry a key or a webhook's URL: a channel says
/// `key_set` and `url_set`, and its `url` field is a host for a webhook.
#[test]
fn no_message_to_a_client_carries_a_key() {
    let all = serde_json::to_string(&server("push_channels")).unwrap();
    for field in ["\"value\"", "\"token\"", "\"secret\"", "\"key\":"] {
        assert!(!all.contains(field), "{field} in {all}");
    }
    // A key's text sent in is never printed: its Debug says nothing.
    let k = client("push_key_token");
    assert!(!format!("{k:?}").contains("tk-fixture"), "{k:?}");
}
