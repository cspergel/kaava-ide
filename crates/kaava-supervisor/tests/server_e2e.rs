mod common;

use std::{
    collections::BTreeSet,
    sync::Arc,
    time::{Duration, Instant},
};

use common::{Client, Frame, T};
use kaava_ipc::{ClientMsg, Program, ServerMsg};
use kaava_supervisor::{server::serve, session::SessionManager};
use serde_json::Value;
use tokio::{net::TcpListener, sync::Notify, task::JoinHandle};
use tokio_tungstenite::tungstenite::Message;

const TOKEN: &str = "secret";

/// A server on an ephemeral loopback port. Kills every session when the test ends, pass or fail,
/// so no shell outlives its test.
struct Server {
    port: u16,
    manager: Arc<SessionManager>,
    task: Option<JoinHandle<anyhow::Result<()>>>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.manager.kill_all();
    }
}

async fn start_with(token: &str) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let manager = Arc::new(SessionManager::new(1 << 20));
    let task = tokio::spawn(serve(listener, token.into(), Arc::clone(&manager), Arc::new(Notify::new())));
    Server { port, manager, task: Some(task) }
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
        Frame::Msg(ServerMsg::Welcome { supervisor_version }) => assert_eq!(supervisor_version, env!("CARGO_PKG_VERSION")),
        other => panic!("expected welcome, got {other:?}"),
    }
    send(&mut c, &mut sent, "hello", get("hello")).await;
    assert_eq!(c.expect_error().await, "already authenticated");

    send(&mut c, &mut sent, "list", get("list")).await;
    assert_eq!(c.expect(|m| matches!(m, ServerMsg::Sessions { .. })).await, ServerMsg::Sessions { sessions: vec![] });

    // The fixture's messages address session 3, which does not exist. Each must reach its handler
    // (not fail to parse); detaching from a session one is not attached to is a no-op.
    for name in ["attach", "detach", "input", "resize", "kill"] {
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
    a.close().await;

    let mut b = Client::connect(srv.port, TOKEN).await;
    b.send(&ClientMsg::List).await;
    let ServerMsg::Sessions { sessions } = b.expect(|m| matches!(m, ServerMsg::Sessions { .. })).await else { unreachable!() };
    assert!(sessions.iter().any(|s| s.session_id == id && s.alive), "{sessions:?}");

    b.send(&ClientMsg::Attach { session_id: id }).await;
    b.expect(|m| matches!(m, ServerMsg::Attached { .. })).await;
    b.output_until(id, "kaava-e2e").await; // replay only: b never sent input
    b.output_until(id, "tp=kaava").await;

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
        Frame::Msg(ServerMsg::Attached { session }) => assert!(session.session_id == id && session.alive, "{session:?}"),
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
    let ServerMsg::Attached { session } = b.expect(|m| matches!(m, ServerMsg::Attached { .. })).await else { unreachable!() };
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
