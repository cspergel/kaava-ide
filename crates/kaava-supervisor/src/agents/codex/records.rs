//! A Codex rollout's lines as neutral events (the adapters plan, Task C3), for the neutral tailer
//! (`agents::tail`). From openai/codex `57b493a`'s own types (each cited in
//! `tests/fixtures/codex/README.md`; verify with H-P1):
//!
//! - **A line** is `{"timestamp", "type", "payload"}` (`history/src/rollout_payload.rs`
//!   `RolloutItemWire`, tagged by `type`, snake_case).
//! - **Shell calls:** a `response_item` `function_call` named `exec_command`, whose `arguments` is a
//!   JSON string holding `cmd` (a string) and `workdir` (`core/src/tools/handlers/unified_exec.rs`
//!   `ExecCommandArgs`): a [`Event::ToolUse`] named `exec_command`, its target the command's first
//!   line. Older names (`shell`, `shell_command`, `local_shell`) are tool calls with no target:
//!   their arguments' shapes are not in the source read. A `local_shell_call` names its `command`
//!   array.
//! - **Edits:** a `custom_tool_call` named `apply_patch`, whose `input` is the patch itself
//!   (`core/src/tools/handlers/apply_patch_spec.rs`, a freeform tool): one [`FileEdit`] per
//!   `*** Add File: `, `*** Update File: `, `*** Delete File: ` and `*** Move to: ` line
//!   (`apply-patch/src/parser.rs`), relative to the session's `cwd` (`session_meta`, then each
//!   `turn_context`).
//! - **Results:** `function_call_output` / `custom_tool_call_output` by `call_id`. Whether a call
//!   failed is not a field of these (`FunctionCallOutputPayload` serializes as its text only), so a
//!   result is never an error here.
//! - **Prompts:** an `event_msg` `user_message`'s `message` (a "legacy" history), or an `event_msg`
//!   `item_completed` whose `item` is a `UserMessage` (a "paginated" one: `protocol/src/items.rs`,
//!   its `text` inputs joined by a line end). The two are never both written for one thread
//!   (`rollout/src/policy.rs`).
//! - **Code mode** (Codex CLI 0.179, recorded H-P1 2026-12-20): every command is a
//!   `custom_tool_call` named `exec` whose `input` is a script calling the tools
//!   (`text(await tools.exec_command({cmd:"git log -1"}))`): a [`Event::ToolUse`] named
//!   `exec_command`, its target the first `cmd:` string in it ([`script_cmd`]); a patch in it names
//!   its files as `apply_patch`'s do. Its `wait` calls (for a command still running) are no tool
//!   call of the user's: skipped.
//! - **The model:** each `turn_context`'s `model` and `effort` (0.179).
//! - **`compacted`:** [`Event::Compacted`].
//! - **Usage** (`token_count`) is the forecaster's own read (`usage::codex`), not the Spy's.
//!
//! A line no record here names (reasoning, messages, contexts, other events) is skipped unparsed
//! (its prefilter) or counted as parsed and dropped.

use std::path::Path;

use serde::Deserialize;

use crate::agents::{
    clock,
    record::{Batch, Event, FileEdit, Model, Prompt, cap_line, prompt_hash},
    tail::{Parsed, RecordParser},
};

/// A line is parsed only if it holds one of these.
const NEEDLES: [&[u8]; 5] = [b"\"response_item\"", b"\"event_msg\"", b"\"session_meta\"", b"\"turn_context\"", b"\"compacted\""];
/// An `event_msg` is parsed only if it is one of these.
const EVENT_NEEDLES: [&[u8]; 2] = [b"\"user_message\"", b"\"item_completed\""];

/// The tool names that are shell calls (`rollout-trace/src/tool_dispatch.rs`'s list).
pub const SHELL_TOOLS: [&str; 4] = ["exec_command", "local_shell", "shell", "shell_command"];

#[derive(Deserialize)]
struct Line {
    timestamp: Option<String>,
    #[serde(rename = "type")]
    kind: String,
    payload: Option<Payload>,
}

#[derive(Deserialize)]
struct Payload {
    #[serde(rename = "type")]
    kind: Option<String>,
    name: Option<String>,
    arguments: Option<String>,
    input: Option<String>,
    call_id: Option<String>,
    cwd: Option<String>,
    /// A `turn_context`'s, of any shape: only a word is taken.
    model: Option<serde_json::Value>,
    effort: Option<serde_json::Value>,
    message: Option<String>,
    action: Option<Action>,
    item: Option<Item>,
}

#[derive(Deserialize)]
struct Action {
    #[serde(default)]
    command: Vec<String>,
}

#[derive(Deserialize)]
struct Item {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    content: Vec<Input>,
}

#[derive(Deserialize)]
struct Input {
    #[serde(rename = "type")]
    kind: String,
    text: Option<String>,
}

#[derive(Deserialize)]
struct ExecArgs {
    cmd: Option<String>,
}

/// The last answer a rollout's lines finished (`task_complete`), what it answers, and when: Kaava
/// Remote's Read.
pub fn answer<'a>(lines: impl DoubleEndedIterator<Item = &'a [u8]>) -> Option<(String, Option<String>, Option<String>)> {
    let has = |line: &[u8], what: &[u8]| memchr::memmem::find(line, what).is_some();
    let mut found: Option<(String, Option<String>)> = None;
    for line in lines.rev() {
        if found.is_none() {
            if !has(line, b"\"task_complete\"") {
                continue;
            }
            let Ok(v) = serde_json::from_slice::<serde_json::Value>(line) else { continue };
            if v["type"] == "event_msg"
                && v["payload"]["type"] == "task_complete"
                && let Some(t) = v["payload"]["last_agent_message"].as_str().filter(|t| !t.trim().is_empty())
            {
                found = Some((t.to_owned(), v["timestamp"].as_str().map(str::to_owned)));
            }
            continue;
        }
        if !EVENT_NEEDLES.iter().any(|n| has(line, n)) {
            continue;
        }
        let Ok(l) = serde_json::from_slice::<Line>(line) else { continue };
        let Some(p) = l.payload.filter(|_| l.kind == "event_msg") else { continue };
        let words = match p.kind.as_deref() {
            Some("user_message") => p.message,
            Some("item_completed") => p.item.filter(|i| i.kind == "UserMessage").map(|i| i.content.into_iter().filter(|c| c.kind == "text").filter_map(|c| c.text).collect::<Vec<_>>().join("\n")),
            _ => None,
        };
        if let Some(w) = words.filter(|w| !w.trim().is_empty()) {
            return found.map(|(t, at)| (t, Some(w), at));
        }
    }
    found.map(|(t, at)| (t, None, at))
}

/// A rollout's reading: what its lines carry from one to the next (the session's folder).
#[derive(Debug, Default)]
pub struct CodexRecords {
    cwd: Option<String>,
}

impl CodexRecords {
    pub fn new() -> Self {
        Self::default()
    }
}

/// The first `cmd:` string of a code-mode script (`exec_command({cmd:"…"})`, quoted with `"`, `'`
/// or a backtick), its escapes undone; `None` if it has none.
pub fn script_cmd(script: &str) -> Option<String> {
    let at = script.find("exec_command(")?;
    let rest = &script[at..];
    let rest = rest[rest.find("cmd")? + 3..].trim_start().strip_prefix(':')?.trim_start();
    let quote = rest.chars().next().filter(|q| matches!(q, '"' | '\'' | '`'))?;
    let mut out = String::new();
    let mut chars = rest[1..].chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next()? {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                'r' => {}
                other => out.push(other),
            },
            c if c == quote => return Some(out),
            c => out.push(c),
        }
    }
    None
}

/// The tool a script names (`tools.web__run(…)`), but for the one that types into a running command.
pub fn script_tool(script: &str) -> Option<&str> {
    let rest = &script[script.find("tools.")? + "tools.".len()..];
    let name = &rest[..rest.find('(')?];
    (name != "write_stdin" && !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')).then_some(name)
}

/// The patch in a call's input, as text: the input itself, a string in its JSON arguments, or a
/// string of a script, its escapes undone (but for a `String.raw` one, which has none).
pub fn patch_text(input: &str) -> Option<String> {
    const BEGIN: &str = "*** Begin Patch";
    const END: &str = "*** End Patch";
    fn inside(v: &serde_json::Value) -> Option<String> {
        match v {
            serde_json::Value::String(s) => s.contains(BEGIN).then(|| s.clone()),
            serde_json::Value::Array(a) => a.iter().find_map(inside),
            serde_json::Value::Object(o) => o.values().find_map(inside),
            _ => None,
        }
    }
    let from_json = serde_json::from_str::<serde_json::Value>(input).ok().and_then(|v| inside(&v));
    let text = from_json.as_deref().unwrap_or(input);
    let at = text.find(BEGIN)?;
    let part = &text[at..text[at..].find(END).map_or(text.len(), |e| at + e)];
    let before = text[..at].trim_end();
    let quoted = before.ends_with(['"', '\'', '`']) && !before.ends_with("String.raw`");
    if from_json.is_some() || !quoted {
        return Some(part.to_owned());
    }
    let mut out = String::with_capacity(part.len());
    let mut chars = part.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') | None => {}
                Some(other) => out.push(other),
            },
            c => out.push(c),
        }
    }
    Some(out)
}

/// A script's `\n` escapes made line ends (a patch passed as a string literal).
fn unescape(script: &str) -> String {
    script.replace("\\n", "\n")
}

/// The files a patch names, in order (`apply-patch/src/parser.rs`'s markers).
pub fn patch_files(patch: &str) -> Vec<String> {
    const MARKERS: [&str; 4] = ["*** Add File: ", "*** Update File: ", "*** Delete File: ", "*** Move to: "];
    patch
        .lines()
        .filter_map(|l| {
            let l = l.trim_end_matches('\r');
            MARKERS.iter().find_map(|m| l.strip_prefix(m)).map(str::trim).filter(|p| !p.is_empty()).map(str::to_owned)
        })
        .collect()
}

impl RecordParser for CodexRecords {
    fn line(&mut self, _file: &Path, line: &[u8], out: &mut Batch) -> Parsed {
        let has = |n: &[u8]| memchr::memmem::find(line, n).is_some();
        if !NEEDLES.iter().any(|n| has(n)) || (has(b"\"event_msg\"") && !has(b"\"response_item\"") && !EVENT_NEEDLES.iter().any(|n| has(n))) {
            return Parsed::default();
        }
        let Ok(l) = serde_json::from_slice::<Line>(line) else { return Parsed::default() };
        let at = l.timestamp.as_deref().and_then(clock::parse);
        let parsed = Parsed { records: true, usage: false };
        let Some(p) = l.payload else { return parsed };
        match (l.kind.as_str(), p.kind.as_deref()) {
            ("session_meta" | "turn_context", _) => {
                if let Some(c) = p.cwd {
                    self.cwd = Some(c);
                }
                let word = |v: &Option<serde_json::Value>| v.as_ref().and_then(|v| v.as_str()).map(str::to_owned);
                out.model = Model::of(word(&p.model).as_deref(), word(&p.effort).as_deref()).or(out.model.take());
            }
            ("compacted", _) => out.events.push(Event::Compacted { at }),
            ("response_item", Some("function_call")) => {
                let (Some(name), Some(id)) = (p.name, p.call_id) else { return parsed };
                if name == "wait" {
                    return parsed;
                }
                let target = (name == "exec_command").then(|| p.arguments.as_deref().and_then(|a| serde_json::from_str::<ExecArgs>(a).ok()).and_then(|a| a.cmd)).flatten().map(|c| cap_line(&c));
                out.events.push(Event::ToolUse { id, name, target, sidechain: false, at, agent: None, todos: None, background: None });
            }
            ("response_item", Some("local_shell_call")) => {
                let target = p.action.map(|a| a.command.join(" ")).filter(|c| !c.is_empty()).map(|c| cap_line(&c));
                out.events.push(Event::ToolUse { id: p.call_id.unwrap_or_default(), name: "local_shell".into(), target, sidechain: false, at, agent: None, todos: None, background: None });
            }
            ("response_item", Some("custom_tool_call")) => {
                let (Some(name), Some(id)) = (p.name, p.call_id) else { return parsed };
                let input = p.input.as_deref().unwrap_or_default();
                let (name, files, cmd) = match name.as_str() {
                    "apply_patch" => (name, patch_files(input), None),
                    "exec" => {
                        let files = patch_files(&unescape(input));
                        match script_cmd(input) {
                            Some(cmd) => ("exec_command".to_owned(), files, Some(cmd)),
                            None if !files.is_empty() => ("apply_patch".to_owned(), files, None),
                            None => (name, files, None),
                        }
                    }
                    _ => (name, Vec::new(), None),
                };
                let target = cmd.or_else(|| files.first().cloned()).map(|t| cap_line(&t));
                out.events.push(Event::ToolUse { id: id.clone(), name, target, sidechain: false, at, agent: None, todos: None, background: None });
                for path in files {
                    out.edits.push(FileEdit { id: Some(id.clone()), path, cwd: self.cwd.clone(), sidechain: false, at });
                }
            }
            ("response_item", Some("function_call_output" | "custom_tool_call_output")) => {
                if let Some(id) = p.call_id {
                    out.events.push(Event::ToolResult { id, is_error: false, interrupted: false, sidechain: false, at, async_agent: None, agent: None, background_task: None });
                }
            }
            ("event_msg", Some("user_message")) => {
                if let Some(m) = p.message {
                    out.prompts.push(Prompt { hash: prompt_hash(&m), at, queued: false, alt: None });
                }
            }
            ("event_msg", Some("item_completed")) => {
                if let Some(item) = p.item.filter(|i| i.kind == "UserMessage") {
                    let text: Vec<String> = item.content.into_iter().filter(|c| c.kind == "text").filter_map(|c| c.text).collect();
                    if !text.is_empty() {
                        out.prompts.push(Prompt { hash: prompt_hash(&text.join("\n")), at, queued: false, alt: None });
                    }
                }
            }
            _ => {}
        }
        parsed
    }

    fn restart(&mut self) {
        self.cwd = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Kaava Remote's Read, on the real recording (Codex 0.179) and the older shape.
    #[test]
    fn the_last_finished_answer_and_what_it_answers() {
        let read = |f: &str| {
            let raw = std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/codex").join(f)).unwrap();
            answer(raw.split(|b| *b == b'\n').filter(|l| !l.is_empty()))
        };
        let (text, prompt, at) = read("recorded-0.179-turns.rollout").unwrap();
        assert_eq!(text, "DONE");
        assert!(prompt.is_some_and(|p| p.contains("DONE")), "the prompt it answers");
        assert!(at.and_then(|t| crate::agents::clock::parse(&t)).is_some());
        assert_eq!(read("legacy.rollout").map(|a| a.0).as_deref(), Some("Fixed."));
    }

    #[test]
    fn a_patch_names_each_file_it_adds_updates_deletes_or_moves_to() {
        let p = "*** Begin Patch\n*** Add File: src/new.rs\n+fn x() {}\n*** Update File: src/lib.rs\n*** Move to: src/lib2.rs\n@@\n-a\n+b\n*** Delete File: old.txt\n*** End Patch\n";
        assert_eq!(patch_files(p), ["src/new.rs", "src/lib.rs", "src/lib2.rs", "old.txt"]);
        assert!(patch_files("*** Begin Patch\n+*** Add File: not/a/header\n*** End Patch").is_empty(), "an added line that looks like a header is not one");
        assert!(patch_files("*** Add File: \n").is_empty());
    }

    #[test]
    fn a_code_mode_scripts_command_is_its_first_cmd_string() {
        assert_eq!(script_cmd(r#"text(await tools.exec_command({cmd:"git log --oneline -1\nGet-Content calc.py"}))"#).as_deref(), Some("git log --oneline -1\nGet-Content calc.py"));
        assert_eq!(script_cmd("text(await tools.exec_command({cmd:`Add-Content -Path calc.py -Value 'x'\nGet-Content calc.py`}))").as_deref(), Some("Add-Content -Path calc.py -Value 'x'\nGet-Content calc.py"));
        assert_eq!(script_cmd(r#"await tools.exec_command({ cmd : 'say \'hi\'', workdir: "x" })"#).as_deref(), Some("say 'hi'"));
        assert_eq!(script_cmd(r#"text(await tools.view_image({path:"a.png"}))"#), None);
        assert_eq!(script_cmd(r#"tools.exec_command({cmd:"never closed"#), None);
    }

    /// Codex CLI 0.179's recorded turns (H-P1, 2026-12-20; redacted): its prompt, its two commands
    /// (each run through code mode's `exec`), and no tool call for its `wait`s.
    #[test]
    fn codex_0179s_recorded_turns_give_its_prompts_and_commands() {
        let fixture = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/codex/recorded-0.179-turns.rollout")).unwrap();
        let mut r = CodexRecords::new();
        let mut out = Batch::default();
        for line in fixture.lines() {
            r.line(Path::new("x.jsonl"), line.as_bytes(), &mut out);
        }
        let calls: Vec<(String, Option<String>)> = out.events.iter().filter_map(|e| match e { Event::ToolUse { name, target, .. } => Some((name.clone(), target.clone())), _ => None }).collect();
        assert_eq!(calls, [("exec_command".to_owned(), Some("git log --oneline -1".to_owned())), ("exec_command".to_owned(), Some("Add-Content -Path calc.py -Value 'def sub(a, b): return a - b'".to_owned()))]);
        assert_eq!(out.prompts.len(), 2, "the first turn's prompt and the resumed one's");
        assert_eq!(out.prompts[0].hash, prompt_hash("Run the shell command git log --oneline -1, then add a line \"def sub(a, b): return a - b\" to calc.py. Keep the reply short."));
        assert_eq!(r.cwd.as_deref(), Some(r"C:\Users\user\AppData\Local\Temp\kaava-codex-rec\proj"));
    }
}
