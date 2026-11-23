mod common;

use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use common::{Client, Frame, T};
use kaava_ipc::{ClientMsg, Program, ServerMsg, SessionId};
use kaava_supervisor::{
    server::{MAX_MESSAGE_BYTES, ServerConfig, serve_with},
    session::{Backlog, HiddenPolicy, SessionManager},
};
use serde_json::Value;
use tokio::{net::TcpListener, sync::Notify, task::JoinHandle};
use tokio_tungstenite::tungstenite::{self, Message};

const TOKEN: &str = "secret";
const SCROLLBACK: usize = 1 << 20;
const FLOOD: &str = env!("CARGO_BIN_EXE_kaava-test-flood");
/// The PTY reader's read size: the largest single chunk of output.
const MAX_CHUNK: usize = 64 * 1024;

/// A server on an ephemeral loopback port. Kills every session when the test ends, pass or fail,
/// so no shell outlives its test.
struct Server {
    port: u16,
    manager: Arc<SessionManager>,
    task: Option<JoinHandle<anyhow::Result<()>>>,
    /// Each authenticated connection's output backlog, in connection order.
    backlogs: Arc<Mutex<Vec<Arc<Backlog>>>>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.manager.kill_all();
    }
}

impl Server {
    fn backlog(&self, nth: usize) -> Arc<Backlog> {
        Arc::clone(&self.backlogs.lock().unwrap()[nth])
    }
}

async fn start_with_config(token: &str, config: ServerConfig) -> Server {
    start_with_manager(token, config, SessionManager::new(SCROLLBACK)).await
}

/// With hidden tabs streamed and held by `policy`, and a scrollback of `scrollback` bytes.
async fn start_with_policy(policy: HiddenPolicy, scrollback: usize) -> Server {
    start_with_manager(TOKEN, ServerConfig::default(), SessionManager::with_policy(scrollback, policy)).await
}

async fn start_with_manager(token: &str, config: ServerConfig, manager: SessionManager) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    common::bundled_conpty();
    let manager = Arc::new(manager);
    let backlogs = Arc::default();
    let config = ServerConfig { backlogs: Some(Arc::clone(&backlogs)), ..config };
    let task = tokio::spawn(serve_with(listener, token.into(), Arc::clone(&manager), Arc::new(Notify::new()), config));
    Server { port, manager, task: Some(task), backlogs }
}

async fn start_with(token: &str) -> Server {
    start_with_config(token, ServerConfig::default()).await
}

async fn start() -> Server {
    start_with(TOKEN).await
}

#[tokio::test]
async fn wrong_token_gets_unauthorized_and_is_disconnected() {
    let srv = start().await;
    let mut c = Client::connect_raw(srv.port).await;
    c.send(&ClientMsg::Hello { token: "nope".into() }).await;
    match c.next().await {
        Frame::Msg(ServerMsg::Error { message }) => assert_eq!(message, "unauthorized"),
        other => panic!("expected an unauthorized error, got {other:?}"),
    }
    assert!(matches!(c.next().await, Frame::Closed));
}

#[tokio::test]
async fn commands_before_hello_are_unauthorized() {
    let srv = start().await;
    let mut c = Client::connect_raw(srv.port).await;
    c.send(&ClientMsg::List).await;
    match c.next().await {
        Frame::Msg(ServerMsg::Error { message }) => assert_eq!(message, "unauthorized"),
        other => panic!("expected an unauthorized error, got {other:?}"),
    }
    assert!(matches!(c.next().await, Frame::Closed));
}

/// A missing, empty, near-miss or wrongly framed token never gets as far as a session: the spawn
/// sent after it is not carried out.
#[tokio::test]
async fn missing_or_malformed_tokens_are_rejected_before_any_session_access() {
    let srv = start().await;
    let firsts = [
        Message::Text(r#"{"type":"hello"}"#.into()),
        Message::Text(r#"{"type":"hello","token":""}"#.into()),
        Message::Text(r#"{"type":"hello","token":"secre"}"#.into()),
        Message::Text(r#"{"type":"hello","token":"secret "}"#.into()),
        Message::Text(r#"{"type":"hello","token":"SECRET"}"#.into()),
        Message::Text("not json".into()),
        // The right hello, but as a binary frame.
        Message::Binary(br#"{"type":"hello","token":"secret"}"#.to_vec().into()),
    ];
    for first in firsts {
        let shown = format!("{first:?}");
        let mut c = Client::connect_raw(srv.port).await;
        c.send_raw(first).await;
        c.send(&ClientMsg::Spawn { program: Program::Shell, cwd: None, cols: 80, rows: 24 }).await;
        match c.next().await {
            Frame::Msg(ServerMsg::Error { message }) => assert_eq!(message, "unauthorized", "{shown}"),
            other => panic!("{shown}: expected an unauthorized error, got {other:?}"),
        }
        assert!(matches!(c.next().await, Frame::Closed), "{shown}: connection left open");
    }
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(srv.manager.list().is_empty(), "a session was spawned without authentication: {:?}", srv.manager.list());
}

/// The frontend builds its messages from the same fixture (Task 10), so the server must accept
/// every fixture message exactly as written there.
#[tokio::test]
async fn server_understands_every_message_of_the_shared_fixture() {
    let mut srv = start_with("t0k").await; // the fixture's token
    let fixture: Value = serde_json::from_str(include_str!("../../kaava-ipc/fixtures/client_msgs.json")).unwrap();
    let entries: Vec<(String, Value)> =
        fixture.as_array().unwrap().iter().map(|e| (e["name"].as_str().unwrap().to_string(), e["json"].clone())).collect();
    let get = |name: &str| entries.iter().find(|(n, _)| n == name).unwrap_or_else(|| panic!("fixture has no {name}")).1.clone();
    let mut sent = BTreeSet::new();
    let mut c = Client::connect_raw(srv.port).await;
    async fn send(c: &mut Client, sent: &mut BTreeSet<String>, name: &str, json: Value) {
        sent.insert(name.to_string());
        c.send_raw(Message::Text(json.to_string().into())).await;
    }

    send(&mut c, &mut sent, "hello", get("hello")).await;
    match c.next().await {
        Frame::Msg(ServerMsg::Welcome { supervisor_version, features }) => {
            assert_eq!(supervisor_version, env!("CARGO_PKG_VERSION"));
            assert_eq!(features, [kaava_ipc::FEATURE_FOCUS, kaava_ipc::FEATURE_KITTY, kaava_ipc::FEATURE_PAUSE, kaava_ipc::FEATURE_SNAPSHOT]);
        }
        other => panic!("expected welcome, got {other:?}"),
    }
    send(&mut c, &mut sent, "hello", get("hello")).await;
    assert_eq!(c.expect_error().await, "already authenticated");

    send(&mut c, &mut sent, "list", get("list")).await;
    assert_eq!(c.expect(|m| matches!(m, ServerMsg::Sessions { .. })).await, ServerMsg::Sessions { sessions: vec![] });

    // The fixture's messages address session 3, which does not exist. Each must reach its handler
    // (not fail to parse); detaching from a session one is not attached to is a no-op.
    for name in ["attach", "detach", "input", "resize", "kill", "pause", "resume"] {
        send(&mut c, &mut sent, name, get(name)).await;
        if name != "detach" {
            assert_eq!(c.expect_error().await, "no session 3", "{name}");
        }
    }

    // `spawn` as written would start Claude in C:\work; point it at a missing directory instead so
    // the test starts nothing, and check the request got as far as validating that directory.
    let mut spawn = get("spawn");
    spawn["cwd"] = Value::String(r"C:\no\such\dir\kaava-fixture".into());
    send(&mut c, &mut sent, "spawn", spawn).await;
    let err = c.expect_error().await;
    assert!(err.contains("does not exist") && err.contains("kaava-fixture"), "{err}");

    send(&mut c, &mut sent, "spawn_no_cwd", get("spawn_no_cwd")).await;
    let ServerMsg::Spawned { session } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
    assert_eq!((session.program, session.alive), (Program::Shell, true));

    // `focus` gets no reply, not even an error for a session that does not exist: the next
    // message is the reply to the `list` after it.
    send(&mut c, &mut sent, "focus", get("focus")).await;
    c.send(&ClientMsg::List).await;
    match c.next().await {
        Frame::Msg(ServerMsg::Sessions { .. }) => {}
        other => panic!("focus was answered: {other:?}"),
    }

    send(&mut c, &mut sent, "shutdown", get("shutdown")).await;
    let served = tokio::time::timeout(T, srv.task.take().unwrap()).await.expect("serve did not return after shutdown");
    served.unwrap().unwrap();
    let deadline = Instant::now() + T;
    while srv.manager.list().iter().any(|s| s.alive) {
        assert!(Instant::now() < deadline, "shutdown left sessions running: {:?}", srv.manager.list());
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    let all: BTreeSet<String> = entries.iter().map(|(n, _)| n.clone()).collect();
    assert_eq!(sent, all, "every fixture message must be exercised");
}

#[tokio::test]
async fn spawn_in_missing_directory_reports_an_error() {
    let srv = start().await;
    let mut c = Client::connect(srv.port, TOKEN).await;
    c.send(&ClientMsg::Spawn { program: Program::Shell, cwd: Some(r"C:\no\such\dir\kaava".into()), cols: 80, rows: 24 }).await;
    match c.next().await {
        Frame::Msg(ServerMsg::Error { message }) => assert!(message.contains("does not exist"), "{message}"),
        other => panic!("expected an error, got {other:?}"),
    }
}

#[tokio::test]
async fn session_outlives_its_client_and_replays_history_on_reattach() {
    let srv = start().await;

    let mut a = Client::connect(srv.port, TOKEN).await;
    let id = a.spawn_shell().await;
    a.attach(id).await;
    a.run_marker(id, "kaava-", "e2e").await;
    // Native parity: the session sees Kaava's TERM_PROGRAM.
    a.input(id, "Write-Output ('tp=' + $env:TERM_PROGRAM)\r").await;
    a.output_until(id, "tp=kaava").await;
    assert_eq!(srv.manager.subscriber_count(id), 1);
    a.close().await;
    // Only once the server has handled the disconnect does anything below prove survival.
    let deadline = Instant::now() + T;
    while srv.manager.subscriber_count(id) != 0 {
        assert!(Instant::now() < deadline, "the server never handled the client's disconnect");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    let mut b = Client::connect(srv.port, TOKEN).await;
    b.send(&ClientMsg::List).await;
    let ServerMsg::Sessions { sessions } = b.expect(|m| matches!(m, ServerMsg::Sessions { .. })).await else { unreachable!() };
    assert!(sessions.iter().any(|s| s.session_id == id && s.alive), "{sessions:?}");

    b.send(&ClientMsg::Attach { session_id: id }).await;
    b.expect(|m| matches!(m, ServerMsg::Attached { .. })).await;
    b.output_until(id, "kaava-e2e").await; // replay only: b never sent input
    b.output_until(id, "tp=kaava").await;
    // The replay could come from a dead session's scrollback; a new command proves it is alive.
    b.run_marker(id, "still-", "alive").await;

    b.send(&ClientMsg::Kill { session_id: id }).await;
    let ServerMsg::Exited { session_id, .. } = b.expect(|m| matches!(m, ServerMsg::Exited { .. })).await else { unreachable!() };
    assert_eq!(session_id, id);
}

/// Attach is atomic: `Attached`, then the history as one replay frame, then the live stream, with
/// nothing lost or repeated at the seam.
#[tokio::test]
async fn attach_sends_attached_then_the_replay_then_live_output() {
    let srv = start().await;
    let mut a = Client::connect(srv.port, TOKEN).await;
    let id = a.spawn_shell().await;
    a.attach(id).await;
    a.run_marker(id, "kaava-", "history").await;

    let mut b = Client::connect(srv.port, TOKEN).await;
    b.send(&ClientMsg::Attach { session_id: id }).await;
    match b.next().await {
        Frame::Msg(ServerMsg::Attached { session, .. }) => assert!(session.session_id == id && session.alive, "{session:?}"),
        other => panic!("expected attached first, got {other:?}"),
    }
    let replay = match b.next().await {
        Frame::Output(sid, data) => {
            assert_eq!(sid, id);
            String::from_utf8_lossy(&data).into_owned()
        }
        other => panic!("expected the replay frame right after attached, got {other:?}"),
    };
    assert!(replay.contains("kaava-history"), "replay frame lacks the history: {replay}");
    b.run_marker(id, "kaava-", "live").await;
    a.output_until(id, "kaava-live").await;
    let all = format!("{replay}{}", b.output(id));
    assert_eq!(all.matches("kaava-history").count(), 1, "history repeated after the replay: {all}");
    assert_eq!(all.matches("kaava-live").count(), 1, "live output missing or repeated: {all}");
}

/// `Exited` reaches attached clients; a client attaching afterwards gets the history and the
/// exit too (sent by the server: the session's own `Exited` went out before it attached), and
/// the connection stays usable after a session's stream ends.
#[tokio::test]
async fn exit_is_delivered_live_and_to_clients_attaching_later() {
    let srv = start().await;
    let mut a = Client::connect(srv.port, TOKEN).await;
    let id = a.spawn_shell().await;
    a.attach(id).await;
    a.run_marker(id, "kaava-", "before-exit").await;
    a.input(id, "exit 7\r").await;
    assert_eq!(
        a.expect(|m| matches!(m, ServerMsg::Exited { .. })).await,
        ServerMsg::Exited { session_id: id, exit_code: Some(7) }
    );

    let mut b = Client::connect(srv.port, TOKEN).await;
    b.send(&ClientMsg::Attach { session_id: id }).await;
    let ServerMsg::Attached { session, .. } = b.expect(|m| matches!(m, ServerMsg::Attached { .. })).await else { unreachable!() };
    assert!(!session.alive && session.exit_code == Some(7), "{session:?}");
    assert_eq!(
        b.expect(|m| matches!(m, ServerMsg::Exited { .. })).await,
        ServerMsg::Exited { session_id: id, exit_code: Some(7) }
    );
    assert!(b.output(id).contains("kaava-before-exit"), "history was not replayed before the exit");

    // Removing the exited session ends nothing else: both connections still answer.
    b.send(&ClientMsg::Kill { session_id: id }).await;
    b.send(&ClientMsg::List).await;
    assert_eq!(b.expect(|m| matches!(m, ServerMsg::Sessions { .. })).await, ServerMsg::Sessions { sessions: vec![] });
    a.send(&ClientMsg::List).await;
    assert_eq!(a.expect(|m| matches!(m, ServerMsg::Sessions { .. })).await, ServerMsg::Sessions { sessions: vec![] });
}

/// Re-attaching right after `Exited` replays the history and the exit again; it is never refused
/// as a duplicate because the previous attachment's stream had not wound down yet. A re-attach
/// supersedes what the previous attachment still had queued, so the client sees whole
/// `Attached`, replay, `Exited` sequences and ends on the latest.
#[tokio::test]
async fn reattach_right_after_exit_is_never_refused() {
    let srv = start().await;
    let mut c = Client::connect(srv.port, TOKEN).await;
    let id = c.spawn_shell().await;
    c.attach(id).await;
    c.run_marker(id, "kaava-", "pre-exit").await;
    c.input(id, "exit 3\r").await;
    let exited = ServerMsg::Exited { session_id: id, exit_code: Some(3) };
    assert_eq!(c.expect(|m| matches!(m, ServerMsg::Exited { .. })).await, exited);
    for round in 0..10 {
        // Back to back: the server reads both before the first attachment's stream has ended.
        c.send(&ClientMsg::Attach { session_id: id }).await;
        c.send(&ClientMsg::Attach { session_id: id }).await;
        c.send(&ClientMsg::List).await;
        let mut seen = Vec::new(); // 'A' attached, 'R' replay, 'E' exited
        loop {
            match c.next().await {
                Frame::Msg(ServerMsg::Attached { session, .. }) => {
                    assert!(!session.alive && session.exit_code == Some(3), "{session:?}");
                    seen.push('A');
                }
                Frame::Output(sid, data) => {
                    assert_eq!(sid, id);
                    assert!(String::from_utf8_lossy(&data).contains("kaava-pre-exit"), "not the replay");
                    seen.push('R');
                }
                Frame::Msg(m) if m == exited => seen.push('E'),
                Frame::Msg(ServerMsg::Sessions { .. }) => break,
                other => panic!("round {round}: unexpected {other:?}"),
            }
        }
        let seen: String = seen.into_iter().collect();
        assert!(matches!(seen.as_str(), "ARE" | "AREARE"), "round {round}: {seen}");
    }
}

/// Typing sends one message per keystroke; they must reach the program in order.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn keystrokes_sent_one_message_each_arrive_in_order() {
    let srv = start().await;
    let mut c = Client::connect(srv.port, TOKEN).await;
    let id = c.spawn_shell().await;
    c.attach(id).await;
    c.run_marker(id, "kaava-", "ready").await;
    let tail = "abcdefghijklmnopqrstuvwxyz0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ";
    for ch in format!("Write-Output ('ord-' + '{tail}')\r").chars() {
        c.input(id, &ch.to_string()).await;
    }
    c.output_until(id, &format!("ord-{tail}")).await;
}

#[tokio::test]
async fn several_clients_share_a_session_and_detach_independently() {
    let srv = start().await;
    let mut a = Client::connect(srv.port, TOKEN).await;
    let mut b = Client::connect(srv.port, TOKEN).await;
    let id = a.spawn_shell().await;
    a.attach(id).await;
    b.attach(id).await;

    // Input from either client reaches the session; output reaches both.
    a.run_marker(id, "from-", "a").await;
    b.output_until(id, "from-a").await;
    b.run_marker(id, "from-", "b").await;
    a.output_until(id, "from-b").await;

    // A second attach on the same connection is refused instead of doubling the stream.
    b.send(&ClientMsg::Attach { session_id: id }).await;
    assert_eq!(b.expect_error().await, format!("already attached to session {id}"));

    // After a detaches, b still gets output and a gets none.
    a.send(&ClientMsg::Detach { session_id: id }).await;
    a.send(&ClientMsg::List).await;
    a.expect(|m| matches!(m, ServerMsg::Sessions { .. })).await; // the detach has been handled
    let before = a.output(id).len();
    b.run_marker(id, "after-", "detach").await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    a.send(&ClientMsg::List).await;
    a.expect(|m| matches!(m, ServerMsg::Sessions { .. })).await;
    assert_eq!(a.output(id).len(), before, "a detached client still receives output: {:?}", &a.output(id)[before..]);

    // A client disconnecting does not disturb the others.
    a.close().await;
    b.run_marker(id, "after-", "close").await;
    b.send(&ClientMsg::Kill { session_id: id }).await;
    let ServerMsg::Exited { session_id, .. } = b.expect(|m| matches!(m, ServerMsg::Exited { .. })).await else { unreachable!() };
    assert_eq!(session_id, id);
}

/// ConPTY takes input at about 1 MB/s, so an 8 MiB paste keeps a write busy for seconds. That
/// must not hold up this connection's other requests or another session's input and output.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_huge_paste_stalls_neither_the_connection_nor_other_sessions() {
    let srv = start().await;
    let mut c = Client::connect(srv.port, TOKEN).await;
    let busy = c.spawn_shell().await;
    let other = c.spawn_shell().await;
    c.attach(other).await;
    c.run_marker(other, "kaava-", "warm").await;

    let paste = "a".repeat(8 << 20);
    let t0 = Instant::now();
    c.input(busy, &paste).await;
    c.input(other, "Write-Output ('kaava-' + 'responsive')\r").await;
    c.send(&ClientMsg::List).await;
    c.expect(|m| matches!(m, ServerMsg::Sessions { .. })).await;
    let listed = t0.elapsed();
    c.output_until(other, "kaava-responsive").await;
    let echoed = t0.elapsed();
    assert!(listed < Duration::from_millis(1500), "list answered {listed:?} after the paste");
    assert!(echoed < Duration::from_secs(3), "other session answered {echoed:?} after the paste");
}

/// Reads `c` on a task of its own (so it keeps up while the test does other things) until
/// session `id` exits, recording its output. Returns the client and how many `Attached` for `id`
/// it saw meanwhile.
fn record_until_exit(mut c: Client, id: SessionId) -> JoinHandle<(Client, usize)> {
    tokio::spawn(async move {
        let mut attached = 0;
        loop {
            match c.next().await {
                Frame::Output(sid, data) => c.record(sid, &data),
                Frame::Msg(ServerMsg::Attached { session, .. }) if session.session_id == id => attached += 1,
                Frame::Msg(ServerMsg::Exited { session_id, .. }) if session_id == id => return (c, attached),
                Frame::Msg(ServerMsg::Error { message }) => panic!("supervisor error: {message}"),
                Frame::Msg(_) => {}
                Frame::Closed => panic!("closed before session {id} exited"),
            }
        }
    })
}

/// Whether `replay` followed by `live` appears in `stream` exactly as one contiguous run: the seam
/// between them loses and repeats nothing.
fn is_contiguous_in(stream: &[u8], replay: &[u8], live: &[u8]) -> bool {
    let seg = [replay, live].concat();
    // Flood lines are numbered, so the end of a replay occurs once in the stream.
    let needle = &replay[replay.len().saturating_sub(256)..];
    stream
        .windows(needle.len())
        .enumerate()
        .filter(|(_, w)| *w == needle)
        .filter_map(|(at, _)| (at + needle.len()).checked_sub(replay.len()))
        .any(|start| stream[start..].starts_with(&seg))
}

async fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + T;
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting until {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// A client that stops reading while its session floods: what the supervisor queues for it stays
/// within the cap (the session is overrun, not buffered), the PTY and the other client carry on,
/// and once it reads again it gets `Attached`, the scrollback as a replay, and a live stream that
/// continues the replay byte for byte.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stalled_client_is_bounded_then_resynced_and_other_clients_are_unaffected() {
    const CAP: usize = 4 << 20;
    let config = ServerConfig { max_queued_output: CAP, resync_below: 1 << 20, ..ServerConfig::default() };
    let srv = start_with_config(TOKEN, config).await;
    let mut fast = Client::connect(srv.port, TOKEN).await;
    let mut slow = Client::connect(srv.port, TOKEN).await;
    let (fast_backlog, slow_backlog) = (srv.backlog(0), srv.backlog(1));
    let id = fast.spawn_shell().await;
    fast.attach(id).await;
    slow.attach(id).await;
    fast.run_marker(id, "kaava-", "ready").await;
    slow.output_until(id, "kaava-ready").await;
    let fast = record_until_exit(fast, id);

    // From here on `slow` sends but does not read.
    slow.input(id, &format!("& '{FLOOD}'\r")).await;
    wait_until("the stalled client is overrun", || slow_backlog.overruns() > 0).await;
    tokio::time::sleep(Duration::from_secs(1)).await; // the flood goes on; nothing more may queue
    // Live output is held to the cap; a resync's replay (one scrollback) may sit on top of it.
    let peak = slow_backlog.peak();
    assert!(peak <= CAP + SCROLLBACK + MAX_CHUNK, "{peak} bytes queued for a stalled client (cap {CAP})");

    // Reading again. Segment 0: what was sent before the overrun; then one per `Attached`, each
    // starting with its replay.
    let mut segments: Vec<(Vec<u8>, Vec<u8>)> = vec![(Vec::new(), slow.raw(id).to_vec())];
    let mut killed = false;
    loop {
        match slow.next().await {
            Frame::Output(sid, data) => {
                assert_eq!(sid, id);
                let resynced = segments.len() > 1;
                let (replay, live) = segments.last_mut().unwrap();
                if resynced && replay.is_empty() {
                    *replay = data; // the first frame after `Attached`
                } else {
                    live.extend_from_slice(&data);
                }
            }
            Frame::Msg(ServerMsg::Attached { session, .. }) => {
                assert!(session.session_id == id && session.alive, "{session:?}");
                segments.push((Vec::new(), Vec::new()));
            }
            Frame::Msg(ServerMsg::Exited { session_id, .. }) if session_id == id => break,
            Frame::Msg(ServerMsg::Error { message }) => panic!("supervisor error: {message}"),
            Frame::Msg(_) => {}
            Frame::Closed => panic!("closed before the session exited"),
        }
        if !killed && segments.len() > 1 && segments.last().unwrap().1.len() > 1 << 20 {
            slow.send(&ClientMsg::Kill { session_id: id }).await;
            killed = true;
        }
    }
    let (fast, fast_resyncs) = fast.await.unwrap();
    let stream = fast.raw(id);

    assert!(segments.len() >= 2, "no resync after the overrun");
    assert!(stream.starts_with(&segments[0].1), "output sent before the overrun is not the start of the stream");
    for (i, (replay, live)) in segments.iter().enumerate().skip(1) {
        assert!(!replay.is_empty() && replay.len() <= SCROLLBACK, "resync {i}: replay of {} bytes", replay.len());
        assert!(is_contiguous_in(stream, replay, live), "resync {i}: replay + live is not a contiguous part of the stream");
    }
    let (replay, live) = segments.last().unwrap();
    assert!(stream.ends_with(&[&replay[..], live].concat()), "after the last resync the stream did not continue byte for byte to the exit");

    assert_eq!((fast_resyncs, fast_backlog.overruns()), (0, 0), "the client that kept up was disturbed");
    wait_until("every queued byte is released", || slow_backlog.queued() == 0 && fast_backlog.queued() == 0).await;
}

/// A client that says which tab it shows falls behind a hidden flood: the flood is overrun, not
/// the visible session, and it is not resynced while it keeps flooding (each resync would send its
/// whole scrollback ahead of the visible session's echo, only to be overrun again). Once the
/// client shows it, it is resynced at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hidden_flood_is_resynced_once_shown_not_while_it_floods() {
    let config = ServerConfig { max_queued_output: 1 << 20, resync_below: 256 << 10, max_queue_age: Duration::from_millis(200), ..ServerConfig::default() };
    let srv = start_with_config(TOKEN, config).await;
    let mut c = Client::connect(srv.port, TOKEN).await;
    let backlog = srv.backlog(0);
    let (visible, flood) = (c.spawn_shell().await, c.spawn_shell().await);
    c.attach(visible).await;
    c.attach(flood).await;
    c.send(&ClientMsg::Focus { session_id: visible }).await;
    c.run_marker(visible, "kaava-", "visible").await;
    c.run_marker(flood, "kaava-", "flood").await;

    // From here until the overrun the client does not read.
    c.input(flood, &format!("& '{FLOOD}'\r")).await;
    wait_until("the hidden flood is overrun", || backlog.overruns() > 0).await;

    // Reading again, for a while: the flood goes on, and its tab must not be reset meanwhile.
    let mut attached = Vec::new();
    let until = tokio::time::Instant::now() + Duration::from_millis(1500);
    while let Ok(frame) = tokio::time::timeout_at(until, c.next()).await {
        match frame {
            Frame::Msg(ServerMsg::Attached { session, .. }) => attached.push(session.session_id),
            Frame::Msg(ServerMsg::Error { message }) => panic!("supervisor error: {message}"),
            Frame::Closed => panic!("closed"),
            _ => {}
        }
    }
    assert!(srv.manager.is_alive(flood), "the flood ended: the test did not exercise a flood");
    assert_eq!(attached, Vec::<SessionId>::new(), "resynced while it was hidden and flooding");
    c.run_marker(visible, "kaava-", "still-live").await;

    // Shown: resynced at once.
    c.send(&ClientMsg::Focus { session_id: flood }).await;
    c.expect(|m| matches!(m, ServerMsg::Attached { session, .. } if session.session_id == flood)).await;
    c.send(&ClientMsg::Kill { session_id: flood }).await;
}

/// A busy tab, overrun while hidden behind a slow client, is shown. It is resynced, and its
/// replay (a whole scrollback) takes about a second to write at the client's 1 MiB/s, while the
/// session writes half as much again. That output waits behind the replay longer than the age
/// bound, but the tab must then stream: exactly one resync, not one every time a replay drains.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_busy_tab_shown_after_an_overrun_streams_after_one_replay_behind_a_slow_client() {
    const RATE: f64 = 1024.0 * 1024.0; // the client reads 1 MiB/s
    let config = ServerConfig { max_queued_output: 4 << 20, resync_below: 256 << 10, max_queue_age: Duration::from_millis(100), ..ServerConfig::default() };
    let srv = start_with_config(TOKEN, config).await;
    let mut c = Client::connect(srv.port, TOKEN).await;
    let backlog = srv.backlog(0);
    let (visible, busy) = (c.spawn_shell().await, c.spawn_shell().await);
    c.attach(visible).await;
    c.attach(busy).await;
    c.send(&ClientMsg::Focus { session_id: visible }).await;
    c.run_marker(visible, "kaava-", "visible").await;
    c.run_marker(busy, "kaava-", "busy").await;

    // 512 KiB/s: more than a hidden session may write and be resynced (it is not quiet), half
    // what the client reads. The client does not read until the session is overrun and its
    // scrollback is full.
    c.input(busy, &format!("& '{FLOOD}' --kibps 512\r")).await;
    wait_until("the hidden busy session is overrun", || backlog.overruns() > 0).await;
    wait_until("its scrollback is full", || srv.manager.output_bytes(busy).unwrap() > 2 * SCROLLBACK as u64).await;
    let overruns = backlog.overruns();

    // Shown, and read at 1 MiB/s from here on.
    c.send(&ClientMsg::Focus { session_id: busy }).await;
    let start = tokio::time::Instant::now();
    let until = start + Duration::from_secs(6);
    let (mut read, mut resyncs, mut replay, mut live) = (0usize, 0, 0usize, 0usize);
    // (`timeout_at` alone never fires while a frame is always ready, as it is for a client behind.)
    while tokio::time::Instant::now() < until
        && let Ok(frame) = tokio::time::timeout_at(until, c.next()).await
    {
        match frame {
            Frame::Output(sid, data) => {
                read += data.len();
                if sid == busy && resyncs > 0 {
                    if replay == 0 { replay = data.len() } else { live += data.len() }
                }
            }
            Frame::Msg(ServerMsg::Attached { session, .. }) if session.session_id == busy => {
                resyncs += 1;
                (replay, live) = (0, 0);
            }
            Frame::Msg(ServerMsg::Error { message }) => panic!("supervisor error: {message}"),
            Frame::Closed => panic!("closed"),
            Frame::Msg(_) => {}
        }
        tokio::time::sleep_until(start + Duration::from_secs_f64(read as f64 / RATE)).await;
    }
    assert!(srv.manager.is_alive(busy), "the session ended: the test did not exercise a busy session");
    assert_eq!((resyncs, backlog.overruns() - overruns), (1, 0), "resyncs, and overruns after it was shown");
    assert!(replay > SCROLLBACK / 2, "the resync's replay was {replay} bytes: the scrollback was not full");
    assert!(live > 1 << 20, "only {live} bytes of live output after the replay: the tab is not streaming");
    c.send(&ClientMsg::Kill { session_id: busy }).await;
}

/// The quiet rule judges a hidden overrun session over a whole check window: a session that
/// writes nothing for a moment right after its overrun, but a lot over any window, is not quiet
/// and is not resynced while it is hidden. The sessions are looked at every 10 ms here, so a rule
/// that judged a session before a whole window had passed would see the pause, judge it quiet,
/// and resync it within it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hidden_session_is_judged_quiet_only_over_a_whole_check_window() {
    let config = ServerConfig {
        max_queued_output: 256 << 10,
        resync_below: 64 << 10,
        resync_check_every: Duration::from_millis(10),
        ..ServerConfig::default()
    };
    let srv = start_with_config(TOKEN, config).await;
    let mut c = Client::connect(srv.port, TOKEN).await;
    let backlog = srv.backlog(0);
    let (visible, busy) = (c.spawn_shell().await, c.spawn_shell().await);
    c.attach(visible).await;
    c.attach(busy).await;
    c.send(&ClientMsg::Focus { session_id: visible }).await;
    c.run_marker(visible, "kaava-", "visible").await;
    c.run_marker(busy, "kaava-", "busy").await;

    // A 3 MiB burst (overrun while the client does not read), 100 ms of nothing, then 128 KiB
    // every 100 ms: over any 250 ms window, several times what a quiet session may write.
    c.input(busy, &format!("& '{FLOOD}' --burst-kib 3072 --pause-ms 100 --pulse-kib 128 --every-ms 100\r")).await;
    wait_until("the hidden session is overrun", || backlog.overruns() > 0).await;
    let mut attached = 0;
    let until = tokio::time::Instant::now() + Duration::from_secs(3);
    while tokio::time::Instant::now() < until
        && let Ok(frame) = tokio::time::timeout_at(until, c.next()).await
    {
        match frame {
            Frame::Msg(ServerMsg::Attached { session, .. }) if session.session_id == busy => attached += 1,
            Frame::Msg(ServerMsg::Error { message }) => panic!("supervisor error: {message}"),
            Frame::Closed => panic!("closed"),
            _ => {}
        }
    }
    assert!(srv.manager.is_alive(busy), "the session ended: the test did not exercise it");
    let produced = srv.manager.output_bytes(busy).unwrap();
    assert!(produced > 4 << 20, "only {produced} bytes produced: the burst and the pulses did not all happen");
    assert_eq!(attached, 0, "resynced while it was hidden and writing hundreds of KiB a second");
    c.send(&ClientMsg::Kill { session_id: busy }).await;
}

/// Attaching while a session floods: `Attached` comes first, then the replay, then live output,
/// and the seam between replay and live output is byte-exact (nothing lost, repeated, or
/// reordered). Several attaches, each at a different point of the flood.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn attaching_during_a_flood_replays_then_streams_with_a_byte_exact_seam() {
    let srv = start().await;
    let mut recorder = Client::connect(srv.port, TOKEN).await;
    let id = recorder.spawn_shell().await;
    recorder.attach(id).await;
    recorder.run_marker(id, "kaava-", "ready").await;
    let recorder = record_until_exit(recorder, id);
    let mut ctl = Client::connect(srv.port, TOKEN).await;
    ctl.input(id, &format!("& '{FLOOD}'\r")).await;
    tokio::time::sleep(Duration::from_millis(500)).await;

    let mut seams = Vec::new();
    for i in 0..6 {
        let mut b = Client::connect(srv.port, TOKEN).await;
        b.send(&ClientMsg::Attach { session_id: id }).await;
        match b.next().await {
            Frame::Msg(ServerMsg::Attached { session, .. }) => assert!(session.session_id == id && session.alive, "{session:?}"),
            other => panic!("attach {i}: expected Attached before any output, got {other:?}"),
        }
        let replay = match b.next().await {
            Frame::Output(sid, data) if sid == id => data,
            other => panic!("attach {i}: expected the replay right after Attached, got {other:?}"),
        };
        let mut live = Vec::new();
        while live.len() < 256 << 10 {
            match b.next().await {
                Frame::Output(sid, data) if sid == id => live.extend_from_slice(&data),
                other => panic!("attach {i}: expected live output, got {other:?}"),
            }
        }
        seams.push((replay, live));
        b.close().await;
    }
    ctl.send(&ClientMsg::Kill { session_id: id }).await;
    let (recorder, _) = recorder.await.unwrap();
    let stream = recorder.raw(id);
    for (i, (replay, live)) in seams.iter().enumerate() {
        assert!(is_contiguous_in(stream, replay, live), "attach {i}: replay + live is not a contiguous part of the stream");
    }
}

/// What a client's terminal holds of one session, rebuilt from the frames as the UI handles them
/// (session.ts): every `Attached` starts over with the replay after it, except a catch-up, whose
/// frame is appended; live output is appended.
struct View {
    id: SessionId,
    bytes: Vec<u8>,
    /// An `Attached` came: whether the next frame is a catch-up.
    next_is_catch_up: Option<bool>,
    replays: usize,
    catch_ups: usize,
    /// Each catch-up's length.
    caught_up: Vec<usize>,
    activity: usize,
    exited: bool,
    /// Output frames for the session since the last `clear_counts`.
    frames: usize,
    /// Where in `bytes` live output went (the client's to answer), apart from replays and
    /// catch-ups.
    live: Vec<std::ops::Range<usize>>,
    /// Waits this long after each frame: a client slower than the stream, so that output queues
    /// up toward it and goes out merged.
    per_frame: Duration,
}

impl View {
    fn new(id: SessionId) -> Self {
        Self {
            id,
            bytes: Vec::new(),
            next_is_catch_up: None,
            replays: 0,
            catch_ups: 0,
            caught_up: Vec::new(),
            activity: 0,
            exited: false,
            frames: 0,
            live: Vec::new(),
            per_frame: Duration::ZERO,
        }
    }

    /// How many of `needle`'s occurrences in `bytes` end in live output.
    fn live_ends(&self, needle: &[u8], from: usize) -> usize {
        self.bytes
            .windows(needle.len())
            .enumerate()
            .filter(|&(at, w)| at >= from && w == needle && self.live.iter().any(|r| r.contains(&(at + needle.len() - 1))))
            .count()
    }

    fn take(&mut self, frame: Frame) {
        match frame {
            Frame::Output(sid, data) if sid == self.id => {
                self.frames += 1;
                match self.next_is_catch_up.take() {
                    Some(true) => {
                        self.catch_ups += 1;
                        self.caught_up.push(data.len());
                        self.bytes.extend_from_slice(&data);
                    }
                    Some(false) => {
                        self.replays += 1;
                        self.bytes = data;
                        self.live.clear();
                    }
                    None => {
                        self.live.push(self.bytes.len()..self.bytes.len() + data.len());
                        self.bytes.extend_from_slice(&data);
                    }
                }
            }
            Frame::Msg(ServerMsg::Attached { session, catch_up, .. }) if session.session_id == self.id => self.next_is_catch_up = Some(catch_up),
            Frame::Msg(ServerMsg::Activity { session_id }) if session_id == self.id => self.activity += 1,
            Frame::Msg(ServerMsg::Exited { session_id, .. }) if session_id == self.id => self.exited = true,
            Frame::Msg(ServerMsg::Error { message }) => panic!("supervisor error: {message}"),
            Frame::Closed => panic!("closed"),
            _ => {}
        }
    }

    /// Takes every frame `c` gets for `dur`.
    async fn read_for(&mut self, c: &mut Client, dur: Duration) {
        let deadline = tokio::time::Instant::now() + dur;
        // `timeout_at` returns a frame that is ready even past the deadline: a reader that always
        // has one waiting (a slow one) must look at the clock itself.
        while tokio::time::Instant::now() < deadline
            && let Ok(frame) = tokio::time::timeout_at(deadline, c.next()).await
        {
            self.take(frame);
            if !self.per_frame.is_zero() {
                tokio::time::sleep(self.per_frame).await;
            }
        }
    }
}

/// The seed of a test's pseudo-random choices: `KAAVA_TEST_SEED` if set (to run a failure again),
/// else a new one each run. Printed either way (cargo test shows it with a failure).
fn seed(test: &str) -> u64 {
    let seed = std::env::var("KAAVA_TEST_SEED").ok().and_then(|s| s.parse().ok()).unwrap_or_else(|| {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap();
        now.as_nanos() as u64
    }) | 1;
    println!("{test}: seed {seed} (KAAVA_TEST_SEED={seed} runs it again)");
    seed
}

/// xorshift64: the same "random" choices for the same seed.
struct Rng(u64);

impl Rng {
    /// Up to `n` ms.
    fn ms(&mut self, n: u64) -> Duration {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        Duration::from_millis(self.0 % n)
    }
}

const DA1: &[u8] = b"\x1b[c";
const DA1_REPLY_LEN: u64 = b"\x1b[?1;2c".len() as u64;

/// A tab paused and resumed again and again while its session streams (as a user flicking between
/// tabs), each pause holding it (`HiddenPolicy::ALWAYS_HOLD`): what its terminal ends up holding
/// is the session's stream exactly, byte for byte, with nothing lost or repeated across any pause,
/// whatever was in flight when it came. No resume is a replay of everything (the scrollback never
/// wraps), only catch-ups. The tab reads slower than the session writes, so output
/// queues up toward it and goes out merged (the position must follow the last chunk of each
/// merged frame). The pause lengths come from a seed, printed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pausing_and_resuming_a_streaming_tab_loses_and_repeats_nothing() {
    let mut rng = Rng(seed("pausing_and_resuming_a_streaming_tab_loses_and_repeats_nothing"));
    let srv = start_with_policy(HiddenPolicy::ALWAYS_HOLD, 64 << 20).await;
    let mut recorder = Client::connect(srv.port, TOKEN).await;
    let id = recorder.spawn_shell().await;
    recorder.attach(id).await;
    recorder.run_marker(id, "kaava-", "ready").await;
    let recorder = record_until_exit(recorder, id);
    let mut tab = Client::connect(srv.port, TOKEN).await;
    let mut view = View::new(id);
    view.per_frame = Duration::from_millis(4);
    tab.send(&ClientMsg::Focus { session_id: id }).await; // never overrun for age
    tab.send(&ClientMsg::Attach { session_id: id }).await;
    let mut ctl = Client::connect(srv.port, TOKEN).await;
    ctl.input(id, &format!("& '{FLOOD}' --kibps 1024\r")).await;
    view.read_for(&mut tab, Duration::from_millis(300)).await;
    const ROUNDS: usize = 25;
    for _ in 0..ROUNDS {
        tab.send(&ClientMsg::Pause { session_id: id }).await;
        view.read_for(&mut tab, rng.ms(80)).await; // what was in flight, then nothing
        tab.send(&ClientMsg::Resume { session_id: id }).await;
        view.read_for(&mut tab, rng.ms(80) + Duration::from_millis(1)).await;
    }
    ctl.send(&ClientMsg::Kill { session_id: id }).await;
    view.per_frame = Duration::ZERO;
    while !view.exited {
        view.take(tab.next().await);
    }
    let (recorder, _) = recorder.await.unwrap();
    let stream = recorder.raw(id);
    let same = stream.iter().zip(&view.bytes).take_while(|(a, b)| a == b).count();
    assert!(
        view.bytes == stream,
        "the paused tab holds {} bytes, the stream is {}; they part at byte {same}",
        view.bytes.len(),
        stream.len()
    );
    // A pause that comes before the writer has taken a resume's catch-up drops it unsent (the
    // client's terminal is still where the previous pause left it), so behind a slow reader not
    // every resume shows one; none is ever a whole replay.
    assert_eq!(view.replays, 1, "a whole replay after the attach");
    assert!((ROUNDS / 3..=ROUNDS).contains(&view.catch_ups), "{} catch-ups for {ROUNDS} resumes", view.catch_ups);
    assert!(view.caught_up.iter().filter(|&&n| n > 0).count() >= view.catch_ups / 2, "the catch-ups were mostly empty: {:?}", view.caught_up);
    assert!(view.activity > 0 && view.activity <= ROUNDS, "{} activity notices for {ROUNDS} pauses", view.activity);
    assert!(srv.backlog(1).merged_frames() > 0, "no frame was merged: the slow reader did not make output queue up");
}

/// Who answers each query while a tab is flicked between shown and held, when no other client
/// streams the session (the recorder is held too): the tab, for the queries in the output it is
/// written live; the supervisor, for every other one (at delivery while the tab is held, or when a
/// hold drops output queued for it unwritten). Each query exactly one reply: the queries in the
/// stream are those the tab got live plus those the supervisor answered, counted by where each
/// ends (a catch-up is guarded: its queries were answered before).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn with_every_client_held_or_flicked_each_query_gets_exactly_one_reply() {
    let mut rng = Rng(seed("with_every_client_held_or_flicked_each_query_gets_exactly_one_reply"));
    let srv = start_with_policy(HiddenPolicy::ALWAYS_HOLD, 64 << 20).await;
    let mut recorder = Client::connect(srv.port, TOKEN).await;
    let id = recorder.spawn_shell().await;
    recorder.attach(id).await;
    recorder.run_marker(id, "kaava-", "ready").await;
    recorder.send(&ClientMsg::Pause { session_id: id }).await;
    let mut recorded = View::new(id);
    recorded.read_for(&mut recorder, Duration::from_millis(200)).await;
    let mut tab = Client::connect(srv.port, TOKEN).await;
    let mut view = View::new(id);
    tab.send(&ClientMsg::Attach { session_id: id }).await;
    view.read_for(&mut tab, Duration::from_millis(200)).await;
    let answered = srv.manager.answered_bytes(id).unwrap();
    let mut ctl = Client::connect(srv.port, TOKEN).await;
    ctl.input(id, &format!("& '{FLOOD}' --kibps 192 --query-every 7\r")).await;
    view.read_for(&mut tab, Duration::from_millis(300)).await;
    const ROUNDS: usize = 25;
    for _ in 0..ROUNDS {
        tab.send(&ClientMsg::Pause { session_id: id }).await;
        view.read_for(&mut tab, rng.ms(80)).await;
        tab.send(&ClientMsg::Resume { session_id: id }).await;
        view.read_for(&mut tab, rng.ms(80) + Duration::from_millis(1)).await;
    }
    ctl.send(&ClientMsg::Kill { session_id: id }).await;
    while !view.exited {
        view.take(tab.next().await);
    }
    // The recorder gets the whole stream as the replay of the ended session.
    while !recorded.exited {
        recorded.take(recorder.next().await);
    }
    recorder.send(&ClientMsg::Resume { session_id: id }).await;
    while recorded.replays == 0 {
        recorded.take(recorder.next().await);
    }
    let stream = &recorded.bytes;
    assert!(view.bytes == *stream, "the tab holds {} bytes, the stream is {}", view.bytes.len(), stream.len());
    let from = stream.windows(23).position(|w| w == b"kaava-flood 0000000000 ").expect("the flood never started");
    let asked = stream[from..].windows(DA1.len()).filter(|w| *w == DA1).count();
    let by_tab = view.live_ends(DA1, from);
    let by_supervisor = (srv.manager.answered_bytes(id).unwrap() - answered) / DA1_REPLY_LEN;
    assert!(asked > 100 && by_tab > 0 && by_supervisor > 0, "asked {asked}, the tab {by_tab}, the supervisor {by_supervisor}");
    assert_eq!(by_tab + by_supervisor as usize, asked, "the tab got {by_tab} live, the supervisor answered {by_supervisor}");
}

/// The default policy (without the startup grace): a hidden tab whose session bursts is held
/// through the burst (told once that output came), and once the session has been light for the
/// hold-off it is caught up by itself (an `Attached` with `catch_up` it did not ask for) and
/// streams on while still hidden. Shown again, it is answered with an empty catch-up. Its
/// terminal holds the stream byte for byte.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hidden_tab_is_held_through_a_burst_and_streams_again_by_itself_once_light() {
    let policy = HiddenPolicy { grace: Duration::ZERO, ..HiddenPolicy::default() };
    let srv = start_with_policy(policy, 64 << 20).await;
    let mut recorder = Client::connect(srv.port, TOKEN).await;
    let id = recorder.spawn_shell().await;
    recorder.attach(id).await;
    recorder.run_marker(id, "kaava-", "ready").await;
    let recorder = record_until_exit(recorder, id);
    let mut tab = Client::connect(srv.port, TOKEN).await;
    let mut view = View::new(id);
    tab.send(&ClientMsg::Attach { session_id: id }).await;
    view.read_for(&mut tab, Duration::from_millis(300)).await;
    tab.send(&ClientMsg::Pause { session_id: id }).await;
    let mut ctl = Client::connect(srv.port, TOKEN).await;
    ctl.input(id, &format!("& '{FLOOD}' --burst-kib 4096 --pause-ms 1500 --pulse-kib 2 --every-ms 100\r")).await;
    // The burst (4 MiB as fast as the console takes it), then quiet: still held.
    wait_until("the burst has been written", || srv.manager.output_bytes(id).unwrap() > 4 << 20).await;
    view.read_for(&mut tab, Duration::from_millis(500)).await;
    let during = view.bytes.len();
    assert!(during < 1 << 20, "the hidden tab was sent {during} bytes of a 4 MiB burst");
    assert_eq!((view.activity, view.catch_ups), (1, 0));
    // The pulses (20 KiB/s) after the hold-off: caught up by itself, then live, still hidden.
    view.read_for(&mut tab, Duration::from_millis(2500)).await;
    assert_eq!(view.catch_ups, 1, "not caught up once the session was light");
    let live_after = view.live.iter().filter(|r| r.start > during).count();
    assert!(live_after >= 3, "{live_after} live frames while hidden after the catch-up");
    tab.send(&ClientMsg::Resume { session_id: id }).await;
    view.read_for(&mut tab, Duration::from_millis(300)).await;
    assert_eq!((view.catch_ups, view.caught_up.last().copied()), (2, Some(0)), "shown: not an empty catch-up");
    ctl.send(&ClientMsg::Kill { session_id: id }).await;
    while !view.exited {
        view.take(tab.next().await);
    }
    let (recorder, _) = recorder.await.unwrap();
    let stream = recorder.raw(id);
    assert!(view.bytes == stream, "the tab holds {} bytes, the stream is {}", view.bytes.len(), stream.len());
    assert_eq!(view.replays, 1, "replayed whole (the attach aside)");
}

/// A tab paused and held until its scrollback has wrapped past where the client left it cannot
/// be caught up: it is replayed whole, from a reset, and from there streams on byte for byte.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_tab_resumed_after_its_scrollback_wrapped_is_replayed_whole() {
    let srv = start_with_policy(HiddenPolicy::ALWAYS_HOLD, SCROLLBACK).await;
    let mut recorder = Client::connect(srv.port, TOKEN).await;
    let id = recorder.spawn_shell().await;
    recorder.attach(id).await;
    recorder.run_marker(id, "kaava-", "ready").await;
    let recorder = record_until_exit(recorder, id);
    let mut tab = Client::connect(srv.port, TOKEN).await;
    let mut view = View::new(id);
    tab.send(&ClientMsg::Attach { session_id: id }).await;
    let mut ctl = Client::connect(srv.port, TOKEN).await;
    ctl.input(id, &format!("& '{FLOOD}'\r")).await;
    view.read_for(&mut tab, Duration::from_millis(200)).await;
    tab.send(&ClientMsg::Pause { session_id: id }).await;
    let at = srv.manager.output_bytes(id).unwrap();
    wait_until("the scrollback has wrapped past the pause", || srv.manager.output_bytes(id).unwrap() > at + 2 * SCROLLBACK as u64).await;
    tab.send(&ClientMsg::Resume { session_id: id }).await;
    view.read_for(&mut tab, Duration::from_millis(300)).await;
    ctl.send(&ClientMsg::Kill { session_id: id }).await;
    while !view.exited {
        view.take(tab.next().await);
    }
    let (recorder, _) = recorder.await.unwrap();
    assert_eq!(view.catch_ups, 0, "caught up from a position the scrollback no longer holds");
    assert!(view.replays >= 2, "the resume replayed nothing");
    assert!(view.bytes.len() > SCROLLBACK / 2 && recorder.raw(id).ends_with(&view.bytes), "the resumed tab is not the end of the stream");
}

/// A held tab gets none of its session's output: it is told once that output came, and when the
/// session ends. A connection can pause a session it is not attached to (a tab restored hidden):
/// held, that sends nothing at all until it is resumed, which replays everything.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_held_tab_is_told_of_new_output_once_and_of_its_end_and_sent_none_of_it() {
    let srv = start_with_policy(HiddenPolicy::ALWAYS_HOLD, SCROLLBACK).await;
    let mut tab = Client::connect(srv.port, TOKEN).await;
    let id = tab.spawn_shell().await;
    tab.attach(id).await;
    tab.run_marker(id, "kaava-", "ready").await;
    let mut view = View::new(id);
    view.read_for(&mut tab, Duration::from_millis(300)).await; // the prompt has settled
    tab.send(&ClientMsg::Pause { session_id: id }).await;
    let mut ctl = Client::connect(srv.port, TOKEN).await;
    ctl.input(id, "echo kaava-one\r").await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    ctl.input(id, "echo kaava-two\r").await;
    view.frames = 0;
    view.read_for(&mut tab, Duration::from_millis(800)).await;
    assert_eq!((view.frames, view.activity), (0, 1), "a held tab was sent output, or not told once");
    // Pausing it again changes nothing: still the one pause, told once.
    tab.send(&ClientMsg::Pause { session_id: id }).await;
    ctl.input(id, "echo kaava-three\r").await;
    view.read_for(&mut tab, Duration::from_millis(500)).await;
    assert_eq!((view.frames, view.activity), (0, 1), "a second pause started another");

    let mut restored = Client::connect(srv.port, TOKEN).await;
    let mut hidden = View::new(id);
    restored.send(&ClientMsg::Pause { session_id: id }).await;
    hidden.read_for(&mut restored, Duration::from_millis(300)).await;
    assert_eq!((hidden.frames, hidden.replays), (0, 0), "pausing an unattached session sent it");
    restored.send(&ClientMsg::Attach { session_id: id }).await;
    assert_eq!(restored.expect_error().await, format!("already attached to session {id}"));
    restored.send(&ClientMsg::Resume { session_id: id }).await;
    hidden.read_for(&mut restored, Duration::from_millis(300)).await;
    assert_eq!((hidden.replays, hidden.catch_ups), (1, 0));
    assert!(String::from_utf8_lossy(&hidden.bytes).contains("kaava-two"), "the replay lacks what was written meanwhile");

    ctl.send(&ClientMsg::Kill { session_id: id }).await;
    while !view.exited {
        view.take(tab.next().await);
    }
    assert_eq!(view.frames, 0, "the held tab was sent output");
}

/// The default policy (without the startup grace): a hidden tab whose session writes little
/// streams on, live (its terminal answers the queries in it; the supervisor answers none), and is
/// told once that output came. A tab restored hidden (paused without being attached) gets nothing
/// while the session is quiet, and at its next output the whole scrollback, then live output.
/// Either, shown, is answered with an empty catch-up.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_quiet_hidden_tab_streams_on_and_one_restored_hidden_is_replayed_at_its_next_output() {
    let policy = HiddenPolicy { grace: Duration::ZERO, ..HiddenPolicy::default() };
    let srv = start_with_policy(policy, SCROLLBACK).await;
    let mut tab = Client::connect(srv.port, TOKEN).await;
    let id = tab.spawn_shell().await;
    tab.attach(id).await;
    tab.run_marker(id, "kaava-", "ready").await;
    let mut view = View::new(id);
    view.read_for(&mut tab, Duration::from_millis(300)).await;
    tab.send(&ClientMsg::Pause { session_id: id }).await;
    let mut restored = Client::connect(srv.port, TOKEN).await;
    let mut hidden = View::new(id);
    restored.send(&ClientMsg::Pause { session_id: id }).await;
    hidden.read_for(&mut restored, Duration::from_millis(300)).await;
    assert_eq!(hidden.frames, 0, "a tab restored hidden was sent output while its session was quiet");
    let answered = srv.manager.answered_bytes(id).unwrap();
    let mut ctl = Client::connect(srv.port, TOKEN).await;
    ctl.input(id, "echo kaava-one\r").await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    ctl.input(id, "echo kaava-two\r").await;
    view.frames = 0;
    view.read_for(&mut tab, Duration::from_millis(800)).await;
    hidden.read_for(&mut restored, Duration::from_millis(100)).await;
    assert!(view.frames > 0 && view.activity == 1, "{} frames, {} activity notices for a quiet hidden tab", view.frames, view.activity);
    assert!(String::from_utf8_lossy(&view.bytes).contains("kaava-two"));
    assert_eq!(srv.manager.answered_bytes(id), Some(answered), "the supervisor answered for a client that streams");
    assert_eq!((hidden.replays, hidden.catch_ups), (1, 0), "a tab restored hidden was not replayed at the next output");
    assert!(String::from_utf8_lossy(&hidden.bytes).contains("kaava-two"));
    for (c, v) in [(&mut tab, &mut view), (&mut restored, &mut hidden)] {
        c.send(&ClientMsg::Resume { session_id: id }).await;
        v.read_for(c, Duration::from_millis(200)).await;
        assert_eq!(v.caught_up.last(), Some(&0), "shown: not an empty catch-up");
    }
    ctl.send(&ClientMsg::Kill { session_id: id }).await;
    while !view.exited {
        view.take(tab.next().await);
    }
}

#[tokio::test]
async fn browser_pages_other_than_the_kaava_webview_are_refused() {
    let srv = start().await;
    for origin in ["https://evil.example", "http://tauri.localhost.evil.example", "null"] {
        match Client::try_connect(srv.port, Some(origin)).await {
            Err(tungstenite::Error::Http(resp)) => assert_eq!(resp.status(), 403, "{origin}"),
            Err(e) => panic!("{origin}: expected a 403, got {e}"),
            Ok(_) => panic!("{origin}: a foreign page was let in"),
        }
    }
    for origin in [Some("http://tauri.localhost"), Some("https://tauri.localhost"), Some("tauri://localhost"), None] {
        let mut c = Client::try_connect(srv.port, origin).await.unwrap_or_else(|e| panic!("{origin:?}: {e}"));
        c.send(&ClientMsg::Hello { token: TOKEN.into() }).await;
        c.expect(|m| matches!(m, ServerMsg::Welcome { .. })).await;
    }
}

#[tokio::test]
async fn a_message_over_the_size_limit_ends_the_connection() {
    let srv = start().await;
    let mut c = Client::connect(srv.port, TOKEN).await;
    // Just under the limit (a huge paste) is read and handled.
    c.send(&ClientMsg::Input { session_id: 999, data: "a".repeat(MAX_MESSAGE_BYTES - 100) }).await;
    assert_eq!(c.expect_error().await, "no session 999");
    c.send(&ClientMsg::Input { session_id: 999, data: "a".repeat(MAX_MESSAGE_BYTES + 1) }).await;
    assert!(matches!(c.next().await, Frame::Closed), "an oversized message was accepted");
}

/// The loopback check is wired into `serve`, not just available. Without binding outside
/// loopback (which makes Windows Defender Firewall ask about every rebuilt test binary): the
/// listener is on 127.0.0.1, and the test hook hands `serve` the unspecified address to check, as
/// if the listener were bound there. `check_loopback` itself is tested with literal addresses
/// (src/server.rs).
#[tokio::test]
async fn serving_on_a_non_loopback_address_is_refused() {
    for unspecified in ["0.0.0.0:0", "[::]:0", "192.168.1.5:0"] {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let manager = Arc::new(SessionManager::new(SCROLLBACK));
        let config = ServerConfig { checked_addr: Some(unspecified.parse().unwrap()), ..ServerConfig::default() };
        let served = tokio::time::timeout(T, serve_with(listener, TOKEN.into(), manager, Arc::new(Notify::new()), config))
            .await
            .expect("serve ran on");
        let err = served.expect_err(unspecified).to_string();
        assert!(err.contains("non-loopback") && err.contains(unspecified), "{err}");
    }
}

#[tokio::test]
async fn a_client_that_never_says_hello_is_dropped_after_the_hello_timeout() {
    let srv = start_with_config(TOKEN, ServerConfig { hello_timeout: Duration::from_millis(300), ..ServerConfig::default() }).await;
    let mut c = Client::connect_raw(srv.port).await;
    let t0 = Instant::now();
    assert!(matches!(c.next().await, Frame::Closed));
    let waited = t0.elapsed();
    assert!(waited >= Duration::from_millis(250) && waited < Duration::from_secs(5), "dropped after {waited:?}");
}

/// Connections that have not authenticated yet are capped; past the cap a new one is dropped,
/// and a slot frees up when one of them goes away.
#[tokio::test]
async fn only_so_many_clients_may_be_waiting_to_authenticate() {
    let srv = start_with_config(TOKEN, ServerConfig { max_unauthenticated: 2, ..ServerConfig::default() }).await;
    let mut idle = Vec::new();
    for _ in 0..2 {
        idle.push(tokio::net::TcpStream::connect(("127.0.0.1", srv.port)).await.unwrap());
    }
    assert!(Client::try_connect(srv.port, None).await.is_err(), "a third unauthenticated client was let in");
    drop(idle);
    let deadline = Instant::now() + T;
    loop {
        if let Ok(mut c) = Client::try_connect(srv.port, None).await {
            c.send(&ClientMsg::Hello { token: TOKEN.into() }).await;
            c.expect(|m| matches!(m, ServerMsg::Welcome { .. })).await;
            break;
        }
        assert!(Instant::now() < deadline, "no slot freed up");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// The limitation the headless VT closes: a tab held while hidden (here every hidden tab is held,
/// `ALWAYS_HOLD`) gets its program's CPR answered by the supervisor, from the session's own
/// terminal state, at once: `kaava-test-cpr` asks every 200 ms and prints each reply's delay. Each
/// is under 100 ms, none times out, and nothing is answered twice (the shell gets no stray reply
/// once the program is done and the tab is shown).
#[tokio::test]
async fn a_hidden_tabs_cpr_is_answered_within_100_ms() {
    const CPR: &str = env!("CARGO_BIN_EXE_kaava-test-cpr");
    let srv = start_with_policy(HiddenPolicy::ALWAYS_HOLD, SCROLLBACK).await;
    let mut tab = Client::connect(srv.port, TOKEN).await;
    let id = tab.spawn_shell().await;
    tab.attach(id).await;
    tab.run_marker(id, "kaava-", "ready").await;
    tab.send(&ClientMsg::Pause { session_id: id }).await;
    let mut ctl = Client::connect(srv.port, TOKEN).await;
    let answered = srv.manager.answered_bytes(id).unwrap();
    ctl.input(id, &format!("& '{CPR}' --every-ms 200 --count 5; Write-Output ('kaava-' + 'done')\r")).await;
    wait_until("the helper to finish", || {
        let mut out = Vec::new();
        let a = srv.manager.attach(id).unwrap();
        out.extend_from_slice(a.snapshot());
        srv.manager.detach(id, a.subscriber);
        String::from_utf8_lossy(&out).contains("kaava-done")
    })
    .await;
    let a = srv.manager.attach(id).unwrap();
    let text = String::from_utf8_lossy(a.snapshot()).into_owned();
    srv.manager.detach(id, a.subscriber);
    assert!(!text.contains("cpr timeout"), "a reply timed out: {text}");
    let delays: Vec<u64> = text
        .split("cpr ")
        .skip(1)
        .filter_map(|rest| rest.split(" ms").next()?.parse().ok())
        .collect();
    println!("CPR answered after {delays:?} ms");
    assert_eq!(delays.len(), 5, "not five replies: {text}");
    assert!(delays.iter().all(|&ms| ms < 100), "replies took {delays:?} ms");
    let replies = srv.manager.answered_bytes(id).unwrap() - answered;
    assert!(replies >= 5 * "\x1b[1;1R".len() as u64, "the supervisor sent {replies} reply bytes");
    // Shown again: the tab writes nothing, and the shell got no stray reply as input.
    tab.send(&ClientMsg::Resume { session_id: id }).await;
    tab.run_marker(id, "kaava-", "after").await;
    let shown = tab.output(id);
    assert!(!shown.contains(";1R") && !shown.contains("R'"), "a reply reached the shell: {shown}");
}
