//! A playbook's run, as a pure state machine (the controller plan, M2.2; MC12, MC13): events in,
//! step states out. **It types nothing and calls nothing:** it is told what the supervisor already
//! saw (a send's receipts, a tab's settled phase, its subagents, Hold, an Approve, the plan file's
//! tasks, an Isolate) and says which step is ready, with the evidence for it.
//!
//! **Ready, from evidence only** (MC12; the conditions as built before H-M1, [H-M1]):
//! - `now`: ready from the start.
//! - `finished:<id>`: every tab step `<id>` was sent to has its **Started** receipt for it, has
//!   since settled **Idle** (or ended) after a turn that came after the send, and the Spy shows
//!   **no subagent of it running** (a child in a state its records don't say counts as running).
//!   With [`IDLE_AFTER_LAST_CHILD`] (on until H-M1 shows otherwise), that Idle must also come after
//!   its last subagent ended: a lead told of a background subagent's end takes another turn.
//! - `approved:<id>`: every tab step `<id>` was sent to was Approved (RV6) after the send.
//! - `tasks:<ids>`: the project's plan file, read whole and readable now, says each task `done`.
//! - `questions_done:<id>` (the Chief of Staff's preset): every tab step `<id>` was sent to wrote a
//!   `kaava-questions` block with `"done": true`, read after the send (the questions reader's).
//! - `team_approved`: the user approved the project's agent files since the run started.
//! - `reviews_read`: both review files of the project's goal were read since the run started.
//!
//! Order is by the hub's own sequence numbers (one per event, under its lock), never by clocks:
//! "after the send" is a sequence number greater than the send's. A finished or approved tab stays
//! so (each was an event, seen). What can change back (Hold, a tab's end, a plan read) is read fresh
//! from [`World`] at every evaluation: a step is never ready from a fact that no longer holds.
//!
//! Hold (CR5) holds a tab's steps: not sent yet, they read `held`, Send off until Release.

use std::collections::{HashMap, HashSet};

use kaava_ipc::{
    PermissionMode, SessionId,
    playbooks::{Effort, Evidence, EvidenceKind, IsolatedName, RetargetAsk, RunEndReason, RunInfo, StepMode, StepRefusal, StepRefusalReason, StepState, StepStateKind},
};
use serde::{Deserialize, Serialize};

use super::format::{To, When};
use crate::agents::Phase;

/// [H-M1] A step is finished only once its tab settled Idle after its last subagent ended (a lead
/// told of a background subagent's end usually takes another turn). On until H-M1 says whether
/// that turn comes; off, "turn ended and no subagent running" alone.
pub const IDLE_AFTER_LAST_CHILD: bool = true;

/// The hub's order of events.
pub type Seq = u64;

/// A tab a run names: its id in this supervisor run (`None`: gone, as after a restart) and its
/// stable key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tab {
    pub id: Option<SessionId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

impl Tab {
    pub fn live(id: SessionId, key: Option<String>) -> Self {
        Self { id: Some(id), key }
    }
}

/// One send of a step into one tab, and what was seen of it since.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sent {
    pub tab: Tab,
    pub seq: Seq,
    pub at: u64,
    #[serde(default)]
    pub started: bool,
    /// When its turn was seen ended with no subagent running (the evidence's time).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approved: Option<u64>,
}

/// A step's recipient, as the run keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    /// Its own tabs (the lead, a pick, its new tabs once started, a retarget).
    Own,
    /// The tabs step `0` used (until retargeted).
    Step(String),
}

/// One step of a run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepRun {
    pub id: String,
    /// Its `to` as written (`lead`, `step:plan`, `new`…).
    pub to: String,
    pub target: Target,
    pub mode: StepMode,
    pub effort: Effort,
    pub when: WhenRun,
    /// Its text, the goal put in.
    pub text: String,
    /// The model it suits: its new tabs' `ANTHROPIC_MODEL`; a hint to a running tab.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Its new tabs' subagents' model and effort (Team Builder): their environment only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subagent_model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subagent_effort: Option<Effort>,
    /// Its new tabs' team uses the approved subagent files: no `CLAUDE_CODE_EFFORT_LEVEL`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub agent_files: bool,
    #[serde(default)]
    pub tabs: Vec<Tab>,
    /// New tabs it starts (0: none): in `root`, with `profile`, isolated as `isolated` names them.
    #[serde(default)]
    pub new_tabs: u8,
    #[serde(default)]
    pub root: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub isolated: Vec<IsolatedName>,
    #[serde(default)]
    pub spawned: bool,
    #[serde(default)]
    pub sent: Vec<Sent>,
    #[serde(default)]
    pub skipped: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<StepRefusal>,
    /// When it last turned ready (cleared when it stops being so).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ready_since: Option<u64>,
}

/// [`When`], as a run keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WhenRun {
    Now,
    /// One step finished (the M2.1-M2.3 form, as runs kept before joins read back).
    Finished(String),
    /// Every one of these steps finished (a join, "Decided 2026-11-27"): AND, never OR.
    FinishedAll(Vec<String>),
    Approved(String),
    Tasks(Vec<String>),
    /// The Chief of Staff's preset (§2.8): that step's tabs wrote a done `kaava-questions` block.
    QuestionsDone(String),
    /// The team's agent files approved since the run started.
    TeamApproved,
    /// Both review files read since the run started.
    ReviewsRead,
}

impl From<&When> for WhenRun {
    fn from(w: &When) -> Self {
        match w {
            When::Now => Self::Now,
            When::Finished(s) if s.len() == 1 => Self::Finished(s[0].clone()),
            When::Finished(s) => Self::FinishedAll(s.clone()),
            When::Approved(s) => Self::Approved(s.clone()),
            When::Tasks(t) => Self::Tasks(t.clone()),
            When::QuestionsDone(s) => Self::QuestionsDone(s.clone()),
            When::TeamApproved => Self::TeamApproved,
            When::ReviewsRead => Self::ReviewsRead,
        }
    }
}

impl WhenRun {
    fn word(&self) -> String {
        match self {
            Self::Now => "now".into(),
            Self::Finished(s) => format!("finished:{s}"),
            Self::FinishedAll(s) => format!("finished:{}", s.join(",")),
            Self::Approved(s) => format!("approved:{s}"),
            Self::Tasks(t) => format!("tasks:{}", t.join(",")),
            Self::QuestionsDone(s) => format!("questions_done:{s}"),
            Self::TeamApproved => "team_approved".into(),
            Self::ReviewsRead => "reviews_read".into(),
        }
    }
}

impl StepRun {
    /// A step of a new run: `to` (the format's), its own tabs resolved at the preview, its new
    /// tabs' folder, profile and (isolated) names.
    #[allow(clippy::too_many_arguments)]
    pub fn new(id: &str, to: &To, mode: StepMode, effort: Effort, when: &When, text: String, tabs: Vec<Tab>, root: String, profile: Option<String>, isolated: Vec<IsolatedName>, refused: Option<StepRefusal>) -> Self {
        let (target, new_tabs) = match to {
            To::Step(s) => (Target::Step(s.clone()), 0),
            To::New { count, .. } => (Target::Own, *count),
            To::Lead | To::Pick => (Target::Own, 0),
        };
        Self { id: id.to_owned(), to: to.word(), target, mode, effort, when: when.into(), text, model: None, subagent_model: None, subagent_effort: None, agent_files: false, tabs, new_tabs, root, profile, isolated, spawned: false, sent: Vec::new(), skipped: false, refused, ready_since: None }
    }
}

/// A run (one active per project, MC19).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    pub id: String,
    /// Its number (`kaava-r<NN>-<step>` names its isolated worktrees).
    pub n: u32,
    pub project: String,
    pub name: String,
    pub goal: String,
    pub started_at: u64,
    pub steps: Vec<StepRun>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub asks: Vec<RetargetAsk>,
    /// Every (from, to) retarget asked once, answered or not.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub asked: Vec<(SessionId, SessionId)>,
}

/// What the supervisor knows now of one tab (read fresh at every evaluation; never stored).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TabNow {
    /// Its settled phase as last seen, and the sequence number it was seen at.
    pub phase: Option<(Phase, Seq, u64)>,
    /// It has ended (at that sequence number and time).
    pub ended: Option<(Seq, u64)>,
    /// A subagent of it is running (or in a state its records don't say).
    pub children: bool,
    /// When its last subagent was seen to end.
    pub child_end: Seq,
    pub held: bool,
    pub permission_mode: Option<PermissionMode>,
}

/// The project's plan file, as last read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlanNow {
    /// Read whole now (no error, a plan there).
    pub readable: bool,
    pub done: HashSet<String>,
    pub file: Option<String>,
    pub at: u64,
}

/// Everything fresh the evaluation reads.
#[derive(Debug, Clone, Default)]
pub struct World {
    pub tabs: HashMap<SessionId, TabNow>,
    /// By the project's folder key.
    pub plans: HashMap<String, PlanNow>,
    /// Tabs whose newest `kaava-questions` block said `"done": true`, when it was read (the
    /// sequence number and the time): `questions_done:<id>`'s facts.
    pub questions: HashMap<SessionId, (Seq, u64)>,
    /// By the project's folder key: when the user last approved its agent files (`team_approved`).
    pub team_approved: HashMap<String, u64>,
    /// By the project's folder key: when both review files were last read whole (`reviews_read`).
    pub reviews: HashMap<String, u64>,
}

/// The chip a tab is shown by.
fn chip(id: SessionId) -> String {
    format!("S{id:02}")
}

impl Run {
    pub fn compose_id(&self, step: &str) -> String {
        format!("run-{}-{step}", self.id)
    }

    pub fn step_index(&self, id: &str) -> Option<usize> {
        self.steps.iter().position(|s| s.id == id)
    }

    /// The tabs step `i` goes to: those it was sent to once sent; else its own, or (`step:<id>`)
    /// that step's.
    pub fn tabs_of(&self, i: usize) -> Vec<Tab> {
        let s = &self.steps[i];
        if !s.sent.is_empty() {
            return s.sent.iter().map(|x| x.tab.clone()).collect();
        }
        match &s.target {
            Target::Step(from) => self.step_index(from).filter(|&j| j < i).map(|j| self.tabs_of(j)).unwrap_or_default(),
            Target::Own => s.tabs.clone(),
        }
    }

    /// Whether step `i`'s tabs are still to come (a new tab not started; a `step:<id>` whose step
    /// has none yet and may still get some).
    fn tabs_pending(&self, i: usize) -> bool {
        let s = &self.steps[i];
        if !s.sent.is_empty() {
            return false;
        }
        match &s.target {
            Target::Own => s.new_tabs > 0 && !s.spawned,
            Target::Step(from) => self.step_index(from).filter(|&j| j < i).is_some_and(|j| {
                let src = &self.steps[j];
                !src.skipped && src.refused.is_none() && self.tabs_of(j).is_empty() && (self.tabs_pending(j) || src.sent.is_empty())
            }),
        }
    }

    // ---- Events ----

    /// Step `step` was sent (its `sent` receipt) into tab `tab` at `seq`/`at`. False: no such step.
    pub fn sent(&mut self, step: &str, tab: Tab, seq: Seq, at: u64) -> bool {
        let Some(i) = self.step_index(step) else { return false };
        let s = &mut self.steps[i];
        if s.sent.iter().any(|x| x.tab.id == tab.id) {
            return false;
        }
        s.sent.push(Sent { tab, seq, at, started: false, finished: None, approved: None });
        true
    }

    /// Step `step`'s copy in tab `id` started (its `started` receipt).
    pub fn started(&mut self, step: &str, id: SessionId) -> bool {
        let Some(i) = self.step_index(step) else { return false };
        match self.steps[i].sent.iter_mut().find(|x| x.tab.id == Some(id) && !x.started) {
            Some(x) => {
                x.started = true;
                true
            }
            None => false,
        }
    }

    /// Tab `id` was Approved at `seq`/`at`: every send into it before then is approved. (Applied at
    /// the event to the sends made so far, so a send after it is never approved by it; the
    /// sequence check holds that for sends read back after a restart too.)
    pub fn approved(&mut self, id: SessionId, seq: Seq, at: u64) -> bool {
        let mut any = false;
        for x in self.steps.iter_mut().flat_map(|s| s.sent.iter_mut()) {
            if x.tab.id == Some(id) && x.seq < seq && x.approved.is_none() {
                x.approved = Some(at);
                any = true;
            }
        }
        any
    }

    /// Steps not sent, skipped or refused (skipping is the user's own).
    fn open(&self, i: usize) -> bool {
        let s = &self.steps[i];
        s.sent.is_empty() && !s.skipped && s.refused.is_none()
    }

    /// Tab `from` was isolated into tab `to` (`isolated`): the steps not sent that name `from` are
    /// asked about once.
    pub fn isolated(&mut self, from: SessionId, to: SessionId) -> bool {
        if self.asked.contains(&(from, to)) {
            return false;
        }
        let steps: Vec<String> = (0..self.steps.len()).filter(|&i| self.open(i) && self.tabs_of(i).iter().any(|t| t.id == Some(from))).map(|i| self.steps[i].id.clone()).collect();
        if steps.is_empty() {
            return false;
        }
        self.asked.push((from, to));
        self.asks.push(RetargetAsk { from, to, steps });
        true
    }

    /// The steps not sent that name `from` (only `step`, when named) name `to` instead. The steps
    /// changed (none: nothing named `from`), or why not.
    pub fn retarget(&mut self, from: SessionId, to: Tab, step: Option<&str>) -> Result<Vec<String>, kaava_ipc::playbooks::RunRefusal> {
        use kaava_ipc::playbooks::RunRefusal;
        let picked: Vec<usize> = match step {
            Some(id) => {
                let i = self.step_index(id).ok_or(RunRefusal::NoStep)?;
                if !self.open(i) {
                    return Err(RunRefusal::StepDone);
                }
                vec![i]
            }
            None => (0..self.steps.len()).filter(|&i| self.open(i)).collect(),
        };
        let mut changed = Vec::new();
        for i in picked {
            let tabs = self.tabs_of(i);
            if !tabs.iter().any(|t| t.id == Some(from)) {
                continue;
            }
            let mut new: Vec<Tab> = Vec::with_capacity(tabs.len());
            for t in tabs {
                let t = if t.id == Some(from) { to.clone() } else { t };
                if !new.iter().any(|n: &Tab| n.id == t.id) {
                    new.push(t);
                }
            }
            let s = &mut self.steps[i];
            s.tabs = new;
            s.target = Target::Own;
            s.new_tabs = 0;
            changed.push(s.id.clone());
        }
        for a in &mut self.asks {
            if a.from == from {
                a.steps.retain(|s| !changed.contains(s));
            }
        }
        self.asks.retain(|a| !a.steps.is_empty());
        Ok(changed)
    }

    /// The retarget question about `from` is answered no.
    pub fn keep(&mut self, from: SessionId) -> bool {
        let before = self.asks.len();
        self.asks.retain(|a| a.from != from);
        before != self.asks.len()
    }

    /// Step `i`'s new tabs started: `tabs`.
    pub fn spawned(&mut self, i: usize, tabs: Vec<Tab>) {
        let s = &mut self.steps[i];
        s.tabs = tabs;
        s.spawned = true;
    }

    /// Marks each send finished whose tab's turn is seen ended now (see the module docs). True if
    /// any changed.
    pub fn advance(&mut self, world: &World) -> bool {
        let mut any = false;
        for x in self.steps.iter_mut().flat_map(|s| s.sent.iter_mut()) {
            if x.finished.is_some() || !x.started {
                continue;
            }
            let Some(now) = x.tab.id.and_then(|id| world.tabs.get(&id)) else { continue };
            // The turn's end: its exit, or its settled Idle, after the send.
            let end = match (now.ended, now.phase) {
                (Some((seq, at)), _) => Some((seq, at)),
                (None, Some((Phase::Idle, seq, at))) => Some((seq, at)),
                _ => None,
            };
            let Some((seq, at)) = end.filter(|&(seq, _)| seq > x.seq) else { continue };
            if now.ended.is_none() && (now.children || (IDLE_AFTER_LAST_CHILD && now.child_end >= seq)) {
                continue;
            }
            x.finished = Some(at);
            any = true;
        }
        any
    }

    /// Every step's state now (and each step's `ready_since` kept), as the wire says it. `now`:
    /// Unix ms, for a step that turns ready.
    pub fn view(&mut self, world: &World, now: u64) -> RunInfo {
        let mut out: Vec<StepState> = Vec::with_capacity(self.steps.len());
        for i in 0..self.steps.len() {
            let tabs = self.tabs_of(i);
            let (state, evidence, refused) = self.state_of(i, &tabs, &out, world);
            let s = &mut self.steps[i];
            if state == StepStateKind::Ready {
                s.ready_since.get_or_insert(now);
            } else if s.sent.is_empty() {
                s.ready_since = None;
            }
            let branch_of = |id: &str| self.steps.iter().find(|x| x.id == id).and_then(|x| x.isolated.first().map(|n| n.branch.clone())).filter(|_| self.steps.iter().any(|x| x.id == id && x.spawned));
            let s = &self.steps[i];
            out.push(StepState {
                id: s.id.clone(),
                state,
                sessions: tabs.iter().filter_map(|t| t.id).collect(),
                to: s.to.clone(),
                mode: s.mode,
                effort: s.effort,
                when: s.when.word(),
                text: super::format::with_branches(&s.text, branch_of),
                compose_id: self.compose_id(&s.id),
                model: s.model.clone(),
                new_tabs: s.new_tabs,
                spawned: s.spawned,
                ready_since: (state == StepStateKind::Ready).then_some(s.ready_since).flatten(),
                evidence,
                refused,
            });
        }
        RunInfo { run_id: self.id.clone(), project: self.project.clone(), name: self.name.clone(), goal: self.goal.clone(), started_at: self.started_at, steps: out, asks: self.asks.clone() }
    }

    /// Step `i`'s state, its evidence and its refusal, the earlier steps' states being `before`.
    fn state_of(&self, i: usize, tabs: &[Tab], before: &[StepState], world: &World) -> (StepStateKind, Option<Evidence>, Option<StepRefusal>) {
        let s = &self.steps[i];
        if s.skipped {
            return (StepStateKind::Skipped, None, None);
        }
        if let Some(r) = &s.refused {
            return (StepStateKind::Refused, None, Some(r.clone()));
        }
        if !s.sent.is_empty() {
            let state = if s.sent.iter().all(|x| x.approved.is_some()) {
                StepStateKind::Approved
            } else if s.sent.iter().all(|x| x.finished.is_some() || x.approved.is_some()) {
                StepStateKind::Finished
            } else {
                StepStateKind::Sent
            };
            return (state, None, None);
        }
        let refuse = |reason| (StepStateKind::Refused, None, Some(StepRefusal { reason, detail: None }));
        if !self.tabs_pending(i) {
            if tabs.is_empty() {
                return refuse(StepRefusalReason::NoRecipient);
            }
            if tabs.iter().any(|t| t.id.is_none_or(|id| world.tabs.get(&id).is_some_and(|n| n.ended.is_some()))) {
                return refuse(StepRefusalReason::Ended);
            }
            if tabs.iter().any(|t| t.id.and_then(|id| world.tabs.get(&id)).is_some_and(|n| n.held)) {
                return (StepStateKind::Held, None, None);
            }
        }
        let evidence = match &s.when {
            WhenRun::Now => Some(Evidence { kind: EvidenceKind::Now, at: self.started_at, detail: "ready from the start".into() }),
            WhenRun::Finished(id) => self.finished_all(std::slice::from_ref(id), i, before),
            WhenRun::FinishedAll(ids) => self.finished_all(ids, i, before),
            WhenRun::Approved(id) => self.step_index(id).filter(|&j| j < i && before[j].state == StepStateKind::Approved).map(|j| {
                let sent = &self.steps[j].sent;
                let at = sent.iter().filter_map(|x| x.approved).max().unwrap_or(0);
                let who: Vec<String> = sent.iter().filter_map(|x| x.tab.id.map(chip)).collect();
                Evidence { kind: EvidenceKind::Approved, at, detail: format!("you approved {}'s review", who.join(", ")) }
            }),
            WhenRun::Tasks(ids) => world.plans.get(&crate::plan_watch::key_of(&self.project)).filter(|p| p.readable && ids.iter().all(|t| p.done.contains(t))).map(|p| Evidence {
                kind: EvidenceKind::Tasks,
                at: p.at,
                detail: format!("{} {} done in {}", if ids.len() == 1 { "task" } else { "tasks" }, ids.join(", "), p.file.as_deref().unwrap_or("the plan file")),
            }),
            WhenRun::QuestionsDone(id) => self.step_index(id).filter(|&j| j < i).and_then(|j| {
                // Every tab step `id` was sent to wrote its done block after that send.
                let sent = &self.steps[j].sent;
                let seen: Option<Vec<u64>> = sent.iter().map(|x| x.tab.id.and_then(|t| world.questions.get(&t)).filter(|(seq, _)| *seq > x.seq).map(|(_, at)| *at)).collect();
                let at = seen.filter(|s| !s.is_empty())?.into_iter().max().unwrap_or(0);
                let who: Vec<String> = sent.iter().filter_map(|x| x.tab.id.map(chip)).collect();
                Some(Evidence { kind: EvidenceKind::Questions, at, detail: format!("{}'s interview is done: confirm it in the questions panel", who.join(", ")) })
            }),
            WhenRun::TeamApproved => world.team_approved.get(&crate::plan_watch::key_of(&self.project)).filter(|&&at| at >= self.started_at).map(|&at| Evidence { kind: EvidenceKind::TeamApproved, at, detail: "you approved the team's agent files".into() }),
            WhenRun::ReviewsRead => world.reviews.get(&crate::plan_watch::key_of(&self.project)).filter(|&&at| at >= self.started_at).map(|&at| Evidence { kind: EvidenceKind::Reviews, at, detail: "both reviews are written (Standards and Spec)".into() }),
        };
        match evidence {
            Some(e) => (StepStateKind::Ready, Some(e), None),
            None => (StepStateKind::Waiting, None, None),
        }
    }

    /// `finished:<ids>`'s evidence: every step named (each earlier than step `i`) finished (or was
    /// approved), and none missing; the latest turn end is its time.
    fn finished_all(&self, ids: &[String], i: usize, before: &[StepState]) -> Option<Evidence> {
        let js: Option<Vec<usize>> = ids.iter().map(|id| self.step_index(id).filter(|&j| j < i && matches!(before[j].state, StepStateKind::Finished | StepStateKind::Approved))).collect();
        let js = js.filter(|js| !js.is_empty())?;
        let sent: Vec<&Sent> = js.iter().flat_map(|&j| &self.steps[j].sent).collect();
        let at = sent.iter().filter_map(|x| x.finished.or(x.approved)).max().unwrap_or(0);
        let who: Vec<String> = sent.iter().filter_map(|x| x.tab.id.map(chip)).collect();
        Some(Evidence { kind: EvidenceKind::TurnEnd, at, detail: format!("{} ended {} turn{}; no subagents running", who.join(", "), if who.len() == 1 { "its" } else { "their" }, if who.len() == 1 { "" } else { "s" }) })
    }

    /// Whether every step is done with: finished, approved, skipped or refused as planned.
    pub fn done(info: &RunInfo, run: &Run) -> bool {
        info.steps.iter().zip(&run.steps).all(|(v, s)| matches!(v.state, StepStateKind::Finished | StepStateKind::Approved | StepStateKind::Skipped) || s.refused.is_some())
    }

    /// The tabs this run names (to tell which events concern it).
    pub fn names(&self, id: SessionId) -> bool {
        self.steps.iter().any(|s| s.tabs.iter().chain(s.sent.iter().map(|x| &x.tab)).any(|t| t.id == Some(id)))
    }

    /// After a restart: every tab is gone (this supervisor run's ids name other tabs).
    pub fn forget_tabs(&mut self) {
        for s in &mut self.steps {
            for t in s.tabs.iter_mut().chain(s.sent.iter_mut().map(|x| &mut x.tab)) {
                t.id = None;
            }
        }
        self.asks.clear();
    }
}

/// Why a run ends by itself: done when every step is done with.
pub fn end_reason(info: &RunInfo, run: &Run) -> Option<RunEndReason> {
    Run::done(info, run).then_some(RunEndReason::Done)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::playbooks::format;

    /// A run of built-in `id`, step tabs as given (`None`: its own, e.g. a new tab not started).
    fn run_of(id: &str, tabs: &[&[SessionId]]) -> Run {
        let p = format::builtin(id).unwrap();
        let steps = p
            .steps
            .iter()
            .enumerate()
            .map(|(i, s)| StepRun::new(&s.id, &s.to, s.mode, s.effort, &s.when, format::with_goal(&s.text, "offline"), tabs.get(i).map(|t| t.iter().map(|&id| Tab::live(id, None)).collect()).unwrap_or_default(), "C:\\work".into(), None, Vec::new(), None))
            .collect();
        Run { id: "r1".into(), n: 1, project: "C:\\work".into(), name: p.name, goal: "offline".into(), started_at: 1000, steps, asks: Vec::new(), asked: Vec::new() }
    }

    struct T {
        run: Run,
        world: World,
        seq: Seq,
    }

    impl T {
        fn new(run: Run) -> Self {
            Self { run, world: World::default(), seq: 0 }
        }
        fn next(&mut self) -> Seq {
            self.seq += 1;
            self.seq
        }
        fn phase(&mut self, id: SessionId, p: Phase) {
            let s = self.next();
            self.world.tabs.entry(id).or_default().phase = Some((p, s, 5000 + s));
        }
        fn children(&mut self, id: SessionId, running: bool) {
            let s = self.next();
            let t = self.world.tabs.entry(id).or_default();
            if t.children && !running {
                t.child_end = s;
            }
            t.children = running;
        }
        fn send(&mut self, step: &str, id: SessionId) {
            let s = self.next();
            assert!(self.run.sent(step, Tab::live(id, None), s, 100 + s));
        }
        fn approve(&mut self, id: SessionId) {
            let s = self.next();
            self.run.approved(id, s, 9000 + s);
        }
        fn states(&mut self) -> Vec<StepStateKind> {
            self.run.advance(&self.world);
            self.run.view(&self.world, 7).steps.iter().map(|s| s.state).collect()
        }
        fn view(&mut self) -> RunInfo {
            self.run.advance(&self.world);
            self.run.view(&self.world, 7)
        }
    }

    use StepStateKind::*;

    /// C12's matrix for `finished:`: Sent with no Started; a turn end from before the send; a turn
    /// end while a child runs; after a child ends, only the Idle after it; Needs you is no end.
    #[test]
    fn finished_is_honest_sent_started_idle_after_the_send_and_no_child() {
        let mut t = T::new(run_of("builtin:build-feature", &[&[1]]));
        t.phase(1, Phase::Idle); // an Idle from before the send
        assert_eq!(t.states(), [Ready, Waiting, Waiting]);
        t.send("plan", 1);
        assert_eq!(t.states(), [Sent, Waiting, Waiting], "ready on Sent");
        t.phase(1, Phase::Working);
        t.phase(1, Phase::Idle);
        assert_eq!(t.states(), [Sent, Waiting, Waiting], "finished with no Started");
        // Another tab: Started, a turn with a child that outlives it.
        let mut t = T::new(run_of("builtin:build-feature", &[&[1]]));
        t.phase(1, Phase::Idle);
        t.send("plan", 1);
        assert!(t.run.started("plan", 1));
        assert_eq!(t.states(), [Sent, Waiting, Waiting], "a turn end from before the send counted");
        t.phase(1, Phase::Working);
        t.children(1, true);
        t.phase(1, Phase::Idle);
        assert_eq!(t.states(), [Sent, Waiting, Waiting], "ready with a child running");
        t.children(1, false);
        assert_eq!(t.states(), [Sent, Waiting, Waiting], "ready at the child's end, before the lead's next Idle");
        t.phase(1, Phase::Working);
        t.phase(1, Phase::NeedsYou);
        assert_eq!(t.states(), [Sent, Waiting, Waiting], "a turn ending in Needs you is no end");
        t.phase(1, Phase::Idle);
        let v = t.view();
        assert_eq!(v.steps.iter().map(|s| s.state).collect::<Vec<_>>(), [Finished, Ready, Waiting]);
        let e = v.steps[1].evidence.clone().unwrap();
        assert_eq!((e.kind, e.detail.as_str()), (EvidenceKind::TurnEnd, "S01 ended its turn; no subagents running"));
        assert_eq!(v.steps[1].sessions, [1], "step:plan names plan's tab");
        assert_eq!(v.steps[1].compose_id, "run-r1-build");
        assert_eq!(v.steps[1].ready_since, Some(7));
        // Finished stays: a new turn of its tab (the user typing) doesn't take it back.
        t.phase(1, Phase::Working);
        assert_eq!(t.states(), [Finished, Ready, Waiting]);
    }

    /// A join ("Decided 2026-11-27"): `finished:a,b` is ready only once **every** parent finished
    /// (AND); one parent is not enough, in either order; its evidence names both tabs. A run kept
    /// with the one-step form (`{"finished": "plan"}`) reads back as it was.
    #[test]
    fn a_join_waits_for_every_parent_and_the_old_form_reads_back() {
        let text = r#"{"schema": "kaava.playbook/1", "name": "J", "steps": [
  {"id": "a", "to": "pick", "mode": "ask", "effort": "low", "when": "now", "text": "a"},
  {"id": "b", "to": "pick", "mode": "ask", "effort": "low", "when": "now", "text": "b"},
  {"id": "c", "to": "step:a", "mode": "ask", "effort": "low", "when": "finished:a,b", "text": "c"}]}"#;
        let p = format::parse(text).unwrap();
        let own: [&[SessionId]; 2] = [&[1], &[2]];
        let steps = p.steps.iter().enumerate().map(|(i, s)| StepRun::new(&s.id, &s.to, s.mode, s.effort, &s.when, s.text.clone(), own.get(i).map(|t| t.iter().map(|&id| Tab::live(id, None)).collect()).unwrap_or_default(), r"C:\work".into(), None, Vec::new(), None)).collect();
        let run = Run { id: "r1".into(), n: 1, project: r"C:\work".into(), name: p.name, goal: String::new(), started_at: 1000, steps, asks: Vec::new(), asked: Vec::new() };
        assert_eq!(run.steps[2].when, WhenRun::FinishedAll(vec!["a".into(), "b".into()]));
        for first in [1, 2] {
            let mut t = T::new(run.clone());
            let finish = |t: &mut T, id: SessionId| {
                let step = if id == 1 { "a" } else { "b" };
                t.send(step, id);
                assert!(t.run.started(step, id));
                t.phase(id, Phase::Working);
                t.phase(id, Phase::Idle);
            };
            finish(&mut t, first);
            let half = t.states();
            assert_eq!(half[2], Waiting, "ready with one parent of two finished ({first} first)");
            finish(&mut t, 3 - first);
            let v = t.view();
            assert_eq!(v.steps.iter().map(|s| s.state).collect::<Vec<_>>(), [Finished, Finished, Ready]);
            let e = v.steps[2].evidence.clone().unwrap();
            assert_eq!(e.detail, "S01, S02 ended their turns; no subagents running", "both tabs named, in step order, whichever ended first");
            assert_eq!(v.steps[2].when, "finished:a,b");
        }
        // The one-step form, as runs kept before joins hold it.
        let old: WhenRun = serde_json::from_str(r#"{"finished": "plan"}"#).unwrap();
        assert_eq!((old.clone(), old.word()), (WhenRun::Finished("plan".into()), "finished:plan".to_owned()));
        assert_eq!(WhenRun::from(&When::Finished(vec!["plan".into()])), WhenRun::Finished("plan".into()));
    }

    /// An Idle seen before the Started receipt (the transcript read late) still counts once Started
    /// comes, if it was after the send: order is by sequence number, never by which came first.
    #[test]
    fn a_late_started_receipt_still_finishes_on_the_idle_after_the_send() {
        let mut t = T::new(run_of("builtin:fix-issue", &[&[2]]));
        t.send("repro", 2);
        t.phase(2, Phase::Working);
        t.phase(2, Phase::Idle);
        assert_eq!(t.states(), [Sent, Waiting]);
        t.run.started("repro", 2);
        assert_eq!(t.states(), [Finished, Ready]);
    }

    /// An ended tab ends its turn (its children gone with it); an unsent step to it is refused.
    #[test]
    fn an_ended_tab_finishes_a_started_step_and_refuses_the_next() {
        let mut t = T::new(run_of("builtin:fix-issue", &[&[2]]));
        t.send("repro", 2);
        t.run.started("repro", 2);
        t.children(2, true);
        let s = t.next();
        t.world.tabs.get_mut(&2).unwrap().ended = Some((s, 1234));
        let v = t.view();
        assert_eq!(v.steps[0].state, Finished);
        assert_eq!((v.steps[1].state, v.steps[1].refused.as_ref().map(|r| r.reason)), (Refused, Some(StepRefusalReason::Ended)));
    }

    /// `approved:`: an Approve from before the send never counts; one after does, for every tab.
    #[test]
    fn approved_counts_only_an_approve_after_the_send() {
        let mut run = run_of("builtin:build-feature", &[&[1]]);
        run.steps[1].target = Target::Own;
        run.steps[1].tabs = vec![Tab::live(1, None), Tab::live(3, None)];
        let mut t = T::new(run);
        t.approve(1); // before
        t.send("plan", 1);
        t.send("build", 1);
        t.send("build", 3);
        assert_eq!(t.states()[1..], [Sent, Waiting], "an Approve from before the send counted");
        t.approve(1);
        assert_eq!(t.states()[1..], [Sent, Waiting], "approved with one tab of two");
        t.approve(3);
        let v = t.view();
        assert_eq!(v.steps[1].state, Approved);
        assert_eq!(v.steps[2].state, Ready);
        assert_eq!(v.steps[2].evidence.as_ref().unwrap().detail, "you approved S01, S03's review");
        // The new tab's step: ready before its tab exists (Send starts it first).
        assert_eq!((v.steps[2].new_tabs, v.steps[2].spawned, v.steps[2].sessions.len()), (1, false, 0));
    }

    /// Hold holds a tab's steps not sent yet (ready or waiting); Release gives them back.
    #[test]
    fn hold_holds_a_tabs_steps_until_release() {
        let mut t = T::new(run_of("builtin:fix-issue", &[&[2]]));
        t.world.tabs.entry(2).or_default().held = true;
        assert_eq!(t.states(), [Held, Held]);
        t.world.tabs.get_mut(&2).unwrap().held = false;
        assert_eq!(t.states(), [Ready, Waiting]);
    }

    /// `tasks:`: every named task done in a plan read whole now; an unreadable plan, or one task
    /// not done, is not ready.
    #[test]
    fn tasks_need_a_readable_plan_with_each_task_done() {
        let mut run = run_of("builtin:fix-issue", &[&[2]]);
        run.steps[1].when = WhenRun::Tasks(vec!["1.1".into(), "1.2".into()]);
        let mut t = T::new(run);
        let key = crate::plan_watch::key_of("C:\\work");
        t.world.plans.insert(key.clone(), PlanNow { readable: true, done: ["1.1".to_owned()].into(), file: Some("docs/BUILD-PLAN.md".into()), at: 50 });
        assert_eq!(t.states()[1], Waiting, "one task of two done");
        t.world.plans.get_mut(&key).unwrap().done.insert("1.2".into());
        let v = t.view();
        assert_eq!(v.steps[1].state, Ready);
        assert_eq!(v.steps[1].evidence.as_ref().unwrap().detail, "tasks 1.1, 1.2 done in docs/BUILD-PLAN.md");
        t.world.plans.get_mut(&key).unwrap().readable = false;
        assert_eq!(t.states()[1], Waiting, "a plan task done in an unreadable plan");
    }

    /// The Chief of Staff's preset (§2.8): the spec waits for a done questions block read after the
    /// interview's send (one from before never counts); the build for an Approve of the agent files
    /// since the run started; `reviews_read` for both reviews since then.
    #[test]
    fn the_chief_of_staffs_conditions_come_from_evidence_after_the_send() {
        let mut t = T::new(run_of("builtin:cos", &[&[4]]));
        assert_eq!(t.states(), [Ready, Waiting, Waiting, Waiting]);
        let s = t.next();
        t.world.questions.insert(4, (s, 50)); // a done block from before the send
        t.send("interview", 4);
        assert_eq!(t.states()[1], Waiting, "a block read before the send counted");
        let s = t.next();
        t.world.questions.insert(4, (s, 6000));
        let v = t.view();
        assert_eq!((v.steps[1].state, v.steps[1].evidence.as_ref().map(|e| (e.kind, e.at))), (Ready, Some((EvidenceKind::Questions, 6000))));
        let key = crate::plan_watch::key_of("C:\\work");
        t.world.team_approved.insert(key.clone(), 999); // before the run started (1000)
        t.send("spec", 4);
        assert_eq!(t.states()[2], Waiting, "an Approve from before the run counted");
        t.world.team_approved.insert(key.clone(), 7000);
        let v = t.view();
        assert_eq!((v.steps[2].state, v.steps[2].evidence.as_ref().map(|e| e.kind)), (Ready, Some(EvidenceKind::TeamApproved)));
        // reviews_read, on a step of its own.
        let mut run = run_of("builtin:cos", &[&[4]]);
        run.steps[1].when = WhenRun::ReviewsRead;
        let mut t = T::new(run);
        t.send("interview", 4);
        assert_eq!(t.states()[1], Waiting);
        t.world.reviews.insert(key.clone(), 500);
        assert_eq!(t.states()[1], Waiting, "reviews from before the run");
        t.world.reviews.insert(key, 8000);
        let v = t.view();
        assert_eq!((v.steps[1].state, v.steps[1].evidence.as_ref().map(|e| e.kind)), (Ready, Some(EvidenceKind::Reviews)));
        assert_eq!(v.steps[1].when, "reviews_read");
    }

    /// The retarget question: asked once for the steps not sent that name the isolated tab;
    /// answered by a retarget (those steps, and the `step:` ones after them, go to the new tab) or
    /// no (`keep`). Nothing goes to the new tab without the answer.
    #[test]
    fn an_isolate_asks_once_and_only_the_click_retargets() {
        let mut t = T::new(run_of("builtin:build-feature", &[&[3]]));
        t.send("plan", 3);
        assert!(t.run.isolated(3, 5));
        assert!(!t.run.isolated(3, 5), "asked twice");
        let v = t.view();
        // `build` (step:plan, sent to S03) is asked about; `review` (a new tab) is not.
        assert_eq!(v.asks, [RetargetAsk { from: 3, to: 5, steps: vec!["build".into()] }]);
        assert_eq!(v.steps[1].sessions, [3], "retargeted without the click");
        assert_eq!(t.run.retarget(3, Tab::live(5, None), None).unwrap(), ["build"]);
        let v = t.view();
        assert!(v.asks.is_empty());
        assert_eq!(v.steps[1].sessions, [5]);
        // `keep` answers no; a sent step can't be retargeted.
        let mut t = T::new(run_of("builtin:fix-issue", &[&[3]]));
        t.send("repro", 3);
        t.run.isolated(3, 6);
        assert!(t.run.keep(3));
        assert_eq!(t.view().steps[1].sessions, [3]);
        assert_eq!(t.run.retarget(3, Tab::live(6, None), Some("repro")), Err(kaava_ipc::playbooks::RunRefusal::StepDone));
    }

    /// A run is done once every step is finished, approved, skipped or refused as planned.
    #[test]
    fn a_run_is_done_when_every_step_is_done_with() {
        let mut t = T::new(run_of("builtin:fix-issue", &[&[2]]));
        t.send("repro", 2);
        t.run.started("repro", 2);
        t.phase(2, Phase::Idle);
        let v = t.view();
        assert!(end_reason(&v, &t.run).is_none());
        t.run.steps[1].skipped = true;
        let v = t.view();
        assert_eq!(end_reason(&v, &t.run), Some(RunEndReason::Done));
    }

    /// After a restart every tab is gone: nothing reads ready from a tab of another supervisor run.
    #[test]
    fn after_a_restart_no_step_reads_ready_from_a_gone_tab() {
        let mut t = T::new(run_of("builtin:fix-issue", &[&[2]]));
        t.send("repro", 2);
        t.run.forget_tabs();
        // This run's S02 is another tab: its Idle says nothing about the run.
        t.phase(2, Phase::Idle);
        t.run.started("repro", 2);
        let v = t.view();
        // Its step not sent names a tab that is gone: refused (Retarget or Skip are the user's).
        assert_eq!(v.steps.iter().map(|s| s.state).collect::<Vec<_>>(), [Sent, Refused]);
        assert_eq!(v.steps[1].refused.as_ref().map(|r| r.reason), Some(StepRefusalReason::Ended));
        assert!(v.steps.iter().all(|s| s.sessions.is_empty()));
    }
}
