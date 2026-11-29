//! Git points (the review cards plan, §2.5): where a session's worktree stood at a moment, kept
//! sealed in `timeline_git` beside its frames. Every function that takes a [`Db`] runs on the
//! state thread.
//!
//! - **What a point holds** ([`GitPoint`]): `HEAD` (short), the branch and the dirty counts, from
//!   the repo watcher's status (no git run for it); and, at a turn end only, the commits since the
//!   session started and its top [`GIT_POINT_FILES`] changed files with their +/−, from one
//!   `diff-index --numstat` pair and one `rev-list --count` through `git.rs` (plumbing, read-only).
//! - **Written only if it may be** at the moment it is written: the frames' rule
//!   ([`store::may_write`]: the tab's screen is saved, the restore mode keeps screens, its project
//!   keeps timelines for its kind of tab).
//! - **Sealed** as `Kind::GitPoint` for its row (`{uuid}|git|{seq}|{at}`), its JSON compressed
//!   with zstd level 1 first. Expiry (7 days by its own time) and Clear are the frames'
//!   (`store::expire`, `store::clear_session`).
//! - **Rate** ([`Gate`], pure, on the caller's clock): at most one point per gap; the first of a
//!   busy spell goes at once, the last is kept for the gap's end, the ones between are carried by
//!   it.

use anyhow::{Context, Result};
use kaava_ipc::{GIT_POINT_FILES, GitFile, GitPoint};
use rusqlite::{OptionalExtension, params};

use super::store;
use crate::{
    git::NumStat,
    state::{Db, Kind, OpenError, Sealed, snapshots::LoadError},
};

/// A sealed point's format: its JSON, zstd level 1, AES-256-GCM ([`Kind::GitPoint`]).
pub const FORMAT: u32 = 1;
const ZSTD_LEVEL: i32 = 1;
/// The most a point opens to (a point is at most a few KiB).
const MAX_RAW: usize = 256 * 1024;

/// The id a point is sealed for: its row and its time, so a point moved to another row opens as
/// damaged.
pub(crate) fn aad_id(uuid: &str, seq: i64, at: i64) -> String {
    format!("{uuid}|git|{seq}|{at}")
}

/// A stored point's plain columns, and whether its `HEAD` differs from the point before's (the
/// strip's `commit`; the first point is not one).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PointRow {
    pub seq: i64,
    pub at: i64,
    pub commit: bool,
}

/// Writes `point` as session `uuid`'s next one, at the database clock's now, if it may be written
/// now. Its seq and time, or `None` (not written).
pub fn store(db: &mut Db, uuid: &str, point: &GitPoint) -> Result<Option<(i64, i64)>> {
    if !store::may_write(db, uuid)? {
        return Ok(None);
    }
    let at = db.now_ms();
    let seq: i64 = db.conn().query_row("SELECT coalesce(max(seq), 0) + 1 FROM timeline_git WHERE session_uuid = ?1", [uuid], |r| r.get(0))?;
    let raw = serde_json::to_vec(point)?;
    let compressed = zstd::bulk::compress(&raw, ZSTD_LEVEL).context("compress a git point")?;
    let sealed = db.seal(Kind::GitPoint, FORMAT, &aad_id(uuid, seq, at), &compressed)?;
    db.conn()
        .execute("INSERT INTO timeline_git (session_uuid, seq, at, key_id, format, data) VALUES (?1, ?2, ?3, ?4, ?5, ?6)", params![uuid, seq, at, sealed.key_id, FORMAT, sealed.record])
        .context("save a git point")?;
    Ok(Some((seq, at)))
}

/// Session `uuid`'s point `seq` and its time: `Ok(None)` if there is none.
pub fn load(db: &mut Db, uuid: &str, seq: i64) -> Result<Option<(i64, GitPoint)>, LoadError> {
    let row = db
        .conn()
        .query_row("SELECT at, key_id, format, data FROM timeline_git WHERE session_uuid = ?1 AND seq = ?2", params![uuid, seq], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, u32>(2)?, r.get::<_, Vec<u8>>(3)?)))
        .optional()
        .map_err(|e| LoadError::Db(e.to_string()))?;
    let Some((at, key_id, format, data)) = row else { return Ok(None) };
    Ok(Some((at, open(db, &Sealed { key_id, record: data }, format, &aad_id(uuid, seq, at)).map_err(LoadError::Open)?)))
}

fn open(db: &Db, sealed: &Sealed, format: u32, id: &str) -> Result<GitPoint, OpenError> {
    if format != FORMAT {
        return Err(OpenError::Damaged);
    }
    let compressed = db.open_sealed(sealed, Kind::GitPoint, format, id)?;
    let raw = zstd::bulk::decompress(&compressed, MAX_RAW).map_err(|_| OpenError::Damaged)?;
    serde_json::from_slice(&raw).map_err(|_| OpenError::Damaged)
}

/// Session `uuid`'s points, oldest first, each marked `commit` when its `HEAD` differs from the
/// one before (each is opened for it: points are few). A point that will not open is left out.
pub fn list(db: &mut Db, uuid: &str) -> Result<Vec<PointRow>> {
    let rows: Vec<(i64, i64, i64, u32, Vec<u8>)> = {
        let mut stmt = db.conn().prepare("SELECT seq, at, key_id, format, data FROM timeline_git WHERE session_uuid = ?1 ORDER BY at, seq")?;
        stmt.query_map([uuid], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?.collect::<rusqlite::Result<_>>()?
    };
    let mut out = Vec::new();
    let mut before: Option<Option<String>> = None;
    for (seq, at, key_id, format, data) in rows {
        let Ok(p) = open(db, &Sealed { key_id, record: data }, format, &aad_id(uuid, seq, at)) else { continue };
        let commit = before.as_ref().is_some_and(|h| *h != p.head);
        before = Some(p.head);
        out.push(PointRow { seq, at, commit });
    }
    Ok(out)
}

/// The files of a point: `diff-index --numstat`'s, the most lines changed first (then by path),
/// at most [`GIT_POINT_FILES`]; and how many more there were.
pub fn files_of(mut stats: Vec<NumStat>) -> (Vec<GitFile>, u32) {
    let lines = |s: &NumStat| u64::from(s.added.unwrap_or(0)) + u64::from(s.removed.unwrap_or(0));
    stats.sort_by(|a, b| lines(b).cmp(&lines(a)).then_with(|| a.path.cmp(&b.path)));
    let more = stats.len().saturating_sub(GIT_POINT_FILES) as u32;
    let files = stats.into_iter().take(GIT_POINT_FILES).map(|s| GitFile { path: s.path, old_path: s.old_path, added: s.added, removed: s.removed }).collect();
    (files, more)
}

/// How an offer to a [`Gate`] goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Offer {
    /// Go now.
    Now,
    /// Wait until this time (ms), then call [`Gate::fire`]: it carries every offer until then.
    Later(u64),
    /// One is waiting already: it carries this one.
    Joined,
}

/// At most one go per gap: the first offer of a busy spell goes at once, and the last is kept for
/// the gap's end (one wait at a time). Pure: the caller's clock, the caller's wait.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Gate {
    last: Option<u64>,
    waiting: bool,
}

impl Gate {
    pub fn offer(&mut self, now: u64, gap: u64) -> Offer {
        if self.waiting {
            return Offer::Joined;
        }
        match self.last {
            Some(last) if now < last.saturating_add(gap) => {
                self.waiting = true;
                Offer::Later(last.saturating_add(gap))
            }
            _ => {
                self.last = Some(now);
                Offer::Now
            }
        }
    }

    /// The wait [`Offer::Later`] named is over, at `now`: whether one was waiting (it goes now).
    pub fn fire(&mut self, now: u64) -> bool {
        if !std::mem::take(&mut self.waiting) {
            return false;
        }
        self.last = Some(now);
        true
    }

    /// [`Gate::fire`] only if the gap since the last go is over at `now`: a wait that outlived an
    /// earlier go (one fired before its gap's end) leaves the next wait to its own end.
    pub fn fire_due(&mut self, now: u64, gap: u64) -> bool {
        if self.last.is_some_and(|l| now < l.saturating_add(gap)) {
            return false;
        }
        self.fire(now)
    }

    /// An offer that must not go at once (more is coming: the turn ends of a busy spell): it waits
    /// for the gap's end, or a whole gap from `now` if the gap since the last go is already over;
    /// [`Offer::Joined`] if one is waiting already. Never [`Offer::Now`].
    pub fn hold(&mut self, now: u64, gap: u64) -> Offer {
        if self.waiting {
            return Offer::Joined;
        }
        self.waiting = true;
        match self.last.map(|l| l.saturating_add(gap)) {
            Some(end) if now < end => Offer::Later(end),
            _ => Offer::Later(now.saturating_add(gap)),
        }
    }

    /// Goes now whatever the gap (the spell is over: nothing more is coming); what was waiting is
    /// carried by this go, and a wait still to end leaves the next to its own gap
    /// ([`Gate::fire_due`]).
    pub fn go(&mut self, now: u64) {
        self.waiting = false;
        self.last = Some(now);
    }

    pub fn waiting(&self) -> bool {
        self.waiting
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{
        Arc,
        atomic::{AtomicI64, Ordering},
    };

    use kaava_ipc::Dirty;

    use super::*;
    use crate::state::{Clock, records};

    const T: i64 = 1_764_072_000_000;
    const A: &str = "0b6f2c1e-8d1a-4c3e-9f00-1234567890ab";

    fn open_db(dir: &std::path::Path) -> (Db, Arc<AtomicI64>) {
        let at = Arc::new(AtomicI64::new(T));
        let read = Arc::clone(&at);
        let clock: Clock = Arc::new(move || read.load(Ordering::SeqCst));
        (Db::open(dir, clock).unwrap().0, at)
    }

    fn session(db: &mut Db, uuid: &str, program: kaava_ipc::Program) {
        let s = records::NewSession { uuid: uuid.into(), run_id: "run".into(), program, cwd: r"C:\proj".into(), cols: 80, rows: 24, cmdline: "claude".into() };
        records::session_spawned(db, &s).unwrap();
    }

    fn point(head: &str, path: &str) -> GitPoint {
        GitPoint {
            head: Some(head.into()),
            branch: Some("main".into()),
            commits: Some(1),
            dirty: Some(Dirty { changed: 1, modified: 1, ..Dirty::default() }),
            files: Some(vec![GitFile { path: path.into(), added: Some(3), removed: Some(1), ..GitFile::default() }]),
            more: 0,
        }
    }

    #[test]
    fn a_point_is_stored_sealed_and_lists_commits_where_head_moved() {
        let dir = tempfile::tempdir().unwrap();
        let (mut db, at) = open_db(dir.path());
        session(&mut db, A, kaava_ipc::Program::Claude);
        let p1 = point("a1b2c3d", "src/MARKER-7f3e.ts");
        assert_eq!(store(&mut db, A, &p1).unwrap(), Some((1, T)));
        at.store(T + 1000, Ordering::SeqCst);
        store(&mut db, A, &GitPoint { dirty: None, ..p1.clone() }).unwrap();
        at.store(T + 2000, Ordering::SeqCst);
        store(&mut db, A, &point("e5f6a7b", "src/b.ts")).unwrap();
        assert_eq!(
            list(&mut db, A).unwrap(),
            [PointRow { seq: 1, at: T, commit: false }, PointRow { seq: 2, at: T + 1000, commit: false }, PointRow { seq: 3, at: T + 2000, commit: true }]
        );
        assert_eq!(load(&mut db, A, 1).unwrap(), Some((T, p1)));
        assert_eq!(load(&mut db, A, 4).unwrap(), None);
        let data: Vec<Vec<u8>> = db.conn().prepare("SELECT data FROM timeline_git").unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
        for d in &data {
            assert!(!d.windows(6).any(|w| w == b"MARKER") && !d.windows(7).any(|w| w == b"a1b2c3d"), "a git point stored in the clear");
            let utf16: Vec<u8> = "MARKER".encode_utf16().flat_map(u16::to_le_bytes).collect();
            assert!(!d.windows(utf16.len()).any(|w| w == utf16.as_slice()));
        }
        assert!(store::bytes(&mut db).unwrap() >= data.iter().map(|d| d.len() as i64).sum::<i64>(), "the timelines' size leaves the points out");
        // Moved to another row, or retimed: damaged, never another point.
        db.conn().execute("UPDATE timeline_git SET at = at + 1 WHERE seq = 1", []).unwrap();
        assert_eq!(load(&mut db, A, 1), Err(LoadError::Open(OpenError::Damaged)));
        assert_eq!(list(&mut db, A).unwrap().iter().map(|r| r.seq).collect::<Vec<_>>(), [2, 3], "a damaged point is left out");
    }

    /// The frames' rule, at write time: P5, the restore mode, and the project's switch for its kind
    /// of tab (a shell tab keeps none by default).
    #[test]
    fn a_point_is_written_only_if_the_timeline_may_be() {
        let dir = tempfile::tempdir().unwrap();
        let (mut db, _) = open_db(dir.path());
        const B: &str = "f47ac10b-58cc-4372-a567-0e02b2c3d479";
        session(&mut db, A, kaava_ipc::Program::Claude);
        session(&mut db, B, kaava_ipc::Program::Shell);
        let p = point("a1b2c3d", "x");
        assert!(store(&mut db, A, &p).unwrap().is_some());
        assert_eq!(store(&mut db, B, &p).unwrap(), None, "a shell tab, by default");
        records::set_save_screen(&mut db, A, false).unwrap();
        assert_eq!(store(&mut db, A, &p).unwrap(), None, "P5");
        records::set_save_screen(&mut db, A, true).unwrap();
        records::set_setting(&mut db, "restore_mode", "tabs").unwrap();
        assert_eq!(store(&mut db, A, &p).unwrap(), None, "the restore mode");
        let n: i64 = db.conn().query_row("SELECT count(*) FROM timeline_git", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 0, "turning saving off cleared the points too");
    }

    #[test]
    fn a_points_files_are_the_most_lines_first_and_capped() {
        let ns = |path: &str, a: Option<u32>, r: Option<u32>| NumStat { path: path.into(), added: a, removed: r, ..NumStat::default() };
        let mut stats: Vec<NumStat> = (0..25).map(|i| ns(&format!("f{i:02}"), Some(i), Some(0))).collect();
        stats.push(ns("bin.png", None, None));
        let (files, more) = files_of(stats);
        assert_eq!(files.len(), GIT_POINT_FILES);
        assert_eq!(more, 6);
        assert_eq!(files[0].path, "f24");
        assert_eq!(files[19].path, "f05");
        // Exactly the cap: nothing more.
        let (files, more) = files_of((0..20).map(|i| ns(&format!("g{i}"), Some(1), Some(1))).collect());
        assert_eq!((files.len(), more), (20, 0));
        assert_eq!(files[0].path, "g0", "equal counts by path");
    }

    /// One go per gap: the first of a spell at once; the rest carried by one wait, to the gap's end.
    #[test]
    fn the_gate_lets_one_through_per_gap_and_keeps_the_last() {
        let mut g = Gate::default();
        assert_eq!(g.offer(0, 30_000), Offer::Now);
        assert_eq!(g.offer(1, 30_000), Offer::Later(30_000));
        for t in 2..10 {
            assert_eq!(g.offer(t * 1000, 30_000), Offer::Joined);
        }
        assert!(g.waiting());
        assert!(g.fire(30_000));
        assert!(!g.fire(30_001), "fired twice");
        // The gap runs from the fire: 1 ms early waits, exactly the gap goes.
        assert_eq!(g.offer(59_999, 30_000), Offer::Later(60_000));
        let mut g3 = Gate::default();
        g3.offer(0, 30_000);
        assert_eq!(g3.offer(30_000, 30_000), Offer::Now, "exactly the gap later");
    }

    /// A wait fired early (at 5 s) and a new wait after it (to 65 s): the first wait's end (30 s)
    /// does not fire the new one; its own end does.
    #[test]
    fn a_wait_that_outlived_an_early_go_leaves_the_next_to_its_gap() {
        let mut g = Gate::default();
        assert_eq!(g.offer(0, 60_000), Offer::Now);
        assert_eq!(g.offer(1_000, 60_000), Offer::Later(60_000));
        assert!(g.fire(5_000), "the early go");
        assert_eq!(g.offer(6_000, 60_000), Offer::Later(65_000));
        assert!(!g.fire_due(60_000, 60_000), "the first wait's end fired the next wait early");
        assert!(g.waiting());
        assert!(g.fire_due(65_000, 60_000));
        assert!(!g.fire_due(130_000, 60_000), "fired with nothing waiting");
    }

    /// A held offer never goes at once: to the gap's end while the gap runs, a whole gap from now
    /// once it is over; a go carries what waited, and the wait's end then fires nothing.
    #[test]
    fn a_held_offer_waits_and_a_go_carries_it() {
        let mut g = Gate::default();
        assert_eq!(g.hold(1_000, 60_000), Offer::Later(61_000), "no go yet: a whole gap");
        assert_eq!(g.hold(2_000, 60_000), Offer::Joined);
        g.go(3_000);
        assert!(!g.waiting());
        assert!(!g.fire_due(61_000, 60_000), "the carried wait fired at its end");
        assert_eq!(g.hold(4_000, 60_000), Offer::Later(63_000), "within the gap: its end");
        g.go(5_000);
        assert_eq!(g.hold(200_000, 60_000), Offer::Later(260_000), "the gap long over: a whole gap");
    }
}
