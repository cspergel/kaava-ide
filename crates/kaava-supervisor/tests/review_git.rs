//! The review's git reads (the review cards plan, Task 4) against real scratch repositories: S1
//! with teeth (the git folder byte-identical after `diff-index --numstat`, both ways, and
//! `rev-list --count`, with stale stat info present: S1p's trap; and porcelain `git diff` on the
//! same repository does change it, so the check can fail), and the effect of
//! `--ignore-cr-at-eol` on `diff-index`, the worktree against a commit (RV5's probe).
mod scratch_git;

use kaava_supervisor::git;
use scratch_git::{Repo, changes, snapshot};

fn lf(n: usize, tag: &str) -> Vec<u8> {
    (0..n).map(|i| format!("{tag} line {i}\n")).collect::<String>().into_bytes()
}

fn crlf(n: usize, tag: &str) -> Vec<u8> {
    (0..n).map(|i| format!("{tag} line {i}\r\n")).collect::<String>().into_bytes()
}

/// The base commit, then: `crlf.txt` committed again with CRLF endings (its only change), a real
/// edit of `real.txt` in the worktree, ten files stat-dirty with the same bytes, an untracked file.
fn review_repo() -> (Repo, String) {
    let names: Vec<String> = (0..10).map(|i| format!("src/f{i}.rs")).collect();
    let mut files: Vec<(String, Vec<u8>)> = names.iter().map(|n| (n.clone(), lf(5, n))).collect();
    files.push(("crlf.txt".into(), lf(20, "crlf")));
    files.push(("real.txt".into(), lf(10, "real")));
    let refs: Vec<(&str, &[u8])> = files.iter().map(|(p, b)| (p.as_str(), b.as_slice())).collect();
    let r = Repo::new(&refs);
    let base = r.head();
    r.write("crlf.txt", &crlf(20, "crlf"));
    r.commit_raw("CRLF from a git with core.autocrlf=false");
    let mut real = lf(10, "real");
    real.extend_from_slice(b"one more\n");
    r.write("real.txt", &real);
    r.write("untracked.txt", b"new\n");
    r.touch(&names.iter().map(String::as_str).collect::<Vec<_>>());
    (r, base)
}

/// S1 for the review's reads: nothing in `.git` changes (no index refresh, no lock taken and let
/// go), though ten files are stat-dirty. The control, porcelain `git diff --numstat` with
/// `--no-optional-locks`, rewrites the index of the same repository (S1p), so the check has teeth.
#[test]
fn the_review_reads_leave_the_git_folder_alone() {
    let (r, base) = review_repo();
    let before = snapshot(&r.git_dir());
    let stats = git::diff_numstat(&r.path, &base).expect("git answered");
    let count = git::log_count(&r.path, &base);
    let stash = git::stash_count(&r.git_dir());
    let after = snapshot(&r.git_dir());
    assert_eq!(changes(&before, &after), Vec::<String>::new(), "a review read wrote to .git");
    assert_eq!(count, Some(1));
    assert_eq!(stash, 0);
    assert!(!stats.is_empty());
    // Teeth: the porcelain diff Kaava never runs changes the same folder.
    r.git(&["--no-optional-locks", "diff", "--numstat", &base]);
    let control = changes(&after, &snapshot(&r.git_dir()));
    assert!(control.iter().any(|c| c.contains("index")), "porcelain diff left .git alone: the check has no teeth here ({control:?})");
}

/// RV5's probe: `diff-index --numstat` honours `--ignore-cr-at-eol` for the worktree against a
/// commit: the CRLF-only file has all its lines changed without it and none with it, the real
/// edit keeps its line, and the stat-dirty files (no line changed) are left out.
#[test]
fn diff_index_honours_ignore_cr_at_eol_against_the_worktree() {
    let (r, base) = review_repo();
    let raw = git::parse_numstat(&git::output(&r.path, &git::Call::DiffNumstat { base: base.clone(), ignore_cr: false }, &[]).unwrap());
    let ign = git::parse_numstat(&git::output(&r.path, &git::Call::DiffNumstat { base: base.clone(), ignore_cr: true }, &[]).unwrap());
    let of = |v: &[git::NumStat], p: &str| v.iter().find(|s| s.path == p).map(|s| (s.added, s.removed));
    assert_eq!(of(&raw, "crlf.txt"), Some((Some(20), Some(20))), "{raw:?}");
    assert_eq!(of(&ign, "crlf.txt").unwrap_or((Some(0), Some(0))), (Some(0), Some(0)), "{ign:?}");
    assert_eq!(of(&raw, "real.txt"), Some((Some(1), Some(0))));
    assert_eq!(of(&ign, "real.txt"), Some((Some(1), Some(0))));
    let joined = git::diff_numstat(&r.path, &base).unwrap();
    let flags: Vec<(&str, bool)> = joined.iter().map(|s| (s.path.as_str(), s.eol_only)).collect();
    assert_eq!(flags, [("crlf.txt", true), ("real.txt", false)], "stat-dirty and untracked files are no line changes");
}

/// Approve's `HEAD`, read from the git folder's files with no spawn (repo::GitFiles): a main
/// checkout from a loose ref, then from `packed-refs`; a linked worktree's own `HEAD` (through
/// its `.git` file and `commondir`); a detached `HEAD`; none outside a repository. Each against
/// what git itself says. (That it spawns nothing is held by review_marks.rs's Approve test.)
#[test]
fn head_is_read_from_the_git_folder_without_git() {
    use kaava_supervisor::repo::GitFiles;
    let r = Repo::new(&[("a.rs", b"a\n")]);
    std::fs::create_dir_all(r.path.join("src/deep")).unwrap();
    let g = GitFiles::find(&r.path.join("src/deep")).expect("a repository, from a folder inside it");
    assert_eq!(g.head().as_deref(), Some(r.head().as_str()), "a loose ref");
    r.git(&["pack-refs", "--all"]);
    assert!(!r.git_dir().join("refs/heads/main").exists(), "the ref is packed now");
    assert_eq!(GitFiles::find(&r.path).unwrap().head().as_deref(), Some(r.head().as_str()), "from packed-refs");
    let wt = r.worktree("kaava-s01");
    r.write("b.rs", b"b\n");
    r.commit("on main");
    std::fs::write(wt.join("c.rs"), b"c\n").unwrap();
    r.git_in(&wt, &["add", "-A"]);
    r.git_in(&wt, &["commit", "-q", "-m", "in the worktree"]);
    let w = GitFiles::find(&wt).expect("the linked worktree");
    assert_ne!(w.git_dir, w.common);
    assert_eq!(w.common, r.git_dir());
    assert_eq!(w.head().as_deref(), Some(r.head_of(&wt).as_str()), "the worktree's own HEAD, not main's");
    assert_ne!(w.head(), GitFiles::find(&r.path).unwrap().head());
    let first = r.git(&["rev-list", "--max-parents=0", "HEAD"]).trim().to_owned();
    r.git(&["checkout", "-q", "--detach", &first]);
    assert_eq!(GitFiles::find(&r.path).unwrap().head().as_deref(), Some(first.as_str()), "detached");
    assert_eq!(GitFiles::find(&scratch_git::root()), None, "outside a repository");
}

/// A commit count, a rename and a binary, as git prints them; a base git does not know is no
/// answer (never a zero).
#[test]
fn counts_renames_binaries_and_an_unknown_base() {
    let r = Repo::new(&[("old.rs", &lf(30, "same")), ("logo.png", b"\x89PNG\r\n\x1a\n\0\0\0\x01")]);
    let base = r.head();
    assert_eq!(git::log_count(&r.path, &base), Some(0), "the boundary: no commit since");
    r.git(&["mv", "old.rs", "new.rs"]);
    r.write("logo.png", b"\x89PNG\r\n\x1a\n\0\0\0\x02\0");
    r.commit("rename and a new logo");
    r.git(&["commit", "-q", "--allow-empty", "-m", "empty"]);
    assert_eq!(git::log_count(&r.path, &base), Some(2));
    let s = git::diff_numstat(&r.path, &base).unwrap();
    let rename = s.iter().find(|s| s.path == "new.rs").expect("the rename");
    assert_eq!((rename.old_path.as_deref(), rename.added, rename.removed), (Some("old.rs"), Some(0), Some(0)));
    let logo = s.iter().find(|s| s.path == "logo.png").expect("the binary");
    assert!(logo.binary() && !logo.eol_only);
    let unknown = "0123456789abcdef0123456789abcdef01234567";
    assert_eq!(git::log_count(&r.path, unknown), None);
    assert_eq!(git::diff_numstat(&r.path, unknown), None);
}

/// E2E run 3 (2026-11-28): the lead's review card said "Changes 1 file +1" (the main checkout's
/// `.gitignore`) for a 16-commit integration branch, "No tests seen", and called the lead's scratch
/// file in its worktree "edited outside its own copy". A Chief of Staff lead's review reads its
/// own worktree's branch against where it met the main checkout's commit (`merge-base`, through
/// `git.rs`), in its own copy: every commit's file, and its worktree's files are its own.
#[test]
fn a_leads_review_reads_its_worktree_branch_against_its_merge_base() {
    use kaava_supervisor::review::{self, assemble};
    let r = Repo::new(&[("README.md", &lf(3, "readme")), (".gitignore", b"target\n")]);
    let first = r.head();
    let wt = r.path.join(".claude").join("worktrees").join("kaava-s03-cos-g");
    r.git(&["worktree", "add", "-q", "-b", "worktree-kaava-s03-cos-g", &wt.to_string_lossy()]);
    for i in 0..3 {
        std::fs::create_dir_all(wt.join("src")).unwrap();
        std::fs::write(wt.join("src").join(format!("t{i}.rs")), lf(4, &format!("t{i}"))).unwrap();
        r.git_in(&wt, &["add", "-A"]);
        r.git_in(&wt, &["commit", "-q", "-m", &format!("ticket {i}")]);
    }
    std::fs::write(wt.join("notes.md"), b"the lead's scratch\n").unwrap();
    // The main checkout moves on meanwhile: one file of its own.
    r.write(".gitignore", b"target\nnode_modules\n");
    r.commit("main moves");
    let before = snapshot(&r.git_dir());
    let mb = review::lead_base(&wt).expect("a merge base");
    assert_eq!(mb, first, "where the branch met main");
    assert_eq!(changes(&before, &snapshot(&r.git_dir())), Vec::<String>::new(), "merge-base wrote to .git");
    assert_eq!(review::lead_base(&r.path), None, "no worktree: no lead base");
    let files = kaava_supervisor::repo::GitFiles::find(&wt).unwrap();
    let head = r.head_of(&wt);
    let window = review::lead_window(assemble::WindowIn { checkpoint: Some((5, Some(head.clone()))), spawn_head: Some(head), worktree_origin: None, first_at: Some(1) }, mb.clone());
    let (base, _) = assemble::base(&window);
    assert_eq!(base.as_deref(), Some(mb.as_str()), "the merge base, not the last Approve's HEAD");
    let git = review::sources::git_facts(&files, base.as_deref(), assemble::FILES_MAX);
    let i = assemble::Inputs {
        session_id: 3,
        now: 10,
        window,
        own_copy: true,
        root: Some(files.root.to_string_lossy().into_owned()),
        edits: vec![assemble::Edit { path: wt.join("notes.md").to_string_lossy().into_owned(), at: 6, child: None }],
        git: Some(git),
        ..assemble::Inputs::default()
    };
    let rv = assemble::assemble(&i);
    let mut paths: Vec<&str> = rv.changes.edited.iter().map(|f| f.path.as_str()).collect();
    paths.sort_unstable();
    assert_eq!(paths, ["notes.md", "src/t0.rs", "src/t1.rs", "src/t2.rs"], "the branch's files and its own new one, never main's .gitignore");
    assert_eq!(rv.changes.commits, Some(3));
    assert!(!rv.risks.iter().any(|k| k.text.starts_with("edited outside its own copy")), "{:?}", rv.risks);
}

/// E2E run 4 (2026-11-28): the lead, a `claude --worktree` tab typed in the main checkout, ended
/// by `/exit`: its link and its transcript moved to the main checkout, so its review read the main
/// checkout (Changes ".gitignore +1", "No tests seen"). Its transcript still names the worktree it
/// worked in: the review reads that branch against its merge base.
#[test]
fn an_ended_leads_review_reads_the_worktree_its_transcript_names() {
    use kaava_supervisor::review::{self, Facts};
    let r = Repo::new(&[("README.md", &lf(3, "readme")), (".gitignore", b"target\n")]);
    let first = r.head();
    let wt = r.path.join(".claude").join("worktrees").join("kaava-s02-cos-g");
    r.git(&["worktree", "add", "-q", "-b", "worktree-kaava-s02-cos-g", &wt.to_string_lossy()]);
    std::fs::create_dir_all(wt.join("src")).unwrap();
    std::fs::write(wt.join("src").join("t0.rs"), lf(4, "t0")).unwrap();
    r.git_in(&wt, &["add", "-A"]);
    r.git_in(&wt, &["commit", "-q", "-m", "ticket 0"]);
    r.write(".gitignore", b"target\nnode_modules\n"); // the main checkout's own uncommitted line
    let main = r.path.to_string_lossy().into_owned();
    let conv = "12defb8e-6b59-489a-a48b-d928938494d6";
    let rec = |ws: serde_json::Value| serde_json::json!({"type": "worktree-state", "sessionId": conv, "worktreeSession": ws}).to_string();
    let t = r.path.join("transcript.jsonl");
    let lines = [
        rec(serde_json::json!({"originalCwd": main, "worktreePath": wt.to_string_lossy(), "worktreeName": "kaava-s02-cos-g", "worktreeBranch": "worktree-kaava-s02-cos-g", "originalHeadCommit": first})),
        serde_json::json!({"type": "relocated", "sessionId": conv, "relocatedCwd": main}).to_string(),
        rec(serde_json::Value::Null),
    ];
    std::fs::write(&t, lines.join("\n") + "\n").unwrap();
    let ended = Facts { conversation_id: Some(conv.into()), link_cwd: Some(main.clone()), start_cwd: Some(main.clone()), alive: false, ..Facts::default() };
    assert_eq!(ended.worktree(), None, "its link and start folder are the main checkout's");
    let got = ended.lead_worktree(Some(&t)).expect("the worktree its transcript names");
    assert_eq!(got, wt);
    assert_eq!(review::lead_base(&got).as_deref(), Some(first.as_str()), "diffed against its merge base");
    let git = review::sources::git_facts(&kaava_supervisor::repo::GitFiles::find(&got).unwrap(), Some(&first), 10).unwrap();
    let paths: Vec<&str> = git.stats.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths, ["src/t0.rs"], "the branch's files, never the main checkout's .gitignore");
    // A worktree that is gone: none (the main checkout is never taken for it).
    r.git(&["worktree", "remove", "--force", &wt.to_string_lossy()]);
    assert_eq!(ended.lead_worktree(Some(&t)), None);
}
