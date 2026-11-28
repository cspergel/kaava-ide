//! Smart mode's drill-down (docs/plans/2026-11-28-chief-of-staff-teams.md, Part S, §S.4): the
//! Agent calls a tab's lead and its subagents made, read from their transcripts **once, on the
//! user's request** (`spawn_facts`), never watched. So Kaava's cost does not grow with a Smart
//! run's spawns (SM1): the leads' report files are the feed, and this is read only on the click.
//!
//! What it reads: the lead's transcript (its last [`MAX_BACK`]) and each `subagents/agent-*.jsonl`
//! beside it (a team lead subagent's own calls: depth 2), at most [`MAX_FILES`] of them, each its
//! last [`MAX_BACK_CHILD`]. Per call: its `model` and `effort` as asked, its result's
//! `resolvedModel`, `totalTokens` and `status`. A line is parsed only if it holds `"Agent"` or
//! `"Task"`, or `"toolUseResult"` (a byte search first). Nothing is kept.

use std::path::Path;

use kaava_ipc::cos::{MAX_SPAWN_FACTS, SpawnFact};
use serde_json::Value;

/// The most of the lead's transcript read.
pub const MAX_BACK: u64 = 16 << 20;
/// The most of each subagent's transcript read.
pub const MAX_BACK_CHILD: u64 = 4 << 20;
/// The most subagent transcripts read.
pub const MAX_FILES: usize = 64;

/// What one read found: the calls (oldest first, at most [`MAX_SPAWN_FACTS`]), how many more there
/// were, and the files read (a test's counter).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Read {
    pub spawns: Vec<SpawnFact>,
    pub more: u32,
    pub files: u32,
}

fn text(v: &Value, k: &str, max: usize) -> Option<String> {
    let s = v.get(k)?.as_str()?.trim();
    if s.is_empty() {
        return None;
    }
    Some(match s.char_indices().nth(max) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s.to_owned(),
    })
}

fn blocks(r: &Value) -> impl Iterator<Item = &Value> {
    r.get("message").and_then(|m| m.get("content")).and_then(Value::as_array).into_iter().flatten()
}

/// The Agent calls and their results in one transcript's bytes, at `depth`.
pub fn calls(bytes: &[u8], depth: u8, out: &mut Vec<SpawnFact>) {
    for line in bytes.split(|b| *b == b'\n') {
        let wanted = memchr::memmem::find(line, b"\"Agent\"").is_some() || memchr::memmem::find(line, b"\"Task\"").is_some() || memchr::memmem::find(line, b"\"toolUseResult\"").is_some();
        if !wanted {
            continue;
        }
        let Ok(r) = serde_json::from_slice::<Value>(line) else { continue };
        let at = r.get("timestamp").and_then(Value::as_str).and_then(super::clock::parse);
        match r.get("type").and_then(Value::as_str) {
            Some("assistant") => {
                for c in blocks(&r) {
                    if c.get("type").and_then(Value::as_str) != Some("tool_use") || !matches!(c.get("name").and_then(Value::as_str), Some("Agent" | "Task")) {
                        continue;
                    }
                    let Some(id) = text(c, "id", 128) else { continue };
                    let input = c.get("input").unwrap_or(&Value::Null);
                    out.push(SpawnFact { id, agent_type: text(input, "subagent_type", 80), description: text(input, "description", 80), model: text(input, "model", 64), effort: text(input, "effort", 16), depth, at, ..SpawnFact::default() });
                }
            }
            Some("user") => {
                let Some(t) = r.get("toolUseResult").filter(|t| t.is_object()) else { continue };
                for c in blocks(&r) {
                    if c.get("type").and_then(Value::as_str) != Some("tool_result") {
                        continue;
                    }
                    let Some(id) = text(c, "tool_use_id", 128) else { continue };
                    if let Some(f) = out.iter_mut().rev().find(|f| f.id == id) {
                        f.resolved = text(t, "resolvedModel", 64).or(f.resolved.take());
                        f.tokens = t.get("totalTokens").and_then(Value::as_u64).or(f.tokens);
                        f.status = text(t, "status", 32).or(f.status.take());
                    }
                }
            }
            _ => {}
        }
    }
}

/// Reads the calls of the transcript at `transcript` and of its subagents' folder (`<id>/subagents/`
/// beside it), once.
pub fn read(transcript: &Path) -> Read {
    let mut r = Read::default();
    let mut all = Vec::new();
    if let Ok(w) = crate::agents::transcript::tail(transcript, MAX_BACK) {
        r.files += 1;
        calls(&w.bytes, 1, &mut all);
    }
    let subs = transcript.with_extension("").join("subagents");
    let mut names: Vec<_> = std::fs::read_dir(&subs)
        .map(|rd| rd.filter_map(Result::ok).filter_map(|e| e.file_name().into_string().ok()).filter(|n| n.starts_with("agent-") && n.ends_with(".jsonl")).collect())
        .unwrap_or_default();
    names.sort();
    for n in names.into_iter().take(MAX_FILES) {
        if let Ok(w) = crate::agents::transcript::tail(&subs.join(&n), MAX_BACK_CHILD) {
            r.files += 1;
            calls(&w.bytes, 2, &mut all);
        }
    }
    all.sort_by_key(|f| f.at.unwrap_or(0));
    let n = all.len();
    if n > MAX_SPAWN_FACTS {
        r.more = (n - MAX_SPAWN_FACTS) as u32;
        all.drain(..n - MAX_SPAWN_FACTS);
    }
    r.spawns = all;
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    const FG: &str = include_str!("../../../tests/fixtures/claude-sessions/subagent-foreground.jsonl");

    /// The recorded shapes: a foreground call's result gives its model and tokens; a background
    /// start gives its model and no tokens.
    #[test]
    fn a_calls_result_gives_its_model_and_tokens() {
        let mut out = Vec::new();
        calls(FG.as_bytes(), 1, &mut out);
        assert_eq!(out.len(), 2, "{out:?}");
        assert_eq!((out[0].agent_type.as_deref(), out[0].resolved.as_deref(), out[0].tokens, out[0].status.as_deref()), (Some("Explore"), Some("claude-opus-5-5"), Some(12000), Some("completed")));
        assert_eq!((out[1].tokens, out[1].status.as_deref(), out[1].resolved.as_deref()), (None, Some("async_launched"), Some("claude-opus-5-5")));
    }

    /// A per-call `model` and `effort` are read as asked; a team lead subagent's own calls are
    /// depth 2, read from its file in `subagents/`; nothing is read until asked (one read, one
    /// pass over the files).
    #[test]
    fn a_smart_leads_calls_are_read_once_with_their_asked_model_and_effort() {
        let dir = tempfile::tempdir().unwrap();
        let t = dir.path().join("c1.jsonl");
        std::fs::write(&t, FG).unwrap();
        let subs = dir.path().join("c1").join("subagents");
        std::fs::create_dir_all(&subs).unwrap();
        let child = concat!(
            r#"{"type":"assistant","timestamp":"2026-11-28T14:00:00Z","message":{"content":[{"type":"tool_use","id":"toolu_k1","name":"Agent","input":{"description":"T02","subagent_type":"kaava-impl-sup","model":"haiku","effort":"low"}}]}}"#,
            "\n",
            r#"{"type":"user","toolUseResult":{"status":"completed","totalTokens":4200,"resolvedModel":"claude-haiku-4-5"},"message":{"content":[{"type":"tool_result","tool_use_id":"toolu_k1"}]}}"#,
            "\n"
        );
        std::fs::write(subs.join("agent-a1.jsonl"), child).unwrap();
        std::fs::write(subs.join("agent-a1.meta.json"), "{}").unwrap();
        let r = read(&t);
        assert_eq!(r.files, 2);
        let k = r.spawns.iter().find(|f| f.id == "toolu_k1").unwrap();
        assert_eq!((k.depth, k.model.as_deref(), k.effort.as_deref(), k.resolved.as_deref(), k.tokens), (2, Some("haiku"), Some("low"), Some("claude-haiku-4-5"), Some(4200)));
    }

    /// More than the cap: the newest kept, the rest counted.
    #[test]
    fn past_the_cap_the_newest_are_kept_and_the_rest_counted() {
        let dir = tempfile::tempdir().unwrap();
        let t = dir.path().join("c.jsonl");
        let mut s = String::new();
        for i in 0..(MAX_SPAWN_FACTS + 3) {
            s.push_str(&format!(r#"{{"type":"assistant","timestamp":"2026-11-28T14:{:02}:{:02}Z","message":{{"content":[{{"type":"tool_use","id":"t{i}","name":"Agent","input":{{}}}}]}}}}"#, i / 60, i % 60));
            s.push('\n');
        }
        std::fs::write(&t, s).unwrap();
        let r = read(&t);
        assert_eq!((r.spawns.len(), r.more, r.spawns[0].id.as_str()), (MAX_SPAWN_FACTS, 3, "t3"));
    }
}
