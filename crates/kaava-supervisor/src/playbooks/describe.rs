//! Describe, Strategy Studio's first way in ("Decided 2026-11-27 (the user): Studio = Describe /
//! Presets / Visual builder (tree) with model and effort pickers"): pure.
//!
//! Studio fills the composer with a request for a playbook; **the user's Enter sends it** to a
//! Claude tab, under the composer's rules. **Kaava never calls a model or a provider itself.** This
//! reads the reply, read-only, from that tab's transcript: the newest fenced block marked
//! `kaava-playbook` in its conversation's main-chain assistant text written at or after the send.
//! The supervisor's one parser then checks it (`format::parse`); nothing runs until the user saves
//! and starts it.
//!
//! Team Builder's Describe ("Decided 2026-11-27") reads a `kaava-team` block the same way
//! ([`TEAM_FENCE`]), checked by `format::parse_team`.

use kaava_ipc::{
    cos::{MAX_QUESTION_CHARS, MAX_QUESTIONS, QUESTIONS_FENCE, QuestionsBlock},
    playbooks::MAX_PLAYBOOK_BYTES,
};
use serde_json::Value;

use crate::agents::{clock, transcript::Window};

/// The fence that opens a playbook block in Claude's reply.
pub const FENCE: &str = "```kaava-playbook";
/// The fence that opens a team block (Team Builder's Describe).
pub const TEAM_FENCE: &str = "```kaava-team";

/// How far back a reply is looked for: the reply is at the transcript's end.
pub const MAX_BACK: u64 = 8 << 20;

/// The newest `kaava-playbook` block of conversation `id` written at or after `after` (Unix ms),
/// and when; `None` when there is none yet (the reply not written, or written without one). A
/// sidechain's (a subagent's) or another conversation's text never counts; a block not closed yet
/// is not one.
pub fn newest_block(w: &Window, id: &str, after: u64) -> Option<(String, u64)> {
    newest_block_of(w, id, after, FENCE)
}

/// [`newest_block`] for blocks that open with `fence` ([`FENCE`] or [`TEAM_FENCE`]).
pub fn newest_block_of(w: &Window, id: &str, after: u64, fence: &str) -> Option<(String, u64)> {
    let needle = memchr::memmem::Finder::new(&fence.as_bytes()[3..]);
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
        if let Some(b) = texts.iter().rev().find_map(|t| last_block_of(t, fence)) {
            return Some((b, at));
        }
    }
    None
}

/// The newest `kaava-questions` block (the Chief of Staff's interview, §2.2) of conversation `id`
/// written at or after `after`, and when: [`newest_block_of`] with that fence.
pub fn newest_questions(w: &Window, id: &str, after: u64) -> Option<(String, u64)> {
    newest_block_of(w, id, after, QUESTIONS_FENCE)
}

/// Why a `kaava-questions` block was not taken: serde's line and column for the JSON, and what.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestionsError {
    pub line: Option<u32>,
    pub column: Option<u32>,
    pub message: String,
}

/// A `kaava-questions` block (§3.3), checked whole: strict JSON of [`QuestionsBlock`]'s shape; 0
/// to [`MAX_QUESTIONS`] questions (at least one unless `done`), each `q`, `recommended` and `why`
/// at most [`MAX_QUESTION_CHARS`] characters with no control character but newlines and tabs;
/// numbers unique; a `done` block with a summary. Nothing is half-taken or invented.
pub fn parse_questions(text: &str) -> Result<QuestionsBlock, QuestionsError> {
    let bad = |message: String| QuestionsError { line: None, column: None, message };
    if text.len() > MAX_PLAYBOOK_BYTES {
        return Err(bad(format!("the block is {} bytes; at most {MAX_PLAYBOOK_BYTES}", text.len())));
    }
    let b: QuestionsBlock = serde_json::from_str(text).map_err(|e| QuestionsError { line: u32::try_from(e.line()).ok().filter(|&l| l > 0), column: u32::try_from(e.column()).ok().filter(|&c| c > 0), message: e.to_string() })?;
    if b.questions.len() > MAX_QUESTIONS {
        return Err(bad(format!("a round asks {MAX_QUESTIONS} questions at most, not {}", b.questions.len())));
    }
    if b.questions.is_empty() && !b.done {
        return Err(bad("a round that isn't done asks at least one question".into()));
    }
    let plain = |s: &str| !s.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\t'));
    let text_ok = |s: &str| s.chars().count() <= MAX_QUESTION_CHARS && plain(s);
    for (k, q) in b.questions.iter().enumerate() {
        if q.q.trim().is_empty() || q.recommended.trim().is_empty() || ![q.q.as_str(), q.recommended.as_str(), q.why.as_deref().unwrap_or("")].iter().all(|s| text_ok(s)) {
            return Err(bad(format!("question {}: q and recommended are 1 to {MAX_QUESTION_CHARS} characters (why too), with no control character", k + 1)));
        }
        if b.questions[..k].iter().any(|p| p.n == q.n) {
            return Err(bad(format!("question {}: another question has n {}", k + 1, q.n)));
        }
    }
    if b.done && b.summary.as_deref().is_none_or(|s| s.trim().is_empty()) {
        return Err(bad("a done block has a summary".into()));
    }
    if b.summary.as_deref().is_some_and(|s| s.chars().count() > 4 * MAX_QUESTION_CHARS || !plain(s)) {
        return Err(bad(format!("the summary is {} characters at most, with no control character", 4 * MAX_QUESTION_CHARS)));
    }
    Ok(b)
}

/// The body of the last closed `kaava-playbook` block in `t` (the rest of its fence line is
/// ignored), cut to one byte past the format's cap so the parser refuses it whole.
pub fn last_block(t: &str) -> Option<String> {
    last_block_of(t, FENCE)
}

/// [`last_block`] for blocks that open with `fence`. A fence line that goes on with more of a word
/// (`kaava-teams`, `kaava-playbook2`) is another language's, not this one's.
pub fn last_block_of(t: &str, fence: &str) -> Option<String> {
    let mut from = t.len();
    while let Some(start) = t[..from].rfind(fence) {
        from = start;
        let rest = &t[start + fence.len()..];
        if rest.starts_with(|c: char| c.is_alphanumeric() || c == '-' || c == '_') {
            continue;
        }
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

    /// The interview's block (§3.3): the newest after the send, through the same reader; checked
    /// whole (caps, unique numbers, a done block's summary); a broken one never panics and never
    /// passes a cap (CS4).
    #[test]
    fn a_questions_block_is_read_newest_and_checked_whole() {
        let round = r#"{"round": 2, "questions": [{"n": 1, "q": "Cache on disk?", "recommended": "Yes, under the app's data folder", "why": "Resume needs it"}, {"n": 2, "q": "Evict by age?", "recommended": "Yes, 30 days"}], "done": false, "summary": null}"#;
        let send = clock::parse("2026-11-27T14:00:30.000Z").unwrap();
        let w = window(&[reply(T0, "```kaava-questions\n{\"round\": 1}\n```"), reply(T1, &format!("Two questions:\n```kaava-questions\n{round}\n```\n"))]);
        let (text, at) = newest_questions(&w, "c1", send).unwrap();
        assert_eq!(at, clock::parse(T1).unwrap());
        let b = parse_questions(&text).unwrap();
        assert_eq!((b.round, b.questions.len(), b.done, b.questions[1].why.clone()), (2, 2, false, None));
        // A team block is not a questions block, nor the other way round.
        assert_eq!(newest_block_of(&w, "c1", send, TEAM_FENCE), None);
        assert_eq!(last_block_of("```kaava-questions2\n{}\n```", QUESTIONS_FENCE), None);
        let done = parse_questions(r#"{"round": 3, "questions": [], "done": true, "summary": "Disk cache, 30 days."}"#).unwrap();
        assert!(done.done && done.questions.is_empty());
        for (bad, why) in [
            (r#"{"round": 3, "questions": [], "done": true}"#.to_owned(), "a done block has a summary"),
            (r#"{"round": 1, "questions": []}"#.to_owned(), "at least one question"),
            (r#"{"round": 1, "questions": [{"n": 1, "q": "a", "recommended": "b"}, {"n": 1, "q": "c", "recommended": "d"}]}"#.to_owned(), "another question has n 1"),
            (r#"{"round": 1, "questions": [{"n": 1, "q": "", "recommended": "b"}]}"#.to_owned(), "q and recommended"),
            (format!(r#"{{"round": 1, "questions": [{{"n": 1, "q": "{}", "recommended": "b"}}]}}"#, "x".repeat(MAX_QUESTION_CHARS + 1)), "q and recommended"),
            (format!(r#"{{"round": 1, "questions": [{}]}}"#, (1..=MAX_QUESTIONS + 1).map(|n| format!(r#"{{"n": {n}, "q": "q", "recommended": "r"}}"#)).collect::<Vec<_>>().join(", ")), "questions at most"),
            (r#"{"round": 1, "questions": [{"n": 1, "q": "bell\u0007", "recommended": "b"}]}"#.to_owned(), "control character"),
        ] {
            assert!(parse_questions(&bad).unwrap_err().message.contains(why), "{bad}: {why}");
        }
        assert_eq!(parse_questions(&format!(r#"{{"round": 1, "questions": [{}]}}"#, (1..=MAX_QUESTIONS).map(|n| format!(r#"{{"n": {n}, "q": "q", "recommended": "r"}}"#)).collect::<Vec<_>>().join(", "))).map(|b| b.questions.len()), Ok(MAX_QUESTIONS));
        let e = parse_questions("{\"round\": 1,\n \"questions\": [}").unwrap_err();
        assert_eq!(e.line, Some(2));
        // Cut and flip: never a panic; whatever parses holds every cap.
        let base = round.as_bytes();
        let mut seed = 0x9e37_79b9u32;
        for cut in 0..base.len() {
            let _ = std::str::from_utf8(&base[..cut]).map(parse_questions);
        }
        for _ in 0..2000 {
            let mut b = base.to_vec();
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let i = seed as usize % b.len();
            b[i] = (seed >> 8) as u8;
            if let Ok(t) = std::str::from_utf8(&b)
                && let Ok(q) = parse_questions(t)
            {
                assert!(q.questions.len() <= MAX_QUESTIONS && q.questions.iter().all(|x| x.q.chars().count() <= MAX_QUESTION_CHARS && !x.q.trim().is_empty()));
            }
        }
    }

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

    /// Team Builder's Describe: a `kaava-team` block only (never a playbook's, nor a longer word's),
    /// after the send, the main chain's.
    #[test]
    fn a_team_block_is_read_by_its_own_fence_only() {
        let send = clock::parse("2026-11-27T14:00:30.000Z").unwrap();
        let both = "```kaava-playbook
P
```
```kaava-team
T
```
```kaava-teams
X
```";
        let w = window(&[reply(T0, "```kaava-team
old
```"), reply(T1, both)]);
        assert_eq!(newest_block_of(&w, "c1", send, TEAM_FENCE), Some(("T".into(), clock::parse(T1).unwrap())));
        assert_eq!(newest_block_of(&w, "c1", send, FENCE), Some(("P".into(), clock::parse(T1).unwrap())));
        assert_eq!(last_block_of("```kaava-teams
X
```", TEAM_FENCE), None);
        assert_eq!(last_block_of("```kaava-team json
{}
```", TEAM_FENCE), Some("{}".into()));
        // Only a playbook block after the send: no team.
        assert_eq!(newest_block_of(&window(&[reply(T1, "```kaava-playbook
P
```")]), "c1", send, TEAM_FENCE), None);
        let mut side = reply(T1, "```kaava-team
{}
```");
        side["isSidechain"] = true.into();
        assert_eq!(newest_block_of(&window(&[side]), "c1", 0, TEAM_FENCE), None);
    }
}
