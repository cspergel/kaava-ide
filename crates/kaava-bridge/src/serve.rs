//! The bridge's one loopback port (the plan's §2.9 and Task 7): the PWA's files, built into the
//! binary, and the phone's channel at `/channel` (a WebSocket of channel frames). It binds
//! 127.0.0.1 only; Tailscale Serve, set up by the user, brings the tailnet to it.

use std::{
    convert::Infallible,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

use anyhow::{Result, bail};
use bytes::Bytes;
use http_body_util::Full;
use hyper::{Method, Request, Response, StatusCode, body::Incoming, header, service::service_fn};
use hyper_util::rt::TokioIo;
use tokio::net::TcpListener;
use tokio_tungstenite::{WebSocketStream, tungstenite::protocol::Role};

use crate::Config;

/// At most this many phones at once.
pub const MAX_PHONES: usize = 4;
/// The largest channel frame (the plan's §2.3: a Noise message is at most 65 535 bytes).
pub const MAX_FRAME: usize = 65_535;

/// The PWA's files (lane P-D builds the app; until then, a placeholder).
const INDEX: &str = include_str!("../web/index.html");
/// No script from anywhere but this origin, no connection but to it, nothing framed.
const CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; connect-src 'self'; img-src 'self' data:; frame-ancestors 'none'; base-uri 'none'; form-action 'none'";

/// Accepts connections on `listener` (which must be bound to 127.0.0.1) until the task ends.
pub async fn serve(listener: TcpListener, cfg: Arc<Config>) -> Result<()> {
    if !listener.local_addr()?.ip().is_loopback() {
        bail!("the bridge listens on 127.0.0.1 only");
    }
    let phones = Arc::new(AtomicUsize::new(0));
    loop {
        let (stream, peer) = listener.accept().await?;
        if !peer.ip().is_loopback() {
            continue;
        }
        let (cfg, phones) = (Arc::clone(&cfg), Arc::clone(&phones));
        tokio::spawn(async move {
            let service = service_fn(move |req| handle(req, Arc::clone(&cfg), Arc::clone(&phones)));
            let _ = hyper::server::conn::http1::Builder::new().serve_connection(TokioIo::new(stream), service).with_upgrades().await;
        });
    }
}

fn plain(status: StatusCode, body: &'static str) -> Response<Full<Bytes>> {
    let mut r = Response::new(Full::new(Bytes::from_static(body.as_bytes())));
    *r.status_mut() = status;
    r.headers_mut().insert(header::CONTENT_TYPE, header::HeaderValue::from_static("text/plain; charset=utf-8"));
    r
}

/// The request's `Origin` names the same host it was sent to (or there is none: not a page).
fn same_origin(req: &Request<Incoming>) -> bool {
    let Some(origin) = req.headers().get(header::ORIGIN) else { return true };
    let (Ok(origin), Some(Ok(host))) = (origin.to_str(), req.headers().get(header::HOST).map(|h| h.to_str())) else { return false };
    origin.split_once("://").is_some_and(|(_, h)| h.eq_ignore_ascii_case(host))
}

async fn handle(req: Request<Incoming>, cfg: Arc<Config>, phones: Arc<AtomicUsize>) -> Result<Response<Full<Bytes>>, Infallible> {
    if req.method() != Method::GET {
        return Ok(plain(StatusCode::METHOD_NOT_ALLOWED, "GET only\n"));
    }
    match req.uri().path() {
        "/" | "/index.html" => {
            let mut r = Response::new(Full::new(Bytes::from_static(INDEX.as_bytes())));
            let h = r.headers_mut();
            h.insert(header::CONTENT_TYPE, header::HeaderValue::from_static("text/html; charset=utf-8"));
            h.insert(header::CONTENT_SECURITY_POLICY, header::HeaderValue::from_static(CSP));
            h.insert(header::X_CONTENT_TYPE_OPTIONS, header::HeaderValue::from_static("nosniff"));
            h.insert(header::REFERRER_POLICY, header::HeaderValue::from_static("no-referrer"));
            h.insert(header::CACHE_CONTROL, header::HeaderValue::from_static("no-cache"));
            Ok(r)
        }
        "/channel" => Ok(upgrade(req, cfg, phones)),
        _ => Ok(plain(StatusCode::NOT_FOUND, "not found\n")),
    }
}

/// Counts one phone while it is connected.
struct Slot(Arc<AtomicUsize>);

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

fn upgrade(mut req: Request<Incoming>, cfg: Arc<Config>, phones: Arc<AtomicUsize>) -> Response<Full<Bytes>> {
    let is_ws = req.headers().get(header::UPGRADE).and_then(|v| v.to_str().ok()).is_some_and(|v| v.eq_ignore_ascii_case("websocket"));
    let Some(key) = req.headers().get(header::SEC_WEBSOCKET_KEY).cloned() else { return plain(StatusCode::BAD_REQUEST, "a WebSocket upgrade only\n") };
    if !is_ws {
        return plain(StatusCode::BAD_REQUEST, "a WebSocket upgrade only\n");
    }
    if !same_origin(&req) {
        return plain(StatusCode::FORBIDDEN, "another origin\n");
    }
    // The channel first: with none (Task 6 not built), the connection is refused.
    let channel = match cfg.channel.start() {
        Ok(c) => c,
        Err(_) => return plain(StatusCode::SERVICE_UNAVAILABLE, "pairing isn't available yet\n"),
    };
    if phones.fetch_add(1, Ordering::SeqCst) >= MAX_PHONES {
        phones.fetch_sub(1, Ordering::SeqCst);
        return plain(StatusCode::SERVICE_UNAVAILABLE, "too many phones\n");
    }
    let slot = Slot(phones);
    let accept = tokio_tungstenite::tungstenite::handshake::derive_accept_key(key.as_bytes());
    let power = cfg.power.subscribe();
    let on = hyper::upgrade::on(&mut req);
    tokio::spawn(async move {
        let _slot = slot;
        let Ok(upgraded) = on.await else { return };
        let ws_config = tokio_tungstenite::tungstenite::protocol::WebSocketConfig::default().max_message_size(Some(MAX_FRAME)).max_frame_size(Some(MAX_FRAME));
        let ws = WebSocketStream::from_raw_socket(TokioIo::new(upgraded), Role::Server, Some(ws_config)).await;
        let _ = crate::phone::run(ws, channel, cfg, power).await;
    });
    let mut r = Response::new(Full::new(Bytes::new()));
    *r.status_mut() = StatusCode::SWITCHING_PROTOCOLS;
    let h = r.headers_mut();
    h.insert(header::UPGRADE, header::HeaderValue::from_static("websocket"));
    h.insert(header::CONNECTION, header::HeaderValue::from_static("Upgrade"));
    h.insert(header::SEC_WEBSOCKET_ACCEPT, header::HeaderValue::from_str(&accept).expect("base64"));
    r
}
