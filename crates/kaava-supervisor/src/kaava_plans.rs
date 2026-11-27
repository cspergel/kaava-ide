//! Kaava's own plans as a Build Map source (the controller plan, M2.8; M1's question 5): this
//! repository's `docs/plans/*.md`, read as one [`BuildPlan`], pure: the files' names and bytes in.
//! Read-only, behind a per-project setting ([`kaava_ipc::plan::PlanSource::KaavaPlans`]).
//!
//! - **Groups:** each plan file is a group of columns, newest first (by file name, which starts
//!   with its date). A phase is a heading `Phase <id>` or `Part <id>` (`### Phase M2 …`,
//!   `### Part A: …`); the tasks before a file's first phase heading are a phase named after the
//!   file's title. A phase with no task is no column.
//! - **Tasks:** a heading `Task <id>:` (`### Task 3:`, `#### Task A1:`) or `<id>:` where the id is
//!   letters then digits, dots between (`#### M1.1:`, `### B5:`). Its name is the heading's rest.
//!   A task is under the phase of the nearest phase heading above it of a higher level.
//! - **Done only from evidence:** a task is `done` when an "As built" paragraph (a line that starts
//!   `**As built` or `As built`, or a heading that does) sits under its heading, before the next
//!   heading of its level or higher. Every other task is `not_started`: never guessed as working.
//! - **Code is not text:** a heading inside a fenced block (``` or ~~~) is not one.
//! - **Honest:** a task id repeated in one file is dropped and counted; one repeated across files
//!   is named with its file (`3 (collision-radar)`). A file that is not UTF-8 is left out and
//!   counted. The caps are `build_plan`'s.

use kaava_ipc::plan::{BuildPlan, PlanPhase, PlanTask, TaskState};

use crate::build_plan::{PHASES_MAX, TASKS_MAX, TEXT_MAX};

/// The folder read, relative to the project's.
pub const DIR: &str = "docs/plans";
/// The most plan files read (the newest), and the most bytes in all.
pub const FILES_MAX: usize = 64;
pub const BYTES_MAX: u64 = 16 << 20;

/// A heading: its level (1-6) and its text, trimmed, or `None`.
fn heading(line: &str) -> Option<(usize, &str)> {
    let t = line.trim_end_matches(['\r', '\n']);
    let indent = t.len() - t.trim_start_matches(' ').len();
    if indent > 3 {
        return None;
    }
    let t = &t[indent..];
    let level = t.bytes().take_while(|&b| b == b'#').count();
    if !(1..=6).contains(&level) {
        return None;
    }
    let rest = &t[level..];
    if !rest.is_empty() && !rest.starts_with([' ', '\t']) {
        return None;
    }
    Some((level, rest.trim().trim_end_matches('#').trim()))
}

/// A task heading's id and name: `Task <id>: name` or `<id>: name`.
fn task_of(text: &str) -> Option<(String, String)> {
    let (head, name) = text.split_once(':')?;
    let id = match head.strip_prefix("Task ") {
        Some(id) => id.trim(),
        None => {
            let h = head.trim();
            let letters = h.bytes().take_while(u8::is_ascii_alphabetic).count();
            let rest = &h[letters..];
            let ok = (1..=4).contains(&letters) && h.as_bytes()[0].is_ascii_uppercase() && !rest.is_empty() && rest.split('.').all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
            if !ok {
                return None;
            }
            h
        }
    };
    let ok = !id.is_empty() && id.len() <= 16 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.');
    ok.then(|| (id.to_owned(), cap(name.trim())))
}

/// A phase heading's id: `Phase <id>` or `Part <id>` (the word after, without its `:` or `,`).
fn phase_of(text: &str) -> Option<String> {
    let rest = text.strip_prefix("Phase ").or_else(|| text.strip_prefix("Part "))?;
    let id: String = rest.chars().take_while(|c| c.is_alphanumeric() || *c == '.').collect();
    (!id.is_empty() && id.len() <= 16).then_some(id)
}

/// "As built" at a paragraph's start (bold or not), any case.
fn as_built(line: &str) -> bool {
    let t = line.trim_start().trim_start_matches('*').trim_start();
    t.as_bytes().get(..8).is_some_and(|b| b.eq_ignore_ascii_case(b"as built"))
}

fn cap(s: &str) -> String {
    match s.char_indices().nth(TEXT_MAX) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s.to_owned(),
    }
}

/// A file's short name: its stem without the date (`2026-11-27-collision-radar.md` →
/// `collision-radar`).
pub fn short_name(file: &str) -> &str {
    let stem = file.strip_suffix(".md").unwrap_or(file);
    let b = stem.as_bytes();
    let dated = b.len() > 11 && b[..10].iter().enumerate().all(|(i, c)| if i == 4 || i == 7 { *c == b'-' } else { c.is_ascii_digit() }) && b[10] == b'-';
    if dated { &stem[11..] } else { stem }
}

struct Found {
    phase: Option<(usize, String, String)>,
    id: String,
    name: String,
    level: usize,
    done: bool,
}

/// One file's tasks, in order, each with the phase heading above it, and its title.
fn scan(md: &str) -> (Option<String>, Vec<Found>, u32) {
    let mut title = None;
    let mut out: Vec<Found> = Vec::new();
    let mut ids: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut dropped = 0;
    // The phase headings open now: (level, id, its heading's text).
    let mut phases: Vec<(usize, String, String)> = Vec::new();
    let mut open: Option<usize> = None; // the task whose section this is (an index into `out`)
    let mut fence: Option<(char, usize)> = None;
    for line in md.lines() {
        let t = line.trim_start_matches(' ');
        if line.len() - t.len() <= 3 {
            let run = |c: char| t.chars().take_while(|&x| x == c).count();
            match fence {
                Some((c, n)) => {
                    if run(c) >= n && t[run(c)..].trim().is_empty() {
                        fence = None;
                    }
                    continue;
                }
                None => {
                    if let Some(c) = ['`', '~'].into_iter().find(|&c| run(c) >= 3) {
                        fence = Some((c, run(c)));
                        continue;
                    }
                }
            }
        } else if fence.is_some() {
            continue;
        }
        let Some((level, text)) = heading(line) else {
            if let Some(i) = open
                && as_built(line)
            {
                out[i].done = true;
            }
            continue;
        };
        if level == 1 && title.is_none() {
            title = Some(cap(text));
        }
        if let Some(i) = open {
            if level > out[i].level {
                if as_built(text) {
                    out[i].done = true;
                }
                continue;
            }
            open = None;
        }
        phases.retain(|(l, _, _)| *l < level);
        if let Some(id) = phase_of(text) {
            phases.push((level, id, cap(text)));
        } else if let Some((id, name)) = task_of(text) {
            if !ids.insert(id.clone()) {
                dropped += 1;
                continue;
            }
            out.push(Found { phase: phases.last().cloned(), id, name, level, done: false });
            open = Some(out.len() - 1);
        }
    }
    (title, out, dropped)
}

/// The plan in `files` (each a name in [`DIR`] and its bytes): see the module docs.
pub fn parse(files: &[(String, Vec<u8>)]) -> BuildPlan {
    let mut order: Vec<&(String, Vec<u8>)> = files.iter().filter(|(n, _)| n.to_ascii_lowercase().ends_with(".md")).collect();
    order.sort_by(|a, b| b.0.cmp(&a.0));
    let mut dropped = 0u32;
    let mut scanned: Vec<(&str, Option<String>, Vec<Found>)> = Vec::new();
    for (name, bytes) in order {
        let Ok(text) = std::str::from_utf8(bytes) else {
            dropped += 1;
            continue;
        };
        let (title, found, d) = scan(text.strip_prefix('\u{feff}').unwrap_or(text));
        dropped += d;
        scanned.push((name.as_str(), title, found));
    }
    // An id in more than one file is named with its file's short name.
    let mut seen: std::collections::HashMap<&str, u32> = std::collections::HashMap::new();
    for (_, _, found) in &scanned {
        for f in found {
            *seen.entry(f.id.as_str()).or_default() += 1;
        }
    }
    let shared: std::collections::HashSet<String> = seen.into_iter().filter(|(_, n)| *n > 1).map(|(k, _)| k.to_owned()).collect();
    let mut phases: Vec<PlanPhase> = Vec::new();
    let mut tasks: Vec<PlanTask> = Vec::new();
    for (name, title, found) in &scanned {
        let short = short_name(name);
        let label = title.clone().unwrap_or_else(|| short.to_owned());
        // The phases of this file, in order of first use: (its key, the phase's id on the board).
        let mut mine: Vec<(Option<String>, String)> = Vec::new();
        for f in found {
            let key = f.phase.as_ref().map(|p| p.1.clone());
            let pid = match mine.iter().find(|(k, _)| *k == key) {
                Some((_, pid)) => pid.clone(),
                None => {
                    if phases.len() >= PHASES_MAX {
                        dropped += 1;
                        continue;
                    }
                    let pid = (phases.len() + 1).to_string();
                    let pname = match &f.phase {
                        Some((_, _, text)) => cap(&format!("{label} · {text}")),
                        None => label.clone(),
                    };
                    phases.push(PlanPhase { id: pid.clone(), name: pname, goal: Some(format!("{DIR}/{name}")) });
                    mine.push((key, pid.clone()));
                    pid
                }
            };
            if tasks.len() >= TASKS_MAX {
                dropped += 1;
                continue;
            }
            let id = if shared.contains(&f.id) { format!("{} ({short})", f.id) } else { f.id.clone() };
            tasks.push(PlanTask { id, phase: pid, name: f.name.clone(), does: None, fits: None, state: if f.done { TaskState::Done } else { TaskState::NotStarted }, owner: None, after: vec![] });
        }
    }
    BuildPlan { title: Some(format!("Kaava plans ({DIR}, {} file{})", scanned.len(), if scanned.len() == 1 { "" } else { "s" })), phases, tasks, revisions: vec![], dropped }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(name: &str, md: &str) -> BuildPlan {
        parse(&[(name.to_owned(), md.as_bytes().to_vec())])
    }

    fn states(p: &BuildPlan) -> Vec<(&str, TaskState)> {
        p.tasks.iter().map(|t| (t.id.as_str(), t.state)).collect()
    }

    const SAMPLE: &str = "# The sample plan\n\nWords.\n\n### Task 0: Baseline\nDo it.\n\n**As built (Task 0, 2026-11-26):** done.\n\n### Task 1: The record\nNot yet.\n\n### Phase M2: playbooks\n\n#### M2.0: Fake Claude\n**As built (M2.0):** yes\n#### M2.1: Format\n##### Notes\nAs built, the format…\n#### M2 decisions\n#### M2.2: Runner\n```md\n#### M2.9: in a fence\n**As built (M2.9)**\n```\nThe runner waits.\n~~~\n### Task 7: fenced\n~~~\n";

    /// C18's half: done only with an As built note (bold or not, under its heading or in a lower
    /// heading of its section), every other task not started; a phase heading groups its tasks; a
    /// heading inside a fence is no heading and its As built no note; a heading that is no task
    /// ("M2 decisions") ends the section.
    #[test]
    fn done_only_with_an_as_built_note() {
        let p = one("2026-11-27-sample.md", SAMPLE);
        assert_eq!(states(&p), [("0", TaskState::Done), ("1", TaskState::NotStarted), ("M2.0", TaskState::Done), ("M2.1", TaskState::Done), ("M2.2", TaskState::NotStarted)]);
        assert_eq!(p.phases.iter().map(|x| (x.id.as_str(), x.name.as_str())).collect::<Vec<_>>(), [("1", "The sample plan"), ("2", "The sample plan · Phase M2: playbooks")]);
        assert_eq!(p.tasks[2].phase, "2");
        assert_eq!(p.phases[0].goal.as_deref(), Some("docs/plans/2026-11-27-sample.md"));
        assert_eq!(p.dropped, 0);
        assert!(p.tasks.iter().all(|t| t.owner.is_none() && t.after.is_empty()), "nothing invented");
        // The boundary: an "As built" in the next task's section is that task's, not this one's.
        let p = one("a.md", "### Task 1: a\ntext\n### Task 2: b\n**As built:** b\n");
        assert_eq!(states(&p), [("1", TaskState::NotStarted), ("2", TaskState::Done)]);
        // Words that only mention it are no note.
        let p = one("a.md", "### Task 1: a\nIt gets an \"As built\" note when done.\n- **As built** in a list\n");
        assert_eq!(states(&p), [("1", TaskState::NotStarted)]);
    }

    /// Ids: a repeat in one file dropped and counted, one across files named with its file; files
    /// newest first; a file that is not UTF-8 left out and counted; other names ignored.
    #[test]
    fn ids_are_unique_and_files_newest_first() {
        let files = vec![
            ("2026-11-22-old.md".to_owned(), b"# Old\n### Task 1: first\n### Task 1: again\n### X9: odd\n".to_vec()),
            ("2026-11-27-new.md".to_owned(), b"# New\n### Task 1: one\n**As built**\n".to_vec()),
            ("2026-11-25-bad.md".to_owned(), vec![0xff, 0xfe, b'#']),
            ("notes.txt".to_owned(), b"### Task 5: not a plan\n".to_vec()),
        ];
        let p = parse(&files);
        assert_eq!(p.tasks.iter().map(|t| (t.id.as_str(), t.phase.as_str())).collect::<Vec<_>>(), [("1 (new)", "1"), ("1 (old)", "2"), ("X9", "2")]);
        assert_eq!(p.dropped, 2, "the repeat and the file that is not UTF-8");
        assert_eq!(p.title.as_deref(), Some("Kaava plans (docs/plans, 2 files)"));
        assert_eq!(short_name("2026-11-27-collision-radar.md"), "collision-radar");
        assert_eq!(short_name("notes.md"), "notes");
    }

    /// Headings that are not tasks: lower-case ids, prose with a colon, too long an id, a heading
    /// with no space after its marks, an indented code line, an id with a dash.
    #[test]
    fn only_task_headings_are_tasks() {
        let p = one("a.md", "### Part 1: Research\n### rec. 3: no\n### Questions: no\n### M: no\n### ABCDE1: no\n###Task 2: no\n    ### Task 3: code\n### Task 0a: yes\n### Task 4-b: no\n### B5: yes\n");
        assert_eq!(states(&p), [("0a", TaskState::NotStarted), ("B5", TaskState::NotStarted)]);
        assert_eq!(p.phases.len(), 1, "a phase heading at the tasks' own level is no phase of theirs");
        assert_eq!(p.phases[0].name, "a");
    }

    /// The controller plan itself (this repository's, as a fixture): M1.0–M1.7 have As built notes
    /// and are done; M1.8 (gates and the hands-on round) has none and is not started; nor has M2.10. Nothing panics on any of this repository's plans, and no task is invented.
    #[test]
    fn this_repositorys_plans_read_honestly() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/plans");
        let mut files = Vec::new();
        for e in std::fs::read_dir(&dir).unwrap().flatten() {
            files.push((e.file_name().to_string_lossy().into_owned(), std::fs::read(e.path()).unwrap()));
        }
        let p = parse(&files);
        let st = |id: &str| p.tasks.iter().find(|t| t.id == id).map(|t| t.state);
        for id in ["M1.0", "M1.1", "M1.2", "M1.3", "M1.4", "M1.5", "M1.6", "M1.7"] {
            assert_eq!(st(id), Some(TaskState::Done), "{id}");
        }
        assert_eq!(st("M1.8"), Some(TaskState::NotStarted));
        // The last of M2, the gates and the hands-on round, waits for every lane.
        assert_eq!(st("M2.10"), Some(TaskState::NotStarted));
        let all: String = files.iter().map(|(_, b)| String::from_utf8_lossy(b).into_owned()).collect();
        assert!(p.tasks.iter().all(|t| all.contains(t.id.split(" (").next().unwrap())), "a task invented");
        assert!(p.tasks.iter().all(|t| matches!(t.state, TaskState::Done | TaskState::NotStarted)));
    }

    /// C18's speed and fuzz: a 1 MB plan in 20 ms (release; debug 10x); every cut and flipped byte
    /// of the sample never panics and never yields a task whose id is not in the text.
    #[test]
    fn a_big_or_damaged_plan_is_fast_and_never_invents() {
        let mut md = String::from("# Big\n");
        let mut n = 0;
        while md.len() < (1 << 20) {
            md.push_str(&format!("### Task {n}: a task with a name\nSome text that goes on for a while, as plans do.\n\n**As built (Task {n}):** it was.\n\n"));
            n += 1;
        }
        let budget = if cfg!(debug_assertions) { 200 } else { 20 };
        let t = std::time::Instant::now();
        let p = one("big.md", &md);
        let ms = t.elapsed().as_millis();
        assert_eq!(p.tasks.len(), TASKS_MAX.min(n));
        assert!(ms <= budget, "{ms} ms");
        let bytes = SAMPLE.as_bytes();
        for cut in 0..bytes.len() {
            let p = parse(&[("a.md".to_owned(), bytes[..cut].to_vec())]);
            assert!(p.tasks.iter().all(|t| SAMPLE.contains(&t.id)), "{cut}");
        }
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        for _ in 0..2000 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let mut b = bytes.to_vec();
            let i = (seed as usize) % b.len();
            b[i] = (seed >> 32) as u8;
            let p = parse(&[("a.md".to_owned(), b)]);
            assert!(p.tasks.len() <= 6);
        }
    }
}
