//! Grok's transcript: a line per message, `{"role":"user"|"assistant","message":{"content":[…]}}`, its blocks
//! `text` and `tool_use` (`id`, `name`, `input`). It is read by one walk ([`Walk`]) for every surface: the
//! phone's chat, the call it runs now, the last answer.
//!
//! What it does **not** hold, so is not told: a call's output, whether one failed, and any time but a user
//! message's, to the minute. So:
//! - a call is over when the next message comes (or its turn ends: `agents::calls`); never said to have failed;
//! - an assistant message with no call in it ends its turn: the turn's answer. (In every session looked at.)
//!
//! **A user message** is `<timestamp>…</timestamp> <user_query>…</user_query>`. The same one is written again
//! in the middle of a long turn: told once. Text in another tag is Grok's own, for the model: left out.
//!
//! The names of its shell and edit tools' fields are **unverified** (no session with one was seen): each is
//! looked for by the few names in use, and one not found is told by the tool's name alone. No subagent's file
//! is named, so none is told.

use std::path::Path;

use serde_json::Value;

use super::HOST;
use crate::agents::{
    clock,
    record::{Batch, Event, FileEdit, Prompt, cap_line},
    tail::{Parsed, RecordParser},
};

/// The tools that change a file, by either name Grok shows them by.
const EDITS: [&str; 6] = ["StrReplace", "Write", "EditNotebook", "Delete", "search_replace", "write"];
const PATHS: [&str; 5] = ["file_path", "target_file", "notebook_path", "path", "target_notebook"];

/// What one line says.
#[derive(Debug, PartialEq)]
pub enum Said {
    /// Call `id` is over.
    Over(String),
    /// The user's message, and when (Unix ms, to the minute).
    Asked {
        text: String,
        at: Option<u64>,
    },
    /// The agent's words; `answer`: the end of its turn.
    Told {
        text: String,
        answer: bool,
    },
    Call {
        id: String,
        name: String,
        input: Value,
    },
}

/// What lines carry to the next.
#[derive(Debug, Default)]
pub struct Walk {
    open: Vec<String>,
    /// The message not answered yet.
    asked: Option<String>,
}

impl Walk {
    /// What `line` says; nothing for one that will not parse or is not a message's.
    pub fn line(&mut self, line: &[u8]) -> Vec<Said> {
        if memchr::memmem::find(line, b"\"role\"").is_none() {
            return Vec::new();
        }
        let Ok(r) = serde_json::from_slice::<Value>(line) else { return Vec::new() };
        let blocks = r["message"]["content"].as_array().map(Vec::as_slice).unwrap_or_default();
        let mut out = Vec::new();
        match r["role"].as_str() {
            Some("user") => {
                for text in texts(blocks) {
                    let Some((text, at)) = asked(text) else { continue };
                    if self.asked.as_deref() != Some(text) {
                        out.extend(self.over());
                        self.asked = Some(text.to_owned());
                        out.push(Said::Asked { text: text.to_owned(), at });
                    }
                }
            }
            Some("assistant") => {
                out.extend(self.over());
                let answer = !blocks.iter().any(|b| b["type"] == "tool_use");
                for b in blocks {
                    match b["type"].as_str() {
                        Some("text") => {
                            if let Some(text) = b["text"].as_str().filter(|t| !t.trim().is_empty()) {
                                out.push(Said::Told { text: text.to_owned(), answer });
                                if answer {
                                    self.asked = None;
                                }
                            }
                        }
                        Some("tool_use") => {
                            let (Some(id), Some(name)) = (b["id"].as_str(), b["name"].as_str()) else { continue };
                            self.open.push(id.to_owned());
                            out.push(Said::Call { id: id.to_owned(), name: name.to_owned(), input: b["input"].clone() });
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        out
    }

    fn over(&mut self) -> Vec<Said> {
        self.open.drain(..).map(Said::Over).collect()
    }
}

fn texts(blocks: &[Value]) -> impl Iterator<Item = &str> {
    blocks.iter().filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str())
}

/// The user's own words in a user message, and when; `None`: Grok's own, or nothing.
fn asked(text: &str) -> Option<(&str, Option<u64>)> {
    let mut rest = text.trim();
    let mut at = None;
    if let Some((time, after)) = rest.strip_prefix("<timestamp>").and_then(|t| t.split_once("</timestamp>")) {
        at = time_of(time);
        rest = after.trim_start();
    }
    let words = match rest.strip_prefix("<user_query>") {
        // To its last end: the message may name the tag itself.
        Some(q) => q.rsplit_once("</user_query>").map_or(q, |(q, _)| q),
        // A tag of its own around the whole (`<mcp_meta_tools>`…): not the user's.
        None if own_tag(rest) => return None,
        None => rest,
    };
    let words = words.trim();
    (!words.is_empty()).then_some((words, at))
}

fn own_tag(text: &str) -> bool {
    let Some(name) = text.strip_prefix('<').and_then(|t| t.split(['>', ' ', '\n']).next()) else { return false };
    name.contains('_') && name.bytes().all(|b| b.is_ascii_lowercase() || b == b'_') && text.contains(&format!("</{name}>"))
}

/// `Monday, Jan 5, 2026, 3:04 PM (UTC-5)` in Unix ms; `None` for any other form.
fn time_of(text: &str) -> Option<u64> {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let mut parts = text.trim().split(", ").skip(1);
    let (month, day) = parts.next()?.split_once(' ')?;
    let month = MONTHS.iter().position(|m| month.starts_with(m))? + 1;
    let (day, year) = (day.parse::<u32>().ok()?, parts.next()?.parse::<u32>().ok()?);
    let (time, zone) = parts.next()?.split_once(" (UTC")?;
    let (time, half) = time.split_once(' ')?;
    let (hour, minute) = time.split_once(':')?;
    let hour = hour.parse::<u32>().ok().filter(|h| (1..=12).contains(h))? % 12 + if half == "PM" { 12 } else { 0 };
    let minute = minute.parse::<u32>().ok()?;
    let ahead = offset(zone.strip_suffix(')')?)?;
    let local = clock::parse(&format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:00Z"))?;
    u64::try_from(i64::try_from(local).ok()? - ahead).ok()
}

/// `-5`, `+5:30`, `+00:00` or nothing, in ms ahead of UTC.
fn offset(zone: &str) -> Option<i64> {
    if zone.is_empty() {
        return Some(0);
    }
    let (sign, rest) = zone.strip_prefix('-').map(|r| (-1, r)).or_else(|| zone.strip_prefix('+').map(|r| (1, r)))?;
    let (h, m) = rest.split_once(':').unwrap_or((rest, "0"));
    Some(sign * i64::from(u32::from(h.parse::<u8>().ok()?) * 60 + u32::from(m.parse::<u8>().ok()?)) * 60_000)
}

/// What a call is about: its command, its file, its search.
pub fn target(input: &Value) -> Option<&str> {
    ["command", "file_path", "target_file", "notebook_path", "target_notebook", "pattern", "glob_pattern", "path", "url", "search_term", "query", "toolName", "description", "prompt"].iter().find_map(|k| input[*k].as_str()).filter(|t| !t.trim().is_empty())
}

/// The file a call changes, if it is one that does and says which.
pub fn edited<'a>(name: &str, input: &'a Value) -> Option<&'a str> {
    EDITS.contains(&name).then(|| PATHS.iter().find_map(|k| input[*k].as_str())).flatten().filter(|p| !p.is_empty())
}

/// What such a call took out and put in, where its fields are known: the lines of a diff.
pub fn change(input: &Value) -> Option<String> {
    let of = |keys: &[&str]| keys.iter().find_map(|k| input[*k].as_str());
    let each = |text: &str, mark: char| text.lines().map(|l| format!("{mark}{l}")).collect::<Vec<_>>();
    let lines = match (of(&["old_string", "old_str"]), of(&["new_string", "new_str"])) {
        (Some(old), Some(new)) => [each(old, '-'), each(new, '+')].concat(),
        _ => each(of(&["contents", "content"])?, '+'),
    };
    Some(lines.join("\n"))
}

#[derive(Debug, PartialEq)]
pub struct Answer {
    pub text: String,
    pub prompt: Option<String>,
    pub asked_at: Option<u64>,
    /// Nothing was asked after it.
    pub last: bool,
}

/// The last answer `lines` hold, and what it answers.
pub fn answer<'a>(lines: impl Iterator<Item = &'a [u8]>) -> Option<Answer> {
    let (mut walk, mut asked, mut found) = (Walk::default(), None, None::<Answer>);
    for line in lines {
        let mut texts = Vec::new();
        for said in walk.line(line) {
            match said {
                Said::Asked { text, at } => {
                    if let Some(a) = &mut found {
                        a.last = false;
                    }
                    asked = Some((text, at));
                }
                Said::Told { text, answer: true } => texts.push(text),
                _ => {}
            }
        }
        if !texts.is_empty() {
            let (prompt, asked_at) = asked.take().unzip();
            found = Some(Answer { text: texts.join("\n\n"), prompt, asked_at: asked_at.flatten(), last: true });
        }
    }
    found
}

/// When the last turn of the conversation whose transcript is `path` ended, by Grok's `usage.json`, as a
/// record's time is written; `None` if that is before `asked_at` (not written yet).
pub fn ended_at(path: &Path, asked_at: Option<u64>) -> Option<String> {
    let id = path.file_stem()?;
    let host = path.ancestors().find(|p| p.file_name().is_some_and(|n| n == HOST))?;
    let usage: Value = serde_json::from_slice(&std::fs::read(host.join("sessions").join(id).join("usage.json")).ok()?).ok()?;
    let text = usage["turns"].as_array()?.last()?["endedAt"].as_str()?;
    let (time, zone) = match text.strip_suffix('Z') {
        Some(t) => (t, ""),
        None => text.split_at_checked(text.len().checked_sub(6)?)?,
    };
    let at = u64::try_from(i64::try_from(clock::parse(&format!("{time}Z"))?).ok()? - offset(zone)?).ok()?;
    asked_at.is_none_or(|asked| asked <= at).then(|| clock::iso(at))
}

/// Its transcript as neutral events.
#[derive(Debug, Default)]
pub struct GrokRecords(Walk);

impl RecordParser for GrokRecords {
    fn line(&mut self, _file: &Path, line: &[u8], out: &mut Batch) -> Parsed {
        let said = self.0.line(line);
        let parsed = Parsed { records: !said.is_empty(), usage: false };
        for s in said {
            match s {
                Said::Over(id) => out.events.push(Event::ToolResult { id, is_error: false, interrupted: false, sidechain: false, at: None, async_agent: None, agent: None, background_task: None }),
                Said::Asked { text, at } => out.prompts.push(Prompt::of(&text, at, false)),
                Said::Told { .. } => {}
                Said::Call { id, name, input } => {
                    if let Some(path) = edited(&name, &input) {
                        out.edits.push(FileEdit { id: Some(id.clone()), path: path.to_owned(), cwd: None, sidechain: false, at: None });
                    }
                    out.events.push(Event::ToolUse { id, target: target(&input).map(cap_line), name, sidechain: false, at: None, agent: None, todos: None, background: None });
                }
            }
        }
        parsed
    }

    fn restart(&mut self) {
        self.0 = Walk::default();
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn user(text: &str) -> String {
        json!({ "role": "user", "message": { "content": [{ "type": "text", "text": text }] } }).to_string()
    }
    fn query(text: &str) -> String {
        user(&format!("<timestamp>Monday, Jan 5, 2026, 3:04 PM (UTC-5)</timestamp>\n<user_query>\n{text}\n</user_query>"))
    }
    fn agent(blocks: Value) -> String {
        json!({ "role": "assistant", "message": { "content": blocks } }).to_string()
    }
    fn text(t: &str) -> Value {
        json!({ "type": "text", "text": t })
    }
    fn call(id: &str, name: &str, input: Value) -> Value {
        json!({ "type": "tool_use", "id": id, "name": name, "input": input })
    }
    fn at() -> u64 {
        clock::parse("2026-01-05T20:04:00Z").unwrap()
    }

    #[test]
    fn a_turn_is_told_in_order_and_its_message_once() {
        let mut w = Walk::default();
        assert_eq!(w.line(user("<mcp_meta_tools>\nfor the model\n</mcp_meta_tools>").as_bytes()), []);
        assert_eq!(w.line(query("Look it up").as_bytes()), [Said::Asked { text: "Look it up".into(), at: Some(at()) }]);
        let input = json!({ "url": "https://example.com/a" });
        let said = w.line(agent(json!([text("First the page."), call("t1", "WebFetch", input.clone()), call("t2", "Grep", json!({}))])).as_bytes());
        assert_eq!(said.len(), 3);
        assert_eq!(said[0], Said::Told { text: "First the page.".into(), answer: false });
        assert_eq!(said[1], Said::Call { id: "t1".into(), name: "WebFetch".into(), input });
        assert_eq!(w.line(query("Look it up").as_bytes()), [], "written again in its turn: neither told nor the calls' end");
        assert_eq!(w.line(agent(json!([text("It says so.")])).as_bytes()), [Said::Over("t1".into()), Said::Over("t2".into()), Said::Told { text: "It says so.".into(), answer: true }]);
        assert_eq!(w.line(query("Look it up").as_bytes()).len(), 1, "asked again after its answer");
        // Stopped, and another message instead: its calls are over.
        w.line(agent(json!([call("t3", "Shell", json!({ "command": "npm test" }))])).as_bytes());
        assert_eq!(w.line(query("Stop, do this").as_bytes())[0], Said::Over("t3".into()));
    }

    #[test]
    fn bad_lines_and_unknown_ones_say_nothing() {
        let mut w = Walk::default();
        for line in ["", "{", "[]", "null", "{\"role\":\"user\"", "{\"role\":\"system\",\"message\":{\"content\":[{\"type\":\"text\",\"text\":\"x\"}]}}", "{\"role\":\"assistant\"}", "{\"role\":\"assistant\",\"message\":{\"content\":\"x\"}}", "{\"role\":\"assistant\",\"message\":{\"content\":[{\"type\":\"later\"},{\"type\":\"tool_use\"},null]}}"] {
            assert_eq!(w.line(line.as_bytes()), [], "{line}");
        }
        assert_eq!(w.line(b"\"role\"\xff\xfe"), []);
    }

    #[test]
    fn the_users_words_are_told_from_groks() {
        assert_eq!(asked("just words"), Some(("just words", None)));
        assert_eq!(asked("<b>bold</b> is html"), Some(("<b>bold</b> is html", None)));
        assert_eq!(asked("<user_query>say </user_query> twice</user_query>"), Some(("say </user_query> twice", None)));
        assert_eq!(asked("<timestamp>later</timestamp> <user_query>x</user_query>"), Some(("x", None)), "a time it can't read");
        assert_eq!(asked("<user_query>  </user_query>"), None);
        assert_eq!(asked("<system_reminder>x</system_reminder>"), None);
    }

    #[test]
    fn a_messages_time_is_read_with_its_zone() {
        let ms = |s: &str| Some(clock::parse(s).unwrap());
        assert_eq!(time_of("Monday, Jan 5, 2026, 3:04 PM (UTC-5)"), ms("2026-01-05T20:04:00Z"));
        assert_eq!(time_of("Thursday, Dec 31, 2026, 11:30 PM (UTC-5)"), ms("2027-01-01T04:30:00Z"));
        assert_eq!(time_of("Monday, Jan 5, 2026, 12:04 AM (UTC+5:30)"), ms("2026-01-04T18:34:00Z"));
        assert_eq!(time_of("Monday, Jan 5, 2026, 12:04 PM (UTC)"), ms("2026-01-05T12:04:00Z"));
        for bad in ["", "yesterday", "Monday, Jan 5, 2026, 13:04 PM (UTC)", "Monday, Foo 5, 2026, 1:04 PM (UTC)", "Monday, Jan 5, 2026, 1:04 PM"] {
            assert_eq!(time_of(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_records_name_calls_files_and_messages() {
        let mut p = GrokRecords::default();
        let mut b = Batch::default();
        let long = format!("cargo test {}\nsecond", "x".repeat(200));
        let edit = json!({ "path": "src/a.rs", "old_string": "1", "new_string": "2" });
        let calls = json!([call("a", "Shell", json!({ "command": long })), call("b", "StrReplace", edit), call("c", "Mystery", json!({ "n": 1 }))]);
        for l in [query("Fix it"), agent(calls), agent(json!([text("Done.")]))] {
            p.line(Path::new("x"), l.as_bytes(), &mut b);
        }
        assert!(b.prompts.len() == 1 && b.prompts[0].matches(crate::agents::record::prompt_hash("Fix it")) && b.prompts[0].at == Some(at()));
        assert_eq!(b.edits.iter().map(|e| (e.id.as_deref(), e.path.as_str())).collect::<Vec<_>>(), [(Some("b"), "src/a.rs")]);
        let calls: Vec<_> = b.events.iter().filter_map(|e| if let Event::ToolUse { target, .. } = e { Some(target.as_deref()) } else { None }).collect();
        assert!(calls[0].unwrap().ends_with('…'), "one line, cut: {calls:?}");
        assert_eq!(calls[1..], [Some("src/a.rs"), None]);
        assert_eq!(b.events.iter().filter(|e| matches!(e, Event::ToolResult { is_error: false, .. })).count(), 3);
    }

    #[test]
    fn the_last_answer_is_a_turns_end_with_what_it_answers() {
        let get = |lines: &[String]| answer(lines.iter().map(|l| l.as_bytes()));
        let mut lines = vec![query("One"), agent(json!([text("A note."), call("t", "Grep", json!({}))]))];
        assert_eq!(get(&lines), None, "a note between steps is no answer");
        lines.push(agent(json!([text("First."), text("And more.")])));
        let one = Answer { text: "First.\n\nAnd more.".into(), prompt: Some("One".into()), asked_at: Some(at()), last: true };
        assert_eq!(get(&lines), Some(one));
        assert_eq!(get(&lines[2..]).unwrap().prompt, None, "its question is further back");
        lines.push(query("Two"));
        let a = get(&lines).unwrap();
        assert!(a.prompt.as_deref() == Some("One") && !a.last);
        lines.push(agent(json!([text("Second.")])));
        assert_eq!(get(&lines).map(|a| (a.text, a.prompt)), Some(("Second.".into(), Some("Two".into()))));
    }

    #[test]
    fn a_turns_end_is_read_from_its_usage() {
        let d = tempfile::tempdir().unwrap();
        let id = "019ac3f2-7d4e-7a10-9b2c-3e5f6a7b8c9d";
        let path = d.path().join(format!(r"agent-host\projects\p\agent-transcripts\{id}\{id}.jsonl"));
        let dir = d.path().join(r"agent-host\sessions").join(id);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(ended_at(&path, None), None);
        let write = |t: &str| std::fs::write(dir.join("usage.json"), json!({ "turns": [{ "endedAt": "2020-01-01T00:00:00Z" }, { "endedAt": t }] }).to_string()).unwrap();
        write("2026-01-05T15:05:06.123456789-05:00");
        assert_eq!(ended_at(&path, Some(at())).as_deref(), Some("2026-01-05T20:05:06.123Z"));
        assert_eq!(ended_at(&path, Some(at() + 120_000)), None, "an earlier turn's");
        write("2026-01-05T20:05:06Z");
        assert_eq!(ended_at(&path, None).as_deref(), Some("2026-01-05T20:05:06.000Z"));
        for bad in ["", "soon", "é5:00"] {
            write(bad);
            assert_eq!(ended_at(&path, None), None, "{bad}");
        }
    }
}
