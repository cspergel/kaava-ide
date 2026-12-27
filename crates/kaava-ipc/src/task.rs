//! A task given to another agent in its own copy (docs/PLAN-helpers.md in kaava-native, step 3 by hand;
//! asked for 2026-12-26: "parallel building with isolated git trees"). The supervisor makes the copy, a
//! git worktree on its own branch, outside the project's folder, holding the project's files **as they
//! are now** (uncommitted work included), and starts the agent there. Its changes come back only by the
//! user's click ([`crate::ClientMsg::TaskBring`]): as plain edits of the project's files, all or none.
//! Kaava commits nothing, merges nothing, and touches no index but the copy's own.
//!
//! Messages: [`crate::ClientMsg::SpawnTask`], [`crate::ClientMsg::TaskLook`],
//! [`crate::ClientMsg::TaskBring`], [`crate::ClientMsg::TaskRemove`]; [`crate::ServerMsg::TaskStarted`],
//! [`crate::ServerMsg::TaskLooked`], [`crate::ServerMsg::TaskBrought`],
//! [`crate::ServerMsg::TaskRemoved`]. A copy is named by its folder's full path, `copy`, exactly as
//! `task_started` gave it; the supervisor answers for a folder it made as a task's copy, and no other.
use serde::{Deserialize, Serialize};

/// In [`crate::ServerMsg::Welcome`]'s `features`: the task messages are understood.
pub const FEATURE_TASK: &str = "task";

/// The most files a [`TaskChanges`] lists (`more` counts the rest).
pub const MAX_TASK_FILES: usize = 200;

/// The longest diff a [`TaskChanges`] carries, in bytes, cut at a line's end (`diff_cut`).
pub const MAX_TASK_DIFF: usize = 256 * 1024;

fn is_false(b: &bool) -> bool {
    !*b
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// A task's copy, just made.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskCopy {
    /// The copy's root folder: its name in every other message.
    pub copy: String,
    /// Its branch (`kaava/<words of the task>`).
    pub branch: String,
    /// The project's root folder it was made from, where its changes go.
    pub from: String,
    /// Untracked files too large to be copied, relative to `from` (at most 20 named).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left_out: Vec<String>,
}

/// What a copy holds that its project does not have yet: since it was made, or since its changes were
/// last brought in.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskChanges {
    /// The state of the copy these are counted at. [`crate::ClientMsg::TaskBring`] names it, so only
    /// what the user saw is brought in.
    pub tree: String,
    /// At most [`MAX_TASK_FILES`], by path. Empty: nothing to bring in.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<TaskFile>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub more: u32,
    /// Lines added and removed, in every file.
    pub added: u32,
    pub removed: u32,
    /// The unified diff, when it was asked for (binary files are named in it, not shown).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub diff_cut: bool,
}

/// One file's change in a copy. Paths are relative to the root, `/`-separated.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskFile {
    pub path: String,
    /// A rename's old path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_path: Option<String>,
    /// Both absent for a binary file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removed: Option<u32>,
    pub kind: TaskFileKind,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskFileKind {
    #[default]
    Changed,
    New,
    Deleted,
    Renamed,
    /// A value this build doesn't know (a newer supervisor's). Never sent by this build.
    #[serde(other)]
    Unknown,
}

/// How a [`crate::ClientMsg::TaskBring`] went. But for `Done`, no file was touched.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum TaskBrought {
    /// The changes are in the project's files, uncommitted.
    Done { files: u32 },
    /// These of the project's files changed meanwhile where the copy's did (at most 50 named).
    Conflict { files: Vec<String> },
    /// The copy is no longer at the `tree` the user saw: look again.
    Changed,
    Failed { why: String },
    /// A value this build doesn't know (a newer supervisor's). Never sent by this build.
    #[serde(other)]
    Unknown,
}
