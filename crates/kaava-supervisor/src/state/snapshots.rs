//! Saved screens (Phase 1 plan, Task 7; the persistence research §3): the engine's snapshot, a VT
//! stream that rebuilds the session's whole terminal state, compressed with zstd at level 1,
//! sealed (AES-256-GCM, [`Kind::Snapshot`]) and kept as one row per session, replaced at each save.
//!
//! - **The record** keeps beside the blob what the stream does not carry or the restore needs
//!   first: the size, the kitty keyboard flags, whether the alternate screen was up, the width
//!   table's version, the stream offset it was taken at, and the supervisor's version.
//! - **One transaction** writes the snapshot and the session's `last_saved_offset` and
//!   `last_saved_at`, so a crash never leaves them disagreeing.
//! - **The cap** ([`policy::SNAPSHOT_CAP`]): past it, the snapshots of the ended sessions that saved
//!   longest ago are dropped first (their rows stay, for Resume); a live session's never.
//! - **A save is written only if it may be** at the moment it is written: the session's own saving
//!   is on and the restore mode keeps screens. A screen taken before "Don't save this tab's screen"
//!   or a mode change, and written after it, is dropped: the state thread's order decides.
//! - **The record is bound to its blob:** the size, offset, kitty flags, alternate screen and width
//!   table are part of the seal's associated data, so a changed column makes the screen damaged.

use anyhow::{Context, Result};
use rusqlite::{OptionalExtension, params};

use super::{Db, Kind, OpenError, Sealed, policy};

/// The record's format: the engine's snapshot VT, zstd level 1, AES-256-GCM.
pub const FORMAT: u32 = 1;
const ZSTD_LEVEL: i32 = 1;

/// A screen as the saver takes it, under the `sessions` lock. Its `Debug` leaves the stream out
/// (a session's screen).
#[derive(Clone, PartialEq, Eq)]
pub struct Snapshot {
    /// The VT stream (`Engine::snapshot`).
    pub stream: Vec<u8>,
    pub cols: u16,
    pub rows: u16,
    /// Delivered output bytes at the save.
    pub stream_offset: u64,
    pub kitty_flags: u8,
    pub alt_screen: bool,
    pub width_table: u32,
}

impl std::fmt::Debug for Snapshot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Snapshot")
            .field("stream", &format_args!("<{} bytes>", self.stream.len()))
            .field("cols", &self.cols)
            .field("rows", &self.rows)
            .field("stream_offset", &self.stream_offset)
            .field("kitty_flags", &self.kitty_flags)
            .field("alt_screen", &self.alt_screen)
            .field("width_table", &self.width_table)
            .finish()
    }
}

/// How a save went, for the bench and the counters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Saved {
    pub raw: usize,
    pub stored: usize,
    /// Snapshots the cap dropped.
    pub dropped: usize,
    /// Written: the session's saving was on and the restore mode keeps screens when it came to it.
    pub written: bool,
}

/// The session id a snapshot is sealed for: its UUID with the record's columns, so the seal's
/// associated data covers them (a changed size, offset, kitty flags, alternate screen or width
/// table makes the screen damaged, never a different one).
pub(crate) fn aad_id(uuid: &str, cols: u16, rows: u16, stream_offset: u64, kitty_flags: u8, alt_screen: bool, width_table: u32) -> String {
    format!("{uuid}|{cols}x{rows}|{stream_offset}|{kitty_flags}|{}|{width_table}", u8::from(alt_screen))
}

/// FNV-1a (64-bit) of a stored screen's bytes (`snapshots.data`): what the test-only commit log
/// names ([`log_commit`]), and what gate E5's kill test (tests/state_supervisor_kill.rs) compares
/// with the rows it finds.
pub fn record_hash(data: &[u8]) -> u64 {
    data.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3))
}

/// Whether the test-only commit log is on: `KAAVA_TEST=1` and `KAAVA_TEST_COMMITS=1`, read once.
fn commit_log_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| commit_log_wanted(std::env::var("KAAVA_TEST").ok().as_deref(), std::env::var("KAAVA_TEST_COMMITS").ok().as_deref()))
}

fn commit_log_wanted(test: Option<&str>, commits: Option<&str>) -> bool {
    test == Some("1") && commits == Some("1")
}

/// The line the test-only commit log writes for a screen about to be committed: the session's id
/// and the hash of the bytes stored, never the screen. Written just before the commit, so a row
/// found after a kill is always one the log named (a kill between the line and the commit leaves
/// the row before, which an earlier line named).
pub fn commit_line(uuid: &str, record: &[u8]) -> String {
    format!("test: committing screen {uuid} {:016x}", record_hash(record))
}

fn log_commit(uuid: &str, record: &[u8]) {
    if commit_log_on() {
        eprintln!("{}", commit_line(uuid, record));
    }
}

/// Whether session `uuid`'s screen may be written now: its own saving is on, and the restore mode
/// keeps screens.
fn may_save(db: &mut Db, uuid: &str) -> Result<bool> {
    let on: bool = db.conn().query_row("SELECT EXISTS (SELECT 1 FROM sessions WHERE uuid = ?1 AND save_screen = 1)", [uuid], |r| r.get(0))?;
    let mode: Option<String> = db.conn().query_row("SELECT value FROM settings WHERE key = 'restore_mode'", [], |r| r.get(0)).optional()?;
    let mode = mode.as_deref().and_then(super::records::restore_mode_of).unwrap_or(policy::DEFAULT_RESTORE_MODE);
    Ok(on && mode == kaava_ipc::RestoreMode::TabsAndScreens)
}

/// Saves `snap` as session `uuid`'s screen (replacing its last one), with its offset, in one
/// transaction; then holds the total to the cap. `now`: Unix ms.
pub fn store(db: &mut Db, uuid: &str, snap: &Snapshot) -> Result<Saved> {
    // Checked here, on the state thread, in the order the work was handed over (see the module
    // docs): nothing between this and the write below can change it.
    if !may_save(db, uuid)? {
        return Ok(Saved { raw: snap.stream.len(), stored: 0, dropped: 0, written: false });
    }
    let now = db.now_ms();
    // Live tabs' keys masked first (AP11): a shell that printed its environment saves no key.
    let stream = super::redact::global().scrub(&snap.stream);
    let compressed = zstd::bulk::compress(&stream, ZSTD_LEVEL).context("compress a screen")?;
    let id = aad_id(uuid, snap.cols, snap.rows, snap.stream_offset, snap.kitty_flags, snap.alt_screen, snap.width_table);
    let sealed = db.seal(Kind::Snapshot, FORMAT, &id, &compressed)?;
    let stored = sealed.record.len();
    let tx = db.conn().transaction()?;
    tx.execute(
        "INSERT INTO snapshots (session_uuid, key_id, format, engine, width_table, cols, rows, stream_offset, kitty_flags, alt_screen, raw_len, written_at, data)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
         ON CONFLICT(session_uuid) DO UPDATE SET key_id = excluded.key_id, format = excluded.format, engine = excluded.engine,
           width_table = excluded.width_table, cols = excluded.cols, rows = excluded.rows, stream_offset = excluded.stream_offset,
           kitty_flags = excluded.kitty_flags, alt_screen = excluded.alt_screen, raw_len = excluded.raw_len,
           written_at = excluded.written_at, data = excluded.data",
        params![
            uuid,
            sealed.key_id,
            FORMAT,
            env!("CARGO_PKG_VERSION"),
            snap.width_table,
            snap.cols,
            snap.rows,
            snap.stream_offset as i64,
            snap.kitty_flags,
            snap.alt_screen,
            snap.stream.len() as i64,
            now,
            sealed.record
        ],
    )
    .context("save a screen")?;
    tx.execute("UPDATE sessions SET last_saved_offset = ?2, last_saved_at = ?3 WHERE uuid = ?1", params![uuid, snap.stream_offset as i64, now])?;
    log_commit(uuid, &sealed.record);
    tx.commit()?;
    let dropped = hold_to_cap(db, policy::SNAPSHOT_CAP)?;
    Ok(Saved { raw: snap.stream.len(), stored, dropped, written: true })
}

/// Drops the snapshots of the ended sessions that saved longest ago until the total is at most
/// `cap` bytes. A live session's snapshot is never dropped. Returns how many were.
pub fn hold_to_cap(db: &mut Db, cap: u64) -> Result<usize> {
    let total: i64 = db.conn().query_row("SELECT coalesce(sum(length(data)), 0) FROM snapshots", [], |r| r.get(0))?;
    let mut over = total.saturating_sub(cap as i64);
    if over <= 0 {
        return Ok(0);
    }
    let oldest: Vec<(String, i64)> = {
        let mut stmt = db.conn().prepare(
            "SELECT s.session_uuid, length(s.data) FROM snapshots s JOIN sessions x ON x.uuid = s.session_uuid
             WHERE x.state <> 'live' ORDER BY coalesce(x.last_saved_at, x.ended_at, x.created_at), s.session_uuid",
        )?;
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?
    };
    let mut dropped = 0;
    let tx = db.conn().transaction()?;
    for (uuid, len) in oldest {
        if over <= 0 {
            break;
        }
        tx.execute("DELETE FROM snapshots WHERE session_uuid = ?1", [&uuid])?;
        over -= len;
        dropped += 1;
    }
    tx.commit()?;
    Ok(dropped)
}

/// Session `uuid`'s saved screen: `Ok(None)` if it has none, an [`OpenError`] if it will not open.
pub fn load(db: &mut Db, uuid: &str) -> Result<Option<Snapshot>, LoadError> {
    let row = db
        .conn()
        .query_row(
            "SELECT key_id, format, width_table, cols, rows, stream_offset, kitty_flags, alt_screen, data FROM snapshots WHERE session_uuid = ?1",
            [uuid],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, u32>(1)?,
                    r.get::<_, u32>(2)?,
                    r.get::<_, u16>(3)?,
                    r.get::<_, u16>(4)?,
                    r.get::<_, i64>(5)?,
                    r.get::<_, u8>(6)?,
                    r.get::<_, bool>(7)?,
                    r.get::<_, Vec<u8>>(8)?,
                ))
            },
        )
        .optional()
        .map_err(|e| LoadError::Db(e.to_string()))?;
    let Some((key_id, format, width_table, cols, rows, offset, kitty_flags, alt_screen, data)) = row else { return Ok(None) };
    let offset = offset.max(0) as u64;
    let id = aad_id(uuid, cols, rows, offset, kitty_flags, alt_screen, width_table);
    let compressed = db.open_sealed(&Sealed { key_id, record: data }, Kind::Snapshot, format, &id).map_err(LoadError::Open)?;
    let stream = zstd::bulk::decompress(&compressed, 64 << 20).map_err(|_| LoadError::Open(OpenError::Damaged))?;
    Ok(Some(Snapshot { stream, cols, rows, stream_offset: offset, kitty_flags, alt_screen, width_table }))
}

/// Why a saved screen did not load.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadError {
    Open(OpenError),
    Db(String),
}

#[cfg(test)]
mod tests {
    use std::sync::{
        Arc,
        atomic::{AtomicI64, Ordering},
    };

    use super::*;
    use crate::state::{Clock, records};

    const T: i64 = 1_764_072_000_000;
    const A: &str = "0b6f2c1e-8d1a-4c3e-9f00-1234567890ab";

    fn open(dir: &std::path::Path) -> (Db, Arc<AtomicI64>) {
        let at = Arc::new(AtomicI64::new(T));
        let read = Arc::clone(&at);
        let clock: Clock = Arc::new(move || read.load(Ordering::SeqCst));
        (Db::open(dir, clock).unwrap().0, at)
    }

    fn session(db: &mut Db, uuid: &str) {
        let s = records::NewSession { uuid: uuid.into(), run_id: "run".into(), program: kaava_ipc::Program::Shell, cwd: r"C:\x".into(), cols: 80, rows: 24, cmdline: "pwsh".into() };
        records::session_spawned(db, &s).unwrap();
    }

    /// A Claude-like screen: coloured, repetitive, as compressible as the real thing.
    fn screen(lines: usize) -> Vec<u8> {
        let mut v = Vec::new();
        for i in 0..lines {
            v.extend_from_slice(format!("\x1b[38;2;{};120;200m\u{23fa}\x1b[0m line {i} of the session reads src/main.ts\r\n", i % 256).as_bytes());
        }
        v
    }

    fn snap(stream: Vec<u8>) -> Snapshot {
        Snapshot { stream, cols: 120, rows: 30, stream_offset: 123_456, kitty_flags: 5, alt_screen: true, width_table: 1 }
    }

    /// The test-only commit log: on only with both variables exactly "1"; its line names the
    /// session and the stored bytes' FNV-1a hash, never the screen.
    #[test]
    fn the_commit_log_is_test_only_and_names_ids_and_hashes() {
        assert!(commit_log_wanted(Some("1"), Some("1")));
        for (t, c) in [(None, Some("1")), (Some("1"), None), (Some("0"), Some("1")), (Some("1"), Some("0")), (Some("true"), Some("1")), (None, None)] {
            assert!(!commit_log_wanted(t, c), "{t:?} {c:?}");
        }
        assert_eq!(record_hash(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(record_hash(b"a"), 0xaf63_dc4c_8601_ec8c, "FNV-1a 64");
        assert_eq!(commit_line(A, b"a"), format!("test: committing screen {A} af63dc4c8601ec8c"));
        assert!(!commit_line(A, b"secret screen").contains("secret"));
    }

    #[test]
    fn a_stored_screen_opens_to_exactly_what_was_saved_with_its_record() {
        let dir = tempfile::tempdir().unwrap();
        let (mut db, _) = open(dir.path());
        session(&mut db, A);
        let s = snap(screen(1000));
        let saved = store(&mut db, A, &s).unwrap();
        assert_eq!(load(&mut db, A).unwrap(), Some(s.clone()), "kitty flags, alt screen, width table and the stream round-trip");
        assert!(saved.stored < saved.raw / 3, "not compressed: {saved:?}");
        let (offset, at): (i64, i64) = db.conn().query_row("SELECT last_saved_offset, last_saved_at FROM sessions WHERE uuid = ?1", [A], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!((offset, at), (123_456, T), "the session's offset, written with its screen");
        let data: Vec<u8> = db.conn().query_row("SELECT data FROM snapshots", [], |r| r.get(0)).unwrap();
        assert!(!data.windows(10).any(|w| w == b"src/main.t"), "a screen is stored in the clear");
        // A second save replaces the first.
        let s2 = Snapshot { stream: b"later".to_vec(), kitty_flags: 0, alt_screen: false, stream_offset: 200_000, ..s };
        store(&mut db, A, &s2).unwrap();
        assert_eq!(load(&mut db, A).unwrap(), Some(s2));
        assert_eq!(db.conn().query_row("SELECT count(*) FROM snapshots", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
    }

    /// Review fix 4: whether a screen may be saved is decided when it is written, so a save taken
    /// before "Don't save this tab's screen" (or a mode without screens) and written after it is
    /// dropped. Each switch back on lets the next one through.
    #[test]
    fn a_save_written_after_saving_was_turned_off_is_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let (mut db, _) = open(dir.path());
        session(&mut db, A);
        records::set_save_screen(&mut db, A, false).unwrap();
        let saved = store(&mut db, A, &snap(screen(10))).unwrap();
        assert!(!saved.written);
        assert_eq!(load(&mut db, A).unwrap(), None, "written after the tab's saving was turned off");
        let last_saved: Option<i64> = db.conn().query_row("SELECT last_saved_at FROM sessions WHERE uuid = ?1", [A], |r| r.get(0)).unwrap();
        assert_eq!(last_saved, None, "a dropped save is not a save");
        records::set_save_screen(&mut db, A, true).unwrap();
        for (mode, kept) in [("tabs", false), ("nothing", false), ("tabs_and_screens", true)] {
            db.conn().execute("DELETE FROM snapshots", []).unwrap();
            records::set_setting(&mut db, "restore_mode", mode).unwrap();
            assert_eq!(store(&mut db, A, &snap(screen(10))).unwrap().written, kept, "{mode}");
            assert_eq!(load(&mut db, A).unwrap().is_some(), kept, "{mode}");
        }
        // An unknown session saves nothing either.
        assert!(!store(&mut db, "00000000-0000-4000-8000-00000000000f", &snap(screen(1))).unwrap().written);
    }

    /// The record's columns are bound to the blob: changing any of them makes the screen damaged.
    #[test]
    fn a_changed_record_column_makes_the_screen_damaged() {
        for (column, value) in [("cols", "81"), ("rows", "25"), ("stream_offset", "1"), ("kitty_flags", "0"), ("alt_screen", "0"), ("width_table", "2")] {
            let dir = tempfile::tempdir().unwrap();
            let (mut db, _) = open(dir.path());
            session(&mut db, A);
            store(&mut db, A, &snap(screen(10))).unwrap();
            db.conn().execute(&format!("UPDATE snapshots SET {column} = {value}"), []).unwrap();
            assert_eq!(load(&mut db, A), Err(LoadError::Open(OpenError::Damaged)), "{column} changed and the screen still opened");
        }
    }

    #[test]
    fn a_snapshots_debug_never_shows_the_screen() {
        let s = snap(b"a secret on the screen".to_vec());
        let shown = format!("{s:?}");
        assert!(!shown.contains("secret") && shown.contains("<22 bytes>"), "{shown}");
    }

    #[test]
    fn no_screen_is_none_and_a_damaged_one_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let (mut db, _) = open(dir.path());
        session(&mut db, A);
        assert_eq!(load(&mut db, A).unwrap(), None);
        store(&mut db, A, &snap(screen(10))).unwrap();
        db.conn().execute("UPDATE snapshots SET kitty_flags = 5, data = CAST(zeroblob(64) AS BLOB)", []).unwrap();
        assert_eq!(load(&mut db, A), Err(LoadError::Open(OpenError::Damaged)));
    }

    #[test]
    fn the_cap_drops_the_oldest_ended_sessions_screens_first_never_a_live_one() {
        let dir = tempfile::tempdir().unwrap();
        let (mut db, at) = open(dir.path());
        let ids = ["00000000-0000-4000-8000-000000000001", "00000000-0000-4000-8000-000000000002", "00000000-0000-4000-8000-000000000003", "00000000-0000-4000-8000-000000000004"];
        // Incompressible screens of about 10 KB each, saved a second apart.
        for (i, id) in ids.iter().enumerate() {
            session(&mut db, id);
            at.store(T + i as i64 * 1000, Ordering::SeqCst);
            let mut noise = vec![0u8; 10_000];
            crate::state::seal::random(&mut noise).unwrap();
            store(&mut db, id, &snap(noise)).unwrap();
        }
        // 1 is live (saved first), 2 and 3 ended, 4 ended last.
        for id in &ids[1..] {
            records::session_exited(&mut db, id, Some(0)).unwrap();
        }
        let len = |db: &mut Db| db.conn().query_row("SELECT coalesce(sum(length(data)), 0) FROM snapshots", [], |r| r.get::<_, i64>(0)).unwrap() as u64;
        let total = len(&mut db);
        // Room for three: the oldest ended one (2) goes; the live one (1), older still, stays.
        assert_eq!(hold_to_cap(&mut db, total - 1).unwrap(), 1);
        let left: Vec<String> = db.conn().prepare("SELECT session_uuid FROM snapshots ORDER BY session_uuid").unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
        assert_eq!(left, [ids[0], ids[2], ids[3]]);
        // At exactly the cap, nothing goes.
        let total = len(&mut db);
        assert_eq!(hold_to_cap(&mut db, total).unwrap(), 0);
        // Room for none: every ended one goes, the live one stays.
        assert_eq!(hold_to_cap(&mut db, 0).unwrap(), 2);
        let left: Vec<String> = db.conn().prepare("SELECT session_uuid FROM snapshots").unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
        assert_eq!(left, [ids[0]]);
        let rows: i64 = db.conn().query_row("SELECT count(*) FROM sessions", [], |r| r.get(0)).unwrap();
        assert_eq!(rows, 4, "the rows stay, for Resume");
    }
}
