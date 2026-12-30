//! A session's terminal state: the vendored alacritty_terminal `Term` (vendor/alacritty_terminal),
//! fed every delivered byte (`session::Session::send`, from Task 7 of
//! docs/plans/2026-11-23-headless-vt.md), resized as xterm.js 6.0.0 resizes (P7, Task 6).
//!
//! Synchronized output (`?2026`) is applied at once: a headless engine draws nothing, and holding
//! bytes back would make its state, its snapshot and its CPR answers lag the stream. Kitty flags
//! stay in `vt.rs` (WT semantics): the engine's own kitty support is off. The engine answers no
//! query itself: `vt.rs` and `Session` decide who answers each one.
//!
//! The history is split in two (the plan's memory strategy): the `Term` keeps the screen and the
//! newest [`hot_lines`] history rows (the part that reflows), and whole logical lines older than
//! that move to the [`cold::Cold`] history, serialized as VT text.
//!
//! A session feeds it with [`Engine::feed_deferred`]: plain lines (printed text, SGRs and CR LF,
//! nothing that wraps) are held back and only parsed once something reads the engine
//! ([`Engine::settle`]), and those that enough plain lines after them would scroll out of
//! everything the engine keeps are dropped without being parsed (`plain`). A flood of short
//! lines then costs a scan of its bytes, not a row and a cold line each (G1 of the plan).
use alacritty_terminal::{
    event::{Event, EventListener},
    grid::Dimensions,
    term::{Config, Term, TermMode, test::TermSize},
    vte::ansi::{Processor, Timeout},
};

pub mod canonical;
pub mod cold;
mod plain;
pub mod snapshot;
pub mod width;

/// Bytes of cells the hot history may hold (the plan's memory strategy).
pub const HOT_BUDGET: usize = 3 * 512 * 1024;
/// xterm.js's own minimum (`BufferService` `MINIMUM_COLS` / `MINIMUM_ROWS`).
pub const MIN_COLS: u16 = 2;
pub const MIN_ROWS: u16 = 1;
/// The largest size the engine takes (the review's C2): any `u16` comes from a client, and a
/// grid of 65535 x 65535 cells aborts the process on allocation, which `catch_unwind` cannot
/// contain. A 4K screen at a tiny font is about 500 x 150; at this size the screen and the
/// alternate screen hold 2 x 500 000 cells of 24 bytes (about 23 MiB) and the hot history its
/// 200 rows (about 4.6 MiB). xterm.js has no maximum: a larger client draws the snapshot at its
/// own size.
pub const MAX_COLS: u16 = 1000;
pub const MAX_ROWS: u16 = 500;
/// History rows beyond [`hot_lines`] that may pile up before they are moved to the cold history:
/// moving them in batches keeps the per-feed cost low.
const DRAIN_SLACK: usize = 32;
/// Output is parsed this many bytes at a time, moving history to the cold part in between, so no
/// row can be pushed out of the `Term`'s own history (its cap) before it is moved.
const FEED_STEP: usize = 1024;
/// The `Term`'s history cap above [`hot_lines`]: one [`FEED_STEP`] of line feeds (at most one row
/// per byte) on top of [`DRAIN_SLACK`]. Only bulk scrolls (`CSI n S` and the like, several rows per
/// byte) can exceed it within one step; their oldest rows are then dropped, as any history cap
/// drops them. Rows are allocated as they are used (P1), so the cap costs no memory by itself.
const HISTORY_HEADROOM: usize = DRAIN_SLACK + 4 * FEED_STEP;
/// Plain lines held beyond [`Engine::keep_lines`] are dropped once there are this many more.
const DROP_BATCH: usize = 512;
/// At most this many bytes of plain lines are held (wide rows of long lines: each a hot row's
/// worth); past it, the oldest are parsed.
const HELD_MAX: usize = 1024 * 1024;
/// Lines more than the screen, the hot history and the cold history's lines that are held
/// before any is dropped (the cursor's row, and a margin).
const KEEP_MARGIN: usize = 64;
/// Plain lines are looked for again after output that is not one (from the next line's start)
/// this many times a feed, while this much of it is left: a flood's first piece holds its tail,
/// and other output costs a few scans of it at most.
const HOLD_TRIES: usize = 4;
const HOLD_MIN: usize = 4096;

/// Synchronized updates are never held (see the module docs).
#[derive(Default)]
struct NoSync;
impl Timeout for NoSync {
    fn set_timeout(&mut self, _: std::time::Duration) {}
    fn clear_timeout(&mut self) {}
    fn pending_timeout(&self) -> bool {
        false
    }
}

/// The engine's event listener: it answers nothing (`vt.rs` and `Session` decide who answers each
/// query) and draws nothing.
#[derive(Clone, Copy)]
pub struct Silent;
impl EventListener for Silent {
    fn send_event(&self, _: Event) {}
}

/// A session's headless terminal.
pub struct Engine {
    term: Term<Silent>,
    parser: Processor<NoSync>,
    cold: cold::Cold,
    /// The `Term`'s count of scrollback clears (P20) the cold history was last cleared at.
    clears: u64,
    /// ConPTY's win32-input-mode (`?9001`): ignored by the engine, carried by a snapshot.
    win32: bool,
    /// Plain lines held back, not parsed yet (see the module docs).
    held: plain::Pending,
    /// Plain lines dropped unparsed so far.
    dropped: u64,
    /// Rows moved from the hot history to the cold one so far.
    drained: u64,
}

/// History rows the hot part keeps at `cols` × `rows`.
pub fn hot_lines(cols: usize, rows: usize) -> usize {
    (HOT_BUDGET / (cols * 24 + 32)).saturating_sub(rows).clamp(200, 2_000)
}

fn config(cols: usize, rows: usize) -> Config {
    Config {
        scrolling_history: hot_lines(cols, rows) + HISTORY_HEADROOM,
        kitty_keyboard: false,
        char_width: width::char_width,
        xterm_js: true,
        ..Config::default()
    }
}

fn clamp(cols: u16, rows: u16) -> (usize, usize) {
    (cols.clamp(MIN_COLS, MAX_COLS) as usize, rows.clamp(MIN_ROWS, MAX_ROWS) as usize)
}

impl Engine {
    pub fn new(cols: u16, rows: u16) -> Self {
        let (c, r) = clamp(cols, rows);
        let term = Term::new(config(c, r), &TermSize::new(c, r), Silent);
        let mut cold = cold::Cold::default();
        cold.set_max_lines(cold::max_lines(hot_lines(c, r)));
        Self { term, parser: Processor::new(), cold, clears: 0, win32: false, held: plain::Pending::default(), dropped: 0, drained: 0 }
    }

    /// Applies delivered output; whole lines leaving the hot history go to the cold history.
    pub fn feed(&mut self, bytes: &[u8]) {
        self.settle();
        self.parse(bytes);
    }

    /// Applies delivered output as [`Engine::feed`] does, but plain lines may be held back (see
    /// the module docs) until [`Engine::settle`]: the engine must be settled before it is read.
    pub fn feed_deferred(&mut self, mut bytes: &[u8]) {
        // Lines can be held from a line's start on: up to there (from `from`), the bytes are
        // parsed, a few times a feed. A feed's end after a line feed ends nothing (no print run
        // is open), so the terminal is as if it had parsed all of it at once.
        let mut tries = 0;
        // Where the last try found a byte that is no plain line's.
        let mut failed: Option<usize> = None;
        loop {
            if self.held.is_empty() && (failed.is_some() || !self.can_hold()) {
                tries += 1;
                let from = failed.take().unwrap_or(0);
                let line_end = memchr::memmem::find(&bytes[from..], b"\r\n").map(|p| from + p + 2);
                let Some(end) = line_end.filter(|&end| tries <= HOLD_TRIES && bytes.len() - end >= HOLD_MIN) else {
                    return self.parse(bytes);
                };
                self.parse(&bytes[..end]);
                bytes = &bytes[end..];
                if !self.can_hold() {
                    continue;
                }
            }
            if self.held.is_empty() {
                self.held.start();
            }
            match self.held.push(bytes, self.term.columns()) {
                Ok(()) => break,
                Err(at) => {
                    // Not a plain line: what is held, then this, are parsed (the plain lines
                    // after it may be held again).
                    self.settle();
                    failed = Some(at);
                }
            }
        }
        let (rows, hot) = (self.term.screen_lines(), hot_lines(self.term.columns(), self.term.screen_lines()));
        if self.held.old_rows {
            // The oldest cold lines are among the rows the held lines push out of the cold
            // history's 10 000 (each held line reaches it but the screen's and the hot rows):
            // they go now, as they would then, so that the held bytes take their room.
            let gone = (self.cold.line_count() + self.held.lines()).saturating_sub(cold::SCROLLBACK_LINES + rows + hot + 2);
            if gone > 0 {
                self.cold.forget_lines(gone);
            }
        }
        let keep = self.keep_lines();
        if self.held.lines() > keep + DROP_BATCH {
            self.drop_held(keep);
        } else if self.held.len() > HELD_MAX {
            // The oldest are parsed to a mark; with none to cut at (a line that never ends, such
            // as a CR-only progress meter, or lines longer than a mark's 64 between them), all
            // of it is. Holding starts again only at a line's start.
            match self.held.mark_within(HELD_MAX / 2) {
                Some((lines, end)) => self.parse_held(lines, end),
                None => self.settle(),
            }
        }
    }

    /// Parses whatever plain lines are held (see [`Engine::feed_deferred`]).
    pub fn settle(&mut self) {
        if !self.held.is_empty() {
            let end = self.held.end();
            self.parse_held(self.held.lines(), end);
        }
        self.held.clear();
    }

    /// Bytes of plain lines held, not parsed yet.
    pub fn held_bytes(&self) -> usize {
        self.held.len()
    }

    /// Plain lines dropped unparsed so far (a test tool).
    pub fn lines_dropped(&self) -> u64 {
        self.dropped
    }

    /// Plain lines can be held from here on: the parser is at rest and the terminal is where
    /// `Term::skip_plain_lines` can stand in for them (P27).
    fn can_hold(&self) -> bool {
        self.parser.is_ground() && self.term.can_skip_plain_lines()
    }

    /// Plain lines held at least: as many lines after any line scroll its row out of the screen,
    /// the hot history and the cold history's lines (each plain line is one row).
    fn keep_lines(&self) -> usize {
        let (cols, rows) = (self.term.columns(), self.term.screen_lines());
        rows + hot_lines(cols, rows) + DRAIN_SLACK + cold::SCROLLBACK_LINES + KEEP_MARGIN
    }

    /// Drops the oldest plain lines held but at least `keep` (to a mark), unparsed: the lines
    /// after them scroll out every row they would have printed, and the rows the engine had
    /// when they started to be held. Their pen is parsed, and their line feeds counted (P27).
    fn drop_held(&mut self, keep: usize) {
        let Some((lines, end)) = self.held.mark_keeping(keep) else { return };
        let mut sgrs = Vec::new();
        self.held.pen_sgrs(end, &mut sgrs);
        if !sgrs.is_empty() {
            self.parser.advance(&mut self.term, &sgrs);
        }
        if std::mem::take(&mut self.held.old_rows) {
            // Every row the engine had goes before the held lines' last `keep`: through the cold
            // history now, as it would then, and their memory with them (each parse ends with a
            // drain, so P24 keeps no more rows cached than its minimum).
            self.drain(0);
            self.cold.forget_lines(self.cold.line_count());
        }
        self.term.skip_plain_lines(lines);
        self.held.pop_front(lines, end);
        self.dropped += lines as u64;
    }

    /// Parses the `lines` oldest plain lines held, up to offset `end`, in the pieces they came in.
    fn parse_held(&mut self, lines: usize, end: u64) {
        let mut held = std::mem::take(&mut self.held);
        let (bytes, cuts) = held.pieces(end);
        let mut start = 0;
        for cut in cuts {
            self.parse(&bytes[start..cut]);
            start = cut;
        }
        held.pop_front(lines, end);
        self.held = held;
    }

    /// Parses `bytes`; whole lines leaving the hot history go to the cold history.
    fn parse(&mut self, bytes: &[u8]) {
        for step in bytes.chunks(FEED_STEP) {
            // xterm.js's rows above the `Term`'s own history: ED 3 moves the saved cursor by them.
            self.term.set_rows_above(self.cold.rows_at(self.term.columns()));
            self.parser.advance(&mut self.term, step);
            // ED 3 (every form, on the main screen) and RIS clear xterm.js's scrollback: the
            // engine's cold part is its oldest lines. Rows reach the cold part only between steps,
            // so clearing it after the step clears what was there before the clear.
            if self.term.scrollback_clears() != self.clears {
                self.clears = self.term.scrollback_clears();
                self.cold.clear();
            }
            let keep = hot_lines(self.term.columns(), self.term.screen_lines());
            if self.term.main_grid().history_size() > keep + DRAIN_SLACK {
                self.drain(keep);
            }
        }
        // xterm.js ends a print run with the data it is given, as with a control (P7).
        self.term.end_print_run();
        // Then down to `hot_lines` itself: after a feed, the split between the hot and the cold
        // history depends only on the rows, not on how the output came in chunks, so an engine
        // restored from a snapshot splits it as the one it came from (G11, also once the cold
        // caps cut it). Likewise the rest of a line the cold part holds the start of: all of its
        // rows above the screen follow it (`drain_history` takes whole lines), however many
        // came since the last move.
        self.drain(hot_lines(self.term.columns(), self.term.screen_lines()));
        let history = self.term.main_grid().history_size();
        if self.cold.open_line() && history > 0 {
            self.drain(history - 1);
        }
    }

    /// Moves the main screen's history rows older than the newest `keep` to the cold history.
    fn drain(&mut self, keep: usize) {
        let (cold, drained) = (&mut self.cold, &mut self.drained);
        self.term.drain_history(keep, |row, continues| {
            *drained += 1;
            cold.push_row(row, continues)
        });
    }

    /// Rows that have left the top of the main screen so far, wherever they are now: a row's place
    /// for good, while the size stays and the scrollback isn't cleared ([`Self::clears`]).
    pub fn scrolled(&self) -> u64 {
        debug_assert!(self.held.is_empty(), "the engine is read before it is settled");
        self.drained + self.dropped + self.term.main_grid().history_size() as u64
    }

    /// How often the scrollback was cleared.
    pub fn clears(&self) -> u64 {
        self.clears
    }

    /// Resizes the terminal as xterm.js 6.0.0 does (P7: `Term::xterm_resize`), clamped to its
    /// minimum size; the hot budget follows. As in xterm.js, a resize to the current size does
    /// nothing, but one that only clamps to it still runs (it clears a pending wrap and the scroll
    /// region).
    pub fn resize(&mut self, cols: u16, rows: u16) {
        self.settle();
        if (cols as usize, rows as usize) == (self.term.columns(), self.term.screen_lines()) {
            return;
        }
        let (c, r) = clamp(cols, rows);
        self.term.xterm_resize(TermSize::new(c, r), cold::SCROLLBACK_LINES, !self.cold.is_empty());
        // Drain before lowering the cap: a smaller cap would drop the oldest rows unseen.
        let keep = hot_lines(c, r);
        self.drain(keep);
        self.term.set_options(config(c, r));
        self.cold.set_max_lines(cold::max_lines(keep));
    }

    pub fn set_win32(&mut self, on: bool) {
        self.win32 = on;
    }

    /// The cursor as xterm.js reports it (`InputHandler.deviceStatus`): `buffer.y + 1`, `buffer.x + 1`
    /// (row, column). Origin mode is ignored, and the column is `cols + 1` while a wrap is pending
    /// (xterm.js's `x == cols`), `cols + 2` after a zero-width char there (P23: `x == cols + 1`).
    pub fn cursor_report(&self) -> (usize, usize) {
        assert!(self.held.is_empty(), "the engine is read before it is settled");
        (self.term.grid().cursor.point.line.0 as usize + 1, self.term.xterm_cursor_x() + 1)
    }

    pub fn mode(&self) -> TermMode {
        debug_assert!(self.held.is_empty(), "the engine is read before it is settled");
        *self.term.mode()
    }

    /// The terminal, for reading its state (the snapshot serializer, test tools).
    pub fn term(&self) -> &Term<Silent> {
        debug_assert!(self.held.is_empty(), "the engine is read before it is settled");
        &self.term
    }

    /// The cold history: whole logical lines older than the hot history, as VT text.
    pub fn cold(&self) -> &cold::Cold {
        debug_assert!(self.held.is_empty(), "the engine is read before it is settled");
        &self.cold
    }

    /// Appends the snapshot: a VT stream that rebuilds this state in a terminal just reset.
    pub fn snapshot(&self, out: &mut Vec<u8>) {
        assert!(self.held.is_empty(), "the engine is read before it is settled");
        snapshot::write(&self.term, &self.cold, self.win32, out)
    }

    /// Phase 1: a fresh engine rebuilt from a stored snapshot (G11).
    pub fn restore(cols: u16, rows: u16, snapshot: &[u8]) -> Self {
        let mut e = Self::new(cols, rows);
        e.feed(snapshot);
        e
    }
}

#[cfg(test)]
mod tests {
    use alacritty_terminal::index::{Column, Line};

    use super::*;

    #[path = "../../../../kaava-supervisor/tests/common/alloc.rs"]
    mod alloc;

    /// The text of a row, trailing blanks trimmed.
    fn text(row: &alacritty_terminal::grid::Row<alacritty_terminal::term::cell::Cell>) -> String {
        let s: String = (0..row.len()).map(|x| row[Column(x)].c).collect();
        s.trim_end().to_string()
    }

    /// The printable text of a VT stream with SGR/OSC sequences, one entry per CRLF-ended line.
    fn vt_lines(bytes: &[u8]) -> Vec<String> {
        let s = String::from_utf8(bytes.to_vec()).unwrap();
        let mut out = vec![String::new()];
        let mut chars = s.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '\x1b' => match chars.next() {
                    Some('[') => {
                        for c in chars.by_ref() {
                            if ('@'..='~').contains(&c) {
                                break;
                            }
                        }
                    }
                    Some(']') => {
                        while let Some(c) = chars.next() {
                            if c == '\x07' || (c == '\x1b' && chars.next() == Some('\\')) {
                                break;
                            }
                        }
                    }
                    other => panic!("unexpected escape {other:?}"),
                },
                '\r' => {}
                '\n' => out.push(String::new()),
                c => out.last_mut().unwrap().push(c),
            }
        }
        assert_eq!(out.pop().as_deref(), Some(""), "every cold line ends with CRLF");
        out
    }

    #[test]
    fn synchronized_output_is_applied_at_once() {
        let mut e = Engine::new(80, 24);
        e.feed(b"\x1b[?2026hheld?\r\nnot held");
        assert_eq!(text(&e.term().grid()[Line(0)]), "held?");
        assert_eq!(text(&e.term().grid()[Line(1)]), "not held");
        // Nor is anything held back after a long synchronized update with no end.
        e.feed(&b"x".repeat(3 << 20));
        assert_eq!(e.term().grid()[Line(22)][Column(79)].c, 'x', "3 MiB scrolled through at once");
    }

    #[test]
    fn an_empty_engine_holds_little_memory() {
        let held = alloc::measure(|| Engine::new(120, 30));
        assert!(held < 512 * 1024, "an empty 120x30 engine holds {held} bytes");
        let mut e = Engine::new(120, 30);
        let grown = alloc::measure_growth(|| e.feed(b"$ "));
        assert!(grown < 64 * 1024, "a prompt grew it by {grown} bytes");
    }

    #[test]
    fn hot_lines_shrink_as_columns_grow() {
        assert_eq!(hot_lines(120, 30), 510); // 1 572 864 / 2 912 = 540, minus the screen
        assert_eq!(hot_lines(80, 24), 781); // 1 572 864 / 1 952 = 805, minus 24
        assert_eq!(hot_lines(300, 30), 200, "187, clamped up");
        assert_eq!(hot_lines(2, 1), 2_000, "19 660, clamped down");
    }

    #[test]
    fn history_beyond_hot_lines_moves_to_cold_in_order() {
        let mut e = Engine::new(120, 30);
        let mut stream = Vec::new();
        for n in 0..9_000 {
            stream.extend_from_slice(format!("line {n:04}\r\n").as_bytes());
        }
        // In chunks of all sizes, up to ~6 000 lines in one: the moves happen between steps of
        // the parse, so no row is lost to the `Term`'s own history cap.
        let mut at = 0;
        for size in [1, 7, 4096, 65_536, 100, 1].iter().cycle() {
            if at >= stream.len() {
                break;
            }
            let end = (at + size).min(stream.len());
            e.feed(&stream[at..end]);
            at = end;
        }
        let hot = e.term().grid().history_size();
        assert!(hot <= hot_lines(120, 30) + DRAIN_SLACK, "hot history {hot}");
        let mut lines = vt_lines(&e.cold().bytes());
        assert!(lines.len() > 8_000, "{} lines went cold", lines.len());
        for y in -(hot as i32)..30 {
            lines.push(text(&e.term().grid()[Line(y)]));
        }
        while lines.last().is_some_and(String::is_empty) {
            lines.pop();
        }
        let want: Vec<String> = (0..9_000).map(|n| format!("line {n:04}")).collect();
        assert_eq!(lines, want);
    }

    #[test]
    fn wrapped_lines_go_cold_whole_and_continue_without_a_line_break() {
        let mut e = Engine::new(10, 5);
        e.feed(format!("{}\r\n", "abcdefghij".repeat(3)).as_bytes()); // 3 rows, one logical line
        for n in 0..2_300 {
            e.feed(format!("{n}\r\n").as_bytes());
        }
        let cold = e.cold().bytes();
        assert!(cold.starts_with(b"abcdefghijabcdefghijabcdefghij\r\n0\r\n1\r\n"), "{:?}", String::from_utf8_lossy(&cold[..40]));
    }

    #[test]
    fn cursor_report_matches_xterm_for_pending_wrap_and_origin_mode() {
        // Expected values: @xterm/headless 6.0.0's replies to the same streams, at 10x10.
        let mut e = Engine::new(10, 10);
        e.feed(b"0123456789");
        assert_eq!(e.cursor_report(), (1, 11), "a pending wrap reports cols + 1");
        e.feed(b"\x1b[?7l\r\nabcdefghij");
        assert_eq!(e.cursor_report(), (2, 11), "also with autowrap off");
        e.feed(b"\x1b[?7h\x1b[3;8r\x1b[?6h\x1b[2;3H");
        assert_eq!(e.cursor_report(), (4, 3), "origin mode: the position is absolute");
        e.feed(b"\x1b[?6l\x1b[r\x1b[10;10Hx");
        assert_eq!(e.cursor_report(), (10, 11));
        e.feed(b"\x1b[5;5H");
        assert_eq!(e.cursor_report(), (5, 5));
    }

    #[test]
    fn sizes_are_clamped_to_xterms_minimum() {
        let e = Engine::new(0, 0);
        assert_eq!((e.term().columns(), e.term().screen_lines()), (2, 1));
        let mut e = Engine::new(80, 24);
        e.resize(1, 0);
        assert_eq!((e.term().columns(), e.term().screen_lines()), (2, 1));
        e.resize(100, 40);
        assert_eq!((e.term().columns(), e.term().screen_lines()), (100, 40));
    }

    #[test]
    fn sizes_are_clamped_to_a_maximum() {
        // The review's C2: a client's size is any u16.
        let e = Engine::new(u16::MAX, u16::MAX);
        assert_eq!((e.term().columns(), e.term().screen_lines()), (MAX_COLS as usize, MAX_ROWS as usize));
        let mut e = Engine::new(80, 24);
        e.resize(u16::MAX, u16::MAX);
        assert_eq!((e.term().columns(), e.term().screen_lines()), (MAX_COLS as usize, MAX_ROWS as usize));
        e.resize(MAX_COLS + 1, 7);
        assert_eq!((e.term().columns(), e.term().screen_lines()), (MAX_COLS as usize, 7));
        e.feed(b"x");
        let mut s = Vec::new();
        e.snapshot(&mut s);
        assert!(s.len() < 64 * 1024);
    }

    #[test]
    fn a_resize_moves_the_excess_history_to_cold_first() {
        let mut e = Engine::new(80, 24);
        for n in 0..1_000 {
            e.feed(format!("{n}\r\n").as_bytes());
        }
        let before = e.term().grid().history_size();
        assert!(before > hot_lines(300, 24), "{before}");
        e.resize(300, 24); // the hot budget falls to 200 rows
        assert_eq!(e.term().grid().history_size(), hot_lines(300, 24));
        let cold = vt_lines(&e.cold().bytes());
        assert_eq!(cold.first().map(String::as_str), Some("0"));
        assert_eq!(cold.len() + hot_lines(300, 24) + 24, 1_001, "every line is still there, once");
    }

    #[test]
    fn the_engine_answers_nothing_and_ignores_kitty_flags() {
        let mut e = Engine::new(80, 24);
        e.feed(b"\x1b[>5u\x1b[6n\x1b[c");
        assert!(!e.mode().intersects(TermMode::KITTY_KEYBOARD_PROTOCOL));
    }

    #[test]
    fn an_engine_can_move_between_threads() {
        fn send<T: Send>() {}
        send::<Engine>();
    }

    #[test]
    fn one_endless_line_stays_within_the_session_budget() {
        // `type` of a 32 MiB file with no line break: one logical line of 280 000 rows at 120
        // columns. Its oldest rows leave the cold part as xterm.js's scrollback drops them.
        const G4_ENGINE: usize = 4 * 1024 * 1024 - 512 * 1024; // G4, less the raw ring
        let chunk = vec![b'x'; 64 * 1024];
        let mut e = Engine::new(120, 30);
        let first = alloc::measure_growth(|| (0..128).for_each(|_| e.feed(&chunk))); // 8 MiB
        assert!(first < G4_ENGINE, "8 MiB of one line: the engine grew by {first} bytes");
        let after = alloc::measure_growth(|| (0..384).for_each(|_| e.feed(&chunk))); // 24 MiB more
        assert!(after < 64 * 1024, "memory is flat as the line grows: {after} more bytes");
        assert!(e.cold().len() <= cold::COLD_CAP && e.cold().cut(), "{} bytes", e.cold().len());
        assert_eq!(e.cold().line_count(), 0);
        let mut snap = Vec::new();
        e.snapshot(&mut snap);
        assert!(snap.len() < cold::COLD_CAP + 120 * 600, "{} bytes", snap.len());
        // The snapshot starts with a row that continues one no longer there, as xterm.js's
        // trimmed buffer does, and rebuilds the same state (G11).
        let b = Engine::restore(120, 30, &snap);
        let mut again = Vec::new();
        b.snapshot(&mut again);
        assert!(snap == again, "the round trip differs ({} vs {} bytes)", snap.len(), again.len());
        assert!(b.cold().cut());
        assert_eq!(canonical::dump(&e), canonical::dump(&b));
    }

    #[test]
    fn one_endless_line_keeps_as_many_rows_as_xterms_scrollback() {
        // At 2x1 the text is tiny and the row cap binds: the open line's newest 10 000 rows stay
        // cold, as many as xterm.js's scrollback keeps, and the hot rows continue them.
        let mut e = Engine::new(2, 1);
        e.feed(&b"ab".repeat(15_000));
        assert_eq!(e.cold().len(), 2 * cold::SCROLLBACK_LINES);
        assert!(e.cold().cut() && e.cold().open_line());
        assert!(e.term().grid()[Line(-(e.term().grid().history_size() as i32))].wrapped());
        // In pieces: the same.
        let mut f = Engine::new(2, 1);
        for _ in 0..15_000 {
            f.feed(b"ab");
        }
        assert_eq!(f.cold().bytes(), e.cold().bytes());
    }

    #[test]
    fn ris_and_every_form_of_ed_3_clear_the_cold_history() {
        // The review's I1 and I2: `reset` (RIS) clears xterm.js's scrollback, and so does ED 3
        // however it is written; a byte scan for `CSI 3 J` saw neither.
        let lines: String = (0..2_000).map(|n| format!("line {n}\r\n")).collect();
        for clear in [&b"\x1bc"[..], b"\x1b[03J", b"\x1b[3;1J", b"\x1b[3:1J", "\u{9b}3J".as_bytes()] {
            let mut e = Engine::new(80, 5);
            e.feed(lines.as_bytes());
            assert!(e.cold().line_count() > 1_000);
            e.feed(clear);
            assert!(e.cold().is_empty(), "{clear:?}: {} cold lines", e.cold().line_count());
            let mut s = Vec::new();
            e.snapshot(&mut s);
            assert!(!String::from_utf8_lossy(&s).contains("line 5\r"), "{clear:?}");
        }
    }

    #[test]
    fn ed_3_moves_the_saved_cursor_by_the_cold_rows_too() {
        // The review's I7: xterm.js's `savedY` is absolute, and ED 3 takes its whole scrollback
        // from it, the cold rows included. Here they are 1 200 rows of 80 columns.
        let mut stream = b"\x1b[3;5H\x1b7\x1b[H".to_vec();
        stream.extend((0..1_200).flat_map(|n| format!("line {n}\r\n").into_bytes()));
        stream.extend_from_slice(b"\x1b[3J\x1b8X");
        let mut e = Engine::new(80, 3);
        e.feed(&stream);
        // xterm.js 6.0.0 puts X on the third row: ED 3 moved its saved line back onto the screen.
        assert_eq!(e.cursor_report(), (3, 6));
        // Wider lines: the rows the cold lines take at the width are counted.
        let mut e = Engine::new(10, 3);
        let mut stream = b"\x1b[3;5H\x1b7\x1b[H".to_vec();
        stream.extend((0..3_000).flat_map(|n| format!("{n:04} {}\r\n", "w".repeat(n % 25)).into_bytes()));
        e.feed(&stream);
        assert!(!e.cold().is_empty());
        e.feed(b"\x1b[3J\x1b8X");
        assert_eq!(e.cursor_report(), (3, 6));
    }

    #[test]
    fn ed_3_clears_the_cold_history_too() {
        // xterm.js clears its whole scrollback; the cold part is its oldest lines.
        let mut e = Engine::new(300, 3);
        let lines: String = (0..400).map(|n| format!("line {n}\r\n")).collect();
        e.feed(lines.as_bytes());
        assert!(e.cold().line_count() > 100);
        // In the alternate screen, ED 3 clears that buffer's own.
        e.feed(b"\x1b[?1049h\x1b[3J\x1b[?1049l");
        assert!(e.cold().line_count() > 100);
        // Split across feeds.
        e.feed(b"x\r\n\x1b[3");
        e.feed(b"Jafter");
        assert!(e.cold().is_empty() && e.term().grid().history_size() == 0);
        let mut s = Vec::new();
        e.snapshot(&mut s);
        assert!(!String::from_utf8_lossy(&s).contains("line 1"), "{:?}", String::from_utf8_lossy(&s));
        // Lines after it go cold again.
        e.feed(lines.as_bytes());
        assert!(e.cold().line_count() > 100);
    }

    // Plain lines held back (`feed_deferred`, `plain`): an engine fed that way and settled is the
    // engine fed every byte (`feed`, in the same chunks), whatever it dropped unparsed.

    /// The two engines are the same: their snapshots (the cold history too), their canonical
    /// dumps (hot rows, screen, cursor, saved cursor, pens, modes) and their CPR.
    fn same(a: &Engine, b: &Engine, what: &str) {
        let (mut sa, mut sb) = (Vec::new(), Vec::new());
        a.snapshot(&mut sa);
        b.snapshot(&mut sb);
        if sa != sb {
            let at = sa.iter().zip(&sb).position(|(x, y)| x != y).unwrap_or(sa.len().min(sb.len()));
            let from = at.saturating_sub(80);
            panic!(
                "{what}: the snapshots differ at byte {at} ({} vs {} bytes):\n  fed:     {:?}\n  dropped: {:?}",
                sa.len(),
                sb.len(),
                String::from_utf8_lossy(&sa[from..(at + 80).min(sa.len())]),
                String::from_utf8_lossy(&sb[from..(at + 80).min(sb.len())])
            );
        }
        assert_eq!(canonical::dump(a), canonical::dump(b), "{what}");
        assert_eq!(a.cursor_report(), b.cursor_report(), "{what}");
    }

    /// What reveals the state a snapshot cannot hold: the saved cursor (DECRC, after ED 3 moved
    /// it by the history), and a print, a CPR's position and a reverse index there.
    const REVEAL: &[u8] = b"\x1b8R\x1b[3J\x1b8S\x1bMT\x1b[999;1HU\r\n";

    pub(super) struct Rng(pub(super) u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            // xorshift64*
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
        }
        pub(super) fn below(&mut self, n: usize) -> usize {
            (self.next() % n as u64) as usize
        }
        pub(super) fn pick<'a, T>(&mut self, v: &'a [T]) -> &'a T {
            &v[self.below(v.len())]
        }
    }

    /// A plain line for `cols` columns, or one just past what is plain (it wraps, or holds
    /// something else), now and then.
    fn line(r: &mut Rng, cols: usize, out: &mut Vec<u8>) {
        const SGRS: &[&str] = &["\x1b[0m", "\x1b[m", "\x1b[31m", "\x1b[1;32m", "\x1b[0;33;44m", "\x1b[;7m", "\x1b[4:3m", "\x1b[58:2::1:2:3m", "\x1b[38;5;200m", "\x1b[00m", "\x1b[0:4m", "\x1b[22;24m", "\x1b[2m", "\x1b[49m"];
        const WORDS: &[&str] = &["y", "ok", "case", "src/a.ts", "\u{2713}", "日本", "é", "~!@#$%^&*()", " ", "(3ms)", "\u{1f680}"];
        let mut cells = 0;
        let budget = match r.below(10) {
            0 => cols,
            1 => 0,
            _ => r.below(cols.min(40) + 1),
        };
        // (A CR starts the run again: a wide row's line would never end without the bound.)
        for _ in 0..400 {
            if cells >= budget {
                break;
            }
            match r.below(8) {
                0 => out.extend_from_slice(r.pick(SGRS).as_bytes()),
                1 if r.below(4) == 0 => {
                    out.push(b'\r');
                    cells = 0;
                }
                _ => {
                    let w = *r.pick(WORDS);
                    let wide = w.chars().filter(|c| !c.is_ascii()).count() * 2 + w.chars().filter(char::is_ascii).count();
                    if cells + wide > budget {
                        break;
                    }
                    out.extend_from_slice(w.as_bytes());
                    cells += wide;
                }
            }
        }
        if budget == cols && r.below(3) == 0 {
            // Exactly the row, in ASCII: a wrap pending, which the CR ends.
            out.extend(std::iter::repeat_n(b'x', cols - cells.min(cols)));
        }
        out.extend_from_slice(b"\r\n");
    }

    /// Output that is not a plain line (it interrupts the held ones).
    fn other(r: &mut Rng, cols: usize, out: &mut Vec<u8>) {
        let long = "w".repeat(cols + 5);
        // A link registered stops lines being held until its markers go (P13), so it is rarer.
        let s: String = match r.below(16) {
            11 if r.below(4) != 0 => "\x1b[1mbold\r\n".into(),
            0 => format!("{long}\r\n"),
            1 => "\x1b[3;5H\x1b7\x1b[30;1H".into(),
            2 => "\x1b8".into(),
            3 => "\x1b[3J".into(),
            4 => "\x1b[?1049hin the alternate screen\r\n\x1b[?1049l".into(),
            5 => "a\tb\r\n".into(),
            6 => "\x1b[2;5r\x1b[5;1Hregion\r\n\x1b[r".into(),
            7 => "\x1b[K\x1b[1A".into(),
            8 => "half".into(),
            9 => "\x1b[?25l\x1b[H\x1b[2J".into(),
            10 => "x\n".into(),
            11 => "\x1b]8;;https://a.example/\x1b\\link\x1b]8;;\x1b\\\r\n".into(),
            12 => "\x1b[5S".into(),
            13 => "\x1bc".into(),
            14 => "\u{301}\r\n".into(),
            _ => "\x1b[?7lno wrap for this one at all, however long it is\x1b[?7h\r\n".into(),
        };
        out.extend_from_slice(s.as_bytes());
    }

    /// A stream: some setup, then runs of plain lines, long and short, between other output.
    pub(super) fn stream(r: &mut Rng, cols: usize, lines: usize) -> Vec<u8> {
        let mut out = Vec::new();
        for _ in 0..r.below(4) {
            other(r, cols, &mut out);
        }
        let mut left = lines;
        while left > 0 {
            let run = match r.below(4) {
                0 => r.below(50),
                1 => r.below(3_000),
                _ => 12_000 + r.below(18_000),
            }
            .min(left);
            for _ in 0..run {
                line(r, cols, &mut out);
            }
            left -= run;
            if r.below(2) != 0 {
                other(r, cols, &mut out);
            }
        }
        out
    }

    /// Feeds `stream` in random chunks to an engine that parses every byte and to one that holds
    /// plain lines, reading the second (settled) now and then, resizing both now and then.
    fn compare_held(seed: u64, cols: u16, rows: u16, lines: usize) -> u64 {
        let mut r = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        let data = stream(&mut r, cols as usize, lines);
        let (mut a, mut b) = (Engine::new(cols, rows), Engine::new(cols, rows));
        let mut at = 0;
        while at < data.len() {
            let n = match r.below(8) {
                0 => 1 + r.below(16),
                1 => 1 + r.below(4_096),
                _ => 1 + r.below(70_000),
            };
            let end = (at + n).min(data.len());
            a.feed(&data[at..end]);
            b.feed_deferred(&data[at..end]);
            at = end;
            match r.below(150) {
                0 => {
                    b.settle();
                    same(&a, &b, &format!("seed {seed}, read at byte {at}"));
                }
                1 => {
                    // Narrower than the lines, none is plain: back to the width at the next one.
                    let wide = a.term.columns() >= cols as usize;
                    let c = if !wide || r.below(4) != 0 { *r.pick(&[cols, cols + 7]) } else { cols / 2 + 1 };
                    let h = *r.pick(&[rows, rows + 3]);
                    a.resize(c, h);
                    b.resize(c, h);
                }
                _ => {}
            }
        }
        b.settle();
        same(&a, &b, &format!("seed {seed}, at the end"));
        a.feed(REVEAL);
        b.feed_deferred(REVEAL);
        b.settle();
        same(&a, &b, &format!("seed {seed}, revealed"));
        b.lines_dropped()
    }

    #[test]
    fn held_plain_lines_leave_the_engine_as_parsing_every_byte_does() {
        let mut dropped = 0;
        for seed in 0..12 {
            let (cols, rows) = [(120, 30), (80, 24), (30, 8), (200, 5)][seed as usize % 4];
            dropped += compare_held(seed, cols, rows, 50_000);
        }
        assert!(dropped > 100_000, "only {dropped} lines were dropped: the comparison did not test the dropping");
    }

    /// The same over many seeds: `cargo test -p kaava-supervisor --release --lib
    /// held_plain_lines_fuzz -- --ignored` (`KAAVA_FUZZ_CASES`, default 400).
    #[test]
    #[ignore = "fuzz: run in release with --ignored"]
    fn held_plain_lines_fuzz() {
        let cases: u64 = std::env::var("KAAVA_FUZZ_CASES").ok().and_then(|v| v.parse().ok()).unwrap_or(400);
        let mut dropped = 0;
        for seed in 1_000..1_000 + cases {
            let (cols, rows) = [(120, 30), (80, 24), (30, 8), (200, 5), (2, 1), (1000, 3)][seed as usize % 6];
            let t = std::time::Instant::now();
            let d = compare_held(seed, cols, rows, 50_000);
            if std::env::var_os("KAAVA_FUZZ_VERBOSE").is_some() {
                eprintln!("seed {seed} at {cols}x{rows}: {d} dropped, {:.1} s", t.elapsed().as_secs_f64());
            }
            dropped += d;
        }
        println!("{cases} cases, {dropped} lines dropped");
    }

    /// `n` lines of `y`, in `chunk`-byte pieces, to an engine that parses all and one that holds.
    fn yes(e: &mut Engine, n: usize, chunk: usize, deferred: bool) {
        let data = b"y\r\n".repeat(n);
        for c in data.chunks(chunk) {
            if deferred { e.feed_deferred(c) } else { e.feed(c) }
        }
    }

    #[test]
    fn a_short_line_flood_is_dropped_but_the_lines_a_snapshot_shows() {
        let mut a = Engine::new(120, 30);
        let mut b = Engine::new(120, 30);
        // A full engine first (hot and cold history), and a pen the dropped lines change.
        let full: String = (0..20_000).map(|n| format!("old line {n}\r\n")).collect();
        for e in [&mut a, &mut b] {
            e.feed(full.as_bytes());
            e.feed(b"$ \x1b[31mprompt\x1b[0m\r\n");
        }
        assert!(b.cold.line_count() == cold::SCROLLBACK_LINES && b.term.main_grid().history_size() == hot_lines(120, 30));
        // Held but none dropped yet: the cold lines the held ones push out go as they come.
        yes(&mut a, 5_000, 16_384, false);
        yes(&mut b, 5_000, 16_384, true);
        assert_eq!(b.lines_dropped(), 0);
        assert_eq!(b.cold.line_count(), cold::SCROLLBACK_LINES + 30 + hot_lines(120, 30) + 2 - 5_000);
        for e in [&mut a, &mut b] {
            e.feed_deferred(b"\x1b[1;4:3;44mbold\r\n");
        }
        yes(&mut a, 200_000, 16_384, false);
        yes(&mut b, 200_000, 16_384, true);
        let keep = b.keep_lines();
        assert!(b.lines_dropped() as usize >= 200_000 - keep - DROP_BATCH, "{} dropped", b.lines_dropped());
        assert!(b.held_bytes() <= 3 * (keep + DROP_BATCH + 64) + 16_384, "{} bytes held", b.held_bytes());
        // The engine kept nothing but the screen while it held them.
        assert_eq!(b.cold.line_count(), 0);
        assert_eq!(b.term.main_grid().history_size(), 0);
        b.settle();
        same(&a, &b, "settled");
        assert_eq!(b.cold().line_count(), cold::SCROLLBACK_LINES);
        // The pen the dropped lines set is the one a print gets.
        for e in [&mut a, &mut b] {
            e.feed(b"x");
        }
        same(&a, &b, "printed");
        assert!(b.term().grid().cursor.template.flags.contains(alacritty_terminal::term::cell::Flags::BOLD));
    }

    #[test]
    fn a_link_after_dropped_lines_goes_where_xterm_js_drops_it() {
        // P13: xterm.js's `ybase` counts the dropped lines' line feeds too, so its buffer is full
        // and a link printed after them dies once its line is trimmed (the cold history still
        // holds the line: the snapshot writes it dead).
        for before in [0, 300, 30_000] {
            let mut a = Engine::new(80, 24);
            let mut b = Engine::new(80, 24);
            yes(&mut a, before, 16_384, false);
            yes(&mut b, before, 16_384, true);
            let link = b"\x1b]8;;https://a.example/\x1b\\link\x1b]8;;\x1b\\\r\n";
            a.feed(link);
            b.feed_deferred(link);
            for n in [5_000, 5_000, 200, 300] {
                yes(&mut a, n, 4_096, false);
                yes(&mut b, n, 4_096, true);
                b.settle();
                same(&a, &b, &format!("{before} lines before the link"));
            }
        }
    }

    #[test]
    fn held_lines_are_settled_by_a_snapshot_a_resize_and_any_other_output() {
        // A snapshot taken while lines are held (before any is dropped, and after), the
        // boundaries of the drop, a resize while they are held, ED 3 and the alternate screen.
        let keep = Engine::new(120, 30).keep_lines();
        for n in [10, keep + DROP_BATCH, keep + DROP_BATCH + 1, 3 * keep] {
            for after in [&b""[..], b"\x1b[3J", b"\x1b[?1049hx\x1b[?1049l", b"\x1b[?1049h", b"tail with no end"] {
                let mut a = Engine::new(120, 30);
                let mut b = Engine::new(120, 30);
                let setup = b"\x1b[5;1H\x1b7\x1b[1;1H\x1b[44m";
                a.feed(setup);
                b.feed_deferred(setup);
                let mut data = Vec::new();
                for i in 0..n {
                    data.extend_from_slice(format!("line {i}\x1b[{}m\r\n", 31 + i % 7).as_bytes());
                }
                for c in data.chunks(4_000) {
                    a.feed(c);
                    b.feed_deferred(c);
                }
                a.feed(after);
                b.feed_deferred(after);
                let what = format!("{n} lines, then {:?}", String::from_utf8_lossy(after));
                if after.is_empty() || after.starts_with(b"tail") {
                    assert!(b.held_bytes() > 0, "{what}: nothing held");
                }
                assert_eq!(b.lines_dropped() > 0, n > keep + DROP_BATCH, "{what}: {} dropped", b.lines_dropped());
                b.settle();
                same(&a, &b, &what);
                // Held again, then a resize (which settles them first).
                a.feed(b"held\r\nheld\r\n");
                b.feed_deferred(b"held\r\nheld\r\n");
                a.resize(80, 20);
                b.resize(80, 20);
                same(&a, &b, &format!("{what}, resized"));
                a.feed(REVEAL);
                b.feed_deferred(REVEAL);
                b.settle();
                same(&a, &b, &format!("{what}, revealed"));
            }
        }
    }

    #[test]
    fn nothing_is_held_where_lines_could_not_be_dropped() {
        // The alternate screen, a scroll region, a pending wrap, a link open or registered: each
        // plain line is parsed as it comes.
        for setup in [&b"\x1b[?1049h"[..], b"\x1b[2;10r", b"\x1b[1;10r", b"\x1b]8;;https://a.example/\x1b\\x", b"\x1b]8;;https://a.example/\x1b\\x\x1b]8;;\x1b\\\r\n"] {
            let mut e = Engine::new(120, 30);
            e.feed(setup);
            e.feed_deferred(b"line\r\nline\r\n");
            assert_eq!(e.held_bytes(), 0, "{:?}", String::from_utf8_lossy(setup));
        }
        // From a pending wrap: the line is parsed (only the next could be held).
        let mut e = Engine::new(120, 30);
        e.feed(b"\x1b[1;120Hx");
        e.feed_deferred(b"line\r\n");
        assert_eq!((e.held_bytes(), e.cursor_report()), (0, (3, 1)));
        // A sequence's middle: not held until the parser is at rest.
        let lines = b"line\r\n".repeat(1_000);
        let mut e = Engine::new(120, 30);
        e.feed(b"\x1b[3");
        e.feed_deferred(&[&b"1m\r\n"[..], &lines].concat());
        assert_eq!(e.held_bytes(), lines.len());
        // After output that is not a plain line, from the next line's start; not for a short rest.
        for (rest, held) in [(lines.as_slice(), lines.len()), (&lines[..600], 0)] {
            let mut e = Engine::new(120, 30);
            e.feed_deferred(&[&b"line\r\nx\x1b[K\x1b[2Ay\r\n"[..], rest].concat());
            assert_eq!(e.held_bytes(), held);
        }
    }

    #[test]
    fn held_lines_take_the_room_of_the_history_they_push_out() {
        // G4: a busy session's engine holds its hot and cold history (about 2.7 MiB at 120x30).
        // Held lines take their place as they come, not on top of them: the cold lines they will
        // push out go first, and once some are dropped every row the engine had goes.
        let line = |n: usize| format!("\x1b[32m\u{2713}\x1b[0m case {n:8} \x1b[2m({}ms)\x1b[0m src/module_{}/file_{}.test.ts\r\n", n % 997, n % 13, n % 1000);
        let full: String = (0..20_000).map(line).collect();
        let more: String = (20_000..80_000).map(line).collect();
        let mut e = Engine::new(120, 30);
        e.feed(full.as_bytes());
        let base = alloc::live();
        let mut peak = 0;
        for c in more.as_bytes().chunks(16_384) {
            e.feed_deferred(c);
            peak = peak.max(alloc::live() - base);
        }
        assert!(e.lines_dropped() > 40_000);
        let held = alloc::live() - base;
        e.settle();
        let settled = alloc::live() - base;
        println!("held lines: at most {peak} bytes more than the full engine, {held} at the end; {settled} once settled");
        assert!(peak < 128 * 1024, "holding lines grew the engine by {peak} bytes at most");
        assert!(held < 0, "a flood held takes less than the history it pushed out: {held}");
        assert!(settled < 64 * 1024, "settled: {settled} bytes more than before");
    }

    #[test]
    fn a_progress_line_with_no_line_feed_is_held_no_further_than_the_cap() {
        // The review's case (a): a CR-only meter (curl's `-#`) never ends its line, so no mark
        // is ever made; held bytes must still stop at `HELD_MAX`.
        let mut piece = Vec::new();
        for n in 0..1000 {
            piece.extend_from_slice(format!("\rDownloading {:3}%", n % 100).as_bytes());
        }
        let (mut a, mut b) = (Engine::new(80, 24), Engine::new(80, 24));
        let mut peak = 0;
        for _ in 0..500 {
            a.feed(&piece);
            b.feed_deferred(&piece);
            peak = peak.max(b.held_bytes());
        }
        assert!(peak <= HELD_MAX + piece.len(), "held {peak} bytes");
        b.settle();
        same(&a, &b, "a progress line");
    }

    #[test]
    fn lines_longer_than_the_cap_between_marks_are_held_no_further_than_it() {
        // The review's case (b): 60 lines of about 100 KB (a meter that ends each line), fewer
        // than a mark's 64 lines.
        let mut line = Vec::new();
        for n in 0..10_000 {
            line.extend_from_slice(format!("\r{:3}% done", n % 100).as_bytes());
        }
        line.extend_from_slice(b"\r\n");
        let (mut a, mut b) = (Engine::new(80, 24), Engine::new(80, 24));
        let mut peak = 0;
        for _ in 0..60 {
            a.feed(&line);
            b.feed_deferred(&line);
            peak = peak.max(b.held_bytes());
        }
        assert!(peak <= HELD_MAX + line.len(), "held {peak} bytes");
        b.settle();
        same(&a, &b, "long meter lines");
    }

    /// P28 end to end: 2^31 lines of `yes` held and dropped (about 6 s in release: `cargo test
    /// -p kaava-supervisor --release --lib saved_cursor_survives -- --ignored`), then DECRC.
    #[test]
    #[ignore = "slow: run in release with --ignored"]
    fn the_saved_cursor_survives_two_to_the_31_lines() {
        let mut e = Engine::new(80, 24);
        e.feed(b"\x1b[H\x1b7");
        let chunk = b"y\r\n".repeat(349_525);
        let mut lines = 0u64;
        while lines < (1 << 31) + 1_000 {
            e.feed_deferred(&chunk);
            lines += 349_525;
        }
        e.settle();
        e.feed(b"\x1b8");
        assert_eq!(e.cursor_report().0, 1, "DECRC goes to the first row");
    }
}
