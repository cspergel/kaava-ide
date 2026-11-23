//! The cold history: whole logical lines older than the engine's hot history, serialized as VT
//! text by the snapshot's row writer (`snapshot::Rows`), oldest first. A row that continues on the
//! next one gets no line break, so when a snapshot is drawn, xterm.js wraps the line at its own
//! width; every logical line ends with the default pen and CRLF.
use std::collections::VecDeque;

use alacritty_terminal::{grid::Row, term::cell::Cell};

use super::snapshot::Rows;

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
}

impl Cold {
    /// Appends one row leaving the hot history; `continues`: the logical line goes on in the next.
    pub fn push_row(&mut self, row: &Row<Cell>, continues: bool) {
        let mut out = Vec::with_capacity(row.len() + 16);
        self.rows.row(&mut out, row, continues);
        if !continues {
            self.rows.end_line(&mut out);
        }
        self.bytes.extend(out.iter());
        self.open += out.len();
        if !continues {
            self.lines.push_back(self.open);
            self.open = 0;
        }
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
