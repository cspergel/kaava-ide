//! The hook intake (M8 S1, `kaava-native/docs/M8-signal.md`): Claude Code hook events from the
//! Kaava events plugin's forwarder (`kaava-hook`), taken on loopback.
//!
//! - **Where:** one listener on `127.0.0.1`, bound with `SO_EXCLUSIVEADDRUSE` (no other socket can
//!   share or take the port while it lives), made at the first "on" and kept for the run; off, it
//!   refuses every request unread ([`HookIntake::set_accepting`]).
//! - **Who:** each request carries this run's token (`X-Kaava-Token`, random per run, never stored
//!   or logged) and the protocol's version (`X-Kaava-Hook`), and names its tab in the path
//!   (`POST /hook/<session id>`). A wrong token, a missing header, a bad method or path, a head
//!   over [`MAX_HEAD`] or a body over [`MAX_BODY`]: closed with nothing said, counted as refused.
//! - **One deadline per request:** [`DEADLINE`] from accept to the body's last byte, so a stuck
//!   connection cannot hold the next one for longer than the forwarder waits.
//! - **Answer first:** `200` with an empty body (no decision) is written before the event is
//!   applied, so the forwarder never waits on Kaava's own work ([`Handler::judge`] alone runs
//!   before it: the process chain must be looked at while the forwarder still lives).
//! - **Nothing is written to disk.** The body is handed over in memory and dropped.
use std::{
    io::{Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use kaava_ipc::SessionId;

pub const MAX_HEAD: usize = 8 * 1024;
pub const MAX_BODY: usize = 256 * 1024;
/// From accept to the body's last byte.
pub const DEADLINE: Duration = Duration::from_millis(500);
/// The forwarder-to-intake protocol versions this build reads.
pub const PROTOCOLS: std::ops::RangeInclusive<u8> = 1..=1;

/// One good request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub session: SessionId,
    pub body: Vec<u8>,
    pub protocol: u8,
    /// `X-Kaava-Plugin`: the forwarder's version.
    pub plugin: Option<String>,
    /// `X-Kaava-Pid`: the forwarder's process (D8).
    pub pid: Option<u32>,
    /// `X-Kaava-Cut`: the body is the first part of a larger input.
    pub cut: bool,
}

/// What the intake hands requests to.
pub trait Handler: Send + Sync {
    /// Before the answer: whether to take it (the chain check, D8). Quick.
    fn judge(&self, req: &Request) -> bool;
    /// After the answer: the event, applied.
    fn apply(&self, req: Request);
    /// A request was refused (a counter).
    fn refused(&self);
}

pub struct HookIntake {
    port: u16,
    token: String,
    stop: Arc<AtomicBool>,
    /// Requests are taken (the setting is on). Off, the port stays this run's and every request is
    /// refused: a tab that kept the variables never reaches another program on a freed port.
    accepting: Arc<AtomicBool>,
}

impl HookIntake {
    /// Listens on loopback (on `port` if it is free, else a port the OS picks) with `token`, and
    /// serves requests one after another on its own thread.
    pub fn start(port: Option<u16>, token: String, handler: Arc<dyn Handler>) -> std::io::Result<Self> {
        let listener = port.and_then(|p| exclusive(p).ok()).map_or_else(|| exclusive(0), Ok)?;
        let port = listener.local_addr()?.port();
        let stop = Arc::new(AtomicBool::new(false));
        let accepting = Arc::new(AtomicBool::new(true));
        let (expect, done, open) = (token.clone(), Arc::clone(&stop), Arc::clone(&accepting));
        std::thread::Builder::new().name("hook-intake".into()).spawn(move || {
            for conn in listener.incoming() {
                if done.load(Ordering::Acquire) {
                    return;
                }
                let Ok(conn) = conn else { continue };
                if !open.load(Ordering::Acquire) {
                    // Off: refused unread (its token and body are never taken).
                    drop(conn);
                    continue;
                }
                // A handler's panic never ends the intake (or leaves a lock poisoned for it).
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| serve(conn, &expect, &*handler)));
            }
        })?;
        Ok(Self { port, token, stop, accepting })
    }

    /// Takes requests again, or refuses them (the setting), keeping the port.
    pub fn set_accepting(&self, on: bool) {
        self.accepting.store(on, Ordering::Release);
    }

    pub fn accepting(&self) -> bool {
        self.accepting.load(Ordering::Acquire)
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn token(&self) -> &str {
        &self.token
    }

    /// The variables a tab's environment gets so the forwarder can reach this intake as tab `id`.
    pub fn env_for(&self, id: SessionId) -> [(std::ffi::OsString, std::ffi::OsString); 3] {
        [("KAAVA_SESSION_ID".into(), id.to_string().into()), ("KAAVA_HOOK_PORT".into(), self.port.to_string().into()), ("KAAVA_HOOK_TOKEN".into(), self.token.clone().into())]
    }
}

impl Drop for HookIntake {
    /// Stops listening: the thread is woken by a connection of its own and ends; the port closes.
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], self.port)), Duration::from_millis(200));
    }
}

/// A loopback listener no other program can share or take over (`SO_EXCLUSIVEADDRUSE`, set before
/// the bind: even a socket asking for `SO_REUSEADDR` cannot bind this port while it lives).
fn exclusive(port: u16) -> std::io::Result<TcpListener> {
    let s = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::STREAM, Some(socket2::Protocol::TCP))?;
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawSocket;
        use windows_sys::Win32::Networking::WinSock::{SO_EXCLUSIVEADDRUSE, SOL_SOCKET, setsockopt};
        let on: i32 = 1;
        // SAFETY: a live socket's handle; the option's value is a local i32 and its size.
        let r = unsafe { setsockopt(s.as_raw_socket() as usize, SOL_SOCKET, SO_EXCLUSIVEADDRUSE, (&raw const on).cast(), std::mem::size_of::<i32>() as i32) };
        if r != 0 {
            return Err(std::io::Error::last_os_error());
        }
    }
    s.bind(&SocketAddr::from(([127, 0, 0, 1], port)).into())?;
    s.listen(128)?;
    Ok(s.into())
}

/// 128 random bits as hex (a v4 UUID: the OS's generator), as the server's own token is made.
pub fn new_token() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

fn serve(mut conn: TcpStream, token: &str, handler: &dyn Handler) {
    let end = Instant::now() + DEADLINE;
    let Some(req) = read_request(&mut conn, token, end) else {
        handler.refused();
        return;
    };
    if !std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| handler.judge(&req))).unwrap_or(false) {
        // Judged not this tab's: answered all the same (no decision), never applied.
        let _ = conn.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return;
    }
    let _ = conn.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    drop(conn);
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| handler.apply(req)));
}

fn read_some(conn: &mut TcpStream, buf: &mut [u8], end: Instant) -> Option<usize> {
    let left = end.checked_duration_since(Instant::now()).filter(|d| !d.is_zero())?;
    conn.set_read_timeout(Some(left)).ok()?;
    match conn.read(buf) {
        Ok(0) | Err(_) => None,
        Ok(n) => Some(n),
    }
}

/// The request, if its method, path, headers, token and sizes are right, read by `end`.
fn read_request(conn: &mut TcpStream, token: &str, end: Instant) -> Option<Request> {
    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 8192];
    let head_end = loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i;
        }
        if buf.len() > MAX_HEAD {
            return None;
        }
        let n = read_some(conn, &mut chunk, end)?;
        buf.extend_from_slice(&chunk[..n]);
    };
    if head_end > MAX_HEAD {
        return None;
    }
    let head = std::str::from_utf8(&buf[..head_end]).ok()?;
    let mut lines = head.split("\r\n");
    let mut first = lines.next()?.split(' ');
    let (method, path) = (first.next()?, first.next()?);
    if method != "POST" {
        return None;
    }
    let session: SessionId = path.strip_prefix("/hook/")?.parse().ok()?;
    let (mut len, mut ok, mut protocol, mut plugin, mut pid, mut cut) = (None, false, None, None, None, false);
    for l in lines {
        let Some((k, v)) = l.split_once(':') else { continue };
        let (k, v) = (k.trim().to_ascii_lowercase(), v.trim());
        match k.as_str() {
            "content-length" => len = v.parse::<usize>().ok(),
            "x-kaava-token" => ok = constant_eq(v.as_bytes(), token.as_bytes()),
            "x-kaava-hook" => protocol = v.parse::<u8>().ok(),
            "x-kaava-plugin" => plugin = Some(v.chars().filter(|c| c.is_ascii_alphanumeric() || ".-+".contains(*c)).take(32).collect::<String>()),
            "x-kaava-pid" => pid = v.parse::<u32>().ok(),
            "x-kaava-cut" => cut = v == "1",
            _ => {}
        }
    }
    let protocol = protocol.filter(|p| PROTOCOLS.contains(p))?;
    let len = len.filter(|&n| n <= MAX_BODY)?;
    if !ok {
        return None;
    }
    let mut body = buf[head_end + 4..].to_vec();
    while body.len() < len {
        let n = read_some(conn, &mut chunk, end)?;
        body.extend_from_slice(&chunk[..n]);
    }
    body.truncate(len);
    Some(Request { session, body, protocol, plugin: plugin.filter(|p| !p.is_empty()), pid, cut })
}

fn constant_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Got {
        reqs: Mutex<Vec<Request>>,
        refused: Mutex<u32>,
    }
    impl Handler for Got {
        fn judge(&self, _: &Request) -> bool {
            true
        }
        fn apply(&self, req: Request) {
            self.reqs.lock().unwrap().push(req);
        }
        fn refused(&self) {
            *self.refused.lock().unwrap() += 1;
        }
    }

    fn post(port: u16, path: &str, token: &str, protocol: Option<&str>, body: &str) -> String {
        let mut c = TcpStream::connect(("127.0.0.1", port)).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let p = protocol.map(|p| format!("X-Kaava-Hook: {p}\r\n")).unwrap_or_default();
        let _ = write!(c, "POST {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nX-Kaava-Token: {token}\r\n{p}X-Kaava-Plugin: 0.1.0\r\nX-Kaava-Pid: 42\r\nContent-Length: {}\r\n\r\n{body}", body.len());
        let mut out = String::new();
        let _ = c.read_to_string(&mut out);
        out
    }

    fn wait(f: impl Fn() -> bool) {
        let end = Instant::now() + Duration::from_secs(3);
        while !f() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn a_good_request_is_answered_and_handed_over_with_its_headers() {
        let got = Arc::new(Got::default());
        let intake = HookIntake::start(None, new_token(), got.clone()).unwrap();
        assert!(post(intake.port(), "/hook/7", intake.token(), Some("1"), "{}").starts_with("HTTP/1.1 200"));
        wait(|| !got.reqs.lock().unwrap().is_empty());
        let r = got.reqs.lock().unwrap()[0].clone();
        assert_eq!((r.session, r.protocol, r.plugin.as_deref(), r.pid, r.cut, r.body.as_slice()), (7, 1, Some("0.1.0"), Some(42), false, &b"{}"[..]));
    }

    /// Must fail: a wrong token gets no answer, and nothing is kept.
    #[test]
    fn a_wrong_token_gets_no_answer_and_nothing_is_kept() {
        let got = Arc::new(Got::default());
        let intake = HookIntake::start(None, new_token(), got.clone()).unwrap();
        assert!(post(intake.port(), "/hook/7", "0123456789abcdef0123456789abcdef", Some("1"), "{}").is_empty());
        wait(|| *got.refused.lock().unwrap() == 1);
        assert!(got.reqs.lock().unwrap().is_empty());
        assert_eq!(*got.refused.lock().unwrap(), 1);
    }

    /// Must fail: a second intake (a later run) refuses the first's token.
    #[test]
    fn the_last_runs_token_is_refused() {
        let got = Arc::new(Got::default());
        let first = HookIntake::start(None, new_token(), got.clone()).unwrap();
        let old = first.token().to_owned();
        drop(first);
        let second = HookIntake::start(None, new_token(), got.clone()).unwrap();
        assert!(post(second.port(), "/hook/7", &old, Some("1"), "{}").is_empty());
        assert!(got.reqs.lock().unwrap().is_empty());
    }

    /// Must fail: no `X-Kaava-Hook`, or a version this build does not read.
    #[test]
    fn a_request_without_the_protocol_header_is_refused() {
        let got = Arc::new(Got::default());
        let intake = HookIntake::start(None, new_token(), got.clone()).unwrap();
        assert!(post(intake.port(), "/hook/7", intake.token(), None, "{}").is_empty());
        assert!(post(intake.port(), "/hook/7", intake.token(), Some("9"), "{}").is_empty());
        assert!(got.reqs.lock().unwrap().is_empty());
    }

    #[test]
    fn an_oversized_body_is_refused() {
        let got = Arc::new(Got::default());
        let intake = HookIntake::start(None, new_token(), got.clone()).unwrap();
        let mut c = TcpStream::connect(("127.0.0.1", intake.port())).unwrap();
        write!(c, "POST /hook/1 HTTP/1.1\r\nX-Kaava-Token: {}\r\nX-Kaava-Hook: 1\r\nContent-Length: {}\r\n\r\n", intake.token(), MAX_BODY + 1).unwrap();
        let mut out = String::new();
        let _ = c.read_to_string(&mut out);
        assert!(out.is_empty());
        assert!(got.reqs.lock().unwrap().is_empty());
    }

    #[test]
    fn a_stuck_connection_ends_at_the_deadline_and_the_next_is_served() {
        let got = Arc::new(Got::default());
        let intake = HookIntake::start(None, new_token(), got.clone()).unwrap();
        let mut stuck = TcpStream::connect(("127.0.0.1", intake.port())).unwrap();
        write!(stuck, "POST /hook/1 HTTP/1.1\r\n").unwrap();
        let t = Instant::now();
        assert!(post(intake.port(), "/hook/2", intake.token(), Some("1"), "{}").starts_with("HTTP/1.1 200"));
        assert!(t.elapsed() < Duration::from_millis(900), "{:?}", t.elapsed());
        drop(stuck);
    }

    /// Must fail with a plain bind: no other socket takes the port, even one asking to share it.
    #[test]
    fn the_port_is_this_runs_alone() {
        let got = Arc::new(Got::default());
        let intake = HookIntake::start(None, new_token(), got.clone()).unwrap();
        let other = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::STREAM, None).unwrap();
        let _ = other.set_reuse_address(true);
        assert!(other.bind(&SocketAddr::from(([127, 0, 0, 1], intake.port())).into()).is_err());
    }

    /// Off: the port stays owned, and a request with the right token is refused unread.
    #[test]
    fn off_keeps_the_port_and_refuses() {
        let got = Arc::new(Got::default());
        let intake = HookIntake::start(None, new_token(), got.clone()).unwrap();
        intake.set_accepting(false);
        assert!(post(intake.port(), "/hook/7", intake.token(), Some("1"), "{}").is_empty());
        assert!(got.reqs.lock().unwrap().is_empty());
        intake.set_accepting(true);
        assert!(post(intake.port(), "/hook/7", intake.token(), Some("1"), "{}").starts_with("HTTP/1.1 200"));
    }

    struct Boom;
    impl Handler for Boom {
        fn judge(&self, req: &Request) -> bool {
            assert!(req.body != b"boom", "a judge's panic");
            true
        }
        fn apply(&self, _: Request) {}
        fn refused(&self) {}
    }

    /// Must fail without the catch: a handler's panic ends the intake's thread, and the next
    /// request is never answered.
    #[test]
    fn a_handlers_panic_never_ends_the_intake() {
        let intake = HookIntake::start(None, new_token(), Arc::new(Boom)).unwrap();
        let _ = post(intake.port(), "/hook/7", intake.token(), Some("1"), "boom");
        assert!(post(intake.port(), "/hook/7", intake.token(), Some("1"), "{}").starts_with("HTTP/1.1 200"));
    }

    #[test]
    fn turned_off_it_stops_listening_and_a_restart_keeps_its_port_and_token() {
        let got = Arc::new(Got::default());
        let intake = HookIntake::start(None, new_token(), got.clone()).unwrap();
        let (port, token) = (intake.port(), intake.token().to_owned());
        drop(intake);
        std::thread::sleep(Duration::from_millis(100));
        assert!(TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], port)), Duration::from_millis(300)).is_err(), "a connect is refused");
        let again = HookIntake::start(Some(port), token.clone(), got.clone()).unwrap();
        assert_eq!((again.port(), again.token()), (port, token.as_str()));
        assert!(post(port, "/hook/3", &token, Some("1"), "{}").starts_with("HTTP/1.1 200"));
    }
}
