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
//! - **`compacted`:** [`Event::Compacted`].
//! - **Usage** (`token_count`) is the forecaster's own read (`usage::codex`), not the Spy's.
//!
//! A line no record here names (reasoning, messages, contexts, other events) is skipped unparsed
//! (its prefilter) or counted as parsed and dropped.

use std::path::Path;

use serde::Deserialize;

use crate::agents::{
    clock,
    record::{Batch, Event, FileEdit, Prompt, cap_line, prompt_hash},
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
            }
            ("compacted", _) => out.events.push(Event::Compacted { at }),
            ("response_item", Some("function_call")) => {
                let (Some(name), Some(id)) = (p.name, p.call_id) else { return parsed };
                let target = (name == "exec_command").then(|| p.arguments.as_deref().and_then(|a| serde_json::from_str::<ExecArgs>(a).ok()).and_then(|a| a.cmd)).flatten().map(|c| cap_line(&c));
                out.events.push(Event::ToolUse { id, name, target, sidechain: false, at, agent: None, todos: None, background: None });
            }
            ("response_item", Some("local_shell_call")) => {
                let target = p.action.map(|a| a.command.join(" ")).filter(|c| !c.is_empty()).map(|c| cap_line(&c));
                out.events.push(Event::ToolUse { id: p.call_id.unwrap_or_default(), name: "local_shell".into(), target, sidechain: false, at, agent: None, todos: None, background: None });
            }
            ("response_item", Some("custom_tool_call")) => {
                let (Some(name), Some(id)) = (p.name, p.call_id) else { return parsed };
                let files = if name == "apply_patch" { patch_files(p.input.as_deref().unwrap_or_default()) } else { Vec::new() };
                out.events.push(Event::ToolUse { id: id.clone(), name, target: files.first().map(|f| cap_line(f)), sidechain: false, at, agent: None, todos: None, background: None });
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

    #[test]
    fn a_patch_names_each_file_it_adds_updates_deletes_or_moves_to() {
        let p = "*** Begin Patch\n*** Add File: src/new.rs\n+fn x() {}\n*** Update File: src/lib.rs\n*** Move to: src/lib2.rs\n@@\n-a\n+b\n*** Delete File: old.txt\n*** End Patch\n";
        assert_eq!(patch_files(p), ["src/new.rs", "src/lib.rs", "src/lib2.rs", "old.txt"]);
        assert!(patch_files("*** Begin Patch\n+*** Add File: not/a/header\n*** End Patch").is_empty(), "an added line that looks like a header is not one");
        assert!(patch_files("*** Add File: \n").is_empty());
    }
}
