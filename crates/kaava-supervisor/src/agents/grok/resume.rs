//! Resume and Fork for Grok: the **only** place that builds its `--resume <id>` and `--fork <id>` (the parity
//! guard, `tests/parity_agents.rs`), and the checks before. From `grok --help` (2.0.31): both take a session's
//! id or title, "or the most recent if omitted".
//!
//! So the bare form is never built (D10: never "continue the last one"), and there is no picker to open
//! instead: [`Mode::Choose`] is not offered. An id is always a UUID, so it is never read as a title.
//!
//! The checks are Codex's (`agents::codex::resume`): the conversation is known, **no Kaava tab holds it**, and
//! its folder exists. Grok's lock files stay after a session ends, so they do not say who writes it now, and a
//! Grok outside Kaava cannot be seen.

use std::path::Path;

use super::sessions;
pub use crate::agents::{ResumeChecked as Checked, ResumeMode as Mode, ResumeRefused as Refused};

/// Grok's arguments for `mode` on conversation `id`, or `None` for one it does not have, or an id that is not
/// a UUID.
pub fn args(mode: Mode, id: &str) -> Option<Vec<String>> {
    if !crate::state::records::is_uuid(id) {
        return None;
    }
    match mode {
        Mode::Resume => Some(vec!["--resume".into(), id.into()]),
        Mode::Fork => Some(vec!["--fork".into(), id.into()]),
        Mode::Choose => None,
    }
}

/// The checks (see the module docs). `held(id)`: the pid of a live Kaava tab linked to `id`.
pub fn check(home: &Path, id: Option<&str>, link_cwd: Option<&str>, start_cwd: Option<&str>, held: &dyn Fn(&str) -> Option<u32>) -> Result<Checked, Refused> {
    let id = id.filter(|i| crate::state::records::is_uuid(i)).ok_or(Refused::NotLinked)?;
    if !sessions::root(home).join(id).join("meta.json").is_file() {
        return Err(Refused::NoTranscript);
    }
    if let Some(pid) = held(id) {
        return Err(Refused::Live { pid });
    }
    let folder = link_cwd.or(start_cwd).map(str::to_owned).ok_or(Refused::NoTranscript)?;
    if !Path::new(&folder).is_dir() {
        return Err(Refused::FolderMissing { folder });
    }
    Ok(Checked { id: id.to_owned(), folder })
}

#[cfg(test)]
mod tests {
    use super::super::sessions::tests::{ID, session};
    use super::*;

    #[test]
    fn the_arguments_always_name_the_id() {
        assert_eq!(args(Mode::Resume, ID).unwrap(), ["--resume", ID]);
        assert_eq!(args(Mode::Fork, ID).unwrap(), ["--fork", ID]);
        assert_eq!(args(Mode::Choose, ID), None, "its bare form takes the last one");
        for bad in ["", "--yolo", "my session"] {
            assert_eq!(args(Mode::Resume, bad), None, "{bad:?}");
            assert_eq!(args(Mode::Fork, bad), None, "{bad:?}");
        }
    }

    #[test]
    fn the_checks_refuse_in_order() {
        let (home, work) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let w = work.path().to_str().unwrap();
        let none = |_: &str| None;
        assert_eq!(check(home.path(), None, Some(w), None, &none), Err(Refused::NotLinked));
        assert_eq!(check(home.path(), Some("my session"), Some(w), None, &none), Err(Refused::NotLinked));
        assert_eq!(check(home.path(), Some(ID), Some(w), None, &none), Err(Refused::NoTranscript));
        session(home.path(), ID, w, 1, 1);
        assert_eq!(check(home.path(), Some(ID), Some(w), None, &|i| (i == ID).then_some(4242)), Err(Refused::Live { pid: 4242 }));
        assert_eq!(check(home.path(), Some(ID), None, Some(w), &none), Ok(Checked { id: ID.into(), folder: w.into() }));
        let gone = work.path().join("gone").to_string_lossy().into_owned();
        assert_eq!(check(home.path(), Some(ID), Some(&gone), Some(w), &none), Err(Refused::FolderMissing { folder: gone }));
    }
}
