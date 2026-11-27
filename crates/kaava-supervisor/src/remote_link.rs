//! The Remote Control link watcher (docs/plans/2026-11-27-phone-companion.md, CP13 and §2.7).
//!
//! Claude Code draws its Remote Control link on screen as an OSC 8 hyperlink. The output scanner
//! (`vt.rs`) checks each OSC 8 link's URI against [`kaava_ipc::bridge::remote_link_matches`] as it
//! goes by (one string check per link, which Claude draws rarely) and hands the session a match.
//! [`RemoteLinks`] keeps the latest per session, says when it is new, and the link hub sends
//! `remote_link` to every `watch_links` connection. Kept sealed in `state.db` with the session's
//! row ([`save`], [`load_all`]), so an ended or lost session still offers it; Clear and expiry
//! delete it with the title. Kaava never turns Remote Control on: no link, no message.

use std::{collections::HashMap, sync::Mutex};

use anyhow::Result;
use kaava_ipc::SessionId;
use rusqlite::params;

use crate::state::{
    Db,
    expiry::COLUMN_FORMAT,
    seal::{Kind, Sealed},
};

/// Each session's latest Remote Control link, in memory.
#[derive(Debug, Default)]
pub struct RemoteLinks {
    links: Mutex<HashMap<SessionId, String>>,
}

impl RemoteLinks {
    /// Session `id` drew `url` (already of the link's shape). `true`: it is new for the session,
    /// to be sent and saved; a link drawn again is not.
    pub fn seen(&self, id: SessionId, url: &str) -> bool {
        if !kaava_ipc::bridge::remote_link_matches(url) {
            return false;
        }
        let mut links = self.links.lock().unwrap();
        if links.get(&id).is_some_and(|u| u == url) {
            return false;
        }
        links.insert(id, url.to_owned());
        true
    }

    /// Session `id`'s link, restored from `state.db` (sent to watchers as known, never saved again).
    pub fn restore(&self, id: SessionId, url: String) {
        if kaava_ipc::bridge::remote_link_matches(&url) {
            self.links.lock().unwrap().insert(id, url);
        }
    }

    /// Every known link, in session order.
    pub fn known(&self) -> Vec<(SessionId, String)> {
        let mut out: Vec<_> = self.links.lock().unwrap().iter().map(|(id, u)| (*id, u.clone())).collect();
        out.sort_unstable();
        out
    }

    pub fn get(&self, id: SessionId) -> Option<String> {
        self.links.lock().unwrap().get(&id).cloned()
    }

    /// Session `id` is gone (removed from the list) or cleared.
    pub fn forget(&self, id: SessionId) {
        self.links.lock().unwrap().remove(&id);
    }
}

/// Keeps session `uuid`'s link, sealed (P2, [`Kind::RemoteLink`]).
pub fn save(db: &mut Db, uuid: &str, url: &str) -> Result<()> {
    let sealed = db.seal(Kind::RemoteLink, COLUMN_FORMAT, uuid, url.as_bytes())?.to_column();
    db.conn().execute("UPDATE sessions SET remote_link_sealed = ?1 WHERE uuid = ?2", params![sealed, uuid])?;
    Ok(())
}

/// Every session's kept link that still opens and still has the link's shape, by its uuid.
pub fn load_all(db: &mut Db) -> Result<HashMap<String, String>> {
    let rows: Vec<(String, Vec<u8>)> = {
        let mut stmt = db.conn().prepare("SELECT uuid, remote_link_sealed FROM sessions WHERE remote_link_sealed IS NOT NULL")?;
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?
    };
    let mut out = HashMap::new();
    for (uuid, bytes) in rows {
        let Ok(sealed) = Sealed::from_column(&bytes) else { continue };
        let Ok(plain) = db.open_sealed(&sealed, Kind::RemoteLink, COLUMN_FORMAT, &uuid) else { continue };
        if let Ok(url) = String::from_utf8(plain)
            && kaava_ipc::bridge::remote_link_matches(&url)
        {
            out.insert(uuid, url);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const URL: &str = "https://claude.ai/code/session_01AbC";

    #[test]
    fn a_link_is_new_once_and_only_of_the_shape() {
        let l = RemoteLinks::default();
        assert!(!l.seen(1, "https://claude.ai.example.com/code/x"), "a near miss is no link");
        assert!(!l.seen(1, "http://claude.ai/code/x"));
        assert_eq!(l.known(), []);
        assert!(l.seen(1, URL));
        assert!(!l.seen(1, URL), "drawn again: not new");
        assert!(l.seen(1, "https://claude.ai/code/session_02"), "a changed link is new");
        assert!(l.seen(2, URL), "per session");
        assert_eq!(l.known(), [(1, "https://claude.ai/code/session_02".to_owned()), (2, URL.to_owned())]);
        l.forget(1);
        assert_eq!(l.get(1), None);
        l.restore(3, "https://evil.example/code/x".into());
        assert_eq!(l.get(3), None, "a restored row is checked too");
    }
}
