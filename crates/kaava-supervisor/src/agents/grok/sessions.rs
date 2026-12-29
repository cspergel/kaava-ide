//! Grok's sessions: a folder each, named by its id, under `agent-host\sessions` (see [`super`]). The watch is
//! on that folder's folders alone, so a session being written to never wakes it.
//!
//! A session says what it is in its `meta.json`, written some time after its folder is made; until then, and
//! for [`SETTLE`] after the folder is made (a headless one says so by a file made in the same moment), it is
//! read again ([`Source::retry`]).

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, SystemTime},
};

use serde::Deserialize;

use super::HOST;
use crate::{
    agents::{
        clock,
        codex::rollout::{First, Meta},
        link::{AtPrompt, Report},
        new_sessions::{Found, SessionWatch, Source},
    },
    dir_watch::DirWatch,
};

/// How long after its folder is made a session may still say that it is headless.
pub const SETTLE: Duration = Duration::from_millis(300);
/// The most of a `meta.json` read.
const META_MAX: u64 = 1 << 20;

/// Grok's linker.
pub fn watch(report: Report, at_prompt: AtPrompt) -> Arc<SessionWatch> {
    SessionWatch::new(&Sessions, report, at_prompt)
}

/// The folder of sessions under Grok's folder `home`.
pub fn root(home: &Path) -> PathBuf {
    home.join(HOST).join("sessions")
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MetaFile {
    session_id: String,
    created_at_ms: u64,
    #[serde(default)]
    updated_at_ms: u64,
    #[serde(default)]
    workspace_paths: Vec<String>,
}

fn id_of(dir: &Path) -> Option<&str> {
    dir.file_name()?.to_str().filter(|n| crate::state::records::is_uuid(n))
}

fn made(dir: &Path) -> Option<SystemTime> {
    std::fs::metadata(dir).ok().filter(std::fs::Metadata::is_dir)?.created().ok()
}

/// What session folder `dir` says it is, and when it was last written (Unix ms).
pub fn read(dir: &Path) -> (First, u64) {
    let Some(id) = id_of(dir) else { return (First::Foreign, 0) };
    let Some(made) = made(dir) else { return (First::Missing, 0) };
    let interactive = !dir.join("grok-headless").exists();
    if interactive && made.elapsed().is_ok_and(|age| age < SETTLE) {
        return (First::Torn, 0);
    }
    let path = dir.join("meta.json");
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > META_MAX) {
        return (First::Foreign, 0);
    }
    let Some(m) = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice::<MetaFile>(&b).ok()) else { return (First::Torn, 0) };
    if m.session_id != id {
        return (First::Foreign, 0);
    }
    let Some(cwd) = m.workspace_paths.into_iter().next().filter(|c| !c.is_empty()) else { return (First::Torn, 0) };
    // A fork may keep the time of what it was forked from (unverified): its own folder is new.
    let at_ms = m.created_at_ms.max(clock::ms(made));
    (First::Meta(Meta { id: m.session_id, cwd, at_ms, cli_version: None, interactive, forked_from: None }), m.updated_at_ms)
}

/// Grok's sessions, for the watch.
pub struct Sessions;

impl Source for Sessions {
    fn thread(&self) -> &'static str {
        "grok-link"
    }

    fn root(&self, home: &Path) -> PathBuf {
        root(home)
    }

    fn watch(&self, root: &Path, fallback: Duration, poll: Duration, wake: Box<dyn Fn() + Send>) -> std::io::Result<DirWatch> {
        DirWatch::start_folders(root, fallback, poll, wake)
    }

    fn look(&self, root: &Path, since: u64, skip: &dyn Fn(&Path) -> bool) -> Found {
        let mut out = Found { listed: 1, ..Found::default() };
        for e in std::fs::read_dir(root).into_iter().flatten().flatten() {
            let p = e.path();
            if id_of(&p).is_none() || skip(&p) {
                continue;
            }
            match made(&p) {
                Some(t) if clock::ms(t) >= since => out.new.push(p),
                Some(_) => out.old.push(p),
                None => {}
            }
        }
        out
    }

    fn read(&self, dir: &Path) -> First {
        read(dir).0
    }

    /// Often at first, then less: its `meta.json` may wait for the first message. After that, at the watch's
    /// own slow look.
    fn retry(&self, reads: u32) -> Option<Duration> {
        match reads {
            0..=20 => Some(Duration::from_millis(250)),
            21..=60 => Some(Duration::from_secs(2)),
            _ => None,
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub const ID: &str = "019ac3f2-7d4e-7a10-9b2c-3e5f6a7b8c9d";

    /// A session of `home`, as Grok keeps it.
    pub fn session(home: &Path, id: &str, cwd: &str, created: u64, updated: u64) -> PathBuf {
        let dir = root(home).join(id);
        std::fs::create_dir_all(&dir).unwrap();
        let meta = serde_json::json!({ "schemaVersion": 1, "sessionId": id, "title": "Invented", "createdAtMs": created, "updatedAtMs": updated, "isArchived": false, "origin": "host-native", "workspacePaths": [cwd] });
        std::fs::write(dir.join("meta.json"), meta.to_string()).unwrap();
        dir
    }

    #[test]
    fn a_session_says_its_folder_once_it_is_written() {
        let home = tempfile::tempdir().unwrap();
        let long = format!(r"C:\Work\{}", "a long folder name ".repeat(20));
        let dir = session(home.path(), ID, &long, 5, 9);
        assert_eq!(read(&dir).0, First::Torn, "it may still turn out to be headless");
        std::thread::sleep(SETTLE);
        let (First::Meta(m), updated) = read(&dir) else { panic!() };
        assert_eq!((m.id.as_str(), m.cwd.as_str(), m.interactive, updated), (ID, long.as_str(), true, 9));
        assert!(m.at_ms > 5, "never before its folder");
        // Half written, without its folder, or gone for the moment (it is replaced whole): read again.
        for half in ["{\"sessionId\":\"", "{}", &format!("{{\"sessionId\":\"{ID}\",\"createdAtMs\":5,\"workspacePaths\":[]}}")] {
            std::fs::write(dir.join("meta.json"), half).unwrap();
            assert_eq!(read(&dir).0, First::Torn, "{half}");
        }
        std::fs::remove_file(dir.join("meta.json")).unwrap();
        assert_eq!(read(&dir).0, First::Torn);
        // Another session's, or no session's folder.
        session(home.path(), ID, &long, 5, 9);
        std::fs::write(dir.join("grok-headless"), "").unwrap();
        assert!(matches!(read(&dir).0, First::Meta(m) if !m.interactive), "`grok -p`");
        let text = std::fs::read_to_string(dir.join("meta.json")).unwrap().replace(ID, "019ac3f2-7d4e-7a10-9b2c-000000000000");
        std::fs::write(dir.join("meta.json"), text).unwrap();
        assert_eq!(read(&dir).0, First::Foreign);
        assert_eq!(read(&root(home.path()).join("cache")).0, First::Foreign);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(read(&dir).0, First::Missing);
    }

    #[test]
    fn only_new_sessions_are_looked_at() {
        let home = tempfile::tempdir().unwrap();
        let r = root(home.path());
        assert!(Sessions.look(&r, 0, &|_| false).new.is_empty(), "no folder yet");
        let dir = session(home.path(), ID, r"C:\Work", 5, 9);
        std::fs::create_dir_all(r.join("cache")).unwrap();
        assert_eq!(Sessions.look(&r, 0, &|_| false).new, std::slice::from_ref(&dir));
        assert!(Sessions.look(&r, 0, &|p| p == dir).new.is_empty(), "known");
        let later = Sessions.look(&r, clock::now_ms() + 60_000, &|_| false);
        assert_eq!((later.new.len(), later.old), (0, vec![dir]));
    }
}
