//! A Codex session's rollout file and its first record (openai/codex `57b493a`; each fact's line
//! is in `tests/fixtures/codex/README.md`; verify with H-P1):
//!
//! - **Where:** `<home>\sessions\YYYY\MM\DD\rollout-<YYYY-MM-DDTHH-MM-SS>-<thread id>.jsonl`, the
//!   date and time **local**, fixed when the session starts (`rollout/src/recorder.rs`
//!   `precompute_new_rollout_path`; `rollout/src/rollout_file_name.rs` `render`). A thread reverted
//!   in place gets `-<thread id>_<rollout id>.jsonl`. Files older than 7 days are recompressed to
//!   `.jsonl.zst` (`rollout/src/compression.rs`), and turned back into `.jsonl` before a resume
//!   appends to them.
//! - **When:** the file is made only once the session has something to keep (`deferred_creation`):
//!   a fresh Codex at its prompt may have none yet.
//! - **A line** is `{"timestamp", "ordinal"?, "type", "payload"}`; the first is `session_meta`, whose
//!   payload holds the thread `id` (a UUID), `timestamp` (UTC, RFC 3339), `cwd`, `cli_version`,
//!   `source` (`cli` for the interactive TUI) and, for a subagent's or a fork's thread,
//!   `parent_thread_id` / `forked_from_id`.
//! - **A resume appends to the same file** with no second `session_meta`; a fork writes a new one.
//!
//! Read-only: a file is opened with every share flag, read and closed (`agents::tail::open_shared`).

use std::{
    io::Read,
    path::{Path, PathBuf},
};

use serde::Deserialize;

use crate::agents::clock;

/// The folder under the home that holds the rollouts (`rollout/src/lib.rs` `SESSIONS_SUBDIR`).
pub const SESSIONS: &str = "sessions";
/// The most of a file's start read for its first line: `session_meta` carries the base
/// instructions and dynamic tools too, so it is not small.
pub const FIRST_LINE_MAX: usize = 4 << 20;

/// What a rollout's `session_meta` says, as far as the linker reads it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Meta {
    /// The thread id: what `codex resume <id>` takes.
    pub id: String,
    /// `cwd`, as written.
    pub cwd: String,
    /// Its `timestamp` (Unix ms): when the session started.
    pub at_ms: u64,
    pub cli_version: Option<String>,
    /// A session typed into the TUI (see [`parse_meta`]): no subagent's thread, nor the desktop
    /// app's.
    pub interactive: bool,
    /// The session it was forked from (`forked_from_id`).
    pub forked_from: Option<String>,
}

#[derive(Deserialize)]
struct Line {
    #[serde(rename = "type")]
    kind: String,
    payload: Option<Payload>,
}

#[derive(Deserialize)]
struct Payload {
    id: String,
    timestamp: String,
    cwd: String,
    cli_version: Option<String>,
    // `SessionSource` serializes lowercase (`cli`, `vscode`, `exec`, `mcp`) or as an object
    // (`{"subagent": …}`, `{"custom": …}`): only the plain `cli` is the TUI's.
    #[serde(default)]
    source: Option<serde_json::Value>,
    /// Who wrote it: `codex-tui` for the terminal's Codex (0.179), `codex_work_desktop` for the
    /// desktop app (recorded H-P1, 2026-12-20).
    #[serde(default)]
    originator: Option<String>,
    /// `user` for a thread the user started; a subagent's says so (0.179).
    #[serde(default)]
    thread_source: Option<serde_json::Value>,
    parent_thread_id: Option<String>,
    forked_from_id: Option<String>,
}

/// The first line's `session_meta`, or `None` (another record, a torn or foreign line).
pub fn parse_meta(line: &[u8]) -> Option<Meta> {
    let l: Line = serde_json::from_slice(line).ok()?;
    if l.kind != "session_meta" {
        return None;
    }
    let p = l.payload?;
    let at_ms = clock::parse(&p.timestamp)?;
    // The TUI's: an older Codex wrote `source: cli`; 0.179 runs the TUI on its app server, which
    // writes `source: vscode` and `originator: codex-tui` (the desktop app's own threads, in the
    // same folder, are `codex_work_desktop`). Never a subagent's or a child thread.
    let source = p.source.as_ref().and_then(|s| s.as_str());
    let tui = source == Some("cli") || (source.is_some() && p.originator.as_deref() == Some("codex-tui"));
    let users = p.thread_source.as_ref().is_none_or(|t| t.as_str() == Some("user"));
    let interactive = tui && users && p.parent_thread_id.is_none();
    Some(Meta { id: p.id, cwd: p.cwd, at_ms, cli_version: p.cli_version, interactive, forked_from: p.forked_from_id })
}

/// What reading a rollout's first line found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum First {
    Meta(Meta),
    /// No whole first line yet (being written): read again.
    Torn,
    /// A whole first line that is no `session_meta` (or too long): never a session's.
    Foreign,
    Missing,
}

/// Reads `path`'s first line, shared and closed at once.
pub fn read_first(path: &Path) -> First {
    let mut f = match crate::agents::tail::open_shared(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return First::Missing,
        Err(_) => return First::Torn,
    };
    let mut buf = Vec::new();
    let mut chunk = [0u8; 64 << 10];
    loop {
        match f.read(&mut chunk) {
            Ok(0) => return First::Torn,
            Ok(n) => {
                let start = buf.len();
                buf.extend_from_slice(&chunk[..n]);
                if let Some(i) = memchr::memchr(b'\n', &buf[start..]) {
                    return parse_meta(&buf[..start + i]).map_or(First::Foreign, First::Meta);
                }
                if buf.len() > FIRST_LINE_MAX {
                    return First::Foreign;
                }
            }
            Err(_) => return First::Torn,
        }
    }
}

/// The thread id a rollout's file name ends with (`rollout-<time>-<id>.jsonl`, or
/// `…-<id>_<rollout id>.jsonl`), and whether it is compressed (`.jsonl.zst`).
pub fn name_id(name: &str) -> Option<(&str, bool)> {
    let (stem, zst) = match name.strip_suffix(".jsonl.zst") {
        Some(s) => (s, true),
        None => (name.strip_suffix(".jsonl")?, false),
    };
    let rest = stem.strip_prefix("rollout-")?;
    // `YYYY-MM-DDTHH-MM-SS-` is 20 bytes; a UUID is 36.
    let tail = rest.get(20..)?;
    let id = tail.split('_').next()?;
    (id.len() == 36 && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')).then_some((id, zst))
}

/// Conversation `id`'s rollout under `home`, if one is there (plain or compressed; the newest day
/// first). Only names are read: no file is opened.
pub fn find(home: &Path, id: &str) -> Option<PathBuf> {
    let root = home.join(SESSIONS);
    for year in sorted_desc(&root) {
        for month in sorted_desc(&year) {
            for day in sorted_desc(&month) {
                let Ok(rd) = std::fs::read_dir(&day) else { continue };
                for e in rd.flatten() {
                    let name = e.file_name();
                    if name.to_str().and_then(name_id).is_some_and(|(found, _)| found.eq_ignore_ascii_case(id)) {
                        return Some(e.path());
                    }
                }
            }
        }
    }
    None
}

/// The folders in `dir`, newest name first (the day folders' names sort by date).
pub fn sorted_desc(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path()).collect();
    v.sort_by(|a, b| b.file_name().cmp(&a.file_name()));
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "019ac3f2-7d4e-7a10-9b2c-3e5f6a7b8c9d";

    fn meta_line(source: &str, extra: &str) -> String {
        format!(r#"{{"timestamp":"2026-11-27T09:15:02.481Z","type":"session_meta","payload":{{"session_id":"{ID}","id":"{ID}","timestamp":"2026-11-27T09:15:02.400Z","cwd":"C:\\Work\\Shop","originator":"codex_cli_rs","cli_version":"0.170.0","source":{source},"model_provider":"openai","base_instructions":{{"text":"…"}}{extra}}}}}"#)
    }

    #[test]
    fn session_meta_gives_the_id_folder_start_and_whether_it_is_the_tuis() {
        let m = parse_meta(meta_line("\"cli\"", "").as_bytes()).unwrap();
        assert_eq!((m.id.as_str(), m.cwd.as_str(), m.cli_version.as_deref(), m.interactive), (ID, r"C:\Work\Shop", Some("0.170.0"), true));
        assert_eq!(m.at_ms, clock::parse("2026-11-27T09:15:02.400Z").unwrap(), "the payload's time, not the line's");
        assert!(!parse_meta(meta_line("\"exec\"", "").as_bytes()).unwrap().interactive, "codex exec");
        assert!(!parse_meta(meta_line(r#"{"subagent":"review"}"#, "").as_bytes()).unwrap().interactive, "a subagent's");
        assert!(!parse_meta(meta_line("\"cli\"", &format!(r#","parent_thread_id":"{ID}""#)).as_bytes()).unwrap().interactive, "a child thread");
        assert_eq!(parse_meta(meta_line("\"cli\"", &format!(r#","forked_from_id":"{ID}""#)).as_bytes()).unwrap().forked_from.as_deref(), Some(ID));
        assert_eq!(parse_meta(br#"{"timestamp":"2026-11-27T09:15:02.481Z","type":"turn_context","payload":{"cwd":"C:\\x"}}"#), None);
        assert_eq!(parse_meta(b"{\"type\":\"session_meta\""), None, "torn");
    }

    /// Codex CLI 0.179's own first line, recorded (H-P1, 2026-12-20; redacted).
    #[test]
    fn codex_0179s_recorded_first_line_is_the_tuis_and_the_desktop_apps_is_not() {
        let fixture = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/codex/recorded-0.179-turns.rollout")).unwrap();
        let first = fixture.lines().next().unwrap();
        let m = parse_meta(first.as_bytes()).unwrap();
        assert_eq!((m.id.as_str(), m.cwd.as_str(), m.cli_version.as_deref(), m.interactive), ("01a295f2-029a-7553-9dfd-7ee12e559b76", r"C:\Users\user\AppData\Local\Temp\kaava-codex-rec\proj", Some("0.179.0"), true));
        assert_eq!(m.at_ms, clock::parse("2026-12-21T00:13:15.332Z").unwrap(), "when Codex started, before its first prompt");
        let other = |from: &str, to: &str| parse_meta(first.replacen(from, to, 1).as_bytes()).unwrap().interactive;
        assert!(!other(r#""originator":"codex-tui""#, r#""originator":"codex_work_desktop""#), "the desktop app's thread");
        assert!(!other(r#""thread_source":"user""#, r#""thread_source":"subagent""#), "a subagent's thread");
        assert!(!other(r#""source":"vscode""#, r#""source":{"subagent":{"thread_spawn":{}}}"#), "a subagent's source");
        assert!(!other(r#""thread_source":"user""#, r#""thread_source":"user","parent_thread_id":"01a295f2-029a-7553-9dfd-7ee12e559b76""#), "a child thread");
        assert!(other(r#""thread_source":"user","#, ""), "no thread source: as before it was written");
    }

    #[test]
    fn the_first_line_is_read_whole_or_said_to_be_torn() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("r.jsonl");
        assert_eq!(read_first(&p), First::Missing);
        std::fs::write(&p, b"").unwrap();
        assert_eq!(read_first(&p), First::Torn, "made, not written yet");
        let line = meta_line("\"cli\"", "");
        std::fs::write(&p, &line.as_bytes()[..40]).unwrap();
        assert_eq!(read_first(&p), First::Torn, "half a line");
        std::fs::write(&p, format!("{line}\n{{\"type\":\"event_msg\"}}\n")).unwrap();
        assert!(matches!(read_first(&p), First::Meta(m) if m.id == ID));
        std::fs::write(&p, b"{\"type\":\"response_item\"}\n").unwrap();
        assert_eq!(read_first(&p), First::Foreign);
    }

    #[test]
    fn a_rollouts_name_gives_its_thread_id() {
        assert_eq!(name_id(&format!("rollout-2026-11-27T09-15-02-{ID}.jsonl")), Some((ID, false)));
        assert_eq!(name_id(&format!("rollout-2026-11-27T09-15-02-{ID}.jsonl.zst")), Some((ID, true)));
        assert_eq!(name_id(&format!("rollout-2026-11-27T09-15-02-{ID}_019ac3f2-0000-7000-8000-000000000001.jsonl")), Some((ID, false)), "a revert's");
        assert_eq!(name_id(&format!("rollout-2026-11-27T09-15-02-{ID}.json")), None);
        assert_eq!(name_id("rollout-2026-11-27T09-15-02-short.jsonl"), None);
        assert_eq!(name_id(&format!("history-2026-11-27T09-15-02-{ID}.jsonl")), None);
    }

    #[test]
    fn a_conversations_rollout_is_found_by_its_id_in_any_day() {
        let home = tempfile::tempdir().unwrap();
        let day = home.path().join(r"sessions\2026\11\26");
        std::fs::create_dir_all(&day).unwrap();
        std::fs::create_dir_all(home.path().join(r"sessions\2026\11\27")).unwrap();
        let p = day.join(format!("rollout-2026-11-26T23-59-58-{ID}.jsonl.zst"));
        std::fs::write(&p, b"").unwrap();
        assert_eq!(find(home.path(), ID), Some(p));
        assert_eq!(find(home.path(), "019ac3f2-7d4e-7a10-9b2c-000000000000"), None);
    }
}
