//! The supervisor's persistent state: `state.db`, one SQLite file in the state folder
//! (`kaava_ipc::paths::state_dir()`), its only writer the state thread here.
//!
//! - **One writer** (Phase 1 plan, "Architecture"): one connection ([`db::Db`]), owned by one
//!   thread at below-normal priority. Everyone else hands it work ([`Store::exec`],
//!   [`Store::submit`], [`Store::exec_async`]), done in the order it was handed over, and gets the
//!   result back on a channel of its own.
//! - **Never the user's state from a test** ([`guard`]).
//! - **What is kept, and for how long,** is in [`policy`].
//!
//! The persistence research (docs/research/2026-11-25-persistence-privacy.md) has the measurements
//! behind every setting.

// ACP sessions' rows (the ACP plan, §2.6).
pub mod acp;
pub mod agent_files;
pub mod cos;
pub mod db;
pub mod expiry;
pub mod guard;
pub mod keys;
pub mod mockups;
pub mod phone;
pub mod policy;
pub mod profiles;
pub mod project_models;
pub mod redact;
pub mod records;
pub mod restore;
pub(crate) mod salvage;
pub mod saver;
pub mod saving;
pub mod seal;
pub mod secrets;
pub mod snapshots;

use std::{
    panic::AssertUnwindSafe,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::JoinHandle,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use anyhow::{Result, anyhow};

pub use db::{Db, Opened};
pub use seal::{Kind, OpenError, Sealed};

/// How often expiry runs while the supervisor runs (it also runs at every open).
pub const EXPIRY_EVERY: Duration = Duration::from_secs(24 * 3600);

/// The time, in Unix ms. Injected in tests (expiry, day keys).
pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

/// The system clock.
pub fn system_clock() -> Clock {
    Arc::new(|| SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64))
}

/// Work for the state thread.
type Op = Box<dyn FnOnce(&mut Db) + Send>;

/// The handle to `state.db` and its thread. Dropping it stops the thread after the work already
/// handed over, without marking the file clean: only [`Store::close`] does (a graceful stop).
pub struct Store {
    tx: Option<mpsc::Sender<Op>>,
    /// Set by [`Store::close`]: no work is taken after it.
    closed: AtomicBool,
    thread: Option<JoinHandle<()>>,
    opened: Opened,
    saving: Arc<saving::Saving>,
}

impl Store {
    /// Opens `state.db` in `dir` (which must exist) on a new state thread, and waits for it to be
    /// open: see [`Db::open`] for what that may involve.
    pub fn open(dir: &Path) -> Result<Self> {
        Self::open_with(dir, system_clock())
    }

    /// As [`Self::open`], with the clock given.
    pub fn open_with(dir: &Path, clock: Clock) -> Result<Self> {
        Self::open_custom(dir, clock, Arc::new(seal::Dpapi))
    }

    /// As [`Self::open_with`], with day keys wrapped by `wrap` instead of DPAPI (tests).
    pub fn open_custom(dir: &Path, clock: Clock, wrap: Arc<dyn seal::Wrap>) -> Result<Self> {
        let (tx, rx) = mpsc::channel::<Op>();
        let (ready_tx, ready_rx) = mpsc::channel::<Result<Opened>>();
        let dir = dir.to_path_buf();
        let thread = std::thread::Builder::new().name("kaava-state".into()).spawn(move || {
            below_normal_priority();
            let mut db = match Db::open_with(&dir, clock, wrap) {
                Ok((db, opened)) => {
                    let _ = ready_tx.send(Ok(opened));
                    db
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                    return;
                }
            };
            // No session of this run exists yet: every row still live was running when an
            // earlier supervisor ended (a crash), and is settled first, so expiry counts its
            // retention from its last save instead of sealing its screen again as a live one's.
            settle_at_open(&mut db);
            // Expiry at open, then once a day: the thread's only timer, one wakeup a day.
            expire(&mut db);
            let mut next_expiry = Instant::now() + EXPIRY_EVERY;
            loop {
                match rx.recv_timeout(next_expiry.saturating_duration_since(Instant::now())) {
                    // A panic in one piece of work loses that piece (its caller is told), not the
                    // thread and everything queued after it.
                    Ok(op) => {
                        if std::panic::catch_unwind(AssertUnwindSafe(|| op(&mut db))).is_err() && !db.conn().is_autocommit() {
                            // A transaction the panic left open would swallow every later write.
                            let _ = db.conn().execute_batch("ROLLBACK;");
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        expire(&mut db);
                        next_expiry = Instant::now() + EXPIRY_EVERY;
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
        })?;
        match ready_rx.recv() {
            Ok(Ok(opened)) => Ok(Self { tx: Some(tx), closed: AtomicBool::new(false), thread: Some(thread), opened, saving: Arc::default() }),
            Ok(Err(e)) => {
                let _ = thread.join();
                Err(e)
            }
            Err(_) => {
                let _ = thread.join();
                Err(anyhow!("the state thread ended while opening state.db"))
            }
        }
    }

    /// What opening found and did.
    pub fn opened(&self) -> &Opened {
        &self.opened
    }

    /// Runs `f` on the state thread after the work handed over before it, and waits for its result.
    /// Never call it from work running on the state thread (it would wait for itself).
    pub fn exec<T: Send + 'static>(&self, f: impl FnOnce(&mut Db) -> Result<T> + Send + 'static) -> Result<T> {
        let (tx, rx) = mpsc::sync_channel(1);
        self.submit(move |db| {
            let _ = tx.send(f(db));
        });
        rx.recv().map_err(|_| anyhow!("state.db work failed: the state thread panicked or has stopped"))?
    }

    /// As [`Self::exec`], for async callers: the runtime thread is not blocked meanwhile.
    pub async fn exec_async<T: Send + 'static>(&self, f: impl FnOnce(&mut Db) -> Result<T> + Send + 'static) -> Result<T> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.submit(move |db| {
            let _ = tx.send(f(db));
        });
        rx.await.map_err(|_| anyhow!("state.db work failed: the state thread panicked or has stopped"))?
    }

    /// Hands `f` to the state thread, and returns at once. Nothing tells the caller how it went.
    pub fn submit(&self, f: impl FnOnce(&mut Db) + Send + 'static) {
        if self.closed.load(Ordering::SeqCst) {
            return;
        }
        if let Some(tx) = &self.tx {
            let _ = tx.send(Box::new(f));
        }
    }

    /// As [`Self::submit`], for what must be written: a failure is logged, and the windows hear of one
    /// that is the disk's ([`saving`]). `what`: in the log's words.
    pub fn save(&self, what: &'static str, f: impl FnOnce(&mut Db) -> Result<()> + Send + 'static) {
        let saving = Arc::clone(&self.saving);
        self.submit(move |db| saving.note(what, &f(db)));
    }

    /// Whether what is saved can be written.
    pub fn saving(&self) -> &saving::Saving {
        &self.saving
    }

    /// A graceful stop: the work already handed over is done, the file is marked clean (the next
    /// open skips its integrity check) and the WAL checkpointed. Work handed over after it is
    /// dropped; the thread ends when the store is dropped.
    pub fn close(&self) -> Result<()> {
        let marked = self.exec(|db| db.mark_clean());
        self.closed.store(true, Ordering::SeqCst);
        marked
    }

    /// Whether [`Self::close`] ran: work handed over now is dropped.
    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    fn stop(&mut self) {
        drop(self.tx.take());
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Replaces the panic hook with one that logs where a panic happened and on which thread, never its
/// message: a message may carry a session's text (a screen, a title, a command line, a brief), and
/// the supervisor's stderr is `supervisor.log`. The supervisor's `main` installs it first.
pub fn quiet_panics() {
    std::panic::set_hook(Box::new(|info| {
        let at = info.location().map_or_else(|| "an unknown place".to_owned(), |l| format!("{}:{}", l.file(), l.line()));
        eprintln!("{}", panic_line(std::thread::current().name(), &at));
    }));
}

/// The log line for a panic on `thread` at `at`.
fn panic_line(thread: Option<&str>, at: &str) -> String {
    format!("thread '{}' panicked at {at} (its message is not logged: it may hold a session's text)", thread.unwrap_or("unnamed"))
}

/// Marks every row still live as lost (see the state thread), logging how many (a count only).
fn settle_at_open(db: &mut Db) {
    if db.read_only() {
        return;
    }
    match records::settle_at_open(db) {
        Ok(0) => {}
        Ok(n) => eprintln!("state.db: {n} sessions were running when the last supervisor ended"),
        Err(e) => eprintln!("state.db: could not settle the last run's sessions: {e:#}"),
    }
}

/// Runs expiry, logging what it did (counts only) or why it failed.
fn expire(db: &mut Db) {
    match std::panic::catch_unwind(AssertUnwindSafe(|| expiry::run(db))) {
        Ok(Ok(e)) if e != expiry::Expired::default() => {
            eprintln!("state.db expiry: {} sessions' saved screens removed, {} values sealed again, {} keys deleted", e.sessions, e.resealed, e.keys)
        }
        Ok(Ok(_)) => {}
        Ok(Err(e)) => eprintln!("state.db expiry failed: {e:#}"),
        Err(_) => eprintln!("state.db expiry panicked"),
    }
    // The quota forecaster's usage counts: 8 days (its plan, QF8). Plain rows, no keys needed.
    if !db.read_only() {
        let now = db.now_ms();
        if let Err(e) = crate::usage::buckets::expire(db, now) {
            eprintln!("state.db usage expiry failed: {e:#}");
        }
        // The inbox's staged files and the captures: 7 days (the change-request plan, §3.6, §3.7).
        if let Some(data) = db.path().parent().map(Path::to_path_buf) {
            if let Err(e) = crate::mockups::inbox::expire(db, &data) {
                eprintln!("the inbox's expiry failed: {e:#}");
            }
            if let Err(e) = crate::mockups::capture::expire(db, &data) {
                eprintln!("the captures' expiry failed: {e:#}");
            }
        }
    }
}

/// The state thread runs below normal priority: saving must never compete with sessions' output.
fn below_normal_priority() {
    use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
    // SAFETY: the pseudo-handle of the calling thread.
    unsafe {
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn work_runs_in_order_on_one_thread_and_returns_its_result() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        assert!(store.opened().created);
        let main = std::thread::current().id();
        for i in 0..20 {
            store.submit(move |db| {
                db.conn().execute("INSERT INTO settings (key, value) VALUES (?1, ?2)", [format!("k{i:02}"), i.to_string()]).unwrap();
            });
        }
        let (keys, thread) = store
            .exec(|db| {
                let keys: Vec<String> = db.conn().prepare("SELECT key FROM settings ORDER BY rowid").unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
                Ok((keys, std::thread::current().id()))
            })
            .unwrap();
        assert_eq!(keys, (0..20).map(|i| format!("k{i:02}")).collect::<Vec<_>>(), "submitted work ran out of order or was lost");
        assert_ne!(thread, main);
        let priority = store.exec(|_| Ok(unsafe { windows_sys::Win32::System::Threading::GetThreadPriority(windows_sys::Win32::System::Threading::GetCurrentThread()) })).unwrap();
        assert_eq!(priority, windows_sys::Win32::System::Threading::THREAD_PRIORITY_BELOW_NORMAL);
    }

    #[test]
    fn a_panic_in_one_piece_of_work_loses_only_that_piece() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let failed = store.exec(|_| -> Result<()> { panic!("a bug in one op") });
        assert!(failed.is_err());
        assert_eq!(store.exec(|db| Ok(db.conn().query_row("SELECT 7", [], |r| r.get::<_, i64>(0))?)).unwrap(), 7);
    }

    #[test]
    fn close_marks_the_file_clean_and_a_drop_does_not() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        store.close().unwrap();
        // Work after the close is dropped: it could not undo the mark.
        store.submit(|db| {
            db.conn().execute("DELETE FROM settings", []).unwrap();
        });
        drop(store);
        let store = Store::open(dir.path()).unwrap();
        assert!(!store.opened().quick_checked, "a graceful stop was not marked");
        drop(store);
        let store = Store::open(dir.path()).unwrap();
        assert!(store.opened().quick_checked, "a drop (a crash, as far as the file knows) was marked clean");
    }

    #[tokio::test]
    async fn async_callers_get_their_result_too() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let v = store.exec_async(|db| Ok(db.conn().query_row("PRAGMA user_version", [], |r| r.get::<_, u32>(0))?)).await.unwrap();
        assert_eq!(v, db::LATEST);
    }

    /// Review fix 1: a session running when the supervisor crashed stays `live` in the file. At the
    /// next open it is settled before expiry, so a screen last saved 10 days ago expires (it is not
    /// sealed again as a live session's would be).
    #[test]
    fn a_screen_left_live_by_a_crash_expires_from_its_last_save() {
        use std::sync::atomic::AtomicI64;
        let t = 1_764_072_000_000i64;
        let at = Arc::new(AtomicI64::new(t - 10 * expiry::DAY_MS));
        let read = Arc::clone(&at);
        let clock: Clock = Arc::new(move || read.load(Ordering::SeqCst));
        let dir = tempfile::tempdir().unwrap();
        const UUID: &str = "0b6f2c1e-8d1a-4c3e-9f00-1234567890ab";
        let store = Store::open_with(dir.path(), Arc::clone(&clock)).unwrap();
        store
            .exec(|db| {
                let new = records::NewSession { uuid: UUID.into(), run_id: "a-crashed-run".into(), program: kaava_ipc::Program::Shell, cwd: r"C:\x".into(), cols: 80, rows: 24, cmdline: "x".into() };
                records::session_spawned(db, &new)?;
                let snap = snapshots::Snapshot { stream: b"the old screen".to_vec(), cols: 80, rows: 24, stream_offset: 14, kitty_flags: 0, alt_screen: false, width_table: 1 };
                snapshots::store(db, UUID, &snap)?;
                Ok(())
            })
            .unwrap();
        drop(store); // a crash, as far as the file knows: the row stays live
        // 7 days and a millisecond after the save: past retention.
        at.store(t - 3 * expiry::DAY_MS + 1, Ordering::SeqCst);
        let store = Store::open_with(dir.path(), clock).unwrap();
        let (state, snaps, keys_left): (String, i64, i64) = store
            .exec(move |db| {
                Ok(db.conn().query_row("SELECT state, (SELECT count(*) FROM snapshots), (SELECT count(*) FROM keys WHERE created_at > ?2) FROM sessions WHERE uuid = ?1", rusqlite::params![UUID, t - 10 * expiry::DAY_MS], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?)
            })
            .unwrap();
        assert_eq!(state, "lost", "settled at open");
        assert_eq!(snaps, 0, "a screen saved more than the retention period ago outlived a crash");
        assert_eq!(keys_left, 0, "it was sealed again under a new key");
    }

    /// And one saved within the retention period is kept, still under its own key.
    #[test]
    fn a_screen_left_live_by_a_crash_within_retention_is_kept() {
        use std::sync::atomic::AtomicI64;
        let t = 1_764_072_000_000i64;
        let at = Arc::new(AtomicI64::new(t));
        let read = Arc::clone(&at);
        let clock: Clock = Arc::new(move || read.load(Ordering::SeqCst));
        let dir = tempfile::tempdir().unwrap();
        const UUID: &str = "0b6f2c1e-8d1a-4c3e-9f00-1234567890ab";
        let store = Store::open_with(dir.path(), Arc::clone(&clock)).unwrap();
        store
            .exec(|db| {
                let new = records::NewSession { uuid: UUID.into(), run_id: "a-crashed-run".into(), program: kaava_ipc::Program::Shell, cwd: r"C:\x".into(), cols: 80, rows: 24, cmdline: "x".into() };
                records::session_spawned(db, &new)?;
                let snap = snapshots::Snapshot { stream: b"the old screen".to_vec(), cols: 80, rows: 24, stream_offset: 14, kitty_flags: 0, alt_screen: false, width_table: 1 };
                snapshots::store(db, UUID, &snap)?;
                Ok(())
            })
            .unwrap();
        drop(store);
        at.store(t + 7 * expiry::DAY_MS, Ordering::SeqCst); // exactly the retention period: kept
        let store = Store::open_with(dir.path(), clock).unwrap();
        let loaded = store.exec(|db| snapshots::load(db, UUID).map_err(|e| anyhow!("{e:?}"))).unwrap();
        assert_eq!(loaded.map(|s| s.stream), Some(b"the old screen".to_vec()));
    }

    /// Review fix 5: a piece of work that panics inside a transaction does not leave it open (every
    /// later write would be in it, and lost with it).
    #[test]
    fn a_panic_inside_a_transaction_does_not_swallow_later_writes() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let failed = store.exec(|db| -> Result<()> {
            db.conn().execute_batch("BEGIN IMMEDIATE; INSERT INTO settings (key, value) VALUES ('theme', 'half');")?;
            panic!("a bug inside a transaction")
        });
        assert!(failed.is_err());
        store.exec(|db| Ok(db.conn().execute("INSERT INTO settings (key, value) VALUES ('ambient', 'on')", [])?)).unwrap();
        drop(store);
        let store = Store::open(dir.path()).unwrap();
        let keys: Vec<String> = store.exec(|db| Ok(db.conn().prepare("SELECT key FROM settings ORDER BY key")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)).unwrap();
        assert_eq!(keys, ["ambient"], "the half-done transaction was kept, or the write after it lost");
    }

    #[test]
    fn a_panic_is_logged_with_its_place_and_never_its_message() {
        let line = panic_line(Some("kaava-state"), r"src\state\x.rs:12");
        assert_eq!(line, r"thread 'kaava-state' panicked at src\state\x.rs:12 (its message is not logged: it may hold a session's text)");
        assert!(panic_line(None, "x:1").starts_with("thread 'unnamed' "));
    }

    #[test]
    fn an_open_that_fails_says_why() {
        let missing = tempfile::tempdir().unwrap().path().join("no-such-folder");
        assert!(Store::open(&missing).is_err());
    }
}
