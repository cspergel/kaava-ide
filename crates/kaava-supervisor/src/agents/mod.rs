//! What the supervisor knows of the agents its tabs run (Phase 1 plan, Tasks 10 and 11): for
//! Claude Code, which conversation each Claude tab holds, read from Claude's own pid file, and
//! where that conversation's transcript is. Read-only: nothing here ever writes under Claude's
//! folder (gate E14), and a test never reads the user's real one (E10).
//!
//! One agent today, so no adapter trait yet beyond [`WorktreeHome`], the first piece of the
//! roadmap's `AgentAdapter` (the binders plan, PB12): `claude` is the adapter.

pub mod claude;

use std::path::{Path, PathBuf};

/// A worktree an agent keeps in a place of its own (the binders plan, PB12): Claude Code's
/// `<repo>\.claude\worktrees\<name>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Home {
    /// The repository the worktree belongs to (its main checkout's folder).
    pub repo: PathBuf,
    /// The worktree's folder.
    pub top: PathBuf,
    /// Its name (its folder's).
    pub name: String,
}

/// Where an agent keeps its own worktrees: the one agent-specific fact the binders' membership
/// uses (PB3's rule 3, before the worktree's `.git` file exists). Every other fact is the
/// repository's own files.
pub trait WorktreeHome {
    /// The agent's worktree that holds `folder` (absolute), if `folder` is in one, by its path
    /// alone: no file is read.
    fn worktree_home(&self, folder: &Path) -> Option<Home>;

    /// The agent's name, for a worktree it made (the `worktrees` message's `by_agent`).
    fn agent(&self) -> &'static str;
}

/// An agent that keeps no worktrees of its own.
pub struct NoHome;

impl WorktreeHome for NoHome {
    fn worktree_home(&self, _folder: &Path) -> Option<Home> {
        None
    }

    fn agent(&self) -> &'static str {
        "none"
    }
}
