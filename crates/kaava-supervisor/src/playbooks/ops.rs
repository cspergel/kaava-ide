//! The `playbooks` messages, on the supervisor's facts (the controller plan, M2.2-M2.3): the
//! preview's refusals (MC14) and the shared-copy warning (MC15), Run plan, a step's new tabs
//! (MC7 and MC15: exactly `claude`, or `claude --worktree <name>` built only by `worktree.rs`),
//! skip, retarget, end, and the saved playbooks. **Nothing here types** (C11): a step's text goes
//! out only as the composer's own `compose`, on the user's Enter.

use std::sync::Arc;

use kaava_ipc::{
    Program, ServerMsg, SessionId,
    playbooks::{Effort, EnvLine, IsolatedName, MAX_RUN_NEW_TABS, NewTab, PlannedStep, PlaybookInfo, Recipient, RunPick, RunRefusal, SharedCopy, StepMode, StepRefusal, StepRefusalReason},
};

use super::{
    format::{self, Playbook, To},
    hub::Preview,
    run::{Run, StepRun, Tab},
};
use crate::{agents::claude::worktree, agents::Phase, backlog::Backlog, session::SessionManager};

/// What the runner reads of one tab (`SessionManager::run_tabs`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabFact {
    pub id: SessionId,
    pub key: Option<String>,
    pub program: Program,
    /// Its agent takes the composer's messages (`caps.composer`).
    pub composer: bool,
    pub alive: bool,
    pub held: bool,
    /// The folder it works in: its link's, else its start folder.
    pub folder: Option<String>,
    pub phase: Option<Phase>,
}

fn fold(p: &str) -> String {
    crate::plan_watch::key_of(p)
}

/// Whether folder `folder` is project `project` or inside it.
fn inside(folder: &str, project: &str) -> bool {
    let (f, p) = (fold(folder), fold(project));
    f == p || f.strip_prefix(&p).is_some_and(|rest| rest.starts_with('\\') || p.ends_with('\\'))
}

/// The worktree (its root, folded) folder `folder` works in: its repository's root, else itself.
fn copy_of(folder: &str) -> String {
    fold(&worktree::repo_root(std::path::Path::new(folder)).map_or_else(|| folder.to_owned(), |r| r.to_string_lossy().into_owned()))
}

fn refusal(reason: StepRefusalReason, detail: Option<String>) -> Option<StepRefusal> {
    Some(StepRefusal { reason, detail })
}

/// Whether tab `t` may be a step's recipient (MC14): a live Claude tab whose agent takes the
/// composer's messages.
fn recipient_refusal(t: Option<&TabFact>) -> Option<StepRefusal> {
    match t {
        None => refusal(StepRefusalReason::Ended, Some("no such tab".into())),
        Some(t) if t.program != Program::Claude => refusal(StepRefusalReason::NotClaude, None),
        Some(t) if !t.composer => refusal(StepRefusalReason::NoComposer, None),
        Some(t) if !t.alive => refusal(StepRefusalReason::Ended, None),
        Some(_) => None,
    }
}

/// The worktree base names of a step's isolated tabs: `kaava-r<NN>-<step>`, numbered when more
/// than one.
fn bases(n: u32, step: &str, count: u8) -> Vec<String> {
    let base = format!("kaava-r{n:02}-{}", step.replace('_', "-"));
    if count <= 1 { vec![base] } else { (1..=count).map(|k| format!("{base}-{k}")).collect() }
}

/// The names `worktree.rs` plans for a step's isolated tabs in `root` (its preflight's refusal
/// instead, when it refuses).
fn plan_names(root: &str, n: u32, step: &str, count: u8) -> Result<Vec<IsolatedName>, StepRefusal> {
    bases(n, step, count)
        .iter()
        .map(|b| {
            worktree::plan_named(std::path::Path::new(root), b, None).map(|p| worktree::info(&p.name)).map(|w| IsolatedName { name: w.name, branch: w.branch }).map_err(|e| {
                let reason = match e {
                    worktree::Refused::NotARepo => StepRefusalReason::NotARepo,
                    worktree::Refused::Network => StepRefusalReason::Network,
                    worktree::Refused::Synced(_) => StepRefusalReason::Synced,
                    worktree::Refused::TooLong(_) => StepRefusalReason::TooLong,
                    worktree::Refused::NoName => StepRefusalReason::NoName,
                };
                StepRefusal { reason, detail: Some(e.to_string()) }
            })
        })
        .collect()
}

/// The preview ([`kaava_ipc::ClientMsg::RunCheck`]): playbook `p` in project `project` with goal
/// `goal`. Starts nothing, types nothing, writes nothing (`worktree.rs`'s preflight reads files).
pub fn check(m: &SessionManager, project: &str, p: &Playbook, goal: &str, picks: &[RunPick]) -> ServerMsg {
    let tabs = m.run_tabs();
    let hub = m.runs();
    let by_id = |id: SessionId| tabs.iter().find(|t| t.id == id);
    let lead = tabs.iter().filter(|t| t.program == Program::Claude && t.composer && t.alive && t.folder.as_deref().is_some_and(|f| inside(f, project))).min_by_key(|t| t.id);
    let (n, run_id) = hub.next_number();
    let mut steps: Vec<StepRun> = Vec::with_capacity(p.steps.len());
    let mut planned: Vec<PlannedStep> = Vec::with_capacity(p.steps.len());
    let mut new_tabs = 0usize;
    for s in &p.steps {
        let root = s.root.clone().unwrap_or_else(|| project.to_owned());
        let mut refused = None;
        let mut own: Vec<Tab> = Vec::new();
        let mut names: Vec<IsolatedName> = Vec::new();
        let recipients: Vec<Recipient> = match &s.to {
            To::Lead => match lead {
                Some(t) => {
                    own.push(Tab::live(t.id, t.key.clone()));
                    vec![Recipient { session_id: Some(t.id), new: None, permission_mode: hub.permission_mode(t.id) }]
                }
                None => {
                    refused = refusal(StepRefusalReason::NoLead, None);
                    Vec::new()
                }
            },
            To::Pick => match picks.iter().find(|k| k.step == s.id) {
                Some(k) => {
                    refused = recipient_refusal(by_id(k.session_id));
                    if refused.is_none() {
                        own.push(Tab::live(k.session_id, by_id(k.session_id).and_then(|t| t.key.clone())));
                    }
                    vec![Recipient { session_id: Some(k.session_id), new: None, permission_mode: hub.permission_mode(k.session_id) }]
                }
                None => {
                    refused = refusal(StepRefusalReason::NoPick, None);
                    Vec::new()
                }
            },
            To::Step(from) => planned.iter().find(|x| &x.id == from).map(|x| x.to.clone()).unwrap_or_default(),
            To::New { count, isolated } => {
                new_tabs += usize::from(*count);
                if new_tabs > MAX_RUN_NEW_TABS {
                    refused = refusal(StepRefusalReason::TooManyNewTabs, None);
                }
                if let Some(id) = &s.profile
                    && let Err(e) = m.choose_profile(Some(id), Some(&root))
                {
                    refused = refused.or(refusal(StepRefusalReason::NoProfile, Some(format!("{e:#}"))));
                }
                if *isolated {
                    match plan_names(&root, n, &s.id, *count) {
                        Ok(ns) => names = ns,
                        Err(r) => refused = refused.or(Some(r)),
                    }
                }
                (0..usize::from(*count)).map(|k| Recipient { session_id: None, new: Some(NewTab { root: root.clone(), profile: s.profile.clone(), isolated: names.get(k).cloned() }), permission_mode: None }).collect()
            }
        };
        let text = format::with_goal(&s.text, goal);
        // A new tab's model and effort variables, exactly as its spawn merges them (the project's
        // setting, then the step's): the preview says what the tab will start with.
        let env = if matches!(s.to, To::New { .. }) { env_lines(&m.project_model_vars(Some(&root)), &step_env(s.model.as_deref(), s.effort, s.subagent_model.as_deref(), s.subagent_effort, s.agent_files)) } else { Vec::new() };
        planned.push(PlannedStep { id: s.id.clone(), to: recipients, mode: s.mode, effort: s.effort, when: s.when.word(), text: text.clone(), refused: refused.clone(), model: s.model.clone(), subagent_model: s.subagent_model.clone(), subagent_effort: s.subagent_effort, env });
        let mut step = StepRun::new(&s.id, &s.to, s.mode, s.effort, &s.when, text, own, root, s.profile.clone(), names, refused);
        step.model = s.model.clone();
        step.subagent_model = s.subagent_model.clone();
        step.subagent_effort = s.subagent_effort;
        step.agent_files = s.agent_files;
        steps.push(step);
    }
    let shared_copy = shared_copies(p, &planned, &tabs);
    let plan_id = format!("p{run_id}");
    hub.preview(Preview { plan_id: plan_id.clone(), project: project.to_owned(), name: p.name.clone(), goal: goal.to_owned(), n, steps });
    ServerMsg::RunPlan { plan_id, project: project.to_owned(), name: p.name.clone(), goal: goal.to_owned(), steps: planned, shared_copy, new_tabs: u8::try_from(new_tabs).unwrap_or(u8::MAX) }
}

/// The shared-copy warning (MC15): steps that can run at once (both `now`, or both after the same
/// step), going to different tabs that work in one copy (an existing tab's worktree; a new plain
/// tab works in its folder's), at least one of them not a Review.
pub fn shared_copies(p: &Playbook, planned: &[PlannedStep], tabs: &[TabFact]) -> Vec<SharedCopy> {
    let copies_of = |i: usize| -> Vec<(String, String)> {
        planned[i]
            .to
            .iter()
            .filter_map(|r| match (&r.session_id, &r.new) {
                (Some(id), _) => tabs.iter().find(|t| t.id == *id).and_then(|t| t.folder.as_deref()).map(|f| (copy_of(f), format!("s{id}"))),
                (None, Some(n)) if n.isolated.is_none() => Some((copy_of(&n.root), format!("new-{i}"))),
                _ => None,
            })
            .collect()
    };
    let mut out: Vec<SharedCopy> = Vec::new();
    for i in 0..p.steps.len() {
        for j in i + 1..p.steps.len() {
            let (a, b) = (&p.steps[i], &p.steps[j]);
            if a.when != b.when || planned[i].refused.is_some() || planned[j].refused.is_some() || (a.mode == StepMode::Review && b.mode == StepMode::Review) {
                continue;
            }
            let (ca, cb) = (copies_of(i), copies_of(j));
            for (wa, ta) in &ca {
                if let Some((_, _)) = cb.iter().find(|(wb, tb)| wb == wa && tb != ta) {
                    match out.iter_mut().find(|c| &c.worktree == wa) {
                        Some(c) => {
                            for id in [&a.id, &b.id] {
                                if !c.steps.contains(id) {
                                    c.steps.push(id.clone());
                                }
                            }
                        }
                        None => out.push(SharedCopy { steps: vec![a.id.clone(), b.id.clone()], worktree: wa.clone() }),
                    }
                }
            }
        }
    }
    for c in &mut out {
        c.steps.sort_by_key(|s| p.steps.iter().position(|x| &x.id == s));
    }
    out
}

/// Run plan ([`kaava_ipc::ClientMsg::RunStart`]): preview `plan_id` started, steps `isolate` each
/// given its own copy (the warning's click: their tabs become new isolated ones, this run only).
/// Types nothing.
pub fn start(m: &SessionManager, plan_id: &str, isolate: &[String]) -> ServerMsg {
    let refuse = |reason, step: Option<&str>, detail: Option<String>| ServerMsg::RunRefused { reason, run_id: None, step: step.map(str::to_owned), detail };
    let hub = m.runs();
    let Some(p) = hub.take_preview(plan_id) else { return refuse(RunRefusal::NoPlan, None, None) };
    let run_id = p.plan_id.trim_start_matches('p').to_owned();
    let mut run = Run { id: run_id, n: p.n, project: p.project.clone(), name: p.name.clone(), goal: p.goal.clone(), started_at: crate::agents::claude::clock::now_ms(), steps: p.steps.clone(), asks: Vec::new(), asked: Vec::new() };
    for id in isolate {
        let Some(i) = run.step_index(id) else {
            hub.preview(p);
            return refuse(RunRefusal::NoStep, Some(id), None);
        };
        let count = if run.steps[i].new_tabs > 0 { run.steps[i].new_tabs } else { u8::try_from(run.tabs_of(i).len().max(1)).unwrap_or(1) };
        let names = plan_names(&run.steps[i].root, run.n, id, count);
        let s = &mut run.steps[i];
        s.target = super::run::Target::Own;
        s.tabs.clear();
        s.new_tabs = count;
        s.to = "new_isolated".into();
        match names {
            Ok(n) => s.isolated = n,
            Err(r) => s.refused = Some(r),
        }
    }
    let total: usize = run.steps.iter().map(|s| usize::from(s.new_tabs)).sum();
    if total > MAX_RUN_NEW_TABS {
        hub.preview(p);
        return refuse(RunRefusal::TooManyNewTabs, None, Some(format!("{total} new tabs; a run starts {MAX_RUN_NEW_TABS} at most")));
    }
    let seeds: Vec<_> = m.run_tabs().into_iter().filter(|t| run.names(t.id)).map(|t| (t.id, t.phase, t.held, !t.alive)).collect();
    hub.seed(&seeds);
    match hub.begin(run) {
        Ok(info) => ServerMsg::Run { run: Box::new(info) },
        Err(reason) => refuse(reason, None, None),
    }
}

/// A step's new tabs ([`kaava_ipc::ClientMsg::RunSpawn`]): each exactly `claude` in its folder, or
/// `claude --worktree <name>` (`worktree.rs` builds the flag; its preflight runs again), with its
/// profile (or the project's default). `spawned` for each to `sink`, the ignore-rule question when
/// one is due, then the run. The composer's message to them is held until each is linked and Idle.
pub fn spawn(m: &SessionManager, run_id: &str, step: &str, cols: u16, rows: u16, sink: &Arc<Backlog>) -> ServerMsg {
    let refuse = |reason, detail: Option<String>| ServerMsg::RunRefused { reason, run_id: Some(run_id.to_owned()), step: Some(step.to_owned()), detail };
    let hub = m.runs();
    let plan = match hub.spawn_plan(run_id, step) {
        Ok(p) => p,
        Err(r) => return refuse(r, None),
    };
    let mut tabs = Vec::new();
    let mut names = Vec::new();
    let mut failed = None;
    for k in 0..usize::from(plan.count) {
        let started = (|| -> anyhow::Result<(kaava_ipc::SessionInfo, Option<String>)> {
            let chosen = m.choose_profile(plan.profile.as_deref(), Some(&plan.root))?;
            let (mut spec, keys) = crate::programs::spawn_spec_profiled(Program::Claude, Some(plan.root.clone()), cols, rows, chosen.as_ref(), &m.secrets()).map_err(|e| anyhow::anyhow!(e))?;
            // The project's model and effort, over the profile's (a step's own override goes after).
            crate::project_model::apply(&mut spec, &m.project_model_vars(Some(&plan.root)));
            // The step's model and effort, and its subagents', as a launch profile would set them:
            // its environment only, over the profile's ("Decided 2026-11-27"); never an argument,
            // the key store untouched. One merge (`profiles::tab_vars`), as the preview's `env`.
            if let Some(env) = spec.env.as_mut() {
                crate::profiles::merge_tab_vars(env, &step_env(plan.model.as_deref(), plan.effort, plan.subagent_model.as_deref(), plan.subagent_effort, plan.agent_files));
            }
            let launch = crate::profiles::Launch::new(chosen.as_ref(), keys);
            match plan.isolated.get(k) {
                Some(name) => m.spawn_isolated_named(spec, &name.name, launch),
                None => m.spawn_with(Program::Claude, spec, launch).map(|s| (s, None)),
            }
        })();
        match started {
            Ok((info, ask)) => {
                if let Some(w) = &info.worktree {
                    names.push(IsolatedName { name: w.name.clone(), branch: w.branch.clone() });
                }
                tabs.push(Tab::live(info.session_id, info.key.clone()));
                sink.send(ServerMsg::Spawned { session: info });
                if let Some(path) = ask {
                    sink.send(ServerMsg::WorktreeIgnore { path });
                }
            }
            Err(e) => {
                failed = Some(format!("{e:#}"));
                break;
            }
        }
    }
    if tabs.is_empty() {
        return refuse(RunRefusal::SpawnFailed, failed);
    }
    let seeds: Vec<_> = tabs.iter().filter_map(|t| t.id).map(|id| (id, None, false, false)).collect();
    hub.seed(&seeds);
    match hub.spawned(run_id, step, tabs, names) {
        Ok(info) => {
            if let Some(why) = failed {
                sink.send(refuse(RunRefusal::SpawnFailed, Some(why)));
            }
            ServerMsg::Run { run: Box::new(info) }
        }
        Err(r) => refuse(r, None),
    }
}

/// Studio's Describe ([`kaava_ipc::ClientMsg::PlaybookReply`]): the newest `kaava-playbook` block
/// session `id`'s conversation holds from `after` on, checked whole by the one parser.
pub fn reply(m: &SessionManager, id: SessionId, after: u64) -> ServerMsg {
    let none = ServerMsg::PlaybookReply { session_id: id, text: None, at: None, line: None, column: None, message: None };
    match m.playbook_reply(id, after) {
        Ok(Some((text, at))) => {
            let (line, column, message) = match format::parse(&text) {
                Ok(_) => (None, None, None),
                Err(e) => (e.line, e.column, Some(e.message)),
            };
            ServerMsg::PlaybookReply { session_id: id, text: Some(text), at: Some(at), line, column, message }
        }
        Ok(None) => none,
        Err(e) => ServerMsg::Error { message: format!("playbook_reply: {e:#}") },
    }
}

/// Team Builder's Describe ([`kaava_ipc::ClientMsg::TeamReply`]): the newest `kaava-team` block
/// session `id`'s conversation holds from `after` on, checked whole by the one parser
/// (`format::parse_team`): the team when it parses, else its error.
pub fn team_reply(m: &SessionManager, id: SessionId, after: u64) -> ServerMsg {
    match m.block_reply(id, after, super::describe::TEAM_FENCE) {
        Ok(Some((text, at))) => {
            let (team, line, column, message) = match format::parse_team(&text) {
                Ok(t) => (Some(Box::new(t)), None, None, None),
                Err(e) => (None, e.line, e.column, Some(e.message)),
            };
            ServerMsg::TeamReply { session_id: id, text: Some(text), at: Some(at), team, line, column, message }
        }
        Ok(None) => ServerMsg::TeamReply { session_id: id, text: None, at: None, team: None, line: None, column: None, message: None },
        Err(e) => ServerMsg::Error { message: format!("team_reply: {e:#}") },
    }
}

/// A new tab's environment for a step: its model, when it names one, its effort, and its
/// subagents' model and effort, through the shared merge (`profiles::tab_vars`: the tab's effort is
/// pinned only when its subagents' is none or the same, and never with `agent_files`: the team's
/// approved subagent files, whose own efforts the variable would beat). An effort this build
/// doesn't know sets nothing.
pub fn step_env(model: Option<&str>, effort: Effort, subagent_model: Option<&str>, subagent_effort: Option<Effort>, agent_files: bool) -> crate::profiles::TabVars {
    crate::profiles::tab_vars(&crate::profiles::TabModels { model, effort: format::effort_word(effort), subagent_model, subagent_effort: subagent_effort.and_then(format::effort_word), agent_files })
}

/// The preview's `env` (Team Builder): the four names a new tab's model and effort can set, as the
/// spawn's merge leaves them over the project's setting `project` (absent: the user's or the
/// profile's own value stays); one the step takes out has no value.
pub fn env_lines(project: &[(&'static str, String)], step: &crate::profiles::TabVars) -> Vec<EnvLine> {
    use crate::profiles::{EFFORT_VAR, MODEL_VAR, SUBAGENT_EFFORT_VAR, SUBAGENT_MODEL_VAR};
    let mut env: crate::environment::EnvVars = Vec::new();
    crate::profiles::merge_model_effort(&mut env, project);
    crate::profiles::merge_tab_vars(&mut env, step);
    [MODEL_VAR, EFFORT_VAR, SUBAGENT_MODEL_VAR, SUBAGENT_EFFORT_VAR]
        .into_iter()
        .filter_map(|name| match env.iter().find(|(k, _)| k.to_string_lossy().eq_ignore_ascii_case(name)) {
            Some((_, v)) => Some(EnvLine { name: name.to_owned(), value: Some(v.to_string_lossy().into_owned()) }),
            None => step.unset.contains(&name).then(|| EnvLine { name: name.to_owned(), value: None }),
        })
        .collect()
}

/// Retarget ([`kaava_ipc::ClientMsg::RunRetarget`]): `to` must be a live Claude tab that takes the
/// composer's messages; `keep` answers the question no.
pub fn retarget(m: &SessionManager, run_id: &str, from: SessionId, to: SessionId, step: Option<&str>, keep: bool) -> ServerMsg {
    let refuse = |reason| ServerMsg::RunRefused { reason, run_id: Some(run_id.to_owned()), step: step.map(str::to_owned), detail: None };
    let tabs = m.run_tabs();
    let target = tabs.iter().find(|t| t.id == to);
    if !keep && recipient_refusal(target).is_some() {
        return refuse(RunRefusal::BadTab);
    }
    if let Some(t) = target {
        m.runs().seed(&[(t.id, t.phase, t.held, !t.alive)]);
    }
    match m.runs().retarget(run_id, from, Tab::live(to, target.and_then(|t| t.key.clone())), step, keep) {
        Ok(info) => ServerMsg::Run { run: Box::new(info) },
        Err(r) => refuse(r),
    }
}

/// Every playbook, the built-ins first (the saved ones from `state.db`; one that no longer parses
/// is left out).
pub fn list(m: &SessionManager) -> ServerMsg {
    let mut list: Vec<PlaybookInfo> = format::BUILTINS
        .iter()
        .map(|(id, text)| {
            let p = format::parse(text).expect("a built-in playbook parses");
            PlaybookInfo { id: (*id).to_owned(), name: p.name, steps: p.steps.iter().map(format::wire_step).collect(), builtin: true, updated: 0, project: None, team: None }
        })
        .collect();
    if let Some(store) = m.store() {
        let saved = store.exec(super::store::playbooks).unwrap_or_default();
        list.extend(saved.into_iter().filter_map(|s| format::parse(&s.body).ok().map(|p| PlaybookInfo { id: s.id, name: p.name, steps: p.steps.iter().map(format::wire_step).collect(), builtin: false, updated: s.updated, project: p.project, team: p.team.map(Box::new) })));
    }
    ServerMsg::Playbooks { list }
}

fn refused(e: format::FormatError) -> ServerMsg {
    ServerMsg::PlaybookRefused { line: e.line, column: e.column, message: e.message }
}

/// Saves playbook `text` as `id` (or a new one), checked whole first.
pub fn save(m: &SessionManager, id: Option<String>, text: String) -> ServerMsg {
    let p = match format::parse(&text) {
        Ok(p) => p,
        Err(e) => return refused(e),
    };
    if id.as_deref().is_some_and(|i| i.starts_with("builtin:")) {
        return ServerMsg::PlaybookRefused { line: None, column: None, message: "a built-in playbook is read-only: duplicate it".into() };
    }
    if id.as_deref().is_some_and(|i| i.is_empty() || i.len() > 64) {
        return ServerMsg::PlaybookRefused { line: None, column: None, message: "a playbook's id is 1 to 64 characters".into() };
    }
    let Some(store) = m.store() else { return ServerMsg::Error { message: "playbooks: no state database".into() } };
    let id = id.unwrap_or_else(|| format!("pb-{}", &uuid::Uuid::new_v4().simple().to_string()[..12]));
    let (name, now) = (p.name.clone(), crate::agents::claude::clock::now_ms());
    match store.exec(move |db| super::store::save_playbook(db, &id, &name, &text, now)) {
        Ok(true) => list(m),
        Ok(false) => ServerMsg::PlaybookRefused { line: None, column: None, message: format!("{} playbooks are saved already, the most there may be", kaava_ipc::playbooks::MAX_SAVED_PLAYBOOKS) },
        Err(e) => ServerMsg::Error { message: format!("playbook_save: {e:#}") },
    }
}

/// Deletes saved playbook `id`.
pub fn delete(m: &SessionManager, id: String) -> ServerMsg {
    if let Some(store) = m.store() {
        let _ = store.exec(move |db| super::store::delete_playbook(db, &id));
    }
    list(m)
}

/// The playbook a `run_check` names: a built-in, a saved one, or a text not saved.
pub fn playbook_of(m: &SessionManager, id: Option<&str>, text: Option<&str>) -> Result<Playbook, Box<ServerMsg>> {
    let text: String = match (id, text) {
        (_, Some(t)) => t.to_owned(),
        (Some(id), None) => match format::BUILTINS.iter().find(|(i, _)| *i == id) {
            Some((_, t)) => (*t).to_owned(),
            None => {
                let id = id.to_owned();
                match m.store().map(|s| s.exec(move |db| super::store::playbook(db, &id))) {
                    Some(Ok(Some(t))) => t,
                    _ => return Err(Box::new(ServerMsg::RunRefused { reason: RunRefusal::NoPlaybook, run_id: None, step: None, detail: None })),
                }
            }
        },
        (None, None) => return Err(Box::new(ServerMsg::RunRefused { reason: RunRefusal::NoPlaybook, run_id: None, step: None, detail: None })),
    };
    format::parse(&text).map_err(|e| Box::new(refused(e)))
}

#[cfg(test)]
mod tests {
    use kaava_ipc::playbooks::Effort;

    use super::*;

    /// A new tab's step environment: Claude Code's documented variables only, the model when named.
    #[test]
    fn a_step_s_environment_is_its_model_and_effort_only() {
        assert_eq!(step_env(Some("opus"), Effort::High, None, None, false).set, [("ANTHROPIC_MODEL", "opus".to_owned()), ("CLAUDE_CODE_EFFORT_LEVEL", "high".to_owned())]);
        assert_eq!(step_env(None, Effort::Low, None, None, false).set, [("CLAUDE_CODE_EFFORT_LEVEL", "low".to_owned())]);
        assert_eq!(step_env(None, Effort::Max, None, None, false).set[0].1, "max");
        assert_eq!(step_env(None, Effort::Xhigh, None, None, false).set[0].1, "xhigh");
        assert_eq!(step_env(Some("sonnet"), Effort::Unknown, None, None, false).set, [("ANTHROPIC_MODEL", "sonnet".to_owned())]);
    }

    /// The preview's `env` is the spawn's merge (one function): the Opus team preset's lead over a
    /// project whose fixed effort is `max` starts with Opus, its subagents' Opus at medium, and no
    /// `CLAUDE_CODE_EFFORT_LEVEL` (said taken out); with the same effort for both, it is pinned.
    #[test]
    fn the_preview_says_exactly_what_the_spawn_merges() {
        let p = format::parse(include_str!("../../../kaava-ipc/fixtures/team_preset.json")).unwrap();
        let s = &p.steps[0];
        let v = step_env(s.model.as_deref(), s.effort, s.subagent_model.as_deref(), s.subagent_effort, s.agent_files);
        let project = crate::profiles::model_effort_vars(Some("sonnet"), Some("max"));
        let line = |n: &str, v: Option<&str>| EnvLine { name: n.into(), value: v.map(Into::into) };
        assert_eq!(env_lines(&project, &v), [line("ANTHROPIC_MODEL", Some("opus")), line("CLAUDE_CODE_EFFORT_LEVEL", None), line("CLAUDE_CODE_SUBAGENT_MODEL", Some("opus")), line("CLAUDE_CODE_SUBAGENT_EFFORT", Some("medium"))]);
        // What the spawn does to a real environment: the same four names, the same way.
        let mut env: crate::environment::EnvVars = vec![("PATH".into(), "p".into())];
        crate::profiles::merge_model_effort(&mut env, &project);
        crate::profiles::merge_tab_vars(&mut env, &v);
        let names: Vec<String> = env.iter().map(|(k, v)| format!("{}={}", k.to_string_lossy(), v.to_string_lossy())).collect();
        assert_eq!(names, ["PATH=p", "ANTHROPIC_MODEL=opus", "CLAUDE_CODE_SUBAGENT_MODEL=opus", "CLAUDE_CODE_SUBAGENT_EFFORT=medium"]);
        let same = step_env(Some("opus"), Effort::Xhigh, None, Some(Effort::Xhigh), false);
        assert_eq!(env_lines(&[], &same).iter().find(|l| l.name == "CLAUDE_CODE_EFFORT_LEVEL").and_then(|l| l.value.as_deref()), Some("xhigh"));
        // The same team with agent files: the variable taken out over the project's `max`, said so.
        let files = step_env(Some("opus"), Effort::Xhigh, None, Some(Effort::Xhigh), true);
        assert_eq!(env_lines(&project, &files), [line("ANTHROPIC_MODEL", Some("opus")), line("CLAUDE_CODE_EFFORT_LEVEL", None), line("CLAUDE_CODE_SUBAGENT_EFFORT", Some("xhigh"))]);
        // A project setting the step leaves alone shows as it is; nothing named, nothing listed.
        assert_eq!(env_lines(&project, &step_env(None, Effort::Unknown, None, None, false)), [line("ANTHROPIC_MODEL", Some("sonnet")), line("CLAUDE_CODE_EFFORT_LEVEL", Some("max"))]);
        assert!(env_lines(&[], &step_env(None, Effort::Unknown, None, None, false)).is_empty());
    }

    fn tab(id: SessionId, folder: &std::path::Path) -> TabFact {
        TabFact { id, key: None, program: Program::Claude, composer: true, alive: true, held: false, folder: Some(folder.to_string_lossy().into_owned()), phase: Some(Phase::Idle) }
    }

    fn to_tab(id: SessionId) -> Vec<Recipient> {
        vec![Recipient { session_id: Some(id), new: None, permission_mode: None }]
    }

    fn to_new(root: &std::path::Path, isolated: bool) -> Vec<Recipient> {
        let isolated = isolated.then(|| IsolatedName { name: "kaava-r01-b".into(), branch: "worktree-kaava-r01-b".into() });
        vec![Recipient { session_id: None, new: Some(NewTab { root: root.to_string_lossy().into_owned(), profile: None, isolated }), permission_mode: None }]
    }

    fn word(m: StepMode) -> &'static str {
        match m {
            StepMode::Review => "review",
            StepMode::Delegate => "delegate",
            StepMode::Plan => "plan",
            StepMode::Ask => "ask",
        }
    }

    /// Two steps `a` and `b` (Modes and conditions as given), each with its recipients.
    fn warn(a: (StepMode, &str, Vec<Recipient>), b: (StepMode, &str, Vec<Recipient>), tabs: &[TabFact]) -> Vec<Vec<String>> {
        let text = format!(
            r#"{{"schema": "kaava.playbook/1", "name": "P", "steps": [{{"id": "a", "to": "pick", "mode": "{}", "effort": "low", "when": "{}", "text": "x"}}, {{"id": "b", "to": "pick", "mode": "{}", "effort": "low", "when": "{}", "text": "x"}}]}}"#,
            word(a.0),
            a.1,
            word(b.0),
            b.1
        );
        let p = format::parse(&text).unwrap();
        let planned: Vec<PlannedStep> = [("a", a.2), ("b", b.2)].into_iter().map(|(id, to)| PlannedStep { id: id.into(), to, mode: StepMode::Ask, effort: Effort::Low, when: String::new(), text: String::new(), refused: None, model: None, subagent_model: None, subagent_effort: None, env: Vec::new() }).collect();
        shared_copies(&p, &planned, tabs).into_iter().map(|c| c.steps).collect()
    }

    /// MC15's warning: two steps at once, different tabs, one copy, not both Review. Never for two
    /// Reviews, two steps in one tab, steps one after the other, different copies, or an isolated
    /// new tab.
    #[test]
    fn the_shared_copy_warning_shows_only_for_two_edit_steps_at_once_in_one_copy() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("repo");
        let other = dir.path().join("other");
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        std::fs::create_dir_all(repo.join("web")).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        let tabs = [tab(1, &repo), tab(2, &repo.join("web")), tab(3, &other)];
        let ab = vec![vec!["a".to_owned(), "b".to_owned()]];
        assert_eq!(warn((StepMode::Ask, "now", to_tab(1)), (StepMode::Delegate, "now", to_tab(2)), &tabs), ab, "two edit steps in one copy");
        assert_eq!(warn((StepMode::Review, "now", to_tab(1)), (StepMode::Ask, "now", to_tab(2)), &tabs), ab, "one of them a Review");
        assert!(warn((StepMode::Review, "now", to_tab(1)), (StepMode::Review, "now", to_tab(2)), &tabs).is_empty(), "two Reviews");
        assert!(warn((StepMode::Ask, "now", to_tab(1)), (StepMode::Ask, "now", to_tab(1)), &tabs).is_empty(), "one tab runs them one after the other");
        assert!(warn((StepMode::Ask, "now", to_tab(1)), (StepMode::Ask, "finished:a", to_tab(2)), &tabs).is_empty(), "one after the other");
        assert!(warn((StepMode::Ask, "now", to_tab(1)), (StepMode::Ask, "now", to_tab(3)), &tabs).is_empty(), "two copies");
        assert!(warn((StepMode::Ask, "now", to_tab(1)), (StepMode::Ask, "now", to_new(&repo, true)), &tabs).is_empty(), "an isolated new tab");
        assert_eq!(warn((StepMode::Ask, "now", to_tab(1)), (StepMode::Ask, "now", to_new(&repo, false)), &tabs), ab, "a new plain tab works in the shared copy");
    }

    #[test]
    fn a_run_names_its_worktrees_kaava_r_nn_step() {
        assert_eq!(bases(3, "review", 1), ["kaava-r03-review"]);
        assert_eq!(bases(12, "two_lens", 2), ["kaava-r12-two-lens-1", "kaava-r12-two-lens-2"]);
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".git")).unwrap();
        let names = plan_names(&dir.path().to_string_lossy(), 1, "fix", 2).unwrap();
        assert_eq!(names.iter().map(|n| n.branch.as_str()).collect::<Vec<_>>(), ["worktree-kaava-r01-fix-1", "worktree-kaava-r01-fix-2"]);
        // A name taken (its folder there): the next free one.
        std::fs::create_dir_all(dir.path().join(".claude").join("worktrees").join("kaava-r01-fix")).unwrap();
        assert_eq!(plan_names(&dir.path().to_string_lossy(), 1, "fix", 1).unwrap()[0].name, "kaava-r01-fix-2");
        let nowhere = tempfile::tempdir().unwrap();
        assert_eq!(plan_names(&nowhere.path().to_string_lossy(), 1, "fix", 1).unwrap_err().reason, StepRefusalReason::NotARepo);
    }

    /// Saved playbooks: checked whole (a bad one names its line and nothing is saved), kept plain,
    /// listed after the built-ins, never over a built-in, deleted; a `run_check` names a built-in,
    /// a saved one or a text.
    #[test]
    fn a_playbook_is_saved_only_whole_and_listed_after_the_built_ins() {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(crate::state::Store::open(dir.path()).unwrap());
        let m = SessionManager::new(1 << 20).with_store(Arc::clone(&store)).unwrap();
        let names = |msg: &ServerMsg| match msg {
            ServerMsg::Playbooks { list } => list.iter().map(|p| (p.name.clone(), p.builtin)).collect::<Vec<_>>(),
            other => panic!("not playbooks: {other:?}"),
        };
        let builtins: Vec<(String, bool)> = format::BUILTINS.iter().map(|(_, t)| (format::parse(t).unwrap().name, true)).collect();
        assert_eq!(names(&list(&m)), builtins);
        // A bad one: refused with its line; nothing saved.
        let bad = "{\"schema\": \"kaava.playbook/1\", \"name\": \"Mine\", \"steps\": [\n{\"id\": \"a\", \"to\": \"everyone\", \"mode\": \"ask\", \"effort\": \"low\", \"when\": \"now\", \"text\": \"hi\"}]}";
        match save(&m, None, bad.into()) {
            ServerMsg::PlaybookRefused { line, message, .. } => assert!(line == Some(2) && message.contains("unknown to"), "{line:?} {message}"),
            other => panic!("saved: {other:?}"),
        }
        assert_eq!(names(&list(&m)), builtins, "a half-checked playbook saved");
        // A good one: listed after the built-ins, as written (plain in state.db: MC19).
        let good = r#"{"schema": "kaava.playbook/1", "name": "Mine", "steps": [{"id": "a", "to": "lead", "mode": "ask", "effort": "low", "when": "now", "text": "hi"}]}"#;
        let saved = save(&m, None, good.into());
        assert_eq!(names(&saved).last().unwrap(), &("Mine".to_owned(), false));
        let ServerMsg::Playbooks { list: all } = saved else { unreachable!() };
        let id = all.last().unwrap().id.clone();
        assert_eq!(store.exec({
            let id = id.clone();
            move |db| super::super::store::playbook(db, &id)
        }).unwrap().as_deref(), Some(good));
        assert!(playbook_of(&m, Some(&id), None).is_ok() && playbook_of(&m, Some("builtin:fix-issue"), None).is_ok() && playbook_of(&m, None, Some(good)).is_ok());
        assert!(matches!(*playbook_of(&m, Some("pb-none"), None).unwrap_err(), ServerMsg::RunRefused { reason: RunRefusal::NoPlaybook, .. }));
        // Never over a built-in.
        assert!(matches!(save(&m, Some("builtin:fix-issue".into()), good.into()), ServerMsg::PlaybookRefused { .. }));
        assert!(all.iter().all(|p| p.project.is_none()), "a playbook with no project listed with one");
        // Scoped to a project (Studio's Save, "Decided 2026-11-27"): listed with its folder.
        let scoped = good.replace(r#""name": "Mine","#, r#""name": "Ours", "project": "C:\\Work\\App","#);
        let ServerMsg::Playbooks { list: all } = save(&m, None, scoped) else { panic!("not saved") };
        assert_eq!(all.last().map(|p| (p.name.as_str(), p.project.as_deref())), Some(("Ours", Some(r"C:\Work\App"))));
        let ours = all.last().unwrap().id.clone();
        delete(&m, ours);
        assert_eq!(names(&delete(&m, id)), builtins);
    }
}
