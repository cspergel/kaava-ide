//! The cold history: whole logical lines older than the engine's hot history, serialized as VT
//! text by the snapshot's row writer (`snapshot::Rows`), oldest first. A row that continues on the
//! next one gets no line break, so when a snapshot is drawn, xterm.js wraps the line at its own
//! width; every logical line ends with the default pen and CRLF.
use std::collections::VecDeque;

use alacritty_terminal::{grid::Row, term::cell::Cell};

use super::snapshot::Rows;

/// Bytes of history text kept (the plan's memory strategy).
pub const COLD_CAP: usize = 1024 * 1024;
/// Lines of history a snapshot carries in all, hot and cold: xterm.js's scrollback in Kaava
/// (`TERMINAL_OPTIONS.scrollback` in apps/desktop/src/main.ts).
pub const SCROLLBACK_LINES: usize = 10_000;

/// Lines the cold part keeps while the hot part keeps `hot_lines` rows.
pub fn max_lines(hot_lines: usize) -> usize {
    SCROLLBACK_LINES.saturating_sub(hot_lines)
}

#[derive(Default)]
pub struct Cold {
    /// The text, oldest first.
    bytes: VecDeque<u8>,
    /// The length of each complete logical line in `bytes`, oldest first. A line still being
    /// written (its last row continued into the hot part) is not in here yet.
    lines: VecDeque<usize>,
    /// Bytes of the line still being written, at the end of `bytes`.
    open: usize,
    /// The pen and link state between the rows of a logical line.
    rows: Rows,
    /// Complete lines kept at most ([`max_lines`]).
    max_lines: usize,
}

impl Cold {
    pub fn set_max_lines(&mut self, n: usize) {
        self.max_lines = n;
    }

    /// Appends one row leaving the hot history; `continues`: the logical line goes on in the next.
    pub fn push_row(&mut self, row: &Row<Cell>, continues: bool) {
        let mut out = Vec::with_capacity(row.len() + 16);
        self.rows.row(&mut out, row, row.len(), continues);
        if !continues {
            self.rows.end_line(&mut out);
        }
        self.bytes.extend(out.iter());
        self.open += out.len();
        if !continues {
            self.lines.push_back(self.open);
            self.open = 0;
            // Whole lines only, oldest first; the line still open is never evicted.
            while self.lines.len() > self.max_lines || (self.bytes.len() > COLD_CAP && !self.lines.is_empty()) {
                let len = self.lines.pop_front().expect("a line");
                self.bytes.drain(..len);
            }
        }
    }

    /// The row writer's state after the last row: a snapshot continues from it.
    pub(crate) fn rows(&self) -> &Rows {
        &self.rows
    }

    /// The text, as one copy.
    pub fn bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.bytes.len());
        self.write_to(&mut out);
        out
    }

    /// Appends the text to `out`.
    pub fn write_to(&self, out: &mut Vec<u8>) {
        let (a, b) = self.bytes.as_slices();
        out.extend_from_slice(a);
        out.extend_from_slice(b);
    }

    /// Whether the last line held is still open: it continues in the hot part.
    pub fn open_line(&self) -> bool {
        self.rows.open()
    }

    /// Complete logical lines held.
    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    /// Bytes held.
    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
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

    fn row(text: &str, cols: usize, continues: bool) -> Row<Cell> {
        let mut r = Row::<Cell>::new(cols);
        for (x, c) in text.chars().enumerate() {
            r[Column(x)].c = c;
            r[Column(x)].flags = Flags::WRITTEN;
        }
        if continues {
            r[Column(cols - 1)].flags.insert(Flags::WRAPLINE);
        }
        r
    }

    #[test]
    fn cold_keeps_whole_logical_lines_and_its_caps() {
        let mut cold = Cold::default();
        cold.set_max_lines(3);
        cold.push_row(&row("abcd", 4, true), true);
        cold.push_row(&row("ef", 4, false), false);
        for n in 0..3 {
            cold.push_row(&row(&format!("l{n}"), 4, false), false);
        }
        // Four lines, three kept: the wrapped one (two rows) went whole.
        assert_eq!(cold.bytes(), b"l0\r\nl1\r\nl2\r\n");
        assert_eq!(cold.line_count(), 3);
        // A line still open (it continues in the hot part) is never evicted, nor counted.
        cold.push_row(&row("wxyz", 4, true), true);
        cold.push_row(&row("l3", 4, false), false);
        assert_eq!(cold.bytes(), b"l1\r\nl2\r\nwxyzl3\r\n");
        cold.push_row(&row("open", 4, true), true);
        assert_eq!(cold.line_count(), 3);
        assert_eq!(cold.bytes(), b"l1\r\nl2\r\nwxyzl3\r\nopen");
    }

    #[test]
    fn the_byte_cap_evicts_the_oldest_lines() {
        let mut cold = Cold::default();
        cold.set_max_lines(usize::MAX);
        let text = "y".repeat(98);
        for _ in 0..(COLD_CAP / 100 + 50) {
            cold.push_row(&row(&text, 100, false), false); // 100 bytes a line
        }
        assert!(cold.len() <= COLD_CAP && cold.len() > COLD_CAP - 100, "{} bytes", cold.len());
        assert_eq!(cold.len() % 100, 0, "only whole lines are evicted");
        assert_eq!(cold.line_count(), COLD_CAP / 100);
    }

    #[test]
    fn lines_beyond_xterms_scrollback_are_not_kept() {
        assert_eq!(max_lines(510), 9_490);
        assert_eq!(max_lines(20_000), 0);
    }
}
