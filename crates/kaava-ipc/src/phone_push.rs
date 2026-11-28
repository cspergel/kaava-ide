//! Web Push to the installed phone app (`docs/plans/2026-11-27-phone-companion.md`, CP8, §2.8,
//! Task 10; [`FEATURE_PHONE_PUSH`]). In a file of its own (as `phone_pair.rs`), so `messages.rs`
//! holds only the variants.
//!
//! - **The phone subscribes over the encrypted channel.** It sends [`crate::ClientMsg::PhonePush`]
//!   (`op: state` for the PC's VAPID key, `subscribe` with its subscription, `unsubscribe`). The
//!   bridge takes it only on a connection whose handshake proved a paired device, and rebuilds it
//!   with that device ([`PhonePush::device`]); the supervisor takes it from the bridge's role only.
//!   The answer is [`crate::ServerMsg::PhonePush`].
//! - **The PC sends** through the supervisor's one HTTP client (`notify/egress.rs`), to a push
//!   service on [`push_host_ok`]'s list only, the payload encrypted to the subscription (RFC 8291,
//!   `aes128gcm`) and signed with the PC's VAPID key (RFC 8292). The payload is the Minimal words
//!   and the session's number, nothing else ([`PushPayload`]).
//! - **The desktop** sees, per paired device, whether push is on and its last send
//!   ([`crate::DeviceInfo::push`]), and may Send test ([`crate::ClientMsg::PhonePushTest`]).
//! - Revoke and Unpair all delete the device's subscription with it.

use serde::{Deserialize, Serialize};

use crate::{PushLast, SessionId, phone_start::PhoneDevice};

/// In [`crate::ServerMsg::Welcome`]'s `features` (only with `state.db`): [`crate::ClientMsg::PhonePush`]
/// (the bridge's role) and [`crate::ClientMsg::PhonePushTest`] (the desktop).
pub const FEATURE_PHONE_PUSH: &str = "phone_push";

/// The longest subscription endpoint, in bytes.
pub const MAX_ENDPOINT: usize = 1024;

/// What a [`PhonePush`] asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PushOp {
    /// The PC's VAPID key and whether this device's subscription is kept: nothing changes.
    State,
    /// Keep [`PhonePush::subscription`] for this device (an earlier one is replaced).
    Subscribe,
    /// Delete this device's subscription.
    Unsubscribe,
}

/// A browser's push subscription (`PushSubscription.toJSON()`): where to POST, and the keys to
/// encrypt to.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PushSubscription {
    /// The push service's URL for this subscription: `https`, a host [`push_host_ok`] allows.
    pub endpoint: String,
    /// The browser's P-256 public key, 65 bytes uncompressed, base64url.
    pub p256dh: String,
    /// The 16-byte authentication secret, base64url.
    pub auth: String,
}

impl std::fmt::Debug for PushSubscription {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The endpoint is a capability (anyone holding it with the keys can push): never logged.
        f.write_str("PushSubscription(<redacted>)")
    }
}

/// [`crate::ClientMsg::PhonePush`]. Every field is checked; any other field makes it no message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PhonePush {
    pub op: PushOp,
    /// With `subscribe` only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subscription: Option<PushSubscription>,
    /// Added by the bridge from its device list (the channel's proven device); whatever the phone
    /// put here is replaced. The supervisor refuses one without a device that is paired.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<PhoneDevice>,
}

/// Why a [`PhonePush`] changed nothing. Strict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PhonePushRefusal {
    /// The endpoint is not `https` to a known push service ([`push_host_ok`]).
    Host,
    /// A key or the endpoint isn't of its shape, or `subscribe` came without a subscription.
    Shape,
    /// No such paired device (revoked, or never paired).
    Device,
    /// The store said no.
    Store,
}

/// [`crate::ServerMsg::PhonePush`]: the answer to every [`PhonePush`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhonePushState {
    /// The PC's VAPID public key (P-256, 65 bytes uncompressed, base64url): the phone's
    /// `applicationServerKey`.
    pub key: String,
    /// This device's subscription is kept: the PC pushes to it.
    pub on: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<PhonePushRefusal>,
}

/// A paired device's push, as the desktop's list shows it: present while a subscription is kept.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct DevicePush {
    /// Since when (Unix ms).
    pub since: u64,
    /// The last send's status (a test, or a trigger), this run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<PushLast>,
}

/// What the PC encrypts into a push: the content level's words and the session to open, nothing
/// else. Its keys in this order (written by serde from this struct, never a map).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PushPayload {
    /// "Kaava".
    pub title: String,
    /// The words: "App · S02 Done" (Minimal).
    pub body: String,
    /// The session a tap opens (none for a test).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<SessionId>,
}

/// Whether a push may go to `host` (lower case): the browsers' own push services only, so a changed
/// subscription can't make the PC POST anywhere else (§2.8). Apple's (`*.push.apple.com`),
/// Google's (`fcm.googleapis.com`, `*.googleapis.com`'s FCM host only), Mozilla's
/// (`updates.push.services.mozilla.com`) and Microsoft's (`*.notify.windows.com`, Edge).
pub fn push_host_ok(host: &str) -> bool {
    let h = host.to_ascii_lowercase();
    let under = |suffix: &str| h.strip_suffix(suffix).is_some_and(|label| !label.is_empty() && label.ends_with('.') && label[..label.len() - 1].bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.') && !label.starts_with('.'));
    matches!(h.as_str(), "fcm.googleapis.com" | "updates.push.services.mozilla.com" | "web.push.apple.com") || under("push.apple.com") || under("notify.windows.com")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_browsers_push_services_are_hosts() {
        for ok in ["web.push.apple.com", "api.push.apple.com", "WEB.PUSH.APPLE.COM", "fcm.googleapis.com", "updates.push.services.mozilla.com", "wns2-par02p.notify.windows.com"] {
            assert!(push_host_ok(ok), "{ok}");
        }
        for bad in ["push.apple.com.evil.example", "evilpush.apple.com", "push.apple.com", ".push.apple.com", "apple.com", "fcm.googleapis.com.example", "googleapis.com", "www.googleapis.com", "notify.windows.com", "127.0.0.1", "localhost", "", "a..push.apple.com x"] {
            assert!(!push_host_ok(bad), "{bad}");
        }
    }

    #[test]
    fn a_subscription_never_prints() {
        let s = PushSubscription { endpoint: "https://web.push.apple.com/SECRET".into(), p256dh: "K".into(), auth: "A".into() };
        assert!(!format!("{s:?}").contains("SECRET"));
    }
}
