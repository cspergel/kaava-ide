//! A new folder's first prompt and Claude Code's trust dialog, live (the New project fix,
//! 2026-11-30): an in-process supervisor runs the fake Claude (`kaava-test-fake-claude`, no real
//! Claude) with its `trust-first` sidecar, so each tab starts at the trust dialog as Claude Code
//! does in a folder it hasn't trusted. The fake prints, in hex, every byte its console input
//! receives, so each step checks exactly what reached it.
//!
//! - A message composed for the tab while the dialog shows is held (`trust_folder`), "Send now"
//!   included, and nothing is typed: the dialog is the user's to answer, never Kaava's.
//! - The user answers it (Enter): the held message is typed at the prompt after it, exactly once,
//!   though the user's Enter was a key in the tab within the last 2 s and nothing changes on the
//!   screen after the prompt is drawn.
//! - The user says no (Esc: Claude exits): the held message is cancelled, saying why.
//!
//! One test: it sets the supervisor's own environment (`KAAVA_CLAUDE_PATH`,
//! `KAAVA_CLAUDE_CONFIG_DIR`) before anything else runs in this binary. Every wait is bounded.
mod common;

use std::{sync::Arc, time::Duration};

use common::Client;
use kaava_ipc::{ClientMsg, Program, ReceiptReason, ReceiptState, ServerMsg, SessionId};
use kaava_supervisor::{
    compose::RECENT_KEYS,
    server::{ServerConfig, serve_with},
    session::SessionManager,
};
use tokio::{net::TcpListener, sync::Notify};

const FAKE: &str = env!("CARGO_BIN_EXE_kaava-test-fake-claude");
const TOKEN: &str = "secret";

/// Every byte the fake printed as received in its output, joined.
fn received(output: &str) -> Vec<u8> {
    let mut bytes = Vec::new();
    for line in output.split("fake-claude in ").skip(1) {
        let hex: String = line.chars().take_while(char::is_ascii_hexdigit).collect();
        bytes.extend((0..hex.len() / 2).map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap()));
    }
    bytes
}

fn paste(text: &str) -> String {
    format!("\x1b[200~{text}\x1b[201~\r")
}

/// Message `msg`'s next receipt for session `id`: its state and reason.
async fn receipt(c: &mut Client, msg: &str, id: SessionId) -> (ReceiptState, Option<ReceiptReason>) {
    let ServerMsg::Receipt { state, reason, .. } = c.expect(|m| matches!(m, ServerMsg::Receipt { id: i, session_id, .. } if i == msg && *session_id == id)).await else { unreachable!() };
    (state, reason)
}

/// Message `msg`'s next receipt for session `id` that is not `held`.
async fn outcome(c: &mut Client, msg: &str, id: SessionId) -> (ReceiptState, Option<ReceiptReason>) {
    let ServerMsg::Receipt { state, reason, .. } = c.expect(|m| matches!(m, ServerMsg::Receipt { id: i, session_id, state, .. } if i == msg && *session_id == id && *state != ReceiptState::Held)).await else { unreachable!() };
    (state, reason)
}

/// A new Claude tab, attached, at its trust dialog.
async fn spawn_at_dialog(c: &mut Client, work: &std::path::Path) -> SessionId {
    c.send(&ClientMsg::Spawn { program: Program::Claude, cwd: Some(work.to_string_lossy().into_owned()), cols: 100, rows: 30, profile: None, command: None }).await;
    let ServerMsg::Spawned { session } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
    c.attach(session.session_id).await;
    c.output_until(session.session_id, "cancel").await; // the dialog's footer, its last row
    session.session_id
}

#[tokio::test(flavor = "multi_thread")]
async fn a_first_prompt_waits_for_the_users_answer_to_the_trust_dialog() {
    let dir = tempfile::tempdir().unwrap();
    let (claude, bin, work) = (dir.path().join("claude"), dir.path().join("bin"), dir.path().join("work"));
    for d in [&claude.join("sessions"), &claude.join("projects"), &bin, &work] {
        std::fs::create_dir_all(d).unwrap();
    }
    let fake = bin.join("claude.exe");
    std::fs::copy(FAKE, &fake).unwrap();
    std::fs::write(format!("{}.claude-dir", fake.display()), claude.to_string_lossy().as_bytes()).unwrap();
    std::fs::write(format!("{}.trust-first", fake.display()), b"").unwrap();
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
    c.expect(|m| matches!(m, ServerMsg::Welcome { .. })).await;
    c.send(&ClientMsg::WatchSignals).await;
    c.send(&ClientMsg::WatchLinks).await;

    // ---- At the dialog: held, and nothing typed, "Send now" included.
    let a = spawn_at_dialog(&mut c, &work).await;
    let text = "Read docs/plans first, then interview me";
    c.send(&ClientMsg::Compose { id: "m1".into(), to: vec![a], text: text.into(), hold: true }).await;
    assert_eq!(receipt(&mut c, "m1", a).await, (ReceiptState::Held, Some(ReceiptReason::TrustFolder)));
    c.send(&ClientMsg::SendHeld { id: "m1".into(), session_id: a }).await;
    // Long enough for a settle (300 ms) and the link's first looks, and past its Not linked wait
    // if the dialog were taken for the prompt.
    let wait = Duration::from_millis(1500);
    let deadline = tokio::time::Instant::now() + wait;
    while tokio::time::Instant::now() < deadline {
        if let Ok(f) = tokio::time::timeout_at(deadline, c.next()).await {
            match f {
                common::Frame::Output(sid, data) => c.record(sid, &data),
                common::Frame::Msg(ServerMsg::Receipt { id, state, .. }) if id == "m1" => panic!("m1 moved on at the dialog: {state:?}"),
                _ => {}
            }
        }
    }
    assert!(received(c.output(a)).is_empty(), "a byte was typed into the trust dialog: {:?}", received(c.output(a)));

    // ---- The user trusts the folder (their Enter, in the tab): the held message is typed at the
    // prompt after it, once, though that Enter was a key in the last 2 s.
    c.input(a, "\r").await;
    c.output_until(a, "fake-claude trusted").await;
    assert_eq!(outcome(&mut c, "m1", a).await, (ReceiptState::Sent, None));
    c.output_until(a, &format!("fake-claude prompt {text}")).await;
    tokio::time::sleep(RECENT_KEYS + Duration::from_millis(500)).await;
    c.send(&ClientMsg::SendHeld { id: "m1".into(), session_id: a }).await; // nothing held: nothing
    c.input(a, "marker\r").await;
    c.output_until(a, "fake-claude prompt marker").await;
    assert_eq!(c.output(a).matches("fake-claude prompt ").count(), 2, "{}", c.output(a));
    assert_eq!(received(c.output(a)), [&b"\r"[..], paste(text).as_bytes(), b"marker\r"].concat(), "not exactly the user's Enter, the paste once, and the marker");
    assert!(!c.output(a).contains("fake-claude dialog"), "a line reached the dialog");
    assert!(!c.take_passed().iter().any(|m| matches!(m, ServerMsg::Receipt { id, state: ReceiptState::Sent, .. } if id == "m1")), "m1 sent twice");

    // ---- The user doesn't trust it (Esc: Claude exits): the held message is cancelled, saying so.
    let b = spawn_at_dialog(&mut c, &work).await;
    c.send(&ClientMsg::Compose { id: "m2".into(), to: vec![b], text: "never typed".into(), hold: true }).await;
    assert_eq!(receipt(&mut c, "m2", b).await, (ReceiptState::Held, Some(ReceiptReason::TrustFolder)));
    c.input(b, "\x1b").await;
    assert_eq!(outcome(&mut c, "m2", b).await, (ReceiptState::Cancelled, Some(ReceiptReason::TrustFolder)));
    c.expect_kept(|m| matches!(m, ServerMsg::Exited { session_id, .. } if *session_id == b)).await;
    assert_eq!(received(c.output(b)), b"\x1b", "a byte other than the user's Esc reached the dialog");

    c.input(a, "exit\r").await;
    c.expect(|m| matches!(m, ServerMsg::Exited { session_id, .. } if *session_id == a)).await;
}
