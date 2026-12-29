//! The one module that runs git (Phase 1 plan, Task 12; the repo-safety research, rec. 3), and
//! only to read, but for two exceptions the user decided on:
//! - 2026-11-29: New project's `git init`, on the user's click, only in the new, empty folder Kaava
//!   just made ([`init_new_project`]; docs/plans/2026-11-29-new-project.md);
//! - 2026-12-26: a task given to another agent works in its own copy, a git worktree Kaava makes and
//!   takes away, and its changes go into the project's files on the user's click ([`TaskCall`], at the
//!   end; `task_copy.rs`, its only caller). Nothing there commits, merges, fetches, pushes, stashes
//!   or writes a config, nor touches the project's own index or its checked-out branch.
//!
//! A source test (`tests/parity_claude.rs`) fails on a git process started anywhere else, and
//! `tests/project_create_source.rs` on any other write. What follows is about the reads ([`Call`]).
//!
//! Every call:
//! - runs the real `git.exe`, found once from `git --exec-path`, never through a shell, with no
//!   console window;
//! - gets `--no-optional-locks` (and `GIT_OPTIONAL_LOCKS=0`), so `status` never takes `index.lock`
//!   or refreshes the index; `-c gc.auto=0` and `-c maintenance.auto=false`, so a read never starts
//!   housekeeping; `-c core.fsmonitor=false`, so no repo-configured hook runs (the research keeps the
//!   built-in daemon for status polling; a brief runs git a few times, so it is simply off);
//!   `GIT_TERMINAL_PROMPT=0` and a null stdin, so git never waits for an answer;
//! - is one of an allow-list ([`Call`]): `rev-parse HEAD`, `symbolic-ref`, `log`, `diff-index
//!   --stat` and `diff-index --numstat` (no external diff, no textconv), `rev-list --count`,
//!   `status --porcelain=v2`, `merge-base <id> HEAD` (a Chief of Staff lead's review), and for the repo watcher (`repo/`) `rev-parse` of where a folder's
//!   repository is and `check-ignore --stdin`. A revision
//!   it is given must be a full hex object id, so nothing reaches git as an option. Nothing that
//!   writes is in it: no `fetch`, `pull`, `gc`, `maintenance`, `stash` or `config` (a test holds
//!   every call's subcommand to [`SUBCOMMANDS`]).
//!
//! Never porcelain `git diff` against the worktree: when it finds files whose stat info is stale
//! but whose content is unchanged (after a checkout, a build, an editor's save), it rewrites
//! `.git/index` afterwards, `--no-optional-locks` and `GIT_OPTIONAL_LOCKS=0` notwithstanding
//! (git 2.51.1; the repo-safety harness's S1p, docs/plans/2026-11-26-repo-safety-harness.md).
//! Plumbing `diff-index` prints the same `--stat` and writes nothing.
//!
//! The review (the review cards plan, Task 4) adds `diff-index --numstat`, twice (once with
//! `--ignore-cr-at-eol`, for the "line endings only" chip: [`diff_numstat`]), `rev-list --count`
//! for the commits since a base, and the shared stash's reflog line count, read from the file
//! itself with no spawn ([`stash_count`]). The repo-safety harness's S1 runs each of them on stale
//! fixtures, and its static S1c fails on a [`Call`] that S1 does not run with the same flags.

use std::{
    ffi::OsString,
    io::Write,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        OnceLock,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

/// A read Kaava may make.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Call {
    /// `rev-parse --verify HEAD`: the commit checked out.
    Head,
    /// `symbolic-ref --short -q HEAD`: the branch checked out (none when detached).
    Branch,
    /// `log --format=%h %s -n <max> <base>..HEAD`: the commits since `base`.
    Log { base: String, max: u32 },
    /// `diff-index --stat <base>`: what changed since `base`, the worktree included.
    DiffStat { base: String },
    /// `diff-index --numstat -M -z [--ignore-cr-at-eol] <base> --`: per file, the lines added and
    /// removed since `base`, the worktree included, renames found. `ignore_cr`: a line that
    /// differs only by a CR at its end is no change (the "line endings only" chip, RV5).
    DiffNumstat { base: String, ignore_cr: bool },
    /// `rev-list --count <base>..HEAD`: how many commits since `base`.
    LogCount { base: String },
    /// `log --format=%H %ct %s -n <max> HEAD`: the recent commits, newest first, each with its full
    /// id and its commit time (the Build Map's task evidence: the controller plan, M1.5; the full id
    /// and the time since M2.6 and M2.7, for its timeline and [`Call::CommitNumstat`]).
    LogRecent { max: u32 },
    // ---- The Build Map's timeline and evidence (the controller plan, M2.6 and M2.7) ----
    /// `log --no-renames --no-abbrev --raw --format=%H %ct -n <max> HEAD -- <path>`: the commits
    /// that changed one file, newest first, each with its time and the file's blob id after it
    /// (the plan file's git history). `path` is relative to the folder and plain ([`plain_path`]).
    PathLog { path: String, max: u32 },
    /// `cat-file --batch`: the objects whose full ids are written to it, a line each (the plan
    /// file's old versions, by the blob ids [`Call::PathLog`] gave: one spawn for them all).
    Blobs,
    /// `diff-tree --numstat -r -M -z --root <rev> --`: the files one commit changed, with their
    /// line counts (plumbing: two trees, never the worktree or the index).
    CommitNumstat { rev: String },
    /// `status --porcelain=v2 --branch`.
    Status,
    /// `rev-parse --path-format=absolute --show-toplevel --git-dir --git-common-dir`: where the
    /// repository of a folder is (its worktree's root, that worktree's own git folder, and the
    /// common one), a line each. Fails outside a worktree.
    Where,
    /// `check-ignore --stdin -z`: which of the paths written to it (NUL-separated) the repository
    /// ignores, NUL-separated. It exits 1 when it ignores none.
    CheckIgnore,
    // ---- The Chief of Staff (docs/plans/2026-11-28-chief-of-staff-teams.md, §3.5) ----
    /// `rev-list --count <base>..<tip> --`: the commits on `tip` not in `base` (0: a ticket's branch
    /// is merged into the integration branch). Both are refs or commit ids, plain ([`plain_ref`]).
    Ahead { base: String, tip: String },
    /// `diff-tree -r --name-only -z --no-renames <from> <to> --`: the files changed between two
    /// commits (the context pack's freshness). Plumbing: two trees, never the worktree or the index.
    TreeDiffNames { from: String, to: String },
    /// `merge-base <base> HEAD`: where `HEAD` and `base` (a full object id) last met (the review of
    /// a Chief of Staff lead: its worktree branch against the main checkout's commit, E2E run 3).
    /// Plumbing: it reads commits only.
    MergeBase { base: String },
}

/// Every subcommand a [`Call`] may run (the allow-list, held by a test).
pub const SUBCOMMANDS: [&str; 10] = ["rev-parse", "symbolic-ref", "log", "diff-index", "status", "check-ignore", "rev-list", "cat-file", "diff-tree", "merge-base"];

/// The flags every call gets, before its subcommand.
pub const SAFE: [&str; 7] = ["--no-optional-locks", "-c", "gc.auto=0", "-c", "maintenance.auto=false", "-c", "core.fsmonitor=false"];

/// `CREATE_NO_WINDOW`: git is a console program; it must never flash a window.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

impl Call {
    /// Its subcommand and arguments, or `None` for a revision that is not a full object id.
    fn args(&self) -> Option<Vec<String>> {
        let rev = |b: &str| (b.len() == 40 || b.len() == 64) && b.bytes().all(|c| c.is_ascii_hexdigit());
        Some(match self {
            Call::Head => vec!["rev-parse".into(), "--verify".into(), "-q".into(), "HEAD".into()],
            Call::Branch => vec!["symbolic-ref".into(), "--short".into(), "-q".into(), "HEAD".into()],
            Call::Log { base, max } if rev(base) => vec!["log".into(), "--no-color".into(), "--format=%h %s".into(), format!("-n{max}"), format!("{base}..HEAD"), "--".into()],
            Call::DiffStat { base } if rev(base) => vec!["diff-index".into(), "--no-color".into(), "--no-ext-diff".into(), "--no-textconv".into(), "--stat".into(), base.clone(), "--".into()],
            Call::DiffNumstat { base, ignore_cr } if rev(base) => {
                let mut a: Vec<String> = vec!["diff-index".into(), "--no-color".into(), "--no-ext-diff".into(), "--no-textconv".into(), "--numstat".into(), "-M".into(), "-z".into()];
                if *ignore_cr {
                    a.push("--ignore-cr-at-eol".into());
                }
                a.extend([base.clone(), "--".into()]);
                a
            }
            Call::LogCount { base } if rev(base) => vec!["rev-list".into(), "--count".into(), format!("{base}..HEAD"), "--".into()],
            Call::LogRecent { max } => vec!["log".into(), "--no-color".into(), "--format=%H %ct %s".into(), format!("-n{max}"), "HEAD".into(), "--".into()],
            Call::PathLog { path, max } if plain_path(path) => {
                vec!["log".into(), "--no-color".into(), "--no-renames".into(), "--no-abbrev".into(), "--raw".into(), "--format=%H %ct".into(), format!("-n{max}"), "HEAD".into(), "--".into(), path.clone()]
            }
            Call::Blobs => vec!["cat-file".into(), "--batch".into()],
            Call::CommitNumstat { rev: r } if rev(r) => {
                vec!["diff-tree".into(), "--no-color".into(), "--no-ext-diff".into(), "--no-textconv".into(), "--no-commit-id".into(), "--numstat".into(), "-r".into(), "-M".into(), "-z".into(), "--root".into(), r.clone(), "--".into()]
            }
            Call::Status => vec!["status".into(), "--porcelain=v2".into(), "--branch".into()],
            Call::Where => vec!["rev-parse".into(), "--path-format=absolute".into(), "--show-toplevel".into(), "--git-dir".into(), "--git-common-dir".into()],
            Call::CheckIgnore => vec!["check-ignore".into(), "--stdin".into(), "-z".into()],
            Call::Ahead { base, tip } if plain_ref(base) && plain_ref(tip) => vec!["rev-list".into(), "--count".into(), format!("{base}..{tip}"), "--".into()],
            Call::TreeDiffNames { from, to } if plain_ref(from) && plain_ref(to) => {
                vec!["diff-tree".into(), "--no-color".into(), "--no-ext-diff".into(), "--no-textconv".into(), "--no-renames".into(), "--name-only".into(), "-r".into(), "-z".into(), from.clone(), to.clone(), "--".into()]
            }
            Call::MergeBase { base } if rev(base) => vec!["merge-base".into(), base.clone(), "HEAD".into()],
            Call::Log { .. } | Call::DiffStat { .. } | Call::DiffNumstat { .. } | Call::LogCount { .. } | Call::PathLog { .. } | Call::CommitNumstat { .. } | Call::Ahead { .. } | Call::TreeDiffNames { .. } | Call::MergeBase { .. } => return None,
        })
    }

    /// It reads a list from its standard input (every other call gets a null one).
    fn takes_input(&self) -> bool {
        matches!(self, Call::CheckIgnore | Call::Blobs)
    }

    /// Whether exit code `code` is an answer: 0, and for `check-ignore` also 1 ("none ignored").
    fn answered(&self, code: Option<i32>) -> bool {
        code == Some(0) || (matches!(self, Call::CheckIgnore) && code == Some(1))
    }
}

/// Git processes [`output`] has started in this process: the repo watcher's spawn counter (B2,
/// "at most one per worktree per 5 minutes").
static SPAWNS: AtomicU64 = AtomicU64::new(0);

/// How many git processes this process has run through [`output`] (and so [`read`]).
pub fn spawns() -> u64 {
    SPAWNS.load(Ordering::Relaxed)
}

/// Whether each git process started is reported on stderr (`KAAVA_GIT_STATS=1`, the perf harness's
/// scratch supervisors, whose stderr is a file: the X2, V6, V7 and C17 cases count the spawns in a
/// window), read once. Off in every other run.
fn spawn_stats_wanted() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KAAVA_GIT_STATS").is_some_and(|v| v == "1"))
}

/// The stderr line for a git process started at `at_ms` (Unix ms): `git spawn <ms> <call>`, the
/// call by its name only (never a path, a revision or a count).
pub fn spawn_line(at_ms: u128, call: &Call) -> String {
    let name = format!("{call:?}");
    let name = name.split(['(', '{', ' ']).next().unwrap_or_default();
    format!("git spawn {at_ms} {name}")
}

/// The command for `call` in the repository at `repo` (the seam the tests look at), with `git` the
/// program to run. `None` if the call is refused.
pub fn command(git: &Path, repo: &Path, call: &Call) -> Option<Command> {
    let args = call.args()?;
    let mut c = Command::new(git);
    c.args(SAFE).arg("-C").arg(repo).args(args);
    c.env("GIT_OPTIONAL_LOCKS", "0").env("GIT_TERMINAL_PROMPT", "0");
    c.stdin(if call.takes_input() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::null());
    c.creation_flags(CREATE_NO_WINDOW);
    Some(c)
}

/// The real `git.exe` (from `git --exec-path`, once), if git is installed.
pub fn git_exe() -> Option<&'static Path> {
    static GIT: OnceLock<Option<PathBuf>> = OnceLock::new();
    GIT.get_or_init(|| {
        let out = Command::new("git")
            .arg("--exec-path")
            .env("GIT_TERMINAL_PROMPT", "0")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .ok()?;
        let dir = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
        let exe = dir.join("git.exe");
        exe.is_file().then_some(exe)
    })
    .as_deref()
}

/// Runs `call` in `repo`, with `input` on its standard input for a call that takes one (a few KiB
/// at most: it is written whole before the output is read): its output, or `None` (no git, not a
/// repository, an error).
pub fn output(repo: &Path, call: &Call, input: &[u8]) -> Option<Vec<u8>> {
    let mut cmd = command(git_exe()?, repo, call)?;
    SPAWNS.fetch_add(1, Ordering::Relaxed);
    if spawn_stats_wanted() {
        let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
        eprintln!("{}", spawn_line(ms, call));
    }
    let mut child = cmd.spawn().ok()?;
    if let Some(mut stdin) = child.stdin.take() {
        // A failed write (git ended early) leaves the answer to its exit code.
        let _ = stdin.write_all(input);
    }
    let out = child.wait_with_output().ok()?;
    call.answered(out.status.code()).then_some(out.stdout)
}

/// Runs `call` in `repo`: its output's lines, or `None` (no git, not a repository, an error).
pub fn read(repo: &Path, call: &Call) -> Option<Vec<String>> {
    let out = output(repo, call, &[])?;
    Some(String::from_utf8_lossy(&out).lines().map(str::to_owned).collect())
}

/// The commit and the branch checked out in `repo` (`None` each if there is none).
pub fn head_and_branch(repo: &Path) -> (Option<String>, Option<String>) {
    let first = |c: &Call| read(repo, c).and_then(|l| l.into_iter().next()).filter(|s| !s.is_empty());
    (first(&Call::Head), first(&Call::Branch))
}

/// One file's line counts since a base (`diff-index --numstat`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NumStat {
    /// Its path now, relative to the worktree's root, `/`-separated as git prints it.
    pub path: String,
    /// A rename's old path.
    pub old_path: Option<String>,
    /// Lines added and removed; both `None` for a binary file (git prints `-`).
    pub added: Option<u32>,
    pub removed: Option<u32>,
    /// Its whole change is line endings: it has lines changed, and none under
    /// `--ignore-cr-at-eol` (RV5: flagged, never fixed).
    pub eol_only: bool,
}

impl NumStat {
    pub fn binary(&self) -> bool {
        self.added.is_none() && self.removed.is_none()
    }

    fn lines(&self) -> u64 {
        u64::from(self.added.unwrap_or(0)) + u64::from(self.removed.unwrap_or(0))
    }
}

/// Parses `diff-index --numstat -z`: `added\tremoved\tpath\0` per file, or for a rename
/// `added\tremoved\t\0old\0new\0`. A record that is neither is skipped, never guessed.
pub fn parse_numstat(out: &[u8]) -> Vec<NumStat> {
    let mut fields = out.split(|&b| b == 0).map(|f| String::from_utf8_lossy(f).into_owned());
    let mut stats = Vec::new();
    while let Some(head) = fields.next() {
        let mut parts = head.splitn(3, '\t');
        let (Some(a), Some(r), Some(path)) = (parts.next(), parts.next(), parts.next()) else { continue };
        let count = |s: &str| if s == "-" { Ok(None) } else { s.parse::<u32>().map(Some) };
        let (Ok(added), Ok(removed)) = (count(a), count(r)) else { continue };
        if added.is_none() != removed.is_none() {
            continue;
        }
        let (path, old_path) = if path.is_empty() {
            // A rename: its old path and its new one follow, a field each.
            let (Some(old), Some(new)) = (fields.next(), fields.next()) else { break };
            (new, Some(old))
        } else {
            (path.to_owned(), None)
        };
        if !path.is_empty() {
            stats.push(NumStat { path, old_path, added, removed, eol_only: false });
        }
    }
    stats
}

/// What changed in `repo` since `base` (a full object id), the worktree included, per file:
/// `diff-index --numstat` twice, the second with `--ignore-cr-at-eol`, to flag the files changed
/// only in their line endings ([`join_eol`]). `None`: git said nothing (no git, not a repository,
/// a bad base).
pub fn diff_numstat(repo: &Path, base: &str) -> Option<Vec<NumStat>> {
    let raw = parse_numstat(&output(repo, &Call::DiffNumstat { base: base.to_owned(), ignore_cr: false }, &[])?);
    let ignoring = parse_numstat(&output(repo, &Call::DiffNumstat { base: base.to_owned(), ignore_cr: true }, &[])?);
    Some(join_eol(raw, &ignoring))
}

/// [`diff_numstat`]'s join: `raw`'s files with a line changed, binary or renamed (a file with no
/// line changed, its stat info only or its mode, is left out), each flagged `eol_only` when it
/// has lines changed and `ignoring` (the same diff with `--ignore-cr-at-eol`) changes none.
pub fn join_eol(raw: Vec<NumStat>, ignoring: &[NumStat]) -> Vec<NumStat> {
    let ign: std::collections::HashMap<&str, u64> = ignoring.iter().map(|s| (s.path.as_str(), s.lines())).collect();
    raw.into_iter()
        .filter(|s| s.binary() || s.lines() > 0 || s.old_path.is_some())
        .map(|mut s| {
            s.eol_only = s.lines() > 0 && ign.get(s.path.as_str()).copied().unwrap_or(0) == 0;
            s
        })
        .collect()
}

/// How many commits `HEAD` is past `base` (a full object id) in `repo`.
pub fn log_count(repo: &Path, base: &str) -> Option<u32> {
    read(repo, &Call::LogCount { base: base.to_owned() })?.first()?.trim().parse().ok()
}

// ---- The Build Map's timeline and evidence (the controller plan, M2.6 and M2.7) ----

/// A path git is given after `--`: relative, `/`-separated, of plain characters (letters, digits,
/// `.`, `_`, `-`), with no empty, `.` or `..` part: never an option, a pathspec's magic (`:`), a
/// glob or a way out of the folder.
pub fn plain_path(p: &str) -> bool {
    !p.is_empty() && p.len() <= 256 && p.split('/').all(|part| !part.is_empty() && part != "." && part != ".." && !part.starts_with('-') && part.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-')))
}

/// A ref or a commit id git is given as a revision (the Chief of Staff's [`Call::Ahead`] and
/// [`Call::TreeDiffNames`]): a branch name as `git check-ref-format --branch` takes it, narrowed to
/// plain characters (letters, digits, `.`, `_`, `-`, `/`), or `HEAD`, or hex: never an option
/// (no leading `-`), no `..` (a range), no `@{` or `^`/`~` (a revision's own syntax), no part that
/// starts with `.` or ends with `.lock`, at most 200 characters.
pub fn plain_ref(r: &str) -> bool {
    !r.is_empty()
        && r.len() <= 200
        && !r.starts_with('-')
        && !r.contains("..")
        && !r.ends_with('/')
        && !r.ends_with('.')
        && r.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'/'))
        && r.split('/').all(|p| !p.is_empty() && !p.starts_with('.') && !p.ends_with(".lock"))
}

/// How many commits `tip` has that `base` doesn't, in `repo` ([`Call::Ahead`]).
pub fn ahead(repo: &Path, base: &str, tip: &str) -> Option<u32> {
    read(repo, &Call::Ahead { base: base.to_owned(), tip: tip.to_owned() })?.first()?.trim().parse().ok()
}

/// Where `HEAD` and `base` (a full object id) last met in `repo` ([`Call::MergeBase`]): a full id.
pub fn merge_base(repo: &Path, base: &str) -> Option<String> {
    let id = read(repo, &Call::MergeBase { base: base.to_owned() })?.first()?.trim().to_owned();
    ((id.len() == 40 || id.len() == 64) && id.bytes().all(|c| c.is_ascii_hexdigit())).then_some(id)
}

/// The files changed from `from` to `to` in `repo` ([`Call::TreeDiffNames`]), `/`-separated.
pub fn tree_diff_names(repo: &Path, from: &str, to: &str) -> Option<Vec<String>> {
    let out = output(repo, &Call::TreeDiffNames { from: from.to_owned(), to: to.to_owned() }, &[])?;
    Some(out.split(|&b| b == 0).filter(|f| !f.is_empty()).map(|f| String::from_utf8_lossy(f).into_owned()).collect())
}

/// One commit of a file's history ([`Call::PathLog`]): its full id, its commit time (Unix ms), and
/// the file's blob id after it (`None`: the commit deleted it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathCommit {
    pub rev: String,
    pub at: u64,
    pub blob: Option<String>,
}

fn full_id(s: &str) -> bool {
    (s.len() == 40 || s.len() == 64) && s.bytes().all(|c| c.is_ascii_hexdigit())
}

/// Parses [`Call::PathLog`]'s output: a `<id> <time>` line per commit, then its `--raw` line
/// (`:<mode> <mode> <old> <new> <status>\t<path>`). A line that is neither is skipped, never
/// guessed; a commit whose raw line is missing (a merge) has no blob.
pub fn parse_path_log(out: &str) -> Vec<PathCommit> {
    let mut list: Vec<PathCommit> = Vec::new();
    for line in out.lines() {
        if let Some(raw) = line.strip_prefix(':') {
            let meta = raw.split('\t').next().unwrap_or("");
            let f: Vec<&str> = meta.split(' ').collect();
            // A delete's blob after is all zeros: no version.
            if let (Some(last), [_, _, _, new, _]) = (list.last_mut(), f.as_slice())
                && last.blob.is_none()
                && full_id(new)
                && new.bytes().any(|b| b != b'0')
            {
                last.blob = Some((*new).to_owned());
            }
            continue;
        }
        let mut parts = line.split(' ');
        if let (Some(id), Some(t), None) = (parts.next(), parts.next(), parts.next())
            && full_id(id)
            && let Ok(secs) = t.parse::<u64>()
        {
            list.push(PathCommit { rev: id.to_owned(), at: secs.saturating_mul(1000), blob: None });
        }
    }
    list
}

/// The commits that changed `path` (relative to `repo`), newest first, `max` at most.
pub fn path_log(repo: &Path, path: &str, max: u32) -> Option<Vec<PathCommit>> {
    let out = output(repo, &Call::PathLog { path: path.to_owned(), max }, &[])?;
    Some(parse_path_log(&String::from_utf8_lossy(&out)))
}

/// Parses `cat-file --batch`'s output: `<id> <type> <size>\n<bytes>\n` per object found,
/// `<id> missing\n` per one not. Blobs only, each at most `max` bytes (a larger one is left out,
/// as a missing one is); a record cut short ends the list.
pub fn parse_batch(out: &[u8], max: usize) -> std::collections::HashMap<String, Vec<u8>> {
    let mut got = std::collections::HashMap::new();
    let mut at = 0;
    while at < out.len() {
        let Some(nl) = memchr::memchr(b'\n', &out[at..]) else { break };
        let head = String::from_utf8_lossy(&out[at..at + nl]).into_owned();
        at += nl + 1;
        let f: Vec<&str> = head.split(' ').collect();
        let [id, kind, size] = f.as_slice() else { continue };
        let Ok(size) = size.parse::<usize>() else { break };
        let Some(end) = at.checked_add(size).filter(|&e| out.get(e) == Some(&b'\n')) else { break };
        if *kind == "blob" && size <= max && full_id(id) {
            got.insert((*id).to_owned(), out[at..end].to_vec());
        }
        at = end + 1;
    }
    got
}

/// The blobs of `ids` (full object ids; any other is not asked for) in `repo`, read in one
/// `cat-file --batch`, each at most `max` bytes.
pub fn blobs(repo: &Path, ids: &[String], max: usize) -> Option<std::collections::HashMap<String, Vec<u8>>> {
    let input: String = ids.iter().filter(|i| full_id(i)).map(|i| format!("{i}\n")).collect();
    if input.is_empty() {
        return Some(std::collections::HashMap::new());
    }
    Some(parse_batch(&output(repo, &Call::Blobs, input.as_bytes())?, max))
}

/// The files commit `rev` (a full object id) changed, with their line counts (`diff-tree
/// --numstat`, parsed as [`parse_numstat`]).
pub fn commit_numstat(repo: &Path, rev: &str) -> Option<Vec<NumStat>> {
    Some(parse_numstat(&output(repo, &Call::CommitNumstat { rev: rev.to_owned() }, &[])?))
}

/// The shared stash's size: the line count of `<common git dir>/logs/refs/stash`, read from the
/// file with no spawn (repo safety S9). Opened read-only and closed at once; a missing or
/// unreadable file is 0.
pub fn stash_count(common: &Path) -> u64 {
    use std::io::Read;
    let Ok(mut f) = std::fs::File::open(common.join("logs").join("refs").join("stash")) else { return 0 };
    let mut bytes = Vec::new();
    if f.read_to_end(&mut bytes).is_err() {
        return 0;
    }
    bytes.split(|&b| b == b'\n').filter(|l| !l.iter().all(u8::is_ascii_whitespace)).count() as u64
}

/// The arguments of `command`, for tests.
pub fn argv(c: &Command) -> Vec<OsString> {
    c.get_args().map(OsString::from).collect()
}

// ---- New project's `git init` (docs/plans/2026-11-29-new-project.md) ----
//
// The first of the user's two exceptions to "Kaava's own code never runs mutating git" (decided
// 2026-11-29; the other is a task's copy, below): `git init`, exactly, on the user's click in the New
// project sheet, only in the new, empty folder Kaava has just made for that project
// (`project_new::create`, which is its only caller: `tests/project_create_source.rs` holds that).
// No `add`, no `commit`, no `config`, no hooks, no remote; never in a folder that existed before,
// never inside another repository's folder. It is no [`Call`]: those are the reads, and
// [`SUBCOMMANDS`] stays read-only.

/// `git init`'s arguments, exactly (no `-C`, no `-c`, no template, no branch: what the user would
/// type in the folder). It runs with the new folder as its working directory.
pub const INIT_ARGS: [&str; 1] = ["init"];

/// Whether `name` is one of git's own environment variables (`GIT_*`, in any case, as Windows reads
/// names): `GIT_DIR`, `GIT_WORK_TREE`, `GIT_INDEX_FILE`, `GIT_OBJECT_DIRECTORY`,
/// `GIT_TEMPLATE_DIR`, `GIT_CONFIG_*`, `GIT_CEILING_DIRECTORIES`… Any of them could point
/// `git init` at another repository, or change what it writes; none reaches it.
pub fn is_git_var(name: &std::ffi::OsStr) -> bool {
    name.to_str().is_some_and(|n| n.get(..4).is_some_and(|p| p.eq_ignore_ascii_case("GIT_")))
}

/// The command for `git init` in `dir` (the seam the tests look at), with `git` the program to run
/// and `env` the environment it would inherit: it gets that environment with every `GIT_*`
/// variable removed ([`is_git_var`]) and `GIT_TERMINAL_PROMPT=0`; exactly [`INIT_ARGS`], never
/// through a shell; a null stdin; no console window.
pub fn init_command(git: &Path, dir: &Path, env: impl IntoIterator<Item = (OsString, OsString)>) -> Command {
    let mut c = Command::new(git);
    c.args(INIT_ARGS).current_dir(dir);
    c.env_clear().envs(env.into_iter().filter(|(k, _)| !is_git_var(k))).env("GIT_TERMINAL_PROMPT", "0");
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
    c.creation_flags(CREATE_NO_WINDOW);
    c
}

/// Why `git init` did not leave a repository and nothing else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InitError {
    /// No git on this PC.
    NoGit,
    /// `dir` is not an empty folder (nothing is run).
    NotEmpty,
    /// It could not start, failed (git's first line of stderr), or was killed after the timeout.
    Failed(String),
    /// It ran, but the folder holds something other than a `.git` folder, or no `.git` folder.
    Unexpected(String),
}

/// Whether `dir` holds exactly one entry, a real `.git` folder (no link, no `gitdir:` file) with
/// its `HEAD` file: what `git init` leaves in an empty folder.
pub fn only_dot_git(dir: &Path) -> Result<(), String> {
    let names: Vec<OsString> = std::fs::read_dir(dir).map_err(|e| format!("the folder can't be read: {e}"))?.filter_map(|e| e.ok().map(|e| e.file_name())).collect();
    if names.len() != 1 || names[0] != ".git" {
        return Err(format!("the folder holds {} entries, not just .git", names.len()));
    }
    let dot = dir.join(".git");
    let meta = std::fs::symlink_metadata(&dot).map_err(|e| format!(".git can't be read: {e}"))?;
    if !meta.is_dir() || meta.file_type().is_symlink() || reparse(&meta) {
        return Err(".git is not a plain folder".into());
    }
    if !dot.join("HEAD").is_file() {
        return Err(".git has no HEAD".into());
    }
    Ok(())
}

fn reparse(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

/// Runs `git init` in `dir`, which must be an empty folder Kaava has just made, with this process's
/// environment minus git's own variables ([`init_command`]), killed after `timeout`; then checks the
/// folder holds a `.git` folder and nothing else ([`only_dot_git`]). Called only by
/// `project_new::create`.
pub fn init_new_project(dir: &Path, timeout: std::time::Duration) -> Result<(), InitError> {
    let git = git_exe().ok_or(InitError::NoGit)?;
    init_with(git, dir, std::env::vars_os(), timeout)
}

/// [`init_new_project`] with the program and the environment given (the tests' seam).
pub fn init_with(git: &Path, dir: &Path, env: impl IntoIterator<Item = (OsString, OsString)>, timeout: std::time::Duration) -> Result<(), InitError> {
    if std::fs::read_dir(dir).map_or(true, |mut d| d.next().is_some()) {
        return Err(InitError::NotEmpty);
    }
    let mut child = init_command(git, dir, env).spawn().map_err(|e| InitError::Failed(format!("git didn't start: {e}")))?;
    SPAWNS.fetch_add(1, Ordering::Relaxed);
    let until = std::time::Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if std::time::Instant::now() < until => std::thread::sleep(std::time::Duration::from_millis(15)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(InitError::Failed("git init took too long and was stopped".into()));
            }
            Err(e) => return Err(InitError::Failed(format!("git init: {e}"))),
        }
    };
    if !status.success() {
        let mut err = String::new();
        if let Some(mut s) = child.stderr.take() {
            use std::io::Read;
            let _ = s.read_to_string(&mut err);
        }
        let first = err.lines().next().unwrap_or("").chars().take(200).collect::<String>();
        return Err(InitError::Failed(if first.is_empty() { format!("git init failed ({status})") } else { first }));
    }
    only_dot_git(dir).map_err(InitError::Unexpected)
}

// ---- A task's own copy (kaava_ipc::task; approved by the user 2026-12-26) ----
//
// The second exception to "Kaava's own code never runs mutating git". What each call may write:
// - `add`, `update-index`, `read-tree`, `write-tree`: an index of Kaava's own, never the project's
//   (`GIT_INDEX_FILE`, which [`task_command`] refuses to do without), and the objects those files make;
//   for the copy alone, `Fill` and `ToHead` its own index and files;
// - `worktree add`: the copy and its new branch; `worktree remove`: the copy;
// - `update-ref`: one ref a copy, `refs/kaava/<words>`, that keeps its base from being pruned, made and
//   deleted with it; and the deletion of the branch made for it, at the commit it is seen at;
// - `apply`: the project's files (with no index and no commit), on the user's click.
// Each caller is in `task_copy.rs`, which holds what is run where (`tests/project_create_source.rs`).

/// One git call of a task's copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskCall<'a> {
    /// Where the repository of a folder is: root, git folder, common git folder, and the folder's own
    /// place under the root, a line each.
    Where,
    /// The commit checked out.
    Head,
    /// Every entry of the index: `<mode> <id> <stage>\t<path>`, NUL-ended.
    Stages,
    /// Files in no index and not ignored, NUL-ended (a repository inside it ends with `/`).
    Untracked,
    /// Files in no index that are ignored, NUL-ended, a folder that is ignored whole as one (`/` at its
    /// end).
    Ignored,
    /// The index's files as they are on disk now, deletions too.
    AddTracked,
    /// The files named on standard input (NUL-ended) as they are on disk now.
    AddPaths,
    /// Entries for the index, on standard input: `<mode> <id>\t<path>`, NUL-ended (mode 0: none).
    AddInfo,
    WriteTree,
    /// The index alone becomes `tree`.
    ReadTree { tree: &'a str },
    /// The copy's files and index become `tree`.
    Fill { tree: &'a str },
    /// The copy's index becomes `commit`'s, its files left as they are.
    ToHead { commit: &'a str },
    /// The copy at `path`, on new branch `branch` at `commit`, its files not written yet.
    AddCopy { branch: &'a str, path: &'a Path, commit: &'a str },
    /// The copy at `path` taken away.
    RemoveCopy { path: &'a Path },
    /// `tree` kept from git's housekeeping, for the copy whose branch is `branch`; and no more.
    Keep { branch: &'a str, tree: &'a str },
    Unkeep { branch: &'a str },
    /// The branches `kaava` and `kaava/…`: `<ref> <commit> <where it is checked out>`, a line each.
    Branches,
    /// How many commits `branch` has beyond `base`.
    Beyond { base: &'a str, branch: &'a str },
    /// Branch `branch` deleted, if it is still at `at`.
    DropBranch { branch: &'a str, at: &'a str },
    /// What changed between two trees: raw entries (no renames), names and kinds, line counts, the
    /// text to show, and the patch to apply (binary files whole).
    Raw { from: &'a str, to: &'a str },
    Names { from: &'a str, to: &'a str },
    Counts { from: &'a str, to: &'a str },
    Text { from: &'a str, to: &'a str },
    Patch { from: &'a str, to: &'a str },
    /// Whether the patch on standard input applies whole, to the files alone. Writes nothing.
    ApplyCheck,
    /// The patch on standard input applied to the files alone.
    Apply,
    /// The id each file named on standard input (a line each) has as it is on disk now, a line each.
    /// Writes nothing.
    Ids,
}

/// The ref that keeps the base tree of the copy whose branch is `kaava/<words>`: under no name git
/// lists as a branch or a tag. (A ref of the copy's worktree alone would not do: `git gc` in the project
/// reads no other worktree's refs but its `HEAD`.)
fn task_keep(branch: &str) -> String {
    format!("refs/{branch}")
}

/// What every call of a task's copy gets besides [`SAFE`]: no hook (a folder that can't be one), no
/// other cache or index format written, no surprise from the user's settings for `apply` and `add`,
/// paths as they are, and long ones.
pub const TASK_SAFE: [&str; 20] = [
    "-c", "core.hooksPath=/dev/null", "-c", "core.untrackedCache=false", "-c", "core.splitIndex=false", "-c", "submodule.recurse=false", "-c", "core.safecrlf=false",
    "-c", "apply.whitespace=nowarn", "-c", "apply.ignoreWhitespace=no", "-c", "core.quotePath=false", "-c", "core.longpaths=true", "-c", "diff.suppressBlankEmpty=false",
];

/// Whether `b` is a branch Kaava makes for a task: `kaava/` and plain lower-case words.
pub fn task_branch(b: &str) -> bool {
    b.strip_prefix("kaava/").is_some_and(|w| !w.is_empty() && !w.starts_with('-') && w.len() <= 40 && w.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-'))
}

/// Whether `id` is a full object id.
pub fn object_id(id: &str) -> bool {
    (id.len() == 40 || id.len() == 64) && id.bytes().all(|c| c.is_ascii_hexdigit())
}

impl TaskCall<'_> {
    /// Its subcommand and arguments; `None` for an id, a branch or a folder that is not plainly one.
    fn args(&self) -> Option<Vec<OsString>> {
        let words = |w: &[&str]| w.iter().map(OsString::from).collect::<Vec<_>>();
        let diff = |how: &[&str], from: &str, to: &str| {
            (object_id(from) && object_id(to)).then(|| words(&[&["diff-tree", "-r", "--no-color", "--no-ext-diff", "--no-textconv", "--no-relative"], how, &[from, to, "--"]].concat()))
        };
        Some(match *self {
            Self::Where => words(&["rev-parse", "--path-format=absolute", "--show-toplevel", "--git-dir", "--git-common-dir", "--show-prefix"]),
            Self::Head => words(&["rev-parse", "--verify", "-q", "HEAD^{commit}"]),
            Self::Stages => words(&["ls-files", "--stage", "-z"]),
            Self::Untracked => words(&["ls-files", "--others", "--exclude-standard", "-z"]),
            Self::Ignored => words(&["ls-files", "--others", "--ignored", "--exclude-standard", "--directory", "--no-empty-directory", "-z"]),
            Self::AddTracked => words(&["add", "-u"]),
            Self::AddPaths => words(&["update-index", "--add", "--remove", "-z", "--stdin"]),
            Self::AddInfo => words(&["update-index", "-z", "--index-info"]),
            Self::WriteTree => words(&["write-tree"]),
            Self::ReadTree { tree } if object_id(tree) => words(&["read-tree", tree]),
            Self::Fill { tree } if object_id(tree) => words(&["read-tree", "--reset", "-u", tree]),
            Self::ToHead { commit } if object_id(commit) => words(&["read-tree", "-m", commit]),
            Self::AddCopy { branch, path, commit } if task_branch(branch) && path.is_absolute() && object_id(commit) => {
                let mut a = words(&["worktree", "add", "--quiet", "--no-checkout", "--no-track", "-b", branch]);
                a.extend([path.into(), commit.into()]);
                a
            }
            Self::RemoveCopy { path } if path.is_absolute() => {
                let mut a = words(&["worktree", "remove", "--force"]);
                a.push(path.into());
                a
            }
            Self::Keep { branch, tree } if task_branch(branch) && object_id(tree) => words(&["update-ref", &task_keep(branch), tree]),
            Self::Unkeep { branch } if task_branch(branch) => words(&["update-ref", "-d", &task_keep(branch)]),
            Self::Branches => words(&["for-each-ref", "--format=%(refname) %(objectname) %(worktreepath)", "refs/heads/kaava"]),
            Self::Beyond { base, branch } if object_id(base) && task_branch(branch) => words(&["rev-list", "--count", &format!("{base}..refs/heads/{branch}"), "--"]),
            Self::DropBranch { branch, at } if task_branch(branch) && object_id(at) => words(&["update-ref", "-d", &format!("refs/heads/{branch}"), at]),
            Self::Raw { from, to } => diff(&["--raw", "--no-abbrev", "--no-renames", "-z"], from, to)?,
            Self::Names { from, to } => diff(&["--name-status", "-M", "-z"], from, to)?,
            Self::Counts { from, to } => diff(&["--numstat", "-M", "-z"], from, to)?,
            Self::Text { from, to } => diff(&["-p", "-M"], from, to)?,
            Self::Patch { from, to } => diff(&["-p", "-M", "--binary", "--full-index"], from, to)?,
            Self::ApplyCheck => words(&["apply", "--check", "-"]),
            Self::Apply => words(&["apply", "-"]),
            Self::Ids => words(&["hash-object", "--stdin-paths"]),
            _ => return None,
        })
    }

    /// It writes an index, so it must be told one of Kaava's own.
    fn needs_index(&self) -> bool {
        matches!(self, Self::AddTracked | Self::AddPaths | Self::AddInfo | Self::WriteTree | Self::ReadTree { .. })
    }

    /// It writes the copy's own files or index, so it must be told the copy's git folder: never the
    /// project's.
    fn needs_copy(&self) -> bool {
        matches!(self, Self::Fill { .. } | Self::ToHead { .. })
    }

    fn takes_input(&self) -> bool {
        matches!(self, Self::AddPaths | Self::AddInfo | Self::ApplyCheck | Self::Apply | Self::Ids)
    }

    /// How long it may take: it reads or writes every file of a project, or it doesn't.
    fn limit(&self) -> Duration {
        match self {
            Self::Where | Self::Head | Self::Keep { .. } | Self::Unkeep { .. } | Self::Branches | Self::Beyond { .. } | Self::DropBranch { .. } => Duration::from_secs(30),
            // Only said beside the rest: never waited for long.
            Self::Ignored => Duration::from_secs(3),
            _ => Duration::from_secs(300),
        }
    }
}

/// Where a [`TaskCall`] runs: in folder `dir`; for a copy, with its own git folder named (its `.git`
/// file, which the agent there could have changed, is not read); with an index of Kaava's own.
#[derive(Debug, Clone, Copy)]
pub struct TaskAt<'a> {
    pub dir: &'a Path,
    pub git_dir: Option<&'a Path>,
    pub index: Option<&'a Path>,
}

/// The command for `call` (the seam the tests look at), with `git` the program and `env` the
/// environment it would inherit: that, with every `GIT_*` variable removed but those set here. `None`
/// if the call is refused.
pub fn task_command(git: &Path, at: TaskAt<'_>, call: &TaskCall<'_>, env: impl IntoIterator<Item = (OsString, OsString)>) -> Option<Command> {
    if (call.needs_index() && at.index.is_none()) || (call.needs_copy() && at.git_dir.is_none()) {
        return None;
    }
    let args = call.args()?;
    let mut c = Command::new(git);
    c.args(SAFE).args(TASK_SAFE).args(args).current_dir(at.dir);
    c.env_clear().envs(env.into_iter().filter(|(k, _)| !is_git_var(k) && !k.eq_ignore_ascii_case("LANGUAGE")));
    // Nothing is fetched for a repository that holds only part of its objects; what git says is read,
    // so it says it in English.
    c.env("GIT_OPTIONAL_LOCKS", "0").env("GIT_TERMINAL_PROMPT", "0").env("GIT_NO_LAZY_FETCH", "1").env("LC_ALL", "C");
    if let Some(d) = at.git_dir {
        c.env("GIT_DIR", d).env("GIT_WORK_TREE", at.dir);
    }
    if let Some(i) = at.index {
        c.env("GIT_INDEX_FILE", i);
    }
    c.stdin(if call.takes_input() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped());
    c.creation_flags(CREATE_NO_WINDOW);
    Some(c)
}

/// What a [`TaskCall`] did.
#[derive(Debug, Default)]
pub struct TaskOut {
    pub ok: bool,
    pub out: Vec<u8>,
    pub err: String,
}

impl TaskOut {
    /// Its first line of complaint.
    pub fn why(&self) -> String {
        let l = self.err.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with("warning:")).unwrap_or("it said nothing");
        l.trim_start_matches("fatal: ").trim_start_matches("error: ").chars().take(300).collect()
    }
}

/// Runs `call`, with `input` on its standard input, killed after its time. At most `most` bytes of its
/// output are read: past that it is stopped, and what it wrote is `ok`. `Err`: it did not run whole.
pub fn task_run(at: TaskAt<'_>, call: &TaskCall<'_>, input: Vec<u8>, most: usize) -> Result<TaskOut, String> {
    use std::{io::Read, sync::mpsc};
    let git = git_exe().ok_or("Git isn't installed on this PC, or isn't in the PATH")?;
    let mut cmd = task_command(git, at, call, std::env::vars_os()).ok_or("Kaava refused to run that")?;
    let mut child = cmd.spawn().map_err(|e| format!("Git didn't start: {e}"))?;
    SPAWNS.fetch_add(1, Ordering::Relaxed);
    let until = std::time::Instant::now() + call.limit();
    // Each pipe on its own thread: a git waiting on one of them never waits for ever. A thread whose
    // pipe a program of git's (a filter) still holds after the end is left behind, not waited for.
    if let Some(mut stdin) = child.stdin.take() {
        std::thread::spawn(move || stdin.write_all(&input));
    }
    let (out_tx, out_rx) = mpsc::channel();
    let (err_tx, err_rx) = mpsc::channel();
    let (mut out, mut err) = (child.stdout.take().ok_or("no output")?, child.stderr.take().ok_or("no output")?);
    std::thread::spawn(move || {
        let mut v = Vec::new();
        let r = (&mut out).take(most as u64).read_to_end(&mut v);
        // Dropped only after it is sent: a git still writing is stopped by the kill below.
        let _ = out_tx.send(r.map(|_| v));
    });
    std::thread::spawn(move || {
        let mut v = Vec::new();
        let _ = (&mut err).take(1 << 20).read_to_end(&mut v);
        let _ = std::io::copy(&mut err, &mut std::io::sink());
        let _ = err_tx.send(v);
    });
    let mut stop = |why: &str| {
        let _ = child.kill();
        let _ = child.wait();
        why.to_owned()
    };
    let left = || until.saturating_duration_since(std::time::Instant::now());
    let read = out_rx.recv_timeout(left());
    let out = match read {
        Ok(Ok(v)) => v,
        Ok(Err(e)) => return Err(stop(&format!("Git's answer can't be read: {e}"))),
        Err(_) => return Err(stop("Git took too long and was stopped")),
    };
    if out.len() >= most {
        stop("");
        return Ok(TaskOut { ok: true, out, err: String::new() });
    }
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if !left().is_zero() => std::thread::sleep(Duration::from_millis(3)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("Git took too long and was stopped".into());
            }
            Err(e) => return Err(format!("Git: {e}")),
        }
    };
    let err = err_rx.recv_timeout(Duration::from_secs(2)).unwrap_or_default();
    Ok(TaskOut { ok: status.success(), out, err: String::from_utf8_lossy(&err).into_owned() })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA: &str = "9e6ccc40afb8c4db6689d563e9679e47f21c10cf";

    /// `KAAVA_GIT_STATS=1`'s line names the call only: no path, revision or count reaches stderr.
    #[test]
    fn a_spawn_line_names_the_call_and_nothing_it_was_given() {
        assert_eq!(spawn_line(1_700_000_000_123, &Call::Status), "git spawn 1700000000123 Status");
        for call in all() {
            let line = spawn_line(5, &call);
            let name = line.strip_prefix("git spawn 5 ").expect("the line's shape");
            assert!(!name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric()), "{line}");
            assert!(!line.contains("BUILD-PLAN") && !line.contains(SHA) && !line.contains("500"), "{line}");
        }
    }

    fn all() -> [Call; 17] {
        [
            Call::LogRecent { max: 500 },
            Call::PathLog { path: "docs/BUILD-PLAN.md".into(), max: 50 },
            Call::Blobs,
            Call::CommitNumstat { rev: SHA.into() },
            Call::Head,
            Call::Branch,
            Call::Log { base: SHA.into(), max: 20 },
            Call::DiffStat { base: SHA.into() },
            Call::Status,
            Call::Where,
            Call::CheckIgnore,
            Call::DiffNumstat { base: SHA.into(), ignore_cr: false },
            Call::DiffNumstat { base: SHA.into(), ignore_cr: true },
            Call::LogCount { base: SHA.into() },
            Call::Ahead { base: "cos/offline-reading".into(), tip: "worktree-agent-a2".into() },
            Call::TreeDiffNames { from: "a1b2c3d".into(), to: SHA.into() },
            Call::MergeBase { base: SHA.into() },
        ]
    }

    fn args_of(call: &Call) -> Vec<String> {
        let c = command(Path::new(r"C:\git.exe"), Path::new(r"C:\repo"), call).expect("allowed");
        argv(&c).into_iter().map(|a| a.to_string_lossy().into_owned()).collect()
    }

    /// The allow-list (R6; repo-safety S3): every call's subcommand is one of [`SUBCOMMANDS`], and
    /// no argument of any call names a subcommand that writes.
    #[test]
    fn no_call_runs_a_subcommand_that_writes() {
        const WRITES: [&str; 14] = ["fetch", "pull", "push", "gc", "maintenance", "stash", "config", "commit", "checkout", "reset", "worktree", "update-index", "add", "diff"];
        for call in all() {
            let argv = args_of(&call);
            assert!(SUBCOMMANDS.contains(&argv[9].as_str()), "{call:?}: {argv:?}");
            for w in WRITES {
                assert!(!argv.iter().any(|a| a == w), "{call:?} runs {w}: {argv:?}");
            }
        }
    }

    /// Only `check-ignore` reads its standard input (every other call gets a null one), and only its
    /// "none ignored" (exit 1) is an answer besides 0.
    #[test]
    fn only_check_ignore_takes_input_and_may_exit_one() {
        for call in all() {
            assert_eq!(call.takes_input(), matches!(call, Call::CheckIgnore | Call::Blobs), "{call:?}");
            assert!(call.answered(Some(0)), "{call:?}");
            assert_eq!(call.answered(Some(1)), call == Call::CheckIgnore, "{call:?}");
            assert!(!call.answered(Some(128)) && !call.answered(None), "{call:?}");
        }
        assert_eq!(&args_of(&Call::Where)[9..], ["rev-parse", "--path-format=absolute", "--show-toplevel", "--git-dir", "--git-common-dir"]);
        assert_eq!(&args_of(&Call::CheckIgnore)[9..], ["check-ignore", "--stdin", "-z"]);
    }

    #[test]
    fn every_call_gets_the_safe_flags_and_no_prompt() {
        for call in all() {
            let c = command(Path::new(r"C:\git.exe"), Path::new(r"C:\repo"), &call).expect("allowed");
            let argv: Vec<String> = argv(&c).into_iter().map(|a| a.to_string_lossy().into_owned()).collect();
            assert_eq!(&argv[..7], ["--no-optional-locks", "-c", "gc.auto=0", "-c", "maintenance.auto=false", "-c", "core.fsmonitor=false"], "{call:?}");
            assert_eq!(&argv[7..9], ["-C", r"C:\repo"]);
            let envs: Vec<(String, String)> = c.get_envs().map(|(k, v)| (k.to_string_lossy().into_owned(), v.unwrap().to_string_lossy().into_owned())).collect();
            assert!(envs.contains(&("GIT_OPTIONAL_LOCKS".into(), "0".into())) && envs.contains(&("GIT_TERMINAL_PROMPT".into(), "0".into())), "{envs:?}");
        }
    }

    #[test]
    fn a_diff_never_runs_an_external_program() {
        let c = command(Path::new("git"), Path::new("."), &Call::DiffStat { base: SHA.into() }).unwrap();
        let argv: Vec<String> = argv(&c).into_iter().map(|a| a.to_string_lossy().into_owned()).collect();
        assert!(argv.contains(&"--no-ext-diff".into()) && argv.contains(&"--no-textconv".into()), "{argv:?}");
        // Plumbing: porcelain `diff` rewrites the index on stale stat info (the module comment).
        assert_eq!(argv[9], "diff-index", "{argv:?}");
        assert!(!argv.contains(&"diff".into()), "{argv:?}");
    }

    /// A revision that is not a full object id (an option, a range, a path) never reaches git.
    #[test]
    fn a_revision_that_is_not_an_object_id_is_refused() {
        for bad in ["--output=C:\\x", "HEAD~1", "main", &SHA[..39], &format!("{SHA}..HEAD"), ""] {
            assert!(command(Path::new("git"), Path::new("."), &Call::Log { base: bad.into(), max: 20 }).is_none(), "{bad}");
            assert!(command(Path::new("git"), Path::new("."), &Call::DiffStat { base: bad.into() }).is_none(), "{bad}");
        }
    }

    // ---- The review's calls (the review cards plan, Task 4) ----

    /// The review's two reads, exactly: plumbing `diff-index --numstat` with renames and NUL
    /// separators, `--ignore-cr-at-eol` only when asked, never textconv or an external diff; and
    /// `rev-list --count` of the range from the base.
    #[test]
    fn the_review_calls_are_plumbing_with_their_flags() {
        let base = |cr| args_of(&Call::DiffNumstat { base: SHA.into(), ignore_cr: cr });
        assert_eq!(&base(false)[9..], ["diff-index", "--no-color", "--no-ext-diff", "--no-textconv", "--numstat", "-M", "-z", SHA, "--"]);
        assert_eq!(&base(true)[9..], ["diff-index", "--no-color", "--no-ext-diff", "--no-textconv", "--numstat", "-M", "-z", "--ignore-cr-at-eol", SHA, "--"]);
        assert_eq!(&args_of(&Call::LogCount { base: SHA.into() })[9..], ["rev-list", "--count", &format!("{SHA}..HEAD"), "--"]);
        for argv in [base(false), base(true)] {
            assert!(!argv.iter().any(|a| a == "diff" || a == "--textconv" || a == "--ext-diff" || a == "--cached"), "{argv:?}");
        }
    }

    #[test]
    fn the_review_calls_refuse_a_revision_that_is_not_an_object_id() {
        for bad in ["--output=C:\\x", "HEAD~1", "main", &SHA[..39], &format!("{SHA}..HEAD"), ""] {
            for cr in [false, true] {
                assert!(command(Path::new("git"), Path::new("."), &Call::DiffNumstat { base: bad.into(), ignore_cr: cr }).is_none(), "{bad}");
            }
            assert!(command(Path::new("git"), Path::new("."), &Call::LogCount { base: bad.into() }).is_none(), "{bad}");
        }
        let sha256 = "a".repeat(64);
        assert!(command(Path::new("git"), Path::new("."), &Call::LogCount { base: sha256 }).is_some(), "a SHA-256 object id is one");
    }

    fn stat(path: &str, a: Option<u32>, r: Option<u32>) -> NumStat {
        NumStat { path: path.into(), added: a, removed: r, ..NumStat::default() }
    }

    #[test]
    fn numstat_records_are_files_binaries_and_renames() {
        let out = b"3\t1\tsrc/a.rs\x00-\t-\timg/logo.png\x000\t0\t\x00old name.rs\x00new\tname \xc3\xa9.rs\x0012\t0\tlast.txt\x00";
        let s = parse_numstat(out);
        assert_eq!(s.len(), 4, "{s:?}");
        assert_eq!(s[0], stat("src/a.rs", Some(3), Some(1)));
        assert_eq!(s[1], stat("img/logo.png", None, None));
        assert!(s[1].binary() && !s[0].binary());
        assert_eq!(s[2], NumStat { old_path: Some("old name.rs".into()), ..stat("new\tname é.rs", Some(0), Some(0)) }, "a rename; a tab in a name is the name's");
        assert_eq!(s[3], stat("last.txt", Some(12), Some(0)));
    }

    /// Nothing, and records that are not numstat records: skipped, never guessed.
    #[test]
    fn a_record_that_is_not_one_is_skipped() {
        assert!(parse_numstat(b"").is_empty());
        assert!(parse_numstat(b"\0").is_empty());
        let s = parse_numstat(b"x\t1\tbad.rs\x00-\t4\thalf.bin\x001\t2\x00no-path\x005\t5\tok.rs\x00");
        assert_eq!(s, [stat("ok.rs", Some(5), Some(5))]);
        assert!(parse_numstat(b"1\t1\t\0only-old\0").is_empty(), "a rename cut short");
        assert_eq!(parse_numstat(b"4294967295\t0\tmax.rs\0"), [stat("max.rs", Some(u32::MAX), Some(0))]);
        assert!(parse_numstat(b"4294967296\t0\tover.rs\0").is_empty());
    }

    /// RV5: a file whose lines all vanish under `--ignore-cr-at-eol` is flagged, never one with a
    /// real line left; a binary is never flagged; a file with no line changed (stat info only)
    /// is left out.
    #[test]
    fn a_file_changed_only_in_line_endings_is_flagged() {
        let raw = vec![stat("crlf.rs", Some(50), Some(50)), stat("real.rs", Some(1), Some(1)), stat("touched.rs", Some(0), Some(0)), stat("logo.png", None, None), stat("gone-under-cr.rs", Some(2), Some(2))];
        let ign = [stat("crlf.rs", Some(0), Some(0)), stat("real.rs", Some(1), Some(1)), stat("logo.png", None, None)];
        let j = join_eol(raw, &ign);
        let flags: Vec<(&str, bool)> = j.iter().map(|s| (s.path.as_str(), s.eol_only)).collect();
        assert_eq!(flags, [("crlf.rs", true), ("real.rs", false), ("logo.png", false), ("gone-under-cr.rs", true)]);
        // A pure rename (no line changed) is kept, unflagged.
        let j = join_eol(vec![NumStat { old_path: Some("a.rs".into()), ..stat("b.rs", Some(0), Some(0)) }], &[]);
        assert_eq!((j.len(), j[0].eol_only), (1, false));
        // The boundary: one line left under the flag is a real change.
        let j = join_eol(vec![stat("one.rs", Some(9), Some(9))], &[stat("one.rs", Some(1), Some(0))]);
        assert!(!j[0].eol_only);
    }

    // ---- The Build Map's timeline and evidence (the controller plan, M2.6 and M2.7) ----

    /// The three reads exactly: a file's history with its blob ids and no renames followed; the
    /// blobs by id on stdin; one commit's files, plumbing, from its full id; the recent commits with
    /// their full ids and times.
    #[test]
    fn the_build_map_calls_are_plumbing_with_their_flags() {
        assert_eq!(&args_of(&Call::PathLog { path: "docs/BUILD-PLAN.md".into(), max: 50 })[9..], ["log", "--no-color", "--no-renames", "--no-abbrev", "--raw", "--format=%H %ct", "-n50", "HEAD", "--", "docs/BUILD-PLAN.md"]);
        assert_eq!(&args_of(&Call::Blobs)[9..], ["cat-file", "--batch"]);
        assert_eq!(&args_of(&Call::CommitNumstat { rev: SHA.into() })[9..], ["diff-tree", "--no-color", "--no-ext-diff", "--no-textconv", "--no-commit-id", "--numstat", "-r", "-M", "-z", "--root", SHA, "--"]);
        assert_eq!(&args_of(&Call::LogRecent { max: 500 })[9..], ["log", "--no-color", "--format=%H %ct %s", "-n500", "HEAD", "--"]);
        for c in [Call::Blobs, Call::CommitNumstat { rev: SHA.into() }] {
            assert!(!args_of(&c).iter().any(|a| a == "--textconv" || a == "--filters" || a == "-p" || a == "diff"), "{c:?}");
        }
    }

    /// A path that is not plain (an option, pathspec magic, a glob, a way out, a drive) and a
    /// revision that is not a full id never reach git; the boundaries are plain.
    #[test]
    fn the_build_map_calls_refuse_what_is_not_plain() {
        for bad in ["", "-p", "docs/-x", ":(glob)docs", "docs/*.md", "../up.md", "docs/../x.md", "./docs/a.md", "/abs.md", r"C:\x.md", "docs//a.md", "a b.md", &"a".repeat(257)] {
            assert!(command(Path::new("git"), Path::new("."), &Call::PathLog { path: bad.into(), max: 50 }).is_none(), "{bad:?}");
        }
        for good in ["docs/BUILD-PLAN.md", "docs/BUILD-PLAN.json", "a", &"a".repeat(256)] {
            assert!(plain_path(good), "{good}");
        }
        for bad in ["HEAD", "main", &SHA[..39], &format!("--{}", &SHA[..38]), ""] {
            assert!(command(Path::new("git"), Path::new("."), &Call::CommitNumstat { rev: bad.into() }).is_none(), "{bad}");
        }
    }

    /// A file's history: a commit and its blob after; a delete has none; a merge (no raw line) has
    /// none; junk is skipped; the time is in ms.
    #[test]
    fn a_path_log_is_commits_with_their_blobs() {
        let a = "a".repeat(40);
        let (b, c, d) = ("b".repeat(40), "c".repeat(40), "d".repeat(40));
        let z = "0".repeat(40);
        let out = format!("{a} 1795787387\n\n:100644 100644 {c} {d} M\tdocs/BUILD-PLAN.md\n{b} 1795700000\n\n:100644 000000 {d} {z} D\tdocs/BUILD-PLAN.md\nnot a line\n{c} 1795600000\n{d} 1795500000\n\n:000000 100644 {z} {a} A\tdocs/BUILD-PLAN.md\n");
        let got = parse_path_log(&out);
        assert_eq!(
            got,
            [
                PathCommit { rev: a.clone(), at: 1_795_787_387_000, blob: Some(d.clone()) },
                PathCommit { rev: b, at: 1_795_700_000_000, blob: None },
                PathCommit { rev: c, at: 1_795_600_000_000, blob: None },
                PathCommit { rev: d, at: 1_795_500_000_000, blob: Some(a) },
            ]
        );
        assert!(parse_path_log("").is_empty());
        assert!(parse_path_log(&format!(":100644 100644 {z} {z} M\tx\n")).is_empty(), "a raw line before any commit");
    }

    /// `cat-file --batch`: blobs by id, a missing one left out, one over the cap left out (the cap
    /// itself kept), another type left out, a record cut short ends the list.
    #[test]
    fn a_batch_is_blobs_by_id() {
        let (a, b, c, t) = ("a".repeat(40), "b".repeat(40), "c".repeat(40), "e".repeat(40));
        let mut out = format!("{a} blob 3\nabc\n{b} missing\n{t} tree 2\nxy\n{c} blob 4\nabcd\n").into_bytes();
        let got = parse_batch(&out, 3);
        assert_eq!(got.len(), 1);
        assert_eq!(got[&a], b"abc");
        assert_eq!(parse_batch(&out, 4).len(), 2, "the cap is kept");
        out.truncate(out.len() - 2);
        assert_eq!(parse_batch(&out, 4).len(), 1, "a record cut short");
        assert!(parse_batch(b"", 4).is_empty());
        assert!(parse_batch(format!("{a} blob 99\nabc\n").as_bytes(), 1000).is_empty(), "a size past the end");
    }

    // ---- The Chief of Staff (its plan, §3.5) ----

    /// The two reads exactly: plumbing, refs that are plain, nothing after `--`.
    #[test]
    fn the_chief_of_staff_calls_are_plumbing_with_their_flags() {
        assert_eq!(&args_of(&Call::Ahead { base: "cos/offline-reading".into(), tip: "worktree-agent-a2".into() })[9..], ["rev-list", "--count", "cos/offline-reading..worktree-agent-a2", "--"]);
        assert_eq!(&args_of(&Call::TreeDiffNames { from: "a1b2c3d".into(), to: "HEAD".into() })[9..], ["diff-tree", "--no-color", "--no-ext-diff", "--no-textconv", "--no-renames", "--name-only", "-r", "-z", "a1b2c3d", "HEAD", "--"]);
        for c in [Call::Ahead { base: "a".into(), tip: "b".into() }, Call::TreeDiffNames { from: "a".into(), to: "b".into() }] {
            assert!(!args_of(&c).iter().any(|a| a == "-p" || a == "diff" || a == "--textconv"), "{c:?}");
            assert!(!c.takes_input());
        }
        // E2E run 3: a lead's review against its merge base; a full id only, never an option or a ref.
        assert_eq!(&args_of(&Call::MergeBase { base: SHA.into() })[9..], ["merge-base", SHA, "HEAD"]);
        for bad in ["--all", "main", "a1b2c3d"] {
            assert!(command(Path::new(r"C:\git.exe"), Path::new(r"C:\repo"), &Call::MergeBase { base: bad.into() }).is_none(), "{bad}");
        }
    }

    /// A ref that is not plain (an option, a range, a revision's syntax, a lock file, a space)
    /// never reaches git; branch names and ids are plain.
    #[test]
    fn a_ref_that_is_not_plain_is_refused() {
        for bad in ["", "-p", "--output=x", "a..b", "main~1", "main^", "HEAD@{1}", "a b", "x/", "x.", ".hidden", "a/.b", "refs/heads/x.lock", "a//b", "C:\\x", "a:b", &"a".repeat(201)] {
            assert!(!plain_ref(bad), "{bad:?}");
            assert!(command(Path::new("git"), Path::new("."), &Call::Ahead { base: bad.into(), tip: "main".into() }).is_none(), "{bad:?}");
            assert!(command(Path::new("git"), Path::new("."), &Call::Ahead { base: "main".into(), tip: bad.into() }).is_none(), "{bad:?}");
            assert!(command(Path::new("git"), Path::new("."), &Call::TreeDiffNames { from: bad.into(), to: "HEAD".into() }).is_none(), "{bad:?}");
            assert!(command(Path::new("git"), Path::new("."), &Call::TreeDiffNames { from: "HEAD".into(), to: bad.into() }).is_none(), "{bad:?}");
        }
        for good in ["main", "HEAD", "cos/offline-reading", "worktree-agent-a507563c", "a1b2c3d", SHA, "v1.2_x", &"a".repeat(200)] {
            assert!(plain_ref(good), "{good}");
        }
    }

    fn stash_dir() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("logs").join("refs")).unwrap();
        d
    }

    #[test]
    fn the_stash_is_counted_from_its_reflog() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(stash_count(d.path()), 0, "no reflog: no stash");
        let d = stash_dir();
        let log = d.path().join("logs").join("refs").join("stash");
        std::fs::write(&log, "").unwrap();
        assert_eq!(stash_count(d.path()), 0);
        std::fs::write(&log, "0000 1111 t <t> 1 +0000\tWIP on main: a\n").unwrap();
        assert_eq!(stash_count(d.path()), 1);
        std::fs::write(&log, "a\nb\nc\n\n").unwrap();
        assert_eq!(stash_count(d.path()), 3, "a blank line is no entry");
        std::fs::write(&log, "a\nb").unwrap();
        assert_eq!(stash_count(d.path()), 2, "a last line without its newline counts");
    }

    /// The reflog is opened read-only: it reads a read-only file (an open for writing would fail)
    /// and leaves its bytes and time as they were.
    #[test]
    fn the_stash_reflog_is_only_read() {
        let d = stash_dir();
        let log = d.path().join("logs").join("refs").join("stash");
        std::fs::write(&log, "a\nb\n").unwrap();
        let mut p = std::fs::metadata(&log).unwrap().permissions();
        p.set_readonly(true);
        std::fs::set_permissions(&log, p.clone()).unwrap();
        let before = (std::fs::read(&log).unwrap(), std::fs::metadata(&log).unwrap().modified().unwrap());
        assert_eq!(stash_count(d.path()), 2);
        assert_eq!((std::fs::read(&log).unwrap(), std::fs::metadata(&log).unwrap().modified().unwrap()), before);
        #[allow(clippy::permissions_set_readonly_false)]
        p.set_readonly(false);
        std::fs::set_permissions(&log, p).unwrap();
    }

    // ---- A task's own copy ----

    fn task_all<'a>(path: &'a Path) -> Vec<TaskCall<'a>> {
        let (from, to, tree, commit) = (SHA, SHA, SHA, SHA);
        let branch = "kaava/fix-lint";
        vec![
            TaskCall::Where, TaskCall::Head, TaskCall::Stages, TaskCall::Untracked, TaskCall::Ignored, TaskCall::AddTracked, TaskCall::AddPaths, TaskCall::AddInfo, TaskCall::WriteTree,
            TaskCall::ReadTree { tree }, TaskCall::Fill { tree }, TaskCall::ToHead { commit }, TaskCall::AddCopy { branch, path, commit }, TaskCall::RemoveCopy { path }, TaskCall::Keep { branch, tree }, TaskCall::Unkeep { branch },
            TaskCall::Branches, TaskCall::Beyond { base: SHA, branch }, TaskCall::DropBranch { branch, at: SHA }, TaskCall::Raw { from, to }, TaskCall::Names { from, to }, TaskCall::Counts { from, to },
            TaskCall::Text { from, to }, TaskCall::Patch { from, to }, TaskCall::ApplyCheck, TaskCall::Apply, TaskCall::Ids,
        ]
    }

    /// Every call: the safe flags, no hook, no `GIT_*` of the environment's, no prompt, no fetch; its
    /// subcommand one of these, and none of the flags that would commit, half-apply or touch an index
    /// that is not Kaava's.
    #[test]
    fn a_tasks_calls_are_held_to_their_list() {
        let (copy, index) = (Path::new(r"C:\k\copies\app-1\fix"), Path::new(r"C:\k\tmp\index"));
        let env = || [("PATH", "p"), ("GIT_DIR", "evil"), ("git_index_file", "evil"), ("GIT_CONFIG_COUNT", "1"), ("LANGUAGE", "de")].map(|(k, v)| (OsString::from(k), OsString::from(v)));
        for call in task_all(copy) {
            let at = TaskAt { dir: Path::new(r"C:\repo"), git_dir: Some(Path::new(r"C:\g")), index: Some(index) };
            let c = task_command(Path::new("git"), at, &call, env()).expect("allowed");
            let args: Vec<String> = argv(&c).into_iter().map(|a| a.to_string_lossy().into_owned()).collect();
            assert_eq!(args[..7], SAFE, "{call:?}");
            assert_eq!(args[7..27], TASK_SAFE, "{call:?}");
            let rest: Vec<&str> = args[27..].iter().map(String::as_str).collect();
            assert!(["rev-parse", "ls-files", "add", "update-index", "write-tree", "read-tree", "worktree", "update-ref", "for-each-ref", "rev-list", "diff-tree", "apply", "hash-object"].contains(&rest[0]), "{rest:?}");
            for never in ["--3way", "-3", "--reject", "--index", "--cached", "--unsafe-paths", "-A", "commit", "merge", "--textconv", "--ext-diff"] {
                assert!(!rest.contains(&never), "{rest:?}");
            }
            let envs: std::collections::BTreeMap<String, String> = c.get_envs().filter_map(|(k, v)| Some((k.to_string_lossy().into_owned(), v?.to_string_lossy().into_owned()))).collect();
            let names: Vec<&str> = envs.keys().map(String::as_str).collect();
            assert_eq!(names, ["GIT_DIR", "GIT_INDEX_FILE", "GIT_NO_LAZY_FETCH", "GIT_OPTIONAL_LOCKS", "GIT_TERMINAL_PROMPT", "GIT_WORK_TREE", "LC_ALL", "PATH"], "{call:?}");
            assert_eq!((envs["GIT_DIR"].as_str(), envs["GIT_WORK_TREE"].as_str()), (r"C:\g", r"C:\repo"));
            assert_eq!(envs["GIT_INDEX_FILE"], index.to_string_lossy());
            // Without an index of Kaava's own, what writes one is refused.
            let bare = TaskAt { index: None, ..at };
            assert_eq!(task_command(Path::new("git"), bare, &call, env()).is_none(), matches!(rest[0], "add" | "update-index" | "write-tree") || matches!(call, TaskCall::ReadTree { .. }), "{call:?}");
            // What writes a copy's files or index is refused where no copy's git folder is named.
            let project = TaskAt { git_dir: None, ..at };
            assert_eq!(task_command(Path::new("git"), project, &call, env()).is_none(), matches!(call, TaskCall::Fill { .. } | TaskCall::ToHead { .. }), "{call:?}");
        }
    }

    #[test]
    fn a_task_call_refuses_what_is_no_id_branch_or_folder() {
        let at = TaskAt { dir: Path::new("."), git_dir: Some(Path::new("g")), index: Some(Path::new("i")) };
        let no = |c: TaskCall<'_>| assert!(task_command(Path::new("git"), at, &c, []).is_none(), "{c:?}");
        for bad in ["", "HEAD", "--exec=x", &SHA[..39]] {
            no(TaskCall::ReadTree { tree: bad });
            no(TaskCall::Fill { tree: bad });
            no(TaskCall::ToHead { commit: bad });
            no(TaskCall::Keep { branch: "kaava/x", tree: bad });
            no(TaskCall::Patch { from: SHA, to: bad });
            no(TaskCall::Names { from: bad, to: SHA });
            no(TaskCall::DropBranch { branch: "kaava/x", at: bad });
        }
        for bad in ["main", "kaava/", "kaava/-x", "kaava/a/../b", "kaava/a b", "refs/heads/kaava/x", "--force"] {
            no(TaskCall::DropBranch { branch: bad, at: SHA });
            no(TaskCall::Beyond { base: SHA, branch: bad });
            no(TaskCall::Keep { branch: bad, tree: SHA });
            no(TaskCall::Unkeep { branch: bad });
            no(TaskCall::AddCopy { branch: bad, path: Path::new(r"C:\k\x"), commit: SHA });
        }
        no(TaskCall::RemoveCopy { path: Path::new("--force") });
        no(TaskCall::AddCopy { branch: "kaava/x", path: Path::new("x"), commit: SHA });
    }
}
