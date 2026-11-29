//! Resume (Phase 1 plan, Task 11; C§6): the checks before a Claude conversation is resumed, and
//! the **only** place in the code that builds `--resume` and `--fork-session` (the parity guard,
//! E14, holds every other file to that). Never `--continue` (D10), never `--session-id`, no flag or
//! variable added.
//!
//! The checks, in order, each with its refusal:
//! 1. the tab is linked ([`Refused::NotLinked`]: the UI offers Choose conversation…);
//! 2. a transcript exists for the id ([`Refused::NoTranscript`]);
//! 3. no live process holds the id: any pid file in `sessions/` naming it whose process is alive
//!    with that `procStart` is a writer ([`Refused::Live`], told apart by the caller as one of
//!    Kaava's own tabs or another terminal). Never a second writer (D8);
//! 4. the folder: the link's `cwd`, else the start folder (E2E run 3: a resumed tab), when it is a
//!    Claude worktree that is still there (the Chief of
//!    Staff's E2E run 2, 2026-11-28: a worktree session's transcript moves to the main checkout's
//!    folder on exit and says it relocated there, but the session worked, and works on, in its
//!    worktree), else the transcript's last `relocatedCwd`, else the link's `cwd`, else the tab's
//!    start folder (D7), spelled exactly as recorded, and still there ([`Refused::FolderMissing`]).

use std::path::Path;

use super::{locate, pidfile, worktree};

/// What a Resume runs, why one is refused, and where it may resume: the neutral types (the
/// adapters plan, Task A4), by their names here. `Mode::Resume` is `claude --resume <id>`,
/// `Mode::Fork` `claude --resume <id> --fork-session` (another writer holds it), `Mode::Choose`
/// `claude --resume`, Claude's own picker (the tab is not linked).
pub use crate::agents::{ResumeChecked as Checked, ResumeMode as Mode, ResumeRefused as Refused};

/// Claude's arguments for `mode` (`id`: the conversation; unused by [`Mode::Choose`]).
pub fn args(mode: Mode, id: &str) -> Vec<String> {
    match mode {
        Mode::Resume => vec!["--resume".into(), id.into()],
        Mode::Fork => vec!["--resume".into(), id.into(), "--fork-session".into()],
        Mode::Choose => vec!["--resume".into()],
    }
}

/// The checks (see the module docs). `alive(pid, proc_start)`: that process is running.
pub fn check(claude: &Path, id: Option<&str>, link_cwd: Option<&str>, start_cwd: Option<&str>, alive: &dyn Fn(u32, u64) -> bool) -> Result<Checked, Refused> {
    let id = id.filter(|i| crate::state::records::is_uuid(i)).ok_or(Refused::NotLinked)?;
    let transcript = locate::transcript(claude, id, link_cwd.or(start_cwd)).ok_or(Refused::NoTranscript)?;
    if let Some(pid) = writer(claude, id, alive) {
        return Err(Refused::Live { pid });
    }
    // A Claude worktree that is still there, the link's first, else the start folder's (E2E run 3: a
    // resumed tab, ended by a clean `/exit`, had no link row, and its relocated cwd won).
    let in_worktree = |l: &&str| worktree::worktree_home(Path::new(l)).is_some() && Path::new(l).is_dir();
    let own = link_cwd.filter(in_worktree).or_else(|| start_cwd.filter(in_worktree)).map(str::to_owned);
    let folder = own.or_else(|| locate::relocated_cwd(&transcript)).or_else(|| link_cwd.map(str::to_owned)).or_else(|| start_cwd.map(str::to_owned)).ok_or(Refused::NoTranscript)?;
    if !Path::new(&folder).is_dir() {
        return Err(Refused::FolderMissing { folder });
    }
    Ok(Checked { id: id.to_owned(), folder })
}

/// A live process holding conversation `id`: a pid file naming it whose process is alive with its
/// creation time. A stale file (a dead process, or one whose PID was reused) is no writer.
fn writer(claude: &Path, id: &str, alive: &dyn Fn(u32, u64) -> bool) -> Option<u32> {
    let entries = std::fs::read_dir(claude.join("sessions")).ok()?;
    for e in entries.flatten() {
        let name = e.file_name();
        let Some(pid) = name.to_str().and_then(|n| n.strip_suffix(".json")).and_then(|n| n.parse::<u32>().ok()) else { continue };
        let Ok(bytes) = std::fs::read(e.path()) else { continue };
        if let pidfile::Read::File(f) = pidfile::parse(&bytes, pid)
            && f.session_id == id
            && alive(f.pid, f.proc_start)
        {
            return Some(pid);
        }
    }
    None
}

/// Whether process `pid` is running and was created at `proc_start` (FILETIME ticks).
pub fn alive(pid: u32, proc_start: u64) -> bool {
    kaava_ipc::endpoint::process_started(pid) == Some(proc_start)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::agents::claude::folder;

    const A: &str = "475f712f-ca6b-429a-b5e9-acf779222fa9";
    const G: &str = "12defb8e-6b59-489a-a48b-d928938494d6";

    /// A scratch Claude folder with `fixture` as `cwd`'s transcript of `id`, and a real folder to
    /// stand for `cwd` (the transcript's own records name `C:\Users\USER\…`).
    fn claude(cwd: &str, id: &str, fixture: &str) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path().join("projects").join(folder::encode(cwd));
        std::fs::create_dir_all(&d).unwrap();
        let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude-sessions").join(fixture);
        std::fs::write(d.join(format!("{id}.jsonl")), std::fs::read(src).unwrap()).unwrap();
        dir
    }

    fn pid_file(claude: &Path, pid: u32, proc_start: u64, id: &str) {
        let s = claude.join("sessions");
        std::fs::create_dir_all(&s).unwrap();
        std::fs::write(s.join(format!("{pid}.json")), format!(r#"{{"pid":{pid},"sessionId":"{id}","procStart":"{proc_start}"}}"#)).unwrap();
    }

    const NOBODY: &dyn Fn(u32, u64) -> bool = &|_, _| false;

    /// A process is a writer only if it runs with the creation time its pid file names: this test's
    /// own process with its own time is; with another time (a reused PID) it is not.
    #[test]
    fn alive_needs_the_pid_and_its_creation_time() {
        let pid = std::process::id();
        let start = kaava_ipc::endpoint::process_started(pid).expect("its own creation time");
        assert!(alive(pid, start));
        assert!(!alive(pid, start - 1), "a stale file of a reused PID counted live");
        assert!(!alive(pid, 0));
    }

    #[test]
    fn the_argv_of_each_mode_exactly() {
        assert_eq!(args(Mode::Resume, A), ["--resume", A]);
        assert_eq!(args(Mode::Fork, A), ["--resume", A, "--fork-session"]);
        assert_eq!(args(Mode::Choose, A), ["--resume"]);
    }

    #[test]
    fn not_linked_and_an_id_that_is_not_a_uuid_are_refused() {
        let work = tempfile::tempdir().unwrap();
        let c = claude(&work.path().to_string_lossy(), A, "clear-then-killed-mid-tool.jsonl");
        assert_eq!(check(c.path(), None, None, None, NOBODY), Err(Refused::NotLinked));
        assert_eq!(check(c.path(), Some("..\\x"), None, None, NOBODY), Err(Refused::NotLinked));
    }

    #[test]
    fn no_transcript_is_refused() {
        let c = tempfile::tempdir().unwrap();
        assert_eq!(check(c.path(), Some(A), Some(r"C:\x"), None, NOBODY), Err(Refused::NoTranscript));
    }

    #[test]
    fn a_live_writer_is_refused_and_a_stale_file_is_not_one() {
        let work = tempfile::tempdir().unwrap();
        let cwd = work.path().to_string_lossy().into_owned();
        let c = claude(&cwd, A, "clear-then-killed-mid-tool.jsonl");
        pid_file(c.path(), 777, 5, A);
        let live: &dyn Fn(u32, u64) -> bool = &|pid, start| pid == 777 && start == 5;
        assert_eq!(check(c.path(), Some(A), Some(&cwd), None, live), Err(Refused::Live { pid: 777 }));
        let reused: &dyn Fn(u32, u64) -> bool = &|pid, start| pid == 777 && start == 6;
        assert_eq!(check(c.path(), Some(A), Some(&cwd), None, reused).map(|k| k.id), Ok(A.to_owned()), "a stale file counted as a writer");
        pid_file(c.path(), 778, 5, "2488c0af-87b6-4c99-9c91-69d76b18fc88");
        let other: &dyn Fn(u32, u64) -> bool = &|pid, _| pid == 778;
        assert!(check(c.path(), Some(A), Some(&cwd), None, other).is_ok(), "another conversation's writer");
    }

    /// The folder: the link's cwd, spelled exactly as recorded (lower case kept), else the start
    /// folder; missing: refused, naming it.
    #[test]
    fn the_folder_is_the_links_as_spelled_else_the_start_folder() {
        let work = tempfile::tempdir().unwrap();
        let cwd = work.path().to_string_lossy().into_owned();
        let lower = cwd.to_lowercase();
        let c = claude(&cwd, A, "clear-then-killed-mid-tool.jsonl");
        assert_eq!(check(c.path(), Some(A), Some(&lower), None, NOBODY).unwrap().folder, lower, "canonicalized");
        assert_eq!(check(c.path(), Some(A), None, Some(&cwd), NOBODY).unwrap().folder, cwd);
        let gone = format!("{cwd}\\gone");
        assert_eq!(check(c.path(), Some(A), Some(&gone), Some(&cwd), NOBODY), Err(Refused::FolderMissing { folder: gone }));
    }

    /// A kept worktree's session resumes where it relocated (the main checkout), not where the
    /// pid file last said: here the fixture's `C:\Users\USER\scratch\g`, which is not on this PC.
    #[test]
    fn relocated_cwd_comes_before_the_links() {
        let work = tempfile::tempdir().unwrap();
        let cwd = work.path().to_string_lossy().into_owned();
        let c = claude(r"C:\Users\USER\scratch\g", G, "worktree-subagent-compact-relocated.jsonl");
        assert_eq!(check(c.path(), Some(G), Some(&cwd), None, NOBODY), Err(Refused::FolderMissing { folder: r"C:\Users\USER\scratch\g".into() }));
    }

    /// E2E run 2 (2026-11-28): a worktree lead's transcript moved to the main checkout's folder on
    /// exit (relocated there), and Resume started it in the project folder: Kaava lost the lead's
    /// worktree. A link in a Claude worktree that is still there resumes there; once that worktree
    /// is gone, where it relocated.
    #[test]
    fn a_worktree_session_resumes_in_its_worktree_while_it_is_there() {
        let repo = tempfile::tempdir().unwrap();
        let wt = worktree::folder(repo.path(), "kaava-s03-cos-g");
        std::fs::create_dir_all(&wt).unwrap();
        let wt = wt.to_string_lossy().into_owned();
        let c = claude(r"C:\Users\USER\scratch\g", G, "worktree-subagent-compact-relocated.jsonl");
        assert_eq!(check(c.path(), Some(G), Some(&wt), Some(&repo.path().to_string_lossy()), NOBODY).unwrap().folder, wt, "the relocated main checkout won");
        std::fs::remove_dir_all(&wt).unwrap();
        assert_eq!(check(c.path(), Some(G), Some(&wt), None, NOBODY), Err(Refused::FolderMissing { folder: r"C:\Users\USER\scratch\g".into() }), "a worktree that is gone: where it relocated");
    }

    /// E2E run 3 (2026-11-28): the lead, resumed by Load the team (started in its worktree), ended
    /// with a clean `/exit`; Claude moved its transcript to the main checkout's folder and said it
    /// relocated there. Its tab had no link row, so Resume knew only its start folder, and the
    /// relocated main checkout won. A start folder in a Claude worktree that is still there wins too.
    #[test]
    fn a_resumed_tab_with_no_link_resumes_in_the_worktree_it_started_in() {
        let repo = tempfile::tempdir().unwrap();
        let wt = worktree::folder(repo.path(), "kaava-s03-cos-g");
        std::fs::create_dir_all(wt.join("src")).unwrap();
        let wt = wt.to_string_lossy().into_owned();
        let c = claude(r"C:\Users\USER\scratch\g", G, "worktree-subagent-compact-relocated.jsonl");
        assert_eq!(check(c.path(), Some(G), None, Some(&wt), NOBODY).unwrap().folder, wt, "the relocated main checkout won over the worktree");
        // A plain start folder (no worktree) still comes after where it relocated.
        let plain = repo.path().to_string_lossy().into_owned();
        assert_eq!(check(c.path(), Some(G), None, Some(&plain), NOBODY), Err(Refused::FolderMissing { folder: r"C:\Users\USER\scratch\g".into() }));
        std::fs::remove_dir_all(&wt).unwrap();
        assert_eq!(check(c.path(), Some(G), None, Some(&wt), NOBODY), Err(Refused::FolderMissing { folder: r"C:\Users\USER\scratch\g".into() }), "gone: where it relocated");
    }
}
