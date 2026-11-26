//! Scratch repositories for the review's git tests, under `%TEMP%\kaava-repo-safety\cargo` with the
//! repo-safety harness's guards (scripts/repo-safety/rs_common.py): the root must not be inside a
//! git repository, nor overlap `%TEMP%\kaava-test` or `%LOCALAPPDATA%\Kaava`; the test's own git
//! (to build the repositories) runs only inside the root, with a scratch global config and no
//! housekeeping; and each repository is a fresh folder, deleted when the test ends (no junctions
//! are ever made in one). Kaava's own reads go through `git.rs`, as they always do.
#![allow(dead_code)]

use std::{
    collections::BTreeMap,
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, SystemTime},
};

/// The scratch root, checked.
pub fn root() -> PathBuf {
    let temp = std::env::temp_dir();
    let root = temp.join("kaava-repo-safety").join("cargo");
    let fold = |p: &Path| p.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_lowercase();
    let r = fold(&root);
    let mut forbidden = vec![fold(&temp.join("kaava-test"))];
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        forbidden.push(fold(&Path::new(&local).join("Kaava")));
    }
    for f in &forbidden {
        assert!(!(r == *f || r.starts_with(&format!("{f}\\")) || f.starts_with(&format!("{r}\\"))), "the scratch root {r} overlaps {f}");
    }
    for a in root.ancestors() {
        assert!(!a.join(".git").exists(), "the scratch root {} is inside a git repository ({})", root.display(), a.display());
    }
    std::fs::create_dir_all(&root).unwrap();
    root
}

/// One scratch repository (deleted on drop), and the test's git config.
pub struct Repo {
    dir: tempfile::TempDir,
    pub path: PathBuf,
}

impl Repo {
    /// A new repository on `main` with `files` (path, contents), committed.
    pub fn new(files: &[(&str, &[u8])]) -> Self {
        let dir = tempfile::Builder::new().prefix("review-").tempdir_in(root()).unwrap();
        std::fs::write(dir.path().join("gitconfig"), "[core]\n\tlongpaths = true\n[init]\n\tdefaultBranch = main\n").unwrap();
        let path = dir.path().join("repo");
        std::fs::create_dir(&path).unwrap();
        let r = Self { dir, path };
        r.git(&["init", "-q", "-b", "main"]);
        for (p, b) in files {
            r.write(p, b);
        }
        r.git(&["add", "-A"]);
        r.git(&["commit", "-q", "-m", "first"]);
        r
    }

    /// The test's own git, in `self.path` (only ever inside the scratch root).
    pub fn git(&self, args: &[&str]) -> String {
        self.git_in(&self.path, args)
    }

    pub fn git_in(&self, at: &Path, args: &[&str]) -> String {
        assert!(at.starts_with(root()), "git outside the scratch root: {}", at.display());
        let exe = kaava_supervisor::git::git_exe().expect("git is installed");
        let out = Command::new(exe)
            .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false", "-c", "gc.auto=0", "-c", "maintenance.auto=false"])
            .arg("-C")
            .arg(at)
            .args(args)
            .env("GIT_CONFIG_GLOBAL", self.dir.path().join("gitconfig"))
            .env("GIT_TERMINAL_PROMPT", "0")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(out.status.success() || args[0] == "merge", "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    /// A linked worktree at `<scratch>/<name>` on a new branch `name`.
    pub fn worktree(&self, name: &str) -> PathBuf {
        let wt = self.dir.path().join(name);
        self.git(&["worktree", "add", "-q", "-b", name, &wt.to_string_lossy()]);
        wt
    }

    pub fn head(&self) -> String {
        self.head_of(&self.path)
    }

    pub fn head_of(&self, at: &Path) -> String {
        self.git_in(at, &["rev-parse", "HEAD"]).trim().to_owned()
    }

    pub fn write(&self, rel: &str, bytes: &[u8]) {
        let p = self.path.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, bytes).unwrap();
    }

    /// Commits everything, line endings as written (`core.autocrlf=false`).
    pub fn commit_raw(&self, msg: &str) {
        self.git(&["-c", "core.autocrlf=false", "-c", "core.safecrlf=false", "add", "-A"]);
        self.git(&["commit", "-q", "-m", msg]);
    }

    pub fn commit(&self, msg: &str) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "-m", msg]);
    }

    /// Makes the index stale (S1p's trap): each file's time moved on, its bytes the same.
    pub fn touch(&self, rels: &[&str]) {
        let later = SystemTime::now() + Duration::from_secs(5);
        for r in rels {
            let f = std::fs::File::options().append(true).open(self.path.join(r)).unwrap();
            f.set_modified(later).unwrap();
        }
    }

    pub fn git_dir(&self) -> PathBuf {
        self.path.join(".git")
    }
}

/// Every entry under `dir` (files and folders): its size, its write time and, for a file, a hash
/// of its bytes. A created-and-deleted lock shows in its folder's time.
pub fn snapshot(dir: &Path) -> BTreeMap<PathBuf, (u64, Option<SystemTime>, u64)> {
    let mut out = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            let p = e.path();
            let m = std::fs::symlink_metadata(&p).unwrap();
            let h = if m.is_file() {
                let mut s = DefaultHasher::new();
                std::fs::read(&p).unwrap().hash(&mut s);
                s.finish()
            } else {
                stack.push(p.clone());
                0
            };
            out.insert(p.strip_prefix(dir).unwrap().to_path_buf(), (m.len(), m.modified().ok(), h));
        }
    }
    let m = std::fs::symlink_metadata(dir).unwrap();
    out.insert(PathBuf::new(), (0, m.modified().ok(), 0));
    out
}

/// What changed between two snapshots.
pub fn changes(a: &BTreeMap<PathBuf, (u64, Option<SystemTime>, u64)>, b: &BTreeMap<PathBuf, (u64, Option<SystemTime>, u64)>) -> Vec<String> {
    let mut out = Vec::new();
    for (k, v) in a {
        match b.get(k) {
            None => out.push(format!("removed {}", k.display())),
            Some(w) if w != v => out.push(format!("changed {}", k.display())),
            _ => {}
        }
    }
    out.extend(b.keys().filter(|k| !a.contains_key(*k)).map(|k| format!("added {}", k.display())));
    out
}
