//! The collision radar's types (docs/plans/2026-11-27-collision-radar.md): which files each
//! session's agents edited, read by the supervisor from the agents' own transcripts, read-only, and
//! the repo watcher's status. Times are Unix milliseconds. Honest only: what was seen, never a
//! guess of whether two edits conflict.

use serde::{Deserialize, Serialize};

use crate::SessionId;

/// A file one session's agents (its lead or any of its subagents) edited since it was last clean:
/// an edit call (`Write`, `Edit`, `MultiEdit`, `NotebookEdit`) or Claude's own file history named
/// it. Shell commands' writes are not here (no record names their files).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TouchedFile {
    /// Absolute, as the agent spelled it (made absolute and normal: `\`-separated, `..` resolved).
    pub path: String,
    /// Its last edit call (Unix ms).
    pub at: u64,
    /// Edit calls that named it (a file only Claude's file history named counts one).
    pub edits: u16,
    /// Whether the repo watcher's last status of its worktree lists it as changed; absent when no
    /// status is known (outside a repository, or not watched yet).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dirty: Option<bool>,
    /// Other sessions whose agents edited the same file, in the same folder, since it was last
    /// clean (ended sessions too: what they left uncommitted), by id.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub also_by: Vec<SessionId>,
    /// Other sessions whose agents edited the same repository-relative path in another worktree of
    /// the same repository (a later merge of both may conflict), by id.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub also_elsewhere: Vec<SessionId>,
}

/// In [`crate::ServerMsg::Welcome`]'s `features`: the supervisor understands
/// [`crate::ClientMsg::WatchCollisions`], [`crate::ClientMsg::CollisionDismiss`] and
/// [`crate::ClientMsg::TouchedFiles`], and sends [`crate::ServerMsg::Collision`],
/// [`crate::ServerMsg::CollisionCleared`] and [`crate::ServerMsg::TouchedFiles`].
pub const FEATURE_COLLISIONS: &str = "collisions";

/// A collision's evidence (the radar plan, CR1, CR3, CR8).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CollisionLevel {
    /// L1: two sessions' agents edited the file in the same folder since it was last clean. A
    /// banner, and a Needs-you item.
    BothEdited,
    /// L2: a file one session edited changed on disk, explained by no edit call, while another
    /// session was working there. A quieter banner: "something else changed it".
    ChangedUnder,
    /// L3: the same repository-relative path edited in two worktrees. Never a banner: a risk on
    /// both review cards.
    MergeOverlap,
    /// CR3: two subagents of one session edited the file. A note on that session.
    WithinLead,
    /// CR8: a session isolated in its own worktree edited a file in another worktree of its
    /// repository (the shared copy) after it was isolated. An L1-strength alert.
    EditedOutside,
    /// A value this build doesn't know (a newer supervisor's): the message carrying it still
    /// parses, and the value is shown as not known, never guessed (crate docs, "Forward
    /// compatibility"). Never sent by this build.
    #[serde(other)]
    Unknown,
}

/// One agent's edits in a collision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CollisionBy {
    pub session_id: SessionId,
    /// The subagent (the Spy's id, as `SpyState`'s children have it); absent for the lead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub child: Option<String>,
    /// Its last edit of the file (Unix ms); for an L2 suspect, when the file changed.
    pub at: u64,
}

/// A file in a collision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CollisionFile {
    /// Absolute, as the agent spelled it.
    pub path: String,
    pub by: Vec<CollisionBy>,
}

/// Why a collision is gone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClearReason {
    /// Its files are clean again (committed or reverted), or no longer touched.
    Clean,
    /// A side ended over 10 minutes ago: it can no longer write.
    Ended,
    /// The user dismissed it (Not now).
    Dismissed,
    /// A side is isolated in its own worktree now.
    Isolated,
    /// A value this build doesn't know (a newer supervisor's): the message carrying it still
    /// parses, and the value is shown as not known, never guessed (crate docs, "Forward
    /// compatibility"). Never sent by this build.
    #[serde(other)]
    Unknown,
}
