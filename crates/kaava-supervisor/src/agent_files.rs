//! A Team Builder team's subagent files, previewed and written only as the user approved them
//! ("Decided 2026-11-28 (the user): per-individual-subagent models and effort";
//! `kaava_ipc::agent_files`, [`kaava_ipc::FEATURE_AGENT_FILES`]).
//!
//! - [`preview`] renders the team's files (`agents::claude::agent_files::render`), plans the exact
//!   change in the project's `.claude/agents/kaava/` (every file's full text and diff; a file Kaava
//!   didn't write refuses it), asks git whether any of them is committed (refused), and, for the
//!   lead's effort, previews the project's `effortLevel` through the one approved settings write
//!   (`project_model::preview`). It holds the plan under a token and writes nothing.
//! - [`write`] takes the token's plan (once, before it expires), checks the texts the client sent
//!   back are exactly the plan's, and only then has `agent_files::write_files_approved` write them
//!   (it checks every file is still byte for byte as shown). Each write is recorded (which files,
//!   their bytes before, their hashes after: `state::agent_files`); then the preview's settings
//!   change is written through `project_model::write`, with its own token.
//! - Undo is a preview too ([`preview`] with `undo`): every file back to exactly its bytes from
//!   before the project's last write, refused if one changed since. It writes on Approve as any.
//!
//! This module writes nothing itself (S5s holds it: `scripts/repo-safety/rs_static.py`'s
//! `S5_EXTRA`).

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::Result;
use kaava_ipc::{
    ServerMsg,
    agent_files::{AgentFileChange, AgentFilesPreview, AgentFilesRefusal, ApprovedFile},
    playbooks::{Effort, TeamSpec},
    project_model::{ClaudeSettingKey, GitIgnore},
};

use crate::{
    agents::claude::{
        agent_files::{self as files, Entry, Plan},
        local_settings,
    },
    state::{Store, agent_files as rows},
};

/// How long a preview's token is good for.
pub const PREVIEW_TTL: Duration = Duration::from_secs(5 * 60);
/// The most previews held at once (the oldest goes first).
pub const MAX_PENDING: usize = 4;
/// The most recorded writes a reply lists.
pub const MAX_LISTED_WRITES: u32 = 20;

fn refused(reason: AgentFilesRefusal, message: impl Into<String>) -> ServerMsg {
    ServerMsg::AgentFilesRefused { reason, message: message.into() }
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// Claude's own folders, which a project's agent files are never in.
fn homes() -> Vec<PathBuf> {
    local_settings::claude_homes(crate::environment::user_environment().ok().as_ref())
}

/// The `agent_files` reply: the files Kaava wrote that are there now exactly as it wrote them, and
/// the project's recorded writes. `setting`: what became of the lead's `effortLevel`, after a write.
pub fn reply(store: &Arc<Store>, project: &str, setting: Option<String>) -> Result<ServerMsg> {
    let project = project.trim().to_owned();
    let p = project.clone();
    let (known, writes) = store.exec(move |db| Ok((rows::known(db, &p)?, rows::writes(db, &p, MAX_LISTED_WRITES)?)))?;
    let dir = Path::new(&project).join(".claude").join("agents").join(kaava_ipc::agent_files::AGENT_FILES_DIR);
    let mut present: Vec<String> = known
        .iter()
        .filter(|(f, h)| std::fs::read(dir.join(f)).is_ok_and(|b| files::ours(f, &b, Some(h))))
        .map(|(f, _)| f.clone())
        .collect();
    present.sort();
    Ok(ServerMsg::AgentFiles { project, files: present, writes, setting })
}

/// A preview the user has been shown and not yet answered.
struct Pending {
    token: String,
    expires_at: u64,
    project: String,
    plan: Plan,
    /// The settings preview's own token, written on the same Approve.
    setting: Option<String>,
    undo: Option<i64>,
}

/// The previews shown, by token: a write needs one, once.
static PENDING: Mutex<Vec<Pending>> = Mutex::new(Vec::new());

/// Whether git keeps the plan's files out of commits: `Err` when one is tracked (committed, staged
/// or deleted from the index). Reads only, through `git.rs`.
fn git_state(project: &Path, plan: &Plan) -> std::result::Result<GitIgnore, String> {
    use crate::git::{Call, output, read};
    if crate::git::git_exe().is_none() {
        return Ok(GitIgnore::Unknown);
    }
    let Some(top) = read(project, &Call::Where).and_then(|l| l.into_iter().next()) else { return Ok(GitIgnore::NoRepo) };
    let fold = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf()).to_string_lossy().replace('/', "\\").trim_start_matches(r"\\?\").to_lowercase();
    let (top, here) = (fold(Path::new(&top)), fold(project));
    let Some(sub) = here.strip_prefix(&top).map(|s| s.trim_start_matches('\\').replace('\\', "/")) else { return Ok(GitIgnore::Unknown) };
    let base = format!("{}.claude/agents/{}", if sub.is_empty() { String::new() } else { format!("{sub}/") }, kaava_ipc::agent_files::AGENT_FILES_DIR);
    let names: Vec<String> = plan.changes.iter().map(|c| c.file.clone()).chain(plan.unchanged.iter().cloned()).collect();
    let rels: Vec<String> = names.iter().map(|f| format!("{base}/{f}")).collect();
    let input: Vec<u8> = rels.iter().flat_map(|r| format!("{r}\0").into_bytes()).collect();
    let Some(out) = output(project, &Call::CheckIgnore, &input) else { return Ok(GitIgnore::Unknown) };
    let ignored: Vec<String> = String::from_utf8_lossy(&out).split('\0').filter(|s| !s.is_empty()).map(str::to_lowercase).collect();
    let open: Vec<(&String, &String)> = names.iter().zip(&rels).filter(|(_, r)| !ignored.contains(&r.to_lowercase())).collect();
    if open.is_empty() {
        return Ok(GitIgnore::Ignored);
    }
    let status = read(project, &Call::Status).unwrap_or_default();
    for (f, r) in open {
        if crate::project_model::classify(r, plan.dir.join(f).exists(), false, &status).is_err() {
            return Err(format!("{} is tracked by git: Kaava never changes a committed file", plan.dir.join(f).display()));
        }
    }
    // Not ignored yet: the folder's own `.gitignore`, one of the files shown, does that.
    Ok(GitIgnore::NotIgnored)
}

/// The lead's effort as the project's `effortLevel`, previewed through the approved settings write
/// (its own token, held there): the preview, or why there is none.
fn setting_for(project: &str, effort: Option<Effort>) -> (Option<kaava_ipc::project_model::SettingPreview>, Option<String>) {
    let word = match effort {
        None | Some(Effort::Unknown) => return (None, None),
        Some(Effort::Max) => return (None, Some("max isn't a level a settings file takes: type /effort max in the lead's tab (Kaava never types it)".into())),
        Some(e) => crate::playbooks::format::effort_word(e).expect("a known effort"),
    };
    match crate::project_model::preview(project.to_owned(), ClaudeSettingKey::EffortLevel, Some(word.to_owned())) {
        ServerMsg::ClaudeSettingPreview { preview } if preview.diff.is_empty() => (None, Some(format!("the project's effortLevel is already {word}"))),
        ServerMsg::ClaudeSettingPreview { preview } => (Some(preview), None),
        ServerMsg::ProjectModelRefused { message, .. } => (None, Some(format!("the lead's effort can't go in the project's settings: {message}"))),
        _ => (None, None),
    }
}

/// `agent_files_preview`: team `team`'s files (or, with `undo`, that write's undoing), the exact
/// change held under a new token for the user's answer. Nothing is written.
pub fn preview(store: &Arc<Store>, project: String, team: Option<TeamSpec>, isolate: bool, undo: Option<i64>) -> Result<ServerMsg> {
    let project = project.trim().to_owned();
    let at = Path::new(&project);
    let (plan, setting, note) = match (team, undo) {
        (Some(team), None) => {
            if let Err(why) = crate::playbooks::format::check_team(&team) {
                return Ok(refused(AgentFilesRefusal::BadTeam, why));
            }
            let p = project.clone();
            let known = store.exec(move |db| rows::known(db, &p))?;
            let plan = match files::plan(at, &files::render(&team, isolate), &known, &homes()) {
                Ok(p) => p,
                Err((reason, message)) => return Ok(refused(reason, message)),
            };
            let (setting, note) = setting_for(&project, team.lead.effort);
            (plan, setting, note)
        }
        (None, Some(id)) => {
            let p = project.clone();
            let entries = match store.exec(move |db| rows::undo_of(db, &p, id))? {
                rows::UndoOf::Ready(e) => e,
                rows::UndoOf::NotLast => return Ok(refused(AgentFilesRefusal::Stale, "only the project's last change to its agent files can be undone")),
                rows::UndoOf::Missing => return Ok(refused(AgentFilesRefusal::Stale, "Kaava has no such change to this project's agent files")),
            };
            match files::plan_undo(at, &entries, &homes()) {
                Ok(p) => (p, None, Some("the lead's effortLevel stays: undo it from the project's Model and effort".to_owned())),
                Err((reason, message)) => return Ok(refused(reason, message)),
            }
        }
        _ => return Ok(refused(AgentFilesRefusal::BadTeam, "a preview is of a team, or the undo of a write: one of them")),
    };
    let git = match git_state(at, &plan) {
        Ok(g) => g,
        Err(message) => return Ok(refused(AgentFilesRefusal::Committed, message)),
    };
    let (token, expires_at) = (crate::session::new_key(), now_ms() + PREVIEW_TTL.as_millis() as u64);
    let changes = plan.changes.iter().map(|c| AgentFileChange { file: c.file.clone(), agent: c.agent.clone(), action: c.action, text: c.after.as_deref().map(|b| String::from_utf8_lossy(b).into_owned()).unwrap_or_default(), diff: c.diff.clone() }).collect();
    let preview = AgentFilesPreview { token: token.clone(), project: project.clone(), folder: plan.dir.display().to_string(), files: changes, unchanged: plan.unchanged.clone(), setting_note: note, undo, git, expires_at, setting };
    let mut pending = PENDING.lock().unwrap();
    let now = now_ms();
    pending.retain(|p| p.expires_at > now);
    while pending.len() >= MAX_PENDING {
        pending.remove(0);
    }
    pending.push(Pending { token, expires_at, project, setting: preview.setting.as_ref().map(|s| s.token.clone()), plan, undo });
    Ok(ServerMsg::AgentFilesPreview { preview: Box::new(preview) })
}

/// Whether `sent` is exactly the plan's changed files and texts (a removal's text empty), each once.
fn matches(plan: &Plan, sent: &[ApprovedFile]) -> bool {
    sent.len() == plan.changes.len()
        && plan.changes.iter().all(|c| {
            let want = c.after.as_deref().map(|b| String::from_utf8_lossy(b).into_owned()).unwrap_or_default();
            sent.iter().filter(|f| f.file == c.file).count() == 1 && sent.iter().any(|f| f.file == c.file && f.text == want)
        })
}

/// `agent_files_write`: the user approved the preview `token` names, and `sent` are the texts they
/// were shown. Written exactly as shown (`write_files_approved`, which checks every file is
/// unchanged), recorded, then the preview's settings change; answered with a fresh `agent_files`.
/// A token is good once.
pub fn write(store: &Arc<Store>, token: &str, sent: &[ApprovedFile]) -> Result<Vec<ServerMsg>> {
    let taken = {
        let mut pending = PENDING.lock().unwrap();
        pending.iter().position(|p| p.token == token).map(|i| pending.remove(i))
    };
    let stale = || refused(AgentFilesRefusal::Stale, "that change is no longer the one shown: preview it again");
    let Some(p) = taken else { return Ok(vec![stale()]) };
    if p.expires_at <= now_ms() {
        return Ok(vec![stale()]);
    }
    if !matches(&p.plan, sent) {
        return Ok(vec![refused(AgentFilesRefusal::Mismatch, "the files sent are not exactly the ones shown: nothing was written; preview again")]);
    }
    match files::write_files_approved(&p.plan, &homes()) {
        Ok(false) => {}
        Ok(true) => {
            let entries: Vec<Entry> = p.plan.changes.iter().map(|c| Entry { file: c.file.clone(), before: c.before.clone(), after_sha: c.after.as_deref().map(files::sha) }).collect();
            let (project, undo) = (p.project.clone(), p.undo);
            store.exec(move |db| rows::record(db, &project, &entries, undo))?;
        }
        Err((reason, message)) => return Ok(vec![refused(reason, message)]),
    }
    // The lead's effort, as previewed with the files: the approved settings write, its own token.
    let setting = match &p.setting {
        None => None,
        Some(t) => Some(match crate::project_model::write(store, t)?.into_iter().next() {
            Some(ServerMsg::ClaudeSettingWritten { write }) => format!("effortLevel is now {} in {}", write.after.as_deref().unwrap_or("unset").trim_matches('"'), write.file),
            Some(ServerMsg::ProjectModelRefused { message, .. }) => format!("effortLevel wasn't changed: {message}"),
            _ => "effortLevel was already as shown".to_owned(),
        }),
    };
    Ok(vec![reply(store, &p.project, setting)?])
}

#[cfg(test)]
mod tests {
    use kaava_ipc::{
        agent_files::FileAction,
        playbooks::{SubagentPick, TeamLimits, TeamNode},
    };

    use super::*;

    /// The previews are one list here, and one in `project_model` (the lead's effort): the tests
    /// that hold them take turns.
    use crate::project_model::TEST_TURN as HELD;

    fn team() -> TeamSpec {
        let n = |label: &str, subs: &[&str]| TeamNode { label: label.into(), model: Some("opus".into()), effort: Some(Effort::High), subagent_model: Some("opus".into()), subagent_effort: Some(Effort::Medium), subagents: subs.iter().map(|s| (*s).to_owned()).collect(), picks: Vec::new(), tab: true, worktree: false };
        let mut backend = n("Backend lead", &["API"]);
        backend.tab = false;
        backend.picks = vec![SubagentPick { model: Some("sonnet".into()), effort: Some(Effort::Low) }];
        TeamSpec { name: "Shop".into(), lead: n("Lead", &["Researcher"]), teams: vec![backend], limits: TeamLimits { total: 6, parallel: 3 }, agent_files: true }
    }

    fn shown(m: ServerMsg) -> AgentFilesPreview {
        match m {
            ServerMsg::AgentFilesPreview { preview } => *preview,
            other => panic!("{other:?}"),
        }
    }

    fn approved(p: &AgentFilesPreview) -> Vec<ApprovedFile> {
        p.files.iter().map(|f| ApprovedFile { file: f.file.clone(), text: f.text.clone() }).collect()
    }

    fn refusal(r: &[ServerMsg]) -> AgentFilesRefusal {
        match r {
            [ServerMsg::AgentFilesRefused { reason, .. }] => *reason,
            other => panic!("{other:?}"),
        }
    }

    /// No write without the token a preview gave, once, and only of exactly the texts shown; the
    /// lead's effort goes into the project's `effortLevel` on the same Approve.
    #[test]
    fn nothing_is_written_without_the_previews_token_and_exactly_its_texts() {
        let _turn = HELD.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(dir.path()).unwrap());
        let project = tempfile::tempdir().unwrap();
        let at = project.path().display().to_string();
        let folder = project.path().join(".claude").join("agents").join("kaava");
        assert_eq!(refusal(&write(&store, "0b6f2c1e-8d1a-4c3e-9f00-1234567890ab", &[]).unwrap()), AgentFilesRefusal::Stale);
        let p = shown(preview(&store, at.clone(), Some(team()), false, None).unwrap());
        assert!(!project.path().join(".claude").exists(), "a preview writes nothing");
        assert_eq!(p.files.iter().map(|f| (f.file.as_str(), f.action)).collect::<Vec<_>>(), [("kaava-researcher.md", FileAction::Create), ("kaava-backend-lead.md", FileAction::Create), ("kaava-api.md", FileAction::Create), (".gitignore", FileAction::Create)]);
        let setting = p.setting.as_ref().expect("the lead's high as effortLevel");
        assert!(setting.diff.iter().any(|l| l.op == "+" && l.text.contains("\"effortLevel\": \"high\"")), "{:?}", setting.diff);
        // A text that differs by one character from the one shown: nothing written, token spent.
        let mut forged = approved(&p);
        forged[2].text = forged[2].text.replace("sonnet", "opus");
        assert_eq!(refusal(&write(&store, &p.token, &forged).unwrap()), AgentFilesRefusal::Mismatch);
        assert!(!folder.exists());
        assert_eq!(refusal(&write(&store, &p.token, &approved(&p)).unwrap()), AgentFilesRefusal::Stale, "a token is good once");
        // A file left out, or one sent twice: a mismatch too.
        let p = shown(preview(&store, at.clone(), Some(team()), false, None).unwrap());
        assert_eq!(refusal(&write(&store, &p.token, &approved(&p)[1..]).unwrap()), AgentFilesRefusal::Mismatch);
        let p = shown(preview(&store, at.clone(), Some(team()), false, None).unwrap());
        let mut twice = approved(&p);
        twice[0] = twice[1].clone();
        assert_eq!(refusal(&write(&store, &p.token, &twice).unwrap()), AgentFilesRefusal::Mismatch);
        assert!(!folder.exists());
        // Exactly as shown: written, recorded, and the lead's effort in the settings file.
        let p = shown(preview(&store, at.clone(), Some(team()), false, None).unwrap());
        let r = write(&store, &p.token, &approved(&p)).unwrap();
        let [ServerMsg::AgentFiles { files, writes, setting, .. }] = &r[..] else { panic!("{r:?}") };
        assert_eq!(files, &[".gitignore", "kaava-api.md", "kaava-backend-lead.md", "kaava-researcher.md"]);
        assert!(writes.len() == 1 && writes[0].undoable, "{writes:?}");
        assert!(setting.as_deref().is_some_and(|s| s.starts_with("effortLevel is now high")), "{setting:?}");
        for f in &p.files {
            assert_eq!(std::fs::read_to_string(folder.join(&f.file)).unwrap(), f.text);
        }
        assert_eq!(local_settings::read_value(project.path(), "effortLevel").and_then(|v| v.as_str().map(str::to_owned)).as_deref(), Some("high"));
        // Expired: nothing.
        let mut t = team();
        t.lead.subagents.push("Writer".into());
        let later = shown(preview(&store, at.clone(), Some(t), false, None).unwrap());
        PENDING.lock().unwrap().iter_mut().filter(|x| x.token == later.token).for_each(|x| x.expires_at = 0);
        assert_eq!(refusal(&write(&store, &later.token, &approved(&later)).unwrap()), AgentFilesRefusal::Stale);
        assert!(!folder.join("kaava-writer.md").exists());
    }

    /// Undo: a preview of every file back as it was, and Approve; the record's last write only.
    #[test]
    fn undo_restores_the_previous_files_on_approve() {
        let _turn = HELD.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(dir.path()).unwrap());
        let project = tempfile::tempdir().unwrap();
        let at = project.path().display().to_string();
        let folder = project.path().join(".claude").join("agents").join("kaava");
        let mut t = team();
        t.lead.effort = Some(Effort::Max);
        let p = shown(preview(&store, at.clone(), Some(t.clone()), false, None).unwrap());
        assert!(p.setting.is_none() && p.setting_note.as_deref().is_some_and(|n| n.contains("/effort max")), "{p:?}");
        write(&store, &p.token, &approved(&p)).unwrap();
        let first: Vec<(String, String)> = p.files.iter().map(|f| (f.file.clone(), f.text.clone())).collect();
        t.teams[0].picks.clear();
        t.lead.subagents = vec!["Writer".into()];
        let p = shown(preview(&store, at.clone(), Some(t), true, None).unwrap());
        let r = write(&store, &p.token, &approved(&p)).unwrap();
        let [ServerMsg::AgentFiles { writes, .. }] = &r[..] else { panic!("{r:?}") };
        assert!(std::fs::read_to_string(folder.join("kaava-api.md")).unwrap().contains("isolation: worktree"));
        let undo = shown(preview(&store, at.clone(), None, false, Some(writes[0].id)).unwrap());
        assert_eq!(undo.undo, Some(writes[0].id));
        assert!(folder.join("kaava-writer.md").exists(), "a preview writes nothing");
        assert!(matches!(&preview(&store, at.clone(), None, false, Some(writes[1].id)).unwrap(), ServerMsg::AgentFilesRefused { reason: AgentFilesRefusal::Stale, .. }), "only the last write");
        write(&store, &undo.token, &approved(&undo)).unwrap();
        for (f, text) in &first {
            assert_eq!(&std::fs::read_to_string(folder.join(f)).unwrap(), text, "{f} back as it was");
        }
        assert!(!folder.join("kaava-writer.md").exists());
    }
}
