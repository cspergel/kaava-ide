//! Resume and Fork for Codex (the adapters plan, Task C4): the **only** place that builds Codex's
//! `resume <id>` and `fork <id>` (the parity guard, `tests/parity_agents.rs`, holds every other
//! file to that), and the checks before.
//!
//! From openai/codex `57b493a` `codex-rs/cli/src/main.rs` (`ResumeCommand`, `ForkCommand`):
//! `codex resume [SESSION_ID]` and `codex fork [SESSION_ID]`, the id a positional; with neither an
//! id nor a "most recent" flag, Codex shows its own picker. Kaava builds only the id forms and the
//! bare picker: **never** the "most recent" flags those commands also take (D10 widened), never
//! `exec`. A resume appends to the session's own rollout; a fork writes a new one (a new id, linked
//! as a new tab's). Verify with H-P1.
//!
//! The checks, in order: the tab is linked to a conversation whose id is a UUID (anything else is
//! never passed: an id is a positional, and one that began with `-` would be read as a flag); its
//! rollout is there; **no Kaava tab holds it** (Codex keeps no pid file, so a writer outside Kaava
//! can't be seen: the confirmation says so); its folder (the rollout's `cwd`, else the tab's start
//! folder) still exists.

use std::path::Path;

use super::rollout;
pub use crate::agents::{ResumeChecked as Checked, ResumeMode as Mode, ResumeRefused as Refused};

/// Codex's arguments for `mode` (`id`: the conversation; unused by [`Mode::Choose`]), or `None`
/// for an id that is not a UUID.
pub fn args(mode: Mode, id: &str) -> Option<Vec<String>> {
    let uuid = crate::state::records::is_uuid(id);
    match mode {
        Mode::Resume if uuid => Some(vec!["resume".into(), id.into()]),
        Mode::Fork if uuid => Some(vec!["fork".into(), id.into()]),
        Mode::Choose => Some(vec!["resume".into()]),
        _ => None,
    }
}

/// The checks (see the module docs). `held(id)`: the pid of a live Kaava tab linked to `id`.
pub fn check(home: &Path, id: Option<&str>, link_cwd: Option<&str>, start_cwd: Option<&str>, held: &dyn Fn(&str) -> Option<u32>) -> Result<Checked, Refused> {
    let id = id.filter(|i| crate::state::records::is_uuid(i)).ok_or(Refused::NotLinked)?;
    rollout::find(home, id).ok_or(Refused::NoTranscript)?;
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
    use super::*;

    const ID: &str = "019ac3f2-7d4e-7a10-9b2c-3e5f6a7b8c9d";

    #[test]
    fn the_arguments_name_the_id_and_nothing_else() {
        assert_eq!(args(Mode::Resume, ID).unwrap(), ["resume", ID]);
        assert_eq!(args(Mode::Fork, ID).unwrap(), ["fork", ID]);
        assert_eq!(args(Mode::Choose, ID).unwrap(), ["resume"], "the picker");
        for bad in ["--help", "", "019AC3F2-7D4E-7A10-9B2C-3E5F6A7B8C9D", "my session"] {
            assert_eq!(args(Mode::Resume, bad), None, "{bad:?}");
            assert_eq!(args(Mode::Fork, bad), None, "{bad:?}");
        }
    }

    #[test]
    fn the_checks_refuse_in_order() {
        let home = tempfile::tempdir().unwrap();
        let work = tempfile::tempdir().unwrap();
        let w = work.path().to_str().unwrap();
        let none = |_: &str| None;
        assert_eq!(check(home.path(), None, Some(w), None, &none), Err(Refused::NotLinked));
        assert_eq!(check(home.path(), Some("not-a-uuid"), Some(w), None, &none), Err(Refused::NotLinked));
        assert_eq!(check(home.path(), Some(ID), Some(w), None, &none), Err(Refused::NoTranscript));
        let day = home.path().join(r"sessions\2026\11\27");
        std::fs::create_dir_all(&day).unwrap();
        std::fs::write(day.join(format!("rollout-2026-11-27T09-15-02-{ID}.jsonl")), b"").unwrap();
        assert_eq!(check(home.path(), Some(ID), Some(w), None, &|i| (i == ID).then_some(4242)), Err(Refused::Live { pid: 4242 }));
        assert_eq!(check(home.path(), Some(ID), Some(w), Some(r"C:\elsewhere"), &none), Ok(Checked { id: ID.into(), folder: w.into() }), "the link's folder first");
        assert_eq!(check(home.path(), Some(ID), None, Some(w), &none), Ok(Checked { id: ID.into(), folder: w.into() }), "else the start folder");
        let gone = work.path().join("gone").to_string_lossy().into_owned();
        assert_eq!(check(home.path(), Some(ID), Some(&gone), None, &none), Err(Refused::FolderMissing { folder: gone }));
    }
}
