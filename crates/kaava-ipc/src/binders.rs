//! Project binders' messages (`docs/plans/2026-11-27-project-binders.md`, §4; [`FEATURE_BINDERS`]):
//! a project is a binder of folders, the worktrees of their repositories and the tabs working in
//! them. The supervisor keeps the binders (in `state.db`, never in a repository) and decides which
//! binder each tab is in (PB3), so every client gets the same answer. In a file of its own (as
//! `compose.rs`), so `messages.rs` holds only the variants. Times are Unix milliseconds.
//!
//! **The flow:**
//! - [`crate::ClientMsg::WatchBinders`] (once per connection) → a [`crate::ServerMsg::Binders`]
//!   (the whole list) and a [`crate::ServerMsg::Membership`] (every session the supervisor has) at
//!   once; then, on each change, the whole list again and only the membership entries that
//!   changed, at most 2 messages a second in all, none while nothing changes.
//! - [`crate::ClientMsg::SaveBinder`] → [`crate::ServerMsg::BinderSaved`] or
//!   [`crate::ServerMsg::BinderRefused`]. A folder that is another binder's root is refused
//!   `taken`, naming it (`by`); "Move it here" is the same message again with `move`.
//! - [`crate::ClientMsg::SetBinderOpen`]: opening answers [`crate::ServerMsg::BinderState`] (the
//!   binder's tabs, and its restorable sessions, as `load_state` does for a launch: Claude tabs come
//!   back ended, and Kaava never starts `claude` by itself); closing answers
//!   [`crate::ServerMsg::BinderClosed`] once its screens are saved, and releases its watches.
//! - [`crate::ClientMsg::MoveTab`] → a `membership` entry with `via: tab` (it stays there).
//! - [`crate::ClientMsg::ForgetBinder`] → [`crate::ServerMsg::BinderForgotten`], or refused
//!   `live_tab`.
//! - [`crate::ClientMsg::WatchWorktrees`] → [`crate::ServerMsg::Worktrees`] at once and on each
//!   change, read from the repositories' own files (no git run) until
//!   [`crate::ClientMsg::UnwatchWorktrees`].
//!
//! A client that doesn't list the feature (kaava-native's protocol-v1 M1) sees none of it: its
//! tabs are kept as before, by folder, and `TabRecord` is unchanged (a tab's binder comes from
//! `membership`, and the supervisor keeps it across `save_layout`).

use serde::{Deserialize, Serialize};

use crate::SessionId;

/// In [`crate::ServerMsg::Welcome`]'s `features`: the supervisor understands
/// [`crate::ClientMsg::WatchBinders`], [`crate::ClientMsg::SaveBinder`],
/// [`crate::ClientMsg::SetBinderOpen`], [`crate::ClientMsg::MoveTab`],
/// [`crate::ClientMsg::ForgetBinder`], [`crate::ClientMsg::WatchWorktrees`] and
/// [`crate::ClientMsg::UnwatchWorktrees`]. Listed only while its state database is open.
pub const FEATURE_BINDERS: &str = "binders";

/// The most binders kept, open and closed (`binders` lists them all).
pub const MAX_BINDERS: usize = 64;
/// The most folders in one binder.
pub const MAX_BINDER_ROOTS: usize = 16;
/// The most worktrees listed per repository (`more` counts the rest).
pub const MAX_WORKTREES: usize = 200;

/// One binder, in [`crate::ServerMsg::Binders`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BinderInfo {
    /// A UUID, stable.
    pub id: String,
    /// The user's name for it; absent: the primary root's folder name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Named, given another folder or closed by the user. An implicit binder is one folder seen.
    pub explicit: bool,
    /// Shown as a sidebar row; a closed one is listed only under All projects….
    pub open: bool,
    /// Its place among the open ones (absent for a closed one).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<u32>,
    /// 1 to [`MAX_BINDER_ROOTS`] folders, the primary first.
    pub roots: Vec<BinderRootInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_opened_at: Option<u64>,
}

/// One of a binder's folders.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BinderRootInfo {
    /// As the user wrote it, tidied (absolute, `\`-separated).
    pub path: String,
    /// Its repository, when the folder is one's checkout (absent: not a repository, or not read
    /// yet).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<RootRepo>,
    /// The folder is gone (it keeps its place; nothing is removed by itself).
    #[serde(default, skip_serializing_if = "is_false")]
    pub missing: bool,
}

/// A root's repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RootRepo {
    /// The common git folder (shared by every worktree of the repository).
    pub common_dir: String,
    /// The root is the main checkout (else a linked worktree).
    pub main: bool,
}

/// How a tab's binder was found (PB3's rules, first match wins).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BinderVia {
    /// Its own binder: the one it was opened from or moved to.
    Tab,
    /// The innermost root that holds its start folder.
    Root,
    /// A linked worktree of a root's repository.
    Worktree,
    /// A new implicit binder of its own folder.
    Own,
    /// A value this build doesn't know (a newer supervisor's): the message carrying it still
    /// parses, and the value is shown as not known, never guessed (crate docs, "Forward
    /// compatibility"). Never sent by this build.
    #[serde(other)]
    Unknown,
}

/// One session's binder, in [`crate::ServerMsg::Membership`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MembershipEntry {
    pub session_id: SessionId,
    pub binder_id: String,
    pub via: BinderVia,
    /// The linked worktree its folder is in (`via: worktree`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<MemberWorktree>,
}

/// The worktree a session's folder is in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemberWorktree {
    pub path: String,
    /// Absent: detached, or not known yet (before its `.git` file exists).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
}

/// Why [`crate::ClientMsg::SaveBinder`], [`crate::ClientMsg::SetBinderOpen`],
/// [`crate::ClientMsg::MoveTab`] or [`crate::ClientMsg::ForgetBinder`] changed nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BinderRefusal {
    /// The folder `path` doesn't exist.
    Missing,
    /// `path` isn't a folder (a file, or not an absolute path).
    NotAFolder,
    /// `path` is binder `by`'s folder: send again with `move` to move it here.
    Taken,
    /// Past [`MAX_BINDER_ROOTS`] folders or [`MAX_BINDERS`] binders.
    TooMany,
    /// No folder at all.
    Empty,
    /// A live tab is in it (Forget), or in the folder `path` being removed: move or end it first.
    LiveTab,
    /// No binder, or no session, of that id.
    Unknown,
}

/// A repository's worktrees, in [`crate::ServerMsg::Worktrees`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreeRepo {
    /// The binder's root that is its main checkout.
    pub root: String,
    pub common_dir: String,
    /// At most [`MAX_WORKTREES`], its linked worktrees (the main checkout is the root itself).
    pub worktrees: Vec<WorktreeEntry>,
    /// The ones past [`MAX_WORKTREES`], counted.
    pub more: u32,
    /// Entries that couldn't be read (skipped, never "fixed").
    pub unreadable: u32,
}

/// One linked worktree, read from the repository's own files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreeEntry {
    pub path: String,
    /// Its branch (absent when detached).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// The commit id when detached, else the ref (`refs/heads/<branch>`), as its `HEAD` says.
    pub head: String,
    pub detached: bool,
    pub locked: bool,
    /// Its folder is gone (git calls it prunable). Never pruned by Kaava.
    pub missing: bool,
    /// The agent that made it, by its folder (`claude-code`: under `.claude\worktrees\`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by_agent: Option<String>,
}

fn is_false(b: &bool) -> bool {
    !*b
}
