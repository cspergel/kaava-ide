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
//!
//! **Schema v2** (`"schema": "kaava.build-plan/2"`; the Chief of Staff plan, §3.1): a superset of
//! v1, so a v1 reader shows a v2 plan as before. A task gains `area`, `size`, `ticket`, `branch`,
//! `context`, `model`, `effort`, `tries` and `merged`; a phase `spec`; the plan `cos` (its folder
//! and integration branch). Each is optional and absent when empty. `plan` gains `frontier`
//! ([`PlanFrontier`]), computed by the supervisor so every client agrees.
//!
//! **Change requests** (docs/plans/2026-11-29-change-requests-and-mockups.md, §3.1;
//! [`crate::cos::FEATURE_COS_CHANGES`]): still `kaava.build-plan/2`, every addition optional. A task
//! may be [`TaskState::Reopened`] or [`TaskState::Cancelled`] (an older build reads either as
//! unknown) and gains `rev`, `changes`, `split_from`, `split_into`, `mockups`, `kind` and `why`; a
//! phase `spec_rev`; the plan `changes` ([`PlanChange`]); the frontier `cancelled` and
//! `waits_on_cancelled`.

use serde::{Deserialize, Serialize};

/// In [`crate::ServerMsg::Welcome`]'s `features`: the supervisor understands
/// [`crate::ClientMsg::WatchPlan`], [`crate::ClientMsg::UnwatchPlan`] and
/// [`crate::ClientMsg::PlanVersion`], and sends [`crate::ServerMsg::Plan`] and
/// [`crate::ServerMsg::PlanVersion`].
pub const FEATURE_PLAN: &str = "plan";

/// The schema line a plan file carries.
pub const PLAN_SCHEMA: &str = "kaava.build-plan/1";
/// The schema line of a v2 plan (the Chief of Staff plan, §3.1).
pub const PLAN_SCHEMA_V2: &str = "kaava.build-plan/2";
/// A v2 plan's caps (§3.1): tasks, `after` entries and `context` entries kept.
pub const V2_TASKS_MAX: usize = 200;
pub const V2_AFTER_MAX: usize = 16;
pub const V2_CONTEXT_MAX: usize = 8;
/// The change-request plan's caps (§3.1): a task's `mockups`, a `why` (characters), the plan's
/// `changes`, each change's lists, and a change's `summary` (characters).
pub const V2_TASK_MOCKUPS_MAX: usize = 8;
pub const V2_WHY_MAX: usize = 400;
pub const V2_CHANGES_MAX: usize = 50;
pub const V2_CHANGE_IDS_MAX: usize = 64;
pub const V2_SUMMARY_MAX: usize = 400;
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
    /// ([`crate::cos::FEATURE_COS_CHANGES`]) Started, in review or merged work that a change
    /// request changes: like `not_started` for the frontier (Ready when every `after` is `done`),
    /// never Merged; its old `merged` stays as evidence.
    Reopened,
    /// ([`crate::cos::FEATURE_COS_CHANGES`]) No longer wanted (or re-split): never Ready, never
    /// counted as done, in neither the phase's done nor its total.
    Cancelled,
    /// A word the schema does not name (shown as "unknown", never guessed).
    /// Also any value this build doesn't know (a newer supervisor's): the message carrying it
    /// still parses (crate docs, "Forward compatibility").
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanPhase {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal: Option<String>,
    /// v2: the spec this phase builds (`docs/cos/<slug>/spec.md`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spec: Option<String>,
    /// ([`crate::cos::FEATURE_COS_CHANGES`]) The spec's current revision, as the plan says it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spec_rev: Option<u32>,
}

/// A v2 task's kind (the change-request plan, §3.1): a build ticket (what an absent `kind` means)
/// or a look-only design pass (§2.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskKind {
    Build,
    /// Make the named screens match their mockups; no behaviour changes.
    DesignPass,
    /// A kind the schema does not name (forward-compatible).
    #[serde(other)]
    Unknown,
}

/// A change request's kind, as the lead wrote it (only the prompt's wording differs).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    Feature,
    Design,
    ScopeCut,
    Other,
    /// A word the schema does not name (forward-compatible).
    #[serde(other)]
    Unknown,
}

/// Where a change request stands. The plan's own entry says `replanning`, `applied` or
/// `declined`; the `cos` message's [`crate::cos::ChangeEntry`] may also say `waiting` (its
/// `change_plan` waits for the user). `sent` is the client's own (the composer's receipt, before
/// the lead has written anything): the supervisor never sends it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeState {
    Sent,
    Replanning,
    Waiting,
    Applied,
    Declined,
    /// A word the schema does not name (forward-compatible).
    #[serde(other)]
    Unknown,
}

/// A re-split ticket: `from` cancelled, `into` its new tickets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resplit {
    pub from: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub into: Vec<String>,
}

/// One entry of the plan's `changes` (§3.1): the machine record of change request `id` (`C<n>`).
/// At most [`V2_CHANGES_MAX`] entries, each list at most [`V2_CHANGE_IDS_MAX`] ids.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanChange {
    pub id: String,
    /// As written (RFC 3339).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<ChangeKind>,
    /// At most [`V2_SUMMARY_MAX`] characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// The spec revision it produced.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rev: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<ChangeState>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reopened: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub added: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cancelled: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub resplit: Vec<Resplit>,
    /// The mockup files it brought, as the lead wrote them (`mockups/2026-11-29-themes.png`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mockups: Vec<String>,
    /// The lead's human record (`<goal folder>/changes/C1.md`), relative to the project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record: Option<String>,
}

/// A task whose `after` names a cancelled task: Blocked on it until the lead rewrites the edge
/// ("waits on cancelled T07"). Kaava never drops the edge itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaitsOnCancelled {
    pub id: String,
    pub on: String,
}

/// A v2 task's size (§3.1): S is under an hour of one agent's work, M one context window, L should
/// be split.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TaskSize {
    S,
    M,
    L,
    /// A size the schema does not name (forward-compatible).
    #[serde(other)]
    Unknown,
}

/// A v2 plan's Chief of Staff block (§3.1): the goal's folder and its integration branch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanCos {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub integration: Option<String>,
}

/// A task that is `not_started` with an `after` not yet `done`: the tickets it waits on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockedTask {
    pub task: String,
    pub waits: Vec<String>,
}

/// An `after` that names no task of the plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DanglingAfter {
    pub task: String,
    pub after: String,
}

/// One area's width (a v2 task's `area`; absent: the tasks with none): its tasks, and the most of
/// them on one level of the graph (the widest ready frontier it can reach).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AreaWidth {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub area: Option<String>,
    pub tasks: u32,
    pub widest: u32,
}

/// The graph's frontier (§2.4), computed by the supervisor: **Ready** is `not_started` with every
/// `after` `done` (never written by the lead); **Blocked** names what it waits on. A cycle is
/// reported once (its tasks, in order) and its tasks are never Ready; a dangling `after` is named
/// (its task is blocked on it); a repeated id is named. Nothing is invented.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanFrontier {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ready: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocked: Vec<BlockedTask>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cycles: Vec<Vec<String>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dangling: Vec<DanglingAfter>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub duplicates: Vec<String>,
    /// Per area, in the order areas first appear.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub areas: Vec<AreaWidth>,
    /// L-sized tasks (the shaper flags them: to be split).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub large: Vec<String>,
    /// ([`crate::cos::FEATURE_COS_CHANGES`]) Cancelled tasks, in plan order: never Ready, never done.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cancelled: Vec<String>,
    /// ([`crate::cos::FEATURE_COS_CHANGES`]) Each `after` edge onto a cancelled task.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waits_on_cancelled: Vec<WaitsOnCancelled>,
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
    // ---- v2 (the Chief of Staff plan, §3.1): each absent when empty ----
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub area: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<TaskSize>,
    /// The ticket file, relative to the project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ticket: Option<String>,
    /// The implementer's branch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// The context pack sections it reads first (`interfaces#cache`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub context: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// As the lead wrote it (`medium`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tries: Option<u32>,
    /// The merge commit into the integration branch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merged: Option<String>,
    // ---- change requests (the change-request plan, §3.1; FEATURE_COS_CHANGES): each absent when empty ----
    /// The spec revision the ticket was last written for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rev: Option<u32>,
    /// The change requests that touched it (`C1`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub split_from: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub split_into: Vec<String>,
    /// The screens whose mockups decide its look (at most [`V2_TASK_MOCKUPS_MAX`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mockups: Vec<String>,
    /// Absent: a build ticket.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<TaskKind>,
    /// Why it was cancelled (at most [`V2_WHY_MAX`] characters).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

impl PlanTask {
    /// A task with its id, phase, name and state, and nothing else.
    pub fn new(id: impl Into<String>, phase: impl Into<String>, name: impl Into<String>, state: TaskState) -> Self {
        PlanTask {
            id: id.into(),
            phase: phase.into(),
            name: name.into(),
            does: None,
            fits: None,
            state,
            owner: None,
            after: Vec::new(),
            area: None,
            size: None,
            ticket: None,
            branch: None,
            context: Vec::new(),
            model: None,
            effort: None,
            tries: None,
            merged: None,
            rev: None,
            changes: Vec::new(),
            split_from: None,
            split_into: Vec::new(),
            mockups: Vec::new(),
            kind: None,
            why: None,
        }
    }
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
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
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
    /// v2: the plan's `schema` was [`PLAN_SCHEMA_V2`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub v2: bool,
    /// v2: the Chief of Staff's folder and integration branch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cos: Option<PlanCos>,
    /// Task ids that were repeated (the later ones were dropped and counted).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub duplicates: Vec<String>,
    /// ([`crate::cos::FEATURE_COS_CHANGES`]) The change requests, as the lead recorded them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<PlanChange>,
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