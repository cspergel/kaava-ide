//! The usage service (the quota forecaster plan, Task 5): the reader, the status-line samples and
//! the model on one thread, and the `usage` messages to the connections that watch.
//!
//! - **Inputs, each a wake:** the Spy's tail hands over linked tabs' usage ([`UsageHub::spy`]);
//!   the one `projects/` watch names the other transcripts that changed (read [`COALESCE`] after
//!   the last read of them, at most); the status-line folder's watch says a sample was written;
//!   links and tab ends; settings; a connection's `watch_usage`.
//! - **One wake per coalesced read:** another terminal's Claude appends to its transcript many
//!   times a second. The first change wakes the thread, which arms the read; the changes after it,
//!   until that read, only join the set it takes ([`UsageHub::read_armed`]), and wake nothing.
//! - **One read per file per [`COALESCE`], a quiet file's soon** (the plan's §2.4): a transcript
//!   read within the last [`COALESCE`] waits for that much after its read; one that was quiet (not
//!   read for that long: a new conversation, a terminal back at work) is read [`DEBOUNCE`] after
//!   its change, and its change wakes the thread when the read armed is more than [`EARLY_GAP`]
//!   away ([`super::reader::QUIET`]). Reads are at least [`EARLY_GAP`] apart, and each takes every
//!   file due within [`EARLY_GAP`] of it, so files read together stay together (U7: another
//!   terminal's first line after a quiet spell is on the meter in about half a second, not 2).
//! - **The model runs on a change only**, at most every [`MODEL_EVERY`]; a `usage` goes to the
//!   watchers when what it says changed, at most every [`SEND_EVERY`]. A `watch_usage` is answered
//!   at once by a model run as of then (the popover's way to have the reset and idle facts now).
//! - **No timer while idle.** The thread waits with no deadline unless something is due: a
//!   coalesced read, a held message, a flush, the first scan's next slice, and one one-shot: the
//!   moment the pace turns idle ([`super::model::IDLE_MS`] after the last usage), so the meter
//!   stops showing a pace. Nothing repeats: once idle, nothing is armed ([`Counters::timed`]).
//! - **Counts reach `state.db`** at most once every [`FLUSH_EVERY`] while usage flows (sooner
//!   during the first scan), each flush one transaction, on the state thread.
//! - **The thread runs below normal priority:** the first scan never competes with sessions.

use std::{
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant, SystemTime},
};

use kaava_ipc::{OtherKind, ServerMsg, SessionId, UsageSettings, UsageState};

use super::{
    attrib::{ENDED, Links},
    buckets::{self, HitRow},
    model::{self, Attribution, HitWindow, LearnedCeiling, LimitHit, UsageEvent, UserCeiling},
    reader::{Changed, ProjectsWatch, QUIET, Reader, Recent, SpyUsage, Tracked, scan_list},
    statusline::{self, Exact, Kind},
};
use crate::{backlog::Backlog, dir_watch::DirWatch, repo::fs_watch::OVERFLOW, state::Store};

/// The least time between two model runs.
pub const MODEL_EVERY: Duration = Duration::from_millis(500);
/// The least time between two `usage` messages to the watchers.
pub const SEND_EVERY: Duration = Duration::from_secs(1);
/// The least time between two reads of the other transcripts (the plan's 2 s coalescing).
pub const COALESCE: Duration = Duration::from_secs(2);
/// From a watch's notification to the read.
pub const DEBOUNCE: Duration = Duration::from_millis(100);
/// The least time between two reads of the other transcripts, and how close to a read a file's own
/// due time must be for that read to take it.
pub const EARLY_GAP: Duration = Duration::from_millis(500);
/// The most time counts wait in memory while usage flows.
pub const FLUSH_EVERY: Duration = Duration::from_secs(60);
/// Files the first scan reads per pass of the loop (between passes, the live inputs are served).
pub const SCAN_SLICE: usize = 16;
/// Bucket rows held before a flush during the first scan.
const SCAN_FLUSH_ROWS: usize = 20_000;

/// What the service has done (tests; gate U2).
#[derive(Debug, Default)]
pub struct Counters {
    /// Model runs.
    pub runs: AtomicU64,
    /// `usage` messages sent to the watchers on a change (one per watcher).
    pub sends: AtomicU64,
    /// `usage` messages sent as the answer to a `watch_usage`.
    pub answers: AtomicU64,
    /// Waits with a deadline (a timer armed); a wait without one is not counted.
    pub timed: AtomicU64,
    /// Passes of the loop.
    pub passes: AtomicU64,
    /// Files read by the reader itself, and bytes.
    pub reads: AtomicU64,
    pub bytes: AtomicU64,
    /// Flushes submitted.
    pub flushes: AtomicU64,
    /// The longest the service's own schedule held a change before its model run, in ms: from
    /// the pass that took it to the deadline the thread then waited for (U7's "within a second"
    /// as the service decided it; a loaded machine's late wake-up is not in it).
    pub held_ms: AtomicU64,
    /// The longest the schedule held a quiet transcript's change before its read, in ms: from the
    /// watch naming the change to the time the read was armed for (U7 for another terminal).
    pub quiet_held_ms: AtomicU64,
    /// The last quiet reads: each file (relative to `projects/`) and how long it was held, in ms.
    pub quiet_reads: Mutex<VecDeque<(String, u64)>>,
    /// Events made for the model one by one (each once), and the times all of them were made
    /// again (a link changed, the reader's list put in order again).
    pub mapped: AtomicU64,
    pub remaps: AtomicU64,
}

/// Where the service looks.
#[derive(Clone)]
pub struct Config {
    /// Claude's folder (`projects/` in it); `None`: no transcripts to read.
    pub claude: Option<PathBuf>,
    /// Kaava's status-line samples' folder; `None`: exact limits off.
    pub statusline: Option<PathBuf>,
    pub store: Option<Arc<Store>>,
    /// The clock (Unix ms): the system's, or a test's.
    pub now_ms: Arc<dyn Fn() -> u64 + Send + Sync>,
}

impl Config {
    pub fn system(claude: Option<PathBuf>, statusline: Option<PathBuf>, store: Option<Arc<Store>>) -> Self {
        Self { claude, statusline, store, now_ms: Arc::new(crate::agents::claude::clock::now_ms) }
    }
}

enum LinkEv {
    Linked(SessionId, String),
    Ended(SessionId),
}

#[derive(Default)]
struct Inbox {
    stop: bool,
    spy: Vec<SpyUsage>,
    watch_bits: u32,
    exact: bool,
    links: Vec<LinkEv>,
    settings: Vec<(String, String)>,
    listen: Vec<Arc<Backlog>>,
    refresh: Vec<Arc<Backlog>>,
    /// Codex folders whose limits may have changed (a Codex turn ended in a tab).
    codex: Vec<PathBuf>,
    /// The thread waits for a model run due by then (a change it holds for the run's slot): the
    /// Spy's batches until then join that run without waking it.
    run_at: Option<Instant>,
}

/// The service's handle (see the module docs).
pub struct UsageHub {
    inbox: Mutex<Inbox>,
    wake: Condvar,
    tracked: Tracked,
    changed: Changed,
    /// A read of the other transcripts is armed, for this time (ms after `epoch`, plus 1; 0: none):
    /// a change the watch names before it joins `changed`, which that read takes, without waking
    /// the thread, unless it is a quiet file's and the read is more than [`EARLY_GAP`] away.
    read_armed: Arc<AtomicU64>,
    epoch: Instant,
    /// Each other transcript's last read ([`super::reader::Recent`]).
    recent: Recent,
    pub counters: Counters,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
}

/// Checks a setting of [`kaava_ipc::USAGE_SETTINGS`]: the value as stored, or why it is refused.
pub fn check_setting(key: &str, value: &str) -> Result<(), String> {
    let v = value.trim();
    let ok = match key {
        "ceiling_5h_usd" => v.is_empty() || v.parse::<f64>().is_ok_and(|x| x.is_finite() && x > 0.0 && x <= 1e6),
        "ceiling_5h_tokens" => v.is_empty() || v.parse::<u64>().is_ok_and(|x| x > 0 && x <= 1_000_000_000_000),
        "warn_minutes_soon" | "warn_minutes_imminent" => v.parse::<u32>().is_ok_and(|x| (1..=600).contains(&x)),
        "warn_pct" => v.parse::<f64>().is_ok_and(|x| x.is_finite() && (1.0..=100.0).contains(&x)),
        _ => return Err(format!("unknown usage setting {key:?}")),
    };
    if ok { Ok(()) } else { Err(format!("bad value for usage setting {key}")) }
}

fn apply_setting(s: &mut UsageSettings, key: &str, value: &str) {
    let v = value.trim();
    match key {
        "ceiling_5h_usd" => s.ceiling_5h_usd = v.parse().ok(),
        "ceiling_5h_tokens" => s.ceiling_5h_tokens = v.parse().ok(),
        "warn_minutes_soon" => s.warn_minutes_soon = v.parse().unwrap_or(s.warn_minutes_soon),
        "warn_minutes_imminent" => s.warn_minutes_imminent = v.parse().unwrap_or(s.warn_minutes_imminent),
        "warn_pct" => s.warn_pct = v.parse().unwrap_or(s.warn_pct),
        _ => {}
    }
}

fn model_settings(s: &UsageSettings) -> model::Settings {
    let ceiling = (s.ceiling_5h_usd.is_some() || s.ceiling_5h_tokens.is_some()).then_some(UserCeiling { cost_eq: s.ceiling_5h_usd, tokens: s.ceiling_5h_tokens });
    model::Settings { ceiling_5h: ceiling, warn_minutes_soon: u64::from(s.warn_minutes_soon), warn_minutes_imminent: u64::from(s.warn_minutes_imminent), warn_pct: s.warn_pct }
}

impl UsageHub {
    /// Starts the service's thread.
    pub fn start(cfg: Config) -> Arc<Self> {
        let hub = Arc::new(Self { inbox: Mutex::default(), wake: Condvar::new(), tracked: Tracked::default(), changed: Changed::default(), read_armed: Arc::default(), epoch: Instant::now(), recent: Recent::default(), counters: Counters::default(), thread: Mutex::default() });
        let me = Arc::downgrade(&hub);
        let spawned = std::thread::Builder::new().name("usage".into()).spawn(move || {
            below_normal_priority();
            if let Some(h) = me.upgrade() {
                let mut w = Worker::new(cfg, &h);
                drop(h);
                w.run(&me);
            }
        });
        *hub.thread.lock().unwrap() = spawned.ok();
        hub
    }

    fn post(&self, f: impl FnOnce(&mut Inbox)) {
        f(&mut self.inbox.lock().unwrap());
        self.wake.notify_one();
    }

    /// The Spy's tail read these from linked tabs' transcripts.
    ///
    /// While the thread waits for a model run already due (within [SEND_EVERY]), the batches join
    /// that run without a wake: each linked tab's lines come in many small batches a second (U1),
    /// and the run they would have woken the thread for is that one anyway (its message's slot).
    pub fn spy(&self, batches: Vec<SpyUsage>) {
        let mut i = self.inbox.lock().unwrap();
        i.spy.extend(batches);
        if i.run_at.is_some_and(|at| at <= Instant::now() + SEND_EVERY) {
            return;
        }
        drop(i);
        self.wake.notify_one();
    }

    /// Tab `id` is linked to conversation `conversation` (the Spy reads it from now on).
    pub fn linked(&self, id: SessionId, conversation: &str) {
        let conv = conversation.to_owned();
        self.post(|i| i.links.push(LinkEv::Linked(id, conv)));
    }

    /// A Codex turn ended in a tab whose Codex folder is `home`: its limits are read again (the
    /// end of its newest rollouts, on this service's thread).
    pub fn codex_turn(&self, home: PathBuf) {
        self.post(|i| i.codex.push(home));
    }

    /// Tab `id`'s process ended (its conversations' usage stays, as an ended tab's).
    pub fn ended(&self, id: SessionId) {
        self.post(|i| i.links.push(LinkEv::Ended(id)));
    }

    /// A `watch_usage`: a `usage` as of now to `backlog` at once, and on each change from then on
    /// (`again`: it watches already; the answer only).
    pub fn watch(&self, backlog: &Arc<Backlog>, again: bool) {
        let b = Arc::clone(backlog);
        self.post(|i| if again { i.refresh.push(b) } else { i.listen.push(b) });
    }

    /// A `set_usage_setting`, checked ([`check_setting`]).
    pub fn set(&self, key: &str, value: &str) -> Result<(), String> {
        check_setting(key, value)?;
        let (k, v) = (key.to_owned(), value.trim().to_owned());
        self.post(|i| i.settings.push((k, v)));
        Ok(())
    }

    /// The status-line folder's watch woke (a test's way in, too).
    pub fn exact_changed(&self) {
        self.post(|i| i.exact = true);
    }

    fn watch_woke(&self, bits: u32) {
        // The read armed takes this change too (`changed`, filled before this call): no wake,
        // unless a quiet file's change could be read sooner than it. An overflow always wakes (a
        // full look is due).
        let armed = self.read_armed.load(Ordering::SeqCst);
        if bits & OVERFLOW == 0 && armed != 0 {
            let now = u64::try_from(self.epoch.elapsed().as_millis()).unwrap_or(u64::MAX);
            let soon = armed - 1 <= now.saturating_add(EARLY_GAP.as_millis() as u64);
            if bits & QUIET == 0 || soon {
                return;
            }
        }
        self.post(|i| i.watch_bits |= bits);
    }

    /// Stops the thread (a last flush first) and waits for it, bounded.
    pub fn stop(&self) {
        self.stop_within(Duration::from_secs(5));
    }

    /// Stops the thread and waits for it, for `limit` at most: whether it ended (its last flush
    /// done). A later call finds it ended.
    pub fn stop_within(&self, limit: Duration) -> bool {
        self.post(|i| i.stop = true);
        let mut thread = self.thread.lock().unwrap();
        let Some(h) = thread.as_ref() else { return true };
        let deadline = Instant::now() + limit;
        while !h.is_finished() && Instant::now() < deadline {
            std::thread::yield_now();
            std::thread::park_timeout(Duration::from_millis(5));
        }
        let ended = h.is_finished();
        if ended && let Some(h) = thread.take() {
            let _ = h.join();
        }
        ended
    }
}

/// The shutdown's order (E2E run 4: "usage: the counts could not be saved (state thread stopped)"
/// at every stop): the usage service's last flush, waited for (bounded), then the store's graceful
/// close. The supervisor's `main` calls it once every session has exited.
pub fn stop_then_close(usage: Option<&UsageHub>, store: &Store) -> anyhow::Result<()> {
    if let Some(u) = usage
        && !u.stop_within(Duration::from_secs(5))
    {
        eprintln!("usage: the service had not stopped after 5 s; its last counts may be lost");
    }
    store.close()
}

impl Drop for UsageHub {
    fn drop(&mut self) {
        self.inbox.lock().unwrap().stop = true;
        self.wake.notify_one();
    }
}

fn below_normal_priority() {
    use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
    // SAFETY: the pseudo-handle of the calling thread.
    unsafe {
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
}

struct Worker {
    cfg: Config,
    projects: Option<PathBuf>,
    reader: Reader,
    exact: Exact,
    links: Links,
    tracked: Tracked,
    changed: Changed,
    read_armed: Arc<AtomicU64>,
    epoch: Instant,
    recent: Recent,
    /// Each open tab's conversations, its current one last.
    tab_convs: HashMap<SessionId, Vec<String>>,
    wire_settings: UsageSettings,
    /// Codex's limits, as its last turn in a tab reported them.
    codex: Option<kaava_ipc::CodexUsage>,
    learned: Option<LearnedCeiling>,
    listeners: Vec<Arc<Backlog>>,
    sent: Option<UsageState>,
    last_sent: Option<Instant>,
    last_run: Option<Instant>,
    dirty: bool,
    /// The other transcripts changed and not read yet: when the watch first named each change, and
    /// whether the file was quiet then.
    pending_rel: HashMap<String, (Instant, bool)>,
    read_due: Option<Instant>,
    last_other_read: Option<Instant>,
    scan: VecDeque<PathBuf>,
    flush_due: Option<Instant>,
    idle_at_ms: Option<u64>,
    /// The pass that first found a change not run yet ([`Counters::held_ms`]).
    dirty_since: Option<Instant>,
    /// The last timed wait: when it was armed, and its deadline.
    armed: Option<(Instant, Instant)>,
    answers: u64,
    quiet_held_ms: u64,
    quiet_reads: VecDeque<(String, u64)>,
    /// The model's events, kept between runs ([Self::model_events]), and the reader's and the
    /// links' revisions they were made at.
    mapped: Vec<UsageEvent>,
    mapped_rev: Option<(u64, u64)>,
    links_rev: u64,
    counters_mapped: u64,
    counters_remaps: u64,
    _projects_watch: Option<ProjectsWatch>,
    _exact_watch: Option<DirWatch>,
}

impl Worker {
    fn new(cfg: Config, hub: &Arc<UsageHub>) -> Self {
        let now_ms = (cfg.now_ms)();
        let mut reader = Reader::new();
        reader.keep_from_ms = now_ms.saturating_sub(super::reader::MEMORY_MS);
        let mut links = Links::default();
        let mut wire_settings = UsageSettings::default();
        let mut learned = None;
        if let Some(store) = &cfg.store {
            let since = i64::try_from(reader.keep_from_ms).unwrap_or(0);
            match store.exec(move |db| {
                let loaded = buckets::load(db, since)?;
                let mut stmt = db.conn().prepare("SELECT key, value FROM settings WHERE key LIKE 'usage.%'")?;
                let settings: Vec<(String, String)> = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
                Ok((loaded, settings))
            }) {
                Ok((loaded, settings)) => {
                    links.kaava = loaded.kaava.iter().cloned().collect();
                    learned = loaded.hits.iter().rev().filter(|h| HitWindow::from_type(&h.limit_type) == HitWindow::FiveHour).find_map(|h| {
                        Some(LearnedCeiling { cost_eq: h.level_cost_eq, tokens: u64::try_from(h.level_tokens?).ok()?, at_ms: u64::try_from(h.at).ok()? })
                    });
                    reader.restore(loaded);
                    for (k, v) in settings {
                        if let Some(key) = k.strip_prefix("usage.")
                            && check_setting(key, &v).is_ok()
                        {
                            apply_setting(&mut wire_settings, key, &v);
                        }
                    }
                }
                Err(e) => eprintln!("usage: the stored counts could not be read ({e:#}); counting from the transcripts"),
            }
        }
        let projects = cfg.claude.as_ref().map(|c| c.join("projects"));
        let weak = Arc::downgrade(hub);
        let projects_watch = projects.as_deref().filter(|p| p.is_dir()).and_then(|p| {
            ProjectsWatch::start(p, Arc::clone(&hub.tracked), Arc::clone(&hub.changed), Arc::clone(&hub.recent), COALESCE, move |bits| {
                if let Some(h) = weak.upgrade() {
                    h.watch_woke(bits);
                }
            })
            .ok()
        });
        let weak = Arc::downgrade(hub);
        let exact_watch = cfg.statusline.as_deref().and_then(|d| {
            statusline::watch(d, move || {
                if let Some(h) = weak.upgrade() {
                    h.exact_changed();
                }
            })
            .ok()
        });
        let scan: VecDeque<PathBuf> = projects.as_deref().map(|p| scan_list(p, SystemTime::now()).into()).unwrap_or_default();
        Self {
            cfg,
            projects,
            reader,
            exact: Exact::new(),
            links,
            tracked: Arc::clone(&hub.tracked),
            changed: Arc::clone(&hub.changed),
            read_armed: Arc::clone(&hub.read_armed),
            epoch: hub.epoch,
            recent: Arc::clone(&hub.recent),
            tab_convs: HashMap::new(),
            wire_settings,
            codex: None,
            learned,
            listeners: Vec::new(),
            sent: None,
            last_sent: None,
            last_run: None,
            dirty: true,
            pending_rel: HashMap::new(),
            read_due: None,
            last_other_read: None,
            scan,
            flush_due: None,
            idle_at_ms: None,
            dirty_since: None,
            armed: None,
            answers: 0,
            quiet_held_ms: 0,
            quiet_reads: VecDeque::new(),
            mapped: Vec::new(),
            mapped_rev: None,
            links_rev: 0,
            counters_mapped: 0,
            counters_remaps: 0,
            _projects_watch: projects_watch,
            _exact_watch: exact_watch,
        }
    }

    fn run(&mut self, hub: &std::sync::Weak<UsageHub>) {
        // Samples of sessions gone a day are Kaava's own to delete; the rest are read.
        if let Some(d) = self.cfg.statusline.clone() {
            statusline::sweep(&d, SystemTime::now());
            self.exact.scan(&d);
        }
        loop {
            let Some(h) = hub.upgrade() else { return };
            h.counters.passes.fetch_add(1, Ordering::Relaxed);
            let inbox = std::mem::take(&mut *h.inbox.lock().unwrap());
            if inbox.stop {
                self.flush(true);
                return;
            }
            let now = Instant::now();
            self.take(inbox);
            self.read_due_files(now);
            self.scan_slice();
            self.note_hits();
            if self.dirty {
                self.dirty_since.get_or_insert(now);
            }
            h.counters.reads.store(self.reader.reads, Ordering::Relaxed);
            h.counters.bytes.store(self.reader.bytes, Ordering::Relaxed);
            h.counters.answers.store(self.answers, Ordering::Relaxed);
            h.counters.quiet_held_ms.store(self.quiet_held_ms, Ordering::Relaxed);
            if !self.quiet_reads.is_empty() {
                h.counters.quiet_reads.lock().unwrap().extend(self.quiet_reads.drain(..));
                let mut q = h.counters.quiet_reads.lock().unwrap();
                while q.len() > 16 {
                    q.pop_front();
                }
            }
            self.maybe_run(&h, now, false);
            h.counters.mapped.store(self.counters_mapped, Ordering::Relaxed);
            h.counters.remaps.store(self.counters_remaps, Ordering::Relaxed);
            self.flush_if_due(&h, now);
            // Sleep until the next thing due, or a wake.
            let next = self.next_due();
            let mut inbox = h.inbox.lock().unwrap();
            if inbox_has_work(&inbox) {
                continue;
            }
            let now = Instant::now();
            match next {
                Some(at) if at <= now => {}
                Some(at) => {
                    h.counters.timed.fetch_add(1, Ordering::Relaxed);
                    self.armed = Some((now, at));
                    // A held change's run is due then: the Spy's batches can wait for it.
                    inbox.run_at = (self.dirty && at <= now + SEND_EVERY).then_some(at);
                    inbox = h.wake.wait_timeout(inbox, at - now).unwrap().0;
                    inbox.run_at = None;
                }
                None => inbox = h.wake.wait(inbox).unwrap(),
            }
            drop(inbox);
        }
    }

    fn take(&mut self, inbox: Inbox) {
        for ev in inbox.links {
            match ev {
                LinkEv::Linked(tab, conv) => {
                    let convs = self.tab_convs.entry(tab).or_default();
                    let mut tracked = self.tracked.lock().unwrap();
                    if let Some(prev) = convs.last() {
                        tracked.remove(prev);
                    }
                    tracked.insert(conv.clone());
                    drop(tracked);
                    if !convs.contains(&conv) {
                        convs.push(conv.clone());
                    }
                    self.links.open.insert(conv.clone(), tab);
                    if self.links.kaava.insert(conv.clone()) {
                        self.reader.pending.kaava.push((conv, i64::try_from((self.cfg.now_ms)()).unwrap_or(0)));
                    }
                    self.links_rev += 1;
                    self.dirty = true;
                }
                LinkEv::Ended(tab) => {
                    for conv in self.tab_convs.remove(&tab).unwrap_or_default() {
                        self.links.open.remove(&conv);
                        self.tracked.lock().unwrap().remove(&conv);
                    }
                    self.links_rev += 1;
                    self.dirty = true;
                }
            }
        }
        let mut homes = inbox.codex;
        homes.dedup();
        for home in homes {
            if let Some(l) = super::codex::latest(&home)
                && self.codex.as_ref().is_none_or(|c| c.as_of <= l.at_ms)
            {
                self.codex = Some(codex_usage(&l));
                self.dirty = true;
            }
        }
        for (k, v) in inbox.settings {
            apply_setting(&mut self.wire_settings, &k, &v);
            if let Some(store) = &self.cfg.store {
                let key = format!("usage.{k}");
                store.submit(move |db| {
                    let r = if v.is_empty() {
                        db.conn().execute("DELETE FROM settings WHERE key = ?1", [&key])
                    } else {
                        db.conn().execute("INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value", [&key, &v])
                    };
                    if let Err(e) = r {
                        eprintln!("usage: a setting could not be saved ({e})");
                    }
                });
            }
            self.dirty = true;
            self.last_run = None; // a setting's effect is shown at once
        }
        for b in inbox.spy {
            if self.reader.spy_batch(b).unwrap_or(false) {
                self.dirty = true;
            }
        }
        if inbox.watch_bits & OVERFLOW != 0 {
            // Windows lost count: every transcript of the last days is looked at (a stat each; only
            // a changed one is read).
            if let Some(p) = &self.projects {
                self.scan.extend(scan_list(p, SystemTime::now()));
            }
        }
        if inbox.watch_bits != 0 {
            self.take_changed();
            self.schedule_read();
        }
        if inbox.exact
            && let Some(d) = self.cfg.statusline.clone()
            && self.exact.scan(&d) > 0
        {
            self.dirty = true;
        }
        if !inbox.listen.is_empty() || !inbox.refresh.is_empty() {
            let state = self.model_now();
            for b in inbox.listen.iter().chain(&inbox.refresh) {
                b.send(ServerMsg::Usage { usage: Box::new(state.clone()) });
                self.answers += 1;
            }
            self.listeners.extend(inbox.listen);
        }
    }

    /// The changes the watch named since the last take join the pending ones (a file's first
    /// change pending keeps its time).
    fn take_changed(&mut self) {
        let named: Vec<(String, (Instant, bool))> = self.changed.lock().unwrap().drain().collect();
        for (rel, first) in named {
            self.pending_rel.entry(rel).or_insert(first);
        }
    }

    /// When pending file `rel`, first taken at `at`, is due: [`DEBOUNCE`] after its change, and
    /// [`COALESCE`] after its last read.
    fn due_of(&self, recent: &HashMap<String, Instant>, rel: &str, at: Instant) -> Instant {
        let due = at + DEBOUNCE;
        recent.get(rel).map_or(due, |r| due.max(*r + COALESCE))
    }

    /// Arms the next read: the earliest pending file's due time, [`EARLY_GAP`] after the last read
    /// at least.
    fn schedule_read(&mut self) {
        let recent = self.recent.lock().unwrap();
        let first = self.pending_rel.iter().map(|(rel, (at, _))| self.due_of(&recent, rel, *at)).min();
        drop(recent);
        self.read_due = first.map(|d| self.last_other_read.map_or(d, |l| d.max(l + EARLY_GAP)));
        let armed = self.read_due.map_or(0, |d| u64::try_from(d.saturating_duration_since(self.epoch).as_millis()).unwrap_or(u64::MAX - 1) + 1);
        self.read_armed.store(armed, Ordering::SeqCst);
    }

    fn read_due_files(&mut self, now: Instant) {
        let Some(armed_for) = self.read_due.filter(|d| *d <= now) else { return };
        self.read_due = None;
        self.last_other_read = Some(now);
        // Disarmed before the take: a change named after it wakes the thread for the next read.
        self.read_armed.store(0, Ordering::SeqCst);
        self.take_changed();
        // Every file due by then (a quiet one, or one read COALESCE ago, give or take EARLY_GAP).
        let recent = self.recent.lock().unwrap();
        let due: Vec<(String, Instant, bool)> = self.pending_rel.iter().filter(|(rel, (at, _))| self.due_of(&recent, rel, *at) <= now + EARLY_GAP).map(|(rel, (at, quiet))| (rel.clone(), *at, *quiet)).collect();
        drop(recent);
        let projects = self.projects.clone();
        for (rel, at, quiet) in due {
            self.pending_rel.remove(&rel);
            if quiet {
                let held = u64::try_from(armed_for.saturating_duration_since(at).as_millis()).unwrap_or(u64::MAX);
                self.quiet_held_ms = self.quiet_held_ms.max(held);
                self.quiet_reads.push_back((rel.clone(), held));
                if self.quiet_reads.len() > 16 {
                    self.quiet_reads.pop_front();
                }
            }
            if let Some(p) = &projects
                && self.reader.read_file(&p.join(&rel)).unwrap_or(false)
            {
                self.dirty = true;
            }
            self.recent.lock().unwrap().insert(rel, now);
        }
        // A file not read for COALESCE is quiet again: forgotten.
        self.recent.lock().unwrap().retain(|_, at| now.saturating_duration_since(*at) < COALESCE);
        self.schedule_read();
    }

    fn scan_slice(&mut self) {
        for _ in 0..SCAN_SLICE {
            let Some(p) = self.scan.pop_front() else { break };
            // A linked tab's file is the Spy's from its link on; read here once at the start too
            // (the tail's first read takes only a big file's end), and never twice: by offset.
            if self.reader.read_file(&p).unwrap_or(false) {
                self.dirty = true;
            }
        }
    }

    /// A limit hit read: its window's level then is stored with it (QF5's learned ceiling).
    fn note_hits(&mut self) {
        let hits = self.reader.take_new_hits();
        if hits.is_empty() {
            return;
        }
        let events = self.model_events();
        for h in hits {
            let window = HitWindow::from_type(&h.window);
            let hit = LimitHit { at_ms: h.at_ms, session: h.session.clone(), window, resets_at_s: h.resets_at_s };
            let learned = model::learn(&events, &hit, false);
            if let Some(l) = learned
                && self.learned.is_none_or(|o| o.at_ms < l.at_ms)
            {
                self.learned = Some(l);
            }
            self.reader.pending.hits.push(HitRow {
                at: i64::try_from(h.at_ms).unwrap_or(0),
                conversation: h.session,
                limit_type: h.window,
                resets_at: h.resets_at_s.and_then(|r| i64::try_from(r).ok()),
                level_cost_eq: learned.and_then(|l| l.cost_eq),
                level_tokens: learned.and_then(|l| i64::try_from(l.tokens).ok()),
            });
            self.dirty = true;
        }
    }

    /// The model's events, as of now, taken out of `self.mapped` (put them back with
    /// [`Self::put_events`]). Kept between runs: only the events counted since the last run are
    /// made (attributed, priced) and put in their place by time; all of them again only when the
    /// links changed or the reader's list was put in order again (U1: a run took every event of
    /// the day, attributed and priced each four times over, once a second while usage flowed).
    fn model_events(&mut self) -> Vec<UsageEvent> {
        let mut mapped = std::mem::take(&mut self.mapped);
        let links = &self.links;
        let map = |e: &super::reader::Counted| {
            let (attribution, session) = links.of(&e.conversation, e.entry);
            UsageEvent::new(e.at_ms, session, attribution, e.model.clone(), e.tokens)
        };
        let fresh = self.reader.take_fresh();
        self.reader.events(); // in order first (a restore's): that bumps its revision
        let rev = (self.reader.rev, self.links_rev);
        if self.mapped_rev != Some(rev) {
            mapped = self.reader.events().iter().map(map).collect();
            self.mapped_rev = Some(rev);
            self.counters_remaps += 1;
        } else {
            let from = self.reader.keep_from_ms;
            mapped.drain(..mapped.partition_point(|e| e.at_ms < from));
            for c in &fresh {
                let e = map(c);
                let at = mapped.partition_point(|x| x.at_ms <= e.at_ms);
                mapped.insert(at, e);
            }
        }
        self.counters_mapped += fresh.len() as u64;
        mapped
    }

    fn put_events(&mut self, events: Vec<UsageEvent>) {
        self.mapped = events;
    }

    /// Runs the model as of now (see [`wire`]).
    fn model_now(&mut self) -> UsageState {
        let now_ms = (self.cfg.now_ms)();
        self.reader.keep_from_ms = now_ms.saturating_sub(super::reader::MEMORY_MS);
        self.reader.prune();
        self.exact.prune(now_ms);
        let events = self.model_events();
        let hits: Vec<LimitHit> = self
            .reader
            .hits()
            .iter()
            .map(|h| LimitHit { at_ms: h.at_ms, session: self.links.of(&h.session, super::record::Entry::Cli).1, window: HitWindow::from_type(&h.window), resets_at_s: h.resets_at_s })
            .collect();
        let mut sessions_exact = HashMap::new();
        for (tab, convs) in &self.tab_convs {
            if let Some(x) = convs.last().and_then(|c| self.exact.session(c)) {
                sessions_exact.insert(tab.to_string(), x.clone());
            }
        }
        let (p5, p7) = (self.exact.points(Kind::FiveHour, now_ms), self.exact.points(Kind::SevenDay, now_ms));
        let settings = model_settings(&self.wire_settings);
        let m = model::run(&model::Inputs { now_ms, events: &events, exact_5h: &p5, exact_7d: &p7, hits: &hits, learned: self.learned, sessions_exact: &sessions_exact, settings: &settings });
        // The one one-shot: when the pace turns idle.
        self.idle_at_ms = (!m.five_hour.idle).then(|| events.iter().filter(|e| e.at_ms <= now_ms).map(|e| e.at_ms).max()).flatten().map(|t| t + model::IDLE_MS);
        self.put_events(events);
        UsageState { codex: self.codex.clone(), ..wire(&m, now_ms, &self.exact, &self.wire_settings) }
    }

    fn maybe_run(&mut self, h: &UsageHub, now: Instant, _force: bool) {
        let idle_due = self.idle_at_ms.is_some_and(|t| t <= (self.cfg.now_ms)());
        if idle_due {
            self.idle_at_ms = None;
            self.dirty = true;
        }
        if !self.dirty || self.last_run.is_some_and(|l| l + MODEL_EVERY > now) {
            return;
        }
        // A change waits for its message's slot rather than running the model twice for it.
        if self.sent.is_some() && self.last_sent.is_some_and(|l| l + SEND_EVERY > now) {
            return;
        }
        self.dirty = false;
        self.last_run = Some(now);
        h.counters.runs.fetch_add(1, Ordering::Relaxed);
        if let Some(since) = self.dirty_since.take() {
            let held = self.armed.filter(|&(armed, _)| armed >= since).map_or(Duration::ZERO, |(_, at)| at.saturating_duration_since(since));
            h.counters.held_ms.fetch_max(u64::try_from(held.as_millis()).unwrap_or(u64::MAX), Ordering::Relaxed);
        }
        let state = self.model_now();
        // The time of the run alone is no change.
        let same = self.sent.as_ref().is_some_and(|s| UsageState { at: state.at, ..s.clone() } == state);
        if same {
            return;
        }
        self.listeners.retain(|b| !b.is_finished());
        for b in &self.listeners {
            b.send(ServerMsg::Usage { usage: Box::new(state.clone()) });
            h.counters.sends.fetch_add(1, Ordering::Relaxed);
        }
        self.sent = Some(state);
        self.last_sent = Some(now);
    }

    fn flush_if_due(&mut self, h: &UsageHub, now: Instant) {
        if self.cfg.store.is_none() {
            // Nothing to keep them in: the counts live in memory only, and no flush is ever due.
            self.reader.pending = Default::default();
        }
        if self.reader.pending.is_empty() {
            self.flush_due = None;
            return;
        }
        let due = *self.flush_due.get_or_insert(now + FLUSH_EVERY);
        let big = self.reader.pending.buckets.len() >= SCAN_FLUSH_ROWS;
        if due <= now || big {
            self.flush(false);
            self.flush_due = None;
            h.counters.flushes.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn flush(&mut self, wait: bool) {
        let pending = std::mem::take(&mut self.reader.pending);
        let Some(store) = &self.cfg.store else { return };
        // Nothing to save, or nowhere to save it any more (closed: the shutdown's order is
        // [`stop_then_close`]'s; a late flush is skipped quietly, E2E run 4's log line).
        if pending.is_empty() || store.is_closed() {
            return;
        }
        if wait {
            if let Err(e) = store.exec(move |db| buckets::flush(db, &pending)) {
                eprintln!("usage: the counts could not be saved ({e:#})");
            }
        } else {
            store.submit(move |db| {
                if let Err(e) = buckets::flush(db, &pending) {
                    eprintln!("usage: the counts could not be saved ({e:#})");
                }
            });
        }
    }

    fn next_due(&self) -> Option<Instant> {
        let now = Instant::now();
        let mut due: Vec<Instant> = Vec::new();
        if !self.scan.is_empty() {
            due.push(now);
        }
        if !self.pending_rel.is_empty() {
            due.extend(self.read_due);
        }
        if self.dirty {
            let mut at = self.last_run.map_or(now, |l| l + MODEL_EVERY);
            if self.sent.is_some()
                && let Some(l) = self.last_sent
            {
                at = at.max(l + SEND_EVERY);
            }
            due.push(at);
        }
        due.extend(self.flush_due);
        if let Some(t) = self.idle_at_ms {
            let now_ms = (self.cfg.now_ms)();
            due.push(now + Duration::from_millis(t.saturating_sub(now_ms)));
        }
        due.into_iter().min()
    }
}

fn inbox_has_work(i: &Inbox) -> bool {
    i.stop || !i.spy.is_empty() || i.watch_bits != 0 || i.exact || !i.links.is_empty() || !i.settings.is_empty() || !i.listen.is_empty() || !i.refresh.is_empty() || !i.codex.is_empty()
}

fn round(x: f64) -> f64 {
    if x.is_finite() { x } else { 0.0 }
}

/// The model's output as the wire's [`UsageState`]: open tabs by id; an ended tab's usage folded
/// into "other activity" (kind `ended_tab`).
pub fn wire(m: &model::Model, now_ms: u64, exact: &Exact, settings: &UsageSettings) -> UsageState {
    use kaava_ipc::{CeilingFrom, NoForecast as W, UsageCeiling, UsageForecast, UsageHit, UsageSource, UsageUnit, UsageWarn, UsageWindow};
    let unit = |u: model::Unit| match u {
        model::Unit::Pct => UsageUnit::Pct,
        model::Unit::CostEq => UsageUnit::CostEq,
        model::Unit::Tokens => UsageUnit::Tokens,
    };
    let window = |w: &model::Window| UsageWindow {
        source: match w.source {
            model::Source::ClaudeCode => UsageSource::ClaudeCode,
            model::Source::Estimate => UsageSource::Estimate,
        },
        level_pct: w.level_pct.map(round),
        as_of: w.as_of_ms,
        level_cost_eq: round(w.level_cost_eq),
        level_tokens: w.level_tokens,
        resets_at: w.resets_at_ms,
        start_est: w.start_est_ms,
        ceiling: w.ceiling.map(|c| UsageCeiling {
            cost_eq: c.cost_eq.map(round),
            tokens: c.tokens,
            from: match c.from {
                model::CeilingFrom::User => CeilingFrom::User,
                model::CeilingFrom::Learned { .. } => CeilingFrom::Learned,
            },
            learned_at: match c.from {
                model::CeilingFrom::Learned { at_ms } => Some(at_ms),
                model::CeilingFrom::User => None,
            },
        }),
        unit: unit(w.unit),
        pace_5m: w.pace_5m.map(round),
        pace_15m: w.pace_15m.map(round),
        tokens_per_min_15m: round(w.tokens_per_min_15m),
        idle: w.idle,
        forecast: w.forecast.map(|f| UsageForecast { at: f.at_ms, from: f.from_ms, to: f.to_ms, before_reset: f.before_reset }),
        no_forecast: w.no_forecast.map(|n| match n {
            model::NoForecast::NoCeiling => W::NoCeiling,
            model::NoForecast::Idle => W::Idle,
            model::NoForecast::Stale => W::Stale,
            model::NoForecast::TooFewSamples => W::TooFewSamples,
            model::NoForecast::NotRising => W::NotRising,
            model::NoForecast::Unpriced => W::Unpriced,
            model::NoForecast::NoWindow => W::NoWindow,
        }),
        warn: match w.warn {
            model::Warn::None => UsageWarn::None,
            model::Warn::Soon => UsageWarn::Soon,
            model::Warn::Imminent => UsageWarn::Imminent,
            model::Warn::Hit => UsageWarn::Hit,
        },
        hit: w.hit_at_ms.map(|at| UsageHit {
            at,
            window: match w.hit_window {
                Some(HitWindow::FiveHour) => kaava_ipc::HitWindow::FiveHour,
                Some(HitWindow::SevenDay) => kaava_ipc::HitWindow::SevenDay,
                _ => kaava_ipc::HitWindow::Unknown,
            },
            resets_at: w.hit_resets_at_ms,
        }),
        unpriced_models: w.unpriced_models.clone(),
    };
    let mut sessions = Vec::new();
    let mut other = kaava_ipc::OtherUsage {
        tokens_window: m.other.tokens_window,
        cost_eq_window: m.other.cost_eq_window,
        share_15m: m.other.share_15m,
        kinds: m
            .other
            .kinds
            .iter()
            .map(|k| match k {
                Attribution::Background => OtherKind::Background,
                _ => OtherKind::OtherTerminal,
            })
            .collect(),
    };
    for s in &m.sessions {
        match s.session_id.parse::<SessionId>() {
            Ok(id) if !s.session_id.starts_with(ENDED) => sessions.push(kaava_ipc::SessionUsage {
                session_id: id,
                tokens_window: s.tokens_window,
                cost_eq_window: round(s.cost_eq_window),
                pace_15m: round(s.pace_15m),
                share_15m: round(s.share_15m),
                context_pct: s.context_pct.map(round),
                cost_usd_cc: s.cost_usd_cc.map(round),
                limit_hit_at: s.limit_hit_at_ms,
            }),
            _ => {
                other.tokens_window += s.tokens_window;
                other.cost_eq_window = round(other.cost_eq_window + s.cost_eq_window);
                other.share_15m = round(other.share_15m + s.share_15m);
                if s.pace_15m > 0.0 && !other.kinds.contains(&OtherKind::EndedTab) {
                    other.kinds.push(OtherKind::EndedTab);
                }
            }
        }
    }
    other.kinds.sort();
    other.kinds.dedup();
    sessions.sort_by_key(|s| s.session_id);
    UsageState {
        at: now_ms,
        five_hour: window(&m.five_hour),
        seven_day: m.seven_day.as_ref().map(window),
        sessions,
        other,
        share_unit: unit(m.share_unit),
        exact: kaava_ipc::UsageExact { on: exact.any(), last_sample_at: exact.last_sample_at() },
        settings: settings.clone(),        codex: None,
    }
}

/// Codex's limits as the meter sends them: its windows shortest first, resets in Unix ms.
pub fn codex_usage(l: &super::codex::Limits) -> kaava_ipc::CodexUsage {
    let mut windows: Vec<kaava_ipc::CodexWindow> = [l.primary, l.secondary]
        .into_iter()
        .flatten()
        .filter(|w| w.used_percent.is_finite())
        .map(|w| kaava_ipc::CodexWindow { used_pct: round(w.used_percent), minutes: w.window_minutes.and_then(|m| u64::try_from(m).ok()), resets_at: w.resets_at.and_then(|s| u64::try_from(s).ok()).map(|s| s * 1000) })
        .collect();
    windows.sort_by_key(|w| w.minutes.unwrap_or(u64::MAX));
    kaava_ipc::CodexUsage { plan: l.plan.clone(), as_of: l.at_ms, windows }
}

/// The samples' folder for the state folder `state_dir`.
pub fn statusline_dir(state_dir: &Path) -> PathBuf {
    statusline::dir(state_dir)
}

/// Where Kaava's status-line command is: beside the supervisor (a release installs both beside the
/// desktop exe; a dev build puts both in one target folder).
pub fn installed_exe() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("kaava-statusline.exe"))).unwrap_or_else(|| PathBuf::from("kaava-statusline.exe"))
}

/// The answer to `statusline_snippet`: the user's settings read once, read-only, to show their own
/// status line inside the one to add (`snippet.rs`, which never writes them).
pub fn snippet_now() -> ServerMsg {
    use super::snippet;
    let settings = snippet::settings_path().and_then(|p| snippet::read_settings(&p));
    let s = snippet::snippet(settings.as_deref(), &installed_exe(), &snippet::this_pc_shell());
    ServerMsg::StatuslineSnippet {
        snippet: Box::new(kaava_ipc::StatuslineSnippet { entry: s.entry, command: s.command, existing_command: s.existing_command, installed_path: s.installed_path, already: s.already, note: s.note.map(str::to_owned) }),
    }
}

#[cfg(test)]
mod tests {
    //! Task 5's tests (the plan names `tests/usage_e2e.rs`; they are here because the backlog's
    //! test reader is the crate's own): the service end to end over a scratch Claude folder, a
    //! scratch status-line folder and a test clock. Every wait is bounded.
    use super::*;
    use crate::agents::claude::{clock, tail::Tail};
    use std::io::Write;

    const MAIN: &str = "3f6c2a91-5e0d-4b7a-9c18-0a2e4d6b8f13";
    /// The main fixture's and the SDK fixture's tokens (the fixtures README's totals).
    const MAIN_TOKENS: u64 = 12 + 1_775 + 13_200 + 78_900;
    const SDK_TOKENS: u64 = 5 + 240 + 5_600 + 5_200;

    fn fixture(name: &str) -> Vec<u8> {
        std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude-sessions").join(name)).unwrap()
    }

    fn line(session: &str, id: &str, at: &str, entry: &str, output: u64) -> String {
        format!("{{\"type\":\"assistant\",\"sessionId\":\"{session}\",\"entrypoint\":\"{entry}\",\"timestamp\":\"{at}\",\"requestId\":\"req_{id}\",\"message\":{{\"id\":\"{id}\",\"model\":\"claude-opus-5-5\",\"usage\":{{\"input_tokens\":1,\"output_tokens\":{output},\"cache_creation_input_tokens\":0,\"cache_read_input_tokens\":0}}}}}}\n")
    }

    struct World {
        dir: Option<tempfile::TempDir>,
        folder: PathBuf,
        statusline: PathBuf,
        hub: Arc<UsageHub>,
        b: Arc<Backlog>,
    }

    impl Drop for World {
        fn drop(&mut self) {
            self.hub.stop();
        }
    }

    /// A scratch Claude folder with the main and SDK fixtures, the clock at `now` (running on in
    /// real time), and a watcher.
    fn world(now: &str, store: Option<Arc<Store>>, dir: Option<tempfile::TempDir>) -> World {
        let base = clock::parse(now).unwrap();
        let start = Instant::now();
        world_on(Arc::new(move || base + start.elapsed().as_millis() as u64), store, dir)
    }

    /// The same, on the clock `now_ms`.
    fn world_on(now_ms: Arc<dyn Fn() -> u64 + Send + Sync>, store: Option<Arc<Store>>, dir: Option<tempfile::TempDir>) -> World {
        let dir = dir.unwrap_or_else(|| tempfile::tempdir().unwrap());
        let claude = dir.path().join("claude");
        let folder = claude.join("projects").join("C--Users-USER-scratch-u");
        std::fs::create_dir_all(&folder).unwrap();
        if !folder.join(format!("{MAIN}.jsonl")).exists() {
            std::fs::write(folder.join(format!("{MAIN}.jsonl")), fixture("usage-split-records.jsonl")).unwrap();
            std::fs::write(folder.join("0b6f1c8e-sdk.jsonl"), fixture("sdk-background-usage.jsonl")).unwrap();
        }
        let statusline = dir.path().join("state").join("usage").join("statusline");
        let cfg = Config { claude: Some(claude), statusline: Some(statusline.clone()), store, now_ms };
        let hub = UsageHub::start(cfg);
        let b = Arc::new(Backlog::new(1 << 20, 1 << 19));
        World { dir: Some(dir), folder, statusline, hub, b }
    }

    /// The `usage` messages queued now.
    fn usages(b: &Backlog) -> Vec<UsageState> {
        b.take_control()
            .iter()
            .filter_map(|t| match serde_json::from_str::<ServerMsg>(t).unwrap() {
                ServerMsg::Usage { usage } => Some(*usage),
                _ => None,
            })
            .collect()
    }

    /// The first `usage` that `pred` takes, within 30 s: a hang's guard (the service's thread runs
    /// below normal priority, and a loaded machine starves it for seconds; each bar a test has is
    /// asserted on its own).
    fn until(b: &Backlog, pred: impl Fn(&UsageState) -> bool) -> UsageState {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(u) = usages(b).into_iter().find(|u| pred(u)) {
                return u;
            }
            assert!(Instant::now() < deadline, "timed out");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn counts(h: &UsageHub) -> [u64; 4] {
        let c = &h.counters;
        [c.runs.load(Ordering::SeqCst), c.reads.load(Ordering::SeqCst), c.timed.load(Ordering::SeqCst), c.sends.load(Ordering::SeqCst)]
    }

    /// U2: with nothing growing, the service does nothing at all: no read, no model run, no timer,
    /// no message.
    #[test]
    fn a_watcher_gets_the_model_at_once_and_idle_costs_nothing() {
        let w = world("2026-11-26T11:00:00.000Z", None, None);
        w.hub.watch(&w.b, false);
        let u = until(&w.b, |u| u.five_hour.level_tokens == MAIN_TOKENS + SDK_TOKENS);
        assert!(u.five_hour.idle, "an hour after the last usage");
        assert_eq!(u.five_hour.source, kaava_ipc::UsageSource::Estimate);
        assert!(u.sessions.is_empty(), "no tab linked");
        // Settled: nothing more while nothing grows.
        std::thread::sleep(Duration::from_millis(300));
        let before = counts(&w.hub);
        usages(&w.b);
        std::thread::sleep(Duration::from_millis(1_500));
        assert_eq!(counts(&w.hub), before, "0 runs, 0 reads, 0 timers, 0 messages while idle");
        assert!(usages(&w.b).is_empty());
        // A second watch_usage: answered at once, as of now, to that connection only.
        let answers = w.hub.counters.answers.load(Ordering::SeqCst);
        w.hub.watch(&w.b, true);
        let again = until(&w.b, |_| true);
        assert!(again.at > u.at);
        assert_eq!(w.hub.counters.answers.load(Ordering::SeqCst), answers + 1);
    }

    /// A linked tab's usage is its own, through the Spy's tail (U7: within a second); once it
    /// ends, its usage is other activity, as an ended tab's.
    #[test]
    fn a_linked_tabs_usage_is_its_own_and_comes_through_the_spy() {
        let w = world("2026-11-26T10:08:00.000Z", None, None);
        w.hub.watch(&w.b, false);
        until(&w.b, |u| u.five_hour.level_tokens == MAIN_TOKENS + SDK_TOKENS);
        w.hub.linked(3, MAIN);
        let u = until(&w.b, |u| !u.sessions.is_empty());
        assert_eq!((u.sessions[0].session_id, u.sessions[0].tokens_window), (3, MAIN_TOKENS));
        assert_eq!(u.other.kinds, [kaava_ipc::OtherKind::Background], "the SDK session, apart");
        // More, read by the Spy's tail.
        let path = w.folder.join(format!("{MAIN}.jsonl"));
        std::fs::OpenOptions::new().append(true).open(&path).unwrap().write_all(line(MAIN, "msg_more", "2026-11-26T10:04:00.000Z", "cli", 9).as_bytes()).unwrap();
        let mut tail = Tail::new(path.clone(), MAIN);
        let batch = tail.read().unwrap();
        let reads = w.hub.counters.reads.load(Ordering::SeqCst);
        w.hub.spy(vec![SpyUsage { path, identity: tail.identity(), span: batch.usage_span, restarted: batch.restarted, records: batch.usage }]);
        let u = until(&w.b, |u| u.sessions.first().is_some_and(|s| s.tokens_window == MAIN_TOKENS + 10));
        // U7, as the service scheduled it: held for the message's slot (a second after the last)
        // at most. The time to the message also has the thread's wake-up, which a loaded machine
        // stretches (it runs below normal priority).
        let held = w.hub.counters.held_ms.load(Ordering::SeqCst);
        assert!(held <= 1_000, "U7: the change was held {held} ms");
        // The append never wakes the reader's own watch (the Spy reads that file): past the
        // coalescing, still no read of its own.
        std::thread::sleep(COALESCE + Duration::from_millis(500));
        assert_eq!(w.hub.counters.reads.load(Ordering::SeqCst), reads, "no read of its own");
        assert_eq!(u.five_hour.level_tokens, MAIN_TOKENS + SDK_TOKENS + 10, "counted once");
        w.hub.ended(3);
        let u = until(&w.b, |u| u.sessions.is_empty());
        assert_eq!(u.other.tokens_window, MAIN_TOKENS + 10 + SDK_TOKENS);
        assert_eq!(u.other.kinds, [kaava_ipc::OtherKind::Background, kaava_ipc::OtherKind::EndedTab]);
    }

    /// Another terminal's transcript: named by the watch, read within the 2 s coalescing (U7).
    #[test]
    fn another_terminals_transcript_is_read_within_the_coalescing() {
        let w = world("2026-11-26T10:08:00.000Z", None, None);
        w.hub.watch(&w.b, false);
        until(&w.b, |u| u.five_hour.level_tokens == MAIN_TOKENS + SDK_TOKENS);
        let sent = Instant::now();
        std::fs::write(w.folder.join("9c0d-other.jsonl"), line("9c0d-other", "msg_o", "2026-11-26T10:04:30.000Z", "cli", 4)).unwrap();
        let u = until(&w.b, |u| u.five_hour.level_tokens == MAIN_TOKENS + SDK_TOKENS + 5);
        assert!(sent.elapsed() < Duration::from_millis(3_000), "U7: {:?}", sent.elapsed());
        assert!(u.other.kinds.contains(&kaava_ipc::OtherKind::OtherTerminal));
    }

    /// Another terminal's Claude writing many times a second wakes the thread once per coalesced
    /// read, not once per write: the 0.68 wakeups a second the 4a11aae round's `idlewake` found
    /// were the PC's other Claude Code sessions' appends, one pass of this loop each.
    #[test]
    fn another_terminals_writes_wake_the_thread_once_per_read_not_once_per_write() {
        let w = world("2026-11-26T10:08:00.000Z", None, None);
        w.hub.watch(&w.b, false);
        until(&w.b, |u| u.five_hour.level_tokens == MAIN_TOKENS + SDK_TOKENS);
        std::thread::sleep(Duration::from_millis(300));
        let passes = w.hub.counters.passes.load(Ordering::SeqCst);
        let path = w.folder.join("9c0d-other.jsonl");
        const WRITES: u64 = 40;
        for i in 0..WRITES {
            let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&path).unwrap();
            f.write_all(line("9c0d-other", &format!("msg_o{i}"), "2026-11-26T10:04:30.000Z", "cli", 4).as_bytes()).unwrap();
            drop(f);
            std::thread::sleep(Duration::from_millis(25));
        }
        // Every write counted (5 tokens each), within the coalescing of the last.
        until(&w.b, |u| u.five_hour.level_tokens == MAIN_TOKENS + SDK_TOKENS + 5 * WRITES);
        let woke = w.hub.counters.passes.load(Ordering::SeqCst) - passes;
        // About a second of writes: one read at once, one 2 s after it, a model run and its
        // message after each. The old code made a pass for each write the watch named (40 here).
        assert!(woke <= 12, "{woke} passes of the loop for {WRITES} writes");
    }

    /// U7 for another terminal: while one transcript keeps the coalesced read busy (a plugin's, a
    /// streaming terminal's), a quiet one's first line is read within about half a second of the
    /// watch naming it, not at the busy one's next read (up to COALESCE later), and the busy one
    /// is still read no more than about once per COALESCE.
    #[test]
    fn a_quiet_transcript_is_read_soon_while_a_busy_one_keeps_the_coalescing() {
        let w = world("2026-11-26T10:08:00.000Z", None, None);
        w.hub.watch(&w.b, false);
        until(&w.b, |u| u.five_hour.level_tokens == MAIN_TOKENS + SDK_TOKENS);
        let busy = w.folder.join("9c0d-busy.jsonl");
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let writer = {
            let (busy, stop) = (busy.clone(), Arc::clone(&stop));
            std::thread::spawn(move || {
                let mut i = 0u64;
                while !stop.load(Ordering::SeqCst) {
                    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&busy).unwrap();
                    f.write_all(line("9c0d-busy", &format!("msg_b{i}"), "2026-11-26T10:04:30.000Z", "cli", 0).as_bytes()).unwrap();
                    i += 1;
                    drop(f);
                    std::thread::sleep(Duration::from_millis(100));
                }
                i
            })
        };
        // The busy file is being read on its cadence: wait for one of its reads, and for its next
        // change to arm the read after it (COALESCE on), then write the quiet one (the old
        // schedule woke nothing for it and read it with the busy one, about 1.7 s later).
        let deadline = Instant::now() + Duration::from_secs(30);
        let r0 = w.hub.counters.reads.load(Ordering::SeqCst);
        while w.hub.counters.reads.load(Ordering::SeqCst) < r0 + 2 {
            assert!(Instant::now() < deadline, "the busy file was never read");
            std::thread::sleep(Duration::from_millis(2));
        }
        let r1 = w.hub.counters.reads.load(Ordering::SeqCst);
        while w.hub.counters.reads.load(Ordering::SeqCst) == r1 {
            assert!(Instant::now() < deadline, "the busy file was never read again");
            std::thread::sleep(Duration::from_millis(2));
        }
        std::thread::sleep(Duration::from_millis(300));
        std::fs::write(w.folder.join("5e1f-quiet.jsonl"), line("5e1f-quiet", "msg_q", "2026-11-26T10:04:31.000Z", "cli", 1_000_000)).unwrap();
        until(&w.b, |u| u.five_hour.level_tokens > MAIN_TOKENS + SDK_TOKENS + 1_000_000);
        // The quiet file's own hold (the busy one's can be a quiet read too, when a loaded machine
        // starved its reads past COALESCE).
        let held = w.hub.counters.quiet_reads.lock().unwrap().iter().rev().find(|(rel, _)| rel.ends_with("5e1f-quiet.jsonl")).map(|(_, ms)| *ms);
        assert!(held.is_some_and(|ms| ms <= 1_200), "the quiet file's change was held {held:?} ms before its read");
        // And the busy one still coalesced: over 3 s of writes 10 a second, about one read each
        // COALESCE (give or take EARLY_GAP), not one per write.
        let r2 = w.hub.counters.reads.load(Ordering::SeqCst);
        std::thread::sleep(Duration::from_secs(3));
        stop.store(true, Ordering::SeqCst);
        let writes = writer.join().unwrap();
        let reads = w.hub.counters.reads.load(Ordering::SeqCst) - r2;
        assert!(writes > 20 && reads <= 3, "{reads} reads of the busy file over 3 s of {writes} writes");
    }

    /// U1: a model run makes (attributes and prices) only the events counted since the last one;
    /// the day's others are kept from run to run, and made again only when a link changes. The
    /// old service made every event of the day at each run, once a second while usage flowed
    /// (the `usage` case's model was most of the service's 0.27 % of a core, and growing with the
    /// day). Out of order or not, the totals are the same.
    #[test]
    fn a_model_run_makes_only_the_new_events() {
        let w = world("2026-11-26T10:08:00.000Z", None, None);
        w.hub.watch(&w.b, false);
        until(&w.b, |u| u.five_hour.level_tokens == MAIN_TOKENS + SDK_TOKENS);
        w.hub.linked(3, MAIN);
        until(&w.b, |u| !u.sessions.is_empty());
        std::thread::sleep(Duration::from_millis(300));
        let c = &w.hub.counters;
        let (mapped, remaps, runs) = (c.mapped.load(Ordering::SeqCst), c.remaps.load(Ordering::SeqCst), c.runs.load(Ordering::SeqCst));
        let path = w.folder.join(format!("{MAIN}.jsonl"));
        let mut tail = Tail::new(path.clone(), MAIN);
        tail.read().unwrap();
        const LINES: u64 = 12;
        for i in 0..LINES {
            // Every other line earlier than the one before it (two terminals' clocks, a late record).
            let at = if i % 2 == 0 { "2026-11-26T10:05:00.000Z" } else { "2026-11-26T10:04:00.000Z" };
            std::fs::OpenOptions::new().append(true).open(&path).unwrap().write_all(line(MAIN, &format!("msg_n{i}"), at, "cli", 1).as_bytes()).unwrap();
            let b = tail.read().unwrap();
            w.hub.spy(vec![SpyUsage { path: path.clone(), identity: tail.identity(), span: b.usage_span, restarted: false, records: b.usage }]);
            std::thread::sleep(Duration::from_millis(250));
        }
        until(&w.b, |u| u.five_hour.level_tokens == MAIN_TOKENS + SDK_TOKENS + 2 * LINES);
        std::thread::sleep(Duration::from_millis(1_200));
        let ran = c.runs.load(Ordering::SeqCst) - runs;
        assert!(ran >= 3, "only {ran} model runs: this test has no teeth");
        assert_eq!(c.mapped.load(Ordering::SeqCst) - mapped, LINES, "each new event made once, over {ran} runs");
        assert_eq!(c.remaps.load(Ordering::SeqCst), remaps, "no link changed: nothing made again");
        // A link change makes them all again, once.
        w.hub.ended(3);
        until(&w.b, |u| u.sessions.is_empty());
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(c.remaps.load(Ordering::SeqCst), remaps + 1);
    }

    /// U1: the Spy's batches while a model run is held for its message's slot join that run with
    /// no wake of their own: 20 batches in a second make a few passes of the loop, not one each,
    /// and the last message says all of them.
    #[test]
    fn the_spys_batches_join_a_held_run_without_a_wake() {
        let w = world("2026-11-26T10:08:00.000Z", None, None);
        w.hub.watch(&w.b, false);
        until(&w.b, |u| u.five_hour.level_tokens == MAIN_TOKENS + SDK_TOKENS);
        w.hub.linked(3, MAIN);
        until(&w.b, |u| !u.sessions.is_empty());
        let path = w.folder.join(format!("{MAIN}.jsonl"));
        let mut tail = Tail::new(path.clone(), MAIN);
        tail.read().unwrap();
        std::thread::sleep(Duration::from_millis(300));
        let passes = w.hub.counters.passes.load(Ordering::SeqCst);
        const BATCHES: u64 = 20;
        for i in 0..BATCHES {
            std::fs::OpenOptions::new().append(true).open(&path).unwrap().write_all(line(MAIN, &format!("msg_j{i}"), "2026-11-26T10:04:50.000Z", "cli", 1).as_bytes()).unwrap();
            let b = tail.read().unwrap();
            w.hub.spy(vec![SpyUsage { path: path.clone(), identity: tail.identity(), span: b.usage_span, restarted: false, records: b.usage }]);
            std::thread::sleep(Duration::from_millis(50));
        }
        until(&w.b, |u| u.five_hour.level_tokens == MAIN_TOKENS + SDK_TOKENS + 2 * BATCHES);
        let made = w.hub.counters.passes.load(Ordering::SeqCst) - passes;
        // About a second of batches: a pass for the first, one at each run's slot, a few more for
        // a loaded machine's late timers; the old service made one for each batch (20) and more.
        assert!(made <= 10, "{made} passes of the loop for {BATCHES} batches");
    }

    /// A burst of usage makes at most one message a second, and the last says all of it.
    #[test]
    fn many_usage_lines_make_at_most_one_message_a_second() {
        let w = world("2026-11-26T10:08:00.000Z", None, None);
        w.hub.watch(&w.b, false);
        until(&w.b, |u| u.five_hour.level_tokens == MAIN_TOKENS + SDK_TOKENS);
        w.hub.linked(3, MAIN);
        until(&w.b, |u| !u.sessions.is_empty());
        let path = w.folder.join(format!("{MAIN}.jsonl"));
        let mut tail = Tail::new(path.clone(), MAIN);
        tail.read().unwrap();
        let sends = w.hub.counters.sends.load(Ordering::SeqCst);
        let started = Instant::now();
        for i in 0..20 {
            std::fs::OpenOptions::new().append(true).open(&path).unwrap().write_all(line(MAIN, &format!("msg_b{i}"), "2026-11-26T10:04:40.000Z", "cli", 1).as_bytes()).unwrap();
            let b = tail.read().unwrap();
            w.hub.spy(vec![SpyUsage { path: path.clone(), identity: tail.identity(), span: b.usage_span, restarted: false, records: b.usage }]);
            std::thread::sleep(Duration::from_millis(50));
        }
        until(&w.b, |u| u.five_hour.level_tokens == MAIN_TOKENS + SDK_TOKENS + 40);
        let secs = started.elapsed().as_secs_f64();
        let made = w.hub.counters.sends.load(Ordering::SeqCst) - sends;
        assert!(made as f64 <= secs.ceil() + 1.0, "{made} messages in {secs:.2} s, for 20 lines");
    }

    #[test]
    fn a_setting_is_checked_applied_and_kept_across_a_restart() {
        assert!(check_setting("ceiling_5h_usd", "18.5").is_ok());
        assert!(check_setting("ceiling_5h_usd", "").is_ok(), "clears it");
        for (k, v) in [("ceiling_5h_usd", "0"), ("ceiling_5h_usd", "-1"), ("ceiling_5h_usd", "NaN"), ("ceiling_5h_tokens", "1.5"), ("warn_minutes_soon", "0"), ("warn_minutes_soon", "601"), ("warn_pct", "101"), ("warn_pct", "x")] {
            assert!(check_setting(k, v).is_err(), "{k}={v}");
        }
        assert!(check_setting("warn_minutes_imminent", "600").is_ok(), "the upper boundary");
        assert!(check_setting("warn_pct", "1").is_ok(), "the lower boundary");
        assert!(check_setting("theme", "dark").is_err(), "not a usage setting");
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("state")).unwrap();
        let store = Arc::new(Store::open_with(&dir.path().join("state"), crate::state::system_clock()).unwrap());
        let w = world("2026-11-26T10:08:00.000Z", Some(Arc::clone(&store)), Some(dir));
        w.hub.watch(&w.b, false);
        until(&w.b, |u| u.five_hour.level_tokens == MAIN_TOKENS + SDK_TOKENS);
        assert_eq!(w.hub.set("ceiling_5h_usd", "18.5"), Ok(()));
        assert!(w.hub.set("warn_pct", "250").is_err());
        let u = until(&w.b, |u| u.settings.ceiling_5h_usd == Some(18.5));
        assert_eq!(u.five_hour.ceiling.as_ref().map(|c| (c.cost_eq, c.from)), Some((Some(18.5), kaava_ipc::CeilingFrom::User)));
        assert!(u.five_hour.no_forecast != Some(kaava_ipc::NoForecast::NoCeiling));
        // Kept: a new service over the same database starts with it, and with the counts stored.
        let mut w = w;
        // Its last flush done before the next one opens the database (5 s, the shutdown's bound,
        // is not enough on a loaded machine for a thread below normal priority).
        assert!(w.hub.stop_within(Duration::from_secs(60)), "the service never stopped");
        let dir = w.dir.take();
        drop(w);
        let w = world("2026-11-26T10:08:00.000Z", Some(store), dir);
        w.hub.watch(&w.b, false);
        let u = until(&w.b, |u| u.five_hour.level_tokens == MAIN_TOKENS + SDK_TOKENS);
        assert_eq!(u.settings.ceiling_5h_usd, Some(18.5));
        assert_eq!(w.hub.counters.bytes.load(Ordering::SeqCst), 0, "the stored offsets: nothing read again");
    }

    /// E2E run 4: the supervisor closed the store before the usage service's last flush, which
    /// failed ("state thread stopped") at every stop. Stopped first, its counts are saved; a flush
    /// after the close is skipped quietly.
    #[test]
    fn the_last_flush_is_saved_before_the_store_closes() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        std::fs::create_dir_all(&state).unwrap();
        // The store on the records' own time: at the real one, days later, the expiry of the open
        // below deletes the very rows this test counts (`buckets::KEEP_MS`).
        let at = clock::parse("2026-11-26T10:08:00.000Z").unwrap() as i64;
        let store = Arc::new(Store::open_with(&state, Arc::new(move || at)).unwrap());
        let mut w = world("2026-11-26T10:08:00.000Z", Some(Arc::clone(&store)), None);
        w.hub.watch(&w.b, false);
        until(&w.b, |u| u.five_hour.level_tokens == MAIN_TOKENS + SDK_TOKENS);
        let rows = |s: &Store| s.exec(|db| Ok(db.conn().query_row("SELECT COUNT(*) FROM usage_buckets", [], |r| r.get::<_, i64>(0))?)).unwrap();
        assert_eq!(rows(&store), 0, "nothing flushed yet (a flush is due a while after a read)");
        let claude = w.dir.take();
        stop_then_close(Some(&w.hub), &store).unwrap();
        assert!(store.is_closed());
        drop(w);
        drop(store);
        let again = Store::open_with(&state, Arc::new(move || at)).unwrap();
        assert!(rows(&again) > 0, "the last flush was saved before the close");
        drop(claude);
    }

    /// U5: Claude Code's numbers are passed through exactly as the sample has them.
    #[test]
    fn a_status_line_sample_is_passed_through_unchanged() {
        let w = world("2026-11-26T10:08:00.000Z", None, None);
        w.hub.watch(&w.b, false);
        until(&w.b, |u| u.five_hour.level_tokens == MAIN_TOKENS + SDK_TOKENS);
        let at = clock::parse("2026-11-26T10:04:59.000Z").unwrap();
        let resets = clock::parse("2026-11-26T12:00:00.000Z").unwrap() / 1000;
        let sample = format!("{{\"v\":1,\"at_ms\":{at},\"session_id\":\"{MAIN}\",\"rate_limits\":{{\"five_hour\":{{\"used_percentage\":62.37,\"resets_at\":{resets}}}}}}}");
        std::fs::create_dir_all(&w.statusline).unwrap();
        std::fs::write(w.statusline.join(format!("{MAIN}.json")), sample).unwrap();
        let u = until(&w.b, |u| u.exact.on);
        assert_eq!(u.five_hour.source, kaava_ipc::UsageSource::ClaudeCode);
        assert_eq!((u.five_hour.level_pct, u.five_hour.as_of, u.five_hour.resets_at), (Some(62.37), Some(at), Some(resets * 1000)));
        assert_eq!(u.exact.last_sample_at, Some(at));
    }

    /// The idle moment is one one-shot: the meter turns idle without a new event, and then no
    /// timer is armed at all.
    #[test]
    fn the_idle_moment_is_one_one_shot_then_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("claude").join("projects").join("C--Users-USER-scratch-u");
        std::fs::create_dir_all(&folder).unwrap();
        // Written so, with the clock below, the pace turns idle 400 ms after the clock runs.
        std::fs::write(folder.join(format!("{MAIN}.jsonl")), line(MAIN, "msg_1", "2026-11-26T10:00:00.000Z", "cli", 5)).unwrap();
        std::fs::write(folder.join("0b6f1c8e-sdk.jsonl"), b"").unwrap();
        // The clock holds still until the first message is in: on a loaded machine the first
        // model run can come more than 400 ms after the start, and the pace was idle by then.
        let base = clock::parse("2026-11-26T10:09:59.600Z").unwrap();
        let runs_from: Arc<Mutex<Option<Instant>>> = Arc::default();
        let w = world_on(
            {
                let runs_from = Arc::clone(&runs_from);
                Arc::new(move || base + runs_from.lock().unwrap().map_or(0, |at| at.elapsed().as_millis() as u64))
            },
            None,
            Some(dir),
        );
        w.hub.watch(&w.b, false);
        let u = until(&w.b, |u| u.five_hour.level_tokens == 6);
        assert!(!u.five_hour.idle);
        *runs_from.lock().unwrap() = Some(Instant::now());
        let u = until(&w.b, |u| u.five_hour.idle);
        assert_eq!(u.five_hour.level_tokens, 6);
        std::thread::sleep(Duration::from_millis(300));
        let before = counts(&w.hub);
        std::thread::sleep(Duration::from_millis(1_200));
        assert_eq!(counts(&w.hub), before, "idle: nothing armed, nothing run");
    }
}
