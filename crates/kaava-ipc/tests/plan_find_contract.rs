//! Run plan…'s read contract ([`FEATURE_PLAN_FIND`]), shared with the desktop
//! (`apps/desktop/src/state/walkthrough.test.ts`) through `fixtures/plan_find_msgs.json`: each entry
//! parses to exactly the value here, and that value serializes to exactly the entry.
use kaava_ipc::plan_find::{ExtCount, FoundPlan, RepoShape, is_plan, read_plan};
use kaava_ipc::{ClientMsg, FEATURE_PLAN_FIND, ServerMsg};
use serde_json::{Value, json};

fn entries(side: &str) -> Vec<(String, Value)> {
    let raw: Value = serde_json::from_str(include_str!("../fixtures/plan_find_msgs.json")).unwrap();
    raw[side].as_array().unwrap().iter().map(|e| (e["name"].as_str().unwrap().to_owned(), e["json"].clone())).collect()
}

fn client(name: &str) -> ClientMsg {
    match name {
        "plan_find" => ClientMsg::PlanFind { path: r"C:\Work\App".into() },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

fn server(name: &str) -> ServerMsg {
    let ext = |e: &str, files| ExtCount { ext: e.into(), files };
    match name {
        "plan_found" => ServerMsg::PlanFound {
            path: r"C:\Work\App".into(),
            files: vec![
                FoundPlan { path: "docs/plans/2026-11-29-offline.md".into(), bytes: 18_000, modified: 1_764_460_800_000, title: Some("Offline reading".into()), lines: vec!["Readers keep articles for the train.".into(), "Goal: read without a network.".into()], phases: 3, tasks: 14 },
                FoundPlan { path: "PLAN.md".into(), bytes: 900, modified: 1_764_374_400_000, title: None, lines: vec![], phases: 0, tasks: 2 },
            ],
            more: 2,
            repo: RepoShape { files: 412, capped: false, exts: vec![ext("ts", 180), ext("tsx", 60), ext("rs", 40)], top: vec!["apps".into(), "crates".into(), "docs".into()], mockups: true },
        },
        "plan_found_none" => ServerMsg::PlanFound { path: r"C:\Work\New".into(), files: vec![], more: 0, repo: RepoShape::default() },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

#[test]
fn the_plan_find_messages_match_the_shared_fixture_both_ways() {
    assert_eq!(FEATURE_PLAN_FIND, "plan_find");
    for (name, j) in entries("client") {
        assert_eq!(serde_json::from_value::<ClientMsg>(j.clone()).unwrap_or_else(|e| panic!("{name}: {e}")), client(&name), "{name}: parse");
        assert_eq!(serde_json::to_value(client(&name)).unwrap(), j, "{name}: serialize");
    }
    for (name, j) in entries("server") {
        assert_eq!(serde_json::from_value::<ServerMsg>(j.clone()).unwrap_or_else(|e| panic!("{name}: {e}")), server(&name), "{name}: parse");
        assert_eq!(serde_json::to_value(server(&name)).unwrap(), j, "{name}: serialize");
    }
}

#[test]
fn a_bad_plan_find_message_is_refused() {
    assert!(serde_json::from_value::<ClientMsg>(json!({"type": "plan_find"})).is_err());
    assert!(serde_json::from_value::<ServerMsg>(json!({"type": "plan_found", "path": "C:\\a", "files": []})).is_err(), "the shape is never assumed");
    assert!(serde_json::from_value::<ServerMsg>(json!({"type": "plan_found", "path": "C:\\a", "files": [{"path": "PLAN.md", "bytes": -1}], "repo": {"files": 0}})).is_err());
}

#[test]
fn which_files_are_plans() {
    for yes in ["docs/plans/2026-11-29-x.md", "plans/a.md", "PLAN.md", "docs/PLAN.md", "launch.plan.md", "docs/api.PLAN.md", "docs/BUILD-PLAN.md"] {
        assert!(is_plan(yes), "{yes}");
    }
    for no in ["README.md", "docs/plans/x.txt", "src/plan.md", "docs/plans/old/x.md", "src/a.plan.md", "plans.md"] {
        assert!(!is_plan(no), "{no}");
    }
}

#[test]
fn a_plan_reads_as_its_title_lines_phases_and_tasks() {
    let text = "# Offline reading\n\nReaders keep articles.\n\n```\n# not a heading\n- [ ] not a task\n```\n## Phase 1: store\n- [ ] T1 cache\n- [x] T2 index\n## Phase 2: UI\n### Task 3: list\n| a | b |\n---\nGoal: read offline.\n";
    let (title, lines, phases, tasks) = read_plan(text);
    assert_eq!(title.as_deref(), Some("Offline reading"));
    assert_eq!(lines, ["Readers keep articles.", "- [ ] T1 cache", "- [x] T2 index", "Goal: read offline."]);
    assert_eq!((phases, tasks), (2, 3));
    // No named phases: two or more level-2 headings count; one does not.
    assert_eq!(read_plan("## A\n## B\n## C\n").2, 3);
    assert_eq!(read_plan("## Only\ntext").2, 0);
    // No level-1 heading: the first heading is the title.
    assert_eq!(read_plan("## Goals\n").0.as_deref(), Some("Goals"));
}
