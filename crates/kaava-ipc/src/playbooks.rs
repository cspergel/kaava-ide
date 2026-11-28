//! Playbooks and their runs (the controller plan, M2.1-M2.3; [`FEATURE_PLAYBOOKS`]). A playbook is
//! a short list of composer sends (MC11); a run of one only says which step is ready, with the
//! evidence for it (MC12). **It never types:** a ready step's Send fills the composer with its To,
//! Mode and text, and the user's Enter sends it as any message (`compose`, MC2 and MC3 unchanged),
//! with the id [`StepState::compose_id`] so the supervisor links the send to its step. In a file of
//! its own (as `compose.rs`), so `messages.rs` holds only the variants.
//!
//! **The flow:** [`crate::ClientMsg::RunCheck`] (the preview: every recipient resolved, every
//! refusal named, the shared-copy warning; starts nothing) → [`crate::ServerMsg::RunPlan`];
//! [`crate::ClientMsg::RunStart`] (types nothing) → [`crate::ServerMsg::Run`]; a step to a new tab
//! first [`crate::ClientMsg::RunSpawn`] (exactly `claude`, or `claude --worktree <name>`), then the
//! composer's message to it, held until the tab is linked and Idle (MC7). The run's state goes to
//! every [`crate::ClientMsg::WatchRuns`] connection on each change.
//!
//! Every enum the supervisor sends here that only describes something ([`StepStateKind`],
//! [`EvidenceKind`], [`Effort`], [`RunEndReason`]) is forward-compatible (crate docs); the
//! refusals ([`StepRefusalReason`], [`RunRefusal`]) and [`StepMode`] (what fills the composer)
//! stay strict.

use serde::{Deserialize, Serialize};

use crate::{PermissionMode, SessionId};

/// In [`crate::ServerMsg::Welcome`]'s `features` (only with [`crate::FEATURE_PERSIST`]: runs and
/// saved playbooks are rows in `state.db`): the supervisor understands the playbook and run
/// messages of this file.
pub const FEATURE_PLAYBOOKS: &str = "playbooks";

/// The schema line every playbook carries.
pub const PLAYBOOK_SCHEMA: &str = "kaava.playbook/1";
/// The most steps a playbook has.
pub const MAX_STEPS: usize = 6;
/// The most recipients one step names.
pub const MAX_STEP_RECIPIENTS: usize = 4;
/// The most new tabs (plain or isolated) one run starts.
pub const MAX_RUN_NEW_TABS: usize = 4;
/// The longest step text, in characters.
pub const MAX_STEP_TEXT: usize = 4000;
/// The most saved playbooks.
pub const MAX_SAVED_PLAYBOOKS: usize = 64;
/// The longest goal, in characters.
pub const MAX_GOAL: usize = 2000;
/// The longest playbook name, in characters.
pub const MAX_PLAYBOOK_NAME: usize = 80;
/// The largest playbook text a client may send, in bytes.
pub const MAX_PLAYBOOK_BYTES: usize = 64 * 1024;

/// A step's Mode: the composer's template (MC4), never a Claude setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepMode {
    Ask,
    /// "Plan first".
    Plan,
    Delegate,
    Review,
}

/// The Opus effort a step suits (MC16): shown as "suits /effort high", a hint only. Kaava never
/// types `/effort` or `/model` and never adds a flag for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Effort {
    Low,
    Medium,
    High,
    /// Claude Code's `xhigh` (code.claude.com/docs/en/model-config: Opus 5.5 takes low to max).
    Xhigh,
    Max,
    /// A value this build doesn't know (crate docs, "Forward compatibility"). Never sent.
    #[serde(other)]
    Unknown,
}

/// One step of a playbook as saved (`kaava.playbook/1`): `to` is `lead`, `step:<id>`, `pick`,
/// `new` or `new_isolated`; `when` is `now`, `finished:<id>`, `approved:<id>` or
/// `tasks:<id>,<id>…`. `count` (1-4) for the new ones; `root` a binder root's folder; `profile`
/// a launch profile's id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaybookStep {
    pub id: String,
    pub to: String,
    pub mode: StepMode,
    pub effort: Effort,
    pub when: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// The model it suits (an alias such as `opus`, or a model's name): a new tab starts with it in
    /// its environment (`ANTHROPIC_MODEL`, as a launch profile sets one); to a running tab, a hint.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Its new tabs' subagents' model and effort (Team Builder, "Decided 2026-11-27"): Claude
    /// Code's `CLAUDE_CODE_SUBAGENT_MODEL` and `CLAUDE_CODE_SUBAGENT_EFFORT`, in the environment only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subagent_model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subagent_effort: Option<Effort>,
    /// Its new tabs use the team's approved subagent files ([`TeamSpec::agent_files`]): their
    /// effort is the project's `effortLevel`, so `CLAUDE_CODE_EFFORT_LEVEL` is taken out (it would
    /// beat every subagent file's own `effort`). New tabs only.
    #[serde(default, skip_serializing_if = "is_false")]
    pub agent_files: bool,
}

/// A playbook, as [`crate::ServerMsg::Playbooks`] lists it. `builtin`: one of the supervisor's own
/// (read-only; Studio duplicates it). `updated`: Unix ms (0 for a built-in). `project`: the folder
/// a saved one is scoped to (Studio's Save, "Decided 2026-11-27"), absent for one any project offers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaybookInfo {
    pub id: String,
    pub name: String,
    pub steps: Vec<PlaybookStep>,
    pub builtin: bool,
    pub updated: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// The team it was made from in Team Builder (a saved team: its tree, read back into the sheet).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team: Option<Box<TeamSpec>>,
}

// ---- Teams (Team Builder, "Decided 2026-11-27 (the user): Team Builder and the Opus team preset") ----
//
// A team is a tree the user draws: the lead at its root, team leads under it (each labelled by the
// user), and each one's subagents (labelled too), with a model and effort per node and two limits.
// Kaava turns it into a playbook (a run of the M2 runner): the lead's new tab, each team lead's own
// tab where the user chose one, and an interview prompt the user's Enter sends to the lead. Kaava
// never turns on agent teams. A team lead without a tab of its own is a subagent the lead starts,
// as the lead's instructions ask; Kaava writes subagent definitions for them only when the user
// opts in and approves the exact files (`agent_files`, "Decided 2026-11-28").

/// The schema line of a `kaava-team` block (Describe).
pub const TEAM_SCHEMA: &str = "kaava.team/1";
/// The most team leads under the lead.
pub const MAX_TEAM_LEADS: usize = 6;
/// The most team leads in tabs of their own (with the lead's tab, a run's [`MAX_RUN_NEW_TABS`]).
pub const MAX_TEAM_TABS: usize = MAX_RUN_NEW_TABS - 1;
/// The most subagents a node lists.
pub const MAX_TEAM_SUBAGENTS: usize = 8;
/// The longest label, in characters.
pub const MAX_TEAM_LABEL: usize = 40;
/// The most agents a team may send out (its `total` limit).
pub const MAX_TEAM_AGENTS: u16 = 99;

/// One node of the tree: the lead, or a team lead. `model` and `effort` are its own tab's (or, for a
/// team lead without a tab, what the lead is asked to start it with); `subagent_model` and
/// `subagent_effort` its subagents' defaults; `subagents` their labels, and `picks` each one's own
/// model and effort (by index; used through the team's approved subagent files).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamNode {
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<Effort>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subagent_model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subagent_effort: Option<Effort>,
    #[serde(default)]
    pub subagents: Vec<String>,
    /// Subagent `i`'s own model and effort at index `i` (shorter, or a field absent: the node's
    /// `subagent_model` and `subagent_effort`). Never longer than `subagents`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub picks: Vec<SubagentPick>,
    /// A team lead in a Claude tab of its own (the lead always is one).
    #[serde(default, skip_serializing_if = "is_false")]
    pub tab: bool,
    /// That tab in a worktree of its own (`claude --worktree <name>`, the radar's Isolate path).
    #[serde(default, skip_serializing_if = "is_false")]
    pub worktree: bool,
    /// The Chief of Staff's role (§4): which body its agent file gets. Absent: today's generic body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<crate::cos::CosRole>,
    /// Accepted brief tweaks (§2.7): an addendum to its role body, through the agent-files approval.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    /// ([`crate::cos::FEATURE_SMART`]) A team lead's models (Part S): absent or Fixed is the
    /// default; Smart writes the routing brief into its file, its implementers' files at
    /// `model: inherit` with no effort, and its tier files. Only a team lead without a tab, in a
    /// team with agent files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub models: Option<crate::cos::LeadModels>,
    /// ([`crate::cos::FEATURE_SMART`]) A Smart lead's token budget (absent: none), shown against
    /// its spend with the 80 % and 100 % marks. Kaava never intervenes by typing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub budget: Option<u64>,
    /// ([`crate::cos::FEATURE_SMART`]) A Smart lead's model allowlist, in its brief only (no
    /// settings key): aliases of [`crate::cos::SMART_MODELS`]. Empty:
    /// [`crate::cos::SMART_DEFAULT_MODELS`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allowed: Vec<String>,
}

/// One subagent's own model and effort (Team Builder's per-agent pickers, "Decided 2026-11-28").
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubagentPick {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<Effort>,
    /// The Chief of Staff's role (§4) of this subagent: which body its agent file gets (the
    /// architect's model is [`TeamSpec::architect`]'s). Absent: today's generic body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<crate::cos::CosRole>,
    /// Accepted brief tweaks (§2.7) for this subagent: an addendum to its role body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
}

/// The team's limits: the most agents it sends out in all, and the most running at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamLimits {
    pub total: u16,
    pub parallel: u16,
}

/// A team as Team Builder draws it (and a `kaava-team` block holds, with `schema`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamSpec {
    pub name: String,
    pub lead: TeamNode,
    #[serde(default)]
    pub teams: Vec<TeamNode>,
    pub limits: TeamLimits,
    /// The user opted in to per-agent models (`crate::agent_files`): its subagents are the
    /// approved files in `.claude/agents/kaava/`, and its tabs start without
    /// `CLAUDE_CODE_EFFORT_LEVEL`. Off: today's environment-only team.
    #[serde(default, skip_serializing_if = "is_false")]
    pub agent_files: bool,
    /// The Chief of Staff's architect (§2.3a): Opus at high or above, or Fable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub architect: Option<crate::cos::ArchitectPick>,
    /// The leeway dial (§2.10), written into the briefs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leeway: Option<crate::cos::Leeway>,
    /// The Chief of Staff's goal this team builds (its folder, the integration branch, the
    /// heartbeat): what the role bodies' placeholders are filled with. Any `role` needs it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cos: Option<crate::cos::CosTeam>,
}

/// One variable a new tab's model and effort set (`value`) or take out (`value` absent: Claude
/// Code's `CLAUDE_CODE_EFFORT_LEVEL` would also put its subagents at that level), as the preview
/// says it: exactly what the spawn applies, from one merge (`profiles::tab_vars`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnvLine {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
}

/// A tab the user picked in the preview for a `pick` step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunPick {
    pub step: String,
    pub session_id: SessionId,
}

/// An isolated session's worktree, as planned: `.claude/worktrees/<name>` on `worktree-<name>`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IsolatedName {
    pub name: String,
    pub branch: String,
}

/// A new tab a step starts: in folder `root`, with launch profile `profile` (its id; absent: the
/// project's default), isolated (`claude --worktree <name>`) when `isolated` is there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewTab {
    pub root: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub isolated: Option<IsolatedName>,
}

/// One recipient of a planned step: an existing tab (`session_id`, with its permission mode when
/// its transcript has shown one: MC20, shown, never switched) or a new tab (`new`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recipient {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<SessionId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new: Option<NewTab>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission_mode: Option<PermissionMode>,
}

/// Why a step can't be sent as planned (MC14). Strict: a client shows it as told.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepRefusalReason {
    /// No live Claude tab in this project to be its lead.
    NoLead,
    /// A `pick` step with no tab picked.
    NoPick,
    /// The tab named is no Claude tab (a shell: text there runs commands).
    NotClaude,
    /// The tab's agent can't take the composer's messages (`caps.composer`).
    NoComposer,
    /// The tab named has ended (or isn't there any more).
    Ended,
    /// A `step:<id>` whose step has no recipient to give.
    NoRecipient,
    /// More new tabs than a run may start ([`MAX_RUN_NEW_TABS`]).
    TooManyNewTabs,
    /// An isolated session needs a git repository.
    NotARepo,
    /// `worktree.rs`'s preflight: a network folder.
    Network,
    /// `worktree.rs`'s preflight: a OneDrive or Dropbox folder (`detail` names it).
    Synced,
    /// `worktree.rs`'s preflight: the worktree's folder would be too long.
    TooLong,
    /// No free worktree name.
    NoName,
    /// The launch profile named is gone.
    NoProfile,
}

/// A step's refusal and its detail (a preflight's words, a profile's name).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepRefusal {
    pub reason: StepRefusalReason,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// One step of the preview ([`crate::ServerMsg::RunPlan`]): its recipients resolved, its text with
/// `{goal}` put in, and why it can't be sent, if it can't.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlannedStep {
    pub id: String,
    pub to: Vec<Recipient>,
    pub mode: StepMode,
    pub effort: Effort,
    pub when: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<StepRefusal>,
    /// The model it suits ([`PlaybookStep::model`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Its subagents' ([`PlaybookStep::subagent_model`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subagent_model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subagent_effort: Option<Effort>,
    /// For a step that starts new tabs: the model and effort variables they start with, over the
    /// user's environment and the profile's (the project's setting and the step's, merged).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub env: Vec<EnvLine>,
}

/// The shared-copy warning (MC15): steps that may run at once in tabs sharing one copy, at least
/// one of them not a Review. A warning only: [`crate::ClientMsg::RunStart`]'s `isolate_steps`
/// gives each its own copy for this run, on the user's click.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedCopy {
    pub steps: Vec<String>,
    pub worktree: String,
}

/// Where one step of a run stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepStateKind {
    /// Its condition isn't met yet (Send anyway stays the user's).
    Waiting,
    /// Its condition is met: `evidence` says by what.
    Ready,
    /// Sent to at least one of its tabs; not every one has finished.
    Sent,
    /// Every tab it was sent to started it, ended its turn, and has no subagent running.
    Finished,
    /// Every tab it was sent to was Approved (RV6) after it was sent.
    Approved,
    Skipped,
    /// One of its tabs is held (Hold, CR5): Send is off until Release.
    Held,
    /// It can't be sent as planned: `refused` says why.
    Refused,
    /// A value this build doesn't know (crate docs, "Forward compatibility"). Never sent.
    #[serde(other)]
    Unknown,
}

/// What made a step ready.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceKind {
    /// `now`: ready from the start.
    Now,
    /// `finished:<id>`: that step's tabs ended their turns, no subagent running.
    TurnEnd,
    /// `approved:<id>`: that step's tabs were Approved after it was sent.
    Approved,
    /// `tasks:…`: the plan file, read whole, says each named task is done.
    Tasks,
    /// `questions_done:<id>`: that step's tab wrote a `kaava-questions` block with `"done": true`
    /// after the send (the Chief of Staff's interview, §2.8).
    Questions,
    /// `team_approved`: the user approved the team's agent files after the run started.
    TeamApproved,
    /// `reviews_read`: both review files of the team's goal folder were read.
    Reviews,
    /// A value this build doesn't know (crate docs, "Forward compatibility"). Never sent.
    #[serde(other)]
    Unknown,
}

/// The evidence for a ready step: what, when (Unix ms), and in words ("S01's turn ended; no
/// subagents running").
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Evidence {
    pub kind: EvidenceKind,
    pub at: u64,
    pub detail: String,
}

/// One step of a run, as [`crate::ServerMsg::Run`] says it. `sessions`: its tabs (those it was sent
/// to once sent). `compose_id`: the id its `compose` must carry for the run to see it sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepState {
    pub id: String,
    pub state: StepStateKind,
    pub sessions: Vec<SessionId>,
    pub to: String,
    pub mode: StepMode,
    pub effort: Effort,
    pub when: String,
    pub text: String,
    pub compose_id: String,
    /// New tabs it starts (0: none), and whether they are started yet.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub new_tabs: u8,
    #[serde(default, skip_serializing_if = "is_false")]
    pub spawned: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ready_since: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence: Option<Evidence>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<StepRefusal>,
    /// The model it suits ([`PlaybookStep::model`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

/// The one-time retarget question (MC15): tab `from` was isolated into `to`; steps `steps` still
/// name `from`. Asked once; answered by [`crate::ClientMsg::RunRetarget`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RetargetAsk {
    pub from: SessionId,
    pub to: SessionId,
    pub steps: Vec<String>,
}

/// A run (one active per project, MC19): its playbook's name, the goal, and its steps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunInfo {
    pub run_id: String,
    pub project: String,
    pub name: String,
    pub goal: String,
    pub started_at: u64,
    pub steps: Vec<StepState>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub asks: Vec<RetargetAsk>,
}

/// Why a run ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunEndReason {
    /// Every step finished, was approved, skipped or refused.
    Done,
    /// The user ended it ([`crate::ClientMsg::RunEnd`]).
    Ended,
    /// Clear all.
    Cleared,
    /// Kept past the retention period (MC19: 7 days).
    Expired,
    /// A value this build doesn't know (crate docs, "Forward compatibility"). Never sent.
    #[serde(other)]
    Unknown,
}

/// Why a run message did nothing. Strict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunRefusal {
    /// The project already has an active run (MC19: one per project).
    OneActiveRun,
    /// No preview with that id (it was started already, or never made).
    NoPlan,
    /// No active run with that id.
    NoRun,
    /// No step with that id in the run.
    NoStep,
    /// The step can't take that change (it was sent, skipped or refused; or it starts no tab).
    StepDone,
    /// The step's tabs are started already.
    Spawned,
    /// A tab the change names isn't a live Claude tab.
    BadTab,
    /// `isolate_steps` would start more than [`MAX_RUN_NEW_TABS`] new tabs.
    TooManyNewTabs,
    /// The playbook named isn't there.
    NoPlaybook,
    /// The new tab could not start (`detail` says why: a preflight, a profile, the program).
    SpawnFailed,
}

fn is_zero(n: &u8) -> bool {
    *n == 0
}

fn is_false(b: &bool) -> bool {
    !*b
}
