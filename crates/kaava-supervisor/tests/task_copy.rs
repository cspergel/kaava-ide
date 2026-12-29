//! A task's own copy (src/task_copy.rs; kaava_ipc::task) with real git in scratch repositories: the copy
//! holds the project's files as they are, its changes come in whole or not at all, and only a copy
//! Kaava made is ever taken away. After each step the project's index bytes, its `HEAD` and the rest
//! of its git folder are compared with what they were.
mod scratch_git;

use std::{
    collections::BTreeMap,
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

use kaava_ipc::{MAX_TASK_DIFF, MAX_TASK_FILES, TaskBrought, TaskFileKind};
use kaava_supervisor::task_copy::{self, Ignored, Made};
use scratch_git::{Repo, changes, root, snapshot};

/// A repository, and a data folder of its own for the copies.
struct World {
    r: Repo,
    data: tempfile::TempDir,
}

impl World {
    /// `autocrlf`: the repository's own `core.autocrlf` (whatever this PC's git is set to).
    fn new(files: &[(&str, &[u8])], autocrlf: bool) -> Self {
        let r = Repo::new(&[(".keep", b"")]);
        r.git(&["config", "core.autocrlf", if autocrlf { "true" } else { "false" }]);
        for (p, b) in files {
            r.write(p, b);
        }
        r.git(&["add", "-A"]);
        r.git(&["commit", "-q", "-m", "files"]);
        World { r, data: tempfile::Builder::new().prefix("data-").tempdir_in(root()).unwrap() }
    }

    fn make(&self, text: &str) -> Made {
        task_copy::make(self.data.path(), &self.r.path, text).unwrap()
    }

    fn look(&self, m: &Made) -> kaava_ipc::TaskChanges {
        task_copy::look(self.data.path(), &m.task.copy, true).unwrap()
    }

    fn bring(&self, m: &Made) -> TaskBrought {
        task_copy::bring(self.data.path(), &m.task.copy, &self.look(m).tree)
    }

    fn remove(&self, copy: &str, lose: bool) -> Result<(), task_copy::Kept> {
        task_copy::remove(self.data.path(), copy, lose, Vec::new)
    }

    fn read(&self, rel: &str) -> Vec<u8> {
        std::fs::read(self.r.path.join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
    }

    /// The project's git folder without what a copy may add to it: objects, the copy's own folder, the
    /// `kaava/` branches, the ref that keeps its base. (Folder times: only of what is left.)
    fn git_state(&self) -> BTreeMap<PathBuf, (u64, Option<std::time::SystemTime>, u64)> {
        let ours = |p: &Path| {
            let s = p.to_string_lossy().replace('\\', "/");
            s.is_empty() || ["objects", "worktrees", "refs", "refs/heads", "logs/refs/heads"].contains(&s.as_str()) || ["objects/", "refs/kaava", "worktrees/", "refs/heads/kaava", "logs/refs/heads/kaava"].iter().any(|o| s.starts_with(o))
        };
        snapshot(&self.r.git_dir()).into_iter().filter(|(p, _)| !ours(p)).collect()
    }

    /// Every project file but the git folder's.
    fn files(&self) -> BTreeMap<PathBuf, (u64, Option<std::time::SystemTime>, u64)> {
        snapshot(&self.r.path).into_iter().filter(|(p, _)| !p.starts_with(".git") && !p.as_os_str().is_empty()).collect()
    }

    fn branches(&self) -> String {
        self.r.git(&["for-each-ref", "--format=%(refname:short)", "refs/heads"]).split_whitespace().collect::<Vec<_>>().join(" ")
    }
}

fn put(m: &Made, rel: &str, bytes: &[u8]) {
    let p = Path::new(&m.task.copy).join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, bytes).unwrap();
}

fn lines(n: usize, end: &str) -> String {
    (1..=n).map(|i| format!("line {i}{end}")).collect()
}

fn unchanged<V: PartialEq>(what: &str, a: &BTreeMap<PathBuf, V>, b: &BTreeMap<PathBuf, V>) {
    let diff: Vec<_> = a.keys().chain(b.keys()).filter(|k| a.get(*k) != b.get(*k)).collect();
    assert!(diff.is_empty(), "{what} changed: {diff:?}");
}

#[test]
fn a_copy_holds_the_projects_files_as_they_are_and_touches_nothing_of_it() {
    let w = World::new(&[(".gitignore", b"*.log\nout/\n"), ("a.txt", b"one\ntwo\n"), ("gone.txt", b"bye\n"), ("staged.txt", b"old\n"), ("sub/b.txt", b"b\n")], false);
    w.r.write("a.txt", b"one\nTWO\n");
    std::fs::remove_file(w.r.path.join("gone.txt")).unwrap();
    w.r.write("staged.txt", b"staged\n");
    w.r.write("forced.log", b"held though ignored\n");
    w.r.git(&["add", "staged.txt"]);
    w.r.git(&["add", "-f", "forced.log"]);
    w.r.write("staged.txt", b"then edited\n");
    w.r.write("new \u{43f}\u{440}\u{438}\u{432}\u{435}\u{442} file.txt", b"untracked\n");
    w.r.write("bin.dat", &[0, 159, 146, 150, 0, 13, 10]);
    w.r.write("noise.log", b"ignored\n");
    w.r.write("out/x.txt", b"ignored\n");
    w.r.write("big.bin", &vec![7u8; (5 << 20) + 1]);
    w.r.write("fits.bin", &vec![7u8; 5 << 20]);
    let (git, files) = (w.git_state(), w.files());

    let m = w.make("Fix the Lint! Then \"stop\".");
    unchanged("the project's git folder (index, HEAD, config…)", &git, &w.git_state());
    unchanged("the project", &files, &w.files());
    assert_eq!(m.task.branch, "kaava/fix-the-lint-then-stop");
    assert_eq!(m.task.from, w.r.path.to_string_lossy());
    assert_eq!(m.task.left_out, ["big.bin"]);
    let copy = Path::new(&m.task.copy);
    assert!(copy.starts_with(std::fs::canonicalize(w.data.path()).unwrap().to_string_lossy().trim_start_matches(r"\\?\")), "{}", copy.display());

    // The same files, byte for byte, but the ignored and the large.
    let strip = |s: BTreeMap<PathBuf, (u64, Option<std::time::SystemTime>, u64)>| -> BTreeMap<PathBuf, (u64, u64)> { s.into_iter().filter(|(p, v)| v.2 != 0 && !p.starts_with(".git")).map(|(p, v)| (p, (v.0, v.2))).collect() };
    let mut want = strip(files);
    for left in ["noise.log", "out/x.txt", "big.bin"] {
        assert!(want.remove(Path::new(left)).is_some());
    }
    assert_eq!(strip(snapshot(copy)), want);
    assert_eq!(std::fs::read(copy.join("staged.txt")).unwrap(), b"then edited\n");

    // Uncommitted there too, on its own branch at the same commit; nothing yet to bring.
    assert_eq!(w.r.head_of(copy), w.r.head());
    let status = w.r.git_in(copy, &["-c", "core.quotePath=false", "status", "--porcelain"]);
    assert!(status.contains(" M a.txt") && status.contains(" D gone.txt") && status.contains("?? fits.bin"), "{status}");
    let l = w.look(&m);
    assert_eq!((l.files.len(), l.added, l.removed, l.diff.as_deref()), (0, 0, 0, Some("")));
    assert_eq!(w.bring(&m), TaskBrought::Done { files: 0 });
    unchanged("the project", &w.files(), &w.files());
}

/// Every kind of change, over a project with changes of its own, `core.autocrlf=true` and CRLF files;
/// partly committed in the copy, partly not; then a second round that holds only what is new.
#[test]
fn the_changes_come_in_whole_beside_the_users_own() {
    let crlf = lines(30, "\r\n");
    let w = World::new(
        &[("crlf.txt", crlf.as_bytes()), ("mine.txt", b"mine\r\n"), ("dead/only.txt", b"to delete\r\n"), ("old name.txt", lines(20, "\r\n").as_bytes()), ("img.png", &[0, 1, 2, 3, 0, 255]), ("both.txt", lines(40, "\r\n").as_bytes())],
        true,
    );
    let m = w.make("everything");
    let copy = PathBuf::from(&m.task.copy);
    assert_eq!(std::fs::read(copy.join("crlf.txt")).unwrap(), crlf.as_bytes(), "checked out as the project has it");
    put(&m, "crlf.txt", crlf.replace("line 9\r\n", "line nine\r\nand a half\r\n").as_bytes());
    put(&m, "both.txt", lines(40, "\r\n").replace("line 35\r\n", "agent's\r\n").as_bytes());
    std::fs::remove_file(copy.join("dead/only.txt")).unwrap();
    std::fs::rename(copy.join("old name.txt"), copy.join("new \u{e9}t\u{e9}.txt")).unwrap();
    w.r.git_in(&copy, &["add", "-A"]);
    w.r.git_in(&copy, &["commit", "-q", "-m", "the agent's"]);
    put(&m, "img.png", &[0, 9, 9, 9, 0, 13, 10, 7]);
    put(&m, "deep/er/new.txt", b"new\r\n");
    put(&m, "deep/bin.dat", &[0, 13, 10, 0]);
    // Meanwhile, the user's own: another file, another part of one of these, a new one.
    w.r.write("mine.txt", b"mine, edited\r\n");
    w.r.write("both.txt", lines(40, "\r\n").replace("line 3\r\n", "user's\r\n").as_bytes());
    w.r.write("notes.txt", b"user's new\r\n");
    let git = w.git_state();

    let l = w.look(&m);
    let seen: Vec<(&str, Option<&str>, TaskFileKind)> = l.files.iter().map(|f| (f.path.as_str(), f.old_path.as_deref(), f.kind)).collect();
    use TaskFileKind::*;
    assert_eq!(
        seen,
        [("both.txt", None, Changed), ("crlf.txt", None, Changed), ("dead/only.txt", None, Deleted), ("deep/bin.dat", None, New), ("deep/er/new.txt", None, New), ("img.png", None, Changed), ("new \u{e9}t\u{e9}.txt", Some("old name.txt"), Renamed)]
    );
    assert_eq!((l.files[1].added, l.files[1].removed, l.files[5].added), (Some(2), Some(1), None));
    assert_eq!((l.added, l.removed), (4, 3));
    let diff = l.diff.as_deref().unwrap();
    assert!(diff.contains("+line nine") && diff.contains("rename to new \u{e9}t\u{e9}.txt") && diff.contains("Binary files a/img.png"), "{diff}");
    unchanged("the project's git folder", &git, &w.git_state());

    assert_eq!(w.bring(&m), TaskBrought::Done { files: 7 });
    assert_eq!(w.read("crlf.txt"), crlf.replace("line 9\r\n", "line nine\r\nand a half\r\n").as_bytes());
    assert_eq!(w.read("both.txt"), lines(40, "\r\n").replace("line 3\r\n", "user's\r\n").replace("line 35\r\n", "agent's\r\n").as_bytes(), "both changes, in one file");
    assert_eq!(w.read("img.png"), [0, 9, 9, 9, 0, 13, 10, 7]);
    assert_eq!(w.read("deep/bin.dat"), [0, 13, 10, 0]);
    assert_eq!(w.read("deep/er/new.txt"), b"new\r\n");
    assert_eq!(w.read("new \u{e9}t\u{e9}.txt"), lines(20, "\r\n").as_bytes());
    assert!(!w.r.path.join("old name.txt").exists() && !w.r.path.join("dead").exists());
    assert_eq!((w.read("mine.txt"), w.read("notes.txt")), (b"mine, edited\r\n".to_vec(), b"user's new\r\n".to_vec()));
    unchanged("the project's index, HEAD and the rest (nothing staged, nothing committed)", &git, &w.git_state());

    // Only what is new since.
    assert!(w.look(&m).files.is_empty());
    put(&m, "crlf.txt", crlf.replace("line 9\r\n", "line nine\r\nand a half\r\n").replace("line 20\r\n", "twenty\r\n").as_bytes());
    let l = w.look(&m);
    assert_eq!((l.files.len(), l.added, l.removed), (1, 1, 1));
    assert_eq!(w.bring(&m), TaskBrought::Done { files: 1 });
    assert!(String::from_utf8(w.read("crlf.txt")).unwrap().contains("line nine\r\nand a half\r\nline 10\r\n"));
    assert!(String::from_utf8(w.read("crlf.txt")).unwrap().contains("line 19\r\ntwenty\r\nline 21\r\n"));
    assert_eq!(w.remove(&m.task.copy, false), Ok(()));
}

#[test]
fn a_conflict_changes_nothing_at_all_and_names_its_files() {
    let w = World::new(&[("a b.txt", b"one\ntwo\nthree\n"), ("fine.txt", b"fine\n"), ("gone.txt", b"g\n"), ("bin.dat", &[0, 1])], false);
    let m = w.make("clash");
    put(&m, "a b.txt", b"one\nAGENT\nthree\n");
    put(&m, "fine.txt", b"changed\n");
    put(&m, "gone.txt", b"agent\n");
    put(&m, "bin.dat", &[0, 2]);
    put(&m, "new.txt", b"agent's\n");
    put(&m, "aaa/first.txt", b"would be written first\n");
    w.r.write("a b.txt", b"one\nUSER\nthree\n");
    w.r.write("bin.dat", &[0, 3]);
    w.r.write("new.txt", b"user's\n");
    std::fs::remove_file(w.r.path.join("gone.txt")).unwrap();
    let (git, files) = (w.git_state(), w.files());
    assert_eq!(w.bring(&m), TaskBrought::Conflict { files: ["a b.txt", "bin.dat", "gone.txt", "new.txt"].map(String::from).to_vec() });
    unchanged("the project's files", &files, &w.files());
    unchanged("the project's git folder", &git, &w.git_state());
    assert_eq!(w.look(&m).files.len(), 6, "still to bring");
    // The user settles it: then all of it comes.
    w.r.write("a b.txt", b"one\ntwo\nthree\n");
    w.r.write("bin.dat", &[0, 1]);
    w.r.write("gone.txt", b"g\n");
    std::fs::remove_file(w.r.path.join("new.txt")).unwrap();
    assert_eq!(w.bring(&m), TaskBrought::Done { files: 6 });
    assert_eq!((w.read("a b.txt"), w.read("aaa/first.txt")), (b"one\nAGENT\nthree\n".to_vec(), b"would be written first\n".to_vec()));
}

/// A file both changed to the same (or both deleted, both made) is no conflict, ignored or not.
#[test]
fn the_same_change_on_both_sides_is_no_conflict() {
    let w = World::new(&[(".gitignore", b"*.log\n"), ("same.txt", b"a\nb\n"), ("dead.txt", b"x\n"), ("other.txt", b"o\n")], true);
    let m = w.make("same");
    put(&m, "same.txt", b"a\nB\n");
    put(&m, "made.txt", b"made\n");
    put(&m, "other.txt", b"changed\n");
    std::fs::remove_file(Path::new(&m.task.copy).join("dead.txt")).unwrap();
    w.r.write("same.txt", b"a\r\nB\r\n");
    w.r.write("made.txt", b"made\n");
    std::fs::remove_file(w.r.path.join("dead.txt")).unwrap();
    assert_eq!(w.bring(&m), TaskBrought::Done { files: 4 });
    assert_eq!((w.read("same.txt"), w.read("made.txt")), (b"a\r\nB\r\n".to_vec(), b"made\n".to_vec()), "left as they were");
    assert_eq!(w.read("other.txt"), b"changed\r\n");
    assert!(w.look(&m).files.is_empty());
}

#[test]
fn only_what_the_user_saw_is_brought() {
    let w = World::new(&[("a.txt", b"a\n")], false);
    let m = w.make("seen");
    put(&m, "a.txt", b"b\n");
    let seen = w.look(&m).tree;
    put(&m, "a.txt", b"c\n");
    assert_eq!(task_copy::bring(w.data.path(), &m.task.copy, &seen), TaskBrought::Changed);
    assert_eq!(task_copy::bring(w.data.path(), &m.task.copy, "nonsense"), TaskBrought::Changed);
    assert_eq!(w.read("a.txt"), b"a\n");
}

/// A file another program holds: open for itself alone it is found first; one that only can't be
/// deleted stops git half way, and what git had changed by then is put back.
#[test]
fn a_file_held_open_leaves_the_project_as_it_was() {
    let w = World::new(&[("a.txt", b"a\n"), ("m.txt", b"m\n"), ("z.txt", b"z\n")], false);
    let m = w.make("held");
    put(&m, "a.txt", b"A\n");
    std::fs::remove_file(Path::new(&m.task.copy).join("m.txt")).unwrap();
    put(&m, "b/new.txt", b"new\n");
    put(&m, "z.txt", b"Z\n");
    let git = w.git_state();
    let contents = |w: &World| -> BTreeMap<PathBuf, u64> { w.files().into_iter().map(|(p, v)| (p, v.2)).collect() };
    let before = contents(&w);
    const READ: u32 = 1;
    const WRITE: u32 = 2;
    for share in [READ, READ | WRITE] {
        let held = std::fs::OpenOptions::new().read(true).share_mode(share).open(w.r.path.join("z.txt")).unwrap();
        let TaskBrought::Failed { why } = w.bring(&m) else { panic!("brought with a file held ({share})") };
        assert!(why.contains("z.txt"), "{why}");
        assert_eq!(contents(&w), before, "share {share}: {why}");
        unchanged("the project's git folder", &git, &w.git_state());
        drop(held);
    }
    assert_eq!(w.bring(&m), TaskBrought::Done { files: 4 });
    assert_eq!((w.read("a.txt"), w.read("z.txt")), (b"A\n".to_vec(), b"Z\n".to_vec()));
}

#[test]
fn a_look_is_bounded_and_survives_gits_housekeeping() {
    let w = World::new(&[("a.txt", b"a\n"), (".gitignore", b"*.log\n")], false);
    w.r.write("a.txt", b"uncommitted\n");
    let m = w.make("bounded");
    assert!(w.look(&m).files.is_empty());
    // The base is no commit's, and no file is left to make it from again: git's cleaning must not take it.
    put(&m, "a.txt", b"the agent's\n");
    w.r.git(&["gc", "-q", "--prune=now"]);
    // Nor does what keeps it get in the user's way.
    assert_eq!(w.r.git(&["log", "--all", "--format=%s"]), "files\nfirst\n");
    w.r.git(&["fsck", "--strict"]);
    let l = w.look(&m);
    assert!(l.diff.as_deref().unwrap().contains("-uncommitted\n+the agent's\n"), "{l:?}");
    assert_eq!(w.bring(&m), TaskBrought::Done { files: 1 });
    w.r.git(&["gc", "-q", "--prune=now"]);
    for i in 0..MAX_TASK_FILES + 5 {
        put(&m, &format!("n/{i:03}.txt"), format!("{}\n", "\u{e9}".repeat(1000)).as_bytes());
    }
    put(&m, "latin.txt", &[0xe9, 0xe8, b'\n']);
    put(&m, "x.log", b"ignored\n");
    let l = w.look(&m);
    assert_eq!((l.files.len(), l.more, l.added), (MAX_TASK_FILES, 6, 206));
    let d = l.diff.unwrap();
    assert!(l.diff_cut && d.len() <= MAX_TASK_DIFF && d.len() > MAX_TASK_DIFF - 4096 && d.ends_with('\n'), "{}", d.len());
    assert!(task_copy::look(w.data.path(), &m.task.copy, false).unwrap().diff.is_none());

    // One of a name git can't hold, one too large to bring in: said, not left out in silence; and not
    // thrown away unasked.
    put(&m, "aux.d/keep.txt", b"k\n");
    let e = task_copy::look(w.data.path(), &m.task.copy, false).unwrap_err();
    assert!(e.why.contains("aux.d/keep.txt") && !e.gone, "{e:?}");
    assert!(w.remove(&m.task.copy, false).unwrap_err().unbrought);
    std::fs::remove_dir_all(Path::new(&m.task.copy).join("aux.d")).unwrap();
    let f = std::fs::File::create(Path::new(&m.task.copy).join("huge.bin")).unwrap();
    f.set_len(task_copy::MAX_MADE + 1).unwrap();
    drop(f);
    let e = task_copy::look(w.data.path(), &m.task.copy, false).unwrap_err();
    assert!(e.why.contains("huge.bin") && !e.gone, "{e:?}");
    assert!(w.remove(&m.task.copy, false).unwrap_err().unbrought);
}

#[test]
fn a_copy_goes_only_when_nothing_is_lost_and_nobody_is_in_it() {
    let w = World::new(&[("a.txt", b"a\n")], false);
    let m = w.make("one");
    let copy = PathBuf::from(&m.task.copy);
    put(&m, "a.txt", b"b\n");
    let k = w.remove(&m.task.copy, false).unwrap_err();
    assert!(k.unbrought && copy.join("a.txt").exists(), "{k:?}");
    let busy = || vec![("S01 · Codex CLI".to_owned(), copy.join("sub").to_string_lossy().to_uppercase())];
    let k = task_copy::remove(w.data.path(), &m.task.copy, true, busy).unwrap_err();
    assert!(!k.unbrought && k.why.contains("S01") && copy.join("a.txt").exists(), "{k:?}");
    // A folder beside it whose name starts the same is not in it.
    let beside = || vec![("S02".to_owned(), format!("{}-2", copy.display()))];
    // Links in the copy go; what they lead to stays. Read-only files go too.
    let outside = w.data.path().join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("precious.txt"), "p").unwrap();
    junction(&copy.join("linked"), &outside);
    put(&m, "ro.txt", b"r\n");
    let mut p = std::fs::metadata(copy.join("ro.txt")).unwrap().permissions();
    p.set_readonly(true);
    std::fs::set_permissions(copy.join("ro.txt"), p).unwrap();
    let git = w.git_state();
    assert_eq!(task_copy::remove(w.data.path(), &m.task.copy, true, beside), Ok(()));
    assert!(!copy.exists() && !copy.parent().unwrap().exists());
    assert_eq!(std::fs::read(outside.join("precious.txt")).unwrap(), b"p");
    assert_eq!(std::fs::read_dir(w.data.path().join("copies").join(".tmp")).unwrap().count(), 0, "nothing left aside");
    assert_eq!(w.r.git(&["for-each-ref", "--format=%(refname)"]).trim(), "refs/heads/main", "its branch had no commit of its own; nothing else is left");
    assert_eq!(w.r.git(&["worktree", "list"]).lines().count(), 1);
    unchanged("the project's git folder", &git, &w.git_state());
    assert_eq!(w.read("a.txt"), b"a\n");
    // Gone already: nothing to do.
    assert_eq!(w.remove(&m.task.copy, false), Ok(()));
    assert!(task_copy::look(w.data.path(), &m.task.copy, false).unwrap_err().gone);

    // Its own commits keep the branch.
    let m = w.make("one");
    put(&m, "a.txt", b"c\n");
    w.r.git_in(Path::new(&m.task.copy), &["commit", "-qam", "the agent's"]);
    assert_eq!(w.remove(&m.task.copy, true), Ok(()));
    assert_eq!(w.branches(), "kaava/one main");
    // And its name is not used again.
    assert_eq!(w.make("one").task.branch, "kaava/one-2");
}

/// Held open by a program: nothing of it is lost.
#[test]
fn a_copy_a_program_holds_stays_whole() {
    let w = World::new(&[("a.txt", b"a\n")], false);
    let m = w.make("busy");
    let held = std::fs::OpenOptions::new().read(true).share_mode(1).open(Path::new(&m.task.copy).join("a.txt")).unwrap();
    let k = w.remove(&m.task.copy, false).unwrap_err();
    assert!(!k.unbrought && k.why.contains("still has it open"), "{k:?}");
    assert!(w.look(&m).files.is_empty(), "still a working copy");
    drop(held);
    assert_eq!(w.remove(&m.task.copy, false), Ok(()));
}

fn junction(at: &Path, to: &Path) {
    let out = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(at).arg(to).output().unwrap();
    assert!(out.status.success() && std::fs::read_dir(at).is_ok(), "{}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn a_folder_kaava_did_not_make_is_never_touched() {
    let w = World::new(&[("a.txt", b"a\n")], false);
    let m = w.make("real");
    let copy = PathBuf::from(&m.task.copy);
    let home = copy.parent().unwrap();
    let refused = |at: &Path| {
        let name = at.to_string_lossy().into_owned();
        for lose in [false, true] {
            let k = w.remove(&name, lose).expect_err(&name);
            assert!(!k.unbrought, "{name}: {k:?}");
        }
        assert!(task_copy::look(w.data.path(), &name, false).is_err(), "{name}");
        assert!(matches!(task_copy::bring(w.data.path(), &name, &"a".repeat(40)), TaskBrought::Failed { .. }), "{name}");
        assert!(at.join("a.txt").exists(), "{name}");
    };
    // The project; the user's own worktree; a plain folder where copies are; the copies' own folder.
    refused(&w.r.path);
    let theirs = w.r.worktree("theirs");
    refused(&theirs);
    let stray = home.join("stray");
    std::fs::create_dir(&stray).unwrap();
    std::fs::write(stray.join("a.txt"), "x").unwrap();
    refused(&stray);
    assert!(w.remove(&home.to_string_lossy(), true).is_err());
    // A way round to a real copy, or a link in a copy's place.
    refused(&home.join("x").join("..").join("real"));
    let link = home.join("link");
    junction(&link, &theirs);
    refused(&link);
    std::fs::remove_dir(&link).unwrap();
    junction(&link, &copy);
    refused(&link);
    std::fs::remove_dir(&link).unwrap();
    // The user's worktree at a copy's place, with no record.
    let own = home.join("own");
    w.r.git(&["worktree", "add", "-q", "-b", "own", &own.to_string_lossy()]);
    refused(&own);
    // Another copy's `.git` put in it: the record names the other.
    std::fs::copy(copy.join(".git"), stray.join(".git")).unwrap();
    refused(&stray);
    // The copy's `.git` rewritten to lead into a repository made inside it, record and all: refused,
    // so git never runs with that repository's settings.
    let real = std::fs::read_to_string(copy.join(".git")).unwrap();
    let git_dir = PathBuf::from(real.trim().strip_prefix("gitdir: ").unwrap());
    let evil = copy.join("evil").join("worktrees").join("real");
    std::fs::create_dir_all(&evil).unwrap();
    for f in ["HEAD", "index", "commondir", "gitdir", "kaava-task.json", "kaava-index"] {
        std::fs::copy(git_dir.join(f), evil.join(f)).unwrap();
    }
    std::fs::write(copy.join(".git"), format!("gitdir: {}", evil.display())).unwrap();
    refused(&copy);
    std::fs::write(copy.join(".git"), &real).unwrap();
    std::fs::remove_dir_all(copy.join("evil")).unwrap();
    assert_eq!(w.remove(&m.task.copy, false), Ok(()), "and as it was, it is ours");
    assert!(theirs.join("a.txt").exists() && own.join("a.txt").exists() && stray.join("a.txt").exists());
}

#[test]
fn what_no_copy_can_be_made_of_is_said_and_leaves_nothing() {
    let w = World::new(&[("a.txt", b"a\n")], false);
    let nothing = |at: &Path, says: &str| {
        let e = task_copy::make(w.data.path(), at, "a task").map(|m| m.task).unwrap_err();
        assert!(e.contains(says), "{e}");
        let left: Vec<_> = std::fs::read_dir(w.data.path().join("copies")).unwrap().flatten().map(|e| e.file_name()).filter(|n| n != ".tmp").collect();
        assert!(left.is_empty(), "{left:?}");
    };
    let plain = w.data.path().join("plain");
    std::fs::create_dir(&plain).unwrap();
    nothing(&plain, "isn't in a Git repository");
    nothing(&w.data.path().join("none"), "no folder");
    w.r.git_in(&plain, &["init", "-q"]);
    nothing(&plain, "no commit yet");
    // A merge with a conflict; then the conflict alone (a stash's), the merge's mark gone.
    w.r.git(&["checkout", "-q", "-b", "other"]);
    w.r.write("a.txt", b"other\n");
    w.r.commit("other");
    w.r.git(&["checkout", "-q", "main"]);
    w.r.write("a.txt", b"main\n");
    w.r.commit("main");
    w.r.git(&["merge", "-q", "other"]);
    nothing(&w.r.path, "a merge is under way");
    std::fs::remove_file(w.r.git_dir().join("MERGE_HEAD")).unwrap();
    nothing(&w.r.path, "unresolved merge conflict");
    w.r.git(&["reset", "-q", "--hard"]);
    // A submodule (as an index entry: nothing is cloned).
    w.r.git(&["update-index", "--add", "--cacheinfo", &format!("160000,{},vendored", w.r.head())]);
    nothing(&w.r.path, "submodule");
    w.r.git(&["reset", "-q", "--hard"]);
    // A branch in the way of `kaava/…`.
    w.r.git(&["branch", "kaava"]);
    nothing(&w.r.path, "a branch named kaava");
    w.r.git(&["branch", "-D", "kaava"]);
    assert_eq!(w.branches(), "main other");
    assert_eq!(w.r.git(&["worktree", "list"]).lines().count(), 1);
    // The agent not started: the copy goes again.
    let m = w.make("undone");
    task_copy::undo(&m);
    assert!(!Path::new(&m.task.copy).exists());
    assert_eq!(w.branches(), "main other");
    // From a copy: refused, by name.
    let m = w.make("first");
    let e = task_copy::make(w.data.path(), Path::new(&m.task.copy), "second").map(|m| m.task).unwrap_err();
    assert!(e.contains("already works in a task's copy"), "{e}");
}

/// No hook of the repository's runs, whatever is made, brought or removed; and no repository named by
/// this process's environment is used.
#[test]
fn no_hook_runs() {
    let w = World::new(&[("a.txt", b"a\n")], false);
    let hooks = w.r.git_dir().join("hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    let mark = w.data.path().join("hooked").to_string_lossy().replace('\\', "/");
    for h in ["post-checkout", "post-index-change", "reference-transaction", "pre-commit", "post-commit"] {
        std::fs::write(hooks.join(h), format!("#!/bin/sh\necho {h} >> '{mark}'\nexit 0\n")).unwrap();
    }
    let m = w.make("hooks");
    put(&m, "a.txt", b"b\n");
    assert_eq!(w.bring(&m), TaskBrought::Done { files: 1 });
    assert_eq!(w.remove(&m.task.copy, false), Ok(()));
    assert!(!Path::new(&mark).exists(), "{}", std::fs::read_to_string(&mark).unwrap_or_default());
    // Teeth: the test's own git runs them.
    w.r.git(&["checkout", "-q", "-b", "x"]);
    assert!(Path::new(&mark).exists(), "the hooks would not have run anyway");
}

/// From a folder in the project, the agent works in the same one; from a linked worktree, the copy is
/// that worktree's, and its changes go there.
#[test]
fn a_copy_is_of_the_worktree_and_the_folder_the_user_is_in() {
    let w = World::new(&[("a.txt", b"a\n"), ("src/deep/b.txt", b"b\n")], false);
    let wt = w.r.worktree("side");
    std::fs::write(wt.join("a.txt"), "side\n").unwrap();
    std::fs::create_dir_all(wt.join("empty/here")).unwrap();
    let m = task_copy::make(w.data.path(), &wt.join("src").join("deep"), "side work").unwrap();
    assert_eq!(Path::new(&m.task.from), wt);
    assert_eq!(m.work, Path::new(&m.task.copy).join("src").join("deep"));
    assert_eq!(std::fs::read(Path::new(&m.task.copy).join("a.txt")).unwrap(), b"side\n");
    put(&m, "a.txt", b"side, changed\n");
    assert_eq!(w.bring(&m), TaskBrought::Done { files: 1 });
    assert_eq!(std::fs::read(wt.join("a.txt")).unwrap(), b"side, changed\n");
    assert_eq!(w.read("a.txt"), b"a\n", "the main checkout is another project");
    // A folder git does not know is there for the agent too.
    let e = task_copy::make(w.data.path(), &wt.join("empty").join("here"), "side work").unwrap();
    assert!(e.work.is_dir() && e.work.ends_with("empty\\here"));
    assert_eq!(e.task.branch, "kaava/side-work-2");
    // Teeth for the comparisons above.
    assert!(!changes(&snapshot(&wt), &snapshot(&w.r.path)).is_empty());
}

/// A merge or a rebase under way in the project: its end (`rebase --abort` puts every file back as it
/// was) would take what was brought in with it, and the copy would think it was there.
#[test]
fn nothing_is_brought_into_a_rebase_or_a_merge() {
    let w = World::new(&[("a.txt", b"one\n"), ("b.txt", b"b\n")], false);
    let m = w.make("wait");
    put(&m, "b.txt", b"the agent's\n");
    w.r.git(&["checkout", "-q", "-b", "side"]);
    w.r.write("a.txt", b"side\n");
    w.r.commit("side");
    w.r.git(&["checkout", "-q", "main"]);
    w.r.write("a.txt", b"main\n");
    w.r.commit("main");
    let git = |args: &[&str]| std::process::Command::new("git").args(args).current_dir(&w.r.path).output().unwrap();
    for (start, abort, what) in [(["rebase", "side"], ["rebase", "--abort"], "a rebase"), (["merge", "side"], ["merge", "--abort"], "a merge")] {
        assert!(!git(&start).status.success(), "{what} that stops at a conflict");
        let TaskBrought::Failed { why } = w.bring(&m) else { panic!("brought into {what}") };
        assert!(why.contains(what) && why.contains("finish it"), "{why}");
        assert_eq!(w.read("b.txt"), b"b\n");
        assert!(git(&abort).status.success());
    }
    assert_eq!(w.look(&m).files.len(), 1, "still to bring");
    assert_eq!(w.bring(&m), TaskBrought::Done { files: 1 });
    assert_eq!(w.read("b.txt"), b"the agent's\n");
}

/// A file that became a folder, and a folder that became a file; and both put back when git stops half
/// way.
#[test]
fn a_folder_in_a_files_place_comes_in_or_nothing_does() {
    let w = World::new(&[("bar/x.txt", b"x\n"), ("bar/y.txt", b"y\n"), ("foo", b"one\n"), ("z.txt", b"z\n")], false);
    let m = w.make("shapes");
    let copy = Path::new(&m.task.copy);
    std::fs::remove_file(copy.join("foo")).unwrap();
    put(&m, "foo/in/side.txt", b"in\n");
    std::fs::remove_dir_all(copy.join("bar")).unwrap();
    put(&m, "bar", b"now a file\n");
    put(&m, "z.txt", b"Z\n");
    let contents = |w: &World| -> BTreeMap<PathBuf, u64> { w.files().into_iter().filter(|(_, v)| v.2 != 0).map(|(p, v)| (p, v.2)).collect() };
    let before = contents(&w);
    // It can be written but not deleted: git finds out when half is done.
    let held = std::fs::OpenOptions::new().read(true).share_mode(1 | 2).open(w.r.path.join("z.txt")).unwrap();
    let TaskBrought::Failed { why } = w.bring(&m) else { panic!("brought with a file held") };
    assert!(why.contains("as they were"), "{why}");
    assert_eq!(contents(&w), before);
    assert!(w.r.path.join("foo").is_file() && w.r.path.join("bar").is_dir());
    drop(held);
    // A file of the user's that git doesn't know, in the folder that is to go: kept, and nothing comes in.
    w.r.write("bar/mine.txt", b"mine\n");
    let before = contents(&w);
    assert!(matches!(w.bring(&m), TaskBrought::Failed { .. } | TaskBrought::Conflict { .. }));
    assert_eq!(contents(&w), before);
    std::fs::remove_file(w.r.path.join("bar/mine.txt")).unwrap();
    assert_eq!(w.bring(&m), TaskBrought::Done { files: 6 });
    assert_eq!((w.read("bar"), w.read("foo/in/side.txt"), w.read("z.txt")), (b"now a file\n".to_vec(), b"in\n".to_vec(), b"Z\n".to_vec()));
}

/// A repository of its own the agent made in the copy (a clone, a `git init`): git takes its files for
/// nobody's, so they were shown nowhere and went with the copy unasked.
#[test]
fn a_repository_made_in_the_copy_is_told_and_never_lost_unasked() {
    let w = World::new(&[("a.txt", b"one\n")], false);
    let m = w.make("nested");
    put(&m, "a.txt", b"two\n");
    put(&m, "tool/main.rs", b"fn main() {}\n");
    w.r.git_in(&Path::new(&m.task.copy).join("tool"), &["init", "-q"]);
    let e = task_copy::look(w.data.path(), &m.task.copy, false).unwrap_err();
    assert!(e.why.contains("tool") && e.why.contains("repository of its own") && !e.gone, "{e:?}");
    assert!(w.remove(&m.task.copy, false).unwrap_err().unbrought);
    assert!(Path::new(&m.task.copy).join("tool/main.rs").exists());
    // Claude Code's worktrees of its own agents don't stop the task; they are not thrown away either.
    std::fs::create_dir_all(Path::new(&m.task.copy).join(".claude/worktrees")).unwrap();
    std::fs::rename(Path::new(&m.task.copy).join("tool"), Path::new(&m.task.copy).join(".claude/worktrees/tool")).unwrap();
    assert_eq!(w.look(&m).files.len(), 1);
    assert_eq!(w.bring(&m), TaskBrought::Done { files: 1 });
    let k = w.remove(&m.task.copy, false).unwrap_err();
    assert!(k.unbrought && k.why.contains(".claude/worktrees"), "{k:?}");
    std::fs::rename(Path::new(&m.task.copy).join(".claude/worktrees/tool"), Path::new(&m.task.copy).join("tool")).unwrap();
    // Its `.git` gone, its files are files like any other.
    std::fs::remove_dir_all(Path::new(&m.task.copy).join("tool/.git")).unwrap();
    assert_eq!(w.bring(&m), TaskBrought::Done { files: 1 });
    assert_eq!(w.read("tool/main.rs"), b"fn main() {}\n");
}

/// The copy's record cut off or emptied (the PC lost power as it was written): the second one is read.
#[test]
fn a_damaged_record_loses_no_copy() {
    let w = World::new(&[("a.txt", b"one\n"), ("b.txt", b"b\n")], false);
    let m = w.make("record");
    let record = w.r.git_dir().join("worktrees").join("record").join("kaava-task.json");
    for (n, bad) in [&b""[..], &[0u8; 64], b"{ \"v\": 1, \"copy\": \"C:"].into_iter().enumerate() {
        std::fs::write(&record, bad).unwrap();
        std::fs::write(record.with_file_name("kaava-index"), bad).unwrap();
        put(&m, "a.txt", format!("round {n}\n").as_bytes());
        assert_eq!(w.look(&m).files.len(), 1, "only what is new");
        assert_eq!(w.bring(&m), TaskBrought::Done { files: 1 });
        assert_eq!(w.read("a.txt"), format!("round {n}\n").as_bytes());
    }
    std::fs::write(&record, b"").unwrap();
    assert_eq!(w.remove(&m.task.copy, false), Ok(()));
}

/// The agent took the copy's `.git` away: its files are there, so it is not "gone", and it says where.
#[test]
fn a_copy_that_cannot_be_read_is_not_called_gone() {
    let w = World::new(&[("a.txt", b"one\n")], false);
    let m = w.make("dot");
    put(&m, "a.txt", b"two\n");
    std::fs::remove_file(Path::new(&m.task.copy).join(".git")).unwrap();
    let e = task_copy::look(w.data.path(), &m.task.copy, false).unwrap_err();
    assert!(!e.gone && e.why.contains(&m.task.copy), "{e:?}");
    let k = w.remove(&m.task.copy, true).unwrap_err();
    assert!(k.why.contains(&m.task.copy), "{k:?}");
    std::fs::remove_dir_all(&m.task.copy).unwrap();
    assert!(task_copy::look(w.data.path(), &m.task.copy, false).unwrap_err().gone);
}

/// 2026-12-28: files git ignores go with a copy that is removed, and nothing said so.
#[test]
fn the_ignored_files_an_agent_made_are_named_and_what_builds_make_is_not() {
    let w = World::new(&[(".gitignore", b".env\ndata/\nnode_modules/\ntarget\n*.log\n*.db\nkept.cfg\n"), ("a.txt", b"a\n")], false);
    // The project holds one though it ignores it, and has others of its own, which no copy gets.
    w.r.write("kept.cfg", b"1");
    w.r.git(&["add", "-f", "kept.cfg"]);
    w.r.write(".env", b"the project's");
    let m = w.make("Try it");
    let ignored = || task_copy::ignored(w.data.path(), &m.task.copy);
    assert_eq!(ignored(), Ignored::default());
    for p in ["node_modules/x/index.js", "target/debug/a.exe", "run.log", "src/node_modules/y.db"] {
        put(&m, p, b"x");
    }
    assert_eq!(ignored(), Ignored::default(), "every build makes them");
    for p in [".env", "data/a.csv", "data/b.csv", "src/local.db", "z.db"] {
        put(&m, p, b"x");
    }
    assert_eq!(ignored(), Ignored { files: [".env", "data/", "src/"].map(String::from).to_vec(), more: 1, unknown: false });
    assert!(w.look(&m).files.is_empty(), "none is a change");
    // 2026-12-29, must fail: it went unasked, whatever the look before had told.
    let k = w.remove(&m.task.copy, false).unwrap_err();
    assert!(k.unbrought && k.why.contains(".env, data/, src/ and 1 more"), "{k:?}");
    assert!(Path::new(&m.task.copy).join("data/a.csv").exists());
    // Git can't say: not told as nothing, and not taken away as nothing.
    let index = PathBuf::from(w.r.git_in(Path::new(&m.task.copy), &["rev-parse", "--absolute-git-dir"]).trim()).join("kaava-index");
    std::fs::write(&index, b"no index").unwrap();
    assert_eq!(ignored(), Ignored { unknown: true, ..Ignored::default() });
    let k = w.remove(&m.task.copy, false).unwrap_err();
    assert!(k.unbrought && k.why.contains("couldn't say"), "{k:?}");
    w.remove(&m.task.copy, true).unwrap();
    assert!(ignored().unknown);
}

/// 2026-12-29, must fail: work staged in the copy and in none of its files (staged, then the file put
/// back) went with it unasked. What the base or a commit has too is no such work.
#[test]
fn work_that_is_only_staged_is_never_lost_unasked() {
    let w = World::new(&[("a.txt", b"a\n"), ("b.txt", b"b\n")], false);
    w.r.write("b.txt", b"uncommitted\n");
    let m = w.make("staged");
    let copy = Path::new(&m.task.copy);
    put(&m, "a.txt", b"staged work\n");
    w.r.git_in(copy, &["add", "a.txt", "b.txt"]);
    put(&m, "a.txt", b"a\n");
    assert!(w.look(&m).files.is_empty(), "no file of it changed");
    let k = w.remove(&m.task.copy, false).unwrap_err();
    assert!(k.unbrought && k.why.contains("a.txt") && !k.why.contains("b.txt"), "{k:?}");
    // Committed: its branch keeps it, and stays.
    w.r.git_in(copy, &["commit", "-qm", "kept"]);
    assert_eq!(w.remove(&m.task.copy, false), Ok(()));
    assert!(w.branches().contains("kaava/staged"));
    // Staged and brought in: nothing is lost.
    let m = w.make("brought");
    put(&m, "a.txt", b"A\n");
    w.r.git_in(Path::new(&m.task.copy), &["add", "a.txt"]);
    assert_eq!(w.bring(&m), TaskBrought::Done { files: 1 });
    assert_eq!(w.remove(&m.task.copy, false), Ok(()));
}

/// 2026-12-28, must fail: a supervisor killed as it made a copy left it there for good, with its branch.
#[test]
fn a_copy_half_made_goes_at_the_next_start_and_no_other_does() {
    let w = World::new(&[("a.txt", b"a\n")], false);
    let copies = w.data.path().join("copies");
    let marks = || std::fs::read_dir(&copies).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with(".making-")).count();
    let head = w.r.git(&["rev-parse", "HEAD"]).trim().to_owned();
    let mark = |m: &Made, copy: &str| {
        let j = serde_json::json!({ "copy": copy, "from": m.task.from, "branch": m.task.branch, "commit": head });
        std::fs::write(copies.join(format!(".making-{}.json", m.task.branch.replace('/', "-"))), j.to_string()).unwrap();
    };
    let git_dir = |m: &Made| w.r.git_dir().join("worktrees").join(Path::new(&m.task.copy).file_name().unwrap());
    let unfinished = |m: &Made| {
        for f in ["kaava-task.json", "kaava-task.again.json"] {
            std::fs::remove_file(git_dir(m).join(f)).unwrap();
        }
    };
    let (half, bare, done, lost, moved) = (w.make("Half"), w.make("Bare"), w.make("Done"), w.make("Lost"), w.make("Moved"));
    assert_eq!(marks(), 0, "none is marked once its agent can start");
    // Stopped as its files were written, git's own lock still on it.
    unfinished(&half);
    std::fs::write(git_dir(&half).join("locked"), "initializing").unwrap();
    mark(&half, &half.task.copy);
    // Stopped before its folder was there.
    unfinished(&bare);
    std::fs::remove_dir_all(&bare.task.copy).unwrap();
    mark(&bare, &bare.task.copy);
    // Finished: it stays, whatever was marked. So does one that lost its record: an agent may have run in it.
    mark(&done, &done.task.copy);
    unfinished(&lost);
    // A folder where the copy was to be, that git knows nothing of.
    let other = w.make("Other");
    unfinished(&other);
    std::fs::remove_dir_all(git_dir(&other)).unwrap();
    mark(&other, &other.task.copy);
    // A mark that names what is no copy.
    unfinished(&moved);
    mark(&moved, &moved.task.from);
    let (files, git) = (w.files(), w.git_state());
    task_copy::clean(w.data.path());
    assert!(!Path::new(&half.task.copy).exists() && !git_dir(&half).exists() && !git_dir(&bare).exists());
    for m in [&done, &lost, &other, &moved] {
        assert_eq!(std::fs::read(Path::new(&m.task.copy).join("a.txt")).unwrap(), b"a\n", "{}", m.task.copy);
    }
    let b = w.branches();
    assert!(!b.contains("half") && !b.contains("bare") && b.contains("kaava/done") && b.contains("kaava/lost") && b.contains("kaava/moved"), "{b}");
    assert_eq!(marks(), 2, "only those it can't be sure of");
    unchanged("the project", &files, &w.files());
    unchanged("its git folder", &git, &w.git_state());
    task_copy::clean(w.data.path());
    assert!(Path::new(&done.task.copy).exists());
}

/// 2026-12-28, must fail: an agent's own worktree in a copy whose `.gitignore` names its folder (as Kaava
/// offers to write it) was in no list of git's, and went with the copy unasked.
#[test]
fn an_agents_own_ignored_worktree_is_named_and_never_lost_unasked() {
    // With a file of the project's beside it, and with none: git then names `.claude/` whole.
    for tracked in [true, false] {
        let mut files: Vec<(&str, &[u8])> = vec![(".gitignore", b".claude/worktrees/\n.env\n"), ("a.txt", b"a\n")];
        if tracked {
            files.push((".claude/settings.json", b"{}\n"));
        }
        let w = World::new(&files, false);
        let m = w.make("own");
        let own = Path::new(&m.task.copy).join(".claude/worktrees");
        let ignored = || { let i = task_copy::ignored(w.data.path(), &m.task.copy); assert!(!i.unknown); (i.files, i.more) };
        std::fs::create_dir_all(&own).unwrap();
        assert_eq!(ignored(), (vec![], 0), "an empty folder is nothing");
        put(&m, ".claude/worktrees/fix/main.rs", b"fn main() {}\n");
        put(&m, ".env", b"x");
        assert!(w.look(&m).files.is_empty(), "no change to bring in");
        assert_eq!(ignored(), ([".claude/worktrees/fix/", ".env"].map(String::from).to_vec(), 0), "tracked {tracked}");
        let k = w.remove(&m.task.copy, false).unwrap_err();
        assert!(k.unbrought && k.why.contains(".claude/worktrees"), "{k:?}");
        assert!(own.join("fix/main.rs").exists());
        std::fs::remove_dir_all(own.join("fix")).unwrap();
        std::fs::remove_file(Path::new(&m.task.copy).join(".env")).unwrap();
        w.remove(&m.task.copy, false).unwrap();
        let m = w.make("knowingly");
        put(&m, ".claude/worktrees/fix/main.rs", b"x");
        w.remove(&m.task.copy, true).unwrap();
        assert!(!Path::new(&m.task.copy).exists());
    }
}

/// `work`: what changed in the project itself since the last commit, then since an earlier answer; the
/// project's own index, `HEAD` and files are not touched.
#[test]
fn what_changed_since_someone_last_looked() {
    let w = World::new(&[(".gitignore", b"*.log\n"), ("a.txt", b"one\ntwo\n"), ("sub/b.txt", b"b\n")], false);
    let work = |since: Option<&str>| task_copy::work(w.data.path(), &w.r.path.join("sub"), since, true).unwrap();
    let paths = |k: &kaava_ipc::Work| k.changes.files.iter().map(|f| f.path.clone()).collect::<Vec<_>>();
    let first = work(None);
    assert_eq!((paths(&first).len(), first.from_commit, first.changes.diff.as_deref()), (0, true, Some("")));
    w.r.write("a.txt", b"one\nTWO\n");
    w.r.write("new.txt", b"n\n");
    w.r.write("x.log", b"ignored\n");
    let (git, files) = (w.git_state(), w.files());
    let k = work(None);
    assert_eq!((paths(&k), k.changes.added, k.changes.removed), (vec!["a.txt".to_owned(), "new.txt".to_owned()], 2, 1));
    assert!(k.changes.diff.as_deref().unwrap().contains("-two\n+TWO\n"));
    unchanged("the project's git folder", &git, &w.git_state());
    unchanged("the project", &files, &w.files());

    // Since that answer: only what is new, though a commit came between.
    w.r.git(&["add", "-A"]);
    w.r.git(&["commit", "-q", "-m", "more"]);
    w.r.write("sub/b.txt", b"b\nc\n");
    let l = work(Some(&k.changes.tree));
    assert_eq!((paths(&l), l.from_commit), (vec!["sub/b.txt".to_owned()], false));
    // A tree that is not there (another project's, or gone with git's housekeeping), and one that is no
    // tree's name: from the commit, and it says so.
    for bad in ["0123456789012345678901234567890123456789", "--output=x"] {
        assert!(work(Some(bad)).from_commit, "{bad}");
    }
    // No commit yet: all of it is new. No repository: said.
    let bare = w.data.path().join("bare");
    std::fs::create_dir_all(&bare).unwrap();
    assert_eq!(task_copy::work(w.data.path(), &bare, None, false).unwrap_err(), "the project isn't in a Git repository");
    w.r.git_in(&bare, &["init", "-q"]);
    std::fs::write(bare.join("a"), b"a\n").unwrap();
    assert_eq!(paths(&task_copy::work(w.data.path(), &bare, None, false).unwrap()), ["a"]);
}

/// The last test run a conversation shows: how it went, never guessed, and whether files changed since.
#[test]
fn the_last_test_run_of_a_conversation() {
    use kaava_ipc::{CheckState, TalkItem as I, TalkState};
    let did = |id: &str, tool: &str, what: &str| I::Did { id: id.into(), tool: tool.into(), what: Some(what.into()), about: None, at: Some(5) };
    let ended = |id: &str, state| I::Ended { id: id.into(), state };
    let of = |items: &[I], out: &str| kaava_supervisor::checks::last_tests(items, 3, |_| Some(out.into())).map(|c| (c.state, c.passed, c.failed, c.stale));
    assert_eq!(of(&[did("t1", "Bash", "ls"), did("t2", "Edit", "cargo test")], ""), None, "no test run");
    let run = [did("t1", "Bash", "cargo test"), ended("t1", TalkState::Done)];
    let printed = "test result: ok. 12 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out";
    assert_eq!(of(&run, printed), Some((CheckState::Passed, Some(12), Some(0), false)));
    let failed = [run[0].clone(), ended("t1", TalkState::Failed), did("t2", "Edit", "a.rs")];
    assert_eq!(of(&failed, "").map(|c| (c.0, c.3)), Some((CheckState::Failed, true)), "a file edited since");
    assert_eq!(of(&run[..1], "").map(|c| c.0), Some(CheckState::Running));
    // Codex's older records do not say how a call ended.
    let codex = [did("call_1", "exec_command", "npm test"), ended("call_1", TalkState::Done)];
    assert_eq!(of(&codex, "").map(|c| c.0), Some(CheckState::Finished));
    // The last one counts.
    let two = [run[0].clone(), ended("t1", TalkState::Failed), did("t3", "Bash", "cargo test"), ended("t3", TalkState::Done)];
    assert_eq!(of(&two, "").map(|c| c.0), Some(CheckState::Passed));
}
