//! The Build Map's messages' contract ([`FEATURE_PLAN`]; the controller plan, M1.5), shared with the
//! frontend (`apps/desktop/src/plan.test.ts`) through `fixtures/plan_msgs.json`: each entry parses to
//! exactly the value here, and that value serializes to exactly the entry. In a file of its own,
//! so the other fixture files' counts stay as they are.
use kaava_ipc::{
    ClientMsg, FEATURE_PLAN, ServerMsg,
    plan::{BuildPlan, PlanCommit, PlanError, PlanPhase, PlanRevision, PlanTask, TaskCommits, TaskState},
};
use serde_json::{Value, json};

fn entries(side: &str) -> Vec<(String, Value)> {
    let raw: Value = serde_json::from_str(include_str!("../fixtures/plan_msgs.json")).unwrap();
    raw[side].as_array().unwrap().iter().map(|e| (e["name"].as_str().unwrap().to_owned(), e["json"].clone())).collect()
}

const APP: &str = r"C:\Work\App";

fn task(id: &str, phase: &str, name: &str, state: TaskState) -> PlanTask {
    PlanTask::new(id, phase, name, state)
}

fn client(name: &str) -> ClientMsg {
    match name {
        "watch_plan" => ClientMsg::WatchPlan { path: APP.into() },
        "unwatch_plan" => ClientMsg::UnwatchPlan { path: APP.into() },
        "plan_version" => ClientMsg::PlanVersion { path: APP.into(), at: 1_795_700_000_000, rev: None },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

fn full() -> BuildPlan {
    BuildPlan {
        title: Some("Offline reading".into()),
        phases: vec![PlanPhase { id: "1".into(), name: "Storage".into(), goal: Some("keep pages".into()), spec: None, spec_rev: None }, PlanPhase { id: "2".into(), name: "Reader".into(), goal: None, spec: None, spec_rev: None }],
        tasks: vec![
            task("1.1", "1", "Schema", TaskState::Done),
            PlanTask { does: Some("keeps pages".into()), fits: Some("after the schema".into()), owner: Some("S02".into()), after: vec!["1.1".into()], ..task("1.2", "1", "Cache", TaskState::Working) },
            PlanTask { owner: Some("S03".into()), ..task("2.1", "2", "Resume", TaskState::NeedsYou) },
            task("2.2", "2", "Review", TaskState::InReview),
            task("2.3", "2", "Fidelity", TaskState::Failed),
            PlanTask { after: vec!["2.1".into(), "2.3".into()], ..task("2.4", "2", "Later", TaskState::NotStarted) },
            task("2.5", "2", "Odd", TaskState::Unknown),
        ],
        revisions: vec![PlanRevision { at: Some("2026-11-26T14:02:00Z".into()), by: Some("S01".into()), summary: Some("2.5 added".into()), reason: Some("found in review".into()) }],
        dropped: 1,
        ..BuildPlan::default()
    }
}

fn empty() -> BuildPlan {
    BuildPlan::default()
}

fn server(name: &str) -> ServerMsg {
    match name {
        "plan_full" => ServerMsg::Plan {
            path: APP.into(),
            file: Some("docs/BUILD-PLAN.md".into()),
            plan: Some(Box::new(full())),
            error: None,
            seen_at: Some(1_795_700_000_000),
            versions: vec![1_795_600_000_000, 1_795_700_000_000],
            source: None,
            changed: vec![],
            frontier: None,
            commits: vec![TaskCommits { task: "1.1".into(), commits: vec![PlanCommit { hash: "abc1234".into(), subject: "feat: 1.1 the schema".into(), at: None }], more: 2 }],
        },
        "plan_error" => ServerMsg::Plan {
            path: APP.into(),
            file: Some("docs/BUILD-PLAN.md".into()),
            plan: Some(Box::new(empty())),
            error: Some(PlanError { line: Some(12), message: "the plan's JSON: expected `,` or `}` at line 12 column 3".into() }),
            seen_at: Some(1_795_600_000_000),
            versions: vec![1_795_600_000_000],
            commits: vec![],
            source: None,
            changed: vec![],
            frontier: None,
        },
        "plan_none" => ServerMsg::Plan { path: r"C:\Work\Empty".into(), file: None, plan: None, error: None, seen_at: None, versions: vec![], commits: vec![], source: None, changed: vec![], frontier: None },
        "plan_version" => ServerMsg::PlanVersion { path: APP.into(), at: 1_795_600_000_000, plan: Some(Box::new(BuildPlan { phases: vec![PlanPhase { id: "1".into(), name: "Storage".into(), goal: None, spec: None, spec_rev: None }], ..empty() })), rev: None },
        "plan_version_gone" => ServerMsg::PlanVersion { path: APP.into(), at: 1, plan: None, rev: None },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

#[test]
fn the_plan_messages_match_the_shared_fixture_both_ways() {
    assert_eq!(FEATURE_PLAN, "plan");
    for (name, j) in entries("client") {
        assert_eq!(serde_json::from_value::<ClientMsg>(j.clone()).unwrap_or_else(|e| panic!("{name}: {e}")), client(&name), "{name}: parse");
        assert_eq!(serde_json::to_value(client(&name)).unwrap(), j, "{name}: serialize");
    }
    for (name, j) in entries("server") {
        assert_eq!(serde_json::from_value::<ServerMsg>(j.clone()).unwrap_or_else(|e| panic!("{name}: {e}")), server(&name), "{name}: parse");
        assert_eq!(serde_json::to_value(server(&name)).unwrap(), j, "{name}: serialize");
    }
}

/// Every task state word round-trips; another word, a missing `versions` or a negative time is
/// refused.
#[test]
fn a_bad_plan_message_is_refused() {
    for s in ["not_started", "working", "needs_you", "in_review", "done", "failed", "unknown"] {
        let v: TaskState = serde_json::from_value(json!(s)).unwrap_or_else(|e| panic!("{s}: {e}"));
        assert_eq!(serde_json::to_value(v).unwrap(), json!(s));
    }
    // A word the schema doesn't name reads as `unknown` (the forward compatibility, crate docs: this was `is_err`).
    assert_eq!(serde_json::from_value::<TaskState>(json!("blocked")).unwrap(), TaskState::Unknown);
    assert!(serde_json::from_value::<ServerMsg>(json!({"type": "plan", "path": "C:\\a"})).is_err(), "versions are required");
    assert!(serde_json::from_value::<ClientMsg>(json!({"type": "plan_version", "path": "C:\\a", "at": -1})).is_err());
    assert!(serde_json::from_value::<ClientMsg>(json!({"type": "watch_plan"})).is_err());
}
