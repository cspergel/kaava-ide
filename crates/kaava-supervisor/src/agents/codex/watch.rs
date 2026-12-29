//! Codex's linker (the adapters plan, Task C2): one change notification on a home's `sessions\`
//! folder and everything under it, **names only** ([`DirWatch::start_tree_names`]): a new rollout
//! or day folder wakes it, a rollout being appended to never does. A wake lists only the day folders
//! changed since the earliest tab's spawn (their write time) and reads only the first line of a
//! rollout it has not seen that was made since then; never a transcript's body. Read-only.
//!
//! One thread, woken by the notification, a torn first line's one retry ([`RETRY_AFTER`], K9), a
//! pending tab's timeout ([`super::link::NOT_LINKED_AFTER`]), or, while `sessions\` does not exist
//! yet, a look every [`POLL`]. With every tab linked and at its prompt nothing is armed and nothing
//! is read (P3). The watch lives while a tab is followed: `/new` in a running Codex makes a new
//! rollout, which relinks a lone tab (K5).

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, Weak},
    time::{Duration, Instant, SystemTime},
};

use super::{
    link::{Change, Matcher},
    rollout::{self, First},
};
use crate::{
    agents::link::{AtPrompt, OnStatus, Report, SessionId, TabProcess},
    dir_watch::DirWatch,
};

/// A notification that never comes (a network path) is made up for this often.
const FALLBACK: Duration = Duration::from_secs(60);
/// A `sessions\` folder Codex has not made yet is looked at this often, while a tab waits.
pub const POLL: Duration = Duration::from_secs(1);
/// How soon a torn first line is read again (once).
pub const RETRY_AFTER: Duration = Duration::from_millis(50);
/// Slack on file and folder times against a spawn (file times' resolution).
const SLACK_MS: u64 = 2000;

#[derive(Default)]
struct State {
    matcher: Matcher,
    /// Each tab's `sessions\`.
    roots: HashMap<SessionId, PathBuf>,
    watches: HashMap<PathBuf, DirWatch>,
    /// Rollouts looked at already (read, foreign, or made before every tab).
    seen: HashSet<PathBuf>,
    /// Torn first lines, read again once at their time.
    torn: Vec<(PathBuf, Instant)>,
    retried: HashSet<PathBuf>,
    changed: bool,
    /// What following a tab changed, to be reported by the thread.
    told: Vec<(SessionId, Change)>,
    started: bool,
    stop: bool,
    /// First lines read, and folders listed (tests' counters, P3).
    reads: u64,
    scans: u64,
}

pub struct CodexWatch {
    state: Mutex<State>,
    wake: Condvar,
    report: Report,
    at_prompt: AtPrompt,
    on_status: std::sync::OnceLock<OnStatus>,
}

impl CodexWatch {
    pub fn new(report: Report, at_prompt: AtPrompt) -> Arc<Self> {
        Arc::new(Self { state: Mutex::default(), wake: Condvar::new(), report, at_prompt, on_status: std::sync::OnceLock::new() })
    }

    /// Follows tab `tab` (its folder `cwd`) under Codex's folder `home`.
    pub fn follow(self: &Arc<Self>, tab: &TabProcess, home: &Path, known: Option<(String, Option<String>)>) {
        let spawned_ms = crate::agents::clock::now_ms().saturating_sub(tab.spawned.elapsed().as_millis() as u64);
        let mut st = self.state.lock().unwrap();
        let told = st.matcher.track(tab.id, tab.cwd.as_deref().unwrap_or_default(), spawned_ms, tab.spawned, known);
        st.told.extend(told);
        st.roots.insert(tab.id, home.join(rollout::SESSIONS));
        st.changed = true;
        if !st.started {
            st.started = true;
            let me = Arc::clone(self);
            if std::thread::Builder::new().name("codex-link".into()).spawn(move || me.run()).is_err() {
                st.started = false;
            }
        }
        drop(st);
        self.wake.notify_one();
    }

    pub fn unfollow(&self, id: SessionId) {
        let gone = {
            let mut st = self.state.lock().unwrap();
            st.matcher.untrack(id);
            let root = st.roots.remove(&id);
            if st.roots.is_empty() {
                st.seen.clear();
                st.torn.clear();
                st.retried.clear();
            }
            match root {
                Some(r) if !st.roots.values().any(|o| *o == r) => st.watches.remove(&r),
                _ => None,
            }
        };
        // Outside the lock: dropping a watch joins its thread, which may wait for the lock.
        drop(gone);
    }

    /// First lines read, and folders listed, so far.
    pub fn counts(&self) -> (u64, u64) {
        let st = self.state.lock().unwrap();
        (st.reads, st.scans)
    }

    pub fn halt(&self) {
        let mut st = self.state.lock().unwrap();
        st.stop = true;
        let watches = std::mem::take(&mut st.watches);
        drop(st);
        drop(watches);
        self.wake.notify_one();
    }

    fn run(self: Arc<Self>) {
        let mut st = self.state.lock().unwrap();
        loop {
            if st.stop {
                return;
            }
            let now = Instant::now();
            let roots: HashSet<PathBuf> = st.roots.values().cloned().collect();
            // A watch per root that exists; the others are looked at every POLL.
            for r in &roots {
                if !st.watches.contains_key(r) && r.is_dir() {
                    let me = Arc::downgrade(&self);
                    if let Ok(w) = DirWatch::start_tree_names(r, FALLBACK, POLL, move || notify(&me)) {
                        st.watches.insert(r.clone(), w);
                        st.changed = true;
                    }
                }
            }
            let polled = roots.iter().any(|r| !st.watches.contains_key(r));
            let changed = std::mem::take(&mut st.changed);
            let mut reports = std::mem::take(&mut st.told);
            if changed {
                let since = st.matcher.earliest_ms().unwrap_or(0).saturating_sub(SLACK_MS);
                for r in &roots {
                    for file in new_rollouts(&mut st, r, since) {
                        reports.extend(look(&mut st, &file, now));
                    }
                }
            }
            // Torn first lines due their one retry.
            let due: Vec<PathBuf> = st.torn.iter().filter(|(_, at)| *at <= now).map(|(p, _)| p.clone()).collect();
            st.torn.retain(|(_, at)| *at > now);
            for p in due {
                st.retried.insert(p.clone());
                reports.extend(look(&mut st, &p, now));
            }
            if !reports.is_empty() {
                drop(st);
                for (id, c) in reports {
                    (self.report)(id, c);
                }
                st = self.state.lock().unwrap();
                continue;
            }
            // Timeouts: the prompt check is asked outside the lock (it takes the sessions lock).
            if st.matcher.deadline().is_some_and(|d| d <= now) {
                let ids: Vec<SessionId> = st.roots.keys().copied().collect();
                drop(st);
                let ready: HashMap<SessionId, bool> = ids.into_iter().map(|id| (id, (self.at_prompt)(id))).collect();
                st = self.state.lock().unwrap();
                let out = st.matcher.tick(Instant::now(), &|id| ready.get(&id).copied().unwrap_or(false));
                if !out.is_empty() {
                    drop(st);
                    for (id, c) in out {
                        (self.report)(id, c);
                    }
                    st = self.state.lock().unwrap();
                }
                continue;
            }
            let mut next = st.matcher.deadline();
            for (_, at) in &st.torn {
                next = Some(next.map_or(*at, |n| n.min(*at)));
            }
            if polled && st.matcher.waiting() {
                let at = now + POLL;
                next = Some(next.map_or(at, |n| n.min(at)));
            }
            if st.changed || st.stop {
                continue;
            }
            st = match next {
                Some(at) => {
                    let (g, timeout) = self.wake.wait_timeout(st, at.saturating_duration_since(Instant::now())).unwrap();
                    let mut g = g;
                    // A poll's look: a root not watched yet is listed again.
                    if timeout.timed_out() && polled {
                        g.changed = true;
                    }
                    g
                }
                None => self.wake.wait(st).unwrap(),
            };
        }
    }
}

/// The rollouts under `root` not seen yet and made since `since` (Unix ms): the day folders written
/// since then, newest first, stopping at the first older one.
fn new_rollouts(st: &mut State, root: &Path, since: u64) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let recent = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).is_ok_and(|t| crate::agents::clock::ms(t) >= since);
    'years: for year in rollout::sorted_desc(root) {
        for month in rollout::sorted_desc(&year) {
            for day in rollout::sorted_desc(&month) {
                if !recent(&day) {
                    break 'years;
                }
                st.scans += 1;
                let Ok(rd) = std::fs::read_dir(&day) else { continue };
                for e in rd.flatten() {
                    let p = e.path();
                    let plain = e.file_name().to_str().and_then(rollout::name_id).is_some_and(|(_, zst)| !zst);
                    if !plain || st.seen.contains(&p) || st.torn.iter().any(|(t, _)| *t == p) {
                        continue;
                    }
                    let made = e.metadata().ok().and_then(|m| m.created().ok()).unwrap_or(SystemTime::UNIX_EPOCH);
                    if crate::agents::clock::ms(made) < since {
                        st.seen.insert(p);
                    } else {
                        out.push(p);
                    }
                }
            }
        }
    }
    out
}

/// Reads `file`'s first line: its link changes, or it is torn (read again once, K9).
fn look(st: &mut State, file: &Path, now: Instant) -> Vec<(SessionId, Change)> {
    st.reads += 1;
    match rollout::read_first(file) {
        First::Meta(m) => {
            st.seen.insert(file.to_path_buf());
            st.matcher.rollout(&m)
        }
        First::Torn if !st.retried.contains(file) => {
            st.torn.push((file.to_path_buf(), now + RETRY_AFTER));
            Vec::new()
        }
        // Torn again: left unseen, so the next notification reads it again.
        First::Torn => Vec::new(),
        First::Foreign | First::Missing => {
            st.seen.insert(file.to_path_buf());
            Vec::new()
        }
    }
}

fn notify(me: &Weak<CodexWatch>) {
    if let Some(w) = me.upgrade() {
        w.state.lock().unwrap().changed = true;
        w.wake.notify_one();
    }
}

/// The watch as Codex's [`crate::agents::link::Linker`].
impl crate::agents::link::Linker for Arc<CodexWatch> {
    fn track(&self, tab: TabProcess, home: &Path, known: Option<(String, Option<String>)>) {
        self.follow(&tab, home, known);
    }

    fn untrack(&self, id: SessionId) {
        self.unfollow(id);
    }

    /// Codex says no status outside its terminal: nothing is ever told.
    fn on_status(&self, f: OnStatus) {
        let _ = self.on_status.set(f);
    }

    fn reads(&self) -> u64 {
        self.counts().0
    }

    fn stop(&self) {
        self.halt();
    }
}
