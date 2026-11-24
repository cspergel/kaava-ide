//! Plain lines held back from the engine's terminal (`Engine::feed_deferred`), so that a flood
//! of them costs a scan instead of a parse, a scroll and a cold line each.
//!
//! A *plain line* is output that only prints on the cursor's row and then ends with CR LF:
//! printable ASCII, UTF-8 characters from U+00A0 on (but U+FEFF, which the parser drops), SGRs
//! (`ESC [` digits, `;` and `:`, `m`) and CRs, then CR LF. Its CR-separated runs fit on the row:
//! printable ASCII counts one cell and any other character two (at least what it takes), at most
//! the terminal's columns, so nothing wraps. From the first column on the main screen with the
//! whole screen as the scroll region, such a line changes the pen (its SGRs), prints on one row,
//! and leaves the cursor in the first column of the next row (a scroll at the bottom); nothing
//! else. The lines held are the newest output: what the terminal has parsed is everything before
//! them.
//!
//! Lines held beyond [`Engine::keep_lines`](super::Engine) are dropped unparsed: that many plain
//! lines after them scroll every row they would have printed out of the screen, the hot history
//! and the cold history's 10 000 lines, so no snapshot, and nothing parsed later, could see those
//! rows. What else they do is applied without them: their SGRs from the last one that starts
//! with a reset are parsed, and `Term::skip_plain_lines` (P27) moves the cursor and counts their
//! line feeds. The rows already in the engine when the lines started to be held go the same way.
//! The rest is parsed when anything reads the engine (`Engine::settle`), in the pieces it came
//! in: a feed's end inside a line ends xterm.js's print run, as it did.
use std::collections::VecDeque;

/// A mark (a unit's end) is kept every this many units: lines are dropped up to a mark.
const MARK_EVERY: u64 = 64;
/// An SGR longer than this, or with more separators, is not plain (vte reads at most 32
/// parameters; a reset that started one it ignored would not reset).
const SGR_MAX: u8 = 48;
const SGR_SEPS_MAX: u8 = 15;
/// A buffer up to this size is kept once nothing is held.
const BUFFER_KEPT: usize = 64 * 1024;

/// Where the scan is inside the line it has not seen the end of.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
enum At {
    /// At a line's start (after CR LF, or before anything).
    #[default]
    Start,
    /// In the line, after a printable character or an SGR.
    Text,
    /// After a CR.
    Cr,
    /// After an ESC (at `esc`).
    Esc,
    /// In an SGR: its length, separators, and whether its first parameter is still being read
    /// (all zeros so far: `None`) or was a reset (`Some(true)`) or not.
    Csi { len: u8, seps: u8, reset: Option<bool> },
    /// In a UTF-8 character: the bytes read, of `need`.
    Utf8 { have: u8, need: u8 },
}

/// The plain lines held, and the line not finished yet.
#[derive(Default)]
pub(super) struct Pending {
    /// The bytes held, oldest first.
    pub(super) bytes: VecDeque<u8>,
    /// The offset of `bytes[0]` in the bytes held since the queue started.
    front: u64,
    /// Units (plain lines) completed since the queue started, and of those, the ones gone from
    /// the front (dropped, or parsed for room).
    units: u64,
    front_units: u64,
    /// Every [`MARK_EVERY`]th unit's end: (units up to it, its offset).
    marks: VecDeque<(u64, u64)>,
    /// The offsets of the SGRs that start with a reset (their ESC).
    resets: VecDeque<u64>,
    /// The offset of the last SGR held (its ESC), if any.
    last_sgr: Option<u64>,
    /// The offsets where a feed ended inside a line: the terminal ends a print run there.
    cuts: VecDeque<u64>,
    /// The scan of the line not finished yet.
    at: At,
    /// The cells the run since the line's start, or its last CR, takes at most.
    cells: usize,
    /// The ESC of the SGR being scanned, and the UTF-8 character being read.
    esc: u64,
    utf8: [u8; 4],
    /// The rows the engine held when the lines started to be held are still there (not yet
    /// dropped as lines that the held ones scroll out).
    pub(super) old_rows: bool,
}

impl Pending {
    /// Nothing held.
    pub(super) fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    /// Bytes held.
    pub(super) fn len(&self) -> usize {
        self.bytes.len()
    }

    /// Complete lines held.
    pub(super) fn lines(&self) -> usize {
        (self.units - self.front_units) as usize
    }

    /// Starts holding, the engine's rows being there.
    pub(super) fn start(&mut self) {
        debug_assert!(self.is_empty());
        *self = Self { bytes: std::mem::take(&mut self.bytes), old_rows: true, ..Self::default() };
        self.bytes.clear();
    }

    /// Appends `bytes` if all of it continues plain lines on a row of `cols` columns; else holds
    /// nothing more and returns where the first byte that is no plain line's is (the caller then
    /// parses what is held, and `bytes`).
    pub(super) fn push(&mut self, bytes: &[u8], cols: usize) -> Result<(), usize> {
        let base = self.front + self.bytes.len() as u64;
        if self.at != At::Start && !self.bytes.is_empty() {
            // The previous feed ended inside a line.
            self.cuts.push_back(base);
        }
        let (mut at, mut cells) = (self.at, self.cells);
        let mut i = 0;
        let n = bytes.len();
        while i < n {
            let b = bytes[i];
            match at {
                At::Start | At::Text => {
                    if (0x20..0x7f).contains(&b) {
                        // A run of printable ASCII, the common case.
                        let run = bytes[i..].iter().position(|b| !(0x20..0x7f).contains(b)).unwrap_or(n - i);
                        cells += run;
                        if cells > cols {
                            return Err(i);
                        }
                        i += run;
                        at = At::Text;
                        continue;
                    }
                    match b {
                        b'\r' => {
                            at = At::Cr;
                            cells = 0;
                        }
                        0x1b => {
                            at = At::Esc;
                            self.esc = base + i as u64;
                        }
                        0xc2..=0xdf => {
                            self.utf8[0] = b;
                            at = At::Utf8 { have: 1, need: 2 };
                        }
                        0xe0..=0xef => {
                            self.utf8[0] = b;
                            at = At::Utf8 { have: 1, need: 3 };
                        }
                        0xf0..=0xf4 => {
                            self.utf8[0] = b;
                            at = At::Utf8 { have: 1, need: 4 };
                        }
                        _ => return Err(i),
                    }
                }
                At::Cr => match b {
                    b'\n' => {
                        at = At::Start;
                        self.units += 1;
                        if self.units.is_multiple_of(MARK_EVERY) {
                            self.marks.push_back((self.units, base + i as u64 + 1));
                        }
                    }
                    b'\r' => {}
                    _ => {
                        // The line goes on from the first column: as in it.
                        at = At::Text;
                        continue;
                    }
                },
                At::Esc => {
                    if b != b'[' {
                        return Err(i);
                    }
                    at = At::Csi { len: 2, seps: 0, reset: None };
                }
                At::Csi { len, seps, reset } => {
                    if len >= SGR_MAX {
                        return Err(i);
                    }
                    at = match b {
                        b'0' => At::Csi { len: len + 1, seps, reset },
                        b'1'..=b'9' => At::Csi { len: len + 1, seps, reset: Some(reset.unwrap_or(false)) },
                        b';' | b':' => {
                            if seps >= SGR_SEPS_MAX {
                                return Err(i);
                            }
                            // A first parameter with subparameters is not taken for a reset.
                            At::Csi { len: len + 1, seps: seps + 1, reset: Some(reset.unwrap_or(b == b';')) }
                        }
                        b'm' => {
                            if reset.unwrap_or(true) {
                                self.resets.push_back(self.esc);
                            }
                            self.last_sgr = Some(self.esc);
                            At::Text
                        }
                        _ => return Err(i),
                    };
                }
                At::Utf8 { have, need } => {
                    if b & 0xc0 != 0x80 {
                        return Err(i);
                    }
                    self.utf8[have as usize] = b;
                    if have + 1 < need {
                        at = At::Utf8 { have: have + 1, need };
                    } else {
                        let Ok(s) = std::str::from_utf8(&self.utf8[..need as usize]) else { return Err(i) };
                        let c = s.chars().next().expect("a char");
                        // C1 controls are controls (vte P9); U+FEFF is dropped (P18).
                        if c < '\u{a0}' || c == '\u{feff}' {
                            return Err(i);
                        }
                        cells += 2;
                        if cells > cols {
                            return Err(i);
                        }
                        at = At::Text;
                    }
                }
            }
            i += 1;
        }
        self.at = at;
        self.cells = cells;
        // Grown by a quarter at a time: the held bytes take the room of history (`forget_lines`),
        // so their buffer should not be twice their size.
        let need = self.bytes.len() + bytes.len();
        if need > self.bytes.capacity() {
            self.bytes.reserve_exact((need - self.bytes.len()).max(self.bytes.len() / 4));
        }
        self.bytes.extend(bytes);
        Ok(())
    }

    /// The mark to drop up to so that at least `keep` complete lines stay: (lines, offset).
    pub(super) fn mark_keeping(&self, keep: usize) -> Option<(usize, u64)> {
        let last = self.units.checked_sub(keep as u64)?;
        let i = self.marks.partition_point(|&(u, _)| u <= last);
        let (u, end) = *self.marks.get(i.checked_sub(1)?)?;
        (u > self.front_units).then_some(((u - self.front_units) as usize, end))
    }

    /// The mark to parse up to so that at most `max` bytes stay held: (lines, offset).
    pub(super) fn mark_within(&self, max: usize) -> Option<(usize, u64)> {
        let end = self.front + self.bytes.len() as u64;
        let i = self.marks.partition_point(|&(_, at)| end - at > max as u64);
        let (u, at) = *self.marks.get(i)?;
        (u > self.front_units).then_some(((u - self.front_units) as usize, at))
    }

    /// The SGRs of the lines up to offset `end` that the pen after them depends on: from the
    /// last one that starts with a reset (all of them if none does), appended to `out`.
    pub(super) fn pen_sgrs(&self, end: u64, out: &mut Vec<u8>) {
        if !self.last_sgr.is_some_and(|at| at >= self.front) {
            return;
        }
        let i = self.resets.partition_point(|&at| at < end);
        let from = match i.checked_sub(1).map(|i| self.resets[i]) {
            Some(at) if at >= self.front => at,
            _ => self.front,
        };
        let (lo, hi) = ((from - self.front) as usize, (end - self.front) as usize);
        let mut p = lo;
        while p < hi {
            match self.find(0x1b, p, hi) {
                Some(esc) => {
                    let mut q = esc;
                    loop {
                        let b = self.bytes[q];
                        out.push(b);
                        q += 1;
                        if b == b'm' {
                            break;
                        }
                    }
                    p = q;
                }
                None => break,
            }
        }
    }

    /// The first `byte` in `bytes[lo..hi]`.
    fn find(&self, byte: u8, lo: usize, hi: usize) -> Option<usize> {
        let (a, b) = self.bytes.as_slices();
        if lo < a.len()
            && let Some(p) = memchr::memchr(byte, &a[lo..hi.min(a.len())])
        {
            return Some(lo + p);
        }
        let (lo, hi) = (lo.max(a.len()) - a.len(), hi.saturating_sub(a.len()));
        if lo < hi { memchr::memchr(byte, &b[lo..hi]).map(|p| a.len() + lo + p) } else { None }
    }

    /// Lets go of the `lines` complete lines up to offset `end` (dropped or parsed).
    pub(super) fn pop_front(&mut self, lines: usize, end: u64) {
        self.bytes.drain(..(end - self.front) as usize);
        self.front = end;
        self.front_units += lines as u64;
        while self.marks.front().is_some_and(|&(u, _)| u <= self.front_units) {
            self.marks.pop_front();
        }
        while self.resets.front().is_some_and(|&at| at < end) {
            self.resets.pop_front();
        }
        while self.cuts.front().is_some_and(|&at| at <= end) {
            self.cuts.pop_front();
        }
    }

    /// The bytes held up to offset `end`, for the terminal to parse in the pieces they came in:
    /// the bytes, and where each piece ends.
    pub(super) fn pieces(&mut self, end: u64) -> (&[u8], Vec<usize>) {
        let mut cuts: Vec<usize> = self.cuts.iter().filter(|&&at| at > self.front && at < end).map(|&at| (at - self.front) as usize).collect();
        let len = (end - self.front) as usize;
        cuts.push(len);
        (&self.bytes.make_contiguous()[..len], cuts)
    }

    /// The offset just past the last byte held.
    pub(super) fn end(&self) -> u64 {
        self.front + self.bytes.len() as u64
    }

    /// Holds nothing (what was held has been parsed). A small buffer is kept for the next time;
    /// a flood's is given back.
    pub(super) fn clear(&mut self) {
        let mut bytes = std::mem::take(&mut self.bytes);
        bytes.clear();
        if bytes.capacity() > BUFFER_KEPT {
            bytes = VecDeque::new();
        }
        *self = Self { bytes, ..Self::default() };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held(chunks: &[&[u8]], cols: usize) -> Option<Pending> {
        let mut p = Pending::default();
        p.start();
        chunks.iter().all(|c| p.push(c, cols).is_ok()).then_some(p)
    }

    #[test]
    fn plain_lines_are_told_from_the_rest() {
        let plain: [&[u8]; 9] = [
            b"y\r\n",
            b"\r\n",
            b"hello world\r\n",
            b"\x1b[32m\xe2\x9c\x93\x1b[0m case 1 \x1b[2m(3ms)\x1b[0m src/a.ts\r\n",
            b"50%\r60%\r\n",
            b"\x1b[m\x1b[38:2::1:2:3m\x1b[;1mx\r\n",
            "日本語\r\n".as_bytes(),
            b"0123456789\r\n",
            b"abc\r\r\n",
        ];
        for line in plain {
            assert!(held(&[line], 40).is_some_and(|p| p.lines() == 1), "{:?}", String::from_utf8_lossy(line));
        }
        // Exactly the row (a wrap pending, which the CR ends).
        assert!(held(&[b"0123456789\r\n"], 10).is_some());
        assert!(held(&["日本語\r\n".as_bytes()], 6).is_some());
        let not: [&[u8]; 16] = [
            b"a\n",
            b"\ta\r\n",
            b"\x1b[2K\r\n",
            b"\x1b[?25lx\r\n",
            b"\x1b]0;t\x07\r\n",
            b"\x1b(0q\r\n",
            b"01234567890\r\n",
            "日本語ab\r\n".as_bytes(), // 6 + 2 > 7 (two cells counted for each)
            b"\xc2\x85\r\n",
            "\u{feff}x\r\n".as_bytes(),
            b"\xff\r\n",
            b"\xe2\x9c\r\n",
            b"\x07\r\n",
            b"\x08\r\n",
            b"\x1b[1;2;3;4;5;6;7;8;9;10;11;12;13;14;15;16;17m\r\n",
            b"\x1bcx\r\n",
        ];
        for (i, line) in not.into_iter().enumerate() {
            let cols = if i == 7 { 7 } else { 10 };
            assert!(held(&[line], cols).is_none(), "{:?}", String::from_utf8_lossy(line));
        }
    }

    #[test]
    fn a_line_split_anywhere_is_the_same_line_and_its_cuts_are_kept() {
        let line: &[u8] = b"\x1b[0;31m\xe2\x9c\x93 ok\x1b[0m\r\n";
        for at in 0..=line.len() {
            let mut p = held(&[&line[..at], &line[at..]], 20).expect("plain");
            assert_eq!(p.lines(), 1);
            assert_eq!(p.resets.len(), 2, "split at {at}");
            let end = p.end();
            let (bytes, cuts) = p.pieces(end);
            let mut start = 0;
            let pieces: Vec<Vec<u8>> = cuts.iter().map(|&cut| (bytes[std::mem::replace(&mut start, cut)..cut]).to_vec()).collect();
            let want: Vec<Vec<u8>> = if at == 0 || at == line.len() { vec![line.to_vec()] } else { vec![line[..at].to_vec(), line[at..].to_vec()] };
            assert_eq!(pieces, want, "split at {at}");
        }
    }

    #[test]
    fn marks_and_the_pen_s_sgrs() {
        let mut p = Pending::default();
        p.start();
        let mut stream = Vec::new();
        for n in 0..200 {
            stream.extend_from_slice(match n % 3 {
                0 => b"\x1b[31mred\x1b[1m!\r\n".as_slice(),
                1 => b"plain\r\n",
                _ => b"\x1b[0;32mgreen\x1b[4m_\r\n",
            });
        }
        assert!(p.push(&stream, 80).is_ok());
        assert_eq!(p.lines(), 200);
        // Up to the 128th line (the newest mark that leaves 70): its pen is set from the last
        // reset among them (line 125, green), then what follows it (underline).
        let (lines, end) = p.mark_keeping(70).unwrap();
        assert_eq!(lines, 128);
        let mut sgrs = Vec::new();
        p.pen_sgrs(end, &mut sgrs);
        assert_eq!(sgrs, b"\x1b[0;32m\x1b[4m\x1b[31m\x1b[1m");
        p.pop_front(lines, end);
        assert_eq!(p.lines(), 72);
        assert!(p.mark_keeping(70).is_none(), "no mark leaves 70 now");
        assert_eq!(p.mark_within(0), None, "no mark at the end");
        let (lines, at) = p.mark_within(p.len() - 1).unwrap();
        assert_eq!(lines, 64);
        let tail: usize = stream.split_inclusive(|&b| b == b'\n').skip(192).map(<[u8]>::len).sum();
        assert_eq!(p.end() - at, tail as u64, "lines 192-199 stay");
    }
}
