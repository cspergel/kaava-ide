//! A conversation's transcript, found by its id (C§"The recommended linker", step 4), read-only:
//! `<claude>/projects/<folder(cwd)>/<id>.jsonl` first, else `<id>.jsonl` in every project folder
//! (a resume from another folder appends to the original file, L11; a worktree's transcript moves to
//! the main checkout's folder on exit, L9). A file is accepted only if its records carry that
//! `sessionId`: another program's file of the same name never is (L18).

use std::{
    fs::File,
    io::{BufRead, BufReader, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

use super::folder;

/// How many of a file's first lines are looked at for its session id.
const HEAD_LINES: usize = 64;
/// How much of a transcript's end is read for its last `relocated` record.
const TAIL_BYTES: u64 = 4 << 20;

/// The transcript of conversation `id` under Claude's folder `claude`, its working folder `cwd`
/// tried first.
pub fn transcript(claude: &Path, id: &str, cwd: Option<&str>) -> Option<PathBuf> {
    if !crate::state::records::is_uuid(id) {
        return None;
    }
    let projects = claude.join("projects");
    let name = format!("{id}.jsonl");
    let first = cwd.map(|c| projects.join(folder::encode(c)).join(&name));
    if let Some(p) = first.as_ref().filter(|p| carries(p, id)) {
        return Some(p.clone());
    }
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(&projects).ok()?.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path()).collect();
    dirs.sort();
    dirs.into_iter().map(|d| d.join(&name)).find(|p| Some(p) != first.as_ref() && carries(p, id))
}

/// Whether the file at `path` holds records of session `id`.
fn carries(path: &Path, id: &str) -> bool {
    let Ok(f) = File::open(path) else { return false };
    BufReader::new(f).lines().take(HEAD_LINES).map_while(Result::ok).any(|line| session_of(&line).as_deref() == Some(id))
}

fn session_of(line: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(line).ok()?;
    v.get("sessionId")?.as_str().map(str::to_owned)
}

/// The folder the transcript at `path` last moved its session to (`relocated.relocatedCwd`, C§3),
/// spelled as recorded; from the file's last [`TAIL_BYTES`]. A torn last line is skipped.
pub fn relocated_cwd(path: &Path) -> Option<String> {
    let mut f = File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let from = len.saturating_sub(TAIL_BYTES);
    f.seek(SeekFrom::Start(from)).ok()?;
    let mut tail = Vec::new();
    f.take(TAIL_BYTES).read_to_end(&mut tail).ok()?;
    let text = String::from_utf8_lossy(&tail);
    // Past a cut at `from`, the first line is partial: skipped.
    let lines = text.lines().skip(usize::from(from > 0));
    lines
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter(|v| v.get("type").and_then(serde_json::Value::as_str) == Some("relocated"))
        .filter_map(|v| v.get("relocatedCwd").and_then(serde_json::Value::as_str).map(str::to_owned))
        .last()
}

/// The Claude worktree the transcript at `path` last named (a `worktree-state` record's
/// `worktreeSession.worktreePath`), spelled as recorded: where a `--worktree` session worked
/// before its `/exit` moved the transcript to the main checkout's folder (whose last record names
/// none). One substring search over the file; only the matching records are parsed.
pub fn worktree_path(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    let needle = memchr::memmem::Finder::new(b"\"worktreePath\"");
    let mut last = None;
    for at in needle.find_iter(&bytes) {
        let start = bytes[..at].iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
        let end = bytes[at..].iter().position(|&b| b == b'\n').map_or(bytes.len(), |i| at + i);
        let Ok(v) = serde_json::from_slice::<serde_json::Value>(&bytes[start..end]) else { continue };
        if let Some(p) = v.get("worktreeSession").and_then(|s| s.get("worktreePath")).and_then(serde_json::Value::as_str).filter(|p| !p.is_empty()) {
            last = Some(p.to_owned());
        }
    }
    last
}

#[cfg(test)]
mod tests {
    use super::*;

    /// E2E run 4: a lead's `/exit` moved its transcript to the main checkout's folder and its last
    /// `worktree-state` names none; the worktree it worked in is still the last one named.
    #[test]
    fn a_relocated_transcript_still_names_its_worktree() {
        let c = claude(&[(r"C:\Users\USER\scratch\g", &format!("{G}.jsonl"), "worktree-subagent-compact-relocated.jsonl")]);
        let p = c.path().join("projects").join(folder::encode(r"C:\Users\USER\scratch\g")).join(format!("{G}.jsonl"));
        assert_eq!(worktree_path(&p).as_deref(), Some(r"C:\Users\USER\scratch\g\.claude\worktrees\wt1"));
        let other = c.path().join("none.jsonl");
        std::fs::write(&other, b"{\"type\":\"user\",\"cwd\":\"C:\\\\x\"}\n{\"type\":\"worktree-state\",\"worktreeSession\":null}\n").unwrap();
        assert_eq!(worktree_path(&other), None);
    }

    const A: &str = "475f712f-ca6b-429a-b5e9-acf779222fa9";
    const G: &str = "12defb8e-6b59-489a-a48b-d928938494d6";
    const NOISE: &str = "ff2a0f5f-7243-4497-aea1-9e06b7773326";

    fn fixture(name: &str) -> Vec<u8> {
        std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude-sessions").join(name)).unwrap()
    }

    /// A scratch Claude folder with `files` as `projects/<folder(cwd)>/<name>`.
    fn claude(files: &[(&str, &str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for (cwd, name, from) in files {
            let d = dir.path().join("projects").join(folder::encode(cwd));
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join(name), fixture(from)).unwrap();
        }
        dir
    }

    /// L3: in the folder of the tab's own cwd.
    #[test]
    fn l3_found_in_its_own_folder() {
        let c = claude(&[(r"C:\Users\USER\scratch\a", &format!("{A}.jsonl"), "clear-then-killed-mid-tool.jsonl")]);
        let p = transcript(c.path(), A, Some(r"C:\Users\USER\scratch\a")).expect("found");
        assert!(p.ends_with(format!("C--Users-USER-scratch-a\\{A}.jsonl")), "{}", p.display());
    }

    /// L11: resumed from another folder: still the original folder's file, by the id search.
    #[test]
    fn l11_found_from_another_folder() {
        let c = claude(&[(r"C:\Users\USER\scratch\a", &format!("{A}.jsonl"), "resumed-after-kill.jsonl")]);
        let p = transcript(c.path(), A, Some(r"C:\Users\USER\scratch\b")).expect("found by the search");
        assert!(p.to_string_lossy().contains("C--Users-USER-scratch-a"), "{}", p.display());
    }

    /// L9: a kept worktree's transcript moved to the main checkout's folder; it relocated there.
    #[test]
    fn l9_a_worktree_transcript_found_in_the_main_checkouts_folder() {
        let c = claude(&[(r"C:\Users\USER\scratch\g", &format!("{G}.jsonl"), "worktree-subagent-compact-relocated.jsonl")]);
        let p = transcript(c.path(), G, Some(r"C:\Users\USER\scratch\g\.claude\worktrees\wt1")).expect("found");
        assert_eq!(relocated_cwd(&p).as_deref(), Some(r"C:\Users\USER\scratch\g"));
        let none = claude(&[(r"C:\Users\USER\scratch\a", &format!("{A}.jsonl"), "clear-then-killed-mid-tool.jsonl")]);
        assert_eq!(relocated_cwd(&none.path().join("projects").join(folder::encode(r"C:\Users\USER\scratch\a")).join(format!("{A}.jsonl"))), None);
    }

    /// L12: the cwd in lower case: NTFS finds the folder all the same.
    #[test]
    fn l12_a_lower_case_cwd_finds_it() {
        let c = claude(&[(r"C:\Users\USER\scratch\a", &format!("{A}.jsonl"), "clear-then-killed-mid-tool.jsonl")]);
        assert!(transcript(c.path(), A, Some(r"c:\users\user\scratch\a")).is_some());
    }

    /// L18: another program's file under the id's name, in the tab's own folder, is never taken;
    /// the real one elsewhere is.
    #[test]
    fn l18_a_file_whose_records_are_another_sessions_is_never_picked() {
        let c = claude(&[(r"C:\Users\USER\scratch\a", &format!("{A}.jsonl"), "plugin-sdk-noise.jsonl")]);
        assert_eq!(transcript(c.path(), A, Some(r"C:\Users\USER\scratch\a")), None);
        let c = claude(&[
            (r"C:\Users\USER\scratch\a", &format!("{A}.jsonl"), "plugin-sdk-noise.jsonl"),
            (r"C:\Users\USER\scratch\z", &format!("{A}.jsonl"), "clear-then-killed-mid-tool.jsonl"),
        ]);
        let p = transcript(c.path(), A, Some(r"C:\Users\USER\scratch\a")).expect("the real one");
        assert!(p.to_string_lossy().contains("scratch-z"));
        let c = claude(&[(r"C:\Users\USER\scratch\a", &format!("{NOISE}.jsonl"), "plugin-sdk-noise.jsonl")]);
        assert!(transcript(c.path(), NOISE, None).is_some(), "found by its own id");
    }

    #[test]
    fn nothing_for_an_id_that_is_not_a_uuid_or_a_missing_folder() {
        let c = claude(&[(r"C:\Users\USER\scratch\a", &format!("{A}.jsonl"), "clear-then-killed-mid-tool.jsonl")]);
        assert_eq!(transcript(c.path(), "..\\..\\x", Some(r"C:\Users\USER\scratch\a")), None);
        assert_eq!(transcript(&c.path().join("absent"), A, None), None);
    }

    /// A torn last line (Claude killed mid-write) is skipped, the lines before it read.
    #[test]
    fn a_torn_tail_still_carries_its_session() {
        let c = claude(&[(r"C:\Users\USER\scratch\a", &format!("{A}.jsonl"), "truncated-mid-line.jsonl")]);
        assert!(transcript(c.path(), A, Some(r"C:\Users\USER\scratch\a")).is_some());
    }
}
