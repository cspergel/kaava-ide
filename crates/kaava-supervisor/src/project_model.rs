//! A project's model and effort for its new Claude tabs (the adapters plan, "Decided 2026-11-27
//! (the user): per-project model and effort"; `kaava_ipc::project_model`).
//!
//! - **Environment first.** [`vars`] gives a new Claude tab in a project's folder its
//!   `ANTHROPIC_MODEL` and `CLAUDE_CODE_EFFORT_LEVEL`, merged into its environment over its launch
//!   profile's by the one shared merge (`profiles::merge_model_effort`, which a playbook step's
//!   override also uses, after this). Never an argument; Kaava never types `/model` or `/effort`.
//!   A running tab keeps what it started with.
//! - **The approved write.** `CLAUDE_CODE_EFFORT_LEVEL` pins a tab's effort (it "takes precedence
//!   over `--effort`, `/effort`"). An effort the user can still change in the tab is the settings
//!   key `effortLevel` only, so Kaava offers to write that one key into the project's
//!   `.claude/settings.local.json`: [`preview`] shows the exact change and holds it under a token;
//!   only [`write`] with that token, which the dialog sends when the user approves, writes it
//!   (`agents::claude::local_settings::write_approved`), and only if the file is byte for byte as
//!   shown. Each write is recorded. Never `~/.claude`, never a committed file.

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::Result;
use kaava_ipc::{
    ServerMsg,
    project_model::{ClaudeSettingKey, GitIgnore, MAX_MODEL, ModelChoice, ProjectModel, ProjectModelRefusal, SettingPreview},
};

use crate::{
    agents::claude::local_settings::{self, Plan, Refused},
    profiles::{EFFORT_VAR, MODEL_VAR},
    state::{Store, profiles as profile_rows, project_models as rows},
};

/// The models the picker offers, Opus first (the user's preference: Opus, at the effort the work
/// needs): Claude Code's documented aliases and the model names its docs give
/// (code.claude.com/docs/en/model-config, read 2026-11-27). Any other alias or model name may be
/// typed ([`model_ok`]).
pub const MODELS: &[(&str, &str)] = &[
    ("opus", "Opus: the latest Opus, for complex reasoning"),
    ("opus[1m]", "Opus with a 1 million token context"),
    ("claude-opus-5-5", "Opus 5.5, pinned"),
    ("opusplan", "Opus while planning, then Sonnet"),
    ("fable", "Fable: the hardest and longest tasks"),
    ("sonnet", "Sonnet: the latest Sonnet, for daily coding"),
    ("sonnet[1m]", "Sonnet with a 1 million token context"),
    ("claude-sonnet-5", "Sonnet 5, pinned"),
    ("haiku", "Haiku: fast, for simple tasks"),
    ("claude-haiku-5-5", "Haiku 5.5, pinned"),
];

/// `CLAUDE_CODE_EFFORT_LEVEL`'s documented levels (code.claude.com/docs/en/env-vars).
pub const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];
/// `effortLevel`'s in a settings file: the same but `max`, which the docs say a settings file
/// doesn't accept (code.claude.com/docs/en/model-config, "Adjust effort level").
pub const LOCAL_EFFORTS: [&str; 4] = ["low", "medium", "high", "xhigh"];

/// How long a preview's token is good for.
pub const PREVIEW_TTL: Duration = Duration::from_secs(5 * 60);
/// The most previews held at once (the oldest goes first).
pub const MAX_PENDING: usize = 8;
/// The most recorded writes a reply lists.
pub const MAX_LISTED_WRITES: u32 = 50;

/// An alias or a model's name: 1 to [`MAX_MODEL`] of `A-Z a-z 0-9 . _ - [ ]` (as a playbook
/// step's), so nothing reads as more than one value.
pub fn model_ok(m: &str) -> bool {
    !m.is_empty() && m.len() <= MAX_MODEL && m.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-[]".contains(&b))
}

/// The environment a new Claude tab in folder `cwd` gets from its project's setting, by the shared
/// merge's names: none without a store, a folder, or a setting.
pub fn vars(store: Option<&Arc<Store>>, cwd: Option<&str>) -> Vec<(&'static str, String)> {
    let (Some(store), Some(cwd)) = (store, cwd.map(str::trim).filter(|c| !c.is_empty())) else { return Vec::new() };
    let cwd = cwd.to_owned();
    let (model, effort) = store.exec(move |db| rows::get(db, &cwd)).unwrap_or((None, None));
    crate::profiles::model_effort_vars(model.as_deref(), effort.as_deref())
}

/// Merges `vars` into a new tab's spec, over its profile's (the shared merge).
pub fn apply(spec: &mut crate::pty::SpawnSpec, vars: &[(&'static str, String)]) {
    if vars.is_empty() {
        return;
    }
    if let Some(env) = spec.env.as_mut() {
        crate::profiles::merge_model_effort(env, vars);
    }
}

fn refused(reason: ProjectModelRefusal, message: impl Into<String>) -> ServerMsg {
    ServerMsg::ProjectModelRefused { reason, message: message.into() }
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// Claude's own folders, which a project-local file is never in.
fn homes() -> Vec<PathBuf> {
    local_settings::claude_homes(crate::environment::user_environment().ok().as_ref())
}

/// The `project_models` reply: every project with a setting (and `asked`, even with none), each
/// with what its default profile and the user's Claude settings set of the same names, and its
/// local `effortLevel`; the picker's models and efforts; the recorded writes.
pub fn reply(store: &Arc<Store>, asked: Option<&str>) -> Result<ServerMsg> {
    let asked = asked.map(|a| a.trim().to_owned()).filter(|a| !a.is_empty());
    let (mut list, writes, profile_sets) = store.exec({
        let asked = asked.clone();
        move |db| {
            let mut list = rows::list(db)?;
            if let Some(a) = &asked
                && !list.iter().any(|p| p.project == *a)
            {
                list.push(ProjectModel::new(a, None, None));
            }
            let mut sets = Vec::new();
            for p in &list {
                let names = match profile_rows::project_default(db, &p.project)? {
                    Some(id) => profile_rows::get(db, &id)?.map(|pr| pr.set.into_iter().map(|v| v.name).collect::<Vec<_>>()).unwrap_or_default(),
                    None => Vec::new(),
                };
                sets.push(names);
            }
            Ok((list, rows::writes(db, MAX_LISTED_WRITES)?, sets))
        }
    })?;
    // The user's own Claude settings' `env` names (read only; a test never reads the real folder).
    let user_env = crate::agents::claude::claude_dir(None).map(|d| crate::profiles::env_names_in(&d.join("settings.json"))).unwrap_or_default();
    let ours = |names: &[String]| -> Vec<String> { [MODEL_VAR, EFFORT_VAR].iter().filter(|v| names.iter().any(|n| n.eq_ignore_ascii_case(v))).map(|v| (*v).to_owned()).collect() };
    for (p, names) in list.iter_mut().zip(profile_sets) {
        p.profile_sets = ours(&names);
        p.settings_win = ours(&user_env);
        p.local_effort = local_settings::read_value(Path::new(&p.project), ClaudeSettingKey::EffortLevel.json_key()).and_then(|v| v.as_str().map(str::to_owned));
    }
    let models = MODELS.iter().map(|(id, label)| ModelChoice { id: (*id).into(), label: (*label).into() }).collect();
    Ok(ServerMsg::ProjectModels { list, models, efforts: EFFORTS.map(String::from).to_vec(), writes })
}

/// `project_model_set`: checked, then kept for the folder's new Claude tabs.
pub fn set(store: &Arc<Store>, project: String, model: Option<String>, effort: Option<String>) -> Result<Vec<ServerMsg>> {
    let project = project.trim().to_owned();
    if !Path::new(&project).is_absolute() {
        return Ok(vec![refused(ProjectModelRefusal::NotAFolder, format!("{project} isn't a folder"))]);
    }
    let model = model.map(|m| m.trim().to_owned()).filter(|m| !m.is_empty());
    let effort = effort.map(|e| e.trim().to_owned()).filter(|e| !e.is_empty());
    if let Some(m) = &model
        && !model_ok(m)
    {
        return Ok(vec![refused(ProjectModelRefusal::BadValue, format!("a model is an alias or a model's name: 1 to {MAX_MODEL} of A-Z a-z 0-9 . _ - [ ]"))]);
    }
    if let Some(e) = &effort
        && !EFFORTS.contains(&e.as_str())
    {
        return Ok(vec![refused(ProjectModelRefusal::BadValue, format!("an effort is one of {}", EFFORTS.join(", ")))]);
    }
    let p = project.clone();
    store.exec(move |db| rows::set(db, &p, model.as_deref(), effort.as_deref()))?;
    Ok(vec![reply(store, Some(&project))?])
}

/// A preview the user has been shown and not yet answered.
struct Pending {
    token: String,
    expires_at: u64,
    plan: Plan,
    project: String,
    key: ClaudeSettingKey,
    /// The write this plan undoes (`None`: an ordinary change).
    undo: Option<i64>,
}

/// The previews shown, by token: a write needs one, once.
static PENDING: Mutex<Vec<Pending>> = Mutex::new(Vec::new());

/// Tests that hold previews in [`PENDING`] take turns (this module's, and `agent_files`'s, whose
/// previews hold one here for the lead's effort).
#[cfg(test)]
pub(crate) static TEST_TURN: Mutex<()> = Mutex::new(());

/// The file is tracked by git: committed, staged, or deleted from the index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tracked;

/// Whether git keeps `rel` (`/`-separated, relative to the repository's root) out of commits, from
/// what `check-ignore` and `status --porcelain=v2` said of it: `Err` when it is tracked (committed,
/// staged or deleted from the index). `ignored`: `check-ignore` named it (git never names a
/// tracked file). `status`: the status's lines; an untracked folder holding it counts as untracked.
pub fn classify(rel: &str, exists: bool, ignored: bool, status: &[String]) -> std::result::Result<GitIgnore, Tracked> {
    if ignored {
        return Ok(GitIgnore::Ignored);
    }
    let rel = rel.to_lowercase();
    let mut untracked = false;
    for l in status {
        let low = l.to_lowercase();
        if let Some(p) = low.strip_prefix("? ") {
            if p == rel || (p.ends_with('/') && rel.starts_with(p)) {
                untracked = true;
            }
        } else if (low.starts_with("1 ") || low.starts_with("2 ") || low.starts_with("u ")) && (low.ends_with(&format!(" {rel}")) || low.contains(&format!(" {rel}\t"))) {
            return Err(Tracked);
        }
    }
    if exists && !untracked { Err(Tracked) } else { Ok(GitIgnore::NotIgnored) }
}

/// Where git stands on `file` in the project in folder `project` (reads only, through `git.rs`).
fn git_state(project: &Path, file: &Path) -> std::result::Result<GitIgnore, Refused> {
    use crate::git::{Call, output, read};
    if crate::git::git_exe().is_none() {
        return Ok(GitIgnore::Unknown);
    }
    let Some(top) = read(project, &Call::Where).and_then(|l| l.into_iter().next()) else { return Ok(GitIgnore::NoRepo) };
    let fold = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf()).to_string_lossy().replace('/', "\\").trim_start_matches(r"\\?\").to_lowercase();
    let (top, here) = (fold(Path::new(&top)), fold(project));
    let Some(sub) = here.strip_prefix(&top).map(|s| s.trim_start_matches('\\').replace('\\', "/")) else { return Ok(GitIgnore::Unknown) };
    let rel = if sub.is_empty() { format!(".claude/{}", local_settings::FILE) } else { format!("{sub}/.claude/{}", local_settings::FILE) };
    let ignored = match output(project, &Call::CheckIgnore, format!("{rel}\0").as_bytes()) {
        Some(out) => !out.is_empty(),
        None => return Ok(GitIgnore::Unknown),
    };
    let status = if ignored { Vec::new() } else { read(project, &Call::Status).unwrap_or_default() };
    classify(&rel, file.exists(), ignored, &status).map_err(|_| (ProjectModelRefusal::Committed, format!("{} is tracked by git: Kaava never changes a committed settings file", file.display())))
}

/// `claude_setting_preview`: the exact change, held under a new token for the user's answer.
/// Nothing is written.
pub fn preview(project: String, key: ClaudeSettingKey, value: Option<String>) -> ServerMsg {
    let project = project.trim().to_owned();
    if let Some(v) = &value
        && !LOCAL_EFFORTS.contains(&v.as_str())
    {
        return refused(ProjectModelRefusal::BadValue, format!("effortLevel is one of {} in a settings file (not max)", LOCAL_EFFORTS.join(", ")));
    }
    match local_settings::plan(Path::new(&project), key.json_key(), value.as_deref(), &homes()) {
        Ok(plan) => hold(project, key, value, plan, None),
        Err((reason, message)) => refused(reason, message),
    }
}

/// `claude_setting_preview` with `undo`: the exact change undoing write `id` would make
/// (`local_settings::plan_undo`), held under a new token as any preview, so only Approve, with
/// it, writes it. Only the last write to the project's file, whose record keeps the file's bytes.
/// Nothing is written.
pub fn undo_preview(store: &Arc<Store>, project: String, key: ClaudeSettingKey, value: Option<String>, id: i64) -> Result<ServerMsg> {
    let project = project.trim().to_owned();
    if value.is_some() {
        return Ok(refused(ProjectModelRefusal::BadValue, "an undo sets no value of its own"));
    }
    let (file, rec) = match store.exec(move |db| rows::undo_of(db, id))? {
        rows::UndoOf::Ready { project: p, file, rec } if p == project => (file, rec),
        rows::UndoOf::NotLast => return Ok(refused(ProjectModelRefusal::Stale, "only the last change Kaava made to this file can be undone")),
        rows::UndoOf::NotKept => return Ok(refused(ProjectModelRefusal::Stale, "that change's record doesn't keep the file as it was, so it can't be undone")),
        _ => return Ok(refused(ProjectModelRefusal::Stale, "Kaava has no such change to this project's settings")),
    };
    let plan = match local_settings::plan_undo(Path::new(&project), key.json_key(), &rec, &homes()) {
        Ok(p) => p,
        Err((reason, message)) => return Ok(refused(reason, message)),
    };
    if plan.file.display().to_string() != file {
        return Ok(refused(ProjectModelRefusal::Stale, "that change was to another file"));
    }
    Ok(hold(project, key, None, plan, Some(id)))
}

/// Putting the project's `effortLevel` back as it was before settings write `id`, the one an agent
/// files Approve made for the lead's effort (`agent_files`: its Undo, and Stop using them).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Restore {
    /// The exact change, held under its own token as any preview (an undo of `id`: its record says
    /// so, and an undo is never undone, so the Model and effort dialog can't flip it back).
    Shown(SettingPreview),
    /// `effortLevel` is already as it was before (put back from Model and effort, or by hand).
    AlreadyBack,
    /// It can't be put back, in words: it holds another value now than that write left, or the
    /// file can't be changed.
    Refused(String),
}

/// Write `id`'s record, and the key's value before it, after it and now (parsed JSON; `None`:
/// absent). `None`: no such write in project `project`.
type EffortNow = (rows::Written, Option<serde_json::Value>, Option<serde_json::Value>, Option<serde_json::Value>);
fn effort_now(store: &Arc<Store>, project: &str, id: i64) -> Result<Option<EffortNow>> {
    let Some(w) = store.exec(move |db| rows::written(db, id))?.filter(|w| w.project == project) else { return Ok(None) };
    let parse = |t: &Option<String>| t.as_deref().and_then(|t| serde_json::from_str::<serde_json::Value>(t).ok());
    let (before, after) = (parse(&w.before), parse(&w.after));
    let now = local_settings::read_value(Path::new(project), ClaudeSettingKey::EffortLevel.json_key());
    Ok(Some((w, before, after, now)))
}

/// Whether `effortLevel` still holds what settings write `id` gave it, and that differs from what
/// was there before: what [`restore_preview`] would show a change for. Reads only.
pub fn restorable(store: &Arc<Store>, project: &str, id: i64) -> Result<bool> {
    Ok(effort_now(store, project.trim(), id)?.is_some_and(|(_, before, after, now)| now == after && now != before))
}

/// The value as words: `high`, or `unset`.
fn words(v: &Option<serde_json::Value>) -> String {
    v.as_ref().map_or_else(|| "unset".to_owned(), |v| v.as_str().map_or_else(|| v.to_string(), str::to_owned))
}

/// The exact change putting `effortLevel` back as it was before settings write `id` (absent stays
/// absent), by its value: only while the key still holds exactly what that write gave it (the
/// file's other keys may have changed since). Held under a new token as any preview, as the undo
/// of `id`, so [`write`] records it as one. Nothing is written.
pub fn restore_preview(store: &Arc<Store>, project: &str, id: i64) -> Result<Restore> {
    let project = project.trim().to_owned();
    let Some((w, before, after, now)) = effort_now(store, &project, id)? else { return Ok(Restore::Refused("Kaava has no record of that change to the project's effortLevel".into())) };
    if now == before {
        return Ok(Restore::AlreadyBack);
    }
    if now != after {
        return Ok(Restore::Refused(format!(
            "the project's effortLevel is {} now, not {} as that Approve left it, so Kaava can't put it back to {}: it leaves the files and the setting as they are (change effortLevel in the project's Model and effort, then Undo again)",
            words(&now),
            words(&after),
            words(&before)
        )));
    }
    let (at, key) = (Path::new(&project), ClaudeSettingKey::EffortLevel);
    let plan = match &before {
        // That write made the file: the key goes, and the file too if nothing else is in it.
        None if w.created == Some(true) => local_settings::plan_undo(at, key.json_key(), &local_settings::Recorded { before: None, after: Vec::new(), after_value: w.after.clone(), created: true }, &homes()),
        None => local_settings::plan(at, key.json_key(), None, &homes()),
        Some(serde_json::Value::String(s)) => local_settings::plan(at, key.json_key(), Some(s), &homes()),
        Some(other) => return Ok(Restore::Refused(format!("the project's effortLevel was {other} before, which isn't a value Kaava writes back"))),
    };
    let plan = match plan {
        Ok(p) => p,
        Err((_, message)) => return Ok(Restore::Refused(message)),
    };
    if plan.file.display().to_string() != w.file {
        return Ok(Restore::Refused("that change was to another file".into()));
    }
    let value = before.as_ref().and_then(serde_json::Value::as_str).map(str::to_owned);
    Ok(match hold(project, key, value, plan, Some(id)) {
        ServerMsg::ClaudeSettingPreview { preview } => Restore::Shown(preview),
        ServerMsg::ProjectModelRefused { message, .. } => Restore::Refused(message),
        other => Restore::Refused(format!("{other:?}")),
    })
}

/// Git's word on `plan`'s file (a committed one refused), then the plan held under a new token for
/// the user's answer, and shown.
fn hold(project: String, key: ClaudeSettingKey, value: Option<String>, plan: Plan, undo: Option<i64>) -> ServerMsg {
    let git = match git_state(Path::new(&project), &plan.file) {
        Ok(g) => g,
        Err((reason, message)) => return refused(reason, message),
    };
    let (token, expires_at) = (crate::session::new_key(), now_ms() + PREVIEW_TTL.as_millis() as u64);
    let creates = plan.before.is_none() && !plan.unchanged();
    let preview = SettingPreview { token: token.clone(), project: project.clone(), file: plan.file.display().to_string(), key, value, creates, diff: plan.diff.clone(), undo, removes: plan.remove, git, expires_at };
    let mut pending = PENDING.lock().unwrap();
    let now = now_ms();
    pending.retain(|p| p.expires_at > now);
    while pending.len() >= MAX_PENDING {
        pending.remove(0);
    }
    pending.push(Pending { token, expires_at, plan, project, key, undo });
    ServerMsg::ClaudeSettingPreview { preview }
}

/// `claude_setting_write`: the user approved the preview `token` names. Written exactly as shown
/// (`write_approved`, which checks the file is unchanged), recorded, and answered with the record
/// and a fresh `project_models`. A token is good once.
pub fn write(store: &Arc<Store>, token: &str) -> Result<Vec<ServerMsg>> {
    let taken = {
        let mut pending = PENDING.lock().unwrap();
        pending.iter().position(|p| p.token == token).map(|i| pending.remove(i))
    };
    let stale = || refused(ProjectModelRefusal::Stale, "that change is no longer the one shown: preview it again");
    let Some(p) = taken else { return Ok(vec![stale()]) };
    if p.expires_at <= now_ms() {
        return Ok(vec![stale()]);
    }
    match local_settings::write_approved(&p.plan, &homes()) {
        Ok(false) => Ok(vec![reply(store, Some(&p.project))?]),
        Ok(true) => {
            let (project, file, old, new) = (p.project.clone(), p.plan.file.display().to_string(), p.plan.old_value.clone(), p.plan.new_value.clone());
            let (key, undo, plan) = (p.key, p.undo, p.plan.clone());
            let write = store.exec(move |db| {
                // The file around the write, kept for its undo: an undo's own record is never undone.
                let change = rows::Change { before: plan.before.as_deref(), after: (!plan.remove).then_some(plan.after.as_slice()), created: plan.before.is_none(), undoes: undo };
                rows::record_write(db, &project, &file, key, old.as_deref(), new.as_deref(), change)
            })?;
            Ok(vec![ServerMsg::ClaudeSettingWritten { write }, reply(store, Some(&p.project))?])
        }
        Err((reason, message)) => Ok(vec![refused(reason, message)]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_is_a_plain_name_and_the_list_puts_opus_first() {
        for ok in ["opus", "sonnet[1m]", "claude-opus-5-5", &"a".repeat(MAX_MODEL)] {
            assert!(model_ok(ok), "{ok}");
        }
        for bad in ["", "opus --x", "a=b", "op us", "opus;rm", &"a".repeat(MAX_MODEL + 1)] {
            assert!(!model_ok(bad), "{bad:?}");
        }
        assert_eq!(MODELS[0].0, "opus");
        assert!(MODELS.iter().all(|(id, _)| model_ok(id)));
        assert!(!LOCAL_EFFORTS.contains(&"max") && EFFORTS.contains(&"max"));
    }

    #[test]
    fn git_says_ignored_untracked_or_committed() {
        let rel = ".claude/settings.local.json";
        assert_eq!(classify(rel, true, true, &[]), Ok(GitIgnore::Ignored));
        assert_eq!(classify(rel, false, false, &[]), Ok(GitIgnore::NotIgnored), "a new file would be untracked");
        assert_eq!(classify(rel, true, false, &["? .claude/settings.local.json".into()]), Ok(GitIgnore::NotIgnored));
        assert_eq!(classify(rel, true, false, &["? .claude/".into()]), Ok(GitIgnore::NotIgnored), "in an untracked folder");
        assert_eq!(classify(rel, true, false, &["? .claude-x/".into()]), Err(Tracked), "another folder");
        assert_eq!(classify(rel, true, false, &[]), Err(Tracked), "tracked, unchanged");
        assert_eq!(classify(rel, true, false, &["1 .M N... 100644 100644 100644 a b .claude/settings.local.json".into()]), Err(Tracked), "tracked, changed");
        assert_eq!(classify(rel, false, false, &["1 D. N... 100644 000000 000000 a b .claude/settings.local.json".into()]), Err(Tracked), "deleted from the index");
        assert_eq!(classify("web/.claude/settings.local.json", true, false, &["? web/.claude/Settings.Local.json".into()]), Ok(GitIgnore::NotIgnored), "case aside");
        // Renamed to it, and unmerged: tracked too (`2` and `u` entries, not only `1`). Absent on
        // disk, so the entry alone decides.
        assert_eq!(classify(rel, false, false, &["2 RD N... 100644 100644 000000 a b R100 .claude/settings.local.json\told.json".into()]), Err(Tracked), "renamed to it");
        assert_eq!(classify(rel, false, false, &["u UD N... 100644 100644 000000 100644 a b c .claude/settings.local.json".into()]), Err(Tracked), "unmerged");
        // Only those entries say tracked: another line that ends with the path does not.
        assert_eq!(classify(rel, false, false, &["! .claude/settings.local.json".into()]), Ok(GitIgnore::NotIgnored), "an ignored entry is not a tracked one");
    }

    /// The previews are one list: its tests take turns.
    use super::TEST_TURN as HELD;

    fn held_tokens() -> Vec<String> {
        PENDING.lock().unwrap().iter().map(|p| p.token.clone()).collect()
    }

    /// A preview is held until it expires, and at most [`MAX_PENDING`] at once, the oldest going first.
    #[test]
    fn previews_are_held_until_they_expire_and_at_most_eight() {
        let _turn = HELD.lock().unwrap_or_else(|e| e.into_inner());
        PENDING.lock().unwrap().clear();
        let project = tempfile::tempdir().unwrap();
        let shown = || match preview(project.path().display().to_string(), ClaudeSettingKey::EffortLevel, Some("high".into())) {
            ServerMsg::ClaudeSettingPreview { preview } => preview.token,
            other => panic!("{other:?}"),
        };
        let tokens: Vec<String> = (0..MAX_PENDING).map(|_| shown()).collect();
        assert_eq!(held_tokens(), tokens, "every one held, at the limit");
        let ninth = shown();
        assert_eq!(held_tokens(), [&tokens[1..], std::slice::from_ref(&ninth)].concat(), "one past: the oldest goes");
        // An expired one goes at the next preview; the live ones stay.
        PENDING.lock().unwrap().iter_mut().filter(|p| p.token == tokens[1]).for_each(|p| p.expires_at = 0);
        let tenth = shown();
        assert_eq!(held_tokens(), [&tokens[2..], &[ninth, tenth]].concat());
        PENDING.lock().unwrap().clear();
    }

    /// A write needs a token a preview gave, once, before it expires; nothing is written without one.
    #[test]
    fn no_write_without_a_previewed_token_and_never_twice() {
        let _turn = HELD.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(dir.path()).unwrap());
        let project = tempfile::tempdir().unwrap();
        let file = project.path().join(".claude").join(local_settings::FILE);
        // No preview: no write.
        let r = write(&store, "0b6f2c1e-8d1a-4c3e-9f00-1234567890ab").unwrap();
        assert!(matches!(&r[..], [ServerMsg::ProjectModelRefused { reason: ProjectModelRefusal::Stale, .. }]), "{r:?}");
        assert!(!file.exists());
        let ServerMsg::ClaudeSettingPreview { preview: shown } = preview(project.path().display().to_string(), ClaudeSettingKey::EffortLevel, Some("high".into())) else { panic!() };
        assert!(!file.exists(), "a preview writes nothing");
        assert!(shown.creates, "no file yet: it would be made");
        let ttl = PREVIEW_TTL.as_millis() as u64;
        assert!(shown.expires_at > now_ms() && shown.expires_at <= now_ms() + ttl, "good for {ttl} ms, no more");
        // A token it didn't give: no write.
        let r = write(&store, &format!("{}x", shown.token)).unwrap();
        assert!(matches!(&r[..], [ServerMsg::ProjectModelRefused { reason: ProjectModelRefusal::Stale, .. }]));
        assert!(!file.exists());
        let r = write(&store, &shown.token).unwrap();
        assert!(matches!(&r[..], [ServerMsg::ClaudeSettingWritten { .. }, ServerMsg::ProjectModels { .. }]), "{r:?}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{\n  \"effortLevel\": \"high\"\n}\n");
        let ServerMsg::ProjectModels { writes, list, .. } = &r[1] else { unreachable!() };
        assert_eq!((writes.len(), writes[0].after.as_deref(), list[0].local_effort.as_deref()), (1, Some("\"high\""), Some("high")));
        // Once only.
        assert!(matches!(&write(&store, &shown.token).unwrap()[..], [ServerMsg::ProjectModelRefused { reason: ProjectModelRefusal::Stale, .. }]));
        // Expired.
        let ServerMsg::ClaudeSettingPreview { preview: later } = preview(project.path().display().to_string(), ClaudeSettingKey::EffortLevel, Some("low".into())) else { panic!() };
        assert!(!later.creates, "the file exists now: changed, not made");
        PENDING.lock().unwrap().iter_mut().filter(|p| p.token == later.token).for_each(|p| p.expires_at = 0);
        assert!(matches!(&write(&store, &later.token).unwrap()[..], [ServerMsg::ProjectModelRefused { reason: ProjectModelRefusal::Stale, .. }]));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{\n  \"effortLevel\": \"high\"\n}\n", "unchanged");
        // `max` isn't a settings file's level; nothing is held for it.
        assert!(matches!(preview(project.path().display().to_string(), ClaudeSettingKey::EffortLevel, Some("max".into())), ServerMsg::ProjectModelRefused { reason: ProjectModelRefusal::BadValue, .. }));
    }
}
