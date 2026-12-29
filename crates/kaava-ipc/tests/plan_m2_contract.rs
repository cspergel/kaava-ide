//! The Build Map's M2 messages' contract (the controller plan, M2.6-M2.9: [`FEATURE_PLAN_HISTORY`],
//! [`FEATURE_PLAN_FILES`], [`FEATURE_PLAN_SOURCE`], [`FEATURE_PERMISSION_MODE`]), shared with the
//! frontend (`apps/desktop/src/plan.test.ts`) through `fixtures/plan_m2_msgs.json`: each entry parses
//! to exactly the value here, and that value serializes to exactly the entry. In a file of its own,
//! so the other fixture files' counts stay as they are.
use kaava_ipc::{
    ClientMsg, FEATURE_PERMISSION_MODE, FEATURE_PLAN_FILES, FEATURE_PLAN_HISTORY, FEATURE_PLAN_SOURCE, Lead, PermissionMode, ServerMsg,
    plan::{BuildPlan, HistoryVersion, PlanCommit, PlanPhase, PlanSource, PlanTask, TaskCommits, TaskFile, TaskSince, TaskState, VersionSource},
};
use serde_json::{Value, json};

fn entries(side: &str) -> Vec<(String, Value)> {
    let raw: Value = serde_json::from_str(include_str!("../fixtures/plan_m2_msgs.json")).unwrap();
    raw[side].as_array().unwrap().iter().map(|e| (e["name"].as_str().unwrap().to_owned(), e["json"].clone())).collect()
}

const APP: &str = r"C:\Work\App";
const REV: &str = "9e6ccc40afb8c4db6689d563e9679e47f21c10cf";

fn client(name: &str) -> ClientMsg {
    match name {
        "plan_history" => ClientMsg::PlanHistory { path: APP.into() },
        "plan_task_files" => ClientMsg::PlanTaskFiles { path: APP.into(), task: "1.2".into() },
        "set_plan_source" => ClientMsg::SetPlanSource { path: APP.into(), source: PlanSource::KaavaPlans },
        "set_plan_source_file" => ClientMsg::SetPlanSource { path: APP.into(), source: PlanSource::BuildPlan },
        "plan_version_git" => ClientMsg::PlanVersion { path: APP.into(), at: 1_795_500_000_000, rev: Some(REV.into()) },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

fn task(id: &str, name: &str, state: TaskState) -> PlanTask {
    PlanTask::new(id, "1", name, state)
}

fn server(name: &str) -> ServerMsg {
    let empty = BuildPlan::default();
    match name {
        "plan_m2" => ServerMsg::Plan {
            path: APP.into(),
            file: Some("docs/plans".into()),
            plan: Some(Box::new(BuildPlan {
                title: Some("Kaava plans (docs/plans, 1 file)".into()),
                phases: vec![PlanPhase { id: "1".into(), name: "The sample plan · Phase M2: playbooks".into(), goal: Some("docs/plans/2026-11-27-sample.md".into()), spec: None, spec_rev: None }],
                tasks: vec![task("M2.0", "Fake Claude", TaskState::Done), task("M2.1", "Format", TaskState::NotStarted)],
                ..empty
            })),
            error: None,
            seen_at: Some(1_795_700_000_000),
            versions: vec![1_795_700_000_000],
            commits: vec![TaskCommits { task: "M2.0".into(), commits: vec![PlanCommit { hash: REV.into(), subject: "feat: M2.0 the fake".into(), at: Some(1_795_690_000_000) }], more: 0 }],
            source: Some(PlanSource::KaavaPlans),
            changed: vec![TaskSince { task: "M2.0".into(), at: 1_795_700_000_000 }, TaskSince { task: "M2.1".into(), at: 1_795_700_000_000 }],
            frontier: None,
        },
        "plan_history" => ServerMsg::PlanHistory {
            path: APP.into(),
            versions: vec![
                HistoryVersion { at: 1_795_500_000_000, source: VersionSource::GitHistory, rev: Some(REV.into()), done: vec![] },
                HistoryVersion { at: 1_795_600_000_000, source: VersionSource::GitHistory, rev: Some("1d669fd497f639b9a0711eb105ca26fcd7279046".into()), done: vec!["1.1".into()] },
                HistoryVersion { at: 1_795_700_000_000, source: VersionSource::Seen, rev: None, done: vec!["1.2".into()] },
            ],
            skipped: 1,
            more: true,
        },
        "plan_history_empty" => ServerMsg::PlanHistory { path: r"C:\Work\Empty".into(), versions: vec![], skipped: 0, more: false },
        "plan_task_files" => ServerMsg::PlanTaskFiles {
            path: APP.into(),
            task: "1.2".into(),
            files: vec![
                TaskFile { path: "src/cache.rs".into(), old_path: None, added: Some(40), removed: Some(3), commits: 2 },
                TaskFile { path: "src/new.rs".into(), old_path: Some("src/old.rs".into()), added: Some(0), removed: Some(0), commits: 1 },
                TaskFile { path: "img/logo.png".into(), old_path: None, added: None, removed: None, commits: 1 },
            ],
            more: 2,
            commits: 3,
            unread: 1,
        },
        "plan_task_files_none" => ServerMsg::PlanTaskFiles { path: APP.into(), task: "9".into(), files: vec![], more: 0, commits: 0, unread: 0 },
        "plan_version_git" => ServerMsg::PlanVersion { path: APP.into(), at: 1_795_500_000_000, plan: Some(Box::new(empty)), rev: Some(REV.into()) },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

fn lead(name: &str) -> Lead {
    match name {
        "lead_plan_mode" => Lead { tool: None, tools: 3, permission_mode: Some(PermissionMode::Plan), ..Lead::default() },
        "lead_accept_edits" => Lead { tool: None, tools: 0, permission_mode: Some(PermissionMode::AcceptEdits), ..Lead::default() },
        "lead_other" => Lead { tool: None, tools: 0, permission_mode: Some(PermissionMode::Other), ..Lead::default() },
        "lead_none" => Lead { tools: 1, ..Lead::default() },
        "lead_model" => Lead { tools: 2, model: Some("claude-opus-5-6".into()), effort: Some("high".into()), ..Lead::default() },
        "lead_model_alone" => Lead { tools: 2, model: Some("gpt-6.3".into()), ..Lead::default() },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

#[test]
fn the_m2_plan_messages_match_the_shared_fixture_both_ways() {
    assert_eq!((FEATURE_PLAN_HISTORY, FEATURE_PLAN_FILES, FEATURE_PLAN_SOURCE, FEATURE_PERMISSION_MODE), ("plan_history", "plan_files", "plan_source", "permission_mode"));
    for (name, j) in entries("client") {
        assert_eq!(serde_json::from_value::<ClientMsg>(j.clone()).unwrap_or_else(|e| panic!("{name}: {e}")), client(&name), "{name}: parse");
        assert_eq!(serde_json::to_value(client(&name)).unwrap(), j, "{name}: serialize");
    }
    for (name, j) in entries("server") {
        assert_eq!(serde_json::from_value::<ServerMsg>(j.clone()).unwrap_or_else(|e| panic!("{name}: {e}")), server(&name), "{name}: parse");
        assert_eq!(serde_json::to_value(server(&name)).unwrap(), j, "{name}: serialize");
    }
    for (name, j) in entries("spy_lead") {
        assert_eq!(serde_json::from_value::<Lead>(j.clone()).unwrap_or_else(|e| panic!("{name}: {e}")), lead(&name), "{name}: parse");
        assert_eq!(serde_json::to_value(lead(&name)).unwrap(), j, "{name}: serialize");
    }
}

/// A protocol-v1 client (and an M1 desktop) is unchanged: a `plan_version` without `rev`, a
/// commit without `at`, a `plan` without `source` or `changed`, a lead without a mode serialize as
/// before; an M1 message still parses.
#[test]
fn a_v1_client_is_unchanged_by_the_m2_fields() {
    assert_eq!(serde_json::to_string(&ClientMsg::PlanVersion { path: "C:\\a".into(), at: 5, rev: None }).unwrap(), r#"{"type":"plan_version","path":"C:\\a","at":5}"#);
    assert_eq!(serde_json::to_value(PlanCommit { hash: "abc1234".into(), subject: "s".into(), at: None }).unwrap(), json!({"hash": "abc1234", "subject": "s"}));
    assert_eq!(serde_json::to_value(Lead::default()).unwrap(), json!({"tools": 0}));
    let m1 = json!({"type": "plan", "path": "C:\\a", "versions": [1]});
    let ServerMsg::Plan { source, changed, .. } = serde_json::from_value::<ServerMsg>(m1).unwrap() else { panic!("not a plan") };
    assert_eq!((source, changed.len()), (None, 0));
}

/// Words the schema does not name are refused, never guessed: a source, a version's source, a
/// negative time; a permission mode Kaava does not know reads as `other` only through
/// [`PermissionMode::of`] (the wire carries `other`, not the unknown word).
#[test]
fn a_bad_m2_message_is_refused() {
    assert!(serde_json::from_value::<ClientMsg>(json!({"type": "set_plan_source", "path": "C:\\a", "source": "yaml"})).is_err());
    assert!(serde_json::from_value::<ClientMsg>(json!({"type": "plan_history"})).is_err());
    assert!(serde_json::from_value::<ServerMsg>(json!({"type": "plan_history", "path": "C:\\a", "versions": [{"at": 1, "source": "guessed"}]})).is_err());
    assert!(serde_json::from_value::<ServerMsg>(json!({"type": "plan_task_files", "path": "C:\\a", "task": "1", "files": [], "commits": -1})).is_err());
    assert!(serde_json::from_value::<Lead>(json!({"tools": 0, "permission_mode": "yolo"})).is_err());
    for (word, want) in [("default", PermissionMode::Default), ("acceptEdits", PermissionMode::AcceptEdits), ("plan", PermissionMode::Plan), ("auto", PermissionMode::Auto), ("bypassPermissions", PermissionMode::BypassPermissions), ("dontAsk", PermissionMode::DontAsk), ("yolo", PermissionMode::Other), ("Plan", PermissionMode::Other), ("", PermissionMode::Other)] {
        assert_eq!(PermissionMode::of(word), want, "{word}");
    }
}
