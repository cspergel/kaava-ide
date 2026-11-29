//! The Spy's transcript tailer (the Spy plan, Task 2; C§3), read-only and agent-neutral (the
//! adapters plan, Task A2): a [`Tail`] per file follows it by offset, and hands each whole new line
//! to its adapter's [`RecordParser`], which turns it into neutral events
//! ([`crate::agents::record`]).
//!
//! - **Read, then close.** Each read opens the file with `FILE_SHARE_READ | FILE_SHARE_WRITE |
//!   FILE_SHARE_DELETE`, reads from the offset to the end and closes it: no handle is kept between
//!   reads, so the agent's renames, moves and deletes never fail (gate A5).
//! - **Split on `\n` only** (a string may hold U+2028 or `\r`). A last line without `\n` is held,
//!   not parsed, until an append completes it. A file that shrank, or is another file now (its
//!   volume and file index changed), is read again from its start ([`Batch::restarted`]); a file
//!   moved with its identity (a worktree's exit) is read on from where it was.
//! - **The first read of a big file** reads only its last [`FIRST_READ_MAX`] bytes, from the first
//!   `\n` in them (gate A6).
//! - **What a line means** is the parser's: its prefilter, its records, which conversation is its
//!   own. Claude's is `agents::claude::records` (whose `Tail::new` makes a tail with it).

use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::SystemTime,
};

pub use super::record::Batch;

/// The most a first read takes of a file's end.
pub const FIRST_READ_MAX: u64 = 8 << 20;
/// A line longer than this is dropped unread (and so is everything up to its end).
pub const LINE_MAX: usize = 16 << 20;

/// What a parser did with one line: the tail's counters.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Parsed {
    /// It passed the prefilter and was parsed for its records.
    pub records: bool,
    /// It was given the usage-only parse.
    pub usage: bool,
}

/// An adapter's reading of its transcript's lines (the plan's §2.2, `Adapter::records`): one per
/// [`Tail`], keeping whatever its lines carry from one to the next.
pub trait RecordParser: Send + std::fmt::Debug {
    /// One whole line (no `\n`, never empty) of the file now at `file`, into `out`.
    fn line(&mut self, file: &Path, line: &[u8], out: &mut Batch) -> Parsed;
    /// The file is read again from its start: what earlier lines carried is forgotten.
    fn restart(&mut self);
}

/// A file's size and write time.
fn stamp_of(m: &std::fs::Metadata) -> (u64, SystemTime) {
    (m.len(), m.modified().unwrap_or(SystemTime::UNIX_EPOCH))
}

/// What [`Tail::look`] found.
#[derive(Debug)]
pub enum Look {
    /// Not there (or not a file): [`Tail::stamp`]'s `None`.
    Gone,
    /// There, as at its last read.
    Same,
    /// There and changed since its last read: the file as opened to look, for the read (`None`:
    /// it could not be opened, the read opens it again).
    Changed(Option<(File, std::fs::Metadata)>),
}

/// One file, followed by offset (see the module docs).
#[derive(Debug)]
pub struct Tail {
    path: PathBuf,
    offset: u64,
    carry: Vec<u8>,
    /// The bytes up to the next `\n` are part of a line not read whole (a cut first read, a line
    /// past [`LINE_MAX`]): dropped.
    skipping: bool,
    identity: Option<(u32, u64)>,
    seen: Option<(u64, SystemTime)>,
    parser: Box<dyn RecordParser>,
    /// Reads, lines parsed as JSON, and bytes read: tests' counters.
    pub reads: u64,
    /// Files opened, a `stat` included (each one an open on Windows): a test's counter.
    pub opens: u64,
    pub parsed: u64,
    pub bytes: u64,
    /// Lines given the usage-only parse (a test's counter).
    pub usage_parsed: u64,
}

impl Tail {
    /// The file at `path`, not read yet, its lines read by `parser`.
    pub fn with_parser(path: PathBuf, parser: Box<dyn RecordParser>) -> Self {
        Self { path, offset: 0, carry: Vec::new(), skipping: false, identity: None, seen: None, parser, reads: 0, opens: 0, parsed: 0, bytes: 0, usage_parsed: 0 }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The file is now at `path` (moved: a worktree's exit). Its next read tells whether it is the
    /// same file.
    pub fn moved_to(&mut self, path: PathBuf) {
        self.path = path;
        self.seen = None;
    }

    /// Whether the file's size or write time differs from its last read's (a `stat`, no open).
    pub fn changed(&self) -> bool {
        self.differs(self.stamp())
    }

    /// The file's size and write time now (one `stat`), or `None` if it is not there (or not a file).
    pub fn stamp(&self) -> Option<(u64, SystemTime)> {
        std::fs::metadata(&self.path).ok().filter(std::fs::Metadata::is_file).map(|m| stamp_of(&m))
    }

    /// Whether `stamp` ([`Self::stamp`]) differs from the last read's: [`Self::changed`] with the
    /// `stat` already made.
    pub fn differs(&self, stamp: Option<(u64, SystemTime)>) -> bool {
        stamp.is_some() && stamp != self.seen
    }

    /// The file's volume serial number and file index at its last read.
    pub fn identity(&self) -> Option<(u32, u64)> {
        self.identity
    }

    /// The file exists.
    pub fn exists(&self) -> bool {
        self.path.is_file()
    }

    /// [`Self::stamp`] and [`Self::differs`] in one open, kept for the read when the file changed
    /// ([`Self::read_looked`]): a changed file costs one open, not a `stat` and an open (A1). A file
    /// that can't be opened is told by a `stat`, as before.
    pub fn look(&mut self) -> Look {
        let opened = open_shared(&self.path).and_then(|f| f.metadata().map(|m| (f, m)));
        self.opens += 1;
        match opened {
            Ok((f, m)) if m.is_file() => {
                if self.differs(Some(stamp_of(&m))) {
                    Look::Changed(Some((f, m)))
                } else {
                    Look::Same
                }
            }
            _ => {
                self.opens += 1;
                match self.stamp() {
                    None => Look::Gone,
                    Some(s) if self.differs(Some(s)) => Look::Changed(None),
                    Some(_) => Look::Same,
                }
            }
        }
    }

    /// Reads what was added since the last read, through what [`Self::look`] opened (or a new
    /// open, if it kept none).
    pub fn read_looked(&mut self, opened: Option<(File, std::fs::Metadata)>) -> io::Result<Batch> {
        match opened {
            Some((f, meta)) => self.read_from(f, meta),
            None => self.read(),
        }
    }

    /// Reads what was added since the last read (see the module docs).
    pub fn read(&mut self) -> io::Result<Batch> {
        let f = open_shared(&self.path)?;
        self.opens += 1;
        let meta = f.metadata()?;
        self.read_from(f, meta)
    }

    fn read_from(&mut self, mut f: File, meta: std::fs::Metadata) -> io::Result<Batch> {
        self.reads += 1;
        let len = meta.len();
        let identity = file_identity(&f);
        let mut batch = Batch::default();
        let first = self.identity.is_none() && self.offset == 0;
        if !first && (identity != self.identity || len < self.offset) {
            // Another file under this name, or one that shrank: from its start.
            self.offset = 0;
            self.carry.clear();
            self.skipping = false;
            self.parser.restart();
            batch.restarted = true;
        }
        self.identity = identity;
        if self.offset == 0 && len > FIRST_READ_MAX {
            self.offset = len - FIRST_READ_MAX;
            self.skipping = true;
        }
        let base = self.offset;
        f.seek(SeekFrom::Start(self.offset))?;
        let mut buf = Vec::with_capacity(usize::try_from(len.saturating_sub(self.offset)).unwrap_or(0).min(FIRST_READ_MAX as usize + 1));
        f.read_to_end(&mut buf)?;
        drop(f);
        self.offset += buf.len() as u64;
        self.bytes += buf.len() as u64;
        // What was read to, at the time the file had when opened: a write since then shows as a change
        // (at worst one more read, of nothing).
        self.seen = Some((self.offset, meta.modified().unwrap_or(SystemTime::UNIX_EPOCH)));
        self.feed(&buf, &mut batch, base);
        Ok(batch)
    }

    /// Splits `bytes` (what follows the carried partial line) into lines and hands them to the
    /// parser.
    fn feed(&mut self, mut bytes: &[u8], out: &mut Batch, mut base: u64) {
        if self.skipping {
            match memchr::memchr(b'\n', bytes) {
                Some(i) => {
                    self.skipping = false;
                    bytes = &bytes[i + 1..];
                    base += i as u64 + 1;
                }
                None => return,
            }
        }
        let Some(last) = memchr::memrchr(b'\n', bytes) else {
            self.hold(bytes);
            return;
        };
        out.usage_span = Some((base - self.carry.len() as u64, base + last as u64 + 1));
        let (whole, rest) = (&bytes[..last], &bytes[last + 1..]);
        let mut lines = whole.split(|&b| b == b'\n');
        if !self.carry.is_empty() {
            let head = lines.next().unwrap_or_default();
            let mut line = std::mem::take(&mut self.carry);
            line.extend_from_slice(head);
            self.line(&line, out);
        }
        for line in lines {
            self.line(line, out);
        }
        self.hold(rest);
    }

    fn hold(&mut self, bytes: &[u8]) {
        if self.carry.len() + bytes.len() > LINE_MAX {
            self.carry.clear();
            self.skipping = true;
        } else {
            self.carry.extend_from_slice(bytes);
        }
    }

    fn line(&mut self, line: &[u8], out: &mut Batch) {
        if line.is_empty() {
            return;
        }
        let p = self.parser.line(&self.path, line, out);
        self.usage_parsed += u64::from(p.usage);
        self.parsed += u64::from(p.records);
    }
}

/// Opens `path` for reading, read-only, with every share flag (`FILE_SHARE_READ | FILE_SHARE_WRITE |
/// FILE_SHARE_DELETE`: Rust's own default on Windows, which `File::open` uses), so that the agent may
/// write, rename, move or delete it while it is open; it is closed again at once. The test
/// `a_shared_open_never_stops_a_rename_or_a_delete` holds that to it.
pub fn open_shared(path: &Path) -> io::Result<File> {
    File::open(path)
}

/// The file's volume serial number and file index: the same across a rename or a move on one volume.
pub(crate) fn file_identity(f: &File) -> Option<(u32, u64)> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle};
    // SAFETY: an open handle and a zeroed out-parameter of the right type.
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    let ok = unsafe { GetFileInformationByHandle(f.as_raw_handle(), &mut info) };
    (ok != 0).then(|| (info.dwVolumeSerialNumber, (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow)))
}

#[cfg(test)]
mod tests {
    use std::{
        io::Write,
        sync::{Arc, Mutex},
    };

    use super::*;

    /// A parser that says what it was given: each line, and each restart, in order.
    #[derive(Debug, Default)]
    struct Said(Arc<Mutex<Vec<String>>>);

    impl RecordParser for Said {
        fn line(&mut self, _file: &Path, line: &[u8], _out: &mut Batch) -> Parsed {
            self.0.lock().unwrap().push(String::from_utf8_lossy(line).into_owned());
            Parsed { records: line.starts_with(b"r"), usage: line.starts_with(b"u") }
        }

        fn restart(&mut self) {
            self.0.lock().unwrap().push("<restart>".into());
        }
    }

    /// The tailer hands its parser whole lines only, a torn one once completed, and tells it when
    /// the file is read again from its start (it shrank): never otherwise. Its counters are the
    /// parser's answers.
    #[test]
    fn the_parser_gets_whole_lines_and_each_restart() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("t.jsonl");
        std::fs::write(&p, b"r1\nu2\nr3").unwrap();
        let said = Arc::new(Mutex::new(Vec::new()));
        let mut t = Tail::with_parser(p.clone(), Box::new(Said(Arc::clone(&said))));
        assert!(!t.read().unwrap().restarted);
        std::fs::OpenOptions::new().append(true).open(&p).unwrap().write_all(b"x\n\n").unwrap();
        assert!(!t.read().unwrap().restarted, "an append is no restart");
        assert_eq!(*said.lock().unwrap(), ["r1", "u2", "r3x"], "the torn line once whole, the empty one skipped");
        assert_eq!((t.parsed, t.usage_parsed), (2, 1));
        std::fs::write(&p, b"r9\n").unwrap();
        assert!(t.read().unwrap().restarted, "a shrunk file is read from its start");
        assert_eq!(*said.lock().unwrap(), ["r1", "u2", "r3x", "<restart>", "r9"]);
    }

    /// A look says what `stamp` and `differs` said (gone, the same, changed), in one open, and a
    /// changed file's read goes on through that open: the lines are the plain read's.
    #[test]
    fn a_look_is_a_stat_and_the_reads_open_in_one() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("t.jsonl");
        let said = Arc::new(Mutex::new(Vec::new()));
        let mut t = Tail::with_parser(p.clone(), Box::new(Said(Arc::clone(&said))));
        assert!(matches!(t.look(), Look::Gone));
        std::fs::write(&p, b"r1\n").unwrap();
        let Look::Changed(opened) = t.look() else { panic!("a new file is a change") };
        assert!(opened.is_some());
        let opens = t.opens;
        t.read_looked(opened).unwrap();
        assert_eq!(t.opens, opens, "the read opened the file again");
        assert!(matches!(t.look(), Look::Same), "read to its end: the same");
        assert!(!t.differs(t.stamp()));
        std::fs::OpenOptions::new().append(true).open(&p).unwrap().write_all(b"r2\n").unwrap();
        assert!(t.differs(t.stamp()));
        let Look::Changed(opened) = t.look() else { panic!("an append is a change") };
        t.read_looked(opened).unwrap();
        assert_eq!(*said.lock().unwrap(), ["r1", "r2"]);
        std::fs::remove_file(&p).unwrap();
        assert!(matches!(t.look(), Look::Gone));
    }
}
