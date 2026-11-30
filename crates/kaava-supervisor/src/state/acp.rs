//! `acp_sessions` (migration 0026; the ACP plan, §2.6): an ACP session's ids, folder and profile,
//! for a Resume by id after a relaunch. Nothing of the conversation is kept.

use anyhow::Result;
use kaava_ipc::acp::{AcpEnded, AcpResumeHow};
use rusqlite::{OptionalExtension, params};

use super::db::Db;

/// The most ended sessions listed.
pub const LISTED: usize = 50;

fn how_text(h: Option<AcpResumeHow>) -> Option<&'static str> {
    match h {
        Some(AcpResumeHow::Load) => Some("load"),
        Some(AcpResumeHow::Resume) => Some("resume"),
        _ => None,
    }
}

fn how_of(s: Option<String>) -> Option<AcpResumeHow> {
    match s.as_deref() {
        Some("load") => Some(AcpResumeHow::Load),
        Some("resume") => Some(AcpResumeHow::Resume),
        _ => None,
    }
}

/// A new row, for a session whose conversation just opened: its id.
#[allow(clippy::too_many_arguments)]
pub fn insert(db: &mut Db, agent: &str, label: &str, conv: &str, cwd: &str, profile: Option<&str>, resume: Option<AcpResumeHow>, started: i64) -> Result<i64> {
    let c = db.conn();
    c.execute("INSERT INTO acp_sessions (agent, label, conv_id, cwd, profile_id, resume, started) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)", params![agent, label, conv, cwd, profile, how_text(resume), started])?;
    Ok(c.last_insert_rowid())
}

/// Row `row` resumed: its conversation (the same, or the one the agent named) and how, not ended.
pub fn reopened(db: &mut Db, row: i64, conv: &str, resume: Option<AcpResumeHow>) -> Result<()> {
    db.conn().execute("UPDATE acp_sessions SET conv_id = ?2, resume = ?3, ended = NULL WHERE id = ?1", params![row, conv, how_text(resume)])?;
    Ok(())
}

pub fn ended(db: &mut Db, row: i64, at: i64) -> Result<()> {
    db.conn().execute("UPDATE acp_sessions SET ended = ?2 WHERE id = ?1", params![row, at])?;
    Ok(())
}

fn row_of(r: &rusqlite::Row<'_>) -> rusqlite::Result<AcpEnded> {
    Ok(AcpEnded {
        row: r.get(0)?,
        agent: r.get(1)?,
        label: r.get(2)?,
        conv_id: r.get(3)?,
        cwd: r.get(4)?,
        profile: r.get(5)?,
        resume: how_of(r.get(6)?),
        started: r.get::<_, i64>(7)?.max(0) as u64,
        ended: r.get::<_, Option<i64>>(8)?.map(|e| e.max(0) as u64),
    })
}

const COLUMNS: &str = "id, agent, label, conv_id, cwd, profile_id, resume, started, ended";

/// The newest rows, at most [`LISTED`].
pub fn list(db: &mut Db) -> Result<Vec<AcpEnded>> {
    let mut stmt = db.conn().prepare(&format!("SELECT {COLUMNS} FROM acp_sessions ORDER BY started DESC, id DESC LIMIT ?1"))?;
    let rows = stmt.query_map([LISTED as i64], row_of)?.collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

pub fn get(db: &mut Db, row: i64) -> Result<Option<AcpEnded>> {
    Ok(db.conn().query_row(&format!("SELECT {COLUMNS} FROM acp_sessions WHERE id = ?1"), [row], row_of).optional()?)
}
