//! A project's model and effort, and the record of approved Claude settings writes, in `state.db`
//! (migration 0014; the adapters plan, "Decided 2026-11-27 (the user): per-project model and
//! effort"). Plain rows, as settings are.

use anyhow::{Context, Result};
use kaava_ipc::project_model::{ClaudeSettingKey, ProjectModel, SettingWrite};
use rusqlite::{OptionalExtension, params};

use super::Db;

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

/// Records an approved write: what changed, when, in which project. Its record.
pub fn record_write(db: &mut Db, project: &str, file: &str, key: ClaudeSettingKey, before: Option<&str>, after: Option<&str>) -> Result<SettingWrite> {
    let at = db.now_ms();
    db.conn()
        .execute("INSERT INTO claude_setting_writes (project, file, key, before, after, at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)", params![project, file, key.json_key(), before, after, at])
        .context("record a settings write")?;
    let id = db.conn().last_insert_rowid();
    Ok(SettingWrite { id, project: project.into(), file: file.into(), key, before: before.map(str::to_owned), after: after.map(str::to_owned), at: at.max(0) as u64 })
}

/// Every approved write, newest first (at most `max`).
pub fn writes(db: &mut Db, max: u32) -> Result<Vec<SettingWrite>> {
    let mut stmt = db.conn().prepare("SELECT id, project, file, key, before, after, at FROM claude_setting_writes ORDER BY id DESC LIMIT ?1")?;
    let rows = stmt.query_map([max], |r| {
        let key: String = r.get(3)?;
        Ok((key, SettingWrite { id: r.get(0)?, project: r.get(1)?, file: r.get(2)?, key: ClaudeSettingKey::EffortLevel, before: r.get(4)?, after: r.get(5)?, at: r.get::<_, i64>(6)?.max(0) as u64 }))
    })?;
    // Only `effortLevel` is ever written; a row naming another key is not this code's and is skipped.
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?.into_iter().filter(|(k, _)| k == ClaudeSettingKey::EffortLevel.json_key()).map(|(_, w)| w).collect())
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
        let a = record_write(&mut db, r"C:\A", r"C:\A\.claude\settings.local.json", ClaudeSettingKey::EffortLevel, None, Some("\"high\"")).unwrap();
        let b = record_write(&mut db, r"C:\A", r"C:\A\.claude\settings.local.json", ClaudeSettingKey::EffortLevel, Some("\"high\""), None).unwrap();
        assert_eq!((a.at, a.before.as_deref(), a.after.as_deref()), (1_764_000_000_000, None, Some("\"high\"")));
        assert!(b.id > a.id);
        assert_eq!(writes(&mut db, 10).unwrap(), vec![b.clone(), a]);
        assert_eq!(writes(&mut db, 1).unwrap(), vec![b]);
    }
}
