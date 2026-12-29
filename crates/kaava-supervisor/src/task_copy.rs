//! A task given to another agent in its own copy of the project ([`kaava_ipc::task`]; asked for and
//! approved 2026-12-26): the copy made ([`make`]), what it changed ([`look`]), its changes brought into
//! the project on the user's click ([`bring`]), the copy taken away ([`remove`]).
//!
//! **The copy** is a git worktree on its own branch `kaava/<words>`, at
//! `<Kaava's data>\copies\<project>-<hash of its root>\<words>`: never inside the project, and short, for
//! Windows' path limit. Its record ([`Record`], [`RECORD`]) lies in the copy's own git folder
//! (`<repository>\worktrees\<name>\`), out of the folder the agent works in.
//!
//! **A snapshot** ([`snapshot`]) is a folder's files as they are, as a git tree: what git tracks (deleted
//! files too) and the untracked files it does not ignore. It is made in an index of Kaava's own in a
//! scratch folder, so neither the project's index nor its files are touched; only objects are added to
//! the repository, as `git add` would.
//!
//! **What counts as the copy's changes** is always `base` (the snapshot it was made from, or the one last
//! brought in) against a snapshot of the copy: whether the agent committed, staged or did neither makes
//! no difference. The copy's snapshots start from the index of its base ([`INDEX`]), not from the
//! agent's: a file the project holds though it ignores it is then still known in the copy, and never
//! looks deleted.
//!
//! **Bring** is all or none: the patch is checked whole first; then the project's files it touches are set
//! aside, and put back should git fail half way (a file open elsewhere, a full disk).
//!
//! **A folder is a task's copy** ([`open`]) only if it is `copies\<project>\<words>` itself, no link on
//! the way, its git folder lies outside the copies and holds a record naming it, and that git folder is
//! the recorded project's. An agent held to its folder can rewrite what is in it, `.git` too, but
//! none of that.

use std::{
    collections::{HashMap, HashSet},
    io::{Read as _, Seek as _, Write as _},
    path::{Component, Path, PathBuf},
    sync::{Arc, LazyLock, Mutex, MutexGuard},
    time::{Duration, Instant},
};

use kaava_ipc::{MAX_TASK_DIFF, MAX_TASK_FILES, TaskBrought, TaskChanges, TaskCopy, TaskFile, TaskFileKind};
use serde::{Deserialize, Serialize};
use sha2::Digest as _;

use crate::git::{self, TaskAt, TaskCall, TaskOut};

/// Under Kaava's data folder: the copies, and (in [`SCRATCH`]) what is only passing.
const COPIES: &str = "copies";
const SCRATCH: &str = ".tmp";
/// In a copy's own git folder: its record, and the index of its base.
const RECORD: &str = "kaava-task.json";
/// The record once more: a PC that loses power as one is written still has the other.
const RECORD_AGAIN: &str = "kaava-task.again.json";
const INDEX: &str = "kaava-index";

/// An untracked file of the project over this is left out of the copy.
pub const MAX_UNTRACKED: u64 = 5 << 20;
/// An untracked file of the copy over this can't be brought in: the user is told, not half served.
pub const MAX_MADE: u64 = 100 << 20;
/// At most this many left-out files, and conflicting files, are named.
const NAMED_LEFT_OUT: usize = 20;
const NAMED_CONFLICTS: usize = 50;
/// At most this many ignored files are named.
const NAMED_IGNORED: usize = 3;
/// Folders and files that builds, package managers and editors make again: not worth a word when a copy
/// goes. Lower case.
const MADE_AGAIN: &[&str] = &[
    "node_modules", "target", "dist", "build", "out", "bin", "obj", "debug", "release", "coverage", "tmp", "temp", "vendor", "venv", ".venv", ".tox", ".next", ".nuxt", ".turbo", ".cache", ".parcel-cache", ".gradle", ".vs", ".idea", ".vscode",
    "__pycache__", ".pytest_cache", ".mypy_cache", ".ruff_cache", ".eslintcache", ".coverage", ".ds_store", "thumbs.db", "desktop.ini",
];
const MADE_AGAIN_ENDS: &[&str] = &[".pyc", ".o", ".obj", ".pdb", ".class", ".log", ".tmp", ".tsbuildinfo", ".egg-info"];
/// Beside the copies, `<this><id>.json` while one is made ([`Mark`]).
const MAKING: &str = ".making-";
/// The words of a copy's name.
const MAX_SLUG: usize = 24;
/// How long a folder still held by a program that is ending is waited for.
const HELD: Duration = Duration::from_secs(4);
/// More output than any answer read whole (a list of files) should have.
const WHOLE: usize = 1 << 30;
/// Where Claude Code keeps the worktrees of its own agents: not the task's files, so they don't stop it
/// from being brought in; the copy is still not taken away with one unasked.
const AGENTS_OWN: &str = ".claude/worktrees/";

/// What Kaava knows of a copy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Record {
    v: u32,
    copy: String,
    /// The project's root.
    from: String,
    branch: String,
    /// The commit the branch started at.
    commit: String,
    /// The tree the copy's changes are counted from.
    base: String,
}

// ---- Paths ----

/// `p` without the `\\?\` that `canonicalize` gives a drive path.
fn plain(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    PathBuf::from(s.strip_prefix(r"\\?\").filter(|r| r.as_bytes().get(1) == Some(&b':')).unwrap_or(&s))
}

/// `p` as Windows compares paths: lower case, `\`, no trailing separator.
fn key(p: &Path) -> String {
    plain(p).to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_lowercase()
}

fn within(inner: &Path, outer: &Path) -> bool {
    let (i, o) = (key(inner), key(outer));
    !o.is_empty() && (i == o || i.starts_with(&format!("{o}\\")))
}

fn real(p: &Path) -> Option<PathBuf> {
    std::fs::canonicalize(p).ok().map(|c| plain(&c))
}

/// `p` for a call that must not mind its length.
fn long(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    if s.as_bytes().get(1) == Some(&b':') { PathBuf::from(format!(r"\\?\{}", s.replace('/', "\\"))) } else { p.to_path_buf() }
}

/// Git's path as Windows writes it.
fn win(git_path: &str) -> PathBuf {
    PathBuf::from(git_path.replace('/', "\\"))
}

/// The copies' folder (made), its links resolved.
fn copies_root(data: &Path) -> Result<PathBuf, String> {
    let c = data.join(COPIES);
    std::fs::create_dir_all(&c).map_err(|e| format!("Kaava's folder for copies can't be made: {e}"))?;
    real(&c).ok_or_else(|| "Kaava's folder for copies can't be read".into())
}

/// The folder of project `root`'s copies: `<name>-<hash>`.
fn project_folder(root: &Path) -> String {
    let name: String = root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let name = slug(&name, "project");
    let hash = sha2::Sha256::digest(key(root).as_bytes());
    format!("{name}-{}", hash.iter().take(4).map(|b| format!("{b:02x}")).collect::<String>())
}

/// Whether Windows takes `name` for a device (`nul`, `con.txt`): such a file can't be read as one.
fn device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("").trim_end().to_ascii_lowercase();
    matches!(stem.as_str(), "con" | "prn" | "aux" | "nul") || (stem.len() == 4 && (stem.starts_with("com") || stem.starts_with("lpt")) && stem.as_bytes()[3].is_ascii_digit())
}

/// The first words of `text` as a folder's and a branch's name: `[a-z0-9-]`, whole words where they fit.
fn slug(text: &str, none: &str) -> String {
    let mut s = String::new();
    for w in text.to_lowercase().split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()) {
        if s.is_empty() {
            s = w.chars().take(MAX_SLUG).collect();
        } else if s.len() + 1 + w.len() <= MAX_SLUG {
            s = format!("{s}-{w}");
        } else {
            break;
        }
    }
    if s.is_empty() || device(&s) { none.into() } else { s }
}

/// A passing folder under the copies' own, gone with this.
struct Scratch(PathBuf);

impl Scratch {
    fn new(copies: &Path) -> Result<Self, String> {
        let d = copies.join(SCRATCH).join(uuid::Uuid::new_v4().simple().to_string());
        std::fs::create_dir_all(&d).map_err(|e| format!("Kaava's folder for copies can't be written: {e}"))?;
        Ok(Self(d))
    }

    /// Kept for good, out of [`sweep`]'s reach: it holds files of the user's. Where it is now.
    fn keep(self) -> PathBuf {
        let kept = self.0.parent().and_then(Path::parent).map(|c| c.join(format!("{SCRATCH}-kept-{}", self.0.file_name().unwrap_or_default().to_string_lossy())));
        let at = match kept {
            Some(k) if std::fs::rename(long(&self.0), long(&k)).is_ok() => k,
            _ => self.0.clone(),
        };
        std::mem::forget(self);
        at
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(long(&self.0));
    }
}

/// What an earlier run left in the scratch folder (a stop half way, a file held at the time).
fn sweep(copies: &Path) {
    for e in std::fs::read_dir(copies.join(SCRATCH)).into_iter().flatten().flatten() {
        let old = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|a| a > Duration::from_secs(24 * 3600));
        if old {
            let _ = std::fs::remove_dir_all(long(&e.path()));
        }
    }
}

/// One operation at a time on a project's copies and files (`folder`: [`project_folder`]).
fn turn(folder: &str) -> Arc<Mutex<()>> {
    static TURNS: LazyLock<Mutex<HashMap<String, Arc<Mutex<()>>>>> = LazyLock::new(Mutex::default);
    Arc::clone(TURNS.lock().unwrap_or_else(|e| e.into_inner()).entry(folder.to_lowercase()).or_default())
}

fn hold(m: &Mutex<()>) -> MutexGuard<'_, ()> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// ---- Git ----

fn run(at: TaskAt<'_>, call: TaskCall<'_>, input: Vec<u8>) -> Result<TaskOut, String> {
    git::task_run(at, &call, input, WHOLE)
}

/// `call`'s output; its failure is git's own words.
fn ask(at: TaskAt<'_>, call: TaskCall<'_>, input: Vec<u8>) -> Result<Vec<u8>, String> {
    let r = run(at, call, input)?;
    if r.ok { Ok(r.out) } else { Err(r.why()) }
}

fn line(out: &[u8]) -> String {
    String::from_utf8_lossy(out).trim().to_owned()
}

/// `out`'s NUL-ended fields.
fn fields(out: &[u8]) -> impl Iterator<Item = String> + '_ {
    out.split(|b| *b == 0).filter(|f| !f.is_empty()).map(|f| String::from_utf8_lossy(f).into_owned())
}

fn nul_ended(paths: impl IntoIterator<Item = String>) -> Vec<u8> {
    let mut v = Vec::new();
    for p in paths {
        v.extend_from_slice(p.as_bytes());
        v.push(0);
    }
    v
}

/// Where a folder's repository is.
struct Repo {
    root: PathBuf,
    git_dir: PathBuf,
    common: PathBuf,
    /// The folder's own place under the root (`a/b/`, or empty).
    prefix: String,
}

fn repo_of(dir: &Path) -> Result<Repo, String> {
    let r = run(TaskAt { dir, git_dir: None, index: None }, TaskCall::Where, Vec::new())?;
    if !r.ok {
        return Err(if r.err.contains("not a git repository") || r.err.contains("must be run in a work tree") { format!("{} isn't in a Git repository, so there is nothing to make a copy of", dir.display()) } else { r.why() });
    }
    let text = String::from_utf8_lossy(&r.out).into_owned();
    let mut l = text.lines();
    let (Some(root), Some(git_dir), Some(common)) = (l.next(), l.next(), l.next()) else { return Err("Git didn't say where the repository is".into()) };
    Ok(Repo { root: win(root), git_dir: win(git_dir), common: win(common), prefix: l.next().unwrap_or("").to_owned() })
}

/// What is under way in a repository that a copy can't take along.
fn under_way(git_dir: &Path) -> Option<&'static str> {
    [("MERGE_HEAD", "a merge"), ("CHERRY_PICK_HEAD", "a cherry-pick"), ("REVERT_HEAD", "a revert"), ("rebase-merge", "a rebase"), ("rebase-apply", "a rebase")].into_iter().find(|(f, _)| git_dir.join(f).exists()).map(|(_, w)| w)
}

struct Snapshot {
    tree: String,
    /// The index it was made in: its entries are `tree`'s, with each file's size and times.
    index: PathBuf,
    left_out: Vec<String>,
}

/// The files of `dir` as they are now, as a tree (see the module docs). `from`: the index to start from,
/// for its files' sizes and times (what is unchanged since is not read again); copied with its own time,
/// which git tells a file changed in the same moment by. An untracked file over `most` bytes is left
/// out, or (`strict`) fails it.
fn snapshot(dir: &Path, git_dir: Option<&Path>, from: &Path, base: Option<&str>, scratch: &Scratch, most: u64, strict: bool) -> Result<Snapshot, String> {
    let index = scratch.0.join(format!("index-{}", uuid::Uuid::new_v4().simple()));
    let at = TaskAt { dir, git_dir, index: Some(&index) };
    match (std::fs::copy(from, &index), base) {
        (Ok(_), _) => {}
        (Err(_), Some(tree)) => _ = ask(at, TaskCall::ReadTree { tree }, Vec::new())?,
        // A repository whose index was never written: every file in it is untracked.
        (Err(e), None) if e.kind() == std::io::ErrorKind::NotFound => {}
        (Err(e), None) => return Err(format!("the project's index can't be read: {e}")),
    }
    let stages = match (ask(at, TaskCall::Stages, Vec::new()), base) {
        // The kept index is damaged (the PC lost power as it was written): made anew from its tree.
        (Err(_), Some(tree)) => {
            std::fs::remove_file(&index).map_err(|e| e.to_string())?;
            ask(at, TaskCall::ReadTree { tree }, Vec::new())?;
            ask(at, TaskCall::Stages, Vec::new())?
        }
        (r, _) => r?,
    };
    for e in fields(&stages) {
        let (head, path) = e.split_once('\t').unwrap_or((&e, ""));
        if head.starts_with("160000 ") {
            return Err(format!("{path} is a Git submodule: a copy would hold it empty, so Kaava makes none of a project with submodules"));
        }
        if !head.ends_with(" 0") {
            return Err(format!("{path} has an unresolved merge conflict: resolve it first"));
        }
    }
    ask(at, TaskCall::AddTracked, Vec::new())?;
    let (mut add, mut left_out) = (Vec::new(), Vec::new());
    for p in fields(&ask(at, TaskCall::Untracked, Vec::new())?) {
        if strict && p.ends_with('/') && !p.starts_with(AGENTS_OWN) {
            return Err(format!("{p} in the copy is a Git repository of its own, so its files can't be brought in: move it out of the copy, or delete the .git in it"));
        }
        // A repository of its own inside this one; a `nul` some program made by mistake, which can't be
        // read as a file.
        if p.ends_with('/') || p.rsplit('/').next().is_some_and(|n| !n.contains('.') && device(n)) {
            left_out.push(p);
            continue;
        }
        let file = long(&dir.join(win(&p)));
        let Ok(m) = std::fs::symlink_metadata(&file) else { continue };
        if m.len() > most {
            if strict {
                return Err(format!("{p} is {} MB, too large to bring in: move it out of the copy or have Git ignore it", m.len() >> 20));
            }
            left_out.push(p);
        } else if m.is_file() && std::fs::File::open(&file).is_err() {
            if strict {
                return Err(format!("{p} can't be read: another program has it open"));
            }
            left_out.push(p);
        } else {
            add.push(p);
        }
    }
    if !add.is_empty() {
        let r = run(at, TaskCall::AddPaths, nul_ended(add))?;
        if !r.ok {
            return Err(r.why());
        }
        // A name git holds no file of on Windows (`aux.h`): it says so and goes on.
        for p in r.err.lines().filter_map(|l| l.strip_prefix("Ignoring path ")) {
            if strict {
                return Err(format!("{p} has a name Git can't hold on Windows, so it can't be brought in: rename or delete it in the copy"));
            }
            left_out.push(p.to_owned());
        }
    }
    let tree = line(&ask(at, TaskCall::WriteTree, Vec::new())?);
    if !git::object_id(&tree) {
        return Err("Git made no tree of the files".into());
    }
    Ok(Snapshot { tree, index, left_out })
}

// ---- Making a copy ----

/// A copy just made: `work` is the agent's folder in it.
#[derive(Debug)]
pub struct Made {
    pub task: TaskCopy,
    pub work: PathBuf,
    commit: String,
}

/// Makes a copy of the project `cwd` is in, as its files are now, named by `text`'s first words. On an
/// error nothing is left behind.
pub fn make(data: &Path, cwd: &Path, text: &str) -> Result<Made, String> {
    if !cwd.is_absolute() || !cwd.is_dir() {
        return Err(format!("there is no folder {}", cwd.display()));
    }
    let copies = copies_root(data)?;
    let repo = repo_of(cwd)?;
    let root = repo.root.as_path();
    // Its record would name a folder an agent can write (see `open`), and its changes would go to a copy.
    if real(root).is_none_or(|r| within(&r, &copies)) {
        return Err("this tab already works in a task's copy: give the task from the project itself".into());
    }
    if let Some(what) = under_way(&repo.git_dir) {
        return Err(format!("{what} is under way in {}: finish it first", root.display()));
    }
    let project = TaskAt { dir: root, git_dir: None, index: None };
    let commit = line(&run(project, TaskCall::Head, Vec::new())?.out);
    if !git::object_id(&commit) {
        return Err(format!("{} has no commit yet: make the first one, then a copy can be made", root.display()));
    }
    let folder = project_folder(root);
    let t = turn(&folder);
    let _turn = hold(&t);
    sweep(&copies);
    let scratch = Scratch::new(&copies)?;
    let snap = snapshot(root, None, &repo.git_dir.join("index"), None, &scratch, MAX_UNTRACKED, false)?;

    let home = copies.join(&folder);
    let taken = branches(root)?;
    if taken.iter().any(|b| b.name == "kaava") {
        return Err("a branch named kaava is in the way of Kaava's own (kaava/…): rename it first".into());
    }
    let words = slug(text, "task");
    let name = (1..1000)
        .map(|n| match n {
            1 => words.clone(),
            n => {
                let end = format!("-{n}");
                format!("{}{end}", words[..words.len().min(MAX_SLUG - end.len())].trim_end_matches('-'))
            }
        })
        .find(|s| !home.join(s).exists() && !taken.iter().any(|b| b.name.eq_ignore_ascii_case(&format!("kaava/{s}"))))
        .ok_or("there are too many copies of that name")?;
    let (copy, branch) = (home.join(&name), format!("kaava/{name}"));
    let made = Made {
        task: TaskCopy { copy: copy.to_string_lossy().into_owned(), branch, from: root.to_string_lossy().into_owned(), left_out: snap.left_out.iter().take(NAMED_LEFT_OUT).cloned().collect() },
        work: copy.join(win(repo.prefix.trim_end_matches('/'))),
        commit,
    };
    let mark = Mark { copy: made.task.copy.clone(), from: made.task.from.clone(), branch: made.task.branch.clone(), commit: made.commit.clone() };
    let marked = mark.write(&copies).map_err(|e| format!("Kaava's folder for copies can't be written: {e}"))?;
    let added = run(project, TaskCall::AddCopy { branch: &made.task.branch, path: &copy, commit: &made.commit }, Vec::new());
    let filled = match added {
        Ok(o) if o.ok => fill(&made, &copy, &snap),
        // Someone's own branch of that name, made this moment: never undone with the copy.
        Ok(o) if o.err.contains("already exists") => {
            let _ = std::fs::remove_file(&marked);
            return Err(o.why());
        }
        Ok(o) => Err(o.why()),
        Err(e) => Err(e),
    };
    // No agent starts in a copy still marked: that is what [`clean`] goes by.
    if let Err(e) = filled.and_then(|()| std::fs::remove_file(&marked).map_err(|e| e.to_string())) {
        undo_held(&made);
        let _ = std::fs::remove_file(&marked);
        return Err(format!("the copy couldn't be made: {e}"));
    }
    Ok(made)
}

/// A copy being made, on the disk before anything of it is, and gone before an agent starts in it.
#[derive(Serialize, Deserialize)]
struct Mark {
    copy: String,
    from: String,
    branch: String,
    commit: String,
}

impl Mark {
    fn write(&self, copies: &Path) -> std::io::Result<PathBuf> {
        use std::io::Write as _;
        let at = copies.join(format!("{MAKING}{}.json", uuid::Uuid::new_v4().simple()));
        let new = at.with_extension("new");
        let mut f = std::fs::File::create(&new)?;
        f.write_all(&serde_json::to_vec(self)?)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(new, &at)?;
        Ok(at)
    }
}

/// Takes away the copies a supervisor was making when it was stopped: marked ([`Mark`]), so no agent ever
/// ran in them, and without a record, so never finished. Any other, and all that is not as Kaava writes
/// it, is left as it is. At the start.
pub fn clean(data: &Path) {
    let Ok(copies) = std::fs::canonicalize(data.join(COPIES)).map(|c| plain(&c)) else { return };
    for e in std::fs::read_dir(&copies).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with(MAKING)
            && name.ends_with(".json")
            && let Some(m) = std::fs::read(e.path()).ok().and_then(|b| serde_json::from_slice::<Mark>(&b).ok())
        {
            clean_one(&copies, &e.path(), m);
        }
    }
}

fn clean_one(copies: &Path, mark: &Path, m: Mark) {
    let t = turn_of(&m.copy);
    let _turn = hold(&t);
    let (from, Some(dir)) = (PathBuf::from(&m.from), place(copies, &m.copy)) else { return };
    let named = dir.parent().and_then(Path::file_name).is_some_and(|n| n.eq_ignore_ascii_case(project_folder(&from).as_str()));
    // Made meanwhile (gone), or not Kaava's writing; a link in its place leads somewhere else.
    if !mark.exists() || !named || !git::task_branch(&m.branch) || !git::object_id(&m.commit) || !from.is_dir() || within(&from, copies) || real(&dir).is_some_and(|r| key(&r) != key(&dir)) {
        return;
    }
    let Ok(repo) = repo_of(&from) else { return };
    // Its own git folder, by what it says it is of: the copy's `.git` may not be there yet.
    let own = std::fs::read_dir(repo.common.join("worktrees")).into_iter().flatten().flatten().map(|e| e.path()).find(|w| std::fs::read_to_string(w.join("gitdir")).is_ok_and(|g| key(&win(g.trim())) == key(&dir.join(".git"))));
    if own.as_deref().is_some_and(|w| record(w).is_some()) {
        let _ = std::fs::remove_file(mark);
        return;
    }
    // Git makes its own folder first: files where there is none are not known to be the copy's.
    if own.is_none() && std::fs::read_dir(&dir).is_ok_and(|mut d| d.next().is_some()) {
        return;
    }
    // Git's own lock on one it is still making.
    if let Some(l) = own.map(|w| w.join("locked"))
        && std::fs::read_to_string(&l).is_ok_and(|t| t.trim() == "initializing")
    {
        let _ = std::fs::remove_file(l);
    }
    undo_held(&Made { work: dir.clone(), task: TaskCopy { copy: m.copy, branch: m.branch, from: m.from, left_out: Vec::new() }, commit: m.commit });
    if dir.exists() {
        eprintln!("task: a copy half made is still there: a program holds it");
    } else {
        eprintln!("task: a copy half made was taken away");
        let _ = std::fs::remove_file(mark);
    }
}

/// The new copy's files and record. Its files are the snapshot's, its index its commit's: what was
/// uncommitted in the project is uncommitted in the copy.
fn fill(made: &Made, copy: &Path, snap: &Snapshot) -> Result<(), String> {
    let git_dir = repo_of(copy)?.git_dir;
    let at = TaskAt { dir: copy, git_dir: Some(&git_dir), index: None };
    ask(at, TaskCall::Keep { branch: &made.task.branch, tree: &snap.tree }, Vec::new())?;
    ask(at, TaskCall::Fill { tree: &snap.tree }, Vec::new())?;
    std::fs::copy(git_dir.join("index"), git_dir.join(INDEX)).map_err(|e| e.to_string())?;
    ask(at, TaskCall::ToHead { commit: &made.commit }, Vec::new())?;
    std::fs::create_dir_all(long(&made.work)).map_err(|e| e.to_string())?;
    let r = Record { v: 1, copy: made.task.copy.clone(), from: made.task.from.clone(), branch: made.task.branch.clone(), commit: made.commit.clone(), base: snap.tree.clone() };
    save(&git_dir, &r).map_err(|e| e.to_string())
}

/// One after the other, each on the disk before it takes its name: one of them is always whole.
fn save(git_dir: &Path, r: &Record) -> std::io::Result<()> {
    use std::io::Write as _;
    let json = serde_json::to_vec_pretty(r)?;
    for name in [RECORD, RECORD_AGAIN] {
        let tmp = git_dir.join(format!("{name}.new"));
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(&json)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(tmp, git_dir.join(name))?;
    }
    Ok(())
}

fn record(git_dir: &Path) -> Option<Record> {
    [RECORD, RECORD_AGAIN].iter().find_map(|n| serde_json::from_slice(&std::fs::read(git_dir.join(n)).ok()?).ok())
}

/// Takes back a copy whose agent did not start.
pub fn undo(made: &Made) {
    let t = turn(&project_folder(Path::new(&made.task.from)));
    let _turn = hold(&t);
    undo_held(made);
}

fn undo_held(made: &Made) {
    let (from, copy) = (Path::new(&made.task.from), Path::new(&made.task.copy));
    let project = TaskAt { dir: from, git_dir: None, index: None };
    let _ = run(project, TaskCall::RemoveCopy { path: copy }, Vec::new());
    let _ = std::fs::remove_dir_all(long(copy));
    if let Err(e) = drop_branch(from, &made.task.branch, &made.commit) {
        eprintln!("task: the branch of a copy not made is left: {e}");
    }
    let _ = copy.parent().map(std::fs::remove_dir);
}

struct Branch {
    name: String,
    at: String,
    checked_out: bool,
}

fn branches(dir: &Path) -> Result<Vec<Branch>, String> {
    let out = ask(TaskAt { dir, git_dir: None, index: None }, TaskCall::Branches, Vec::new())?;
    Ok(String::from_utf8_lossy(&out)
        .lines()
        .filter_map(|l| {
            let mut p = l.splitn(3, ' ');
            let (name, at) = (p.next()?.strip_prefix("refs/heads/")?, p.next()?);
            Some(Branch { name: name.to_owned(), at: at.to_owned(), checked_out: p.next().is_some_and(|w| !w.is_empty()) })
        })
        .collect())
}

/// Lets go of a copy's base, and deletes its branch if nothing was committed on it since `commit`, and
/// nobody has it checked out.
fn drop_branch(dir: &Path, branch: &str, commit: &str) -> Result<(), String> {
    let at = TaskAt { dir, git_dir: None, index: None };
    ask(at, TaskCall::Unkeep { branch }, Vec::new())?;
    let Some(b) = branches(dir)?.into_iter().find(|b| b.name == branch && !b.checked_out) else { return Ok(()) };
    if line(&ask(at, TaskCall::Beyond { base: commit, branch }, Vec::new())?) == "0" {
        ask(at, TaskCall::DropBranch { branch, at: &b.at }, Vec::new())?;
    }
    Ok(())
}

// ---- A copy that is there ----

/// Why a copy can't be answered for. `gone`: it isn't there, or is no place for one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Not {
    pub why: String,
    pub gone: bool,
}

impl From<String> for Not {
    fn from(why: String) -> Self {
        Self { why, gone: false }
    }
}

struct Copy {
    dir: PathBuf,
    git_dir: PathBuf,
    record: Record,
    copies: PathBuf,
}

/// The folder a copy's name must be: `copies\<project>\<words>`, written plainly.
fn place(copies: &Path, copy: &str) -> Option<PathBuf> {
    let dir = PathBuf::from(copy);
    let plainly = dir.is_absolute() && !dir.components().any(|c| matches!(c, Component::ParentDir | Component::CurDir)) && !copy.contains(['/', '\0']) && !copy.ends_with(['\\', '.', ' ']);
    let home = dir.parent()?;
    let project = home.file_name()?.to_string_lossy().into_owned();
    (plainly && project != SCRATCH && home.parent().is_some_and(|r| key(r) == key(copies))).then_some(dir)
}

/// The copy `copy`, shown to be one Kaava made (see the module docs).
fn open(copies: &Path, copy: &str) -> Result<Copy, Not> {
    let no = |why: &str| Not { why: why.into(), gone: true };
    let foreign = || no("that folder is not a copy Kaava made for a task");
    let dir = place(copies, copy).ok_or_else(foreign)?;
    let Some(is) = real(&dir) else { return Err(no("the copy's folder is no longer there")) };
    // Its files are there, whatever was done to it: never called gone.
    let foreign = || Not { why: format!("Kaava can't tell that {} is a copy it made (its .git was changed or removed). Its files are still there", dir.display()), gone: false };
    // A link anywhere on the way, or in its place, resolves to somewhere else.
    if key(&is) != key(&dir) {
        return Err(foreign());
    }
    let dot = std::fs::read_to_string(dir.join(".git")).map_err(|_| foreign())?;
    let git_dir = dot.trim().strip_prefix("gitdir: ").and_then(|p| real(&dir.join(win(p)))).ok_or_else(foreign)?;
    if within(&git_dir, copies) || git_dir.parent().and_then(Path::file_name).is_none_or(|n| n != "worktrees") {
        return Err(foreign());
    }
    let record = record(&git_dir).ok_or_else(foreign)?;
    let from = Path::new(&record.from);
    let ours = key(Path::new(&record.copy)) == key(&dir) && dir.parent().and_then(Path::file_name).is_some_and(|n| n.eq_ignore_ascii_case(project_folder(from).as_str())) && git::task_branch(&record.branch) && git::object_id(&record.base) && git::object_id(&record.commit);
    if !ours {
        return Err(foreign());
    }
    if !from.is_dir() {
        return Err(format!("the project it was made from is no longer at {}", record.from).into());
    }
    let repo = repo_of(from)?;
    let common = git_dir.parent().and_then(Path::parent).map(Path::to_path_buf);
    if real(&repo.common).zip(common).is_none_or(|(a, b)| key(&a) != key(&b)) || key(&repo.root) != key(from) || within(from, copies) {
        return Err(foreign());
    }
    Ok(Copy { dir, git_dir, record, copies: copies.to_path_buf() })
}

/// The turn of the project whose copy `copy` is.
fn turn_of(copy: &str) -> Arc<Mutex<()>> {
    turn(&Path::new(copy).parent().and_then(Path::file_name).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())
}

impl Copy {
    fn at(&self) -> TaskAt<'_> {
        TaskAt { dir: &self.dir, git_dir: Some(&self.git_dir), index: None }
    }

    fn snapshot(&self, scratch: &Scratch) -> Result<Snapshot, String> {
        snapshot(&self.dir, Some(&self.git_dir), &self.git_dir.join(INDEX), Some(&self.record.base), scratch, MAX_MADE, true)
    }
}

/// What copy `copy` holds that its project does not have yet.
pub fn look(data: &Path, copy: &str, diff: bool) -> Result<TaskChanges, Not> {
    let copies = copies_root(data)?;
    let t = turn_of(copy);
    let _turn = hold(&t);
    let c = open(&copies, copy)?;
    let scratch = Scratch::new(&copies)?;
    let snap = c.snapshot(&scratch)?;
    Ok(changes(&c, &snap.tree, diff)?)
}

/// What an agent keeps in folder `dir`'s [`AGENTS_OWN`]: its worktrees, whether git ignores them or not.
/// `None`: it can't be read.
fn own_worktrees(dir: &Path) -> Option<Vec<String>> {
    match std::fs::read_dir(dir.join(win(AGENTS_OWN))) {
        Ok(d) => d.map(|e| e.ok().map(|e| format!("{AGENTS_OWN}{}{}", e.file_name().to_string_lossy(), if e.path().is_dir() { "/" } else { "" }))).collect(),
        Err(e) => matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory).then(Vec::new),
    }
}

/// What goes with copy `copy` and shows in no change: its agents' own worktrees first, then the files git
/// ignores. It was made without any, so its agent made them. Takes no turn: nothing waits for it.
pub fn ignored(data: &Path, copy: &str) -> Ignored {
    match copies_root(data).map_err(Not::from).and_then(|c| open(&c, copy)) {
        Ok(c) => ignored_in(&c),
        Err(_) => Ignored { unknown: true, ..Ignored::default() },
    }
}

/// [`ignored`]'s answer: some, and how many `more`. `unknown`: git could not say, or not soon, so there
/// may be others.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ignored {
    pub files: Vec<String>,
    pub more: u32,
    pub unknown: bool,
}

fn ignored_in(c: &Copy) -> Ignored {
    let index = c.git_dir.join(INDEX);
    let mut files = own_worktrees(&c.dir).unwrap_or_else(|| vec![AGENTS_OWN.to_owned()]);
    let out = ask(TaskAt { index: Some(&index), ..c.at() }, TaskCall::Ignored, Vec::new());
    let unknown = out.is_err();
    let out = out.unwrap_or_default();
    let (mut left, own) = (2_000, c.dir.join(win(AGENTS_OWN.trim_end_matches('/'))));
    files.extend(fields(&out).filter(|p| !p.to_lowercase().starts_with(AGENTS_OWN) && !p.split('/').any(made_again) && (!p.ends_with('/') || holds_other(&c.dir.join(win(p.trim_end_matches('/'))), &own, &mut left))));
    let more = files.len().saturating_sub(NAMED_IGNORED) as u32;
    files.truncate(NAMED_IGNORED);
    Ignored { files, more, unknown }
}

/// The files whose staged content is nowhere else: not in the copy's base, nor in a commit of its branch
/// (which stays when the copy goes). Asked when its files themselves hold no change.
fn staged_only(c: &Copy, scratch: &Scratch) -> Result<Vec<String>, String> {
    let index = scratch.0.join("staged");
    match std::fs::copy(c.git_dir.join("index"), &index) {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.to_string()),
    }
    let staged = line(&ask(TaskAt { index: Some(&index), ..c.at() }, TaskCall::WriteTree, Vec::new())?);
    let head = line(&ask(c.at(), TaskCall::Head, Vec::new())?);
    let mut only: Option<Vec<String>> = None;
    for known in [c.record.base.as_str(), c.record.commit.as_str(), head.as_str()] {
        // A deletion that is only staged loses nothing.
        let new: HashSet<String> = raw(&ask(c.at(), TaskCall::Raw { from: known, to: &staged }, Vec::new())?).into_iter().filter(|r| r.mode != "0").map(|r| r.path).collect();
        only = Some(match only {
            None => new.into_iter().collect(),
            Some(o) => o.into_iter().filter(|p| new.contains(p)).collect(),
        });
    }
    let mut only = only.unwrap_or_default();
    only.sort();
    Ok(only)
}

fn made_again(name: &str) -> bool {
    let n = name.to_lowercase();
    MADE_AGAIN.contains(&n.as_str()) || MADE_AGAIN_ENDS.iter().any(|e| n.ends_with(e))
}

/// Whether a file that is not [`made_again`] is in folder `dir` (git names a folder that holds only
/// ignored files as one), but for folder `but`; so it is taken once `left` entries were looked at.
fn holds_other(dir: &Path, but: &Path, left: &mut u32) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else { return true };
    for e in entries.flatten() {
        if *left == 0 {
            return true;
        }
        *left -= 1;
        if !made_again(&e.file_name().to_string_lossy()) && key(&e.path()) != key(but) && (!e.file_type().is_ok_and(|t| t.is_dir()) || holds_other(&e.path(), but, left)) {
            return true;
        }
    }
    false
}

fn changes(c: &Copy, tree: &str, diff: bool) -> Result<TaskChanges, String> {
    between(c.at(), &c.record.base, tree, diff)
}

/// What changed from tree (or commit) `from` to `tree`.
fn between(at: TaskAt<'_>, from: &str, tree: &str, diff: bool) -> Result<TaskChanges, String> {
    let mut out = TaskChanges { tree: tree.to_owned(), ..TaskChanges::default() };
    if from == tree {
        out.diff = diff.then(String::new);
        return Ok(out);
    }
    let kinds: HashMap<String, TaskFileKind> = names(&ask(at, TaskCall::Names { from, to: tree }, Vec::new())?).into_iter().map(|n| (n.path, n.kind)).collect();
    let mut files: Vec<TaskFile> = git::parse_numstat(&ask(at, TaskCall::Counts { from, to: tree }, Vec::new())?)
        .into_iter()
        .map(|s| TaskFile { kind: kinds.get(&s.path).copied().unwrap_or_default(), path: s.path, old_path: s.old_path, added: s.added, removed: s.removed })
        .collect();
    files.sort_by(|a, b| a.path.cmp(&b.path));
    let sum = |n: fn(&TaskFile) -> Option<u32>| files.iter().filter_map(n).fold(0u32, u32::saturating_add);
    (out.added, out.removed) = (sum(|f| f.added), sum(|f| f.removed));
    out.more = files.len().saturating_sub(MAX_TASK_FILES) as u32;
    files.truncate(MAX_TASK_FILES);
    out.files = files;
    if diff {
        let r = git::task_run(at, &TaskCall::Text { from, to: tree }, Vec::new(), MAX_TASK_DIFF + 1)?;
        if !r.ok {
            return Err(r.why());
        }
        let (text, cut) = whole_lines(&String::from_utf8_lossy(&r.out), MAX_TASK_DIFF);
        (out.diff, out.diff_cut) = (Some(text), cut);
    }
    Ok(out)
}

/// The tree of no files, which every repository knows.
const NOTHING: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

/// What changed in the project `cwd` is in since `since` (a tree of an earlier answer), or, with none or one
/// no longer there, since its last commit; uncommitted and untracked files too. Nothing but objects is
/// written, as for [`make`].
pub fn work(data: &Path, cwd: &Path, since: Option<&str>, diff: bool) -> Result<kaava_ipc::Work, String> {
    let copies = copies_root(data)?;
    let repo = repo_of(cwd).map_err(|e| if e.contains("isn't in a Git repository") { "the project isn't in a Git repository".to_owned() } else { e })?;
    let root = repo.root.as_path();
    let t = turn(&project_folder(root));
    let _turn = hold(&t);
    let scratch = Scratch::new(&copies)?;
    let snap = snapshot(root, None, &repo.git_dir.join("index"), None, &scratch, MAX_UNTRACKED, false).map_err(|e| if e.contains("is a Git submodule") { "the project has Git submodules".to_owned() } else { e })?;
    let at = TaskAt { dir: root, git_dir: None, index: None };
    if let Some(from) = since.filter(|s| git::object_id(s))
        && let Ok(changes) = between(at, from, &snap.tree, diff)
    {
        return Ok(kaava_ipc::Work { changes, from_commit: false });
    }
    let head = line(&run(at, TaskCall::Head, Vec::new())?.out);
    let from = if git::object_id(&head) { head.as_str() } else { NOTHING };
    Ok(kaava_ipc::Work { changes: between(at, from, &snap.tree, diff)?, from_commit: true })
}

/// What a phone is told of a failure whose words hold one of these (lower case).
const KNOWN: &[(&[&str], &str)] = &[
    (&["isn't in a git repository", "not a git repository"], "The project isn't in a Git repository, so there is nothing to make a copy of"),
    (&["has no commit yet"], "The project has no commit yet: make the first one on the PC"),
    (&["is under way in"], "The project is in the middle of a merge, a rebase or the like: finish it on the PC first"),
    (&["unresolved merge conflict"], "A file has an unresolved merge conflict: resolve it on the PC first"),
    (&["is a git submodule"], "The project has Git submodules, so Kaava makes no copy of it"),
    (&["already works in a task's copy"], "This tab already works in a task's copy: give the task from the project itself"),
    (&["it was made from is no longer at"], "The project it was made from is no longer where it was"),
    (&["there is no folder"], "The project's folder is no longer on the PC"),
    (&["is not a copy kaava made", "folder is no longer there"], "Its copy is gone from the PC"),
    (&["too large to bring in"], "It made a file too large to bring in: see which on the PC"),
    (&["another program has it open", "is open in another program", "(os error 32)", "(os error 33)"], "A file is open in another program on the PC: close it there and try again"),
    (&["no space left", "not enough space", "(os error 112)"], "The PC's disk is full"),
    (&["index.lock", "another git process"], "Another Git command is at work in the project: try again in a moment"),
    (&["dubious ownership"], "Git won't read the project: its folder belongs to another Windows user"),
    (&["isn't installed on this pc"], "Git isn't installed on the PC, or isn't in its PATH"),
    (&["took too long and was stopped"], "Git took too long and was stopped"),
    (&["changed since you looked"], "It changed since it was looked at on the PC: look again there, then bring it in"),
    (&["not known whether the changes went in"], "It is not known whether the changes went in: check the project's files on the PC"),
    (&["may have started"], "It is not known whether it started: look at it on the PC"),
];
/// For the rest.
const OTHERWISE: &str = "Something went wrong on the PC: Kaava's window there may say more";

/// `c` as a phone is told it: no `tree` (it brings nothing in), and a shorter diff.
pub fn for_phone(mut c: TaskChanges) -> TaskChanges {
    c.tree = String::new();
    if let Some(d) = c.diff.take() {
        let (text, cut) = whole_lines(&d, kaava_ipc::MAX_PHONE_DIFF);
        (c.diff, c.diff_cut) = (Some(text), c.diff_cut || cut);
    }
    c
}

/// `why` (Kaava's own words, git's or Windows') as a phone is told it: always one of the sentences here,
/// never a part of `why`, which can hold a folder and so the user's name. The PC shows it whole.
pub fn why_for_phone(why: &str) -> String {
    let why = why.to_lowercase();
    KNOWN.iter().find(|(has, _)| has.iter().any(|h| why.contains(h))).map_or(OTHERWISE, |(_, say)| say).to_owned()
}

/// `text` up to the last line that ends within `most` bytes, and whether anything was cut.
fn whole_lines(text: &str, most: usize) -> (String, bool) {
    if text.len() <= most {
        return (text.to_owned(), false);
    }
    let end = text.as_bytes()[..most].iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
    (text[..end].to_owned(), true)
}

struct Named {
    kind: TaskFileKind,
    path: String,
    old_path: Option<String>,
}

/// `--name-status -M -z`: `<kind>\0path\0`, a rename `R<score>\0old\0new\0`.
fn names(out: &[u8]) -> Vec<Named> {
    let mut f = fields(out);
    let mut v = Vec::new();
    while let (Some(k), Some(path)) = (f.next(), f.next()) {
        let (kind, path, old_path) = match k.as_bytes()[0] {
            b'R' => match f.next() {
                Some(new) => (TaskFileKind::Renamed, new, Some(path)),
                None => break,
            },
            b'A' => (TaskFileKind::New, path, None),
            b'D' => (TaskFileKind::Deleted, path, None),
            _ => (TaskFileKind::Changed, path, None),
        };
        v.push(Named { kind, path, old_path });
    }
    v
}

// ---- Bringing the changes in ----

/// Brings the changes seen at `tree` into the project's files, all or none, uncommitted.
pub fn bring(data: &Path, copy: &str, tree: &str) -> TaskBrought {
    match try_bring(data, copy, tree) {
        Ok(b) => b,
        Err(n) => TaskBrought::Failed { why: n.why },
    }
}

fn try_bring(data: &Path, copy: &str, tree: &str) -> Result<TaskBrought, Not> {
    let copies = copies_root(data)?;
    let t = turn_of(copy);
    let _turn = hold(&t);
    let mut c = open(&copies, copy)?;
    let scratch = Scratch::new(&copies)?;
    let snap = c.snapshot(&scratch)?;
    if snap.tree != tree {
        return Ok(TaskBrought::Changed);
    }
    let base = c.record.base.clone();
    if base == tree {
        return Ok(TaskBrought::Done { files: 0 });
    }
    let root = PathBuf::from(&c.record.from);
    // `rebase --abort` puts every file back as it was: what came in meanwhile would be lost, here and
    // (its base moved on) in the copy's own count.
    if let Some(what) = under_way(&repo_of(&root)?.git_dir) {
        return Ok(TaskBrought::Failed { why: format!("{what} is under way in {}: finish it first, then bring the changes in", root.display()) });
    }
    let project = TaskAt { dir: &root, git_dir: None, index: None };
    let files = names(&ask(c.at(), TaskCall::Names { from: &base, to: tree }, Vec::new())?).len() as u32;
    // What the project already has just as the copy does is no change to it.
    let start = without_same(&c, &root, tree, &scratch).unwrap_or(base);
    if start != tree {
        let touched = names(&ask(c.at(), TaskCall::Names { from: &start, to: tree }, Vec::new())?);
        let paths: Vec<String> = touched.into_iter().flat_map(|n| n.old_path.into_iter().chain([n.path])).collect();
        let patch = ask(c.at(), TaskCall::Patch { from: &start, to: tree }, Vec::new())?;
        let checked = run(project, TaskCall::ApplyCheck, patch.clone())?;
        if !checked.ok {
            return Ok(refused(&checked, &paths));
        }
        if let Some(p) = paths.iter().find(|p| held(&root.join(win(p)))) {
            return Ok(TaskBrought::Failed { why: format!("{p} is open in another program: close it there and try again") });
        }
        // What git is to leave of each: only a file that is so is Kaava's to put back.
        let after: HashMap<String, String> = raw(&ask(c.at(), TaskCall::Raw { from: &start, to: tree }, Vec::new())?).into_iter().filter(|r| r.mode != "0").map(|r| (r.path, r.id)).collect();
        let aside = Aside::take(&root, &paths, &scratch)?;
        let done = run(project, TaskCall::Apply, patch);
        match done {
            Ok(o) if o.ok => {}
            other => {
                let (left, others) = aside.put_back(&|p| {
                    let id = line(&ask(project, TaskCall::Ids, format!("{p}\n").into_bytes()).ok()?);
                    Some(after.get(p) == Some(&id))
                });
                if !left.is_empty() {
                    return Ok(TaskBrought::Failed { why: format!("the changes went in only in part, and {} couldn't be put back; the project's files as they were are in {}", left.join(", "), scratch.keep().join("aside").display()) });
                }
                let why = match other {
                    Ok(o) => match refused(&o, &paths) {
                        TaskBrought::Failed { why } => why,
                        // Refused before a file was written.
                        b => return Ok(b),
                    },
                    Err(why) => why,
                };
                if !others.is_empty() {
                    return Ok(TaskBrought::Failed { why: format!("{why}; {} changed meanwhile and {} left as now, every other file is as it was; the project's files as they were are in {}", others.join(", "), if others.len() == 1 { "is" } else { "are" }, scratch.keep().join("aside").display()) });
                }
                return Ok(TaskBrought::Failed { why: format!("{why}; the project's files are as they were") });
            }
        }
    }
    // From here the changes are in: what fails now is only that they are shown again.
    if let Err(e) = ask(c.at(), TaskCall::Keep { branch: &c.record.branch, tree }, Vec::new()) {
        eprintln!("task: a copy's base is not kept: {e}");
    }
    c.record.base = tree.to_owned();
    let _ = std::fs::remove_file(c.git_dir.join(INDEX));
    if let Err(e) = save(&c.git_dir, &c.record) {
        eprintln!("task: a copy's record is not written: {e}");
    } else {
        let _ = std::fs::copy(&snap.index, c.git_dir.join(INDEX));
    }
    Ok(TaskBrought::Done { files })
}

/// The base with each changed file the project already has as `tree` does taken from `tree`: the patch
/// from it leaves those alone. `None`: it can't be told (the patch is then checked as it is).
fn without_same(c: &Copy, root: &Path, tree: &str, scratch: &Scratch) -> Option<String> {
    let base = c.record.base.as_str();
    let changed = raw(&ask(c.at(), TaskCall::Raw { from: base, to: tree }, Vec::new()).ok()?);
    // `tree`, with the changed files as the project's folder has them.
    let index = scratch.0.join("same");
    let at = TaskAt { dir: root, git_dir: None, index: Some(&index) };
    ask(at, TaskCall::ReadTree { tree }, Vec::new()).ok()?;
    ask(at, TaskCall::AddPaths, nul_ended(changed.iter().map(|r| r.path.clone()))).ok()?;
    let theirs = line(&ask(at, TaskCall::WriteTree, Vec::new()).ok()?);
    let differ: HashSet<String> = raw(&ask(at, TaskCall::Raw { from: tree, to: &theirs }, Vec::new()).ok()?).into_iter().map(|r| r.path).collect();
    let same: Vec<String> = changed.iter().filter(|r| !differ.contains(&r.path)).map(|r| format!("{} {}\t{}", r.mode, r.id, r.path)).collect();
    if same.is_empty() {
        return Some(base.to_owned());
    }
    ask(at, TaskCall::ReadTree { tree: base }, Vec::new()).ok()?;
    ask(at, TaskCall::AddInfo, nul_ended(same)).ok()?;
    let start = line(&ask(at, TaskCall::WriteTree, Vec::new()).ok()?);
    git::object_id(&start).then_some(start)
}

/// A file's entry after a change (mode 0 and a null id: deleted).
struct Raw {
    mode: String,
    id: String,
    path: String,
}

/// `--raw -z --no-renames`: `:<mode> <mode> <id> <id> <kind>\0path\0`.
fn raw(out: &[u8]) -> Vec<Raw> {
    let mut f = fields(out);
    let mut v = Vec::new();
    while let (Some(head), Some(path)) = (f.next(), f.next()) {
        let h: Vec<&str> = head.split(' ').collect();
        if let [_, mode, _, id, _] = h[..] {
            v.push(Raw { mode: if mode == "000000" { "0".into() } else { mode.into() }, id: id.into(), path });
        }
    }
    v
}

/// What git's refusal of the patch says: the files it names among `paths`, else its own words.
fn refused(o: &TaskOut, paths: &[String]) -> TaskBrought {
    let mut files: Vec<String> = Vec::new();
    for l in o.err.lines() {
        let l = l.strip_prefix("error: ").unwrap_or(l);
        // The longest: `a b.txt` before a `b.txt`.
        let named = paths.iter().filter(|p| l.starts_with(&format!("{p}: ")) || l.starts_with(&format!("patch failed: {p}:")) || l.contains(&format!("patch to '{p}'")) || l.contains(&format!("applies to '{p}'"))).max_by_key(|p| p.len());
        if let Some(p) = named
            && !files.contains(p)
        {
            files.push(p.clone());
        }
    }
    files.sort();
    files.truncate(NAMED_CONFLICTS);
    if files.is_empty() { TaskBrought::Failed { why: o.why() } } else { TaskBrought::Conflict { files } }
}

/// Whether another program holds the file so that it can't be written.
fn held(p: &Path) -> bool {
    const SHARING_VIOLATION: i32 = 32;
    const LOCK_VIOLATION: i32 = 33;
    std::fs::OpenOptions::new().write(true).open(long(p)).is_err_and(|e| matches!(e.raw_os_error(), Some(SHARING_VIOLATION | LOCK_VIOLATION)))
}

/// The project's files a patch touches, as they were before it.
struct Aside {
    /// Each file: git's path, its place, and its copy (`None`: it wasn't there).
    files: Vec<(String, PathBuf, Option<PathBuf>)>,
    /// Folders that weren't there, outermost first.
    folders: Vec<PathBuf>,
}

impl Aside {
    fn take(root: &Path, paths: &[String], scratch: &Scratch) -> Result<Self, String> {
        let dir = scratch.0.join("aside");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let (mut files, mut folders) = (Vec::new(), Vec::new());
        for (n, p) in paths.iter().enumerate() {
            let file = long(&root.join(win(p)));
            // A folder in its place (it became a file): its files are among `paths` themselves.
            let copy = if std::fs::symlink_metadata(&file).is_ok_and(|m| !m.is_dir()) {
                let to = dir.join(n.to_string());
                std::fs::copy(&file, &to).map_err(|e| format!("{p} can't be read: {e}"))?;
                Some(to)
            } else {
                None
            };
            let mut above: Vec<PathBuf> = file.ancestors().skip(1).take_while(|a| !a.is_dir()).map(Path::to_path_buf).collect();
            above.reverse();
            folders.extend(above);
            files.push((p.clone(), file, copy));
        }
        Ok(Self { files, folders })
    }

    /// Puts every file git changed back as it was. A file that is neither as it was nor as git was to
    /// leave it (`ours`, by git's path; `None`: it can't be told) is another program's work since: it
    /// stays as it is (found 2026-12-29). The files that couldn't be put back, and those left so.
    fn put_back(&self, ours: &dyn Fn(&str) -> Option<bool>) -> (Vec<String>, Vec<String>) {
        let (mut left, mut others) = (Vec::new(), Vec::new());
        let mut done = |file: &Path, r: std::io::Result<bool>| match r {
            Ok(true) => {}
            Ok(false) => others.push(plain(file).display().to_string()),
            Err(_) => left.push(plain(file).display().to_string()),
        };
        // First what wasn't there: a new file can stand where a folder was, a new folder where a file was.
        for (p, file, _) in self.files.iter().filter(|(_, _, c)| c.is_none()) {
            if std::fs::symlink_metadata(file).is_ok_and(|m| !m.is_dir()) {
                done(file, change(file, None, &|| ours(p)));
            }
        }
        for f in self.folders.iter().rev() {
            let _ = std::fs::remove_dir(f);
        }
        for (p, file, copy) in &self.files {
            let Some(copy) = copy else { continue };
            let back = std::fs::read(copy).and_then(|was| {
                if std::fs::symlink_metadata(file).is_err_and(|e| matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory)) {
                    file.parent().map_or(Ok(()), std::fs::create_dir_all)?;
                    // Only if it is still not there.
                    return match std::fs::OpenOptions::new().write(true).create_new(true).open(file) {
                        Ok(mut f) => f.write_all(&was).map(|()| true),
                        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
                        Err(e) => Err(e),
                    };
                }
                change(file, Some(&was), &|| ours(p))
            });
            done(file, back);
        }
        (left, others)
    }
}

/// Makes `file` hold `to` (`None`: takes it away), if it is `ours`: `false`, and untouched, if not. It is
/// open to nobody else from the moment it is known to be as it was when `ours` was asked.
fn change(file: &Path, to: Option<&[u8]>, ours: &dyn Fn() -> Option<bool>) -> std::io::Result<bool> {
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::{DELETE, FILE_DISPOSITION_INFO, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FileDispositionInfo, SetFileInformationByHandle};
    let now = std::fs::read(file)?;
    if to == Some(&now[..]) {
        return Ok(true);
    }
    match ours() {
        Some(true) => {}
        Some(false) => return Ok(false),
        None => return Err(std::io::Error::other("Git can't say what is in it")),
    }
    let access = if to.is_some() { FILE_GENERIC_READ | FILE_GENERIC_WRITE } else { FILE_GENERIC_READ | DELETE };
    let mut f = std::fs::OpenOptions::new().access_mode(access).share_mode(0).open(file)?;
    let mut still = Vec::with_capacity(now.len());
    f.read_to_end(&mut still)?;
    if still != now {
        return Ok(false);
    }
    let Some(to) = to else {
        let gone = FILE_DISPOSITION_INFO { DeleteFile: true };
        // SAFETY: the handle is open with DELETE for the call's length; the struct is the one the class names, by its size.
        let ok = unsafe { SetFileInformationByHandle(f.as_raw_handle(), FileDispositionInfo, (&raw const gone).cast(), size_of::<FILE_DISPOSITION_INFO>() as u32) };
        return if ok == 0 { Err(std::io::Error::last_os_error()) } else { Ok(true) };
    };
    f.seek(std::io::SeekFrom::Start(0))?;
    f.set_len(0)?;
    f.write_all(to)?;
    Ok(true)
}

// ---- Taking a copy away ----

/// Why a copy is still there. `unbrought`: it holds changes not brought in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kept {
    pub why: String,
    pub unbrought: bool,
}

/// The first of `files`, and how many beyond them and `more`.
fn some(files: &[String], more: u32) -> String {
    let more = more as usize + files.len().saturating_sub(NAMED_IGNORED);
    let named = files[..files.len().min(NAMED_IGNORED)].join(", ");
    if more == 0 { named } else { format!("{named} and {more} more") }
}

/// Takes copy `copy` away, and its branch if nothing was committed on it. Refused while one of `busy`
/// (the running tabs' names and folders) is in it, and while it holds changes not brought in unless
/// `lose`.
pub fn remove(data: &Path, copy: &str, lose: bool, busy: impl FnOnce() -> Vec<(String, String)>) -> Result<(), Kept> {
    let kept = |why: String| Kept { why, unbrought: false };
    let copies = copies_root(data).map_err(kept)?;
    let t = turn_of(copy);
    let _turn = hold(&t);
    let c = match open(&copies, copy) {
        Ok(c) => c,
        // Its folder was deleted by hand: nothing is there to take away.
        Err(_) if place(&copies, copy).is_some_and(|d| std::fs::symlink_metadata(d).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)) => return Ok(()),
        Err(n) => return Err(kept(n.why)),
    };
    if let Some((who, _)) = busy().into_iter().find(|(_, cwd)| within(&real(Path::new(cwd)).unwrap_or_else(|| cwd.into()), &c.dir)) {
        return Err(kept(format!("{who} still works in it: close that tab first")));
    }
    let scratch = Scratch::new(&copies).map_err(kept)?;
    if !lose {
        let own = || Kept { why: "an agent's own worktree is still in it (.claude/worktrees)".into(), unbrought: true };
        // On the disk: a project that ignores that folder has it in no list of git's.
        if own_worktrees(&c.dir).is_none_or(|w| !w.is_empty()) {
            return Err(own());
        }
        match c.snapshot(&scratch) {
            Ok(s) if s.tree == c.record.base && !s.left_out.iter().any(|p| p.ends_with('/')) => {}
            Ok(s) if s.tree == c.record.base => return Err(own()),
            Ok(_) => return Err(Kept { why: "it holds changes that were not brought in".into(), unbrought: true }),
            Err(e) => return Err(Kept { why: format!("it may hold changes that were not brought in: {e}"), unbrought: true }),
        }
        // What shows in no change and goes with it all the same: asked now, not what a look told earlier
        // (found 2026-12-29).
        let lost = |why: String| Err(Kept { why, unbrought: true });
        match staged_only(&c, &scratch) {
            Ok(s) if s.is_empty() => {}
            Ok(s) => return lost(format!("it holds work that is only staged in Git: {}", some(&s, 0))),
            Err(e) => return lost(format!("it may hold work that is only staged in Git: {e}")),
        }
        let i = ignored_in(&c);
        if !i.files.is_empty() {
            // The desktop app knows this refusal by its first words: "it holds files Git ignores".
            return lost(format!("it holds files Git ignores, which are not brought in: {}", some(&i.files, i.more)));
        }
        if i.unknown {
            return lost("it may hold files Git ignores, which are not brought in: Git couldn't say".into());
        }
    }
    // Moved aside first, in one step: a program that still has it open stops this before anything is lost.
    let aside = scratch.0.join("copy");
    let until = Instant::now() + HELD;
    while let Err(e) = std::fs::rename(long(&c.dir), long(&aside)) {
        if Instant::now() >= until {
            return Err(kept(format!("a program still has it open ({e}): close it and try again")));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let from = PathBuf::from(&c.record.from);
    let project = TaskAt { dir: &from, git_dir: None, index: None };
    if let Err(e) = ask(project, TaskCall::RemoveCopy { path: &c.dir }, Vec::new()) {
        return Err(kept(match std::fs::rename(long(&aside), long(&c.dir)) {
            Ok(()) => e,
            Err(_) => format!("{e}; its files are in {}", scratch.keep().join("copy").display()),
        }));
    }
    if let Err(e) = drop_branch(&from, &c.record.branch, &c.record.commit) {
        eprintln!("task: a removed copy's branch is left: {e}");
    }
    // A file held only now is swept later (`sweep`). A link in it goes, never what it leads to.
    while std::fs::remove_dir_all(long(&aside)).is_err() && aside.exists() && Instant::now() < until + HELD {
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = c.dir.parent().filter(|p| within(p, &c.copies)).map(std::fs::remove_dir);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copys_name_is_its_first_words_plain_and_short() {
        assert_eq!(slug("Fix the Lint! then \"stop\"", "task"), "fix-the-lint-then-stop");
        assert_eq!(slug("Add offline reading to the library page", "task"), "add-offline-reading-to");
        assert_eq!(slug("supercalifragilisticexpialidocious", "task").len(), MAX_SLUG);
        assert_eq!(slug("\u{43f}\u{440}\u{438}\u{432}\u{435}\u{442}", "task"), "task");
        assert_eq!(slug("nul", "task"), "task", "a device is no folder");
        assert_eq!(slug("../../x", "task"), "x");
        assert!(device("NUL") && device("com1.txt") && !device("null") && !device("console"));
    }

    #[test]
    fn a_diff_is_cut_at_a_lines_end() {
        assert_eq!(whole_lines("ab\ncd\n", 6), ("ab\ncd\n".into(), false));
        assert_eq!(whole_lines("ab\ncd\n", 5), ("ab\n".into(), true));
        assert_eq!(whole_lines("a\u{e9}\u{e9}\u{e9}", 4), (String::new(), true), "never inside a character");
    }

    #[test]
    fn only_a_folder_written_as_kaava_writes_it_is_a_place_for_a_copy() {
        let copies = Path::new(r"C:\k\copies");
        assert!(place(copies, r"C:\k\copies\app-1a2b3c4d\fix").is_some());
        assert!(place(copies, r"c:\K\copies\app-1a2b3c4d\fix").is_some(), "as Windows compares paths");
        for no in [r"C:\k\copies", r"C:\k\copies\app", r"C:\k\copies\app\fix\src", r"C:\k\copies\app\..\..\x", r"C:\k\copies\app\x\..\fix", r"C:\k\copies\.tmp\x", r"C:\other\app\fix", r"copies\app\fix", r"C:\k\copies\app\fix\", "C:/k/copies/app/fix", ""] {
            assert!(place(copies, no).is_none(), "{no}");
        }
    }

    #[test]
    fn gits_refusals_name_their_files() {
        let paths = ["b.txt", "a b.txt", "new.txt", "img.png"].map(String::from);
        let err = "error: patch failed: a b.txt:3\nerror: a b.txt: patch does not apply\nerror: new.txt: already exists in working directory\nerror: cannot apply binary patch to 'img.png' without full index line\n";
        let TaskBrought::Conflict { files } = refused(&TaskOut { ok: false, out: Vec::new(), err: err.into() }, &paths) else { panic!() };
        assert_eq!(files, ["a b.txt", "img.png", "new.txt"]);
        assert_eq!(refused(&TaskOut { ok: false, out: Vec::new(), err: "fatal: disk full\n".into() }, &paths), TaskBrought::Failed { why: "disk full".into() });
    }

    /// 2026-12-29, must fail without the check: what another program wrote between the copies set aside and
    /// git's failure was deleted, or written over.
    #[test]
    fn putting_back_leaves_what_another_program_wrote_meanwhile() {
        let dir = tempfile::tempdir().unwrap();
        let (root, copies) = (dir.path().join("p"), dir.path().join("c"));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(copies.join(SCRATCH)).unwrap();
        let at = |p: &str| root.join(win(p));
        for p in ["same", "ours", "theirs", "deleted", "unsure"] {
            std::fs::write(at(p), "was").unwrap();
        }
        let scratch = Scratch::new(&copies).unwrap();
        let paths = ["same", "ours", "theirs", "deleted", "unsure", "new/ours", "new2/theirs"].map(String::from);
        let aside = Aside::take(&root, &paths, &scratch).unwrap();
        std::fs::create_dir(at("new")).unwrap();
        std::fs::create_dir(at("new2")).unwrap();
        for p in ["ours", "new/ours"] {
            std::fs::write(at(p), "git's").unwrap();
        }
        std::fs::remove_file(at("deleted")).unwrap();
        for p in ["theirs", "new2/theirs", "unsure"] {
            std::fs::write(at(p), "the user's").unwrap();
        }
        let ours = |p: &str| if p == "unsure" { None } else { Some(std::fs::read(at(p)).unwrap() == b"git's") };
        let (left, others) = aside.put_back(&ours);
        let name = |v: &[String]| v.iter().map(|p| Path::new(p).strip_prefix(&root).unwrap().display().to_string()).collect::<Vec<_>>();
        assert_eq!((name(&left), name(&others)), (vec!["unsure".to_owned()], vec![r"new2\theirs".to_owned(), "theirs".into()]));
        for (p, holds) in [("same", "was"), ("ours", "was"), ("deleted", "was"), ("theirs", "the user's"), ("new2/theirs", "the user's"), ("unsure", "the user's")] {
            assert_eq!(std::fs::read_to_string(at(p)).unwrap(), holds, "{p}");
        }
        assert!(!at("new").exists(), "git's own new file and folder went");
    }
}
