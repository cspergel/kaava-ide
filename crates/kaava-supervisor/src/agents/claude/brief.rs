//! The transcript part of the recovery brief (Phase 1 plan, Task 12; C§7), pure: a transcript's
//! tail ([`Window`]) in, the capped items out. Only records of the conversation asked for count
//! (another program's file is never read, L18); unknown records and fields are ignored, and a line
//! that will not parse is counted, never guessed at.
//!
//! - **Last prompt:** the last main-chain `user` record that is not meta, not a compaction
//!   summary, not a tool result, whose text is not a command wrapper (`<command-name>/x` reads as
//!   `/x`). **Last reply:** the last main-chain `assistant` text. 500 characters each.
//! - **In flight:** the last main-chain `tool_use` with no `tool_result` of its id after it, else
//!   the last `tool_result` marked `toolDenialKind: "interrupted"` (a resume's own record of it):
//!   its tool and command or file, 200 characters, "interrupted: outcome unknown".
//! - **Files touched:** `Write`, `Edit`, `MultiEdit`, `NotebookEdit` and `file-history-delta`
//!   paths, 100 at most (the latest); "since <time>" when the window started past the file's start.
//! - **Lost:** `Agent` calls launched async (`status: "async_launched"`) with no later
//!   `<task-notification>` naming their agent.
//! - **Compaction:** the last `compact_boundary`: "compacted at <time> (<trigger>)".
//! - **The git base** of a `--worktree` session: its `originalHeadCommit`.
//!
//! The forward pass parses only lines that hold one of [`NEEDLES`] (a byte search first); the last
//! prompt and reply come from a backward pass that stops once it has both.

use std::collections::{HashMap, HashSet};

use kaava_ipc::Brief;
use serde_json::Value;

use super::transcript::Window;

pub const TEXT_CAP: usize = 500;
pub const CALL_CAP: usize = 200;
pub const FILES_CAP: usize = 100;
pub const PATH_CAP: usize = 260;
pub const LOST_CAP: usize = 20;

/// A line matters to the forward pass only if it holds one of these.
const NEEDLES: [&[u8]; 7] = [b"tool_use", b"trackingPath", b"compact_boundary", b"worktreeSession", b"task-notification", b"toolDenialKind", b"async_launched"];

const WRAPPERS: [&str; 4] = ["<local-command", "<task-notification>", "<system-reminder>", "<command-message>"];

/// The transcript part of the brief of conversation `id`, from `w`.
pub fn build(w: &Window, id: &str) -> Brief {
    let mut b = Brief { conversation_id: Some(id.to_owned()), saved: true, ..Brief::default() };
    let finders: Vec<memchr::memmem::Finder<'_>> = NEEDLES.iter().map(memchr::memmem::Finder::new).collect();
    let mut calls: Vec<(String, String)> = Vec::new(); // (tool_use id, its summary), in order
    let mut answered: HashSet<String> = HashSet::new();
    let mut interrupted: Option<String> = None;
    let mut files: Vec<String> = Vec::new();
    let mut agents: HashMap<String, String> = HashMap::new(); // Agent tool_use id -> description
    let mut launched: Vec<(String, String)> = Vec::new(); // (agent id, description)
    let mut finished: HashSet<String> = HashSet::new();
    let mut first_time: Option<String> = None;
    for line in w.records() {
        if !finders.iter().any(|f| f.find(line).is_some()) {
            continue;
        }
        let Ok(r) = serde_json::from_slice::<Value>(line) else {
            b.unreadable += 1;
            continue;
        };
        if !ours(&r, id) {
            continue;
        }
        if first_time.is_none() {
            first_time = text(&r, "timestamp");
        }
        let sidechain = r.get("isSidechain").and_then(Value::as_bool).unwrap_or(false);
        match r.get("type").and_then(Value::as_str) {
            Some("assistant") if !sidechain => {
                for c in blocks(&r) {
                    if c.get("type").and_then(Value::as_str) != Some("tool_use") {
                        continue;
                    }
                    let (Some(cid), Some(name)) = (text(c, "id"), text(c, "name")) else { continue };
                    let input = c.get("input");
                    let arg = input.and_then(|i| text(i, "command").or_else(|| text(i, "file_path")).or_else(|| text(i, "notebook_path")).or_else(|| text(i, "description")));
                    if matches!(name.as_str(), "Write" | "Edit" | "MultiEdit" | "NotebookEdit")
                        && let Some(p) = input.and_then(|i| text(i, "file_path").or_else(|| text(i, "notebook_path")))
                    {
                        touch(&mut files, p);
                    }
                    if name == "Agent" {
                        agents.insert(cid.clone(), input.and_then(|i| text(i, "description")).unwrap_or_else(|| "a subagent".into()));
                    }
                    calls.push((cid, arg.map_or(name.clone(), |a| format!("{name}: {a}"))));
                }
            }
            Some("user") if !sidechain => {
                for c in blocks(&r) {
                    if c.get("type").and_then(Value::as_str) == Some("tool_result")
                        && let Some(cid) = text(c, "tool_use_id")
                    {
                        if r.get("toolDenialKind").and_then(Value::as_str) == Some("interrupted") {
                            interrupted = Some(cid.clone());
                        }
                        let tur = r.get("toolUseResult");
                        if tur.and_then(|t| text(t, "status")).as_deref() == Some("async_launched")
                            && let Some(agent) = tur.and_then(|t| text(t, "agentId"))
                        {
                            launched.push((agent, agents.get(&cid).cloned().unwrap_or_else(|| "a subagent".into())));
                        }
                        answered.insert(cid);
                    }
                }
                if let Some(s) = content_text(&r) {
                    for agent in task_ids(&s) {
                        finished.insert(agent);
                    }
                }
            }
            Some("file-history-delta") => {
                if let Some(p) = text(&r, "trackingPath") {
                    touch(&mut files, p);
                }
            }
            Some("system") if text(&r, "subtype").as_deref() == Some("compact_boundary") => {
                let trigger = r.get("compactMetadata").and_then(|m| text(m, "trigger")).unwrap_or_else(|| "auto".into());
                b.compacted = Some(format!("compacted at {} ({trigger})", text(&r, "timestamp").unwrap_or_else(|| "an unknown time".into())));
            }
            Some("worktree-state") => {
                if let Some(base) = r.get("worktreeSession").and_then(|s| text(s, "originalHeadCommit")) {
                    b.git_base = Some(base);
                }
            }
            _ => {}
        }
    }
    let open = calls.iter().rev().find(|(cid, _)| !answered.contains(cid));
    let lost_call = interrupted.map(|cid| calls.iter().find(|(c, _)| *c == cid).map_or_else(|| "a tool call".to_owned(), |(_, s)| s.clone()));
    b.in_flight = open.map(|(_, s)| s.clone()).or(lost_call).map(|s| format!("{} (interrupted: outcome unknown)", cap(&s, CALL_CAP)));
    let start = files.len().saturating_sub(FILES_CAP);
    b.files = files[start..].to_vec();
    if w.cut {
        b.files_since = first_time;
    }
    b.lost = launched.into_iter().filter(|(a, _)| !finished.contains(a)).map(|(_, d)| format!("{} (was still running, lost)", cap(&d, CALL_CAP))).take(LOST_CAP).collect();
    // Backward: the last prompt and the last reply (only lines that can be one are parsed).
    let (user, assistant) = (memchr::memmem::Finder::new(b"\"user\""), memchr::memmem::Finder::new(b"\"assistant\""));
    for line in w.records().rev() {
        if b.last_prompt.is_some() && b.last_reply.is_some() {
            break;
        }
        if user.find(line).is_none() && assistant.find(line).is_none() {
            continue;
        }
        let Ok(r) = serde_json::from_slice::<Value>(line) else { continue };
        if !ours(&r, id) || r.get("isSidechain").and_then(Value::as_bool).unwrap_or(false) {
            continue;
        }
        match r.get("type").and_then(Value::as_str) {
            Some("user") if b.last_prompt.is_none() => b.last_prompt = prompt(&r).map(|p| cap(&p, TEXT_CAP)),
            Some("assistant") if b.last_reply.is_none() => {
                b.last_reply = blocks(&r).iter().filter(|c| c.get("type").and_then(Value::as_str) == Some("text")).filter_map(|c| text(c, "text")).next_back().map(|t| cap(&t, TEXT_CAP));
            }
            _ => {}
        }
    }
    b
}

/// The last answer conversation `id` finished (its text blocks), what it answers, and when: Kaava
/// Remote's Read. An answer still being written counts only if there is no finished one.
pub fn answer(w: &Window, id: &str) -> Option<(String, Option<String>, Option<String>)> {
    let mut found: Option<(String, Option<String>, bool)> = None;
    for line in w.records().rev() {
        let Ok(r) = serde_json::from_slice::<Value>(line) else { continue };
        if !ours(&r, id) || r.get("isSidechain").and_then(Value::as_bool).unwrap_or(false) {
            continue;
        }
        match r.get("type").and_then(Value::as_str) {
            Some("assistant") if !found.as_ref().is_some_and(|f| f.2) => {
                let done = r.get("message").and_then(|m| text(m, "stop_reason")).is_some_and(|s| s == "end_turn");
                let words: Vec<String> = blocks(&r).iter().filter(|c| c.get("type").and_then(Value::as_str) == Some("text")).filter_map(|c| text(c, "text")).filter(|t| !t.trim().is_empty()).collect();
                if !words.is_empty() && (done || found.is_none()) {
                    found = Some((words.join("\n\n"), text(&r, "timestamp"), done));
                }
            }
            Some("user") if found.as_ref().is_some_and(|f| f.2) => {
                if let Some(p) = prompt(&r) {
                    return found.map(|(t, at, _)| (t, Some(p), at));
                }
            }
            _ => {}
        }
    }
    found.map(|(t, at, _)| (t, None, at))
}

/// A record of conversation `id` (records with no session id, like `file-history-delta`, count).
fn ours(r: &Value, id: &str) -> bool {
    r.get("sessionId").and_then(Value::as_str).is_none_or(|s| s == id)
}

fn text(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(str::to_owned)
}

fn blocks(r: &Value) -> Vec<&Value> {
    match r.get("message").and_then(|m| m.get("content")) {
        Some(Value::Array(a)) => a.iter().collect(),
        _ => Vec::new(),
    }
}

/// A user record's text: its string content, or its text blocks joined.
pub(super) fn content_text(r: &Value) -> Option<String> {
    match r.get("message").and_then(|m| m.get("content")) {
        Some(Value::String(s)) => Some(s.clone()),
        Some(Value::Array(a)) => {
            let t: Vec<&str> = a.iter().filter(|c| c.get("type").and_then(Value::as_str) == Some("text")).filter_map(|c| c.get("text").and_then(Value::as_str)).collect();
            (!t.is_empty()).then(|| t.join("\n"))
        }
        _ => None,
    }
}

/// What the user asked in record `r`, if it is a prompt (see the module docs).
pub(crate) fn prompt(r: &Value) -> Option<String> {
    let flag = |k: &str| r.get(k).and_then(Value::as_bool).unwrap_or(false);
    if flag("isMeta") || flag("isCompactSummary") || r.get("toolUseResult").is_some() {
        return None;
    }
    let s = content_text(r)?;
    let t = s.trim_start();
    if let Some(rest) = t.strip_prefix("<command-name>") {
        return rest.split("</command-name>").next().map(str::to_owned);
    }
    if WRAPPERS.iter().any(|w| t.starts_with(w)) || t.starts_with("[Request interrupted") {
        return None;
    }
    // A composer paste reads as its text, never its `<pasted_content>` tag (E2E run 4).
    Some(crate::agents::record::unpaste(&s).into_owned())
}

/// The agent ids a `<task-notification>` names.
fn task_ids(s: &str) -> Vec<String> {
    s.split("<task-id>").skip(1).filter_map(|r| r.split("</task-id>").next()).map(str::to_owned).collect()
}

fn touch(files: &mut Vec<String>, p: String) {
    let p = cap(&p, PATH_CAP);
    files.retain(|f| *f != p);
    files.push(p);
}

/// `s` cut to `n` characters (with "…" when cut).
pub fn cap(s: &str, n: usize) -> String {
    match s.char_indices().nth(n) {
        Some((at, _)) => format!("{}…", &s[..at]),
        None => s.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(s: &str) -> Window {
        Window { bytes: s.as_bytes().to_vec(), cut: false, len: s.len() as u64 }
    }

    #[test]
    fn a_cap_counts_characters() {
        assert_eq!(cap("héllo", 3), "hél…");
        assert_eq!(cap("hé", 3), "hé");
        assert_eq!(cap(&"x".repeat(TEXT_CAP), TEXT_CAP).chars().count(), TEXT_CAP, "exactly the cap: whole");
        assert_eq!(cap(&"x".repeat(TEXT_CAP + 1), TEXT_CAP).chars().count(), TEXT_CAP + 1, "one more: cut, with its mark");
    }

    #[test]
    fn a_command_reads_as_the_command_and_wrappers_are_not_prompts() {
        let rec = |c: &str| serde_json::json!({"type": "user", "message": {"role": "user", "content": c}});
        assert_eq!(prompt(&rec("<command-name>/clear</command-name>\n<command-args></command-args>")).as_deref(), Some("/clear"));
        for w in ["<local-command-stdout>x</local-command-stdout>", "<task-notification>x", "<system-reminder>x", "[Request interrupted by user]"] {
            assert_eq!(prompt(&rec(w)), None, "{w}");
        }
        assert_eq!(prompt(&rec("hello")).as_deref(), Some("hello"));
        // The review card's Asked: a paste is its text (E2E run 4's shape).
        let pasted = "\n\n<pasted_content id=\"46be\">\nFix the lint\nand the tests\n</pasted_content id=\"46be\">\n";
        assert_eq!(prompt(&rec(pasted)).as_deref(), Some("Fix the lint\nand the tests"));
    }

    /// Kaava Remote's Read: the last finished answer whole (not capped as the brief's), with the
    /// prompt it answers; words said between tool calls, a subagent's and another conversation's
    /// are none; while nothing has finished yet, the latest words, with no prompt named.
    #[test]
    fn the_last_finished_answer_is_the_turns_last_words() {
        let user = |t: &str| serde_json::json!({"type": "user", "sessionId": "s", "message": {"role": "user", "content": t}});
        let said = |t: &str, stop: Option<&str>, at: &str| serde_json::json!({"type": "assistant", "sessionId": "s", "timestamp": at, "message": {"stop_reason": stop, "content": [{"type": "text", "text": t}]}});
        let tool = serde_json::json!({"type": "assistant", "sessionId": "s", "message": {"stop_reason": "tool_use", "content": [{"type": "tool_use", "id": "t", "name": "Bash", "input": {}}]}});
        let result = serde_json::json!({"type": "user", "sessionId": "s", "toolUseResult": {}, "message": {"content": [{"type": "tool_result", "tool_use_id": "t"}]}});
        let mut side = said("a subagent's", Some("end_turn"), "t9");
        side["isSidechain"] = true.into();
        let mut other = said("another's", Some("end_turn"), "t9");
        other["sessionId"] = "x".into();
        let read = |r: &[&Value]| answer(&window(&r.iter().map(|v| format!("{v}\n")).collect::<String>()), "s");
        let long = "word ".repeat(400);
        let (first, looking, done) = (user("Which tests are flaky?"), said("I will look.", Some("tool_use"), "t1"), said(&long, Some("end_turn"), "t2"));
        let turn = [&first, &looking, &tool, &result, &done, &side, &other];
        assert_eq!(read(&turn), Some((long.clone(), Some("Which tests are flaky?".into()), Some("t2".into()))));
        // The next turn is under way: still the finished one.
        let (next, busy) = (user("Fix them"), said("Fixing.", Some("tool_use"), "t3"));
        let more: Vec<&Value> = turn.into_iter().chain([&next, &busy]).collect();
        assert_eq!(read(&more), Some((long, Some("Which tests are flaky?".into()), Some("t2".into()))));
        assert_eq!(read(&[&first, &looking]), Some(("I will look.".into(), None, Some("t1".into()))));
        assert_eq!(read(&[&first, &tool]), None);
    }

    /// A sidechain's tool calls and results are a subagent's: never the tab's call in flight.
    #[test]
    fn a_sidechain_tool_use_is_not_in_flight() {
        let w = window(concat!(
            r#"{"type":"assistant","isSidechain":true,"sessionId":"s","message":{"content":[{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"sleep 9"}}]}}"#,
            "\n",
            r#"{"type":"assistant","isSidechain":false,"sessionId":"s","message":{"content":[{"type":"tool_use","id":"t2","name":"Bash","input":{"command":"ls"}}]}}"#,
            "\n",
            r#"{"type":"user","isSidechain":true,"sessionId":"s","message":{"content":[{"type":"tool_result","tool_use_id":"t2"}]}}"#,
            "\n"
        ));
        assert_eq!(build(&w, "s").in_flight.as_deref(), Some("Bash: ls (interrupted: outcome unknown)"), "a sidechain's result answered the main chain's call");
    }
}
