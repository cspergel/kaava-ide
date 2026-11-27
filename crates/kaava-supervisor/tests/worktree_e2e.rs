//! Isolated sessions live (docs/research/2026-11-24-repo-safety.md, the user's decision 1): the
//! real supervisor runs the fake Claude (`kaava-test-fake-claude`, no real Claude) for "New
//! isolated session", in scratch repositories (a folder with a `.git` folder: Kaava runs no git).
//!
//! - It runs exactly `claude --worktree kaava-s<NN>-<slug>`: no other argument, in the project's
//!   folder, with the environment a plain Claude tab gets; the tab is told its worktree and branch.
//! - The repository's `.gitignore` is asked about once: a yes adds `.claude/worktrees/` (one line);
//!   a no is never asked again, across a restart; nothing is written in a repository not asked
//!   about, and nothing without a yes.
//! - A folder in no repository is refused by name, and nothing is started.
//! - An isolated tab restored after a restart still says it is isolated.
mod common;

use std::{
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use common::{Client, Frame};
use kaava_ipc::{ClientMsg, Endpoint, FEATURE_WORKTREE, Program, ServerMsg, SessionId, SessionInfo, TabRecord, Worktree, endpoint};

const EXE: &str = env!("CARGO_BIN_EXE_kaava-supervisor");
const FAKE: &str = env!("CARGO_BIN_EXE_kaava-test-fake-claude");
const START: Duration = Duration::from_secs(15);

/// Stops the world's supervisor even when an assertion fails (its sessions, the fakes, end with it).
struct StopOnDrop(PathBuf);
impl Drop for StopOnDrop {
    fn drop(&mut self) {
        let _ = Command::new(EXE).arg("stop").env("KAAVA_STATE_DIR", &self.0).env("KAAVA_TEST", "1").stdin(Stdio::null()).output();
    }
}

/// A scratch world: a state folder, a Claude folder, the fake beside its sidecar, and a work folder.
struct World {
    _dir: tempfile::TempDir,
    state: PathBuf,
    claude: PathBuf,
    fake: PathBuf,
    work: PathBuf,
}

impl World {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let (state, claude, bin, work) = (dir.path().join("state"), dir.path().join("claude"), dir.path().join("bin"), dir.path().join("work"));
        for d in [&state, &claude, &bin, &work] {
            std::fs::create_dir_all(d).unwrap();
        }
        let fake = bin.join("claude.exe");
        std::fs::copy(FAKE, &fake).unwrap();
        std::fs::write(format!("{}.claude-dir", fake.display()), claude.to_string_lossy().as_bytes()).unwrap();
        World { _dir: dir, state, claude, fake, work }
    }

    /// A scratch repository `name` under the work folder: a `.git` folder, nothing run.
    fn repo(&self, name: &str) -> PathBuf {
        let r = self.work.join(name);
        std::fs::create_dir_all(r.join(".git").join("refs").join("heads")).unwrap();
        std::fs::write(r.join(".git").join("HEAD"), "ref: refs/heads/main\n").unwrap();
        r
    }

    fn start(&self) -> (Child, Endpoint) {
        let mut child = Command::new(EXE)
            .arg("run")
            .env("KAAVA_STATE_DIR", &self.state)
            .env("KAAVA_TEST", "1")
            .env("KAAVA_CLAUDE_PATH", &self.fake)
            .env("KAAVA_CLAUDE_CONFIG_DIR", &self.claude)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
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
        let out = Command::new(EXE).arg("stop").env("KAAVA_STATE_DIR", &self.state).env("KAAVA_TEST", "1").stdin(Stdio::null()).output().unwrap();
        assert!(out.status.success());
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
        Frame::Msg(ServerMsg::Welcome { features, .. }) => assert!(features.iter().any(|f| f == FEATURE_WORKTREE), "{features:?}"),
        other => panic!("expected welcome, got {other:?}"),
    }
    c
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

/// An isolated session in `cwd`, attached: its info, and whether the user is to be asked about the
/// repository's `.gitignore` (the `worktree_ignore` right after its `spawned`, or the reply to a
/// `list` sent after it: nothing in between).
async fn isolated(c: &mut Client, cwd: &Path, name: Option<&str>) -> (SessionInfo, Option<String>) {
    c.send(&ClientMsg::SpawnIsolated { cwd: cwd.to_string_lossy().into_owned(), name: name.map(str::to_owned), cols: 100, rows: 30, profile: None }).await;
    let ServerMsg::Spawned { session } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
    c.send(&ClientMsg::List).await;
    let ask = match c.expect(|m| matches!(m, ServerMsg::WorktreeIgnore { .. } | ServerMsg::Sessions { .. })).await {
        ServerMsg::WorktreeIgnore { path } => {
            c.expect(|m| matches!(m, ServerMsg::Sessions { .. })).await;
            Some(path)
        }
        _ => None,
    };
    c.attach(session.session_id).await;
    (session, ask)
}

/// Its fake Claude asked to leave, and gone.
async fn exit(c: &mut Client, id: SessionId) {
    c.input(id, "exit\r").await;
    c.expect(|m| matches!(m, ServerMsg::Exited { session_id, .. } if *session_id == id)).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_isolated_session_runs_exactly_claude_worktree_name_and_asks_about_the_gitignore_once() {
    let w = World::new();
    let _stop = StopOnDrop(w.state.clone());
    let (child, ep) = w.start();
    let mut c = connect(&ep).await;
    let app = w.repo("app");
    let sub = app.join("src");
    std::fs::create_dir_all(&sub).unwrap();

    // A plain Claude tab first: its argv and environment, to compare with.
    c.send(&ClientMsg::Spawn { program: Program::Claude, cwd: Some(app.to_string_lossy().into_owned()), cols: 100, rows: 30, profile: None }).await;
    let ServerMsg::Spawned { session: plain } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
    c.attach(plain.session_id).await;
    let env = line_after(&mut c, plain.session_id, "fake-claude env: ").await;
    assert!(line_after(&mut c, plain.session_id, "fake-claude argv: ").await.matches("\", \"").count() == 0, "a plain Claude tab got arguments");
    assert_eq!(plain.worktree, None);

    // Isolated, from a folder inside the repository: S02, named from the user's words.
    let (s, ask) = isolated(&mut c, &sub, Some("Fix the Lint!")).await;
    assert_eq!(s.worktree, Some(Worktree { name: "kaava-s02-fix-the-lint".into(), branch: "worktree-kaava-s02-fix-the-lint".into() }));
    assert_eq!(s.program, Program::Claude);
    let argv = line_after(&mut c, s.session_id, "fake-claude argv: ").await;
    assert!(argv.ends_with(r#", "--worktree", "kaava-s02-fix-the-lint"]"#) && argv.matches("\", \"").count() == 2, "not exactly claude --worktree <name>: {argv}");
    assert_eq!(line_after(&mut c, s.session_id, "fake-claude cwd: ").await, format!("{}|", sub.display()), "not the project's folder");
    assert_eq!(line_after(&mut c, s.session_id, "fake-claude env: ").await, env, "the environment differs from a plain Claude tab's");
    // Asked about the repository's root, and nothing written before the answer.
    assert_eq!(ask.as_deref(), Some(app.to_string_lossy().as_ref()));
    assert!(!app.join(".gitignore").exists(), ".gitignore written without a yes");

    // A yes: one line added; from then on nothing is asked.
    c.send(&ClientMsg::IgnoreWorktrees { path: ask.unwrap(), add: true }).await;
    let (s2, ask) = isolated(&mut c, &app, None).await;
    assert_eq!(std::fs::read_to_string(app.join(".gitignore")).unwrap(), ".claude/worktrees/\n");
    assert_eq!((s2.worktree.unwrap().name, ask), ("kaava-s03".to_owned(), None));

    // An answer about a repository it was not asked about writes nothing.
    let other = w.repo("other");
    c.send(&ClientMsg::IgnoreWorktrees { path: other.to_string_lossy().into_owned(), add: true }).await;
    assert!(c.expect_error().await.contains("no question"));
    assert!(!other.join(".gitignore").exists());

    // A folder in no repository: refused by name, nothing started.
    let plain_dir = w.work.join("not-a-repo");
    std::fs::create_dir_all(&plain_dir).unwrap();
    c.send(&ClientMsg::SpawnIsolated { cwd: plain_dir.to_string_lossy().into_owned(), name: None, cols: 100, rows: 30, profile: None }).await;
    let err = c.expect_error().await;
    assert!(err.contains("not isolated") && err.contains("no git repository"), "{err}");
    c.send(&ClientMsg::List).await;
    let ServerMsg::Sessions { sessions } = c.expect(|m| matches!(m, ServerMsg::Sessions { .. })).await else { unreachable!() };
    assert_eq!(sessions.len(), 3, "a session was started for the refused one");

    for id in [plain.session_id, s.session_id, s2.session_id] {
        exit(&mut c, id).await;
    }
    c.close().await;
    w.stop(child);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_no_is_kept_across_a_restart_and_an_isolated_tab_comes_back_isolated() {
    let w = World::new();
    let _stop = StopOnDrop(w.state.clone());
    let (child, ep) = w.start();
    let mut c = connect(&ep).await;
    c.send(&ClientMsg::LoadState { client: "desktop".into() }).await;
    c.expect(|m| matches!(m, ServerMsg::State { .. })).await;
    let repo = w.repo("app");
    std::fs::write(repo.join(".gitignore"), "target/\r\n").unwrap();

    let (s, ask) = isolated(&mut c, &repo, Some("docs")).await;
    assert_eq!(ask.as_deref(), Some(repo.to_string_lossy().as_ref()));
    c.send(&ClientMsg::IgnoreWorktrees { path: ask.unwrap(), add: false }).await;
    let (s2, ask) = isolated(&mut c, &repo, Some("docs")).await;
    assert_eq!(ask, None, "asked again after a no");
    assert_eq!(std::fs::read(repo.join(".gitignore")).unwrap(), b"target/\r\n", "a no changed .gitignore");
    // Its tab kept, so it is restored after the restart.
    let key = s.key.clone().unwrap();
    c.send(&ClientMsg::SaveLayout { client: "desktop".into(), tabs: vec![TabRecord { position: 0, session_key: key.clone(), project: None }], layout: serde_json::json!({}) }).await;
    for id in [s.session_id, s2.session_id] {
        exit(&mut c, id).await;
    }
    c.close().await;
    w.stop(child);

    let (child, ep) = w.start();
    let mut c = connect(&ep).await;
    c.send(&ClientMsg::LoadState { client: "desktop".into() }).await;
    c.expect(|m| matches!(m, ServerMsg::State { .. })).await;
    c.send(&ClientMsg::List).await;
    let ServerMsg::Sessions { sessions } = c.expect(|m| matches!(m, ServerMsg::Sessions { .. })).await else { unreachable!() };
    let back = sessions.iter().find(|r| r.key.as_deref() == Some(key.as_str())).expect("the isolated tab's session restored");
    assert_eq!(back.worktree, Some(Worktree { name: "kaava-s01-docs".into(), branch: "worktree-kaava-s01-docs".into() }));
    let (s3, ask) = isolated(&mut c, &repo, None).await;
    assert_eq!(ask, None, "asked again after a restart");
    exit(&mut c, s3.session_id).await;
    c.close().await;
    w.stop(child);
}
