//! Kaava Remote's live view (docs/design/phone-remote, section 10.2; `kaava_ipc::remote`): a tab's
//! screen and the last of its history for a phone, as rows that changed. It attaches nothing: an
//! attached client answers the program's queries, and a phone must not.
//!
//! - **Rows have numbers for good:** `Engine::scrolled` counts the rows that left the top of the
//!   screen, so screen row `y` is row `top + y`, and stays that number in the history. A new
//!   picture copies the screen and only the rows that left it since the last ([`shoot`]), and sends
//!   those that differ. A resize, a cleared scrollback, the other screen, or more rows gone by than
//!   asked for start over (`full`).
//! - **When** ([`Book`], pure: the caller gives the clock): the first change at once, then at most
//!   ten pictures a second; two while output floods or only a spinner turns (typing from the phone
//!   brings the ten back). One picture is out at a time: the next is made after the phone's
//!   `view_ack`, from the newest screen, so a slow phone skips pictures and never falls behind. A
//!   quiet tab arms nothing.
//! - **Where:** one view per connection. The thread and the session lock are `session.rs`'s
//!   (`ViewTimers`); the runs are built and compared off the lock.

use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use alacritty_terminal::{grid::Dimensions, term::TermMode};
use kaava_ipc::{MAX_VIEW_LINES, RemoteRow, RemoteView, ServerMsg, SessionId};

use crate::{
    engine::Engine,
    peek::Sink,
    timeline::frame::{Frame, Grid, Run},
};

const QUICK: Duration = Duration::from_millis(100);
const SLOW: Duration = Duration::from_millis(500);
/// How long the phone's typing keeps the view quick.
const TYPING: Duration = Duration::from_secs(2);
/// Pictures in a row with at most [`SMALL_ROWS`] changed rows before the view slows.
const SMALL_RUN: u8 = 5;
const SMALL_ROWS: usize = 2;
/// Output faster than this, in bytes a second, is a flood.
const FLOOD: u64 = 256 * 1024;
/// History sent when a flood outran the view: enough to see, little to send.
const FLOOD_LINES: u16 = 50;

/// What makes two pictures one screen's: the size, which screen, and the scrollback's clears.
type Epoch = (u16, u16, bool, u64);
type Row = (Vec<Run>, bool);

/// What a view needs copied: its last picture's screen and top row, and the history it asked for.
#[derive(Debug, Clone, Copy)]
pub struct Want {
    known: Option<(Epoch, u64)>,
    lines: u16,
}

/// A copy of the rows a view needs, taken under the session lock.
pub struct Raw {
    epoch: Epoch,
    top: u64,
    full: bool,
    phone: bool,
    mouse: bool,
    delivered: u64,
    grid: Grid,
    wraps: Vec<bool>,
    history: u16,
}

/// The rows `want` lacks, from a settled engine; `delivered`: the session's output offset; `phone`:
/// a phone holds its size.
pub fn shoot(e: &Engine, want: Want, delivered: u64, phone: bool) -> Raw {
    let (term, mode) = (e.term(), e.mode());
    let grid = term.grid();
    let alt = mode.contains(TermMode::ALT_SCREEN);
    let epoch = (grid.columns() as u16, grid.screen_lines() as u16, alt, e.clears());
    let (top, held) = if alt { (0, 0) } else { (e.scrolled(), grid.history_size() as u64) };
    let gone = want.known.filter(|(was, at)| *was == epoch && *at <= top).map(|(_, at)| top - at);
    let next = gone.filter(|n| *n <= held.min(u64::from(want.lines)));
    let history = next.unwrap_or_else(|| {
        let most = if gone.is_some() { want.lines.min(FLOOD_LINES) } else { want.lines };
        held.min(u64::from(most))
    }) as u16;
    let (grid, wraps) = Grid::copy_with_history(e, history);
    Raw { epoch, top, full: next.is_none(), phone, mouse: mode.intersects(TermMode::MOUSE_MODE), delivered, grid, wraps, history }
}

struct Last {
    epoch: Epoch,
    top: u64,
    /// The screen's rows as sent.
    rows: Vec<Row>,
    cursor: Option<[u16; 2]>,
    mouse: bool,
    phone: bool,
    fast: bool,
}

struct Entry {
    sink: Sink,
    id: SessionId,
    lines: u16,
    /// Tells this view from a later one of the same connection while a picture is built.
    opened: u64,
    seq: u64,
    /// The picture the phone hasn't acknowledged.
    out: Option<u64>,
    building: bool,
    /// Something changed since the last copy.
    moved: bool,
    due: Option<Instant>,
    /// The last copy: when, and the output offset then.
    shot: Option<(Instant, u64)>,
    quick_until: Option<Instant>,
    small: u8,
    fast: bool,
    last: Option<Last>,
}

impl Entry {
    /// Arms the next picture if one is needed and may be made now.
    fn arm(&mut self, now: Instant) -> bool {
        if !self.moved || self.out.is_some() || self.building {
            return false;
        }
        let typing = self.quick_until.is_some_and(|t| now < t);
        let every = if self.fast || (self.small >= SMALL_RUN && !typing) { SLOW } else { QUICK };
        let at = self.shot.map_or(now, |(t, _)| (t + every).max(now));
        let sooner = self.due.is_none_or(|d| at < d);
        if sooner {
            self.due = Some(at);
        }
        sooner
    }
}

/// A picture to make: whose, and what it needs.
#[derive(Debug, Clone, Copy)]
pub struct Job {
    conn: usize,
    opened: u64,
    pub id: SessionId,
    pub want: Want,
}

/// Every open view (see the module docs). Pure: no clock, no thread, no lock.
#[derive(Default)]
pub struct Book {
    entries: HashMap<usize, Entry>,
    opened: u64,
}

impl Book {
    /// Opens `sink`'s view of session `id` with `lines` of history, its first picture due now. In
    /// place of the connection's last: that one's session, if nobody views it any more.
    pub fn open(&mut self, sink: Sink, id: SessionId, lines: u16, now: Instant) -> Option<SessionId> {
        self.opened += 1;
        let e = Entry { id, lines: lines.min(MAX_VIEW_LINES), opened: self.opened, seq: 0, out: None, building: false, moved: true, due: Some(now), shot: None, quick_until: None, small: 0, fast: false, last: None, sink };
        let old = self.entries.insert(e.sink.conn, e)?.id;
        (!self.viewed(old)).then_some(old)
    }

    /// Closes connection `conn`'s view (of `id` only, if given): its session, if nobody views it
    /// any more.
    pub fn close(&mut self, conn: usize, id: Option<SessionId>) -> Option<SessionId> {
        if id.is_some_and(|id| self.entries.get(&conn).is_none_or(|e| e.id != id)) {
            return None;
        }
        let old = self.entries.remove(&conn)?.id;
        (!self.viewed(old)).then_some(old)
    }

    /// The session connection `conn` views.
    pub fn of(&self, conn: usize) -> Option<SessionId> {
        self.entries.get(&conn).map(|e| e.id)
    }

    /// Closes every view: the sessions they were of.
    pub fn close_all(&mut self) -> Vec<SessionId> {
        self.entries.drain().map(|(_, e)| e.id).collect()
    }

    pub fn viewed(&self, id: SessionId) -> bool {
        self.entries.values().any(|e| e.id == id)
    }

    /// Session `id`'s screen may have changed. Whether a picture is due sooner than before.
    pub fn moved(&mut self, id: SessionId, now: Instant) -> bool {
        self.each(id, |e| {
            e.moved = true;
            e.arm(now)
        })
    }

    /// The phone typed into session `id`: its views are quick for a while.
    pub fn typed(&mut self, id: SessionId, now: Instant) -> bool {
        self.each(id, |e| {
            (e.quick_until, e.small) = (Some(now + TYPING), 0);
            e.arm(now)
        })
    }

    fn each(&mut self, id: SessionId, mut f: impl FnMut(&mut Entry) -> bool) -> bool {
        self.entries.values_mut().filter(|e| e.id == id).map(&mut f).filter(|sooner| *sooner).count() > 0
    }

    /// The phone has picture `seq` of session `id`.
    pub fn ack(&mut self, conn: usize, id: SessionId, seq: u64, now: Instant) -> bool {
        let Some(e) = self.entries.get_mut(&conn).filter(|e| e.id == id && e.out == Some(seq)) else { return false };
        e.out = None;
        e.arm(now)
    }

    /// The earliest deadline armed.
    pub fn next_due(&self) -> Option<Instant> {
        self.entries.values().filter_map(|e| e.due).min()
    }

    /// The pictures due at `now`, each marked as being made ([`Self::made`] or [`Self::gone`] next).
    pub fn due(&mut self, now: Instant) -> Vec<Job> {
        let mut jobs = Vec::new();
        for (conn, e) in &mut self.entries {
            if e.due.is_some_and(|at| at <= now) {
                (e.due, e.moved, e.building) = (None, false, true);
                let known = e.last.as_ref().map(|l| (l.epoch, l.top));
                jobs.push(Job { conn: *conn, opened: e.opened, id: e.id, want: Want { known, lines: e.lines } });
            }
        }
        jobs
    }

    /// `job`'s session has gone: so has its view.
    pub fn gone(&mut self, job: Job) {
        if self.entries.get(&job.conn).is_some_and(|e| e.opened == job.opened) {
            self.entries.remove(&job.conn);
        }
    }

    /// `job`'s copy, made at `now`, its rows built (`lines`): what to send, if anything changed.
    pub fn made(&mut self, job: Job, raw: &Raw, lines: Vec<Vec<Run>>, now: Instant) -> Option<(Sink, ServerMsg)> {
        let e = self.entries.get_mut(&job.conn).filter(|e| e.opened == job.opened)?;
        e.building = false;
        if let Some((at, was)) = e.shot {
            let ms = (now.saturating_duration_since(at).as_millis() as u64).max(1);
            e.fast = (raw.delivered - was) * 1000 / ms > FLOOD;
        }
        e.shot = Some((now, raw.delivered));
        let history = usize::from(raw.history);
        let first = raw.top - history as u64;
        let mut rows: Vec<Row> = lines.into_iter().zip(raw.wraps.iter().copied()).collect();
        let was: &[Row] = if raw.full { &[] } else { e.last.as_ref().map_or(&[], |l| &l.rows) };
        let changed: Vec<(u64, &Row)> = rows.iter().enumerate().filter(|(i, r)| was.get(*i) != Some(r)).map(|(i, r)| (first + i as u64, r)).collect();
        let cursor = raw.grid.cursor_row(raw.history);
        let same = |l: &Last| l.cursor == cursor && l.mouse == raw.mouse && l.phone == raw.phone && l.fast == e.fast;
        if !raw.full && changed.is_empty() && e.last.as_ref().is_some_and(|l| l.top == raw.top && same(l)) {
            e.arm(now);
            return None;
        }
        e.small = if changed.len() <= SMALL_ROWS && !raw.full { e.small.saturating_add(1) } else { 0 };
        let (styles, runs) = crate::peek::styled(changed.iter().map(|(_, r)| &r.0));
        let changed = changed.iter().zip(runs).map(|((at, r), runs)| RemoteRow { at: *at, runs, wrapped: r.1 }).collect();
        // Once more after a flood, output or not: to say it is over.
        e.moved |= e.fast;
        e.seq += 1;
        e.out = Some(e.seq);
        let (cols, screen, alt, _) = raw.epoch;
        let view = RemoteView { session_id: e.id, seq: e.seq, full: raw.full, cols, rows: screen, top: raw.top, phone: raw.phone, alt, mouse: raw.mouse, cursor, fast: e.fast, styles, changed };
        let rows = rows.split_off(history);
        e.last = Some(Last { epoch: raw.epoch, top: raw.top, rows, cursor, mouse: raw.mouse, phone: raw.phone, fast: e.fast });
        Some((e.sink.clone(), ServerMsg::View(Box::new(view))))
    }
}

impl Raw {
    /// Its rows as runs (off the session lock).
    pub fn build(&self) -> Vec<Vec<Run>> {
        Frame::build(&self.grid).lines
    }
}

#[cfg(test)]
mod tests {
    use std::{
        collections::BTreeMap,
        sync::{Arc, Mutex},
    };

    use super::*;

    const MS: Duration = Duration::from_millis(1);

    /// A phone: keeps the rows it is sent by their numbers, as the page does.
    #[derive(Default)]
    struct Phone {
        rows: BTreeMap<u64, String>,
        view: Option<RemoteView>,
    }

    impl Phone {
        fn take(&mut self, v: RemoteView) {
            if v.full {
                self.rows.clear();
            }
            for r in &v.changed {
                let mut text = String::new();
                for run in &r.runs {
                    while text.chars().count() < usize::from(run.0) {
                        text.push(' ');
                    }
                    text.push_str(&run.3);
                }
                self.rows.insert(r.at, text);
            }
            self.view = Some(v);
        }

        /// All it holds, oldest first: it must have no gap.
        fn text(&self) -> Vec<&str> {
            let first = *self.rows.keys().next().unwrap();
            assert!(self.rows.keys().copied().eq(first..first + self.rows.len() as u64), "a gap in its rows");
            self.rows.values().map(String::as_str).collect()
        }
    }

    struct World {
        book: Book,
        engine: Engine,
        delivered: u64,
        got: Arc<Mutex<Vec<ServerMsg>>>,
        phone: Phone,
        t: Instant,
    }

    impl World {
        fn new(cols: u16, rows: u16, lines: u16) -> Self {
            let got = Arc::new(Mutex::new(Vec::new()));
            let mut w = World { book: Book::default(), engine: Engine::new(cols, rows), delivered: 0, got, phone: Phone::default(), t: Instant::now() };
            w.open(lines);
            w
        }
        fn open(&mut self, lines: u16) {
            let g = Arc::clone(&self.got);
            let sink = Sink::new(1, move |m| {
                g.lock().unwrap().push(m);
                true
            });
            self.book.open(sink, 7, lines, self.t);
        }
        fn feed(&mut self, s: &str) {
            self.engine.feed(s.as_bytes());
            self.delivered += s.len() as u64;
            self.book.moved(7, self.t);
        }
        /// Makes what is due now; whether a picture went out.
        fn fire(&mut self) -> bool {
            let mut sent = false;
            for job in self.book.due(self.t) {
                let raw = shoot(&self.engine, job.want, self.delivered, false);
                if let Some((sink, m)) = self.book.made(job, &raw, raw.build(), self.t) {
                    sink.send_msg(m);
                    sent = true;
                }
            }
            sent
        }
        /// The next picture, `after` from now, taken by the phone and acknowledged.
        fn next(&mut self, after: Duration) -> Option<RemoteView> {
            self.t += after;
            self.fire();
            let ServerMsg::View(v) = self.got.lock().unwrap().pop()? else { panic!("not a view") };
            self.phone.take((*v).clone());
            self.book.ack(1, 7, v.seq, self.t);
            Some(*v)
        }
        /// The engine's own rows, for the last `n`.
        fn truth(&self, n: usize) -> Vec<String> {
            let e = &self.engine;
            let h = e.term().grid().history_size().min(n - e.term().screen_lines());
            let (g, _) = Grid::copy_with_history(e, h as u16);
            Frame::build(&g).lines.iter().map(|l| crate::remote::row_text(l)).collect()
        }
    }

    #[test]
    fn only_the_rows_that_changed_are_sent_and_the_phone_has_the_screen() {
        let mut w = World::new(20, 4, 200);
        w.engine.feed(b"one\r\ntwo\r\n");
        let v = w.next(Duration::ZERO).unwrap();
        assert!(v.full && v.top == 0 && v.changed.len() == 4);
        assert_eq!(w.phone.text(), ["one", "two", "", ""]);
        w.feed("three");
        let v = w.next(100 * MS).unwrap();
        assert!(!v.full);
        assert_eq!(v.changed.iter().map(|r| r.at).collect::<Vec<_>>(), [2], "one row");
        assert_eq!(v.cursor, Some([5, 2]));
        // Two rows leave the top: they keep their numbers, and the phone keeps them.
        w.feed("\r\nfour\r\nfive\r\nsix");
        let v = w.next(100 * MS).unwrap();
        assert_eq!((v.full, v.top, v.cursor), (false, 2, Some([3, 3])));
        assert_eq!(v.changed.iter().map(|r| r.at).collect::<Vec<_>>(), [3, 4, 5]);
        assert_eq!(w.phone.text(), ["one", "two", "three", "four", "five", "six"]);
        // The cursor alone moving is a picture with no rows; nothing moving is none.
        w.feed("\x1b[A");
        assert_eq!(w.next(100 * MS).map(|v| (v.changed.len(), v.cursor)), Some((0, Some([3, 2]))));
        w.feed("\x1b[m");
        assert!(w.next(100 * MS).is_none());
    }

    /// Any output, pictures taken now and then: the phone's rows are the terminal's own. Scrolls,
    /// redraws, a cleared scrollback, a resize, the other screen and floods are in it.
    #[test]
    fn whatever_the_program_draws_the_phones_rows_are_the_terminals() {
        let mut w = World::new(24, 6, 60);
        let mut n = 0x2545_f491_4f6c_dd1du64;
        let mut rnd = move |m: u64| {
            n ^= n << 13;
            n ^= n >> 7;
            n ^= n << 17;
            n % m
        };
        let (mut fulls, mut steps) = (0, 0);
        for i in 0..900 {
            let s = match rnd(14) {
                0..=5 => format!("line {i} {}\r\n", "x".repeat(rnd(40) as usize)),
                6 => format!("\x1b[{};1H\x1b[Kredrawn {i}", rnd(6) + 1),
                7 => format!("\x1b[3{}mcolour {i}\x1b[m", rnd(8)),
                8 => "\x1b[2J\x1b[H".into(),
                9 => (0..rnd(90)).map(|k| format!("flood {i} {k}\r\n")).collect(),
                10 if rnd(4) == 0 => "\x1b[3J".into(),
                11 if rnd(4) == 0 => "\x1b[?1049h\x1b[Halt".into(),
                12 => "\x1b[?1049l".into(),
                13 if rnd(4) == 0 => {
                    w.engine.resize(20 + rnd(10) as u16, 4 + rnd(5) as u16);
                    w.book.moved(7, w.t);
                    String::new()
                }
                _ => "z".into(),
            };
            w.feed(&s);
            if rnd(3) == 0 {
                if let Some(v) = w.next(600 * MS) {
                    fulls += u32::from(v.full);
                    steps += u32::from(!v.full);
                }
                let have = w.phone.text();
                let truth = w.truth(have.len().max(w.engine.term().screen_lines()));
                assert_eq!(have[have.len() - truth.len()..], truth[..], "step {i}");
            }
        }
        assert!(fulls > 10 && steps > 100, "both kinds seen: {fulls} full, {steps} not");
    }

    /// A tab that has run for long keeps its newest rows close and moves the rest away: rows go on
    /// being numbered, and a line at a time still costs a line.
    #[test]
    fn rows_keep_their_numbers_when_the_oldest_move_to_the_cold_history() {
        let mut w = World::new(100, 5, 60);
        w.next(Duration::ZERO).unwrap();
        w.feed(&(0..5_000).map(|i| format!("old {i}\r\n")).collect::<String>());
        assert_eq!(w.next(600 * MS).unwrap().top, 4_996);
        for i in 0..40 {
            w.feed(&format!("new {i}\r\n"));
            let v = w.next(600 * MS).unwrap();
            assert_eq!((v.full, v.top, v.changed.len()), (false, 4_997 + i, 2), "the new line and the empty one after it");
        }
        let have = w.phone.text();
        assert_eq!(have[have.len() - 45..], w.truth(45)[..]);
    }

    /// One picture out at a time: until it is acknowledged nothing is made, then one of the newest.
    #[test]
    fn a_slow_phone_skips_pictures_and_never_queues_them() {
        let mut w = World::new(20, 3, 0);
        assert!(w.fire());
        for i in 0..20 {
            w.t += 100 * MS;
            w.feed(&format!("\rcount {i}"));
            assert!(!w.fire(), "a second picture while one is out");
        }
        assert!(!w.book.ack(1, 7, 9, w.t) && !w.book.ack(1, 8, 1, w.t) && !w.book.ack(2, 7, 1, w.t), "not that picture");
        assert_eq!(w.book.next_due(), None);
        assert!(w.book.ack(1, 7, 1, w.t));
        w.got.lock().unwrap().clear();
        let v = w.next(Duration::ZERO).unwrap();
        assert_eq!((v.seq, w.phone.text()[0]), (2, "count 19"));
        assert_eq!(w.book.next_due(), None, "quiet: nothing armed");
    }

    /// Ten a second; two while only a spinner turns, ten again once the phone types; two in a flood.
    #[test]
    fn the_pace_follows_what_is_on_the_screen() {
        let mut w = World::new(40, 3, 0);
        w.next(Duration::ZERO).unwrap();
        w.feed("a");
        assert!(w.next(99 * MS).is_none() && w.next(MS).is_some());
        for i in 0..5 {
            w.feed(&format!("\r{i}"));
            w.next(500 * MS).unwrap();
        }
        w.feed("\rspin");
        assert!(w.next(499 * MS).is_none(), "a spinner is not worth ten pictures a second");
        assert!(w.book.typed(7, w.t), "due sooner");
        assert!(w.next(Duration::ZERO).is_some());
        w.feed("x");
        assert!(w.next(100 * MS).is_some(), "the phone's typing shows promptly");
        w.feed(&"y".repeat(200_000));
        assert!(w.next(100 * MS).unwrap().fast);
        w.feed("more");
        assert!(w.next(499 * MS).is_none() && !w.next(MS).unwrap().fast);
        // A flood that ends in silence is said to be over, once.
        w.feed(&"z".repeat(200_000));
        assert!(w.next(500 * MS).unwrap().fast);
        let over = w.next(500 * MS).unwrap();
        assert!(!over.fast && over.changed.is_empty());
        assert_eq!(w.book.next_due(), None);
    }

    /// A view closed or opened again while its picture is being made sends nothing of the old one.
    #[test]
    fn a_view_closed_while_a_picture_is_made_sends_nothing() {
        let mut w = World::new(20, 3, 0);
        let job = w.book.due(w.t)[0];
        let raw = shoot(&w.engine, job.want, 0, false);
        w.open(0);
        assert!(w.book.made(job, &raw, raw.build(), w.t).is_none(), "another view's picture");
        assert!(w.fire());
        assert_eq!(w.book.close(1, Some(8)), None, "not that session's");
        assert!(w.book.viewed(7));
        assert_eq!(w.book.close(1, Some(7)), Some(7));
        assert_eq!(w.book.next_due(), None);
    }
}
