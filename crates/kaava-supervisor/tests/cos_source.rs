//! The Chief of Staff's source gates (docs/plans/2026-11-28-chief-of-staff-teams.md, §6): CS1 (the
//! readers never type into a tab, and name no `/model` or `/effort`), CS2 (they write nothing: no
//! file is created, written, moved or removed by `src/cos/`), CS3 (their git is git.rs's two
//! read-only plumbing calls, nothing else). Each over the non-test code of `src/cos/` (a file up to
//! its `#[cfg(test)]`, `tests.rs` and `change_tests.rs` left out), so a later change that types or
//! writes fails here.

use std::path::{Path, PathBuf};

fn sources() -> Vec<(PathBuf, String)> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("cos");
    let mut out = Vec::new();
    for e in std::fs::read_dir(&dir).unwrap().flatten() {
        let p = e.path();
        if p.extension().is_some_and(|x| x == "rs") && p.file_name().is_some_and(|n| n != "tests.rs" && n != "change_tests.rs") {
            let text = std::fs::read_to_string(&p).unwrap();
            let code = text.split("#[cfg(test)]").next().unwrap_or_default().to_owned();
            out.push((p, code));
        }
    }
    assert!(out.len() >= 7, "the readers' files: {}", out.len());
    out
}

/// Comments out: a line's text before `//`.
fn code_lines(code: &str) -> String {
    code.lines().map(|l| l.split("//").next().unwrap_or_default()).collect::<Vec<_>>().join("\n")
}

/// CS1: no typing, no composing, no input to a session; no slash command in a string.
#[test]
fn the_readers_never_type() {
    for (p, code) in sources() {
        let c = code_lines(&code);
        for word in ["type_checked", "send_input", "compose(", "compose::", ".input(", "write_input", "ClientMsg::Input", "ClientMsg::Compose", "\"/model", "\"/effort", "\"/goal"] {
            assert!(!c.contains(word), "{}: {word}", p.display());
        }
    }
}

/// CS2: nothing written: no file opened for writing, created, renamed or removed (state.db's rows
/// are written by `state/cos.rs`, through the store, never here).
#[test]
fn the_readers_write_nothing() {
    for (p, code) in sources() {
        let c = code_lines(&code);
        for word in ["fs::write", "File::create", "OpenOptions", "create_dir", "remove_file", "remove_dir", "fs::rename", "fs::copy", "set_permissions", ".write_all(", "hard_link"] {
            assert!(!c.contains(word), "{}: {word}", p.display());
        }
    }
}

/// CS3: git only through git.rs's `ahead` and `tree_diff_names` (and HEAD read from the files);
/// no process of their own.
#[test]
fn the_readers_git_is_two_plumbing_reads() {
    for (p, code) in sources() {
        let c = code_lines(&code);
        for word in ["Command::new", "std::process", "git::read(", "git::output(", "Call::"] {
            assert!(!c.contains(word), "{}: {word}", p.display());
        }
        for (i, _) in c.match_indices("crate::git::") {
            let rest = &c[i + "crate::git::".len()..];
            assert!(["ahead(", "tree_diff_names(", "plain_ref(", "plain_path("].iter().any(|ok| rest.starts_with(ok)), "{}: crate::git::{}", p.display(), &rest[..rest.len().min(30)]);
        }
    }
}
