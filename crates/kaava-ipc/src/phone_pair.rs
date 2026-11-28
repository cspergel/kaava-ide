//! Pairing a phone and the paired devices (`docs/plans/2026-11-27-phone-companion.md`, §2.2, CP5;
//! Task 6; [`FEATURE_PHONE_PAIR`]). In a file of its own (as `bridge.rs`), so `messages.rs` holds
//! only the variants.
//!
//! Three parties, two links:
//! - **The desktop and the supervisor** ([`crate::ClientMsg`] and [`crate::ServerMsg`]): Customize →
//!   Phone asks for a pairing ([`crate::ClientMsg::PairStart`] → [`crate::ServerMsg::PairOffer`],
//!   the QR's secret and the typed code), is told when a phone has finished the handshake
//!   ([`crate::ServerMsg::PairPending`], the six digits both screens show), and says Pair or
//!   Cancel. It lists the paired devices ([`crate::ServerMsg::PhoneDevices`], never a key), revokes
//!   one, or unpairs all. **The bridge's role may send none of these** (`bridge::rule`).
//! - **The supervisor and the bridge** ([`ToBridge`], [`FromBridge`]): one JSON line each way on the
//!   bridge's stdin and stdout, the pipes the supervisor started it with. No phone can reach them.
//!   The supervisor keeps the PC's keys and the device records sealed in `state.db`; the bridge
//!   holds them in memory while it runs, runs the handshakes, and owns each offer's expiry, tries
//!   and single use (`kaava-bridge/src/pair.rs`).
//!
//! Secrets in these messages ([`crate::ServerMsg::PairOffer`]'s, [`ToBridge::Keys`]') are never
//! logged and never shown but in the pairing sheet: their `Debug` is redacted.

use serde::{Deserialize, Serialize};

/// In [`crate::ServerMsg::Welcome`]'s `features` (only with `state.db`): the pairing messages.
pub const FEATURE_PHONE_PAIR: &str = "phone_pair";

/// The QR's secret, in bytes (§2.2: 16 bytes, base64url in the URL's fragment).
pub const PAIR_SECRET_LEN: usize = 16;
/// The typed code, in characters (§2.2: 10 of Crockford's base 32, 50 bits).
pub const PAIR_CODE_LEN: usize = 10;
/// How long a code may start a handshake (§2.2: "Expires in 2:00").
pub const PAIR_CODE_MS: u64 = 120_000;
/// How long a finished handshake waits for Pair or Cancel on the PC, after which it is void.
pub const PAIR_CONFIRM_MS: u64 = 120_000;
/// Handshakes a code may start (§2.2: 5 tries, then the code is void).
pub const PAIR_TRIES: u32 = 5;
/// At most this many paired devices.
pub const MAX_DEVICES: usize = 16;
/// An offer's id: 1 to 64 of `A-Z a-z 0-9 - _ .`.
pub const MAX_OFFER_ID: usize = 64;

/// Crockford's base 32: the typed code's alphabet (no I, L, O or U).
pub const CODE_ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// A key exchange's curve, chosen by the phone (Task 0's spike: X25519 first, P-256 where a
/// browser has no X25519). Strict: a suite no one named is never guessed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Suite {
    /// `Noise_*_25519_AESGCM_SHA256`.
    X25519,
    /// `Noise_*_P256_AESGCM_SHA256`.
    P256,
}

impl Suite {
    pub const ALL: [Suite; 2] = [Suite::X25519, Suite::P256];

    /// Its name in Noise protocol names.
    pub fn noise(self) -> &'static str {
        match self {
            Suite::X25519 => "25519",
            Suite::P256 => "P256",
        }
    }

    /// A static public key's length (X25519 32, P-256 65 uncompressed).
    pub fn public_len(self) -> usize {
        match self {
            Suite::X25519 => 32,
            Suite::P256 => 65,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Suite::X25519 => "x25519",
            Suite::P256 => "p256",
        }
    }
}

/// A paired device as the desktop's list shows it: never its key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceInfo {
    pub id: String,
    pub name: String,
    pub suite: Suite,
    /// Unix ms.
    pub paired_at: u64,
    /// The last time it connected (Unix ms), if it has since pairing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_seen: Option<u64>,
    /// Web Push (Task 10): present while the device's subscription is kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub push: Option<crate::phone_push::DevicePush>,
}

/// Why a pairing ended. Strict: the desktop acts on each.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PairEnd {
    /// Paired: the device is in the list.
    Paired,
    /// The code's 2 minutes passed with no handshake, or Pair wasn't pressed in time.
    Expired,
    /// The code was tried [`PAIR_TRIES`] times.
    Tries,
    /// Cancel on the PC, or the pairing sheet closed.
    Cancelled,
    /// Another pairing started, or Unpair all.
    Replaced,
    /// The phone left before Pair.
    Left,
    /// The bridge stopped, or the device could not be saved.
    Failed,
}

/// Why a pairing message did nothing. Strict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PairRefusal {
    /// Phone is off in Customize (the bridge isn't running).
    Off,
    /// No such offer, or not one waiting for Pair.
    Unknown,
    /// The name isn't 1 to 64 bytes without a control character.
    Name,
    /// [`MAX_DEVICES`] are paired already.
    Full,
    /// No such device.
    NoDevice,
    /// The device has no push subscription (Send test; Task 10).
    NoPush,
    /// The store said no (`state.db` read-only, or a write failed).
    Store,
}

/// A device as the bridge holds it: the public key it must prove it has.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgeDevice {
    pub id: String,
    pub name: String,
    pub suite: Suite,
    /// Its static public key, base64url without padding.
    pub public: String,
}

impl std::fmt::Debug for BridgeDevice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BridgeDevice").field("id", &self.id).field("name", &self.name).field("suite", &self.suite).finish_non_exhaustive()
    }
}

/// A secret as text (base64url): redacted in `Debug`, so it can't reach a log by accident.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SecretB64(pub String);

impl std::fmt::Debug for SecretB64 {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SecretB64(<redacted>)")
    }
}

/// The supervisor to the bridge: one JSON line on its stdin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum ToBridge {
    /// The PC's static private keys (32 bytes each, base64url), or none: the bridge makes a pair
    /// and answers [`FromBridge::KeysMade`]. Sent at each start, and after Unpair all (new keys:
    /// every offer and every device made before is void).
    Keys {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        x25519: Option<SecretB64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        p256: Option<SecretB64>,
    },
    /// The whole device list, at each start and on each change. A device no longer in it is
    /// disconnected at once.
    Devices { devices: Vec<BridgeDevice> },
    /// A new offer (an earlier one ends `replaced`): answered by [`FromBridge::Offer`].
    PairStart { offer_id: String },
    /// Pair, on the PC: the device the supervisor will keep. The bridge tells the phone and answers
    /// [`FromBridge::Ended`] `paired` (then the supervisor stores it), or the reason it can't.
    PairConfirm { offer_id: String, device: BridgeDevice },
    /// Cancel on the PC.
    PairCancel { offer_id: String },
    /// Check Tailscale Serve now (Task 7; read-only): answered by [`FromBridge::Serve`]. A check
    /// asked for while one runs is answered by that one.
    ServeCheck,
}

/// The bridge to the supervisor: one JSON line on its stdout.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum FromBridge {
    /// The keys it made after [`ToBridge::Keys`] with none, for the supervisor to seal.
    KeysMade { x25519: SecretB64, p256: SecretB64 },
    /// A new offer: the QR's secret (base64url) and the typed code, until `expires_at` (Unix ms).
    Offer { offer_id: String, secret: SecretB64, code: SecretB64, expires_at: u64 },
    /// A phone finished the handshake: `sas` the six digits, `name` the one it suggests, `public`
    /// its static key. Waits for Pair until `until` (Unix ms).
    Pending { offer_id: String, sas: String, name: String, suite: Suite, public: String, until: u64 },
    /// The offer ended.
    Ended { offer_id: String, reason: PairEnd },
    /// Device `device_id` connected (its handshake done) at `at` (Unix ms).
    Seen { device_id: String, at: u64 },
    /// What a [`ToBridge::ServeCheck`] found, with the bridge's port and, when its saved port was
    /// taken and it chose another, the old one.
    Serve {
        serve: crate::phone_serve::ServeState,
        port: u16,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        moved_from: Option<u16>,
    },
}

/// An id of the shape offers and devices use: 1 to [`MAX_OFFER_ID`] of `A-Z a-z 0-9 - _ .`.
pub fn id_ok(id: &str) -> bool {
    !id.is_empty() && id.len() <= MAX_OFFER_ID && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

/// A device name the user may give: 1 to 64 bytes, not only white space, no control character.
pub fn name_ok(name: &str) -> bool {
    !name.trim().is_empty() && name.len() <= crate::phone_start::MAX_DEVICE_NAME && !name.chars().any(char::is_control)
}

/// A phone's suggested name, made safe to show: control characters dropped, white space trimmed,
/// cut to 64 bytes at a character boundary; "Phone" if nothing is left.
pub fn clean_name(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars().filter(|c| !c.is_control()) {
        if out.len() + c.len_utf8() > crate::phone_start::MAX_DEVICE_NAME {
            break;
        }
        out.push(c);
    }
    let t = out.trim();
    if t.is_empty() { "Phone".into() } else { t.to_owned() }
}

/// A typed code as entered, read the way Crockford's base 32 is: case ignored, `O` read as `0`,
/// `I` and `L` as `1`, spaces and hyphens skipped. `None` unless exactly [`PAIR_CODE_LEN`]
/// characters of the alphabet are left.
pub fn normalize_code(typed: &str) -> Option<String> {
    let mut out = String::with_capacity(PAIR_CODE_LEN);
    for c in typed.chars() {
        let c = match c.to_ascii_uppercase() {
            ' ' | '-' => continue,
            'O' => '0',
            'I' | 'L' => '1',
            c => c,
        };
        if !c.is_ascii() || !CODE_ALPHABET.contains(&(c as u8)) {
            return None;
        }
        out.push(c);
    }
    (out.len() == PAIR_CODE_LEN).then_some(out)
}

/// A code as shown, `ABCDE-FGHJK`.
pub fn format_code(code: &str) -> String {
    if code.len() == PAIR_CODE_LEN && code.is_ascii() { format!("{}-{}", &code[..5], &code[5..]) } else { code.to_owned() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_is_read_as_crockford_base_32_and_only_whole() {
        assert_eq!(normalize_code("abcde-fghjk").as_deref(), Some("ABCDEFGHJK"));
        assert_eq!(normalize_code(" 0o1il 23456 ").as_deref(), Some("0011123456"));
        for bad in ["ABCDEFGHJ", "ABCDEFGHJKM", "ABCDEFGHJU", "ABCDE_FGHJ", "ABCDÉFGHJK", ""] {
            assert_eq!(normalize_code(bad), None, "{bad:?}");
        }
        assert_eq!(format_code("ABCDEFGHJK"), "ABCDE-FGHJK");
    }

    /// The phone reads the same file (apps/phone/src/channel/pairing.test.ts).
    #[test]
    fn the_code_fixture_holds_both_sides() {
        let f: serde_json::Value = serde_json::from_str(include_str!("../fixtures/pair_codes.json")).unwrap();
        let cases = f["codes"].as_array().unwrap();
        assert!(cases.len() >= 10);
        for c in cases {
            assert_eq!(normalize_code(c["typed"].as_str().unwrap()).as_deref(), c["code"].as_str(), "{c}");
        }
    }

    #[test]
    fn names_are_checked_and_a_phones_suggestion_cleaned() {
        assert!(name_ok("iPhone"));
        for bad in ["", "  ", "a\nb", &"n".repeat(65)] {
            assert!(!name_ok(bad), "{bad:?}");
        }
        assert!(name_ok(&"n".repeat(64)));
        assert_eq!(clean_name("  i\u{7}Phone\n "), "iPhone");
        assert_eq!(clean_name("\u{1}"), "Phone");
        assert_eq!(clean_name(&"é".repeat(40)).len(), 64);
    }

    #[test]
    fn secrets_never_print() {
        let m = ToBridge::Keys { x25519: Some(SecretB64("c2VjcmV0LWtleS1ieXRlcw".into())), p256: None };
        assert!(!format!("{m:?}").contains("c2VjcmV0"));
        let d = BridgeDevice { id: "ph-1".into(), name: "n".into(), suite: Suite::X25519, public: "cHVibGlj".into() };
        assert!(!format!("{d:?}").contains("cHVibGlj"));
    }
}
