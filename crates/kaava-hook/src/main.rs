//! `kaava-hook`: the Kaava events plugin's forwarder (M8, kaava-native `docs/M8-signal.md`).
//! Claude Code runs it as an exec-form command hook with the event's JSON on stdin.
//!
//! - **Outside Kaava** (no `KAAVA_HOOK_PORT`, `KAAVA_HOOK_TOKEN` and `KAAVA_SESSION_ID` in its
//!   environment, which the supervisor sets in each tab): it exits 0 at once, reading nothing,
//!   saying nothing. A Claude session outside Kaava pays one process start per event, no more.
//! - **In a Kaava tab:** it reads stdin, posts the first [`MAX_BODY`] bytes to
//!   `127.0.0.1:<port>/hook/<session>` with the token (a larger input is cut and marked
//!   `X-Kaava-Cut: 1`; up to [`DRAIN`] more is read and dropped so Claude's write never breaks),
//!   and waits for the answer's status line at most [`TIMEOUT`]. It never prints what it got
//!   back: a program that took the port would otherwise speak to Claude Code through it (M8's
//!   review; M10's answers will come with a proof of the supervisor).
//! - **It can never fail a hook:** every path, a panic included, exits 0 with nothing on stderr.
//!   It writes nothing to disk.
use std::{
    io::{Read, Write},
    net::{SocketAddr, TcpStream},
    time::Duration,
};

/// The forwarder's and the plugin's version (`plugin.json` says the same; a test checks).
pub const VERSION: &str = "0.1.1";
/// The forwarder-to-intake protocol's version (`X-Kaava-Hook`).
const PROTOCOL: u8 = 1;
const MAX_BODY: usize = 256 * 1024;
/// What is read and dropped past [`MAX_BODY`], so a large write to stdin does not break.
const DRAIN: u64 = 8 * 1024 * 1024;
/// A live intake on loopback accepts in well under a millisecond; a port nobody listens on is
/// refused only after about 2 s on Windows (measured, M8 spike), so this is the most a hook can
/// cost when the supervisor is gone.
const CONNECT: Duration = Duration::from_millis(250);
const TIMEOUT: Duration = Duration::from_millis(1500);

fn main() {
    // Silent: a panic prints nothing, and the process still exits 0.
    std::panic::set_hook(Box::new(|_| {}));
    let _ = std::panic::catch_unwind(run);
    std::process::exit(0);
}

fn run() {
    let Some(tab) = Tab::from_env(|k| std::env::var(k).ok()) else { return };
    if std::env::var_os("KAAVA_HOOK_TEST_PANIC").is_some() {
        panic!("a test's panic");
    }
    let mut body = Vec::new();
    let stdin = std::io::stdin();
    let mut input = stdin.lock();
    if input.by_ref().take(MAX_BODY as u64).read_to_end(&mut body).is_err() {
        return;
    }
    // More than fits: read (and drop) up to DRAIN more so Claude's pipe is not broken mid-write.
    let mut one = [0u8; 1];
    let cut = matches!(input.read(&mut one), Ok(1));
    if cut {
        let _ = std::io::copy(&mut input.by_ref().take(DRAIN), &mut std::io::sink());
    }
    // The answer is never printed (see the module docs): the status is all that is read.
    let _ = post(&tab, &body, cut);
}

/// What the tab's environment says: where the intake is and who this is.
#[derive(Debug, PartialEq, Eq)]
struct Tab {
    port: u16,
    session: u32,
    token: String,
}

impl Tab {
    /// `None` outside Kaava, or when any variable does not parse. A token is hex only: anything
    /// else (a newline, a colon) could add a header, so it is never sent.
    fn from_env(var: impl Fn(&str) -> Option<String>) -> Option<Tab> {
        let port = var("KAAVA_HOOK_PORT")?.parse::<u16>().ok().filter(|&p| p != 0)?;
        let session = var("KAAVA_SESSION_ID")?.parse::<u32>().ok()?;
        let token = var("KAAVA_HOOK_TOKEN")?;
        if token.is_empty() || token.len() > 128 || !token.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return None;
        }
        Some(Tab { port, session, token })
    }
}

fn head(tab: &Tab, len: usize, cut: bool) -> String {
    let pid = std::process::id();
    let cut = if cut { "X-Kaava-Cut: 1\r\n" } else { "" };
    format!(
        "POST /hook/{} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nX-Kaava-Token: {}\r\nX-Kaava-Hook: {PROTOCOL}\r\nX-Kaava-Plugin: {VERSION}\r\nX-Kaava-Pid: {pid}\r\n{cut}Content-Length: {len}\r\nConnection: close\r\n\r\n",
        tab.session, tab.token
    )
}

/// Whether the intake answered `200` (its status line only; nothing else is read).
fn post(tab: &Tab, body: &[u8], cut: bool) -> Option<bool> {
    let addr = SocketAddr::from(([127, 0, 0, 1], tab.port));
    let mut c = TcpStream::connect_timeout(&addr, CONNECT).ok()?;
    c.set_read_timeout(Some(TIMEOUT)).ok()?;
    c.set_write_timeout(Some(TIMEOUT)).ok()?;
    c.write_all(head(tab, body.len(), cut).as_bytes()).ok()?;
    c.write_all(body).ok()?;
    let mut status = [0u8; 12];
    c.read_exact(&mut status).ok()?;
    Some(&status == b"HTTP/1.1 200")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |k| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| (*v).to_owned())
    }

    #[test]
    fn a_token_with_a_newline_or_a_colon_is_never_sent() {
        let good = [("KAAVA_HOOK_PORT", "4000"), ("KAAVA_SESSION_ID", "3"), ("KAAVA_HOOK_TOKEN", "ab12")];
        assert_eq!(Tab::from_env(env(&good)), Some(Tab { port: 4000, session: 3, token: "ab12".into() }));
        for bad in ["ab\r\nX-Evil: 1", "ab:cd", "", "ab cd"] {
            let pairs = [("KAAVA_HOOK_PORT", "4000"), ("KAAVA_SESSION_ID", "3"), ("KAAVA_HOOK_TOKEN", bad)];
            assert_eq!(Tab::from_env(env(&pairs)), None, "{bad:?}");
        }
        for (k, v) in [("KAAVA_HOOK_PORT", "0"), ("KAAVA_HOOK_PORT", "x"), ("KAAVA_SESSION_ID", "-1")] {
            let mut pairs = good.to_vec();
            pairs.retain(|(n, _)| *n != k);
            pairs.push((k, v));
            assert_eq!(Tab::from_env(env(&pairs)), None, "{k}={v}");
        }
    }

    #[test]
    fn the_head_carries_the_protocol_the_version_the_pid_and_the_cut() {
        let t = Tab { port: 1, session: 9, token: "aa".into() };
        let h = head(&t, 5, true);
        for want in ["POST /hook/9 ", "X-Kaava-Token: aa\r\n", "X-Kaava-Hook: 1\r\n", &format!("X-Kaava-Plugin: {VERSION}\r\n"), "X-Kaava-Pid: ", "X-Kaava-Cut: 1\r\n", "Content-Length: 5\r\n"] {
            assert!(h.contains(want), "{want:?} in {h:?}");
        }
        assert!(!head(&t, 5, false).contains("Cut"));
    }
}
