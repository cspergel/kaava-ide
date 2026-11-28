//! A project's model and effort, and the record of approved Claude settings writes, in `state.db`
//! (migration 0014; the adapters plan, "Decided 2026-11-27 (the user): per-project model and
//! effort"). Plain rows, as settings are, but for the copies of the settings file an undo needs
//! (migration 0016), each wrapped by DPAPI on its own as the key store's values are.

use anyhow::{Context, Result, anyhow};
use kaava_ipc::project_model::{ClaudeSettingKey, ProjectModel, SettingWrite};
use rusqlite::{OptionalExtension, params};

use super::{Db, seal::DPAPI_FLAGS};
use crate::agents::claude::local_settings::Recorded;

/// The DPAPI entropy of write `id`'s copy of the file, `side` `before` or `after`.
pub fn entropy(id: i64, side: &str) -> Vec<u8> {
    format!("kaava-setting-file-v1:{id}:{side}").into_bytes()
}

/// What a write changed in the file, kept for its undo: the bytes before (`None`: no file) and
/// after (`None`: deleted), whether it created the file, and the write it undid, if any.
#[derive(Debug, Clone, Copy, Default)]
pub struct Change<'a> {
    pub before: Option<&'a [u8]>,
    pub after: Option<&'a [u8]>,
    pub created: bool,
    pub undoes: Option<i64>,
}

/// Why write `id` can't be undone, or what its undo needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UndoOf {
    /// No such write.
    Missing,
    /// A later write changed its file since (only the last change can be undone), or it is
    /// itself an undo.
    NotLast,
    /// Its record keeps no copy of the file (recorded before migration 0016, or by a read-only
    /// store), or the copy no longer unwraps (another Windows sign-in).
    NotKept,
    Ready { project: String, file: String, rec: Recorded },
}

/// Project `project`'s model and effort (`None` for each that is not set).
pub fn get(db: &mut Db, project: &str) -> Result<(Option<String>, Option<String>)> {
    let r = db.conn().query_row("SELECT model, effort FROM project_models WHERE project = ?1", [project], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
    Ok(r.unwrap_or((None, None)))
}

/// Sets project `project`'s model and effort (validated by the caller); both `None` deletes its row.
pub fn set(db: &mut Db, project: &str, model: Option<&str>, effort: Option<&str>) -> Result<()> {
    if model.is_none() && effort.is_none() {
        db.conn().execute("DELETE FROM project_models WHERE project = ?1", [project])?;
        return Ok(());
    }
    let now = db.now_ms();
    db.conn()
        .execute(
            "INSERT INTO project_models (project, model, effort, updated_at) VALUES (?1, ?2, ?3, ?4) \
             ON CONFLICT(project) DO UPDATE SET model = excluded.model, effort = excluded.effort, updated_at = excluded.updated_at",
            params![project, model, effort, now],
        )
        .context("set a project's model")?;
    Ok(())
}

/// Every project with a model or an effort, by folder.
pub fn list(db: &mut Db) -> Result<Vec<ProjectModel>> {
    let mut stmt = db.conn().prepare("SELECT project, model, effort FROM project_models ORDER BY project")?;
    let rows = stmt.query_map([], |r| Ok(ProjectModel::new(&r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?.as_deref(), r.get::<_, Option<String>>(2)?.as_deref())))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Records an approved write: what changed (the key's value before and after), when, in which
/// project, and the file's bytes around it for its undo ([`Change`], wrapped; none without a
/// wrap, a read-only store). The file's older rows' copies are cleared: only its last change can
/// be undone. Its record.
pub fn record_write(db: &mut Db, project: &str, file: &str, key: ClaudeSettingKey, before: Option<&str>, after: Option<&str>, change: Change<'_>) -> Result<SettingWrite> {
    let at = db.now_ms();
    let wrap = db.wrap();
    let tx = db.conn().unchecked_transaction()?;
    tx.execute(
        "INSERT INTO claude_setting_writes (project, file, key, before, after, at, created, undoes) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![project, file, key.json_key(), before, after, at, wrap.as_ref().map(|_| change.created), change.undoes],
    )
    .context("record a settings write")?;
    let id = tx.last_insert_rowid();
    tx.execute("UPDATE claude_setting_writes SET before_wrapped = NULL, after_wrapped = NULL WHERE file = ?1 AND id < ?2", params![file, id])?;
    if let Some(w) = &wrap {
        let protect = |bytes: Option<&[u8]>, side: &str| -> Result<Option<Vec<u8>>> {
            bytes.map(|b| w.protect(b, &entropy(id, side), DPAPI_FLAGS).map_err(|code| anyhow!("CryptProtectData failed: error {code}"))).transpose()
        };
        tx.execute("UPDATE claude_setting_writes SET before_wrapped = ?2, after_wrapped = ?3 WHERE id = ?1", params![id, protect(change.before, "before")?, protect(change.after, "after")?])?;
    }
    tx.commit().context("record a settings write")?;
    let undoable = wrap.is_some() && change.undoes.is_none() && change.after.is_some();
    Ok(SettingWrite { id, project: project.into(), file: file.into(), key, before: before.map(str::to_owned), after: after.map(str::to_owned), at: at.max(0) as u64, undoable, undoes: change.undoes })
}

/// Whether a row can be undone, in SQL: not an undo itself, with a copy of the file after it
/// and the word whether it created it, and the last write to its file.
const UNDOABLE: &str = "w.undoes IS NULL AND w.created IS NOT NULL AND w.after_wrapped IS NOT NULL \
                        AND w.id = (SELECT MAX(o.id) FROM claude_setting_writes o WHERE o.file = w.file)";

/// Every approved write, newest first (at most `max`), each saying whether it can be undone.
pub fn writes(db: &mut Db, max: u32) -> Result<Vec<SettingWrite>> {
    let mut stmt = db.conn().prepare(&format!("SELECT w.id, w.project, w.file, w.key, w.before, w.after, w.at, ({UNDOABLE}), w.undoes FROM claude_setting_writes w ORDER BY w.id DESC LIMIT ?1"))?;
    let rows = stmt.query_map([max], |r| {
        let key: String = r.get(3)?;
        Ok((
            key,
            SettingWrite { id: r.get(0)?, project: r.get(1)?, file: r.get(2)?, key: ClaudeSettingKey::EffortLevel, before: r.get(4)?, after: r.get(5)?, at: r.get::<_, i64>(6)?.max(0) as u64, undoable: r.get(7)?, undoes: r.get(8)? },
        ))
    })?;
    // Only `effortLevel` is ever written; a row naming another key is not this code's and is skipped.
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?.into_iter().filter(|(k, _)| k == ClaudeSettingKey::EffortLevel.json_key()).map(|(_, w)| w).collect())
}

/// Write `id` as recorded, without the copies of the file: what the agent files' Undo needs to put
/// the key back by its value (`agent_files`, migration 0019).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    pub project: String,
    pub file: String,
    /// The key's value before and after it, as JSON text (`None`: absent).
    pub before: Option<String>,
    pub after: Option<String>,
    /// It created the file (`None`: recorded before migration 0016, or by a read-only store).
    pub created: Option<bool>,
}

/// Write `id`'s record (`None`: no such write, or not of `effortLevel`).
pub fn written(db: &mut Db, id: i64) -> Result<Option<Written>> {
    let row: Option<(String, Written)> = db
        .conn()
        .query_row("SELECT key, project, file, before, after, created FROM claude_setting_writes WHERE id = ?1", [id], |r| {
            Ok((r.get(0)?, Written { project: r.get(1)?, file: r.get(2)?, before: r.get(3)?, after: r.get(4)?, created: r.get(5)? }))
        })
        .optional()?;
    Ok(row.filter(|(k, _)| k == ClaudeSettingKey::EffortLevel.json_key()).map(|(_, w)| w))
}

/// What undoing write `id` needs: its project and file, and the copies of the file around it,
/// unwrapped; or why it can't be undone.
pub fn undo_of(db: &mut Db, id: i64) -> Result<UndoOf> {
    type Row = (String, String, String, Option<String>, Option<Vec<u8>>, Option<Vec<u8>>, Option<bool>, bool);
    let row: Option<Row> = db
        .conn()
        .query_row(
            "SELECT w.project, w.file, w.key, w.after, w.before_wrapped, w.after_wrapped, w.created, \
                    (w.undoes IS NULL AND w.id = (SELECT MAX(o.id) FROM claude_setting_writes o WHERE o.file = w.file)) \
             FROM claude_setting_writes w WHERE w.id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?)),
        )
        .optional()?;
    let Some((project, file, key, after_value, before_w, after_w, created, last)) = row else { return Ok(UndoOf::Missing) };
    if key != ClaudeSettingKey::EffortLevel.json_key() {
        return Ok(UndoOf::Missing);
    }
    if !last {
        return Ok(UndoOf::NotLast);
    }
    let (Some(created), Some(after_w), Some(wrap)) = (created, after_w, db.wrap()) else { return Ok(UndoOf::NotKept) };
    let open = |w: &[u8], side: &str| wrap.unprotect(w, &entropy(id, side), DPAPI_FLAGS).ok();
    let Some(after) = open(&after_w, "after") else { return Ok(UndoOf::NotKept) };
    let before = match before_w {
        Some(b) => match open(&b, "before") {
            Some(plain) => Some(plain),
            None => return Ok(UndoOf::NotKept),
        },
        None => None,
    };
    Ok(UndoOf::Ready { project, file, rec: Recorded { before, after, after_value, created } })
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

    #[test]
    fn a_projects_model_is_set_replaced_listed_and_cleared() {
        let (_d, mut db) = open();
        assert_eq!(get(&mut db, r"C:\Work\Shop").unwrap(), (None, None));
        set(&mut db, r"C:\Work\Shop", Some("opus"), Some("high")).unwrap();
        set(&mut db, r"C:\Work\Shop", Some("opus"), None).unwrap();
        set(&mut db, r"C:\Work\Blog", None, Some("low")).unwrap();
        assert_eq!(get(&mut db, r"C:\Work\Shop").unwrap(), (Some("opus".into()), None), "replaced, not merged");
        assert_eq!(get(&mut db, r"C:\Work\Other").unwrap(), (None, None), "another folder");
        assert_eq!(list(&mut db).unwrap(), vec![ProjectModel::new(r"C:\Work\Blog", None, Some("low")), ProjectModel::new(r"C:\Work\Shop", Some("opus"), None)]);
        set(&mut db, r"C:\Work\Shop", None, None).unwrap();
        assert_eq!(list(&mut db).unwrap().len(), 1, "nothing set is no row");
    }

    #[test]
    fn each_write_is_recorded_newest_first() {
        let (_d, mut db) = open();
        let a = record_write(&mut db, r"C:\A", r"C:\A\.claude\settings.local.json", ClaudeSettingKey::EffortLevel, None, Some("\"high\""), Change::default()).unwrap();
        let b = record_write(&mut db, r"C:\A", r"C:\A\.claude\settings.local.json", ClaudeSettingKey::EffortLevel, Some("\"high\""), None, Change::default()).unwrap();
        assert_eq!((a.at, a.before.as_deref(), a.after.as_deref()), (1_764_000_000_000, None, Some("\"high\"")));
        assert!(b.id > a.id);
        assert_eq!(writes(&mut db, 10).unwrap(), vec![b.clone(), a]);
        assert_eq!(writes(&mut db, 1).unwrap(), vec![b]);
    }

    const F: &str = r"C:\A\.claude\settings.local.json";
    const G: &str = r"C:\B\.claude\settings.local.json";

    fn kept(db: &mut Db, id: i64) -> (Option<Vec<u8>>, Option<Vec<u8>>) {
        db.conn().query_row("SELECT before_wrapped, after_wrapped FROM claude_setting_writes WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?))).unwrap()
    }

    /// A write's record keeps the file's bytes around it, wrapped (never as they are), and gives
    /// them back for its undo while it is the file's last change. A newer write to the same file
    /// clears them (another file's are kept); an undo is not undone; a record from before 0016
    /// keeps none.
    #[test]
    fn only_the_last_write_to_a_file_can_be_undone_and_its_copies_are_wrapped() {
        let (_d, mut db) = open();
        let (before, after) = (b"{ \"env\": { \"K\": \"sk-not-a-key\" } }".to_vec(), b"{ \"env\": { \"K\": \"sk-not-a-key\" }, \"effortLevel\": \"high\" }".to_vec());
        let a = record_write(&mut db, r"C:\A", F, ClaudeSettingKey::EffortLevel, None, Some("\"high\""), Change { before: Some(&before), after: Some(&after), created: false, undoes: None }).unwrap();
        let other = record_write(&mut db, r"C:\B", G, ClaudeSettingKey::EffortLevel, None, Some("\"low\""), Change { before: None, after: Some(b"{}"), created: true, undoes: None }).unwrap();
        assert!(a.undoable && other.undoable);
        let (bw, aw) = kept(&mut db, a.id);
        let (bw, aw) = (bw.unwrap(), aw.unwrap());
        assert!(bw != before && aw != after && !String::from_utf8_lossy(&aw).contains("sk-not-a-key"), "wrapped, not kept as they are");
        assert_eq!(undo_of(&mut db, a.id).unwrap(), UndoOf::Ready { project: r"C:\A".into(), file: F.into(), rec: Recorded { before: Some(before.clone()), after: after.clone(), after_value: Some("\"high\"".into()), created: false } });
        assert_eq!(undo_of(&mut db, other.id).unwrap(), UndoOf::Ready { project: r"C:\B".into(), file: G.into(), rec: Recorded { before: None, after: b"{}".to_vec(), after_value: Some("\"low\"".into()), created: true } });
        // A copy moved to another row does not open.
        db.conn().execute("UPDATE claude_setting_writes SET after_wrapped = ?2 WHERE id = ?1", params![other.id, aw]).unwrap();
        assert_eq!(undo_of(&mut db, other.id).unwrap(), UndoOf::NotKept);
        // Undone: the undo is the file's last change, and is itself not undoable.
        let u = record_write(&mut db, r"C:\A", F, ClaudeSettingKey::EffortLevel, Some("\"high\""), None, Change { before: Some(&after), after: Some(&before), created: false, undoes: Some(a.id) }).unwrap();
        assert!(!u.undoable && u.undoes == Some(a.id));
        assert_eq!(kept(&mut db, a.id), (None, None), "the older row's copies are cleared");
        assert_eq!(undo_of(&mut db, a.id).unwrap(), UndoOf::NotLast);
        assert_eq!(undo_of(&mut db, u.id).unwrap(), UndoOf::NotLast, "an undo is not undone");
        assert!(kept(&mut db, other.id).1.is_some(), "another file's are kept");
        let listed = writes(&mut db, 10).unwrap();
        assert_eq!(listed.iter().map(|w| (w.id, w.undoable)).collect::<Vec<_>>(), [(u.id, false), (other.id, true), (a.id, false)]);
        // A newer ordinary write is undoable again, the undo's copies cleared.
        let n = record_write(&mut db, r"C:\A", F, ClaudeSettingKey::EffortLevel, None, Some("\"low\""), Change { before: Some(&before), after: Some(b"{}"), created: false, undoes: None }).unwrap();
        assert!(n.undoable && matches!(undo_of(&mut db, n.id).unwrap(), UndoOf::Ready { .. }));
        assert_eq!(kept(&mut db, u.id), (None, None));
        // A newer row this code didn't write (no copies cleared): the older one, copies and all, is
        // no longer its file's last change.
        db.conn().execute("INSERT INTO claude_setting_writes (project, file, key, before, after, at) VALUES ('C:\\B', ?1, 'effortLevel', NULL, NULL, 2)", [G]).unwrap();
        assert!(kept(&mut db, other.id).1.is_some());
        assert!(!writes(&mut db, 10).unwrap().iter().find(|w| w.id == other.id).unwrap().undoable);
        assert_eq!(undo_of(&mut db, other.id).unwrap(), UndoOf::NotLast);
        // A record from before step 15: no copies, no word on whether it created the file.
        db.conn().execute("INSERT INTO claude_setting_writes (project, file, key, before, after, at) VALUES ('C:\\C', 'C:\\C\\f', 'effortLevel', NULL, '\"high\"', 1)", []).unwrap();
        let old = db.conn().last_insert_rowid();
        assert_eq!(undo_of(&mut db, old).unwrap(), UndoOf::NotKept);
        assert!(!writes(&mut db, 1).unwrap()[0].undoable);
        assert_eq!(undo_of(&mut db, 9_999).unwrap(), UndoOf::Missing);
    }
}
