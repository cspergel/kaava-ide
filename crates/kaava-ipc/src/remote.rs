//! Kaava Remote (`docs/design/phone-remote/DESIGN.md`, section 10): a paired phone sees and drives
//! every tab, whatever runs in it. Off unless the user turns [`PHONE_REMOTE_SETTING`] on.
//!
//! - **Typing** ([`RemoteInput`]): text, a paste or named keys, never raw bytes: the supervisor
//!   makes the bytes for what the program's terminal is set to. [`RemoteGuard`] says what the user
//!   had seen; the check and the write are one step on the PC, so an answer meant for one question
//!   can't reach the next. Answered `remote_input_ok` or `remote_input_refused`, by its `id`.
//! - **Seeing** ([`RemoteView`]): `view_open` sends the tab's screen and its last lines, then only
//!   the rows that change, as fast as the phone says `view_ack` and at most ten times a second.
//! - **Size:** one holder at a time, the PC or one phone (`size_take`, `size_release`, `sized`).
//!   While a phone holds it, the PC's `resize` is kept as its wish. It goes back when the PC is used
//!   (it says `size_release`), [`SIZE_GRACE`] after the phone has gone, or with the setting off.
//! - **Once only:** an `id` already written in the last minute is answered `ok` and not written
//!   again. Nothing is kept to send later.

use serde::{Deserialize, Serialize};

use crate::{
    SessionId,
    peek::{PeekRun, PeekStyle},
};

/// In [`crate::ServerMsg::Welcome`]'s `features`: the supervisor understands this module's messages.
pub const FEATURE_PHONE_REMOTE: &str = "phone_remote";
/// The desktop's setting "Kaava Remote": `on` or `off` (absent: off). Distinct from `phone` (the
/// companion's bridge); `set_setting` is refused for the bridge's role.
pub const PHONE_REMOTE_SETTING: &str = "phone_remote";
/// The longest `id`, in bytes (`A-Z a-z 0-9 - _ .`).
pub const MAX_REMOTE_ID: usize = 64;
/// The most items in one [`RemoteInput`].
pub const MAX_REMOTE_ITEMS: usize = 64;
/// The most text in one [`RemoteInput`], in bytes, over all its items.
pub const MAX_REMOTE_TEXT: usize = 64 * 1024;

/// How long a phone that has gone (a tunnel, a locked screen) keeps a tab's size.
pub const SIZE_GRACE: std::time::Duration = std::time::Duration::from_secs(120);
/// The smallest size a phone may ask for.
pub const MIN_PHONE_SIZE: (u16, u16) = (20, 5);
/// The most history a view may ask for, in rows.
pub const MAX_VIEW_LINES: u16 = 1000;

/// `view`: a tab's screen now. Every row has a number for good: screen row `y` is row `top + y`, and
/// keeps that number once it has scrolled into the history. The phone keeps the rows it was sent
/// and replaces those in `changed`; `full`: it forgets them first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteView {
    pub session_id: SessionId,
    /// Said back in `view_ack`; no other view comes before that.
    pub seq: u64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub full: bool,
    pub cols: u16,
    pub rows: u16,
    pub top: u64,
    /// A phone holds the tab's size.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub phone: bool,
    /// The program is on the alternate screen: it has no history.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub alt: bool,
    /// The program reads the mouse: scrolling is its own.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mouse: bool,
    /// `[column, screen row]`, while it is shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<[u16; 2]>,
    /// Output comes faster than anyone can read: two pictures a second.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fast: bool,
    /// The styles `changed`'s runs name by place.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub styles: Vec<PeekStyle>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changed: Vec<RemoteRow>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteRow {
    pub at: u64,
    pub runs: Vec<PeekRun>,
    /// The terminal wrapped it: its text goes on in the next row.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub wrapped: bool,
}

/// `remote_input`: `items` typed in order into session `session_id`, all or none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteInput {
    pub session_id: SessionId,
    pub id: String,
    pub items: Vec<RemoteItem>,
    #[serde(default, skip_serializing_if = "RemoteGuard::is_empty")]
    pub guard: RemoteGuard,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RemoteItem {
    /// Characters as typed: no control character.
    Text { text: String },
    /// A text pasted whole (tabs and newlines allowed), then Enter if `enter`. A program that takes
    /// no bracketed paste would run each line as it arrives: refused
    /// ([`RemoteRefusal::Lines`]) unless `lines`, the user's yes to that.
    Paste {
        text: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        enter: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        lines: bool,
    },
    Key { name: RemoteKey },
}

/// The keys a phone has buttons for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RemoteKey {
    Enter,
    Esc,
    Tab,
    ShiftTab,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Backspace,
    Delete,
    CtrlC,
    CtrlD,
    CtrlL,
    CtrlO,
    CtrlR,
    CtrlZ,
}

/// What must still be true when the PC writes; empty: nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteGuard {
    /// These rows of the visible screen hold exactly these texts (spaces at the end aside).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rows: Vec<GuardRow>,
    /// The tab isn't asking anything: a sent text's Enter would pick the marked answer.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub not_asking: bool,
}

impl RemoteGuard {
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty() && !self.not_asking
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuardRow {
    /// From the top of the visible screen, 0 first.
    pub row: u16,
    pub text: String,
}

/// Why nothing was written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RemoteRefusal {
    /// Kaava Remote is off on the PC.
    Off,
    NoSession,
    /// The tab's program has ended, or takes no input yet.
    Ended,
    /// The tab is asking something.
    Asking,
    /// The screen no longer shows what the guard says.
    Changed,
    /// More than one line, and the program would run each as it arrives.
    Lines,
    /// An empty, too long or malformed message, or a control character in a text.
    Bad,
}
