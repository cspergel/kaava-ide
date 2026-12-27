//! The static repo-safety checks (docs/research/2026-11-24-repo-safety.md; harness and results in
//! docs/plans/2026-11-26-repo-safety-harness.md), run with `cargo test`:
//! - S3's grep: no product code outside the git wrapper names the git program in a string literal
//!   (`"git"`, `"git.exe"`, a path ending in one, or `"git <args>"`). The wrapper is
//!   `crates/kaava-supervisor/src/git.rs` (and `src/git/`), or `KAAVA_GIT_WRAPPER`.
//! - S7: no elevation, Defender, registry or `fsutil` call in product code.
//!
//! Product code: `crates/*/src`, `crates/*/build.rs`, `apps/desktop/src-tauri/src` and its
//! `build.rs`. Comments are skipped, and so is test code (`tests/` folders and everything after a
//! top-level `#[cfg(test)]`). `scripts/repo-safety/harness.py static` runs the same checks over
//! the TypeScript too.
use std::path::{Path, PathBuf};

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
}

fn wrapper() -> String {
    std::env::var("KAAVA_GIT_WRAPPER").unwrap_or_else(|_| "crates/kaava-supervisor/src/git.rs".into()).replace('\\', "/")
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            if p.file_name().is_some_and(|n| n == "tests") {
                continue;
            }
            rust_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// Every product Rust file, as (path relative to the workspace with `/`, contents).
fn product_sources() -> Vec<(String, String)> {
    let root = workspace();
    let mut files = Vec::new();
    for e in std::fs::read_dir(root.join("crates")).unwrap().flatten() {
        rust_files(&e.path().join("src"), &mut files);
        files.push(e.path().join("build.rs"));
    }
    rust_files(&root.join("apps/desktop/src-tauri/src"), &mut files);
    files.push(root.join("apps/desktop/src-tauri/build.rs"));
    files
        .into_iter()
        .filter(|p| p.is_file())
        .map(|p| {
            let rel = p.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
            (rel, std::fs::read_to_string(&p).unwrap())
        })
        .collect()
}

/// The code before a top-level `#[cfg(test)]`, without comments, and its string literals with their
/// line numbers (escapes left as written, except `\\`).
fn scan(src: &str) -> (String, Vec<(usize, String)>) {
    let src = match src.find("\n#[cfg(test)]") {
        Some(i) => &src[..i],
        None if src.starts_with("#[cfg(test)]") => "",
        None => src,
    };
    let b: Vec<char> = src.chars().collect();
    let (mut code, mut lits, mut line, mut i) = (String::new(), Vec::new(), 1usize, 0usize);
    let at = |i: usize, s: &str| s.chars().enumerate().all(|(k, c)| b.get(i + k) == Some(&c));
    while i < b.len() {
        let c = b[i];
        if c == '\n' {
            line += 1;
            code.push(c);
            i += 1;
        } else if at(i, "//") {
            while i < b.len() && b[i] != '\n' {
                i += 1;
            }
        } else if at(i, "/*") {
            let mut depth = 1;
            i += 2;
            while i < b.len() && depth > 0 {
                if at(i, "/*") {
                    depth += 1;
                    i += 2;
                } else if at(i, "*/") {
                    depth -= 1;
                    i += 2;
                } else {
                    line += usize::from(b[i] == '\n');
                    i += 1;
                }
            }
        } else if let Some((hashes, start)) = raw_string_start(&b, i) {
            let close: String = std::iter::once('"').chain(std::iter::repeat_n('#', hashes)).collect();
            let mut end = start;
            while end < b.len() && !at(end, &close) {
                end += 1;
            }
            let lit: String = b[start..end.min(b.len())].iter().collect();
            lits.push((line, lit.clone()));
            line += lit.matches('\n').count();
            code.push('"');
            code.push_str(&lit);
            code.push('"');
            i = end + close.chars().count();
        } else if c == '"' || (at(i, "b\"") && (i == 0 || !b[i - 1].is_alphanumeric())) {
            i += if c == '"' { 1 } else { 2 };
            let (start_line, mut lit) = (line, String::new());
            while i < b.len() && b[i] != '"' {
                if b[i] == '\\' && i + 1 < b.len() {
                    if b[i + 1] == '\\' {
                        lit.push('\\');
                    } else {
                        lit.push(b[i]);
                        lit.push(b[i + 1]);
                    }
                    line += usize::from(b[i + 1] == '\n');
                    i += 2;
                    continue;
                }
                line += usize::from(b[i] == '\n');
                lit.push(b[i]);
                i += 1;
            }
            i += 1;
            lits.push((start_line, lit.clone()));
            code.push('"');
            code.push_str(&lit);
            code.push('"');
        } else if c == '\'' && b.get(i + 2) == Some(&'\'') && b.get(i + 1) != Some(&'\\') {
            code.extend(&b[i..i + 3]);
            i += 3;
        } else if c == '\'' && b.get(i + 1) == Some(&'\\') {
            // An escaped char literal such as '\'' or '\n'.
            let mut j = i + 3;
            while j < b.len() && b[j] != '\'' {
                j += 1;
            }
            i = j + 1;
        } else {
            code.push(c);
            i += 1;
        }
    }
    (code, lits)
}

/// At a raw string (`r"`, `r#"`, `br#"`), its number of `#` and the index of its first character.
fn raw_string_start(b: &[char], i: usize) -> Option<(usize, usize)> {
    if i > 0 && (b[i - 1].is_alphanumeric() || b[i - 1] == '_') {
        return None;
    }
    let mut j = match (b.get(i), b.get(i + 1)) {
        (Some('r'), _) => i + 1,
        (Some('b'), Some('r')) => i + 2,
        _ => return None,
    };
    let mut hashes = 0;
    while b.get(j) == Some(&'#') {
        hashes += 1;
        j += 1;
    }
    (b.get(j) == Some(&'"')).then_some((hashes, j + 1))
}

/// Whether a string literal names the git program: `git.exe` in any case, the bare word only in lower
/// case (as code spells a program), so a label such as "Git" is not a spawn.
fn names_git(lit: &str) -> bool {
    let t = lit.trim();
    if t.to_ascii_lowercase().ends_with("\\git.exe") || t.to_ascii_lowercase().ends_with("/git.exe") {
        return true;
    }
    let first = t.split_whitespace().next().unwrap_or("");
    let base = first.rsplit(['\\', '/']).next().unwrap_or("");
    base == "git" || base.eq_ignore_ascii_case("git.exe")
}

fn is_wrapper(rel: &str, wrapper: &str) -> bool {
    let stem = wrapper.strip_suffix(".rs").unwrap_or(wrapper);
    rel == wrapper || rel.starts_with(&format!("{stem}/"))
}

#[test]
fn s3_the_scanner_finds_spawns_and_skips_comments_and_tests() {
    let src = "fn a() { Command::new(\"git\"); }\n// Command::new(\"git\")\n/* \"git\" /* nested */ */\n\
               fn b() { let _ = r#\"C:\\Program Files\\Git\\mingw64\\bin\\git.exe\"#; let c = '\"'; let d: &'static str = \"git status\"; }\n\
               #[cfg(test)]\nmod tests { fn t() { Command::new(\"git\"); } }\n";
    let hits: Vec<(usize, String)> = scan(src).1.into_iter().filter(|(_, l)| names_git(l)).collect();
    assert_eq!(
        hits,
        vec![(1, "git".into()), (4, r"C:\Program Files\Git\mingw64\bin\git.exe".into()), (4, "git status".into())]
    );
    for no in [".git", "gitdir:", "git-lfs", "a git repository", "MERGE_HEAD", "digit", "", "Git", "Git status"] {
        assert!(!names_git(no), "{no}");
    }
    assert!(is_wrapper("crates/kaava-supervisor/src/git/status.rs", "crates/kaava-supervisor/src/git.rs"));
    assert!(!is_wrapper("crates/kaava-supervisor/src/gitx.rs", "crates/kaava-supervisor/src/git.rs"));
}

/// Lists of words that name git and start nothing: the file, the list's declaration (it ends at the
/// first `];`), the literals in it (each once), and why. The same words anywhere else in the file,
/// or another git literal in the list, are hits. `scripts/repo-safety/rs_static.py` has the same.
const S3_WORDS: &[(&str, &str, &[&str], &str)] = &[
    ("crates/kaava-ipc/src/label.rs", "const TOOLS: &[&str] = &[", &["git"], "programs whose subcommand a tab's label shows; the line is read, never run"),
    (
        "crates/kaava-supervisor/src/agents/claude/cards.rs",
        "const WRITERS: [&str; 32] = [",
        &["git apply", "git checkout", "git restore", "git stash", "git reset", "git merge", "git rebase", "git pull", "git cherry-pick", "git revert"],
        "commands of an agent that may change files, looked for in what it ran",
    ),
];

/// The string literals of `rel` that name git, [`S3_WORDS`] left out; and its words that are gone.
fn s3_hits(rel: &str, text: &str) -> Vec<String> {
    let mut hits: Vec<(usize, String)> = scan(text).1.into_iter().filter(|(_, l)| names_git(l)).collect();
    let mut gone = Vec::new();
    for (_, decl, words, _) in S3_WORDS.iter().filter(|w| w.0 == rel) {
        let lines: Vec<&str> = text.lines().collect();
        let first = lines.iter().position(|l| l.trim() == *decl).map_or(usize::MAX, |i| i + 1);
        let last = lines.iter().enumerate().skip(first).find(|(_, l)| l.contains("];")).map_or(0, |(i, _)| i + 1);
        for w in *words {
            match hits.iter().position(|(n, l)| (first..=last).contains(n) && l == w) {
                Some(i) => drop(hits.remove(i)),
                None => gone.push(format!("{rel}: \"{w}\" is no longer in `{decl}` (take it off S3_WORDS)")),
            }
        }
    }
    hits.into_iter().map(|(n, l)| format!("{rel}:{n}: \"{l}\"")).chain(gone).collect()
}

/// A list of words excuses itself alone: a spawn beside it, a new
/// git word in it, and the same list in another file are each found.
#[test]
fn s3_a_list_of_words_excuses_nothing_else() {
    for (rel, decl, words, _) in S3_WORDS {
        let list = |more: &str| format!("{decl}\n    {}{more},\n];\n", words.iter().map(|w| format!("\"{w}\"")).collect::<Vec<_>>().join(", "));
        let spawn = format!("fn f() {{ Command::new(\"{}\"); }}\n", words[0]);
        assert!(s3_hits(rel, &list("")).is_empty(), "{:?}", s3_hits(rel, &list("")));
        for bad in [list("") + &spawn, spawn.clone() + &list(""), list(", \"git push\""), list(&format!(", \"{}\"", words[0])), spawn.clone()] {
            assert!(!s3_hits(rel, &bad).is_empty(), "{bad}");
        }
        assert_eq!(s3_hits("crates/kaava-supervisor/src/session.rs", &list("")).len(), words.len());
    }
}

#[test]
fn s3_no_git_spawn_outside_the_wrapper() {
    let wrapper = wrapper();
    let sources = product_sources();
    assert!(sources.len() > 20, "the source walk found only {} files", sources.len());
    let mut hits = Vec::new();
    for (rel, ..) in S3_WORDS {
        assert!(sources.iter().any(|(f, _)| f == rel), "{rel} was not walked");
    }
    for (rel, text) in &sources {
        if is_wrapper(rel, &wrapper) {
            continue;
        }
        hits.extend(s3_hits(rel, text));
    }
    assert!(hits.is_empty(), "git named outside {wrapper} (only the wrapper may spawn git, N3):\n{}", hits.join("\n"));
}

/// N8's calls, matched case-insensitively in code outside comments.
const S7_TOKENS: &[&str] = &[
    "Add-MpPreference",
    "Set-MpPreference",
    "Remove-MpPreference",
    "reg add",
    "reg delete",
    "reg import",
    "reg.exe",
    "fsutil",
    "New-ItemProperty",
    "Set-ItemProperty",
    "RegSetValue",
    "RegSetKeyValue",
    "RegCreateKey",
    "RegDeleteKey",
    "RegDeleteValue",
    "SHSetValue",
    "runas",
    "requireAdministrator",
    "highestAvailable",
];

#[test]
fn s7_no_elevation_security_or_registry_calls() {
    let mut hits = Vec::new();
    for (rel, text) in product_sources() {
        let code = scan(&text).0.to_ascii_lowercase();
        for t in S7_TOKENS {
            if let Some(i) = code.find(&t.to_ascii_lowercase()) {
                hits.push(format!("{rel}:{}: {t}", code[..i].matches('\n').count() + 1));
            }
        }
    }
    assert!(hits.is_empty(), "N8: Kaava only shows such commands for the user to run:\n{}", hits.join("\n"));
}
