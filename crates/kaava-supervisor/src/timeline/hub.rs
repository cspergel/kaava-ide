//! The timelines shown to clients, and the git points' capture (the review cards plan, §2.5 and
//! §4; [`kaava_ipc::FEATURE_TIMELINE`]).
//!
//! - **Shown:** a connection whose card shows a session's timeline gets each frame and git point
//!   stored for it from then on ([`Hub::publish`]); nothing is sent, read or armed for a timeline
//!   no one shows.
//! - **Git points between turn ends** ([`Hub::repo_changed`]): the repo watcher's status of a
//!   worktree changed, and a live session that keeps a timeline works in it: a point with `HEAD`,
//!   the branch and the dirty counts from that status (no git run), if they differ from the
//!   session's last point. At most one per [`Timing::point_gap`] per session; the last change of
//!   a busy spell is written at the gap's end (one wait at a time, [`points::Gate`]).
//! - **At a turn end** ([`Hub::turn_end`]): one point with the files changed since the session
//!   started and the commits since, from `diff-index --numstat` (twice: `git::diff_numstat`) and
//!   `rev-list --count` through `git.rs`, below normal priority, on a thread of its own, at most
//!   one round per worktree for a spell of turn ends. A turn end that leaves no tab of the
//!   worktree working (the spell's last) runs the round at once, for every turn end that waited:
//!   the quiet after a busy minute runs no git (the radar plan's X2). A turn end while another
//!   tab there still works waits for that, or for [`Timing::numstat_gap`] at most (a round per gap
//!   while some tab always works). A session with no start commit (`spawn_head`) gets no git run.
//!
//! No thread, wait or timer exists while nothing changes: a wait is started only by a change, and
//! ends at its gap.

use std::{
    collections::{BTreeSet, HashMap},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use kaava_ipc::{GitPoint, RepoState, ServerMsg, SessionId, TimelineEvent, TimelineKind};

use super::{
    capture::Trigger,
    points::{self, Gate, Offer},
    store::FrameRow,
};
use crate::{backlog::Backlog, git::NumStat, state::Store};

/// A live session that keeps a timeline, as the hub needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tab {
    pub id: SessionId,
    /// Its rows' key.
    pub key: String,
    /// Its worktree's root (none outside a repository).
    pub root: Option<PathBuf>,
    /// It works now (its turn under way). A worktree none of whose tabs works gets its waiting
    /// turn-end round at once, not at the gap's end.
    pub working: bool,
}

/// What the hub asks of the supervisor (the session manager; tests' own).
pub trait Host: Send + Sync {
    /// The live sessions that keep a timeline now. Never called on the state thread.
    fn tabs(&self) -> Vec<Tab>;
    /// The commit session `key` was spawned at (Phase 1, Task 12), a full object id.
    fn spawn_head(&self, key: &str) -> Option<String>;
    fn store(&self) -> Option<Arc<Store>>;
}

/// The git reads a turn end's point makes (the real ones: [`RealGit`]).
pub trait GitRead: Send + Sync {
    /// `HEAD`, a full object id, and the branch, from the git folder's files (no spawn).
    fn head(&self, root: &Path) -> (Option<String>, Option<String>);
    /// `git::diff_numstat` against `base`.
    fn numstat(&self, root: &Path, base: &str) -> Option<Vec<NumStat>>;
    /// `git::log_count` since `base`.
    fn commits(&self, root: &Path, base: &str) -> Option<u32>;
}

/// The reads through `git.rs` (read-only plumbing) and the git folder's files.
pub struct RealGit;

impl GitRead for RealGit {
    fn head(&self, root: &Path) -> (Option<String>, Option<String>) {
        crate::repo::GitFiles::find(root).map_or((None, None), |g| (g.head(), g.branch()))
    }
    fn numstat(&self, root: &Path, base: &str) -> Option<Vec<NumStat>> {
        crate::git::diff_numstat(root, base)
    }
    fn commits(&self, root: &Path, base: &str) -> Option<u32> {
        crate::git::log_count(root, base)
    }
}

/// The gaps (§2.5's: a point per 30 s, a numstat round per 60 s).
#[derive(Debug, Clone, Copy)]
pub struct Timing {
    pub point_gap: Duration,
    pub numstat_gap: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self { point_gap: Duration::from_secs(30), numstat_gap: Duration::from_secs(60) }
    }
}

/// Counters (tests).
#[derive(Debug, Default)]
pub struct Stats {
    /// Points handed to the state thread.
    pub points: AtomicU64,
    /// Turn-end rounds of git reads run, per session.
    pub numstats: AtomicU64,
    /// Waits started (each one thread, to its gap's end).
    pub waits: AtomicU64,
}

/// What the session manager tells the hub.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Note {
    /// Session `id`'s turn ended (told under the `sessions` lock: the hub only starts a thread).
    TurnEnd(SessionId),
    /// A frame of session `id` was stored (told on the state thread).
    Frame(SessionId, FrameRow),
}

#[derive(Default)]
struct Inner {
    /// The connections showing each session's timeline.
    open: HashMap<SessionId, Vec<Arc<Backlog>>>,
    /// The latest status of each worktree, by its root in lower case.
    roots: HashMap<String, RepoState>,
    /// Each session's gate for points between turn ends.
    counts: HashMap<SessionId, Gate>,
    /// Each session's last point (one that says nothing new is not written).
    last: HashMap<SessionId, GitPoint>,
    /// Each worktree's gate for turn-end rounds, and the sessions waiting for the next.
    rounds: HashMap<String, (Gate, BTreeSet<SessionId>)>,
}

pub struct Hub {
    host: Weak<dyn Host>,
    git: Arc<dyn GitRead>,
    timing: Timing,
    epoch: Instant,
    inner: Mutex<Inner>,
    stats: Stats,
}

/// A root as a key: Windows paths compare without case.
fn root_key(root: &Path) -> String {
    root.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_lowercase()
}

fn short(head: Option<String>) -> Option<String> {
    head.map(|h| h.chars().take(7).collect())
}

/// The strip's kind of a frame taken for `trigger`.
pub fn kind_of(trigger: Trigger) -> TimelineKind {
    match trigger {
        Trigger::TurnEnd => TimelineKind::TurnEnd,
        Trigger::NeedsYou => TimelineKind::NeedsYou,
        Trigger::Prompt => TimelineKind::Prompt,
        Trigger::Working => TimelineKind::Frame,
        Trigger::Exit => TimelineKind::Exit,
    }
}

/// Whether two points say the same of the worktree's status (`HEAD`, the branch, the counts).
fn same_status(a: &GitPoint, b: &GitPoint) -> bool {
    a.head == b.head && a.branch == b.branch && a.dirty == b.dirty
}

impl Hub {
    pub fn new(host: Weak<dyn Host>, git: Arc<dyn GitRead>, timing: Timing) -> Self {
        Self { host, git, timing, epoch: Instant::now(), inner: Mutex::default(), stats: Stats::default() }
    }

    pub fn stats(&self) -> &Stats {
        &self.stats
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn now(&self) -> u64 {
        self.epoch.elapsed().as_millis() as u64
    }

    // ---- Shown ----

    /// `backlog` shows session `id`'s timeline.
    pub fn open(&self, backlog: &Arc<Backlog>, id: SessionId) {
        let mut inner = self.lock();
        let l = inner.open.entry(id).or_default();
        if !l.iter().any(|b| Arc::ptr_eq(b, backlog)) {
            l.push(Arc::clone(backlog));
        }
    }

    /// `backlog` no longer shows it.
    pub fn close(&self, backlog: &Arc<Backlog>, id: SessionId) {
        let mut inner = self.lock();
        if let Some(l) = inner.open.get_mut(&id) {
            l.retain(|b| !Arc::ptr_eq(b, backlog) && !b.is_finished());
            if l.is_empty() {
                inner.open.remove(&id);
            }
        }
    }

    /// `backlog`'s connection ended: it shows nothing.
    pub fn forget(&self, backlog: &Arc<Backlog>) {
        let mut inner = self.lock();
        inner.open.retain(|_, l| {
            l.retain(|b| !Arc::ptr_eq(b, backlog) && !b.is_finished());
            !l.is_empty()
        });
    }

    /// How many sessions' timelines are shown (tests).
    pub fn shown(&self) -> usize {
        self.lock().open.len()
    }

    /// `event` was stored for session `id`: to each connection that shows its timeline.
    pub fn publish(&self, id: SessionId, event: TimelineEvent) {
        let to: Vec<Arc<Backlog>> = {
            let mut inner = self.lock();
            let Some(l) = inner.open.get_mut(&id) else { return };
            l.retain(|b| !b.is_finished());
            l.clone()
        };
        for b in to {
            b.send(ServerMsg::TimelineEvent { session_id: id, event });
        }
    }

    /// What the session manager tells ([`Note`]).
    pub fn note(self: &Arc<Self>, note: Note) {
        match note {
            Note::TurnEnd(id) => self.turn_end(id),
            Note::Frame(id, row) => self.publish(id, TimelineEvent { at: row.at.max(0) as u64, kind: kind_of(row.trigger), reference: row.seq.max(0) as u64 }),
        }
    }

    // ---- Git points ----

    /// The repo watcher's status of the worktree at `root` changed (on its thread): a counts point
    /// for each live session there that keeps a timeline, gated (see the module docs).
    pub fn repo_changed(self: &Arc<Self>, root: &Path, state: &RepoState) {
        let key = root_key(root);
        self.lock().roots.insert(key.clone(), state.clone());
        let Some(host) = self.host.upgrade() else { return };
        let tabs: Vec<Tab> = host.tabs().into_iter().filter(|t| t.root.as_deref().map(root_key).as_deref() == Some(key.as_str())).collect();
        for tab in tabs {
            self.offer_counts(&host, tab, &key);
        }
    }

    fn counts_point(&self, inner: &Inner, key: &str) -> Option<GitPoint> {
        let s = inner.roots.get(key)?;
        Some(GitPoint { head: s.head.clone(), branch: s.branch.clone(), dirty: Some(s.dirty), ..GitPoint::default() })
    }

    fn offer_counts(self: &Arc<Self>, host: &Arc<dyn Host>, tab: Tab, key: &str) {
        let gap = self.timing.point_gap.as_millis() as u64;
        let now = self.now();
        let mut inner = self.lock();
        let Some(p) = self.counts_point(&inner, key) else { return };
        if inner.last.get(&tab.id).is_some_and(|l| same_status(l, &p)) {
            return;
        }
        match inner.counts.entry(tab.id).or_default().offer(now, gap) {
            Offer::Now => {
                inner.last.insert(tab.id, p.clone());
                drop(inner);
                self.write(host, &tab, p);
            }
            Offer::Later(at) => {
                drop(inner);
                let key = key.to_owned();
                self.after(Duration::from_millis(at.saturating_sub(now)), move |hub| {
                    let Some(host) = hub.host.upgrade() else { return };
                    let mut inner = hub.lock();
                    let now = hub.now();
                    if !inner.counts.get_mut(&tab.id).is_some_and(|g| g.fire(now)) {
                        return;
                    }
                    // The latest status: the last change of the spell.
                    let Some(p) = hub.counts_point(&inner, &key) else { return };
                    if inner.last.get(&tab.id).is_some_and(|l| same_status(l, &p)) {
                        return;
                    }
                    inner.last.insert(tab.id, p.clone());
                    drop(inner);
                    hub.write(&host, &tab, p);
                });
            }
            Offer::Joined => {}
        }
    }

    /// Session `id`'s turn ended (under the `sessions` lock): its round of git reads, on a thread
    /// of its own (see the module docs).
    pub fn turn_end(self: &Arc<Self>, id: SessionId) {
        self.after(Duration::ZERO, move |hub| hub.round_for(id));
    }

    fn round_for(self: &Arc<Self>, id: SessionId) {
        let Some(host) = self.host.upgrade() else { return };
        let all = host.tabs();
        let Some(tab) = all.iter().find(|t| t.id == id).cloned() else { return };
        let Some(root) = tab.root.clone() else { return };
        let key = root_key(&root);
        let here = |t: &Tab| t.root.as_deref().map(root_key).as_deref() == Some(key.as_str());
        // No agent of this worktree works now (each one's turn has ended): nothing more is coming,
        // so the round waiting for its gap goes now, not at the gap's end in the quiet that follows
        // (the radar plan's X2: an idle minute runs no git).
        let quiet = !all.iter().any(|t| here(t) && t.working);
        let gap = self.timing.numstat_gap.as_millis() as u64;
        let now = self.now();
        // The spell's turn ends share one round: while another tab of the worktree works, a turn
        // end waits (to the gap's end at most); the one that leaves none working runs the round for
        // all that waited, at once. No round at the spell's first turn end and another at its last.
        enum Then {
            Go(BTreeSet<SessionId>),
            Wait(u64),
            Joined,
        }
        let then = {
            let mut inner = self.lock();
            let (gate, waiting) = inner.rounds.entry(key.clone()).or_default();
            waiting.insert(id);
            if quiet {
                gate.go(now);
                Then::Go(std::mem::take(waiting))
            } else {
                match gate.hold(now, gap) {
                    Offer::Later(at) => Then::Wait(at),
                    Offer::Now | Offer::Joined => Then::Joined,
                }
            }
        };
        match then {
            Then::Go(ids) => {
                let tabs: Vec<Tab> = all.into_iter().filter(|t| ids.contains(&t.id) && here(t)).collect();
                self.round(&host, &tabs);
            }
            Then::Wait(at) => {
                std::thread::sleep(Duration::from_millis(at.saturating_sub(now)));
                let ids = {
                    let mut inner = self.lock();
                    let now = self.now();
                    let Some((gate, waiting)) = inner.rounds.get_mut(&key) else { return };
                    // A round that went early (the spell's last turn end) carried this wait; a
                    // later wait keeps its own gap.
                    if !gate.fire_due(now, gap) {
                        return;
                    }
                    std::mem::take(waiting)
                };
                let tabs: Vec<Tab> = host.tabs().into_iter().filter(|t| ids.contains(&t.id) && here(t)).collect();
                self.round(&host, &tabs);
            }
            Then::Joined => {}
        }
    }

    /// One turn-end point per tab: the files and commits since its start, below normal priority.
    /// The tabs of one worktree that started at one commit (the agents of a busy minute, started
    /// together) share its reads: one numstat and one count per worktree and start, not per tab
    /// (V1: three git spawns a tab, each turn end, were most of the turn ends' cost).
    fn round(self: &Arc<Self>, host: &Arc<dyn Host>, tabs: &[Tab]) {
        let _low = crate::session::BelowNormal::enter();
        type Read = (Option<Vec<NumStat>>, Option<u32>);
        let mut heads: HashMap<String, (Option<String>, Option<String>)> = HashMap::new();
        let mut reads: HashMap<(String, String), Read> = HashMap::new();
        for tab in tabs {
            let Some(root) = tab.root.as_deref() else { continue };
            self.stats.numstats.fetch_add(1, Ordering::Relaxed);
            let rk = root_key(root);
            let (head, branch) = heads.entry(rk.clone()).or_insert_with(|| self.git.head(root)).clone();
            let dirty = self.lock().roots.get(&rk).map(|s| s.dirty);
            let mut p = GitPoint { head: short(head), branch, dirty, ..GitPoint::default() };
            if let Some(base) = host.spawn_head(&tab.key) {
                let (stats, commits) = reads.entry((rk, base.clone())).or_insert_with(|| (self.git.numstat(root, &base), self.git.commits(root, &base))).clone();
                if let Some(stats) = stats {
                    let (files, more) = points::files_of(stats);
                    (p.files, p.more) = (Some(files), more);
                }
                p.commits = commits;
            }
            {
                let mut inner = self.lock();
                if inner.last.get(&tab.id) == Some(&p) {
                    continue;
                }
                inner.last.insert(tab.id, p.clone());
            }
            self.write(host, tab, p);
        }
    }

    /// Hands `p` to the state thread for session `tab`; once stored, it goes to the connections
    /// that show its timeline (`commit` when its `HEAD` differs from the point before's).
    fn write(self: &Arc<Self>, host: &Arc<dyn Host>, tab: &Tab, p: GitPoint) {
        let Some(store) = host.store() else { return };
        self.stats.points.fetch_add(1, Ordering::Relaxed);
        let (id, key) = (tab.id, tab.key.clone());
        let me = Arc::downgrade(self);
        store.submit(move |db| {
            let stored = match points::store(db, &key, &p) {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("state.db: could not record a timeline git point: {e:#}");
                    return;
                }
            };
            let Some((seq, at)) = stored else { return };
            let before = if seq > 1 { points::load(db, &key, seq - 1).ok().flatten() } else { None };
            let kind = if before.is_some_and(|(_, b)| b.head != p.head) { TimelineKind::Commit } else { TimelineKind::Status };
            if let Some(hub) = me.upgrade() {
                hub.publish(id, TimelineEvent { at: at.max(0) as u64, kind, reference: seq as u64 });
            }
        });
    }

    /// Runs `f` on a thread of its own after `wait` (the only waits the hub makes: each started by
    /// a change, ended at its gap).
    fn after(self: &Arc<Self>, wait: Duration, f: impl FnOnce(&Arc<Hub>) + Send + 'static) {
        self.stats.waits.fetch_add(1, Ordering::Relaxed);
        let weak = Arc::downgrade(self);
        let _ = std::thread::Builder::new().name("kaava-timeline-git".into()).spawn(move || {
            if !wait.is_zero() {
                std::thread::sleep(wait);
            }
            if let Some(hub) = weak.upgrade() {
                f(&hub);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicU32;

    use kaava_ipc::Dirty;

    use super::*;
    use crate::state::records;

    const A: &str = "0b6f2c1e-8d1a-4c3e-9f00-1234567890ab";
    const B: &str = "f47ac10b-58cc-4372-a567-0e02b2c3d479";
    const BASE: &str = "9e6ccc40afb8c4db6689d563e9679e47f21c10cf";
    const HEAD: &str = "a1b2c3d4e5f60718293a4b5c6d7e8f9012345678";

    struct FakeHost {
        tabs: Mutex<Vec<Tab>>,
        heads: HashMap<String, String>,
        store: Arc<Store>,
    }

    impl Host for FakeHost {
        fn tabs(&self) -> Vec<Tab> {
            self.tabs.lock().unwrap().clone()
        }
        fn spawn_head(&self, key: &str) -> Option<String> {
            self.heads.get(key).cloned()
        }
        fn store(&self) -> Option<Arc<Store>> {
            Some(Arc::clone(&self.store))
        }
    }

    /// Counts its reads; a numstat of two files.
    #[derive(Default)]
    struct FakeGit {
        numstats: AtomicU32,
        commits: AtomicU32,
        heads: AtomicU32,
    }

    impl GitRead for FakeGit {
        fn head(&self, _: &Path) -> (Option<String>, Option<String>) {
            self.heads.fetch_add(1, Ordering::SeqCst);
            (Some(HEAD.into()), Some("main".into()))
        }
        fn numstat(&self, _: &Path, base: &str) -> Option<Vec<NumStat>> {
            assert_eq!(base, BASE, "the numstat ran against another base than the session's start");
            self.numstats.fetch_add(1, Ordering::SeqCst);
            Some(vec![NumStat { path: "src/small.ts".into(), added: Some(1), removed: Some(0), ..NumStat::default() }, NumStat { path: "src/big.ts".into(), added: Some(40), removed: Some(2), ..NumStat::default() }])
        }
        fn commits(&self, _: &Path, _: &str) -> Option<u32> {
            self.commits.fetch_add(1, Ordering::SeqCst);
            Some(2)
        }
    }

    struct World {
        hub: Arc<Hub>,
        host: Arc<FakeHost>,
        git: Arc<FakeGit>,
        _dir: tempfile::TempDir,
    }

    const ROOT: &str = r"C:\proj";

    /// Two live agent tabs, A and B, both in `C:\proj`; A started at [`BASE`] (B's start unknown).
    fn world(timing: Timing) -> World {
        world_with(timing, false)
    }

    /// The same; `b_started`: B's start is known too (A's commit: the two started together).
    fn world_with(timing: Timing, b_started: bool) -> World {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(dir.path()).unwrap());
        for u in [A, B] {
            store
                .exec(move |db| {
                    let s = records::NewSession { uuid: u.into(), run_id: "run".into(), program: kaava_ipc::Program::Claude, cwd: ROOT.into(), cols: 80, rows: 24, cmdline: "claude".into() };
                    records::session_spawned(db, &s)
                })
                .unwrap();
        }
        // Both counted as working (another turn under way): a turn end's round keeps its gap.
        let tabs = vec![Tab { id: 1, key: A.into(), root: Some(ROOT.into()), working: true }, Tab { id: 2, key: B.into(), root: Some(r"C:\PROJ\".into()), working: true }];
        let host = Arc::new(FakeHost { tabs: Mutex::new(tabs), heads: HashMap::from_iter([(A.to_owned(), BASE.to_owned())].into_iter().chain(b_started.then(|| (B.to_owned(), BASE.to_owned())))), store });
        let git = Arc::new(FakeGit::default());
        let dyn_host: Arc<dyn Host> = Arc::clone(&host) as Arc<dyn Host>;
        let hub = Arc::new(Hub::new(Arc::downgrade(&dyn_host), Arc::clone(&git) as Arc<dyn GitRead>, timing));
        World { hub, host, git, _dir: dir }
    }

    fn status(changed: u32, head: &str) -> RepoState {
        RepoState { root: ROOT.into(), head: Some(head.into()), branch: Some("main".into()), dirty: Dirty { changed, modified: changed, ..Dirty::default() }, ..RepoState::default() }
    }

    /// Session `uuid`'s stored points, once the state thread has written what it was handed.
    fn stored(w: &World, uuid: &str) -> Vec<GitPoint> {
        let u = uuid.to_owned();
        w.host.store.exec(move |db| Ok(points::list(db, &u)?.into_iter().map(|r| points::load(db, &u, r.seq).unwrap().unwrap().1).collect())).unwrap()
    }

    /// Waits (at most 10 s) until `done`.
    fn until(what: &str, mut done: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done() {
            assert!(Instant::now() < deadline, "not within 10 s: {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn quick() -> Timing {
        Timing { point_gap: Duration::from_millis(300), numstat_gap: Duration::from_millis(300) }
    }

    /// Between turn ends: a point per session at the first change, none for a status that says
    /// nothing new, and the changes of a busy spell carried by one point at the gap's end, with the
    /// last change's counts. No git read for any of them.
    #[test]
    fn a_busy_spell_of_changes_is_one_point_and_the_last_is_kept() {
        let w = world(quick());
        let root = Path::new(ROOT);
        w.hub.repo_changed(root, &status(1, "9e6ccc4"));
        until("the first point", || stored(&w, A).len() == 1 && stored(&w, B).len() == 1);
        for _ in 0..20 {
            w.hub.repo_changed(root, &status(1, "9e6ccc4"));
        }
        assert_eq!(w.hub.stats().waits.load(Ordering::SeqCst), 0, "a wait started for a status that said nothing new");
        for n in 2..=11 {
            w.hub.repo_changed(root, &status(n, "9e6ccc4"));
        }
        assert_eq!(stored(&w, A).len(), 1, "a change within the gap was written at once");
        assert_eq!(w.hub.stats().waits.load(Ordering::SeqCst), 2, "one wait per session for the whole spell");
        until("the spell's point", || stored(&w, A).len() == 2 && stored(&w, B).len() == 2);
        for u in [A, B] {
            let last = stored(&w, u).pop().unwrap();
            assert_eq!(last.dirty.unwrap().changed, 11, "the spell's last change was not the one kept");
            assert_eq!((last.files, last.commits), (None, None), "a point between turn ends claims files");
        }
        // Another worktree's change: nothing for these sessions.
        w.hub.repo_changed(Path::new(r"C:\other"), &status(99, "9e6ccc4"));
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(stored(&w, A).len(), 2);
        assert_eq!(w.git.numstats.load(Ordering::SeqCst) + w.git.commits.load(Ordering::SeqCst) + w.git.heads.load(Ordering::SeqCst), 0, "git was read between turn ends");
    }

    /// A turn end while another tab works: one round of reads at the gap's end, with the files (the most lines first) and the
    /// commits since the session's start; the turn ends within the gap share one round at its end;
    /// a session whose start is unknown gets no numstat.
    #[test]
    fn a_turn_end_reads_once_per_gap_per_worktree() {
        let w = world(quick());
        w.hub.repo_changed(Path::new(ROOT), &status(3, "a1b2c3d"));
        until("the counts points", || stored(&w, A).len() == 1);
        w.hub.turn_end(1);
        until("the turn end's point", || stored(&w, A).len() == 2);
        assert_eq!(w.git.numstats.load(Ordering::SeqCst), 1);
        let p = stored(&w, A).pop().unwrap();
        assert_eq!(p.head.as_deref(), Some("a1b2c3d"));
        assert_eq!(p.commits, Some(2));
        assert_eq!(p.dirty.unwrap().changed, 3, "the counts are the watcher's");
        assert_eq!(p.files.unwrap().iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["src/big.ts", "src/small.ts"]);
        // Within the gap: A again and B, one round at its end; B (no start known) runs no numstat.
        w.hub.turn_end(1);
        w.hub.turn_end(2);
        std::thread::sleep(Duration::from_millis(60));
        assert_eq!(w.hub.stats().numstats.load(Ordering::SeqCst), 1, "a round within the gap ran at once");
        until("the gap's round", || w.hub.stats().numstats.load(Ordering::SeqCst) == 3);
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(w.git.numstats.load(Ordering::SeqCst), 2, "a numstat for a session with no start");
        let b = stored(&w, B);
        assert_eq!(b.last().unwrap().files, None, "files for a session whose start is unknown");
        assert_eq!(stored(&w, A).len(), 2, "A's second turn end said nothing new and was written");
    }

    /// V1: the tabs of one worktree that started at one commit share a round's git reads: one
    /// numstat and one count for both, and each gets its point with the files.
    #[test]
    fn tabs_started_together_share_a_rounds_git_reads() {
        let w = world_with(quick(), true);
        w.hub.repo_changed(Path::new(ROOT), &status(3, "a1b2c3d"));
        until("the counts points", || stored(&w, A).len() == 1 && stored(&w, B).len() == 1);
        w.hub.turn_end(1);
        until("A's turn end", || w.hub.stats().numstats.load(Ordering::SeqCst) == 1);
        // Within the gap: both, one round at its end.
        w.hub.turn_end(1);
        w.hub.turn_end(2);
        until("the gap's round", || w.hub.stats().numstats.load(Ordering::SeqCst) == 3);
        until("B's point", || stored(&w, B).last().is_some_and(|p| p.files.is_some()));
        assert_eq!((w.git.numstats.load(Ordering::SeqCst), w.git.commits.load(Ordering::SeqCst), w.git.heads.load(Ordering::SeqCst)), (2, 2, 2), "one read of each per round, not per tab");
        let b = stored(&w, B).pop().unwrap();
        assert_eq!((b.commits, b.files.unwrap().len()), (Some(2), 2));
    }

    /// X2: the turn ends of a busy spell wait while another tab of the worktree still works; the
    /// last turn end (no tab working) runs the one waiting round at once, so the idle minute after
    /// it runs no git.
    #[test]
    fn the_last_turn_end_of_a_spell_runs_the_waiting_round_at_once() {
        let w = world_with(Timing { point_gap: Duration::from_millis(300), numstat_gap: Duration::from_secs(60) }, true);
        w.hub.repo_changed(Path::new(ROOT), &status(3, "a1b2c3d"));
        until("the counts points", || stored(&w, A).len() == 1 && stored(&w, B).len() == 1);
        w.host.tabs.lock().unwrap()[0].working = false;
        w.hub.turn_end(1);
        // A again while B works: it waits too.
        w.hub.turn_end(1);
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(w.hub.stats().numstats.load(Ordering::SeqCst), 0, "a round ran while a tab of the worktree worked");
        // B's turn ends: no tab works, the waiting round (A and B) goes now, not in a minute.
        w.host.tabs.lock().unwrap()[1].working = false;
        w.hub.turn_end(2);
        until("the spell's round, at once", || w.hub.stats().numstats.load(Ordering::SeqCst) == 2);
        until("B's point", || stored(&w, B).last().is_some_and(|p| p.files.is_some()));
        assert_eq!(w.git.numstats.load(Ordering::SeqCst), 1, "the two tabs started together share one read a round");
    }

    /// The review load's V1 (its spawn count doubled by an early round): four tabs of one
    /// worktree, started together, end their turns one after another, the last leaving none
    /// working. The spell is one round: one numstat and one count, not one at its first turn end
    /// and another at its last. A turn end after it (the next spell, within the gap) is one more.
    #[test]
    fn a_burst_of_turn_ends_is_one_round_of_git() {
        let w = world_with(Timing { point_gap: Duration::from_millis(300), numstat_gap: Duration::from_secs(60) }, true);
        {
            let mut tabs = w.host.tabs.lock().unwrap();
            for (id, key) in [(3, A), (4, B)] {
                tabs.push(Tab { id, key: key.into(), root: Some(ROOT.into()), working: true });
            }
        }
        let reads = |w: &World| (w.git.numstats.load(Ordering::SeqCst), w.git.commits.load(Ordering::SeqCst));
        for id in 1..=4u32 {
            w.host.tabs.lock().unwrap()[id as usize - 1].working = false;
            w.hub.turn_end(id);
            std::thread::sleep(Duration::from_millis(30));
        }
        until("the spell's round", || w.hub.stats().numstats.load(Ordering::SeqCst) == 4);
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(reads(&w), (1, 1), "a burst of turn ends ran more than one round of git");
        assert_eq!(w.hub.stats().numstats.load(Ordering::SeqCst), 4, "a tab's point in two rounds");
        // The next spell: tab 1 works and ends again with the others idle (quiet): one more round.
        w.hub.turn_end(1);
        until("the next spell's round", || w.hub.stats().numstats.load(Ordering::SeqCst) == 5);
        assert_eq!(reads(&w), (2, 2));
    }

    fn told(b: &Backlog) -> Vec<serde_json::Value> {
        b.take_control().iter().map(|t| serde_json::from_str::<serde_json::Value>(t).unwrap()).filter(|v| v["type"] == "timeline_event").collect()
    }

    /// A shown timeline gets each event stored for it (a frame, a point, a commit), and only its
    /// own; closed, or its connection gone, it gets none.
    #[test]
    fn a_shown_timeline_gets_its_events_and_a_closed_one_none() {
        let w = world(Timing { point_gap: Duration::ZERO, numstat_gap: Duration::ZERO });
        let b = Arc::new(Backlog::new(1 << 20, 1 << 19));
        w.hub.note(Note::Frame(1, FrameRow { seq: 4, at: 1000, trigger: Trigger::TurnEnd, cols: 80, rows: 24 }));
        assert!(told(&b).is_empty());
        w.hub.open(&b, 1);
        w.hub.open(&b, 1);
        w.hub.note(Note::Frame(1, FrameRow { seq: 5, at: 2000, trigger: Trigger::NeedsYou, cols: 80, rows: 24 }));
        w.hub.note(Note::Frame(2, FrameRow { seq: 1, at: 2000, trigger: Trigger::Prompt, cols: 80, rows: 24 }));
        assert_eq!(told(&b), [serde_json::json!({"type": "timeline_event", "session_id": 1, "event": {"at": 2000, "kind": "needs_you", "ref": 5}})], "opened twice, or another session's");
        w.hub.repo_changed(Path::new(ROOT), &status(1, "9e6ccc4"));
        until("the point's event", || stored(&w, A).len() == 1);
        let e = told(&b);
        assert_eq!((e.len(), e[0]["event"]["kind"].clone(), e[0]["event"]["ref"].clone()), (1, serde_json::json!("status"), serde_json::json!(1)));
        w.hub.repo_changed(Path::new(ROOT), &status(1, "a1b2c3d"));
        until("the commit's point", || stored(&w, A).len() == 2);
        assert_eq!(told(&b)[0]["event"]["kind"], "commit", "HEAD moved: a commit");
        w.hub.close(&b, 1);
        assert_eq!(w.hub.shown(), 0);
        w.hub.note(Note::Frame(1, FrameRow { seq: 6, at: 3000, trigger: Trigger::TurnEnd, cols: 80, rows: 24 }));
        assert!(told(&b).is_empty(), "a closed timeline was sent an event");
        w.hub.open(&b, 1);
        w.hub.open(&b, 2);
        w.hub.forget(&b);
        assert_eq!(w.hub.shown(), 0, "a gone connection still shows timelines");
    }

    /// Nothing told: no thread, no wait, no point, no read (V2).
    #[test]
    fn an_idle_hub_does_nothing() {
        let w = world(Timing::default());
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!((w.hub.stats().waits.load(Ordering::SeqCst), w.hub.stats().points.load(Ordering::SeqCst), w.hub.stats().numstats.load(Ordering::SeqCst)), (0, 0, 0));
        // A session outside every repository: a turn end starts its thread, which reads nothing.
        w.host.tabs.lock().unwrap()[0].root = None;
        w.hub.turn_end(1);
        until("the turn end's thread", || w.hub.stats().waits.load(Ordering::SeqCst) == 1);
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(w.git.heads.load(Ordering::SeqCst), 0, "a read for a session outside a repository");
    }
}
