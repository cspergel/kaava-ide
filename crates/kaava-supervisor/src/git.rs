//! The one module that runs git (Phase 1 plan, Task 12; the repo-safety research, rec. 3), and in
//! this plan only to read. A source test (`tests/parity_claude.rs`) fails on a git process started
//! anywhere else.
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
//!   --stat` (no external diff, no textconv), `status --porcelain=v2`, and for the repo watcher
//!   (`repo/`) `rev-parse` of where a folder's repository is and `check-ignore --stdin`. A revision
//!   it is given must be a full hex object id, so nothing reaches git as an option. Nothing that
//!   writes is in it: no `fetch`, `pull`, `gc`, `maintenance`, `stash` or `config` (a test holds
//!   every call's subcommand to [`SUBCOMMANDS`]).
//!
//! Never porcelain `git diff` against the worktree: when it finds files whose stat info is stale
//! but whose content is unchanged (after a checkout, a build, an editor's save), it rewrites
//! `.git/index` afterwards, `--no-optional-locks` and `GIT_OPTIONAL_LOCKS=0` notwithstanding
//! (git 2.51.1; the repo-safety harness's S1p, docs/plans/2026-11-26-repo-safety-harness.md).
//! Plumbing `diff-index` prints the same `--stat` and writes nothing.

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
    /// `status --porcelain=v2 --branch`.
    Status,
    /// `rev-parse --path-format=absolute --show-toplevel --git-dir --git-common-dir`: where the
    /// repository of a folder is (its worktree's root, that worktree's own git folder, and the
    /// common one), a line each. Fails outside a worktree.
    Where,
    /// `check-ignore --stdin -z`: which of the paths written to it (NUL-separated) the repository
    /// ignores, NUL-separated. It exits 1 when it ignores none.
    CheckIgnore,
}

/// Every subcommand a [`Call`] may run (the allow-list, held by a test).
pub const SUBCOMMANDS: [&str; 6] = ["rev-parse", "symbolic-ref", "log", "diff-index", "status", "check-ignore"];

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
            Call::Status => vec!["status".into(), "--porcelain=v2".into(), "--branch".into()],
            Call::Where => vec!["rev-parse".into(), "--path-format=absolute".into(), "--show-toplevel".into(), "--git-dir".into(), "--git-common-dir".into()],
            Call::CheckIgnore => vec!["check-ignore".into(), "--stdin".into(), "-z".into()],
            Call::Log { .. } | Call::DiffStat { .. } => return None,
        })
    }

    /// It reads a list from its standard input (every other call gets a null one).
    fn takes_input(&self) -> bool {
        matches!(self, Call::CheckIgnore)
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

/// The arguments of `command`, for tests.
pub fn argv(c: &Command) -> Vec<OsString> {
    c.get_args().map(OsString::from).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA: &str = "9e6ccc40afb8c4db6689d563e9679e47f21c10cf";

    fn all() -> [Call; 7] {
        [Call::Head, Call::Branch, Call::Log { base: SHA.into(), max: 20 }, Call::DiffStat { base: SHA.into() }, Call::Status, Call::Where, Call::CheckIgnore]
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
            assert_eq!(call.takes_input(), call == Call::CheckIgnore, "{call:?}");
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
}
