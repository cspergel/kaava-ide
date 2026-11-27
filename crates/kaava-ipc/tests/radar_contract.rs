//! The collision radar's messages' contract ([`FEATURE_COLLISIONS`]) through
//! `fixtures/radar_msgs.json`: each entry parses to exactly the value here, and that value
//! serializes to exactly the entry. In a file of their own, as the repo messages', so the other
//! fixture files' counts stay as they are.
use kaava_ipc::{ClearReason, ClientMsg, CollisionBy, CollisionFile, CollisionLevel, FEATURE_COLLISIONS, ServerMsg, TouchedFile};
use serde_json::{Value, json};

const ID: &str = "both_edited-2-3-00c0ffee00c0ffee";

fn entries(side: &str) -> Vec<(String, Value)> {
    let raw: Value = serde_json::from_str(include_str!("../fixtures/radar_msgs.json")).unwrap();
    raw[side].as_array().unwrap().iter().map(|e| (e["name"].as_str().unwrap().to_owned(), e["json"].clone())).collect()
}

fn client(name: &str) -> ClientMsg {
    match name {
        "watch_collisions" => ClientMsg::WatchCollisions,
        "collision_dismiss" => ClientMsg::CollisionDismiss { id: ID.into() },
        "touched_files" => ClientMsg::TouchedFiles { session_id: 3 },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

fn by(session_id: u32, child: Option<&str>, at: u64) -> CollisionBy {
    CollisionBy { session_id, child: child.map(str::to_owned), at }
}

fn server(name: &str) -> ServerMsg {
    match name {
        "collision_both_edited" => ServerMsg::Collision {
            id: ID.into(),
            level: CollisionLevel::BothEdited,
            sessions: vec![2, 3],
            worktree: r"C:\work\App".into(),
            other_worktree: None,
            files: vec![CollisionFile { path: r"C:\work\App\src\reader\progress.ts".into(), by: vec![by(2, None, 1_764_100_920_000), by(3, Some("a8f8f27e2f359095d"), 1_764_101_100_000)] }],
            more: 2,
            since: 1_764_101_100_000,
            dirty: true,
        },
        "collision_merge_overlap" => ServerMsg::Collision {
            id: "merge_overlap-2-4-00c0ffee00c0ffee".into(),
            level: CollisionLevel::MergeOverlap,
            sessions: vec![2, 4],
            worktree: r"C:\work\App".into(),
            other_worktree: Some(r"C:\work\App\.claude\worktrees\kaava-s04-tests".into()),
            files: vec![CollisionFile { path: r"C:\work\App\src\a.rs".into(), by: vec![by(2, None, 1_764_100_920_000), by(4, None, 1_764_100_930_000)] }],
            more: 0,
            since: 1_764_100_930_000,
            dirty: false,
        },
        "collision_edited_outside" => ServerMsg::Collision {
            id: "edited_outside-3-3-00c0ffee00c0ffee".into(),
            level: CollisionLevel::EditedOutside,
            sessions: vec![3],
            worktree: r"C:\work\App".into(),
            other_worktree: None,
            files: vec![CollisionFile { path: r"C:\work\App\src\a.rs".into(), by: vec![by(3, None, 1_764_101_200_000)] }],
            more: 0,
            since: 1_764_101_200_000,
            dirty: true,
        },
        "collision_cleared" => ServerMsg::CollisionCleared { id: ID.into(), reason: ClearReason::Clean },
        "collision_cleared_dismissed" => ServerMsg::CollisionCleared { id: ID.into(), reason: ClearReason::Dismissed },
        "touched_files" => ServerMsg::TouchedFiles {
            session_id: 3,
            files: vec![
                TouchedFile { path: r"C:\work\App\src\reader\progress.ts".into(), at: 1_764_101_100_000, edits: 4, dirty: Some(true), also_by: vec![2], also_elsewhere: vec![4] },
                TouchedFile { path: r"C:\Users\me\notes.txt".into(), at: 1_764_101_000_000, edits: 1, dirty: None, also_by: vec![], also_elsewhere: vec![] },
            ],
        },
        "touched_files_none" => ServerMsg::TouchedFiles { session_id: 9, files: vec![] },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

#[test]
fn radar_client_messages_match_the_fixture_both_ways() {
    let fx = entries("client");
    assert_eq!(fx.len(), 3);
    for (name, json) in fx {
        let want = client(&name);
        assert_eq!(serde_json::from_value::<ClientMsg>(json.clone()).unwrap_or_else(|e| panic!("{name}: {e}")), want, "{name}: deserialize");
        assert_eq!(serde_json::to_value(&want).unwrap(), json, "{name}: serialize");
    }
}

#[test]
fn radar_server_messages_match_the_fixture_both_ways() {
    let fx = entries("server");
    assert_eq!(fx.len(), 7);
    for (name, json) in fx {
        let want = server(&name);
        assert_eq!(serde_json::from_value::<ServerMsg>(json.clone()).unwrap_or_else(|e| panic!("{name}: {e}")), want, "{name}: deserialize");
        assert_eq!(serde_json::to_value(&want).unwrap(), json, "{name}: serialize");
    }
}

/// Every level and reason has its name, and one no one defined does not parse.
#[test]
fn levels_and_reasons_have_the_names_the_frontend_switches_on() {
    for (l, n) in [
        (CollisionLevel::BothEdited, "both_edited"),
        (CollisionLevel::ChangedUnder, "changed_under"),
        (CollisionLevel::MergeOverlap, "merge_overlap"),
        (CollisionLevel::WithinLead, "within_lead"),
        (CollisionLevel::EditedOutside, "edited_outside"),
    ] {
        assert_eq!(serde_json::to_value(l).unwrap(), json!(n));
    }
    for (r, n) in [(ClearReason::Clean, "clean"), (ClearReason::Ended, "ended"), (ClearReason::Dismissed, "dismissed"), (ClearReason::Isolated, "isolated")] {
        assert_eq!(serde_json::to_value(r).unwrap(), json!(n));
    }
    let good = entries("server").into_iter().find(|(n, _)| n == "collision_both_edited").unwrap().1;
    for (ptr, bad) in [("/files/0/by/0/at", json!(-1)), ("/sessions", json!("2,3")), ("/dirty", json!(null))] {
        let mut m = good.clone();
        *m.pointer_mut(ptr).unwrap() = bad.clone();
        assert!(serde_json::from_value::<ServerMsg>(m).is_err(), "{ptr}: {bad}");
    }
    // A level or a reason this build doesn't know reads as `unknown` (the forward compatibility, crate docs: `/level`
    // "conflict" was in the list above, and "merged" was `is_err`).
    let mut m = good.clone();
    m["level"] = json!("conflict");
    assert!(matches!(serde_json::from_value::<ServerMsg>(m).unwrap(), ServerMsg::Collision { level: CollisionLevel::Unknown, .. }));
    assert!(matches!(serde_json::from_value::<ServerMsg>(json!({"type": "collision_cleared", "id": ID, "reason": "merged"})).unwrap(), ServerMsg::CollisionCleared { reason: ClearReason::Unknown, .. }));
}

/// A protocol-v1 client (kaava-native's copy) never asks for these, and an older supervisor
/// never sends them; an absent optional field reads as absent.
#[test]
fn the_feature_is_called_collisions_and_its_optional_fields_are_left_out() {
    assert_eq!(FEATURE_COLLISIONS, "collisions");
    let v = serde_json::to_value(server("collision_edited_outside")).unwrap();
    assert!(v.get("other_worktree").is_none(), "{v}");
    assert!(v["files"][0]["by"][0].get("child").is_none(), "{v}");
}
