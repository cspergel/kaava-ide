//! A conversation as a phone shows it (Kaava Remote's Chat): what the user wrote, what the agent said,
//! and one line for each tool call, from the agent's own transcript, read-only. Pure: records in,
//! [`TalkItem`]s out. Thinking, tool output, side chains and records no rule here names are left out;
//! a line that will not parse is skipped, never guessed at.

use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    path::Path,
};

use kaava_ipc::{TalkItem, TalkState};
use serde_json::Value;

use super::{clock, codex, grok};

/// The most of a command shown when its line is opened.
pub const WHAT_CAP: usize = 2000;
/// The longest note between two steps, in bytes; more is reasoning.
const NOTE_CAP: usize = 700;
/// The most of one text.
pub const TEXT_CAP: usize = 48 * 1024;
/// The first look back; doubled until there is enough, up to [`MAX_BACK`].
const FIRST_BACK: u64 = 1 << 20;
pub const MAX_BACK: u64 = super::transcript::MAX_BACK;
/// The most new bytes one answer reads: what is left comes with the next.
const MAX_STEP: u64 = 8 << 20;

/// How far before new bytes a turn's start is looked for.
const NEAR: u64 = 64 << 10;

/// Whose transcript it is.
#[derive(Clone, Copy)]
pub enum Kind {
    Claude,
    Codex,
    Grok,
}

/// What was read: `items` of the bytes `from..to` (`to` after a whole line), `more` before them.
#[derive(Debug, PartialEq)]
pub struct Read1 {
    pub items: Vec<TalkItem>,
    pub from: u64,
    pub to: u64,
    pub more: bool,
}

/// The transcript at `path` from byte `from` on, or, with none (or one that is no line's start in it),
/// its last `most` items.
pub fn read(path: &Path, kind: Kind, id: &str, from: Option<u64>, most: usize) -> io::Result<Read1> {
    let mut f = File::open(path)?;
    let len = f.metadata()?.len();
    if let Some(from) = from.filter(|at| *at <= len)
        && starts_line(&mut f, from)?
    {
        let bytes = part(&mut f, from, len.min(from + MAX_STEP))?;
        // A line longer than one step: read whole.
        let bytes = if whole(&bytes) == 0 && len > from + MAX_STEP { part(&mut f, from, len)? } else { bytes };
        let end = whole(&bytes);
        return Ok(Read1 { items: items(&part(&mut f, from.saturating_sub(NEAR), from)?, &bytes[..end], kind, id), from, to: from + end as u64, more: false });
    }
    let mut back = FIRST_BACK;
    loop {
        let start = len.saturating_sub(back);
        let bytes = part(&mut f, start, len)?;
        let skip = if start == 0 { 0 } else { memchr::memchr(b'\n', &bytes).map_or(bytes.len(), |i| i + 1) };
        let end = whole(&bytes).max(skip);
        let mut all = items(&[], &bytes[skip..end], kind, id);
        if start > 0 && back < MAX_BACK && all.len() < most {
            back = (back * 4).min(MAX_BACK);
            continue;
        }
        let drop = all.len().saturating_sub(most);
        all.drain(..drop);
        return Ok(Read1 { items: all, from: start + skip as u64, to: start + end as u64, more: drop > 0 || start > 0 });
    }
}

/// An answer: its text, what it answers, and when.
type Answer = (String, Option<String>, Option<String>);

/// The last answer finished in the transcript at `path`.
pub fn last_answer(path: &Path, kind: Kind, id: &str) -> io::Result<Option<Answer>> {
    super::transcript::look_back(path, |w| {
        let found = match kind {
            Kind::Claude => super::claude::brief::answer(w, id),
            Kind::Codex => codex::records::answer(w.records()),
            Kind::Grok => grok::records::answer(w.records()).map(|a| {
                // Its transcript gives an answer no time: its last turn's end, while it is the last.
                let at = a.last.then(|| grok::records::ended_at(path, a.asked_at)).flatten();
                (a.text, a.prompt, at)
            }),
        };
        // With what it answers, it is whole: nothing before that changes it.
        let settled = found.as_ref().is_some_and(|(_, prompt, _)| prompt.is_some());
        (found, settled)
    })
}

fn starts_line(f: &mut File, at: u64) -> io::Result<bool> {
    if at == 0 {
        return Ok(true);
    }
    Ok(part(f, at - 1, at)? == b"\n")
}

fn part(f: &mut File, from: u64, to: u64) -> io::Result<Vec<u8>> {
    let mut out = Vec::with_capacity(to.saturating_sub(from) as usize);
    f.seek(SeekFrom::Start(from))?;
    f.take(to.saturating_sub(from)).read_to_end(&mut out)?;
    Ok(out)
}

/// Where the last whole line of `bytes` ends (a torn one is left for the next time).
fn whole(bytes: &[u8]) -> usize {
    memchr::memrchr(b'\n', bytes).map_or(0, |i| i + 1)
}

/// `before`: the bytes just before these, which may hold the start of a turn whose message is here.
fn items(before: &[u8], bytes: &[u8], kind: Kind, id: &str) -> Vec<TalkItem> {
    let mut out = Vec::new();
    // Codex: a turn began and its message has not come yet.
    let mut began = false;
    if matches!(kind, Kind::Codex) {
        before.split(|b| *b == b'\n').filter(|l| !l.is_empty()).for_each(|l| codex_line(l, &mut began, &mut Vec::new()));
    }
    let mut walk = grok::records::Walk::default();
    if matches!(kind, Kind::Grok) {
        before.split(|b| *b == b'\n').for_each(|l| drop(walk.line(l)));
    }
    for line in bytes.split(|b| *b == b'\n').filter(|l| !l.is_empty()) {
        match kind {
            Kind::Claude => claude(line, id, &mut out),
            Kind::Codex => codex_line(line, &mut began, &mut out),
            Kind::Grok => out.extend(walk.line(line).into_iter().filter_map(grok_item)),
        }
    }
    out
}

fn has(line: &[u8], what: &[u8]) -> bool {
    memchr::memmem::find(line, what).is_some()
}
fn str_of<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}
fn at_of(v: &Value) -> Option<u64> {
    str_of(v, "timestamp").and_then(clock::parse)
}
fn words(t: &str) -> Option<String> {
    let t = t.trim();
    if t.is_empty() {
        return None;
    }
    let end = t.floor_char_boundary(TEXT_CAP);
    Some(if end < t.len() { format!("{}…", &t[..end]) } else { t.to_owned() })
}
fn what(t: &str) -> String {
    super::claude::brief::cap(t.trim(), WHAT_CAP)
}

fn claude(line: &[u8], id: &str, out: &mut Vec<TalkItem>) {
    if !has(line, b"\"assistant\"") && !has(line, b"\"user\"") && !has(line, b"\"queued_command\"") {
        return;
    }
    let Ok(r) = serde_json::from_slice::<Value>(line) else { return };
    if str_of(&r, "sessionId").is_some_and(|s| s != id) || r.get("isSidechain").and_then(Value::as_bool) == Some(true) {
        return;
    }
    let at = at_of(&r);
    let blocks = r.get("message").and_then(|m| m.get("content")).and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    match str_of(&r, "type") {
        Some("assistant") => {
            for b in blocks {
                match str_of(b, "type") {
                    Some("text") => out.extend(str_of(b, "text").and_then(words).map(|text| TalkItem::Said { text, at })),
                    // Newer models write their notes between two steps as short thinking blocks, which
                    // Claude shows. A long one is its reasoning: left out.
                    Some("thinking") => out.extend(str_of(b, "thinking").filter(|t| t.len() <= NOTE_CAP).and_then(words).map(|text| TalkItem::Noted { text, at })),
                    Some("tool_use") => {
                        let (Some(id), Some(tool)) = (str_of(b, "id"), str_of(b, "name")) else { continue };
                        let i = b.get("input").unwrap_or(&Value::Null);
                        let target = ["command", "file_path", "notebook_path", "pattern", "url", "query", "skill", "description", "prompt"].iter().find_map(|k| str_of(i, k));
                        out.push(TalkItem::Did { id: id.into(), tool: tool.into(), what: target.map(what), about: str_of(i, "description").map(super::record::cap_line).filter(|d| !d.is_empty()), at });
                    }
                    _ => {}
                }
            }
        }
        Some("user") => {
            for b in blocks.iter().filter(|b| str_of(b, "type") == Some("tool_result")) {
                if let Some(id) = str_of(b, "tool_use_id") {
                    let state = if b.get("is_error").and_then(Value::as_bool) == Some(true) { TalkState::Failed } else { TalkState::Done };
                    out.push(TalkItem::Ended { id: id.into(), state });
                }
            }
            out.extend(super::claude::brief::prompt(&r).as_deref().and_then(words).map(|text| TalkItem::You { text, at, mid: false }));
        }
        // Written while it worked: taken up in the middle of a turn, in a record of its own.
        Some("attachment") => {
            let a = &r["attachment"];
            if str_of(a, "type") == Some("queued_command") && str_of(a, "commandMode") == Some("prompt") {
                let text = match &a["prompt"] {
                    Value::String(s) => Some(s.clone()),
                    Value::Array(parts) => Some(parts.iter().filter_map(|p| str_of(p, "text")).collect::<Vec<_>>().join("\n")),
                    _ => None,
                };
                out.extend(text.and_then(|t| words(&super::record::unpaste(&t))).map(|text| TalkItem::You { text, at, mid: true }));
            }
        }
        _ => {}
    }
}

/// Whether a call failed is nowhere in Grok's transcript: `Done` is that it is over.
fn grok_item(said: grok::records::Said) -> Option<TalkItem> {
    use grok::records::Said;
    Some(match said {
        Said::Over(id) => TalkItem::Ended { id, state: TalkState::Done },
        Said::Asked { text, at } => TalkItem::You { text: words(&text)?, at, mid: false },
        Said::Told { text, .. } => TalkItem::Said { text: words(&text)?, at: None },
        Said::Call { id, name, input } => TalkItem::Did { id, tool: name, what: grok::records::target(&input).map(what), about: str_of(&input, "description").map(super::record::cap_line).filter(|d| !d.is_empty()), at: None },
    })
}

fn codex_line(line: &[u8], began: &mut bool, out: &mut Vec<TalkItem>) {
    const NEEDLES: [&[u8]; 8] = [b"\"task_started\"", b"CommandExecution\"", b"FileChange\"", b"_message\"", b"Message\"", b"_call\"", b"_call_output\"", b"\"turn_aborted\""];
    if !NEEDLES.iter().any(|n| has(line, n)) {
        return;
    }
    let Ok(r) = serde_json::from_slice::<Value>(line) else { return };
    let (at, p) = (at_of(&r), &r["payload"]);
    let id = || str_of(p, "call_id").map(str::to_owned);
    match (str_of(&r, "type"), str_of(p, "type")) {
        (Some("event_msg"), Some("task_started")) => *began = true,
        // A "legacy" history has these two; a "paginated" one the items below, never both.
        (Some("event_msg"), Some("user_message")) => out.extend(str_of(p, "message").and_then(words).map(|text| TalkItem::You { text, at, mid: !std::mem::take(began) })),
        (Some("event_msg"), Some("agent_message")) => out.extend(str_of(p, "message").and_then(words).map(|text| TalkItem::Said { text, at })),
        (Some("event_msg"), Some("item_completed")) => {
            let item = &p["item"];
            let text = || {
                let parts = item["content"].as_array().map(Vec::as_slice).unwrap_or_default();
                words(&parts.iter().filter_map(|c| str_of(c, "text")).collect::<Vec<_>>().join("\n"))
            };
            match str_of(item, "type") {
                Some("UserMessage") => out.extend(text().map(|text| TalkItem::You { text, at, mid: !std::mem::take(began) })),
                Some("AgentMessage") => out.extend(text().map(|text| TalkItem::Said { text, at })),
                // What a script (the `exec` call before it) really ran and changed, once it is over,
                // under an id of its own. The phone shows it in that call's place.
                Some(t @ ("CommandExecution" | "FileChange")) => {
                    let Some(id) = str_of(item, "id") else { return };
                    let (tool, target) = if t == "FileChange" {
                        ("apply_patch", item["changes"].as_object().map(|c| c.keys().cloned().collect::<Vec<_>>().join("\n")))
                    } else {
                        ("exec_command", item["command"].as_array().and_then(|a| a.last()).and_then(Value::as_str).map(str::to_owned))
                    };
                    let failed = str_of(item, "status") == Some("failed") || item["exit_code"].as_i64().is_some_and(|c| c != 0);
                    out.push(TalkItem::Did { id: id.into(), tool: tool.into(), what: target.as_deref().map(what), about: None, at });
                    out.push(TalkItem::Ended { id: id.into(), state: if failed { TalkState::Failed } else { TalkState::Done } });
                }
                _ => {}
            }
        }
        (Some("response_item"), Some("function_call" | "custom_tool_call" | "local_shell_call")) => {
            let Some(id) = id() else { return };
            let name = str_of(p, "name").unwrap_or("local_shell");
            if name == "wait" {
                return;
            }
            let input = str_of(p, "input").or_else(|| str_of(p, "arguments")).unwrap_or_default();
            let files = codex::records::patch_files(&input.replace("\\n", "\n"));
            let args: Value = serde_json::from_str(input).unwrap_or(Value::Null);
            let argv = p["action"]["command"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" "));
            let (tool, target) = if !files.is_empty() {
                ("apply_patch", Some(files.join("\n")))
            } else if let Some(cmd) = codex::records::script_cmd(input).or_else(|| str_of(&args, "cmd").map(str::to_owned)).or(argv) {
                ("exec_command", Some(cmd))
            } else {
                (codex::records::script_tool(input).unwrap_or(name), None)
            };
            out.push(TalkItem::Did { id, tool: tool.into(), what: target.as_deref().map(what), about: None, at });
        }
        // Whether it failed is no field of these.
        (Some("response_item"), Some("function_call_output" | "custom_tool_call_output")) => out.extend(id().map(|id| TalkItem::Ended { id, state: TalkState::Done })),
        _ => {}
    }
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
    fn says(items: &[TalkItem]) -> Vec<String> {
        items
            .iter()
            .map(|i| match i {
                TalkItem::You { text, .. } => format!("you {text}"),
                TalkItem::Said { text, .. } => format!("said {text}"),
                TalkItem::Noted { text, .. } => format!("noted {text}"),
                TalkItem::Did { id, tool, what, about, .. } => format!("did {id} {tool} {} [{}]", what.as_deref().unwrap_or("-"), about.as_deref().unwrap_or("-")),
                TalkItem::Ended { id, state } => format!("ended {id} {state:?}"),
            })
            .collect()
    }
    fn said(t: &str) -> Value {
        json!({ "type": "assistant", "sessionId": "s", "timestamp": "2026-12-22T10:00:00.000Z", "message": { "content": [{ "type": "text", "text": t }] } })
    }

    #[test]
    fn a_claude_conversation_is_what_was_said_and_done() {
        let (_d, p) = file(&[
            json!({ "type": "user", "sessionId": "s", "message": { "content": "Fix it" } }),
            json!({ "type": "user", "sessionId": "s", "isMeta": true, "message": { "content": "not the user's" } }),
            json!({ "type": "assistant", "sessionId": "s", "message": { "content": [{ "type": "thinking", "thinking": "" }, { "type": "thinking", "thinking": "r".repeat(NOTE_CAP + 1) }, { "type": "thinking", "thinking": "First the tests." }, { "type": "text", "text": "Looking." }, { "type": "tool_use", "id": "t1", "name": "Bash", "input": { "command": "npm test\nexit", "description": "Run the tests" } }] } }),
            json!({ "type": "assistant", "sessionId": "s", "isSidechain": true, "message": { "content": [{ "type": "text", "text": "a subagent's" }] } }),
            json!({ "type": "user", "sessionId": "s", "toolUseResult": {}, "message": { "content": [{ "type": "tool_result", "tool_use_id": "t1", "is_error": true, "content": "secret output" }] } }),
            json!({ "type": "attachment", "sessionId": "s", "attachment": { "type": "queued_command", "commandMode": "prompt", "prompt": "also this" } }),
            json!({ "type": "attachment", "sessionId": "s", "attachment": { "type": "queued_command", "commandMode": "task-notification", "prompt": "<task-notification>x" } }),
            json!({ "type": "assistant", "sessionId": "other", "message": { "content": [{ "type": "text", "text": "another conversation's" }] } }),
            said("Done."),
        ]);
        let r = read(&p, Kind::Claude, "s", None, 100).unwrap();
        assert_eq!(says(&r.items), ["you Fix it", "noted First the tests.", "said Looking.", "did t1 Bash npm test\nexit [Run the tests]", "ended t1 Failed", "you also this", "said Done."]);
        assert_eq!((r.from, r.to, r.more), (0, std::fs::metadata(&p).unwrap().len(), false));
        assert!(matches!(r.items.last(), Some(TalkItem::Said { at: Some(_), .. })));
    }

    /// Whether each message is known to have begun a turn: what an answer's number goes by.
    #[test]
    fn a_message_taken_up_in_the_middle_of_a_turn_says_so() {
        let mids = |r: Read1| r.items.iter().filter_map(|i| if let TalkItem::You { mid, .. } = i { Some(*mid) } else { None }).collect::<Vec<_>>();
        let (_d, p) = file(&[
            json!({ "type": "user", "sessionId": "s", "message": { "content": "Fix it" } }),
            json!({ "type": "attachment", "sessionId": "s", "attachment": { "type": "queued_command", "commandMode": "prompt", "prompt": "also this" } }),
        ]);
        assert_eq!(mids(read(&p, Kind::Claude, "s", None, 9).unwrap()), [false, true]);
        let event = |t: &str| json!({ "type": "event_msg", "payload": { "type": t, "message": "m" } });
        let (_d, p) = file(&[event("user_message"), event("task_started"), event("user_message"), event("user_message"), event("task_complete"), event("task_started")]);
        assert_eq!(mids(read(&p, Kind::Codex, "", None, 9).unwrap()), [true, false, true], "the first: no start is known");
        // The message comes after what was read already.
        let to = read(&p, Kind::Codex, "", None, 9).unwrap().to;
        std::fs::write(&p, [std::fs::read(&p).unwrap(), format!("{}\n", event("user_message")).into_bytes()].concat()).unwrap();
        assert_eq!(mids(read(&p, Kind::Codex, "", Some(to), 9).unwrap()), [false]);
    }

    #[test]
    fn what_is_new_comes_once_and_a_torn_line_waits() {
        use std::io::Write;
        let (_d, p) = file(&[said("one")]);
        let a = read(&p, Kind::Claude, "s", None, 100).unwrap();
        let same = read(&p, Kind::Claude, "s", Some(a.to), 100).unwrap();
        assert_eq!((same.items.len(), same.from, same.to), (0, a.to, a.to));
        let two = said("two").to_string();
        let mut f = std::fs::OpenOptions::new().append(true).open(&p).unwrap();
        f.write_all(&two.as_bytes()[..20]).unwrap();
        assert_eq!(read(&p, Kind::Claude, "s", Some(a.to), 100).unwrap().to, a.to, "a torn line is not passed over");
        f.write_all(&two.as_bytes()[20..]).unwrap();
        f.write_all(b"\n").unwrap();
        assert_eq!(says(&read(&p, Kind::Claude, "s", Some(a.to), 100).unwrap().items), ["said two"]);
        // A place that is no line's start, or past the end, is no place: the end of the conversation again.
        for bad in [3, 1 << 40] {
            let r = read(&p, Kind::Claude, "s", Some(bad), 100).unwrap();
            assert_eq!((says(&r.items), r.from), (vec!["said one".to_owned(), "said two".to_owned()], 0));
        }
    }

    #[test]
    fn the_last_items_and_whether_there_are_more() {
        let (_d, p) = file(&(0..10).map(|i| said(&i.to_string())).collect::<Vec<_>>());
        let r = read(&p, Kind::Claude, "s", None, 3).unwrap();
        assert_eq!((says(&r.items), r.more), (vec!["said 7".to_owned(), "said 8".to_owned(), "said 9".to_owned()], true));
        assert!(!read(&p, Kind::Claude, "s", None, 10).unwrap().more);
        // A record bigger than the first look back: it looks further.
        let (_d, p) = file(&[said("before"), json!({ "type": "progress", "x": "y".repeat(FIRST_BACK as usize + 9) })]);
        assert_eq!(says(&read(&p, Kind::Claude, "s", None, 3).unwrap().items), ["said before"]);
    }

    /// The answer is near the end, its question before the first look back; or both are.
    #[test]
    fn the_last_answer_and_its_question_however_far_back() {
        let user = |t: &str| json!({ "type": "user", "sessionId": "s", "message": { "content": t } });
        let done = |t: &str| json!({ "type": "assistant", "sessionId": "s", "message": { "stop_reason": "end_turn", "content": [{ "type": "text", "text": t }] } });
        let long = json!({ "type": "progress", "x": "y".repeat(FIRST_BACK as usize + 9) });
        let (_d, p) = file(&[user("one"), done("first"), user("two"), long.clone(), done("second")]);
        let (_d2, q) = file(&[user("one"), done("first"), user("two"), done("second"), long]);
        for p in [p, q] {
            assert_eq!(last_answer(&p, Kind::Claude, "s").unwrap(), Some(("second".into(), Some("two".into()), None)));
        }
    }

    /// `cargo test -p kaava-supervisor --release --lib agents::talk::tests::long_transcripts --
    /// --ignored --nocapture`: a made-up conversation of 60 MB, most of it what tools printed.
    #[test]
    #[ignore = "perf: run in release with --ignored --nocapture"]
    fn long_transcripts() {
        let turn = |i: usize| {
            let at = "2026-12-22T10:00:00.000Z";
            let out = format!("line {i} of what a tool printed, \"quoted\"\n").repeat(200);
            [
                json!({ "type": "user", "sessionId": "s", "timestamp": at, "message": { "content": format!("Do {i}") } }),
                json!({ "type": "assistant", "sessionId": "s", "timestamp": at, "message": { "stop_reason": "tool_use", "content": [{ "type": "text", "text": "Looking." }, { "type": "tool_use", "id": format!("t{i}"), "name": "Bash", "input": { "command": "npm test" } }] } }),
                json!({ "type": "user", "sessionId": "s", "timestamp": at, "toolUseResult": { "stdout": out }, "message": { "content": [{ "type": "tool_result", "tool_use_id": format!("t{i}"), "content": out }] } }),
                json!({ "type": "assistant", "sessionId": "s", "timestamp": at, "message": { "stop_reason": "end_turn", "content": [{ "type": "text", "text": "Done. ".repeat(50) }] } }),
            ]
        };
        let (_d, p) = file(&(0..3200).flat_map(turn).collect::<Vec<_>>());
        println!("{} MiB", std::fs::metadata(&p).unwrap().len() >> 20);
        let best = |name: &str, f: &dyn Fn()| {
            let best = (0..7).map(|_| { let t = std::time::Instant::now(); f(); t.elapsed() }).min().unwrap();
            println!("{name:28} {best:?}");
        };
        best("its last answer", &|| assert!(last_answer(&p, Kind::Claude, "s").unwrap().is_some()));
        best("the same, 64 MiB read", &|| assert!(super::super::claude::brief::answer(&super::super::transcript::tail(&p, MAX_BACK).unwrap(), "s").is_some()));
        for most in [80, 600, 10_000] {
            best(&format!("its last {most} items"), &|| drop(read(&p, Kind::Claude, "s", None, most).unwrap()));
        }
    }

    #[test]
    fn real_codex_conversations_of_both_kinds() {
        let of = |n: &str| says(&read(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/codex").join(n), Kind::Codex, "", None, 100).unwrap().items);
        let a = of("recorded-0.179-turns.rollout");
        assert!(a[0].starts_with("you Run the shell command git log"), "{a:?}");
        assert!(a[1].starts_with("said I\u{2019}ll check the latest commit"), "{a:?}");
        assert!(a[2].contains(" exec_command git log --oneline -1\nGet-Content calc.py [-]"), "{a:?}");
        assert_eq!(&a[a.len() - 2..], ["you Reply with just the word DONE.", "said DONE"]);
        let b = of("legacy.rollout");
        assert_eq!(b.iter().filter(|l| l.starts_with("said")).collect::<Vec<_>>(), ["said Fixed."], "once, not once a kind of record");
        assert!(b.iter().any(|l| l == "ended call_exec_1 Done"), "{b:?}");
        // Each of these messages began a turn of its own.
        let r = read(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/codex/recorded-0.179-turns.rollout"), Kind::Codex, "", None, 100).unwrap();
        assert!(r.items.iter().all(|i| !matches!(i, TalkItem::You { mid: true, .. })), "{:?}", r.items);
        assert!(b.iter().any(|l| l == "did call_patch_1 apply_patch src/lib.rs\nnotes/lint.md [-]"), "{b:?}");
    }

    #[test]
    fn what_a_codex_script_really_ran_and_whether_it_failed() {
        let call = |id: &str, input: &str| json!({ "type": "response_item", "payload": { "type": "custom_tool_call", "call_id": id, "name": "exec", "input": input } });
        let item = |v: Value| json!({ "type": "event_msg", "payload": { "type": "item_completed", "item": v } });
        let (_d, p) = file(&[
            call("c1", r#"await eval(load("run"))("npm test")"#),
            item(json!({ "type": "CommandExecution", "id": "exec-1", "command": ["pwsh", "-Command", "npm test"], "status": "failed", "exit_code": 1 })),
            item(json!({ "type": "CommandExecution", "id": "exec-2", "command": ["pwsh", "-Command", "ls"], "status": "completed", "exit_code": 0 })),
            item(json!({ "type": "FileChange", "id": "exec-3", "status": "completed", "changes": { "a.rs": {} } })),
            call("c2", "text(await tools.web__run({}))"),
            call("c3", "await tools.write_stdin({session_id:5})"),
        ]);
        let got = says(&read(&p, Kind::Codex, "", None, 100).unwrap().items);
        assert_eq!(got, ["did c1 exec - [-]", "did exec-1 exec_command npm test [-]", "ended exec-1 Failed", "did exec-2 exec_command ls [-]", "ended exec-2 Done", "did exec-3 apply_patch a.rs [-]", "ended exec-3 Done", "did c2 web__run - [-]", "did c3 exec - [-]"]);
    }

    #[test]
    fn a_long_text_is_cut_and_says_so() {
        let (_d, p) = file(&[said(&"é".repeat(TEXT_CAP))]);
        let r = read(&p, Kind::Claude, "s", None, 3).unwrap();
        let Some(TalkItem::Said { text, .. }) = r.items.first() else { panic!() };
        assert!(text.ends_with('…') && text.len() <= TEXT_CAP + 3, "{}", text.len());
    }

    /// Grok's: what is new is read with what came just before it, so a call begun before is ended after,
    /// and a message written again is not told again; a last line half written waits.
    #[test]
    fn a_grok_conversation_goes_on_where_it_was_left() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("t.jsonl");
        let you = r#"{"role":"user","message":{"content":[{"type":"text","text":"<timestamp>Monday, Jan 5, 2026, 3:04 PM (UTC-5)</timestamp> <user_query>Fix it</user_query>"}]}}"#;
        let call = r#"{"role":"assistant","message":{"content":[{"type":"text","text":"Looking."},{"type":"tool_use","id":"t1","name":"Shell","input":{"command":"npm test"}}]}}"#;
        let done = r#"{"role":"assistant","message":{"content":[{"type":"text","text":"Fixed."}]}}"#;
        std::fs::write(&p, format!("{you}\nnot json\n{call}\n{}", &you[..40])).unwrap();
        let a = read(&p, Kind::Grok, "s", None, 50).unwrap();
        assert!(matches!(&a.items[..], [TalkItem::You { text, at: Some(_), .. }, TalkItem::Said { .. }, TalkItem::Did { tool, what: Some(w), .. }] if text == "Fix it" && tool == "Shell" && w == "npm test"), "{:?}", a.items);
        std::fs::write(&p, format!("{you}\nnot json\n{call}\n{you}\n{done}\n")).unwrap();
        let b = read(&p, Kind::Grok, "s", Some(a.to), 50).unwrap();
        assert!(matches!(&b.items[..], [TalkItem::Ended { id, state: TalkState::Done }, TalkItem::Said { text, .. }] if id == "t1" && text == "Fixed."), "{:?}", b.items);
        assert_eq!(last_answer(&p, Kind::Grok, "s").unwrap(), Some(("Fixed.".into(), Some("Fix it".into()), None)));
    }
}
