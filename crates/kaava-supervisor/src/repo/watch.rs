//! The repo hub: one watch per worktree, shared by every folder in it, every tab and every client,
//! and the `repo` messages (the Spy and status bar plan, Task 10; repo safety §7):
//!
//! 1. **Where:** a folder's repository from one `rev-parse` (git.rs `Call::Where`), cached; a folder
//!    in none gets `repo: null` and no watch.
//! 2. **Watch:** [`FsWatcher`] watches of the worktree's tree ([`super::tree`]: its root's own
//!    entries, each top-level folder that can matter whole, its `.git` folder for a main
//!    checkout, `.claude` without Claude Code's worktrees in it), so build output, ignored
//!    top-level folders and nested worktrees are never even queued; past 64 top-level folders, one
//!    recursive watch of the root. For a linked worktree, one more on the common git folder. All
//!    through the root's [`Filter`] (the git folder's objects, a deeper `node_modules`… dropped
//!    before they wake anything). The ignored folders come from one `check-ignore --stdin` when
//!    the watch starts; a top-level folder made or renamed later is watched (or not) once the
//!    status its change runs has listed the root again.
//! 3. **When:** a change notice arms a debounce (400 ms after the last event, 1 s after the first at
//!    most, 100 ms for a state file: a conflict shows within a second); at most one status in
//!    flight per worktree, two in all, and 500 ms between two of one worktree's. In an edit storm
//!    (many worktrees changing at once) more than that, and more again while their statuses come
//!    back unchanged: each status is a process spawn, the watcher's main cost ([`Storm`]).
//! 4. **What:** one `status --porcelain=v2 --branch` (git.rs: `--no-optional-locks`, no
//!    housekeeping), the state files read directly (a merge, a rebase…), `FETCH_HEAD`'s time.
//!    A `repo` message goes to each folder's watchers only when something but the time changed.
//!    Its build and test facts come from the checks' book ([`RepoHub::use_checks`]: runs the tabs
//!    made, never one Kaava ran); a run seen sends the cached state again with them
//!    ([`RepoHub::checks_changed`], no git), and a change notice makes earlier runs stale.
//! 5. **The safety poll,** for a missed event: 60 s for the folder a client shows, 5 min for the
//!    others, none for a client that is minimized. It spawns nothing unless `HEAD`'s or the index's
//!    time moved since the last status.
//! 6. **Sharing:** a worktree's watch stops 30 s after its last watcher leaves.
//!
//! A watch, a status and a poll for a client that is minimized: none. Its changes are kept, and
//! caught up when it is shown again. Nothing here runs on a connection's thread: a `watch_repo`
//! of a folder already known is answered from the cache, and anything else is queued.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex, MutexGuard,
        atomic::{AtomicU64, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant, SystemTime},
};

use kaava_ipc::{MAX_WATCHED_REPOS, RepoState, ServerMsg};

use super::{
    Filter, Place, STATE, fetched_at, fold,
    fs_watch::{Classify, Counters, FsWatcher, GONE, OVERFLOW, OnChange, Options, WatchId},
    mtime, op, parse_status, unix_ms,
};
use crate::{
    agents::claude::worktree,
    git::{self, Call},
    session::Backlog,
};

/// How the hub runs git: git.rs, or a test's stand-in.
pub trait Git: Send + Sync {
    /// `call`'s output in `repo` (with `input` on its standard input), or `None`.
    fn output(&self, repo: &Path, call: &Call, input: &[u8]) -> Option<Vec<u8>>;
}

/// The real git, through git.rs.
pub struct RealGit;

impl Git for RealGit {
    fn output(&self, repo: &Path, call: &Call, input: &[u8]) -> Option<Vec<u8>> {
        git::output(repo, call, input)
    }
}

/// Told each status's worktree root, common git folder, start (Unix ms) and output (`None`: it
/// failed), outside the hub's lock: the collision radar's "clean" (its plan, CR2).
pub type StatusHook = Arc<dyn Fn(&Path, &Path, u64, Option<&str>) + Send + Sync>;

/// Told each changed path the root's filter keeps as the worktree's own (a [`super::WORKTREE`]
/// change: never one under `target\`, `node_modules\`, an ignored folder or the git folder), with its
/// worktree's root, on the watch's thread: the collision radar's disk changes (its plan, Task 3).
pub type PathHook = Arc<dyn Fn(&Path, &str) + Send + Sync>;

/// Told each worktree's status that differs from its last (what its watchers are sent), with its
/// root, outside the hub's lock, on the status's thread: the timeline's git points (the review
/// cards plan, §2.5).
pub type ChangeHook = Arc<dyn Fn(&Path, &RepoState) + Send + Sync>;

/// Whether Kaava's status leaves Claude Code's worktrees out for the repository at a root: the user
/// said no to the `.gitignore` line (`session.rs`'s `worktrees_unignored`).
pub type Hides = Arc<dyn Fn(&Path) -> bool + Send + Sync>;

/// Told the common git folder of each `worktrees\` change a watch sees (a linked worktree made,
/// removed, locked, or moved to another `HEAD`: [`super::worktrees_entry`]), on the watch's thread:
/// the binders' worktree lists (their plan, §2.3). Such a change alone runs no status.
pub type WorktreesHook = Arc<dyn Fn(&Path) + Send + Sync>;

/// The hub's clock (see the module docs); tests shorten it.
#[derive(Debug, Clone)]
pub struct Timing {
    pub debounce: Duration,
    /// After a state file's event (a conflict, an operation begun or ended).
    pub state_debounce: Duration,
    /// After the first event of a burst at most, however long it goes on.
    pub max_wait: Duration,
    /// Between the starts of two statuses of one worktree.
    pub min_gap: Duration,
    pub poll_shown: Duration,
    pub poll_other: Duration,
    pub linger: Duration,
    pub max_in_flight: usize,
    /// An edit storm (see [`Storm`]): more than `storm_triggers` status triggers across the app
    /// within `storm_window` begins one; `storm_calm` with no trigger anywhere ends it.
    pub storm_window: Duration,
    pub storm_triggers: usize,
    pub storm_calm: Duration,
    /// In a storm, between two statuses of the shown folder's worktree; another busy worktree's
    /// gap is this times the number of busy worktrees not shown, so the storm's statuses stay
    /// near one every `storm_gap` app-wide on top of the shown one's.
    pub storm_gap: Duration,
    /// In a storm, a worktree's gap doubles with each status that came back the same as the one
    /// before, up to this many times its storm gap; a status that changed something, the storm's
    /// end, or the worktree becoming the shown one brings it back to 1.
    pub storm_backoff: u32,
    /// The shown folder's worktree backs off at most this many times (2: a change in the tab in
    /// view shows within about 4 s in a storm, not 8): the one being looked at stays fresher.
    pub storm_backoff_shown: u32,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            debounce: Duration::from_millis(400),
            state_debounce: Duration::from_millis(100),
            max_wait: Duration::from_millis(1000),
            min_gap: Duration::from_millis(500),
            poll_shown: Duration::from_secs(60),
            poll_other: Duration::from_secs(300),
            linger: Duration::from_secs(30),
            max_in_flight: 2,
            storm_window: Duration::from_secs(2),
            storm_triggers: 4,
            storm_calm: Duration::from_secs(2),
            storm_gap: Duration::from_secs(2),
            storm_backoff: 4,
            storm_backoff_shown: 2,
        }
    }
}

/// An edit storm. Each status costs the supervisor a git spawn, and on this PC that is almost all
/// of B3's watcher CPU: `CreateProcess` alone takes about 16 M cycles of the parent's kernel time
/// (3-5 ms), and about 1 spawn in 50 takes 1.2 G cycles (250 ms) instead, for git and for
/// `hostname.exe` alike (the system's process-creation path, not git's). So while many worktrees
/// change at once their statuses are spaced out: the shown folder's worktree one every
/// `storm_gap` (2 s), each other busy one every `storm_gap` × the number of them, and each gap
/// doubles, up to `storm_backoff` (4) times, while a worktree's statuses come back unchanged (an
/// agent rewriting the same files): one that changed something, the storm's end, or the worktree
/// becoming the shown one resets it. A storm is app-wide: more than `storm_triggers` (4) status
/// triggers within `storm_window` (2 s), counted across worktrees. One worktree changing as fast
/// as it can stays under it (its statuses are at most 2 a second), and so does an agent's
/// edit-commit cycle in one worktree (B4's): its freshness is untouched. A state file's change (a
/// conflict) is never held by a storm. It ends after `storm_calm` (2 s) with no trigger anywhere.
#[derive(Debug, Default)]
struct Storm {
    /// When each recent status trigger came (a worktree's change notice with no status already
    /// pending), across worktrees.
    triggers: std::collections::VecDeque<Instant>,
    on: bool,
}

/// What the hub did, for tests and the harness (B2, B3).
#[derive(Debug, Default)]
pub struct Stats {
    /// `status` runs.
    pub statuses: AtomicU64,
    /// `rev-parse` runs (a folder's place).
    pub resolves: AtomicU64,
    /// `check-ignore` runs (a watch started).
    pub ignores: AtomicU64,
    /// Safety polls looked at, and those that spawned nothing.
    pub polls: AtomicU64,
    pub polls_skipped: AtomicU64,
    /// `repo` messages sent.
    pub sent: AtomicU64,
    /// The most git runs in flight at once.
    pub peak_in_flight: AtomicU64,
    /// Watches started and stopped.
    pub started: AtomicU64,
    pub stopped: AtomicU64,
    /// Edit storms begun.
    pub storms: AtomicU64,
    /// Prompt statuses asked for and taken ([`RepoHub::prompt`]).
    pub prompts: AtomicU64,
    /// Times the hub's thread woke and looked at what is due.
    pub steps: AtomicU64,
    /// Times a worktree's tree was listed again (a folder of it came or went).
    pub rescans: AtomicU64,
}

/// Repositories watched for clients (see the module docs). Dropping it stops its thread and every
/// watch.
pub struct RepoHub {
    core: Arc<Core>,
    fs: Arc<FsWatcher>,
}

struct Core {
    hub: Mutex<Hub>,
    cv: Condvar,
    git: Arc<dyn Git>,
    hides: Hides,
    timing: Timing,
    stats: Stats,
    on_status: Mutex<Option<StatusHook>>,
    on_path: std::sync::OnceLock<PathHook>,
    on_change: std::sync::OnceLock<ChangeHook>,
    on_worktrees: std::sync::OnceLock<WorktreesHook>,
    /// The build and test runs seen (the Spy plan, Task 11).
    checks: std::sync::OnceLock<Arc<crate::checks::book::Book>>,
}

#[derive(Default)]
struct Hub {
    stop: bool,
    thread: Option<JoinHandle<()>>,
    /// By backlog (its address).
    conns: HashMap<usize, Conn>,
    /// By folder, folded ([`fold`]).
    folders: HashMap<String, Folder>,
    /// By worktree root, folded.
    wts: HashMap<String, Wt>,
    in_flight: usize,
    storm: Storm,
    /// Each status the step started, as it decided it: tests judge the storm's spacing by the
    /// hub's own decisions, which a loaded machine cannot stretch.
    #[cfg(test)]
    started: Vec<Started>,
}

/// A status the step started (tests).
#[cfg(test)]
#[derive(Debug, Clone)]
struct Started {
    /// Its worktree, folded.
    key: String,
    /// The step's time.
    at: Instant,
    /// The least time it was held after the worktree's last status began: `min_gap`, or the
    /// storm's gap with its backoff.
    gap: Duration,
    /// The quiet it waited for after the last change notice: the debounce, or a state file's.
    quiet: Duration,
    /// A storm was on.
    storm: bool,
    /// The last change notice it took.
    last_notice: Instant,
}

struct Conn {
    backlog: Arc<Backlog>,
    /// Folders, as the client spells them.
    paths: Vec<String>,
    /// The folder shown, folded.
    shown: Option<String>,
    minimized: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Folder {
    /// Its place is being asked (`true`: the `rev-parse` runs).
    Resolving(bool),
    /// In no repository.
    Outside,
    /// In the worktree with this key.
    In(String),
}

struct Wt {
    place: Place,
    /// Its watch runs (and so its filter is known).
    started: bool,
    /// Its watches but the root's tree: the common git folder's, or the root's one recursive watch.
    watches: Vec<WatchId>,
    /// The root's tree ([`super::tree`]): each watch by its path relative to the root, with the
    /// filter they share; empty when the root has one recursive watch.
    tree: Vec<(String, WatchId)>,
    root_filter: Option<Filter>,
    /// A folder of the tree may have come or gone: list them again before the next status.
    rescan: bool,
    /// The tree's watches whose folder went away (GONE), by path.
    dead: Vec<String>,
    /// The last status: `None` before the first, `Some(None)` when it failed.
    result: Option<Option<RepoState>>,
    /// Events not yet taken by a status.
    pending: Option<Pending>,
    /// A git run for it is in flight (its start, or a status).
    busy: bool,
    last_run: Option<Instant>,
    /// `HEAD`'s and the index's times, as of the last status.
    times: (Option<SystemTime>, Option<SystemTime>),
    /// The last status or safety poll.
    last_check: Instant,
    /// No one watches it since then.
    idle_since: Option<Instant>,
    /// Its last status trigger (a change notice with no status pending).
    last_trigger: Option<Instant>,
    /// Its statuses in a row that came back the same as the one before (the storm's backoff).
    unchanged: u32,
    /// It was the shown folder's worktree at the last step.
    was_shown: bool,
}

#[derive(Debug, Clone, Copy)]
struct Pending {
    first: Instant,
    last: Instant,
    /// A state file changed: the short debounce.
    fast: bool,
    /// Asked for ([`RepoHub::prompt`]): the gap between statuses is `min_gap`, as outside a storm.
    prompt: bool,
}

enum Job {
    Resolve { key: String, path: String },
    Start { key: String, place: Place },
    /// `rescan`: list the root's tree again first.
    Status { key: String, place: Place, rescan: bool },
}

/// A tree watch's buffer: a folder's own entries are few; a top-level folder's whole tree takes
/// a few hundred records a pace before it overflows (and an overflow runs a status, as it should);
/// the git folder keeps the default (a checkout writes many objects at once).
const CONTAINER_BUFFER: usize = 8 * 1024;
const FOLDER_BUFFER: usize = 32 * 1024;

impl RepoHub {
    /// With the real git and the default clock.
    pub fn new(hides: Hides) -> Self {
        Self::with(Arc::new(RealGit), hides, Timing::default())
    }

    pub fn with(git: Arc<dyn Git>, hides: Hides, timing: Timing) -> Self {
        let core = Arc::new(Core { hub: Mutex::default(), cv: Condvar::new(), git, hides, timing, stats: Stats::default(), on_status: Mutex::default(), on_path: std::sync::OnceLock::new(), on_change: std::sync::OnceLock::new(), on_worktrees: std::sync::OnceLock::new(), checks: std::sync::OnceLock::new() });
        Self { core, fs: Arc::new(FsWatcher::named("fs-watch-repo")) }
    }

    pub fn stats(&self) -> &Stats {
        &self.core.stats
    }

    /// From now on, `hook` is told each status's output ([`StatusHook`]).
    pub fn on_status(&self, hook: StatusHook) {
        *self.core.on_status.lock().unwrap_or_else(|e| e.into_inner()) = Some(hook);
    }

    /// From now on, `hook` is told each changed path of the worktrees' own files ([`PathHook`]).
    /// Set once (a second hook is ignored), before the first watch starts.
    pub fn on_path(&self, hook: PathHook) {
        let _ = self.core.on_path.set(hook);
    }

    /// From now on, `hook` is told each worktree's changed status ([`ChangeHook`]). Set once (a
    /// second hook is ignored).
    pub fn on_change(&self, hook: ChangeHook) {
        let _ = self.core.on_change.set(hook);
    }

    /// From now on, `hook` is told each `worktrees\` change's common git folder
    /// ([`WorktreesHook`]). Set once (a second hook is ignored), before the first watch starts.
    pub fn on_worktrees(&self, hook: WorktreesHook) {
        let _ = self.core.on_worktrees.set(hook);
    }

    /// From now on, each state's build and test facts come from `book`, and each worktree change
    /// notice is told to it (its runs before go stale). Set once (a second book is ignored).
    pub fn use_checks(&self, book: Arc<crate::checks::book::Book>) {
        let _ = self.core.checks.set(book);
    }

    /// The runs seen in the worktree at `root` changed: its cached state is sent again with them,
    /// if they differ (no git run).
    pub fn checks_changed(&self, root: &Path) {
        let Some(book) = self.core.checks.get() else { return };
        let key = fold(root);
        let mut h = self.core.lock();
        let Some(w) = h.wts.get_mut(&key) else { return };
        let Some(Some(state)) = w.result.as_mut() else { return };
        let checks = book.checks(&w.place.root);
        if state.checks == checks {
            return;
        }
        state.checks = checks;
        let state = Some(state.clone());
        self.core.send(&mut h, &key, &state);
    }

    /// The file watcher's own counters (events seen, kept, wakes, overflows).
    pub fn counters(&self) -> &Counters {
        self.fs.counters()
    }

    /// Worktrees watched now (or lingering).
    pub fn worktrees(&self) -> usize {
        self.core.lock().wts.len()
    }

    /// Watches folder `path` for the connection of `backlog` (`watch_repo`). An error for a path
    /// that is not an absolute folder path, or past [`MAX_WATCHED_REPOS`].
    pub fn watch(&self, backlog: &Arc<Backlog>, path: &str) -> Result<(), String> {
        if path.is_empty() || path.len() > 4096 || !Path::new(path).is_absolute() {
            return Err(format!("not an absolute folder: {path:?}"));
        }
        let key = fold(Path::new(path));
        let mut h = self.core.lock();
        let conn = h.conns.entry(addr(backlog)).or_insert_with(|| Conn { backlog: Arc::clone(backlog), paths: Vec::new(), shown: None, minimized: false });
        if !conn.paths.iter().any(|p| p == path) {
            if conn.paths.len() >= MAX_WATCHED_REPOS {
                return Err(format!("watching {MAX_WATCHED_REPOS} folders already"));
            }
            conn.paths.push(path.to_owned());
        }
        // At once, from what is known: never a git run here.
        let known = match h.folders.get(&key).cloned() {
            Some(Folder::Outside) => Some(None),
            Some(Folder::In(wt)) => h.wts.get(&wt).and_then(|w| w.result.clone()),
            Some(Folder::Resolving(_)) => None,
            None => {
                h.folders.insert(key, Folder::Resolving(false));
                None
            }
        };
        if let Some(state) = known {
            self.core.stats.sent.fetch_add(1, Ordering::Relaxed);
            backlog.send(ServerMsg::Repo { path: path.to_owned(), repo: state.map(Box::new) });
        }
        self.ensure_thread(&mut h);
        self.core.cv.notify_all();
        Ok(())
    }

    /// Stops watching `path` for that connection (`unwatch_repo`).
    pub fn unwatch(&self, backlog: &Arc<Backlog>, path: &str) {
        let mut h = self.core.lock();
        if let Some(c) = h.conns.get_mut(&addr(backlog)) {
            c.paths.retain(|p| p != path);
        }
        forget_unwatched_folders(&mut h);
        self.core.cv.notify_all();
    }

    /// What the connection shows (`repo_view`).
    pub fn view(&self, backlog: &Arc<Backlog>, shown: Option<&str>, minimized: bool) {
        let mut h = self.core.lock();
        let conn = h.conns.entry(addr(backlog)).or_insert_with(|| Conn { backlog: Arc::clone(backlog), paths: Vec::new(), shown: None, minimized: false });
        conn.shown = shown.map(|s| fold(Path::new(s)));
        conn.minimized = minimized;
        self.core.cv.notify_all();
    }

    /// The connection is gone: every watch of its ends.
    pub fn forget(&self, backlog: &Arc<Backlog>) {
        let mut h = self.core.lock();
        h.conns.remove(&addr(backlog));
        forget_unwatched_folders(&mut h);
        self.core.cv.notify_all();
    }

    /// Something wrote `path` (the Spy saw an `Edit` or `Write` there): a change notice for the
    /// worktree it is in, if one is watched.
    pub fn touched(&self, path: &Path) {
        let p = fold(path);
        let mut h = self.core.lock();
        let hit = h.wts.iter().filter(|(k, _)| p == **k || p.starts_with(&format!("{k}\\"))).max_by_key(|(k, _)| k.len()).map(|(k, _)| k.clone());
        if let Some(k) = hit {
            note(&mut h, &k, super::WORKTREE, self.core.timing.min_gap);
            self.core.cv.notify_all();
        }
    }

    /// The collision radar needs a fresh status of the worktree at `root` (a collided file changed
    /// with no edit call to explain it: perhaps clean again, X3): its next status is spaced as
    /// outside a storm (the debounce, `min_gap` after the last), once. A worktree not watched, or
    /// with nothing changed since its last status, is left alone.
    pub fn prompt(&self, root: &Path) {
        let key = fold(root);
        let mut h = self.core.lock();
        let Some(w) = h.wts.get_mut(&key) else { return };
        let Some(p) = w.pending.as_mut() else { return };
        p.prompt = true;
        self.core.stats.prompts.fetch_add(1, Ordering::Relaxed);
        self.core.cv.notify_all();
    }

    fn ensure_thread(&self, h: &mut Hub) {
        if h.thread.is_some() || h.stop {
            return;
        }
        let (core, fs) = (Arc::clone(&self.core), Arc::clone(&self.fs));
        h.thread = std::thread::Builder::new().name("repo-hub".into()).spawn(move || run(&core, &fs)).ok();
    }
}

impl Drop for RepoHub {
    fn drop(&mut self) {
        let thread = {
            let mut h = self.core.lock();
            h.stop = true;
            h.thread.take()
        };
        self.core.cv.notify_all();
        if let Some(t) = thread {
            // Bounded, as every wait here: the hub's thread only ever waits on its condvar.
            super::fs_watch::join_within(t, Duration::from_secs(5));
        }
        let ids: Vec<WatchId> = self.core.lock().wts.values_mut().flat_map(Wt::take_watches).collect();
        for id in ids {
            self.fs.remove(id);
        }
    }
}

fn addr(b: &Arc<Backlog>) -> usize {
    Arc::as_ptr(b) as usize
}

/// Drops the folders no connection watches that hold no worktree's place (a worktree's own stay
/// until it stops: a client coming back within its linger finds them).
fn forget_unwatched_folders(h: &mut Hub) {
    let watched: std::collections::HashSet<String> = h.conns.values().flat_map(|c| c.paths.iter().map(|p| fold(Path::new(p)))).collect();
    h.folders.retain(|k, f| watched.contains(k) || matches!(f, Folder::In(_) | Folder::Resolving(true)));
}

/// A change notice for worktree `key`. It is a status trigger (for the storm) when it comes at
/// least `every` after the worktree's last one, whether or not a status is pending: a storm's held
/// statuses must not hide that the changes go on. One worktree is then at most one trigger per
/// `every` (the gap between its statuses), never a storm alone.
fn note(h: &mut Hub, key: &str, bits: u32, every: Duration) {
    if let Some(w) = h.wts.get_mut(key) {
        let now = Instant::now();
        if w.last_trigger.is_none_or(|at| now.saturating_duration_since(at) >= every) {
            w.last_trigger = Some(now);
            h.storm.triggers.push_back(now);
        }
        let p = w.pending.get_or_insert(Pending { first: now, last: now, fast: false, prompt: false });
        p.last = now;
        p.fast |= bits & (STATE | OVERFLOW | GONE) != 0;
    }
}

impl Core {
    fn lock(&self) -> MutexGuard<'_, Hub> {
        self.hub.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The connections watching worktree `key`, each with its paths in it: who to tell.
    fn send(&self, h: &mut Hub, key: &str, state: &Option<RepoState>) {
        h.conns.retain(|_, c| !c.backlog.is_finished());
        for c in h.conns.values() {
            for p in &c.paths {
                if h.folders.get(&fold(Path::new(p))).is_some_and(|f| *f == Folder::In(key.to_owned())) {
                    self.stats.sent.fetch_add(1, Ordering::Relaxed);
                    c.backlog.send(ServerMsg::Repo { path: p.clone(), repo: state.clone().map(Box::new) });
                }
            }
        }
    }

    /// The connections watching folder `key` (a folder, not a worktree): who to tell its place.
    fn send_folder(&self, h: &Hub, key: &str, state: &Option<RepoState>) {
        for c in h.conns.values() {
            for p in c.paths.iter().filter(|p| fold(Path::new(p)) == key) {
                self.stats.sent.fetch_add(1, Ordering::Relaxed);
                c.backlog.send(ServerMsg::Repo { path: p.clone(), repo: state.clone().map(Box::new) });
            }
        }
    }

    /// Per worktree: watched by anyone, by a client that is not minimized (active), and shown by
    /// one.
    fn audience(h: &Hub) -> HashMap<String, (bool, bool)> {
        let mut out: HashMap<String, (bool, bool)> = HashMap::new();
        for c in h.conns.values() {
            for p in &c.paths {
                let k = fold(Path::new(p));
                if let Some(Folder::In(wt)) = h.folders.get(&k) {
                    let e = out.entry(wt.clone()).or_default();
                    e.0 |= !c.minimized;
                    e.1 |= !c.minimized && c.shown.as_deref() == Some(k.as_str());
                }
            }
        }
        out
    }

    /// Starts what is due (within the in-flight cap) and stops what lingered long enough, its
    /// watches put in `stale` for the caller to remove. Returns when it next has something to do,
    /// if ever.
    fn step(self: &Arc<Self>, h: &mut Hub, fs: &Arc<FsWatcher>, now: Instant, stale: &mut Vec<WatchId>) -> Option<Instant> {
        let t = &self.timing;
        let mut next: Option<Instant> = None;
        let mut soon = |at: Instant| next = Some(next.map_or(at, |n: Instant| n.min(at)));

        // Folders to place.
        let resolve: Vec<String> = h.folders.iter().filter(|(_, f)| **f == Folder::Resolving(false)).map(|(k, _)| k.clone()).collect();
        for key in resolve {
            if h.in_flight >= t.max_in_flight {
                break;
            }
            let Some(path) = h.conns.values().flat_map(|c| c.paths.iter()).find(|p| fold(Path::new(p)) == key).cloned() else {
                h.folders.remove(&key);
                continue;
            };
            h.folders.insert(key.clone(), Folder::Resolving(true));
            self.spawn(h, fs, Job::Resolve { key, path });
        }

        let audience = Self::audience(h);
        // The storm: begun by many triggers in a window, ended by a calm with none.
        let triggers = &mut h.storm.triggers;
        while triggers.front().is_some_and(|&at| now.saturating_duration_since(at) > t.storm_window.max(t.storm_calm)) {
            triggers.pop_front();
        }
        let in_window = triggers.iter().filter(|&&at| now.saturating_duration_since(at) < t.storm_window).count();
        let last = triggers.back().copied();
        let was = h.storm.on;
        if !h.storm.on && in_window > t.storm_triggers {
            h.storm.on = true;
            self.stats.storms.fetch_add(1, Ordering::Relaxed);
        } else if h.storm.on && last.is_none_or(|at| now.saturating_duration_since(at) >= t.storm_calm) {
            h.storm.on = false;
        }
        if h.storm.on != was {
            // Each storm's backoff starts from its own statuses.
            h.wts.values_mut().for_each(|w| w.unchanged = 0);
        }
        if h.storm.on {
            soon(last.map_or(now, |at| at + t.storm_calm)); // to end it on time
        }
        let storm = h.storm.on;
        // Busy worktrees not shown: those that triggered within the window.
        let busy_others = h
            .wts
            .iter()
            .filter(|(k, w)| !audience.get(*k).is_some_and(|a| a.1) && w.last_trigger.is_some_and(|at| now.saturating_duration_since(at) <= t.storm_window))
            .count()
            .max(1) as u32;
        let keys: Vec<String> = h.wts.keys().cloned().collect();
        let mut gone = Vec::new();
        for key in keys {
            let (active, shown) = audience.get(&key).copied().unwrap_or((false, false));
            let watched = audience.contains_key(&key);
            let room = h.in_flight < t.max_in_flight;
            let w = h.wts.get_mut(&key).expect("listed");
            if !watched {
                let since = *w.idle_since.get_or_insert(now);
                if now >= since + t.linger && !w.busy {
                    gone.push(key);
                } else {
                    soon(since + t.linger);
                }
                continue;
            }
            w.idle_since = None;
            if shown && !w.was_shown {
                w.unchanged = 0; // shown now: its storm gap as short as it goes
            }
            w.was_shown = shown;
            if !active || w.busy {
                continue; // minimized: nothing runs, its changes wait
            }
            if !w.started {
                if room {
                    // Its first status runs in the same slot, at once: no debounce to wait for.
                    w.pending = None;
                    w.busy = true;
                    let place = w.place.clone();
                    self.spawn(h, fs, Job::Start { key, place });
                }
                continue; // else a run ending wakes this again
            }
            if let Some(p) = w.pending {
                let wait = if p.fast { t.state_debounce } else { t.debounce };
                let quiet = p.last + wait;
                let mut due = quiet.min(p.first + t.max_wait);
                // A storm spaces statuses out, never a conflict's (a state file's change), and
                // further while they come back unchanged.
                let cap = if shown { t.storm_backoff_shown } else { t.storm_backoff };
                let backoff = 2u32.saturating_pow(w.unchanged).clamp(1, cap.max(1));
                let gap = match (storm && !p.fast && !p.prompt, shown) {
                    (false, _) => t.min_gap,
                    (true, true) => t.storm_gap * backoff,
                    (true, false) => t.storm_gap * busy_others * backoff,
                };
                if let Some(last) = w.last_run {
                    due = due.max(last + gap);
                }
                if now < due {
                    soon(due);
                    continue;
                }
                if !room {
                    continue; // a run ending wakes this again
                }
                w.pending = None;
                w.busy = true;
                let place = w.place.clone();
                let rescan = std::mem::take(&mut w.rescan);
                #[cfg(test)]
                h.started.push(Started { key: key.clone(), at: now, gap, quiet: wait, storm, last_notice: p.last });
                self.spawn(h, fs, Job::Status { key, place, rescan });
                continue;
            }
            // The safety poll: a file time read, a spawn only if it moved.
            let every = if shown { t.poll_shown } else { t.poll_other };
            let due = w.last_check + every;
            if now < due {
                soon(due);
                continue;
            }
            self.stats.polls.fetch_add(1, Ordering::Relaxed);
            w.last_check = now;
            if times(&w.place) == w.times {
                self.stats.polls_skipped.fetch_add(1, Ordering::Relaxed);
                soon(now + every);
            } else {
                w.pending = Some(Pending { first: now, last: now, fast: true, prompt: false });
                soon(now);
            }
        }
        for key in gone {
            if let Some(mut w) = h.wts.remove(&key) {
                // Removed by the caller once the hub is unlocked: a watch thread may be waiting
                // for the hub in a callback, and a remove waits for that thread.
                stale.extend(w.take_watches());
                self.stats.stopped.fetch_add(1, Ordering::Relaxed);
            }
            h.folders.retain(|_, f| *f != Folder::In(key.clone()));
        }
        next
    }

    fn spawn(self: &Arc<Self>, h: &mut Hub, fs: &Arc<FsWatcher>, job: Job) {
        h.in_flight += 1;
        self.stats.peak_in_flight.fetch_max(h.in_flight as u64, Ordering::Relaxed);
        let (core, fs) = (Arc::clone(self), Arc::clone(fs));
        let spawned = std::thread::Builder::new().name("repo-git".into()).spawn(move || core.run_job(&fs, job));
        if spawned.is_err() {
            h.in_flight -= 1; // tried again at the next step
        }
    }

    fn run_job(self: &Arc<Self>, fs: &Arc<FsWatcher>, job: Job) {
        match job {
            Job::Resolve { key, path } => {
                self.stats.resolves.fetch_add(1, Ordering::Relaxed);
                let place = self.git.output(Path::new(&path), &Call::Where, &[]).and_then(|o| Place::parse(&String::from_utf8_lossy(&o)));
                let mut h = self.lock();
                h.in_flight -= 1;
                match place {
                    None => {
                        h.folders.insert(key.clone(), Folder::Outside);
                        self.send_folder(&h, &key, &None);
                    }
                    Some(place) => {
                        let wt = fold(&place.root);
                        h.folders.insert(key.clone(), Folder::In(wt.clone()));
                        let w = h.wts.entry(wt).or_insert_with(|| Wt::new(place));
                        if let Some(state) = w.result.clone() {
                            self.send_folder(&h, &key, &state);
                        }
                    }
                }
                drop(h);
                self.cv.notify_all();
            }
            Job::Start { key, place } => {
                let (root_filter, common) = self.filters(&place);
                let mut ids = Vec::new();
                let mut tree = Vec::new();
                match super::tree(&root_filter, |rel| list_dirs(&place.root.join(rel))) {
                    Some(specs) => {
                        for (rel, recursive) in specs {
                            if let Ok(id) = self.add_tree_watch(fs, &key, &place.root, &rel, recursive, &root_filter) {
                                tree.push((rel, id));
                            }
                        }
                    }
                    None => {
                        let (core, k, f) = (Arc::clone(self), key.clone(), root_filter.clone());
                        let (seen, root) = (Arc::clone(self), place.root.clone());
                        let classify: Classify = Box::new(move |rel: &str| seen.kept(&root, &f, rel, f.classify(rel)));
                        if let Ok(id) = fs.add(&place.root, classify, Box::new(move |bits| core.event(&k, None, bits))) {
                            ids.push(id);
                        }
                    }
                }
                if let Some((dir, filter)) = common {
                    let (core, k, seen) = (Arc::clone(self), key.clone(), Arc::clone(self));
                    let classify: Classify = Box::new(move |rel: &str| {
                        seen.heard(&filter, rel);
                        filter.classify(rel)
                    });
                    if let Ok(id) = fs.add(&dir, classify, Box::new(move |bits| core.event(&k, None, bits))) {
                        ids.push(id);
                    }
                }
                self.stats.started.fetch_add(1, Ordering::Relaxed);
                let kept = {
                    let mut h = self.lock();
                    if let Some(w) = h.wts.get_mut(&key) {
                        w.watches = std::mem::take(&mut ids);
                        w.root_filter = (!tree.is_empty()).then_some(root_filter);
                        w.tree = std::mem::take(&mut tree);
                        w.started = true;
                        true
                    } else {
                        h.in_flight -= 1; // stopped meanwhile
                        false
                    }
                };
                if !kept {
                    for id in ids.into_iter().chain(tree.into_iter().map(|(_, id)| id)) {
                        fs.remove(id);
                    }
                    self.cv.notify_all();
                    return;
                }
                // Its first status, at once (in the same slot).
                self.status(&key, &place);
            }
            Job::Status { key, place, rescan } => {
                if rescan {
                    self.rescan(fs, &key, &place);
                }
                self.status(&key, &place);
            }
        }
    }

    /// A root watch's event at `rel` (relative to `root`) classified as `bits`: a worktree file's
    /// change is told to the path hook, and a `worktrees\` change to the worktrees hook
    /// ([`Self::heard`]). `bits`, as they were.
    fn kept(&self, root: &Path, filter: &Filter, rel: &str, bits: u32) -> u32 {
        if bits & super::WORKTREE != 0
            && let Some(h) = self.on_path.get()
        {
            h(root, rel);
        }
        self.heard(filter, rel);
        bits
    }

    /// An event at `rel` of a watch with `filter`: a `worktrees\` change of the common git folder
    /// it sees is told to the worktrees hook (the binders plan, §2.3), its bits untouched.
    fn heard(&self, filter: &Filter, rel: &str) {
        if let Some(h) = self.on_worktrees.get()
            && let Some(common) = filter.worktrees_change(rel)
        {
            h(common);
        }
    }

    /// The root's filter, and the common git folder's watch for a worktree whose own is elsewhere
    /// (a linked worktree).
    fn filters(&self, place: &Place) -> (Filter, Option<(PathBuf, Filter)>) {
        let ignored_top = self.ignored_top(&place.root);
        let git_inside = place.git_dir_in(&place.root);
        // The common git folder's `worktrees\`, where this watch sees it (the binders plan, §2.3).
        let sees = |base: &Path| place.common_in(base).map(|at| (at, place.common.clone()));
        let root = Filter { git_inside: git_inside.clone(), ignored_top, worktrees: sees(&place.root), ..Default::default() };
        let common = git_inside.is_none().then(|| match place.git_dir_in(&place.common) {
            Some(own) => (place.common.clone(), Filter { git_only: true, common_own: Some(own), worktrees: sees(&place.common), ..Default::default() }),
            None => (place.git_dir.clone(), Filter { git_only: true, common_own: Some(String::new()), worktrees: sees(&place.git_dir), ..Default::default() }),
        });
        (root, common)
    }

    /// One watch of the root's tree: `rel` (relative to `root`), its events classified as the
    /// root's would be.
    fn add_tree_watch(self: &Arc<Self>, fs: &Arc<FsWatcher>, key: &str, root: &Path, rel: &str, recursive: bool, filter: &Filter) -> std::io::Result<WatchId> {
        let (f, prefix, seen, top) = (filter.clone(), rel.to_owned(), Arc::clone(self), root.to_path_buf());
        let classify: Classify = Box::new(move |p: &str| {
            if prefix.is_empty() {
                seen.kept(&top, &f, p, f.classify(p))
            } else {
                let full = format!("{prefix}\\{p}");
                let bits = f.classify(&full);
                seen.kept(&top, &f, &full, bits)
            }
        });
        let (core, k, path) = (Arc::clone(self), key.to_owned(), rel.to_owned());
        let on_change: OnChange = Box::new(move |bits| core.event(&k, Some((&path, !recursive)), bits));
        let buffer = match (recursive, filter.git_inside.as_deref().is_some_and(|g| rel.eq_ignore_ascii_case(g))) {
            (false, _) => CONTAINER_BUFFER,
            (true, false) => FOLDER_BUFFER,
            (true, true) => super::fs_watch::BUFFER,
        };
        fs.add_with(&root.join(rel), Options { recursive, buffer: Some(buffer), ..Options::default() }, classify, on_change)
    }

    /// Lists the root's tree again (a folder of it came or went): watches the folders that are new
    /// and the ones whose watch died, and stops those whose folder is gone. Before the status, so
    /// what changed in a new folder before its watch began is in that status, and what changes
    /// after is seen.
    fn rescan(self: &Arc<Self>, fs: &Arc<FsWatcher>, key: &str, place: &Place) {
        let (filter, have, dead) = {
            let mut h = self.lock();
            let Some(w) = h.wts.get_mut(key) else { return };
            let Some(f) = w.root_filter.clone() else { return };
            (f, w.tree.clone(), std::mem::take(&mut w.dead))
        };
        self.stats.rescans.fetch_add(1, Ordering::Relaxed);
        // A listing that fails now (or has grown past the most): what is watched stays.
        let Some(want) = super::tree(&filter, |rel| list_dirs(&place.root.join(rel))) else { return };
        let is_dead = |rel: &str| dead.iter().any(|d| d.eq_ignore_ascii_case(rel));
        let wanted = |rel: &str| want.iter().any(|(r, _)| r.eq_ignore_ascii_case(rel));
        let stop: Vec<(String, WatchId)> = have.iter().filter(|(r, _)| !wanted(r) || is_dead(r)).cloned().collect();
        let mut added = Vec::new();
        for (rel, recursive) in want.iter().filter(|(r, _)| is_dead(r) || !have.iter().any(|(h, _)| h.eq_ignore_ascii_case(r))) {
            if let Ok(id) = self.add_tree_watch(fs, key, &place.root, rel, *recursive, &filter) {
                added.push((rel.clone(), id));
            }
        }
        for (_, id) in &stop {
            fs.remove(*id);
        }
        let mut h = self.lock();
        match h.wts.get_mut(key) {
            Some(w) => {
                w.tree.retain(|(_, id)| !stop.iter().any(|(_, s)| s == id));
                w.tree.extend(added);
            }
            None => {
                drop(h);
                for (_, id) in added {
                    fs.remove(id);
                }
            }
        }
    }

    /// The worktree's top-level folders its repository ignores (one `check-ignore`), lower case.
    fn ignored_top(&self, root: &Path) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(root) else { return Vec::new() };
        let dirs: Vec<String> = entries
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| !n.eq_ignore_ascii_case(".git"))
            .take(256)
            .collect();
        if dirs.is_empty() {
            return Vec::new();
        }
        let input: Vec<u8> = dirs.iter().flat_map(|d| d.bytes().chain([0])).collect();
        self.stats.ignores.fetch_add(1, Ordering::Relaxed);
        let Some(out) = self.git.output(root, &Call::CheckIgnore, &input) else { return Vec::new() };
        String::from_utf8_lossy(&out).split('\0').map(|s| s.trim_end_matches('/').to_lowercase()).filter(|s| !s.is_empty() && !s.contains('/')).collect()
    }

    /// One status of worktree `key` (its slot taken), and who to tell.
    fn status(self: &Arc<Self>, key: &str, place: &Place) {
        let started = Instant::now();
        let began = unix_ms(SystemTime::now());
        let before = times(place);
        self.stats.statuses.fetch_add(1, Ordering::Relaxed);
        let out = self.git.output(&place.root, &Call::Status, &[]);
        let hook = self.on_status.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some(hook) = hook {
            hook(&place.root, &place.common, began, out.as_deref().map(String::from_utf8_lossy).as_deref());
        }
        let hides = (self.hides)(&place.root);
        let state = out.map(|o| {
            let s = parse_status(&String::from_utf8_lossy(&o), |p| hides && worktree::hides(&place.root, p));
            RepoState {
                root: place.root.to_string_lossy().into_owned(),
                branch: s.branch,
                head: s.oid.map(|o| o.chars().take(7).collect()),
                upstream: s.upstream,
                ahead: s.ahead,
                behind: s.behind,
                fetched_at: fetched_at(&place.git_dir, &place.common),
                dirty: s.dirty,
                op: op(&place.git_dir),
                checks: self.checks.get().map(|b| b.checks(&place.root)).unwrap_or_default(),
                checked_at: unix_ms(SystemTime::now()),
            }
        });
        let mut h = self.lock();
        h.in_flight -= 1;
        let changed = match h.wts.get_mut(key) {
            Some(w) => {
                w.busy = false;
                w.last_run = Some(started);
                w.last_check = Instant::now();
                w.times = before;
                let same = matches!((&w.result, &state), (Some(Some(a)), Some(b)) if same_but_time(a, b)) || matches!((&w.result, &state), (Some(None), None));
                w.unchanged = if same { w.unchanged.saturating_add(1) } else { 0 };
                w.result = Some(state.clone());
                !same
            }
            None => false, // stopped meanwhile
        };
        if changed {
            self.send(&mut h, key, &state);
        }
        drop(h);
        self.cv.notify_all();
        if let (true, Some(s), Some(hook)) = (changed, &state, self.on_change.get()) {
            hook(&place.root, s);
        }
    }

    /// A change notice from a watch of worktree `key` (on the watch thread). `tree`: the watch is
    /// one of the root's tree, at this path, and holds folders the others watch (not recursive).
    fn event(&self, key: &str, tree: Option<(&str, bool)>, bits: u32) {
        // A worktree file changed: the runs that ended before are stale (the status this notice
        // runs sends it).
        if bits & (super::WORKTREE | OVERFLOW) != 0
            && let Some(book) = self.checks.get()
        {
            book.changed(key, unix_ms(SystemTime::now()));
        }
        let mut h = self.lock();
        if let (Some((path, container)), Some(w)) = (tree, h.wts.get_mut(key)) {
            if bits & GONE != 0 {
                w.dead.push(path.to_owned());
            }
            w.rescan |= container || bits & GONE != 0;
        }
        note(&mut h, key, bits, self.timing.min_gap);
        drop(h);
        self.cv.notify_all();
    }
}

/// The same state, its time aside.
fn same_but_time(a: &RepoState, b: &RepoState) -> bool {
    RepoState { checked_at: 0, ..a.clone() } == RepoState { checked_at: 0, ..b.clone() }
}

/// `HEAD`'s and the index's write times in the worktree's own git folder.
fn times(place: &Place) -> (Option<SystemTime>, Option<SystemTime>) {
    (mtime(&place.git_dir.join("HEAD")), mtime(&place.git_dir.join("index")))
}

impl Wt {
    fn new(place: Place) -> Self {
        Self {
            place,
            started: false,
            watches: Vec::new(),
            tree: Vec::new(),
            root_filter: None,
            rescan: false,
            dead: Vec::new(),
            result: None,
            pending: None,
            busy: false,
            last_run: None,
            times: (None, None),
            last_check: Instant::now(),
            idle_since: None,
            last_trigger: None,
            unchanged: 0,
            was_shown: false,
        }
    }

    /// Every watch of it, taken (to remove once the hub is unlocked).
    fn take_watches(&mut self) -> Vec<WatchId> {
        let mut ids = std::mem::take(&mut self.watches);
        ids.extend(std::mem::take(&mut self.tree).into_iter().map(|(_, id)| id));
        ids
    }
}

/// The folders in `dir` (not the links to one: Windows' recursive watch never follows them
/// either), at most one more than [`super::TREE_MAX`]; `None` if it cannot be listed.
fn list_dirs(dir: &Path) -> Option<Vec<String>> {
    let entries = std::fs::read_dir(dir).ok()?;
    Some(
        entries
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .filter_map(|e| e.file_name().into_string().ok())
            .take(super::TREE_MAX + 1)
            .collect(),
    )
}

fn run(core: &Arc<Core>, fs: &Arc<FsWatcher>) {
    let mut h = core.lock();
    let mut stale = Vec::new();
    loop {
        if h.stop {
            return;
        }
        let now = Instant::now();
        core.stats.steps.fetch_add(1, Ordering::Relaxed);
        let next = core.step(&mut h, fs, now, &mut stale);
        if !stale.is_empty() {
            drop(h);
            for id in stale.drain(..) {
                fs.remove(id);
            }
            h = core.lock();
            continue;
        }
        h = match next {
            Some(at) => core.cv.wait_timeout(h, at.saturating_duration_since(now).max(Duration::from_millis(1))).map(|r| r.0).unwrap_or_else(|e| e.into_inner().0),
            None => core.cv.wait(h).unwrap_or_else(|e| e.into_inner()),
        };
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use serde_json::Value;

    use super::*;

    /// A stand-in git: each folder's place and each root's status text, as the test sets them; every
    /// call counted, `delay` long, with the most at once.
    #[derive(Default)]
    struct FakeGit {
        places: Mutex<HashMap<String, String>>,
        statuses: Mutex<HashMap<String, String>>,
        calls: Mutex<Vec<String>>,
        /// Each status's worktree (folded) and when it ran.
        statuses_at: Mutex<Vec<(String, Instant)>>,
        delay: Mutex<Duration>,
        running: AtomicUsize,
        peak: AtomicUsize,
    }

    impl Git for FakeGit {
        fn output(&self, repo: &Path, call: &Call, _input: &[u8]) -> Option<Vec<u8>> {
            let n = self.running.fetch_add(1, Ordering::SeqCst) + 1;
            self.peak.fetch_max(n, Ordering::SeqCst);
            let delay = *self.delay.lock().unwrap();
            std::thread::sleep(delay);
            self.running.fetch_sub(1, Ordering::SeqCst);
            let name = match call {
                Call::Where => "where",
                Call::CheckIgnore => "check-ignore",
                Call::Status => "status",
                _ => "other",
            };
            self.calls.lock().unwrap().push(name.to_owned());
            let k = fold(repo);
            if matches!(call, Call::Status) {
                self.statuses_at.lock().unwrap().push((k.clone(), Instant::now()));
            }
            match call {
                Call::Where => self.places.lock().unwrap().get(&k).map(|s| s.clone().into_bytes()),
                Call::CheckIgnore => Some(Vec::new()),
                Call::Status => self.statuses.lock().unwrap().get(&k).map(|s| s.clone().into_bytes()),
                _ => None,
            }
        }
    }

    impl FakeGit {
        fn count(&self, name: &str) -> usize {
            self.calls.lock().unwrap().iter().filter(|c| *c == name).count()
        }

        /// When the statuses of the worktree at `root` ran.
        fn statuses_of(&self, root: &Path) -> Vec<Instant> {
            let k = fold(root);
            self.statuses_at.lock().unwrap().iter().filter(|(r, _)| *r == k).map(|(_, at)| *at).collect()
        }
    }

    /// A scratch worktree with a `.git` folder holding `HEAD` and `index` (the poll's file times),
    /// and its place and a clean status in `git`.
    fn repo(git: &FakeGit) -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        let g = d.path().join(".git");
        std::fs::create_dir_all(g.join("refs").join("heads")).unwrap();
        std::fs::write(g.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        std::fs::write(g.join("index"), "i").unwrap();
        std::fs::create_dir(d.path().join("src")).unwrap();
        let root = d.path().to_string_lossy().replace('\\', "/");
        git.places.lock().unwrap().insert(fold(d.path()), format!("{root}\n{root}/.git\n{root}/.git\n"));
        set_status(git, d.path(), 0);
        d
    }

    /// Its status: `n` modified files.
    fn set_status(git: &FakeGit, root: &Path, n: usize) {
        let mut s = String::from("# branch.oid 9e6ccc40afb8c4db6689d563e9679e47f21c10cf\n# branch.head main\n");
        for i in 0..n {
            s.push_str(&format!("1 .M N... 100644 100644 100644 a b f{i}.rs\n"));
        }
        git.statuses.lock().unwrap().insert(fold(root), s);
    }

    fn fast() -> Timing {
        Timing {
            debounce: Duration::from_millis(60),
            state_debounce: Duration::from_millis(20),
            max_wait: Duration::from_millis(300),
            min_gap: Duration::from_millis(100),
            poll_shown: Duration::from_millis(300),
            poll_other: Duration::from_millis(600),
            linger: Duration::from_millis(300),
            max_in_flight: 2,
            storm_window: Duration::from_millis(500),
            storm_triggers: 4,
            storm_calm: Duration::from_millis(500),
            storm_gap: Duration::from_millis(300),
            storm_backoff: 4,
            // As the others' in the older tests; the shown one's own cap has its own test.
            storm_backoff_shown: 4,
        }
    }

    /// Writes a file in each of `roots` every `every` for `total`; returns how many.
    fn edit(roots: &[&Path], every: Duration, total: Duration) -> usize {
        let (end, mut n) = (Instant::now() + total, 0);
        while Instant::now() < end {
            for r in roots {
                std::fs::write(r.join("src").join("storm.rs"), format!("// {n}\n")).unwrap();
                n += 1;
            }
            std::thread::sleep(every);
        }
        n
    }

    /// Many worktrees changing at once: a storm, and their statuses spaced out (B3's CPU). Without
    /// the cap each edit here would run a status (min_gap 100 ms): about 100 in 3 s.
    #[test]
    fn an_edit_storm_spaces_statuses_out() {
        let git = Arc::new(FakeGit::default());
        let rs: Vec<_> = (0..5).map(|_| repo(&git)).collect();
        let h = hub(&git, fast());
        let b = backlog();
        for r in &rs {
            h.watch(&b, &path_of(r)).unwrap();
        }
        until("five first statuses", || (git.count("status") == 5).then_some(()));
        let before = git.count("status");
        let roots: Vec<&Path> = rs.iter().map(|r| r.path()).collect();
        let edits = edit(&roots, Duration::from_millis(150), Duration::from_secs(3));
        let ran = git.count("status") - before;
        assert!(h.stats().storms.load(Ordering::SeqCst) >= 1, "no storm with {edits} edits in 3 s");
        // In the storm each worktree gets one every 300 ms x 5 busy = 1.5 s: about 2 or 3 each.
        assert!(ran <= 30, "{ran} statuses for {edits} edits in 3 s: the storm cap held nothing");
        // Calm again: the storm ends, and a single change is fresh as before: its status held by
        // the debounce and `min_gap` only, as the hub decided it (a loaded machine delays the
        // change's notice and the status's start, never the hub's decision).
        until("the storm to end", || (!h.core.lock().storm.on).then_some(()));
        std::thread::sleep(Duration::from_millis(200));
        let held = started_of(&h, rs[0].path()).len();
        std::fs::write(rs[0].path().join("src").join("calm.rs"), "x").unwrap();
        let s = until("a status after the calm", || started_of(&h, rs[0].path()).get(held).cloned());
        assert!(!s.storm && s.gap == fast().min_gap && s.quiet == fast().debounce, "a calm change was held as in a storm: {s:?}");
    }

    /// A conflict is never held by a storm: `MERGE_HEAD` shows within a second while five
    /// worktrees storm.
    #[test]
    fn a_conflict_is_never_held_by_a_storm() {
        let git = Arc::new(FakeGit::default());
        let rs: Vec<_> = (0..5).map(|_| repo(&git)).collect();
        let h = hub(&git, Timing { storm_gap: Duration::from_secs(2), ..fast() });
        let b = backlog();
        for r in &rs {
            h.watch(&b, &path_of(r)).unwrap();
        }
        until("five first statuses", || (git.count("status") == 5).then_some(()));
        repos(&b);
        let roots: Vec<&Path> = rs.iter().map(|r| r.path()).collect();
        edit(&roots, Duration::from_millis(100), Duration::from_millis(800));
        assert!(h.core.lock().storm.on, "no storm: this test has no teeth");
        let stormer = std::thread::spawn({
            let roots: Vec<PathBuf> = roots.iter().map(|r| r.to_path_buf()).collect();
            move || {
                let refs: Vec<&Path> = roots.iter().map(PathBuf::as_path).collect();
                edit(&refs, Duration::from_millis(100), Duration::from_millis(1500));
            }
        });
        std::fs::write(rs[2].path().join(".git").join("MERGE_HEAD"), "9e6ccc40afb8c4db6689d563e9679e47f21c10cf\n").unwrap();
        let at = Instant::now();
        let p = path_of(&rs[2]);
        until("the merge", || repos(&b).into_iter().find(|m| m["path"] == p.as_str() && m["repo"]["op"] == "merge"));
        assert!(at.elapsed() < Duration::from_secs(1), "the conflict waited {:?} in the storm", at.elapsed());
        stormer.join().unwrap();
    }

    /// The radar's prompt (X3: a collided file changed with no edit call to explain it): in a
    /// storm, that worktree's next status is spaced as outside one (the debounce, `min_gap`), once;
    /// the one after is the storm's again. A prompt with no change pending asks for nothing.
    #[test]
    fn a_prompt_spaces_the_next_status_as_outside_a_storm() {
        let git = Arc::new(FakeGit::default());
        let rs: Vec<_> = (0..5).map(|_| repo(&git)).collect();
        let h = hub(&git, Timing { storm_gap: Duration::from_secs(2), ..fast() });
        let b = backlog();
        for r in &rs {
            h.watch(&b, &path_of(r)).unwrap();
        }
        until("five first statuses", || (git.count("status") == 5).then_some(()));
        h.prompt(rs[2].path());
        assert_eq!(h.stats().prompts.load(Ordering::SeqCst), 0, "nothing pending: no prompt");
        let stormer = std::thread::spawn({
            let roots: Vec<PathBuf> = rs.iter().map(|r| r.path().to_path_buf()).collect();
            move || {
                let refs: Vec<&Path> = roots.iter().map(PathBuf::as_path).collect();
                edit(&refs, Duration::from_millis(100), Duration::from_millis(3000));
            }
        });
        until("a storm", || h.core.lock().storm.on.then_some(()));
        // rs[2]'s change pending, its next status held by the storm (2 s x 4 busy others), then
        // the prompt.
        std::fs::write(rs[2].path().join("src").join("gone.rs"), "x").unwrap();
        until("rs[2]'s change pending", || h.core.lock().wts.get(&fold(rs[2].path())).and_then(|w| w.pending).map(|_| ()));
        let n = started_of(&h, rs[2].path()).len();
        h.prompt(rs[2].path());
        assert_eq!(h.stats().prompts.load(Ordering::SeqCst), 1);
        let s = until("the prompted status", || started_of(&h, rs[2].path()).get(n).cloned());
        assert!(s.storm && s.gap == fast().min_gap, "a prompted status was held as in a storm: {s:?}");
        let s = until("the status after it", || started_of(&h, rs[2].path()).get(n + 1).cloned());
        assert!(!s.storm || s.gap > fast().min_gap, "the prompt held for more than one status: {s:?}");
        stormer.join().unwrap();
    }

    /// One worktree changing as fast as an agent can (and B4's edit-commit cycle) is no storm:
    /// each change still gets its status at once. Judged by the hub's own decisions: every status
    /// held by the debounce and `min_gap` only (never a storm's gap), and the last change heard
    /// has its status. (Counting statuses against the edits made judged the machine: a loaded one
    /// hears two edits 200 ms apart late, as one change.)
    #[test]
    fn one_busy_worktree_is_no_storm() {
        let git = Arc::new(FakeGit::default());
        let r = repo(&git);
        let h = hub(&git, fast());
        let heard = Arc::new(Mutex::new(Vec::<Instant>::new()));
        h.on_path({
            let heard = Arc::clone(&heard);
            Arc::new(move |_: &Path, _: &str| heard.lock().unwrap().push(Instant::now()))
        });
        let b = backlog();
        h.watch(&b, &path_of(&r)).unwrap();
        first_repo(&b);
        let held = started_of(&h, r.path()).len();
        heard.lock().unwrap().clear();
        let edits = edit(&[r.path()], Duration::from_millis(200), Duration::from_secs(2));
        let last = until("the edits heard", || heard.lock().unwrap().last().copied());
        until("a status after the last change heard", || started_of(&h, r.path()).last().is_some_and(|s| s.last_notice >= last).then_some(()));
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(h.stats().storms.load(Ordering::SeqCst), 0, "a storm from one worktree");
        let ran = started_of(&h, r.path()).split_off(held);
        assert!(!ran.is_empty());
        let t = fast();
        assert!(ran.iter().all(|s| !s.storm && s.gap == t.min_gap && s.quiet == t.debounce), "{} edits: one worktree was held back: {ran:?}", edits);
    }

    /// Edits every root in `roots` every 100 ms on a thread of its own until the flag is set.
    fn edit_in_background(roots: &[&Path]) -> (Arc<std::sync::atomic::AtomicBool>, std::thread::JoinHandle<()>) {
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let roots: Vec<PathBuf> = roots.iter().map(|r| r.to_path_buf()).collect();
        let s = Arc::clone(&stop);
        let t = std::thread::spawn(move || {
            let refs: Vec<&Path> = roots.iter().map(PathBuf::as_path).collect();
            // Bounded: 20 s at most, whatever the test does.
            let end = Instant::now() + Duration::from_secs(20);
            while !s.load(Ordering::SeqCst) && Instant::now() < end {
                edit(&refs, Duration::from_millis(100), Duration::from_millis(100));
            }
        });
        (stop, t)
    }

    /// B3's cost: each status is a git spawn, and in a storm whose statuses all come back the same
    /// (agents rewriting the same files) each worktree's gap doubles, up to 4 times. Five worktrees
    /// for 4 s, the first shown, storm gap 200 ms: without the backoff the shown one runs about 20
    /// statuses (one every 200 ms) and each other about 5 (800 ms), 40 in all; with it about 7 and
    /// 3, about 19. The shown one is still refreshed, and every other one at least once.
    #[test]
    fn unchanged_statuses_in_a_storm_back_off() {
        let git = Arc::new(FakeGit::default());
        let rs: Vec<_> = (0..5).map(|_| repo(&git)).collect();
        let h = hub(&git, Timing { storm_gap: Duration::from_millis(200), ..fast() });
        let b = backlog();
        for r in &rs {
            h.watch(&b, &path_of(r)).unwrap();
        }
        h.view(&b, Some(path_of(&rs[0]).as_str()), false);
        until("five first statuses", || (git.count("status") == 5).then_some(()));
        let before: Vec<usize> = rs.iter().map(|r| git.statuses_of(r.path()).len()).collect();
        let roots: Vec<&Path> = rs.iter().map(|r| r.path()).collect();
        edit(&roots, Duration::from_millis(100), Duration::from_secs(4));
        assert!(h.stats().storms.load(Ordering::SeqCst) >= 1, "no storm: this test has no teeth");
        let ran: Vec<usize> = rs.iter().zip(&before).map(|(r, b)| git.statuses_of(r.path()).len() - b).collect();
        let total: usize = ran.iter().sum();
        assert!(total <= 28, "{total} statuses in 4 s of a storm that changed nothing ({ran:?}): no backoff");
        assert!(ran[0] >= 3, "the shown worktree was refreshed {} times in 4 s of a storm", ran[0]);
        assert!(ran[1..].iter().all(|&n| n >= 1), "a busy worktree got no status in 4 s: {ran:?}");
    }

    /// A status that changed something brings the shown worktree's storm gap back to its least, at
    /// once: the one after it is held by the storm gap (400 ms), not the backed-off 1.6 s. Judged
    /// by the hub's decision for it (a loaded machine stretches the time between two statuses,
    /// never the gap the hub held the second to).
    #[test]
    fn a_changed_status_ends_the_backoff() {
        const GAP: Duration = Duration::from_millis(400);
        let git = Arc::new(FakeGit::default());
        let rs: Vec<_> = (0..5).map(|_| repo(&git)).collect();
        let h = hub(&git, Timing { storm_gap: GAP, ..fast() });
        let b = backlog();
        for r in &rs {
            h.watch(&b, &path_of(r)).unwrap();
        }
        let shown = rs[0].path();
        h.view(&b, Some(path_of(&rs[0]).as_str()), false);
        until("five first statuses", || (git.count("status") == 5).then_some(()));
        let roots: Vec<&Path> = rs.iter().map(|r| r.path()).collect();
        let n0 = git.statuses_of(shown).len();
        let (stop, editor) = edit_in_background(&roots);
        // Three unchanged statuses in the storm (400 ms, 800 ms, 1.6 s apart): backed off to 4.
        until("three of its statuses in the storm", || (git.statuses_of(shown).len() >= n0 + 3).then_some(()));
        settled(&h, shown);
        set_status(&git, shown, 1);
        let n = git.statuses_of(shown).len();
        let k = started_of(&h, shown).len();
        let changed = until("the changed status", || git.statuses_of(shown).get(n).copied());
        let next = until("the status after it", || started_of(&h, shown).get(k + 1).cloned());
        let storm = h.core.lock().storm.on;
        stop.store(true, Ordering::SeqCst);
        editor.join().unwrap();
        assert!(storm, "the storm ended: this test has no teeth");
        let backed_off = changed - git.statuses_of(shown)[n - 1];
        assert!(backed_off >= Duration::from_millis(1200), "{backed_off:?} before the changed status: never backed off, no teeth");
        assert!(next.storm && next.gap == GAP, "the status after one that changed something was held {:?}: still backed off", next.gap);
    }

    /// A worktree that becomes the shown one is refreshed at the shown gap, whatever it had backed
    /// off to as one of the others: its next status held 400 ms after its last, not 1.6 s. Judged
    /// by the hub's decision for it, as above.
    #[test]
    fn a_worktree_shown_in_a_storm_ends_its_backoff() {
        const GAP: Duration = Duration::from_millis(400);
        let git = Arc::new(FakeGit::default());
        let rs: Vec<_> = (0..5).map(|_| repo(&git)).collect();
        // Others' gap 400 ms x 4 busy, backed off to 6.4 s; the shown one's 400 ms.
        let h = hub(&git, Timing { storm_gap: GAP, ..fast() });
        let b = backlog();
        for r in &rs {
            h.watch(&b, &path_of(r)).unwrap();
        }
        h.view(&b, Some(path_of(&rs[0]).as_str()), false);
        until("five first statuses", || (git.count("status") == 5).then_some(()));
        let roots: Vec<&Path> = rs.iter().map(|r| r.path()).collect();
        let other = rs[1].path();
        let n0 = git.statuses_of(other).len();
        let (stop, editor) = edit_in_background(&roots);
        // Two unchanged statuses of it in the storm (1.6 s, 3.2 s apart): backed off to 4 (6.4 s
        // as one of the others, 1.6 s as the shown one). Shown just after the second.
        until("two of its statuses in the storm", || (git.statuses_of(other).len() >= n0 + 2).then_some(()));
        settled(&h, other);
        let k = started_of(&h, other).len();
        h.view(&b, Some(path_of(&rs[1]).as_str()), false);
        let next = until("its status as the shown one", || started_of(&h, other).get(k).cloned());
        let storm = h.core.lock().storm.on;
        stop.store(true, Ordering::SeqCst);
        editor.join().unwrap();
        assert!(storm, "the storm ended: this test has no teeth");
        assert!(next.storm && next.gap == GAP, "its status once shown was held {:?}: still backed off", next.gap);
    }

    /// The shown folder's worktree backs off at most `storm_backoff_shown` (2) times: in a long
    /// storm whose statuses all come back the same, its gap grows from 300 ms to 600 ms and no
    /// further (with the others' cap of 4 it would reach 1.2 s). Judged by the gaps the hub held
    /// its statuses to, and each held as long as that at least (a loaded machine only adds to the
    /// time between two statuses, so the time measured cannot show "no further").
    #[test]
    fn the_shown_worktree_backs_off_less() {
        const GAP: Duration = Duration::from_millis(300);
        let git = Arc::new(FakeGit::default());
        let rs: Vec<_> = (0..5).map(|_| repo(&git)).collect();
        let h = hub(&git, Timing { storm_gap: GAP, storm_backoff_shown: 2, ..fast() });
        let b = backlog();
        for r in &rs {
            h.watch(&b, &path_of(r)).unwrap();
        }
        let shown = rs[0].path();
        h.view(&b, Some(path_of(&rs[0]).as_str()), false);
        until("five first statuses", || (git.count("status") == 5).then_some(()));
        let roots: Vec<&Path> = rs.iter().map(|r| r.path()).collect();
        let k = started_of(&h, shown).len();
        let (stop, editor) = edit_in_background(&roots);
        // Six of its statuses in the storm: backed off as far as it goes after the second.
        let ran = until("six of its statuses in the storm", || {
            let s: Vec<Started> = started_of(&h, shown).split_off(k).into_iter().filter(|s| s.storm).collect();
            (s.len() >= 6).then_some(s)
        });
        let storm = h.core.lock().storm.on;
        stop.store(true, Ordering::SeqCst);
        editor.join().unwrap();
        assert!(storm, "the storm ended: this test has no teeth");
        let gaps: Vec<Duration> = ran[..6].iter().map(|s| s.gap).collect();
        let widest = *gaps.iter().max().unwrap();
        assert!(widest >= 2 * GAP, "{gaps:?}: it never backed off, no teeth");
        assert!(widest <= 2 * GAP, "{gaps:?}: the shown worktree backed off past twice its storm gap");
        for w in ran[..6].windows(2) {
            assert!(w[1].at - w[0].at >= w[1].gap, "a status {:?} after the last, held to {:?}: the gap was not kept", w[1].at - w[0].at, w[1].gap);
        }
    }

    /// The A1 lead: a tab in a folder that is in no repository (the user's profile, say) costs the
    /// watcher one `rev-parse`, and then nothing at all, however busy the folder: no watch, no file
    /// event, no wake of the hub's thread, no git run, and the Spy's edit hints for files in it run
    /// nothing either.
    #[test]
    fn a_busy_folder_in_no_repository_costs_nothing() {
        let git = Arc::new(FakeGit::default());
        let d = tempfile::tempdir().unwrap();
        let h = hub(&git, fast());
        let b = backlog();
        h.watch(&b, &path_of(&d)).unwrap();
        h.view(&b, Some(path_of(&d).as_str()), false);
        assert!(first_repo(&b)["repo"].is_null());
        std::thread::sleep(Duration::from_millis(100)); // the resolve's own wakes
        let steps = h.stats().steps.load(Ordering::SeqCst);
        let calls = git.calls.lock().unwrap().len();
        for i in 0..500 {
            let f = d.path().join(format!("busy-{}.jsonl", i % 50));
            std::fs::write(&f, format!("{i}\n")).unwrap();
            h.touched(&f);
        }
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(h.worktrees(), 0);
        assert_eq!(h.counters().events.load(Ordering::SeqCst), 0, "a file event from a folder in no repository");
        assert_eq!(h.counters().wakes.load(Ordering::SeqCst), 0);
        assert_eq!(git.calls.lock().unwrap().len(), calls, "a git run for a folder in no repository");
        assert_eq!(git.count("where"), 1);
        assert_eq!(h.stats().steps.load(Ordering::SeqCst), steps, "the hub woke for writes in a folder in no repository");
    }

    /// B3's build and Claude Code's worktrees inside a main checkout: writes under `target\`,
    /// `node_modules\` and `.claude\worktrees\<x>\` are never queued for the watcher (not one file
    /// event, where one recursive watch of the root got every one of them to drop), while a write
    /// in `src\`, in `.claude\` itself and in another folder of `.claude\` each run a status.
    #[test]
    fn a_build_and_nested_worktrees_queue_no_events() {
        let git = Arc::new(FakeGit::default());
        let r = repo(&git);
        let p = r.path();
        let busy = [p.join("target").join("debug"), p.join("node_modules").join(".pnpm").join("pkg"), p.join(".claude").join("worktrees").join("wt1").join("target"), p.join(".claude").join("worktrees").join("wt1").join("src")];
        for d in &busy {
            std::fs::create_dir_all(d).unwrap();
            for i in 0..20 {
                std::fs::write(d.join(format!("o{i}.bin")), "x").unwrap();
            }
        }
        std::fs::create_dir_all(p.join(".claude").join("commands")).unwrap();
        std::fs::write(p.join(".claude").join("settings.json"), "{}").unwrap();
        let h = hub(&git, fast());
        let b = backlog();
        h.watch(&b, &path_of(&r)).unwrap();
        first_repo(&b);
        std::thread::sleep(Duration::from_millis(200)); // the first status's tail
        let (events, statuses) = (h.counters().events.load(Ordering::SeqCst), git.count("status"));
        for i in 0..400 {
            std::fs::write(busy[i % 4].join(format!("o{}.bin", i % 20)), format!("{i}")).unwrap();
        }
        std::thread::sleep(Duration::from_millis(400));
        let seen = h.counters().events.load(Ordering::SeqCst) - events;
        assert_eq!(seen, 0, "{seen} file events for 400 writes under target\\, node_modules\\ and .claude\\worktrees\\");
        assert_eq!(git.count("status"), statuses);
        for (i, f) in [p.join("src").join("a.rs"), p.join(".claude").join("settings.json"), p.join(".claude").join("commands").join("go.md")].iter().enumerate() {
            std::fs::write(f, "y").unwrap();
            until(&format!("a status for {}", f.display()), || (git.count("status") > statuses + i).then_some(()));
        }
    }

    /// A top-level folder made after the watch began is watched once the status its making ran
    /// has listed the root again: a later rewrite of a file in it (which changes no folder's time)
    /// still runs a status. One the filter drops (a `target\` made by a first build) is not: its
    /// files queue nothing.
    #[test]
    fn a_folder_made_after_the_watch_began_is_watched() {
        let git = Arc::new(FakeGit::default());
        let r = repo(&git);
        let p = r.path();
        let h = hub(&git, fast());
        let b = backlog();
        h.watch(&b, &path_of(&r)).unwrap();
        first_repo(&b);
        let statuses = git.count("status");
        std::fs::create_dir(p.join("newdir")).unwrap();
        std::fs::write(p.join("newdir").join("a.rs"), "1").unwrap();
        until("the new folder's status", || (git.count("status") > statuses && h.stats().rescans.load(Ordering::SeqCst) >= 1).then_some(()));
        std::thread::sleep(Duration::from_millis(300)); // past its gap, and the folder's own records
        let statuses = git.count("status");
        // Written in place (no truncation, which Windows reports as a change of the folder too).
        std::io::Write::write_all(&mut std::fs::OpenOptions::new().write(true).open(p.join("newdir").join("a.rs")).unwrap(), b"2").unwrap();
        until("a status for the rewrite in the new folder", || (git.count("status") > statuses).then_some(()));
        std::thread::sleep(Duration::from_millis(300));
        // A first build: `target\` made, then filled and refilled.
        let (events, statuses) = (h.counters().events.load(Ordering::SeqCst), git.count("status"));
        let t = p.join("target").join("debug");
        std::fs::create_dir_all(&t).unwrap();
        for i in 0..200 {
            std::fs::write(t.join(format!("o{}.rlib", i % 20)), format!("{i}")).unwrap();
        }
        std::thread::sleep(Duration::from_millis(400));
        let seen = h.counters().events.load(Ordering::SeqCst) - events;
        assert!(seen <= 2, "{seen} file events for a build in a target\\ made after the watch began");
        assert_eq!(git.count("status"), statuses, "a build in a new target\\ ran a status");
    }

    /// A watched top-level folder renamed to one the filter drops (`src` to `target`): its watch,
    /// which follows the folder, is stopped, so writes there run no status.
    #[test]
    fn a_folder_renamed_to_a_dropped_name_is_no_longer_watched() {
        let git = Arc::new(FakeGit::default());
        let r = repo(&git);
        let p = r.path();
        std::fs::write(p.join("src").join("a.rs"), "1").unwrap();
        let h = hub(&git, fast());
        let b = backlog();
        h.watch(&b, &path_of(&r)).unwrap();
        first_repo(&b);
        let statuses = git.count("status");
        std::fs::rename(p.join("src"), p.join("target")).unwrap();
        until("the rename's status", || (git.count("status") > statuses && h.stats().rescans.load(Ordering::SeqCst) >= 1).then_some(()));
        std::thread::sleep(Duration::from_millis(400));
        let statuses = git.count("status");
        for i in 0..50 {
            std::fs::write(p.join("target").join("a.rs"), format!("{i}")).unwrap();
            std::thread::sleep(Duration::from_millis(5));
        }
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(git.count("status"), statuses, "writes in the renamed folder (now target\\) ran a status");
    }

    /// The statuses the step started for the worktree at `root`, as it decided them.
    fn started_of(h: &RepoHub, root: &Path) -> Vec<Started> {
        let k = fold(root);
        h.core.lock().started.iter().filter(|s| s.key == k).cloned().collect()
    }

    /// Waits until no status of the worktree at `root` is in flight: the last one's bookkeeping
    /// (its backoff) done.
    fn settled(h: &RepoHub, root: &Path) {
        let k = fold(root);
        until("the status's bookkeeping", || h.core.lock().wts.get(&k).is_some_and(|w| !w.busy).then_some(()));
    }

    fn hub(git: &Arc<FakeGit>, timing: Timing) -> RepoHub {
        RepoHub::with(Arc::clone(git) as Arc<dyn Git>, Arc::new(|_: &Path| false), timing)
    }

    fn backlog() -> Arc<Backlog> {
        Arc::new(Backlog::new(1 << 20, 1 << 19))
    }

    /// The `repo` messages sent to `b` so far (taken).
    fn repos(b: &Backlog) -> Vec<Value> {
        b.take_control().iter().map(|t| serde_json::from_str::<Value>(t).unwrap()).filter(|v| v["type"] == "repo").collect()
    }

    /// Waits for `f`'s answer: a hang's guard, 30 s (a loaded machine slows what a test waits for,
    /// and each wait's own bar, if it has one, is asserted on its own).
    fn until<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(v) = f() {
                return v;
            }
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn first_repo(b: &Backlog) -> Value {
        until("a repo message", || repos(b).into_iter().next())
    }

    fn path_of(d: &tempfile::TempDir) -> String {
        d.path().to_string_lossy().into_owned()
    }

    /// A folder's first watch: its place, its ignored folders, then its status, and a message with
    /// it, to the path as the client spelled it.
    #[test]
    fn a_watch_places_the_folder_and_sends_its_status() {
        let git = Arc::new(FakeGit::default());
        let r = repo(&git);
        let h = hub(&git, fast());
        let b = backlog();
        h.watch(&b, &path_of(&r)).unwrap();
        let m = first_repo(&b);
        assert_eq!(m["path"], Value::String(path_of(&r)));
        assert_eq!(m["repo"]["branch"], "main");
        assert_eq!(m["repo"]["head"], "9e6ccc4");
        assert_eq!(m["repo"]["dirty"]["changed"], 0);
        assert_eq!((git.count("where"), git.count("check-ignore"), git.count("status")), (1, 1, 1));
    }

    /// A folder in no repository: `null`, and no watch.
    #[test]
    fn a_folder_outside_a_repository_is_null() {
        let git = Arc::new(FakeGit::default());
        let d = tempfile::tempdir().unwrap();
        let h = hub(&git, fast());
        let b = backlog();
        h.watch(&b, &path_of(&d)).unwrap();
        assert!(first_repo(&b)["repo"].is_null());
        assert_eq!(h.worktrees(), 0);
        assert_eq!(git.count("status"), 0);
        // Asked again: from the cache, no git.
        let b2 = backlog();
        h.watch(&b2, &path_of(&d)).unwrap();
        assert!(first_repo(&b2)["repo"].is_null());
        assert_eq!(git.count("where"), 1);
    }

    /// R7: a second client's watch of a known folder is answered at once from the cache, with no
    /// git run, even while git hangs; `watch` itself never runs git. "At once" is judged against
    /// the hang (each git run takes 3 s here): a watch that waited for git would return after it,
    /// with its run counted; a loaded machine can make the call itself take more than a moment.
    #[test]
    fn a_known_folder_is_answered_from_the_cache_without_git() {
        const HANG: Duration = Duration::from_secs(3);
        let git = Arc::new(FakeGit::default());
        let r = repo(&git);
        let h = hub(&git, fast());
        // The first client's message, not the status's run: the fake counts a run as it returns,
        // before the hub has kept its result (and the second watch raced it on a loaded machine).
        let first = backlog();
        h.watch(&first, &path_of(&r)).unwrap();
        first_repo(&first);
        assert_eq!(git.count("status"), 1);
        *git.delay.lock().unwrap() = HANG;
        let calls = git.calls.lock().unwrap().len();
        let b2 = backlog();
        let at = Instant::now();
        h.watch(&b2, &path_of(&r)).unwrap();
        assert!(at.elapsed() < HANG, "watch took {:?}: it waited for git", at.elapsed());
        let m = repos(&b2);
        assert_eq!(m.len(), 1, "answered at once from the cache");
        assert_eq!(m[0]["repo"]["branch"], "main");
        assert_eq!(git.calls.lock().unwrap().len(), calls, "a git run on the watch path");
        // An unknown folder, while git hangs: `watch` still returns at once (its place is queued).
        let other = tempfile::tempdir().unwrap();
        let at = Instant::now();
        h.watch(&b2, &path_of(&other)).unwrap();
        assert!(at.elapsed() < HANG, "watch of an unknown folder took {:?}: it waited for git", at.elapsed());
        assert_eq!(git.calls.lock().unwrap().len(), calls, "watch of an unknown folder returned after a git run");
    }

    /// Ten writes in 100 ms: one status (the debounce), and the new counts sent once.
    ///
    /// A burst is judged as the hub heard it (the path hook, on the watch thread, as each change
    /// comes): a loaded machine can hold the watch thread back between two of the changes for
    /// longer than the debounce, and then two statuses are the debounce working. Such a run is
    /// tried again, with new counts, at most three times.
    #[test]
    fn a_burst_of_writes_is_one_status() {
        const DEBOUNCE: Duration = Duration::from_millis(300);
        let git = Arc::new(FakeGit::default());
        let r = repo(&git);
        // A debounce long enough that a loaded test machine's 10 ms sleeps seldom outlast it.
        let h = hub(&git, Timing { debounce: DEBOUNCE, max_wait: Duration::from_secs(3), ..fast() });
        let heard = Arc::new(Mutex::new(Vec::<Instant>::new()));
        h.on_path({
            let heard = Arc::clone(&heard);
            Arc::new(move |_: &Path, _: &str| heard.lock().unwrap().push(Instant::now()))
        });
        let b = backlog();
        h.watch(&b, &path_of(&r)).unwrap();
        first_repo(&b);
        let widest = |at: &[Instant]| at.windows(2).map(|w| w[1] - w[0]).max().unwrap_or_default();
        for run in 0..3 {
            let before = git.count("status");
            let changed = 3 + run;
            set_status(&git, r.path(), changed);
            heard.lock().unwrap().clear();
            let mut wrote = Vec::new();
            for i in 0..10 {
                std::fs::write(r.path().join("src").join(format!("f{run}-{i}.rs")), "x").unwrap();
                wrote.push(Instant::now());
                std::thread::sleep(Duration::from_millis(10));
            }
            let m = first_repo(&b);
            assert_eq!(m["repo"]["dirty"]["changed"], changed);
            std::thread::sleep(Duration::from_millis(700));
            let (gap, heard_gap) = (widest(&wrote), widest(&heard.lock().unwrap()));
            if gap < DEBOUNCE && heard_gap < DEBOUNCE {
                assert_eq!(git.count("status") - before, 1, "ten writes in 100 ms ran more than one status");
                assert!(repos(&b).is_empty(), "sent again with nothing new");
                return;
            }
            println!("the writes were {gap:?} apart, heard {heard_gap:?} apart: not a burst on this machine now; again");
            repos(&b);
        }
        panic!("three runs in a row were not a burst: the machine held the writes or the watch back for longer than the debounce");
    }

    /// Writes under `target\` and in `.git\objects\` never run a status; `MERGE_HEAD` does, fast:
    /// the hub holds it for the state file's short debounce only (its decision; a loaded machine
    /// delays the file's notice and the status's start, which a wall-clock second also counted).
    #[test]
    fn dropped_paths_run_nothing_and_a_state_file_runs_one_fast() {
        let git = Arc::new(FakeGit::default());
        let r = repo(&git);
        std::fs::create_dir_all(r.path().join("target").join("debug")).unwrap();
        std::fs::create_dir_all(r.path().join(".git").join("objects").join("ab")).unwrap();
        let h = hub(&git, fast());
        let b = backlog();
        h.watch(&b, &path_of(&r)).unwrap();
        first_repo(&b);
        let before = git.count("status");
        for i in 0..50 {
            std::fs::write(r.path().join("target").join("debug").join(format!("{i}.o")), "x").unwrap();
            std::fs::write(r.path().join(".git").join("objects").join("ab").join(format!("{i}")), "x").unwrap();
        }
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(git.count("status"), before, "build output and objects ran a status");
        let held = started_of(&h, r.path()).len();
        std::fs::write(r.path().join(".git").join("MERGE_HEAD"), "9e6ccc40afb8c4db6689d563e9679e47f21c10cf\n").unwrap();
        let m = until("the merge", || repos(&b).into_iter().find(|m| m["repo"]["op"] == "merge"));
        assert_eq!(m["repo"]["op"], "merge");
        assert_eq!(git.count("status") - before, 1);
        let ran = started_of(&h, r.path()).split_off(held);
        assert_eq!(ran.len(), 1);
        assert_eq!(ran[0].quiet, fast().state_debounce, "the conflict waited the debounce of a change, not a state file's: {:?}", ran[0]);
        assert!(!ran[0].storm);
    }

    /// At most two git runs at once across the app, and one per worktree.
    #[test]
    fn at_most_two_runs_in_flight() {
        let git = Arc::new(FakeGit::default());
        let rs: Vec<_> = (0..5).map(|_| repo(&git)).collect();
        *git.delay.lock().unwrap() = Duration::from_millis(150);
        let h = hub(&git, fast());
        let b = backlog();
        for r in &rs {
            h.watch(&b, &path_of(r)).unwrap();
        }
        until("five first statuses", || (git.count("status") >= 5).then_some(()));
        for r in &rs {
            set_status(&git, r.path(), 1);
            std::fs::write(r.path().join("src").join("a.rs"), "x").unwrap();
        }
        until("five more statuses", || (git.count("status") >= 10).then_some(()));
        assert!(git.peak.load(Ordering::SeqCst) <= 2, "{} git runs at once", git.peak.load(Ordering::SeqCst));
        assert!(h.stats().peak_in_flight.load(Ordering::SeqCst) <= 2);
    }

    /// The safety poll spawns nothing while no file time moved, and one status when `HEAD` moved.
    #[test]
    fn the_poll_spawns_nothing_while_nothing_changed() {
        let git = Arc::new(FakeGit::default());
        let r = repo(&git);
        let h = hub(&git, fast());
        let b = backlog();
        h.watch(&b, &path_of(&r)).unwrap();
        h.view(&b, Some(path_of(&r).as_str()), false);
        first_repo(&b);
        let calls = git.calls.lock().unwrap().len();
        std::thread::sleep(Duration::from_millis(1000));
        assert!(h.stats().polls.load(Ordering::SeqCst) >= 2, "the poll never ran");
        assert_eq!(h.stats().polls.load(Ordering::SeqCst), h.stats().polls_skipped.load(Ordering::SeqCst));
        assert_eq!(git.calls.lock().unwrap().len(), calls, "a git run with nothing changed");
        // A missed event: HEAD's time moved with no notice (its watches stopped to make sure).
        let ids: Vec<WatchId> = h.core.lock().wts.values_mut().flat_map(Wt::take_watches).collect();
        for id in ids {
            h.fs.remove(id);
        }
        let later = SystemTime::now() + Duration::from_secs(5);
        std::fs::File::options().write(true).open(r.path().join(".git").join("HEAD")).unwrap().set_modified(later).unwrap();
        until("the poll's status", || (git.count("status") == 2).then_some(()));
    }

    /// Minimized: no status and no poll, whatever changes; shown again: caught up at once.
    #[test]
    fn a_minimized_client_costs_nothing_and_catches_up() {
        let git = Arc::new(FakeGit::default());
        let r = repo(&git);
        let h = hub(&git, fast());
        let b = backlog();
        h.watch(&b, &path_of(&r)).unwrap();
        first_repo(&b);
        h.view(&b, Some(path_of(&r).as_str()), true);
        let calls = git.calls.lock().unwrap().len();
        let polls = h.stats().polls.load(Ordering::SeqCst);
        set_status(&git, r.path(), 2);
        std::fs::write(r.path().join("src").join("a.rs"), "x").unwrap();
        std::thread::sleep(Duration::from_millis(900));
        assert_eq!(git.calls.lock().unwrap().len(), calls, "git ran while minimized");
        assert_eq!(h.stats().polls.load(Ordering::SeqCst), polls, "polled while minimized");
        let at = Instant::now();
        h.view(&b, Some(path_of(&r).as_str()), false);
        let m = first_repo(&b);
        assert!(at.elapsed() < Duration::from_secs(1), "caught up after {:?}", at.elapsed());
        assert_eq!(m["repo"]["dirty"]["changed"], 2);
    }

    /// One watch per worktree, whatever the folders and clients; stopped a linger after its last
    /// watcher leaves, and a client back within it is answered from the cache.
    #[test]
    fn a_worktree_is_watched_once_and_stops_after_its_last_watcher() {
        let git = Arc::new(FakeGit::default());
        let r = repo(&git);
        let sub = r.path().join("src");
        let root = r.path().to_string_lossy().replace('\\', "/");
        git.places.lock().unwrap().insert(fold(&sub), format!("{root}\n{root}/.git\n{root}/.git\n"));
        let h = hub(&git, fast());
        let (b1, b2) = (backlog(), backlog());
        h.watch(&b1, &path_of(&r)).unwrap();
        h.watch(&b2, &sub.to_string_lossy()).unwrap();
        first_repo(&b1);
        let m2 = first_repo(&b2);
        assert_eq!(m2["path"], Value::String(sub.to_string_lossy().into_owned()));
        assert_eq!(h.worktrees(), 1);
        assert_eq!(h.stats().started.load(Ordering::SeqCst), 1);
        assert_eq!(git.count("status"), 1);
        h.unwatch(&b1, &path_of(&r));
        h.forget(&b2);
        std::thread::sleep(Duration::from_millis(100));
        h.watch(&b1, &path_of(&r)).unwrap();
        assert_eq!(repos(&b1).len(), 1, "back within the linger: from the cache");
        h.forget(&b1);
        until("the watch to stop", || (h.worktrees() == 0).then_some(()));
        assert_eq!(h.stats().stopped.load(Ordering::SeqCst), 1);
        let before = git.count("status");
        std::fs::write(r.path().join("src").join("late.rs"), "x").unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(git.count("status"), before, "a stopped watch ran a status");
    }

    /// Claude Code's worktrees are left out of the untracked count only where the user said no.
    #[test]
    fn claude_worktrees_are_hidden_only_where_the_user_said_no() {
        for hides in [false, true] {
            let git = Arc::new(FakeGit::default());
            let r = repo(&git);
            std::fs::create_dir_all(r.path().join(".claude").join("worktrees").join("kaava-s01")).unwrap();
            git.statuses.lock().unwrap().insert(fold(r.path()), "# branch.head main\n? .claude/\n? notes.txt\n".into());
            let h = RepoHub::with(Arc::clone(&git) as Arc<dyn Git>, Arc::new(move |_: &Path| hides), fast());
            let b = backlog();
            h.watch(&b, &path_of(&r)).unwrap();
            let m = first_repo(&b);
            assert_eq!(m["repo"]["dirty"]["untracked"], if hides { 1 } else { 2 }, "hides {hides}");
        }
    }

    /// The Spy's hint (an `Edit` or `Write` call's file): a status of the worktree it is in, with no
    /// file event at all; a file in no watched worktree, or in a folder that only starts with its
    /// name, runs nothing.
    #[test]
    fn an_edit_call_asks_for_a_status_of_its_worktree() {
        let git = Arc::new(FakeGit::default());
        let r = repo(&git);
        let h = hub(&git, fast());
        let b = backlog();
        h.watch(&b, &path_of(&r)).unwrap();
        first_repo(&b);
        let before = git.count("status");
        let elsewhere = format!("{}-other\\src\\a.rs", path_of(&r));
        h.touched(Path::new(&elsewhere));
        h.touched(Path::new(r"C:\nowhere\a.rs"));
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(git.count("status"), before, "a file outside the worktree ran a status");
        set_status(&git, r.path(), 1);
        h.touched(&r.path().join("src").join("never-written.rs"));
        let m = first_repo(&b);
        assert_eq!(m["repo"]["dirty"]["changed"], 1);
        assert_eq!(git.count("status"), before + 1);
    }

    /// Bad paths and too many folders are refused.
    #[test]
    fn bad_watches_are_refused() {
        let git = Arc::new(FakeGit::default());
        let h = hub(&git, fast());
        let b = backlog();
        assert!(h.watch(&b, "").is_err());
        assert!(h.watch(&b, "relative\\path").is_err());
        for i in 0..MAX_WATCHED_REPOS {
            h.watch(&b, &format!("C:\\nowhere-{i}")).unwrap();
        }
        assert!(h.watch(&b, "C:\\one-too-many").is_err());
        h.watch(&b, "C:\\nowhere-0").unwrap(); // the same again: fine
    }

    /// The collision radar's path hook (its plan, Task 3): a worktree file's change, with the root
    /// and the path relative to it; never a write under `target\` or in the git folder.
    #[test]
    fn the_path_hook_hears_the_worktrees_own_files_only() {
        let git = Arc::new(FakeGit::default());
        let r = repo(&git);
        std::fs::create_dir(r.path().join("target")).unwrap();
        let h = hub(&git, fast());
        let heard: Arc<Mutex<Vec<(PathBuf, String)>>> = Arc::default();
        let into = Arc::clone(&heard);
        h.on_path(Arc::new(move |root: &Path, rel: &str| into.lock().unwrap().push((root.to_path_buf(), rel.to_owned()))));
        let b = backlog();
        h.watch(&b, &path_of(&r)).unwrap();
        first_repo(&b);
        std::fs::write(r.path().join("target").join("x.rlib"), "x").unwrap();
        std::fs::write(r.path().join(".git").join("index"), "j").unwrap();
        std::fs::write(r.path().join("src").join("a.rs"), "fn a() {}").unwrap();
        let root = PathBuf::from(path_of(&r));
        until("the hook to hear src\\a.rs", || heard.lock().unwrap().iter().any(|(p, rel)| *p == root && rel == r"src\a.rs").then_some(()));
        // What came after it (a's own notices) has come; the others never do.
        std::thread::sleep(Duration::from_millis(200));
        let heard = heard.lock().unwrap();
        assert!(heard.iter().all(|(_, rel)| !rel.starts_with("target") && !rel.starts_with(".git")), "{heard:?}");
    }

    /// The collision radar's status hook (its plan, CR2): each status's root, common git folder,
    /// start time and output, the start taken before git ran.
    #[test]
    fn the_status_hook_hears_each_status_and_when_it_began() {
        let git = Arc::new(FakeGit::default());
        let r = repo(&git);
        git.statuses.lock().unwrap().insert(fold(r.path()), "# branch.head main\n1 .M N... 100644 100644 100644 a b src/a.rs\n".into());
        *git.delay.lock().unwrap() = Duration::from_millis(50);
        let h = hub(&git, fast());
        type Heard = Vec<(PathBuf, PathBuf, u64, Option<String>, u64)>;
        let heard: Arc<Mutex<Heard>> = Arc::default();
        let into = Arc::clone(&heard);
        h.on_status(Arc::new(move |root: &Path, common: &Path, began: u64, out: Option<&str>| {
            into.lock().unwrap().push((root.to_path_buf(), common.to_path_buf(), began, out.map(str::to_owned), unix_ms(SystemTime::now())));
        }));
        let b = backlog();
        let before = unix_ms(SystemTime::now());
        h.watch(&b, &path_of(&r)).unwrap();
        first_repo(&b);
        until("the hook to hear the status", || (!heard.lock().unwrap().is_empty()).then_some(()));
        let (root, common, began, out, told) = heard.lock().unwrap()[0].clone();
        assert_eq!(root, PathBuf::from(path_of(&r)));
        assert_eq!(common, r.path().join(".git"));
        assert_eq!(out.as_deref(), Some("# branch.head main\n1 .M N... 100644 100644 100644 a b src/a.rs\n"));
        assert!(before <= began && began + 50 <= told, "began {began}, told {told}: the start is taken before git runs");
    }

    /// The Spy plan's Task 11: a run seen in a watched worktree is sent at once with its cached
    /// state (no git); a worktree file written after it runs a status that says it is stale; a run
    /// in a folder no one watches sends nothing.
    #[test]
    fn a_run_seen_is_sent_with_the_cached_state_and_goes_stale_after_a_change() {
        use crate::checks::{Kind, Outcome, Run, book::Book};
        let git = Arc::new(FakeGit::default());
        let r = repo(&git);
        let h = Arc::new(hub(&git, fast()));
        let book = Book::new();
        h.use_checks(Arc::clone(&book));
        let hw = Arc::downgrade(&h);
        book.on_change(Arc::new(move |root: &Path| {
            if let Some(h) = hw.upgrade() {
                h.checks_changed(root);
            }
        }));
        let b = backlog();
        h.watch(&b, &path_of(&r)).unwrap();
        assert!(first_repo(&b)["repo"].get("checks").is_none(), "no run seen: no checks");
        until("the first status's end", || (git.count("status") == 1 && !h.core.lock().wts.values().any(|w| w.busy)).then_some(()));
        let ended = unix_ms(SystemTime::now()) - 10_000;
        let run = |cwd: &Path| Run {
            call: "toolu_A".into(),
            kind: Kind::Tests,
            runner: "cargo test".into(),
            command: "cargo test".into(),
            cwd: Some(cwd.to_string_lossy().into_owned()),
            started: Some(ended - 5_000),
            ended: Some(ended),
            outcome: Outcome { state: crate::checks::CheckState::Passed, passed: Some(3), failed: Some(0), total: None },
        };
        book.record(4, &[run(&r.path().join("src"))]);
        let m = until("the run's message", || repos(&b).into_iter().next());
        let t = &m["repo"]["checks"]["tests"];
        assert_eq!((t["state"].as_str(), t["passed"].as_u64(), t["session_id"].as_u64(), t["stale"].as_bool()), (Some("passed"), Some(3), Some(4), Some(false)), "{m}");
        assert_eq!(git.count("status"), 1, "sent from the cache: no git run");
        // The same run again: nothing new to send.
        book.record(4, &[run(&r.path().join("src"))]);
        std::thread::sleep(Duration::from_millis(100));
        assert!(repos(&b).is_empty(), "an unchanged check sent again");
        // A worktree file written after it: the status that change runs says stale.
        std::fs::write(r.path().join("src").join("a.rs"), "fn a() {}").unwrap();
        let m = until("the stale status", || repos(&b).into_iter().find(|m| m["repo"]["checks"]["tests"]["stale"] == true));
        assert_eq!(m["repo"]["checks"]["tests"]["state"], "passed", "stale, still what it was");
        // A run in a repository no one watches: nothing sent.
        let other = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(other.path().join(".git")).unwrap();
        book.record(4, &[run(other.path())]);
        std::thread::sleep(Duration::from_millis(100));
        assert!(repos(&b).is_empty());
    }
}
