//! Starting a session from the phone (`docs/plans/2026-11-27-phone-companion.md`, "Decided
//! 2026-11-27: start from phone"; [`FEATURE_PHONE_START`]). In a file of its own (as `bridge.rs`),
//! so `messages.rs` holds only the variants.
//!
//! **Two actions, nothing more,** and only while the user's desktop setting
//! [`PHONE_START_SETTING`] is `on` (off by default; the bridge's role can't change it):
//! - **New session in a project:** [`StartSession`], by a binder's id and optionally a launch
//!   profile's, from the lists [`crate::ServerMsg::StartOptions`] sent. The PC builds the command
//!   itself: exactly `claude`, as a desktop "New Claude tab" resolves it, in the binder's primary
//!   folder; with `isolated`, `claude --worktree <name>`, the name Kaava's own (`worktree.rs`).
//! - **Resume an ended or crashed Claude session:** [`ResumeSession`], by a session id from the
//!   same lists: exactly `claude --resume <id>` (`resume.rs`), with every check Phase 1's Resume
//!   runs. Never Fork, never Choose, never `--continue`.
//!
//! The phone sends ids and one switch, never a path, a command, an argument or an environment
//! value: [`StartSession`] and [`ResumeSession`] refuse any other field (`deny_unknown_fields`),
//! and the bridge rebuilds each from its typed fields, adding [`PhoneDevice`] from its own device
//! list (never the phone's word). The supervisor takes them from the bridge's role only, at most
//! [`MAX_PHONE_STARTS`] per device per [`PHONE_START_WINDOW_MS`], records each one (`started_from`
//! on the new tab, and a row in `state.db`), and tells every desktop ([`crate::ServerMsg::PhoneStarted`]).
//!
//! **The flow:**
//! - [`crate::ClientMsg::StartOptions`] (a read) → [`crate::ServerMsg::StartOptions`] at once, and
//!   again to that connection whenever the setting changes. Off: `on: false` and empty lists.
//! - `act { based_on: { kind: options, rev }, msg: start_session }` (the phone channel) → the
//!   bridge checks the ids are in the last options it forwarded → `start_session` →
//!   [`crate::ServerMsg::PhoneStarted`] or [`crate::ServerMsg::StartRefused`].
//! - `act { based_on: { kind: state, rev }, msg: resume_session }` likewise, the session's own rev.

use serde::{Deserialize, Serialize};

use crate::SessionId;

/// In [`crate::ServerMsg::Welcome`]'s `features`: the supervisor understands
/// [`crate::ClientMsg::StartOptions`], [`crate::ClientMsg::StartSession`] and
/// [`crate::ClientMsg::ResumeSession`], and sends [`crate::ServerMsg::PhoneStarted`]. Listed only
/// while its state database is open (the setting and the binders live there).
pub const FEATURE_PHONE_START: &str = "phone_start";
/// The desktop's setting "Allow starting sessions from my phone": `on` or `off` (absent: off).
/// Distinct from `phone` (the companion on or off); `set_setting` is refused for the bridge's role.
pub const PHONE_START_SETTING: &str = "phone_start";
/// The most starts (new or resumed) one device may make in [`PHONE_START_WINDOW_MS`].
pub const MAX_PHONE_STARTS: usize = 3;
/// The rate limit's window: 10 minutes.
pub const PHONE_START_WINDOW_MS: u64 = 10 * 60 * 1000;
/// A new tab's size until the desktop shows it (the desktop then resizes it, as any tab).
pub const PHONE_START_COLS: u16 = 120;
pub const PHONE_START_ROWS: u16 = 30;
/// The longest device id and name, in bytes.
pub const MAX_DEVICE_ID: usize = 64;
pub const MAX_DEVICE_NAME: usize = 64;

/// The paired device a start came from, as the bridge's device list names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PhoneDevice {
    /// 1 to [`MAX_DEVICE_ID`] of `A-Z a-z 0-9 - _ .`.
    pub id: String,
    /// The name the user gave it at pairing: 1 to [`MAX_DEVICE_NAME`] bytes, no control character.
    pub name: String,
}

impl PhoneDevice {
    /// Its id and name are of their shape ([`PhoneDevice::id`], [`PhoneDevice::name`]).
    pub fn valid(&self) -> bool {
        let id = !self.id.is_empty() && self.id.len() <= MAX_DEVICE_ID && self.id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'));
        let name = !self.name.trim().is_empty() && self.name.len() <= MAX_DEVICE_NAME && !self.name.chars().any(char::is_control);
        id && name
    }
}

/// [`crate::ClientMsg::StartSession`]: a new Claude session in binder `binder_id`'s primary folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StartSession {
    /// A binder's id, from the last [`crate::ServerMsg::StartOptions`].
    pub binder_id: String,
    /// A launch profile's id from the same list, or [`crate::YOUR_ENVIRONMENT`]; absent: the
    /// project's default, as a desktop "New Claude tab". A profile sets environment variables only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_id: Option<String>,
    /// `claude --worktree <name>` (Kaava's name, `kaava-s<NN>`), in a binder whose folder is in a
    /// git repository ([`StartBinder::isolate`]).
    #[serde(default, skip_serializing_if = "is_false")]
    pub isolated: bool,
    /// Added by the bridge from its device list; whatever the phone put here is replaced. The
    /// supervisor refuses a start without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<PhoneDevice>,
}

/// [`crate::ClientMsg::ResumeSession`]: Phase 1's Resume of an ended or crashed Claude session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResumeSession {
    /// A session from the last [`crate::ServerMsg::StartOptions`]'s `resumable`.
    pub session_id: SessionId,
    /// As [`StartSession::device`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<PhoneDevice>,
}

/// [`crate::ServerMsg::StartOptions`]: what the phone may start, as the PC has it now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartOptions {
    /// The setting is on. Off: the lists are empty, and the phone shows no start button.
    pub on: bool,
    /// The open binders (the sidebar's projects), in their order.
    #[serde(default)]
    pub binders: Vec<StartBinder>,
    /// The launch profiles, by id and name only (never a variable).
    #[serde(default)]
    pub profiles: Vec<StartProfile>,
    /// The ended or crashed Claude sessions the Resume checks pass for now.
    #[serde(default)]
    pub resumable: Vec<StartResumable>,
}

/// One project the phone may start a session in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartBinder {
    pub id: String,
    /// Its name, or its primary folder's name.
    pub name: String,
    /// Its primary folder, where `claude` would start (shown on the confirm sheet).
    pub folder: String,
    /// The folder is in a git repository: "Isolated (its own worktree)" may be offered.
    #[serde(default, skip_serializing_if = "is_false")]
    pub isolate: bool,
}

/// One launch profile, by id and name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartProfile {
    pub id: String,
    pub name: String,
}

/// One session the phone may resume: what would run, and where.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartResumable {
    pub session_id: SessionId,
    /// The conversation: `claude --resume <conversation_id>`.
    pub conversation_id: String,
    /// The folder it resumes in (Phase 1's check: the transcript's, else the link's, else the
    /// tab's own).
    pub folder: String,
}

/// [`crate::SessionInfo::started_from`]: the tab was started (or resumed) from a phone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartedFrom {
    /// The device's name: "Started from phone (`device`)".
    pub device: String,
    /// Unix ms.
    pub at: u64,
}

/// Why a start from the phone did nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartRefusal {
    /// "Allow starting sessions from my phone" is off on the PC (or no state database is open).
    Off,
    /// Not through the bridge, or without a paired device.
    NotAllowed,
    /// No binder of that id.
    UnknownBinder,
    /// No profile of that id.
    UnknownProfile,
    /// The binder's folder is gone.
    FolderMissing,
    /// `isolated`, and the folder can't have a worktree (no repository, a network or synced
    /// folder, a path too long).
    NotIsolated,
    /// [`MAX_PHONE_STARTS`] in the window already: `retry_at` says when the next may go.
    RateLimited,
    /// Not an ended Claude session whose Resume checks pass: `resume` says which check, if one did.
    NotResumable,
    /// It passed every check, and the process didn't start.
    Failed,
}

fn is_false(b: &bool) -> bool {
    !*b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_is_of_its_shape() {
        let d = |id: &str, name: &str| PhoneDevice { id: id.into(), name: name.into() };
        assert!(d("dev-01_a.b", "Pixel 9").valid());
        for bad in [d("", "x"), d("a b", "x"), d("../x", "x"), d(&"a".repeat(65), "x"), d("a", ""), d("a", "  "), d("a", "line\nbreak"), d("a", &"n".repeat(65))] {
            assert!(!bad.valid(), "{bad:?}");
        }
        assert!(d(&"a".repeat(64), &"n".repeat(64)).valid(), "the boundary");
    }

    #[test]
    fn a_start_refuses_any_field_it_does_not_name() {
        for extra in ["cwd", "command", "args", "env", "program", "path", "folder", "flags"] {
            let j = format!(r#"{{"binder_id":"b","{extra}":"x"}}"#);
            assert!(serde_json::from_str::<StartSession>(&j).is_err(), "{extra}");
            let j = format!(r#"{{"session_id":3,"{extra}":"x"}}"#);
            assert!(serde_json::from_str::<ResumeSession>(&j).is_err(), "{extra}");
        }
        assert!(serde_json::from_str::<PhoneDevice>(r#"{"id":"a","name":"b","admin":true}"#).is_err());
        assert_eq!(serde_json::from_str::<StartSession>(r#"{"binder_id":"b"}"#).unwrap(), StartSession { binder_id: "b".into(), profile_id: None, isolated: false, device: None });
    }
}
