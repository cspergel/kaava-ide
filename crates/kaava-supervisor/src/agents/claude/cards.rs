//! A finished agent's result card, from its own transcript (`kaava_ipc::cards`; kaava-native's Step 3):
//! read once, start to end, when it has ended. Read-only; nothing of it is kept but the card.
//!
//! - **Its report**: its last `SubagentHandback`'s message (how Claude Code 2.1.330 and later end an
//!   agent), else its last text.
//! - **The files it changed**: its `Write`, `Edit`, `MultiEdit` and `NotebookEdit` calls whose results
//!   are no error, with the lines added and removed as the result's `structuredPatch` says (without
//!   one: counted from the call's own text).
//! - **The checks it ran**: [`crate::checks`]' runs, as the status bar's (never "passed" unless the exit
//!   or the runner's own summary says so).
//! - **The badge** ([`judge`]): fixed rules over the order these happened in. What was not seen is
//!   never claimed: a shell command after the last passing test that may have written files
//!   ([`may_write`]) means the test does not cover what is there now. Notes and scratch files
//!   ([`tested`]) are no test's business: an agent's report written after its tests changes nothing
//!   (measured 2026-12-21 on 1,495 real agents: 64 of 70 "edited after its tests" were these).
use std::{
    io::{BufRead, BufReader},
    path::Path,
};

use kaava_ipc::{
    CheckState,
    cards::{Badge, CardCheck, CardFile, MAX_CARD_CHECKS, MAX_CARD_FILES, MAX_CARD_REPORT, ResultCard, Why},
};
use serde_json::Value;

use super::{checks, records::EDIT_TOOLS, tail::open_shared};
use crate::checks::{Kind, Run};

/// The most of a transcript read (a longer one: no card, never a wrong one).
pub const READ_MAX: u64 = 256 << 20;

struct Edit {
    call: String,
    /// Where in the transcript its call is.
    at: usize,
    path: String,
    added: u32,
    removed: u32,
    done: bool,
}

struct Check {
    call: String,
    at: usize,
    run: Run,
}

/// What a transcript shows, in order.
#[derive(Default)]
struct Seen {
    edits: Vec<Edit>,
    checks: Vec<Check>,
    /// Shell calls that may write files, but the checks themselves.
    writes: Vec<usize>,
    text: Option<String>,
    handback: Option<String>,
}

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
    for run in runs {
        // Its result takes its call's place: a check is where it started.
        match seen.checks.iter_mut().find(|c| c.call == run.call && c.run.kind == run.kind) {
            Some(c) => c.run = run,
            None => seen.checks.push(Check { call: run.call.clone(), at, run }),
        }
    }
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

/// Whether a shell command may change files: it names something that writes. Erring to yes only ever
/// takes a Verified away.
fn may_write(command: &str) -> bool {
    const WRITERS: [&str; 32] = [
        "sed -i", "perl -", "tee ", "mv ", "cp ", "rm ", "touch ", "patch ", "ruby ", "git apply", "git checkout", "git restore", "git stash", "git reset", "git merge", "git rebase", "git pull", "git cherry-pick", "git revert",
        "npm i", "npm un", "pnpm add", "pnpm i", "yarn add", "cargo add", "cargo fix", "cargo fmt", "--write", "--fix", "set-content", "out-file", "add-content",
    ];
    let c = command.to_ascii_lowercase();
    // `>` that is no `2>&1`, `->`, `=>`, or into nothing.
    let mut to_file = c.replace("2>&1", " ").replace(">&2", " ").replace("->", " ").replace("=>", " ");
    for nothing in ["2>/dev/null", ">/dev/null", "> /dev/null", "2>$null", ">$null", "> $null", ">nul", "> nul"] {
        to_file = to_file.replace(nothing, " ");
    }
    // An interpreter given its program in the command shows whether it writes; one given a script
    // does not.
    let interpreter = ["python", "node "].iter().any(|i| c.contains(i));
    let inline = ["<<", " -c ", " -e "].iter().any(|i| c.contains(i));
    if interpreter && (!inline || ["write", "open(", "replace(", "unlink", "remove(", "rename"].iter().any(|w| c.contains(w))) {
        return true;
    }
    to_file.contains('>') || WRITERS.iter().any(|w| c.contains(w)) || ["copy-item", "move-item", "remove-item", "new-item", "writealltext", "-replace"].iter().any(|w| c.contains(w))
}

/// A file that decides how everything else is checked or run.
fn watched(path: &str) -> bool {
    let p = path.replace('\\', "/").to_ascii_lowercase();
    let name = p.rsplit('/').next().unwrap_or_default();
    name == ".env"
        || name.starts_with(".env.") && !name.ends_with(".example")
        || matches!(name, "claude.md" | "agents.md" | "cargo.lock" | "package-lock.json" | "pnpm-lock.yaml" | "yarn.lock" | "poetry.lock" | "uv.lock" | "go.sum" | ".gitlab-ci.yml" | "azure-pipelines.yml" | "jenkinsfile")
        || p.contains("/.github/workflows/")
        || p.starts_with(".github/workflows/")
        || p.contains("/.circleci/")
}

/// Whether a test could say anything of a file: not of notes, nor of a scratch file.
fn tested(path: &str) -> bool {
    let p = path.replace('\\', "/").to_ascii_lowercase();
    let notes = [".md", ".mdx", ".txt", ".rst", ".csv", ".log"].iter().any(|e| p.ends_with(e));
    let scratch = p.contains("/temp/") || p.starts_with("/tmp/") || p.contains("/scratchpad/");
    watched(path) || !(notes || scratch)
}

/// Whether a report says that something went wrong (so a failed check does not contradict it).
fn says_trouble(report: &str) -> bool {
    let mut t = report.to_lowercase().replace('\u{2019}', "'");
    // Said to be none of it.
    for none in ["no failures", "no failing", "0 failures", "0 failed", "zero failures", "without failures", "no errors", "0 errors", "zero errors", "without errors", "without error", "error handling", "error message", "error state", "nothing failed", "none failed"] {
        t = t.replace(none, " ");
    }
    ["fail", "error", "broke", "not pass", "n't pass", "not work", "n't work", "unable", "could not", "couldn't", "cannot", "can't", "blocked", "unresolved", "incomplete", "not finish", "n't finish", "still red", "crash"].iter().any(|w| t.contains(w))
}

/// The badge, from what was seen, in order.
fn judge(seen: &Seen, report: Option<&str>) -> (Badge, Why) {
    let any = seen.edits.iter().any(|e| e.done);
    let done: Vec<&Edit> = seen.edits.iter().filter(|e| e.done && tested(&e.path)).collect();
    let ended = || seen.checks.iter().filter(|c| c.run.outcome.state != CheckState::Running);
    let last_test = ended().filter(|c| c.run.kind == Kind::Tests).max_by_key(|c| c.at);
    // A failed build after the last test counts too: nothing passed since.
    if let Some(c) = ended().max_by_key(|c| (c.at, c.run.kind == Kind::Tests))
        && c.run.outcome.state == CheckState::Failed
    {
        let said = report.is_none_or(says_trouble);
        return (if said { Badge::Unverified } else { Badge::Contradicted }, Why::LastFailed { said });
    }
    if done.is_empty() {
        return (Badge::None, if any { Why::OnlyNotes } else { Why::NoChanges });
    }
    let Some(test) = last_test else {
        return (Badge::Unverified, Why::NoTests { built: ended().any(|c| c.run.outcome.state == CheckState::Passed) });
    };
    if test.run.outcome.state != CheckState::Passed {
        return (Badge::Unverified, Why::Unclear);
    }
    let mut after: Vec<&str> = done.iter().filter(|e| e.at >= test.at).map(|e| e.path.as_str()).collect();
    after.sort_unstable();
    after.dedup();
    if !after.is_empty() {
        return (Badge::Unverified, Why::EditsAfter { files: after.len() as u32 });
    }
    if seen.writes.iter().any(|w| *w >= test.at) {
        return (Badge::Unverified, Why::CommandAfter);
    }
    if let Some(e) = done.iter().find(|e| watched(&e.path)) {
        return (Badge::Unverified, Why::Watched { file: e.path.replace('\\', "/").rsplit('/').next().unwrap_or_default().to_owned() });
    }
    (Badge::Verified, Why::Passed)
}

fn card(mut seen: Seen, failed: bool) -> ResultCard {
    let report = seen.handback.take().or(seen.text.take());
    let (badge, why) = if failed { (Badge::None, Why::NoChanges) } else { judge(&seen, report.as_deref()) };
    let mut files: Vec<CardFile> = Vec::new();
    for e in seen.edits.iter().filter(|e| e.done) {
        match files.iter_mut().find(|f| f.path == e.path) {
            Some(f) => (f.added, f.removed) = (f.added + e.added, f.removed + e.removed),
            None => files.push(CardFile { path: e.path.clone(), added: e.added, removed: e.removed }),
        }
    }
    let tests: Vec<&Check> = seen.checks.iter().filter(|c| c.run.kind == Kind::Tests && c.run.outcome.state != CheckState::Running).collect();
    let cut = report.as_ref().is_some_and(|r| r.len() > MAX_CARD_REPORT);
    let report = report.map(|mut r| {
        if cut {
            let mut n = MAX_CARD_REPORT;
            while !r.is_char_boundary(n) {
                n -= 1;
            }
            r.truncate(n);
        }
        r
    });
    ResultCard {
        failed,
        badge,
        why,
        report,
        report_cut: cut,
        files_n: files.len() as u32,
        added: files.iter().map(|f| f.added).sum(),
        removed: files.iter().map(|f| f.removed).sum(),
        tests_n: tests.len() as u32,
        tests_failed: tests.iter().filter(|c| c.run.outcome.state == CheckState::Failed).count() as u32,
        checks: seen.checks[seen.checks.len().saturating_sub(MAX_CARD_CHECKS)..]
            .iter()
            .map(|c| CardCheck { command: c.run.command.clone(), tests: c.run.kind == Kind::Tests, state: c.run.outcome.state, passed: c.run.outcome.passed, failed: c.run.outcome.failed })
            .collect(),
        files: files.into_iter().take(MAX_CARD_FILES).collect(),
        ..ResultCard::default()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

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
        let c = T::default()
            .edit("src/a.rs")
            .edit("src/a.rs")
            .call("Write", json!({ "file_path": "new.md", "content": "one\ntwo\nthree\n" }), false, "ok", json!({ "type": "create", "structuredPatch": [] }))
            .call("Edit", json!({ "file_path": "src/b.rs", "old_string": "keep\nold\nkeep2", "new_string": "keep\nnew\nnewer\nkeep2" }), false, "ok", Value::Null)
            .call("Edit", json!({ "file_path": "src/never.rs", "old_string": "x", "new_string": "y" }), true, "String to replace not found", Value::Null)
            .says("Done.")
            .card();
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

    #[test]
    fn commands_that_may_write_and_ones_that_only_read() {
        for w in ["echo x > a.txt", "cat a >> b", "npm install zod", "git checkout -- a.rs", "python fix.py", "npx prettier --write .", "Set-Content a.txt x", "(Get-Content a) -replace 'x','y'"] {
            assert!(may_write(w), "{w}");
        }
        for r in ["git status 2>&1", "rg foo 2>/dev/null", "ls -la", "cat a.rs | head", "python -c \"import json; print(json.load(f))\"", "git diff --stat", "Get-Content a.txt 2>$null", "rg 'fn a() -> b'"] {
            assert!(!may_write(r), "{r}");
        }
    }
}
