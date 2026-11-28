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
//!   their bytes before, their hashes after, and the settings write made with them:
//!   `state::agent_files`). The preview's settings change is written through
//!   `project_model::write`, with its own token, once the files are as shown; if it refuses, the
//!   files go back as they were (all or nothing).
//! - Undo is a preview too ([`preview`] with `undo`): every file back to exactly its bytes from
//!   before the project's last write, refused if one changed since, **and** the lead's
//!   `effortLevel` back to its value before that same Approve (absent stays absent;
//!   `project_model::restore_preview`), in one preview and one Approve, all or nothing. If the key
//!   holds another value now than that Approve left, the whole undo is refused; if it is already
//!   back (undone from Model and effort, or by hand), only the files go back, with a note.
//! - Stop using them ([`preview`] with `undo` and `effort_only`): only that `effortLevel` back; the
//!   files and their record (and so their Undo) stay as they are.
//!
//! **A Chief of Staff lead in its own worktree** (the plan's "E2E fixes, 2026-11-28", B3): a
//! session in `.claude/worktrees/<name>` that started before the Approve didn't see the files
//! written into the main checkout's `.claude/agents/kaava/` ("agent type … was not found"), most
//! likely because Claude Code reloads agent files from the session's own project folder only. So a
//! team preview that names its `lead` ([`preview_with`]) plans the identical files for the lead
//! worktree's `.claude/agents/kaava/` too, with the same checks (a file Kaava didn't write refuses
//! it, a committed file refuses it); they are shown in the same preview, written by the same
//! `write_files_approved` inside the project's own all-or-nothing write, recorded as a write of
//! that folder naming the project's (`state::agent_files::record_mirror`), and put back by the
//! same Undo. If the worktree is gone by the Undo, only the project's files go back, with a note.
//!
//! **The two undo records.** The settings write that puts `effortLevel` back is recorded as the
//! undo of the Approve's settings write, and an undo is never undone, so afterwards the project's
//! Model and effort dialog offers no Undo for the file (it can't flip `effortLevel` back to the
//! team's value behind the agent files' back) until the user changes it there again. The other
//! way round, undoing the effort from the dialog first leaves the agent files' Undo to the files.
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
    agent_files::{AgentFileChange, AgentFilesPreview, AgentFilesRefusal, ApprovedFile, MirrorPreview},
    playbooks::{Effort, TeamSpec},
    project_model::{ClaudeSettingKey, GitIgnore},
};

use crate::{
    agents::claude::{
        agent_files::{self as files, Entry, Plan},
        local_settings,
    },
    project_model::Restore,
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
    let (known, writes, last) = store.exec(move |db| Ok((rows::known(db, &p)?, rows::writes(db, &p, MAX_LISTED_WRITES)?, rows::last_setting(db, &p)?)))?;
    // The newest Approve that set the lead's effortLevel, while the key still holds that value.
    let effort_back = match last {
        Some((id, setting)) if crate::project_model::restorable(store, &project, setting)? => Some(id),
        _ => None,
    };
    let dir = Path::new(&project).join(".claude").join("agents").join(kaava_ipc::agent_files::AGENT_FILES_DIR);
    let mut present: Vec<String> = known
        .iter()
        .filter(|(f, h)| std::fs::read(dir.join(f)).is_ok_and(|b| files::ours(f, &b, Some(h))))
        .map(|(f, _)| f.clone())
        .collect();
    present.sort();
    Ok(ServerMsg::AgentFiles { project, files: present, writes, setting, effort_back })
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
    /// Only the lead's effortLevel back (Stop using them): the files' record is left as it is.
    effort_only: bool,
    /// The same change in the lead's own worktree: the worktree write it undoes (for an Undo), and
    /// its plan.
    mirror: Option<(Option<i64>, Plan)>,
}

/// A plan's changes as the preview shows them.
fn shown_changes(plan: &Plan) -> Vec<AgentFileChange> {
    plan.changes.iter().map(|c| AgentFileChange { file: c.file.clone(), agent: c.agent.clone(), action: c.action, text: c.after.as_deref().map(|b| String::from_utf8_lossy(b).into_owned()).unwrap_or_default(), diff: c.diff.clone() }).collect()
}

/// A refusal about the lead's worktree, said so.
fn in_worktree((reason, message): files::Refused) -> ServerMsg {
    refused(reason, format!("in the lead's worktree: {message}"))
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
pub fn preview(store: &Arc<Store>, project: String, team: Option<TeamSpec>, isolate: bool, undo: Option<i64>, effort_only: bool) -> Result<ServerMsg> {
    preview_with(store, project, team, isolate, undo, effort_only, None)
}

/// [`preview`], and for a team, the same files in `mirror` too: the project's place in its lead's
/// own worktree (`cos::roots::worktree_root`; see the module docs). An Undo finds its worktree
/// write from the record.
pub fn preview_with(store: &Arc<Store>, project: String, team: Option<TeamSpec>, isolate: bool, undo: Option<i64>, effort_only: bool, mirror: Option<PathBuf>) -> Result<ServerMsg> {
    let project = project.trim().to_owned();
    let at = Path::new(&project);
    let mut gone = false;
    let mut mirrored: Option<(Option<i64>, Plan)> = None;
    let (plan, setting, note) = match (team, undo) {
        (Some(team), None) => {
            if let Err(why) = crate::playbooks::format::check_team(&team) {
                return Ok(refused(AgentFilesRefusal::BadTeam, why));
            }
            let p = project.clone();
            let known = store.exec(move |db| rows::known(db, &p))?;
            let rendered = files::render(&team, isolate);
            let plan = match files::plan(at, &rendered, &known, &homes()) {
                Ok(p) => p,
                Err((reason, message)) => return Ok(refused(reason, message)),
            };
            if let Some(m) = mirror.filter(|m| plain_key(m) != plain_key(at)) {
                let k = m.to_string_lossy().into_owned();
                let known = store.exec(move |db| rows::known(db, &k))?;
                match files::plan(&m, &rendered, &known, &homes()) {
                    Ok(p) => mirrored = Some((None, p)),
                    Err(why) => return Ok(in_worktree(why)),
                }
            }
            let (setting, note) = setting_for(&project, team.lead.effort);
            (plan, setting, note)
        }
        (None, Some(id)) => {
            let p = project.clone();
            let (undo_of, setting) = store.exec(move |db| Ok((rows::undo_of(db, &p, id)?, rows::setting_of(db, &p, id)?)))?;
            // Stop using them: only the lead's effortLevel back, the files left as they are.
            let entries = match undo_of {
                _ if effort_only => Vec::new(),
                rows::UndoOf::Ready(e) => e,
                rows::UndoOf::NotLast => return Ok(refused(AgentFilesRefusal::Stale, "only the project's last change to its agent files can be undone")),
                rows::UndoOf::Missing => return Ok(refused(AgentFilesRefusal::Stale, "Kaava has no such change to this project's agent files")),
            };
            let plan = match files::plan_undo(at, &entries, &homes()) {
                Ok(p) => p,
                Err((reason, message)) => return Ok(refused(reason, message)),
            };
            // The same Approve's write in the lead's worktree: back too, while it is as left.
            if !effort_only && let Some((mid, folder)) = store.exec(move |db| rows::mirror_of(db, id))? {
                if Path::new(&folder).is_dir() {
                    let f = folder.clone();
                    match store.exec(move |db| rows::undo_of(db, &f, mid))? {
                        rows::UndoOf::Ready(e) => match files::plan_undo(Path::new(&folder), &e, &homes()) {
                            Ok(p) => mirrored = Some((Some(mid), p)),
                            Err(why) => return Ok(in_worktree(why)),
                        },
                        _ => return Ok(refused(AgentFilesRefusal::Stale, "the lead's worktree's agent files changed since that Approve: Kaava leaves every file as it is")),
                    }
                } else {
                    gone = true;
                }
            }
            // The lead's effortLevel that same Approve wrote, back as it was before it, in the same
            // preview: all or nothing, so a conflicting change refuses the whole undo.
            let (setting, note) = match setting.map(|s| crate::project_model::restore_preview(store, &project, s)).transpose()? {
                None if effort_only => return Ok(refused(AgentFilesRefusal::Stale, "that change didn't set the project's effortLevel")),
                None => (None, None),
                Some(Restore::Shown(s)) => (Some(s), None),
                Some(Restore::AlreadyBack) if effort_only => return Ok(refused(AgentFilesRefusal::Stale, "the project's effortLevel is already as it was before that change")),
                Some(Restore::AlreadyBack) => (None, Some("the project's effortLevel is already as it was before that change".to_owned())),
                Some(Restore::Refused(message)) => return Ok(refused(AgentFilesRefusal::Stale, message)),
            };
            (plan, setting, note)
        }
        _ => return Ok(refused(AgentFilesRefusal::BadTeam, "a preview is of a team, or the undo of a write: one of them")),
    };
    let git = match git_state(at, &plan) {
        Ok(g) => g,
        Err(message) => return Ok(refused(AgentFilesRefusal::Committed, message)),
    };
    if let Some((_, m)) = &mirrored
        && let Err(message) = git_state(&m.project, m)
    {
        return Ok(refused(AgentFilesRefusal::Committed, format!("in the lead's worktree: {message}")));
    }
    let note = match (gone, note) {
        (false, n) => n,
        (true, None) => Some(GONE.to_owned()),
        (true, Some(n)) => Some(format!("{n}; {GONE}")),
    };
    let (token, expires_at) = (crate::session::new_key(), now_ms() + PREVIEW_TTL.as_millis() as u64);
    let mirror = mirrored.as_ref().map(|(_, m)| MirrorPreview { folder: m.dir.display().to_string(), files: shown_changes(m), unchanged: m.unchanged.clone() });
    let preview = AgentFilesPreview { token: token.clone(), project: project.clone(), folder: plan.dir.display().to_string(), files: shown_changes(&plan), unchanged: plan.unchanged.clone(), setting_note: note, undo, git, expires_at, setting, mirror };
    let mut pending = PENDING.lock().unwrap();
    let now = now_ms();
    pending.retain(|p| p.expires_at > now);
    while pending.len() >= MAX_PENDING {
        pending.remove(0);
    }
    pending.push(Pending { token, expires_at, project, setting: preview.setting.as_ref().map(|s| s.token.clone()), plan, undo, effort_only: effort_only && undo.is_some(), mirror: mirrored });
    Ok(ServerMsg::AgentFilesPreview { preview: Box::new(preview) })
}

/// An Undo's note when the lead's worktree is gone.
const GONE: &str = "the lead's worktree is gone, so only the project's files go back";

/// A folder as a key (its case and its slashes).
fn plain_key(p: &Path) -> String {
    crate::plan_watch::key_of(&p.to_string_lossy())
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
/// were shown (`mirror_sent`: those of its lead worktree's files). Written exactly as shown
/// (`write_files_approved`, which checks every file is unchanged), recorded, then the preview's
/// settings change; answered with a fresh `agent_files`. A token is good once. `approved` is then
/// the project whose team the user approved by it: a team's preview written whole (not an Undo,
/// not Stop using them), the playbook runner's `team_approved` fact.
pub fn write(store: &Arc<Store>, token: &str, sent: &[ApprovedFile], mirror_sent: &[ApprovedFile], approved: &mut Option<String>) -> Result<Vec<ServerMsg>> {
    *approved = None;
    let taken = {
        let mut pending = PENDING.lock().unwrap();
        pending.iter().position(|p| p.token == token).map(|i| pending.remove(i))
    };
    let stale = || refused(AgentFilesRefusal::Stale, "that change is no longer the one shown: preview it again");
    let Some(p) = taken else { return Ok(vec![stale()]) };
    if p.expires_at <= now_ms() {
        return Ok(vec![stale()]);
    }
    if !matches(&p.plan, sent) || !p.mirror.as_ref().map_or(mirror_sent.is_empty(), |(_, m)| matches(m, mirror_sent)) {
        return Ok(vec![refused(AgentFilesRefusal::Mismatch, "the files sent are not exactly the ones shown: nothing was written; preview again")]);
    }
    // The files, then (once they are as shown) the lead worktree's same files, then the lead's
    // effortLevel as previewed with them, by the approved settings write with its own token: if
    // one refuses, the files go back as they were, so the Approve is all or nothing.
    let mut written: Option<(Option<i64>, String)> = None;
    let mut mirror_wrote = false;
    let wrote = files::write_files_approved(&p.plan, &homes(), || {
        let mut lead = || {
            let Some(t) = &p.setting else { return Ok(()) };
            let failed = |message: String| (AgentFilesRefusal::Stale, format!("the project's effortLevel wasn't changed, so nothing was: {message}; preview again"));
            match crate::project_model::write(store, t).map_err(|e| failed(e.to_string()))?.into_iter().next() {
                Some(ServerMsg::ClaudeSettingWritten { write }) => {
                    let now = write.after.as_deref().map_or("unset", |v| v.trim_matches('"')).to_owned();
                    written = Some((Some(write.id), format!("effortLevel is now {now} in {}", write.file)));
                    Ok(())
                }
                Some(ServerMsg::ProjectModelRefused { message, .. }) => Err(failed(message)),
                _ => {
                    written = Some((None, "effortLevel was already as shown".to_owned()));
                    Ok(())
                }
            }
        };
        match &p.mirror {
            Some((_, m)) => {
                mirror_wrote = files::write_files_approved(m, &homes(), lead).map_err(|(r, message)| (r, format!("in the lead's worktree: {message}")))?;
                Ok(())
            }
            None => lead(),
        }
    });
    let wrote = match wrote {
        Ok(w) => w,
        Err((reason, message)) => return Ok(vec![refused(reason, message)]),
    };
    let (setting_id, setting) = written.map_or((None, None), |(id, words)| (id, Some(words)));
    *approved = (p.undo.is_none() && !p.effort_only).then(|| p.project.clone());
    // Recorded when a file changed, or when only the effortLevel did (its Undo is this record's);
    // never for Stop using them, which leaves the files' record, and its Undo, as they are.
    if wrote || mirror_wrote || (setting_id.is_some() && !p.effort_only) {
        let entries = |plan: &Plan| -> Vec<Entry> { plan.changes.iter().map(|c| Entry { file: c.file.clone(), before: c.before.clone(), after_sha: c.after.as_deref().map(files::sha) }).collect() };
        let main = entries(&p.plan);
        let mirror = p.mirror.as_ref().filter(|_| mirror_wrote).map(|(undoes, m)| (m.project.to_string_lossy().into_owned(), entries(m), *undoes));
        let (project, undo) = (p.project.clone(), p.undo);
        store.exec(move |db| {
            let w = rows::record(db, &project, &main, undo, setting_id)?;
            if let Some((folder, e, undoes)) = mirror {
                rows::record_mirror(db, &folder, &e, undoes, w.id)?;
            }
            Ok(())
        })?;
    }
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
        let n = |label: &str, subs: &[&str]| TeamNode { label: label.into(), model: Some("opus".into()), effort: Some(Effort::High), subagent_model: Some("opus".into()), subagent_effort: Some(Effort::Medium), subagents: subs.iter().map(|s| (*s).to_owned()).collect(), picks: Vec::new(), tab: true, worktree: false, role: None, notes: None, models: None, budget: None, allowed: vec![] };
        let mut backend = n("Backend lead", &["API"]);
        backend.tab = false;
        backend.picks = vec![SubagentPick { model: Some("sonnet".into()), effort: Some(Effort::Low), ..Default::default() }];
        TeamSpec { name: "Shop".into(), lead: n("Lead", &["Researcher"]), teams: vec![backend], limits: TeamLimits { total: 6, parallel: 3 }, agent_files: true, architect: None, leeway: None, cos: None }
    }

    /// `write` where the approval is not what is tested.
    fn write3(store: &Arc<Store>, token: &str, sent: &[ApprovedFile]) -> Result<Vec<ServerMsg>> {
        write(store, token, sent, &[], &mut None)
    }

    /// `write`, and the project it says was approved.
    fn write_team(store: &Arc<Store>, token: &str, sent: &[ApprovedFile]) -> Result<(Vec<ServerMsg>, Option<String>)> {
        let mut approved = Some("not told".to_owned());
        write(store, token, sent, &[], &mut approved).map(|r| (r, approved))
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
        assert_eq!(refusal(&write3(&store, "0b6f2c1e-8d1a-4c3e-9f00-1234567890ab", &[]).unwrap()), AgentFilesRefusal::Stale);
        let p = shown(preview(&store, at.clone(), Some(team()), false, None, false).unwrap());
        assert!(!project.path().join(".claude").exists(), "a preview writes nothing");
        assert_eq!(p.files.iter().map(|f| (f.file.as_str(), f.action)).collect::<Vec<_>>(), [("kaava-researcher.md", FileAction::Create), ("kaava-backend-lead.md", FileAction::Create), ("kaava-api.md", FileAction::Create), (".gitignore", FileAction::Create)]);
        let setting = p.setting.as_ref().expect("the lead's high as effortLevel");
        assert!(setting.diff.iter().any(|l| l.op == "+" && l.text.contains("\"effortLevel\": \"high\"")), "{:?}", setting.diff);
        // A text that differs by one character from the one shown: nothing written, token spent.
        let mut forged = approved(&p);
        forged[2].text = forged[2].text.replace("sonnet", "opus");
        assert_eq!(refusal(&write3(&store, &p.token, &forged).unwrap()), AgentFilesRefusal::Mismatch);
        assert!(!folder.exists());
        assert_eq!(refusal(&write3(&store, &p.token, &approved(&p)).unwrap()), AgentFilesRefusal::Stale, "a token is good once");
        // A file left out, or one sent twice: a mismatch too.
        let p = shown(preview(&store, at.clone(), Some(team()), false, None, false).unwrap());
        assert_eq!(refusal(&write3(&store, &p.token, &approved(&p)[1..]).unwrap()), AgentFilesRefusal::Mismatch);
        let p = shown(preview(&store, at.clone(), Some(team()), false, None, false).unwrap());
        let mut twice = approved(&p);
        twice[0] = twice[1].clone();
        assert_eq!(refusal(&write3(&store, &p.token, &twice).unwrap()), AgentFilesRefusal::Mismatch);
        assert!(!folder.exists());
        // Exactly as shown: written, recorded, and the lead's effort in the settings file.
        let p = shown(preview(&store, at.clone(), Some(team()), false, None, false).unwrap());
        let r = write3(&store, &p.token, &approved(&p)).unwrap();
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
        let later = shown(preview(&store, at.clone(), Some(t), false, None, false).unwrap());
        PENDING.lock().unwrap().iter_mut().filter(|x| x.token == later.token).for_each(|x| x.expires_at = 0);
        assert_eq!(refusal(&write3(&store, &later.token, &approved(&later)).unwrap()), AgentFilesRefusal::Stale);
        assert!(!folder.join("kaava-writer.md").exists());
    }

    /// The E2E run (2026-11-28): the lead, in its own worktree since before the Approve, couldn't
    /// find the files written into the main checkout. The same Approve writes the identical files
    /// into the lead's worktree too: shown in the same preview, written all or nothing, the same
    /// refusals, and put back by the same Undo.
    #[test]
    fn a_lead_in_its_own_worktree_gets_the_same_files_on_the_same_approve_and_undo() {
        let _turn = HELD.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(dir.path()).unwrap());
        let project = tempfile::tempdir().unwrap();
        let at = project.path().display().to_string();
        let wt = project.path().join(".claude").join("worktrees").join("kaava-s01-cos-g");
        std::fs::create_dir_all(&wt).unwrap();
        let (main, theirs) = (project.path().join(".claude").join("agents").join("kaava"), wt.join(".claude").join("agents").join("kaava"));
        let mut t = team();
        t.lead.effort = Some(Effort::Max); // no settings line: the files alone
        let p = shown(preview_with(&store, at.clone(), Some(t.clone()), false, None, false, Some(wt.clone())).unwrap());
        let m = p.mirror.clone().expect("the worktree's files in the same preview");
        assert_eq!(m.folder, theirs.display().to_string());
        assert_eq!(m.files, p.files, "the identical files");
        assert!(!theirs.exists() && !main.exists(), "a preview writes nothing");
        // The worktree's texts must come back too, exactly: else nothing is written anywhere.
        assert_eq!(refusal(&write3(&store, &p.token, &approved(&p)).unwrap()), AgentFilesRefusal::Mismatch);
        assert!(!theirs.exists() && !main.exists());
        let p = shown(preview_with(&store, at.clone(), Some(t.clone()), false, None, false, Some(wt.clone())).unwrap());
        let mirror_sent: Vec<ApprovedFile> = p.mirror.as_ref().unwrap().files.iter().map(|f| ApprovedFile { file: f.file.clone(), text: f.text.clone() }).collect();
        let (r, approved_of) = {
            let mut a = None;
            (write(&store, &p.token, &approved(&p), &mirror_sent, &mut a).unwrap(), a)
        };
        assert_eq!(approved_of.as_deref(), Some(at.as_str()));
        for f in &p.files {
            assert_eq!(std::fs::read_to_string(main.join(&f.file)).unwrap(), f.text);
            assert_eq!(std::fs::read_to_string(theirs.join(&f.file)).unwrap(), f.text, "{} in the worktree", f.file);
        }
        assert_eq!(std::fs::read_to_string(theirs.join(".gitignore")).unwrap(), files::GITIGNORE_TEXT, "the folder's own .gitignore there too");
        let [ServerMsg::AgentFiles { writes, .. }] = &r[..] else { panic!("{r:?}") };
        assert_eq!(writes.len(), 1, "the project's list shows its own write: {writes:?}");
        // A file Kaava didn't write in the worktree refuses the next preview, as in the project.
        let mut t2 = t.clone();
        t2.lead.subagents.push("Writer".into());
        std::fs::write(theirs.join("kaava-writer.md"), "mine").unwrap();
        let r2 = preview_with(&store, at.clone(), Some(t2), false, None, false, Some(wt.clone())).unwrap();
        assert!(matches!(&r2, ServerMsg::AgentFilesRefused { reason: AgentFilesRefusal::Foreign, message } if message.starts_with("in the lead's worktree")), "{r2:?}");
        std::fs::remove_file(theirs.join("kaava-writer.md")).unwrap();
        // One Undo: both folders back as they were (gone: they were made by that Approve).
        let undo = shown(preview(&store, at.clone(), None, false, Some(writes[0].id), false).unwrap());
        let um = undo.mirror.clone().expect("the worktree's undo in the same preview");
        assert!(um.files.iter().all(|f| f.action == FileAction::Remove) && um.files.len() == p.files.len());
        let mirror_back: Vec<ApprovedFile> = um.files.iter().map(|f| ApprovedFile { file: f.file.clone(), text: f.text.clone() }).collect();
        write(&store, &undo.token, &approved(&undo), &mirror_back, &mut None).unwrap();
        assert!(!main.exists() && !theirs.exists(), "both folders back as they were");
        // Approved again, then the worktree removed (Claude's own exit): the Undo puts back the project's files and says so.
        let p = shown(preview_with(&store, at.clone(), Some(t), false, None, false, Some(wt.clone())).unwrap());
        let mirror_sent: Vec<ApprovedFile> = p.mirror.as_ref().unwrap().files.iter().map(|f| ApprovedFile { file: f.file.clone(), text: f.text.clone() }).collect();
        let r = write(&store, &p.token, &approved(&p), &mirror_sent, &mut None).unwrap();
        let [ServerMsg::AgentFiles { writes, .. }] = &r[..] else { panic!("{r:?}") };
        std::fs::remove_dir_all(&wt).unwrap();
        let undo = shown(preview(&store, at.clone(), None, false, Some(writes[0].id), false).unwrap());
        assert!(undo.mirror.is_none() && undo.setting_note.as_deref().is_some_and(|n| n.contains("worktree is gone")), "{undo:?}");
        write3(&store, &undo.token, &approved(&undo)).unwrap();
        assert!(!main.exists());
    }

    /// `team_approved`'s fact: a team's preview written is an approval of the project's team; a
    /// refused write, and an Undo, are not.
    #[test]
    fn only_a_teams_written_preview_is_the_approval() {
        let _turn = HELD.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(dir.path()).unwrap());
        let project = tempfile::tempdir().unwrap();
        let at = project.path().display().to_string();
        let mut t = team();
        t.lead.effort = Some(Effort::Max);
        let p = shown(preview(&store, at.clone(), Some(t.clone()), false, None, false).unwrap());
        assert_eq!(write_team(&store, &p.token, &approved(&p)[1..]).unwrap().1, None, "a refused write");
        let p = shown(preview(&store, at.clone(), Some(t), false, None, false).unwrap());
        let (r, approved_of) = write_team(&store, &p.token, &approved(&p)).unwrap();
        assert_eq!(approved_of.as_deref(), Some(at.as_str()));
        let [ServerMsg::AgentFiles { writes, .. }] = &r[..] else { panic!("{r:?}") };
        let undo = shown(preview(&store, at.clone(), None, false, Some(writes[0].id), false).unwrap());
        assert_eq!(write_team(&store, &undo.token, &approved(&undo)).unwrap().1, None, "an Undo is no approval");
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
        let p = shown(preview(&store, at.clone(), Some(t.clone()), false, None, false).unwrap());
        assert!(p.setting.is_none() && p.setting_note.as_deref().is_some_and(|n| n.contains("/effort max")), "{p:?}");
        write3(&store, &p.token, &approved(&p)).unwrap();
        let first: Vec<(String, String)> = p.files.iter().map(|f| (f.file.clone(), f.text.clone())).collect();
        t.teams[0].picks.clear();
        t.lead.subagents = vec!["Writer".into()];
        let p = shown(preview(&store, at.clone(), Some(t), true, None, false).unwrap());
        let r = write3(&store, &p.token, &approved(&p)).unwrap();
        let [ServerMsg::AgentFiles { writes, .. }] = &r[..] else { panic!("{r:?}") };
        assert!(std::fs::read_to_string(folder.join("kaava-api.md")).unwrap().contains("isolation: worktree"));
        let undo = shown(preview(&store, at.clone(), None, false, Some(writes[0].id), false).unwrap());
        assert_eq!(undo.undo, Some(writes[0].id));
        assert!(folder.join("kaava-writer.md").exists(), "a preview writes nothing");
        assert!(matches!(&preview(&store, at.clone(), None, false, Some(writes[1].id), false).unwrap(), ServerMsg::AgentFilesRefused { reason: AgentFilesRefusal::Stale, .. }), "only the last write");
        write3(&store, &undo.token, &approved(&undo)).unwrap();
        for (f, text) in &first {
            assert_eq!(&std::fs::read_to_string(folder.join(f)).unwrap(), text, "{f} back as it was");
        }
        assert!(!folder.join("kaava-writer.md").exists());
    }

    /// The project's Model and effort dialog's view of the settings writes.
    fn dialog(store: &Arc<Store>, at: &str) -> Vec<kaava_ipc::project_model::SettingWrite> {
        match crate::project_model::reply(store, Some(at)).unwrap() {
            ServerMsg::ProjectModels { writes, .. } => writes,
            other => panic!("{other:?}"),
        }
    }

    fn effort(project: &Path) -> Option<String> {
        local_settings::read_value(project, "effortLevel").and_then(|v| v.as_str().map(str::to_owned))
    }

    fn state(r: &[ServerMsg]) -> (Vec<String>, Vec<kaava_ipc::agent_files::AgentFilesWrite>, Option<String>, Option<i64>) {
        match r {
            [ServerMsg::AgentFiles { files, writes, setting, effort_back, .. }] => (files.clone(), writes.clone(), setting.clone(), *effort_back),
            other => panic!("{other:?}"),
        }
    }

    /// A project, its settings file (`None`: none), and the team's files approved: the store, the
    /// project, the settings file's path and the write's id.
    fn approved_team(settings: Option<&str>) -> (tempfile::TempDir, Arc<Store>, tempfile::TempDir, PathBuf, i64) {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(dir.path()).unwrap());
        let project = tempfile::tempdir().unwrap();
        let file = project.path().join(".claude").join(local_settings::FILE);
        if let Some(text) = settings {
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(&file, text).unwrap();
        }
        let at = project.path().display().to_string();
        let p = shown(preview(&store, at, Some(team()), false, None, false).unwrap());
        assert!(p.setting.is_some());
        let (_, writes, _, back) = state(&write3(&store, &p.token, &approved(&p)).unwrap());
        assert_eq!(back, Some(writes[0].id), "its effortLevel can be put back on its own");
        assert_eq!(effort(project.path()).as_deref(), Some("high"));
        (dir, store, project, file, writes[0].id)
    }

    const LOW: &str = "{\n  \"model\": \"opus\",\n  \"effortLevel\": \"low\"\n}\n";

    /// One Undo, one Approve: every file back and the lead's effortLevel back to its value before
    /// that Approve. Afterwards the Model and effort dialog offers no Undo that would flip it back.
    #[test]
    fn undo_puts_back_the_files_and_the_leads_effort_in_one_approve() {
        let _turn = HELD.lock().unwrap_or_else(|e| e.into_inner());
        let (_d, store, project, file, id) = approved_team(Some(LOW));
        let at = project.path().display().to_string();
        let folder = project.path().join(".claude").join("agents").join("kaava");
        let before = dialog(&store, &at);
        assert!(before[0].undoable, "the dialog could undo the effort on its own");
        let s = before[0].id;
        let undo = shown(preview(&store, at.clone(), None, false, Some(id), false).unwrap());
        assert_eq!(undo.files.len(), 4, "{undo:?}");
        let setting = undo.setting.as_ref().expect("the settings line in the same preview");
        assert_eq!((setting.undo, setting.value.as_deref(), setting.removes), (Some(s), Some("low"), false));
        assert!(setting.diff.iter().any(|l| l.op == "-" && l.text.contains("\"high\"")) && setting.diff.iter().any(|l| l.op == "+" && l.text.contains("\"low\"")), "{:?}", setting.diff);
        assert!(undo.setting_note.is_none());
        assert_eq!(effort(project.path()).as_deref(), Some("high"), "a preview writes nothing");
        let (files, writes, words, back) = state(&write3(&store, &undo.token, &approved(&undo)).unwrap());
        assert!(files.is_empty() && !folder.exists(), "every file gone again");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), LOW, "the settings file byte for byte as before");
        assert!(words.as_deref().is_some_and(|w| w.starts_with("effortLevel is now low")), "{words:?}");
        assert_eq!((writes[0].undoes, writes[0].undoable, back), (Some(id), false, None));
        // The dialog: the restore is recorded as the undo of the Approve's write, so nothing there
        // can be undone, and an undo of that write is refused, not applied twice.
        let after = dialog(&store, &at);
        assert_eq!(after[0].undoes, Some(s));
        assert!(after.iter().all(|w| !w.undoable), "{after:?}");
        let again = crate::project_model::undo_preview(&store, at.clone(), ClaudeSettingKey::EffortLevel, None, s).unwrap();
        assert!(matches!(again, ServerMsg::ProjectModelRefused { reason: kaava_ipc::project_model::ProjectModelRefusal::Stale, .. }), "{again:?}");
        assert_eq!(effort(project.path()).as_deref(), Some("low"));
    }

    /// No settings file before the Approve: after the Undo there is none again (absent stays absent).
    #[test]
    fn an_effort_that_was_absent_is_absent_again_after_the_undo() {
        let _turn = HELD.lock().unwrap_or_else(|e| e.into_inner());
        let (_d, store, project, file, id) = approved_team(None);
        let undo = shown(preview(&store, project.path().display().to_string(), None, false, Some(id), false).unwrap());
        let setting = undo.setting.as_ref().expect("the settings line");
        assert!(setting.removes && setting.value.is_none(), "{setting:?}");
        write3(&store, &undo.token, &approved(&undo)).unwrap();
        assert!(!file.exists(), "the file that Approve made is gone");
        assert_eq!(effort(project.path()), None);
    }

    /// The settings file changed since: another effortLevel refuses the whole undo at the preview,
    /// and a change between the preview and Approve refuses it there, every file left as it was.
    #[test]
    fn the_whole_undo_is_refused_when_the_settings_file_changed() {
        let _turn = HELD.lock().unwrap_or_else(|e| e.into_inner());
        let (_d, store, project, file, id) = approved_team(Some(LOW));
        let at = project.path().display().to_string();
        let folder = project.path().join(".claude").join("agents").join("kaava");
        let snapshot = |f: &Path| -> Vec<(String, Vec<u8>)> {
            let mut v: Vec<_> = std::fs::read_dir(f).unwrap().map(|e| e.unwrap()).map(|e| (e.file_name().into_string().unwrap(), std::fs::read(e.path()).unwrap())).collect();
            v.sort();
            v
        };
        let files = snapshot(&folder);
        let left = std::fs::read_to_string(&file).unwrap();
        std::fs::write(&file, left.replace("\"high\"", "\"medium\"")).unwrap();
        let r = preview(&store, at.clone(), None, false, Some(id), false).unwrap();
        let ServerMsg::AgentFilesRefused { reason: AgentFilesRefusal::Stale, message } = &r else { panic!("{r:?}") };
        assert!(message.contains("medium now, not high") && message.contains("back to low"), "{message}");
        assert_eq!(snapshot(&folder), files);
        // Back as the Approve left it: the undo is shown; then the file gains a key before Approve.
        std::fs::write(&file, &left).unwrap();
        let undo = shown(preview(&store, at.clone(), None, false, Some(id), false).unwrap());
        assert!(undo.setting.is_some());
        let edited = left.replace("{\n", "{\n  \"verbose\": true,\n");
        std::fs::write(&file, &edited).unwrap();
        assert_eq!(refusal(&write3(&store, &undo.token, &approved(&undo)).unwrap()), AgentFilesRefusal::Stale);
        assert_eq!(snapshot(&folder), files, "every file back as it was");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), edited, "and the setting untouched");
        let (_, writes, _, _) = state(&reply(&store, &at, None).map(|m| vec![m]).unwrap());
        assert_eq!((writes.len(), writes[0].id, writes[0].undoable), (1, id, true), "nothing recorded: the undo is still there");
        // Shown again on the file as it is now (its other keys may change): undone, the key back.
        let undo = shown(preview(&store, at.clone(), None, false, Some(id), false).unwrap());
        write3(&store, &undo.token, &approved(&undo)).unwrap();
        assert!(!folder.exists());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), LOW.replace("{\n", "{\n  \"verbose\": true,\n"));
    }

    /// The effort undone from the Model and effort dialog first, or put back by Stop using them:
    /// the agent files' Undo then puts back the files only, and says why.
    #[test]
    fn an_effort_already_put_back_leaves_the_undo_to_the_files() {
        let _turn = HELD.lock().unwrap_or_else(|e| e.into_inner());
        // Stop using them: only the effortLevel back, the files and their Undo left as they are.
        let (_d, store, project, file, id) = approved_team(Some(LOW));
        let at = project.path().display().to_string();
        let folder = project.path().join(".claude").join("agents").join("kaava");
        let back = shown(preview(&store, at.clone(), None, false, Some(id), true).unwrap());
        assert!(back.files.is_empty() && back.setting.as_ref().is_some_and(|s| s.value.as_deref() == Some("low")), "{back:?}");
        let (files, writes, _, again) = state(&write3(&store, &back.token, &[]).unwrap());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), LOW);
        assert_eq!(files.len(), 4, "the files stay");
        assert_eq!((writes.len(), writes[0].id, writes[0].undoable, again), (1, id, true, None));
        assert!(matches!(preview(&store, at.clone(), None, false, Some(id), true).unwrap(), ServerMsg::AgentFilesRefused { .. }), "already back");
        let undo = shown(preview(&store, at.clone(), None, false, Some(id), false).unwrap());
        assert!(undo.setting.is_none() && undo.setting_note.as_deref().is_some_and(|n| n.contains("already as it was")), "{undo:?}");
        write3(&store, &undo.token, &approved(&undo)).unwrap();
        assert!(!folder.exists());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), LOW, "the settings file left as it was");
        // The dialog's own Undo first: the same.
        let (_d, store, project, file, id) = approved_team(Some(LOW));
        let at = project.path().display().to_string();
        let s = dialog(&store, &at)[0].id;
        let ServerMsg::ClaudeSettingPreview { preview: p } = crate::project_model::undo_preview(&store, at.clone(), ClaudeSettingKey::EffortLevel, None, s).unwrap() else { panic!() };
        crate::project_model::write(&store, &p.token).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), LOW);
        let (_, _, _, back) = state(&[reply(&store, &at, None).unwrap()]);
        assert_eq!(back, None, "nothing to put back");
        let undo = shown(preview(&store, at.clone(), None, false, Some(id), false).unwrap());
        assert!(undo.setting.is_none() && undo.setting_note.is_some() && undo.files.len() == 4);
        write3(&store, &undo.token, &approved(&undo)).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), LOW);
    }
}
