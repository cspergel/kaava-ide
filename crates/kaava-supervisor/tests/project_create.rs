//! New project (docs/plans/2026-11-29-new-project.md; FEATURE_PROJECT_CREATE): the folder, its
//! `git init` (the user's one exception to "Kaava never runs mutating git", decided 2026-11-29),
//! the files copied in, the binder and the record, on a real server where it matters.
//!
//! Every folder is a scratch one under the repo-safety root (`scratch_git::root()`: outside any
//! repository, never in Kaava's data); the "other repository" a test protects is a scratch one
//! too. Real git runs only there. No Claude, no window.
mod common;
mod scratch_git;

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use common::{Client, Frame};
use kaava_ipc::{
    ClientMsg, NOT_ALLOWED_FOR_ROLE, Role, ServerMsg,
    mockups::InboxFrom,
    new_project::{CreateRefusal, NewFile, NewFileKind},
};
use kaava_supervisor::{
    git::{self, InitError},
    project_new::{self, Refused, Request},
    server::{ServerConfig, serve_with},
    session::SessionManager,
    state::Store,
};
use tokio::{net::TcpListener, sync::Notify};

const TODAY: &str = "2026-11-29";
/// A 1×1 PNG.
const PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0x0d, 0x49, 0x48, 0x44, 0x52, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 0x1f, 0x15, 0xc4, 0x89, 0, 0, 0, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0xda, 0x63, 0xfc, 0xcf, 0xc0, 0x50, 0x0f, 0, 0x04, 0x85, 0x01, 0x80, 0x84, 0xa9, 0x8c, 0x21, 0, 0, 0, 0, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

/// A scratch parent folder (deleted on drop), outside any repository.
fn parent() -> tempfile::TempDir {
    let d = tempfile::Builder::new().prefix("newproj-").tempdir_in(scratch_git::root()).unwrap();
    for a in d.path().ancestors() {
        assert!(!a.join(".git").exists(), "the scratch parent is inside a repository");
    }
    d
}

fn req(parent: &Path, name: &str, init_git: bool) -> Request {
    Request { parent: parent.to_string_lossy().into_owned(), name: name.into(), init_git, files: vec![] }
}

fn entries(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    v.sort();
    v
}

/// The `git init` step that must never run.
fn never(_: &Path) -> Result<(), InitError> {
    panic!("git init ran for a refused create")
}

fn git_exe() -> PathBuf {
    git::git_exe().expect("git is installed").to_path_buf()
}

fn fake_git() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_kaava-test-fake-git"))
}

/// This process's environment with `extra` added (each replacing any of the same name).
fn env_with(extra: &[(&str, &Path)]) -> Vec<(OsString, OsString)> {
    let mut env: Vec<(OsString, OsString)> = std::env::vars_os().filter(|(k, _)| !extra.iter().any(|(n, _)| k.eq_ignore_ascii_case(n))).collect();
    env.extend(extra.iter().map(|(k, v)| (OsString::from(k), v.as_os_str().to_owned())));
    env
}

const LONG: Duration = Duration::from_secs(20);

// ---- The name and the parent ----

#[test]
fn a_name_windows_refuses_makes_nothing() {
    let p = parent();
    for name in ["", "CON", "nul.txt", "COM1", "LPT9", "a/b", r"a\b", "x:", "what?", "end.", "end ", " start", ".", "..", &"x".repeat(65), "tab\there"] {
        let r = project_new::create_with(&req(p.path(), name, true), &[], TODAY, never).unwrap_err();
        assert_eq!(r.reason, CreateRefusal::BadName, "{name:?}");
        assert!(r.detail.is_some());
    }
    assert!(entries(p.path()).is_empty(), "nothing was made");
}

#[test]
fn a_parent_that_isnt_an_absolute_existing_folder_is_refused() {
    let p = parent();
    std::fs::write(p.path().join("file.txt"), "x").unwrap();
    let missing = p.path().join("nope");
    let dotted = format!(r"{}\sub\..\other", p.path().display());
    for bad in ["relative\\folder", "", r"\\server\share", r"\no-drive", &missing.to_string_lossy(), &p.path().join("file.txt").to_string_lossy(), &dotted, "C:folder"] {
        let r = project_new::create_with(&Request { parent: bad.into(), name: "app".into(), init_git: true, files: vec![] }, &[], TODAY, never).unwrap_err();
        assert_eq!(r.reason, CreateRefusal::BadParent, "{bad:?}");
    }
    assert!(!missing.exists());
    assert_eq!(entries(p.path()), ["file.txt"]);
}

#[test]
fn a_parent_in_kaavas_data_is_refused() {
    let p = parent();
    let data = p.path().join("Kaava");
    std::fs::create_dir_all(data.join("inbox")).unwrap();
    for under in [data.clone(), data.join("inbox")] {
        let r = project_new::create_with(&req(&under, "app", false), std::slice::from_ref(&data), TODAY, never).unwrap_err();
        assert_eq!(r.reason, CreateRefusal::KaavaData, "{}", under.display());
    }
    // As Windows compares paths: another case, a trailing separator.
    let shouted = format!("{}\\", data.to_string_lossy().to_uppercase());
    let r = project_new::create_with(&Request { parent: shouted, name: "app".into(), init_git: false, files: vec![] }, std::slice::from_ref(&data), TODAY, never).unwrap_err();
    assert_eq!(r.reason, CreateRefusal::KaavaData);
    assert!(!data.join("app").exists() && !data.join("inbox").join("app").exists());
    // The real list holds %LOCALAPPDATA%\Kaava and the state folder.
    let list = project_new::kaava_data(Some(Path::new(r"D:\state")));
    assert!(list.iter().any(|d| d == Path::new(r"D:\state")));
    if let Some(l) = std::env::var_os("LOCALAPPDATA") {
        assert!(list.contains(&Path::new(&l).join("Kaava")));
    }
}

// ---- Never a folder that exists ----

#[test]
fn an_existing_folder_or_file_is_never_reused() {
    let p = parent();
    std::fs::create_dir(p.path().join("taken")).unwrap();
    std::fs::write(p.path().join("taken").join("keep.txt"), "mine").unwrap();
    std::fs::create_dir(p.path().join("Empty")).unwrap();
    std::fs::write(p.path().join("afile"), "x").unwrap();
    // Another case is the same folder on Windows.
    for name in ["taken", "TAKEN", "empty", "afile"] {
        let r = project_new::create_with(&req(p.path(), name, true), &[], TODAY, never).unwrap_err();
        assert_eq!(r.reason, CreateRefusal::Exists, "{name}");
        assert!(r.path.is_some());
    }
    assert_eq!(entries(&p.path().join("taken")), ["keep.txt"], "untouched");
    assert!(entries(&p.path().join("Empty")).is_empty(), "an empty folder is no new one either: no .git in it");
}

#[test]
fn a_repository_is_never_made_inside_another_ones_folder() {
    let outer = scratch_git::Repo::new(&[("a.txt", b"a")]);
    let before = scratch_git::snapshot(&outer.git_dir());
    let r = project_new::create_with(&req(&outer.path, "nested", true), &[], TODAY, never).unwrap_err();
    assert_eq!(r.reason, CreateRefusal::InsideRepo);
    assert!(!outer.path.join("nested").exists());
    // Without a repository it is a plain folder, as Explorer's New folder would make.
    let made = project_new::create_with(&req(&outer.path, "plain", false), &[], TODAY, never).unwrap();
    assert!(!made.git && entries(&made.path).is_empty());
    assert_eq!(scratch_git::snapshot(&outer.git_dir()), before, "the outer repository's .git is untouched");
}

// ---- git init: exactly that, with no GIT_* variable ----

#[test]
fn git_init_runs_exactly_init_in_the_new_folder_with_no_git_variables() {
    let p = parent();
    let out = p.path().join("argv.txt");
    let env = env_with(&[("GIT_DIR", Path::new(r"C:\elsewhere\.git")), ("git_work_tree", Path::new(r"C:\elsewhere")), ("GIT_INDEX_FILE", Path::new(r"C:\x")), ("GIT_CONFIG_GLOBAL", Path::new(r"C:\g")), ("KAAVA_FAKE_GIT", &PathBuf::from(format!("record:{}", out.display())))]);
    let made = project_new::create_with(&req(p.path(), "app", true), &[], TODAY, |d| git::init_with(&fake_git(), d, env.clone(), LONG)).unwrap();
    let rec = std::fs::read_to_string(&out).unwrap();
    let lines: Vec<&str> = rec.lines().collect();
    assert_eq!(lines.iter().filter(|l| l.starts_with("arg ")).collect::<Vec<_>>(), [&"arg init"], "{rec}");
    assert_eq!(lines.iter().filter(|l| l.starts_with("env ")).collect::<Vec<_>>(), [&"env GIT_TERMINAL_PROMPT"], "every GIT_* scrubbed, in any case: {rec}");
    assert!(lines.contains(&format!("cwd {}", made.path.display()).as_str()), "{rec}");
    // The seam itself: the argv and the variables it hands the process.
    let c = git::init_command(Path::new("git.exe"), &made.path, env.clone());
    assert_eq!(git::argv(&c), ["init"]);
    let vars: Vec<String> = c.get_envs().filter_map(|(k, v)| v.map(|_| k.to_string_lossy().into_owned())).filter(|k| k.to_ascii_uppercase().starts_with("GIT_")).collect();
    assert_eq!(vars, ["GIT_TERMINAL_PROMPT"]);
    assert!(git::is_git_var("Git_Dir".as_ref()) && !git::is_git_var("GITHUB_TOKEN".as_ref()) && !git::is_git_var("PATH".as_ref()));
}

/// The scrub, with the real git: `GIT_DIR` (and its friends) aimed at another repository in this
/// process's environment. Without the scrub git re-initialises that one and leaves the new folder
/// empty (the control, proving the trap is real); with it, the other repository is untouched to
/// the byte and the new folder has its own `.git`.
#[test]
fn git_dir_in_the_environment_never_reaches_another_repository() {
    let other = scratch_git::Repo::new(&[("README.md", b"other\n")]);
    let before = scratch_git::snapshot(&other.path);
    let stolen_parent = parent();
    let stolen = stolen_parent.path().join("stolen.git");
    let aimed = env_with(&[("GIT_DIR", &other.git_dir()), ("GIT_WORK_TREE", &other.path), ("GIT_INDEX_FILE", &other.git_dir().join("index"))]);
    let fresh = env_with(&[("GIT_DIR", &stolen)]);

    // The control: plain `git init` with that environment goes elsewhere.
    let control = parent();
    let c1 = control.path().join("c1");
    std::fs::create_dir(&c1).unwrap();
    let st = std::process::Command::new(git_exe()).arg("init").current_dir(&c1).env_clear().envs(fresh.clone()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().unwrap();
    assert!(st.success());
    assert!(stolen.join("HEAD").is_file(), "control: GIT_DIR made git write a repository elsewhere");
    assert!(entries(&c1).is_empty(), "control: and nothing in the folder it ran in");
    std::fs::remove_dir_all(&stolen).unwrap();

    // Kaava's step, with each environment.
    let p = parent();
    for (name, env) in [("aimed", aimed), ("fresh", fresh)] {
        let made = project_new::create_with(&req(p.path(), name, true), &[], TODAY, |d| git::init_with(&git_exe(), d, env.clone(), LONG)).unwrap();
        assert!(made.git);
        assert_eq!(entries(&made.path), [".git"]);
        assert!(made.path.join(".git").join("HEAD").is_file());
        git::only_dot_git(&made.path).unwrap();
    }
    assert_eq!(scratch_git::snapshot(&other.path), before, "the other repository is untouched");
    assert!(!stolen.exists(), "and GIT_DIR made nothing elsewhere");
}

// ---- Nothing but .git ----

#[test]
fn a_git_that_leaves_anything_but_dot_git_is_a_failure() {
    let p = parent();
    let run = |name: &str, mode: &str, timeout: Duration| -> Refused {
        let env = env_with(&[("KAAVA_FAKE_GIT", Path::new(mode))]);
        project_new::create_with(&req(p.path(), name, true), &[], TODAY, |d| git::init_with(&fake_git(), d, env, timeout)).unwrap_err()
    };
    let extra = run("extra", "extra", LONG);
    assert_eq!(extra.reason, CreateRefusal::GitFailed);
    assert!(extra.detail.as_deref().unwrap().contains("not just .git"), "{extra:?}");
    assert!(p.path().join("extra").join("stray.txt").exists(), "left as git made it, for the user to see");
    let file = run("gitfile", "gitfile", LONG);
    assert_eq!(file.reason, CreateRefusal::GitFailed);
    assert!(file.detail.as_deref().unwrap().contains("not a plain folder"), "{file:?}");
    let failed = run("failed", "fail", LONG);
    assert_eq!(failed.reason, CreateRefusal::GitFailed);
    assert!(failed.detail.as_deref().unwrap().starts_with("fatal: cannot init here"), "{failed:?}");
    assert!(!p.path().join("failed").exists(), "an empty folder of Kaava's own goes again");
    let hung = run("hung", "hang", Duration::from_millis(400));
    assert!(hung.detail.as_deref().unwrap().contains("too long"), "{hung:?}");
    // The check on its own.
    let d = p.path().join("check");
    std::fs::create_dir_all(d.join(".git")).unwrap();
    assert!(git::only_dot_git(&d).unwrap_err().contains("HEAD"));
    std::fs::write(d.join(".git").join("HEAD"), "ref: refs/heads/main\n").unwrap();
    git::only_dot_git(&d).unwrap();
    std::fs::write(d.join("README.md"), "x").unwrap();
    assert!(git::only_dot_git(&d).is_err());
    // A folder that isn't empty is never handed to git at all.
    assert_eq!(git::init_with(&fake_git(), &d, env_with(&[("KAAVA_FAKE_GIT", Path::new("fail"))]), LONG), Err(InitError::NotEmpty));
}

// ---- The files ----

#[test]
fn plans_and_mockups_go_where_the_chief_of_staff_reads_them() {
    let p = parent();
    let drop = parent();
    std::fs::write(drop.path().join("plan.md"), "# The plan\n").unwrap();
    std::fs::write(drop.path().join("home.png"), PNG).unwrap();
    use base64::Engine as _;
    let b64 = base64::engine::general_purpose::STANDARD.encode(PNG);
    let mut r = req(p.path(), "app", true);
    r.files = vec![
        NewFile { name: "plan.md".into(), from: InboxFrom::Path(drop.path().join("plan.md").to_string_lossy().into_owned()), kind: NewFileKind::Plan, screen: None },
        NewFile { name: "Plan.md".into(), from: InboxFrom::Bytes(base64::engine::general_purpose::STANDARD.encode("second")), kind: NewFileKind::Plan, screen: None },
        NewFile { name: "home.png".into(), from: InboxFrom::Path(drop.path().join("home.png").to_string_lossy().into_owned()), kind: NewFileKind::Mockup, screen: None },
        NewFile { name: "pasted.png".into(), from: InboxFrom::Bytes(b64), kind: NewFileKind::Mockup, screen: Some("Settings Dark".into()) },
    ];
    let made = project_new::create_with(&r, &[], TODAY, |d| git::init_with(&git_exe(), d, std::env::vars_os(), LONG)).unwrap();
    assert_eq!(made.files, ["docs/plans/plan.md", "docs/plans/Plan-2.md", "docs/cos/mockups/2026-11-29-home.png", "docs/cos/mockups/2026-11-29-settings-dark.png", "docs/cos/mockups/index.md"]);
    assert_eq!(std::fs::read_to_string(made.path.join(r"docs\plans\plan.md")).unwrap(), "# The plan\n");
    assert_eq!(std::fs::read(made.path.join(r"docs\cos\mockups\2026-11-29-home.png")).unwrap(), PNG);
    assert_eq!(entries(&made.path), [".git", "docs"], "the files beside .git, nothing committed");
    // The Chief of Staff's own reader takes the index Kaava wrote.
    let mut headers = Default::default();
    let (list, err) = kaava_supervisor::cos::look::index(&made.path.join(r"docs\cos"), &mut headers);
    assert!(err.is_none(), "{err:?}");
    assert_eq!(list.iter().map(|m| (m.screen.as_str(), m.file.as_str(), m.missing, m.w)).collect::<Vec<_>>(), [("home", "mockups/2026-11-29-home.png", false, Some(1)), ("settings-dark", "mockups/2026-11-29-settings-dark.png", false, Some(1))]);
}

#[test]
fn a_bad_file_refuses_the_create_before_anything_is_made() {
    let p = parent();
    let drop = parent();
    let big = drop.path().join("big.md");
    std::fs::File::create(&big).unwrap().set_len(20 * 1024 * 1024 + 1).unwrap();
    std::fs::write(drop.path().join("fake.png"), "not a png").unwrap();
    let f = |name: &str, from: InboxFrom, kind| NewFile { name: name.into(), from, kind, screen: None };
    let path = |n: &str| InboxFrom::Path(drop.path().join(n).to_string_lossy().into_owned());
    let cases = [
        vec![f("tool.exe", InboxFrom::Bytes("AA==".into()), NewFileKind::Plan)],
        vec![f("home.png", InboxFrom::Bytes("AA==".into()), NewFileKind::Plan)],
        vec![f("big.md", path("big.md"), NewFileKind::Plan)],
        vec![f("fake.png", path("fake.png"), NewFileKind::Mockup)],
        vec![f("gone.md", path("gone.md"), NewFileKind::Plan)],
        vec![f("rel.md", InboxFrom::Path("rel.md".into()), NewFileKind::Plan)],
        vec![f("bad.md", InboxFrom::Bytes("***".into()), NewFileKind::Plan)],
        vec![f("CON.md", InboxFrom::Bytes("AA==".into()), NewFileKind::Plan)],
        (0..11).map(|i| f(&format!("p{i}.md"), InboxFrom::Bytes("AA==".into()), NewFileKind::Plan)).collect(),
    ];
    for files in cases {
        let mut r = req(p.path(), "app", true);
        r.files = files.clone();
        let e = project_new::create_with(&r, &[], TODAY, never).unwrap_err();
        assert_eq!(e.reason, CreateRefusal::BadFile, "{files:?}");
    }
    assert!(entries(p.path()).is_empty(), "nothing was made");
}

// ---- On a real server ----

const TOKEN: &str = "project-create-token-project-create-token-project-create-01234567";

async fn welcome(port: u16, role: Option<Role>) -> (Client, Vec<String>) {
    let mut c = Client::connect_raw(port).await;
    c.send(&ClientMsg::Hello { token: TOKEN.into(), role }).await;
    match c.next().await {
        Frame::Msg(ServerMsg::Welcome { features, .. }) => (c, features),
        other => panic!("expected welcome, got {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_create_on_the_server_makes_the_folder_its_repository_and_its_project_and_records_it() {
    common::bundled_conpty();
    let state = tempfile::tempdir().unwrap();
    let store = Arc::new(Store::open(state.path()).unwrap());
    let manager = Arc::new(SessionManager::new(1 << 20).with_store(Arc::clone(&store)).unwrap());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let task = tokio::spawn(serve_with(listener, TOKEN.into(), Arc::clone(&manager), Arc::new(Notify::new()), ServerConfig::default()));
    let (mut c, features) = welcome(port, None).await;
    assert!(features.iter().any(|f| f == kaava_ipc::FEATURE_PROJECT_CREATE), "{features:?}");
    let p = parent();

    // The phone's bridge can't: refused for its role, and nothing is made.
    let (mut b, _) = welcome(port, Some(Role::Bridge)).await;
    b.send(&ClientMsg::ProjectCreate { parent: p.path().to_string_lossy().into_owned(), name: "from-phone".into(), init_git: true, files: vec![] }).await;
    assert_eq!(b.expect_error().await, NOT_ALLOWED_FOR_ROLE);
    assert!(!p.path().join("from-phone").exists());

    c.send(&ClientMsg::ProjectCreate { parent: p.path().to_string_lossy().into_owned(), name: "shop".into(), init_git: true, files: vec![NewFile { name: "plan.md".into(), from: InboxFrom::Bytes("IyBTaG9w".into()), kind: NewFileKind::Plan, screen: None }] }).await;
    let got = c.expect(|m| matches!(m, ServerMsg::ProjectCreated { .. } | ServerMsg::ProjectCreateRefused { .. })).await;
    let ServerMsg::ProjectCreated { path, git, binder_id, files } = got else { panic!("{got:?}") };
    let dir = PathBuf::from(&path);
    assert!(git && dir.join(".git").join("HEAD").is_file());
    assert_eq!(files, ["docs/plans/plan.md"]);
    assert_eq!(std::fs::read_to_string(dir.join(r"docs\plans\plan.md")).unwrap(), "# Shop");
    let binder_id = binder_id.expect("added as a project");
    c.send(&ClientMsg::WatchBinders).await;
    let listed = c.expect(|m| matches!(m, ServerMsg::Binders { .. })).await;
    let ServerMsg::Binders { binders } = listed else { unreachable!() };
    let b = binders.iter().find(|b| b.id == binder_id).expect("the binder");
    assert_eq!(b.name.as_deref(), Some("shop"));
    assert!(b.roots.iter().any(|r| r.path.eq_ignore_ascii_case(&path)), "{b:?}");

    // Again: the folder exists now, so nothing is touched.
    c.send(&ClientMsg::ProjectCreate { parent: p.path().to_string_lossy().into_owned(), name: "shop".into(), init_git: true, files: vec![] }).await;
    let again = c.expect(|m| matches!(m, ServerMsg::ProjectCreated { .. } | ServerMsg::ProjectCreateRefused { .. })).await;
    assert!(matches!(again, ServerMsg::ProjectCreateRefused { reason: CreateRefusal::Exists, .. }), "{again:?}");

    // The record: both, the second refused.
    let rows = store
        .exec(|db| {
            let mut st = db.conn().prepare("SELECT path, git, files, outcome FROM project_creates ORDER BY id")?;
            let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?, r.get::<_, i64>(2)?, r.get::<_, String>(3)?)))?.collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        })
        .unwrap();
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert_eq!((rows[0].1, rows[0].2, rows[0].3.as_str()), (true, 1, "created"));
    assert!(rows[0].0.eq_ignore_ascii_case(&path));
    assert_eq!(rows[1].3, "exists");
    c.close().await;
    task.abort();
    let _ = task.await;
}
