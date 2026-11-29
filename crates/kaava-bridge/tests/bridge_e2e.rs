//! `kaava-bridge` end to end (the phone companion plan, Task 5), loopback only: a real supervisor
//! (in process, its endpoint file in a scratch state folder), the real bridge binary with the
//! test-only plaintext channel, and a phone stand-in on its WebSocket. No real Claude, no outside
//! network: the sessions are shells.
use std::{
    path::Path,
    process::Stdio,
    sync::Arc,
    time::{Duration, Instant},
};

use futures_util::{SinkExt, StreamExt};
use kaava_ipc::{ClientMsg, Endpoint, Program, ServerMsg, SessionId};
use kaava_supervisor::{
    server::{ServerConfig, serve_with},
    session::SessionManager,
};
use serde_json::{Value, json};
use tokio::{io::AsyncWriteExt, net::TcpListener, sync::Notify};
use tokio_tungstenite::tungstenite::Message;

const BRIDGE: &str = env!("CARGO_BIN_EXE_kaava-bridge");
const TOKEN: &str = "bridge-e2e-token";
/// Every wait's bound.
const T: Duration = Duration::from_secs(15);

type Ws = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

struct Supervisor {
    manager: Arc<SessionManager>,
    /// Every authenticated connection's backlog, in order (the PC client first).
    backlogs: Arc<std::sync::Mutex<Vec<Arc<kaava_supervisor::session::Backlog>>>>,
    shutdown: Arc<Notify>,
    port: u16,
}

impl Drop for Supervisor {
    fn drop(&mut self) {
        self.shutdown.notify_one();
        self.manager.kill_all();
    }
}

/// An in-process supervisor serving `state`'s endpoint file.
async fn supervisor(state: &Path) -> Supervisor {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let manager = Arc::new(SessionManager::new(1 << 20));
    let shutdown = Arc::new(Notify::new());
    let backlogs: Arc<std::sync::Mutex<Vec<Arc<kaava_supervisor::session::Backlog>>>> = Arc::default();
    let config = ServerConfig { backlogs: Some(Arc::clone(&backlogs)), ..ServerConfig::default() };
    tokio::spawn(serve_with(listener, TOKEN.into(), Arc::clone(&manager), Arc::clone(&shutdown), config));
    let pid = std::process::id();
    let ep = Endpoint { port, token: TOKEN.into(), pid, started: kaava_ipc::endpoint::process_started(pid).unwrap() };
    kaava_ipc::endpoint::write(state, &ep).unwrap();
    Supervisor { manager, backlogs, shutdown, port }
}

struct Bridge {
    child: tokio::process::Child,
    port: u16,
}

/// Starts the bridge binary on `state` with `channel`, and waits for its `bridge.json`.
async fn bridge(state: &Path, channel: &str) -> Bridge {
    let _ = std::fs::remove_file(state.join(kaava_bridge::BRIDGE_FILE));
    let child = tokio::process::Command::new(BRIDGE)
        .args(["--state", &state.to_string_lossy(), "--channel", channel])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let end = Instant::now() + T;
    loop {
        if let Ok(s) = std::fs::read_to_string(state.join(kaava_bridge::BRIDGE_FILE))
            && let Ok(v) = serde_json::from_str::<Value>(&s)
        {
            assert_eq!(v["pid"].as_u64(), child.id().map(u64::from));
            return Bridge { child, port: v["port"].as_u64().unwrap() as u16 };
        }
        assert!(Instant::now() < end, "no bridge.json in time");
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

async fn phone(port: u16) -> Ws {
    let (ws, _) = tokio::time::timeout(T, tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{port}/channel"))).await.expect("connect in time").expect("connect");
    ws
}

async fn send(ws: &mut Ws, v: Value) {
    ws.send(Message::Binary(v.to_string().into_bytes().into())).await.unwrap();
}

/// The next message from the bridge (a channel frame), or `None` once the channel closed.
async fn next(ws: &mut Ws) -> Option<Value> {
    loop {
        match tokio::time::timeout(T, ws.next()).await.expect("a frame in time") {
            Some(Ok(Message::Binary(b))) => return Some(serde_json::from_slice(&b).unwrap()),
            Some(Ok(Message::Text(t))) => panic!("a text frame from the bridge: {t}"),
            Some(Ok(Message::Close(_)) | Err(_)) | None => return None,
            Some(Ok(_)) => {}
        }
    }
}

async fn expect(ws: &mut Ws, pred: impl Fn(&Value) -> bool) -> Value {
    let end = Instant::now() + T;
    loop {
        assert!(Instant::now() < end, "no matching message in time");
        let m = next(ws).await.expect("the channel closed while waiting");
        if pred(&m) {
            return m;
        }
    }
}

async fn hello(ws: &mut Ws) -> Value {
    send(ws, json!({ "type": "hello_phone", "v": 1, "app_version": "0.0.1" })).await;
    expect(ws, |m| m["type"] == "welcome_phone").await
}

/// A PC client of the supervisor (an ordinary one), and a shell it starts.
async fn pc_shell(port: u16) -> (Ws, SessionId) {
    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{port}")).await.unwrap();
    ws.send(Message::Text(serde_json::to_string(&ClientMsg::Hello { token: TOKEN.into(), role: None }).unwrap().into())).await.unwrap();
    ws.send(Message::Text(serde_json::to_string(&ClientMsg::Spawn { program: Program::Shell, cwd: None, cols: 80, rows: 24, profile: None, command: None }).unwrap().into())).await.unwrap();
    loop {
        match tokio::time::timeout(T, ws.next()).await.expect("spawned in time") {
            Some(Ok(Message::Text(t))) => {
                if let Ok(ServerMsg::Spawned { session }) = serde_json::from_str(t.as_str()) {
                    return (ws, session.session_id);
                }
            }
            other => assert!(matches!(other, Some(Ok(_))), "{other:?}"),
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_sees_the_workspace_acts_only_through_the_supervisors_checks_and_the_bridge_ends_with_its_stdin() {
    let dir = tempfile::tempdir().unwrap();
    let sup = supervisor(dir.path()).await;
    let (_pc, id) = pc_shell(sup.port).await;
    let mut b = bridge(dir.path(), "plaintext-test").await;
    let mut p = phone(b.port).await;
    let w = hello(&mut p).await;
    assert_eq!((w["v"].as_u64(), w["pc"].as_str(), w["transport"].as_str()), (Some(1), Some("awake"), Some("tailscale")));
    let features: Vec<&str> = w["features"].as_array().unwrap().iter().map(|f| f.as_str().unwrap()).collect();
    assert!(features.contains(&"bridge_role") && features.contains(&"compose"), "{features:?}");
    assert!(!features.contains(&"focus") && !features.contains(&"repo"), "only what the bridge forwards: {features:?}");

    // The workspace: the PC's shell, and its revision.
    send(&mut p, json!({ "type": "list" })).await;
    let s = expect(&mut p, |m| m["type"] == "sessions").await;
    assert_eq!(s["sessions"][0]["session_id"].as_u64(), Some(u64::from(id)));
    let rev = expect(&mut p, |m| m["type"] == "rev").await["rev"].as_u64().unwrap();
    // An action on what the phone saw: passed on, and answered by the supervisor's own checks (a
    // shell is never interrupted).
    send(&mut p, json!({ "type": "act", "id": "a1", "based_on": { "kind": "state", "rev": rev }, "msg": { "type": "interrupt", "session_id": id } })).await;
    let r = expect(&mut p, |m| m["type"] == "interrupt_refused" || m["type"] == "interrupted").await;
    assert_eq!((r["type"].as_str(), r["session_id"].as_u64()), (Some("interrupt_refused"), Some(u64::from(id))));
    // On stale state: refused by the bridge, nothing sent.
    send(&mut p, json!({ "type": "act", "id": "a2", "based_on": { "kind": "state", "rev": rev + 5 }, "msg": { "type": "interrupt", "session_id": id } })).await;
    assert_eq!(expect(&mut p, |m| m["type"] == "act_refused").await, json!({ "type": "act_refused", "id": "a2", "reason": "stale" }));
    // Keys into the terminal, or an action outside `act`: refused, with the fixed reason.
    send(&mut p, json!({ "type": "input", "session_id": id, "data": "exit\r" })).await;
    assert_eq!(expect(&mut p, |m| m["type"] == "error").await, json!({ "type": "error", "message": "not allowed for this role" }));
    send(&mut p, json!({ "type": "kill", "session_id": id })).await;
    assert_eq!(expect(&mut p, |m| m["type"] == "error").await, json!({ "type": "error", "message": "not allowed for this role" }));
    assert!(sup.manager.list().iter().any(|s| s.session_id == id && s.alive), "the shell was touched");
    // Keepalive.
    send(&mut p, json!({ "type": "ping" })).await;
    expect(&mut p, |m| m["type"] == "pong").await;

    // The PWA's files, from the same loopback port, with their policy.
    let (status, headers, body) = http_get(b.port, "/").await;
    assert!(status.starts_with("HTTP/1.1 200"), "{status}");
    assert!(headers.to_ascii_lowercase().contains("content-security-policy: default-src 'none'; script-src 'self';"), "{headers}");
    assert!(body.contains("Kaava"));
    assert!(http_get(b.port, "/nope").await.0.starts_with("HTTP/1.1 404"));

    // The phone goes: so does the bridge's supervisor connection (no subscription without a phone).
    assert_eq!(sup.backlogs.lock().unwrap().len(), 2, "the PC client and one bridge connection");
    drop(p);
    let end = Instant::now() + T;
    while !sup.backlogs.lock().unwrap()[1].is_finished() {
        assert!(Instant::now() < end, "the bridge kept its supervisor connection with no phone");
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let mut p = phone(b.port).await;
    hello(&mut p).await;

    // Its stdin closes (the supervisor stopped it, or ended): it exits, its file gone.
    drop(b.child.stdin.take());
    let status = tokio::time::timeout(T, b.child.wait()).await.expect("the bridge exits in time").unwrap();
    assert!(status.success(), "{status:?}");
    assert!(!dir.path().join(kaava_bridge::BRIDGE_FILE).exists());
    assert!(next(&mut p).await.is_none(), "the phone's channel ended with it");
}

#[tokio::test(flavor = "multi_thread")]
async fn without_the_supervisor_every_action_is_refused_not_connected_and_none_is_queued() {
    let dir = tempfile::tempdir().unwrap();
    // An endpoint file naming a port nothing listens on.
    let gone = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = gone.local_addr().unwrap().port();
    drop(gone);
    let pid = std::process::id();
    kaava_ipc::endpoint::write(dir.path(), &Endpoint { port, token: TOKEN.into(), pid, started: kaava_ipc::endpoint::process_started(pid).unwrap() }).unwrap();
    let b = bridge(dir.path(), "plaintext-test").await;
    let mut p = phone(b.port).await;
    let w = hello(&mut p).await;
    assert_eq!(w["features"], json!([]), "nothing is known of the PC");
    send(&mut p, json!({ "type": "act", "id": "a3", "based_on": { "kind": "state", "rev": 0 }, "msg": { "type": "set_hold", "session_id": 1, "on": true } })).await;
    assert_eq!(expect(&mut p, |m| m["type"] == "act_refused").await, json!({ "type": "act_refused", "id": "a3", "reason": "not_connected" }));
    // The supervisor comes back: nothing sent before reaches it (the channel holds no queue; a
    // new channel starts from nothing).
    drop(p);
    let sup = supervisor(dir.path()).await;
    let (_pc, id) = pc_shell(sup.port).await;
    let mut p = phone(b.port).await;
    hello(&mut p).await;
    send(&mut p, json!({ "type": "list" })).await;
    expect(&mut p, |m| m["type"] == "sessions").await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let info = sup.manager.list().into_iter().find(|s| s.session_id == id).unwrap();
    assert_eq!(info.held, None, "a refused action was sent later");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_default_channel_refuses_phones_until_task_6_and_still_serves_the_app() {
    let dir = tempfile::tempdir().unwrap();
    let _sup = supervisor(dir.path()).await;
    let b = bridge(dir.path(), "noise").await;
    let r = tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{}/channel", b.port)).await;
    match r {
        Err(tokio_tungstenite::tungstenite::Error::Http(resp)) => assert_eq!(resp.status().as_u16(), 503),
        other => panic!("a phone connected without the encrypted channel: {other:?}"),
    }
    assert!(http_get(b.port, "/").await.0.starts_with("HTTP/1.1 200"));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_bridge_listens_on_loopback_only() {
    let dir = tempfile::tempdir().unwrap();
    let b = bridge(dir.path(), "noise").await;
    let out = tokio::process::Command::new("netstat").args(["-ano", "-p", "TCP"]).output().await.unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    let pid = b.child.id().unwrap().to_string();
    let listening: Vec<&str> = text.lines().filter(|l| l.contains("LISTENING") && l.split_whitespace().last() == Some(pid.as_str())).collect();
    assert!(!listening.is_empty(), "netstat shows no listener of the bridge");
    for l in &listening {
        let local = l.split_whitespace().nth(1).unwrap();
        assert_eq!(local, format!("127.0.0.1:{}", b.port), "{l}");
    }
}

/// A plain HTTP/1.1 GET on loopback: (status line, headers, body).
async fn http_get(port: u16, path: &str) -> (String, String, String) {
    use tokio::io::AsyncReadExt;
    let mut s = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    s.write_all(format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n").as_bytes()).await.unwrap();
    let mut buf = Vec::new();
    tokio::time::timeout(T, s.read_to_end(&mut buf)).await.expect("an answer in time").unwrap();
    let text = String::from_utf8_lossy(&buf).into_owned();
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    let (status, headers) = head.split_once("\r\n").unwrap_or((head, ""));
    (status.to_owned(), headers.to_owned(), body.to_owned())
}

/// A stand-in supervisor that sends an output frame (as it would to a client that attached) and
/// then a `sessions`: the phone gets the `sessions` and never the output (gate PH8's "binary
/// output frames are never forwarded", which a real supervisor can't show: the role can't attach).
#[tokio::test(flavor = "multi_thread")]
async fn an_output_frame_from_the_supervisor_never_reaches_the_phone() {
    let dir = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let pid = std::process::id();
    kaava_ipc::endpoint::write(dir.path(), &Endpoint { port, token: TOKEN.into(), pid, started: kaava_ipc::endpoint::process_started(pid).unwrap() }).unwrap();
    tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
        let hello = ws.next().await.unwrap().unwrap();
        assert!(hello.to_text().unwrap().contains(r#""role":"bridge""#), "{hello:?}");
        let welcome = ServerMsg::Welcome { supervisor_version: "0".into(), features: vec!["signals".into()] };
        ws.send(Message::Text(serde_json::to_string(&welcome).unwrap().into())).await.unwrap();
        ws.send(Message::Binary(kaava_ipc::encode_output(2, b"secret screen bytes").into())).await.unwrap();
        ws.send(Message::Text(serde_json::to_string(&ServerMsg::Sessions { sessions: vec![] }).unwrap().into())).await.unwrap();
        // Held open until the test ends.
        while ws.next().await.is_some() {}
    });
    let b = bridge(dir.path(), "plaintext-test").await;
    let mut p = phone(b.port).await;
    assert_eq!(hello(&mut p).await["features"], json!(["signals"]));
    let frame = tokio::time::timeout(T, p.next()).await.expect("a frame in time").unwrap().unwrap();
    let shown = format!("{frame:?}");
    assert_eq!(serde_json::from_slice::<Value>(&frame.into_data()).ok(), Some(json!({ "type": "sessions", "sessions": [] })), "the output frame reached the phone: {shown}");
    drop(b);
}
