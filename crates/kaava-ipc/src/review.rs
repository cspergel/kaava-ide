//! The review's messages ([`FEATURE_REVIEW`]; docs/plans/2026-11-27-review-cards-timeline.md, §4),
//! in a block of their own: the review of an agent's work (Task 3) and Approve and the review
//! marks (Task 5). Times are Unix milliseconds. Approve is Kaava's own mark: it never commits,
//! merges or pushes (N16), and runs no git. Honest only (DESIGN principle 9): counts of real
//! things; what is not known is said (`missing`, `unknown`), never guessed; "no tests seen" is
//! never "passed".
//!
//! The messages are [`crate::ClientMsg::ReviewOpen`], [`crate::ClientMsg::ReviewClose`],
//! [`crate::ClientMsg::ReviewApprove`], [`crate::ClientMsg::WatchReviews`],
//! [`crate::ServerMsg::Review`], [`crate::ServerMsg::Reviewed`] and
//! [`crate::ServerMsg::ReviewMark`].

use serde::{Deserialize, Serialize};

use crate::{Check, SessionId};

/// In [`crate::ServerMsg::Welcome`]'s `features`: the supervisor understands the review messages
/// (`review_open`, `review_close`, `review_approve`, `watch_reviews`; it sends `review`,
/// `reviewed`, `review_mark`).
pub const FEATURE_REVIEW: &str = "review";

fn is_false(b: &bool) -> bool {
    !*b
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// A session's review: what it was asked, what changed, what it ran, what may be wrong.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Review {
    pub window: ReviewWindow,
    pub asked: Asked,
    pub changes: Changes,
    /// This session's runs in the window (none: none seen, never "passed").
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checks: Vec<ReviewCheck>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub risks: Vec<Risk>,
    pub state: ReviewState,
}

/// What the review covers: since the last Approve, or the conversation's start (RV2).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewWindow {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_at: Option<u64>,
    pub to_at: u64,
    /// The commit the changes are counted from (RV4), a full object id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_kind: Option<BaseKind>,
}

/// Where the base came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BaseKind {
    /// The last Approve's `HEAD`.
    Checkpoint,
    /// The tab's `HEAD` at its spawn.
    Spawn,
    /// A `--worktree` session's `originalHeadCommit`.
    WorktreeOrigin,
    /// A value this build doesn't know (a newer supervisor's): the message carrying it still
    /// parses, and the value is shown as not known, never guessed (crate docs, "Forward
    /// compatibility"). Never sent by this build.
    #[serde(other)]
    Unknown,
}

/// What the agent was asked in the window: the first and last prompts (500 characters each),
/// and how many more. Memory only (D11).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asked {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<String>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub more: u32,
    /// Why there is nothing to read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub missing: Option<Missing>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Missing {
    /// The tab was never linked to a conversation.
    NotLinked,
    /// Its transcript is gone (Claude's cleanup, or moved and not found).
    TranscriptRemoved,
    /// A value this build doesn't know (a newer supervisor's): the message carrying it still
    /// parses, and the value is shown as not known, never guessed (crate docs, "Forward
    /// compatibility"). Never sent by this build.
    #[serde(other)]
    Unknown,
}

/// What changed since the base, and whose (RV3).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Changes {
    pub place: Place,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// Files this session's (or its subagents') edit calls named; in its own copy, every change.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub edited: Vec<FileStat>,
    /// "Also changed in this folder": no edit call of this session named them. Never claimed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub also: Vec<FileStat>,
    /// Untracked files no edit call of this session named, with their size (never read).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub untracked: Vec<Untracked>,
    /// Files past the 100 held.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub more: u32,
    /// Commits since the base.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commits: Option<u32>,
    /// Why git says nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unknown: Option<ChangesUnknown>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    /// A folder others may work in too.
    #[default]
    Shared,
    /// Its own worktree (`claude --worktree`, Kaava's isolated session).
    OwnCopy,
    /// A value this build doesn't know (a newer supervisor's): the message carrying it still
    /// parses, and the value is shown as not known, never guessed (crate docs, "Forward
    /// compatibility"). Never sent by this build.
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangesUnknown {
    NoRepository,
    /// No commit to count from (no Approve, no `HEAD` at spawn, no worktree origin).
    NoBase,
    GitFailed,
    /// A value this build doesn't know (a newer supervisor's): the message carrying it still
    /// parses, and the value is shown as not known, never guessed (crate docs, "Forward
    /// compatibility"). Never sent by this build.
    #[serde(other)]
    Unknown,
}

/// One file's change.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileStat {
    /// Relative to the worktree's root, `/`-separated.
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removed: Option<u32>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub binary: bool,
    /// Its whole change is line endings (RV5: flagged, never fixed).
    #[serde(default, skip_serializing_if = "is_false")]
    pub eol_only: bool,
    /// Other sessions that edited it in this folder (the radar's touch index).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub also_by: Vec<SessionId>,
    /// Other sessions that edited the same path in another worktree.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub also_elsewhere: Vec<SessionId>,
    /// Untracked: new, no line counts.
    #[serde(default, skip_serializing_if = "is_false")]
    pub new: bool,
    /// The subagent whose edit call named it last (absent: the lead, or not known).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub child: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Untracked {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
}

/// A run this session made in the window, with the edit calls after it ("stale: N edits after
/// the run").
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewCheck {
    #[serde(flatten)]
    pub check: Check,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub edits_after: u32,
}

/// Something that may be wrong, with its evidence (§2.4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Risk {
    pub kind: RiskKind,
    pub text: String,
    /// What it was seen in, and its limits.
    pub evidence: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sessions: Vec<SessionId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RiskKind {
    Conflict,
    Operation,
    BackgroundLost,
    ToolInterrupted,
    ChildFailed,
    AlsoEdited,
    AlsoElsewhere,
    EditedShared,
    NoChecksAfterEdit,
    ChecksFailed,
    EolOnly,
    StashChanged,
    Uncommitted,
    /// A value this build doesn't know (a newer supervisor's): the message carrying it still
    /// parses, and the value is shown as not known, never guessed (crate docs, "Forward
    /// compatibility"). Never sent by this build.
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewState {
    Done,
    Ended,
    Reviewed,
    ChangesAsked,
    /// A value this build doesn't know (a newer supervisor's): the message carrying it still
    /// parses, and the value is shown as not known, never guessed (crate docs, "Forward
    /// compatibility"). Never sent by this build.
    #[serde(other)]
    Unknown,
}
