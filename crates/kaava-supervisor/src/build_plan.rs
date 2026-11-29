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

use kaava_ipc::plan::{
    AreaWidth, BlockedTask, BuildPlan, DanglingAfter, PLAN_SCHEMA, PLAN_SCHEMA_V2, PlanCommit, PlanCos, PlanError, PlanFrontier, PlanPhase, PlanRevision, PlanTask, TaskCommits, TaskSize, TaskState, V2_AFTER_MAX, V2_CONTEXT_MAX, V2_TASKS_MAX,
};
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
    // v2 (the Chief of Staff plan, §3.1): its own, smaller caps. Its fields are read in any plan
    // (a superset: a v1 plan simply has none of them).
    let v2 = o.get("schema").and_then(Value::as_str).is_some_and(|s| s.trim() == PLAN_SCHEMA_V2);
    let (tasks_max, after_max) = if v2 { (V2_TASKS_MAX, V2_AFTER_MAX) } else { (TASKS_MAX, AFTER_MAX) };
    let mut dropped = 0u32;
    let list = |k: &str| o.get(k).and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let mut phases: Vec<PlanPhase> = Vec::new();
    for p in list("phases") {
        match (id(p.get("id")), text_of(p.get("name"))) {
            (Some(id), Some(name)) if phases.len() < PHASES_MAX && !phases.iter().any(|q| q.id == id) => phases.push(PlanPhase { id, name, goal: text_of(p.get("goal")), spec: text_of(p.get("spec")), spec_rev: None }),
            _ => dropped += 1,
        }
    }
    let mut tasks: Vec<PlanTask> = Vec::new();
    let mut duplicates: Vec<String> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    for t in list("tasks") {
        let (Some(tid), Some(phase), Some(name)) = (id(t.get("id")), id(t.get("phase")), text_of(t.get("name"))) else {
            dropped += 1;
            continue;
        };
        if seen.contains(&tid) {
            if !duplicates.contains(&tid) {
                duplicates.push(tid);
            }
            dropped += 1;
            continue;
        }
        if tasks.len() >= tasks_max {
            dropped += 1;
            continue;
        }
        seen.insert(tid.clone());
        let ids = |k: &str, max: usize| -> Vec<String> { t.get(k).and_then(Value::as_array).map(|a| a.iter().filter_map(|x| id(Some(x))).take(max).collect()).unwrap_or_default() };
        let after = ids("after", after_max);
        let context = ids("context", V2_CONTEXT_MAX);
        tasks.push(PlanTask {
            does: text_of(t.get("does")),
            fits: text_of(t.get("fits")),
            owner: id(t.get("owner")),
            after,
            area: id(t.get("area")),
            size: size_of(t.get("size")),
            ticket: text_of(t.get("ticket")),
            branch: id(t.get("branch")),
            context,
            model: id(t.get("model")),
            effort: id(t.get("effort")),
            tries: t.get("tries").and_then(Value::as_u64).map(|n| u32::try_from(n).unwrap_or(u32::MAX)),
            merged: id(t.get("merged")),
            ..PlanTask::new(tid, phase, name, state_of(t.get("state")))
        });
    }
    let cos = o.get("cos").filter(|c| c.is_object()).map(|c| PlanCos { folder: text_of(c.get("folder")), integration: id(c.get("integration")) }).filter(|c| c.folder.is_some() || c.integration.is_some());
    let revisions = list("revisions")
        .iter()
        .filter(|r| r.is_object())
        .take(REVISIONS_MAX)
        .map(|r| PlanRevision { at: text_of(r.get("at")), by: text_of(r.get("by")), summary: text_of(r.get("summary")), reason: text_of(r.get("reason")) })
        .collect();
    Ok(BuildPlan { title: text_of(o.get("title")), phases, tasks, revisions, dropped, v2, cos, duplicates, changes: Vec::new() })
}

/// A v2 task's size: `S`, `M` or `L` (any case); another word is unknown; none is none.
fn size_of(v: Option<&Value>) -> Option<TaskSize> {
    let s = v?.as_str()?.trim();
    Some(match s {
        "S" | "s" => TaskSize::S,
        "M" | "m" => TaskSize::M,
        "L" | "l" => TaskSize::L,
        "" => return None,
        _ => TaskSize::Unknown,
    })
}

/// The graph's frontier (the Chief of Staff plan, §2.4; `plan`'s `frontier`), pure: none for a
/// plan with no tasks.
///
/// - **Ready:** `not_started`, not in a cycle, and every `after` names a task that is `done`.
/// - **Blocked:** `not_started` otherwise, with what it waits on: each `after` not `done` (a
///   dangling one too, since nothing can ever finish it), in the task's own order.
/// - **Cycles:** each strongly connected set of two or more tasks (or a task after itself), once,
///   its tasks in plan order; never Ready.
/// - **Areas:** per `area` (in the order they first appear; tasks with none last), its tasks and
///   its widest level: the most of its tasks (outside cycles) at one depth of the graph, depth being
///   the longest chain of `after` edges to existing tasks outside cycles.
pub fn frontier(plan: &BuildPlan) -> Option<PlanFrontier> {
    use std::collections::HashMap;
    let tasks = &plan.tasks;
    if tasks.is_empty() {
        return None;
    }
    let index: HashMap<&str, usize> = tasks.iter().enumerate().map(|(i, t)| (t.id.as_str(), i)).collect();
    let edges: Vec<Vec<usize>> = tasks.iter().map(|t| t.after.iter().filter_map(|a| index.get(a.as_str()).copied()).collect()).collect();
    let in_cycle = cycles_of(&edges);
    let mut cyclic = vec![false; tasks.len()];
    let mut cycles = Vec::new();
    for c in &in_cycle {
        for &i in c {
            cyclic[i] = true;
        }
        cycles.push(c.iter().map(|&i| tasks[i].id.clone()).collect());
    }
    let mut f = PlanFrontier { cycles, duplicates: plan.duplicates.clone(), ..PlanFrontier::default() };
    for (i, t) in tasks.iter().enumerate() {
        for a in &t.after {
            if !index.contains_key(a.as_str()) {
                f.dangling.push(DanglingAfter { task: t.id.clone(), after: a.clone() });
            }
        }
        if t.size == Some(TaskSize::L) {
            f.large.push(t.id.clone());
        }
        if t.state != TaskState::NotStarted {
            continue;
        }
        let waits: Vec<String> = t.after.iter().filter(|a| index.get(a.as_str()).is_none_or(|&j| tasks[j].state != TaskState::Done)).cloned().collect();
        if waits.is_empty() && !cyclic[i] {
            f.ready.push(t.id.clone());
        } else {
            f.blocked.push(BlockedTask { task: t.id.clone(), waits });
        }
    }
    // Depths, outside cycles (an edge into a cycle is left out: the cycle is reported instead).
    let mut depth: Vec<Option<u32>> = vec![None; tasks.len()];
    fn depth_of(i: usize, edges: &[Vec<usize>], cyclic: &[bool], depth: &mut [Option<u32>]) -> u32 {
        if let Some(d) = depth[i] {
            return d;
        }
        // Iterative over a small explicit stack: a 200-task chain stays well within any stack.
        let mut stack = vec![(i, 0usize)];
        while let Some(&mut (n, ref mut k)) = stack.last_mut() {
            let preds: Vec<usize> = edges[n].iter().copied().filter(|&j| !cyclic[j]).collect();
            if *k < preds.len() {
                let j = preds[*k];
                *k += 1;
                if depth[j].is_none() {
                    stack.push((j, 0));
                }
                continue;
            }
            depth[n] = Some(preds.iter().map(|&j| depth[j].unwrap_or(0) + 1).max().unwrap_or(0));
            stack.pop();
        }
        depth[i].unwrap_or(0)
    }
    let mut areas: Vec<(Option<String>, u32, HashMap<u32, u32>)> = Vec::new();
    for (i, t) in tasks.iter().enumerate() {
        let slot = match areas.iter().position(|(a, _, _)| *a == t.area) {
            Some(p) => p,
            None => {
                areas.push((t.area.clone(), 0, HashMap::new()));
                areas.len() - 1
            }
        };
        areas[slot].1 += 1;
        if !cyclic[i] {
            let d = depth_of(i, &edges, &cyclic, &mut depth);
            *areas[slot].2.entry(d).or_default() += 1;
        }
    }
    // Tasks with no area last.
    areas.sort_by_key(|(a, _, _)| a.is_none());
    f.areas = areas.into_iter().map(|(area, n, levels)| AreaWidth { area, tasks: n, widest: levels.values().copied().max().unwrap_or(0) }).collect();
    Some(f)
}

/// The strongly connected sets of two or more nodes (or one node with an edge to itself) of the
/// graph `edges` (node → the nodes it is after), each in node order, the sets in the order of their
/// first node. Tarjan's, iterative.
fn cycles_of(edges: &[Vec<usize>]) -> Vec<Vec<usize>> {
    let n = edges.len();
    let (mut index, mut low, mut on) = (vec![usize::MAX; n], vec![0usize; n], vec![false; n]);
    let (mut next, mut stack, mut out) = (0usize, Vec::new(), Vec::new());
    for root in 0..n {
        if index[root] != usize::MAX {
            continue;
        }
        let mut call = vec![(root, 0usize)];
        index[root] = next;
        low[root] = next;
        next += 1;
        stack.push(root);
        on[root] = true;
        while let Some(&mut (v, ref mut k)) = call.last_mut() {
            if *k < edges[v].len() {
                let w = edges[v][*k];
                *k += 1;
                if index[w] == usize::MAX {
                    index[w] = next;
                    low[w] = next;
                    next += 1;
                    stack.push(w);
                    on[w] = true;
                    call.push((w, 0));
                } else if on[w] {
                    low[v] = low[v].min(index[w]);
                }
                continue;
            }
            call.pop();
            if let Some(&(u, _)) = call.last() {
                low[u] = low[u].min(low[v]);
            }
            if low[v] == index[v] {
                let mut set = Vec::new();
                while let Some(w) = stack.pop() {
                    on[w] = false;
                    set.push(w);
                    if w == v {
                        break;
                    }
                }
                if set.len() > 1 || edges[v].contains(&v) {
                    set.sort_unstable();
                    out.push(set);
                }
            }
        }
    }
    out.sort_by_key(|s| s[0]);
    out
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
        assert_eq!(parse_file(b"{}", false).unwrap(), BuildPlan::default(), "an empty plan is a plan");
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

    // ---- Schema v2 and the frontier (the Chief of Staff plan, §3.1 and §2.4) ----

    const V2: &str = include_str!("../../kaava-ipc/fixtures/plan_v2_sample.md");

    fn ids(v: &[String]) -> Vec<&str> {
        v.iter().map(String::as_str).collect()
    }

    /// The v2 sample reads whole: its fields, the repeated id named and dropped, an odd state unknown.
    #[test]
    fn a_v2_plan_reads_its_fields() {
        let p = parse_file(V2.as_bytes(), true).unwrap();
        assert!(p.v2);
        assert_eq!(p.cos, Some(PlanCos { folder: Some("docs/cos/offline-reading".into()), integration: Some("cos/offline-reading".into()) }));
        assert_eq!(p.phases[0].spec.as_deref(), Some("docs/cos/offline-reading/spec.md"));
        assert_eq!(p.tasks.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["T01", "T02", "T03", "T04", "T05", "T06", "T07"]);
        assert_eq!((ids(&p.duplicates), p.dropped), (vec!["T03"], 1));
        let t2 = &p.tasks[1];
        assert_eq!((t2.area.as_deref(), t2.size, t2.branch.as_deref(), t2.model.as_deref(), t2.effort.as_deref(), t2.tries), (Some("supervisor"), Some(TaskSize::M), Some("worktree-agent-a2"), Some("opus"), Some("medium"), Some(1)));
        assert_eq!(ids(&t2.context), ["interfaces#cache", "commands#tests"]);
        assert_eq!(p.tasks[0].merged.as_deref(), Some("a1b2c3d"));
        assert_eq!(p.tasks[6].state, TaskState::Unknown);
        // A v1 plan has none of it.
        let v1 = parse_file(SAMPLE.as_bytes(), true).unwrap();
        assert!(!v1.v2 && v1.cos.is_none() && v1.tasks.iter().all(|t| t.area.is_none() && t.context.is_empty()));
    }

    /// The change-request plan's contract (CM-A0): this reader, from before its states and fields,
    /// reads a plan with `reopened`, `cancelled` and `changes` as before. Nothing is dropped or
    /// refused, the two new states are unknown (so never Ready), and the new fields are ignored.
    /// CM-A1 reads them; this test then changes with it.
    #[test]
    fn a_plan_with_change_requests_reads_as_before_here() {
        let p = parse_file(include_str!("../../kaava-ipc/fixtures/plan_v2_changes_sample.md").as_bytes(), true).unwrap();
        assert!(p.v2);
        assert_eq!((p.tasks.len(), p.dropped), (10, 0));
        let unknown: Vec<&str> = p.tasks.iter().filter(|t| t.state == TaskState::Unknown).map(|t| t.id.as_str()).collect();
        assert_eq!(unknown, ["T04", "T05", "T06", "T07"]);
        assert!(p.changes.is_empty() && p.phases[0].spec_rev.is_none() && p.tasks.iter().all(|t| t.changes.is_empty() && t.kind.is_none()));
        let f = frontier(&p).unwrap();
        assert!(!f.ready.iter().any(|r| unknown.contains(&r.as_str())));
        assert!(f.cancelled.is_empty() && f.waits_on_cancelled.is_empty());
    }

    /// C18 extended: v2's caps (200 tasks, 16 after, 8 context) hold for a v2 plan only.
    #[test]
    fn a_v2_plan_has_its_own_caps() {
        let after: Vec<String> = (0..20).map(|i| format!("\"a{i}\"")).collect();
        let tasks: Vec<String> = (0..250).map(|i| format!(r#"{{"id": "t{i}", "phase": "1", "name": "n", "after": [{}], "context": ["a","b","c","d","e","f","g","h","i","j"]}}"#, after.join(","))).collect();
        let json = |schema: &str| format!(r#"{{"schema": "{schema}", "tasks": [{}]}}"#, tasks.join(","));
        let p = parse_file(json("kaava.build-plan/2").as_bytes(), false).unwrap();
        assert_eq!((p.tasks.len(), p.dropped, p.tasks[0].after.len(), p.tasks[0].context.len()), (200, 50, 16, 8));
        let p = parse_file(json("kaava.build-plan/1").as_bytes(), false).unwrap();
        assert_eq!((p.tasks.len(), p.tasks[0].after.len()), (250, 20));
    }

    /// §2.4: Ready, Blocked with what it waits on, a cycle reported once and never Ready, a dangling
    /// `after` named, the repeated id named, widths per area, the L task named. Nothing invented.
    #[test]
    fn the_frontier_is_computed_honestly() {
        let p = parse_file(V2.as_bytes(), true).unwrap();
        let f = frontier(&p).unwrap();
        assert_eq!(ids(&f.ready), ["T03"]);
        assert_eq!(f.blocked, [BlockedTask { task: "T04".into(), waits: vec!["T02".into(), "T09".into()] }, BlockedTask { task: "T05".into(), waits: vec!["T06".into()] }, BlockedTask { task: "T06".into(), waits: vec!["T05".into()] }]);
        assert_eq!(f.cycles, [vec!["T05".to_owned(), "T06".to_owned()]]);
        assert_eq!(f.dangling, [DanglingAfter { task: "T04".into(), after: "T09".into() }]);
        assert_eq!((ids(&f.duplicates), ids(&f.large)), (vec!["T03"], vec!["T04"]));
        assert_eq!(
            f.areas,
            [AreaWidth { area: Some("supervisor".into()), tasks: 2, widest: 1 }, AreaWidth { area: Some("desktop".into()), tasks: 3, widest: 2 }, AreaWidth { area: None, tasks: 2, widest: 0 }]
        );
        assert_eq!(frontier(&BuildPlan::default()), None);
        // A task after itself is a cycle; a cycle member that is done doesn't make its partner Ready.
        let q = parse_file(br#"{"tasks": [{"id": "a", "phase": "1", "name": "n", "after": ["a"]}, {"id": "b", "phase": "1", "name": "n", "state": "done", "after": ["c"]}, {"id": "c", "phase": "1", "name": "n", "after": ["b"]}]}"#, false).unwrap();
        let g = frontier(&q).unwrap();
        assert!(g.ready.is_empty(), "{g:?}");
        assert_eq!(g.cycles, [vec!["a".to_owned()], vec!["b".to_owned(), "c".to_owned()]]);
    }

    /// CS4's fuzz pass on the frontier: every cut and flipped byte of the v2 sample that parses
    /// gives a frontier that never panics, names only tasks of the plan as Ready, and never a
    /// cycle's task as Ready.
    #[test]
    fn a_damaged_v2_plan_never_panics_or_invents_a_ready_task() {
        let check = |p: &BuildPlan| {
            if let Some(f) = frontier(p) {
                for r in &f.ready {
                    assert!(p.tasks.iter().any(|t| &t.id == r && t.state == TaskState::NotStarted));
                    assert!(!f.cycles.iter().flatten().any(|c| c == r));
                }
            }
        };
        let bytes = V2.as_bytes();
        for cut in 0..bytes.len() {
            if let Ok(p) = parse_file(&bytes[..cut], true) {
                check(&p);
            }
        }
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        for _ in 0..3000 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let mut b = bytes.to_vec();
            let i = (seed as usize) % b.len();
            b[i] = (seed >> 32) as u8;
            if let Ok(p) = parse_file(&b, true) {
                check(&p);
            }
        }
        // A long chain and a wide fan: no stack trouble, widths as drawn.
        let chain: Vec<String> = (0..200).map(|i| if i == 0 { r#"{"id": "c0", "phase": "1", "name": "n"}"#.to_owned() } else { format!(r#"{{"id": "c{i}", "phase": "1", "name": "n", "after": ["c{}"]}}"#, i - 1) }).collect();
        let p = parse_file(format!(r#"{{"schema": "kaava.build-plan/2", "tasks": [{}]}}"#, chain.join(",")).as_bytes(), false).unwrap();
        assert_eq!(frontier(&p).unwrap().areas[0].widest, 1);
    }
}
