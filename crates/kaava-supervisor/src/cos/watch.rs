//! The Chief of Staff folder's watch and the `cos` messages (the Chief of Staff plan, §5; CS5,
//! CS7, CS9): each project a client watches has its folder read when one of its files changes,
//! read-only, and the result sent to its watchers.
//!
//! - **Never recursive:** one watch per folder the readers look in (the folder, each goal and its
//!   `tickets\`, `reports\`, `reviews\`, `spec-revs\` and `changes\`, `log\`, `log\retros\`,
//!   `context\`, and the change-request plan's `mockups\` and `shots\`), each on its own entries;
//!   only `.md` and `.jsonl` names (and in `mockups\` and `shots\` an image's or HTML file's name:
//!   its header only is read) wake a read, and a folder's name coming or going
//!   re-arms the watches. Until the folder exists, its nearest existing parent's folder names are
//!   watched for it to appear. `docs\`'s plan file names wake a read too (the plan's tickets).
//! - **Coalesced, at most 2 a second:** a change arms a build [`SETTLE`] later, never sooner than
//!   [`MIN_GAP`] after the last one. One thread, which waits with no deadline while nothing is due:
//!   an idle folder costs nothing (CS5: no timer; lateness is computed when a message is built).
//! - **HEAD:** the repo watcher's change of a project's worktree ([`CosHub::repo_changed`]) arms a
//!   build, so the pack's freshness follows HEAD (one `diff-tree` per pack rev and HEAD: CS7).
//! - **A lead in its own worktree** (the E2E fixes, 2026-11-28; `cos::roots`): when a lead tab the
//!   client names works in a worktree of the project (`claude --worktree`), the plan and the folder
//!   are read, and watched, at the project's place in that worktree ([`Watched::root`]), where the
//!   lead writes them; the settings stay the project's. Read-only, the same watches, 0 idle wakeups.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, OnceLock, Weak},
    time::{Duration, Instant},
};

use anyhow::Result;
use kaava_ipc::{
    ServerMsg, SessionId,
    cos::{CosLeadTab, CosState, MAX_LEAD_TABS, MAX_WATCHED_COS},
    plan::BuildPlan,
};

use super::{Cache, CosGit, Inputs, reports::TabState};
use crate::{
    backlog::Backlog,
    build_plan,
    plan_watch::key_of,
    repo::fs_watch::{FsWatcher, GONE, OVERFLOW, Options, WatchId},
    state::{Store, cos::Settings},
};

/// From a change to its build.
pub const SETTLE: Duration = Duration::from_millis(100);
/// The least time between two builds of one project: 2 a second at most.
pub const MIN_GAP: Duration = Duration::from_millis(500);

/// A build due: the project's key, its folder, where it is read (a lead's worktree), whether its
/// watches are made again, and the old ones.
type Due = (String, PathBuf, Option<PathBuf>, bool, Vec<WatchId>);

/// The build starts kept for the tests.
const STARTS_KEPT: usize = 64;

/// When a change at `now` makes the next build due, given the one already due and when the last
/// build began: [`SETTLE`] from now, never sooner than [`MIN_GAP`] after that start, and never later
/// than one already due (which stays due).
pub fn next_due(now: Instant, due: Option<Instant>, last_start: Option<Instant>) -> Instant {
    let at = (now + SETTLE).max(last_start.map_or(now, |l| l + MIN_GAP));
    due.map_or(at, |d| d.min(at).max(now))
}

/// A change bit: a file the readers read changed.
const FILE: u32 = 1;
/// A change bit: a folder came or went (the watches are made again).
const DIRS: u32 = 2;

/// The tabs' states, as the session manager knows them: `(id, state)`, a gone tab missing.
pub type TabsFn = Arc<dyn Fn() -> Vec<(SessionId, TabState)> + Send + Sync>;

/// Told a project's key and when both its goal's reviews were last written, each read whole (the
/// playbook runner's `reviews_read` fact).
pub type ReviewsFn = Arc<dyn Fn(&str, u64) + Send + Sync>;

/// The folder to read project `project` in, given its leads' tabs: the project's place in the first
/// lead tab's own worktree that has one (`cos::roots::worktree_root`), or none (the project itself).
pub type RootsFn = Arc<dyn Fn(&Path, &[CosLeadTab]) -> Option<PathBuf> + Send + Sync>;

struct Watched {
    project: PathBuf,
    /// Where the plan and the folder are read: a lead's worktree (none: `project`).
    root: Option<PathBuf>,
    listeners: Vec<(Arc<Backlog>, Vec<CosLeadTab>)>,
    watches: Vec<WatchId>,
    /// When the next build is due.
    due: Option<Instant>,
    rearm: bool,
    /// When the last build began: the next is never sooner than [`MIN_GAP`] after it, however long
    /// that build took (a change during a slow build waits its turn too).
    last_built: Option<Instant>,
    cache: Cache,
    /// Runs already recorded (by their id).
    recorded: Vec<String>,
    /// The last `inbox_state` sent had entries (an empty one is sent only after one that had).
    inbox_held: bool,
}

#[derive(Default)]
struct HubState {
    projects: HashMap<String, Watched>,
    thread: bool,
    stop: bool,
    /// Builds done (the tests' counter).
    builds: u64,
    /// When the last builds began (the tests' record, the newest [`STARTS_KEPT`]).
    starts: Vec<Instant>,
    /// Every lead tab a watch named in this run, and the conversations they were linked to (E2E
    /// run 4): an ended lead, or one resumed in another tab, is still its goal's lead for its review
    /// after the watch names another tab, or none (each bounded: [`KNOWN_MAX`]).
    known_tabs: Vec<SessionId>,
    /// `(project key, conversation)`.
    known_convs: Vec<(String, String)>,
}

/// How many lead tabs and conversations are remembered (the oldest dropped first).
const KNOWN_MAX: usize = 64;

fn remember<T: PartialEq>(list: &mut Vec<T>, v: T) {
    if !list.contains(&v) {
        if list.len() >= KNOWN_MAX {
            list.remove(0);
        }
        list.push(v);
    }
}

/// The Chief of Staff folders' watch (see the module docs). One per server.
pub struct CosHub {
    me: Weak<CosHub>,
    st: Mutex<HubState>,
    wake: Condvar,
    fs: OnceLock<Arc<FsWatcher>>,
    store: Option<Arc<Store>>,
    git: Arc<dyn CosGit>,
    tabs: OnceLock<TabsFn>,
    reviews: OnceLock<ReviewsFn>,
    roots: OnceLock<RootsFn>,
    /// The inbox (the change-request plan, §3.6): each build confirms the lead's copies of staged
    /// files, and its watchers get the project's `inbox_state` after its `cos`.
    mockups: OnceLock<Arc<crate::mockups::Hub>>,
}

/// The project's plan, read now (its first plan file that parses), or none.
fn plan_of(project: &Path) -> Option<BuildPlan> {
    for rel in build_plan::PLAN_FILES {
        let p = project.join(rel.replace('/', "\\"));
        let Ok(meta) = std::fs::metadata(&p) else { continue };
        if meta.len() > build_plan::FILE_MAX {
            return None;
        }
        let bytes = std::fs::read(&p).ok()?;
        return build_plan::parse_file(&bytes, rel.ends_with(".md")).ok();
    }
    None
}

/// When a goal's two reviews (Standards and Spec) were last written, both there and each block read
/// whole: the newest such goal's.
pub fn reviews_at(goals: &[kaava_ipc::cos::CosGoal]) -> Option<u64> {
    let whole = |r: &Option<kaava_ipc::cos::CosReview>| r.as_ref().filter(|r| r.error.is_none()).map(|r| r.at.unwrap_or(0));
    goals.iter().filter_map(|g| Some(whole(&g.reviews.standards)?.max(whole(&g.reviews.spec)?))).max()
}

impl CosHub {
    pub fn new(store: Option<Arc<Store>>, git: Arc<dyn CosGit>) -> Arc<Self> {
        Arc::new_cyclic(|me| CosHub { me: me.clone(), st: Mutex::default(), wake: Condvar::new(), fs: OnceLock::new(), store, git, tabs: OnceLock::new(), reviews: OnceLock::new(), roots: OnceLock::new(), mockups: OnceLock::new() })
    }

    /// From now on, each build confirms the inbox's copies and sends its state (set once).
    pub fn use_mockups(&self, hub: Arc<crate::mockups::Hub>) {
        let _ = self.mockups.set(hub);
    }

    /// From now on, where a watched project is read comes from `roots` (set once).
    pub fn use_roots(&self, roots: RootsFn) {
        let _ = self.roots.set(roots);
    }

    /// Where `project` is read now (tests: its lead's worktree, or none).
    pub fn root_of(&self, project: &str) -> Option<PathBuf> {
        self.st.lock().unwrap().projects.get(&key_of(project)).and_then(|w| w.root.clone())
    }

    /// From now on, a lead's tab state comes from `tabs` (set once).
    pub fn use_tabs(&self, tabs: TabsFn) {
        let _ = self.tabs.set(tabs);
    }

    /// From now on, each build whose goal has both reviews read whole tells `reviews` (set once).
    pub fn on_reviews(&self, reviews: ReviewsFn) {
        let _ = self.reviews.set(reviews);
    }

    fn fs(&self) -> &Arc<FsWatcher> {
        self.fs.get_or_init(|| Arc::new(FsWatcher::named("fs-watch-cos")))
    }

    fn settings(&self, key: &str) -> (Settings, Vec<String>, Vec<kaava_ipc::cos::LeewayEffect>, Vec<kaava_ipc::cos::Offer>, Vec<String>) {
        let Some(s) = &self.store else { return (Settings::default(), vec![], vec![], vec![], vec![]) };
        let k = key.to_owned();
        s.exec(move |db| Ok((crate::state::cos::settings(db, &k)?, crate::state::cos::hidden(db, &k)?, crate::state::cos::effect(db, &k)?, super::ledger::offers(&super::ledger::rows(db, &k)?), crate::state::cos::goals(db, &k)?))).unwrap_or_default()
    }

    /// Builds project `project`'s state with `cache` and the leads `leads` (and records the runs it
    /// finds that `recorded` doesn't hold), read in `root` (a lead's worktree) when there is one.
    fn build_with(&self, key: &str, project: &Path, root: Option<&Path>, leads: &[CosLeadTab], cache: &mut Cache, recorded: &mut Vec<String>) -> CosState {
        let (settings, hidden, effect, routing, mut known) = self.settings(key);
        let at = root.unwrap_or(project);
        let plan = plan_of(at);
        let tabs: Vec<(SessionId, TabState)> = self.tabs.get().map(|f| f()).unwrap_or_default();
        let tab = |id: SessionId| Some(tabs.iter().find(|(i, _)| *i == id).map_or(TabState::Ended, |(_, s)| *s));
        let inputs = Inputs { project: at, settings: &settings, plan: plan.as_ref(), leads, tab: &tab, now: crate::agents::clock::now_ms(), hidden: &hidden, effect, git: self.git.as_ref(), routing };
        // Kaava's first hashes of the frozen spec revisions, once per cache (CM-A2).
        if !cache.spec_known_loaded {
            cache.spec_known_loaded = true;
            if let Some(s) = &self.store {
                let k = key.to_owned();
                cache.spec_known = s.exec(move |db| crate::state::mockups::spec_revs(db, &k)).unwrap_or_default();
            }
        }
        // And the look history (CM-A3).
        if !cache.look_loaded {
            cache.look_loaded = true;
            if let Some(s) = &self.store {
                let k = key.to_owned();
                cache.look_known = s.exec(move |db| crate::state::mockups::look_rows(db, &k)).unwrap_or_default();
            }
        }
        let (mut state, runs) = super::build(&inputs, cache);
        let looks = std::mem::take(&mut cache.look_seen);
        if !looks.is_empty()
            && let Some(s) = &self.store
        {
            let k = key.to_owned();
            s.submit(move |db| {
                if let Err(e) = crate::state::mockups::note_look(db, &k, &looks) {
                    eprintln!("a look history row was not noted: {e:#}");
                }
            });
        }
        let seen = std::mem::take(&mut cache.spec_seen);
        if !seen.is_empty()
            && let Some(s) = &self.store
        {
            let k = key.to_owned();
            s.submit(move |db| {
                if let Err(e) = crate::state::mockups::note_spec_revs(db, &k, &seen) {
                    eprintln!("a frozen spec revision was not noted: {e:#}");
                }
            });
        }
        // Part S: the spawns the new report lines named, into the routing ledger (one row each).
        let rows = std::mem::take(&mut cache.ledger);
        if !rows.is_empty()
            && let Some(s) = &self.store
        {
            let k = key.to_owned();
            s.submit(move |db| {
                if let Err(e) = super::ledger::record(db, &k, &rows) {
                    eprintln!("the routing ledger was not written: {e:#}");
                }
            });
        }
        // The goals read here that Kaava had not recorded (E2E run 4: "first run" is from its record).
        let new: Vec<String> = state.goals.iter().map(|g| g.slug.clone()).filter(|g| !known.contains(g)).collect();
        if !new.is_empty()
            && let Some(s) = &self.store
        {
            let (k, slugs) = (key.to_owned(), new.clone());
            s.submit(move |db| {
                if let Err(e) = crate::state::cos::note_goals(db, &k, &slugs) {
                    eprintln!("a Chief of Staff goal was not noted: {e:#}");
                }
            });
        }
        known.extend(new);
        state.known_goals = known;
        // The project's own message, saying where it was read.
        state.project = project.to_string_lossy().into_owned();
        state.root = root.map(|r| r.to_string_lossy().into_owned());
        if let (Some(f), Some(at)) = (self.reviews.get(), reviews_at(&state.goals)) {
            f(key, at);
        }
        for r in runs {
            if recorded.contains(&r.run) {
                continue;
            }
            recorded.push(r.run.clone());
            if let Some(s) = &self.store {
                let k = key.to_owned();
                s.submit(move |db| {
                    if let Err(e) = crate::state::cos::record_run(db, &k, &r) {
                        eprintln!("a Chief of Staff run was not recorded: {e:#}");
                    }
                });
            }
        }
        state
    }

    /// [`kaava_ipc::ClientMsg::CosFolder`]: the folder as it stands, once (nothing kept).
    pub fn once(&self, project: &str) -> ServerMsg {
        let p = PathBuf::from(project);
        let mut cache = Cache::default();
        let mut recorded = Vec::new();
        ServerMsg::Cos { cos: Box::new(self.build_with(&key_of(project), &p, None, &[], &mut cache, &mut recorded)) }
    }

    /// `backlog` watches project `project`'s folder from now on (`leads`: its leads' tabs): sent
    /// what it holds now, and each change. Sent again, it replaces `leads`. An error past
    /// [`MAX_WATCHED_COS`] projects for one connection.
    pub fn watch(&self, project: &str, leads: Vec<CosLeadTab>, backlog: &Arc<Backlog>) -> Result<()> {
        anyhow::ensure!(Path::new(project).is_absolute(), "watch_cos: not an absolute folder");
        anyhow::ensure!(leads.len() <= MAX_LEAD_TABS, "watch_cos: {MAX_LEAD_TABS} leads at most");
        let key = key_of(project);
        self.prune();
        // Where its lead writes (no lock held: the session manager is asked).
        let root = self.roots.get().and_then(|f| f(Path::new(project), &leads));
        let mut st = self.st.lock().unwrap();
        for l in &leads {
            remember(&mut st.known_tabs, l.session_id);
        }
        let mine = st.projects.values().filter(|w| w.listeners.iter().any(|(b, _)| Arc::ptr_eq(b, backlog))).count();
        let now = Instant::now();
        match st.projects.get_mut(&key) {
            Some(w) => {
                match w.listeners.iter_mut().find(|(b, _)| Arc::ptr_eq(b, backlog)) {
                    Some(l) => l.1 = leads,
                    None => {
                        anyhow::ensure!(mine < MAX_WATCHED_COS, "watch_cos: {MAX_WATCHED_COS} projects at most");
                        w.listeners.push((Arc::clone(backlog), leads));
                    }
                }
                if w.root != root {
                    // Read somewhere else now: the watches are made there.
                    w.root = root;
                    w.rearm = true;
                }
                w.due = Some(now);
            }
            None => {
                anyhow::ensure!(mine < MAX_WATCHED_COS, "watch_cos: {MAX_WATCHED_COS} projects at most");
                st.projects.insert(key, Watched { project: PathBuf::from(project), root, listeners: vec![(Arc::clone(backlog), leads)], watches: vec![], due: Some(now), rearm: true, last_built: None, cache: Cache::default(), recorded: vec![], inbox_held: false });
            }
        }
        self.start(&mut st);
        drop(st);
        self.wake.notify_one();
        Ok(())
    }

    /// `backlog` no longer watches `project`; the last watcher gone, its watches stop.
    pub fn unwatch(&self, project: &str, backlog: &Arc<Backlog>) {
        let key = key_of(project);
        let gone = {
            let mut st = self.st.lock().unwrap();
            let Some(w) = st.projects.get_mut(&key) else { return };
            w.listeners.retain(|(b, _)| !Arc::ptr_eq(b, backlog) && !b.is_finished());
            if !w.listeners.is_empty() {
                return;
            }
            st.projects.remove(&key).map(|w| w.watches).unwrap_or_default()
        };
        if let Some(fs) = self.fs.get() {
            for id in gone {
                fs.remove(id);
            }
        }
    }

    fn prune(&self) {
        let gone: Vec<WatchId> = {
            let mut st = self.st.lock().unwrap();
            let dead: Vec<String> = st
                .projects
                .iter_mut()
                .filter_map(|(k, w)| {
                    w.listeners.retain(|(b, _)| !b.is_finished());
                    w.listeners.is_empty().then(|| k.clone())
                })
                .collect();
            dead.iter().filter_map(|k| st.projects.remove(k)).flat_map(|w| w.watches).collect()
        };
        if let Some(fs) = self.fs.get() {
            for id in gone {
                fs.remove(id);
            }
        }
    }

    /// A setting changed (the folder, the level, a dismissal): the project is built again now, its
    /// watches made again (the folder may have moved). False: no one watches it.
    pub fn refresh(&self, project: &str) -> bool {
        let mut st = self.st.lock().unwrap();
        let Some(w) = st.projects.get_mut(&key_of(project)) else { return false };
        w.rearm = true;
        w.due = Some(Instant::now());
        drop(st);
        self.wake.notify_one();
        true
    }

    /// Whether tab `id` is a lead some watch names now (its review reads its worktree branch).
    pub fn is_lead(&self, id: kaava_ipc::SessionId, conv: Option<&str>) -> bool {
        let st = self.st.lock().unwrap();
        st.projects.values().any(|w| w.listeners.iter().any(|(_, l)| l.iter().any(|x| x.session_id == id))) || st.known_tabs.contains(&id) || conv.is_some_and(|c| st.known_convs.iter().any(|(_, k)| k == c))
    }

    /// Lead tab `id` is linked to conversation `conv` (its watch named it, now or before): a tab
    /// resumed from that conversation leads too (E2E run 4: the lead restarted as S03 after S02, and
    /// its review read the main checkout). A tab no watch named is not remembered.
    pub fn lead_linked(&self, id: kaava_ipc::SessionId, conv: &str) {
        if !crate::state::records::is_uuid(conv) {
            return;
        }
        let mut st = self.st.lock().unwrap();
        let mut keys: Vec<String> = st.projects.iter().filter(|(_, w)| w.listeners.iter().any(|(_, l)| l.iter().any(|x| x.session_id == id))).map(|(k, _)| k.clone()).collect();
        if keys.is_empty() && st.known_tabs.contains(&id) {
            keys.push(String::new()); // named once, in no watch now: a lead of no project known
        }
        for k in keys {
            remember(&mut st.known_convs, (k, conv.to_owned()));
        }
    }

    /// Tab `id`'s link changed (where it works is known now: a `claude --worktree` lead's worktree
    /// exists once Claude links it). Each watched project it leads is looked up again, and read in
    /// its worktree from now on if that moved (E2E run 3: the watch was sent before the lead's
    /// worktree existed, read the main checkout, and nothing sent it again). Only on that event:
    /// no timer, 0 idle wakeups.
    ///
    /// `conv`: the conversation the tab is linked to now. A tab resumed from a lead's conversation
    /// that no watch names yet (E2E run 4: the plan header said "No plan" for 30 s after a Resume,
    /// until the client's watch named the new tab) is looked up at once, as its project's lead.
    pub fn lead_moved(&self, id: kaava_ipc::SessionId, conv: Option<&str>) {
        let Some(roots) = self.roots.get() else { return };
        let mine: Vec<(String, PathBuf, Vec<CosLeadTab>)> = {
            let st = self.st.lock().unwrap();
            st.projects
                .iter()
                .filter_map(|(k, w)| {
                    let mut leads: Vec<CosLeadTab> = w.listeners.iter().flat_map(|(_, l)| l.iter().cloned()).collect();
                    if leads.iter().any(|l| l.session_id == id) {
                        return Some((k.clone(), w.project.clone(), leads));
                    }
                    let resumed = conv.is_some_and(|c| st.known_convs.iter().any(|(pk, kc)| pk == k && kc == c));
                    resumed.then(|| {
                        let name = leads.first().map_or_else(|| "kaava-lead".to_owned(), |l| l.lead.clone());
                        leads.insert(0, CosLeadTab { lead: name, session_id: id });
                        (k.clone(), w.project.clone(), leads)
                    })
                })
                .collect()
        };
        let mut moved = false;
        for (key, project, leads) in mine {
            // Asked with no lock held (the session manager is asked).
            let root = roots(&project, &leads);
            let mut st = self.st.lock().unwrap();
            if let Some(w) = st.projects.get_mut(&key)
                && w.root != root
                // A lead that ended by `/exit` has its link moved to the main checkout (E2E run 4):
                // its worktree, still there, is still where the goal is read.
                && !(root.is_none() && w.root.as_ref().is_some_and(|r| r.is_dir()))
            {
                w.root = root;
                w.rearm = true;
                w.due = Some(Instant::now());
                moved = true;
            }
        }
        if moved {
            self.wake.notify_one();
        }
    }

    /// The repo watcher saw the worktree at `root` change (its HEAD among it): each watched project
    /// in it is built again (coalesced as a file change is).
    pub fn repo_changed(&self, root: &Path) {
        let r = key_of(&root.to_string_lossy());
        let under = |k: &str| k == r || k.starts_with(&format!("{r}\\"));
        let keys: Vec<String> = self.st.lock().unwrap().projects.iter().filter(|(k, w)| under(k) || w.root.as_ref().is_some_and(|x| under(&key_of(&x.to_string_lossy())))).map(|(k, _)| k.clone()).collect();
        for k in keys {
            self.changed(&k, FILE);
        }
    }

    /// Builds done so far (tests).
    pub fn builds(&self) -> u64 {
        self.st.lock().unwrap().builds
    }

    /// When the last builds began, oldest first (tests).
    pub fn starts(&self) -> Vec<Instant> {
        self.st.lock().unwrap().starts.clone()
    }

    /// Watches armed now (tests).
    pub fn watches(&self) -> usize {
        self.st.lock().unwrap().projects.values().map(|w| w.watches.len()).sum()
    }

    /// Report bytes read and `diff-tree` reads made for `project` (tests: CS7).
    pub fn reads(&self, project: &str) -> Option<(u64, u64)> {
        self.st.lock().unwrap().projects.get(&key_of(project)).map(|w| (w.cache.report_bytes(), w.cache.diff_reads()))
    }

    pub fn stop(&self) {
        let ids: Vec<WatchId> = {
            let mut st = self.st.lock().unwrap();
            st.stop = true;
            st.projects.drain().flat_map(|(_, w)| w.watches).collect()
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
            .name("cos-watch".into())
            .spawn(move || {
                while let Some(h) = me.upgrade() {
                    if !h.step() {
                        return;
                    }
                }
            })
            .is_ok();
    }

    /// A watch saw `bits` for project `key`: a build is armed (coalesced).
    fn changed(&self, key: &str, bits: u32) {
        let mut st = self.st.lock().unwrap();
        let Some(w) = st.projects.get_mut(key) else { return };
        if bits & (DIRS | GONE | OVERFLOW) != 0 {
            w.rearm = true;
        }
        w.due = Some(next_due(Instant::now(), w.due, w.last_built));
        drop(st);
        self.wake.notify_one();
    }

    /// One pass of the hub's thread: the builds due now, else a wait for the next (with no deadline
    /// while none is due). False when the hub has stopped.
    fn step(&self) -> bool {
        let now = Instant::now();
        let due: Vec<Due> = {
            let mut st = self.st.lock().unwrap();
            if st.stop {
                return false;
            }
            let mut due = Vec::new();
            for (k, w) in st.projects.iter_mut() {
                if w.due.is_some_and(|at| at <= now) {
                    w.due = None;
                    w.last_built = Some(now);
                    let rearm = std::mem::take(&mut w.rearm);
                    due.push((k.clone(), w.project.clone(), w.root.clone(), rearm, if rearm { std::mem::take(&mut w.watches) } else { Vec::new() }));
                }
            }
            if due.is_empty() {
                let next = st.projects.values().filter_map(|w| w.due).min();
                let _st = match next {
                    Some(at) => self.wake.wait_timeout(st, at.saturating_duration_since(now)).unwrap().0,
                    None => self.wake.wait(st).unwrap(),
                };
                return true;
            }
            st.starts.extend(due.iter().map(|_| now));
            let over = st.starts.len().saturating_sub(STARTS_KEPT);
            st.starts.drain(..over);
            due
        };
        for (key, project, root, rearm, old) in due {
            if rearm {
                for id in old {
                    self.fs().remove(id);
                }
                let folder = self.settings(&key).0.folder;
                let armed = self.arm(&key, root.as_deref().unwrap_or(&project), &folder);
                let mut st = self.st.lock().unwrap();
                match st.projects.get_mut(&key) {
                    Some(w) => w.watches = armed,
                    None => {
                        drop(st);
                        for id in armed {
                            self.fs().remove(id);
                        }
                        continue;
                    }
                }
            }
            self.build_and_send(&key, &project, root.as_deref());
        }
        true
    }

    fn build_and_send(&self, key: &str, project: &Path, root: Option<&Path>) {
        // The cache is taken out while the build reads (no lock held over the files), then put back.
        let (mut cache, mut recorded, leads) = {
            let mut st = self.st.lock().unwrap();
            let Some(w) = st.projects.get_mut(key) else { return };
            let mut leads: Vec<CosLeadTab> = Vec::new();
            for (_, l) in &w.listeners {
                for x in l {
                    if !leads.contains(x) {
                        leads.push(x.clone());
                    }
                }
            }
            (std::mem::take(&mut w.cache), std::mem::take(&mut w.recorded), leads)
        };
        let state = self.build_with(key, project, root, &leads, &mut cache, &mut recorded);
        // The inbox (§3.6): the lead's copies confirmed by size then hash, and its state after.
        let inbox = self.mockups.get().and_then(|m| {
            m.confirm(&state.project, root.unwrap_or(project), &state.folder);
            m.state(&state.project).ok()
        });
        let mut st = self.st.lock().unwrap();
        st.builds += 1;
        let Some(w) = st.projects.get_mut(key) else { return };
        w.cache = cache;
        w.recorded = recorded;
        // The inbox's state, when it holds something or just stopped holding anything: a project
        // with no staged file costs its watchers no message.
        let inbox = inbox.filter(|i| {
            let held = matches!(i, ServerMsg::InboxState { entries, .. } if !entries.is_empty());
            let send = held || w.inbox_held;
            w.inbox_held = held;
            send
        });
        w.listeners.retain(|(b, _)| !b.is_finished());
        let msg = ServerMsg::Cos { cos: Box::new(state) };
        for (b, _) in &w.listeners {
            b.send(msg.clone());
            if let Some(i) = &inbox {
                b.send(i.clone());
            }
        }
    }

    /// The project's watches for folder `folder` (see the module docs).
    fn arm(&self, key: &str, project: &Path, folder: &str) -> Vec<WatchId> {
        let opts = Options { recursive: false, buffer: Some(8192), ..Options::default() };
        let mut out = Vec::new();
        let mut add = |dir: &Path, folders_only: bool, classify: Box<dyn Fn(&str) -> u32 + Send>| {
            let me = self.me.clone();
            let k = key.to_owned();
            let on = Box::new(move |bits| {
                if let Some(h) = me.upgrade() {
                    h.changed(&k, bits);
                }
            });
            if let Ok(id) = self.fs().add_with(dir, Options { folders_only, ..opts }, classify, on) {
                out.push(id);
            }
        };
        let files = |rel: &str| {
            let l = rel.to_ascii_lowercase();
            if rel.contains(['\\', '/']) {
                0
            } else if l.ends_with(".md") || l.ends_with(".jsonl") {
                FILE
            } else if !l.contains('.') {
                DIRS
            } else {
                0
            }
        };
        // The plan file (its tasks' tickets and owners).
        let docs = project.join("docs");
        if docs.is_dir() {
            let names: Vec<String> = build_plan::PLAN_FILES.iter().map(|f| f.trim_start_matches("docs/").to_ascii_lowercase()).collect();
            add(&docs, false, Box::new(move |rel: &str| if names.iter().any(|n| rel.eq_ignore_ascii_case(n)) { FILE } else { 0 }));
        }
        let root = project.join(folder.replace('/', "\\"));
        if !root.is_dir() {
            // The nearest existing folder on the way, for the next one to appear.
            let parts: Vec<&str> = folder.split('/').filter(|p| !p.is_empty()).collect();
            let mut at = project.to_path_buf();
            for p in &parts {
                if !at.join(p).is_dir() {
                    let want = (*p).to_owned();
                    add(&at, true, Box::new(move |rel: &str| if rel.eq_ignore_ascii_case(&want) { DIRS } else { 0 }));
                    break;
                }
                at = at.join(p);
            }
            return out;
        }
        add(&root, true, Box::new(|rel: &str| if rel.contains(['\\', '/']) { 0 } else { DIRS }));
        for shared in ["log", "context"] {
            let d = root.join(shared);
            if d.is_dir() {
                add(&d, false, Box::new(files));
            }
        }
        // The mockups and the shots (the change-request plan, §3.3): the index and each image's name
        // wake a build (its header only is read, CM6; the inbox's copies are confirmed then).
        for d in ["mockups", "shots"] {
            let p = root.join(d);
            if p.is_dir() {
                add(
                    &p,
                    false,
                    Box::new(|rel: &str| {
                        let l = rel.to_ascii_lowercase();
                        let image = [".png", ".jpg", ".jpeg", ".webp", ".gif", ".svg", ".html", ".htm"].iter().any(|e| l.ends_with(e));
                        if !rel.contains(['\\', '/']) && (image || l.ends_with(".md")) { FILE } else { 0 }
                    }),
                );
            }
        }
        let retros = root.join("log").join("retros");
        if retros.is_dir() {
            add(&retros, false, Box::new(files));
        }
        for slug in super::dirs(&root).into_iter().filter(|d| !super::SHARED.iter().any(|s| s.eq_ignore_ascii_case(d))).take(super::GOALS_MAX) {
            let g = root.join(&slug);
            add(&g, false, Box::new(files));
            // The change-request plan's (§3.2): the frozen spec revisions and the change records.
            for sub in ["tickets", "reports", "reviews", "spec-revs", "changes"] {
                let d = g.join(sub);
                if d.is_dir() {
                    add(&d, false, Box::new(files));
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use serde_json::Value;

    use super::*;

    struct NoGit;
    impl CosGit for NoGit {
        fn head(&self, _: &Path) -> Option<String> {
            None
        }
        fn ahead(&self, _: &Path, _: &str, _: &str) -> Option<u32> {
            None
        }
        fn changed(&self, _: &Path, _: &str, _: &str) -> Option<Vec<String>> {
            None
        }
    }

    fn msgs(b: &Backlog) -> Vec<Value> {
        b.write(usize::MAX).into_iter().filter_map(|t| serde_json::from_str::<Value>(&t).ok()).filter(|v| v["type"] == "cos").collect()
    }

    fn next(b: &Backlog, within: Duration) -> Value {
        let until = Instant::now() + within;
        loop {
            if let Some(v) = msgs(b).pop() {
                return v;
            }
            assert!(Instant::now() < until, "no cos message in {within:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn append(p: &Path, s: &str) {
        std::fs::OpenOptions::new().create(true).append(true).open(p).unwrap().write_all(s.as_bytes()).unwrap();
    }

    /// The coalescing, on a made-up clock: a burst of changes every 25 ms for 3 s, with builds that
    /// take no time, 300 ms or 700 ms (a loaded machine), begins its builds at least MIN_GAP apart,
    /// each at most SETTLE + MIN_GAP after a change, and the last change is always built.
    #[test]
    fn builds_begin_at_least_min_gap_apart_however_long_they_take() {
        let base = Instant::now();
        for build in [Duration::ZERO, Duration::from_millis(300), Duration::from_millis(700)] {
            let changes: Vec<Instant> = (0..120).map(|i| base + Duration::from_millis(25 * i)).collect();
            let (mut due, mut last_start, mut busy_until): (Option<Instant>, Option<Instant>, Instant) = (None, None, base);
            let mut starts = Vec::new();
            let mut built_to = base; // every change before this was in a build
            let mut ci = 0;
            let end = base + Duration::from_secs(10);
            let mut now = base;
            while now < end {
                // The changes up to now arm (or keep) the due time.
                while ci < changes.len() && changes[ci] <= now {
                    due = Some(next_due(changes[ci], due, last_start));
                    ci += 1;
                }
                // The hub's thread, free again, builds what is due.
                if now >= busy_until && due.is_some_and(|d| d <= now) {
                    due = None;
                    last_start = Some(now);
                    starts.push(now);
                    built_to = now;
                    busy_until = now + build;
                }
                now += Duration::from_millis(5);
            }
            assert!(!starts.is_empty());
            for w in starts.windows(2) {
                assert!(w[1] - w[0] >= MIN_GAP, "{build:?}: builds {:?} apart", w[1] - w[0]);
            }
            assert!(built_to >= *changes.last().unwrap(), "{build:?}: the last change was never built");
            if build.is_zero() {
                // Each change's build begins at most SETTLE + MIN_GAP after it (the freshness bound).
                for c in &changes {
                    let s = starts.iter().find(|s| *s >= c).unwrap();
                    assert!(*s - *c <= SETTLE + MIN_GAP + Duration::from_millis(5), "a change waited {:?}", *s - *c);
                }
            }
        }
        // One already due (a watch's, now) stays due; none sooner than SETTLE.
        assert_eq!(next_due(base, Some(base), Some(base)), base);
        assert_eq!(next_due(base, None, None), base + SETTLE);
        assert_eq!(next_due(base, None, Some(base)), base + MIN_GAP);
    }

    /// The E2E run (2026-11-28): the lead wrote its plan and folder in its own worktree while Kaava
    /// read the main checkout's. A lead tab in a worktree moves the reads (and the watches) there;
    /// the message stays the project's, and says where it was read.
    #[test]
    fn a_lead_in_its_own_worktree_is_read_there() {
        let dir = tempfile::tempdir().unwrap();
        let (project, state) = (dir.path().join("proj"), dir.path().join("state"));
        let wt = project.join(".claude").join("worktrees").join("kaava-s01-cos-g");
        let reports = wt.join("docs").join("cos").join("g").join("reports");
        std::fs::create_dir_all(&reports).unwrap();
        std::fs::create_dir_all(project.join("docs")).unwrap();
        std::fs::create_dir_all(&state).unwrap();
        append(&reports.join("kaava-lead.jsonl"), "{\"kind\":\"started\",\"ticket\":\"T01\"}\n");
        let hub = CosHub::new(Some(Arc::new(Store::open(&state).unwrap())), Arc::new(NoGit));
        let to = wt.clone();
        hub.use_roots(Arc::new(move |_, leads: &[CosLeadTab]| leads.iter().any(|l| l.session_id == 7).then(|| to.clone())));
        let b = Arc::new(Backlog::new(1 << 20, 1));
        let path = project.to_string_lossy().into_owned();
        hub.watch(&path, vec![], &b).unwrap();
        let v = next(&b, Duration::from_secs(5));
        assert_eq!((v["cos"]["found"].as_bool(), v["cos"]["root"].as_str()), (None, None), "the main checkout has no folder");
        hub.watch(&path, vec![CosLeadTab { lead: "kaava-lead".into(), session_id: 7 }], &b).unwrap();
        let v = next(&b, Duration::from_secs(5));
        assert_eq!(v["cos"]["project"].as_str(), Some(path.as_str()), "still the project's message");
        assert_eq!(v["cos"]["root"].as_str(), Some(wt.to_string_lossy().as_ref()));
        assert_eq!(v["cos"]["goals"][0]["reports"][0]["recent"][0]["ticket"], "T01", "read in the worktree");
        assert_eq!(hub.root_of(&path), Some(wt.clone()));
        // Watched there: a line appended in the worktree reaches the watcher.
        let until = Instant::now() + Duration::from_secs(8);
        loop {
            append(&reports.join("kaava-lead.jsonl"), "{\"kind\":\"done\",\"ticket\":\"T01\"}\n");
            std::thread::sleep(Duration::from_millis(300));
            if msgs(&b).last().is_some_and(|v| v["cos"]["goals"][0]["reports"][0]["recent"].as_array().is_some_and(|a| a.iter().any(|l| l["kind"] == "done"))) {
                break;
            }
            assert!(Instant::now() < until, "the worktree's report line never arrived");
        }
        hub.unwatch(&path, &b);
        hub.stop();
    }

    /// E2E run 3 (2026-11-28): the watch was sent with the lead before its worktree existed (a
    /// `claude --worktree` tab makes it after it starts), so it read the main checkout, and nothing
    /// sent it again: "Shape the team" waited until the sheet was reopened. The lead's link (its
    /// worktree known) looks it up again, and the plan written there is read at once; another tab's
    /// link changes nothing, and nothing is built without an event.
    #[test]
    fn a_leads_worktree_that_appears_after_the_watch_is_read_once_its_link_comes() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let dir = tempfile::tempdir().unwrap();
        let (project, state) = (dir.path().join("proj"), dir.path().join("state"));
        let wt = project.join(".claude").join("worktrees").join("kaava-s01-cos-g");
        std::fs::create_dir_all(project.join("docs")).unwrap();
        std::fs::create_dir_all(&state).unwrap();
        let hub = CosHub::new(Some(Arc::new(Store::open(&state).unwrap())), Arc::new(NoGit));
        let made = Arc::new(AtomicBool::new(false));
        let (to, there) = (wt.clone(), Arc::clone(&made));
        hub.use_roots(Arc::new(move |_, leads: &[CosLeadTab]| (there.load(Ordering::SeqCst) && leads.iter().any(|l| l.session_id == 7)).then(|| to.clone())));
        let b = Arc::new(Backlog::new(1 << 20, 1));
        let path = project.to_string_lossy().into_owned();
        hub.watch(&path, vec![CosLeadTab { lead: "kaava-lead".into(), session_id: 7 }], &b).unwrap();
        let v = next(&b, Duration::from_secs(5));
        assert_eq!(v["cos"]["root"].as_str(), None, "no worktree yet: the main checkout");
        // Claude makes the worktree, and the lead writes its plan's tickets and a report there.
        let reports = wt.join("docs").join("cos").join("g").join("reports");
        std::fs::create_dir_all(&reports).unwrap();
        append(&reports.join("kaava-lead.jsonl"), "{\"kind\":\"started\",\"ticket\":\"T01\"}\n");
        made.store(true, Ordering::SeqCst);
        let builds = hub.builds();
        hub.lead_moved(9, None);
        std::thread::sleep(Duration::from_millis(1500));
        assert_eq!(hub.builds(), builds, "another tab's link built nothing");
        assert_eq!(hub.root_of(&path), None);
        hub.lead_moved(7, None);
        let v = next(&b, Duration::from_secs(5));
        assert_eq!(v["cos"]["root"].as_str(), Some(wt.to_string_lossy().as_ref()), "read in the lead's worktree once its link came");
        assert_eq!(v["cos"]["goals"][0]["reports"][0]["recent"][0]["ticket"], "T01");
        // The same link again: the root is unchanged, nothing is built.
        std::thread::sleep(Duration::from_millis(1500));
        let builds = hub.builds();
        hub.lead_moved(7, None);
        std::thread::sleep(Duration::from_millis(1500));
        assert_eq!(hub.builds(), builds, "an unchanged root built again");
        hub.unwatch(&path, &b);
        hub.stop();
    }

    /// E2E run 4: after a Resume the plan header said "No plan" for 30 s. The ended lead's link
    /// moved to the main checkout (its worktree stays where the goal is read), and the resumed tab,
    /// linked to the lead's conversation, is looked up at its link, before any watch names it.
    #[test]
    fn a_resumed_leads_link_reads_its_worktree_at_once_and_an_ended_lead_keeps_it() {
        use std::sync::atomic::{AtomicBool, Ordering};
        const CONV: &str = "12defb8e-6b59-489a-a48b-d928938494d6";
        let dir = tempfile::tempdir().unwrap();
        let (project, state) = (dir.path().join("proj"), dir.path().join("state"));
        let wt = project.join(".claude").join("worktrees").join("kaava-s02-cos-g");
        let wt3 = project.join(".claude").join("worktrees").join("kaava-s03-cos-g");
        std::fs::create_dir_all(&wt).unwrap();
        std::fs::create_dir_all(&wt3).unwrap();
        std::fs::create_dir_all(&state).unwrap();
        let hub = CosHub::new(Some(Arc::new(Store::open(&state).unwrap())), Arc::new(NoGit));
        let ended = Arc::new(AtomicBool::new(false));
        let (a, b3, gone) = (wt.clone(), wt3.clone(), Arc::clone(&ended));
        hub.use_roots(Arc::new(move |_, leads: &[CosLeadTab]| match leads.first().map(|l| l.session_id) {
            Some(3) => Some(b3.clone()),
            Some(2) if !gone.load(Ordering::SeqCst) => Some(a.clone()),
            _ => None,
        }));
        let b = Arc::new(Backlog::new(1 << 20, 1));
        let path = project.to_string_lossy().into_owned();
        hub.watch(&path, vec![CosLeadTab { lead: "kaava-lead".into(), session_id: 2 }], &b).unwrap();
        hub.lead_linked(2, CONV);
        assert_eq!(hub.root_of(&path), Some(wt.clone()));
        // `/exit`: its link moves to the main checkout; its worktree is still there.
        ended.store(true, Ordering::SeqCst);
        hub.lead_moved(2, Some(CONV));
        assert_eq!(hub.root_of(&path), Some(wt.clone()), "an ended lead's worktree, still there, is kept");
        // Another conversation's tab changes nothing; the resumed tab's link moves it at once.
        hub.lead_moved(9, Some("475f712f-ca6b-429a-b5e9-acf779222fa9"));
        assert_eq!(hub.root_of(&path), Some(wt.clone()));
        hub.lead_moved(3, Some(CONV));
        assert_eq!(hub.root_of(&path), Some(wt3.clone()), "the resumed tab, before any watch names it");
        hub.unwatch(&path, &b);
        hub.stop();
    }

    /// E2E run 4: the lead (S02) ended by `/exit` and was resumed as S03; the watch then named S03
    /// only, or none once its view closed, and S02's review (and S03's, before its watch came) read
    /// the main checkout. A tab a watch named stays a lead, and a tab linked to a lead's
    /// conversation is one; a tab never named is not, and its link remembers nothing.
    #[test]
    fn an_ended_lead_and_its_resumed_tab_are_still_leads() {
        const CONV: &str = "12defb8e-6b59-489a-a48b-d928938494d6";
        const OTHER: &str = "475f712f-ca6b-429a-b5e9-acf779222fa9";
        let dir = tempfile::tempdir().unwrap();
        let (project, state) = (dir.path().join("proj"), dir.path().join("state"));
        std::fs::create_dir_all(project.join("docs")).unwrap();
        std::fs::create_dir_all(&state).unwrap();
        let hub = CosHub::new(Some(Arc::new(Store::open(&state).unwrap())), Arc::new(NoGit));
        let b = Arc::new(Backlog::new(1 << 20, 1));
        let path = project.to_string_lossy().into_owned();
        let lead = |id| CosLeadTab { lead: "kaava-lead".into(), session_id: id };
        assert!(!hub.is_lead(3, Some(CONV)), "nothing named yet");
        hub.watch(&path, vec![lead(2)], &b).unwrap();
        hub.lead_linked(2, CONV);
        hub.lead_linked(9, OTHER); // a tab no watch named
        // The Resume: the watch names the new tab, then the view closes.
        hub.watch(&path, vec![lead(3)], &b).unwrap();
        hub.unwatch(&path, &b);
        assert!(hub.is_lead(2, Some(CONV)), "the ended lead, after the watch named another tab");
        assert!(hub.is_lead(3, None), "the resumed tab the watch named");
        assert!(hub.is_lead(4, Some(CONV)), "a tab resumed from the lead's conversation, never named");
        assert!(!hub.is_lead(9, Some(OTHER)), "a tab never named");
        assert!(!hub.is_lead(5, None));
        hub.stop();
    }

    /// E2E run 4: goal B's lead works in a fresh worktree off the main checkout, which holds only
    /// goal B's folder, and "Leeway: Ask (first run)" showed. Kaava's own record names goal A too.
    #[test]
    fn a_second_goals_worktree_still_knows_the_first_goal() {
        use std::sync::Mutex as M;
        let dir = tempfile::tempdir().unwrap();
        let (project, state) = (dir.path().join("proj"), dir.path().join("state"));
        let wt = |n: &str| project.join(".claude").join("worktrees").join(n);
        std::fs::create_dir_all(wt("lead-a").join("docs").join("cos").join("goal-a")).unwrap();
        std::fs::create_dir_all(wt("lead-b").join("docs").join("cos").join("goal-b")).unwrap();
        std::fs::create_dir_all(project.join("docs")).unwrap();
        std::fs::create_dir_all(&state).unwrap();
        let hub = CosHub::new(Some(Arc::new(Store::open(&state).unwrap())), Arc::new(NoGit));
        let to = Arc::new(M::new(wt("lead-a")));
        let at = Arc::clone(&to);
        hub.use_roots(Arc::new(move |_, leads: &[CosLeadTab]| (!leads.is_empty()).then(|| at.lock().unwrap().clone())));
        let b = Arc::new(Backlog::new(1 << 20, 1));
        let path = project.to_string_lossy().into_owned();
        hub.watch(&path, vec![CosLeadTab { lead: "kaava-lead".into(), session_id: 2 }], &b).unwrap();
        let v = next(&b, Duration::from_secs(5));
        assert_eq!(v["cos"]["known_goals"], serde_json::json!(["goal-a"]));
        *to.lock().unwrap() = wt("lead-b");
        hub.watch(&path, vec![CosLeadTab { lead: "kaava-lead".into(), session_id: 3 }], &b).unwrap();
        let v = next(&b, Duration::from_secs(5));
        assert_eq!(v["cos"]["goals"].as_array().map(|g| g.len()), Some(1), "only goal B on this worktree's disk");
        assert_eq!(v["cos"]["known_goals"], serde_json::json!(["goal-a", "goal-b"]));
        hub.unwatch(&path, &b);
        hub.stop();
    }

    /// A goal's reviews are the runner's fact only when both are there and read whole.
    #[test]
    fn both_reviews_read_whole_are_the_fact() {
        use kaava_ipc::cos::{BlockError, CosGoal, CosReview, CosReviews};
        let rev = |at: u64, bad: bool| CosReview { file: "r.md".into(), at: Some(at), findings: vec![], more: 0, summary: None, error: bad.then(|| BlockError { line: None, message: "no block".into() }), scores: vec![] };
        let goal = |reviews: CosReviews| CosGoal { slug: "g".into(), spec: None, contracts: false, tickets: vec![], missing: vec![], reports: vec![], reviews, ..CosGoal::default() };
        assert_eq!(reviews_at(&[goal(CosReviews { standards: Some(rev(5, false)), spec: Some(rev(9, false)), look: vec![] })]), Some(9));
        assert_eq!(reviews_at(&[goal(CosReviews { standards: Some(rev(5, false)), spec: None, look: vec![] })]), None, "one axis only");
        assert_eq!(reviews_at(&[goal(CosReviews { standards: Some(rev(5, false)), spec: Some(rev(9, true)), look: vec![] })]), None, "a review whose block didn't parse");
        assert_eq!(reviews_at(&[]), None);
    }

    /// CS9, CS5, CS7, the coalescing: the folder at the watch; a folder that appears is watched; an
    /// appended line seen within a second, reading only its bytes; nothing built while nothing
    /// changes; a burst of appends built at most 2 a second; an unwatch stops every watch.
    #[test]
    fn a_report_line_reaches_the_watcher_and_idle_costs_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (project, state) = (dir.path().join("proj"), dir.path().join("state"));
        std::fs::create_dir_all(project.join("docs")).unwrap();
        std::fs::create_dir_all(&state).unwrap();
        let store = Arc::new(Store::open(&state).unwrap());
        let hub = CosHub::new(Some(store), Arc::new(NoGit));
        let b = Arc::new(Backlog::new(1 << 20, 1));
        let path = project.to_string_lossy().into_owned();
        hub.watch(&path, vec![], &b).unwrap();
        let v = next(&b, Duration::from_secs(5));
        assert_eq!((v["cos"]["found"].as_bool(), v["cos"]["folder"].as_str()), (None, Some("docs/cos")));
        // The folder appears: watched, read (each new folder level re-arms the watches).
        let reports = project.join("docs").join("cos").join("goal").join("reports");
        std::fs::create_dir_all(&reports).unwrap();
        let file = reports.join("kaava-lead.jsonl");
        let until = Instant::now() + Duration::from_secs(8);
        let mut n = 0;
        loop {
            n += 1;
            append(&file, &format!("{{\"kind\":\"started\",\"ticket\":\"T{n}\"}}\n"));
            std::thread::sleep(Duration::from_millis(300));
            if msgs(&b).last().is_some_and(|v| v["cos"]["goals"][0]["reports"][0]["recent"].as_array().is_some_and(|a| !a.is_empty())) {
                break;
            }
            assert!(Instant::now() < until, "the goal's report never arrived");
        }
        assert!(hub.watches() >= 3, "{}", hub.watches());
        // Settled: no build for a whole second (a loaded machine's late events land first).
        let quiet = |hub: &CosHub, b: &Backlog| {
            let until = Instant::now() + Duration::from_secs(15);
            loop {
                let built = hub.builds();
                std::thread::sleep(Duration::from_secs(1));
                let _ = msgs(b);
                if hub.builds() == built {
                    return;
                }
                assert!(Instant::now() < until, "the watch never settled");
            }
        };
        quiet(&hub, &b);
        // CS9: an append, seen within a second (the median of three, so one stall of a loaded
        // machine is not the reader's); CS7: only its bytes read.
        let mut took = Vec::new();
        for k in 0..3 {
            let (bytes0, _) = hub.reads(&path).unwrap();
            let line = format!("{{\"kind\":\"done\",\"ticket\":\"T{k}\"}}\n");
            let t = Instant::now();
            append(&file, &line);
            let v = next(&b, Duration::from_secs(5));
            took.push(t.elapsed());
            assert_eq!(v["cos"]["goals"][0]["reports"][0]["recent"].as_array().unwrap().last().unwrap()["ticket"], format!("T{k}"));
            assert_eq!(hub.reads(&path).unwrap().0, bytes0 + line.len() as u64, "more than the appended bytes read");
            quiet(&hub, &b);
        }
        took.sort();
        assert!(took[1] < Duration::from_secs(1), "{took:?}");
        // CS5: nothing changes, nothing is built (and nothing sent).
        let built = hub.builds();
        std::thread::sleep(Duration::from_secs(2));
        assert_eq!(hub.builds(), built, "a build with nothing changed");
        assert!(msgs(&b).is_empty());
        // A burst: its builds begin at least MIN_GAP apart (at most 2 a second, however slow a build
        // is under load), at least one, and the last line reaches the watcher.
        let t0 = Instant::now();
        let built = hub.builds();
        for i in 0..40 {
            append(&file, &format!("{{\"kind\":\"heartbeat\",\"running\":{i}}}\n"));
            std::thread::sleep(Duration::from_millis(25));
        }
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            if msgs(&b).iter().any(|v| v["cos"]["goals"][0]["reports"][0]["running"] == 39) {
                break;
            }
            assert!(Instant::now() < until, "the burst's last line never arrived");
            std::thread::sleep(Duration::from_millis(20));
        }
        quiet(&hub, &b);
        let burst: Vec<Instant> = hub.starts().into_iter().filter(|s| *s >= t0).collect();
        assert!(hub.builds() > built && !burst.is_empty());
        for w in burst.windows(2) {
            assert!(w[1] - w[0] >= MIN_GAP, "two builds {:?} apart: more than 2 a second", w[1] - w[0]);
        }
        // Over the burst's real window too: no more than 2 a second, plus the first.
        let window = burst.last().unwrap().saturating_duration_since(burst[0]).as_secs_f64();
        assert!(burst.len() as f64 <= 2.0 * window + 1.0, "{} builds in {window:.2} s", burst.len());
        // Unwatched: every watch stops.
        hub.unwatch(&path, &b);
        assert_eq!(hub.watches(), 0);
        hub.stop();
    }
}
