//! The collision radar (docs/plans/2026-11-27-collision-radar.md): which files each session's
//! agents edit, and when two sessions edit the same one. Read-only: it reads nothing of its own.
//! What it knows comes from the Spy's records (the edit calls it already parses) and the repo
//! watcher's statuses and change notices; it opens no file and runs no git.
//!
//! - [`path_key`]: a file's identity (CR4), from its path alone.
//! - [`status`]: a status's changed files.
//! - [`index`]: the touch index (§2.1).
//! - [`disk`]: disk changes no edit call explains (L2).
//! - [`model`]: the collisions, from the index and the sessions (§2.2), pure.
//!
//! [`Radar`] owns the index, fed from the Spy's thread and the repo watcher's.

pub mod disk;
pub mod index;
pub mod model;
pub mod path_key;
pub mod status;

use std::{collections::HashMap, sync::Mutex};

use kaava_ipc::{SessionId, TouchedFile};

use crate::agents::claude::spy_watch::Touched;
use disk::Disk;
use index::TouchIndex;
use model::{Activity, Facts};
use path_key::{PathKey, absolute, fold};
use status::DirtySet;

/// What the radar knows of a session (made into [`Facts`] when asked: its folder's root is looked
/// up then, as roots are learned later than links).
#[derive(Debug, Clone, Default)]
struct Session {
    /// Its folder, as Claude last recorded it, made absolute and folded.
    cwd: Option<String>,
    activity: Option<Activity>,
    isolated_since: Option<u64>,
}

#[derive(Default)]
struct Inner {
    index: TouchIndex,
    disk: Disk,
    sessions: HashMap<SessionId, Session>,
}

/// The radar's state, shared by its feeds (see the module docs).
#[derive(Default)]
pub struct Radar {
    inner: Mutex<Inner>,
}

impl Radar {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Session `session`'s agents' written files, from the Spy, in order. A path that can't be made
    /// absolute (a relative one with no `cwd`) is not a file the radar can name: left out. A record
    /// with no time takes `now` (Unix ms).
    pub fn touched(&self, session: SessionId, touches: &[Touched], now: u64) {
        let ix = &mut self.lock().index;
        for t in touches {
            match t {
                Touched::Edit { child, id, path, cwd, at } => {
                    if let Some(key) = PathKey::new(path, cwd.as_deref()) {
                        ix.edit_called(session, child.as_deref(), id.as_deref(), &key, at.unwrap_or(now));
                    }
                }
                Touched::Done { child, id, at, failed } => ix.edit_done(session, child.as_deref(), id, at.unwrap_or(now), *failed),
                Touched::Restarted { child } => ix.forget(session, child.as_deref()),
            }
        }
    }

    /// The repo watcher's status of the worktree at `root` (of the repository whose common git
    /// folder is `common`), begun at `started` (Unix ms): its output, or `None` if it failed.
    pub fn status(&self, root: &str, common: &str, started: u64, out: Option<&str>) {
        let dirty = out.map(DirtySet::parse);
        self.lock().index.status(root, common, started, dirty);
    }

    /// The repo watcher saw `rel` (relative to the worktree at `root`) change at `now` (Unix ms):
    /// one hash lookup, and a judgement [`disk::SETTLE`] later if it is a touched file. Whether it
    /// is one.
    pub fn disk_changed(&self, root: &str, rel: &str, now: u64) -> bool {
        let mut st = self.lock();
        let facts = facts(&st);
        let Inner { index, disk, .. } = &mut *st;
        disk.changed(index, &format!("{}\\{rel}", root.trim_end_matches('\\')), now, &facts)
    }

    /// Judges the disk changes due by `now` (Unix ms). Whether any made an L2 candidate.
    pub fn settle(&self, now: u64) -> bool {
        let mut st = self.lock();
        let Inner { index, disk, .. } = &mut *st;
        disk.settle(index, now)
    }

    /// When the next disk change is due to be judged (Unix ms).
    pub fn next_judgement(&self) -> Option<u64> {
        self.lock().disk.next()
    }

    /// Claude tab `session` started at `now`; `isolated`: as `claude --worktree` (its own copy from
    /// then on).
    pub fn claude_tab(&self, session: SessionId, isolated: bool, now: u64) {
        let mut st = self.lock();
        let s = st.sessions.entry(session).or_default();
        s.activity = Some(Activity::Idle);
        s.isolated_since = isolated.then_some(now);
    }

    /// Tab `session`'s folder, as Claude last recorded it.
    pub fn linked(&self, session: SessionId, cwd: Option<&str>) {
        let cwd = cwd.and_then(|c| absolute(c, None)).map(|c| fold(&c));
        if cwd.is_some() {
            self.lock().sessions.entry(session).or_default().cwd = cwd;
        }
    }

    /// Tab `session`'s pid file's `status` (`busy`, `idle`, `waiting`). Whether that changed what
    /// the radar knew.
    pub fn activity(&self, session: SessionId, status: Option<&str>) -> bool {
        let a = match status {
            Some("busy") => Activity::Working,
            Some("waiting") => Activity::NeedsYou,
            _ => Activity::Idle,
        };
        let mut st = self.lock();
        let s = st.sessions.entry(session).or_default();
        if matches!(s.activity, Some(Activity::Ended(_))) || s.activity == Some(a) {
            return false;
        }
        s.activity = Some(a);
        true
    }

    /// Tab `session`'s process ended at `now` (Unix ms).
    pub fn ended(&self, session: SessionId, now: u64) {
        self.lock().sessions.entry(session).or_default().activity = Some(Activity::Ended(now));
    }

    /// Session `session`'s tab is gone: its touches with it.
    pub fn removed(&self, session: SessionId) {
        let mut st = self.lock();
        st.index.remove_session(session);
        st.sessions.remove(&session);
    }

    /// The files session `session`'s agents edited since each was last clean, the latest first
    /// (see [`TouchedFile`]).
    pub fn touched_files(&self, session: SessionId) -> Vec<TouchedFile> {
        self.lock().index.touched_files(session)
    }

    /// Runs `f` on the index (tests).
    pub fn with_index<R>(&self, f: impl FnOnce(&TouchIndex) -> R) -> R {
        f(&self.lock().index)
    }
}

/// The sessions' facts now, their folders' roots looked up in the index.
fn facts(st: &Inner) -> HashMap<SessionId, Facts> {
    st.sessions
        .iter()
        .map(|(id, s)| {
            let root = s.cwd.as_deref().and_then(|c| st.index.roots().locate(c));
            (*id, Facts { activity: s.activity.unwrap_or(Activity::Idle), root, isolated_since: s.isolated_since })
        })
        .collect()
}
