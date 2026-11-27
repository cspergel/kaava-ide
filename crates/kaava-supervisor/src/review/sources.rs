//! Where a review's facts come from (the review cards plan, Task 3; §2.3), read-only:
//! - **the transcript's window** ([`read_window`]): from the checkpoint's offset (or the start) to
//!   the end, at most [`transcript::MAX_BACK`], the lead's and its subagents' files: the prompts
//!   (the brief's filter), the edit calls with their times, what the brief calls lost or in
//!   flight, the subagents whose end said failed, a `--worktree` session's base. Held in memory
//!   only while the review is built (D11);
//! - **the radar's touch index** ([`Touches`]): this session's files still dirty, and who else
//!   edited them;
//! - **git** ([`git_facts`]), through `git.rs` only: `diff-index --numstat` twice, `rev-list
//!   --count`, `status --porcelain=v2` (four spawns at once, at card open, cached); the operation from the
//!   state files, the stash from its reflog (no spawn).

use std::{
    collections::HashSet,
    io::{self, Read, Seek, SeekFrom},
    path::Path,
};

use kaava_ipc::{SessionId, TouchedFile, review::ChangesUnknown};
use serde_json::Value;

use super::assemble::{Edit, GitFacts};
use crate::{
    agents::claude::{brief, clock, transcript},
    git,
    repo::GitFiles,
};

/// The radar's touch index, as the review reads it: the files a session's agents edited since
/// each was last clean. `crate::radar::Radar` is the real one; tests give their own.
pub trait Touches {
    fn touched_files(&self, session: SessionId) -> Vec<TouchedFile>;
}

impl Touches for crate::radar::Radar {
    fn touched_files(&self, session: SessionId) -> Vec<TouchedFile> {
        crate::radar::Radar::touched_files(self, session)
    }
}

/// No index (a session the radar does not follow).
pub struct NoTouches;

impl Touches for NoTouches {
    fn touched_files(&self, _: SessionId) -> Vec<TouchedFile> {
        Vec::new()
    }
}

/// What the window of a transcript says.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WindowRead {
    pub prompts: Vec<String>,
    pub edits: Vec<Edit>,
    pub lost: u32,
    pub interrupted: u32,
    pub failed_children: u32,
    /// A `--worktree` session's `originalHeadCommit`.
    pub worktree_origin: Option<String>,
    /// The window's first record's time.
    pub first_at: Option<u64>,
    /// Records parsed whole (V6: only the first and those that may be a prompt).
    pub parsed: u32,
}

const EDIT_TOOLS: [&str; 4] = ["Write", "Edit", "MultiEdit", "NotebookEdit"];

/// The bytes of `path` from `from` to its end, at most [`transcript::MAX_BACK`] of them (its end).
fn window_bytes(path: &Path, from: u64) -> io::Result<transcript::Window> {
    let mut f = std::fs::File::open(path)?;
    let len = f.metadata()?.len();
    let start = from.min(len).max(len.saturating_sub(transcript::MAX_BACK));
    // One byte before, to tell whether `start` begins a line.
    let at = start.saturating_sub(1);
    f.seek(SeekFrom::Start(at))?;
    let mut bytes = Vec::new();
    f.take(len - at).read_to_end(&mut bytes)?;
    let cut = start > 0 && bytes.first() != Some(&b'\n');
    if start > 0 && !cut {
        bytes.remove(0);
    }
    Ok(transcript::Window { bytes, cut, len })
}

/// An edit call's file: `file_path` (or `notebook_path`), made absolute against the record's `cwd`.
fn edit_path(input: &Value, cwd: Option<&str>) -> Option<String> {
    let p = input.get("file_path").or_else(|| input.get("notebook_path")).and_then(Value::as_str)?;
    let path = Path::new(p);
    Some(if path.is_absolute() { p.to_owned() } else { Path::new(cwd?).join(path).to_string_lossy().into_owned() })
}

/// The edit calls in `w`'s records of conversation `conv`, each with its time, by `child`.
fn edits_of(w: &transcript::Window, conv: &str, child: Option<&str>, since: Option<u64>, out: &mut Vec<Edit>) {
    let needle = memchr::memmem::Finder::new(b"\"tool_use\"");
    for line in w.records().filter(|l| needle.find(l).is_some()) {
        let Ok(r) = serde_json::from_slice::<Value>(line) else { continue };
        if r.get("type").and_then(Value::as_str) != Some("assistant") || r.get("sessionId").and_then(Value::as_str).is_some_and(|s| s != conv) {
            continue;
        }
        let Some(at) = r.get("timestamp").and_then(Value::as_str).and_then(clock::parse) else { continue };
        if since.is_some_and(|s| at < s) {
            continue;
        }
        let cwd = r.get("cwd").and_then(Value::as_str);
        let Some(Value::Array(blocks)) = r.get("message").and_then(|m| m.get("content")) else { continue };
        for c in blocks {
            let name = c.get("name").and_then(Value::as_str).unwrap_or("");
            if c.get("type").and_then(Value::as_str) == Some("tool_use")
                && EDIT_TOOLS.contains(&name)
                && let Some(path) = c.get("input").and_then(|i| edit_path(i, cwd))
            {
                out.push(Edit { path, at, child: child.map(str::to_owned) });
            }
        }
    }
}

/// Reads the window of conversation `conv`'s transcript at `path` from byte `from` (see the module
/// docs). Subagents' files (`<conv>/subagents/agent-*.jsonl`) give their edit calls from
/// `since` (the window's start time) on, each marked with its subagent's description.
pub fn read_window(path: &Path, from: u64, conv: &str, since: Option<u64>) -> io::Result<WindowRead> {
    let w = window_bytes(path, from)?;
    let b = brief::build(&w, conv);
    let mut out = WindowRead { lost: b.lost.len() as u32, interrupted: u32::from(b.in_flight.is_some()), worktree_origin: b.git_base, ..WindowRead::default() };
    // Each record is parsed whole only while the first time is unknown, and then only if it may
    // be a prompt (a `user` record names the word): an API request's blob, a tool's output and
    // the assistant's turns (most of a 64 MiB window's bytes) are skipped by one substring search.
    let user = memchr::memmem::Finder::new(b"\"user\"");
    for line in w.records() {
        if out.first_at.is_some() && user.find(line).is_none() {
            continue;
        }
        out.parsed += 1;
        let Ok(r) = serde_json::from_slice::<Value>(line) else { continue };
        if r.get("sessionId").and_then(Value::as_str).is_some_and(|s| s != conv) {
            continue;
        }
        if out.first_at.is_none() {
            out.first_at = r.get("timestamp").and_then(Value::as_str).and_then(clock::parse);
        }
        if r.get("type").and_then(Value::as_str) == Some("user")
            && !r.get("isSidechain").and_then(Value::as_bool).unwrap_or(false)
            && let Some(p) = brief::prompt(&r)
        {
            out.prompts.push(brief::cap(&p, super::assemble::PROMPT_CAP));
        }
    }
    edits_of(&w, conv, None, None, &mut out.edits);
    out.failed_children = crate::agents::claude::tail::events(&w.bytes, conv)
        .iter()
        .filter(|e| matches!(e, crate::agents::claude::tail::Event::TaskNotification { status: Some(s), .. } if matches!(s.as_str(), "failed" | "error" | "errored" | "killed")))
        .count() as u32;
    let subs = path.with_extension("").join("subagents");
    if let Ok(dir) = std::fs::read_dir(&subs) {
        for e in dir.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let Some(agent) = name.strip_prefix("agent-").and_then(|n| n.strip_suffix(".jsonl")) else { continue };
            let label = std::fs::read(subs.join(format!("agent-{agent}.meta.json")))
                .ok()
                .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
                .and_then(|m| m.get("description").and_then(Value::as_str).map(|d| brief::cap(d, 80)))
                .unwrap_or_else(|| agent.to_owned());
            if let Ok(sw) = window_bytes(&e.path(), 0) {
                edits_of(&sw, conv, Some(&label), since, &mut out.edits);
            }
        }
    }
    Ok(out)
}

/// The changed and untracked files, and the conflicts, of `status --porcelain=v2` (not `-z`).
pub fn parse_status(out: &str) -> (HashSet<String>, Vec<String>, u32) {
    let (mut dirty, mut untracked, mut conflicted) = (HashSet::new(), Vec::new(), 0);
    let unquote = |p: &str| p.trim().trim_matches('"').to_owned();
    for line in out.lines() {
        let f: Vec<&str> = line.splitn(11, ' ').collect();
        match f.first().copied() {
            Some("1") if f.len() >= 9 => _ = dirty.insert(unquote(&f[8..].join(" ")).to_lowercase()),
            Some("2") if f.len() >= 10 => {
                let path = f[9..].join(" ");
                _ = dirty.insert(unquote(path.split('\t').next().unwrap_or("")).to_lowercase());
            }
            Some("u") if f.len() >= 11 => {
                conflicted += 1;
                dirty.insert(unquote(f[10]).to_lowercase());
            }
            Some("?") => untracked.push(unquote(&line[2..])),
            _ => {}
        }
    }
    (dirty, untracked, conflicted)
}

/// What git says of the worktree at `files` since `base` (see the module docs). At most
/// `max_untracked` untracked files are sized.
pub fn git_facts(files: &GitFiles, base: Option<&str>, max_untracked: usize) -> Result<GitFacts, ChangesUnknown> {
    git_facts_with(files, base, max_untracked, &|repo, call| git::output(repo, call, &[]))
}

/// How [`git_facts_with`] runs one git read: its output, or `None`.
pub type RunGit<'a> = &'a (dyn Fn(&Path, &git::Call) -> Option<Vec<u8>> + Sync);

/// [`git_facts`], each read run by `run`. The four reads run at once, each a process of its own
/// (all read-only, through `git.rs`): the card waits for the slowest, not for their sum (V6). Each
/// waits below normal priority, as the review does.
pub fn git_facts_with(files: &GitFiles, base: Option<&str>, max_untracked: usize, run: RunGit<'_>) -> Result<GitFacts, ChangesUnknown> {
    use git::Call;
    let base = base.ok_or(ChangesUnknown::NoBase)?;
    let root = &files.root;
    let (raw, ignoring, log, status) = std::thread::scope(|s| {
        let read = |call: Call| {
            s.spawn(move || {
                let _low = crate::session::BelowNormal::enter();
                run(root, &call)
            })
        };
        let raw = read(Call::DiffNumstat { base: base.to_owned(), ignore_cr: false });
        let ignoring = read(Call::DiffNumstat { base: base.to_owned(), ignore_cr: true });
        let log = read(Call::LogCount { base: base.to_owned() });
        let status = run(root, &Call::Status);
        (raw.join().ok().flatten(), ignoring.join().ok().flatten(), log.join().ok().flatten(), status)
    });
    let (raw, ignoring) = (raw.ok_or(ChangesUnknown::GitFailed)?, ignoring.ok_or(ChangesUnknown::GitFailed)?);
    let stats = git::join_eol(git::parse_numstat(&raw), &git::parse_numstat(&ignoring));
    let commits = log.and_then(|o| String::from_utf8_lossy(&o).lines().next()?.trim().parse().ok());
    let status = String::from_utf8_lossy(&status.ok_or(ChangesUnknown::GitFailed)?).lines().collect::<Vec<_>>().join("\n");
    let (dirty, untracked, conflicted) = parse_status(&status);
    let untracked = untracked
        .into_iter()
        .take(max_untracked)
        .map(|p| {
            let bytes = std::fs::metadata(root.join(p.replace('/', "\\"))).ok().filter(|m| m.is_file()).map(|m| m.len());
            (p, bytes)
        })
        .collect();
    Ok(GitFacts { stats, commits, untracked, dirty, conflicted, op: crate::repo::op(&files.git_dir) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_status_gives_its_changed_untracked_and_conflicted_files() {
        let out = "# branch.oid 9e6ccc40afb8c4db6689d563e9679e47f21c10cf\n\
                   1 .M N... 100644 100644 100644 a b src/Edited.rs\n\
                   1 M. N... 100644 100644 100644 a b with space.rs\n\
                   2 R. N... 100644 100644 100644 a b R100 new.rs\told.rs\n\
                   u UU N... 100644 100644 100644 100644 a b c conflict.rs\n\
                   ? notes.txt\n? \"odd name.txt\"\n? dir/\n";
        let (dirty, untracked, conflicted) = parse_status(out);
        let mut d: Vec<&str> = dirty.iter().map(String::as_str).collect();
        d.sort_unstable();
        assert_eq!(d, ["conflict.rs", "new.rs", "src/edited.rs", "with space.rs"]);
        assert_eq!(untracked, ["notes.txt", "odd name.txt", "dir/"]);
        assert_eq!(conflicted, 1);
        assert_eq!(parse_status(""), (HashSet::new(), vec![], 0));
    }

    fn rec(conv: &str, at: &str, body: &str) -> String {
        format!(r#"{{"type":"assistant","sessionId":"{conv}","timestamp":"{at}","cwd":"C:\\w","message":{{"content":[{body}]}}}}"#)
    }

    /// The window's edit calls, from the offset on: a relative path made absolute against the
    /// record's cwd; a `Read` is no edit; another conversation's records are not read; a subagent's
    /// edits are marked with its description.
    #[test]
    fn a_window_gives_its_prompts_and_edit_calls() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("c.jsonl");
        let before = rec("c", "2026-11-26T10:00:00.000Z", r#"{"type":"tool_use","id":"t0","name":"Edit","input":{"file_path":"C:\\w\\old.rs"}}"#);
        let body = [
            r#"{"type":"user","sessionId":"c","timestamp":"2026-11-26T10:05:00.000Z","message":{"role":"user","content":"fix the lint"}}"#.to_owned(),
            rec("c", "2026-11-26T10:06:00.000Z", r#"{"type":"tool_use","id":"t1","name":"Edit","input":{"file_path":"src\\a.rs"}},{"type":"tool_use","id":"t2","name":"Read","input":{"file_path":"C:\\w\\b.rs"}}"#),
            rec("other", "2026-11-26T10:06:30.000Z", r#"{"type":"tool_use","id":"t3","name":"Write","input":{"file_path":"C:\\w\\x.rs"}}"#),
            r#"{"type":"user","sessionId":"c","timestamp":"2026-11-26T10:07:00.000Z","message":{"role":"user","content":"and the tests"}}"#.to_owned(),
        ];
        let text = format!("{before}\n{}\n", body.join("\n"));
        std::fs::write(&p, &text).unwrap();
        let subs = d.path().join("c").join("subagents");
        std::fs::create_dir_all(&subs).unwrap();
        std::fs::write(subs.join("agent-a1.meta.json"), r#"{"description":"Lint the reader"}"#).unwrap();
        std::fs::write(subs.join("agent-a1.jsonl"), format!("{}\n{}\n", rec("c", "2026-11-26T09:00:00.000Z", r#"{"type":"tool_use","id":"s0","name":"Write","input":{"file_path":"C:\\w\\early.rs"}}"#), rec("c", "2026-11-26T10:06:10.000Z", r#"{"type":"tool_use","id":"s1","name":"Write","input":{"file_path":"C:\\w\\sub.rs"}}"#))).unwrap();
        let since = clock::parse("2026-11-26T10:05:00.000Z");
        let w = read_window(&p, (before.len() + 1) as u64, "c", since).unwrap();
        assert_eq!(w.prompts, ["fix the lint", "and the tests"]);
        let edits: Vec<(&str, Option<&str>)> = w.edits.iter().map(|e| (e.path.as_str(), e.child.as_deref())).collect();
        assert_eq!(edits, [("C:\\w\\src\\a.rs", None), ("C:\\w\\sub.rs", Some("Lint the reader"))]);
        assert_eq!(w.first_at, since);
        // From the start: the edit before the checkpoint too.
        let all = read_window(&p, 0, "c", None).unwrap();
        assert_eq!(all.edits.iter().filter(|e| e.child.is_none()).count(), 2);
        // The boundary: an offset one byte into the first record cuts it (skipped, never guessed).
        let cut = read_window(&p, 1, "c", since).unwrap();
        assert_eq!(cut.edits.iter().filter(|e| e.child.is_none()).count(), 1);
        assert!(read_window(&d.path().join("gone.jsonl"), 0, "c", None).is_err());
    }

    /// V6: a window's records are parsed whole only until its first time is known, and then only
    /// if they may be a prompt: an API request's blob, a tool's output and the assistant's turns
    /// cost one substring search each. The prompts, the edits and the first time are the same.
    #[test]
    fn a_window_parses_only_what_may_be_a_prompt() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("c.jsonl");
        let blob = format!(r#"{{"type":"api-request-blob","sessionId":"c","blob":"{}"}}"#, "x".repeat(4096));
        let mut lines = vec![rec("c", "2026-11-26T10:00:00.000Z", r#"{"type":"text","text":"hello"}"#)];
        lines.push(r#"{"type":"user","sessionId":"c","timestamp":"2026-11-26T10:05:00.000Z","message":{"role":"user","content":"fix the lint"}}"#.to_owned());
        for i in 0..50 {
            lines.push(if i % 2 == 0 { blob.clone() } else { rec("c", "2026-11-26T10:06:00.000Z", &format!(r#"{{"type":"tool_use","id":"t{i}","name":"Edit","input":{{"file_path":"C:\\w\\f{i}.rs"}}}}"#)) });
        }
        lines.push(r#"{"type":"user","sessionId":"c","timestamp":"2026-11-26T10:07:00.000Z","message":{"role":"user","content":"and the tests"}}"#.to_owned());
        std::fs::write(&p, lines.join("\n") + "\n").unwrap();
        let w = read_window(&p, 0, "c", None).unwrap();
        assert_eq!(w.prompts, ["fix the lint", "and the tests"]);
        assert_eq!(w.first_at, clock::parse("2026-11-26T10:00:00.000Z"));
        assert_eq!(w.edits.len(), 25, "every edit call still found");
        assert_eq!(w.parsed, 3, "the first record and the two that name a user, not all 53");
    }

    /// V6: the four git reads run at once, so a card waits for the slowest spawn, not for the four
    /// in turn (each a process start, 3-5 ms of kernel time and sometimes 250 ms on this PC, plus
    /// git's own work). Each stand-in read waits (bounded) until all four are running: in turn,
    /// the most at once is 1. Their answers are put together as before.
    #[test]
    fn the_four_git_reads_run_at_once() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let (running, peak) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let run = |_: &Path, call: &git::Call| {
            let n = running.fetch_add(1, Ordering::SeqCst) + 1;
            peak.fetch_max(n, Ordering::SeqCst);
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
            while peak.load(Ordering::SeqCst) < 4 && std::time::Instant::now() < deadline {
                std::thread::yield_now();
            }
            running.fetch_sub(1, Ordering::SeqCst);
            Some(match call {
                git::Call::DiffNumstat { .. } => b"3\t1\tsrc/a.rs\0".to_vec(),
                git::Call::LogCount { .. } => b"2\n".to_vec(),
                git::Call::Status => b"# branch.head main\r\n1 .M N... 100644 100644 100644 a b src/a.rs\r\n? new.txt\r\n".to_vec(),
                _ => return None,
            })
        };
        let d = tempfile::tempdir().unwrap();
        let files = GitFiles { root: d.path().to_path_buf(), git_dir: d.path().join(".git"), common: d.path().join(".git") };
        let g = git_facts_with(&files, Some("9e6ccc40afb8c4db6689d563e9679e47f21c10cf"), 10, &run).unwrap();
        assert_eq!(peak.load(Ordering::SeqCst), 4, "the git reads ran in turn");
        assert_eq!((g.stats.len(), g.stats[0].path.as_str(), g.stats[0].eol_only, g.commits), (1, "src/a.rs", false, Some(2)));
        assert_eq!((g.dirty.into_iter().collect::<Vec<_>>(), g.untracked), (vec!["src/a.rs".to_owned()], vec![("new.txt".to_owned(), None)]));
        assert_eq!(git_facts_with(&files, None, 10, &run).err(), Some(ChangesUnknown::NoBase));
    }
}
