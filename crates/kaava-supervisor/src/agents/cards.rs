//! What a result card is made of, whichever agent it is of (`kaava_ipc::cards`): the edits and checks its
//! records show ([`Seen`], each agent's own reader fills it), the badge from fixed rules over their order
//! ([`judge`]), the card. What was not seen is never claimed: a shell command after the last passing test
//! that may have written files ([`may_write`]) means the test does not cover what is there now. Notes and
//! scratch files ([`tested`]) are no test's business: an agent's report written after its tests changes
//! nothing (measured 2026-12-21 on 1,495 real agents: 64 of 70 "edited after its tests" were these).
//!
//! **A turn** ([`turn`]; `kaava_ipc::cards::FEATURE_TURN_CARDS`): a tab's own agent, from the last prompt
//! that began a turn to the end of its transcript, looked for from its end. A turn longer than
//! [`transcript::MAX_BACK`] has no card, never a wrong one.
use std::{io, path::Path, time::UNIX_EPOCH};

use kaava_ipc::{
    CheckState,
    cards::{Badge, CardCheck, CardFile, MAX_CARD_CHECKS, MAX_CARD_FILES, MAX_CARD_REPORT, ResultCard, Why},
};

use super::{
    talk::Kind as Whose,
    transcript::{self, Window},
};
use crate::checks::{Kind, Run};

pub struct Edit {
    pub call: String,
    /// Where in the transcript it is, by its line.
    pub at: usize,
    pub path: String,
    pub added: u32,
    pub removed: u32,
    pub done: bool,
}

pub struct Check {
    pub call: String,
    pub at: usize,
    pub run: Run,
}

/// What a transcript shows, in order.
#[derive(Default)]
pub struct Seen {
    pub edits: Vec<Edit>,
    pub checks: Vec<Check>,
    /// Shell calls that may write files, but the checks themselves.
    pub writes: Vec<usize>,
    pub text: Option<String>,
    pub handback: Option<String>,
}

impl Seen {
    /// Runs told at line `at`: a result takes its call's place, since a check is where it started.
    pub fn ran(&mut self, runs: Vec<Run>, at: usize) {
        for run in runs {
            match self.checks.iter_mut().find(|c| c.call == run.call && c.run.kind == run.kind) {
                Some(c) => c.run = run,
                None => self.checks.push(Check { call: run.call.clone(), at, run }),
            }
        }
    }
}

/// The last turn, as an agent's reader found it.
#[derive(Default)]
pub struct Found {
    pub seen: Seen,
    /// Its prompt's time, and its end's.
    pub started: Option<u64>,
    pub finished: Option<u64>,
    /// Its end is in the records.
    pub ended: bool,
    /// They say it was interrupted or ended in an error.
    pub failed: bool,
}

/// A turn's card (whose it is, the caller fills in), whether its end was seen, and how long the
/// transcript was.
pub struct Turn {
    pub card: ResultCard,
    pub ended: bool,
    pub len: u64,
}

/// The last turn of conversation `id` in the transcript at `path`; `None`: no prompt in it, or too long.
pub fn turn(path: &Path, whose: Whose, id: &str) -> io::Result<Option<Turn>> {
    turn_within(path, whose, id, transcript::MAX_BACK)
}

fn turn_within(path: &Path, whose: Whose, id: &str, most: u64) -> io::Result<Option<Turn>> {
    transcript::look_back_within(path, most, |w: &Window| {
        let found = match whose {
            Whose::Claude => super::claude::cards::last_turn(w, id, path),
            Whose::Codex => super::codex::cards::last_turn(w),
            Whose::Grok => super::grok::cards::last_turn(w),
        };
        let settled = found.is_some();
        (found.map(|f| made(f, w.len, path)), settled)
    })
}

fn made(mut f: Found, len: u64, path: &Path) -> Turn {
    // Its closing words were not seen: what it said on the way is not them.
    if !f.ended {
        f.seen.text = None;
    }
    // Records without times (Grok's): when the last of them was written.
    let written = || std::fs::metadata(path).ok()?.modified().ok()?.duration_since(UNIX_EPOCH).ok().map(|d| d.as_millis() as u64);
    let finished_at = f.finished.or_else(written).unwrap_or(0);
    let card = ResultCard { started_at: f.started.unwrap_or(finished_at), finished_at, ..card(f.seen, f.failed) };
    Turn { card, ended: f.ended, len }
}

/// The lines a diff adds and removes.
pub fn counted<'a>(lines: impl Iterator<Item = &'a str>) -> (u32, u32) {
    lines.fold((0, 0), |(a, r), l| (a + u32::from(l.starts_with('+')), r + u32::from(l.starts_with('-'))))
}

/// Whether a shell command may change files: it names something that writes. Erring to yes only ever
/// takes a Verified away.
pub fn may_write(command: &str) -> bool {
    #[rustfmt::skip]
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
    name == ".env" || name.starts_with(".env.") && !name.ends_with(".example") || matches!(name, "claude.md" | "agents.md" | "cargo.lock" | "package-lock.json" | "pnpm-lock.yaml" | "yarn.lock" | "poetry.lock" | "uv.lock" | "go.sum" | ".gitlab-ci.yml" | "azure-pipelines.yml" | "jenkinsfile") || p.contains("/.github/workflows/") || p.starts_with(".github/workflows/") || p.contains("/.circleci/")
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
        // One still runs (in the background): a test was seen, its end was not.
        if seen.checks.iter().any(|c| c.run.kind == Kind::Tests) {
            return (Badge::Unverified, Why::Unclear);
        }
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

pub fn card(mut seen: Seen, failed: bool) -> ResultCard {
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
    ResultCard { failed, badge, why, report, report_cut: cut, files_n: files.len() as u32, added: files.iter().map(|f| f.added).sum(), removed: files.iter().map(|f| f.removed).sum(), tests_n: tests.len() as u32, tests_failed: tests.iter().filter(|c| c.run.outcome.state == CheckState::Failed).count() as u32, checks: seen.checks[seen.checks.len().saturating_sub(MAX_CARD_CHECKS)..].iter().map(|c| CardCheck { command: c.run.command.clone(), tests: c.run.kind == Kind::Tests, state: c.run.outcome.state, passed: c.run.outcome.passed, failed: c.run.outcome.failed }).collect(), files: files.into_iter().take(MAX_CARD_FILES).collect(), ..ResultCard::default() }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    /// A transcript written in one agent's own shapes, a step a line or two.
    struct T(Whose, Vec<Value>, usize);

    impl T {
        fn at(&mut self) -> String {
            self.2 += 1;
            crate::agents::clock::iso(1_798_000_000_000 + self.2 as u64 * 1000)
        }
        fn put(mut self, mut v: Value) -> Self {
            if !matches!(self.0, Whose::Grok) {
                v["timestamp"] = self.at().into();
            }
            self.1.push(v);
            self
        }
        fn event(self, payload: Value) -> Self {
            self.put(json!({ "type": "event_msg", "payload": payload }))
        }
        fn grok(self, role: &str, content: Value) -> Self {
            self.put(json!({ "role": role, "message": { "content": content } }))
        }
        fn claude(self, kind: &str, more: Value) -> Self {
            let mut v = json!({ "type": kind, "sessionId": "c" });
            v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            self.put(v)
        }
        fn asks(self, text: &str) -> Self {
            match self.0 {
                Whose::Claude => self.claude("user", json!({ "message": { "content": text } })),
                Whose::Codex => self.event(json!({ "type": "task_started" })).event(json!({ "type": "user_message", "message": text })),
                Whose::Grok => self.grok("user", json!([{ "type": "text", "text": format!("<timestamp>Monday, Jan 5, 2026, 3:04 PM (UTC-5)</timestamp> <user_query>{text}</user_query>") }])),
            }
        }
        fn used(self, name: &str, input: Value, error: bool, out: &str, whole: Value) -> Self {
            let id = format!("t{}", self.1.len());
            self.claude("assistant", json!({ "message": { "stop_reason": "tool_use", "content": [{ "type": "tool_use", "id": id, "name": name, "input": input }] } })).claude("user", json!({ "toolUseResult": whole, "message": { "content": [{ "type": "tool_result", "tool_use_id": id, "is_error": error, "content": out }] } }))
        }
        fn edits(self, path: &str) -> Self {
            let id = format!("x{}", self.1.len());
            match self.0 {
                Whose::Claude => self.used("Edit", json!({ "file_path": path, "old_string": "a", "new_string": "b\nc" }), false, "ok", Value::Null),
                Whose::Codex => self.event(json!({ "type": "item_completed", "item": { "type": "FileChange", "id": id, "status": "completed", "changes": { path: { "type": "update", "unified_diff": "--- x\n+++ x\n@@ -1 +1,2 @@\n-a\n+b\n+c\n" } } } })),
                Whose::Grok => self.grok("assistant", json!([{ "type": "tool_use", "id": id, "name": "StrReplace", "input": { "path": path, "old_string": "a", "new_string": "b\nc" } }])),
            }
        }
        fn runs(self, command: &str, ok: bool) -> Self {
            let id = format!("x{}", self.1.len());
            match self.0 {
                Whose::Claude => self.used("Bash", json!({ "command": command }), !ok, if ok { "fine" } else { "Exit code 1\nboom" }, json!({})),
                Whose::Codex => self.event(json!({ "type": "item_completed", "item": { "type": "CommandExecution", "id": id, "status": if ok { "completed" } else { "failed" }, "command": ["pwsh", "-Command", command], "aggregated_output": "", "exit_code": i32::from(!ok) } })),
                Whose::Grok => self.grok("assistant", json!([{ "type": "tool_use", "id": id, "name": "Shell", "input": { "command": command } }])),
            }
        }
        fn ends(self, text: &str) -> Self {
            match self.0 {
                Whose::Claude => self.claude("assistant", json!({ "message": { "stop_reason": "end_turn", "content": [{ "type": "text", "text": text }] } })),
                Whose::Codex => self.event(json!({ "type": "task_complete", "last_agent_message": text })),
                Whose::Grok => self.grok("assistant", json!([{ "type": "text", "text": text }])),
            }
        }
        fn stopped(self) -> Self {
            match self.0 {
                Whose::Claude => self.claude("user", json!({ "message": { "content": [{ "type": "text", "text": "[Request interrupted by user]" }] } })),
                Whose::Codex => self.event(json!({ "type": "turn_aborted", "reason": "interrupted" })),
                Whose::Grok => self,
            }
        }
        fn within(&self, most: u64) -> Option<Turn> {
            let dir = tempfile::tempdir().unwrap();
            let p = dir.path().join("t.jsonl");
            std::fs::write(&p, self.1.iter().map(|v| format!("{v}\n")).collect::<String>()).unwrap();
            turn_within(&p, self.0, "c", most).unwrap()
        }
        fn turn(&self) -> Turn {
            self.within(transcript::MAX_BACK).expect("a turn")
        }
        fn judged(&self) -> (Badge, Why) {
            let c = self.turn().card;
            (c.badge, c.why)
        }
    }

    fn of(whose: Whose) -> T {
        T(whose, Vec::new(), 0)
    }
    const TOLD: [Whose; 2] = [Whose::Claude, Whose::Codex];
    const ALL: [Whose; 3] = [Whose::Claude, Whose::Codex, Whose::Grok];

    #[test]
    fn a_turns_badge_is_by_the_order_of_its_edits_and_tests() {
        for w in TOLD {
            let t = of(w).asks("Fix it").edits("a.rs").edits("a.rs").edits("b.rs").runs("cargo test", true).ends("Fixed.").turn();
            let c = t.card;
            assert_eq!((c.badge, &c.why, c.report.as_deref(), c.failed, t.ended), (Badge::Verified, &Why::Passed, Some("Fixed."), false, true));
            assert_eq!(c.files.iter().map(|f| (f.path.as_str(), f.added, f.removed)).collect::<Vec<_>>(), [("a.rs", 4, 2), ("b.rs", 2, 1)]);
            assert_eq!((c.files_n, c.added, c.removed, c.tests_n, c.tests_failed), (2, 6, 3, 1, 0));
            assert!(c.agent.is_empty() && c.name.is_empty() && c.started_at >= 1_798_000_001_000 && c.finished_at > c.started_at, "{c:?}");
            assert_eq!(of(w).asks("Fix it").edits("a.rs").runs("cargo test", true).edits("b.rs").ends("Fixed.").judged(), (Badge::Unverified, Why::EditsAfter { files: 1 }));
            assert_eq!(of(w).asks("Fix it").edits("a.rs").runs("cargo test", true).runs("sed -i s/a/b/ a.rs", true).ends("Fixed.").judged(), (Badge::Unverified, Why::CommandAfter));
            assert_eq!(of(w).asks("Fix it").edits("a.rs").runs("cargo test", false).ends("All fixed.").judged(), (Badge::Contradicted, Why::LastFailed { said: false }));
            assert_eq!(of(w).asks("Fix it").edits("a.rs").runs("cargo test", false).ends("One test still fails.").judged(), (Badge::Unverified, Why::LastFailed { said: true }));
        }
    }

    /// Grok's records give no command's outcome: neither a pass nor a failure is ever told.
    #[test]
    fn groks_test_runs_are_neither_passed_nor_failed() {
        for ends in ["All tests pass.", "Fixed."] {
            let c = of(Whose::Grok).asks("Fix it").edits("a.rs").runs("cargo test", true).ends(ends).turn().card;
            assert_eq!((c.badge, &c.why, c.report.as_deref()), (Badge::Unverified, &Why::Unclear, Some(ends)));
            assert_eq!((c.checks[0].state, c.checks[0].command.as_str(), c.tests_n, c.tests_failed), (CheckState::Finished, "cargo test", 1, 0));
            assert_eq!((c.files_n, c.added, c.removed), (1, 2, 1));
        }
        assert_eq!(of(Whose::Grok).asks("Fix it").edits("a.rs").ends("Fixed.").judged(), (Badge::Unverified, Why::NoTests { built: false }));
        let asked = of(Whose::Grok).asks("Fix it").ends("Fixed.").turn().card;
        assert_eq!(asked.started_at, crate::agents::clock::parse("2026-01-05T20:04:00Z").unwrap(), "its prompt's own time");
    }

    #[test]
    fn a_turn_has_nothing_of_the_one_before_and_one_with_nothing_done_has_a_card() {
        for w in ALL {
            let first = || of(w).asks("Fix it").edits("a.rs").runs("cargo test", false).ends("It fails.");
            let c = first().asks("What does it do?").ends("It adds.").turn().card;
            assert_eq!((c.files_n, c.checks.len(), c.tests_n, c.badge, &c.why, c.report.as_deref()), (0, 0, 0, Badge::None, &Why::NoChanges, Some("It adds.")));
            let c = first().asks("Go on").edits("b.rs").ends("Done.").turn().card;
            assert_eq!(c.files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["b.rs"]);
            // The same words again are another turn.
            assert_eq!(first().asks("Fix it").ends("Done.").turn().card.files_n, 0);
            assert!(of(w).within(transcript::MAX_BACK).is_none() && of(w).edits("a.rs").ends("x").within(transcript::MAX_BACK).is_none(), "no prompt, no turn");
        }
    }

    /// Only where the records say so. Its closing words are not what it said on its way.
    #[test]
    fn an_interrupted_turn_failed_and_an_open_one_is_not_ended() {
        for w in TOLD {
            let c = of(w).asks("Fix it").edits("a.rs").stopped().turn();
            assert_eq!((c.ended, c.card.failed, c.card.badge, c.card.files_n), (true, true, Badge::None, 1));
            assert!(!of(w).asks("Fix it").stopped().asks("Again").ends("Done.").turn().card.failed, "the one before");
        }
        for w in ALL {
            let t = of(w).asks("Fix it").edits("a.rs").runs("cargo test", false).turn();
            assert!(!t.ended && !t.card.failed && t.card.report.is_none() && t.card.badge != Badge::Contradicted, "{:?}", t.card);
        }
        let api = of(Whose::Claude).asks("Fix it").claude("assistant", json!({ "isApiErrorMessage": true, "message": { "stop_reason": "stop_sequence", "content": [{ "type": "text", "text": "API Error" }] } }));
        assert!(api.turn().card.failed);
        let gone_on = api.claude("user", json!({ "message": { "content": "<task-notification><task-id>b</task-id></task-notification>" } })).ends("Done.").turn();
        assert!(gone_on.ended && !gone_on.card.failed, "it went on");
    }

    /// Longer than may be read back: no card. The same turn, read far enough: all of it.
    #[test]
    fn a_turn_over_the_cap_has_no_card() {
        for w in ALL {
            let long = "y".repeat(transcript::FIRST_BACK as usize);
            let t = of(w).asks("One").edits("old.rs").ends("Did.").asks("Fix it").edits("a.rs").put(json!({ "type": "progress", "x": long })).edits("b.rs").ends("Done.");
            assert!(t.within(transcript::FIRST_BACK).is_none());
            assert_eq!(t.turn().card.files_n, 2);
        }
        // Grok writes a long turn's message again in its middle: that is no turn's start.
        let long = "y".repeat(transcript::FIRST_BACK as usize);
        let t = of(Whose::Grok).asks("Fix it").edits("a.rs").put(json!({ "x": long })).asks("Fix it").edits("b.rs").ends("Done.");
        assert!(t.within(transcript::FIRST_BACK).is_none());
        assert_eq!(t.turn().card.files_n, 2);
    }

    /// The start of what was read may be in the middle of a turn: a message there may be one sent meanwhile.
    #[test]
    fn a_codex_message_with_nothing_before_it_is_not_taken_for_the_start() {
        let long = "y".repeat(transcript::FIRST_BACK as usize);
        let t = of(Whose::Codex).asks("Fix it").edits("a.rs").put(json!({ "x": long })).event(json!({ "type": "user_message", "message": "also this" })).edits("b.rs").ends("Done.");
        assert!(t.within(transcript::FIRST_BACK).is_none());
        assert_eq!(t.turn().card.files_n, 2);
    }

    #[test]
    fn a_message_sent_while_it_works_is_part_of_the_turn() {
        let c = of(Whose::Codex).asks("Fix it").edits("a.rs").event(json!({ "type": "user_message", "message": "also this" })).edits("b.rs").ends("Done.").turn().card;
        assert_eq!((c.files_n, c.started_at), (2, 1_798_000_002_000), "from the message that began it");
        let c = of(Whose::Claude).asks("Fix it").edits("a.rs").claude("attachment", json!({ "attachment": { "type": "queued_command", "commandMode": "prompt", "prompt": "also this" } })).edits("b.rs").ends("Done.").turn().card;
        assert_eq!((c.files_n, c.started_at), (2, 1_798_000_001_000));
    }

    #[test]
    fn claudes_own_commands_are_no_turn_and_its_agents_work_is_not_vouched_for() {
        let c = || of(Whose::Claude).asks("Fix it").edits("a.rs").runs("cargo test", true).ends("Done.");
        let after = c().asks("<command-name>/model</command-name>").turn().card;
        assert_eq!((after.files_n, after.finished_at), (1, c().turn().card.finished_at), "nor does it end later");
        assert_eq!(c().asks("<bash-input>ls</bash-input>").turn().card.files_n, 1);
        assert_eq!(c().asks("<command-message>tidy</command-message>\n<command-name>/tidy</command-name>").ends("Tidy.").turn().card.files_n, 0, "a skill it ran");
        // A subagent's own records are not the lead's.
        let side = c().claude("assistant", json!({ "isSidechain": true, "message": { "content": [{ "type": "text", "text": "a subagent's" }] } }));
        assert_eq!(side.turn().card.report.as_deref(), Some("Done."));
        // An agent sent out before the test, and back after it, or not back: it may have changed files since.
        let sent = |t: T| t.used("Agent", json!({ "prompt": "x" }), false, "launched", json!({ "status": "async_launched", "agentId": "ag1" }));
        let note = json!({ "message": { "content": "<task-notification><task-id>ag1</task-id><status>completed</status></task-notification>" } });
        let t = || sent(of(Whose::Claude).asks("Fix it").edits("a.rs"));
        assert_eq!(t().runs("cargo test", true).ends("Done.").judged(), (Badge::Unverified, Why::CommandAfter), "still out");
        assert_eq!(t().runs("cargo test", true).claude("user", note.clone()).ends("Done.").judged(), (Badge::Unverified, Why::CommandAfter), "back after it");
        assert_eq!(t().claude("user", note).runs("cargo test", true).ends("Done.").judged(), (Badge::Verified, Why::Passed), "back before it");
    }

    #[test]
    fn a_background_tests_end_is_its_notifications() {
        let t = || of(Whose::Claude).asks("Fix it").edits("a.rs").used("Bash", json!({ "command": "cargo test", "run_in_background": true }), false, "started", json!({ "backgroundTaskId": "b1" })).ends("Running them.");
        assert_eq!(t().judged(), (Badge::Unverified, Why::Unclear), "a test was seen: not \"no test run\"");
        let id = "t3";
        let note = format!("<task-notification><task-id>b1</task-id><tool-use-id>{id}</tool-use-id><status>failed</status></task-notification>");
        let c = t().claude("queue-operation", json!({ "operation": "enqueue", "content": note })).claude("user", json!({ "message": { "content": note } })).ends("All good.").turn().card;
        assert_eq!((c.badge, c.why, c.tests_n, c.tests_failed), (Badge::Contradicted, Why::LastFailed { said: false }, 1, 1));
    }

    /// The items are written as each ends: a file changed while the tests ran is not covered by them.
    #[test]
    fn a_codex_test_is_where_it_began() {
        let t = of(Whose::Codex).asks("Fix it").edits("a.rs").edits("b.rs");
        let ran = |began: u64| json!({ "type": "item_completed", "started_at_ms": began, "item": { "type": "CommandExecution", "id": "r", "status": "completed", "command": ["pwsh", "-Command", "cargo test"], "aggregated_output": "", "exit_code": 0 } });
        let between = 1_798_000_003_500;
        assert_eq!(T(t.0, t.1.clone(), t.2).event(ran(between)).ends("Done.").judged(), (Badge::Unverified, Why::EditsAfter { files: 1 }));
        assert_eq!(t.event(ran(between + 1000)).ends("Done.").judged(), (Badge::Verified, Why::Passed));
    }

    /// Older rollouts have calls and no items: a patch by what it says it did, a command by its summary only.
    #[test]
    fn an_older_codex_rollout_is_read_by_its_calls() {
        let call = |t: T, id: &str, name: &str, input: &str, out: &str| t.put(json!({ "type": "response_item", "payload": { "type": "custom_tool_call", "name": name, "call_id": id, "input": input } })).put(json!({ "type": "response_item", "payload": { "type": "custom_tool_call_output", "call_id": id, "output": out } }));
        let patch = |f: &str| format!("*** Begin Patch\n*** Update File: {f}\n@@\n-a\n+b\n+c\n*** End Patch\n");
        let t = || {
            let t = call(of(Whose::Codex).asks("Fix it"), "p1", "apply_patch", &patch("a.rs"), "Success. Updated the following files:\nM a.rs\n");
            call(t, "p2", "apply_patch", &patch("never.rs"), "Failed to find expected lines")
        };
        let run = |out: &str| call(t(), "c1", "exec_command", r#"{"cmd":"cargo test"}"#, out).ends("Done.").turn().card;
        let c = run("test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.1s");
        assert_eq!((c.badge, c.files_n, c.files[0].path.as_str(), c.added, c.removed, c.checks[0].passed), (Badge::Verified, 1, "a.rs", 2, 1, Some(5)));
        assert_eq!(run("no summary").why, Why::Unclear);
    }

    /// The recorded Codex 0.179 sessions: the last turn alone, and the interrupted one.
    #[test]
    fn the_recorded_codex_sessions_have_their_last_turns_cards() {
        let read = |f: &str| turn(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/codex").join(f), Whose::Codex, "").unwrap().unwrap();
        let t = read("recorded-0.179-turns.rollout");
        assert_eq!((t.ended, t.card.report.as_deref(), t.card.files_n, t.card.failed), (true, Some("DONE"), 0, false));
        assert!(t.card.finished_at > t.card.started_at && t.card.finished_at - t.card.started_at < 5000);
        let t = read("recorded-0.179-interrupted.rollout");
        assert_eq!((t.ended, t.card.failed, t.card.report), (true, true, None));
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
