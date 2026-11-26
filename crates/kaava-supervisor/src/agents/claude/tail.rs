//! The Spy's transcript tailer (the Spy plan, Task 2; C§3), read-only: a [`Tail`] per file follows
//! it by offset, and turns its new records into [`Event`]s.
//!
//! - **Read, then close.** Each read opens the file with `FILE_SHARE_READ | FILE_SHARE_WRITE |
//!   FILE_SHARE_DELETE`, reads from the offset to the end and closes it: no handle is kept between
//!   reads, so Claude's renames, moves and deletes never fail (gate A5).
//! - **Split on `\n` only** (a string may hold U+2028 or `\r`). A last line without `\n` is held,
//!   not parsed, until an append completes it. A file that shrank, or is another file now (its
//!   volume and file index changed), is read again from its start ([`Batch::restarted`]); a file
//!   moved with its identity (a worktree's exit) is read on from where it was.
//! - **A prefilter before JSON:** a line is parsed only if it holds one of [`NEEDLES`] (a byte
//!   search); a 300 KB `api-request-blob` line is skipped unparsed ([`Tail::parsed`] counts).
//! - **The first read of a big file** reads only its last [`FIRST_READ_MAX`] bytes, from the first
//!   `\n` in them (gate A6): what came before is the meta files' to tell (the plan's D1).
//! - Records of another conversation (another `sessionId`) are never events (L18).
//! - **Files written, for the collision radar** ([`FileEdit`], [`Batch::edits`]): each edit call's
//!   file, whole (not capped as a [`Event::ToolUse`] target is), with its record's `cwd`; and each
//!   `file-history-delta`'s `trackingPath` (Claude's backup of a file before it changes it).
//! - **Usage, for the quota forecaster** ([`Batch::usage`]): a line holding `"usage"` (or a fork's
//!   `"derived-from"`) is also given `usage::record`'s usage-only parse (ids, model, the token
//!   counts; nothing else is kept), and the bytes its whole lines span are said
//!   ([`Batch::usage_span`]), so the usage reader counts them without reading them again.
//! - **Prompts, for the composer's receipts** ([`Prompt`], [`Batch::prompts`]; the controller plan,
//!   M1.2): each `user` record's own text and each `queue-operation` enqueue's, as a hash
//!   ([`prompt_hash`]), never kept as text. Lines that may hold one pass [`PROMPT_NEEDLES`].
//! - **Build and test runs** ([`Batch::checks`]; the Spy plan, Task 11): a shell call naming a
//!   runner, and its end from its result ([`super::checks`]): counts and states, never the output.

use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::SystemTime,
};

use serde_json::Value;

use super::clock;

/// The most a first read takes of a file's end.
pub const FIRST_READ_MAX: u64 = 8 << 20;
/// A line longer than this is dropped unread (and so is everything up to its end).
pub const LINE_MAX: usize = 16 << 20;
/// How much of a command or path a tool call shows (the plan's D4: the first line, 80 characters).
pub const TARGET_CAP: usize = 80;

/// A line is parsed only if it holds one of these.
pub const NEEDLES: [&[u8]; 7] = [b"\"tool_use\"", b"\"tool_result\"", b"<task-notification>", b"\"compact_boundary\"", b"\"derived-from\"", b"\"TodoWrite\"", b"\"trackingPath\""];

/// A line may hold a prompt (a `user` record's own text, a queued one) only if it holds one of
/// these: a second list beside [`NEEDLES`], for the composer's receipts (compact JSON, as Claude
/// writes it, and the spaced JSON of hand-edited fixtures).
pub const PROMPT_NEEDLES: [&[u8]; 3] = [b"\"queue-operation\"", b"\"role\":\"user\"", b"\"role\": \"user\""];

/// A prompt a transcript records (see the module docs): its text's [`prompt_hash`], its record's
/// time, and whether it was queued (Claude was working: a `queue-operation` enqueue) rather than
/// taken at once (a `user` record).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Prompt {
    pub hash: u64,
    pub at: Option<u64>,
    pub queued: bool,
}

/// The hash a prompt's text is matched by (the composer's receipts): FNV-1a over the text with its
/// line ends made `\n` (Kaava's paste types each as a CR; Claude records `\n`) and its ends
/// trimmed. Stable across runs.
pub fn prompt_hash(text: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |b: u8| {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    };
    let mut cr = false;
    for &b in text.trim().as_bytes() {
        match b {
            b'\r' => eat(b'\n'),
            b'\n' if cr => {}
            _ => eat(b),
        }
        cr = b == b'\r';
    }
    h
}

/// The tools whose calls write the file they name.
pub const EDIT_TOOLS: [&str; 4] = ["Write", "Edit", "MultiEdit", "NotebookEdit"];

/// What a record tells the Spy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// A tool call: `target` is its command's first line or its file, capped ([`TARGET_CAP`]).
    ToolUse { id: String, name: String, target: Option<String>, sidechain: bool, at: Option<u64>, agent: Option<AgentCall>, todos: Option<Todos> },
    /// A tool call's result. `async_agent`: an `Agent` call launched in the background (its result
    /// says `status: "async_launched"` and names the agent). `agent`: the agent its result names,
    /// with its `status`, for a call that ran in the foreground.
    ToolResult { id: String, is_error: bool, interrupted: bool, sidechain: bool, at: Option<u64>, async_agent: Option<String>, agent: Option<(String, Option<String>)> },
    /// A background agent's end, as the lead was told (a `user` record `<task-notification>`):
    /// its `<task-id>`, `<tool-use-id>` and `<status>`.
    TaskNotification { task_id: String, tool_use_id: Option<String>, status: Option<String>, at: Option<u64> },
    /// `system` / `compact_boundary`.
    Compacted { at: Option<u64> },
}

/// An `Agent` call's own words: its `description` (capped) and `subagent_type`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentCall {
    pub description: Option<String>,
    pub subagent_type: Option<String>,
}

/// A `TodoWrite` call's list: how many items, and how many `completed`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Todos {
    pub done: u32,
    pub total: u32,
}

/// A file a record says is written (the collision radar's touch, the radar plan's §2.1): an edit
/// call's ([`EDIT_TOOLS`]), or a `file-history-delta`'s `trackingPath`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEdit {
    /// The edit call's id (its result names it); `None` for a `file-history-delta`, which has none.
    pub id: Option<String>,
    /// As recorded, whole: absolute, or relative to `cwd`.
    pub path: String,
    /// The record's own `cwd`, else the last one this file's records gave (a `file-history-delta`
    /// has none of its own).
    pub cwd: Option<String>,
    pub sidechain: bool,
    pub at: Option<u64>,
}

/// One read's events.
#[derive(Debug, Default)]
pub struct Batch {
    pub events: Vec<Event>,
    /// The files its records say are written, in order (see [`FileEdit`]).
    pub edits: Vec<FileEdit>,
    /// The prompts its records hold, in order (see [`Prompt`]); a sidechain's are not.
    pub prompts: Vec<Prompt>,
    /// The file was read again from its start (it shrank, or is another file now): what was known
    /// of it before is to be forgotten.
    pub restarted: bool,
    /// The usage records of its lines (the quota forecaster's), in order.
    pub usage: Vec<crate::usage::record::Record>,
    /// The bytes this read's whole lines span: from the start of the first to the end of the last
    /// (`None`: no whole line).
    pub usage_span: Option<(u64, u64)>,
    /// The build and test runs its records start or end, in order (see [`super::checks`]).
    pub checks: Vec<crate::checks::Run>,
}

/// Where a tail's records put the runs they start or end: its open shell calls, the batch's list,
/// and the conversation's `tool-results` folder (for a spilled output's summary).
struct RunSink<'a> {
    open: &'a mut super::checks::Open,
    out: &'a mut Vec<crate::checks::Run>,
    spill: Option<&'a Path>,
}

/// One file, followed by offset (see the module docs).
#[derive(Debug)]
pub struct Tail {
    path: PathBuf,
    session: String,
    offset: u64,
    carry: Vec<u8>,
    /// The bytes up to the next `\n` are part of a line not read whole (a cut first read, a line
    /// past [`LINE_MAX`]): dropped.
    skipping: bool,
    identity: Option<(u32, u64)>,
    seen: Option<(u64, SystemTime)>,
    /// The last `cwd` a parsed record gave (a `file-history-delta`'s relative path is to it).
    cwd: Option<String>,
    /// Opens (each read is one), lines parsed as JSON, and bytes read: tests' counters.
    pub reads: u64,
    pub parsed: u64,
    pub bytes: u64,
    /// Lines given the usage-only parse (a test's counter).
    pub usage_parsed: u64,
    /// Its shell calls naming a runner, awaiting their result.
    open_checks: super::checks::Open,
}

impl Tail {
    /// The file at `path`, of conversation `session`, not read yet.
    pub fn new(path: PathBuf, session: &str) -> Self {
        Self { path, session: session.to_owned(), offset: 0, carry: Vec::new(), skipping: false, identity: None, seen: None, cwd: None, reads: 0, parsed: 0, bytes: 0, usage_parsed: 0, open_checks: super::checks::Open::default() }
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
        let now = std::fs::metadata(&self.path).ok().map(|m| (m.len(), m.modified().unwrap_or(SystemTime::UNIX_EPOCH)));
        now.is_some() && now != self.seen
    }

    /// The file's volume serial number and file index at its last read.
    pub fn identity(&self) -> Option<(u32, u64)> {
        self.identity
    }

    /// The file exists.
    pub fn exists(&self) -> bool {
        self.path.is_file()
    }

    /// Reads what was added since the last read (see the module docs).
    pub fn read(&mut self) -> io::Result<Batch> {
        let mut f = open_shared(&self.path)?;
        self.reads += 1;
        let meta = f.metadata()?;
        let len = meta.len();
        let identity = file_identity(&f);
        let mut batch = Batch::default();
        let first = self.identity.is_none() && self.offset == 0;
        if !first && (identity != self.identity || len < self.offset) {
            // Another file under this name, or one that shrank: from its start.
            self.offset = 0;
            self.carry.clear();
            self.skipping = false;
            self.cwd = None;
            self.open_checks.clear();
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

    /// Splits `bytes` (what follows the carried partial line) into lines and parses the ones that
    /// pass the prefilter.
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
        if crate::usage::record::wanted(line) {
            self.usage_parsed += 1;
            if let Some(r) = crate::usage::record::parse(line) {
                out.usage.push(r);
            }
        }
        if !wanted(line) {
            return;
        }
        self.parsed += 1;
        let spill = spill_dir(&self.path);
        let mut sink = RunSink { open: &mut self.open_checks, out: &mut out.checks, spill: spill.as_deref() };
        parse_line(line, &self.session, &mut out.events, &mut out.edits, &mut out.prompts, &mut self.cwd, Some(&mut sink));
    }
}

/// The conversation's `tool-results` folder, where a long output spills: `<id>\tool-results` beside
/// the lead's `<id>.jsonl`, or above a subagent's `<id>\subagents\agent-<x>.jsonl`.
fn spill_dir(transcript: &Path) -> Option<PathBuf> {
    let parent = transcript.parent()?;
    let conv = if parent.file_name().is_some_and(|n| n.eq_ignore_ascii_case("subagents")) { parent.parent()?.to_path_buf() } else { transcript.with_extension("") };
    Some(conv.join("tool-results"))
}

/// The build and test runs in `bytes`' whole records (as a [`Tail`] reads them from the file's
/// start), with `spill` as the conversation's `tool-results` folder: for tests.
pub fn runs(bytes: &[u8], session: &str, spill: Option<&Path>) -> Vec<crate::checks::Run> {
    let (mut events, mut edits, mut cwd, mut open, mut out) = (Vec::new(), Vec::new(), None, super::checks::Open::default(), Vec::new());
    let end = memchr::memrchr(b'\n', bytes).map_or(0, |i| i + 1);
    for line in bytes[..end].split(|&b| b == b'\n').filter(|l| !l.is_empty() && wanted(l)) {
        let mut sink = RunSink { open: &mut open, out: &mut out, spill };
        parse_line(line, session, &mut events, &mut edits, &mut Vec::new(), &mut cwd, Some(&mut sink));
    }
    out
}

/// Whether a line holds one of [`NEEDLES`] and is not an `api-request*` record (the system prompt,
/// tools and history Claude sends each turn: hundreds of KB that quote earlier notifications and
/// calls; its `type` comes in its first 100 bytes, as in every one of 61 136 such lines read for the
/// Spy plan's Task 1).
pub fn wanted(line: &[u8]) -> bool {
    let head = &line[..line.len().min(100)];
    memchr::memmem::find(head, b"\"api-request").is_none() && NEEDLES.iter().chain(PROMPT_NEEDLES.iter()).any(|n| memchr::memmem::find(line, n).is_some())
}

/// Opens `path` for reading, read-only, with every share flag (`FILE_SHARE_READ | FILE_SHARE_WRITE |
/// FILE_SHARE_DELETE`: Rust's own default on Windows, which `File::open` uses), so that Claude may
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

/// The events of whole records in `bytes` (every line ends with `\n`; a last line without one is
/// left out), as a [`Tail`] would read them from the file's start: for tests and the brief's kind.
pub fn events(bytes: &[u8], session: &str) -> Vec<Event> {
    let mut out = Vec::new();
    let end = memchr::memrchr(b'\n', bytes).map_or(0, |i| i + 1);
    for line in bytes[..end].split(|&b| b == b'\n').filter(|l| !l.is_empty() && wanted(l)) {
        parse_record(line, session, &mut out);
    }
    out
}

fn text(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(str::to_owned)
}

/// The files edited in `bytes`' whole records (as [`events`] reads them), for tests: each with the
/// `cwd` it would be resolved against.
pub fn file_edits(bytes: &[u8], session: &str) -> Vec<FileEdit> {
    let (mut events, mut edits, mut cwd) = (Vec::new(), Vec::new(), None);
    let end = memchr::memrchr(b'\n', bytes).map_or(0, |i| i + 1);
    for line in bytes[..end].split(|&b| b == b'\n').filter(|l| !l.is_empty() && wanted(l)) {
        parse_line(line, session, &mut events, &mut edits, &mut Vec::new(), &mut cwd, None);
    }
    edits
}

/// The record in `line`, of conversation `session`, as events (none if it is not JSON, or is
/// another conversation's).
pub fn parse_record(line: &[u8], session: &str, out: &mut Vec<Event>) {
    parse_line(line, session, out, &mut Vec::new(), &mut Vec::new(), &mut None, None);
}

/// The prompts in `bytes`' whole records (as [`events`] reads them), for tests.
pub fn prompts(bytes: &[u8], session: &str) -> Vec<Prompt> {
    let (mut events, mut edits, mut prompts, mut cwd) = (Vec::new(), Vec::new(), Vec::new(), None);
    let end = memchr::memrchr(b'\n', bytes).map_or(0, |i| i + 1);
    for line in bytes[..end].split(|&b| b == b'\n').filter(|l| !l.is_empty() && wanted(l)) {
        parse_line(line, session, &mut events, &mut edits, &mut prompts, &mut cwd, None);
    }
    prompts
}

/// [`parse_record`], and the files it says are written into `edits`; `cwd`: the last `cwd` the
/// file's records gave, kept up to date; `runs`: where its build and test runs go, if anywhere.
#[allow(clippy::too_many_arguments)]
fn parse_line(line: &[u8], session: &str, out: &mut Vec<Event>, edits: &mut Vec<FileEdit>, prompts: &mut Vec<Prompt>, cwd: &mut Option<String>, mut runs: Option<&mut RunSink<'_>>) {
    let Ok(r) = serde_json::from_slice::<Value>(line) else { return };
    let before = out.len();
    if r.get("sessionId").and_then(Value::as_str).is_some_and(|s| s != session) {
        return;
    }
    if let Some(c) = r.get("cwd").and_then(Value::as_str).filter(|c| !c.is_empty() && c.len() <= crate::radar::path_key::PATH_MAX)
        && cwd.as_deref() != Some(c)
    {
        *cwd = Some(c.to_owned());
    }
    let at = r.get("timestamp").and_then(Value::as_str).and_then(clock::parse);
    let sidechain = r.get("isSidechain").and_then(Value::as_bool).unwrap_or(false);
    match r.get("type").and_then(Value::as_str) {
        Some("assistant") => {
            for c in blocks(&r) {
                if c.get("type").and_then(Value::as_str) != Some("tool_use") {
                    continue;
                }
                let (Some(id), Some(name)) = (text(c, "id"), text(c, "name")) else { continue };
                let input = c.get("input").unwrap_or(&Value::Null);
                let agent = matches!(name.as_str(), "Agent" | "Task").then(|| AgentCall { description: text(input, "description").map(|d| cap_line(&d)), subagent_type: text(input, "subagent_type").map(|d| cap_line(&d)) });
                let todos = (name == "TodoWrite").then(|| todo_counts(input)).flatten();
                if EDIT_TOOLS.contains(&name.as_str())
                    && let Some(path) = edit_path(&name, input)
                {
                    edits.push(FileEdit { id: Some(id.clone()), path, cwd: cwd.clone(), sidechain, at });
                }
                if let Some(s) = runs.as_deref_mut() {
                    s.open.tool_use(&id, &name, input, cwd.as_deref(), at, s.out);
                }
                out.push(Event::ToolUse { target: target(&name, input), id, name, sidechain, at, agent, todos });
            }
        }
        Some("user") => {
            let mut any = false;
            for c in blocks(&r) {
                if c.get("type").and_then(Value::as_str) != Some("tool_result") {
                    continue;
                }
                let Some(id) = text(c, "tool_use_id") else { continue };
                any = true;
                let tur = r.get("toolUseResult").filter(|t| t.is_object());
                let status = tur.and_then(|t| text(t, "status"));
                let agent_id = tur.and_then(|t| text(t, "agentId"));
                let async_agent = agent_id.clone().filter(|_| status.as_deref() == Some("async_launched"));
                let agent = agent_id.filter(|_| status.as_deref() != Some("async_launched")).map(|a| (a, status.clone()));
                if let Some(s) = runs.as_deref_mut() {
                    s.open.tool_result(&id, c, &r, at, s.spill, s.out);
                }
                out.push(Event::ToolResult {
                    id,
                    is_error: c.get("is_error").and_then(Value::as_bool).unwrap_or(false),
                    interrupted: r.get("toolDenialKind").and_then(Value::as_str) == Some("interrupted"),
                    sidechain,
                    at,
                    async_agent,
                    agent,
                });
            }
            if !any && let Some(s) = content_text(&r) {
                // The user's own prompt (not Claude's meta record: a command's caveat, a compact
                // summary), for the composer's receipts.
                if !sidechain && r.get("isMeta").and_then(Value::as_bool) != Some(true) && r.get("isCompactSummary").and_then(Value::as_bool) != Some(true) {
                    prompts.push(Prompt { hash: prompt_hash(&s), at, queued: false });
                }
                notifications(&s, at, out);
            }
        }
        Some("system") if r.get("subtype").and_then(Value::as_str) == Some("compact_boundary") => out.push(Event::Compacted { at }),
        Some("file-history-delta") => {
            if let Some(path) = r.get("trackingPath").and_then(Value::as_str).filter(|p| !p.is_empty() && p.len() <= crate::radar::path_key::PATH_MAX) {
                edits.push(FileEdit { id: None, path: path.to_owned(), cwd: cwd.clone(), sidechain, at });
            }
        }
        // How Claude Code 2.1.330 mostly hands a background task's end to the lead (Task 1's shapes): a
        // queued command, and its queue entry.
        Some("attachment") => {
            if let Some(a) = r.get("attachment").filter(|a| a.get("type").and_then(Value::as_str) == Some("queued_command"))
                && let Some(p) = a.get("prompt").and_then(Value::as_str)
            {
                notifications(p, at, out);
            }
        }
        Some("queue-operation") if r.get("operation").and_then(Value::as_str) == Some("enqueue") => {
            if let Some(c) = r.get("content").and_then(Value::as_str) {
                if !sidechain {
                    prompts.push(Prompt { hash: prompt_hash(c), at, queued: true });
                }
                notifications(c, at, out);
            }
        }
        _ => {}
    }
    // A background run's end is a notification naming its call.
    if let Some(s) = runs {
        for e in &out[before..] {
            if let Event::TaskNotification { tool_use_id, status, at, .. } = e {
                s.open.notification(tool_use_id.as_deref(), status.as_deref(), *at, s.out);
            }
        }
    }
}

fn blocks(r: &Value) -> &[Value] {
    match r.get("message").and_then(|m| m.get("content")) {
        Some(Value::Array(a)) => a,
        _ => &[],
    }
}

fn content_text(r: &Value) -> Option<String> {
    match r.get("message").and_then(|m| m.get("content")) {
        Some(Value::String(s)) => Some(s.clone()),
        Some(Value::Array(a)) => {
            let t: Vec<&str> = a.iter().filter(|c| c.get("type").and_then(Value::as_str) == Some("text")).filter_map(|c| c.get("text").and_then(Value::as_str)).collect();
            (!t.is_empty()).then(|| t.join("\n"))
        }
        _ => None,
    }
}

/// The `<task-notification>`s that start a user record's text.
fn notifications(s: &str, at: Option<u64>, out: &mut Vec<Event>) {
    if !s.trim_start().starts_with("<task-notification>") {
        return;
    }
    for note in s.split("<task-notification>").skip(1) {
        let body = note.split("</task-notification>").next().unwrap_or(note);
        // A tag counts only whole (opened and closed): a cut one is not guessed at.
        let tag = |t: &str| body.split_once(&format!("<{t}>")).and_then(|(_, r)| r.split_once(&format!("</{t}>"))).map(|(v, _)| v.trim().to_owned()).filter(|v| !v.is_empty() && v.len() <= 64);
        if let Some(task_id) = tag("task-id") {
            out.push(Event::TaskNotification { task_id, tool_use_id: tag("tool-use-id"), status: tag("status"), at });
        }
    }
}

/// What a tool call works on, as the rail shows it: a command's first line, a file, a pattern.
fn target(name: &str, input: &Value) -> Option<String> {
    let keys: &[&str] = match name {
        "Bash" | "PowerShell" => &["command"],
        "Read" | "Write" | "Edit" | "MultiEdit" => &["file_path"],
        "NotebookEdit" => &["notebook_path", "file_path"],
        "Grep" | "Glob" => &["pattern"],
        "WebFetch" => &["url"],
        "WebSearch" => &["query"],
        "Agent" | "Task" => &["description"],
        _ => &["file_path", "command", "description"],
    };
    keys.iter().find_map(|k| text(input, k)).map(|t| cap_line(&t)).filter(|t| !t.is_empty())
}

/// The file an edit call writes, whole: `file_path` (a notebook's `notebook_path` first).
fn edit_path(name: &str, input: &Value) -> Option<String> {
    let keys: &[&str] = if name == "NotebookEdit" { &["notebook_path", "file_path"] } else { &["file_path"] };
    keys.iter().find_map(|k| input.get(*k).and_then(Value::as_str)).filter(|p| !p.is_empty() && p.len() <= crate::radar::path_key::PATH_MAX).map(str::to_owned)
}

/// `s`'s first line, capped at [`TARGET_CAP`] characters (the last one `…` when cut).
pub fn cap_line(s: &str) -> String {
    let line = s.trim_start().lines().next().unwrap_or("").trim_end();
    match line.char_indices().nth(TARGET_CAP) {
        Some(_) => {
            let at = line.char_indices().nth(TARGET_CAP - 1).map_or(line.len(), |(i, _)| i);
            format!("{}…", &line[..at])
        }
        None => line.to_owned(),
    }
}

fn todo_counts(input: &Value) -> Option<Todos> {
    let items = input.get("todos")?.as_array()?;
    let done = items.iter().filter(|t| t.get("status").and_then(Value::as_str) == Some("completed")).count();
    Some(Todos { done: u32::try_from(done).ok()?, total: u32::try_from(items.len()).ok()? })
}

#[cfg(test)]
mod tests {
    use super::*;

    const G: &str = "12defb8e-6b59-489a-a48b-d928938494d6";

    fn fixture(name: &str) -> Vec<u8> {
        std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude-sessions").join(name)).unwrap()
    }

    /// What Claude does to its files while one is open here: appends to it, renames another over it,
    /// moves it, deletes it. None of it fails.
    #[test]
    fn a_shared_open_never_stops_a_rename_or_a_delete() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let (p, q, tmp) = (dir.path().join("t.jsonl"), dir.path().join("moved.jsonl"), dir.path().join("t.tmp"));
        std::fs::write(&p, b"one\n").unwrap();
        let held = open_shared(&p).unwrap();
        std::fs::OpenOptions::new().append(true).open(&p).unwrap().write_all(b"two\n").expect("an append while open");
        std::fs::write(&tmp, b"new\n").unwrap();
        std::fs::rename(&tmp, &p).expect("a rename over it while open");
        let held2 = open_shared(&p).unwrap();
        std::fs::rename(&p, &q).expect("a move while open");
        std::fs::remove_file(&q).expect("a delete while open");
        drop((held, held2));
    }

    #[test]
    fn a_target_is_a_first_line_of_80_characters_at_most() {
        assert_eq!(cap_line("cargo test\nsecret line"), "cargo test");
        let long = "x".repeat(TARGET_CAP);
        assert_eq!(cap_line(&long), long, "exactly 80: whole");
        let over = format!("{long}y");
        let c = cap_line(&over);
        assert_eq!(c.chars().count(), TARGET_CAP, "81: cut to 80 with its mark");
        assert!(c.ends_with('…'));
        assert_eq!(cap_line("  \n"), "");
    }

    #[test]
    fn the_worktree_fixture_gives_its_calls_results_notification_and_compaction_in_order() {
        let ev = events(&fixture("worktree-subagent-compact-relocated.jsonl"), G);
        let kinds: Vec<String> = ev
            .iter()
            .map(|e| match e {
                Event::ToolUse { name, .. } => format!("use {name}"),
                Event::ToolResult { async_agent: Some(a), .. } => format!("launched {a}"),
                Event::ToolResult { .. } => "result".into(),
                Event::TaskNotification { task_id, .. } => format!("note {task_id}"),
                Event::Compacted { .. } => "compacted".into(),
            })
            .collect();
        assert_eq!(kinds, ["use Write", "use Agent", "result", "launched a8f8f27e2f359095d", "note a8f8f27e2f359095d", "compacted"]);
        let Event::ToolUse { target, agent, at, .. } = &ev[1] else { unreachable!() };
        assert_eq!(target.as_deref(), Some("Answer 2+2 in one word"));
        assert_eq!(agent.as_ref().and_then(|a| a.subagent_type.as_deref()), Some("general-purpose"));
        assert_eq!(*at, clock::parse("2026-11-25T04:05:41.470Z"));
        let Event::TaskNotification { tool_use_id, .. } = &ev[4] else { unreachable!() };
        assert_eq!(tool_use_id.as_deref(), None, "the fixture's notification is cut before its tool-use-id closes");
    }

    #[test]
    fn another_conversations_records_are_never_events() {
        assert!(events(&fixture("worktree-subagent-compact-relocated.jsonl"), "475f712f-ca6b-429a-b5e9-acf779222fa9").is_empty());
        assert!(events(&fixture("plugin-sdk-noise.jsonl"), G).is_empty());
    }

    #[test]
    fn a_sidechain_call_and_an_interrupted_result() {
        let ev = events(&fixture("subagent-sidechain.jsonl"), G);
        assert!(matches!(&ev[0], Event::ToolUse { name, sidechain: true, .. } if name == "SubagentHandback"));
        assert!(matches!(&ev[1], Event::ToolResult { sidechain: true, is_error: false, .. }));
        let ev = events(&fixture("resumed-after-kill.jsonl"), "475f712f-ca6b-429a-b5e9-acf779222fa9");
        assert!(matches!(&ev[0], Event::ToolResult { interrupted: true, is_error: true, .. }), "{ev:?}");
    }
}
