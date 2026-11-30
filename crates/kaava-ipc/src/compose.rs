//! The composer's messages (the controller plan, M1.1; [`FEATURE_COMPOSE`]): Kaava types one
//! message into one or more Claude tabs, exactly as the user wrote it, and only when typing is safe
//! (MC1-MC3). A send is a bracketed paste of the text, then Enter, into each recipient's terminal:
//! no flag, no setting, no file. Every recipient gets a [`Receipt`](crate::ServerMsg::Receipt) per
//! step. In a file of its own (as `spy.rs` and `repo.rs`), so `messages.rs` holds only the variants.
//!
//! **The flow**, per recipient: [`crate::ClientMsg::Compose`] → `sent` (typed now), `held` (it
//! waits in the supervisor, MC3: typed at the recipient's next settled Idle, after every check
//! again) or `skipped` (never typed, with the reason). A held message then ends `sent`, `skipped`
//! (it can no longer be typed: the session ended, its bracketed paste went off, the client went
//! away) or `cancelled` ([`crate::ClientMsg::CancelHeld`]). `delivered`, `started` and `not_seen`
//! are the transcript's receipts (MC5, the plan's M1.2), sent after `sent`.
//!
//! Other features type through the same primitive and these same checks: the review card's "Ask
//! for changes" and the forecaster's "Lower effort…" send a `compose` to one recipient; the
//! radar's Interrupt has a key of its own (its plan, Task 6), checked by the supervisor's
//! `compose::check` with its own rule.

use serde::{Deserialize, Serialize};

/// In [`crate::ServerMsg::Welcome`]'s `features`: the supervisor understands
/// [`crate::ClientMsg::Compose`], [`crate::ClientMsg::CancelHeld`] and
/// [`crate::ClientMsg::SendHeld`], and sends [`crate::ServerMsg::Receipt`].
pub const FEATURE_COMPOSE: &str = "compose";

/// The longest text a [`crate::ClientMsg::Compose`] may carry, in bytes of UTF-8.
pub const MAX_COMPOSE_BYTES: usize = 64 * 1024;
/// The most recipients one [`crate::ClientMsg::Compose`] may name.
pub const MAX_RECIPIENTS: usize = 64;
/// The longest id a client may give a message (1 to 64 of `A-Z a-z 0-9 - _ .`).
pub const MAX_COMPOSE_ID: usize = 64;

/// Where one recipient's copy of a message stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReceiptState {
    /// Typed: the bracketed paste and its Enter are written to the session's terminal.
    Sent,
    /// Waiting in the supervisor (MC3); `reason` says for what.
    Held,
    /// Never typed; `reason` says why. Final.
    Skipped,
    /// The transcript shows it arrived (M1.2).
    Delivered,
    /// The title turned to a spinner after it (M1.2).
    Started,
    /// Not seen in the transcript 5 s after it was sent (M1.2).
    NotSeen,
    /// A held message the user cancelled. Final.
    Cancelled,
    /// A value this build doesn't know (a newer supervisor's): the message carrying it still
    /// parses, and the value is shown as not known, never guessed (crate docs, "Forward
    /// compatibility"). Never sent by this build.
    #[serde(other)]
    Unknown,
}

/// Why a message was held or skipped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReceiptReason {
    /// Not a Claude tab (a shell: text there runs commands). Skipped.
    NotClaude,
    /// The session has ended (or never ran). Skipped.
    Ended,
    /// No session with that id. Skipped.
    NoSession,
    /// Its link to a conversation was never made ("not linked"). Skipped.
    NotLinked,
    /// It is still starting (its link or its first screen not there yet). Held, or skipped for a
    /// message that may not wait.
    Starting,
    /// Its program has bracketed paste off (or its terminal state can't say). Skipped.
    NoBracketedPaste,
    /// It waits on the user (a permission dialog, a question): keys could answer it. Skipped; a
    /// held message stays held.
    NeedsYou,
    /// It is working: the message waits for its turn to end. Held.
    Working,
    /// Its state changed and has not settled yet. Held.
    Settling,
    /// The user has typed into its prompt and not sent it. Skipped; a held message stays held.
    Draft,
    /// The user typed into it in the last 2 s. Skipped; a held message stays held.
    Typing,
    /// A slash command, shell command or memory note (`/`, `!`, `#`) to more than one tab. Skipped.
    CommandToMany,
    /// A message is already held for it (one per recipient). Skipped.
    AlreadyHolding,
    /// The pane is Watch only (decided by the client, which never sends to it). Skipped.
    WatchOnly,
    /// The connection that sent it has gone. Skipped.
    ClientGone,
    /// Kaava holds its messages ([`crate::ClientMsg::SetHold`]; the radar plan, Task 6): it waits
    /// until released. Held; skipped for a message that may not wait.
    OnHold,
    /// Interrupt only: it isn't Working (Esc at an idle prompt would clear the user's draft).
    NotWorking,
    /// A new tab shows Claude Code's folder trust dialog: the message waits (keys could answer it)
    /// until the user answers it in the tab, and is typed at its prompt. If Claude exits there
    /// (the folder not trusted), the held message is `cancelled` with this reason. Kaava never
    /// answers the dialog.
    TrustFolder,
}
