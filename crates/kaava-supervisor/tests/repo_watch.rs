//! The repo watcher end to end (the Spy and status bar plan, Task 10): a real supervisor, real
//! scratch repositories made with git, and the `repo` messages a client gets. What a status says
//! (branch, ahead/behind, the dirty counts, the operation), a linked worktree's own state, and
//! that watching takes no `index.lock` and leaves `.git` exactly as it was (repo safety N1, N2).
//!
//! The test's own git (to build the repositories) runs with a scratch global config, never the
//! user's; the supervisor's runs as it always does (git.rs).
mod common;

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use common::Client;
use kaava_ipc::{ClientMsg, RepoOp, RepoState, ServerMsg};
use kaava_supervisor::{
    server::{ServerConfig, serve_with},
    session::SessionManager,
};
use tokio::{net::TcpListener, sync::Notify, task::JoinHandle};

const TOKEN: &str = "secret";

struct Server {
    port: u16,
    manager: Arc<SessionManager>,
    task: JoinHandle<anyhow::Result<()>>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.manager.kill_all();
        self.task.abort();
    }
}

async fn start() -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    common::bundled_conpty();
    let manager = Arc::new(SessionManager::new(1 << 20));
    let task = tokio::spawn(serve_with(listener, TOKEN.into(), Arc::clone(&manager), Arc::new(Notify::new()), ServerConfig::default()));
    Server { port, manager, task }
}

/// A scratch place: repositories under it, and the test git's own global config.
struct Scratch {
    dir: tempfile::TempDir,
}

impl Scratch {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("gitconfig"), "[core]\n\tlongpaths = true\n[init]\n\tdefaultBranch = main\n").unwrap();
        Self { dir }
    }

    fn git(&self, repo: &Path, args: &[&str]) -> String {
        let exe = kaava_supervisor::git::git_exe().expect("git is installed");
        let out = Command::new(exe)
            .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false", "-c", "gc.auto=0", "-c", "maintenance.auto=false"])
            .arg("-C")
            .arg(repo)
            .args(args)
            .env("GIT_CONFIG_GLOBAL", self.dir.path().join("gitconfig"))
            .env("GIT_TERMINAL_PROMPT", "0")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(out.status.success() || args[0] == "merge", "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    /// A repository with one commit (`a.txt`, `b.txt`), `.claude/worktrees/` ignored.
    fn repo(&self, name: &str) -> PathBuf {
        let r = self.dir.path().join(name);
        std::fs::create_dir_all(r.join("src")).unwrap();
        self.git(&r, &["init", "-q", "-b", "main"]);
        std::fs::write(r.join(".gitignore"), ".claude/worktrees/\ntarget/\n").unwrap();
        std::fs::write(r.join("a.txt"), "one\n").unwrap();
        std::fs::write(r.join("src").join("b.txt"), "two\n").unwrap();
        self.git(&r, &["add", "-A"]);
        self.git(&r, &["commit", "-q", "-m", "first"]);
        r
    }
}

fn path_str(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// The next `repo` message for `path` whose state passes `pred`.
async fn repo_until(c: &mut Client, path: &Path, pred: impl Fn(&Option<Box<RepoState>>) -> bool) -> Option<Box<RepoState>> {
    let want = path_str(path);
    let ServerMsg::Repo { repo, .. } = c.expect(|m| matches!(m, ServerMsg::Repo { path, repo } if *path == want && pred(repo))).await else { unreachable!() };
    repo
}

async fn client(s: &Server) -> Client {
    Client::connect(s.port, TOKEN).await
}

/// Every fact the status bar shows, from a real repository as it moves: clean, untracked, staged,
/// committed, an upstream ahead, a conflicted merge (fast), and the merge given up.
#[tokio::test(flavor = "multi_thread")]
async fn the_facts_follow_a_real_repository() {
    let sc = Scratch::new();
    let r = sc.repo("app");
    let s = start().await;
    let mut c = client(&s).await;
    c.send(&ClientMsg::WatchRepo { path: path_str(&r) }).await;
    let st = repo_until(&mut c, &r, |s| s.is_some()).await.unwrap();
    assert_eq!(st.branch.as_deref(), Some("main"));
    assert_eq!(st.head.as_deref().map(str::len), Some(7));
    assert_eq!((st.upstream.as_deref(), st.ahead, st.behind, st.op), (None, None, None, None));
    assert_eq!(st.dirty.changed, 0);
    assert!(Path::new(&st.root).ends_with("app"), "{}", st.root);
    let first_head = st.head.clone();

    std::fs::write(r.join("notes.txt"), "x").unwrap();
    let st = repo_until(&mut c, &r, |s| s.as_ref().is_some_and(|s| s.dirty.untracked == 1)).await.unwrap();
    assert_eq!(st.dirty.changed, 1);

    std::fs::write(r.join("a.txt"), "one\nedited\n").unwrap();
    sc.git(&r, &["add", "a.txt"]);
    let st = repo_until(&mut c, &r, |s| s.as_ref().is_some_and(|s| s.dirty.staged == 1)).await.unwrap();
    assert_eq!((st.dirty.changed, st.dirty.modified, st.dirty.untracked), (2, 0, 1));

    sc.git(&r, &["commit", "-q", "-m", "second"]);
    let st = repo_until(&mut c, &r, |s| s.as_ref().is_some_and(|s| s.dirty.staged == 0)).await.unwrap();
    assert_ne!(st.head, first_head, "the commit moved HEAD");

    // An upstream (a local one): one commit ahead of `base`.
    sc.git(&r, &["branch", "base", "HEAD"]);
    std::fs::write(r.join("src").join("b.txt"), "two\nthree\n").unwrap();
    sc.git(&r, &["commit", "-q", "-am", "third"]);
    sc.git(&r, &["branch", "-u", "base"]);
    let st = repo_until(&mut c, &r, |s| s.as_ref().is_some_and(|s| s.ahead == Some(1))).await.unwrap();
    assert_eq!((st.upstream.as_deref(), st.behind), (Some("base"), Some(0)));

    // A conflict: `base` changes the same line.
    sc.git(&r, &["checkout", "-q", "base"]);
    std::fs::write(r.join("src").join("b.txt"), "two\nfour\n").unwrap();
    sc.git(&r, &["commit", "-q", "-am", "on base"]);
    sc.git(&r, &["checkout", "-q", "main"]);
    let at = Instant::now();
    sc.git(&r, &["merge", "-q", "base"]);
    let st = repo_until(&mut c, &r, |s| s.as_ref().is_some_and(|s| s.op == Some(RepoOp::Merge) && s.dirty.conflicted == 1)).await.unwrap();
    let took = at.elapsed();
    assert!(took < Duration::from_secs(2), "the conflict showed after {took:?} (R3: 1 s from MERGE_HEAD)");
    assert_eq!(st.behind, Some(1));
    eprintln!("conflict shown {took:?} after the merge command ended");

    sc.git(&r, &["merge", "--abort"]);
    let st = repo_until(&mut c, &r, |s| s.as_ref().is_some_and(|s| s.op.is_none())).await.unwrap();
    assert_eq!(st.dirty.conflicted, 0);
}

/// A linked worktree (Claude Code's place for one) has its own branch and changes; an edit in it
/// changes nothing of the main checkout's, and a commit there moves only its own HEAD.
#[tokio::test(flavor = "multi_thread")]
async fn a_linked_worktree_has_its_own_state() {
    let sc = Scratch::new();
    let r = sc.repo("app");
    let wt = r.join(".claude").join("worktrees").join("kaava-s01");
    sc.git(&r, &["worktree", "add", "-q", "-b", "worktree-kaava-s01", &path_str(&wt)]);
    let s = start().await;
    let mut c = client(&s).await;
    c.send(&ClientMsg::WatchRepo { path: path_str(&r) }).await;
    c.send(&ClientMsg::WatchRepo { path: path_str(&wt) }).await;
    // Both first states, in whichever order they come.
    let (mut main, mut st) = (None, None);
    let deadline = Instant::now() + common::T;
    while main.is_none() || st.is_none() {
        assert!(Instant::now() < deadline, "timed out waiting for both first states");
        let ServerMsg::Repo { path, repo } = c.expect(|m| matches!(m, ServerMsg::Repo { .. })).await else { unreachable!() };
        if path == path_str(&r) {
            main = repo;
        } else if path == path_str(&wt) {
            st = repo;
        }
    }
    let (main, st) = (main.unwrap(), st.unwrap());
    assert_eq!(st.branch.as_deref(), Some("worktree-kaava-s01"));
    assert_eq!(st.upstream, None, "Claude Code's worktree branches have no upstream");
    assert!(Path::new(&st.root).ends_with("kaava-s01"), "{}", st.root);
    assert_eq!(main.dirty.changed, 0, "the worktree inside is ignored");

    std::fs::write(wt.join("a.txt"), "changed in the worktree\n").unwrap();
    let st = repo_until(&mut c, &wt, |s| s.as_ref().is_some_and(|s| s.dirty.modified == 1)).await.unwrap();
    assert_eq!(st.dirty.changed, 1);
    sc.git(&wt, &["commit", "-q", "-am", "in the worktree"]);
    let after = repo_until(&mut c, &wt, |s| s.as_ref().is_some_and(|s| s.dirty.changed == 0)).await.unwrap();
    assert_ne!(after.head, st.head);
    // Nothing for the main checkout meanwhile but what it was: its status, if run, is the same.
    c.send(&ClientMsg::WatchRepo { path: path_str(&r) }).await;
    let m = repo_until(&mut c, &r, |s| s.is_some()).await.unwrap();
    assert_eq!((m.head.clone(), m.dirty), (main.head.clone(), main.dirty));
}

/// A folder in no repository: `null`. A client that never asks gets no `repo` message, and
/// `welcome` lists the feature.
#[tokio::test(flavor = "multi_thread")]
async fn outside_a_repository_is_null_and_only_watchers_are_told() {
    let sc = Scratch::new();
    let plain = sc.dir.path().join("notes");
    std::fs::create_dir_all(&plain).unwrap();
    let r = sc.repo("app");
    let s = start().await;
    let mut quiet = Client::connect_raw(s.port).await;
    quiet.send(&ClientMsg::Hello { token: TOKEN.into(), role: None }).await;
    let ServerMsg::Welcome { features, .. } = quiet.expect(|m| matches!(m, ServerMsg::Welcome { .. })).await else { unreachable!() };
    assert!(features.iter().any(|f| f == kaava_ipc::FEATURE_REPO), "{features:?}");
    let mut c = client(&s).await;
    c.send(&ClientMsg::WatchRepo { path: path_str(&plain) }).await;
    assert!(repo_until(&mut c, &plain, |_| true).await.is_none());
    c.send(&ClientMsg::WatchRepo { path: path_str(&r) }).await;
    repo_until(&mut c, &r, |s| s.is_some()).await;
    std::fs::write(r.join("x.txt"), "x").unwrap();
    repo_until(&mut c, &r, |s| s.as_ref().is_some_and(|s| s.dirty.untracked == 1)).await;
    // The quiet client: a list answered, and nothing repo-shaped before it.
    quiet.send(&ClientMsg::List).await;
    let mut seen = Vec::new();
    let deadline = Instant::now() + common::T;
    loop {
        assert!(Instant::now() < deadline, "timed out waiting for the list");
        match quiet.next().await {
            common::Frame::Msg(ServerMsg::Sessions { .. }) => break,
            common::Frame::Msg(m) => seen.push(m),
            _ => {}
        }
    }
    assert!(!seen.iter().any(|m| matches!(m, ServerMsg::Repo { .. })), "{seen:?}");
}

/// Each client message of the shared repo fixture reaches its handler as written: no `error`.
#[tokio::test(flavor = "multi_thread")]
async fn the_server_understands_every_repo_message_of_the_fixture() {
    let fixture: serde_json::Value = serde_json::from_str(include_str!("../../kaava-ipc/fixtures/repo_msgs.json")).unwrap();
    let s = start().await;
    let mut c = client(&s).await;
    for e in fixture["client"].as_array().unwrap() {
        c.send_raw(tokio_tungstenite::tungstenite::Message::Text(e["json"].to_string().into())).await;
    }
    // A list answered after them, and nothing but `repo` messages before it (no error).
    c.send(&ClientMsg::List).await;
    let deadline = Instant::now() + common::T;
    loop {
        assert!(Instant::now() < deadline, "timed out waiting for the list");
        match c.next().await {
            common::Frame::Msg(ServerMsg::Sessions { .. }) => break,
            common::Frame::Msg(ServerMsg::Repo { .. }) => {}
            common::Frame::Msg(m) => panic!("unexpected {m:?}"),
            _ => {}
        }
    }
}

/// Every entry of `dir` (files and folders, recursively): size and write time.
fn tree(dir: &Path) -> BTreeMap<PathBuf, (u64, Option<std::time::SystemTime>)> {
    let mut out = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            let m = std::fs::symlink_metadata(e.path()).unwrap();
            out.insert(e.path(), (if m.is_dir() { 0 } else { m.len() }, m.modified().ok()));
            if m.is_dir() {
                stack.push(e.path());
            }
        }
    }
    out
}

/// N1, N2 (repo safety S1 and the B5 premise): while Kaava watches and runs its statuses on files
/// whose stat info is stale (content unchanged: a build's, an editor's), `index.lock` never appears
/// and `.git` (every path, size and write time, and the index's bytes) is exactly as it was.
#[tokio::test(flavor = "multi_thread")]
async fn watching_takes_no_lock_and_leaves_the_git_folder_alone() {
    let sc = Scratch::new();
    let r = sc.repo("app");
    for i in 0..30 {
        std::fs::write(r.join("src").join(format!("f{i}.rs")), format!("// {i}\n")).unwrap();
    }
    sc.git(&r, &["add", "-A"]);
    sc.git(&r, &["commit", "-q", "-m", "files"]);
    let git_dir = r.join(".git");
    let lock = git_dir.join("index.lock");
    let seen = Arc::new(AtomicBool::new(false));
    let stop = Arc::new(AtomicBool::new(false));
    let lock_watch = {
        let (seen, stop, lock) = (Arc::clone(&seen), Arc::clone(&stop), lock.clone());
        std::thread::spawn(move || {
            while !stop.load(Ordering::SeqCst) {
                if lock.exists() {
                    seen.store(true, Ordering::SeqCst);
                }
                std::thread::sleep(Duration::from_millis(1));
            }
        })
    };
    let before = tree(&git_dir);
    let index_bytes = std::fs::read(git_dir.join("index")).unwrap();
    let s = start().await;
    let mut c = client(&s).await;
    c.send(&ClientMsg::WatchRepo { path: path_str(&r) }).await;
    repo_until(&mut c, &r, |s| s.is_some()).await;
    // Stale stat info, content unchanged, in rounds: each a notice, each a status.
    for round in 0..5u64 {
        let later = std::time::SystemTime::now() + Duration::from_secs(10 + round);
        for i in 0..30 {
            std::fs::File::options().write(true).open(r.join("src").join(format!("f{i}.rs"))).unwrap().set_modified(later).unwrap();
        }
        tokio::time::sleep(Duration::from_millis(1200)).await;
    }
    // A real change too, then put back, so the last status has run on it.
    std::fs::write(r.join("src").join("f0.rs"), "// changed\n").unwrap();
    repo_until(&mut c, &r, |s| s.as_ref().is_some_and(|s| s.dirty.modified == 1)).await;
    std::fs::write(r.join("src").join("f0.rs"), "// 0\n").unwrap();
    repo_until(&mut c, &r, |s| s.as_ref().is_some_and(|s| s.dirty.modified == 0)).await;
    drop(c);
    drop(s);
    stop.store(true, Ordering::SeqCst);
    lock_watch.join().unwrap();
    assert!(!seen.load(Ordering::SeqCst), "index.lock appeared while Kaava watched");
    assert_eq!(std::fs::read(git_dir.join("index")).unwrap(), index_bytes, "the index was rewritten");
    let after = tree(&git_dir);
    let changed: Vec<_> = before.iter().filter(|(p, v)| after.get(*p) != Some(v)).map(|(p, _)| p.clone()).chain(after.keys().filter(|p| !before.contains_key(*p)).cloned()).collect();
    assert!(changed.is_empty(), "watching changed .git: {changed:?}");
}
