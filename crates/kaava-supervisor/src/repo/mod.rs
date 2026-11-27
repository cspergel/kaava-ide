//! Where each watched folder's repository stands, for the status bar (the Spy and status bar plan,
//! Task 10; repo safety §7, step by step), read-only:
//! - [`fs_watch`]: recursive change notices, each event's path filtered before it wakes anything;
//! - this module: the filters (which paths matter, and as what), the folders a worktree's watches
//!   cover ([`tree`]: none of those dropped whole), the state files read without a spawn (a
//!   merge, a rebase…), and `status --porcelain=v2 --branch` parsed into counts;
//! - [`watch`]: the hub: one watch per worktree, shared by every tab and client, debounced, at most
//!   one status in flight per worktree and two in all, and a safety poll that spawns nothing while
//!   no file time changed.
//!
//! Every git call goes through `git.rs` (`--no-optional-locks`, no housekeeping, no prompt). Kaava
//! never fetches: "behind" is as of the last fetch someone else ran (`FETCH_HEAD`'s time).

pub mod fs_watch;
// The folder checks before an isolated session (N13), any adapter's.
pub mod isolate_preflight;
pub mod watch;

use std::{
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use kaava_ipc::{Dirty, RepoOp};

/// A change in the worktree's own files (anything not dropped).
pub const WORKTREE: u32 = 1;
/// `HEAD` moved (a commit, a checkout, a reset).
pub const HEAD: u32 = 1 << 1;
/// The index was written (an add, a commit).
pub const INDEX: u32 = 1 << 2;
/// A ref, `packed-refs` or the config (an upstream set) changed.
pub const REFS: u32 = 1 << 3;
/// A merge, rebase, cherry-pick or revert began or ended: the state files.
pub const STATE: u32 = 1 << 4;
/// Someone fetched.
pub const FETCH: u32 = 1 << 5;

/// Folders whose events never matter at any depth: build and install output, which no one tracks.
/// (`dist`, `build` and the like are dropped only where the repository says it ignores them, at
/// its top level: a tracked `build\` folder is common.)
pub const HEAVY: [&str; 5] = ["node_modules", "target", ".next", ".venv", "__pycache__"];

/// The bits for a path inside a git folder (relative to it, `\`-separated): its own pseudo refs,
/// index and state files, its refs and config; `None` for everything else (`objects\`, `logs\`,
/// `hooks\`, `lfs\`, lock files, `COMMIT_EDITMSG`…). `own` also takes `worktrees\<id>\…`
/// for the linked worktree `id`; `shared` takes the refs, `packed-refs` and the config.
fn git_path(rel: &str, own: bool, shared: bool) -> u32 {
    let first = rel.split('\\').next().unwrap_or("");
    let (own_bits, shared_bits) = match first {
        "HEAD" => (HEAD, 0),
        "index" => (INDEX, 0),
        "MERGE_HEAD" | "CHERRY_PICK_HEAD" | "REVERT_HEAD" | "rebase-merge" | "rebase-apply" => (STATE, 0),
        "FETCH_HEAD" => (FETCH, FETCH),
        "refs" | "packed-refs" | "config" => (0, REFS),
        _ => (0, 0),
    };
    (if own { own_bits } else { 0 }) | (if shared { shared_bits } else { 0 })
}

/// A watch's filter, built once when the watch starts (see [`Filter::classify`]).
#[derive(Debug, Clone, Default)]
pub struct Filter {
    /// The worktree's own git folder, when it is inside the watched folder (`.git` in a main
    /// checkout), relative to it and `\`-separated.
    pub git_inside: Option<String>,
    /// For a watch on a common git folder (a linked worktree's, outside its worktree): the
    /// worktree's own folder inside it (`worktrees\<id>`), or "" when the common folder is its own.
    pub common_own: Option<String>,
    /// The worktree's top-level folders its repository ignores (`git check-ignore`), lower case.
    pub ignored_top: Vec<String>,
    /// This is a watch on a git folder, not on a worktree.
    pub git_only: bool,
    /// The repository's common git folder, when this watch sees it: its path relative to the
    /// watched folder (`\`-separated, "" for the folder itself) and as it is. Its `worktrees\`
    /// entries are told to the binders ([`Filter::worktrees_change`]; the binders plan, §2.3).
    pub worktrees: Option<(String, PathBuf)>,
}

/// Whether `rel` (relative to a common git folder) is one of the `worktrees\` entries the binders
/// read (the binders plan, §2.3): the folder itself, a worktree's own folder (made or removed), or
/// its `HEAD`, `locked` or `gitdir`.
pub fn worktrees_entry(rel: &str) -> bool {
    let mut p = rel.split('\\');
    if !p.next().is_some_and(|f| f.eq_ignore_ascii_case("worktrees")) {
        return false;
    }
    match (p.next(), p.next(), p.next()) {
        (None, ..) | (Some(_), None, _) => true,
        (Some(_), Some(f), None) => ["HEAD", "locked", "gitdir"].iter().any(|n| f.eq_ignore_ascii_case(n)),
        _ => false,
    }
}

impl Filter {
    /// The common git folder whose worktrees an event at `rel` (relative to the watched folder)
    /// changed, if it is one of [`worktrees_entry`]'s. Its bits ([`Filter::classify`]) are not
    /// changed by it: such an event alone runs no status.
    pub fn worktrees_change(&self, rel: &str) -> Option<&Path> {
        let (at, common) = self.worktrees.as_ref()?;
        let inner = if at.is_empty() {
            rel
        } else {
            let head = rel.get(..at.len()).filter(|h| h.eq_ignore_ascii_case(at))?;
            rel[head.len()..].strip_prefix('\\')?
        };
        worktrees_entry(inner).then_some(common.as_path())
    }

    /// The bits of an event at `rel` (relative to the watched folder, `\`-separated), or 0 to drop
    /// it.
    pub fn classify(&self, rel: &str) -> u32 {
        if self.git_only {
            let own = self.common_own.as_deref().unwrap_or("");
            if own.is_empty() {
                return git_path(rel, true, true);
            }
            return match rel.strip_prefix(own).and_then(|r| r.strip_prefix('\\')) {
                Some(inner) => git_path(inner, true, false),
                // Another linked worktree's folder, or the main checkout's own pseudo refs.
                None if rel.starts_with("worktrees\\") || rel == "worktrees" => 0,
                None => git_path(rel, false, true),
            };
        }
        if let Some(inner) = self.git_inside.as_deref().and_then(|g| rel.strip_prefix(g)) {
            if inner.is_empty() {
                return 0; // the git folder itself (its time)
            }
            if let Some(inner) = inner.strip_prefix('\\') {
                return git_path(inner, true, true);
            }
        }
        let mut parts = rel.split('\\');
        let first = parts.next().unwrap_or("");
        if first.eq_ignore_ascii_case(".git") {
            return 0; // a linked worktree's `.git` file, or a git folder kept elsewhere
        }
        if rel.split('\\').any(|c| HEAVY.iter().any(|h| c.eq_ignore_ascii_case(h))) {
            return 0;
        }
        if self.ignored_top.iter().any(|t| first.eq_ignore_ascii_case(t)) {
            return 0;
        }
        // Claude Code's worktrees inside the repository are worktrees of their own (watched as
        // such): their files never change this one's status (`?? .claude/` at most, its folder).
        if first.eq_ignore_ascii_case(".claude") && parts.next().is_some_and(|p| p.eq_ignore_ascii_case("worktrees")) && parts.next().is_some() {
            return 0;
        }
        WORKTREE
    }
}

/// The most folders at one level a worktree is watched folder by folder (see [`tree`]); past it,
/// one recursive watch of the whole root.
pub const TREE_MAX: usize = 64;

/// The watches that cover a worktree's root (`filter` not `git_only`) so that nothing under a
/// folder the filter drops whole is queued at all: a build writing thousands of files into
/// `target\` or `node_modules\`, or Claude Code's worktrees inside a main checkout (each watched as
/// a worktree of its own), then never reach the watcher. Each is `(path relative to the root,
/// recursive)`:
/// - the root's own entries (its files, and its folders' names), not recursive;
/// - each top-level folder whose events can matter, recursive (the git folder, `.git`, included);
/// - `.claude`'s own entries, and each of its folders but `worktrees`, recursive.
///
/// The ones not recursive hold the folders the others watch: a change in them may mean one came
/// or went (the hub then lists again). `list(rel)` names the folders in `rel` ("" for the root), or
/// `None` if it cannot. `None`: one recursive watch of the root instead (a listing failed, more
/// than [`TREE_MAX`] folders, or a git folder inside the root other than `.git`).
pub fn tree(filter: &Filter, list: impl Fn(&str) -> Option<Vec<String>>) -> Option<Vec<(String, bool)>> {
    let git = filter.git_inside.as_deref();
    if filter.git_only || git.is_some_and(|g| !g.eq_ignore_ascii_case(".git")) {
        return None;
    }
    let mut out = vec![(String::new(), false)];
    let top = list("").filter(|t| t.len() <= TREE_MAX)?;
    for d in top {
        if git.is_some_and(|g| d.eq_ignore_ascii_case(g)) {
            out.push((d, true));
        } else if d.eq_ignore_ascii_case(".claude") {
            for s in list(&d).filter(|s| s.len() <= TREE_MAX)? {
                let rel = format!("{d}\\{s}");
                if filter.classify(&format!("{rel}\\x")) != 0 {
                    out.push((rel, true));
                }
            }
            out.push((d, false));
        } else if filter.classify(&format!("{d}\\x")) != 0 {
            out.push((d, true));
        }
    }
    Some(out)
}

/// What `status --porcelain=v2 --branch` says.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Status {
    /// `# branch.oid`: absent before the first commit.
    pub oid: Option<String>,
    /// `# branch.head`: absent when detached.
    pub branch: Option<String>,
    pub upstream: Option<String>,
    pub ahead: Option<u32>,
    pub behind: Option<u32>,
    pub dirty: Dirty,
}

/// Parses `status --porcelain=v2 --branch` (not `-z`). `hide(path)`: an untracked path Kaava's
/// own status leaves out (Claude Code's worktrees, where the user said no to the ignore rule).
pub fn parse_status(out: &str, hide: impl Fn(&str) -> bool) -> Status {
    let mut s = Status::default();
    for line in out.lines() {
        if let Some(h) = line.strip_prefix("# ") {
            let (key, value) = h.split_once(' ').unwrap_or((h, ""));
            match key {
                "branch.oid" if value != "(initial)" => s.oid = Some(value.to_owned()),
                "branch.head" if value != "(detached)" => s.branch = Some(value.to_owned()),
                "branch.upstream" => s.upstream = Some(value.to_owned()),
                "branch.ab" => {
                    let mut it = value.split(' ');
                    s.ahead = it.next().and_then(|a| a.strip_prefix('+')).and_then(|a| a.parse().ok());
                    s.behind = it.next().and_then(|b| b.strip_prefix('-')).and_then(|b| b.parse().ok());
                }
                _ => {}
            }
            continue;
        }
        let mut f = line.splitn(3, ' ');
        let kind = f.next().unwrap_or("");
        match kind {
            "1" | "2" => {
                let xy = f.next().unwrap_or("..").as_bytes();
                s.dirty.changed += 1;
                if xy.first().is_some_and(|&x| x != b'.') {
                    s.dirty.staged += 1;
                }
                if xy.get(1).is_some_and(|&y| y != b'.') {
                    s.dirty.modified += 1;
                }
            }
            "u" => {
                s.dirty.changed += 1;
                s.dirty.conflicted += 1;
            }
            "?" => {
                let path = line.get(2..).unwrap_or("").trim_matches('"');
                if !hide(path) {
                    s.dirty.changed += 1;
                    s.dirty.untracked += 1;
                }
            }
            _ => {}
        }
    }
    s
}

/// The operation in progress in a worktree whose own git folder is `git_dir`, from its state files
/// alone (no spawn). A rebase first: one stops on a cherry-pick of its own.
pub fn op(git_dir: &Path) -> Option<RepoOp> {
    let has = |n: &str| git_dir.join(n).symlink_metadata().is_ok();
    if has("rebase-merge") {
        return Some(RepoOp::Rebase);
    }
    if has("rebase-apply") {
        return Some(if has("rebase-apply\\applying") { RepoOp::Am } else { RepoOp::Rebase });
    }
    [("MERGE_HEAD", RepoOp::Merge), ("CHERRY_PICK_HEAD", RepoOp::CherryPick), ("REVERT_HEAD", RepoOp::Revert)].into_iter().find(|(n, _)| has(n)).map(|(_, o)| o)
}

/// A file's write time.
pub fn mtime(p: &Path) -> Option<SystemTime> {
    p.metadata().and_then(|m| m.modified()).ok()
}

/// Unix ms.
pub fn unix_ms(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// The last fetch's time: `FETCH_HEAD` in the worktree's own git folder or the common one (a fetch
/// anywhere updates the remote refs every worktree compares with), the later.
pub fn fetched_at(git_dir: &Path, common: &Path) -> Option<u64> {
    [mtime(&git_dir.join("FETCH_HEAD")), mtime(&common.join("FETCH_HEAD"))].into_iter().flatten().max().map(unix_ms)
}

/// Where a folder's repository is (`git rev-parse --path-format=absolute --show-toplevel --git-dir
/// --git-common-dir`, its three lines, `/`-separated as git prints them).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub root: PathBuf,
    pub git_dir: PathBuf,
    pub common: PathBuf,
}

impl Place {
    pub fn parse(out: &str) -> Option<Self> {
        let mut l = out.lines().map(|l| PathBuf::from(l.trim().replace('/', "\\"))).filter(|p| !p.as_os_str().is_empty());
        let (root, git_dir, common) = (l.next()?, l.next()?, l.next()?);
        Some(Self { root, git_dir, common })
    }

    /// The worktree's own git folder relative to `base`, `\`-separated ("" if it is `base`), if it
    /// is inside it.
    pub fn git_dir_in(&self, base: &Path) -> Option<String> {
        rel_in(&self.git_dir, base)
    }

    /// The common git folder relative to `base`, as [`Self::git_dir_in`] tells the worktree's own.
    pub fn common_in(&self, base: &Path) -> Option<String> {
        rel_in(&self.common, base)
    }
}

/// `p` relative to `base`, `\`-separated ("" if it is `base`), if it is inside it: its own
/// spelling (case as given), `None` where lower case changed a length.
fn rel_in(p: &Path, base: &Path) -> Option<String> {
    let (g, b) = (fold(p), fold(base));
    if g == b {
        return Some(String::new());
    }
    let rest = g.strip_prefix(&b)?.strip_prefix('\\')?;
    // Its own spelling (case as git printed it); `None` where lower case changed a length.
    let own = p.to_string_lossy().replace('/', "\\");
    own.get(own.len().checked_sub(rest.len())?..).map(str::to_owned)
}

/// Where a folder's repository is, found from the files alone (no spawn): for Approve, which runs
/// no git (the review cards plan, RV6), and the review's stash count.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitFiles {
    /// The worktree's root (the folder holding `.git`).
    pub root: PathBuf,
    /// Its own git folder (`.git`, or a linked worktree's `.git\worktrees\<id>`).
    pub git_dir: PathBuf,
    /// The common git folder (the same as `git_dir` in a main checkout).
    pub common: PathBuf,
}

impl GitFiles {
    /// The repository `folder` is in: the nearest `.git` folder, or `.git` file (`gitdir: <path>`,
    /// a linked worktree's) at or above it, and the common folder its `commondir` names. `None`
    /// outside a repository, or for a `.git` file that names no folder.
    pub fn find(folder: &Path) -> Option<Self> {
        for dir in folder.ancestors() {
            let dot = dir.join(".git");
            let Ok(meta) = dot.symlink_metadata() else { continue };
            let git_dir = if meta.is_dir() {
                dot
            } else {
                let text = std::fs::read_to_string(&dot).ok()?;
                let to = text.lines().find_map(|l| l.strip_prefix("gitdir:"))?.trim();
                dir.join(to.replace('/', "\\"))
            };
            if !git_dir.is_dir() {
                return None;
            }
            let common = match std::fs::read_to_string(git_dir.join("commondir")) {
                Ok(c) => lexical(&git_dir.join(c.trim().replace('/', "\\"))),
                Err(_) => git_dir.clone(),
            };
            return Some(Self { root: dir.to_path_buf(), git_dir, common });
        }
        None
    }

    /// The branch checked out, from `HEAD` (none when detached).
    pub fn branch(&self) -> Option<String> {
        let head = std::fs::read_to_string(self.git_dir.join("HEAD")).ok()?;
        head.trim().strip_prefix("ref:").map(str::trim).and_then(|r| r.strip_prefix("refs/heads/")).map(str::to_owned)
    }

    /// The commit checked out, a full object id, from `HEAD` and the refs it names (loose, then
    /// `packed-refs`). `None` before the first commit, or for anything that is not an object id.
    pub fn head(&self) -> Option<String> {
        let oid = |s: &str| {
            let s = s.trim();
            ((s.len() == 40 || s.len() == 64) && s.bytes().all(|b| b.is_ascii_hexdigit())).then(|| s.to_ascii_lowercase())
        };
        let head = std::fs::read_to_string(self.git_dir.join("HEAD")).ok()?;
        let Some(name) = head.trim().strip_prefix("ref:").map(str::trim) else { return oid(&head) };
        if name.split('/').any(|p| p.is_empty() || p == "..") {
            return None;
        }
        for dir in [&self.git_dir, &self.common] {
            if let Ok(s) = std::fs::read_to_string(dir.join(name.replace('/', "\\"))) {
                return oid(&s);
            }
        }
        let packed = std::fs::read_to_string(self.common.join("packed-refs")).ok()?;
        packed.lines().filter(|l| !l.starts_with('#') && !l.starts_with('^')).find_map(|l| l.split_once(' ').filter(|(_, r)| r.trim() == name).and_then(|(o, _)| oid(o)))
    }
}

/// `p` with its `.` and `..` resolved by the names alone (a `commondir` of `../..`).
fn lexical(p: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            c => out.push(c),
        }
    }
    out
}

/// A path as a key: `\`-separated, lower case, no trailing `\`.
pub fn fold(p: &Path) -> String {
    p.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn main_checkout() -> Filter {
        Filter { git_inside: Some(".git".into()), ignored_top: vec!["dist".into()], ..Default::default() }
    }

    /// The binders plan, §2.3: a worktree made, removed, locked or moved to another `HEAD` is told
    /// with its repository's common folder, from a main checkout's watch and from a common folder's;
    /// nothing else in `worktrees\` is, and the bits (so the statuses) are what they were.
    #[test]
    fn the_worktrees_entries_are_told_with_their_common_folder() {
        let common = PathBuf::from(r"C:\Work\App\.git");
        let main = Filter { worktrees: Some((".git".into(), common.clone())), ..main_checkout() };
        for yes in [".git\\worktrees", ".git\\worktrees\\wt1", ".git\\worktrees\\wt1\\HEAD", ".GIT\\worktrees\\wt1\\locked", ".git\\Worktrees\\wt1\\gitdir"] {
            assert_eq!(main.worktrees_change(yes), Some(common.as_path()), "{yes}");
            assert_eq!(main.classify(yes), main_checkout().classify(yes), "{yes}: its bits changed");
        }
        for no in [".git\\worktrees\\wt1\\index", ".git\\worktrees\\wt1\\logs\\HEAD", ".git\\HEAD", ".git\\refs\\heads\\x", "src\\worktrees\\x\\HEAD", "worktrees\\wt1\\HEAD", ".gitx\\worktrees\\a"] {
            assert_eq!(main.worktrees_change(no), None, "{no}");
        }
        assert_eq!(main_checkout().worktrees_change(".git\\worktrees\\wt1\\HEAD"), None, "no common folder in sight");
        let on_common = Filter { git_only: true, common_own: Some("worktrees\\wt1".into()), worktrees: Some((String::new(), common.clone())), ..Default::default() };
        assert_eq!(on_common.worktrees_change("worktrees\\wt2\\HEAD"), Some(common.as_path()), "another worktree's");
        assert_eq!(on_common.worktrees_change("worktrees\\wt1\\locked"), Some(common.as_path()), "its own");
        assert_eq!(on_common.worktrees_change("refs\\heads\\x"), None);
        assert_eq!(on_common.classify("worktrees\\wt2\\HEAD"), 0, "still no status for another worktree's");
        let p = Place::parse("C:/work/App\nC:/work/App/.git\nC:/work/App/.git\n").unwrap();
        assert_eq!(p.common_in(Path::new(r"C:\work\app")).as_deref(), Some(".git"));
        assert_eq!(p.common_in(Path::new(r"C:\work\App\.git")).as_deref(), Some(""));
        assert_eq!(p.common_in(Path::new(r"C:\elsewhere")), None);
    }

    #[test]
    fn a_main_checkout_keeps_its_files_and_its_git_folders_state() {
        let f = main_checkout();
        assert_eq!(f.classify("src\\main.rs"), WORKTREE);
        assert_eq!(f.classify("README.md"), WORKTREE);
        assert_eq!(f.classify(".git\\HEAD"), HEAD);
        assert_eq!(f.classify(".git\\index"), INDEX);
        assert_eq!(f.classify(".git\\MERGE_HEAD"), STATE);
        assert_eq!(f.classify(".git\\CHERRY_PICK_HEAD"), STATE);
        assert_eq!(f.classify(".git\\REVERT_HEAD"), STATE);
        assert_eq!(f.classify(".git\\rebase-merge"), STATE);
        assert_eq!(f.classify(".git\\rebase-apply\\next"), STATE);
        assert_eq!(f.classify(".git\\refs\\heads\\main"), REFS);
        assert_eq!(f.classify(".git\\packed-refs"), REFS);
        assert_eq!(f.classify(".git\\config"), REFS);
        assert_eq!(f.classify(".git\\FETCH_HEAD"), FETCH);
    }

    /// Everything else in `.git\` is dropped: objects, logs, locks, hooks, LFS, other worktrees'.
    #[test]
    fn the_rest_of_the_git_folder_is_dropped() {
        let f = main_checkout();
        for p in [".git", ".git\\objects\\ab\\cdef", ".git\\objects\\pack\\x.pack", ".git\\logs\\HEAD", ".git\\index.lock", ".git\\HEAD.lock", ".git\\COMMIT_EDITMSG", ".git\\ORIG_HEAD", ".git\\hooks\\pre-commit", ".git\\lfs\\tmp\\x", ".git\\worktrees\\wt1\\HEAD", ".git\\worktrees\\wt1\\index"] {
            assert_eq!(f.classify(p), 0, "{p}");
        }
    }

    /// Build and install output at any depth, the top-level folders the repository ignores, and
    /// Claude Code's worktrees inside it are dropped; a tracked `build\` that is not ignored is not.
    #[test]
    fn heavy_and_ignored_folders_are_dropped() {
        let f = main_checkout();
        for p in ["target\\debug\\x.rlib", "node_modules\\.pnpm\\x", "apps\\desktop\\node_modules\\x", "crates\\a\\target\\x", "Target\\x", "dist\\index.js", "DIST\\a", "py\\__pycache__\\m.pyc", ".claude\\worktrees\\kaava-s01\\src\\a.rs"] {
            assert_eq!(f.classify(p), 0, "{p}");
        }
        for p in ["build\\x.rs", "src\\dist.rs", "distribution\\a", ".claude", ".claude\\worktrees", ".claude\\settings.json", "targets\\a"] {
            assert_eq!(f.classify(p), WORKTREE, "{p}");
        }
    }

    /// A linked worktree: its root watch keeps its files and drops its `.git` file; its common
    /// folder's watch keeps its own `worktrees\<id>\` state and the shared refs, nothing else.
    #[test]
    fn a_linked_worktree_reads_its_own_folder_in_the_common_one() {
        let root = Filter::default();
        assert_eq!(root.classify("src\\a.rs"), WORKTREE);
        assert_eq!(root.classify(".git"), 0);
        let common = Filter { git_only: true, common_own: Some("worktrees\\wt1".into()), ..Default::default() };
        assert_eq!(common.classify("worktrees\\wt1\\HEAD"), HEAD);
        assert_eq!(common.classify("worktrees\\wt1\\index"), INDEX);
        assert_eq!(common.classify("worktrees\\wt1\\MERGE_HEAD"), STATE);
        assert_eq!(common.classify("worktrees\\wt1\\FETCH_HEAD"), FETCH);
        assert_eq!(common.classify("worktrees\\wt1\\refs\\x"), 0, "a worktree's own folder holds no shared refs");
        assert_eq!(common.classify("worktrees\\wt10\\HEAD"), 0, "another worktree's");
        assert_eq!(common.classify("worktrees\\wt2\\index"), 0);
        assert_eq!(common.classify("HEAD"), 0, "the main checkout's");
        assert_eq!(common.classify("index"), 0);
        assert_eq!(common.classify("MERGE_HEAD"), 0);
        assert_eq!(common.classify("refs\\heads\\main"), REFS);
        assert_eq!(common.classify("packed-refs"), REFS);
        assert_eq!(common.classify("FETCH_HEAD"), FETCH);
        assert_eq!(common.classify("objects\\ab\\cd"), 0);
    }

    /// A main checkout's tree: its root's own entries, `.git` and `src` whole, `.claude` without
    /// its worktrees, and nothing for `target`, `node_modules` or an ignored `dist`.
    #[test]
    fn a_worktrees_tree_leaves_dropped_folders_unwatched() {
        let f = main_checkout();
        let list = |rel: &str| -> Option<Vec<String>> {
            let names: &[&str] = match rel {
                "" => &[".git", ".claude", "src", "target", "node_modules", "dist", "build"],
                ".claude" => &["worktrees", "commands"],
                _ => return None,
            };
            Some(names.iter().map(|s| s.to_string()).collect())
        };
        let t = tree(&f, list).unwrap();
        let want: Vec<(String, bool)> =
            [("", false), (".git", true), (".claude\\commands", true), (".claude", false), ("src", true), ("build", true)].iter().map(|(p, r)| (p.to_string(), *r)).collect();
        assert_eq!(t, want);
        // A linked worktree's root: its `.git` is a file (not listed); a `.git` folder there is no
        // git folder of its own and is dropped.
        let linked = Filter::default();
        assert_eq!(tree(&linked, |rel| (rel.is_empty()).then(|| vec![".git".into(), "src".into()])).unwrap(), vec![(String::new(), false), ("src".into(), true)]);
        // One recursive watch: a git folder elsewhere inside, too many folders, a listing failed.
        assert!(tree(&Filter { git_inside: Some(".git\\worktrees\\a".into()), ..Default::default() }, list).is_none());
        assert!(tree(&linked, |_| Some((0..=TREE_MAX).map(|i| format!("d{i}")).collect())).is_none());
        assert!(tree(&linked, |_| None).is_none());
        assert!(tree(&Filter { git_only: true, ..Default::default() }, list).is_none());
    }

    #[test]
    fn a_status_is_counted() {
        let out = "# branch.oid 9e6ccc40afb8c4db6689d563e9679e47f21c10cf\n# branch.head main\n# branch.upstream origin/main\n# branch.ab +2 -1\n\
                   1 M. N... 100644 100644 100644 a b src/staged.rs\n1 .M N... 100644 100644 100644 a b src/edited.rs\n1 MM N... 100644 100644 100644 a b both.rs\n\
                   2 R. N... 100644 100644 100644 a b R100 new.rs\told.rs\nu UU N... 100644 100644 100644 100644 a b c conflict.rs\n? notes.txt\n? .claude/\n";
        let s = parse_status(out, |p| p == ".claude/");
        assert_eq!(s.oid.as_deref(), Some("9e6ccc40afb8c4db6689d563e9679e47f21c10cf"));
        assert_eq!(s.branch.as_deref(), Some("main"));
        assert_eq!(s.upstream.as_deref(), Some("origin/main"));
        assert_eq!((s.ahead, s.behind), (Some(2), Some(1)));
        assert_eq!(s.dirty, Dirty { changed: 6, staged: 3, modified: 2, untracked: 1, conflicted: 1 });
    }

    /// Detached, no commit yet, no upstream: each left out, never guessed.
    #[test]
    fn what_a_status_does_not_say_is_left_out() {
        let s = parse_status("# branch.oid (initial)\n# branch.head (detached)\n", |_| false);
        assert_eq!(s, Status::default());
        let s = parse_status("# branch.oid 9e6ccc40afb8c4db6689d563e9679e47f21c10cf\n# branch.head worktree-kaava-s01\n", |_| false);
        assert_eq!((s.branch.as_deref(), s.upstream, s.ahead, s.behind), (Some("worktree-kaava-s01"), None, None, None));
        // An upstream that is gone: no `branch.ab` line.
        let s = parse_status("# branch.head main\n# branch.upstream origin/gone\n", |_| false);
        assert_eq!((s.ahead, s.behind), (None, None));
        let s = parse_status("# branch.ab +0 -0\n", |_| false);
        assert_eq!((s.ahead, s.behind), (Some(0), Some(0)));
    }

    #[test]
    fn the_operation_comes_from_the_state_files() {
        let d = tempfile::tempdir().unwrap();
        let g = d.path();
        assert_eq!(op(g), None);
        std::fs::write(g.join("MERGE_HEAD"), "x").unwrap();
        assert_eq!(op(g), Some(RepoOp::Merge));
        std::fs::remove_file(g.join("MERGE_HEAD")).unwrap();
        std::fs::write(g.join("CHERRY_PICK_HEAD"), "x").unwrap();
        assert_eq!(op(g), Some(RepoOp::CherryPick));
        std::fs::create_dir(g.join("rebase-merge")).unwrap();
        assert_eq!(op(g), Some(RepoOp::Rebase), "a rebase's own cherry-pick is the rebase");
        std::fs::remove_dir(g.join("rebase-merge")).unwrap();
        std::fs::remove_file(g.join("CHERRY_PICK_HEAD")).unwrap();
        std::fs::write(g.join("REVERT_HEAD"), "x").unwrap();
        assert_eq!(op(g), Some(RepoOp::Revert));
        std::fs::remove_file(g.join("REVERT_HEAD")).unwrap();
        std::fs::create_dir(g.join("rebase-apply")).unwrap();
        assert_eq!(op(g), Some(RepoOp::Rebase));
        std::fs::write(g.join("rebase-apply").join("applying"), "").unwrap();
        assert_eq!(op(g), Some(RepoOp::Am));
    }

    #[test]
    fn a_place_is_three_lines() {
        let p = Place::parse("C:/work/App\nC:/work/App/.git/worktrees/wt1\nC:/work/App/.git\n").unwrap();
        assert_eq!(p.root, PathBuf::from(r"C:\work\App"));
        assert_eq!(p.git_dir_in(Path::new(r"C:\work\app\.git")).as_deref(), Some(r"worktrees\wt1"));
        assert_eq!(p.git_dir_in(Path::new(r"C:\work\App")).as_deref(), Some(r".git\worktrees\wt1"));
        assert_eq!(p.git_dir_in(Path::new(r"C:\work\App\.claude\worktrees\wt1")), None);
        assert_eq!(p.git_dir_in(Path::new(r"C:\work\App\.gi")), None, "a prefix that is no folder");
        assert!(Place::parse("C:/work/App\n").is_none());
    }
}
