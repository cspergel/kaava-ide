//! The Tailscale transport's check (`docs/plans/2026-11-27-phone-companion.md`, §2.4, CP6, Task 7;
//! [`FEATURE_PHONE_SERVE`]): is Tailscale on this PC, and does `tailscale serve` send
//! `https://<pc>.<tailnet>.ts.net/` to the bridge's loopback port?
//!
//! - **The desktop asks** ([`crate::ClientMsg::PhoneServe`]) when Customize → Phone opens and on
//!   its Check again, never on a timer. The supervisor asks the running bridge over its pipe
//!   ([`crate::ToBridge::ServeCheck`]), which runs two read-only commands, `tailscale status --json`
//!   and `tailscale serve status --json` (`kaava-bridge/src/tailscale.rs`), and answers
//!   ([`crate::FromBridge::Serve`]). The supervisor passes it on ([`crate::ServerMsg::PhoneServe`]).
//! - **Kaava never changes Tailscale.** When Serve isn't set up, the answer carries the one
//!   command for the user to run ([`serve_command`]), shown with Copy.
//! - **The bridge's role may not ask** (`bridge::rule`): a phone learns nothing of the PC's
//!   Tailscale set-up from it.

use serde::{Deserialize, Serialize};

/// In [`crate::ServerMsg::Welcome`]'s `features` (with [`crate::FEATURE_PHONE_PAIR`]): the
/// supervisor answers [`crate::ClientMsg::PhoneServe`].
pub const FEATURE_PHONE_SERVE: &str = "phone_serve";

/// Where the user gets Tailscale (shown, never fetched).
pub const TAILSCALE_DOWNLOAD: &str = "https://tailscale.com/download";

/// The one command that points Tailscale Serve's `https://<pc>.<tailnet>.ts.net/` at the bridge's
/// loopback port, in the background (Tailscale's docs: "Expose an HTTP server running at
/// 127.0.0.1:3000 in the background: `tailscale serve --bg 3000`"). The user runs it; Kaava never
/// does.
pub fn serve_command(port: u16) -> String {
    format!("tailscale serve --bg {port}")
}

/// Why a check couldn't be read. Strict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServeFailure {
    /// A command didn't finish in its time.
    Timeout,
    /// `tailscale serve status --json` exited with an error.
    Exit,
    /// A command printed something that isn't the documented JSON.
    Unreadable,
}

/// What the check found. Strict: the desktop says each in words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ServeState {
    /// Phone is off: no bridge runs, nothing was checked.
    Off,
    /// No `tailscale.exe` on this PC.
    NotInstalled,
    /// Tailscale is installed but not connected: `backend` is its `BackendState` (`NeedsLogin`,
    /// `Stopped`, …), or none when its service didn't answer at all.
    NotRunning {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        backend: Option<String>,
    },
    /// Connected, but this PC has no `ts.net` name (MagicDNS off): `name`, the one it has, if any.
    NoName {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
    /// Serve doesn't send `https://<host>/` to the bridge. `command` is the one to run;
    /// `serving`, what Serve sends there now, if anything; `https`, whether the tailnet already
    /// gives this PC certificates (if not, Tailscale's own command asks to turn them on).
    NotSetUp {
        host: String,
        command: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        serving: Option<String>,
        https: bool,
    },
    /// Ready: the phone opens `url`. `foreground`: Serve was started without `--bg`, so it lasts
    /// only while that command runs.
    Ready { url: String, foreground: bool },
    /// The check couldn't be read.
    Failed { reason: ServeFailure },
}

/// A `ts.net` name a phone may load the app from: lowercase DNS labels (`a-z`, `0-9`, `-`, not
/// at either end), ending in `.ts.net`, with at least two labels before it (the PC and the
/// tailnet), at most 253 bytes. `None` if `name` (a trailing dot allowed, case ignored) isn't one.
pub fn tailnet_host(name: &str) -> Option<String> {
    let n = name.strip_suffix('.').unwrap_or(name).to_ascii_lowercase();
    if n.len() > 253 || !n.ends_with(".ts.net") {
        return None;
    }
    let labels: Vec<&str> = n.split('.').collect();
    let ok = labels.len() >= 4
        && labels.iter().all(|l| !l.is_empty() && l.len() <= 63 && !l.starts_with('-') && !l.ends_with('-') && l.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'));
    ok.then_some(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_is_the_documented_one() {
        assert_eq!(serve_command(41234), "tailscale serve --bg 41234");
    }

    #[test]
    fn only_a_pcs_own_ts_net_name_is_a_tailnet_host() {
        assert_eq!(tailnet_host("pc.example-tailnet.ts.net.").as_deref(), Some("pc.example-tailnet.ts.net"));
        assert_eq!(tailnet_host("PC.Example-Tailnet.TS.NET").as_deref(), Some("pc.example-tailnet.ts.net"));
        assert_eq!(tailnet_host("a.b.ts.net").as_deref(), Some("a.b.ts.net"));
        for bad in ["ts.net", "b.ts.net", "pc.example.ts.net.evil.com", "pc.example-tailnet.ts.network", "pc.example.tailscale.net", "pc..ts.net", "-pc.t.ts.net", "pc.t-.ts.net", "p_c.t.ts.net", "pc.t.ts.net:443", "", "pc.t.ts.net/x"] {
            assert_eq!(tailnet_host(bad), None, "{bad:?}");
        }
        assert!(tailnet_host(&format!("{}.t.ts.net", "a".repeat(63))).is_some());
        assert!(tailnet_host(&format!("{}.t.ts.net", "a".repeat(64))).is_none());
    }
}
