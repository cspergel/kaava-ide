//! The Tailscale transport end to end (the phone companion plan, Task 7), loopback only: the real
//! bridge binary, this test as the supervisor's control link, and a stand-in `tailscale`
//! (`kaava-test-fake-tailscale`, printing the documented JSON from `fixtures/tailscale.json`) that
//! records every argv it was run with. **No real Tailscale, no outside network.**
//!
//! - The check runs only when asked, and runs only the two read-only commands.
//! - Not set up: the exact command for the bridge's own port. Ready: the URL. Not installed, not
//!   connected, a hang (bounded): said as such.
//! - The `ts.net` name a check read is let in (and only it, `https`), and stays let in across a
//!   restart; before any check, and for any other host or origin, nothing.
//! - The port is the same across a restart, and a taken one is picked again, the old one named.
//!
//! Every bridge started here is killed by its handle if the test fails (`kill_on_drop`); every wait
//! is bounded.
mod support;

use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use kaava_ipc::{FromBridge, ServeFailure, ServeState, ToBridge};
use serde_json::Value;
use support::{Bridge, T};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const FAKE: &str = env!("CARGO_BIN_EXE_kaava-test-fake-tailscale");
const FIX: &str = include_str!("../fixtures/tailscale.json");
const PC: &str = "pc.example-tailnet.ts.net";
const READ_ONLY: [&str; 2] = ["status --json", "serve status --json"];

/// The stand-in's folder: what it prints, and its log.
struct Fake(tempfile::TempDir);

impl Fake {
    fn new(status: &str, serve: &str) -> Fake {
        let f = Fake(tempfile::tempdir().unwrap());
        f.set(status, serve);
        f
    }

    fn fixture(name: &str) -> String {
        let all: Value = serde_json::from_str(FIX).unwrap();
        serde_json::to_string(&all[name]).unwrap()
    }

    /// `serve` with the fixture's port 41234 changed to `port`.
    fn set(&self, status: &str, serve: &str) {
        std::fs::write(self.0.path().join("status.json"), Self::fixture(status)).unwrap();
        std::fs::write(self.0.path().join("serve.json"), Self::fixture(serve)).unwrap();
    }

    fn set_serve_port(&self, serve: &str, port: u16) {
        std::fs::write(self.0.path().join("serve.json"), Self::fixture(serve).replace("41234", &port.to_string())).unwrap();
    }

    fn put(&self, file: &str, text: &str) {
        std::fs::write(self.0.path().join(file), text).unwrap();
    }

    fn calls(&self) -> Vec<String> {
        std::fs::read_to_string(self.0.path().join("calls.log")).map(|t| t.lines().map(str::to_owned).collect()).unwrap_or_default()
    }

    fn env(&self) -> Vec<(String, String)> {
        vec![("KAAVA_TEST".into(), "1".into()), ("KAAVA_TAILSCALE".into(), FAKE.into()), ("KAAVA_FAKE_TS".into(), self.0.path().to_string_lossy().into_owned())]
    }
}

/// Asks for a check; its answer.
async fn check(b: &mut Bridge) -> (ServeState, u16, Option<u16>) {
    b.tell(&ToBridge::ServeCheck).await;
    match b.said_where(|m| matches!(m, FromBridge::Serve { .. })).await {
        FromBridge::Serve { serve, port, moved_from } => (serve, port, moved_from),
        _ => unreachable!(),
    }
}

/// A raw HTTP/1.1 request on loopback with this `Host` (and `Origin`, and a WebSocket upgrade if
/// asked): the status code.
async fn status_of(port: u16, path: &str, host: &str, origin: Option<&str>, upgrade: bool) -> u16 {
    let mut s = tokio::time::timeout(T, tokio::net::TcpStream::connect(("127.0.0.1", port))).await.expect("connect in time").unwrap();
    let mut req = format!("GET {path} HTTP/1.1\r\nHost: {host}\r\n");
    if let Some(o) = origin {
        req.push_str(&format!("Origin: {o}\r\n"));
    }
    if upgrade {
        req.push_str("Upgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n");
    } else {
        req.push_str("Connection: close\r\n");
    }
    req.push_str("\r\n");
    s.write_all(req.as_bytes()).await.unwrap();
    let mut buf = vec![0u8; 512];
    let n = tokio::time::timeout(T, s.read(&mut buf)).await.expect("an answer in time").unwrap();
    let line = String::from_utf8_lossy(&buf[..n]).lines().next().unwrap_or("").to_owned();
    line.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or_else(|| panic!("no status in {line:?}"))
}

fn saved(state: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(state.join(kaava_bridge::port::SERVE_FILE)).unwrap()).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_check_reads_only_runs_when_asked_and_says_the_command_then_ready() {
    let state = tempfile::tempdir().unwrap();
    let fake = Fake::new("status_running", "serve_empty");
    let mut b = Bridge::start_with(state.path(), &fake.env()).await;
    b.keys().await;
    // Nothing is checked until asked: no command at its start, nor while it idles.
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    assert_eq!(fake.calls(), Vec::<String>::new(), "a check ran without being asked");
    // Before a check, the ts.net name is no host of the bridge's.
    assert_eq!(status_of(b.port, "/", PC, None, false).await, 403);

    let (serve, port, moved) = check(&mut b).await;
    assert_eq!(port, b.port);
    assert_eq!(moved, None);
    assert_eq!(serve, ServeState::NotSetUp { host: PC.into(), command: format!("tailscale serve --bg {}", b.port), serving: None, https: true });
    assert_eq!(fake.calls(), READ_ONLY, "only the two read-only commands, in order");

    // The user ran the command: Serve sends https://pc…/ to the bridge's port.
    fake.set_serve_port("serve_ready", b.port);
    let (serve, ..) = check(&mut b).await;
    assert_eq!(serve, ServeState::Ready { url: format!("https://{PC}"), foreground: false });
    // One port off (the boundary) is not the bridge.
    fake.set_serve_port("serve_ready", b.port + 1);
    let (serve, ..) = check(&mut b).await;
    assert_eq!(serve, ServeState::NotSetUp { host: PC.into(), command: format!("tailscale serve --bg {}", b.port), serving: Some(format!("http://127.0.0.1:{}", b.port + 1)), https: true });
    assert_eq!(fake.calls(), [READ_ONLY, READ_ONLY, READ_ONLY].concat());
    // Still nothing on its own afterwards.
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    assert_eq!(fake.calls().len(), 6, "a check ran without being asked");
    b.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_pcs_own_ts_net_name_is_let_in_with_https_and_nothing_else_and_kept_across_a_restart() {
    let state = tempfile::tempdir().unwrap();
    let fake = Fake::new("status_running", "serve_empty");
    let mut b = Bridge::start_with(state.path(), &fake.env()).await;
    b.keys().await;
    check(&mut b).await;
    let https = format!("https://{PC}");
    // The page and its channel, as Tailscale Serve hands them on (the Host kept).
    assert_eq!(status_of(b.port, "/", PC, None, false).await, 200);
    assert_eq!(status_of(b.port, "/", &format!("{PC}:443"), None, false).await, 200);
    assert_eq!(status_of(b.port, "/channel", PC, Some(&https), true).await, 101);
    // Loopback, for this PC.
    assert_eq!(status_of(b.port, "/channel", &format!("127.0.0.1:{}", b.port), Some(&format!("http://127.0.0.1:{}", b.port)), true).await, 101);
    // Any other host or origin: nothing, not even the page.
    for (host, origin) in [
        ("evil.example", None),
        ("other.example-tailnet.ts.net", None),
        ("pc.example-tailnet.ts.net.evil.example", None),
        (PC, Some("https://evil.example")),
        (PC, Some("http://pc.example-tailnet.ts.net")),
        (PC, Some("https://other.example-tailnet.ts.net")),
    ] {
        assert_eq!(status_of(b.port, "/channel", host, origin, true).await, 403, "{host} {origin:?}");
        assert_eq!(status_of(b.port, "/", host, origin, false).await, 403, "{host} {origin:?}");
    }
    // A restart: the same port, and the name still let in with no check run.
    let port = b.port;
    b.stop().await;
    let calls = fake.calls().len();
    let mut b = Bridge::start_with(state.path(), &fake.env()).await;
    assert_eq!(b.port, port, "the port changed across a restart");
    b.keys().await;
    assert_eq!(status_of(b.port, "/channel", PC, Some(&https), true).await, 101);
    assert_eq!(fake.calls().len(), calls, "a restart ran a check");
    assert_eq!(saved(state.path())["host"], PC);
    b.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_taken_port_is_picked_again_and_the_check_names_the_old_one_until_serve_points_at_the_new() {
    let state = tempfile::tempdir().unwrap();
    let fake = Fake::new("status_running", "serve_empty");
    let b = Bridge::start_with(state.path(), &fake.env()).await;
    let old = b.port;
    fake.set_serve_port("serve_ready", old);
    b.stop().await;
    // Someone else takes it while the bridge is stopped.
    let squatter = tokio::net::TcpListener::bind(("127.0.0.1", old)).await.unwrap();
    let mut b = Bridge::start_with(state.path(), &fake.env()).await;
    assert_ne!(b.port, old);
    b.keys().await;
    let (serve, port, moved) = check(&mut b).await;
    assert_eq!((port, moved), (b.port, Some(old)));
    assert_eq!(serve, ServeState::NotSetUp { host: PC.into(), command: format!("tailscale serve --bg {}", b.port), serving: Some(format!("http://127.0.0.1:{old}")), https: true });
    // The new port is kept from now on, even once the old one is free again.
    let new = b.port;
    b.stop().await;
    drop(squatter);
    let mut b = Bridge::start_with(state.path(), &fake.env()).await;
    assert_eq!(b.port, new);
    b.keys().await;
    assert_eq!(check(&mut b).await.2, Some(old), "the move was forgotten before Serve was pointed again");
    // The user points Serve at the new port: ready, and the move is done.
    fake.set_serve_port("serve_ready", new);
    assert_eq!(check(&mut b).await, (ServeState::Ready { url: format!("https://{PC}"), foreground: false }, new, None));
    assert!(saved(state.path()).get("moved_from").is_none());
    b.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn not_installed_not_connected_and_a_hang_are_said_and_bounded() {
    let state = tempfile::tempdir().unwrap();
    // Not installed: in a test, no stand-in named is no Tailscale (the real one is never looked for).
    let missing: Vec<(String, String)> = vec![("KAAVA_TEST".into(), "1".into()), ("KAAVA_TAILSCALE".into(), PathBuf::from(state.path()).join("no-tailscale.exe").to_string_lossy().into_owned())];
    let mut b = Bridge::start_with(state.path(), &missing).await;
    b.keys().await;
    assert_eq!(check(&mut b).await.0, ServeState::NotInstalled);
    b.stop().await;

    let fake = Fake::new("status_needs_login", "serve_empty");
    let mut b = Bridge::start_with(state.path(), &fake.env()).await;
    b.keys().await;
    assert_eq!(check(&mut b).await.0, ServeState::NotRunning { backend: Some("NeedsLogin".into()) });
    assert_eq!(fake.calls(), ["status --json"], "Serve was read with Tailscale not connected");
    // Its service not answering: the status command fails.
    fake.put("status.exit", "1");
    assert_eq!(check(&mut b).await.0, ServeState::NotRunning { backend: None });
    std::fs::remove_file(fake.0.path().join("status.exit")).unwrap();
    // A hang: killed at the bound, and said.
    fake.set("status_running", "serve_empty");
    fake.put("sleep_ms", "20000");
    let at = Instant::now();
    assert_eq!(check(&mut b).await.0, ServeState::Failed { reason: ServeFailure::Timeout });
    assert!(at.elapsed() < kaava_bridge::tailscale::READ_WAIT + Duration::from_secs(3), "{:?}", at.elapsed());
    assert!(fake.calls().iter().all(|c| READ_ONLY.contains(&c.as_str())), "{:?}", fake.calls());
    b.stop().await;
}
