//! Launch profiles at work (the adapters plan, Task B3): which profile a tab starts with, its keys
//! from the key store, the `profiles` messages' replies, and the read-only check of the user's
//! Claude settings (the user's Q13 of the plan: variable names only, never a value, nothing
//! written). The merge is `environment::apply`; the rows are `state::profiles` and
//! `state::secrets`; the redactor is `state::redact`.

use std::{collections::HashMap, path::Path, sync::Arc};

use anyhow::{Result, anyhow};
use kaava_ipc::{Profile, ProfileRefusal, SecretText, ServerMsg, TabProfile, YOUR_ENVIRONMENT};

use crate::{
    environment::{self, SecretValue, Unseal, UnsealError},
    state::{Store, profiles, secrets},
};

// ---- Model and effort for a new Claude tab, through its environment only ----
//
// One merge for every setting of a new tab's model and effort ("Decided 2026-11-27"): a run step's
// pickers (playbooks/ops.rs) and the project's Model and Effort settings use it. Claude Code's
// documented variables (code.claude.com/docs/en/env-vars): `ANTHROPIC_MODEL` (an alias such as
// `opus`, or a model's name; `--model` and `/model` override it) and `CLAUDE_CODE_EFFORT_LEVEL`
// (`low`, `medium`, `high`, `xhigh`, `max`; it takes precedence over `--effort` and `/effort`). Never
// an argument, never a typed command, nothing from the key store. The order, applied last over
// the user's environment and the profile's: a run step's override, then the project's setting.

/// The variable that sets the model a new Claude tab starts with.
pub const MODEL_VAR: &str = "ANTHROPIC_MODEL";
/// The variable that sets a new Claude tab's effort level.
pub const EFFORT_VAR: &str = "CLAUDE_CODE_EFFORT_LEVEL";

/// The model and effort variables for `model` and `effort` (each when given), in that order.
pub fn model_effort_vars(model: Option<&str>, effort: Option<&str>) -> Vec<(&'static str, String)> {
    model.map(|m| (MODEL_VAR, m.to_owned())).into_iter().chain(effort.map(|e| (EFFORT_VAR, e.to_owned()))).collect()
}

/// Sets each of `vars` in `env` over any value there under that name (as Windows compares names:
/// case aside), as a profile's `set` does; everything else kept, in order.
pub fn merge_model_effort(env: &mut environment::EnvVars, vars: &[(&str, String)]) {
    merge(env, vars, &[]);
}

// ---- A new tab's subagents too (Team Builder, "Decided 2026-11-27") ----
//
// Claude Code's documented variables (code.claude.com/docs/en/env-vars, /sub-agents, read
// 2026-11-27): `CLAUDE_CODE_SUBAGENT_MODEL` ("the default model for subagents … that aren't
// assigned a model another way"; a model Claude passes when it starts one, and a definition's
// `model`, take precedence) and `CLAUDE_CODE_SUBAGENT_EFFORT` (`low` to `max`; not for forks or
// teammates). **But a subagent with no `effort` of its own runs first at `CLAUDE_CODE_EFFORT_LEVEL`,
// if that is set** (/sub-agents, "When a subagent has no effort field or parameter"): it outranks
// `CLAUDE_CODE_SUBAGENT_EFFORT`, and even an effort Claude passes when it starts one. So a tab whose
// own effort differs from its subagents' can't carry its own in `CLAUDE_CODE_EFFORT_LEVEL`: the
// merge takes that variable out (any value from the user, a profile or the project's setting too),
// and the tab's effort is then the user's to pick in it (`/effort`, which Kaava never types).

/// The variable that sets a new tab's subagents' default model.
pub const SUBAGENT_MODEL_VAR: &str = "CLAUDE_CODE_SUBAGENT_MODEL";
/// The variable that sets a new tab's subagents' default effort.
pub const SUBAGENT_EFFORT_VAR: &str = "CLAUDE_CODE_SUBAGENT_EFFORT";

/// A new Claude tab's model and effort, and its subagents' (each when given; efforts as Claude
/// Code's words: `low`, `medium`, `high`, `xhigh`, `max`).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct TabModels<'a> {
    pub model: Option<&'a str>,
    pub effort: Option<&'a str>,
    pub subagent_model: Option<&'a str>,
    pub subagent_effort: Option<&'a str>,
    /// The tab's team uses the approved subagent files (`kaava_ipc::agent_files`): each subagent's
    /// effort is its file's, which `CLAUDE_CODE_EFFORT_LEVEL` would beat, so the variable is never
    /// set (the lead's effort is the project's `effortLevel` instead).
    pub agent_files: bool,
}

impl TabModels<'_> {
    /// Whether the tab's own effort goes in `CLAUDE_CODE_EFFORT_LEVEL`: only when that puts its
    /// subagents at no other level than theirs (none named, or the same), and never for a team
    /// with agent files.
    pub fn effort_pinned(&self) -> bool {
        !self.agent_files && (self.subagent_effort.is_none() || self.subagent_effort == self.effort)
    }
}

/// What a new tab's environment gets: `set` over any value of those names, `unset` taken out.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct TabVars {
    pub set: Vec<(&'static str, String)>,
    pub unset: Vec<&'static str>,
}

/// The variables for `t` (see the section's docs): the model, the effort when it is pinned, the
/// subagents' model and effort; `CLAUDE_CODE_EFFORT_LEVEL` taken out when it is not.
pub fn tab_vars(t: &TabModels) -> TabVars {
    let pinned = t.effort_pinned();
    let mut set = model_effort_vars(t.model, t.effort.filter(|_| pinned));
    set.extend(t.subagent_model.map(|m| (SUBAGENT_MODEL_VAR, m.to_owned())));
    set.extend(t.subagent_effort.map(|e| (SUBAGENT_EFFORT_VAR, e.to_owned())));
    TabVars { set, unset: if pinned { Vec::new() } else { vec![EFFORT_VAR] } }
}

/// The one merge: each of `v.set` over any value of that name (as Windows compares names), each of
/// `v.unset` taken out; everything else kept, in order.
pub fn merge_tab_vars(env: &mut environment::EnvVars, v: &TabVars) {
    merge(env, &v.set, &v.unset);
}

fn merge(env: &mut environment::EnvVars, set: &[(&str, String)], unset: &[&str]) {
    let named = |k: &std::ffi::OsString, name: &str| k.to_string_lossy().eq_ignore_ascii_case(name);
    env.retain(|(k, _)| !set.iter().any(|(n, _)| named(k, n)) && !unset.iter().any(|n| named(k, n)));
    env.extend(set.iter().map(|(n, val)| (std::ffi::OsString::from(n), std::ffi::OsString::from(val))));
}

/// What a tab starts with besides its spec: its profile as the tab names it, and the keys it holds
/// while it runs (for the redactor; zeroed when dropped).
#[derive(Default)]
pub struct Launch {
    pub profile: Option<TabProfile>,
    pub keys: Vec<SecretValue>,
}

impl Launch {
    pub fn new(profile: Option<&Profile>, keys: Vec<SecretValue>) -> Self {
        Launch { profile: profile.map(|p| TabProfile { id: p.id.clone(), name: p.name.clone() }), keys }
    }
}

/// The key store as a spawn's [`Unseal`]: each key unwrapped on the state thread, for that spawn
/// only (nothing is cached). No store: every key is missing.
pub struct StoreSecrets(pub Option<Arc<Store>>);

impl Unseal for StoreSecrets {
    fn unseal(&self, id: i64) -> Result<SecretValue, UnsealError> {
        let Some(store) = &self.0 else { return Err(UnsealError::Missing) };
        store
            .exec(move |db| {
                let Some(wrap) = db.wrap() else { return Ok(Err(UnsealError::Missing)) };
                Ok(secrets::unseal(db, &*wrap, id))
            })
            .unwrap_or(Err(UnsealError::Missing))
    }
}

/// The profile a new tab starts with: `choice` (a profile id, or [`YOUR_ENVIRONMENT`]), else the
/// default of the project in folder `cwd`, else none. An id that names no profile is refused,
/// never silently "Your environment".
pub fn choose(store: Option<&Arc<Store>>, choice: Option<&str>, cwd: Option<&str>) -> Result<Option<Profile>> {
    if choice == Some(YOUR_ENVIRONMENT) {
        return Ok(None);
    }
    let Some(store) = store else {
        return match choice {
            Some(id) => Err(anyhow!("no profile {id}: the state database is not open")),
            None => Ok(None),
        };
    };
    let (choice, cwd) = (choice.map(str::to_owned), cwd.map(|c| c.trim().to_owned()).filter(|c| !c.is_empty()));
    store.exec(move |db| match choice {
        Some(id) => profiles::get(db, &id)?.map(Some).ok_or_else(|| anyhow!("no profile {id}: it may have been deleted")),
        None => match cwd.as_deref().map(|c| profiles::project_default(db, c)).transpose()?.flatten() {
            Some(id) => Ok(profiles::get(db, &id)?),
            None => Ok(None),
        },
    })
}

/// Profile `id` as it is now (`None`: deleted).
pub fn by_id(store: Option<&Arc<Store>>, id: &str) -> Option<Profile> {
    let id = id.to_owned();
    store?.exec(move |db| profiles::get(db, &id)).ok().flatten()
}

/// The keys profile `p` names, unsealed again (an ended tab's brief is masked with them). Those
/// that do not unseal are left out.
pub fn keys_of(store: Option<&Arc<Store>>, p: &Profile) -> Vec<SecretValue> {
    let unseal = StoreSecrets(store.cloned());
    p.set.iter().filter_map(|v| v.secret_id).filter_map(|id| unseal.unseal(id).ok()).collect()
}

/// The names the user's Claude settings set in their `env` block, which win over a tab's
/// environment (AC §3.1). Read from the folder Claude would use with this profile (its own
/// `CLAUDE_CONFIG_DIR` if it sets one), names only: values are never kept, nothing is written, and
/// a test never reads the user's real folder (`claude_dir`'s guard).
pub fn settings_env_names(p: &Profile) -> Vec<String> {
    let env: environment::EnvVars = p.set.iter().filter(|v| v.name.eq_ignore_ascii_case("CLAUDE_CONFIG_DIR")).filter_map(|v| v.value.clone().map(|d| (v.name.clone().into(), d.into()))).collect();
    let Some(dir) = crate::agents::claude::claude_dir(Some(&env)) else { return Vec::new() };
    env_names_in(&dir.join("settings.json"))
}

/// The keys of the `env` object in a Claude settings file, if it reads (at most 64 KiB).
pub fn env_names_in(path: &Path) -> Vec<String> {
    let Ok(meta) = std::fs::metadata(path) else { return Vec::new() };
    if meta.len() > 64 * 1024 {
        return Vec::new();
    }
    #[derive(serde::Deserialize)]
    struct Settings {
        #[serde(default)]
        env: HashMap<String, serde::de::IgnoredAny>,
    }
    std::fs::read(path).ok().and_then(|b| serde_json::from_slice::<Settings>(&b).ok()).map(|s| s.env.into_keys().collect()).unwrap_or_default()
}

/// The `profiles` reply: every profile with how many live tabs use it (`used`, by id) and, for a
/// Claude profile, the names the user's Claude settings override; each project's default; every
/// key's info.
pub fn reply(store: &Arc<Store>, used: &HashMap<String, u32>) -> Result<ServerMsg> {
    let (mut list, project_defaults, secrets) = store.exec(|db| Ok((profiles::list(db)?, profiles::project_defaults(db)?, secrets::list(db)?)))?;
    for p in &mut list {
        p.used_by = used.get(&p.id).copied().unwrap_or(0);
        if p.agent == "claude" {
            let names = settings_env_names(p);
            p.overridden = p.set.iter().map(|v| v.name.clone()).filter(|n| names.iter().any(|s| s.eq_ignore_ascii_case(n))).collect();
        }
    }
    Ok(ServerMsg::Profiles { profiles: list, project_defaults, secrets })
}

fn refused(reason: ProfileRefusal, message: impl Into<String>) -> ServerMsg {
    ServerMsg::ProfileRefused { reason, message: message.into() }
}

/// `profile_save`: validated (every key it names must be in the store), then saved. The replies.
pub fn save(store: &Arc<Store>, p: Profile, used: &HashMap<String, u32>) -> Result<Vec<ServerMsg>> {
    let ids: Vec<i64> = p.set.iter().filter_map(|v| v.secret_id).collect();
    let present: Vec<i64> = store.exec(move |db| ids.into_iter().filter_map(|id| secrets::exists(db, id).map(|e| e.then_some(id)).transpose()).collect::<Result<_>>())?;
    if let Err((reason, message)) = environment::validate(&p, &|id| present.contains(&id)) {
        return Ok(vec![refused(reason, message)]);
    }
    let saved = store.exec(move |db| {
        if !p.id.is_empty() && profiles::get(db, &p.id)?.is_none() {
            return Ok(Err(refused(ProfileRefusal::Unknown, format!("no profile {}", p.id))));
        }
        match profiles::save(db, &p) {
            Ok(id) => Ok(Ok(id)),
            Err(e) => Ok(Err(refused(ProfileRefusal::TooMany, format!("{e:#}")))),
        }
    })?;
    match saved {
        Ok(id) => Ok(vec![ServerMsg::ProfileSaved { id }, reply(store, used)?]),
        Err(r) => Ok(vec![r]),
    }
}

/// `profile_delete`.
pub fn delete(store: &Arc<Store>, id: String, used: &HashMap<String, u32>) -> Result<Vec<ServerMsg>> {
    store.exec(move |db| profiles::delete(db, &id))?;
    Ok(vec![reply(store, used)?])
}

/// `project_profile`.
pub fn project(store: &Arc<Store>, project: String, id: Option<String>, used: &HashMap<String, u32>) -> Result<Vec<ServerMsg>> {
    let set = store.exec(move |db| {
        if let Some(id) = &id
            && profiles::get(db, id)?.is_none()
        {
            return Ok(false);
        }
        profiles::set_project_default(db, project.trim(), id.as_deref())?;
        Ok(true)
    })?;
    if !set {
        return Ok(vec![refused(ProfileRefusal::Unknown, "no such profile")]);
    }
    Ok(vec![reply(store, used)?])
}

/// `secret_set`: the value is wrapped and dropped (zeroed); the reply is its info only.
pub fn secret_set(store: &Arc<Store>, name: String, value: SecretText, used: &HashMap<String, u32>) -> Result<Vec<ServerMsg>> {
    if let Err(why) = secrets::check(&name, value.as_str()) {
        return Ok(vec![refused(ProfileRefusal::BadValue, why)]);
    }
    let set = store.exec(move |db| {
        let wrap = db.wrap().ok_or_else(|| anyhow!("state.db is read-only: no key is kept"))?;
        let info = secrets::set(db, &*wrap, &name, value.as_str());
        drop(value);
        Ok(info.map_err(|e| format!("{e:#}")))
    })?;
    match set {
        Ok(secret) => Ok(vec![ServerMsg::SecretSaved { secret }, reply(store, used)?]),
        Err(why) => Ok(vec![refused(ProfileRefusal::TooMany, why)]),
    }
}

/// `secret_delete`.
pub fn secret_delete(store: &Arc<Store>, id: i64, used: &HashMap<String, u32>) -> Result<Vec<ServerMsg>> {
    store.exec(move |db| secrets::delete(db, id))?;
    Ok(vec![reply(store, used)?])
}

/// `profile_folder` (the user's Q15): makes the profile's own folder under the state folder with
/// the template's config, exactly as shown, and points the profile's folder variables there.
pub fn folder(store: &Arc<Store>, profile_id: String, template_id: String, used: &HashMap<String, u32>) -> Result<Vec<ServerMsg>> {
    let Some(t) = crate::profiles_templates::find(&template_id) else {
        return Ok(vec![refused(ProfileRefusal::Unknown, format!("no template {template_id}"))]);
    };
    let found = store.exec({
        let id = profile_id.clone();
        move |db| Ok((profiles::get(db, &id)?, db.path().parent().map(Path::to_path_buf)))
    })?;
    let (Some(mut p), Some(state_dir)) = found else {
        return Ok(vec![refused(ProfileRefusal::Unknown, format!("no profile {profile_id}"))]);
    };
    let dir = match crate::profiles_templates::make_folder(&state_dir, &p.id, t) {
        Ok(d) => d,
        Err(why) => return Ok(vec![refused(ProfileRefusal::BadValue, why)]),
    };
    let path = dir.to_string_lossy().into_owned();
    for (name, v) in t.set {
        if *v == crate::profiles_templates::Val::Folder {
            p.set.retain(|x| !x.name.eq_ignore_ascii_case(name));
            p.set.push(kaava_ipc::ProfileVar::plain(name, &path));
        }
    }
    store.exec(move |db| profiles::save(db, &p))?;
    Ok(vec![ServerMsg::ProfileFolderMade { profile_id, path }, reply(store, used)?])
}

#[cfg(test)]
mod model_effort_tests {
    use std::ffi::OsString;

    use super::*;

    /// A new tab's model and effort over the user's and a profile's environment: replaced as
    /// Windows compares names, everything else kept, in order; only what is given.
    #[test]
    fn the_model_and_effort_merge_replaces_by_name_case_aside_and_keeps_the_rest() {
        let os = |k: &str, v: &str| (OsString::from(k), OsString::from(v));
        let mut env = vec![os("PATH", r"C:\bin"), os("anthropic_model", "haiku"), os("HOME", "h")];
        merge_model_effort(&mut env, &model_effort_vars(Some("opus"), Some("high")));
        assert_eq!(env, [os("PATH", r"C:\bin"), os("HOME", "h"), os("ANTHROPIC_MODEL", "opus"), os("CLAUDE_CODE_EFFORT_LEVEL", "high")]);
        let before = env.clone();
        merge_model_effort(&mut env, &model_effort_vars(None, None));
        assert_eq!(env, before);
        assert_eq!(model_effort_vars(None, Some("low")), [(EFFORT_VAR, "low".to_owned())]);
    }

    /// The Opus team preset's lead: its subagents' model and effort set, and, its own effort being
    /// another than theirs, `CLAUDE_CODE_EFFORT_LEVEL` taken out (from wherever it came), since it
    /// would put the subagents at the lead's level (the docs' order). One effort for both: pinned.
    #[test]
    fn a_tab_with_its_subagents_pins_its_effort_only_when_theirs_is_the_same() {
        let os = |k: &str, v: &str| (OsString::from(k), OsString::from(v));
        let lead = TabModels { model: Some("opus"), effort: Some("high"), subagent_model: Some("opus"), subagent_effort: Some("medium"), agent_files: false };
        assert!(!lead.effort_pinned());
        let v = tab_vars(&lead);
        assert_eq!(v.set, [(MODEL_VAR, "opus".to_owned()), (SUBAGENT_MODEL_VAR, "opus".to_owned()), (SUBAGENT_EFFORT_VAR, "medium".to_owned())]);
        assert_eq!(v.unset, [EFFORT_VAR]);
        // The user's (or the project's) fixed effort is taken out too, case aside; the rest kept.
        let mut env = vec![os("PATH", "p"), os("claude_code_effort_level", "max"), os("CLAUDE_CODE_SUBAGENT_MODEL", "haiku")];
        merge_tab_vars(&mut env, &v);
        assert_eq!(env, [os("PATH", "p"), os("ANTHROPIC_MODEL", "opus"), os("CLAUDE_CODE_SUBAGENT_MODEL", "opus"), os("CLAUDE_CODE_SUBAGENT_EFFORT", "medium")]);
        // The boundary: the same effort for both is pinned, nothing taken out.
        let same = TabModels { subagent_effort: Some("high"), ..lead };
        assert!(same.effort_pinned());
        assert_eq!(tab_vars(&same), TabVars { set: vec![(MODEL_VAR, "opus".into()), (EFFORT_VAR, "high".into()), (SUBAGENT_MODEL_VAR, "opus".into()), (SUBAGENT_EFFORT_VAR, "high".into())], unset: vec![] });
        // No subagent effort: the tab's own effort pinned as before (the M2 step's case).
        assert_eq!(tab_vars(&TabModels { model: None, effort: Some("low"), ..TabModels::default() }).set, [(EFFORT_VAR, "low".to_owned())]);
        // A subagent effort with none for the tab: the variable taken out all the same.
        assert_eq!(tab_vars(&TabModels { subagent_effort: Some("low"), ..TabModels::default() }).unset, [EFFORT_VAR]);
        // Nothing named: nothing changes.
        assert_eq!(tab_vars(&TabModels::default()), TabVars::default());
    }

    /// A team with agent files ("Decided 2026-11-28"): `CLAUDE_CODE_EFFORT_LEVEL` is never set,
    /// even when the tab's effort and its subagents' are the same (it would beat every file's own
    /// `effort`), and any value from the user, a profile or the project is taken out.
    #[test]
    fn a_team_with_agent_files_never_sets_the_effort_variable() {
        let files = TabModels { model: Some("opus"), effort: Some("high"), subagent_model: Some("opus"), subagent_effort: Some("high"), agent_files: true };
        assert!(!files.effort_pinned());
        let v = tab_vars(&files);
        assert!(!v.set.iter().any(|(n, _)| *n == EFFORT_VAR), "{v:?}");
        assert_eq!(v.unset, [EFFORT_VAR]);
        let v = tab_vars(&TabModels { effort: Some("low"), agent_files: true, ..TabModels::default() });
        assert_eq!((v.set.as_slice(), v.unset.as_slice()), (&[][..], &[EFFORT_VAR][..]));
        let mut env = vec![(OsString::from("CLAUDE_CODE_EFFORT_LEVEL"), OsString::from("max"))];
        merge_tab_vars(&mut env, &v);
        assert!(env.is_empty());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_env_blocks_names_are_read() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("settings.json");
        std::fs::write(&f, r#"{"model":"x","env":{"ANTHROPIC_BASE_URL":"https://gw.example","DISABLE_TELEMETRY":"1"},"permissions":{}}"#).unwrap();
        let mut names = env_names_in(&f);
        names.sort();
        assert_eq!(names, ["ANTHROPIC_BASE_URL", "DISABLE_TELEMETRY"]);
        std::fs::write(&f, "not json").unwrap();
        assert!(env_names_in(&f).is_empty());
        std::fs::write(&f, format!(r#"{{"env":{{"A":"{}"}}}}"#, "x".repeat(70_000))).unwrap();
        assert!(env_names_in(&f).is_empty(), "a file over 64 KiB is not read");
        assert!(env_names_in(&dir.path().join("none.json")).is_empty());
    }
}
