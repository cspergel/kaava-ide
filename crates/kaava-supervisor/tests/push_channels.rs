//! Push channels end to end (the phone companion plan, Part 1; gates N1–N5): the real `Push`, a
//! real state database (real DPAPI), the trigger feed, and a **loopback HTTP server this test
//! starts and stops**. No test here sends anything beyond 127.0.0.1.
//!
//! The host is a stand-in for the session manager: its trigger hub is the real one, and its tabs'
//! facts are what each test plants (markers in folders and file paths).

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};

use kaava_ipc::{PushEdit, PushKeySlot, PushKind, PushLevel, PushState, ServerMsg, SessionId, TriggerKind, profiles::SecretText};
use kaava_supervisor::{
    agents::Phase,
    notify::{
        Host, Push, TabFacts,
        egress::{self, Allowed, Egress, Outcome, Request},
        levels::{self, Event, Facts},
        ntfy,
        triggers::{Sink, TriggerHub},
        webhook,
    },
    state::Store,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

/// Every test here counts requests; one at a time.
static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

const MARKER: &str = "KAAVA-MARKER-7f3e9c";
const TOKEN: &str = "tk-KAAVA-MARKER-7f3e9c-token";

/// One request the loopback server read.
#[derive(Debug, Clone)]
struct Got {
    head: String,
    body: Vec<u8>,
}

impl Got {
    fn header(&self, name: &str) -> Option<String> {
        self.head.lines().find_map(|l| l.split_once(':').filter(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.trim().to_owned()))
    }
}

/// A loopback HTTP/1.1 server: answers each connection with the next status of `statuses` (the
/// last one again once they run out), and keeps what it read.
struct Server {
    port: u16,
    got: Arc<Mutex<Vec<Got>>>,
    conns: Arc<std::sync::atomic::AtomicUsize>,
    task: tokio::task::JoinHandle<()>,
}

impl Server {
    async fn start(statuses: Vec<(u16, Option<String>)>) -> Server {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        let got: Arc<Mutex<Vec<Got>>> = Arc::default();
        let conns: Arc<std::sync::atomic::AtomicUsize> = Arc::default();
        let (g, c) = (Arc::clone(&got), Arc::clone(&conns));
        let task = tokio::spawn(async move {
            let mut n = 0usize;
            loop {
                let Ok((mut s, _)) = l.accept().await else { return };
                c.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let (status, location) = statuses.get(n).or(statuses.last()).cloned().unwrap_or((200, None));
                n += 1;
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
                    if let Ok(Some(r)) = tokio::time::timeout(Duration::from_secs(5), read).await {
                        g.lock().unwrap().push(r);
                    }
                    let loc = location.map(|l| format!("Location: {l}\r\n")).unwrap_or_default();
                    let _ = s.write_all(format!("HTTP/1.1 {status} X\r\n{loc}Content-Length: 0\r\nConnection: close\r\n\r\n").as_bytes()).await;
                    let _ = s.shutdown().await;
                });
            }
        });
        Server { port, got, conns, task }
    }

    fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    fn got(&self) -> Vec<Got> {
        self.got.lock().unwrap().clone()
    }

    fn conns(&self) -> usize {
        self.conns.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Waits (bounded, 5 s) until it has had `n` connections.
    async fn wait_conns(&self, n: usize) {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while self.conns() < n && self.got().len() < n {
            assert!(tokio::time::Instant::now() < deadline, "waited 5 s for {n} connections, had {}", self.conns());
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        // Its reader keeps what it read just after the accept.
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while self.got().len() < n && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// The session manager's stand-in: the real trigger hub, planted facts.
#[derive(Default)]
struct FakeHost {
    hub: Option<Arc<TriggerHub>>,
    tabs: Mutex<HashMap<SessionId, TabFacts>>,
}

impl Host for FakeHost {
    fn watch_triggers(&self, sink: Sink) -> u64 {
        self.hub.as_ref().unwrap().add(sink, &[], 0)
    }
    fn unwatch_triggers(&self, token: u64) {
        self.hub.as_ref().unwrap().remove(token)
    }
    fn push_facts(&self, id: SessionId) -> Option<TabFacts> {
        self.tabs.lock().unwrap().get(&id).cloned()
    }
}

struct World {
    _dir: tempfile::TempDir,
    dir: std::path::PathBuf,
    store: Arc<Store>,
    hub: Arc<TriggerHub>,
    host: Arc<FakeHost>,
    push: Arc<Push>,
}

const BACKOFF: [Duration; 2] = [Duration::from_millis(20), Duration::from_millis(40)];

async fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().to_path_buf();
    let store = Arc::new(Store::open(&path).unwrap());
    let hub = TriggerHub::new();
    let host = Arc::new(FakeHost { hub: Some(Arc::clone(&hub)), tabs: Mutex::default() });
    // The desktop's layout names tab "key-2" chip 2 (`chips`, by the session's key).
    store
        .exec(|db| {
            db.conn().execute("INSERT INTO layouts (client, project_path, json, updated_at) VALUES ('desktop', '', ?1, 0)", [r#"{"chips":{"key-2":2,"key-5":5}}"#])?;
            Ok(())
        })
        .unwrap();
    let push = Push::start_with(Arc::clone(&store), Arc::clone(&host) as Arc<dyn Host>, BACKOFF.to_vec()).await.unwrap();
    World { _dir: dir, dir: path, store, hub, host, push }
}

impl World {
    fn tab(&self, id: SessionId, f: TabFacts) {
        self.host.tabs.lock().unwrap().insert(id, f);
    }

    /// A turn ends in tab `id` (settled Working, then Idle).
    fn done(&self, id: SessionId) {
        self.hub.phase(id, Some(Phase::Working), egress_now());
        self.hub.phase(id, Some(Phase::Idle), egress_now());
    }

    fn channels(&self) -> Vec<kaava_ipc::PushChannel> {
        match self.push.channels_msg() {
            ServerMsg::PushChannels { channels } => channels,
            m => panic!("{m:?}"),
        }
    }

    fn channel(&self, k: PushKind) -> kaava_ipc::PushChannel {
        self.channels().into_iter().find(|c| c.kind == k).unwrap()
    }

    async fn ntfy_on(&self, server: &Server, level: PushLevel) {
        self.push.save(PushEdit { kind: PushKind::Ntfy, on: true, level, url: Some(server.url()), header: None, new_topic: false, quiet: None }).await.unwrap();
    }

    async fn webhook_on(&self, url: &str, level: PushLevel) {
        self.push.key(PushKind::Webhook, PushKeySlot::Url, Some(SecretText::new(url.into()))).await.unwrap();
        self.push.save(PushEdit { kind: PushKind::Webhook, on: true, level, url: None, header: Some("X-Kaava-Secret".into()), new_topic: false, quiet: None }).await.unwrap();
    }
}

fn egress_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64
}

/// The App tab whose words are the preview's: chip 2, three files, 12 tests passed.
fn app_tab() -> TabFacts {
    TabFacts { cwd: Some(r"C:\Work\App".into()), key: Some("key-2".into()), files: levels::sample().files, tests: Some((12, 0)), ..TabFacts::default() }
}

/// Markers in every folder a tab's facts carry: its project's parents and its files' folders.
fn marked_tab() -> TabFacts {
    TabFacts {
        cwd: Some(format!(r"C:\Users\{MARKER}\{MARKER}-plans\Shop")),
        key: Some("key-5".into()),
        files: vec![format!(r"C:\Users\{MARKER}\Shop\{MARKER}\main.rs"), format!(r"C:\{MARKER}\Shop\src\lib.rs")],
        tests: Some((3, 1)),
        ..TabFacts::default()
    }
}

/// N1/N5: off by default; off, a storm of triggers reaches nobody: no sink, no client, no task,
/// no request.
#[tokio::test]
async fn off_by_default_and_off_is_zero() {
    let _s = SERIAL.lock().await;
    let w = world().await;
    let server = Server::start(vec![(200, None)]).await;
    let before = egress::ATTEMPTS.load(std::sync::atomic::Ordering::SeqCst);
    for c in w.channels() {
        assert_eq!((c.on, c.level, c.key_set, c.url_set, c.last.clone()), (false, PushLevel::Minimal, false, false, None), "{:?}", c.kind);
    }
    assert_eq!(w.channel(PushKind::Ntfy).url, "https://ntfy.sh", "the default server, shown");
    assert!(!w.push.running());
    assert_eq!((w.hub.sinks(), w.hub.active()), (0, false));
    w.tab(2, app_tab());
    for _ in 0..50 {
        w.done(2);
    }
    w.hub.exit(2, Some(1), egress_now());
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!((server.conns(), w.hub.tracked()), (0, 0));
    // A test while off sends nothing.
    assert!(w.push.test(PushKind::Ntfy).await.unwrap_err().contains("off"));
    // On, then off again: back to nothing.
    w.ntfy_on(&server, PushLevel::Minimal).await;
    assert!(w.push.running() && w.hub.active());
    w.push.save(PushEdit { kind: PushKind::Ntfy, on: false, level: PushLevel::Minimal, url: None, header: None, new_topic: false, quiet: None }).await.unwrap();
    assert!(!w.push.running(), "off: no client, no sink");
    assert_eq!((w.hub.sinks(), w.hub.tracked()), (0, 0));
    w.done(2);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(server.conns(), 0);
    assert_eq!(egress::ATTEMPTS.load(std::sync::atomic::Ordering::SeqCst), before, "no request was even tried");
}

/// N2 and the key: ntfy sends exactly the preview's bytes, the token in its header only.
#[tokio::test]
async fn ntfy_sends_the_previews_bytes_with_its_token_in_the_header_only() {
    let _s = SERIAL.lock().await;
    let server = Server::start(vec![(200, None)]).await;
    // A world per level: the same project each time, so the preview's words, and its own rate.
    for level in [PushLevel::Minimal, PushLevel::Summary, PushLevel::Detailed] {
        let w = world().await;
        w.ntfy_on(&server, level).await;
        w.push.key(PushKind::Ntfy, PushKeySlot::Token, Some(SecretText::new(TOKEN.into()))).await.unwrap();
        let ch = w.channel(PushKind::Ntfy);
        let topic = ch.topic.clone().unwrap();
        assert!(ntfy::is_topic(&topic) && topic.starts_with("kaava-") && ch.key_set, "{ch:?}");
        let preview = ch.preview;
        assert_eq!(preview, ntfy::body(&topic, &levels::message(Event::Trigger(TriggerKind::Done), &levels::sample(), level)));
        // A tab whose facts are the preview's.
        let id = 2;
        w.tab(id, app_tab());
        let n = server.got().len();
        w.done(id);
        server.wait_conns(n + 1).await;
        let got = server.got().pop().unwrap();
        assert_eq!(String::from_utf8(got.body.clone()).unwrap(), preview, "{level:?}: the bytes sent are the preview's");
        assert!(got.head.starts_with("POST / HTTP/1.1"), "{}", got.head);
        assert_eq!(got.header("authorization").as_deref(), Some(format!("Bearer {TOKEN}").as_str()));
        assert!(!got.body.windows(TOKEN.len()).any(|x| x == TOKEN.as_bytes()), "the token in the body");
        assert_eq!(got.header("content-type").as_deref(), Some("application/json"));
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while w.channel(PushKind::Ntfy).last.is_none() {
            assert!(tokio::time::Instant::now() < deadline);
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert_eq!(w.channel(PushKind::Ntfy).last.unwrap().state, PushState::Sent);
    }
    assert_eq!(server.conns(), 3);
}

/// N3: markers in the tab's folders and files' folders never leave the PC; at Minimal and Summary
/// no file name either. Keys are in neither the body, the client's messages nor the database.
#[tokio::test]
async fn markers_and_keys_stay_on_the_pc() {
    let _s = SERIAL.lock().await;
    let w = world().await;
    let server = Server::start(vec![(200, None)]).await;
    let hook = format!("{}/hooks/{MARKER}-path?token={MARKER}", server.url());
    w.webhook_on(&hook, PushLevel::Minimal).await;
    w.push.key(PushKind::Webhook, PushKeySlot::Token, Some(SecretText::new(TOKEN.into()))).await.unwrap();
    let mut ids = 10;
    for level in [PushLevel::Minimal, PushLevel::Summary, PushLevel::Detailed] {
        w.push.save(PushEdit { kind: PushKind::Webhook, on: true, level, url: None, header: None, new_topic: false, quiet: None }).await.unwrap();
        ids += 1;
        // Each round its own project name (the rate is per project).
        let mut tab = marked_tab();
        tab.cwd = Some(format!(r"C:\Users\{MARKER}\{MARKER}-plans\Shop{ids}"));
        w.tab(ids, tab);
        let n = server.got().len();
        w.done(ids);
        server.wait_conns(n + 1).await;
        let got = server.got().pop().unwrap();
        let body = String::from_utf8(got.body.clone()).unwrap();
        assert!(!body.contains(MARKER), "{level:?}: a marker left the PC: {body}");
        assert!(!body.contains(TOKEN), "{level:?}: the key is in the body");
        assert_eq!(got.header("x-kaava-secret").as_deref(), Some(TOKEN), "the secret header carries it");
        assert!(got.head.starts_with(&format!("POST /hooks/{MARKER}-path?token={MARKER} ")), "the URL is the one entered: {}", got.head);
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["project"], format!("Shop{ids}"));
        assert_eq!(v["tab"], "S05");
        match level {
            PushLevel::Minimal => {
                assert_eq!(body, webhook::body(&levels::message(Event::Trigger(TriggerKind::Done), &Facts { project: format!("Shop{ids}"), chip: Some(5), ..Facts::default() }, level), v["at"].as_u64().unwrap()));
                assert!(!body.contains("main.rs") && v.get("files").is_none() && v.get("tests").is_none());
            }
            PushLevel::Summary => {
                assert!(!body.contains("main.rs") && !body.contains("lib.rs"), "{body}");
                assert_eq!((v["files"].as_u64(), v["tests"]["failed"].as_u64()), (Some(2), Some(1)));
            }
            PushLevel::Detailed => assert_eq!(v["file_names"], serde_json::json!(["main.rs", "lib.rs"])),
        }
    }
    // What a client is told: the host, never the URL or a key.
    let ch = w.channel(PushKind::Webhook);
    assert_eq!((ch.url.as_str(), ch.url_set, ch.key_set), ("127.0.0.1", true, true));
    let wire = serde_json::to_string(&w.push.channels_msg()).unwrap();
    assert!(!wire.contains(MARKER) && !wire.contains(TOKEN), "{wire}");
    // The database (its file and its log) holds neither, in any form.
    w.store.exec(|db| Ok(db.conn().execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?)).unwrap();
    for f in ["state.db", "state.db-wal"] {
        let bytes = std::fs::read(w.dir.join(f)).unwrap_or_default();
        for needle in [MARKER, TOKEN] {
            let utf16: Vec<u8> = needle.encode_utf16().flat_map(u16::to_le_bytes).collect();
            assert!(!bytes.windows(needle.len()).any(|x| x == needle.as_bytes()), "{needle} in {f}");
            assert!(!bytes.windows(utf16.len()).any(|x| x == &utf16[..]), "{needle} in {f} (UTF-16)");
        }
    }
}

/// The allow-list: a request to anything but the configured origin is refused before a
/// connection, and a redirect is never followed.
#[tokio::test]
async fn only_the_configured_host_is_reached() {
    let _s = SERIAL.lock().await;
    let a = Server::start(vec![(302, None)]).await;
    let b = Server::start(vec![(200, None)]).await;
    let e = Egress::new().unwrap();
    let allowed = Allowed::of(&egress::check_url(&a.url()).unwrap());
    let to_b = Request { url: egress::check_url(&b.url()).unwrap(), content_type: "application/json", headers: vec![], secret: None, body: b"{}".to_vec() };
    assert_eq!(e.post(&allowed, to_b).await, Outcome::Refused);
    assert_eq!(b.conns(), 0, "another port on this PC was reached");
    // A redirect to b.
    let w = world().await;
    let redirect = Server::start(vec![(302, Some(format!("{}/elsewhere", b.url())))]).await;
    w.webhook_on(&redirect.url(), PushLevel::Minimal).await;
    w.tab(2, app_tab());
    w.done(2);
    redirect.wait_conns(1).await;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while w.channel(PushKind::Webhook).last.is_none() {
        assert!(tokio::time::Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!((redirect.conns(), b.conns()), (1, 0), "the redirect was followed, or tried again");
    let ch = w.channel(PushKind::Webhook);
    assert_eq!((ch.last.unwrap().state, ch.paused), (PushState::Failed, true));
    // Not even a URL to another host can be saved as ntfy's server in plain http.
    assert!(w.push.save(PushEdit { kind: PushKind::Ntfy, on: true, level: PushLevel::Minimal, url: Some("http://ntfy.sh".into()), header: None, new_topic: false, quiet: None }).await.is_err());
    assert!(w.push.key(PushKind::Webhook, PushKeySlot::Url, Some(SecretText::new("http://example.com/hook".into()))).await.is_err());
}

/// B2.7: a failing server gets 3 tries, then the channel pauses ("Failed") and stops listening:
/// no loop. A test that goes through lifts the pause.
#[tokio::test]
async fn failures_retry_three_times_then_pause() {
    let _s = SERIAL.lock().await;
    let w = world().await;
    let server = Server::start(vec![(500, None), (503, None), (500, None), (200, None)]).await;
    w.ntfy_on(&server, PushLevel::Minimal).await;
    w.tab(2, app_tab());
    w.done(2);
    server.wait_conns(3).await;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while !w.channel(PushKind::Ntfy).paused {
        assert!(tokio::time::Instant::now() < deadline, "never paused");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let ch = w.channel(PushKind::Ntfy);
    let last = ch.last.clone().unwrap();
    assert_eq!((last.state, last.detail.as_deref(), ch.on), (PushState::Failed, Some("HTTP 500"), true));
    assert!(!w.push.running(), "paused: nothing listens");
    assert_eq!(w.hub.sinks(), 0);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(server.conns(), 3, "a fourth try");
    w.tab(3, TabFacts { cwd: Some(r"C:\Work\Other".into()), ..app_tab() });
    w.done(3);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(server.conns(), 3, "a paused channel sent");
    // Send test: the 4th answer is 200.
    w.push.test(PushKind::Ntfy).await.unwrap();
    assert_eq!(server.conns(), 4);
    let ch = w.channel(PushKind::Ntfy);
    assert_eq!((ch.last.unwrap().state, ch.paused, w.hub.sinks()), (PushState::Sent, false, 1));
    let body = String::from_utf8(server.got()[3].body.clone()).unwrap();
    assert!(body.contains("a test message"), "{body}");
}

/// A refusal (401) is not tried again.
#[tokio::test]
async fn a_refusal_is_tried_once() {
    let _s = SERIAL.lock().await;
    let w = world().await;
    let server = Server::start(vec![(401, None)]).await;
    w.ntfy_on(&server, PushLevel::Minimal).await;
    w.push.test(PushKind::Ntfy).await.unwrap();
    assert_eq!(server.conns(), 1);
    let last = w.channel(PushKind::Ntfy).last.unwrap();
    assert_eq!((last.state, last.detail.as_deref()), (PushState::Failed, Some("HTTP 401/403: check the token or key")));
}

/// N4 through the channel: one per project per 2 minutes; another project goes.
#[tokio::test]
async fn one_message_per_project_per_two_minutes() {
    let _s = SERIAL.lock().await;
    let w = world().await;
    let server = Server::start(vec![(200, None)]).await;
    w.ntfy_on(&server, PushLevel::Minimal).await;
    w.tab(2, app_tab());
    w.tab(3, TabFacts { key: None, ..app_tab() });
    w.tab(4, TabFacts { cwd: Some(r"C:\Work\Shop".into()), key: None, ..app_tab() });
    w.done(2);
    server.wait_conns(1).await;
    w.done(3);
    w.hub.phase(2, Some(Phase::Working), egress_now());
    w.hub.phase(2, Some(Phase::NeedsYou), egress_now());
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(server.conns(), 1, "App again inside 2 minutes");
    w.done(4);
    server.wait_conns(2).await;
    let bodies: Vec<String> = server.got().iter().map(|g| String::from_utf8(g.body.clone()).unwrap()).collect();
    assert!(bodies[0].contains("App · S02 Done") && bodies[1].contains("Shop · a tab Done"), "{bodies:?}");
}

/// N4's quiet hours: a trigger inside them sends nothing (and is not kept for later); outside
/// them it goes.
#[tokio::test]
async fn quiet_hours_send_nothing() {
    let _s = SERIAL.lock().await;
    let w = world().await;
    let server = Server::start(vec![(200, None)]).await;
    w.ntfy_on(&server, PushLevel::Minimal).await;
    let (h, m) = kaava_supervisor::state::keys::local_hour_minute(egress_now() as i64);
    let now = (h * 60 + m) as u16;
    // From this minute for two hours: quiet now.
    let quiet = |from: u16| PushEdit { kind: PushKind::Ntfy, on: true, level: PushLevel::Minimal, url: None, header: None, new_topic: false, quiet: Some([from % 1440, (from + 120) % 1440]) };
    w.push.save(quiet(now)).await.unwrap();
    assert_eq!(w.channel(PushKind::Ntfy).quiet, Some([now, (now + 120) % 1440]));
    w.tab(2, app_tab());
    w.done(2);
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(server.conns(), 0, "sent in quiet hours");
    // Quiet from an hour from now: not quiet now, and the dropped one was not kept for later.
    w.push.save(quiet(now + 60)).await.unwrap();
    w.done(2);
    server.wait_conns(1).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(server.conns(), 1);
    // Equal ends clear them.
    w.push.save(PushEdit { quiet: Some([5, 5]), ..quiet(0) }).await.unwrap();
    assert_eq!(w.channel(PushKind::Ntfy).quiet, None);
}
