//! A repository's linked worktrees, read from its own files (the binders plan, PB5 and §2.3). **No
//! git is run and nothing is written:** every file is opened for reading only, with Rust's default
//! sharing (read, write and delete all allowed, so a git working at the same time is never in the
//! way), and is read at most [`FILE_MAX`] bytes. Only the files git's repository layout documents
//! are read (`gitrepository-layout`, "worktrees"; no lock is taken):
//!
//! - **a repository's list** ([`list`]): `<common>\worktrees\<id>\` has `gitdir` (one line, the path
//!   of the worktree's `.git` file), `HEAD` (`ref: refs/heads/<branch>`, or an object id when
//!   detached) and `locked` (there when locked). The worktree's own `.git` file says
//!   `gitdir: <common>\worktrees\<id>`, and is checked against it. **Missing:** that `.git` file is
//!   gone (git calls the worktree prunable). Missing ones are listed, never pruned (N14);
//! - **a folder** ([`read_folder`]): a folder whose `.git` is a file is (in) a linked worktree; its
//!   common git folder is the `commondir` of the folder that file names. That is how membership's
//!   rule 3 finds a worktree's repository.
//!
//! **Bounds:** at most [`MAX_WORKTREES`] listed, the rest counted (`more`); an entry that cannot be
//! read, or does not hold together, is skipped and counted (`unreadable`), never guessed or fixed.
//!
//! **When** ([`Coalesce`], [`Reads`]): the repo watcher hears `worktrees\` change in a common git
//! folder (`RepoHub::on_worktrees`), and one read is armed [`Timing::quiet`] later, re-armed by each
//! notice up to [`Timing::max_wait`] after the first. Its thread waits with no deadline while
//! nothing is due, and is started by the first notice only.

use std::{
    collections::HashMap,
    io::Read,
    path::{Component, Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

pub use super::record::MAX_WORKTREES;
use crate::{agents::WorktreeHome, binders::membership, radar::path_key};

/// The most bytes read of any one of git's small files.
pub const FILE_MAX: u64 = 4096;

/// A linked worktree, as its repository's files tell it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Worktree {
    /// Its folder in `<common>\worktrees\`.
    pub id: String,
    /// The worktree's folder (where its `.git` file is), as `gitdir` spells it, `\`-separated.
    pub path: PathBuf,
    /// The branch checked out (none when detached).
    pub branch: Option<String>,
    /// The commit checked out, a full object id: `HEAD`'s, or its branch's (a loose ref, then
    /// `packed-refs`). `None` for a branch with no commit yet.
    pub head: Option<String>,
    pub detached: bool,
    pub locked: bool,
    /// Its `.git` file is gone.
    pub missing: bool,
    /// The agent that made it, by where it is (`.claude\worktrees\`: Claude Code's).
    pub by_agent: Option<&'static str>,
}

/// A repository's linked worktrees (the main checkout is not one of them).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct List {
    /// By id.
    pub worktrees: Vec<Worktree>,
    /// Past [`MAX_WORKTREES`]: counted, not read.
    pub more: u32,
    /// Entries skipped: a file missing, too long or not what git writes, or a `.git` file that
    /// names another entry.
    pub unreadable: u32,
}

/// What a folder's own files say of its repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Folder {
    /// In no repository (no `.git` at or above it).
    Outside,
    /// In a main checkout whose folder is `top` (its `.git` a folder: the common one).
    Main { top: PathBuf, common: PathBuf },
    /// In a linked worktree.
    Linked {
        top: PathBuf,
        /// Its own git folder (`<common>\worktrees\<id>`).
        git_dir: PathBuf,
        common: PathBuf,
        /// The main checkout's folder: the common folder's parent when that is a `.git` folder
        /// (`None` for a bare repository's worktree).
        main: Option<PathBuf>,
        branch: Option<String>,
    },
    /// The nearest `.git` cannot be read, or names a git folder that is not there.
    Unreadable,
}

impl Folder {
    /// The linked worktree, as membership takes it (rule 3).
    pub fn linked(&self) -> Option<membership::Linked> {
        let Self::Linked { top, main, branch, .. } = self else { return None };
        Some(membership::Linked { top: top.to_string_lossy().into_owned(), main: main.as_ref().map(|m| m.to_string_lossy().into_owned()), branch: branch.clone() })
    }
}

/// `path`'s text, at most [`FILE_MAX`] bytes (`None` past it, or when it cannot be read or is not
/// UTF-8). Opened for reading only.
fn small(path: &Path) -> Option<String> {
    let f = std::fs::File::open(path).ok()?;
    let mut buf = Vec::new();
    f.take(FILE_MAX + 1).read_to_end(&mut buf).ok()?;
    if buf.len() as u64 > FILE_MAX {
        return None;
    }
    String::from_utf8(buf).ok()
}

/// `p` `\`-separated, its `.` and `..` resolved by the names alone, relative ones against `base`.
fn resolved(base: &Path, p: &str) -> PathBuf {
    let p = PathBuf::from(p.trim().replace('/', "\\"));
    let full = if p.is_absolute() { p } else { base.join(p) };
    let mut out = PathBuf::new();
    for c in full.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            c => out.push(c),
        }
    }
    out
}

/// Whether two paths name one folder, as CR4's keys compare them.
fn same(a: &Path, b: &Path) -> bool {
    let k = |p: &Path| path_key::PathKey::new(&p.to_string_lossy(), None).map(|k| k.folded.trim_end_matches('\\').to_owned());
    matches!((k(a), k(b)), (Some(x), Some(y)) if x == y)
}

/// A full object id (40 or 64 hex digits), lower case.
fn oid(s: &str) -> Option<String> {
    let s = s.trim();
    ((s.len() == 40 || s.len() == 64) && s.bytes().all(|b| b.is_ascii_hexdigit())).then(|| s.to_ascii_lowercase())
}

/// What a `HEAD` says: a ref it names, or a commit (detached).
enum Head {
    Ref(String),
    Detached(String),
}

fn parse_head(text: &str) -> Option<Head> {
    match text.trim().strip_prefix("ref:") {
        Some(r) => {
            let r = r.trim();
            (!r.is_empty() && !r.split('/').any(|p| p.is_empty() || p == "..")).then(|| Head::Ref(r.to_owned()))
        }
        None => oid(text).map(Head::Detached),
    }
}

/// The refs of one repository, `packed-refs` read once and only if a loose ref is not there.
struct Refs<'a> {
    common: &'a Path,
    packed: Option<HashMap<String, String>>,
}

impl Refs<'_> {
    fn get(&mut self, name: &str) -> Option<String> {
        if let Some(o) = small(&self.common.join(name.replace('/', "\\"))).as_deref().and_then(oid) {
            return Some(o);
        }
        let common = self.common;
        let packed = self.packed.get_or_insert_with(|| {
            let text = std::fs::read_to_string(common.join("packed-refs")).unwrap_or_default();
            text.lines().filter(|l| !l.starts_with('#') && !l.starts_with('^')).filter_map(|l| l.split_once(' ')).filter_map(|(o, r)| Some((r.trim().to_owned(), oid(o)?))).collect()
        });
        packed.get(name).cloned()
    }
}

/// The linked worktrees of the repository whose common git folder is `common` (see the module
/// docs). `home`: the agents' worktree rule, for [`Worktree::by_agent`].
pub fn list(common: &Path, home: &dyn WorktreeHome) -> List {
    let mut out = List::default();
    let Ok(entries) = std::fs::read_dir(common.join("worktrees")) else { return out };
    let mut ids: Vec<(String, PathBuf)> = entries.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).filter_map(|e| Some((e.file_name().into_string().ok()?, e.path()))).collect();
    ids.sort();
    let mut refs = Refs { common, packed: None };
    for (n, (id, dir)) in ids.iter().enumerate() {
        if out.worktrees.len() >= MAX_WORKTREES {
            out.more = (ids.len() - n) as u32;
            break;
        }
        match entry(id, dir, &mut refs, home) {
            Some(w) => out.worktrees.push(w),
            None => out.unreadable += 1,
        }
    }
    out
}

/// One entry of `<common>\worktrees\`, or `None` if it does not hold together.
fn entry(id: &str, dir: &Path, refs: &mut Refs, home: &dyn WorktreeHome) -> Option<Worktree> {
    let dot_git = resolved(dir, small(&dir.join("gitdir"))?.lines().next()?);
    if !dot_git.file_name().is_some_and(|n| n.eq_ignore_ascii_case(".git")) {
        return None;
    }
    let path = dot_git.parent()?.to_path_buf();
    let (branch, head, detached) = match parse_head(&small(&dir.join("HEAD"))?)? {
        Head::Ref(r) => (r.strip_prefix("refs/heads/").map(str::to_owned), refs.get(&r), false),
        Head::Detached(o) => (None, Some(o), true),
    };
    let missing = match dot_git.symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => true,
        Err(_) => return None,
        Ok(m) if !m.is_file() => return None,
        // Checked both ways: the worktree's `.git` file names this entry.
        Ok(_) => {
            let back = small(&dot_git)?;
            let to = back.lines().find_map(|l| l.strip_prefix("gitdir:"))?;
            if !same(&resolved(&path, to), dir) {
                return None;
            }
            false
        }
    };
    let locked = dir.join("locked").symlink_metadata().is_ok();
    let by_agent = home.worktree_home(&path).map(|_| home.agent());
    Some(Worktree { id: id.to_owned(), path, branch, head, detached, locked, missing, by_agent })
}

/// What `folder`'s own files say of its repository (see the module docs): the nearest `.git` at or
/// above it.
pub fn read_folder(folder: &Path) -> Folder {
    for top in folder.ancestors() {
        let dot = top.join(".git");
        let Ok(meta) = dot.symlink_metadata() else { continue };
        if meta.is_dir() {
            return Folder::Main { top: top.to_path_buf(), common: dot };
        }
        let Some(text) = small(&dot) else { return Folder::Unreadable };
        let Some(to) = text.lines().find_map(|l| l.strip_prefix("gitdir:")) else { return Folder::Unreadable };
        let git_dir = resolved(top, to);
        if !git_dir.is_dir() {
            return Folder::Unreadable;
        }
        let common = match git_dir.join("commondir").symlink_metadata() {
            Ok(_) => match small(&git_dir.join("commondir")) {
                Some(c) => resolved(&git_dir, c.lines().next().unwrap_or("")),
                None => return Folder::Unreadable,
            },
            // No `commondir`: the git folder is its own common one (a submodule's checkout,
            // `--separate-git-dir`): a main checkout, not a linked worktree.
            Err(_) => return Folder::Main { top: top.to_path_buf(), common: git_dir },
        };
        let main = common.file_name().is_some_and(|n| n.eq_ignore_ascii_case(".git")).then(|| common.parent().map(Path::to_path_buf)).flatten();
        let branch = small(&git_dir.join("HEAD")).as_deref().and_then(parse_head).and_then(|h| match h {
            Head::Ref(r) => r.strip_prefix("refs/heads/").map(str::to_owned),
            Head::Detached(_) => None,
        });
        return Folder::Linked { top: top.to_path_buf(), git_dir, common, main, branch };
    }
    Folder::Outside
}

/// What a tab's worktree marker says when its worktree's `HEAD` is detached.
pub const DETACHED: &str = "(detached)";

/// The worktree marker (`SessionInfo.worktree`, "own copy · <branch>") of a tab that starts in
/// `folder` (the binders plan, Task 9): its linked worktree's name (its folder's) and branch, from
/// the repository's files; before that worktree's `.git` file exists, Claude Code's own folder rule
/// (`<repo>\.claude\worktrees\<name>`, on `worktree-<name>`). `None` outside a linked worktree.
pub fn marker(folder: &Path) -> Option<kaava_ipc::Worktree> {
    if let Folder::Linked { top, branch, .. } = read_folder(folder) {
        let name = top.file_name()?.to_string_lossy().into_owned();
        return Some(kaava_ipc::Worktree { name, branch: branch.unwrap_or_else(|| DETACHED.to_owned()) });
    }
    crate::agents::claude::worktree::worktree_home(folder).map(|h| crate::agents::claude::worktree::info(&h.name))
}

/// The coalescing clock (§2.3); tests shorten it.
#[derive(Debug, Clone, Copy)]
pub struct Timing {
    /// After the last change notice.
    pub quiet: Duration,
    /// After the first notice of a burst at most, however long it goes on.
    pub max_wait: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self { quiet: Duration::from_millis(300), max_wait: Duration::from_secs(1) }
    }
}

/// Which repositories' reads are due (pure: the caller's thread waits for [`Coalesce::deadline`]).
#[derive(Debug, Default)]
pub struct Coalesce {
    timing: Timing,
    /// By common git folder (folded): the burst's first and last notice, and the folder as heard.
    armed: HashMap<String, (Instant, Instant, PathBuf)>,
}

impl Coalesce {
    pub fn new(timing: Timing) -> Self {
        Self { timing, armed: HashMap::new() }
    }

    /// A change notice for the repository whose common git folder is `common`, at `now`.
    pub fn notice(&mut self, common: &Path, now: Instant) {
        let key = crate::repo::fold(common);
        let e = self.armed.entry(key).or_insert((now, now, common.to_path_buf()));
        e.1 = now;
    }

    /// When the next read is due; `None` while nothing is armed (the thread then waits with no
    /// deadline).
    pub fn deadline(&self) -> Option<Instant> {
        self.armed.values().map(|&(first, last, _)| self.due_at(first, last)).min()
    }

    fn due_at(&self, first: Instant, last: Instant) -> Instant {
        (last + self.timing.quiet).min(first + self.timing.max_wait)
    }

    /// The repositories due at `now`, each once, disarmed.
    pub fn take_due(&mut self, now: Instant) -> Vec<PathBuf> {
        let due: Vec<String> = self.armed.iter().filter(|(_, (f, l, _))| self.due_at(*f, *l) <= now).map(|(k, _)| k.clone()).collect();
        due.into_iter().filter_map(|k| self.armed.remove(&k)).map(|(_, _, p)| p).collect()
    }
}

/// What the reads' thread did (tests, and the binders' counters: W2).
#[derive(Debug, Default)]
pub struct Stats {
    /// Reads run (one per repository per burst).
    pub reads: AtomicU64,
    /// Waits with a deadline (something was armed) and without one (nothing was).
    pub timed_waits: AtomicU64,
    pub untimed_waits: AtomicU64,
}

struct Shared {
    state: Mutex<(Coalesce, bool)>,
    cv: Condvar,
    stats: Stats,
}

/// A repository's worktrees changed and were read again: its common git folder.
pub type OnRead = Box<dyn Fn(&Path) + Send + Sync>;

/// The coalesced reads on one thread of their own, started by the first notice (see the module
/// docs). Dropping it stops the thread.
pub struct Reads {
    shared: Arc<Shared>,
    read: Arc<OnRead>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl Reads {
    /// `read`: run once per burst for the repository, on the reads' thread.
    pub fn new(timing: Timing, read: OnRead) -> Self {
        let shared = Arc::new(Shared { state: Mutex::new((Coalesce::new(timing), false)), cv: Condvar::new(), stats: Stats::default() });
        Self { shared, read: Arc::new(read), thread: Mutex::new(None) }
    }

    pub fn stats(&self) -> &Stats {
        &self.shared.stats
    }

    /// Whether the thread runs (it starts at the first notice).
    pub fn started(&self) -> bool {
        self.thread.lock().unwrap_or_else(|e| e.into_inner()).is_some()
    }

    /// A change notice (the repo watcher's `on_worktrees` hook).
    pub fn notice(&self, common: &Path) {
        self.shared.state.lock().unwrap_or_else(|e| e.into_inner()).0.notice(common, Instant::now());
        let mut t = self.thread.lock().unwrap_or_else(|e| e.into_inner());
        if t.is_none() {
            let (shared, read) = (Arc::clone(&self.shared), Arc::clone(&self.read));
            *t = std::thread::Builder::new().name("binders-worktrees".into()).spawn(move || run(&shared, &read)).ok();
        }
        self.shared.cv.notify_all();
    }
}

fn run(shared: &Shared, read: &OnRead) {
    let mut s = shared.state.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        if s.1 {
            return;
        }
        let now = Instant::now();
        let due = s.0.take_due(now);
        if !due.is_empty() {
            drop(s);
            for c in &due {
                shared.stats.reads.fetch_add(1, Ordering::Relaxed);
                read(c);
            }
            s = shared.state.lock().unwrap_or_else(|e| e.into_inner());
            continue;
        }
        s = match s.0.deadline() {
            Some(at) => {
                shared.stats.timed_waits.fetch_add(1, Ordering::Relaxed);
                shared.cv.wait_timeout(s, at.saturating_duration_since(now)).unwrap_or_else(|e| e.into_inner()).0
            }
            None => {
                shared.stats.untimed_waits.fetch_add(1, Ordering::Relaxed);
                shared.cv.wait(s).unwrap_or_else(|e| e.into_inner())
            }
        };
    }
}

impl Drop for Reads {
    fn drop(&mut self) {
        self.shared.state.lock().unwrap_or_else(|e| e.into_inner()).1 = true;
        self.shared.cv.notify_all();
        if let Some(t) = self.thread.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: Timing = Timing { quiet: Duration::from_millis(300), max_wait: Duration::from_secs(1) };

    /// One read per burst: 300 ms after the last notice, at most 1 s after the first; nothing armed,
    /// no deadline (no timer while idle).
    #[test]
    fn a_burst_is_read_once_after_its_quiet_or_its_most() {
        let (a, b) = (Path::new(r"C:\Repo\.git"), Path::new(r"C:\Other\.git"));
        let t0 = Instant::now();
        let ms = |n: u64| t0 + Duration::from_millis(n);
        let mut c = Coalesce::new(T);
        assert_eq!(c.deadline(), None, "idle: no deadline");
        c.notice(a, ms(0));
        c.notice(Path::new(r"c:/repo/.GIT"), ms(200));
        assert_eq!(c.deadline(), Some(ms(500)), "one repository, however spelled; re-armed");
        assert!(c.take_due(ms(499)).is_empty(), "not before its quiet");
        assert_eq!(c.take_due(ms(500)), [a.to_path_buf()]);
        assert_eq!((c.deadline(), c.take_due(ms(5000))), (None, vec![]), "disarmed once read");
        // A notice every 200 ms: read at the first's 1 s, not never.
        for n in (1000..=2000).step_by(200) {
            c.notice(b, ms(n));
        }
        assert_eq!(c.deadline(), Some(ms(2000)));
        assert_eq!(c.take_due(ms(2000)), [b.to_path_buf()]);
    }

    /// The thread starts at the first notice, reads once, then waits with no deadline.
    #[test]
    fn the_reads_thread_sleeps_with_no_deadline_when_idle() {
        let seen: Arc<Mutex<Vec<PathBuf>>> = Arc::default();
        let s = Arc::clone(&seen);
        let r = Reads::new(Timing { quiet: Duration::from_millis(50), max_wait: Duration::from_millis(200) }, Box::new(move |c: &Path| s.lock().unwrap().push(c.to_path_buf())));
        assert!(!r.started());
        r.notice(Path::new(r"C:\Repo\.git"));
        r.notice(Path::new(r"C:\Repo\.git"));
        let end = Instant::now() + Duration::from_secs(10);
        while r.stats().untimed_waits.load(Ordering::Relaxed) == 0 || seen.lock().unwrap().is_empty() {
            assert!(Instant::now() < end, "never read and slept");
            std::thread::sleep(Duration::from_millis(10));
        }
        let timed = r.stats().timed_waits.load(Ordering::Relaxed);
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(seen.lock().unwrap().len(), 1, "two notices, one read");
        assert_eq!(r.stats().timed_waits.load(Ordering::Relaxed), timed, "a timed wait while idle");
        assert_eq!(r.stats().reads.load(Ordering::Relaxed), 1);
    }
}
