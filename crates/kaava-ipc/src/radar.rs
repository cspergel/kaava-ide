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
