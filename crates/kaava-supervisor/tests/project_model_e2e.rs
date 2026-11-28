//! A project's model and effort live (the adapters plan, "Decided 2026-11-27 (the user):
//! per-project model and effort"): the real supervisor, the fake Claude (no real Claude, no
//! provider call), scratch state, Claude and project folders, scratch git repositories, and a
//! scratch git config (so the user's own global excludes never answer for a test).
//!
//! - **Environment only:** a new Claude tab in the project gets `ANTHROPIC_MODEL` and
//!   `CLAUDE_CODE_EFFORT_LEVEL` and nothing else changes: its argv is still `[claude]`, its other
//!   variables are the user's, a project's launch profile's `ANTHROPIC_MODEL` is replaced, a shell
//!   tab and a tab in another folder get none, and with no setting the environment hashes as before.
//! - **The approved write:** a preview writes nothing; only `claude_setting_write` with its token
//!   writes, exactly the previewed file, and it is recorded; git's word is right for an untracked, an
//!   ignored and a committed file, and a committed one is refused, unchanged; a malformed file is
//!   refused, unchanged; the project whose `.claude` is Claude's own folder is refused, and Claude's
//!   folder gets no settings file.
mod common;
mod scratch_git;

use std::{
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use common::{Client, Frame};
use kaava_ipc::{
    ClientMsg, Endpoint, FEATURE_PROJECT_MODEL, Profile, ProfileVar, Program, ServerMsg, SessionId, SessionInfo, endpoint,
    project_model::{ClaudeSettingKey, GitIgnore, ProjectModelRefusal, SettingPreview},
};

const EXE: &str = env!("CARGO_BIN_EXE_kaava-supervisor");
const FAKE: &str = env!("CARGO_BIN_EXE_kaava-test-fake-claude");
const START: Duration = Duration::from_secs(15);

fn stop(state: &Path) -> std::process::Output {
    Command::new(EXE).arg("stop").env("KAAVA_STATE_DIR", state).env("KAAVA_TEST", "1").stdin(Stdio::null()).output().unwrap()
}

struct StopOnDrop(PathBuf);
impl Drop for StopOnDrop {
    fn drop(&mut self) {
        let _ = stop(&self.0);
    }
}

/// A scratch world: state, a home whose `.claude` is the scratch Claude folder, the fake beside
/// its sidecars, a work folder, and a git config of its own.
struct World {
    _dir: tempfile::TempDir,
    state: PathBuf,
    home: PathBuf,
    claude: PathBuf,
    fake: PathBuf,
    work: PathBuf,
    git_config: PathBuf,
    xdg: PathBuf,
}

impl World {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let (state, home, bin, work, xdg) = (dir.path().join("state"), dir.path().join("home"), dir.path().join("bin"), dir.path().join("work"), dir.path().join("xdg"));
        let claude = home.join(".claude");
        for d in [&state, &claude, &bin, &work, &xdg] {
            std::fs::create_dir_all(d).unwrap();
        }
        std::fs::write(claude.join("settings.json"), b"{\"model\": \"haiku\"}").unwrap();
        let fake = bin.join("claude.exe");
        std::fs::copy(FAKE, &fake).unwrap();
        std::fs::write(format!("{}.claude-dir", fake.display()), claude.to_string_lossy().as_bytes()).unwrap();
        std::fs::write(format!("{}.env-dump", fake.display()), "ANTHROPIC_MODEL\nCLAUDE_CODE_EFFORT_LEVEL\n").unwrap();
        let git_config = dir.path().join("gitconfig");
        std::fs::write(&git_config, "[core]\n\tlongpaths = true\n").unwrap();
        World { _dir: dir, state, home, claude, fake, work, git_config, xdg }
    }

    fn start(&self) -> (Child, Endpoint) {
        let log = std::fs::OpenOptions::new().create(true).append(true).open(self.state.join("supervisor.log")).unwrap();
        let mut child = Command::new(EXE)
            .arg("run")
            .env("KAAVA_STATE_DIR", &self.state)
            .env("KAAVA_TEST", "1")
            .env("KAAVA_CLAUDE_PATH", &self.fake)
            .env("KAAVA_CLAUDE_CONFIG_DIR", &self.claude)
            // Git's answers come from the scratch repositories alone, never the user's own excludes.
            .env("GIT_CONFIG_GLOBAL", &self.git_config)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("XDG_CONFIG_HOME", &self.xdg)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(log)
            .spawn()
            .unwrap();
        let deadline = Instant::now() + START;
        loop {
            if let Some(ep) = endpoint::read_live(&self.state)
                && ep.pid == child.id()
            {
                return (child, ep);
            }
            assert!(child.try_wait().unwrap().is_none(), "the supervisor exited at start");
            assert!(Instant::now() < deadline, "no endpoint within {START:?}");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn stop(&self, mut child: Child) {
        assert!(stop(&self.state).status.success());
        let deadline = Instant::now() + START;
        while child.try_wait().unwrap().is_none() {
            assert!(Instant::now() < deadline, "the supervisor did not exit");
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

async fn connect(ep: &Endpoint) -> Client {
    let mut c = Client::connect_raw(ep.port).await;
    c.send(&ClientMsg::Hello { token: ep.token.clone(), role: None }).await;
    match c.next().await {
        Frame::Msg(ServerMsg::Welcome { features, .. }) => assert!(features.iter().any(|f| f == FEATURE_PROJECT_MODEL), "{features:?}"),
        other => panic!("expected welcome, got {other:?}"),
    }
    c
}

fn s(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

async fn spawn(c: &mut Client, program: Program, cwd: &Path) -> SessionInfo {
    c.send(&ClientMsg::Spawn { program, cwd: Some(s(cwd)), cols: 120, rows: 30, profile: None }).await;
    let ServerMsg::Spawned { session } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. } | ServerMsg::Error { .. })).await else { panic!("not spawned") };
    c.attach(session.session_id).await;
    session
}

/// The rest of the line of session `id`'s output after the last `prefix`.
async fn line_after(c: &mut Client, id: SessionId, prefix: &str) -> String {
    if !c.output(id).contains(prefix) {
        c.output_until(id, prefix).await;
    }
    while !c.output(id).rsplit(prefix).next().is_some_and(|rest| rest.contains('\n')) {
        c.output_until(id, "\n").await;
    }
    let out = c.output(id).to_owned();
    let at = out.rfind(prefix).unwrap() + prefix.len();
    out[at..].split(['\r', '\n']).next().unwrap().to_owned()
}

/// What the fake Claude got: its argv, its environment's names (folded, sorted), its hash, and
/// the two variables.
struct Got {
    argv: String,
    names: Vec<String>,
    hash: String,
    model: String,
    effort: String,
}

async fn got(c: &mut Client, id: SessionId) -> Got {
    c.output_until(id, "fake-claude ready ").await;
    let mut names: Vec<String> = line_after(c, id, "fake-claude env-names: ").await.split(',').map(|n| n.to_ascii_lowercase()).collect();
    names.sort();
    Got {
        argv: line_after(c, id, "fake-claude argv: ").await,
        names,
        hash: line_after(c, id, "fake-claude env: ").await,
        model: line_after(c, id, "fake-claude env-var ANTHROPIC_MODEL").await,
        effort: line_after(c, id, "fake-claude env-var CLAUDE_CODE_EFFORT_LEVEL").await,
    }
}

/// A new Claude tab in `dir`, and what it got.
async fn claude_in(c: &mut Client, dir: &Path) -> Got {
    let id = spawn(c, Program::Claude, dir).await.session_id;
    got(c, id).await
}

async fn set(c: &mut Client, project: &Path, model: Option<&str>, effort: Option<&str>) -> ServerMsg {
    c.send(&ClientMsg::ProjectModelSet { project: s(project), model: model.map(str::to_owned), effort: effort.map(str::to_owned) }).await;
    c.expect(|m| matches!(m, ServerMsg::ProjectModels { .. } | ServerMsg::ProjectModelRefused { .. })).await
}

async fn preview(c: &mut Client, project: &Path, value: Option<&str>) -> Result<SettingPreview, (ProjectModelRefusal, String)> {
    c.send(&ClientMsg::ClaudeSettingPreview { project: s(project), key: ClaudeSettingKey::EffortLevel, value: value.map(str::to_owned), undo: None }).await;
    match c.expect(|m| matches!(m, ServerMsg::ClaudeSettingPreview { .. } | ServerMsg::ProjectModelRefused { .. })).await {
        ServerMsg::ClaudeSettingPreview { preview } => Ok(preview),
        ServerMsg::ProjectModelRefused { reason, message } => Err((reason, message)),
        _ => unreachable!(),
    }
}

async fn approve(c: &mut Client, token: &str) -> ServerMsg {
    c.send(&ClientMsg::ClaudeSettingWrite { token: token.into() }).await;
    c.expect(|m| matches!(m, ServerMsg::ClaudeSettingWritten { .. } | ServerMsg::ProjectModelRefused { .. })).await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_projects_model_and_effort_reach_its_new_claude_tabs_through_the_environment_only() {
    let w = World::new();
    let _stop = StopOnDrop(w.state.clone());
    let (child, ep) = w.start();
    let mut c = connect(&ep).await;
    let (shop, other) = (w.work.join("shop"), w.work.join("other"));
    for d in [&shop, &other] {
        std::fs::create_dir_all(d).unwrap();
    }
    // Before any setting: the user's own environment, its hash the baseline.
    let base = claude_in(&mut c, &shop).await;

    // Boundary and failing values: refused, nothing kept.
    let long = "a".repeat(65);
    for (model, effort) in [(Some("opus --x"), None), (Some(""), Some("ultra")), (Some(long.as_str()), None)] {
        let r = set(&mut c, &shop, model, effort).await;
        assert!(matches!(r, ServerMsg::ProjectModelRefused { reason: ProjectModelRefusal::BadValue, .. }), "{model:?} {effort:?}: {r:?}");
    }
    let r = set(&mut c, Path::new("relative"), Some("opus"), None).await;
    assert!(matches!(r, ServerMsg::ProjectModelRefused { reason: ProjectModelRefusal::NotAFolder, .. }), "{r:?}");
    let still = claude_in(&mut c, &shop).await;
    assert_eq!(still.hash, base.hash, "a refused setting changed a tab's environment");

    // Set: a new Claude tab there has both, and nothing else changes.
    let ServerMsg::ProjectModels { list, models, efforts, .. } = set(&mut c, &shop, Some(&"a".repeat(64)), Some("max")).await else { panic!("refused") };
    assert_eq!(list.iter().find(|p| p.project == s(&shop)).map(|p| (p.model.as_deref(), p.effort.as_deref())), Some((Some(&*"a".repeat(64)), Some("max"))), "at the limit");
    assert_eq!((models[0].id.as_str(), efforts.len()), ("opus", 5));
    set(&mut c, &shop, Some("opus"), Some("high")).await;
    let tab = claude_in(&mut c, &shop).await;
    assert_eq!((tab.model.as_str(), tab.effort.as_str()), ("=opus|", "=high|"));
    assert!(tab.argv.starts_with('[') && !tab.argv.contains("\", \"") && !tab.argv.contains("--"), "the model became an argument: {}", tab.argv);
    let mut want = base.names.clone();
    want.retain(|n| n != "anthropic_model" && n != "claude_code_effort_level");
    want.extend(["anthropic_model".to_owned(), "claude_code_effort_level".to_owned()]);
    want.sort();
    assert_eq!(tab.names, want, "the environment is the user's plus the two");
    // Another folder, and a shell in this one: nothing added.
    assert_eq!(claude_in(&mut c, &other).await.hash, base.hash);
    let sh = spawn(&mut c, Program::Shell, &shop).await;
    c.send(&ClientMsg::Input { session_id: sh.session_id, data: "Write-Output (\"sh-\" + \"model=\" + [bool]$env:ANTHROPIC_MODEL + \"|\")\r".into() }).await;
    assert_eq!(line_after(&mut c, sh.session_id, "sh-model=").await, "False|", "a shell tab got the project's model");

    // Over the project's launch profile: its ANTHROPIC_MODEL replaced, its other variables kept.
    let profile = Profile { id: String::new(), name: "Gateway".into(), agent: "claude".into(), set: vec![ProfileVar::plain("ANTHROPIC_MODEL", "deepseek-v4-pro"), ProfileVar::plain("AWS_REGION", "eu-west-9")], unset: vec![], used_by: 0, overridden: vec![] };
    c.send(&ClientMsg::ProfileSave { profile }).await;
    let ServerMsg::ProfileSaved { id } = c.expect(|m| matches!(m, ServerMsg::ProfileSaved { .. } | ServerMsg::ProfileRefused { .. })).await else { panic!("profile refused") };
    c.send(&ClientMsg::ProjectProfile { project: s(&shop), profile_id: Some(id) }).await;
    c.expect(|m| matches!(m, ServerMsg::Profiles { project_defaults, .. } if !project_defaults.is_empty())).await;
    c.send(&ClientMsg::ProjectModels { project: Some(s(&shop)) }).await;
    let ServerMsg::ProjectModels { list, .. } = c.expect(|m| matches!(m, ServerMsg::ProjectModels { .. })).await else { unreachable!() };
    assert_eq!(list.iter().find(|p| p.project == s(&shop)).unwrap().profile_sets, ["ANTHROPIC_MODEL"], "the sheet is told the profile sets it");
    let over = claude_in(&mut c, &shop).await;
    assert_eq!(over.model, "=opus|", "the project's model over the profile's");
    assert!(over.names.contains(&"aws_region".to_owned()));

    // Changed: new tabs only; cleared: none at all.
    set(&mut c, &shop, Some("sonnet"), None).await;
    let after = claude_in(&mut c, &shop).await;
    assert_eq!((after.model.as_str(), after.effort.as_str()), ("=sonnet|", " unset|"));
    c.send(&ClientMsg::ProjectProfile { project: s(&shop), profile_id: None }).await;
    c.expect(|m| matches!(m, ServerMsg::Profiles { project_defaults, .. } if project_defaults.is_empty())).await;
    set(&mut c, &shop, None, None).await;
    assert_eq!(claude_in(&mut c, &shop).await.hash, base.hash, "cleared: the user's environment exactly");
    // Kaava wrote no Claude file for any of it.
    assert!(!shop.join(".claude").exists());
    assert_eq!(std::fs::read(w.claude.join("settings.json")).unwrap(), b"{\"model\": \"haiku\"}");
    w.stop(child);
}

#[tokio::test(flavor = "multi_thread")]
async fn only_an_approved_preview_writes_the_projects_local_settings_and_never_a_committed_or_global_file() {
    let w = World::new();
    let _stop = StopOnDrop(w.state.clone());
    let (child, ep) = w.start();
    let mut c = connect(&ep).await;

    // An untracked file in a repository that doesn't ignore it: the preview says so, writes nothing.
    let repo = scratch_git::Repo::new(&[("README.md", b"x\n"), (".claude/settings.json", b"{\n  \"model\": \"sonnet\"\n}\n")]);
    let local = repo.path.join(".claude").join("settings.local.json");
    let committed = std::fs::read(repo.path.join(".claude").join("settings.json")).unwrap();
    let p = preview(&mut c, &repo.path, Some("high")).await.unwrap();
    assert_eq!((p.git, p.creates, p.file.as_str()), (GitIgnore::NotIgnored, true, &*local.to_string_lossy()));
    assert_eq!(p.diff.iter().map(|l| format!("{}{}", l.op, l.text)).collect::<Vec<_>>(), ["+{", "+  \"effortLevel\": \"high\"", "+}"]);
    assert!(!local.exists(), "a preview wrote the file");
    // No write without the token the preview gave.
    let r = approve(&mut c, "0b6f2c1e-8d1a-4c3e-9f00-1234567890ab").await;
    assert!(matches!(r, ServerMsg::ProjectModelRefused { reason: ProjectModelRefusal::Stale, .. }), "{r:?}");
    assert!(!local.exists());
    // Approved: exactly the previewed file, recorded.
    let ServerMsg::ClaudeSettingWritten { write } = approve(&mut c, &p.token).await else { panic!("not written") };
    assert_eq!(std::fs::read_to_string(&local).unwrap(), "{\n  \"effortLevel\": \"high\"\n}\n");
    assert_eq!((write.project.as_str(), write.before.as_deref(), write.after.as_deref()), (&*s(&repo.path), None, Some("\"high\"")));
    let ServerMsg::ProjectModels { writes, list, .. } = c.expect(|m| matches!(m, ServerMsg::ProjectModels { .. })).await else { unreachable!() };
    assert_eq!(writes.first(), Some(&write));
    assert_eq!(list.iter().find(|e| e.project == s(&repo.path)).and_then(|e| e.local_effort.as_deref()), Some("high"));
    assert_eq!(std::fs::read(repo.path.join(".claude").join("settings.json")).unwrap(), committed, "the committed file is never touched");
    // Its token is spent; a change keeps every other key.
    assert!(matches!(approve(&mut c, &p.token).await, ServerMsg::ProjectModelRefused { reason: ProjectModelRefusal::Stale, .. }));
    std::fs::write(&local, "{\n  \"permissions\": { \"allow\": [\"Bash(npm test)\"] },\n  \"effortLevel\": \"high\"\n}\n").unwrap();
    let p = preview(&mut c, &repo.path, Some("low")).await.unwrap();
    assert!(matches!(approve(&mut c, &p.token).await, ServerMsg::ClaudeSettingWritten { .. }));
    assert_eq!(std::fs::read_to_string(&local).unwrap(), "{\n  \"permissions\": { \"allow\": [\"Bash(npm test)\"] },\n  \"effortLevel\": \"low\"\n}\n");
    // A new tab there gets no effort variable from it: Claude reads its own file.
    let t = spawn(&mut c, Program::Claude, &repo.path).await;
    assert_eq!(got(&mut c, t.session_id).await.effort, " unset|");

    // Ignored by the repository's .gitignore.
    let ignored = scratch_git::Repo::new(&[(".gitignore", b".claude/settings.local.json\n")]);
    assert_eq!(preview(&mut c, &ignored.path, Some("medium")).await.unwrap().git, GitIgnore::Ignored);
    // Committed: refused, unchanged.
    let tracked = scratch_git::Repo::new(&[(".claude/settings.local.json", b"{\"effortLevel\": \"low\"}\n")]);
    let (reason, message) = preview(&mut c, &tracked.path, Some("high")).await.unwrap_err();
    assert_eq!(reason, ProjectModelRefusal::Committed, "{message}");
    assert!(message.contains("never changes a committed settings file"), "{message}");
    assert_eq!(std::fs::read(tracked.path.join(".claude/settings.local.json")).unwrap(), b"{\"effortLevel\": \"low\"}\n");

    // Malformed: refused with a clear message, never overwritten.
    let bad = w.work.join("bad");
    std::fs::create_dir_all(bad.join(".claude")).unwrap();
    std::fs::write(bad.join(".claude/settings.local.json"), b"{\n  \"effortLevel\": \"low\",\n}\n").unwrap();
    let (reason, message) = preview(&mut c, &bad, Some("high")).await.unwrap_err();
    assert_eq!(reason, ProjectModelRefusal::Malformed);
    assert!(message.contains("isn't valid JSON (line 3, column 1): Kaava leaves it as it is"), "{message}");
    assert_eq!(std::fs::read(bad.join(".claude/settings.local.json")).unwrap(), b"{\n  \"effortLevel\": \"low\",\n}\n");

    // The folder whose `.claude` is Claude's own: refused; Claude's folder gets no settings file.
    let (reason, _) = preview(&mut c, &w.home, Some("high")).await.unwrap_err();
    assert_eq!(reason, ProjectModelRefusal::NotProjectLocal);
    assert!(!w.claude.join("settings.local.json").exists());
    assert_eq!(std::fs::read(w.claude.join("settings.json")).unwrap(), b"{\"model\": \"haiku\"}");
    w.stop(child);
}

async fn undo_preview(c: &mut Client, project: &Path, id: i64) -> Result<SettingPreview, (ProjectModelRefusal, String)> {
    c.send(&ClientMsg::ClaudeSettingPreview { project: s(project), key: ClaudeSettingKey::EffortLevel, value: None, undo: Some(id) }).await;
    match c.expect(|m| matches!(m, ServerMsg::ClaudeSettingPreview { .. } | ServerMsg::ProjectModelRefused { .. })).await {
        ServerMsg::ClaudeSettingPreview { preview } => Ok(preview),
        ServerMsg::ProjectModelRefused { reason, message } => Err((reason, message)),
        _ => unreachable!(),
    }
}

/// The write's record, and whether the `project_models` after it lists it as undoable.
async fn approved(c: &mut Client, token: &str) -> (kaava_ipc::project_model::SettingWrite, bool) {
    let ServerMsg::ClaudeSettingWritten { write } = approve(c, token).await else { panic!("not written") };
    let ServerMsg::ProjectModels { writes, .. } = c.expect(|m| matches!(m, ServerMsg::ProjectModels { .. })).await else { unreachable!() };
    let undoable = writes.iter().find(|w| w.id == write.id).expect("listed").undoable;
    (write, undoable)
}

/// "Undo last change", live: a preview, then Approve with its token, as any change. The file goes
/// back to exactly its bytes from before; a file the write created is deleted; a file changed
/// since is refused and left as it is; an undo is not undone, and an earlier change can't be.
#[tokio::test(flavor = "multi_thread")]
async fn undo_last_change_restores_the_exact_bytes_only_with_approval() {
    let w = World::new();
    let _stop = StopOnDrop(w.state.clone());
    let (child, ep) = w.start();
    let mut c = connect(&ep).await;

    // A file that was there, in a spacing Kaava's own edit would not give back.
    let kept = w.work.join("kept");
    let local = kept.join(".claude").join("settings.local.json");
    std::fs::create_dir_all(local.parent().unwrap()).unwrap();
    let before = b"{ \"permissions\" :{ \"allow\": [] } }".to_vec();
    std::fs::write(&local, &before).unwrap();
    let p = preview(&mut c, &kept, Some("high")).await.unwrap();
    let (first, undoable) = approved(&mut c, &p.token).await;
    assert!(undoable, "the last change can be undone");
    let p = preview(&mut c, &kept, Some("low")).await.unwrap();
    let (second, _) = approved(&mut c, &p.token).await;
    let after = std::fs::read(&local).unwrap();
    // Only the last change: the first can't be undone now.
    let (reason, message) = undo_preview(&mut c, &kept, first.id).await.unwrap_err();
    assert_eq!(reason, ProjectModelRefusal::Stale, "{message}");
    assert!(message.contains("only the last change"), "{message}");
    // The undo's preview writes nothing, says what it undoes, and needs its own token.
    let u = undo_preview(&mut c, &kept, second.id).await.unwrap();
    assert_eq!((u.undo, u.removes, u.creates), (Some(second.id), false, false));
    assert!(u.diff.iter().any(|l| l.op == "-" && l.text.contains("\"low\"")) && u.diff.iter().any(|l| l.op == "+" && l.text.contains("\"high\"")), "{:?}", u.diff);
    assert_eq!(std::fs::read(&local).unwrap(), after, "a preview writes nothing");
    assert!(matches!(approve(&mut c, &format!("{}x", u.token)).await, ServerMsg::ProjectModelRefused { reason: ProjectModelRefusal::Stale, .. }));
    assert_eq!(std::fs::read(&local).unwrap(), after);
    let (undone, undoable) = approved(&mut c, &u.token).await;
    assert_eq!((undone.undoes, undone.before.as_deref(), undone.after.as_deref(), undoable), (Some(second.id), Some("\"low\""), Some("\"high\""), false));
    // The undo is the last change now: neither it nor the one it undid is undone again.
    assert_eq!(undo_preview(&mut c, &kept, undone.id).await.unwrap_err().0, ProjectModelRefusal::Stale);
    assert_eq!(undo_preview(&mut c, &kept, second.id).await.unwrap_err().0, ProjectModelRefusal::Stale);
    // Its token is spent.
    assert!(matches!(approve(&mut c, &u.token).await, ServerMsg::ProjectModelRefused { reason: ProjectModelRefusal::Stale, .. }));
    // A new change, undone: exactly the bytes the user had.
    std::fs::write(&local, &before).unwrap();
    let p = preview(&mut c, &kept, Some("medium")).await.unwrap();
    let (third, _) = approved(&mut c, &p.token).await;
    let u = undo_preview(&mut c, &kept, third.id).await.unwrap();
    approved(&mut c, &u.token).await;
    assert_eq!(std::fs::read(&local).unwrap(), before, "exactly the bytes from before");

    // Changed since: refused, left as it is.
    let p = preview(&mut c, &kept, Some("xhigh")).await.unwrap();
    let (fourth, _) = approved(&mut c, &p.token).await;
    let theirs = b"{ \"permissions\" :{ \"allow\": [\"Bash(ls)\"] }, \"effortLevel\": \"xhigh\" }";
    std::fs::write(&local, theirs).unwrap();
    let (reason, message) = undo_preview(&mut c, &kept, fourth.id).await.unwrap_err();
    assert_eq!(reason, ProjectModelRefusal::Stale);
    assert!(message.contains("changed since"), "{message}");
    assert_eq!(std::fs::read(&local).unwrap(), theirs);

    // A file Kaava created: the undo deletes it (its folder stays), after Approve only.
    let fresh = w.work.join("fresh");
    std::fs::create_dir_all(&fresh).unwrap();
    let made = fresh.join(".claude").join("settings.local.json");
    let p = preview(&mut c, &fresh, Some("high")).await.unwrap();
    assert!(p.creates);
    let (write, _) = approved(&mut c, &p.token).await;
    // Another project's change is not this one's to undo.
    assert_eq!(undo_preview(&mut c, &kept, write.id).await.unwrap_err().0, ProjectModelRefusal::Stale);
    let u = undo_preview(&mut c, &fresh, write.id).await.unwrap();
    assert!(u.removes, "Kaava made it, and it would hold only {{}}");
    assert!(made.exists(), "a preview deletes nothing");
    approved(&mut c, &u.token).await;
    assert!(!made.exists() && fresh.join(".claude").is_dir());
    w.stop(child);
}
