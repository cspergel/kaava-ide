//! `<claude>/sessions/<pid>.json`: the file a running Claude Code writes for itself and keeps
//! current (C§4): its `pid`, `procStart` (its creation time, FILETIME ticks, as a decimal string),
//! `sessionId` (the conversation, changed by `/clear`, `/resume`, `/branch`), `cwd` and `status`.
//!
//! A file is **accepted** for a tab only if its `pid` and `procStart` are the tab's own process's
//! and its `sessionId` is a canonical UUID: a stale file left by a dead process whose PID was
//! reused never links (L14), and a file Claude is still writing reads as torn, not as data.

/// What one read of a pid file found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Read {
    /// No file (not written yet, or deleted at exit).
    Missing,
    /// Not JSON (half-written: retried once).
    Torn,
    /// JSON, but not a pid file Kaava can use (a field missing, an id that is not a UUID, a `pid`
    /// that is not the file's).
    Bad,
    File(PidFile),
}

/// A pid file's fields Kaava uses (C§4). The rest (names, sockets, bridge ids) is never kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PidFile {
    pub pid: u32,
    pub proc_start: u64,
    pub session_id: String,
    pub cwd: Option<String>,
    /// `busy`, `idle`, `waiting`: a fact the adapter may read, never an alarm (E12).
    pub status: Option<String>,
    pub waiting_for: Option<String>,
    pub version: Option<String>,
}

/// Parses the bytes of `<pid>.json` (`pid`: the file's name).
pub fn parse(bytes: &[u8], pid: u32) -> Read {
    let Ok(serde_json::Value::Object(o)) = serde_json::from_slice::<serde_json::Value>(bytes) else { return Read::Torn };
    let text = |k: &str| o.get(k).and_then(|v| v.as_str()).map(str::to_owned);
    let proc_start = match o.get("procStart") {
        Some(serde_json::Value::String(s)) => s.parse::<u64>().ok(),
        Some(serde_json::Value::Number(n)) => n.as_u64(),
        _ => None,
    };
    let file_pid = o.get("pid").and_then(serde_json::Value::as_u64);
    match (file_pid, proc_start, text("sessionId")) {
        (Some(p), Some(proc_start), Some(id)) if p == u64::from(pid) && crate::state::records::is_uuid(&id) => {
            Read::File(PidFile { pid, proc_start, session_id: id, cwd: text("cwd"), status: text("status"), waiting_for: text("waitingFor"), version: text("version") })
        }
        _ => Read::Bad,
    }
}

/// Whether `file` is the pid file of the process `pid` created at `proc_start`.
pub fn accepts(file: &PidFile, pid: u32, proc_start: u64) -> bool {
    file.pid == pid && file.proc_start == proc_start
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &[u8] = include_bytes!("../../../tests/fixtures/claude-sessions/pid-file-waiting.json");

    #[test]
    fn the_fixture_parses() {
        let Read::File(f) = parse(FIXTURE, 13768) else { panic!("{:?}", parse(FIXTURE, 13768)) };
        assert_eq!(f.session_id, "917e8226-72f4-4aad-be86-7c89bcfddeec");
        assert_eq!(f.proc_start, 134_400_535_615_276_130);
        assert_eq!(f.cwd.as_deref(), Some(r"C:\Users\USER\scratch\a"));
        assert_eq!((f.status.as_deref(), f.waiting_for.as_deref(), f.version.as_deref()), (Some("waiting"), Some("permission prompt"), Some("2.1.330")));
        assert!(accepts(&f, 13768, 134_400_535_615_276_130));
        assert!(!accepts(&f, 13768, 134_400_535_615_276_131), "another process with the same PID (L14)");
        assert!(!accepts(&f, 13769, 134_400_535_615_276_130));
    }

    /// L15: each bad shape.
    #[test]
    fn a_torn_or_bad_file_is_not_a_pid_file() {
        let half = &FIXTURE[..FIXTURE.len() / 2];
        assert_eq!(parse(half, 13768), Read::Torn, "half-written");
        assert_eq!(parse(b"", 13768), Read::Torn);
        assert_eq!(parse(FIXTURE, 13769), Read::Bad, "a pid that is not the file's");
        let swap = |from: &str, to: &str| String::from_utf8_lossy(FIXTURE).replace(from, to).into_bytes();
        assert_eq!(parse(&swap("\"sessionId\":\"917e8226-72f4-4aad-be86-7c89bcfddeec\",", ""), 13768), Read::Bad, "no sessionId");
        assert_eq!(parse(&swap("917e8226-72f4-4aad-be86-7c89bcfddeec", "not-a-uuid"), 13768), Read::Bad, "an id that is not a UUID");
        assert_eq!(parse(&swap("917e8226-72f4-4aad-be86-7c89bcfddeec", "917E8226-72F4-4AAD-BE86-7C89BCFDDEEC"), 13768), Read::Bad, "not canonical");
        assert_eq!(parse(&swap("\"procStart\":\"134400535615276130\",", ""), 13768), Read::Bad, "no procStart");
        assert_eq!(parse(&swap("\"134400535615276130\"", "\"soon\""), 13768), Read::Bad);
        assert!(matches!(parse(&swap("\"134400535615276130\"", "134400535615276130"), 13768), Read::File(_)), "a number is read too");
    }
}
