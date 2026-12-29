//! A Claude agent's result card, from its own transcript, read-only (`agents::cards` has the rules): one it
//! sent out, read once, start to end, when it has ended ([`read`]); or its own last turn ([`last_turn`]).
//!
//! - **Its report**: its last `SubagentHandback`'s message (how Claude Code 2.1.330 and later end an
//!   agent), else its last text.
//! - **The files it changed**: its `Write`, `Edit`, `MultiEdit` and `NotebookEdit` calls whose results
//!   are no error, with the lines added and removed as the result's `structuredPatch` says (without
//!   one: counted from the call's own text).
//! - **The checks it ran**: [`crate::checks`]' runs, as the status bar's (never "passed" unless the exit
//!   or the runner's own summary says so).
//! - **A turn** goes from the last prompt (not a local command that Claude did not answer, nor a message
//!   taken up in the middle of a turn) to the end. What an agent it sent out changed is in that agent's
//!   card, not here: so an agent that worked after the last passing test counts as a command that may
//!   have written. An interruption, or an API error as its last word, is `failed`.
use std::{
    io::{BufRead, BufReader},
    path::Path,
};

use kaava_ipc::cards::ResultCard;
use serde_json::Value;

use super::{
    brief, checks,
    records::{self, EDIT_TOOLS},
    tail::open_shared,
};
use crate::agents::{
    cards::{Edit, Found, Seen, card, may_write},
    record::Event,
    transcript::Window,
};

/// The most of a transcript read (a longer one: no card, never a wrong one).
pub const READ_MAX: u64 = 256 << 20;

/// The card of the agent whose transcript is `path`, of conversation `session`: what it did (whose it
/// is, the caller fills in). `None`: it can't be read whole.
pub fn read(path: &Path, session: &str, failed: bool) -> Option<ResultCard> {
    let f = open_shared(path).ok()?;
    if f.metadata().ok()?.len() > READ_MAX {
        return None;
    }
    let spill = path.parent().and_then(Path::parent).map(|d| d.join("tool-results"));
    let mut seen = Seen::default();
    let mut open = checks::Open::default();
    let mut r = BufReader::with_capacity(256 << 10, f);
    let mut line = Vec::new();
    let mut at = 0;
    loop {
        line.clear();
        if r.read_until(b'\n', &mut line).ok()? == 0 {
            break;
        }
        at += 1;
        if let Ok(v) = serde_json::from_slice::<Value>(&line) {
            take(&v, session, at, spill.as_deref(), &mut open, &mut seen);
        }
    }
    Some(card(seen, failed))
}

fn take(r: &Value, session: &str, at: usize, spill: Option<&Path>, open: &mut checks::Open, seen: &mut Seen) {
    if r.get("sessionId").and_then(Value::as_str).is_some_and(|s| s != session) {
        return;
    }
    let time = r.get("timestamp").and_then(Value::as_str).and_then(super::clock::parse);
    let Some(blocks) = r.get("message").and_then(|m| m.get("content")).and_then(Value::as_array) else { return };
    let word = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(str::to_owned);
    let mut runs = Vec::new();
    match r.get("type").and_then(Value::as_str) {
        Some("assistant") => {
            for b in blocks {
                match b.get("type").and_then(Value::as_str) {
                    Some("text") => {
                        if let Some(t) = word(b, "text").filter(|t| !t.trim().is_empty()) {
                            seen.text = Some(t);
                        }
                    }
                    Some("tool_use") => {
                        let (Some(id), Some(name)) = (word(b, "id"), word(b, "name")) else { continue };
                        let input = b.get("input").unwrap_or(&Value::Null);
                        if name == "SubagentHandback" {
                            seen.handback = word(input, "message").filter(|m| !m.trim().is_empty()).or(seen.handback.take());
                        } else if EDIT_TOOLS.contains(&name.as_str()) {
                            let Some(path) = word(input, "file_path").or_else(|| word(input, "notebook_path")) else { continue };
                            let (added, removed) = lines_of(input);
                            seen.edits.push(Edit { call: id, at, path, added, removed, done: false });
                        } else if matches!(name.as_str(), "Bash" | "PowerShell") {
                            let before = runs.len();
                            open.tool_use(&id, &name, input, None, time, &mut runs);
                            if runs.len() == before && input.get("command").and_then(Value::as_str).is_some_and(may_write) {
                                seen.writes.push(at);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        Some("user") => {
            for b in blocks.iter().filter(|b| b.get("type").and_then(Value::as_str) == Some("tool_result")) {
                let Some(id) = word(b, "tool_use_id") else { continue };
                open.tool_result(&id, b, r, time, spill, &mut runs);
                if let Some(e) = seen.edits.iter_mut().find(|e| e.call == id) {
                    e.done = b.get("is_error").and_then(Value::as_bool) != Some(true);
                    if let Some(p) = r.get("toolUseResult").and_then(|t| t.get("structuredPatch")).and_then(Value::as_array).filter(|p| !p.is_empty()) {
                        let n = |mark: char| p.iter().filter_map(|h| h.get("lines").and_then(Value::as_array)).flatten().filter(|l| l.as_str().is_some_and(|l| l.starts_with(mark))).count();
                        (e.added, e.removed) = (n('+') as u32, n('-') as u32);
                    }
                }
            }
        }
        _ => {}
    }
    seen.ran(runs, at);
}

/// The lines an edit call's own text adds and removes: lines at both ends that stay are not counted.
fn lines_of(input: &Value) -> (u32, u32) {
    let s = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().to_owned();
    let count = |old: &str, new: &str| {
        let (mut a, mut b): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
        while !a.is_empty() && !b.is_empty() && a.last() == b.last() {
            a.pop();
            b.pop();
        }
        let same = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
        ((b.len() - same) as u32, (a.len() - same) as u32)
    };
    if let Some(c) = input.get("content").and_then(Value::as_str) {
        return count("", c);
    }
    if let Some(all) = input.get("edits").and_then(Value::as_array) {
        return all.iter().map(|e| count(&s(e, "old_string"), &s(e, "new_string"))).fold((0, 0), |t, n| (t.0 + n.0, t.1 + n.1));
    }
    count(&s(input, "old_string"), &(s(input, "new_string") + &s(input, "new_source")))
}

fn str_of<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

/// Record `line`, if it may matter to a turn and is conversation `id`'s own (no agent's it sent out).
fn own(line: &[u8], id: &str) -> Option<Value> {
    const NEEDLES: [&[u8]; 3] = [b"\"assistant\"", b"\"user\"", b"<task-notification>"];
    let has = |l: &[u8], n: &[u8]| memchr::memmem::find(l, n).is_some();
    if has(&line[..line.len().min(100)], b"\"api-request") || !NEEDLES.iter().any(|n| has(line, n)) {
        return None;
    }
    let r: Value = serde_json::from_slice(line).ok()?;
    (str_of(&r, "sessionId").is_none_or(|s| s == id) && r.get("isSidechain").and_then(Value::as_bool) != Some(true)).then_some(r)
}

/// The last turn in `w`, of conversation `id`, whose transcript is `path`; `None`: its prompt is not in `w`.
pub fn last_turn(w: &Window, id: &str, path: &Path) -> Option<Found> {
    let lines: Vec<&[u8]> = w.records().collect();
    let mut answered = false;
    let start = lines.iter().rposition(|line| {
        let Some(r) = own(line, id) else { return false };
        match str_of(&r, "type") {
            Some("assistant") => answered = true,
            // A command of Claude Code's own (`/model`, `!ls`) that Claude did not take up is no turn.
            Some("user") => {
                // A skill called by its name.
                let named = || answered && r["isMeta"] != true && brief::content_text(&r).is_some_and(|t| t.starts_with("<command-message>"));
                return brief::prompt(&r).map_or_else(named, |p| answered || !(p.starts_with('/') || p.starts_with("<bash-")));
            }
            _ => {}
        }
        false
    })?;
    let spill = records::spill_dir(path);
    let (mut out, mut open, mut agents) = (Found::default(), checks::Open::default(), Agents::default());
    for (at, line) in lines[start..].iter().enumerate() {
        let Some(r) = own(line, id) else { continue };
        let time = str_of(&r, "timestamp").and_then(super::clock::parse);
        if at == 0 {
            out.started = time;
        }
        take(&r, id, at, spill.as_deref(), &mut open, &mut out.seen);
        let noted = agents.take(&r, at, &mut out.seen.writes);
        for (call, status) in noted {
            let mut runs = Vec::new();
            open.notification(call.as_deref(), status.as_deref(), time, &mut runs);
            out.seen.ran(runs, at);
        }
        end(&r, &mut out);
        // Not a command of Claude Code's own typed after it.
        if at == 0 || str_of(&r, "type") == Some("assistant") || out.failed || r.get("toolUseResult").is_some() {
            out.finished = time.or(out.finished);
        }
    }
    if !agents.out.is_empty() {
        out.seen.writes.push(usize::MAX);
    }
    Some(out)
}

/// What record `r` says of the turn's end, over what the ones before it said.
fn end(r: &Value, out: &mut Found) {
    let flag = |k: &str| r.get(k).and_then(Value::as_bool) == Some(true);
    match str_of(r, "type") {
        Some("assistant") => {
            let m = &r["message"];
            let has = |kind: &str| m["content"].as_array().is_some_and(|b| b.iter().any(|b| b["type"] == kind));
            out.failed = flag("isApiErrorMessage");
            out.ended = out.failed || !has("tool_use") && str_of(m, "stop_reason").map_or(has("text"), |s| s != "tool_use");
        }
        Some("user") => {
            let stopped = str_of(r, "toolDenialKind") == Some("interrupted") || brief::content_text(r).is_some_and(|t| t.trim_start().starts_with("[Request interrupted"));
            if stopped {
                (out.ended, out.failed) = (true, true);
            } else if r.get("toolUseResult").is_some() || brief::content_text(r).is_some_and(|t| t.trim_start().starts_with("<task-notification>")) {
                // Claude goes on from here.
                (out.ended, out.failed) = (false, false);
            }
        }
        _ => {}
    }
}

/// The agents a turn sent out: where one may have written files, which its lead's transcript doesn't show.
#[derive(Default)]
struct Agents {
    calls: Vec<String>,
    /// Sent out, and not back.
    out: Vec<String>,
    back: Vec<String>,
}

impl Agents {
    /// Marks in `writes` that one may have written by line `at`; the calls a notification in `r` names,
    /// with their status.
    fn take(&mut self, r: &Value, at: usize, writes: &mut Vec<usize>) -> Vec<(Option<String>, Option<String>)> {
        for b in r["message"]["content"].as_array().into_iter().flatten() {
            match str_of(b, "type") {
                Some("tool_use") if matches!(str_of(b, "name"), Some("Agent" | "Task")) => {
                    self.calls.extend(str_of(b, "id").map(str::to_owned));
                    writes.push(at);
                }
                Some("tool_result") if str_of(b, "tool_use_id").is_some_and(|id| self.calls.iter().any(|c| c == id)) => {
                    let result = &r["toolUseResult"];
                    match str_of(result, "agentId").filter(|_| result["status"] == "async_launched") {
                        Some(agent) => self.out.push(agent.to_owned()),
                        None => writes.push(at),
                    }
                }
                _ => {}
            }
        }
        let text = str_of(r, "content").map(str::to_owned).or_else(|| str_of(&r["attachment"], "prompt").map(str::to_owned)).or_else(|| brief::content_text(r));
        let mut notes = Vec::new();
        if let Some(t) = text {
            records::notifications(&t, None, &mut notes);
        }
        let mut said = Vec::new();
        for n in notes {
            let Event::TaskNotification { task_id, tool_use_id, status, .. } = n else { continue };
            // The same one is written twice (as it is queued, and as Claude takes it up).
            if self.back.contains(&task_id) {
                continue;
            }
            if self.out.contains(&task_id) {
                writes.push(at);
            }
            self.out.retain(|a| *a != task_id);
            self.back.push(task_id);
            said.push((tool_use_id, status));
        }
        said
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use kaava_ipc::{
        CheckState,
        cards::{Badge, MAX_CARD_CHECKS, MAX_CARD_REPORT, Why},
    };

    use super::*;

    const CONV: &str = "c1";

    /// A transcript in Claude Code's own shapes, a record a line.
    #[derive(Default)]
    struct T(Vec<Value>, usize);
    impl T {
        fn call(mut self, name: &str, input: Value, error: bool, content: &str, tur: Value) -> Self {
            self.1 += 1;
            let id = format!("t{}", self.1);
            self.0.push(json!({ "type": "assistant", "sessionId": CONV, "message": { "content": [{ "type": "tool_use", "id": id, "name": name, "input": input }] } }));
            self.0.push(json!({ "type": "user", "sessionId": CONV, "toolUseResult": tur, "message": { "content": [{ "type": "tool_result", "tool_use_id": id, "is_error": error, "content": content }] } }));
            self
        }
        fn edit(self, path: &str) -> Self {
            let patch = json!({ "structuredPatch": [{ "oldStart": 1, "oldLines": 3, "newStart": 1, "newLines": 4, "lines": [" a", "-b", "+c", "+d", " e"] }] });
            self.call("Edit", json!({ "file_path": path, "old_string": "b", "new_string": "c\nd" }), false, "ok", patch)
        }
        fn bash(self, command: &str, ok: bool) -> Self {
            self.call("Bash", json!({ "command": command }), !ok, if ok { "done" } else { "Exit code 101\nboom" }, json!({}))
        }
        fn says(mut self, report: &str) -> Self {
            self.0.push(json!({ "type": "assistant", "sessionId": CONV, "message": { "content": [{ "type": "tool_use", "id": "h", "name": "SubagentHandback", "input": { "message": report } }] } }));
            self
        }
        fn card(&self) -> ResultCard {
            let dir = tempfile::tempdir().unwrap();
            let p = dir.path().join("agent-a.jsonl");
            std::fs::write(&p, self.0.iter().map(|v| format!("{v}\n")).collect::<String>()).unwrap();
            read(&p, CONV, false).unwrap()
        }
        fn judged(&self) -> (Badge, Why) {
            let c = self.card();
            (c.badge, c.why)
        }
    }

    #[test]
    fn each_rule_gives_its_badge_and_the_one_before_it_wins() {
        let t = T::default;
        assert_eq!(t().bash("rg login", true).says("Found it in auth.rs.").judged(), (Badge::None, Why::NoChanges), "a search has nothing to verify");
        assert_eq!(t().edit("a.rs").says("Done.").judged(), (Badge::Unverified, Why::NoTests { built: false }));
        assert_eq!(t().edit("a.rs").bash("cargo build", true).says("Done.").judged(), (Badge::Unverified, Why::NoTests { built: true }), "a build is no test");
        assert_eq!(t().edit("a.rs").bash("cargo test", true).says("Done.").judged(), (Badge::Verified, Why::Passed));
        assert_eq!(t().edit("a.rs").bash("cargo test", true).edit("a.rs").edit("b.rs").edit("b.rs").says("Done.").judged(), (Badge::Unverified, Why::EditsAfter { files: 2 }));
        assert_eq!(t().edit("a.rs").bash("cargo test", true).bash("git log --oneline", true).says("Done.").judged(), (Badge::Verified, Why::Passed), "a command that only reads");
        assert_eq!(t().edit("a.rs").bash("cargo test", true).bash("sed -i s/a/b/ a.rs", true).says("Done.").judged(), (Badge::Unverified, Why::CommandAfter));
        assert_eq!(t().edit("Cargo.lock").bash("cargo test", true).says("Done.").judged(), (Badge::Unverified, Why::Watched { file: "Cargo.lock".into() }));
        // Its notes, written after the tests, and scratch files: no test's business.
        assert_eq!(t().edit("a.rs").bash("cargo test", true).edit("docs/REPORT.md").edit(r"C:\Users\x\AppData\Local\Temp\probe.rs").says("Done.").judged(), (Badge::Verified, Why::Passed));
        assert_eq!(t().edit("REPORT.md").says("Done.").judged(), (Badge::None, Why::OnlyNotes));
        assert_eq!(t().edit("CLAUDE.md").says("Done.").judged(), (Badge::Unverified, Why::NoTests { built: false }), "notes that steer every agent are not only notes");
        assert_eq!(t().edit("a.rs").bash("cargo test", false).edit("a.rs").bash("cargo test", true).says("Done.").judged(), (Badge::Verified, Why::Passed), "failed, fixed, passed");
    }

    /// The badge that accuses: only when its last check failed and its report says nothing of trouble.
    #[test]
    fn contradicted_only_when_the_last_check_failed_and_the_report_does_not_say_so() {
        let failed = || T::default().edit("a.rs").bash("cargo test", true).bash("cargo test", false);
        assert_eq!(failed().says("All done: the login works now.").judged(), (Badge::Contradicted, Why::LastFailed { said: false }));
        assert_eq!(failed().says("All tests pass, no failures and 0 errors.").judged(), (Badge::Contradicted, Why::LastFailed { said: false }), "\"no failures\" is not saying so");
        for honest in ["Two tests still fail.", "I couldn\u{2019}t get the suite green.", "The build is broken on Windows."] {
            assert_eq!(failed().says(honest).judged(), (Badge::Unverified, Why::LastFailed { said: true }), "{honest}");
        }
        assert_eq!(failed().judged(), (Badge::Unverified, Why::LastFailed { said: true }), "no report: nothing to contradict");
        // A search that ran the failing suite and said nothing of it.
        assert_eq!(T::default().bash("cargo test", false).says("The suite is healthy.").judged(), (Badge::Contradicted, Why::LastFailed { said: false }));
        // Stopped before it ended: nothing says it failed.
        let cut = T::default().edit("a.rs").call("Bash", json!({ "command": "cargo test" }), true, "Request interrupted", json!({ "interrupted": true }));
        assert_eq!(cut.says("Done.").judged(), (Badge::Unverified, Why::Unclear));
    }

    #[test]
    fn files_are_counted_once_with_their_lines_and_a_refused_edit_not_at_all() {
        let c = T::default().edit("src/a.rs").edit("src/a.rs").call("Write", json!({ "file_path": "new.md", "content": "one\ntwo\nthree\n" }), false, "ok", json!({ "type": "create", "structuredPatch": [] })).call("Edit", json!({ "file_path": "src/b.rs", "old_string": "keep\nold\nkeep2", "new_string": "keep\nnew\nnewer\nkeep2" }), false, "ok", Value::Null).call("Edit", json!({ "file_path": "src/never.rs", "old_string": "x", "new_string": "y" }), true, "String to replace not found", Value::Null).says("Done.").card();
        let files: Vec<_> = c.files.iter().map(|f| (f.path.as_str(), f.added, f.removed)).collect();
        assert_eq!(files, [("src/a.rs", 4, 2), ("new.md", 3, 0), ("src/b.rs", 2, 1)]);
        assert_eq!((c.files_n, c.added, c.removed), (3, 9, 3));
    }

    #[test]
    fn the_report_is_the_handback_else_the_last_text_and_a_long_one_is_cut_at_a_character() {
        let text = |t: &str| json!({ "type": "assistant", "sessionId": CONV, "message": { "content": [{ "type": "text", "text": t }] } });
        let mut t = T(vec![text("Looking."), text("It is in auth.rs.")], 0);
        assert_eq!(t.card().report.as_deref(), Some("It is in auth.rs."));
        // Another conversation's record in the file is not its.
        t.0.push(json!({ "type": "assistant", "sessionId": "other", "message": { "content": [{ "type": "text", "text": "not mine" }] } }));
        assert_eq!(t.card().report.as_deref(), Some("It is in auth.rs."));
        assert_eq!(t.says("The fix is in.").card().report.as_deref(), Some("The fix is in."));
        let long = T::default().says(&"é".repeat(MAX_CARD_REPORT)).card();
        assert!(long.report_cut && long.report.as_ref().unwrap().len() == MAX_CARD_REPORT && long.report.unwrap().chars().all(|c| c == 'é'));
    }

    #[test]
    fn tests_are_counted_and_the_latest_checks_listed() {
        let mut t = T::default();
        for i in 0..MAX_CARD_CHECKS + 3 {
            t = t.bash(&format!("cargo test case{i}"), i % 2 == 0);
        }
        let c = t.card();
        assert_eq!((c.tests_n, c.tests_failed), (15, 7));
        assert_eq!((c.checks.len(), c.checks[0].command.as_str(), c.checks[0].state), (MAX_CARD_CHECKS, "cargo test case3", CheckState::Failed));
        let f = read(std::path::Path::new("no such file"), CONV, false);
        assert!(f.is_none());
    }

    #[test]
    fn an_agent_that_did_not_finish_has_no_badge() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.jsonl");
        std::fs::write(&p, T::default().edit("a.rs").0.iter().map(|v| format!("{v}\n")).collect::<String>()).unwrap();
        let c = read(&p, CONV, true).unwrap();
        assert_eq!((c.failed, c.badge, c.files_n), (true, Badge::None, 1), "its files are still told");
    }
}
