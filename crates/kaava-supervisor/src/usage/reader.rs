//! The usage reader (the quota forecaster plan, §2.4; Task 2): every transcript on this PC counted
//! once per API message, read-only.
//!
//! - **Two paths in, one count.** A linked Kaava tab's transcripts (its own and its subagents') are
//!   read by the Spy's tail, which hands their usage records here ([`Reader::spy_batch`]): no
//!   second read of those bytes. Every other transcript (another terminal's, a plugin's background
//!   SDK sessions) is read here ([`Reader::read_file`]), from where it was counted to: open, read,
//!   close, with every share flag (the Spy's A5 rules), usage lines only.
//! - **By file identity** (volume serial and file index): a transcript that Claude moves (a
//!   worktree's exit) keeps its offset under its new name. A file that shrank is counted again from
//!   its start, and its messages, already known ([`Dedupe`]), count nothing twice.
//! - **Each message once** ([`Dedupe`]): by `message.id` and `requestId`, within a conversation and
//!   its fork family, with its largest `output_tokens`.
//! - **Offsets and counts go together** into [`Pending`], written in one transaction
//!   ([`super::buckets::flush`]). Each file also keeps the last messages counted in it
//!   ([`FILE_KEYS`]), so after a restart a message split across the stored offset still counts once.
//! - **In memory** only the events of the last day are kept (the model's window and its history);
//!   older ones go to the buckets only.

use std::{
    collections::{HashMap, VecDeque},
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use super::{
    buckets::{BucketKey, FileRow, Loaded, Pending},
    dedupe::{Dedupe, Key, Seen},
    prices::Tokens,
    record::{self, Entry, Hit, Record},
};
use crate::agents::claude::tail::{self, LINE_MAX};

/// How much one read takes at a time.
pub const CHUNK: usize = 8 << 20;
/// How many of its last messages a file remembers for a restart.
pub const FILE_KEYS: usize = 32;
/// How long events stay in memory.
pub const MEMORY_MS: u64 = 24 * 3600 * 1000;
/// How far back the first scan goes (by a file's write time).
pub const SCAN_BACK: Duration = Duration::from_secs(8 * 24 * 3600);

/// One API message counted (or the part of its output a later record added).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Counted {
    pub at_ms: u64,
    pub conversation: String,
    pub model: String,
    pub entry: Entry,
    pub tokens: Tokens,
}

#[derive(Debug)]
struct FileState {
    path: PathBuf,
    /// The end of the last whole line counted.
    read_to: u64,
    /// The size and write time at the last read (a `stat` tells a change without an open).
    seen: Option<(u64, SystemTime)>,
    keys: VecDeque<(String, Key)>,
}

/// A batch of usage records the Spy's tail read from one file (see [`Reader::spy_batch`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpyUsage {
    pub path: PathBuf,
    pub identity: Option<(u32, u64)>,
    /// The bytes its whole lines span: from the start of its first line to the end of its last.
    pub span: Option<(u64, u64)>,
    pub restarted: bool,
    pub records: Vec<Record>,
}

#[derive(Debug, Default)]
pub struct Reader {
    files: HashMap<(u32, u64), FileState>,
    paths: HashMap<PathBuf, (u32, u64)>,
    dedupe: Dedupe,
    /// The last day's messages, oldest first (see [`Self::events`]).
    events: Vec<Counted>,
    sorted: bool,
    /// Those counted since [`Self::take_fresh`].
    fresh: Vec<Counted>,
    /// Bumped when the events were put in order again (after [`Self::restore`]): a copy of them
    /// kept by their new ones alone is to be made again.
    pub rev: u64,
    hits: Vec<Hit>,
    new_hits: Vec<Hit>,
    pub pending: Pending,
    /// Events before this (Unix ms) go to the buckets only.
    pub keep_from_ms: u64,
    /// Files opened and bytes read here (not the Spy's): tests' counters, and U2's.
    pub reads: u64,
    pub bytes: u64,
}

impl Reader {
    pub fn new() -> Self {
        Self { sorted: true, ..Self::default() }
    }

    /// Starts from what a previous run stored.
    pub fn restore(&mut self, l: Loaded) {
        for f in l.files {
            let mut keys = VecDeque::new();
            for (s, m, r, o) in f.keys {
                let key = (m, r);
                self.dedupe.see(&s, &key, o);
                keys.push_back((s, key));
            }
            let path = PathBuf::from(&f.path);
            self.paths.insert(path.clone(), f.identity);
            self.files.insert(f.identity, FileState { path, read_to: f.read_to, seen: None, keys });
        }
        for (minute, conversation, model, entry, tokens) in l.buckets {
            let at_ms = u64::try_from(minute).unwrap_or(0) * 60_000;
            if at_ms >= self.keep_from_ms {
                self.events.push(Counted { at_ms, conversation, model, entry, tokens });
            }
        }
        for h in l.hits {
            self.hits.push(Hit { session: h.conversation, at_ms: u64::try_from(h.at).unwrap_or(0), window: h.limit_type, resets_at_s: h.resets_at.and_then(|r| u64::try_from(r).ok()) });
        }
        self.sorted = false;
    }

    /// The last day's messages, oldest first.
    pub fn events(&mut self) -> &[Counted] {
        if !self.sorted {
            self.events.sort_by_key(|e| e.at_ms);
            self.sorted = true;
            self.rev += 1;
        }
        &self.events
    }

    /// The events counted since the last call, as they came ([`Self::rev`] says when they are
    /// not enough: the whole list changed).
    pub fn take_fresh(&mut self) -> Vec<Counted> {
        std::mem::take(&mut self.fresh)
    }

    /// Every limit hit known.
    pub fn hits(&self) -> &[Hit] {
        &self.hits
    }

    /// The hits read since the last call (their window's level is the caller's to store).
    pub fn take_new_hits(&mut self) -> Vec<Hit> {
        std::mem::take(&mut self.new_hits)
    }

    /// Forgets the events before [`Self::keep_from_ms`].
    pub fn prune(&mut self) {
        let from = self.keep_from_ms;
        self.events.retain(|e| e.at_ms >= from);
    }

    /// Whether a read of `path` now would find something new: a `stat`, no open.
    pub fn changed(&self, path: &Path) -> bool {
        let Some(st) = self.paths.get(path).and_then(|id| self.files.get(id)) else { return true };
        let now = std::fs::metadata(path).ok().map(|m| (m.len(), m.modified().unwrap_or(SystemTime::UNIX_EPOCH)));
        now.is_some() && now != st.seen
    }

    /// How far `path` has been counted, if it is known.
    pub fn read_to(&self, path: &Path) -> Option<u64> {
        self.paths.get(path).and_then(|id| self.files.get(id)).map(|f| f.read_to)
    }

    /// Reads what `path` gained since it was counted (see the module docs). Whether anything was
    /// counted.
    pub fn read_file(&mut self, path: &Path) -> io::Result<bool> {
        if !self.changed(path) {
            return Ok(false);
        }
        let mut f = tail::open_shared(path)?;
        self.reads += 1;
        let meta = f.metadata()?;
        let len = meta.len();
        let Some(identity) = tail::file_identity(&f) else { return Err(io::Error::other("no file identity")) };
        self.place(path, identity);
        let st = self.files.get_mut(&identity).expect("placed");
        if len < st.read_to {
            st.read_to = 0; // it shrank: from its start (what it held is known, and counts nothing again)
        }
        let mut at = st.read_to;
        f.seek(SeekFrom::Start(at))?;
        let mut carry: Vec<u8> = Vec::new();
        let mut skipping = false;
        let mut recs = Vec::new();
        let mut chunk = vec![0u8; CHUNK.min(usize::try_from(len.saturating_sub(at)).unwrap_or(CHUNK)).max(1)];
        loop {
            let n = f.read(&mut chunk)?;
            if n == 0 {
                break;
            }
            self.bytes += n as u64;
            let mut bytes = &chunk[..n];
            if skipping {
                match memchr::memchr(b'\n', bytes) {
                    Some(i) => {
                        skipping = false;
                        at += (i + 1) as u64;
                        bytes = &bytes[i + 1..];
                    }
                    None => {
                        at += n as u64;
                        continue;
                    }
                }
            }
            carry.extend_from_slice(bytes);
            if let Some(last) = memchr::memrchr(b'\n', &carry) {
                recs.extend(record::records(&carry[..=last]));
                at += (last + 1) as u64;
                carry.drain(..=last);
            }
            if carry.len() > LINE_MAX {
                // A line too long to be a record: dropped, up to its end.
                at += carry.len() as u64;
                carry.clear();
                skipping = true;
            }
        }
        drop(f);
        let st = self.files.get_mut(&identity).expect("placed");
        st.read_to = at;
        st.seen = Some((len, meta.modified().unwrap_or(SystemTime::UNIX_EPOCH)));
        let counted = self.ingest(identity, recs);
        self.note_file(identity);
        Ok(counted)
    }

    /// The Spy's tail read `b` from a linked tab's transcript: its records are counted here, unless
    /// this reader is behind where the batch starts (the Spy's first read of a big file takes only
    /// its end), and then this reader reads the file itself from where it was, once.
    pub fn spy_batch(&mut self, b: SpyUsage) -> io::Result<bool> {
        let Some(identity) = b.identity else { return self.read_file(&b.path) };
        let Some((from, to)) = b.span else { return Ok(false) };
        self.place(&b.path, identity);
        let st = self.files.get_mut(&identity).expect("placed");
        if b.restarted && from == 0 {
            st.read_to = 0;
        }
        if st.read_to < from {
            st.seen = None;
            return self.read_file(&b.path);
        }
        st.read_to = st.read_to.max(to);
        st.seen = None;
        let counted = self.ingest(identity, b.records);
        self.note_file(identity);
        Ok(counted)
    }

    /// Files known (tests; memory).
    pub fn files(&self) -> usize {
        self.files.len()
    }

    /// The file `identity` is now at `path` (a new one, or one moved).
    fn place(&mut self, path: &Path, identity: (u32, u64)) {
        let st = self.files.entry(identity).or_insert_with(|| FileState { path: path.to_path_buf(), read_to: 0, seen: None, keys: VecDeque::new() });
        if st.path != path {
            self.paths.remove(&st.path);
            st.path = path.to_path_buf();
        }
        self.paths.insert(path.to_path_buf(), identity);
    }

    fn note_file(&mut self, identity: (u32, u64)) {
        let Some(st) = self.files.get(&identity) else { return };
        let keys = st.keys.iter().map(|(s, k)| (s.clone(), k.0.clone(), k.1.clone(), self.dedupe.counted(s, k).unwrap_or(0))).collect();
        let now = crate::agents::claude::clock::now_ms();
        self.pending.files.insert(identity, FileRow { identity, path: st.path.to_string_lossy().into_owned(), read_to: st.read_to, keys, last_read: i64::try_from(now).unwrap_or(i64::MAX) });
    }

    /// Counts `recs`, read from file `identity`. Whether anything was counted.
    fn ingest(&mut self, identity: (u32, u64), recs: Vec<Record>) -> bool {
        let mut counted = false;
        for r in recs {
            match r {
                Record::Fork { session, parent } => self.dedupe.fork(&session, &parent),
                Record::Hit(h) => {
                    if !self.hits.iter().any(|k| k.session == h.session && k.at_ms == h.at_ms) {
                        self.hits.push(h.clone());
                        self.new_hits.push(h);
                        counted = true;
                    }
                }
                Record::Usage(u) => {
                    let key: Key = (u.message_id, u.request_id);
                    let tokens = match self.dedupe.see(&u.session, &key, u.tokens.output) {
                        Seen::New => u.tokens,
                        Seen::More(more) => Tokens { output: more, ..Tokens::default() },
                        Seen::Known => continue,
                    };
                    if let Some(st) = self.files.get_mut(&identity)
                        && !st.keys.iter().any(|(s, k)| *s == u.session && *k == key)
                    {
                        st.keys.push_back((u.session.clone(), key));
                        if st.keys.len() > FILE_KEYS {
                            st.keys.pop_front();
                        }
                    }
                    counted = true;
                    let minute = i64::try_from(u.at_ms / 60_000).unwrap_or(i64::MAX);
                    self.pending.add(BucketKey { minute, conversation: u.session.clone(), model: u.model.clone(), entry: u.entry }, &tokens);
                    if u.at_ms >= self.keep_from_ms {
                        // In time order as it comes (nearly always at the end): the events stay
                        // sorted, and the service's own copy can take the new ones alone.
                        let c = Counted { at_ms: u.at_ms, conversation: u.session, model: u.model, entry: u.entry, tokens };
                        let at = self.events.partition_point(|e| e.at_ms <= c.at_ms);
                        self.fresh.push(c.clone());
                        self.events.insert(at, c);
                    }
                }
            }
        }
        counted
    }
}

/// A transcript under `projects/` (a path relative to it, `\`-separated): `<folder>\<name>.jsonl`
/// or `<folder>\<conversation>\subagents\agent-<id>.jsonl`; its conversation (the file's stem, or
/// the folder it is under) when it can be told. `None` for anything else (`tool-results`, a meta
/// file, a `.tmp`).
pub fn transcript_of(rel: &str) -> Option<&str> {
    let parts: Vec<&str> = rel.split('\\').collect();
    match parts.as_slice() {
        [_, name] => name.strip_suffix(".jsonl").filter(|s| !s.is_empty()),
        [_, conv, "subagents", name] => crate::agents::claude::spy_watch::child_file(name).filter(|(_, k)| *k == crate::agents::claude::spy_watch::ChildFile::Transcript).map(|_| *conv),
        _ => None,
    }
}

/// The changed transcripts' paths, relative to `projects/`, the watch's filter kept since they were
/// last taken: when the watch first named each, and whether it was quiet then ([`QUIET`]).
pub type Changed = std::sync::Arc<std::sync::Mutex<HashMap<String, (std::time::Instant, bool)>>>;
/// The conversations the Spy reads (linked tabs'): their files never wake the usage watch (the
/// Spy's tail hands their usage over).
pub type Tracked = std::sync::Arc<std::sync::Mutex<std::collections::HashSet<String>>>;
/// When each transcript (relative to `projects/`) was last read by the service: a change of one not
/// read within the coalescing is a quiet file's ([`QUIET`]), read soon instead of with the others.
pub type Recent = std::sync::Arc<std::sync::Mutex<HashMap<String, std::time::Instant>>>;
/// The watch's bit for a change of a quiet transcript: one not read within `quiet_for`.
pub const QUIET: u32 = 1 << 1;

/// The one watch on Claude's `projects/` folder, recursive, for every transcript the Spy doesn't
/// read (another terminal's, a plugin's): `ReadDirectoryChangesW`, which names each change, so its
/// filter drops everything but such a transcript ([`transcript_of`]) before anything wakes. Its only
/// handle is on `projects/` itself (with every share flag): none inside a conversation's folder,
/// which Claude moves. Removed when dropped.
pub struct ProjectsWatch {
    fs: crate::repo::fs_watch::FsWatcher,
    id: crate::repo::fs_watch::WatchId,
}

impl ProjectsWatch {
    /// Watches `projects`: each transcript changed that `tracked` doesn't name goes into `changed`,
    /// then `wake` is called with the read's bits (1; [`QUIET`] too when one of them was not read
    /// within `quiet_for` by `recent`; and [`crate::repo::fs_watch::OVERFLOW`] when Windows lost
    /// count: a full look is then due).
    pub fn start(projects: &Path, tracked: Tracked, changed: Changed, recent: Recent, quiet_for: Duration, wake: impl Fn(u32) + Send + 'static) -> io::Result<Self> {
        let fs = crate::repo::fs_watch::FsWatcher::named("fs-watch-usage");
        let classify: crate::repo::fs_watch::Classify = Box::new(move |rel: &str| {
            let Some(conv) = transcript_of(rel) else { return 0 };
            if tracked.lock().unwrap().contains(conv) {
                return 0;
            }
            let quiet = recent.lock().unwrap().get(rel).is_none_or(|at| at.elapsed() >= quiet_for);
            changed.lock().unwrap().entry(rel.to_owned()).or_insert((std::time::Instant::now(), quiet));
            if quiet { 1 | QUIET } else { 1 }
        });
        let id = fs.add(projects, classify, Box::new(wake))?;
        Ok(Self { fs, id })
    }

    /// Events Windows sent, and those the filter kept (tests).
    pub fn counts(&self) -> (u64, u64) {
        use std::sync::atomic::Ordering::Relaxed;
        (self.fs.counters().events.load(Relaxed), self.fs.counters().kept.load(Relaxed))
    }
}

impl Drop for ProjectsWatch {
    fn drop(&mut self) {
        self.fs.remove(self.id);
    }
}

/// The transcripts under `projects` written in the last [`SCAN_BACK`] before `now`, newest first
/// (the first scan's order: the current window is right first).
pub fn scan_list(projects: &Path, now: SystemTime) -> Vec<PathBuf> {
    let since = now.checked_sub(SCAN_BACK).unwrap_or(SystemTime::UNIX_EPOCH);
    let mut found: Vec<(SystemTime, PathBuf)> = Vec::new();
    let recent = |m: &std::fs::Metadata| m.modified().ok().filter(|t| *t >= since);
    let Ok(folders) = std::fs::read_dir(projects) else { return Vec::new() };
    for folder in folders.flatten() {
        if !folder.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(folder.path()) else { continue };
        for e in entries.flatten() {
            let Ok(t) = e.file_type() else { continue };
            let p = e.path();
            if t.is_file() && p.extension().is_some_and(|x| x == "jsonl") {
                if let Some(m) = e.metadata().ok().as_ref().and_then(recent) {
                    found.push((m, p));
                }
            } else if t.is_dir() {
                let subs = p.join("subagents");
                if !std::fs::metadata(&subs).ok().as_ref().is_some_and(|m| recent(m).is_some()) {
                    continue;
                }
                for s in std::fs::read_dir(&subs).into_iter().flatten().flatten() {
                    let name = s.file_name();
                    let is_child = name.to_str().and_then(crate::agents::claude::spy_watch::child_file).is_some_and(|(_, k)| k == crate::agents::claude::spy_watch::ChildFile::Transcript);
                    if is_child && let Some(m) = s.metadata().ok().as_ref().and_then(recent) {
                        found.push((m, s.path()));
                    }
                }
            }
        }
    }
    found.sort_by_key(|f| std::cmp::Reverse(f.0));
    found.into_iter().map(|(_, p)| p).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_transcript_is_a_main_file_or_a_childs_and_nothing_else() {
        assert_eq!(transcript_of(r"C--x\3f6c.jsonl"), Some("3f6c"));
        assert_eq!(transcript_of(r"C--x\3f6c\subagents\agent-a1.jsonl"), Some("3f6c"));
        assert_eq!(transcript_of(r"C--x\3f6c\subagents\agent-a1.meta.json"), None);
        assert_eq!(transcript_of(r"C--x\3f6c\tool-results\t.txt"), None);
        assert_eq!(transcript_of(r"C--x\3f6c.jsonl.tmp"), None);
        assert_eq!(transcript_of(r"C--x"), None);
        assert_eq!(transcript_of(r"C--x\3f6c\subagents\deeper\agent-a1.jsonl"), None);
    }
}
