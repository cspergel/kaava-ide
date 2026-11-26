//! The collision radar (docs/plans/2026-11-27-collision-radar.md): which files each session's
//! agents edit, and when two sessions edit the same one. Read-only: it reads nothing of its own.
//! What it knows comes from the Spy's records (the edit calls it already parses) and the repo
//! watcher's statuses and change notices; it opens no file and runs no git.
//!
//! - [`path_key`]: a file's identity (CR4), from its path alone.
//! - [`status`]: a status's changed files.
//! - [`index`]: the touch index (§2.1).
//! - [`model`]: the collisions, from the index and the sessions (§2.2), pure.
//!
//! [`Radar`] owns the index, fed from the Spy's thread and the repo watcher's.

pub mod index;
pub mod model;
pub mod path_key;
pub mod status;

use std::sync::Mutex;

use kaava_ipc::{SessionId, TouchedFile};

use crate::agents::claude::spy_watch::Touched;
use index::TouchIndex;
use path_key::PathKey;
use status::DirtySet;

/// The radar's state, shared by its feeds (see the module docs).
#[derive(Default)]
pub struct Radar {
    index: Mutex<TouchIndex>,
}

impl Radar {
    pub fn new() -> Self {
        Self::default()
    }

    fn index(&self) -> std::sync::MutexGuard<'_, TouchIndex> {
        self.index.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Session `session`'s agents' written files, from the Spy, in order. A path that can't be made
    /// absolute (a relative one with no `cwd`) is not a file the radar can name: left out. A record
    /// with no time takes `now` (Unix ms).
    pub fn touched(&self, session: SessionId, touches: &[Touched], now: u64) {
        let mut ix = self.index();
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
        self.index().status(root, common, started, dirty);
    }

    /// Session `session`'s tab is gone: its touches with it.
    pub fn removed(&self, session: SessionId) {
        self.index().remove_session(session);
    }

    /// The files session `session`'s agents edited since each was last clean, the latest first
    /// (see [`TouchedFile`]).
    pub fn touched_files(&self, session: SessionId) -> Vec<TouchedFile> {
        self.index().touched_files(session)
    }

    /// Runs `f` on the index (tests).
    pub fn with_index<R>(&self, f: impl FnOnce(&TouchIndex) -> R) -> R {
        f(&self.index())
    }
}
