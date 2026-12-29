//! Claude's record parser (the adapters plan, Task A2; the Spy plan, Task 2; C§3): what a line of
//! a Claude transcript means, as neutral events ([`crate::agents::record`]), read by the neutral
//! tailer ([`crate::agents::tail::Tail`]). Moved here from `tail.rs`, unchanged; `tail.rs` keeps
//! every old name.
//!
//! - **A prefilter before JSON:** a line is parsed only if it holds one of [`NEEDLES`] (a byte
//!   search); a 300 KB `api-request-blob` line is skipped unparsed (the tail's `parsed` counts).
//! - Records of another conversation (another `sessionId`) are never events (L18).
//! - **Files written, for the collision radar** ([`FileEdit`], `Batch::edits`): each edit call's
//!   file, whole (not capped as an [`Event::ToolUse`] target is), with its record's `cwd`; and each
//!   `file-history-delta`'s `trackingPath` (Claude's backup of a file before it changes it).
//! - **Usage, for the quota forecaster** (`Batch::usage`): a line holding `"usage"` (or a fork's
//!   `"derived-from"`) is also given `usage::record`'s usage-only parse (ids, model, the token
//!   counts; nothing else is kept), and the bytes its whole lines span are said
//!   (`Batch::usage_span`), so the usage reader counts them without reading them again.
//! - **Prompts, for the composer's receipts** ([`Prompt`], `Batch::prompts`; the controller plan,
//!   M1.2): each `user` record's own text and each `queue-operation` enqueue's, as a hash
//!   ([`Prompt::of`]: a `<pasted_content>` block hashed as its text), never kept as text. Lines that may hold one pass [`PROMPT_NEEDLES`].
//! - **Build and test runs** (`Batch::checks`; the Spy plan, Task 11): a shell call naming a
//!   runner, and its end from its result ([`super::checks`]): counts and states, never the output.

use std::path::{Path, PathBuf};

use serde_json::Value;

use super::clock;
use crate::agents::{
    record::{AgentCall, Batch, Event, FileEdit, Prompt, Todos, cap_line},
    tail::{Parsed, RecordParser, Tail},
};

/// A line is parsed only if it holds one of these.
pub const NEEDLES: [&[u8]; 7] = [b"\"tool_use\"", b"\"tool_result\"", b"<task-notification>", b"\"compact_boundary\"", b"\"derived-from\"", b"\"TodoWrite\"", b"\"trackingPath\""];

/// A line may hold a prompt (a `user` record's own text, a queued one) only if it holds one of
/// these: a second list beside [`NEEDLES`], for the composer's receipts (compact JSON, as Claude
/// writes it, and the spaced JSON of hand-edited fixtures).
pub const PROMPT_NEEDLES: [&[u8]; 3] = [b"\"queue-operation\"", b"\"role\":\"user\"", b"\"role\": \"user\""];

/// A `permission-mode` record (the shown permission mode, the controller plan, M2.9) holds this; it
/// holds none of [`NEEDLES`], so it is read on its own ([`mode_record`]), outside the tail's parsed
/// lines. A user record's `permissionMode` comes with its own parse.
pub const MODE_NEEDLE: &[u8] = b"\"permissionMode\"";

/// The tools whose calls write the file they name.
pub const EDIT_TOOLS: [&str; 4] = ["Write", "Edit", "MultiEdit", "NotebookEdit"];

/// Claude's parser for one transcript of conversation `session`: what its lines carry from one to
/// the next (the last `cwd`, its open shell calls).
#[derive(Debug)]
pub struct ClaudeRecords {
    session: String,
    /// The last `cwd` a parsed record gave (a `file-history-delta`'s relative path is to it).
    cwd: Option<String>,
    /// Its shell calls naming a runner, awaiting their result.
    open_checks: super::checks::Open,
}

impl ClaudeRecords {
    pub fn new(session: &str) -> Self {
        Self { session: session.to_owned(), cwd: None, open_checks: super::checks::Open::default() }
    }
}

impl RecordParser for ClaudeRecords {
    fn line(&mut self, file: &Path, line: &[u8], out: &mut Batch) -> Parsed {
        let mut p = Parsed { usage: crate::usage::record::wanted(line), ..Parsed::default() };
        if !wanted(line) {
            if p.usage {
                let (usage, model) = crate::usage::record::parse_with_model(line, &self.session);
                out.usage.extend(usage);
                out.model = model.or(out.model.take());
            }
            if let Some(m) = mode_record(line, &self.session) {
                out.permission_mode = Some(m);
            }
            return p;
        }
        p.records = true;
        // Parsed once: a call's line that also carries usage (every assistant record does) gives
        // its usage from the same parse (U1, A1).
        let Ok(r) = serde_json::from_slice::<Value>(line) else { return p };
        if p.usage {
            let (usage, model) = crate::usage::record::from_value(&r, &self.session);
            out.usage.extend(usage);
            out.model = model.or(out.model.take());
        }
        let spill = spill_dir(file);
        let mut sink = RunSink { open: &mut self.open_checks, out: &mut out.checks, spill: spill.as_deref() };
        if let Some(mode) = parse_value(&r, &self.session, &mut out.events, &mut out.edits, &mut out.prompts, &mut self.cwd, Some(&mut sink)) {
            out.permission_mode = Some(mode);
        }
        p
    }

    fn restart(&mut self) {
        self.cwd = None;
        self.open_checks.clear();
    }
}

impl Tail {
    /// The Claude transcript at `path`, of conversation `session`, not read yet: a tail with
    /// Claude's parser ([`ClaudeRecords`]).
    pub fn new(path: PathBuf, session: &str) -> Self {
        Tail::with_parser(path, Box::new(ClaudeRecords::new(session)))
    }
}

/// Where a tail's records put the runs they start or end: its open shell calls, the batch's list,
/// and the conversation's `tool-results` folder (for a spilled output's summary).
struct RunSink<'a> {
    open: &'a mut super::checks::Open,
    out: &'a mut Vec<crate::checks::Run>,
    spill: Option<&'a Path>,
}

/// The conversation's `tool-results` folder, where a long output spills: `<id>\tool-results` beside
/// the lead's `<id>.jsonl`, or above a subagent's `<id>\subagents\agent-<x>.jsonl`.
pub(super) fn spill_dir(transcript: &Path) -> Option<PathBuf> {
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
/// Returns the permission mode the record names, if it names one (a `permission-mode` record, or
/// a user record of the lead's own; M2.9).
#[allow(clippy::too_many_arguments)]
fn parse_line(line: &[u8], session: &str, out: &mut Vec<Event>, edits: &mut Vec<FileEdit>, prompts: &mut Vec<Prompt>, cwd: &mut Option<String>, runs: Option<&mut RunSink<'_>>) -> Option<String> {
    let Ok(r) = serde_json::from_slice::<Value>(line) else { return None };
    parse_value(&r, session, out, edits, prompts, cwd, runs)
}

/// [`parse_line`] of a line already parsed (`r`).
#[allow(clippy::too_many_arguments)]
fn parse_value(r: &Value, session: &str, out: &mut Vec<Event>, edits: &mut Vec<FileEdit>, prompts: &mut Vec<Prompt>, cwd: &mut Option<String>, mut runs: Option<&mut RunSink<'_>>) -> Option<String> {
    let before = out.len();
    if r.get("sessionId").and_then(Value::as_str).is_some_and(|s| s != session) {
        return None;
    }
    if let Some(c) = r.get("cwd").and_then(Value::as_str).filter(|c| !c.is_empty() && c.len() <= crate::radar::path_key::PATH_MAX)
        && cwd.as_deref() != Some(c)
    {
        *cwd = Some(c.to_owned());
    }
    let at = r.get("timestamp").and_then(Value::as_str).and_then(clock::parse);
    let sidechain = r.get("isSidechain").and_then(Value::as_bool).unwrap_or(false);
    let mode = match r.get("type").and_then(Value::as_str) {
        Some("permission-mode" | "user") if !sidechain => r.get("permissionMode").and_then(Value::as_str).filter(|m| !m.is_empty() && m.len() <= 64).map(str::to_owned),
        _ => None,
    };
    match r.get("type").and_then(Value::as_str) {
        Some("assistant") => {
            for c in blocks(r) {
                if c.get("type").and_then(Value::as_str) != Some("tool_use") {
                    continue;
                }
                let (Some(id), Some(name)) = (text(c, "id"), text(c, "name")) else { continue };
                let input = c.get("input").unwrap_or(&Value::Null);
                let agent = matches!(name.as_str(), "Agent" | "Task").then(|| AgentCall { description: text(input, "description").map(|d| cap_line(&d)), subagent_type: text(input, "subagent_type").map(|d| cap_line(&d)), goal: text(input, "prompt").and_then(|p| crate::agents::record::goal_of(&p)) });
                let todos = (name == "TodoWrite").then(|| todo_counts(input)).flatten();
                if EDIT_TOOLS.contains(&name.as_str())
                    && let Some(path) = edit_path(&name, input)
                {
                    edits.push(FileEdit { id: Some(id.clone()), path, cwd: cwd.clone(), sidechain, at });
                }
                if let Some(s) = runs.as_deref_mut() {
                    s.open.tool_use(&id, &name, input, cwd.as_deref(), at, s.out);
                }
                let target = target(&name, input);
                let background = (matches!(name.as_str(), "Bash" | "PowerShell") && flag(input, "run_in_background")).then(|| text(input, "description").map(|d| cap_line(&d)).filter(|d| !d.is_empty()).or_else(|| target.clone()).unwrap_or_else(|| name.clone()));
                out.push(Event::ToolUse { target, id, name, sidechain, at, agent, todos, background });
            }
        }
        Some("user") => {
            let mut any = false;
            for c in blocks(r) {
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
                    s.open.tool_result(&id, c, r, at, s.spill, s.out);
                }
                out.push(Event::ToolResult {
                    id,
                    is_error: c.get("is_error").and_then(Value::as_bool).unwrap_or(false),
                    interrupted: r.get("toolDenialKind").and_then(Value::as_str) == Some("interrupted"),
                    sidechain,
                    at,
                    async_agent,
                    agent,
                    background_task: tur.and_then(|t| text(t, "backgroundTaskId")).filter(|t| t.len() <= 64),
                });
            }
            if !any && let Some(s) = content_text(r) {
                // The user's own prompt (not Claude's meta record: a command's caveat, a compact
                // summary), for the composer's receipts.
                if !sidechain && r.get("isMeta").and_then(Value::as_bool) != Some(true) && r.get("isCompactSummary").and_then(Value::as_bool) != Some(true) {
                    prompts.push(Prompt::of(&s, at, false));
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
                    prompts.push(Prompt::of(c, at, true));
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
    mode
}

/// A `permission-mode` record's mode (a line the prefilter passes no other way: small, and parsed
/// only when it says it is one in its first 100 bytes), of conversation `session`.
pub fn mode_record(line: &[u8], session: &str) -> Option<String> {
    let head = &line[..line.len().min(100)];
    if memchr::memmem::find(head, b"permission-mode").is_none() || memchr::memmem::find(line, MODE_NEEDLE).is_none() {
        return None;
    }
    let r: Value = serde_json::from_slice(line).ok()?;
    if r.get("type").and_then(Value::as_str) != Some("permission-mode") || r.get("sessionId").and_then(Value::as_str).is_some_and(|s| s != session) || r.get("isSidechain").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    r.get("permissionMode").and_then(Value::as_str).filter(|m| !m.is_empty() && m.len() <= 64).map(str::to_owned)
}

/// The permission mode `bytes`' whole records name last (as a [`Tail`] reads them), for tests.
pub fn permission_mode(bytes: &[u8], session: &str) -> Option<String> {
    let (mut events, mut edits, mut prompts, mut cwd, mut mode) = (Vec::new(), Vec::new(), Vec::new(), None, None);
    let end = memchr::memrchr(b'\n', bytes).map_or(0, |i| i + 1);
    for line in bytes[..end].split(|&b| b == b'\n').filter(|l| !l.is_empty()) {
        let m = if wanted(line) { parse_line(line, session, &mut events, &mut edits, &mut prompts, &mut cwd, None) } else { mode_record(line, session) };
        if m.is_some() {
            mode = m;
        }
    }
    mode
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
pub(super) fn notifications(s: &str, at: Option<u64>, out: &mut Vec<Event>) {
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

/// A flag of a call's input: `true`, or the string `"true"`.
fn flag(input: &Value, key: &str) -> bool {
    match input.get(key) {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => s.eq_ignore_ascii_case("true"),
        _ => false,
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

fn todo_counts(input: &Value) -> Option<Todos> {
    let items = input.get("todos")?.as_array()?;
    let done = items.iter().filter(|t| t.get("status").and_then(Value::as_str) == Some("completed")).count();
    Some(Todos { done: u32::try_from(done).ok()?, total: u32::try_from(items.len()).ok()? })
}
