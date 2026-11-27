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
//! - **Memory (X5: 20 sessions x 2 000 files in at most 4 MiB):** the files are a dense list of
//!   56-byte slots (a file's first touch inline, its path an offset into one shared string of
//!   paths), found through a table of 4-byte slot numbers keyed by the hash of the folded full path.
//!   The hash is not stored: it is computed again from the slot when needed. Disk notes, which few
//!   files have, live in a map of their own. The lists grow by an eighth at a time, not by doubling,
//!   and the string of paths is rewritten once half of it is paths of files gone.

use std::{
    collections::{HashMap, VecDeque},
    mem::size_of,
    ops::{Deref, DerefMut},
};

use hashbrown::HashTable;
use kaava_ipc::{SessionId, TouchedFile};

use super::{
    path_key::{PathKey, Roots, fold, fold_char, rel_to},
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
/// A slot's `root` when the file is in no known worktree.
const NO_ROOT: u32 = u32::MAX;
/// The paths' string is rewritten when this much of it, and half of it, is paths of files gone.
const DEAD_MIN: usize = 64 * 1024;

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

/// A file's touches: the first inline (most files have one toucher), more on the heap.
#[derive(Debug, Clone)]
enum Touches {
    One(Touch),
    Many(Vec<Touch>),
}

impl Deref for Touches {
    type Target = [Touch];
    fn deref(&self) -> &[Touch] {
        match self {
            Touches::One(t) => std::slice::from_ref(t),
            Touches::Many(v) => v,
        }
    }
}

impl DerefMut for Touches {
    fn deref_mut(&mut self) -> &mut [Touch] {
        match self {
            Touches::One(t) => std::slice::from_mut(t),
            Touches::Many(v) => v,
        }
    }
}

impl Touches {
    fn push(&mut self, t: Touch) {
        match self {
            Touches::Many(v) if v.is_empty() => *self = Touches::One(t),
            Touches::Many(v) => v.push(t),
            Touches::One(a) => *self = Touches::Many(vec![*a, t]),
        }
    }

    /// Back inline once one is left.
    fn shrink(&mut self) {
        if let Touches::Many(v) = self
            && v.len() == 1
        {
            *self = Touches::One(v[0]);
        }
    }

    fn retain(&mut self, mut keep: impl FnMut(&Touch) -> bool) {
        match self {
            Touches::One(t) if !keep(t) => *self = Touches::Many(Vec::new()),
            Touches::One(_) => {}
            Touches::Many(v) => {
                v.retain(|t| keep(t));
                self.shrink();
            }
        }
    }

    fn remove(&mut self, i: usize) -> Touch {
        match self {
            Touches::One(t) => {
                let t = *t;
                *self = Touches::Many(Vec::new());
                t
            }
            Touches::Many(v) => {
                let t = v.remove(i);
                self.shrink();
                t
            }
        }
    }

    /// Bytes on the heap.
    fn heap(&self) -> usize {
        match self {
            Touches::One(_) => 0,
            Touches::Many(v) => v.capacity() * size_of::<Touch>(),
        }
    }
}

/// A touched file as kept: 56 bytes.
#[derive(Debug, Clone)]
struct Slot {
    touches: Touches,
    /// Its worktree ([`Roots`] index), or [`NO_ROOT`].
    root: u32,
    /// Where its path starts in the paths' string (it ends at the next `\0`): relative to the root
    /// when it has one, else whole, as spelled.
    at: u32,
}

/// A touched file, as the index shows it.
#[derive(Debug, Clone, Copy)]
pub struct Entry<'a> {
    /// Its worktree ([`Roots`] index), if known.
    pub root: Option<u32>,
    /// As spelled: relative to the root when it has one, else whole.
    path: &'a str,
    pub touches: &'a [Touch],
    pub disk: Option<&'a DiskChange>,
}

impl Entry<'_> {
    /// Its path relative to its root (or whole), as spelled.
    pub fn path(&self) -> &str {
        self.path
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

/// The index (see the module docs).
#[derive(Default)]
pub struct TouchIndex {
    /// Each file's slot number, by the hash of its folded full path ([`id_of`]).
    table: HashTable<u32>,
    slots: Vec<Slot>,
    /// Every slot's path, each ended by a `\0` (no path holds one: [`PathKey`] refuses it).
    paths: String,
    /// Bytes of `paths` no slot points to any more.
    dead: usize,
    /// The files' disk notes (Task 3's L2 candidates), by the file's id.
    disk: HashMap<u64, Box<DiskChange>>,
    roots: Roots,
    seen: HashMap<usize, Seen>,
    /// Files each session has touches on.
    per_session: HashMap<SessionId, usize>,
    /// Edit calls awaiting their result: who, the call's id, and the file's id.
    open: VecDeque<(SessionId, u32, Box<str>, u64)>,
    children: Vec<Box<str>>,
    child_ids: HashMap<Box<str>, u32>,
    /// Hash lookups of a path (each edit, result and disk change is one): the cost counter.
    pub lookups: u64,
    /// Changed by every change to what the index holds: the model runs only when it moved.
    pub generation: u64,
}

/// FNV-1a over bytes fed in any pieces, then mixed (splitmix64's finaliser) so that every bit of the
/// hash depends on every byte: the table's buckets and tags come from different bits.
struct Fnv(u64);

impl Fnv {
    fn new() -> Self {
        Fnv(0xcbf2_9ce4_8422_2325)
    }

    fn bytes(&mut self, b: &[u8]) {
        for &x in b {
            self.0 = (self.0 ^ u64::from(x)).wrapping_mul(0x0000_0100_0000_01b3);
        }
    }

    fn finish(&self) -> u64 {
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
}

/// The id of the file whose folded full path is `folded`.
fn hash(folded: &str) -> u64 {
    let mut h = Fnv::new();
    h.bytes(folded.as_bytes());
    h.finish()
}

/// Slot `s`'s path in `paths`.
fn path_of<'a>(paths: &'a str, s: &Slot) -> &'a str {
    let rest = &paths[s.at as usize..];
    &rest[..memchr::memchr(0, rest.as_bytes()).unwrap_or(rest.len())]
}

/// Slot `s`'s root, if it has one.
fn root_of<'a>(roots: &'a Roots, s: &Slot) -> Option<&'a super::path_key::Root> {
    (s.root != NO_ROOT).then(|| roots.get(s.root as usize)).flatten()
}

/// Slot `s`'s id: [`hash`] of its folded full path, computed without building it.
fn id_of(roots: &Roots, paths: &str, s: &Slot) -> u64 {
    let mut h = Fnv::new();
    if let Some(r) = root_of(roots, s) {
        h.bytes(r.folded.as_bytes());
        h.bytes(b"\\");
    }
    let mut buf = [0u8; 4];
    for c in path_of(paths, s).chars() {
        h.bytes(fold_char(c).encode_utf8(&mut buf).as_bytes());
    }
    h.finish()
}

/// Whether slot `s`'s folded full path is `folded`, compared without building it.
fn is(roots: &Roots, paths: &str, s: &Slot, folded: &str) -> bool {
    let rest = match root_of(roots, s) {
        Some(r) => match folded.strip_prefix(r.folded.as_str()).and_then(|x| x.strip_prefix('\\')) {
            Some(x) => x,
            None => return false,
        },
        None => folded,
    };
    let mut want = rest.chars();
    path_of(paths, s).chars().all(|c| want.next() == Some(fold_char(c))) && want.next().is_none()
}

/// The buckets a hash table of `capacity` items holds (a power of two, an eighth of them free).
fn buckets(capacity: usize) -> usize {
    if capacity == 0 { 0 } else { (capacity * 8 / 7).next_power_of_two() }
}

/// Room for one more in `v`, grown by an eighth (at least `min`), not doubled.
fn room<T>(v: &mut Vec<T>, min: usize) {
    if v.len() == v.capacity() {
        v.reserve_exact((v.capacity() / 8).max(min));
    }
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

    fn id_at(&self, i: usize) -> u64 {
        id_of(&self.roots, &self.paths, &self.slots[i])
    }

    /// The slot of the file whose folded full path is `folded` (its id `h`).
    fn find(&self, h: u64, folded: &str) -> Option<usize> {
        self.table.find(h, |&i| is(&self.roots, &self.paths, &self.slots[i as usize], folded)).map(|&i| i as usize)
    }

    /// The slot of the file whose id is `id`.
    fn find_id(&self, id: u64) -> Option<usize> {
        self.table.find(id, |&i| id_of(&self.roots, &self.paths, &self.slots[i as usize]) == id).map(|&i| i as usize)
    }

    /// Slot `i` (its id `id`) as shown.
    fn view(&self, i: usize, id: u64) -> Entry<'_> {
        let s = &self.slots[i];
        Entry {
            root: (s.root != NO_ROOT).then_some(s.root),
            path: path_of(&self.paths, s),
            touches: &s.touches,
            disk: if self.disk.is_empty() { None } else { self.disk.get(&id).map(|d| &**d) },
        }
    }

    /// `p` added to the paths' string: where it starts.
    fn push_path(&mut self, p: &str) -> u32 {
        let need = p.len() + 1;
        if self.paths.capacity() - self.paths.len() < need {
            self.paths.reserve_exact((self.paths.capacity() / 8).max(need).max(4096));
        }
        let at = self.paths.len() as u32;
        self.paths.push_str(p);
        self.paths.push('\0');
        at
    }

    /// The paths' string rewritten with the live paths only, once enough of it is dead.
    fn compact(&mut self) {
        if self.dead < DEAD_MIN || self.dead * 2 < self.paths.len() {
            return;
        }
        let live = self.paths.len() - self.dead;
        let mut paths = String::with_capacity(live + live / 8);
        for s in &mut self.slots {
            let p = path_of(&self.paths, s);
            s.at = paths.len() as u32;
            paths.push_str(p);
            paths.push('\0');
        }
        self.paths = paths;
        self.dead = 0;
    }

    /// Slot `i` gone; the last slot takes its place.
    fn remove_slot(&mut self, i: usize) {
        let id = self.id_at(i);
        if let Ok(e) = self.table.find_entry(id, |&j| j as usize == i) {
            e.remove();
        }
        self.disk.remove(&id);
        self.dead += path_of(&self.paths, &self.slots[i]).len() + 1;
        let last = self.slots.len() - 1;
        if i != last {
            let moved = self.id_at(last);
            if let Some(j) = self.table.find_mut(moved, |&j| j as usize == last) {
                *j = i as u32;
            }
        }
        self.slots.swap_remove(i);
        self.compact();
    }

    /// The file's full path, as spelled.
    pub fn full_path(&self, e: Entry<'_>) -> String {
        match e.root.and_then(|r| self.roots.get(r as usize)) {
            Some(r) => format!("{}\\{}", r.shown, e.path),
            None => e.path.to_string(),
        }
    }

    /// Every touched file, by its key.
    pub fn entries(&self) -> impl Iterator<Item = (u64, Entry<'_>)> {
        (0..self.slots.len()).map(|i| {
            let id = self.id_at(i);
            (id, self.view(i, id))
        })
    }

    /// The file `key` names, if touched.
    pub fn entry(&self, key: &PathKey) -> Option<Entry<'_>> {
        let h = hash(&key.folded);
        self.find(h, &key.folded).map(|i| self.view(i, h))
    }

    /// The file whose folded full path is `folded`, by one hash lookup (counted in [`Self::lookups`]).
    pub fn lookup(&mut self, folded: &str) -> Option<u64> {
        self.lookups += 1;
        let h = hash(folded);
        self.find(h, folded).map(|_| h)
    }

    /// The id of the file `key` names, if touched (not counted: the caller has just counted it).
    pub fn id_of(&self, key: &PathKey) -> Option<u64> {
        let h = hash(&key.folded);
        self.find(h, &key.folded).map(|_| h)
    }

    pub fn entry_by_id(&self, id: u64) -> Option<Entry<'_>> {
        self.find_id(id).map(|i| self.view(i, id))
    }

    /// Changes file `id`'s disk note (Task 3's L2 candidate) with `f`, if the file is still touched.
    pub fn disk_note(&mut self, id: u64, f: impl FnOnce(&mut Option<Box<DiskChange>>)) {
        if self.find_id(id).is_some() {
            let mut d = self.disk.remove(&id);
            f(&mut d);
            if let Some(d) = d {
                self.disk.insert(id, d);
            }
            self.generation += 1;
        }
    }

    /// Whether the last status of the entry's worktree lists it as changed (`None`: no status).
    pub fn dirty(&self, e: Entry<'_>) -> Option<bool> {
        let s = self.seen.get(&(e.root? as usize))?;
        Some(s.dirty.contains(&fold(e.path)))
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

    /// Each file keyed to its innermost known root again (a root was added). Its full path, and so
    /// its id, stay as they were.
    fn relocate(&mut self) {
        for i in 0..self.slots.len() {
            let s = &self.slots[i];
            let full = self.full_path(self.view(i, 0));
            let at = self.roots.locate(&fold(&full));
            if at.map_or(NO_ROOT, |r| r as u32) != s.root {
                self.dead += path_of(&self.paths, s).len() + 1;
                let path = match at.and_then(|r| self.roots.get(r)) {
                    Some(r) => rel_to(&full, &r.shown).to_owned(),
                    None => full,
                };
                let p = self.push_path(&path);
                let s = &mut self.slots[i];
                s.root = at.map_or(NO_ROOT, |r| r as u32);
                s.at = p;
            }
        }
        self.compact();
        self.generation += 1;
    }

    /// An edit call `id` (`None`: a `file-history-delta`, which has no result) of session
    /// `session`'s lead (`child` `None`) or subagent named file `key` at `at` (Unix ms).
    pub fn edit_called(&mut self, session: SessionId, child: Option<&str>, id: Option<&str>, key: &PathKey, at: u64) {
        let child = self.child_id(child);
        self.lookups += 1;
        let h = hash(&key.folded);
        let i = match self.find(h, &key.folded) {
            Some(i) => i,
            None if self.find_id(h).is_some() => return, // another file with the same hash: not kept
            None => {
                let root = self.roots.locate(&key.folded);
                let path = match root.and_then(|r| self.roots.get(r)) {
                    Some(r) => rel_to(&key.shown, &r.shown),
                    None => key.shown.as_str(),
                };
                let p = self.push_path(path);
                room(&mut self.slots, 64);
                self.slots.push(Slot { touches: Touches::Many(Vec::new()), root: root.map_or(NO_ROOT, |r| r as u32), at: p });
                let i = self.slots.len() - 1;
                self.table.insert_unique(h, i as u32, |&j| id_of(&self.roots, &self.paths, &self.slots[j as usize]));
                i
            }
        };
        let e = &mut self.slots[i].touches;
        let new = match e.iter_mut().find(|t| t.session == session && t.child == child) {
            Some(t) => {
                t.first_at = t.first_at.min(at);
                t.last_at = t.last_at.max(at);
                if id.is_some() {
                    t.edits = t.edits.saturating_add(1);
                }
                false
            }
            None => {
                if e.len() >= TOUCHERS_PER_FILE
                    && let Some(j) = (0..e.len()).min_by_key(|&j| e[j].last_at)
                {
                    let gone = e.remove(j);
                    if !e.iter().any(|t| t.session == gone.session) {
                        dec(&mut self.per_session, gone.session);
                    }
                }
                let first_of_session = !e.iter().any(|t| t.session == session);
                e.push(Touch { session, child, edits: 1, open: 0, first_at: at, last_at: at, done_at: 0 });
                first_of_session
            }
        };
        let t = e.iter_mut().find(|t| t.session == session && t.child == child).expect("present");
        match id {
            Some(id) => {
                t.open = t.open.saturating_add(1);
                self.open.push_back((session, child, id.into(), h));
                if self.open.len() > OPEN_MAX
                    && let Some((s, c, _, f)) = self.open.pop_front()
                {
                    // Never answered: no longer awaited.
                    if let Some(j) = self.find_id(f)
                        && let Some(t) = self.slots[j].touches.iter_mut().find(|t| t.session == s && t.child == c)
                    {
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
                self.evict(session, i);
            }
        }
        self.generation += 1;
        // Eviction may have moved the file to another slot.
        if let Some(i) = self.find_id(h) {
            self.drop_if_clean(i);
        }
    }

    /// Edit call `id`'s result came at `at` (`failed`: it was an error, and wrote nothing).
    pub fn edit_done(&mut self, session: SessionId, child: Option<&str>, id: &str, at: u64, failed: bool) {
        let child = self.child_id(child);
        let Some(o) = self.open.iter().position(|(s, c, o, _)| *s == session && *c == child && &**o == id) else { return };
        let (_, _, _, h) = self.open.remove(o).expect("found");
        self.lookups += 1;
        let Some(i) = self.find_id(h) else { return };
        let e = &mut self.slots[i].touches;
        let Some(ti) = e.iter().position(|t| t.session == session && t.child == child) else { return };
        let t = &mut e[ti];
        t.open = t.open.saturating_sub(1);
        if failed {
            t.edits = t.edits.saturating_sub(1);
            if t.edits == 0 && t.open == 0 {
                e.remove(ti);
                self.after_removal(i, &[session]);
                self.generation += 1;
                return;
            }
        } else {
            t.done_at = t.done_at.max(at);
        }
        self.generation += 1;
        self.drop_if_clean(i);
    }

    /// Drops the touches of slot `i` the last status of its worktree shows clean (the slot too, if
    /// none is left: the last slot takes its place).
    fn drop_if_clean(&mut self, i: usize) {
        let s = &self.slots[i];
        let Some(seen) = (s.root != NO_ROOT).then(|| self.seen.get(&(s.root as usize))).flatten() else { return };
        if seen.dirty.contains(&fold(path_of(&self.paths, s))) {
            return;
        }
        let started = seen.started;
        let e = &mut self.slots[i].touches;
        let before: Vec<SessionId> = e.iter().map(|t| t.session).collect();
        e.retain(|t| !(t.settled() && t.done_at < started));
        if e.len() != before.len() {
            self.after_removal(i, &dedup(before));
            self.generation += 1;
        }
    }

    /// After touches of `sessions` on slot `i` went: their counts, and the slot if none is left (the
    /// last slot then takes its place). Whether the slot went.
    fn after_removal(&mut self, i: usize, sessions: &[SessionId]) -> bool {
        for &s in sessions {
            if !self.slots[i].touches.iter().any(|t| t.session == s) {
                dec(&mut self.per_session, s);
            }
        }
        let gone = self.slots[i].touches.is_empty();
        if gone {
            self.remove_slot(i);
        }
        gone
    }

    /// Session `session` is over its [`FILES_PER_SESSION`]: its touch on its oldest settled file
    /// (else its oldest) goes, never on slot `keep` (the one just added).
    fn evict(&mut self, session: SessionId, keep: usize) {
        let mut best: Option<(bool, u64, usize)> = None; // (pending, last_at, slot)
        for (i, s) in self.slots.iter().enumerate() {
            if i == keep {
                continue;
            }
            let mut mine = s.touches.iter().filter(|t| t.session == session).peekable();
            if mine.peek().is_none() {
                continue;
            }
            let (pending, last) = mine.fold((false, 0), |(p, l), t| (p || !t.settled(), l.max(t.last_at)));
            if best.is_none_or(|b| (pending, last) < (b.0, b.1)) {
                best = Some((pending, last, i));
            }
        }
        if let Some((_, _, i)) = best {
            self.slots[i].touches.retain(|t| t.session != session);
            self.after_removal(i, &[session]);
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
        let mut changed = false;
        // From the last slot down: a slot removed takes the last one, already seen.
        for i in (0..self.slots.len()).rev() {
            let e = &mut self.slots[i].touches;
            let removed: Vec<SessionId> = e.iter().filter(|t| gone(t)).map(|t| t.session).collect();
            if removed.is_empty() {
                continue;
            }
            e.retain(|t| !gone(t));
            changed = true;
            self.after_removal(i, &dedup(removed));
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
        // From the last slot down: a slot removed takes the last one, already seen.
        for i in (0..self.slots.len()).rev() {
            if self.slots[i].root == r as u32 {
                self.drop_if_clean(i);
            }
        }
        // A file shown changed keeps its disk note; one gone clean took it with it.
        self.generation += 1;
    }

    /// The files session `session`'s agents edited since each was last clean, the latest first
    /// (the review cards' "Files another agent also touched", the Isolate preview's list).
    pub fn touched_files(&self, session: SessionId) -> Vec<TouchedFile> {
        let views: Vec<Entry<'_>> = self.entries().map(|(_, e)| e).collect();
        // Who edited each repository-relative path, by repository: a merge overlap across
        // worktrees.
        let mut by_rel: HashMap<(String, String), Vec<(usize, SessionId)>> = HashMap::new();
        for e in &views {
            if let Some(r) = e.root.and_then(|r| self.roots.get(r as usize).map(|x| (r as usize, x))) {
                for t in e.touches {
                    by_rel.entry((r.1.repo.clone(), fold(e.path))).or_default().push((r.0, t.session));
                }
            }
        }
        let mut out: Vec<TouchedFile> = Vec::new();
        for &e in &views {
            let mine: Vec<&Touch> = e.touches.iter().filter(|t| t.session == session).collect();
            if mine.is_empty() {
                continue;
            }
            let also_by = dedup(e.touches.iter().filter(|t| t.session != session).map(|t| t.session).collect());
            let also_elsewhere = match e.root.and_then(|r| self.roots.get(r as usize).map(|x| (r as usize, x))) {
                Some((r, root)) => dedup(by_rel.get(&(root.repo.clone(), fold(e.path))).map_or_else(Vec::new, |v| v.iter().filter(|(w, s)| *w != r && *s != session).map(|(_, s)| *s).collect())),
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
        self.slots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// An estimate of the heap the index holds (X5's bound): its tables' buckets (a power of two,
    /// an eighth of them kept free, one control byte each), the slots, the paths' string, the
    /// touch lists past the first, the disk notes, and the small tables.
    pub fn heap_bytes(&self) -> usize {
        let table = buckets(self.table.capacity()) * (size_of::<u32>() + 1);
        let slots = self.slots.capacity() * size_of::<Slot>() + self.slots.iter().map(|s| s.touches.heap()).sum::<usize>();
        let paths = self.paths.capacity();
        let disk = buckets(self.disk.capacity()) * (size_of::<(u64, Box<DiskChange>)>() + 1) + self.disk.values().map(|d| size_of::<DiskChange>() + d.suspects.capacity() * size_of::<SessionId>()).sum::<usize>();
        let sessions = buckets(self.per_session.capacity()) * (size_of::<(SessionId, usize)>() + 1);
        let open = self.open.capacity() * size_of::<(SessionId, u32, Box<str>, u64)>() + self.open.iter().map(|o| o.2.len()).sum::<usize>();
        let children = self.children.iter().map(|c| 2 * c.len() + 40).sum::<usize>();
        table + slots + paths + disk + sessions + open + children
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

    /// A file's second toucher puts its touches on the heap; back to one, they are inline again and
    /// the list is given back.
    #[test]
    fn a_file_back_to_one_toucher_holds_no_list() {
        let mut ix = ix();
        ix.edit_called(2, None, Some("t1"), &k(r"C:\Repo\a.rs"), 1_000);
        ix.edit_called(3, None, Some("t2"), &k(r"C:\Repo\b.rs"), 1_000);
        let one = ix.heap_bytes();
        ix.edit_called(3, None, Some("t3"), &k(r"C:\Repo\a.rs"), 1_000);
        let two = ix.heap_bytes();
        assert!(two >= one + 2 * std::mem::size_of::<Touch>(), "{one} then {two}");
        ix.forget(3, None);
        ix.edit_called(3, None, Some("t2"), &k(r"C:\Repo\b.rs"), 1_000);
        assert_eq!(sessions_on(&ix, r"C:\Repo\a.rs"), [(2, None)]);
        assert_eq!(ix.heap_bytes(), one);
    }

    /// Files come and go (edited, then committed), 40 rounds of 1 000: the paths of files gone are
    /// given back once half the paths' string is theirs, and every file still kept is found by its
    /// path and spelled as before (its slot moved, its path rewritten).
    #[test]
    fn the_paths_of_files_gone_are_given_back() {
        let mut ix = ix();
        let mut kept = String::new();
        for round in 0..40u64 {
            let t = round * 10_000;
            for i in 0..1000u64 {
                ix.edit_called(2, None, Some("t"), &k(&format!(r"C:\Repo\src\round{round:03}\file{i:05}.rs")), t + i);
                ix.edit_done(2, None, "t", t + i, false);
            }
            ix.edit_called(3, None, Some("k"), &k(&format!(r"C:\Repo\Keep{round}.rs")), t);
            ix.edit_done(3, None, "k", t + 1, false);
            kept.push_str(&format!("1 .M N... 100644 100644 100644 x y Keep{round}.rs\n"));
            status(&mut ix, REPO, t + 5_000, &kept);
            assert_eq!((ix.len(), ix.files_of(2), ix.files_of(3)), (round as usize + 1, 0, round as usize + 1), "round {round}");
        }
        for round in 0..40 {
            let e = ix.entry(&k(&format!(r"C:\REPO\keep{round}.RS"))).unwrap_or_else(|| panic!("Keep{round}.rs lost"));
            assert_eq!(e.path(), format!("Keep{round}.rs"));
            assert_eq!(e.touches.len(), 1);
        }
        // 40 rounds of 1 000 paths of about 30 bytes kept whole would be 1.2 MB.
        let bytes = ix.heap_bytes();
        assert!(bytes < 256 << 10, "{bytes} bytes for 40 files");
    }

    /// X5: 20 sessions x 2 000 files each, 30-character paths, at most 4 MiB by the index's own
    /// estimate (`tests/radar_memory.rs` counts the real bytes). The first layout, a map of whole
    /// entries, took about 6.5 MiB.
    #[test]
    fn twenty_sessions_of_2000_files_stay_within_4_mib() {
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
        assert!(bytes <= 4 << 20, "{bytes} bytes");
    }
}
