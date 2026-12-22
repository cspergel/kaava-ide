//! Expiry (P3, the persistence research §4.3), run at open and once a day on the state thread:
//!
//! 1. a session that ended more than `retention_days` ago, measured from its last save, loses its
//!    snapshot, its sealed title and command line, and its briefs. Its row, its tab and its link
//!    ids stay, so a tab whose screen expired still has Resume;
//! 2. every sealed value still under a key older than the retention period (a live session's, as
//!    a session lives on) is sealed again under today's key;
//! 3. keys older than the retention period plus [`policy::KEY_GRACE_DAYS`] are deleted, which
//!    makes every leftover copy of what they sealed unreadable (freed pages, old WAL frames, disk
//!    clusters, backups): crypto-shredding;
//! 4. then `wal_checkpoint(TRUNCATE)` and `incremental_vacuum` give the space back.
//!
//! Each boundary is exclusive: a session that ended exactly `retention_days` ago, or a key exactly
//! retention plus grace old, is kept until the next run.

use anyhow::Result;
use rusqlite::{OptionalExtension, params};

use super::{
    Db, policy,
    seal::{Kind, Sealed},
};

pub const DAY_MS: i64 = 24 * 3600 * 1000;

/// The format of a sealed column's plaintext (titles, command lines, briefs, labels): UTF-8.
pub const COLUMN_FORMAT: u32 = 1;

/// What a run removed and sealed again.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Expired {
    /// Sessions whose saved screen and sealed values were removed.
    pub sessions: usize,
    /// Sealed values moved to today's key.
    pub resealed: usize,
    /// Keys deleted.
    pub keys: usize,
}

/// The retention period in days: the `retention_days` setting if it is a whole number from 1 to
/// 365, else [`policy::RETENTION_DAYS`].
pub fn retention_days(db: &mut Db) -> u32 {
    let set: Option<String> = db.conn().query_row("SELECT value FROM settings WHERE key = 'retention_days'", [], |r| r.get(0)).optional().ok().flatten();
    set.and_then(|v| v.parse::<u32>().ok()).filter(|d| (1..=365).contains(d)).unwrap_or(policy::RETENTION_DAYS)
}

/// Runs expiry at the database clock's now (see the module docs).
pub fn run(db: &mut Db) -> Result<Expired> {
    if db.read_only() || db.keys().is_none() {
        return Ok(Expired::default());
    }
    let now = db.now_ms();
    let days = i64::from(retention_days(db));
    let ended_before = now - days * DAY_MS;
    let mut out = Expired::default();

    // 1. Ended sessions past the retention period.
    {
        let tx = db.conn().transaction()?;
        const EXPIRED: &str = "SELECT uuid FROM sessions WHERE state <> 'live' AND coalesce(last_saved_at, ended_at, created_at) < ?1";
        out.sessions = tx.query_row(
            &format!(
                "SELECT count(*) FROM sessions s WHERE s.uuid IN ({EXPIRED}) AND (s.title_sealed IS NOT NULL OR s.cmdline_sealed IS NOT NULL OR s.remote_link_sealed IS NOT NULL
                 OR EXISTS (SELECT 1 FROM snapshots WHERE session_uuid = s.uuid)
                 OR EXISTS (SELECT 1 FROM agent_links WHERE session_uuid = s.uuid AND brief_sealed IS NOT NULL))"
            ),
            [ended_before],
            |r| r.get::<_, i64>(0),
        )? as usize;
        tx.execute(&format!("DELETE FROM snapshots WHERE session_uuid IN ({EXPIRED})"), [ended_before])?;
        tx.execute(&format!("UPDATE agent_links SET brief_sealed = NULL, brief_at = NULL WHERE brief_sealed IS NOT NULL AND session_uuid IN ({EXPIRED})"), [ended_before])?;
        tx.execute(
            &format!("UPDATE sessions SET title_sealed = NULL, cmdline_sealed = NULL, remote_link_sealed = NULL WHERE (title_sealed IS NOT NULL OR cmdline_sealed IS NOT NULL OR remote_link_sealed IS NOT NULL) AND uuid IN ({EXPIRED})"),
            [ended_before],
        )?;
        tx.commit()?;
    }

    // 2. What is left under keys older than the retention period, sealed again under today's key.
    let old: Vec<i64> = {
        let mut stmt = db.conn().prepare("SELECT id FROM keys WHERE created_at < ?1")?;
        stmt.query_map([ended_before], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
    };
    if !old.is_empty() {
        out.resealed = reseal_under_today(db, &old)?;
    }

    // 3. Keys past retention and grace.
    let key_cutoff = now - (days + i64::from(policy::KEY_GRACE_DAYS)) * DAY_MS;
    let gone: Vec<i64> = {
        let mut stmt = db.conn().prepare("SELECT id FROM keys WHERE created_at < ?1")?;
        stmt.query_map([key_cutoff], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
    };
    if !gone.is_empty() {
        db.conn().execute("DELETE FROM keys WHERE created_at < ?1", [key_cutoff])?;
        if let Some(keys) = db.keys_mut() {
            keys.forget(&gone);
        }
        out.keys = gone.len();
    }

    // Timeline frames and git points, by their own time (they never outlive their keys: see
    // `timeline::store::days`). Not sealed again: each expires before its key goes.
    let frames = crate::timeline::store::expire(db)?;
    // The Build Map's plan versions, as the frames (the controller plan, M1.5).
    let frames = frames + {
        let cutoff = db.now_ms() - i64::from(crate::timeline::store::days(db)) * DAY_MS;
        db.conn().execute("DELETE FROM plan_versions WHERE seen_at < ?1", [cutoff])?
    };
    // The playbook runs (the controller plan, MC19): 7 days after each was last written.
    let frames = frames + crate::playbooks::store::expire(db, db.now_ms() - crate::playbooks::hub::RUN_KEEP_DAYS as i64 * DAY_MS)?;
    let frames = frames + crate::mission_store::expire(db, db.now_ms() - crate::mission_store::KEEP_DAYS * DAY_MS)?;
    let frames = frames + crate::phone_log::expire(db, db.now_ms() - crate::phone_log::KEEP_DAYS * DAY_MS)?;
    // Smart mode's routing ledger (the Chief of Staff plan, Part S): 90 days.
    let frames = frames + crate::cos::ledger::expire(db, db.now_ms())?;

    // 4. The space back, and no old frame left in the WAL.
    if out != Expired::default() || frames > 0 {
        truncate_wal(db)?;
        db.conn().execute_batch("PRAGMA incremental_vacuum;")?;
    }
    Ok(out)
}

/// `wal_checkpoint(TRUNCATE)`, which must finish: every frame copied into the file and the WAL cut
/// to nothing, so no old frame keeps what was just deleted. A reader holding the WAL (another
/// process with the file open) makes it stop short; that is an error, not a silent success.
pub fn truncate_wal(db: &mut Db) -> Result<()> {
    let (busy, log, done): (i64, i64, i64) = db.conn().query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    anyhow::ensure!(
        busy == 0 && log == done,
        "the WAL could not be truncated (another reader holds state.db): what was deleted may stay in it until the next checkpoint"
    );
    Ok(())
}

/// A sealed column's value, if it is under one of `old`.
fn under(bytes: &Option<Vec<u8>>, old: &[i64]) -> Option<Sealed> {
    bytes.as_deref().and_then(|b| Sealed::from_column(b).ok()).filter(|s| old.contains(&s.key_id))
}

/// A session's uuid with its sealed title, command line and Remote Control link.
type SealedRow = (String, Option<Vec<u8>>, Option<Vec<u8>>, Option<Vec<u8>>);

/// Seals again, under today's key, every sealed value under a key in `old` that still opens (one
/// that does not stays as it is, and goes with its key). Returns how many moved.
fn reseal_under_today(db: &mut Db, old: &[i64]) -> Result<usize> {
    let mut moved = 0;
    // Sessions' title, command line and Remote Control link.
    let rows: Vec<SealedRow> = {
        let mut stmt = db.conn().prepare("SELECT uuid, title_sealed, cmdline_sealed, remote_link_sealed FROM sessions WHERE title_sealed IS NOT NULL OR cmdline_sealed IS NOT NULL OR remote_link_sealed IS NOT NULL")?;
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<rusqlite::Result<_>>()?
    };
    for (uuid, title, cmdline, remote) in rows {
        for (col, value, kind) in [("title_sealed", title, Kind::Title), ("cmdline_sealed", cmdline, Kind::Cmdline), ("remote_link_sealed", remote, Kind::RemoteLink)] {
            if let Some(s) = under(&value, old)
                && let Ok(plain) = db.open_sealed(&s, kind, COLUMN_FORMAT, &uuid)
            {
                let again = db.seal(kind, COLUMN_FORMAT, &uuid, &plain)?.to_column();
                db.conn().execute(&format!("UPDATE sessions SET {col} = ?1 WHERE uuid = ?2"), params![again, uuid])?;
                moved += 1;
            }
        }
    }
    // Snapshots: the key id has a column of its own, and the record's columns are sealed with the
    // blob (`snapshots::aad_id`).
    let snaps: Vec<(String, i64, u32, Vec<u8>, String)> = {
        let mut stmt = db.conn().prepare(&format!(
            "SELECT session_uuid, key_id, format, data, cols, rows, stream_offset, kitty_flags, alt_screen, width_table FROM snapshots WHERE key_id IN ({})",
            ids(old)
        ))?;
        stmt.query_map([], |r| {
            let uuid: String = r.get(0)?;
            let id = super::snapshots::aad_id(&uuid, r.get(4)?, r.get(5)?, r.get::<_, i64>(6)?.max(0) as u64, r.get(7)?, r.get(8)?, r.get(9)?);
            Ok((uuid, r.get(1)?, r.get(2)?, r.get(3)?, id))
        })?
        .collect::<rusqlite::Result<_>>()?
    };
    for (uuid, key_id, format, data, id) in snaps {
        if let Ok(plain) = db.open_sealed(&Sealed { key_id, record: data }, Kind::Snapshot, format, &id) {
            let again = db.seal(Kind::Snapshot, format, &id, &plain)?;
            db.conn().execute("UPDATE snapshots SET key_id = ?1, data = ?2 WHERE session_uuid = ?3", params![again.key_id, again.record, uuid])?;
            moved += 1;
        }
    }
    // Briefs.
    let briefs: Vec<(String, i64, Option<Vec<u8>>)> = {
        let mut stmt = db.conn().prepare("SELECT session_uuid, seq, brief_sealed FROM agent_links WHERE brief_sealed IS NOT NULL")?;
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?
    };
    for (uuid, seq, brief) in briefs {
        if let Some(s) = under(&brief, old)
            && let Ok(plain) = db.open_sealed(&s, Kind::Brief, COLUMN_FORMAT, &uuid)
        {
            let again = db.seal(Kind::Brief, COLUMN_FORMAT, &uuid, &plain)?.to_column();
            db.conn().execute("UPDATE agent_links SET brief_sealed = ?1 WHERE session_uuid = ?2 AND seq = ?3", params![again, uuid, seq])?;
            moved += 1;
        }
    }
    // Missions and what phones did: kept 90 days, longer than a key may be.
    moved += reseal_bodies(db, old, "missions", Kind::Mission, crate::mission_store::FORMAT, |id| u32::try_from(id).map(crate::mission_store::aad).unwrap_or_default())?;
    moved += reseal_bodies(db, old, "phone_log", Kind::PhoneLog, crate::phone_log::FORMAT, crate::phone_log::aad)?;
    // Tab labels.
    let labels: Vec<(String, i64, String, Option<Vec<u8>>)> = {
        let mut stmt = db.conn().prepare("SELECT client, position, session_uuid, label_sealed FROM tabs WHERE label_sealed IS NOT NULL")?;
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<rusqlite::Result<_>>()?
    };
    for (client, position, uuid, label) in labels {
        if let Some(s) = under(&label, old)
            && let Ok(plain) = db.open_sealed(&s, Kind::Label, COLUMN_FORMAT, &uuid)
        {
            let again = db.seal(Kind::Label, COLUMN_FORMAT, &uuid, &plain)?.to_column();
            db.conn().execute("UPDATE tabs SET label_sealed = ?1 WHERE client = ?2 AND position = ?3", params![again, client, position])?;
            moved += 1;
        }
    }
    Ok(moved)
}

/// `table`'s `body_sealed` under a key in `old`, sealed again; `aad`: what each is sealed for, by its id.
fn reseal_bodies(db: &mut Db, old: &[i64], table: &str, kind: Kind, format: u32, aad: impl Fn(i64) -> String) -> Result<usize> {
    let rows: Vec<(i64, Option<Vec<u8>>)> = {
        let mut stmt = db.conn().prepare(&format!("SELECT id, body_sealed FROM {table}"))?;
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?
    };
    let mut moved = 0;
    for (id, body) in rows {
        if let Some(s) = under(&body, old)
            && let Ok(plain) = db.open_sealed(&s, kind, format, &aad(id))
        {
            let again = db.seal(kind, format, &aad(id), &plain)?.to_column();
            db.conn().execute(&format!("UPDATE {table} SET body_sealed = ?1 WHERE id = ?2"), params![again, id])?;
            moved += 1;
        }
    }
    Ok(moved)
}

/// Clear this tab's saved screen (P4): its snapshot and its timeline deleted (zeroed,
/// `secure_delete`), then the WAL truncated, so no old frame keeps them.
pub fn clear_session(db: &mut Db, uuid: &str) -> Result<()> {
    db.conn().execute("DELETE FROM snapshots WHERE session_uuid = ?1", [uuid])?;
    // Its Remote Control link (the phone companion plan, CP13) goes with its saved screen.
    db.conn().execute("UPDATE sessions SET remote_link_sealed = NULL WHERE uuid = ?1", [uuid])?;
    crate::timeline::store::clear_session(db, uuid)?;
    truncate_wal(db)
}

/// Clear saved screens, all of them (P4, the persistence research §4.4): every snapshot, timeline
/// frame and git point, sealed
/// title, command line and brief deleted; the user's tab labels sealed again under a new key; every
/// other key deleted (so any copy left anywhere is unreadable); then the WAL truncated and the
/// freed pages given back; and damaged files set aside at an open (`state.db.corrupt-*`), which
/// hold old screens too, deleted. A live tab is saved again at its next save. The keys in memory
/// change only once the transaction has committed: a failed Clear leaves everything as it was.
pub fn clear_all(db: &mut Db) -> Result<()> {
    // The labels, opened before their keys go.
    let labels: Vec<(String, i64, String, Vec<u8>)> = {
        let mut stmt = db.conn().prepare("SELECT client, position, session_uuid, label_sealed FROM tabs WHERE label_sealed IS NOT NULL")?;
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<rusqlite::Result<_>>()?
    };
    let labels: Vec<(String, i64, String, Option<Vec<u8>>)> = labels
        .into_iter()
        .map(|(c, p, u, b)| {
            let plain = Sealed::from_column(&b).ok().and_then(|s| db.open_sealed(&s, Kind::Label, COLUMN_FORMAT, &u).ok());
            (c, p, u, plain)
        })
        .collect();
    let keys: Vec<i64> = {
        let mut stmt = db.conn().prepare("SELECT id FROM keys")?;
        stmt.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
    };
    let now = db.now_ms();
    let day = super::keys::local_day(now);
    db.conn().execute_batch("BEGIN IMMEDIATE;")?;
    let cleared = (|| -> Result<Option<(i64, super::seal::KeyBytes)>> {
        let c = db.conn();
        c.execute("DELETE FROM snapshots", [])?;
        c.execute("DELETE FROM timeline_frames", [])?;
        c.execute("DELETE FROM timeline_git", [])?;
        // The quota forecaster's usage counts (its plan, §4: Clear all clears these too).
        crate::usage::buckets::clear(c)?;
        c.execute("DELETE FROM plan_versions", [])?;
        // The playbook runs (MC19); saved playbooks are the user's templates and stay.
        c.execute("DELETE FROM runs", [])?;
        // Missions' titles and counts (Step 2: Clear all deletes them).
        c.execute("DELETE FROM missions", [])?;
        // What phones did (Kaava Remote).
        c.execute("DELETE FROM phone_log", [])?;
        // Smart mode's routing ledger (Part S, §S.5: Clear all deletes it).
        crate::cos::ledger::clear(c)?;
        // ACP sessions' ids and folders (the ACP plan, §2.6: Clear all deletes them).
        c.execute("DELETE FROM acp_sessions", [])?;
        // The inbox's staged files and the captures (the change-request plan, §3.6, §3.7): their
        // rows here, their files once this commits.
        c.execute("DELETE FROM inbox", [])?;
        c.execute("DELETE FROM captures", [])?;
        c.execute("UPDATE sessions SET title_sealed = NULL, cmdline_sealed = NULL, remote_link_sealed = NULL", [])?;
        c.execute("UPDATE agent_links SET brief_sealed = NULL, brief_at = NULL", [])?;
        c.execute("DELETE FROM keys", [])?;
        // A new key for today, whatever is sealed next; the labels under it. Stored in this
        // transaction, and taken into memory only after it commits.
        let (conn, keys) = db.conn_and_keys();
        let Some(keys) = keys else { return Ok(None) };
        let (id, key) = keys.make(conn, &day, now)?;
        for (client, position, uuid, plain) in &labels {
            let again = match plain {
                Some(p) => Some(super::seal::seal(&key, id, Kind::Label, COLUMN_FORMAT, uuid, p)?.to_column()),
                None => None, // would not open: it goes
            };
            conn.execute("UPDATE tabs SET label_sealed = ?1 WHERE client = ?2 AND position = ?3", params![again, client, position])?;
        }
        Ok(Some((id, key)))
    })();
    let made = match cleared.and_then(|made| db.conn().execute_batch("COMMIT;").map(|()| made).map_err(Into::into)) {
        Ok(made) => made,
        Err(e) => {
            let _ = db.conn().execute_batch("ROLLBACK;");
            return Err(e);
        }
    };
    if let Some(k) = db.keys_mut() {
        k.forget(&keys);
        if let Some((id, key)) = made {
            k.adopt(id, key, &day);
        }
    }
    remove_set_aside_files(db);
    if let Some(data) = db.path().parent() {
        for which in [crate::mockups::INBOX_DIR, crate::mockups::CAPTURES_DIR] {
            let _ = std::fs::remove_dir_all(data.join(which));
        }
    }
    truncate_wal(db)?;
    db.conn().execute_batch("PRAGMA incremental_vacuum;")?;
    Ok(())
}

/// Deletes every damaged file set aside beside the database (`state.db.corrupt-*`, with its `-wal`
/// and `-shm`): they hold what was saved before, under keys Clear all has just deleted, and the
/// user asked for it all to go. Only files of exactly that name pattern, nothing recursive.
fn remove_set_aside_files(db: &Db) {
    let Some(dir) = db.path().parent() else { return };
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let prefix = format!("{}.corrupt-", super::db::FILE);
    for e in entries.flatten() {
        let name = e.file_name();
        let Some(name) = name.to_str() else { continue };
        let Some(rest) = name.strip_prefix(&prefix) else { continue };
        let stamp = rest.strip_suffix("-wal").or_else(|| rest.strip_suffix("-shm")).unwrap_or(rest);
        if stamp.parse::<i64>().is_ok() && e.file_type().is_ok_and(|t| t.is_file()) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

fn ids(v: &[i64]) -> String {
    v.iter().map(i64::to_string).collect::<Vec<_>>().join(",")
}

#[cfg(test)]
mod tests {
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicI64, AtomicUsize, Ordering},
    };

    use super::*;
    use crate::state::{
        Clock,
        seal::{DPAPI_FLAGS, Dpapi, ENTROPY, OpenError, Wrap},
    };

    const T: i64 = 1_764_072_000_000;

    /// A clock the test moves.
    struct Time(Arc<AtomicI64>);
    impl Time {
        fn new() -> (Self, Clock) {
            let at = Arc::new(AtomicI64::new(T));
            let read = Arc::clone(&at);
            (Time(at), Arc::new(move || read.load(Ordering::SeqCst)))
        }
        fn set(&self, ms: i64) {
            self.0.store(ms, Ordering::SeqCst);
        }
    }

    /// DPAPI, counted, with the flags and entropy of every call recorded.
    #[derive(Default)]
    struct Counted {
        protects: AtomicUsize,
        unprotects: AtomicUsize,
        seen: Mutex<Vec<(u32, Vec<u8>)>>,
    }
    impl Wrap for Counted {
        fn protect(&self, plain: &[u8], entropy: &[u8], flags: u32) -> Result<Vec<u8>, u32> {
            self.protects.fetch_add(1, Ordering::SeqCst);
            self.seen.lock().unwrap().push((flags, entropy.to_vec()));
            Dpapi.protect(plain, entropy, flags)
        }
        fn unprotect(&self, wrapped: &[u8], entropy: &[u8], flags: u32) -> Result<Vec<u8>, u32> {
            self.unprotects.fetch_add(1, Ordering::SeqCst);
            self.seen.lock().unwrap().push((flags, entropy.to_vec()));
            Dpapi.unprotect(wrapped, entropy, flags)
        }
    }

    fn open(dir: &std::path::Path, clock: &Clock, wrap: &Arc<Counted>) -> Db {
        Db::open_with(dir, Arc::clone(clock), Arc::clone(wrap) as Arc<dyn Wrap>).unwrap().0
    }

    /// A session row, `state` at `saved` (its last save), with a sealed title, command line,
    /// snapshot and brief sealed now (by the db's clock), all holding `secret`.
    fn session(db: &mut Db, uuid: &str, state: &str, created: i64, saved: i64, secret: &str) {
        let title = db.seal(Kind::Title, COLUMN_FORMAT, uuid, format!("title {secret}").as_bytes()).unwrap().to_column();
        let cmdline = db.seal(Kind::Cmdline, COLUMN_FORMAT, uuid, format!("cmd {secret}").as_bytes()).unwrap().to_column();
        let snap = db.seal(Kind::Snapshot, 1, &snap_id(uuid), format!("screen {secret}").as_bytes()).unwrap();
        let brief = db.seal(Kind::Brief, COLUMN_FORMAT, uuid, format!("brief {secret}").as_bytes()).unwrap().to_column();
        let ended = (state != "live").then_some(saved);
        db.conn()
            .execute(
                "INSERT INTO sessions (uuid, run_id, program, cols, rows, state, title_sealed, cmdline_sealed, created_at, ended_at, last_saved_at)
                 VALUES (?1, 'run', 'shell', 80, 24, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![uuid, state, title, cmdline, created, ended, saved],
            )
            .unwrap();
        db.conn()
            .execute(
                "INSERT INTO snapshots (session_uuid, key_id, format, engine, width_table, cols, rows, stream_offset, kitty_flags, alt_screen, raw_len, written_at, data)
                 VALUES (?1, ?2, 1, '0.0.1', 1, 80, 24, 0, 0, 0, 0, ?3, ?4)",
                params![uuid, snap.key_id, saved, snap.record],
            )
            .unwrap();
        db.conn()
            .execute(
                "INSERT INTO agent_links (session_uuid, seq, adapter, conversation_id, source, detected_at, brief_sealed, brief_at) VALUES (?1, 1, 'claude-code', 'c', 'pidfile', ?2, ?3, ?2)",
                params![uuid, saved, brief],
            )
            .unwrap();
    }

    /// The id a test snapshot (80x24, offset 0, no kitty flags, main screen, width table 1) is
    /// sealed for (`snapshots::aad_id`).
    fn snap_id(uuid: &str) -> String {
        crate::state::snapshots::aad_id(uuid, 80, 24, 0, 0, false, 1)
    }

    /// What is left of a session: its title, command line, screen and brief, opened.
    fn left(db: &mut Db, uuid: &str) -> [Option<Result<String, OpenError>>; 4] {
        let (title, cmdline): (Option<Vec<u8>>, Option<Vec<u8>>) =
            db.conn().query_row("SELECT title_sealed, cmdline_sealed FROM sessions WHERE uuid = ?1", [uuid], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        let snap: Option<(i64, Vec<u8>)> = db.conn().query_row("SELECT key_id, data FROM snapshots WHERE session_uuid = ?1", [uuid], |r| Ok((r.get(0)?, r.get(1)?))).optional().unwrap();
        let brief: Option<Vec<u8>> = db.conn().query_row("SELECT brief_sealed FROM agent_links WHERE session_uuid = ?1", [uuid], |r| r.get(0)).unwrap();
        let text = |r: Result<Vec<u8>, OpenError>| r.map(|b| String::from_utf8(b).unwrap());
        let col = |db: &Db, v: Option<Vec<u8>>, kind| v.map(|b| text(Sealed::from_column(&b).and_then(|s| db.open_sealed(&s, kind, COLUMN_FORMAT, uuid))));
        [
            col(db, title, Kind::Title),
            col(db, cmdline, Kind::Cmdline),
            snap.map(|(key_id, record)| text(db.open_sealed(&Sealed { key_id, record }, Kind::Snapshot, 1, &snap_id(uuid)))),
            col(db, brief, Kind::Brief),
        ]
    }

    fn all_open(secret: &str) -> [Option<Result<String, OpenError>>; 4] {
        [Some(Ok(format!("title {secret}"))), Some(Ok(format!("cmd {secret}"))), Some(Ok(format!("screen {secret}"))), Some(Ok(format!("brief {secret}")))]
    }

    fn key_count(db: &mut Db) -> i64 {
        db.conn().query_row("SELECT count(*) FROM keys", [], |r| r.get(0)).unwrap()
    }

    const A: &str = "0b6f2c1e-8d1a-4c3e-9f00-1234567890ab";
    const B: &str = "f47ac10b-58cc-4372-a567-0e02b2c3d479";
    const C: &str = "6a2f41a3-c54c-4fdc-a5d0-8f2b1e5c7d90";

    #[test]
    fn one_dpapi_wrap_a_day_and_one_unwrap_per_key_at_open_never_a_prompt() {
        let dir = tempfile::tempdir().unwrap();
        let (time, clock) = Time::new();
        let wrap = Arc::new(Counted::default());
        let mut db = open(dir.path(), &clock, &wrap);
        for i in 0..100 {
            let s = db.seal(Kind::Title, COLUMN_FORMAT, A, format!("t{i}").as_bytes()).unwrap();
            assert_eq!(db.open_sealed(&s, Kind::Title, COLUMN_FORMAT, A).unwrap(), format!("t{i}").as_bytes());
        }
        assert_eq!(wrap.protects.load(Ordering::SeqCst), 1, "100 seals in a day");
        time.set(T + DAY_MS);
        db.seal(Kind::Title, COLUMN_FORMAT, A, b"next day").unwrap();
        assert_eq!(wrap.protects.load(Ordering::SeqCst), 2, "a new day, a new key");
        assert_eq!(key_count(&mut db), 2);
        drop(db);
        let wrap2 = Arc::new(Counted::default());
        let _db = open(dir.path(), &clock, &wrap2);
        assert_eq!((wrap2.protects.load(Ordering::SeqCst), wrap2.unprotects.load(Ordering::SeqCst)), (0, 2), "each key unwrapped once at open");
        for seen in [&wrap, &wrap2] {
            for (flags, entropy) in seen.seen.lock().unwrap().iter() {
                assert_eq!(*flags, DPAPI_FLAGS);
                assert_ne!(flags & windows_sys::Win32::Security::Cryptography::CRYPTPROTECT_UI_FORBIDDEN, 0, "DPAPI could prompt");
                assert_eq!(entropy.as_slice(), ENTROPY);
            }
        }
    }

    #[test]
    fn a_key_that_will_not_unwrap_reads_as_unreadable_and_today_gets_a_new_one() {
        let dir = tempfile::tempdir().unwrap();
        let (_time, clock) = Time::new();
        let wrap = Arc::new(Counted::default());
        let mut db = open(dir.path(), &clock, &wrap);
        let old = db.seal(Kind::Title, COLUMN_FORMAT, A, b"before").unwrap();
        // A byte of the wrapped key flipped, as a key from another sign-in reads.
        let mut wrapped: Vec<u8> = db.conn().query_row("SELECT wrapped FROM keys", [], |r| r.get(0)).unwrap();
        let mid = wrapped.len() / 2;
        wrapped[mid] ^= 0x01;
        db.conn().execute("UPDATE keys SET wrapped = ?1", [&wrapped]).unwrap();
        drop(db);
        assert!(Dpapi.unprotect(&wrapped, ENTROPY, DPAPI_FLAGS).is_err(), "the test's damage did not damage the key");
        let mut db = open(dir.path(), &clock, &wrap);
        assert_eq!(db.keys().unwrap().failed().len(), 1);
        assert_eq!(db.keys().unwrap().failed()[0].0, old.key_id);
        assert_eq!(db.open_sealed(&old, Kind::Title, COLUMN_FORMAT, A), Err(OpenError::Unreadable));
        let new = db.seal(Kind::Title, COLUMN_FORMAT, A, b"after").unwrap();
        assert_ne!(new.key_id, old.key_id, "sealed under the key that would not unwrap");
        assert_eq!(db.open_sealed(&new, Kind::Title, COLUMN_FORMAT, A).unwrap(), b"after");
        assert_eq!(key_count(&mut db), 2, "the old key is kept until its expiry");
    }

    #[test]
    fn expiry_takes_what_ended_past_retention_and_keeps_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let (time, clock) = Time::new();
        let wrap = Arc::new(Counted::default());
        let mut db = open(dir.path(), &clock, &wrap);
        // A: ended (last saved) 8 days ago, under that day's key.
        let a_saved = T - 8 * DAY_MS - 3_600_000;
        time.set(a_saved);
        session(&mut db, A, "exited", a_saved - DAY_MS, a_saved, "alpha");
        let a_key: i64 = db.conn().query_row("SELECT key_id FROM snapshots WHERE session_uuid = ?1", [A], |r| r.get(0)).unwrap();
        // B: started 10 days ago, last saved 6 days ago: kept (expiry counts from the last save).
        let b_saved = T - 6 * DAY_MS;
        time.set(b_saved);
        session(&mut db, B, "lost", T - 10 * DAY_MS, b_saved, "bravo");
        // C: ended exactly 7 days ago, on the boundary: kept.
        time.set(T - 7 * DAY_MS);
        session(&mut db, C, "exited", T - 7 * DAY_MS, T - 7 * DAY_MS, "charlie");
        time.set(T);
        let out = run(&mut db).unwrap();
        assert_eq!(left(&mut db, A), [None, None, None, None], "A's sealed values outlived its retention");
        assert_eq!(left(&mut db, B), all_open("bravo"));
        assert_eq!(left(&mut db, C), all_open("charlie"));
        let a_rows: (i64, i64) = db.conn().query_row("SELECT (SELECT count(*) FROM sessions WHERE uuid = ?1), (SELECT count(*) FROM agent_links WHERE session_uuid = ?1)", [A], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!(a_rows, (1, 1), "the session row and its link stay, for Resume");
        let a_key_left: i64 = db.conn().query_row("SELECT count(*) FROM keys WHERE id = ?1", [a_key], |r| r.get(0)).unwrap();
        assert_eq!(a_key_left, 0, "A's key outlived retention and grace");
        assert_eq!(out, Expired { sessions: 1, resealed: 0, keys: 1 });
        assert_eq!(run(&mut db).unwrap(), Expired::default(), "a second run finds nothing");
    }

    #[test]
    fn a_key_is_deleted_only_past_retention_and_grace() {
        let dir = tempfile::tempdir().unwrap();
        let (time, clock) = Time::new();
        let wrap = Arc::new(Counted::default());
        let mut db = open(dir.path(), &clock, &wrap);
        let grace = i64::from(policy::RETENTION_DAYS + policy::KEY_GRACE_DAYS) * DAY_MS;
        for created in [T - grace, T - grace - 1] {
            db.conn().execute("INSERT INTO keys (day, wrapped, created_at) VALUES ('x', x'00', ?1)", [created]).unwrap();
        }
        time.set(T);
        let out = run(&mut db).unwrap();
        let kept: Vec<i64> = db.conn().prepare("SELECT created_at FROM keys").unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
        assert_eq!(kept, [T - grace], "exactly retention + grace old is kept; a millisecond more is not");
        assert_eq!(out.keys, 1);
    }

    #[test]
    fn a_live_session_older_than_retention_is_sealed_again_and_still_opens() {
        let dir = tempfile::tempdir().unwrap();
        let (time, clock) = Time::new();
        let wrap = Arc::new(Counted::default());
        let mut db = open(dir.path(), &clock, &wrap);
        time.set(T - 9 * DAY_MS);
        session(&mut db, A, "live", T - 9 * DAY_MS, T - 9 * DAY_MS, "alive");
        db.conn().execute("INSERT INTO tabs (client, position, session_uuid) VALUES ('desktop', 0, ?1)", [A]).unwrap();
        let label = db.seal(Kind::Label, COLUMN_FORMAT, A, b"my tab").unwrap().to_column();
        db.conn().execute("UPDATE tabs SET label_sealed = ?1", [label]).unwrap();
        time.set(T);
        let out = run(&mut db).unwrap();
        assert_eq!(out, Expired { sessions: 0, resealed: 5, keys: 1 });
        assert_eq!(left(&mut db, A), all_open("alive"), "a live session's sealed values must outlive their first key");
        let today: i64 = db.conn().query_row("SELECT id FROM keys", [], |r| r.get(0)).unwrap();
        let snap_key: i64 = db.conn().query_row("SELECT key_id FROM snapshots", [], |r| r.get(0)).unwrap();
        assert_eq!(snap_key, today);
        let label: Vec<u8> = db.conn().query_row("SELECT label_sealed FROM tabs", [], |r| r.get(0)).unwrap();
        let s = Sealed::from_column(&label).unwrap();
        assert_eq!((s.key_id, db.open_sealed(&s, Kind::Label, COLUMN_FORMAT, A).unwrap()), (today, b"my tab".to_vec()));
    }

    /// Found 2026-12-21: missions are kept 90 days and a key about 8, so a mission left alone for a week
    /// was unreadable, and gone, at the next start. They (and what phones did) are sealed again.
    #[test]
    fn what_is_kept_longer_than_a_key_is_sealed_again_and_still_opens() {
        let dir = tempfile::tempdir().unwrap();
        let (time, clock) = Time::new();
        let wrap = Arc::new(Counted::default());
        let then = T - 60 * DAY_MS;
        time.set(then);
        let mut db = open(dir.path(), &clock, &wrap);
        let mission = crate::missions::Mission::restored(4, "Fix the login".into(), crate::missions::TitleFrom::User, then as u64, then as u64, 3, 2, None);
        crate::mission_store::save(&mut db, &mission).unwrap();
        let did = crate::phone_log::Log::default().add(kaava_ipc::RemoteAct::Typed, "iPhone", "server", 1, then as u64);
        crate::phone_log::save(&mut db, &did).unwrap();
        // The daily pass, as it runs: each day from then to now.
        for day in 1..=60 {
            time.set(then + day * DAY_MS);
            run(&mut db).unwrap();
        }
        assert_eq!(crate::mission_store::load(&mut db).unwrap(), [mission]);
        assert_eq!(crate::phone_log::load(&mut db).unwrap(), [kaava_ipc::RemoteDid { session_id: None, ..did }]);
        // Past their own 90 days they go.
        time.set(T + 31 * DAY_MS);
        run(&mut db).unwrap();
        assert!(crate::mission_store::load(&mut db).unwrap().is_empty() && crate::phone_log::load(&mut db).unwrap().is_empty());
    }

    /// Review fix 5: a Clear all that fails part way changes nothing, the keys in memory included:
    /// what was sealed still opens, and what is sealed next is under a key the file has.
    #[test]
    fn a_clear_all_that_fails_leaves_every_key_as_it_was() {
        let dir = tempfile::tempdir().unwrap();
        let (_time, clock) = Time::new();
        let wrap = Arc::new(Counted::default());
        let mut db = open(dir.path(), &clock, &wrap);
        session(&mut db, A, "live", T, T, "kept");
        db.conn().execute("INSERT INTO tabs (client, position, session_uuid) VALUES ('desktop', 0, ?1)", [A]).unwrap();
        let label = db.seal(Kind::Label, COLUMN_FORMAT, A, b"my tab").unwrap().to_column();
        db.conn().execute("UPDATE tabs SET label_sealed = ?1", [label]).unwrap();
        // The labels' update fails, after the keys were deleted in the transaction.
        db.conn().execute_batch("CREATE TEMP TRIGGER no_labels BEFORE UPDATE OF label_sealed ON tabs BEGIN SELECT RAISE(ABORT, 'refused'); END;").unwrap();
        assert!(clear_all(&mut db).is_err());
        assert_eq!(left(&mut db, A), all_open("kept"), "a failed Clear lost what it was clearing");
        db.conn().execute_batch("DROP TRIGGER no_labels;").unwrap();
        let next = db.seal(Kind::Title, COLUMN_FORMAT, A, b"after").unwrap();
        let stored: i64 = db.conn().query_row("SELECT count(*) FROM keys WHERE id = ?1", [next.key_id], |r| r.get(0)).unwrap();
        assert_eq!(stored, 1, "sealed under a key the file does not have");
        drop(db);
        let db = open(dir.path(), &clock, &wrap);
        assert_eq!(db.open_sealed(&next, Kind::Title, COLUMN_FORMAT, A).unwrap(), b"after");
    }

    /// Review fix 6: Clear all also deletes the damaged files set aside at an open (they hold old
    /// screens), and nothing else.
    #[test]
    fn clear_all_deletes_the_set_aside_files_too() {
        let dir = tempfile::tempdir().unwrap();
        let (_time, clock) = Time::new();
        let wrap = Arc::new(Counted::default());
        let mut db = open(dir.path(), &clock, &wrap);
        let names = ["state.db.corrupt-123", "state.db.corrupt-123-wal", "state.db.corrupt-123-shm", "state.db.corrupt-x", "notes.txt"];
        for n in names {
            std::fs::write(dir.path().join(n), b"an old screen").unwrap();
        }
        clear_all(&mut db).unwrap();
        let left: Vec<bool> = names.iter().map(|n| dir.path().join(n).exists()).collect();
        assert_eq!(left, [false, false, false, true, true]);
    }

    /// Review fix 10: a checkpoint another reader stops short is an error, not a silent success.
    #[test]
    fn a_clear_the_wal_cannot_be_truncated_for_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let (_time, clock) = Time::new();
        let wrap = Arc::new(Counted::default());
        let mut db = open(dir.path(), &clock, &wrap);
        session(&mut db, A, "exited", T, T, "held");
        // Another connection reads, and holds its snapshot of the WAL.
        let reader = rusqlite::Connection::open(dir.path().join("state.db")).unwrap();
        reader.busy_timeout(std::time::Duration::from_millis(100)).unwrap();
        reader.execute_batch("BEGIN;").unwrap();
        let _: i64 = reader.query_row("SELECT count(*) FROM snapshots", [], |r| r.get(0)).unwrap();
        db.conn().busy_timeout(std::time::Duration::from_millis(200)).unwrap();
        let err = clear_session(&mut db, A).expect_err("the WAL was held, and Clear said it was done");
        let err = format!("{err:#}");
        assert!(["could not be truncated", "busy", "locked"].iter().any(|w| err.contains(w)), "{err}");
        reader.execute_batch("COMMIT;").unwrap();
        drop(reader);
        clear_session(&mut db, A).unwrap();
    }

    #[test]
    fn the_retention_setting_is_read_and_a_bad_one_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let (_time, clock) = Time::new();
        let wrap = Arc::new(Counted::default());
        let mut db = open(dir.path(), &clock, &wrap);
        assert_eq!(retention_days(&mut db), 7);
        for (v, want) in [("1", 1), ("30", 30), ("365", 365), ("0", 7), ("366", 7), ("-1", 7), ("seven", 7), ("", 7)] {
            db.conn().execute("INSERT OR REPLACE INTO settings (key, value) VALUES ('retention_days', ?1)", [v]).unwrap();
            assert_eq!(retention_days(&mut db), want, "{v:?}");
        }
    }
}
