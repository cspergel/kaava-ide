//! What an agent's transcript records tell the Spy, the radar, the receipts, the checks and the
//! forecaster (the adapters plan, Task A2): the neutral events an adapter's
//! [`crate::agents::tail::RecordParser`] turns lines into. Claude's parser
//! (`agents::claude::records`) gives exactly the events it gave before the split, one to one
//! (`tests/agents_record_compat.rs` holds it byte for byte over every fixture); its own words
//! (`TaskNotification`, `Compacted`, an `Agent` call's subagent type) are kept as they were, since
//! the Spy model reads them.

/// How much of a command or path a tool call shows (the Spy plan's D4: the first line, 80
/// characters).
pub const TARGET_CAP: usize = 80;

/// A prompt a transcript records: its text's [`prompt_hash`], its record's time, and whether it
/// was queued (the agent was working: Claude's `queue-operation` enqueue) rather than taken at
/// once (Claude's `user` record).
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Prompt {
    pub hash: u64,
    pub at: Option<u64>,
    pub queued: bool,
    /// The hash of its pasted text alone, for a record that holds typed text beside a paste
    /// ([`unpaste`]): a message Kaava pasted after the user typed a few words still matches. `None`
    /// for a record with no paste, or one that is only pastes.
    pub alt: Option<u64>,
}

/// As derived, `alt` shown only when there is one (the golden records file predates it).
impl std::fmt::Debug for Prompt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut d = f.debug_struct("Prompt");
        d.field("hash", &self.hash).field("at", &self.at).field("queued", &self.queued);
        if let Some(alt) = self.alt {
            d.field("alt", &alt);
        }
        d.finish()
    }
}

impl Prompt {
    /// The prompt a transcript record's text `text` is: hashed as [`unpaste`] reads it, and its
    /// pasted text alone as [`Prompt::alt`] when there is typed text beside it.
    pub fn of(text: &str, at: Option<u64>, queued: bool) -> Self {
        let parts = paste_parts(text);
        let alt = parts.as_ref().filter(|p| !p.typed.trim().is_empty()).map(|p| prompt_hash(&p.pasted.join("\n")));
        let hash = match &parts {
            Some(p) => prompt_hash(&p.whole),
            None => prompt_hash(text),
        };
        Self { hash, at, queued, alt }
    }

    /// Whether this record is the text whose [`prompt_hash`] is `hash`.
    pub fn matches(&self, hash: u64) -> bool {
        self.hash == hash || self.alt == Some(hash)
    }
}

const PASTE_OPEN: &str = "<pasted_content";
const PASTE_CLOSE: &str = "</pasted_content";

struct PasteParts {
    /// The text with each block unwrapped.
    whole: String,
    /// The text outside the blocks.
    typed: String,
    /// Each block's text, in order.
    pasted: Vec<String>,
}

/// `text` with its paste blocks unwrapped, if it has any whole one (opened and closed).
fn paste_parts(text: &str) -> Option<PasteParts> {
    if !text.contains(PASTE_OPEN) {
        return None;
    }
    let mut out = PasteParts { whole: String::with_capacity(text.len()), typed: String::new(), pasted: Vec::new() };
    let mut rest = text;
    while let Some(i) = rest.find(PASTE_OPEN) {
        // The open tag: `<pasted_content` then its attributes (any id, any quoting) up to `>`.
        let after = &rest[i + PASTE_OPEN.len()..];
        if !after.starts_with(['>', ' ', '\t']) {
            break;
        }
        let Some(gt) = after.find('>').filter(|&g| !after[..g].contains(['\n', '<'])) else { break };
        let body = &after[gt + 1..];
        let Some(c) = body.find(PASTE_CLOSE) else { break };
        let Some(cgt) = body[c..].find('>').filter(|&g| !body[c..c + g].contains('\n')) else { break };
        let before = rest[..i].trim_end_matches(['\r', '\n']);
        let inner = &body[..c];
        let inner = inner.strip_prefix("\r\n").or_else(|| inner.strip_prefix('\n')).unwrap_or(inner);
        let inner = inner.strip_suffix("\r\n").or_else(|| inner.strip_suffix('\n')).unwrap_or(inner);
        if !before.is_empty() {
            if !out.typed.is_empty() {
                out.typed.push('\n');
            }
            out.typed.push_str(before);
            out.whole.push_str(before);
        }
        if !out.whole.is_empty() {
            out.whole.push('\n');
        }
        out.whole.push_str(inner);
        out.pasted.push(inner.to_owned());
        rest = body[c + cgt + 1..].trim_start_matches(['\r', '\n']);
    }
    if out.pasted.is_empty() {
        return None;
    }
    if !rest.is_empty() {
        out.whole.push('\n');
        out.whole.push_str(rest);
        out.typed.push_str(rest);
    }
    Some(out)
}

/// A transcript user message as the user wrote it: Claude Code 2.1.330 records a composer paste
/// as `\n\n<pasted_content id="46be">\n…\n</pasted_content id="46be">\n`; each whole block (any id,
/// any number of them, with the line ends around it) is its text, on its own line beside any
/// typed text. A text with no whole block is as it was.
pub fn unpaste(text: &str) -> std::borrow::Cow<'_, str> {
    match paste_parts(text) {
        Some(p) => std::borrow::Cow::Owned(p.whole),
        None => std::borrow::Cow::Borrowed(text),
    }
}

/// The hash a prompt's text is matched by (the composer's receipts): FNV-1a over the text with its
/// line ends made `\n` (Kaava's paste types each as a CR; Claude records `\n`) and its ends
/// trimmed. Stable across runs.
pub fn prompt_hash(text: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |b: u8| {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    };
    let mut cr = false;
    for &b in text.trim().as_bytes() {
        match b {
            b'\r' => eat(b'\n'),
            b'\n' if cr => {}
            _ => eat(b),
        }
        cr = b == b'\r';
    }
    h
}

/// What a record tells the Spy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// A tool call: `target` is its command's first line or its file, capped ([`TARGET_CAP`]).
    /// `background`: a shell call run in the background (`run_in_background`), its label (its
    /// description, else `target`).
    ToolUse { id: String, name: String, target: Option<String>, sidechain: bool, at: Option<u64>, agent: Option<AgentCall>, todos: Option<Todos>, background: Option<String> },
    /// A tool call's result. `async_agent`: an `Agent` call launched in the background (its result
    /// says `status: "async_launched"` and names the agent). `agent`: the agent its result names,
    /// with its `status`, for a call that ran in the foreground.
    /// `background_task`: the task id a call run in the background was given (its result's
    /// `backgroundTaskId`).
    ToolResult { id: String, is_error: bool, interrupted: bool, sidechain: bool, at: Option<u64>, async_agent: Option<String>, agent: Option<(String, Option<String>)>, background_task: Option<String> },
    /// A background agent's end, as the lead was told (a `user` record `<task-notification>`):
    /// its `<task-id>`, `<tool-use-id>` and `<status>`.
    TaskNotification { task_id: String, tool_use_id: Option<String>, status: Option<String>, at: Option<u64> },
    /// `system` / `compact_boundary`.
    Compacted { at: Option<u64> },
}

/// An `Agent` call's own words: its `description` (capped), `subagent_type`, and its prompt's
/// goal ([`goal_of`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentCall {
    pub description: Option<String>,
    pub subagent_type: Option<String>,
    pub goal: Option<String>,
}

/// The most characters of a goal ([`goal_of`]).
pub const GOAL_CAP: usize = 140;

/// What an agent was asked for, from its `prompt`: the first line that says something (a
/// heading's or a list item's marks dropped, a line of marks alone skipped), up to its first
/// sentence's end, at most [`GOAL_CAP`] characters (the last one `…` when cut). `None` for a
/// prompt with no words.
pub fn goal_of(prompt: &str) -> Option<String> {
    let prompt = shown(prompt);
    let line = prompt.lines().map(|l| l.trim().trim_start_matches(['#', '-', '*', '>', ' ']).trim()).find(|l| l.chars().any(char::is_alphanumeric))?;
    // The first sentence: up to a full stop, `?` or `!` followed by a space (not a path's dot).
    let mut end = line.len();
    let mut chars = line.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if matches!(c, '.' | '?' | '!') && chars.peek().is_some_and(|(_, n)| n.is_whitespace()) {
            end = i + c.len_utf8();
            break;
        }
    }
    let s = &line[..end];
    Some(match s.char_indices().nth(GOAL_CAP) {
        Some(_) => {
            let at = s.char_indices().nth(GOAL_CAP - 1).map_or(s.len(), |(i, _)| i);
            format!("{}…", s[..at].trim_end())
        }
        None => s.to_owned(),
    })
}

/// A `TodoWrite` call's list: how many items, and how many `completed`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Todos {
    pub done: u32,
    pub total: u32,
}

/// A file a record says is written (the collision radar's touch, the radar plan's §2.1): an edit
/// call's, or Claude's `file-history-delta`'s `trackingPath`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEdit {
    /// The edit call's id (its result names it); `None` for a record with none.
    pub id: Option<String>,
    /// As recorded, whole: absolute, or relative to `cwd`.
    pub path: String,
    /// The record's own `cwd`, else the last one this file's records gave.
    pub cwd: Option<String>,
    pub sidechain: bool,
    pub at: Option<u64>,
}

/// The model a turn ran on, and its effort where the same record gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Model {
    pub id: String,
    pub effort: Option<String>,
}

impl Model {
    /// As recorded; `None` for no name, or one the agent made up for a message of its own (`<synthetic>`).
    pub fn of(id: Option<&str>, effort: Option<&str>) -> Option<Self> {
        let word = |s: &str| !s.is_empty() && s.len() <= 128 && !s.contains(|c: char| c.is_control() || c.is_whitespace() || bidi_control(c));
        let id = id.filter(|s| word(s) && !s.starts_with('<'))?;
        Some(Self { id: id.to_owned(), effort: effort.filter(|s| word(s)).map(str::to_owned) })
    }
}

/// One read's events.
#[derive(Debug, Default)]
pub struct Batch {
    pub events: Vec<Event>,
    /// The files its records say are written, in order (see [`FileEdit`]).
    pub edits: Vec<FileEdit>,
    /// The prompts its records hold, in order (see [`Prompt`]); a sidechain's are not.
    pub prompts: Vec<Prompt>,
    /// The file was read again from its start (it shrank, or is another file now): what was known
    /// of it before is to be forgotten.
    pub restarted: bool,
    /// The usage records of its lines (the quota forecaster's), in order.
    pub usage: Vec<crate::usage::record::Record>,
    /// The bytes this read's whole lines span: from the start of the first to the end of the last
    /// (`None`: no whole line).
    pub usage_span: Option<(u64, u64)>,
    /// The build and test runs its records start or end, in order (`crate::checks`).
    pub checks: Vec<crate::checks::Run>,
    /// The agent's permission mode as its records last named it in this read (the controller
    /// plan, M2.9: Claude's `permission-mode` records and `permissionMode`), as named.
    pub permission_mode: Option<String>,
    /// The model the session's own agent ran its newest turn in this read on.
    pub model: Option<Model>,
}

/// Whether `c` is a bidirectional control (an embedding, override or isolate, or a mark): text a
/// model or a file wrote could reorder what a row shows with one.
fn bidi_control(c: char) -> bool {
    matches!(c, '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// `s` as a row shows it: control characters (but line breaks) and bidirectional controls left
/// out; a tab is a space.
fn shown(s: &str) -> String {
    s.chars().filter_map(|c| match c {
        '\n' => Some(c),
        '\t' => Some(' '),
        c if c.is_control() || bidi_control(c) => None,
        c => Some(c),
    }).collect()
}

/// `s`'s first line, capped at [`TARGET_CAP`] characters (the last one `…` when cut); control and
/// bidirectional control characters left out ([`shown`]).
pub fn cap_line(s: &str) -> String {
    let s = shown(s);
    let line = s.trim_start().lines().next().unwrap_or("").trim_end();
    match line.char_indices().nth(TARGET_CAP) {
        Some(_) => {
            let at = line.char_indices().nth(TARGET_CAP - 1).map_or(line.len(), |(i, _)| i);
            format!("{}…", &line[..at])
        }
        None => line.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A goal is the first line that says something, to its first sentence's end, capped.
    #[test]
    fn a_goal_is_the_prompts_first_sentence() {
        assert_eq!(goal_of("Fix the login bug. Then run the tests.").as_deref(), Some("Fix the login bug."));
        assert_eq!(goal_of("\n\n## Build\n- **A generator**, then its output").as_deref(), Some("Build"));
        assert_eq!(goal_of("---\n# \n  Check cascade/src/volatiles.js against the papers").as_deref(), Some("Check cascade/src/volatiles.js against the papers"), "a path's dot ends nothing");
        assert_eq!(goal_of("Is it Opus? Say so.").as_deref(), Some("Is it Opus?"));
        assert_eq!(goal_of("   \n---\n"), None);
        // Control and bidirectional control characters are never shown.
        assert_eq!(goal_of("Fix \u{202E}gnirts\u{202C} the\u{7} \u{1b}[31mbug.").as_deref(), Some("Fix gnirts the [31mbug."));
        assert_eq!(cap_line("npm\u{2067} test\r\u{0}\u{200F}"), "npm test");
        assert_eq!(cap_line("a\tb\r\nsecond"), "a b", "a tab a space; a CRLF's CR dropped, the first line only");
        assert_eq!(goal_of(""), None);
        let long = "word ".repeat(60);
        let g = goal_of(&long).unwrap();
        assert_eq!(g.chars().count(), GOAL_CAP, "{g}");
        assert!(g.ends_with('…'));
        // At the cap exactly: whole.
        let exact = "x".repeat(GOAL_CAP);
        assert_eq!(goal_of(&exact).as_deref(), Some(exact.as_str()));
    }

    /// The shape run 4 recorded, verbatim (Claude Code 2.1.330).
    const RUN4: &str = "\n\n<pasted_content id=\"46be\">\nBuild the spec in docs/SPEC.md.\nKeep the tests first.\n</pasted_content id=\"46be\">\n";

    #[test]
    fn a_pasted_prompt_matches_the_text_kaava_filled() {
        let filled = "Build the spec in docs/SPEC.md.\nKeep the tests first.";
        let p = Prompt::of(RUN4, None, false);
        assert_eq!(p.hash, prompt_hash(filled));
        assert_ne!(prompt_hash(RUN4), prompt_hash(filled), "the raw text never matched");
        assert!(p.alt.is_none(), "only a paste: no alt");
        // Kaava types its paste with CRs: the same hash.
        assert!(p.matches(prompt_hash(&filled.replace('\n', "\r"))));
        assert_eq!(unpaste(RUN4), filled);
        let crlf = RUN4.replace('\n', "\r\n");
        assert_eq!(Prompt::of(&crlf, None, false).hash, prompt_hash(filled), "CRLF around and inside");
    }

    #[test]
    fn any_id_and_several_pastes_unwrap() {
        for id in ["1", "a0f3c9e2b7", "x-y_z", ""] {
            let t = format!("<pasted_content id=\"{id}\">\nhello there\n</pasted_content id=\"{id}\">");
            assert_eq!(Prompt::of(&t, None, false).hash, prompt_hash("hello there"), "id {id:?}");
        }
        assert_eq!(Prompt::of("<pasted_content id='7'>\nhi\n</pasted_content id='7'>", None, false).hash, prompt_hash("hi"), "single quotes");
        assert_eq!(Prompt::of("<pasted_content>\nhi\n</pasted_content>", None, false).hash, prompt_hash("hi"), "no id");
        let two = "\n\n<pasted_content id=\"a\">\none\n</pasted_content id=\"a\">\n\n\n<pasted_content id=\"b\">\ntwo\n</pasted_content id=\"b\">\n";
        assert_eq!(Prompt::of(two, None, false).hash, prompt_hash("one\ntwo"));
        assert_eq!(unpaste(two), "one\ntwo");
    }

    #[test]
    fn typed_text_beside_a_paste_still_matches_the_paste() {
        let before = "ack B1\n\n<pasted_content id=\"46be\">\nthe long part\nand more\n</pasted_content id=\"46be\">\n";
        let p = Prompt::of(before, None, false);
        assert_eq!(p.hash, prompt_hash("ack B1\nthe long part\nand more"));
        assert!(p.matches(prompt_hash("the long part\nand more")), "Kaava's paste after a typed prefix");
        assert_eq!(unpaste(before), "ack B1\nthe long part\nand more");
        let after = "<pasted_content id=\"9\">\nthe long part\n</pasted_content id=\"9\">\nand also this";
        let p = Prompt::of(after, None, false);
        assert_eq!(p.hash, prompt_hash("the long part\nand also this"));
        assert!(p.matches(prompt_hash("the long part")));
        assert!(!p.matches(prompt_hash("and also this")));
        assert_eq!(unpaste(after), "the long part\nand also this");
    }

    #[test]
    fn plain_and_broken_text_is_as_it_was() {
        for t in ["ack B01", "fix it\nnow", "see <pasted_content here", "<pasted_content id=\"1\">\nnever closed", "<pasted_contentx>a</pasted_contentx>"] {
            let p = Prompt::of(t, Some(3), true);
            assert_eq!(p, Prompt { hash: prompt_hash(t), at: Some(3), queued: true, alt: None }, "{t:?}");
            assert_eq!(unpaste(t), t);
        }
    }
}
