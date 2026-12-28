//! Whether what is saved can be written (2026-12-28: a full or read-only disk was in the log only, and
//! the user learned of it at the next start). The windows are told once when it can't, and once when it
//! can again ([`ServerMsg::Saving`]).
use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex, Weak},
};

use anyhow::Result;
use kaava_ipc::{SaveTrouble, ServerMsg};

use crate::backlog::Backlog;

#[derive(Default)]
struct Now {
    /// What could not be written, each until it is.
    failed: BTreeSet<&'static str>,
    trouble: Option<SaveTrouble>,
    windows: Vec<Weak<Backlog>>,
}

#[derive(Default)]
pub struct Saving(Mutex<Now>);

impl Saving {
    /// `window` hears of it from now on, at once if it can't be written now.
    pub fn watch(&self, window: &Arc<Backlog>) {
        let mut n = self.0.lock().unwrap_or_else(|e| e.into_inner());
        n.windows.retain(|w| w.strong_count() > 0);
        if n.windows.iter().any(|w| std::ptr::eq(w.as_ptr(), Arc::as_ptr(window))) {
            return;
        }
        n.windows.push(Arc::downgrade(window));
        if n.trouble.is_some() {
            window.send(ServerMsg::Saving { trouble: n.trouble });
        }
    }

    /// `what` was saved, or not. A failure that is not the disk's (a refused value, a file locked for a
    /// moment) is only logged.
    pub fn note(&self, what: &'static str, r: &Result<()>) {
        let trouble = match r {
            Ok(()) => None,
            Err(e) => {
                eprintln!("state.db: could not save {what}: {e:#}");
                let Some(t) = trouble(e) else { return };
                Some(t)
            }
        };
        let mut n = self.0.lock().unwrap_or_else(|e| e.into_inner());
        match trouble {
            Some(_) => _ = n.failed.insert(what),
            None => _ = n.failed.remove(what),
        }
        // Said when it begins and when all of it is over, not again for each thing not saved.
        if n.trouble.is_some() == !n.failed.is_empty() {
            return;
        }
        n.trouble = trouble;
        for w in n.windows.iter().filter_map(Weak::upgrade) {
            w.send(ServerMsg::Saving { trouble });
        }
    }
}

fn trouble(e: &anyhow::Error) -> Option<SaveTrouble> {
    use rusqlite::ErrorCode as C;
    let code = e.chain().find_map(|c| c.downcast_ref::<rusqlite::Error>()).and_then(rusqlite::Error::sqlite_error_code)?;
    match code {
        C::DiskFull => Some(SaveTrouble::DiskFull),
        C::ReadOnly | C::PermissionDenied => Some(SaveTrouble::ReadOnly),
        C::CannotOpen | C::SystemIoFailure | C::DatabaseCorrupt | C::NotADatabase => Some(SaveTrouble::Failed),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{Store, records};

    /// Must fail: a layout that could not be written was in the log only.
    #[test]
    fn the_windows_are_told_once_that_nothing_is_saved_and_once_that_it_is_again() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let window = || Arc::new(Backlog::new(1 << 20, 1));
        let (a, late) = (window(), window());
        store.saving().watch(&a);
        store.saving().watch(&a);
        let save = |words: usize| {
            let layout = serde_json::json!({ "v": "w".repeat(words) });
            store.save("the layout", move |db| records::save_layout(db, "native", &[], &layout));
        };
        let pragma = |p: &'static str| store.exec(move |db| Ok(db.conn().execute_batch(p)?)).unwrap();
        let said = |w: &Arc<Backlog>| w.write(1 << 16).into_iter().filter_map(|m| if let Ok(ServerMsg::Saving { trouble }) = serde_json::from_str(&m) { Some(trouble) } else { None }).collect::<Vec<_>>();
        save(10);
        pragma("PRAGMA max_page_count = 1;");
        assert_eq!(said(&a), [], "all is well");
        // SQLite's own "disk is full"; more of the same says nothing more.
        save(60_000);
        save(60_000);
        pragma("SELECT 1;");
        assert_eq!(said(&a), [Some(SaveTrouble::DiskFull)]);
        store.saving().watch(&late);
        assert_eq!(said(&late), [Some(SaveTrouble::DiskFull)], "one that comes later");
        // Something else is written: the layout still isn't.
        store.save("a saved screen", |_| Ok(()));
        pragma("SELECT 1;");
        assert_eq!(said(&a), []);
        pragma("PRAGMA max_page_count = 100000;");
        save(60_000);
        save(10);
        pragma("PRAGMA query_only = ON;");
        assert_eq!((said(&a), said(&late)), (vec![None], vec![None]));
        save(20);
        store.save("the layout", |_| anyhow::bail!("not the disk's doing"));
        pragma("PRAGMA query_only = OFF;");
        assert_eq!(said(&a), [Some(SaveTrouble::ReadOnly)]);
    }
}
