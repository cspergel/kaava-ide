//! ACP agents: one adapter for any Agent Client Protocol agent the user has installed (OpenCode,
//! Gemini CLI, Cursor, Goose, Copilot CLI, Qwen Code, Kimi), shown as a Kaava-drawn conversation
//! tab ([`FEATURE_ACP`]; `docs/plans/2026-11-29-acp-adapter.md`, §4). In a file of its own (as
//! `shell.rs`), so `messages.rs` holds only the variants.
//!
//! **An ACP session is no terminal session.** It is never in `sessions` (AA11): it has its own list
//! ([`crate::ClientMsg::AcpSessions`]), its own events ([`AcpEvent`], from a sequence number), and
//! its own acts. A client that does not see [`FEATURE_ACP`] in `welcome` never sends any of them,
//! and the supervisor lists an ACP agent in `agents` only to a client that said it reads them
//! ([`crate::ClientMsg::ClientFeatures`] with [`FEATURE_ACP`]): an old desktop sees nothing new.
//!
//! **Only the user's own click answers a permission request** ([`crate::ClientMsg::AcpAnswer`]):
//! the supervisor never answers one by itself, by a mode, a rule or a timer. The one answer it sends
//! on its own is the spec's `cancelled`, for the requests open when the user stops the turn or
//! closes the tab (or Kaava shuts down). The phone's bridge is refused every ACP message for now
//! (the plan's Task X8 adds its reads and, behind its own setting, its answers).
//!
//! **Kaava gives the agent no file system and no terminal** (AX3): the agent reads, writes and runs
//! with its own tools, in its own process. A command an [`AcpTool`] names is what the agent says it
//! runs, shown in full; Kaava never runs it.
//!
//! Agent text (messages, titles, commands, paths, diffs, option names) is untrusted (AX9): a client
//! renders it as text, never as HTML, fetches nothing it names, and shows hidden characters.

use serde::{Deserialize, Serialize};

/// In [`crate::ServerMsg::Welcome`]'s `features`: the supervisor understands every `acp_*` message.
pub const FEATURE_ACP: &str = "acp";

/// The longest prompt, in bytes (one text block).
pub const MAX_ACP_PROMPT: usize = 256 * 1024;
/// The most prompts held while a turn runs (MC3); one more is refused.
pub const MAX_ACP_HELD: usize = 4;
/// The most events one [`crate::ServerMsg::AcpEvents`] carries; a watcher behind gets the rest in
/// the next.
pub const MAX_ACP_EVENTS: usize = 512;
/// The ACP protocol version Kaava speaks (AX1: v1 only, until v2 leaves Preview).
pub const ACP_PROTOCOL_VERSION: u32 = 1;

/// The agent id of a custom ACP command (an exe the user picked and literal arguments, no shell).
pub const ACP_CUSTOM: &str = "acp:custom";

/// What kind of tab an agent of [`crate::ServerMsg::Agents`] gets. Absent on a row: `terminal`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentKind {
    /// Its real terminal UI, under ConPTY (Claude Code, Codex CLI).
    Terminal,
    /// A Kaava-drawn conversation tab over ACP.
    Acp,
    #[serde(other)]
    Unknown,
}

/// How an ACP agent's program was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AcpFound {
    /// A program on PATH (or the override).
    Path,
    /// npm's `.cmd` shim, seen through to `node <entry.js>`.
    Npm,
    /// Not found.
    None,
    #[serde(other)]
    Unknown,
}

/// An ACP session's state (AX5), from the protocol's own messages, never a screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AcpState {
    /// Started; `initialize` and `session/new` (or `session/load`) not answered yet.
    Starting,
    /// The agent asks the user to sign in (`session/new` answered `auth_required`); see
    /// [`AcpInfo::auth_methods`].
    SignIn,
    /// No prompt outstanding, and no turn ended yet.
    Idle,
    /// A `session/prompt` is outstanding.
    Working,
    /// A `session/request_permission` is outstanding.
    NeedsYou,
    /// The last turn ended `end_turn`.
    Done,
    /// The last turn ended `cancelled` (the user's Stop).
    Stopped,
    /// The last turn ended `refusal`, `max_tokens` or `max_turn_requests`, or in an error, or the
    /// agent failed (an exit not 0, something on stdout that isn't ACP).
    Failed,
    /// The agent's process is gone (closed, exited 0, or from a run before this one).
    Ended,
    #[serde(other)]
    Unknown,
}

/// Why a turn ended, as the agent said (ACP's `StopReason`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AcpStopReason {
    EndTurn,
    MaxTokens,
    MaxTurnRequests,
    Refusal,
    Cancelled,
    /// The prompt was answered with an error.
    Error,
    /// A reason this build doesn't know (the agent's word, never acted on as one it knows).
    #[serde(other)]
    Unknown,
}

/// One of the agent's modes (`session/new`'s `modes.availableModes`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcpMode {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Its id or name says it asks less (`auto`, `yolo`, `bypass`, …), or the user has not picked it
    /// before: [`crate::ClientMsg::AcpSetMode`] needs `confirmed` (the sheet first).
    #[serde(default, skip_serializing_if = "is_false")]
    pub asks_less: bool,
}

/// One of the agent's sign-in methods (`initialize`'s `authMethods`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcpAuthMethod {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// How a conversation of an ended session can be resumed, as its agent last advertised.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AcpResumeHow {
    /// `session/load` (`loadSession`): the conversation is replayed.
    Load,
    /// `session/resume` (`sessionCapabilities.resume`): no replay.
    Resume,
    #[serde(other)]
    Unknown,
}

/// A live ACP session ([`crate::ServerMsg::AcpSessions`], [`crate::ServerMsg::AcpSession`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcpInfo {
    /// Its id, from the same counter as terminal sessions' (so no two are the same), never in
    /// `sessions`.
    pub id: u32,
    /// The agent it runs: `acp:opencode`, or [`ACP_CUSTOM`].
    pub agent: String,
    /// How Kaava names it: from Kaava's own table (or the user's name for a custom command), never
    /// from the agent's `agentInfo`.
    pub label: String,
    /// The folder it works in (absolute).
    pub cwd: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    pub state: AcpState,
    /// The agent's session id, once `session/new` (or `session/load`) answered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conv_id: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modes: Vec<AcpMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_mode: Option<String>,
    /// While [`AcpState::SignIn`]: the agent's sign-in methods.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub auth_methods: Vec<AcpAuthMethod>,
    /// How its conversation can be resumed later (`None`: not offered).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resume: Option<AcpResumeHow>,
    /// The agent lists its conversations (`session/list`): Choose conversation… is offered.
    #[serde(default, skip_serializing_if = "is_false")]
    pub list: bool,
    /// Its row in `state.db` (for [`crate::ClientMsg::AcpResume`] once it has ended).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row: Option<i64>,
    /// When it ended (Unix ms), once it has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<u64>,
    /// Why it failed, in Kaava's words ("OpenCode wrote something that isn't ACP").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// An ACP session of an earlier run, from `state.db` (ids, the folder and the profile only: no
/// message, tool call, command or path of the conversation is kept).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcpEnded {
    pub row: i64,
    pub agent: String,
    pub label: String,
    pub cwd: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conv_id: Option<String>,
    pub started: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<u64>,
    /// How it can be resumed (`None`: not offered).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resume: Option<AcpResumeHow>,
}

/// Who wrote a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AcpRole {
    Agent,
    /// The user's prompt (sent by Kaava, or replayed by `session/load`).
    User,
    /// The agent's thinking (`agent_thought_chunk`).
    Thought,
    #[serde(other)]
    Unknown,
}

/// A tool call's kind (ACP's `ToolKind`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AcpToolKind {
    Read,
    Edit,
    Delete,
    Move,
    Search,
    Execute,
    Think,
    Fetch,
    SwitchMode,
    Other,
    #[serde(other)]
    Unknown,
}

/// A tool call's status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AcpToolStatus {
    Pending,
    InProgress,
    Completed,
    Failed,
    #[serde(other)]
    Unknown,
}

/// A diff a tool call shows (`{ path, oldText, newText }`): the agent's words, not a file Kaava read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcpDiff {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_text: Option<String>,
    pub new_text: String,
}

/// A tool call as it stands now (every `tool_call_update` merged in): the card a client draws, and
/// what a permission request is about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcpTool {
    pub tool_call_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<AcpToolKind>,
    /// The agent's own title for it: shown as the agent's words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<AcpToolStatus>,
    /// The command it runs, in full (from `rawInput`), for an `execute` call.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// Its `rawInput`, as compact JSON (capped), for a call whose command isn't one string.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_input: Option<String>,
    /// The files it names (`locations` and diffs' paths), absolute, as the agent wrote them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    /// Some path is outside the session's folder (shown "outside this project").
    #[serde(default, skip_serializing_if = "is_false")]
    pub outside: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub diffs: Vec<AcpDiff>,
    /// Its text output (`content` text blocks), capped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
}

/// A permission option's kind: a UI hint only (its `name` says the scope).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AcpOptionKind {
    AllowOnce,
    AllowAlways,
    RejectOnce,
    RejectAlways,
    #[serde(other)]
    Unknown,
}

/// One of a permission request's own options: a button labelled with its `name`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcpOption {
    pub option_id: String,
    pub name: String,
    pub kind: AcpOptionKind,
}

/// How a permission request was closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AcpOutcome {
    /// The user's click on one of its options.
    Selected,
    /// The user's Stop, the tab's close, or Kaava's shutdown (the spec's `cancelled`).
    Cancelled,
    /// The agent withdrew it (`$/cancel_request`), or went away.
    Withdrawn,
    #[serde(other)]
    Unknown,
}

/// A plan entry (`plan`'s `entries`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcpPlanEntry {
    pub content: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
}

/// A session's cost as the agent reports it (`usage_update`'s `cost`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcpCost {
    pub amount: serde_json::Number,
    pub currency: String,
}

/// One normalized event of an ACP session ([`crate::ServerMsg::AcpEvents`]): kept in the
/// supervisor's memory only (a ring of 4 MiB per session), never on disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AcpEvent {
    /// A chunk of a message: a client appends it to the last message of the same role (and
    /// `message_id`, when given).
    Message {
        role: AcpRole,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message_id: Option<String>,
        text: String,
    },
    /// A tool call, whole as it stands now: a client replaces its card by `tool_call_id`.
    Tool { tool: AcpTool },
    /// The agent's plan, whole.
    Plan { entries: Vec<AcpPlanEntry> },
    /// A permission request, open until a `permission_closed` names it.
    Permission { request_id: String, tool: AcpTool, options: Vec<AcpOption> },
    PermissionClosed {
        request_id: String,
        outcome: AcpOutcome,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        option_id: Option<String>,
    },
    /// The session's state changed (a turn began or ended).
    Turn {
        state: AcpState,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stop_reason: Option<AcpStopReason>,
    },
    /// The context window (`used` of `size` tokens) and the cost, labelled "from <agent>".
    Usage {
        used: u64,
        size: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cost: Option<AcpCost>,
    },
    /// The agent's current mode.
    Mode { current: String },
    /// The agent's stderr, redacted: only when it failed.
    Stderr { text: String },
    /// The session failed or ended, in Kaava's words.
    Ended {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        exit_code: Option<i32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
    },
    /// An event a newer supervisor sends.
    #[serde(other)]
    Unknown,
}

/// Why an [`crate::ClientMsg::AcpStart`] or [`crate::ClientMsg::AcpResume`] started nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AcpStartRefusal {
    /// No agent of that id in Kaava's table (or a custom command without `command`).
    UnknownAgent,
    /// Its program is not found.
    NotInstalled,
    /// The agent speaks another ACP version ("This agent speaks ACP 2 only").
    Version,
    /// It asks to sign in before it can resume.
    AuthRequired,
    /// The custom command is refused (control characters, a batch file, Claude Code, Codex, …).
    BadCommand,
    /// The folder is not an absolute folder that exists.
    BadFolder,
    /// The conversation can't be resumed (no row, the agent offers neither form, or it said no).
    NotResumable,
    /// The agent failed to start or to answer (see `detail`).
    Failed,
    /// The supervisor is stopping.
    Stopping,
}

/// What a held or sent prompt became ([`crate::ServerMsg::AcpReceipt`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AcpReceiptState {
    /// Held until the turn ends (MC3).
    Held,
    /// Sent to the agent as `session/prompt`.
    Sent,
    Refused,
}

/// Why an act on an ACP session was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AcpActRefusal {
    /// No live session of that id.
    UnknownSession,
    /// The session is not ready (starting, signing in, ended).
    NotReady,
    /// Empty, or longer than [`MAX_ACP_PROMPT`].
    BadPrompt,
    /// [`MAX_ACP_HELD`] prompts are held already.
    TooManyHeld,
    /// The user stopped the turn: a held prompt is dropped.
    Stopped,
    /// Not one of the agent's own modes or sign-in methods.
    Unknown,
    /// A mode that asks less: the client shows its sheet, then sends it `confirmed`.
    Confirm,
    /// The agent does not offer it (`session/list`, a sign-in method it doesn't handle).
    NotOffered,
    /// The agent answered with an error.
    Failed,
}

/// Why an [`crate::ClientMsg::AcpAnswer`] was not sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AcpAnswerRefusal {
    /// The request is no longer open (answered already, withdrawn, cancelled, the agent gone).
    Stale,
    /// Not one of that request's own options.
    UnknownOption,
    /// Not for this connection's role (the phone, until its setting allows it).
    NotAllowed,
}

/// One conversation the agent lists for a folder (`session/list`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcpConversation {
    pub conv_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated: Option<String>,
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// The modes that ask less, by a word in their id or name (AX2.4's small list): a mode with one
/// gets the sheet before [`crate::ClientMsg::AcpSetMode`].
pub const ASKS_LESS_WORDS: &[&str] = &["auto", "yolo", "full", "bypass", "accept", "trust", "dangerous", "skip", "never", "unrestricted", "allow"];

/// Whether a mode's id or name says it asks less (a word of [`ASKS_LESS_WORDS`] in it, any case).
pub fn mode_asks_less(id: &str, name: &str) -> bool {
    let (id, name) = (id.to_ascii_lowercase(), name.to_ascii_lowercase());
    ASKS_LESS_WORDS.iter().any(|w| id.contains(w) || name.contains(w))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_modes_that_ask_less_are_named_by_their_words() {
        for (id, name) in [("auto-approve", "Auto approve"), ("yolo", "YOLO"), ("full", "Full access"), ("bypassPermissions", "Bypass"), ("acceptEdits", "Accept edits")] {
            assert!(mode_asks_less(id, name), "{id}");
        }
        for (id, name) in [("default", "Default"), ("plan", "Plan"), ("ask", "Ask"), ("agent", "Agent")] {
            assert!(!mode_asks_less(id, name), "{id}");
        }
    }
}
