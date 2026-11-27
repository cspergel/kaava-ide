//! The watch on Claude's `sessions/` folder (Phase 1 plan, Task 10): one change notification
//! ([`DirWatch`]) per folder, started with the first Claude tab that uses it and stopped with the
//! last. A notification re-reads only the pid files of Kaava's own live Claude children
//! (`<pid>.json`), and of those only the ones whose size or write time changed: never another
//! program's file, never a transcript. Read-only.
//!
//! One thread, woken by the notification, a torn read's retry or a pending tab's timeout
//! ([`Link::deadline`]); nothing armed once every tab is linked.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, Weak},
    time::{Duration, Instant, SystemTime},
};

use super::{
    link::Link,
    pid_file_name,
    pidfile::{self, Read},
};
use crate::dir_watch::DirWatch;
// What the tests below name from this file (a link's change is `agents::link`'s now).
#[cfg(test)]
use super::link::Change;

pub type SessionId = u32;

/// The hooks' types are the neutral linker's (`agents::link`, Task A3): `Report` is told each
/// change of a tab's link, `AtPrompt` whether its terminal shows Claude at its prompt, and
/// `OnStatus` what each accepted read of its pid file says it waits for (its `waitingFor` while
/// its `status` is `waiting`) and its `status` itself (`busy`, `idle`, `waiting`).
pub use crate::agents::link::{AtPrompt, OnStatus, Report};

/// A notification that never comes (a network path) is made up for this often.
const FALLBACK: Duration = Duration::from_secs(30);
/// A folder that cannot be watched (not made yet: Claude makes it) is looked at this often.
const POLL: Duration = Duration::from_secs(1);

struct Tracked {
    dir: PathBuf,
    link: Link,
    /// The size and write time of the file at its last read.
    seen: Option<(u64, SystemTime)>,
}

#[derive(Default)]
struct State {
    tracked: HashMap<SessionId, Tracked>,
    watches: HashMap<PathBuf, DirWatch>,
    /// A notification came since the last pass.
    changed: bool,
    started: bool,
    stop: bool,
    /// Pid files read (a test's counter: a notification reads only what changed).
    reads: u64,
}

pub struct PidWatch {
    state: Mutex<State>,
    wake: Condvar,
    report: Report,
    at_prompt: AtPrompt,
    on_status: std::sync::OnceLock<OnStatus>,
}

impl PidWatch {
    pub fn new(report: Report, at_prompt: AtPrompt) -> Arc<Self> {
        Arc::new(Self { state: Mutex::default(), wake: Condvar::new(), report, at_prompt, on_status: std::sync::OnceLock::new() })
    }

    /// Tells `f` what each accepted read says the tab waits for (once; a second hook is ignored).
    pub fn on_status(&self, f: OnStatus) {
        let _ = self.on_status.set(f);
    }

    /// Follows tab `id`'s pid file in `claude`'s `sessions/` (its link `link`, pending or, for a
    /// Resume, linked already).
    pub fn track(self: &Arc<Self>, id: SessionId, claude: &Path, link: Link) {
        let dir = claude.join("sessions");
        let mut st = self.state.lock().unwrap();
        if !st.watches.contains_key(&dir) {
            let me = Arc::downgrade(self);
            if let Ok(w) = DirWatch::start_named("dir-watch-link", &dir, FALLBACK, POLL, move || notify(&me)) {
                st.watches.insert(dir.clone(), w);
            }
        }
        st.tracked.insert(id, Tracked { dir, link, seen: None });
        st.changed = true;
        if !st.started {
            st.started = true;
            let me = Arc::clone(self);
            if std::thread::Builder::new().name("claude-link".into()).spawn(move || me.run()).is_err() {
                st.started = false;
            }
        }
        drop(st);
        self.wake.notify_one();
    }

    /// Stops following tab `id` (its process ended); its folder's watch stops with its last tab.
    pub fn untrack(&self, id: SessionId) {
        let gone = {
            let mut st = self.state.lock().unwrap();
            match st.tracked.remove(&id) {
                Some(t) if !st.tracked.values().any(|o| o.dir == t.dir) => st.watches.remove(&t.dir),
                _ => None,
            }
        };
        // Dropped outside the lock: dropping a watch joins its thread, which may be waiting for the
        // lock to deliver a notification (a deadlock, seen as l4's hang under load).
        drop(gone);
    }

    /// Pid files read so far.
    pub fn reads(&self) -> u64 {
        self.state.lock().unwrap().reads
    }

    pub fn stop(&self) {
        let mut st = self.state.lock().unwrap();
        st.stop = true;
        let watches = std::mem::take(&mut st.watches);
        drop(st);
        // Outside the lock, as in `untrack`.
        drop(watches);
        self.wake.notify_one();
    }

    fn run(&self) {
        let mut st = self.state.lock().unwrap();
        loop {
            if st.stop {
                return;
            }
            let now = Instant::now();
            let changed = std::mem::take(&mut st.changed);
            // A folder not watched (not there yet) is polled.
            let polled: Vec<PathBuf> = st.tracked.values().map(|t| t.dir.clone()).filter(|d| !st.watches.contains_key(d)).collect();
            let mut reports = Vec::new();
            let mut statuses = Vec::new();
            let ids: Vec<SessionId> = st.tracked.keys().copied().collect();
            for id in ids {
                let Some(t) = st.tracked.get(&id) else { continue };
                let due = t.link.retry_due(now);
                let look = changed || due || polled.contains(&t.dir);
                let path = t.dir.join(pid_file_name(t.link.pid()));
                let meta = std::fs::metadata(&path).ok().map(|m| (m.len(), m.modified().unwrap_or(SystemTime::UNIX_EPOCH)));
                let (pid, seen) = (t.link.pid(), t.seen);
                let read = if look && (due || meta != seen) {
                    st.reads += 1;
                    Some(read_file(&path, pid))
                } else {
                    None
                };
                let t = st.tracked.get_mut(&id).unwrap();
                if read.is_some() {
                    t.seen = meta;
                }
                if let Some(Read::File(f)) = &read
                    && pidfile::accepts(f, pid, t.link.proc_start())
                {
                    statuses.push((id, (f.status.as_deref() == Some("waiting")).then(|| f.waiting_for.clone()).flatten(), f.status.clone()));
                }
                if let Some(r) = read
                    && let Some(c) = t.link.read(r, now)
                {
                    reports.push((id, c));
                }
            }
            if !reports.is_empty() || !statuses.is_empty() {
                drop(st);
                for (id, c) in reports {
                    (self.report)(id, c);
                }
                if let Some(f) = self.on_status.get() {
                    for (id, w, status) in statuses {
                        f(id, w, status);
                    }
                }
                st = self.state.lock().unwrap();
                continue;
            }
            // Timeouts: asked outside the lock (the prompt check takes the sessions lock).
            let pending: Vec<SessionId> = st.tracked.iter().filter(|(_, t)| t.link.deadline(now).is_some_and(|d| d <= now) && !t.link.retry_due(now)).map(|(id, _)| *id).collect();
            if !pending.is_empty() {
                drop(st);
                let ready: Vec<(SessionId, bool)> = pending.iter().map(|&id| (id, (self.at_prompt)(id))).collect();
                st = self.state.lock().unwrap();
                let mut out = Vec::new();
                for (id, at_prompt) in ready {
                    if let Some(t) = st.tracked.get_mut(&id)
                        && let Some(c) = t.link.tick(Instant::now(), at_prompt)
                    {
                        out.push((id, c));
                    }
                }
                if !out.is_empty() {
                    drop(st);
                    for (id, c) in out {
                        (self.report)(id, c);
                    }
                    st = self.state.lock().unwrap();
                    continue;
                }
            }
            let now = Instant::now();
            let mut next = st.tracked.values().filter_map(|t| t.link.deadline(now)).min();
            if !polled.is_empty() {
                next = Some(next.map_or(now + POLL, |n| n.min(now + POLL)));
            }
            if st.changed || st.stop {
                continue;
            }
            st = match next {
                Some(at) => self.wake.wait_timeout(st, at.saturating_duration_since(now)).unwrap().0,
                None => self.wake.wait(st).unwrap(),
            };
        }
    }
}

/// The pid-file watch as Claude's [`crate::agents::link::Linker`] (the adapters plan, Task A3): a
/// tab is followed by its process's id and creation time, pending, or linked from the start for a
/// Resume (L7).
impl crate::agents::link::Linker for Arc<PidWatch> {
    fn track(&self, tab: crate::agents::link::TabProcess, home: &Path, known: Option<(String, Option<String>)>) {
        let link = match known {
            Some((conv, cwd)) => Link::linked(tab.pid, tab.proc_start, tab.spawned, conv, cwd),
            None => Link::new(tab.pid, tab.proc_start, tab.spawned),
        };
        PidWatch::track(self, tab.id, home, link);
    }

    fn untrack(&self, id: SessionId) {
        PidWatch::untrack(self, id);
    }

    fn on_status(&self, f: OnStatus) {
        PidWatch::on_status(self, f);
    }

    fn reads(&self) -> u64 {
        PidWatch::reads(self)
    }

    fn stop(&self) {
        PidWatch::stop(self);
    }
}

fn notify(me: &Weak<PidWatch>) {
    if let Some(w) = me.upgrade() {
        w.state.lock().unwrap().changed = true;
        w.wake.notify_one();
    }
}

/// One read of `path`, `pid`'s pid file. A file being written (a sharing violation) reads as torn.
fn read_file(path: &Path, pid: u32) -> Read {
    match std::fs::read(path) {
        Ok(bytes) => pidfile::parse(&bytes, pid),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Read::Missing,
        Err(_) => Read::Torn,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;
    use crate::agents::claude::link::State;

    const START: u64 = 134_400_535_615_276_130;
    const A: &str = "475f712f-ca6b-429a-b5e9-acf779222fa9";
    const B: &str = "2488c0af-87b6-4c99-9c91-69d76b18fc88";

    fn pid_file(dir: &Path, pid: u32, proc_start: u64, id: &str) {
        let tmp = dir.join(format!("{pid}.tmp"));
        std::fs::write(&tmp, format!(r#"{{"pid":{pid},"sessionId":"{id}","cwd":"C:\\w","procStart":"{proc_start}","status":"idle"}}"#)).unwrap();
        std::fs::rename(tmp, dir.join(pid_file_name(pid))).unwrap();
    }

    fn watch() -> (Arc<PidWatch>, mpsc::Receiver<(SessionId, Change)>) {
        let (tx, rx) = mpsc::channel();
        let tx = Mutex::new(tx);
        let w = PidWatch::new(Box::new(move |id, c| drop(tx.lock().unwrap().send((id, c)))), Box::new(|_| true));
        (w, rx)
    }

    fn next(rx: &mpsc::Receiver<(SessionId, Change)>) -> (SessionId, Change) {
        rx.recv_timeout(Duration::from_secs(10)).expect("no link change")
    }

    /// L4: two tabs in one folder, started together: each linked to its own file, by its own PID.
    #[test]
    fn l4_two_tabs_each_their_own_file() {
        let claude = tempfile::tempdir().unwrap();
        let sessions = claude.path().join("sessions");
        std::fs::create_dir(&sessions).unwrap();
        let (w, rx) = watch();
        w.track(1, claude.path(), Link::new(100, START, Instant::now()));
        w.track(2, claude.path(), Link::new(200, START + 620_000, Instant::now()));
        pid_file(&sessions, 100, START, A);
        pid_file(&sessions, 200, START + 620_000, B);
        let mut got = [next(&rx), next(&rx)];
        got.sort_by_key(|(id, _)| *id);
        assert_eq!(got[0], (1, Change::Linked { id: A.into(), cwd: Some(r"C:\w".into()), new_conversation: true }));
        assert_eq!(got[1], (2, Change::Linked { id: B.into(), cwd: Some(r"C:\w".into()), new_conversation: true }));
        w.stop();
    }

    /// L17: a pid file of a Claude Kaava did not start, and L14's stale file, are never linked; a
    /// notification reads only the tracked tabs' files, and only when they changed.
    #[test]
    fn other_files_are_never_read_and_unchanged_ones_not_again() {
        let claude = tempfile::tempdir().unwrap();
        let sessions = claude.path().join("sessions");
        std::fs::create_dir(&sessions).unwrap();
        let (w, rx) = watch();
        pid_file(&sessions, 100, START - 1, B); // stale: another process had PID 100
        w.track(1, claude.path(), Link::new(100, START, Instant::now()));
        std::thread::sleep(Duration::from_millis(300));
        assert!(rx.try_recv().is_err(), "linked by a stale file");
        let before = w.reads();
        for pid in 300..310 {
            pid_file(&sessions, pid, START, A); // other Claudes, outside Kaava
        }
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(w.reads(), before, "another program's file, or an unchanged one, was read");
        pid_file(&sessions, 100, START, A);
        assert_eq!(next(&rx), (1, Change::Linked { id: A.into(), cwd: Some(r"C:\w".into()), new_conversation: true }));
        w.stop();
    }

    /// A folder Claude has not made yet is looked at until it is there.
    #[test]
    fn a_sessions_folder_made_later_is_found() {
        let claude = tempfile::tempdir().unwrap();
        let (w, rx) = watch();
        w.track(1, claude.path(), Link::new(100, START, Instant::now()));
        std::thread::sleep(Duration::from_millis(200));
        let sessions = claude.path().join("sessions");
        std::fs::create_dir(&sessions).unwrap();
        pid_file(&sessions, 100, START, A);
        assert!(matches!(next(&rx), (1, Change::Linked { .. })));
        w.untrack(1);
        w.stop();
    }

    /// Stopping (or untracking) while notifications pour in never hangs: a watch is dropped outside
    /// the lock its thread takes to notify. Bounded: the stops run on a thread watched for 20 s.
    #[test]
    fn stopping_under_notifications_never_hangs() {
        let (done_tx, done_rx) = mpsc::channel();
        std::thread::spawn(move || {
            for round in 0..40 {
                let claude = tempfile::tempdir().unwrap();
                let sessions = claude.path().join("sessions");
                std::fs::create_dir(&sessions).unwrap();
                let (w, _rx) = watch();
                w.track(1, claude.path(), Link::new(100, START, Instant::now()));
                let stop_writing = Arc::new(std::sync::atomic::AtomicBool::new(false));
                let writer = {
                    let (stop, dir) = (stop_writing.clone(), sessions.clone());
                    std::thread::spawn(move || {
                        let mut i = 0u32;
                        while !stop.load(std::sync::atomic::Ordering::SeqCst) {
                            std::fs::write(dir.join(format!("{}.json", 1000 + i % 8)), b"{}").unwrap();
                            i += 1;
                        }
                    })
                };
                std::thread::sleep(Duration::from_millis(5));
                if round % 2 == 0 {
                    w.untrack(1);
                }
                w.stop();
                stop_writing.store(true, std::sync::atomic::Ordering::SeqCst);
                writer.join().unwrap();
            }
            let _ = done_tx.send(());
        });
        done_rx.recv_timeout(Duration::from_secs(20)).expect("a stop under notifications hung (a watch dropped under the lock)");
    }

    #[test]
    fn a_link_state_starts_pending() {
        assert_eq!(Link::new(1, START, Instant::now()).state(), &State::Pending);
    }
}
