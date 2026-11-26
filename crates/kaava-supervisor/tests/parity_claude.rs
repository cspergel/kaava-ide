//! The parity guard (Phase 1 plan, Task 11, E14), over the supervisor's own source: `--resume`
//! and `--fork-session` are built in `agents/claude/resume.rs` only, `--worktree` (an isolated
//! session's) in `agents/claude/worktree.rs` only, and `--continue` and
//! `--session-id` are in no code at all (comments may name them). A Claude tab otherwise runs
//! with no argument and the user's own environment (`claude_link_e2e.rs` checks the argv and the
//! environment's hash live). And git is run from `git.rs` only (Task 12).
use std::path::{Path, PathBuf};

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            sources(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// The code of a source file: its lines without comments, and without its `#[cfg(test)] mod`.
/// A `#[cfg(test)]` on anything else is code all the same: a test-only helper fn or field higher
/// up (session.rs has some) must not hide the rest of the file.
fn code(text: &str) -> Vec<String> {
    let body = text.split("#[cfg(test)]\nmod ").next().unwrap_or(text);
    body.lines().map(|l| l.split("//").next().unwrap_or("").to_owned()).collect()
}

#[test]
fn resume_flags_are_built_in_one_place_and_continue_nowhere() {
    let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    sources(&src, &mut files);
    assert!(files.len() > 20, "the walk found {} files", files.len());
    let mut found = Vec::new();
    for f in &files {
        let rel = f.strip_prefix(&src).unwrap().to_string_lossy().replace('\\', "/");
        for (n, line) in code(&std::fs::read_to_string(f).unwrap()).iter().enumerate() {
            for flag in ["--resume", "--fork-session"] {
                if line.contains(flag) && rel != "agents/claude/resume.rs" {
                    found.push(format!("{rel}:{}: {flag}", n + 1));
                }
            }
            // The one flag an isolated session adds (the user's own "New isolated session").
            if line.contains("--worktree") && rel != "agents/claude/worktree.rs" {
                found.push(format!("{rel}:{}: --worktree", n + 1));
            }
            for flag in ["--continue", "--session-id"] {
                if line.contains(flag) {
                    found.push(format!("{rel}:{}: {flag}", n + 1));
                }
            }
            // Task 12: git runs only from git.rs, read-only.
            if rel != "git.rs" && (line.contains("Command::new(\"git") || line.contains("git.exe")) {
                found.push(format!("{rel}:{}: a git process outside git.rs", n + 1));
            }
        }
    }
    assert!(found.is_empty(), "{found:#?}");
    let resume = std::fs::read_to_string(src.join("agents/claude/resume.rs")).unwrap();
    assert!(code(&resume).iter().any(|l| l.contains("--fork-session")), "the guard looks at nothing");
    let worktree = std::fs::read_to_string(src.join("agents/claude/worktree.rs")).unwrap();
    assert!(code(&worktree).iter().any(|l| l.contains("\"--worktree\"")), "the guard looks at nothing");
    let git = std::fs::read_to_string(src.join("git.rs")).unwrap();
    assert!(code(&git).iter().any(|l| l.contains("Command::new(\"git")), "the guard looks at nothing");
}

#[test]
fn the_scan_sees_code_and_skips_comments_and_tests() {
    let lines = code("let a = \"--continue\"; // --session-id\n/// --resume\n#[cfg(test)]\nfn helper() { \"--continue\" }\n#[cfg(test)]\nmod t { \"--fork-session\" }");
    assert_eq!(lines.iter().filter(|l| l.contains("--continue")).count(), 2, "a test-only function before the tests module is still read");
    assert!(!lines.iter().any(|l| l.contains("--session-id") || l.contains("--resume") || l.contains("--fork-session")));
    // A test-only helper above the code does not end the scan.
    let lines = code("#[cfg(test)]\nfn helper() {}\nlet b = \"--worktree\";\n#[cfg(test)]\nmod tests {}");
    assert!(lines.iter().any(|l| l.contains("--worktree")), "{lines:?}");
}
