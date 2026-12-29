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

/// The first look of [`look_back`].
pub(super) const FIRST_BACK: u64 = 1 << 20;

/// What `read` finds in the transcript at `path`, looking back as far as it must: a window four times
/// as long each time, until `read` says that no longer one would change its answer, the window is
/// the whole file, or it is [`MAX_BACK`].
pub fn look_back<T>(path: &Path, read: impl FnMut(&Window) -> (T, bool)) -> io::Result<T> {
    look_back_within(path, MAX_BACK, read)
}

/// [`look_back`], at most `most` bytes.
pub(super) fn look_back_within<T>(path: &Path, most: u64, mut read: impl FnMut(&Window) -> (T, bool)) -> io::Result<T> {
    let mut back = FIRST_BACK.min(most);
    loop {
        let w = tail(path, back)?;
        let (found, settled) = read(&w);
        if settled || !w.cut || back >= most {
            return Ok(found);
        }
        back = (back * 4).min(most);
    }
}

/// How far [`first_time_after`] looks for a record with a time.
pub const TIME_SCAN_MAX: u64 = 1 << 20;

/// The transcript at `path`'s length now, and the time of its first whole record from byte
/// `offset` on that has one (a record cut by `offset` is skipped; at most [`TIME_SCAN_MAX`] bytes
/// are read): when what came after a review began (the review marks). Read-only, closed at once.
pub fn first_time_after(path: &Path, offset: u64) -> io::Result<(u64, Option<u64>)> {
    let mut f = File::open(path)?;
    let len = f.metadata()?.len();
    if offset >= len {
        return Ok((len, None));
    }
    // One byte before `offset`, to tell whether it starts a line.
    let from = offset.saturating_sub(1);
    f.seek(SeekFrom::Start(from))?;
    let mut bytes = Vec::new();
    f.take(TIME_SCAN_MAX).read_to_end(&mut bytes)?;
    let mut body: &[u8] = &bytes;
    if offset > 0 {
        body = if body.first() == Some(&b'\n') { &body[1..] } else { memchr::memchr(b'\n', body).map_or(&[][..], |i| &body[i + 1..]) };
    }
    let end = memchr::memrchr(b'\n', body).map_or(0, |i| i + 1);
    let at = body[..end].split(|&b| b == b'\n').filter(|l| !l.is_empty()).find_map(|l| {
        let v: serde_json::Value = serde_json::from_slice(l).ok()?;
        v.get("timestamp").and_then(serde_json::Value::as_str).and_then(super::clock::parse)
    });
    Ok((len, at))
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

    /// The review marks' read: the first record with a time from an offset on; a record the
    /// offset cuts is skipped, a record with no time passed over, past the end nothing.
    #[test]
    fn the_first_time_after_an_offset() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("t.jsonl");
        let (a, b, c) = (r#"{"type":"user","timestamp":"2026-11-25T04:05:41.470Z"}"#, r#"{"type":"summary"}"#, r#"{"type":"assistant","timestamp":"2026-11-25T04:06:00.000Z"}"#);
        let text = format!("{a}\n{b}\n{c}\n");
        std::fs::write(&p, &text).unwrap();
        let len = text.len() as u64;
        let t = |s| super::super::clock::parse(s);
        assert_eq!(first_time_after(&p, 0).unwrap(), (len, t("2026-11-25T04:05:41.470Z")));
        let second = (a.len() + 1) as u64;
        assert_eq!(first_time_after(&p, second).unwrap(), (len, t("2026-11-25T04:06:00.000Z")), "a record with no time is passed over");
        assert_eq!(first_time_after(&p, 1).unwrap(), (len, t("2026-11-25T04:06:00.000Z")), "the record the offset cuts is skipped");
        assert_eq!(first_time_after(&p, second - 1).unwrap(), (len, t("2026-11-25T04:06:00.000Z")), "the boundary: an offset on a newline cuts its record");
        assert_eq!(first_time_after(&p, len).unwrap(), (len, None));
        assert_eq!(first_time_after(&p, len + 10).unwrap(), (len, None), "a shorter file than the offset");
        // A cut record that would still parse on its own (a line with leading spaces): skipped.
        std::fs::write(&p, format!("  {a}\n{c}\n")).unwrap();
        assert_eq!(first_time_after(&p, 1).unwrap().1, t("2026-11-25T04:06:00.000Z"), "the cut record was read");
        std::fs::write(&p, format!("{a}\n{{\"torn\":")).unwrap();
        assert_eq!(first_time_after(&p, (a.len() + 1) as u64).unwrap().1, None, "a torn last line is never read");
        assert!(first_time_after(&dir.path().join("gone.jsonl"), 0).is_err());
    }

    #[test]
    fn a_look_back_reads_no_further_than_it_must() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("t.jsonl");
        std::fs::write(&p, vec![b'\n'; 5 * FIRST_BACK as usize]).unwrap();
        let looks = |settled_at: u64| {
            let mut seen = Vec::new();
            look_back(&p, |w| (seen.push(w.bytes.len() as u64 / FIRST_BACK), w.bytes.len() as u64 >= settled_at)).unwrap();
            seen
        };
        assert_eq!(looks(0), [1]);
        assert_eq!(looks(2 * FIRST_BACK), [1, 4]);
        assert_eq!(looks(u64::MAX), [1, 4, 5], "never settled: once the whole file, then no more");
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
