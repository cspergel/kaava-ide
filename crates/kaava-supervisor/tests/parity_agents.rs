//! The parity guard per adapter (the adapters plan, Task A4; P2), over the supervisor's own source,
//! beside `parity_claude.rs`: each adapter's resume and isolation flags are built only
//! in its own modules, listed in [`ALLOWED`]; no "continue the last one" form (`--continue`,
//! `--last`, `--all`, `latest`) and no `--session-id` is in any code at all (comments and tests
//! may name them), but for what the user typed being read ([`READS`]). Every adapter in the registry has its row, and what its `resume_args` and
//! `isolate_args` build is only its row's flags.
//!
//! Codex's (Task C4) are subcommand words, not flags: `resume` and `fork`, built only in
//! `agents/codex/resume.rs`. A word is looked for as a string made from its literal (`"resume".into()`
//! and the like), since the bare word is everywhere (a `"fork"` is compared in `usage/record.rs`).
use std::path::{Path, PathBuf};

use kaava_supervisor::agents::{ADAPTERS, ResumeMode};

/// Each adapter's flags, and the one module that may build each.
const ALLOWED: &[(&str, &[(&str, &str)])] = &[
    ("claude", &[("--resume", "agents/claude/resume.rs"), ("--fork-session", "agents/claude/resume.rs"), ("--worktree", "agents/claude/worktree.rs")]),
    ("codex", &[("resume", "agents/codex/resume.rs"), ("fork", "agents/codex/resume.rs")]),
    ("grok", &[("--resume", "agents/grok/resume.rs"), ("--fork", "agents/grok/resume.rs")]),
];

/// What the scan looks for of `arg`: a flag as itself; a word as an owned string made from its
/// literal.
fn needles(arg: &str) -> Vec<String> {
    if arg.starts_with('-') {
        vec![arg.to_owned()]
    } else {
        [".into()", ".to_string()", ".to_owned()"].iter().map(|m| format!("\"{arg}\"{m}")).chain([format!("String::from(\"{arg}\")")]).collect()
    }
}

/// In no code anywhere: D10 widened ("never continue the last one"), and no id chosen by Kaava.
const NEVER: &[&str] = &["--continue", "--last", "--all", "\"latest\"", "--session-id"];

/// The readers of these forms: an agent the **user** started with one is told by its arguments. Only a
/// comparison with it, whole, and only in these files: it is never built, there or anywhere.
const READS: &[(&str, &[&str])] = &[
    ("agents/codex/typed.rs", &["|a| a == \"--last\"", "|a| a == \"--all\""]),
    ("agents/grok/typed.rs", &["|a| a == \"--resume\"", "|a| a == \"--fork\"", "|a| a == \"--fork-session\"", "|a| a == \"--continue\"", "|a| a == \"--session-id\""]),
];

/// Whether `line` holds `needle` whole: `--fork` is not in `--fork-session`.
fn holds(line: &str, needle: &str) -> bool {
    line.match_indices(needle).any(|(i, _)| !needle.starts_with('-') || !line[i + needle.len()..].starts_with(|c: char| c == '-' || c.is_alphanumeric()))
}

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

/// The code of a source file: its lines without comments, and without its `#[cfg(test)] mod`
/// (as `parity_claude.rs` reads it).
fn code(text: &str) -> Vec<String> {
    let body = text.split("#[cfg(test)]\nmod ").next().unwrap_or(text);
    body.lines().map(|l| l.split("//").next().unwrap_or("").to_owned()).collect()
}

/// What the guard finds in file `rel`'s `text`: each flag outside its module, each `NEVER` form.
fn scan(rel: &str, text: &str) -> Vec<String> {
    let mut found = Vec::new();
    for (n, line) in code(text).iter().enumerate() {
        let line = READS.iter().filter(|(file, _)| rel == *file).flat_map(|(_, reads)| *reads).fold(line.clone(), |l, r| l.replace(r, ""));
        let flags: std::collections::BTreeSet<&str> = ALLOWED.iter().flat_map(|(_, flags)| *flags).map(|(flag, _)| *flag).collect();
        for flag in flags {
            // Two agents may have a flag of one name: each in its own module.
            let its_module = ALLOWED.iter().flat_map(|(_, flags)| *flags).any(|(f, module)| *f == flag && rel == *module);
            if needles(flag).iter().any(|w| holds(&line, w)) && !its_module {
                found.push(format!("{rel}:{}: {flag}", n + 1));
            }
        }
        for never in NEVER {
            if line.contains(never) {
                found.push(format!("{rel}:{}: {never}", n + 1));
            }
        }
    }
    found
}

#[test]
fn each_adapters_flags_are_built_in_its_own_modules_and_no_continue_form_anywhere() {
    let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    sources(&src, &mut files);
    assert!(files.len() > 20, "the walk found {} files", files.len());
    let mut found = Vec::new();
    for f in &files {
        let rel = f.strip_prefix(&src).unwrap().to_string_lossy().replace('\\', "/");
        found.extend(scan(&rel, &std::fs::read_to_string(f).unwrap()));
    }
    assert!(found.is_empty(), "{found:#?}");
    // The guard looks at something: each allowed flag is in its module's code.
    for (_, flags) in ALLOWED {
        for (flag, module) in *flags {
            let text = std::fs::read_to_string(src.join(module)).unwrap();
            assert!(code(&text).iter().any(|l| l.contains(&format!("\"{flag}\""))), "{module} builds no {flag}: the guard looks at nothing");
            if !flag.starts_with('-') {
                assert!(code(&text).iter().any(|l| needles(flag).iter().any(|w| l.contains(w.as_str()))), "{module} builds no {flag} the scan would see");
            }
        }
    }
}

#[test]
fn every_adapter_has_its_row_and_builds_only_its_rows_flags() {
    for a in ADAPTERS {
        let row = ALLOWED.iter().find(|(id, _)| *id == a.id()).unwrap_or_else(|| panic!("no parity row for adapter {}", a.id()));
        let flags: Vec<&str> = row.1.iter().map(|(f, _)| *f).collect();
        let conv = "475f712f-ca6b-429a-b5e9-acf779222fa9";
        let built: Vec<Vec<String>> = [ResumeMode::Resume, ResumeMode::Fork, ResumeMode::Choose].into_iter().filter_map(|m| a.resume_args(m, conv)).chain(a.isolate_args("kaava-s01-x")).collect();
        for args in &built {
            for arg in args.iter().filter(|s| s.starts_with('-')) {
                assert!(flags.contains(&arg.as_str()), "{}: {arg} is not in its row", a.id());
            }
            // Every other argument is the conversation's id, the isolated session's name, or a word
            // in its row (Codex's subcommands).
            for arg in args.iter().filter(|s| !s.starts_with('-')) {
                assert!(arg == conv || arg == "kaava-s01-x" || flags.contains(&arg.as_str()), "{}: {arg} is not in its row", a.id());
            }
            for never in NEVER {
                assert!(!args.iter().any(|s| s.contains(never.trim_matches('"'))), "{}: {args:?}", a.id());
            }
        }
    }
}

/// The guard fails on what it is for: a flag built outside its module, a `--last` or a `latest`
/// in code; and not on a comment or a test.
#[test]
fn the_guard_catches_a_continue_form_and_a_stray_flag() {
    assert_eq!(scan("session.rs", "let a = [\"resume\", \"--last\"];").len(), 1);
    assert_eq!(scan("session.rs", "let a = [\"--resume\", \"latest\"];").len(), 2, "a stray --resume and a latest");
    assert_eq!(scan("agents/claude/resume.rs", "vec![\"--resume\".into(), id.into()]").len(), 0, "its own module");
    assert!(scan("session.rs", "// --last\nlet latest = 1;\n#[cfg(test)]\nmod t { \"--continue\" }").is_empty(), "a comment, a name and a test are not code");
    // What the user typed may be read, in one file; it is built nowhere, there neither.
    assert!(scan("agents/codex/typed.rs", "if rest.iter().any(|a| a == \"--last\") {}").is_empty());
    assert_eq!(scan("session.rs", "if rest.iter().any(|a| a == \"--last\") {}").len(), 1);
    assert_eq!(scan("agents/codex/typed.rs", "if x.any(|a| a == \"--last\") { args.push(\"--last\".into()) }").len(), 1);
    // Grok's: a flag of Claude's name, in its own module; what it reads is only compared with.
    assert!(scan("agents/grok/resume.rs", "vec![\"--resume\".into(), id.into()]").is_empty());
    assert_eq!(scan("agents/grok/resume.rs", "vec![\"--fork-session\".into()]").len(), 1, "not in its row");
    assert_eq!(scan("session.rs", "vec![\"--fork\".into(), id]").len(), 1);
    assert!(scan("agents/grok/typed.rs", "at(&|a| a == \"--continue\")").is_empty());
    assert_eq!(scan("agents/grok/typed.rs", "args.push(\"--resume\".into())").len(), 1);
    assert_eq!(scan("agents/grok/adapter.rs", "at(&|a| a == \"--continue\")").len(), 1);
    // Codex's words: built only in its resume.rs; a comparison with the bare word is no build.
    assert_eq!(scan("session.rs", "let a = vec![\"resume\".into(), id];").len(), 1);
    assert_eq!(scan("programs.rs", "args.push(String::from(\"fork\"));").len(), 1);
    assert_eq!(scan("agents/codex/resume.rs", "vec![\"fork\".into(), id.into()]").len(), 0, "its own module");
    assert!(scan("usage/record.rs", "d.via.as_deref() == Some(\"fork\")").is_empty());
}

/// The ACP row (the ACP plan's hard rules; AA6): an ACP agent's arguments (`acp`, `--acp`,
/// `--experimental-skills`) are written only in `agents/acp/launch.rs`, as literals; nowhere else in
/// code. The ACP adapter is not in the terminal tabs' registry, so it has no row above; and its seam
/// builds no resume and no isolation argument (resume is a protocol call by id).
#[test]
fn acp_arguments_are_built_only_in_acp_launch() {
    let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    sources(&src, &mut files);
    let words = ["\"acp\"", "\"--acp\"", "\"--experimental-skills\""];
    let mut found = Vec::new();
    for f in &files {
        let rel = f.strip_prefix(&src).unwrap().to_string_lossy().replace('\\', "/");
        for (n, line) in code(&std::fs::read_to_string(f).unwrap()).iter().enumerate() {
            if words.iter().any(|w| line.contains(w)) && rel != "agents/acp/launch.rs" {
                found.push(format!("{rel}:{}", n + 1));
            }
        }
    }
    assert!(found.is_empty(), "{found:#?}");
    let launch = std::fs::read_to_string(src.join("agents/acp/launch.rs")).unwrap();
    for w in words {
        assert!(code(&launch).iter().any(|l| l.contains(w)), "launch.rs builds no {w}: the guard looks at nothing");
    }
    for a in kaava_supervisor::agents::acp::ACP_ADAPTERS.iter() {
        use kaava_supervisor::agents::Adapter;
        assert!([ResumeMode::Resume, ResumeMode::Fork, ResumeMode::Choose].into_iter().all(|m| a.resume_args(m, "x").is_none()) && a.isolate_args("x").is_none(), "{}", a.id());
        assert!(!ADAPTERS.iter().any(|t| t.id() == a.id()), "{} is no terminal adapter", a.id());
    }
}
