//! Where playbooks and runs are kept (the controller plan, MC19; migration 0013):
//! - **saved playbooks** in `playbooks`, plain: the user's own templates, as settings and binder
//!   names are (PB6), so they outlive the day keys; Customize lists them and the user deletes any;
//! - **runs** in `runs`, the goal and step texts (the user's words) sealed as [`Kind::Run`], for
//!   their project and id; kept [`super::hub::RUN_KEEP_DAYS`] days (the daily pass deletes older
//!   ones), deleted by Clear all.

use anyhow::Result;
use kaava_ipc::playbooks::{MAX_SAVED_PLAYBOOKS, RunEndReason};
use rusqlite::{OptionalExtension, params};

use super::run::Run;
use crate::state::{Db, Sealed, seal::Kind};

/// The sealed body's format.
pub const RUN_FORMAT: u32 = 1;

/// What a run's body is sealed for: its id, so a body moved to another row opens as damaged.
fn aad(id: &str) -> String {
    format!("run|{id}")
}

fn reason_word(r: RunEndReason) -> &'static str {
    match r {
        RunEndReason::Done => "done",
        RunEndReason::Ended => "ended",
        RunEndReason::Cleared => "cleared",
        RunEndReason::Expired => "expired",
        RunEndReason::Unknown => "unknown",
    }
}

/// Keeps run `r` (ended with `ended`, when it has), sealed, at `now`.
pub fn save_run(db: &mut Db, r: &Run, ended: Option<RunEndReason>, now: u64) -> Result<()> {
    let plain = serde_json::to_vec(r)?;
    let sealed = db.seal(Kind::Run, RUN_FORMAT, &aad(&r.id), &plain)?.to_column();
    let now = i64::try_from(now)?;
    db.conn().execute(
        "INSERT INTO runs (id, n, project, started_at, updated_at, ended_at, state, body_sealed) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
         ON CONFLICT(id) DO UPDATE SET updated_at = excluded.updated_at, ended_at = excluded.ended_at, state = excluded.state, body_sealed = excluded.body_sealed",
        params![r.id, r.n, r.project, i64::try_from(r.started_at)?, now, ended.map(|_| now), ended.map_or("active", reason_word), sealed],
    )?;
    Ok(())
}

/// The active runs kept, started at or after `since` (Unix ms), opened; one that doesn't open (its
/// key gone) is left out.
pub fn load_runs(db: &mut Db, since: u64) -> Result<Vec<Run>> {
    let rows: Vec<(String, Vec<u8>)> = {
        let mut stmt = db.conn().prepare("SELECT id, body_sealed FROM runs WHERE ended_at IS NULL AND started_at >= ?1 ORDER BY started_at")?;
        stmt.query_map([i64::try_from(since)?], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?
    };
    Ok(rows
        .into_iter()
        .filter_map(|(id, col)| {
            let sealed = Sealed::from_column(&col).ok()?;
            let plain = db.open_sealed(&sealed, Kind::Run, RUN_FORMAT, &aad(&id)).ok()?;
            serde_json::from_slice::<Run>(&plain).ok().filter(|r| r.id == id)
        })
        .collect())
}

/// The highest run number kept (0: none).
pub fn max_n(db: &mut Db) -> Result<u32> {
    Ok(db.conn().query_row("SELECT coalesce(max(n), 0) FROM runs", [], |r| r.get::<_, i64>(0)).map(|n| u32::try_from(n).unwrap_or(0))?)
}

/// Runs last written before `cutoff` (Unix ms) go (the daily pass). How many.
pub fn expire(db: &mut Db, cutoff: i64) -> Result<usize> {
    Ok(db.conn().execute("DELETE FROM runs WHERE updated_at < ?1", [cutoff])?)
}

/// A saved playbook: its id, name, text and when it was last saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Saved {
    pub id: String,
    pub name: String,
    pub body: String,
    pub updated: u64,
}

/// Every saved playbook, by name.
pub fn playbooks(db: &mut Db) -> Result<Vec<Saved>> {
    let mut stmt = db.conn().prepare("SELECT id, name, body, updated FROM playbooks ORDER BY name COLLATE NOCASE, id")?;
    let rows = stmt.query_map([], |r| Ok(Saved { id: r.get(0)?, name: r.get(1)?, body: r.get(2)?, updated: u64::try_from(r.get::<_, i64>(3)?).unwrap_or(0) }))?.collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// Saved playbook `id`'s text.
pub fn playbook(db: &mut Db, id: &str) -> Result<Option<String>> {
    Ok(db.conn().query_row("SELECT body FROM playbooks WHERE id = ?1", [id], |r| r.get(0)).optional()?)
}

/// Saves playbook `id` (new, or over the one with that id), checked already. False: a new one past
/// [`MAX_SAVED_PLAYBOOKS`], not saved.
pub fn save_playbook(db: &mut Db, id: &str, name: &str, body: &str, now: u64) -> Result<bool> {
    let tx = db.conn().transaction()?;
    let exists: bool = tx.query_row("SELECT count(*) FROM playbooks WHERE id = ?1", [id], |r| r.get::<_, i64>(0))? > 0;
    let count: i64 = tx.query_row("SELECT count(*) FROM playbooks", [], |r| r.get(0))?;
    if !exists && count >= MAX_SAVED_PLAYBOOKS as i64 {
        return Ok(false);
    }
    let now = i64::try_from(now)?;
    tx.execute(
        "INSERT INTO playbooks (id, name, body, created, updated) VALUES (?1, ?2, ?3, ?4, ?4)
         ON CONFLICT(id) DO UPDATE SET name = excluded.name, body = excluded.body, updated = excluded.updated",
        params![id, name, body, now],
    )?;
    tx.commit()?;
    Ok(true)
}

/// Deletes saved playbook `id`.
pub fn delete_playbook(db: &mut Db, id: &str) -> Result<()> {
    db.conn().execute("DELETE FROM playbooks WHERE id = ?1", [id])?;
    Ok(())
}
