//! A project folder's Claude conversations, for Kaava's own picker (`kaava_ipc::conversations`),
//! read-only: `<claude>/projects/<folder(cwd)>/<id>.jsonl`, each file named by a UUID and carrying
//! that `sessionId` in its records (another program's file is never listed, L18).
//!
//! **What is read, and no more:** of each file, its length and write time, at most [`HEAD_BYTES`]
//! of its start (the first prompt, by the review's prompt parser, `brief::prompt`, and the git
//! branch its records name) and at most [`TAIL_BYTES`] of its end (the last record's time). A huge
//! transcript costs the same as a small one. Whole lines only: a line the cap cuts is not parsed.
//! The newest [`SCAN_MAX`] files by write time are read, the rest are left alone.
//!
//! **Each entry:** its first prompt (a slash command only if it has no other), on one line, white
//! space collapsed, [`MAX_PROMPT`] characters at most; when it was last active (the last record's
//! time, else the file's write time); its branch if recorded; its size. A conversation with no
//! prompt at all (nothing to resume) is left out. Newest first.
//!
//! The prompts go to the picker only: nothing here stores, seals or logs them.

use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
    time::SystemTime,
};

use kaava_ipc::Conversation;
use serde_json::Value;

use super::{brief, clock, folder};

/// The most of a transcript's start read for its first prompt and branch.
pub const HEAD_BYTES: u64 = 64 << 10;
/// The most of a transcript's end read for its last record's time.
pub const TAIL_BYTES: u64 = 16 << 10;
/// The most files read, the newest by write time.
pub const SCAN_MAX: usize = 400;
/// A first prompt's cap, in characters.
pub const MAX_PROMPT: usize = 160;

/// Project folder `cwd`'s conversations under Claude's folder `claude`, newest first, at most `max`.
pub fn list(claude: &Path, cwd: &str, max: usize) -> Vec<Conversation> {
    let dir = claude.join("projects").join(folder::encode(cwd));
    let Ok(entries) = std::fs::read_dir(&dir) else { return Vec::new() };
    let mut files: Vec<(SystemTime, String, std::path::PathBuf)> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|e| {
            let name = e.file_name().to_str()?.strip_suffix(".jsonl")?.to_owned();
            crate::state::records::is_uuid(&name).then(|| (e.metadata().and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH), name, e.path()))
        })
        .collect();
    files.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let mut out: Vec<Conversation> = files.into_iter().take(SCAN_MAX).filter_map(|(at, id, path)| read(&path, &id, clock::ms(at))).collect();
    out.sort_by(|a, b| b.last_at.cmp(&a.last_at).then_with(|| a.id.cmp(&b.id)));
    out.truncate(max);
    out
}

/// One file's entry (see the module docs); `written`: its write time, in Unix ms.
fn read(path: &Path, id: &str, written: u64) -> Option<Conversation> {
    let mut f = File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let head = bytes_at(&mut f, 0, HEAD_BYTES.min(len))?;
    let (mut ours, mut first, mut command, mut branch) = (false, None::<String>, None::<String>, None::<String>);
    for line in whole_lines(&head, false) {
        let Ok(r) = serde_json::from_slice::<Value>(line) else { continue };
        if r.get("sessionId").and_then(Value::as_str) != Some(id) {
            continue;
        }
        ours = true;
        if branch.is_none() {
            branch = r.get("gitBranch").and_then(Value::as_str).filter(|b| !b.is_empty()).map(str::to_owned);
        }
        if first.is_some() || r.get("type").and_then(Value::as_str) != Some("user") || r.get("isSidechain").and_then(Value::as_bool).unwrap_or(false) {
            continue;
        }
        let Some(p) = brief::prompt(&r).map(|p| one_line(&p)).filter(|p| !p.is_empty()) else { continue };
        if p.starts_with('/') {
            command.get_or_insert(p);
        } else {
            first = Some(p);
        }
    }
    let prompt = first.or(command)?;
    if !ours {
        return None;
    }
    let from = len.saturating_sub(TAIL_BYTES);
    let tail = bytes_at(&mut f, from, len - from)?;
    let last_at = whole_lines(&tail, from > 0)
        .rev()
        .filter_map(|l| serde_json::from_slice::<Value>(l).ok())
        .find_map(|r| r.get("timestamp").and_then(Value::as_str).and_then(clock::parse))
        .unwrap_or(written);
    let prompt = crate::state::redact::global().scrub_str(&prompt).into_owned();
    Some(Conversation { id: id.to_owned(), prompt: brief::cap(&prompt, MAX_PROMPT), last_at, branch, bytes: len })
}

/// `n` bytes of `f` from `at`.
fn bytes_at(f: &mut File, at: u64, n: u64) -> Option<Vec<u8>> {
    f.seek(SeekFrom::Start(at)).ok()?;
    let mut b = Vec::with_capacity(n as usize);
    f.by_ref().take(n).read_to_end(&mut b).ok()?;
    Some(b)
}

/// The whole lines of `b`: its first dropped when `cut_start` (it began before what was read), and
/// whatever follows its last `\n` (a line the cap cut, or one Claude was still writing).
fn whole_lines(b: &[u8], cut_start: bool) -> impl DoubleEndedIterator<Item = &[u8]> {
    let mut body = b;
    if cut_start {
        body = memchr::memchr(b'\n', body).map_or(&[][..], |i| &body[i + 1..]);
    }
    let end = memchr::memrchr(b'\n', body).map_or(0, |i| i + 1);
    body[..end].split(|&c| c == b'\n').filter(|l| !l.is_empty())
}

/// `s` on one line: every run of white space one space, trimmed.
fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "475f712f-ca6b-429a-b5e9-acf779222fa9";
    const B: &str = "2488c0af-87b6-4c99-9c91-69d76b18fc88";
    const C: &str = "12defb8e-6b59-489a-a48b-d928938494d6";
    const CWD: &str = r"C:\Users\USER\scratch\a";

    fn rec(id: &str, ty: &str, at: &str, extra: &str) -> String {
        format!(r#"{{"type":"{ty}","sessionId":"{id}","timestamp":"{at}","isSidechain":false{extra}}}"#)
    }
    fn user(id: &str, at: &str, text: &str) -> String {
        rec(id, "user", at, &format!(r#","gitBranch":"main","message":{{"role":"user","content":{}}}"#, serde_json::to_string(text).unwrap()))
    }

    /// A scratch Claude folder with `files` (name, lines) in `cwd`'s project folder.
    fn claude(files: &[(&str, Vec<String>)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path().join("projects").join(folder::encode(CWD));
        std::fs::create_dir_all(&d).unwrap();
        for (name, lines) in files {
            std::fs::write(d.join(name), lines.iter().map(|l| format!("{l}\n")).collect::<String>()).unwrap();
        }
        dir
    }

    #[test]
    fn each_entry_has_its_first_prompt_on_one_line_its_last_time_branch_and_size_newest_first() {
        let a = vec![
            rec(A, "mode", "2026-11-20T10:00:00.000Z", ""),
            user(A, "2026-11-20T10:00:01.000Z", "<command-name>/clear</command-name>"),
            user(A, "2026-11-20T10:00:02.000Z", "  Fix the\n  lint\t errors  "),
            user(A, "2026-11-20T10:05:00.000Z", "and then the tests"),
            rec(A, "assistant", "2026-11-20T10:09:00.000Z", ""),
        ];
        let b = vec![user(B, "2026-11-21T08:00:00.000Z", "Plan the release")];
        let c = claude(&[(&format!("{A}.jsonl"), a.clone()), (&format!("{B}.jsonl"), b)]);
        let got = list(c.path(), CWD, 10);
        assert_eq!(got.iter().map(|x| (x.id.as_str(), x.prompt.as_str())).collect::<Vec<_>>(), [(B, "Plan the release"), (A, "Fix the lint errors")]);
        assert_eq!(got[1].last_at, clock::parse("2026-11-20T10:09:00.000Z").unwrap(), "the last record's time");
        assert_eq!(got[1].branch.as_deref(), Some("main"));
        assert_eq!(got[1].bytes, a.iter().map(|l| l.len() as u64 + 1).sum::<u64>());
        assert_eq!(list(c.path(), CWD, 1).len(), 1, "at most `max`");
    }

    /// Only a command: it is the prompt. No prompt at all, another program's file, a name that is
    /// not a UUID, a subfolder, another folder's transcripts: not listed.
    #[test]
    fn what_is_not_a_conversation_of_this_folder_is_left_out() {
        let only_command = vec![user(A, "2026-11-20T10:00:01.000Z", "<command-name>/compact</command-name>")];
        let no_prompt = vec![rec(B, "mode", "2026-11-20T10:00:00.000Z", ""), user(B, "2026-11-20T10:00:01.000Z", "<system-reminder>x</system-reminder>")];
        let foreign = vec![user(B, "2026-11-20T10:00:01.000Z", "someone else's")];
        let c = claude(&[(&format!("{A}.jsonl"), only_command), (&format!("{B}.jsonl"), no_prompt), (&format!("{C}.jsonl"), foreign.clone()), ("notes.jsonl", foreign.clone())]);
        let d = c.path().join("projects").join(folder::encode(CWD)).join(A).join("subagents");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join(format!("{C}.jsonl")), format!("{}\n", user(C, "2026-11-20T10:00:01.000Z", "a subagent"))).unwrap();
        let got = list(c.path(), CWD, 10);
        assert_eq!(got.iter().map(|x| (x.id.as_str(), x.prompt.as_str())).collect::<Vec<_>>(), [(A, "/compact")]);
        assert!(list(c.path(), r"C:\Users\USER\scratch\b", 10).is_empty(), "another folder");
        assert!(list(&c.path().join("absent"), CWD, 10).is_empty());
    }

    /// A huge transcript: only its head and tail are read. Its first prompt sits just inside the
    /// head (the boundary) and is found; one just past it is not; the last time comes from the tail.
    #[test]
    fn a_huge_transcript_is_read_at_its_two_ends_only() {
        let pad = |id: &str, n: usize| rec(id, "progress", "2026-11-20T10:00:00.000Z", &format!(r#","data":"{}""#, "x".repeat(n)));
        let prompt = user(A, "2026-11-20T10:00:01.000Z", "inside the head");
        // The prompt's line ends exactly at HEAD_BYTES (its `\n` the last byte read).
        let n = HEAD_BYTES as usize - 2 - prompt.len() - pad(A, 0).len();
        let mut lines = vec![pad(A, n), prompt.clone()];
        assert_eq!(lines[0].len() + 1 + lines[1].len() + 1, HEAD_BYTES as usize, "the boundary");
        for _ in 0..200 {
            lines.push(pad(A, 4000));
        }
        lines.push(rec(A, "assistant", "2026-11-22T12:00:00.000Z", ""));
        let c = claude(&[(&format!("{A}.jsonl"), lines.clone())]);
        let got = list(c.path(), CWD, 10);
        assert_eq!(got.iter().map(|x| x.prompt.as_str()).collect::<Vec<_>>(), ["inside the head"]);
        assert_eq!(got[0].last_at, clock::parse("2026-11-22T12:00:00.000Z").unwrap());
        // One byte more before it: its line is cut by the cap, never parsed, so there is no prompt.
        lines[0] = pad(A, n + 1);
        let c = claude(&[(&format!("{A}.jsonl"), lines)]);
        assert!(list(c.path(), CWD, 10).is_empty(), "a line past the head was read");
    }

    #[test]
    fn a_long_prompt_is_capped_and_the_tail_falls_back_to_the_write_time() {
        let long = "word ".repeat(100);
        let c = claude(&[(&format!("{A}.jsonl"), vec![user(A, "not a time", &long)])]);
        let got = list(c.path(), CWD, 10);
        assert_eq!(got[0].prompt.chars().count(), MAX_PROMPT + 1, "cut, with its mark");
        assert!(got[0].prompt.ends_with('…'));
        let written = std::fs::metadata(c.path().join("projects").join(folder::encode(CWD)).join(format!("{A}.jsonl"))).unwrap().modified().unwrap();
        assert_eq!(got[0].last_at, clock::ms(written));
    }
}
