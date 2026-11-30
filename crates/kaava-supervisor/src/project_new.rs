//! New project (docs/plans/2026-11-29-new-project.md; [`kaava_ipc::FEATURE_PROJECT_CREATE`]): the
//! folder a greenfield project starts in, made on the user's click in the New project sheet.
//!
//! [`create`] does, in order, and stops at the first refusal with nothing made:
//! 1. **The name**: a Windows-safe folder name ([`kaava_ipc::new_project::name_problem`]).
//! 2. **The parent**: an absolute `X:\…` path to an existing folder (its links resolved), not in
//!    Kaava's own data (`%LOCALAPPDATA%\Kaava`, the state folder, `KAAVA_STATE_DIR`).
//! 3. **The files**: at most [`FILES_MAX`], each at most [`FILE_MAX_BYTES`], a plan or a mockup by
//!    its extension, an image's bytes that image; read whole before anything is made.
//! 4. **The folder**: refused if anything is there by that name (a folder is never reused); a
//!    repository is refused inside another repository's folder. Made with `create_dir`, which
//!    fails if it appeared meanwhile.
//! 5. **`git init`** (when asked): exactly `git init`, no shell, with no `GIT_*` variable, killed
//!    after [`GIT_INIT_TIMEOUT_MS`]; afterwards the folder must hold a `.git` folder and nothing
//!    else ([`crate::git::init_new_project`]). The user's one exception to "Kaava never runs
//!    mutating git", decided 2026-11-29: no add, no commit, no config, no hooks, no remote.
//! 6. **The files copied in**, each new (never over a file): plans to `docs/plans/<name>`, mockups
//!    to `docs/cos/mockups/<YYYY-MM-DD>-<screen>.<ext>` with `docs/cos/mockups/index.md`'s
//!    `kaava-mockups` block listing them (the Chief of Staff's layout, the change-requests plan
//!    §3.3). Never committed.
//!
//! The server adds the folder as a project through the binders' own save, records the create in
//! `state.db`'s `project_creates` (migration 0026), and answers.

use std::path::{Component, Path, PathBuf, Prefix};

use base64::Engine as _;
use kaava_ipc::{
    mockups::{InboxFrom, MockupFileKind},
    new_project::{CreateRefusal, FILE_MAX_BYTES, FILES_MAX, GIT_INIT_TIMEOUT_MS, NewFile, NewFileKind, kind_of, name_problem},
};

use crate::git::InitError;

/// A create that was refused: why, the folder it is about, words for the sheet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    pub reason: CreateRefusal,
    pub path: Option<String>,
    pub detail: Option<String>,
}

fn no(reason: CreateRefusal, path: Option<&Path>, detail: impl Into<String>) -> Refused {
    let d: String = detail.into();
    Refused { reason, path: path.map(|p| p.to_string_lossy().into_owned()), detail: (!d.is_empty()).then_some(d) }
}

/// What a create made: the folder, whether `git init` ran in it, and the files copied in
/// (relative, `/`-separated).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Made {
    pub path: PathBuf,
    pub git: bool,
    pub files: Vec<String>,
}

/// The request, as [`kaava_ipc::ClientMsg::ProjectCreate`] carries it.
#[derive(Debug, Clone)]
pub struct Request {
    pub parent: String,
    pub name: String,
    pub init_git: bool,
    pub files: Vec<NewFile>,
}

/// Kaava's own data folders, where no project is ever made: `%LOCALAPPDATA%\Kaava`,
/// `KAAVA_STATE_DIR`, and the state folder in use.
pub fn kaava_data(state_dir: Option<&Path>) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(l) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
        out.push(PathBuf::from(l).join("Kaava"));
    }
    if let Some(s) = std::env::var_os("KAAVA_STATE_DIR").filter(|v| !v.is_empty()) {
        out.push(PathBuf::from(s));
    }
    out.extend(state_dir.map(Path::to_path_buf));
    out
}

/// `p` without the `\\?\` that `canonicalize` gives (a drive path only), for comparing.
fn plain(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    PathBuf::from(s.strip_prefix(r"\\?\").filter(|r| r.as_bytes().get(1) == Some(&b':')).unwrap_or(&s))
}

/// `p` as Windows compares paths: lower case, `\`, no trailing separator.
fn key(p: &Path) -> String {
    plain(p).to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_lowercase()
}

/// Whether `inner` is `outer` or inside it (as Windows compares paths).
fn within(inner: &Path, outer: &Path) -> bool {
    let (i, o) = (key(inner), key(outer));
    !o.is_empty() && (i == o || i.starts_with(&format!("{o}\\")))
}

/// The parent folder checked: absolute on a drive (`X:\…`, no `..`), an existing folder, not in
/// Kaava's data (`kaava`, each compared as written and with its links resolved). Its resolved path.
pub fn check_parent(parent: &str, kaava: &[PathBuf]) -> Result<PathBuf, Refused> {
    let trimmed = parent.trim().trim_end_matches(['\\', '/']);
    // A bare drive (`C:` trimmed from `C:\`) has its root back.
    let p = if trimmed.len() == 2 && trimmed.ends_with(':') { PathBuf::from(format!("{trimmed}\\")) } else { PathBuf::from(trimmed) };
    let bad = |d: &str| no(CreateRefusal::BadParent, Some(Path::new(parent)), d);
    let mut parts = p.components();
    let drive = matches!(parts.next(), Some(Component::Prefix(x)) if matches!(x.kind(), Prefix::Disk(_)));
    let rooted = matches!(parts.next(), Some(Component::RootDir));
    if !drive || !rooted || p.components().any(|c| matches!(c, Component::ParentDir | Component::CurDir)) {
        return Err(bad("a full folder path, like C:\\Projects"));
    }
    match std::fs::metadata(&p) {
        Ok(m) if m.is_dir() => {}
        Ok(_) => return Err(bad("not a folder")),
        Err(_) => return Err(bad("that folder doesn't exist")),
    }
    let real = std::fs::canonicalize(&p).map(|c| plain(&c)).map_err(|_| bad("that folder can't be read"))?;
    for k in kaava {
        let k_real = std::fs::canonicalize(k).map(|c| plain(&c)).unwrap_or_else(|_| k.clone());
        if within(&p, k) || within(&real, k) || within(&real, &k_real) {
            return Err(no(CreateRefusal::KaavaData, Some(&p), "Kaava's own data folder: pick another"));
        }
    }
    Ok(real)
}

/// Whether `dir` or a folder above it has a `.git` (a folder, or a `gitdir:` file): inside a
/// repository's worktree, where a new repository would be nested.
pub fn inside_repo(dir: &Path) -> bool {
    dir.ancestors().any(|a| std::fs::symlink_metadata(a.join(".git")).is_ok())
}

/// One file ready to copy: where it goes (relative to the new folder, `/`-separated), its bytes,
/// and a mockup's screen and type.
#[derive(Debug)]
struct Ready {
    rel: String,
    bytes: Vec<u8>,
    mockup: Option<String>,
}

/// A file name Kaava copies under: a Windows-safe name (as a folder's, up to 120 characters).
fn file_name_ok(name: &str) -> bool {
    name.chars().count() <= 120 && !matches!(name_problem(name), Some(p) if p != kaava_ipc::new_project::NameProblem::TooLong) && !name.is_empty()
}

/// A screen name: `[a-z0-9-]`, at most 40, from the one given or the file's name.
fn screen_of(given: Option<&str>, name: &str) -> String {
    let base = given.filter(|s| !s.trim().is_empty()).unwrap_or_else(|| name.rsplit_once('.').map_or(name, |(b, _)| b));
    let mut s = String::new();
    for c in base.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            s.push(c);
        } else if !s.ends_with('-') {
            s.push('-');
        }
    }
    let s: String = s.trim_matches('-').chars().take(40).collect();
    let s = s.trim_end_matches('-').to_owned();
    if s.is_empty() { "screen".into() } else { s }
}

/// `want` made unique among `taken` (lower case): `name.ext`, then `name-2.ext`, `name-3.ext`….
fn unique(want: &str, taken: &mut Vec<String>) -> String {
    let (stem, ext) = want.rsplit_once('.').map_or((want, ""), |(s, e)| (s, e));
    let mut n = 1;
    loop {
        let cand = if n == 1 { want.to_owned() } else if ext.is_empty() { format!("{stem}-{n}") } else { format!("{stem}-{n}.{ext}") };
        if !taken.iter().any(|t| t.eq_ignore_ascii_case(&cand)) {
            taken.push(cand.clone());
            return cand;
        }
        n += 1;
    }
}

/// Every file read and checked, before anything is made: its place in the new folder and bytes.
fn ready(files: &[NewFile], today: &str) -> Result<Vec<Ready>, Refused> {
    let bad = |name: &str, why: &str| no(CreateRefusal::BadFile, None, format!("{}: {why}", name.chars().take(80).collect::<String>()));
    if files.len() > FILES_MAX {
        return Err(no(CreateRefusal::BadFile, None, format!("{FILES_MAX} files at most")));
    }
    let (mut plans, mut shots) = (Vec::new(), Vec::new());
    let mut out = Vec::new();
    for f in files {
        if !file_name_ok(&f.name) {
            return Err(bad(&f.name, "not a file name Windows takes"));
        }
        if kind_of(&f.name) != Some(f.kind) {
            return Err(bad(&f.name, "only plans (.md .markdown .txt .pdf .docx) and mockups (images, HTML)"));
        }
        let bytes = match &f.from {
            InboxFrom::Path(p) => {
                let p = Path::new(p);
                match std::fs::metadata(p) {
                    Ok(m) if p.is_absolute() && m.is_file() && m.len() <= FILE_MAX_BYTES => {}
                    Ok(m) if m.is_file() && p.is_absolute() => return Err(bad(&f.name, "over 20 MB")),
                    _ => return Err(bad(&f.name, "not found")),
                }
                std::fs::read(p).map_err(|_| bad(&f.name, "can't be read"))?
            }
            InboxFrom::Bytes(b64) => {
                if (b64.len() as u64 / 4) * 3 > FILE_MAX_BYTES + 3 {
                    return Err(bad(&f.name, "over 20 MB"));
                }
                base64::engine::general_purpose::STANDARD.decode(b64.trim()).map_err(|_| bad(&f.name, "can't be read"))?
            }
        };
        if bytes.len() as u64 > FILE_MAX_BYTES {
            return Err(bad(&f.name, "over 20 MB"));
        }
        match f.kind {
            NewFileKind::Plan => out.push(Ready { rel: format!("docs/plans/{}", unique(&f.name, &mut plans)), bytes, mockup: None }),
            NewFileKind::Mockup => {
                let kind = crate::mockups::kind_of(&f.name);
                if kind == MockupFileKind::Unknown || !crate::mockups::inbox::bytes_are(kind, &bytes) {
                    return Err(bad(&f.name, "not the image its name says"));
                }
                let ext = crate::mockups::ext_of(kind).unwrap_or("png");
                let screen = screen_of(f.screen.as_deref(), &f.name);
                let file = unique(&format!("{today}-{screen}.{ext}"), &mut shots);
                out.push(Ready { rel: format!("docs/cos/mockups/{file}"), bytes, mockup: Some(screen) });
            }
        }
    }
    Ok(out)
}

/// The mockups index Kaava writes beside the mockups it copied in (§3.3): prose and one
/// `kaava-mockups` block, each file relative to the Chief of Staff folder (`docs/cos`).
pub fn mockups_index(entries: &[(String, String)], today: &str) -> String {
    let list: Vec<serde_json::Value> = entries
        .iter()
        .map(|(screen, file)| serde_json::json!({ "screen": screen, "file": file, "added": today, "source": "new project" }))
        .collect();
    let block = serde_json::to_string(&serde_json::json!({ "v": 1, "mockups": list })).unwrap_or_default();
    format!("# Mockups\n\nThe mockups this project started with, copied in by Kaava's New project on {today}. The mockups decide the look. The Chief of Staff's lead keeps this index from here on.\n\n```kaava-mockups\n{block}\n```\n")
}

/// Writes a new file (never over one), its folder made first.
fn write_new(root: &Path, rel: &str, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let path = root.join(rel.replace('/', "\\"));
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&path)?;
    f.write_all(bytes)
}

/// Today's local date, `YYYY-MM-DD`.
pub fn today(unix_ms: i64) -> String {
    let (y, m, d) = crate::state::keys::civil_from_days(crate::state::keys::local_ms(unix_ms).div_euclid(86_400_000));
    format!("{y:04}-{m:02}-{d:02}")
}

/// [`kaava_ipc::ClientMsg::ProjectCreate`]'s work (the module comment), with `git init` by
/// [`crate::git::init_new_project`]. Called only by the server's `project_create` arm.
pub fn create(req: &Request, kaava: &[PathBuf], today: &str) -> Result<Made, Refused> {
    create_with(req, kaava, today, |dir| crate::git::init_new_project(dir, std::time::Duration::from_millis(GIT_INIT_TIMEOUT_MS)))
}

/// [`create`] with the `git init` step given (the tests run it with an environment of their own).
pub fn create_with(req: &Request, kaava: &[PathBuf], today: &str, init: impl FnOnce(&Path) -> Result<(), InitError>) -> Result<Made, Refused> {
    if let Some(p) = name_problem(&req.name) {
        return Err(no(CreateRefusal::BadName, None, p.words()));
    }
    let parent = check_parent(&req.parent, kaava)?;
    let files = ready(&req.files, today)?;
    let dir = parent.join(&req.name);
    if std::fs::symlink_metadata(&dir).is_ok() {
        return Err(no(CreateRefusal::Exists, Some(&dir), "something is already there by that name"));
    }
    if req.init_git && inside_repo(&parent) {
        return Err(no(CreateRefusal::InsideRepo, Some(&dir), "that folder is inside a git repository: pick a folder outside it, or leave Create a git repository off"));
    }
    // `create_dir`, not `create_dir_all`: it fails if the folder appeared since the check.
    if let Err(e) = std::fs::create_dir(&dir) {
        let reason = if e.kind() == std::io::ErrorKind::AlreadyExists { CreateRefusal::Exists } else { CreateRefusal::CreateFailed };
        return Err(no(reason, Some(&dir), format!("{e}")));
    }
    if req.init_git
        && let Err(e) = init(&dir)
    {
        // An empty folder is Kaava's own and goes again; one git wrote in stays for the user.
        let _ = std::fs::remove_dir(&dir);
        let gone = !dir.exists();
        let (reason, d) = match e {
            InitError::NoGit => (CreateRefusal::NoGit, "no git on this PC: create the project without a repository, or install git".to_owned()),
            InitError::NotEmpty => (CreateRefusal::GitFailed, "the new folder wasn't empty".to_owned()),
            InitError::Failed(s) | InitError::Unexpected(s) => (CreateRefusal::GitFailed, s),
        };
        return Err(no(reason, Some(&dir), if gone { d } else { format!("{d} (the folder is left as git made it)") }));
    }
    let mut written = Vec::new();
    let mut mockups = Vec::new();
    for f in &files {
        if let Err(e) = write_new(&dir, &f.rel, &f.bytes) {
            return Err(no(CreateRefusal::Incomplete, Some(&dir), format!("{} wasn't copied: {e}", f.rel)));
        }
        written.push(f.rel.clone());
        if let Some(screen) = &f.mockup {
            mockups.push((screen.clone(), f.rel.trim_start_matches("docs/cos/").to_owned()));
        }
    }
    if !mockups.is_empty() {
        let rel = "docs/cos/mockups/index.md";
        if let Err(e) = write_new(&dir, rel, mockups_index(&mockups, today).as_bytes()) {
            return Err(no(CreateRefusal::Incomplete, Some(&dir), format!("{rel} wasn't written: {e}")));
        }
        written.push(rel.to_owned());
    }
    Ok(Made { path: dir, git: req.init_git, files: written })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screens_and_unique_names() {
        assert_eq!(screen_of(None, "Themes v2.PNG"), "themes-v2");
        assert_eq!(screen_of(Some("  "), "home.png"), "home");
        assert_eq!(screen_of(Some("Settings / Dark"), "x.png"), "settings-dark");
        assert_eq!(screen_of(None, "!!!.png"), "screen");
        let mut t = Vec::new();
        assert_eq!([unique("plan.md", &mut t), unique("PLAN.md", &mut t), unique("plan.md", &mut t)], ["plan.md", "PLAN-2.md", "plan-3.md"]);
    }

    #[test]
    fn within_compares_as_windows_does() {
        assert!(within(Path::new(r"C:\Users\u\AppData\Local\Kaava\x"), Path::new(r"c:\users\u\appdata\local\kaava\")));
        assert!(within(Path::new(r"C:\K"), Path::new(r"C:\k")));
        assert!(!within(Path::new(r"C:\Kaava2"), Path::new(r"C:\Kaava")));
        assert_eq!(plain(Path::new(r"\\?\C:\Work")), PathBuf::from(r"C:\Work"));
    }

    #[test]
    fn the_index_is_one_block_the_reader_takes() {
        let text = mockups_index(&[("home".into(), "mockups/2026-11-29-home.png".into())], "2026-11-29");
        assert!(text.contains("```kaava-mockups\n{\"mockups\":[{\"added\":\"2026-11-29\",\"file\":\"mockups/2026-11-29-home.png\",\"screen\":\"home\",\"source\":\"new project\"}],\"v\":1}\n```"), "{text}");
    }
}
