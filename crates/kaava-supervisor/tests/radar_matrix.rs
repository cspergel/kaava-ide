//! The collision model's matrix (the radar plan, Task 4, gate X4): M1-M15 over the touch index,
//! with a fake clock. 0 false L1; every L1 case found; L3 and within-lead never a banner.
use std::collections::HashMap;

use kaava_ipc::SessionId;
use kaava_supervisor::{
    agents::claude::tail,
    radar::{
        index::TouchIndex,
        model::{Activity, COLLISIONS_MAX, Collision, ENDED_GRACE, FILES_MAX, Facts, Hidden, Inputs, Level, Outcome, collisions},
        path_key::PathKey,
        status::DirtySet,
    },
};

const REPO: &str = r"C:\Repo";
const GIT: &str = r"C:\Repo\.git";
const WT3: &str = r"C:\Repo\.claude\worktrees\kaava-s03";
const WT4: &str = r"C:\Repo\.claude\worktrees\kaava-s04";
const MIN: u64 = 60_000;

/// A scratch world: the index, each session's facts, the dismissals.
struct World {
    ix: TouchIndex,
    facts: HashMap<SessionId, Facts>,
    dismissed: HashMap<String, u64>,
    n: u32,
}

impl World {
    fn new() -> Self {
        let mut ix = TouchIndex::new();
        for r in [REPO, WT3, WT4] {
            ix.add_root(r, GIT);
        }
        let mut w = World { ix, facts: HashMap::new(), dismissed: HashMap::new(), n: 0 };
        for s in 1..=4 {
            w.facts.insert(s, Facts { activity: Activity::Working, ..Facts::default() });
        }
        w
    }

    /// Session `s`'s lead (or subagent `child`) edits `path` at `at`, its result 100 ms later.
    fn edit(&mut self, s: SessionId, child: Option<&str>, path: &str, at: u64) {
        self.n += 1;
        let id = format!("t{}", self.n);
        let k = PathKey::new(path, None).unwrap();
        self.ix.edit_called(s, child, Some(&id), &k, at);
        self.ix.edit_done(s, child, &id, at + 100, false);
    }

    /// A status of the shared copy at `at` listing `dirty` (repository-relative, `/`-separated).
    fn status(&mut self, root: &str, at: u64, dirty: &[&str]) {
        let out: String = dirty.iter().map(|p| format!("1 .M N... 100644 100644 100644 x y {p}\n")).collect();
        self.ix.status(root, GIT, at, Some(DirtySet::parse(&out)));
    }

    fn run(&self, now: u64) -> Outcome {
        collisions(&Inputs { index: &self.ix, sessions: &self.facts, dismissed: &self.dismissed, now })
    }

    fn banners(&self, now: u64) -> Vec<Collision> {
        self.run(now).shown.into_iter().filter(|c| c.level.banner()).collect()
    }
}

fn levels(o: &Outcome) -> Vec<(Level, Vec<SessionId>)> {
    o.shown.iter().map(|c| (c.level, c.sessions.clone())).collect()
}

/// M1: two sessions edit one file in the shared copy, still changed: one L1 collision, naming the
/// file and both sides with their times.
#[test]
fn m1_both_edited_a_dirty_file() {
    let mut w = World::new();
    w.edit(2, None, r"C:\Repo\src\a.rs", 1_000);
    w.edit(3, None, r"C:\Repo\src\a.rs", 5_000);
    w.status(REPO, 500, &["src/a.rs"]);
    let o = w.run(10_000);
    assert_eq!(levels(&o), [(Level::BothEdited, vec![2, 3])]);
    let c = &o.shown[0];
    assert!(c.level.banner());
    assert_eq!((c.worktree.as_str(), c.files.len(), c.more, c.since, c.latest, c.dirty), (REPO, 1, 0, 5_000, 5_000, true));
    assert_eq!(c.files[0].path, r"C:\Repo\src\a.rs");
    assert_eq!(c.files[0].by.iter().map(|b| (b.session, b.at)).collect::<Vec<_>>(), [(2, 1_000), (3, 5_000)]);
    // One session alone, or two sessions on two files: nothing.
    let mut w = World::new();
    w.edit(2, None, r"C:\Repo\src\a.rs", 1_000);
    w.edit(2, None, r"C:\Repo\src\a.rs", 2_000);
    w.edit(3, None, r"C:\Repo\src\b.rs", 3_000);
    assert!(w.run(10_000).shown.is_empty());
}

/// M2: an edit, a commit (the file clean), then the other's edit: sequential work, none.
#[test]
fn m2_an_edit_a_commit_then_the_others_edit_is_no_collision() {
    let mut w = World::new();
    w.edit(2, None, r"C:\Repo\src\a.rs", 1_000);
    w.status(REPO, 2_000, &[]);
    w.edit(3, None, r"C:\Repo\src\a.rs", 3_000);
    assert!(w.run(10_000).shown.is_empty());
    // Without the commit, however long apart: one.
    let mut w = World::new();
    w.edit(2, None, r"C:\Repo\src\a.rs", 1_000);
    w.status(REPO, 2_000, &["src/a.rs"]);
    w.edit(3, None, r"C:\Repo\src\a.rs", 1_000 + 600 * MIN);
    assert_eq!(levels(&w.run(1_000 + 601 * MIN)), [(Level::BothEdited, vec![2, 3])]);
}

/// M3: ten common files are one collision of ten files; past FILES_MAX the rest are counted.
#[test]
fn m3_many_common_files_are_one_collision() {
    let mut w = World::new();
    for i in 0..10 {
        w.edit(2, None, &format!(r"C:\Repo\f{i}.rs"), 1_000 + i);
        w.edit(3, None, &format!(r"C:\Repo\f{i}.rs"), 2_000 + i);
    }
    let o = w.run(10_000);
    assert_eq!(o.shown.len(), 1);
    assert_eq!((o.shown[0].files.len(), o.shown[0].more), (10, 0));
    assert_eq!(o.shown[0].files[0].path, r"C:\Repo\f9.rs", "the latest edited first");
    let n = FILES_MAX as u64 + 5;
    let mut w = World::new();
    for i in 0..n {
        w.edit(2, None, &format!(r"C:\Repo\f{i}.rs"), 1_000 + i);
        w.edit(3, None, &format!(r"C:\Repo\f{i}.rs"), 2_000 + i);
    }
    let o = w.run(10_000);
    assert_eq!((o.shown.len(), o.shown[0].files.len(), o.shown[0].more), (1, FILES_MAX, 5));
}

/// M4, M5: the same path in another worktree is a merge overlap, never a banner.
#[test]
fn m4_m5_another_worktree_is_a_merge_overlap_only() {
    let mut w = World::new();
    w.edit(2, None, r"C:\Repo\.claude\worktrees\kaava-s03\src\a.rs", 1_000);
    w.edit(3, None, r"C:\Repo\src\a.rs", 2_000);
    let o = w.run(10_000);
    assert_eq!(levels(&o), [(Level::MergeOverlap, vec![2, 3])]);
    let c = &o.shown[0];
    assert!(!c.level.banner());
    assert_eq!((c.worktree.as_str(), c.other_worktree.as_deref()), (WT3, Some(REPO)));
    assert!(w.banners(10_000).is_empty());
    // M5: two own copies.
    let mut w = World::new();
    w.edit(3, None, r"C:\Repo\.claude\worktrees\kaava-s03\src\a.rs", 1_000);
    w.edit(4, None, r"C:\Repo\.claude\worktrees\kaava-s04\SRC\A.rs", 2_000);
    let o = w.run(10_000);
    assert_eq!(levels(&o), [(Level::MergeOverlap, vec![3, 4])]);
    assert!(w.banners(10_000).is_empty());
    // Another repository's same path: nothing.
    let mut w = World::new();
    w.ix.add_root(r"C:\Other", r"C:\Other\.git");
    w.edit(3, None, r"C:\Repo\src\a.rs", 1_000);
    w.edit(4, None, r"C:\Other\src\a.rs", 2_000);
    assert!(w.run(10_000).shown.is_empty());
}

/// M6, M7: two subagents of one lead are a note on that lead; one of them and another session are
/// L1, naming the subagent.
#[test]
fn m6_m7_subagents() {
    let mut w = World::new();
    w.edit(1, Some("explore2"), r"C:\Repo\a.rs", 1_000);
    w.edit(1, Some("general3"), r"C:\Repo\a.rs", 2_000);
    let o = w.run(10_000);
    assert_eq!(levels(&o), [(Level::WithinLead, vec![1])]);
    assert!(!o.shown[0].level.banner(), "a note, not a banner");
    assert_eq!(o.shown[0].files[0].by.iter().map(|b| b.child.as_deref()).collect::<Vec<_>>(), [Some("explore2"), Some("general3")]);
    // The lead and one subagent: the lead's own work, nothing.
    let mut w = World::new();
    w.edit(1, None, r"C:\Repo\a.rs", 1_000);
    w.edit(1, Some("explore2"), r"C:\Repo\a.rs", 2_000);
    assert!(w.run(10_000).shown.is_empty());
    // M7.
    let mut w = World::new();
    w.edit(1, Some("explore2"), r"C:\Repo\a.rs", 1_000);
    w.edit(2, None, r"C:\Repo\a.rs", 2_000);
    let o = w.run(10_000);
    assert_eq!(levels(&o), [(Level::BothEdited, vec![1, 2])]);
    assert_eq!(o.shown[0].files[0].by[0].child.as_deref(), Some("explore2"));
}

/// M8: a read never collides (a `Read` call is no touch).
#[test]
fn m8_a_read_is_no_collision() {
    let read = r#"{"type":"assistant","sessionId":"s","message":{"content":[{"type":"tool_use","id":"r1","name":"Read","input":{"file_path":"C:\\Repo\\a.rs"}}]}}"#;
    assert!(tail::file_edits(format!("{read}\n").as_bytes(), "s").is_empty());
    let mut w = World::new();
    w.edit(3, None, r"C:\Repo\a.rs", 2_000);
    assert!(w.run(10_000).shown.is_empty());
}

/// M9, M9b: a session ended 11 minutes before the other's edit can no longer write (hidden, a
/// note on the review instead); 3 minutes, it still counts.
#[test]
fn m9_an_ended_session_counts_for_10_minutes() {
    let mut w = World::new();
    w.edit(2, None, r"C:\Repo\a.rs", 1_000);
    w.facts.get_mut(&2).unwrap().activity = Activity::Ended(2_000);
    w.edit(3, None, r"C:\Repo\a.rs", 2_000 + 11 * MIN);
    let o = w.run(2_000 + 11 * MIN);
    assert!(o.shown.is_empty(), "{o:?}");
    assert_eq!(o.hidden.len(), 1);
    assert_eq!(o.hidden[0].1, Hidden::Ended);
    assert_eq!(w.ix.touched_files(3)[0].also_by, [2], "the review's note: also edited by S02, uncommitted");
    // M9b.
    let o = w.run(2_000 + 3 * MIN);
    assert_eq!(levels(&o), [(Level::BothEdited, vec![2, 3])]);
    // The boundary: exactly the grace still counts, a millisecond past it does not.
    assert_eq!(w.run(2_000 + ENDED_GRACE).shown.len(), 1);
    assert!(w.run(2_001 + ENDED_GRACE).shown.is_empty());
}

/// M10: case and separators are one file.
#[test]
fn m10_a_rs_and_a_rs_in_capitals_are_one_file() {
    let mut w = World::new();
    w.edit(2, None, r"C:\Repo\src\a.rs", 1_000);
    w.edit(3, None, "c:/repo/SRC/A.RS", 2_000);
    let o = w.run(10_000);
    assert_eq!(levels(&o), [(Level::BothEdited, vec![2, 3])]);
    assert_eq!(o.shown[0].files.len(), 1);
}

/// M11, M12: a dismissal holds until either side edits one of its files again.
#[test]
fn m11_m12_a_dismissal_rearms_on_a_new_edit_only() {
    let mut w = World::new();
    w.edit(2, None, r"C:\Repo\a.rs", 1_000);
    w.edit(3, None, r"C:\Repo\a.rs", 2_000);
    let c = w.run(3_000).shown.remove(0);
    w.dismissed.insert(c.id.clone(), c.latest);
    let o = w.run(4_000);
    assert!(o.shown.is_empty(), "M12: nothing new, still dismissed");
    assert_eq!(o.hidden, [(c.id.clone(), Hidden::Dismissed)]);
    w.edit(2, None, r"C:\Repo\a.rs", 5_000);
    let o = w.run(6_000);
    assert_eq!(o.shown.len(), 1, "M11: warns again");
    assert_eq!(o.shown[0].id, c.id);
}

/// M13: an isolated session that edits the shared copy by its absolute path raises CR8's alert;
/// what it edited there before it was isolated is no collision any more.
#[test]
fn m13_an_isolated_session_editing_the_shared_copy() {
    let mut w = World::new();
    w.facts.insert(3, Facts { activity: Activity::Working, root: Some(1), isolated_since: Some(5_000), own_dir: None });
    w.edit(3, None, r"C:\Repo\.claude\worktrees\kaava-s03\b.rs", 6_000);
    assert!(w.run(10_000).shown.is_empty(), "its own copy: fine");
    w.edit(3, None, r"C:\Repo\src\a.rs", 7_000);
    let o = w.run(10_000);
    assert_eq!(levels(&o), [(Level::EditedOutside, vec![3])]);
    assert!(o.shown[0].level.banner());
    assert_eq!((o.shown[0].worktree.as_str(), o.shown[0].files[0].path.as_str()), (REPO, r"C:\Repo\src\a.rs"));
    // Before its isolation: S02's later edit is no collision, and says why.
    let mut w = World::new();
    w.edit(3, None, r"C:\Repo\src\a.rs", 1_000);
    w.facts.insert(3, Facts { activity: Activity::Working, root: Some(1), isolated_since: Some(5_000), own_dir: None });
    w.edit(2, None, r"C:\Repo\src\a.rs", 6_000);
    let o = w.run(10_000);
    assert!(o.shown.is_empty(), "{o:?}");
    assert_eq!(o.hidden.iter().map(|h| h.1).collect::<Vec<_>>(), [Hidden::Isolated]);
    // Outside the repository entirely: not the shared copy.
    let mut w = World::new();
    w.facts.insert(3, Facts { activity: Activity::Working, root: Some(1), isolated_since: Some(5_000), own_dir: None });
    w.edit(3, None, r"C:\Users\me\notes.txt", 6_000);
    assert!(w.run(10_000).shown.is_empty());
}

/// M13b (the Chief of Staff's E2E run 2, 2026-11-28): an isolated session whose root was taken
/// from the folder it was started from (the shared copy) edits inside its own worktree: its own
/// copy (its `own_dir`), no alert.
#[test]
fn m13b_an_edit_inside_its_own_worktree_is_its_own_copy_whatever_its_root() {
    let mut w = World::new();
    let own = r"C:\REPO\.CLAUDE\WORKTREES\KAAVA-S03".to_owned();
    w.facts.insert(3, Facts { activity: Activity::Working, root: Some(0), isolated_since: Some(5_000), own_dir: Some(own) });
    w.edit(3, None, r"C:\Repo\.claude\worktrees\kaava-s03\b.rs", 6_000);
    assert!(w.run(10_000).shown.is_empty(), "its own worktree's file counted as the shared copy");
}

/// M14: the same records read again (a supervisor restart's catch-up) give the same collision.
#[test]
fn m14_a_restart_rebuilds_the_same_collision() {
    let build = || {
        let mut w = World::new();
        w.edit(2, None, r"C:\Repo\a.rs", 1_000);
        w.edit(3, Some("c9"), r"C:\Repo\a.rs", 2_000);
        w.status(REPO, 500, &["a.rs"]);
        w.run(10_000)
    };
    let (a, b) = (build(), build());
    assert_eq!(a, b);
    assert_eq!(a.shown.len(), 1);
}

/// A worktree's root learned after its files (the first status comes after the Spy's catch-up):
/// the same collision, its id unchanged, now naming the worktree.
#[test]
fn a_root_learned_later_keeps_the_collisions_id() {
    let mut w = World::new();
    w.edit(2, None, r"D:\Late\a.rs", 1_000);
    w.edit(3, None, r"D:\Late\a.rs", 2_000);
    let before = w.run(10_000).shown.remove(0);
    assert_eq!(before.worktree, "", "no root known yet");
    w.ix.add_root(r"D:\Late", r"D:\Late\.git");
    let after = w.run(10_000).shown.remove(0);
    assert_eq!(after.id, before.id);
    assert_eq!(after.worktree, r"D:\Late");
}

/// M15: 64 sessions on one file: bounded, no panic.
#[test]
fn m15_64_sessions_in_one_worktree() {
    let mut w = World::new();
    for s in 0..64 {
        w.facts.insert(s, Facts { activity: Activity::Working, ..Facts::default() });
        w.edit(s, None, r"C:\Repo\a.rs", 1_000 + u64::from(s));
    }
    let o = w.run(10_000);
    assert_eq!(o.shown.len(), COLLISIONS_MAX);
    assert!(o.shown.iter().all(|c| c.level == Level::BothEdited && c.sessions.len() == 2));
}

/// L3, within-lead and CR8 are never a Needs-you item: only L1, L2 and CR8 are banners.
#[test]
fn only_both_edited_changed_under_and_edited_outside_are_banners() {
    assert!(Level::BothEdited.banner() && Level::ChangedUnder.banner() && Level::EditedOutside.banner());
    assert!(!Level::MergeOverlap.banner() && !Level::WithinLead.banner());
}
