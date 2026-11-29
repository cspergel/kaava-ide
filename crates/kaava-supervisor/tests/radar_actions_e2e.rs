//! The radar's Interrupt and Hold live (docs/plans/2026-11-27-collision-radar.md, Task 6: X8): an
//! in-process supervisor runs the fake Claude (`kaava-test-fake-claude`, no real Claude) in Claude
//! tabs under the bundled ConPTY. The fake prints, in hex, every byte its console input receives,
//! so each step checks exactly what reached the program: one `ESC` into a Working tab, and nothing
//! at all into Idle, Needs you, a shell, or a held tab's messages.
//!
//! One test, its steps in turn: it sets the supervisor's own environment (`KAAVA_CLAUDE_PATH`,
//! `KAAVA_CLAUDE_CONFIG_DIR`) before anything else runs in this binary. Every wait is bounded
//! (`common::T`, or the stated time).
mod common;

use std::{sync::Arc, time::Duration};

use common::{Client, Frame};
use kaava_ipc::{ClientMsg, FEATURE_INTERRUPT, LinkState, Program, ReceiptReason, ReceiptState, ServerMsg, SessionId};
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

async fn signals_until(c: &mut Client, id: SessionId, pred: impl Fn(Option<&str>, bool) -> bool) {
    c.expect(|m| matches!(m, ServerMsg::Signals { session_id, title, cursor_hidden, .. } if *session_id == id && pred(title.as_deref(), *cursor_hidden))).await;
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

/// The reply to an `interrupt` of `id`: `None` for `interrupted`, else the refusal's reason.
async fn interrupt(c: &mut Client, id: SessionId) -> Option<ReceiptReason> {
    c.send(&ClientMsg::Interrupt { session_id: id }).await;
    match c.expect(|m| matches!(m, ServerMsg::Interrupted { session_id } | ServerMsg::InterruptRefused { session_id, .. } if *session_id == id)).await {
        ServerMsg::Interrupted { .. } => None,
        ServerMsg::InterruptRefused { reason, .. } => Some(reason),
        _ => unreachable!(),
    }
}

async fn receipt(c: &mut Client, msg: &str, id: SessionId) -> (ReceiptState, Option<ReceiptReason>) {
    let ServerMsg::Receipt { state, reason, .. } = c.expect(|m| matches!(m, ServerMsg::Receipt { id: i, session_id, .. } if i == msg && *session_id == id)).await else { unreachable!() };
    (state, reason)
}

#[tokio::test(flavor = "multi_thread")]
async fn interrupt_types_one_esc_into_a_working_tab_and_hold_keeps_messages_back() {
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
    assert!(features.iter().any(|f| f == FEATURE_INTERRUPT), "{features:?}");
    c.send(&ClientMsg::WatchSignals).await;
    c.send(&ClientMsg::WatchLinks).await;

    c.send(&ClientMsg::Spawn { program: Program::Claude, cwd: Some(work.to_string_lossy().into_owned()), cols: 100, rows: 30, profile: None, command: None }).await;
    let ServerMsg::Spawned { session } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
    let a = session.session_id;
    c.attach(a).await;
    linked_and_idle(&mut c, a).await;
    c.output_until(a, "fake-claude ready ").await;

    // ---- Idle and Needs you: refused, 0 bytes.
    let from = c.output(a).len();
    assert_eq!(interrupt(&mut c, a).await, Some(ReceiptReason::NotWorking));
    c.input(a, "waiting\r").await;
    signals_until(&mut c, a, |t, hidden| t == Some(IDLE_TITLE) && hidden).await;
    assert_eq!(interrupt(&mut c, a).await, Some(ReceiptReason::NeedsYou));
    // ---- Working: exactly one ESC, and nothing else.
    c.input(a, "busy\r").await;
    signals_until(&mut c, a, |t, _| t == Some(BUSY_TITLE)).await;
    let esc_from = c.output(a).len();
    assert_eq!(interrupt(&mut c, a).await, None, "a settled Working tab was refused");
    c.output_until(a, "fake-claude interrupted").await;
    signals_until(&mut c, a, |t, hidden| t == Some(IDLE_TITLE) && !hidden).await;
    assert_eq!(received(c.output(a), esc_from), b"\x1b", "the bytes Interrupt typed are not exactly one ESC");
    // Idle again: Interrupt is refused, and nothing more is typed.
    assert_eq!(interrupt(&mut c, a).await, Some(ReceiptReason::NotWorking));
    assert_eq!(received(c.output(a), from), b"waiting\rbusy\r\x1b", "a byte reached a refused tab");

    // ---- A shell: refused, nothing typed (the marker after it would follow an ESC if one went).
    let shell = c.spawn_shell().await;
    c.attach(shell).await;
    assert_eq!(interrupt(&mut c, shell).await, Some(ReceiptReason::NotClaude));
    assert_eq!(interrupt(&mut c, 999).await, Some(ReceiptReason::NoSession));

    // ---- Hold: a message to the held tab waits at its idle prompt; the user's own keys still go
    // and the agent's output still comes; Release types it once.
    tokio::time::sleep(RECENT_KEYS + Duration::from_millis(100)).await; // "idle" was a key
    let from = c.output(a).len();
    c.send(&ClientMsg::SetHold { session_id: a, on: true }).await;
    c.send(&ClientMsg::Compose { id: "m1".into(), to: vec![a], text: "while held".into(), hold: true }).await;
    assert_eq!(receipt(&mut c, "m1", a).await, (ReceiptState::Held, Some(ReceiptReason::OnHold)));
    c.input(a, "draft\r").await; // the user's own key, under Hold
    c.output_until(a, "fake-claude draft").await;
    c.send(&ClientMsg::List).await;
    let ServerMsg::Sessions { sessions } = c.expect(|m| matches!(m, ServerMsg::Sessions { .. })).await else { unreachable!() };
    assert_eq!(sessions.iter().find(|s| s.session_id == a).and_then(|s| s.held), Some(true));
    tokio::time::sleep(RECENT_KEYS + Duration::from_millis(100)).await;
    assert_eq!(received(c.output(a), from), b"draft\r", "a message reached a held tab");
    c.send(&ClientMsg::SetHold { session_id: a, on: false }).await;
    assert_eq!(receipt(&mut c, "m1", a).await.0, ReceiptState::Sent);
    c.output_until(a, "fake-claude prompt while held").await;
    assert_eq!(received(c.output(a), from), [&b"draft\r"[..], b"\x1b[200~while held\x1b[201~\r"].concat());

    for id in [a] {
        c.input(id, "exit\r").await;
        c.expect(|m| matches!(m, ServerMsg::Exited { session_id, .. } if *session_id == id)).await;
    }
}
