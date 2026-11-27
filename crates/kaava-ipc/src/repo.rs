//! Where a folder's repository stands ([`FEATURE_REPO`]; the Spy and status bar plan, Tasks 10-12):
//! the state the supervisor sends in [`crate::ServerMsg::Repo`], for the status bar. Every value is
//! read, never guessed: what git or the state files don't say is left out. The messages themselves
//! are [`crate::ClientMsg::WatchRepo`], [`crate::ClientMsg::UnwatchRepo`],
//! [`crate::ClientMsg::RepoView`] and [`crate::ServerMsg::Repo`].
use serde::{Deserialize, Serialize};

use crate::SessionId;

/// In [`crate::ServerMsg::Welcome`]'s `features`: the supervisor watches repositories for the
/// client, read-only (`watch_repo`, `unwatch_repo`, `repo_view`, `repo`).
pub const FEATURE_REPO: &str = "repo";

/// The most folders one connection may watch at once.
pub const MAX_WATCHED_REPOS: usize = 64;

/// A worktree's state, as of `checked_at`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoState {
    /// The worktree's root folder (the folder watched may be inside it).
    pub root: String,
    /// The branch checked out; absent when detached.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// The commit checked out, short; absent before the first commit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<String>,
    /// The branch's upstream (`origin/main`); absent when it has none (Claude Code's
    /// `worktree-<name>` branches never do).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upstream: Option<String>,
    /// Commits ahead of and behind the upstream, as of the last fetch: only with an upstream that
    /// still exists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ahead: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub behind: Option<u32>,
    /// When someone last fetched (Unix ms, `FETCH_HEAD`'s time): Kaava never fetches.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fetched_at: Option<u64>,
    pub dirty: Dirty,
    /// An operation in progress, from the state files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub op: Option<RepoOp>,
    /// Builds and test runs a tab was seen running in this worktree (none: none seen).
    #[serde(default, skip_serializing_if = "Checks::is_empty")]
    pub checks: Checks,
    /// When the status was read (Unix ms).
    pub checked_at: u64,
}

/// What `status --porcelain=v2` counts. `changed` is the number of paths listed (a file both staged
/// and modified is one), the others are per kind.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dirty {
    pub changed: u32,
    pub staged: u32,
    pub modified: u32,
    pub untracked: u32,
    pub conflicted: u32,
}

/// An operation in progress, from the worktree's git folder: `MERGE_HEAD`, `rebase-merge/` or
/// `rebase-apply/`, `CHERRY_PICK_HEAD`, `REVERT_HEAD`, and `rebase-apply/applying` (`git am`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RepoOp {
    Merge,
    Rebase,
    CherryPick,
    Revert,
    Am,
    /// A value this build doesn't know (a newer supervisor's): the message carrying it still
    /// parses, and the value is shown as not known, never guessed (crate docs, "Forward
    /// compatibility"). Never sent by this build.
    #[serde(other)]
    Unknown,
}

/// The latest build and the latest test run seen in a worktree.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checks {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build: Option<Check>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tests: Option<Check>,
}

impl Checks {
    pub fn is_empty(&self) -> bool {
        self.build.is_none() && self.tests.is_none()
    }
}

/// A run a tab made, as seen: never one Kaava ran.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Check {
    pub state: CheckState,
    /// The runner, as the classifier names it (`cargo test`, `vitest`…).
    pub runner: String,
    /// The command's first line, 80 characters at most.
    pub command: String,
    /// Counts only where the runner printed its own summary.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub passed: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<u32>,
    /// The tab that ran it.
    pub session_id: SessionId,
    /// When it started or ended (Unix ms).
    pub at: u64,
    /// The worktree changed since it ended: "before the latest changes".
    #[serde(default)]
    pub stale: bool,
}

/// A check's state. `Finished`: it ended, and nothing said whether it passed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckState {
    Running,
    Passed,
    Failed,
    Finished,
    /// A value this build doesn't know (a newer supervisor's): the message carrying it still
    /// parses, and the value is shown as not known, never guessed (crate docs, "Forward
    /// compatibility"). Never sent by this build.
    #[serde(other)]
    Unknown,
}
