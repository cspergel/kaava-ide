//! Launch profiles in `state.db` (the adapters plan, §2.4; Task B1): the `profiles` table, each
//! project's default (`project_profiles`) and the profile each tab started with (`sessions`'
//! `profile_id`, `profile_name`). Migration 0008. Plain rows: a secret is a key store id here,
//! never a value (`state::secrets`).

use anyhow::{Context, Result, bail};
use kaava_ipc::{Profile, ProfileVar, ProjectProfile, profiles::MAX_PROFILES};
use rusqlite::{OptionalExtension, params};

use super::Db;

type Row = (String, String, String, String, String, Option<String>);

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Row> {
    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))
}

fn profile_of((id, name, agent, set, unset, shell): Row) -> Profile {
    // A row this code wrote always parses; anything else reads as a profile that sets nothing
    // rather than failing every list.
    let set: Vec<ProfileVar> = serde_json::from_str(&set).unwrap_or_default();
    let unset: Vec<String> = serde_json::from_str(&unset).unwrap_or_default();
    // A shell profile's command (migration 0025): one that doesn't parse is none.
    let shell = shell.and_then(|s| serde_json::from_str(&s).ok());
    Profile { id, name, agent, set, unset, used_by: 0, overridden: Vec::new(), shell }
}

/// Every profile, oldest first.
pub fn list(db: &mut Db) -> Result<Vec<Profile>> {
    let mut stmt = db.conn().prepare("SELECT id, name, agent, set_json, unset_json, shell_json FROM profiles ORDER BY created_at, id")?;
    let rows = stmt.query_map([], row)?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows.into_iter().map(profile_of).collect())
}

/// Profile `id`, if it exists.
pub fn get(db: &mut Db, id: &str) -> Result<Option<Profile>> {
    let r = db.conn().query_row("SELECT id, name, agent, set_json, unset_json, shell_json FROM profiles WHERE id = ?1", [id], row).optional()?;
    Ok(r.map(profile_of))
}

/// Saves `p` (validated by the caller: `environment::validate`): a new one (an empty `id`) gets a
/// new UUID; an existing one is replaced. Its id, or an error for an unknown id or one too many.
pub fn save(db: &mut Db, p: &Profile) -> Result<String> {
    let now = db.now_ms();
    let (set, unset) = (serde_json::to_string(&p.set)?, serde_json::to_string(&p.unset)?);
    let shell = p.shell.as_ref().map(serde_json::to_string).transpose()?;
    let name = p.name.trim();
    if p.id.is_empty() {
        let count: i64 = db.conn().query_row("SELECT count(*) FROM profiles", [], |r| r.get(0))?;
        if count as usize >= MAX_PROFILES {
            bail!("too many profiles (at most {MAX_PROFILES})");
        }
        let id = crate::session::new_key();
        db.conn()
            .execute("INSERT INTO profiles (id, name, agent, set_json, unset_json, shell_json, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?7, ?6, ?6)", params![id, name, p.agent, set, unset, now, shell])
            .context("save a profile")?;
        return Ok(id);
    }
    let n = db
        .conn()
        .execute("UPDATE profiles SET name = ?2, agent = ?3, set_json = ?4, unset_json = ?5, shell_json = ?7, updated_at = ?6 WHERE id = ?1", params![p.id, name, p.agent, set, unset, now, shell])
        .context("save a profile")?;
    if n == 0 {
        bail!("no profile {}", p.id);
    }
    Ok(p.id.clone())
}

/// Deletes profile `id` (and it stops being any project's default). Whether it existed. Tabs that
/// started with it keep its id in their rows: their Resume is refused, naming it.
pub fn delete(db: &mut Db, id: &str) -> Result<bool> {
    Ok(db.conn().execute("DELETE FROM profiles WHERE id = ?1", [id])? == 1)
}

/// The default profile of the project in folder `project`.
pub fn project_default(db: &mut Db, project: &str) -> Result<Option<String>> {
    Ok(db.conn().query_row("SELECT profile_id FROM project_profiles WHERE project = ?1", [project], |r| r.get(0)).optional()?)
}

/// Sets (or, with `None`, clears) the default profile of the project in folder `project`.
pub fn set_project_default(db: &mut Db, project: &str, profile_id: Option<&str>) -> Result<()> {
    match profile_id {
        Some(id) => {
            db.conn()
                .execute("INSERT INTO project_profiles (project, profile_id) VALUES (?1, ?2) ON CONFLICT(project) DO UPDATE SET profile_id = excluded.profile_id", params![project, id])
                .context("set a project's profile")?;
        }
        None => {
            db.conn().execute("DELETE FROM project_profiles WHERE project = ?1", [project])?;
        }
    }
    Ok(())
}

/// Every project's default.
pub fn project_defaults(db: &mut Db) -> Result<Vec<ProjectProfile>> {
    let mut stmt = db.conn().prepare("SELECT project, profile_id FROM project_profiles ORDER BY project")?;
    let rows = stmt.query_map([], |r| Ok(ProjectProfile { project: r.get(0)?, profile_id: r.get(1)? }))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Session `uuid` started with profile `id` (named `name` then).
pub fn session_profile(db: &mut Db, uuid: &str, id: &str, name: &str) -> Result<()> {
    db.conn().execute("UPDATE sessions SET profile_id = ?2, profile_name = ?3 WHERE uuid = ?1", params![uuid, id, name])?;
    Ok(())
}

/// Every session's profile (those that started with one), by session uuid.
pub fn session_profiles(db: &mut Db) -> Result<std::collections::HashMap<String, kaava_ipc::TabProfile>> {
    let mut stmt = db.conn().prepare("SELECT uuid, profile_id, coalesce(profile_name, '') FROM sessions WHERE profile_id IS NOT NULL")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, kaava_ipc::TabProfile { id: r.get(1)?, name: r.get(2)? })))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The profile session `uuid` started with, as (id, name then): `None` for "Your environment".
pub fn session_profile_of(db: &mut Db, uuid: &str) -> Result<Option<(String, String)>> {
    let r = db
        .conn()
        .query_row("SELECT profile_id, profile_name FROM sessions WHERE uuid = ?1", [uuid], |r| Ok((r.get::<_, Option<String>>(0)?, r.get::<_, Option<String>>(1)?)))
        .optional()?;
    Ok(r.and_then(|(id, name)| id.map(|id| (id, name.unwrap_or_default()))))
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

    fn openrouter() -> Profile {
        Profile {
            id: String::new(),
            name: " OpenRouter ".into(),
            agent: "claude".into(),
            set: vec![ProfileVar::plain("ANTHROPIC_BASE_URL", "https://openrouter.ai/api"), ProfileVar::secret("ANTHROPIC_AUTH_TOKEN", 7)],
            unset: vec!["ANTHROPIC_API_KEY".into()],
            used_by: 0,
            overridden: vec![],
            shell: None,
        }
    }

    #[test]
    fn a_profile_is_saved_listed_replaced_and_deleted() {
        let (_d, mut db) = open();
        let id = save(&mut db, &openrouter()).unwrap();
        assert_eq!(id.len(), 36);
        let got = get(&mut db, &id).unwrap().unwrap();
        assert_eq!(got, Profile { id: id.clone(), name: "OpenRouter".into(), ..openrouter() }, "kept as given, its name tidied");
        let set_json: String = db.conn().query_row("SELECT set_json FROM profiles", [], |r| r.get(0)).unwrap();
        assert_eq!(set_json, r#"[{"name":"ANTHROPIC_BASE_URL","value":"https://openrouter.ai/api"},{"name":"ANTHROPIC_AUTH_TOKEN","secret_id":7}]"#, "a key is an id in the row");
        let mut edited = got.clone();
        edited.unset.clear();
        assert_eq!(save(&mut db, &edited).unwrap(), id);
        assert_eq!(list(&mut db).unwrap(), vec![edited]);
        assert!(save(&mut db, &Profile { id: "no-such-id".into(), ..openrouter() }).is_err(), "an unknown id is not made");
        assert!(delete(&mut db, &id).unwrap());
        assert!(!delete(&mut db, &id).unwrap());
        assert!(list(&mut db).unwrap().is_empty());
    }

    /// A shell profile's command, folder, icon and colour (migration 0025) are kept and read back
    /// as given, its arguments a list in the row; saved without one, the column is empty again. And
    /// the validation: a command only on a shell profile, and one that passes the command's checks.
    #[test]
    fn a_shell_profiles_command_is_kept_as_a_list_and_checked() {
        use kaava_ipc::{ShellCommand, ShellSpec};
        let (_d, mut db) = open();
        let spec = ShellSpec { command: ShellCommand::new(r"C:\Program Files\Git\bin\bash.exe", &["--login", "-i"]), cwd: Some(r"C:\work".into()), icon: Some("🐚".into()), color: Some("#F05133".into()) };
        let bash = Profile { name: "Git Bash".into(), agent: "shell".into(), set: vec![], unset: vec![], shell: Some(Box::new(spec)), ..openrouter() };
        let id = save(&mut db, &bash).unwrap();
        assert_eq!(get(&mut db, &id).unwrap().unwrap(), Profile { id: id.clone(), ..bash.clone() });
        let row: String = db.conn().query_row("SELECT shell_json FROM profiles", [], |r| r.get(0)).unwrap();
        assert!(row.contains(r#""args":["--login","-i"]"#), "{row}");
        let plain = Profile { id: id.clone(), shell: None, ..bash.clone() };
        save(&mut db, &plain).unwrap();
        assert_eq!(get(&mut db, &id).unwrap().unwrap().shell, None);
        let none = |_| false;
        assert!(crate::environment::validate(&bash, &none).is_ok());
        assert_eq!(crate::environment::validate(&Profile { agent: "claude".into(), ..bash.clone() }, &none).unwrap_err().0, kaava_ipc::ProfileRefusal::BadValue, "never on a Claude profile");
        let bad = Profile { shell: Some(Box::new(ShellSpec { command: ShellCommand::new(r"bin\x.exe", &[]), cwd: None, icon: None, color: None })), ..bash };
        assert_eq!(crate::environment::validate(&bad, &none).unwrap_err().0, kaava_ipc::ProfileRefusal::BadValue);
    }

    #[test]
    fn at_most_max_profiles_are_kept() {
        let (_d, mut db) = open();
        for _ in 0..MAX_PROFILES {
            save(&mut db, &openrouter()).unwrap();
        }
        assert!(save(&mut db, &openrouter()).is_err(), "one too many");
    }

    #[test]
    fn a_projects_default_is_set_cleared_and_goes_with_its_profile() {
        let (_d, mut db) = open();
        let id = save(&mut db, &openrouter()).unwrap();
        assert_eq!(project_default(&mut db, r"C:\Work\Shop").unwrap(), None);
        set_project_default(&mut db, r"C:\Work\Shop", Some(&id)).unwrap();
        set_project_default(&mut db, r"C:\Work\Shop", Some(&id)).unwrap();
        assert_eq!(project_default(&mut db, r"C:\Work\Shop").unwrap(), Some(id.clone()));
        assert_eq!(project_default(&mut db, r"C:\Work\Other").unwrap(), None, "another folder");
        assert_eq!(project_defaults(&mut db).unwrap(), vec![ProjectProfile { project: r"C:\Work\Shop".into(), profile_id: id.clone() }]);
        set_project_default(&mut db, r"C:\Work\Shop", None).unwrap();
        assert_eq!(project_default(&mut db, r"C:\Work\Shop").unwrap(), None);
        set_project_default(&mut db, r"C:\Work\Shop", Some(&id)).unwrap();
        delete(&mut db, &id).unwrap();
        assert_eq!(project_default(&mut db, r"C:\Work\Shop").unwrap(), None, "a deleted profile is no project's default");
        assert!(set_project_default(&mut db, r"C:\Work\Shop", Some("gone")).is_err(), "only a profile that exists");
    }

    #[test]
    fn a_tabs_profile_outlives_the_profile() {
        let (_d, mut db) = open();
        const UUID: &str = "0b6f2c1e-8d1a-4c3e-9f00-1234567890ab";
        let new = super::super::records::NewSession { uuid: UUID.into(), run_id: "r".into(), program: kaava_ipc::Program::Claude, cwd: r"C:\x".into(), cols: 80, rows: 24, cmdline: "claude".into() };
        super::super::records::session_spawned(&mut db, &new).unwrap();
        assert_eq!(session_profile_of(&mut db, UUID).unwrap(), None, "Your environment");
        let id = save(&mut db, &openrouter()).unwrap();
        session_profile(&mut db, UUID, &id, "OpenRouter").unwrap();
        delete(&mut db, &id).unwrap();
        assert_eq!(session_profile_of(&mut db, UUID).unwrap(), Some((id, "OpenRouter".into())));
        assert_eq!(session_profile_of(&mut db, "no-such-session").unwrap(), None);
    }
}
