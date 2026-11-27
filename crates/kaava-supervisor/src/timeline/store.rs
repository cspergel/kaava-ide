//! The timeline's rows in `state.db` (`timeline_frames`; the review plan's §2.5). Every function
//! here runs on the state thread, given the [`Db`].
//!
//! - **A frame is written only if it may be** at the moment it is written (the review fix of
//!   Phase 1): the session's screen is saved (P5), the restore mode keeps screens, and its
//!   project keeps timelines for its kind of tab (agent tabs on, shell tabs off, by default). A
//!   frame taken before "Don't save this tab's screen" and written after it is dropped.
//! - **Built here,** off the session lock: the grid copied under it becomes rows and runs, is
//!   encoded, compressed and sealed ([`frame::seal`]).
//! - **Caps** ([`policy::TIMELINE_SESSION_CAP`], [`policy::TIMELINE_CAP`]): past one, frames are
//!   thinned, oldest first in each step, down to [`LOW_WATER`] of it: working frames down to one
//!   per [`THIN_WORKING_TO`], then prompt frames, then (for the total) whole ended sessions, and
//!   only then turn-end, Needs-you and exit frames.
//! - **Expiry** ([`expire`]): by each frame's own time, [`policy::TIMELINE_DAYS`] after it was
//!   taken (at most the retention setting, so a frame never outlives its key), whatever its
//!   session is doing. **Clear** deletes them with the screens (`state::expiry`).

use anyhow::{Context, Result};
use rusqlite::{OptionalExtension, params};

use super::{
    capture::Trigger,
    frame::{self, Frame, Grid},
};
use crate::state::{Db, OpenError, Sealed, expiry, policy};

/// Thinning brings a total over its cap down to this share of it, so it runs once in a while, not
/// at every frame.
pub const LOW_WATER: f64 = 0.9;
/// Thinning's first step keeps one working frame per this long (ms).
pub const THIN_WORKING_TO: i64 = 5 * 60 * 1000;

/// The id a frame is sealed for: its row and its plain columns, so a frame moved to another row or
/// relabelled opens as damaged.
pub(crate) fn aad_id(uuid: &str, seq: i64, at: i64, trigger: u8, cols: u16, rows: u16) -> String {
    format!("{uuid}|frame|{seq}|{at}|{trigger}|{cols}x{rows}")
}

/// How a write went.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Stored {
    /// It may be written, and was.
    pub written: bool,
    pub raw: usize,
    pub stored: usize,
    /// Frames the caps thinned.
    pub thinned: usize,
    /// Its seq and time (the timeline's live event; 0 when not written).
    pub seq: i64,
    pub at: i64,
}

/// A frame's plain columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameRow {
    pub seq: i64,
    pub at: i64,
    pub trigger: Trigger,
    pub cols: u16,
    pub rows: u16,
}

/// Whether a session of `program` in folder `cwd` keeps a timeline: its project's setting, agent
/// tabs on and shell tabs off when it has none.
pub fn project_keeps(db: &mut Db, cwd: &str, program: kaava_ipc::Program) -> Result<bool> {
    // An agent's tab (any adapter's) is the agents' column; anything else a shell's.
    let agent = crate::agents::for_program(program).is_some();
    let column = if agent { "timeline_agents" } else { "timeline_shells" };
    let set: Option<bool> = db.conn().query_row(&format!("SELECT {column} FROM projects WHERE path = ?1"), [cwd], |r| r.get(0)).optional()?;
    Ok(set.unwrap_or(agent))
}

/// Whether the project of folder `path` keeps timelines for its agent tabs and its shell tabs, as
/// [`project_keeps`] reads each (Customize's switches).
pub fn keeps(db: &mut Db, path: &str) -> Result<(bool, bool)> {
    Ok((project_keeps(db, path, kaava_ipc::Program::Claude)?, project_keeps(db, path, kaava_ipc::Program::Shell)?))
}

/// The project of folder `path` keeps timelines for agent tabs (`agents`) and shell tabs (`shells`).
pub fn set_project_keeps(db: &mut Db, path: &str, agents: bool, shells: bool) -> Result<()> {
    let now = db.now_ms();
    db.conn().execute(
        "INSERT INTO projects (path, timeline_agents, timeline_shells, created_at) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(path) DO UPDATE SET timeline_agents = excluded.timeline_agents, timeline_shells = excluded.timeline_shells",
        params![path, agents, shells, now],
    )?;
    Ok(())
}

/// Whether session `uuid`'s frames may be written now (see the module docs).
pub(crate) fn may_write(db: &mut Db, uuid: &str) -> Result<bool> {
    let row: Option<(bool, String, Option<String>)> =
        db.conn().query_row("SELECT save_screen, program, cwd FROM sessions WHERE uuid = ?1", [uuid], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()?;
    let Some((saves, program, cwd)) = row else { return Ok(false) };
    let mode: Option<String> = db.conn().query_row("SELECT value FROM settings WHERE key = 'restore_mode'", [], |r| r.get(0)).optional()?;
    let mode = mode.as_deref().and_then(crate::state::records::restore_mode_of).unwrap_or(policy::DEFAULT_RESTORE_MODE);
    let program = match program.as_str() {
        "claude" => kaava_ipc::Program::Claude,
        "shell" => kaava_ipc::Program::Shell,
        _ => return Ok(false),
    };
    Ok(saves && mode == kaava_ipc::RestoreMode::TabsAndScreens && project_keeps(db, cwd.as_deref().unwrap_or(""), program)?)
}

/// Writes the frame of `grid`, taken for `trigger`, as session `uuid`'s next one, at the
/// database clock's now; then holds the caps.
pub fn store(db: &mut Db, uuid: &str, trigger: Trigger, grid: &Grid) -> Result<Stored> {
    if !may_write(db, uuid)? {
        return Ok(Stored::default());
    }
    let at = db.now_ms();
    let f = Frame::build(grid);
    let seq: i64 = db.conn().query_row("SELECT coalesce(max(seq), 0) + 1 FROM timeline_frames WHERE session_uuid = ?1", [uuid], |r| r.get(0))?;
    let id = aad_id(uuid, seq, at, trigger as u8, f.cols, f.rows);
    let sealed = frame::seal(db, &id, &f)?;
    db.conn()
        .execute(
            "INSERT INTO timeline_frames (session_uuid, seq, at, trigger, cols, rows, key_id, format, raw_len, data) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![uuid, seq, at, trigger as u8, f.cols, f.rows, sealed.sealed.key_id, frame::FORMAT, sealed.raw as i64, sealed.sealed.record],
        )
        .context("save a timeline frame")?;
    let thinned = thin(db, uuid, policy::TIMELINE_SESSION_CAP, policy::TIMELINE_CAP)?;
    Ok(Stored { written: true, raw: sealed.raw, stored: sealed.sealed.record.len(), thinned, seq, at })
}

/// Session `uuid`'s frames, oldest first.
pub fn list(db: &mut Db, uuid: &str) -> Result<Vec<FrameRow>> {
    let mut stmt = db.conn().prepare("SELECT seq, at, trigger, cols, rows FROM timeline_frames WHERE session_uuid = ?1 ORDER BY at, seq")?;
    let rows = stmt.query_map([uuid], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, u8>(2)?, r.get::<_, u16>(3)?, r.get::<_, u16>(4)?)))?;
    let mut out = Vec::new();
    for row in rows {
        let (seq, at, trigger, cols, rows) = row?;
        if let Some(trigger) = Trigger::of(trigger) {
            out.push(FrameRow { seq, at, trigger, cols, rows });
        }
    }
    Ok(out)
}

/// Session `uuid`'s frame `seq`'s plain columns (`None`: there is none).
pub fn row(db: &mut Db, uuid: &str, seq: i64) -> Result<Option<FrameRow>> {
    let r = db
        .conn()
        .query_row("SELECT at, trigger, cols, rows FROM timeline_frames WHERE session_uuid = ?1 AND seq = ?2", params![uuid, seq], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, u8>(1)?, r.get::<_, u16>(2)?, r.get::<_, u16>(3)?)))
        .optional()?;
    Ok(r.and_then(|(at, trigger, cols, rows)| Some(FrameRow { seq, at, trigger: Trigger::of(trigger)?, cols, rows })))
}

/// Session `uuid`'s frame `seq`: `Ok(None)` if there is none, an [`OpenError`] if it will not open.
pub fn load(db: &mut Db, uuid: &str, seq: i64) -> Result<Option<Frame>, crate::state::snapshots::LoadError> {
    use crate::state::snapshots::LoadError;
    let row = db
        .conn()
        .query_row("SELECT at, trigger, cols, rows, key_id, format, data FROM timeline_frames WHERE session_uuid = ?1 AND seq = ?2", params![uuid, seq], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, u8>(1)?, r.get::<_, u16>(2)?, r.get::<_, u16>(3)?, r.get::<_, i64>(4)?, r.get::<_, u32>(5)?, r.get::<_, Vec<u8>>(6)?))
        })
        .optional()
        .map_err(|e| LoadError::Db(e.to_string()))?;
    let Some((at, trigger, cols, rows, key_id, format, data)) = row else { return Ok(None) };
    let id = aad_id(uuid, seq, at, trigger, cols, rows);
    let f = frame::open(db, &Sealed { key_id, record: data }, format, &id).map_err(LoadError::Open)?;
    if (f.cols, f.rows) != (cols, rows) {
        return Err(LoadError::Open(OpenError::Damaged));
    }
    Ok(Some(f))
}

/// The bytes the timelines take, in all (Customize → Saved screens).
pub fn bytes(db: &mut Db) -> Result<i64> {
    Ok(db.conn().query_row("SELECT coalesce(sum(length(data)), 0) + (SELECT coalesce(sum(length(data)), 0) FROM timeline_git) FROM timeline_frames", [], |r| r.get(0))?)
}

/// One frame as thinning sees it.
struct Thin {
    uuid: String,
    seq: i64,
    at: i64,
    trigger: u8,
    len: i64,
    /// Its session has ended: when (`None`: live).
    ended: Option<i64>,
}

/// Holds session `uuid`'s frames to `session_cap` bytes and every session's to `total_cap`
/// (see the module docs). Returns how many it deleted.
pub fn thin(db: &mut Db, uuid: &str, session_cap: u64, total_cap: u64) -> Result<usize> {
    Ok(hold(db, Some(uuid), session_cap)? + hold(db, None, total_cap)?)
}

fn hold(db: &mut Db, scope: Option<&str>, cap: u64) -> Result<usize> {
    let total: i64 = match scope {
        Some(u) => db.conn().query_row("SELECT coalesce(sum(length(data)), 0) FROM timeline_frames WHERE session_uuid = ?1", [u], |r| r.get(0))?,
        None => db.conn().query_row("SELECT coalesce(sum(length(data)), 0) FROM timeline_frames", [], |r| r.get(0))?,
    };
    if total <= cap as i64 {
        return Ok(0);
    }
    let mut over = total - (cap as f64 * LOW_WATER) as i64;
    let frames: Vec<Thin> = {
        let mut stmt = db.conn().prepare(
            "SELECT f.session_uuid, f.seq, f.at, f.trigger, length(f.data), CASE WHEN s.state = 'live' THEN NULL ELSE coalesce(s.ended_at, s.created_at) END
             FROM timeline_frames f JOIN sessions s ON s.uuid = f.session_uuid WHERE ?1 IS NULL OR f.session_uuid = ?1 ORDER BY f.session_uuid, f.at, f.seq",
        )?;
        stmt.query_map([scope], |r| Ok(Thin { uuid: r.get(0)?, seq: r.get(1)?, at: r.get(2)?, trigger: r.get(3)?, len: r.get(4)?, ended: r.get(5)? }))?.collect::<rusqlite::Result<_>>()?
    };
    // The order frames go in (indices into `frames`), step by step, oldest first in each.
    let by_age = |mut v: Vec<usize>| {
        v.sort_by_key(|&i| (frames[i].at, frames[i].seq));
        v
    };
    // 1. Working frames closer than THIN_WORKING_TO to the last one kept of their session.
    let mut crowded = Vec::new();
    let mut kept: Option<(&str, i64)> = None;
    for (i, f) in frames.iter().enumerate().filter(|(_, f)| f.trigger == Trigger::Working as u8) {
        match kept {
            Some((u, at)) if u == f.uuid && f.at - at < THIN_WORKING_TO => crowded.push(i),
            _ => kept = Some((&f.uuid, f.at)),
        }
    }
    let mut order = by_age(crowded);
    // 2. Prompt frames.
    order.extend(by_age((0..frames.len()).filter(|&i| frames[i].trigger == Trigger::Prompt as u8).collect()));
    // 3. Whole ended sessions, the one that ended first first (only across sessions).
    if scope.is_none() {
        let mut ended: Vec<usize> = (0..frames.len()).filter(|&i| frames[i].ended.is_some()).collect();
        ended.sort_by_key(|&i| (frames[i].ended, frames[i].uuid.clone(), frames[i].at, frames[i].seq));
        order.extend(ended);
    }
    // 4. Everything else: turn ends, Needs you and exits last.
    order.extend(by_age((0..frames.len()).collect()));
    let mut gone = vec![false; frames.len()];
    let tx = db.conn().transaction()?;
    let mut n = 0;
    for i in order {
        if over <= 0 {
            break;
        }
        if std::mem::replace(&mut gone[i], true) {
            continue;
        }
        tx.execute("DELETE FROM timeline_frames WHERE session_uuid = ?1 AND seq = ?2", params![frames[i].uuid, frames[i].seq])?;
        over -= frames[i].len;
        n += 1;
    }
    tx.commit()?;
    Ok(n)
}

/// The days frames are kept: [`policy::TIMELINE_DAYS`], or the retention setting if it is shorter
/// (a frame must never outlive the key it is sealed under).
pub fn days(db: &mut Db) -> u32 {
    policy::TIMELINE_DAYS.min(expiry::retention_days(db))
}

/// Deletes every frame and git point taken more than [`days`] ago, by its own time (a frame
/// exactly that old is kept until the next run). Returns how many went. The caller gives the
/// space back.
pub fn expire(db: &mut Db) -> Result<usize> {
    let cutoff = db.now_ms() - i64::from(days(db)) * expiry::DAY_MS;
    let tx = db.conn().transaction()?;
    let n = tx.execute("DELETE FROM timeline_frames WHERE at < ?1", [cutoff])? + tx.execute("DELETE FROM timeline_git WHERE at < ?1", [cutoff])?;
    tx.commit()?;
    Ok(n)
}

/// Deletes session `uuid`'s frames and git points (Clear this tab; the caller truncates the WAL).
pub fn clear_session(db: &mut Db, uuid: &str) -> Result<()> {
    let tx = db.conn().transaction()?;
    tx.execute("DELETE FROM timeline_frames WHERE session_uuid = ?1", [uuid])?;
    tx.execute("DELETE FROM timeline_git WHERE session_uuid = ?1", [uuid])?;
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::{
        Arc,
        atomic::{AtomicI64, Ordering},
    };

    use super::*;
    use crate::{
        engine::Engine,
        state::{Clock, records, snapshots::LoadError},
    };

    const T: i64 = 1_764_072_000_000;
    const A: &str = "0b6f2c1e-8d1a-4c3e-9f00-1234567890ab";
    const B: &str = "f47ac10b-58cc-4372-a567-0e02b2c3d479";
    const MIN: i64 = 60_000;

    fn open(dir: &std::path::Path) -> (Db, Arc<AtomicI64>) {
        let at = Arc::new(AtomicI64::new(T));
        let read = Arc::clone(&at);
        let clock: Clock = Arc::new(move || read.load(Ordering::SeqCst));
        (Db::open(dir, clock).unwrap().0, at)
    }

    fn session(db: &mut Db, uuid: &str, program: kaava_ipc::Program) {
        let s = records::NewSession { uuid: uuid.into(), run_id: "run".into(), program, cwd: r"C:\proj".into(), cols: 80, rows: 24, cmdline: "claude".into() };
        records::session_spawned(db, &s).unwrap();
    }

    fn grid(text: &str) -> Grid {
        let mut e = Engine::new(80, 24);
        e.feed(text.as_bytes());
        e.settle();
        Grid::copy(&e)
    }

    fn count(db: &mut Db) -> i64 {
        db.conn().query_row("SELECT count(*) FROM timeline_frames", [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn a_stored_frame_lists_and_opens_to_the_screen_and_is_sealed() {
        let dir = tempfile::tempdir().unwrap();
        let (mut db, at) = open(dir.path());
        session(&mut db, A, kaava_ipc::Program::Claude);
        let s = store(&mut db, A, Trigger::Prompt, &grid("> MARKER-51d0 fix the lint")).unwrap();
        assert!(s.written && s.stored > 0 && s.thinned == 0, "{s:?}");
        at.store(T + MIN, Ordering::SeqCst);
        store(&mut db, A, Trigger::TurnEnd, &grid("done")).unwrap();
        let rows = list(&mut db, A).unwrap();
        assert_eq!(rows, [FrameRow { seq: 1, at: T, trigger: Trigger::Prompt, cols: 80, rows: 24 }, FrameRow { seq: 2, at: T + MIN, trigger: Trigger::TurnEnd, cols: 80, rows: 24 }]);
        let f = load(&mut db, A, 1).unwrap().unwrap();
        assert_eq!(f, Frame::build(&grid("> MARKER-51d0 fix the lint")));
        assert_eq!(load(&mut db, A, 3).unwrap(), None);
        let data: Vec<Vec<u8>> = db.conn().prepare("SELECT data FROM timeline_frames").unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
        assert!(!data.iter().any(|d| d.windows(6).any(|w| w == b"MARKER")), "a frame stored in the clear");
        assert_eq!(bytes(&mut db).unwrap(), data.iter().map(|d| d.len() as i64).sum::<i64>());
        // A plain column changed: the frame is damaged, never another one.
        for (column, value) in [("at", "1"), ("trigger", "4"), ("seq", "9"), ("cols", "81")] {
            let dir = tempfile::tempdir().unwrap();
            let (mut db, _) = open(dir.path());
            session(&mut db, A, kaava_ipc::Program::Claude);
            store(&mut db, A, Trigger::Prompt, &grid("x")).unwrap();
            db.conn().execute(&format!("UPDATE timeline_frames SET {column} = {value}"), []).unwrap();
            let seq = if column == "seq" { 9 } else { 1 };
            assert_eq!(load(&mut db, A, seq), Err(LoadError::Open(OpenError::Damaged)), "{column}");
        }
    }

    /// P5 and the restore mode, at write time; agent tabs on and shell tabs off by default, each
    /// switchable per project.
    #[test]
    fn a_frame_is_written_only_if_it_may_be_when_it_is_written() {
        let dir = tempfile::tempdir().unwrap();
        let (mut db, _) = open(dir.path());
        session(&mut db, A, kaava_ipc::Program::Claude);
        session(&mut db, B, kaava_ipc::Program::Shell);
        let g = grid("screen");
        assert!(store(&mut db, A, Trigger::Working, &g).unwrap().written, "an agent tab, by default");
        assert!(!store(&mut db, B, Trigger::Working, &g).unwrap().written, "a shell tab, by default");
        records::set_save_screen(&mut db, A, false).unwrap();
        assert_eq!(count(&mut db), 0, "turning saving off cleared its timeline too");
        assert!(!store(&mut db, A, Trigger::Working, &g).unwrap().written, "P5: written after the tab's saving was turned off");
        records::set_save_screen(&mut db, A, true).unwrap();
        for (mode, kept) in [("tabs", false), ("nothing", false), ("tabs_and_screens", true)] {
            records::set_setting(&mut db, "restore_mode", mode).unwrap();
            assert_eq!(store(&mut db, A, Trigger::Working, &g).unwrap().written, kept, "{mode}");
        }
        set_project_keeps(&mut db, r"C:\proj", false, true).unwrap();
        assert!(!store(&mut db, A, Trigger::Working, &g).unwrap().written, "the project keeps none for agent tabs");
        assert!(store(&mut db, B, Trigger::Working, &g).unwrap().written, "the project keeps them for shell tabs");
        assert!(!project_keeps(&mut db, r"C:\proj", kaava_ipc::Program::Claude).unwrap());
        assert!(project_keeps(&mut db, r"C:\other", kaava_ipc::Program::Claude).unwrap());
        assert!(!project_keeps(&mut db, r"C:\other", kaava_ipc::Program::Shell).unwrap());
        assert!(!store(&mut db, "00000000-0000-4000-8000-00000000000f", Trigger::Working, &g).unwrap().written, "an unknown session");
    }

    /// Customize's line (`timeline_keeps`, `set_timeline_keeps`): the defaults (agent tabs on,
    /// shell tabs off), the switches set and read back for that folder only, the size as stored,
    /// the days as kept, a bad folder refused; and the write-time check obeys the switch at once.
    #[test]
    fn the_switches_are_read_and_set_with_the_size_and_days() {
        let dir = tempfile::tempdir().unwrap();
        let (mut db, _) = open(dir.path());
        let line = |db: &mut Db, path: &str, set: Option<(bool, bool)>| match crate::timeline::keeps(db, path.into(), set).unwrap() {
            kaava_ipc::ServerMsg::TimelineKeeps { path: p, agents, shells, bytes, days } => (p, agents, shells, bytes, days),
            other => panic!("{other:?}"),
        };
        assert_eq!(line(&mut db, r"C:\proj", None), (r"C:\proj".into(), true, false, 0, policy::TIMELINE_DAYS));
        session(&mut db, A, kaava_ipc::Program::Claude);
        let first = store(&mut db, A, Trigger::Working, &grid("screen")).unwrap();
        assert!(first.written);
        let stored: i64 = db.conn().query_row("SELECT sum(length(data)) FROM timeline_frames", [], |r| r.get(0)).unwrap();
        assert_eq!(first.stored as i64, stored);
        assert_eq!(line(&mut db, r"C:\proj", None).3, stored as u64, "the size as stored");
        assert_eq!(line(&mut db, r"C:\proj", Some((false, true))), (r"C:\proj".into(), false, true, stored as u64, policy::TIMELINE_DAYS));
        assert!(!store(&mut db, A, Trigger::Working, &grid("later")).unwrap().written, "a live agent tab, switched off: not written");
        assert!(!line(&mut db, r"C:\proj", None).1, "kept");
        assert_eq!(line(&mut db, r"C:\other", None), (r"C:\other".into(), true, false, stored as u64, policy::TIMELINE_DAYS), "another folder keeps its defaults");
        assert!(line(&mut db, r"C:\proj", Some((true, false))).1);
        assert!(store(&mut db, A, Trigger::Working, &grid("again")).unwrap().written, "switched on again");
        // The days: the timeline's own, or the retention setting when it is shorter.
        for (retention, days) in [("3", 3), ("6", 6), ("7", 7), ("30", 7)] {
            records::set_setting(&mut db, "retention_days", retention).unwrap();
            assert_eq!(line(&mut db, r"C:\proj", None).4, days, "retention {retention}");
        }
        // The folder: none, or longer than MAX_KEEPS_PATH, is refused; at it, taken.
        let projects = |db: &mut Db| -> i64 { db.conn().query_row("SELECT count(*) FROM projects", [], |r| r.get(0)).unwrap() };
        let long = "C".repeat(kaava_ipc::MAX_KEEPS_PATH);
        assert!(!line(&mut db, &long, Some((false, false))).1, "a folder of MAX_KEEPS_PATH bytes");
        let before = projects(&mut db);
        for bad in [String::new(), format!("{long}x")] {
            assert!(crate::timeline::keeps(&mut db, bad.clone(), Some((false, false))).is_err(), "{} bytes", bad.len());
        }
        assert_eq!(projects(&mut db), before, "a refused set wrote nothing");
    }

    /// A frame row of `len` random bytes (thinning reads only sizes, times and triggers).
    fn raw(db: &mut Db, uuid: &str, seq: i64, at: i64, trigger: Trigger, len: usize) {
        db.conn()
            .execute(
                "INSERT INTO timeline_frames (session_uuid, seq, at, trigger, cols, rows, key_id, format, raw_len, data) VALUES (?1, ?2, ?3, ?4, 80, 24, 1, 1, 0, randomblob(?5))",
                params![uuid, seq, at, trigger as u8, len as i64],
            )
            .unwrap();
    }

    fn left(db: &mut Db) -> Vec<(String, i64, u8)> {
        db.conn().prepare("SELECT session_uuid, seq, trigger FROM timeline_frames ORDER BY session_uuid, seq").unwrap().query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap().map(Result::unwrap).collect()
    }

    /// An hour of work: a working frame a minute (seq 1-60), a prompt every 10 minutes (61-66)
    /// and a turn end every 10 minutes (67-72), each 1000 bytes.
    fn an_hour(db: &mut Db, uuid: &str, start: i64) {
        for m in 0..60 {
            raw(db, uuid, m + 1, start + m * MIN, Trigger::Working, 1000);
        }
        for i in 0..6 {
            raw(db, uuid, 61 + i, start + i * 10 * MIN + 1, Trigger::Prompt, 1000);
            raw(db, uuid, 67 + i, start + i * 10 * MIN + 9 * MIN + 2, Trigger::TurnEnd, 1000);
        }
    }

    #[test]
    fn the_session_cap_holds_at_its_boundary_and_thins_working_frames_first() {
        let dir = tempfile::tempdir().unwrap();
        let (mut db, _) = open(dir.path());
        session(&mut db, A, kaava_ipc::Program::Claude);
        an_hour(&mut db, A, T);
        // At exactly the cap: nothing goes.
        assert_eq!(thin(&mut db, A, 72_000, u64::MAX).unwrap(), 0);
        // A byte under: down to 90 % of it (64 799 bytes: 8 frames go), all working frames that
        // sit within 5 minutes of the one kept before them, oldest first.
        assert_eq!(thin(&mut db, A, 71_999, u64::MAX).unwrap(), 8);
        let kept = left(&mut db);
        let gone: Vec<i64> = (1..=72).filter(|s| !kept.iter().any(|(_, seq, _)| seq == s)).collect();
        assert_eq!(gone, [2, 3, 4, 5, 7, 8, 9, 10]);
        // Much less room: every crowded working frame (48), then the prompts (6), then the oldest
        // of the rest; the turn ends are the last to go.
        assert_eq!(thin(&mut db, A, 20_000, u64::MAX).unwrap(), 64 - 18);
        let kept: Vec<u8> = left(&mut db).iter().map(|(_, _, t)| *t).collect();
        assert_eq!(kept.len(), 18);
        assert_eq!(kept.iter().filter(|t| **t == Trigger::TurnEnd as u8).count(), 6, "a turn end went before a working or prompt frame");
        assert_eq!(kept.iter().filter(|t| **t == Trigger::Prompt as u8).count(), 0, "a prompt outlived a working frame");
    }

    #[test]
    fn the_total_cap_takes_whole_ended_sessions_before_a_live_ones_events() {
        let dir = tempfile::tempdir().unwrap();
        let (mut db, _) = open(dir.path());
        session(&mut db, A, kaava_ipc::Program::Claude);
        session(&mut db, B, kaava_ipc::Program::Claude);
        for i in 0..10 {
            raw(&mut db, A, i + 1, T + i * 10 * MIN, Trigger::TurnEnd, 1000);
            raw(&mut db, B, i + 1, T + i * 10 * MIN + 1, Trigger::TurnEnd, 1000);
        }
        records::session_exited(&mut db, B, Some(0)).unwrap();
        assert_eq!(thin(&mut db, A, u64::MAX, 20_000).unwrap(), 0, "at exactly the cap");
        // 90 % of 19 999: 3 frames go, all the ended session's, though A's are older.
        assert_eq!(thin(&mut db, A, u64::MAX, 19_999).unwrap(), 3);
        let b: Vec<i64> = left(&mut db).iter().filter(|(u, _, _)| u == B).map(|(_, s, _)| *s).collect();
        assert_eq!(b, (4..=10).collect::<Vec<_>>());
        assert_eq!(left(&mut db).iter().filter(|(u, _, _)| u == A).count(), 10);
    }

    /// RV10: by each frame's own time, on a live session (one that has run for 9 days keeps
    /// only its last 7); exactly 7 days old is kept until the next run.
    #[test]
    fn frames_expire_seven_days_after_they_were_taken_even_on_a_live_session() {
        let dir = tempfile::tempdir().unwrap();
        let (mut db, _) = open(dir.path());
        session(&mut db, A, kaava_ipc::Program::Claude);
        let day = expiry::DAY_MS;
        for (seq, t) in [(1, T - 9 * day), (2, T - 7 * day - 1), (3, T - 7 * day), (4, T - day)] {
            raw(&mut db, A, seq, t, Trigger::TurnEnd, 100);
        }
        db.conn().execute("INSERT INTO timeline_git (session_uuid, seq, at, key_id, format, data) VALUES (?1, 1, ?2, 1, 1, x'00'), (?1, 2, ?3, 1, 1, x'00')", params![A, T - 8 * day, T - day]).unwrap();
        let out = expiry::run(&mut db).unwrap();
        assert_eq!(out, expiry::Expired::default(), "the screens' own counts are untouched");
        let seqs: Vec<i64> = left(&mut db).iter().map(|(_, s, _)| *s).collect();
        assert_eq!(seqs, [3, 4]);
        let git: i64 = db.conn().query_row("SELECT count(*) FROM timeline_git", [], |r| r.get(0)).unwrap();
        assert_eq!(git, 1, "a git point older than 7 days");
        // A shorter retention setting shortens it too: a frame never outlives its key.
        records::set_setting(&mut db, "retention_days", "1").unwrap();
        assert_eq!(days(&mut db), 1);
        expiry::run(&mut db).unwrap();
        assert_eq!(left(&mut db).iter().map(|(_, s, _)| *s).collect::<Vec<_>>(), [4]);
        records::set_setting(&mut db, "retention_days", "30").unwrap();
        assert_eq!(days(&mut db), 7, "a longer retention keeps frames 7 days still");
    }

    #[test]
    fn clear_this_tab_and_clear_all_take_the_timelines() {
        let dir = tempfile::tempdir().unwrap();
        let (mut db, _) = open(dir.path());
        session(&mut db, A, kaava_ipc::Program::Claude);
        session(&mut db, B, kaava_ipc::Program::Claude);
        for u in [A, B] {
            store(&mut db, u, Trigger::TurnEnd, &grid("a screen")).unwrap();
        }
        db.conn().execute("INSERT INTO timeline_git (session_uuid, seq, at, key_id, format, data) VALUES (?1, 1, ?2, 1, 1, x'00'), (?3, 1, ?2, 1, 1, x'00')", params![A, T, B]).unwrap();
        expiry::clear_session(&mut db, A).unwrap();
        assert_eq!(left(&mut db).iter().map(|(u, _, _)| u.as_str()).collect::<Vec<_>>(), [B], "Clear this tab took another tab's");
        let git: Vec<String> = db.conn().prepare("SELECT session_uuid FROM timeline_git").unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
        assert_eq!(git, [B]);
        expiry::clear_all(&mut db).unwrap();
        assert_eq!(count(&mut db), 0);
        assert_eq!(bytes(&mut db).unwrap(), 0);
        // And a removed session's go with it.
        store(&mut db, B, Trigger::TurnEnd, &grid("again")).unwrap();
        records::session_removed(&mut db, B).unwrap();
        assert_eq!(count(&mut db), 0);
    }
}
