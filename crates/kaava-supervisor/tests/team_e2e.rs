//! Team Builder's launch live ("Decided 2026-11-27 (the user): Team Builder and the Opus team
//! preset"): an in-process supervisor with a state database runs the fake Claude
//! (`kaava-test-fake-claude`, no real Claude) in a scratch repository (a folder with a `.git`
//! folder: Kaava runs no git that changes anything). The team is a playbook of the M2 runner:
//!
//! - **Nothing starts without a click:** the check and Launch (`run_check`, `run_start`) start no
//!   tab and type nothing; each tab starts at its own `run_spawn` (Send ▸'s click), and the lead's
//!   instructions reach it only as the composer's `compose` (the user's Enter).
//! - **Each tab starts exactly `claude`**, or `claude --worktree <name>` for a team lead given its own
//!   worktree, with its model and effort, and its subagents', in its environment only:
//!   `ANTHROPIC_MODEL`, `CLAUDE_CODE_SUBAGENT_MODEL`, `CLAUDE_CODE_SUBAGENT_EFFORT`, and
//!   `CLAUDE_CODE_EFFORT_LEVEL` only where it puts the subagents at their own level (Claude Code
//!   puts a subagent at that variable first). The preview's `env` says the same.
//! - **The shared-copy warning** names the lead and a team lead in the project's own copy.
//!
//! One test: it sets the supervisor's own environment before anything else runs in this binary.
//! Every wait is bounded (`common::T`).
mod common;

use std::sync::Arc;

use common::{Client, Frame};
use kaava_ipc::{
    ClientMsg, FEATURE_PLAYBOOKS, ReceiptState, ServerMsg, SessionId,
    playbooks::{EnvLine, RunInfo, StepStateKind},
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

/// The lead (Opus at high; its subagents Opus at medium), a team lead in its own tab and worktree
/// (Opus at xhigh; subagents at low), and one in its own tab in the project's copy (one effort for
/// it and its subagents: pinned).
const TEAM: &str = r#"{"schema": "kaava.playbook/1", "name": "Team", "steps": [
  {"id": "lead", "to": "new", "mode": "ask", "effort": "high", "model": "opus", "subagent_model": "opus", "subagent_effort": "medium", "when": "now", "text": "You lead a team. Ask me first."},
  {"id": "team1", "to": "new_isolated", "mode": "ask", "effort": "xhigh", "model": "opus", "subagent_model": "opus", "subagent_effort": "low", "when": "now", "text": "You are the Backend lead."},
  {"id": "team2", "to": "new", "mode": "ask", "effort": "low", "model": "sonnet", "subagent_model": "haiku", "subagent_effort": "low", "when": "now", "text": "You are the Tests lead."}
]}"#;

fn received(output: &str) -> Vec<u8> {
    let mut bytes = Vec::new();
    for line in output.split("fake-claude in ").skip(1) {
        let hex: String = line.chars().take_while(char::is_ascii_hexdigit).collect();
        bytes.extend((0..hex.len() / 2).map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap()));
    }
    bytes
}

fn paste(text: &str) -> Vec<u8> {
    format!("\x1b[200~{}\x1b[201~\r", text.replace('\n', "\r")).into_bytes()
}

/// The next `run` that `pred` accepts.
async fn run_until(c: &mut Client, what: &str, pred: impl Fn(&RunInfo) -> bool) -> RunInfo {
    let deadline = tokio::time::Instant::now() + common::T;
    loop {
        match tokio::time::timeout_at(deadline, c.next()).await.unwrap_or_else(|_| panic!("no run {what} in time")) {
            Frame::Msg(ServerMsg::Run { run }) if pred(&run) => return *run,
            Frame::Output(sid, data) => c.record(sid, &data),
            Frame::Closed => panic!("closed"),
            Frame::Msg(m @ (ServerMsg::Error { .. } | ServerMsg::RunRefused { .. })) => panic!("waiting for the run {what}: {m:?}"),
            Frame::Msg(_) => {}
        }
    }
}

/// Step `step`'s tab, started by its click (`run_spawn`): its id, argv line and output so far.
async fn spawn_step(c: &mut Client, run_id: &str, step: &str) -> (SessionId, String) {
    c.send(&ClientMsg::RunSpawn { run_id: run_id.into(), step: step.into(), cols: None, rows: None }).await;
    let ServerMsg::Spawned { session } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
    let id = session.session_id;
    c.attach(id).await;
    c.output_until(id, "fake-claude ready ").await;
    let argv = c.output(id).split("fake-claude argv: ").nth(1).unwrap().lines().next().unwrap().to_owned();
    (id, argv)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_team_starts_each_tab_on_its_click_with_its_models_in_its_environment_only() {
    let dir = tempfile::tempdir().unwrap();
    let (claude, bin, repo, state) = (dir.path().join("claude"), dir.path().join("bin"), dir.path().join("repo"), dir.path().join("state"));
    for d in [&claude.join("sessions"), &claude.join("projects"), &bin, &repo.join(".git").join("refs").join("heads"), &state] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(repo.join(".git").join("HEAD"), "ref: refs/heads/main\n").unwrap();
    let fake = bin.join("claude.exe");
    std::fs::copy(FAKE, &fake).unwrap();
    std::fs::write(format!("{}.claude-dir", fake.display()), claude.to_string_lossy().as_bytes()).unwrap();
    std::fs::write(format!("{}.worktree-enter", fake.display()), b"").unwrap();
    // Each tab prints these: a node's model and effort, and its subagents', reach its tab only there.
    std::fs::write(format!("{}.env-dump", fake.display()), "ANTHROPIC_MODEL\nCLAUDE_CODE_EFFORT_LEVEL\nCLAUDE_CODE_SUBAGENT_MODEL\nCLAUDE_CODE_SUBAGENT_EFFORT\n").unwrap();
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
    for m in [ClientMsg::WatchSignals, ClientMsg::WatchLinks, ClientMsg::WatchRuns] {
        c.send(&m).await;
    }
    let project = repo.to_string_lossy().into_owned();

    // ---- The check: every tab's environment said, the shared copy named; nothing starts.
    c.send(&ClientMsg::RunCheck { project: project.clone(), playbook_id: None, playbook: Some(TEAM.into()), goal: String::new(), picks: vec![] }).await;
    let ServerMsg::RunPlan { plan_id, steps, shared_copy, new_tabs, .. } = c.expect(|m| matches!(m, ServerMsg::RunPlan { .. })).await else { unreachable!() };
    assert!(steps.iter().all(|s| s.refused.is_none()), "{steps:?}");
    assert_eq!(new_tabs, 3);
    let line = |n: &str, v: Option<&str>| EnvLine { name: n.into(), value: v.map(Into::into) };
    assert_eq!(steps[0].env, [line("ANTHROPIC_MODEL", Some("opus")), line("CLAUDE_CODE_EFFORT_LEVEL", None), line("CLAUDE_CODE_SUBAGENT_MODEL", Some("opus")), line("CLAUDE_CODE_SUBAGENT_EFFORT", Some("medium"))]);
    assert_eq!(steps[2].env, [line("ANTHROPIC_MODEL", Some("sonnet")), line("CLAUDE_CODE_EFFORT_LEVEL", Some("low")), line("CLAUDE_CODE_SUBAGENT_MODEL", Some("haiku")), line("CLAUDE_CODE_SUBAGENT_EFFORT", Some("low"))]);
    assert_eq!(shared_copy.iter().map(|c| c.steps.clone()).collect::<Vec<_>>(), [vec!["lead".to_owned(), "team2".to_owned()]], "the lead and the Tests lead share the project's copy; the Backend lead has its own");
    assert!(manager.list().is_empty(), "the check started a tab");

    // ---- Launch: the run, every step ready; still no tab, nothing typed.
    c.send(&ClientMsg::RunStart { plan_id, isolate_steps: vec![] }).await;
    let run = run_until(&mut c, "started", |_| true).await;
    assert!(run.steps.iter().all(|s| s.state == StepStateKind::Ready), "{run:?}");
    c.send(&ClientMsg::List).await;
    let ServerMsg::Sessions { sessions } = c.expect(|m| matches!(m, ServerMsg::Sessions { .. })).await else { unreachable!() };
    assert!(sessions.is_empty(), "Launch started a tab without its click");

    // ---- The lead's tab, on its click: exactly `claude`; Opus; no fixed effort; its subagents' set.
    let (lead, argv) = spawn_step(&mut c, &run.run_id, "lead").await;
    assert!(argv.starts_with("[\"") && !argv.contains("\", \""), "claude was started with arguments: {argv}");
    let out = c.output(lead).to_owned();
    for want in ["ANTHROPIC_MODEL=opus|", "CLAUDE_CODE_EFFORT_LEVEL unset|", "CLAUDE_CODE_SUBAGENT_MODEL=opus|", "CLAUDE_CODE_SUBAGENT_EFFORT=medium|"] {
        assert!(out.contains(&format!("fake-claude env-var {want}")), "the lead's tab: no {want}");
    }
    // ---- The Backend lead's, on its click: exactly `claude --worktree <name>`, its own efforts.
    let (backend, argv) = spawn_step(&mut c, &run.run_id, "team1").await;
    assert!(argv.ends_with("\", \"--worktree\", \"kaava-r01-team1\"]") && argv.matches("\", \"").count() == 2, "not exactly claude --worktree <name>: {argv}");
    let out = c.output(backend).to_owned();
    for want in ["ANTHROPIC_MODEL=opus|", "CLAUDE_CODE_EFFORT_LEVEL unset|", "CLAUDE_CODE_SUBAGENT_EFFORT=low|"] {
        assert!(out.contains(&format!("fake-claude env-var {want}")), "the Backend lead's tab: no {want}");
    }
    // ---- The Tests lead's: one effort for it and its subagents, so pinned; lower models.
    let (tests, argv) = spawn_step(&mut c, &run.run_id, "team2").await;
    assert!(!argv.contains("\", \""), "claude was started with arguments: {argv}");
    let out = c.output(tests).to_owned();
    for want in ["ANTHROPIC_MODEL=sonnet|", "CLAUDE_CODE_EFFORT_LEVEL=low|", "CLAUDE_CODE_SUBAGENT_MODEL=haiku|", "CLAUDE_CODE_SUBAGENT_EFFORT=low|"] {
        assert!(out.contains(&format!("fake-claude env-var {want}")), "the Tests lead's tab: no {want}");
    }

    // ---- Nothing typed into any of them until the user's Enter; then exactly the lead's text.
    tokio::time::sleep(RECENT_KEYS).await;
    for id in [lead, backend, tests] {
        assert_eq!(received(c.output(id)), b"", "a tab was typed into without the user's Enter");
    }
    c.send(&ClientMsg::WatchRuns).await;
    let run = run_until(&mut c, "now", |_| true).await;
    let s = &run.steps[0];
    c.send(&ClientMsg::Compose { id: s.compose_id.clone(), to: vec![lead], text: s.text.clone(), hold: true }).await;
    c.expect(|m| matches!(m, ServerMsg::Receipt { id, session_id, state: ReceiptState::Sent, .. } if *id == s.compose_id && *session_id == lead)).await;
    c.output_until(lead, "fake-claude prompt ").await;
    assert_eq!(received(c.output(lead)), paste("You lead a team. Ask me first."));
    for id in [backend, tests] {
        assert_eq!(received(c.output(id)), b"", "another tab got the lead's text");
    }
    for id in [lead, backend, tests] {
        assert!(!c.output(id).contains("/effort") && !c.output(id).contains("/model"), "a Claude command was typed");
    }
    // The supervisor's tabs end with the test's runtime; end them now, by their own ids.
    for id in [lead, backend, tests] {
        c.send(&ClientMsg::Kill { session_id: id }).await;
    }
}
