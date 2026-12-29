//! The Spy's messages (the Spy plan, Task 4; [`FEATURE_SPY`]): what the agents working under a
//! terminal's session are doing, read by the supervisor from the agent's own files, read-only.
//! Agent-neutral words: "children", "tools". Times are Unix milliseconds. Honest only (DESIGN
//! principle 9): counts of real things, never a percentage; what can't be read is `unknown`.

use serde::{Deserialize, Serialize};

/// In [`crate::ServerMsg::Welcome`]'s `features`: the supervisor understands
/// [`crate::ClientMsg::WatchSpy`] and [`crate::ClientMsg::SpyDetail`], and sends
/// [`crate::ServerMsg::Spy`] and [`crate::ServerMsg::SpyDetail`].
pub const FEATURE_SPY: &str = "spy";

/// In [`crate::ServerMsg::Welcome`]'s `features` (SM1, 2026-11-29): the supervisor understands
/// [`crate::ClientMsg::WatchSpyBatched`], and sends that connection the states its Spy publishes in
/// one pass as one [`crate::ServerMsg::Spies`]. Its paced counts and calls go out in one pass for
/// every session, so a page that follows several busy leads gets one message every 2 s, not one
/// per lead.
pub const FEATURE_SPY_BATCH: &str = "spy_batch";

/// One session's state in a [`crate::ServerMsg::Spies`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpyOf {
    pub session_id: crate::SessionId,
    pub spy: SpyState,
}

/// A tool call: what it is and what it works on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolNow {
    /// The tool's name (`Bash`, `Edit`, `Agent`).
    pub name: String,
    /// A path, or a command's first line, 80 characters at most (the plan's D4; in memory only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// When it was called (Unix ms); 0 when its record has no time.
    pub since: u64,
    /// What the agent waits for (Claude's `waitingFor`: "permission prompt"), only while its pid
    /// file says it waits. It explains a Needs you the terminal already shows; it never raises one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting: Option<String>,
}

/// What kind of agent a child is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChildKind {
    Subagent,
    Teammate,
    /// A value this build doesn't know (a newer supervisor's): the message carrying it still
    /// parses, and the value is shown as not known, never guessed (crate docs, "Forward
    /// compatibility"). Never sent by this build.
    #[serde(other)]
    Unknown,
}

/// A child's state (the plan's D2). Nothing else is inferred.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChildState {
    Working,
    Done,
    Failed,
    /// Its session's process ended while it had not finished.
    Lost,
    /// Its records don't say.
    /// Also any value this build doesn't know (a newer supervisor's): the message carrying it
    /// still parses (crate docs, "Forward compatibility").
    #[serde(other)]
    Unknown,
}

/// One agent working for a terminal's session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Child {
    /// Its id (Claude's `agentId`).
    pub id: String,
    pub kind: ChildKind,
    /// What it was asked to do (a subagent's `description`, 80 characters at most) or its name.
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The reasoning effort it runs at (its meta file's `effort`), when Claude Code records one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// What it was asked for: its prompt's first sentence, 140 characters at most.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal: Option<String>,
    pub state: ChildState,
    /// When it started (Unix ms); 0 when nothing says.
    pub started_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<u64>,
    /// Its tool calls so far.
    pub tools: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_tool: Option<ToolNow>,
    /// 1 for the session's own children, 2 for theirs.
    pub depth: u8,
    /// The child it works for, when nested.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// Its own branch, when it works in a worktree of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// M8: the supervisor holds its result (its last message, from the hooks): a client asks for
    /// it by `agent_report`. The text never rides here.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub has_result: bool,
    /// M8: its tokens so far (input, output and cache writes of its own records), when counted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens: Option<u64>,
    /// M8: how many files its edit tools named, when counted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files_n: Option<u32>,
}

/// The session's own agent (the lead): its tool call now, and how many it has made.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lead {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<ToolNow>,
    pub tools: u32,
    /// Claude's permission mode, as its transcript last recorded it ([`FEATURE_PERMISSION_MODE`];
    /// the controller plan, M2.9): shown, never switched. Absent until the transcript shows one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission_mode: Option<PermissionMode>,
    /// The model it runs on, by the id its own session records give (`claude-opus-5-6`, `gpt-6.3`): that of
    /// its newest turn, so one chosen since shows with the next. Absent until a record says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Its effort in that same turn, as recorded (`high`). Absent when that record gives none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

// ---- The permission mode, shown (the controller plan, M2.9; MC20) ----

/// In [`crate::ServerMsg::Welcome`]'s `features`: a [`Lead`] carries `permission_mode` once its
/// transcript has recorded one. Kaava only reads it: it never types a key to change it.
pub const FEATURE_PERMISSION_MODE: &str = "permission_mode";

/// Claude Code's permission modes, as its transcript names them (`permission-mode` records and each
/// user record's `permissionMode`). A name Kaava doesn't know is `Other`, never guessed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PermissionMode {
    #[serde(rename = "default")]
    Default,
    #[serde(rename = "acceptEdits")]
    AcceptEdits,
    #[serde(rename = "plan")]
    Plan,
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "bypassPermissions")]
    BypassPermissions,
    #[serde(rename = "dontAsk")]
    DontAsk,
    #[serde(rename = "other")]
    Other,
}

impl PermissionMode {
    /// The mode a transcript names: one of Claude's known names, else `Other`.
    pub fn of(name: &str) -> Self {
        match name {
            "default" => Self::Default,
            "acceptEdits" => Self::AcceptEdits,
            "plan" => Self::Plan,
            "auto" => Self::Auto,
            "bypassPermissions" => Self::BypassPermissions,
            "dontAsk" => Self::DontAsk,
            _ => Self::Other,
        }
    }
}

/// Finished children not listed one by one (past the 64 kept in detail).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Folded {
    pub done: u32,
    pub failed: u32,
    pub lost: u32,
}

/// The lead's own task list, when it keeps one Kaava can read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanCount {
    pub done: u32,
    pub total: u32,
}

/// A job the lead runs in the background that is no agent (a shell call with
/// `run_in_background`): from its launch to the notification of its end, or the session's end.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Job {
    /// Its task id (Claude's `backgroundTaskId`).
    pub id: String,
    /// The tool that runs it (`Bash`, `PowerShell`).
    pub tool: String,
    /// Its call's description, else its command's first line (capped).
    pub label: String,
    /// When it was launched (Unix ms; 0 when nothing says).
    pub started_at: u64,
}

/// In [`crate::ServerMsg::Welcome`]'s `features`: a [`SpyState`] carries `sent`, and
/// [`crate::ClientMsg::SentTalk`] is understood.
pub const FEATURE_SENT_RUNS: &str = "sent_runs";

/// A run of another agent that the lead sent out by a tool of its own (Codex, through OpenAI's plugin
/// for Claude Code). It has no terminal: what it did is asked for by [`crate::ClientMsg::SentTalk`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SentRun {
    pub id: String,
    /// The agent that runs it (`codex`).
    pub agent: String,
    /// What it was asked, in one line.
    pub label: String,
    /// It reviews, and changes nothing.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub review: bool,
    pub state: ChildState,
    /// What it is at, in its tool's word ("editing", "verifying", "cancelled").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase: Option<String>,
    /// When it started (Unix ms); 0 when nothing says.
    pub started_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<u64>,
    /// The folder it works in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// Its own conversation, once it is over and only if it was kept: it can be continued.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversation: Option<String>,
}

/// Everything known of one session's agents.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpyState {
    pub lead: Lead,
    /// In launch order; nested ones after their parent's earlier siblings, as launched.
    pub children: Vec<Child>,
    pub folded: Folded,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<PlanCount>,
    /// The lead's background jobs running now, in launch order (absent: none; an older supervisor
    /// sends none).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub jobs: Vec<Job>,
    /// Runs of other agents the lead sent out, oldest first ([`FEATURE_SENT_RUNS`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sent: Vec<SentRun>,
}
