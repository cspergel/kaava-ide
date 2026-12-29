//! The linker of an agent that keeps no pid file (Codex, Grok): its folder of sessions is watched, **names
//! only**, and each new session found there is matched to a tab by its folder and its start
//! ([`super::codex::link::Matcher`]). Where the sessions are and how one says what it is are the agent's
//! own ([`Source`]). Read-only, and never a transcript's body.
//!
//! One thread, woken by the notification, a session not readable yet being read again
//! ([`Source::retry`]), a pending tab's timeout ([`super::codex::link::NOT_LINKED_AFTER`]), or, while the
//! folder does not exist yet, a look every [`POLL`]. With every tab linked and at its prompt nothing is
//! armed and nothing is read (P3). The watch lives while a tab is followed: `/new` in a running agent
//! makes a new session, which relinks a lone tab (K5).

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, Weak},
    time::{Duration, Instant},
};

use super::codex::{
    link::{Change, Matcher},
    rollout::First,
};
use crate::{
    agents::link::{AtPrompt, OnStatus, Report, SessionId, TabProcess},
    dir_watch::DirWatch,
};

/// A notification that never comes (a network path) is made up for this often.
const FALLBACK: Duration = Duration::from_secs(60);
/// A folder of sessions the agent has not made yet is looked at this often, while a tab waits.
pub const POLL: Duration = Duration::from_secs(1);
/// Slack on file and folder times against a spawn (file times' resolution).
const SLACK_MS: u64 = 2000;

/// What a look at a folder of sessions found.
#[derive(Default)]
pub struct Found {
    /// Sessions made since the time asked, to be read.
    pub new: Vec<PathBuf>,
    /// Sessions made before it: no tab's.
    pub old: Vec<PathBuf>,
    /// Folders listed (tests' counter).
    pub listed: u64,
}

/// An agent's sessions, as the watch reads them.
pub trait Source: Send + Sync + 'static {
    /// The watch's thread's name.
    fn thread(&self) -> &'static str;
    /// The folder of sessions under the agent's folder `home`.
    fn root(&self, home: &Path) -> PathBuf;
    /// The change notification on `root`, by names only: `wake` for a new session, never for one written to.
    fn watch(&self, root: &Path, fallback: Duration, poll: Duration, wake: Box<dyn Fn() + Send>) -> std::io::Result<DirWatch>;
    /// The sessions under `root` made since `since` (Unix ms), but for those `skip` knows.
    fn look(&self, root: &Path, since: u64, skip: &dyn Fn(&Path) -> bool) -> Found;
    /// What session `file` says it is ([`First::Torn`]: not said yet).
    fn read(&self, file: &Path) -> First;
    /// How soon a session read `reads` times and not readable yet is read again; `None`: at the next
    /// notification.
    fn retry(&self, reads: u32) -> Option<Duration>;
}

#[derive(Default)]
struct State {
    matcher: Matcher,
    /// Each tab's folder of sessions.
    roots: HashMap<SessionId, PathBuf>,
    watches: HashMap<PathBuf, DirWatch>,
    /// Sessions looked at already (read, foreign, or made before every tab).
    seen: HashSet<PathBuf>,
    /// Sessions not readable yet, read again at their time.
    torn: Vec<(PathBuf, Instant)>,
    /// How often each of those was read.
    tries: HashMap<PathBuf, u32>,
    changed: bool,
    /// What following a tab changed, to be reported by the thread.
    told: Vec<(SessionId, Change)>,
    started: bool,
    stop: bool,
    /// Sessions read, and folders listed (tests' counters, P3).
    reads: u64,
    scans: u64,
}

pub struct SessionWatch {
    source: &'static dyn Source,
    state: Mutex<State>,
    wake: Condvar,
    report: Report,
    at_prompt: AtPrompt,
    on_status: std::sync::OnceLock<OnStatus>,
}

impl SessionWatch {
    pub fn new(source: &'static dyn Source, report: Report, at_prompt: AtPrompt) -> Arc<Self> {
        Arc::new(Self { source, state: Mutex::default(), wake: Condvar::new(), report, at_prompt, on_status: std::sync::OnceLock::new() })
    }

    /// Follows tab `tab` (its folder `cwd`) under its agent's folder `home`.
    pub fn follow(self: &Arc<Self>, tab: &TabProcess, home: &Path, known: Option<(String, Option<String>)>) {
        let spawned_ms = crate::agents::clock::now_ms().saturating_sub(tab.spawned.elapsed().as_millis() as u64);
        let mut st = self.state.lock().unwrap();
        let told = st.matcher.track(tab.id, tab.cwd.as_deref().unwrap_or_default(), spawned_ms, tab.spawned, known);
        st.told.extend(told);
        st.roots.insert(tab.id, self.source.root(home));
        st.changed = true;
        if !st.started {
            st.started = true;
            let me = Arc::clone(self);
            if std::thread::Builder::new().name(self.source.thread().into()).spawn(move || me.run()).is_err() {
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
                st.tries.clear();
            }
            match root {
                Some(r) if !st.roots.values().any(|o| *o == r) => st.watches.remove(&r),
                _ => None,
            }
        };
        // Outside the lock: dropping a watch joins its thread, which may wait for the lock.
        drop(gone);
    }

    /// Sessions read, and folders listed, so far.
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

    /// Reads `file`: its link changes, or it is to be read again.
    fn look(&self, st: &mut State, file: &Path, now: Instant) -> Vec<(SessionId, Change)> {
        st.reads += 1;
        match self.source.read(file) {
            First::Meta(m) => {
                st.seen.insert(file.to_path_buf());
                st.matcher.rollout(&m)
            }
            First::Torn => {
                let tries = st.tries.entry(file.to_path_buf()).or_default();
                *tries += 1;
                // With no more tries it is left unseen, so the next notification reads it again.
                if let Some(after) = self.source.retry(*tries) {
                    st.torn.push((file.to_path_buf(), now + after));
                }
                Vec::new()
            }
            First::Foreign | First::Missing => {
                st.seen.insert(file.to_path_buf());
                Vec::new()
            }
        }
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
                    if let Ok(w) = self.source.watch(r, FALLBACK, POLL, Box::new(move || notify(&me))) {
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
                    let found = self.source.look(r, since, &|p| st.seen.contains(p) || st.torn.iter().any(|(t, _)| t == p));
                    st.scans += found.listed;
                    st.seen.extend(found.old);
                    for file in found.new {
                        reports.extend(self.look(&mut st, &file, now));
                    }
                }
            }
            // Those due to be read again.
            let due: Vec<PathBuf> = st.torn.iter().filter(|(_, at)| *at <= now).map(|(p, _)| p.clone()).collect();
            st.torn.retain(|(_, at)| *at > now);
            for p in due {
                reports.extend(self.look(&mut st, &p, now));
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

fn notify(me: &Weak<SessionWatch>) {
    if let Some(w) = me.upgrade() {
        w.state.lock().unwrap().changed = true;
        w.wake.notify_one();
    }
}

/// The watch as its agent's [`crate::agents::link::Linker`].
impl crate::agents::link::Linker for Arc<SessionWatch> {
    fn track(&self, tab: TabProcess, home: &Path, known: Option<(String, Option<String>)>) {
        self.follow(&tab, home, known);
    }

    fn untrack(&self, id: SessionId) {
        self.unfollow(id);
    }

    /// Such an agent says no status outside its terminal: nothing is ever told.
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
