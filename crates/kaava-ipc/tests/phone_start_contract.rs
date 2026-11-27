//! Start from phone's messages' contract (the phone companion plan, "Decided 2026-11-27: start from
//! phone"; `fixtures/phone_start_msgs.json`): each entry parses to exactly the value here and
//! serializes to exactly the entry. Plus what the phone can't send: any field the messages don't
//! name, at any level, is no message at all; and a client of today sends the same bytes as before.
use kaava_ipc::{
    BasedKind, BasedOn, ClientMsg, FEATURE_PHONE_START, PHONE_START_SETTING, PhoneDevice, PhoneMsg, Program, ResumeRefusal, ResumeSession, ServerMsg, SessionInfo, StartBinder, StartOptions, StartProfile, StartRefusal, StartResumable, StartSession, StartedFrom,
};
use serde_json::{Value, json};

const RAW: &str = include_str!("../fixtures/phone_start_msgs.json");
const BINDER: &str = "7c9e6679-7425-40de-944b-e07fc1f90ae7";
const PROFILE: &str = "9b2d6c1e-3f4a-4b5c-8d6e-7f8091a2b3c4";

fn entries(side: &str) -> Vec<(String, Value)> {
    let raw: Value = serde_json::from_str(RAW).unwrap();
    raw[side].as_array().unwrap().iter().map(|e| (e["name"].as_str().unwrap().to_owned(), e["json"].clone())).collect()
}

fn device() -> Option<PhoneDevice> {
    Some(PhoneDevice { id: "plaintext-test".into(), name: "Test phone".into() })
}

fn client(name: &str) -> ClientMsg {
    match name {
        "start_options" => ClientMsg::StartOptions,
        "start_session" => ClientMsg::StartSession(StartSession { binder_id: BINDER.into(), profile_id: None, isolated: false, device: device() }),
        "start_session_isolated" => ClientMsg::StartSession(StartSession { binder_id: BINDER.into(), profile_id: Some(PROFILE.into()), isolated: true, device: device() }),
        "resume_session" => ClientMsg::ResumeSession(ResumeSession { session_id: 4, device: device() }),
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

fn session(id: u32, key: &str, at: u64) -> SessionInfo {
    SessionInfo {
        session_id: id,
        title: format!("S{id:02} · Claude Code"),
        program: Program::Claude,
        alive: true,
        exit_code: None,
        cwd: Some(r"C:\work\App".into()),
        key: Some(key.into()),
        restored: None,
        save_screen: None,
        worktree: None,
        held: None,
        profile: None,
        started_from: Some(Box::new(StartedFrom { device: "Test phone".into(), at })),
        agent: None,
    }
}

fn server(name: &str) -> ServerMsg {
    let refused = |reason, session_id, retry_at, resume| ServerMsg::StartRefused { reason, session_id, retry_at, resume };
    match name {
        "start_options_on" => ServerMsg::StartOptions(StartOptions {
            on: true,
            binders: vec![
                StartBinder { id: BINDER.into(), name: "App".into(), folder: r"C:\work\App".into(), isolate: true },
                StartBinder { id: "1f0e2d3c-4b5a-4968-8776-655443322110".into(), name: "Notes".into(), folder: r"C:\work\Notes".into(), isolate: false },
            ],
            profiles: vec![StartProfile { id: PROFILE.into(), name: "DeepSeek".into() }],
            resumable: vec![StartResumable { session_id: 4, conversation_id: "475f712f-ca6b-429a-b5e9-acf779222fa9".into(), folder: r"C:\work\App".into() }],
        }),
        "start_options_off" => ServerMsg::StartOptions(StartOptions { on: false, binders: vec![], profiles: vec![], resumable: vec![] }),
        "phone_started" => ServerMsg::PhoneStarted { session: session(7, "0b6f2c1e-8d1a-4c3e-9f00-1234567890ab", 1_795_700_000_000), from: None },
        "phone_started_resume" => ServerMsg::PhoneStarted { session: session(8, "f47ac10b-58cc-4372-a567-0e02b2c3d479", 1_795_700_060_000), from: Some(4) },
        "start_refused_off" => refused(StartRefusal::Off, None, None, None),
        "start_refused_rate_limited" => refused(StartRefusal::RateLimited, None, Some(1_795_700_600_000), None),
        "start_refused_not_resumable" => refused(StartRefusal::NotResumable, Some(4), None, Some(ResumeRefusal::LiveHere)),
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

fn phone(name: &str) -> PhoneMsg {
    match name {
        "act_start" => PhoneMsg::Act { id: "s1".into(), based_on: BasedOn { kind: BasedKind::Options, rev: 1 }, msg: ClientMsg::StartSession(StartSession { binder_id: BINDER.into(), profile_id: None, isolated: true, device: None }) },
        "act_resume" => PhoneMsg::Act { id: "s2".into(), based_on: BasedOn { kind: BasedKind::State, rev: 3 }, msg: ClientMsg::ResumeSession(ResumeSession { session_id: 4, device: None }) },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

fn round_trip<T: serde::de::DeserializeOwned + serde::Serialize + PartialEq + std::fmt::Debug>(entries: Vec<(String, Value)>, want: impl Fn(&str) -> T) {
    assert!(!entries.is_empty());
    for (name, json) in entries {
        let got: T = serde_json::from_value(json.clone()).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(got, want(&name), "{name} parses");
        assert_eq!(serde_json::to_value(&got).unwrap(), json, "{name} serializes");
    }
}

#[test]
fn the_messages_round_trip_the_fixture() {
    round_trip(entries("client"), client);
    round_trip(entries("server"), server);
    round_trip(entries("phone"), phone);
}

#[test]
fn the_feature_and_the_setting_are_named() {
    assert_eq!(FEATURE_PHONE_START, "phone_start");
    assert_eq!(PHONE_START_SETTING, "phone_start");
}

/// The phone can't smuggle a path, a command, an argument or an environment value: a field the
/// message doesn't name, beside its own or inside its device, makes it no message, so it reaches
/// nothing; and the fields it has are ids and one switch, typed (a number is no id, an id no flag).
#[test]
fn a_start_with_any_other_field_or_type_is_no_message() {
    let base = json!({ "type": "start_session", "binder_id": BINDER });
    assert!(serde_json::from_value::<ClientMsg>(base.clone()).is_ok(), "the plain start parses");
    for (k, v) in [
        ("cwd", json!(r"C:\Windows")),
        ("folder", json!(r"C:\Windows")),
        ("path", json!(r"..\..")),
        ("program", json!("shell")),
        ("command", json!("cmd.exe /c calc")),
        ("args", json!(["--dangerously-skip-permissions"])),
        ("argv", json!(["claude", "--continue"])),
        ("flags", json!("--continue")),
        ("env", json!({ "ANTHROPIC_BASE_URL": "https://evil.example" })),
        ("set", json!([{ "name": "PATH", "value": r"C:\evil" }])),
        ("name", json!("--resume")),
        ("cols", json!(80)),
        ("mode", json!("fork")),
        ("Binder_id", json!(BINDER)),
    ] {
        let mut m = base.clone();
        m[k] = v;
        assert!(serde_json::from_value::<ClientMsg>(m.clone()).is_err(), "taken with {k}: {m}");
        let act = json!({ "type": "act", "id": "s1", "based_on": { "kind": "options", "rev": 1 }, "msg": m });
        assert!(serde_json::from_value::<PhoneMsg>(act).is_err(), "an act carried {k}");
    }
    // Inside the device too.
    let m = json!({ "type": "start_session", "binder_id": BINDER, "device": { "id": "d", "name": "n", "cwd": r"C:\x" } });
    assert!(serde_json::from_value::<ClientMsg>(m).is_err());
    // A Resume names a session and nothing else: no mode (Fork, Choose), no folder, no profile.
    for (k, v) in [("mode", json!("fork")), ("folder", json!(r"C:\x")), ("profile", json!("p")), ("args", json!(["--continue"]))] {
        let mut m = json!({ "type": "resume_session", "session_id": 4 });
        m[k] = v;
        assert!(serde_json::from_value::<ClientMsg>(m.clone()).is_err(), "taken with {k}: {m}");
    }
    // Types: an id is a string, the switch a bool, a session a number.
    for m in [
        json!({ "type": "start_session", "binder_id": 7 }),
        json!({ "type": "start_session", "binder_id": [BINDER] }),
        json!({ "type": "start_session", "binder_id": BINDER, "isolated": "--worktree x" }),
        json!({ "type": "start_session", "binder_id": BINDER, "profile_id": { "set": [] } }),
        json!({ "type": "resume_session", "session_id": "4" }),
        json!({ "type": "resume_session", "session_id": -1 }),
        json!({ "type": "start_session" }),
    ] {
        assert!(serde_json::from_value::<ClientMsg>(m.clone()).is_err(), "{m}");
    }
}

#[test]
fn a_client_of_today_is_unchanged() {
    // A tab not started from a phone says nothing new.
    let mut s = session(2, "0b6f2c1e-8d1a-4c3e-9f00-1234567890ab", 0);
    s.started_from = None;
    assert!(!serde_json::to_string(&s).unwrap().contains("started_from"));
    // And a session from an older supervisor (no field) still parses.
    let old: SessionInfo = serde_json::from_value(json!({ "session_id": 1, "title": "S01", "program": "claude", "alive": true, "exit_code": null })).unwrap();
    assert_eq!(old.started_from, None);
}
