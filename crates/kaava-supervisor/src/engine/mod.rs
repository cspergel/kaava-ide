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
use alacritty_terminal::{
    event::{Event, EventListener},
    grid::Dimensions,
    term::{Config, Term, TermMode, test::TermSize},
    vte::ansi::{Processor, Timeout},
};

pub mod canonical;
pub mod cold;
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
        Self { term, parser: Processor::new(), cold, clears: 0, win32: false }
    }

    /// Applies delivered output; whole lines leaving the hot history go to the cold history.
    pub fn feed(&mut self, bytes: &[u8]) {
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
        let cold = &mut self.cold;
        self.term.drain_history(keep, |row, continues| cold.push_row(row, continues));
    }

    /// Resizes the terminal as xterm.js 6.0.0 does (P7: `Term::xterm_resize`), clamped to its
    /// minimum size; the hot budget follows. As in xterm.js, a resize to the current size does
    /// nothing, but one that only clamps to it still runs (it clears a pending wrap and the scroll
    /// region).
    pub fn resize(&mut self, cols: u16, rows: u16) {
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
        (self.term.grid().cursor.point.line.0 as usize + 1, self.term.xterm_cursor_x() + 1)
    }

    pub fn mode(&self) -> TermMode {
        *self.term.mode()
    }

    /// The terminal, for reading its state (the snapshot serializer, test tools).
    pub fn term(&self) -> &Term<Silent> {
        &self.term
    }

    /// The cold history: whole logical lines older than the hot history, as VT text.
    pub fn cold(&self) -> &cold::Cold {
        &self.cold
    }

    /// Appends the snapshot: a VT stream that rebuilds this state in a terminal just reset.
    pub fn snapshot(&self, out: &mut Vec<u8>) {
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

    #[path = "../../../tests/common/alloc.rs"]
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
}
