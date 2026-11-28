//! The bridge's one loopback port (the plan's §2.9 and Task 7): the PWA's files, built into the
//! binary (`build.rs`), and the phone's channel at `/channel` (a WebSocket of channel frames). It
//! binds 127.0.0.1 only; Tailscale Serve, set up by the user, brings the tailnet to it, and keeps
//! the `Host` a page was loaded from (`pc.<tailnet>.ts.net`).
//!
//! **Who is answered** ([`via`], [`origin_ok`]): a request's `Host` must be this port on loopback
//! (`127.0.0.1:<port>`, `localhost:<port>`), or the PC's own `ts.net` name as the last Serve check
//! read it ([`crate::port::ServeInfo::host`]). Any other host is refused (a page from another
//! name that resolves to 127.0.0.1 reaches nothing). A page's `Origin` must then be that same host,
//! `https` for the `ts.net` name and `http` for loopback.
//!
//! **What a page may do** ([`CSP`]): the phone app's own policy (`apps/phone/vite.config.ts`),
//! plus `frame-ancestors 'none'`, which only a header can say. Nothing but this origin.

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

mod web {
    include!(concat!(env!("OUT_DIR"), "/web_files.rs"));
}
/// Whether the phone app is built in (else a placeholder page says so).
pub const APP_BUILT: bool = web::BUILT;

/// The phone app's policy (`apps/phone/vite.config.ts`'s `CSP`, held to it by a test) plus
/// `frame-ancestors 'none'`: no script, style, connection or worker but this origin's, nothing
/// framed.
pub const CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; font-src 'self'; connect-src 'self'; manifest-src 'self'; worker-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

/// A file's type, by its extension (the ones `build.rs` lets in).
pub fn content_type(path: &str) -> Option<&'static str> {
    Some(match path.rsplit_once('.')?.1 {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "svg" => "image/svg+xml",
        "webmanifest" => "application/manifest+json",
        "json" => "application/json",
        "png" => "image/png",
        "ico" => "image/x-icon",
        "txt" => "text/plain; charset=utf-8",
        "woff2" => "font/woff2",
        _ => return None,
    })
}

/// The built-in file at a request's path (`/` is `index.html`), exactly: no other spelling.
pub fn file(path: &str) -> Option<(&'static str, &'static [u8])> {
    let rel = match path {
        "/" => "index.html",
        p => p.strip_prefix('/')?,
    };
    web::FILES.iter().find(|(p, _)| *p == rel).map(|(p, b)| (*p, *b))
}

/// Every built-in file's path (tests).
pub fn files() -> impl Iterator<Item = &'static str> {
    web::FILES.iter().map(|(p, _)| *p)
}

/// The way a request came, by its `Host`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Via {
    /// `127.0.0.1:<port>` or `localhost:<port>`: on this PC.
    Loopback,
    /// The PC's own `ts.net` name: through Tailscale Serve.
    Tailnet,
}

/// Which way a request with this `Host` came, or `None`: refused. `tailnet`: the PC's `ts.net`
/// name, if known.
pub fn via(host: &str, port: u16, tailnet: Option<&str>) -> Option<Via> {
    let host = host.to_ascii_lowercase();
    if host == format!("127.0.0.1:{port}") || host == format!("localhost:{port}") {
        return Some(Via::Loopback);
    }
    let name = tailnet?;
    (host == name || host == format!("{name}:443")).then_some(Via::Tailnet)
}

/// A request's `Origin` (none: not a page) names the host it was sent to, with the scheme of the
/// way it came.
pub fn origin_ok(origin: Option<&str>, host: &str, via: Via) -> bool {
    let Some(origin) = origin else { return true };
    let host = host.to_ascii_lowercase();
    let want = match via {
        Via::Loopback => format!("http://{host}"),
        Via::Tailnet => format!("https://{}", host.strip_suffix(":443").unwrap_or(&host)),
    };
    origin.eq_ignore_ascii_case(&want)
}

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

/// Whether a request is let in by its `Host` and `Origin` (see the module's docs).
fn admitted(req: &Request<Incoming>, cfg: &Config) -> bool {
    let get = |h| req.headers().get(h).map(|v| v.to_str());
    let Some(Ok(host)) = get(header::HOST) else { return false };
    let origin = match get(header::ORIGIN) {
        None => None,
        Some(Ok(o)) => Some(o),
        Some(Err(_)) => return false,
    };
    let tailnet = cfg.serve.host();
    via(host, cfg.serve.port, tailnet.as_deref()).is_some_and(|v| origin_ok(origin, host, v))
}

/// A file's answer, with the page's security headers.
fn secured(mut r: Response<Full<Bytes>>) -> Response<Full<Bytes>> {
    let h = r.headers_mut();
    h.insert(header::CONTENT_SECURITY_POLICY, header::HeaderValue::from_static(CSP));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, header::HeaderValue::from_static("nosniff"));
    h.insert(header::REFERRER_POLICY, header::HeaderValue::from_static("no-referrer"));
    h.insert(header::CACHE_CONTROL, header::HeaderValue::from_static("no-cache"));
    r
}

async fn handle(req: Request<Incoming>, cfg: Arc<Config>, phones: Arc<AtomicUsize>) -> Result<Response<Full<Bytes>>, Infallible> {
    if !admitted(&req, &cfg) {
        return Ok(plain(StatusCode::FORBIDDEN, "another origin\n"));
    }
    if req.method() != Method::GET {
        return Ok(plain(StatusCode::METHOD_NOT_ALLOWED, "GET only\n"));
    }
    if req.uri().path() == "/channel" {
        return Ok(upgrade(req, cfg, phones));
    }
    let Some((name, body)) = file(req.uri().path()) else { return Ok(plain(StatusCode::NOT_FOUND, "not found\n")) };
    let mut r = Response::new(Full::new(Bytes::from_static(body)));
    r.headers_mut().insert(header::CONTENT_TYPE, header::HeaderValue::from_static(content_type(name).unwrap_or("application/octet-stream")));
    Ok(secured(r))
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

#[cfg(test)]
mod tests {
    use super::*;

    const PORT: u16 = 41_234;
    const PC: &str = "pc.example-tailnet.ts.net";

    #[test]
    fn a_host_is_this_port_on_loopback_or_the_pcs_own_ts_net_name() {
        assert_eq!(via("127.0.0.1:41234", PORT, None), Some(Via::Loopback));
        assert_eq!(via("LOCALHOST:41234", PORT, None), Some(Via::Loopback));
        assert_eq!(via(PC, PORT, Some(PC)), Some(Via::Tailnet));
        assert_eq!(via("PC.Example-Tailnet.TS.NET:443", PORT, Some(PC)), Some(Via::Tailnet));
        // Not before the name is known; not another PC's; not a look-alike; not another port.
        for (host, known) in [(PC, None), ("other.example-tailnet.ts.net", Some(PC)), ("pc.example-tailnet.ts.net.evil.example", Some(PC)), ("evil.example", Some(PC)), ("pc.example-tailnet.ts.net:8443", Some(PC)), ("127.0.0.1:41235", Some(PC)), ("127.0.0.1", Some(PC)), ("100.64.0.1:41234", Some(PC)), ("[::1]:41234", Some(PC))] {
            assert_eq!(via(host, PORT, known), None, "{host} with {known:?}");
        }
    }

    #[test]
    fn an_origin_must_be_the_host_with_its_ways_scheme() {
        assert!(origin_ok(None, PC, Via::Tailnet));
        assert!(origin_ok(Some("https://pc.example-tailnet.ts.net"), PC, Via::Tailnet));
        assert!(origin_ok(Some("https://pc.example-tailnet.ts.net"), "pc.example-tailnet.ts.net:443", Via::Tailnet));
        assert!(origin_ok(Some("http://127.0.0.1:41234"), "127.0.0.1:41234", Via::Loopback));
        for (origin, host, v) in [
            ("http://pc.example-tailnet.ts.net", PC, Via::Tailnet),
            ("https://evil.example", PC, Via::Tailnet),
            ("https://pc.example-tailnet.ts.net:8443", PC, Via::Tailnet),
            ("https://127.0.0.1:41234", "127.0.0.1:41234", Via::Loopback),
            ("http://127.0.0.1:41235", "127.0.0.1:41234", Via::Loopback),
            ("null", "127.0.0.1:41234", Via::Loopback),
        ] {
            assert!(!origin_ok(Some(origin), host, v), "{origin} for {host}");
        }
    }

    #[test]
    fn the_csp_is_the_phone_apps_own_plus_frame_ancestors() {
        let config = include_str!("../../../apps/phone/vite.config.ts");
        let block = config.split_once("export const CSP = [").unwrap().1.split_once("].join('; ')").unwrap().0;
        let parts: Vec<&str> = block.lines().map(str::trim).filter(|l| !l.is_empty()).map(|l| l.trim_end_matches(',').trim_matches('"')).collect();
        assert!(parts.len() >= 8, "{parts:?}");
        assert_eq!(CSP, format!("{}; frame-ancestors 'none'", parts.join("; ")));
        for loose in ["unsafe-inline", "unsafe-eval", "*", "http:", "https:", "ws:", "wss:"] {
            assert!(!CSP.contains(loose), "{loose}");
        }
    }

    #[test]
    fn every_built_in_file_has_a_type_and_only_exact_paths_are_found() {
        assert!(files().any(|p| p == "index.html"));
        for p in files() {
            assert!(content_type(p).is_some(), "{p}");
            assert!(file(&format!("/{p}")).is_some(), "{p}");
        }
        assert_eq!(file("/").map(|f| f.0), Some("index.html"));
        for bad in ["index.html", "//index.html", "/./index.html", "/INDEX.HTML", "/index.html/", "/../index.html", "/nope.js", ""] {
            assert!(file(bad).is_none(), "{bad}");
        }
        assert_eq!(content_type("a/b.webmanifest"), Some("application/manifest+json"));
        assert_eq!(content_type("a.exe"), None);
    }
}
