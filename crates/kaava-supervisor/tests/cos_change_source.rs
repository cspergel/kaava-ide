//! The change requests' and mockups' source gates (docs/plans/2026-11-29-change-requests-and-mockups.md,
//! §6), over the non-test code of `src/mockups/` (the readers in `src/cos/` are held by
//! `cos_source.rs`, which covers `changes.rs`, `specrev.rs` and `look.rs` too):
//! - CM1: nothing types into a tab or composes;
//! - CM2: every write is in Kaava's data folder: a line that writes, creates, moves or removes a
//!   file names the data folder's paths (the inbox's and captures' folders, a work folder in
//!   them), never the project, its Chief of Staff folder or a read root;
//! - CM3: no git; the one process is Capture's Edge.

use std::path::{Path, PathBuf};

fn sources() -> Vec<(PathBuf, String)> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("mockups");
    let mut out = Vec::new();
    for e in std::fs::read_dir(&dir).unwrap().flatten() {
        let p = e.path();
        if p.extension().is_some_and(|x| x == "rs") {
            let text = std::fs::read_to_string(&p).unwrap();
            let code = text.split("#[cfg(test)]").next().unwrap_or_default();
            out.push((p, code.lines().map(|l| l.split("//").next().unwrap_or_default()).collect::<Vec<_>>().join("\n")));
        }
    }
    assert_eq!(out.len(), 4, "mod.rs, image.rs, inbox.rs, capture.rs");
    out
}

#[test]
fn cm1_nothing_types() {
    for (p, c) in sources() {
        for word in ["send_input", "compose(", "compose::", ".input(", "write_input", "ClientMsg::Input", "ClientMsg::Compose", "type_checked"] {
            assert!(!c.contains(word), "{}: {word}", p.display());
        }
    }
}

#[test]
fn cm2_every_write_is_in_kaavas_data_folder() {
    let writes = ["fs::write", "File::create", "OpenOptions", "create_dir", "remove_file", "remove_dir", "fs::rename", "fs::copy", ".write_all(", "hard_link", "set_len"];
    let mut seen = 0;
    for (p, c) in sources() {
        for line in c.lines() {
            if !writes.iter().any(|w| line.contains(w)) {
                continue;
            }
            seen += 1;
            for never in ["project", "read_root", "worktree", "root.join", "folder: &str"] {
                assert!(!line.contains(never), "{}: a write that names {never}: {line}", p.display());
            }
            // The paths a write may take: the inbox's or captures' folder, a file or work folder in
            // them, or a path checked to be under them first (`delete_file`, `remove_capture_file`).
            let ok = ["dir", "path", "part", "&work", "&profile", "&sp", "p)", "(p", "data.join"];
            assert!(ok.iter().any(|o| line.contains(o)), "{}: a write to an unnamed path: {line}", p.display());
        }
        // Each delete of a row's path is checked to be under the data folder first.
        if c.contains("remove_file(p)") {
            assert!(c.contains("starts_with(self.data.join(INBOX_DIR))") || c.contains("starts_with(d.join(CAPTURES_DIR))") || c.contains("starts_with(data.join(INBOX_DIR))"), "{}", p.display());
        }
    }
    assert!(seen >= 6, "the walk saw only {seen} writes");
    // The folders are the data folder's own.
    let m = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("mockups").join("mod.rs")).unwrap();
    assert!(m.contains("data.join(which).join(project_dir(project))") && m.contains("pub const INBOX_DIR: &str = \"inbox\";") && m.contains("pub const CAPTURES_DIR: &str = \"captures\";"));
}

#[test]
fn cm3_no_git_and_one_process() {
    let mut procs = Vec::new();
    for (p, c) in sources() {
        assert!(!c.contains("git::") && !c.contains("\"git"), "{}: git", p.display());
        for (i, _) in c.match_indices("Command::new(") {
            procs.push((p.file_name().unwrap().to_string_lossy().into_owned(), c[i..].chars().take(24).collect::<String>()));
        }
    }
    assert_eq!(procs, [("capture.rs".to_owned(), "Command::new(edge);\n    ".chars().take(24).collect::<String>())], "{procs:?}");
}
