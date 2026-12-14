//! The runner's hub (the controller plan, M2.2; MC13): one per supervisor, in the link hub beside
//! the receipts. **No thread and no timer:** every call is an event the supervisor already has (a
//! receipt, a settled phase, an exit, the Spy's state, Hold, an Approve, a plan read, an Isolate)
//! or a client's message, handled on the caller's thread; while no run is active the frequent ones
//! (a settled phase, an exit, a receipt that isn't a run's) cost one atomic load or a prefix test.
//!
//! **It never types** (C11): nothing here calls the send primitive. A step's send is the composer's
//! own `compose`, whose `sent` and `started` receipts come back here by the message's id
//! (`run-<run>-<step>`).
//!
//! **Lock order:** this hub's lock is a leaf. It is taken under `sessions` (a settled phase, Hold,
//! a `sent`), under the receipts' lock (`started`), under the plan hub's and the link hub's
//! isolations; it takes no other lock but a connection's queue ([`Backlog::send`]) and hands
//! storage to the state thread ([`Store::submit`]).
//!
//! **Kept:** each run in `state.db`'s `runs`, sealed (`Kind::Run`; MC19), written when what is kept
//! changes; read back at start with every tab gone (a new supervisor run's ids name other tabs), so
//! nothing reads ready from a tab of the last run. Kept 7 days ([`RUN_KEEP_DAYS`]), gone with Clear
//! all.

use std::{
    collections::HashMap,
    hash::{Hash, Hasher},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
};

use kaava_ipc::{
    PermissionMode, ReceiptState, ServerMsg, SessionId,
    playbooks::{Effort, RunEndReason, RunInfo, RunRefusal},
};

use super::run::{PlanNow, Run, Seq, StepRun, Tab, World, end_reason};
use crate::{agents::Phase, backlog::Backlog, state::Store};

/// How long a run is kept (MC19): it ends `expired` then, and its row goes in the daily pass.
pub const RUN_KEEP_DAYS: u64 = 7;
const DAY_MS: u64 = 24 * 60 * 60 * 1000;
/// The most previews kept waiting for their Run plan.
pub const MAX_PREVIEWS: usize = 16;

/// A preview ([`kaava_ipc::ServerMsg::RunPlan`]) waiting for its `run_start`.
#[derive(Debug, Clone)]
pub struct Preview {
    pub plan_id: String,
    pub project: String,
    pub name: String,
    pub goal: String,
    pub n: u32,
    pub steps: Vec<StepRun>,
}

/// What a step's `run_spawn` starts: `count` tabs in `root` with `profile`, each isolated under the
/// name planned for it (none: plain `claude`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpawnPlan {
    pub root: String,
    pub profile: Option<String>,
    /// The step's model and effort: its new tabs' environment (`ANTHROPIC_MODEL`,
    /// `CLAUDE_CODE_EFFORT_LEVEL`), never an argument.
    pub model: Option<String>,
    pub effort: Effort,
    /// Its subagents' (`CLAUDE_CODE_SUBAGENT_MODEL`, `CLAUDE_CODE_SUBAGENT_EFFORT`).
    pub subagent_model: Option<String>,
    pub subagent_effort: Option<Effort>,
    /// The team's approved subagent files: no `CLAUDE_CODE_EFFORT_LEVEL` (`profiles::TabModels`).
    pub agent_files: bool,
    pub count: u8,
    pub isolated: Vec<kaava_ipc::playbooks::IsolatedName>,
}

#[derive(Default)]
struct HubState {
    runs: Vec<Run>,
    previews: Vec<Preview>,
    world: World,
    seq: Seq,
    watchers: Vec<Arc<Backlog>>,
    /// What each run's watchers were last told.
    told: HashMap<String, RunInfo>,
    /// The hash of each run as last handed to the store.
    kept: HashMap<String, u64>,
    next_n: u32,
    next_id: u64,
}

/// The runner's hub (see the module docs).
pub struct RunHub {
    st: Mutex<HubState>,
    /// Active runs: the frequent events look no further while there are none.
    active: AtomicUsize,
    store: OnceLock<Arc<Store>>,
    clock: Box<dyn Fn() -> u64 + Send + Sync>,
    /// Events that reached a run (C13's counter: none without one).
    wakes: AtomicU64,
    /// The Chief of Staff facts logged, newest last ([`FACTS_KEPT`] at most; the tests' record).
    facts: Mutex<Vec<String>>,
}

/// The Chief of Staff facts' log lines kept for the tests.
const FACTS_KEPT: usize = 16;

/// The supervisor log's line for a Chief of Staff fact (the plan's E2E fixes, B12): its name and,
/// for `questions_done`, the tab's id; never a path, a goal or any other text of the user's.
pub fn fact_line(fact: &str, session: Option<SessionId>) -> String {
    match session {
        Some(id) => format!("cos: {fact} (session {id})"),
        None => format!("cos: {fact}"),
    }
}

impl Default for RunHub {
    fn default() -> Self {
        Self::with_clock(Box::new(crate::agents::claude::clock::now_ms))
    }
}

fn hash_of(run: &Run) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    serde_json::to_string(run).unwrap_or_default().hash(&mut h);
    h.finish()
}

impl RunHub {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// A hub whose time (Unix ms) is `clock`'s (tests).
    pub fn with_clock(clock: Box<dyn Fn() -> u64 + Send + Sync>) -> Self {
        Self { st: Mutex::default(), active: AtomicUsize::new(0), store: OnceLock::new(), clock, wakes: AtomicU64::new(0), facts: Mutex::default() }
    }

    /// One line in the supervisor log for a fact that just became true (seen once per new value).
    fn log_fact(&self, line: String) {
        eprintln!("{line}");
        let mut f = self.facts.lock().unwrap();
        f.push(line);
        let over = f.len().saturating_sub(FACTS_KEPT);
        f.drain(..over);
    }

    /// The Chief of Staff facts logged so far, newest last (tests).
    pub fn facts_logged(&self) -> Vec<String> {
        self.facts.lock().unwrap().clone()
    }

    /// Whether a run is active (one atomic load).
    pub fn active(&self) -> bool {
        self.active.load(Ordering::Acquire) > 0
    }

    /// Events that reached a run so far (C13).
    pub fn wakes(&self) -> u64 {
        self.wakes.load(Ordering::Relaxed)
    }

    /// The runs kept in `store`, read back (on the state thread; every tab gone), and from now on
    /// each change kept there.
    pub fn load(&self, store: &Arc<Store>) {
        let _ = self.store.set(Arc::clone(store));
        let now = (self.clock)();
        let (runs, max_n) = store.exec(move |db| Ok((super::store::load_runs(db, now.saturating_sub(RUN_KEEP_DAYS * DAY_MS))?, super::store::max_n(db)?))).unwrap_or_else(|e| {
            eprintln!("the playbook runs could not be read ({e:#}); none is active");
            (Vec::new(), 0)
        });
        let mut st = self.st.lock().unwrap();
        st.next_n = st.next_n.max(max_n);
        for mut run in runs {
            run.forget_tabs();
            // Sequence numbers go on from the last run's, so "after the send" still holds.
            let top = run.steps.iter().flat_map(|s| s.sent.iter().map(|x| x.seq)).max().unwrap_or(0);
            st.seq = st.seq.max(top);
            st.kept.insert(run.id.clone(), hash_of(&run));
            st.runs.push(run);
        }
        self.active.store(st.runs.len(), Ordering::Release);
    }

    fn now(&self) -> u64 {
        (self.clock)()
    }

    // ---- Events ----

    /// A composer message's receipt: a run's step (`run-<run>-<step>`) sent or started in `session`.
    pub fn receipt(&self, id: &str, session: SessionId, state: ReceiptState) {
        let Some((run, step)) = id.strip_prefix("run-").and_then(|r| r.split_once('-')) else { return };
        if !matches!(state, ReceiptState::Sent | ReceiptState::Started) || !self.active() {
            return;
        }
        let at = self.now();
        let mut st = self.st.lock().unwrap();
        st.seq += 1;
        let seq = st.seq;
        let Some(r) = st.runs.iter_mut().find(|r| r.id == run) else { return };
        let changed = match state {
            ReceiptState::Sent => {
                let key = r.steps.iter().flat_map(|s| s.tabs.iter()).find(|t| t.id == Some(session)).and_then(|t| t.key.clone());
                r.sent(step, Tab::live(session, key), seq, at)
            }
            _ => r.started(step, session),
        };
        if changed {
            self.wakes.fetch_add(1, Ordering::Relaxed);
            let run = run.to_owned();
            self.touch(&mut st, |r| r.id == run);
        }
    }

    /// Tab `id`'s settled phase is `phase` (a settled change of its signals).
    pub fn phase(&self, id: SessionId, phase: Option<Phase>) {
        if !self.active() {
            return;
        }
        let at = self.now();
        let mut st = self.st.lock().unwrap();
        if st.world.tabs.get(&id).and_then(|t| t.phase.map(|p| p.0)) == phase {
            return;
        }
        st.seq += 1;
        let seq = st.seq;
        st.world.tabs.entry(id).or_default().phase = phase.map(|p| (p, seq, at));
        self.touch_tab(&mut st, id);
    }

    /// Tab `id`'s process ended.
    pub fn ended(&self, id: SessionId) {
        if !self.active() {
            return;
        }
        let at = self.now();
        let mut st = self.st.lock().unwrap();
        st.seq += 1;
        let seq = st.seq;
        st.world.tabs.entry(id).or_default().ended = Some((seq, at));
        self.touch_tab(&mut st, id);
    }

    /// Tab `id`'s Spy state: whether a subagent of it runs (one whose records don't say counts),
    /// and its permission mode. Kept whether or not a run is active (a child that started before a
    /// run still runs in it).
    pub fn spy(&self, id: SessionId, state: &kaava_ipc::SpyState) {
        use kaava_ipc::ChildState;
        let running = state.children.iter().any(|c| matches!(c.state, ChildState::Working | ChildState::Unknown));
        let mode = state.lead.permission_mode;
        let mut st = self.st.lock().unwrap();
        let t = st.world.tabs.entry(id).or_default();
        if t.children == running && t.permission_mode == mode {
            return;
        }
        let ended = t.children && !running;
        t.permission_mode = mode;
        st.seq += 1;
        let seq = st.seq;
        let t = st.world.tabs.entry(id).or_default();
        t.children = running;
        if ended {
            t.child_end = seq;
        }
        if self.active() {
            self.touch_tab(&mut st, id);
        }
    }

    /// Tab `id` is held (Hold) or released.
    pub fn held(&self, id: SessionId, on: bool) {
        let mut st = self.st.lock().unwrap();
        let t = st.world.tabs.entry(id).or_default();
        if t.held == on {
            return;
        }
        t.held = on;
        if self.active() {
            self.touch_tab(&mut st, id);
        }
    }

    /// Tab `id` was Approved (RV6) at `at`.
    pub fn approved(&self, id: SessionId, at: u64) {
        if !self.active() {
            return;
        }
        let mut st = self.st.lock().unwrap();
        st.seq += 1;
        let seq = st.seq;
        let mut hit = Vec::new();
        for r in &mut st.runs {
            if r.approved(id, seq, at) {
                hit.push(r.id.clone());
            }
        }
        if !hit.is_empty() {
            self.wakes.fetch_add(1, Ordering::Relaxed);
            self.touch(&mut st, |r| hit.contains(&r.id));
        }
    }

    /// Isolate moved tab `from` to tab `to` (`isolated`): each run naming `from` asks once.
    pub fn isolated(&self, from: SessionId, to: SessionId) {
        if !self.active() {
            return;
        }
        let mut st = self.st.lock().unwrap();
        let mut hit = Vec::new();
        for r in &mut st.runs {
            if r.isolated(from, to) {
                hit.push(r.id.clone());
            }
        }
        if !hit.is_empty() {
            self.wakes.fetch_add(1, Ordering::Relaxed);
            self.touch(&mut st, |r| hit.contains(&r.id));
        }
    }

    /// Folder `key`'s plan was read (its `plan` message): the `tasks:` condition's facts.
    pub fn plan(&self, key: &str, msg: &ServerMsg) {
        let ServerMsg::Plan { plan, error, seen_at, file, .. } = msg else { return };
        let now = PlanNow {
            readable: plan.is_some() && error.is_none(),
            done: plan.iter().flat_map(|p| p.tasks.iter()).filter(|t| t.state == kaava_ipc::plan::TaskState::Done).map(|t| t.id.clone()).collect(),
            file: file.clone(),
            at: seen_at.unwrap_or(0),
        };
        let mut st = self.st.lock().unwrap();
        if st.world.plans.get(key) == Some(&now) {
            return;
        }
        st.world.plans.insert(key.to_owned(), now);
        if self.active() {
            let key = key.to_owned();
            self.touch(&mut st, |r| crate::plan_watch::key_of(&r.project) == key);
        }
    }

    /// Tab `id`'s newest `kaava-questions` block was read and says `"done": true` (the questions
    /// reader, on the client's `questions_reply`): `questions_done:<id>`'s fact. Once per block.
    pub fn questions_done(&self, id: SessionId, at: u64) {
        let mut st = self.st.lock().unwrap();
        if st.world.questions.get(&id).is_some_and(|&(_, a)| a == at) {
            return;
        }
        st.seq += 1;
        let seq = st.seq;
        st.world.questions.insert(id, (seq, at));
        self.log_fact(fact_line("questions_done", Some(id)));
        if self.active() {
            self.wakes.fetch_add(1, Ordering::Relaxed);
            self.touch_tab(&mut st, id);
        }
    }

    /// The user approved folder `key`'s agent files at `at` (`agent_files_write` written):
    /// `team_approved`'s fact.
    pub fn team_approved(&self, key: &str, at: u64) {
        self.project_fact("team_approved", key, at, |w| &mut w.team_approved);
    }

    /// Both review files of folder `key`'s goal were read whole at `at` (the cos reader):
    /// `reviews_read`'s fact.
    pub fn reviews_read(&self, key: &str, at: u64) {
        self.project_fact("reviews_read", key, at, |w| &mut w.reviews);
    }

    fn project_fact(&self, fact: &str, key: &str, at: u64, map: impl Fn(&mut super::run::World) -> &mut HashMap<String, u64>) {
        let mut st = self.st.lock().unwrap();
        if map(&mut st.world).get(key) == Some(&at) {
            return;
        }
        map(&mut st.world).insert(key.to_owned(), at);
        self.log_fact(fact_line(fact, None));
        if self.active() {
            let key = key.to_owned();
            self.touch(&mut st, |r| crate::plan_watch::key_of(&r.project) == key);
        }
    }

    /// What is known now of tabs about to join a run (their settled phase, whether held or ended),
    /// for the ones not seen yet.
    pub fn seed(&self, tabs: &[(SessionId, Option<Phase>, bool, bool)]) {
        let at = self.now();
        let mut st = self.st.lock().unwrap();
        for &(id, phase, held, ended) in tabs {
            st.seq += 1;
            let seq = st.seq;
            let t = st.world.tabs.entry(id).or_default();
            if t.phase.is_none() {
                t.phase = phase.map(|p| (p, seq, at));
            }
            t.held = held;
            if ended && t.ended.is_none() {
                t.ended = Some((seq, at));
            }
        }
    }

    /// Tab `id`'s permission mode, as its transcript last said (MC20).
    pub fn permission_mode(&self, id: SessionId) -> Option<PermissionMode> {
        self.st.lock().unwrap().world.tabs.get(&id).and_then(|t| t.permission_mode)
    }

    // ---- Client messages ----

    /// The number the next run will have, and a fresh id.
    pub fn next_number(&self) -> (u32, String) {
        let mut st = self.st.lock().unwrap();
        st.next_id += 1;
        let id = format!("{:012x}", (uuid::Uuid::new_v4().as_u128() as u64 ^ st.next_id) & 0xffff_ffff_ffff);
        (st.next_n + 1, id)
    }

    /// Keeps preview `p` for its `run_start` (the newest [`MAX_PREVIEWS`]).
    pub fn preview(&self, p: Preview) {
        let mut st = self.st.lock().unwrap();
        st.previews.retain(|x| x.plan_id != p.plan_id);
        st.previews.push(p);
        let over = st.previews.len().saturating_sub(MAX_PREVIEWS);
        st.previews.drain(..over);
    }

    /// Preview `plan_id`, taken (a preview starts one run at most).
    pub fn take_preview(&self, plan_id: &str) -> Option<Preview> {
        let mut st = self.st.lock().unwrap();
        let i = st.previews.iter().position(|p| p.plan_id == plan_id)?;
        Some(st.previews.remove(i))
    }

    /// Starts `run`: refused while its project has an active run (MC19: one per project).
    pub fn begin(&self, run: Run) -> Result<RunInfo, RunRefusal> {
        let mut st = self.st.lock().unwrap();
        self.expire(&mut st);
        let key = crate::plan_watch::key_of(&run.project);
        if st.runs.iter().any(|r| crate::plan_watch::key_of(&r.project) == key) {
            return Err(RunRefusal::OneActiveRun);
        }
        st.next_n = st.next_n.max(run.n);
        let id = run.id.clone();
        st.runs.push(run);
        self.active.store(st.runs.len(), Ordering::Release);
        self.touch(&mut st, |r| r.id == id);
        st.told.get(&id).cloned().ok_or(RunRefusal::NoRun)
    }

    /// What step `step` of run `run_id` starts, or why nothing.
    pub fn spawn_plan(&self, run_id: &str, step: &str) -> Result<SpawnPlan, RunRefusal> {
        let st = self.st.lock().unwrap();
        let r = st.runs.iter().find(|r| r.id == run_id).ok_or(RunRefusal::NoRun)?;
        let i = r.step_index(step).ok_or(RunRefusal::NoStep)?;
        let s = &r.steps[i];
        if s.new_tabs == 0 || !s.sent.is_empty() || s.skipped || s.refused.is_some() {
            return Err(RunRefusal::StepDone);
        }
        if s.spawned {
            return Err(RunRefusal::Spawned);
        }
        Ok(SpawnPlan { root: s.root.clone(), profile: s.profile.clone(), model: s.model.clone(), effort: s.effort, subagent_model: s.subagent_model.clone(), subagent_effort: s.subagent_effort, agent_files: s.agent_files, count: s.new_tabs, isolated: s.isolated.clone() })
    }

    /// Step `step`'s new tabs started: `tabs` (their worktrees' names as made, for an isolated one).
    pub fn spawned(&self, run_id: &str, step: &str, tabs: Vec<Tab>, names: Vec<kaava_ipc::playbooks::IsolatedName>) -> Result<RunInfo, RunRefusal> {
        self.change(run_id, |r| {
            let i = r.step_index(step).ok_or(RunRefusal::NoStep)?;
            if !names.is_empty() {
                r.steps[i].isolated = names;
            }
            r.spawned(i, tabs);
            Ok(())
        })
    }

    pub fn skip(&self, run_id: &str, step: &str) -> Result<RunInfo, RunRefusal> {
        self.change(run_id, |r| {
            let i = r.step_index(step).ok_or(RunRefusal::NoStep)?;
            let s = &mut r.steps[i];
            if !s.sent.is_empty() || s.skipped {
                return Err(RunRefusal::StepDone);
            }
            s.skipped = true;
            Ok(())
        })
    }

    /// The steps not sent that name `from` (only `step`) name `to` instead; or, with `keep`, the
    /// question about `from` answered no.
    pub fn retarget(&self, run_id: &str, from: SessionId, to: Tab, step: Option<&str>, keep: bool) -> Result<RunInfo, RunRefusal> {
        self.change(run_id, |r| {
            if keep {
                r.keep(from);
                return Ok(());
            }
            r.retarget(from, to, step).map(|_| ())
        })
    }

    /// Ends run `run_id` (the user's End run).
    pub fn end(&self, run_id: &str) -> Result<(), RunRefusal> {
        let mut st = self.st.lock().unwrap();
        let i = st.runs.iter().position(|r| r.id == run_id).ok_or(RunRefusal::NoRun)?;
        self.finish(&mut st, i, RunEndReason::Ended);
        Ok(())
    }

    /// Clear all: every run ends `cleared`, forgotten (the store deletes their rows itself).
    pub fn cleared(&self) {
        let mut st = self.st.lock().unwrap();
        let ids: Vec<String> = st.runs.drain(..).map(|r| r.id).collect();
        st.previews.clear();
        for id in ids {
            st.told.remove(&id);
            st.kept.remove(&id);
            Self::tell(&mut st.watchers, ServerMsg::RunEnded { run_id: id, reason: RunEndReason::Cleared });
        }
        self.active.store(0, Ordering::Release);
    }

    /// From now on `backlog` is told every run's state at each change, and each run's end; told
    /// each active run now.
    pub fn watch(&self, backlog: &Arc<Backlog>) {
        let mut st = self.st.lock().unwrap();
        self.expire(&mut st);
        let HubState { runs, world, told, .. } = &mut *st;
        let now = (self.clock)();
        for r in runs.iter_mut() {
            r.advance(world);
            let info = r.view(world, now);
            told.insert(r.id.clone(), info.clone());
            backlog.send(ServerMsg::Run { run: Box::new(info) });
        }
        st.watchers.retain(|b| !b.is_finished());
        if !st.watchers.iter().any(|b| Arc::ptr_eq(b, backlog)) {
            st.watchers.push(Arc::clone(backlog));
        }
    }

    /// The active runs now (tests, and the server's replies).
    pub fn runs(&self) -> Vec<RunInfo> {
        let mut st = self.st.lock().unwrap();
        let HubState { runs, world, .. } = &mut *st;
        let now = (self.clock)();
        runs.iter_mut().map(|r| r.view(world, now)).collect()
    }

    /// Run `run_id` as kept (tests).
    pub fn run(&self, run_id: &str) -> Option<Run> {
        self.st.lock().unwrap().runs.iter().find(|r| r.id == run_id).cloned()
    }

    // ---- Inside ----

    fn change(&self, run_id: &str, f: impl FnOnce(&mut Run) -> Result<(), RunRefusal>) -> Result<RunInfo, RunRefusal> {
        let mut st = self.st.lock().unwrap();
        let r = st.runs.iter_mut().find(|r| r.id == run_id).ok_or(RunRefusal::NoRun)?;
        f(r)?;
        let id = run_id.to_owned();
        self.touch(&mut st, |r| r.id == id);
        // The reply: as told (a run that just ended says its last state).
        Ok(st.told.get(run_id).cloned().unwrap_or_else(|| {
            let HubState { runs, world, .. } = &mut *st;
            runs.iter_mut().find(|r| r.id == run_id).map(|r| r.view(world, 0)).expect("the run")
        }))
    }

    fn touch_tab(&self, st: &mut HubState, id: SessionId) {
        if st.runs.iter().any(|r| r.names(id)) {
            self.wakes.fetch_add(1, Ordering::Relaxed);
            self.touch(st, |r| r.names(id));
        }
    }

    /// Each run `which` picks: advanced, its watchers told if its state changed, kept if what is
    /// kept changed, ended if every step is done with.
    fn touch(&self, st: &mut HubState, which: impl Fn(&Run) -> bool) {
        self.expire(st);
        let now = (self.clock)();
        let mut done = Vec::new();
        let HubState { runs, world, told, kept, watchers, .. } = &mut *st;
        for (i, r) in runs.iter_mut().enumerate().filter(|(_, r)| which(r)) {
            r.advance(world);
            let info = r.view(world, now);
            if told.get(&r.id) != Some(&info) {
                told.insert(r.id.clone(), info.clone());
                Self::tell(watchers, ServerMsg::Run { run: Box::new(info.clone()) });
            }
            let h = hash_of(r);
            if kept.get(&r.id) != Some(&h) {
                kept.insert(r.id.clone(), h);
                self.keep(r, None, now);
            }
            if end_reason(&info, r).is_some() {
                done.push(i);
            }
        }
        for i in done.into_iter().rev() {
            self.finish(st, i, RunEndReason::Done);
        }
    }

    /// Runs kept past [`RUN_KEEP_DAYS`] end `expired` (checked at each event and watch: no timer).
    fn expire(&self, st: &mut HubState) {
        let cutoff = (self.clock)().saturating_sub(RUN_KEEP_DAYS * DAY_MS);
        while let Some(i) = st.runs.iter().position(|r| r.started_at < cutoff) {
            self.finish(st, i, RunEndReason::Expired);
        }
    }

    fn finish(&self, st: &mut HubState, i: usize, reason: RunEndReason) {
        let r = st.runs.remove(i);
        let now = (self.clock)();
        self.keep(&r, Some(reason), now);
        st.told.remove(&r.id);
        st.kept.remove(&r.id);
        self.active.store(st.runs.len(), Ordering::Release);
        Self::tell(&mut st.watchers, ServerMsg::RunEnded { run_id: r.id, reason });
    }

    /// Hands run `r` to the state thread, sealed (ended with `reason`, when it has).
    fn keep(&self, r: &Run, ended: Option<RunEndReason>, now: u64) {
        let Some(store) = self.store.get() else { return };
        let r = r.clone();
        store.submit(move |db| {
            if let Err(e) = super::store::save_run(db, &r, ended, now) {
                eprintln!("a playbook run was not kept: {e:#}");
            }
        });
    }

    fn tell(watchers: &mut Vec<Arc<Backlog>>, msg: ServerMsg) {
        watchers.retain(|b| !b.is_finished());
        for b in watchers.iter() {
            b.send(msg.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicU64;

    use kaava_ipc::playbooks::StepStateKind;
    use serde_json::Value;

    use super::*;
    use crate::playbooks::format;

    const MARKER: &str = "kaava-m2-marker-c19-7f3a";

    /// The E2E run (2026-11-28) couldn't tell from the supervisor log whether the preset's facts
    /// fired: each new one is one line, once, with no path or text of the user's.
    #[test]
    fn each_new_chief_of_staff_fact_is_one_log_line_without_the_users_text() {
        let hub = RunHub::default();
        hub.questions_done(3, 10);
        hub.questions_done(3, 10); // the same read again: no new line
        hub.team_approved(r"c:\users\someone\secret-project", 11);
        hub.team_approved(r"c:\users\someone\secret-project", 11);
        hub.reviews_read(r"c:\users\someone\secret-project", 12);
        assert_eq!(hub.facts_logged(), ["cos: questions_done (session 3)", "cos: team_approved", "cos: reviews_read"]);
        assert!(hub.facts_logged().iter().all(|l| !l.contains("secret") && !l.contains('\\')));
    }

    fn hub_at(clock: Arc<AtomicU64>) -> RunHub {
        RunHub::with_clock(Box::new(move || clock.load(Ordering::SeqCst)))
    }

    /// A run of built-in `id` in project `project`, its first step to tab `lead`.
    fn run_of(id: &str, run_id: &str, project: &str, lead: SessionId, goal: &str, started_at: u64) -> Run {
        let p = format::builtin(id).unwrap();
        let steps = p
            .steps
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let tabs = if i == 0 { vec![Tab::live(lead, Some(format!("key-{lead}")))] } else { Vec::new() };
                StepRun::new(&s.id, &s.to, s.mode, s.effort, &s.when, format::with_goal(&s.text, goal), tabs, project.into(), None, Vec::new(), None)
            })
            .collect();
        Run { id: run_id.into(), n: 1, project: project.into(), name: p.name, goal: goal.into(), started_at, steps, asks: Vec::new(), asked: Vec::new() }
    }

    fn told(b: &Backlog) -> Vec<Value> {
        b.write(usize::MAX).into_iter().filter_map(|t| serde_json::from_str::<Value>(&t).ok()).collect()
    }

    fn states(v: &Value) -> Vec<String> {
        v["run"]["steps"].as_array().unwrap().iter().map(|s| s["state"].as_str().unwrap().to_owned()).collect()
    }

    fn idle(h: &RunHub, id: SessionId) {
        h.phase(id, Some(Phase::Working));
        h.phase(id, Some(Phase::Idle));
    }

    /// A send linked to its step by its compose id: Sent, Started, its tab's turn ended → the next
    /// step ready, every watcher told once per change (an event that changes nothing tells nobody).
    #[test]
    fn a_runs_steps_move_on_their_receipts_and_turn_ends_only() {
        let clock = Arc::new(AtomicU64::new(10_000));
        let h = hub_at(Arc::clone(&clock));
        let b = Arc::new(Backlog::new(1 << 20, 1));
        h.watch(&b);
        let info = h.begin(run_of("builtin:fix-issue", "abc", "C:\\work", 1, "the crash", 10_000)).unwrap();
        assert_eq!(info.steps[0].compose_id, "run-abc-repro");
        assert_eq!(info.steps[0].text, "Reproduce the crash with a failing test, then stop.");
        assert_eq!(told(&b).iter().map(states).collect::<Vec<_>>(), [["ready", "waiting"]]);
        // Another message's receipts, another tab's turns: nothing (and no wake).
        let wakes = h.wakes();
        h.receipt("m1", 1, ReceiptState::Sent);
        h.receipt("run-zzz-repro", 1, ReceiptState::Sent);
        idle(&h, 7);
        assert_eq!(h.wakes(), wakes);
        assert!(told(&b).is_empty());
        h.receipt("run-abc-repro", 1, ReceiptState::Sent);
        h.receipt("run-abc-repro", 1, ReceiptState::Delivered);
        idle(&h, 1); // before Started: not finished
        h.receipt("run-abc-repro", 1, ReceiptState::Started);
        let msgs = told(&b);
        assert_eq!(msgs.iter().map(states).collect::<Vec<_>>(), [["sent", "waiting"], ["finished", "ready"]]);
        let last = msgs.last().unwrap();
        assert_eq!(last["run"]["steps"][1]["evidence"]["kind"], "turn_end");
        assert_eq!(last["run"]["steps"][1]["sessions"], serde_json::json!([1]));
        // The second step sent and finished: the run is done, its end told.
        h.receipt("run-abc-fix", 1, ReceiptState::Sent);
        h.receipt("run-abc-fix", 1, ReceiptState::Started);
        idle(&h, 1);
        let msgs = told(&b);
        assert_eq!(msgs.last().unwrap(), &serde_json::json!({"type": "run_ended", "run_id": "abc", "reason": "done"}));
        assert!(!h.active());
    }

    /// One active run per project (MC19); another project's is fine; End run frees the project.
    #[test]
    fn a_project_has_one_active_run() {
        let h = hub_at(Arc::new(AtomicU64::new(1)));
        h.begin(run_of("builtin:fix-issue", "a1", "C:\\work", 1, "g", 1)).unwrap();
        assert_eq!(h.begin(run_of("builtin:fix-issue", "a2", "c:\\WORK\\", 2, "g", 1)).unwrap_err(), RunRefusal::OneActiveRun);
        assert!(h.begin(run_of("builtin:fix-issue", "a3", "C:\\other", 3, "g", 1)).is_ok());
        h.end("a1").unwrap();
        assert!(h.begin(run_of("builtin:fix-issue", "a2", "C:\\work", 2, "g", 1)).is_ok());
        assert_eq!(h.end("nope"), Err(RunRefusal::NoRun));
    }

    /// Hold holds the run's steps for that tab; a child that started before the run still counts.
    #[test]
    fn hold_and_a_child_from_before_the_run_are_read_fresh() {
        let h = hub_at(Arc::new(AtomicU64::new(1)));
        // The Spy says tab 1 has a subagent running, before any run.
        let mut spy = kaava_ipc::SpyState::default();
        spy.children.push(kaava_ipc::Child { id: "a1".into(), kind: kaava_ipc::ChildKind::Subagent, name: "x".into(), agent_type: None, model: None, effort: None, goal: None, state: kaava_ipc::ChildState::Working, started_at: 0, finished_at: None, tools: 0, last_tool: None, depth: 1, parent: None, branch: None, has_result: false, tokens: None, files_n: None });
        h.spy(1, &spy);
        h.begin(run_of("builtin:fix-issue", "r", "C:\\w", 1, "g", 1)).unwrap();
        h.held(1, true);
        assert_eq!(h.runs()[0].steps.iter().map(|s| s.state).collect::<Vec<_>>(), [StepStateKind::Held, StepStateKind::Held]);
        h.held(1, false);
        h.receipt("run-r-repro", 1, ReceiptState::Sent);
        h.receipt("run-r-repro", 1, ReceiptState::Started);
        idle(&h, 1);
        assert_eq!(h.runs()[0].steps[1].state, StepStateKind::Waiting, "ready with a child running");
        // A child in a state its records don't say counts as running.
        spy.children[0].state = kaava_ipc::ChildState::Unknown;
        h.spy(1, &spy);
        idle(&h, 1);
        assert_eq!(h.runs()[0].steps[1].state, StepStateKind::Waiting, "ready with a child of unknown state");
        spy.children[0].state = kaava_ipc::ChildState::Done;
        h.spy(1, &spy);
        idle(&h, 1);
        assert_eq!(h.runs()[0].steps[1].state, StepStateKind::Ready);
    }

    /// An Approve before the send never counts; after it, it does.
    #[test]
    fn an_approve_counts_only_after_the_send() {
        let h = hub_at(Arc::new(AtomicU64::new(1)));
        h.begin(run_of("builtin:build-feature", "r", "C:\\w", 1, "g", 1)).unwrap();
        h.approved(1, 5);
        h.receipt("run-r-plan", 1, ReceiptState::Sent);
        h.receipt("run-r-build", 1, ReceiptState::Sent);
        assert_eq!(h.runs()[0].steps[2].state, StepStateKind::Waiting, "an Approve from before the send counted");
        h.approved(1, 9);
        let v = h.runs();
        assert_eq!((v[0].steps[1].state, v[0].steps[2].state), (StepStateKind::Approved, StepStateKind::Ready));
        assert_eq!(v[0].steps[2].evidence.as_ref().unwrap().at, 9);
    }

    /// C19 and the restart: the goal and a step's text never in the clear in `state.db`, its WAL or
    /// its shared memory; a run read back after a restart with every tab gone (nothing ready from a
    /// tab of the last run, its sends kept); gone after Clear all; ended `expired` after 7 days and
    /// its row deleted by the daily pass.
    #[test]
    fn runs_are_sealed_read_back_with_their_tabs_gone_and_cleared() {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(dir.path()).unwrap());
        let clock = Arc::new(AtomicU64::new(crate::agents::claude::clock::now_ms()));
        let h = hub_at(Arc::clone(&clock));
        h.load(&store);
        let t0 = clock.load(Ordering::SeqCst);
        let mut run = run_of("builtin:fix-issue", "r1", "C:\\w", 4, MARKER, t0);
        run.steps[1].text = format!("and {MARKER} again");
        h.begin(run).unwrap();
        h.receipt("run-r1-repro", 4, ReceiptState::Sent);
        store.exec(|_| Ok(())).unwrap();
        let no_marker = |when: &str| {
            for name in ["state.db", "state.db-wal", "state.db-shm"] {
                let bytes = std::fs::read(dir.path().join(name)).unwrap_or_default();
                let utf16: Vec<u8> = MARKER.encode_utf16().flat_map(u16::to_le_bytes).collect();
                for needle in [MARKER.as_bytes().to_vec(), utf16] {
                    assert!(memchr::memmem::find(&bytes, &needle).is_none(), "{when}: the marker is in {name} in the clear");
                }
            }
        };
        no_marker("kept");
        // A restart: read back, its tab gone; this run's S04 is another tab, and its turn says nothing.
        let h2 = hub_at(Arc::clone(&clock));
        h2.load(&store);
        let v = h2.runs();
        assert_eq!(v.len(), 1);
        assert_eq!((v[0].goal.as_str(), v[0].steps[0].state, v[0].steps[1].state), (MARKER, StepStateKind::Sent, StepStateKind::Refused));
        h2.receipt("run-r1-repro", 4, ReceiptState::Started);
        idle(&h2, 4);
        assert_eq!(h2.runs()[0].steps[0].state, StepStateKind::Sent, "a gone tab's turn counted after a restart");
        // One active run per project holds across the restart.
        assert_eq!(h2.begin(run_of("builtin:fix-issue", "r2", "C:\\w", 1, "g", t0)).unwrap_err(), RunRefusal::OneActiveRun);
        // Clear all: ended, forgotten, its row gone.
        let b = Arc::new(Backlog::new(1 << 20, 1));
        h2.watch(&b);
        h2.cleared();
        store.exec(crate::state::expiry::clear_all).unwrap();
        assert!(told(&b).iter().any(|m| m == &serde_json::json!({"type": "run_ended", "run_id": "r1", "reason": "cleared"})));
        assert!(h2.runs().is_empty());
        let rows = || store.exec(|db| Ok(db.conn().query_row("SELECT count(*) FROM runs", [], |r| r.get::<_, i64>(0))?)).unwrap();
        assert_eq!(rows(), 0, "Clear all kept a run's row");
        no_marker("cleared");
        // Expiry: a run kept exactly 7 days is active; a millisecond later it ends `expired`.
        h2.begin(run_of("builtin:fix-issue", "r3", "C:\\w", 1, "g", t0)).unwrap();
        clock.store(t0 + RUN_KEEP_DAYS * DAY_MS, Ordering::SeqCst);
        h2.watch(&b);
        assert_eq!(h2.runs().len(), 1, "expired at the boundary");
        clock.store(t0 + RUN_KEEP_DAYS * DAY_MS + 1, Ordering::SeqCst);
        h2.watch(&b);
        assert!(told(&b).iter().any(|m| m == &serde_json::json!({"type": "run_ended", "run_id": "r3", "reason": "expired"})));
        store.exec(|db| super::super::store::expire(db, i64::MAX)).unwrap();
        assert_eq!(rows(), 0);
    }
}
