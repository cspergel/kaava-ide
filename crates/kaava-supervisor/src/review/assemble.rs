//! The review assembler (the review cards plan, Task 3), pure: the facts [`super::sources`]
//! gathered in, a [`Review`] out. No file, thread, clock or git of its own, so the honest-review
//! matrix (Task 6) runs as unit tests.
//!
//! - **The base** (RV4): the last Approve's `HEAD`, else the tab's `HEAD` at spawn, else a
//!   `--worktree` session's `originalHeadCommit`.
//! - **"Changes" says whose they are** (RV3). In a shared copy a file is "Edited by" the session
//!   only when one of its (or its subagents') edit calls named it: the radar's touch index (the
//!   files still dirty) and the window's edit calls (committed ones too). Every other file git shows
//!   changed since the base is "Also changed in this folder", never claimed. In its own copy every
//!   change is the session's.
//! - **Honest only:** counts of real things; "not seen" stays not seen ("No tests seen" is never
//!   "passed"); each risk names its evidence.

use std::collections::{HashMap, HashSet};

use kaava_ipc::{
    Check, CheckState, RepoOp, SessionId, TouchedFile,
    review::{Asked, BaseKind, Changes, ChangesUnknown, FileStat, Missing, Place, Review, ReviewCheck, ReviewState, ReviewWindow, Risk, RiskKind, Untracked},
};

use crate::{agents::claude::brief::cap, git::NumStat};

/// The most files a review holds (both groups and the untracked ones); past it, `more`.
pub const FILES_MAX: usize = 100;
/// A prompt's cap (the brief's).
pub const PROMPT_CAP: usize = 500;

/// One edit call of the session in the window: the file it named (absolute, as written), when,
/// and the subagent that made it (none: the lead).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    pub path: String,
    pub at: u64,
    pub child: Option<String>,
}

/// What git says since the base.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GitFacts {
    /// `diff-index --numstat` of the worktree against the base, line endings flagged.
    pub stats: Vec<NumStat>,
    /// Commits since the base.
    pub commits: Option<u32>,
    /// Untracked files (relative, `/`), with their size.
    pub untracked: Vec<(String, Option<u64>)>,
    /// Files the status lists as changed in the worktree now (relative, `/`): uncommitted.
    pub dirty: HashSet<String>,
    pub conflicted: u32,
    pub op: Option<RepoOp>,
}

/// Where the window starts, and on what.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WindowIn {
    /// The last Approve (time, `HEAD` then).
    pub checkpoint: Option<(u64, Option<String>)>,
    pub spawn_head: Option<String>,
    pub worktree_origin: Option<String>,
    /// The window's first record's time (the conversation's start, without a checkpoint).
    pub first_at: Option<u64>,
}

/// Everything the review is made of (see the module docs).
#[derive(Debug, Clone, Default)]
pub struct Inputs {
    pub session_id: SessionId,
    pub state: Option<ReviewState>,
    pub now: u64,
    pub window: WindowIn,
    /// The window's prompts, in order; `Err`: why there are none to read.
    pub prompts: Option<Result<Vec<String>, Missing>>,
    /// The session works in its own copy (`claude --worktree`, Kaava's isolated session).
    pub own_copy: bool,
    pub branch: Option<String>,
    /// The worktree's root (absolute), when the folder is in a repository.
    pub root: Option<String>,
    /// The window's edit calls, lead and subagents.
    pub edits: Vec<Edit>,
    /// The radar's touch index for the session (files still dirty, and who else edited them).
    pub touched: Vec<TouchedFile>,
    /// `Err`: why git says nothing.
    pub git: Option<Result<GitFacts, ChangesUnknown>>,
    /// The worktree's latest build and test run (the Spy's checks), any session's.
    pub checks: Vec<Check>,
    /// Async subagents launched and never reported back (the brief's), interrupted tool calls,
    /// subagents whose end said failed.
    pub lost: u32,
    pub interrupted: u32,
    pub failed_children: u32,
    /// The shared stash's size at the window's start, and now (`None`: not known).
    pub stash: Option<(u64, u64)>,
}

/// A path as a key: `/`-separated, lower case, no `./`.
fn key(p: &str) -> String {
    p.replace('\\', "/").trim_start_matches("./").to_lowercase()
}

/// `abs` relative to `root` (`/`-separated, its spelling kept), if it is inside it.
pub fn relative(abs: &str, root: &str) -> Option<String> {
    let (a, r) = (abs.replace('/', "\\"), root.replace('/', "\\").trim_end_matches('\\').to_owned());
    let rest = a.get(r.len()..).filter(|_| a.len() > r.len() && a[..r.len()].eq_ignore_ascii_case(&r))?;
    rest.strip_prefix('\\').map(|s| s.replace('\\', "/"))
}

/// The base and its kind (RV4).
pub fn base(w: &WindowIn) -> (Option<String>, Option<BaseKind>) {
    match (&w.checkpoint, &w.spawn_head, &w.worktree_origin) {
        (Some((_, Some(h))), _, _) => (Some(h.clone()), Some(BaseKind::Checkpoint)),
        (_, Some(h), _) => (Some(h.clone()), Some(BaseKind::Spawn)),
        (_, _, Some(h)) => (Some(h.clone()), Some(BaseKind::WorktreeOrigin)),
        _ => (None, None),
    }
}

fn asked(prompts: &Option<Result<Vec<String>, Missing>>) -> Asked {
    match prompts {
        None => Asked { missing: Some(Missing::NotLinked), ..Asked::default() },
        Some(Err(m)) => Asked { missing: Some(*m), ..Asked::default() },
        Some(Ok(p)) => Asked {
            first: p.first().map(|s| cap(s, PROMPT_CAP)),
            last: (p.len() > 1).then(|| cap(p.last().unwrap(), PROMPT_CAP)),
            more: u32::try_from(p.len().saturating_sub(2)).unwrap_or(u32::MAX),
            missing: None,
        },
    }
}

/// Assembles the review (see the module docs).
pub fn assemble(i: &Inputs) -> Review {
    let window_from = i.window.checkpoint.as_ref().map(|(at, _)| *at).or(i.window.first_at);
    let (base, base_kind) = base(&i.window);
    let window = ReviewWindow { from_at: window_from, to_at: i.now, base, base_kind };
    // This session's files: its edit calls in the window, and the radar's (still dirty) ones.
    let mut mine: HashMap<String, (u64, Option<String>)> = HashMap::new();
    let mut outside: Vec<String> = Vec::new();
    let in_window = |at: u64| window_from.is_none_or(|f| at >= f);
    for e in i.edits.iter().filter(|e| in_window(e.at)) {
        match i.root.as_deref().and_then(|r| relative(&e.path, r)) {
            Some(rel) => {
                let entry = mine.entry(key(&rel)).or_insert((e.at, e.child.clone()));
                if e.at >= entry.0 {
                    *entry = (e.at, e.child.clone());
                }
            }
            None if !outside.contains(&e.path) => outside.push(e.path.clone()),
            None => {}
        }
    }
    let mut also_by: HashMap<String, (Vec<SessionId>, Vec<SessionId>)> = HashMap::new();
    for t in i.touched.iter().filter(|t| in_window(t.at)) {
        let Some(rel) = i.root.as_deref().and_then(|r| relative(&t.path, r)) else { continue };
        let k = key(&rel);
        mine.entry(k.clone()).or_insert((t.at, None));
        also_by.insert(k, (t.also_by.clone(), t.also_elsewhere.clone()));
    }
    let place = if i.own_copy { Place::OwnCopy } else { Place::Shared };
    let mut changes = Changes { place, branch: i.branch.clone(), ..Changes::default() };
    // At most FILES_MAX held in all; past it, counted in `more`.
    let mut held = 0usize;
    fn push<T>(list: &mut Vec<T>, f: T, more: &mut u32, held: &mut usize) {
        if *held < FILES_MAX {
            list.push(f);
            *held += 1;
        } else {
            *more += 1;
        }
    }
    match &i.git {
        None => changes.unknown = Some(ChangesUnknown::NoRepository),
        Some(Err(u)) => changes.unknown = Some(*u),
        Some(Ok(g)) => {
            changes.commits = g.commits;
            for s in &g.stats {
                let k = key(&s.path);
                let own = mine.get(&k).or_else(|| s.old_path.as_deref().and_then(|o| mine.get(&key(o))));
                let (by, elsewhere) = also_by.get(&k).cloned().unwrap_or_default();
                let f = FileStat {
                    path: s.path.clone(),
                    old_path: s.old_path.clone(),
                    added: s.added,
                    removed: s.removed,
                    binary: s.binary(),
                    eol_only: s.eol_only,
                    also_by: by,
                    also_elsewhere: elsewhere,
                    new: false,
                    child: own.and_then(|(_, c)| c.clone()),
                };
                let list = if i.own_copy || own.is_some() { &mut changes.edited } else { &mut changes.also };
                push(list, f, &mut changes.more, &mut held);
            }
            // An untracked file is this session's when its edit calls named it (a new file), or in
            // its own copy; else it is listed as untracked, with its size, never claimed.
            for (path, bytes) in &g.untracked {
                match (mine.get(&key(path)), i.own_copy) {
                    (Some((_, child)), _) => {
                        let (also_by, also_elsewhere) = also_by.get(&key(path)).cloned().unwrap_or_default();
                        push(&mut changes.edited, FileStat { path: path.clone(), new: true, child: child.clone(), also_by, also_elsewhere, ..FileStat::default() }, &mut changes.more, &mut held);
                    }
                    (None, true) => push(&mut changes.edited, FileStat { path: path.clone(), new: true, ..FileStat::default() }, &mut changes.more, &mut held),
                    (None, false) => push(&mut changes.untracked, Untracked { path: path.clone(), bytes: *bytes }, &mut changes.more, &mut held),
                }
            }
        }
    }
    let checks = checks(i, window_from);
    let risks = risks(i, &changes, &checks, &outside);
    Review { window, asked: asked(&i.prompts), changes, checks, risks, state: i.state.unwrap_or(ReviewState::Done) }
}

/// The worktree's latest runs made by this session in the window, each with the edit calls after
/// it. A run of another session, or from before the window, is not this review's.
fn checks(i: &Inputs, from: Option<u64>) -> Vec<ReviewCheck> {
    i.checks
        .iter()
        .filter(|c| c.session_id == i.session_id && from.is_none_or(|f| c.at >= f))
        .map(|c| ReviewCheck { check: c.clone(), edits_after: u32::try_from(i.edits.iter().filter(|e| e.at > c.at).count()).unwrap_or(u32::MAX) })
        .collect()
}

fn is_test(c: &Check) -> bool {
    let r = c.runner.to_lowercase();
    ["test", "vitest", "jest", "pytest", "mocha"].iter().any(|t| r.contains(t))
}

fn risks(i: &Inputs, ch: &Changes, checks: &[ReviewCheck], outside: &[String]) -> Vec<Risk> {
    let mut out = Vec::new();
    let mut risk = |kind, text: String, evidence: &str, files: Vec<String>, sessions: Vec<SessionId>| out.push(Risk { kind, text, evidence: evidence.to_owned(), files, sessions });
    let plural = |n: usize, one: &str, many: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {many}") };
    if let Some(Ok(g)) = &i.git {
        if g.conflicted > 0 {
            risk(RiskKind::Conflict, format!("Merge conflict in {}", plural(g.conflicted as usize, "file", "files")), "the repository's status lists unmerged paths", vec![], vec![]);
        } else if let Some(op) = g.op {
            let what = match op {
                RepoOp::Merge => "A merge",
                RepoOp::Rebase => "A rebase",
                RepoOp::CherryPick => "A cherry-pick",
                RepoOp::Revert => "A revert",
                RepoOp::Am => "Applying patches (git am)",
                RepoOp::Unknown => "A git operation",
            };
            risk(RiskKind::Operation, format!("{what} is in progress"), "the git folder's state files", vec![], vec![]);
        }
    }
    if i.lost > 0 {
        risk(RiskKind::BackgroundLost, format!("{} lost when the session ended", plural(i.lost as usize, "subagent", "subagents")), "launched in the background, and no end reported in the transcript", vec![], vec![]);
    }
    if i.interrupted > 0 {
        risk(RiskKind::ToolInterrupted, format!("{} interrupted: outcome unknown", plural(i.interrupted as usize, "tool call", "tool calls")), "a call with no result, or marked interrupted, in the transcript", vec![], vec![]);
    }
    if i.failed_children > 0 {
        risk(RiskKind::ChildFailed, format!("{} failed", plural(i.failed_children as usize, "subagent", "subagents")), "its end, as the lead was told", vec![], vec![]);
    }
    let all = || ch.edited.iter().chain(ch.also.iter());
    let shared: Vec<&FileStat> = ch.edited.iter().filter(|f| !f.also_by.is_empty()).collect();
    if !shared.is_empty() {
        let mut who: Vec<SessionId> = shared.iter().flat_map(|f| f.also_by.iter().copied()).collect();
        who.sort_unstable();
        who.dedup();
        let text = if shared.len() == 1 { format!("{} also edited by another session in this folder", shared[0].path) } else { format!("{} files also edited by another session in this folder", shared.len()) };
        risk(RiskKind::AlsoEdited, text, "seen in both sessions' edit calls; Kaava can't tell whether the edits conflict", shared.iter().map(|f| f.path.clone()).collect(), who);
    }
    let elsewhere: Vec<&FileStat> = ch.edited.iter().filter(|f| !f.also_elsewhere.is_empty()).collect();
    if !elsewhere.is_empty() {
        let mut who: Vec<SessionId> = elsewhere.iter().flat_map(|f| f.also_elsewhere.iter().copied()).collect();
        who.sort_unstable();
        who.dedup();
        risk(RiskKind::AlsoElsewhere, format!("{} also changed in another copy: merging both may conflict", plural(elsewhere.len(), "file", "files")), "the same path in another worktree's edit calls", elsewhere.iter().map(|f| f.path.clone()).collect(), who);
    }
    if i.own_copy && !outside.is_empty() {
        risk(RiskKind::EditedShared, format!("edited outside its own copy: {}", outside[0]), "an edit call whose file is outside its worktree", outside.to_vec(), vec![]);
    }
    let edited_any = !ch.edited.is_empty() || i.edits.iter().any(|e| i.window.checkpoint.as_ref().is_none_or(|(at, _)| e.at >= *at));
    let tests = checks.iter().filter(|c| is_test(&c.check)).max_by_key(|c| c.check.at);
    for c in checks.iter().filter(|c| c.check.state == CheckState::Failed) {
        let n = c.check.failed.map(|n| format!(" ({n} failed)")).unwrap_or_default();
        risk(RiskKind::ChecksFailed, format!("{} failed{n}", c.check.command), "the run's own summary, as the terminal showed it", vec![], vec![]);
    }
    if edited_any {
        match tests {
            None => risk(RiskKind::NoChecksAfterEdit, "No tests seen after the last edit".into(), "no test run of this session in the window", vec![], vec![]),
            Some(t) if t.edits_after > 0 => risk(RiskKind::NoChecksAfterEdit, format!("No tests seen after the last edit ({} after the run)", plural(t.edits_after as usize, "edit", "edits")), "edit calls later than the last test run", vec![], vec![]),
            Some(_) => {}
        }
    }
    let eol: Vec<String> = all().filter(|f| f.eol_only).map(|f| f.path.clone()).collect();
    if !eol.is_empty() {
        risk(RiskKind::EolOnly, format!("{} changed only in line endings", plural(eol.len(), "file", "files")), "no line changes under --ignore-cr-at-eol; flagged, never fixed", eol, vec![]);
    }
    if let Some((before, now)) = i.stash
        && before != now
    {
        risk(RiskKind::StashChanged, format!("the shared stash changed during this session ({before} → {now})"), "the common git folder's stash reflog, counted at the window's start and now", vec![], vec![]);
    }
    if let (Some(Ok(g)), false) = (&i.git, i.own_copy) {
        let dirty: Vec<String> = ch.edited.iter().filter(|f| f.new || g.dirty.contains(&key(&f.path))).map(|f| f.path.clone()).collect();
        if !dirty.is_empty() {
            risk(RiskKind::Uncommitted, format!("{} of its files {} uncommitted in the shared copy", dirty.len(), if dirty.len() == 1 { "is" } else { "are" }), "the repository's status, now", dirty, vec![]);
        }
    }
    out
}
