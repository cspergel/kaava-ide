//! The checks seen, per worktree, in memory only (the Spy plan, Task 11): what the status bar's
//! Build and Tests show, and what a review's Checks list. Nothing here is stored or logged.

use std::{
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
};

use kaava_ipc::{Check, Checks, SessionId};

use super::Run;

/// The runs kept per worktree (the oldest dropped past it).
pub const RUNS_MAX: usize = 32;
/// A worktree change this long after a run's end, or later, makes it stale; one sooner is the run's
/// own last writes, told late.
pub const STALE_GRACE_MS: u64 = 1000;

/// Told each worktree root whose checks changed (outside the book's lock).
pub type Hook = std::sync::Arc<dyn Fn(&Path) + Send + Sync>;

#[derive(Debug, Clone)]
struct Seen {
    session: SessionId,
    run: Run,
}

#[derive(Debug, Default)]
struct Root {
    root: PathBuf,
    runs: VecDeque<Seen>,
    /// The worktree's latest change notice (Unix ms).
    changed_at: Option<u64>,
}

/// The checks seen (see the module docs).
#[derive(Default)]
pub struct Book {
    roots: Mutex<HashMap<String, Root>>,
    on_change: OnceLock<Hook>,
}

impl Book {
    pub fn new() -> std::sync::Arc<Self> {
        std::sync::Arc::new(Self::default())
    }

    /// From now on, `hook` is told each root whose checks changed. Set once.
    pub fn on_change(&self, hook: Hook) {
        let _ = self.on_change.set(hook);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Root>> {
        self.roots.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn tell(&self, roots: Vec<PathBuf>) {
        if let Some(hook) = self.on_change.get() {
            for r in roots {
                hook(&r);
            }
        }
    }

    /// Session `session`'s runs, as its adapter saw them start or end (each joined to the worktree
    /// its folder is in, from the folder's `.git`, no spawn; one in none is dropped). A run seen
    /// again (its end) replaces what was known of it.
    pub fn record(&self, session: SessionId, runs: &[Run]) {
        let placed: Vec<(PathBuf, &Run)> = runs
            .iter()
            .filter_map(|r| {
                let cwd = Path::new(r.cwd.as_deref()?);
                let files = cwd.is_absolute().then(|| crate::repo::GitFiles::find(cwd)).flatten()?;
                Some((files.root, r))
            })
            .collect();
        let mut told: Vec<PathBuf> = Vec::new();
        let mut roots = self.lock();
        for (root, run) in placed {
            let entry = roots.entry(crate::repo::fold(&root)).or_default();
            entry.root.clone_from(&root);
            match entry.runs.iter_mut().find(|s| s.session == session && s.run.call == run.call && s.run.kind == run.kind) {
                Some(s) => {
                    let started = s.run.started;
                    s.run = run.clone();
                    s.run.started = s.run.started.or(started);
                }
                None => {
                    entry.runs.push_back(Seen { session, run: run.clone() });
                    if entry.runs.len() > RUNS_MAX {
                        entry.runs.pop_front();
                    }
                }
            }
            if !told.contains(&entry.root) {
                told.push(entry.root.clone());
            }
        }
        drop(roots);
        self.tell(told);
    }

    /// Worktree `root_key` (folded, as the repo watcher keys it) changed at `at` (Unix ms): its
    /// runs that ended before are stale from now on.
    pub fn changed(&self, root_key: &str, at: u64) {
        let mut roots = self.lock();
        let r = roots.entry(root_key.to_owned()).or_insert_with(|| Root { root: PathBuf::from(root_key), ..Root::default() });
        r.changed_at = Some(r.changed_at.map_or(at, |c| c.max(at)));
    }

    /// Session `session` ended at `at`: its runs still running finished, how is not known.
    pub fn ended(&self, session: SessionId, at: u64) {
        let mut told = Vec::new();
        for r in self.lock().values_mut() {
            let mut any = false;
            for s in r.runs.iter_mut().filter(|s| s.session == session && s.run.outcome.state == kaava_ipc::CheckState::Running) {
                s.run.outcome.state = kaava_ipc::CheckState::Finished;
                s.run.ended = Some(at);
                any = true;
            }
            if any {
                told.push(r.root.clone());
            }
        }
        self.tell(told);
    }

    /// The worktree's latest build and latest test run, any session's (the status bar's): the one
    /// that started last.
    pub fn checks(&self, root: &Path) -> Checks {
        let roots = self.lock();
        let Some(r) = roots.get(&crate::repo::fold(root)) else { return Checks::default() };
        let latest = |kind| r.runs.iter().enumerate().filter(|(_, s)| s.run.kind == kind).max_by_key(|(i, s)| (start(&s.run), *i)).map(|(_, s)| check(s, r.changed_at));
        Checks { build: latest(super::Kind::Build), tests: latest(super::Kind::Tests) }
    }

    /// Each session's latest run of each runner in the worktree (a review's, filtered there).
    pub fn latest(&self, root: &Path) -> Vec<Check> {
        let roots = self.lock();
        let Some(r) = roots.get(&crate::repo::fold(root)) else { return Vec::new() };
        let mut best: Vec<(usize, &Seen)> = Vec::new();
        for (i, s) in r.runs.iter().enumerate() {
            match best.iter_mut().find(|(_, b)| b.session == s.session && b.run.runner == s.run.runner) {
                Some(b) if (start(&s.run), i) >= (start(&b.1.run), b.0) => *b = (i, s),
                Some(_) => {}
                None => best.push((i, s)),
            }
        }
        best.into_iter().map(|(_, s)| check(s, r.changed_at)).collect()
    }
}

fn start(r: &Run) -> u64 {
    r.started.or(r.ended).unwrap_or(0)
}

/// A seen run as the protocol says it: its time is its start while it runs, else its end; stale
/// when the worktree changed [`STALE_GRACE_MS`] or more after its end.
fn check(s: &Seen, changed_at: Option<u64>) -> Check {
    let o = s.run.outcome;
    let running = o.state == kaava_ipc::CheckState::Running;
    let end = s.run.ended.unwrap_or_else(|| start(&s.run));
    Check {
        state: o.state,
        runner: s.run.runner.clone(),
        command: s.run.command.clone(),
        passed: o.passed,
        failed: o.failed,
        total: o.total,
        session_id: s.session,
        at: if running { start(&s.run) } else { end },
        stale: !running && changed_at.is_some_and(|c| c >= end.saturating_add(STALE_GRACE_MS)),
    }
}
