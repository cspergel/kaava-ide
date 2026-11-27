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
    /// Its id: in full from a supervisor that lists [`FEATURE_PLAN_FILES`] (the files a task's
    /// commits changed are asked for by it), abbreviated from an older one.
    pub hash: String,
    pub subject: String,
    /// Its commit time (Unix ms; M2.6's timeline). Absent from an older supervisor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<u64>,
}

/// The commits that name one task, newest first: at most 20, `more` past that.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskCommits {
    pub task: String,
    pub commits: Vec<PlanCommit>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub more: u32,
}

// ---- The Build Map's timeline, evidence and sources (the controller plan, M2.6-M2.8) ----

/// In [`crate::ServerMsg::Welcome`]'s `features` (M2.6): the supervisor understands
/// [`crate::ClientMsg::PlanHistory`] (answered by [`crate::ServerMsg::PlanHistory`]), and
/// `plan_version` with `rev` (a version from the plan file's git history).
pub const FEATURE_PLAN_HISTORY: &str = "plan_history";
/// In `features` (M2.7): the supervisor understands [`crate::ClientMsg::PlanTaskFiles`] (answered
/// by [`crate::ServerMsg::PlanTaskFiles`]); `plan`'s commits carry their full ids and times, and
/// `changed` says since when each task's state has been what it is.
pub const FEATURE_PLAN_FILES: &str = "plan_files";
/// In `features` (M2.8): the supervisor understands [`crate::ClientMsg::SetPlanSource`]; `plan`
/// carries `source`.
pub const FEATURE_PLAN_SOURCE: &str = "plan_source";

/// The most git versions of a plan file read ([`crate::ServerMsg::PlanHistory`]; MC18, question 15).
pub const HISTORY_GIT_MAX: u32 = 50;
/// The largest git version read (bytes); a larger one is skipped and counted.
pub const HISTORY_BLOB_MAX: usize = 1 << 20;
/// The most files [`crate::ServerMsg::PlanTaskFiles`] lists (the rest are counted in `more`).
pub const TASK_FILES_MAX: usize = 50;

/// What a project's Build Map reads (M2.8; a per-project setting).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanSource {
    /// `docs/BUILD-PLAN.md` (its first `json` block) or `docs/BUILD-PLAN.json`: the lead's plan.
    #[default]
    BuildPlan,
    /// This repository's own `docs/plans/*.md`: task headings, done only by an "As built" note.
    KaavaPlans,
}

/// Where a version of a plan came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VersionSource {
    /// Seen by Kaava (`plan_versions`, sealed).
    Seen,
    /// From the plan file's git history (read when asked, never stored).
    GitHistory,
}

/// One version on the Build Map's timeline: when (a seen version's time, or its commit's), where
/// from, the commit (`rev`, full id) for a git version, and the tasks that first read `done` in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryVersion {
    pub at: u64,
    pub source: VersionSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rev: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub done: Vec<String>,
}

/// Since when a task's state has been what the plan says now (the time of the first version, of
/// the run of versions ending in the newest, that has it so; M2.7's "reviewed in Kaava").
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskSince {
    pub task: String,
    pub at: u64,
}

/// One file the commits naming a task changed: its path (a rename's old one too), its lines added
/// and removed over those commits (both absent: binary), and in how many of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskFile {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removed: Option<u32>,
    pub commits: u32,
}

// ---- Planning presets for an existing project (the controller plan, "Decided 2026-11-27 (the
// user): planning presets for existing projects") ----

/// In `features`: the supervisor understands [`crate::ClientMsg::PlanSurvey`] (answered by
/// [`crate::ServerMsg::PlanSurvey`]): which common planning files a project folder already has,
/// read-only, by name and size.
pub const FEATURE_PLAN_SURVEY: &str = "plan_survey";
/// The most `docs/plans/*.md` files a survey lists (the newest by name; the rest are counted).
pub const SURVEY_PLANS_MAX: usize = 12;

/// One planning file a survey found: its path relative to the folder (`/`-separated), its size in
/// bytes, and for a README the heading of its roadmap section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SurveyFile {
    pub path: String,
    pub bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
}