//! The planning presets ask for exactly the plan the reader parses (planning presets for an existing
//! project): the shape the desktop's presets put in the composer (`EXAMPLE` in
//! `apps/desktop/src/state/playbooks.ts`) is read whole by `build_plan.rs`, as the first `json`
//! block of a `docs/BUILD-PLAN.md`: one phase, one task, one revision, nothing dropped.
use kaava_ipc::plan::TaskState;
use kaava_supervisor::build_plan;

const PLAYBOOKS: &str = include_str!("../../../apps/desktop/src/state/playbooks.ts");

/// The example's text: the one line `export const EXAMPLE = '…';` (no escape in it).
fn example() -> &'static str {
    let line = PLAYBOOKS.lines().find(|l| l.starts_with("export const EXAMPLE = '")).expect("playbooks.ts has its EXAMPLE line");
    let body = line.strip_prefix("export const EXAMPLE = '").unwrap().strip_suffix("';").expect("the EXAMPLE is one line, in single quotes");
    assert!(!body.contains('\\') && !body.contains('\''), "an escape in the EXAMPLE");
    body
}

#[test]
fn the_presets_example_is_read_whole_by_the_plan_reader() {
    let md = format!("# Build plan\n\nWords before.\n\n```json\n{}\n```\n", example());
    let plan = build_plan::parse_file(md.as_bytes(), true).expect("the example parses");
    assert_eq!((plan.phases.len(), plan.tasks.len(), plan.revisions.len(), plan.dropped), (1, 1, 1, 0));
    assert_eq!(plan.tasks[0].state, TaskState::NotStarted, "the example's state is one the reader names");
    assert_eq!((plan.tasks[0].id.as_str(), plan.tasks[0].phase.as_str()), ("1.1", "1"));
    // The reader is what this holds to: the same block with the state misspelt reads as unknown.
    let bad = md.replace("\"not_started\"", "\"notstarted\"");
    assert_eq!(build_plan::parse_file(bad.as_bytes(), true).unwrap().tasks[0].state, TaskState::Unknown);
}
