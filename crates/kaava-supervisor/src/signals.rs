//! The `signals` stream (docs/plans/2026-11-24-kaava-look.md, Task 13): what a session's output
//! says about it ([`crate::vt::OutputSignals`]: its title, the cursor's visibility, OSC 9;4
//! progress, bells), settled and coalesced before it is sent to the clients that watch it.
//!
//! - **Settled.** The facts are sent once they have held for [`HOLD`] (300 ms) with no change in
//!   any of them: the rule of docs/research/2026-11-24-claude-terminal-signals.md. Claude Code
//!   hides the cursor around every frame it draws, and at the end of a turn that asks for a
//!   permission its title turns idle a moment before its prompt hides the cursor; the hold absorbs
//!   both, so a client is never told "idle" for that moment (a false "done"). A spinner's turn is no
//!   change here: Codex and Grok turn theirs every 100 ms or so, and "working" would never hold.
//! - **Coalesced.** At most one message per [`MIN_GAP`] (250 ms) per session, the last state
//!   winning. A bell is sent at the next chance, with the settled facts as they are.
//! - **Quiet costs nothing.** [`Settler::poll`] says when it must look again only while something
//!   is pending; with nothing changing, no timer is armed and nothing is sent.
//! - **A spinner's turn is told only where it is seen** ([`Teller`], one per watching client). A
//!   message whose only change from what that client was told is the turn of the spinner glyph in
//!   the title ([`spinner_only`]) is sent at most once per [`SPINNER_GAP`] (1 s), and only for the
//!   session the client shows (its `focus`). For every other session it is not sent at all, until
//!   that session is shown. Claude Code turns its title's glyph about once a second per working
//!   session, which tells nothing new to a client that does not draw that title. Every other
//!   change (a new text, the idle mark, the cursor, progress, a bell) goes out as it settles.
//!
//! Pure: every call is given the time it is made at, so tests drive it with a clock of their own.
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use kaava_ipc::SessionId;

use crate::vt::OutputSignals;

/// How long the facts must hold, unchanged, before they count.
pub const HOLD: Duration = Duration::from_millis(300);
/// The least time between two messages of one session: at most 4 a second.
pub const MIN_GAP: Duration = Duration::from_millis(250);

/// The least time between two spinner turns told to a client, for the session it shows.
pub const SPINNER_GAP: Duration = Duration::from_secs(1);

/// The mark Claude Code puts before its title when it is not working (`✳ topic`). It is not a
/// spinner glyph: a change to or from it is a change of state, never a turn. The desktop's Claude
/// adapter reads it the same way (`apps/desktop/src/state/agents.ts`).
const IDLE_MARK: char = '\u{2733}';

/// A title's spinner glyph and the text after it: one glyph that is not a letter, a digit, a space
/// or [`IDLE_MARK`], then a space (a braille one may be all of it).
fn spinner(title: &str) -> Option<(char, &str)> {
    let mut chars = title.chars();
    let glyph = chars.next()?;
    // A braille one may stand alone (a title with nothing else to say).
    let text = match chars.as_str() {
        "" if ('\u{2801}'..='\u{28ff}').contains(&glyph) => "",
        rest => rest.strip_prefix(' ')?,
    };
    (!glyph.is_alphanumeric() && !glyph.is_whitespace() && glyph != IDLE_MARK).then_some((glyph, text))
}

/// `next` differs from `told` only by the turn of the title's spinner glyph: the same text after
/// another spinner glyph, the same cursor and the same progress.
pub fn spinner_only(told: &Facts, next: &Facts) -> bool {
    let turned = match (told.title.as_deref().and_then(spinner), next.title.as_deref().and_then(spinner)) {
        (Some((a, text_a)), Some((b, text_b))) => a != b && text_a == text_b,
        _ => false,
    };
    turned && told.cursor_hidden == next.cursor_hidden && told.progress == next.progress && told.agent == next.agent
}

/// The facts a message carries (see [`kaava_ipc::ServerMsg::Signals`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Facts {
    pub title: Option<String>,
    pub cursor_hidden: bool,
    pub progress: Option<(u8, u8)>,
    pub agent: Option<kaava_ipc::AgentReport>,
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
        let same = self.raw.title == s.title && self.raw.cursor_hidden == s.cursor_hidden && self.raw.progress == s.progress && self.raw.agent == s.agent;
        if !same {
            let was = std::mem::replace(&mut self.raw, Facts { title: s.title.clone(), cursor_hidden: s.cursor_hidden, progress: s.progress, agent: s.agent.clone() });
            // A spinner's turn says nothing new: the facts go on holding from when they came.
            if self.changed_at.is_none() || !spinner_only(&was, &self.raw) {
                self.changed_at = Some(now);
            }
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

    /// The facts that have held for [`HOLD`] as of the last [`Self::poll`], and whether a change
    /// since has not settled yet (the composer's checks: compose.rs).
    pub fn settled(&self) -> (&Facts, bool) {
        (&self.settled, self.changed_at.is_some())
    }

    /// The facts as of the last output, settled or not.
    pub fn raw(&self) -> &Facts {
        &self.raw
    }

    /// What clients that watch have been told (a new watcher is sent this first); `None` before
    /// any message.
    pub fn sent(&self) -> Option<&Facts> {
        self.sent_at.map(|_| &self.sent)
    }
}

/// What one client has been told of one session.
#[derive(Debug)]
struct Told {
    facts: Facts,
    at: Instant,
    /// The latest spinner turn not told yet.
    held: Option<Facts>,
}

/// What one watching client is told of each session's settled messages (see the module docs).
#[derive(Debug, Default)]
pub struct Teller {
    told: HashMap<SessionId, Told>,
}

impl Teller {
    /// The client was told `facts` of session `id` at `now` (what a new watcher is sent first).
    pub fn prime(&mut self, id: SessionId, facts: &Facts, now: Instant) {
        self.told.insert(id, Told { facts: facts.clone(), at: now, held: None });
    }

    /// Session `id` settled `msg` at `now`, or nothing (a check came due, or the client may show
    /// it now); `shown`: the client shows it. Gives the message to send this client now, if any,
    /// and when a spinner turn held back for it comes due (`None`: none is).
    pub fn step(&mut self, id: SessionId, msg: Option<&Message>, shown: bool, now: Instant) -> (Option<Message>, Option<Instant>) {
        if let Some(m) = msg {
            match self.told.get_mut(&id) {
                Some(t) if !m.bell && spinner_only(&t.facts, &m.facts) => t.held = Some(m.facts.clone()),
                Some(t) if !m.bell && t.facts == m.facts => t.held = None,
                _ => {
                    self.prime(id, &m.facts, now);
                    return (Some(m.clone()), None);
                }
            }
        }
        let Some(t) = self.told.get_mut(&id).filter(|t| shown && t.held.is_some()) else {
            return (None, None);
        };
        let due = t.at + SPINNER_GAP;
        if now < due {
            return (None, Some(due));
        }
        let facts = t.held.take().unwrap_or_default();
        t.facts = facts.clone();
        t.at = now;
        (Some(Message { facts, bell: false }), None)
    }

    /// Session `id` is gone: nothing more is kept of it.
    pub fn forget(&mut self, id: SessionId) {
        self.told.remove(&id);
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
        Facts { title: title.map(String::from), cursor_hidden: hidden, progress: None, agent: None }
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
    fn a_spinner_that_never_rests_does_not_hold_back_what_it_says() {
        // Codex 0.180 and Grok 2.0.31 turn theirs about every 100 ms while they work (2026-12-29).
        for title in [|c: char| format!("{c} Fix the cart | shop"), |c: char| c.to_string()] {
            let t0 = Instant::now();
            let mut s = Settler::default();
            s.observe(&out(Some("Fix the cart | shop"), false), t0);
            let mut got = run(&mut s, t0, Some(t0), t0 + 1000 * MS);
            let mut next = None;
            for i in 0..30u32 {
                let at = t0 + (1000 + i * 100) * MS;
                got.extend(run(&mut s, t0, next, at));
                s.observe(&out(Some(&title(['\u{280b}', '\u{2819}', '\u{2839}'][i as usize % 3])), false), at);
                next = s.poll(at).1;
            }
            let told = got.iter().find(|(_, m)| m.facts.title.as_deref().is_some_and(|t| t.starts_with(|c| ('\u{2801}'..='\u{28ff}').contains(&c))));
            assert_eq!(told.map(|(ms, _)| *ms), Some(1300), "working is told once it has held, whatever its spinner does");
            // Its end is a change like any other: held whole, from when it came.
            let end = t0 + 4000 * MS;
            s.observe(&out(Some("Fix the cart | shop"), false), end);
            let next = s.poll(end).1;
            assert_eq!(run(&mut s, t0, next, end + 1000 * MS).last(), Some(&(4300, Message { facts: facts(Some("Fix the cart | shop"), false), bell: false })));
        }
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
        assert_eq!(got, vec![(300, Message { facts: Facts { title: None, cursor_hidden: false, progress: Some((1, 40)), agent: None }, bell: false })]);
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

    // A spinner's turn, told only where it is seen (Teller).

    fn msg(title: &str, hidden: bool) -> Message {
        Message { facts: facts(Some(title), hidden), bell: false }
    }

    #[test]
    fn only_the_turn_of_a_spinner_glyph_is_spinner_only() {
        let f = |t: &str| facts(Some(t), false);
        assert!(spinner_only(&f("◐ Working on it"), &f("◑ Working on it")));
        assert!(spinner_only(&f("⠂ x"), &f("⠐ x")), "any glyph that is not a letter, a digit or a space");
        assert!(!spinner_only(&f("◐ Working on it"), &f("◐ Working on it")), "the same title is no turn");
        assert!(!spinner_only(&f("◐ Working on it"), &f("◑ Working on that")), "a new text");
        assert!(!spinner_only(&f("◐ topic"), &f("✳ topic")), "to the idle mark: a change of state");
        assert!(!spinner_only(&f("✳ topic"), &f("◐ topic")), "from the idle mark: a change of state");
        assert!(!spinner_only(&f("a topic"), &f("b topic")), "a letter is no glyph");
        assert!(!spinner_only(&f("1 topic"), &f("2 topic")), "nor a digit");
        assert!(!spinner_only(&f("◐topic"), &f("◑topic")), "a glyph and a space");
        assert!(!spinner_only(&facts(None, false), &f("◑ topic")));
        assert!(!spinner_only(&f("◐ topic"), &facts(Some("◑ topic"), true)), "the cursor changed");
        let p = Facts { progress: Some((1, 40)), ..f("◑ topic") };
        assert!(!spinner_only(&f("◐ topic"), &p), "progress changed");
    }

    #[test]
    fn a_session_not_shown_is_never_told_a_spinner_turn_until_it_is_shown() {
        let t0 = Instant::now();
        let mut t = Teller::default();
        assert_eq!(t.step(1, Some(&msg("◐ topic", false)), false, t0), (Some(msg("◐ topic", false)), None), "the first message goes");
        for i in 1..=20u32 {
            let title = if i % 2 == 1 { "◑ topic" } else { "◐ topic" };
            assert_eq!(t.step(1, Some(&msg(title, false)), false, t0 + i * 960 * MS), (None, None), "turn {i}: nothing, and no timer");
        }
        assert_eq!(t.step(1, None, false, t0 + 30_000 * MS), (None, None));
        t.step(1, Some(&msg("◑ topic", false)), false, t0 + 31_000 * MS);
        // Shown: the latest turn at once (it has waited well over a second).
        assert_eq!(t.step(1, None, true, t0 + 31_500 * MS), (Some(msg("◑ topic", false)), None));
        assert_eq!(t.step(1, None, true, t0 + 31_600 * MS), (None, None), "told: nothing more");
    }

    #[test]
    fn the_shown_session_is_told_a_spinner_turn_at_most_once_a_second_and_within_it() {
        let t0 = Instant::now();
        let mut t = Teller::default();
        t.step(1, Some(&msg("◐ topic", false)), true, t0);
        // A turn 1 ms short of a second after: held, due at exactly one second.
        assert_eq!(t.step(1, Some(&msg("◑ topic", false)), true, t0 + 999 * MS), (None, Some(t0 + SPINNER_GAP)));
        assert_eq!(t.step(1, None, true, t0 + SPINNER_GAP - MS), (None, Some(t0 + SPINNER_GAP)), "not before");
        assert_eq!(t.step(1, None, true, t0 + SPINNER_GAP), (Some(msg("◑ topic", false)), None), "at exactly one second");
        // A turn exactly a second after the last one told goes at once.
        let t1 = t0 + SPINNER_GAP;
        assert_eq!(t.step(1, Some(&msg("◐ topic", false)), true, t1 + SPINNER_GAP), (Some(msg("◐ topic", false)), None));
        // Two turns within the second: only the latest is told, once.
        let t2 = t1 + SPINNER_GAP;
        t.step(1, Some(&msg("◑ topic", false)), true, t2 + 300 * MS);
        assert_eq!(t.step(1, Some(&msg("⠂ topic", false)), true, t2 + 600 * MS), (None, Some(t2 + SPINNER_GAP)));
        assert_eq!(t.step(1, None, true, t2 + SPINNER_GAP), (Some(msg("⠂ topic", false)), None));
        // Back to what was told before the next is due: nothing to tell, nothing held.
        let t3 = t2 + SPINNER_GAP;
        t.step(1, Some(&msg("◑ topic", false)), true, t3 + 100 * MS);
        assert_eq!(t.step(1, Some(&msg("⠂ topic", false)), true, t3 + 200 * MS), (None, None));
        assert_eq!(t.step(1, None, true, t3 + 5000 * MS), (None, None));
    }

    #[test]
    fn a_change_of_state_right_after_a_held_turn_goes_at_once() {
        let t0 = Instant::now();
        for shown in [false, true] {
            let mut t = Teller::default();
            t.step(1, Some(&msg("◐ topic", false)), shown, t0);
            assert_eq!(t.step(1, Some(&msg("◑ topic", false)), shown, t0 + 300 * MS).0, None, "held");
            // The turn ends (the idle mark) 10 ms later, then a permission (the cursor hidden),
            // a new text, progress and a bell: each goes at once, though under a second apart.
            let done = msg("✳ topic", false);
            assert_eq!(t.step(1, Some(&done), shown, t0 + 310 * MS), (Some(done), None), "shown {shown}");
            let waiting = msg("✳ topic", true);
            assert_eq!(t.step(1, Some(&waiting), shown, t0 + 320 * MS), (Some(waiting), None));
            let working = msg("◐ topic", true);
            assert_eq!(t.step(1, Some(&working), shown, t0 + 330 * MS), (Some(working), None), "from the idle mark");
            let text = msg("◐ new topic", true);
            assert_eq!(t.step(1, Some(&text), shown, t0 + 340 * MS), (Some(text), None));
            let progress = Message { facts: Facts { progress: Some((1, 5)), ..facts(Some("◐ new topic"), true) }, bell: false };
            assert_eq!(t.step(1, Some(&progress), shown, t0 + 350 * MS), (Some(progress.clone()), None));
            // A bell that comes with a turn goes at once, with the turn.
            let rang = Message { facts: Facts { title: Some("◑ new topic".into()), ..progress.facts }, bell: true };
            assert_eq!(t.step(1, Some(&rang), shown, t0 + 360 * MS), (Some(rang), None));
        }
    }

    #[test]
    fn each_session_is_told_on_its_own_and_a_primed_one_counts_as_told() {
        let t0 = Instant::now();
        let mut t = Teller::default();
        t.prime(2, &facts(Some("◐ two"), false), t0);
        assert_eq!(t.step(2, Some(&msg("◑ two", false)), false, t0 + 2000 * MS).0, None, "primed: a turn of it");
        assert_eq!(t.step(1, Some(&msg("◑ one", false)), false, t0).0, Some(msg("◑ one", false)), "session 1: first");
        assert_eq!(t.step(2, None, true, t0 + 2000 * MS).0, Some(msg("◑ two", false)), "2 shown");
        assert_eq!(t.step(1, None, true, t0 + 2000 * MS).0, None, "1 has nothing held");
        t.forget(2);
        assert_eq!(t.step(2, Some(&msg("◐ two", false)), false, t0 + 3000 * MS).0, Some(msg("◐ two", false)), "forgotten: first again");
    }
}
