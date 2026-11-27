//! The binders plan's membership matrix (Task 2, gate W6: 0 wrong across M1–M18), against the pure
//! rule in `binders/membership.rs`. The folders are names only: membership reads nothing, so none
//! of them needs to exist (M14's unreadable `.git` file, which does, is in `binders_worktrees.rs`).
//! The saves (M11–M13, M15, M16) go through the record's own `store::save` in a scratch
//! `state.db`, with membership as its `live_in`: how the two plug together.

use std::{collections::HashMap, sync::Arc};

use kaava_supervisor::{
    agents::{NoHome, claude::worktree::Homes},
    binders::{
        membership::{Facts, Index, Linked, Member, WorktreeOf},
        record::{BinderId, Refusal, Via, root_key},
        store::{self, Probe, SaveRequest},
    },
    state::Db,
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
    index().with_linked(index_linked_facts())
}

fn index_linked_facts() -> [Linked; 4] {
    [
        Linked { top: S03.into(), main: Some(API.into()), branch: Some("worktree-kaava-s03".into()) },
        Linked { top: FIX.into(), main: Some(API.into()), branch: Some("fix".into()) },
        Linked { top: r"C:\wt\mono-fix".into(), main: Some(r"C:\Work\Mono".into()), branch: None },
        Linked { top: r"C:\wt\bare-wt".into(), main: None, branch: Some("b".into()) },
    ]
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
    let added = Index::new([("shop", vec![API, r"C:\Work\Shop\api\src"]), ("notes", vec![r"C:\Notes"])]);
    assert_eq!(added.pass(&live, &mut last, &Homes), vec![], "a root added inside: nothing moved");
    let gone = Index::new([("shop", vec![r"C:\Work\Shop\web"]), ("notes", vec![r"C:\Notes"])]);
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

/// The record (W-A's `store`, Task 1) in a scratch `state.db`, holding [`binders`]; each binder
/// known here by its name, there by its id.
struct Record {
    _dir: tempfile::TempDir,
    db: Db,
    ids: Vec<(&'static str, BinderId)>,
}

impl Record {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut db = Db::open(dir.path(), Arc::new(|| 1_764_072_000_000)).unwrap().0;
        let mut ids = Vec::new();
        for (name, roots) in binders() {
            let req = SaveRequest { name: Some(name.into()), roots: roots.iter().map(|r| r.to_string()).collect(), ..Default::default() };
            ids.push((name, store::save(&mut db, &req, &|_| Probe::Folder, &|_| false).unwrap().unwrap()));
        }
        Self { _dir: dir, db, ids }
    }

    fn id(&self, name: &str) -> BinderId {
        self.ids.iter().find(|(n, _)| *n == name).unwrap().1.clone()
    }

    fn name(&self, id: &str) -> &'static str {
        self.ids.iter().find(|(_, i)| i == id).map_or("?", |(n, _)| n)
    }

    /// Membership over what the record holds now, with the linked worktrees.
    fn index(&mut self) -> Index {
        Index::of(&store::list(&mut self.db).unwrap()).with_linked(index_linked_facts())
    }

    /// `store::save` of binder `name`'s (`None`: a new one's) roots, with membership's answer over
    /// `live` as its `live_in`; the refusal's binder by name.
    fn save(&mut self, name: Option<&str>, roots: &[&str], take: bool, live: &[Facts]) -> Result<(), Refusal> {
        let ix = self.index();
        let live_in = |k: &str| ix.live_in(k, live, &Homes).is_some();
        let req = SaveRequest { id: name.map(|n| self.id(n)), roots: roots.iter().map(|r| r.to_string()).collect(), take, ..Default::default() };
        match store::save(&mut self.db, &req, &|_| Probe::Folder, &live_in).unwrap() {
            Ok(_) => Ok(()),
            Err(Refusal::Taken { path, by }) => Err(Refusal::Taken { path, by: self.name(&by).to_owned() }),
            Err(r) => Err(r),
        }
    }

    /// Where a tab in `folder` is now, by binder name.
    fn at(&mut self, folder: &str) -> (Option<&'static str>, Via) {
        let m = self.index().resolve(folder, None, &Homes);
        (m.binder.as_deref().map(|b| self.name(b)), m.via)
    }
}

#[test]
fn m11_a_root_removed_leaves_another_roots_tab_alone() {
    let mut rec = Record::new();
    let live = [Facts { session_id: 4, start: API, tab_binder: None }];
    let mut last = HashMap::new();
    rec.index().pass(&live, &mut last, &Homes);
    assert_eq!(rec.save(Some("shop"), &[API, r"C:\Work\Shop\infra"], false, &live), Ok(()), "web has no live tab");
    assert_eq!(rec.index().pass(&live, &mut last, &Homes), vec![]);
    assert_eq!(rec.index().roots(&rec.id("shop")).unwrap().len(), 2);
}

#[test]
fn m12_a_root_removed_while_its_own_tab_is_live_is_refused() {
    let mut rec = Record::new();
    let web_only = [r"C:\Work\Shop\web"];
    let refused = Err(Refusal::LiveTab { path: Some(API.into()) });
    let live = [Facts { session_id: 5, start: r"C:\Work\Shop\api\src", tab_binder: None }];
    assert_eq!(rec.save(Some("shop"), &web_only, false, &live), refused);
    // Through a worktree of it, too.
    let wt = [Facts { session_id: 6, start: FIX, tab_binder: None }];
    assert_eq!(rec.save(Some("shop"), &web_only, false, &wt), refused);
    assert_eq!(rec.index().live_in(&root_key(API).unwrap(), &wt, &Homes), Some(6));
    // A root that stays, spelled another way, removes nothing.
    assert_eq!(rec.save(Some("shop"), &["c:/work/shop/API", r"C:\Work\Shop\web"], false, &live), Ok(()));
    // Not when the tab is Shop's by its own binder (it stays), nor when it is another binder's.
    let shop = rec.id("shop");
    let pinned = [Facts { session_id: 7, start: r"C:\Work\Shop\api\src", tab_binder: Some(&shop) }];
    assert_eq!(rec.index().live_in(&root_key(API).unwrap(), &pinned, &Homes), None);
    let notes = rec.id("notes");
    let moved = [Facts { session_id: 8, start: r"C:\Work\Shop\api\src", tab_binder: Some(&notes) }];
    assert_eq!(rec.save(Some("shop"), &web_only, false, &moved), Ok(()));
    assert_eq!(rec.at(r"C:\Work\Shop\api\src"), (None, Via::Own), "api is no root now");
}

#[test]
fn m13_another_binders_root_is_refused_then_moved() {
    let mut rec = Record::new();
    assert_eq!(rec.save(Some("shop"), &[API, r"c:\notes\"], false, &[]), Err(Refusal::Taken { path: r"c:\notes".into(), by: "notes".into() }));
    assert_eq!(rec.save(None, &[r"C:\Notes"], false, &[]), Err(Refusal::Taken { path: r"C:\Notes".into(), by: "notes".into() }), "a new binder too");
    assert_eq!(rec.at(r"C:\Notes\todo"), (Some("notes"), Via::Root));
    assert_eq!(rec.save(Some("shop"), &[API, r"c:\notes\"], true, &[]), Ok(()));
    assert_eq!(rec.at(r"C:\Notes\todo"), (Some("shop"), Via::Root), "moved here");
    // A folder inside another binder's root is no taken root: nested roots are allowed (PB4).
    assert_eq!(rec.save(Some("mono"), &[r"C:\Work\Mono", r"C:\Work\Shop\api\sub"], false, &[]), Ok(()));
    assert_eq!(rec.at(r"C:\Work\Shop\api\sub\x"), (Some("mono"), Via::Root), "the innermost");
    // Its own root is never taken from itself.
    assert_eq!(rec.save(Some("ui"), &[r"C:\WORK\MONO\PKG\UI"], false, &[]), Ok(()));
}

#[test]
fn m15_a_network_or_onedrive_folder_may_be_a_root() {
    let mut rec = Record::new();
    assert_eq!(rec.save(Some("shop"), &[r"\\server\share\proj", r"C:\Users\someone\OneDrive\proj"], false, &[]), Ok(()), "binders write nothing there");
    assert_eq!(rec.at(r"\\?\UNC\SERVER\share\proj\src"), (Some("shop"), Via::Root));
    assert_eq!(rec.at(r"c:\users\someone\onedrive\proj"), (Some("shop"), Via::Root));
}

#[test]
fn m16_a_subst_drives_spelling_is_its_own_key() {
    let mut rec = Record::new();
    assert_eq!(rec.at(r"S:\api"), (None, Via::Own), "not resolved to C:\\Work\\Shop");
    assert_eq!(rec.save(Some("notes"), &[r"S:\api"], false, &[]), Ok(()), "not taken: another key");
    assert_eq!(rec.at(r"C:\Work\Shop\api"), (Some("shop"), Via::Root));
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

// ---- Lane W-A: implicit binders hold their own folder only (the user's answer to question 2) ----

/// A binder as the record keeps it, explicit or implicit (rule 4's, made for a tab's folder).
fn kept(id: &str, explicit: bool, roots: &[&str]) -> kaava_supervisor::binders::record::Binder {
    use kaava_supervisor::binders::record::{Binder, BinderRoot};
    Binder { id: id.into(), name: None, explicit, open: true, position: Some(0), roots: roots.iter().map(|r| BinderRoot::new(r).unwrap()).collect(), created_at: 0, last_opened_at: None }
}

/// M19: a folder inside an implicit binder's folder is not in it: a tab in `C:\Work\app` gets a
/// binder of its own, as a one-folder project does today, while one in `C:\Work` itself is
/// `C:\Work`'s (the boundary).
#[test]
fn m19_a_folder_nested_under_an_implicit_binders_folder_is_its_own() {
    let ix = Index::of(&[kept("work", false, &[r"C:\Work"])]);
    assert_eq!(at(&ix, r"C:\Work\app"), member(None, Via::Own, None));
    assert_eq!(at(&ix, r"C:\Work\app\src"), member(None, Via::Own, None));
    assert_eq!(at(&ix, r"c:\work\"), member(Some("work"), Via::Root, None), "its own folder, however spelled");
    // The same through `with_implicit` (the matrix's own binders).
    let ix = Index::new([("work", [r"C:\Work"])]).with_implicit(&["work"]);
    assert_eq!(at(&ix, r"C:\Work\app"), member(None, Via::Own, None));
}

/// M20: the same folder under an explicit binder's root (one the user made) is in it: rule 2's
/// innermost match is for the user's binders.
#[test]
fn m20_a_folder_nested_under_an_explicit_binders_root_is_in_it() {
    let ix = Index::of(&[kept("work", true, &[r"C:\Work"])]);
    assert_eq!(at(&ix, r"C:\Work\app"), member(Some("work"), Via::Root, None));
    assert_eq!(at(&ix, r"C:\Work\app\src"), member(Some("work"), Via::Root, None));
    // An explicit outer root holds a folder past an implicit inner one; the inner holds its own.
    let ix = Index::of(&[kept("mono", true, &[r"C:\Work\Mono"]), kept("pkg", false, &[r"C:\Work\Mono\pkg"])]);
    assert_eq!(at(&ix, r"C:\Work\Mono\pkg\src"), member(Some("mono"), Via::Root, None));
    assert_eq!(at(&ix, r"C:\Work\Mono\pkg"), member(Some("pkg"), Via::Root, None));
}

/// M21: a repository's worktrees show under its project even when that project is implicit (the
/// plan's PB1 "a repository's worktrees show under its project", M7): rule 3 maps them to the main
/// checkout, which the implicit binder holds exactly. A folder inside the checkout that is no
/// worktree is still its own.
#[test]
fn m21_an_implicit_binder_of_the_main_checkout_holds_its_worktrees_only() {
    let ix = Index::of(&[kept("api", false, &[API])]).with_linked(index_linked_facts());
    assert_eq!(at(&ix, S03), member(Some("api"), Via::Worktree, Some((S03, Some("worktree-kaava-s03")))));
    assert_eq!(at(&ix, &format!(r"{S03}\src")), member(Some("api"), Via::Worktree, Some((S03, Some("worktree-kaava-s03")))));
    assert_eq!(at(&ix, FIX), member(Some("api"), Via::Worktree, Some((FIX, Some("fix")))));
    assert_eq!(at(&ix, &format!(r"{API}\src")), member(None, Via::Own, None), "inside the checkout, no worktree");
    // An implicit binder of a folder inside the checkout holds no worktree of the repository.
    let ix = Index::of(&[kept("src", false, &[&format!(r"{API}\src")])]).with_linked(index_linked_facts());
    assert_eq!(at(&ix, &format!(r"{FIX}\src")).binder, None);
}
