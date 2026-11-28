//! The Tailscale Serve check (the plan's §2.4 and Task 7): **read-only**. Kaava never changes the
//! user's Tailscale set-up; when Serve isn't pointed at the bridge, the answer carries the one
//! command for the user to run (`kaava_ipc::serve_command`), shown with Copy.
//!
//! - **Two commands, and only these** ([`Read`]): `tailscale status --json` (is Tailscale
//!   connected, and this PC's `ts.net` name) and `tailscale serve status --json` (what Serve
//!   sends where), both documented as read-only status commands (tailscale.com/kb/1080/cli,
//!   tailscale.com/kb/1242/tailscale-serve). The argv is fixed here; nothing from a client or a
//!   phone reaches it. This is the only file in the bridge that starts a process.
//! - **Run only when asked:** the supervisor asks when Customize → Phone opens and on its Check
//!   again (`ToBridge::ServeCheck`). Never on a timer, never by a phone.
//! - **Bounded:** each command has [`READ_WAIT`]; one that runs longer is killed by its handle.
//!   No window (`CREATE_NO_WINDOW`), no stdin, its stderr dropped, its stdout capped.
//! - **Where `tailscale` is:** `tailscale.exe` on `PATH`, else `%ProgramFiles%\Tailscale\`.
//!   A test names its stand-in with `KAAVA_TAILSCALE`, taken only with `KAAVA_TEST=1`; with
//!   `KAAVA_TEST=1` and none named, Tailscale is "not installed" (a test never runs the real one).
//! - [`decide`] is pure: the two outputs in, the state out, held to fixtures of the documented
//!   shapes (`ipnstate.Status`, `ipn.ServeConfig`).

use std::{collections::BTreeMap, path::PathBuf, process::Stdio, time::Duration};

use kaava_ipc::{ServeFailure, ServeState, serve_command, tailnet_host};
use serde::Deserialize;
use tokio::io::AsyncReadExt;

/// Each command's bound.
pub const READ_WAIT: Duration = Duration::from_secs(5);
/// The most of a command's output read.
pub const MAX_OUTPUT: u64 = 1 << 20;
/// `CREATE_NO_WINDOW`: a console program that must never flash a window.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// The read-only commands, and only these.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Read {
    /// `tailscale status --json`.
    Status,
    /// `tailscale serve status --json`.
    ServeStatus,
}

impl Read {
    pub const ALL: [Read; 2] = [Read::Status, Read::ServeStatus];

    /// Its fixed argv.
    pub fn args(self) -> &'static [&'static str] {
        match self {
            Read::Status => &["status", "--json"],
            Read::ServeStatus => &["serve", "status", "--json"],
        }
    }
}

/// What one command gave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Output {
    /// It exited 0, with this on stdout.
    Ok(Vec<u8>),
    /// It exited with an error.
    Exit,
    /// It ran longer than [`READ_WAIT`] (killed).
    Timeout,
}

/// Where `tailscale` is, or `None`: not installed.
pub fn find() -> Option<PathBuf> {
    if std::env::var_os("KAAVA_TEST").is_some_and(|v| v == "1") {
        return std::env::var_os("KAAVA_TAILSCALE").map(PathBuf::from).filter(|p| p.is_file());
    }
    let on_path = std::env::var_os("PATH").into_iter().flat_map(|p| std::env::split_paths(&p).collect::<Vec<_>>()).map(|d| d.join("tailscale.exe"));
    let program_files = std::env::var_os("ProgramFiles").map(|d| PathBuf::from(d).join("Tailscale").join("tailscale.exe"));
    on_path.chain(program_files).find(|p| p.is_file())
}

/// Runs one read-only command, bounded.
pub async fn run(exe: &std::path::Path, read: Read) -> Output {
    let mut c = tokio::process::Command::new(exe);
    c.args(read.args()).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
    #[cfg(windows)]
    c.creation_flags(CREATE_NO_WINDOW);
    let Ok(mut child) = c.spawn() else { return Output::Exit };
    let Some(stdout) = child.stdout.take() else { return Output::Exit };
    let work = async {
        let mut out = Vec::new();
        let _ = stdout.take(MAX_OUTPUT).read_to_end(&mut out).await;
        let status = child.wait().await;
        (status, out)
    };
    match tokio::time::timeout(READ_WAIT, work).await {
        Ok((Ok(s), out)) if s.success() => Output::Ok(out),
        Ok(_) => Output::Exit,
        // The child is dropped with the future: killed by its handle (kill_on_drop).
        Err(_) => Output::Timeout,
    }
}

// ---- The documented shapes, only the fields read (ipnstate.Status, ipn.ServeConfig) ----

#[derive(Deserialize, Default)]
#[serde(rename_all = "PascalCase")]
struct Status {
    #[serde(default)]
    backend_state: String,
    #[serde(default, rename = "Self")]
    me: Option<Peer>,
    #[serde(default)]
    cert_domains: Option<Vec<String>>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "PascalCase")]
struct Peer {
    #[serde(default, rename = "DNSName")]
    dns_name: String,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "PascalCase")]
struct ServeConfig {
    #[serde(default, rename = "TCP")]
    tcp: Option<BTreeMap<String, TcpHandler>>,
    #[serde(default)]
    web: Option<BTreeMap<String, WebServer>>,
    #[serde(default)]
    foreground: Option<BTreeMap<String, ServeConfig>>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "PascalCase")]
struct TcpHandler {
    #[serde(default, rename = "HTTPS")]
    https: bool,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "PascalCase")]
struct WebServer {
    #[serde(default)]
    handlers: Option<BTreeMap<String, Handler>>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "PascalCase")]
struct Handler {
    #[serde(default)]
    proxy: String,
    #[serde(default)]
    path: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    redirect: String,
}

/// Whether a Serve proxy target is the bridge: `http://127.0.0.1:<port>` (what `serve --bg <port>`
/// stores) or `http://localhost:<port>`, with nothing after but `/`.
fn is_bridge(proxy: &str, port: u16) -> bool {
    let Some(rest) = proxy.strip_prefix("http://") else { return false };
    let rest = rest.strip_suffix('/').unwrap_or(rest);
    let Some((host, p)) = rest.rsplit_once(':') else { return false };
    (host == "127.0.0.1" || host.eq_ignore_ascii_case("localhost")) && p.parse::<u16>() == Ok(port) && p.bytes().all(|b| b.is_ascii_digit())
}

/// What Serve sends to `https://<host>/`, in words, from one config.
fn root_of(cfg: &ServeConfig, host: &str) -> Option<String> {
    let https = cfg.tcp.as_ref().and_then(|t| t.get("443")).is_some_and(|h| h.https);
    let web = cfg.web.as_ref()?.iter().find(|(k, _)| k.eq_ignore_ascii_case(&format!("{host}:443")))?.1;
    let h = web.handlers.as_ref()?.get("/")?;
    if !https {
        return None;
    }
    Some(if !h.proxy.is_empty() {
        h.proxy.clone()
    } else if !h.path.is_empty() {
        format!("files in {}", h.path)
    } else if !h.redirect.is_empty() {
        format!("a redirect to {}", h.redirect)
    } else if !h.text.is_empty() {
        "a line of text".into()
    } else {
        "something else".into()
    })
}

/// The state, from `tailscale status --json`'s output and then (only if Tailscale is connected
/// with a `ts.net` name) `tailscale serve status --json`'s. `serve` is asked for lazily: `None`
/// is never run. Also the PC's `ts.net` name, when it has one.
pub fn decide(status: Output, serve: impl FnOnce() -> Output, port: u16) -> (ServeState, Option<String>) {
    let status: Status = match status {
        Output::Timeout => return (ServeState::Failed { reason: ServeFailure::Timeout }, None),
        // Installed, but its service didn't answer ("failed to connect to local tailscaled").
        Output::Exit => return (ServeState::NotRunning { backend: None }, None),
        Output::Ok(out) => match serde_json::from_slice(&out) {
            Ok(s) => s,
            Err(_) => return (ServeState::Failed { reason: ServeFailure::Unreadable }, None),
        },
    };
    if status.backend_state != "Running" {
        let b = status.backend_state;
        return (ServeState::NotRunning { backend: (!b.is_empty() && b.len() <= 32 && b.bytes().all(|c| c.is_ascii_alphanumeric())).then_some(b) }, None);
    }
    let name = status.me.map(|m| m.dns_name).unwrap_or_default();
    let Some(host) = tailnet_host(&name) else {
        let shown = name.trim_end_matches('.');
        let shown = (!shown.is_empty() && shown.len() <= 253 && shown.bytes().all(|b| b.is_ascii_graphic())).then(|| shown.to_owned());
        return (ServeState::NoName { name: shown }, None);
    };
    let https = status.cert_domains.unwrap_or_default().iter().any(|d| d.eq_ignore_ascii_case(&host));
    let cfg: ServeConfig = match serve() {
        Output::Timeout => return (ServeState::Failed { reason: ServeFailure::Timeout }, Some(host)),
        Output::Exit => return (ServeState::Failed { reason: ServeFailure::Exit }, Some(host)),
        // `null` (no config at all), `{}` and nothing at all are the same: nothing served.
        Output::Ok(out) if out.iter().all(u8::is_ascii_whitespace) => ServeConfig::default(),
        Output::Ok(out) => match serde_json::from_slice::<Option<ServeConfig>>(&out) {
            Ok(c) => c.unwrap_or_default(),
            Err(_) => return (ServeState::Failed { reason: ServeFailure::Unreadable }, Some(host)),
        },
    };
    let background = root_of(&cfg, &host);
    let foreground = cfg.foreground.iter().flat_map(|f| f.values()).find_map(|c| root_of(c, &host).filter(|p| is_bridge(p, port)));
    let url = format!("https://{host}");
    if background.as_deref().is_some_and(|p| is_bridge(p, port)) {
        return (ServeState::Ready { url, foreground: false }, Some(host));
    }
    if foreground.is_some() {
        return (ServeState::Ready { url, foreground: true }, Some(host));
    }
    (ServeState::NotSetUp { host: host.clone(), command: serve_command(port), serving: background, https }, Some(host))
}

/// The whole check, read-only: the state and the PC's `ts.net` name.
pub async fn check(exe: Option<PathBuf>, port: u16) -> (ServeState, Option<String>) {
    let Some(exe) = exe else { return (ServeState::NotInstalled, None) };
    let status = run(&exe, Read::Status).await;
    // `decide` asks for Serve's config only when it needs it; it is read first here (async), and
    // only when the status says it will be needed.
    let needs_serve = match &status {
        Output::Ok(out) => serde_json::from_slice::<Status>(out).is_ok_and(|s| s.backend_state == "Running" && s.me.is_some_and(|m| tailnet_host(&m.dns_name).is_some())),
        _ => false,
    };
    let serve = if needs_serve { Some(run(&exe, Read::ServeStatus).await) } else { None };
    decide(status, move || serve.unwrap_or(Output::Exit), port)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIX: &str = include_str!("../fixtures/tailscale.json");

    fn fixture(name: &str) -> Output {
        let f: serde_json::Value = serde_json::from_str(FIX).unwrap();
        let v = &f[name];
        assert!(!v.is_null() || name.ends_with("null"), "no fixture {name}");
        Output::Ok(serde_json::to_vec(v).unwrap())
    }

    const PORT: u16 = 41_234;

    fn d(status: &str, serve: &str) -> ServeState {
        decide(fixture(status), || fixture(serve), PORT).0
    }

    #[test]
    fn the_argv_is_read_only_and_fixed() {
        assert_eq!(Read::Status.args(), ["status", "--json"]);
        assert_eq!(Read::ServeStatus.args(), ["serve", "status", "--json"]);
    }

    #[test]
    fn ready_only_when_serve_sends_https_root_to_this_port() {
        assert_eq!(d("status_running", "serve_ready"), ServeState::Ready { url: "https://pc.example-tailnet.ts.net".into(), foreground: false });
        assert_eq!(decide(fixture("status_running"), || fixture("serve_ready"), PORT).1.as_deref(), Some("pc.example-tailnet.ts.net"));
        assert_eq!(d("status_running", "serve_ready_localhost"), ServeState::Ready { url: "https://pc.example-tailnet.ts.net".into(), foreground: false });
        assert_eq!(d("status_running", "serve_foreground"), ServeState::Ready { url: "https://pc.example-tailnet.ts.net".into(), foreground: true });
        // The boundary: one port off is not Kaava's.
        let other = ServeState::NotSetUp { host: "pc.example-tailnet.ts.net".into(), command: "tailscale serve --bg 41234".into(), serving: Some("http://127.0.0.1:41235".into()), https: true };
        assert_eq!(d("status_running", "serve_other_port"), other);
        // A path, not the root; another host's root; no HTTPS on 443; another port than 443.
        for serve in ["serve_subpath", "serve_other_host", "serve_no_tcp", "serve_8443"] {
            assert!(matches!(d("status_running", serve), ServeState::NotSetUp { serving: None, .. }), "{serve}");
        }
    }

    #[test]
    fn nothing_served_is_not_set_up_with_the_command() {
        for serve in ["serve_null", "serve_empty"] {
            assert_eq!(d("status_running", serve), ServeState::NotSetUp { host: "pc.example-tailnet.ts.net".into(), command: "tailscale serve --bg 41234".into(), serving: None, https: true }, "{serve}");
        }
        assert_eq!(decide(fixture("status_running"), || Output::Ok(b"\r\n".to_vec()), PORT).0, d("status_running", "serve_empty"));
        assert!(matches!(d("status_no_certs", "serve_empty"), ServeState::NotSetUp { https: false, .. }));
    }

    #[test]
    fn not_connected_no_name_or_unreadable() {
        assert_eq!(d("status_needs_login", "serve_ready"), ServeState::NotRunning { backend: Some("NeedsLogin".into()) });
        assert_eq!(d("status_stopped", "serve_ready"), ServeState::NotRunning { backend: Some("Stopped".into()) });
        assert_eq!(decide(Output::Exit, || panic!("serve read without a status"), PORT).0, ServeState::NotRunning { backend: None });
        assert_eq!(d("status_no_magicdns", "serve_ready"), ServeState::NoName { name: Some("pc".into()) });
        // A name that only looks like a tailnet's is no name.
        assert_eq!(d("status_not_ts_net", "serve_ready"), ServeState::NoName { name: Some("pc.example-tailnet.ts.net.evil.example".into()) });
        assert_eq!(decide(Output::Ok(b"not json".to_vec()), || panic!(), PORT).0, ServeState::Failed { reason: ServeFailure::Unreadable });
        assert_eq!(decide(Output::Timeout, || panic!(), PORT).0, ServeState::Failed { reason: ServeFailure::Timeout });
        assert_eq!(decide(fixture("status_running"), || Output::Timeout, PORT).0, ServeState::Failed { reason: ServeFailure::Timeout });
        assert_eq!(decide(fixture("status_running"), || Output::Exit, PORT).0, ServeState::Failed { reason: ServeFailure::Exit });
        assert_eq!(decide(fixture("status_running"), || Output::Ok(b"[1]".to_vec()), PORT).0, ServeState::Failed { reason: ServeFailure::Unreadable });
    }

    #[test]
    fn a_proxy_target_is_the_bridge_only_exactly() {
        for ok in ["http://127.0.0.1:41234", "http://127.0.0.1:41234/", "http://localhost:41234"] {
            assert!(is_bridge(ok, PORT), "{ok}");
        }
        for bad in ["http://127.0.0.1:41235", "https://127.0.0.1:41234", "http://127.0.0.2:41234", "http://127.0.0.1:41234/x", "http://127.0.0.1:+41234", "http://evil.example:41234", "tcp://127.0.0.1:41234", ""] {
            assert!(!is_bridge(bad, PORT), "{bad}");
        }
    }
}
