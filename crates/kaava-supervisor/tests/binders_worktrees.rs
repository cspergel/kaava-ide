//! The binders plan's Task 3 (gates W7 and W9): a repository's linked worktrees read from its own
//! files, against `git worktree list --porcelain` as the oracle, on scratch repositories made with
//! the repo-safety harness's guards (`scratch_git`: under `%TEMP%\kaava-repo-safety`, a sandboxed
//! global config). **Kaava's side runs no git:** nothing in this test binary calls `git.rs`, so its
//! spawn counter must stay at 0 (the test's own git, which builds the fixtures, is not Kaava's), and
//! `.git` is byte-identical across every read (S1).
mod scratch_git;

use std::{
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use kaava_supervisor::{
    agents::{NoHome, claude::worktree::Homes},
    binders::{
        membership::Index,
        record::Via,
        worktrees::{self, Folder, List, Reads, Timing, Worktree},
    },
    git::{self, Call},
    radar::path_key::PathKey,
    repo::{GitFiles, watch},
    session::Backlog,
};
use scratch_git::{Repo, changes, snapshot};

fn k(p: &Path) -> String {
    PathKey::new(&p.to_string_lossy(), None).unwrap().folded
}

/// One worktree as `git worktree list --porcelain` tells it.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Seen {
    path: String,
    head: Option<String>,
    branch: Option<String>,
    detached: bool,
    locked: bool,
    missing: bool,
}

/// The oracle: every linked worktree (the main checkout, listed first, left out), sorted by path.
fn oracle(r: &Repo) -> Vec<Seen> {
    let out = r.git(&["worktree", "list", "--porcelain"]);
    let mut all: Vec<Seen> = out
        .replace("\r\n", "\n")
        .split("\n\n")
        .filter(|b| !b.trim().is_empty())
        .skip(1)
        .map(|b| {
            let mut s = Seen { path: String::new(), head: None, branch: None, detached: false, locked: false, missing: false };
            for l in b.lines() {
                let (key, val) = l.split_once(' ').unwrap_or((l, ""));
                match key {
                    "worktree" => s.path = k(Path::new(val)),
                    "HEAD" => s.head = Some(val.to_owned()),
                    "branch" => s.branch = val.strip_prefix("refs/heads/").map(str::to_owned),
                    "detached" => s.detached = true,
                    "locked" => s.locked = true,
                    "prunable" => s.missing = true,
                    _ => {}
                }
            }
            s
        })
        .collect();
    all.sort();
    all
}

/// The reader's list, as the oracle tells it.
fn seen(l: &List) -> Vec<Seen> {
    let mut all: Vec<Seen> = l.worktrees.iter().map(|w| Seen { path: k(&w.path), head: w.head.clone(), branch: w.branch.clone(), detached: w.detached, locked: w.locked, missing: w.missing }).collect();
    all.sort();
    all
}

fn no_git_spawned() {
    assert_eq!(git::spawns(), 0, "Kaava's side ran git");
}

/// None, then four linked worktrees (one locked, one detached, one deleted by hand, one Claude
/// Code's) and one more that is fine: the reader equals the oracle each time, with its refs loose
/// and packed, and `.git` is left exactly as it was.
#[test]
fn the_reader_equals_git_worktree_list() {
    let r = Repo::new(&[("a.txt", b"one\n")]);
    let common = r.git_dir();
    assert_eq!(worktrees::list(&common, &Homes), List::default(), "no worktrees folder: none");
    assert!(oracle(&r).is_empty());

    let plain = r.worktree("plain");
    let locked = r.worktree("held");
    r.git(&["worktree", "lock", "--reason", "on a stick", &locked.to_string_lossy()]);
    let detached = plain.parent().unwrap().join("detached");
    r.git(&["worktree", "add", "-q", "--detach", &detached.to_string_lossy()]);
    let gone = r.worktree("gone");
    let claude = r.path.join(".claude").join("worktrees").join("kaava-s01");
    r.git(&["worktree", "add", "-q", "-b", "worktree-kaava-s01", &claude.to_string_lossy()]);
    // A commit on one branch, so the heads differ.
    std::fs::write(plain.join("b.txt"), "two\n").unwrap();
    r.git_in(&plain, &["add", "-A"]);
    r.git_in(&plain, &["commit", "-q", "-m", "second"]);
    // Deleted by hand (files only: no junction is ever made in one).
    std::fs::remove_dir_all(&gone).unwrap();

    for packed in [false, true] {
        if packed {
            r.git(&["pack-refs", "--all"]);
            assert!(!common.join("refs").join("heads").join("plain").exists(), "the refs are packed");
        }
        let want = oracle(&r);
        assert_eq!(want.len(), 5);
        let before = snapshot(&common);
        let got = worktrees::list(&common, &Homes);
        assert_eq!(seen(&got), want, "packed refs: {packed}");
        assert_eq!((got.more, got.unreadable), (0, 0));
        assert_eq!(changes(&before, &snapshot(&common)), Vec::<String>::new(), "S1: .git byte-identical");
    }
    let got = worktrees::list(&common, &Homes);
    let by = |p: &Path| got.worktrees.iter().find(|w| k(&w.path) == k(p)).unwrap();
    assert_eq!(by(&claude).by_agent, Some("claude-code"));
    assert!([&plain, &locked, &detached, &gone].iter().all(|p| by(p).by_agent.is_none()));
    assert!(by(&gone).missing && !by(&plain).missing);
    assert!(by(&detached).detached && by(&detached).branch.is_none());
    assert!(!by(&plain).detached && by(&plain).branch.as_deref() == Some("plain"));
    assert_eq!(by(&plain).head, Some(r.head_of(&plain)));
    no_git_spawned();
}

/// Each worktree's folder, as the reader of a folder tells it (PB3's rule 3), and membership with
/// it: a tab in a linked worktree outside its repository is its repository's binder.
#[test]
fn a_folder_names_its_repository_from_its_git_file() {
    let r = Repo::new(&[("a.txt", b"one\n"), ("src/b.txt", b"two\n")]);
    let wt = r.worktree("fix");
    match worktrees::read_folder(&wt.join("src")) {
        Folder::Linked { top, common, main, branch, .. } => {
            assert_eq!((k(&top), k(&common), main.map(|m| k(&m)), branch.as_deref()), (k(&wt), k(&r.git_dir()), Some(k(&r.path)), Some("fix")));
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(worktrees::read_folder(&r.path.join("src")), Folder::Main { top: r.path.clone(), common: r.path.join(".git") });
    let outside = tempfile::tempdir().unwrap();
    assert_eq!(worktrees::read_folder(outside.path()), Folder::Outside);
    // Membership from what the files say.
    let linked = worktrees::read_folder(&wt).linked().unwrap();
    let root = r.path.to_string_lossy().into_owned();
    let ix = Index::new([("shop", [root.as_str()])]).with_linked([linked]);
    let m = ix.resolve(&wt.join("src").to_string_lossy(), None, &NoHome);
    assert_eq!((m.binder.as_deref(), m.via), (Some("shop"), Via::Worktree));
    assert_eq!(m.worktree.and_then(|w| w.branch).as_deref(), Some("fix"));
    no_git_spawned();
}

/// A scratch common git folder written by hand, for what git would not make: `entries` (id,
/// `gitdir`'s text, `HEAD`'s text, whether its worktree's `.git` file names it back).
fn hand_made(entries: &[(&str, Option<&str>, Option<&str>, bool)]) -> tempfile::TempDir {
    let d = tempfile::Builder::new().prefix("binders-").tempdir_in(scratch_git::root()).unwrap();
    let common = d.path().join("repo").join(".git");
    for (id, gitdir, head, back) in entries {
        let e = common.join("worktrees").join(id);
        std::fs::create_dir_all(&e).unwrap();
        let wt = d.path().join("wt").join(id);
        std::fs::create_dir_all(&wt).unwrap();
        let text = gitdir.map(str::to_owned).unwrap_or_else(|| format!("{}\n", wt.join(".git").display()));
        std::fs::write(e.join("gitdir"), text).unwrap();
        if let Some(h) = head {
            std::fs::write(e.join("HEAD"), h).unwrap();
        }
        let named = if *back { e.clone() } else { common.join("worktrees").join("someone-else") };
        std::fs::write(wt.join(".git"), format!("gitdir: {}\n", named.display())).unwrap();
    }
    d
}

const OID: &str = "9e6ccc40afb8c4db6689d563e9679e47f21c10cf\n";

#[test]
fn a_damaged_entry_is_skipped_and_counted() {
    let long = "x".repeat(5000);
    let d = hand_made(&[
        ("ok", None, Some(OID), true),
        ("empty-gitdir", Some(""), Some(OID), true),
        ("long-gitdir", Some(&long), Some(OID), true),
        ("not-a-git-file", Some(r"C:\somewhere\file.txt"), Some(OID), true),
        ("no-head", None, None, true),
        ("bad-head", None, Some("garbage\n"), true),
        ("dotdot-ref", None, Some("ref: refs/heads/../../x\n"), true),
        ("named-elsewhere", None, Some(OID), false),
    ]);
    let common = d.path().join("repo").join(".git");
    let before = snapshot(&common);
    let l = worktrees::list(&common, &NoHome);
    assert_eq!(l.worktrees.iter().map(|w| w.id.as_str()).collect::<Vec<_>>(), ["ok"]);
    assert_eq!((l.unreadable, l.more), (7, 0));
    assert_eq!(l.worktrees[0], Worktree { id: "ok".into(), path: d.path().join("wt").join("ok"), branch: None, head: Some(OID.trim().into()), detached: true, locked: false, missing: false, by_agent: None });
    assert_eq!(changes(&before, &snapshot(&common)), Vec::<String>::new(), "nothing fixed");
    // M14: a `.git` file pointing nowhere is no repository's: rule 4, and counted.
    let dangling = d.path().join("dangling");
    std::fs::create_dir_all(&dangling).unwrap();
    std::fs::write(dangling.join(".git"), "gitdir: C:\\nowhere\\.git\\worktrees\\x\n").unwrap();
    assert_eq!(worktrees::read_folder(&dangling.join("src")), Folder::Unreadable);
    let m = Index::new([("shop", [r"C:\Work\Shop\api"])]).resolve(&dangling.to_string_lossy(), None, &Homes);
    assert_eq!((m.binder, m.via), (None, Via::Own));
    no_git_spawned();
}

#[test]
fn past_200_worktrees_the_rest_are_counted() {
    let ids: Vec<String> = (0..250).map(|i| format!("w{i:03}")).collect();
    let entries: Vec<(&str, Option<&str>, Option<&str>, bool)> = ids.iter().map(|i| (i.as_str(), None, Some(OID), true)).collect();
    let d = hand_made(&entries);
    let common = d.path().join("repo").join(".git");
    let l = worktrees::list(&common, &NoHome);
    assert_eq!((l.worktrees.len(), l.more, l.unreadable), (200, 50, 0));
    assert_eq!(l.worktrees.last().unwrap().id, "w199", "the first 200 by id");
    // At the cap exactly: nothing more.
    for i in 200..250 {
        std::fs::remove_dir_all(common.join("worktrees").join(format!("w{i:03}"))).unwrap();
    }
    let l = worktrees::list(&common, &NoHome);
    assert_eq!((l.worktrees.len(), l.more), (200, 0));
    no_git_spawned();
}

/// Every file is read with shared access and never opened for writing: with each held open by
/// this test allowing others to read only, the reader still reads them all.
#[test]
fn the_files_are_read_shared_and_never_for_writing() {
    let r = Repo::new(&[("a.txt", b"one\n")]);
    let wt = r.worktree("held");
    r.git(&["worktree", "lock", &wt.to_string_lossy()]);
    let common = r.git_dir();
    let free = worktrees::list(&common, &Homes);
    let entry = common.join("worktrees").join("held");
    const FILE_SHARE_READ: u32 = 1;
    let _held: Vec<std::fs::File> = ["gitdir", "HEAD", "locked", "commondir"]
        .iter()
        .map(|f| entry.join(f))
        .chain([wt.join(".git"), common.join("refs").join("heads").join("held")])
        .map(|p| std::fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display())))
        .collect();
    assert_eq!(worktrees::list(&common, &Homes), free);
    assert!(matches!(worktrees::read_folder(&wt), Folder::Linked { .. }));
    no_git_spawned();
}

/// The repo hub with a stand-in for git that answers from the files (the test must spawn no git
/// through `git.rs`): `Where` from the `.git` files, no ignored folders, no status.
struct FilesGit;

impl watch::Git for FilesGit {
    fn output(&self, repo: &Path, call: &Call, _input: &[u8]) -> Option<Vec<u8>> {
        match call {
            Call::Where => {
                let g = GitFiles::find(repo)?;
                Some(format!("{}\n{}\n{}\n", g.root.display(), g.git_dir.display(), g.common.display()).into_bytes())
            }
            Call::CheckIgnore => Some(Vec::new()),
            _ => None,
        }
    }
}

/// Waits (at most `max`) for `f`.
fn until(what: &str, max: Duration, f: impl Fn() -> bool) {
    let end = Instant::now() + max;
    while !f() {
        assert!(Instant::now() < end, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// W9 with a real watch: two `git worktree add` and a `lock` in a burst are heard by the repo
/// watcher's hook (several notices) and read once; a `lock` alone runs no status; the reads'
/// thread then waits with no deadline.
#[test]
fn a_real_watch_reads_a_burst_once() {
    let r = Repo::new(&[("a.txt", b"one\n")]);
    let hub = watch::RepoHub::with(Arc::new(FilesGit), Arc::new(|_: &Path| false), watch::Timing::default());
    let lists: Arc<Mutex<Vec<(PathBuf, List, Instant)>>> = Arc::default();
    let seen_by = Arc::clone(&lists);
    let reads = Arc::new(Reads::new(Timing { quiet: Duration::from_millis(600), max_wait: Duration::from_secs(3) }, Box::new(move |c: &Path| seen_by.lock().unwrap().push((c.to_path_buf(), worktrees::list(c, &Homes), Instant::now())))));
    let notices = Arc::new(AtomicU64::new(0));
    let (n, rd) = (Arc::clone(&notices), Arc::clone(&reads));
    hub.on_worktrees(Arc::new(move |common: &Path| {
        n.fetch_add(1, Ordering::Relaxed);
        rd.notice(common);
    }));
    let backlog = Arc::new(Backlog::new(1 << 20, 1 << 19));
    hub.watch(&backlog, &r.path.to_string_lossy()).unwrap();
    until("the watch to start", Duration::from_secs(10), || hub.stats().statuses.load(Ordering::Relaxed) >= 1);
    assert!(!reads.started(), "no thread before the first notice");

    let a = r.path.parent().unwrap().join("wa");
    let b = r.path.parent().unwrap().join("wb");
    r.git(&["worktree", "add", "-q", "--detach", &a.to_string_lossy()]);
    r.git(&["worktree", "add", "-q", "--detach", &b.to_string_lossy()]);
    r.git(&["worktree", "lock", &a.to_string_lossy()]);
    let done = Instant::now();
    until("the read", Duration::from_secs(10), || !lists.lock().unwrap().is_empty());
    std::thread::sleep(Duration::from_millis(1500));
    {
        let l = lists.lock().unwrap();
        assert_eq!(l.len(), 1, "one read for the burst ({} notices)", notices.load(Ordering::Relaxed));
        let (common, list, at) = &l[0];
        assert_eq!(k(common), k(&r.git_dir()));
        assert_eq!(list.worktrees.iter().filter(|w| w.locked).count(), 1);
        assert_eq!(list.worktrees.len(), 2);
        println!("W9: read {:?} after the burst's last command, {} notices", at.saturating_duration_since(done), notices.load(Ordering::Relaxed));
    }
    assert!(notices.load(Ordering::Relaxed) >= 2, "the burst came as several notices: coalescing was tested");

    // A lock alone changes only `worktrees\`: heard and read, and no status.
    let statuses = hub.stats().statuses.load(Ordering::Relaxed);
    r.git(&["worktree", "lock", &b.to_string_lossy()]);
    until("the second read", Duration::from_secs(10), || lists.lock().unwrap().len() == 2);
    assert_eq!(lists.lock().unwrap()[1].1.worktrees.iter().filter(|w| w.locked).count(), 2);
    std::thread::sleep(Duration::from_millis(800));
    assert_eq!(hub.stats().statuses.load(Ordering::Relaxed), statuses, "a worktrees-only change runs no status");

    // Idle: no timer.
    let timed = reads.stats().timed_waits.load(Ordering::Relaxed);
    let untimed = reads.stats().untimed_waits.load(Ordering::Relaxed);
    std::thread::sleep(Duration::from_millis(1000));
    assert_eq!(reads.stats().timed_waits.load(Ordering::Relaxed), timed, "a wait with a deadline while idle");
    assert!(untimed >= 1 && reads.stats().untimed_waits.load(Ordering::Relaxed) == untimed, "waits with no deadline, and stays asleep");
    assert_eq!(reads.stats().reads.load(Ordering::Relaxed), 2);
    hub.forget(&backlog);
    no_git_spawned();
}
