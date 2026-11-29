//! The Chief of Staff's messages (docs/plans/2026-11-28-chief-of-staff-teams.md, §3 and §5;
//! [`FEATURE_COS`]): what the supervisor reads, read-only, from the Chief of Staff's folder
//! (`docs/cos/` by default; the spec, the tickets, the leads' report files, the reviews, the
//! project log, the context pack and the retros' offers), and the questions panel's reader. In a
//! file of its own (as `compose.rs`), so `messages.rs` holds only the variants.
//!
//! **Kaava writes nothing in the folder** (R3): every file there is a Claude agent's, in the user's
//! sessions. Kaava's own settings (the folder, the leeway level, the heartbeat, the dismissed
//! offers, the Effect figures) are rows in `state.db`.
//!
//! **Lateness is never a timer** (CS5, CS10): a lead's [`LeadReport::state`] is computed when the
//! message is built, and a client recomputes it from [`LeadReport::last_at`] when it renders.
//!
//! Every enum here the supervisor sends that only describes something ([`ReportKind`] (its unknown
//! is `other`), [`ReportState`], [`Severity`], [`TicketIssue`], [`Freshness`], [`OfferKind`],
//! [`OfferSource`], [`OfferTrigger`]) is forward-compatible (crate docs). [`Leeway`] and
//! [`CosRole`] stay strict: each decides what a brief says (what waits for the user, which body a
//! role's file gets), so an unknown one is never guessed.

use serde::{Deserialize, Serialize};

use crate::SessionId;

/// In [`crate::ServerMsg::Welcome`]'s `features` (only with [`crate::FEATURE_PERSIST`]: the
/// folder, the level and the dismissals are rows in `state.db`): the supervisor understands
/// [`crate::ClientMsg::CosFolder`], [`crate::ClientMsg::SetCosFolder`],
/// [`crate::ClientMsg::WatchCos`], [`crate::ClientMsg::UnwatchCos`],
/// [`crate::ClientMsg::QuestionsReply`] and [`crate::ClientMsg::OfferDismiss`]; `plan` carries the
/// v2 task fields and `frontier`.
pub const FEATURE_COS: &str = "cos";

/// In [`crate::ServerMsg::Welcome`]'s `features`, with [`FEATURE_COS`] (the E2E fixes of
/// 2026-11-28): a Chief of Staff lead working in its own worktree (`claude --worktree`) is followed
/// there. [`crate::ClientMsg::WatchCos`] reads the plan and the folder in the worktree of the first
/// lead tab that has one ([`CosState::root`]), and [`crate::ClientMsg::AgentFilesPreview`] takes the
/// team's `lead`, whose worktree gets the same approved agent files
/// ([`crate::agent_files::AgentFilesPreview::mirror`]), on the same Approve and Undo.
pub const FEATURE_COS_WORKTREE: &str = "cos_worktree";

/// The folder when the project has none set (§3.0), relative to the project, `/`-separated.
pub const DEFAULT_FOLDER: &str = "docs/cos";
/// The fence of the interview's block (§3.3), in the lead's reply.
pub const QUESTIONS_FENCE: &str = "```kaava-questions";
/// The fence of a reviewer's block, in `reviews/*.md`.
pub const REVIEW_FENCE: &str = "```kaava-review";
/// The fence of a retro's offer, in `log/retros/*.md`.
pub const OFFER_FENCE: &str = "```kaava-offer";
/// The most questions a round holds, and the longest one (characters).
pub const MAX_QUESTIONS: usize = 12;
pub const MAX_QUESTION_CHARS: usize = 600;
/// The most findings a review keeps (the rest are counted in [`CosReview::more`]).
pub const MAX_FINDINGS: usize = 40;
/// The most report lines [`LeadReport::recent`] carries, newest last.
pub const MAX_RECENT_REPORTS: usize = 20;
/// The longest report `outcome` kept (characters; longer ones end with `…`).
pub const MAX_OUTCOME_CHARS: usize = 400;
/// The heartbeat's default and its floor, in minutes (question 7): a lead is late after twice it.
pub const HEARTBEAT_MINUTES: u32 = 10;
pub const HEARTBEAT_MIN_MINUTES: u32 = 5;
/// The most projects one connection watches at once.
pub const MAX_WATCHED_COS: usize = 8;
/// The most leads a [`crate::ClientMsg::WatchCos`] names.
pub const MAX_LEAD_TABS: usize = 16;
/// Runs a leeway level needs before its Effect figures are shown (CS13).
pub const EFFECT_MIN_RUNS: u32 = 2;

/// How much the architect and the leads may decide alone (§2.10), as written into their briefs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Leeway {
    /// 1 · Ask: the user approves the spec, the tickets, the team, then each phase's start.
    Ask,
    /// 2 · Plan, then go (the default once raised; question 9).
    Plan,
    /// 3 · Goal-level.
    Goal,
}

impl Leeway {
    /// The report kinds that wait for the user's Acknowledge at this level (§2.10's table).
    pub fn waiting(self) -> &'static [ReportKind] {
        use ReportKind as K;
        match self {
            Leeway::Ask => &[K::Replan, K::Scope, K::Reroute, K::Budget, K::Outside, K::Phase],
            Leeway::Plan => &[K::Scope, K::Budget, K::Outside],
            Leeway::Goal => &[K::Budget, K::Outside],
        }
    }

    /// Whether a line of kind `kind` waits for the user at this level (`budget` always does).
    pub fn waits(self, kind: ReportKind) -> bool {
        self.waiting().contains(&kind)
    }
}

/// A report line's kind (§3.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReportKind {
    Started,
    Done,
    Failed,
    Blocked,
    Retry,
    NeedsYou,
    Heartbeat,
    Budget,
    Final,
    // The leeway kinds (§2.10).
    Replan,
    Scope,
    Reroute,
    Outside,
    Phase,
    /// A kind this build doesn't know, the lead's or a newer supervisor's: shown as "other".
    #[serde(other)]
    Other,
}

/// One agent a lead started, as its report line says (`spawned`; Part S reads it too).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Spawned {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ticket: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// `pass`, `fail` or `retried`, as the lead wrote it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tries: Option<u32>,
    /// What the lead knows from its Agent tool's result; absent when it doesn't.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens: Option<u64>,
}

/// A lead's spend so far, as it reports it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Spend {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens: Option<u64>,
    /// An estimate (the lead said so, or it gave no figure).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub est: bool,
}

/// One line of a lead's report file (§3.4), as read: in memory only, never stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportLine {
    /// The line's `at` (Unix ms); absent when it is missing or no RFC 3339 time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<u64>,
    pub kind: ReportKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ticket: Option<String>,
    /// Outcome first, at most [`MAX_OUTCOME_CHARS`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub decisions: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub running: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub out: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spawned: Vec<Spawned>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spend: Option<Spend>,
    /// The line's id (unique per lead): what `ack <id>` names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// The line waits for the user's Acknowledge (only from a line that says `"ack": true`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ack: bool,
    /// The project's leeway level says this kind waits, and the line doesn't: it went ahead
    /// without the user's Acknowledge (shown, never hidden; CS13).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mismatch: bool,
}

/// Whether a lead's reports are up to date (§2.4, "Stale or missing reports").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReportState {
    /// A line within twice the heartbeat, or nothing is running.
    Fresh,
    /// No line for twice the heartbeat while the lead's tab is Working or its tickets are working.
    Late,
    /// No report file (or no whole line) yet.
    #[serde(rename = "none")]
    NoReports,
    /// The lead's tab ended or went Idle with its tickets still working, and no `final` line.
    EndedNoFinal,
    #[serde(other)]
    Unknown,
}

/// One lead's report file, as read (§3.4): its latest lines, its counts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeadReport {
    /// The lead's name: the file's (`reports/<lead>.jsonl`), or a plan task's `owner`.
    pub lead: String,
    /// The file, relative to the project (`/`-separated); absent when there is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// The newest line's time (Unix ms).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_at: Option<u64>,
    pub state: ReportState,
    /// From the newest line that carries them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub running: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub out: Option<u32>,
    /// A `final` line was read.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub final_seen: bool,
    /// The newest lines, at most [`MAX_RECENT_REPORTS`], oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recent: Vec<ReportLine>,
    /// Lines skipped (not JSON, no kind, too long), counted, never guessed.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub bad_lines: u32,
    /// ([`FEATURE_SMART`]) What the lead started, over its whole file, as its `spawned` entries
    /// say: absent when it has reported none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spend: Option<LeadSpend>,
}

/// What is wrong with a ticket file's front matter (flagged, never fixed).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TicketIssue {
    /// No front matter, or no `id` in it.
    NoId,
    /// Its id is no task of the plan.
    NotInPlan,
    /// The plan's task that names this file has another id.
    IdDiffers,
    /// Larger than 64 KiB: not read.
    TooLarge,
    #[serde(other)]
    Unknown,
}

/// One ticket file (`tickets/NN-slug.md`; §3.2): its front matter's id, and its `## Report`'s
/// pack citations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CosTicket {
    /// Relative to the project, `/`-separated.
    pub file: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue: Option<TicketIssue>,
    /// The `## Report` section has text.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub report: bool,
    /// The pack sections the report names (`interfaces#cache`, `commands`), as written.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cites: Vec<String>,
}

/// A finding's severity, as the reviewer wrote it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    High,
    Medium,
    Low,
    #[serde(other)]
    Unknown,
}

/// One finding of a `kaava-review` block, in the reviewer's order (never re-ranked).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    pub severity: Severity,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    pub text: String,
}

/// Why a fenced block was not read (it is ignored, and named).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockError {
    /// The block's line in its file (1-based), when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    pub message: String,
}

/// One axis's review file (`reviews/standards.md` or `reviews/spec.md`; §2.6).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CosReview {
    pub file: String,
    /// The file's modification time (Unix ms).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub findings: Vec<Finding>,
    /// Findings past [`MAX_FINDINGS`].
    #[serde(default, skip_serializing_if = "is_zero")]
    pub more: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// The block is missing or doesn't parse: nothing of it is shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<BlockError>,
}

/// The two axes, side by side, never merged.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CosReviews {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub standards: Option<CosReview>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spec: Option<CosReview>,
}

/// One goal's folder (`<folder>/<slug>/`; §3.0).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CosGoal {
    pub slug: String,
    /// `spec.md`, relative to the project, when it is there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spec: Option<String>,
    /// `contracts.md` is there.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub contracts: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tickets: Vec<CosTicket>,
    /// Plan tasks whose `ticket` file (under this goal) is not there.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reports: Vec<LeadReport>,
    #[serde(default)]
    pub reviews: CosReviews,
}

/// The project log's mechanical lint (§2.5): counts only, never fixed by Kaava.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogLint {
    /// `log/index.md` is there.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub index: bool,
    /// Pages (`log/*.md` but the index).
    pub pages: u32,
    /// Claim lines (`- …`) with no date.
    pub undated: u32,
    /// Pages the index doesn't list.
    pub orphans: u32,
    /// Index lines whose page is not there.
    pub dangling: u32,
    /// A `~~…~~` with no "superseded" link.
    pub unlinked_strikes: u32,
    /// Claims with "currently" or "now".
    pub present_tense: u32,
    /// Retro files (`log/retros/*.md`).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub retros: u32,
}

/// Whether a pack section's citations still hold (§2.5a).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Freshness {
    /// No file it cites changed since its `rev`.
    Fresh,
    /// A file it cites changed since its `rev` ([`PackSection::stale_files`]).
    Stale,
    /// Not checked: no `rev`, no git, or git could not say.
    Unchecked,
    #[serde(other)]
    Unknown,
}

/// One context pack section (`context/<name>.md`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackSection {
    /// The file's stem (`interfaces`).
    pub name: String,
    /// The `<!-- kaava-pack rev=… at=… -->` marker's commit and date.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rev: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    /// Claim lines.
    pub claims: u32,
    /// Distinct files its claims cite.
    pub cited: u32,
    pub freshness: Freshness,
    /// Cited files changed since `rev`, at most 20 (`stale` counts them all).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stale_files: Vec<String>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub stale: u32,
}

/// The context pack (`<folder>/context/`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackState {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sections: Vec<PackSection>,
}

/// An offer's kind (§2.7): what Accept routes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OfferKind {
    /// A role body's addendum: the agent-files preview, one Approve, Undo.
    BriefTweak,
    /// The composer, for the lead.
    Environment,
    Convention,
    #[serde(other)]
    Unknown,
}

/// Where an offer came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OfferSource {
    /// A lead's retro's `kaava-offer` block.
    Retro,
    /// Kaava's own trigger, read from evidence.
    Evidence,
    /// ([`FEATURE_SMART`]) The routing ledger: a Smart lead's choices against their outcomes.
    Ledger,
    #[serde(other)]
    Unknown,
}

/// Kaava's own triggers (§2.7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OfferTrigger {
    /// A ticket with `tries` 2 or more.
    Tries,
    /// A lead's report late.
    LateReport,
    /// A stale pack section.
    StalePack,
    /// A lead's `running` or `out` past the team's cap.
    Cap,
    /// A scout wrote outside the pack.
    ScoutOutside,
    /// ([`FEATURE_SMART`]) A routing choice the ledger has enough samples against.
    Routing,
    #[serde(other)]
    Unknown,
}

/// One offer card (dismissed ones are not sent).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offer {
    /// The block's id, or Kaava's for an evidence offer (`tries:T04`): stable, so a dismissal holds.
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    pub kind: OfferKind,
    pub source: OfferSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trigger: Option<OfferTrigger>,
    /// The role a brief tweak is for (`implementer`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    pub text: String,
    /// The retro file, relative to the project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// ([`FEATURE_SMART`]) The one lead a brief tweak is for (its agent name); absent: every node
    /// of `role`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lead: Option<String>,
    /// ([`FEATURE_SMART`]) The brief's line Accept adds (through the agent-files preview, one
    /// Approve, Undo); absent: `text` is the line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// Whether a ticket's branch is in the integration branch (`rev-list --count <integration>..<branch>`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MergeCheck {
    pub task: String,
    pub branch: String,
    pub integration: String,
    /// Commits on `branch` not in `integration` (0: merged, confirmed); absent when git couldn't say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ahead: Option<u32>,
}

/// The project's Chief of Staff settings (Kaava's, in `state.db`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CosSettings {
    /// The leeway level; absent until the user sets one (a project's first run starts at Ask).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leeway: Option<Leeway>,
    /// Minutes between heartbeats (at least [`HEARTBEAT_MIN_MINUTES`]).
    pub heartbeat_min: u32,
}

/// One leeway level's measured effect (§2.10, "Its effect is measured"): sent only for a level with
/// [`EFFECT_MIN_RUNS`] runs or more. Totals, so a client divides (no float on the wire).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeewayEffect {
    pub level: Leeway,
    pub runs: u32,
    /// The median, over the runs' tickets, of `started` → `done` (ms).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub median_merge_ms: Option<u64>,
    /// Merged tickets over the runs.
    pub tickets: u32,
    /// Tokens over the runs (from `spawned` and `spend`); `est` when any part was estimated or missing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub est: bool,
    /// Tickets with `tries` 2 or more.
    pub reworked: u32,
    /// Spec and Standards findings.
    pub findings: u32,
}

/// Everything the Chief of Staff's views show for one project (boxed in [`crate::ServerMsg::Cos`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CosState {
    pub project: String,
    /// The folder, relative to the project (`/`-separated): the setting, or [`DEFAULT_FOLDER`].
    pub folder: String,
    /// The folder is there.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub found: bool,
    pub settings: CosSettings,
    /// When this was built (Unix ms): what [`ReportState`] was computed against.
    pub at: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub goals: Vec<CosGoal>,
    #[serde(default)]
    pub log: LogLint,
    #[serde(default)]
    pub pack: PackState,
    /// Newest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub offers: Vec<Offer>,
    /// Plan tasks with a `branch`, checked against the plan's `cos.integration`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub merges: Vec<MergeCheck>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effect: Vec<LeewayEffect>,
    /// ([`FEATURE_COS_WORKTREE`]) The folder the plan and the Chief of Staff folder were read in,
    /// when it is not `project`: the same place in a lead tab's own worktree (`claude --worktree`),
    /// where that lead writes them. Absent: read in `project`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<String>,
    /// (With [`FEATURE_COS`], additive) Every goal Kaava has read in this project, by its folder's
    /// name, oldest first (Kaava's own record, `state.db`): whether a goal is the project's first
    /// comes from here, never from what one worktree holds (E2E run 4). Absent: none recorded, or
    /// an older supervisor.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub known_goals: Vec<String>,
}

/// A lead's tab, as the client knows it (the Chief of Staff sheet's pick): its report state then
/// also follows the tab (Working, Idle, ended).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CosLeadTab {
    pub lead: String,
    pub session_id: SessionId,
}

/// One interview question (§3.3, `kaava-questions`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    pub n: u32,
    pub q: String,
    pub recommended: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

/// A `kaava-questions` block, checked whole: at most [`MAX_QUESTIONS`], each at most
/// [`MAX_QUESTION_CHARS`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestionsBlock {
    pub round: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub questions: Vec<Question>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub done: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
}

/// A team node's role (§4; `TeamNode::role`): which body its agent file gets. Absent: today's
/// generic body.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CosRole {
    Architect,
    Scout,
    TeamLead,
    Implementer,
    Merger,
    ReviewerStandards,
    ReviewerSpec,
}

/// The architect's model (§2.3a): Opus or Fable, never lower.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArchitectModel {
    Opus,
    Fable,
}

/// The architect's pick (`TeamSpec::architect`): Opus at `high` (or `xhigh`, `max`), or Fable.
/// Anything below Opus at high is refused by the team check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchitectPick {
    pub model: ArchitectModel,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<crate::playbooks::Effort>,
}

/// The longest goal folder, integration branch or review fixed point a [`CosTeam`] names.
pub const MAX_COS_PATH: usize = 200;
/// The longest brief tweak (`TeamNode::notes`, `SubagentPick::notes`), in characters.
pub const MAX_NOTES: usize = 600;
/// The longest role body once filled (§4), in characters, before its brief tweak.
pub const MAX_ROLE_BODY: usize = 2000;

/// The goal a Chief of Staff team builds ([`crate::playbooks::TeamSpec::cos`]): what the role
/// bodies' placeholders are filled with. No goal text: the goal is in the lead's interview and the
/// spec, never in a file Kaava writes or a row it keeps (CS12).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CosTeam {
    /// The goal's folder, relative to the project, `/`-separated (`docs/cos/offline-reading`).
    pub folder: String,
    /// The integration branch (the lead's worktree branch); absent: "the lead's branch".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub integration: Option<String>,
    /// Minutes between a lead's heartbeats (absent: [`HEARTBEAT_MINUTES`]; at least
    /// [`HEARTBEAT_MIN_MINUTES`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heartbeat_min: Option<u32>,
    /// The reviewers' fixed point (`git diff <fixed>...HEAD`); absent: `main`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fixed: Option<String>,
}

/// `fixtures/cos_roles.md`: the role bodies and the leeway levels' lines (§4.3), the one text the
/// supervisor's renderer fills (through [`role_text`]).
pub const ROLE_BODIES: &str = include_str!("../fixtures/cos_roles.md");

/// The body under the heading `## <key>` of [`ROLE_BODIES`] (`architect`, `leeway: plan`), trimmed.
pub fn role_text(key: &str) -> Option<&'static str> {
    ROLE_BODIES.split("\n## ").skip(1).find_map(|part| {
        let (head, body) = part.split_once('\n')?;
        (head.trim() == key).then(|| body.trim())
    })
}

impl CosRole {
    /// Its heading in [`ROLE_BODIES`].
    pub fn key(self) -> &'static str {
        match self {
            CosRole::Architect => "architect",
            CosRole::Scout => "scout",
            CosRole::TeamLead => "team_lead",
            CosRole::Implementer => "implementer",
            CosRole::Merger => "merger",
            CosRole::ReviewerStandards => "reviewer_standards",
            CosRole::ReviewerSpec => "reviewer_spec",
        }
    }
}

impl Leeway {
    /// Its heading in [`ROLE_BODIES`].
    pub fn key(self) -> &'static str {
        match self {
            Leeway::Ask => "leeway: ask",
            Leeway::Plan => "leeway: plan",
            Leeway::Goal => "leeway: goal",
        }
    }
}

// ---- Smart mode (the plan's Part S) ----

/// In [`crate::ServerMsg::Welcome`]'s `features`, with [`FEATURE_COS`] (Part S, decided 2026-11-28):
/// a team lead may be Smart (`TeamNode::models`), its agent file then carrying the routing brief
/// and its tier files; [`LeadReport::spend`] sums its `spawned`; offers may come from the routing
/// ledger ([`OfferSource::Ledger`]); and [`crate::ClientMsg::SpawnFacts`] reads a tab's Agent calls
/// once, on request.
pub const FEATURE_SMART: &str = "smart";

/// A team lead's models (§S.1): Fixed (the default: each agent's model and effort are in its file,
/// started by name with no `model` or `effort`) or Smart (the lead picks per spawn, by its routing
/// brief). Strict: it decides what the lead's brief says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeadModels {
    Fixed,
    Smart,
}

/// The model aliases a Smart lead's allowlist may name (the Agent tool's `model`), cheapest first.
pub const SMART_MODELS: [&str; 4] = ["haiku", "sonnet", "opus", "fable"];
/// The allowlist when the user named none: Fable only when picked.
pub const SMART_DEFAULT_MODELS: [&str; 3] = ["haiku", "sonnet", "opus"];
/// The tier agents a Smart lead's files hold, cheapest first, as (model, effort). The file's
/// `effort` is applied (recorded 2026-11-28: Sonnet at low and at max gave 530 and 1 588 output
/// tokens), while the Agent tool's per-call `effort` is not yet recorded, so a lead sets effort by
/// starting the tier agent. Only those whose model the allowlist holds are written.
pub const SMART_TIERS: [(&str, crate::playbooks::Effort); 5] = [
    ("haiku", crate::playbooks::Effort::Low),
    ("sonnet", crate::playbooks::Effort::Medium),
    ("opus", crate::playbooks::Effort::Medium),
    ("opus", crate::playbooks::Effort::High),
    ("fable", crate::playbooks::Effort::High),
];
/// The largest token budget a lead may have.
pub const MAX_BUDGET_TOKENS: u64 = 1_000_000_000;
/// The budget's two marks, in percent (decided 2026-11-28): amber, then red.
pub const BUDGET_WARN_PCT: u64 = 80;
pub const BUDGET_OVER_PCT: u64 = 100;
/// The most models a [`LeadSpend`] lists (the rest are counted as `other`).
pub const MAX_SPEND_MODELS: usize = 8;
/// The most Agent calls a [`crate::ServerMsg::SpawnFacts`] carries.
pub const MAX_SPAWN_FACTS: usize = 64;

/// How many agents of one model a lead started.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelCount {
    /// The model folded to its alias (`haiku`, `sonnet`, `opus`, `fable`) when it names one, else
    /// `other`; `unknown` when the entry named none.
    pub model: String,
    pub n: u32,
}

/// A lead's spawns over its whole report file (§S.4): each distinct spawn once (its ticket, role,
/// model, effort and try), its newest entry counting.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeadSpend {
    pub agents: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<ModelCount>,
    /// The lead's own `spend.tokens` where it gave one, else the sum of its spawns' tokens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens: Option<u64>,
    /// An estimate: the lead said so, or a spawn's tokens are missing.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub est: bool,
    pub passed: u32,
    pub failed: u32,
    /// Spawns that were a retry (`retried`, or `tries` 2 or more).
    pub retried: u32,
}

/// One Agent call, as a transcript says it ([`crate::ServerMsg::SpawnFacts`]): read on request only.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpawnFact {
    /// Its call's id (Claude's `tool_use` id).
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The call's own `model` and `effort`, when it passed them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// The result's `resolvedModel`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved: Option<String>,
    /// The result's `totalTokens` (a background start has none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens: Option<u64>,
    /// The result's `status` (`completed`, `async_launched`), as written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    /// 1: the tab's own call; 2: a subagent's (a team lead's implementer).
    pub depth: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<u64>,
}

/// A model's alias, when `m` names one (`claude-opus-5-5` → `opus`).
pub fn model_alias(m: &str) -> Option<&'static str> {
    let l = m.to_ascii_lowercase();
    SMART_MODELS.into_iter().find(|a| l.contains(a))
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}
