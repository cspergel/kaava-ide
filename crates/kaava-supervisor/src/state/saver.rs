//! When each session's screen is saved (Phase 1 plan, Task 7; the persistence research §3.4): the
//! schedule, pure. No clock and no thread here: the caller says what happened and when, and asks
//! what is due.
//!
//! A session is **dirty** when output was delivered (or it was resized) since its last save. A
//! dirty session whose screen is saved at all is due:
//! - [`IDLE`] (2 s) after its latest output: it went quiet;
//! - [`PERIOD`] (30 s) after its last save (or after it became dirty, if it never saved) while it
//!   keeps writing, [`HEAVY_PERIOD`] (60 s) while it is heavy (a flood: the hidden-tab token bucket
//!   says so), plus its stagger, so sessions do not all save in the same tick;
//!
//! whichever comes first. An exit, a `flush` and a stop save at once whatever is dirty
//! ([`Schedule::dirty`]); that is the caller's to do. With nothing dirty, nothing is due and
//! [`Schedule::next`] is `None`: no timer is armed.

use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use kaava_ipc::SessionId;

/// A session that went quiet is saved this long after its latest output.
pub const IDLE: Duration = Duration::from_secs(2);
/// A session that keeps writing is saved this long after its last save.
pub const PERIOD: Duration = Duration::from_secs(30);
/// As [`PERIOD`], for a heavy (flooding) session: settling its held lines costs more under the lock.
pub const HEAVY_PERIOD: Duration = Duration::from_secs(60);
/// Sessions' periodic saves are spread over this many slots of [`STAGGER_STEP`].
pub const STAGGER_SLOTS: u32 = 10;
pub const STAGGER_STEP: Duration = Duration::from_millis(100);

#[derive(Debug, Clone)]
struct Entry {
    /// Its screen is saved at all (saving on for it, and the restore mode keeps screens).
    saves: bool,
    /// When it became dirty (`None`: clean).
    dirty_since: Option<Instant>,
    last_output: Option<Instant>,
    last_save: Option<Instant>,
    heavy: bool,
    stagger: Duration,
}

/// Every session's save schedule.
#[derive(Debug, Default)]
pub struct Schedule {
    sessions: HashMap<SessionId, Entry>,
    added: u32,
}

impl Schedule {
    /// A new session, clean. `saves`: its screen is saved at all.
    pub fn add(&mut self, id: SessionId, saves: bool) {
        let stagger = STAGGER_STEP * (self.added % STAGGER_SLOTS);
        self.added += 1;
        self.sessions.insert(id, Entry { saves, dirty_since: None, last_output: None, last_save: None, heavy: false, stagger });
    }

    pub fn remove(&mut self, id: SessionId) {
        self.sessions.remove(&id);
    }

    /// Saving turned on or off for it.
    pub fn set_saves(&mut self, id: SessionId, saves: bool) {
        if let Some(e) = self.sessions.get_mut(&id) {
            e.saves = saves;
        }
    }

    /// Output was delivered at `now`; `heavy`: the session floods (its period is the longer one).
    pub fn output(&mut self, id: SessionId, now: Instant, heavy: bool) {
        if let Some(e) = self.sessions.get_mut(&id) {
            e.dirty_since.get_or_insert(now);
            e.last_output = Some(now);
            e.heavy = heavy;
        }
    }

    /// It was resized at `now`: its screen changed as output would change it.
    pub fn resized(&mut self, id: SessionId, now: Instant) {
        let heavy = self.sessions.get(&id).is_some_and(|e| e.heavy);
        self.output(id, now, heavy);
    }

    /// Its screen was saved at `now` (with everything delivered up to then): clean again.
    pub fn saved(&mut self, id: SessionId, now: Instant) {
        if let Some(e) = self.sessions.get_mut(&id) {
            e.dirty_since = None;
            e.last_save = Some(now);
        }
    }

    /// When it is due, if it is dirty and saves.
    pub fn deadline(&self, id: SessionId) -> Option<Instant> {
        self.sessions.get(&id).and_then(Self::due_at)
    }

    fn due_at(e: &Entry) -> Option<Instant> {
        let since = e.dirty_since.filter(|_| e.saves)?;
        let period = if e.heavy { HEAVY_PERIOD } else { PERIOD };
        let periodic = e.last_save.unwrap_or(since) + period + e.stagger;
        let idle = e.last_output.unwrap_or(since) + IDLE;
        Some(idle.min(periodic))
    }

    /// The earliest deadline of any session (`None`: nothing is dirty, nothing armed).
    pub fn next(&self) -> Option<Instant> {
        self.sessions.values().filter_map(Self::due_at).min()
    }

    /// The sessions due at `now` (a deadline at `now` is due), earliest first.
    pub fn due(&self, now: Instant) -> Vec<SessionId> {
        let mut due: Vec<(Instant, SessionId)> = self.sessions.iter().filter_map(|(id, e)| Self::due_at(e).filter(|at| *at <= now).map(|at| (at, *id))).collect();
        due.sort();
        due.into_iter().map(|(_, id)| id).collect()
    }

    /// Every dirty session that saves (a flush, a stop), by id.
    pub fn dirty(&self) -> Vec<SessionId> {
        let mut v: Vec<SessionId> = self.sessions.iter().filter(|(_, e)| e.saves && e.dirty_since.is_some()).map(|(id, _)| *id).collect();
        v.sort_unstable();
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    /// Runs `sched` from `t0` to `t0 + until` in 1 ms steps, the caller's `each` feeding it at each
    /// step, saving whatever is due as the saver thread would. Returns the save times, in ms from `t0`.
    fn run(sched: &mut Schedule, t0: Instant, until: Duration, mut each: impl FnMut(&mut Schedule, Duration, Instant)) -> Vec<(SessionId, u64)> {
        let mut saves = Vec::new();
        let mut t = Duration::ZERO;
        while t <= until {
            let now = t0 + t;
            each(sched, t, now);
            for id in sched.due(now) {
                sched.saved(id, now);
                saves.push((id, t.as_millis() as u64));
            }
            t += MS;
        }
        saves
    }

    #[test]
    fn one_chunk_then_quiet_is_saved_once_two_seconds_later() {
        let (mut s, t0) = (Schedule::default(), Instant::now());
        s.add(1, true);
        s.output(1, t0, false);
        assert_eq!(s.next(), Some(t0 + IDLE));
        assert_eq!(s.due(t0 + IDLE - MS), Vec::<SessionId>::new(), "due 1 ms early");
        assert_eq!(s.due(t0 + IDLE), [1], "due at exactly 2 s");
        let saves = run(&mut s, t0, Duration::from_secs(600), |_, _, _| {});
        assert_eq!(saves, [(1, 2000)]);
        assert_eq!(s.next(), None, "a clean session arms nothing");
    }

    #[test]
    fn continuous_output_is_saved_every_30_s_and_a_heavy_session_every_60_s() {
        let (mut s, t0) = (Schedule::default(), Instant::now());
        s.add(1, true);
        let writing = |heavy| move |s: &mut Schedule, t: Duration, now: Instant| {
            if t.as_millis().is_multiple_of(100) {
                s.output(1, now, heavy);
            }
        };
        assert_eq!(run(&mut s, t0, Duration::from_secs(95), writing(false)), [(1, 30_000), (1, 60_000), (1, 90_000)]);
        let (mut s, t0) = (Schedule::default(), Instant::now());
        s.add(1, true);
        assert_eq!(run(&mut s, t0, Duration::from_secs(95), writing(true)), [(1, 60_000)]);
    }

    #[test]
    fn writing_then_stopping_is_saved_two_seconds_after_the_last_output() {
        let (mut s, t0) = (Schedule::default(), Instant::now());
        s.add(1, true);
        let saves = run(&mut s, t0, Duration::from_secs(60), |s, t, now| {
            if t.as_millis() % 100 == 0 && t < Duration::from_secs(10) {
                s.output(1, now, false);
            }
        });
        assert_eq!(saves, [(1, 9_900 + 2_000)]);
    }

    #[test]
    fn sessions_are_staggered_so_they_do_not_save_in_one_tick() {
        let (mut s, t0) = (Schedule::default(), Instant::now());
        for id in 1..=3 {
            s.add(id, true);
        }
        let saves = run(&mut s, t0, Duration::from_secs(31), |s, t, now| {
            if t.as_millis() % 100 == 0 {
                for id in 1..=3 {
                    s.output(id, now, false);
                }
            }
        });
        assert_eq!(saves, [(1, 30_000), (2, 30_100), (3, 30_200)]);
    }

    #[test]
    fn a_flush_saves_every_dirty_session_and_none_that_is_clean_or_does_not_save() {
        let (mut s, t0) = (Schedule::default(), Instant::now());
        for (id, saves) in [(1, true), (2, true), (3, false), (4, true)] {
            s.add(id, saves);
        }
        s.output(1, t0, false);
        s.output(3, t0, false);
        s.resized(4, t0);
        assert_eq!(s.dirty(), [1, 4]);
        s.saved(1, t0 + MS);
        assert_eq!(s.dirty(), [4]);
    }

    #[test]
    fn a_session_whose_screen_is_not_saved_is_never_due() {
        let (mut s, t0) = (Schedule::default(), Instant::now());
        s.add(1, false);
        let saves = run(&mut s, t0, Duration::from_secs(70), |s, t, now| {
            if t.as_millis() % 100 == 0 {
                s.output(1, now, false);
            }
        });
        assert_eq!(saves, []);
        assert_eq!(s.next(), None, "a session that does not save arms nothing");
        // Turned on: it is due as any.
        s.set_saves(1, true);
        assert!(s.next().is_some());
        s.remove(1);
        assert_eq!(s.next(), None);
    }

    #[test]
    fn nothing_dirty_nothing_armed_for_ten_minutes() {
        let (mut s, t0) = (Schedule::default(), Instant::now());
        for id in 1..=9 {
            s.add(id, true);
        }
        let mut armed = 0;
        let saves = run(&mut s, t0, Duration::from_secs(600), |s, _, _| armed += usize::from(s.next().is_some()));
        assert_eq!((saves.len(), armed), (0, 0));
    }
}
