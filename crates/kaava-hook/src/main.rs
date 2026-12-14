//! `kaava-hook`: the Kaava events plugin's forwarder (M8 spike). Claude Code runs it as an
//! exec-form command hook with the event's JSON on stdin.
//!
//! - **Outside Kaava** (no `KAAVA_HOOK_PORT`, `KAAVA_HOOK_TOKEN` and `KAAVA_SESSION_ID` in its
//!   environment, which the supervisor sets in each tab): it exits 0 at once, reading nothing,
//!   saying nothing. A Claude session outside Kaava pays one process start per event, no more.
//! - **In a Kaava tab:** it reads stdin (at most [`MAX_BODY`] bytes; more is not sent), posts it
//!   to `127.0.0.1:<port>/hook/<session>` with the token, waits for the answer at most
//!   [`TIMEOUT`], and prints the answer's body (empty: no decision) for Claude Code to read.
//! - **Always exits 0** with nothing on stderr: a supervisor that is gone or slow never blocks or
//!   marks a hook as failed. It writes nothing to disk.
use std::{
    io::{Read, Write},
    net::{SocketAddr, TcpStream},
    time::Duration,
};

const MAX_BODY: usize = 256 * 1024;
/// A live intake on loopback accepts in well under a millisecond; a port nobody listens on is
/// refused only after about 2 s on Windows (measured, M8 spike), so this is the most a hook can
/// cost when the supervisor is gone.
const CONNECT: Duration = Duration::from_millis(250);
const TIMEOUT: Duration = Duration::from_millis(1500);

fn main() {
    let (Some(port), Some(token), Some(session)) = (var("KAAVA_HOOK_PORT"), var("KAAVA_HOOK_TOKEN"), var("KAAVA_SESSION_ID")) else { return };
    let (Ok(port), Ok(session)) = (port.parse::<u16>(), session.parse::<u32>()) else { return };
    if token.is_empty() || !token.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return;
    }
    let mut body = Vec::new();
    if std::io::stdin().take(MAX_BODY as u64 + 1).read_to_end(&mut body).is_err() || body.len() > MAX_BODY {
        return;
    }
    if let Some(answer) = post(port, session, &token, &body) {
        let _ = std::io::stdout().write_all(&answer);
    }
}

fn var(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

/// The answer's body, if the intake answered `200`.
fn post(port: u16, session: u32, token: &str, body: &[u8]) -> Option<Vec<u8>> {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let mut c = TcpStream::connect_timeout(&addr, CONNECT).ok()?;
    c.set_read_timeout(Some(TIMEOUT)).ok()?;
    c.set_write_timeout(Some(TIMEOUT)).ok()?;
    let head = format!("POST /hook/{session} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nX-Kaava-Token: {token}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
    c.write_all(head.as_bytes()).ok()?;
    c.write_all(body).ok()?;
    let mut out = Vec::new();
    c.take(MAX_BODY as u64).read_to_end(&mut out).ok()?;
    let text = std::str::from_utf8(&out).ok()?;
    if !text.starts_with("HTTP/1.1 200") {
        return None;
    }
    let at = text.find("\r\n\r\n")? + 4;
    Some(out[at..].to_vec())
}
