//! The hook intake (M8 spike, `kaava-native/docs/M8-signal.md`): Claude Code hook events from the
//! Kaava events plugin's forwarder (`kaava-hook`), taken on loopback.
//!
//! - **Where:** one listener on `127.0.0.1`, a port the OS picks, made at the first session spawned
//!   while it is on. It is on only when `KAAVA_HOOKS=1` is in the supervisor's environment (the
//!   spike's switch; M8 proper makes it a setting).
//! - **Who:** each request carries this run's token (`X-Kaava-Token`, random per run, never stored)
//!   and names its tab in the path (`POST /hook/<session id>`): the forwarder reads both from the
//!   tab's environment (`KAAVA_HOOK_TOKEN`, `KAAVA_SESSION_ID`), which the supervisor sets at the
//!   spawn ([`HookIntake::env_for`]). A wrong token or a bad request is closed with nothing said.
//! - **What:** the headers at most [`MAX_HEAD`] bytes, the body at most [`MAX_BODY`]; a read that
//!   stalls ends after [`READ_TIMEOUT`]. The JSON is parsed in memory and only the names and ids
//!   of [`kaava_ipc::HookSignal`] go on; the rest (tool input, messages, reports) is dropped with
//!   the buffer. Nothing is written to disk.
//! - **Answer:** `200` with an empty body, which Claude Code reads as "no decision" (M10 answers
//!   permissions here).
//! - **Cost:** one thread blocked in `accept` while idle; no timer.
use std::{
    ffi::OsString,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    sync::Arc,
    time::Duration,
};

use kaava_ipc::{HookSignal, SessionId};

pub const MAX_HEAD: usize = 8 * 1024;
pub const MAX_BODY: usize = 256 * 1024;
pub const READ_TIMEOUT: Duration = Duration::from_secs(2);

/// Told each event: the tab that posted it, and what it was.
pub type OnHook = Arc<dyn Fn(SessionId, HookSignal) + Send + Sync>;

pub struct HookIntake {
    port: u16,
    token: String,
}

impl HookIntake {
    /// Whether the switch is on (the spike's: `KAAVA_HOOKS=1`).
    pub fn wanted() -> bool {
        std::env::var_os("KAAVA_HOOKS").is_some_and(|v| v == "1")
    }

    /// Listens on loopback and hands each accepted event to `on_hook`, on its own thread.
    pub fn start(on_hook: OnHook) -> std::io::Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let port = listener.local_addr()?.port();
        let token = new_token();
        let expect = token.clone();
        std::thread::Builder::new().name("hook-intake".into()).spawn(move || {
            for conn in listener.incoming() {
                let Ok(conn) = conn else { continue };
                if let Some((id, sig)) = serve(conn, &expect) {
                    on_hook(id, sig);
                }
            }
        })?;
        Ok(Self { port, token })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// The variables a tab's environment gets so the forwarder can reach this intake as tab `id`.
    pub fn env_for(&self, id: SessionId) -> [(OsString, OsString); 3] {
        [
            ("KAAVA_SESSION_ID".into(), id.to_string().into()),
            ("KAAVA_HOOK_PORT".into(), self.port.to_string().into()),
            ("KAAVA_HOOK_TOKEN".into(), self.token.clone().into()),
        ]
    }
}

/// 128 random bits as hex (a v4 UUID: the OS's generator), as the server's own token is made.
fn new_token() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

/// One request: answered `200` and parsed if it is a good one.
fn serve(mut conn: TcpStream, token: &str) -> Option<(SessionId, HookSignal)> {
    conn.set_read_timeout(Some(READ_TIMEOUT)).ok()?;
    let (id, body) = read_request(&mut conn, token)?;
    let _ = conn.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    Some((id, parse(&body)?))
}

/// The request's tab and body, if its method, path, token and sizes are right.
fn read_request(conn: &mut TcpStream, token: &str) -> Option<(SessionId, Vec<u8>)> {
    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 4096];
    let head_end = loop {
        if let Some(i) = find(&buf, b"\r\n\r\n") {
            break i;
        }
        if buf.len() > MAX_HEAD {
            return None;
        }
        let n = conn.read(&mut chunk).ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
    };
    let head = std::str::from_utf8(&buf[..head_end]).ok()?;
    let mut lines = head.split("\r\n");
    let mut first = lines.next()?.split(' ');
    let (method, path) = (first.next()?, first.next()?);
    let id: SessionId = path.strip_prefix("/hook/")?.parse().ok()?;
    if method != "POST" {
        return None;
    }
    let (mut len, mut ok) = (None, false);
    for l in lines {
        let Some((k, v)) = l.split_once(':') else { continue };
        let (k, v) = (k.trim(), v.trim());
        if k.eq_ignore_ascii_case("content-length") {
            len = v.parse::<usize>().ok();
        } else if k.eq_ignore_ascii_case("x-kaava-token") {
            ok = constant_eq(v.as_bytes(), token.as_bytes());
        }
    }
    let len = len.filter(|&n| n <= MAX_BODY)?;
    if !ok {
        return None;
    }
    let mut body = buf[head_end + 4..].to_vec();
    while body.len() < len {
        let n = conn.read(&mut chunk).ok()?;
        if n == 0 {
            return None;
        }
        body.extend_from_slice(&chunk[..n]);
    }
    body.truncate(len);
    Some((id, body))
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

fn constant_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// The names and ids of a hook's JSON input; `None` if it is not one.
pub fn parse(body: &[u8]) -> Option<HookSignal> {
    let v: serde_json::Value = serde_json::from_slice(body).ok()?;
    let s = |k: &str| v.get(k).and_then(|x| x.as_str()).map(|x| x.chars().filter(|c| !c.is_control()).take(120).collect::<String>()).filter(|x| !x.is_empty());
    Some(HookSignal {
        event: s("hook_event_name")?,
        claude_session: s("session_id"),
        agent_id: s("agent_id"),
        agent_type: s("agent_type"),
        notification_type: s("notification_type"),
        tool_name: s("tool_name"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn post(port: u16, path: &str, token: &str, body: &str) -> String {
        let mut c = TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(c, "POST {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nX-Kaava-Token: {token}\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        let mut out = String::new();
        let _ = c.read_to_string(&mut out);
        out
    }

    #[test]
    fn only_names_and_ids_pass_and_a_wrong_token_is_refused() {
        let got: Arc<Mutex<Vec<(SessionId, HookSignal)>>> = Arc::default();
        let g = Arc::clone(&got);
        let intake = HookIntake::start(Arc::new(move |id, s| g.lock().unwrap().push((id, s)))).unwrap();
        let body = r#"{"session_id":"abc","hook_event_name":"PermissionRequest","tool_name":"Bash","tool_input":{"command":"rm -rf secret"}}"#;
        assert!(post(intake.port(), "/hook/7", "wrong", body).is_empty(), "a wrong token gets no answer");
        assert!(post(intake.port(), "/hook/7", &intake.token, body).starts_with("HTTP/1.1 200"));
        std::thread::sleep(Duration::from_millis(100));
        let got = got.lock().unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].0, 7);
        assert_eq!(got[0].1, HookSignal { event: "PermissionRequest".into(), claude_session: Some("abc".into()), tool_name: Some("Bash".into()), ..Default::default() });
        assert!(!format!("{:?}", got[0].1).contains("rm -rf"), "no tool input passes");
    }

    #[test]
    fn an_oversized_body_is_refused() {
        let got: Arc<Mutex<usize>> = Arc::default();
        let g = Arc::clone(&got);
        let intake = HookIntake::start(Arc::new(move |_, _| *g.lock().unwrap() += 1)).unwrap();
        let mut c = TcpStream::connect(("127.0.0.1", intake.port())).unwrap();
        write!(c, "POST /hook/1 HTTP/1.1\r\nX-Kaava-Token: {}\r\nContent-Length: {}\r\n\r\n", intake.token, MAX_BODY + 1).unwrap();
        let mut out = String::new();
        let _ = c.read_to_string(&mut out);
        assert!(out.is_empty());
        assert_eq!(*got.lock().unwrap(), 0);
    }

    /// The spike's memory probe (`--ignored --nocapture`): its pid, 4 s idle, then the intake
    /// started and 4 s more, for an outside sampler of its private bytes.
    #[test]
    #[ignore]
    fn memory_probe() {
        println!("probe pid {}", std::process::id());
        std::thread::sleep(Duration::from_secs(4));
        let intake = HookIntake::start(Arc::new(|_, _| {})).unwrap();
        println!("probe started {}", intake.port());
        std::thread::sleep(Duration::from_secs(4));
    }
}
