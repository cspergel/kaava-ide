//! Describe, Strategy Studio's first way in ("Decided 2026-11-27 (the user): Studio = Describe /
//! Presets / Visual builder (tree) with model and effort pickers"): pure.
//!
//! Studio fills the composer with a request for a playbook; **the user's Enter sends it** to a
//! Claude tab, under the composer's rules. **Kaava never calls a model or a provider itself.** This
//! reads the reply, read-only, from that tab's transcript: the newest fenced block marked
//! `kaava-playbook` in its conversation's main-chain assistant text written at or after the send.
//! The supervisor's one parser then checks it (`format::parse`); nothing runs until the user saves
//! and starts it.

use kaava_ipc::playbooks::MAX_PLAYBOOK_BYTES;
use serde_json::Value;

use crate::agents::{clock, transcript::Window};

/// The fence that opens a playbook block in Claude's reply.
pub const FENCE: &str = "```kaava-playbook";

/// How far back a reply is looked for: the reply is at the transcript's end.
pub const MAX_BACK: u64 = 8 << 20;

/// The newest `kaava-playbook` block of conversation `id` written at or after `after` (Unix ms),
/// and when; `None` when there is none yet (the reply not written, or written without one). A
/// sidechain's (a subagent's) or another conversation's text never counts; a block not closed yet
/// is not one.
pub fn newest_block(w: &Window, id: &str, after: u64) -> Option<(String, u64)> {
    let needle = memchr::memmem::Finder::new(b"kaava-playbook");
    for line in w.records().rev() {
        if needle.find(line).is_none() {
            continue;
        }
        let Ok(r) = serde_json::from_slice::<Value>(line) else { continue };
        let sidechain = r.get("isSidechain").and_then(Value::as_bool).unwrap_or(false);
        if r.get("type").and_then(Value::as_str) != Some("assistant") || sidechain || r.get("sessionId").and_then(Value::as_str).is_some_and(|s| s != id) {
            continue;
        }
        let Some(at) = r.get("timestamp").and_then(Value::as_str).and_then(clock::parse) else { continue };
        if at < after {
            return None; // older than the send: the records go back in time from here
        }
        let texts: Vec<&str> = match r.get("message").and_then(|m| m.get("content")) {
            Some(Value::Array(a)) => a.iter().filter(|c| c.get("type").and_then(Value::as_str) == Some("text")).filter_map(|c| c.get("text").and_then(Value::as_str)).collect(),
            Some(Value::String(s)) => vec![s.as_str()],
            _ => Vec::new(),
        };
        if let Some(b) = texts.iter().rev().find_map(|t| last_block(t)) {
            return Some((b, at));
        }
    }
    None
}

/// The body of the last closed `kaava-playbook` block in `t` (the rest of its fence line is
/// ignored), cut to one byte past the format's cap so the parser refuses it whole.
pub fn last_block(t: &str) -> Option<String> {
    let mut from = t.len();
    while let Some(start) = t[..from].rfind(FENCE) {
        from = start;
        let rest = &t[start + FENCE.len()..];
        let Some(nl) = rest.find('\n') else { continue };
        let body = &rest[nl + 1..];
        let end = if body.starts_with("```") { Some(0) } else { body.find("\n```").map(|e| e + 1) };
        if let Some(end) = end {
            let mut b = body[..end].trim_end_matches(['\r', '\n']).to_owned();
            if b.len() > MAX_PLAYBOOK_BYTES {
                let mut cut = MAX_PLAYBOOK_BYTES + 1;
                while !b.is_char_boundary(cut) {
                    cut -= 1;
                }
                b.truncate(cut);
            }
            return Some(b);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(lines: &[serde_json::Value]) -> Window {
        let bytes = lines.iter().map(|l| format!("{l}\n")).collect::<String>().into_bytes();
        Window { len: bytes.len() as u64, bytes, cut: false }
    }

    fn reply(at: &str, text: &str) -> serde_json::Value {
        serde_json::json!({ "type": "assistant", "sessionId": "c1", "timestamp": at, "message": { "content": [{ "type": "text", "text": text }] } })
    }

    const T0: &str = "2026-11-27T14:00:00.000Z";
    const T1: &str = "2026-11-27T14:01:00.000Z";

    #[test]
    fn the_newest_closed_block_after_the_send_only() {
        let send = clock::parse("2026-11-27T14:00:30.000Z").unwrap();
        let block = |n: u8| format!("Here:\n```kaava-playbook\n{{\"n\": {n}}}\n```\nDone.");
        // Before the send: never, however new the file.
        assert_eq!(newest_block(&window(&[reply(T0, &block(1))]), "c1", send), None);
        let w = window(&[reply(T0, &block(1)), reply(T1, &block(2))]);
        assert_eq!(newest_block(&w, "c1", send), Some(("{\"n\": 2}".into(), clock::parse(T1).unwrap())));
        // At the send's own millisecond: counted (the boundary).
        assert!(newest_block(&w, "c1", clock::parse(T1).unwrap()).is_some());
        assert_eq!(newest_block(&w, "c1", clock::parse(T1).unwrap() + 1), None);
        // Two blocks in one reply: the last; one not closed yet: not one.
        assert_eq!(last_block("```kaava-playbook\na\n```\n```kaava-playbook\nb\n```"), Some("b".into()));
        assert_eq!(last_block("```kaava-playbook\na\n```\n```kaava-playbook\nb, still writing"), Some("a".into()));
        assert_eq!(last_block("```json\n{}\n```"), None);
        assert_eq!(last_block("```kaava-playbook json\r\n{}\r\n```"), Some("{}".into()));
    }

    #[test]
    fn a_subagent_s_or_another_conversation_s_block_never_counts() {
        let mut side = reply(T1, "```kaava-playbook\n{}\n```");
        side["isSidechain"] = true.into();
        let mut other = reply(T1, "```kaava-playbook\n{}\n```");
        other["sessionId"] = "c2".into();
        let mut user = reply(T1, "```kaava-playbook\n{}\n```");
        user["type"] = "user".into();
        assert_eq!(newest_block(&window(&[side, other, user]), "c1", 0), None);
    }

    #[test]
    fn a_block_past_the_cap_is_cut_one_byte_past_it_so_the_parser_refuses_it() {
        let big = format!("```kaava-playbook\n{}\n```", "é".repeat(MAX_PLAYBOOK_BYTES));
        let b = last_block(&big).unwrap();
        assert!(b.len() == MAX_PLAYBOOK_BYTES + 1 || b.len() == MAX_PLAYBOOK_BYTES, "{}", b.len());
        assert!(crate::playbooks::format::parse(&format!("{b}xx")).is_err());
    }
}
