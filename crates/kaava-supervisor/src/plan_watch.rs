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

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, OnceLock, Weak},
    time::{Duration, Instant},
};

use anyhow::Result;
use kaava_ipc::{
    ServerMsg,
    plan::{BuildPlan, MAX_WATCHED_PLANS, PlanError, TaskCommits},
};
use rusqlite::{OptionalExtension, params};

use crate::{
    backlog::Backlog,
    build_plan,
    git::{self, Call},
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

/// A change bit: a plan file changed.
const PLAN: u32 = 1;
/// A change bit: the folder's `docs` folder came (or went).
const DOCS: u32 = 2;

/// How the hub reads a folder's recent commits (`<hash> <subject>` lines, newest first): git.rs, or
/// a test's stand-in.
pub type GitLog = Arc<dyn Fn(&Path) -> Option<Vec<String>> + Send + Sync>;

/// The key a folder is known by: as Windows compares paths.
pub fn key_of(folder: &str) -> String {
    let mut k = folder.trim().replace('/', "\\").to_lowercase();
    while k.len() > 3 && k.ends_with('\\') {
        k.pop();
    }
    k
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
}

impl Watched {
    fn msg(&self) -> ServerMsg {
        ServerMsg::Plan {
            path: self.path.clone(),
            file: self.file.map(str::to_owned),
            plan: self.good.as_ref().map(|(p, _, _)| Box::new(p.clone())),
            error: self.error.clone(),
            seen_at: self.good.as_ref().map(|g| g.1),
            versions: self.versions.clone(),
            commits: self.commits.clone(),
        }
    }
}

#[derive(Default)]
struct HubState {
    plans: HashMap<String, Watched>,
    thread: bool,
    stop: bool,
    /// Reads done (a test's counter).
    reads: u64,
}

/// A read due: the folder's key and path, whether its watch is to be made again, and the old watch.
type Due = (String, PathBuf, bool, Option<(WatchId, bool)>);

/// The plan files' watch (see the module docs). One per server.
pub struct PlanHub {
    me: Weak<PlanHub>,
    st: Mutex<HubState>,
    wake: Condvar,
    fs: OnceLock<Arc<FsWatcher>>,
    store: Option<Arc<Store>>,
    git: GitLog,
}

/// git.rs's recent commits of `folder`'s repository.
pub fn git_log(folder: &Path) -> Option<Vec<String>> {
    git::read(folder, &Call::LogRecent { max: LOG_MAX })
}

impl PlanHub {
    pub fn new(store: Option<Arc<Store>>, git: GitLog) -> Arc<Self> {
        Arc::new_cyclic(|me| PlanHub { me: me.clone(), st: Mutex::default(), wake: Condvar::new(), fs: OnceLock::new(), store, git })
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

    /// The answer to `plan_version`: version `at` of folder `path`'s plan, opened from the store.
    pub fn version(&self, path: &str, at: u64) -> ServerMsg {
        let key = key_of(path);
        let plan = self.store.as_ref().and_then(|s| s.exec(move |db| open_version(db, &key, at)).ok().flatten());
        ServerMsg::PlanVersion { path: path.to_owned(), at, plan: plan.map(Box::new) }
    }

    /// Plan files read so far (tests).
    pub fn reads(&self) -> u64 {
        self.st.lock().unwrap().reads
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
                    due.push((k.clone(), w.folder.clone(), rearm, if rearm { w.watch.take() } else { None }));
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
        for (key, folder, rearm, old) in due {
            if rearm {
                if let Some((id, _)) = old {
                    self.fs().remove(id);
                }
                let armed = self.arm(&key, &folder);
                let mut st = self.st.lock().unwrap();
                match st.plans.get_mut(&key) {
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
            self.read(&key, &folder);
        }
        true
    }

    /// The folder's watch: on `docs\`'s own entries, or (no `docs\` yet) on the folder's.
    fn arm(&self, key: &str, folder: &Path) -> Option<(WatchId, bool)> {
        let opts = Options { recursive: false, buffer: Some(4096), ..Options::default() };
        let me = self.me.clone();
        let k = key.to_owned();
        let on = move |bits| {
            if let Some(h) = me.upgrade() {
                h.changed(&k, bits);
            }
        };
        let docs = folder.join("docs");
        let names: Vec<String> = build_plan::PLAN_FILES.iter().map(|f| f.trim_start_matches("docs/").to_ascii_lowercase()).collect();
        if docs.is_dir() {
            let on2 = on.clone();
            let classify = Box::new(move |rel: &str| if names.iter().any(|n| rel.eq_ignore_ascii_case(n)) { PLAN } else { 0 });
            if let Ok(id) = self.fs().add_with(&docs, opts, classify, Box::new(on2)) {
                return Some((id, true));
            }
        }
        // Waiting for `docs\` to appear: a folder's names only, so the folder's own files (a home
        // folder's, written many times a minute by the tools there) wake nothing.
        let classify = Box::new(|rel: &str| if rel.eq_ignore_ascii_case("docs") { DOCS } else { 0 });
        self.fs().add_with(folder, Options { folders_only: true, ..opts }, classify, Box::new(on)).ok().map(|id| (id, false))
    }

    /// Reads folder `key`'s plan file and tells its watchers what changed.
    fn read(&self, key: &str, folder: &Path) {
        let found = build_plan::PLAN_FILES.iter().enumerate().find_map(|(i, rel)| {
            let p = folder.join(rel);
            let meta = std::fs::metadata(&p).ok().filter(|m| m.is_file())?;
            Some((i, *rel, p, meta.len()))
        });
        let read = found.map(|(i, rel, p, len)| {
            let bytes = if len > build_plan::FILE_MAX { Err(PlanError { line: None, message: format!("the plan file is over {} MiB", build_plan::FILE_MAX >> 20) }) } else { std::fs::read(&p).map_err(|e| PlanError { line: None, message: format!("the plan file can't be read: {e}") }) };
            (rel, bytes.as_ref().map(|b| fnv(b)).ok(), bytes.and_then(|b| build_plan::parse_file(&b, i == 0)))
        });
        let file_hash = read.as_ref().map(|r| r.1.unwrap_or(0));
        let first = {
            let mut st = self.st.lock().unwrap();
            st.reads += 1;
            match st.plans.get(key) {
                None => return,
                Some(w) if w.file_hash == Some(file_hash) => return,
                Some(w) => w.file_hash.is_none(),
            }
        };
        // The versions kept before, and the last of them (the first read of this folder only): the
        // last good plan until the file reads whole.
        let mut stored: (Vec<u64>, Option<BuildPlan>) = (Vec::new(), None);
        if first && let Some(s) = &self.store {
            let k = key.to_owned();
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
            Some((_, Ok(plan))) if !plan.tasks.is_empty() => (self.git)(folder).map(|log| build_plan::commits_for(plan, &log)).unwrap_or_default(),
            _ => Vec::new(),
        };
        let mut st = self.st.lock().unwrap();
        let store = self.store.clone();
        let Some(w) = st.plans.get_mut(key) else { return };
        w.file_hash = Some(file_hash);
        if first && !stored.0.is_empty() {
            if let (Some(p), Some(&at)) = (stored.1, stored.0.last()) {
                let h = plan_hash(&p);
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
                    if let Some(s) = &store {
                        let (k, p) = (key.to_owned(), plan.clone());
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
    }
}

/// FNV-1a of `bytes`.
fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

/// A plan's hash, of its parsed form (a change of spacing in the file is no new version).
pub fn plan_hash(plan: &BuildPlan) -> u64 {
    fnv(&serde_json::to_vec(plan).unwrap_or_default())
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

    use kaava_ipc::plan::TaskState;
    use serde_json::Value;

    use super::*;

    const PLAN_V1: &str = "# Plan\n\n```json\n{\"title\": \"Offline\", \"phases\": [{\"id\": \"1\", \"name\": \"Storage\"}], \"tasks\": [{\"id\": \"1.1\", \"phase\": \"1\", \"name\": \"Schema\", \"state\": \"working\", \"owner\": \"S02\"}]}\n```\n";
    const PLAN_V2: &str = "# Plan\n\n```json\n{\"title\": \"Offline\", \"phases\": [{\"id\": \"1\", \"name\": \"Storage\"}], \"tasks\": [{\"id\": \"1.1\", \"phase\": \"1\", \"name\": \"Schema\", \"state\": \"done\"}, {\"id\": \"1.2\", \"phase\": \"1\", \"name\": \"Cache\", \"state\": \"not_started\"}]}\n```\n";
    const PLAN_BAD: &str = "# Plan\n\n```json\n{\"title\": \"Offline\", \"phases\": [{\"id\": \"1\" \"name\": \"Storage\"}]}\n```\n";

    fn log() -> GitLog {
        Arc::new(|_: &Path| Some(vec!["abc1234 feat: 1.1 the schema".to_owned(), "def5678 chore: 11.1 unrelated".to_owned()]))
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
        assert_eq!(v["commits"], serde_json::json!([{"task": "1.1", "commits": [{"hash": "abc1234", "subject": "feat: 1.1 the schema"}]}]));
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
        let ServerMsg::PlanVersion { plan: Some(p), .. } = hub.version(&path, times[0]) else { panic!("version not opened") };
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
}
