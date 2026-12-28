//! New project's source gate (docs/plans/2026-11-29-new-project.md, gate NP1), and a task's copy's: the
//! user's two exceptions to "Kaava's own code never runs mutating git" stay exactly that narrow.
//! `git init` (decided 2026-11-29) is reachable only from `project_create`; the writes of a task's own
//! copy (approved 2026-12-26) only from the four task messages:
//! - git runs only from `src/git.rs` (S3, tests/repo_safety_static.rs), where a process is made in
//!   four functions only: `command` (the read allow-list, [`Call`]s), `git_exe` (`--exec-path`),
//!   `init_command` (`git init`) and `task_command` (a copy's calls, `TaskCall`s);
//! - no git subcommand that writes is named anywhere in git.rs, but `"init"`, once, in `INIT_ARGS`,
//!   and `init_command` passes `INIT_ARGS` and nothing else; and [`TASK_WRITES`], each as often as it
//!   is there, in `TaskCall::args`. No flag that would commit, stage or half-apply is there
//!   ([`TASK_NEVER`]);
//! - the chain is `server.rs` `ClientMsg::ProjectCreate` → `Conn::project_create` →
//!   `project_new::create` → `project_new::create_with` → `git::init_new_project` →
//!   `git::init_with` → `git::init_command`, each called from its one caller only;
//! - `git::task_command` is called by `git::task_run` alone, `task_run` and every [`TaskCall`] by
//!   `task_copy.rs` alone, and that module's four doors by server.rs, each from its own message.
//!
//! Product code: every `.rs` under `crates/*/src` and `apps/desktop/src-tauri/src`, each up to its
//! top-level `#[cfg(test)]`, with `//` comments out.
//!
//! [`Call`]: kaava_supervisor::git::Call
//! [`TaskCall`]: kaava_supervisor::git::TaskCall
use std::path::{Path, PathBuf};

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            if p.file_name().is_some_and(|n| n != "tests") {
                walk(&p, out);
            }
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// Every product file: (path relative to the workspace, `/`-separated; its code without tests and
/// `//` comments).
fn product() -> Vec<(String, String)> {
    let root = workspace();
    let mut files = Vec::new();
    for e in std::fs::read_dir(root.join("crates")).unwrap().flatten() {
        walk(&e.path().join("src"), &mut files);
    }
    walk(&root.join("apps/desktop/src-tauri/src"), &mut files);
    files
        .into_iter()
        .map(|p| {
            let text = std::fs::read_to_string(&p).unwrap();
            let code = match text.find("\n#[cfg(test)]") {
                Some(i) => &text[..i],
                None => &text,
            };
            let code = code.lines().map(strip_comment).collect::<Vec<_>>().join("\n");
            (p.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/"), code)
        })
        .collect()
}

/// A line without its `//` comment (a `//` inside a string literal kept).
fn strip_comment(line: &str) -> &str {
    let b = line.as_bytes();
    let (mut i, mut in_str) = (0, false);
    while i < b.len() {
        match b[i] {
            b'\\' if in_str => i += 1,
            b'"' => in_str = !in_str,
            b'/' if !in_str && b.get(i + 1) == Some(&b'/') => return &line[..i],
            _ => {}
        }
        i += 1;
    }
    line
}

/// The plain string literals of `code` (`"…"` only; escapes as written).
fn literals(code: &str) -> Vec<String> {
    let mut out = Vec::new();
    let b = code.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\'' && i + 2 < b.len() && b[i + 2] == b'\'' {
            i += 3; // a char literal such as '"'
            continue;
        }
        if b[i] == b'"' {
            let start = i + 1;
            i += 1;
            while i < b.len() && b[i] != b'"' {
                if b[i] == b'\\' {
                    i += 1;
                }
                i += 1;
            }
            out.push(code[start..i.min(code.len())].to_owned());
        }
        i += 1;
    }
    out
}

/// `code` without its `.join("…")` calls (a path's parts).
fn without_joins(code: &str) -> String {
    let mut out = String::new();
    let mut rest = code;
    while let Some(i) = rest.find(".join(\"") {
        out.push_str(&rest[..i]);
        let after = &rest[i + 7..];
        rest = after.find("\")").map_or("", |j| &after[j + 2..]);
    }
    out.push_str(rest);
    out
}

/// The function each match of `needle` is in (the last `fn <name>` before it).
fn callers(code: &str, needle: &str) -> Vec<String> {
    code.match_indices(needle)
        .map(|(at, _)| {
            let before = &code[..at];
            before.rfind("fn ").map(|f| before[f + 3..].chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect()).unwrap_or_default()
        })
        .collect()
}

/// Every (file, enclosing fn) where `needle` is in product code.
fn uses(needle: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (rel, code) in product() {
        for f in callers(&code, needle) {
            out.push((rel.clone(), f));
        }
    }
    out.sort();
    out
}

const GIT_RS: &str = "crates/kaava-supervisor/src/git.rs";

/// git's subcommands (and the `lfs` and `hook` families) that change a repository, its config, its
/// hooks, its remotes or its worktree.
const WRITES: &[&str] = &[
    "init", "add", "commit", "config", "push", "fetch", "pull", "merge", "rebase", "reset", "checkout", "switch", "restore", "stash", "tag", "branch", "remote", "worktree", "gc", "maintenance", "clone", "rm", "mv", "apply", "am", "cherry-pick",
    "revert", "notes", "update-index", "update-ref", "symbolic-ref --set", "hook", "submodule", "lfs", "prune", "repack", "replace", "clean", "filter-branch", "fast-import", "bisect", "sparse-checkout", "commit-tree", "write-tree", "read-tree", "mktree",
];

const TASK_RS: &str = "crates/kaava-supervisor/src/task_copy.rs";
const SERVER_RS: &str = "crates/kaava-supervisor/src/server.rs";

/// The writes a task's copy needs, in `TaskCall::args`'s order: the two at a time are its two forms
/// (`worktree add` names `add` too).
const TASK_WRITES: &[&str] = &["add", "update-index", "update-index", "write-tree", "read-tree", "read-tree", "read-tree", "worktree", "add", "worktree", "update-ref", "update-ref", "update-ref", "apply", "apply"];

/// Never in git.rs nor task_copy.rs: an apply that half works, merges or stages; a commit; a remote.
const TASK_NEVER: &[&str] = &["--3way", "--reject", "--unsafe-paths", "--index", "--cached", "--no-verify", "--amend", "--hard", "commit", "merge", "stash", "push", "fetch", "pull", "config", "reset", "checkout", "clean"];

fn code_of(rel: &str) -> String {
    product().into_iter().find(|(r, _)| r == rel).unwrap_or_else(|| panic!("{rel} is not in the walk")).1 + "\n"
}

#[test]
fn the_scanner_sees_literals_and_callers() {
    assert_eq!(literals(r#"let a = "x"; let c = '"'; let b = "y \" z";"#), ["x", r#"y \" z"#]);
    assert_eq!(strip_comment(r#"let u = "https://x"; // "init""#), r#"let u = "https://x"; "#);
    assert_eq!(callers("fn a() { b(); }\nfn c() { b(); }", "b("), ["a", "c"]);
    assert_eq!(without_joins(r#"x.join("logs").join("stash"); y("add")"#), r#"x; y("add")"#);
    assert!(product().len() > 100);
}

/// The function `f`'s body in `code`: from its `needle` to the first line that is `end`.
fn body<'a>(code: &'a str, needle: &str, end: &str) -> &'a str {
    let from = &code[code.find(needle).unwrap_or_else(|| panic!("no {needle}"))..];
    &from[..from.find(end).unwrap_or_else(|| panic!("{needle} has no end"))]
}

/// The mutating subcommands named in the wrapper: `"init"`, once, in `INIT_ARGS`, and a task's copy's
/// own ([`TASK_WRITES`]), in `TaskCall::args`.
#[test]
fn the_wrappers_mutating_git_words_are_inits_and_a_copys() {
    let mut hits = Vec::new();
    for (rel, code) in product() {
        // A path's parts (`.join("stash")`: the stash reflog read as a file) are no git argument.
        let code = without_joins(&code);
        for lit in literals(&code) {
            let first = lit.split_whitespace().next().unwrap_or("").to_owned();
            if WRITES.contains(&lit.trim()) || (rel == GIT_RS && WRITES.contains(&first.as_str())) {
                hits.push((rel.clone(), lit));
            }
        }
    }
    // Words such as "add" are ordinary outside the wrapper; inside it, and as git's arguments
    // anywhere (only the wrapper may spawn git: S3), these are allowed.
    let in_wrapper: Vec<_> = hits.iter().filter(|(r, _)| r == GIT_RS).map(|(_, l)| l.as_str()).collect();
    assert_eq!(in_wrapper, [&["init"], TASK_WRITES].concat(), "git.rs names no other mutating git subcommand");
    let git = code_of(GIT_RS);
    let calls = body(&git, "impl TaskCall<'_> {", "\n    }\n");
    let in_calls: Vec<String> = literals(calls).into_iter().filter(|l| WRITES.contains(&l.as_str())).collect();
    assert_eq!(in_calls, TASK_WRITES, "a copy's writes are named in TaskCall::args only");
    // `worktree` only to add or remove one, `update-ref` only the ref that keeps its base, and a made branch.
    for w in [r#"&["worktree", "add", "#, r#"&["worktree", "remove", "--force"]"#, r#"&["update-ref", &task_keep(branch), tree]"#, r#"&["update-ref", "-d", &task_keep(branch)]"#, r#"&["update-ref", "-d", &format!("refs/heads/{branch}"), at]"#, r#"&["apply", "--check", "-"]"#, r#"&["apply", "-"]"#, r#"&["add", "-u"]"#] {
        assert!(calls.contains(w), "{w}");
    }
    for rel in [GIT_RS, TASK_RS] {
        for lit in literals(&without_joins(&code_of(rel))) {
            assert!(!TASK_NEVER.contains(&lit.trim()), "{rel}: {lit}");
        }
    }
    // Its command: the environment without git's variables, and the calls' own arguments only.
    let made = body(&git, "pub fn task_command", "\n}\n");
    assert!(made.contains(".env_clear()") && made.contains("is_git_var"), "the GIT_* scrub: {made}");
    assert!(made.contains(".args(SAFE).args(TASK_SAFE).args(args)") && made.matches(".args(").count() == 4 && made.contains("let args = call.args()?;") && !made.contains(".arg("), "{made}");
    let at = git.find("\"init\"").unwrap();
    assert!(git[..at].trim_end().ends_with("pub const INIT_ARGS: [&str; 1] = ["), "\"init\" is INIT_ARGS's one element");
    // And `init_command` hands git INIT_ARGS and nothing else: no `.arg(`, one `.args(INIT_ARGS)`.
    let body = &git[git.find("pub fn init_command").unwrap()..];
    let body = &body[..body.find("\n}\n").unwrap()];
    assert_eq!(body.matches(".args(").count(), 1, "{body}");
    assert!(body.contains(".args(INIT_ARGS)") && !body.contains(".arg("), "{body}");
    assert!(body.contains(".env_clear()") && body.contains("is_git_var"), "the GIT_* scrub: {body}");
    // Every subcommand of the read allow-list is a read (git.rs's own test holds each Call to it).
    for s in kaava_supervisor::git::SUBCOMMANDS {
        assert!(!WRITES.contains(&s), "{s}");
    }
}

/// A git process is made in git.rs in four functions only.
#[test]
fn git_processes_are_made_in_four_functions() {
    let git = code_of(GIT_RS);
    let mut made = callers(&git, "Command::new(");
    made.sort();
    assert_eq!(made, ["command", "git_exe", "init_command", "task_command"]);
    // Elsewhere: no process made from git's path (S3 holds the program's name as a literal; this
    // holds `Command::new(git_exe…)`, `Command::new(git)` and the like). git_exe() itself may be
    // asked elsewhere (is git installed; where its bash is).
    let mut spawners = Vec::new();
    for (rel, code) in product().into_iter().filter(|(r, _)| r != GIT_RS) {
        for (at, _) in code.match_indices("Command::new(") {
            let arg = &code[at + 13..];
            let arg = &arg[..arg.find(')').unwrap_or(arg.len())];
            if arg.to_ascii_lowercase().contains("git") {
                spawners.push(format!("{rel}: Command::new({arg})"));
            }
        }
    }
    assert!(spawners.is_empty(), "{spawners:?}");
}

/// A copy's git calls are reachable only through task_copy.rs, and its doors only from their messages.
#[test]
fn a_copys_git_is_reachable_only_from_the_task_messages() {
    let files = |needle: &str| {
        let mut f: Vec<String> = uses(needle).into_iter().map(|(rel, _)| rel).collect();
        f.dedup();
        f
    };
    // The definition's own enclosing fn is read as the one before it: count the callers by file and fn.
    let git = code_of(GIT_RS);
    assert_eq!(git.matches("task_command(").count(), 2, "its definition and task_run's call");
    assert!(body(&git, "pub fn task_run", "\n}\n").contains("task_command("));
    assert_eq!(files("task_command("), [GIT_RS]);
    assert_eq!(files("task_run("), [GIT_RS, TASK_RS]);
    assert_eq!(git.matches("task_run(").count(), 1, "git.rs only defines it");
    assert_eq!(files("TaskCall"), [GIT_RS, TASK_RS]);
    let server = code_of(SERVER_RS);
    for (door, times, message) in [("make", 1, "SpawnTask"), ("undo", 1, "SpawnTask"), ("look", 2, "TaskLook"), ("bring", 1, "TaskBring"), ("remove", 1, "TaskRemove"), ("work", 1, "Work")] {
        let needle = format!("task_copy::{door}(");
        assert_eq!(uses(&needle).into_iter().map(|(rel, _)| rel).collect::<Vec<_>>(), vec![SERVER_RS; times], "{needle}");
        let before = &server[..server.find(&needle).unwrap()];
        let arm = &before[before.rfind("            ClientMsg::").unwrap()..];
        assert!(arm.trim_start().starts_with(&format!("ClientMsg::{message} {{")), "{needle} in {}", arm.lines().next().unwrap());
    }
    // The second look is a phone's (`task_see`): by the desktop's number for a task, never a folder.
    assert_eq!(uses("task_copy::look(").into_iter().map(|(_, at)| at).collect::<Vec<_>>(), ["handle", "task_see"]);
    assert_eq!(uses("self.task_see(").len(), 1);
    let line = server[..server.find("self.task_see(").unwrap()].rsplit('\n').next().unwrap();
    assert_eq!(line.trim(), "ClientMsg::TaskSee { task } =>");
    let see = body(&server, "fn task_see(&self, id: u64)", "\n    }\n");
    assert!(see.find("phone_remote()").unwrap() < see.find("desk.copy_of(id)").unwrap() && see.find("desk.copy_of(id)").unwrap() < see.find("task_copy::look(").unwrap());
}

/// `git init` is reachable only from `project_create`, one caller at each step.
#[test]
fn git_init_is_reachable_only_from_project_create() {
    let one = |needle: &str, file: &str, f: &str| {
        let got = uses(needle);
        // The definition itself (`pub fn x(`) is not a call.
        let calls: Vec<_> = got.into_iter().filter(|(_, at)| !at.is_empty()).collect();
        assert_eq!(calls, [(file.to_owned(), f.to_owned())], "{needle}");
    };
    one("init_command(", GIT_RS, "init_with");
    one("init_with(", GIT_RS, "init_new_project");
    one("init_new_project(", "crates/kaava-supervisor/src/project_new.rs", "create");
    one("create_with(", "crates/kaava-supervisor/src/project_new.rs", "create");
    one("project_new::create(", "crates/kaava-supervisor/src/server.rs", "project_create");
    one(".project_create(", "crates/kaava-supervisor/src/server.rs", "handle");
    // And that call is the `ProjectCreate` arm's.
    let server = code_of("crates/kaava-supervisor/src/server.rs");
    let at = server.find("self.project_create(").unwrap();
    let line = server[..at].rsplit('\n').next().unwrap();
    assert!(line.contains("ClientMsg::ProjectCreate {"), "{line}");
}
