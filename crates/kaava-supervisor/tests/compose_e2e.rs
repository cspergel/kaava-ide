//! The send primitive live (the controller plan, M1.1: gates C1, C2, C3): an in-process
//! supervisor runs the fake Claude (`kaava-test-fake-claude`, no real Claude) in Claude tabs under
//! the bundled ConPTY, and a client composes to them. The fake prints, in hex, every byte its
//! console input receives, so each step checks exactly what reached the program: the paste and its
//! Enter, and nothing at all for every refused case.
//!
//! One test, its steps in turn: it sets the supervisor's own environment (`KAAVA_CLAUDE_PATH`,
//! `KAAVA_CLAUDE_CONFIG_DIR`) before anything else runs in this binary. Every wait is bounded
//! (`common::T`, or the stated time).
mod common;

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use common::{Client, Frame};
use kaava_ipc::{ClientMsg, FEATURE_COMPOSE, LinkState, Program, ReceiptReason, ReceiptState, ServerMsg, SessionId};
use kaava_supervisor::{
    compose::RECENT_KEYS,
    server::{ServerConfig, serve_with},
    session::SessionManager,
};
use tokio::{net::TcpListener, sync::Notify};

const FAKE: &str = env!("CARGO_BIN_EXE_kaava-test-fake-claude");
const TOKEN: &str = "secret";
const IDLE_TITLE: &str = "\u{2733} Claude Code";
const BUSY_TITLE: &str = "\u{2736} Claude Code";

/// Every byte the fake printed as received in its output from offset `from`, joined.
fn received(output: &str, from: usize) -> Vec<u8> {
    let mut bytes = Vec::new();
    for line in output[from..].split("fake-claude in ").skip(1) {
        let hex: String = line.chars().take_while(char::is_ascii_hexdigit).collect();
        bytes.extend((0..hex.len() / 2).map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap()));
    }
    bytes
}

fn paste(text: &str) -> String {
    format!("\x1b[200~{text}\x1b[201~\r")
}

/// The next settled `signals` of session `id` that `pred` accepts, and when it came.
async fn signals_until(c: &mut Client, id: SessionId, pred: impl Fn(Option<&str>, bool) -> bool) -> Instant {
    c.expect(|m| matches!(m, ServerMsg::Signals { session_id, title, cursor_hidden, .. } if *session_id == id && pred(title.as_deref(), *cursor_hidden))).await;
    Instant::now()
}

async fn idle(c: &mut Client, id: SessionId) -> Instant {
    signals_until(c, id, |t, hidden| t == Some(IDLE_TITLE) && !hidden).await
}

/// Message `msg`'s next receipt for session `id`: its state and reason, and when it came.
async fn receipt(c: &mut Client, msg: &str, id: SessionId) -> (ReceiptState, Option<ReceiptReason>, Instant) {
    let ServerMsg::Receipt { state, reason, .. } = c.expect(|m| matches!(m, ServerMsg::Receipt { id: i, session_id, .. } if i == msg && *session_id == id)).await else { unreachable!() };
    (state, reason, Instant::now())
}

/// Message `msg`'s next receipt for session `id` that is not `held` (a held copy may say why it
/// waits more than once on its way).
async fn outcome(c: &mut Client, msg: &str, id: SessionId) -> ReceiptState {
    let ServerMsg::Receipt { state, .. } = c.expect(|m| matches!(m, ServerMsg::Receipt { id: i, session_id, state, .. } if i == msg && *session_id == id && *state != ReceiptState::Held)).await else { unreachable!() };
    state
}

/// Waits (bounded) until session `id` is linked and its signals have settled idle, whichever comes
/// first: neither message is dropped while the other is waited for.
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

async fn compose(c: &mut Client, id: &str, to: &[SessionId], text: &str, hold: bool) {
    c.send(&ClientMsg::Compose { id: id.into(), to: to.to_vec(), text: text.into(), hold }).await;
}

/// A new Claude tab, attached, its fake ready.
async fn spawn_claude(c: &mut Client, work: &std::path::Path) -> SessionId {
    c.send(&ClientMsg::Spawn { program: Program::Claude, cwd: Some(work.to_string_lossy().into_owned()), cols: 100, rows: 30, profile: None, command: None }).await;
    let ServerMsg::Spawned { session } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
    c.attach(session.session_id).await;
    session.session_id
}

#[tokio::test(flavor = "multi_thread")]
async fn the_composer_types_exactly_the_text_and_only_when_typing_is_safe() {
    let dir = tempfile::tempdir().unwrap();
    let (claude, bin, work) = (dir.path().join("claude"), dir.path().join("bin"), dir.path().join("work"));
    for d in [&claude.join("sessions"), &claude.join("projects"), &bin, &work] {
        std::fs::create_dir_all(d).unwrap();
    }
    let fake = bin.join("claude.exe");
    std::fs::copy(FAKE, &fake).unwrap();
    std::fs::write(format!("{}.claude-dir", fake.display()), claude.to_string_lossy().as_bytes()).unwrap();
    // SAFETY: the only test in this binary, and nothing else runs yet: no thread reads the
    // environment while it is set.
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
    assert!(features.iter().any(|f| f == FEATURE_COMPOSE), "{features:?}");
    c.send(&ClientMsg::WatchSignals).await;
    c.send(&ClientMsg::WatchLinks).await;

    let a = spawn_claude(&mut c, &work).await;
    linked_and_idle(&mut c, a).await;
    c.output_until(a, "fake-claude ready ").await;
    // E14: the tab was started exactly as a plain Claude tab is: its program alone.
    let argv = c.output(a).split("fake-claude argv: ").nth(1).unwrap().lines().next().unwrap().to_owned();
    assert!(argv.starts_with("[\"") && !argv.contains("\", \""), "claude was started with arguments: {argv}");

    // ---- C2: exactly the text shown, as a bracketed paste, then Enter; each newline a CR.
    let from = c.output(a).len();
    compose(&mut c, "m1", &[a], "fix the lint\nthen run the tests", true).await;
    assert_eq!(receipt(&mut c, "m1", a).await.0, ReceiptState::Sent);
    c.output_until(a, "fake-claude prompt fix the lint").await;
    c.output_until(a, "then run the tests").await;
    assert_eq!(received(c.output(a), from), paste("fix the lint\rthen run the tests").as_bytes(), "the bytes typed are not exactly the paste and its Enter");

    // ---- C1: a shell is never typed into (the marker after it would follow the text if it were).
    let shell = c.spawn_shell().await;
    c.attach(shell).await;
    compose(&mut c, "m2", &[shell], "Write-Output kaava-composed", true).await;
    assert_eq!(receipt(&mut c, "m2", shell).await.1, Some(ReceiptReason::NotClaude));
    c.run_marker(shell, "kaava-", "marker").await;
    assert!(!c.output(shell).contains("kaava-composed"), "text was typed into a shell");

    // ---- C1: Needs you, and a draft: skipped, 0 bytes.
    let from = c.output(a).len();
    c.input(a, "waiting\r").await;
    signals_until(&mut c, a, |t, hidden| t == Some(IDLE_TITLE) && hidden).await;
    compose(&mut c, "m3", &[a], "into the dialog", true).await;
    assert_eq!(receipt(&mut c, "m3", a).await.1, Some(ReceiptReason::NeedsYou));
    c.input(a, "idle\r").await;
    idle(&mut c, a).await;
    c.input(a, "half").await;
    c.output_until(a, "fake-claude in 68616c66").await; // the draft reached the fake
    compose(&mut c, "m4", &[a], "into the draft", true).await;
    assert_eq!(receipt(&mut c, "m4", a).await.1, Some(ReceiptReason::Draft));
    c.input(a, "\r").await;
    c.output_until(a, "fake-claude prompt half").await;
    assert_eq!(received(c.output(a), from), b"waiting\ridle\rhalf\r", "bytes were typed into a refused recipient");

    // ---- C3: held while Working, typed within 500 ms of its settled Idle (no key typed then).
    let from = c.output(a).len();
    c.input(a, "busy\r").await;
    signals_until(&mut c, a, |t, _| t == Some(BUSY_TITLE)).await;
    c.input(a, "later 2500 idle\r").await;
    compose(&mut c, "m5", &[a], "after your turn", true).await;
    assert_eq!(receipt(&mut c, "m5", a).await.1, Some(ReceiptReason::Working));
    let settled = idle(&mut c, a).await;
    let (state, _, sent) = receipt(&mut c, "m5", a).await;
    assert_eq!(state, ReceiptState::Sent);
    let lag = sent.saturating_duration_since(settled);
    eprintln!("C3: typed {lag:?} after the settled Idle reached the client");
    assert!(lag <= Duration::from_millis(500), "typed {lag:?} after the settled Idle");
    c.output_until(a, "fake-claude prompt after your turn").await;
    assert_eq!(received(c.output(a), from), [&b"busy\rlater 2500 idle\r"[..], paste("after your turn").as_bytes()].concat());

    // ---- C3: a held message is never typed into Needs you; a cancelled one never at all.
    let from = c.output(a).len();
    c.input(a, "busy\r").await;
    signals_until(&mut c, a, |t, _| t == Some(BUSY_TITLE)).await;
    c.input(a, "later 2500 waiting\r").await;
    compose(&mut c, "m6", &[a], "never", true).await;
    assert_eq!(receipt(&mut c, "m6", a).await.1, Some(ReceiptReason::Working));
    signals_until(&mut c, a, |t, hidden| t == Some(IDLE_TITLE) && hidden).await;
    let (state, reason, _) = receipt(&mut c, "m6", a).await;
    assert_eq!((state, reason), (ReceiptState::Held, Some(ReceiptReason::NeedsYou)));
    c.send(&ClientMsg::CancelHeld { id: "m6".into(), session_id: a }).await;
    assert_eq!(receipt(&mut c, "m6", a).await.0, ReceiptState::Cancelled);
    c.input(a, "later 2100 idle\r").await;
    idle(&mut c, a).await;
    c.output_until(a, "fake-claude later idle").await;
    assert_eq!(received(c.output(a), from), b"busy\rlater 2500 waiting\rlater 2100 idle\r", "a held message was typed into Needs you, or a cancelled one at all");

    // ---- "Send now": a held message typed into the Working tab at once (Claude queues it).
    let from = c.output(a).len();
    c.input(a, "busy\r").await;
    signals_until(&mut c, a, |t, _| t == Some(BUSY_TITLE)).await;
    compose(&mut c, "m7", &[a], "queue this", true).await;
    assert_eq!(receipt(&mut c, "m7", a).await.1, Some(ReceiptReason::Working));
    tokio::time::sleep(RECENT_KEYS + Duration::from_millis(100)).await; // "busy" was a key
    c.send(&ClientMsg::SendHeld { id: "m7".into(), session_id: a }).await;
    assert_eq!(receipt(&mut c, "m7", a).await.0, ReceiptState::Sent);
    c.output_until(a, "fake-claude prompt queue this").await;
    assert_eq!(received(c.output(a), from), [&b"busy\r"[..], paste("queue this").as_bytes()].concat());
    c.input(a, "idle\r").await;
    idle(&mut c, a).await;

    // ---- MC7: a new tab's message waits until it is linked at its prompt; a slash command to
    // many is typed nowhere.
    let b = spawn_claude(&mut c, &work).await;
    compose(&mut c, "m8", &[b], "hello, new tab", true).await;
    assert_eq!(receipt(&mut c, "m8", b).await.1, Some(ReceiptReason::Starting));
    assert_eq!(outcome(&mut c, "m8", b).await, ReceiptState::Sent);
    c.output_until(b, "fake-claude prompt hello, new tab").await;
    let (from_a, from_b) = (c.output(a).len(), c.output(b).len());
    tokio::time::sleep(RECENT_KEYS).await; // "idle" was a key in a
    compose(&mut c, "m9", &[a, b], "/clear", true).await;
    for id in [a, b] {
        assert_eq!(receipt(&mut c, "m9", id).await.1, Some(ReceiptReason::CommandToMany));
    }
    compose(&mut c, "m10", &[a, b], "both of you", true).await;
    // Both receipts first: waiting for output drops the messages that come meanwhile.
    for id in [a, b] {
        assert_eq!(receipt(&mut c, "m10", id).await.0, ReceiptState::Sent);
    }
    for id in [a, b] {
        c.output_until(id, "fake-claude prompt both of you").await;
    }
    assert_eq!((received(c.output(a), from_a), received(c.output(b), from_b)), (paste("both of you").into_bytes(), paste("both of you").into_bytes()));

    for id in [a, b] {
        c.input(id, "exit\r").await;
        c.expect(|m| matches!(m, ServerMsg::Exited { session_id, .. } if *session_id == id)).await;
    }
}
