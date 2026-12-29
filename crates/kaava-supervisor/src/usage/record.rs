//! The usage-only parse of a transcript line (the quota forecaster plan, §2.4; Task 1's shapes in
//! `docs/research/2026-11-25-claude-sessions.md`, "Usage shapes"): an `assistant` record's
//! `message.usage`, its ids, model, time and entry point, or a limit hit, or a fork's parent.
//! Everything else in the line is skipped by serde unread into any value (no message text, tool
//! input or path is ever kept: the structs have no field for them).
//!
//! - **A line is looked at only if it holds `"usage"`** ([`NEEDLE`], a byte search), or
//!   `"derived-from"` (a fork names its parent there, before the records it copied).
//! - **A limit hit** is a field, not wording: `isApiErrorMessage: true` with `error:
//!   "rate_limit"`; its window is `apiErrorParams.rate_limit_info.rateLimitType` and its reset
//!   `.resetsAt` (Unix seconds). Any other API error (an authentication failure, a server error)
//!   is nothing here: its usage is all zero.

use serde::Deserialize;

use super::prices::Tokens;
use crate::agents::{claude::clock, record::Model};

/// A line is parsed for usage only if it holds this.
pub const NEEDLE: &[u8] = b"\"usage\"";
/// Or this: a `derived-from` record (a fork's parent).
pub const FORK_NEEDLE: &[u8] = b"\"derived-from\"";

/// What a line says for usage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Record {
    /// One record of an API message (Claude Code writes a message as 1 to 9+ records, one per
    /// content block, with the same ids: the reader counts it once, with its largest output).
    Usage(Usage),
    /// A limit hit.
    Hit(Hit),
    /// This conversation is a fork of `parent` (its first records are copies of the parent's, with
    /// the same `message.id` and `requestId`).
    Fork { session: String, parent: String },
}

/// Where a conversation was started from (`entrypoint`): Claude Code's own CLI, or the Agent SDK
/// (a plugin's background session: `sdk-*`, or none at all in 2.0.77's bundled SDK).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Entry {
    Cli,
    Sdk,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Usage {
    /// The conversation (`sessionId`; a subagent's records carry its parent's).
    pub session: String,
    pub message_id: String,
    /// `requestId`; absent on a few old and `<synthetic>` records.
    pub request_id: Option<String>,
    pub model: String,
    pub at_ms: u64,
    pub entry: Entry,
    pub sidechain: bool,
    pub tokens: Tokens,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub session: String,
    pub at_ms: u64,
    /// `rateLimitType` as written (`seven_day_overage_included`, …): matched by the model's
    /// `HitWindow::from_type`.
    pub window: String,
    pub resets_at_s: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Line {
    #[serde(rename = "type")]
    kind: Option<String>,
    session_id: Option<String>,
    timestamp: Option<String>,
    entrypoint: Option<String>,
    request_id: Option<String>,
    #[serde(default)]
    is_sidechain: bool,
    #[serde(default)]
    is_api_error_message: bool,
    error: Option<String>,
    /// Any shape: only a word is taken ([`Line::model`]).
    effort: Option<serde_json::Value>,
    message: Option<Message>,
    api_error_params: Option<ErrorParams>,
    sessions: Option<Vec<Derived>>,
}

#[derive(Deserialize)]
struct Message {
    id: Option<String>,
    model: Option<String>,
    usage: Option<RawUsage>,
}

#[derive(Deserialize, Default)]
struct RawUsage {
    #[serde(default)]
    input_tokens: u64,
    #[serde(default)]
    output_tokens: u64,
    #[serde(default)]
    cache_creation_input_tokens: u64,
    #[serde(default)]
    cache_read_input_tokens: u64,
    cache_creation: Option<CacheCreation>,
}

#[derive(Deserialize)]
struct CacheCreation {
    #[serde(default)]
    ephemeral_5m_input_tokens: u64,
    #[serde(default)]
    ephemeral_1h_input_tokens: u64,
}

/// `apiErrorParams`: its one key Kaava reads is snake case (`rate_limit_info`), its fields camel
/// case, as Claude Code writes them.
#[derive(Deserialize)]
struct ErrorParams {
    rate_limit_info: Option<RateLimitInfo>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RateLimitInfo {
    rate_limit_type: Option<String>,
    resets_at: Option<u64>,
}

#[derive(Deserialize)]
struct Derived {
    id: Option<String>,
    via: Option<String>,
}

impl Line {
    /// The model and effort of a turn of the conversation's own agent: no subagent's, no error's.
    fn model(&self) -> Option<Model> {
        if self.kind.as_deref() != Some("assistant") || self.is_sidechain || self.is_api_error_message {
            return None;
        }
        Model::of(self.message.as_ref()?.model.as_deref(), self.effort.as_ref().and_then(serde_json::Value::as_str))
    }
}

/// Whether `line` is worth a usage parse (see the module docs). An `api-request*` record (hundreds
/// of KB that quote earlier records; its `type` comes in its first 100 bytes) never is.
pub fn wanted(line: &[u8]) -> bool {
    let head = &line[..line.len().min(100)];
    memchr::memmem::find(head, b"\"api-request").is_none() && (memchr::memmem::find(line, NEEDLE).is_some() || memchr::memmem::find(line, FORK_NEEDLE).is_some())
}

/// The usage `line` holds, if any (see the module docs). A line that is not JSON, or not of this
/// shape, is nothing (never guessed).
pub fn parse(line: &[u8]) -> Option<Record> {
    parse_with_model(line, "").0
}

/// [`parse`], and from the same parse the model of `session`'s own agent, if the line is a turn of its.
pub fn parse_with_model(line: &[u8], session: &str) -> (Option<Record>, Option<Model>) {
    serde_json::from_slice(line).map_or((None, None), |l| both(l, session))
}

fn both(l: Line, session: &str) -> (Option<Record>, Option<Model>) {
    let model = l.model().filter(|_| l.session_id.as_deref() == Some(session));
    (of_line(l), model)
}

/// [`parse_with_model`] of a line already parsed whole (`v`): the Spy parses a call's line for its events, and
/// takes its usage from that parse, not from a second one of the same bytes (gates U1 and A1).
pub fn from_value(v: &serde_json::Value, session: &str) -> (Option<Record>, Option<Model>) {
    Line::deserialize(v).map_or((None, None), |l| both(l, session))
}

fn of_line(l: Line) -> Option<Record> {
    let session = l.session_id.filter(|s| !s.is_empty() && s.len() <= 128)?;
    match l.kind.as_deref()? {
        "derived-from" => {
            let parent = l.sessions?.into_iter().rev().find(|d| d.via.as_deref() == Some("fork")).and_then(|d| d.id)?;
            Some(Record::Fork { session, parent })
        }
        "assistant" => {
            let at_ms = l.timestamp.as_deref().and_then(clock::parse)?;
            if l.is_api_error_message {
                if l.error.as_deref() != Some("rate_limit") {
                    return None;
                }
                let info = l.api_error_params.and_then(|p| p.rate_limit_info);
                let (window, resets_at_s) = info.map_or((String::new(), None), |i| (i.rate_limit_type.unwrap_or_default(), i.resets_at));
                return Some(Record::Hit(Hit { session, at_ms, window, resets_at_s }));
            }
            let m = l.message?;
            let u = m.usage?;
            // Cache writes by lifetime when Claude Code splits them; else all at the 5-minute rate.
            let (cw5, cw1) = match u.cache_creation {
                Some(c) if c.ephemeral_5m_input_tokens + c.ephemeral_1h_input_tokens == u.cache_creation_input_tokens => (c.ephemeral_5m_input_tokens, c.ephemeral_1h_input_tokens),
                _ => (u.cache_creation_input_tokens, 0),
            };
            let entry = match l.entrypoint.as_deref() {
                Some(e) if !e.starts_with("sdk") => Entry::Cli,
                _ => Entry::Sdk,
            };
            Some(Record::Usage(Usage {
                session,
                message_id: m.id.filter(|i| !i.is_empty() && i.len() <= 128)?,
                request_id: l.request_id.filter(|r| !r.is_empty() && r.len() <= 128),
                model: m.model.filter(|m| m.len() <= 128).unwrap_or_default(),
                at_ms,
                entry,
                sidechain: l.is_sidechain,
                tokens: Tokens { input: u.input_tokens, output: u.output_tokens, cache_write_5m: cw5, cache_write_1h: cw1, cache_read: u.cache_read_input_tokens },
            }))
        }
        _ => None,
    }
}

/// Every record in `bytes`' whole lines (a last line without `\n` is left out), in order.
pub fn records(bytes: &[u8]) -> Vec<Record> {
    let end = memchr::memrchr(b'\n', bytes).map_or(0, |i| i + 1);
    bytes[..end].split(|&b| b == b'\n').filter(|l| !l.is_empty() && wanted(l)).filter_map(parse).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> Vec<u8> {
        std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude-sessions").join(name)).unwrap()
    }

    #[test]
    fn a_split_message_is_one_id_in_several_records_and_the_synthetic_one_has_no_request_id() {
        let r = records(&fixture("usage-split-records.jsonl"));
        let usages: Vec<&Usage> = r.iter().filter_map(|r| if let Record::Usage(u) = r { Some(u) } else { None }).collect();
        assert_eq!(usages.len(), 7, "3 + 2 + 1 records, and the synthetic one");
        assert_eq!(usages.iter().filter(|u| u.message_id == usages[0].message_id).count(), 3);
        assert!(usages.iter().all(|u| u.entry == Entry::Cli && u.session == "3f6c2a91-5e0d-4b7a-9c18-0a2e4d6b8f13"));
        let synthetic = usages.iter().find(|u| u.model == "<synthetic>").unwrap();
        assert_eq!((synthetic.request_id.as_deref(), synthetic.tokens.total()), (None, 0));
        assert_eq!(usages[0].tokens, Tokens { input: 6, output: 410, cache_write_5m: 0, cache_write_1h: 12_000, cache_read: 18_000 });
    }

    #[test]
    fn only_a_rate_limit_error_is_a_hit_with_its_window_and_reset() {
        let r = records(&fixture("limit-hit.jsonl"));
        let hits: Vec<&Hit> = r.iter().filter_map(|r| if let Record::Hit(h) = r { Some(h) } else { None }).collect();
        assert_eq!(hits.len(), 1, "the server and authentication errors are not hits: {r:?}");
        assert_eq!((hits[0].window.as_str(), hits[0].resets_at_s), ("seven_day_overage_included", Some(1_796_029_200)));
        assert_eq!(hits[0].at_ms, clock::parse("2026-11-26T14:20:02.000Z").unwrap());
        assert_eq!(r.iter().filter(|r| matches!(r, Record::Usage(_))).count(), 1, "an API error's zero usage is not counted");
    }

    #[test]
    fn sdk_and_missing_entrypoints_are_background_and_cache_writes_keep_their_lifetime() {
        for name in ["sdk-background-usage.jsonl", "sdk-background-usage-2.0.77.jsonl"] {
            let r = records(&fixture(name));
            assert!(!r.is_empty(), "{name}");
            assert!(r.iter().all(|r| matches!(r, Record::Usage(u) if u.entry == Entry::Sdk)), "{name}");
        }
        let r = records(&fixture("sdk-background-usage.jsonl"));
        let Record::Usage(u) = &r[0] else { unreachable!() };
        assert!(u.tokens.cache_write_5m > 0 && u.tokens.cache_write_1h == 0);
    }

    /// The Spy's one parse: a line's usage taken from its parsed value is what the line's own parse
    /// gives, for every fixture's every line (usage, hits, forks, and the lines that are none).
    #[test]
    fn a_parsed_lines_usage_is_its_own_parse() {
        let mut seen = 0;
        for name in ["usage-split-records.jsonl", "limit-hit.jsonl", "sdk-background-usage.jsonl", "sdk-background-usage-2.0.77.jsonl", "forked.jsonl"] {
            for line in fixture(name).split(|&b| b == b'\n').filter(|l| !l.is_empty()) {
                let Ok(v) = serde_json::from_slice::<serde_json::Value>(line) else { continue };
                assert_eq!(from_value(&v, "").0, parse(line), "{name}: {}", String::from_utf8_lossy(line));
                seen += usize::from(parse(line).is_some());
            }
        }
        assert!(seen >= 10, "the fixtures' records: {seen}");
    }

    #[test]
    fn a_fork_names_its_parent_and_a_torn_or_foreign_line_is_nothing() {
        let r = records(&fixture("forked.jsonl"));
        assert_eq!(r.first(), Some(&Record::Fork { session: "2488c0af-87b6-4c99-9c91-69d76b18fc88".into(), parent: "475f712f-ca6b-429a-b5e9-acf779222fa9".into() }));
        let line = br#"{"type":"assistant","sessionId":"s","timestamp":"2026-11-26T10:00:04.000Z","message":{"id":"m","model":"claude-opus-5-5","usage":{"input_tokens":1,"output_tokens":2}}}"#;
        assert!(matches!(parse(line), Some(Record::Usage(_))));
        assert_eq!(parse(&line[..line.len() - 1]), None, "torn");
        assert_eq!(records(line), Vec::new(), "no newline: not a whole line");
        let user = br#"{"type":"user","sessionId":"s","timestamp":"2026-11-26T10:00:04.000Z","message":{"content":"\"usage\""}}"#;
        assert_eq!(parse(user), None, "a prompt that quotes the word is not usage");
    }
}
