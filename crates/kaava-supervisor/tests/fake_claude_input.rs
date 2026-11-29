//! The fake Claude's input echo (the controller plan, M1.0): run as a Claude tab under the
//! supervisor (under the bundled ConPTY, as Kaava runs it), it prints, in hex, exactly the bytes
//! its console input received, a paste's brackets included, and its `busy`, `waiting` and `idle`
//! show on the screen as Claude Code's states do (the signals the composer's checks read).
//!
//! One test, its steps in turn: it sets the supervisor's own environment (`KAAVA_CLAUDE_PATH`,
//! `KAAVA_CLAUDE_CONFIG_DIR`) before anything else runs in this binary.
mod common;

use std::sync::Arc;

use common::Client;
use kaava_ipc::{ClientMsg, Program, ServerMsg, SessionId};
use kaava_supervisor::{
    server::{ServerConfig, serve_with},
    session::SessionManager,
};
use tokio::{net::TcpListener, sync::Notify};

const FAKE: &str = env!("CARGO_BIN_EXE_kaava-test-fake-claude");
const TOKEN: &str = "secret";

/// Every byte the fake printed as received since its output's offset `from`, joined.
fn received(output: &str, from: usize) -> Vec<u8> {
    let mut bytes = Vec::new();
    for line in output[from..].split("fake-claude in ").skip(1) {
        let hex: String = line.chars().take_while(char::is_ascii_hexdigit).collect();
        bytes.extend((0..hex.len() / 2).map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap()));
    }
    bytes
}

/// The next settled `signals` of session `id` that `pred` accepts.
async fn signals_until(c: &mut Client, id: SessionId, pred: impl Fn(Option<&str>, bool) -> bool) {
    c.expect(|m| matches!(m, ServerMsg::Signals { session_id, title, cursor_hidden, .. } if *session_id == id && pred(title.as_deref(), *cursor_hidden))).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_fake_claude_echoes_its_input_and_shows_its_states() {
    let dir = tempfile::tempdir().unwrap();
    let (claude, bin, work) = (dir.path().join("claude"), dir.path().join("bin"), dir.path().join("work"));
    for d in [&claude.join("sessions"), &bin, &work] {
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
    let mut c = Client::connect(port, TOKEN).await;
    c.send(&ClientMsg::WatchSignals).await;
    c.send(&ClientMsg::Spawn { program: Program::Claude, cwd: Some(work.to_string_lossy().into_owned()), cols: 100, rows: 30, profile: None, command: None }).await;
    let ServerMsg::Spawned { session } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
    let id = session.session_id;
    c.attach(id).await;
    c.output_until(id, "fake-claude ready ").await;
    signals_until(&mut c, id, |t, hidden| t == Some("\u{2733} Claude Code") && !hidden).await;
    assert!(c.output(id).contains("\x1b[?2004h"), "the fake turns bracketed paste on, as Claude Code does");

    // Exactly the bytes sent: a paste's brackets, a multi-byte character, a CR inside the paste,
    // and the Enter after it. The paste is a prompt to it, newlines kept.
    let from = c.output(id).len();
    let paste = "\x1b[200~hello \u{e9}t\u{e9}\rsecond line\x1b[201~\r";
    c.input(id, paste).await;
    c.output_until(id, "fake-claude prompt hello").await;
    c.output_until(id, "second line").await;
    assert_eq!(received(c.output(id), from), paste.as_bytes(), "the fake did not receive exactly what was typed");
    assert!(!c.output(id)[from..].contains("prompt second line"), "a CR inside the paste ended the prompt");

    // Its states, as the signals settle them.
    c.input(id, "busy\r").await;
    signals_until(&mut c, id, |t, _| t == Some("\u{2736} Claude Code")).await;
    c.input(id, "waiting\r").await;
    signals_until(&mut c, id, |t, hidden| t == Some("\u{2733} Claude Code") && hidden).await;
    c.input(id, "idle\r").await;
    signals_until(&mut c, id, |t, hidden| t == Some("\u{2733} Claude Code") && !hidden).await;
    c.input(id, "draft\r").await;
    c.output_until(id, "fake-claude draft").await;
    c.input(id, "exit\r").await;
    c.expect(|m| matches!(m, ServerMsg::Exited { session_id, .. } if *session_id == id)).await;
}
