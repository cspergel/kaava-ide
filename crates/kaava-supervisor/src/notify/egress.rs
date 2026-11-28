//! The one place the supervisor opens a connection to anything but itself (B2.8; gate N1). Every
//! other source file is held to that by `tests/egress_source.rs`, as `git.rs` holds git.
//!
//! - **The host allow-list:** a request goes only to the scheme, host and port of the URL the user
//!   configured for that channel ([`Allowed`]), or, for Web Push to the phone app (Task 10), of a
//!   subscription's endpoint on the push services' list (`webpush::endpoint`); anything else is refused before a connection is
//!   made. No redirect is followed, and no proxy is read (Windows' or the environment's): either
//!   could send the message somewhere the user didn't name.
//! - **HTTPS**, through Windows' own TLS (SChannel, by `reqwest`'s `native-tls`): certificates are
//!   checked against Windows' store. Plain `http` only to this PC (`127.0.0.1`, `::1`,
//!   `localhost`): a self-hosted ntfy beside Kaava, and the tests' loopback servers.
//! - **No telemetry:** nothing here is called but by a channel the user turned on.
//! - **Nothing is logged here.** A failure is told as a few words ([`Outcome::words`]), never a URL,
//!   a header or a body.
//!
//! The client is made when a channel turns on and dropped when every channel is off: then no pool,
//! no connection, no task is left.

use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

pub use reqwest::Url;
use reqwest::header::{CONTENT_TYPE, HeaderMap, HeaderName, HeaderValue};

/// Requests attempted by this process, all channels together (gate N1's counter).
pub static ATTEMPTS: AtomicU64 = AtomicU64::new(0);

/// A request's whole time, connect included.
pub const TIMEOUT: Duration = Duration::from_secs(10);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// Why a URL can't be a channel's.
pub fn check_url(raw: &str) -> Result<Url, &'static str> {
    if raw.len() > kaava_ipc::MAX_PUSH_URL {
        return Err("the URL is too long");
    }
    let url = Url::parse(raw.trim()).map_err(|_| "that is not a URL")?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err("a URL may not hold a user name or password: use the key instead");
    }
    let Some(host) = url.host_str() else { return Err("the URL needs a host") };
    match url.scheme() {
        "https" => Ok(url),
        "http" if is_loopback(host) => Ok(url),
        "http" => Err("use https (plain http only to this PC)"),
        _ => Err("use an https URL"),
    }
}

fn is_loopback(host: &str) -> bool {
    matches!(host, "127.0.0.1" | "[::1]" | "::1" | "localhost")
}

/// The one scheme, host and port a channel may reach.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Allowed {
    scheme: String,
    host: String,
    port: Option<u16>,
}

impl Allowed {
    /// The origin of `url` (already [`check_url`]ed).
    pub fn of(url: &Url) -> Self {
        Allowed { scheme: url.scheme().to_owned(), host: url.host_str().unwrap_or_default().to_ascii_lowercase(), port: url.port_or_known_default() }
    }

    pub fn allows(&self, url: &Url) -> bool {
        *self == Allowed::of(url) && check_url(url.as_str()).is_ok()
    }

    pub fn host(&self) -> &str {
        &self.host
    }
}

/// One POST.
pub struct Request {
    pub url: Url,
    /// `application/json` for ntfy and the webhook; `application/octet-stream` for Web Push.
    pub content_type: &'static str,
    /// Plain headers, then the secret ones (marked sensitive: `reqwest` never prints them).
    pub headers: Vec<(&'static str, String)>,
    pub secret: Option<(String, crate::environment::SecretValue)>,
    pub body: Vec<u8>,
}

/// How one try went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// 2xx.
    Sent(u16),
    /// Another status.
    Status(u16),
    /// No connection, or it broke.
    Connect,
    Timeout,
    /// Not sent: outside the allow-list, or a header that can't be sent.
    Refused,
}

impl Outcome {
    /// Worth another try: the server or the network, not the request.
    pub fn retry(self) -> bool {
        match self {
            Outcome::Status(s) => s == 429 || s >= 500,
            Outcome::Connect | Outcome::Timeout => true,
            Outcome::Sent(_) | Outcome::Refused => false,
        }
    }

    /// A few words for the channel's status line: never a URL, a header or a body.
    pub fn words(self) -> String {
        match self {
            Outcome::Sent(s) => format!("HTTP {s}"),
            Outcome::Status(401) | Outcome::Status(403) => "HTTP 401/403: check the token or key".into(),
            Outcome::Status(s) => format!("HTTP {s}"),
            Outcome::Connect => "could not connect".into(),
            Outcome::Timeout => "timed out".into(),
            Outcome::Refused => "not sent: not the configured host".into(),
        }
    }
}

/// The HTTP client, while a channel is on.
pub struct Egress {
    client: reqwest::Client,
}

impl Egress {
    pub fn new() -> Result<Self, String> {
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(TIMEOUT)
            .connect_timeout(CONNECT_TIMEOUT)
            .pool_max_idle_per_host(0)
            .user_agent("Kaava")
            .build()
            .map_err(|_| "the HTTP client could not start".to_owned())?;
        Ok(Egress { client })
    }

    /// POSTs `req` if `allowed` allows its URL.
    pub async fn post(&self, allowed: &Allowed, req: Request) -> Outcome {
        if !allowed.allows(&req.url) {
            return Outcome::Refused;
        }
        let mut headers = HeaderMap::new();
        headers.insert(CONTENT_TYPE, HeaderValue::from_static(req.content_type));
        for (name, value) in &req.headers {
            let (Ok(n), Ok(v)) = (HeaderName::from_bytes(name.as_bytes()), HeaderValue::from_str(value)) else { return Outcome::Refused };
            headers.insert(n, v);
        }
        if let Some((name, value)) = &req.secret {
            let (Ok(n), Ok(mut v)) = (HeaderName::from_bytes(name.as_bytes()), HeaderValue::from_str(value.as_str())) else { return Outcome::Refused };
            v.set_sensitive(true);
            headers.insert(n, v);
        }
        ATTEMPTS.fetch_add(1, Ordering::SeqCst);
        match self.client.post(req.url).headers(headers).body(req.body).send().await {
            Ok(r) if r.status().is_success() => Outcome::Sent(r.status().as_u16()),
            Ok(r) => Outcome::Status(r.status().as_u16()),
            Err(e) if e.is_timeout() => Outcome::Timeout,
            Err(_) => Outcome::Connect,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_are_https_or_this_pc() {
        assert!(check_url("https://ntfy.sh").is_ok());
        assert!(check_url("https://hooks.example.com/x?y=1").is_ok());
        assert!(check_url("http://127.0.0.1:8080").is_ok());
        assert!(check_url("http://localhost/ntfy").is_ok());
        assert!(check_url("http://[::1]:9/").is_ok());
        assert_eq!(check_url("http://ntfy.sh").unwrap_err(), "use https (plain http only to this PC)");
        assert_eq!(check_url("http://192.168.1.10").unwrap_err(), "use https (plain http only to this PC)");
        assert!(check_url("ftp://ntfy.sh").is_err());
        assert!(check_url("file:///C:/x").is_err());
        assert!(check_url("https://user:pw@ntfy.sh").is_err());
        assert!(check_url("ntfy.sh").is_err());
        assert!(check_url(&format!("https://a.example/{}", "x".repeat(kaava_ipc::MAX_PUSH_URL))).is_err());
    }

    #[test]
    fn the_allow_list_is_one_origin() {
        let a = Allowed::of(&check_url("https://ntfy.sh/").unwrap());
        assert!(a.allows(&Url::parse("https://ntfy.sh/topic").unwrap()));
        assert!(a.allows(&Url::parse("https://NTFY.sh:443/").unwrap()));
        assert!(!a.allows(&Url::parse("https://ntfy.sh.evil.example/").unwrap()));
        assert!(!a.allows(&Url::parse("https://ntfy.sh:8443/").unwrap()));
        assert!(!a.allows(&Url::parse("http://ntfy.sh/").unwrap()));
        assert!(!a.allows(&Url::parse("https://example.com/").unwrap()));
        let l = Allowed::of(&check_url("http://127.0.0.1:5000").unwrap());
        assert!(!l.allows(&Url::parse("http://127.0.0.1:5001").unwrap()), "another port on this PC");
    }

    #[test]
    fn only_the_server_or_the_network_is_tried_again() {
        assert!(Outcome::Status(500).retry() && Outcome::Status(503).retry() && Outcome::Status(429).retry());
        assert!(Outcome::Connect.retry() && Outcome::Timeout.retry());
        assert!(!Outcome::Status(400).retry() && !Outcome::Status(401).retry() && !Outcome::Status(499).retry());
        assert!(!Outcome::Sent(200).retry() && !Outcome::Refused.retry());
    }
}
