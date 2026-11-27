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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Prompt {
    pub hash: u64,
    pub at: Option<u64>,
    pub queued: bool,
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
    ToolUse { id: String, name: String, target: Option<String>, sidechain: bool, at: Option<u64>, agent: Option<AgentCall>, todos: Option<Todos> },
    /// A tool call's result. `async_agent`: an `Agent` call launched in the background (its result
    /// says `status: "async_launched"` and names the agent). `agent`: the agent its result names,
    /// with its `status`, for a call that ran in the foreground.
    ToolResult { id: String, is_error: bool, interrupted: bool, sidechain: bool, at: Option<u64>, async_agent: Option<String>, agent: Option<(String, Option<String>)> },
    /// A background agent's end, as the lead was told (a `user` record `<task-notification>`):
    /// its `<task-id>`, `<tool-use-id>` and `<status>`.
    TaskNotification { task_id: String, tool_use_id: Option<String>, status: Option<String>, at: Option<u64> },
    /// `system` / `compact_boundary`.
    Compacted { at: Option<u64> },
}

/// An `Agent` call's own words: its `description` (capped) and `subagent_type`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentCall {
    pub description: Option<String>,
    pub subagent_type: Option<String>,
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
}

/// `s`'s first line, capped at [`TARGET_CAP`] characters (the last one `…` when cut).
pub fn cap_line(s: &str) -> String {
    let line = s.trim_start().lines().next().unwrap_or("").trim_end();
    match line.char_indices().nth(TARGET_CAP) {
        Some(_) => {
            let at = line.char_indices().nth(TARGET_CAP - 1).map_or(line.len(), |(i, _)| i);
            format!("{}…", &line[..at])
        }
        None => line.to_owned(),
    }
}
