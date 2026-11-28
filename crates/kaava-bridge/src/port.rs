//! The bridge's fixed loopback port (the plan's Task 7): Tailscale Serve is pointed at it once, by
//! the user, so it must stay the same across restarts.
//!
//! - **Chosen once and saved** in the state folder ([`SERVE_FILE`]): the first start picks a free
//!   port at random in [`PORTS`] (or, if none of [`PICKS`] tries binds, one the OS gives) and
//!   saves it. Every later start binds that port again.
//! - **Picked again if it's taken:** the saved port is tried [`SAVED_TRIES`] times,
//!   [`SAVED_GAP`] apart (a bridge that just stopped may hold it a moment). If it still can't be
//!   bound, a new one is picked and saved, and the old one is kept as `moved_from`, so the Serve
//!   check tells the user to point Serve at the new port (Customize → Phone). It is cleared once
//!   the check finds Serve ready on the new one.
//! - **127.0.0.1 only**, always.
//! - The same file keeps the PC's `ts.net` name as the last check read it, so a phone that loads
//!   the app from it is let in after a restart without another check ([`crate::serve`]'s host
//!   rule).

use std::{
    path::{Path, PathBuf},
    sync::Mutex,
    time::Duration,
};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use tokio::net::TcpListener;

/// The saved port and name, in the state folder.
pub const SERVE_FILE: &str = "bridge-serve.json";
/// Where a new port is picked: below Windows' dynamic range (49152 and up), above the common
/// well-known and registered servers'.
pub const PORTS: std::ops::RangeInclusive<u16> = 20_000..=44_999;
/// Random picks tried before the OS is asked for a port.
pub const PICKS: usize = 32;
/// Tries of the saved port before another is picked.
pub const SAVED_TRIES: usize = 3;
pub const SAVED_GAP: Duration = Duration::from_millis(150);

/// What [`SERVE_FILE`] holds.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// The PC's `ts.net` name, as the last check read it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    /// The port Serve was set up for before the saved one was taken.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved_from: Option<u16>,
}

/// The port the bridge listens on, and what it knows of Tailscale Serve.
#[derive(Debug)]
pub struct ServeInfo {
    pub port: u16,
    /// `None`: nothing is saved (a port given on the command line, or a test's).
    file: Option<PathBuf>,
    saved: Mutex<Saved>,
}

impl ServeInfo {
    /// A port nothing is saved for (a test's own listener).
    pub fn unsaved(port: u16) -> Self {
        Self { port, file: None, saved: Mutex::new(Saved { port: Some(port), ..Saved::default() }) }
    }

    /// The PC's `ts.net` name, as last read (lowercase, no trailing dot).
    pub fn host(&self) -> Option<String> {
        self.saved.lock().unwrap().host.clone()
    }

    /// The port Serve was pointed at before this one, if the saved one was taken.
    pub fn moved_from(&self) -> Option<u16> {
        self.saved.lock().unwrap().moved_from
    }

    /// What a check read: the PC's name (or none), and whether Serve is ready on this port (then
    /// the move, if any, is done). Saved if it changed.
    pub fn learned(&self, host: Option<String>, ready: bool) {
        let next = {
            let mut s = self.saved.lock().unwrap();
            let mut n = s.clone();
            if host.is_some() {
                n.host = host;
            }
            if ready {
                n.moved_from = None;
            }
            if n == *s {
                return;
            }
            *s = n.clone();
            n
        };
        if let Some(f) = &self.file {
            let _ = save(f, &next);
        }
    }
}

fn load(file: &Path) -> Saved {
    std::fs::read_to_string(file).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn save(file: &Path, s: &Saved) -> Result<()> {
    let tmp = file.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_string(s)?)?;
    std::fs::rename(&tmp, file)?;
    Ok(())
}

async fn bind(port: u16) -> std::io::Result<TcpListener> {
    TcpListener::bind(("127.0.0.1", port)).await
}

/// A port in [`PORTS`], at random.
fn pick() -> u16 {
    let mut b = [0u8; 2];
    let r = getrandom::fill(&mut b).map_or(0, |()| u16::from_le_bytes(b));
    let span = PORTS.end() - PORTS.start() + 1;
    PORTS.start() + r % span
}

/// A new free port: [`PICKS`] random ones in [`PORTS`], else one the OS gives.
async fn fresh(not: Option<u16>) -> Result<TcpListener> {
    for _ in 0..PICKS {
        let p = pick();
        if Some(p) == not {
            continue;
        }
        if let Ok(l) = bind(p).await {
            return Ok(l);
        }
    }
    bind(0).await.context("listen on 127.0.0.1")
}

/// Listens on 127.0.0.1: on `explicit` if given (nothing saved), else on the port saved in
/// `state_dir` (picking and saving one the first time, or when it's taken).
pub async fn listen(state_dir: &Path, explicit: Option<u16>) -> Result<(TcpListener, ServeInfo)> {
    if let Some(p) = explicit {
        let l = bind(p).await.context("listen on 127.0.0.1")?;
        let port = l.local_addr()?.port();
        return Ok((l, ServeInfo::unsaved(port)));
    }
    let file = state_dir.join(SERVE_FILE);
    let mut saved = load(&file);
    if let Some(p) = saved.port.filter(|p| *p != 0) {
        for i in 0..SAVED_TRIES {
            if let Ok(l) = bind(p).await {
                return Ok((l, ServeInfo { port: p, file: Some(file), saved: Mutex::new(saved) }));
            }
            if i + 1 < SAVED_TRIES {
                tokio::time::sleep(SAVED_GAP).await;
            }
        }
        // Taken: Serve still points at the old one until the user points it at the new one. An
        // earlier move not yet done keeps its first port (that's where Serve points).
        saved.moved_from = saved.moved_from.or(Some(p));
    }
    let l = fresh(saved.port).await?;
    let port = l.local_addr()?.port();
    saved.port = Some(port);
    save(&file, &saved).context("save the bridge's port")?;
    Ok((l, ServeInfo { port, file: Some(file), saved: Mutex::new(saved) }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_port_is_chosen_once_kept_across_restarts_and_picked_again_when_taken() {
        let dir = tempfile::tempdir().unwrap();
        let (l, info) = listen(dir.path(), None).await.unwrap();
        let first = info.port;
        assert!(PORTS.contains(&first) || first >= 49_152, "{first}");
        assert_eq!(l.local_addr().unwrap().ip(), std::net::Ipv4Addr::LOCALHOST);
        assert_eq!(load(&dir.path().join(SERVE_FILE)).port, Some(first));
        drop(l);
        // A restart: the same port, no move.
        let (l, info) = listen(dir.path(), None).await.unwrap();
        assert_eq!((info.port, info.moved_from()), (first, None));
        // Taken by someone else (this listener stays open): another port, saved, and the old one named.
        let (l2, info2) = listen(dir.path(), None).await.unwrap();
        assert_ne!(info2.port, first);
        assert_eq!(info2.moved_from(), Some(first));
        assert_eq!(load(&dir.path().join(SERVE_FILE)), Saved { port: Some(info2.port), host: None, moved_from: Some(first) });
        drop((l, l2));
        // Kept after its restart too, until a check finds Serve ready on the new port.
        let (_l, info3) = listen(dir.path(), None).await.unwrap();
        assert_eq!((info3.port, info3.moved_from()), (info2.port, Some(first)));
        info3.learned(Some("pc.example-tailnet.ts.net".into()), false);
        assert_eq!(info3.moved_from(), Some(first));
        info3.learned(None, true);
        assert_eq!(load(&dir.path().join(SERVE_FILE)), Saved { port: Some(info2.port), host: Some("pc.example-tailnet.ts.net".into()), moved_from: None });
    }

    #[tokio::test]
    async fn a_port_given_is_used_and_nothing_is_saved() {
        let dir = tempfile::tempdir().unwrap();
        let (_l, info) = listen(dir.path(), Some(0)).await.unwrap();
        assert_ne!(info.port, 0);
        info.learned(Some("pc.example-tailnet.ts.net".into()), true);
        assert!(!dir.path().join(SERVE_FILE).exists());
    }

    #[test]
    fn picks_stay_in_the_range() {
        for _ in 0..1000 {
            assert!(PORTS.contains(&pick()));
        }
    }
}
