//! Which binder a tab is in (the binders plan, PB3 and §2.2): one rule, in the supervisor, so every
//! client gets the same answer. **Pure:** it reads no file, lists no folder and runs no git. What it
//! knows of the repositories is handed to it (the linked worktrees Task 3's reader found), and the
//! one agent-specific fact comes from the adapter ([`WorktreeHome`], PB12).
//!
//! The rule, first match wins, for a tab's start folder (`SessionInfo.cwd`):
//! 1. **the tab's own binder** (the one it was opened from or moved to), while that binder exists:
//!    `via: tab`. A tab moves only when the user moves it, never because roots changed;
//! 2. **the innermost root** that holds the folder, compared by CR4's keys (`radar/path_key.rs`:
//!    any case, `/` or `\`, `\\?\`, `.` and `..`): `via: root`. One folder belongs to one binder
//!    (PB4), and nested roots are allowed: the innermost wins;
//! 3. **a worktree of a root's repository:** the folder is in a linked worktree (known from its
//!    `.git` file), or in the agent's own worktree folder before that file exists
//!    (`<repo>\.claude\worktrees\<name>`). The folder is then placed as the same folder of the
//!    repository's main checkout would be, by rule 2: `via: worktree`. A worktree inside a root
//!    (Claude Code's, inside its repository) is the worktree's, not the root's, unless the root is
//!    itself inside the worktree;
//! 4. otherwise **a new implicit binder** for that folder: `via: own` (today's behaviour).
//!
//! Lookups walk the folder's own ancestors in a map of root keys, so a resolve costs the folder's
//! depth, whatever the number of roots (at most 64 binders of [`MAX_ROOTS`]).
//!
//! **Not resolved** (the plan's risks): subst and mapped drives (two drive letters for one folder
//! are two keys), junctions, 8.3 names.

use std::{collections::HashMap, path::Path};

use kaava_ipc::SessionId;

use crate::{
    agents::WorktreeHome,
    radar::path_key::{self, PathKey},
};

/// The most roots in one binder (§2.1).
pub const MAX_ROOTS: usize = 16;

/// A folder's key: its absolute path as spelled (`shown`) and as compared (`folded`, with no
/// trailing `\`), CR4's ([`PathKey`]). The binders' record keeps `folded` as `path_key` (PB4).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Key {
    pub shown: String,
    pub folded: String,
}

/// `path`'s key, or `None` for a path that is not absolute (or empty, or too long).
pub fn key(path: &str) -> Option<Key> {
    let k = PathKey::new(path, None)?;
    let folded = k.folded.trim_end_matches('\\').to_owned();
    Some(Key { shown: k.shown, folded })
}

/// How a tab's binder was found (PB3's rule).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Via {
    Tab,
    Root,
    Worktree,
    Own,
}

/// The worktree a tab's folder is in, when it is a linked one (or the agent's, before its `.git`
/// file exists).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreeOf {
    /// The worktree's folder, as spelled.
    pub path: String,
    /// Its branch, from its `HEAD` (none when detached, or not yet known).
    pub branch: Option<String>,
}

/// A tab's binder: `binder` is `None` for rule 4, a new implicit binder for its folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    pub binder: Option<String>,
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
    /// The binder it was opened from or moved to (PB3 rule 1), if any.
    pub tab_binder: Option<&'a str>,
}

/// Why a binder's roots are not saved (the `binder_refused` reasons this module decides; `missing`
/// is the caller's, which looks at the disk).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// No root at all.
    Empty,
    /// More than [`MAX_ROOTS`].
    TooMany,
    /// A path that is not an absolute folder path.
    NotAFolder { path: String },
    /// The folder is binder `by`'s root (PB4): **Move it here** saves again with `move`.
    Taken { path: String, by: String },
    /// Removing the root `path` would take live tab `session_id` out of the binder: the tab moves
    /// first.
    LiveTab { path: String, session_id: SessionId },
}

/// A save that may go ahead: the binder's roots, tidied (keys, in order, each once), and the roots
/// it takes from other binders (`move`), with the binder each comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Saved {
    pub roots: Vec<Key>,
    pub moved: Vec<(String, Key)>,
}

/// Every binder's roots and the linked worktrees known, for resolving (see the module docs).
#[derive(Debug, Clone, Default)]
pub struct Index {
    /// Each binder's id and roots, in order (the first is the primary).
    binders: Vec<(String, Vec<Key>)>,
    /// A root's folded key: its binder and its place in that binder's roots.
    roots: HashMap<String, (usize, usize)>,
    /// A linked worktree's folded folder: its key and facts.
    linked: HashMap<String, (Key, Linked)>,
}

/// `folded` and each folder above it, innermost first: `C:\A\B`, `C:\A`, `C:`.
fn ancestors(folded: &str) -> impl Iterator<Item = &str> {
    let mut end = Some(folded.len());
    std::iter::from_fn(move || {
        let s = &folded[..end?];
        end = s.rfind('\\').filter(|&i| i > 0);
        Some(s)
    })
}

/// What rule 3 found: the worktree's folder, its main checkout, its branch.
struct Wt {
    top: Key,
    main: Option<String>,
    branch: Option<String>,
}

impl Index {
    /// The binders (`(id, roots)`, as the record holds them, in order). A root that is no absolute
    /// path, or that an earlier binder already holds, is left out (the record's `path_key` is
    /// unique, so neither happens there).
    pub fn new<'a, B, R>(binders: B) -> Self
    where
        B: IntoIterator<Item = (&'a str, R)>,
        R: IntoIterator<Item = &'a str>,
    {
        let mut ix = Self::default();
        for (id, roots) in binders {
            let b = ix.binders.len();
            let mut keys = Vec::new();
            for k in roots.into_iter().filter_map(key) {
                if !ix.roots.contains_key(&k.folded) {
                    ix.roots.insert(k.folded.clone(), (b, keys.len()));
                    keys.push(k);
                }
            }
            ix.binders.push((id.to_owned(), keys));
        }
        ix
    }

    /// Adds the linked worktrees the repositories' files tell of (one with a folder that is no
    /// absolute path is left out; a later one for the same folder replaces it).
    pub fn with_linked(mut self, linked: impl IntoIterator<Item = Linked>) -> Self {
        for l in linked {
            if let Some(k) = key(&l.top) {
                self.linked.insert(k.folded.clone(), (k, l));
            }
        }
        self
    }

    /// Whether binder `id` exists.
    pub fn has(&self, id: &str) -> bool {
        self.binders.iter().any(|(b, _)| b == id)
    }

    /// Binder `id`'s roots, in order.
    pub fn roots(&self, id: &str) -> Option<&[Key]> {
        self.binders.iter().find(|(b, _)| b == id).map(|(_, r)| r.as_slice())
    }

    /// The innermost root that holds `folded` (a folded key): its binder's index and the root.
    fn root_of(&self, folded: &str) -> Option<(usize, &Key)> {
        ancestors(folded).find_map(|a| self.roots.get(a)).map(|&(b, i)| (b, &self.binders[b].1[i]))
    }

    /// The innermost worktree that holds `k`: a known linked one, or the agent's own.
    fn worktree_of(&self, k: &Key, home: &dyn WorktreeHome) -> Option<Wt> {
        let linked = ancestors(&k.folded).find_map(|a| self.linked.get(a));
        let agent = home.worktree_home(Path::new(&k.shown)).and_then(|h| Some((key(&h.top.to_string_lossy())?, h.repo.to_string_lossy().into_owned())));
        match (linked, agent) {
            (Some((t, l)), Some((a, _))) if t.folded.len() >= a.folded.len() => Some(Wt { top: t.clone(), main: l.main.clone(), branch: l.branch.clone() }),
            (_, Some((a, repo))) => Some(Wt { top: a, main: Some(repo), branch: None }),
            (Some((t, l)), None) => Some(Wt { top: t.clone(), main: l.main.clone(), branch: l.branch.clone() }),
            (None, None) => None,
        }
    }

    /// PB3's rule for a tab whose start folder is `start` and whose own binder is `tab_binder` (see
    /// the module docs). `home`: the tab's agent's worktree rule.
    pub fn resolve(&self, start: &str, tab_binder: Option<&str>, home: &dyn WorktreeHome) -> Member {
        self.decide(start, tab_binder, home).0
    }

    /// [`Self::resolve`], with the root rules 2 or 3 matched.
    fn decide(&self, start: &str, tab_binder: Option<&str>, home: &dyn WorktreeHome) -> (Member, Option<Key>) {
        let k = key(start);
        let wt = k.as_ref().and_then(|k| self.worktree_of(k, home));
        let worktree = wt.as_ref().map(|w| WorktreeOf { path: w.top.shown.clone(), branch: w.branch.clone() });
        let member = |b: Option<usize>, via| Member { binder: b.map(|b| self.binders[b].0.clone()), via, worktree: worktree.clone() };
        if let Some(b) = tab_binder.and_then(|t| self.binders.iter().position(|(id, _)| id == t)) {
            return (member(Some(b), Via::Tab), None);
        }
        let Some(k) = k else { return (member(None, Via::Own), None) };
        let root = self.root_of(&k.folded);
        if let Some(w) = &wt
            && root.is_none_or(|(_, r)| w.top.folded.len() > r.folded.len())
            && let Some(main) = w.main.as_deref().and_then(key)
        {
            let rel = path_key::rel_to(&k.shown, &w.top.shown);
            let mapped = if rel.is_empty() { main.folded } else { format!("{}\\{}", main.folded, path_key::fold(rel)) };
            if let Some((b, r)) = self.root_of(&mapped) {
                return (member(Some(b), Via::Worktree), Some(r.clone()));
            }
        }
        match root {
            Some((b, r)) => (member(Some(b), Via::Root), Some(r.clone())),
            None => (member(None, Via::Own), None),
        }
    }

    /// One membership pass over the live tabs (at a root's add, removal or move: §2.2): each tab's
    /// binder, and only those that differ from `last` (which is brought up to date, and keeps only
    /// the tabs in `live`). What the UI is told.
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

    /// Whether binder `id` (`None`: a new one) may have `roots`, in order (`SaveBinder`; PB4): not
    /// empty, at most [`MAX_ROOTS`], each an absolute folder path, none another binder's unless
    /// `mv` (**Move it here**), and no root removed while a live tab (of `live`) is in the binder
    /// through it. The same folder twice is kept once.
    pub fn check_save(&self, id: Option<&str>, roots: &[&str], mv: bool, live: &[Facts], home: &dyn WorktreeHome) -> Result<Saved, Refused> {
        let mut keys: Vec<Key> = Vec::new();
        for p in roots {
            let k = key(p).ok_or_else(|| Refused::NotAFolder { path: (*p).to_owned() })?;
            if !keys.iter().any(|x| x.folded == k.folded) {
                keys.push(k);
            }
        }
        if keys.is_empty() {
            return Err(Refused::Empty);
        }
        if keys.len() > MAX_ROOTS {
            return Err(Refused::TooMany);
        }
        let mut moved = Vec::new();
        for k in &keys {
            if let Some(&(b, _)) = self.roots.get(&k.folded) {
                let by = &self.binders[b].0;
                if Some(by.as_str()) != id {
                    if !mv {
                        return Err(Refused::Taken { path: k.shown.clone(), by: by.clone() });
                    }
                    moved.push((by.clone(), k.clone()));
                }
            }
        }
        if let Some(id) = id.filter(|i| self.has(i)) {
            let next = self.with_roots(id, &keys);
            for f in live {
                let (was, through) = self.decide(f.start, f.tab_binder, home);
                if was.binder.as_deref() != Some(id) || was.via == Via::Tab {
                    continue;
                }
                if next.resolve(f.start, f.tab_binder, home).binder.as_deref() != Some(id) {
                    let path = through.map_or_else(|| f.start.to_owned(), |r| r.shown);
                    return Err(Refused::LiveTab { path, session_id: f.session_id });
                }
            }
        }
        Ok(Saved { roots: keys, moved })
    }

    /// This index with binder `id`'s roots set to `roots` (a new binder, last, if there is none),
    /// each taken from any other binder that held it.
    pub fn with_roots(&self, id: &str, roots: &[Key]) -> Self {
        let taken = |k: &Key| roots.iter().any(|r| r.folded == k.folded);
        let mut binders: Vec<(String, Vec<Key>)> = self.binders.iter().map(|(b, r)| (b.clone(), if b == id { roots.to_vec() } else { r.iter().filter(|k| !taken(k)).cloned().collect() })).collect();
        if !self.has(id) {
            binders.push((id.to_owned(), roots.to_vec()));
        }
        let mut ix = Self::new(binders.iter().map(|(b, r)| (b.as_str(), r.iter().map(|k| k.shown.as_str()))));
        ix.linked = self.linked.clone();
        ix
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
        assert_eq!(ix.resolve(r"C:\x", None, &crate::agents::NoHome).via, Via::Own);
    }
}
