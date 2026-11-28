//! The record of each approved write of a team's subagent files, in `state.db` (migration 0018;
//! "Decided 2026-11-28 (the user): per-individual-subagent models and effort"): which files each
//! write changed, the hash of each one's bytes after it (how Kaava knows a file there is its own),
//! and each one's bytes before it (what Undo puts back); and (migration 0019) the settings write
//! its Approve made for the lead's `effortLevel`, which the same Undo puts back. Plain rows.

use std::collections::HashMap;

use anyhow::{Context, Result};
use kaava_ipc::agent_files::AgentFilesWrite;
use rusqlite::{OptionalExtension, params};

use super::Db;
use crate::agents::claude::agent_files::Entry;

/// Records an approved write of project `project`'s files: each one's name, bytes before and hash
/// after. `undoes`: the write it undid. `setting`: the `claude_setting_writes` row the same Approve
/// wrote (the lead's `effortLevel`, migration 0019). Its record.
pub fn record(db: &mut Db, project: &str, entries: &[Entry], undoes: Option<i64>, setting: Option<i64>) -> Result<AgentFilesWrite> {
    let at = db.now_ms();
    let tx = db.conn().unchecked_transaction()?;
    tx.execute("INSERT INTO agent_file_writes (project, at, undoes, setting_write) VALUES (?1, ?2, ?3, ?4)", params![project, at, undoes, setting]).context("record an agent files write")?;
    let id = tx.last_insert_rowid();
    for e in entries {
        tx.execute("INSERT INTO agent_file_entries (write_id, file, before, after_sha) VALUES (?1, ?2, ?3, ?4)", params![id, e.file.to_lowercase(), e.before, e.after_sha]).context("record an agent file")?;
    }
    tx.commit().context("record an agent files write")?;
    Ok(AgentFilesWrite { id, project: project.into(), files: entries.iter().map(|e| e.file.clone()).collect(), at: at.max(0) as u64, undoable: undoes.is_none(), undoes })
}

/// Records the write in folder `folder` (a Chief of Staff lead's worktree) made on the same Approve
/// as project write `of` (migration 0021): its own row, under `folder`, naming `of`. `undoes`: the
/// worktree's write it undid. Its id.
pub fn record_mirror(db: &mut Db, folder: &str, entries: &[Entry], undoes: Option<i64>, of: i64) -> Result<i64> {
    let at = db.now_ms();
    let tx = db.conn().unchecked_transaction()?;
    tx.execute("INSERT INTO agent_file_writes (project, at, undoes, mirror_of) VALUES (?1, ?2, ?3, ?4)", params![folder, at, undoes, of]).context("record a lead worktree's agent files write")?;
    let id = tx.last_insert_rowid();
    for e in entries {
        tx.execute("INSERT INTO agent_file_entries (write_id, file, before, after_sha) VALUES (?1, ?2, ?3, ?4)", params![id, e.file.to_lowercase(), e.before, e.after_sha]).context("record an agent file")?;
    }
    tx.commit().context("record a lead worktree's agent files write")?;
    Ok(id)
}

/// The worktree write made on the same Approve as project write `of`: its id and its folder.
pub fn mirror_of(db: &mut Db, of: i64) -> Result<Option<(i64, String)>> {
    Ok(db.conn().query_row("SELECT id, project FROM agent_file_writes WHERE mirror_of = ?1 ORDER BY id DESC LIMIT 1", [of], |r| Ok((r.get(0)?, r.get(1)?))).optional()?)
}

/// The hash of each file's bytes after the last write Kaava recorded for it in project `project`
/// (by its name, lower case); a file that write removed is not listed.
pub fn known(db: &mut Db, project: &str) -> Result<HashMap<String, String>> {
    let mut stmt = db.conn().prepare(
        "SELECT e.file, e.after_sha FROM agent_file_entries e JOIN agent_file_writes w ON w.id = e.write_id \
         WHERE w.project = ?1 AND e.write_id = (SELECT MAX(e2.write_id) FROM agent_file_entries e2 JOIN agent_file_writes w2 ON w2.id = e2.write_id WHERE w2.project = ?1 AND e2.file = e.file)",
    )?;
    let rows = stmt.query_map([project], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?.into_iter().filter_map(|(f, h)| h.map(|h| (f, h))).collect())
}

/// Project `project`'s writes, newest first (at most `max`), each saying whether it can be undone:
/// the project's last write, not itself an undo.
pub fn writes(db: &mut Db, project: &str, max: u32) -> Result<Vec<AgentFilesWrite>> {
    let last: Option<i64> = db.conn().query_row("SELECT MAX(id) FROM agent_file_writes WHERE project = ?1", [project], |r| r.get(0))?;
    let heads = {
        let mut stmt = db.conn().prepare("SELECT id, at, undoes FROM agent_file_writes WHERE project = ?1 ORDER BY id DESC LIMIT ?2")?;
        stmt.query_map(params![project, max], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, Option<i64>>(2)?)))?.collect::<rusqlite::Result<Vec<_>>>()?
    };
    let mut files = db.conn().prepare("SELECT file FROM agent_file_entries WHERE write_id = ?1 ORDER BY file")?;
    let mut out = Vec::new();
    for (id, at, undoes) in heads {
        let names = files.query_map([id], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
        out.push(AgentFilesWrite { id, project: project.into(), files: names, at: at.max(0) as u64, undoable: Some(id) == last && undoes.is_none(), undoes });
    }
    Ok(out)
}

/// The settings write recorded with write `id` of project `project` (`None`: none, or no such write).
pub fn setting_of(db: &mut Db, project: &str, id: i64) -> Result<Option<i64>> {
    let r: Option<Option<i64>> = db.conn().query_row("SELECT setting_write FROM agent_file_writes WHERE id = ?1 AND project = ?2", params![id, project], |r| r.get(0)).optional()?;
    Ok(r.flatten())
}

/// Project `project`'s newest write, not an undo, that also wrote the lead's `effortLevel`: its id
/// and that settings write's.
pub fn last_setting(db: &mut Db, project: &str) -> Result<Option<(i64, i64)>> {
    Ok(db
        .conn()
        .query_row("SELECT id, setting_write FROM agent_file_writes WHERE project = ?1 AND undoes IS NULL AND setting_write IS NOT NULL ORDER BY id DESC LIMIT 1", [project], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?)
}

/// What undoing write `id` of project `project` needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UndoOf {
    /// No such write in that project.
    Missing,
    /// A later write changed the project's files since, or it is itself an undo.
    NotLast,
    Ready(Vec<Entry>),
}

/// The files write `id` changed, with their bytes before and hashes after; or why it can't be undone.
pub fn undo_of(db: &mut Db, project: &str, id: i64) -> Result<UndoOf> {
    let head: Option<(Option<i64>, bool)> = db
        .conn()
        .query_row("SELECT w.undoes, w.id = (SELECT MAX(o.id) FROM agent_file_writes o WHERE o.project = w.project) FROM agent_file_writes w WHERE w.id = ?1 AND w.project = ?2", params![id, project], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    let Some((undoes, last)) = head else { return Ok(UndoOf::Missing) };
    if undoes.is_some() || !last {
        return Ok(UndoOf::NotLast);
    }
    let mut stmt = db.conn().prepare("SELECT file, before, after_sha FROM agent_file_entries WHERE write_id = ?1 ORDER BY file")?;
    let entries = stmt.query_map([id], |r| Ok(Entry { file: r.get(0)?, before: r.get(1)?, after_sha: r.get(2)? }))?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(UndoOf::Ready(entries))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    fn open() -> (tempfile::TempDir, Db) {
        let dir = tempfile::tempdir().unwrap();
        let (db, _) = Db::open(dir.path(), Arc::new(|| 1_764_000_000_000)).unwrap();
        (dir, db)
    }

    fn e(file: &str, before: Option<&[u8]>, after: Option<&str>) -> Entry {
        Entry { file: file.into(), before: before.map(<[u8]>::to_vec), after_sha: after.map(str::to_owned) }
    }

    /// The known hash is each file's last write's, per project; a removal forgets it. Only the
    /// project's last write, not an undo, is undoable; its entries come back as recorded.
    #[test]
    fn the_last_write_per_file_is_known_and_only_the_projects_last_write_undoes() {
        let (_d, mut db) = open();
        let a = record(&mut db, r"C:\A", &[e("kaava-api.md", None, Some("h1")), e(".gitignore", None, Some("g"))], None, Some(3)).unwrap();
        record(&mut db, r"C:\B", &[e("kaava-api.md", None, Some("other"))], None, None).unwrap();
        assert_eq!(known(&mut db, r"C:\A").unwrap(), [("kaava-api.md".to_owned(), "h1".to_owned()), (".gitignore".to_owned(), "g".to_owned())].into());
        let b = record(&mut db, r"C:\A", &[e("Kaava-API.md", Some(b"old"), Some("h2")), e("kaava-db.md", Some(b"db"), None)], None, Some(7)).unwrap();
        assert_eq!(known(&mut db, r"C:\A").unwrap(), [("kaava-api.md".to_owned(), "h2".to_owned()), (".gitignore".to_owned(), "g".to_owned())].into(), "lower case, the newest; a removal forgets");
        assert_eq!(undo_of(&mut db, r"C:\A", a.id).unwrap(), UndoOf::NotLast);
        assert_eq!(undo_of(&mut db, r"C:\B", b.id).unwrap(), UndoOf::Missing, "another project's");
        assert_eq!(undo_of(&mut db, r"C:\A", b.id).unwrap(), UndoOf::Ready(vec![e("kaava-api.md", Some(b"old"), Some("h2")), e("kaava-db.md", Some(b"db"), None)]));
        let u = record(&mut db, r"C:\A", &[e("kaava-api.md", None, Some("h1"))], Some(b.id), None).unwrap();
        assert!(!u.undoable);
        assert_eq!(undo_of(&mut db, r"C:\A", u.id).unwrap(), UndoOf::NotLast, "an undo is not undone");
        let listed = writes(&mut db, r"C:\A", 10).unwrap();
        assert_eq!(listed.iter().map(|w| (w.id, w.undoable)).collect::<Vec<_>>(), [(u.id, false), (b.id, false), (a.id, false)]);
        assert_eq!(listed[1].files, ["kaava-api.md", "kaava-db.md"]);
        // The settings write on each Approve, per project; the newest forward one that made one.
        assert_eq!((setting_of(&mut db, r"C:\A", a.id).unwrap(), setting_of(&mut db, r"C:\A", b.id).unwrap(), setting_of(&mut db, r"C:\A", u.id).unwrap()), (Some(3), Some(7), None));
        assert_eq!(setting_of(&mut db, r"C:\B", b.id).unwrap(), None, "another project's");
        assert_eq!(last_setting(&mut db, r"C:\A").unwrap(), Some((b.id, 7)), "an undo's own is not one to put back");
        assert_eq!(last_setting(&mut db, r"C:\B").unwrap(), None);
    }
}
