//! The Chief of Staff's preset end to end (docs/plans/2026-11-28-chief-of-staff-teams.md, §2.8; the
//! joint lane's seams): an in-process supervisor with a state database runs the fake Claude
//! (`kaava-test-fake-claude`, no real Claude) in a scratch repository (a folder with a `.git`
//! folder: Kaava runs no git that changes anything), and `builtin:cos`'s steps turn ready from the
//! supervisor's own facts, never from a guess:
//!
//! - **`questions_done:interview`:** the lead's tab writes a `kaava-questions` block (the fake's
//!   `say-hex`), the questions panel reads it (`questions_reply`): a round leaves `spec` waiting, a
//!   block that says `"done": true` makes it ready.
//! - **`team_approved`:** the agent-files preview, then its Approve (`agent_files_write`), makes
//!   `build` ready; the preview alone does not.
//! - **`reviews_read`:** both review files of the goal written and read whole by the cos reader
//!   (`watch_cos`) make a `reviews_read` step ready; one of them alone does not.
//!
//! Each fact comes only from the user's click or the lead's own words: Kaava types nothing but the
//! step the user sends (the composer's `compose`). One test: it sets the supervisor's own
//! environment before anything else runs in this binary. Every wait is bounded (`common::T`).
mod common;

use std::sync::Arc;

use common::{Client, Frame};
use kaava_ipc::{
    ClientMsg, LinkState, Program, ReceiptState, ServerMsg, SessionId,
    agent_files::ApprovedFile,
    playbooks::{EvidenceKind, RunInfo, StepStateKind},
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

/// The run as it stands now (`watch_runs` again sends each active run at once).
async fn run_now(c: &mut Client) -> RunInfo {
    c.send(&ClientMsg::WatchRuns).await;
    let ServerMsg::Run { run } = c.expect(|m| matches!(m, ServerMsg::Run { .. })).await else { unreachable!() };
    *run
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

fn states(r: &RunInfo) -> Vec<StepStateKind> {
    r.steps.iter().map(|s| s.state).collect()
}

/// The lead "writes" `text` as its reply (the fake's `say-hex`), typed by the test as the stand-in.
async fn say(c: &mut Client, id: SessionId, text: &str) {
    let hex: String = text.bytes().map(|b| format!("{b:02x}")).collect();
    let before = c.output(id).matches("fake-claude said").count();
    c.input(id, &format!("say-hex {hex}\r")).await;
    let deadline = tokio::time::Instant::now() + common::T;
    while c.output(id).matches("fake-claude said").count() == before {
        match tokio::time::timeout_at(deadline, c.next()).await.expect("the fake never said it") {
            Frame::Output(sid, data) => c.record(sid, &data),
            Frame::Closed => panic!("closed"),
            Frame::Msg(_) => {}
        }
    }
}

/// The questions panel's read of tab `id`'s newest block (`questions_reply`): whether it is done.
async fn questions(c: &mut Client, id: SessionId) -> Option<bool> {
    c.send(&ClientMsg::QuestionsReply { session_id: id, after: 0 }).await;
    let ServerMsg::QuestionsReply { block, .. } = c.expect(|m| matches!(m, ServerMsg::QuestionsReply { session_id, .. } if *session_id == id)).await else { unreachable!() };
    block.map(|b| b.done)
}

fn write(root: &std::path::Path, rel: &str, text: &str) {
    let p = root.join(rel.replace('/', "\\"));
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_chief_of_staff_preset_turns_ready_from_the_blocks_the_approve_and_the_reviews() {
    let dir = tempfile::tempdir().unwrap();
    let (claude, bin, repo, state) = (dir.path().join("claude"), dir.path().join("bin"), dir.path().join("repo"), dir.path().join("state"));
    for d in [&claude.join("sessions"), &claude.join("projects"), &bin, &repo.join(".git").join("refs").join("heads"), &state] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(repo.join(".git").join("HEAD"), "ref: refs/heads/main\n").unwrap();
    let fake = bin.join("claude.exe");
    std::fs::copy(FAKE, &fake).unwrap();
    std::fs::write(format!("{}.claude-dir", fake.display()), claude.to_string_lossy().as_bytes()).unwrap();
    std::fs::write(format!("{}.transcript-prompts", fake.display()), b"").unwrap();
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
    c.expect(|m| matches!(m, ServerMsg::Welcome { .. })).await;
    for m in [ClientMsg::WatchSignals, ClientMsg::WatchLinks, ClientMsg::WatchRuns] {
        c.send(&m).await;
    }
    c.send(&ClientMsg::Spawn { program: Program::Claude, cwd: Some(repo.to_string_lossy().into_owned()), cols: 100, rows: 30, profile: None, command: None }).await;
    let ServerMsg::Spawned { session } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
    let a = session.session_id;
    c.attach(a).await;
    linked_and_idle(&mut c, a).await;
    c.output_until(a, "fake-claude ready ").await;
    let project = repo.to_string_lossy().into_owned();

    // ---- The preset: the interview ready at once, the rest waiting on their facts.
    c.send(&ClientMsg::RunCheck { project: project.clone(), playbook_id: Some("builtin:cos".into()), playbook: None, goal: "offline reading".into(), picks: vec![] }).await;
    let ServerMsg::RunPlan { plan_id, steps, .. } = c.expect(|m| matches!(m, ServerMsg::RunPlan { .. })).await else { unreachable!() };
    assert!(steps.iter().all(|s| s.refused.is_none()), "{steps:?}");
    c.send(&ClientMsg::RunStart { plan_id, isolate_steps: vec![] }).await;
    let run = run_until(&mut c, "started", |_| true).await;
    assert_eq!(states(&run), [StepStateKind::Ready, StepStateKind::Waiting, StepStateKind::Waiting, StepStateKind::Waiting]);
    let run_id = run.run_id.clone();

    // ---- The user's Enter sends the interview (the composer's own compose).
    tokio::time::sleep(RECENT_KEYS).await;
    let s = &run.steps[0];
    c.send(&ClientMsg::Compose { id: s.compose_id.clone(), to: vec![a], text: s.text.clone(), hold: true }).await;
    c.expect(|m| matches!(m, ServerMsg::Receipt { id, session_id, state: ReceiptState::Sent, .. } if *id == s.compose_id && *session_id == a)).await;
    run_until(&mut c, "sent", |r| r.steps[0].state == StepStateKind::Sent).await;

    // ---- A round: read, and the spec still waits.
    say(&mut c, a, "Round one.\n```kaava-questions\n{\"round\": 1, \"questions\": [{\"n\": 1, \"q\": \"Disk?\", \"recommended\": \"Yes\"}], \"done\": false}\n```\n").await;
    assert_eq!(questions(&mut c, a).await, Some(false));
    assert_eq!(run_now(&mut c).await.steps[1].state, StepStateKind::Waiting, "a round made the spec ready");
    // ---- The interview done: read by the panel, the spec ready.
    say(&mut c, a, "Done.\n```kaava-questions\n{\"round\": 2, \"done\": true, \"summary\": \"Disk cache, keyed by URL.\"}\n```\n").await;
    assert_eq!(questions(&mut c, a).await, Some(true));
    // (The fact is the reply's: recorded before it was sent, so the run as it stands now says it.)
    let run = run_now(&mut c).await;
    assert_eq!(run.steps[1].state, StepStateKind::Ready);
    assert_eq!(run.steps[1].evidence.as_ref().map(|e| e.kind), Some(EvidenceKind::Questions));
    assert_eq!(run.steps[2].state, StepStateKind::Waiting);

    // ---- The team's agent files: the preview alone approves nothing; its Approve does.
    let team: kaava_ipc::playbooks::TeamSpec = serde_json::from_value(serde_json::json!({
        "name": "Chief of Staff · offline-reading",
        "lead": { "label": "Chief of Staff", "model": "opus", "effort": "max", "subagents": ["Researcher"], "tab": true },
        "teams": [], "limits": { "total": 4, "parallel": 2 }, "agent_files": true
    }))
    .unwrap();
    c.send(&ClientMsg::AgentFilesPreview { project: project.clone(), team: Some(Box::new(team)), isolate: false, undo: None, effort_only: false, lead: None }).await;
    let ServerMsg::AgentFilesPreview { preview } = c.expect(|m| matches!(m, ServerMsg::AgentFilesPreview { .. } | ServerMsg::AgentFilesRefused { .. })).await else { panic!("the preview was refused") };
    assert_eq!(run_now(&mut c).await.steps[2].state, StepStateKind::Waiting, "a preview made the build ready");
    let files: Vec<ApprovedFile> = preview.files.iter().map(|f| ApprovedFile { file: f.file.clone(), text: f.text.clone() }).collect();
    c.send(&ClientMsg::AgentFilesWrite { token: preview.token.clone(), files, mirror_files: vec![] }).await;
    c.expect(|m| matches!(m, ServerMsg::AgentFiles { .. })).await;
    let run = run_now(&mut c).await;
    assert_eq!(run.steps[2].state, StepStateKind::Ready);
    assert_eq!(run.steps[2].evidence.as_ref().map(|e| e.kind), Some(EvidenceKind::TeamApproved));
    assert!(repo.join(".claude").join("agents").join("kaava").join("kaava-researcher.md").is_file(), "the approved file");

    // ---- reviews_read: a run with that step; both reviews written and read by the cos reader.
    c.send(&ClientMsg::RunEnd { run_id }).await;
    c.expect(|m| matches!(m, ServerMsg::RunEnded { .. })).await;
    let reviews = r#"{"schema": "kaava.playbook/1", "name": "Reviews", "steps": [
      {"id": "look", "to": "lead", "mode": "ask", "effort": "low", "when": "now", "text": "Look."},
      {"id": "after", "to": "step:look", "mode": "ask", "effort": "low", "when": "reviews_read", "text": "Read the reviews."}
    ]}"#;
    c.send(&ClientMsg::RunCheck { project: project.clone(), playbook_id: None, playbook: Some(reviews.into()), goal: String::new(), picks: vec![] }).await;
    let ServerMsg::RunPlan { plan_id, .. } = c.expect(|m| matches!(m, ServerMsg::RunPlan { .. })).await else { unreachable!() };
    c.send(&ClientMsg::RunStart { plan_id, isolate_steps: vec![] }).await;
    run_until(&mut c, "the reviews run", |r| r.name == "Reviews").await;
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    c.send(&ClientMsg::WatchCos { project: project.clone(), leads: vec![] }).await;
    let block = |axis: &str| format!("# {axis}\n```kaava-review\n{{\"axis\": \"{axis}\", \"findings\": [], \"summary\": \"fine\"}}\n```\n");
    write(&repo, "docs/cos/offline-reading/reviews/standards.md", &block("standards"));
    c.expect(|m| matches!(m, ServerMsg::Cos { cos } if cos.goals.first().is_some_and(|g| g.reviews.standards.is_some()))).await;
    assert_eq!(run_now(&mut c).await.steps[1].state, StepStateKind::Waiting, "one review made the step ready");
    write(&repo, "docs/cos/offline-reading/reviews/spec.md", &block("spec"));
    let run = run_until(&mut c, "reviews ready", |r| r.name == "Reviews" && r.steps[1].state == StepStateKind::Ready).await;
    assert_eq!(run.steps[1].evidence.as_ref().map(|e| e.kind), Some(EvidenceKind::Reviews));

    // CS1: nothing was typed into the lead but the step the user sent and the stand-in's own lines.
    let out = c.output(a).to_owned();
    assert!(!out.contains("/effort") && !out.contains("/model"), "a Claude command was typed");
    c.send(&ClientMsg::Kill { session_id: a }).await;
}
