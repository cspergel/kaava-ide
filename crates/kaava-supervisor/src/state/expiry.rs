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
                "SELECT count(*) FROM sessions s WHERE s.uuid IN ({EXPIRED}) AND (s.title_sealed IS NOT NULL OR s.cmdline_sealed IS NOT NULL
                 OR EXISTS (SELECT 1 FROM snapshots WHERE session_uuid = s.uuid)
                 OR EXISTS (SELECT 1 FROM agent_links WHERE session_uuid = s.uuid AND brief_sealed IS NOT NULL))"
            ),
            [ended_before],
            |r| r.get::<_, i64>(0),
        )? as usize;
        tx.execute(&format!("DELETE FROM snapshots WHERE session_uuid IN ({EXPIRED})"), [ended_before])?;
        tx.execute(&format!("UPDATE agent_links SET brief_sealed = NULL, brief_at = NULL WHERE brief_sealed IS NOT NULL AND session_uuid IN ({EXPIRED})"), [ended_before])?;
        tx.execute(
            &format!("UPDATE sessions SET title_sealed = NULL, cmdline_sealed = NULL WHERE (title_sealed IS NOT NULL OR cmdline_sealed IS NOT NULL) AND uuid IN ({EXPIRED})"),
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

    // 4. The space back, and no old frame left in the WAL.
    if out != Expired::default() {
        db.conn().query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
        db.conn().execute_batch("PRAGMA incremental_vacuum;")?;
    }
    Ok(out)
}

/// A sealed column's value, if it is under one of `old`.
fn under(bytes: &Option<Vec<u8>>, old: &[i64]) -> Option<Sealed> {
    bytes.as_deref().and_then(|b| Sealed::from_column(b).ok()).filter(|s| old.contains(&s.key_id))
}

/// A session's uuid with its sealed title and command line.
type SealedRow = (String, Option<Vec<u8>>, Option<Vec<u8>>);

/// Seals again, under today's key, every sealed value under a key in `old` that still opens (one
/// that does not stays as it is, and goes with its key). Returns how many moved.
fn reseal_under_today(db: &mut Db, old: &[i64]) -> Result<usize> {
    let mut moved = 0;
    // Sessions' title and command line.
    let rows: Vec<SealedRow> = {
        let mut stmt = db.conn().prepare("SELECT uuid, title_sealed, cmdline_sealed FROM sessions WHERE title_sealed IS NOT NULL OR cmdline_sealed IS NOT NULL")?;
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?
    };
    for (uuid, title, cmdline) in rows {
        for (col, value, kind) in [("title_sealed", title, Kind::Title), ("cmdline_sealed", cmdline, Kind::Cmdline)] {
            if let Some(s) = under(&value, old)
                && let Ok(plain) = db.open_sealed(&s, kind, COLUMN_FORMAT, &uuid)
            {
                let again = db.seal(kind, COLUMN_FORMAT, &uuid, &plain)?.to_column();
                db.conn().execute(&format!("UPDATE sessions SET {col} = ?1 WHERE uuid = ?2"), params![again, uuid])?;
                moved += 1;
            }
        }
    }
    // Snapshots: the key id has a column of its own.
    let snaps: Vec<(String, i64, u32, Vec<u8>)> = {
        let mut stmt = db.conn().prepare(&format!("SELECT session_uuid, key_id, format, data FROM snapshots WHERE key_id IN ({})", ids(old)))?;
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<rusqlite::Result<_>>()?
    };
    for (uuid, key_id, format, data) in snaps {
        if let Ok(plain) = db.open_sealed(&Sealed { key_id, record: data }, Kind::Snapshot, format, &uuid) {
            let again = db.seal(Kind::Snapshot, format, &uuid, &plain)?;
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

/// Clear this tab's saved screen (P4): its snapshot deleted (zeroed, `secure_delete`), then the
/// WAL truncated, so no old frame keeps it.
pub fn clear_session(db: &mut Db, uuid: &str) -> Result<()> {
    db.conn().execute("DELETE FROM snapshots WHERE session_uuid = ?1", [uuid])?;
    db.conn().query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
    Ok(())
}

/// Clear saved screens, all of them (P4, the persistence research §4.4): every snapshot, sealed
/// title, command line and brief deleted; the user's tab labels sealed again under a new key; every
/// other key deleted (so any copy left anywhere is unreadable); then the WAL truncated and the
/// freed pages given back. A live tab is saved again at its next save.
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
    db.conn().execute_batch("BEGIN IMMEDIATE;")?;
    let cleared = (|| -> Result<()> {
        let c = db.conn();
        c.execute("DELETE FROM snapshots", [])?;
        c.execute("UPDATE sessions SET title_sealed = NULL, cmdline_sealed = NULL", [])?;
        c.execute("UPDATE agent_links SET brief_sealed = NULL, brief_at = NULL", [])?;
        c.execute("DELETE FROM keys", [])?;
        if let Some(k) = db.keys_mut() {
            k.forget(&keys);
        }
        // A new key for today, whatever is sealed next; the labels under it.
        let now = db.now_ms();
        let day = super::keys::local_day(now);
        let (conn, keys) = db.conn_and_keys();
        if let Some(keys) = keys {
            keys.today(conn, &day, now)?;
        }
        for (client, position, uuid, plain) in &labels {
            let again = match plain {
                Some(p) => Some(db.seal(Kind::Label, COLUMN_FORMAT, uuid, p)?.to_column()),
                None => None, // would not open: it goes
            };
            db.conn().execute("UPDATE tabs SET label_sealed = ?1 WHERE client = ?2 AND position = ?3", params![again, client, position])?;
        }
        Ok(())
    })();
    match cleared {
        Ok(()) => db.conn().execute_batch("COMMIT;")?,
        Err(e) => {
            let _ = db.conn().execute_batch("ROLLBACK;");
            return Err(e);
        }
    }
    db.conn().query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
    db.conn().execute_batch("PRAGMA incremental_vacuum;")?;
    Ok(())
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
        let snap = db.seal(Kind::Snapshot, 1, uuid, format!("screen {secret}").as_bytes()).unwrap();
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
            snap.map(|(key_id, record)| text(db.open_sealed(&Sealed { key_id, record }, Kind::Snapshot, 1, uuid))),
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
