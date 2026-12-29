//! One tool call opened on a phone (Kaava Remote's Chat): what it printed and what it changed, from the
//! agent's own transcript, read-only. Read when asked for, never sent with the conversation.

use std::{io, path::Path};

use kaava_ipc::{MAX_STEP_CHANGES, MAX_STEP_OUTPUT, RemoteChange, RemoteStep};
use serde_json::Value;

use super::{
    codex::records::{SHELL_TOOLS, patch_text},
    grok::records,
    talk::Kind,
    transcript,
};

/// What is kept of a text until its secrets are masked: far more than is sent.
const RAW_CAP: usize = 256 * 1024;

pub struct Found {
    pub step: RemoteStep,
    /// A command's output matters most at its end; any other's at its start.
    pub keep_end: bool,
}

/// Call `call` of conversation `id` in the transcript at `path`; `None` if it is not in it.
pub fn find(path: &Path, kind: Kind, id: &str, call: &str) -> io::Result<Option<Found>> {
    if call.is_empty() || call.len() > 200 {
        return Ok(None);
    }
    transcript::look_back(path, |w| {
        let lines = w.records().filter(|l| memchr::memmem::find(l, call.as_bytes()).is_some()).filter_map(|l| serde_json::from_slice::<Value>(l).ok());
        let found = match kind {
            Kind::Claude => claude(lines, id, call),
            Kind::Codex => codex(lines, call),
            Kind::Grok => grok(lines, call),
        };
        let settled = found.is_some();
        (found, settled)
    })
}

/// `step` cut to what a phone is sent.
pub fn sized(mut step: RemoteStep, keep_end: bool) -> RemoteStep {
    let (output, cut) = cap(&step.output, MAX_STEP_OUTPUT, keep_end);
    step.cut |= cut;
    step.output = output;
    let mut left = MAX_STEP_CHANGES;
    for c in &mut step.changes {
        let (diff, cut) = cap(&c.diff, left, false);
        left -= diff.len();
        c.cut |= cut;
        c.diff = diff;
    }
    step
}

/// `text`'s first or last `most` bytes, in whole lines where it has them, and whether any is left out.
fn cap(text: &str, most: usize, end: bool) -> (String, bool) {
    if text.len() <= most {
        return (text.to_owned(), false);
    }
    let part = if end {
        let t = &text[text.ceil_char_boundary(text.len() - most)..];
        t.find('\n').filter(|i| i + 1 < t.len()).map_or(t, |i| &t[i + 1..])
    } else {
        let t = &text[..text.floor_char_boundary(most)];
        t.rfind('\n').filter(|i| *i > 0).map_or(t, |i| &t[..i])
    };
    (part.to_owned(), true)
}

/// Printed text as it would look: no colours, and of a line drawn over itself its last state.
fn printed(text: &str) -> String {
    let text = crate::checks::summary::strip_ansi(text);
    let lines = text.split('\n').map(|l| {
        let l = l.trim_end_matches('\r');
        l.rsplit('\r').next().unwrap_or(l).chars().filter(|c| *c == '\t' || !c.is_control()).collect::<String>()
    });
    lines.collect::<Vec<_>>().join("\n").trim_end().trim_start_matches('\n').to_owned()
}

fn str_of<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}
/// A text, or the texts of a list of parts.
fn text_of(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(parts) => parts.iter().filter_map(|p| str_of(p, "text")).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    }
}
fn each(text: &str, mark: char) -> String {
    text.lines().map(|l| format!("{mark}{l}")).collect::<Vec<_>>().join("\n")
}

fn made(output: &str, changes: Vec<RemoteChange>, keep_end: bool) -> Found {
    let (output, cut) = cap(&printed(output), RAW_CAP, keep_end);
    let changes = changes.into_iter().map(|c| { let (diff, cut) = cap(&c.diff, RAW_CAP, false); RemoteChange { path: c.path, diff, cut } }).collect();
    Found { step: RemoteStep { output, cut, changes }, keep_end }
}

fn claude(lines: impl Iterator<Item = Value>, id: &str, call: &str) -> Option<Found> {
    let mut used: Option<(String, Value)> = None;
    let mut result: Option<(String, bool, Value)> = None;
    for mut r in lines {
        if str_of(&r, "sessionId").is_some_and(|s| s != id) || r.get("isSidechain").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        let whole = r.get_mut("toolUseResult").map(Value::take).unwrap_or(Value::Null);
        for b in r["message"]["content"].as_array().map(Vec::as_slice).unwrap_or_default() {
            match str_of(b, "type") {
                Some("tool_use") if str_of(b, "id") == Some(call) => used = Some((str_of(b, "name").unwrap_or_default().to_owned(), b["input"].clone())),
                Some("tool_result") if str_of(b, "tool_use_id") == Some(call) => result = Some((text_of(&b["content"]), b["is_error"].as_bool() == Some(true), whole.clone())),
                _ => {}
            }
        }
    }
    let (tool, input) = used?;
    let edits = matches!(tool.as_str(), "Edit" | "Write" | "MultiEdit" | "NotebookEdit");
    let (output, failed, whole) = result.unwrap_or_default();
    if !edits || failed {
        return Some(made(&output, Vec::new(), matches!(tool.as_str(), "Bash" | "PowerShell")));
    }
    let path = str_of(&input, "file_path").or_else(|| str_of(&input, "notebook_path")).unwrap_or_default().to_owned();
    let hunks: Vec<String> = whole["structuredPatch"].as_array().map(Vec::as_slice).unwrap_or_default().iter().map(|h| h["lines"].as_array().map(Vec::as_slice).unwrap_or_default().iter().filter_map(Value::as_str).collect::<Vec<_>>().join("\n")).collect();
    let diff = if !hunks.is_empty() {
        hunks.join("\n@@\n")
    } else if let Some(all) = str_of(&input, "content").or_else(|| str_of(&input, "new_source")) {
        each(all, '+')
    } else {
        let one = |e: &Value| [each(str_of(e, "old_string").unwrap_or_default(), '-'), each(str_of(e, "new_string").unwrap_or_default(), '+')].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n");
        match input["edits"].as_array() {
            Some(all) => all.iter().map(one).collect::<Vec<_>>().join("\n@@\n"),
            None => one(&input),
        }
    };
    Some(made("", vec![RemoteChange { path, diff, cut: false }], false))
}

fn codex(lines: impl Iterator<Item = Value>, call: &str) -> Option<Found> {
    let mut used: Option<(String, String)> = None;
    let mut output = String::new();
    for r in lines {
        let p = &r["payload"];
        let item = &p["item"];
        if str_of(item, "id") == Some(call) {
            match str_of(item, "type") {
                Some("CommandExecution") => return Some(made(str_of(item, "aggregated_output").unwrap_or_default(), Vec::new(), true)),
                Some("FileChange") => {
                    let failed = str_of(item, "status") == Some("failed");
                    let changes = item["changes"].as_object().into_iter().flatten().map(|(path, c)| RemoteChange { path: path.clone(), diff: codex_diff(c), cut: false }).collect();
                    return Some(if failed { made(str_of(item, "stderr").unwrap_or_default(), Vec::new(), true) } else { made("", changes, false) });
                }
                _ => {}
            }
        }
        if str_of(p, "call_id") != Some(call) {
            continue;
        }
        match str_of(p, "type") {
            Some("function_call" | "custom_tool_call" | "local_shell_call") => used = Some((str_of(p, "name").unwrap_or("local_shell").to_owned(), str_of(p, "input").or_else(|| str_of(p, "arguments")).unwrap_or_default().to_owned())),
            Some("function_call_output" | "custom_tool_call_output") => output = codex_output(&p["output"]),
            _ => {}
        }
    }
    let (tool, input) = used?;
    let changes = patch_text(&input).map(|p| patch_changes(&p)).unwrap_or_default();
    let quiet = !changes.is_empty() && (output.trim_start().starts_with("Success") || output.trim() == "{}");
    Some(made(if quiet { "" } else { &output }, changes, tool == "exec" || SHELL_TOOLS.contains(&tool.as_str())))
}

/// Grok's transcript keeps no output: only what an edit changed can be shown, where its fields are known.
fn grok(mut lines: impl Iterator<Item = Value>, call: &str) -> Option<Found> {
    let used = lines.find_map(|r| r["message"]["content"].as_array()?.iter().find(|b| str_of(b, "type") == Some("tool_use") && str_of(b, "id") == Some(call)).cloned())?;
    let path = records::edited(str_of(&used, "name")?, &used["input"])?.to_owned();
    let diff = records::change(&used["input"])?;
    Some(made("", vec![RemoteChange { path, diff, cut: false }], false))
}

/// A call's output without the lines Codex puts before it.
pub(super) fn codex_output(v: &Value) -> String {
    let head = |t: &str| (t.starts_with("Script completed") || t.starts_with("Script failed")) && t.trim_end().ends_with("Output:");
    match v {
        Value::Array(parts) if parts.first().and_then(|p| str_of(p, "text")).is_some_and(head) => text_of(&Value::Array(parts[1..].to_vec())),
        v => text_of(v),
    }
}

/// One file of a `FileChange`: all of a new or a deleted one, else its diff without its file lines.
pub(super) fn codex_diff(c: &Value) -> String {
    let content = str_of(c, "content").unwrap_or_default();
    match str_of(c, "type") {
        Some("add") => each(content, '+'),
        Some("delete") => each(content, '-'),
        _ => hunks(str_of(c, "unified_diff").unwrap_or_default().lines().skip_while(|l| !l.starts_with("@@"))),
    }
}

/// A diff's lines with a bare `@@` between its parts, none before the first.
fn hunks<'a>(lines: impl Iterator<Item = &'a str>) -> String {
    let mut out: Vec<&str> = Vec::new();
    for l in lines {
        let l = l.trim_end_matches('\r');
        if l.starts_with("@@") {
            if !out.is_empty() {
                out.push("@@");
            }
        } else if l.starts_with(['+', '-', ' ']) || l.is_empty() {
            out.push(l);
        }
    }
    out.join("\n")
}

/// The files of a patch in Codex's own form, each with its lines.
pub(super) fn patch_changes(patch: &str) -> Vec<RemoteChange> {
    let mut files: Vec<(String, Vec<&str>)> = Vec::new();
    for l in patch.lines() {
        let marked = ["*** Add File: ", "*** Update File: ", "*** Delete File: "].iter().find_map(|m| l.strip_prefix(m));
        if let Some(path) = marked {
            files.push((path.trim().to_owned(), Vec::new()));
        } else if !l.starts_with("*** ")
            && let Some((_, lines)) = files.last_mut()
        {
            lines.push(l);
        }
    }
    files.into_iter().map(|(path, lines)| RemoteChange { path, diff: hunks(lines.into_iter()), cut: false }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn file(lines: &[Value]) -> (tempfile::TempDir, std::path::PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("t.jsonl");
        std::fs::write(&p, lines.iter().map(|v| format!("{v}\n")).collect::<String>()).unwrap();
        (d, p)
    }
    fn used(id: &str, name: &str, input: Value) -> Value {
        json!({ "type": "assistant", "sessionId": "s", "message": { "content": [{ "type": "tool_use", "id": id, "name": name, "input": input }] } })
    }
    fn result(id: &str, content: Value, error: bool, whole: Value) -> Value {
        json!({ "type": "user", "sessionId": "s", "toolUseResult": whole, "message": { "content": [{ "type": "tool_result", "tool_use_id": id, "is_error": error, "content": content }] } })
    }
    fn step(p: &Path, kind: Kind, call: &str) -> Option<RemoteStep> {
        find(p, kind, "s", call).unwrap().map(|f| sized(f.step, f.keep_end))
    }
    fn diffs(s: &RemoteStep) -> Vec<(&str, &str)> {
        s.changes.iter().map(|c| (c.path.as_str(), c.diff.as_str())).collect()
    }

    #[test]
    fn what_a_claude_command_printed_without_its_colours() {
        let (_d, p) = file(&[
            used("t1", "Bash", json!({ "command": "npm test" })),
            result("t1", json!("\u{1b}[31mExit code 1\u{1b}[0m\r\n10%\r50%\r100%\nno tests"), true, json!("Error")),
            used("t2", "Agent", json!({ "prompt": "x" })),
            result("t2", json!([{ "type": "text", "text": "One." }, { "type": "image" }, { "type": "text", "text": "Two." }]), false, json!({})),
            used("t3", "Bash", json!({ "command": "sleep 9" })),
        ]);
        assert_eq!(step(&p, Kind::Claude, "t1").unwrap(), RemoteStep { output: "Exit code 1\n100%\nno tests".into(), cut: false, changes: vec![] });
        assert_eq!(step(&p, Kind::Claude, "t2").unwrap().output, "One.\nTwo.");
        assert_eq!(step(&p, Kind::Claude, "t3").unwrap(), RemoteStep::default(), "still running: nothing yet, but known");
        assert_eq!(step(&p, Kind::Claude, "t9"), None);
        assert!(find(&p, Kind::Claude, "another", "t1").unwrap().is_none(), "another conversation's");
    }

    #[test]
    fn what_a_claude_edit_changed() {
        let edit = json!({ "file_path": "a.ts", "old_string": "let a\nlet b", "new_string": "let c" });
        let (_d, p) = file(&[
            used("e1", "Edit", edit.clone()),
            result("e1", json!("The file has been updated"), false, json!({ "structuredPatch": [{ "lines": [" x", "-let a", "+let c"] }, { "lines": ["+end"] }] })),
            used("e2", "Edit", edit.clone()),
            used("e3", "Edit", edit),
            result("e3", json!("String to replace not found"), true, json!("Error")),
            used("w1", "Write", json!({ "file_path": "n.md", "content": "one\ntwo" })),
            result("w1", json!("created"), false, json!({ "structuredPatch": [] })),
        ]);
        let of = |c: &str| step(&p, Kind::Claude, c).unwrap();
        assert_eq!((diffs(&of("e1")), of("e1").output.as_str()), (vec![("a.ts", " x\n-let a\n+let c\n@@\n+end")], ""));
        assert_eq!(diffs(&of("e2")), [("a.ts", "-let a\n-let b\n+let c")], "asked for, not made yet");
        assert_eq!((diffs(&of("e3")), of("e3").output.as_str()), (vec![], "String to replace not found"), "it changed nothing");
        assert_eq!(diffs(&of("w1")), [("n.md", "+one\n+two")]);
    }

    #[test]
    fn codexs_commands_and_patches() {
        let call = |id: &str, name: &str, input: &str| json!({ "type": "response_item", "payload": { "type": "custom_tool_call", "call_id": id, "name": name, "input": input } });
        let out = |id: &str, o: Value| json!({ "type": "response_item", "payload": { "type": "custom_tool_call_output", "call_id": id, "output": o } });
        let item = |v: Value| json!({ "type": "event_msg", "payload": { "type": "item_completed", "item": v } });
        let (_d, p) = file(&[
            call("c1", "exec", "await tools.apply_patch(`*** Begin Patch\n*** Update File: a.rs\n@@ fn a\n-let x = \\`1\\`;\n+let x = 2;\n@@\n+end\n*** Add File: b.md\n+new\n*** End Patch`)"),
            out("c1", json!([{ "type": "input_text", "text": "Script completed\nWall time 0.1 seconds\nOutput:\n" }, { "type": "input_text", "text": "{}" }])),
            call("c2", "exec", "s.apply_patch(String.raw`*** Begin Patch\n*** Update File: a.rs\n+a\\nb\n*** End Patch`)"),
            call("c3", "exec", r#"await tools.apply_patch("*** Begin Patch\n*** Delete File: old.css\n*** End Patch")"#),
            item(json!({ "type": "CommandExecution", "id": "exec-1", "command": ["pwsh", "-Command", "ls"], "status": "failed", "exit_code": 1, "aggregated_output": "no\r\n" })),
            item(json!({ "type": "FileChange", "id": "exec-2", "status": "completed", "changes": { "a.rs": { "type": "update", "unified_diff": "--- a\n+++ b\n@@ -1 +1 @@\n-x\n+y\n" }, "b.md": { "type": "add", "content": "one\n" } } })),
        ]);
        let of = |c: &str| step(&p, Kind::Codex, c).unwrap();
        assert_eq!((diffs(&of("c1")), of("c1").output.as_str()), (vec![("a.rs", "-let x = `1`;\n+let x = 2;\n@@\n+end"), ("b.md", "+new")], ""));
        assert_eq!(diffs(&of("c2")), [("a.rs", "+a\\nb")], "a raw string's backslashes are its own");
        assert_eq!(diffs(&of("c3")), [("old.css", "")]);
        assert_eq!(of("exec-1").output, "no");
        assert_eq!(diffs(&of("exec-2")), [("a.rs", "-x\n+y"), ("b.md", "+one")]);
        let old = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/codex/legacy.rollout");
        assert_eq!(step(&old, Kind::Codex, "call_exec_1").unwrap().output, "warning: unused variable `x`");
        assert_eq!(diffs(&step(&old, Kind::Codex, "call_patch_1").unwrap()), [("src/lib.rs", "-let x = 1;\n+let _x = 1;"), ("notes/lint.md", "+fixed")]);
    }

    #[test]
    fn a_long_output_keeps_what_matters_and_an_old_call_is_found() {
        let long = (0..5000).map(|i| format!("line {i}")).collect::<Vec<_>>().join("\n");
        let (_d, p) = file(&[
            used("t1", "Bash", json!({ "command": "x" })),
            result("t1", json!(long), false, json!({})),
            used("t2", "Read", json!({ "file_path": "x" })),
            result("t2", json!(long), false, json!({})),
            used("w", "Write", json!({ "file_path": "x", "content": long })),
            json!({ "type": "progress", "x": "y".repeat(transcript::FIRST_BACK as usize + 9) }),
        ]);
        let (run, read, write) = (step(&p, Kind::Claude, "t1").unwrap(), step(&p, Kind::Claude, "t2").unwrap(), step(&p, Kind::Claude, "w").unwrap());
        assert!(run.cut && run.output.ends_with("line 4999") && run.output.starts_with("line ") && run.output.len() <= MAX_STEP_OUTPUT, "a command's end");
        assert!(read.cut && read.output.starts_with("line 0\n") && read.output.len() <= MAX_STEP_OUTPUT, "a file's start");
        assert!(write.changes[0].cut && write.changes[0].diff.len() <= MAX_STEP_CHANGES);
    }

    #[test]
    fn a_grok_edit_shows_its_change_and_another_call_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("t.jsonl");
        let line = serde_json::json!({ "role": "assistant", "message": { "content": [
            { "type": "tool_use", "id": "e1", "name": "StrReplace", "input": { "path": "src/a.rs", "old_string": "one", "new_string": "two\nthree" } },
            { "type": "tool_use", "id": "s1", "name": "Shell", "input": { "command": "npm test" } },
            { "type": "tool_use", "id": "e2", "name": "Write", "input": { "path": "src/b.rs", "mystery": "x" } } ] } });
        std::fs::write(&p, format!("{line}\n")).unwrap();
        let get = |call: &str| find(&p, Kind::Grok, "s", call).unwrap().map(|f| f.step);
        let e = get("e1").unwrap();
        assert_eq!((e.changes[0].path.as_str(), e.changes[0].diff.as_str()), ("src/a.rs", "-one\n+two\n+three"));
        assert!(get("s1").is_none(), "its output is nowhere");
        assert!(get("e2").is_none(), "its fields are not known");
        assert!(get("zz").is_none());
    }
}
