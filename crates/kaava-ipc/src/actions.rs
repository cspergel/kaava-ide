//! The collision radar's actions (docs/plans/2026-11-27-collision-radar.md, Tasks 6 and 7): what
//! the banner's Interrupt one, Hold and Isolate this session send, and what comes back. In a file
//! of its own (as `compose.rs` and `radar.rs`), so `messages.rs` holds only the variants.
//!
//! - **Interrupt** ([`FEATURE_INTERRUPT`], shared with the controller plan's M3.2): Esc (one byte,
//!   `0x1b`) into a Claude tab, only while it is settled Working. Never into Needs you (Esc there
//!   answers the dialog) or Idle (Esc at the prompt clears the user's draft). Nothing else is sent.
//!   Refusals reuse the composer's reasons ([`crate::ReceiptReason`]), plus `not_working`.
//! - **Hold** (the same feature): Kaava stops typing into the session. Composer messages to it wait
//!   in the supervisor (reason `on_hold`) until it is released; its agent's own turn and output go
//!   on as they were, and so do the user's own keys. There is no process suspension.

use serde::{Deserialize, Serialize};

use crate::SessionId;

/// In [`crate::ServerMsg::Welcome`]'s `features`: the supervisor understands
/// [`crate::ClientMsg::Interrupt`] and [`crate::ClientMsg::SetHold`], answers with
/// [`crate::ServerMsg::Interrupted`] or [`crate::ServerMsg::InterruptRefused`], and sends
/// [`crate::SessionInfo::held`].
pub const FEATURE_INTERRUPT: &str = "interrupt";

// ---- Isolate (the radar plan, Task 7; CR7) ----
//
// **Isolate** ([`FEATURE_ISOLATE`]): CR7's ladder. Only rung 3 ships: a fresh isolated session,
// `claude --worktree <name>`, handed an editable prompt made from the recovery brief, sent only on
// the user's click. Kaava runs no mutating git command: the new session carries the old one's
// edits, through that prompt. The move is confirmed by evidence (the new tab's link in its
// worktree), never by the click.

/// In [`crate::ServerMsg::Welcome`]'s `features`: the supervisor understands
/// [`crate::ClientMsg::IsolateCheck`] and [`crate::ClientMsg::Isolate`], and sends
/// [`crate::ServerMsg::IsolatePlan`], [`crate::ServerMsg::IsolateRefused`],
/// [`crate::ServerMsg::Isolated`] and [`crate::ServerMsg::IsolatePending`].
pub const FEATURE_ISOLATE: &str = "isolate";

/// How a session is isolated (CR7's ladder). Only `fresh_with_brief` is offered today; the other
/// two wait on the recording H-X1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IsolateRung {
    /// Rung 1: the session is asked to move itself (Claude Code's `EnterWorktree`). Off.
    EnterWorktree,
    /// Rung 2: ended, then `claude --worktree <name> --resume <id>`. Off.
    ResumeInWorktree,
    /// Rung 3: a fresh `claude --worktree <name>`, handed the brief as its first prompt.
    FreshWithBrief,
}

/// Why a session isn't isolated (`isolate_refused`). Nothing was typed and nothing started.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IsolateRefusal {
    /// No session with that id.
    NoSession,
    /// Not a Claude tab.
    NotClaude,
    /// Its process has ended.
    Ended,
    /// It isn't linked to a conversation (there is no brief to hand over).
    NotLinked,
    /// It already works in its own copy.
    Isolated,
    /// Its folder is in no git repository.
    NotARepo,
    /// The repository is in a network folder.
    Network,
    /// The repository is in a folder OneDrive or Dropbox syncs.
    Synced,
    /// The worktree's folder would be too long.
    TooLong,
    /// Every worktree name for the session is taken.
    NoName,
    /// The plan isn't the latest for the session, or its name was taken since: check again.
    Stale,
    /// No rung of the ladder can be used for it now.
    NoRung,
}

/// A file the session left uncommitted in the shared copy (the Isolate preview).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IsolateFile {
    pub path: String,
    /// Other sessions that also edited it there (it stays in the shared copy for them too).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub also_by: Vec<SessionId>,
}

/// Why a move isn't confirmed yet (`isolate_pending`): the evidence isn't in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IsolatePending {
    /// The new session started; its link and folder aren't known yet.
    Starting,
    /// The new session never linked to a conversation.
    NotLinked,
    /// The new session linked, in a folder outside its worktree.
    Elsewhere,
    /// The new session ended before it was seen in its worktree.
    Ended,
}
