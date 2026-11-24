//! Defines the Row type which makes up lines in the grid.

use std::cmp::{max, min};
use std::ops::{Index, IndexMut, Range, RangeFrom, RangeFull, RangeTo, RangeToInclusive};
use std::{ptr, slice};

#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

use crate::grid::GridCell;
use crate::index::Column;
use crate::term::cell::ResetDiscriminant;

/// A row in the grid.
#[derive(Default, Clone, Debug)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct Row<T> {
    inner: Vec<T>,

    /// Maximum number of occupied entries.
    ///
    /// This is the upper bound on the number of elements in the row, which have been modified
    /// since the last reset. All cells after this point are guaranteed to be equal.
    pub(crate) occ: usize,

    /// Kaava P7: xterm.js's `isWrapped`: this row continues the one above it (a soft wrap). It
    /// belongs to the row and moves with it, as xterm.js's flag does; alacritty's own `WRAPLINE`
    /// marks the row above instead, and no longer follows when a scroll region moves rows apart.
    #[cfg_attr(feature = "serde", serde(default))]
    wrapped: bool,

    /// Kaava P7: xterm.js's `BufferLine._combined`: column -> the combined string (base char and
    /// marks) of a cell with combining marks. As in xterm.js, an entry outlives its cell (only a
    /// blank row or a shorter row drops entries), and a reflow copies entries by xterm.js's rule,
    /// which can give a cell another cell's string (`grid::xterm_reflow`).
    #[cfg_attr(feature = "serde", serde(skip))]
    combined: Option<Box<Vec<(usize, Vec<char>)>>>,
}

impl<T: PartialEq> PartialEq for Row<T> {
    fn eq(&self, other: &Self) -> bool {
        self.inner == other.inner
    }
}

impl<T: Default> Row<T> {
    /// Create a new terminal row.
    ///
    /// Ideally the `template` should be `Copy` in all performance sensitive scenarios.
    pub fn new(columns: usize) -> Row<T> {
        debug_assert!(columns >= 1);

        let mut inner: Vec<T> = Vec::with_capacity(columns);

        // This is a slightly optimized version of `std::vec::Vec::resize`.
        unsafe {
            let mut ptr = inner.as_mut_ptr();

            for _ in 1..columns {
                ptr::write(ptr, T::default());
                ptr = ptr.offset(1);
            }
            ptr::write(ptr, T::default());

            inner.set_len(columns);
        }

        Row { inner, occ: 0, wrapped: false, combined: None }
    }

    /// Increase the number of columns in the row.
    #[inline]
    pub fn grow(&mut self, columns: usize) {
        if self.inner.len() >= columns {
            return;
        }

        self.inner.resize_with(columns, T::default);
    }

    /// Reduce the number of columns in the row.
    ///
    /// This will return all non-empty cells that were removed.
    pub fn shrink(&mut self, columns: usize) -> Option<Vec<T>>
    where
        T: GridCell,
    {
        if self.inner.len() <= columns {
            return None;
        }

        // Split off cells for a new row.
        let mut new_row = self.inner.split_off(columns);
        let index = new_row.iter().rposition(|c| !c.is_empty()).map_or(0, |i| i + 1);
        new_row.truncate(index);

        self.occ = min(self.occ, columns);

        if new_row.is_empty() { None } else { Some(new_row) }
    }

    /// Reset all cells in the row to the `template` cell.
    #[inline]
    pub fn reset<D>(&mut self, template: &T)
    where
        T: ResetDiscriminant<D> + GridCell,
        D: PartialEq,
    {
        debug_assert!(!self.inner.is_empty());

        // Mark all cells as dirty if template cell changed.
        let len = self.inner.len();
        if self.inner[len - 1].discriminant() != template.discriminant() {
            self.occ = len;
        }

        // Reset every dirty cell in the row.
        for item in &mut self.inner[0..self.occ] {
            item.reset(template);
        }

        self.occ = 0;
        // Kaava P7: a blank row continues nothing (xterm.js's blank lines are not wrapped), and
        // holds no combined strings.
        self.wrapped = false;
        self.combined = None;
    }

    /// Kaava P7: xterm.js's `BufferLine.resize` for the cells: `columns` cells, cut off or
    /// extended with default ones.
    pub fn set_len(&mut self, columns: usize) {
        if self.inner.len() > columns {
            self.inner.truncate(columns);
            self.occ = min(self.occ, columns);
            // "Remove any cut off combined data."
            if let Some(entries) = self.combined.as_mut() {
                entries.retain(|e| e.0 < columns);
            }
        } else if self.inner.len() < columns {
            // The cells past `occ` must stay all equal (`Row::reset` relies on it): the old ones
            // are counted as occupied, as the new ones may differ from them.
            self.occ = self.inner.len();
            self.inner.resize_with(columns, T::default);
        }
    }
}

#[allow(clippy::len_without_is_empty)]
impl<T> Row<T> {
    #[inline]
    pub fn from_vec(vec: Vec<T>, occ: usize) -> Row<T> {
        Row { inner: vec, occ, wrapped: false, combined: None }
    }

    /// Kaava P24: cells `[start, end)` set to `fill`, past the row's end none. The cells from
    /// `occ` on equal the row's last cell (P10), so when that one is `fill` they are left as they
    /// are and `occ` stays: an erase to the end of a short line writes only up to its last used
    /// cell, and the row's next reset has as few to clear.
    pub fn fill_range(&mut self, start: usize, end: usize, fill: &T)
    where
        T: Clone + PartialEq,
    {
        let len = self.inner.len();
        let end = min(end, len);
        let stop = if self.occ < len && self.inner[len - 1] == *fill { min(end, self.occ) } else { end };
        if start < stop {
            for cell in &mut self.inner[start..stop] {
                *cell = fill.clone();
            }
            self.occ = max(self.occ, stop);
        }
    }

    /// Kaava P10: [`Row::occ`]'s bound, read-only: every cell at or past it equals the row's last
    /// cell (a reader may stop there, as `Row::reset` does).
    #[inline]
    pub fn occ(&self) -> usize {
        self.occ
    }

    /// Kaava P7: whether this row continues the one above it (xterm.js's `isWrapped`).
    #[inline]
    pub fn wrapped(&self) -> bool {
        self.wrapped
    }

    /// Kaava P7: sets [`Row::wrapped`].
    #[inline]
    pub fn set_wrapped(&mut self, wrapped: bool) {
        self.wrapped = wrapped;
    }

    /// Kaava P7: the combined-string entries (xterm.js's `_combined`), by column.
    #[inline]
    pub fn combined(&self) -> &[(usize, Vec<char>)] {
        self.combined.as_deref().map_or(&[], Vec::as_slice)
    }

    /// Kaava P19: appends `last` to the combined string of column `x` when that string is the
    /// cell's string less it: `len - 1` chars long, starting with `base` and ending with `prev`
    /// (the cell's own mark before `last`, or `base`). That is xterm.js's `addCodepointToCell`
    /// on a combined cell, in amortized O(1); rebuilding the string for every mark made a run of
    /// marks on one cell quadratic. Returns false, changing nothing, when the string is another.
    pub fn push_combined(&mut self, x: usize, base: char, len: usize, prev: char, last: char) -> bool {
        let Some(entries) = self.combined.as_mut() else { return false };
        let Ok(at) = entries.binary_search_by_key(&x, |e| e.0) else { return false };
        let entry = &mut entries[at].1;
        if len >= 2 && entry.len() == len - 1 && entry.first() == Some(&base) && entry.last() == Some(&prev) {
            entry.push(last);
            return true;
        }
        false
    }

    /// Kaava P25: drops every combined-string entry (`BufferLine.fill`'s `_combined = {}`).
    pub fn clear_combined(&mut self) {
        self.combined = None;
    }

    /// Kaava P7: sets the combined-string entry of column `x`.
    pub fn set_combined(&mut self, x: usize, chars: Vec<char>) {
        let entries = self.combined.get_or_insert_with(Default::default);
        match entries.binary_search_by_key(&x, |e| e.0) {
            Ok(at) => entries[at].1 = chars,
            Err(at) => entries.insert(at, (x, chars)),
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.inner.len()
    }

    #[inline]
    pub fn last(&self) -> Option<&T> {
        self.inner.last()
    }

    #[inline]
    pub fn last_mut(&mut self) -> Option<&mut T> {
        self.occ = self.inner.len();
        self.inner.last_mut()
    }

    #[inline]
    pub fn append(&mut self, vec: &mut Vec<T>)
    where
        T: GridCell,
    {
        self.occ += vec.len();
        self.inner.append(vec);
    }

    #[inline]
    pub fn append_front(&mut self, mut vec: Vec<T>) {
        self.occ += vec.len();

        vec.append(&mut self.inner);
        self.inner = vec;
    }

    /// Check if all cells in the row are empty.
    #[inline]
    pub fn is_clear(&self) -> bool
    where
        T: GridCell,
    {
        self.inner.iter().all(GridCell::is_empty)
    }

    #[inline]
    pub fn front_split_off(&mut self, at: usize) -> Vec<T> {
        self.occ = self.occ.saturating_sub(at);

        let mut split = self.inner.split_off(at);
        std::mem::swap(&mut split, &mut self.inner);
        split
    }
}

impl<'a, T> IntoIterator for &'a Row<T> {
    type IntoIter = slice::Iter<'a, T>;
    type Item = &'a T;

    #[inline]
    fn into_iter(self) -> slice::Iter<'a, T> {
        self.inner.iter()
    }
}

impl<'a, T> IntoIterator for &'a mut Row<T> {
    type IntoIter = slice::IterMut<'a, T>;
    type Item = &'a mut T;

    #[inline]
    fn into_iter(self) -> slice::IterMut<'a, T> {
        self.occ = self.len();
        self.inner.iter_mut()
    }
}

impl<T> Index<Column> for Row<T> {
    type Output = T;

    #[inline]
    fn index(&self, index: Column) -> &T {
        &self.inner[index.0]
    }
}

impl<T> IndexMut<Column> for Row<T> {
    #[inline]
    fn index_mut(&mut self, index: Column) -> &mut T {
        self.occ = max(self.occ, *index + 1);
        &mut self.inner[index.0]
    }
}

impl<T> Index<Range<Column>> for Row<T> {
    type Output = [T];

    #[inline]
    fn index(&self, index: Range<Column>) -> &[T] {
        &self.inner[(index.start.0)..(index.end.0)]
    }
}

impl<T> IndexMut<Range<Column>> for Row<T> {
    #[inline]
    fn index_mut(&mut self, index: Range<Column>) -> &mut [T] {
        self.occ = max(self.occ, *index.end);
        &mut self.inner[(index.start.0)..(index.end.0)]
    }
}

impl<T> Index<RangeTo<Column>> for Row<T> {
    type Output = [T];

    #[inline]
    fn index(&self, index: RangeTo<Column>) -> &[T] {
        &self.inner[..(index.end.0)]
    }
}

impl<T> IndexMut<RangeTo<Column>> for Row<T> {
    #[inline]
    fn index_mut(&mut self, index: RangeTo<Column>) -> &mut [T] {
        self.occ = max(self.occ, *index.end);
        &mut self.inner[..(index.end.0)]
    }
}

impl<T> Index<RangeFrom<Column>> for Row<T> {
    type Output = [T];

    #[inline]
    fn index(&self, index: RangeFrom<Column>) -> &[T] {
        &self.inner[(index.start.0)..]
    }
}

impl<T> IndexMut<RangeFrom<Column>> for Row<T> {
    #[inline]
    fn index_mut(&mut self, index: RangeFrom<Column>) -> &mut [T] {
        self.occ = self.len();
        &mut self.inner[(index.start.0)..]
    }
}

impl<T> Index<RangeFull> for Row<T> {
    type Output = [T];

    #[inline]
    fn index(&self, _: RangeFull) -> &[T] {
        &self.inner[..]
    }
}

impl<T> IndexMut<RangeFull> for Row<T> {
    #[inline]
    fn index_mut(&mut self, _: RangeFull) -> &mut [T] {
        self.occ = self.len();
        &mut self.inner[..]
    }
}

impl<T> Index<RangeToInclusive<Column>> for Row<T> {
    type Output = [T];

    #[inline]
    fn index(&self, index: RangeToInclusive<Column>) -> &[T] {
        &self.inner[..=(index.end.0)]
    }
}

impl<T> IndexMut<RangeToInclusive<Column>> for Row<T> {
    #[inline]
    fn index_mut(&mut self, index: RangeToInclusive<Column>) -> &mut [T] {
        self.occ = max(self.occ, *index.end + 1);
        &mut self.inner[..=(index.end.0)]
    }
}
