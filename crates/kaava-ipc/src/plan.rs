//! The Build Map's messages (the controller plan, M1.5; [`FEATURE_PLAN`]): the plan file a
//! project's lead agent keeps (`docs/BUILD-PLAN.md`, its first fenced `json` block, or
//! `docs/BUILD-PLAN.json`; MC8), read by the supervisor, read-only, and sent to the clients that
//! watch it. Kaava never writes the file. In a file of its own (as `compose.rs`), so `messages.rs`
//! holds only the variants.
//!
//! **Schema v1** (`"schema": "kaava.build-plan/1"`): `title`, `phases` (`id`, `name`, `goal`),
//! `tasks` (`id`, `phase`, `name`, `does`, `fits`, `state`, `owner`, `after`), `revisions`
//! (`at`, `by`, `summary`, `reason`). Unknown fields are ignored; a task's state the schema does not
//! name is [`TaskState::Unknown`]; a JSON error keeps the last good plan ([`PlanError`]). Nothing is
//! invented: a task with no id, phase or name is dropped and counted ([`BuildPlan::dropped`]).

use serde::{Deserialize, Serialize};

/// In [`crate::ServerMsg::Welcome`]'s `features`: the supervisor understands
/// [`crate::ClientMsg::WatchPlan`], [`crate::ClientMsg::UnwatchPlan`] and
/// [`crate::ClientMsg::PlanVersion`], and sends [`crate::ServerMsg::Plan`] and
/// [`crate::ServerMsg::PlanVersion`].
pub const FEATURE_PLAN: &str = "plan";

/// The schema line a plan file carries.
pub const PLAN_SCHEMA: &str = "kaava.build-plan/1";
/// The most projects one connection watches at once.
pub const MAX_WATCHED_PLANS: usize = 32;

/// A task's state, as the lead wrote it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskState {
    NotStarted,
    Working,
    NeedsYou,
    InReview,
    Done,
    Failed,
    /// A word the schema does not name (shown as "unknown", never guessed).
    /// Also any value this build doesn't know (a newer supervisor's): the message carrying it
    /// still parses (crate docs, "Forward compatibility").
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanPhase {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanTask {
    pub id: String,
    pub phase: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub does: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fits: Option<String>,
    pub state: TaskState,
    /// A tab's name ("S02") or a subagent's, as the lead wrote it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub after: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanRevision {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// A plan, parsed and checked (see the module docs).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildPlan {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub phases: Vec<PlanPhase>,
    pub tasks: Vec<PlanTask>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub revisions: Vec<PlanRevision>,
    /// Tasks and phases left out (no id, phase or name; a repeated id; past the caps).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub dropped: u32,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// Why the plan file could not be read; the last good plan is shown meanwhile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanError {
    /// The file's line (1-based), when the error has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    pub message: String,
}

/// A commit whose subject names a task's id (the board's evidence, MC10).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanCommit {
    pub hash: String,
    pub subject: String,
}

/// The commits that name one task, newest first: at most 20, `more` past that.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskCommits {
    pub task: String,
    pub commits: Vec<PlanCommit>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub more: u32,
}
