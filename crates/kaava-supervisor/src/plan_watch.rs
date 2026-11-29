//! The plan files' watch and the `plan` messages (the controller plan, M1.5; MC8, §2.4): each
//! project folder a client watches has its plan file ([`build_plan::PLAN_FILES`]) read when it
//! changes, read-only, and the result sent to its watchers.
//!
//! - **One watch per folder, never recursive:** `repo::fs_watch`, on the folder's own `docs\`
//!   entries only (or, until `docs\` exists, the folder's own entries, for it to appear). The repo
//!   hub's recursive watches are left alone: no second recursive watch on any folder.
//! - **When:** a change of a plan file arms a read [`DEBOUNCE`] later (re-armed by each change, and
//!   at most [`DEBOUNCE_MAX`] after the first). One thread for the hub, which waits with no
//!   deadline while no read is due: an idle plan costs nothing (C5).
//! - **What a read does:** the file read (shared, read-only; never written: C9), parsed whole. A
//!   good plan replaces the last; a bad one keeps the last good plan and says why (C8). A plan that
//!   differs from the last good one is a new version, kept sealed in `state.db`
//!   (`plan_versions`, [`store_version`]), newest [`VERSIONS_KEPT`] per project; its tasks' commit
//!   evidence is one `git log` of the recent commits (git.rs, [`Call::LogRecent`]).
//! - **Messages:** [`ServerMsg::Plan`] to each watcher at its `watch_plan` and after each read that
//!   changed something; [`ServerMsg::PlanVersion`] answers `plan_version`, opened from the store.
//!
//! **M2 (the controller plan, M2.6-M2.8):**
//! - **The source** ([`PlanSource`], a per-folder setting kept in `state.db`'s settings, the
//!   supervisor's own `plan_sources`): the lead's plan file, or Kaava's own `docs/plans/*.md`
//!   ([`kaava_plans`]), watched on `docs\plans\`'s own entries (only `.md` names wake a read). Each
//!   source keeps its own versions (`plan_versions`' project is the folder's key, `#kaava_plans`
//!   after it for Kaava's plans).
//! - **The timeline's history** ([`PlanHub::history`]): the versions seen, and the plan file's git
//!   history from before them (git.rs's `PathLog` and `Blobs`: [`HISTORY_GIT_MAX`] commits at most,
//!   each version at most [`HISTORY_BLOB_MAX`] bytes, parsed by `build_plan` and kept in memory
//!   only), read once per folder when a strip first opens; a version asked for later (a scrub) is
//!   answered from what was read, with no git spawn.
//! - **Since when** each task's state has been what it is (`changed`): the time of the first
//!   version, of the run ending in the newest, that has it so; a version loaded at start says its
//!   own time (later than the truth, never earlier: "reviewed in Kaava" is never claimed early).
//! - **A task's files** ([`PlanHub::task_files`]): `diff-tree --numstat` of each commit naming
//!   it (git.rs's `CommitNumstat`), only when its detail opens, cached by commit id.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, OnceLock, Weak},
    time::{Duration, Instant},
};

use anyhow::Result;
use kaava_ipc::{
    ServerMsg,
    plan::{BuildPlan, HISTORY_BLOB_MAX, HISTORY_GIT_MAX, HistoryVersion, MAX_WATCHED_PLANS, PlanError, PlanSource, TASK_FILES_MAX, TaskCommits, TaskFile, TaskSince, TaskState, VersionSource},
};
use rusqlite::{OptionalExtension, params};

use crate::{
    backlog::Backlog,
    build_plan,
    git::{self, Call, NumStat, PathCommit},
    kaava_plans,
    repo::fs_watch::{FsWatcher, GONE, OVERFLOW, Options, WatchId},
    state::{Db, Sealed, Store, seal::Kind},
};

/// From a plan file's change to its read.
pub const DEBOUNCE: Duration = Duration::from_millis(300);
/// A read comes at most this long after the first change it waits for (a file saved over and over).
pub const DEBOUNCE_MAX: Duration = Duration::from_secs(1);
/// The versions kept per project.
pub const VERSIONS_KEPT: usize = 200;
/// The recent commits looked through for task ids.
pub const LOG_MAX: u32 = 500;
/// The sealed version's format.
pub const VERSION_FORMAT: u32 = 1;
/// The commits' file lists kept (by commit id) for task details.
pub const NUMSTATS_KEPT: usize = 512;
/// The settings row that keeps each folder's [`PlanSource`] (the supervisor's own, never a client's).
const SOURCES: &str = "plan_sources";

/// A change bit: a plan file changed.
const PLAN: u32 = 1;
/// A change bit: the folder's `docs` folder came (or went).
const DOCS: u32 = 2;

/// How the hub reads git: git.rs ([`Git`]), or a test's stand-in. A closure is one that reads only
/// the recent commits (`<hash> <time> <subject>` lines, newest first).
pub trait PlanGit: Send + Sync {
    fn recent(&self, folder: &Path) -> Option<Vec<String>>;
    /// The commits that changed `path`, newest first, `max` at most.
    fn history(&self, _folder: &Path, _path: &str, _max: u32) -> Option<Vec<PathCommit>> {
        None
    }
    /// The blobs of `ids`, each at most `max` bytes.
    fn blobs(&self, _folder: &Path, _ids: &[String], _max: usize) -> Option<HashMap<String, Vec<u8>>> {
        None
    }
    /// The files commit `rev` changed.
    fn numstat(&self, _folder: &Path, _rev: &str) -> Option<Vec<NumStat>> {
        None
    }
}

impl<F: Fn(&Path) -> Option<Vec<String>> + Send + Sync> PlanGit for F {
    fn recent(&self, folder: &Path) -> Option<Vec<String>> {
        self(folder)
    }
}

/// git.rs's reads.
pub struct Git;

impl PlanGit for Git {
    fn recent(&self, folder: &Path) -> Option<Vec<String>> {
        git::read(folder, &Call::LogRecent { max: LOG_MAX })
    }
    fn history(&self, folder: &Path, path: &str, max: u32) -> Option<Vec<PathCommit>> {
        git::path_log(folder, path, max)
    }
    fn blobs(&self, folder: &Path, ids: &[String], max: usize) -> Option<HashMap<String, Vec<u8>>> {
        git::blobs(folder, ids, max)
    }
    fn numstat(&self, folder: &Path, rev: &str) -> Option<Vec<NumStat>> {
        git::commit_numstat(folder, rev)
    }
}

pub type GitLog = Arc<dyn PlanGit>;

/// The key a folder is known by: as Windows compares paths.
pub fn key_of(folder: &str) -> String {
    let mut k = folder.trim().replace('/', "\\").to_lowercase();
    while k.len() > 3 && k.ends_with('\\') {
        k.pop();
    }
    k
}

/// The project a folder's versions are kept under, for its source.
fn store_key(key: &str, source: PlanSource) -> String {
    match source {
        PlanSource::BuildPlan => key.to_owned(),
        PlanSource::KaavaPlans => format!("{key}#kaava_plans"),
    }
}

/// The plan file's git history, read once: its versions (oldest first) with their plans, those that
/// could not be read, and whether it went on past [`HISTORY_GIT_MAX`].
#[derive(Default)]
struct GitHistory {
    versions: Vec<(String, u64, BuildPlan)>,
    skipped: u32,
    more: bool,
}

struct Watched {
    folder: PathBuf,
    /// The folder as the first client named it (echoed in every message).
    path: String,
    listeners: Vec<Arc<Backlog>>,
    /// Its watch, and whether it is on `docs\` (else on the folder, for `docs\` to appear).
    watch: Option<(WatchId, bool)>,
    /// A read is due then (and the first change it waits for came then).
    due: Option<(Instant, Instant)>,
    /// The watch is to be made again (`docs\` came or went, the watch died).
    rearm: bool,
    /// The bytes last read, hashed (`None`: no file).
    file_hash: Option<Option<u64>>,
    file: Option<&'static str>,
    good: Option<(BuildPlan, u64, u64)>,
    error: Option<PlanError>,
    versions: Vec<u64>,
    commits: Vec<TaskCommits>,
    /// What it reads, and whether that was read from the store yet.
    source: PlanSource,
    source_loaded: bool,
    /// Since when each task's state has been what it is.
    since: HashMap<String, u64>,
    /// The git history, once read.
    history: Option<Arc<GitHistory>>,
    /// The tasks reading `done` in each seen version (by its time), once opened.
    seen_done: HashMap<u64, Vec<String>>,
}

impl Watched {
    fn msg(&self) -> ServerMsg {
        let changed = self.good.as_ref().map(|(p, _, _)| p.tasks.iter().filter_map(|t| self.since.get(&t.id).map(|&at| TaskSince { task: t.id.clone(), at })).collect()).unwrap_or_default();
        ServerMsg::Plan {
            path: self.path.clone(),
            file: self.file.map(str::to_owned),
            plan: self.good.as_ref().map(|(p, _, _)| Box::new(p.clone())),
            error: self.error.clone(),
            seen_at: self.good.as_ref().map(|g| g.1),
            versions: self.versions.clone(),
            commits: self.commits.clone(),
            source: Some(self.source),
            changed,
            frontier: self.good.as_ref().and_then(|(p, _, _)| build_plan::frontier(p)).map(Box::new),
        }
    }

    /// Forgets what was read (its source changed): the next read is a first one.
    fn reset(&mut self) {
        self.file_hash = None;
        self.file = None;
        self.good = None;
        self.error = None;
        self.versions.clear();
        self.commits.clear();
        self.since.clear();
        self.history = None;
        self.seen_done.clear();
    }
}

#[derive(Default)]
struct HubState {
    plans: HashMap<String, Watched>,
    thread: bool,
    stop: bool,
    /// Reads done (a test's counter).
    reads: u64,
    /// Git versions parsed (a test's counter: each once).
    git_parses: u64,
    /// The files of commits read for task details, by commit id (`None`: unreadable).
    numstats: HashMap<String, Option<Vec<NumStat>>>,
}

/// A read due: the folder's key and path, whether its watch is to be made again, the old watch,
/// and whether its source is still to be read from the store.
struct Due {
    key: String,
    folder: PathBuf,
    rearm: bool,
    old: Option<(WatchId, bool)>,
    load_source: bool,
}

/// The plan files' watch (see the module docs). One per server.
pub struct PlanHub {
    me: Weak<PlanHub>,
    st: Mutex<HubState>,
    wake: Condvar,
    fs: OnceLock<Arc<FsWatcher>>,
    store: Option<Arc<Store>>,
    git: GitLog,
    /// Told each `plan` message sent after a read, with the folder's key (the playbook runner).
    on_plan: OnceLock<PlanHook>,
}

/// What [`PlanHub::on_plan`] is told: the folder's key ([`key_of`]) and its `plan` message.
pub type PlanHook = Arc<dyn Fn(&str, &ServerMsg) + Send + Sync>;

impl PlanHub {
    pub fn new(store: Option<Arc<Store>>, git: GitLog) -> Arc<Self> {
        Arc::new_cyclic(|me| PlanHub { me: me.clone(), st: Mutex::default(), wake: Condvar::new(), fs: OnceLock::new(), store, git, on_plan: OnceLock::new() })
    }

    /// From now on, `hook` is told each `plan` message a read sends (its folder's key with it):
    /// the playbook runner's `tasks:` condition (the controller plan, M2.2). Called with this
    /// hub's lock held: the hook takes no lock but its own.
    pub fn on_plan(&self, hook: PlanHook) {
        let _ = self.on_plan.set(hook);
    }

    fn fs(&self) -> &Arc<FsWatcher> {
        self.fs.get_or_init(|| Arc::new(FsWatcher::named("fs-watch-plan")))
    }

    /// `backlog` watches folder `path`'s plan from now on: sent what is known now (if it was read
    /// already), and each change. An error past [`MAX_WATCHED_PLANS`] folders for one connection.
    pub fn watch(&self, path: &str, backlog: &Arc<Backlog>) -> Result<()> {
        let key = key_of(path);
        anyhow::ensure!(!key.is_empty(), "watch_plan: no folder");
        self.prune();
        let mut st = self.st.lock().unwrap();
        let mine = st.plans.values().filter(|w| w.listeners.iter().any(|b| Arc::ptr_eq(b, backlog))).count();
        if let Some(w) = st.plans.get_mut(&key) {
            if !w.listeners.iter().any(|b| Arc::ptr_eq(b, backlog)) {
                anyhow::ensure!(mine < MAX_WATCHED_PLANS, "watch_plan: {MAX_WATCHED_PLANS} folders at most");
                w.listeners.push(Arc::clone(backlog));
            }
            if w.file_hash.is_some() {
                backlog.send(w.msg());
            }
            return Ok(());
        }
        anyhow::ensure!(mine < MAX_WATCHED_PLANS, "watch_plan: {MAX_WATCHED_PLANS} folders at most");
        let now = Instant::now();
        st.plans.insert(
            key,
            Watched {
                folder: PathBuf::from(path),
                path: path.to_owned(),
                listeners: vec![Arc::clone(backlog)],
                watch: None,
                due: Some((now, now)),
                rearm: true,
                file_hash: None,
                file: None,
                good: None,
                error: None,
                versions: Vec::new(),
                commits: Vec::new(),
                source: PlanSource::BuildPlan,
                source_loaded: self.store.is_none(),
                since: HashMap::new(),
                history: None,
                seen_done: HashMap::new(),
            },
        );
        self.start(&mut st);
        drop(st);
        self.wake.notify_one();
        Ok(())
    }

    /// The folders whose every watcher's connection has gone: dropped, their watches stopped.
    fn prune(&self) {
        let gone: Vec<WatchId> = {
            let mut st = self.st.lock().unwrap();
            let dead: Vec<String> = st.plans.iter_mut().filter_map(|(k, w)| {
                w.listeners.retain(|b| !b.is_finished());
                w.listeners.is_empty().then(|| k.clone())
            }).collect();
            dead.iter().filter_map(|k| st.plans.remove(k)).filter_map(|w| w.watch.map(|(id, _)| id)).collect()
        };
        if let Some(fs) = self.fs.get() {
            for id in gone {
                fs.remove(id);
            }
        }
    }

    /// Each plan `backlog` watches that was read already, sent to it again (its client said what it
    /// reads: [`kaava_ipc::ClientMsg::ClientFeatures`]).
    pub fn resend(&self, backlog: &Arc<Backlog>) {
        let st = self.st.lock().unwrap();
        for w in st.plans.values().filter(|w| w.file_hash.is_some() && w.listeners.iter().any(|b| Arc::ptr_eq(b, backlog))) {
            backlog.send(w.msg());
        }
    }

    /// `backlog` no longer watches folder `path`'s plan; the last watcher gone, its watch stops.
    pub fn unwatch(&self, path: &str, backlog: &Arc<Backlog>) {
        let key = key_of(path);
        let gone = {
            let mut st = self.st.lock().unwrap();
            let Some(w) = st.plans.get_mut(&key) else { return };
            w.listeners.retain(|b| !Arc::ptr_eq(b, backlog) && !b.is_finished());
            if !w.listeners.is_empty() {
                return;
            }
            st.plans.remove(&key).and_then(|w| w.watch)
        };
        if let (Some((id, _)), Some(fs)) = (gone, self.fs.get()) {
            fs.remove(id);
        }
    }

    /// The answer to `plan_version`: version `at` of folder `path`'s plan, opened from the store;
    /// with `rev`, that git version, from the history already read (no git spawn: a scrub reads
    /// nothing; one not read is `None`).
    pub fn version(&self, path: &str, at: u64, rev: Option<String>) -> ServerMsg {
        let key = key_of(path);
        let (source, history) = {
            let st = self.st.lock().unwrap();
            st.plans.get(&key).map_or((PlanSource::BuildPlan, None), |w| (w.source, w.history.clone()))
        };
        let plan = match &rev {
            Some(r) => history.and_then(|h| h.versions.iter().find(|(v, _, _)| v == r).map(|(_, _, p)| p.clone())),
            None => {
                let k = store_key(&key, source);
                self.store.as_ref().and_then(|s| s.exec(move |db| open_version(db, &k, at)).ok().flatten())
            }
        };
        ServerMsg::PlanVersion { path: path.to_owned(), at, plan: plan.map(Box::new), rev }
    }

    /// The answer to `plan_history`: folder `path`'s versions, oldest first, each with the tasks
    /// that first read `done` in it (see the module docs). A folder not watched has none.
    pub fn history(&self, path: &str) -> ServerMsg {
        let key = key_of(path);
        let empty = || ServerMsg::PlanHistory { path: path.to_owned(), versions: vec![], skipped: 0, more: false };
        let (folder, file, source, seen, cached, mut done_of) = {
            let st = self.st.lock().unwrap();
            let Some(w) = st.plans.get(&key) else { return empty() };
            (w.folder.clone(), w.file, w.source, w.versions.clone(), w.history.clone(), w.seen_done.clone())
        };
        let history = match cached {
            Some(h) => h,
            None => {
                let (h, parses) = self.read_history(&folder, file, source);
                let h = Arc::new(h);
                let mut st = self.st.lock().unwrap();
                st.git_parses += parses;
                match st.plans.get_mut(&key) {
                    Some(w) if w.source == source => Arc::clone(w.history.get_or_insert(h)),
                    _ => return empty(),
                }
            }
        };
        // The seen versions' done tasks, opened from the store once each.
        let missing: Vec<u64> = seen.iter().copied().filter(|at| !done_of.contains_key(at)).collect();
        if !missing.is_empty()
            && let Some(s) = &self.store
        {
            let k = store_key(&key, source);
            let opened: Vec<(u64, Vec<String>)> = s
                .exec(move |db| {
                    let mut out = Vec::new();
                    for at in missing {
                        if let Some(p) = open_version(db, &k, at)? {
                            out.push((at, done_ids(&p)));
                        }
                    }
                    Ok(out)
                })
                .unwrap_or_default();
            let mut st = self.st.lock().unwrap();
            if let Some(w) = st.plans.get_mut(&key) {
                for (at, ids) in &opened {
                    w.seen_done.insert(*at, ids.clone());
                }
            }
            done_of.extend(opened);
        }
        // Git versions from before the first seen one, then the seen ones; each version's first
        // done tasks.
        let first_seen = seen.first().copied().unwrap_or(u64::MAX);
        let mut list: Vec<(u64, VersionSource, Option<String>, Vec<String>)> = history.versions.iter().filter(|(_, at, _)| *at < first_seen).map(|(rev, at, p)| (*at, VersionSource::GitHistory, Some(rev.clone()), done_ids(p))).collect();
        list.extend(seen.iter().map(|at| (*at, VersionSource::Seen, None, done_of.get(at).cloned().unwrap_or_default())));
        list.sort_by_key(|v| v.0);
        let mut was: HashSet<String> = HashSet::new();
        let versions = list
            .into_iter()
            .map(|(at, source, rev, ids)| {
                let done: Vec<String> = ids.iter().filter(|id| !was.contains(*id)).cloned().collect();
                was = ids.into_iter().collect();
                HistoryVersion { at, source, rev, done }
            })
            .collect();
        ServerMsg::PlanHistory { path: path.to_owned(), versions, skipped: history.skipped, more: history.more }
    }

    /// The plan file's git history (see the module docs), and how many versions were parsed.
    fn read_history(&self, folder: &Path, file: Option<&'static str>, source: PlanSource) -> (GitHistory, u64) {
        let Some(file) = file.filter(|_| source == PlanSource::BuildPlan) else { return (GitHistory::default(), 0) };
        let Some(mut log) = self.git.history(folder, file, HISTORY_GIT_MAX + 1) else { return (GitHistory::default(), 0) };
        let more = log.len() > HISTORY_GIT_MAX as usize;
        log.truncate(HISTORY_GIT_MAX as usize);
        let ids: Vec<String> = log.iter().filter_map(|c| c.blob.clone()).collect();
        let blobs = if ids.is_empty() { HashMap::new() } else { self.git.blobs(folder, &ids, HISTORY_BLOB_MAX).unwrap_or_default() };
        let (mut out, mut skipped, mut parses) = (Vec::new(), 0u32, 0u64);
        for c in log.iter().rev() {
            let Some(blob) = &c.blob else { continue };
            let Some(bytes) = blobs.get(blob) else {
                skipped += 1;
                continue;
            };
            parses += 1;
            match build_plan::parse_file(bytes, file.ends_with(".md")) {
                // A commit that left the plan as it was (its prose only) is no new version.
                Ok(p) if out.last().is_some_and(|(_, _, q): &(String, u64, BuildPlan)| plan_hash(q) == plan_hash(&p)) => {}
                Ok(p) => out.push((c.rev.clone(), c.at, p)),
                Err(_) => skipped += 1,
            }
        }
        (GitHistory { versions: out, skipped, more }, parses)
    }

    /// The answer to `plan_task_files`: the files the commits naming task `task` of folder
    /// `path`'s plan changed (`diff-tree --numstat` each, cached by commit id).
    pub fn task_files(&self, path: &str, task: &str) -> ServerMsg {
        let key = key_of(path);
        let (folder, hashes) = {
            let st = self.st.lock().unwrap();
            match st.plans.get(&key) {
                Some(w) => (Some(w.folder.clone()), w.commits.iter().find(|c| c.task == task).map(|c| c.commits.iter().map(|k| k.hash.clone()).collect::<Vec<_>>()).unwrap_or_default()),
                None => (None, Vec::new()),
            }
        };
        let mut files: Vec<TaskFile> = Vec::new();
        let mut unread = 0;
        for h in &hashes {
            let cached = self.st.lock().unwrap().numstats.get(h).cloned();
            let stats = match cached {
                Some(s) => s,
                None => {
                    let s = folder.as_deref().filter(|_| git_id(h)).and_then(|f| self.git.numstat(f, h));
                    let mut st = self.st.lock().unwrap();
                    if st.numstats.len() >= NUMSTATS_KEPT {
                        st.numstats.clear();
                    }
                    st.numstats.insert(h.clone(), s.clone());
                    s
                }
            };
            let Some(stats) = stats else {
                unread += 1;
                continue;
            };
            for s in stats {
                match files.iter_mut().find(|f| f.path == s.path) {
                    Some(f) => {
                        f.commits += 1;
                        f.added = f.added.zip(s.added).map(|(a, b)| a.saturating_add(b));
                        f.removed = f.removed.zip(s.removed).map(|(a, b)| a.saturating_add(b));
                    }
                    None => files.push(TaskFile { path: s.path, old_path: s.old_path, added: s.added, removed: s.removed, commits: 1 }),
                }
            }
        }
        let lines = |f: &TaskFile| u64::from(f.added.unwrap_or(0)) + u64::from(f.removed.unwrap_or(0));
        files.sort_by(|a, b| lines(b).cmp(&lines(a)).then_with(|| a.path.cmp(&b.path)));
        let more = files.len().saturating_sub(TASK_FILES_MAX) as u32;
        files.truncate(TASK_FILES_MAX);
        ServerMsg::PlanTaskFiles { path: path.to_owned(), task: task.to_owned(), files, more, commits: hashes.len() as u32, unread }
    }

    /// What folder `path`'s Build Map reads from now on (it must be watched): kept, and the folder
    /// read again from that source (its own versions).
    pub fn set_source(&self, path: &str, source: PlanSource) -> Result<()> {
        let key = key_of(path);
        {
            let mut st = self.st.lock().unwrap();
            let w = st.plans.get_mut(&key).ok_or_else(|| anyhow::anyhow!("set_plan_source: {path} is not watched"))?;
            let same = w.source == source && w.source_loaded;
            w.source_loaded = true;
            if same {
                return Ok(());
            }
            w.source = source;
            w.reset();
            w.rearm = true;
            let now = Instant::now();
            w.due = Some((now, now));
        }
        if let Some(s) = &self.store {
            let k = key.clone();
            s.submit(move |db| {
                if let Err(e) = save_source(db, &k, source) {
                    eprintln!("a plan source was not saved: {e:#}");
                }
            });
        }
        self.wake.notify_one();
        Ok(())
    }

    /// Plan files read so far (tests).
    pub fn reads(&self) -> u64 {
        self.st.lock().unwrap().reads
    }

    /// Git versions parsed so far (tests).
    pub fn git_parses(&self) -> u64 {
        self.st.lock().unwrap().git_parses
    }

    /// Watches armed now (tests).
    pub fn watches(&self) -> usize {
        self.st.lock().unwrap().plans.values().filter(|w| w.watch.is_some()).count()
    }

    pub fn stop(&self) {
        let ids: Vec<WatchId> = {
            let mut st = self.st.lock().unwrap();
            st.stop = true;
            st.plans.drain().filter_map(|(_, w)| w.watch.map(|(id, _)| id)).collect()
        };
        if let Some(fs) = self.fs.get() {
            for id in ids {
                fs.remove(id);
            }
        }
        self.wake.notify_one();
    }

    fn start(&self, st: &mut HubState) {
        if st.thread {
            return;
        }
        let me = self.me.clone();
        st.thread = std::thread::Builder::new()
            .name("plan-watch".into())
            .spawn(move || {
                while let Some(h) = me.upgrade() {
                    if !h.step() {
                        return;
                    }
                }
            })
            .is_ok();
    }

    /// A watch saw `bits` for folder `key`.
    fn changed(&self, key: &str, bits: u32) {
        let mut st = self.st.lock().unwrap();
        let Some(w) = st.plans.get_mut(key) else { return };
        let now = Instant::now();
        if bits & (DOCS | GONE | OVERFLOW) != 0 {
            w.rearm = bits & (DOCS | GONE) != 0 || w.rearm;
        }
        let first = w.due.map_or(now, |(_, f)| f);
        w.due = Some(((now + DEBOUNCE).min(first + DEBOUNCE_MAX), first));
        drop(st);
        self.wake.notify_one();
    }

    /// One pass of the hub's thread: the reads due now, else a wait for the next. False when the
    /// hub has stopped.
    fn step(&self) -> bool {
        let now = Instant::now();
        let due: Vec<Due> = {
            let mut st = self.st.lock().unwrap();
            if st.stop {
                return false;
            }
            let mut due = Vec::new();
            for (k, w) in st.plans.iter_mut() {
                if w.due.is_some_and(|(at, _)| at <= now) {
                    w.due = None;
                    let rearm = std::mem::take(&mut w.rearm);
                    due.push(Due { key: k.clone(), folder: w.folder.clone(), rearm, old: if rearm { w.watch.take() } else { None }, load_source: !w.source_loaded });
                }
            }
            if due.is_empty() {
                let next = st.plans.values().filter_map(|w| w.due.map(|d| d.0)).min();
                let _st = match next {
                    Some(at) => self.wake.wait_timeout(st, at.saturating_duration_since(now)).unwrap().0,
                    None => self.wake.wait_timeout(st, Duration::from_secs(3600)).unwrap().0,
                };
                return true;
            }
            due
        };
        for d in due {
            if d.load_source
                && let Some(s) = &self.store
            {
                let k = d.key.clone();
                let source = s.exec(move |db| load_source(db, &k)).unwrap_or_default();
                let mut st = self.st.lock().unwrap();
                if let Some(w) = st.plans.get_mut(&d.key)
                    && !w.source_loaded
                {
                    w.source = source;
                    w.source_loaded = true;
                }
            }
            if d.rearm {
                if let Some((id, _)) = d.old {
                    self.fs().remove(id);
                }
                let source = self.st.lock().unwrap().plans.get(&d.key).map_or(PlanSource::BuildPlan, |w| w.source);
                let armed = self.arm(&d.key, &d.folder, source);
                let mut st = self.st.lock().unwrap();
                match st.plans.get_mut(&d.key) {
                    Some(w) => w.watch = armed,
                    None => {
                        drop(st);
                        if let Some((id, _)) = armed {
                            self.fs().remove(id);
                        }
                        continue;
                    }
                }
            }
            self.read(&d.key, &d.folder);
        }
        true
    }

    /// The folder's watch, for its source: on `docs\`'s own entries (Kaava's plans: on
    /// `docs\plans\`'s, `.md` names only), or, until that folder exists, on its parent's names.
    fn arm(&self, key: &str, folder: &Path, source: PlanSource) -> Option<(WatchId, bool)> {
        let opts = Options { recursive: false, buffer: Some(4096), ..Options::default() };
        let me = self.me.clone();
        let k = key.to_owned();
        let on = move |bits| {
            if let Some(h) = me.upgrade() {
                h.changed(&k, bits);
            }
        };
        let docs = folder.join("docs");
        if source == PlanSource::KaavaPlans {
            let plans = docs.join("plans");
            if plans.is_dir() {
                let on2 = on.clone();
                let classify = Box::new(|rel: &str| if !rel.contains(['\\', '/']) && rel.to_ascii_lowercase().ends_with(".md") { PLAN } else { 0 });
                if let Ok(id) = self.fs().add_with(&plans, opts, classify, Box::new(on2)) {
                    return Some((id, true));
                }
            }
            if docs.is_dir() {
                let on2 = on.clone();
                let classify = Box::new(|rel: &str| if rel.eq_ignore_ascii_case("plans") { DOCS } else { 0 });
                if let Ok(id) = self.fs().add_with(&docs, Options { folders_only: true, ..opts }, classify, Box::new(on2)) {
                    return Some((id, false));
                }
            }
        } else {
            let names: Vec<String> = build_plan::PLAN_FILES.iter().map(|f| f.trim_start_matches("docs/").to_ascii_lowercase()).collect();
            if docs.is_dir() {
                let on2 = on.clone();
                let classify = Box::new(move |rel: &str| if names.iter().any(|n| rel.eq_ignore_ascii_case(n)) { PLAN } else { 0 });
                if let Ok(id) = self.fs().add_with(&docs, opts, classify, Box::new(on2)) {
                    return Some((id, true));
                }
            }
        }
        // Waiting for `docs\` to appear: a folder's names only, so the folder's own files (a home
        // folder's, written many times a minute by the tools there) wake nothing.
        let classify = Box::new(|rel: &str| if rel.eq_ignore_ascii_case("docs") { DOCS } else { 0 });
        self.fs().add_with(folder, Options { folders_only: true, ..opts }, classify, Box::new(on)).ok().map(|id| (id, false))
    }

    /// Reads folder `key`'s plan file and tells its watchers what changed.
    fn read(&self, key: &str, folder: &Path) {
        let Some(source) = self.st.lock().unwrap().plans.get(key).map(|w| w.source) else { return };
        let read = load(folder, source);
        let file_hash = read.as_ref().map(|r| r.1.unwrap_or(0));
        let first = {
            let mut st = self.st.lock().unwrap();
            st.reads += 1;
            match st.plans.get(key) {
                None => return,
                Some(w) if w.source != source => return, // changed meanwhile: read again soon
                Some(w) if w.file_hash == Some(file_hash) => return,
                Some(w) => w.file_hash.is_none(),
            }
        };
        let skey = store_key(key, source);
        // The versions kept before, and the last of them (the first read of this folder only): the
        // last good plan until the file reads whole.
        let mut stored: (Vec<u64>, Option<BuildPlan>) = (Vec::new(), None);
        if first && let Some(s) = &self.store {
            let k = skey.clone();
            stored = s
                .exec(move |db| {
                    let times = version_times(db, &k)?;
                    let last = match times.last() {
                        Some(&at) => open_version(db, &k, at)?,
                        None => None,
                    };
                    Ok((times, last))
                })
                .unwrap_or_default();
        }
        let outcome = read.map(|(rel, _, r)| (rel, r));
        let commits = match &outcome {
            Some((_, Ok(plan))) if !plan.tasks.is_empty() => self.git.recent(folder).map(|log| build_plan::commits_for(plan, &log)).unwrap_or_default(),
            _ => Vec::new(),
        };
        let mut st = self.st.lock().unwrap();
        let store = self.store.clone();
        let Some(w) = st.plans.get_mut(key) else { return };
        if w.source != source {
            return;
        }
        w.file_hash = Some(file_hash);
        if first && !stored.0.is_empty() {
            if let (Some(p), Some(&at)) = (stored.1, stored.0.last()) {
                let h = plan_hash(&p);
                // Loaded at start: each task's state is known since this version only.
                w.since = p.tasks.iter().map(|t| (t.id.clone(), at)).collect();
                w.good = Some((p, at, h));
            }
            w.versions = stored.0;
        }
        match outcome {
            None => {
                w.file = None;
                w.error = None;
                w.good = None;
                w.commits.clear();
                w.since.clear();
            }
            Some((rel, Err(e))) => {
                w.file = Some(rel);
                w.error = Some(e);
            }
            Some((rel, Ok(plan))) => {
                w.file = Some(rel);
                w.error = None;
                w.commits = commits;
                let h = plan_hash(&plan);
                if w.good.as_ref().is_none_or(|g| g.2 != h) {
                    let at = crate::agents::claude::clock::now_ms().max(w.versions.last().map_or(0, |v| v + 1));
                    w.versions.push(at);
                    if w.versions.len() > VERSIONS_KEPT {
                        w.versions.drain(..w.versions.len() - VERSIONS_KEPT);
                    }
                    w.since = since_after(w.good.as_ref().map(|g| &g.0), &w.since, &plan, at);
                    if let Some(s) = &store {
                        let (k, p) = (skey, plan.clone());
                        s.submit(move |db| {
                            if let Err(e) = store_version(db, &k, at, &p) {
                                eprintln!("a plan version was not saved: {e:#}");
                            }
                        });
                    }
                    w.good = Some((plan, at, h));
                }
            }
        }
        w.listeners.retain(|b| !b.is_finished());
        let msg = w.msg();
        for b in &w.listeners {
            b.send(msg.clone());
        }
        // The playbook runner's `tasks:` condition (the controller plan, M2.2): told each read.
        if let Some(hook) = self.on_plan.get() {
            hook(key, &msg);
        }
    }
}

/// Folder `folder`'s plan from `source`: the file found, its bytes' hash (`None`: unreadable), and
/// the plan or why not. `None`: no plan file (no `docs\plans\` folder for Kaava's plans).
fn load(folder: &Path, source: PlanSource) -> Option<(&'static str, Option<u64>, Result<BuildPlan, PlanError>)> {
    if source == PlanSource::KaavaPlans {
        let entries = std::fs::read_dir(folder.join(kaava_plans::DIR)).ok()?;
        let mut names: Vec<(String, PathBuf, u64)> = entries
            .flatten()
            .filter_map(|e| {
                let m = e.metadata().ok().filter(std::fs::Metadata::is_file)?;
                let n = e.file_name().to_str()?.to_owned();
                n.to_ascii_lowercase().ends_with(".md").then(|| (n, e.path(), m.len()))
            })
            .collect();
        names.sort_by(|a, b| b.0.cmp(&a.0));
        let mut left = names.len().saturating_sub(kaava_plans::FILES_MAX) as u32;
        names.truncate(kaava_plans::FILES_MAX);
        let (mut files, mut total, mut h) = (Vec::new(), 0u64, FNV_START);
        for (n, p, len) in names {
            if len > build_plan::FILE_MAX || total + len > kaava_plans::BYTES_MAX {
                left += 1;
                continue;
            }
            match std::fs::read(&p) {
                Ok(b) => {
                    total += len;
                    h = fnv_more(fnv_more(h, n.as_bytes()), &b);
                    files.push((n, b));
                }
                Err(_) => left += 1,
            }
        }
        let mut plan = kaava_plans::parse(&files);
        plan.dropped += left;
        return Some((kaava_plans::DIR, Some(h), Ok(plan)));
    }
    let (i, rel, p, len) = build_plan::PLAN_FILES.iter().enumerate().find_map(|(i, rel)| {
        let p = folder.join(rel);
        let meta = std::fs::metadata(&p).ok().filter(|m| m.is_file())?;
        Some((i, *rel, p, meta.len()))
    })?;
    let bytes = if len > build_plan::FILE_MAX { Err(PlanError { line: None, message: format!("the plan file is over {} MiB", build_plan::FILE_MAX >> 20) }) } else { std::fs::read(&p).map_err(|e| PlanError { line: None, message: format!("the plan file can't be read: {e}") }) };
    Some((rel, bytes.as_ref().map(|b| fnv(b)).ok(), bytes.and_then(|b| build_plan::parse_file(&b, i == 0))))
}

/// Whether `h` is a full object id (an abbreviated one, from an older log, is never given to git).
fn git_id(h: &str) -> bool {
    (h.len() == 40 || h.len() == 64) && h.bytes().all(|c| c.is_ascii_hexdigit())
}

/// The tasks reading `done` in `plan`.
fn done_ids(plan: &BuildPlan) -> Vec<String> {
    plan.tasks.iter().filter(|t| t.state == TaskState::Done).map(|t| t.id.clone()).collect()
}

/// Since when each task of `plan` (a new version at `at`) has had its state: kept from `since` for
/// a task whose state is as it was in `older`, else `at`.
fn since_after(older: Option<&BuildPlan>, since: &HashMap<String, u64>, plan: &BuildPlan, at: u64) -> HashMap<String, u64> {
    let was: HashMap<&str, TaskState> = older.map(|p| p.tasks.iter().map(|t| (t.id.as_str(), t.state)).collect()).unwrap_or_default();
    plan.tasks.iter().map(|t| (t.id.clone(), if was.get(t.id.as_str()) == Some(&t.state) { since.get(&t.id).copied().unwrap_or(at) } else { at })).collect()
}

const FNV_START: u64 = 0xcbf2_9ce4_8422_2325;

fn fnv_more(h: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(h, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

/// FNV-1a of `bytes`.
fn fnv(bytes: &[u8]) -> u64 {
    fnv_more(FNV_START, bytes)
}

/// A plan's hash, of its parsed form (a change of spacing in the file is no new version).
pub fn plan_hash(plan: &BuildPlan) -> u64 {
    fnv(&serde_json::to_vec(plan).unwrap_or_default())
}

/// Folder `key`'s source, as kept (none kept: the plan file).
pub fn load_source(db: &mut Db, key: &str) -> Result<PlanSource> {
    let raw: Option<String> = db.conn().query_row("SELECT value FROM settings WHERE key = ?1", [SOURCES], |r| r.get(0)).optional()?;
    let map: HashMap<String, PlanSource> = raw.and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default();
    Ok(map.get(key).copied().unwrap_or_default())
}

/// Keeps folder `key`'s source (the plan file, the default, is kept as nothing).
pub fn save_source(db: &mut Db, key: &str, source: PlanSource) -> Result<()> {
    let raw: Option<String> = db.conn().query_row("SELECT value FROM settings WHERE key = ?1", [SOURCES], |r| r.get(0)).optional()?;
    let mut map: std::collections::BTreeMap<String, PlanSource> = raw.and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default();
    if source == PlanSource::BuildPlan {
        map.remove(key);
    } else {
        map.insert(key.to_owned(), source);
    }
    db.conn().execute("INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value", params![SOURCES, serde_json::to_string(&map)?])?;
    Ok(())
}

/// What a version is sealed for: its project and time, so a version moved to another row opens as
/// damaged.
fn aad(project: &str, at: u64) -> String {
    format!("{project}|plan|{at}")
}

/// Keeps version `at` of project `project`'s plan, sealed (the newest [`VERSIONS_KEPT`] kept).
pub fn store_version(db: &mut Db, project: &str, at: u64, plan: &BuildPlan) -> Result<()> {
    let plain = serde_json::to_vec(plan)?;
    let sealed = db.seal(Kind::PlanVersion, VERSION_FORMAT, &aad(project, at), &plain)?.to_column();
    let at = i64::try_from(at)?;
    let tx = db.conn().transaction()?;
    tx.execute("INSERT OR REPLACE INTO plan_versions (project, seen_at, hash, plan_sealed) VALUES (?1, ?2, ?3, ?4)", params![project, at, format!("{:016x}", plan_hash(plan)), sealed])?;
    tx.execute(
        "DELETE FROM plan_versions WHERE project = ?1 AND seen_at NOT IN (SELECT seen_at FROM plan_versions WHERE project = ?1 ORDER BY seen_at DESC LIMIT ?2)",
        params![project, VERSIONS_KEPT as i64],
    )?;
    tx.commit()?;
    Ok(())
}

/// The times of project `project`'s kept versions, oldest first.
pub fn version_times(db: &mut Db, project: &str) -> Result<Vec<u64>> {
    let mut stmt = db.conn().prepare("SELECT seen_at FROM plan_versions WHERE project = ?1 ORDER BY seen_at")?;
    let rows = stmt.query_map([project], |r| r.get::<_, i64>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows.into_iter().filter_map(|v| u64::try_from(v).ok()).collect())
}

/// Version `at` of project `project`'s plan, opened (`None`: not kept, or not readable now).
pub fn open_version(db: &mut Db, project: &str, at: u64) -> Result<Option<BuildPlan>> {
    let Ok(at_i) = i64::try_from(at) else { return Ok(None) };
    let col: Option<Vec<u8>> = db.conn().query_row("SELECT plan_sealed FROM plan_versions WHERE project = ?1 AND seen_at = ?2", params![project, at_i], |r| r.get(0)).optional()?;
    let Some(col) = col else { return Ok(None) };
    let Ok(sealed) = Sealed::from_column(&col) else { return Ok(None) };
    let Ok(plain) = db.open_sealed(&sealed, Kind::PlanVersion, VERSION_FORMAT, &aad(project, at)) else { return Ok(None) };
    Ok(serde_json::from_slice(&plain).ok())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use kaava_ipc::plan::{PlanSource, TaskState, VersionSource};
    use serde_json::Value;

    use super::*;

    const PLAN_V1: &str = "# Plan\n\n```json\n{\"title\": \"Offline\", \"phases\": [{\"id\": \"1\", \"name\": \"Storage\"}], \"tasks\": [{\"id\": \"1.1\", \"phase\": \"1\", \"name\": \"Schema\", \"state\": \"working\", \"owner\": \"S02\"}]}\n```\n";
    const PLAN_V2: &str = "# Plan\n\n```json\n{\"title\": \"Offline\", \"phases\": [{\"id\": \"1\", \"name\": \"Storage\"}], \"tasks\": [{\"id\": \"1.1\", \"phase\": \"1\", \"name\": \"Schema\", \"state\": \"done\"}, {\"id\": \"1.2\", \"phase\": \"1\", \"name\": \"Cache\", \"state\": \"not_started\"}]}\n```\n";
    const PLAN_BAD: &str = "# Plan\n\n```json\n{\"title\": \"Offline\", \"phases\": [{\"id\": \"1\" \"name\": \"Storage\"}]}\n```\n";

    fn log() -> GitLog {
        Arc::new(|_: &Path| Some(vec!["abc1234 1795787387 feat: 1.1 the schema".to_owned(), "def5678 1795787300 chore: 11.1 unrelated".to_owned()]))
    }

    /// The `plan` messages sent to `b` so far, as JSON.
    fn plans(b: &Backlog) -> Vec<Value> {
        b.write(usize::MAX).into_iter().filter_map(|t| serde_json::from_str::<Value>(&t).ok()).filter(|v| v["type"] == "plan").collect()
    }

    /// The next `plan` message to `b`, waited for at most 5 s.
    fn next_plan(b: &Backlog) -> Value {
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(v) = plans(b).pop() {
                return v;
            }
            assert!(Instant::now() < until, "no plan message in 5 s");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn states(v: &Value) -> Vec<(String, String)> {
        v["plan"]["tasks"].as_array().unwrap().iter().map(|t| (t["id"].as_str().unwrap().to_owned(), t["state"].as_str().unwrap().to_owned())).collect()
    }

    /// C7, C8, C9 and the versions: the plan read at the watch; a save seen within a second; a bad
    /// save keeps the last good plan and says where; a good one is a new version, kept sealed (no
    /// title in the clear in the database's files) and opened again; the file never written.
    #[test]
    fn the_plan_is_read_kept_on_an_error_and_its_versions_sealed() {
        let dir = tempfile::tempdir().unwrap();
        let (folder, state) = (dir.path().join("proj"), dir.path().join("state"));
        std::fs::create_dir_all(folder.join("docs")).unwrap();
        std::fs::create_dir_all(&state).unwrap();
        let file = folder.join("docs").join("BUILD-PLAN.md");
        std::fs::write(&file, PLAN_V1).unwrap();
        let store = Arc::new(Store::open(&state).unwrap());
        let hub = PlanHub::new(Some(Arc::clone(&store)), log());
        let b = Arc::new(Backlog::new(1 << 20, 1));
        let path = folder.to_string_lossy().into_owned();
        hub.watch(&path, &b).unwrap();
        let v = next_plan(&b);
        assert_eq!((v["file"].as_str(), v["plan"]["title"].as_str(), v["versions"].as_array().unwrap().len()), (Some("docs/BUILD-PLAN.md"), Some("Offline"), 1));
        assert_eq!(v["commits"], serde_json::json!([{"task": "1.1", "commits": [{"hash": "abc1234", "subject": "feat: 1.1 the schema", "at": 1_795_787_387_000u64}]}]));
        assert_eq!(hub.watches(), 1);
        // C7: saved, then seen within a second.
        let t = Instant::now();
        std::fs::write(&file, PLAN_V2).unwrap();
        let v = next_plan(&b);
        assert!(t.elapsed() < Duration::from_secs(1), "{:?}", t.elapsed());
        assert_eq!(states(&v), [("1.1".into(), "done".into()), ("1.2".into(), "not_started".into())]);
        // C8: a bad save keeps the last good plan, with the error's line.
        std::fs::write(&file, PLAN_BAD).unwrap();
        let v = next_plan(&b);
        assert_eq!(states(&v).len(), 2, "a half-parsed board");
        assert_eq!(v["error"]["line"], 4, "{v}");
        let seen = v["seen_at"].as_u64().unwrap();
        assert_eq!(v["versions"].as_array().unwrap().len(), 2, "an error made a version");
        // A second watcher is told what is known at once.
        let b2 = Arc::new(Backlog::new(1 << 20, 1));
        hub.watch(&path, &b2).unwrap();
        assert_eq!(plans(&b2).len(), 1);
        // C9: the plan file as it was written.
        assert_eq!(std::fs::read_to_string(&file).unwrap(), PLAN_BAD);
        // The versions: sealed (no title in the clear anywhere), opened again.
        let k = key_of(&path);
        let times = store.exec(move |db| version_times(db, &k)).unwrap();
        assert_eq!(times.len(), 2);
        assert_eq!(times[1], seen);
        let ServerMsg::PlanVersion { plan: Some(p), .. } = hub.version(&path, times[0], None) else { panic!("version not opened") };
        assert_eq!(p.tasks[0].state, TaskState::Working);
        store.exec(|db| db.mark_clean()).unwrap();
        for f in ["state.db", "state.db-wal"] {
            if let Ok(bytes) = std::fs::read(state.join(f)) {
                assert!(memchr::memmem::find(&bytes, b"Schema").is_none() && memchr::memmem::find(&bytes, b"Offline").is_none(), "a plan in the clear in {f}");
            }
        }
        // The last watcher gone, the watch stops.
        hub.unwatch(&path, &b);
        hub.unwatch(&path, &b2);
        assert_eq!(hub.watches(), 0);
        hub.stop();
    }

    /// No `docs` folder yet: the folder's own entries are watched, and the plan is found once the
    /// lead makes it. The same bytes saved again send nothing.
    #[test]
    fn a_plan_made_later_is_found() {
        let dir = tempfile::tempdir().unwrap();
        let hub = PlanHub::new(None, Arc::new(|_: &Path| None));
        let b = Arc::new(Backlog::new(1 << 20, 1));
        let path = dir.path().to_string_lossy().into_owned();
        hub.watch(&path, &b).unwrap();
        let v = next_plan(&b);
        assert_eq!((v.get("plan"), v.get("file"), v.get("error")), (None, None, None), "{v}");
        std::fs::create_dir(dir.path().join("docs")).unwrap();
        std::fs::write(dir.path().join("docs").join("BUILD-PLAN.md"), PLAN_V1).unwrap();
        let v = next_plan(&b);
        assert_eq!(v["plan"]["title"], "Offline");
        std::fs::write(dir.path().join("docs").join("BUILD-PLAN.md"), PLAN_V1).unwrap();
        std::thread::sleep(DEBOUNCE * 3);
        assert!(plans(&b).is_empty(), "the same plan sent again");
        hub.stop();
    }

    /// Versions expire with the timeline's frames (one day inside the boundary is kept, one past it
    /// goes), and Clear all deletes them; the newest VERSIONS_KEPT per project are kept.
    #[test]
    fn versions_expire_are_cleared_and_capped() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let plan = build_plan::parse_file(PLAN_V1.as_bytes(), true).unwrap();
        let now = crate::agents::claude::clock::now_ms();
        let p = plan.clone();
        let (kept, gone) = store
            .exec(move |db| {
                let days = u64::from(crate::timeline::store::days(db));
                let day = crate::state::expiry::DAY_MS as u64;
                store_version(db, "a", now - (days - 1) * day, &p)?;
                store_version(db, "a", now - (days + 1) * day, &p)?;
                crate::state::expiry::run(db)?;
                let kept = version_times(db, "a")?;
                for i in 0..(VERSIONS_KEPT as u64 + 3) {
                    store_version(db, "b", now - 1000 + i, &p)?;
                }
                let capped = version_times(db, "b")?;
                crate::state::expiry::clear_all(db)?;
                Ok((kept, (capped, version_times(db, "a")?)))
            })
            .unwrap();
        assert_eq!(kept.len(), 1);
        assert_eq!((gone.0.len(), gone.0[0]), (VERSIONS_KEPT, now - 1000 + 3), "the oldest are the ones dropped");
        assert!(gone.1.is_empty(), "Clear all kept a version");
    }

    /// No `docs` yet, and the folder's own files written over and over (a home folder, where Claude
    /// Code writes `.claude.json` many times a minute): Windows sends the watch nothing, so its
    /// thread never wakes. The 4a11aae round's sessions ran in the home folder, and this watch's
    /// thread woke about once every 9 s. A `docs` made later is still found.
    #[test]
    fn a_folder_waiting_for_docs_is_not_woken_by_its_files() {
        let dir = tempfile::tempdir().unwrap();
        let hub = PlanHub::new(None, Arc::new(|_: &Path| None));
        let b = Arc::new(Backlog::new(1 << 20, 1));
        hub.watch(&dir.path().to_string_lossy(), &b).unwrap();
        next_plan(&b);
        let events = || hub.fs().counters().events.load(std::sync::atomic::Ordering::SeqCst);
        let before = events();
        for i in 0..20 {
            std::fs::write(dir.path().join(".claude.json"), format!("{{\"n\": {i}}}")).unwrap();
            std::fs::write(dir.path().join(format!("note-{i}.txt")), "x").unwrap();
        }
        std::thread::sleep(DEBOUNCE * 3);
        assert_eq!(events() - before, 0, "the folder's own files woke its watch");
        std::fs::create_dir(dir.path().join("docs")).unwrap();
        std::fs::write(dir.path().join("docs").join("BUILD-PLAN.md"), PLAN_V1).unwrap();
        assert_eq!(next_plan(&b)["plan"]["title"], "Offline");
        hub.stop();
    }

    /// Another file in `docs` wakes nothing: no read.
    #[test]
    fn another_file_wakes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("docs")).unwrap();
        std::fs::write(dir.path().join("docs").join("BUILD-PLAN.md"), PLAN_V1).unwrap();
        let hub = PlanHub::new(None, Arc::new(|_: &Path| None));
        let b = Arc::new(Backlog::new(1 << 20, 1));
        hub.watch(&dir.path().to_string_lossy(), &b).unwrap();
        next_plan(&b);
        let reads = hub.reads();
        for i in 0..20 {
            std::fs::write(dir.path().join("docs").join(format!("other-{i}.md")), "x").unwrap();
        }
        std::thread::sleep(DEBOUNCE * 3);
        assert_eq!(hub.reads(), reads, "another file's change read the plan");
        hub.stop();
    }

    // ---- M2: the source, the history, a task's files, since when (the controller plan, M2.6-M2.8) ----

    /// A stand-in for git.rs that counts each read.
    #[derive(Default)]
    struct Fake {
        log: Vec<String>,
        hist: Vec<PathCommit>,
        blobs: HashMap<String, Vec<u8>>,
        files: HashMap<String, Vec<NumStat>>,
        calls: Mutex<[u32; 4]>,
    }

    impl Fake {
        fn calls(&self) -> [u32; 4] {
            *self.calls.lock().unwrap()
        }
    }

    impl PlanGit for Fake {
        fn recent(&self, _: &Path) -> Option<Vec<String>> {
            self.calls.lock().unwrap()[0] += 1;
            Some(self.log.clone())
        }
        fn history(&self, _: &Path, path: &str, max: u32) -> Option<Vec<PathCommit>> {
            assert_eq!((path, max), ("docs/BUILD-PLAN.md", HISTORY_GIT_MAX + 1));
            self.calls.lock().unwrap()[1] += 1;
            Some(self.hist.clone())
        }
        fn blobs(&self, _: &Path, ids: &[String], max: usize) -> Option<HashMap<String, Vec<u8>>> {
            assert_eq!(max, HISTORY_BLOB_MAX);
            self.calls.lock().unwrap()[2] += 1;
            Some(ids.iter().filter_map(|i| self.blobs.get(i).map(|b| (i.clone(), b.clone()))).collect())
        }
        fn numstat(&self, _: &Path, rev: &str) -> Option<Vec<NumStat>> {
            self.calls.lock().unwrap()[3] += 1;
            self.files.get(rev).cloned()
        }
    }

    fn id(c: char) -> String {
        c.to_string().repeat(40)
    }

    fn plan_md(tasks: &str) -> String {
        format!("# Plan\n\n```json\n{{\"phases\": [{{\"id\": \"1\", \"name\": \"P\"}}], \"tasks\": [{tasks}]}}\n```\n")
    }

    fn t(id: &str, state: &str) -> String {
        format!("{{\"id\": \"{id}\", \"phase\": \"1\", \"name\": \"N{id}\", \"state\": \"{state}\"}}")
    }

    /// C17 and MC18's sources: the git history read once (one history, one batch of blobs) and only
    /// from before the first seen version; a version that does not parse skipped and counted; a
    /// commit that left the plan as it was is no version; each version's first done tasks; a
    /// scrub's version answered from what was read with no git read; the plan file unchanged.
    #[test]
    fn the_history_is_read_once_and_a_scrub_reads_no_git() {
        let dir = tempfile::tempdir().unwrap();
        let (folder, state) = (dir.path().join("proj"), dir.path().join("state"));
        std::fs::create_dir_all(folder.join("docs")).unwrap();
        std::fs::create_dir_all(&state).unwrap();
        let file = folder.join("docs").join("BUILD-PLAN.md");
        let now_md = plan_md(&[t("1.1", "done"), t("1.2", "done")].join(","));
        std::fs::write(&file, &now_md).unwrap();
        let now = crate::agents::claude::clock::now_ms();
        let secs = |ago: u64| now - ago * 60_000;
        let fake = Arc::new(Fake {
            // Newest first, as git gives it: a commit after Kaava's first sight (left out), one that
            // changed only words, one that does not parse, two good ones, a delete before them.
            hist: vec![
                PathCommit { rev: id('f'), at: now + 60_000, blob: Some(id('6')) },
                PathCommit { rev: id('e'), at: secs(10), blob: Some(id('5')) },
                PathCommit { rev: id('d'), at: secs(20), blob: Some(id('4')) },
                PathCommit { rev: id('c'), at: secs(30), blob: Some(id('3')) },
                PathCommit { rev: id('b'), at: secs(40), blob: Some(id('2')) },
                PathCommit { rev: id('a'), at: secs(50), blob: None },
            ],
            blobs: HashMap::from([
                (id('6'), now_md.clone().into_bytes()),
                (id('5'), format!("Words changed.\n{}", plan_md(&t("1.1", "done"))).into_bytes()),
                (id('4'), b"# Plan\n```json\n{\"phases\": [}\n```\n".to_vec()),
                (id('3'), plan_md(&t("1.1", "done")).into_bytes()),
                (id('2'), plan_md(&t("1.1", "working")).into_bytes()),
            ]),
            ..Fake::default()
        });
        let store = Arc::new(Store::open(&state).unwrap());
        let hub = PlanHub::new(Some(Arc::clone(&store)), fake.clone());
        let b = Arc::new(Backlog::new(1 << 20, 1));
        let path = folder.to_string_lossy().into_owned();
        hub.watch(&path, &b).unwrap();
        next_plan(&b);
        assert_eq!(fake.calls()[1..3], [0, 0], "git history read before a strip asked");
        let ServerMsg::PlanHistory { versions, skipped, more, .. } = hub.history(&path) else { panic!("no history") };
        let got: Vec<(VersionSource, Option<String>, Vec<String>)> = versions.iter().map(|v| (v.source, v.rev.clone(), v.done.clone())).collect();
        assert_eq!(got, [(VersionSource::GitHistory, Some(id('b')), vec![]), (VersionSource::GitHistory, Some(id('c')), vec!["1.1".to_owned()]), (VersionSource::Seen, None, vec!["1.2".to_owned()])]);
        assert_eq!((skipped, more), (1, false));
        assert!(versions.windows(2).all(|w| w[0].at <= w[1].at), "oldest first");
        assert_eq!(hub.git_parses(), 5, "each blob read, parsed once");
        // Again (the strip opened again): nothing read again.
        let again = hub.history(&path);
        assert_eq!((fake.calls()[1..3].to_vec(), hub.git_parses()), (vec![1, 1], 5));
        assert!(matches!(again, ServerMsg::PlanHistory { versions: v, .. } if v.len() == 3));
        // A scrub to a git version: its plan, with no git read and no parse.
        let ServerMsg::PlanVersion { plan: Some(p), rev, .. } = hub.version(&path, secs(40), Some(id('b'))) else { panic!("no git version") };
        assert_eq!((p.tasks[0].state, rev), (TaskState::Working, Some(id('b'))));
        let ServerMsg::PlanVersion { plan: None, .. } = hub.version(&path, 1, Some(id('9'))) else { panic!("a version invented") };
        assert_eq!((fake.calls()[1..3].to_vec(), hub.git_parses()), (vec![1, 1], 5));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), now_md, "C9");
        // A folder not watched has no history (and reads no git).
        assert!(matches!(hub.history("C:\\not\\watched"), ServerMsg::PlanHistory { versions: v, .. } if v.is_empty()));
        assert_eq!(fake.calls()[1], 1);
        hub.stop();
    }

    /// Past HISTORY_GIT_MAX commits the history says `more`; a version over the blob cap (left out
    /// by git.rs's batch) is skipped and counted, never guessed.
    #[test]
    fn a_long_history_says_more_and_a_missing_blob_is_skipped() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("docs")).unwrap();
        std::fs::write(dir.path().join("docs").join("BUILD-PLAN.md"), plan_md(&t("1", "done"))).unwrap();
        let hist: Vec<PathCommit> = (0..=HISTORY_GIT_MAX).map(|i| PathCommit { rev: format!("{i:040x}"), at: 1000 + u64::from(HISTORY_GIT_MAX - i), blob: Some(format!("{:040x}", 1000 + i)) }).collect();
        let blobs = HashMap::from([(format!("{:040x}", 1000), plan_md(&t("1", "working")).into_bytes())]);
        let fake = Arc::new(Fake { hist, blobs, ..Fake::default() });
        let hub = PlanHub::new(None, fake.clone());
        let b = Arc::new(Backlog::new(1 << 20, 1));
        let path = dir.path().to_string_lossy().into_owned();
        hub.watch(&path, &b).unwrap();
        next_plan(&b);
        let ServerMsg::PlanHistory { versions, skipped, more, .. } = hub.history(&path) else { panic!() };
        assert!(more);
        assert_eq!(skipped, HISTORY_GIT_MAX - 1, "every commit kept but the one whose blob came back");
        assert_eq!(versions.iter().filter(|v| v.source == VersionSource::GitHistory).count(), 1);
        hub.stop();
    }

    /// M2.8: Kaava's own plans read from `docs\plans\` once the source is set; only `.md` names wake
    /// a read; the source kept in the store for the next run; each source keeps its own versions;
    /// no git history is read for it.
    #[test]
    fn kaava_plans_are_a_source_of_their_own() {
        let dir = tempfile::tempdir().unwrap();
        let (folder, state) = (dir.path().join("proj"), dir.path().join("state"));
        let plans = folder.join("docs").join("plans");
        std::fs::create_dir_all(&plans).unwrap();
        std::fs::create_dir_all(&state).unwrap();
        std::fs::write(folder.join("docs").join("BUILD-PLAN.md"), PLAN_V1).unwrap();
        std::fs::write(plans.join("2026-11-27-a.md"), "# A\n### Task 1: one\n**As built:** yes\n### Task 2: two\n").unwrap();
        let store = Arc::new(Store::open(&state).unwrap());
        let fake = Arc::new(Fake::default());
        let hub = PlanHub::new(Some(Arc::clone(&store)), fake.clone());
        let b = Arc::new(Backlog::new(1 << 20, 1));
        let path = folder.to_string_lossy().into_owned();
        hub.watch(&path, &b).unwrap();
        let v = next_plan(&b);
        assert_eq!((v["source"].as_str(), v["plan"]["title"].as_str()), (Some("build_plan"), Some("Offline")));
        hub.set_source(&path, PlanSource::KaavaPlans).unwrap();
        let v = next_plan(&b);
        assert_eq!((v["source"].as_str(), v["file"].as_str()), (Some("kaava_plans"), Some("docs/plans")));
        assert_eq!(states(&v), [("1".into(), "done".into()), ("2".into(), "not_started".into())]);
        assert_eq!(v["versions"].as_array().unwrap().len(), 1, "the plan file's version is not Kaava's plans'");
        // Another file in docs\plans\ wakes nothing; a plan's change is read.
        let reads = hub.reads();
        for i in 0..10 {
            std::fs::write(plans.join(format!("notes-{i}.txt")), "x").unwrap();
        }
        std::thread::sleep(DEBOUNCE * 3);
        assert_eq!(hub.reads(), reads, "a .txt woke a read");
        std::fs::write(plans.join("2026-11-27-a.md"), "# A\n### Task 1: one\n**As built:** yes\n### Task 2: two\n**As built:** too\n").unwrap();
        let v = next_plan(&b);
        assert_eq!(states(&v), [("1".into(), "done".into()), ("2".into(), "done".into())]);
        // No git history for Kaava's plans.
        assert!(matches!(hub.history(&path), ServerMsg::PlanHistory { versions: ref vs, .. } if vs.iter().all(|x| x.source == VersionSource::Seen)));
        assert_eq!(fake.calls()[1], 0);
        hub.stop();
        // The next run reads the same source (kept in the store), with its own two versions.
        std::thread::sleep(Duration::from_millis(50));
        let hub = PlanHub::new(Some(Arc::clone(&store)), fake.clone());
        let b = Arc::new(Backlog::new(1 << 20, 1));
        hub.watch(&path, &b).unwrap();
        let v = next_plan(&b);
        assert_eq!((v["source"].as_str(), v["versions"].as_array().unwrap().len()), (Some("kaava_plans"), 2));
        // Back to the plan file: its own version, not Kaava's plans'.
        hub.set_source(&path, PlanSource::BuildPlan).unwrap();
        let v = next_plan(&b);
        assert_eq!((v["plan"]["title"].as_str(), v["versions"].as_array().unwrap().len()), (Some("Offline"), 1));
        assert!(hub.set_source("C:\\not\\watched", PlanSource::KaavaPlans).is_err());
        hub.stop();
    }

    /// M2.7: since when each task's state has been what it is, across versions (kept for a state
    /// that stayed, moved on for one that changed or a task that came); a task's files read only
    /// when asked, cached by commit, summed per file; an abbreviated id never given to git; a plan
    /// read reads no files.
    #[test]
    fn since_moves_with_a_state_and_a_tasks_files_are_read_when_asked() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("docs")).unwrap();
        let file = dir.path().join("docs").join("BUILD-PLAN.md");
        std::fs::write(&file, plan_md(&t("1.1", "working"))).unwrap();
        let stat = |p: &str, a: Option<u32>, r: Option<u32>| NumStat { path: p.into(), added: a, removed: r, ..NumStat::default() };
        let fake = Arc::new(Fake {
            log: vec![format!("{} 1795787387 feat: 1.1 cache", id('a')), format!("{} 1795787300 fix: 1.1 again", id('b')), "abc1234 1795787200 old: 1.1".to_owned(), format!("{} 1795787100 not this one", id('c'))],
            files: HashMap::from([(id('a'), vec![stat("src/cache.rs", Some(10), Some(2)), stat("logo.png", None, None)]), (id('b'), vec![stat("src/cache.rs", Some(5), Some(1)), stat("README.md", Some(1), Some(0))])]),
            ..Fake::default()
        });
        let hub = PlanHub::new(None, fake.clone());
        let b = Arc::new(Backlog::new(1 << 20, 1));
        let path = dir.path().to_string_lossy().into_owned();
        hub.watch(&path, &b).unwrap();
        let v1 = next_plan(&b);
        let at1 = v1["seen_at"].as_u64().unwrap();
        assert_eq!(v1["changed"], serde_json::json!([{"task": "1.1", "at": at1}]));
        std::fs::write(&file, plan_md(&[t("1.1", "done"), t("1.2", "not_started")].join(","))).unwrap();
        let v2 = next_plan(&b);
        let at2 = v2["seen_at"].as_u64().unwrap();
        assert!(at2 > at1);
        assert_eq!(v2["changed"], serde_json::json!([{"task": "1.1", "at": at2}, {"task": "1.2", "at": at2}]));
        std::fs::write(&file, plan_md(&[t("1.1", "done"), t("1.2", "working")].join(","))).unwrap();
        let v3 = next_plan(&b);
        let at3 = v3["seen_at"].as_u64().unwrap();
        assert_eq!(v3["changed"], serde_json::json!([{"task": "1.1", "at": at2}, {"task": "1.2", "at": at3}]), "a state that stayed keeps its time");
        assert_eq!(fake.calls()[3], 0, "files read at a plan read");
        let ServerMsg::PlanTaskFiles { files, commits, unread, more, .. } = hub.task_files(&path, "1.1") else { panic!() };
        assert_eq!((commits, unread, more), (3, 1, 0));
        let got: Vec<(&str, Option<u32>, Option<u32>, u32)> = files.iter().map(|f| (f.path.as_str(), f.added, f.removed, f.commits)).collect();
        assert_eq!(got, [("src/cache.rs", Some(15), Some(3), 2), ("README.md", Some(1), Some(0), 1), ("logo.png", None, None, 1)]);
        assert_eq!(fake.calls()[3], 2, "the abbreviated id was given to git");
        hub.task_files(&path, "1.1");
        assert_eq!(fake.calls()[3], 2, "a commit's files read twice");
        assert!(matches!(hub.task_files(&path, "9.9"), ServerMsg::PlanTaskFiles { commits: 0, ref files, .. } if files.is_empty()));
        hub.stop();
    }

    /// Loaded at start, a version's tasks are known since its own time (never earlier).
    #[test]
    fn since_at_start_is_the_kept_versions_time() {
        let dir = tempfile::tempdir().unwrap();
        let (folder, state) = (dir.path().join("proj"), dir.path().join("state"));
        std::fs::create_dir_all(folder.join("docs")).unwrap();
        std::fs::create_dir_all(&state).unwrap();
        std::fs::write(folder.join("docs").join("BUILD-PLAN.md"), PLAN_V2).unwrap();
        let store = Arc::new(Store::open(&state).unwrap());
        let plan = build_plan::parse_file(PLAN_V2.as_bytes(), true).unwrap();
        let k = key_of(&folder.to_string_lossy());
        store.exec(move |db| store_version(db, &k, 1_000, &plan)).unwrap();
        let hub = PlanHub::new(Some(store), Arc::new(|_: &Path| None));
        let b = Arc::new(Backlog::new(1 << 20, 1));
        hub.watch(&folder.to_string_lossy(), &b).unwrap();
        let v = next_plan(&b);
        assert_eq!((v["seen_at"].as_u64(), v["changed"].clone()), (Some(1_000), serde_json::json!([{"task": "1.1", "at": 1000}, {"task": "1.2", "at": 1000}])));
        hub.stop();
    }}
