//! The Spy model (the Spy plan, Task 3; C§8), pure: a linked conversation's events
//! ([`super::tail::Event`]) and its subagents' meta files in, [`SpyState`] out. No file, thread or
//! clock of its own (every time is given), so the whole matrix (S1-S15) runs as unit tests.
//!
//! - **The children come from the meta files first** (`<session>/subagents/agent-<id>.meta.json`,
//!   the plan's D1): complete even when Kaava started watching late. A child the lead launched
//!   (its `Agent` call's result names it) is listed before its meta file is there.
//! - **A child's state** (D2): `failed` when its end says so (the lead's notification status, or
//!   an error result of its call); `done` when it finished (its meta's `finished`, the lead's
//!   notification, or the result of a foreground call), whichever comes first; `lost` when the
//!   session's process ended, or had already ended before this one started (a resumed
//!   conversation's), while it had not; `working` while it runs; `unknown` when its records don't
//!   say (a meta file that is not one). Nothing else is inferred.
//! - **The lead's tool now:** its last main-chain call with no result yet; its tool count.
//! - **Nesting** by the meta's `spawnDepth` and `parentAgentId`; at most [`DETAIL`] children in
//!   detail, the oldest finished folded into counts; [`RECENT`] tool calls kept per child.
//! - **The plan** from the lead's latest `TodoWrite` list, when it has one.
//! - **The lead's background jobs** (shells it runs with `run_in_background`): from the result
//!   that names its task (`backgroundTaskId`) to the notification naming its task or its call, or
//!   the session's end. Labelled by the call's description, else its command's first line.

use std::collections::{HashMap, HashSet, VecDeque};

use kaava_ipc::{Child, ChildKind, ChildState, Folded, Job, Lead, PlanCount, SpyState, ToolNow};
use serde_json::Value;

use crate::agents::record::{Event, cap_line};

/// The most children listed one by one.
pub const DETAIL: usize = 64;
/// The tool calls kept per child (its detail popover).
pub const RECENT: usize = 8;
/// The most calls with no result yet kept (a result never written can't grow it without bound).
const OPEN_MAX: usize = 64;
/// The most ends kept of tasks that are no child (background shells).
const NOTES_MAX: usize = 1024;
/// The most background jobs kept (the oldest dropped first: a notification never written can't
/// grow them without bound).
pub const JOBS_MAX: usize = 16;

/// A subagent's meta file's fields the Spy uses.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Meta {
    pub agent_type: Option<String>,
    pub description: Option<String>,
    pub tool_use_id: Option<String>,
    pub spawn_depth: Option<u8>,
    pub parent: Option<String>,
    pub model: Option<String>,
    /// Its reasoning effort (`effort`), when Claude Code records one.
    pub effort: Option<String>,
    pub finished: bool,
    pub branch: Option<String>,
}

/// One read of a meta file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MetaRead {
    Meta(Meta),
    /// Not a meta file (not JSON, not an object): its child is `unknown`, never a guess.
    Bad,
}

/// Parses a meta file's bytes.
pub fn parse_meta(bytes: &[u8]) -> MetaRead {
    let Ok(Value::Object(o)) = serde_json::from_slice::<Value>(bytes) else { return MetaRead::Bad };
    let text = |k: &str| o.get(k).and_then(Value::as_str).map(cap_line).filter(|s| !s.is_empty());
    MetaRead::Meta(Meta {
        agent_type: text("agentType"),
        description: text("description"),
        tool_use_id: o.get("toolUseId").and_then(Value::as_str).map(str::to_owned),
        spawn_depth: o.get("spawnDepth").and_then(Value::as_u64).and_then(|d| u8::try_from(d).ok()),
        parent: o.get("parentAgentId").and_then(Value::as_str).map(str::to_owned),
        // `model` when it was asked for, else the one Claude picked (most meta files: Task 1).
        model: text("model").or_else(|| text("pickedEffortModel")),
        effort: text("effort"),
        finished: o.get("finished").and_then(Value::as_bool).unwrap_or(false),
        branch: text("worktreeBranch"),
    })
}

/// A notification's status, as a child's end.
fn ended_as(status: Option<&str>) -> Option<ChildState> {
    match status? {
        "completed" | "complete" | "done" | "success" | "succeeded" => Some(ChildState::Done),
        "failed" | "error" | "errored" | "killed" | "stopped" | "cancelled" | "canceled" | "aborted" => Some(ChildState::Failed),
        _ => None,
    }
}

#[derive(Debug, Clone, Default)]
struct AgentCall {
    description: Option<String>,
    agent_type: Option<String>,
    /// What its prompt asks for (`record::goal_of`).
    goal: Option<String>,
    at: Option<u64>,
    /// The child its result named.
    agent: Option<String>,
    /// Its result: whether an error, and when.
    result: Option<(bool, Option<u64>)>,
    background: bool,
}

#[derive(Debug, Clone, Default)]
struct ChildRec {
    /// The order it became known in (launch order when nothing better says).
    seq: u64,
    meta: Option<Meta>,
    bad_meta: bool,
    tool_use_id: Option<String>,
    tools: u32,
    recent: VecDeque<ToolNow>,
    /// Its own calls with no result yet.
    open: Vec<String>,
    first_at: Option<u64>,
    /// Its latest record's time.
    last_at: Option<u64>,
    /// The last time any of its files was written (Unix ms).
    written_at: Option<u64>,
    /// When it was first seen finished.
    finished_at: Option<u64>,
}

/// One conversation's Spy (see the module docs).
#[derive(Debug, Clone, Default)]
pub struct Spy {
    /// The session's process started (Unix ms): a child last written before it can't be running.
    process_start: Option<u64>,
    /// It ended (Unix ms).
    ended_at: Option<u64>,
    lead_tools: u32,
    lead_open: Vec<(String, ToolNow)>,
    calls: HashMap<String, AgentCall>,
    children: HashMap<String, ChildRec>,
    /// Background tasks' ends, as told, by task id (a child's id when the task was one).
    notes: HashMap<String, (Option<ChildState>, Option<u64>)>,
    seq: u64,
    todos: Option<PlanCount>,
    waiting: Option<String>,
    /// The lead's permission mode, as its transcript last recorded it (the controller plan, M2.9).
    mode: Option<kaava_ipc::PermissionMode>,
    model: Option<crate::agents::record::Model>,
    /// The lead's shell calls run in the background with no result yet: their label, by call id.
    launching: HashMap<String, String>,
    /// Its background jobs running, in launch order, each with its call's id.
    jobs: Vec<(String, Job)>,
    /// Bumped by every change that may change [`Self::state`] (the watch's "nothing new" test).
    version: u64,
    /// The children whose rows may have changed since [`Self::current`] last built them (SM1: a
    /// pass rebuilds those, not all of them); `all_dirty`: every child's may have (an agent call,
    /// the session's end, a restart of the lead's transcript).
    dirty: HashSet<String>,
    all_dirty: bool,
    /// What [`Self::current`] built last, kept up to date row by row.
    built: Option<Built>,
    /// Child rows built, and whole states built (tests' counters: SM1, a pass's work is to grow with
    /// the children that changed only).
    rows_built: u64,
    full_builds: u64,
}

/// [`Spy::current`]'s state, with what places each listed child in it.
#[derive(Debug, Clone, Default)]
struct Built {
    state: SpyState,
    /// Each child's place as built: its sort key, its parent and its state.
    keys: HashMap<String, Placed>,
    /// Each listed (not folded) child's index in `state.children`.
    at: HashMap<String, usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Placed {
    started_at: u64,
    seq: u64,
    parent: Option<String>,
    state: ChildState,
}

impl Spy {
    /// The Spy of a conversation whose process started at `process_start` (Unix ms), if known.
    pub fn new(process_start: Option<u64>) -> Self {
        Self { process_start, ..Self::default() }
    }

    /// A number that changes whenever [`Self::state`] may have: the same number, the same state.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// Child rows built so far by [`Self::current`] (a test's counter).
    pub fn rows_built(&self) -> u64 {
        self.rows_built
    }

    /// Whole states built so far by [`Self::current`] (a test's counter).
    pub fn full_builds(&self) -> u64 {
        self.full_builds
    }

    fn touch(&mut self, child: &str) {
        self.version += 1;
        if !self.all_dirty && !self.dirty.contains(child) {
            self.dirty.insert(child.to_owned());
        }
    }

    fn touch_all(&mut self) {
        self.version += 1;
        self.all_dirty = true;
        self.dirty.clear();
    }

    /// The lead's transcript was read again from its start: what it said is forgotten (the meta
    /// files' children stay).
    pub fn lead_restarted(&mut self) {
        self.touch_all();
        self.lead_tools = 0;
        self.lead_open.clear();
        self.calls.clear();
        self.todos = None;
        self.notes.clear();
        self.mode = None;
        self.model = None;
        self.launching.clear();
        self.jobs.clear();
    }

    /// The permission mode the lead's transcript recorded last in a read (the controller plan,
    /// M2.9): shown as it is, never switched.
    pub fn lead_mode(&mut self, mode: Option<&str>) {
        if let Some(m) = mode {
            let m = Some(kaava_ipc::PermissionMode::of(m));
            if m != self.mode {
                self.version += 1;
                self.mode = m;
            }
        }
    }

    /// The model of the lead's newest turn in a read, if it had one.
    pub fn lead_model(&mut self, model: Option<crate::agents::record::Model>) {
        if model.is_some() && model != self.model {
            self.version += 1;
            self.model = model;
        }
    }

    /// The lead's new events.
    pub fn lead(&mut self, events: &[Event]) {
        self.version += 1;
        for e in events {
            match e {
                Event::ToolUse { sidechain: true, .. } | Event::ToolResult { sidechain: true, .. } => {}
                Event::ToolUse { id, name, target, at, agent, todos, background, .. } => {
                    self.lead_tools += 1;
                    if let Some(label) = background
                        && self.launching.len() < OPEN_MAX
                    {
                        self.launching.insert(id.clone(), label.clone());
                    }
                    self.lead_open.push((id.clone(), ToolNow { name: name.clone(), target: target.clone(), since: at.unwrap_or(0), waiting: None }));
                    if self.lead_open.len() > OPEN_MAX {
                        self.lead_open.remove(0);
                    }
                    if let Some(a) = agent {
                        // A call a child's row may name (its meta file's `toolUseId`): every row.
                        self.touch_all();
                        self.calls.insert(id.clone(), AgentCall { description: a.description.clone(), agent_type: a.subagent_type.clone(), goal: a.goal.clone(), at: *at, ..AgentCall::default() });
                    }
                    if let Some(t) = todos {
                        self.todos = (t.total > 0).then_some(PlanCount { done: t.done, total: t.total });
                    }
                }
                Event::ToolResult { id, is_error, at, async_agent, agent, background_task, .. } => {
                    let launched = self.lead_open.iter().find(|(o, _)| o == id).map(|(_, t)| (t.name.clone(), t.since));
                    self.lead_open.retain(|(o, _)| o != id);
                    if let Some(label) = self.launching.remove(id)
                        && let Some(task) = background_task
                        && !*is_error
                    {
                        let (tool, since) = launched.unwrap_or_else(|| ("Bash".to_owned(), 0));
                        self.jobs.retain(|(_, j)| j.id != *task);
                        self.jobs.push((id.clone(), Job { id: task.clone(), tool, label, started_at: if since > 0 { since } else { at.unwrap_or(0) } }));
                        if self.jobs.len() > JOBS_MAX {
                            self.jobs.remove(0);
                        }
                    }
                    let named = async_agent.clone().or_else(|| agent.as_ref().map(|(a, _)| a.clone()));
                    let Some(call) = self.calls.get_mut(id) else { continue };
                    self.all_dirty = true;
                    self.dirty.clear();
                    call.result = Some((*is_error, *at));
                    call.background = async_agent.is_some();
                    if named.is_some() {
                        call.agent.clone_from(&named);
                    }
                    if let Some(a) = named {
                        let seq = self.next_seq();
                        let c = self.children.entry(a).or_insert_with(|| ChildRec { seq, ..ChildRec::default() });
                        c.tool_use_id = Some(id.clone());
                    }
                }
                Event::TaskNotification { task_id, tool_use_id, status, at } => {
                    // A background job's end, by its task or its call.
                    self.jobs.retain(|(call, j)| j.id != *task_id && tool_use_id.as_deref() != Some(call.as_str()));
                    self.noted(task_id, status.as_deref(), *at);
                }
                Event::Compacted { .. } => {}
            }
        }
    }

    /// A background task's end, as its parent was told. A background shell's end is told the same
    /// way, so a notification never makes a child: only a child known from its launch or its meta
    /// file reads it.
    fn noted(&mut self, task_id: &str, status: Option<&str>, at: Option<u64>) {
        self.touch(task_id);
        // No status: it ended, and said no more. A status Kaava does not know: unknown.
        self.notes.insert(task_id.to_owned(), (if status.is_none() { Some(ChildState::Done) } else { ended_as(status) }, at));
        if self.notes.len() > NOTES_MAX
            && let Some(k) = self.notes.keys().find(|k| !self.children.contains_key(*k)).cloned()
        {
            self.notes.remove(&k);
        }
    }

    /// Child `agent`'s meta file, read; `written_at`: its write time (Unix ms).
    pub fn meta(&mut self, agent: &str, read: MetaRead, written_at: Option<u64>) {
        self.touch(agent);
        let seq = self.next_seq();
        let c = self.children.entry(agent.to_owned()).or_insert_with(|| ChildRec { seq, ..ChildRec::default() });
        c.written_at = c.written_at.max(written_at);
        match read {
            MetaRead::Meta(m) => {
                if m.finished && c.finished_at.is_none() {
                    c.finished_at = written_at;
                }
                if c.tool_use_id.is_none() {
                    c.tool_use_id = m.tool_use_id.clone();
                }
                c.meta = Some(m);
                c.bad_meta = false;
            }
            MetaRead::Bad => c.bad_meta = c.meta.is_none(),
        }
    }

    /// Child `agent`'s own transcript was read again from its start.
    pub fn child_restarted(&mut self, agent: &str) {
        self.touch(agent);
        if let Some(c) = self.children.get_mut(agent) {
            c.tools = 0;
            c.recent.clear();
            c.open.clear();
        }
    }

    /// Child `agent`'s new events (from its own transcript); `written_at`: the file's write time.
    pub fn child(&mut self, agent: &str, events: &[Event], written_at: Option<u64>) {
        self.touch(agent);
        let seq = self.next_seq();
        let c = self.children.entry(agent.to_owned()).or_insert_with(|| ChildRec { seq, ..ChildRec::default() });
        c.written_at = c.written_at.max(written_at);
        let mut notes = Vec::new();
        for e in events {
            match e {
                // Its own children's ends (nested subagents).
                Event::TaskNotification { task_id, status, at, .. } => notes.push((task_id, status, *at)),
                Event::ToolUse { id, name, target, at, .. } => {
                    c.tools += 1;
                    c.first_at = c.first_at.or(*at);
                    c.last_at = c.last_at.max(*at);
                    c.open.push(id.clone());
                    c.recent.push_back(ToolNow { name: name.clone(), target: target.clone(), since: at.unwrap_or(0), waiting: None });
                    if c.recent.len() > RECENT {
                        c.recent.pop_front();
                    }
                }
                Event::ToolResult { id, at, .. } => {
                    c.open.retain(|o| o != id);
                    c.last_at = c.last_at.max(*at);
                }
                Event::Compacted { .. } => {}
            }
        }
        for (task, status, at) in notes {
            self.noted(task, status.as_deref(), at);
        }
    }

    /// The session's process ended at `at` (Unix ms): every child not finished is lost.
    pub fn ended(&mut self, at: u64) {
        self.touch_all();
        self.ended_at.get_or_insert(at);
        self.lead_open.clear();
        self.waiting = None;
        // Its background shells end with its process.
        self.launching.clear();
        self.jobs.clear();
    }

    /// What the pid file says the session waits for (its `waitingFor` while `status` is
    /// `waiting`), or nothing. Whether that changed what it said.
    pub fn waiting(&mut self, what: Option<String>) -> bool {
        let what = what.map(|w| cap_line(&w));
        let changed = std::mem::replace(&mut self.waiting, what.clone()) != what;
        if changed {
            self.version += 1;
        }
        changed
    }

    /// Whether the lead launched a child whose meta file is not there yet (the watch then looks for
    /// the `subagents` folder).
    pub fn expects_children(&self) -> bool {
        self.calls.values().any(|c| c.agent.as_ref().is_none_or(|a| self.children.get(a).is_none_or(|r| r.meta.is_none())))
    }

    /// The children known, by id (the watch reads their files).
    pub fn child_ids(&self) -> impl Iterator<Item = &str> {
        self.children.keys().map(String::as_str)
    }

    /// Child `agent`'s last tool calls, oldest first (its detail), or `None` if it is not known.
    pub fn detail(&self, agent: &str) -> Option<Vec<ToolNow>> {
        self.children.get(agent).map(|c| c.recent.iter().cloned().collect())
    }

    fn next_seq(&mut self) -> u64 {
        self.seq += 1;
        self.seq
    }

    /// The child's state (see the module docs).
    fn state_of(&self, id: &str, c: &ChildRec) -> (ChildState, Option<u64>) {
        let call = c.tool_use_id.as_ref().and_then(|t| self.calls.get(t));
        let noted = self.notes.get(id).copied();
        // Its end, as told: a failure first, then a finish, whichever came.
        if let Some((Some(ChildState::Failed), at)) = noted {
            return (ChildState::Failed, at);
        }
        if let Some(call) = call
            && let Some((true, at)) = call.result
        {
            return (ChildState::Failed, at);
        }
        if let Some((Some(s), at)) = noted {
            return (s, at.or(c.finished_at));
        }
        if c.meta.as_ref().is_some_and(|m| m.finished) {
            return (ChildState::Done, c.finished_at);
        }
        if let Some(call) = call
            && let Some((false, at)) = call.result
            && !call.background
        {
            return (ChildState::Done, at);
        }
        if noted.is_some() {
            // An end with a status Kaava doesn't know.
            return (ChildState::Unknown, None);
        }
        // Not finished: lost if the process is gone, or was gone before this one started.
        if self.ended_at.is_some() {
            return (ChildState::Lost, self.ended_at);
        }
        let last = c.written_at.max(c.last_at).max(call.and_then(|k| k.at.max(k.result.and_then(|r| r.1)))).max(noted.and_then(|n| n.1));
        if let (Some(last), Some(start)) = (last, self.process_start)
            && last < start
        {
            return (ChildState::Lost, None);
        }
        if c.bad_meta && call.is_none() {
            return (ChildState::Unknown, None);
        }
        if c.meta.is_some() || call.is_some() {
            return (ChildState::Working, None);
        }
        (ChildState::Unknown, None)
    }

    /// Child `id`'s row as sent, with its sort key (when it started, then the order it became known
    /// in).
    fn row(&self, id: &str, c: &ChildRec) -> (u64, u64, Child) {
        let call = c.tool_use_id.as_ref().and_then(|t| self.calls.get(t));
        let (state, finished_at) = self.state_of(id, c);
        let meta = c.meta.as_ref();
        let name = meta.and_then(|m| m.description.clone()).or_else(|| call.and_then(|k| k.description.clone())).unwrap_or_else(|| "a subagent".to_owned());
        let started_at = call.and_then(|k| k.at).or(c.first_at).or(c.written_at).unwrap_or(0);
        let last_tool = c.recent.back().cloned();
        (
            started_at,
            c.seq,
            Child {
                id: id.to_owned(),
                kind: ChildKind::Subagent,
                name,
                agent_type: meta.and_then(|m| m.agent_type.clone()).or_else(|| call.and_then(|k| k.agent_type.clone())),
                model: meta.and_then(|m| m.model.clone()),
                effort: meta.and_then(|m| m.effort.clone()),
                goal: call.and_then(|k| k.goal.clone()),
                state,
                started_at,
                finished_at: if state == ChildState::Working || state == ChildState::Unknown { None } else { finished_at },
                tools: c.tools,
                last_tool,
                depth: meta.and_then(|m| m.spawn_depth).unwrap_or(1).max(1),
                parent: meta.and_then(|m| m.parent.clone()),
                branch: meta.and_then(|m| m.branch.clone()),
                has_result: false,
                tokens: None,
                files_n: None,
            },
        )
    }

    /// The lead's part of the state: its call now, its count, its mode.
    fn lead_now(&self) -> Lead {
        let tool = self.lead_open.last().map(|(_, t)| ToolNow { waiting: self.waiting.clone(), ..t.clone() });
        Lead { tool, tools: self.lead_tools, permission_mode: self.mode, model: self.model.as_ref().map(|m| m.id.clone()), effort: self.model.as_ref().and_then(|m| m.effort.clone()) }
    }

    /// Everything known, as sent (see the module docs), built whole.
    pub fn state(&self) -> SpyState {
        let list: Vec<(u64, u64, Child)> = self.children.iter().map(|(id, c)| self.row(id, c)).collect();
        let (children, folded) = arrange(list);
        SpyState { lead: self.lead_now(), children, folded, plan: self.todos, jobs: self.jobs_now(), sent: Vec::new() }
    }

    fn jobs_now(&self) -> Vec<Job> {
        self.jobs.iter().map(|(_, j)| j.clone()).collect()
    }

    /// [`Self::state`], kept: only the rows of the children that changed since the last call are
    /// built again, and put in place when nothing about where they go changed (when it started, its
    /// parent, its state past [`DETAIL`]); a new child, or one that moves, builds the whole state
    /// again (SM1: a pass's work grows with the children that changed, not with all of them).
    pub fn current(&mut self) -> &SpyState {
        let in_place = !self.all_dirty && self.built.is_some() && self.refresh_rows();
        if !in_place {
            self.build_whole();
        }
        self.all_dirty = false;
        self.dirty.clear();
        let lead = self.lead_now();
        let plan = self.todos;
        let jobs = self.jobs_now();
        let built = self.built.as_mut().expect("built");
        built.state.lead = lead;
        built.state.plan = plan;
        built.state.jobs = jobs;
        &built.state
    }

    /// The dirty children's rows put in place in the kept state, or `false` (nothing changed) when
    /// one of them is new or goes elsewhere.
    fn refresh_rows(&mut self) -> bool {
        let Some(built) = self.built.as_ref() else { return false };
        let folding = built.keys.len() > DETAIL;
        let mut rows = Vec::with_capacity(self.dirty.len());
        for id in &self.dirty {
            // A notification for a task that is no child: no row.
            let Some(c) = self.children.get(id) else { continue };
            let Some(was) = built.keys.get(id) else { return false };
            let (started_at, seq, child) = self.row(id, c);
            self.rows_built += 1;
            if was.started_at != started_at || was.seq != seq || was.parent != child.parent || (folding && was.state != child.state) {
                return false;
            }
            rows.push(child);
        }
        let built = self.built.as_mut().expect("built");
        for child in rows {
            if let Some(k) = built.keys.get_mut(&child.id) {
                k.state = child.state;
            }
            if let Some(&i) = built.at.get(&child.id) {
                built.state.children[i] = child;
            }
        }
        true
    }

    fn build_whole(&mut self) {
        let list: Vec<(u64, u64, Child)> = self.children.iter().map(|(id, c)| self.row(id, c)).collect();
        self.rows_built += list.len() as u64;
        self.full_builds += 1;
        let keys = list.iter().map(|(started_at, seq, c)| (c.id.clone(), Placed { started_at: *started_at, seq: *seq, parent: c.parent.clone(), state: c.state })).collect();
        let (children, folded) = arrange(list);
        let at = children.iter().enumerate().map(|(i, c)| (c.id.clone(), i)).collect();
        self.built = Some(Built { state: SpyState { lead: Lead::default(), children, folded, plan: None, jobs: Vec::new(), sent: Vec::new() }, keys, at });
    }
}

/// `list`'s rows in launch order, the oldest finished past [`DETAIL`] folded into counts, as a
/// tree ([`tree`]).
fn arrange(mut list: Vec<(u64, u64, Child)>) -> (Vec<Child>, Folded) {
    list.sort_by_key(|(at, seq, _)| (*at, *seq));
    let mut children: Vec<Child> = list.into_iter().map(|(_, _, c)| c).collect();
    let mut folded = Folded::default();
    // Past DETAIL, the oldest finished fold into counts.
    let mut over = children.len().saturating_sub(DETAIL);
    if over > 0 {
        children.retain(|c| {
            if over == 0 || matches!(c.state, ChildState::Working | ChildState::Unknown) {
                return true;
            }
            over -= 1;
            match c.state {
                ChildState::Done => folded.done += 1,
                ChildState::Failed => folded.failed += 1,
                _ => folded.lost += 1,
            }
            false
        });
    }
    (tree(children), folded)
}

/// `flat` (in launch order) as a tree, depth first: each child right after its parent, in launch
/// order among its siblings; one whose parent is not known is a root.
fn tree(flat: Vec<Child>) -> Vec<Child> {
    let ids: std::collections::HashSet<String> = flat.iter().map(|c| c.id.clone()).collect();
    let mut kids: HashMap<Option<String>, Vec<Child>> = HashMap::new();
    for c in flat {
        let parent = c.parent.clone().filter(|p| ids.contains(p) && *p != c.id);
        kids.entry(parent).or_default().push(c);
    }
    let mut out = Vec::with_capacity(ids.len());
    let mut stack: Vec<Child> = kids.remove(&None).unwrap_or_default().into_iter().rev().collect();
    while let Some(c) = stack.pop() {
        if let Some(mine) = kids.remove(&Some(c.id.clone())) {
            stack.extend(mine.into_iter().rev());
        }
        out.push(c);
    }
    // A cycle of parents (no root): listed as they came, never lost.
    for (_, rest) in kids {
        out.extend(rest);
    }
    out
}