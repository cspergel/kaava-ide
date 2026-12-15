use kaava_ipc::{ClientMsg, Program, ServerMsg, SessionInfo, TabRecord, WindowPlacement};
use serde_json::{Value, json};

fn fixture() -> Vec<(String, Value)> {
    let raw: Value = serde_json::from_str(include_str!("../fixtures/client_msgs.json")).unwrap();
    raw.as_array()
        .unwrap()
        .iter()
        .map(|e| (e["name"].as_str().unwrap().to_string(), e["json"].clone()))
        .collect()
}

fn placement() -> WindowPlacement {
    WindowPlacement { monitor: Some(r"\\.\DISPLAY2".into()), x: -1928, y: -8, width: 1600, height: 900, dpi: 144, maximized: true }
}

fn expected(name: &str) -> ClientMsg {
    match name {
        "hello" => ClientMsg::Hello { token: "t0k".into(), role: None },
        "spawn" => ClientMsg::Spawn { program: Program::Claude, cwd: Some("C:\\work".into()), cols: 120, rows: 40, profile: None, command: None },
        "spawn_no_cwd" => ClientMsg::Spawn { program: Program::Shell, cwd: None, cols: 80, rows: 24, profile: None, command: None },
        "list" => ClientMsg::List,
        "attach" => ClientMsg::Attach { session_id: 3 },
        "detach" => ClientMsg::Detach { session_id: 3 },
        "input" => ClientMsg::Input { session_id: 3, data: "\u{3}".into() },
        "resize" => ClientMsg::Resize { session_id: 3, cols: 100, rows: 30 },
        "kill" => ClientMsg::Kill { session_id: 3 },
        "shutdown" => ClientMsg::Shutdown,
        "focus" => ClientMsg::Focus { session_id: 3 },
        "pause" => ClientMsg::Pause { session_id: 3 },
        "resume" => ClientMsg::Resume { session_id: 3 },
        "watch_signals" => ClientMsg::WatchSignals,
        "load_state" => ClientMsg::LoadState { client: "desktop".into() },
        "save_window" => ClientMsg::SaveWindow { client: "desktop".into(), placement: placement() },
        "save_layout" => ClientMsg::SaveLayout {
            client: "desktop".into(),
            tabs: vec![
                TabRecord { position: 0, session_key: "0b6f2c1e-8d1a-4c3e-9f00-1234567890ab".into(), project: Some(r"C:\work\App".into()) },
                TabRecord { position: 1, session_key: "f47ac10b-58cc-4372-a567-0e02b2c3d479".into(), project: None },
            ],
            layout: json!({"preset": "focus", "split": {"mode": "side", "ratio": 0.5}}),
        },
        "set_setting" => ClientMsg::SetSetting { key: "theme".into(), value: "dark".into() },
        "flush" => ClientMsg::Flush,
        "set_save_screen" => ClientMsg::SetSaveScreen { session_id: 3, on: false },
        "set_project_save_screens" => ClientMsg::SetProjectSaveScreens { path: r"C:\work".into(), on: false },
        "clear_saved" => ClientMsg::ClearSaved { session_id: Some(3) },
        "clear_saved_all" => ClientMsg::ClearSaved { session_id: None },
        "reopen" => ClientMsg::Reopen { session_id: 3 },
        "watch_links" => ClientMsg::WatchLinks,
        "watch_hooks" => ClientMsg::WatchHooks,
        "agent_report" => ClientMsg::AgentReport { session_id: 3, agent: Some("a1".into()) },
        "ask_detail" => ClientMsg::AskDetail { session_id: 3, ask: 4 },
        "hooks_status" => ClientMsg::HooksStatus,
        "hooks_test" => ClientMsg::HooksTest,
        // Missions (kaava-native Step 2).
        "watch_missions" => ClientMsg::WatchMissions,
        "rename_mission" => ClientMsg::RenameMission { id: 2, title: "Mine".into() },
        "merge_missions" => ClientMsg::MergeMissions { from: 2, into: 1 },
        "split_mission" => ClientMsg::SplitMission { session_id: 3 },
        "resume_check" => ClientMsg::ResumeCheck { session_id: 3 },
        "brief" => ClientMsg::Brief { session_id: 3 },
        "resume_agent" => ClientMsg::ResumeAgent { session_id: 3, mode: kaava_ipc::ResumeMode::Resume, folder: None, profile: None, conversation: None },
        "resume_agent_folder" => ClientMsg::ResumeAgent { session_id: 3, mode: kaava_ipc::ResumeMode::Fork, folder: Some("C:\\work".into()), profile: None, conversation: None },
        "spawn_isolated" => ClientMsg::SpawnIsolated { cwd: r"C:\work\App".into(), name: Some("Fix the lint".into()), cols: 120, rows: 40, profile: None },
        "spawn_isolated_unnamed" => ClientMsg::SpawnIsolated { cwd: r"C:\work\App".into(), name: None, cols: 120, rows: 40, profile: None },
        "ignore_worktrees" => ClientMsg::IgnoreWorktrees { path: r"C:\work\App".into(), add: true },
        // The Spy (the Spy plan, Task 4).
        "watch_spy" => ClientMsg::WatchSpy,
        "watch_spy_batched" => ClientMsg::WatchSpyBatched,
        "spy_detail" => ClientMsg::SpyDetail { session_id: 3, child: "a8f8f27e2f359095d".into() },
        // What the desktop reads (the change-request plan, CM-A1), sent once after `welcome`.
        "client_features" => ClientMsg::ClientFeatures { features: vec!["cos_changes".into()] },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

#[test]
fn client_messages_match_shared_fixture_in_both_directions() {
    let fx = fixture();
    assert_eq!(fx.len(), 45, "every ClientMsg variant needs a fixture entry");
    for (name, json) in fx {
        let want = expected(&name);
        let parsed: ClientMsg =
            serde_json::from_value(json.clone()).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(parsed, want, "{name}: deserialize");
        assert_eq!(serde_json::to_value(&want).unwrap(), json, "{name}: serialize");
    }
}

/// A placement is whole numbers: a negative or fractional size, or a DPI that is not a number, does
/// not parse.
#[test]
fn a_bad_placement_is_rejected() {
    let good = json!({"type": "save_window", "client": "desktop", "placement": {"x": 0, "y": 0, "width": 800, "height": 600, "dpi": 96, "maximized": false}});
    assert!(serde_json::from_value::<ClientMsg>(good.clone()).is_ok(), "no monitor is fine");
    for (field, bad) in [("width", json!(-1)), ("height", json!(1.5)), ("dpi", json!("96")), ("x", json!(null)), ("maximized", json!(1)), ("x", json!(2_147_483_648_i64))] {
        let mut m = good.clone();
        m["placement"][field] = bad.clone();
        assert!(serde_json::from_value::<ClientMsg>(m).is_err(), "{field}: {bad}");
    }
}

#[test]
fn unknown_message_type_is_rejected() {
    assert!(serde_json::from_str::<ClientMsg>(r#"{"type":"format_disk"}"#).is_err());
}

#[test]
fn spawn_with_wrong_field_type_is_rejected() {
    let bad = r#"{"type":"spawn","program":"claude","cwd":null,"cols":-1,"rows":24}"#;
    assert!(serde_json::from_str::<ClientMsg>(bad).is_err());
}

#[test]
fn server_messages_have_the_shape_the_frontend_switches_on() {
    let info = SessionInfo {
        session_id: 2,
        title: "S02 · Shell".into(),
        program: Program::Shell,
        alive: false,
        exit_code: Some(7),
        cwd: None,
        key: None,
        restored: None,
        save_screen: None,
        worktree: None,
        held: None,
        profile: None, started_from: None, agent: None,
    };
    assert_eq!(
        serde_json::to_value(ServerMsg::Spawned { session: info }).unwrap(),
        json!({"type":"spawned","session":{"session_id":2,"title":"S02 · Shell","program":"shell","alive":false,"exit_code":7}})
    );
    assert_eq!(
        serde_json::to_value(ServerMsg::Exited { session_id: 3, exit_code: None, killed: false }).unwrap(),
        json!({"type":"exited","session_id":3,"exit_code":null})
    );
    assert_eq!(
        serde_json::to_value(ServerMsg::Error { message: "x".into() }).unwrap(),
        json!({"type":"error","message":"x"})
    );
}

fn claude_info() -> SessionInfo {
    SessionInfo { session_id: 1, title: "S01 · Claude".into(), program: Program::Claude, alive: true, exit_code: None, cwd: None, key: None, restored: None, save_screen: None, worktree: None, held: None, profile: None, started_from: None, agent: None }
}

#[test]
fn remaining_server_messages_have_the_shape_the_frontend_switches_on() {
    let info_json = json!({"session_id":1,"title":"S01 · Claude","program":"claude","alive":true,"exit_code":null});
    assert_eq!(
        serde_json::to_value(ServerMsg::Welcome { supervisor_version: "0.0.1".into(), features: vec!["focus".into()] }).unwrap(),
        json!({"type":"welcome","supervisor_version":"0.0.1","features":["focus"]})
    );
    // An older supervisor's welcome has no `features`: it understands none of the optional messages.
    assert_eq!(
        serde_json::from_value::<ServerMsg>(json!({"type":"welcome","supervisor_version":"0.0.0"})).unwrap(),
        ServerMsg::Welcome { supervisor_version: "0.0.0".into(), features: vec![] }
    );
    assert_eq!(
        serde_json::to_value(ServerMsg::Sessions { sessions: vec![claude_info()] }).unwrap(),
        json!({"type":"sessions","sessions":[info_json]})
    );
    assert_eq!(
        serde_json::to_value(ServerMsg::Sessions { sessions: vec![] }).unwrap(),
        json!({"type":"sessions","sessions":[]})
    );
    assert_eq!(
        serde_json::to_value(ServerMsg::Attached { session: claude_info(), kitty_flags: 5, catch_up: false, cols: None, rows: None }).unwrap(),
        json!({"type":"attached","session":info_json,"kitty_flags":5})
    );
    // `catch_up` is sent only when true: every other `attached` reads exactly as before.
    assert_eq!(
        serde_json::to_value(ServerMsg::Attached { session: claude_info(), kitty_flags: 0, catch_up: true, cols: None, rows: None }).unwrap(),
        json!({"type":"attached","session":info_json,"kitty_flags":0,"catch_up":true})
    );
    assert_eq!(
        serde_json::to_value(ServerMsg::Activity { session_id: 4 }).unwrap(),
        json!({"type":"activity","session_id":4})
    );
    // An older supervisor's `attached` has no `kitty_flags`: it tracks none, so none are on.
    assert_eq!(
        serde_json::from_value::<ServerMsg>(json!({"type":"attached","session":info_json})).unwrap(),
        ServerMsg::Attached { session: claude_info(), kitty_flags: 0, catch_up: false, cols: None, rows: None }
    );
    assert_eq!(
        serde_json::to_value(ServerMsg::Kitty { session_id: 1, flags: 5 }).unwrap(),
        json!({"type":"kitty","session_id":1,"flags":5})
    );
}

#[test]
fn server_messages_round_trip() {
    let all = [
        ServerMsg::Welcome {
            supervisor_version: "0.0.1".into(),
            features: vec![kaava_ipc::FEATURE_FOCUS.into(), kaava_ipc::FEATURE_KITTY.into(), kaava_ipc::FEATURE_PAUSE.into(), kaava_ipc::FEATURE_SNAPSHOT.into()],
        },
        ServerMsg::Spawned { session: claude_info() },
        ServerMsg::Sessions { sessions: vec![claude_info()] },
        ServerMsg::Attached { session: claude_info(), kitty_flags: 29, catch_up: false, cols: None, rows: None },
        ServerMsg::Attached { session: claude_info(), kitty_flags: 1, catch_up: true, cols: None, rows: None },
        ServerMsg::Attached { session: claude_info(), kitty_flags: 0, catch_up: false, cols: Some(80), rows: Some(24) },
        ServerMsg::Activity { session_id: 2 },
        ServerMsg::Kitty { session_id: 9, flags: 1 },
        ServerMsg::Exited { session_id: 3, exit_code: Some(1), killed: false },
        ServerMsg::Error { message: "x".into() },
    ];
    for msg in all {
        let text = serde_json::to_string(&msg).unwrap();
        assert_eq!(serde_json::from_str::<ServerMsg>(&text).unwrap(), msg, "{text}");
    }
}

/// `attached`'s snapshot size (FEATURE_SNAPSHOT) is sent only with a snapshot, as u16s: absent
/// otherwise, so every other `attached` reads exactly as before, and out of range is refused.
#[test]
fn attached_carries_the_snapshot_size_only_when_there_is_one() {
    let info_json = json!({"session_id":1,"title":"S01 · Claude","program":"claude","alive":true,"exit_code":null});
    assert_eq!(
        serde_json::to_value(ServerMsg::Attached { session: claude_info(), kitty_flags: 0, catch_up: false, cols: Some(120), rows: Some(30) }).unwrap(),
        json!({"type":"attached","session":info_json,"kitty_flags":0,"cols":120,"rows":30})
    );
    assert_eq!(
        serde_json::from_value::<ServerMsg>(json!({"type":"attached","session":info_json,"kitty_flags":0})).unwrap(),
        ServerMsg::Attached { session: claude_info(), kitty_flags: 0, catch_up: false, cols: None, rows: None }
    );
    for bad in [json!(65536), json!(-1), json!("80"), json!(1.5)] {
        let m = json!({"type":"attached","session":info_json,"kitty_flags":0,"cols":bad,"rows":30});
        assert!(serde_json::from_value::<ServerMsg>(m).is_err(), "cols {bad}");
    }
    assert_eq!(kaava_ipc::FEATURE_SNAPSHOT, "snapshot");
}
