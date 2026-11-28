//! The collision radar (docs/plans/2026-11-27-collision-radar.md): which files each session's
//! agents edit, and when two sessions edit the same one. Read-only: it reads nothing of its own.
//! What it knows comes from the Spy's records (the edit calls it already parses) and the repo
//! watcher's statuses and change notices; it opens no file and runs no git.
//!
//! - [`path_key`]: a file's identity (CR4), from its path alone.
//! - [`status`]: a status's changed files.
//! - [`index`]: the touch index (§2.1).
//! - [`disk`]: disk changes no edit call explains (L2).
//! - [`model`]: the collisions, from the index and the sessions (§2.2), pure.
//!
//! [`Radar`] owns them all, behind one lock. Its feeds (the Spy's thread, the repo watcher's
//! threads, the session manager) only update it and wake its thread, which runs the model at most
//! [`RUN_EVERY`] (2 a second), judges disk changes when due, and sends the `collisions` messages
//! (only what changed) to the connections that watch them. No timer runs while nothing is due: an
//! idle radar with a collision up never wakes (gate X2).
//!
//! A disk change is judged only once the Spy has read past it ([`disk`]): the thread asks the Spy
//! how far it has read the sessions the change waits on ([`Radar::on_spy`]), outside its lock, and
//! a change held for it is looked at again when the Spy next hands over a read
//! ([`Radar::spy_read`], nothing but an atomic load while no change waits) or at its bound.

pub mod disk;
pub mod index;
pub mod isolate;
pub mod model;
pub mod path_key;
pub mod status;

use std::{
    collections::HashMap,
    sync::{
        Arc, Condvar, Mutex, MutexGuard, Weak,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use kaava_ipc::{ClearReason, CollisionBy, CollisionFile, CollisionLevel, ServerMsg, SessionId, TouchedFile};

use crate::{agents::claude::spy_watch::Touched, backlog::Backlog};
use disk::Disk;
use index::TouchIndex;
use model::{Activity, Collision, Facts, Hidden, Inputs, Level};
use path_key::{PathKey, absolute, fold};
use status::DirtySet;

/// The least time between two runs of the model (and so two rounds of messages).
pub const RUN_EVERY: Duration = Duration::from_millis(500);
/// A collided file's disk change is looked at this long after it (ms): the Spy's read delay (its
/// A3 500 ms) and some, so the edit call that made it is known by then if there is one.
pub const PROMPT_SETTLE: u64 = 700;
/// An edit call explains a collided file's change this close to its call or its result (ms): the
/// agent's own write, not the file going back (a revert, a delete, a checkout).
pub const PROMPT_WINDOW: u64 = 1_000;

/// Asks the repo hub for a prompt status of the worktree at a root ([`Radar::on_prompt`]).
pub type PromptHook = Arc<dyn Fn(&str) + Send + Sync>;
/// Asks the Spy how far it has read each session's records (`SpyWatch::read_through`, in order;
/// see [`disk::ReadThrough`]).
pub type SpyHook = Arc<dyn Fn(&[SessionId]) -> Vec<Option<u64>> + Send + Sync>;

/// A collided file's change, to look at [`PROMPT_SETTLE`] after it.
#[derive(Debug, Clone)]
struct PromptCheck {
    /// The file, folded.
    file: String,
    root: String,
    at: u64,
}

/// What the radar knows of a session (see [`Facts`], made from it at each run: its folder's root is
/// looked up then, as roots are learned later than links).
#[derive(Debug, Clone, Default)]
struct Session {
    /// Its folder, as Claude last recorded it, folded.
    cwd: Option<String>,
    activity: Option<Activity>,
    isolated_since: Option<u64>,
    /// Its own worktree's folder, absolute and folded (see [`Radar::own_worktree`]).
    own: Option<String>,
}

#[derive(Default)]
struct State {
    index: TouchIndex,
    disk: Disk,
    sessions: HashMap<SessionId, Session>,
    /// Dismissed collisions: the latest edit each was dismissed at.
    dismissed: HashMap<String, u64>,
    /// What each listener was last sent, by id.
    sent: HashMap<String, Collision>,
    /// The files of the collisions shown, folded (a change of one may clear it: X3).
    collided: std::collections::HashSet<String>,
    /// Collided files' changes awaiting a look ([`PROMPT_SETTLE`]).
    checks: Vec<PromptCheck>,
    /// Prompt statuses asked for (tests' counter).
    prompts: u64,
    /// The Spy handed over a read while a change was held for it: judge again.
    reread: bool,
    /// The Spy asked how far it has read (tests' counter).
    spy_asks: u64,
    listeners: Vec<Arc<Backlog>>,
    /// Something changed since the last run.
    changed: bool,
    last_run: Option<Instant>,
    /// When sessions' ends make their pairs expire (Unix ms).
    expiries: std::collections::BTreeSet<u64>,
    started: bool,
    stop: bool,
    /// Runs of the model, wakes of the thread, messages sent (tests' counters, gate X2).
    runs: u64,
    wakes: u64,
    messages: u64,
    /// The thread is in its wait, and the timer it armed (tests' probe: what it owes, gate X2).
    parked: bool,
    armed: Option<Duration>,
    /// Run once in the thread's next unlocked window (tests: a feed landing there).
    #[cfg(test)]
    in_window: Option<Box<dyn FnOnce() + Send>>,
}

/// The radar (see the module docs).
pub struct Radar {
    state: Mutex<State>,
    wake: Condvar,
    /// The wall clock (Unix ms): the real one, or a test's.
    clock: Box<dyn Fn() -> u64 + Send + Sync>,
    on_prompt: std::sync::OnceLock<PromptHook>,
    on_spy: std::sync::OnceLock<SpyHook>,
    /// A change is held for the Spy (or its thread is asking it): the Spy's reads are to be told.
    awaiting: AtomicBool,
}

impl Default for Radar {
    fn default() -> Self {
        Self {
            state: Mutex::default(),
            wake: Condvar::new(),
            clock: Box::new(crate::agents::claude::clock::now_ms),
            on_prompt: std::sync::OnceLock::new(),
            on_spy: std::sync::OnceLock::new(),
            awaiting: AtomicBool::new(false),
        }
    }
}

impl Radar {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// With the wall clock `clock` (tests).
    pub fn with_clock(clock: Box<dyn Fn() -> u64 + Send + Sync>) -> Arc<Self> {
        Arc::new(Self { clock, ..Self::default() })
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A change: the model is to run again (no sooner than [`RUN_EVERY`] after the last run).
    fn changed(self: &Arc<Self>, mut st: MutexGuard<'_, State>) {
        st.changed = true;
        self.ensure_thread(&mut st);
        drop(st);
        self.wake.notify_one();
    }

    fn ensure_thread(self: &Arc<Self>, st: &mut State) {
        if st.started || st.stop {
            return;
        }
        st.started = true;
        let me = Arc::downgrade(self);
        if std::thread::Builder::new().name("radar".into()).spawn(move || run(&me)).is_err() {
            st.started = false;
        }
    }

    // ---- Feeds ----

    /// Session `session`'s agents' written files, from the Spy, in order. A path that can't be made
    /// absolute (a relative one with no `cwd`) is not a file the radar can name: left out. A record
    /// with no time takes `now` (Unix ms).
    pub fn touched(self: &Arc<Self>, session: SessionId, touches: &[Touched], now: u64) {
        let mut st = self.lock();
        for t in touches {
            match t {
                Touched::Edit { child, id, path, cwd, at } => {
                    if let Some(key) = PathKey::new(path, cwd.as_deref()) {
                        let at = at.unwrap_or(now);
                        st.index.edit_called(session, child.as_deref(), id.as_deref(), &key, at);
                        // A change of it judged L2 before this call was read: its own write.
                        if let Some(file) = st.index.id_of(&key) {
                            Disk::explained_late(&mut st.index, file, at);
                        }
                    }
                }
                Touched::Done { child, id, at, failed } => st.index.edit_done(session, child.as_deref(), id, at.unwrap_or(now), *failed),
                Touched::Restarted { child } => st.index.forget(session, child.as_deref()),
            }
        }
        self.changed(st);
    }

    /// The repo watcher's status of the worktree at `root` (of the repository whose common git
    /// folder is `common`), begun at `started` (Unix ms): its output, or `None` if it failed.
    pub fn status(self: &Arc<Self>, root: &str, common: &str, started: u64, out: Option<&str>) {
        let dirty = out.map(DirtySet::parse);
        let mut st = self.lock();
        st.index.status(root, common, started, dirty);
        self.changed(st);
    }

    /// The repo watcher saw `rel` (relative to the worktree at `root`) change: one hash lookup, and
    /// a judgement [`disk::SETTLE`] later (or once the Spy has read past it) if it is a touched file.
    pub fn disk_changed(self: &Arc<Self>, root: &str, rel: &str) {
        let now = (self.clock)();
        let mut st = self.lock();
        let facts = facts(&st);
        let full = format!("{}\\{rel}", root.trim_end_matches('\\'));
        let State { index, disk, .. } = &mut *st;
        if disk.changed(index, &full, now, &facts) {
            // A file of a collision shown: looked at once the edit call that may explain it is
            // known; if none does, its worktree's status is asked for now (it may be clean).
            let file = fold(&full);
            if st.collided.contains(&file) && !st.checks.iter().any(|c| c.file == file) {
                st.checks.push(PromptCheck { file, root: root.to_owned(), at: now });
            }
            self.changed(st);
        }
    }

    /// From now on, `hook` asks the repo hub for a prompt status of a worktree whose collided file
    /// changed with no edit call to explain it ([`PROMPT_SETTLE`]). Set once.
    pub fn on_prompt(&self, hook: PromptHook) {
        let _ = self.on_prompt.set(hook);
    }

    /// Prompt statuses asked for (tests).
    pub fn prompts(&self) -> u64 {
        self.lock().prompts
    }

    /// From now on, `hook` tells how far the Spy has read each session's records: a disk change
    /// is judged only past them (see [`disk`]). Set once. Without it every session counts as read.
    pub fn on_spy(&self, hook: SpyHook) {
        let _ = self.on_spy.set(hook);
    }

    /// The Spy handed over a read (`SpyWatch::on_read`): a change held for it is judged again. While
    /// none is, an atomic load and nothing else (no lock, no wake).
    pub fn spy_read(&self) {
        if !self.awaiting.load(Ordering::SeqCst) {
            return;
        }
        self.lock().reread = true;
        self.wake.notify_one();
    }

    /// Disk changes judged, made L2 candidates, held for the Spy, and judged at their bound with
    /// the Spy still behind; and the Spy asked how far it has read (tests).
    pub fn disk_counts(&self) -> (u64, u64, u64, u64, u64) {
        let st = self.lock();
        (st.disk.judged, st.disk.candidates, st.disk.held, st.disk.bounded, st.spy_asks)
    }

    /// Claude tab `session` started; `isolated`: as `claude --worktree` (its own copy from now on).
    pub fn claude_tab(self: &Arc<Self>, session: SessionId, isolated: bool) {
        let now = (self.clock)();
        let mut st = self.lock();
        let s = st.sessions.entry(session).or_default();
        s.activity = Some(Activity::Idle);
        s.isolated_since = isolated.then_some(now);
        self.changed(st);
    }

    /// Tab `session`'s folder, as Claude last recorded it. A folder in a Claude worktree names its
    /// own worktree too (see [`Self::own_worktree`]).
    pub fn linked(self: &Arc<Self>, session: SessionId, cwd: Option<&str>) {
        let mut st = self.lock();
        let abs = cwd.and_then(|c| absolute(c, None));
        let own = abs.as_deref().and_then(|c| crate::agents::claude::worktree::worktree_home(std::path::Path::new(c))).map(|h| fold(&h.top.to_string_lossy()));
        let cwd = abs.map(|c| fold(&c));
        let s = st.sessions.entry(session).or_default();
        let moved = own.is_some() && s.own.is_none();
        if moved {
            s.own = own;
        }
        if (cwd.is_some() && s.cwd != cwd) || moved {
            if cwd.is_some() {
                s.cwd = cwd;
            }
            self.changed(st);
        }
    }

    /// Tab `session`'s own worktree, `dir` (`claude --worktree`'s, from its start folder and name;
    /// or the worktree a Resume started in): its edits there are its own copy's (CR8). The
    /// Chief of Staff's E2E run 2 saw "Edited the shared copy after it was isolated" for a file
    /// in the session's own worktree, its link naming the folder it was started from.
    pub fn own_worktree(self: &Arc<Self>, session: SessionId, dir: Option<&str>) {
        let own = dir.and_then(|c| absolute(c, None)).map(|c| fold(&c));
        let mut st = self.lock();
        let s = st.sessions.entry(session).or_default();
        if own.is_some() && s.own != own {
            s.own = own;
            self.changed(st);
        }
    }

    /// Tab `session`'s pid file's `status` (`busy`, `idle`, `waiting`).
    pub fn activity(self: &Arc<Self>, session: SessionId, status: Option<&str>) {
        let a = match status {
            Some("busy") => Activity::Working,
            Some("waiting") => Activity::NeedsYou,
            _ => Activity::Idle,
        };
        let mut st = self.lock();
        let s = st.sessions.entry(session).or_default();
        if matches!(s.activity, Some(Activity::Ended(_))) || s.activity == Some(a) {
            return;
        }
        s.activity = Some(a);
        self.changed(st);
    }

    /// Tab `session`'s process ended.
    pub fn ended(self: &Arc<Self>, session: SessionId) {
        let now = (self.clock)();
        let mut st = self.lock();
        st.sessions.entry(session).or_default().activity = Some(Activity::Ended(now));
        st.expiries.insert(now + model::ENDED_GRACE + 1);
        self.changed(st);
    }

    /// Session `session`'s tab is gone: its touches with it.
    pub fn removed(self: &Arc<Self>, session: SessionId) {
        let mut st = self.lock();
        st.index.remove_session(session);
        st.sessions.remove(&session);
        self.changed(st);
    }

    // ---- Clients ----

    /// Every collision shown now goes to `backlog`, and every change from now on.
    pub fn listen(&self, backlog: &Arc<Backlog>) {
        let mut st = self.lock();
        let mut now: Vec<&Collision> = st.sent.values().collect();
        now.sort_by(|a, b| (a.level, a.since, &a.id).cmp(&(b.level, b.since, &b.id)));
        for c in now {
            backlog.send(message(c));
        }
        st.listeners.push(Arc::clone(backlog));
    }

    /// The user dismissed collision `id` (Not now): hidden until either side edits one of its files
    /// again. An id not shown is ignored.
    pub fn dismiss(self: &Arc<Self>, id: &str) {
        let mut st = self.lock();
        let Some(latest) = st.sent.get(id).map(|c| c.latest) else { return };
        st.dismissed.insert(id.to_owned(), latest);
        self.changed(st);
    }

    /// The files session `session`'s agents edited since each was last clean, the latest first
    /// (see [`TouchedFile`]).
    pub fn touched_files(&self, session: SessionId) -> Vec<TouchedFile> {
        self.lock().index.touched_files(session)
    }

    /// Runs `f` on the index (tests).
    pub fn with_index<R>(&self, f: impl FnOnce(&TouchIndex) -> R) -> R {
        f(&self.lock().index)
    }

    /// What the radar knows session `session` is doing (tests).
    pub fn activity_of(&self, session: SessionId) -> Option<Activity> {
        self.lock().sessions.get(&session).and_then(|s| s.activity)
    }

    /// Runs of the model, wakes of its thread, and messages sent (tests, gate X2).
    pub fn counts(&self) -> (u64, u64, u64) {
        let st = self.lock();
        (st.runs, st.wakes, st.messages)
    }

    /// Stops its thread.
    pub fn stop(&self) {
        self.lock().stop = true;
        self.wake.notify_one();
    }
}

/// The sessions' facts now, their folders' roots looked up in the index.
fn facts(st: &State) -> HashMap<SessionId, Facts> {
    st.sessions
        .iter()
        .map(|(id, s)| {
            // Its own worktree first: its copy, whatever folder its link names (E2E run 2).
            let root = s.own.as_deref().or(s.cwd.as_deref()).and_then(|c| st.index.roots().locate(c));
            (*id, Facts { activity: s.activity.unwrap_or(Activity::Idle), root, isolated_since: s.isolated_since, own_dir: s.own.clone() })
        })
        .collect()
}

/// The radar's thread (see the module docs).
fn run(me: &Weak<Radar>) {
    loop {
        let Some(radar) = me.upgrade() else { return };
        let mut st = radar.lock();
        if st.stop {
            return;
        }
        let now = (radar.clock)();
        let wall = Instant::now();
        // Disk changes due, or held ones the Spy may have read past since: judged now if it has
        // (a disk note is a change). The Spy is asked outside the lock.
        let retry = std::mem::take(&mut st.reread) && st.disk.waiting();
        if retry || st.disk.next().is_some_and(|d| d <= now) {
            let ids = st.disk.awaited(&st.index, now);
            let mut read: HashMap<SessionId, Option<u64>> = HashMap::new();
            if let Some(hook) = radar.on_spy.get().filter(|_| !ids.is_empty()) {
                // Set first: a read handed over while the Spy is asked is told (`spy_read`).
                radar.awaiting.store(true, Ordering::SeqCst);
                drop(st);
                let got = hook(&ids);
                st = radar.lock();
                if st.stop {
                    return;
                }
                st.spy_asks += 1;
                read = ids.into_iter().zip(got).collect();
            }
            let State { index, disk, .. } = &mut *st;
            if disk.settle(index, now, &|s| read.get(&s).copied().flatten()) {
                st.changed = true;
            }
            radar.awaiting.store(st.disk.waiting(), Ordering::SeqCst);
        }
        while st.expiries.first().is_some_and(|&e| e <= now) {
            st.expiries.pop_first();
            st.changed = true;
        }
        let prompt = due_prompts(&mut st, now);
        let due_run = st.changed && st.last_run.is_none_or(|l| wall >= l + RUN_EVERY);
        let mut out: Vec<(Vec<Arc<Backlog>>, Vec<ServerMsg>)> = Vec::new();
        if due_run {
            st.changed = false;
            st.last_run = Some(wall);
            st.runs += 1;
            let msgs = run_model(&mut st, now);
            if !msgs.is_empty() {
                st.listeners.retain(|b| !b.is_finished());
                st.messages += msgs.len() as u64;
                out.push((st.listeners.clone(), msgs));
            }
        }
        // When next: a run held back, a judgement, an expiry. Nothing: wait for a feed.
        let mut next: Option<Duration> = None;
        let mut soon = |d: Duration| next = Some(next.map_or(d, |n: Duration| n.min(d)));
        if st.changed {
            soon(st.last_run.map_or(Duration::ZERO, |l| (l + RUN_EVERY).saturating_duration_since(wall)));
        }
        if let Some(d) = st.disk.next() {
            soon(Duration::from_millis(d.saturating_sub(now)));
        }
        if st.reread && st.disk.waiting() {
            soon(Duration::ZERO);
        }
        if let Some(&e) = st.expiries.first() {
            soon(Duration::from_millis(e.saturating_sub(now)));
        }
        if let Some(c) = st.checks.iter().map(|c| c.at + PROMPT_SETTLE).min() {
            soon(Duration::from_millis(c.saturating_sub(now)));
        }
        #[cfg(test)]
        let in_window = st.in_window.take();
        let owed = st.changed;
        drop(st);
        if let Some(hook) = radar.on_prompt.get() {
            for root in &prompt {
                hook(root);
            }
        }
        for (listeners, msgs) in out {
            for b in &listeners {
                for m in &msgs {
                    b.send(m.clone());
                }
            }
        }
        #[cfg(test)]
        if let Some(f) = in_window {
            f();
        }
        let mut st = radar.lock();
        if st.stop {
            return;
        }
        // A feed's change, or a Spy read with a change held, since the unlock is not missed: each
        // set its flag under the lock, but its wake found no waiter, and `next` (a held change's
        // bound, say) knows nothing of it. A change held back for RUN_EVERY is in `next` already.
        let pending = (st.changed && !owed) || (st.reread && st.disk.waiting());
        let parks = !pending && next.is_none_or(|d| !d.is_zero());
        (st.parked, st.armed) = (parks, next);
        let mut st = match next {
            _ if !parks => st,
            Some(d) => radar.wake.wait_timeout(st, d).map(|r| r.0).unwrap_or_else(|e| e.into_inner().0),
            None => radar.wake.wait(st).unwrap_or_else(|e| e.into_inner()),
        };
        st.parked = false;
        st.wakes += 1;
        drop(st);
        drop(radar); // the thread holds the radar only while it works
    }
}

/// The collided files' changes due a look by `now`: the worktrees to ask a prompt status of, each
/// once. A change an edit call explains (one still waiting for its result, or called or answered
/// within [`PROMPT_WINDOW`] of it) is the agent's own write and asks nothing: the storm's spacing
/// holds while agents edit; a file going back (a delete, a revert, a checkout) is seen soon.
fn due_prompts(st: &mut State, now: u64) -> Vec<String> {
    if st.checks.is_empty() {
        return Vec::new();
    }
    let (due, rest): (Vec<PromptCheck>, Vec<PromptCheck>) = std::mem::take(&mut st.checks).into_iter().partition(|c| c.at + PROMPT_SETTLE <= now);
    st.checks = rest;
    let mut roots: Vec<String> = Vec::new();
    for c in due {
        let Some(id) = st.index.lookup(&c.file) else { continue }; // clean since: nothing to ask
        let Some(e) = st.index.entry_by_id(id) else { continue };
        let near = |t: u64| t != 0 && t.abs_diff(c.at) <= PROMPT_WINDOW;
        if e.touches.iter().any(|t| !t.settled() || near(t.last_at) || near(t.done_at)) {
            continue;
        }
        if !roots.contains(&c.root) {
            roots.push(c.root);
        }
    }
    st.prompts += roots.len() as u64;
    roots
}

/// Runs the model, and the messages its outcome makes: each collision new or changed since it was
/// last sent, and each one gone, with why.
fn run_model(st: &mut State, now: u64) -> Vec<ServerMsg> {
    let facts = facts(st);
    let o = model::collisions(&Inputs { index: &st.index, sessions: &facts, dismissed: &st.dismissed, now });
    let mut msgs = Vec::new();
    let mut shown: HashMap<String, Collision> = HashMap::with_capacity(o.shown.len());
    let mut collided = std::collections::HashSet::new();
    for c in o.shown {
        collided.extend(c.files.iter().map(|f| fold(&f.path)));
        // Gate X1: a collision that says what its last message said (only its edit times moved,
        // within the minute its words show, or its files' order) is not sent again: the clients
        // keep the copy they have, and so does `sent`, with the latest edit for a dismissal.
        let wire = match st.sent.get(&c.id) {
            Some(old) if says_the_same(old, &c) => Collision { latest: c.latest, ..old.clone() },
            _ => {
                msgs.push(message(&c));
                c
            }
        };
        shown.insert(wire.id.clone(), wire);
    }
    let hidden: HashMap<&str, Hidden> = o.hidden.iter().map(|(id, h)| (id.as_str(), *h)).collect();
    let mut gone: Vec<&String> = st.sent.keys().filter(|id| !shown.contains_key(*id)).collect();
    gone.sort();
    for id in gone {
        let reason = match hidden.get(id.as_str()) {
            Some(Hidden::Ended) => ClearReason::Ended,
            Some(Hidden::Isolated) => ClearReason::Isolated,
            Some(Hidden::Dismissed) => ClearReason::Dismissed,
            None => ClearReason::Clean,
        };
        msgs.push(ServerMsg::CollisionCleared { id: id.clone(), reason });
    }
    // A dismissal of a collision there is no more is forgotten.
    st.dismissed.retain(|id, _| shown.contains_key(id) || hidden.contains_key(id.as_str()));
    st.collided = collided;
    st.sent = shown;
    msgs
}

/// The resolution of the edit times a banner shows (a clock time, `14:05`).
pub const SHOWN_EVERY: u64 = 60_000;

/// Whether collision `b` says what `a`, its last message, said: the same evidence, sessions,
/// worktrees, counts and files, each file's agents the same, and each one's last edit in the same
/// minute (the banner, the rail and the queue show clock times to the minute). The files' order (the
/// latest first) is not compared: a banner names the file it named first while it is still listed.
fn says_the_same(a: &Collision, b: &Collision) -> bool {
    let same_by = |x: &model::By, y: &model::By| x.session == y.session && x.child == y.child && x.at / SHOWN_EVERY == y.at / SHOWN_EVERY;
    a.level == b.level
        && a.sessions == b.sessions
        && a.worktree == b.worktree
        && a.other_worktree == b.other_worktree
        && a.more == b.more
        && a.since == b.since
        && a.dirty == b.dirty
        && a.files.len() == b.files.len()
        && a.files.iter().all(|f| b.files.iter().find(|g| g.path == f.path).is_some_and(|g| g.by.len() == f.by.len() && f.by.iter().zip(&g.by).all(|(x, y)| same_by(x, y))))
}

/// The wire's level.
fn level(l: Level) -> CollisionLevel {
    match l {
        Level::BothEdited => CollisionLevel::BothEdited,
        Level::ChangedUnder => CollisionLevel::ChangedUnder,
        Level::MergeOverlap => CollisionLevel::MergeOverlap,
        Level::WithinLead => CollisionLevel::WithinLead,
        Level::EditedOutside => CollisionLevel::EditedOutside,
    }
}

/// Collision `c` as sent.
fn message(c: &Collision) -> ServerMsg {
    ServerMsg::Collision {
        id: c.id.clone(),
        level: level(c.level),
        sessions: c.sessions.clone(),
        worktree: c.worktree.clone(),
        other_worktree: c.other_worktree.clone(),
        files: c.files.iter().map(|f| CollisionFile { path: f.path.clone(), by: f.by.iter().map(|b| CollisionBy { session_id: b.session, child: b.child.clone(), at: b.at }).collect() }).collect(),
        more: c.more,
        since: c.since,
        dirty: c.dirty,
    }
}

/// The radar's own thread and messages, fed directly (no supervisor, no process): M13's alert for
/// an isolated session, an ended session's pairs cleared 10 minutes after its end, an L2 judged
/// when due, a closed tab's collision cleared. Every wait is bounded.
#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;

    const GIT: &str = r"C:\Repo\.git";

    fn edit(path: &str, id: &str, at: u64) -> [Touched; 2] {
        [Touched::Edit { child: None, id: Some(id.into()), path: path.into(), cwd: None, at: Some(at) }, Touched::Done { child: None, id: id.into(), at: Some(at + 100), failed: false }]
    }

    /// The radar's messages to `b`, waiting up to 3 s for one that `pred` accepts.
    fn until(b: &Backlog, pred: impl Fn(&ServerMsg) -> bool) -> ServerMsg {
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            for t in b.take_control() {
                let m: ServerMsg = serde_json::from_str(&t).unwrap();
                if pred(&m) {
                    return m;
                }
            }
            assert!(Instant::now() < deadline, "timed out");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn world() -> (Arc<Radar>, Arc<AtomicU64>, Arc<Backlog>) {
        let now = Arc::new(AtomicU64::new(1_000_000));
        let clock = Arc::clone(&now);
        let radar = Radar::with_clock(Box::new(move || clock.load(Ordering::SeqCst)));
        radar.status(r"C:\Repo", GIT, 0, Some("# branch.head main\n"));
        radar.status(r"C:\Repo\.claude\worktrees\kaava-s03", GIT, 0, Some("# branch.head worktree-kaava-s03\n"));
        let b = Arc::new(Backlog::new(1 << 20, 1 << 19));
        radar.listen(&b);
        (radar, now, b)
    }

    /// M13: an isolated session edits the shared copy by its absolute path: CR8's alert.
    #[test]
    fn m13_an_isolated_session_editing_the_shared_copy_is_an_alert() {
        let (radar, _, b) = world();
        radar.claude_tab(3, true);
        radar.linked(3, Some(r"C:\Repo\.claude\worktrees\kaava-s03"));
        radar.touched(3, &edit(r"C:\Repo\.claude\worktrees\kaava-s03\src\a.rs", "t1", 1_000_100), 0);
        radar.touched(3, &edit(r"C:\Repo\src\a.rs", "t2", 1_000_200), 0);
        let m = until(&b, |m| matches!(m, ServerMsg::Collision { .. }));
        let ServerMsg::Collision { level, sessions, worktree, files, .. } = m else { unreachable!() };
        assert_eq!((level, sessions.as_slice(), worktree.as_str(), files[0].path.as_str()), (CollisionLevel::EditedOutside, &[3][..], r"C:\Repo", r"C:\Repo\src\a.rs"));
        radar.stop();
    }

    /// E2E run 2 (2026-11-28): "Edited the shared copy after it was isolated. S04 edited
    /// 2026-11-28.md" in its own worktree. An isolated session whose link names the folder it was
    /// started from (the main checkout) still edits its own copy inside its own worktree; outside
    /// it, CR8 still alerts.
    #[test]
    fn an_isolated_sessions_edits_in_its_own_worktree_are_its_own_copys() {
        let (radar, _, b) = world();
        radar.claude_tab(4, true);
        radar.own_worktree(4, Some(r"C:\Repo\.claude\worktrees\kaava-s03"));
        radar.linked(4, Some(r"C:\Repo"));
        radar.touched(4, &edit(r"C:\Repo\.claude\worktrees\kaava-s03\docs\cos\log\2026-11-28.md", "t1", 1_000_100), 0);
        std::thread::sleep(Duration::from_millis(700));
        assert!(b.take_control().iter().all(|t| !t.contains("edited_outside")), "its own worktree's file counted as the shared copy");
        radar.touched(4, &edit(r"C:\Repo\src\a.rs", "t2", 1_000_200), 0);
        let ServerMsg::Collision { level, files, .. } = until(&b, |m| matches!(m, ServerMsg::Collision { .. })) else { unreachable!() };
        assert_eq!((level, files.len(), files[0].path.as_str()), (CollisionLevel::EditedOutside, 1, r"C:\Repo\src\a.rs"));
        radar.stop();
    }

    /// An ended session's pair clears 10 minutes after its end, with why.
    #[test]
    fn an_ended_sessions_pair_clears_after_ten_minutes() {
        let (radar, now, b) = world();
        for s in [2, 3] {
            radar.claude_tab(s, false);
            radar.linked(s, Some(r"C:\Repo"));
        }
        radar.touched(2, &edit(r"C:\Repo\a.rs", "t1", 1_000_000), 0);
        radar.touched(3, &edit(r"C:\Repo\a.rs", "t2", 1_000_000), 0);
        let ServerMsg::Collision { id, .. } = until(&b, |m| matches!(m, ServerMsg::Collision { .. })) else { unreachable!() };
        radar.ended(2);
        assert_eq!(radar.lock().expiries.first(), Some(&(1_000_000 + model::ENDED_GRACE + 1)), "a run is due when its 10 minutes are up");
        now.fetch_add(9 * 60_000, Ordering::SeqCst);
        radar.activity(3, Some("busy")); // a poke: the model runs at the new time
        std::thread::sleep(Duration::from_millis(700));
        assert!(b.take_control().iter().all(|t| !t.contains("collision_cleared")), "cleared before the 10 minutes");
        now.fetch_add(2 * 60_000, Ordering::SeqCst);
        radar.activity(3, Some("idle"));
        let m = until(&b, |m| matches!(m, ServerMsg::CollisionCleared { .. }));
        assert_eq!(m, ServerMsg::CollisionCleared { id, reason: ClearReason::Ended });
        radar.stop();
    }

    /// L2 live: a touched file changes with no edit call to explain it while another session
    /// works: judged when due, by the radar's own thread.
    #[test]
    fn a_disk_change_is_judged_by_the_thread_when_due() {
        let (radar, now, b) = world();
        for s in [2, 3] {
            radar.claude_tab(s, false);
            radar.linked(s, Some(r"C:\Repo"));
        }
        radar.activity(3, Some("busy"));
        radar.touched(2, &edit(r"C:\Repo\src\a.rs", "t1", 900_000), 0);
        radar.disk_changed(r"C:\Repo", r"src\a.rs");
        radar.disk_changed(r"C:\Repo", r"src\untouched.rs");
        assert_eq!(radar.lock().disk.len(), 1, "an untouched path is no change");
        // Due SETTLE later: the fake clock moves past it, and a poke wakes the thread to judge it.
        now.fetch_add(3_000, Ordering::SeqCst);
        radar.activity(2, Some("idle"));
        let m = until(&b, |m| matches!(m, ServerMsg::Collision { .. }));
        let ServerMsg::Collision { level, sessions, .. } = m else { unreachable!() };
        assert_eq!((level, sessions.as_slice()), (CollisionLevel::ChangedUnder, &[2, 3][..]));
        radar.stop();
    }

    /// The coalescing: 50 edits in 300 ms run the model twice at most (at once, then no sooner
    /// than RUN_EVERY after), and the last state is the one sent.
    #[test]
    fn a_burst_of_edits_runs_the_model_at_most_every_500_ms() {
        let (radar, _, b) = world();
        let start = Instant::now();
        for i in 0..50u64 {
            radar.touched(2 + (i % 2) as u32, &edit(&format!(r"C:\Repo\f{}.rs", i / 2), &format!("t{i}"), 1_000_000 + i), 0);
            // 6 ms apart (spun: a sleep on Windows takes 15 ms at least).
            let t = Instant::now();
            while t.elapsed() < Duration::from_millis(6) {
                std::hint::spin_loop();
            }
        }
        let (ran, took) = (radar.counts().0, start.elapsed());
        // One at once, then one per RUN_EVERY at most (and one more in flight); without the
        // coalescing about one per edit.
        let most = (took.as_millis() / RUN_EVERY.as_millis()) as u64 + 2;
        assert!(ran >= 1 && ran <= most, "{ran} runs in {took:?}");
        assert!(most < 25, "the burst took {took:?}: too long for this test to have teeth");
        let m = until(&b, |m| matches!(m, ServerMsg::Collision { files, more, .. } if files.len() as u32 + more == 25));
        assert!(matches!(m, ServerMsg::Collision { .. }));
        radar.stop();
    }

    /// The backstop, for a change judged with no Spy to wait for (none wired, or past its BOUND):
    /// a session's own write is never left as L2 when its edit call is read after the judgement.
    /// The change judged unexplained, then the call that explains it read, and the banner goes,
    /// with no status needed. A call far from the change explains nothing.
    #[test]
    fn a_late_edit_call_takes_its_own_write_back_from_l2() {
        let (radar, now, b) = world();
        for s in [2, 3] {
            radar.claude_tab(s, false);
            radar.linked(s, Some(r"C:\Repo"));
            radar.activity(s, Some("busy"));
        }
        radar.touched(2, &edit(r"C:\Repo\src\a.rs", "t1", 900_000), 0);
        // 2's next write of it, its call not read yet; judged SETTLE later: L2, 3 the suspect.
        now.store(1_000_000, Ordering::SeqCst);
        radar.disk_changed(r"C:\Repo", r"src\a.rs");
        now.store(1_000_000 + disk::SETTLE + 1, Ordering::SeqCst);
        radar.activity(2, Some("idle"));
        radar.activity(2, Some("busy"));
        let ServerMsg::Collision { id, level, .. } = until(&b, |m| matches!(m, ServerMsg::Collision { .. })) else { unreachable!() };
        assert_eq!(level, CollisionLevel::ChangedUnder, "the false banner, with no Spy to wait for");
        // A call of it long after the write explains nothing: still up.
        radar.touched(2, &edit(r"C:\Repo\src\a.rs", "t3", 1_000_000 + 10_000), 0);
        std::thread::sleep(Duration::from_millis(700));
        assert!(b.take_control().iter().all(|t| !t.contains("collision_cleared")), "a far call took the note back");
        // The late call of the write itself (its record's time 50 ms before the change): taken back.
        radar.touched(2, &edit(r"C:\Repo\src\a.rs", "t2", 999_950), 0);
        let m = until(&b, |m| matches!(m, ServerMsg::CollisionCleared { .. }));
        assert_eq!(m, ServerMsg::CollisionCleared { id, reason: ClearReason::Clean });
        radar.stop();
    }

    /// A fake Spy: how far it has read each session (`None`: all of it), and how often it was asked.
    type FakeSpy = Arc<Mutex<(HashMap<SessionId, Option<u64>>, u64)>>;

    fn fake_spy(radar: &Arc<Radar>) -> FakeSpy {
        let spy: FakeSpy = Arc::default();
        let s = Arc::clone(&spy);
        radar.on_spy(Arc::new(move |ids: &[SessionId]| {
            let mut s = s.lock().unwrap();
            s.1 += 1;
            ids.iter().map(|id| s.0.get(id).copied().flatten()).collect()
        }));
        spy
    }

    /// Waits (at most 3 s) until `pred` holds over the radar's disk counts (judged, candidates,
    /// held, bounded, Spy asked).
    fn until_disk(radar: &Radar, pred: impl Fn((u64, u64, u64, u64, u64)) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(3);
        while !pred(radar.disk_counts()) {
            assert!(Instant::now() < deadline, "timed out: {:?}", radar.disk_counts());
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Sessions 2 and 3 in the shared copy, 3 busy; 2 (whose lead is idle while its subagent
    /// edits, as `review`'s load has it) edited `src\a.rs` at 900 000.
    fn pair(radar: &Arc<Radar>, two: &str) {
        for s in [2, 3] {
            radar.claude_tab(s, false);
            radar.linked(s, Some(r"C:\Repo"));
        }
        radar.activity(2, Some(two));
        radar.activity(3, Some("busy"));
        radar.touched(2, &edit(r"C:\Repo\src\a.rs", "t1", 900_000), 0);
    }

    /// The false L2 fixed (the `edits` and `review` loads' "changed while ② worked" banners): a
    /// session's own write whose edit call the Spy reads late is judged only once the Spy has
    /// handed that call over, and so is never shown, not even briefly. A read that began after the
    /// change but before the window's end isn't past it.
    #[test]
    fn a_sessions_own_write_read_late_by_the_spy_shows_no_banner() {
        let (radar, now, b) = world();
        let spy = fake_spy(&radar);
        pair(&radar, "idle");
        // 2's subagent writes a.rs again; the Spy's last read of 2 began before it.
        spy.lock().unwrap().0.insert(2, Some(999_000));
        now.store(1_000_000, Ordering::SeqCst);
        radar.disk_changed(r"C:\Repo", r"src\a.rs");
        now.store(1_000_000 + disk::SETTLE, Ordering::SeqCst);
        radar.activity(3, Some("idle"));
        radar.activity(3, Some("busy")); // a poke: the thread looks at what is due
        until_disk(&radar, |c| c.2 == 1);
        // A read of 2 that began 500 ms after the change, still with more to read: held.
        spy.lock().unwrap().0.insert(2, Some(1_000_500));
        let asked = radar.disk_counts().4;
        radar.spy_read();
        until_disk(&radar, |c| c.4 > asked);
        std::thread::sleep(Duration::from_millis(700));
        assert_eq!(radar.disk_counts().0, 0, "judged before the Spy read past the change");
        // The Spy hands the call over (its record 50 ms before the write), then says so.
        radar.touched(2, &edit(r"C:\Repo\src\a.rs", "t2", 999_950), 0);
        spy.lock().unwrap().0.insert(2, None);
        radar.spy_read();
        until_disk(&radar, |c| c.0 == 1);
        std::thread::sleep(Duration::from_millis(700));
        assert_eq!(radar.disk_counts(), (1, 0, 1, 0, asked + 2));
        let sent = b.take_control();
        assert!(sent.iter().all(|t| !t.contains("changed_under")), "a banner was shown: {sent:?}");
        radar.stop();
    }

    /// Genuine L2 keeps its latency. Another program's write (the user's editor, a formatter, a
    /// checkout) with the Spy caught up is judged at SETTLE (2.1 s, was 2.5); with the Spy behind
    /// on the working session, as soon as it has read past the change, not at the bound.
    #[test]
    fn a_genuine_outside_change_is_l2_within_its_budget() {
        let (radar, now, b) = world();
        let spy = fake_spy(&radar);
        pair(&radar, "busy");
        now.store(1_000_000, Ordering::SeqCst);
        radar.disk_changed(r"C:\Repo", r"src\a.rs");
        now.store(1_000_000 + 2_100, Ordering::SeqCst);
        radar.activity(3, Some("idle"));
        let m = until(&b, |m| matches!(m, ServerMsg::Collision { .. }));
        let ServerMsg::Collision { id, level, sessions, .. } = m else { unreachable!() };
        assert_eq!((level, sessions.as_slice()), (CollisionLevel::ChangedUnder, &[2, 3][..]));
        assert_eq!(radar.disk_counts().2, 0, "held with the Spy caught up");
        // Committed (clean), then changed again by another program while 3 works and the Spy is
        // behind on 3's busy transcript: held, then L2 once a read that began past the window is in.
        radar.status(r"C:\Repo", GIT, 1_000_000 + 2_200, Some("# branch.head main\n"));
        until(&b, |m| matches!(m, ServerMsg::CollisionCleared { .. }));
        radar.activity(3, Some("busy"));
        radar.touched(2, &edit(r"C:\Repo\src\a.rs", "t5", 1_010_000), 0);
        spy.lock().unwrap().0.insert(3, Some(1_019_000));
        now.store(1_020_000, Ordering::SeqCst);
        radar.disk_changed(r"C:\Repo", r"src\a.rs");
        now.store(1_020_000 + disk::SETTLE, Ordering::SeqCst);
        radar.activity(2, Some("idle"));
        until_disk(&radar, |c| c.2 == 1);
        spy.lock().unwrap().0.insert(3, Some(1_020_000 + disk::WINDOW + 50));
        radar.spy_read();
        let m = until(&b, |m| matches!(m, ServerMsg::Collision { .. }));
        assert!(matches!(m, ServerMsg::Collision { id: ref again, level: CollisionLevel::ChangedUnder, .. } if *again == id), "{m:?}");
        assert_eq!(radar.disk_counts().3, 0, "judged at the bound");
        radar.stop();
    }

    /// A session whose transcript the Spy stops reading (it never hands a read over) holds the
    /// judgement until BOUND after the change, and no longer.
    #[test]
    fn a_spy_that_stops_reading_holds_the_judgement_to_its_bound() {
        let (radar, now, b) = world();
        let spy = fake_spy(&radar);
        pair(&radar, "busy");
        spy.lock().unwrap().0.insert(3, Some(0));
        now.store(1_000_000, Ordering::SeqCst);
        radar.disk_changed(r"C:\Repo", r"src\a.rs");
        now.store(1_000_000 + disk::SETTLE, Ordering::SeqCst);
        radar.activity(2, Some("idle"));
        until_disk(&radar, |c| c.2 == 1);
        assert_eq!(radar.lock().disk.next(), Some(1_000_000 + disk::BOUND), "its one timer: the bound");
        now.store(1_000_000 + disk::BOUND - 1, Ordering::SeqCst);
        let asked = radar.disk_counts().4;
        radar.spy_read();
        until_disk(&radar, |c| c.4 > asked);
        std::thread::sleep(Duration::from_millis(600));
        assert!(b.take_control().iter().all(|t| !t.contains("changed_under")), "judged before the bound");
        now.store(1_000_000 + disk::BOUND, Ordering::SeqCst);
        radar.activity(2, Some("busy"));
        let m = until(&b, |m| matches!(m, ServerMsg::Collision { .. }));
        assert!(matches!(m, ServerMsg::Collision { level: CollisionLevel::ChangedUnder, .. }), "{m:?}");
        assert_eq!(radar.disk_counts().3, 1, "judged at its bound with the Spy behind");
        radar.stop();
    }

    /// Waits (at most 3 s) until the radar's thread owes nothing: in its wait, with no run held back
    /// for [`RUN_EVERY`] (a feed's change lands that late: a quiet stretch shorter than it is no
    /// proof) and no Spy read to look at. Its wakes then, and the one timer it armed.
    fn settled(radar: &Radar) -> (u64, Option<Duration>) {
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            {
                let st = radar.lock();
                if st.parked && !st.changed && !st.reread {
                    return (st.wakes, st.armed);
                }
            }
            assert!(Instant::now() < deadline, "the thread never settled");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// No idle cost: the Spy's reads wake the radar only while a change is held for them; a held
    /// change arms its bound and nothing else (no polling); with nothing pending, no timer at all.
    #[test]
    fn the_spys_reads_cost_nothing_while_no_change_waits() {
        let (radar, now, _b) = world();
        let spy = fake_spy(&radar);
        pair(&radar, "busy");
        let (w, armed) = settled(&radar);
        assert_eq!(armed, None, "a timer with nothing pending");
        for _ in 0..200 {
            radar.spy_read();
        }
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!((radar.counts().1, spy.lock().unwrap().1), (w, 0), "a Spy read woke the radar with nothing pending");
        // A change held for the Spy: one wake per Spy read, none in between.
        spy.lock().unwrap().0.insert(3, Some(0));
        now.store(1_000_000, Ordering::SeqCst);
        radar.disk_changed(r"C:\Repo", r"src\a.rs");
        now.store(1_000_000 + disk::SETTLE, Ordering::SeqCst);
        radar.activity(2, Some("idle"));
        until_disk(&radar, |c| c.2 == 1);
        let (w, armed) = settled(&radar);
        assert_eq!(armed, Some(Duration::from_millis(disk::BOUND - disk::SETTLE)), "a held change's one timer: its bound");
        std::thread::sleep(Duration::from_millis(1_000));
        assert_eq!(radar.counts().1, w, "the thread polled while a change was held");
        // Judged (the Spy read past it): nothing pending, no timer, and the Spy's reads cost nothing.
        spy.lock().unwrap().0.insert(3, None);
        radar.spy_read();
        until_disk(&radar, |c| c.0 == 1);
        assert_eq!(radar.lock().disk.next(), None);
        let (w, armed) = settled(&radar);
        assert_eq!(armed, None, "a timer with nothing pending");
        let asked = spy.lock().unwrap().1;
        for _ in 0..200 {
            radar.spy_read();
        }
        std::thread::sleep(Duration::from_millis(1_000));
        assert_eq!((radar.counts().1, spy.lock().unwrap().1), (w, asked), "a wake or a Spy ask with nothing pending");
        radar.stop();
    }

    /// Session 3's Spy behind (read to 0) while a change of `src\a.rs` is due: held for it, and the
    /// thread settled on its one timer, the bound.
    fn hold(radar: &Arc<Radar>, now: &AtomicU64, spy: &FakeSpy) {
        pair(radar, "busy");
        spy.lock().unwrap().0.insert(3, Some(0));
        now.store(1_000_000, Ordering::SeqCst);
        radar.disk_changed(r"C:\Repo", r"src\a.rs");
        now.store(1_000_000 + disk::SETTLE, Ordering::SeqCst);
        radar.activity(2, Some("idle"));
        until_disk(radar, |c| c.2 == 1);
        let (_, armed) = settled(radar);
        assert_eq!(armed, Some(Duration::from_millis(disk::BOUND - disk::SETTLE)), "held to its bound");
    }

    /// The thread at a park: what it still owed (a change, a Spy read with a change held), the timer
    /// it armed, its wakes and runs.
    #[derive(Debug)]
    struct Parked {
        changed: bool,
        reread: bool,
        armed: Option<Duration>,
        wakes: u64,
        runs: u64,
    }

    /// Runs `feed` in the thread's next unlocked window (after it decided when to wake next, before
    /// it waits), started by a bare wake (no feed of its own), and the thread at its first park after.
    fn in_window(radar: &Arc<Radar>, feed: impl FnOnce(&Arc<Radar>) + Send + 'static) -> Parked {
        let fired = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (done, weak) = (Arc::clone(&fired), Arc::downgrade(radar));
        radar.lock().in_window = Some(Box::new(move || {
            if let Some(r) = weak.upgrade() {
                feed(&r);
            }
            done.store(true, Ordering::SeqCst);
        }));
        radar.wake.notify_one();
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            {
                // Parked after the feed: a new park (`parked` is cleared at each wake, before it).
                let st = radar.lock();
                if fired.load(Ordering::SeqCst) && st.parked {
                    return Parked { changed: st.changed, reread: st.reread && st.disk.waiting(), armed: st.armed, wakes: st.wakes, runs: st.runs };
                }
            }
            assert!(Instant::now() < deadline, "the thread never parked after the feed");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Waits (at most `ms`) until `pred` holds.
    fn within(ms: u64, what: &str, pred: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_millis(ms);
        while !pred() {
            assert!(Instant::now() < deadline, "{what}: not within {ms} ms");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// A feed's change landing while the thread is unlocked (sending, asking for a status) sets
    /// `changed`, but its wake finds no waiter: the thread must not then wait out the timer it had
    /// armed (a held change's 2.9 s bound). It runs the model within RUN_EVERY. A window with no feed
    /// costs nothing more (one wake, the same timer); with no timer armed the old guard holds.
    #[test]
    fn a_change_landing_while_the_thread_is_unlocked_is_not_held_to_its_timer() {
        let (radar, now, _b) = world();
        let spy = fake_spy(&radar);
        hold(&radar, &now, &spy);
        let bound = Some(Duration::from_millis(disk::BOUND - disk::SETTLE));
        // Nothing lands: the test's wake and no other, and the same one timer.
        let (w, _) = settled(&radar);
        let p = in_window(&radar, |_| {});
        assert_eq!((p.changed, p.armed, p.wakes), (false, bound, w + 1), "{p:?}");
        // A change lands just after a run: owed RUN_EVERY at most, not the bound, and waited for
        // (one timer, no spinning while the run is held back).
        let runs = radar.counts().0;
        radar.activity(2, Some("busy"));
        within(1_000, "the poke's run", || radar.counts().0 > runs);
        let (w0, _) = settled(&radar);
        let p = in_window(&radar, |r| r.activity(3, Some("idle")));
        assert!(!p.changed || p.armed.is_some_and(|d| d <= RUN_EVERY), "the change waits for the bound: {p:?}");
        within(1_500, "the model's run", || radar.counts().0 > p.runs || !radar.lock().changed);
        // The test's wake, the look again at the change, the held-back run's timer.
        let (w, _) = settled(&radar);
        assert!(w <= w0 + 3, "{} wakes for one held-back run", w - w0);
        // Judged (the Spy read past it): no timer. A change landing then (the old guard's case).
        spy.lock().unwrap().0.insert(3, None);
        radar.spy_read();
        until_disk(&radar, |c| c.0 == 1);
        let (_, armed) = settled(&radar);
        assert_eq!(armed, None);
        let p = in_window(&radar, |r| r.activity(3, Some("busy")));
        assert!(!p.changed || p.armed.is_some_and(|d| d <= RUN_EVERY), "the change waits for a feed: {p:?}");
        radar.stop();
    }

    /// A Spy read handed over while the thread is unlocked, with a change held, sets `reread`, but
    /// its wake finds no waiter: the change is judged on that read, not at its bound. A read while
    /// nothing is held costs nothing (one wake, no ask, no timer).
    #[test]
    fn a_spy_read_landing_while_the_thread_is_unlocked_is_not_held_to_the_bound() {
        let (radar, now, _b) = world();
        let spy = fake_spy(&radar);
        hold(&radar, &now, &spy);
        // The Spy reads past it and hands the read over in the window.
        let s = Arc::clone(&spy);
        let p = in_window(&radar, move |r| {
            s.lock().unwrap().0.insert(3, None);
            r.spy_read();
        });
        assert!(!p.reread, "the read waits for the bound: {p:?}");
        within(1_500, "the judgement", || radar.disk_counts().0 == 1);
        assert_eq!(radar.disk_counts().3, 0, "judged at the bound");
        // Nothing held now: a read in the window is an atomic load, and the thread parks as it was.
        let (w, armed) = settled(&radar);
        assert_eq!(armed, None);
        let asked = spy.lock().unwrap().1;
        let p = in_window(&radar, |r| r.spy_read());
        assert_eq!((p.reread, p.armed, p.wakes, p.runs > 0, spy.lock().unwrap().1), (false, None, w + 1, true, asked), "{p:?}");
        radar.stop();
    }

    /// X3's clearing in a storm: a collided file that changes with no edit call to explain it (a
    /// delete, a revert) asks the repo hub for a prompt status of its worktree, once, after
    /// PROMPT_SETTLE; the agents' own edits of it ask nothing (the storm's spacing holds), and
    /// neither does a change of a touched file no collision shows.
    #[test]
    fn an_unexplained_change_of_a_collided_file_asks_for_a_prompt_status() {
        let (radar, now, b) = world();
        let asked: Arc<Mutex<Vec<String>>> = Arc::default();
        radar.on_prompt({
            let asked = Arc::clone(&asked);
            Arc::new(move |root: &str| asked.lock().unwrap().push(root.to_owned()))
        });
        for s in [2, 3] {
            radar.claude_tab(s, false);
            radar.linked(s, Some(r"C:\Repo"));
        }
        radar.touched(2, &edit(r"C:\Repo\a.rs", "t1", 1_000_000), 0);
        radar.touched(3, &edit(r"C:\Repo\a.rs", "t2", 1_000_000), 0);
        radar.touched(2, &edit(r"C:\Repo\alone.rs", "t3", 1_000_000), 0);
        until(&b, |m| matches!(m, ServerMsg::Collision { .. }));
        let wait_runs = |n: u64| {
            let deadline = Instant::now() + Duration::from_secs(3);
            while radar.counts().0 < n {
                assert!(Instant::now() < deadline, "the model never ran");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        // The agent's own write: an edit call 300 ms before it.
        now.store(1_000_300, Ordering::SeqCst);
        radar.disk_changed(r"C:\Repo", "a.rs");
        // A file no collision shows.
        radar.disk_changed(r"C:\Repo", "alone.rs");
        now.store(1_000_300 + PROMPT_SETTLE + 1, Ordering::SeqCst);
        let runs = radar.counts().0;
        radar.activity(2, Some("busy")); // a poke: the thread looks at what is due
        wait_runs(runs + 1);
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(radar.prompts(), 0, "an edit's own write, or an uncollided file's, asked for a status");
        // 5 s after the edits: the file went back (deleted, reverted).
        now.store(1_005_000, Ordering::SeqCst);
        radar.disk_changed(r"C:\Repo", "a.rs");
        radar.disk_changed(r"C:\Repo", "a.rs"); // the same save, notified again
        assert_eq!(radar.prompts(), 0, "asked before the edit call that may explain it is known");
        now.store(1_005_000 + PROMPT_SETTLE, Ordering::SeqCst);
        let runs = radar.counts().0;
        radar.activity(2, Some("idle"));
        wait_runs(runs + 1);
        let deadline = Instant::now() + Duration::from_secs(3);
        while asked.lock().unwrap().is_empty() {
            assert!(Instant::now() < deadline, "no prompt status asked for");
            std::thread::sleep(Duration::from_millis(5));
        }
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(*asked.lock().unwrap(), [r"C:\Repo"], "once, for its worktree");
        assert_eq!(radar.prompts(), 1);
        radar.stop();
    }

    /// Gate X1: a banner that stands still is not sent again. Another edit of a collided file by
    /// the same agents, in the minute its banner shows, runs the model and sends nothing; an edit
    /// in the next minute (its clock time changes) and an edit of another shared file each send it
    /// once. A dismissal still holds the latest edit, though it was not sent.
    #[test]
    fn a_collision_that_says_the_same_is_not_sent_again() {
        let (radar, _, b) = world();
        let collisions = |b: &Backlog| b.take_control().iter().filter(|t| t.contains("\"type\":\"collision\"")).count();
        let ran = |radar: &Radar, after: u64| {
            let deadline = Instant::now() + Duration::from_secs(3);
            while radar.counts().0 <= after {
                assert!(Instant::now() < deadline, "the model never ran");
                std::thread::sleep(Duration::from_millis(5));
            }
            settled(radar);
        };
        radar.touched(2, &edit(r"C:\Repo\a.rs", "t1", 1_000_000), 0);
        radar.touched(3, &edit(r"C:\Repo\a.rs", "t2", 1_000_100), 0);
        until(&b, |m| matches!(m, ServerMsg::Collision { .. }));
        settled(&radar);
        b.take_control();
        // The same agents again, later in the same minute: the model runs, nothing is sent.
        for (i, (s, at)) in [(2, 1_000_500), (3, 1_001_000), (2, 1_010_000)].into_iter().enumerate() {
            let runs = radar.counts().0;
            radar.touched(s, &edit(r"C:\Repo\a.rs", &format!("u{i}"), at), 0);
            ran(&radar, runs);
        }
        assert_eq!(collisions(&b), 0, "a collision that says the same was sent again");
        assert_eq!(radar.lock().sent.values().next().map(|c| c.latest), Some(1_010_000), "the latest edit, kept for a dismissal");
        // The next minute: its clock time changes, so it is sent, once.
        let runs = radar.counts().0;
        radar.touched(3, &edit(r"C:\Repo\a.rs", "v1", 1_020_000), 0);
        ran(&radar, runs);
        assert_eq!(collisions(&b), 1, "a new clock time not sent once");
        // Another file both edited: sent, once.
        let runs = radar.counts().0;
        radar.touched(2, &edit(r"C:\Repo\b.rs", "w1", 1_020_100), 0);
        radar.touched(3, &edit(r"C:\Repo\b.rs", "w2", 1_020_200), 0);
        ran(&radar, runs);
        let sent = b.take_control();
        let ms: Vec<ServerMsg> = sent.iter().map(|t| serde_json::from_str(t).unwrap()).collect();
        assert!(matches!(ms.as_slice(), [ServerMsg::Collision { files, .. }] if files.len() == 2), "{ms:?}");
        radar.stop();
    }

    /// A closed tab takes its collisions with it (`clean`: nothing of it is left to collide).
    #[test]
    fn a_closed_tabs_collision_clears() {
        let (radar, _, b) = world();
        radar.touched(2, &edit(r"C:\Repo\a.rs", "t1", 1_000_000), 0);
        radar.touched(3, &edit(r"C:\Repo\a.rs", "t2", 1_000_000), 0);
        let ServerMsg::Collision { id, .. } = until(&b, |m| matches!(m, ServerMsg::Collision { .. })) else { unreachable!() };
        radar.removed(2);
        let m = until(&b, |m| matches!(m, ServerMsg::CollisionCleared { .. }));
        assert_eq!(m, ServerMsg::CollisionCleared { id, reason: ClearReason::Clean });
        radar.stop();
    }
}
