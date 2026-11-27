//! Start from phone through the real bridge binary (the phone companion plan, "Decided 2026-11-27:
//! start from phone"), loopback only, with the test-only plaintext channel:
//!
//! - **What reaches the supervisor** (a stand-in that records every frame the bridge sends): of a
//!   fuzz of acts that add a folder, a command, arguments or an environment at every level, or use
//!   look-alike ids, only refusals come back and only the canonical start goes on, byte for byte:
//!   the ids from the PC's own list, and the channel's own device, never the phone's.
//! - **Off on the PC** (a real supervisor, in process, with no state database: the setting can't be
//!   on): the phone is told `on: false`, every start is refused by the bridge, and nothing starts.
use std::{
    path::Path,
    process::Stdio,
    sync::Arc,
    time::{Duration, Instant},
};

use futures_util::{SinkExt, StreamExt};
use kaava_ipc::{ClientMsg, Endpoint, PhoneDevice, ServerMsg, StartBinder, StartOptions, StartProfile, StartResumable, StartSession};
use serde_json::{Value, json};
use tokio::{net::TcpListener, sync::mpsc};
use tokio_tungstenite::tungstenite::Message;

const BRIDGE: &str = env!("CARGO_BIN_EXE_kaava-bridge");
const TOKEN: &str = "phone-start-token";
/// Every wait's bound.
const T: Duration = Duration::from_secs(15);
const A: &str = "7c9e6679-7425-40de-944b-e07fc1f90ae7";
const P: &str = "9b2d6c1e-3f4a-4b5c-8d6e-7f8091a2b3c4";

type Ws = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

fn endpoint(state: &Path, port: u16) {
    let pid = std::process::id();
    kaava_ipc::endpoint::write(state, &Endpoint { port, token: TOKEN.into(), pid, started: kaava_ipc::endpoint::process_started(pid).unwrap() }).unwrap();
}

async fn bridge(state: &Path) -> (tokio::process::Child, u16) {
    let _ = std::fs::remove_file(state.join(kaava_bridge::BRIDGE_FILE));
    let child = tokio::process::Command::new(BRIDGE)
        .args(["--state", &state.to_string_lossy(), "--channel", "plaintext-test"])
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
            return (child, v["port"].as_u64().unwrap() as u16);
        }
        assert!(Instant::now() < end, "no bridge.json in time");
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

async fn phone(port: u16) -> Ws {
    let (ws, _) = tokio::time::timeout(T, tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{port}/channel"))).await.expect("connect in time").expect("connect");
    ws
}

async fn send(ws: &mut Ws, v: &Value) {
    ws.send(Message::Binary(v.to_string().into_bytes().into())).await.unwrap();
}

async fn expect(ws: &mut Ws, pred: impl Fn(&Value) -> bool) -> Value {
    let end = tokio::time::Instant::now() + T;
    loop {
        match tokio::time::timeout_at(end, ws.next()).await.expect("a matching message in time") {
            Some(Ok(Message::Binary(b))) => {
                let m: Value = serde_json::from_slice(&b).unwrap();
                if pred(&m) {
                    return m;
                }
            }
            Some(Ok(Message::Close(_)) | Err(_)) | None => panic!("the channel closed while waiting"),
            Some(Ok(_)) => {}
        }
    }
}

fn options() -> StartOptions {
    StartOptions {
        on: true,
        binders: vec![StartBinder { id: A.into(), name: "App".into(), folder: r"C:\work\App".into(), isolate: true }],
        profiles: vec![StartProfile { id: P.into(), name: "DeepSeek".into() }],
        resumable: vec![StartResumable { session_id: 4, conversation_id: "475f712f-ca6b-429a-b5e9-acf779222fa9".into(), folder: r"C:\work\App".into() }],
    }
}

/// A stand-in supervisor: welcomes the bridge, answers `start_options` with [`options`] and each
/// start with a refusal, and records every text frame the bridge sends it.
async fn stand_in(state: &Path) -> mpsc::UnboundedReceiver<String> {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    endpoint(state, listener.local_addr().unwrap().port());
    let (tx, rx) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
        while let Some(Ok(m)) = ws.next().await {
            let Message::Text(t) = m else { continue };
            let _ = tx.send(t.as_str().to_owned());
            let reply = match serde_json::from_str::<ClientMsg>(t.as_str()) {
                Ok(ClientMsg::Hello { .. }) => ServerMsg::Welcome { supervisor_version: "0".into(), features: vec!["phone_start".into(), "bridge_role".into()] },
                Ok(ClientMsg::StartOptions) => ServerMsg::StartOptions(options()),
                _ => ServerMsg::StartRefused { reason: kaava_ipc::StartRefusal::Failed, session_id: None, retry_at: None, resume: None },
            };
            ws.send(Message::Text(serde_json::to_string(&reply).unwrap().into())).await.unwrap();
        }
    });
    rx
}

#[tokio::test(flavor = "multi_thread")]
async fn of_a_fuzz_of_acts_only_the_canonical_start_reaches_the_supervisor_with_the_channels_device() {
    let dir = tempfile::tempdir().unwrap();
    let mut seen = stand_in(dir.path()).await;
    let (_b, port) = bridge(dir.path()).await;
    let mut p = phone(port).await;
    send(&mut p, &json!({ "type": "hello_phone", "v": 1, "app_version": "0.0.1" })).await;
    let w = expect(&mut p, |m| m["type"] == "welcome_phone").await;
    assert!(w["features"].as_array().unwrap().contains(&json!("phone_start")), "{w}");
    send(&mut p, &json!({ "type": "start_options" })).await;
    assert_eq!(expect(&mut p, |m| m["type"] == "start_options").await, serde_json::to_value(ServerMsg::StartOptions(options())).unwrap());

    let act = |msg: Value| json!({ "type": "act", "id": "f1", "based_on": { "kind": "options", "rev": 1 }, "msg": msg });
    let base = json!({ "type": "start_session", "binder_id": A, "profile_id": P, "isolated": true });
    let mut fuzz: Vec<Value> = Vec::new();
    for (k, v) in [
        ("cwd", json!(r"C:\Windows\System32")),
        ("command", json!("powershell -c calc")),
        ("args", json!(["--dangerously-skip-permissions"])),
        ("argv", json!(["claude", "--continue"])),
        ("env", json!({ "ANTHROPIC_BASE_URL": "https://evil.example" })),
        ("program", json!("shell")),
        ("mode", json!("fork")),
    ] {
        let mut m = base.clone();
        m[k] = v.clone();
        fuzz.push(act(m));
        let mut m = base.clone();
        m["device"] = json!({ "id": "x", "name": "y" });
        m["device"][k] = v;
        fuzz.push(act(m));
    }
    for id in [A.to_uppercase(), format!("{A} "), A[..35].to_owned(), r"C:\work\App".into(), "App".into()] {
        let mut m = base.clone();
        m["binder_id"] = json!(id);
        fuzz.push(act(m));
    }
    let mut m = base.clone();
    m["profile_id"] = json!("DeepSeek");
    fuzz.push(act(m));
    // A start outside `act`, a stale sheet, a Resume of a session the list doesn't name.
    fuzz.push(base.clone());
    fuzz.push(json!({ "type": "act", "id": "f1", "based_on": { "kind": "options", "rev": 0 }, "msg": base }));
    fuzz.push(json!({ "type": "act", "id": "f1", "based_on": { "kind": "state", "rev": 0 }, "msg": { "type": "resume_session", "session_id": 5 } }));
    for f in &fuzz {
        send(&mut p, f).await;
        let r = expect(&mut p, |m| m["type"] == "act_refused" || m["type"] == "error" || m["type"] == "start_refused").await;
        assert_ne!(r["type"], "start_refused", "{f} reached the supervisor");
    }
    // The canonical start, with a device of the phone's own: the channel's goes instead.
    let mut m = base.clone();
    m["device"] = json!({ "id": "someone-else", "name": "Not me" });
    send(&mut p, &act(m)).await;
    expect(&mut p, |m| m["type"] == "start_refused").await;

    // What the supervisor got: the hello, the read, and that one start, exactly.
    drop(p);
    let mut got = Vec::new();
    let end = tokio::time::Instant::now() + T;
    while got.len() < 3 {
        got.push(tokio::time::timeout_at(end, seen.recv()).await.expect("the bridge's frames in time").expect("the stand-in ended"));
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
    while let Ok(more) = seen.try_recv() {
        got.push(more);
    }
    assert!(got[0].contains(r#""role":"bridge""#), "{got:?}");
    assert_eq!(got[1], r#"{"type":"start_options"}"#);
    let want = ClientMsg::StartSession(StartSession { binder_id: A.into(), profile_id: Some(P.into()), isolated: true, device: Some(PhoneDevice { id: "plaintext-test".into(), name: "Test phone".into() }) });
    assert_eq!(got[2..], [serde_json::to_string(&want).unwrap()], "only the canonical start, with the channel's device");
}

#[tokio::test(flavor = "multi_thread")]
async fn off_on_the_pc_the_phone_is_told_and_no_start_goes_on() {
    use kaava_supervisor::{
        server::{ServerConfig, serve_with},
        session::SessionManager,
    };
    let dir = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    endpoint(dir.path(), listener.local_addr().unwrap().port());
    let manager = Arc::new(SessionManager::new(1 << 20));
    let shutdown = Arc::new(tokio::sync::Notify::new());
    tokio::spawn(serve_with(listener, TOKEN.into(), Arc::clone(&manager), Arc::clone(&shutdown), ServerConfig::default()));
    let (_b, port) = bridge(dir.path()).await;
    let mut p = phone(port).await;
    send(&mut p, &json!({ "type": "hello_phone", "v": 1, "app_version": "0.0.1" })).await;
    expect(&mut p, |m| m["type"] == "welcome_phone").await;
    send(&mut p, &json!({ "type": "start_options" })).await;
    assert_eq!(expect(&mut p, |m| m["type"] == "start_options").await, json!({ "type": "start_options", "on": false, "binders": [], "profiles": [], "resumable": [] }));
    for msg in [json!({ "type": "start_session", "binder_id": A }), json!({ "type": "resume_session", "session_id": 1 })] {
        let kind = if msg["type"] == "start_session" { "options" } else { "state" };
        send(&mut p, &json!({ "type": "act", "id": "o1", "based_on": { "kind": kind, "rev": if kind == "options" { 1 } else { 0 } }, "msg": msg })).await;
        assert_eq!(expect(&mut p, |m| m["type"] == "act_refused").await, json!({ "type": "act_refused", "id": "o1", "reason": "not_allowed" }));
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(manager.list().is_empty(), "something started");
    shutdown.notify_one();
    manager.kill_all();
}
