//! What can still be read of a damaged `state.db`, taken into the new one that [`super::db`] makes
//! beside it (it is only read here). One bad page, most often in a saved screen,
//! used to lose every tab, project and layout with it.
//!
//! - **Only what brings the tabs back** ([`TABLES`]), and the settings. Not the phones paired with this
//!   PC, nor their keys: a phone pairs again.
//! - **Row by row, from both ends:** the rows before a damaged page and those after it are kept.
//! - **Nothing half there:** a row whose session or project was not saved goes, or lets go of it, and
//!   one with a value of the wrong kind goes, so the state opens as any other does.

use std::path::Path;

use anyhow::Result;
use rusqlite::{Connection, OpenFlags, params_from_iter, types::Value};

/// The tables taken over, the ones others name first.
const TABLES: &[&str] = &[
    "keys", "settings", "secrets", "profiles", "projects", "project_profiles", "project_models", "binders", "binder_roots", "sessions", "tabs", "layouts", "windows", "agent_links", "acp_sessions",
    "missions", "reviews", "snapshots",
];

/// Whole numbers read into a smaller type, with what fits it: `state`'s readers fail their whole list on
/// one that doesn't.
const RANGES: &[(&str, &[&str], i64, i64)] = &[("tabs", &["position"], 0, u32::MAX as i64), ("windows", &["x", "y"], i32::MIN as i64, i32::MAX as i64), ("windows", &["width", "height", "dpi"], 1, u32::MAX as i64)];

/// The schema version of the damaged file at `path`, if it can still be told.
pub fn version(path: &Path) -> Option<u32> {
    read(path).ok()?.query_row("PRAGMA user_version", [], |r| r.get(0)).ok()
}

fn read(path: &Path) -> rusqlite::Result<Connection> {
    Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)
}

/// Takes the rows of `from` (a damaged file) into `into`, a new file at the same schema version. How
/// many sessions came. All of it or, on an error of the new file's, nothing.
pub fn take(from: &Path, into: &mut Connection) -> Result<usize> {
    let old = read(from)?;
    // Rows come before the ones they name, or without them: put right below, then checked again.
    into.execute_batch("PRAGMA foreign_keys = OFF;")?;
    let taken = take_all(&old, into);
    into.execute_batch("PRAGMA foreign_keys = ON;")?;
    taken
}

/// SQLite keeps any kind of value in any column, and the readers of these tables fail their whole list, or
/// the open itself, on one that is not the column's: that value goes, or its row where there must be one.
fn only_its_kinds(tx: &Connection, table: &str) -> rusqlite::Result<()> {
    let columns: Vec<(String, String, bool, bool)> = tx.prepare(&format!("PRAGMA table_info({table})"))?.query_map([], |r| Ok((r.get(1)?, r.get(2)?, r.get(3)?, r.get::<_, i64>(5)? > 0)))?.collect::<rusqlite::Result<_>>()?;
    for (c, declared, not_null, in_key) in columns {
        let kind = match declared.to_ascii_uppercase().as_str() {
            "TEXT" => "text",
            "INTEGER" => "integer",
            "BLOB" => "blob",
            _ => continue,
        };
        if not_null || in_key {
            tx.execute(&format!("DELETE FROM {table} WHERE typeof({c}) <> '{kind}'"), [])?;
        } else {
            tx.execute(&format!("UPDATE {table} SET {c} = NULL WHERE typeof({c}) NOT IN ('{kind}', 'null')"), [])?;
        }
    }
    Ok(())
}

fn take_all(old: &Connection, into: &mut Connection) -> Result<usize> {
    let tx = into.transaction()?;
    for table in TABLES {
        let columns: Vec<String> = tx.prepare(&format!("PRAGMA table_info({table})"))?.query_map([], |r| r.get(1))?.collect::<rusqlite::Result<_>>()?;
        if columns.is_empty() {
            continue; // an older schema
        }
        let put = format!("INSERT OR REPLACE INTO {table} ({}) VALUES ({})", columns.join(", "), vec!["?"; columns.len()].join(", "));
        let mut put = tx.prepare(&put)?;
        for way in ["ASC", "DESC"] {
            // Damage ends the walk, not the rescue: the other way round it is met from behind.
            let Ok(mut q) = old.prepare(&format!("SELECT {} FROM {table} NOT INDEXED ORDER BY rowid {way}", columns.join(", "))) else { break };
            let Ok(mut rows) = q.query([]) else { break };
            let whole = loop {
                match rows.next() {
                    Ok(Some(r)) => {
                        let values: rusqlite::Result<Vec<Value>> = (0..columns.len()).map(|i| r.get(i)).collect();
                        if let Ok(v) = values {
                            // A row the new file refuses is left out; a disk that takes no more ends it.
                            if let Err(e) = put.execute(params_from_iter(v))
                                && super::db::no_room(&e)
                            {
                                return Err(e.into());
                            }
                        }
                    }
                    Ok(None) => break true,
                    Err(_) => break false,
                }
            };
            if whole {
                break;
            }
        }
    }
    for table in TABLES {
        only_its_kinds(&tx, table)?;
    }
    for (table, columns, least, most) in RANGES {
        for c in *columns {
            tx.execute(&format!("DELETE FROM {table} WHERE {c} NOT BETWEEN {least} AND {most}"), [])?;
        }
    }
    tx.execute("DELETE FROM layouts WHERE NOT json_valid(json)", [])?;
    let has = |table: &str, column: &str| tx.prepare(&format!("SELECT {column} FROM {table}")).is_ok();
    for (table, column, of, id) in [("sessions", "project_id", "projects", "id"), ("tabs", "project_id", "projects", "id"), ("tabs", "binder_id", "binders", "id")] {
        if has(table, column) && has(of, id) {
            tx.execute(&format!("UPDATE {table} SET {column} = NULL WHERE {column} NOT IN (SELECT {id} FROM {of})"), [])?;
        }
    }
    let loose: Vec<(String, Option<i64>)> = tx.prepare("PRAGMA foreign_key_check")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    for (table, row) in loose {
        tx.execute(&format!("DELETE FROM {table} WHERE rowid = ?1"), [row])?;
    }
    // The projects' first binders were made long ago (migration 7 asks for them in a new file).
    if has("binders", "id") && tx.query_row("SELECT count(*) FROM binders", [], |r| r.get::<_, i64>(0))? > 0 {
        tx.execute("DELETE FROM settings WHERE key = 'binders_fill'", [])?;
    }
    let sessions: i64 = tx.query_row("SELECT count(*) FROM sessions", [], |r| r.get(0))?;
    tx.commit()?;
    Ok(sessions as usize)
}
