//! The change requests' and mockups' rows in `state.db` (migration 0024;
//! docs/plans/2026-11-29-change-requests-and-mockups.md, §3.2, §3.6, §3.7, §2.8): frozen spec
//! revisions' first hashes, the inbox's staged files, capture origins and captures, and the look
//! history. Plain rows: project keys, paths, hashes, fixed words and numbers only (no change, note
//! or file text).

use anyhow::{Context, Result};
use rusqlite::params;

use super::Db;

/// Kaava's first hash of each frozen spec revision of project `project`: `(goal, rev, sha256)`.
pub fn spec_revs(db: &mut Db, project: &str) -> Result<Vec<(String, u32, String)>> {
    let mut stmt = db.conn().prepare("SELECT goal, rev, sha256 FROM spec_revs WHERE project = ?1 ORDER BY goal, rev LIMIT 4096")?;
    let rows = stmt.query_map([project], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?)))?;
    Ok(rows.filter_map(Result::ok).filter_map(|(g, r, h)| Some((g, u32::try_from(r).ok()?, h))).collect())
}

/// Records frozen revisions first seen (a hash already recorded stays: the first one is the fact).
pub fn note_spec_revs(db: &mut Db, project: &str, rows: &[(String, u32, String)]) -> Result<()> {
    let at = db.now_ms();
    let tx = db.conn().transaction()?;
    for (g, r, h) in rows {
        tx.execute("INSERT OR IGNORE INTO spec_revs (project, goal, rev, sha256, seen_at) VALUES (?1, ?2, ?3, ?4, ?5)", params![project, g, r, h, at]).context("note a frozen spec revision")?;
    }
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> (tempfile::TempDir, Db) {
        let dir = tempfile::tempdir().unwrap();
        let (db, _) = Db::open(dir.path(), std::sync::Arc::new(|| 1_795_700_000_000)).unwrap();
        (dir, db)
    }

    /// §3.2: the first hash of a frozen revision is the fact; a later one never replaces it (that
    /// is how an edit after freezing is seen), per project.
    #[test]
    fn the_first_hash_of_a_frozen_revision_stays() {
        let (_d, mut db) = db();
        note_spec_revs(&mut db, "C:\\a", &[("g".into(), 1, "aa".into()), ("g".into(), 2, "bb".into())]).unwrap();
        note_spec_revs(&mut db, "C:\\a", &[("g".into(), 1, "cc".into())]).unwrap();
        assert_eq!(spec_revs(&mut db, "C:\\a").unwrap(), [("g".to_owned(), 1, "aa".to_owned()), ("g".to_owned(), 2, "bb".to_owned())]);
        assert!(spec_revs(&mut db, "C:\\b").unwrap().is_empty());
    }
}
