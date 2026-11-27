//! The binders plan's membership matrix (Task 2, gate W6: 0 wrong across M1–M18), against the pure
//! rule in `binders/membership.rs`. The folders are names only: membership reads nothing, so none
//! of them needs to exist (M14's unreadable `.git` file, which does, is in `binders_worktrees.rs`).

use std::collections::HashMap;

use kaava_supervisor::{
    agents::{NoHome, claude::worktree::Homes},
    binders::membership::{Facts, Index, Linked, Member, Refused, Via, WorktreeOf, key},
};

const API: &str = r"C:\Work\Shop\api";
const S03: &str = r"C:\Work\Shop\api\.claude\worktrees\kaava-s03";
const FIX: &str = r"C:\wt\api-fix";

/// Shop (three roots), Notes, a monorepo and one of its packages.
fn binders() -> Vec<(&'static str, Vec<&'static str>)> {
    vec![
        ("shop", vec![API, r"C:\Work\Shop\web", r"C:\Work\Shop\infra"]),
        ("notes", vec![r"C:\Notes"]),
        ("mono", vec![r"C:\Work\Mono"]),
        ("ui", vec![r"C:\Work\Mono\pkg\ui"]),
    ]
}

fn index() -> Index {
    Index::new(binders().iter().map(|(id, r)| (*id, r.iter().copied())))
}

/// As [`index`], with what the repositories' files say once the worktrees' `.git` files exist.
fn index_linked() -> Index {
    index().with_linked([
        Linked { top: S03.into(), main: Some(API.into()), branch: Some("worktree-kaava-s03".into()) },
        Linked { top: FIX.into(), main: Some(API.into()), branch: Some("fix".into()) },
        Linked { top: r"C:\wt\mono-fix".into(), main: Some(r"C:\Work\Mono".into()), branch: None },
        Linked { top: r"C:\wt\bare-wt".into(), main: None, branch: Some("b".into()) },
    ])
}

fn member(binder: Option<&str>, via: Via, worktree: Option<(&str, Option<&str>)>) -> Member {
    Member { binder: binder.map(str::to_owned), via, worktree: worktree.map(|(p, b)| WorktreeOf { path: p.into(), branch: b.map(str::to_owned) }) }
}

fn at(ix: &Index, folder: &str) -> Member {
    ix.resolve(folder, None, &Homes)
}

#[test]
fn m1_a_tab_in_a_root_is_in_its_binder() {
    let ix = index();
    assert_eq!(at(&ix, API), member(Some("shop"), Via::Root, None));
    assert_eq!(at(&ix, r"C:\Work\Shop\api\src\deep"), member(Some("shop"), Via::Root, None));
    // Boundaries: a name that only starts the same, and the roots' common parent.
    assert_eq!(at(&ix, r"C:\Work\Shop\apix"), member(None, Via::Own, None));
    assert_eq!(at(&ix, r"C:\Work\Shop"), member(None, Via::Own, None));
}

#[test]
fn m2_the_same_folder_spelled_another_way_is_the_same_root() {
    let ix = index();
    for spelled in ["c:/work/shop/API/", r"\\?\C:\Work\Shop\api", r"C:\Work\Shop\web\..\api\.", r"C:\WORK\SHOP\API\src"] {
        assert_eq!(at(&ix, spelled), member(Some("shop"), Via::Root, None), "{spelled}");
    }
    assert_eq!(at(&ix, "Work/Shop/api"), member(None, Via::Own, None), "a relative folder is in no root");
}

#[test]
fn m3_the_innermost_root_wins() {
    let ix = index();
    assert_eq!(at(&ix, r"C:\Work\Mono\pkg\ui\src"), member(Some("ui"), Via::Root, None));
    assert_eq!(at(&ix, r"C:\Work\Mono\pkg\ui"), member(Some("ui"), Via::Root, None));
    assert_eq!(at(&ix, r"C:\Work\Mono\pkg\api"), member(Some("mono"), Via::Root, None), "a sibling package: the outer root");
}

#[test]
fn m4_claudes_worktree_before_its_git_file_is_its_repositorys() {
    let ix = index();
    assert_eq!(at(&ix, S03), member(Some("shop"), Via::Worktree, Some((S03, None))));
    assert_eq!(at(&ix, &format!(r"{S03}\src")), member(Some("shop"), Via::Worktree, Some((S03, None))));
    // A plain folder named `worktrees` is no worktree: the root's.
    assert_eq!(at(&ix, r"C:\Work\Shop\api\worktrees\x"), member(Some("shop"), Via::Root, None));
    // Without the adapter's rule, the folder is only inside the root.
    assert_eq!(ix.resolve(S03, None, &NoHome), member(Some("shop"), Via::Root, None));
}

#[test]
fn m5_once_its_git_file_exists_with_the_branch() {
    let ix = index_linked();
    assert_eq!(at(&ix, S03), member(Some("shop"), Via::Worktree, Some((S03, Some("worktree-kaava-s03")))));
    assert_eq!(ix.resolve(&format!(r"{S03}\src"), None, &NoHome), member(Some("shop"), Via::Worktree, Some((S03, Some("worktree-kaava-s03")))), "the linked worktree's own facts, no adapter needed");
}

#[test]
fn m6_a_linked_worktree_outside_the_repository() {
    let ix = index_linked();
    assert_eq!(at(&ix, FIX), member(Some("shop"), Via::Worktree, Some((FIX, Some("fix")))));
    assert_eq!(at(&ix, &format!(r"{FIX}\src")), member(Some("shop"), Via::Worktree, Some((FIX, Some("fix")))));
    // A monorepo's worktree is placed as the main checkout's same folder would be (M3's rule).
    assert_eq!(at(&ix, r"C:\wt\mono-fix\pkg\ui\src"), member(Some("ui"), Via::Worktree, Some((r"C:\wt\mono-fix", None))));
    assert_eq!(at(&ix, r"C:\wt\mono-fix"), member(Some("mono"), Via::Worktree, Some((r"C:\wt\mono-fix", None))));
    // Not known (no `.git` read yet), or a bare repository's (no main checkout): rule 4.
    assert_eq!(at(&index(), FIX), member(None, Via::Own, None));
    assert_eq!(at(&ix, r"C:\wt\bare-wt"), member(None, Via::Own, Some((r"C:\wt\bare-wt", Some("b")))));
}

/// A resumed isolated session starts in the worktree's folder, with no binder of its own yet
/// (Phase 1's "Deferred"): its repository's binder, never a new project.
#[test]
fn m7_a_resumed_isolated_session_is_its_repositorys() {
    for ix in [index(), index_linked()] {
        let m = at(&ix, S03);
        assert_eq!((m.binder.as_deref(), m.via), (Some("shop"), Via::Worktree));
        assert_eq!(m.worktree.map(|w| w.path), Some(S03.to_owned()));
    }
}

#[test]
fn m8_a_folder_in_no_root_and_no_repository_is_its_own() {
    assert_eq!(at(&index_linked(), r"D:\scratch\x"), member(None, Via::Own, None));
    assert_eq!(at(&index_linked(), ""), member(None, Via::Own, None), "no start folder");
}

#[test]
fn m9_a_moved_tab_stays_moved() {
    let shop_folder = r"C:\Work\Shop\api\src";
    let ix = index();
    assert_eq!(ix.resolve(shop_folder, Some("notes"), &Homes), member(Some("notes"), Via::Tab, None));
    // After a restart (the index built again from the record) and after Shop's roots change.
    let again = index();
    assert_eq!(again.resolve(shop_folder, Some("notes"), &Homes).binder.as_deref(), Some("notes"));
    let live = [Facts { session_id: 1, start: shop_folder, tab_binder: Some("notes") }, Facts { session_id: 2, start: shop_folder, tab_binder: None }];
    let mut last = HashMap::new();
    let first = ix.pass(&live, &mut last, &Homes);
    assert_eq!(first.len(), 2, "the first pass tells every tab");
    let added = ix.with_roots("shop", &[key(API).unwrap(), key(r"C:\Work\Shop\api\src").unwrap()]);
    assert_eq!(added.pass(&live, &mut last, &Homes), vec![], "a root added inside: nothing moved");
    let gone = ix.with_roots("shop", &[key(r"C:\Work\Shop\web").unwrap()]);
    assert_eq!(gone.pass(&live, &mut last, &Homes), vec![(2, member(None, Via::Own, None))], "only the tab not moved by the user follows the roots");
    // A worktree tab moved keeps its worktree.
    assert_eq!(index_linked().resolve(FIX, Some("notes"), &Homes), member(Some("notes"), Via::Tab, Some((FIX, Some("fix")))));
}

#[test]
fn m10_a_tab_whose_binder_is_forgotten_is_placed_again() {
    let ix = index();
    assert_eq!(ix.resolve(API, Some("forgotten"), &Homes), member(Some("shop"), Via::Root, None));
    assert_eq!(ix.resolve(r"D:\x", Some("forgotten"), &Homes), member(None, Via::Own, None));
}

#[test]
fn m11_a_root_removed_leaves_another_roots_tab_alone() {
    let ix = index();
    let live = [Facts { session_id: 4, start: API, tab_binder: None }];
    let saved = ix.check_save(Some("shop"), &[API, r"C:\Work\Shop\infra"], false, &live, &Homes).expect("web has no live tab");
    let next = ix.with_roots("shop", &saved.roots);
    let mut last = HashMap::new();
    ix.pass(&live, &mut last, &Homes);
    assert_eq!(next.pass(&live, &mut last, &Homes), vec![]);
    assert_eq!(next.roots("shop").unwrap().len(), 2);
}

#[test]
fn m12_a_root_removed_while_its_own_tab_is_live_is_refused() {
    let ix = index_linked();
    let web_only = [r"C:\Work\Shop\web"];
    let live = [Facts { session_id: 5, start: r"C:\Work\Shop\api\src", tab_binder: None }];
    assert_eq!(ix.check_save(Some("shop"), &web_only, false, &live, &Homes), Err(Refused::LiveTab { path: API.into(), session_id: 5 }));
    // Through a worktree of it, too.
    let wt = [Facts { session_id: 6, start: FIX, tab_binder: None }];
    assert_eq!(ix.check_save(Some("shop"), &web_only, false, &wt, &Homes), Err(Refused::LiveTab { path: API.into(), session_id: 6 }));
    // Not when the tab is Shop's by its own binder (it stays), nor when it is another binder's.
    let pinned = [Facts { session_id: 7, start: r"C:\Work\Shop\api\src", tab_binder: Some("shop") }];
    assert!(ix.check_save(Some("shop"), &web_only, false, &pinned, &Homes).is_ok());
    let moved = [Facts { session_id: 8, start: r"C:\Work\Shop\api\src", tab_binder: Some("notes") }];
    assert!(ix.check_save(Some("shop"), &web_only, false, &moved, &Homes).is_ok());
    // A root that stays, spelled another way, removes nothing.
    assert!(ix.check_save(Some("shop"), &["c:/work/shop/API", r"C:\Work\Shop\web"], false, &live, &Homes).is_ok());
}

#[test]
fn m13_another_binders_root_is_refused_then_moved() {
    let ix = index();
    assert_eq!(ix.check_save(Some("shop"), &[API, r"c:\notes\"], false, &[], &Homes), Err(Refused::Taken { path: r"c:\notes".into(), by: "notes".into() }));
    assert_eq!(ix.check_save(None, &[r"C:\Notes"], false, &[], &Homes), Err(Refused::Taken { path: r"C:\Notes".into(), by: "notes".into() }), "a new binder too");
    let saved = ix.check_save(Some("shop"), &[API, r"c:\notes\"], true, &[], &Homes).unwrap();
    assert_eq!(saved.moved, vec![("notes".to_owned(), key(r"c:\notes").unwrap())]);
    let next = ix.with_roots("shop", &saved.roots);
    assert_eq!(at(&next, r"C:\Notes\todo"), member(Some("shop"), Via::Root, None));
    assert!(next.roots("notes").unwrap().is_empty(), "Notes kept as a binder, its root gone");
    // A folder inside another binder's root is no taken root: nested roots are allowed (PB4).
    assert!(ix.check_save(Some("shop"), &[API, r"C:\Notes\sub"], false, &[], &Homes).is_ok());
    // Its own root is never taken from itself.
    assert!(ix.check_save(Some("notes"), &[r"C:\NOTES"], false, &[], &Homes).is_ok());
}

#[test]
fn m15_a_network_or_onedrive_folder_may_be_a_root() {
    let ix = index();
    let roots = [r"\\server\share\proj", r"C:\Users\someone\OneDrive\proj"];
    let saved = ix.check_save(Some("shop"), &roots, false, &[], &Homes).expect("binders write nothing there");
    let next = ix.with_roots("shop", &saved.roots);
    assert_eq!(at(&next, r"\\?\UNC\SERVER\share\proj\src").binder.as_deref(), Some("shop"));
    assert_eq!(at(&next, r"c:\users\someone\onedrive\proj").binder.as_deref(), Some("shop"));
}

#[test]
fn m16_a_subst_drives_spelling_is_its_own_key() {
    let ix = index();
    assert_eq!(at(&ix, r"S:\api"), member(None, Via::Own, None), "not resolved to C:\\Work\\Shop");
    assert!(ix.check_save(Some("notes"), &[r"S:\api"], false, &[], &Homes).is_ok(), "not taken: another key");
}

#[test]
fn caps_and_spellings_of_a_save() {
    let ix = index();
    assert_eq!(ix.check_save(Some("shop"), &[], false, &[], &Homes), Err(Refused::Empty));
    assert_eq!(ix.check_save(Some("shop"), &["rel\\x"], false, &[], &Homes), Err(Refused::NotAFolder { path: "rel\\x".into() }));
    let sixteen: Vec<String> = (0..16).map(|i| format!(r"E:\r{i}")).collect();
    let mut s: Vec<&str> = sixteen.iter().map(String::as_str).collect();
    assert_eq!(ix.check_save(Some("shop"), &s, false, &[], &Homes).map(|v| v.roots.len()), Ok(16));
    s.push(r"E:\r0\");
    assert_eq!(ix.check_save(Some("shop"), &s, false, &[], &Homes).map(|v| v.roots.len()), Ok(16), "the same folder twice is one root");
    s.push(r"E:\r16");
    assert_eq!(ix.check_save(Some("shop"), &s, false, &[], &Homes), Err(Refused::TooMany));
}

/// 64 binders of 16 roots and 64 tabs: one pass is bounded by the folders' depth, not the roots.
#[test]
fn m17_a_pass_over_64_binders_of_16_roots_takes_at_most_a_millisecond() {
    let names: Vec<(String, Vec<String>)> = (0..64).map(|b| (format!("b{b}"), (0..16).map(|r| format!(r"C:\Work\binder{b}\root{r}")).collect())).collect();
    let ix = Index::new(names.iter().map(|(id, r)| (id.as_str(), r.iter().map(String::as_str))));
    let folders: Vec<String> = (0..64).map(|s| format!(r"C:\Work\binder{s}\root{}\src\deep\er", s % 16)).collect();
    let live: Vec<Facts> = folders.iter().enumerate().map(|(i, f)| Facts { session_id: i as u32, start: f, tab_binder: None }).collect();
    let mut best = std::time::Duration::MAX;
    for _ in 0..20 {
        let mut last = HashMap::new();
        let t = std::time::Instant::now();
        let changed = ix.pass(&live, &mut last, &Homes);
        best = best.min(t.elapsed());
        assert_eq!(changed.len(), 64);
        assert!(changed.iter().all(|(id, m)| m.binder.as_deref() == Some(format!("b{id}").as_str()) && m.via == Via::Root));
    }
    println!("one pass: {best:?}");
    assert!(best <= std::time::Duration::from_millis(1), "one pass took {best:?}");
}

#[test]
fn m18_a_shell_and_a_claude_tab_in_one_worktree_are_together() {
    let ix = index_linked();
    let src = format!(r"{FIX}\src");
    let live = [Facts { session_id: 1, start: FIX, tab_binder: None }, Facts { session_id: 2, start: &src, tab_binder: None }];
    let mut last = HashMap::new();
    let all = ix.pass(&live, &mut last, &Homes);
    assert_eq!(all[0].1, all[1].1, "same binder, same worktree");
    assert_eq!(all[0].1, member(Some("shop"), Via::Worktree, Some((FIX, Some("fix")))));
}
