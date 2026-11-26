//! When a session's timeline takes a frame (the review plan's §2.5): pure, as `state::saver` is.
//! No clock and no thread here: the caller says what happened and when, and asks what is due.
//!
//! - **Turn end:** the session settles idle after working (the signals' settled state, after
//!   their 300 ms hold). At once.
//! - **Needs you:** it settles waiting on the user. At once.
//! - **Prompt sent:** [`PROMPT_DELAY`] (1 s) after an Enter that followed printable input.
//! - **Working:** at most one per [`WORKING_EVERY`] (60 s) while it works, and only if output was
//!   delivered since the last frame of any kind. Its deadline is armed only by output while it
//!   works, so a session at its prompt arms nothing (V2, V4).
//! - **Exit:** the caller's, at the exit.
//!
//! A frame taken for any trigger counts as the last frame ([`Capture::taken`]): the next working
//! frame is a minute after it.

use std::time::{Duration, Instant};

/// A working session's frames are at least this far apart.
pub const WORKING_EVERY: Duration = Duration::from_secs(60);
/// A prompt's frame is taken this long after its Enter: the screen shows the prompt sent and the
/// first of the work it started.
pub const PROMPT_DELAY: Duration = Duration::from_secs(1);

/// Why a frame was taken: stored with it (`timeline_frames.trigger`), and the thinning order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum Trigger {
    TurnEnd = 1,
    NeedsYou = 2,
    Prompt = 3,
    Working = 4,
    Exit = 5,
}

impl Trigger {
    pub fn of(n: u8) -> Option<Self> {
        Some(match n {
            1 => Trigger::TurnEnd,
            2 => Trigger::NeedsYou,
            3 => Trigger::Prompt,
            4 => Trigger::Working,
            5 => Trigger::Exit,
            _ => return None,
        })
    }
}

/// What a session is doing, as its settled signals say (the desktop's `phase`,
/// `apps/desktop/src/state/agents.ts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Working,
    NeedsYou,
    Idle,
}

/// The phase settled signals say: working while the title starts with a spinner glyph (anything
/// but a letter, a digit, a space or `✳`, then a space); otherwise waiting on the user while the
/// cursor is hidden; otherwise idle. `None` when nothing was said yet (never a guess).
pub fn phase(title: Option<&str>, cursor_hidden: bool) -> Option<Phase> {
    let title = title?;
    let mut chars = title.chars();
    let spinner = chars.next().is_some_and(|g| !g.is_alphanumeric() && !g.is_whitespace() && g != '\u{2733}') && chars.as_str().starts_with(' ');
    Some(if spinner {
        Phase::Working
    } else if cursor_hidden {
        Phase::NeedsYou
    } else {
        Phase::Idle
    })
}

/// One session's capture state.
#[derive(Debug, Default, Clone)]
pub struct Capture {
    phase: Option<Phase>,
    /// Output delivered (its stream offset) as last told.
    output: u64,
    /// The offset and time of the last frame taken.
    last: Option<(u64, Instant)>,
    /// When working started (the anchor before any frame).
    working_since: Option<Instant>,
    working_due: Option<Instant>,
    prompt_due: Option<Instant>,
    /// Printable input since the last Enter.
    typed: bool,
}

impl Capture {
    /// The settled phase at `now`. A turn end or a Needs you is due at once (returned).
    pub fn phase(&mut self, p: Option<Phase>, now: Instant) -> Option<Trigger> {
        let was = std::mem::replace(&mut self.phase, p);
        if p != Some(Phase::Working) {
            self.working_due = None;
            self.working_since = None;
        } else if was != Some(Phase::Working) {
            self.working_since = Some(now);
        }
        match (was, p) {
            (Some(Phase::Working), Some(Phase::Idle)) => Some(Trigger::TurnEnd),
            (w, Some(Phase::NeedsYou)) if w != Some(Phase::NeedsYou) => Some(Trigger::NeedsYou),
            _ => None,
        }
    }

    /// Output delivered up to stream offset `delivered`, at `now`.
    pub fn output(&mut self, delivered: u64, now: Instant) {
        self.output = delivered;
        if self.phase == Some(Phase::Working) && self.working_due.is_none() && self.moved() {
            let anchor = match (self.last, self.working_since) {
                (Some((_, at)), Some(since)) => at.max(since),
                (Some((_, at)), None) => at,
                (None, since) => since.unwrap_or(now),
            };
            self.working_due = Some((anchor + WORKING_EVERY).max(now));
        }
    }

    /// Input the user typed at `now`: an Enter after printable input makes a prompt frame due
    /// [`PROMPT_DELAY`] later.
    pub fn input(&mut self, bytes: &[u8], now: Instant) {
        let mut i = 0;
        while i < bytes.len() {
            match bytes[i] {
                // An escape sequence (an arrow, a paste's brackets) is not typing; a lone ESC (a
                // cancel) clears what was typed.
                0x1b => {
                    i += 1;
                    match bytes.get(i) {
                        None => self.typed = false,
                        Some(b'[' | b'O') => {
                            i += 1;
                            while bytes.get(i).is_some_and(|b| !(0x40..=0x7e).contains(b)) {
                                i += 1;
                            }
                        }
                        Some(_) => {}
                    }
                }
                b'\r' | b'\n' => {
                    if std::mem::take(&mut self.typed) {
                        self.prompt_due = Some(now + PROMPT_DELAY);
                    }
                }
                // Printable ASCII, or any byte of a UTF-8 character.
                0x20..=0x7e | 0x80.. => self.typed = true,
                _ => {}
            }
            i += 1;
        }
    }

    /// Output since the last frame.
    fn moved(&self) -> bool {
        self.last.is_none_or(|(at, _)| self.output > at)
    }

    /// The earliest deadline (`None`: nothing armed).
    pub fn deadline(&self) -> Option<Instant> {
        match (self.prompt_due, self.working_due) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// What is due at `now`, if anything: a prompt frame first. A working deadline with no output
    /// since the last frame is dropped (armed again by the next output).
    pub fn due(&mut self, now: Instant) -> Option<Trigger> {
        if self.prompt_due.is_some_and(|at| at <= now) {
            self.prompt_due = None;
            return Some(Trigger::Prompt);
        }
        if self.working_due.is_some_and(|at| at <= now) {
            self.working_due = None;
            if self.phase == Some(Phase::Working) && self.moved() {
                return Some(Trigger::Working);
            }
        }
        None
    }

    /// A frame was taken at `now` with output up to `delivered`. The working deadline moves to a
    /// minute after it (armed again by the next output).
    pub fn taken(&mut self, delivered: u64, now: Instant) {
        self.last = Some((delivered, now));
        self.working_due = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: Duration = Duration::from_secs(1);
    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn the_phase_is_read_as_the_desktop_reads_it() {
        assert_eq!(phase(Some("\u{2810} Fix the lint"), true), Some(Phase::Working));
        assert_eq!(phase(Some("\u{25d0} Fix"), false), Some(Phase::Working));
        assert_eq!(phase(Some("\u{2733} Fix the lint"), false), Some(Phase::Idle));
        assert_eq!(phase(Some("\u{2733} Fix the lint"), true), Some(Phase::NeedsYou));
        assert_eq!(phase(Some("Claude Code"), false), Some(Phase::Idle), "a letter is no spinner");
        assert_eq!(phase(Some("\u{25d0}Fix"), false), Some(Phase::Idle), "a spinner needs its space");
        assert_eq!(phase(None, true), None, "nothing said: no guess");
    }

    /// Drives a capture second by second as the saver thread would: `each` feeds it, whatever is
    /// due is taken. Returns the frames, in seconds from `t0`, with their triggers.
    fn run(c: &mut Capture, t0: Instant, secs: u64, mut each: impl FnMut(&mut Capture, u64, Instant) -> Option<Trigger>) -> Vec<(u64, Trigger)> {
        let mut out = Vec::new();
        let mut offset = 0;
        for t in 0..=secs {
            let now = t0 + S * t as u32;
            if let Some(trigger) = each(c, t, now) {
                c.taken(offset, now);
                out.push((t, trigger));
            }
            while let Some(trigger) = c.deadline().filter(|at| *at <= now).and_then(|_| c.due(now)) {
                c.taken(offset, now);
                out.push((t, trigger));
            }
            offset = c.output;
        }
        out
    }

    #[test]
    fn a_working_session_gets_one_frame_a_minute_and_its_turn_end() {
        let (mut c, t0) = (Capture::default(), Instant::now());
        let mut out = 0;
        let frames = run(&mut c, t0, 200, |c, t, now| {
            let fired = match t {
                0 => c.phase(Some(Phase::Working), now),
                190 => c.phase(Some(Phase::Idle), now),
                _ => None,
            };
            if t < 190 {
                out += 100;
                c.output(out, now);
            }
            fired
        });
        assert_eq!(frames, [(60, Trigger::Working), (120, Trigger::Working), (180, Trigger::Working), (190, Trigger::TurnEnd)]);
        assert_eq!(c.deadline(), None, "an idle session arms nothing");
    }

    #[test]
    fn no_frame_when_the_screen_did_not_change() {
        let (mut c, t0) = (Capture::default(), Instant::now());
        // Working, with output only in the first 10 s: one working frame at 60 s, then none.
        let frames = run(&mut c, t0, 300, |c, t, now| {
            let fired = if t == 0 { c.phase(Some(Phase::Working), now) } else { None };
            if t < 10 {
                c.output(t + 1, now);
            }
            fired
        });
        assert_eq!(frames, [(60, Trigger::Working)]);
        assert_eq!(c.deadline(), None, "no output since the last frame: nothing armed");
        // Output at 400 s: due at once (more than a minute after the last frame).
        c.output(50, t0 + 400 * S);
        assert_eq!(c.deadline(), Some(t0 + 400 * S));
    }

    #[test]
    fn a_working_deadline_is_exactly_a_minute_after_the_last_frame() {
        let (mut c, t0) = (Capture::default(), Instant::now());
        c.phase(Some(Phase::Working), t0);
        c.output(1, t0 + MS);
        assert_eq!(c.deadline(), Some(t0 + WORKING_EVERY));
        assert_eq!(c.due(t0 + WORKING_EVERY - MS), None, "1 ms early");
        // ... but it was not due, so it is still armed.
        assert_eq!(c.deadline(), Some(t0 + WORKING_EVERY));
        assert_eq!(c.due(t0 + WORKING_EVERY), Some(Trigger::Working), "due at exactly 60 s");
    }

    #[test]
    fn nothing_is_armed_at_a_prompt_for_ten_minutes() {
        let (mut c, t0) = (Capture::default(), Instant::now());
        c.phase(Some(Phase::Idle), t0);
        let mut armed = 0;
        let frames = run(&mut c, t0, 600, |c, t, now| {
            // A clock redraw: output while idle.
            c.output(t, now);
            armed += usize::from(c.deadline().is_some());
            None
        });
        assert_eq!((frames.len(), armed), (0, 0));
    }

    #[test]
    fn needs_you_and_a_turn_end_are_taken_at_once_and_only_on_the_change() {
        let (mut c, t0) = (Capture::default(), Instant::now());
        assert_eq!(c.phase(Some(Phase::Idle), t0), None, "the first idle is no turn end");
        assert_eq!(c.phase(Some(Phase::Working), t0 + S), None);
        assert_eq!(c.phase(Some(Phase::NeedsYou), t0 + 2 * S), Some(Trigger::NeedsYou));
        assert_eq!(c.phase(Some(Phase::NeedsYou), t0 + 3 * S), None, "still waiting: no second frame");
        assert_eq!(c.phase(Some(Phase::Working), t0 + 4 * S), None);
        assert_eq!(c.phase(Some(Phase::Idle), t0 + 5 * S), Some(Trigger::TurnEnd));
        assert_eq!(c.phase(Some(Phase::Idle), t0 + 6 * S), None);
        assert_eq!(c.phase(None, t0 + 7 * S), None);
        assert_eq!(c.phase(Some(Phase::NeedsYou), t0 + 8 * S), Some(Trigger::NeedsYou), "a permission at the prompt");
        assert_eq!(c.phase(Some(Phase::Idle), t0 + 9 * S), None, "answered without working: no turn end");
    }

    #[test]
    fn a_prompt_frame_is_due_a_second_after_an_enter_that_followed_typing() {
        let (mut c, t0) = (Capture::default(), Instant::now());
        c.input(b"\r", t0);
        assert_eq!(c.deadline(), None, "an Enter alone is no prompt");
        c.input(b"\x1b[A", t0);
        c.input(b"\r", t0);
        assert_eq!(c.deadline(), None, "an arrow is not typing");
        c.input("fix the lint ✓".as_bytes(), t0);
        c.input(b"\r", t0 + S);
        assert_eq!(c.deadline(), Some(t0 + S + PROMPT_DELAY));
        assert_eq!(c.due(t0 + S + PROMPT_DELAY - MS), None, "1 ms early");
        assert_eq!(c.due(t0 + S + PROMPT_DELAY), Some(Trigger::Prompt));
        assert_eq!(c.deadline(), None);
        c.input(b"\r", t0 + 5 * S);
        assert_eq!(c.deadline(), None, "an Enter after the prompt was sent is no new one");
    }

    #[test]
    fn a_prompt_frame_moves_the_next_working_frame() {
        let (mut c, t0) = (Capture::default(), Instant::now());
        c.phase(Some(Phase::Working), t0);
        c.input(b"go\r", t0 + 30 * S);
        c.output(1, t0 + 30 * S);
        // The prompt (31 s) comes first; the working frame then waits a minute after it.
        assert_eq!(c.due(t0 + 31 * S), Some(Trigger::Prompt));
        c.taken(1, t0 + 31 * S);
        c.output(2, t0 + 32 * S);
        assert_eq!(c.deadline(), Some(t0 + 91 * S));
    }

    #[test]
    fn triggers_round_trip_as_numbers() {
        for t in [Trigger::TurnEnd, Trigger::NeedsYou, Trigger::Prompt, Trigger::Working, Trigger::Exit] {
            assert_eq!(Trigger::of(t as u8), Some(t));
        }
        assert_eq!(Trigger::of(0), None);
        assert_eq!(Trigger::of(6), None);
    }
}
