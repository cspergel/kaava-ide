//! The playbook and run messages' contract ([`FEATURE_PLAYBOOKS`]; the controller plan, M2.2),
//! through `fixtures/playbooks_msgs.json`: each entry parses to exactly the value here, and that
//! value serializes to exactly the entry. In a file of its own, so the other fixture files' counts
//! stay as they are; a v1 client (one that knows none of this) is unchanged: every message here is
//! new, and no existing message gained a field.
use kaava_ipc::{
    ClientMsg, FEATURE_PLAYBOOKS, PermissionMode, ServerMsg,
    playbooks::{Effort, Evidence, EvidenceKind, IsolatedName, NewTab, PlannedStep, PlaybookInfo, PlaybookStep, Recipient, RetargetAsk, RunEndReason, RunInfo, RunPick, RunRefusal, SharedCopy, StepMode, StepRefusal, StepRefusalReason, StepState, StepStateKind},
};
use serde_json::{Value, json};

fn entries(side: &str) -> Vec<(String, Value)> {
    let raw: Value = serde_json::from_str(include_str!("../fixtures/playbooks_msgs.json")).unwrap();
    raw[side].as_array().unwrap().iter().map(|e| (e["name"].as_str().unwrap().to_owned(), e["json"].clone())).collect()
}

fn client(name: &str) -> ClientMsg {
    let run_id = || "0123456789ab".to_owned();
    match name {
        "playbooks" => ClientMsg::Playbooks,
        "playbook_save" => ClientMsg::PlaybookSave { id: None, text: r#"{"schema": "kaava.playbook/1", "name": "Mine", "steps": []}"#.into() },
        "playbook_save_id" => ClientMsg::PlaybookSave { id: Some("pb-0a1b2c3d4e5f".into()), text: "{}".into() },
        "playbook_delete" => ClientMsg::PlaybookDelete { id: "pb-0a1b2c3d4e5f".into() },
        "run_check" => ClientMsg::RunCheck { project: "C:\\Work\\App".into(), playbook_id: Some("builtin:build-feature".into()), playbook: None, goal: "offline reading".into(), picks: vec![RunPick { step: "review".into(), session_id: 3 }] },
        "run_check_text" => ClientMsg::RunCheck { project: "C:\\Work\\App".into(), playbook_id: None, playbook: Some("{}".into()), goal: String::new(), picks: vec![] },
        "run_start" => ClientMsg::RunStart { plan_id: "p0123456789ab".into(), isolate_steps: vec!["build".into()] },
        "run_spawn" => ClientMsg::RunSpawn { run_id: run_id(), step: "review".into(), cols: Some(120), rows: Some(40) },
        "run_skip" => ClientMsg::RunSkip { run_id: run_id(), step: "review".into() },
        "run_retarget" => ClientMsg::RunRetarget { run_id: run_id(), from: 3, to: 5, step: None, keep: false },
        "run_retarget_keep" => ClientMsg::RunRetarget { run_id: run_id(), from: 3, to: 5, step: Some("build".into()), keep: true },
        "run_end" => ClientMsg::RunEnd { run_id: run_id() },
        "watch_runs" => ClientMsg::WatchRuns,
        "playbook_reply" => ClientMsg::PlaybookReply { session_id: 3, after: 1_795_700_000_000 },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

fn step(id: &str, to: &str, mode: StepMode, effort: Effort, when: &str, text: &str) -> PlaybookStep {
    PlaybookStep { id: id.into(), to: to.into(), mode, effort, when: when.into(), text: text.into(), count: None, root: None, profile: None, model: None, subagent_model: None, subagent_effort: None, agent_files: false }
}

#[allow(clippy::too_many_arguments)]
fn state(id: &str, state: StepStateKind, sessions: Vec<u32>, to: &str, mode: StepMode, effort: Effort, when: &str, text: &str) -> StepState {
    StepState { id: id.into(), state, sessions, to: to.into(), mode, effort, when: when.into(), text: text.into(), compose_id: format!("run-0123456789ab-{id}"), new_tabs: 0, spawned: false, ready_since: None, evidence: None, refused: None, model: None }
}

fn server(name: &str) -> ServerMsg {
    match name {
        "playbooks" => ServerMsg::Playbooks {
            list: vec![
                PlaybookInfo {
                    id: "builtin:fix-issue".into(),
                    name: "Fix an issue".into(),
                    builtin: true,
                    updated: 0,
                    project: None,
                    team: None,
                    steps: vec![
                        PlaybookStep { model: Some("opus".into()), ..step("repro", "lead", StepMode::Plan, Effort::High, "now", "Reproduce {goal} with a failing test, then stop.") },
                        step("fix", "step:repro", StepMode::Ask, Effort::Medium, "finished:repro", "Fix it; show the test passing."),
                    ],
                },
                PlaybookInfo {
                    id: "pb-0a1b2c3d4e5f".into(),
                    name: "Three reviews".into(),
                    builtin: false,
                    updated: 1_795_700_000_000,
                    project: Some(r"C:\Work\App".into()),
                    team: None,
                    steps: vec![PlaybookStep { count: Some(3), root: Some("C:\\Work\\App\\web".into()), profile: Some("5d0e3c1b".into()), ..step("a", "new_isolated", StepMode::Review, Effort::Low, "now", "Review it.") }],
                },
            ],
        },
        "playbook_refused" => ServerMsg::PlaybookRefused { line: Some(4), column: Some(3), message: "step 2 (\"two\"): unknown to \"everyone\"".into() },
        "run_plan" => ServerMsg::RunPlan {
            plan_id: "p0123456789ab".into(),
            project: "C:\\Work\\App".into(),
            name: "Build a feature".into(),
            goal: "offline reading".into(),
            new_tabs: 1,
            steps: vec![
                PlannedStep { id: "plan".into(), to: vec![Recipient { session_id: Some(1), new: None, permission_mode: Some(PermissionMode::Auto) }], mode: StepMode::Plan, effort: Effort::High, when: "now".into(), text: "Plan offline reading as phases and tasks in docs/BUILD-PLAN.md, then wait for my go-ahead.".into(), refused: None, model: Some("opus".into()), subagent_model: None, subagent_effort: None, env: vec![] },
                PlannedStep { id: "build".into(), to: vec![Recipient { session_id: Some(1), new: None, permission_mode: None }], mode: StepMode::Delegate, effort: Effort::Medium, when: "finished:plan".into(), text: "Start phase 1 with subagents, and keep docs/BUILD-PLAN.md current.".into(), refused: None, model: None, subagent_model: None, subagent_effort: None, env: vec![] },
                PlannedStep {
                    id: "review".into(),
                    to: vec![Recipient { session_id: None, new: Some(NewTab { root: "C:\\Work\\App".into(), profile: None, isolated: Some(IsolatedName { name: "kaava-r03-review".into(), branch: "worktree-kaava-r03-review".into() }) }), permission_mode: None }],
                    mode: StepMode::Review,
                    effort: Effort::Low,
                    when: "approved:build".into(),
                    text: "Review the changes for offline reading for correctness, security and tests. Don't edit.".into(),
                    refused: Some(StepRefusal { reason: StepRefusalReason::Synced, detail: Some("not isolated: the repository is in a folder OneDrive syncs, which breaks worktrees".into()) }),
                    model: None,
                    subagent_model: None,
                    subagent_effort: None,
                    env: vec![],
                },
            ],
            shared_copy: vec![SharedCopy { steps: vec!["plan".into(), "review".into()], worktree: "c:\\work\\app".into() }],
        },
        "run" => ServerMsg::Run {
            run: Box::new(RunInfo {
                run_id: "0123456789ab".into(),
                project: "C:\\Work\\App".into(),
                name: "Fix an issue".into(),
                goal: "the crash".into(),
                started_at: 1_795_700_000_000,
                steps: vec![
                    state("repro", StepStateKind::Finished, vec![1], "lead", StepMode::Plan, Effort::High, "now", "Reproduce the crash with a failing test, then stop."),
                    StepState { ready_since: Some(1_795_700_060_000), evidence: Some(Evidence { kind: EvidenceKind::TurnEnd, at: 1_795_700_059_000, detail: "S01 ended its turn; no subagents running".into() }), model: Some("opus".into()), ..state("fix", StepStateKind::Ready, vec![1], "step:repro", StepMode::Ask, Effort::Medium, "finished:repro", "Fix it; show the test passing.") },
                    StepState { new_tabs: 1, ..state("review", StepStateKind::Waiting, vec![], "new", StepMode::Review, Effort::Low, "approved:fix", "Review it.") },
                ],
                asks: vec![RetargetAsk { from: 1, to: 5, steps: vec!["fix".into()] }],
            }),
        },
        "run_ended" => ServerMsg::RunEnded { run_id: "0123456789ab".into(), reason: RunEndReason::Done },
        "run_refused" => ServerMsg::RunRefused { reason: RunRefusal::OneActiveRun, run_id: None, step: None, detail: None },
        "playbook_reply" => ServerMsg::PlaybookReply { session_id: 3, text: Some(r#"{"schema": "kaava.playbook/1"}"#.into()), at: Some(1_795_700_060_000), line: Some(1), column: Some(31), message: Some("missing field `name`".into()) },
        "playbook_reply_none" => ServerMsg::PlaybookReply { session_id: 3, text: None, at: None, line: None, column: None, message: None },
        "run_refused_step" => ServerMsg::RunRefused { reason: RunRefusal::SpawnFailed, run_id: Some("0123456789ab".into()), step: Some("review".into()), detail: Some("not isolated: the project's folder is in no git repository".into()) },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

#[test]
fn the_playbook_messages_match_the_shared_fixture_both_ways() {
    assert_eq!(FEATURE_PLAYBOOKS, "playbooks");
    for (name, j) in entries("client") {
        assert_eq!(serde_json::from_value::<ClientMsg>(j.clone()).unwrap_or_else(|e| panic!("{name}: {e}")), client(&name), "{name}: parse");
        assert_eq!(serde_json::to_value(client(&name)).unwrap(), j, "{name}: serialize");
    }
    for (name, j) in entries("server") {
        assert_eq!(serde_json::from_value::<ServerMsg>(j.clone()).unwrap_or_else(|e| panic!("{name}: {e}")), server(&name), "{name}: parse");
        assert_eq!(serde_json::to_value(server(&name)).unwrap(), j, "{name}: serialize");
    }
}

/// The descriptive words are forward-compatible (a newer supervisor's state reads `unknown`); a
/// refusal and a Mode stay strict (a client acts on them); the client's required fields are.
#[test]
fn new_words_read_as_unknown_and_refusals_stay_strict() {
    let run = |state: &str| json!({"type": "run", "run": {"run_id": "r", "project": "p", "name": "n", "goal": "", "started_at": 0, "steps": [{"id": "a", "state": state, "sessions": [], "to": "lead", "mode": "ask", "effort": "max", "when": "now", "text": "t", "compose_id": "run-r-a"}]}});
    let ServerMsg::Run { run: r } = serde_json::from_value(run("paused")).unwrap() else { panic!() };
    assert_eq!(r.steps[0].state, StepStateKind::Unknown);
    let mut v = run("ready");
    v["run"]["steps"][0]["effort"] = json!("ultra");
    let ServerMsg::Run { run: r } = serde_json::from_value(v).unwrap() else { panic!() };
    assert_eq!(r.steps[0].effort, Effort::Unknown);
    let mut v = run("ready");
    v["run"]["steps"][0]["mode"] = json!("shout");
    assert!(serde_json::from_value::<ServerMsg>(v).is_err(), "an unknown Mode read as one");
    assert!(matches!(serde_json::from_value::<ServerMsg>(json!({"type": "run_ended", "run_id": "r", "reason": "moved"})).unwrap(), ServerMsg::RunEnded { reason: RunEndReason::Unknown, .. }));
    assert!(serde_json::from_value::<ServerMsg>(json!({"type": "run_refused", "reason": "busy"})).is_err());
    assert!(serde_json::from_value::<ClientMsg>(json!({"type": "run_check", "project": "p", "goal": ""})).is_ok());
    assert!(serde_json::from_value::<ClientMsg>(json!({"type": "run_check", "project": "p"})).is_err(), "no goal");
    assert!(serde_json::from_value::<ClientMsg>(json!({"type": "run_retarget", "run_id": "r", "from": 1})).is_err(), "no to");
    // Every refusal word round-trips.
    for r in ["no_lead", "no_pick", "not_claude", "no_composer", "ended", "no_recipient", "too_many_new_tabs", "not_a_repo", "network", "synced", "too_long", "no_name", "no_profile"] {
        let v: StepRefusalReason = serde_json::from_value(json!(r)).unwrap_or_else(|e| panic!("{r}: {e}"));
        assert_eq!(serde_json::to_value(v).unwrap(), json!(r));
    }
    for r in ["one_active_run", "no_plan", "no_run", "no_step", "step_done", "spawned", "bad_tab", "too_many_new_tabs", "no_playbook", "spawn_failed"] {
        let v: RunRefusal = serde_json::from_value(json!(r)).unwrap_or_else(|e| panic!("{r}: {e}"));
        assert_eq!(serde_json::to_value(v).unwrap(), json!(r));
    }
}
