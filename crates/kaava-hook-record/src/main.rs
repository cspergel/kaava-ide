//! `kaava-hook-record`: the H14 recorder (kaava-native `docs/M8-signal.md`, S7). Claude Code runs it
//! as an exec-form command hook (the separate "kaava-hook-recorder" plugin, installed only into a
//! scratch Claude folder for one short session) with the event's JSON on stdin.
//!
//! - **Where it writes:** only into `KAAVA_HOOK_RECORD_DIR`, a folder the user made and named in
//!   the tab's environment (an absolute path to an existing folder; else it does nothing). One
//!   file per event, `<unix ms>-<pid>-<event>.json`, the body as Claude Code sent it (the first
//!   [`MAX_BODY`] bytes; a larger one is cut there and its name ends `.cut.json`). Once, a
//!   `where.txt` with the folder Claude Code ran it from (it settles where a local plugin runs:
//!   M8's C4). It makes no folder and touches no other file.
//! - **It sends nothing anywhere** (no socket, no process) and prints nothing; every path, a panic
//!   included, exits 0, so a hook never fails because of it.
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

/// The same cap as the Kaava events plugin's forwarder.
pub const MAX_BODY: usize = 256 * 1024;
/// Read and dropped past [`MAX_BODY`], so Claude's write to stdin does not break.
const DRAIN: u64 = 8 * 1024 * 1024;

fn main() {
    std::panic::set_hook(Box::new(|_| {}));
    let _ = std::panic::catch_unwind(run);
    std::process::exit(0);
}

fn run() {
    let Some(dir) = folder(std::env::var_os("KAAVA_HOOK_RECORD_DIR").map(PathBuf::from)) else { return };
    let mut body = Vec::new();
    let stdin = std::io::stdin();
    let mut input = stdin.lock();
    if input.by_ref().take(MAX_BODY as u64).read_to_end(&mut body).is_err() {
        return;
    }
    let mut one = [0u8; 1];
    let cut = matches!(input.read(&mut one), Ok(1));
    if cut {
        let _ = std::io::copy(&mut input.by_ref().take(DRAIN), &mut std::io::sink());
    }
    let ms = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis());
    let name = file_name(ms, std::process::id(), &event_of(&body), cut);
    if let Ok(mut f) = std::fs::OpenOptions::new().write(true).create_new(true).open(dir.join(name)) {
        let _ = f.write_all(&body);
    }
    let where_ = dir.join("where.txt");
    if !where_.exists() {
        let root = std::env::var("CLAUDE_PLUGIN_ROOT").unwrap_or_default();
        let exe = std::env::current_exe().map(|e| e.display().to_string()).unwrap_or_default();
        let _ = std::fs::write(where_, format!("CLAUDE_PLUGIN_ROOT={root}\nexe={exe}\n"));
    }
}

/// The folder to write into: an absolute path to an existing folder, else none.
fn folder(p: Option<PathBuf>) -> Option<PathBuf> {
    p.filter(|p| p.is_absolute() && Path::is_dir(p))
}

/// The event's name from its JSON (`hook_event_name`), letters and digits only; "unknown" if none.
fn event_of(body: &[u8]) -> String {
    let text = String::from_utf8_lossy(&body[..body.len().min(64 * 1024)]);
    let name = text.find("\"hook_event_name\"").and_then(|i| {
        let rest = &text[i + 17..];
        let start = rest.find('"')? + 1;
        let end = start + rest[start..].find('"')?;
        Some(rest[start..end].chars().filter(char::is_ascii_alphanumeric).take(40).collect::<String>())
    });
    name.filter(|n| !n.is_empty()).unwrap_or_else(|| "unknown".into())
}

fn file_name(ms: u128, pid: u32, event: &str, cut: bool) -> String {
    format!("{ms}-{pid}-{event}{}.json", if cut { ".cut" } else { "" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn its_folder_is_an_existing_absolute_one_only() {
        let t = std::env::temp_dir();
        assert_eq!(folder(Some(t.clone())), Some(t.clone()));
        assert_eq!(folder(Some(PathBuf::from("relative\\dir"))), None);
        assert_eq!(folder(Some(t.join("kaava-no-such-folder-x9"))), None);
        assert_eq!(folder(None), None);
    }

    #[test]
    fn a_file_is_named_by_its_event() {
        assert_eq!(event_of(br#"{"session_id":"x","hook_event_name":"SubagentStop"}"#), "SubagentStop");
        assert_eq!(event_of(br#"{"hook_event_name":"..\\..\\evil"}"#), "evil");
        assert_eq!(event_of(b"not json"), "unknown");
        assert_eq!(file_name(5, 7, "Stop", true), "5-7-Stop.cut.json");
    }
}
