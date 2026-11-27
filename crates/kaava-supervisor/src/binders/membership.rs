//! Which binder a tab is in (the binders plan, PB3 and §2.2): one rule, in the supervisor, so every
//! client gets the same answer. **Pure:** it reads no file, lists no folder and runs no git. What it
//! knows of the repositories is handed to it (the linked worktrees Task 3's reader found), and the
//! one agent-specific fact comes from the adapter ([`WorktreeHome`], PB12). Its inputs are the
//! record's ([`Binder`], [`super::store::list`]) and its answer is the record's [`Via`].
//!
//! The rule, first match wins, for a tab's start folder (`SessionInfo.cwd`):
//! 1. **the tab's own binder** (the one it was opened from or moved to: `tabs.binder_id`), while
//!    that binder exists: `via: tab`. A tab moves only when the user moves it, never because roots
//!    changed;
//! 2. **the innermost root** that holds the folder, compared by CR4's keys ([`record::root_key`]:
//!    any case, `/` or `\`, `\\?\`, `.` and `..`): `via: root`. One folder belongs to one binder
//!    (PB4), and nested roots are allowed: the innermost wins. **Only an explicit binder's root
//!    holds the folders inside it;** an implicit binder's (one rule 4 made for a tab's folder)
//!    holds that folder exactly, so a one-folder project behaves as today: a tab in `C:\Work\app`
//!    never joins `C:\Work`'s implicit binder (the user's answer to question 2);
//! 3. **a worktree of a root's repository:** the folder is in a linked worktree (known from its
//!    `.git` file), or in the agent's own worktree folder before that file exists
//!    (`<repo>\.claude\worktrees\<name>`). The folder is then placed as the same folder of the
//!    repository's main checkout would be, by rule 2: `via: worktree`. An implicit binder holds the
//!    worktrees of its repository only when its root is exactly the main checkout's folder (the
//!    plan's "a repository's worktrees show under its project", PB1, M7). A worktree inside a root
//!    (Claude Code's, inside its repository) is the worktree's, not the root's, unless the root is
//!    itself inside the worktree;
//! 4. otherwise **a new implicit binder** for that folder (the store's `implicit`): `via: own`.
//!
//! Lookups walk the folder's own ancestors in a map of root keys, so a resolve costs the folder's
//! depth, whatever the number of roots (at most [`record::MAX_BINDERS`] of
//! [`record::MAX_ROOTS`]).
//!
//! **Not resolved** (the plan's risks): subst and mapped drives (two drive letters for one folder
//! are two keys), junctions, 8.3 names.

use std::{collections::HashMap, path::Path};

use kaava_ipc::SessionId;

use super::record::{self, Binder, BinderId, BinderRoot, Via};
use crate::{agents::WorktreeHome, radar::path_key};

/// A key as looked up: without the trailing `\` a drive's root keeps (`C:\`), so that each folder
/// above a key is a prefix of it.
fn lookup(key: &str) -> &str {
    key.trim_end_matches('\\')
}

/// A folder's tidied path ([`record::tidy`]) and lookup key ([`record::root_key`], [`lookup`]).
#[derive(Debug, Clone)]
struct Folder {
    path: String,
    key: String,
}

fn folder(path: &str) -> Option<Folder> {
    let path = record::tidy(path)?;
    let key = lookup(&path_key::fold(&path)).to_owned();
    Some(Folder { path, key })
}

/// The worktree a tab's folder is in, when it is a linked one (or the agent's, before its `.git`
/// file exists).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreeOf {
    /// The worktree's folder, tidied ([`record::tidy`]).
    pub path: String,
    /// Its branch, from its `HEAD` (none when detached, or not yet known).
    pub branch: Option<String>,
}

/// A tab's binder: `binder` is `None` for rule 4, a new implicit binder for its folder (the
/// store's `implicit`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    pub binder: Option<BinderId>,
    pub via: Via,
    pub worktree: Option<WorktreeOf>,
}

/// A linked worktree, as the repository's files tell it (Task 3's reader).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Linked {
    /// Its folder.
    pub top: String,
    /// Its repository's main checkout's folder; `None` for a bare repository's worktree (it has
    /// none, so rule 3 cannot place it).
    pub main: Option<String>,
    pub branch: Option<String>,
}

/// A live tab, as a membership pass sees it.
#[derive(Debug, Clone, Copy)]
pub struct Facts<'a> {
    pub session_id: SessionId,
    /// Its start folder (`SessionInfo.cwd`; "" when it has none).
    pub start: &'a str,
    /// The binder it was opened from or moved to (PB3 rule 1: `tabs.binder_id`), if any.
    pub tab_binder: Option<&'a str>,
}

/// Every binder's roots and the linked worktrees known, for resolving (see the module docs).
#[derive(Debug, Clone, Default)]
pub struct Index {
    /// Each binder's id and roots, in order (the first is the primary).
    binders: Vec<(BinderId, Vec<BinderRoot>)>,
    /// A root's lookup key: its binder and its place in that binder's roots.
    roots: HashMap<String, (usize, usize)>,
    /// Per binder (as `binders`): it is implicit, so its roots hold their own folder only (rule 2).
    implicit: Vec<bool>,
    /// A linked worktree's lookup key: its folder and facts.
    linked: HashMap<String, (Folder, Linked)>,
}

/// `key` and each folder above it, innermost first: `C:\A\B`, `C:\A`, `C:`.
fn ancestors(key: &str) -> impl Iterator<Item = &str> {
    let mut end = Some(key.len());
    std::iter::from_fn(move || {
        let s = &key[..end?];
        end = s.rfind('\\').filter(|&i| i > 0);
        Some(s)
    })
}

/// What rule 3 found: the worktree's folder, its main checkout, its branch.
struct Wt {
    top: Folder,
    main: Option<String>,
    branch: Option<String>,
}

impl Index {
    /// The binders as the record keeps them ([`super::store::list`]).
    pub fn of(binders: &[Binder]) -> Self {
        let mut ix = Self::new(binders.iter().map(|b| (b.id.as_str(), b.roots.iter().map(|r| r.path.as_str()))));
        ix.implicit = binders.iter().map(|b| !b.explicit).collect();
        ix
    }

    /// This index with the binders `ids` implicit (their roots hold their own folder only). A
    /// binder [`Self::new`] makes is explicit.
    pub fn with_implicit(mut self, ids: &[&str]) -> Self {
        self.implicit = self.binders.iter().map(|(b, _)| ids.contains(&b.as_str())).collect();
        self
    }

    fn is_implicit(&self, b: usize) -> bool {
        self.implicit.get(b).copied().unwrap_or(false)
    }

    /// The binders as `(id, roots)`, in order. A root that is no absolute path, or that an earlier
    /// binder already holds, is left out (the record's `path_key` is unique, so neither happens
    /// there).
    pub fn new<'a, B, R>(binders: B) -> Self
    where
        B: IntoIterator<Item = (&'a str, R)>,
        R: IntoIterator<Item = &'a str>,
    {
        let mut ix = Self::default();
        for (id, roots) in binders {
            let b = ix.binders.len();
            let mut kept = Vec::new();
            for r in roots.into_iter().filter_map(BinderRoot::new) {
                if let std::collections::hash_map::Entry::Vacant(e) = ix.roots.entry(lookup(&r.key).to_owned()) {
                    e.insert((b, kept.len()));
                    kept.push(r);
                }
            }
            ix.binders.push((id.to_owned(), kept));
        }
        ix
    }

    /// Adds the linked worktrees the repositories' files tell of (one with a folder that is no
    /// absolute path is left out; a later one for the same folder replaces it).
    pub fn with_linked(mut self, linked: impl IntoIterator<Item = Linked>) -> Self {
        for l in linked {
            if let Some(f) = folder(&l.top) {
                self.linked.insert(f.key.clone(), (f, l));
            }
        }
        self
    }

    /// Whether binder `id` exists.
    pub fn has(&self, id: &str) -> bool {
        self.binders.iter().any(|(b, _)| b == id)
    }

    /// Binder `id`'s roots, in order.
    pub fn roots(&self, id: &str) -> Option<&[BinderRoot]> {
        self.binders.iter().find(|(b, _)| b == id).map(|(_, r)| r.as_slice())
    }

    /// The innermost root that holds the folder of lookup key `key`: its binder's index and the root.
    /// An implicit binder's root holds only the folder `own` (rule 2: the tab's own folder; rule 3:
    /// the repository's main checkout); an explicit binder's, every folder inside it.
    fn root_of(&self, key: &str, own: &str) -> Option<(usize, &BinderRoot)> {
        ancestors(key)
            .filter_map(|a| self.roots.get(a).map(|&(b, i)| (a, b, i)))
            .find(|&(a, b, _)| !self.is_implicit(b) || a == own)
            .map(|(_, b, i)| (b, &self.binders[b].1[i]))
    }

    /// The innermost worktree that holds `f`: a known linked one, or the agent's own.
    fn worktree_of(&self, f: &Folder, home: &dyn WorktreeHome) -> Option<Wt> {
        let linked = ancestors(&f.key).find_map(|a| self.linked.get(a));
        let agent = home.worktree_home(Path::new(&f.path)).and_then(|h| Some((folder(&h.top.to_string_lossy())?, h.repo.to_string_lossy().into_owned())));
        match (linked, agent) {
            (Some((t, l)), Some((a, _))) if t.key.len() >= a.key.len() => Some(Wt { top: t.clone(), main: l.main.clone(), branch: l.branch.clone() }),
            (_, Some((a, repo))) => Some(Wt { top: a, main: Some(repo), branch: None }),
            (Some((t, l)), None) => Some(Wt { top: t.clone(), main: l.main.clone(), branch: l.branch.clone() }),
            (None, None) => None,
        }
    }

    /// PB3's rule for a tab whose start folder is `start` and whose own binder is `tab_binder` (see
    /// the module docs). `home`: the agents' worktree rule, for every tab, shell or agent (a shell
    /// in Claude Code's worktree folder is in that worktree too).
    pub fn resolve(&self, start: &str, tab_binder: Option<&str>, home: &dyn WorktreeHome) -> Member {
        self.decide(start, tab_binder, home).0
    }

    /// [`Self::resolve`], with the root rules 2 or 3 matched.
    fn decide(&self, start: &str, tab_binder: Option<&str>, home: &dyn WorktreeHome) -> (Member, Option<&BinderRoot>) {
        let f = folder(start);
        let wt = f.as_ref().and_then(|f| self.worktree_of(f, home));
        let worktree = wt.as_ref().map(|w| WorktreeOf { path: w.top.path.clone(), branch: w.branch.clone() });
        let member = |b: Option<usize>, via| Member { binder: b.map(|b| self.binders[b].0.clone()), via, worktree: worktree.clone() };
        if let Some(b) = tab_binder.and_then(|t| self.binders.iter().position(|(id, _)| id == t)) {
            return (member(Some(b), Via::Tab), None);
        }
        let Some(f) = f else { return (member(None, Via::Own), None) };
        let root = self.root_of(&f.key, &f.key);
        if let Some(w) = &wt
            && root.is_none_or(|(_, r)| w.top.key.len() > lookup(&r.key).len())
            && let Some(main) = w.main.as_deref().and_then(folder)
        {
            let rel = path_key::rel_to(&f.path, &w.top.path);
            let mapped = if rel.is_empty() { main.key.clone() } else { format!("{}\\{}", main.key, path_key::fold(rel)) };
            if let Some((b, r)) = self.root_of(&mapped, &main.key) {
                return (member(Some(b), Via::Worktree), Some(r));
            }
        }
        match root {
            Some((b, r)) => (member(Some(b), Via::Root), Some(r)),
            None => (member(None, Via::Own), None),
        }
    }

    /// One membership pass over the live tabs (at spawn, at restore, and when a root is added,
    /// removed or moved: §2.2): each tab's binder, and only those that differ from `last` (which is
    /// brought up to date, and keeps only the tabs in `live`). What the UI is told.
    pub fn pass(&self, live: &[Facts], last: &mut HashMap<SessionId, Member>, home: &dyn WorktreeHome) -> Vec<(SessionId, Member)> {
        let mut changed = Vec::new();
        for f in live {
            let m = self.resolve(f.start, f.tab_binder, home);
            if last.get(&f.session_id) != Some(&m) {
                last.insert(f.session_id, m.clone());
                changed.push((f.session_id, m));
            }
        }
        last.retain(|id, _| live.iter().any(|f| f.session_id == *id));
        changed
    }

    /// The live tab (of `live`) that is in its binder through the root whose key is `root_key`
    /// (rule 2, or rule 3 through a worktree of it), if any: the store's `live_in` for a root
    /// being removed (M12). A tab in its binder by its own (rule 1) is not, as it stays.
    pub fn live_in(&self, root_key: &str, live: &[Facts], home: &dyn WorktreeHome) -> Option<SessionId> {
        let want = lookup(root_key);
        live.iter().find(|f| self.decide(f.start, f.tab_binder, home).1.is_some_and(|r| lookup(&r.key) == want)).map(|f| f.session_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ancestors_are_innermost_first_and_stop_at_the_drive_or_share() {
        assert_eq!(ancestors(r"C:\A\B").collect::<Vec<_>>(), [r"C:\A\B", r"C:\A", "C:"]);
        assert_eq!(ancestors("C:").collect::<Vec<_>>(), ["C:"]);
        assert_eq!(ancestors(r"\\S\SH\X").collect::<Vec<_>>(), [r"\\S\SH\X", r"\\S\SH", r"\\S", r"\"]);
    }

    #[test]
    fn a_drive_root_is_a_root_of_everything_on_it() {
        let ix = Index::new([("all", [r"D:\"])]);
        assert_eq!(ix.resolve(r"d:\x\y", None, &crate::agents::NoHome).binder.as_deref(), Some("all"));
        assert_eq!(ix.resolve(r"D:\", None, &crate::agents::NoHome).binder.as_deref(), Some("all"));
        assert_eq!(ix.resolve(r"C:\x", None, &crate::agents::NoHome).via, Via::Own);
    }
}
