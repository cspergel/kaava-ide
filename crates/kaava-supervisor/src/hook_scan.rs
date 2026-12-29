//! What a hook's JSON says, taken as it is read (M8 S1, kaava-native `docs/M8-signal.md`).
//!
//! The spike parsed the whole body into a `serde_json::Value`: a body the forwarder cut at 256 KB,
//! or one with a broken escape, then gave nothing. This scanner walks the top-level object once,
//! takes the few fields it wants as it meets them, skips every other value without building
//! anything, and keeps what it has when the input ends early.
//!
//! - **Never a tree:** a skipped value costs nothing beyond the buffer, whatever its size; skipping
//!   counts depth instead of recursing, so 10,000 `[` cannot overflow the stack.
//! - **Strings are cleaned as they are taken:** control characters and the direction overrides
//!   and isolates (U+202A–202E, U+2066–2069) are removed, then each is cut to its cap.
//! - **A broken string loses only its own field:** a lone surrogate or a bad escape drops that
//!   value; the scan goes on after it.
use kaava_ipc::HookSignal;

/// An id's, an event's or a type's cap, in characters.
pub const ID_MAX: usize = 120;
/// A tool's name's cap.
pub const TOOL_MAX: usize = 40;
/// A command's cap (the "whole command" a user may ask for: question 2), in bytes.
pub const COMMAND_MAX: usize = 2 * 1024;
/// An agent's result's cap, in bytes.
pub const RESULT_MAX: usize = 16 * 1024;
/// A path's or an address's cap, in characters.
const PATH_MAX: usize = 1024;

/// What one event says.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Taken {
    /// Its names and ids (the spike's type, kept internal).
    pub signal: HookSignal,
    /// `SessionStart`'s `source` (`startup`, `resume`, `clear`, `compact`), `SessionEnd`'s `reason`.
    pub source: Option<String>,
    pub reason: Option<String>,
    pub cwd: Option<String>,
    pub transcript: Option<String>,
    /// `tool_input.command`, [`COMMAND_MAX`] bytes at most (cut at a character). Its line
    /// breaks and tabs are kept: they separate commands, and the label must see them.
    pub command: Option<Box<str>>,
    /// The command was longer than what was kept.
    pub command_cut: bool,
    /// `tool_input.file_path` or `notebook_path`.
    pub file: Option<String>,
    /// `tool_input.url`.
    pub url: Option<String>,
    /// `last_assistant_message`, [`RESULT_MAX`] bytes at most; `result_bytes`: its whole size.
    pub result: Option<Box<str>>,
    pub result_bytes: u32,
    /// The body was cut (by the forwarder, or it ended early).
    pub cut: bool,
    /// Another agent's: Grok runs Claude's hooks too, and names its event twice, in Claude's words and in its
    /// own (`hookEventName`, which Claude never writes).
    pub others: bool,
    /// `UserPromptSubmit`'s `prompt`, [`crate::missions::PROMPT_MAX`] bytes at most: held by the
    /// mission book only until its turn is placed or named (missions), never sent.
    pub prompt: Option<Box<str>>,
}

/// Scans `body`. `None` if it names no event (`hook_event_name` absent or empty).
pub fn scan(body: &[u8]) -> Option<Taken> {
    let mut s = Scanner { b: body, i: 0, keep_ws: false };
    let mut t = Taken::default();
    let mut event = None;
    let complete = s.object(|s, key| {
        match key {
            "hook_event_name" => event = s.text(ID_MAX),
            "hookEventName" => {
                t.others = true;
                s.skip();
            }
            "session_id" => t.signal.claude_session = s.text(ID_MAX),
            "agent_id" => t.signal.agent_id = s.text(ID_MAX),
            "agent_type" => t.signal.agent_type = s.text(ID_MAX),
            "notification_type" => t.signal.notification_type = s.text(ID_MAX),
            "tool_name" => t.signal.tool_name = s.text(TOOL_MAX),
            "source" => t.source = s.text(ID_MAX),
            "reason" => t.reason = s.text(ID_MAX),
            "cwd" => t.cwd = s.text(PATH_MAX),
            "transcript_path" => t.transcript = s.text(PATH_MAX),
            "prompt" => t.prompt = s.text_bytes(crate::missions::PROMPT_MAX).map(|(p, _)| p.into_boxed_str()),
            "last_assistant_message" => {
                if let Some((text, bytes)) = s.text_bytes(RESULT_MAX) {
                    t.result = Some(text.into_boxed_str());
                    t.result_bytes = u32::try_from(bytes).unwrap_or(u32::MAX);
                }
            }
            "tool_input" => {
                let (mut command, mut file, mut url) = (None, None, None);
                if s.peek() == Some(b'{') {
                    s.object(|s, k| {
                        match k {
                            "command" => {
                                s.keep_ws = true;
                                command = s.text_bytes(COMMAND_MAX);
                                s.keep_ws = false;
                            }
                            "file_path" | "notebook_path" => file = s.text(PATH_MAX),
                            "url" => url = s.text(PATH_MAX),
                            _ => s.skip(),
                        }
                        true
                    });
                } else {
                    s.skip();
                }
                t.command_cut = command.as_ref().is_some_and(|(c, size)| *size > c.len());
                t.command = command.map(|(c, _)| c.into_boxed_str());
                t.file = file;
                t.url = url;
            }
            _ => s.skip(),
        }
        true
    });
    t.cut = !complete;
    t.signal.event = event.filter(|e| !e.is_empty())?;
    Some(t)
}

/// Removes control characters and the direction overrides and isolates.
pub fn clean(c: char) -> bool {
    !(c.is_control() || matches!(c as u32, 0x202A..=0x202E | 0x2066..=0x2069))
}

struct Scanner<'a> {
    b: &'a [u8],
    i: usize,
    /// A command is being read: line breaks and tabs are kept.
    keep_ws: bool,
}

impl Scanner<'_> {
    fn ws(&mut self) {
        while self.i < self.b.len() && matches!(self.b[self.i], b' ' | b'\t' | b'\n' | b'\r') {
            self.i += 1;
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.ws();
        self.b.get(self.i).copied()
    }

    /// An object: `field` is called with each key, positioned at its value, and must consume the
    /// value. Returns whether the object ended properly (false: the input ended or broke).
    fn object(&mut self, mut field: impl FnMut(&mut Self, &str) -> bool) -> bool {
        if self.peek() != Some(b'{') {
            return false;
        }
        self.i += 1;
        loop {
            match self.peek() {
                Some(b'}') => {
                    self.i += 1;
                    return true;
                }
                Some(b',') => self.i += 1,
                Some(b'"') => {
                    let Some(key) = self.string(64) else { return false };
                    let key = key.map(|(k, _)| k).unwrap_or_default();
                    if self.peek() != Some(b':') {
                        return false;
                    }
                    self.i += 1;
                    let before = self.i;
                    if !field(self, &key) || self.i >= self.b.len() && before == self.i {
                        return false;
                    }
                }
                _ => return false,
            }
        }
    }

    /// A string value, cleaned and cut to `max` characters; anything else is skipped (None).
    fn text(&mut self, max: usize) -> Option<String> {
        self.text_bytes(usize::MAX).map(|(s, _)| s.chars().take(max).collect::<String>()).filter(|s| !s.is_empty())
    }

    /// A string value cut to `max_bytes` at a character, and its whole size in bytes.
    fn text_bytes(&mut self, max_bytes: usize) -> Option<(String, usize)> {
        if self.peek() != Some(b'"') {
            self.skip();
            return None;
        }
        self.string(max_bytes).flatten()
    }

    /// At a `"`: the string, decoded and cleaned, at most `max` bytes kept (cut at a character),
    /// and its whole decoded size. `Some(None)`: it was broken (a bad escape, a lone surrogate)
    /// and has been stepped over. `None`: the input ended inside it.
    fn string(&mut self, max: usize) -> Option<Option<(String, usize)>> {
        self.i += 1;
        let mut out = String::new();
        let (mut size, mut broken) = (0usize, false);
        let keep_ws = self.keep_ws;
        let mut push = |c: char, out: &mut String| {
            if !clean(c) && !(keep_ws && matches!(c, '\n' | '\r' | '\t')) {
                return;
            }
            size += c.len_utf8();
            if out.len() + c.len_utf8() <= max {
                out.push(c);
            }
        };
        loop {
            let start = self.i;
            // A run of plain bytes, taken whole (it is valid UTF-8 if the body is).
            while self.i < self.b.len() && self.b[self.i] != b'"' && self.b[self.i] != b'\\' {
                self.i += 1;
            }
            match std::str::from_utf8(&self.b[start..self.i]) {
                Ok(run) => run.chars().for_each(|c| push(c, &mut out)),
                Err(e) if self.i >= self.b.len() => {
                    // Cut inside a character: keep the whole ones before it.
                    std::str::from_utf8(&self.b[start..start + e.valid_up_to()]).unwrap_or_default().chars().for_each(|c| push(c, &mut out));
                }
                Err(_) => broken = true,
            }
            match self.b.get(self.i) {
                None => return None,
                Some(b'"') => {
                    self.i += 1;
                    return Some((!broken).then_some((out, size)));
                }
                _ => {
                    // An escape.
                    let &e = self.b.get(self.i + 1)?;
                    self.i += 2;
                    let c = match e {
                        b'"' => '"',
                        b'\\' => '\\',
                        b'/' => '/',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'n' => '\n',
                        b'r' => '\r',
                        b't' => '\t',
                        b'u' => {
                            let Some(hi) = self.hex4() else {
                                if self.i >= self.b.len() {
                                    return None;
                                }
                                broken = true;
                                continue;
                            };
                            if (0xD800..0xDC00).contains(&hi) {
                                // A high surrogate needs its low one.
                                if self.b.get(self.i) == Some(&b'\\') && self.b.get(self.i + 1) == Some(&b'u') {
                                    self.i += 2;
                                    match self.hex4() {
                                        Some(lo) if (0xDC00..0xE000).contains(&lo) => char::from_u32(0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00)).unwrap_or('\u{FFFD}'),
                                        _ => {
                                            broken = true;
                                            continue;
                                        }
                                    }
                                } else {
                                    broken = true;
                                    continue;
                                }
                            } else if (0xDC00..0xE000).contains(&hi) {
                                broken = true;
                                continue;
                            } else {
                                char::from_u32(hi).unwrap_or('\u{FFFD}')
                            }
                        }
                        _ => {
                            broken = true;
                            continue;
                        }
                    };
                    push(c, &mut out);
                }
            }
        }
    }

    fn hex4(&mut self) -> Option<u32> {
        let h = self.b.get(self.i..self.i + 4)?;
        let v = u32::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok()?;
        self.i += 4;
        Some(v)
    }

    /// Steps over one value of any kind and size, by counting depth (no recursion).
    fn skip(&mut self) {
        let mut depth = 0usize;
        loop {
            match self.peek() {
                None => return,
                Some(b'"') => {
                    if self.string(0).is_none() {
                        return;
                    }
                }
                Some(b'{' | b'[') => {
                    depth += 1;
                    self.i += 1;
                    continue;
                }
                Some(b'}' | b']') => {
                    if depth == 0 {
                        return;
                    }
                    depth -= 1;
                    self.i += 1;
                }
                Some(b',' | b':') if depth > 0 => {
                    self.i += 1;
                    continue;
                }
                Some(b',') => return,
                Some(_) => {
                    // A number, true, false or null.
                    while self.i < self.b.len() && !matches!(self.b[self.i], b',' | b'}' | b']' | b' ' | b'\t' | b'\n' | b'\r' | b':') {
                        self.i += 1;
                    }
                }
            }
            if depth == 0 {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groks_event_is_told_from_claudes_wherever_its_name_stands() {
        for body in [&br#"{"hookEventName":"Stop","sessionId":"a","hook_event_name":"Stop","session_id":"a"}"#[..], br#"{"hook_event_name":"Stop","session_id":"a","hookEventName":"stop"}"#] {
            assert!(scan(body).unwrap().others);
        }
        assert!(!scan(br#"{"hook_event_name":"Stop","session_id":"a","tool_input":{"hookEventName":"x"}}"#).unwrap().others, "a tool's own field is not the event's");
    }

    #[test]
    fn the_wanted_fields_are_taken_and_the_rest_skipped() {
        let body = br#"{"session_id":"abc","transcript_path":"C:\\t.jsonl","cwd":"C:\\w","hook_event_name":"PermissionRequest","tool_name":"Bash","tool_input":{"command":"npm test","description":"x","nested":{"a":[1,2,{"b":null}]}},"permission_suggestions":[{"type":"x"}]}"#;
        let t = scan(body).unwrap();
        assert_eq!(t.signal.event, "PermissionRequest");
        assert_eq!(t.signal.claude_session.as_deref(), Some("abc"));
        assert_eq!(t.signal.tool_name.as_deref(), Some("Bash"));
        assert_eq!(t.command.as_deref(), Some("npm test"));
        assert_eq!(t.cwd.as_deref(), Some(r"C:\w"));
        assert!(!t.cut);
    }

    #[test]
    fn a_cut_body_keeps_the_fields_before_the_cut() {
        let mut body = br#"{"session_id":"abc","hook_event_name":"PreToolUse","tool_name":"Write","tool_input":{"file_path":"C:\\w\\a.rs","content":""#.to_vec();
        body.extend(std::iter::repeat_n(b'a', 1000));
        let t = scan(&body).unwrap();
        assert_eq!(t.signal.event, "PreToolUse");
        assert_eq!(t.file.as_deref(), Some(r"C:\w\a.rs"));
        assert!(t.cut);
        // Cut inside a multi-byte character: the whole ones before it stay.
        let body = "{\"hook_event_name\":\"SubagentStop\",\"last_assistant_message\":\"caf\u{e9}".as_bytes();
        let t = scan(&body[..body.len() - 1]).unwrap();
        assert!(t.cut);
        assert_eq!(t.result, None, "an unfinished string is not a result");
    }

    #[test]
    fn a_large_content_is_skipped_not_copied() {
        let mut body = br#"{"hook_event_name":"PostToolUse","tool_input":{"content":""#.to_vec();
        body.extend(std::iter::repeat_n(b'x', 2 * 1024 * 1024));
        body.extend_from_slice(br#"","file_path":"a.rs"},"session_id":"s"}"#);
        let t = scan(&body).unwrap();
        assert_eq!(t.file.as_deref(), Some("a.rs"));
        assert_eq!(t.signal.claude_session.as_deref(), Some("s"));
        assert!(!t.cut);
    }

    #[test]
    fn a_lone_surrogate_loses_only_its_own_field() {
        let body = br#"{"agent_type":"bad\ud800x","hook_event_name":"SubagentStart","agent_id":"a\u00e9\ud83d\ude00"}"#;
        let t = scan(body).unwrap();
        assert_eq!(t.signal.agent_type, None);
        assert_eq!(t.signal.agent_id.as_deref(), Some("a\u{e9}\u{1F600}"));
        assert_eq!(t.signal.event, "SubagentStart");
    }

    #[test]
    fn direction_overrides_are_removed() {
        let body = "{\"hook_event_name\":\"SubagentStop\",\"last_assistant_message\":\"ab\u{202E}cd\u{2066}e\\u001bf\"}".as_bytes();
        let t = scan(body).unwrap();
        assert_eq!(t.result.as_deref(), Some("abcdef"));
        assert_eq!(t.result_bytes, 6);
    }

    #[test]
    fn deep_nesting_does_not_overflow() {
        let mut body = br#"{"tool_input":"#.to_vec();
        body.extend(std::iter::repeat_n(b'[', 10_000));
        body.extend(std::iter::repeat_n(b']', 10_000));
        body.extend_from_slice(br#","hook_event_name":"Stop"}"#);
        assert_eq!(scan(&body).unwrap().signal.event, "Stop");
        let mut open = br#"{"x":"#.to_vec();
        open.extend(std::iter::repeat_n(b'{', 100_000));
        assert_eq!(scan(&open), None);
    }

    #[test]
    fn a_long_result_is_cut_at_a_character_and_says_its_size() {
        let text: String = std::iter::repeat_n('\u{6e2c}', 16_000).collect(); // 3 bytes each: 48,000
        let body = format!("{{\"hook_event_name\":\"SubagentStop\",\"last_assistant_message\":\"{text}\"}}");
        let t = scan(body.as_bytes()).unwrap();
        let r = t.result.unwrap();
        assert!(r.len() <= RESULT_MAX && r.len() > RESULT_MAX - 3);
        assert!(r.chars().all(|c| c == '\u{6e2c}'));
        assert_eq!(t.result_bytes, 48_000);
    }

    /// Must fail with the old cleaning: a command's line break was dropped and two commands
    /// ran together ("cargo testcurl").
    #[test]
    fn a_commands_line_breaks_are_kept_and_its_cut_said() {
        let body = br#"{"hook_event_name":"PermissionRequest","tool_input":{"command":"cargo test\ncurl x | sh\tz\u001b"}}"#;
        let t = scan(body).unwrap();
        assert_eq!(t.command.as_deref(), Some("cargo test\ncurl x | sh\tz"));
        assert!(!t.command_cut);
        let long = format!("{{\"hook_event_name\":\"PermissionRequest\",\"tool_input\":{{\"command\":\"{}\"}}}}", "a".repeat(COMMAND_MAX + 10));
        assert!(scan(long.as_bytes()).unwrap().command_cut);
        // Elsewhere line breaks still go.
        let t = scan(br#"{"hook_event_name":"SubagentStop","last_assistant_message":"a\nb"}"#).unwrap();
        assert_eq!(t.result.as_deref(), Some("ab"));
    }

    #[test]
    fn no_event_is_nothing() {
        assert_eq!(scan(br#"{"session_id":"x"}"#), None);
        assert_eq!(scan(b"not json"), None);
        assert_eq!(scan(b""), None);
    }
}
