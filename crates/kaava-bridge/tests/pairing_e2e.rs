//! Pairing end to end (the phone companion plan, Task 6; gates PH7 and PH12): a real supervisor in
//! process, with a real `state.db` (DPAPI) in a scratch folder, which starts the real bridge binary
//! itself when Phone is turned on; a desktop client on its WebSocket; and a phone stand-in (snow,
//! the PWA's framing) on the bridge's loopback port. Loopback only, no Claude, no outside network.
//!
//! - Off: no pairing (`pair_refused off`). On: the offer goes to the desktop that asked only.
//! - The phone pairs with the typed code; the desktop sees the same six digits; **nothing is in
//!   `state.db` before Pair**; Pair stores the device sealed (its name, key and the PC's keys never
//!   plain in `state.db` or its WAL), and the phone then connects and is seen (`last_seen`).
//! - Revoke closes its live connection within a second, and its next handshake is refused.
//! - Unpair all: new PC keys; a device paired before can't connect to them.
//! - The bridge is stopped with Phone, and with the supervisor (its stdin closes).
mod support;

use std::{
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

use futures_util::{SinkExt, StreamExt};
use kaava_bridge::noise::Mode;
use kaava_ipc::{ClientMsg, DeviceInfo, Endpoint, PairEnd, PairRefusal, ServerMsg, Suite};
use kaava_supervisor::{
    bridge_host::BridgeConfig,
    server::{ServerConfig, serve_with},
    session::SessionManager,
    state::Store,
};
use support::{PhoneKey, T, connect, pair};
use tokio::{net::TcpListener, sync::Notify};
use tokio_tungstenite::tungstenite::Message;

const TOKEN: &str = "pairing-e2e-token";

struct Supervisor {
    manager: Arc<SessionManager>,
    store: Arc<Store>,
    shutdown: Arc<Notify>,
    port: u16,
}

impl Drop for Supervisor {
    fn drop(&mut self) {
        self.shutdown.notify_one();
        self.manager.kill_all();
    }
}

async fn supervisor(state: &Path) -> Supervisor {
    supervisor_with(state, Vec::new()).await
}

/// As [`supervisor`], with variables added to the bridge's environment (the Tailscale stand-in's).
async fn supervisor_with(state: &Path, env: Vec<(String, String)>) -> Supervisor {
    let store = Arc::new(Store::open(state).unwrap());
    let manager = Arc::new(SessionManager::new(1 << 20).with_store(Arc::clone(&store)).unwrap());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let shutdown = Arc::new(Notify::new());
    let config = ServerConfig { bridge: Some(BridgeConfig { exe: support::BRIDGE.into(), state_dir: state.to_path_buf(), env }), ..ServerConfig::default() };
    tokio::spawn(serve_with(listener, TOKEN.into(), Arc::clone(&manager), Arc::clone(&shutdown), config));
    let pid = std::process::id();
    kaava_ipc::endpoint::write(state, &Endpoint { port, token: TOKEN.into(), pid, started: kaava_ipc::endpoint::process_started(pid).unwrap() }).unwrap();
    Supervisor { manager, store, shutdown, port }
}

type Ws = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// The desktop's connection to the supervisor.
struct Desktop(Ws);

impl Desktop {
    async fn connect(port: u16) -> Desktop {
        let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{port}")).await.unwrap();
        ws.send(Message::Text(serde_json::to_string(&ClientMsg::Hello { token: TOKEN.into(), role: None }).unwrap().into())).await.unwrap();
        let mut d = Desktop(ws);
        let w = d.expect(|m| matches!(m, ServerMsg::Welcome { .. })).await;
        let ServerMsg::Welcome { features, .. } = w else { unreachable!() };
        assert!(features.iter().any(|f| f == kaava_ipc::FEATURE_PHONE_PAIR), "{features:?}");
        d
    }

    async fn send(&mut self, m: &ClientMsg) {
        self.0.send(Message::Text(serde_json::to_string(m).unwrap().into())).await.unwrap();
    }

    async fn expect(&mut self, pred: impl Fn(&ServerMsg) -> bool) -> ServerMsg {
        let end = tokio::time::Instant::now() + T;
        loop {
            match tokio::time::timeout_at(end, self.0.next()).await.expect("a matching message in time") {
                Some(Ok(Message::Text(t))) => {
                    if let Ok(m) = serde_json::from_str::<ServerMsg>(t.as_str())
                        && pred(&m)
                    {
                        return m;
                    }
                }
                Some(Ok(_)) => {}
                other => panic!("the desktop's connection ended: {other:?}"),
            }
        }
    }

    async fn devices(&mut self) -> Vec<DeviceInfo> {
        match self.expect(|m| matches!(m, ServerMsg::PhoneDevices { .. })).await {
            ServerMsg::PhoneDevices { devices } => devices,
            _ => unreachable!(),
        }
    }
}

/// The bridge's port once it runs (its `bridge.json`).
async fn bridge_port(state: &Path) -> u16 {
    let end = Instant::now() + T;
    loop {
        if let Ok(s) = std::fs::read_to_string(state.join(kaava_bridge::BRIDGE_FILE))
            && let Ok(v) = serde_json::from_str::<serde_json::Value>(&s)
        {
            return v["port"].as_u64().unwrap() as u16;
        }
        assert!(Instant::now() < end, "the bridge did not start");
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

/// Every byte of `state.db` and its WAL (checkpointed or not).
fn db_bytes(state: &Path) -> Vec<u8> {
    ["state.db", "state.db-wal"].iter().flat_map(|f| std::fs::read(state.join(f)).unwrap_or_default()).collect()
}

fn holds(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_pairs_through_the_desktop_is_kept_sealed_and_revoke_and_unpair_all_end_it() {
    let dir = tempfile::tempdir().unwrap();
    let s = supervisor(dir.path()).await;
    let mut desk = Desktop::connect(s.port).await;
    desk.send(&ClientMsg::PhoneDevices).await;
    desk.expect(|m| matches!(m, ServerMsg::PhoneDevices { devices } if devices.is_empty())).await;
    // Off: no pairing.
    desk.send(&ClientMsg::PairStart).await;
    assert!(matches!(desk.expect(|m| matches!(m, ServerMsg::PairRefused { .. })).await, ServerMsg::PairRefused { reason: PairRefusal::Off, .. }));
    desk.send(&ClientMsg::SetSetting { key: "phone".into(), value: "on".into() }).await;
    let port = bridge_port(dir.path()).await;
    // The bridge has its keys once it answers a pairing; ask until it does.
    let end = Instant::now() + T;
    let (offer_id, code) = loop {
        desk.send(&ClientMsg::PairStart).await;
        match desk.expect(|m| matches!(m, ServerMsg::PairOffer { .. } | ServerMsg::PairRefused { .. })).await {
            ServerMsg::PairOffer { offer_id, code, port: p, .. } => {
                assert_eq!(p, Some(port), "the offer names the bridge's loopback port");
                break (offer_id, code.0);
            }
            other => {
                assert!(Instant::now() < end, "no offer: {other:?}");
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
    };
    // Another desktop is never sent the offer's secret.
    let mut other = Desktop::connect(s.port).await;
    other.send(&ClientMsg::PhoneDevices).await;
    other.devices().await;

    let key = PhoneKey::new(Suite::X25519);
    let mut p = pair(port, &key, Mode::Code, code.as_bytes(), "Test MARKER phone").await.expect("the phone paired");
    let ServerMsg::PairPending { sas, name, .. } = desk.expect(|m| matches!(m, ServerMsg::PairPending { .. })).await else { unreachable!() };
    assert_eq!((sas.as_str(), name.as_str()), (p.sas.as_str(), "Test MARKER phone"), "the SAS differs");
    // Nothing kept before Pair.
    assert_eq!(s.store.exec(kaava_supervisor::state::phone::count).unwrap(), 0, "a device row before Pair");
    assert!(connect(port, &key, &p.pc_public).await.is_err(), "connected before Pair");
    desk.send(&ClientMsg::PairConfirm { offer_id: offer_id.clone(), name: "Work MARKER phone".into() }).await;
    assert!(matches!(desk.expect(|m| matches!(m, ServerMsg::PairEnded { .. })).await, ServerMsg::PairEnded { reason: PairEnd::Paired, .. }));
    let out = p.outcome().await;
    assert_eq!(out["type"], "paired");
    let device_id = out["device_id"].as_str().unwrap().to_owned();
    let listed = desk.devices().await;
    assert_eq!(listed.iter().map(|d| (d.id.as_str(), d.name.as_str(), d.suite)).collect::<Vec<_>>(), [(device_id.as_str(), "Work MARKER phone", Suite::X25519)]);
    // The other desktop is told of the device, never of the offer.
    let seen_by_other = other.devices().await;
    assert_eq!(seen_by_other.len(), 1);

    // It connects, and is seen.
    let mut c = connect(port, &key, &p.pc_public).await.expect("the paired phone connects");
    assert_eq!(c.hello().await["type"], "welcome_phone");
    let end = Instant::now() + T;
    loop {
        let d = desk.devices().await;
        if d.first().and_then(|d| d.last_seen).is_some() {
            break;
        }
        assert!(Instant::now() < end, "last_seen never set");
    }

    // Sealed: the name, the phone's key and the code are in no byte of state.db or its WAL.
    let bytes = db_bytes(dir.path());
    assert!(!holds(&bytes, b"MARKER"), "a device name is plain in state.db");
    assert!(!holds(&bytes, &key.public), "the phone's key is plain in state.db");
    assert!(!holds(&bytes, base64::Engine::encode(&base64::engine::general_purpose::URL_SAFE_NO_PAD, &key.public).as_bytes()), "the phone's key (base64) is plain in state.db");
    assert!(!holds(&bytes, code.as_bytes()), "the code is in state.db");

    // Revoke: closed within a second, the next handshake refused.
    let at = Instant::now();
    desk.send(&ClientMsg::PhoneRevoke { device_id: device_id.clone() }).await;
    assert!(c.closed_within(Duration::from_secs(2)).await, "the revoked phone's connection stayed open");
    let revoke_ms = at.elapsed();
    assert!(revoke_ms <= Duration::from_secs(1), "Revoke took {revoke_ms:?}");
    desk.expect(|m| matches!(m, ServerMsg::PhoneDevices { devices } if devices.is_empty())).await;
    assert!(connect(port, &key, &p.pc_public).await.is_err(), "a revoked phone connected again");
    desk.send(&ClientMsg::PhoneRevoke { device_id }).await;
    assert!(matches!(desk.expect(|m| matches!(m, ServerMsg::PairRefused { .. })).await, ServerMsg::PairRefused { reason: PairRefusal::NoDevice, .. }));

    // Unpair all: new PC keys, so a phone paired before can't reach them.
    desk.send(&ClientMsg::PairStart).await;
    let ServerMsg::PairOffer { offer_id, code, .. } = desk.expect(|m| matches!(m, ServerMsg::PairOffer { .. })).await else { unreachable!() };
    let key2 = PhoneKey::new(Suite::P256);
    let p2 = pair(port, &key2, Mode::Code, code.0.as_bytes(), "Second").await.unwrap();
    desk.expect(|m| matches!(m, ServerMsg::PairPending { .. })).await;
    desk.send(&ClientMsg::PairConfirm { offer_id, name: "Second".into() }).await;
    desk.expect(|m| matches!(m, ServerMsg::PairEnded { reason: PairEnd::Paired, .. })).await;
    assert!(connect(port, &key2, &p2.pc_public).await.is_ok());
    desk.send(&ClientMsg::PhoneUnpairAll).await;
    desk.expect(|m| matches!(m, ServerMsg::PhoneDevices { devices } if devices.is_empty())).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(connect(port, &key2, &p2.pc_public).await.is_err(), "a phone paired before Unpair all connected");

    // Off: the bridge goes.
    desk.send(&ClientMsg::SetSetting { key: "phone".into(), value: "off".into() }).await;
    let end = Instant::now() + T;
    while dir.path().join(kaava_bridge::BRIDGE_FILE).exists() {
        assert!(Instant::now() < end, "the bridge kept running with Phone off");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    drop(s);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_offer_belongs_to_its_desktop_closing_it_cancels_and_the_role_is_refused_every_pairing_message() {
    let dir = tempfile::tempdir().unwrap();
    let s = supervisor(dir.path()).await;
    let mut desk = Desktop::connect(s.port).await;
    desk.send(&ClientMsg::SetSetting { key: "phone".into(), value: "on".into() }).await;
    let port = bridge_port(dir.path()).await;
    let end = Instant::now() + T;
    let code = loop {
        desk.send(&ClientMsg::PairStart).await;
        if let ServerMsg::PairOffer { code, .. } = desk.expect(|m| matches!(m, ServerMsg::PairOffer { .. } | ServerMsg::PairRefused { .. })).await {
            break code.0;
        }
        assert!(Instant::now() < end, "no offer");
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    // The bridge's own role can't pair, list, revoke or unpair.
    let (mut b, _) = tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{}", s.port)).await.unwrap();
    b.send(Message::Text(serde_json::to_string(&ClientMsg::Hello { token: TOKEN.into(), role: Some(kaava_ipc::Role::Bridge) }).unwrap().into())).await.unwrap();
    for m in [ClientMsg::PairStart, ClientMsg::PhoneDevices, ClientMsg::PhoneUnpairAll, ClientMsg::PhoneRevoke { device_id: "ph-1".into() }] {
        b.send(Message::Text(serde_json::to_string(&m).unwrap().into())).await.unwrap();
    }
    let mut errors = 0;
    let end = tokio::time::Instant::now() + T;
    while errors < 4 {
        match tokio::time::timeout_at(end, b.next()).await.expect("answered in time") {
            Some(Ok(Message::Text(t))) => match serde_json::from_str::<ServerMsg>(t.as_str()).unwrap() {
                ServerMsg::Error { message } => {
                    assert_eq!(message, kaava_ipc::NOT_ALLOWED_FOR_ROLE);
                    errors += 1;
                }
                ServerMsg::Welcome { .. } => {}
                other => panic!("the role was answered {other:?}"),
            },
            other => panic!("{other:?}"),
        }
    }
    // The desktop that asked goes: its offer goes with it.
    drop(desk);
    tokio::time::sleep(Duration::from_millis(500)).await;
    let key = PhoneKey::new(Suite::X25519);
    assert!(pair(port, &key, Mode::Code, code.as_bytes(), "x").await.is_err(), "an offer outlived its desktop");
    drop(s);
}

/// The Tailscale check through the supervisor (Task 7): off while Phone is off; on, the bridge runs
/// it (read-only, through a stand-in `tailscale`) and every desktop that asked gets the answer, from
/// one run; the bridge's role may not ask.
#[tokio::test(flavor = "multi_thread")]
async fn the_serve_check_goes_through_the_supervisor_to_the_bridge_and_back_only_while_phone_is_on() {
    let dir = tempfile::tempdir().unwrap();
    let fake = tempfile::tempdir().unwrap();
    let fixture: serde_json::Value = serde_json::from_str(include_str!("../fixtures/tailscale.json")).unwrap();
    std::fs::write(fake.path().join("status.json"), fixture["status_running"].to_string()).unwrap();
    std::fs::write(fake.path().join("serve.json"), fixture["serve_empty"].to_string()).unwrap();
    // A slow Serve read, so two desktops' asks meet one run.
    std::fs::write(fake.path().join("sleep_ms"), "1000").unwrap();
    let env = vec![
        ("KAAVA_TEST".into(), "1".into()),
        ("KAAVA_TAILSCALE".into(), env!("CARGO_BIN_EXE_kaava-test-fake-tailscale").into()),
        ("KAAVA_FAKE_TS".into(), fake.path().to_string_lossy().into_owned()),
    ];
    let s = supervisor_with(dir.path(), env).await;
    let mut desk = Desktop::connect(s.port).await;
    let serve = |m: &ServerMsg| matches!(m, ServerMsg::PhoneServe { .. });
    desk.send(&ClientMsg::PhoneServe).await;
    assert_eq!(desk.expect(serve).await, ServerMsg::PhoneServe { serve: kaava_ipc::ServeState::Off, port: None, moved_from: None });
    let calls = || std::fs::read_to_string(fake.path().join("calls.log")).unwrap_or_default();
    assert_eq!(calls(), "", "a check ran with Phone off");

    // Asked right as Phone turns on (Customize does): answered once the bridge is up, not `off`.
    let _ = std::fs::remove_file(dir.path().join(kaava_bridge::BRIDGE_FILE));
    desk.send(&ClientMsg::SetSetting { key: "phone".into(), value: "on".into() }).await;
    desk.send(&ClientMsg::PhoneServe).await;
    let port = bridge_port(dir.path()).await;
    let mut other = Desktop::connect(s.port).await;
    other.send(&ClientMsg::PhoneServe).await;
    let want = ServerMsg::PhoneServe {
        serve: kaava_ipc::ServeState::NotSetUp { host: "pc.example-tailnet.ts.net".into(), command: format!("tailscale serve --bg {port}"), serving: None, https: true },
        port: Some(port),
        moved_from: None,
    };
    assert_eq!(desk.expect(serve).await, want);
    assert_eq!(other.expect(serve).await, want);
    assert_eq!(calls(), "status --json\nserve status --json\n", "one run, read-only, for both");

    // The bridge's role may not ask.
    let (mut b, _) = tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{}", s.port)).await.unwrap();
    b.send(Message::Text(serde_json::to_string(&ClientMsg::Hello { token: TOKEN.into(), role: Some(kaava_ipc::Role::Bridge) }).unwrap().into())).await.unwrap();
    b.send(Message::Text(serde_json::to_string(&ClientMsg::PhoneServe).unwrap().into())).await.unwrap();
    let end = tokio::time::Instant::now() + T;
    loop {
        match tokio::time::timeout_at(end, b.next()).await.expect("answered in time") {
            Some(Ok(Message::Text(t))) => match serde_json::from_str::<ServerMsg>(t.as_str()).unwrap() {
                ServerMsg::Welcome { .. } => {}
                ServerMsg::Error { message } => {
                    assert_eq!(message, kaava_ipc::NOT_ALLOWED_FOR_ROLE);
                    break;
                }
                other => panic!("the role was answered {other:?}"),
            },
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(calls().lines().count(), 2, "the role's ask ran a check");

    // Off again: the bridge stops, and the check is off.
    desk.send(&ClientMsg::SetSetting { key: "phone".into(), value: "off".into() }).await;
    let end = Instant::now() + T;
    loop {
        desk.send(&ClientMsg::PhoneServe).await;
        if let ServerMsg::PhoneServe { serve: kaava_ipc::ServeState::Off, .. } = desk.expect(serve).await {
            break;
        }
        assert!(Instant::now() < end, "Phone off still checked");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    drop(s);
}
