//! The PC's last word before sleep (the phone companion plan, §2.4): a simulated suspend notice
//! (the one `power.rs` sends from Windows' callback) tells every connected phone
//! `pc { asleep, at }` and closes its channel; after the resume a phone connects again. In process,
//! loopback only, the test-only plaintext channel, no supervisor (none is needed to say this).
use std::{sync::Arc, time::Duration};

use futures_util::{SinkExt, StreamExt};
use kaava_bridge::{Config, Power, channel};
use serde_json::{Value, json};
use tokio::{net::TcpListener, sync::broadcast};
use tokio_tungstenite::tungstenite::Message;

const T: Duration = Duration::from_secs(15);

type Ws = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// The plaintext channel, each connection a phone of its own (one device has one connection).
#[derive(Default)]
struct Phones(std::sync::atomic::AtomicUsize);
struct One(Box<dyn channel::Channel>, String);

impl channel::ChannelKind for Phones {
    fn start(&self) -> anyhow::Result<Box<dyn channel::Channel>> {
        let n = self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(Box::new(One(channel::ChannelKind::start(&channel::Plaintext)?, format!("ph-{n}"))))
    }
    fn name(&self) -> &'static str {
        "test phones"
    }
}

impl channel::Channel for One {
    fn open(&mut self, frame: &[u8]) -> anyhow::Result<channel::Opened> {
        self.0.open(frame)
    }
    fn seal(&mut self, text: &str) -> anyhow::Result<Vec<Vec<u8>>> {
        self.0.seal(text)
    }
    fn ready(&self) -> bool {
        self.0.ready()
    }
    fn device(&self) -> Option<kaava_ipc::PhoneDevice> {
        Some(kaava_ipc::PhoneDevice { id: self.1.clone(), name: "Phone".into() })
    }
}

async fn next(ws: &mut Ws) -> Option<Value> {
    loop {
        match tokio::time::timeout(T, ws.next()).await.expect("a frame in time") {
            Some(Ok(Message::Binary(b))) => return Some(serde_json::from_slice(&b).unwrap()),
            Some(Ok(Message::Close(_)) | Err(_)) | None => return None,
            Some(Ok(_)) => {}
        }
    }
}

async fn connected(port: u16) -> Ws {
    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{port}/channel")).await.unwrap();
    ws.send(Message::Binary(json!({ "type": "hello_phone", "v": 1, "app_version": "0" }).to_string().into_bytes().into())).await.unwrap();
    assert_eq!(next(&mut ws).await.unwrap()["type"], "welcome_phone");
    ws
}

#[tokio::test(flavor = "multi_thread")]
async fn a_suspend_tells_every_phone_the_pc_is_asleep_and_closes_and_a_phone_comes_back_after_it() {
    let dir = tempfile::tempdir().unwrap();
    let (tx, _) = broadcast::channel(4);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let cfg = Arc::new(Config { state_dir: dir.path().into(), channel: Box::new(Phones::default()), pc_name: "Desk".into(), transport: kaava_ipc::Transport::Tailscale, power: tx.clone(), serve: kaava_bridge::port::ServeInfo::unsaved(port) });
    tokio::spawn(kaava_bridge::serve::serve(listener, cfg));
    let (mut a, mut b) = (connected(port).await, connected(port).await);
    // A resume is no last word: nothing is sent for it.
    tx.send(Power::Resume(1)).unwrap();
    a.send(Message::Binary(json!({ "type": "ping" }).to_string().into_bytes().into())).await.unwrap();
    assert_eq!(next(&mut a).await.unwrap(), json!({ "type": "pong" }));
    tx.send(Power::Suspend(1_764_166_920_000)).unwrap();
    for ws in [&mut a, &mut b] {
        assert_eq!(next(ws).await.unwrap(), json!({ "type": "pc", "state": "asleep", "at": 1_764_166_920_000u64 }));
        assert!(next(ws).await.is_none(), "the channel stayed open");
    }
    // Awake again: the listener is still there.
    // (No phone is connected now, so no one may be listening: the notice is still sent.)
    let _ = tx.send(Power::Resume(1_764_170_000_000));
    let mut c = connected(port).await;
    c.send(Message::Binary(json!({ "type": "ping" }).to_string().into_bytes().into())).await.unwrap();
    assert_eq!(next(&mut c).await.unwrap(), json!({ "type": "pong" }));
}
