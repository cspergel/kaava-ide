//! Codex's own isolated sessions (the adapters plan, AP12 and Task C4): **not offered yet**.
//!
//! What its public source says (openai/codex `57b493a`): a boolean flag with no value, "Run the
//! session in a new managed Git worktree" (`utils/cli/src/shared_options.rs`), for a new
//! interactive session, `codex fork <id>` and `exec`, never `resume` (`cli/src/main.rs`); the
//! worktree goes under `<CODEX_HOME>\worktrees\<4 hex>\<repository>` (`worktree/src/settings.rs`,
//! `paths.rs`), unless the user's config names another root.
//!
//! Why it is not built:
//! - **AP12** offers it once the recording H-P1 shows it on Windows; and the worktree's folder is
//!   named at random and outside the repository, so Kaava's Isolate (a worktree named for the tab,
//!   found by its name) and the binders' membership (`agents::WorktreeHome`) can't place it
//!   without that recording.
//! - **The parity guard** `tests/parity_claude.rs` (kept unchanged) allows that flag's literal only
//!   in Claude's `worktree.rs`. Building Codex's here means widening that guard, which is the
//!   user's call, with the recording.
//!
//! So [`args`] is `None`, and "New isolated session" is not offered for Codex (`caps.isolate`
//! false).

/// Codex's arguments for an isolated session named `name`: none yet (see the module docs).
pub fn args(_name: &str) -> Option<Vec<String>> {
    None
}
