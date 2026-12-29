//! A Codex tab's last turn, from its rollout, for its result card (`agents::cards` has the rules).
//!
//! - **It begins** at the message after a `task_started` (one sent while it works is part of it), and ends at
//!   its `task_complete`, or at `turn_aborted`: `failed`.
//! - **What ran and changed** is told by the finished items (`CommandExecution`, with its exit code;
//!   `FileChange`, with its diff: Codex CLI 0.179). A rollout with none of a kind (older ones) is read by the
//!   calls: an `apply_patch` whose output says `Success`, and a command, whose end is not a field: it passed
//!   or failed only if its runner's own summary says so.
//! - A command is where it **started** (`started_at_ms`): a file changed while a test ran is after it.
use serde_json::Value;

use crate::{
    agents::{
        cards::{Check, Edit, Found, Seen, counted, may_write},
        clock,
        codex::records::{SHELL_TOOLS, patch_text, script_cmd},
        record::cap_line,
        step::{codex_diff, codex_output, patch_changes},
        transcript::Window,
    },
    checks::{CheckState, Exit, Outcome, Run, classify, outcome},
};

fn str_of<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

fn has(line: &[u8], what: &[u8]) -> bool {
    memchr::memmem::find(line, what).is_some()
}

#[derive(Clone, Copy, PartialEq)]
enum Mark {
    Began,
    Asked,
    Over,
}

/// Whether a line begins a turn, is the user's, or ends one.
fn mark(line: &[u8]) -> Option<Mark> {
    const NEEDLES: [&[u8]; 5] = [b"\"task_started\"", b"\"user_message\"", b"\"UserMessage\"", b"\"task_complete\"", b"\"turn_aborted\""];
    if !NEEDLES.iter().any(|n| has(line, n)) {
        return None;
    }
    let r: Value = serde_json::from_slice(line).ok()?;
    if r["type"] != "event_msg" {
        return None;
    }
    match str_of(&r["payload"], "type")? {
        "task_started" => Some(Mark::Began),
        "task_complete" | "turn_aborted" => Some(Mark::Over),
        "user_message" => Some(Mark::Asked),
        "item_completed" => (r["payload"]["item"]["type"] == "UserMessage").then_some(Mark::Asked),
        _ => None,
    }
}

/// A call as the model made it.
struct Call {
    id: String,
    at: usize,
    time: Option<u64>,
    command: Option<String>,
    patch: Option<String>,
    output: Option<String>,
}

/// The last turn in `w`; `None`: its message is not in it.
pub fn last_turn(w: &Window) -> Option<Found> {
    let lines: Vec<&[u8]> = w.records().collect();
    // Back to a message with no other of its turn before it.
    let mut start = None;
    for (i, line) in lines.iter().enumerate().rev() {
        match mark(line) {
            Some(Mark::Asked) => start = Some(i),
            Some(_) if start.is_some() => break,
            _ => {}
        }
    }
    let start = start?;
    if w.cut && !lines[..start].iter().any(|l| mark(l).is_some()) {
        return None;
    }
    let mut out = Found::default();
    let (mut items, mut calls) = (Seen::default(), Vec::<Call>::new());
    let (mut ran, mut changed) = (false, false);
    // When each item's own work began, and when each change was made.
    let mut began: Vec<(usize, u64)> = Vec::new();
    let mut times: Vec<(usize, u64)> = Vec::new();
    for (at, line) in lines[start..].iter().enumerate() {
        const NEEDLES: [&[u8]; 9] = [b"\"task_started\"", b"\"task_complete\"", b"\"turn_aborted\"", b"CommandExecution\"", b"FileChange\"", b"essage\"", b"_call\"", b"_call_output\"", b"\"error\""];
        if at > 0 && !NEEDLES.iter().any(|n| has(line, n)) {
            continue;
        }
        let Ok(r) = serde_json::from_slice::<Value>(line) else { continue };
        let (time, p) = (str_of(&r, "timestamp").and_then(clock::parse), &r["payload"]);
        if at == 0 {
            out.started = time;
        }
        out.finished = time.or(out.finished);
        match (str_of(&r, "type"), str_of(p, "type")) {
            (Some("event_msg"), Some("task_started")) => (out.ended, out.failed) = (false, false),
            (Some("event_msg"), Some("task_complete")) => {
                out.ended = true;
                if let Some(t) = str_of(p, "last_agent_message").filter(|t| !t.trim().is_empty()) {
                    items.text = Some(t.to_owned());
                    out.failed = false;
                }
            }
            (Some("event_msg"), Some("turn_aborted")) => (out.ended, out.failed) = (true, true),
            // Its last word, if it says nothing after it.
            (Some("event_msg"), Some("error")) => out.failed = true,
            (Some("event_msg"), Some("agent_message")) => {
                if let Some(t) = str_of(p, "message").filter(|t| !t.trim().is_empty()) {
                    items.text = Some(t.to_owned());
                    out.failed = false;
                }
            }
            (Some("event_msg"), Some("item_completed")) => {
                let item = &p["item"];
                let id = str_of(item, "id").unwrap_or_default();
                match str_of(item, "type") {
                    Some("AgentMessage") => {
                        let text = item["content"].as_array().into_iter().flatten().filter_map(|c| str_of(c, "text")).collect::<Vec<_>>().join("\n");
                        if !text.trim().is_empty() {
                            items.text = Some(text);
                            out.failed = false;
                        }
                    }
                    Some("CommandExecution") if str_of(item, "status") != Some("declined") => {
                        ran = true;
                        let Some(command) = item["command"].as_array().and_then(|a| a.last()).and_then(Value::as_str) else { continue };
                        let exit = match item["exit_code"].as_i64() {
                            Some(0) => Exit::Success,
                            Some(n) => Exit::Failure(i32::try_from(n).ok()),
                            None => Exit::Unknown,
                        };
                        if let Some(ms) = p["started_at_ms"].as_u64() {
                            began.push((at, ms));
                        }
                        command_ran(&mut items, id, at, time, command, Some((exit, str_of(item, "aggregated_output").unwrap_or_default())));
                    }
                    Some("FileChange") => {
                        changed = true;
                        if str_of(item, "status").is_some_and(|s| s != "completed") {
                            continue;
                        }
                        for (path, c) in item["changes"].as_object().into_iter().flatten() {
                            let (added, removed) = counted(codex_diff(c).lines());
                            items.edits.push(Edit { call: id.to_owned(), at, path: path.clone(), added, removed, done: true });
                        }
                        times.extend(time.map(|t| (at, t)));
                    }
                    _ => {}
                }
            }
            (Some("response_item"), Some("function_call" | "custom_tool_call" | "local_shell_call")) => {
                let (Some(id), name) = (str_of(p, "call_id"), str_of(p, "name").unwrap_or("local_shell")) else { continue };
                let input = str_of(p, "input").or_else(|| str_of(p, "arguments")).unwrap_or_default();
                let argv = || p["action"]["command"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" "));
                let args = || serde_json::from_str::<Value>(input).ok().and_then(|a| str_of(&a, "cmd").map(str::to_owned));
                let command = if name == "exec" { script_cmd(input) } else { SHELL_TOOLS.contains(&name).then(|| args().or_else(argv)).flatten() };
                calls.push(Call { id: id.to_owned(), at, time, command, patch: patch_text(input), output: None });
            }
            (Some("response_item"), Some("function_call_output" | "custom_tool_call_output")) => {
                if let Some(c) = calls.iter_mut().rev().find(|c| str_of(p, "call_id") == Some(c.id.as_str())) {
                    c.output = Some(codex_output(&p["output"]));
                }
            }
            _ => {}
        }
    }
    for c in calls {
        if let Some(command) = &c.command {
            if !ran {
                command_ran(&mut items, &c.id, c.at, c.time, command, c.output.as_deref().map(|o| (Exit::Unknown, o)));
            } else if classify(command).is_empty() && may_write(command) {
                // Its item may never have come (it still runs).
                items.writes.push(c.at);
            }
        }
        if let Some(patch) = c.patch.filter(|_| !changed) {
            let done = c.output.as_deref().is_some_and(|o| o.contains("Success"));
            for f in patch_changes(&patch) {
                let (added, removed) = counted(f.diff.lines());
                items.edits.push(Edit { call: c.id.clone(), at: c.at, path: f.path, added, removed, done });
            }
        }
    }
    // An item is written as it ends: a command goes before the changes made since it began.
    for (at, ms) in began {
        if let Some((first, _)) = times.iter().filter(|(e, t)| *e < at && *t > ms).min() {
            for c in items.checks.iter_mut().filter(|c| c.at == at) {
                c.at = *first;
            }
        }
    }
    out.seen = items;
    Some(out)
}

/// A command and how it ended (`None`: it runs still).
fn command_ran(seen: &mut Seen, call: &str, at: usize, time: Option<u64>, command: &str, end: Option<(Exit, &str)>) {
    let found = classify(command);
    if found.is_empty() && may_write(command) {
        seen.writes.push(at);
    }
    for f in found {
        let outcome = end.map_or(Outcome { state: CheckState::Running, passed: None, failed: None, total: None }, |(exit, output)| outcome(&f, exit, output));
        seen.checks.push(Check { call: call.to_owned(), at, run: Run { call: call.to_owned(), kind: f.kind, runner: f.runner, command: cap_line(command), cwd: None, started: time, ended: end.and(time), outcome } });
    }
}
