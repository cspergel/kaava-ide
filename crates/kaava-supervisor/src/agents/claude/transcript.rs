//! A transcript's tail, read-only (Phase 1 plan, Task 12; C§7): at most its last [`MAX_BACK`]
//! bytes, split into records on `\n` only (a string may hold U+2028 or `\r`; JSON escapes the real
//! newlines). A torn last line (Claude killed mid-write: no `\n` after it) is never parsed, nor the
//! partial first line of a window that starts past the file's start.

use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    path::Path,
};

/// The most of a transcript's end a brief reads (C§7: the files touched over at most this much).
pub const MAX_BACK: u64 = 64 << 20;

/// The end of a transcript as read.
#[derive(Debug, Clone)]
pub struct Window {
    pub bytes: Vec<u8>,
    /// It starts past the file's start (the file is longer than was read).
    pub cut: bool,
    /// The file's length when read.
    pub len: u64,
}

/// The last `max` bytes of the transcript at `path`.
pub fn tail(path: &Path, max: u64) -> io::Result<Window> {
    let mut f = File::open(path)?;
    let len = f.metadata()?.len();
    let from = len.saturating_sub(max);
    f.seek(SeekFrom::Start(from))?;
    let mut bytes = Vec::with_capacity((len - from) as usize);
    f.take(max).read_to_end(&mut bytes)?;
    Ok(Window { bytes, cut: from > 0, len })
}

impl Window {
    /// Its whole records, in order: split on `\n` only; the partial first line of a cut window and
    /// a torn last line left out.
    pub fn records(&self) -> impl DoubleEndedIterator<Item = &[u8]> {
        let mut body: &[u8] = &self.bytes;
        if self.cut {
            body = memchr::memchr(b'\n', body).map_or(&[][..], |i| &body[i + 1..]);
        }
        // Everything after the last `\n` is torn (or nothing).
        let end = memchr::memrchr(b'\n', body).map_or(0, |i| i + 1);
        body[..end].split(|&b| b == b'\n').filter(|l| !l.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(bytes: &[u8], cut: bool) -> Window {
        Window { bytes: bytes.to_vec(), cut, len: bytes.len() as u64 }
    }

    #[test]
    fn records_split_on_newline_only_and_a_torn_last_line_is_left_out() {
        let w = window("{\"a\":\"x\u{2028}y\\r\"}\r\n{\"b\":1}\n{\"torn\":".as_bytes(), false);
        let r: Vec<&[u8]> = w.records().collect();
        assert_eq!(r, ["{\"a\":\"x\u{2028}y\\r\"}\r".as_bytes(), b"{\"b\":1}"]);
    }

    #[test]
    fn a_cut_window_drops_its_partial_first_line() {
        let w = window(b"tial\":1}\n{\"whole\":2}\n", true);
        assert_eq!(w.records().collect::<Vec<_>>(), [&b"{\"whole\":2}"[..]]);
        assert_eq!(window(b"no newline at all", true).records().count(), 0);
    }

    #[test]
    fn the_tail_is_the_files_end() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("t.jsonl");
        std::fs::write(&p, b"0123456789\nabcdef\n").unwrap();
        let w = tail(&p, 8).unwrap();
        assert_eq!((w.bytes.as_slice(), w.cut, w.len), (&b"\nabcdef\n"[..], true, 18));
        assert_eq!(w.records().collect::<Vec<_>>(), [&b"abcdef"[..]], "the cut falls on a line's end: that line is whole");
        let whole = tail(&p, MAX_BACK).unwrap();
        assert!(!whole.cut);
    }
}
