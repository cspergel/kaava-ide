//! A task given to another agent in its own copy (kaava_ipc::task), end to end: the real supervisor on
//! a scratch state folder, the fake Codex and the fake Claude (no real agent), real git in a scratch
//! repository. Spawned; what the agent writes seen, brought in, seen no more; a conflict that changes
//! nothing; the tab restored after a restart; the copy taken away. And an agent that doesn't start
//! leaves no copy.
mod common;
mod scratch_git;

use std::{
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use common::{
    Client, Frame,
    guard::{self, StopOnDrop},
};
use kaava_ipc::{ClientMsg, Endpoint, FEATURE_TASK, Program, ServerMsg, SessionInfo, TabRecord, TaskBrought, TaskChanges, TaskCopy, endpoint};
use scratch_git::Repo;

const EXE: &str = env!("CARGO_BIN_EXE_kaava-supervisor");
const FAKE_CODEX: &str = env!("CARGO_BIN_EXE_kaava-test-fake-codex");
const FAKE_CLAUDE: &str = env!("CARGO_BIN_EXE_kaava-test-fake-claude");
const START: Duration = Duration::from_secs(15);

struct World {
    _dir: tempfile::TempDir,
    state: PathBuf,
    codex: PathBuf,
    claude: PathBuf,
    homes: PathBuf,
}

impl World {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        // As the supervisor's own `copies` are named: the long name of this PC's temporary folder.
        let base = PathBuf::from(std::fs::canonicalize(dir.path()).unwrap().to_string_lossy().trim_start_matches(r"\\?\").to_owned());
        let (state, bin, homes) = (base.join("state"), base.join("bin"), base.join("homes"));
        for d in [&state, &bin, &homes] {
            std::fs::create_dir_all(d).unwrap();
        }
        let fake = |from: &str, name: &str, sidecar: &str| {
            let exe = bin.join(name);
            std::fs::copy(from, &exe).unwrap();
            std::fs::write(format!("{}.{sidecar}", exe.display()), homes.to_string_lossy().as_bytes()).unwrap();
            exe
        };
        let (codex, claude) = (fake(FAKE_CODEX, "codex.exe", "codex-home"), fake(FAKE_CLAUDE, "claude.exe", "claude-dir"));
        World { _dir: dir, state, codex, claude, homes }
    }

    async fn start(&self) -> (Child, Client) {
        let mut child = Command::new(EXE)
            .arg("run")
            .env("KAAVA_STATE_DIR", &self.state)
            .env("KAAVA_TEST", "1")
            .env("KAAVA_CODEX_PATH", &self.codex)
            .env("KAAVA_CODEX_HOME", &self.homes)
            .env("KAAVA_CLAUDE_PATH", &self.claude)
            .env("KAAVA_CLAUDE_CONFIG_DIR", &self.homes)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        guard::started(&self.state, child.id());
        let deadline = Instant::now() + START;
        let ep: Endpoint = loop {
            if let Some(ep) = endpoint::read_live(&self.state)
                && ep.pid == child.id()
            {
                break ep;
            }
            assert!(child.try_wait().unwrap().is_none(), "the supervisor exited at start");
            assert!(Instant::now() < deadline, "no endpoint within {START:?}");
            std::thread::sleep(Duration::from_millis(50));
        };
        let mut c = Client::connect_raw(ep.port).await;
        c.send(&ClientMsg::Hello { token: ep.token.clone(), role: None }).await;
        match c.next().await {
            Frame::Msg(ServerMsg::Welcome { features, .. }) => assert!(features.iter().any(|f| f == FEATURE_TASK), "{features:?}"),
            other => panic!("expected welcome, got {other:?}"),
        }
        c.send(&ClientMsg::LoadState { client: "desktop".into() }).await;
        c.expect(|m| matches!(m, ServerMsg::State { .. })).await;
        (child, c)
    }

    async fn stop(&self, mut child: Child) {
        let out = Command::new(EXE).arg("stop").env("KAAVA_STATE_DIR", &self.state).env("KAAVA_TEST", "1").stdin(Stdio::null()).output().unwrap();
        assert!(out.status.success());
        let deadline = Instant::now() + START;
        while child.try_wait().unwrap().is_none() {
            assert!(Instant::now() < deadline, "the supervisor did not exit");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    /// The copies there are, whatever project they are of.
    fn copies(&self) -> Vec<PathBuf> {
        let mut v = Vec::new();
        for p in std::fs::read_dir(self.state.join("copies")).into_iter().flatten().flatten().filter(|p| p.file_name() != ".tmp") {
            v.extend(std::fs::read_dir(p.path()).unwrap().flatten().map(|e| e.path()));
        }
        v
    }
}

fn spawn(agent: &str, cwd: &Path, text: &str) -> ClientMsg {
    ClientMsg::SpawnTask { agent: agent.into(), cwd: cwd.to_string_lossy().into_owned(), cols: 200, rows: 30, text: text.into() }
}

/// `spawned`, then at once `task_started` for that session.
async fn started(c: &mut Client) -> (SessionInfo, TaskCopy) {
    let ServerMsg::Spawned { session } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. } | ServerMsg::TaskStarted { .. })).await else { panic!("task_started before spawned") };
    let ServerMsg::TaskStarted { session_id, task } = c.expect(|m| matches!(m, ServerMsg::TaskStarted { .. })).await else { unreachable!() };
    assert_eq!(session_id, session.session_id);
    (session, task)
}

async fn look(c: &mut Client, copy: &str) -> TaskChanges {
    c.send(&ClientMsg::TaskLook { copy: copy.into(), diff: true }).await;
    let ServerMsg::TaskLooked { copy: of, changes, why, gone } = c.expect(|m| matches!(m, ServerMsg::TaskLooked { .. })).await else { unreachable!() };
    assert_eq!((of.as_str(), gone), (copy, false), "{why:?}");
    *changes.unwrap_or_else(|| panic!("{why:?}"))
}

async fn bring(c: &mut Client, copy: &str, tree: &str) -> TaskBrought {
    c.send(&ClientMsg::TaskBring { copy: copy.into(), tree: tree.into() }).await;
    let ServerMsg::TaskBrought { copy: of, brought } = c.expect(|m| matches!(m, ServerMsg::TaskBrought { .. })).await else { unreachable!() };
    assert_eq!(of, copy);
    brought
}

async fn remove(c: &mut Client, copy: &str, lose: bool) -> (Option<String>, bool) {
    c.send(&ClientMsg::TaskRemove { copy: copy.into(), lose }).await;
    let ServerMsg::TaskRemoved { why, unbrought, .. } = c.expect(|m| matches!(m, ServerMsg::TaskRemoved { .. })).await else { unreachable!() };
    (why, unbrought)
}

async fn typed(c: &mut Client, s: &SessionInfo, line: &str, says: &str) {
    c.send(&ClientMsg::Input { session_id: s.session_id, data: format!("{line}\r") }).await;
    c.output_until(s.session_id, says).await;
}

/// 2026-12-29, must fail with `spawned` alone replayed: a task asked again with its key is told both its
/// answers, its copy too, and is given once.
#[tokio::test(flavor = "multi_thread")]
async fn a_task_asked_again_with_its_key_is_told_its_copy_and_given_once() {
    let w = World::new();
    let _stop = StopOnDrop(w.state.clone());
    let r = Repo::new(&[("a.txt", b"one\n")]);
    let (child, mut c) = w.start().await;
    let mut got = Vec::new();
    for req in [1, 2] {
        c.send(&ClientMsg::Request { req, key: Some("task-1".into()), msg: Box::new(spawn("codex", &r.path, "Add a test")) }).await;
        let ServerMsg::Answer { req: of, msg } = c.expect(|m| matches!(m, ServerMsg::Answer { .. })).await else { unreachable!() };
        let ServerMsg::Spawned { session } = *msg else { panic!("{msg:?}") };
        let ServerMsg::TaskStarted { session_id, task } = c.expect(|m| matches!(m, ServerMsg::TaskStarted { .. })).await else { unreachable!() };
        assert_eq!((of, session_id), (req, session.session_id));
        got.push((session_id, task));
    }
    assert_eq!(got[0], got[1]);
    assert_eq!(w.copies().len(), 1);
    w.stop(child).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_task_is_worked_on_in_its_copy_and_comes_back_on_the_users_click() {
    let w = World::new();
    let _stop = StopOnDrop(w.state.clone());
    let r = Repo::new(&[("src/a.txt", b"one\ntwo\n"), ("b.txt", b"b\n")]);
    r.git(&["config", "core.autocrlf", "false"]);
    r.write("b.txt", b"uncommitted\n");
    let (head, index) = (r.head(), std::fs::read(r.git_dir().join("index")).unwrap());
    let (child, mut c) = w.start().await;

    // Started in the copy, in the folder the user was in, the task its whole first message.
    c.send(&spawn("codex", &r.path.join("src"), "Fix the \"lint\".\nThen stop.")).await;
    let (s, task) = started(&mut c).await;
    let copy = PathBuf::from(&task.copy);
    assert_eq!((task.branch.as_str(), Path::new(&task.from), w.copies()), ("kaava/fix-the-lint-then-stop", r.path.as_path(), vec![copy.clone()]));
    assert_eq!((s.agent.as_deref(), s.cwd.as_deref()), (Some("codex"), Some(copy.join("src").to_string_lossy().as_ref())));
    assert_eq!(std::fs::read(copy.join("b.txt")).unwrap(), b"uncommitted\n");
    c.attach(s.session_id).await;
    c.output_until(s.session_id, r#"fake-codex argv: ["Fix the \"lint\".\nThen stop."]"#).await;
    assert!(look(&mut c, &task.copy).await.files.is_empty());

    // Written there, not in the project; then brought in, seen no more.
    typed(&mut c, &s, r"write a.txt|one\nTWO\n", "fake-codex wrote a.txt").await;
    typed(&mut c, &s, r"write new/n.txt|new\n", "fake-codex wrote new/n.txt").await;
    typed(&mut c, &s, r"write tmp.txt|x", "fake-codex wrote tmp.txt").await;
    typed(&mut c, &s, "delete tmp.txt", "fake-codex deleted tmp.txt").await;
    let l = look(&mut c, &task.copy).await;
    assert_eq!(l.files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["src/a.txt", "src/new/n.txt"]);
    assert!(l.diff.as_deref().unwrap().contains("-two\n+TWO\n"), "{l:?}");
    assert_eq!(std::fs::read(r.path.join("src/a.txt")).unwrap(), b"one\ntwo\n", "not before the click");
    assert_eq!(bring(&mut c, &task.copy, &l.tree).await, TaskBrought::Done { files: 2 });
    assert_eq!(std::fs::read(r.path.join("src/a.txt")).unwrap(), b"one\nTWO\n");
    assert_eq!(std::fs::read(r.path.join("src/new/n.txt")).unwrap(), b"new\n");
    assert!(look(&mut c, &task.copy).await.files.is_empty());

    // As a phone sees it: by the desktop's number, with the diff, and no folder and no tree to bring in.
    c.send(&ClientMsg::SetSetting { key: kaava_ipc::PHONE_REMOTE_SETTING.into(), value: "on".into() }).await;
    typed(&mut c, &s, r"write p.txt|phone\n", "fake-codex wrote p.txt").await;
    let told = |id: u64, copy: &str| serde_json::from_value::<kaava_ipc::RemoteTask>(serde_json::json!({ "id": id, "title": "t", "stage": "ready", "copy": copy })).unwrap();
    let not_a_copy = r.path.to_string_lossy().into_owned();
    c.send(&ClientMsg::Workspace(kaava_ipc::RemoteWorkspace { tasks: vec![told(7, &task.copy), told(8, &not_a_copy)], ..Default::default() })).await;
    c.send(&ClientMsg::List).await;
    c.expect(|m| matches!(m, ServerMsg::Sessions { .. })).await;
    let ep = endpoint::read_live(&w.state).unwrap();
    let mut phone = Client::connect_raw(ep.port).await;
    phone.send(&ClientMsg::Hello { token: ep.token.clone(), role: Some(kaava_ipc::Role::Bridge) }).await;
    phone.send(&ClientMsg::TaskSee { task: 7 }).await;
    let m = phone.expect(|m| matches!(m, ServerMsg::TaskSeen { .. })).await;
    let json = serde_json::to_string(&m).unwrap();
    let ServerMsg::TaskSeen { task: 7, changes: Some(seen), why: None, gone: false } = m else { panic!("{m:?}") };
    assert_eq!((seen.files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), seen.tree.as_str()), (vec!["src/p.txt"], ""));
    assert!(seen.diff.as_deref().unwrap().contains("+phone\n") && !json.contains("copies"), "{json}");
    phone.send(&ClientMsg::TaskSee { task: 8 }).await;
    let m = phone.expect(|m| matches!(m, ServerMsg::TaskSeen { .. })).await;
    assert!(matches!(m, ServerMsg::TaskSeen { task: 8, changes: None, why: Some(_), .. }), "the user's own folder was read: {m:?}");
    // Git fails, in words with the project's folder in them: the desktop is told them, the phone is not.
    let config = r.path.join(".git/config");
    let was = std::fs::read(&config).unwrap();
    let broken = r.path.join(".git/broken");
    std::fs::write(&broken, "[broken").unwrap();
    std::fs::write(&config, format!("{}\n[include]\n\tpath = {}\n", String::from_utf8_lossy(&was), broken.to_string_lossy().replace('\\', "/"))).unwrap();
    c.send(&ClientMsg::TaskLook { copy: task.copy.clone(), diff: false }).await;
    let ServerMsg::TaskLooked { why: Some(whole), .. } = c.expect(|m| matches!(m, ServerMsg::TaskLooked { .. })).await else { panic!("it was read") };
    phone.send(&ClientMsg::TaskSee { task: 7 }).await;
    let m = phone.expect(|m| matches!(m, ServerMsg::TaskSeen { .. })).await;
    std::fs::write(&config, was).unwrap();
    std::fs::remove_file(&broken).unwrap();
    let ServerMsg::TaskSeen { task: 7, changes: None, why: Some(why), gone: false } = m else { panic!("{m:?}") };
    let name = r.path.file_name().unwrap().to_string_lossy();
    assert!(whole.contains(&*name), "the check needs a path in it: {whole}");
    assert!(!why.contains(['\\', '/']) && !why.contains(&*name) && why.len() > 10, "{why}");
    phone.close().await;
    typed(&mut c, &s, "delete p.txt", "fake-codex deleted p.txt").await;

    // Both change one line: nothing at all is written.
    typed(&mut c, &s, r"write a.txt|one\nagent\n", "fake-codex wrote a.txt").await;
    typed(&mut c, &s, r"write 0.txt|other\n", "fake-codex wrote 0.txt").await;
    r.write("src/a.txt", b"one\nuser\n");
    let l = look(&mut c, &task.copy).await;
    assert_eq!(bring(&mut c, &task.copy, &l.tree).await, TaskBrought::Conflict { files: vec!["src/a.txt".into()] });
    assert_eq!(std::fs::read(r.path.join("src/a.txt")).unwrap(), b"one\nuser\n");
    assert!(!r.path.join("src/0.txt").exists());
    typed(&mut c, &s, r"write 0.txt|moved on\n", "fake-codex wrote 0.txt").await;
    assert_eq!(bring(&mut c, &task.copy, &l.tree).await, TaskBrought::Changed);
    assert_eq!((r.head(), std::fs::read(r.git_dir().join("index")).unwrap()), (head, index), "the project's commit and index");

    // Not while its tab works in it, even told to lose.
    let (why, unbrought) = remove(&mut c, &task.copy, true).await;
    assert!(why.as_deref().unwrap().contains(&s.title) && !unbrought, "{why:?}");
    // No folder but a copy, whatever is asked.
    let (why, _) = remove(&mut c, &r.path.to_string_lossy(), true).await;
    assert!(why.is_some() && r.path.join("b.txt").exists());

    // An ordinary tab: restored after a restart, in the copy; which is still one.
    let key = s.key.clone().unwrap();
    c.send(&ClientMsg::SaveLayout { client: "desktop".into(), tabs: vec![TabRecord { position: 0, session_key: key.clone(), project: None }], layout: serde_json::json!({}) }).await;
    c.send(&ClientMsg::Input { session_id: s.session_id, data: "exit\r".into() }).await;
    c.expect(|m| matches!(m, ServerMsg::Exited { session_id, .. } if *session_id == s.session_id)).await;
    c.close().await;
    w.stop(child).await;
    let (child, mut c) = w.start().await;
    c.send(&ClientMsg::List).await;
    let ServerMsg::Sessions { sessions } = c.expect(|m| matches!(m, ServerMsg::Sessions { .. })).await else { unreachable!() };
    let back = sessions.iter().find(|b| b.key.as_deref() == Some(key.as_str())).expect("the task's tab restored");
    assert_eq!((back.agent.as_deref(), back.cwd.as_deref()), (Some("codex"), s.cwd.as_deref()));
    c.send(&ClientMsg::ResumeCheck { session_id: back.session_id }).await;
    let m = c.expect(|m| matches!(m, ServerMsg::ResumeReady { .. } | ServerMsg::ResumeRefused { .. })).await;
    assert!(matches!(m, ServerMsg::ResumeReady { .. }), "{m:?}");

    // Taken away: only told to lose what was not brought in.
    let (why, unbrought) = remove(&mut c, &task.copy, false).await;
    assert!(why.is_some() && unbrought && copy.exists());
    assert_eq!(remove(&mut c, &task.copy, true).await, (None, false));
    assert!(!copy.exists() && w.copies().is_empty());
    assert_eq!(r.git(&["for-each-ref", "--format=%(refname:short)", "refs/heads"]).trim(), "main");
    c.send(&ClientMsg::TaskLook { copy: task.copy.clone(), diff: false }).await;
    let m = c.expect(|m| matches!(m, ServerMsg::TaskLooked { .. })).await;
    assert!(matches!(m, ServerMsg::TaskLooked { gone: true, changes: None, .. }), "{m:?}");
    c.close().await;
    w.stop(child).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn claude_takes_a_task_too_and_what_doesnt_start_leaves_nothing() {
    let w = World::new();
    let _stop = StopOnDrop(w.state.clone());
    let r = Repo::new(&[("a.txt", b"a\n")]);
    let (child, mut c) = w.start().await;

    // Refused: no such agent, a flag for a task, no repository, a program that doesn't start.
    let plain = w.homes.join("plain");
    std::fs::create_dir_all(&plain).unwrap();
    for (m, says) in [(spawn("gemini", &r.path, "x y"), "gemini"), (spawn("codex", &r.path, "--yolo"), "task"), (spawn("codex", &plain, "x y"), "Git repository")] {
        c.send(&m).await;
        let e = c.expect_error().await;
        assert!(e.contains(says), "{e}");
    }
    let good = std::fs::read(&w.codex).unwrap();
    std::fs::write(&w.codex, b"no program").unwrap();
    c.send(&spawn("codex", &r.path, "never started")).await;
    let e = c.expect_error().await;
    assert!(!e.is_empty());
    std::fs::write(&w.codex, good).unwrap();
    assert_eq!(w.copies(), Vec::<PathBuf>::new(), "{e}");
    assert_eq!(r.git(&["for-each-ref", "--format=%(refname:short)", "refs/heads"]).trim(), "main");
    assert_eq!(r.git(&["worktree", "list"]).lines().count(), 1);

    // Claude, given one word that is one of its subcommands: a message all the same.
    c.send(&spawn("claude", &r.path, "update")).await;
    let (s, task) = started(&mut c).await;
    assert_eq!((s.program, task.branch.as_str()), (Program::Claude, "kaava/update"));
    c.attach(s.session_id).await;
    c.output_until(s.session_id, r#"claude.exe", "update "]"#).await;
    c.output_until(s.session_id, "fake-claude ready").await;
    typed(&mut c, &s, r"write a.txt|b\nc\n", "fake-claude wrote a.txt").await;
    typed(&mut c, &s, "write sub/x.txt|x", "fake-claude wrote sub/x.txt").await;
    typed(&mut c, &s, "delete sub/x.txt", "fake-claude deleted sub/x.txt").await;
    let l = look(&mut c, &task.copy).await;
    assert_eq!((l.files.len(), l.files[0].path.as_str(), l.added, l.removed), (1, "a.txt", 2, 1));
    assert_eq!(bring(&mut c, &task.copy, &l.tree).await, TaskBrought::Done { files: 1 });
    c.send(&ClientMsg::Input { session_id: s.session_id, data: "exit\r".into() }).await;
    c.expect(|m| matches!(m, ServerMsg::Exited { session_id, .. } if *session_id == s.session_id)).await;
    assert_eq!(remove(&mut c, &task.copy, false).await, (None, false));
    c.close().await;
    w.stop(child).await;
}

/// 2026-12-28: what a stopped supervisor left half made is gone at the next start; and that the saved
/// state can't be written (SQLite's own "disk is full" here) is told to a window that saves, and at once to
/// one that comes later.
#[tokio::test(flavor = "multi_thread")]
async fn a_start_clears_a_half_made_copy_and_a_full_disk_is_told() {
    use kaava_supervisor::{server, session::SessionManager, state::Store, task_copy};
    let w = World::new();
    let r = Repo::new(&[("a.txt", b"a\n")]);
    let made = task_copy::make(&w.state, &r.path, "Half").unwrap().task;
    let own = r.git_dir().join("worktrees").join(Path::new(&made.copy).file_name().unwrap());
    for f in ["kaava-task.json", "kaava-task.again.json"] {
        std::fs::remove_file(own.join(f)).unwrap();
    }
    let mark = serde_json::json!({ "copy": made.copy, "from": made.from, "branch": made.branch, "commit": r.git(&["rev-parse", "HEAD"]).trim() });
    std::fs::write(w.state.join("copies").join(".making-1.json"), mark.to_string()).unwrap();

    let store = std::sync::Arc::new(Store::open(&w.state).unwrap());
    let manager = std::sync::Arc::new(SessionManager::new(1 << 20).with_store(std::sync::Arc::clone(&store)).unwrap());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(server::serve_with(listener, "tok".into(), manager, std::sync::Arc::default(), server::ServerConfig::default()));
    let window = async || {
        let mut c = Client::connect_raw(port).await;
        c.send(&ClientMsg::Hello { token: "tok".into(), role: None }).await;
        c.send(&ClientMsg::LoadState { client: "native".into() }).await;
        c
    };
    let told = |m: &ServerMsg| matches!(m, ServerMsg::State { .. } | ServerMsg::Saving { .. });
    let full = ServerMsg::Saving { trouble: Some(kaava_ipc::SaveTrouble::DiskFull) };
    let mut c = window().await;
    assert!(matches!(c.expect(told).await, ServerMsg::State { .. }), "all is well at first");
    let deadline = Instant::now() + START;
    while Path::new(&made.copy).exists() {
        assert!(Instant::now() < deadline, "the copy half made is still there");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let pages = |n: u32| store.exec(move |db| Ok(db.conn().execute_batch(&format!("PRAGMA max_page_count = {n};"))?)).unwrap();
    let save = ClientMsg::SaveLayout { client: "native".into(), tabs: Vec::new(), layout: serde_json::json!({ "v": "w".repeat(60_000) }) };
    pages(1);
    c.send(&save).await;
    assert_eq!(c.expect(told).await, full);
    let mut late = window().await;
    assert_eq!(late.expect(told).await, full, "before its saved tabs");
    pages(100_000);
    c.send(&save).await;
    assert_eq!(c.expect(told).await, ServerMsg::Saving { trouble: None });
    server.abort();
}

/// Two agents in one folder, playing their turns (`helpers/play.rs`): the desktop reads both conversations,
/// a step's lines, and what changed since one of them looked, with Kaava Remote off.
#[tokio::test(flavor = "multi_thread")]
async fn the_desktop_reads_two_conversations_and_the_work_between_them() {
    let w = World::new();
    let _stop = StopOnDrop(w.state.clone());
    let r = Repo::new(&[("retry.ts", b"a\nb\nc\n")]);
    r.git(&["config", "core.autocrlf", "false"]);
    let turns = w.homes.join("turns.json");
    let play = serde_json::json!([{ "when": "Fix it", "do": [{ "read": "retry.ts" }, { "edit": "retry.ts", "text": "a\nB\nc\n" }, { "ran": "npm test", "out": "Tests  1 failed | 3 passed (4)", "failed": true }, { "said": "Fixed it." }] }]);
    std::fs::write(&turns, play.to_string()).unwrap();
    for exe in [&w.codex, &w.claude] {
        std::fs::write(format!("{}.turns", exe.display()), turns.to_string_lossy().as_bytes()).unwrap();
    }
    let (child, mut c) = w.start().await;
    let cwd = r.path.to_string_lossy().into_owned();
    c.send(&ClientMsg::WatchLinks).await;
    for agent in ["claude", "codex"] {
        r.write("retry.ts", b"a\nb\nc\n");
        c.send(&ClientMsg::SpawnAgent { agent: agent.into(), cwd: Some(cwd.clone()), cols: 100, rows: 30, profile: None, text: None, model: None }).await;
        let ServerMsg::Spawned { session: s } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
        let id = s.session_id;
        c.attach(id).await;
        c.output_until(id, &format!("fake-{agent} ready")).await;
        c.send(&ClientMsg::Work { session_id: id, since: None, diff: false }).await;
        let ServerMsg::Work { work: Some(before), tests: None, .. } = c.expect(|m| matches!(m, ServerMsg::Work { .. })).await else { panic!("no work") };
        c.send(&ClientMsg::Input { session_id: id, data: "\x1b[200~Fix it\rplease\x1b[201~\r".into() }).await;
        let deadline = Instant::now() + START;
        let t = loop {
            c.send(&ClientMsg::Talk { session_id: id, conv: None, from: None, most: 50 }).await;
            let ServerMsg::Talk { talk, .. } = c.expect(|m| matches!(m, ServerMsg::Talk { .. })).await else { unreachable!() };
            if let Some(t) = talk.filter(|t| t.items.iter().any(|i| matches!(i, kaava_ipc::TalkItem::Said { .. }))) {
                break t;
            }
            assert!(Instant::now() < deadline, "{agent} said nothing");
            tokio::time::sleep(Duration::from_millis(50)).await;
        };
        assert!(matches!(&t.items[0], kaava_ipc::TalkItem::You { text, mid: false, .. } if text == "Fix it\nplease"), "{:?}", t.items);
        let edit = t.items.iter().find_map(|i| match i {
            kaava_ipc::TalkItem::Did { id, tool, .. } if matches!(tool.as_str(), "Edit" | "apply_patch") => Some(id.clone()),
            _ => None,
        });
        c.send(&ClientMsg::TalkStep { session_id: id, conv: t.conv.clone(), step: edit.expect("an edit") }).await;
        let ServerMsg::TalkStep { detail: Some(d), .. } = c.expect(|m| matches!(m, ServerMsg::TalkStep { .. })).await else { panic!("no step") };
        assert_eq!(d.changes[0].diff, " a\n-b\n+B\n c", "{agent}");
        c.send(&ClientMsg::Work { session_id: id, since: Some(before.changes.tree.clone()), diff: true }).await;
        let ServerMsg::Work { since, work: Some(k), tests: Some(tests), .. } = c.expect(|m| matches!(m, ServerMsg::Work { .. })).await else { panic!("no work") };
        assert_eq!((since.as_deref(), k.changes.files.len(), k.from_commit), (Some(before.changes.tree.as_str()), 1, false));
        assert!(k.changes.diff.as_deref().unwrap().contains("-b\n+B\n"));
        assert_eq!((tests.state, tests.failed, tests.passed), (kaava_ipc::CheckState::Failed, Some(1), Some(3)), "{agent}");

        c.send(&ClientMsg::Kill { session_id: id }).await;
    }
    c.send(&ClientMsg::Work { session_id: 9999, since: None, diff: true }).await;
    let ServerMsg::Work { work: None, why: Some(_), .. } = c.expect(|m| matches!(m, ServerMsg::Work { .. })).await else { panic!("work of no session") };
    c.close().await;
    w.stop(child).await;
}

/// A new tab given its first message and its model (kaava_ipc::FEATURE_SPAWN_FIRST): each is one argument of
/// the agent's own command line, the message last and whole; it runs in the folder itself, is linked, and
/// is resumed after a restart by its conversation alone. A message or model that could be read as a flag
/// starts nothing; with neither, the agent starts with no argument.
#[tokio::test(flavor = "multi_thread")]
async fn a_tab_starts_with_its_first_message_and_model() {
    const TEXT: &str = "Fix \"it\" & 'that' %PATH% $x\nthen stop\\";
    let w = World::new();
    let _stop = StopOnDrop(w.state.clone());
    std::fs::write(format!("{}.transcript-prompts", w.claude.display()), b"").unwrap();
    let r = Repo::new(&[("a.txt", b"a\n")]);
    let cwd = r.path.to_string_lossy().into_owned();
    let new = |agent: &str, text: Option<&str>, model: Option<&str>| ClientMsg::SpawnAgent { agent: agent.into(), cwd: Some(cwd.clone()), cols: 400, rows: 30, profile: None, text: text.map(Into::into), model: model.map(Into::into) };
    let (child, mut c) = w.start().await;
    c.send(&ClientMsg::WatchLinks).await;

    c.send(&ClientMsg::List).await;
    let ServerMsg::Sessions { sessions: before } = c.expect(|m| matches!(m, ServerMsg::Sessions { .. })).await else { unreachable!() };
    for (text, model) in [(Some("--yolo"), None), (Some(" -c x=1"), None), (Some(" \n"), None), (Some("a\0b"), None), (Some("Fix it"), Some("--yolo")), (None, Some("a b")), (None, Some("")), (None, Some("x\"y"))] {
        for agent in ["claude", "codex"] {
            c.send(&new(agent, text, model)).await;
            let m = c.expect(|m| matches!(m, ServerMsg::Spawned { .. } | ServerMsg::Error { .. })).await;
            assert!(matches!(m, ServerMsg::Error { .. }), "{agent} {text:?} {model:?}: {m:?}");
        }
    }
    c.send(&ClientMsg::List).await;
    let ServerMsg::Sessions { sessions: after } = c.expect(|m| matches!(m, ServerMsg::Sessions { .. })).await else { unreachable!() };
    assert_eq!(after.len(), before.len(), "nothing started");

    let mut keys = Vec::new();
    for (agent, flag, program) in [("claude", "--model", Program::Claude), ("codex", "-m", Program::Shell)] {
        // What the fake prints: Claude's begins with its own path.
        let end = |args: &[&str]| format!("{}]", format!("{args:?}").trim_start_matches('[').trim_end_matches(']'));
        for (text, model, args) in [(None, Some("model-a.1_x"), vec![flag, "model-a.1_x"]), (Some("stop"), None, vec!["stop "]), (Some(TEXT), Some("model-b"), vec![flag, "model-b", TEXT])] {
            c.send(&new(agent, text, model)).await;
            let ServerMsg::Spawned { session: s } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. } | ServerMsg::Error { .. })).await else { panic!("{agent}: not started") };
            assert_eq!((s.program, s.cwd.as_deref()), (program, Some(cwd.as_str())));
            c.attach(s.session_id).await;
            c.output_until(s.session_id, &format!("fake-{agent} ready")).await;
            let out = c.output(s.session_id);
            let argv = out.lines().find_map(|l| l.split_once(&format!("fake-{agent} argv: ["))).unwrap_or_else(|| panic!("{out}")).1.trim_end().to_owned();
            let argv = if agent == "claude" { argv.split_once(", ").map(|a| a.1.to_owned()).unwrap_or_default() } else { argv };
            assert_eq!(argv, end(&args), "{agent}");
            if text == Some(TEXT) {
                let conv = loop {
                    if let ServerMsg::Link { session_id, link } = c.expect_kept(|m| matches!(m, ServerMsg::Link { .. })).await
                        && session_id == s.session_id
                        && link.state == kaava_ipc::LinkState::Linked
                    {
                        break link.conversation_id.unwrap();
                    }
                };
                keys.push((agent, s.key.unwrap(), conv));
            } else {
                c.send(&ClientMsg::Kill { session_id: s.session_id }).await;
            }
        }
    }
    let tabs = keys.iter().enumerate().map(|(i, (_, key, _))| TabRecord { position: i as u32, session_key: key.clone(), project: None }).collect();
    c.send(&ClientMsg::SaveLayout { client: "desktop".into(), tabs, layout: serde_json::json!({}) }).await;
    c.send(&ClientMsg::List).await;
    c.expect(|m| matches!(m, ServerMsg::Sessions { .. })).await;
    c.close().await;
    w.stop(child).await;

    let (child, mut c) = w.start().await;
    c.send(&ClientMsg::List).await;
    let ServerMsg::Sessions { sessions } = c.expect(|m| matches!(m, ServerMsg::Sessions { .. })).await else { unreachable!() };
    for (agent, key, conv) in keys {
        let back = sessions.iter().find(|s| s.key.as_deref() == Some(key.as_str())).unwrap_or_else(|| panic!("{agent}'s tab restored: {sessions:?}"));
        c.send(&ClientMsg::ResumeAgent { session_id: back.session_id, mode: kaava_ipc::ResumeMode::Resume, folder: None, profile: None, conversation: None }).await;
        let m = c.expect(|m| matches!(m, ServerMsg::Resumed { .. } | ServerMsg::ResumeRefused { .. } | ServerMsg::Error { .. })).await;
        let ServerMsg::Resumed { session: s, .. } = m else { panic!("{agent}: {m:?}") };
        c.attach(s.session_id).await;
        c.output_until(s.session_id, &format!("fake-{agent} ready")).await;
        let word = if agent == "claude" { "--resume" } else { "resume" };
        assert!(c.output(s.session_id).contains(&format!("\"{word}\", \"{conv}\"]")), "{agent}: {}", c.output(s.session_id));
        assert!(!c.output(s.session_id).contains("model-b"));
    }
    w.stop(child).await;
}
