//! The honest-review matrix (the review cards plan, Task 6; gate V10): the assembler over fixed
//! inputs (H1-H6, H9-H12) and over real scratch repositories read through `git.rs` (H7, H8, H11,
//! H13, H14). 0 files claimed for the wrong group; 0 "passed" without a run; 0 risks without
//! evidence; unknown shown as unknown.
mod scratch_git;

use kaava_ipc::{
    Check, CheckState, RepoOp, TouchedFile,
    review::{BaseKind, ChangesUnknown, Missing, Place, Review, RiskKind},
};
use kaava_supervisor::{
    git::{self, NumStat},
    repo::GitFiles,
    review::{
        assemble::{Edit, FILES_MAX, GitFacts, Inputs, WindowIn, assemble, base},
        sources,
    },
};
use scratch_git::Repo;

const ROOT: &str = r"C:\w";
const T: u64 = 1_764_166_200_000; // 14:00, the checkpoint
const SHA: &str = "9e6ccc40afb8c4db6689d563e9679e47f21c10cf";

fn stat(path: &str, a: u32, r: u32) -> NumStat {
    NumStat { path: path.into(), added: Some(a), removed: Some(r), ..NumStat::default() }
}

fn edit(path: &str, at: u64) -> Edit {
    Edit { path: format!(r"{ROOT}\{}", path.replace('/', "\\")), at, child: None }
}

fn inputs(stats: Vec<NumStat>, edits: Vec<Edit>) -> Inputs {
    Inputs {
        session_id: 2,
        now: T + 600_000,
        window: WindowIn { spawn_head: Some(SHA.into()), first_at: Some(T - 3_600_000), ..WindowIn::default() },
        prompts: Some(Ok(vec!["Fix the lint errors".into()])),
        root: Some(ROOT.into()),
        edits,
        git: Some(Ok(GitFacts { stats, commits: Some(0), ..GitFacts::default() })),
        ..Inputs::default()
    }
}

fn paths(f: &[kaava_ipc::review::FileStat]) -> Vec<&str> {
    f.iter().map(|f| f.path.as_str()).collect()
}

fn kinds(r: &Review) -> Vec<RiskKind> {
    r.risks.iter().map(|r| r.kind).collect()
}

/// V10's last clause, over every review here: each risk names its evidence.
fn evidenced(r: &Review) -> &Review {
    assert!(r.risks.iter().all(|k| !k.evidence.trim().is_empty() && !k.text.trim().is_empty()), "a risk without evidence: {:?}", r.risks);
    r
}

#[test]
fn h1_a_shared_copy_claims_only_the_files_its_edit_calls_named() {
    let i = inputs(vec![stat("src/a.rs", 3, 1), stat("src/b.rs", 2, 0), stat("src/s03.rs", 5, 5), stat("src/fmt.rs", 1, 1)], vec![edit("src/a.rs", T + 1), edit("src/B.rs", T + 2)]);
    let r = assemble(&i);
    evidenced(&r);
    assert_eq!(r.changes.place, Place::Shared);
    assert_eq!(paths(&r.changes.edited), ["src/a.rs", "src/b.rs"], "a path's case is not another file");
    assert_eq!(paths(&r.changes.also), ["src/s03.rs", "src/fmt.rs"], "S03's and the formatter's, never claimed");
}

#[test]
fn h2_its_own_copy_is_all_its_own() {
    let mut i = inputs(vec![stat("a.rs", 1, 0), stat("b.rs", 1, 0), stat("c.rs", 1, 0), stat("fmt.rs", 4, 4)], vec![edit("a.rs", T), edit("b.rs", T), edit("c.rs", T)]);
    i.own_copy = true;
    i.branch = Some("worktree-kaava-s02".into());
    let r = assemble(&i);
    assert_eq!((r.changes.place, r.changes.branch.as_deref()), (Place::OwnCopy, Some("worktree-kaava-s02")));
    assert_eq!(r.changes.edited.len(), 4, "cargo fmt's file too: nobody else works there");
    assert!(r.changes.also.is_empty());
}

/// H3 and RV4: a checkpoint at 14:00 is the window's start and its base; an edit before it is
/// not this review's (the boundary: one at exactly 14:00 is).
#[test]
fn h3_a_checkpoint_starts_the_window() {
    let mut i = inputs(vec![stat("old.rs", 1, 0), stat("at.rs", 1, 0), stat("new.rs", 1, 0)], vec![edit("old.rs", T - 1), edit("at.rs", T), edit("new.rs", T + 1)]);
    i.touched = vec![TouchedFile { path: format!(r"{ROOT}\old.rs"), at: T - 1, edits: 1, dirty: Some(true), also_by: vec![], also_elsewhere: vec![] }];
    let head = "a".repeat(40);
    i.window.checkpoint = Some((T, Some(head.clone())));
    let r = assemble(&i);
    assert_eq!(paths(&r.changes.edited), ["at.rs", "new.rs"]);
    assert_eq!(paths(&r.changes.also), ["old.rs"]);
    assert_eq!((r.window.from_at, r.window.base.as_deref(), r.window.base_kind), (Some(T), Some(head.as_str()), Some(BaseKind::Checkpoint)));
}

#[test]
fn the_base_is_the_checkpoint_then_spawn_then_the_worktree_origin() {
    let (c, s, o) = ("c".repeat(40), "d".repeat(40), "e".repeat(40));
    let w = |cp: bool, sp: bool, or: bool| WindowIn { checkpoint: cp.then(|| (T, Some(c.clone()))), spawn_head: sp.then(|| s.clone()), worktree_origin: or.then(|| o.clone()), first_at: None };
    assert_eq!(base(&w(true, true, true)), (Some(c.clone()), Some(BaseKind::Checkpoint)));
    assert_eq!(base(&w(false, true, true)), (Some(s.clone()), Some(BaseKind::Spawn)));
    assert_eq!(base(&w(false, false, true)), (Some(o.clone()), Some(BaseKind::WorktreeOrigin)));
    assert_eq!(base(&w(false, false, false)), (None, None));
    // A checkpoint with no HEAD (outside a repository then) gives way to the spawn's.
    let mut nohead = w(true, true, false);
    nohead.checkpoint = Some((T, None));
    assert_eq!(base(&nohead).1, Some(BaseKind::Spawn));
}

#[test]
fn h4_a_subagents_edit_is_the_leads_marked_with_the_child() {
    let mut e = edit("src/sub.rs", T + 5);
    e.child = Some("Lint the reader".into());
    let r = assemble(&inputs(vec![stat("src/sub.rs", 9, 0)], vec![e]));
    assert_eq!(paths(&r.changes.edited), ["src/sub.rs"]);
    assert_eq!(r.changes.edited[0].child.as_deref(), Some("Lint the reader"));
}

#[test]
fn h5_no_test_run_is_never_passed() {
    let r = assemble(&inputs(vec![stat("a.rs", 1, 0)], vec![edit("a.rs", T + 1)]));
    evidenced(&r);
    assert!(r.checks.is_empty(), "no run: no check, never a pass");
    assert!(!kinds(&r).contains(&RiskKind::ChecksFailed));
    let no = r.risks.iter().find(|k| k.kind == RiskKind::NoChecksAfterEdit).expect("said, not hidden");
    assert_eq!(no.text, "No tests seen after the last edit");
    // Nothing edited: nothing to have tested.
    let r = assemble(&inputs(vec![stat("a.rs", 1, 0)], vec![]));
    assert!(!kinds(&r).contains(&RiskKind::NoChecksAfterEdit), "{:?}", r.risks);
}

fn check(session: u32, at: u64, state: CheckState) -> Check {
    Check { state, runner: "cargo test".into(), command: "cargo test --workspace".into(), passed: Some(877), failed: (state == CheckState::Failed).then_some(2), total: Some(879), session_id: session, at, stale: false }
}

#[test]
fn h6_a_run_then_an_edit_is_stale() {
    let mut i = inputs(vec![stat("a.rs", 1, 0)], vec![edit("a.rs", T + 1), edit("a.rs", T + 3)]);
    i.checks = vec![check(2, T + 2, CheckState::Passed), check(3, T + 2, CheckState::Failed), check(2, T - 3_700_000, CheckState::Failed)];
    let r = assemble(&i);
    evidenced(&r);
    assert_eq!(r.checks.len(), 1, "another session's run and one before the window are not this review's");
    assert_eq!(r.checks[0].edits_after, 1);
    assert_eq!(r.risks.iter().find(|k| k.kind == RiskKind::NoChecksAfterEdit).map(|k| k.text.as_str()), Some("No tests seen after the last edit (1 edit after the run)"));
    assert!(!kinds(&r).contains(&RiskKind::ChecksFailed), "S03's failure is not S02's");
    // The run after the last edit: no risk; a failed one of its own: said.
    i.checks = vec![check(2, T + 4, CheckState::Failed)];
    let r = assemble(&i);
    assert!(!kinds(&r).contains(&RiskKind::NoChecksAfterEdit));
    assert_eq!(r.risks.iter().find(|k| k.kind == RiskKind::ChecksFailed).map(|k| k.text.as_str()), Some("cargo test --workspace failed (2 failed)"));
}

#[test]
fn h9_an_isolated_session_editing_the_shared_copy_is_a_risk() {
    let mut i = inputs(vec![stat("a.rs", 1, 0)], vec![edit("a.rs", T + 1), Edit { path: r"C:\main\src\x.rs".into(), at: T + 2, child: None }]);
    i.own_copy = true;
    let r = assemble(&i);
    let k = r.risks.iter().find(|k| k.kind == RiskKind::EditedShared).expect("the edit outside its copy");
    assert_eq!(k.files, [r"C:\main\src\x.rs"]);
    // The same edit by a shared-copy session: no such risk (it has no copy to leave).
    i.own_copy = false;
    assert!(!kinds(&assemble(&i)).contains(&RiskKind::EditedShared));
}

#[test]
fn h10_with_its_transcript_gone_everything_is_also_changed_and_asked_says_so() {
    let mut i = inputs(vec![stat("a.rs", 1, 0), stat("b.rs", 1, 0)], vec![]);
    i.prompts = Some(Err(Missing::TranscriptRemoved));
    let r = assemble(&i);
    assert_eq!((r.asked.missing, r.asked.first.as_deref()), (Some(Missing::TranscriptRemoved), None));
    assert!(r.changes.edited.is_empty());
    assert_eq!(r.changes.also.len(), 2);
    // Not linked, and no repository: each said, never guessed.
    i.prompts = None;
    i.git = None;
    let r = assemble(&i);
    assert_eq!((r.asked.missing, r.changes.unknown), (Some(Missing::NotLinked), Some(ChangesUnknown::NoRepository)));
}

#[test]
fn asked_is_the_first_and_last_prompt_and_a_count() {
    let mut i = inputs(vec![], vec![]);
    i.prompts = Some(Ok(vec!["one".into(), "two".into(), "three".into(), "x".repeat(600)]));
    let r = assemble(&i);
    assert_eq!(r.asked.first.as_deref(), Some("one"));
    assert_eq!(r.asked.last.as_ref().map(|l| l.chars().count()), Some(501), "capped at 500, with its mark");
    assert_eq!(r.asked.more, 2);
    i.prompts = Some(Ok(vec!["only".into()]));
    let r = assemble(&i);
    assert_eq!((r.asked.first.as_deref(), r.asked.last.as_deref(), r.asked.more), (Some("only"), None, 0), "one prompt is first, not also last");
}

#[test]
fn h11_a_conflict_is_a_risk_and_the_changes_stay() {
    let mut i = inputs(vec![stat("a.rs", 1, 0)], vec![edit("a.rs", T + 1)]);
    if let Some(Ok(g)) = &mut i.git {
        g.conflicted = 2;
        g.op = Some(RepoOp::Merge);
    }
    let r = assemble(&i);
    assert_eq!(r.risks.iter().find(|k| k.kind == RiskKind::Conflict).map(|k| k.text.as_str()), Some("Merge conflict in 2 files"));
    assert!(!kinds(&r).contains(&RiskKind::Operation), "the conflict says it");
    assert_eq!(r.changes.edited.len(), 1);
}

#[test]
fn h12_three_hundred_files_hold_a_hundred_and_count_the_rest() {
    let stats: Vec<NumStat> = (0..300).map(|n| stat(&format!("f{n:03}.rs"), 1, 0)).collect();
    let r = assemble(&inputs(stats, vec![edit("f000.rs", T)]));
    assert_eq!(r.changes.edited.len() + r.changes.also.len(), FILES_MAX);
    assert_eq!(r.changes.more, 200);
    // The boundary: exactly 100 are all held.
    let stats: Vec<NumStat> = (0..100).map(|n| stat(&format!("f{n:03}.rs"), 1, 0)).collect();
    assert_eq!(assemble(&inputs(stats, vec![])).changes.more, 0);
}

#[test]
fn another_sessions_edit_of_the_same_file_is_named() {
    let mut i = inputs(vec![stat("src/index.ts", 4, 1)], vec![edit("src/index.ts", T + 1)]);
    i.touched = vec![TouchedFile { path: format!(r"{ROOT}\src\index.ts"), at: T + 1, edits: 1, dirty: Some(true), also_by: vec![3], also_elsewhere: vec![] }];
    let r = assemble(&i);
    assert_eq!(r.changes.edited[0].also_by, [3]);
    let k = r.risks.iter().find(|k| k.kind == RiskKind::AlsoEdited).unwrap();
    assert_eq!((k.files.as_slice(), k.sessions.as_slice()), (&["src/index.ts".to_owned()][..], &[3][..]));
    assert!(k.evidence.contains("can't tell whether the edits conflict"));
}

// ---- Over real repositories, through git.rs ----

/// What git says of `repo` since `base`, the session having edited `edits` (relative paths).
fn review_of(repo: &Repo, base: &str, edits: &[&str]) -> Review {
    let files = GitFiles::find(&repo.path).unwrap();
    let git = sources::git_facts(&files, Some(base), FILES_MAX);
    let root = files.root.to_string_lossy().into_owned();
    let edits = edits.iter().map(|p| Edit { path: format!(r"{root}\{}", p.replace('/', "\\")), at: T + 1, child: None }).collect();
    let i = Inputs { root: Some(root), git: Some(git), window: WindowIn { spawn_head: Some(base.into()), ..WindowIn::default() }, edits, ..inputs(vec![], vec![]) };
    assemble(&i)
}

fn lf(n: usize, tag: &str) -> Vec<u8> {
    (0..n).map(|i| format!("{tag} {i}\n")).collect::<String>().into_bytes()
}

#[test]
fn h7_line_endings_only_are_flagged_from_real_git() {
    let names = ["a.txt", "b.txt", "c.txt", "real.txt"];
    let files: Vec<(&str, Vec<u8>)> = names.iter().map(|n| (*n, lf(10, n))).collect();
    let refs: Vec<(&str, &[u8])> = files.iter().map(|(p, b)| (*p, b.as_slice())).collect();
    let r = Repo::new(&refs);
    let base = r.head();
    for n in &names[..3] {
        r.write(n, String::from_utf8(lf(10, n)).unwrap().replace('\n', "\r\n").as_bytes());
    }
    r.commit_raw("CRLF rewrite");
    let mut real = lf(10, "real.txt");
    real.extend_from_slice(b"one more\n");
    r.write("real.txt", &real);
    let rv = review_of(&r, &base, &["real.txt"]);
    evidenced(&rv);
    let flagged: Vec<&str> = rv.changes.also.iter().filter(|f| f.eol_only).map(|f| f.path.as_str()).collect();
    assert_eq!(flagged, ["a.txt", "b.txt", "c.txt"]);
    assert_eq!(paths(&rv.changes.edited), ["real.txt"]);
    assert!(!rv.changes.edited[0].eol_only);
    assert_eq!(rv.risks.iter().find(|k| k.kind == RiskKind::EolOnly).map(|k| k.text.as_str()), Some("3 files changed only in line endings"));
    assert_eq!(rv.changes.commits, Some(1));
    assert_eq!(rv.risks.iter().find(|k| k.kind == RiskKind::Uncommitted).map(|k| k.files.clone()), Some(vec!["real.txt".to_owned()]), "its edit is still uncommitted");
}

/// H8: a stash pushed in another worktree during the window shows (0 → 1), from the common git
/// folder's reflog.
#[test]
fn h8_a_stash_pushed_elsewhere_is_seen() {
    let r = Repo::new(&[("a.txt", b"a\n")]);
    let wt = r.worktree("kaava-s03");
    let common = GitFiles::find(&r.path).unwrap().common;
    let before = git::stash_count(&common);
    std::fs::write(wt.join("a.txt"), b"changed in the other worktree\n").unwrap();
    r.git_in(&wt, &["stash", "push", "-q", "-m", "elsewhere"]);
    let now = git::stash_count(&GitFiles::find(&wt).unwrap().common);
    assert_eq!((before, now), (0, 1));
    let mut i = inputs(vec![], vec![]);
    i.stash = Some((before, now));
    let rv = assemble(&i);
    assert_eq!(rv.risks.iter().find(|k| k.kind == RiskKind::StashChanged).map(|k| k.text.as_str()), Some("the shared stash changed during this session (0 → 1)"));
    i.stash = Some((1, 1));
    assert!(!kinds(&assemble(&i)).contains(&RiskKind::StashChanged));
}

#[test]
fn h11_a_real_merge_conflict() {
    let r = Repo::new(&[("a.txt", b"base\n")]);
    let base = r.head();
    r.git(&["checkout", "-q", "-b", "other"]);
    r.write("a.txt", b"theirs\n");
    r.commit("theirs");
    r.git(&["checkout", "-q", "main"]);
    r.write("a.txt", b"ours\n");
    r.commit("ours");
    r.git(&["merge", "-q", "other"]);
    let rv = review_of(&r, &base, &["a.txt"]);
    assert_eq!(rv.risks.iter().find(|k| k.kind == RiskKind::Conflict).map(|k| k.text.as_str()), Some("Merge conflict in 1 file"));
    r.git(&["merge", "--abort"]);
}

#[test]
fn h13_h14_a_rename_and_a_binary_from_real_git() {
    let r = Repo::new(&[("old.rs", &lf(30, "same")), ("logo.png", b"\x89PNG\r\n\x1a\n\0\0\0\x01")]);
    let base = r.head();
    r.git(&["mv", "old.rs", "new.rs"]);
    r.write("logo.png", b"\x89PNG\r\n\x1a\n\0\0\0\x02\0");
    r.write("fresh.rs", b"fn fresh() {}\n");
    r.write("stray.log", b"12345");
    let rv = review_of(&r, &base, &["new.rs", "fresh.rs"]);
    let rename = rv.changes.edited.iter().find(|f| f.path == "new.rs").expect("the rename, claimed by its new name");
    assert_eq!((rename.old_path.as_deref(), rename.added, rename.removed), (Some("old.rs"), Some(0), Some(0)));
    let logo = rv.changes.also.iter().find(|f| f.path == "logo.png").expect("the binary, not claimed");
    assert!(logo.binary && logo.added.is_none() && logo.removed.is_none());
    let fresh = rv.changes.edited.iter().find(|f| f.path == "fresh.rs").expect("a new file it wrote");
    assert!(fresh.new);
    assert_eq!(rv.changes.untracked.iter().map(|u| (u.path.as_str(), u.bytes)).collect::<Vec<_>>(), [("stray.log", Some(5))], "an untracked file no edit call named: its size, never claimed");
}
