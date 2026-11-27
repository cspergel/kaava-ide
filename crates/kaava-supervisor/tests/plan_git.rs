//! The Build Map's git reads against real repositories (the controller plan, M2.6 and M2.7; C17's
//! read-only half): the plan file's history and its old versions (`Call::PathLog`, `Call::Blobs`)
//! and one commit's files (`Call::CommitNumstat`), each leaving `.git` exactly as it was, with the
//! index made stale first (S1p's trap: a porcelain diff would rewrite it).
mod scratch_git;

use kaava_supervisor::git;
use scratch_git::{Repo, changes, snapshot};

const PLAN: &str = "docs/BUILD-PLAN.md";

#[test]
fn the_plan_file_history_and_a_commits_files_are_read_and_nothing_written() {
    let r = Repo::new(&[(PLAN, b"one\n"), ("src/a.rs", b"fn a() {}\n")]);
    r.write(PLAN, b"two\nlines\n");
    r.write("other.txt", b"x\n");
    r.commit("second");
    r.write("src/a.rs", b"fn a() { 1 }\n");
    r.commit("not the plan");
    r.touch(&[PLAN, "src/a.rs", "other.txt"]);
    let before = snapshot(&r.git_dir());

    let log = git::path_log(&r.path, PLAN, 50).expect("a history");
    assert_eq!(log.len(), 2, "only the commits that changed the plan file: {log:?}");
    assert!(log[0].at >= log[1].at);
    let ids: Vec<String> = log.iter().filter_map(|c| c.blob.clone()).collect();
    assert_eq!(ids.len(), 2);
    let got = git::blobs(&r.path, &ids, 1 << 20).expect("the blobs");
    assert_eq!((got[&ids[0]].as_slice(), got[&ids[1]].as_slice()), (&b"two\nlines\n"[..], &b"one\n"[..]));
    // The cap: a blob over it is not returned (the plan's 1 MB a version).
    assert!(!git::blobs(&r.path, &ids, 4).unwrap().contains_key(&ids[0]));
    // Only full ids are asked for.
    let spawns = git::spawns();
    assert!(git::blobs(&r.path, &["HEAD".into(), "--batch-all-objects".into()], 1 << 20).unwrap().is_empty());
    assert_eq!(git::spawns(), spawns, "git asked for what is no object id");

    let mut files: Vec<(String, Option<u32>, Option<u32>)> = git::commit_numstat(&r.path, &log[0].rev).unwrap().into_iter().map(|f| (f.path, f.added, f.removed)).collect();
    files.sort();
    assert_eq!(files, [(PLAN.to_owned(), Some(2), Some(1)), ("other.txt".to_owned(), Some(1), Some(0))]);
    assert_eq!(git::commit_numstat(&r.path, &log[1].rev).unwrap().len(), 2, "the root commit's files (--root)");

    // From a folder under the repository's root, the path is the folder's own.
    let sub = r.path.join("src");
    assert!(git::path_log(&sub, "a.rs", 50).unwrap().len() == 2);

    assert_eq!(changes(&before, &snapshot(&r.git_dir())), Vec::<String>::new(), ".git changed");
    assert_eq!(std::fs::read(r.path.join(PLAN)).unwrap(), b"two\nlines\n", "the plan file changed");
}
