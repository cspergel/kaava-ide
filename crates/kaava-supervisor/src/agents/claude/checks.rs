//! Build and test runs in a Claude transcript (the Spy plan, Task 11), read-only, from the records
//! the tailer already parses: a `Bash` or `PowerShell` call whose command [`crate::checks::classify`]
//! names a runner is a run from its `tool_use`; its `tool_result` ends it.
//!
//! - **The exit** (the Spy plan's Task 1 shapes: no exit code field exists): `is_error: false` is a
//!   success; `is_error: true` with an `Exit code N` first line a failure; anything else (an
//!   interruption, a time-out, an error that is no exit) unknown.
//! - **The output**, for the runners' summary lines: the result's content, its last
//!   [`OUTPUT_TAIL`] bytes; when it spilled (`<persisted-output>`), the tail of the conversation's
//!   own `tool-results\<id>.txt`, opened shared and closed at once (never a path the record names).
//!   It is read for counts and dropped: no output text is kept.
//! - **In the background** (`run_in_background`): running until the `<task-notification>` that
//!   names its call (`failed` is a failure; `completed` and `killed` say nothing of the tests).

use std::{
    collections::VecDeque,
    io::{Read, Seek, SeekFrom},
    path::Path,
};

use serde_json::Value;

use crate::agents::{record::cap_line, tail::open_shared};
use crate::checks::{CheckState, Exit, Found, Outcome, Run, classify, outcome};

/// The shell calls awaiting a result a tail keeps (a result never written can't grow it).
pub const OPEN_MAX: usize = 32;
/// The most of a run's output read for its summary: its end.
pub const OUTPUT_TAIL: usize = 64 << 10;

/// A run whose result hasn't come.
#[derive(Debug)]
struct Call {
    id: String,
    found: Vec<Found>,
    command: String,
    cwd: Option<String>,
    at: Option<u64>,
    background: bool,
}

impl Call {
    fn runs(&self, ended: Option<u64>, exit: Option<Exit>, output: &str, out: &mut Vec<Run>) {
        for f in &self.found {
            let o = match exit {
                Some(e) => outcome(f, e, output),
                None => Outcome { state: CheckState::Running, passed: None, failed: None, total: None },
            };
            out.push(Run { call: self.id.clone(), kind: f.kind, runner: f.runner.clone(), command: self.command.clone(), cwd: self.cwd.clone(), started: self.at, ended, outcome: o });
        }
    }
}

/// One transcript's runs awaiting their result (see the module docs).
#[derive(Debug, Default)]
pub struct Open {
    calls: VecDeque<Call>,
}

impl Open {
    /// Forget every open call (the file is read again from its start).
    pub fn clear(&mut self) {
        self.calls.clear();
    }

    /// A tool call: a run, if it is a shell call naming a runner.
    pub fn tool_use(&mut self, id: &str, name: &str, input: &Value, cwd: Option<&str>, at: Option<u64>, out: &mut Vec<Run>) {
        if !matches!(name, "Bash" | "PowerShell") {
            return;
        }
        let Some(command) = input.get("command").and_then(Value::as_str) else { return };
        let found = classify(command);
        if found.is_empty() {
            return;
        }
        let background = match input.get("run_in_background") {
            Some(Value::Bool(b)) => *b,
            Some(Value::String(s)) => s.eq_ignore_ascii_case("true"),
            _ => false,
        };
        let call = Call { id: id.to_owned(), found, command: cap_line(command), cwd: cwd.map(str::to_owned), at, background };
        call.runs(None, None, "", out);
        self.calls.retain(|c| c.id != id);
        self.calls.push_back(call);
        if self.calls.len() > OPEN_MAX {
            self.calls.pop_front();
        }
    }

    /// Tool call `id`'s result (`block`, the `tool_result`; `record`, its `user` record): its runs'
    /// end, unless it was only launched in the background. `spill`: the conversation's
    /// `tool-results` folder.
    pub fn tool_result(&mut self, id: &str, block: &Value, record: &Value, at: Option<u64>, spill: Option<&Path>, out: &mut Vec<Run>) {
        let Some(i) = self.calls.iter().position(|c| c.id == id) else { return };
        let tur = record.get("toolUseResult");
        if self.calls[i].background && tur.and_then(|t| t.get("backgroundTaskId")).is_some() {
            return; // launched: its end comes as a notification
        }
        let Some(call) = self.calls.remove(i) else { return };
        let content = content(block);
        let output = if content.trim_start().starts_with("<persisted-output>") { spilled(spill, id).unwrap_or_default() } else { tail_of(&content).to_owned() };
        call.runs(at, Some(exit_of(block, record, &content)), &output, out);
    }

    /// A `<task-notification>` naming tool call `tool_use_id`, with its `status`: a background
    /// run's end.
    pub fn notification(&mut self, tool_use_id: Option<&str>, status: Option<&str>, at: Option<u64>, out: &mut Vec<Run>) {
        let Some(id) = tool_use_id else { return };
        let Some(i) = self.calls.iter().position(|c| c.background && c.id == id) else { return };
        let Some(call) = self.calls.remove(i) else { return };
        let exit = if status == Some("failed") { Exit::Failure(None) } else { Exit::Unknown };
        call.runs(at, Some(exit), "", out);
    }
}

/// The result's text: its `content` string, or its text blocks joined.
fn content(block: &Value) -> String {
    match block.get("content") {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(a)) => a.iter().filter_map(|c| c.get("text").and_then(Value::as_str)).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    }
}

/// The last [`OUTPUT_TAIL`] bytes of `s`, from a character's start.
fn tail_of(s: &str) -> &str {
    let mut at = s.len().saturating_sub(OUTPUT_TAIL);
    while !s.is_char_boundary(at) {
        at += 1;
    }
    &s[at..]
}

/// The whole command's exit, as the result says it (see the module docs).
fn exit_of(block: &Value, record: &Value, content: &str) -> Exit {
    let tur = record.get("toolUseResult");
    let interrupted = record.get("toolDenialKind").and_then(Value::as_str) == Some("interrupted")
        || tur.and_then(|t| t.get("interrupted")).and_then(Value::as_bool) == Some(true)
        || tur.and_then(|t| t.get("timedOutAfterMs")).is_some_and(|v| !v.is_null());
    if interrupted {
        return Exit::Unknown;
    }
    let code = content.lines().next().and_then(|l| l.trim().strip_prefix("Exit code ")).and_then(|n| n.trim().parse::<i32>().ok());
    match (block.get("is_error").and_then(Value::as_bool), code) {
        (_, Some(0)) | (Some(false), None) => Exit::Success,
        (_, Some(n)) => Exit::Failure(Some(n)),
        _ => Exit::Unknown,
    }
}

/// The end of tool call `id`'s spilled output, `<spill>\<id>.txt`: read-only, shared, closed at
/// once. `None` for an id that is no plain name, or a file not there.
fn spilled(spill: Option<&Path>, id: &str) -> Option<String> {
    if id.is_empty() || id.len() > 128 || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        return None;
    }
    let mut f = open_shared(&spill?.join(format!("{id}.txt"))).ok()?;
    let len = f.metadata().ok()?.len();
    f.seek(SeekFrom::Start(len.saturating_sub(OUTPUT_TAIL as u64))).ok()?;
    let mut buf = Vec::with_capacity(OUTPUT_TAIL.min(len as usize));
    // Read to its end, then closed (the take owns the handle).
    f.take(OUTPUT_TAIL as u64).read_to_end(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf).into_owned())
}
