//! A playbook's run live (the controller plan, M2.2-M2.3: gates C11, C12, C15, C16): an in-process
//! supervisor with a state database runs the fake Claude (`kaava-test-fake-claude`, no real Claude)
//! in a scratch repository (a folder with a `.git` folder: Kaava runs no git that changes
//! anything). The fake writes each prompt into its transcript (`.transcript-prompts`), so the
//! composer's receipts reach Delivered and Started end to end, and its subagents (`agent`,
//! `finish`) are the Spy's children.
//!
//! - **C11:** Run plan types nothing; a step's text reaches a tab only as the composer's own
//!   `compose` (the user's Enter), and each tab receives exactly the steps sent to it.
//! - **C12:** the next step turns ready only once the step's tab got it (Started), ended its turn,
//!   and no subagent of it runs (and, [H-M1], only at an Idle after the last one ended).
//! - **C16:** Hold holds the tab's steps; after an Isolate, the run asks once, and its steps go to
//!   the new tab only after the retarget click.
//! - **C15:** a new isolated step's tab starts exactly `claude --worktree kaava-r<NN>-<step>`, a new
//!   plain one exactly `claude`; its message waits until it is linked and Idle.
//!
//! One test, its steps in turn: it sets the supervisor's own environment before anything else runs
//! in this binary. Every wait is bounded (`common::T`, or the stated time).
mod common;

use std::{sync::Arc, time::Duration};

use common::{Client, Frame};
use kaava_ipc::{
    ChildState, ClientMsg, FEATURE_PLAYBOOKS, LinkState, Program, ReceiptState, ServerMsg, SessionId,
    playbooks::{EvidenceKind, RunEndReason, RunInfo, StepRefusalReason, StepStateKind},
};
use kaava_supervisor::{
    compose::RECENT_KEYS,
    server::{ServerConfig, serve_with},
    session::SessionManager,
    state::Store,
};
use tokio::{net::TcpListener, sync::Notify};

const FAKE: &str = env!("CARGO_BIN_EXE_kaava-test-fake-claude");
const TOKEN: &str = "secret";
const IDLE_TITLE: &str = "\u{2733} Claude Code";
const BUSY_TITLE: &str = "\u{2736} Claude Code";

const PLAYBOOK: &str = r#"{"schema": "kaava.playbook/1", "name": "E2E", "steps": [
  {"id": "plan", "to": "lead", "mode": "plan", "effort": "high", "when": "now", "text": "Plan {goal}."},
  {"id": "build", "to": "step:plan", "mode": "delegate", "effort": "medium", "when": "finished:plan", "text": "Build {goal}."},
  {"id": "review", "to": "new_isolated", "mode": "review", "effort": "low", "when": "approved:build", "text": "Review {goal}."}
]}"#;

fn received(output: &str, from: usize) -> Vec<u8> {
    let mut bytes = Vec::new();
    for line in output[from..].split("fake-claude in ").skip(1) {
        let hex: String = line.chars().take_while(char::is_ascii_hexdigit).collect();
        bytes.extend((0..hex.len() / 2).map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap()));
    }
    bytes
}

fn paste(text: &str) -> Vec<u8> {
    format!("\x1b[200~{}\x1b[201~\r", text.replace('\n', "\r")).into_bytes()
}

fn pastes(bytes: &[u8]) -> usize {
    bytes.windows(6).filter(|w| *w == b"\x1b[200~").count()
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

async fn linked_and_idle(c: &mut Client, id: SessionId) {
    let deadline = tokio::time::Instant::now() + common::T;
    let (mut linked, mut idle) = (false, false);
    while !(linked && idle) {
        match tokio::time::timeout_at(deadline, c.next()).await.expect("not linked and idle in time") {
            Frame::Msg(ServerMsg::Link { session_id, link }) if session_id == id => linked = link.state == LinkState::Linked,
            Frame::Msg(ServerMsg::Signals { session_id, title, cursor_hidden, .. }) if session_id == id => idle = title.as_deref() == Some(IDLE_TITLE) && !cursor_hidden,
            Frame::Output(sid, data) => c.record(sid, &data),
            Frame::Closed => panic!("closed"),
            Frame::Msg(_) => {}
        }
    }
}

async fn signals(c: &mut Client, id: SessionId, title: &str) {
    c.expect(|m| matches!(m, ServerMsg::Signals { session_id, title: t, cursor_hidden: false, .. } if *session_id == id && t.as_deref() == Some(title))).await;
}

async fn spawn_claude(c: &mut Client, cwd: &std::path::Path) -> SessionId {
    c.send(&ClientMsg::Spawn { program: Program::Claude, cwd: Some(cwd.to_string_lossy().into_owned()), cols: 100, rows: 30, profile: None, command: None }).await;
    let ServerMsg::Spawned { session } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
    c.attach(session.session_id).await;
    linked_and_idle(c, session.session_id).await;
    c.output_until(session.session_id, "fake-claude ready ").await;
    session.session_id
}

/// The run as it stands now (`watch_runs` again sends each active run at once).
async fn run_now(c: &mut Client) -> RunInfo {
    c.send(&ClientMsg::WatchRuns).await;
    let ServerMsg::Run { run } = c.expect(|m| matches!(m, ServerMsg::Run { .. })).await else { unreachable!() };
    *run
}

/// The next `run` that `pred` accepts.
async fn run_until(c: &mut Client, what: &str, pred: impl Fn(&RunInfo) -> bool) -> RunInfo {
    let deadline = tokio::time::Instant::now() + common::T;
    let mut seen: Vec<String> = Vec::new();
    loop {
        match tokio::time::timeout_at(deadline, c.next()).await.unwrap_or_else(|_| panic!("no run {what} in time; saw {seen:?}")) {
            Frame::Msg(ServerMsg::Run { run }) if pred(&run) => return *run,
            Frame::Msg(m @ ServerMsg::Run { .. }) => seen.push(format!("{m:?}")),
            Frame::Output(sid, data) => c.record(sid, &data),
            Frame::Closed => panic!("closed"),
            Frame::Msg(m @ (ServerMsg::Error { .. } | ServerMsg::RunRefused { .. })) => panic!("waiting for the run {what}: {m:?}"),
            Frame::Msg(_) => {}
        }
    }
}

fn states(r: &RunInfo) -> Vec<StepStateKind> {
    r.steps.iter().map(|s| s.state).collect()
}

/// Message `msg`'s first receipt for `id` that is not `held`.
async fn outcome(c: &mut Client, msg: &str, id: SessionId) -> ReceiptState {
    let ServerMsg::Receipt { state, .. } = c.expect(|m| matches!(m, ServerMsg::Receipt { id: i, session_id, state, .. } if i == msg && *session_id == id && *state != ReceiptState::Held)).await else { unreachable!() };
    state
}

async fn receipt(c: &mut Client, msg: &str, id: SessionId, want: ReceiptState) {
    c.expect(|m| matches!(m, ServerMsg::Receipt { id: i, session_id, state, .. } if i == msg && *session_id == id && *state == want)).await;
}

async fn child(c: &mut Client, id: SessionId, state: ChildState) {
    c.expect(|m| matches!(m, ServerMsg::Spy { session_id, spy } if *session_id == id && spy.children.iter().any(|ch| ch.id == "a1" && ch.state == state))).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_run_only_says_which_step_is_ready_and_the_composer_sends_it() {
    let dir = tempfile::tempdir().unwrap();
    let (claude, bin, repo, plain, state) = (dir.path().join("claude"), dir.path().join("bin"), dir.path().join("repo"), dir.path().join("plain"), dir.path().join("state"));
    for d in [&claude.join("sessions"), &claude.join("projects"), &bin, &repo.join(".git").join("refs").join("heads"), &plain, &state] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(repo.join(".git").join("HEAD"), "ref: refs/heads/main\n").unwrap();
    let fake = bin.join("claude.exe");
    std::fs::copy(FAKE, &fake).unwrap();
    std::fs::write(format!("{}.claude-dir", fake.display()), claude.to_string_lossy().as_bytes()).unwrap();
    std::fs::write(format!("{}.worktree-enter", fake.display()), b"").unwrap();
    std::fs::write(format!("{}.transcript-prompts", fake.display()), b"").unwrap();
    // Each tab prints these two variables: a step's model and effort reach its new tab only there.
    std::fs::write(format!("{}.env-dump", fake.display()), "ANTHROPIC_MODEL\nCLAUDE_CODE_EFFORT_LEVEL\n").unwrap();
    // SAFETY: the only test in this binary, and nothing else runs yet.
    unsafe {
        std::env::set_var("KAAVA_CLAUDE_PATH", &fake);
        std::env::set_var("KAAVA_CLAUDE_CONFIG_DIR", &claude);
    }
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    common::bundled_conpty();
    let store = Arc::new(Store::open(&state).unwrap());
    let manager = Arc::new(SessionManager::new(1 << 20).with_store(Arc::clone(&store)).unwrap());
    let _server = tokio::spawn(serve_with(listener, TOKEN.into(), Arc::clone(&manager), Arc::new(Notify::new()), ServerConfig::default()));
    let mut c = Client::connect_raw(port).await;
    c.send(&ClientMsg::Hello { token: TOKEN.into(), role: None }).await;
    let ServerMsg::Welcome { features, .. } = c.expect(|m| matches!(m, ServerMsg::Welcome { .. })).await else { unreachable!() };
    assert!(features.iter().any(|f| f == FEATURE_PLAYBOOKS), "{features:?}");
    for m in [ClientMsg::WatchSignals, ClientMsg::WatchLinks, ClientMsg::WatchSpy, ClientMsg::WatchRuns] {
        c.send(&m).await;
    }
    let a = spawn_claude(&mut c, &repo).await;
    let project = repo.to_string_lossy().into_owned();

    // ---- The preview's refusals, named; nothing starts.
    let count = manager.list().len();
    c.send(&ClientMsg::RunCheck { project: plain.to_string_lossy().into_owned(), playbook_id: None, playbook: Some(PLAYBOOK.into()), goal: "offline".into(), picks: vec![] }).await;
    let ServerMsg::RunPlan { steps, .. } = c.expect(|m| matches!(m, ServerMsg::RunPlan { .. })).await else { unreachable!() };
    assert_eq!(steps[0].refused.as_ref().map(|r| r.reason), Some(StepRefusalReason::NoLead));
    assert_eq!(steps[2].refused.as_ref().map(|r| r.reason), Some(StepRefusalReason::NotARepo));
    assert_eq!(manager.list().len(), count, "the preview started something");

    // ---- The preview in the repository: the lead, the isolated step's planned worktree.
    c.send(&ClientMsg::RunCheck { project: project.clone(), playbook_id: None, playbook: Some(PLAYBOOK.into()), goal: "offline".into(), picks: vec![] }).await;
    let ServerMsg::RunPlan { plan_id, steps, new_tabs, .. } = c.expect(|m| matches!(m, ServerMsg::RunPlan { .. })).await else { unreachable!() };
    assert_eq!((steps[0].to[0].session_id, steps[1].to[0].session_id, new_tabs), (Some(a), Some(a), 1));
    let iso = steps[2].to[0].new.as_ref().and_then(|n| n.isolated.clone()).expect("an isolated new tab");
    assert_eq!((iso.name.as_str(), iso.branch.as_str()), ("kaava-r01-review", "worktree-kaava-r01-review"));
    assert!(steps.iter().all(|s| s.refused.is_none()), "{steps:?}");
    assert_eq!(steps[0].text, "Plan offline.");

    // ---- Run plan: step 1 ready; nothing typed anywhere.
    tokio::time::sleep(RECENT_KEYS).await;
    let from_a = c.output(a).len();
    c.send(&ClientMsg::RunStart { plan_id, isolate_steps: vec![] }).await;
    let run = run_until(&mut c, "started", |_| true).await;
    assert_eq!(states(&run), [StepStateKind::Ready, StepStateKind::Waiting, StepStateKind::Waiting]);
    assert_eq!(run.steps[0].evidence.as_ref().map(|e| e.kind), Some(EvidenceKind::Now));
    let run_id = run.run_id.clone();
    tokio::time::sleep(Duration::from_millis(500)).await;
    c.send(&ClientMsg::List).await;
    c.expect(|m| matches!(m, ServerMsg::Sessions { .. })).await;
    assert_eq!(received(c.output(a), from_a), b"", "Run plan typed something");

    // ---- Send ▸ and Enter: the composer's own compose, with the step's id.
    let step = |r: &RunInfo, i: usize| (r.steps[i].compose_id.clone(), r.steps[i].text.clone());
    let (plan_msg, plan_text) = step(&run, 0);
    c.send(&ClientMsg::Compose { id: plan_msg.clone(), to: vec![a], text: plan_text.clone(), hold: true }).await;
    assert_eq!(outcome(&mut c, &plan_msg, a).await, ReceiptState::Sent);
    // The run is told at the `sent` (before the transcript's `delivered`).
    run_until(&mut c, "sent", |r| r.steps[0].state == StepStateKind::Sent).await;
    receipt(&mut c, &plan_msg, a, ReceiptState::Delivered).await;

    // ---- Its turn: working, a subagent, idle. Not finished while the subagent runs.
    c.input(a, "busy\r").await;
    signals(&mut c, a, BUSY_TITLE).await;
    receipt(&mut c, &plan_msg, a, ReceiptState::Started).await;
    c.input(a, "agent a1 explore the code\r").await;
    child(&mut c, a, ChildState::Working).await;
    c.input(a, "idle\r").await;
    signals(&mut c, a, IDLE_TITLE).await;
    assert_eq!(states(&run_now(&mut c).await)[..2], [StepStateKind::Sent, StepStateKind::Waiting], "ready with a subagent running");
    // [H-M1] The subagent ends: still not ready until the lead's next turn ends.
    c.input(a, "finish a1\r").await;
    child(&mut c, a, ChildState::Done).await;
    assert_eq!(states(&run_now(&mut c).await)[..2], [StepStateKind::Sent, StepStateKind::Waiting], "ready before the lead's turn after its subagent");
    c.input(a, "busy\r").await;
    signals(&mut c, a, BUSY_TITLE).await;
    c.input(a, "idle\r").await;
    let run = run_until(&mut c, "build ready", |r| r.steps[1].state == StepStateKind::Ready).await;
    assert_eq!(run.steps[0].state, StepStateKind::Finished);
    let e = run.steps[1].evidence.clone().unwrap();
    assert_eq!((e.kind, e.detail), (EvidenceKind::TurnEnd, format!("S{a:02} ended its turn; no subagents running")));
    assert_eq!(run.steps[1].sessions, [a]);

    // ---- Hold holds the tab's steps; Release gives them back.
    c.send(&ClientMsg::SetHold { session_id: a, on: true }).await;
    run_until(&mut c, "held", |r| r.steps[1].state == StepStateKind::Held).await;
    c.send(&ClientMsg::SetHold { session_id: a, on: false }).await;
    run_until(&mut c, "released", |r| r.steps[1].state == StepStateKind::Ready).await;

    // ---- An Isolate mid-run: asked once; the step still names the old tab until the click.
    tokio::time::sleep(RECENT_KEYS).await;
    c.send(&ClientMsg::IsolateCheck { session_id: a }).await;
    let ServerMsg::IsolatePlan { plan_id: iso_plan, prompt, .. } = c.expect(|m| matches!(m, ServerMsg::IsolatePlan { .. } | ServerMsg::IsolateRefused { .. })).await else { panic!("isolate refused") };
    c.send(&ClientMsg::Isolate { session_id: a, plan_id: iso_plan.clone(), prompt: prompt.clone() }).await;
    let ServerMsg::Spawned { session } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
    let b = session.session_id;
    c.attach(b).await;
    // (`attach` waits for its reply and lets other messages by: the run is asked for until it asks.)
    let deadline = tokio::time::Instant::now() + common::T;
    let run = loop {
        let r = run_now(&mut c).await;
        if !r.asks.is_empty() {
            break r;
        }
        assert!(tokio::time::Instant::now() < deadline, "the run never asked about the isolated tab");
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    assert_eq!((run.asks[0].from, run.asks[0].to, run.asks[0].steps.clone()), (a, b, vec!["build".to_owned()]));
    assert_eq!(run.steps[1].sessions, [a], "the step went to the new tab without the click");
    assert_eq!(outcome(&mut c, &format!("isolate-{iso_plan}"), b).await, ReceiptState::Sent);
    c.send(&ClientMsg::RunRetarget { run_id: run_id.clone(), from: a, to: b, step: None, keep: false }).await;
    let run = run_until(&mut c, "retargeted", |r| r.steps[1].sessions == [b]).await;
    assert!(run.asks.is_empty());

    // ---- The next step to the new tab, then its review Approved: the isolated step is ready.
    tokio::time::sleep(RECENT_KEYS).await;
    let (build_msg, build_text) = step(&run, 1);
    c.send(&ClientMsg::Compose { id: build_msg.clone(), to: vec![b], text: build_text.clone(), hold: true }).await;
    assert_eq!(outcome(&mut c, &build_msg, b).await, ReceiptState::Sent);
    run_until(&mut c, "build sent", |r| r.steps[1].state == StepStateKind::Sent).await;
    c.send(&ClientMsg::ReviewApprove { session_id: b, seen_to: None }).await;
    let run = run_until(&mut c, "review ready", |r| r.steps[2].state == StepStateKind::Ready).await;
    assert_eq!(run.steps[1].state, StepStateKind::Approved);
    assert_eq!(run.steps[2].evidence.as_ref().map(|e| e.kind), Some(EvidenceKind::Approved));

    // ---- Its new tab: exactly `claude --worktree kaava-r01-review`; the message waits for it.
    c.send(&ClientMsg::RunSpawn { run_id: run_id.clone(), step: "review".into(), cols: Some(100), rows: Some(30) }).await;
    let ServerMsg::Spawned { session } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
    let d = session.session_id;
    assert_eq!(session.worktree.as_ref().map(|w| w.name.as_str()), Some("kaava-r01-review"));
    let run = run_until(&mut c, "spawned", |r| r.steps[2].spawned).await;
    assert_eq!(run.steps[2].sessions, [d]);
    c.attach(d).await;
    let (review_msg, review_text) = step(&run, 2);
    c.send(&ClientMsg::Compose { id: review_msg.clone(), to: vec![d], text: review_text.clone(), hold: true }).await;
    assert_eq!(outcome(&mut c, &review_msg, d).await, ReceiptState::Sent);
    c.output_until(d, "fake-claude prompt Review offline.").await;
    let argv = c.output(d).split("fake-claude argv: ").nth(1).unwrap().lines().next().unwrap().to_owned();
    assert!(argv.ends_with("\", \"--worktree\", \"kaava-r01-review\"]") && argv.matches("\", \"").count() == 2, "not exactly claude --worktree <name>: {argv}");
    let cwd = c.output(d).split("fake-claude cwd: ").nth(1).unwrap().split('|').next().unwrap().to_lowercase();
    assert!(cwd.ends_with(".claude\\worktrees\\kaava-r01-review"), "{cwd}");

    // ---- C11: each tab received exactly the steps sent to it (and the user's own keys).
    let got_a = received(c.output(a), from_a);
    assert_eq!(pastes(&got_a), 1, "the old tab got another paste");
    assert!(contains(&got_a, &paste(&plan_text)));
    let got_b = received(c.output(b), c.output(b).find("fake-claude in ").unwrap());
    assert_eq!(pastes(&got_b), 2, "the isolated tab: its Isolate prompt and the build step, nothing else");
    assert!(contains(&got_b, &paste(&prompt)) && contains(&got_b, &paste(&build_text)));
    let got_d = received(c.output(d), c.output(d).find("fake-claude in ").unwrap());
    assert_eq!(got_d, paste(&review_text), "the review tab got other bytes than its step");
    for got in [&got_a, &got_b, &got_d] {
        assert!(!contains(got, b"/effort") && !contains(got, b"/model"), "a Claude command was typed");
    }

    // ---- End run; then a plain new tab's step starts exactly `claude`.
    c.send(&ClientMsg::RunEnd { run_id: run_id.clone() }).await;
    c.expect(|m| matches!(m, ServerMsg::RunEnded { run_id: r, reason: RunEndReason::Ended } if *r == run_id)).await;
    let plain_step = r#"{"schema": "kaava.playbook/1", "name": "One", "steps": [{"id": "look", "to": "new", "mode": "review", "effort": "low", "model": "sonnet", "when": "now", "text": "Look."}]}"#;
    c.send(&ClientMsg::RunCheck { project: project.clone(), playbook_id: None, playbook: Some(plain_step.into()), goal: String::new(), picks: vec![] }).await;
    let ServerMsg::RunPlan { plan_id, .. } = c.expect(|m| matches!(m, ServerMsg::RunPlan { .. })).await else { unreachable!() };
    c.send(&ClientMsg::RunStart { plan_id, isolate_steps: vec![] }).await;
    let run = run_until(&mut c, "second", |r| r.run_id != run_id).await;
    c.send(&ClientMsg::RunSpawn { run_id: run.run_id.clone(), step: "look".into(), cols: None, rows: None }).await;
    let ServerMsg::Spawned { session } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
    let e = session.session_id;
    assert!(session.worktree.is_none());
    c.attach(e).await;
    c.output_until(e, "fake-claude ready ").await;
    let argv = c.output(e).split("fake-claude argv: ").nth(1).unwrap().lines().next().unwrap().to_owned();
    assert!(argv.starts_with("[\"") && !argv.contains("\", \""), "claude was started with arguments: {argv}");
    // Its model and effort ("Decided 2026-11-27"): in its environment, never an argument.
    assert!(c.output(e).contains("fake-claude env-var ANTHROPIC_MODEL=sonnet|"), "the step's model not in the new tab's environment");
    assert!(c.output(e).contains("fake-claude env-var CLAUDE_CODE_EFFORT_LEVEL=low|"), "the step's effort not in the new tab's environment");
    // The isolated review step's effort too (it names no model: the user's own environment's, if any).
    assert!(c.output(d).contains("fake-claude env-var CLAUDE_CODE_EFFORT_LEVEL=low|"), "an isolated step's effort not in its environment");
    // A second RunSpawn of the same step starts nothing.
    c.send(&ClientMsg::RunSpawn { run_id: run.run_id.clone(), step: "look".into(), cols: None, rows: None }).await;
    c.expect(|m| matches!(m, ServerMsg::RunRefused { reason: kaava_ipc::playbooks::RunRefusal::Spawned, .. })).await;
}
