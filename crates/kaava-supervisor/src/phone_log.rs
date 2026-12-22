//! What phones did (Kaava Remote; DESIGN.md section 9, "Record"): when, which phone, which tab, and
//! whether it typed, started or closed. Never what was typed. Lines typed close together in one tab
//! are one entry, counted. Kept in `phone_log` (migration 0029), the names sealed; the latest
//! [`MAX`], for [`KEEP_DAYS`] days, and gone with Clear all.
use std::collections::VecDeque;

use anyhow::Result;
use kaava_ipc::{RemoteAct, RemoteDid, SessionId};
use rusqlite::params;
use serde::{Deserialize, Serialize};

use crate::state::{Db, Sealed, seal::Kind};

/// The sealed body's format.
pub(crate) const FORMAT: u32 = 1;
/// How many entries are kept.
pub const MAX: usize = 300;
pub const KEEP_DAYS: i64 = 90;
/// Typing this soon after the last in the same tab, by the same phone, is the same entry (ms).
pub const TOGETHER: u64 = 5 * 60 * 1000;

/// The entries, oldest first.
#[derive(Default)]
pub struct Log {
    all: VecDeque<RemoteDid>,
}

impl Log {
    /// What an earlier run kept: its tabs' numbers mean nothing now.
    pub fn load(&mut self, kept: Vec<RemoteDid>) {
        self.all = kept.into_iter().map(|d| RemoteDid { session_id: None, ..d }).collect();
    }

    /// Phone `phone` did `act` in tab `tab` (session `id`) at `now` (Unix ms): the entry as it is now.
    pub fn add(&mut self, act: RemoteAct, phone: &str, tab: &str, id: SessionId, now: u64) -> RemoteDid {
        if act == RemoteAct::Typed {
            let near = self.all.iter_mut().rev().find(|d| d.session_id == Some(id) && d.phone == phone);
            if let Some(d) = near.filter(|d| d.act == act && now.saturating_sub(d.last) < TOGETHER) {
                (d.last, d.count) = (now, d.count.saturating_add(1));
                return d.clone();
            }
        }
        let next = self.all.iter().map(|d| d.id).max().unwrap_or(0) + 1;
        let did = RemoteDid { id: next, at: now, last: now, count: 1, act, phone: phone.into(), tab: tab.into(), session_id: Some(id) };
        self.all.push_back(did.clone());
        while self.all.len() > MAX {
            self.all.pop_front();
        }
        did
    }

    /// Every entry, the newest first.
    pub fn list(&self) -> Vec<RemoteDid> {
        self.all.iter().rev().cloned().collect()
    }

    pub fn clear(&mut self) {
        self.all.clear();
    }
}

#[derive(Serialize, Deserialize)]
struct Body {
    act: RemoteAct,
    phone: String,
    tab: String,
}

pub(crate) fn aad(id: i64) -> String {
    format!("phone_log|{id}")
}

pub fn save(db: &mut Db, d: &RemoteDid) -> Result<()> {
    let plain = serde_json::to_vec(&Body { act: d.act, phone: d.phone.clone(), tab: d.tab.clone() })?;
    let id = i64::try_from(d.id)?;
    let sealed = db.seal(Kind::PhoneLog, FORMAT, &aad(id), &plain)?.to_column();
    db.conn().execute(
        "INSERT INTO phone_log (id, at, last, count, body_sealed) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(id) DO UPDATE SET last = excluded.last, count = excluded.count",
        params![id, i64::try_from(d.at)?, i64::try_from(d.last)?, d.count, sealed],
    )?;
    db.conn().execute("DELETE FROM phone_log WHERE id <= ?1", [id - MAX as i64])?;
    Ok(())
}

pub fn clear(db: &mut Db) -> Result<()> {
    db.conn().execute("DELETE FROM phone_log", [])?;
    Ok(())
}

/// Every entry kept, oldest first; one that doesn't open (its key gone) is left out.
pub fn load(db: &mut Db) -> Result<Vec<RemoteDid>> {
    type Row = (i64, i64, i64, u32, Vec<u8>);
    let rows: Vec<Row> = {
        let mut stmt = db.conn().prepare("SELECT id, at, last, count, body_sealed FROM phone_log ORDER BY id")?;
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?.collect::<rusqlite::Result<_>>()?
    };
    Ok(rows
        .into_iter()
        .filter_map(|(id, at, last, count, col)| {
            let plain = db.open_sealed(&Sealed::from_column(&col).ok()?, Kind::PhoneLog, FORMAT, &aad(id)).ok()?;
            let id = u64::try_from(id).ok()?;
            let b: Body = serde_json::from_slice(&plain).ok()?;
            Some(RemoteDid { id, at: u64::try_from(at).ok()?, last: u64::try_from(last).ok()?, count, act: b.act, phone: b.phone, tab: b.tab, session_id: None })
        })
        .collect())
}

/// Entries last added to before `cutoff` (Unix ms) go (the daily pass). How many.
pub fn expire(db: &mut Db, cutoff: i64) -> Result<usize> {
    Ok(db.conn().execute("DELETE FROM phone_log WHERE last < ?1", [cutoff])?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use RemoteAct::{Closed, Started, Typed};

    fn db() -> (tempfile::TempDir, Db) {
        let dir = tempfile::tempdir().unwrap();
        let (db, _) = Db::open(dir.path(), crate::state::system_clock()).unwrap();
        (dir, db)
    }

    #[test]
    fn typing_together_is_one_entry_and_anything_between_starts_another() {
        let mut l = Log::default();
        l.add(Typed, "iPhone", "server", 1, 1_000);
        let d = l.add(Typed, "iPhone", "server", 1, 1_000 + TOGETHER - 1);
        assert_eq!((d.id, d.at, d.last, d.count), (1, 1_000, TOGETHER + 999, 2));
        assert_eq!(l.add(Typed, "iPhone", "server", 1, d.last + TOGETHER).id, 2, "five minutes later");
        assert_eq!(l.add(Typed, "iPhone", "logs", 2, d.last + TOGETHER).id, 3, "another tab");
        assert_eq!(l.add(Typed, "iPad", "server", 1, d.last + TOGETHER).id, 4, "another phone");
        // Back in the first tab, it goes on with that tab's entry.
        assert_eq!((l.add(Typed, "iPhone", "server", 1, d.last + TOGETHER + 5).id, l.list().len()), (2, 4));
        l.add(Closed, "iPhone", "server", 1, d.last + TOGETHER + 6);
        assert_eq!(l.add(Typed, "iPhone", "server", 1, d.last + TOGETHER + 7).id, 6);
        assert_eq!(l.list()[0].id, 6, "newest first");
    }

    #[test]
    fn it_comes_back_after_a_restart_sealed_and_without_the_old_tab_numbers() {
        let (dir, mut db) = db();
        let mut l = Log::default();
        for d in [l.add(Started, "Test iPhone", "secret-tab", 7, 100), l.add(Typed, "Test iPhone", "secret-tab", 7, 200), l.add(Typed, "Test iPhone", "secret-tab", 7, 300)] {
            save(&mut db, &d).unwrap();
        }
        let kept = load(&mut db).unwrap();
        assert_eq!(kept.iter().map(|d| (d.id, d.act, d.at, d.last, d.count, d.session_id)).collect::<Vec<_>>(), [(1, Started, 100, 100, 1, None), (2, Typed, 200, 300, 2, None)]);
        assert_eq!((kept[0].phone.as_str(), kept[0].tab.as_str()), ("Test iPhone", "secret-tab"));
        // A new run's tab 7 is another tab: its typing is a new entry, numbered on.
        let mut l = Log::default();
        l.load(kept);
        assert_eq!(l.add(Typed, "Test iPhone", "other", 7, 301).id, 3);
        assert_eq!(expire(&mut db, 300).unwrap(), 1, "the boundary is kept");
        drop(db);
        for f in [crate::state::db::FILE.to_string(), format!("{}-wal", crate::state::db::FILE)] {
            let raw = std::fs::read(dir.path().join(f)).unwrap_or_default();
            assert!(!raw.windows(10).any(|w| w == b"secret-tab"), "a tab's name in the clear");
        }
    }

    #[test]
    fn only_the_latest_are_kept() {
        let (_dir, mut db) = db();
        let mut l = Log::default();
        for i in 0..MAX as u64 + 2 {
            save(&mut db, &l.add(Started, "p", "t", 1, i)).unwrap();
        }
        assert_eq!((l.list().len(), l.list().last().unwrap().id), (MAX, 3));
        assert_eq!(load(&mut db).unwrap().iter().map(|d| d.id).min(), Some(3));
    }
}
