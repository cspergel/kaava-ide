//! The encrypted channel's test stand-ins (Task 6), loopback only:
//! - [`Bridge`]: the real bridge binary with its stdin and stdout piped, as the supervisor runs it,
//!   so a test is the supervisor's control link ([`Bridge::tell`], [`Bridge::said`]);
//! - [`Phone`]: a phone stand-in speaking the channel through `kaava_bridge::noise` (snow), the
//!   same framing the PWA speaks over WebCrypto (`apps/phone/src/channel/`);
//! - [`StandIn`]: a stand-in supervisor recording every frame the bridge sends it.
//!
//! Every wait is bounded by [`T`].
#![allow(dead_code)]

use std::{
    path::Path,
    process::Stdio,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use futures_util::{SinkExt, StreamExt};
use kaava_bridge::noise::{self, Header, Kind, Mode, Transport};
use kaava_ipc::{BridgeDevice, ClientMsg, Endpoint, FromBridge, ServerMsg, Suite, ToBridge};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
    process::{ChildStdin, ChildStdout},
};
use tokio_tungstenite::tungstenite::Message;

pub const BRIDGE: &str = env!("CARGO_BIN_EXE_kaava-bridge");
pub const TOKEN: &str = "pairing-test-token";
/// Every wait's bound.
pub const T: Duration = Duration::from_secs(15);

pub type Ws = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// The real bridge, as the supervisor starts it: this test holds its pipes.
pub struct Bridge {
    pub child: tokio::process::Child,
    pub port: u16,
    stdin: ChildStdin,
    lines: tokio::io::Lines<BufReader<ChildStdout>>,
}

impl Bridge {
    /// Starts the bridge on `state`, and waits for its `bridge.json`.
    pub async fn start(state: &Path) -> Bridge {
        Self::start_with(state, &[]).await
    }

    /// As [`Self::start`], with variables added to its environment (the Tailscale stand-in's).
    pub async fn start_with(state: &Path, env: &[(String, String)]) -> Bridge {
        let _ = std::fs::remove_file(state.join(kaava_bridge::BRIDGE_FILE));
        let mut child = tokio::process::Command::new(BRIDGE)
            .args(["--state", &state.to_string_lossy()])
            .envs(env.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let (stdin, stdout) = (child.stdin.take().unwrap(), child.stdout.take().unwrap());
        let end = Instant::now() + T;
        loop {
            if let Ok(s) = std::fs::read_to_string(state.join(kaava_bridge::BRIDGE_FILE))
                && let Ok(v) = serde_json::from_str::<Value>(&s)
            {
                let port = v["port"].as_u64().unwrap() as u16;
                return Bridge { child, port, stdin, lines: BufReader::new(stdout).lines() };
            }
            assert!(Instant::now() < end, "no bridge.json in time");
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }

    /// Stops it as the supervisor does (its stdin closes), and waits for it to exit; killed by its
    /// own handle if it hasn't within [`T`].
    pub async fn stop(self) {
        let Bridge { mut child, stdin, .. } = self;
        drop(stdin);
        if tokio::time::timeout(T, child.wait()).await.is_err() {
            let _ = child.kill().await;
            panic!("the bridge outlived its stdin");
        }
    }

    /// One line to the bridge, as the supervisor sends it.
    pub async fn tell(&mut self, m: &ToBridge) {
        let mut line = serde_json::to_string(m).unwrap();
        line.push('\n');
        self.stdin.write_all(line.as_bytes()).await.unwrap();
        self.stdin.flush().await.unwrap();
    }

    /// The next line the bridge says.
    pub async fn said(&mut self) -> FromBridge {
        let line = tokio::time::timeout(T, self.lines.next_line()).await.expect("a line in time").unwrap().expect("the bridge's stdout closed");
        serde_json::from_str(&line).unwrap_or_else(|e| panic!("{line}: {e}"))
    }

    /// The next line that matches.
    pub async fn said_where(&mut self, pred: impl Fn(&FromBridge) -> bool) -> FromBridge {
        let end = Instant::now() + T;
        loop {
            assert!(Instant::now() < end, "no matching line in time");
            let m = self.said().await;
            if pred(&m) {
                return m;
            }
        }
    }

    /// Keys made by the bridge, and an empty device list: what the supervisor sends at a first start.
    pub async fn keys(&mut self) -> (Vec<u8>, Vec<u8>) {
        self.tell(&ToBridge::Keys { x25519: None, p256: None }).await;
        self.tell(&ToBridge::Devices { devices: vec![] }).await;
        let FromBridge::KeysMade { x25519, p256 } = self.said().await else { panic!("no keys made") };
        let x = noise::public(Suite::X25519, &B64.decode(&x25519.0).unwrap()).unwrap();
        let p = noise::public(Suite::P256, &B64.decode(&p256.0).unwrap()).unwrap();
        (x, p)
    }

    /// A new offer: its QR secret and typed code.
    pub async fn offer(&mut self, offer_id: &str) -> (Vec<u8>, String, u64) {
        self.tell(&ToBridge::PairStart { offer_id: offer_id.into() }).await;
        match self.said_where(|m| matches!(m, FromBridge::Offer { .. })).await {
            FromBridge::Offer { offer_id: id, secret, code, expires_at } => {
                assert_eq!(id, offer_id);
                (B64.decode(&secret.0).unwrap(), code.0, expires_at)
            }
            _ => unreachable!(),
        }
    }
}

/// A phone's static key.
#[derive(Clone)]
pub struct PhoneKey {
    pub suite: Suite,
    pub private: Vec<u8>,
    pub public: Vec<u8>,
}

impl PhoneKey {
    pub fn new(suite: Suite) -> Self {
        let private = noise::generate(suite).unwrap().to_vec();
        let public = noise::public(suite, &private).unwrap();
        PhoneKey { suite, private, public }
    }

    pub fn device(&self, id: &str) -> BridgeDevice {
        BridgeDevice { id: id.into(), name: "Test phone".into(), suite: self.suite, public: B64.encode(&self.public) }
    }
}

pub async fn ws(port: u16) -> Ws {
    let (ws, _) = tokio::time::timeout(T, tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{port}/channel"))).await.expect("connect in time").expect("connect");
    ws
}

/// The next binary frame, or `None` once the socket closed.
pub async fn frame(ws: &mut Ws) -> Option<Vec<u8>> {
    loop {
        match tokio::time::timeout(T, ws.next()).await.expect("a frame in time") {
            Some(Ok(Message::Binary(b))) => return Some(b.to_vec()),
            Some(Ok(Message::Close(_)) | Err(_)) | None => return None,
            Some(Ok(_)) => {}
        }
    }
}

pub async fn put(ws: &mut Ws, f: &[u8]) {
    let _ = ws.send(Message::Binary(f.to_vec().into())).await;
}

/// A pairing in progress or done: the transport, the SAS the phone computed, and the PC's key.
pub struct Paired {
    pub ws: Ws,
    pub t: Transport,
    pub sas: String,
    pub pc_public: Vec<u8>,
}

/// The phone's side of a pairing handshake: messages 1 to 3, then `pair_wait`. `Err` if the bridge
/// closed the connection on the way.
pub async fn pair(port: u16, key: &PhoneKey, mode: Mode, secret: &[u8], name: &str) -> Result<Paired, String> {
    let header = Header { kind: Kind::Pair, suite: key.suite, mode: Some(mode) };
    let mut hs = noise::initiator(&header, &key.private, None, Some(&noise::psk(secret, mode)), None).unwrap();
    let mut ws = ws(port).await;
    put(&mut ws, &[&header.bytes()[..], &noise::write(&mut hs, &[]).unwrap()].concat()).await;
    let m2 = frame(&mut ws).await.ok_or("closed after message 1")?;
    noise::read(&mut hs, &m2).map_err(|e| e.to_string())?;
    let pc_public = hs.get_remote_static().unwrap().to_vec();
    put(&mut ws, &noise::write(&mut hs, json!({ "name": name }).to_string().as_bytes()).unwrap()).await;
    let sas = noise::sas(hs.get_handshake_hash());
    let mut t = Transport::new(hs).unwrap();
    let wait = frame(&mut ws).await.ok_or("closed after message 3")?;
    let m: Value = serde_json::from_slice(&t.open(&wait).map_err(|e| e.to_string())?.unwrap()).unwrap();
    assert_eq!(m, json!({ "type": "pair_wait" }));
    Ok(Paired { ws, t, sas, pc_public })
}

impl Paired {
    /// What the bridge says once Pair or Cancel came: `paired` or `pair_refused`, then it closes.
    pub async fn outcome(&mut self) -> Value {
        let f = frame(&mut self.ws).await.expect("an outcome");
        let m: Value = serde_json::from_slice(&self.t.open(&f).unwrap().unwrap()).unwrap();
        assert!(frame(&mut self.ws).await.is_none(), "the pairing channel stayed open");
        m
    }
}

/// A paired device's connection.
pub struct Conn {
    pub ws: Ws,
    pub t: Transport,
    /// The first frame and every frame sent, as sent (for replays).
    pub sent: Vec<Vec<u8>>,
}

/// Connects as `key` to a PC whose key is `pc_public`: `Err` if the bridge refused the handshake.
pub async fn connect(port: u16, key: &PhoneKey, pc_public: &[u8]) -> Result<Conn, String> {
    let header = Header { kind: Kind::Connect, suite: key.suite, mode: None };
    let mut hs = noise::initiator(&header, &key.private, Some(pc_public), None, None).unwrap();
    let mut ws = ws(port).await;
    let first = [&header.bytes()[..], &noise::write(&mut hs, &[]).unwrap()].concat();
    put(&mut ws, &first).await;
    let m2 = frame(&mut ws).await.ok_or("refused at the first message")?;
    noise::read(&mut hs, &m2).map_err(|e| e.to_string())?;
    Ok(Conn { ws, t: Transport::new(hs).unwrap(), sent: vec![first] })
}

impl Conn {
    pub async fn send(&mut self, v: &Value) {
        for f in self.t.seal(v.to_string().as_bytes()).unwrap() {
            self.sent.push(f.clone());
            put(&mut self.ws, &f).await;
        }
    }

    /// The next message, or `None` once the channel closed.
    pub async fn next(&mut self) -> Option<Value> {
        loop {
            let f = frame(&mut self.ws).await?;
            if let Some(m) = self.t.open(&f).expect("a frame from the bridge opens") {
                return Some(serde_json::from_slice(&m).unwrap());
            }
        }
    }

    pub async fn expect(&mut self, pred: impl Fn(&Value) -> bool) -> Value {
        let end = Instant::now() + T;
        loop {
            assert!(Instant::now() < end, "no matching message in time");
            let m = self.next().await.expect("the channel closed while waiting");
            if pred(&m) {
                return m;
            }
        }
    }

    pub async fn hello(&mut self) -> Value {
        self.send(&json!({ "type": "hello_phone", "v": 1, "app_version": "0.0.1" })).await;
        self.expect(|m| m["type"] == "welcome_phone").await
    }

    /// Whether the bridge closes the socket within `within`, sending nothing more.
    pub async fn closed_within(&mut self, within: Duration) -> bool {
        matches!(tokio::time::timeout(within, frame(&mut self.ws)).await, Ok(None))
    }
}

/// Pairs `key` through `offer`'s typed code (or QR secret), Pair pressed by the test: the device id.
pub async fn pair_and_confirm(b: &mut Bridge, key: &PhoneKey, mode: Mode, offer_id: &str, device_id: &str) -> Paired {
    let (secret, code, _) = b.offer(offer_id).await;
    let s: Vec<u8> = match mode {
        Mode::Qr => secret,
        Mode::Code => code.into_bytes(),
    };
    let mut p = pair(b.port, key, mode, &s, "Test phone").await.expect("paired");
    let FromBridge::Pending { sas, .. } = b.said_where(|m| matches!(m, FromBridge::Pending { .. })).await else { unreachable!() };
    assert_eq!(sas, p.sas, "the SAS differs between the PC and the phone");
    b.tell(&ToBridge::PairConfirm { offer_id: offer_id.into(), device: key.device(device_id) }).await;
    assert_eq!(p.outcome().await["type"], "paired");
    p
}

/// A stand-in supervisor: welcomes the bridge, answers nothing else, and records every text frame
/// the bridge sends and how many connections it opened.
pub struct StandIn {
    pub frames: Arc<Mutex<Vec<String>>>,
    pub connections: Arc<Mutex<usize>>,
}

impl StandIn {
    pub async fn start(state: &Path) -> StandIn {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let pid = std::process::id();
        kaava_ipc::endpoint::write(state, &Endpoint { port, token: TOKEN.into(), pid, started: kaava_ipc::endpoint::process_started(pid).unwrap() }).unwrap();
        let (frames, connections) = (Arc::new(Mutex::new(Vec::new())), Arc::new(Mutex::new(0)));
        let (f, c) = (Arc::clone(&frames), Arc::clone(&connections));
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                *c.lock().unwrap() += 1;
                let f = Arc::clone(&f);
                tokio::spawn(async move {
                    let Ok(mut ws) = tokio_tungstenite::accept_async(stream).await else { return };
                    while let Some(Ok(m)) = ws.next().await {
                        let Message::Text(t) = m else { continue };
                        f.lock().unwrap().push(t.as_str().to_owned());
                        if let Ok(ClientMsg::Hello { .. }) = serde_json::from_str::<ClientMsg>(t.as_str()) {
                            let w = ServerMsg::Welcome { supervisor_version: "0".into(), features: vec!["bridge_role".into(), "interrupt".into()] };
                            let _ = ws.send(Message::Text(serde_json::to_string(&w).unwrap().into())).await;
                        }
                    }
                });
            }
        });
        StandIn { frames, connections }
    }

    /// The frames that weren't the bridge's hello.
    pub fn sent(&self) -> Vec<String> {
        self.frames.lock().unwrap().iter().filter(|t| !t.contains(r#""type":"hello""#)).cloned().collect()
    }

    pub fn connections(&self) -> usize {
        *self.connections.lock().unwrap()
    }
}

/// An `act` the supervisor would act on: an Interrupt.
pub fn interrupt() -> Value {
    json!({ "type": "act", "id": "a1", "based_on": { "kind": "state", "rev": 0 }, "msg": { "type": "interrupt", "session_id": 2 } })
}
