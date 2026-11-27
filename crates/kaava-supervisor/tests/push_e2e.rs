//! Push channels and the trigger feed live (the phone companion plan, Part 1; gates N1–N3): the
//! real supervisor process, the fake Claude (`kaava-test-fake-claude`, no real Claude), a scratch
//! state folder, and a **loopback HTTP server this test starts and stops** as the ntfy server.
//! Nothing here reaches beyond 127.0.0.1.
//!
//! - **The feed:** `watch_triggers` hears a turn's end (settled Working, then Idle) as Done, a
//!   crash (`die`, exit 1) as Failed, and nothing from a tab Kaava killed.
//! - **N3:** a marker in the prompt typed, in the screen (the fake prints it back) and in the
//!   tab's folders is in no body the server read; the access token is in its header only.
//! - **Keys at rest:** the token is in none of `state.db`, its `-wal` and `-shm`, or
//!   `supervisor.log` after the run.
mod common;

use std::{
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use common::{Client, Frame};
use kaava_ipc::{ClientMsg, Endpoint, FEATURE_PUSH, FEATURE_TRIGGERS, Program, PushEdit, PushKeySlot, PushKind, PushLevel, SecretText, ServerMsg, SessionId, TriggerKind, endpoint};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

const EXE: &str = env!("CARGO_BIN_EXE_kaava-supervisor");
const FAKE: &str = env!("CARGO_BIN_EXE_kaava-test-fake-claude");
const START: Duration = Duration::from_secs(15);
const BUSY_TITLE: &str = "\u{2736} Claude Code";
const MARKER: &str = "KAAVA-E2E-MARKER-4b1d";
const TOKEN: &str = "tk-KAAVA-E2E-TOKEN-9c2e7a";

fn stop(state: &Path) -> std::process::Output {
    Command::new(EXE).arg("stop").env("KAAVA_STATE_DIR", state).env("KAAVA_TEST", "1").stdin(Stdio::null()).output().unwrap()
}

struct StopOnDrop(PathBuf);
impl Drop for StopOnDrop {
    fn drop(&mut self) {
        let _ = stop(&self.0);
    }
}

/// The loopback ntfy: answers 200 and keeps each request's head and body.
async fn ntfy_server() -> (u16, Arc<Mutex<Vec<(String, String)>>>, tokio::task::JoinHandle<()>) {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    let got: Arc<Mutex<Vec<(String, String)>>> = Arc::default();
    let g = Arc::clone(&got);
    let task = tokio::spawn(async move {
        while let Ok((mut s, _)) = l.accept().await {
            let g = Arc::clone(&g);
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                let read = async {
                    loop {
                        let k = s.read(&mut chunk).await.ok()?;
                        if k == 0 {
                            return None;
                        }
                        buf.extend_from_slice(&chunk[..k]);
                        if let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            let head = String::from_utf8_lossy(&buf[..end]).into_owned();
                            let len: usize = head.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse().unwrap_or(0))).unwrap_or(0);
                            while buf.len() < end + 4 + len {
                                let k = s.read(&mut chunk).await.ok()?;
                                if k == 0 {
                                    break;
                                }
                                buf.extend_from_slice(&chunk[..k]);
                            }
                            return Some((head, String::from_utf8_lossy(&buf[end + 4..]).into_owned()));
                        }
                    }
                };
                if let Ok(Some(r)) = tokio::time::timeout(Duration::from_secs(5), read).await {
                    g.lock().unwrap().push(r);
                }
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
                let _ = s.shutdown().await;
            });
        }
    });
    (port, got, task)
}

fn start(state: &Path, fake: &Path, claude: &Path) -> (Child, Endpoint) {
    let log = std::fs::OpenOptions::new().create(true).append(true).open(state.join("supervisor.log")).unwrap();
    let mut child = Command::new(EXE)
        .arg("run")
        .env("KAAVA_STATE_DIR", state)
        .env("KAAVA_TEST", "1")
        .env("KAAVA_CLAUDE_PATH", fake)
        .env("KAAVA_CLAUDE_CONFIG_DIR", claude)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(log)
        .spawn()
        .unwrap();
    let deadline = Instant::now() + START;
    loop {
        if let Some(ep) = endpoint::read_live(state)
            && ep.pid == child.id()
        {
            return (child, ep);
        }
        assert!(child.try_wait().unwrap().is_none(), "the supervisor exited at start");
        assert!(Instant::now() < deadline, "no endpoint within {START:?}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

async fn spawn(c: &mut Client, cwd: &Path) -> SessionId {
    c.send(&ClientMsg::Spawn { program: Program::Claude, cwd: Some(cwd.to_string_lossy().into_owned()), cols: 120, rows: 30, profile: None }).await;
    let ServerMsg::Spawned { session } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. } | ServerMsg::Error { .. })).await else { panic!("not spawned") };
    c.attach(session.session_id).await;
    c.output_until(session.session_id, "fake-claude ready ").await;
    session.session_id
}

async fn busy(c: &mut Client, id: SessionId) {
    c.input(id, "busy\r").await;
    c.expect(|m| matches!(m, ServerMsg::Signals { session_id, title, .. } if *session_id == id && title.as_deref() == Some(BUSY_TITLE))).await;
}

/// Every trigger heard within `wait` (bounded), the rest of the stream kept going.
async fn triggers_within(c: &mut Client, wait: Duration) -> Vec<(SessionId, TriggerKind)> {
    let deadline = tokio::time::Instant::now() + wait;
    let mut out = Vec::new();
    while let Ok(f) = tokio::time::timeout_at(deadline, c.next()).await {
        match f {
            Frame::Msg(ServerMsg::Trigger { session_id, kind, .. }) => out.push((session_id, kind)),
            Frame::Output(sid, data) => c.record(sid, &data),
            Frame::Closed => panic!("closed"),
            Frame::Msg(_) => {}
        }
    }
    out
}

async fn wait_posts(got: &Arc<Mutex<Vec<(String, String)>>>, n: usize) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while got.lock().unwrap().len() < n {
        assert!(Instant::now() < deadline, "the loopback ntfy had {} requests, not {n}", got.lock().unwrap().len());
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Neither the marker nor the token: what a body and a reply must never hold.
fn no_marker(bytes: &[u8], what: &str) {
    no_needles(bytes, what, &[MARKER, TOKEN]);
}

/// The token alone: what Kaava's files must never hold. (The marker is in the tabs' folders, which
/// Kaava keeps as their sessions' folders: that is not a push's to say.)
fn no_token(bytes: &[u8], what: &str) {
    no_needles(bytes, what, &[TOKEN]);
}

fn no_needles(bytes: &[u8], what: &str, needles: &[&str]) {
    for &needle in needles {
        let utf16: Vec<u8> = needle.encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert!(!bytes.windows(needle.len()).any(|w| w == needle.as_bytes()), "{needle} is in {what}");
        assert!(!bytes.windows(utf16.len()).any(|w| w == &utf16[..]), "{needle} is in {what} (UTF-16)");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn triggers_reach_ntfy_with_minimal_words_and_nothing_else() {
    let dir = tempfile::tempdir().unwrap();
    let (state, claude, bin) = (dir.path().join("state"), dir.path().join("claude"), dir.path().join("bin"));
    // The tabs' folders carry the marker above their project's own name.
    let shop = dir.path().join(format!("{MARKER}-home")).join(MARKER).join("Shop");
    let other = dir.path().join(format!("{MARKER}-home")).join("Other");
    for d in [&state, &claude.join("sessions"), &claude.join("projects"), &bin, &shop, &other] {
        std::fs::create_dir_all(d).unwrap();
    }
    let fake = bin.join("claude.exe");
    std::fs::copy(FAKE, &fake).unwrap();
    std::fs::write(format!("{}.claude-dir", fake.display()), claude.to_string_lossy().as_bytes()).unwrap();
    let (port, got, server) = ntfy_server().await;
    let _stop = StopOnDrop(state.clone());
    let (child, ep) = start(&state, &fake, &claude);

    let mut c = Client::connect_raw(ep.port).await;
    c.send(&ClientMsg::Hello { token: ep.token.clone(), role: None }).await;
    let ServerMsg::Welcome { features, .. } = c.expect(|m| matches!(m, ServerMsg::Welcome { .. })).await else { unreachable!() };
    assert!(features.iter().any(|f| f == FEATURE_PUSH) && features.iter().any(|f| f == FEATURE_TRIGGERS), "{features:?}");
    c.send(&ClientMsg::WatchSignals).await;
    c.send(&ClientMsg::WatchTriggers).await;
    c.send(&ClientMsg::WatchTriggers).await; // a second one is ignored: no trigger told twice

    // ntfy on, at the loopback server, with an access token.
    c.send(&ClientMsg::PushSave { channel: PushEdit { kind: PushKind::Ntfy, on: true, level: PushLevel::Minimal, url: Some(format!("http://127.0.0.1:{port}")), header: None, new_topic: false, quiet: None } }).await;
    c.send(&ClientMsg::PushKey { kind: PushKind::Ntfy, slot: PushKeySlot::Token, value: Some(SecretText::new(TOKEN.into())) }).await;
    let ServerMsg::PushChannels { channels } = c.expect(|m| matches!(m, ServerMsg::PushChannels { channels } if channels.iter().any(|ch| ch.kind == PushKind::Ntfy && ch.on && ch.key_set))).await else { unreachable!() };
    no_marker(serde_json::to_string(&channels).unwrap().as_bytes(), "a push_channels reply");
    let topic = channels.iter().find(|ch| ch.kind == PushKind::Ntfy).unwrap().topic.clone().unwrap();

    // A turn in Shop, its prompt and screen holding the marker: Done.
    let a = spawn(&mut c, &shop).await;
    c.input(a, &format!("{MARKER} please fix the build\r")).await;
    c.output_until(a, &format!("fake-claude prompt {MARKER}")).await;
    busy(&mut c, a).await;
    c.input(a, "idle\r").await;
    let ServerMsg::Trigger { kind, .. } = c.expect(|m| matches!(m, ServerMsg::Trigger { session_id, .. } if *session_id == a)).await else { unreachable!() };
    assert_eq!(kind, TriggerKind::Done);
    wait_posts(&got, 1).await;

    // A crash in Other: Failed.
    let b = spawn(&mut c, &other).await;
    c.input(b, "die\r").await;
    let ServerMsg::Trigger { kind, .. } = c.expect(|m| matches!(m, ServerMsg::Trigger { session_id, .. } if *session_id == b)).await else { unreachable!() };
    assert_eq!(kind, TriggerKind::Failed);
    wait_posts(&got, 2).await;

    // A tab Kaava kills mid-turn raises nothing.
    let d = spawn(&mut c, &other).await;
    busy(&mut c, d).await;
    c.send(&ClientMsg::Kill { session_id: d }).await;
    // Every trigger is kept on the way to its exit (one told before `exited` would be missed by
    // `expect`), and for 1.5 s after it.
    let mut heard = Vec::new();
    let deadline = tokio::time::Instant::now() + common::T;
    let exit_code = loop {
        match tokio::time::timeout_at(deadline, c.next()).await.expect("no exit in time") {
            Frame::Msg(ServerMsg::Trigger { session_id, kind, .. }) => heard.push((session_id, kind)),
            Frame::Msg(ServerMsg::Exited { session_id, exit_code, .. }) if session_id == d => break exit_code,
            Frame::Output(sid, data) => c.record(sid, &data),
            Frame::Closed => panic!("closed"),
            Frame::Msg(_) => {}
        }
    };
    heard.extend(triggers_within(&mut c, Duration::from_millis(1500)).await);
    assert!(heard.is_empty(), "after the kill: {heard:?}");
    // The kill's exit is a failure's code: only Kaava's mark keeps it quiet.
    assert!(exit_code.is_some_and(|c| c != 0), "the killed tab exited {exit_code:?}: the test would pass without the mark");

    let posts = got.lock().unwrap().clone();
    assert_eq!(posts.len(), 2, "{posts:?}");
    assert_eq!(posts[0].1, format!(r#"{{"topic":"{topic}","title":"Kaava","message":"Shop · a tab Done"}}"#));
    assert_eq!(posts[1].1, format!(r#"{{"topic":"{topic}","title":"Kaava","message":"Other · a tab failed","priority":4}}"#));
    for (head, body) in &posts {
        no_marker(body.as_bytes(), "a body sent");
        assert!(head.lines().any(|l| l.eq_ignore_ascii_case(&format!("authorization: Bearer {TOKEN}"))), "{head}");
        assert!(head.starts_with("POST / HTTP/1.1"), "{head}");
    }

    drop(c);
    assert!(stop(&state).status.success());
    let mut child = child;
    let deadline = Instant::now() + START;
    while child.try_wait().unwrap().is_none() {
        assert!(Instant::now() < deadline, "the supervisor did not exit");
        std::thread::sleep(Duration::from_millis(50));
    }
    server.abort();
    for f in ["state.db", "state.db-wal", "state.db-shm", "supervisor.log"] {
        no_token(&std::fs::read(state.join(f)).unwrap_or_default(), f);
    }
}
