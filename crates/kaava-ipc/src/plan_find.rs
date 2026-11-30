//! Run plan… (the walkthrough, docs/plans/2026-11-30-run-plan-walkthrough.md; [`FEATURE_PLAN_FIND`]):
//! the plan files a project folder holds, newest first, each with its title, its first lines and a
//! count of its phases and tasks, and the folder's shape from its file list alone (how many files,
//! which extensions, its top-level folders, whether it holds mockups). Read-only and capped: names
//! and metadata from the file system, and only the first [`HEAD_READ_MAX`] bytes of at most
//! [`READ_MAX`] plan files. No model call, no git. In a file of its own (as `new_project.rs`), so
//! `messages.rs` holds only the variants. The phone never asks for it (the bridge refuses it).

use serde::{Deserialize, Serialize};

/// In [`crate::ServerMsg::Welcome`]'s `features`: the supervisor understands
/// [`crate::ClientMsg::PlanFind`] and answers [`crate::ServerMsg::PlanFound`].
pub const FEATURE_PLAN_FIND: &str = "plan_find";
/// The most plan files listed (the newest); the rest are counted in `more`.
pub const FOUND_MAX: usize = 24;
/// The most plan files whose head is read, and how much of each.
pub const READ_MAX: usize = 16;
pub const HEAD_READ_MAX: u64 = 64 << 10;
/// The first lines given per plan, and the longest line (characters).
pub const LINES_MAX: usize = 4;
pub const LINE_MAX: usize = 160;
/// The most directory entries the file list looks at, and how deep it goes.
pub const ENTRIES_MAX: usize = 4000;
pub const DEPTH_MAX: usize = 6;
/// The most extensions and top-level folders given.
pub const EXTS_MAX: usize = 12;
pub const TOP_MAX: usize = 32;

/// One plan file found: its path relative to the folder (`/`-separated), its size, when it last
/// changed (ms since the epoch; 0: unknown), its title (the first `#` heading), its first lines of
/// text, and its phases and tasks as counted from its headings and checkboxes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FoundPlan {
    pub path: String,
    pub bytes: u64,
    #[serde(default)]
    pub modified: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<String>,
    #[serde(default)]
    pub phases: u32,
    #[serde(default)]
    pub tasks: u32,
}

/// One extension (lower case, no dot) and how many files have it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExtCount {
    pub ext: String,
    pub files: u32,
}

/// The folder's shape, from its file list only: `files` counted (generated and dot folders not
/// entered), `capped` when [`ENTRIES_MAX`] stopped the count, the commonest extensions, its
/// top-level folders, and whether it holds mockups (images under a folder named `mockups`,
/// `designs` or `wireframes`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RepoShape {
    pub files: u32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub capped: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exts: Vec<ExtCount>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub top: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mockups: bool,
}

/// A plan's title, first lines, phases and tasks, from its text (pure; the desktop's preview).
///
/// - **Title:** the first heading of level 1 (else of any level) outside a code fence.
/// - **Lines:** the first [`LINES_MAX`] lines of prose (not a heading, a fence, a table or a rule),
///   each cut at [`LINE_MAX`] characters.
/// - **Phases:** the headings whose text starts with Phase, Milestone, Stage or Part (a word, then
///   anything); with none, the level-2 headings when there are at least two.
/// - **Tasks:** the list checkboxes (`- [ ]`, `- [x]`, `* [ ]`) plus the headings starting with
///   Task or Ticket.
pub fn read_plan(text: &str) -> (Option<String>, Vec<String>, u32, u32) {
    let (mut title, mut any_title) = (None::<String>, None::<String>);
    let mut lines = Vec::new();
    let (mut named_phases, mut h2, mut tasks) = (0u32, 0u32, 0u32);
    let mut fence = false;
    for raw in text.lines() {
        let l = raw.trim();
        if l.starts_with("```") || l.starts_with("~~~") {
            fence = !fence;
            continue;
        }
        if fence {
            continue;
        }
        if let Some(h) = heading(l) {
            let (level, words) = h;
            if level == 1 && title.is_none() {
                title = Some(cut(words));
            }
            if any_title.is_none() {
                any_title = Some(cut(words));
            }
            if level == 2 {
                h2 += 1;
            }
            let first = words.split(|c: char| !c.is_alphanumeric()).next().unwrap_or("").to_ascii_lowercase();
            if ["phase", "milestone", "stage", "part"].contains(&first.as_str()) {
                named_phases += 1;
            }
            if ["task", "ticket"].contains(&first.as_str()) {
                tasks += 1;
            }
            continue;
        }
        let item = l.strip_prefix("- ").or_else(|| l.strip_prefix("* "));
        if item.is_some_and(|i| i.starts_with("[ ]") || i.starts_with("[x]") || i.starts_with("[X]")) {
            tasks += 1;
        }
        let prose = !l.is_empty() && !l.starts_with('|') && !l.starts_with("---") && !l.starts_with("***") && !l.starts_with("<!--");
        if prose && lines.len() < LINES_MAX {
            lines.push(cut(l));
        }
    }
    let phases = if named_phases > 0 { named_phases } else if h2 >= 2 { h2 } else { 0 };
    (title.or(any_title), lines, phases, tasks)
}

/// A Markdown heading's level and words (`## Phase 1` → (2, "Phase 1")).
fn heading(l: &str) -> Option<(usize, &str)> {
    let level = l.chars().take_while(|&c| c == '#').count();
    (1..=6).contains(&level).then(|| l[level..].strip_prefix(' ').map(|w| (level, w.trim())))?
}

/// `s` cut at [`LINE_MAX`] characters.
fn cut(s: &str) -> String {
    s.chars().take(LINE_MAX).collect()
}

/// Whether `rel` (a `/`-separated path relative to the folder) is a plan file Run plan… lists:
/// `docs/plans/*.md`, `plans/*.md`, `PLAN.md`, `docs/PLAN.md`, `docs/BUILD-PLAN.md`, or a
/// `*.plan.md` at the top or in `docs/`.
pub fn is_plan(rel: &str) -> bool {
    let low = rel.to_ascii_lowercase();
    if !low.ends_with(".md") {
        return false;
    }
    let (dir, name) = low.rsplit_once('/').unwrap_or(("", &low));
    matches!(dir, "docs/plans" | "plans") || (matches!(dir, "" | "docs") && (name == "plan.md" || name.ends_with(".plan.md"))) || low == "docs/build-plan.md"
}
