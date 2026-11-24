//! The `signals` stream (docs/plans/2026-11-24-kaava-look.md, Task 13): what a session's output
//! says about it ([`crate::vt::OutputSignals`]: its title, the cursor's visibility, OSC 9;4
//! progress, bells), settled and coalesced before it is sent to the clients that watch it.
//!
//! - **Settled.** The facts are sent once they have held for [`HOLD`] (300 ms) with no change in
//!   any of them: the rule of docs/research/2026-11-24-claude-terminal-signals.md. Claude Code
//!   hides the cursor around every frame it draws, and at the end of a turn that asks for a
//!   permission its title turns idle a moment before its prompt hides the cursor; the hold absorbs
//!   both, so a client is never told "idle" for that moment (a false "done").
//! - **Coalesced.** At most one message per [`MIN_GAP`] (250 ms) per session, the last state
//!   winning. A bell is sent at the next chance, with the settled facts as they are.
//! - **Quiet costs nothing.** [`Settler::poll`] says when it must look again only while something
//!   is pending; with nothing changing, no timer is armed and nothing is sent.
//!
//! Pure: every call is given the time it is made at, so tests drive it with a clock of their own.
use std::time::{Duration, Instant};

use crate::vt::OutputSignals;

/// How long the facts must hold, unchanged, before they count.
pub const HOLD: Duration = Duration::from_millis(300);
/// The least time between two messages of one session: at most 4 a second.
pub const MIN_GAP: Duration = Duration::from_millis(250);

/// The facts a message carries (see [`kaava_ipc::ServerMsg::Signals`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Facts {
    pub title: Option<String>,
    pub cursor_hidden: bool,
    pub progress: Option<(u8, u8)>,
}

/// One message to send: the settled facts, and whether a bell rang since the last one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub facts: Facts,
    pub bell: bool,
}

/// One session's signals, from the scanner's state to the messages it sends.
#[derive(Debug, Default)]
pub struct Settler {
    /// The facts as of the last output.
    raw: Facts,
    /// When `raw` last changed, while it has not held for [`HOLD`] yet.
    changed_at: Option<Instant>,
    /// The facts that have held.
    settled: Facts,
    /// What the last message said (clients that watch know this).
    sent: Facts,
    sent_at: Option<Instant>,
    /// The scanner's bell count as last seen.
    bells: u64,
    bell: bool,
}

impl Settler {
    /// The output delivered at `now` left the scanner's signals so.
    pub fn observe(&mut self, s: &OutputSignals, now: Instant) {
        if s.bells != self.bells {
            self.bells = s.bells;
            self.bell = true;
        }
        let same = self.raw.title == s.title && self.raw.cursor_hidden == s.cursor_hidden && self.raw.progress == s.progress;
        if !same {
            self.raw = Facts { title: s.title.clone(), cursor_hidden: s.cursor_hidden, progress: s.progress };
            self.changed_at = Some(now);
        }
    }

    /// The message to send at `now`, if one is due, and when to look again (`None`: nothing is
    /// pending, so no timer is needed).
    pub fn poll(&mut self, now: Instant) -> (Option<Message>, Option<Instant>) {
        if let Some(at) = self.changed_at
            && now >= at + HOLD
        {
            self.settled = self.raw.clone();
            self.changed_at = None;
        }
        let mut next = self.changed_at.map(|at| at + HOLD);
        let mut msg = None;
        if self.settled != self.sent || self.bell {
            let ready = self.sent_at.map_or(now, |at| at + MIN_GAP);
            if now >= ready {
                msg = Some(Message { facts: self.settled.clone(), bell: std::mem::take(&mut self.bell) });
                self.sent = self.settled.clone();
                self.sent_at = Some(now);
            } else {
                next = Some(next.map_or(ready, |n| n.min(ready)));
            }
        }
        (msg, next)
    }

    /// What clients that watch have been told (a new watcher is sent this first); `None` before
    /// any message.
    pub fn sent(&self) -> Option<&Facts> {
        self.sent_at.map(|_| &self.sent)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    fn out(title: Option<&str>, hidden: bool) -> OutputSignals {
        OutputSignals { title: title.map(String::from), cursor_hidden: hidden, ..OutputSignals::default() }
    }

    fn facts(title: Option<&str>, hidden: bool) -> Facts {
        Facts { title: title.map(String::from), cursor_hidden: hidden, progress: None }
    }

    /// Runs `s` from `from` to `to`, polling at every due time it asks for (as the timer does),
    /// and returns the messages with their times (ms from `t0`).
    fn run(s: &mut Settler, t0: Instant, mut next: Option<Instant>, to: Instant) -> Vec<(u128, Message)> {
        let mut got = Vec::new();
        while let Some(at) = next.filter(|&at| at <= to) {
            let (m, n) = s.poll(at);
            if let Some(m) = m {
                got.push(((at - t0).as_millis(), m));
            }
            next = n;
        }
        got
    }

    #[test]
    fn a_change_is_sent_once_it_has_held_300_ms_and_then_nothing_more() {
        let t0 = Instant::now();
        let mut s = Settler::default();
        s.observe(&out(Some("◐ topic"), false), t0);
        let (m, next) = s.poll(t0);
        assert_eq!((m, next), (None, Some(t0 + HOLD)), "not before it has held");
        let (m, next) = s.poll(t0 + HOLD - MS);
        assert_eq!((m, next), (None, Some(t0 + HOLD)));
        let (m, next) = s.poll(t0 + HOLD);
        assert_eq!(m, Some(Message { facts: facts(Some("◐ topic"), false), bell: false }));
        assert_eq!(next, None, "nothing pending: no timer");
        assert_eq!(s.poll(t0 + 10 * HOLD), (None, None), "a quiet session sends nothing more");
    }

    #[test]
    fn a_contrary_change_restarts_the_hold_and_one_that_returns_sends_nothing() {
        let t0 = Instant::now();
        let mut s = Settler::default();
        s.observe(&out(Some("✳ topic"), false), t0);
        let first = run(&mut s, t0, Some(t0), t0 + 400 * MS);
        assert_eq!(first.len(), 1);
        // A frame drawn with the cursor hidden, shown again 10 ms later: no message.
        let t1 = t0 + 1000 * MS;
        s.observe(&out(Some("✳ topic"), true), t1);
        let (_, next) = s.poll(t1);
        s.observe(&out(Some("✳ topic"), false), t1 + 10 * MS);
        assert_eq!(run(&mut s, t0, next, t1 + 2000 * MS), vec![], "back to what was sent: nothing to say");
    }

    #[test]
    fn the_end_of_a_turn_that_asks_a_permission_is_never_sent_as_idle() {
        // The title turns idle, then 15 ms later the prompt hides the cursor: one message, waiting.
        let t0 = Instant::now();
        let mut s = Settler::default();
        s.observe(&out(Some("◐ topic"), false), t0);
        run(&mut s, t0, Some(t0), t0 + 1000 * MS);
        let t1 = t0 + 2000 * MS;
        s.observe(&out(Some("✳ topic"), false), t1);
        let (_, next) = s.poll(t1);
        s.observe(&out(Some("✳ topic"), true), t1 + 15 * MS);
        let (_, next2) = s.poll(t1 + 15 * MS);
        let got = run(&mut s, t0, next.min(next2), t1 + 2000 * MS);
        assert_eq!(got, vec![(2315, Message { facts: facts(Some("✳ topic"), true), bell: false })]);
    }

    #[test]
    fn at_most_one_message_per_250_ms_and_the_last_state_wins() {
        let t0 = Instant::now();
        let mut s = Settler::default();
        let mut next: Option<Instant> = None;
        let mut got = Vec::new();
        // A title every 50 ms for a second, each held long enough? No: each one changes it, so
        // none holds 300 ms until the last.
        for i in 0..20u32 {
            let at = t0 + i * 50 * MS;
            if let Some(n) = next.filter(|&n| n <= at) {
                let (m, n2) = s.poll(n);
                got.extend(m.map(|m| ((n - t0).as_millis(), m)));
                next = n2;
            }
            s.observe(&out(Some(&format!("t{i}")), false), at);
            let (m, n) = s.poll(at);
            got.extend(m.map(|m| ((at - t0).as_millis(), m)));
            next = match (next, n) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
        }
        got.extend(run(&mut s, t0, next, t0 + 5000 * MS));
        assert_eq!(got, vec![(1250, Message { facts: facts(Some("t19"), false), bell: false })]);

        // Changes that each hold 300 ms, 310 ms apart: each is sent, never two within 250 ms.
        let mut s = Settler::default();
        let mut times = Vec::new();
        let mut next = None;
        for i in 0..10u32 {
            let at = t0 + i * 310 * MS;
            for (ms, _) in run(&mut s, t0, next, at) {
                times.push(ms);
            }
            s.observe(&out(Some(&format!("t{i}")), false), at);
            next = s.poll(at).1;
        }
        times.extend(run(&mut s, t0, next, t0 + 10_000 * MS).into_iter().map(|(ms, _)| ms));
        assert_eq!(times.len(), 10);
        assert!(times.windows(2).all(|w| w[1] - w[0] >= 250), "{times:?}");
    }

    #[test]
    fn a_bell_is_sent_at_the_next_chance_with_the_facts_that_have_held() {
        let t0 = Instant::now();
        let mut s = Settler::default();
        s.observe(&out(Some("✳ topic"), false), t0);
        run(&mut s, t0, Some(t0), t0 + 400 * MS); // sent at 300
        let mut rang = out(Some("✳ topic"), false);
        rang.bells = 1;
        s.observe(&rang, t0 + 600 * MS);
        let (m, next) = s.poll(t0 + 600 * MS);
        assert_eq!(m, Some(Message { facts: facts(Some("✳ topic"), false), bell: true }));
        assert_eq!(next, None);
        // Two more bells 10 ms later: within 250 ms of the last message, so at 850, once.
        rang.bells = 3;
        s.observe(&rang, t0 + 610 * MS);
        let (m, next) = s.poll(t0 + 610 * MS);
        assert_eq!((m, next), (None, Some(t0 + 850 * MS)));
        let got = run(&mut s, t0, next, t0 + 5000 * MS);
        assert_eq!(got, vec![(850, Message { facts: facts(Some("✳ topic"), false), bell: true })]);
        // The same count again is no new bell.
        s.observe(&rang, t0 + 6000 * MS);
        assert_eq!(s.poll(t0 + 6000 * MS), (None, None));
    }

    #[test]
    fn progress_is_a_fact_like_the_others() {
        let t0 = Instant::now();
        let mut s = Settler::default();
        s.observe(&OutputSignals { progress: Some((1, 40)), ..OutputSignals::default() }, t0);
        let got = run(&mut s, t0, Some(t0), t0 + 1000 * MS);
        assert_eq!(got, vec![(300, Message { facts: Facts { title: None, cursor_hidden: false, progress: Some((1, 40)) }, bell: false })]);
    }

    #[test]
    fn what_watchers_were_told_is_kept_for_a_new_one() {
        let t0 = Instant::now();
        let mut s = Settler::default();
        assert_eq!(s.sent(), None, "nothing told yet");
        s.observe(&out(Some("a"), true), t0);
        run(&mut s, t0, Some(t0), t0 + 400 * MS);
        s.observe(&out(Some("b"), true), t0 + 500 * MS);
        assert_eq!(s.sent(), Some(&facts(Some("a"), true)), "the change not yet settled is not told");
    }
}
