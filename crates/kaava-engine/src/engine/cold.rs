//! The cold history: whole logical lines older than the engine's hot history, serialized as VT
//! text by the snapshot's row writer (`snapshot::Rows`), oldest first. A row that continues on the
//! next one gets no line break, so when a snapshot is drawn, xterm.js wraps the line at its own
//! width; every logical line ends with the default pen and CRLF.
//!
//! The line still being written (its last row continues into the hot part) is capped too, by its
//! rows: one endless line (`type` of a large file with no line break) would otherwise grow the
//! cold part without bound. Its oldest rows are dropped, as xterm.js's scrollback drops them, and
//! the snapshot then starts with a row that continues one no longer there (xterm.js's trimmed
//! buffer starts with a wrapped row). For that, each row that continues another is written as if
//! it came first: its own pen, and a pending wrap entered as the writer enters one.
use std::collections::VecDeque;

use alacritty_terminal::{
    grid::Row,
    term::cell::{Cell, Hyperlink},
};

use super::snapshot::{Pen, Rows, line_rows, render_cold};

/// Bytes of history text kept (the plan's memory strategy).
pub const COLD_CAP: usize = 1024 * 1024;
/// Lines of history a snapshot carries in all, hot and cold: xterm.js's scrollback in Kaava
/// (`TERMINAL_OPTIONS.scrollback` in apps/desktop/src/main.ts).
pub const SCROLLBACK_LINES: usize = 10_000;
/// [`Cold::forget_lines`] gives back the memory of a text buffer past this size.
const FORGET_KEEPS: usize = 64 * 1024;

/// Complete lines the cold part keeps, whatever the hot part keeps: xterm.js's scrollback. With
/// the hot rows on top, a snapshot can carry more than xterm.js keeps (it drops the oldest itself),
/// but never fewer: a cap that fell as `hot_lines` grew (at a narrower width) would drop lines for
/// good, which xterm.js still has. The line still open is held to as many rows.
pub fn max_lines(_hot_lines: usize) -> usize {
    SCROLLBACK_LINES
}

#[derive(Default)]
pub struct Cold {
    /// The text, oldest first.
    bytes: VecDeque<u8>,
    /// The length of each complete logical line in `bytes`, oldest first.
    lines: VecDeque<usize>,
    /// Each row of the line still open (its last row continues into the hot part), at the end of
    /// `bytes`, oldest first: its length, and the pen and link it starts with. It is not in
    /// `lines` yet.
    open: VecDeque<(usize, Option<Pen>, Option<Hyperlink>)>,
    /// The pen and link the oldest row held starts with, once the rows before it were dropped.
    head: (Option<Pen>, Option<Hyperlink>),
    /// The oldest line held lost its first rows (to the caps): it starts with a row that
    /// continues one no longer there.
    cut: bool,
    /// The pen and link state between the rows of a logical line.
    rows: Rows,
    /// Complete lines kept at most ([`max_lines`]).
    max_lines: usize,
    /// One row's text, before it is appended (kept to save an allocation per row).
    scratch: Vec<u8>,
    /// Each complete line's cells unwrapped (`snapshot::line_cells`), or [`COMPLEX`]: its rows at
    /// a width are counted from it, or laid out from its text.
    shapes: VecDeque<u32>,
    /// The width [`Cold::rows_at`] last counted at (0: none), and the rows the complete lines take
    /// there, kept as lines come and go.
    rows_width: usize,
    row_count: usize,
}

/// A line whose rows at a width are laid out from its text (`snapshot::line_rows`).
const COMPLEX: u32 = u32::MAX;

/// The rows a line of `shape` (and `text`) takes at `cols`.
fn rows_of(shape: u32, text: impl FnOnce() -> Vec<u8>, cols: usize) -> usize {
    if shape == COMPLEX { line_rows(&text(), cols) } else { (shape as usize).div_ceil(cols).max(1) }
}

impl Cold {
    pub fn set_max_lines(&mut self, n: usize) {
        self.max_lines = n;
    }

    /// Appends one row leaving the hot history; `continues`: the logical line goes on in the next.
    pub fn push_row(&mut self, row: &Row<Cell>, continues: bool) {
        let ended = !continues;
        if !self.rows.open() && row.wrapped() && self.is_empty() {
            // The row continues one this engine never had (a snapshot of a line cut short, see
            // the module docs): the line is held cut, as the one it came from.
            self.cut = true;
            self.rows.set_open();
        }
        let mut out = std::mem::take(&mut self.scratch);
        out.clear();
        self.rows.set_ids(true);
        // The pen and link a row of a line of several rows starts with (a line of one row, most
        // of them, is never held open).
        let state = (continues || self.rows.open()).then(|| self.rows.state());
        self.rows.cold_row(&mut out, row, continues);
        // Room first, so the text never grows past the cap (nor its buffer: grown by hand).
        self.evict(out.len());
        let need = self.bytes.len() + out.len();
        if need > self.bytes.capacity() {
            let target = (self.bytes.capacity() * 2).max(need).min(COLD_CAP.max(need));
            self.bytes.reserve_exact(target - self.bytes.len());
        }
        self.bytes.extend(&out);
        let len = out.len();
        match state {
            Some((pen, link)) => {
                self.open.push_back((len, pen, link));
                if !continues {
                    self.lines.push_back(self.open.drain(..).map(|r| r.0).sum());
                }
            }
            None => self.lines.push_back(len),
        }
        if ended {
            // The line's text: this row's, or all of its rows'.
            let total = *self.lines.back().expect("a line");
            let text = || if total == len { out.clone() } else { self.bytes.range(self.bytes.len() - total..).copied().collect() };
            let shape = if total == len { super::snapshot::line_cells(&out) } else { super::snapshot::line_cells(&text()) }.map_or(COMPLEX, |c| c.min(COMPLEX as usize - 1) as u32);
            if self.rows_width != 0 {
                self.row_count += rows_of(shape, text, self.rows_width);
            }
            self.shapes.push_back(shape);
        }
        self.scratch = out;
        self.evict(0);
    }

    /// [`Cold::rows_at`], without keeping the count (counted again unless it is at `cols`).
    pub fn rows_now(&self, cols: usize) -> usize {
        if cols == self.rows_width {
            return self.row_count + self.open.len();
        }
        let mut fresh = Cold { rows_width: 0, ..Default::default() };
        fresh.lines = self.lines.clone();
        fresh.shapes = self.shapes.clone();
        fresh.bytes = self.bytes.clone();
        fresh.open = self.open.clone();
        fresh.rows_at(cols)
    }

    /// The rows the history takes drawn at `cols` columns (xterm.js's rows above the engine's own
    /// history, P20). Counted again when the width changes, and kept as lines come and go. The
    /// line still open counts the rows it was pushed as (a resize reflows only the hot part).
    pub fn rows_at(&mut self, cols: usize) -> usize {
        if cols != self.rows_width {
            let (a, b) = self.bytes.as_slices();
            let text = [a, b].concat();
            let mut at = 0;
            self.row_count = 0;
            for (len, shape) in self.lines.iter().zip(&self.shapes) {
                self.row_count += rows_of(*shape, || text[at..at + len].to_vec(), cols);
                at += len;
            }
            self.rows_width = cols;
        }
        self.row_count + self.open.len()
    }

    /// Drops the oldest complete lines past the caps, then the oldest rows of the open line, so
    /// that `incoming` more bytes fit.
    fn evict(&mut self, incoming: usize) {
        loop {
            let over = self.bytes.len() + incoming > COLD_CAP;
            // A line older than the newest 10 000 rows is past xterm.js's scrollback too.
            let past = self.lines.len() > self.max_lines || self.lines.len() + self.open.len() > SCROLLBACK_LINES;
            if !self.lines.is_empty() && (over || past) {
                self.pop_line();
            } else if !self.open.is_empty() && (over || self.open.len() > SCROLLBACK_LINES) {
                let (len, ..) = self.open.pop_front().expect("a row");
                self.bytes.drain(..len);
                self.cut = true;
                if let Some((_, pen, link)) = self.open.front() {
                    self.head = (*pen, link.clone());
                }
            } else {
                return;
            }
        }
    }

    /// Drops the oldest complete line.
    fn pop_line(&mut self) {
        let len = self.lines.pop_front().expect("a line");
        let shape = self.shapes.pop_front().expect("a line's shape");
        if self.rows_width != 0 {
            let bytes = &self.bytes;
            self.row_count -= rows_of(shape, || bytes.range(..len).copied().collect(), self.rows_width);
        }
        self.bytes.drain(..len);
        // Only the oldest line can have been cut. Lines start with the default pen.
        self.cut = false;
        self.head = (Some(Pen::default()), None);
    }

    /// Drops the `n` oldest complete lines (at most all of them), as the caps would drop them:
    /// the engine knows lines to come push them out (`Engine::feed_deferred`).
    /// The memory they took is given back (the lines to come take its place).
    pub fn forget_lines(&mut self, n: usize) {
        for _ in 0..n.min(self.lines.len()) {
            self.pop_line();
        }
        if self.bytes.capacity() > FORGET_KEEPS && self.bytes.len() < self.bytes.capacity() / 4 * 3 {
            self.bytes.shrink_to(self.bytes.len());
            self.lines.shrink_to(self.lines.len());
            self.shapes.shrink_to(self.shapes.len());
        }
    }

    /// Drops everything held (ED 3, as xterm.js clears its scrollback).
    pub fn clear(&mut self) {
        *self = Self { max_lines: self.max_lines, rows_width: self.rows_width, ..Self::default() };
    }

    /// The text held, as one copy (without what [`Cold::write_to`] adds for a cut line).
    pub fn bytes(&self) -> Vec<u8> {
        let (a, b) = self.bytes.as_slices();
        [a, b].concat()
    }

    /// Appends the history to `out`, a terminal just reset and `cols` wide, laid out at that
    /// width (`snapshot::render_cold`), and returns the row writer's state for the rows after it.
    /// A line cut short starts with a row xterm.js marks wrapped (`snapshot::start_wrapped`),
    /// with the pen and link its first row had.
    /// A link xterm.js no longer has (`alive`: `Term::link_alive` of its url id) is not opened.
    pub(crate) fn write_to(&self, out: &mut Vec<u8>, cols: usize, screen_rows: usize, alive: &dyn Fn(u32) -> bool) -> Rows {
        let mut rows = Rows::default();
        if self.cut {
            super::snapshot::start_wrapped(out, cols, screen_rows, false);
            rows.set_pen(out, self.head.0.unwrap_or_default());
            rows.set_link(out, self.head.1.clone().filter(|l| alive(l.url_id())));
        }
        // The run of erased cells the open line ends with (the hot part goes on after it).
        let mut after = self.rows.clone();
        let mut tail = Vec::new();
        after.flush_gap(&mut tail);
        after.flush_pen_null(&mut tail);
        after.set_ids(false);
        let (a, b) = self.bytes.as_slices();
        let open = self.rows.open();
        if b.is_empty() && tail.is_empty() {
            render_cold(out, a, cols, open, alive);
        } else {
            render_cold(out, &[a, b, &tail].concat(), cols, open, alive);
        }
        after
    }

    /// The url ids of the links the text opens (a test tool: it reads the whole text).
    pub fn url_ids(&self) -> Vec<u32> {
        let text = self.bytes();
        let mut ids = Vec::new();
        let mut i = 0;
        while let Some(p) = memchr::memchr(super::snapshot::GAP, &text[i..]).map(|p| i + p) {
            let kind = text.get(p + 1).copied();
            let (n, len) = if kind == Some(super::snapshot::GAP_PEN_NULL) { (0, 0) } else { super::snapshot::gap_count(&text, p + 2) };
            if kind == Some(super::snapshot::GAP_LINK) && !ids.contains(&(n as u32)) {
                ids.push(n as u32);
            }
            i = p + 2 + len;
        }
        ids
    }

    /// Whether the last line held is still open: it continues in the hot part.
    pub fn open_line(&self) -> bool {
        self.rows.open()
    }

    /// Whether the oldest line held lost its first rows.
    pub fn cut(&self) -> bool {
        self.cut
    }

    /// Complete logical lines held.
    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    /// Bytes held.
    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    /// Nothing held, and nothing was dropped from a line still continuing in the hot part.
    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty() && !self.cut
    }
}

#[cfg(test)]
mod tests {
    use alacritty_terminal::{
        grid::Row,
        index::Column,
        term::cell::{Cell, Flags},
    };

    use super::*;

    fn row(text: &str, cols: usize, wrapped: bool) -> Row<Cell> {
        let mut r = Row::<Cell>::new(cols);
        for (x, c) in text.chars().enumerate() {
            r[Column(x)].c = c;
            r[Column(x)].flags = Flags::WRITTEN;
        }
        // A row continuing another is wrapped (xterm.js's `isWrapped`), as the engine drains it.
        r.set_wrapped(wrapped);
        r
    }

    #[test]
    fn cold_keeps_whole_logical_lines_and_its_caps() {
        let mut cold = Cold::default();
        cold.set_max_lines(3);
        cold.push_row(&row("abcd", 4, false), true);
        cold.push_row(&row("ef", 4, true), false);
        for n in 0..3 {
            cold.push_row(&row(&format!("l{n}"), 4, false), false);
        }
        // Four lines, three kept: the wrapped one (two rows) went whole.
        assert_eq!(cold.bytes(), b"l0\r\nl1\r\nl2\r\n");
        assert_eq!(cold.line_count(), 3);
        // A line still open (it continues in the hot part) is not counted as a line.
        cold.push_row(&row("wxyz", 4, false), true);
        cold.push_row(&row("l3", 4, true), false);
        assert_eq!(cold.bytes(), b"l1\r\nl2\r\nwxyzl3\r\n");
        cold.push_row(&row("open", 4, false), true);
        assert_eq!(cold.line_count(), 3);
        assert_eq!(cold.bytes(), b"l1\r\nl2\r\nwxyzl3\r\nopen");
    }

    #[test]
    fn the_byte_cap_evicts_the_oldest_lines() {
        let mut cold = Cold::default();
        cold.set_max_lines(usize::MAX);
        let text = "y".repeat(198);
        for _ in 0..(COLD_CAP / 200 + 50) {
            cold.push_row(&row(&text, 200, false), false); // 200 bytes a line
        }
        assert!(cold.len() <= COLD_CAP && cold.len() > COLD_CAP - 200, "{} bytes", cold.len());
        assert_eq!(cold.len() % 200, 0, "only whole lines are evicted");
        assert_eq!(cold.line_count(), COLD_CAP / 200);
    }

    #[test]
    fn lines_beyond_xterms_scrollback_are_not_kept() {
        assert_eq!(max_lines(510), SCROLLBACK_LINES);
        assert_eq!(max_lines(2_000), SCROLLBACK_LINES, "not fewer once the hot part holds more");
    }

    #[test]
    fn the_open_line_keeps_its_newest_rows_and_is_marked_cut() {
        // One endless line at 2 columns: the row cap (xterm.js's scrollback) binds.
        let mut cold = Cold::default();
        cold.set_max_lines(9_000);
        cold.push_row(&row("l0", 2, false), false);
        for n in 0..SCROLLBACK_LINES + 5 {
            cold.push_row(&row(&format!("{}", n % 10).repeat(2), 2, n > 0), true);
        }
        assert_eq!(cold.line_count(), 0, "the complete line went first");
        assert_eq!(cold.len(), 2 * SCROLLBACK_LINES);
        assert!(cold.cut() && cold.open_line() && !cold.is_empty());
        assert!(cold.bytes().starts_with(b"5566"), "the oldest rows went");
        // A snapshot starts it on a row xterm.js marks wrapped: `cols` spaces, one more that
        // wraps, then DL of the first row.
        let mut out = Vec::new();
        cold.write_to(&mut out, 4, 3, &|_| true);
        assert!(out.starts_with(b"     \x1b[H\x1b[M5566"), "{:?}", String::from_utf8_lossy(&out[..20]));
        // The line ends: it stays cut until it is evicted itself.
        cold.push_row(&row("e", 2, true), false);
        assert!(cold.cut() && !cold.open_line());
        assert_eq!(cold.line_count(), 1);
        cold.set_max_lines(1);
        cold.push_row(&row("n", 2, false), false);
        assert!(!cold.cut());
        assert_eq!(cold.bytes(), b"n\r\n");
    }

    #[test]
    fn the_open_line_is_held_to_the_byte_cap() {
        let mut cold = Cold::default();
        cold.set_max_lines(usize::MAX);
        let text = "y".repeat(200);
        for n in 0..COLD_CAP / 200 + 50 {
            cold.push_row(&row(&text, 200, n > 0), true); // 200 bytes a row
        }
        assert!(cold.len() <= COLD_CAP && cold.len() > COLD_CAP - 200, "{} bytes", cold.len());
        assert_eq!(cold.len() % 200, 0, "only whole rows are dropped");
        assert!(cold.cut());
        // Nor does the buffer grow past the cap.
        assert!(cold.bytes.capacity() <= COLD_CAP, "{}", cold.bytes.capacity());
    }

    #[test]
    fn the_pen_carries_across_the_rows_of_a_line() {
        // Nothing in the text depends on where the line's rows were cut: xterm.js lays it out
        // again at the width it is drawn at.
        let red = |text: &str, wrapped: bool| {
            let mut r = row(text, 4, wrapped);
            for x in 0..text.len() {
                r[Column(x)].fg = alacritty_terminal::vte::ansi::Color::Named(alacritty_terminal::vte::ansi::NamedColor::Red);
            }
            r
        };
        let mut cold = Cold::default();
        cold.set_max_lines(10);
        cold.push_row(&red("rrrr", false), true);
        cold.push_row(&red("rr", true), false);
        cold.push_row(&row("abcd", 4, false), true);
        cold.push_row(&row("ef", 4, true), false);
        assert_eq!(String::from_utf8_lossy(&cold.bytes()), "\x1b[0;31mrrrrrr\x1b[0m\r\nabcdef\r\n");
        // Once the rows before it are dropped, a row starts with the pen it had.
        let mut cold = Cold::default();
        cold.set_max_lines(10);
        cold.push_row(&red("rrrr", false), true);
        for _ in 0..SCROLLBACK_LINES {
            cold.push_row(&red("rrrr", true), true);
        }
        let mut out = Vec::new();
        cold.write_to(&mut out, 4, 3, &|_| true);
        assert!(out.starts_with(b"     \x1b[H\x1b[M\x1b[0;31mrrrr"), "{:?}", String::from_utf8_lossy(&out[..30]));
    }

    #[test]
    fn erased_runs_are_laid_out_at_the_width_drawn() {
        // `a\tb` held at 20 columns, drawn at 5: the run of erased cells wraps as xterm.js's
        // reflow wraps it (here: one row of four erased cells, then `b` after three more).
        let mut r = row("a", 20, false);
        r[Column(8)].c = 'b';
        r[Column(8)].flags = Flags::WRITTEN;
        let mut cold = Cold::default();
        cold.set_max_lines(10);
        cold.push_row(&r, false);
        assert_eq!(cold.bytes(), b"a\xff\x00\x07b\r\n");
        let mut out = Vec::new();
        cold.write_to(&mut out, 20, 3, &|_| true);
        assert_eq!(String::from_utf8_lossy(&out), "a\x1b[7Cb\r\n");
        let mut out = Vec::new();
        cold.write_to(&mut out, 5, 3, &|_| true);
        assert_eq!(String::from_utf8_lossy(&out), "a\x1b[3C\x1b[0m\u{65e5}\r\x1b[0m\x1b[2X\x1b[3Cb\r\n");
    }

    #[test]
    fn a_first_row_that_continues_one_never_held_is_cut() {
        // An engine restored from the snapshot of a cut line: its first row is wrapped.
        let mut cold = Cold::default();
        cold.set_max_lines(10);
        cold.push_row(&row("cdef", 4, true), true);
        cold.push_row(&row("g", 4, true), false);
        assert!(cold.cut());
        let mut out = Vec::new();
        cold.write_to(&mut out, 4, 3, &|_| true);
        assert_eq!(out, b"     \x1b[H\x1b[Mcdefg\r\n");
        // Not once something is held.
        let mut cold = Cold::default();
        cold.set_max_lines(10);
        cold.push_row(&row("a", 4, false), false);
        cold.push_row(&row("cdef", 4, true), false);
        assert!(!cold.cut());
    }

    /// The cold history `lines` (rows of `cols`; `'#'` a null cell with a red pen, `'_'` an erased
    /// one; a line's rows continue each other) drawn at `width` into a terminal tall enough to keep
    /// it all on its screen: each row as text (`#` and `_` again, `W` a wide char) and whether
    /// it is wrapped.
    fn drawn(lines: &[&[&str]], cols: usize, width: u16) -> Vec<(String, bool)> {
        use alacritty_terminal::{grid::Dimensions, index::Line, vte::ansi::NamedColor};
        let mut cold = Cold::default();
        cold.set_max_lines(100);
        for line in lines {
            for (i, text) in line.iter().enumerate() {
                let mut r = row("", cols, i > 0);
                for (x, c) in text.chars().enumerate() {
                    match c {
                        '#' => r[Column(x)].fg = alacritty_terminal::vte::ansi::Color::Named(NamedColor::Red),
                        '%' => {
                            r[Column(x)].fg = alacritty_terminal::vte::ansi::Color::Named(NamedColor::Red);
                            r[Column(x)].bg = alacritty_terminal::vte::ansi::Color::Named(NamedColor::Blue);
                        }
                        '_' => {}
                        'W' => {
                            r[Column(x)].c = '日';
                            r[Column(x)].flags = Flags::WRITTEN | Flags::WIDE_CHAR;
                            r[Column(x + 1)].flags = Flags::WRITTEN | Flags::WIDE_CHAR_SPACER;
                        }
                        'w' => {}
                        c => {
                            r[Column(x)].c = c;
                            r[Column(x)].flags = Flags::WRITTEN;
                        }
                    }
                }
                cold.push_row(&r, i + 1 < line.len());
            }
        }
        let mut out = Vec::new();
        cold.write_to(&mut out, width as usize, 40, &|_| true);
        let mut e = super::super::Engine::new(width, 40);
        e.feed(&out);
        let g = e.term().grid();
        let red = alacritty_terminal::vte::ansi::Color::Named(NamedColor::Red);
        let mut rows: Vec<(String, bool)> = (0..g.screen_lines() as i32)
            .map(|y| {
                let r = &g[Line(y)];
                let text: String = (0..width as usize)
                    .map(|x| {
                        let c = &r[Column(x)];
                        match () {
                            _ if c.flags.contains(Flags::WIDE_CHAR) => 'W',
                            _ if c.flags.contains(Flags::WIDE_CHAR_SPACER) => 'w',
                            _ if c.flags.contains(Flags::WRITTEN) => c.c,
                            _ if c.fg == red && c.bg == alacritty_terminal::vte::ansi::Color::Named(NamedColor::Blue) => '%',
                            _ if c.fg == red => '#',
                            _ => '_',
                        }
                    })
                    .collect();
                (text, r.wrapped())
            })
            .collect();
        // The rows after the last one drawn on (the cursor's below it, and the rest of the screen).
        while rows.last().is_some_and(|(t, w)| !w && t.chars().all(|c| c == '_')) {
            rows.pop();
        }
        rows
    }

    #[test]
    fn a_row_a_wrap_fills_with_a_background_keeps_the_line_s_default_cells() {
        // A line printed on a blue background that wraps where it is drawn: at the screen's
        // bottom, the row the wrap scrolls in is filled with blue, where the line has the default
        // after its last cell (and in a run of erased cells).
        use alacritty_terminal::{grid::Dimensions, index::Line, vte::ansi::NamedColor};
        let blue = alacritty_terminal::vte::ansi::Color::Named(NamedColor::Blue);
        let line = |text: &str| {
            let mut r = row(text, 12, false);
            for x in 0..text.len() {
                r[Column(x)].bg = blue;
            }
            r
        };
        let mut gapped = line("abcdefgh");
        gapped[Column(10)].c = 'z';
        gapped[Column(10)].flags = Flags::WRITTEN;
        for r in [line("abcdefgh"), gapped] {
            let mut cold = Cold::default();
            cold.set_max_lines(10);
            cold.push_row(&r, false);
            let mut out = Vec::new();
            cold.write_to(&mut out, 6, 1, &|_| true);
            let mut e = super::super::Engine::new(6, 1);
            e.feed(&out);
            let g = e.term().grid();
            let bgs: Vec<String> = (-(g.history_size() as i32)..1)
                .map(|y| (0..6).map(|x| if g[Line(y)][Column(x)].bg == blue { 'b' } else { '.' }).collect())
                .collect();
            assert_eq!(bgs[..2], ["bbbbbb", "bb...."], "{:?}", String::from_utf8_lossy(&out));
        }
    }

    #[test]
    fn a_background_to_the_row_s_end_starts_after_the_erased_run_before_it() {
        use alacritty_terminal::{index::Line, vte::ansi::NamedColor};
        let blue = alacritty_terminal::vte::ansi::Color::Named(NamedColor::Blue);
        let mut r = row("ab", 10, false);
        r[Column(8)].bg = blue;
        r[Column(9)].bg = blue;
        let mut cold = Cold::default();
        cold.set_max_lines(10);
        cold.push_row(&r, false);
        let mut out = Vec::new();
        cold.write_to(&mut out, 10, 3, &|_| true);
        let mut e = super::super::Engine::new(10, 3);
        e.feed(&out);
        let bgs: Vec<bool> = (0..10).map(|x| e.term().grid()[Line(0)][Column(x)].bg == blue).collect();
        assert_eq!(bgs, [false, false, false, false, false, false, false, false, true, true], "{:?}", String::from_utf8_lossy(&out));
    }

    #[test]
    fn null_cells_that_keep_a_pen_are_drawn_so() {
        let rows = |v: &[(&str, bool)]| v.iter().map(|(t, w)| (t.to_string(), *w)).collect::<Vec<_>>();
        // Inside a line, ending one, in the last column drawn with the line going on there, and
        // ending a line there.
        assert_eq!(drawn(&[&["a#b"], &["ab#"]], 5, 5), rows(&[("a#b__", false), ("ab#__", false)]));
        assert_eq!(drawn(&[&["abcd#", "ef"]], 5, 5), rows(&[("abcd#", false), ("ef___", true)]));
        assert_eq!(drawn(&[&["abcd#"], &["x"]], 5, 5), rows(&[("abcd#", false), ("x____", false)]));
        // Ending a line in the last column with a background: the row its wide char wrapped into
        // is left, and so is that row's fill.
        assert_eq!(drawn(&[&["abc%"], &["x"]], 4, 4), rows(&[("abc%", false), ("x___", false)]));
        // A run of ten erased cells: its count is an LF byte, which does not end the line.
        assert_eq!(drawn(&[&["__________x"], &["y"]], 12, 12), rows(&[("__________x_", false), ("y___________", false)]));
        // Laid out at another width, as xterm.js's reflow lays them out.
        assert_eq!(drawn(&[&["abcd#", "ef"]], 5, 3), rows(&[("abc", false), ("d#e", true), ("f__", true)]));
        // The one ending a row before a wide char is the placeholder of one that did not fit: it
        // goes, and the wide char wraps again where it does not fit.
        assert_eq!(drawn(&[&["abcd#", "Ww"]], 5, 5), rows(&[("abcd_", false), ("Ww___", true)]));
    }

    #[test]
    fn a_null_cell_with_a_pen_ending_a_line_in_the_last_column_breaks_it_on_one_row() {
        // The wide char that makes it wraps, and its wrap is the line break: on a screen of one
        // row the row it ends has gone into the history, where no cursor goes back up to.
        use alacritty_terminal::{grid::Dimensions, index::Line, vte::ansi::NamedColor};
        let red = alacritty_terminal::vte::ansi::Color::Named(NamedColor::Red);
        let mut r = row("abcd", 5, false);
        r[Column(4)].fg = red;
        for rows in [1, 3] {
            let mut cold = Cold::default();
            cold.set_max_lines(10);
            cold.push_row(&r, false);
            cold.push_row(&row("x", 5, false), false);
            let mut out = Vec::new();
            cold.write_to(&mut out, 5, rows, &|_| true);
            let mut e = super::super::Engine::new(5, rows as u16);
            e.feed(&out);
            let g = e.term().grid();
            let texts: Vec<String> = (-(g.history_size() as i32)..g.screen_lines() as i32).map(|y| (0..5).map(|x| g[Line(y)][Column(x)].c).collect::<String>()).collect();
            let x = texts.iter().position(|t| t.starts_with('x')).unwrap_or_else(|| panic!("{texts:?}"));
            assert!(x >= 1 && texts[x - 1].starts_with("abcd"), "{rows} rows: {texts:?} from {:?}", String::from_utf8_lossy(&out));
            assert_eq!(g[Line(x as i32 - g.history_size() as i32 - 1)][Column(4)].fg, red);
            assert!(!g[Line(x as i32 - g.history_size() as i32)].wrapped());
        }
    }

    #[test]
    fn the_rows_counted_at_a_width_are_the_rows_drawn() {
        // P20: ED 3 moves xterm.js's saved cursor by the cold rows at the width it is drawn at.
        use alacritty_terminal::grid::Dimensions;
        let mut e = super::super::Engine::new(12, 3);
        let mut stream = Vec::new();
        for n in 0..2_600 {
            let text = match n % 7 {
                0 => format!("plain {n}"),
                1 => "日本語テキスト漢字かな".to_string(),
                2 => format!("\x1b[31m{}\x1b[0m", "x".repeat(n % 40)),
                3 => format!("a\tb{n}"),
                4 => format!("e\u{301}{}", "🚀".repeat(n % 9)),
                5 => "abcdefghijk\x1b[44m日\x1b[0m".to_string(),
                _ => String::new(),
            };
            stream.extend_from_slice(format!("{text}\r\n").as_bytes());
        }
        e.feed(&stream);
        let mut cold = std::mem::take(&mut e.cold);
        assert!(cold.line_count() > 500);
        for width in [2, 3, 5, 7, 12, 40, 200] {
            let mut out = Vec::new();
            cold.write_to(&mut out, width, 3, &|_| true);
            let mut drawn = super::super::Engine::new(width as u16, 3);
            drawn.feed(&out);
            let g = drawn.term.grid();
            let rows = g.history_size() + g.cursor.point.line.0 as usize + drawn.cold.rows_at(width);
            assert_eq!(cold.rows_at(width), rows, "at {width} columns");
        }
        // Each line alone, drawn into a screen tall enough to hold it: the rows the cursor went down.
        let text = cold.bytes();
        for width in [2, 3, 5, 12] {
            let (mut counted, mut drawn_rows) = (0, 0);
            for line in text.split_inclusive(|&b| b == b'\n').step_by(5) {
                let mut out = Vec::new();
                super::super::snapshot::render_cold(&mut out, line, width, false, &|_| true);
                let mut alone = super::super::Engine::new(width as u16, 200);
                alone.feed(&out);
                drawn_rows += alone.term.grid().cursor.point.line.0 as usize;
                counted += super::super::snapshot::line_rows(line, width);
            }
            assert_eq!(counted, drawn_rows, "at {width} columns, line by line");
        }
        // Kept as lines come and go.
        let at = cold.rows_at(7);
        cold.push_row(&row("abcdefghij", 10, false), false);
        let kept = cold.rows_at(7);
        assert_eq!(kept, at + 2);
        cold.rows_width = 0;
        assert_eq!(cold.rows_at(7), kept);
        cold.clear();
        assert_eq!(cold.rows_at(7), 0);
    }

    /// Release throughput of `Engine::feed` on short-line floods (the review's I9: each scrolled row
    /// costs a cold push and, at the caps, an eviction), in 4 KiB chunks at 120x30, best of
    /// `KAAVA_PERF_ROUNDS` (default 7): `cargo test -p kaava-supervisor --release --lib
    /// cold::tests::short_line_flood_throughput -- --ignored --nocapture`.
    #[test]
    #[ignore = "perf: run in release with --ignored --nocapture"]
    fn short_line_flood_throughput() {
        let rounds: usize = std::env::var("KAAVA_PERF_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(7);
        let long = format!("{}\r\n", "x".repeat(118));
        for (name, unit) in [("LF-only", "\n"), ("CRLF", "\r\n"), ("y\\r\\n", "y\r\n"), ("hello world\\r\\n", "hello world\r\n"), ("line\\e[K\\r\\n", "line\x1b[K\r\n"), ("120-column lines", long.as_str())] {
            let data = unit.repeat((16 << 20) / unit.len());
            let mib = data.len() as f64 / (1024.0 * 1024.0);
            let mut best = f64::MAX;
            for _ in 0..rounds {
                let mut e = super::super::Engine::new(120, 30);
                let t = std::time::Instant::now();
                for chunk in data.as_bytes().chunks(4096) {
                    e.feed(chunk);
                }
                best = best.min(t.elapsed().as_secs_f64());
            }
            println!("{name:18} {:7.1} MiB/s", mib / best);
        }
    }

    /// Release throughput of the engine in 4 KiB chunks (G2), with and without the cold writer:
    /// `cargo test -p kaava-supervisor --release --lib cold::tests::cold_writer_throughput --
    /// --ignored --nocapture`. "drain": the hot history drained as the engine drains it, the rows
    /// discarded (the parse alone); "engine": `Engine::feed`, the rows going to the cold history;
    /// "held": `Engine::feed_deferred`, as a session feeds it (plain lines held, the oldest of a
    /// long run dropped), settled at the end. The modes alternate, best of `KAAVA_PERF_ROUNDS` (default 9) each, for a busy machine.
    #[test]
    #[ignore = "perf: run in release with --ignored --nocapture"]
    fn cold_writer_throughput() {
        use alacritty_terminal::grid::Dimensions;

        use super::super::{DRAIN_SLACK, Engine, FEED_STEP, hot_lines};
        let rounds: usize = std::env::var("KAAVA_PERF_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(9);
        let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../kaava-supervisor/fixtures/vt");
        let modes = ["drain", "serialize", "engine", "held"];
        for (name, file, reps) in [("flood", "flood-tail.bin", 8), ("claude-like", "claude-like.bin", 256), ("torture", "torture.bin", 100)] {
            let data = std::fs::read(fixtures.join(file)).unwrap().repeat(reps);
            let mib = data.len() as f64 / (1024.0 * 1024.0);
            let mut best = [f64::MAX; 4];
            let mut cold = (0, 0);
            for _ in 0..rounds {
                for (m, mode) in modes.iter().enumerate() {
                    let mut e = Engine::new(120, 30);
                    let mut rows = super::super::snapshot::Rows::default();
                    let mut out: Vec<u8> = Vec::new();
                    let t = std::time::Instant::now();
                    for chunk in data.chunks(4096) {
                        if *mode == "engine" {
                            e.feed(chunk);
                            continue;
                        }
                        if *mode == "held" {
                            e.feed_deferred(chunk);
                            continue;
                        }
                        for step in chunk.chunks(FEED_STEP) {
                            e.parser.advance(&mut e.term, step);
                            let keep = hot_lines(e.term.columns(), e.term.screen_lines());
                            if e.term.main_grid().history_size() > keep + DRAIN_SLACK {
                                if *mode == "drain" {
                                    e.term.drain_history(keep, |_, _| {});
                                } else {
                                    let (rows, out) = (&mut rows, &mut out);
                                    e.term.drain_history(keep, |r, c| {
                                        rows.cold_row(out, r, c);
                                        out.clear();
                                    });
                                }
                            }
                        }
                        e.term.end_print_run();
                    }
                    e.settle();
                    best[m] = best[m].min(t.elapsed().as_secs_f64());
                    if *mode == "engine" {
                        cold = (e.cold().len(), e.cold().line_count());
                    }
                }
            }
            let rate = |m: usize| mib / best[m];
            println!(
                "{name:12} {mib:5.1} MiB: drain {:6.1} MiB/s, serialize {:6.1}, engine {:6.1} MiB/s ({:4.1} % below drain), held {:6.1}; cold {} KiB, {} lines",
                rate(0),
                rate(1),
                rate(2),
                100.0 * (1.0 - rate(2) / rate(0)),
                rate(3),
                cold.0 / 1024,
                cold.1
            );
        }
    }
}
