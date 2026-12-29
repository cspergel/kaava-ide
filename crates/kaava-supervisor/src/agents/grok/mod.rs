//! xAI's Grok CLI, the third adapter. Built from Grok 2.0.31's own help and the user guide it installs
//! (`~/.grok/docs/user-guide`), and from the **shape** (names, types, order; never a text) of sessions that
//! version wrote on Windows, all of them headless and none with a shell call or an edit. No real Grok has been
//! run by a test. What could not be seen is marked "unverified" where it is used.
//!
//! - [`adapter`]: Grok as an [`crate::agents::Adapter`], and its phase rule;
//! - [`sessions`]: its sessions, as the linker ([`crate::agents::new_sessions`]) watches them;
//! - [`records`]: its transcript, read;
//! - [`resume`]: the only builder of its resume and fork flags, and the checks before;
//! - [`review`]: a review that can only read;
//! - [`typed`]: what a Grok typed in a shell goes on with.
//!
//! **Its folder** ([`grok_home`]): `KAAVA_GROK_HOME` in the supervisor's own environment (tests), else the
//! tab's `GROK_HOME` (when not empty), else `%USERPROFILE%\.grok`. A test is refused the user's real one.
//! Kaava never writes in it. In it, `agent-host\` is all that is read:
//! - `sessions\<id>\`: `meta.json` (its folder, when it was made and last written), `grok-session-effort`
//!   and `grok-session-model` (its model), `usage.json` (when each turn ended), and `grok-headless`, only in
//!   a session no terminal shows (`grok -p`);
//! - `projects\<folder's name>\agent-transcripts\<id>\<id>.jsonl`: its transcript.
//!
//! The guide also tells of an older layout (`sessions\<folder>\<id>\summary.json`), which this version did not
//! write: a session kept only there is not linked.

pub mod adapter;
pub mod cards;
pub mod records;
pub mod resume;
pub mod review;
pub mod sessions;
pub mod typed;

use std::{
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
};

use crate::{
    agents::record::Model,
    environment::{self, EnvVars},
};

/// The folder under Grok's own that holds its sessions and transcripts.
const HOST: &str = "agent-host";

/// Grok's folder for a tab whose environment is `tab_env` (see the module docs); `None` if there is none to
/// read, or it is the user's real one in a test.
pub fn grok_home(tab_env: Option<&EnvVars>) -> Option<PathBuf> {
    home_of(tab_env, std::env::var_os("KAAVA_GROK_HOME"), std::env::var_os("USERPROFILE"), crate::state::guard::test_mode())
}

fn home_of(tab_env: Option<&EnvVars>, own: Option<OsString>, profile: Option<OsString>, test: bool) -> Option<PathBuf> {
    let from_env = |name: &str| tab_env.and_then(|env| environment::get(env, name)).filter(|v| !v.is_empty()).map(PathBuf::from);
    let real = profile.map(|home| PathBuf::from(home).join(".grok"));
    let dir = own.filter(|v| !v.is_empty()).map(PathBuf::from).or_else(|| from_env("GROK_HOME")).or_else(|| from_env("USERPROFILE").map(|home| home.join(".grok"))).or_else(|| real.clone())?;
    super::guard_home(&dir, test, real.as_deref()).then_some(dir)
}

/// Conversation `conv`'s transcript under Grok's folder `home`. Its folder's name is made from the session's
/// working folder by a rule the guide does not give, so it is looked for by its id.
pub fn transcript(home: &Path, conv: &str) -> Option<PathBuf> {
    if !crate::state::records::is_uuid(conv) {
        return None;
    }
    let projects = std::fs::read_dir(home.join(HOST).join("projects")).ok()?;
    projects.flatten().map(|p| p.path().join("agent-transcripts").join(conv).join(format!("{conv}.jsonl"))).find(|p| p.is_file())
}

/// The model and effort conversation `conv` runs on: `grok-session-effort` holds both, a line each;
/// `grok-session-model` the model alone. When the two name different models, that is a change not yet in both:
/// the model alone is told, as the second has it, with no effort.
pub fn model(home: &Path, conv: &str) -> Option<Model> {
    if !crate::state::records::is_uuid(conv) {
        return None;
    }
    let dir = home.join(HOST).join("sessions").join(conv);
    let read = |name: &str| std::fs::read_to_string(dir.join(name)).unwrap_or_default();
    let (both, alone) = (read("grok-session-effort"), read("grok-session-model"));
    let mut both = both.lines().map(str::trim);
    let (paired, effort, alone) = (Model::of(both.next(), None), both.next(), Model::of(alone.lines().next().map(str::trim), None));
    match (paired, alone) {
        (Some(p), Some(a)) if p.id != a.id => Some(a),
        (Some(p), _) => Model::of(Some(&p.id), effort),
        (None, a) => a,
    }
}

/// Finds Grok for a new tab whose fresh environment is `env`: `KAAVA_GROK_PATH` (from it, then from the
/// supervisor's own, `process_override`), `grok.exe` on PATH, then where its installer puts it,
/// `%USERPROFILE%\.grok\bin\grok.exe`, which it does not add to PATH. A bad override falls through, with a
/// warning. In a test, never the user's own (`real`).
pub fn grok_program(env: &EnvVars, process_override: Option<OsString>, real: Option<&OsStr>, test: bool) -> Result<(PathBuf, Option<String>), String> {
    let non_empty = |v: &OsString| !v.is_empty();
    let usable = |p: &Path| p.is_absolute() && p.is_file();
    let over = environment::get(env, "KAAVA_GROK_PATH").filter(non_empty).or(process_override.filter(non_empty)).map(PathBuf::from);
    if let Some(p) = over.as_deref().filter(|p| usable(p)) {
        return Ok((p.to_path_buf(), None));
    }
    let bad = over.map(|p| format!("KAAVA_GROK_PATH={} is not an absolute path to an existing file", p.display()));
    let real = real.map(|home| Path::new(home).join(".grok"));
    let allowed = |p: &PathBuf| super::guard_home(p, test, real.as_deref());
    let installed = || environment::get(env, "USERPROFILE").filter(non_empty).map(|home| PathBuf::from(home).join(r".grok\bin\grok.exe")).filter(|p| usable(p));
    let found = crate::programs::find_on_path(&environment::get(env, "PATH").unwrap_or_default(), "grok.exe").filter(allowed).or_else(|| installed().filter(allowed));
    match (found, bad) {
        (Some(exe), bad) => Ok((exe.clone(), bad.map(|b| format!("{b}; using {} instead", exe.display())))),
        (None, Some(bad)) => Err(format!("Grok not found: {bad}, and there is no grok on PATH or in .grok\\bin")),
        (None, None) => Err("Grok not found on PATH or in .grok\\bin (set KAAVA_GROK_PATH to grok.exe)".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "019ac3f2-7d4e-7a10-9b2c-3e5f6a7b8c9d";

    fn env(pairs: &[(&str, &Path)]) -> EnvVars {
        pairs.iter().map(|(k, v)| (OsString::from(k), v.as_os_str().to_owned())).collect()
    }
    fn touch(p: &Path) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, b"").unwrap();
    }

    #[test]
    fn its_folder_is_the_tabs_and_never_the_real_one_in_a_test() {
        let real = Some(OsString::from(r"C:\Users\someone"));
        let of = |e: &EnvVars, own: Option<&str>, test| home_of(Some(e), own.map(OsString::from), real.clone(), test);
        let (profile, set) = (Path::new(r"C:\scratch\home"), Path::new(r"C:\scratch\gk"));
        assert_eq!(of(&env(&[("USERPROFILE", profile), ("grok_home", set)]), None, true), Some(set.into()));
        assert_eq!(of(&env(&[("USERPROFILE", profile), ("GROK_HOME", Path::new(""))]), None, true), Some(profile.join(".grok")), "empty is unset");
        assert_eq!(of(&env(&[("GROK_HOME", set)]), Some(r"C:\own"), true), Some(r"C:\own".into()));
        assert_eq!(of(&env(&[]), None, true), None, "the user's own, in a test");
        assert_eq!(of(&env(&[]), None, false), Some(r"C:\Users\someone\.grok".into()));
    }

    #[test]
    fn it_is_found_by_its_override_then_on_path_then_where_it_installs_itself() {
        let d = tempfile::tempdir().unwrap();
        let (over, path, home) = (d.path().join("over.exe"), d.path().join("bin"), d.path().join("home"));
        let real = d.path().join("real");
        let vars = env(&[("USERPROFILE", &home), ("PATH", &path)]);
        let find = |e: &EnvVars, o: Option<&Path>, test| grok_program(e, o.map(|p| p.as_os_str().to_owned()), Some(real.as_os_str()), test);
        assert!(find(&vars, None, true).unwrap_err().contains("KAAVA_GROK_PATH"));
        let installed = home.join(r".grok\bin\grok.exe");
        touch(&installed);
        assert_eq!(find(&vars, None, true), Ok((installed.clone(), None)));
        touch(&path.join("grok.exe"));
        assert_eq!(find(&vars, None, true), Ok((path.join("grok.exe"), None)), "PATH first");
        let (exe, warning) = find(&vars, Some(&over), true).unwrap();
        assert!(exe == path.join("grok.exe") && warning.unwrap().contains("over.exe"), "a bad override is said");
        touch(&over);
        assert_eq!(find(&vars, Some(&over), true), Ok((over, None)));
        // The user's own: never in a test, by either way.
        let own = real.join(r".grok\bin");
        touch(&own.join("grok.exe"));
        let vars = env(&[("USERPROFILE", &real), ("PATH", &own)]);
        assert!(find(&vars, None, true).is_err());
        assert_eq!(find(&vars, None, false), Ok((own.join("grok.exe"), None)));
    }

    #[test]
    fn a_transcript_is_found_by_its_id() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(transcript(d.path(), ID), None, "no folder");
        let file = d.path().join(format!(r"agent-host\projects\c-work-shop\agent-transcripts\{ID}\{ID}.jsonl"));
        touch(&d.path().join(r"agent-host\projects\another\x"));
        touch(&file);
        assert_eq!(transcript(d.path(), ID), Some(file));
        assert_eq!(transcript(d.path(), r"..\..\x"), None, "an id that is a path");
    }

    #[test]
    fn its_model_is_what_its_session_files_say_now() {
        let d = tempfile::tempdir().unwrap();
        let s = d.path().join("agent-host").join("sessions").join(ID);
        touch(&s.join("x"));
        let put = |name: &str, text: &str| std::fs::write(s.join(name), text).unwrap();
        let get = || model(d.path(), ID).map(|m| (m.id, m.effort));
        assert_eq!(get(), None);
        put("grok-session-model", "model-a");
        assert_eq!(get(), Some(("model-a".into(), None)));
        put("grok-session-effort", "model-a\nhigh\n");
        assert_eq!(get(), Some(("model-a".into(), Some("high".into()))));
        put("grok-session-model", "model-b");
        assert_eq!(get(), Some(("model-b".into(), None)), "another model's effort is not its");
        put("grok-session-effort", "model-b\nlow");
        assert_eq!(get(), Some(("model-b".into(), Some("low".into()))));
        put("grok-session-model", "");
        put("grok-session-effort", "<synthetic>\nhigh");
        assert_eq!(get(), None);
        assert_eq!(model(d.path(), r"..\x"), None);
    }
}
