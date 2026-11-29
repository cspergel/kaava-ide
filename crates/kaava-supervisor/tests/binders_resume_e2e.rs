//! The binders plan's Task 9 (Phase 1's "Deferred" row, "Resuming an isolated session"): the real
//! supervisor runs the fake Claude (`kaava-test-fake-claude`, no real Claude) as a "New isolated
//! session" in a scratch repository (made by the repo-safety harness's guards, `scratch_git`); its
//! worktree is made a real linked worktree; the tab ends and is resumed. The resumed tab starts in
//! the worktree's folder with exactly `claude --resume <id>` (E13), carries the worktree marker
//! (`SessionInfo.worktree`, its name and branch read from the repository's files) and keeps it
//! after a relaunch; and membership puts it in its repository's binder (M7), not a project of its
//! own. Every wait is bounded (`common::T`, or the stated time).
mod common;
mod scratch_git;

use std::{
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use common::{Client, Frame};
use common::guard::{self, StopOnDrop};
use kaava_ipc::{ClientMsg, Endpoint, LinkState, Program, ResumeMode, ServerMsg, SessionId, SessionInfo, TabRecord, Worktree, endpoint};
use kaava_supervisor::{
    agents::{NoHome, claude::worktree::Homes},
    binders::{
        membership::Index,
        record::Via,
        worktrees,
    },
};

const EXE: &str = env!("CARGO_BIN_EXE_kaava-supervisor");
const FAKE: &str = env!("CARGO_BIN_EXE_kaava-test-fake-claude");
const START: Duration = Duration::from_secs(15);

/// A scratch state folder, Claude folder, and the fake beside its sidecars (it makes and enters
/// `.claude/worktrees/<name>` for `--worktree`, as Claude Code does).
struct World {
    _dir: tempfile::TempDir,
    state: PathBuf,
    claude: PathBuf,
    fake: PathBuf,
}

impl World {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let (state, claude, bin) = (dir.path().join("state"), dir.path().join("claude"), dir.path().join("bin"));
        for d in [&state, &claude, &bin] {
            std::fs::create_dir_all(d).unwrap();
        }
        let fake = bin.join("claude.exe");
        std::fs::copy(FAKE, &fake).unwrap();
        std::fs::write(format!("{}.claude-dir", fake.display()), claude.to_string_lossy().as_bytes()).unwrap();
        std::fs::write(format!("{}.worktree-enter", fake.display()), b"").unwrap();
        World { _dir: dir, state, claude, fake }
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
        guard::started(&self.state, child.id());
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
        Frame::Msg(ServerMsg::Welcome { .. }) => c,
        other => panic!("expected welcome, got {other:?}"),
    }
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

async fn list(c: &mut Client) -> Vec<SessionInfo> {
    c.send(&ClientMsg::List).await;
    let ServerMsg::Sessions { sessions } = c.expect(|m| matches!(m, ServerMsg::Sessions { .. })).await else { unreachable!() };
    sessions
}

fn key(p: &str) -> String {
    p.replace('/', "\\").trim_end_matches('\\').to_lowercase()
}

/// Where membership puts a tab that starts in `folder` (no binder of its own), with the shop
/// binder rooted at `repo` and what the repository's files say of `folder`.
fn binder_of(repo: &Path, folder: &str) -> (Option<String>, Via) {
    let root = repo.to_string_lossy().into_owned();
    let linked = worktrees::read_folder(Path::new(folder)).linked();
    let m = Index::new([("shop", [root.as_str()])]).with_linked(linked).resolve(folder, None, &NoHome);
    (m.binder, m.via)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_resumed_isolated_session_keeps_its_worktree_and_its_repositorys_binder() {
    let w = World::new();
    let _stop = StopOnDrop(w.state.clone());
    let repo = scratch_git::Repo::new(&[(".gitignore", b".claude/worktrees/\n" as &[u8]), ("a.txt", b"one\n")]);
    let (child, ep) = w.start();
    let mut c = connect(&ep).await;
    c.send(&ClientMsg::LoadState { client: "desktop".into() }).await;
    c.expect(|m| matches!(m, ServerMsg::State { .. })).await;
    c.send(&ClientMsg::WatchLinks).await;

    // "New isolated session": Claude Code (the fake) makes and enters its worktree.
    c.send(&ClientMsg::SpawnIsolated { cwd: repo.path.to_string_lossy().into_owned(), name: Some("lint".into()), cols: 100, rows: 30, profile: None }).await;
    let ServerMsg::Spawned { session } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
    let (id, old_key) = (session.session_id, session.key.clone().unwrap());
    let name = session.worktree.clone().expect("an isolated session").name;
    c.attach(id).await;
    let folder = repo.path.join(".claude").join("worktrees").join(&name);
    assert_eq!(key(line_after(&mut c, id, "fake-claude cwd: ").await.trim_end_matches('|')), key(&folder.to_string_lossy()));
    let conv = {
        c.output_until(id, "fake-claude ready ").await;
        let out = c.output(id).to_owned();
        let at = out.rfind("fake-claude ready ").unwrap() + "fake-claude ready ".len();
        out[at..at + 36].to_owned()
    };
    // The fake writes its session file before its first output, so its link may come before that
    // output (or the attach's reply) on a loaded machine: one passed over meanwhile counts.
    c.expect_kept(|m| matches!(m, ServerMsg::Link { session_id, link } if *session_id == id && link.state == LinkState::Linked && link.cwd.is_some())).await;
    c.input(id, "prompt\r").await;
    c.output_until(id, "fake-claude now ").await;
    c.input(id, "exit\r").await;
    c.expect(|m| matches!(m, ServerMsg::Exited { session_id, .. } if *session_id == id)).await;
    // Claude Code's folder made a real linked worktree, on its branch (the test's own git).
    let branch = format!("worktree-{name}");
    repo.git(&["worktree", "add", "-q", "-b", &branch, &folder.to_string_lossy()]);

    // Resume: exactly `claude --resume <id>`, in the worktree's folder, with its marker.
    c.send(&ClientMsg::ResumeAgent { session_id: id, mode: ResumeMode::Resume, folder: None, profile: None, conversation: None }).await;
    let ServerMsg::Resumed { from, session: resumed } = c.expect(|m| matches!(m, ServerMsg::Resumed { .. } | ServerMsg::ResumeRefused { .. })).await else { panic!("refused") };
    assert_eq!(from, id);
    let want = Worktree { name: name.clone(), branch: branch.clone() };
    assert_eq!(resumed.worktree.as_ref(), Some(&want), "the marker");
    let cwd = resumed.cwd.clone().unwrap();
    assert_eq!(key(&cwd), key(&folder.to_string_lossy()));
    c.attach(resumed.session_id).await;
    let argv = line_after(&mut c, resumed.session_id, "fake-claude argv: ").await;
    assert!(argv.ends_with(&format!(r#", "--resume", "{conv}"]"#)) && argv.matches("\", \"").count() == 2, "{argv}");
    // Membership: its repository's binder through the worktree, never a project of its own.
    assert_eq!(binder_of(&repo.path, &cwd), (Some("shop".into()), Via::Worktree));
    let adapter_only = Index::new([("shop", [repo.path.to_string_lossy().as_ref()])]).resolve(&cwd, None, &Homes);
    assert_eq!((adapter_only.binder.as_deref(), adapter_only.via), (Some("shop"), Via::Worktree), "before its .git file is read: the adapter's rule");

    // A plain Claude tab the user opened in a worktree of their own git's (outside the repository,
    // its own branch): no marker of its own, so the resumed tab's comes from the folder's files,
    // with the branch they name.
    let fix = repo.worktree("fix");
    c.send(&ClientMsg::Spawn { program: Program::Claude, cwd: Some(fix.to_string_lossy().into_owned()), cols: 100, rows: 30, profile: None, command: None }).await;
    let ServerMsg::Spawned { session: plain } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
    assert_eq!(plain.worktree, None, "a plain tab carries no marker");
    c.attach(plain.session_id).await;
    c.output_until(plain.session_id, "fake-claude ready ").await;
    c.expect_kept(|m| matches!(m, ServerMsg::Link { session_id, link } if *session_id == plain.session_id && link.state == LinkState::Linked)).await;
    c.input(plain.session_id, "prompt\r").await;
    c.output_until(plain.session_id, "fake-claude now ").await;
    c.input(plain.session_id, "exit\r").await;
    c.expect(|m| matches!(m, ServerMsg::Exited { session_id, .. } if *session_id == plain.session_id)).await;
    c.send(&ClientMsg::ResumeAgent { session_id: plain.session_id, mode: ResumeMode::Resume, folder: None, profile: None, conversation: None }).await;
    let ServerMsg::Resumed { session: fixed, .. } = c.expect(|m| matches!(m, ServerMsg::Resumed { .. } | ServerMsg::ResumeRefused { .. })).await else { panic!("refused") };
    let want_fix = Worktree { name: "fix".into(), branch: "fix".into() };
    assert_eq!(fixed.worktree.as_ref(), Some(&want_fix), "the marker from the files");
    assert_eq!(binder_of(&repo.path, fixed.cwd.as_deref().unwrap()), (Some("shop".into()), Via::Worktree), "M6's shape");
    c.attach(fixed.session_id).await;
    c.output_until(fixed.session_id, "fake-claude ready ").await;

    // Kept across a relaunch: the tabs saved, the supervisor stopped and started again.
    let new_key = resumed.key.clone().unwrap();
    let fix_key = fixed.key.clone().unwrap();
    let keys = [old_key, new_key.clone(), plain.key.clone().unwrap(), fix_key.clone()];
    let tabs = keys.iter().enumerate().map(|(i, k)| TabRecord { position: i as u32, session_key: k.clone(), project: None }).collect();
    c.send(&ClientMsg::SaveLayout { client: "desktop".into(), tabs, layout: serde_json::json!({"preset": "focus"}) }).await;
    c.send(&ClientMsg::LoadState { client: "desktop".into() }).await;
    c.expect(|m| matches!(m, ServerMsg::State { .. })).await;
    for t in [resumed.session_id, fixed.session_id] {
        c.input(t, "exit\r").await;
        c.expect(|m| matches!(m, ServerMsg::Exited { session_id, .. } if *session_id == t)).await;
    }
    c.close().await;
    w.stop(child);

    let (child, ep) = w.start();
    let mut c = connect(&ep).await;
    c.send(&ClientMsg::LoadState { client: "desktop".into() }).await;
    c.expect(|m| matches!(m, ServerMsg::State { .. })).await;
    let all = list(&mut c).await;
    let back = |k: &str| all.iter().find(|s| s.key.as_deref() == Some(k)).cloned().expect("a resumed tab restored");
    assert_eq!(back(&new_key).worktree, Some(want), "the marker after a relaunch");
    assert_eq!(back(&fix_key).worktree, Some(want_fix), "the marker after a relaunch, its branch from the files");
    assert_eq!(binder_of(&repo.path, back(&new_key).cwd.as_deref().unwrap()), (Some("shop".into()), Via::Worktree));
    c.close().await;
    w.stop(child);
}
