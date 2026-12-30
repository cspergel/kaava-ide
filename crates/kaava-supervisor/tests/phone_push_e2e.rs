//! Web Push to the installed phone app end to end (the phone companion plan, Task 10; gates PH7,
//! PH10): the real supervisor process, the fake Claude (no real Claude), a scratch state folder
//! with one paired device, a connection playing the bridge (`role: "bridge"`, as `kaava-bridge`
//! sends the phone's `phone_push` with the channel's device), the desktop, and a **stand-in push
//! service on 127.0.0.1 this test starts**. Nothing here reaches beyond 127.0.0.1.
//!
//! The stand-in keeps each request; the test checks the VAPID JWT (ES256 over the endpoint's
//! origin, by the key the phone was given), then opens the body with the browser's private key and
//! auth secret (RFC 8291) and compares the words: the Minimal line and the session, nothing else.
mod common;

use std::{
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use common::Client;
use kaava_ipc::{BridgeDevice, ClientMsg, Endpoint, FEATURE_PHONE_PUSH, PairRefusal, PhoneDevice, PhonePush, PhonePushRefusal, PhonePushState, Program, PushOp, PushState, PushSubscription, Role, ServerMsg, SessionId, Suite, endpoint};
use kaava_supervisor::{
    notify::webpush,
    state::{Db, phone},
};
use p256::{
    SecretKey,
    ecdsa::{Signature, VerifyingKey, signature::Verifier},
    elliptic_curve::sec1::ToEncodedPoint,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

const EXE: &str = env!("CARGO_BIN_EXE_kaava-supervisor");
const FAKE: &str = env!("CARGO_BIN_EXE_kaava-test-fake-claude");
const START: Duration = Duration::from_secs(15);
const BUSY_TITLE: &str = "\u{2736} Claude Code";
const MARKER: &str = "KAAVA-PUSH-MARKER-5d0a";
const DEVICE: &str = "ph-00112233445566aa";
const OTHER: &str = "ph-00112233445566bb";

fn stop(state: &Path) -> std::process::Output {
    Command::new(EXE).arg("stop").env("KAAVA_STATE_DIR", state).env("KAAVA_TEST", "1").stdin(Stdio::null()).output().unwrap()
}

struct StopOnDrop(PathBuf);
impl Drop for StopOnDrop {
    fn drop(&mut self) {
        let _ = stop(&self.0);
    }
}

/// One request the stand-in push service read.
#[derive(Debug, Clone)]
struct Got {
    head: String,
    body: Vec<u8>,
}

impl Got {
    fn header(&self, name: &str) -> Option<String> {
        self.head.lines().find_map(|l| l.split_once(':').filter(|(n, _)| n.trim().eq_ignore_ascii_case(name)).map(|(_, v)| v.trim().to_owned()))
    }
}

/// The stand-in push service: 201 for every path, 410 for a path with `gone` in it (the
/// subscription has expired), keeping each request.
async fn push_service() -> (u16, Arc<Mutex<Vec<Got>>>, Arc<std::sync::atomic::AtomicUsize>, tokio::task::JoinHandle<()>) {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    let got: Arc<Mutex<Vec<Got>>> = Arc::default();
    let conns: Arc<std::sync::atomic::AtomicUsize> = Arc::default();
    let (g, c) = (Arc::clone(&got), Arc::clone(&conns));
    let task = tokio::spawn(async move {
        while let Ok((mut s, _)) = l.accept().await {
            c.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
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
                            return Some(Got { head, body: buf[end + 4..].to_vec() });
                        }
                    }
                };
                let r = tokio::time::timeout(Duration::from_secs(5), read).await.ok().flatten();
                let status = if r.as_ref().is_some_and(|r| r.head.lines().next().unwrap_or_default().contains("gone")) { "410 Gone" } else { "201 Created" };
                if let Some(r) = r {
                    g.lock().unwrap().push(r);
                }
                let _ = s.write_all(format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes()).await;
                let _ = s.shutdown().await;
            });
        }
    });
    (port, got, conns, task)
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
    c.send(&ClientMsg::Spawn { program: Program::Claude, cwd: Some(cwd.to_string_lossy().into_owned()), cols: 120, rows: 30, profile: None, command: None }).await;
    let ServerMsg::Spawned { session } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. } | ServerMsg::Error { .. })).await else { panic!("not spawned") };
    c.attach(session.session_id).await;
    c.output_until(session.session_id, "fake-claude ready ").await;
    session.session_id
}

/// A turn in tab `id`, its prompt holding the marker: settled Working, then Idle (Done).
async fn turn(c: &mut Client, id: SessionId) {
    c.input(id, &format!("{MARKER} read the secret file\r")).await;
    c.output_until(id, &format!("fake-claude prompt {MARKER}")).await;
    c.input(id, "busy\r").await;
    c.expect(|m| matches!(m, ServerMsg::Signals { session_id, title, .. } if *session_id == id && title.as_deref() == Some(BUSY_TITLE))).await;
    c.input(id, "idle\r").await;
    c.expect(|m| matches!(m, ServerMsg::Trigger { session_id, .. } if *session_id == id)).await;
}

/// Waits (bounded) for the stand-in to have `n` requests.
async fn wait_posts(got: &Arc<Mutex<Vec<Got>>>, n: usize) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while got.lock().unwrap().len() < n {
        assert!(Instant::now() < deadline, "the push service had {} requests, not {n}", got.lock().unwrap().len());
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// No more requests than `n` over `wait` (bounded).
async fn still(got: &Arc<Mutex<Vec<Got>>>, n: usize, wait: Duration) {
    tokio::time::sleep(wait).await;
    assert_eq!(got.lock().unwrap().len(), n, "a push that should not have gone");
}

/// A browser's subscription keys, made here: the private key opens what the PC sends.
struct Browser {
    secret: SecretKey,
    auth: [u8; 16],
}

impl Browser {
    fn new(seed: u8) -> Self {
        let mut s = [seed; 32];
        s[0] = 1;
        Browser { secret: SecretKey::from_slice(&s).unwrap(), auth: [seed ^ 0x5a; 16] }
    }

    fn subscription(&self, endpoint: String) -> PushSubscription {
        PushSubscription { endpoint, p256dh: B64.encode(self.secret.public_key().to_encoded_point(false).as_bytes()), auth: B64.encode(self.auth) }
    }
}

/// Checks a request as a push service would (RFC 8030, 8291, 8292) and opens it: its plaintext.
fn opened(g: &Got, port: u16, key: &str, browser: &Browser) -> serde_json::Value {
    assert!(g.head.starts_with("POST /push/"), "{}", g.head);
    assert_eq!(g.header("content-encoding").as_deref(), Some("aes128gcm"));
    assert_eq!(g.header("content-type").as_deref(), Some("application/octet-stream"));
    assert_eq!(g.header("ttl").as_deref(), Some("3600"));
    let auth = g.header("authorization").expect("a VAPID authorization");
    let (t, k) = auth.strip_prefix("vapid t=").and_then(|a| a.split_once(", k=")).expect("vapid t=…, k=…");
    assert_eq!(k, key, "signed by the key the phone subscribed with");
    let parts: Vec<&str> = t.split('.').collect();
    assert_eq!(parts.len(), 3);
    let claims: serde_json::Value = serde_json::from_slice(&B64.decode(parts[1]).unwrap()).unwrap();
    assert_eq!(claims["aud"], format!("http://127.0.0.1:{port}"));
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let exp = claims["exp"].as_u64().unwrap();
    assert!(exp > now && exp <= now + 24 * 3600, "exp {exp} against now {now}");
    let vk = VerifyingKey::from_sec1_bytes(&B64.decode(k).unwrap()).unwrap();
    vk.verify(format!("{}.{}", parts[0], parts[1]).as_bytes(), &Signature::from_slice(&B64.decode(parts[2]).unwrap()).unwrap()).expect("an ES256 signature by the VAPID key");
    // Ciphertext only: the words are not in the body.
    for needle in ["Kaava", "Done", MARKER, "Shop"] {
        assert!(!g.body.windows(needle.len()).any(|w| w == needle.as_bytes()), "{needle} is plain in the body");
    }
    let plain = webpush::decrypt(&g.body, &browser.secret, &browser.auth).expect("opens with the browser's keys");
    serde_json::from_slice(&plain).unwrap()
}

async fn hello(port: u16, token: &str, role: Option<Role>) -> Client {
    let mut c = Client::connect_raw(port).await;
    c.send(&ClientMsg::Hello { token: token.into(), role }).await;
    let ServerMsg::Welcome { features, .. } = c.expect(|m| matches!(m, ServerMsg::Welcome { .. })).await else { unreachable!() };
    assert!(features.iter().any(|f| f == FEATURE_PHONE_PUSH), "{features:?}");
    c
}

/// The next `error` (bounded), other messages passed over.
async fn error(c: &mut Client) -> String {
    let deadline = tokio::time::Instant::now() + common::T;
    loop {
        match tokio::time::timeout_at(deadline, c.next()).await.expect("no error in time") {
            common::Frame::Msg(ServerMsg::Error { message }) => return message,
            common::Frame::Output(id, data) => c.record(id, &data),
            common::Frame::Closed => panic!("closed"),
            common::Frame::Msg(_) => {}
        }
    }
}

fn dev(id: &str) -> PhoneDevice {
    PhoneDevice { id: id.into(), name: "Test iPhone".into() }
}

async fn ask(b: &mut Client, op: PushOp, sub: Option<PushSubscription>, device: &str) -> PhonePushState {
    b.send(&ClientMsg::PhonePush(PhonePush { op, subscription: sub, device: Some(dev(device)), skip_linked: None })).await;
    let ServerMsg::PhonePush(s) = b.expect(|m| matches!(m, ServerMsg::PhonePush(_))).await else { unreachable!() };
    s
}

async fn skip(b: &mut Client, on: Option<bool>, device: &str) -> PhonePushState {
    b.send(&ClientMsg::PhonePush(PhonePush { op: PushOp::SkipLinked, subscription: None, device: Some(dev(device)), skip_linked: on })).await;
    let ServerMsg::PhonePush(s) = b.expect(|m| matches!(m, ServerMsg::PhonePush(_))).await else { unreachable!() };
    s
}

#[tokio::test(flavor = "multi_thread")]
async fn a_paired_phone_subscribes_and_is_pushed_minimal_words_encrypted_and_revoke_ends_it() {
    let dir = tempfile::tempdir().unwrap();
    let (state, claude, bin) = (dir.path().join("state"), dir.path().join("claude"), dir.path().join("bin"));
    let home = dir.path().join(format!("{MARKER}-home"));
    let (shop, site, docs) = (home.join(MARKER).join("Shop"), home.join("Site"), home.join("Docs"));
    for d in [&state, &claude.join("sessions"), &claude.join("projects"), &bin, &shop, &site, &docs] {
        std::fs::create_dir_all(d).unwrap();
    }
    let fake = bin.join("claude.exe");
    std::fs::copy(FAKE, &fake).unwrap();
    std::fs::write(format!("{}.claude-dir", fake.display()), claude.to_string_lossy().as_bytes()).unwrap();
    // Two paired devices, as pairing keeps them (Task 6), before the supervisor starts.
    {
        let (mut db, _) = Db::open(&state, Arc::new(|| std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64)).unwrap();
        let wrap = db.wrap().unwrap();
        for id in [DEVICE, OTHER] {
            phone::add(&mut db, &*wrap, &BridgeDevice { id: id.into(), name: "Test iPhone".into(), suite: Suite::X25519, public: B64.encode([7u8; 32]) }).unwrap();
        }
    }
    let (port, got, conns, server) = push_service().await;
    let _stop = StopOnDrop(state.clone());
    let (child, ep) = start(&state, &fake, &claude);

    let mut pc = hello(ep.port, &ep.token, None).await;
    pc.send(&ClientMsg::WatchSignals).await;
    pc.send(&ClientMsg::WatchTriggers).await;
    pc.send(&ClientMsg::PhoneDevices).await;
    let mut b = hello(ep.port, &ep.token, Some(Role::Bridge)).await;
    let browser = Browser::new(3);
    let endpoint = format!("http://127.0.0.1:{port}/push/{MARKER}-token");

    // Phone off: subscribing is taken (it is the phone's own), but nothing is pushed.
    let s = ask(&mut b, PushOp::State, None, DEVICE).await;
    assert!(!s.on && s.refused.is_none());
    let key = s.key.clone();
    assert_eq!(B64.decode(&key).unwrap().len(), 65);

    // Failing cases first: nothing is kept and nothing reached.
    let refused = [
        (browser.subscription("https://example.com/push/x".into()), PhonePushRefusal::Host),
        (browser.subscription("https://web.push.apple.com.example.com/x".into()), PhonePushRefusal::Host),
        (browser.subscription(format!("http://localhost:{port}/push/x")), PhonePushRefusal::Host),
        (PushSubscription { auth: B64.encode([1u8; 15]), ..browser.subscription(endpoint.clone()) }, PhonePushRefusal::Shape),
        (PushSubscription { p256dh: B64.encode([4u8; 65]), ..browser.subscription(endpoint.clone()) }, PhonePushRefusal::Shape),
    ];
    for (sub, why) in refused {
        let s = ask(&mut b, PushOp::Subscribe, Some(sub), DEVICE).await;
        assert_eq!((s.on, s.refused), (false, Some(why)));
    }
    let s = ask(&mut b, PushOp::Subscribe, None, DEVICE).await;
    assert_eq!(s.refused, Some(PhonePushRefusal::Shape), "subscribe needs a subscription");
    // A device that isn't paired (an unpaired channel can't name one; a revoked one is gone).
    let s = ask(&mut b, PushOp::Subscribe, Some(browser.subscription(endpoint.clone())), "ph-not-paired-00").await;
    assert_eq!((s.on, s.refused), (false, Some(PhonePushRefusal::Device)));
    // Not from the desktop's connection, and not from the role without a device.
    pc.send(&ClientMsg::PhonePush(PhonePush { op: PushOp::Subscribe, subscription: Some(browser.subscription(endpoint.clone())), device: Some(dev(DEVICE)), skip_linked: None })).await;
    assert!(error(&mut pc).await.contains("through the bridge only"));
    b.send(&ClientMsg::PhonePush(PhonePush { op: PushOp::Subscribe, subscription: Some(browser.subscription(endpoint.clone())), device: None, skip_linked: None })).await;
    assert_eq!(error(&mut b).await, "not allowed for this role: device");
    // And Send test is the desktop's.
    b.send(&ClientMsg::PhonePushTest { device_id: DEVICE.into() }).await;
    assert_eq!(error(&mut b).await, "not allowed for this role");
    assert_eq!(conns.load(std::sync::atomic::Ordering::SeqCst), 0, "a refused subscription reached the push service");

    // The real one: kept, sealed, shown on the desktop.
    let s = ask(&mut b, PushOp::Subscribe, Some(browser.subscription(endpoint.clone())), DEVICE).await;
    assert_eq!((s.on, s.refused, s.key.as_str()), (true, None, key.as_str()));
    pc.expect(|m| matches!(m, ServerMsg::PhoneDevices { devices } if devices.iter().any(|d| d.id == DEVICE && d.push.is_some()) && devices.iter().any(|d| d.id == OTHER && d.push.is_none()))).await;
    // The skip switch (phone approvals): off by default, set per device, kept; a set without a
    // value is refused; an unpaired device can't set one.
    assert!(!s.skip_linked, "off by default");
    let s = skip(&mut b, Some(true), DEVICE).await;
    assert_eq!((s.on, s.skip_linked, s.refused), (true, true, None));
    assert!(ask(&mut b, PushOp::State, None, DEVICE).await.skip_linked, "kept");
    assert_eq!(skip(&mut b, None, DEVICE).await.refused, Some(PhonePushRefusal::Shape));
    assert_eq!(skip(&mut b, Some(true), "ph-not-paired-00").await.refused, Some(PhonePushRefusal::Device));
    assert!(!skip(&mut b, Some(false), DEVICE).await.skip_linked);
    let other = Browser::new(9);
    assert!(ask(&mut b, PushOp::Subscribe, Some(other.subscription(format!("http://127.0.0.1:{port}/push/gone"))), OTHER).await.on);

    // Phone off: a Done is pushed to no one.
    let a = spawn(&mut pc, &shop).await;
    turn(&mut pc, a).await;
    still(&got, 0, Duration::from_millis(1500)).await;
    // Send test while off: refused, nothing sent.
    pc.send(&ClientMsg::PhonePushTest { device_id: DEVICE.into() }).await;
    pc.expect(|m| matches!(m, ServerMsg::PairRefused { reason: PairRefusal::Off, .. })).await;

    // Phone on. A Done in Shop: to both devices, the words and the session only.
    pc.send(&ClientMsg::SetSetting { key: "phone".into(), value: "on".into() }).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    turn(&mut pc, a).await;
    wait_posts(&got, 2).await;
    let posts = got.lock().unwrap().clone();
    let mine = posts.iter().find(|g| g.head.contains(&format!("/push/{MARKER}-token"))).expect("the device's push");
    assert_eq!(opened(mine, port, &key, &browser), serde_json::json!({ "title": "Kaava", "body": "🟢 Shop · a tab Done", "session": a }));
    assert_eq!(mine.header("urgency").as_deref(), Some("normal"));
    let gone = posts.iter().find(|g| g.head.contains("/push/gone")).expect("the other device's push");
    assert_eq!(opened(gone, port, &key, &other)["body"], "🟢 Shop · a tab Done");
    // The other's push service said 410: its subscription is deleted.
    pc.expect(|m| matches!(m, ServerMsg::PhoneDevices { devices } if devices.iter().any(|d| d.id == OTHER && d.push.is_none()) && devices.iter().any(|d| d.id == DEVICE && d.push.as_ref().is_some_and(|p| p.last.as_ref().is_some_and(|l| l.state == PushState::Sent))))).await;

    // The rate, its boundary: a second Done in Shop within 2 minutes is dropped, one in Site goes.
    turn(&mut pc, a).await;
    still(&got, 2, Duration::from_millis(1500)).await;
    let c = spawn(&mut pc, &site).await;
    turn(&mut pc, c).await;
    wait_posts(&got, 3).await;
    assert_eq!(opened(&got.lock().unwrap()[2], port, &key, &browser)["body"], "🟢 Site · a tab Done");

    // Send test: the test words, no session.
    pc.send(&ClientMsg::PhonePushTest { device_id: DEVICE.into() }).await;
    wait_posts(&got, 4).await;
    assert_eq!(opened(&got.lock().unwrap()[3], port, &key, &browser), serde_json::json!({ "title": "Kaava", "body": "Kaava · a test message: push works" }));
    pc.send(&ClientMsg::PhonePushTest { device_id: OTHER.into() }).await;
    pc.expect(|m| matches!(m, ServerMsg::PairRefused { reason: PairRefusal::NoPush, .. })).await;

    // Revoke: its subscription goes, and a Done in Docs is pushed to no one.
    pc.send(&ClientMsg::PhoneRevoke { device_id: DEVICE.into() }).await;
    pc.expect(|m| matches!(m, ServerMsg::PhoneDevices { devices } if !devices.iter().any(|d| d.id == DEVICE))).await;
    let d = spawn(&mut pc, &docs).await;
    turn(&mut pc, d).await;
    still(&got, 4, Duration::from_millis(1500)).await;
    pc.send(&ClientMsg::PhonePushTest { device_id: DEVICE.into() }).await;
    pc.expect(|m| matches!(m, ServerMsg::PairRefused { reason: PairRefusal::NoDevice, .. })).await;
    let s = ask(&mut b, PushOp::Subscribe, Some(browser.subscription(endpoint.clone())), DEVICE).await;
    assert_eq!(s.refused, Some(PhonePushRefusal::Device), "a revoked device can't subscribe again");

    drop((pc, b));
    assert!(stop(&state).status.success());
    let mut child = child;
    let deadline = Instant::now() + START;
    while child.try_wait().unwrap().is_none() {
        assert!(Instant::now() < deadline, "the supervisor did not exit");
        std::thread::sleep(Duration::from_millis(50));
    }
    server.abort();
    // The subscription's endpoint and keys are nowhere plain in Kaava's files.
    let sub = browser.subscription(endpoint);
    for f in ["state.db", "state.db-wal", "state.db-shm", "supervisor.log"] {
        let bytes = std::fs::read(state.join(f)).unwrap_or_default();
        for needle in [format!("{MARKER}-token"), sub.p256dh.clone(), sub.auth.clone()] {
            assert!(!bytes.windows(needle.len()).any(|w| w == needle.as_bytes()), "{needle} is plain in {f}");
        }
    }
}

// ---- Phone approvals, the Claude path (the ACP plan's §2.7, Task X9; gates PA1, PA2, PA4) ----
//
// In process: the real Web Push hub (real encryption and VAPID, a real state database), a stand-in
// session manager whose tabs' facts each case plants (the Spy's tool and waiting, the sealed link),
// and the stand-in push service above. A Needs you takes 60 s settled in the real feed; here the
// stand-in hands the hub's sink the trigger itself.

mod approvals {
    use std::collections::HashMap;

    use kaava_ipc::{PushWait, TriggerKind, push::Trigger};
    use kaava_supervisor::{
        notify::{Host, TabFacts, triggers::Sink},
        phone_push::Hub,
        state::Store,
    };

    use super::*;

    #[derive(Default)]
    struct Tabs {
        sink: Mutex<Option<Sink>>,
        tabs: Mutex<HashMap<SessionId, TabFacts>>,
    }

    impl Host for Tabs {
        fn watch_triggers(&self, sink: Sink) -> u64 {
            *self.sink.lock().unwrap() = Some(sink);
            1
        }
        fn unwatch_triggers(&self, _: u64) {
            *self.sink.lock().unwrap() = None;
        }
        fn push_facts(&self, id: SessionId) -> Option<TabFacts> {
            self.tabs.lock().unwrap().get(&id).cloned()
        }
    }

    impl Tabs {
        fn fire(&self, session_id: SessionId, kind: TriggerKind) {
            let sink = self.sink.lock().unwrap().clone().expect("the hub listens");
            let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64;
            assert!(sink(Trigger { session_id, kind, at }));
        }
    }

    /// The fields a push may carry, and nothing else.
    const FIELDS: [&str; 6] = ["title", "body", "session", "tool", "kind", "link"];

    fn link_cases() -> Vec<(String, bool)> {
        let raw: serde_json::Value = serde_json::from_str(include_str!("../../kaava-ipc/fixtures/bridge_msgs.json")).unwrap();
        raw["remote_link_cases"].as_array().unwrap().iter().map(|c| (c["url"].as_str().unwrap().to_owned(), c["ok"].as_bool().unwrap())).collect()
    }

    fn tab(n: u32, waiting: Option<&str>, tool: Option<&str>, link: Option<&str>) -> TabFacts {
        // Each case its own project (the rate is one per project per 2 minutes); markers in its paths.
        TabFacts {
            cwd: Some(format!(r"C:\Users\{MARKER}\Work\P{n}")),
            key: None,
            files: vec![format!(r"C:\Users\{MARKER}\secret.rs")],
            tests: None,
            waiting: waiting.map(str::to_owned),
            tool: tool.map(str::to_owned),
            link: link.map(str::to_owned),
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_needs_you_names_the_tool_and_carries_only_a_good_link_and_the_skip_switch_skips_only_covered_ones() {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(dir.path()).unwrap());
        let (port, got, conns, server) = push_service().await;
        let (mine, skipper) = (Browser::new(4), Browser::new(5));
        let (sub_mine, sub_skip) = (mine.subscription(format!("http://127.0.0.1:{port}/push/mine")), skipper.subscription(format!("http://127.0.0.1:{port}/push/skipper")));
        store
            .exec(move |db| {
                let wrap = db.wrap().unwrap();
                for id in [DEVICE, OTHER] {
                    phone::add(db, &*wrap, &BridgeDevice { id: id.into(), name: "Test iPhone".into(), suite: Suite::X25519, public: B64.encode([7u8; 32]) })?;
                }
                phone::push_set(db, &*wrap, DEVICE, &sub_mine)?;
                phone::push_set(db, &*wrap, OTHER, &sub_skip)?;
                // OTHER's skip switch is on (it is off by default: DEVICE's never was set).
                assert!(phone::set_skip_linked(db, OTHER, true)?);
                Ok(())
            })
            .unwrap();
        let key = store
            .exec(|db| {
                let wrap = db.wrap().unwrap();
                webpush::Vapid::from_secret(&phone::vapid(db, &*wrap)?)
            })
            .unwrap()
            .public_b64();
        let tabs = Arc::new(Tabs::default());
        let hub = Hub::start_with(Arc::clone(&store), Arc::clone(&tabs) as Arc<dyn Host>, true, vec![Duration::from_millis(10); 2], true).await.unwrap();

        let open = |n: usize| -> Vec<(&'static str, serde_json::Value)> {
            got.lock().unwrap()[..n]
                .iter()
                .map(|g| {
                    let (who, b) = if g.head.contains("/push/mine") { ("mine", &mine) } else { ("skipper", &skipper) };
                    (who, opened(g, port, &key, b))
                })
                .collect()
        };
        let mut sent = 0;

        // PA2: each link fixture as the session's sealed link. Only a good one is carried; the
        // skipping device gets no push for a session with one (Claude's own covers it).
        let cases = link_cases();
        assert!(cases.iter().any(|c| c.1) && cases.iter().any(|c| !c.1));
        for (i, (url, ok)) in cases.iter().enumerate() {
            let n = i as u32 + 1;
            tabs.tabs.lock().unwrap().insert(n, tab(n, Some("permission prompt"), Some("Bash"), Some(url)));
            tabs.fire(n, TriggerKind::NeedsYou);
            let want = if *ok { 1 } else { 2 };
            sent += want;
            wait_posts(&got, sent).await;
            still(&got, sent, Duration::from_millis(150)).await;
            for (who, p) in &open(sent)[sent - want..] {
                assert_eq!(p["body"], format!("🟠 P{n} · a tab needs you · Bash"), "{url}");
                assert_eq!((p["session"].as_u64(), p["tool"].as_str(), p["kind"].as_str()), (Some(n as u64), Some("Bash"), Some("permission")));
                assert_eq!(p.get("link").and_then(|l| l.as_str()), ok.then_some(url.as_str()), "{url}");
                if *ok {
                    assert_eq!(*who, "mine", "the skip switch: no push to the skipping device for a covered session");
                }
            }
        }

        // PA1: the words and kinds, a hostile tool name left out; a session with no link reaches both.
        let base = cases.len() as u32 + 1;
        let long = "W".repeat(25);
        let words = [
            (Some("permission prompt"), Some("Bash; rm -rf ~ <img src=x>"), "needs you", None, Some(PushWait::Permission)),
            (Some("permission prompt"), Some(long.as_str()), "needs you", None, Some(PushWait::Permission)),
            (Some("input needed"), Some("AskUserQuestion"), "has a question", None, Some(PushWait::Question)),
            (Some("plan approval"), Some("ExitPlanMode"), "needs you", None, Some(PushWait::Dialog)),
            (None, Some("Edit"), "needs you", None, None),
            (Some("permission prompt"), Some("WebFetch"), "needs you · WebFetch", Some("WebFetch"), Some(PushWait::Permission)),
        ];
        for (i, (waiting, tool, says, sent_tool, kind)) in words.iter().enumerate() {
            let n = base + i as u32;
            tabs.tabs.lock().unwrap().insert(n, tab(n, *waiting, *tool, None));
            tabs.fire(n, TriggerKind::NeedsYou);
            sent += 2;
            wait_posts(&got, sent).await;
            for (_, p) in &open(sent)[sent - 2..] {
                assert_eq!(p["body"], format!("🟠 P{n} · a tab {says}"));
                assert_eq!(p.get("tool").and_then(|t| t.as_str()), *sent_tool);
                assert_eq!(p.get("kind").cloned(), kind.map(|k| serde_json::to_value(k).unwrap()));
                assert!(p.get("link").is_none(), "no link: none sent");
            }
        }
        // A Done names no tool and carries no link, even for a session with one; the skipping device gets it.
        let n = base + words.len() as u32;
        tabs.tabs.lock().unwrap().insert(n, tab(n, Some("permission prompt"), Some("Bash"), Some("https://claude.ai/code/session_01AbC?from=cli")));
        tabs.fire(n, TriggerKind::Done);
        sent += 2;
        wait_posts(&got, sent).await;
        for (_, p) in &open(sent)[sent - 2..] {
            assert_eq!(p, &serde_json::json!({ "title": "Kaava", "body": format!("🟢 P{n} · a tab Done"), "session": n }));
        }

        // Every payload: only the known fields, and never a marker (no command, path, title or prompt).
        for (_, p) in open(sent) {
            assert!(p.as_object().unwrap().keys().all(|k| FIELDS.contains(&k.as_str())), "{p}");
            assert!(!p.to_string().contains(MARKER), "{p}");
        }
        // PA4: no new egress. Every connection went to the one push service, one per push.
        still(&got, sent, Duration::from_millis(200)).await;
        assert_eq!(conns.load(std::sync::atomic::Ordering::SeqCst), sent, "one connection per push, to the push service only");
        drop(hub);
        server.abort();
    }
}
