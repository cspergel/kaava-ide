//! The binders' wiring (docs/plans/2026-11-27-project-binders.md, §4; Task 4): the binders kept in
//! `state.db` ([`super::store`]), each session's binder ([`super::membership`]), and the
//! connections that watch them ([`kaava_ipc::FEATURE_BINDERS`]).
//!
//! - **One thread, parked while nothing is due:** a change (a session started or removed, a binder
//!   saved, opened, closed or forgotten, a tab moved) marks the state dirty and wakes it. It runs
//!   one membership pass over every session, makes the implicit binders rule 4 asks for, and sends
//!   each watcher the whole binders list if it changed and the membership entries that changed.
//!   At most one such send every [`PACE`] (2 a second in all); none while nothing changes, and no
//!   timer then (gate W2).
//! - **A new watcher** is sent the whole state at once: the binders and every session's entry.
//! - **Requests** ([`Hub::save`], [`Hub::set_open`], [`Hub::move_tab`], [`Hub::forget`]) run on the
//!   caller's thread (a blocking one: each waits on the state thread) and answer that connection
//!   only.
//! - **Closing** saves the screens first (the caller's flush), then marks the binder closed and
//!   releases its worktree watches: a closed binder has none (W2).
//! - **Worktrees** are read by a reader handed in ([`Hub::use_worktree_reader`]: lane W-B's Task 3
//!   reads them from the repository's own files, no git run). Until one is, `watch_worktrees` says
//!   so.
//!
//! Membership uses the record's own binders and the Claude adapter's worktree folder rule. Nothing
//! here reads a project's files but [`store::probe`] (is a new folder there?) and each root's
//! presence when the list is sent (`missing`).

use std::{
    collections::HashMap,
    sync::{
        Arc, Condvar, Mutex, Weak,
        atomic::{AtomicU64, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

use kaava_ipc::{BinderInfo, BinderRefusal, BinderRootInfo, BinderVia, MemberWorktree, MembershipEntry, ServerMsg, SessionId, SessionInfo, TabRecord, WorktreeRepo};

use super::{
    membership::{Facts, Index, Linked, Member},
    record::{Binder, BinderId, Refusal, Via},
    store::{self, SaveRequest},
    worktrees,
};
use crate::{agents::claude::worktree::Homes, backlog::Backlog, state::Store};

/// The least time between two sends of a change to the watchers (2 a second in all, §4).
pub const PACE: Duration = Duration::from_millis(500);

/// Every session the supervisor has, restored ones included (the manager's `list_with_restored`).
pub type Sessions = Arc<dyn Fn() -> Vec<SessionInfo> + Send + Sync>;

/// Reads the linked worktrees of the repository whose main checkout is the folder given (`None`:
/// the folder is no repository's main checkout). Lane W-B's Task 3.
pub type WorktreeReader = Arc<dyn Fn(&str) -> Option<WorktreeRepo> + Send + Sync>;

/// What the hub has done, for tests and gate W2.
#[derive(Debug, Default)]
pub struct Counters {
    /// Membership passes run.
    pub passes: AtomicU64,
    /// Messages sent to watchers by the thread (not replies).
    pub sends: AtomicU64,
    /// Times the thread woke.
    pub wakeups: AtomicU64,
    /// Session folders read for rule 3 (their `.git` files).
    pub folder_reads: AtomicU64,
}

/// A binder's worktree watchers.
type Watched = (BinderId, Vec<Weak<Backlog>>);

/// A session's entry as last sent.
type Entries = HashMap<SessionId, MembershipEntry>;

#[derive(Default)]
struct Inner {
    /// Connections that sent `watch_binders`, and those still to be sent the whole state.
    watchers: Vec<Weak<Backlog>>,
    fresh: Vec<Weak<Backlog>>,
    /// The record, as last read.
    binders: Vec<Binder>,
    /// Each tab's own binder (PB3's rule 1), by session key.
    tab_binders: HashMap<String, BinderId>,
    /// The tabs moved this run, by session key: written again after each `save_layout`, so a move
    /// made before the tab had a row outlives a restart.
    moved: HashMap<String, BinderId>,
    /// Membership as last computed, and the list as last sent.
    last: HashMap<SessionId, Member>,
    entries: Entries,
    sent_list: Option<Vec<BinderInfo>>,
    dirty: bool,
    /// No send before this (the pace).
    next_send: Option<Instant>,
    /// Each session's linked worktree, read once from its folder's files (PB3's rule 3).
    linked: HashMap<SessionId, Option<Linked>>,
    /// `watch_worktrees` watchers, by binder.
    worktrees: HashMap<BinderId, Vec<Weak<Backlog>>>,
    stop: bool,
}

struct Core {
    store: Arc<Store>,
    sessions: Sessions,
    reader: Mutex<Option<WorktreeReader>>,
    inner: Mutex<Inner>,
    wake: Condvar,
    counters: Counters,
}

/// The binders' hub: one per supervisor, shared by its connections.
pub struct Hub {
    core: Arc<Core>,
    /// The worktree reads after a change, coalesced (lane W-B's).
    reads: worktrees::Reads,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl Drop for Hub {
    fn drop(&mut self) {
        self.core.inner.lock().unwrap().stop = true;
        self.core.wake.notify_all();
        if let Some(t) = self.thread.lock().unwrap().take() {
            let _ = t.join();
        }
    }
}

fn same(a: &Weak<Backlog>, b: &Arc<Backlog>) -> bool {
    std::ptr::eq(a.as_ptr(), Arc::as_ptr(b))
}

fn wire_via(v: Via) -> BinderVia {
    match v {
        Via::Tab => BinderVia::Tab,
        Via::Root => BinderVia::Root,
        Via::Worktree => BinderVia::Worktree,
        Via::Own => BinderVia::Own,
    }
}

/// A refusal as `binder_refused` says it.
pub fn refused(id: Option<&str>, r: &Refusal) -> ServerMsg {
    let (reason, path, by) = match r {
        Refusal::Missing { path } => (BinderRefusal::Missing, Some(path.clone()), None),
        Refusal::NotAFolder { path } => (BinderRefusal::NotAFolder, Some(path.clone()), None),
        Refusal::Taken { path, by } => (BinderRefusal::Taken, Some(path.clone()), Some(by.clone())),
        Refusal::TooMany => (BinderRefusal::TooMany, None, None),
        Refusal::Empty => (BinderRefusal::Empty, None, None),
        Refusal::LiveTab { path } => (BinderRefusal::LiveTab, path.clone(), None),
        Refusal::Unknown => (BinderRefusal::Unknown, None, None),
    };
    ServerMsg::BinderRefused { id: id.map(str::to_owned), reason, path, by }
}

/// The binders as `binders` lists them, each root's presence looked at now.
fn infos(binders: &[Binder]) -> Vec<BinderInfo> {
    binders
        .iter()
        .map(|b| BinderInfo {
            id: b.id.clone(),
            name: b.name.clone(),
            explicit: b.explicit,
            open: b.open,
            position: b.position,
            roots: b.roots.iter().map(|r| BinderRootInfo { path: r.path.clone(), repo: None, missing: !std::path::Path::new(&r.path).is_dir() }).collect(),
            last_opened_at: b.last_opened_at.and_then(|t| u64::try_from(t).ok()),
        })
        .collect()
}

fn index(binders: &[Binder]) -> Index {
    Index::of(binders)
}

/// The worktrees of the repository whose main checkout is `root` (lane W-B's reader: the
/// repository's own files, no git run), or `None` when `root` is no repository's main checkout.
pub fn read_repo(root: &str) -> Option<WorktreeRepo> {
    let worktrees::Folder::Main { top, common } = worktrees::read_folder(std::path::Path::new(root)) else { return None };
    if super::record::root_key(&top.to_string_lossy()) != super::record::root_key(root) {
        return None; // a folder inside a checkout, not the checkout itself
    }
    let list = worktrees::list(&common, &Homes);
    Some(WorktreeRepo {
        root: root.to_owned(),
        common_dir: common.to_string_lossy().into_owned(),
        worktrees: list
            .worktrees
            .into_iter()
            .map(|w| kaava_ipc::WorktreeEntry {
                path: w.path.to_string_lossy().into_owned(),
                head: if w.detached { w.head.clone().unwrap_or_default() } else { w.branch.as_ref().map_or_else(|| w.head.clone().unwrap_or_default(), |b| format!("refs/heads/{b}")) },
                branch: w.branch,
                detached: w.detached,
                locked: w.locked,
                missing: w.missing,
                by_agent: w.by_agent.map(str::to_owned),
            })
            .collect(),
        more: list.more,
        unreadable: list.unreadable,
    })
}

impl Core {
    /// The record and the tabs' own binders, read again.
    fn reload(&self) {
        match self.store.exec(|db| Ok((store::list(db)?, store::tab_binders(db)?))) {
            Ok((binders, tabs)) => {
                let mut g = self.inner.lock().unwrap();
                g.binders = binders;
                g.tab_binders = tabs;
            }
            Err(e) => eprintln!("binders: could not read the record: {e:#}"),
        }
    }

    fn changed(&self) {
        self.inner.lock().unwrap().dirty = true;
        self.wake.notify_all();
    }

    /// Each session's entry (rule 4's implicit binders made as needed), and the binders after, and
    /// whether some session's folder is still to be read. `read`: read the folders not read yet
    /// (rule 3's `.git` files); not while a new watcher waits for its first answer (the desktop's
    /// launch waits on it: from memory and `state.db` only), when they are read by the next pass.
    fn place(&self, sessions: &[SessionInfo], read: bool) -> (Vec<(SessionId, Member)>, Vec<Binder>, bool) {
        let mut made = false;
        let mut unread_left;
        loop {
            let (binders, tabs, mut last) = {
                let g = self.inner.lock().unwrap();
                (g.binders.clone(), g.tab_binders.clone(), g.last.clone())
            };
            // Rule 3: a session's folder read once (its `.git` file, if it is a linked worktree's).
            let linked: Vec<Linked> = {
                let known: Vec<SessionId> = self.inner.lock().unwrap().linked.keys().copied().collect();
                let unread: Vec<&SessionInfo> = sessions.iter().filter(|s| !known.contains(&s.session_id)).collect();
                unread_left = !read && !unread.is_empty();
                let new: Vec<(SessionId, Option<Linked>)> =
                    if read {
                        unread
                            .iter()
                            .map(|s| {
                                self.counters.folder_reads.fetch_add(1, Ordering::Relaxed);
                                (s.session_id, s.cwd.as_deref().and_then(|c| worktrees::read_folder(std::path::Path::new(c)).linked()))
                            })
                            .collect()
                    } else {
                        Vec::new()
                    };
                let mut g = self.inner.lock().unwrap();
                g.linked.extend(new);
                g.linked.retain(|id, _| sessions.iter().any(|s| s.session_id == *id));
                g.linked.values().flatten().cloned().collect()
            };
            let ix = index(&binders).with_linked(linked);
            let facts: Vec<Facts> = sessions
                .iter()
                .map(|s| Facts { session_id: s.session_id, start: s.cwd.as_deref().unwrap_or(""), tab_binder: s.key.as_deref().and_then(|k| tabs.get(k)).map(String::as_str) })
                .collect();
            // Rule 4: a binder of its own for each folder no binder holds (once per pass). Not for a
            // folder not read yet: it may be a linked worktree's (rule 3), and an implicit binder of
            // its own would hold it before rule 3 could; it has no entry until the next pass.
            let read_ids: Vec<SessionId> = self.inner.lock().unwrap().linked.keys().copied().collect();
            let own: Vec<String> = facts
                .iter()
                .filter(|f| !f.start.is_empty() && read_ids.contains(&f.session_id))
                .filter(|f| ix.resolve(f.start, f.tab_binder, &Homes).binder.is_none())
                .map(|f| f.start.to_owned())
                .collect();
            if !own.is_empty() && !made {
                made = true;
                let in_use: Vec<String> = last.values().filter_map(|m| m.binder.clone()).collect();
                let r = self.store.exec(move |db| {
                    for folder in &own {
                        let used = |id: &str| in_use.iter().any(|u| u == id);
                        if let Err(why) = store::implicit(db, folder, &used)? {
                            eprintln!("binders: no binder for a folder ({why:?})");
                        }
                    }
                    Ok(())
                });
                if let Err(e) = r {
                    eprintln!("binders: could not make implicit binders: {e:#}");
                }
                self.reload();
                continue;
            }
            let changed = ix.pass(&facts, &mut last, &Homes);
            self.inner.lock().unwrap().last = last;
            return (changed, binders, unread_left);
        }
    }

    /// `m` as a `membership` entry: an implicit binder's own folder reads as `own`.
    fn entry(id: SessionId, m: &Member, binders: &[Binder]) -> Option<MembershipEntry> {
        let binder = m.binder.clone()?;
        let implicit = binders.iter().any(|b| b.id == binder && !b.explicit);
        let via = if m.via == Via::Root && implicit { BinderVia::Own } else { wire_via(m.via) };
        Some(MembershipEntry { session_id: id, binder_id: binder, via, worktree: m.worktree.as_ref().map(|w| MemberWorktree { path: w.path.clone(), branch: w.branch.clone() }) })
    }

    /// One pass: compute, then send what changed to the watchers, and everything to new ones.
    fn pass(&self) {
        self.counters.passes.fetch_add(1, Ordering::Relaxed);
        let sessions = (self.sessions)();
        let answering = !self.inner.lock().unwrap().fresh.is_empty();
        let (_, binders, unread) = self.place(&sessions, !answering);
        let mut g = self.inner.lock().unwrap();
        let mut entries: Entries = HashMap::new();
        for s in &sessions {
            if let Some(e) = g.last.get(&s.session_id).and_then(|m| Self::entry(s.session_id, m, &binders)) {
                entries.insert(s.session_id, e);
            }
        }
        let mut changed: Vec<MembershipEntry> = entries.iter().filter(|(id, e)| g.entries.get(id) != Some(e)).map(|(_, e)| e.clone()).collect();
        changed.sort_by_key(|e| e.session_id);
        let list = infos(&binders);
        let list_changed = g.sent_list.as_ref() != Some(&list);
        let fresh = std::mem::take(&mut g.fresh);
        g.watchers.retain(|w| w.strong_count() > 0);
        let mut sends = 0;
        for w in g.watchers.iter().filter_map(Weak::upgrade) {
            if fresh.iter().any(|f| same(f, &w)) {
                continue;
            }
            if list_changed {
                w.send(ServerMsg::Binders { binders: list.clone() });
                sends += 1;
            }
            if !changed.is_empty() {
                w.send(ServerMsg::Membership { entries: changed.clone() });
                sends += 1;
            }
        }
        let mut all: Vec<MembershipEntry> = entries.values().cloned().collect();
        all.sort_by_key(|e| e.session_id);
        for w in fresh.iter().filter_map(Weak::upgrade) {
            w.send(ServerMsg::Binders { binders: list.clone() });
            w.send(ServerMsg::Membership { entries: all.clone() });
            sends += 2;
        }
        self.counters.sends.fetch_add(sends, Ordering::Relaxed);
        g.entries = entries;
        g.sent_list = Some(list);
        if unread {
            // The folders left unread for a new watcher's answer: read by the next pass, after the pace.
            g.dirty = true;
            g.next_send = Some(Instant::now() + PACE);
        }
    }

    /// Every watched binder's worktree list, read and sent again.
    fn worktrees_changed(&self) {
        let Some(reader) = self.reader.lock().unwrap().clone() else { return };
        let (watched, binders): (Vec<Watched>, Vec<Binder>) = {
            let g = self.inner.lock().unwrap();
            (g.worktrees.iter().map(|(k, v)| (k.clone(), v.clone())).collect(), g.binders.clone())
        };
        for (id, list) in watched {
            let Some(b) = binders.iter().find(|b| b.id == id) else { continue };
            let msg = ServerMsg::Worktrees { binder_id: id.clone(), repos: b.roots.iter().filter_map(|r| reader(&r.path)).collect() };
            for w in list.iter().filter_map(Weak::upgrade) {
                w.send(msg.clone());
            }
        }
    }

    fn run(self: Arc<Self>) {
        let mut g = self.inner.lock().unwrap();
        loop {
            if g.stop {
                return;
            }
            let due = g.dirty || !g.fresh.is_empty();
            if !due {
                g = self.wake.wait(g).unwrap();
                self.counters.wakeups.fetch_add(1, Ordering::Relaxed);
                continue;
            }
            // A new watcher is answered at once; a change waits for the pace.
            if g.fresh.is_empty()
                && let Some(t) = g.next_send
            {
                let now = Instant::now();
                if now < t {
                    g = self.wake.wait_timeout(g, t - now).unwrap().0;
                    self.counters.wakeups.fetch_add(1, Ordering::Relaxed);
                    continue;
                }
            }
            let was_dirty = std::mem::replace(&mut g.dirty, false);
            drop(g);
            self.pass();
            g = self.inner.lock().unwrap();
            if was_dirty {
                g.next_send = Some(Instant::now() + PACE);
            }
        }
    }
}

impl Hub {
    /// The hub over `store`, its sessions from `sessions`. Its thread starts parked.
    pub fn new(store: Arc<Store>, sessions: Sessions) -> Arc<Self> {
        let core = Arc::new(Core { store, sessions, reader: Mutex::new(Some(Arc::new(read_repo))), inner: Mutex::default(), wake: Condvar::new(), counters: Counters::default() });
        core.reload();
        let c = Arc::clone(&core);
        let thread = std::thread::Builder::new().name("kaava-binders".into()).spawn(move || c.run()).ok();
        let weak = Arc::downgrade(&core);
        let reads = worktrees::Reads::new(
            worktrees::Timing::default(),
            Box::new(move |_common: &std::path::Path| {
                if let Some(c) = weak.upgrade() {
                    c.worktrees_changed();
                }
            }),
        );
        Arc::new(Self { core, reads, thread: Mutex::new(thread) })
    }

    pub fn counters(&self) -> &Counters {
        &self.core.counters
    }

    /// Another worktree reader than [`read_repo`] (tests).
    pub fn use_worktree_reader(&self, reader: WorktreeReader) {
        *self.core.reader.lock().unwrap() = Some(reader);
    }

    /// The sessions changed (one started or was removed): a pass is due.
    pub fn sessions_changed(&self) {
        self.core.changed();
    }

    /// `watch_binders`: the whole state to `backlog` at once, then each change.
    pub fn watch(&self, backlog: &Arc<Backlog>) {
        let mut g = self.core.inner.lock().unwrap();
        if !g.watchers.iter().any(|w| same(w, backlog)) {
            g.watchers.push(Arc::downgrade(backlog));
        }
        g.fresh.push(Arc::downgrade(backlog));
        drop(g);
        self.core.wake.notify_all();
    }

    /// A connection ended: it watches nothing any more.
    pub fn forget(&self, backlog: &Arc<Backlog>) {
        let mut g = self.core.inner.lock().unwrap();
        g.watchers.retain(|w| !same(w, backlog));
        g.fresh.retain(|w| !same(w, backlog));
        for list in g.worktrees.values_mut() {
            list.retain(|w| !same(w, backlog));
        }
        g.worktrees.retain(|_, l| !l.is_empty());
    }

    /// The live sessions, as membership's facts need them.
    fn live(&self) -> Vec<SessionInfo> {
        (self.core.sessions)().into_iter().filter(|s| s.alive).collect()
    }

    /// `save_binder` (§4): checked against the live tabs (a folder removed that a live tab is in
    /// through it is refused, M12), then kept. The reply for the caller.
    pub fn save(&self, req: SaveRequest) -> ServerMsg {
        let live = self.live();
        let (binders, tabs) = {
            let g = self.core.inner.lock().unwrap();
            (g.binders.clone(), g.tab_binders.clone())
        };
        let ix = index(&binders);
        let facts: Vec<Facts> = live
            .iter()
            .map(|s| Facts { session_id: s.session_id, start: s.cwd.as_deref().unwrap_or(""), tab_binder: s.key.as_deref().and_then(|k| tabs.get(k)).map(String::as_str) })
            .collect();
        // Membership decides which live tab a removed folder would take out (M12).
        let blocked: Vec<String> = binders
            .iter()
            .filter(|b| Some(b.id.as_str()) == req.id.as_deref())
            .flat_map(|b| b.roots.iter())
            .filter(|r| ix.live_in(&r.key, &facts, &Homes).is_some())
            .map(|r| r.key.clone())
            .collect();
        let id = req.id.clone();
        let out = self.core.store.exec(move |db| store::save(db, &req, &store::probe, &|k| blocked.iter().any(|b| b == k)));
        match out {
            Ok(Ok(saved)) => {
                self.core.reload();
                self.core.changed();
                ServerMsg::BinderSaved { id: saved }
            }
            Ok(Err(why)) => refused(id.as_deref(), &why),
            Err(e) => ServerMsg::Error { message: format!("save_binder failed: {e:#}") },
        }
    }

    /// `set_binder_open` (§2.6). Opening answers the binder's tabs (`client`'s) and restorable
    /// sessions; closing calls `flush` first (the screens saved), releases its worktree watches and
    /// answers `binder_closed`.
    pub fn set_open(&self, id: &str, open: bool, client: &str, flush: impl FnOnce()) -> ServerMsg {
        if !open {
            flush();
            // Its tabs keep it as their own (PB3's rule 1) from now on: a closed binder's tab rows are
            // the supervisor's to keep while the client lists only the open binders' tabs
            // (`store::closed_rows_of`), and a reopen finds them by it.
            // Resolved now (a pass may not have placed a tab started a moment ago yet).
            let keys: Vec<String> = {
                let (binders, tabs_own, linked) = {
                    let g = self.core.inner.lock().unwrap();
                    (g.binders.clone(), g.tab_binders.clone(), g.linked.values().flatten().cloned().collect::<Vec<_>>())
                };
                let ix = index(&binders).with_linked(linked);
                (self.core.sessions)()
                    .into_iter()
                    .filter(|s| ix.resolve(s.cwd.as_deref().unwrap_or(""), s.key.as_deref().and_then(|k| tabs_own.get(k)).map(String::as_str), &Homes).binder.as_deref() == Some(id))
                    .filter_map(|s| s.key)
                    .collect()
            };
            let (b, k) = (id.to_owned(), keys.clone());
            if let Err(e) = self.core.store.exec(move |db| store::pin_tabs(db, &b, &k)) {
                return ServerMsg::Error { message: format!("set_binder_open failed: {e:#}") };
            }
            let mut g = self.core.inner.lock().unwrap();
            for k in keys {
                g.tab_binders.entry(k).or_insert_with(|| id.to_owned());
            }
        }
        let key = id.to_owned();
        match self.core.store.exec(move |db| store::set_open(db, &key, open)) {
            Ok(Ok(())) => {}
            Ok(Err(why)) => return refused(Some(id), &why),
            Err(e) => return ServerMsg::Error { message: format!("set_binder_open failed: {e:#}") },
        }
        self.core.reload();
        self.core.changed();
        if !open {
            self.core.inner.lock().unwrap().worktrees.remove(id);
            return ServerMsg::BinderClosed { id: id.to_owned() };
        }
        let sessions = (self.core.sessions)();
        let (binders, tabs_own) = {
            let g = self.core.inner.lock().unwrap();
            (g.binders.clone(), g.tab_binders.clone())
        };
        let ix = index(&binders);
        let mine: Vec<&SessionInfo> = sessions
            .iter()
            .filter(|s| ix.resolve(s.cwd.as_deref().unwrap_or(""), s.key.as_deref().and_then(|k| tabs_own.get(k)).map(String::as_str), &Homes).binder.as_deref() == Some(id))
            .collect();
        let keys: Vec<String> = mine.iter().filter_map(|s| s.key.clone()).collect();
        let client = client.to_owned();
        let tabs: Vec<TabRecord> = match self.core.store.exec(move |db| crate::state::records::load_state(db, &client)) {
            Ok(st) => st.tabs.into_iter().filter(|t| keys.contains(&t.session_key)).collect(),
            Err(e) => return ServerMsg::Error { message: format!("set_binder_open failed: {e:#}") },
        };
        let restored: Vec<SessionInfo> = mine.into_iter().filter(|s| s.restored.is_some()).cloned().collect();
        ServerMsg::BinderState { id: id.to_owned(), tabs, sessions: restored }
    }

    /// `move_tab`: session `session_id`'s tab is in binder `binder` from now on (PB3's rule 1).
    /// `None` when done (the change goes out as a `membership` entry), else the refusal.
    pub fn move_tab(&self, session_id: SessionId, binder: &str) -> Option<ServerMsg> {
        let known = self.core.inner.lock().unwrap().binders.iter().any(|b| b.id == binder);
        let key = (self.core.sessions)().into_iter().find(|s| s.session_id == session_id).and_then(|s| s.key);
        let (true, Some(key)) = (known, key) else { return Some(refused(Some(binder), &Refusal::Unknown)) };
        let (k, b) = (key.clone(), binder.to_owned());
        if let Err(e) = self.core.store.exec(move |db| store::set_tab_binder(db, &k, Some(&b))) {
            return Some(ServerMsg::Error { message: format!("move_tab failed: {e:#}") });
        }
        // A session with no tab row yet (one not saved by a layout) keeps it here meanwhile.
        {
            let mut g = self.core.inner.lock().unwrap();
            g.tab_binders.insert(key.clone(), binder.to_owned());
            g.moved.insert(key, binder.to_owned());
        }
        self.core.changed();
        None
    }

    /// A client saved its tabs (`save_layout`, handed to the state thread just before): the tabs
    /// moved this run are written again after it, in order, so each has its binder in its row.
    pub fn tabs_saved(&self) {
        let moved: Vec<(String, BinderId)> = self.core.inner.lock().unwrap().moved.iter().map(|(k, b)| (k.clone(), b.clone())).collect();
        if moved.is_empty() {
            return;
        }
        self.core.store.submit(move |db| {
            for (k, b) in &moved {
                if let Err(e) = store::set_tab_binder(db, k, Some(b)) {
                    eprintln!("binders: a moved tab's binder could not be kept: {e:#}");
                }
            }
        });
    }

    /// `forget_binder`: refused while a live session is in it.
    pub fn forget_binder(&self, id: &str) -> ServerMsg {
        let live = self.live();
        let (binders, tabs) = {
            let g = self.core.inner.lock().unwrap();
            (g.binders.clone(), g.tab_binders.clone())
        };
        let ix = index(&binders);
        let in_it: Vec<String> =
            live.iter().filter(|s| ix.resolve(s.cwd.as_deref().unwrap_or(""), s.key.as_deref().and_then(|k| tabs.get(k)).map(String::as_str), &Homes).binder.as_deref() == Some(id)).filter_map(|s| s.key.clone()).collect();
        let key = id.to_owned();
        match self.core.store.exec(move |db| store::forget(db, &key, &in_it)) {
            Ok(Ok(())) => {
                self.core.reload();
                {
                    let mut g = self.core.inner.lock().unwrap();
                    g.tab_binders.retain(|_, b| b != id);
                    g.moved.retain(|_, b| b != id);
                    g.worktrees.remove(id);
                }
                self.core.changed();
                ServerMsg::BinderForgotten { id: id.to_owned() }
            }
            Ok(Err(why)) => refused(Some(id), &why),
            Err(e) => ServerMsg::Error { message: format!("forget_binder failed: {e:#}") },
        }
    }

    /// `watch_worktrees`: binder `id`'s repositories' worktrees, at once (and on each change, when
    /// the reader's repository watch says so: [`Self::worktrees_changed`]).
    pub fn watch_worktrees(&self, backlog: &Arc<Backlog>, id: &str) -> ServerMsg {
        let Some(binder) = self.core.inner.lock().unwrap().binders.iter().find(|b| b.id == id).cloned() else { return refused(Some(id), &Refusal::Unknown) };
        if !binder.open {
            // A closed binder has no watch (W2): it is reopened first.
            return ServerMsg::Error { message: "that project is closed".into() };
        }
        let Some(reader) = self.core.reader.lock().unwrap().clone() else { return ServerMsg::Error { message: "worktrees are not read yet".into() } };
        {
            let mut g = self.core.inner.lock().unwrap();
            let list = g.worktrees.entry(id.to_owned()).or_default();
            if !list.iter().any(|w| same(w, backlog)) {
                list.push(Arc::downgrade(backlog));
            }
        }
        ServerMsg::Worktrees { binder_id: id.to_owned(), repos: binder.roots.iter().filter_map(|r| reader(&r.path)).collect() }
    }

    /// `unwatch_worktrees`.
    pub fn unwatch_worktrees(&self, backlog: &Arc<Backlog>, id: &str) {
        let mut g = self.core.inner.lock().unwrap();
        if let Some(list) = g.worktrees.get_mut(id) {
            list.retain(|w| !same(w, backlog));
            if list.is_empty() {
                g.worktrees.remove(id);
            }
        }
    }

    /// How many `watch_worktrees` watches are held, over every binder (gate W2: a closed binder
    /// holds none).
    pub fn worktree_watches(&self) -> usize {
        self.core.inner.lock().unwrap().worktrees.values().map(Vec::len).sum()
    }

    /// Whether binder `id` has a worktree watch.
    pub fn watches_worktrees(&self, id: &str) -> bool {
        self.core.inner.lock().unwrap().worktrees.contains_key(id)
    }

    /// The repo watcher saw a repository's `worktrees\` change: one read per burst (lane W-B's
    /// coalescer), then every watched binder's list is sent again.
    pub fn worktrees_notice(&self, common: &std::path::Path) {
        self.reads.notice(common);
    }

    /// Every watched binder's list, read and sent again now.
    pub fn worktrees_changed(&self) {
        self.core.worktrees_changed();
    }
}
