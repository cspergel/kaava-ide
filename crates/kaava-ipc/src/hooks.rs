//! The hook feed (M8 "Signal", kaava-native `docs/M8-signal.md`): what Claude Code's hooks told
//! the supervisor about a tab, sent to the clients that ask ([`crate::ClientMsg::WatchHooks`]).
//!
//! - A client is sent a tab's whole [`HookState`], not each event (D7): the newest replaces the
//!   older (by `seq`), so states can be paced (4 a second per tab) and a late client is told the
//!   state at once.
//! - **Names, ids and labels only** (D4, D9). A command's whole text and an agent's result stay in
//!   the supervisor's memory; a client gets them only by asking ([`crate::ClientMsg::AskDetail`],
//!   [`crate::ClientMsg::AgentReport`]), and only the connection that asked is answered.
//! - Every field but `seq` and `turn` is optional on the wire; [`Turn`], [`AskKind`] and
//!   [`ReportGone`] read a value this build does not know as `Unknown` (the crate's forward
//!   compatibility rule).
use serde::{Deserialize, Serialize};

/// In [`crate::ServerMsg::Welcome`]'s `features`: the supervisor understands the hook feed's
/// messages (on or off).
pub use crate::messages::FEATURE_HOOKS;

/// The supervisor's setting that starts the intake (`set_setting`, `on` or `off`).
pub const HOOKS_SETTING: &str = "agent_hooks";

/// Where a tab's Claude is in its turn, as its hooks said.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Turn {
    Idle,
    Working,
    NeedsYou,
    Done,
    Ended,
    #[default]
    #[serde(other)]
    Unknown,
}

/// What an open request asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AskKind {
    /// A tool asks to run (`PermissionRequest`, or a nameless `permission_prompt`).
    Permission,
    /// An agent waits for the user's answer (`agent_needs_input`).
    Question,
    #[default]
    #[serde(other)]
    Unknown,
}

/// An open request in a tab.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Ask {
    /// This run's id for it (M10 answers by it).
    pub id: u64,
    #[serde(default)]
    pub kind: AskKind,
    /// The agent asking; none: the lead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_type: Option<String>,
    /// The tool's name (40 characters at most); empty for a nameless request.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tool: String,
    /// The label ([`crate::label`]): a command's name, a file's name or a host (80 at most).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Further commands on the line that the label does not name.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub more: u32,
    /// When the intake took it (Unix ms).
    #[serde(default)]
    pub at: u64,
    /// The supervisor holds the whole input (a client may ask for it by [`crate::ClientMsg::AskDetail`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub detail: bool,
}

/// A tab's hook state.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct HookState {
    /// The newest event in it: it only rises within a run.
    pub seq: u64,
    /// Claude Code's own session id (the conversation), when its hooks named one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversation: Option<String>,
    pub turn: Turn,
    /// When the turn last changed (Unix ms).
    #[serde(default)]
    pub turn_at: u64,
    /// The open requests, oldest first: 8 at most.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub asks: Vec<Ask>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub asks_more: u32,
    /// Events the rate cap dropped for this tab, this run.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub dropped: u32,
}

/// Why an agent's result is not there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReportGone {
    /// No result was held for it (the plugin was not reporting, or it has not finished).
    NotKept,
    /// Dropped to save memory (the caps).
    Dropped,
    /// Its tab's session ended.
    Ended,
    #[serde(other)]
    Unknown,
}

/// The answer to [`crate::ClientMsg::AgentReport`].
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentReport {
    pub session_id: crate::SessionId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// The agent's last message, 16 KB at most, cut at a character.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
    /// The whole result's size in bytes.
    #[serde(default)]
    pub result_bytes: u32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub result_cut: bool,
    /// The files its edit tools named (32 at most), shown relative to the tab's folder.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub files_more: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gone: Option<ReportGone>,
}

/// The plugin that reported (its forwarder's headers).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginSeen {
    pub version: String,
    pub protocol: u8,
    /// Its last event (Unix ms).
    pub at: u64,
}

/// The answer to [`crate::ClientMsg::HooksStatus`], and again on each change of `on`, `listening`
/// or `plugin` (never for a counter alone).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct HooksStatus {
    pub on: bool,
    pub listening: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugin: Option<PluginSeen>,
    /// The plugin version this supervisor ships.
    #[serde(default)]
    pub shipped: String,
    #[serde(default)]
    pub events: u64,
    #[serde(default)]
    pub refused: u64,
    #[serde(default)]
    pub dropped: u64,
    /// Events from a program outside the tab's own processes (D8).
    #[serde(default)]
    pub foreign: u64,
    /// Open tabs started before the intake was on (their environment has no variables).
    #[serde(default)]
    pub tabs_without: u32,
}

/// The answer to [`crate::ClientMsg::HooksTest`].
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct HooksTest {
    pub ran: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit: Option<i32>,
    #[serde(default)]
    pub ms: u32,
    pub arrived: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}
