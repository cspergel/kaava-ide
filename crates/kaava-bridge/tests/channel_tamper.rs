//! The encrypted channel through the real bridge binary (the phone companion plan, Task 6; gates
//! PH5, PH6, PH7), loopback only. This test is the supervisor's control link (the bridge's stdin and
//! stdout) and a phone stand-in (snow, the PWA's framing); a stand-in supervisor records every frame
//! the bridge passes on, so "nothing was acted on" is what reached it.
//!
//! - **Pairing:** the typed code and the QR, X25519 and the P-256 fallback; the SAS equal on both
//!   sides; no device before Pair (the phone can't connect); one use; five tries, then void.
//! - **Tampering (PH5),** by a proxy between the phone and the bridge, phone to PC: a flipped bit, a
//!   cut frame, two frames swapped, one dropped, one replayed, random bytes injected, a frame from
//!   another connection spliced in, and a frame sealed again under a nonce already used. Each closes
//!   the connection with nothing passed on, and a fresh handshake then works.
//! - **Replay (PH6):** a recorded connection's first message replayed: answered, but nothing after it
//!   opens, and no supervisor connection is made; an action in IK's first message closes it.
//! - **Revoke (PH7):** a live connection closed within 1 s with nothing sent after; the next
//!   handshake refused.
mod support;

use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use kaava_bridge::noise::{self, Header, Kind, Mode};
use kaava_ipc::{FromBridge, PairEnd, Suite, ToBridge};
use serde_json::json;
use support::*;
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message;

/// A paired X25519 phone, its PC's public key, and its device id `ph-1`.
async fn paired(b: &mut Bridge, suite: Suite, mode: Mode) -> (PhoneKey, Vec<u8>) {
    let key = PhoneKey::new(suite);
    let p = pair_and_confirm(b, &key, mode, "po-1", "ph-1").await;
    assert!(matches!(b.said_where(|m| matches!(m, FromBridge::Ended { .. })).await, FromBridge::Ended { reason: PairEnd::Paired, .. }));
    (key, p.pc_public)
}

#[tokio::test(flavor = "multi_thread")]
async fn pairing_works_with_the_typed_code_and_the_qr_in_both_suites_and_the_sas_agrees() {
    for (suite, mode) in [(Suite::X25519, Mode::Code), (Suite::X25519, Mode::Qr), (Suite::P256, Mode::Code), (Suite::P256, Mode::Qr)] {
        let dir = tempfile::tempdir().unwrap();
        let stand_in = StandIn::start(dir.path()).await;
        let mut b = Bridge::start(dir.path()).await;
        let (x, p) = b.keys().await;
        let key = PhoneKey::new(suite);
        let (secret, code, _) = b.offer("po-1").await;
        let s = if mode == Mode::Qr { secret } else { code.into_bytes() };
        let mut pending = pair(b.port, &key, mode, &s, "Pixel\u{7} 9").await.expect("paired");
        assert_eq!(pending.pc_public, if suite == Suite::X25519 { x.clone() } else { p.clone() }, "{suite:?}: the PC's key for the phone's suite");
        let FromBridge::Pending { sas, name, suite: got, public, .. } = b.said_where(|m| matches!(m, FromBridge::Pending { .. })).await else { unreachable!() };
        assert_eq!((sas.as_str(), name.as_str(), got), (pending.sas.as_str(), "Pixel 9", suite), "{suite:?} {mode:?}");
        assert_eq!(public, base64::Engine::encode(&base64::engine::general_purpose::URL_SAFE_NO_PAD, &key.public));
        // No device before Pair: the phone can't connect yet.
        assert!(connect(b.port, &key, &pending.pc_public).await.is_err(), "{suite:?}: connected before Pair");
        b.tell(&ToBridge::PairConfirm { offer_id: "po-1".into(), device: key.device("ph-1") }).await;
        let out = pending.outcome().await;
        assert_eq!(out["type"], "paired");
        assert_eq!(out["device_id"], "ph-1");
        let mut c = connect(b.port, &key, &pending.pc_public).await.expect("a paired device connects");
        assert!(matches!(b.said().await, FromBridge::Ended { reason: PairEnd::Paired, .. }));
        assert!(matches!(b.said().await, FromBridge::Seen { device_id, .. } if device_id == "ph-1"));
        assert_eq!(c.hello().await["type"], "welcome_phone");
        c.send(&json!({ "type": "list" })).await;
        let end = Instant::now() + T;
        while !stand_in.sent().iter().any(|f| f.contains(r#""type":"list""#)) {
            assert!(Instant::now() < end, "the read never reached the supervisor");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_code_works_once_and_five_wrong_tries_void_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut b = Bridge::start(dir.path()).await;
    b.keys().await;
    let key = PhoneKey::new(Suite::X25519);
    // One use: after Pair, the same code starts nothing.
    let (_, code, _) = b.offer("po-1").await;
    let mut p = pair(b.port, &key, Mode::Code, code.as_bytes(), "a").await.unwrap();
    b.said_where(|m| matches!(m, FromBridge::Pending { .. })).await;
    // Pending: a second phone with the same code is refused at its first message.
    assert!(pair(b.port, &PhoneKey::new(Suite::X25519), Mode::Code, code.as_bytes(), "b").await.is_err(), "a second handshake on a pending code");
    b.tell(&ToBridge::PairConfirm { offer_id: "po-1".into(), device: key.device("ph-1") }).await;
    assert_eq!(p.outcome().await["type"], "paired");
    assert!(pair(b.port, &PhoneKey::new(Suite::X25519), Mode::Code, code.as_bytes(), "c").await.is_err(), "a used code worked again");
    // Five wrong tries, then the right code is refused too.
    let (_, code, _) = b.offer("po-2").await;
    for n in 0..5 {
        let r = pair(b.port, &key, Mode::Code, b"WRONGCODE0", "x").await;
        assert!(r.is_err(), "try {n}: a wrong code paired");
    }
    assert!(matches!(b.said_where(|m| matches!(m, FromBridge::Ended { offer_id, .. } if offer_id == "po-2")).await, FromBridge::Ended { reason: PairEnd::Tries, .. }));
    assert!(pair(b.port, &key, Mode::Code, code.as_bytes(), "x").await.is_err(), "the right code after five wrong tries");
    // Four wrong tries (the boundary): the fifth, right, still works.
    let (_, code, _) = b.offer("po-3").await;
    for _ in 0..4 {
        assert!(pair(b.port, &key, Mode::Code, b"WRONGCODE0", "x").await.is_err());
    }
    assert!(pair(b.port, &key, Mode::Code, code.as_bytes(), "x").await.is_ok(), "the fifth try, right, was refused");
}

#[tokio::test(flavor = "multi_thread")]
async fn cancel_on_the_pc_tells_the_waiting_phone_and_saves_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let mut b = Bridge::start(dir.path()).await;
    b.keys().await;
    let key = PhoneKey::new(Suite::X25519);
    let (_, code, _) = b.offer("po-1").await;
    let mut p = pair(b.port, &key, Mode::Code, code.as_bytes(), "a").await.unwrap();
    b.said_where(|m| matches!(m, FromBridge::Pending { .. })).await;
    b.tell(&ToBridge::PairCancel { offer_id: "po-1".into() }).await;
    assert_eq!(p.outcome().await, json!({ "type": "pair_refused", "reason": "cancelled" }));
    assert!(connect(b.port, &key, &p.pc_public).await.is_err());
    // Pair after Cancel: nothing.
    b.tell(&ToBridge::PairConfirm { offer_id: "po-1".into(), device: key.device("ph-1") }).await;
    assert!(connect(b.port, &key, &p.pc_public).await.is_err(), "a cancelled pairing was confirmed");
}

/// A proxy between the phone and the bridge: what the phone sends goes through `tamper`, which
/// says what to send on instead (nothing, one frame, or several).
async fn proxy(bridge_port: u16, mut tamper: impl FnMut(usize, Vec<u8>) -> Vec<Vec<u8>> + Send + 'static) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut phone = tokio_tungstenite::accept_async(stream).await.unwrap();
        let mut pc = ws(bridge_port).await;
        let mut n = 0;
        loop {
            tokio::select! {
                m = phone.next() => match m {
                    Some(Ok(Message::Binary(b))) => {
                        for f in tamper(n, b.to_vec()) {
                            if pc.send(Message::Binary(f.into())).await.is_err() { return; }
                        }
                        n += 1;
                    }
                    _ => return,
                },
                m = pc.next() => match m {
                    Some(Ok(Message::Binary(b))) => if phone.send(Message::Binary(b)).await.is_err() { return; },
                    _ => {
                        let _ = phone.close(None).await;
                        return;
                    }
                },
            }
        }
    });
    port
}

#[tokio::test(flavor = "multi_thread")]
async fn every_kind_of_tampering_closes_the_connection_with_nothing_passed_on_and_a_fresh_handshake_works() {
    let dir = tempfile::tempdir().unwrap();
    let stand_in = StandIn::start(dir.path()).await;
    let mut b = Bridge::start(dir.path()).await;
    b.keys().await;
    let (key, pc) = paired(&mut b, Suite::X25519, Mode::Code).await;
    // A frame of another connection, for the splice.
    let mut other = connect(b.port, &key, &pc).await.unwrap();
    let foreign = other.t.seal(br#"{"type":"list"}"#).unwrap().remove(0);
    drop(other);
    // Frames: 0 the handshake, 1 hello_phone, 2 the probe (`list`), 3 a second probe.
    type Tamper = Box<dyn FnMut(usize, Vec<u8>) -> Vec<Vec<u8>> + Send>;
    let keep: std::sync::Arc<std::sync::Mutex<Option<Vec<u8>>>> = Default::default();
    let cases: Vec<(&str, Tamper)> = vec![
        ("a flipped bit", Box::new(|n, mut f| {
            if n == 2 {
                f[100] ^= 0x04;
            }
            vec![f]
        })),
        ("a cut frame", Box::new(|n, mut f| {
            if n == 2 {
                f.truncate(200);
            }
            vec![f]
        })),
        ("two frames swapped", {
            let k = std::sync::Arc::clone(&keep);
            Box::new(move |n, f| match n {
                2 => {
                    *k.lock().unwrap() = Some(f);
                    vec![]
                }
                3 => vec![f, k.lock().unwrap().take().unwrap()],
                _ => vec![f],
            })
        }),
        ("a dropped frame", Box::new(|n, f| if n == 2 { vec![] } else { vec![f] })),
        ("a replayed frame", Box::new(|n, f| if n == 1 { vec![f.clone(), f] } else { vec![f] })),
        ("random bytes injected", Box::new(|n, f| if n == 2 { vec![vec![0x5a; 256], f] } else { vec![f] })),
        ("another connection's frame", {
            let foreign = foreign.clone();
            Box::new(move |n, f| if n == 2 { vec![foreign.clone()] } else { vec![f] })
        }),
    ];
    for (what, tamper) in cases {
        let before = stand_in.sent().len();
        let port = proxy(b.port, tamper).await;
        let mut c = connect(port, &key, &pc).await.expect("the handshake passes the proxy");
        c.send(&json!({ "type": "hello_phone", "v": 1, "app_version": "0.0.1" })).await;
        c.send(&json!({ "type": "list" })).await;
        c.send(&json!({ "type": "list" })).await;
        // The bridge closes: whatever it sent before (a welcome, for a probe-frame case) is all.
        let end = Instant::now() + T;
        while let Some(f) = frame(&mut c.ws).await {
            assert!(Instant::now() < end, "{what}: the connection stayed open");
            let _ = f;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
        let passed: Vec<String> = stand_in.sent()[before..].to_vec();
        assert!(passed.iter().all(|f| !f.contains(r#""type":"list""#)), "{what}: a probe reached the supervisor: {passed:?}");
        // A fresh handshake still works.
        let mut fresh = connect(b.port, &key, &pc).await.unwrap_or_else(|e| panic!("{what}: no fresh handshake: {e}"));
        assert_eq!(fresh.hello().await["type"], "welcome_phone", "{what}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_frame_sealed_again_under_a_nonce_already_used_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let stand_in = StandIn::start(dir.path()).await;
    let mut b = Bridge::start(dir.path()).await;
    b.keys().await;
    let (key, pc) = paired(&mut b, Suite::X25519, Mode::Code).await;
    // The phone's side by hand, with the nonce given (snow's stateless transport): nonce 0 for the
    // hello, then a different message under nonce 0 again.
    let header = Header { kind: Kind::Connect, suite: Suite::X25519, mode: None };
    let mut hs = noise::initiator(&header, &key.private, Some(&pc), None, None).unwrap();
    let mut w = ws(b.port).await;
    put(&mut w, &[&header.bytes()[..], &noise::write(&mut hs, &[]).unwrap()].concat()).await;
    noise::read(&mut hs, &frame(&mut w).await.unwrap()).unwrap();
    let st = hs.into_stateless_transport_mode().unwrap();
    let seal = |nonce: u64, text: &str| {
        let size = noise::bucket(3 + text.len());
        let mut plain = vec![0u8; size - noise::TAG];
        plain[1..3].copy_from_slice(&(text.len() as u16).to_be_bytes());
        plain[3..3 + text.len()].copy_from_slice(text.as_bytes());
        let mut out = vec![0u8; size];
        let n = st.write_message(nonce, &plain, &mut out).unwrap();
        out.truncate(n);
        out
    };
    put(&mut w, &seal(0, r#"{"type":"hello_phone","v":1,"app_version":"0"}"#)).await;
    assert!(frame(&mut w).await.is_some(), "the welcome");
    put(&mut w, &seal(0, r#"{"type":"list"}"#)).await;
    let end = Instant::now() + T;
    while frame(&mut w).await.is_some() {
        assert!(Instant::now() < end, "the connection stayed open after a reused nonce");
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(stand_in.sent().iter().all(|f| !f.contains(r#""type":"list""#)), "a frame under a reused nonce was taken");
    // The boundary: the next nonce (1) is taken on a connection of its own.
    let mut c = connect(b.port, &key, &pc).await.unwrap();
    c.hello().await;
    c.send(&json!({ "type": "list" })).await;
    let end = Instant::now() + T;
    while !stand_in.sent().iter().any(|f| f.contains(r#""type":"list""#)) {
        assert!(Instant::now() < end, "nonce 1 was not taken");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_replayed_first_message_opens_nothing_and_an_action_in_it_closes_the_connection() {
    let dir = tempfile::tempdir().unwrap();
    let stand_in = StandIn::start(dir.path()).await;
    let mut b = Bridge::start(dir.path()).await;
    b.keys().await;
    let (key, pc) = paired(&mut b, Suite::X25519, Mode::Code).await;
    let mut c = connect(b.port, &key, &pc).await.unwrap();
    c.hello().await;
    c.send(&json!({ "type": "list" })).await;
    let recorded = c.sent.clone();
    drop(c);
    let end = Instant::now() + T;
    while stand_in.connections() < 1 || !stand_in.sent().iter().any(|f| f.contains("list")) {
        assert!(Instant::now() < end);
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
    let (connections, sent) = (stand_in.connections(), stand_in.sent().len());
    // The whole recorded connection, replayed into a new one: the first message is answered (the
    // PC can't tell), but its hello and its read don't open under the new keys.
    let mut w = ws(b.port).await;
    put(&mut w, &recorded[0]).await;
    assert!(frame(&mut w).await.is_some(), "IK's first message is answered");
    for f in &recorded[1..] {
        put(&mut w, f).await;
    }
    let end = Instant::now() + T;
    while frame(&mut w).await.is_some() {
        assert!(Instant::now() < end, "the replay's connection stayed open");
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!((stand_in.connections(), stand_in.sent().len()), (connections, sent), "a replay reached the supervisor");
    // An action in IK's first message (where a replay could carry it): closed at once, unanswered.
    let header = Header { kind: Kind::Connect, suite: Suite::X25519, mode: None };
    let mut hs = noise::initiator(&header, &key.private, Some(&pc), None, None).unwrap();
    let mut w = ws(b.port).await;
    put(&mut w, &[&header.bytes()[..], &noise::write(&mut hs, interrupt().to_string().as_bytes()).unwrap()].concat()).await;
    assert!(frame(&mut w).await.is_none(), "a first message with an action was answered");
    assert_eq!((stand_in.connections(), stand_in.sent().len()), (connections, sent));
}

#[tokio::test(flavor = "multi_thread")]
async fn revoke_closes_a_live_connection_within_a_second_and_refuses_the_next_handshake() {
    let dir = tempfile::tempdir().unwrap();
    let _stand_in = StandIn::start(dir.path()).await;
    let mut b = Bridge::start(dir.path()).await;
    b.keys().await;
    let (key, pc) = paired(&mut b, Suite::P256, Mode::Qr).await;
    let other = PhoneKey::new(Suite::X25519);
    let mut c = connect(b.port, &key, &pc).await.unwrap();
    c.hello().await;
    // Another device stays: only the revoked one goes.
    b.tell(&ToBridge::Devices { devices: vec![key.device("ph-1"), other.device("ph-2")] }).await;
    let x_pc = {
        // The PC's X25519 key, from a pairing handshake's second message.
        let (s, ..) = b.offer("po-x").await;
        let p = pair(b.port, &PhoneKey::new(Suite::X25519), Mode::Qr, &s, "y").await.unwrap();
        b.tell(&ToBridge::PairCancel { offer_id: "po-x".into() }).await;
        p.pc_public
    };
    let mut keep = connect(b.port, &other, &x_pc).await.unwrap();
    keep.hello().await;
    let at = Instant::now();
    b.tell(&ToBridge::Devices { devices: vec![other.device("ph-2")] }).await;
    assert!(c.closed_within(Duration::from_secs(1)).await, "the revoked device's connection stayed open, or got a frame");
    assert!(at.elapsed() <= Duration::from_secs(1));
    assert!(connect(b.port, &key, &pc).await.is_err(), "a revoked device's handshake was taken");
    keep.send(&json!({ "type": "ping" })).await;
    assert_eq!(keep.expect(|m| m["type"] == "pong").await, json!({ "type": "pong" }), "another device was closed too");
    // Unpair all: new keys void the old PC key.
    b.tell(&ToBridge::Devices { devices: vec![] }).await;
    assert!(keep.closed_within(Duration::from_secs(1)).await);
    b.tell(&ToBridge::Keys { x25519: None, p256: None }).await;
    assert!(matches!(b.said_where(|m| matches!(m, FromBridge::KeysMade { .. })).await, FromBridge::KeysMade { .. }));
    b.tell(&ToBridge::Devices { devices: vec![other.device("ph-2")] }).await;
    assert!(connect(b.port, &other, &x_pc).await.is_err(), "a connection to the old PC key after Unpair all");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_handshake_that_stalls_is_dropped_and_its_try_counted() {
    let dir = tempfile::tempdir().unwrap();
    let mut b = Bridge::start(dir.path()).await;
    b.keys().await;
    let (_, code, _) = b.offer("po-1").await;
    // Message 1, then nothing: the bridge drops it after its handshake wait.
    let header = Header { kind: Kind::Pair, suite: Suite::X25519, mode: Some(Mode::Code) };
    let key = PhoneKey::new(Suite::X25519);
    let mut hs = noise::initiator(&header, &key.private, None, Some(&noise::psk(code.as_bytes(), Mode::Code)), None).unwrap();
    let mut w = ws(b.port).await;
    put(&mut w, &[&header.bytes()[..], &noise::write(&mut hs, &[]).unwrap()].concat()).await;
    assert!(frame(&mut w).await.is_some());
    let start = Instant::now();
    let end = async {
        loop {
            match futures_util::StreamExt::next(&mut w).await {
                Some(Ok(tokio_tungstenite::tungstenite::Message::Binary(b))) => return Some(b),
                Some(Ok(tokio_tungstenite::tungstenite::Message::Close(_)) | Err(_)) | None => return None,
                Some(Ok(_)) => {}
            }
        }
    };
    let closed = tokio::time::timeout(kaava_bridge::phone::HANDSHAKE_WAIT + Duration::from_secs(5), end).await.expect("dropped in time");
    assert!(closed.is_none());
    assert!(start.elapsed() >= kaava_bridge::phone::HANDSHAKE_WAIT - Duration::from_secs(1));
    // The offer is open again (a try was used, not the code).
    assert!(pair(b.port, &key, Mode::Code, code.as_bytes(), "a").await.is_ok());
}
