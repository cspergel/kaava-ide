//! The planning files a project folder already has (the controller plan, "Decided 2026-11-27 (the
//! user): planning presets for existing projects"): what the desktop's planning presets name
//! ("Import my existing plan"), and whether the folder is an existing project ("Map this project"
//! first) or a new one ("Create a build plan" first). Read-only and capped: names and sizes from
//! the file system's metadata; the only bytes read are a README's first [`README_READ_MAX`] and the
//! first [`PLAN_READ_MAX`] of the newest [`PLANS_READ`] `docs/plans/*.md` files. Git is asked one
//! one thing, through git.rs's allow-list ([`history`]: `rev-parse --verify -q HEAD`), and only
//! for a folder that is there ([`reply`]).
//!
//! - **The files** ([`NAMED`]): `docs/BUILD-PLAN.md`, `ROADMAP.md`, `docs/ROADMAP.md`, `TODO.md`,
//!   `PLAN.md`, `CHANGELOG.md` (its size only: the preset asks for its latest entries), each a
//!   regular file; `docs/plans/*.md`, the newest [`SURVEY_PLANS_MAX`] by name (the rest counted in
//!   `more`); `README.md` only when a heading of level 1-3 outside a code fence names a roadmap
//!   ([`ROADMAP_WORDS`]), that heading given as `section`.
//! - **Kaava's plan format:** a `docs/plans/*.md` file is in it when [`kaava_plans::parse`] finds a
//!   task heading in it with an As built note (done from evidence): the Build Map's
//!   [`PlanSource::KaavaPlans`](kaava_ipc::plan::PlanSource) would show it as it is.
//! - **Existing:** the folder's repository has a commit, or it has a planning file, or at least
//!   [`CONTENT_MIN`] files beyond a new project's skeleton, counted in the folder and one level
//!   down, [`ENTRIES_MAX`] entries looked at in all. The skeleton: names starting with `.` (`.git`,
//!   `.gitignore`, `.claude`, `.vscode`, ...), `README*`, `LICENSE*`/`LICENCE*`, `CLAUDE.md`,
//!   `AGENTS.md`; generated folders ([`GENERATED`]) are neither counted nor entered.

use std::{io::Read, path::Path};

use kaava_ipc::plan::{SURVEY_PLANS_MAX, SurveyFile, TaskState};

use crate::{
    git::{self, Call},
    kaava_plans,
};

/// The single planning files looked for, in the order a survey lists them (`docs/plans/*.md` after
/// `PLAN.md`, the README last).
pub const NAMED: [&str; 6] = ["docs/BUILD-PLAN.md", "ROADMAP.md", "docs/ROADMAP.md", "TODO.md", "PLAN.md", "CHANGELOG.md"];
/// The newest `docs/plans/*.md` files read to judge their format, and how much of each.
pub const PLANS_READ: usize = 8;
pub const PLAN_READ_MAX: u64 = 256 << 10;
/// How much of a README is read for its roadmap heading.
pub const README_READ_MAX: u64 = 64 << 10;
/// Words a README heading names a roadmap by (lowercase, as a substring).
pub const ROADMAP_WORDS: [&str; 7] = ["roadmap", "todo", "to do", "to-do", "planned", "next steps", "future work"];
/// Files beyond the skeleton that make a folder an existing project.
pub const CONTENT_MIN: usize = 3;
/// The most directory entries looked at to count them.
pub const ENTRIES_MAX: usize = 512;
/// Generated folders: neither counted nor entered.
pub const GENERATED: [&str; 7] = ["node_modules", "target", "dist", "build", "venv", "__pycache__", "out"];
/// The longest section heading given (characters).
const SECTION_MAX: usize = 80;

/// What a survey found ([`kaava_ipc::ServerMsg::PlanSurvey`]'s fields).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Survey {
    pub existing: bool,
    pub history: bool,
    pub files: Vec<SurveyFile>,
    pub more: u32,
    pub kaava_plans: bool,
}

/// Whether folder `folder`'s repository has a commit: `rev-parse --verify -q HEAD` through git.rs
/// (one read-only spawn; no repository, no commit or no git: false).
pub fn history(folder: &Path) -> bool {
    git::read(folder, &Call::Head).is_some_and(|l| l.first().is_some_and(|s| !s.trim().is_empty()))
}

/// The first `max` bytes of file `p` (opened for reading only, shared).
fn head(p: &Path, max: u64) -> Option<Vec<u8>> {
    let mut b = Vec::new();
    std::fs::File::open(p).ok()?.take(max).read_to_end(&mut b).ok()?;
    Some(b)
}

/// `bytes` as text, a character cut at its end dropped (a capped read); `None`: not UTF-8.
fn text_prefix(bytes: &[u8]) -> Option<&str> {
    match std::str::from_utf8(bytes) {
        Ok(s) => Some(s),
        Err(e) if e.error_len().is_none() => std::str::from_utf8(&bytes[..e.valid_up_to()]).ok(),
        Err(_) => None,
    }
}

/// The size of regular file `p`.
fn file_len(p: &Path) -> Option<u64> {
    std::fs::metadata(p).ok().filter(std::fs::Metadata::is_file).map(|m| m.len())
}

/// A README's first heading (level 1-3, outside a code fence) that names a roadmap.
pub fn roadmap_heading(text: &str) -> Option<String> {
    let mut fence: Option<(char, usize)> = None;
    for line in text.lines() {
        let t = line.trim_start();
        let lead = line.len() - t.len();
        if lead <= 3 {
            let c = t.chars().next().unwrap_or(' ');
            let n = t.chars().take_while(|&x| x == c).count();
            if (c == '`' || c == '~') && n >= 3 {
                match fence {
                    None => fence = Some((c, n)),
                    Some((f, m)) if f == c && n >= m && t[n..].trim().is_empty() => fence = None,
                    _ => {}
                }
                continue;
            }
        }
        if fence.is_some() || lead > 3 {
            continue;
        }
        let level = t.bytes().take_while(|&b| b == b'#').count();
        if !(1..=3).contains(&level) || !t[level..].starts_with([' ', '\t']) {
            continue;
        }
        let words = t[level..].trim().trim_end_matches('#').trim();
        let lower = words.to_lowercase();
        if ROADMAP_WORDS.iter().any(|w| lower.contains(w)) {
            return Some(words.chars().take(SECTION_MAX).collect());
        }
    }
    None
}

/// Whether a skeleton name (see the module docs): a new project has these and nothing else.
fn skeleton(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.starts_with('.') || n.starts_with("readme") || n.starts_with("license") || n.starts_with("licence") || n == "claude.md" || n == "agents.md"
}

/// Files beyond the skeleton in `folder` and one level down, counted up to [`CONTENT_MIN`].
fn content_files(folder: &Path) -> usize {
    let (mut found, mut looked) = (0usize, 0usize);
    let mut dirs = Vec::new();
    let Ok(top) = std::fs::read_dir(folder) else { return 0 };
    for e in top.flatten() {
        looked += 1;
        if looked > ENTRIES_MAX || found >= CONTENT_MIN {
            return found;
        }
        let name = e.file_name().to_string_lossy().into_owned();
        let Ok(kind) = e.file_type() else { continue };
        if skeleton(&name) {
            continue;
        }
        if kind.is_dir() {
            if !GENERATED.contains(&name.to_ascii_lowercase().as_str()) {
                dirs.push(e.path());
            }
        } else if kind.is_file() {
            found += 1;
        }
    }
    for d in dirs {
        let Ok(inner) = std::fs::read_dir(&d) else { continue };
        for e in inner.flatten() {
            looked += 1;
            if looked > ENTRIES_MAX || found >= CONTENT_MIN {
                return found;
            }
            if e.file_type().is_ok_and(|k| k.is_file()) && !skeleton(&e.file_name().to_string_lossy()) {
                found += 1;
            }
        }
    }
    found
}

/// Whether one plan file's text is in Kaava's plan format: a task with an As built note.
fn kaava_format(name: &str, bytes: &[u8]) -> bool {
    let Some(text) = text_prefix(bytes) else { return false };
    kaava_plans::parse(&[(name.to_owned(), text.as_bytes().to_vec())]).tasks.iter().any(|t| t.state == TaskState::Done)
}

/// The survey of folder `folder` (see the module docs); `history` from [`history`].
pub fn survey(folder: &Path, history: bool) -> Survey {
    let mut s = Survey { history, ..Survey::default() };
    let at = |rel: &str| folder.join(rel.replace('/', "\\"));
    let named = |rel: &str, s: &mut Survey| {
        if let Some(bytes) = file_len(&at(rel)) {
            s.files.push(SurveyFile { path: rel.to_owned(), bytes, section: None });
        }
    };
    for rel in &NAMED[..5] {
        named(rel, &mut s);
    }
    // docs/plans/*.md, newest first by name (each starts with its date in Kaava's own).
    if let Ok(entries) = std::fs::read_dir(at(kaava_plans::DIR)) {
        let mut plans: Vec<(String, u64)> = entries
            .flatten()
            .take(ENTRIES_MAX)
            .filter_map(|e| {
                let n = e.file_name().to_str()?.to_owned();
                let m = e.metadata().ok().filter(std::fs::Metadata::is_file)?;
                n.to_ascii_lowercase().ends_with(".md").then_some((n, m.len()))
            })
            .collect();
        plans.sort_by(|a, b| b.0.cmp(&a.0));
        s.more = plans.len().saturating_sub(SURVEY_PLANS_MAX) as u32;
        let dir = at(kaava_plans::DIR);
        s.kaava_plans = plans.iter().take(PLANS_READ).any(|(n, _)| head(&dir.join(n), PLAN_READ_MAX).is_some_and(|b| kaava_format(n, &b)));
        s.files.extend(plans.into_iter().take(SURVEY_PLANS_MAX).map(|(n, bytes)| SurveyFile { path: format!("{}/{n}", kaava_plans::DIR), bytes, section: None }));
    }
    named(NAMED[5], &mut s);
    let readme = at("README.md");
    if let Some(bytes) = file_len(&readme)
        && let Some(section) = head(&readme, README_READ_MAX).as_deref().and_then(text_prefix).and_then(roadmap_heading)
    {
        s.files.push(SurveyFile { path: "README.md".into(), bytes, section: Some(section) });
    }
    s.existing = history || !s.files.is_empty() || content_files(folder) >= CONTENT_MIN;
    s
}

/// The reply to `plan_survey` for folder `path` (absolute, checked by the server): git is asked
/// only when the folder is there.
pub fn reply(path: &str) -> kaava_ipc::ServerMsg {
    let folder = Path::new(path);
    let s = survey(folder, folder.is_dir() && history(folder));
    let home = crate::agents::claude::claude_dir(None);
    let skills = skills(folder, home.as_deref());
    kaava_ipc::ServerMsg::PlanSurvey { path: path.to_owned(), existing: s.existing, history: s.history, files: s.files, more: s.more, kaava_plans: s.kaava_plans, skills }
}

/// The skills the Chief of Staff can offer to use (its plan, §2.9; R5: never installed, enabled or
/// required).
pub const SKILLS: [&str; 6] = ["grilling", "to-spec", "to-tickets", "implement-spec", "code-review", "tdd"];
/// The most skill folders looked at per place.
pub const SKILL_DIRS_MAX: usize = 256;

/// Which of [`SKILLS`] the project (`<folder>/.claude/skills/`) or the user (`<home>/skills/`,
/// Claude's own folder) has: a folder of that name, with or without a plugin's prefix (`x:name`,
/// `x-name`, `x_name`), holding a `SKILL.md`. Names only: no skill's file is read, in [`SKILLS`]'s
/// order.
pub fn skills(folder: &Path, home: Option<&Path>) -> Vec<String> {
    let mut found: Vec<&str> = Vec::new();
    let places = [Some(folder.join(".claude").join("skills")), home.map(|h| h.join("skills"))];
    for dir in places.into_iter().flatten() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten().take(SKILL_DIRS_MAX) {
            let Ok(name) = e.file_name().into_string() else { continue };
            let n = name.to_ascii_lowercase();
            let Some(skill) = SKILLS.iter().find(|s| n == **s || [':', '-', '_'].iter().any(|sep| n.strip_suffix(**s).is_some_and(|p| p.ends_with(*sep) && p.len() > 1))) else { continue };
            if e.path().join("SKILL.md").is_file() && !found.contains(skill) {
                found.push(skill);
            }
        }
    }
    SKILLS.iter().filter(|s| found.contains(s)).map(|s| (*s).to_owned()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(files: &[(&str, &str)]) -> tempfile::TempDir {
        let d = tempfile::Builder::new().prefix("kaava-survey-").tempdir().unwrap();
        for (rel, text) in files {
            let p = d.path().join(rel.replace('/', "\\"));
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        d
    }

    fn paths(s: &Survey) -> Vec<&str> {
        s.files.iter().map(|f| f.path.as_str()).collect()
    }

    /// §2.9: the skills' names, from the project and the user's folder (a stand-in here), a plugin's
    /// prefix allowed, a folder with no SKILL.md or another name left out; nothing read but names.
    #[test]
    fn the_skills_found_are_names_only() {
        let p = folder(&[(".claude/skills/to-tickets/SKILL.md", "x"), (".claude/skills/tdd/notes.md", "no SKILL.md"), (".claude/skills/other/SKILL.md", "x"), (".claude/skills/mp-code-review/SKILL.md", "x")]);
        let home = folder(&[("skills/engineering-grilling/SKILL.md", "x"), ("skills/to-tickets/SKILL.md", "x"), ("skills/x-tddx/SKILL.md", "x")]);
        assert_eq!(skills(p.path(), Some(home.path())), ["grilling", "to-tickets", "code-review"]);
        assert_eq!(skills(p.path(), None), ["to-tickets", "code-review"]);
        assert!(skills(&p.path().join("none"), None).is_empty());
    }

    #[test]
    fn the_named_files_are_found_by_name_and_size_in_order() {
        let d = folder(&[
            ("CHANGELOG.md", "## 1.2\n- x\n"),
            ("TODO.md", "- [ ] one\n"),
            ("ROADMAP.md", "# Roadmap\n"),
            ("docs/ROADMAP.md", "r"),
            ("PLAN.md", "p"),
            ("docs/BUILD-PLAN.md", "no json here"),
            ("docs/plans/2026-01-02-b.md", "# B\n"),
            ("docs/plans/2026-01-01-a.md", "# A\n"),
            ("docs/plans/notes.txt", "not markdown"),
            ("src/main.rs", "fn main() {}"),
        ]);
        let s = survey(d.path(), false);
        assert_eq!(paths(&s), ["docs/BUILD-PLAN.md", "ROADMAP.md", "docs/ROADMAP.md", "TODO.md", "PLAN.md", "docs/plans/2026-01-02-b.md", "docs/plans/2026-01-01-a.md", "CHANGELOG.md"]);
        assert_eq!(s.files.iter().find(|f| f.path == "TODO.md").unwrap().bytes, 10);
        assert_eq!(s.files.iter().find(|f| f.path == "CHANGELOG.md").unwrap().bytes, 11);
        assert!(s.existing, "planning files make an existing project");
        assert_eq!((s.more, s.kaava_plans, s.history), (0, false, false));
        // A folder named like a planning file is no file.
        let named_dir = folder(&[("ROADMAP.md/inner.txt", "x")]);
        assert_eq!(paths(&survey(named_dir.path(), false)), Vec::<&str>::new());
        // Nothing found: a new folder says so.
        let empty = folder(&[]);
        assert_eq!(survey(empty.path(), false), Survey::default());
        // A folder that is not there is an empty survey, not an error.
        assert_eq!(survey(&empty.path().join("gone"), false), Survey::default());
    }

    #[test]
    fn docs_plans_lists_the_newest_and_counts_the_rest() {
        let files: Vec<(String, String)> = (0..SURVEY_PLANS_MAX + 2).map(|i| (format!("docs/plans/2026-01-{:02}-p.md", i + 1), "# p\n".to_owned())).collect();
        let refs: Vec<(&str, &str)> = files.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        let d = folder(&refs);
        let s = survey(d.path(), false);
        assert_eq!(s.files.len(), SURVEY_PLANS_MAX);
        assert_eq!(s.more, 2);
        assert_eq!(s.files[0].path, format!("docs/plans/2026-01-{:02}-p.md", SURVEY_PLANS_MAX + 2), "the newest first");
        // Exactly at the cap: none more.
        let d = folder(&refs[..SURVEY_PLANS_MAX]);
        let s = survey(d.path(), false);
        assert_eq!((s.files.len(), s.more), (SURVEY_PLANS_MAX, 0));
    }

    #[test]
    fn kaava_plans_need_a_task_with_an_as_built_note() {
        let plain = "# Plan\n### Task 1: one\nDo it.\n### Task 2: two\n";
        let built = "# Plan\n### Task 1: one\nDo it.\n\n**As built (Task 1):** done.\n### Task 2: two\n";
        let fenced = "# Plan\n```\n### Task 1: one\n**As built (Task 1):** done.\n```\n";
        assert!(!survey(folder(&[("docs/plans/2026-a.md", plain)]).path(), false).kaava_plans, "tasks alone are any plan");
        assert!(survey(folder(&[("docs/plans/2026-a.md", built)]).path(), false).kaava_plans);
        assert!(!survey(folder(&[("docs/plans/2026-a.md", fenced)]).path(), false).kaava_plans, "a fenced heading is no task");
        // Only the newest PLANS_READ are read: one older than them is not.
        let mut files: Vec<(String, &str)> = (0..PLANS_READ).map(|i| (format!("docs/plans/2026-02-{:02}.md", i + 1), plain)).collect();
        files.push(("docs/plans/2026-01-01.md".into(), built));
        let refs: Vec<(&str, &str)> = files.iter().map(|(a, b)| (a.as_str(), *b)).collect();
        assert!(!survey(folder(&refs).path(), false).kaava_plans, "read past PLANS_READ");
        files.pop();
        files.push(("docs/plans/2026-03-01.md".into(), built));
        let refs: Vec<(&str, &str)> = files.iter().map(|(a, b)| (a.as_str(), *b)).collect();
        assert!(survey(folder(&refs).path(), false).kaava_plans);
        // Its As built note past the read cap is not seen; a character cut at the cap is no error.
        let long = format!("# Plan\n### Task 1: one\n{}é\n**As built (Task 1):** done.\n", "x".repeat(PLAN_READ_MAX as usize - 24));
        assert!(!survey(folder(&[("docs/plans/2026-a.md", &long)]).path(), false).kaava_plans);
        assert_eq!(text_prefix("aé".as_bytes().split_at(2).0), Some("a"));
        assert_eq!(text_prefix(b"a\xffb"), None);
    }

    #[test]
    fn a_readme_counts_only_with_an_obvious_roadmap_section() {
        let d = folder(&[("README.md", "# App\nWords.\n```\n## Roadmap\n```\n#### Roadmap\n")]);
        assert_eq!(paths(&survey(d.path(), false)), Vec::<&str>::new(), "a fenced or level-4 heading is not one");
        let readme = "# App\n\nSome text about planned work.\n## Next steps ##\n- a\n";
        let d = folder(&[("README.md", readme)]);
        let s = survey(d.path(), false);
        assert_eq!(s.files, [SurveyFile { path: "README.md".into(), bytes: readme.len() as u64, section: Some("Next steps".into()) }]);
        assert!(s.existing);
        assert_eq!(roadmap_heading("#Roadmap\n"), None, "no space: no heading");
        assert_eq!(roadmap_heading("   ## TODO\n").as_deref(), Some("TODO"));
        assert_eq!(roadmap_heading("    ## TODO\n"), None, "indented code");
        // Only the README's first 64 KiB are read.
        let late = format!("# App\n{}\n## Roadmap\n", "x".repeat(README_READ_MAX as usize));
        assert!(survey(folder(&[("README.md", &late)]).path(), false).files.is_empty());
    }

    #[test]
    fn existing_is_history_or_files_beyond_a_skeleton() {
        let skeleton_only = [(".gitignore", "x"), ("README.md", "# New\n"), ("LICENSE", "MIT"), ("CLAUDE.md", "c"), (".claude/settings.json", "{}"), ("node_modules/a/index.js", "x")];
        let d = folder(&skeleton_only);
        assert!(!survey(d.path(), false).existing, "a skeleton is a new project");
        assert!(survey(d.path(), true).existing, "git history is an existing project");
        // CONTENT_MIN - 1 files beyond it, one of them a level down: still new; one more: existing.
        let mut two: Vec<(&str, &str)> = skeleton_only.to_vec();
        two.extend([("package.json", "{}"), ("src/main.ts", "x")]);
        assert_eq!(CONTENT_MIN, 3);
        assert!(!survey(folder(&two).path(), false).existing);
        let mut three = two.clone();
        three.push(("src/app.ts", "y"));
        assert!(survey(folder(&three).path(), false).existing);
        // Two levels down is not looked at.
        let deep = [("a/b/c.txt", "x"), ("a/c/d.txt", "x"), ("a/d/e.txt", "x")];
        assert!(!survey(folder(&deep).path(), false).existing);
    }
}
