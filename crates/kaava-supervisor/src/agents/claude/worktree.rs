//! Isolated sessions, by Claude Code's own worktrees: the user's decision in
//! `docs/research/2026-11-24-repo-safety.md` ("Needs the user's decision", item 1). "New isolated
//! session" starts `claude --worktree <name>` in the project's folder. Claude Code then makes
//! `.claude/worktrees/<name>/` at the repository's root on the branch `worktree-<name>`, keeps the
//! session's edits and git commands there, and checks for work before it removes anything.
//!
//! **Kaava runs no git here.** It reads the repository's files (`.git`, the refs, `.gitignore`)
//! and writes one thing only, `.claude/worktrees/` in `.gitignore`, and only when the user said
//! yes ([`add_ignore`]).
//!
//! - [`args`] is the **only** place `--worktree` is built (the parity guard, `parity_claude.rs`,
//!   holds every other file to that): the one flag Kaava adds, and only for this action the user
//!   started.
//! - [`plan`]: the checks before (a git repository; never a network, OneDrive or Dropbox folder,
//!   and a root short enough to leave the repository's own paths room: N13), and the name:
//!   `kaava-s<NN>-<slug>` (the repo-safety doc's "Branch naming"), never one that a worktree folder
//!   or a branch already has (`-2`, `-3`…).
//! - [`ignored`], [`add_ignore`]: Claude Code's worktrees in the repository's `.gitignore`.
//! - [`hides`]: what Kaava's own status leaves out when the user said no to that.
//!
//! Removing a worktree is not built: Claude Code removes its own on exit, after its checks. A
//! Kaava remove must follow N9, N10 and N15 (the safe-remove flow) and comes with "Copies".

use std::{
    fs,
    io::{self, Write},
    path::{Component, Path, PathBuf, Prefix},
};

use kaava_ipc::Worktree;

use crate::environment::{self, EnvVars};

/// Claude's arguments for an isolated session named `name`: exactly `--worktree <name>`.
pub fn args(name: &str) -> Vec<String> {
    vec!["--worktree".to_owned(), name.to_owned()]
}

/// The branch Claude Code makes for worktree `name`.
pub fn branch(name: &str) -> String {
    format!("worktree-{name}")
}

/// What a tab shows of worktree `name`.
pub fn info(name: &str) -> Worktree {
    Worktree { name: name.to_owned(), branch: branch(name) }
}

/// The longest slug: short paths, and refs are files on a case-insensitive NTFS.
pub const SLUG_MAX: usize = 30;

/// The user's words for a session as a slug: lower-case ASCII letters and digits, anything else
/// one `-` between them, at most [`SLUG_MAX`] characters.
pub fn slug(words: &str) -> String {
    let mut out = String::new();
    for c in words.chars() {
        if out.len() >= SLUG_MAX {
            break;
        }
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_owned()
}

/// The longest worktree folder Kaava has Claude make: 260 less 60 for the repository's own paths.
pub const FOLDER_MAX: usize = 200;

/// Why a session is not isolated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// The folder is in no git repository.
    NotARepo,
    /// The repository is in a network folder (a share, a mapped drive).
    Network,
    /// The repository is in a folder that `0` syncs (OneDrive, Dropbox).
    Synced(&'static str),
    /// The worktree's folder would be `0` characters long, over [`FOLDER_MAX`].
    TooLong(usize),
    /// Every name for the session is taken, up to `-99`.
    NoName,
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let why = match self {
            Self::NotARepo => "the project's folder is in no git repository".to_owned(),
            Self::Network => "the repository is in a network folder, where worktrees break".to_owned(),
            Self::Synced(by) => format!("the repository is in a folder {by} syncs, which breaks worktrees"),
            Self::TooLong(n) => format!("its worktree's folder would be {n} characters long, which leaves the repository's own paths too little room (at most {FOLDER_MAX})"),
            Self::NoName => "every worktree name for this session is taken".to_owned(),
        };
        write!(f, "not isolated: {why}")
    }
}

/// An isolated session's worktree, before Claude makes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// The repository's root, where `.claude/worktrees/` goes.
    pub root: PathBuf,
    pub name: String,
}

/// The repository `cwd` is in: the nearest folder up from it that has a `.git` (a folder, or the
/// file of a linked worktree).
pub fn repo_root(cwd: &Path) -> Option<PathBuf> {
    cwd.ancestors().find(|d| d.join(".git").symlink_metadata().is_ok()).map(Path::to_path_buf)
}

/// The folder of worktree `name` in the repository at `root`.
pub fn folder(root: &Path, name: &str) -> PathBuf {
    root.join(".claude").join("worktrees").join(name)
}

/// Claude Code's worktree that holds `folder`, by its path alone (the binders plan, PB12):
/// `<repo>\.claude\worktrees\<name>`, or a folder inside it, gives `<repo>`. The names compare as
/// NTFS does (any case) and are kept as spelled; a `worktrees` folder anywhere else (not in `.claude`) is no worktree's,
/// and neither is `.claude\worktrees` itself. The innermost one, if two are nested.
pub fn worktree_home(folder: &Path) -> Option<crate::agents::Home> {
    let parts: Vec<Component> = folder.components().collect();
    let named = |c: &Component, n: &str| matches!(c, Component::Normal(s) if s.to_string_lossy().eq_ignore_ascii_case(n));
    let at = (0..parts.len().saturating_sub(2)).rev().find(|&i| named(&parts[i], ".claude") && named(&parts[i + 1], "worktrees") && matches!(parts[i + 2], Component::Normal(_)))?;
    let repo: PathBuf = parts[..at].iter().collect();
    if !repo.has_root() {
        return None; // a relative folder: no repository to name
    }
    let name = parts[at + 2].as_os_str().to_string_lossy().into_owned();
    Some(crate::agents::Home { top: parts[..at + 3].iter().collect(), repo, name })
}

/// Claude Code as a [`crate::agents::WorktreeHome`]: [`worktree_home`].
pub struct Homes;

impl crate::agents::WorktreeHome for Homes {
    fn worktree_home(&self, folder: &Path) -> Option<crate::agents::Home> {
        worktree_home(folder)
    }

    fn agent(&self) -> &'static str {
        "claude-code"
    }
}

/// The checks and the name for session `id`'s worktree, from the folder `cwd` and the user's
/// `words` (see the module docs). `env`: the session's environment (where OneDrive is).
pub fn plan(cwd: &Path, id: u32, words: &str, env: Option<&EnvVars>) -> Result<Plan, Refused> {
    let root = repo_root(cwd).ok_or(Refused::NotARepo)?;
    if is_network(&root) {
        return Err(Refused::Network);
    }
    let onedrive: Vec<PathBuf> = ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"]
        .iter()
        .filter_map(|v| match env {
            Some(e) => environment::get(e, v),
            None => std::env::var_os(v),
        })
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .collect();
    if let Some(by) = synced(&root, &onedrive) {
        return Err(Refused::Synced(by));
    }
    let slug = slug(words);
    let base = if slug.is_empty() { format!("kaava-s{id:02}") } else { format!("kaava-s{id:02}-{slug}") };
    let common = common_dir(&root);
    for n in 1..=99 {
        let name = if n == 1 { base.clone() } else { format!("{base}-{n}") };
        let dir = folder(&root, &name);
        let len = dir.to_string_lossy().chars().count();
        if len > FOLDER_MAX {
            return Err(Refused::TooLong(len));
        }
        let free = matches!(dir.symlink_metadata(), Err(e) if e.kind() == io::ErrorKind::NotFound);
        if free && !common.as_deref().is_some_and(|c| has_branch(c, &branch(&name))) {
            return Ok(Plan { root, name });
        }
    }
    Err(Refused::NoName)
}

/// A share (`\\server\share`, `\\?\UNC\…`) or a mapped network drive.
fn is_network(root: &Path) -> bool {
    let Some(Component::Prefix(p)) = root.components().next() else { return false };
    let drive = match p.kind() {
        Prefix::Disk(d) | Prefix::VerbatimDisk(d) => d,
        Prefix::UNC(..) | Prefix::VerbatimUNC(..) => return true,
        _ => return false,
    };
    const DRIVE_REMOTE: u32 = 4;
    let root: Vec<u16> = format!("{}:\\", drive as char).encode_utf16().chain([0]).collect();
    // SAFETY: a NUL-terminated wide string that outlives the call.
    unsafe { windows_sys::Win32::Storage::FileSystem::GetDriveTypeW(root.as_ptr()) == DRIVE_REMOTE }
}

/// What syncs `root`, if anything: one of the `onedrive` folders, or a Dropbox folder (`Dropbox`,
/// or a team's `Dropbox (Name)`).
fn synced(root: &Path, onedrive: &[PathBuf]) -> Option<&'static str> {
    let norm = |p: &Path| p.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_lowercase();
    let r = norm(root);
    if onedrive.iter().map(|d| norm(d)).any(|d| !d.is_empty() && (r == d || r.starts_with(&format!("{d}\\")))) {
        return Some("OneDrive");
    }
    let dropbox = |n: String| n == "dropbox" || n.starts_with("dropbox (");
    root.components().any(|c| matches!(c, Component::Normal(n) if dropbox(n.to_string_lossy().to_lowercase()))).then_some("Dropbox")
}

/// The repository's common git folder (where its refs are), read from `root/.git`: the folder
/// itself, or a linked worktree's `gitdir:` and its `commondir`.
fn common_dir(root: &Path) -> Option<PathBuf> {
    let dot = root.join(".git");
    if dot.is_dir() {
        return Some(dot);
    }
    let text = fs::read_to_string(&dot).ok()?;
    let gitdir = root.join(text.lines().find_map(|l| l.strip_prefix("gitdir:"))?.trim());
    match fs::read_to_string(gitdir.join("commondir")) {
        Ok(common) => Some(gitdir.join(common.trim())),
        Err(_) => Some(gitdir),
    }
}

/// Whether the repository whose common git folder is `common` has the branch `branch`: a loose
/// ref, or a line of `packed-refs`.
fn has_branch(common: &Path, branch: &str) -> bool {
    if common.join("refs").join("heads").join(branch).is_file() {
        return true;
    }
    let want = format!("refs/heads/{branch}");
    fs::read_to_string(common.join("packed-refs")).is_ok_and(|p| p.lines().any(|l| l.split_once(' ').is_some_and(|(_, r)| r.trim().eq_ignore_ascii_case(&want))))
}

/// The line [`add_ignore`] adds.
pub const IGNORE_RULE: &str = ".claude/worktrees/";

/// Whether `gitignore` (a `.gitignore`'s text) ignores Claude Code's worktrees: a line for
/// `.claude/worktrees` or all of `.claude`, anchored or not, with or without its `/`, `/*`, `/**`.
fn covers(gitignore: &str) -> bool {
    gitignore.lines().any(|l| {
        let l = l.trim();
        let l = l.strip_prefix("**/").unwrap_or(l);
        let l = l.strip_prefix('/').unwrap_or(l);
        let l = l.strip_suffix("/**").or_else(|| l.strip_suffix("/*")).unwrap_or(l);
        let l = l.strip_suffix('/').unwrap_or(l);
        l == ".claude" || l == ".claude/worktrees"
    })
}

/// Whether the repository at `root` ignores Claude Code's worktrees in its `.gitignore`.
pub fn ignored(root: &Path) -> bool {
    fs::read(root.join(".gitignore")).is_ok_and(|b| covers(&String::from_utf8_lossy(&b)))
}

/// Adds [`IGNORE_RULE`] to the `.gitignore` of the repository at `root` (the user said yes): one
/// line appended, in the file's own line ending (LF for a new file), after a line ending if its
/// last line has none; nothing else in the file changes. Nothing if it already ignores them.
/// Refused where `root` is no repository's root, or `.gitignore` is a link.
pub fn add_ignore(root: &Path) -> io::Result<()> {
    if root.join(".git").symlink_metadata().is_err() {
        return Err(io::Error::other(format!("{} is no repository's root", root.display())));
    }
    let path = root.join(".gitignore");
    let old = match path.symlink_metadata() {
        Ok(m) if m.file_type().is_symlink() || !m.is_file() => return Err(io::Error::other(format!("{} is not a plain file", path.display()))),
        Ok(_) => fs::read(&path)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(e),
    };
    if covers(&String::from_utf8_lossy(&old)) {
        return Ok(());
    }
    let eol: &[u8] = if old.windows(2).any(|w| w == b"\r\n") { b"\r\n" } else { b"\n" };
    let mut add = Vec::new();
    if !old.is_empty() && !old.ends_with(b"\n") {
        add.extend_from_slice(eol);
    }
    add.extend_from_slice(IGNORE_RULE.as_bytes());
    add.extend_from_slice(eol);
    fs::OpenOptions::new().create(true).append(true).open(&path)?.write_all(&add)
}

/// Whether Kaava's own status leaves out the untracked `path` (as `git status --porcelain` names
/// it: `/`-separated, relative to `root`) of a repository whose user said no to the ignore rule:
/// Claude Code's worktrees, and `.claude/` itself while it holds nothing else.
pub fn hides(root: &Path, path: &str) -> bool {
    let p = path.trim_end_matches('/');
    if p == ".claude/worktrees" || p.starts_with(".claude/worktrees/") {
        return true;
    }
    p == ".claude" && fs::read_dir(root.join(".claude")).is_ok_and(|d| d.flatten().all(|e| e.file_name() == "worktrees"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A scratch repository: a folder with a `.git` folder (no git is run: Kaava reads files only).
    fn repo() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join(".git").join("refs").join("heads")).unwrap();
        dir
    }

    #[test]
    fn the_flag_is_exactly_worktree_and_its_name() {
        assert_eq!(args("kaava-s02-lint"), ["--worktree", "kaava-s02-lint"]);
        assert_eq!(branch("kaava-s02-lint"), "worktree-kaava-s02-lint");
        assert_eq!(info("kaava-s02"), Worktree { name: "kaava-s02".into(), branch: "worktree-kaava-s02".into() });
    }

    /// PB12: Claude Code's worktree folder names its repository; a `worktrees` folder elsewhere, or
    /// `.claude\worktrees` itself, names none.
    #[test]
    fn worktree_home_is_claudes_folder_rule_and_nothing_else() {
        let home = |p: &str| worktree_home(Path::new(p)).map(|h| (h.repo.to_string_lossy().into_owned(), h.name, h.top.to_string_lossy().into_owned()));
        let want = |repo: &str, name: &str, top: &str| Some((repo.to_owned(), name.to_owned(), top.to_owned()));
        assert_eq!(home(r"C:\Work\Shop\api\.claude\worktrees\kaava-s03"), want(r"C:\Work\Shop\api", "kaava-s03", r"C:\Work\Shop\api\.claude\worktrees\kaava-s03"));
        assert_eq!(home(r"C:\Work\Shop\api\.claude\worktrees\kaava-s03\src\deep"), want(r"C:\Work\Shop\api", "kaava-s03", r"C:\Work\Shop\api\.claude\worktrees\kaava-s03"), "a folder inside it");
        assert_eq!(home(r"c:\work\shop\api\.CLAUDE\Worktrees\x"), want(r"c:\work\shop\api", "x", r"c:\work\shop\api\.CLAUDE\Worktrees\x"), "any case, as spelled");
        assert_eq!(home(r"C:\a\.claude\worktrees\outer\.claude\worktrees\inner"), want(r"C:\a\.claude\worktrees\outer", "inner", r"C:\a\.claude\worktrees\outer\.claude\worktrees\inner"), "the innermost");
        for no in [r"C:\Work\Shop\api\worktrees\x", r"C:\Work\worktrees\.claude\x", r"C:\Work\Shop\api\.claude\worktrees", r"C:\Work\Shop\api\.claude\x\worktrees\y", r"C:\Work\Shop\api", r".claude\worktrees\x"] {
            assert_eq!(home(no), None, "{no}");
        }
    }

    #[test]
    fn a_slug_is_lower_case_ascii_and_dashes_at_most_30() {
        assert_eq!(slug("Fix the  Lint!"), "fix-the-lint");
        assert_eq!(slug("  --café__2 "), "caf-2");
        assert_eq!(slug("日本"), "");
        assert_eq!(slug(&"a".repeat(40)), "a".repeat(30));
        assert_eq!(slug(&format!("{}!b", "a".repeat(29))), "a".repeat(29), "no dash left at the end");
    }

    #[test]
    fn the_name_is_kaava_s_nn_slug_and_never_one_taken_by_a_folder_or_a_branch() {
        let r = repo();
        let sub = r.path().join("src").join("deep");
        fs::create_dir_all(&sub).unwrap();
        let plan = |words: &str| super::plan(&sub, 2, words, Some(&Vec::new())).unwrap();
        assert_eq!(plan("Lint"), Plan { root: r.path().to_path_buf(), name: "kaava-s02-lint".into() }, "from a subfolder, the root");
        assert_eq!(plan("").name, "kaava-s02");
        // A folder of that name (a worktree an earlier run made), then a loose branch, then a packed one.
        fs::create_dir_all(folder(r.path(), "kaava-s02-lint")).unwrap();
        assert_eq!(plan("lint").name, "kaava-s02-lint-2");
        fs::write(r.path().join(".git/refs/heads/worktree-kaava-s02-lint-2"), "0123\n").unwrap();
        assert_eq!(plan("lint").name, "kaava-s02-lint-3");
        fs::write(r.path().join(".git/packed-refs"), "# pack-refs with: peeled\n0123 refs/heads/worktree-kaava-s02-lint-3\n").unwrap();
        assert_eq!(plan("lint").name, "kaava-s02-lint-4");
    }

    #[test]
    fn a_linked_worktree_finds_its_branches_in_the_common_folder() {
        let main = repo();
        let linked = tempfile::tempdir().unwrap();
        let gitdir = main.path().join(".git").join("worktrees").join("w");
        fs::create_dir_all(&gitdir).unwrap();
        fs::write(gitdir.join("commondir"), "../..\n").unwrap();
        fs::write(linked.path().join(".git"), format!("gitdir: {}\n", gitdir.display())).unwrap();
        fs::write(main.path().join(".git/refs/heads/worktree-kaava-s01"), "0123\n").unwrap();
        let p = plan(linked.path(), 1, "", Some(&Vec::new())).unwrap();
        assert_eq!((p.root.as_path(), p.name.as_str()), (linked.path(), "kaava-s01-2"));
    }

    #[test]
    fn no_repository_a_share_a_synced_folder_or_a_long_root_is_refused_by_name() {
        let plain = tempfile::tempdir().unwrap();
        assert_eq!(plan(plain.path(), 1, "x", Some(&Vec::new())), Err(Refused::NotARepo));
        assert!(Refused::NotARepo.to_string().contains("no git repository"));
        assert!(is_network(Path::new(r"\\server\share\repo")));
        assert!(is_network(Path::new(r"\\?\UNC\server\share\repo")));
        assert!(!is_network(Path::new(r"C:\Work\repo")), "a local disk");
        let od = [PathBuf::from(r"C:\Users\me\OneDrive")];
        assert_eq!(synced(Path::new(r"c:\users\ME\onedrive\Documents\repo"), &od), Some("OneDrive"));
        assert_eq!(synced(Path::new(r"C:\Users\me\OneDrive"), &od), Some("OneDrive"));
        assert_eq!(synced(Path::new(r"C:\Users\me\OneDriveX\repo"), &od), None, "a folder beside it");
        assert_eq!(synced(Path::new(r"C:\Users\me\Dropbox (Personal)\repo"), &od), Some("Dropbox"));
        assert_eq!(synced(Path::new(r"D:\Dropbox\repo"), &od), Some("Dropbox"));
        assert_eq!(synced(Path::new(r"C:\Work\dropbox-sdk"), &od), None, "a repository named after it");
        assert_eq!(synced(Path::new(r"C:\Users\me\Documents\repo"), &od), None);
        // OneDrive from the session's environment.
        let r = repo();
        let env: EnvVars = vec![("OneDrive".into(), r.path().parent().unwrap().as_os_str().to_owned())];
        assert_eq!(plan(r.path(), 1, "", Some(&env)), Err(Refused::Synced("OneDrive")));
        // A root long enough that its worktree's folder passes 200 characters.
        let mut deep = r.path().to_path_buf();
        while deep.to_string_lossy().len() < 190 {
            deep.push("abcdefghij");
        }
        fs::create_dir_all(deep.join(".git")).unwrap();
        assert!(matches!(plan(&deep, 1, "", Some(&Vec::new())), Err(Refused::TooLong(n)) if n > FOLDER_MAX), "{:?}", plan(&deep, 1, "", Some(&Vec::new())));
    }

    #[test]
    fn the_ignore_rule_is_seen_in_its_usual_spellings_and_not_in_others() {
        for yes in [".claude/worktrees/", "/.claude/worktrees", ".claude/", ".claude", "/.claude/*", "**/.claude/worktrees/", "  .claude/worktrees  ", "x\r\n.claude/**\r\n"] {
            assert!(covers(yes), "{yes:?}");
        }
        for no in ["", "# .claude/worktrees/", ".claude/settings.json", ".claudex/", "worktrees/", "!.claude/worktrees/"] {
            assert!(!covers(no), "{no:?}");
        }
    }

    #[test]
    fn add_ignore_appends_one_line_in_the_files_own_line_ending_and_changes_nothing_else() {
        let r = repo();
        let gi = r.path().join(".gitignore");
        // A new file: LF.
        add_ignore(r.path()).unwrap();
        assert_eq!(fs::read(&gi).unwrap(), b".claude/worktrees/\n");
        assert!(ignored(r.path()));
        add_ignore(r.path()).unwrap();
        assert_eq!(fs::read(&gi).unwrap(), b".claude/worktrees/\n", "never twice");
        // CRLF, its last line without an ending.
        fs::write(&gi, b"\xef\xbb\xbftarget/\r\nnode_modules").unwrap();
        assert!(!ignored(r.path()));
        add_ignore(r.path()).unwrap();
        assert_eq!(fs::read(&gi).unwrap(), b"\xef\xbb\xbftarget/\r\nnode_modules\r\n.claude/worktrees/\r\n");
        // LF, ending in one.
        fs::write(&gi, b"dist/\n").unwrap();
        add_ignore(r.path()).unwrap();
        assert_eq!(fs::read(&gi).unwrap(), b"dist/\n.claude/worktrees/\n");
        // Not a repository's root: refused, nothing written.
        let plain = tempfile::tempdir().unwrap();
        assert!(add_ignore(plain.path()).is_err());
        assert!(!plain.path().join(".gitignore").exists());
    }

    #[test]
    fn a_no_hides_claudes_worktrees_from_the_status_and_nothing_else() {
        let r = repo();
        fs::create_dir_all(folder(r.path(), "kaava-s01")).unwrap();
        assert!(hides(r.path(), ".claude/"), "only worktrees in .claude");
        assert!(hides(r.path(), ".claude/worktrees/"));
        assert!(hides(r.path(), ".claude/worktrees/kaava-s01/x.rs"));
        fs::write(r.path().join(".claude").join("settings.local.json"), "{}").unwrap();
        assert!(!hides(r.path(), ".claude/"), "the user's own file in it shows");
        assert!(!hides(r.path(), ".claude/settings.local.json"));
        assert!(!hides(r.path(), "src/main.rs"));
    }
}
