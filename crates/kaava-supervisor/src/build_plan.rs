//! The plan file's reader (the controller plan, M1.5; §2.4), pure: the file's bytes in, a checked
//! [`BuildPlan`] or a [`PlanError`] out. Never a half-parsed plan: a file that does not parse whole
//! is an error, and the caller keeps the last good plan (C8).
//!
//! - **Where:** `docs/BUILD-PLAN.md`, its first fenced block whose info string is `json` (three or
//!   more backticks or tildes; the block ends at a fence of the same kind at least as long), or
//!   `docs/BUILD-PLAN.json`, the whole file ([`PLAN_FILES`]; the Markdown first).
//! - **Tolerant:** unknown fields are ignored; a state the schema does not name is
//!   [`TaskState::Unknown`]; a `schema` other than [`PLAN_SCHEMA`] (or none) is read the same way.
//! - **Honest:** nothing is invented. A phase or task without an id, a name (and for a task, a
//!   phase), or with a repeated id, is dropped and counted; a task whose phase is not listed keeps
//!   it (the board shows it under that phase, made up of the task alone). Strings are capped
//!   ([`TEXT_MAX`]), lists too ([`PHASES_MAX`], [`TASKS_MAX`], [`AFTER_MAX`], [`REVISIONS_MAX`]).
//! - **Commit evidence** ([`commits_for`]): the subjects that name a task's id as a word
//!   (`2.6` matches "fix 2.6:" and "(2.6)", never "12.6" or "2.61"), newest first, 20 at most.

use kaava_ipc::plan::{BuildPlan, PLAN_SCHEMA, PlanCommit, PlanError, PlanPhase, PlanRevision, PlanTask, TaskCommits, TaskState};
use serde_json::Value;

/// The plan files, in the order they are looked for, relative to the project's folder.
pub const PLAN_FILES: [&str; 2] = ["docs/BUILD-PLAN.md", "docs/BUILD-PLAN.json"];
/// A plan file larger than this is not read (an error).
pub const FILE_MAX: u64 = 4 << 20;
/// The longest string kept (characters); longer ones end with `…`.
pub const TEXT_MAX: usize = 400;
pub const PHASES_MAX: usize = 64;
pub const TASKS_MAX: usize = 1000;
pub const AFTER_MAX: usize = 32;
pub const REVISIONS_MAX: usize = 200;
/// The commits kept per task.
pub const COMMITS_MAX: usize = 20;

/// The plan in `bytes`, the contents of [`PLAN_FILES`]`[file]`: the Markdown's first `json` block,
/// or the JSON file whole.
pub fn parse_file(bytes: &[u8], markdown: bool) -> Result<BuildPlan, PlanError> {
    let text = std::str::from_utf8(bytes).map_err(|e| PlanError { line: Some(line_of(bytes, e.valid_up_to())), message: "the file is not UTF-8".into() })?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    if !markdown {
        return parse_json(text, 0);
    }
    let (block, first_line) = json_block(text).ok_or_else(|| PlanError { line: None, message: "no ```json block in the file".into() })?;
    parse_json(block, first_line)
}

/// The first fenced block with the info string `json` in `md`, and the file line (0-based) its
/// first line is on. An unclosed block is none (half a plan is never read).
pub fn json_block(md: &str) -> Option<(&str, u32)> {
    let mut open: Option<(char, usize, usize, u32)> = None; // fence char, its length, the block's start, its line
    let mut at = 0;
    for (n, line) in md.split_inclusive('\n').enumerate() {
        let n = n as u32;
        let t = line.trim_start_matches(' ');
        let indent = line.len() - t.len();
        let fence = |c: char| t.chars().take_while(|&x| x == c).count();
        match open {
            None if indent <= 3 => {
                for c in ['`', '~'] {
                    let len = fence(c);
                    if len >= 3 {
                        let info = t[len..].trim();
                        if info.split_whitespace().next().is_some_and(|w| w.eq_ignore_ascii_case("json")) {
                            open = Some((c, len, at + line.len(), n + 1));
                        } else {
                            // Another language's block: skipped whole.
                            open = Some((c, len, usize::MAX, n + 1));
                        }
                        break;
                    }
                }
            }
            Some((c, len, start, first)) if indent <= 3 && fence(c) >= len && t[fence(c)..].trim().is_empty() => {
                if start != usize::MAX {
                    return Some((&md[start..at], first));
                }
                open = None;
            }
            _ => {}
        }
        at += line.len();
    }
    None
}

fn line_of(bytes: &[u8], offset: usize) -> u32 {
    1 + bytes[..offset.min(bytes.len())].iter().filter(|&&b| b == b'\n').count() as u32
}

/// `text` (whose first line is the file's line `first_line`, 0-based) as a plan.
fn parse_json(text: &str, first_line: u32) -> Result<BuildPlan, PlanError> {
    let v: Value = serde_json::from_str(text).map_err(|e| PlanError { line: Some(first_line + e.line() as u32), message: format!("the plan's JSON: {e}") })?;
    let Value::Object(o) = &v else { return Err(PlanError { line: Some(first_line + 1), message: "the plan is not a JSON object".into() }) };
    let _schema = o.get("schema").and_then(Value::as_str).filter(|s| *s == PLAN_SCHEMA);
    let mut dropped = 0u32;
    let list = |k: &str| o.get(k).and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let mut phases: Vec<PlanPhase> = Vec::new();
    for p in list("phases") {
        match (id(p.get("id")), text_of(p.get("name"))) {
            (Some(id), Some(name)) if phases.len() < PHASES_MAX && !phases.iter().any(|q| q.id == id) => phases.push(PlanPhase { id, name, goal: text_of(p.get("goal")) }),
            _ => dropped += 1,
        }
    }
    let mut tasks: Vec<PlanTask> = Vec::new();
    for t in list("tasks") {
        let (Some(tid), Some(phase), Some(name)) = (id(t.get("id")), id(t.get("phase")), text_of(t.get("name"))) else {
            dropped += 1;
            continue;
        };
        if tasks.len() >= TASKS_MAX || tasks.iter().any(|q| q.id == tid) {
            dropped += 1;
            continue;
        }
        let after = t.get("after").and_then(Value::as_array).map(|a| a.iter().filter_map(|x| id(Some(x))).take(AFTER_MAX).collect()).unwrap_or_default();
        tasks.push(PlanTask { id: tid, phase, name, does: text_of(t.get("does")), fits: text_of(t.get("fits")), state: state_of(t.get("state")), owner: id(t.get("owner")), after });
    }
    let revisions = list("revisions")
        .iter()
        .filter(|r| r.is_object())
        .take(REVISIONS_MAX)
        .map(|r| PlanRevision { at: text_of(r.get("at")), by: text_of(r.get("by")), summary: text_of(r.get("summary")), reason: text_of(r.get("reason")) })
        .collect();
    Ok(BuildPlan { title: text_of(o.get("title")), phases, tasks, revisions, dropped })
}

/// A task's state word; anything else (or none) is unknown.
fn state_of(v: Option<&Value>) -> TaskState {
    match v.and_then(Value::as_str).map(str::trim) {
        Some("not_started") => TaskState::NotStarted,
        Some("working") => TaskState::Working,
        Some("needs_you") => TaskState::NeedsYou,
        Some("in_review") => TaskState::InReview,
        Some("done") => TaskState::Done,
        Some("failed") => TaskState::Failed,
        _ => TaskState::Unknown,
    }
}

/// A string, trimmed and capped; a number is its text. None when empty.
fn text_of(v: Option<&Value>) -> Option<String> {
    let s = match v? {
        Value::String(s) => s.trim().to_owned(),
        Value::Number(n) => n.to_string(),
        _ => return None,
    };
    if s.is_empty() {
        return None;
    }
    Some(match s.char_indices().nth(TEXT_MAX) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s,
    })
}

/// An id: [`text_of`], one line, at most 64 characters.
fn id(v: Option<&Value>) -> Option<String> {
    text_of(v).filter(|s| s.chars().count() <= 64 && !s.contains(['\n', '\r']))
}

/// Whether `subject` names `id` as a word: not inside a longer id (the characters around it are not
/// letters, digits, `.`, `-` or `_`; a trailing `.` that ends a sentence is allowed).
pub fn names(subject: &str, id: &str) -> bool {
    if id.is_empty() {
        return false;
    }
    let part = |c: char| c.is_alphanumeric() || c == '-' || c == '_';
    let mut from = 0;
    while let Some(i) = subject[from..].find(id) {
        let (s, e) = (from + i, from + i + id.len());
        let before = subject[..s].chars().next_back();
        let mut rest = subject[e..].chars();
        let after = rest.next();
        let after_ok = match after {
            None => true,
            Some('.') => rest.next().is_none_or(|c| !part(c) && c != '.'),
            Some(c) => !part(c),
        };
        if before.is_none_or(|c| !part(c) && c != '.') && after_ok {
            return true;
        }
        from = s + id.len().max(1);
        while !subject.is_char_boundary(from) {
            from += 1;
        }
    }
    false
}

/// One line of git.rs's `LogRecent`: `<hash> <commit time> <subject>` (the time in seconds; since
/// M2.6), or `<hash> <subject>` (no time).
fn log_line(l: &str) -> Option<(&str, Option<u64>, &str)> {
    let (hash, rest) = l.split_once(' ')?;
    match rest.split_once(' ') {
        Some((t, subject)) if !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit()) => Some((hash, t.parse::<u64>().ok().map(|s| s.saturating_mul(1000)), subject)),
        _ => Some((hash, None, rest)),
    }
}

/// Each task's commits among `log` (git.rs's `LogRecent` lines, newest first), [`COMMITS_MAX`] at
/// most, `more` past that; tasks no commit names are left out.
pub fn commits_for(plan: &BuildPlan, log: &[String]) -> Vec<TaskCommits> {
    let parsed: Vec<(&str, Option<u64>, &str)> = log.iter().filter_map(|l| log_line(l)).collect();
    let mut out = Vec::new();
    for t in &plan.tasks {
        let hits: Vec<&(&str, Option<u64>, &str)> = parsed.iter().filter(|(_, _, s)| names(s, &t.id)).collect();
        if hits.is_empty() {
            continue;
        }
        let more = hits.len().saturating_sub(COMMITS_MAX) as u32;
        let commits = hits.into_iter().take(COMMITS_MAX).map(|(h, at, s)| PlanCommit { hash: (*h).to_owned(), subject: (*s).to_owned(), at: *at }).collect();
        out.push(TaskCommits { task: t.id.clone(), commits, more });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"# Build plan

Some words, and a block in another language first:

```rust
{"not": "this"}
```

```json
{
  "schema": "kaava.build-plan/1",
  "title": "Offline reading",
  "phases": [{ "id": "1", "name": "Storage", "goal": "keep pages" }, { "id": "2", "name": "Reader" }],
  "tasks": [
    { "id": "1.1", "phase": "1", "name": "Schema", "state": "done", "extra": true },
    { "id": "1.2", "phase": "1", "name": "Cache", "state": "working", "owner": "S02", "after": ["1.1"] },
    { "id": "2.1", "phase": "2", "name": "Resume", "state": "blocked" }
  ],
  "revisions": [{ "at": "2026-11-26T14:02:00Z", "by": "S01", "summary": "2.1 added" }]
}
```

```json
{"phases": []}
```
"#;

    /// C8: the first `json` block only, unknown fields ignored, an unknown state shown unknown.
    #[test]
    fn the_first_json_block_is_the_plan() {
        let p = parse_file(SAMPLE.as_bytes(), true).unwrap();
        assert_eq!(p.title.as_deref(), Some("Offline reading"));
        assert_eq!(p.phases.iter().map(|x| x.id.as_str()).collect::<Vec<_>>(), ["1", "2"]);
        assert_eq!(p.tasks.iter().map(|t| (t.id.as_str(), t.state)).collect::<Vec<_>>(), [("1.1", TaskState::Done), ("1.2", TaskState::Working), ("2.1", TaskState::Unknown)]);
        assert_eq!((p.tasks[1].owner.as_deref(), p.tasks[1].after.as_slice()), (Some("S02"), &["1.1".to_owned()][..]));
        assert_eq!((p.revisions.len(), p.dropped), (1, 0));
    }

    /// C8: a JSON error is an error with the file's line, never a half-parsed plan; an unclosed
    /// block, no block, a non-object and bad UTF-8 are errors too.
    #[test]
    fn a_bad_file_is_an_error_with_its_line() {
        let bad = SAMPLE.replace(r#""name": "Cache","#, r#""name": "Cache""#);
        let e = parse_file(bad.as_bytes(), true).unwrap_err();
        let want = 1 + SAMPLE.lines().position(|l| l.contains("\"Cache\"")).unwrap() as u32;
        assert_eq!(e.line, Some(want), "{e:?}");
        assert!(parse_file(b"# plan\n```json\n{\"phases\": []}\n", true).is_err(), "an unclosed block was read");
        assert!(parse_file(b"# no plan here", true).is_err());
        assert!(parse_file(b"[1, 2]", false).is_err());
        assert_eq!(parse_file(b"{\"phases\": [\xff]}", false).unwrap_err().line, Some(1));
        assert_eq!(parse_file(b"{}", false).unwrap(), BuildPlan { title: None, phases: vec![], tasks: vec![], revisions: vec![], dropped: 0 }, "an empty plan is a plan");
    }

    /// Nothing invented: a task without an id, a phase or a name, or with a repeated id, is dropped
    /// and counted; a long name is capped. The boundary: exactly TEXT_MAX characters is kept whole.
    #[test]
    fn incomplete_tasks_are_dropped_and_counted() {
        let exact = "x".repeat(TEXT_MAX);
        let json = format!(
            r#"{{"phases": [{{"id": "1", "name": "P"}}, {{"name": "no id"}}], "tasks": [
                {{"id": "a", "phase": "1", "name": "{exact}"}}, {{"id": "a", "phase": "1", "name": "again"}},
                {{"phase": "1", "name": "no id"}}, {{"id": "b", "name": "no phase"}}, {{"id": "c", "phase": "1"}},
                {{"id": "d", "phase": 9, "name": "{exact}y"}}]}}"#
        );
        let p = parse_file(json.as_bytes(), false).unwrap();
        assert_eq!(p.tasks.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["a", "d"]);
        assert_eq!(p.dropped, 5);
        assert_eq!(p.tasks[0].name, exact);
        assert_eq!(p.tasks[1].name.chars().count(), TEXT_MAX + 1);
        assert!(p.tasks[1].name.ends_with('…'));
        assert_eq!((p.tasks[1].phase.as_str(), p.tasks[1].state), ("9", TaskState::Unknown));
    }

    /// Fences: tildes, a longer closing fence, an indented one, and `JSON` in caps; a closing fence
    /// shorter than the opening one is no end.
    #[test]
    fn fences_open_and_close_as_markdown_says() {
        assert_eq!(json_block("~~~JSON\n{}\n~~~~\n"), Some(("{}\n", 1)));
        assert_eq!(json_block("  ````json\n{}\n```\n````\n"), Some(("{}\n```\n", 1)));
        assert_eq!(json_block("```jsonc\n{}\n```\n"), None, "another info string read as json");
    }

    /// The commit evidence: an id as a word only, newest first, 20 at most and `more`.
    #[test]
    fn commits_name_a_task_as_a_word() {
        assert!(names("feat: 2.6 serializer", "2.6") && names("fix (2.6)", "2.6") && names("done 2.6.", "2.6") && names("2.6", "2.6"));
        assert!(!names("feat: 12.6", "2.6") && !names("feat: 2.61", "2.6") && !names("v2.6.1", "2.6") && !names("x2.6", "2.6"));
        let plan = parse_file(br#"{"tasks": [{"id": "2.6", "phase": "2", "name": "S"}, {"id": "3.1", "phase": "2", "name": "N"}]}"#, false).unwrap();
        let mut log: Vec<String> = (0..25).map(|i| format!("h{i} task 2.6 part {i}")).collect();
        log.push("hz unrelated 12.6".into());
        let got = commits_for(&plan, &log);
        assert_eq!(got.len(), 1);
        assert_eq!((got[0].task.as_str(), got[0].commits.len(), got[0].more, got[0].commits[0].hash.as_str()), ("2.6", COMMITS_MAX, 5, "h0"));
        assert_eq!(got[0].commits[0].at, None, "a line with no time");
    }

    /// The timeline's commit times (M2.6): `<hash> <secs> <subject>` gives the time in ms; a
    /// subject that starts with a number is still the subject's (`2.6 …` has a dot); a subject that
    /// is only a number after the time is kept whole.
    #[test]
    fn commits_carry_their_times() {
        let plan = parse_file(br#"{"tasks": [{"id": "2.6", "phase": "2", "name": "S"}]}"#, false).unwrap();
        let log = vec!["aaaa 1795787387 feat: 2.6 serializer".to_owned(), "bbbb 2.6 first".to_owned(), "cccc 12 2.6".to_owned()];
        let got = &commits_for(&plan, &log)[0].commits;
        assert_eq!(got.iter().map(|c| (c.hash.as_str(), c.at, c.subject.as_str())).collect::<Vec<_>>(), [("aaaa", Some(1_795_787_387_000), "feat: 2.6 serializer"), ("bbbb", None, "2.6 first"), ("cccc", Some(12_000), "2.6")]);
    }

    /// C8's speed: a 1 MB plan file parses in 20 ms or less (a release build's figure; a debug
    /// build is given 10 times that).
    #[test]
    fn a_one_megabyte_plan_parses_quickly() {
        let mut tasks = Vec::new();
        let mut n = 0;
        while tasks.iter().map(String::len).sum::<usize>() < (1 << 20) {
            tasks.push(format!(r#"{{"id": "t{n}", "phase": "1", "name": "Task {n} with a fairly long name", "does": "{}", "state": "working", "after": ["t0"]}}"#, "d".repeat(300)));
            n += 1;
        }
        let json = format!(r#"{{"phases": [{{"id": "1", "name": "P"}}], "tasks": [{}]}}"#, tasks.join(","));
        let budget = if cfg!(debug_assertions) { 200 } else { 20 };
        let t = std::time::Instant::now();
        let p = parse_file(json.as_bytes(), false).unwrap();
        let ms = t.elapsed().as_millis();
        assert_eq!(p.tasks.len(), TASKS_MAX.min(n));
        assert!(ms <= budget, "{ms} ms for {} bytes", json.len());
    }

    /// A fuzz pass (C8): every cut and every flipped byte of the sample parses or errs, never
    /// panics, and never yields a task that is not in the text.
    #[test]
    fn a_damaged_file_never_panics_or_invents_a_task() {
        let bytes = SAMPLE.as_bytes();
        for cut in 0..bytes.len() {
            if let Ok(p) = parse_file(&bytes[..cut], true) {
                assert!(p.tasks.iter().all(|t| SAMPLE.contains(&format!("\"{}\"", t.id))));
            }
        }
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        for _ in 0..2000 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let mut b = bytes.to_vec();
            let i = (seed as usize) % b.len();
            b[i] = (seed >> 32) as u8;
            if let Ok(p) = parse_file(&b, true) {
                assert!(p.tasks.len() <= 3);
            }
        }
    }
}
