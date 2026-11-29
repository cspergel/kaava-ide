//! The change requests' and mockups' rows in `state.db` (migration 0024;
//! docs/plans/2026-11-29-change-requests-and-mockups.md, §3.2, §3.6, §3.7, §2.8): frozen spec
//! revisions' first hashes, the inbox's staged files, capture origins and captures, and the look
//! history. Plain rows: project keys, paths, hashes, fixed words and numbers only (no change, note
//! or file text).

use anyhow::{Context, Result};
use rusqlite::params;

use kaava_ipc::cos::LookVerdict;

use super::Db;
pub use crate::cos::look::Row;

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

/// One staged file's row (§3.6): no file name, no content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InboxRow {
    pub id: String,
    pub project: String,
    /// The staged file, in Kaava's data folder.
    pub path: String,
    pub sha256: String,
    pub bytes: u64,
    pub kind: String,
    pub at: i64,
    /// `staged` or `copied`.
    pub state: String,
    pub copied_to: Option<String>,
}

const INBOX_COLS: &str = "id, project, path, sha256, bytes, kind, at, state, copied_to";

fn inbox_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<InboxRow> {
    Ok(InboxRow { id: r.get(0)?, project: r.get(1)?, path: r.get(2)?, sha256: r.get(3)?, bytes: u64::try_from(r.get::<_, i64>(4)?).unwrap_or(0), kind: r.get(5)?, at: r.get(6)?, state: r.get(7)?, copied_to: r.get(8)? })
}

pub fn inbox_insert(db: &mut Db, r: &InboxRow) -> Result<()> {
    db.conn()
        .execute(
            &format!("INSERT INTO inbox ({INBOX_COLS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)"),
            params![r.id, r.project, r.path, r.sha256, r.bytes as i64, r.kind, r.at, r.state, r.copied_to],
        )
        .context("stage a file")?;
    Ok(())
}

/// Project `project`'s rows, oldest first.
pub fn inbox_rows(db: &mut Db, project: &str) -> Result<Vec<InboxRow>> {
    let mut stmt = db.conn().prepare(&format!("SELECT {INBOX_COLS} FROM inbox WHERE project = ?1 ORDER BY at, id"))?;
    let rows = stmt.query_map([project], inbox_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn inbox_get(db: &mut Db, id: &str) -> Result<Option<InboxRow>> {
    use rusqlite::OptionalExtension;
    Ok(db.conn().query_row(&format!("SELECT {INBOX_COLS} FROM inbox WHERE id = ?1"), [id], inbox_row).optional()?)
}

/// The lead's copy was seen at `to` (relative to the project): the row says so.
pub fn inbox_copied(db: &mut Db, id: &str, to: &str) -> Result<()> {
    db.conn().execute("UPDATE inbox SET state = 'copied', copied_to = ?2 WHERE id = ?1", params![id, to])?;
    Ok(())
}

pub fn inbox_delete(db: &mut Db, id: &str) -> Result<()> {
    db.conn().execute("DELETE FROM inbox WHERE id = ?1", [id])?;
    Ok(())
}

/// The rows staged before `before` (Unix ms): what expiry deletes.
pub fn inbox_older(db: &mut Db, before: i64) -> Result<Vec<InboxRow>> {
    let mut stmt = db.conn().prepare(&format!("SELECT {INBOX_COLS} FROM inbox WHERE at < ?1"))?;
    let rows = stmt.query_map([before], inbox_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// The user's "Allow for this project" for Capture of `origin`.
pub fn allow_origin(db: &mut Db, project: &str, origin: &str) -> Result<()> {
    db.conn().execute("INSERT OR IGNORE INTO capture_origins (project, origin) VALUES (?1, ?2)", params![project, origin])?;
    Ok(())
}

/// Project `project`'s allowed origins.
pub fn origins(db: &mut Db, project: &str) -> Result<Vec<String>> {
    let mut stmt = db.conn().prepare("SELECT origin FROM capture_origins WHERE project = ?1 ORDER BY origin")?;
    let rows = stmt.query_map([project], |r| r.get(0))?.collect::<rusqlite::Result<Vec<String>>>()?;
    Ok(rows)
}

/// One capture's row (§3.7): its sealed file's path and size, when, its pixel size and screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureRow {
    pub id: String,
    pub project: String,
    pub path: String,
    pub at: i64,
    pub w: u32,
    pub h: u32,
    pub bytes: u64,
    pub screen: Option<String>,
}

const CAPTURE_COLS: &str = "id, project, path, at, w, h, bytes, screen";

fn capture_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<CaptureRow> {
    Ok(CaptureRow { id: r.get(0)?, project: r.get(1)?, path: r.get(2)?, at: r.get(3)?, w: r.get(4)?, h: r.get(5)?, bytes: u64::try_from(r.get::<_, i64>(6)?).unwrap_or(0), screen: r.get(7)? })
}

pub fn capture_insert(db: &mut Db, c: &CaptureRow) -> Result<()> {
    db.conn().execute(&format!("INSERT INTO captures ({CAPTURE_COLS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)"), params![c.id, c.project, c.path, c.at, c.w, c.h, c.bytes as i64, c.screen]).context("keep a capture")?;
    Ok(())
}

pub fn capture_get(db: &mut Db, id: &str) -> Result<Option<CaptureRow>> {
    use rusqlite::OptionalExtension;
    Ok(db.conn().query_row(&format!("SELECT {CAPTURE_COLS} FROM captures WHERE id = ?1"), [id], capture_row).optional()?)
}

/// Project `project`'s captures, oldest first.
pub fn captures(db: &mut Db, project: &str) -> Result<Vec<CaptureRow>> {
    let mut stmt = db.conn().prepare(&format!("SELECT {CAPTURE_COLS} FROM captures WHERE project = ?1 ORDER BY at, id"))?;
    let rows = stmt.query_map([project], capture_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn capture_delete(db: &mut Db, id: &str) -> Result<()> {
    db.conn().execute("DELETE FROM captures WHERE id = ?1", [id])?;
    Ok(())
}

/// The captures made before `before` (Unix ms).
pub fn captures_older(db: &mut Db, before: i64) -> Result<Vec<CaptureRow>> {
    let mut stmt = db.conn().prepare(&format!("SELECT {CAPTURE_COLS} FROM captures WHERE at < ?1"))?;
    let rows = stmt.query_map([before], capture_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// The word `look_history` keeps for a verdict.
fn verdict_word(v: LookVerdict) -> String {
    serde_json::to_value(v).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_else(|| "unknown".into())
}

/// Project `project`'s look history rows, oldest first (at most 20 a screen are shown; 4096 read).
pub fn look_rows(db: &mut Db, project: &str) -> Result<Vec<Row>> {
    let mut stmt = db.conn().prepare(
        "SELECT goal, screen, mockup, at, rev, verdict, notes, look_total, look_n, usability_total, usability_n FROM look_history WHERE project = ?1 ORDER BY at, rowid LIMIT 4096",
    )?;
    let n = |v: Option<i64>| v.and_then(|v| u32::try_from(v).ok());
    let rows = stmt.query_map([project], |r| {
        Ok(Row {
            goal: r.get(0)?,
            screen: r.get(1)?,
            mockup: r.get(2)?,
            at: u64::try_from(r.get::<_, i64>(3)?).unwrap_or(0),
            rev: n(r.get(4)?),
            verdict: serde_json::from_value(serde_json::Value::String(r.get(5)?)).unwrap_or(LookVerdict::Unknown),
            notes: n(r.get(6)?).unwrap_or(0),
            look: n(r.get(7)?).zip(n(r.get(8)?)),
            usability: n(r.get(9)?).zip(n(r.get(10)?)),
        })
    })?;
    Ok(rows.filter_map(Result::ok).collect())
}

/// Records look history rows (a row already there for its goal, screen and time stays).
pub fn note_look(db: &mut Db, project: &str, rows: &[Row]) -> Result<()> {
    let tx = db.conn().transaction()?;
    for r in rows {
        tx.execute(
            "INSERT OR IGNORE INTO look_history (project, goal, screen, mockup, at, rev, verdict, notes, look_total, look_n, usability_total, usability_n) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![project, r.goal, r.screen, r.mockup, r.at as i64, r.rev, verdict_word(r.verdict), r.notes, r.look.map(|x| x.0), r.look.map(|x| x.1), r.usability.map(|x| x.0), r.usability.map(|x| x.1)],
        )
        .context("note a look history row")?;
    }
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// §2.8: the look history's rows come back as written (counts and words only), a repeat of a
    /// goal's screen at the same time is no second row, and a project sees only its own.
    #[test]
    fn look_rows_are_kept_as_counts() {
        let (_d, mut db) = db();
        let row = |screen: &str, at: u64| Row { goal: "g".into(), screen: screen.into(), mockup: Some("mockups/a.png".into()), at, rev: Some(2), verdict: LookVerdict::Close, notes: 2, look: Some((20, 5)), usability: None };
        note_look(&mut db, "C:\\a", &[row("themes", 5), row("settings", 5)]).unwrap();
        note_look(&mut db, "C:\\a", &[Row { notes: 9, ..row("themes", 5) }]).unwrap();
        let got = look_rows(&mut db, "C:\\a").unwrap();
        assert_eq!(got, [row("themes", 5), row("settings", 5)]);
        assert!(look_rows(&mut db, "C:\\b").unwrap().is_empty());
    }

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
