//! The Spy's messages (the Spy plan, Task 4; [`FEATURE_SPY`]): what the agents working under a
//! terminal's session are doing, read by the supervisor from the agent's own files, read-only.
//! Agent-neutral words: "children", "tools". Times are Unix milliseconds. Honest only (DESIGN
//! principle 9): counts of real things, never a percentage; what can't be read is `unknown`.

use serde::{Deserialize, Serialize};

/// In [`crate::ServerMsg::Welcome`]'s `features`: the supervisor understands
/// [`crate::ClientMsg::WatchSpy`] and [`crate::ClientMsg::SpyDetail`], and sends
/// [`crate::ServerMsg::Spy`] and [`crate::ServerMsg::SpyDetail`].
pub const FEATURE_SPY: &str = "spy";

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
}

/// The session's own agent (the lead): its tool call now, and how many it has made.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lead {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<ToolNow>,
    pub tools: u32,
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

/// Everything known of one session's agents.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpyState {
    pub lead: Lead,
    /// In launch order; nested ones after their parent's earlier siblings, as launched.
    pub children: Vec<Child>,
    pub folded: Folded,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<PlanCount>,
}
