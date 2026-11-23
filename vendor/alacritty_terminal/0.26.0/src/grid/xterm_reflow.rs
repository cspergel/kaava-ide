//! Kaava P7: xterm.js 6.0.0's resize and reflow, ported function by function, so that Kaava's
//! headless terminal (a `Term` in the supervisor) and the xterm.js that draws it hold the same
//! rows after a resize. Upstream: <https://github.com/xtermjs/xterm.js>, tag `6.0.0`,
//! `src/common/buffer/Buffer.ts` (`resize`, `_reflow*`), `BufferReflow.ts` and the `BufferLine.ts`
//! helpers they use (MIT licence, (c) The xterm.js authors). Each function below names the one it
//! ports and its lines in that release, so a later xterm.js diff maps onto this file.
//!
//! The configuration ported is the one Kaava runs xterm.js with: no `windowsPty`, no
//! `windowsMode` (the non-Windows path through `Buffer.resize`), `reflowCursorLine` false. Its
//! oddities are kept as they are, not fixed: the cursor's own wrapped line is not reflowed (a
//! shrink cuts its tail off), background-only cells at a line's end are not content, rows
//! shrinking remove lines below the cursor whatever they hold, and the reflow's "sanity check"
//! break is kept.
//!
//! The model, xterm.js on the left:
//!
//! | xterm.js                      | here                                                    |
//! |-------------------------------|---------------------------------------------------------|
//! | `buffer.lines`, oldest first  | the grid's history and screen rows, oldest first        |
//! | `BufferLine.isWrapped`        | [`Row::wrapped`] (P7: the row's own flag)               |
//! | `ybase`                       | the history size                                        |
//! | `x`, `y`                      | the cursor; `x == cols` is `input_needs_wrap`           |
//! | `savedX`, `savedY` (absolute) | the saved cursor (relative to the screen, so `savedY` is `ybase + line`) |
//! | a cell's content (`hasContent`) | P6 `WRITTEN`                                          |
//! | width 2 / width 0             | `WIDE_CHAR` / `WIDE_CHAR_SPACER` (P7: or `ZERO_WIDTH`)  |
//! | the null cell                 | `Cell::default()`                                       |
//! | `BufferLine._combined`        | [`Row::combined`] (P7)                                  |
//! | `ydisp`                       | not modelled (the display offset is reset to 0)         |
use std::cmp::{max, min};
use std::mem;

use super::{Dimensions, Grid, Row};
use crate::index::{Column, Line, Point};
use crate::term::cell::{Cell, Flags};

/// What a resize needs to know beyond the new size.
#[derive(Clone, Copy, Debug)]
pub struct XtermResize {
    pub columns: usize,
    pub lines: usize,
    /// The main buffer: it has a history and reflows (`_hasScrollback`, `_isReflowEnabled`). The
    /// alternate one does neither.
    pub main: bool,
    /// xterm.js's `scrollback` option: its main buffer holds that many lines above the screen.
    pub scrollback: usize,
    /// The buffer's `lines.maxLength` before the resize: the old rows plus `scrollback` for the
    /// main buffer; for the alternate one, the rows it had when last cleared, or more (see
    /// `Term::xterm_resize`).
    pub max_length: usize,
    /// Rows older than the grid's oldest are kept elsewhere (Kaava's cold history). Where xterm.js
    /// stops the saved cursor at the buffer's first line (`Math.max(savedY - n, 0)`), that line is
    /// then not one this grid holds, so the saved cursor is not stopped at the grid's first row.
    pub history_above: bool,
}

/// Kaava P13: an event xterm.js's `CircularList` fires during a resize, which moves its line
/// markers (`term::xterm_links`). Indices count from the grid's oldest row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineEvent {
    Trim(usize),
    Insert { index: usize, amount: usize },
    Delete { index: usize, amount: usize },
}

// --- BufferLine.ts ---------------------------------------------------------------------------

/// `BufferLine.getWidth` (L113). Past the row's end a `Uint32Array` reads 0.
fn width(row: &Row<Cell>, x: usize) -> usize {
    if x >= row.len() {
        return 0;
    }
    let flags = row[Column(x)].flags;
    if flags.contains(Flags::WIDE_CHAR) {
        2
    } else if flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::ZERO_WIDTH) {
        0
    } else {
        1
    }
}

/// `BufferLine.hasContent` (L137): a printed cell (P6 `WRITTEN`). A written space has content; an
/// erased cell, a background-only cell and a wide char's spacer have none.
fn has_content(row: &Row<Cell>, x: usize) -> bool {
    x < row.len() && row[Column(x)].flags.contains(Flags::WRITTEN)
}

/// `BufferLine.getTrimmedLength` (L461): the last cell with content, plus its width.
fn trimmed_length(row: &Row<Cell>) -> usize {
    (0..row.len()).rev().find(|&x| has_content(row, x)).map_or(0, |x| x + width(row, x))
}

/// `BufferLine.setCell` (L198) with the null cell.
fn set_null(row: &mut Row<Cell>, x: usize) {
    if x < row.len() {
        row[Column(x)] = Cell::default();
    }
}

/// `BufferLine.replaceCells` (L311, `respectProtect` false) with the null cell: `[start, end)`,
/// and the other half of a wide char cut at either end.
fn replace_with_null(row: &mut Row<Cell>, start: usize, end: usize) {
    if start > 0 && width(row, start - 1) == 2 {
        set_null(row, start - 1);
    }
    if end < row.len() && end > 0 && width(row, end - 1) == 2 {
        set_null(row, end);
    }
    for x in start..min(end, row.len()) {
        set_null(row, x);
    }
}

/// `BufferLine.copyCellsFrom` (L479) between two rows of `lines` (or within one): `len` cells
/// from `src[src_col..]` to `dest[dest_col..]`, last cell first when `reverse`. A cell carries its
/// combining marks, attributes and link with it.
fn copy_cells(lines: &mut [Row<Cell>], dest: usize, src: usize, src_col: usize, dest_col: usize, len: usize, reverse: bool) {
    let one = |lines: &mut [Row<Cell>], k: usize| {
        // Past a row's end a `Uint32Array` reads `undefined`, stored as 0: no content, and width
        // 0 (the second half of a wide char, as xterm.js reads it), and it ignores writes.
        let cell = if src_col + k < lines[src].len() {
            lines[src][Column(src_col + k)].clone()
        } else {
            Cell { flags: Flags::WIDE_CHAR_SPACER, ..Cell::default() }
        };
        if dest_col + k < lines[dest].len() {
            lines[dest][Column(dest_col + k)] = cell;
        }
    };
    if reverse {
        (0..len).rev().for_each(|k| one(lines, k));
    } else {
        (0..len).for_each(|k| one(lines, k));
    }
    // "Move any combined data over as needed, FIXME: repeat for extended attrs": every entry at
    // or after `src_col` moves, also those past the cells copied, and each value is read as it is
    // then (the source may be the row just written to).
    let keys: Vec<usize> = lines[src].combined().iter().map(|e| e.0).filter(|&k| k >= src_col).collect();
    for key in keys {
        if let Some(chars) = lines[src].combined().iter().find(|e| e.0 == key).map(|e| e.1.clone()) {
            lines[dest].set_combined(key - src_col + dest_col, chars);
        }
    }
}

/// After a reflow, every cell with combining marks shows its row's combined string for its column,
/// as xterm.js draws it (`CellData.getChars` reads `_combined[x]`), whichever cell that came from.
fn apply_combined(lines: &mut [Row<Cell>]) {
    for row in lines {
        for i in 0..row.combined().len() {
            let (x, chars) = (row.combined()[i].0, row.combined()[i].1.clone());
            if x < row.len() && row[Column(x)].zerowidth().is_some_and(|z| !z.is_empty()) {
                let cell = &mut row[Column(x)];
                cell.c = chars[0];
                cell.set_zerowidth(&chars[1..]);
            }
        }
    }
}

// --- BufferReflow.ts -------------------------------------------------------------------------

/// `getWrappedLineTrimmedLength` (L210): the cells row `i` of a wrapped line holds. Every row but
/// the last is full, except one that ends in a null cell left by a wide char that went on to the
/// next row.
fn wrapped_line_trimmed_length(lines: &[Row<Cell>], i: usize, cols: usize) -> usize {
    if i + 1 == lines.len() {
        return trimmed_length(&lines[i]);
    }
    let ends_in_null = !has_content(&lines[i], cols - 1) && width(&lines[i], cols - 1) == 1;
    let following_line_starts_with_wide = width(&lines[i + 1], 0) == 2;
    if ends_in_null && following_line_starts_with_wide { cols - 1 } else { cols }
}

/// `reflowLargerGetLinesToRemove` (L25): joins every wrapped line (but the cursor's) into fewer,
/// wider rows, in place, and returns the rows left empty as `[index, count]` pairs.
fn reflow_larger_get_lines_to_remove(lines: &mut [Row<Cell>], old_cols: usize, new_cols: usize, cursor_y: usize) -> Vec<usize> {
    let mut to_remove = Vec::new();
    let mut y = 0;
    while y + 1 < lines.len() {
        // Check if this row is wrapped.
        let mut i = y + 1;
        if !lines[i].wrapped() {
            y += 1;
            continue;
        }
        // Check how many lines it's wrapped for.
        while i < lines.len() && lines[i].wrapped() {
            i += 1;
        }
        let n = i - y;
        // `reflowCursorLine` false: the line holding the cursor is left as it is.
        if cursor_y >= y && cursor_y < i {
            y += n;
            continue;
        }
        let run = &mut lines[y..i];

        // Copy buffer data to new locations.
        let mut dest_line = 0;
        let mut dest_col = wrapped_line_trimmed_length(run, dest_line, old_cols);
        let mut src_line = 1;
        let mut src_col = 0;
        while src_line < n {
            let src_trimmed_line_length = wrapped_line_trimmed_length(run, src_line, old_cols);
            let src_remaining_cells = src_trimmed_line_length - src_col;
            let dest_remaining_cells = new_cols - dest_col;
            let cells_to_copy = min(src_remaining_cells, dest_remaining_cells);

            copy_cells(run, dest_line, src_line, src_col, dest_col, cells_to_copy, false);

            dest_col += cells_to_copy;
            if dest_col == new_cols {
                dest_line += 1;
                dest_col = 0;
            }
            src_col += cells_to_copy;
            if src_col == src_trimmed_line_length {
                src_line += 1;
                src_col = 0;
            }

            // Make sure the last cell isn't wide, if it is copy it to the current dest.
            if dest_col == 0 && dest_line != 0 && width(&run[dest_line - 1], new_cols - 1) == 2 {
                copy_cells(run, dest_line, dest_line - 1, new_cols - 1, dest_col, 1, false);
                dest_col += 1;
                // Null out the end of the last row.
                set_null(&mut run[dest_line - 1], new_cols - 1);
            }
        }

        // Clear out remaining cells or fragments could remain.
        replace_with_null(&mut run[dest_line], dest_col, new_cols);

        // Work backwards and remove any rows at the end that only contain null cells.
        let mut count_to_remove = 0;
        for k in (1..n).rev() {
            if k > dest_line || trimmed_length(&run[k]) == 0 {
                count_to_remove += 1;
            } else {
                break;
            }
        }
        if count_to_remove > 0 {
            to_remove.push(y + n - count_to_remove);
            to_remove.push(count_to_remove);
        }
        y += n;
    }
    to_remove
}

/// `reflowLargerCreateNewLayout` (L118) and `reflowLargerApplyNewLayout` (L155): drops the rows
/// `to_remove` names, in one pass. Returns how many. Kaava P13: with the delete event of each run,
/// as `reflowLargerCreateNewLayout` fires them.
fn reflow_larger_apply_new_layout(lines: &mut Vec<Row<Cell>>, to_remove: &[usize], events: &mut Vec<LineEvent>) -> usize {
    let mut so_far = 0;
    for pair in to_remove.chunks(2) {
        events.push(LineEvent::Delete { index: pair[0] - so_far, amount: pair[1] });
        so_far += pair[1];
    }
    let old = mem::take(lines);
    let mut ranges = to_remove.chunks(2).map(|p| p[0]..p[0] + p[1]).peekable();
    let mut removed = 0;
    lines.reserve(old.len());
    for (i, row) in old.into_iter().enumerate() {
        while ranges.peek().is_some_and(|r| r.end <= i) {
            ranges.next();
        }
        if ranges.peek().is_some_and(|r| r.contains(&i)) {
            removed += 1;
        } else {
            lines.push(row);
        }
    }
    removed
}

/// `reflowSmallerGetNewLineLengths` (L177): the length of each row a wrapped line becomes at
/// `new_cols`: `new_cols`, or one less where a wide char would be cut, then what is left.
fn reflow_smaller_get_new_line_lengths(lines: &[Row<Cell>], old_cols: usize, new_cols: usize) -> Vec<usize> {
    let cells_needed: usize = (0..lines.len()).map(|i| wrapped_line_trimmed_length(lines, i, old_cols)).sum();
    let mut new_line_lengths = Vec::new();
    let mut src_col = 0;
    let mut src_line = 0;
    let mut cells_available = 0;
    while cells_available < cells_needed {
        if cells_needed - cells_available < new_cols {
            // Add the final line and exit the loop.
            new_line_lengths.push(cells_needed - cells_available);
            break;
        }
        src_col += new_cols;
        // (xterm.js would throw past the last row; it is never reached.)
        let old_trimmed_length = if src_line < lines.len() { wrapped_line_trimmed_length(lines, src_line, old_cols) } else { 0 };
        if src_col > old_trimmed_length {
            src_col -= old_trimmed_length;
            src_line += 1;
        }
        let ends_with_wide = lines.get(src_line).is_some_and(|row| width(row, src_col - 1) == 2);
        if ends_with_wide {
            src_col -= 1;
        }
        let line_length = if ends_with_wide { new_cols - 1 } else { new_cols };
        new_line_lengths.push(line_length);
        cells_available += line_length;
    }
    new_line_lengths
}

// --- Buffer.ts -------------------------------------------------------------------------------

/// The part of xterm.js's `Buffer` a resize reads and writes.
struct Buffer {
    lines: Vec<Row<Cell>>,
    /// `lines.maxLength`.
    max_length: usize,
    ybase: usize,
    y: usize,
    x: usize,
    saved_x: usize,
    saved_y: i64,
    /// Where `savedY` stops when lines are removed above it: the first line, unless older lines
    /// are held elsewhere (`XtermResize::history_above`).
    saved_floor: i64,
    /// Kaava P13: the list's events, in order.
    events: Vec<LineEvent>,
}

impl Buffer {
    /// `CircularList.push`: when the list is full, the oldest line goes (`ybase` is not adjusted
    /// for it: the callers in `resize` do not expect it).
    fn push(&mut self, row: Row<Cell>) {
        if self.lines.len() >= self.max_length {
            self.lines.remove(0);
            self.events.push(LineEvent::Trim(1));
        }
        self.lines.push(row);
    }

    /// `Buffer.resize` (L150).
    fn resize(&mut self, old_cols: usize, old_rows: usize, new_cols: usize, new_rows: usize, new_max_length: usize, reflow: bool) {
        // Increase max length if needed before adjustments to allow space to fill as required.
        if new_max_length > self.max_length {
            self.max_length = new_max_length;
        }

        // (`lines.length > 0`: a grid always has rows.)
        // Deal with columns increasing (reducing needs to happen after reflow).
        if old_cols < new_cols {
            for row in &mut self.lines {
                row.set_len(new_cols);
            }
        }

        // Resize rows in both directions as needed.
        let mut add_to_y = 0;
        if old_rows < new_rows {
            for _ in old_rows..new_rows {
                if self.lines.len() < new_rows + self.ybase {
                    if self.ybase > 0 && self.lines.len() <= self.ybase + self.y + add_to_y + 1 {
                        // There is room above the buffer and there are no empty elements below
                        // the line, scroll up.
                        self.ybase -= 1;
                        add_to_y += 1;
                    } else {
                        // Add a blank line if there is no buffer left at the top to scroll to, or
                        // if there are blank lines after the cursor.
                        self.push(Row::new(new_cols));
                    }
                }
            }
        } else {
            for _ in new_rows..old_rows {
                if self.lines.len() > new_rows + self.ybase {
                    if self.lines.len() > self.ybase + self.y + 1 {
                        // The line is a blank line below the cursor, remove it.
                        self.lines.pop();
                    } else {
                        // The line is the cursor, scroll down.
                        self.ybase += 1;
                    }
                }
            }
        }

        // Reduce max length if needed after adjustments, this is done after as it would otherwise
        // cut data from the bottom of the buffer.
        if new_max_length < self.max_length {
            // Trim from the top of the buffer and adjust ybase and ydisp.
            let amount_to_trim = self.lines.len().saturating_sub(new_max_length);
            if amount_to_trim > 0 {
                self.lines.drain(..amount_to_trim);
                self.events.push(LineEvent::Trim(amount_to_trim));
                self.ybase = self.ybase.saturating_sub(amount_to_trim);
                self.saved_y = max(self.saved_y - amount_to_trim as i64, self.saved_floor);
            }
            self.max_length = new_max_length;
        }

        // Make sure that the cursor stays on screen.
        self.x = min(self.x, new_cols - 1);
        self.y = min(self.y, new_rows - 1) + add_to_y;
        self.saved_x = min(self.saved_x, new_cols - 1);

        if reflow {
            self.reflow(old_cols, new_cols, new_rows);
            // Trim the end of the line off if cols shrunk.
            if old_cols > new_cols {
                for row in &mut self.lines {
                    row.set_len(new_cols);
                }
            }
        }
    }

    /// `Buffer._reflow` (L304).
    fn reflow(&mut self, old_cols: usize, new_cols: usize, new_rows: usize) {
        if old_cols == new_cols {
            return;
        }
        if new_cols > old_cols {
            self.reflow_larger(old_cols, new_cols, new_rows);
        } else {
            self.reflow_smaller(old_cols, new_cols, new_rows);
        }
        apply_combined(&mut self.lines);
    }

    /// `Buffer._reflowLarger` (L317).
    fn reflow_larger(&mut self, old_cols: usize, new_cols: usize, new_rows: usize) {
        let to_remove = reflow_larger_get_lines_to_remove(&mut self.lines, old_cols, new_cols, self.ybase + self.y);
        if !to_remove.is_empty() {
            let count_removed = reflow_larger_apply_new_layout(&mut self.lines, &to_remove, &mut self.events);
            self.reflow_larger_adjust_viewport(new_cols, new_rows, count_removed);
        }
    }

    /// `Buffer._reflowLargerAdjustViewport` (L327).
    fn reflow_larger_adjust_viewport(&mut self, new_cols: usize, new_rows: usize, count_removed: usize) {
        // Adjust viewport based on number of items removed.
        for _ in 0..count_removed {
            if self.ybase == 0 {
                if self.y > 0 {
                    self.y -= 1;
                }
                if self.lines.len() < new_rows {
                    // Add an extra row at the bottom of the viewport.
                    self.push(Row::new(new_cols));
                }
            } else {
                self.ybase -= 1;
            }
        }
        self.saved_y = max(self.saved_y - count_removed as i64, self.saved_floor);
    }

    /// `Buffer._reflowSmaller` (L350).
    fn reflow_smaller(&mut self, old_cols: usize, new_cols: usize, new_rows: usize) {
        // Gather all rows that need to be inserted into the buffer here so that they can be
        // batched up and only committed once.
        let mut to_insert: Vec<(usize, Vec<Row<Cell>>)> = Vec::new();
        let mut count_to_insert = 0;
        // `lines.length`. `CircularList.pop` only shortens the list: a popped line stays in its
        // slot, and `lines.get(y)` still returns it, so lines popped below (by an adjustment of
        // the viewport) are still walked over, reflowed, and their new rows inserted. `self.lines`
        // is the slots here, `length` the list.
        let mut length = self.lines.len();
        // Go backwards as many lines may be trimmed and this will avoid considering them.
        let mut y = length as isize - 1;
        while y >= 0 {
            // Check whether this line is a problem (`!nextLine`: a slot never filled).
            let mut start = y as usize;
            let Some(next_line) = self.lines.get(start) else {
                y -= 1;
                continue;
            };
            if !next_line.wrapped() && trimmed_length(next_line) <= new_cols {
                y -= 1;
                continue;
            }

            // Gather wrapped lines and adjust y to be the starting line.
            let end = start;
            while self.lines[start].wrapped() && start > 0 {
                start -= 1;
            }
            y = start as isize;
            let n = end - start + 1;

            // `reflowCursorLine` false: if these lines contain the cursor don't touch them, the
            // program will handle fixing up wrapped lines with the cursor.
            let absolute_y = self.ybase + self.y;
            if absolute_y >= start && absolute_y < start + n {
                y -= 1;
                continue;
            }

            let last_line_length = trimmed_length(&self.lines[end]);
            let dest_line_lengths = reflow_smaller_get_new_line_lengths(&self.lines[start..=end], old_cols, new_cols);
            let lines_to_add = dest_line_lengths.len() as isize - n as isize;
            let trimmed_lines = if self.ybase == 0 && self.y != length - 1 {
                // If the top section of the buffer is not yet filled.
                max(0, self.y as isize - self.max_length as isize + lines_to_add)
            } else {
                max(0, length as isize - self.max_length as isize + lines_to_add)
            };

            // Add the new lines (`getBlankLine(DEFAULT_ATTR_DATA, true)`: wrapped, `newCols` wide).
            let mut wrapped_lines: Vec<Row<Cell>> = self.lines[start..=end].iter_mut().map(mem::take).collect();
            for _ in 0..max(lines_to_add, 0) {
                let mut row = Row::new(new_cols);
                row.set_wrapped(true);
                wrapped_lines.push(row);
            }

            // Copy buffer data to new locations, this needs to happen backwards to do in-place.
            let mut dest_line_index = dest_line_lengths.len() as isize - 1;
            let dest_length = |i: isize| if i >= 0 { dest_line_lengths.get(i as usize).copied() } else { None };
            let mut dest_col = dest_length(dest_line_index);
            if dest_col == Some(0) {
                dest_line_index -= 1;
                dest_col = dest_length(dest_line_index);
            }
            let mut src_line_index = wrapped_lines.len() as isize - lines_to_add - 1;
            let mut src_col = last_line_length;
            while src_line_index >= 0 {
                // Sanity check that the line exists (xterm.js: "this has been known to fail for an
                // unknown reason"); `destCol` is undefined exactly when it does not.
                let Some(dc) = dest_col.filter(|_| (dest_line_index as usize) < wrapped_lines.len()) else {
                    break;
                };
                let cells_to_copy = min(src_col, dc);
                let (dest, src) = (dest_line_index as usize, src_line_index as usize);
                copy_cells(&mut wrapped_lines, dest, src, src_col - cells_to_copy, dc - cells_to_copy, cells_to_copy, true);
                dest_col = Some(dc - cells_to_copy);
                if dest_col == Some(0) {
                    dest_line_index -= 1;
                    dest_col = dest_length(dest_line_index);
                }
                src_col -= cells_to_copy;
                if src_col == 0 {
                    src_line_index -= 1;
                    let wrapped_lines_index = max(src_line_index, 0) as usize;
                    src_col = wrapped_line_trimmed_length(&wrapped_lines, wrapped_lines_index, old_cols);
                }
            }

            // Null out the end of the line ends if a wide character wrapped to the following line.
            for (i, row) in wrapped_lines.iter_mut().enumerate() {
                if let Some(&len) = dest_line_lengths.get(i).filter(|&&len| len < new_cols) {
                    set_null(row, len);
                }
            }

            let new_lines = wrapped_lines.split_off(n);
            for (k, row) in wrapped_lines.into_iter().enumerate() {
                self.lines[start + k] = row;
            }
            if !new_lines.is_empty() {
                // `countToInsert` here gets the actual index, taking into account other inserted
                // items. Using this we can iterate through the list forwards.
                count_to_insert += new_lines.len();
                to_insert.push((start + n + count_to_insert - new_lines.len(), new_lines));
            }

            // Adjust viewport as needed.
            let mut viewport_adjustments = lines_to_add - trimmed_lines;
            while viewport_adjustments > 0 {
                viewport_adjustments -= 1;
                if self.ybase == 0 {
                    if self.y < new_rows - 1 {
                        self.y += 1;
                        length -= 1;
                    } else {
                        self.ybase += 1;
                    }
                } else if self.ybase < min(self.max_length, length + count_to_insert).saturating_sub(new_rows) {
                    // Ensure ybase does not exceed its maximum value.
                    self.ybase += 1;
                }
            }
            self.saved_y = min(self.saved_y + lines_to_add as i64, (self.ybase + new_rows) as i64 - 1);
            y -= 1;
        }

        // Rearrange lines in the buffer if there are any insertions, this is done at the end rather
        // than earlier so that it's a single O(n) pass through the buffer.
        self.lines.truncate(length);
        if !to_insert.is_empty() {
            let mut original_lines: Vec<Option<Row<Cell>>> = mem::take(&mut self.lines).into_iter().map(Some).collect();
            let original_lines_length = original_lines.len();
            let new_length = min(self.max_length, original_lines_length + count_to_insert);
            let mut lines: Vec<Option<Row<Cell>>> = (0..new_length).map(|_| None).collect();
            let mut original_line_index = original_lines_length as isize - 1;
            let mut next = 0;
            let mut count_inserted_so_far = 0;
            let mut i = min(self.max_length as isize - 1, (original_lines_length + count_to_insert) as isize - 1);
            // Kaava P13: `insertEvents`, fired after the pass in reverse order.
            let mut inserts = Vec::new();
            while i >= 0 {
                if next < to_insert.len() && to_insert[next].0 as isize > original_line_index + count_inserted_so_far as isize {
                    // Insert extra lines here, adjusting i as needed.
                    let inserted = mem::take(&mut to_insert[next].1);
                    inserts.push(((original_line_index + 1) as usize, inserted.len()));
                    count_inserted_so_far += inserted.len();
                    for row in inserted.into_iter().rev() {
                        if i >= 0 {
                            lines[i as usize] = Some(row);
                        }
                        i -= 1;
                    }
                    i += 1;
                    next += 1;
                } else {
                    lines[i as usize] = original_lines[original_line_index as usize].take();
                    original_line_index -= 1;
                }
                i -= 1;
            }
            self.lines = lines.into_iter().map(|row| row.unwrap_or_else(|| Row::new(new_cols))).collect();
            // "Update markers".
            let mut emitted = 0;
            for &(index, amount) in inserts.iter().rev() {
                self.events.push(LineEvent::Insert { index: index + emitted, amount });
                emitted += amount;
            }
            let trim = (original_lines_length + count_to_insert).saturating_sub(self.max_length);
            if trim > 0 {
                self.events.push(LineEvent::Trim(trim));
            }
        }
    }
}

impl Grid<Cell> {
    /// xterm.js 6.0.0's `Buffer.resize` (main or alternate buffer, as `r.main` says) for this
    /// grid, its cursor and its saved cursor. The cursor's pending wrap is cleared, as xterm.js
    /// clamps `x` to the last column; the display offset goes to the bottom. Kaava P13: returns
    /// the events xterm.js's list fired, indexed from the grid's oldest row before the resize.
    pub fn xterm_resize(&mut self, r: &XtermResize) -> Vec<LineEvent> {
        let (old_cols, old_rows) = (self.columns, self.lines);
        let (new_cols, new_rows) = (r.columns, r.lines);
        let ybase = self.history_size();
        let mut lines = self.raw.take_all();
        lines.reverse();
        let max_length = |rows: usize| if r.main { rows + r.scrollback } else { rows };
        let mut b = Buffer {
            lines,
            max_length: r.max_length,
            ybase,
            y: self.cursor.point.line.0 as usize,
            x: self.cursor.point.column.0 + usize::from(self.cursor.input_needs_wrap),
            saved_x: self.saved_cursor.point.column.0 + usize::from(self.saved_cursor.input_needs_wrap),
            saved_y: ybase as i64 + self.saved_cursor.point.line.0 as i64,
            saved_floor: if r.history_above { i64::MIN } else { 0 },
            events: Vec::new(),
        };
        b.resize(old_cols, old_rows, new_cols, new_rows, max_length(new_rows), r.main);

        // xterm.js keeps `lines.length == ybase + rows`, except in one case: an alternate buffer
        // with history that grows past its `maxLength` (`push` dropped lines that `ybase` still
        // counts). A grid cannot hold that: the screen is then its last rows (and if lines were
        // ever missing below, blank ones).
        if b.lines.len() < b.ybase + new_rows {
            b.ybase = b.lines.len().saturating_sub(new_rows);
        }
        b.lines.resize_with(b.ybase + new_rows, || Row::new(new_cols));
        let mut rows = b.lines;
        rows.reverse();
        self.raw.replace_rows(rows, new_rows);
        self.lines = new_rows;
        self.columns = new_cols;
        self.display_offset = 0;
        self.max_scroll_limit = if r.main { max(self.max_scroll_limit, b.ybase) } else { b.max_length - new_rows };
        self.cursor.point = Point::new(Line(b.y as i32), Column(b.x));
        self.cursor.input_needs_wrap = false;
        self.saved_cursor.point = Point::new(Line((b.saved_y - b.ybase as i64) as i32), Column(b.saved_x));
        self.saved_cursor.input_needs_wrap = false;
        b.events
    }

    /// xterm.js's alternate buffer while the main one is active: it holds no lines (it is cleared
    /// when left, `BufferSet.activateNormalBuffer`), so a resize changes nothing in it but its
    /// size. Here: blank rows of the new size; the saved cursor is kept, unclamped, as xterm.js
    /// keeps `savedX` / `savedY`.
    pub fn xterm_resize_empty(&mut self, columns: usize, lines: usize) {
        let saved = self.saved_cursor.clone();
        let max_scroll_limit = self.max_scroll_limit;
        *self = Grid::new(lines, columns, max_scroll_limit);
        self.saved_cursor = saved;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(text: &str, cols: usize, wrapped: bool) -> Row<Cell> {
        let mut r: Row<Cell> = Row::new(cols);
        for (x, c) in text.chars().enumerate() {
            r[Column(x)].c = c;
            r[Column(x)].flags = Flags::WRITTEN;
        }
        r.set_wrapped(wrapped);
        r
    }

    #[test]
    fn trimmed_length_counts_written_cells_only() {
        let mut r = row("ab  ", 6, false);
        assert_eq!(trimmed_length(&r), 4, "written spaces count");
        r[Column(5)].bg = crate::vte::ansi::Color::Indexed(4);
        assert_eq!(trimmed_length(&r), 4, "a background-only cell does not");
    }
}
