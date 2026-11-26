//! The matcher (C§"The recommended linker"), pure: a Claude tab's process, the reads of its pid
//! file and the clock in; its link out. No file, thread or clock of its own, so every case of the
//! matrix (L1-L18) runs as a unit test.
//!
//! - **Pending** from the spawn. An accepted file ([`super::pidfile::accepts`]) links the tab to its
//!   `sessionId`; each later id (`/clear`, `/resume`, `/branch`) is a new conversation, reported as
//!   such (a new `agent_links` row); a changed `cwd` alone is an update.
//! - **A torn read** (Claude mid-write) is read again once, [`RETRY_AFTER`] later.
//! - **Not linked** once the tab has been pending [`NOT_LINKED_AFTER`] and is not showing the trust
//!   dialog (the trust dialog only delays the file, C§4: the terminal shows the cursor and a title
//!   once Claude is at its prompt). A file accepted later still links it.
//! - **Nothing unlinks a tab:** a deleted file (Claude's exit) or a bad one keeps the last link.

use std::time::{Duration, Instant};

use super::pidfile::{self, Read};

/// How soon a torn read is read again.
pub const RETRY_AFTER: Duration = Duration::from_millis(50);
/// How long a tab may be pending, at its prompt, before it is not linked.
pub const NOT_LINKED_AFTER: Duration = Duration::from_secs(10);
/// How often a pending tab past [`NOT_LINKED_AFTER`] that is not at its prompt is looked at again.
pub const READY_CHECK: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    Pending,
    Linked { id: String, cwd: Option<String> },
    NotLinked,
}

/// A change of a tab's link, to report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// Linked to `id`; `new_conversation`: an id it did not have just before (a new row).
    Linked { id: String, cwd: Option<String>, new_conversation: bool },
    NotLinked,
}

/// One Claude tab's link.
#[derive(Debug, Clone)]
pub struct Link {
    pid: u32,
    proc_start: u64,
    started: Instant,
    state: State,
    retry_at: Option<Instant>,
    retried: bool,
}

impl Link {
    /// The tab whose process is `pid`, created at `proc_start` (FILETIME ticks), started at `started`.
    pub fn new(pid: u32, proc_start: u64, started: Instant) -> Self {
        Self { pid, proc_start, started, state: State::Pending, retry_at: None, retried: false }
    }

    /// A tab linked already (Kaava's own Resume knows the id from the start, L7).
    pub fn linked(pid: u32, proc_start: u64, started: Instant, id: String, cwd: Option<String>) -> Self {
        Self { state: State::Linked { id, cwd }, ..Self::new(pid, proc_start, started) }
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// Its process's creation time (FILETIME ticks).
    pub fn proc_start(&self) -> u64 {
        self.proc_start
    }

    /// One read of the tab's pid file, at `now`.
    pub fn read(&mut self, read: Read, now: Instant) -> Option<Change> {
        self.retry_at = None;
        match read {
            Read::Torn if !self.retried => {
                self.retried = true;
                self.retry_at = Some(now + RETRY_AFTER);
                None
            }
            Read::Torn => None,
            Read::Missing | Read::Bad => {
                self.retried = false;
                None
            }
            Read::File(f) => {
                self.retried = false;
                if !pidfile::accepts(&f, self.pid, self.proc_start) {
                    return None; // a stale file of another process with this PID (L14)
                }
                let new_conversation = !matches!(&self.state, State::Linked { id, .. } if *id == f.session_id);
                if !new_conversation && matches!(&self.state, State::Linked { cwd, .. } if *cwd == f.cwd) {
                    return None;
                }
                self.state = State::Linked { id: f.session_id.clone(), cwd: f.cwd.clone() };
                Some(Change::Linked { id: f.session_id, cwd: f.cwd, new_conversation })
            }
        }
    }

    /// Whether a torn read is due to be read again.
    pub fn retry_due(&self, now: Instant) -> bool {
        self.retry_at.is_some_and(|at| at <= now)
    }

    /// The clock moved to `now`; `at_prompt`: the terminal shows Claude at its prompt (the cursor
    /// shown, a title set), not the trust dialog.
    pub fn tick(&mut self, now: Instant, at_prompt: bool) -> Option<Change> {
        if self.state == State::Pending && now.duration_since(self.started) >= NOT_LINKED_AFTER && at_prompt {
            self.state = State::NotLinked;
            return Some(Change::NotLinked);
        }
        None
    }

    /// When this link next needs looking at (`None`: only at a change of its file).
    pub fn deadline(&self, now: Instant) -> Option<Instant> {
        let timeout = (self.state == State::Pending).then(|| {
            let at = self.started + NOT_LINKED_AFTER;
            if at <= now { now + READY_CHECK } else { at }
        });
        match (self.retry_at, timeout) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::claude::pidfile::PidFile;

    const PID: u32 = 4242;
    const START: u64 = 134_400_535_615_276_130;
    const A: &str = "475f712f-ca6b-429a-b5e9-acf779222fa9";
    const B: &str = "2488c0af-87b6-4c99-9c91-69d76b18fc88";

    fn file(id: &str, cwd: &str) -> Read {
        Read::File(PidFile { pid: PID, proc_start: START, session_id: id.into(), cwd: Some(cwd.into()), status: Some("idle".into()), waiting_for: None, version: Some("2.1.330".into()) })
    }

    fn linked(id: &str, cwd: &str, new_conversation: bool) -> Option<Change> {
        Some(Change::Linked { id: id.into(), cwd: Some(cwd.into()), new_conversation })
    }

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    /// L1 (and L3, L10: a prompt, a transcript or a compaction leave the file's id as it is).
    #[test]
    fn l1_pending_then_linked_by_its_own_file_and_unchanged_by_the_same_file() {
        let t = Instant::now();
        let mut l = Link::new(PID, START, t);
        assert_eq!(l.state(), &State::Pending);
        assert_eq!(l.read(Read::Missing, t + ms(300)), None);
        assert_eq!(l.read(file(A, r"C:\w\a"), t + ms(900)), linked(A, r"C:\w\a", true));
        assert_eq!(l.read(file(A, r"C:\w\a"), t + ms(2000)), None, "the status changed, not the link");
        assert_eq!(l.state(), &State::Linked { id: A.into(), cwd: Some(r"C:\w\a".into()) });
    }

    /// L2: the trust dialog delays the file: pending while it shows, however long; linked after.
    #[test]
    fn l2_pending_through_the_trust_dialog() {
        let t = Instant::now();
        let mut l = Link::new(PID, START, t);
        for s in [10, 30, 300] {
            assert_eq!(l.tick(t + Duration::from_secs(s), false), None, "{s} s at the dialog");
        }
        assert_eq!(l.state(), &State::Pending);
        assert_eq!(l.read(file(A, r"C:\w"), t + Duration::from_secs(301)), linked(A, r"C:\w", true));
    }

    /// L5, L6, L8: `/clear`, `/resume <id>`, `/branch` and a fork are new ids: new conversations.
    #[test]
    fn l5_a_new_session_id_is_a_new_conversation() {
        let t = Instant::now();
        let mut l = Link::new(PID, START, t);
        l.read(file(A, r"C:\w"), t);
        assert_eq!(l.read(file(B, r"C:\w"), t + ms(1)), linked(B, r"C:\w", true));
        assert_eq!(l.read(file(A, r"C:\w"), t + ms(2)), linked(A, r"C:\w", true), "back to the first one: a new row too");
    }

    /// L7: Kaava's own Resume is linked from the start; its file only confirms it.
    #[test]
    fn l7_a_resume_is_linked_from_the_start() {
        let t = Instant::now();
        let mut l = Link::linked(PID, START, t, A.into(), Some(r"C:\w".into()));
        assert_eq!(l.read(file(A, r"C:\w"), t + ms(500)), None);
        assert_eq!(l.tick(t + Duration::from_secs(20), true), None, "never not linked");
    }

    /// L9, L12: a cwd that moves (a worktree, `/cd`) is an update of the same conversation, and the
    /// recorded spelling is kept exactly (lower case included).
    #[test]
    fn l9_l12_a_new_cwd_is_kept_as_spelled_and_is_not_a_new_conversation() {
        let t = Instant::now();
        let mut l = Link::new(PID, START, t);
        l.read(file(A, r"c:\users\user\scratch\g"), t);
        assert_eq!(l.state(), &State::Linked { id: A.into(), cwd: Some(r"c:\users\user\scratch\g".into()) });
        assert_eq!(l.read(file(A, r"C:\Users\USER\scratch\g\.claude\worktrees\wt1"), t + ms(1)), linked(A, r"C:\Users\USER\scratch\g\.claude\worktrees\wt1", false));
    }

    /// L13: Claude's exit deletes its file, a hard kill leaves it: either way the last link stays.
    #[test]
    fn l13_the_last_link_outlives_the_file() {
        let t = Instant::now();
        let mut l = Link::new(PID, START, t);
        l.read(file(A, r"C:\w"), t);
        assert_eq!(l.read(Read::Missing, t + ms(1)), None);
        assert_eq!(l.read(Read::Bad, t + ms(2)), None);
        assert_eq!(l.state(), &State::Linked { id: A.into(), cwd: Some(r"C:\w".into()) });
    }

    /// L14: a stale file of a dead process whose PID was reused never links; the child's own does.
    #[test]
    fn l14_a_stale_file_with_another_proc_start_is_rejected() {
        let t = Instant::now();
        let mut l = Link::new(PID, START, t);
        let stale = Read::File(PidFile { pid: PID, proc_start: START - 1, session_id: B.into(), cwd: None, status: None, waiting_for: None, version: None });
        assert_eq!(l.read(stale, t), None);
        assert_eq!(l.state(), &State::Pending);
        assert_eq!(l.read(file(A, r"C:\w"), t + ms(5)), linked(A, r"C:\w", true));
    }

    /// L15: a torn read is read again once, 50 ms later; a good second read links; two bad ones
    /// keep the state, and a tab never linked becomes not linked at its time.
    #[test]
    fn l15_a_torn_file_is_retried_once() {
        let t = Instant::now();
        let mut l = Link::new(PID, START, t);
        assert_eq!(l.read(Read::Torn, t), None);
        assert!(!l.retry_due(t + ms(49)), "retried before 50 ms");
        assert!(l.retry_due(t + ms(50)));
        assert_eq!(l.read(file(A, r"C:\w"), t + ms(50)), linked(A, r"C:\w", true));

        let mut l = Link::new(PID, START, t);
        l.read(Read::Torn, t);
        assert_eq!(l.read(Read::Torn, t + ms(50)), None);
        assert!(!l.retry_due(t + ms(5000)), "retried more than once");
        assert_eq!(l.state(), &State::Pending);
        assert_eq!(l.tick(t + NOT_LINKED_AFTER, true), Some(Change::NotLinked));
    }

    /// L16: no pid file ever: not linked 10 s after the start, exactly, once at the prompt; a file
    /// accepted after that still links it.
    #[test]
    fn l16_no_file_is_not_linked_after_ten_seconds() {
        let t = Instant::now();
        let mut l = Link::new(PID, START, t);
        assert_eq!(l.tick(t + NOT_LINKED_AFTER - ms(1), true), None, "a millisecond early");
        assert_eq!(l.tick(t + NOT_LINKED_AFTER, true), Some(Change::NotLinked));
        assert_eq!(l.tick(t + NOT_LINKED_AFTER + ms(1), true), None, "reported once");
        assert_eq!(l.state(), &State::NotLinked);
        assert_eq!(l.read(file(A, r"C:\w"), t + Duration::from_secs(30)), linked(A, r"C:\w", true));
    }

    #[test]
    fn the_deadline_is_the_retry_or_the_timeout_and_nothing_once_linked() {
        let t = Instant::now();
        let mut l = Link::new(PID, START, t);
        assert_eq!(l.deadline(t), Some(t + NOT_LINKED_AFTER));
        l.read(Read::Torn, t + ms(10));
        assert_eq!(l.deadline(t + ms(10)), Some(t + ms(60)));
        assert_eq!(l.deadline(t + NOT_LINKED_AFTER + ms(5)), Some(t + ms(60)), "the earlier of the two");
        l.read(Read::Missing, t + ms(60));
        assert_eq!(l.deadline(t + NOT_LINKED_AFTER + ms(5)), Some(t + NOT_LINKED_AFTER + ms(5) + READY_CHECK), "past the timeout, not at the prompt: looked at again");
        l.read(file(A, r"C:\w"), t + ms(70));
        assert_eq!(l.deadline(t + ms(70)), None, "linked: nothing but its file wakes it");
    }
}
