//! The touch index (the radar plan, §2.1), pure: which session's agents edited which file since it
//! was last clean. No file, thread or clock of its own (every time is given).
//!
//! - **Fed by the Spy's records** ([`TouchIndex::edit_called`], [`TouchIndex::edit_done`]): each edit
//!   call of a lead or a subagent, its result (the file is written by then), and Claude's own file
//!   history (`file-history-delta`). A `Read` or a `Grep` is never a touch: only edit calls reach it.
//! - **Cleared by the repo watcher's status** ([`TouchIndex::status`], CR2): a file the status does
//!   not list as changed loses its touches, but only those whose last result came before the status
//!   began (a status that began earlier may not show the write yet). A touch still waiting for its
//!   result (a permission prompt) is never cleared. A touch read later than a status (the Spy's
//!   catch-up after a restart) is checked against the last status at once.
//! - **Keyed by path** ([`super::path_key`]): a file in a known worktree by its root and relative
//!   path, any other by its full path; a root learned later takes its files.
//! - **Bounds:** [`FILES_PER_SESSION`] files per session (its oldest settled ones, then its oldest,
//!   dropped first) and [`TOUCHERS_PER_FILE`] sessions' and subagents' touches per file; each edit
//!   is O(1) (one hash lookup), a status O(the files touched in that worktree).

use std::{
    collections::{HashMap, VecDeque, hash_map::DefaultHasher},
    hash::{BuildHasherDefault, Hash, Hasher},
};

use kaava_ipc::{SessionId, TouchedFile};

use super::{
    path_key::{PathKey, Roots, fold, rel_to},
    status::DirtySet,
};

/// The most files one session's touches are kept for.
pub const FILES_PER_SESSION: usize = 2000;
/// The most touches (a session's lead or one of its subagents each) kept per file.
pub const TOUCHERS_PER_FILE: usize = 64;
/// The most edit calls awaiting their result kept (one never answered can't grow it).
const OPEN_MAX: usize = 256;
/// A touch's `child` for the session's lead.
pub const LEAD: u32 = 0;

/// One session's (lead's or subagent's) edits of one file since it was last clean.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Touch {
    pub session: SessionId,
    /// [`LEAD`], or a subagent ([`TouchIndex::child_name`]).
    pub child: u32,
    /// Edit calls that named it (a file only the file history named: one).
    pub edits: u16,
    /// Edit calls with no result yet.
    pub open: u16,
    /// Its first and last edit calls (Unix ms).
    pub first_at: u64,
    pub last_at: u64,
    /// Its last result (Unix ms; 0 before the first): the file is written by then.
    pub done_at: u64,
}

impl Touch {
    /// Every edit call it made has its result.
    pub fn settled(&self) -> bool {
        self.open == 0
    }
}

/// A change on disk no edit call explained (the radar plan's L2, Task 3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskChange {
    /// The last one (Unix ms).
    pub at: u64,
    /// The sessions working in that worktree then, none of them a toucher of the file.
    pub suspects: Vec<SessionId>,
    /// How many such changes since the file was last clean.
    pub count: u16,
}

/// A touched file.
#[derive(Debug, Clone)]
pub struct Entry {
    /// Its worktree ([`Roots`] index), if known.
    pub root: Option<u32>,
    /// As spelled: relative to the root when it has one, else whole.
    path: Box<str>,
    pub touches: Vec<Touch>,
    pub disk: Option<Box<DiskChange>>,
}

impl Entry {
    /// Its path relative to its root (or whole), as spelled.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// Its worktree's index in [`TouchIndex::roots`], if known.
    pub fn root(&self) -> Option<usize> {
        self.root.map(|r| r as usize)
    }
}

/// A status's time and changed files, per worktree.
#[derive(Debug, Clone)]
struct Seen {
    started: u64,
    dirty: DirtySet,
}

/// The key is a hash of the folded path already: hashed again by nothing.
#[derive(Default)]
struct Id(u64);

impl Hasher for Id {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, b: &[u8]) {
        for &x in b {
            self.0 = (self.0 << 8) | u64::from(x);
        }
    }
    fn write_u64(&mut self, n: u64) {
        self.0 = n;
    }
}

/// The index (see the module docs).
#[derive(Default)]
pub struct TouchIndex {
    /// By the hash of the file's folded full path.
    files: HashMap<u64, Entry, BuildHasherDefault<Id>>,
    roots: Roots,
    seen: HashMap<usize, Seen>,
    /// Files each session has touches on.
    per_session: HashMap<SessionId, usize>,
    /// Edit calls awaiting their result: who, the call's id, and the file.
    open: VecDeque<(SessionId, u32, Box<str>, u64)>,
    children: Vec<Box<str>>,
    child_ids: HashMap<Box<str>, u32>,
    /// Hash lookups of a path (each edit, result and disk change is one): the cost counter.
    pub lookups: u64,
    /// Changed by every change to what the index holds: the model runs only when it moved.
    pub generation: u64,
}

fn hash(folded: &str) -> u64 {
    let mut h = DefaultHasher::new();
    folded.hash(&mut h);
    h.finish()
}

impl TouchIndex {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn roots(&self) -> &Roots {
        &self.roots
    }

    /// Subagent `c`'s id (the Spy's, its meta file's), `None` for the lead.
    pub fn child_name(&self, c: u32) -> Option<&str> {
        c.checked_sub(1).and_then(|i| self.children.get(i as usize)).map(|s| &**s)
    }

    fn child_id(&mut self, child: Option<&str>) -> u32 {
        let Some(c) = child else { return LEAD };
        if let Some(&i) = self.child_ids.get(c) {
            return i;
        }
        self.children.push(c.into());
        let i = self.children.len() as u32;
        self.child_ids.insert(c.into(), i);
        i
    }

    /// The file's full path, as spelled.
    pub fn full_path(&self, e: &Entry) -> String {
        match e.root.and_then(|r| self.roots.get(r as usize)) {
            Some(r) => format!("{}\\{}", r.shown, e.path),
            None => e.path.to_string(),
        }
    }

    /// Every touched file, by its key.
    pub fn entries(&self) -> impl Iterator<Item = (u64, &Entry)> {
        self.files.iter().map(|(k, e)| (*k, e))
    }

    /// The file `key` names, if touched.
    pub fn entry(&self, key: &PathKey) -> Option<&Entry> {
        let h = hash(&key.folded);
        self.files.get(&h).filter(|e| fold(&self.full_path(e)) == key.folded)
    }

    /// The file whose folded full path is `folded`, by one hash lookup (counted in [`Self::lookups`]).
    pub fn lookup(&mut self, folded: &str) -> Option<u64> {
        self.lookups += 1;
        let h = hash(folded);
        let e = self.files.get(&h)?;
        (fold(&self.full_path(e)) == folded).then_some(h)
    }

    pub fn entry_by_id(&self, id: u64) -> Option<&Entry> {
        self.files.get(&id)
    }

    /// Changes file `id`'s disk note (Task 3's L2 candidate) with `f`, if the file is still touched.
    pub fn disk_note(&mut self, id: u64, f: impl FnOnce(&mut Option<Box<DiskChange>>)) {
        if let Some(e) = self.files.get_mut(&id) {
            f(&mut e.disk);
            self.generation += 1;
        }
    }

    /// Whether the last status of the entry's worktree lists it as changed (`None`: no status).
    pub fn dirty(&self, e: &Entry) -> Option<bool> {
        let s = self.seen.get(&(e.root? as usize))?;
        Some(s.dirty.contains(&fold(&e.path)))
    }

    /// The worktree at `root` of the repository whose common git folder is `common` (as git prints
    /// both): its files are keyed to it from now on.
    pub fn add_root(&mut self, root: &str, common: &str) -> usize {
        let (i, new) = self.roots.add(root, common);
        if new {
            self.relocate();
        }
        i
    }

    /// Each file keyed to its innermost known root again (a root was added).
    fn relocate(&mut self) {
        let keys: Vec<u64> = self.files.keys().copied().collect();
        for k in keys {
            let e = &self.files[&k];
            let full = self.full_path(e);
            let at = self.roots.locate(&fold(&full));
            if at.map(|r| r as u32) != e.root {
                let path = match at.and_then(|r| self.roots.get(r)) {
                    Some(r) => rel_to(&full, &r.shown).into(),
                    None => full.into(),
                };
                let e = self.files.get_mut(&k).expect("listed");
                e.root = at.map(|r| r as u32);
                e.path = path;
            }
        }
        self.generation += 1;
    }

    /// An edit call `id` (`None`: a `file-history-delta`, which has no result) of session
    /// `session`'s lead (`child` `None`) or subagent named file `key` at `at` (Unix ms).
    pub fn edit_called(&mut self, session: SessionId, child: Option<&str>, id: Option<&str>, key: &PathKey, at: u64) {
        let child = self.child_id(child);
        self.lookups += 1;
        let h = hash(&key.folded);
        match self.files.get(&h) {
            Some(e) if fold(&self.full_path(e)) != key.folded => return, // another file with the same hash: not kept
            Some(_) => {}
            None => {
                let root = self.roots.locate(&key.folded);
                let path = match root.and_then(|r| self.roots.get(r)) {
                    Some(r) => rel_to(&key.shown, &r.shown).into(),
                    _ => key.shown.as_str().into(),
                };
                self.files.insert(h, Entry { root: root.map(|r| r as u32), path, touches: Vec::with_capacity(1), disk: None });
            }
        }
        let e = self.files.get_mut(&h).expect("present");
        let new = match e.touches.iter_mut().find(|t| t.session == session && t.child == child) {
            Some(t) => {
                t.first_at = t.first_at.min(at);
                t.last_at = t.last_at.max(at);
                if id.is_some() {
                    t.edits = t.edits.saturating_add(1);
                }
                false
            }
            None => {
                if e.touches.len() >= TOUCHERS_PER_FILE
                    && let Some(i) = (0..e.touches.len()).min_by_key(|&i| e.touches[i].last_at)
                {
                    let gone = e.touches.remove(i);
                    if !e.touches.iter().any(|t| t.session == gone.session) {
                        dec(&mut self.per_session, gone.session);
                    }
                }
                let first_of_session = !e.touches.iter().any(|t| t.session == session);
                e.touches.push(Touch { session, child, edits: 1, open: 0, first_at: at, last_at: at, done_at: 0 });
                first_of_session
            }
        };
        let t = e.touches.iter_mut().find(|t| t.session == session && t.child == child).expect("present");
        match id {
            Some(id) => {
                t.open = t.open.saturating_add(1);
                self.open.push_back((session, child, id.into(), h));
                if self.open.len() > OPEN_MAX
                    && let Some((s, c, _, f)) = self.open.pop_front()
                {
                    // Never answered: no longer awaited.
                    if let Some(t) = self.files.get_mut(&f).and_then(|e| e.touches.iter_mut().find(|t| t.session == s && t.child == c)) {
                        t.open = t.open.saturating_sub(1);
                    }
                }
            }
            // The file history's backup: no result follows.
            None => t.done_at = t.done_at.max(at),
        }
        if new {
            *self.per_session.entry(session).or_default() += 1;
            if self.per_session[&session] > FILES_PER_SESSION {
                self.evict(session, h);
            }
        }
        self.generation += 1;
        self.drop_if_clean(h);
    }

    /// Edit call `id`'s result came at `at` (`failed`: it was an error, and wrote nothing).
    pub fn edit_done(&mut self, session: SessionId, child: Option<&str>, id: &str, at: u64, failed: bool) {
        let child = self.child_id(child);
        let Some(i) = self.open.iter().position(|(s, c, o, _)| *s == session && *c == child && &**o == id) else { return };
        let (_, _, _, h) = self.open.remove(i).expect("found");
        self.lookups += 1;
        let Some(e) = self.files.get_mut(&h) else { return };
        let Some(ti) = e.touches.iter().position(|t| t.session == session && t.child == child) else { return };
        let t = &mut e.touches[ti];
        t.open = t.open.saturating_sub(1);
        if failed {
            t.edits = t.edits.saturating_sub(1);
            if t.edits == 0 && t.open == 0 {
                e.touches.remove(ti);
                self.after_removal(h, session);
                self.generation += 1;
                return;
            }
        } else {
            t.done_at = t.done_at.max(at);
        }
        self.generation += 1;
        self.drop_if_clean(h);
    }

    /// Drops the touches of file `h` the last status of its worktree shows clean.
    fn drop_if_clean(&mut self, h: u64) {
        let Some(e) = self.files.get(&h) else { return };
        let Some(seen) = e.root.and_then(|r| self.seen.get(&(r as usize))) else { return };
        if seen.dirty.contains(&fold(&e.path)) {
            return;
        }
        let started = seen.started;
        let e = self.files.get_mut(&h).expect("present");
        let before: Vec<SessionId> = e.touches.iter().map(|t| t.session).collect();
        e.touches.retain(|t| !(t.settled() && t.done_at < started));
        if e.touches.len() != before.len() {
            for s in dedup(before) {
                self.after_removal(h, s);
            }
            self.generation += 1;
        }
    }

    /// After touches of `session` on file `h` went: its count, and the file if none is left.
    fn after_removal(&mut self, h: u64, session: SessionId) {
        let Some(e) = self.files.get(&h) else { return };
        if !e.touches.iter().any(|t| t.session == session) {
            dec(&mut self.per_session, session);
        }
        if e.touches.is_empty() {
            self.files.remove(&h);
        }
    }

    /// Session `session` is over its [`FILES_PER_SESSION`]: its touch on its oldest settled file
    /// (else its oldest) goes, never on `keep` (the one just added).
    fn evict(&mut self, session: SessionId, keep: u64) {
        let mut best: Option<(bool, u64, u64)> = None; // (pending, last_at, file)
        for (&h, e) in &self.files {
            if h == keep {
                continue;
            }
            let mine: Vec<&Touch> = e.touches.iter().filter(|t| t.session == session).collect();
            if mine.is_empty() {
                continue;
            }
            let pending = mine.iter().any(|t| !t.settled());
            let last = mine.iter().map(|t| t.last_at).max().unwrap_or(0);
            if best.is_none_or(|b| (pending, last) < (b.0, b.1)) {
                best = Some((pending, last, h));
            }
        }
        if let Some((_, _, h)) = best
            && let Some(e) = self.files.get_mut(&h)
        {
            e.touches.retain(|t| t.session != session);
            self.after_removal(h, session);
        }
    }

    /// Forgets what session `session`'s lead (`child` `None`) or subagent said: its transcript was
    /// read again from its start (it says it again).
    pub fn forget(&mut self, session: SessionId, child: Option<&str>) {
        let c = self.child_id(child);
        self.remove_where(|t| t.session == session && t.child == c);
        self.open.retain(|(s, ch, _, _)| !(*s == session && *ch == c));
    }

    /// Session `session` is gone (its tab closed): every touch of it.
    pub fn remove_session(&mut self, session: SessionId) {
        self.remove_where(|t| t.session == session);
        self.open.retain(|(s, _, _, _)| *s != session);
        self.per_session.remove(&session);
    }

    fn remove_where(&mut self, gone: impl Fn(&Touch) -> bool) {
        let keys: Vec<u64> = self.files.keys().copied().collect();
        let mut changed = false;
        for h in keys {
            let e = self.files.get_mut(&h).expect("listed");
            let removed: Vec<SessionId> = e.touches.iter().filter(|t| gone(t)).map(|t| t.session).collect();
            if removed.is_empty() {
                continue;
            }
            e.touches.retain(|t| !gone(t));
            changed = true;
            for s in dedup(removed) {
                self.after_removal(h, s);
            }
        }
        if changed {
            self.generation += 1;
        }
    }

    /// The repo watcher's status of the worktree at `root` (of the repository at `common`), begun at
    /// `started` (Unix ms): its changed files `dirty` (`None`: it failed, and says nothing). Every
    /// touch on a file it shows clean, settled before it began, goes (CR2).
    pub fn status(&mut self, root: &str, common: &str, started: u64, dirty: Option<DirtySet>) {
        let r = self.add_root(root, common);
        let Some(dirty) = dirty else { return };
        self.seen.insert(r, Seen { started, dirty });
        let keys: Vec<u64> = self.files.iter().filter(|(_, e)| e.root == Some(r as u32)).map(|(k, _)| *k).collect();
        for h in keys {
            self.drop_if_clean(h);
        }
        // A file shown changed keeps its disk note; one gone clean took it with it.
        self.generation += 1;
    }

    /// The files session `session`'s agents edited since each was last clean, the latest first
    /// (the review cards' "Files another agent also touched", the Isolate preview's list).
    pub fn touched_files(&self, session: SessionId) -> Vec<TouchedFile> {
        // Who edited each repository-relative path, by repository: a merge overlap across
        // worktrees.
        let mut by_rel: HashMap<(String, String), Vec<(usize, SessionId)>> = HashMap::new();
        for e in self.files.values() {
            if let Some(r) = e.root.and_then(|r| self.roots.get(r as usize).map(|x| (r as usize, x))) {
                for t in &e.touches {
                    by_rel.entry((r.1.repo.clone(), fold(&e.path))).or_default().push((r.0, t.session));
                }
            }
        }
        let mut out: Vec<TouchedFile> = Vec::new();
        for e in self.files.values() {
            let mine: Vec<&Touch> = e.touches.iter().filter(|t| t.session == session).collect();
            if mine.is_empty() {
                continue;
            }
            let also_by = dedup(e.touches.iter().filter(|t| t.session != session).map(|t| t.session).collect());
            let also_elsewhere = match e.root.and_then(|r| self.roots.get(r as usize).map(|x| (r as usize, x))) {
                Some((r, root)) => dedup(by_rel.get(&(root.repo.clone(), fold(&e.path))).map_or_else(Vec::new, |v| v.iter().filter(|(w, s)| *w != r && *s != session).map(|(_, s)| *s).collect())),
                None => Vec::new(),
            };
            out.push(TouchedFile {
                path: self.full_path(e),
                at: mine.iter().map(|t| t.last_at).max().unwrap_or(0),
                edits: mine.iter().fold(0u16, |a, t| a.saturating_add(t.edits)),
                dirty: self.dirty(e),
                also_by,
                also_elsewhere,
            });
        }
        out.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| a.path.cmp(&b.path)));
        out
    }

    /// Files with touches of `session` (tests and the bounds).
    pub fn files_of(&self, session: SessionId) -> usize {
        self.per_session.get(&session).copied().unwrap_or(0)
    }

    /// Files touched.
    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// An estimate of the heap the index holds (X5's bound): its tables' buckets (a power of two,
    /// an eighth of them kept free), each path and touch list.
    pub fn heap_bytes(&self) -> usize {
        use std::mem::size_of;
        let buckets = (self.files.capacity() * 8 / 7).next_power_of_two();
        let table = buckets * (size_of::<u64>() + size_of::<Entry>() + 1);
        let each: usize = self.files.values().map(|e| e.path.len() + e.touches.capacity() * size_of::<Touch>() + e.disk.as_ref().map_or(0, |d| size_of::<DiskChange>() + d.suspects.capacity() * 4)).sum();
        let sessions = self.per_session.capacity() * (size_of::<SessionId>() + size_of::<usize>() + 1);
        let open = self.open.capacity() * size_of::<(SessionId, u32, Box<str>, u64)>() + self.open.iter().map(|o| o.2.len()).sum::<usize>();
        let children = self.children.iter().map(|c| 2 * c.len() + 40).sum::<usize>();
        table + each + sessions + open + children
    }
}

fn dec(m: &mut HashMap<SessionId, usize>, s: SessionId) {
    if let Some(n) = m.get_mut(&s) {
        *n = n.saturating_sub(1);
        if *n == 0 {
            m.remove(&s);
        }
    }
}

fn dedup(mut v: Vec<SessionId>) -> Vec<SessionId> {
    v.sort_unstable();
    v.dedup();
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    const REPO: &str = r"C:\Repo";
    const GIT: &str = r"C:\Repo\.git";
    const WT: &str = r"C:\Repo\.claude\worktrees\kaava-s03";

    fn k(p: &str) -> PathKey {
        PathKey::new(p, None).unwrap()
    }

    fn ix() -> TouchIndex {
        let mut ix = TouchIndex::new();
        ix.add_root(REPO, GIT);
        ix.add_root(WT, GIT);
        ix
    }

    fn status(ix: &mut TouchIndex, root: &str, started: u64, out: &str) {
        ix.status(root, GIT, started, Some(DirtySet::parse(out)));
    }

    fn sessions_on(ix: &TouchIndex, p: &str) -> Vec<(SessionId, Option<String>)> {
        let mut v: Vec<_> = ix.entry(&k(p)).map_or_else(Vec::new, |e| e.touches.iter().map(|t| (t.session, ix.child_name(t.child).map(str::to_owned))).collect());
        v.sort();
        v
    }

    /// A lead's and a subagent's edits of one file, spelled two ways, are two touches of one file.
    #[test]
    fn lead_and_child_edits_of_one_file_are_one_entry() {
        let mut ix = ix();
        ix.edit_called(2, None, Some("t1"), &k(r"C:\Repo\src\a.rs"), 1_000);
        ix.edit_called(2, Some("agent1"), Some("t2"), &k("c:/repo/SRC/A.rs"), 2_000);
        ix.edit_called(3, None, Some("t3"), &k(r"C:\Repo\src\b.rs"), 3_000);
        assert_eq!(ix.len(), 2);
        assert_eq!(sessions_on(&ix, r"C:\REPO\src\a.rs"), [(2, None), (2, Some("agent1".into()))]);
        assert_eq!(ix.files_of(2), 1, "one file, though two of its agents edited it");
        let e = ix.entry(&k(r"C:\Repo\src\a.rs")).unwrap();
        assert_eq!((e.root, e.path()), (Some(0), r"src\a.rs"), "keyed to its worktree, as first spelled");
        assert!(ix.entry(&k(r"C:\Repo\src\c.rs")).is_none());
    }

    /// A file in the linked worktree is that worktree's, not the main checkout's; one outside every
    /// worktree is kept by its full path, and a root learned later takes it.
    #[test]
    fn a_file_is_keyed_to_its_own_worktree() {
        let mut ix = ix();
        ix.edit_called(3, None, Some("t1"), &k(r"C:\Repo\.claude\worktrees\kaava-s03\src\a.rs"), 1_000);
        ix.edit_called(2, None, Some("t2"), &k(r"C:\Repo\src\a.rs"), 1_000);
        ix.edit_called(4, None, Some("t3"), &k(r"D:\Other\x.rs"), 1_000);
        let linked = ix.entry(&k(r"C:\Repo\.claude\worktrees\kaava-s03\src\a.rs")).unwrap();
        assert_eq!((linked.root, linked.path()), (Some(1), r"src\a.rs"));
        assert_eq!(ix.entry(&k(r"C:\Repo\src\a.rs")).unwrap().root, Some(0));
        assert_eq!(sessions_on(&ix, r"C:\Repo\src\a.rs"), [(2, None)], "two files, not one");
        let outside = ix.entry(&k(r"D:\Other\x.rs")).unwrap();
        assert_eq!((outside.root, outside.path()), (None, r"D:\Other\x.rs"));
        ix.add_root(r"D:\Other", r"D:\Other\.git");
        let moved = ix.entry(&k(r"D:\Other\x.rs")).unwrap();
        assert_eq!((moved.root, moved.path()), (Some(2), "x.rs"));
        assert_eq!(ix.full_path(moved), r"D:\Other\x.rs");
    }

    /// CR2: a status that shows the file clean drops the touches settled before it began; one that
    /// began before the write, a touch still awaiting its result, and a file still changed keep
    /// theirs.
    #[test]
    fn a_clean_status_drops_only_what_it_saw() {
        let mut ix = ix();
        let a = r"C:\Repo\src\a.rs";
        ix.edit_called(2, None, Some("t1"), &k(a), 1_000);
        status(&mut ix, REPO, 5_000, "");
        assert_eq!(sessions_on(&ix, a), [(2, None)], "awaiting its result (a permission prompt): kept");
        ix.edit_done(2, None, "t1", 6_000, false);
        assert_eq!(sessions_on(&ix, a), [(2, None)], "written after the status began: kept");
        status(&mut ix, REPO, 6_000, "");
        assert_eq!(sessions_on(&ix, a), [(2, None)], "a status that began as the result came: kept");
        status(&mut ix, REPO, 7_000, "1 .M N... 100644 100644 100644 x y src/a.rs\n");
        assert_eq!(sessions_on(&ix, a), [(2, None)], "still changed: kept");
        status(&mut ix, WT, 8_000, "");
        assert_eq!(sessions_on(&ix, a), [(2, None)], "another worktree's status says nothing of it");
        status(&mut ix, REPO, 8_000, "1 .M N... 100644 100644 100644 x y src/b.rs\n");
        assert!(ix.entry(&k(a)).is_none(), "clean (committed or reverted): gone");
        assert_eq!(ix.files_of(2), 0);
        assert!(ix.is_empty());
    }

    /// A touch read after the status that already shows its file clean (the Spy's catch-up after a
    /// restart) goes at once; a failed status says nothing.
    #[test]
    fn a_touch_older_than_the_last_clean_status_goes_at_once() {
        let mut ix = ix();
        status(&mut ix, REPO, 10_000, "");
        ix.edit_called(2, None, None, &k(r"C:\Repo\notes.txt"), 4_000);
        assert!(ix.is_empty(), "the file history's backup, older than the clean status");
        ix.edit_called(2, None, None, &k(r"C:\Repo\notes.txt"), 11_000);
        assert_eq!(ix.len(), 1, "newer than it: kept");
        ix.status(REPO, GIT, 20_000, None);
        assert_eq!(ix.len(), 1, "a failed status drops nothing");
    }

    #[test]
    fn a_failed_edit_wrote_nothing() {
        let mut ix = ix();
        let a = r"C:\Repo\a.rs";
        ix.edit_called(2, None, Some("t1"), &k(a), 1_000);
        ix.edit_done(2, None, "t1", 1_100, true);
        assert!(ix.entry(&k(a)).is_none(), "its only edit failed");
        ix.edit_called(2, None, Some("t2"), &k(a), 2_000);
        ix.edit_called(2, None, Some("t3"), &k(a), 3_000);
        ix.edit_done(2, None, "t3", 3_100, true);
        ix.edit_done(2, None, "t2", 3_200, false);
        let e = ix.entry(&k(a)).unwrap();
        assert_eq!((e.touches[0].edits, e.touches[0].open, e.touches[0].done_at), (1, 0, 3_200));
        ix.edit_done(2, None, "never-called", 4_000, false);
        ix.edit_done(3, None, "t2", 4_000, false);
        assert_eq!(ix.entry(&k(a)).unwrap().touches[0].done_at, 3_200, "another session's or an unknown result changes nothing");
    }

    /// The 2 000-file fold: a session's 2 001st file drops its oldest settled one first, and a
    /// pending one only when none is settled.
    #[test]
    fn a_session_keeps_at_most_2000_files() {
        let mut ix = ix();
        for i in 0..FILES_PER_SESSION as u64 {
            let p = format!(r"C:\Repo\f{i}.rs");
            ix.edit_called(2, None, Some(&format!("t{i}")), &k(&p), 10_000 + i);
            if i != 0 {
                ix.edit_done(2, None, &format!("t{i}"), 10_000 + i, false);
            }
        }
        ix.edit_called(3, None, Some("other"), &k(r"C:\Repo\f5.rs"), 1);
        assert_eq!(ix.files_of(2), FILES_PER_SESSION, "exactly the most: all kept");
        ix.edit_called(2, None, Some("new"), &k(r"C:\Repo\new.rs"), 20_000);
        assert_eq!(ix.files_of(2), FILES_PER_SESSION);
        assert!(ix.entry(&k(r"C:\Repo\f0.rs")).is_some(), "the oldest, but pending: kept");
        assert!(ix.entry(&k(r"C:\Repo\f1.rs")).is_none(), "the oldest settled: dropped");
        assert!(ix.entry(&k(r"C:\Repo\new.rs")).is_some());
        assert_eq!(sessions_on(&ix, r"C:\Repo\f5.rs"), [(2, None), (3, None)]);
        assert_eq!(ix.files_of(3), 1, "another session's files are its own");
    }

    #[test]
    fn a_file_keeps_at_most_64_touchers() {
        let mut ix = ix();
        let a = k(r"C:\Repo\a.rs");
        for s in 0..=TOUCHERS_PER_FILE as u32 {
            ix.edit_called(s, None, Some("t"), &a, 1_000 + u64::from(s));
        }
        let e = ix.entry(&a).unwrap();
        assert_eq!(e.touches.len(), TOUCHERS_PER_FILE);
        assert!(!e.touches.iter().any(|t| t.session == 0), "the oldest went");
        assert_eq!(ix.files_of(0), 0);
    }

    /// A transcript read again from its start forgets what it said (it says it again); a closed tab
    /// takes all its touches.
    #[test]
    fn forget_and_remove() {
        let mut ix = ix();
        ix.edit_called(2, None, Some("t1"), &k(r"C:\Repo\a.rs"), 1_000);
        ix.edit_called(2, Some("c1"), Some("t2"), &k(r"C:\Repo\a.rs"), 1_000);
        ix.edit_called(3, None, Some("t3"), &k(r"C:\Repo\a.rs"), 1_000);
        ix.forget(2, Some("c1"));
        assert_eq!(sessions_on(&ix, r"C:\Repo\a.rs"), [(2, None), (3, None)]);
        ix.remove_session(2);
        assert_eq!(sessions_on(&ix, r"C:\Repo\a.rs"), [(3, None)]);
        assert_eq!(ix.files_of(2), 0);
    }

    /// The review cards' list: each file of the session, the latest first, with the other sessions
    /// in the same folder and in the repository's other worktrees.
    #[test]
    fn touched_files_name_the_other_sessions() {
        let mut ix = ix();
        ix.edit_called(2, None, Some("t1"), &k(r"C:\Repo\src\a.rs"), 1_000);
        ix.edit_called(2, Some("c1"), Some("t2"), &k(r"C:\Repo\src\a.rs"), 2_000);
        ix.edit_called(3, None, Some("t3"), &k(r"C:\Repo\SRC\A.RS"), 3_000);
        ix.edit_called(4, None, Some("t4"), &k(r"C:\Repo\.claude\worktrees\kaava-s03\src\a.rs"), 4_000);
        ix.edit_called(2, None, Some("t5"), &k(r"C:\Repo\README.md"), 5_000);
        status(&mut ix, REPO, 900, "1 .M N... 100644 100644 100644 x y src/a.rs\n");
        let f = ix.touched_files(2);
        assert_eq!(f.len(), 2);
        assert_eq!((f[0].path.as_str(), f[0].at, f[0].dirty), (r"C:\Repo\README.md", 5_000, Some(false)));
        assert_eq!((f[1].path.as_str(), f[1].at, f[1].edits, f[1].dirty), (r"C:\Repo\src\a.rs", 2_000, 2, Some(true)));
        assert_eq!(f[1].also_by, [3]);
        assert_eq!(f[1].also_elsewhere, [4]);
        let g = ix.touched_files(4);
        assert_eq!((g[0].also_by.len(), g[0].dirty), (0, None), "its worktree's status is not known");
        assert_eq!(g[0].also_elsewhere, [2, 3]);
        assert!(ix.touched_files(9).is_empty());
    }

    /// X5: 20 sessions x 2 000 files each, 30-character paths. The plan budgets 4 MiB; this layout
    /// takes about 6.5 MiB at that worst case (the table's power-of-two buckets and a heap path and
    /// touch list per file): held under 7 MiB here, the gap named in the plan's As built note.
    #[test]
    fn twenty_sessions_of_2000_files_stay_under_7_mib() {
        let mut ix = ix();
        for s in 0..20u32 {
            for i in 0..FILES_PER_SESSION {
                let p = format!(r"C:\Repo\src\module{s:02}\file{i:05}.rs");
                ix.edit_called(s, None, Some("t"), &k(&p), 1_000);
                ix.edit_done(s, None, "t", 1_001, false);
            }
        }
        assert_eq!(ix.len(), 40_000);
        let bytes = ix.heap_bytes();
        assert!(bytes <= 7 << 20, "{bytes} bytes");
    }
}
