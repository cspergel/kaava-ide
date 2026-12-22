//! Where missions are kept (kaava-native's docs/PLAN-next-stretch.md, Step 2; migration 0028):
//! the book's missions in `missions`, times and counts plain, title and branch sealed as
//! [`Kind::Mission`] for the mission's id. No prompt text is ever kept. The rows mirror the book:
//! written on each change, deleted when a mission is merged away or trimmed (the latest
//! `missions::MISSIONS_MAX`); gone after [`KEEP_DAYS`] idle (the daily pass) and by Clear all.
use anyhow::Result;
use rusqlite::params;
use serde::{Deserialize, Serialize};

use crate::{
    missions::{Mission, MissionId, TitleFrom},
    state::{Db, Sealed, seal::Kind},
};

/// The sealed body's format.
pub const FORMAT: u32 = 1;

/// Days a mission is kept after its last activity.
pub const KEEP_DAYS: i64 = 90;

#[derive(Serialize, Deserialize)]
struct Body {
    title: String,
    branch: Option<String>,
    /// Its Claude conversations (a body kept before 2026-12-21 has none).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    convs: Vec<String>,
}

/// What a body is sealed for: its id, so a body moved to another row opens as damaged.
pub(crate) fn aad(id: MissionId) -> String {
    format!("mission|{id}")
}

/// Keeps mission `m`, sealed.
pub fn save(db: &mut Db, m: &Mission) -> Result<()> {
    let plain = serde_json::to_vec(&Body { title: m.title.clone(), branch: m.branch().map(str::to_string), convs: m.convs().to_vec() })?;
    let sealed = db.seal(Kind::Mission, FORMAT, &aad(m.id), &plain)?.to_column();
    db.conn().execute(
        "INSERT INTO missions (id, title_from, started_at, last_at, turns, agents, body_sealed) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT(id) DO UPDATE SET title_from = excluded.title_from, last_at = excluded.last_at, turns = excluded.turns, agents = excluded.agents, body_sealed = excluded.body_sealed",
        params![m.id, m.title_from.word(), i64::try_from(m.started_at)?, i64::try_from(m.last_at)?, m.turns, m.agents, sealed],
    )?;
    Ok(())
}

pub fn delete(db: &mut Db, id: MissionId) -> Result<()> {
    db.conn().execute("DELETE FROM missions WHERE id = ?1", [id])?;
    Ok(())
}

/// Every mission kept, opened; one that doesn't open (its key gone) is left out.
pub fn load(db: &mut Db) -> Result<Vec<Mission>> {
    type Row = (MissionId, String, i64, i64, u32, u32, Vec<u8>);
    let rows: Vec<Row> = {
        let mut stmt = db.conn().prepare("SELECT id, title_from, started_at, last_at, turns, agents, body_sealed FROM missions ORDER BY id")?;
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)))?.collect::<rusqlite::Result<_>>()?
    };
    Ok(rows
        .into_iter()
        .filter_map(|(id, from, started, last, turns, agents, col)| {
            let sealed = Sealed::from_column(&col).ok()?;
            let plain = db.open_sealed(&sealed, Kind::Mission, FORMAT, &aad(id)).ok()?;
            let b: Body = serde_json::from_slice(&plain).ok()?;
            Some(Mission::restored(id, b.title, TitleFrom::from_word(&from)?, u64::try_from(started).ok()?, u64::try_from(last).ok()?, turns, agents, b.branch).with_convs(b.convs))
        })
        .collect())
}

/// Missions last active before `cutoff` (Unix ms) go (the daily pass). How many.
pub fn expire(db: &mut Db, cutoff: i64) -> Result<usize> {
    Ok(db.conn().execute("DELETE FROM missions WHERE last_at < ?1", [cutoff])?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Db;

    fn db() -> (tempfile::TempDir, Db) {
        let dir = tempfile::tempdir().unwrap();
        let (db, _) = Db::open(dir.path(), crate::state::system_clock()).unwrap();
        (dir, db)
    }

    fn m(id: MissionId, title: &str, last: u64) -> Mission {
        Mission::restored(id, title.into(), TitleFrom::Model, 1_000, last, 3, 2, Some("fix-login".into()))
    }

    /// A mission kept comes back as it was, with no leads; saved again it is replaced, not
    /// doubled; its title is not in the file in the clear.
    #[test]
    fn a_mission_comes_back_as_kept_and_its_title_is_sealed() {
        let (dir, mut db) = db();
        save(&mut db, &m(4, "Fix the login redirect", 5_000)).unwrap();
        let mut again = m(4, "Fix the login redirect loop", 6_000);
        again.title_from = TitleFrom::User;
        save(&mut db, &again).unwrap();
        save(&mut db, &m(9, "Ship 0.3", 7_000)).unwrap();
        let back = load(&mut db).unwrap();
        assert_eq!(back.len(), 2);
        assert_eq!(back[0], again);
        assert!(back[0].leads.is_empty());
        assert_eq!(back[0].branch(), Some("fix-login"));
        // Its conversations are kept too (sealed).
        save(&mut db, &again.clone().with_convs(vec!["conv-secret-1".into()])).unwrap();
        assert_eq!(load(&mut db).unwrap()[0].convs(), ["conv-secret-1"]);
        drop(db);
        let raw = std::fs::read(dir.path().join(crate::state::db::FILE)).unwrap();
        let wal = std::fs::read(dir.path().join(format!("{}-wal", crate::state::db::FILE))).unwrap_or_default();
        for bytes in [&raw, &wal] {
            assert!(!bytes.windows(10).any(|w| w == b"login redi"), "a title in the clear");
        }
    }

    /// A merged-away mission is deleted; the daily pass takes the ones idle before the cutoff (the
    /// boundary kept); a row moved to another id does not open.
    #[test]
    fn delete_and_expiry_take_only_theirs_and_a_moved_body_does_not_open() {
        let (_dir, mut db) = db();
        for (id, last) in [(1, 100), (2, 200), (3, 300)] {
            save(&mut db, &m(id, "x", last)).unwrap();
        }
        delete(&mut db, 2).unwrap();
        assert_eq!(expire(&mut db, 300).unwrap(), 1);
        assert_eq!(load(&mut db).unwrap().iter().map(|m| m.id).collect::<Vec<_>>(), [3]);
        db.conn().execute("UPDATE missions SET id = 8 WHERE id = 3", []).unwrap();
        assert!(load(&mut db).unwrap().is_empty());
    }
}
