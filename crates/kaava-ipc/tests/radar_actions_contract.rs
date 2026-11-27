//! The collision radar's actions' contract (docs/plans/2026-11-27-collision-radar.md, Tasks 6-7),
//! shared with the frontend (`apps/desktop/src/state/radarActions.test.ts`) through
//! `fixtures/radar_actions_msgs.json`: each entry parses to exactly the value here, and that value
//! serializes to exactly the entry. In a file of its own, so the other fixture files' counts stay.
use kaava_ipc::{ClientMsg, FEATURE_INTERRUPT, FEATURE_ISOLATE, IsolateFile, IsolatePending, IsolateRefusal, IsolateRung, Program, ReceiptReason, ReceiptState, ServerMsg, SessionInfo};
use serde_json::{Value, json};

fn entries(side: &str) -> Vec<(String, Value)> {
    let raw: Value = serde_json::from_str(include_str!("../fixtures/radar_actions_msgs.json")).unwrap();
    raw[side].as_array().unwrap().iter().map(|e| (e["name"].as_str().unwrap().to_owned(), e["json"].clone())).collect()
}

fn client(name: &str) -> ClientMsg {
    match name {
        "interrupt" => ClientMsg::Interrupt { session_id: 3 },
        "set_hold" => ClientMsg::SetHold { session_id: 3, on: true },
        "release" => ClientMsg::SetHold { session_id: u32::MAX, on: false },
        "isolate_check" => ClientMsg::IsolateCheck { session_id: 3 },
        "isolate" => ClientMsg::Isolate { session_id: 3, plan_id: "3-0".into(), prompt: "You're continuing the work of another Claude Code session (S03).
Edit only files inside your worktree.".into() },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

fn server(name: &str) -> ServerMsg {
    match name {
        "interrupted" => ServerMsg::Interrupted { session_id: 3 },
        "interrupt_refused" => ServerMsg::InterruptRefused { session_id: 2, reason: ReceiptReason::NotWorking },
        "receipt_on_hold" => ServerMsg::Receipt { id: "m1".into(), session_id: 3, state: ReceiptState::Held, reason: Some(ReceiptReason::OnHold) },
        "spawned_held" => ServerMsg::Spawned {
            session: SessionInfo { session_id: 3, title: "S03 · Claude Code".into(), program: Program::Claude, alive: true, exit_code: None, cwd: None, key: None, restored: None, save_screen: None, worktree: None, held: Some(true), profile: None, started_from: None, agent: None },
        },
        "isolate_plan" => ServerMsg::IsolatePlan {
            session_id: 3,
            plan_id: "3-0".into(),
            rung: IsolateRung::FreshWithBrief,
            name: "kaava-s03".into(),
            branch: "worktree-kaava-s03".into(),
            base: Some("a1b2c3d4e5f6a7b8c9d0a1b2c3d4e5f6a7b8c9d0".into()),
            folder: r"C:\Work\App\.claude\worktrees\kaava-s03".into(),
            shared: r"C:\Work\App".into(),
            files: vec![IsolateFile { path: r"C:\Work\App\src\reader\progress.ts".into(), also_by: vec![2] }, IsolateFile { path: r"C:\Work\App\src\reader\tests.ts".into(), also_by: vec![] }],
            prompt: "You're continuing the work of another Claude Code session (S03).".into(),
        },
        "isolate_plan_bare" => ServerMsg::IsolatePlan {
            session_id: 4,
            plan_id: "4-1".into(),
            rung: IsolateRung::FreshWithBrief,
            name: "kaava-s04".into(),
            branch: "worktree-kaava-s04".into(),
            base: None,
            folder: r"C:\Work\App\.claude\worktrees\kaava-s04".into(),
            shared: r"C:\Work\App".into(),
            files: vec![],
            prompt: "Pick up the request from here.".into(),
        },
        "isolate_refused" => ServerMsg::IsolateRefused { session_id: 3, reason: IsolateRefusal::Synced, detail: Some("not isolated: the repository is in a folder OneDrive syncs, which breaks worktrees".into()) },
        "isolate_refused_stale" => ServerMsg::IsolateRefused { session_id: 3, reason: IsolateRefusal::Stale, detail: None },
        "isolated" => ServerMsg::Isolated { session_id: 3, new_session_id: 5, worktree: r"C:\Work\App\.claude\worktrees\kaava-s03".into(), branch: "worktree-kaava-s03".into() },
        "isolate_pending" => ServerMsg::IsolatePending { session_id: 3, new_session_id: Some(5), reason: IsolatePending::Elsewhere },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

#[test]
fn the_radar_action_messages_match_the_shared_fixture_both_ways() {
    assert_eq!((FEATURE_INTERRUPT, FEATURE_ISOLATE), ("interrupt", "isolate"));
    for (name, j) in entries("client") {
        assert_eq!(serde_json::from_value::<ClientMsg>(j.clone()).unwrap_or_else(|e| panic!("{name}: {e}")), client(&name), "{name}: parse");
        assert_eq!(serde_json::to_value(client(&name)).unwrap(), j, "{name}: serialize");
    }
    for (name, j) in entries("server") {
        assert_eq!(serde_json::from_value::<ServerMsg>(j.clone()).unwrap_or_else(|e| panic!("{name}: {e}")), server(&name), "{name}: parse");
        assert_eq!(serde_json::to_value(server(&name)).unwrap(), j, "{name}: serialize");
    }
}

/// `on` is required, a session id is a u32, a refusal's reason is one of the listed words, and a
/// session that isn't held says nothing about it (a v1 client never sees the field).
#[test]
fn a_bad_action_message_is_refused_and_an_unheld_session_has_no_held_field() {
    assert!(serde_json::from_value::<ClientMsg>(json!({"type": "set_hold", "session_id": 3})).is_err());
    assert!(serde_json::from_value::<ClientMsg>(json!({"type": "interrupt", "session_id": -1})).is_err());
    assert!(serde_json::from_value::<ClientMsg>(json!({"type": "interrupt", "session_id": 4294967296u64})).is_err());
    assert!(serde_json::from_value::<ServerMsg>(json!({"type": "interrupt_refused", "session_id": 1, "reason": "busy"})).is_err());
    assert!(serde_json::from_value::<ServerMsg>(json!({"type": "interrupt_refused", "session_id": 1})).is_err());
    for r in ["on_hold", "not_working"] {
        let v: ReceiptReason = serde_json::from_value(json!(r)).unwrap_or_else(|e| panic!("{r}: {e}"));
        assert_eq!(serde_json::to_value(v).unwrap(), json!(r));
    }
    let info = SessionInfo { session_id: 1, title: "S01".into(), program: Program::Shell, alive: true, exit_code: None, cwd: None, key: None, restored: None, save_screen: None, worktree: None, held: None, profile: None, started_from: None, agent: None };
    assert!(serde_json::to_value(&info).unwrap().get("held").is_none());
}

/// Isolate: a plan id and a prompt are required, every word is one of the listed ones, and the
/// rung, refusal and pending words are the names the frontend switches on.
#[test]
fn a_bad_isolate_message_is_refused_and_its_words_are_fixed() {
    assert!(serde_json::from_value::<ClientMsg>(json!({"type": "isolate", "session_id": 3, "prompt": "x"})).is_err());
    assert!(serde_json::from_value::<ClientMsg>(json!({"type": "isolate", "session_id": 3, "plan_id": "3-0"})).is_err());
    assert!(serde_json::from_value::<ServerMsg>(json!({"type": "isolate_refused", "session_id": 3, "reason": "busy"})).is_err());
    assert!(serde_json::from_value::<ServerMsg>(json!({"type": "isolate_pending", "session_id": 3, "reason": "moved"})).is_err());
    for (w, v) in [("enter_worktree", IsolateRung::EnterWorktree), ("resume_in_worktree", IsolateRung::ResumeInWorktree), ("fresh_with_brief", IsolateRung::FreshWithBrief)] {
        assert_eq!(serde_json::to_value(v).unwrap(), json!(w));
    }
    for w in ["no_session", "not_claude", "ended", "not_linked", "isolated", "not_a_repo", "network", "synced", "too_long", "no_name", "stale", "no_rung"] {
        let v: IsolateRefusal = serde_json::from_value(json!(w)).unwrap_or_else(|e| panic!("{w}: {e}"));
        assert_eq!(serde_json::to_value(v).unwrap(), json!(w));
    }
    for w in ["starting", "not_linked", "elsewhere", "ended"] {
        let v: IsolatePending = serde_json::from_value(json!(w)).unwrap_or_else(|e| panic!("{w}: {e}"));
        assert_eq!(serde_json::to_value(v).unwrap(), json!(w));
    }
}
