//! The review messages' contract ([`FEATURE_REVIEW`]; the review cards plan, §4), shared with the
//! frontend through `fixtures/review_msgs.json`: each entry parses to exactly the value here, and
//! that value serializes to exactly the entry. In a file of their own, so the other fixture files'
//! counts stay as they are.
use kaava_ipc::{
    Check, CheckState, ClientMsg, FEATURE_REVIEW, ServerMsg,
    review::{Asked, BaseKind, Changes, ChangesUnknown, FileStat, Missing, Place, Review, ReviewCheck, ReviewState, ReviewWindow, Risk, RiskKind, Untracked},
};
use serde_json::{Value, json};

fn entries(side: &str) -> Vec<(String, Value)> {
    let raw: Value = serde_json::from_str(include_str!("../fixtures/review_msgs.json")).unwrap();
    raw[side].as_array().unwrap().iter().map(|e| (e["name"].as_str().unwrap().to_owned(), e["json"].clone())).collect()
}

fn client(name: &str) -> ClientMsg {
    match name {
        "review_approve" => ClientMsg::ReviewApprove { session_id: 2, seen_to: None },
        "watch_reviews" => ClientMsg::WatchReviews,
        "review_open" => ClientMsg::ReviewOpen { session_id: 2 },
        "review_close" => ClientMsg::ReviewClose { session_id: 2 },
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
        "review_shared" => ServerMsg::Review { session_id: 2, review: Box::new(shared()) },
        "review_unknown" => ServerMsg::Review {
            session_id: 5,
            review: Box::new(Review {
                window: ReviewWindow { to_at: 1_764_166_800_000, ..ReviewWindow::default() },
                asked: Asked { missing: Some(Missing::TranscriptRemoved), ..Asked::default() },
                changes: Changes { place: Place::OwnCopy, unknown: Some(ChangesUnknown::NoBase), ..Changes::default() },
                checks: vec![],
                risks: vec![],
                state: ReviewState::Ended,
            }),
        },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

fn shared() -> Review {
    let f = |path: &str, a, r| FileStat { path: path.into(), added: Some(a), removed: Some(r), ..FileStat::default() };
    Review {
        window: ReviewWindow { from_at: Some(1_764_166_200_000), to_at: 1_764_166_800_000, base: Some("9e6ccc40afb8c4db6689d563e9679e47f21c10cf".into()), base_kind: Some(BaseKind::Checkpoint) },
        asked: Asked { first: Some("Fix the lint errors in src/reader".into()), last: Some("and keep behaviour".into()), more: 2, missing: None },
        changes: Changes {
            place: Place::Shared,
            branch: Some("main".into()),
            edited: vec![
                f("src/reader/progress.ts", 88, 20),
                FileStat { also_by: vec![3], ..f("src/reader/index.ts", 4, 1) },
                FileStat { child: Some("Lint the reader".into()), ..f("src/reader/sub.ts", 9, 0) },
                FileStat { path: "src/reader/new.ts".into(), new: true, ..FileStat::default() },
            ],
            also: vec![
                f("package-lock.json", 19, 7),
                FileStat { eol_only: true, ..f("docs/a.md", 3, 3) },
                FileStat { path: "img/logo.png".into(), binary: true, ..FileStat::default() },
                FileStat { old_path: Some("src/a.ts".into()), ..f("src/b.ts", 0, 0) },
            ],
            untracked: vec![Untracked { path: "notes.txt".into(), bytes: Some(4300) }, Untracked { path: "dir/".into(), bytes: None }],
            more: 3,
            commits: Some(1),
            unknown: None,
        },
        checks: vec![ReviewCheck {
            check: Check { state: CheckState::Failed, runner: "vitest".into(), command: "pnpm test".into(), passed: Some(875), failed: Some(2), total: Some(877), session_id: 2, at: 1_764_166_500_000, stale: false },
            edits_after: 1,
        }],
        risks: vec![
            Risk {
                kind: RiskKind::AlsoEdited,
                text: "src/reader/index.ts also edited by another session in this folder".into(),
                evidence: "seen in both sessions' edit calls; Kaava can't tell whether the edits conflict".into(),
                files: vec!["src/reader/index.ts".into()],
                sessions: vec![3],
            },
            Risk { kind: RiskKind::NoChecksAfterEdit, text: "No tests seen after the last edit (1 edit after the run)".into(), evidence: "edit calls later than the last test run".into(), files: vec![], sessions: vec![] },
        ],
        state: ReviewState::Done,
    }
}

/// A review's bad values never parse: a negative count. A kind, a place, a state or a base this
/// build doesn't know reads as `unknown` (the forward compatibility, crate docs: they were in the `is_err` list).
#[test]
fn a_bad_review_is_rejected() {
    let good = entries("server").into_iter().find(|(n, _)| n == "review_shared").unwrap().1;
    assert!(serde_json::from_value::<ServerMsg>(good.clone()).is_ok());
    let mut m = good.clone();
    *m.pointer_mut("/review/changes/edited/0/added").unwrap() = json!(-1);
    assert!(serde_json::from_value::<ServerMsg>(m).is_err(), "a negative count");
    let mut m = good.clone();
    for (ptr, new) in [("/review/risks/0/kind", "scary"), ("/review/changes/place", "elsewhere"), ("/review/state", "approved"), ("/review/window/base_kind", "guess")] {
        *m.pointer_mut(ptr).unwrap() = json!(new);
    }
    let ServerMsg::Review { review, .. } = serde_json::from_value::<ServerMsg>(m).unwrap() else { panic!("not a review") };
    use kaava_ipc::review::{BaseKind, Place, ReviewState, RiskKind};
    assert_eq!((review.risks[0].kind, review.changes.place, review.state, review.window.base_kind), (RiskKind::Unknown, Place::Unknown, ReviewState::Unknown, Some(BaseKind::Unknown)));
}

#[test]
fn review_client_messages_match_the_fixture_both_ways() {
    let fx = entries("client");
    assert_eq!(fx.len(), 4);
    for (name, json) in fx {
        let want = client(&name);
        assert_eq!(serde_json::from_value::<ClientMsg>(json.clone()).unwrap_or_else(|e| panic!("{name}: {e}")), want, "{name}: deserialize");
        assert_eq!(serde_json::to_value(&want).unwrap(), json, "{name}: serialize");
    }
}

#[test]
fn review_server_messages_match_the_fixture_both_ways() {
    let fx = entries("server");
    assert_eq!(fx.len(), 7);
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
