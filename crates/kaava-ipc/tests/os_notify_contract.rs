//! The Windows notification's contract (the review cards plan, Task 9, "Decided 2026-11-28";
//! `FEATURE_OS_NOTIFY`), shared with the desktop through `fixtures/os_notify_msgs.json`: each entry
//! parses to exactly the value here, and that value serializes to exactly the entry. In a file of
//! its own, so the other fixture files' counts stay as they are.
use kaava_ipc::{ClientMsg, FEATURE_OS_NOTIFY, OS_NOTIFY_SETTING, OsShortcut, ServerMsg};
use serde_json::{Value, json};

fn entries(side: &str) -> Vec<(String, Value)> {
    let raw: Value = serde_json::from_str(include_str!("../fixtures/os_notify_msgs.json")).unwrap();
    raw[side].as_array().unwrap().iter().map(|e| (e["name"].as_str().unwrap().to_owned(), e["json"].clone())).collect()
}

fn client(name: &str) -> ClientMsg {
    match name {
        "os_notify_status" => ClientMsg::OsNotifyStatus { identifier: "ai.kaava.desktop".into() },
        "os_notify_create" => ClientMsg::OsNotifyShortcut { identifier: "ai.kaava.desktop.g7test".into(), create: true },
        "os_notify_remove" => ClientMsg::OsNotifyShortcut { identifier: "ai.kaava.desktop".into(), create: false },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

fn shortcut(name: &str, app_id: &str, exists: bool) -> OsShortcut {
    OsShortcut { path: format!(r"C:\Users\someone\AppData\Roaming\Microsoft\Windows\Start Menu\Programs\{name}.lnk"), target: r"C:\Kaava\kaava-desktop.exe".into(), app_id: app_id.into(), exists, ours: exists }
}

fn server(name: &str) -> ServerMsg {
    match name {
        "os_notify_missing" => ServerMsg::OsNotify { on: true, shortcut: shortcut("Kaava", "ai.kaava.desktop", false), message: None },
        "os_notify_made" => ServerMsg::OsNotify { on: false, shortcut: shortcut("Kaava (test)", "ai.kaava.desktop.g7test", true), message: None },
        "os_notify_refused" => {
            let s = OsShortcut { ours: false, ..shortcut("Kaava", "ai.kaava.desktop", true) };
            let message = Some(format!("{} isn't the shortcut Kaava made (another target or id): left as it is", s.path));
            ServerMsg::OsNotify { on: true, shortcut: s, message }
        }
        "notify_open" => ServerMsg::NotifyOpen { session_id: 3 },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

#[test]
fn the_client_messages_match_the_fixture_both_ways() {
    let fx = entries("client");
    assert_eq!(fx.len(), 3);
    for (name, json) in fx {
        let want = client(&name);
        assert_eq!(serde_json::from_value::<ClientMsg>(json.clone()).unwrap_or_else(|e| panic!("{name}: {e}")), want, "{name}: deserialize");
        assert_eq!(serde_json::to_value(&want).unwrap(), json, "{name}: serialize");
    }
}

#[test]
fn the_server_messages_match_the_fixture_both_ways() {
    let fx = entries("server");
    assert_eq!(fx.len(), 4);
    for (name, json) in fx {
        let want = server(&name);
        assert_eq!(serde_json::from_value::<ServerMsg>(json.clone()).unwrap_or_else(|e| panic!("{name}: {e}")), want, "{name}: deserialize");
        assert_eq!(serde_json::to_value(&want).unwrap(), json, "{name}: serialize");
    }
    assert_eq!((FEATURE_OS_NOTIFY, OS_NOTIFY_SETTING), ("os_notify", "os_notify"));
}

/// Nothing is guessed: no identifier, Create as text, a shortcut without its state, a negative tab.
#[test]
fn a_bad_message_is_rejected() {
    for bad in [json!({"type": "os_notify_status"}), json!({"type": "os_notify_shortcut", "identifier": "ai.kaava.desktop"}), json!({"type": "os_notify_shortcut", "identifier": "ai.kaava.desktop", "create": "yes"})] {
        assert!(serde_json::from_value::<ClientMsg>(bad.clone()).is_err(), "{bad}");
    }
    for bad in [
        json!({"type": "os_notify", "on": true}),
        json!({"type": "os_notify", "on": true, "shortcut": {"path": "p", "target": "t", "app_id": "a", "exists": true}}),
        json!({"type": "notify_open", "session_id": -1}),
        json!({"type": "notify_open"}),
    ] {
        assert!(serde_json::from_value::<ServerMsg>(bad.clone()).is_err(), "{bad}");
    }
}
