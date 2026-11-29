//! Isolate this session live (docs/plans/2026-11-27-collision-radar.md, Task 7: X7): an in-process
//! supervisor runs the fake Claude (`kaava-test-fake-claude`, no real Claude) in a scratch
//! repository (a folder with a `.git` folder: Kaava runs no git that changes anything, and the fake
//! git-less repository makes git's read-only calls fail harmlessly).
//!
//! - Each refusal is named, and nothing starts for it (the session count stays).
//! - The preview: rung 3, the worktree `kaava-s<NN>` and its branch, the uncommitted file the
//!   session edited, and a prompt made from the brief (its last request).
//! - A plan that isn't the latest is refused `stale`, and nothing starts.
//! - On Isolate: exactly `claude --worktree kaava-s<NN>`, no other argument; the prompt *as edited*
//!   is typed into the new tab once it's linked and idle, exactly, and nothing into the old one.
//! - `isolated` comes only from the evidence: the new tab's link in its worktree (the fake moves
//!   into it, as Claude Code does, when its sidecar says so). Without it: `isolate_pending`
//!   (`elsewhere`), never `isolated`.
//!
//! One test, its steps in turn: it sets the supervisor's own environment before anything else runs
//! in this binary. Every wait is bounded (`common::T`, or the stated time).
mod common;

use std::{sync::Arc, time::Duration};

use common::{Client, Frame};
use kaava_ipc::{ClientMsg, FEATURE_ISOLATE, IsolatePending, IsolateRefusal, IsolateRung, LinkState, Program, ReceiptState, ServerMsg, SessionId};
use kaava_supervisor::{
    compose::RECENT_KEYS,
    server::{ServerConfig, serve_with},
    session::SessionManager,
};
use tokio::{net::TcpListener, sync::Notify};

const FAKE: &str = env!("CARGO_BIN_EXE_kaava-test-fake-claude");
const TOKEN: &str = "secret";
const IDLE_TITLE: &str = "\u{2733} Claude Code";

fn received(output: &str, from: usize) -> Vec<u8> {
    let mut bytes = Vec::new();
    for line in output[from..].split("fake-claude in ").skip(1) {
        let hex: String = line.chars().take_while(char::is_ascii_hexdigit).collect();
        bytes.extend((0..hex.len() / 2).map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap()));
    }
    bytes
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

async fn spawn_claude(c: &mut Client, cwd: &std::path::Path) -> SessionId {
    c.send(&ClientMsg::Spawn { program: Program::Claude, cwd: Some(cwd.to_string_lossy().into_owned()), cols: 100, rows: 30, profile: None, command: None }).await;
    let ServerMsg::Spawned { session } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
    c.attach(session.session_id).await;
    linked_and_idle(c, session.session_id).await;
    c.output_until(session.session_id, "fake-claude ready ").await;
    session.session_id
}

async fn check(c: &mut Client, id: SessionId) -> ServerMsg {
    c.send(&ClientMsg::IsolateCheck { session_id: id }).await;
    c.expect(|m| matches!(m, ServerMsg::IsolatePlan { session_id, .. } | ServerMsg::IsolateRefused { session_id, .. } if *session_id == id)).await
}

async fn refused(c: &mut Client, id: SessionId) -> IsolateRefusal {
    match check(c, id).await {
        ServerMsg::IsolateRefused { reason, .. } => reason,
        other => panic!("not refused: {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn isolate_starts_exactly_claude_worktree_and_hands_it_the_edited_prompt() {
    let dir = tempfile::tempdir().unwrap();
    let (claude, bin, repo, plain) = (dir.path().join("claude"), dir.path().join("bin"), dir.path().join("repo"), dir.path().join("plain"));
    for d in [&claude.join("sessions"), &claude.join("projects"), &bin, &repo.join(".git").join("refs").join("heads"), &repo.join("src"), &plain] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(repo.join(".git").join("HEAD"), "ref: refs/heads/main\n").unwrap();
    let fake = bin.join("claude.exe");
    std::fs::copy(FAKE, &fake).unwrap();
    std::fs::write(format!("{}.claude-dir", fake.display()), claude.to_string_lossy().as_bytes()).unwrap();
    // As Claude Code does with `--worktree`: the fake makes the worktree's folder and works in it.
    let enter = format!("{}.worktree-enter", fake.display());
    std::fs::write(&enter, b"").unwrap();
    // SAFETY: the only test in this binary, and nothing else runs yet.
    unsafe {
        std::env::set_var("KAAVA_CLAUDE_PATH", &fake);
        std::env::set_var("KAAVA_CLAUDE_CONFIG_DIR", &claude);
    }
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    common::bundled_conpty();
    let manager = Arc::new(SessionManager::new(1 << 20));
    let _server = tokio::spawn(serve_with(listener, TOKEN.into(), Arc::clone(&manager), Arc::new(Notify::new()), ServerConfig::default()));
    let mut c = Client::connect_raw(port).await;
    c.send(&ClientMsg::Hello { token: TOKEN.into(), role: None }).await;
    let ServerMsg::Welcome { features, .. } = c.expect(|m| matches!(m, ServerMsg::Welcome { .. })).await else { unreachable!() };
    assert!(features.iter().any(|f| f == FEATURE_ISOLATE), "{features:?}");
    c.send(&ClientMsg::WatchSignals).await;
    c.send(&ClientMsg::WatchLinks).await;

    // ---- The refusals, each named; nothing starts.
    let a = spawn_claude(&mut c, &repo).await;
    let outside = spawn_claude(&mut c, &plain).await;
    let shell = c.spawn_shell().await;
    let count = manager.list().len();
    assert_eq!(refused(&mut c, shell).await, IsolateRefusal::NotClaude);
    assert_eq!(refused(&mut c, 999).await, IsolateRefusal::NoSession);
    assert_eq!(refused(&mut c, outside).await, IsolateRefusal::NotARepo);

    // ---- The session's work: a request and an edit (the Spy reads them; the radar indexes the edit).
    let file = repo.join("src").join("a.rs");
    std::fs::write(&file, "fn a() {}\n").unwrap();
    c.input(a, "prompt\r").await;
    c.input(a, &format!("tool Edit {}\r", file.display())).await;
    c.input(a, "result\r").await;
    let deadline = tokio::time::Instant::now() + common::T;
    loop {
        if !manager.radar().touched_files(a).is_empty() {
            break;
        }
        assert!(tokio::time::Instant::now() < deadline, "the edit never reached the radar");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    // ---- The preview: rung 3, the name, the file, the prompt from the brief.
    let ServerMsg::IsolatePlan { plan_id, rung, name, branch, folder, files, prompt, .. } = check(&mut c, a).await else { panic!("refused") };
    let want = format!("kaava-s{a:02}");
    assert_eq!((rung, name.as_str(), branch.as_str()), (IsolateRung::FreshWithBrief, want.as_str(), format!("worktree-{want}").as_str()));
    assert!(folder.to_lowercase().ends_with(&format!(".claude\\worktrees\\{want}")), "{folder}");
    assert_eq!(files.iter().map(|f| f.path.to_lowercase()).collect::<Vec<_>>(), [file.to_string_lossy().to_lowercase()]);
    assert!(prompt.contains("Its last request was:\nhello") && prompt.contains(&*file.to_string_lossy()), "{prompt}");
    assert_eq!(manager.list().len(), count, "the preview started something");

    // ---- A plan that isn't the latest: refused, nothing started.
    c.send(&ClientMsg::Isolate { session_id: a, plan_id: "1-999".into(), prompt: prompt.clone() }).await;
    let r = c.expect(|m| matches!(m, ServerMsg::IsolateRefused { session_id, .. } if *session_id == a)).await;
    assert!(matches!(r, ServerMsg::IsolateRefused { reason: IsolateRefusal::Stale, .. }), "{r:?}");
    assert_eq!(manager.list().len(), count);

    // ---- Isolate, with the prompt as the user edited it.
    tokio::time::sleep(RECENT_KEYS).await;
    let from_a = c.output(a).len();
    let edited = format!("EDITED by the user\n{prompt}");
    c.send(&ClientMsg::Isolate { session_id: a, plan_id: plan_id.clone(), prompt: edited.clone() }).await;
    let ServerMsg::Spawned { session } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
    let b = session.session_id;
    assert_eq!(session.worktree.as_ref().map(|w| w.name.as_str()), Some(want.as_str()));
    c.attach(b).await;
    // `isolated` only once the evidence is in: the new tab's link inside its worktree.
    let mut isolated = None;
    let mut typed = false;
    let deadline = tokio::time::Instant::now() + common::T;
    while isolated.is_none() || !typed {
        match tokio::time::timeout_at(deadline, c.next()).await.expect("no isolated and sent in time") {
            Frame::Msg(ServerMsg::Isolated { session_id, new_session_id, branch, .. }) if session_id == a => isolated = Some((new_session_id, branch)),
            Frame::Msg(ServerMsg::Receipt { id, session_id, state, .. }) if id == format!("isolate-{plan_id}") && session_id == b => typed |= state == ReceiptState::Sent,
            Frame::Msg(ServerMsg::IsolatePending { reason, .. }) => assert_eq!(reason, IsolatePending::Starting, "pending for another reason"),
            Frame::Output(sid, data) => c.record(sid, &data),
            Frame::Closed => panic!("closed"),
            Frame::Msg(_) => {}
        }
    }
    assert_eq!(isolated, Some((b, format!("worktree-{want}"))));
    c.output_until(b, "fake-claude prompt EDITED by the user").await;
    let argv = c.output(b).split("fake-claude argv: ").nth(1).unwrap().lines().next().unwrap().to_owned();
    assert!(argv.ends_with(&format!("\", \"--worktree\", \"{want}\"]")) && argv.matches("\", \"").count() == 2, "the argv is not exactly claude --worktree <name>: {argv}");
    let cwd = c.output(b).split("fake-claude cwd: ").nth(1).unwrap().split('|').next().unwrap().to_lowercase();
    assert!(cwd.ends_with(&format!(".claude\\worktrees\\{want}")), "{cwd}");
    let pasted = format!("\x1b[200~{}\x1b[201~\r", edited.replace('\n', "\r"));
    let from_b = c.output(b).find("fake-claude in ").unwrap();
    assert_eq!(received(c.output(b), from_b), pasted.as_bytes(), "the new tab got other bytes than the edited prompt");
    assert_eq!(received(c.output(a), from_a), b"", "the old session was typed into");
    assert!(manager.is_alive(a), "the old session was ended");
    // The new tab is isolated already: refused.
    assert_eq!(refused(&mut c, b).await, IsolateRefusal::Isolated);

    // ---- No evidence, no `isolated`: a fake that stays in the shared copy.
    std::fs::remove_file(&enter).unwrap();
    let d = spawn_claude(&mut c, &repo).await;
    let ServerMsg::IsolatePlan { plan_id, prompt, .. } = check(&mut c, d).await else { panic!("refused") };
    c.send(&ClientMsg::Isolate { session_id: d, plan_id, prompt }).await;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
    let mut elsewhere = false;
    while !elsewhere {
        match tokio::time::timeout_at(deadline, c.next()).await.expect("no isolate_pending elsewhere in time") {
            Frame::Msg(ServerMsg::Isolated { session_id, .. }) if session_id == d => panic!("isolated without the evidence"),
            Frame::Msg(ServerMsg::IsolatePending { session_id, reason, .. }) if session_id == d => elsewhere = reason == IsolatePending::Elsewhere,
            Frame::Output(sid, data) => c.record(sid, &data),
            Frame::Closed => panic!("closed"),
            Frame::Msg(_) => {}
        }
    }
}
