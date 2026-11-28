//! Smart mode's source gates (docs/plans/2026-11-28-chief-of-staff-teams.md, Part S, §S.6):
//! - **SM1:** the transcripts of a Smart run's subagents are read only on the user's request: the
//!   drill-down's reader (`agents/claude/spawns.rs`) is called from `spawn_facts` alone, never
//!   from a watch, a timer or the Chief of Staff's readers.
//! - **SM4:** no Smart file names `CLAUDE_CODE_EFFORT_LEVEL`, and nothing writes `availableModels`
//!   or `deniedModels` (the allowlist lives in the brief only).
//! - **SM5:** the routing ledger (`cos/ledger.rs`) writes no file and types nothing (its rows go
//!   through the store); `tests/cos_source.rs` holds it with the other readers, and this holds that
//!   it is one of them.
//!
//! Each over non-test code (a file up to its `#[cfg(test)]`), comments out.

use std::path::{Path, PathBuf};

fn src() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src")
}

fn code(rel: &str) -> String {
    let text = std::fs::read_to_string(src().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"));
    let body = text.split("#[cfg(test)]\nmod tests").next().unwrap_or_default();
    body.lines().map(|l| l.split("//").next().unwrap_or_default()).collect::<Vec<_>>().join("\n")
}

fn all_sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            all_sources(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// SM1: `spawns::read` is called from the session manager's `spawn_facts` only.
#[test]
fn the_subagents_transcripts_are_read_only_on_request() {
    let mut files = Vec::new();
    all_sources(&src(), &mut files);
    let mut callers = Vec::new();
    for p in files {
        let rel = p.strip_prefix(src()).unwrap().to_string_lossy().replace('\\', "/");
        let c = code(&rel);
        if c.contains("spawns::read(") {
            callers.push(rel);
        }
    }
    assert_eq!(callers, ["session.rs"], "the drill-down's reader is called from spawn_facts only");
    let s = code("session.rs");
    let at = s.find("spawns::read(").unwrap();
    let f = s[..at].rfind("pub fn ").unwrap();
    assert!(s[f..].starts_with("pub fn spawn_facts("), "called from {}", &s[f..f + 40]);
    let reader = code("agents/claude/spawns.rs");
    for word in ["fs::write", "File::create", "OpenOptions", "remove_file", "send_input", "type_checked", "thread::spawn", "Instant::now", "sleep(", "FsWatcher", "DirWatch"] {
        assert!(!reader.contains(word), "spawns.rs: {word}");
    }
}

/// SM4: the Smart render names no effort variable and no settings key.
#[test]
fn smart_sets_no_effort_variable_and_no_settings_key() {
    for rel in ["agents/claude/agent_files.rs", "cos/ledger.rs", "agents/claude/spawns.rs"] {
        let c = code(rel);
        for word in ["CLAUDE_CODE_EFFORT_LEVEL", "availableModels", "deniedModels"] {
            assert!(!c.contains(word), "{rel}: {word}");
        }
    }
    let roles = include_str!("../../kaava-ipc/fixtures/cos_roles.md");
    for word in ["availableModels", "deniedModels"] {
        assert!(!roles.contains(word), "cos_roles.md: {word}");
    }
    // The allow-list of settings writes is unchanged: only `effortLevel`.
    let ls = code("agents/claude/local_settings.rs");
    assert!(!ls.contains("availableModels") && !ls.contains("deniedModels"));
}

/// SM5: the ledger is one of the Chief of Staff's readers (held by `tests/cos_source.rs`), and its
/// offers are cards only: Accept is the desktop's agent-files preview or a composer fill.
#[test]
fn the_ledger_offers_only() {
    let c = code("cos/ledger.rs");
    assert!(src().join("cos").join("ledger.rs").is_file());
    for word in ["fs::write", "File::create", "OpenOptions", "send_input", "type_checked", "compose(", "agent_files::write", "write_files_approved"] {
        assert!(!c.contains(word), "ledger.rs: {word}");
    }
    assert!(c.contains("OfferKind::BriefTweak"), "a ledger offer routes to the agent-files preview");
}
