//! Binders in `state.db` (docs/plans/2026-11-27-project-binders.md, §2.1; Task 1): the `binders`
//! and `binder_roots` rows and `tabs.binder_id` (migration 0007). Every function runs on the state
//! thread, given the [`Db`]; each change is one transaction.
//!
//! - **PB4, one folder one binder:** a root's key ([`record::root_key`]) is unique across binders
//!   (`binder_roots.path_key UNIQUE`, and checked first so the refusal names the other binder).
//!   [`save`] with `take` moves it ("Move it here"): it leaves the other binder, and a binder left
//!   with no folder is deleted, its tabs going with the folder.
//! - **Caps:** [`record::MAX_BINDERS`] binders, [`record::MAX_ROOTS`] roots each.
//! - **Forget** ([`forget`]) deletes the record and its ended tabs' rows, and is refused while a tab
//!   of it is live. No file is touched: nothing of Kaava's is in the folders (N6).
//! - **The first open after the migration** ([`fill_pending`]) makes one implicit binder per
//!   project that has a tab, in the tabs' order, once.
//!
//! Nothing here reads a folder except [`probe`], which only asks whether a path is one.

use std::collections::HashMap;

use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, Transaction, params};

use super::record::{self, Binder, BinderId, BinderRoot, MAX_BINDERS, MAX_NAME, MAX_ROOTS, Refusal};
use crate::state::Db;

/// The setting migration 0007 writes and [`fill_pending`] deletes.
pub const FILL_MARK: &str = "binders_fill";

/// What a path is, as [`probe`] finds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Probe {
    Folder,
    NotAFolder,
    Missing,
}

/// What `path` is on disk: one metadata read, nothing opened.
pub fn probe(path: &str) -> Probe {
    match std::fs::metadata(path) {
        Ok(m) if m.is_dir() => Probe::Folder,
        Ok(_) => Probe::NotAFolder,
        Err(_) => Probe::Missing,
    }
}

/// A binder made or changed ([`save`]; §4's `save_binder`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SaveRequest {
    /// `None`: a new binder.
    pub id: Option<BinderId>,
    /// `None` keeps the name (none for a new binder); `""` clears it.
    pub name: Option<String>,
    /// Its folders, in order, the primary first unless `primary` names another of them.
    pub roots: Vec<String>,
    pub primary: Option<String>,
    /// A folder that is another binder's root moves here ("Move it here", PB4).
    pub take: bool,
}

/// Every binder: the open ones by their place, then the closed ones, last opened first.
pub fn list(db: &mut Db) -> Result<Vec<Binder>> {
    list_on(db.conn())
}

fn list_on(c: &Connection) -> Result<Vec<Binder>> {
    let mut roots: HashMap<String, Vec<BinderRoot>> = HashMap::new();
    {
        let mut stmt = c.prepare("SELECT binder_id, path, path_key FROM binder_roots ORDER BY binder_id, position")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, BinderRoot { path: r.get(1)?, key: r.get(2)? })))?;
        for row in rows {
            let (id, root) = row?;
            roots.entry(id).or_default().push(root);
        }
    }
    let mut stmt = c.prepare(
        "SELECT id, name, explicit, open, position, created_at, last_opened_at FROM binders
         ORDER BY open DESC, CASE WHEN open THEN position END, last_opened_at DESC, created_at, id",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(Binder {
            id: r.get(0)?,
            name: r.get(1)?,
            explicit: r.get(2)?,
            open: r.get(3)?,
            position: r.get(4)?,
            roots: Vec::new(),
            created_at: r.get(5)?,
            last_opened_at: r.get(6)?,
        })
    })?;
    let mut out = Vec::new();
    for b in rows {
        let mut b = b?;
        b.roots = roots.remove(&b.id).unwrap_or_default();
        out.push(b);
    }
    Ok(out)
}

/// Binder `id`, if kept.
pub fn get(db: &mut Db, id: &str) -> Result<Option<Binder>> {
    Ok(list(db)?.into_iter().find(|b| b.id == id))
}

/// The binder whose root has key `key`, if any.
fn owner_of(tx: &Transaction, key: &str) -> Result<Option<BinderId>> {
    Ok(tx.query_row("SELECT binder_id FROM binder_roots WHERE path_key = ?1", [key], |r| r.get(0)).optional()?)
}

fn count(tx: &Transaction) -> Result<usize> {
    Ok(tx.query_row("SELECT count(*) FROM binders", [], |r| r.get::<_, i64>(0))? as usize)
}

fn next_position(tx: &Transaction) -> Result<u32> {
    Ok(tx.query_row("SELECT coalesce(max(position) + 1, 0) FROM binders WHERE open", [], |r| r.get::<_, i64>(0))?.max(0) as u32)
}

/// A name as kept: trimmed, control characters dropped, at most [`MAX_NAME`] bytes (cut at a
/// character); `None` when nothing is left.
fn clean_name(name: &str) -> Option<String> {
    let s: String = name.chars().filter(|c| !c.is_control()).collect();
    let s = s.trim();
    let mut end = s.len().min(MAX_NAME);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    let s = s[..end].trim_end();
    (!s.is_empty()).then(|| s.to_owned())
}

fn write_roots(tx: &Transaction, id: &str, roots: &[BinderRoot]) -> Result<()> {
    tx.execute("DELETE FROM binder_roots WHERE binder_id = ?1", [id])?;
    for (i, r) in roots.iter().enumerate() {
        tx.execute("INSERT INTO binder_roots (binder_id, position, path, path_key) VALUES (?1, ?2, ?3, ?4)", params![id, i as u32, r.path, r.key])?;
    }
    Ok(())
}

/// Makes or changes a binder (an explicit one, PB1). `probe` says what each new folder is
/// ([`probe`] in the supervisor); a folder it already had is kept even if it is gone now (risk 4:
/// it shows Missing). `live_in(key)`: a live tab is in the folder of that key (membership's
/// answer), so it may not be removed (M12). Returns the binder's id, or why nothing changed.
pub fn save(db: &mut Db, req: &SaveRequest, probe: &dyn Fn(&str) -> Probe, live_in: &dyn Fn(&str) -> bool) -> Result<Result<BinderId, Refusal>> {
    let now = db.now_ms();
    let tx = db.conn().transaction()?;
    let out = save_in(&tx, req, now, probe, live_in)?;
    if out.is_ok() {
        tx.commit().context("save a binder")?;
    }
    Ok(out)
}

fn save_in(tx: &Transaction, req: &SaveRequest, now: i64, probe: &dyn Fn(&str) -> Probe, live_in: &dyn Fn(&str) -> bool) -> Result<Result<BinderId, Refusal>> {
    let before: Vec<BinderRoot> = match &req.id {
        Some(id) => {
            let known = tx.query_row("SELECT 1 FROM binders WHERE id = ?1", [id], |_| Ok(())).optional()?.is_some();
            if !known {
                return Ok(Err(Refusal::Unknown));
            }
            let mut stmt = tx.prepare("SELECT path, path_key FROM binder_roots WHERE binder_id = ?1 ORDER BY position")?;
            stmt.query_map([id], |r| Ok(BinderRoot { path: r.get(0)?, key: r.get(1)? }))?.collect::<rusqlite::Result<_>>()?
        }
        None => Vec::new(),
    };
    // The folders asked for, tidied, each once (the first spelling wins).
    let mut roots: Vec<BinderRoot> = Vec::new();
    for p in &req.roots {
        let Some(r) = BinderRoot::new(p) else { return Ok(Err(Refusal::NotAFolder { path: p.clone() })) };
        if !roots.iter().any(|x| x.key == r.key) {
            // A folder it already had keeps its spelling.
            roots.push(before.iter().find(|b| b.key == r.key).cloned().unwrap_or(r));
        }
    }
    if let Some(p) = &req.primary {
        let Some(k) = record::root_key(p) else { return Ok(Err(Refusal::NotAFolder { path: p.clone() })) };
        let Some(i) = roots.iter().position(|r| r.key == k) else { return Ok(Err(Refusal::NotAFolder { path: p.clone() })) };
        let r = roots.remove(i);
        roots.insert(0, r);
    }
    if roots.is_empty() {
        return Ok(Err(Refusal::Empty));
    }
    if roots.len() > MAX_ROOTS {
        return Ok(Err(Refusal::TooMany));
    }
    if req.id.is_none() && count(tx)? >= MAX_BINDERS {
        return Ok(Err(Refusal::TooMany));
    }
    for gone in before.iter().filter(|b| !roots.iter().any(|r| r.key == b.key)) {
        if live_in(&gone.key) {
            return Ok(Err(Refusal::LiveTab { path: Some(gone.path.clone()) }));
        }
    }
    let mine = req.id.as_deref();
    let mut taken: Vec<(BinderRoot, BinderId)> = Vec::new();
    for r in roots.iter().filter(|r| !before.iter().any(|b| b.key == r.key)) {
        match probe(&r.path) {
            Probe::Folder => {}
            Probe::NotAFolder => return Ok(Err(Refusal::NotAFolder { path: r.path.clone() })),
            Probe::Missing => return Ok(Err(Refusal::Missing { path: r.path.clone() })),
        }
        if let Some(by) = owner_of(tx, &r.key)?.filter(|by| Some(by.as_str()) != mine) {
            // An implicit binder is nothing but the folder it was made for (a tab was opened
            // there): adding that folder to a project takes it without asking (Task 4).
            let explicit: bool = tx.query_row("SELECT explicit FROM binders WHERE id = ?1", [&by], |r| r.get(0))?;
            if !req.take && explicit {
                return Ok(Err(Refusal::Taken { path: r.path.clone(), by }));
            }
            taken.push((r.clone(), by));
        }
    }
    let id = match mine {
        Some(id) => {
            if let Some(n) = &req.name {
                tx.execute("UPDATE binders SET name = ?2 WHERE id = ?1", params![id, clean_name(n)])?;
            }
            tx.execute("UPDATE binders SET explicit = 1 WHERE id = ?1", [id])?;
            id.to_owned()
        }
        None => {
            let id = uuid::Uuid::new_v4().to_string();
            let position = next_position(tx)?;
            tx.execute(
                "INSERT INTO binders (id, name, explicit, open, position, created_at, last_opened_at) VALUES (?1, ?2, 1, 1, ?3, ?4, ?4)",
                params![id, req.name.as_deref().and_then(clean_name), position, now],
            )?;
            id
        }
    };
    // "Move it here": each folder leaves its binder; one left with none goes, its tabs with it.
    for (r, by) in &taken {
        tx.execute("DELETE FROM binder_roots WHERE path_key = ?1", [&r.key])?;
        let left: i64 = tx.query_row("SELECT count(*) FROM binder_roots WHERE binder_id = ?1", [by], |r| r.get(0))?;
        if left == 0 {
            tx.execute("UPDATE tabs SET binder_id = ?2 WHERE binder_id = ?1", params![by, id])?;
            tx.execute("DELETE FROM binders WHERE id = ?1", [by])?;
        } else {
            // Its other roots keep their order, from 0.
            let mut stmt = tx.prepare("SELECT path, path_key FROM binder_roots WHERE binder_id = ?1 ORDER BY position")?;
            let rest: Vec<BinderRoot> = stmt.query_map([by], |r| Ok(BinderRoot { path: r.get(0)?, key: r.get(1)? }))?.collect::<rusqlite::Result<_>>()?;
            write_roots(tx, by, &rest)?;
        }
    }
    write_roots(tx, &id, &roots)?;
    Ok(Ok(id))
}

/// The implicit binder of folder `folder` (PB3's rule 4): the one whose root it is, else a new
/// one of that folder alone. At [`MAX_BINDERS`], an implicit binder with no tab and that `in_use`
/// doesn't name (no live session) makes room, the least recently opened first; if none can, the
/// folder gets no binder (`too_many`).
pub fn implicit(db: &mut Db, folder: &str, in_use: &dyn Fn(&str) -> bool) -> Result<Result<BinderId, Refusal>> {
    let Some(root) = BinderRoot::new(folder) else { return Ok(Err(Refusal::NotAFolder { path: folder.to_owned() })) };
    let now = db.now_ms();
    let tx = db.conn().transaction()?;
    if let Some(id) = owner_of(&tx, &root.key)? {
        return Ok(Ok(id));
    }
    if count(&tx)? >= MAX_BINDERS {
        let spare: Vec<String> = {
            let mut stmt = tx.prepare(
                "SELECT id FROM binders WHERE NOT explicit AND id NOT IN (SELECT binder_id FROM tabs WHERE binder_id IS NOT NULL)
                 ORDER BY coalesce(last_opened_at, created_at), created_at, id",
            )?;
            stmt.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
        };
        let Some(spare) = spare.into_iter().find(|id| !in_use(id)) else { return Ok(Err(Refusal::TooMany)) };
        tx.execute("DELETE FROM binders WHERE id = ?1", [&spare])?;
    }
    let id = uuid::Uuid::new_v4().to_string();
    let position = next_position(&tx)?;
    tx.execute("INSERT INTO binders (id, explicit, open, position, created_at, last_opened_at) VALUES (?1, 0, 1, ?2, ?3, ?3)", params![id, position, now])?;
    write_roots(&tx, &id, std::slice::from_ref(&root))?;
    tx.commit().context("make an implicit binder")?;
    Ok(Ok(id))
}

/// Opens or closes binder `id` (PB7). Closing makes it explicit (PB1); opening puts it last among
/// the open ones and stamps the time.
pub fn set_open(db: &mut Db, id: &str, open: bool) -> Result<Result<(), Refusal>> {
    let now = db.now_ms();
    let tx = db.conn().transaction()?;
    let was: Option<bool> = tx.query_row("SELECT open FROM binders WHERE id = ?1", [id], |r| r.get(0)).optional()?;
    let Some(was) = was else { return Ok(Err(Refusal::Unknown)) };
    if open && !was {
        let position = next_position(&tx)?;
        tx.execute("UPDATE binders SET open = 1, position = ?2, last_opened_at = ?3 WHERE id = ?1", params![id, position, now])?;
    } else if !open {
        tx.execute("UPDATE binders SET open = 0, explicit = 1, position = NULL WHERE id = ?1", [id])?;
    }
    tx.commit()?;
    Ok(Ok(()))
}

/// Forgets binder `id` (§2.1): its record, and its tabs' rows (every one ended). Refused while
/// one of its tabs is live: a tab row whose session is live, or a session `live` names (one in it
/// that has no tab row yet).
pub fn forget(db: &mut Db, id: &str, live: &[String]) -> Result<Result<(), Refusal>> {
    let tx = db.conn().transaction()?;
    if tx.query_row("SELECT 1 FROM binders WHERE id = ?1", [id], |_| Ok(())).optional()?.is_none() {
        return Ok(Err(Refusal::Unknown));
    }
    let live_rows: i64 = tx.query_row("SELECT count(*) FROM tabs t JOIN sessions s ON s.uuid = t.session_uuid WHERE t.binder_id = ?1 AND s.state = 'live'", [id], |r| r.get(0))?;
    if live_rows > 0 || !live.is_empty() {
        return Ok(Err(Refusal::LiveTab { path: None }));
    }
    tx.execute("DELETE FROM tabs WHERE binder_id = ?1", [id])?;
    tx.execute("DELETE FROM binders WHERE id = ?1", [id])?;
    tx.commit().context("forget a binder")?;
    Ok(Ok(()))
}

/// Session `uuid`'s tabs are in binder `binder` (PB3's rule 1: opened from it, or moved to it), or
/// in none (`None`). Every client's row of it.
pub fn set_tab_binder(db: &mut Db, uuid: &str, binder: Option<&str>) -> Result<()> {
    db.conn().execute("UPDATE tabs SET binder_id = ?2 WHERE session_uuid = ?1", params![uuid, binder]).context("move a tab")?;
    Ok(())
}

/// The tabs of sessions `uuids` that have no binder of their own get `binder` (a binder being
/// closed: its tabs keep it, PB3's rule 1). A tab moved elsewhere keeps where it was moved.
pub fn pin_tabs(db: &mut Db, binder: &str, uuids: &[String]) -> Result<()> {
    let tx = db.conn().transaction()?;
    for u in uuids {
        tx.execute("UPDATE tabs SET binder_id = ?1 WHERE session_uuid = ?2 AND binder_id IS NULL", params![binder, u])?;
    }
    tx.commit().context("keep a closed binder's tabs")?;
    Ok(())
}

/// Each tab's own binder, by session key (the rows that have one).
pub fn tab_binders(db: &mut Db) -> Result<HashMap<String, BinderId>> {
    let mut stmt = db.conn().prepare("SELECT DISTINCT session_uuid, binder_id FROM tabs WHERE binder_id IS NOT NULL")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// `client`'s tabs' binders, by session key, before its tabs are written again
/// (`records::save_layout`, which deletes and rewrites them).
pub(crate) fn tab_binders_of(tx: &Transaction, client: &str) -> Result<HashMap<String, BinderId>> {
    let mut stmt = tx.prepare("SELECT session_uuid, binder_id FROM tabs WHERE client = ?1 AND binder_id IS NOT NULL")?;
    let rows = stmt.query_map([client], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// After `records::save_layout` wrote `client`'s tabs again: each keeps the binder it had.
pub(crate) fn keep_tab_binders(tx: &Transaction, client: &str, had: &HashMap<String, BinderId>) -> Result<()> {
    for (uuid, binder) in had {
        tx.execute("UPDATE tabs SET binder_id = ?3 WHERE client = ?1 AND session_uuid = ?2", params![client, uuid, binder])?;
    }
    Ok(())
}

/// A closed binder's tab row, kept by the supervisor while the client saves its tabs without it.
pub(crate) struct ClosedRow {
    session_uuid: String,
    project_id: Option<i64>,
    label_sealed: Option<Vec<u8>>,
    binder_id: String,
}

/// `client`'s tab rows in closed binders, in their order, before its tabs are written again: the
/// desktop's `save_layout` lists no closed binder's tabs (they are not shown), and the reopen
/// (`binder_state`) needs them.
pub(crate) fn closed_rows_of(tx: &Transaction, client: &str) -> Result<Vec<ClosedRow>> {
    let mut stmt = tx.prepare(
        "SELECT t.session_uuid, t.project_id, t.label_sealed, t.binder_id FROM tabs t JOIN binders b ON b.id = t.binder_id
         WHERE t.client = ?1 AND NOT b.open ORDER BY t.position",
    )?;
    let rows = stmt.query_map([client], |r| Ok(ClosedRow { session_uuid: r.get(0)?, project_id: r.get(1)?, label_sealed: r.get(2)?, binder_id: r.get(3)? }))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// After `records::save_layout` wrote `client`'s tabs again: each closed binder's row it left out is
/// written back after them, in its order (a row it listed is the client's, as written).
pub(crate) fn keep_closed_rows(tx: &Transaction, client: &str, rows: &[ClosedRow]) -> Result<()> {
    for r in rows {
        let listed = tx.query_row("SELECT 1 FROM tabs WHERE client = ?1 AND session_uuid = ?2", params![client, r.session_uuid], |_| Ok(())).optional()?.is_some();
        if listed {
            continue;
        }
        tx.execute(
            "INSERT INTO tabs (client, position, session_uuid, project_id, label_sealed, binder_id)
             SELECT ?1, (SELECT coalesce(max(position) + 1, 0) FROM tabs WHERE client = ?1), uuid, ?3, ?4, ?5 FROM sessions WHERE uuid = ?2",
            params![client, r.session_uuid, r.project_id, r.label_sealed, r.binder_id],
        )?;
    }
    Ok(())
}

/// The first open after migration 0007 (its [`FILL_MARK`] still set): one implicit binder per
/// project that has a tab, in the tabs' order (each project's first tab), up to
/// [`record::MAX_BINDERS`]; each of those tabs gets its binder. Two projects whose folders are one
/// folder (`C:\a` and `c:\A\`) are one binder. The mark goes in the same transaction, so this runs
/// once. Returns how many binders it made.
pub fn fill_pending(conn: &mut Connection, now: i64) -> Result<usize> {
    let tx = conn.transaction()?;
    let marked = tx.query_row("SELECT 1 FROM settings WHERE key = ?1", [FILL_MARK], |_| Ok(())).optional()?.is_some();
    if !marked {
        return Ok(0);
    }
    let projects: Vec<(i64, String)> = {
        let mut stmt = tx.prepare(
            "SELECT p.id, p.path FROM projects p JOIN tabs t ON t.project_id = p.id
             GROUP BY p.id ORDER BY min(t.position), p.id",
        )?;
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?
    };
    let mut made = 0;
    for (project, path) in projects {
        let Some(root) = BinderRoot::new(&path) else { continue };
        let id = match owner_of(&tx, &root.key)? {
            Some(id) => id,
            None if count(&tx)? < MAX_BINDERS => {
                let id = uuid::Uuid::new_v4().to_string();
                tx.execute("INSERT INTO binders (id, explicit, open, position, created_at) VALUES (?1, 0, 1, ?2, ?3)", params![id, made as u32, now])?;
                write_roots(&tx, &id, std::slice::from_ref(&root))?;
                made += 1;
                id
            }
            None => continue,
        };
        tx.execute("UPDATE tabs SET binder_id = ?2 WHERE project_id = ?1 AND binder_id IS NULL", params![project, id])?;
    }
    tx.execute("DELETE FROM settings WHERE key = ?1", [FILL_MARK])?;
    tx.commit().context("fill the binders from the projects")?;
    Ok(made)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::state::{Clock, db};

    const T: i64 = 1_764_072_000_000;
    const UUIDS: [&str; 5] = ["0b6f2c1e-8d1a-4c3e-9f00-1234567890ab", "f47ac10b-58cc-4372-a567-0e02b2c3d479", "0f0e0d0c-0b0a-4908-8706-050403020100", "9d2c2a51-2f3e-4b8e-9d7a-2c6d1a0e5f11", "1a2b3c4d-5e6f-4a1b-8c2d-3e4f5a6b7c8d"];

    fn clock() -> Clock {
        Arc::new(|| T)
    }

    fn open(dir: &std::path::Path) -> Db {
        Db::open(dir, clock()).unwrap().0
    }

    fn folders(_: &str) -> Probe {
        Probe::Folder
    }

    fn nothing_live(_: &str) -> bool {
        false
    }

    fn new(db: &mut Db, roots: &[&str]) -> Result<BinderId, Refusal> {
        save(db, &SaveRequest { roots: roots.iter().map(|s| s.to_string()).collect(), ..SaveRequest::default() }, &folders, &nothing_live).unwrap()
    }

    fn keys(b: &Binder) -> Vec<&str> {
        b.roots.iter().map(|r| r.path.as_str()).collect()
    }

    /// A session row, `state` as given, and its tab at `position` in `project` (or none).
    fn tab(db: &mut Db, uuid: &str, state: &str, position: u32, project: Option<&str>) {
        let c = db.conn();
        if let Some(p) = project {
            c.execute("INSERT INTO projects (path, created_at) VALUES (?1, 0) ON CONFLICT(path) DO NOTHING", [p]).unwrap();
        }
        c.execute("INSERT INTO sessions (uuid, run_id, program, cols, rows, state, created_at) VALUES (?1, 'run-1', 'shell', 80, 24, ?2, 0)", params![uuid, state]).unwrap();
        c.execute("INSERT INTO tabs (client, position, session_uuid, project_id) VALUES ('desktop', ?1, ?2, (SELECT id FROM projects WHERE path = ?3))", params![position, uuid, project]).unwrap();
    }

    fn binder_of(db: &mut Db, uuid: &str) -> Option<String> {
        db.conn().query_row("SELECT binder_id FROM tabs WHERE session_uuid = ?1", [uuid], |r| r.get(0)).unwrap()
    }

    #[test]
    fn a_new_file_has_the_tables_and_no_binder() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = open(dir.path());
        assert_eq!(list(&mut db).unwrap(), []);
        let mark: Option<String> = db.conn().query_row("SELECT value FROM settings WHERE key = ?1", [FILL_MARK], |r| r.get(0)).optional().unwrap();
        assert_eq!(mark, None, "the fill ran at the open and took its mark");
        let cols: Vec<String> = db.conn().prepare("SELECT name FROM pragma_table_info('tabs')").unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
        assert!(cols.iter().any(|c| c == "binder_id"), "{cols:?}");
    }

    /// An older file (schema 5) with 3 projects and 5 tabs: the first open fills 3 implicit
    /// binders in the tabs' order (not the projects' ids), and each tab gets its own.
    #[test]
    fn an_older_file_fills_one_implicit_binder_per_project_in_the_tabs_order() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(db::FILE);
        {
            let (mut old, _) = Db::open_path(&path, clock(), Arc::new(crate::state::seal::Dpapi), &db::MIGRATIONS[..5]).unwrap();
            // Project ids in one order (api, web, notes), tabs in another (notes, web, api).
            for p in [r"C:\Work\Shop\api", r"C:\Work\Shop\web", r"C:\Notes"] {
                old.conn().execute("INSERT INTO projects (path, created_at) VALUES (?1, 0)", [p]).unwrap();
            }
            tab(&mut old, UUIDS[0], "exited", 0, Some(r"C:\Notes"));
            tab(&mut old, UUIDS[1], "exited", 1, Some(r"C:\Work\Shop\web"));
            tab(&mut old, UUIDS[2], "exited", 2, Some(r"C:\Work\Shop\api"));
            tab(&mut old, UUIDS[3], "exited", 3, Some(r"C:\Notes"));
            tab(&mut old, UUIDS[4], "exited", 4, None);
            // A project with no tab gets no binder.
            old.conn().execute(r"INSERT INTO projects (path, created_at) VALUES ('C:\Empty', 0)", []).unwrap();
        }
        let (mut db, opened) = Db::open_path(&path, clock(), Arc::new(crate::state::seal::Dpapi), db::MIGRATIONS).unwrap();
        assert_eq!(opened.migrated_from, Some(5));
        let all = list(&mut db).unwrap();
        assert_eq!(all.iter().map(|b| (keys(b), b.explicit, b.open, b.position)).collect::<Vec<_>>(), [
            (vec![r"C:\Notes"], false, true, Some(0)),
            (vec![r"C:\Work\Shop\web"], false, true, Some(1)),
            (vec![r"C:\Work\Shop\api"], false, true, Some(2)),
        ]);
        assert!(all.iter().all(|b| b.name.is_none() && b.created_at == T));
        let ids: Vec<&str> = all.iter().map(|b| b.id.as_str()).collect();
        let got: Vec<Option<String>> = UUIDS.iter().map(|u| binder_of(&mut db, u)).collect();
        assert_eq!(got, [Some(ids[0].into()), Some(ids[1].into()), Some(ids[2].into()), Some(ids[0].into()), None]);
        drop(db);
        // The fill runs once: a second open makes nothing more, even with a tab left without one.
        let (mut db, _) = Db::open_path(&path, clock(), Arc::new(crate::state::seal::Dpapi), db::MIGRATIONS).unwrap();
        db.conn().execute("UPDATE tabs SET binder_id = NULL WHERE session_uuid = ?1", [UUIDS[3]]).unwrap();
        assert_eq!(fill_pending(db.conn(), T).unwrap(), 0);
        assert_eq!(list(&mut db).unwrap().len(), 3);
        assert_eq!(binder_of(&mut db, UUIDS[3]), None);
    }

    /// Two project rows that are one folder (`projects.path` is compared as text) fill one binder.
    #[test]
    fn two_spellings_of_one_project_fill_one_binder() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = open(dir.path());
        tab(&mut db, UUIDS[0], "exited", 0, Some(r"C:\Work\App"));
        tab(&mut db, UUIDS[1], "exited", 1, Some(r"c:/work/APP/"));
        db.conn().execute("INSERT INTO settings (key, value) VALUES (?1, 'pending')", [FILL_MARK]).unwrap();
        assert_eq!(fill_pending(db.conn(), T).unwrap(), 1);
        let all = list(&mut db).unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!((binder_of(&mut db, UUIDS[0]), binder_of(&mut db, UUIDS[1])), (Some(all[0].id.clone()), Some(all[0].id.clone())));
    }

    /// PB4: a folder that is another binder's root, however spelled, is refused and names that
    /// binder; with `take` it moves, and a binder left with no folder goes, its tabs with the folder.
    #[test]
    fn a_root_taken_is_refused_naming_its_binder_and_then_moved() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = open(dir.path());
        let shop = new(&mut db, &[r"C:\Work\Shop\api", r"C:\Work\Shop\web"]).unwrap();
        let notes = new(&mut db, &[r"C:\Notes"]).unwrap();
        tab(&mut db, UUIDS[0], "exited", 0, None);
        set_tab_binder(&mut db, UUIDS[0], Some(&notes)).unwrap();
        let ask = |roots: &[&str], take: bool| SaveRequest { id: Some(notes.clone()), roots: roots.iter().map(|s| s.to_string()).collect(), take, ..SaveRequest::default() };
        let refused = save(&mut db, &ask(&[r"C:\Notes", r"c:/work/shop/WEB/"], false), &folders, &nothing_live).unwrap();
        assert_eq!(refused, Err(Refusal::Taken { path: r"c:\work\shop\WEB".into(), by: shop.clone() }));
        assert_eq!(keys(&get(&mut db, &shop).unwrap().unwrap()), [r"C:\Work\Shop\api", r"C:\Work\Shop\web"], "a refusal changed something");
        // A nested folder is not taken: the innermost root wins at membership.
        assert!(save(&mut db, &ask(&[r"C:\Notes", r"C:\Work\Shop\api\docs"], false), &folders, &nothing_live).unwrap().is_ok());
        // Move it here: it leaves Shop, which keeps its other folder.
        assert_eq!(save(&mut db, &ask(&[r"C:\Notes", r"c:/work/shop/WEB/"], true), &folders, &nothing_live).unwrap(), Ok(notes.clone()));
        assert_eq!(keys(&get(&mut db, &shop).unwrap().unwrap()), [r"C:\Work\Shop\api"]);
        assert_eq!(keys(&get(&mut db, &notes).unwrap().unwrap()), [r"C:\Notes", r"c:\work\shop\WEB"]);
        // A binder whose last folder moves goes, and its tabs move with the folder.
        tab(&mut db, UUIDS[1], "exited", 1, None);
        set_tab_binder(&mut db, UUIDS[1], Some(&shop)).unwrap();
        assert_eq!(save(&mut db, &ask(&[r"C:\Notes", r"C:\Work\Shop\api"], true), &folders, &nothing_live).unwrap(), Ok(notes.clone()));
        assert_eq!(get(&mut db, &shop).unwrap(), None);
        assert_eq!(binder_of(&mut db, UUIDS[1]), Some(notes.clone()));
        assert_eq!(binder_of(&mut db, UUIDS[0]), Some(notes));
    }

    /// An implicit binder (a folder a tab was opened in) is taken without asking: adding its folder
    /// to a project moves the folder and its tabs, and the implicit binder goes.
    #[test]
    fn an_implicit_binders_folder_is_taken_without_asking() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = open(dir.path());
        let notes = implicit(&mut db, r"C:\Notes", &nothing_live).unwrap().unwrap();
        tab(&mut db, UUIDS[0], "exited", 0, None);
        set_tab_binder(&mut db, UUIDS[0], Some(&notes)).unwrap();
        let shop = new(&mut db, &[r"C:\Shop", r"c:\notes"]).unwrap();
        assert_eq!(keys(&get(&mut db, &shop).unwrap().unwrap()), [r"C:\Shop", r"c:\notes"], "spelled as the request has it");
        assert_eq!(get(&mut db, &notes).unwrap(), None);
        assert_eq!(binder_of(&mut db, UUIDS[0]), Some(shop));
    }

    #[test]
    fn sixteen_roots_are_kept_and_a_seventeenth_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = open(dir.path());
        let roots: Vec<String> = (0..17).map(|i| format!(r"C:\Work\r{i:02}")).collect();
        let req = |n: usize| SaveRequest { roots: roots[..n].to_vec(), ..SaveRequest::default() };
        let id = save(&mut db, &req(16), &folders, &nothing_live).unwrap().unwrap();
        assert_eq!(get(&mut db, &id).unwrap().unwrap().roots.len(), 16);
        assert_eq!(save(&mut db, &SaveRequest { id: Some(id.clone()), ..req(17) }, &folders, &nothing_live).unwrap(), Err(Refusal::TooMany));
        assert_eq!(get(&mut db, &id).unwrap().unwrap().roots.len(), 16, "the refusal changed the binder");
        // One folder spelled twice is one root.
        let twice = SaveRequest { roots: vec![r"C:\Work\x".into(), r"c:\work\X\".into()], ..SaveRequest::default() };
        let once = save(&mut db, &twice, &folders, &nothing_live).unwrap().unwrap();
        assert_eq!(get(&mut db, &once).unwrap().unwrap().roots.len(), 1);
    }

    #[test]
    fn sixty_four_binders_are_kept_and_a_sixty_fifth_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = open(dir.path());
        for i in 0..MAX_BINDERS {
            new(&mut db, &[&format!(r"C:\b{i}")]).unwrap();
        }
        assert_eq!(new(&mut db, &[r"C:\one-more"]), Err(Refusal::TooMany));
        // Implicit binders past the cap make room only by an unused implicit one: none here.
        assert_eq!(implicit(&mut db, r"C:\seen", &nothing_live).unwrap(), Err(Refusal::TooMany));
        assert_eq!(list(&mut db).unwrap().len(), MAX_BINDERS);
    }

    #[test]
    fn an_implicit_binder_is_its_folders_own_and_room_is_made_by_an_unused_one() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = open(dir.path());
        let a = implicit(&mut db, r"C:\Work\App", &nothing_live).unwrap().unwrap();
        assert_eq!(implicit(&mut db, r"c:/work/app", &nothing_live).unwrap(), Ok(a.clone()), "the same folder");
        let b = get(&mut db, &a).unwrap().unwrap();
        assert_eq!((b.explicit, b.open, keys(&b)), (false, true, vec![r"C:\Work\App"]));
        for i in 1..MAX_BINDERS {
            new(&mut db, &[&format!(r"C:\b{i}")]).unwrap();
        }
        // A live session in it: it stays, and nothing else can go.
        let live_a = |id: &str| id == a;
        assert_eq!(implicit(&mut db, r"C:\seen", &live_a).unwrap(), Err(Refusal::TooMany));
        let seen = implicit(&mut db, r"C:\seen", &nothing_live).unwrap().unwrap();
        assert_eq!(get(&mut db, &a).unwrap(), None, "the unused implicit binder made room");
        assert!(get(&mut db, &seen).unwrap().is_some());
    }

    #[test]
    fn a_folder_that_is_missing_or_a_file_or_relative_is_refused_and_a_kept_one_stays() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = open(dir.path());
        let probe_of = |p: &str| match p {
            r"C:\gone" => Probe::Missing,
            r"C:\file.txt" => Probe::NotAFolder,
            _ => Probe::Folder,
        };
        let req = |roots: &[&str]| SaveRequest { roots: roots.iter().map(|s| s.to_string()).collect(), ..SaveRequest::default() };
        assert_eq!(save(&mut db, &req(&[r"C:\gone"]), &probe_of, &nothing_live).unwrap(), Err(Refusal::Missing { path: r"C:\gone".into() }));
        assert_eq!(save(&mut db, &req(&[r"C:\file.txt"]), &probe_of, &nothing_live).unwrap(), Err(Refusal::NotAFolder { path: r"C:\file.txt".into() }));
        assert_eq!(save(&mut db, &req(&["relative"]), &probe_of, &nothing_live).unwrap(), Err(Refusal::NotAFolder { path: "relative".into() }));
        assert_eq!(save(&mut db, &req(&[]), &probe_of, &nothing_live).unwrap(), Err(Refusal::Empty));
        assert_eq!(list(&mut db).unwrap(), [], "a refusal kept a binder");
        // A folder the binder already has is kept when it is gone now (it shows Missing).
        let id = save(&mut db, &req(&[r"C:\Work"]), &probe_of, &nothing_live).unwrap().unwrap();
        let gone_now = |_: &str| Probe::Missing;
        let again = SaveRequest { id: Some(id.clone()), name: Some("  Shop\u{7}  ".into()), ..req(&[r"C:\Work"]) };
        assert_eq!(save(&mut db, &again, &gone_now, &nothing_live).unwrap(), Ok(id.clone()));
        let b = get(&mut db, &id).unwrap().unwrap();
        assert_eq!((b.name.as_deref(), b.explicit), (Some("Shop"), true));
        // An unknown id.
        assert_eq!(save(&mut db, &SaveRequest { id: Some("nope".into()), ..req(&[r"C:\Work"]) }, &probe_of, &nothing_live).unwrap(), Err(Refusal::Unknown));
    }

    #[test]
    fn the_primary_goes_first_and_a_folder_with_a_live_tab_is_not_removed() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = open(dir.path());
        let id = new(&mut db, &[r"C:\a", r"C:\b", r"C:\c"]).unwrap();
        let req = SaveRequest { id: Some(id.clone()), roots: vec![r"C:\a".into(), r"C:\b".into(), r"C:\c".into()], primary: Some(r"c:\C".into()), ..SaveRequest::default() };
        save(&mut db, &req, &folders, &nothing_live).unwrap().unwrap();
        assert_eq!(keys(&get(&mut db, &id).unwrap().unwrap()), [r"C:\c", r"C:\a", r"C:\b"]);
        let live_b = |k: &str| k == record::root_key(r"C:\b").unwrap();
        let drop_b = SaveRequest { id: Some(id.clone()), roots: vec![r"C:\c".into(), r"C:\a".into()], ..SaveRequest::default() };
        assert_eq!(save(&mut db, &drop_b, &folders, &live_b).unwrap(), Err(Refusal::LiveTab { path: Some(r"C:\b".into()) }));
        let drop_a = SaveRequest { id: Some(id.clone()), roots: vec![r"C:\c".into(), r"C:\b".into()], ..SaveRequest::default() };
        assert!(save(&mut db, &drop_a, &folders, &live_b).unwrap().is_ok(), "another folder's live tab");
        assert_eq!(keys(&get(&mut db, &id).unwrap().unwrap()), [r"C:\c", r"C:\b"]);
    }

    /// Forget is refused while a tab of the binder is live (its row stays), and otherwise takes
    /// the record and its ended tabs' rows.
    #[test]
    fn forget_is_refused_with_a_live_tab_and_takes_the_record_and_its_ended_tabs_otherwise() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = open(dir.path());
        let shop = new(&mut db, &[r"C:\Shop"]).unwrap();
        let other = new(&mut db, &[r"C:\Other"]).unwrap();
        tab(&mut db, UUIDS[0], "live", 0, None);
        tab(&mut db, UUIDS[1], "exited", 1, None);
        tab(&mut db, UUIDS[2], "exited", 2, None);
        set_tab_binder(&mut db, UUIDS[0], Some(&shop)).unwrap();
        set_tab_binder(&mut db, UUIDS[1], Some(&shop)).unwrap();
        set_tab_binder(&mut db, UUIDS[2], Some(&other)).unwrap();
        assert_eq!(forget(&mut db, &shop, &[]).unwrap(), Err(Refusal::LiveTab { path: None }));
        assert_eq!((binder_of(&mut db, UUIDS[0]), binder_of(&mut db, UUIDS[1])), (Some(shop.clone()), Some(shop.clone())), "a refused forget changed a tab");
        assert!(get(&mut db, &shop).unwrap().is_some());
        // A live session in it with no tab row yet refuses it too.
        db.conn().execute("UPDATE sessions SET state = 'exited' WHERE uuid = ?1", [UUIDS[0]]).unwrap();
        assert_eq!(forget(&mut db, &shop, &["4b9b1f9e-0000-4000-8000-000000000000".into()]).unwrap(), Err(Refusal::LiveTab { path: None }));
        assert_eq!(forget(&mut db, &shop, &[]).unwrap(), Ok(()));
        assert_eq!(get(&mut db, &shop).unwrap(), None);
        let tabs: Vec<String> = db.conn().prepare("SELECT session_uuid FROM tabs ORDER BY position").unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
        assert_eq!(tabs, [UUIDS[2]], "only the other binder's tab is left");
        let roots: i64 = db.conn().query_row("SELECT count(*) FROM binder_roots WHERE binder_id = ?1", [&shop], |r| r.get(0)).unwrap();
        assert_eq!(roots, 0);
        assert_eq!(forget(&mut db, &shop, &[]).unwrap(), Err(Refusal::Unknown));
    }

    #[test]
    fn closing_makes_a_binder_explicit_and_reopening_puts_it_last() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = open(dir.path());
        let a = implicit(&mut db, r"C:\a", &nothing_live).unwrap().unwrap();
        let b = implicit(&mut db, r"C:\b", &nothing_live).unwrap().unwrap();
        set_open(&mut db, &a, false).unwrap().unwrap();
        let all = list(&mut db).unwrap();
        assert_eq!(all.iter().map(|x| (x.id.as_str(), x.open, x.explicit)).collect::<Vec<_>>(), [(b.as_str(), true, false), (a.as_str(), false, true)]);
        set_open(&mut db, &a, true).unwrap().unwrap();
        let all = list(&mut db).unwrap();
        assert_eq!(all.iter().map(|x| (x.id.as_str(), x.position)).collect::<Vec<_>>(), [(b.as_str(), Some(1)), (a.as_str(), Some(2))]);
        assert_eq!(set_open(&mut db, "nope", true).unwrap(), Err(Refusal::Unknown));
    }

    /// A closed binder's tabs outlive a layout save that leaves them out (the desktop lists only the
    /// open binders' tabs), after the listed ones and in their order; an open binder's unlisted tab
    /// goes, as before; a closed binder's tab the client does list is the client's row.
    #[test]
    fn a_closed_binders_tabs_outlive_a_layout_save_without_them() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = open(dir.path());
        let shop = new(&mut db, &[r"C:\Shop"]).unwrap();
        let notes = new(&mut db, &[r"C:\Notes"]).unwrap();
        for (i, u) in UUIDS[..4].iter().enumerate() {
            tab(&mut db, u, "exited", i as u32, None);
        }
        for (u, b) in [(UUIDS[0], &shop), (UUIDS[1], &shop), (UUIDS[2], &notes), (UUIDS[3], &notes)] {
            set_tab_binder(&mut db, u, Some(b)).unwrap();
        }
        set_open(&mut db, &shop, false).unwrap().unwrap();
        let t = |u: &str, p| kaava_ipc::TabRecord { position: p, session_key: u.into(), project: None };
        let rows = |db: &mut Db| -> Vec<(u32, String, Option<String>)> {
            db.conn().prepare("SELECT position, session_uuid, binder_id FROM tabs WHERE client = 'desktop' ORDER BY position").unwrap().query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap().map(Result::unwrap).collect()
        };
        // Notes's second tab is closed by the user (left out); Shop's two are not shown (left out).
        crate::state::records::save_layout(&mut db, "desktop", &[t(UUIDS[2], 0)], &serde_json::json!({})).unwrap();
        assert_eq!(rows(&mut db), [(0, UUIDS[2].into(), Some(notes.clone())), (1, UUIDS[0].into(), Some(shop.clone())), (2, UUIDS[1].into(), Some(shop.clone()))]);
        // Listed again (reopened): the client's rows, each once.
        crate::state::records::save_layout(&mut db, "desktop", &[t(UUIDS[1], 0), t(UUIDS[2], 1)], &serde_json::json!({})).unwrap();
        assert_eq!(rows(&mut db), [(0, UUIDS[1].into(), Some(shop.clone())), (1, UUIDS[2].into(), Some(notes.clone())), (2, UUIDS[0].into(), Some(shop))]);
    }

    /// A tab's binder outlives the client's next save of its tabs (which rewrites the rows).
    #[test]
    fn a_tabs_binder_outlives_a_layout_save() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = open(dir.path());
        let shop = new(&mut db, &[r"C:\Shop"]).unwrap();
        tab(&mut db, UUIDS[0], "live", 0, None);
        set_tab_binder(&mut db, UUIDS[0], Some(&shop)).unwrap();
        let t = |p| kaava_ipc::TabRecord { position: p, session_key: UUIDS[0].into(), project: None };
        crate::state::records::save_layout(&mut db, "desktop", &[t(3)], &serde_json::json!({})).unwrap();
        assert_eq!(binder_of(&mut db, UUIDS[0]), Some(shop.clone()));
        assert_eq!(tab_binders(&mut db).unwrap(), HashMap::from([(UUIDS[0].to_owned(), shop)]));
    }
}
