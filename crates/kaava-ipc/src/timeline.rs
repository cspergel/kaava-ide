//! The timeline's messages (the review cards plan, docs/plans/2026-11-27-review-cards-timeline.md,
//! §2.2 and §4; [`FEATURE_TIMELINE`]): a session's stored frames and git points as one strip, and
//! one frame or point at a time for the popover. In a file of its own (as `review.rs`), so
//! `messages.rs` holds only the variants.
//!
//! - [`crate::ClientMsg::TimelineOpen`] → [`crate::ServerMsg::Timeline`]: every event stored for
//!   the session, oldest first; then [`crate::ServerMsg::TimelineEvent`] for each one stored while
//!   it stays open. An event listed and also sent live is the same `(track, ref)`: a client keeps
//!   one.
//! - [`crate::ClientMsg::TimelineAt`] → [`crate::ServerMsg::TimelineAt`]: the frame and the git
//!   point asked for (each absent when not asked, or gone: expired, cleared, unreadable).
//! - [`crate::ClientMsg::TimelineClose`]: no more live events. No reply.
//! - [`crate::ClientMsg::TimelineKeeps`] and [`crate::ClientMsg::SetTimelineKeeps`] →
//!   [`crate::ServerMsg::TimelineKeeps`]: a project's switches (RV10: agent tabs on, shell tabs
//!   off, by default) and what every timeline takes (Customize → Saved screens).
//!
//! A frame is drawn by Peek's renderer: it comes as a [`crate::PeekScreen`]. The transcript's steps
//! (tool calls, subagents, checks) are not on the strip yet: their kinds are added when they are.

use serde::{Deserialize, Serialize};

use crate::{Dirty, PeekScreen};

/// In [`crate::ServerMsg::Welcome`]'s `features`: the supervisor understands
/// [`crate::ClientMsg::TimelineOpen`], [`crate::ClientMsg::TimelineAt`] and
/// [`crate::ClientMsg::TimelineClose`]. Offered only with the state database (the timeline is its
/// rows).
pub const FEATURE_TIMELINE: &str = "timeline";

/// The longest project folder [`crate::ClientMsg::TimelineKeeps`] and
/// [`crate::ClientMsg::SetTimelineKeeps`] take, in bytes (past that, or empty: an `error`).
pub const MAX_KEEPS_PATH: usize = 4096;

/// The most events one [`crate::ServerMsg::Timeline`] lists: the newest, `earlier` counting the
/// rest.
pub const MAX_TIMELINE_EVENTS: usize = 4000;

/// The most files a git point lists (the most lines changed first), `more` counting the rest.
pub const GIT_POINT_FILES: usize = 20;

/// What a point on the strip is, and so which track its `ref` names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TimelineKind {
    /// A frame (its `ref` is the frame's): the agent's turn ended.
    TurnEnd,
    /// A frame: it waited on the user.
    NeedsYou,
    /// A frame: a second after the user sent a prompt.
    Prompt,
    /// A frame: one a minute at most while it worked.
    Frame,
    /// A frame: the session ended.
    Exit,
    /// A git point (its `ref` is the point's): `HEAD` moved since the point before.
    Commit,
    /// A git point: the worktree's status (its counts, its files) changed, `HEAD` did not.
    Status,
    /// A value this build doesn't know (a newer supervisor's): the message carrying it still
    /// parses, and the value is shown as not known, never guessed (crate docs, "Forward
    /// compatibility"). Never sent by this build.
    #[serde(other)]
    Unknown,
}

impl TimelineKind {
    /// Its `ref` names a frame (else a git point).
    pub fn is_frame(self) -> bool {
        !matches!(self, TimelineKind::Commit | TimelineKind::Status)
    }
}

/// One point on the strip: when (Unix ms), what, and its row in its track.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimelineEvent {
    pub at: u64,
    pub kind: TimelineKind,
    #[serde(rename = "ref")]
    pub reference: u64,
}

/// A changed file at a git point: its path (`/`-separated, relative to the worktree's root), a
/// rename's old path, and its lines added and removed (both absent: binary).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitFile {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removed: Option<u32>,
}

/// Where the session's worktree stood at a moment (§2.5). Every value is read, never guessed:
/// what was not read is absent.
///
/// - `head`, `branch`, `dirty`: the repo watcher's status (no git run for the point).
/// - `commits` and `files`: only at a turn end, from one `diff-index --numstat` and one `rev-list
///   --count` against the session's start (its `HEAD` when it was spawned), through `git.rs`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitPoint {
    /// The commit checked out, short.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// Commits since the session started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commits: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dirty: Option<Dirty>,
    /// What changed since the session started, the worktree included: at most
    /// [`GIT_POINT_FILES`], the most lines first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<Vec<GitFile>>,
    /// Files changed past `files`.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub more: u32,
}

/// A stored frame, as [`crate::ServerMsg::TimelineAt`] sends it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimelineFrame {
    #[serde(rename = "ref")]
    pub reference: u64,
    pub at: u64,
    pub kind: TimelineKind,
    pub screen: Box<PeekScreen>,
}

/// A stored git point, as [`crate::ServerMsg::TimelineAt`] sends it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimelineGit {
    #[serde(rename = "ref")]
    pub reference: u64,
    pub at: u64,
    pub point: GitPoint,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}
