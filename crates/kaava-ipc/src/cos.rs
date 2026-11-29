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
//! [`OfferSource`], [`OfferTrigger`], and the change-request plan's [`NotifyHow`], [`ScoreAxis`],
//! [`LookVerdict`], [`ChangeMismatchKind`]) is forward-compatible (crate docs). [`Leeway`] and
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
    /// The report kinds that wait for the user's Acknowledge at this level (§2.10's table), whatever
    /// the line says. The change-request plan (§2.4): `change_plan` always waits at Ask, and a
    /// `look_question` at every level; at Plan, then go, a `change_plan` may wait by what it says
    /// ([`Leeway::waits_line`]).
    pub fn waiting(self) -> &'static [ReportKind] {
        use ReportKind as K;
        match self {
            Leeway::Ask => &[K::Replan, K::Scope, K::Reroute, K::Budget, K::Outside, K::Phase, K::ChangePlan, K::LookQuestion],
            Leeway::Plan => &[K::Scope, K::Budget, K::Outside, K::LookQuestion],
            Leeway::Goal => &[K::Budget, K::Outside, K::LookQuestion],
        }
    }

    /// Whether a line of kind `kind` waits for the user at this level (`budget` always does).
    pub fn waits(self, kind: ReportKind) -> bool {
        self.waiting().contains(&kind)
    }

    /// Whether `line` waits for the user at this level, by its kind and, for a `change_plan` at
    /// Plan, then go, by what it says (§2.4's table): it waits when it cancels a ticket, or reopens
    /// one that is merged (`done` in `plan`, or with a `merged` commit). With no plan, a reopened
    /// ticket's state is not known, and only the cancellations decide.
    pub fn waits_line(self, line: &ReportLine, plan: Option<&crate::plan::BuildPlan>) -> bool {
        if self.waits(line.kind) {
            return true;
        }
        match (self, line.kind) {
            (Leeway::Plan, ReportKind::ChangePlan) => {
                let merged = |id: &String| plan.is_some_and(|p| p.tasks.iter().any(|t| t.id == *id && (t.state == crate::plan::TaskState::Done || t.merged.is_some())));
                !line.cancelled.is_empty() || line.reopened.iter().any(merged)
            }
            _ => false,
        }
    }
}

/// A report line's kind (§3.4).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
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
    // The change-request kinds (docs/plans/2026-11-29-change-requests-and-mockups.md, §3.4;
    // FEATURE_COS_CHANGES). Which of them wait: `Leeway::waiting` and `Leeway::waits_line`.
    /// The lead's sorting of a change request's tickets (may wait: `"ack": true`).
    ChangePlan,
    /// What each affected implementer's team lead did (`tickets[].how`).
    ChangeNotified,
    /// The pack sections re-scouted for a change.
    Rescout,
    /// The spec revision and the plan written: the change is applied.
    ChangeApplied,
    /// (FEATURE_MOCKUPS) Something in a mockup can't be matched: waits at every level.
    LookQuestion,
    /// (FEATURE_MOCKUPS) An imported mockup judged for how realistic it is to build here, before
    /// any ticket is built on it ("Decided 2026-11-29": a judgement, labelled so).
    Feasibility,
    /// A kind this build doesn't know, the lead's or a newer supervisor's: shown as "other". The
    /// default, so a [`ReportLine`] can be built with `..ReportLine::default()`.
    #[serde(other)]
    #[default]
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
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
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
    // ---- The change-request kinds' fields (the change-request plan, §3.4; FEATURE_COS_CHANGES
    // and FEATURE_MOCKUPS): each absent when empty, so an older reader sees the line as before ----
    /// The change request the line is about (`C1`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change: Option<String>,
    /// The spec revision it makes (`change_plan`, `change_applied`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rev: Option<u32>,
    /// `change_plan`'s sorting.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reopened: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub added: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cancelled: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub resplit: Vec<crate::plan::Resplit>,
    /// Tickets that carry on untouched, as the lead counted them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unaffected: Option<u32>,
    /// A look-only change: one design-pass ticket instead of a re-plan (§2.5).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub design_pass: bool,
    /// `change_notified`: what was done per in-flight ticket.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tickets: Vec<NotifiedTicket>,
    /// `rescout`: the pack sections refreshed (`interfaces#themes`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sections: Vec<String>,
    /// `look_question`: the screen and its mockup file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mockup: Option<String>,
    /// `feasibility`: the judged criteria (each 1-5 with its reason) and the gaps found.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub criteria: Vec<Criterion>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gaps: Vec<String>,
}

/// What a team lead did with one in-flight ticket's implementer on a change (`change_notified`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotifyHow {
    /// Stopped (a cancelled ticket, or work that no longer applies).
    Stopped,
    /// Let finish its current test cycle, to be re-briefed.
    Finishing,
    /// Re-briefed from the new ticket text.
    Rebriefed,
    #[serde(other)]
    Unknown,
}

/// One entry of a `change_notified` line's `tickets`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotifiedTicket {
    pub ticket: String,
    pub how: NotifyHow,
}

/// One judged criterion ("Decided 2026-11-29": a look, usability or feasibility score): its name
/// (`layout`, `contrast`, `effort`), 1-5, and the one-line reason shown beside it. A judgement,
/// never a gate by itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Criterion {
    pub name: String,
    /// 1-5 (a reader drops one outside that, never clamps it).
    pub score: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// Which judgement a review's score is ("Decided 2026-11-29").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScoreAxis {
    /// The Spec reviewer's, against the newest mockup: layout, colour, type, spacing, components.
    Look,
    /// The Standards reviewer's: labels and hierarchy, affordances, keyboard and focus, contrast and
    /// text size, empty/loading/error states, feedback.
    Usability,
    #[serde(other)]
    Unknown,
}

/// One screen's score in a `kaava-review` block's `scores` (additive; an older build ignores it).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewScore {
    pub axis: ScoreAxis,
    pub screen: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub criteria: Vec<Criterion>,
}

/// The Spec reviewer's verdict on one screen against its mockup (§3.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LookVerdict {
    Matches,
    Close,
    Differs,
    /// No shot of the screen to compare.
    NoShot,
    #[serde(other)]
    Unknown,
}

/// One difference the reviewer noted (at most [`MAX_LOOK_NOTES`] a screen, [`MAX_LOOK_NOTE_CHARS`]
/// characters each). Kaava adds nothing of its own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LookNote {
    pub severity: Severity,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub area: Option<String>,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ticket: Option<String>,
}

/// One screen of the review block's `look` list (§3.5), with whether each file it names is there:
/// a file that isn't is shown as "not found", never matched to another.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LookPair {
    pub screen: String,
    /// As the reviewer wrote them (relative to the Chief of Staff folder: `mockups/…`, `shots/…`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mockup: Option<String>,
    #[serde(default)]
    pub mockup_found: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shot: Option<String>,
    #[serde(default)]
    pub shot_found: bool,
    pub verdict: LookVerdict,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<LookNote>,
    /// Notes past [`MAX_LOOK_NOTES`].
    #[serde(default, skip_serializing_if = "is_zero")]
    pub more: u32,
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
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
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
    /// ([`crate::mockups::FEATURE_MOCKUPS`]) The block's `scores`, as the reviewer wrote them:
    /// `look` from the Spec reviewer, `usability` from the Standards reviewer. Judgements.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scores: Vec<ReviewScore>,
}

/// The two axes, side by side, never merged.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CosReviews {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub standards: Option<CosReview>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spec: Option<CosReview>,
    /// ([`crate::mockups::FEATURE_MOCKUPS`]) The Look row (§2.6): the Spec review block's `look`
    /// list (or a later `reviews/look.md`'s), at most [`MAX_LOOK_SCREENS`] screens. Its own row,
    /// never merged into either axis.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub look: Vec<LookPair>,
}

/// One goal's folder (`<folder>/<slug>/`; §3.0).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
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
    // ---- Change requests and mockups (the change-request plan, §5): each absent when empty ----
    /// ([`FEATURE_COS_CHANGES`]) `spec.md`'s revision and its frozen copies (§3.2); absent: no spec,
    /// or an older supervisor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spec_rev: Option<SpecRev>,
    /// ([`FEATURE_COS_CHANGES`]) The goal's change requests, newest first: the plan's `changes`
    /// with Kaava's state and the mismatches it found (§2.4).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<ChangeEntry>,
    /// ([`FEATURE_COS_CHANGES`]) Tasks whose `changes` name a change no entry has (shown as
    /// dangling, as a dangling `after` is).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dangling_changes: Vec<DanglingChange>,
    /// ([`crate::mockups::FEATURE_MOCKUPS`]) Each screen's look over time, oldest first (at most
    /// [`MAX_LOOK_HISTORY`] per screen; Kaava's own `look_history` rows: counts, never text).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub look_history: Vec<LookHistory>,
}

/// In [`crate::ServerMsg::Welcome`]'s `features`, only with [`FEATURE_COS`] (the change-request
/// plan, §5): the plan's `reopened` and `cancelled` states and its task, phase and plan fields
/// (§3.1), the frontier's `cancelled` and `waits_on_cancelled`, a goal's [`CosGoal::spec_rev`],
/// [`CosGoal::changes`] and [`CosGoal::dangling_changes`], and the change report kinds.
pub const FEATURE_COS_CHANGES: &str = "cos_changes";

/// The fence of the mockups index's block (`{root}/mockups/index.md`; §3.3).
pub const MOCKUPS_FENCE: &str = "```kaava-mockups";
/// The most entries the mockups index keeps (§3.3).
pub const MAX_MOCKUPS: usize = 100;
/// The most screens a `look` list keeps, the most notes a screen, the longest note (§3.5).
pub const MAX_LOOK_SCREENS: usize = 20;
pub const MAX_LOOK_NOTES: usize = 12;
pub const MAX_LOOK_NOTE_CHARS: usize = 400;
/// The most [`LookHistory`] points per screen.
pub const MAX_LOOK_HISTORY: usize = 20;
/// A change request's text, at most (characters; in memory only).
pub const MAX_CHANGE_TEXT: usize = 2000;
/// A score's range (each criterion, "Decided 2026-11-29").
pub const SCORE_MIN: u8 = 1;
pub const SCORE_MAX: u8 = 5;

/// One frozen revision (`spec-revs/rev-<k>.md`): its hash is Kaava's (`spec_revs`), and `edited`
/// says the file changed after Kaava first saw it (flagged, never fixed).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrozenRev {
    pub rev: u32,
    /// Relative to the project, `/`-separated.
    pub path: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub edited: bool,
}

/// `spec.md`'s front matter and its frozen revisions (§3.2). A spec without front matter is rev 1.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpecRev {
    pub rev: u32,
    /// The front matter's `at`, as written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    /// The change that made it (`C1`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub frozen: Vec<FrozenRev>,
    /// Revisions below `rev` with no frozen file, or missing from the numbering.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gaps: Vec<u32>,
}

/// What Kaava found wrong with a change (§2.4): shown, never fixed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeMismatchKind {
    /// `change_applied`'s or the entry's count of one list disagrees with the plan's tasks ("C1
    /// says 1 added; the plan has 2 with `changes: [C1]`").
    Counts,
    /// A `change_plan` that the leeway level says waits went ahead without `"ack": true`.
    NoAck,
    /// The spec's revision is newer than a `change_plan` still waiting for the user.
    SpecBeforeAck,
    #[serde(other)]
    Unknown,
}

/// One mismatch of a [`ChangeEntry`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangeMismatch {
    pub kind: ChangeMismatchKind,
    /// The list it is about (`added`, `reopened`, `cancelled`, `resplit`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub list: Option<String>,
    /// What the lead's line or entry says, and what the plan holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub said: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub found: Option<u32>,
    /// The tickets concerned.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ids: Vec<String>,
}

/// One change request as the views show it (the change history, the header chip): the plan's entry
/// with Kaava's [`ChangeEntry::state`] (from the plan's state and the lead's lines) and mismatches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangeEntry {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<crate::plan::ChangeKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// The spec revision it made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rev: Option<u32>,
    pub state: crate::plan::ChangeState,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reopened: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub added: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cancelled: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub resplit: Vec<crate::plan::Resplit>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mockups: Vec<String>,
    /// `changes/C1.md`, relative to the project, when it is there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mismatches: Vec<ChangeMismatch>,
}

/// A task's `changes` names a change the plan's `changes` doesn't have.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DanglingChange {
    pub task: String,
    pub change: String,
}

/// One mockup of the index (`{root}/mockups/index.md`'s `kaava-mockups` block; §3.3), with what
/// Kaava read of its file's header (≤ 32 bytes) until the overlay opens it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MockupEntry {
    pub screen: String,
    /// As the index names it (relative to the Chief of Staff folder: `mockups/2026-11-29-themes.png`).
    pub file: String,
    /// The screen's current mockup: no `superseded_by`. Two current for one screen is a mismatch.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub current: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change: Option<String>,
    /// Free text (`chatgpt`, `figma`, `hand`): shown, never trusted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub superseded_by: Option<String>,
    pub kind: crate::mockups::MockupFileKind,
    /// The file's size (0 when it is missing).
    #[serde(default)]
    pub bytes: u64,
    /// The pixel size from its header; absent for HTML, or when the header doesn't say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub w: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub h: Option<u32>,
    /// The index names it and the file is not there.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub missing: bool,
}

/// One file in `{root}/shots/`, named `<screen>.<ticket or "na">.<YYYYMMDD-HHMM>.<ext>` (§3.3). A
/// name that doesn't fit is an "unnamed shot": no `screen`, never guessed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShotEntry {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen: Option<String>,
    /// Absent for `na`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ticket: Option<String>,
    /// Relative to the Chief of Staff folder (`shots/themes.T05.20261129-1402.png`).
    pub file: String,
    /// The time its name says (Unix ms, as local time on this PC).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub w: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub h: Option<u32>,
    /// Older than its screen's current mockup: "taken before the mockup changed".
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub before_mockup: bool,
}

/// A score's total over its criteria (no float on the wire: a client divides).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScoreTotal {
    pub axis: ScoreAxis,
    /// The sum of its criteria's scores, and how many criteria.
    pub total: u32,
    pub criteria: u32,
}

/// One point of a screen's look history (§2.8): a review block read, as counts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LookHistory {
    pub screen: String,
    /// When the review was read (Unix ms).
    pub at: u64,
    /// The spec revision then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rev: Option<u32>,
    pub verdict: LookVerdict,
    /// Its notes, counted.
    #[serde(default)]
    pub notes: u32,
    /// The screen's scores then (charted over the change history).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scores: Vec<ScoreTotal>,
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
    /// ([`crate::mockups::FEATURE_MOCKUPS`]) The mockups index (`{root}/mockups/index.md`), in its
    /// order. Project-wide, as the folder is (every goal's tickets name screens in it).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mockups: Vec<MockupEntry>,
    /// ([`crate::mockups::FEATURE_MOCKUPS`]) The index's block is missing or doesn't parse.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mockups_error: Option<BlockError>,
    /// ([`crate::mockups::FEATURE_MOCKUPS`]) The files in `{root}/shots/`, newest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shots: Vec<ShotEntry>,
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
