//! Phones that vanish, stop reading, come back or were never paired: none keeps another out, and only a
//! phone this PC doesn't have is told so (the close code its page acts on). Loopback and in-process pipes.
mod support;

use std::{sync::Arc, time::Duration};

use futures_util::{SinkExt, StreamExt};
use kaava_bridge::{
    Config, channel,
    channel::{NOT_PAIRED, REPLACED},
    devices::{Pc, now_ms},
    noise::{self, Header, Kind, Mode, Transport},
    phone::{Limits, run},
    slots::{MAX_PHONES, MAX_WAITING, Slots},
};
use kaava_ipc::{FromBridge, SecretB64, Suite, ToBridge};
use serde_json::json;
use support::*;
use tokio::sync::broadcast;
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{Message, protocol::Role},
};

const B64: base64::engine::GeneralPurpose = base64::engine::general_purpose::URL_SAFE_NO_PAD;

/// The code the socket closed with (0: none), once it has closed.
async fn closed_with(ws: &mut Ws) -> u16 {
    loop {
        match tokio::time::timeout(T, ws.next()).await.expect("closed in time") {
            Some(Ok(Message::Close(f))) => return f.map_or(0, |f| f.code.into()),
            Some(Err(_)) | None => return 0,
            Some(Ok(_)) => {}
        }
    }
}

/// A connection's first message, sent; its socket.
async fn begin(port: u16, key: &PhoneKey, pc_public: &[u8]) -> Ws {
    let header = Header { kind: Kind::Connect, suite: key.suite, mode: None };
    let mut hs = noise::initiator(&header, &key.private, Some(pc_public), None, None).unwrap();
    let mut s = ws(port).await;
    put(&mut s, &[&header.bytes()[..], &noise::write(&mut hs, &[]).unwrap()].concat()).await;
    s
}

#[tokio::test(flavor = "multi_thread")]
async fn only_a_phone_this_pc_does_not_have_is_told_it_is_not_paired() {
    let dir = tempfile::tempdir().unwrap();
    let mut b = Bridge::start(dir.path()).await;
    // Its keys are there and its device list isn't yet: no paired phone may be told it is unknown.
    b.tell(&ToBridge::Keys { x25519: None, p256: None }).await;
    let FromBridge::KeysMade { x25519, p256 } = b.said().await else { panic!("no keys made") };
    use base64::Engine;
    let pc = noise::public(Suite::X25519, &B64.decode(&x25519.0).unwrap()).unwrap();
    assert!(tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{}/channel", b.port)).await.is_err(), "a channel before the device list");
    let key = PhoneKey::new(Suite::X25519);
    b.tell(&ToBridge::Devices { devices: vec![key.device("ph-1")] }).await;
    while tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{}/channel", b.port)).await.is_err() {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(connect(b.port, &key, &pc).await.is_ok());
    // Another key; and a frame that is nothing (no word about pairing).
    assert_eq!(closed_with(&mut begin(b.port, &PhoneKey::new(Suite::X25519), &pc).await).await, NOT_PAIRED);
    let mut junk = ws(b.port).await;
    put(&mut junk, b"junk").await;
    assert_ne!(closed_with(&mut junk).await, NOT_PAIRED);
    // Unpair all: the PC's own key is another.
    let new = noise::generate(Suite::X25519).unwrap();
    b.tell(&ToBridge::Keys { x25519: Some(SecretB64(B64.encode(&new[..]))), p256: Some(p256) }).await;
    b.tell(&ToBridge::Devices { devices: vec![] }).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(closed_with(&mut begin(b.port, &key, &pc).await).await, NOT_PAIRED);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_that_comes_back_takes_its_own_place_and_strangers_take_none() {
    let dir = tempfile::tempdir().unwrap();
    let mut b = Bridge::start(dir.path()).await;
    let (pc, _) = b.keys().await;
    let key = PhoneKey::new(Suite::X25519);
    b.tell(&ToBridge::Devices { devices: vec![key.device("ph-1")] }).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    // More than there are places, none ever closed by the phone.
    let mut old = Vec::new();
    for n in 0..=MAX_PHONES {
        let mut c = connect(b.port, &key, &pc).await.unwrap_or_else(|e| panic!("connection {n}: {e}"));
        c.hello().await;
        old.push(c);
    }
    let mut last = old.pop().unwrap();
    assert_eq!(closed_with(&mut old.last_mut().unwrap().ws).await, REPLACED);
    // A recording of its first message ends nothing.
    let mut replay = ws(b.port).await;
    put(&mut replay, &last.sent[0]).await;
    assert!(frame(&mut replay).await.is_some());
    // Strangers that open and say nothing.
    let mut strangers = Vec::new();
    for _ in 0..MAX_WAITING + 4 {
        strangers.push(ws(b.port).await);
    }
    last.send(&json!({ "type": "ping" })).await;
    assert_eq!(last.expect(|m| m["type"] == "pong").await["type"], "pong");
    connect(b.port, &key, &pc).await.expect("strangers held its place").hello().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn pairing_begun_by_others_and_left_does_not_use_up_the_code() {
    let dir = tempfile::tempdir().unwrap();
    let mut b = Bridge::start(dir.path()).await;
    b.keys().await;
    let (_, code, _) = b.offer("po-1").await;
    let mut held = Vec::new();
    for _ in 0..7 {
        let k = PhoneKey::new(Suite::X25519);
        let header = Header { kind: Kind::Pair, suite: k.suite, mode: Some(Mode::Code) };
        let mut hs = noise::initiator(&header, &k.private, None, Some(&noise::psk(b"WRONGCODE0", Mode::Code)), None).unwrap();
        let mut s = ws(b.port).await;
        put(&mut s, &[&header.bytes()[..], &noise::write(&mut hs, &[]).unwrap()].concat()).await;
        assert!(frame(&mut s).await.is_some());
        held.push(s);
    }
    held.truncate(3); // some leave, some stay
    pair(b.port, &PhoneKey::new(Suite::X25519), Mode::Code, code.as_bytes(), "a").await.expect("the right code");
}

/// A bridge's phone connection over a pipe of `room` bytes, its phone past the handshake.
struct Piped {
    ws: WebSocketStream<tokio::io::DuplexStream>,
    t: Transport,
    pc: Arc<Pc>,
    done: tokio::task::JoinHandle<()>,
    _dir: tempfile::TempDir,
    _power: broadcast::Sender<kaava_bridge::Power>,
}

async fn piped(room: usize, limits: Limits) -> Piped {
    use base64::Engine;
    let dir = tempfile::tempdir().unwrap();
    let (pc, _events) = Pc::new(now_ms);
    let (x, p) = (noise::generate(Suite::X25519).unwrap(), noise::generate(Suite::P256).unwrap());
    let key = PhoneKey::new(Suite::X25519);
    pc.control(ToBridge::Keys { x25519: Some(SecretB64(B64.encode(&x[..]))), p256: Some(SecretB64(B64.encode(&p[..]))) });
    pc.control(ToBridge::Devices { devices: vec![key.device("ph-1")] });
    let kind = channel::by_name("noise", Arc::clone(&pc)).unwrap();
    let ch = kind.start().unwrap();
    let (power, rx) = broadcast::channel(4);
    let cfg = Arc::new(Config { state_dir: dir.path().into(), channel: kind, pc_name: "Desk".into(), transport: kaava_ipc::Transport::Tailscale, power: power.clone(), serve: kaava_bridge::port::ServeInfo::unsaved(1) });
    let (a, z) = tokio::io::duplex(room);
    let server = WebSocketStream::from_raw_socket(z, Role::Server, None).await;
    let slot = Arc::new(Slots::default()).enter();
    let done = tokio::spawn(async move {
        let _ = run(server, ch, cfg, rx, slot, limits).await;
    });
    let mut ws = WebSocketStream::from_raw_socket(a, Role::Client, None).await;
    let header = Header { kind: Kind::Connect, suite: key.suite, mode: None };
    let mut hs = noise::initiator(&header, &key.private, Some(&noise::public(Suite::X25519, &x).unwrap()), None, None).unwrap();
    ws.send(Message::Binary([&header.bytes()[..], &noise::write(&mut hs, &[]).unwrap()].concat().into())).await.unwrap();
    let Some(Ok(Message::Binary(m2))) = ws.next().await else { panic!("no second message") };
    noise::read(&mut hs, &m2).unwrap();
    let mut out = Piped { ws, t: Transport::new(hs).unwrap(), pc, done, _dir: dir, _power: power };
    out.say(json!({ "type": "hello_phone", "v": 1, "app_version": "0" })).await;
    assert!(matches!(out.ws.next().await, Some(Ok(Message::Binary(_)))));
    out
}

impl Piped {
    async fn say(&mut self, v: serde_json::Value) {
        for f in self.t.seal(v.to_string().as_bytes()).unwrap() {
            let _ = tokio::time::timeout(Duration::from_millis(100), self.ws.send(Message::Binary(f.into()))).await;
        }
    }

    /// Asks for more than the pipe holds and reads none of it.
    async fn stop_reading(&mut self) {
        for _ in 0..40 {
            self.say(json!({ "type": "ping" })).await;
            if self.done.is_finished() {
                break;
            }
        }
    }
}

const LONG: Duration = Duration::from_secs(60);

#[tokio::test(flavor = "multi_thread")]
async fn a_silent_phone_is_let_go_and_an_idle_page_that_answers_pings_stays() {
    let limits = Limits { ping: Duration::from_millis(100), silent: Duration::from_millis(600), send: LONG };
    let gone = piped(4096, limits).await;
    let mut idle = piped(4096, limits).await;
    // Reading answers pings, as a browser does by itself.
    let read = tokio::time::timeout(Duration::from_millis(2_000), async { while let Some(Ok(m)) = idle.ws.next().await { assert!(m.is_ping(), "{m:?}") } }).await;
    assert!(read.is_err(), "an idle page was let go");
    assert!(!idle.done.is_finished());
    tokio::time::timeout(Duration::from_secs(5), gone.done).await.expect("a silent phone keeps its place").unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_that_stops_reading_is_let_go_and_never_holds_up_its_own_revoke() {
    let mut stuck = piped(512, Limits { ping: LONG, silent: LONG, send: Duration::from_millis(500) }).await;
    stuck.stop_reading().await;
    tokio::time::timeout(Duration::from_secs(5), stuck.done).await.expect("it is still waited for").unwrap();

    let mut stuck = piped(512, Limits { ping: LONG, silent: LONG, send: LONG }).await;
    stuck.stop_reading().await;
    assert!(!stuck.done.is_finished());
    stuck.pc.control(ToBridge::Devices { devices: vec![] });
    tokio::time::timeout(Duration::from_secs(5), stuck.done).await.expect("revoked, and still connected").unwrap();
}
