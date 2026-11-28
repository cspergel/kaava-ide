//! The Windows notification, shown by the supervisor (the review cards plan, Task 9, "Decided
//! 2026-11-28": option B, the `windows` crate's WinRT toast, in the supervisor, so it shows while
//! the window is closed). In a file of its own (as `conversations.rs`), so `messages.rs` holds only
//! the variants.
//!
//! - **The switch** is the setting `os_notify` (`on` or `off`, off unless set), through
//!   `set_setting` as every other setting; `state.settings` carries it back.
//! - [`crate::ClientMsg::OsNotifyStatus`] `{ identifier }` → [`crate::ServerMsg::OsNotify`]: the
//!   switch, and the Start-menu shortcut Windows needs before it shows a toast for an unpackaged
//!   program (its path, what it points at, its AppUserModelID, whether it is there and Kaava's).
//!   `identifier` is the desktop's own bundle identifier: the toasts' AppUserModelID.
//! - [`crate::ClientMsg::OsNotifyShortcut`] `{ identifier, create }`: makes that shortcut (only on
//!   the user's click) or removes it (only one whose target and id are Kaava's), answered as above,
//!   or an `error` with why.
//! - [`crate::ServerMsg::NotifyOpen`] `{ session_id }`: a toast was clicked; the desktop opens that
//!   tab. Sent only to desktop connections (`load_state` with client `desktop`).
//!
//! Every message here is refused for the bridge's role.

use serde::{Deserialize, Serialize};

/// In [`crate::ServerMsg::Welcome`]'s `features`: the supervisor shows Windows notifications (the
/// `os_notify` setting) and understands [`crate::ClientMsg::OsNotifyStatus`] and
/// [`crate::ClientMsg::OsNotifyShortcut`].
pub const FEATURE_OS_NOTIFY: &str = "os_notify";
/// The setting's key (`on` or `off`).
pub const OS_NOTIFY_SETTING: &str = "os_notify";
/// The user's Kaava's bundle identifier (tauri.conf.json).
pub const KAAVA_IDENTIFIER: &str = "ai.kaava.desktop";
/// The user's hands-on test copy's (scripts/ui-perf.ps1 `-Identifier`).
pub const TEST_IDENTIFIER: &str = "ai.kaava.desktop.g7test";

/// The Start-menu shortcut that gives Kaava's toasts their AppUserModelID.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OsShortcut {
    /// The `.lnk` file, in full (`%APPDATA%\Microsoft\Windows\Start Menu\Programs\Kaava.lnk`).
    pub path: String,
    /// The desktop exe it points at.
    pub target: String,
    /// Its `System.AppUserModel.ID` (the desktop's identifier).
    pub app_id: String,
    /// A file is at `path`.
    pub exists: bool,
    /// That file points at `target` with `app_id`: Kaava's own, and the only kind Remove removes.
    pub ours: bool,
}

/// An identifier the supervisor takes for an AppUserModelID: Kaava's own, or a copy of it with one
/// more lowercase segment (`ai.kaava.desktop.g7test`), at most 16 letters or digits.
pub fn identifier_ok(id: &str) -> bool {
    match id.strip_prefix(KAAVA_IDENTIFIER) {
        Some("") => true,
        Some(rest) => rest.strip_prefix('.').is_some_and(|s| (1..=16).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())),
        None => false,
    }
}

/// The shortcut's name (without `.lnk`) for identifier `id`: "Kaava" for the user's Kaava, "Kaava
/// (test)" for the test copy, "Kaava (<segment>)" for another copy; `None` for an identifier
/// [`identifier_ok`] refuses.
pub fn shortcut_name(id: &str) -> Option<String> {
    if !identifier_ok(id) {
        return None;
    }
    Some(match id {
        KAAVA_IDENTIFIER => "Kaava".to_owned(),
        TEST_IDENTIFIER => "Kaava (test)".to_owned(),
        _ => format!("Kaava ({})", &id[KAAVA_IDENTIFIER.len() + 1..]),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_kaavas_identifiers_are_taken_and_each_gets_its_own_name() {
        assert_eq!(shortcut_name("ai.kaava.desktop").as_deref(), Some("Kaava"));
        assert_eq!(shortcut_name("ai.kaava.desktop.g7test").as_deref(), Some("Kaava (test)"));
        assert_eq!(shortcut_name("ai.kaava.desktop.perftest").as_deref(), Some("Kaava (perftest)"));
        assert_eq!(shortcut_name(&format!("ai.kaava.desktop.{}", "a".repeat(16))).as_deref(), Some(&*format!("Kaava ({})", "a".repeat(16))));
        for bad in ["", "ai.kaava", "ai.kaava.desktopx", "ai.kaava.desktop.", "ai.kaava.desktop.G7", "ai.kaava.desktop.a.b", "ai.kaava.desktop.a b", "ai.kaava.desktop.a\\b", "ai.kaava.desktop.a/..", "com.other.app", "ai.kaava.desktop.12345678901234567"] {
            assert!(!identifier_ok(bad), "{bad:?}");
            assert_eq!(shortcut_name(bad), None, "{bad:?}");
        }
    }
}
