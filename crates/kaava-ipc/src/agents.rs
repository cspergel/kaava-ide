//! Agent CLIs beside Claude Code (`docs/plans/2026-11-27-agent-adapters-and-profiles.md`, §4 and
//! Part C; [`FEATURE_AGENTS`]). In a file of its own (as `profiles.rs`), so `messages.rs` holds only
//! the variants.
//!
//! **A non-Claude agent's tab is a shell to an old client (AP14).** Its [`crate::SessionInfo`]
//! keeps `program: "shell"`, and names its agent in the optional `agent` field (`"codex"`). A
//! protocol-v1 client, or one that knows no agents, sees a shell: the neutral states, never a
//! composer recipient. No enum value it parses is new.

use serde::{Deserialize, Serialize};

/// In [`crate::ServerMsg::Welcome`]'s `features`: the supervisor understands
/// [`crate::ClientMsg::Agents`] and [`crate::ClientMsg::SpawnAgent`], and names a non-Claude
/// agent's tab in [`crate::SessionInfo::agent`].
pub const FEATURE_AGENTS: &str = "agents";

/// The feature: [`crate::ClientMsg::SpawnReview`] is understood (a helper: another model asked to
/// review a tab's answer; read-only).
pub const FEATURE_REVIEW_HELPER: &str = "review_helper";

/// The longest question a [`crate::ClientMsg::SpawnReview`] carries, in UTF-16 units: it is one
/// argument of the agent's command line, which Windows holds to 32,767 with every quote escaped.
pub const MAX_REVIEW_ASK: usize = 14_000;

/// Whether `text` can be the first message of a review: something is said, it is not read as a flag,
/// it holds no NUL, and it fits.
pub fn review_ask_ok(text: &str) -> bool {
    !text.trim().is_empty() && !text.trim_start().starts_with('-') && !text.contains('\0') && text.encode_utf16().count() <= MAX_REVIEW_ASK
}

/// The feature: a [`crate::ClientMsg::SpawnAgent`] may carry `text` and `model`.
pub const FEATURE_SPAWN_FIRST: &str = "spawn_first";

/// Whether `model` can be a new tab's model on an agent's command line: a name, never read as a flag.
pub fn spawn_model_ok(model: &str) -> bool {
    (1..=64).contains(&model.len()) && !model.starts_with('-') && model.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

/// One agent CLI the supervisor has an adapter for ([`crate::ServerMsg::Agents`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentInfo {
    /// Its stable name: `claude`, `codex`, `grok` (a [`crate::ClientMsg::SpawnAgent`]'s `agent`).
    pub id: String,
    /// How the chrome names it: "Codex CLI".
    pub label: String,
    pub caps: AgentCaps,
    /// Whether its program is found for a new tab now (a file check: no process is started).
    pub installed: bool,
    /// What kind of tab it gets ([`crate::acp::AgentKind`]; [`crate::FEATURE_ACP`]): absent for a
    /// terminal agent, so a row is as it was. An ACP agent's row is sent only to a client that said
    /// it reads them (`client_features` with `acp`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<crate::acp::AgentKind>,
    /// For an ACP agent: how its program was found.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub found: Option<crate::acp::AcpFound>,
}

/// What an agent's tabs can do in Kaava (the supervisor's `agents::Caps`, AP4): every surface asks
/// these, never the program.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentCaps {
    /// A tab is linked to its conversation.
    pub link: bool,
    /// Its transcript is read (the Spy, the brief, the review).
    pub transcript: bool,
    /// Its transcript names children (subagents).
    pub children: bool,
    /// The composer may type into it.
    pub composer: bool,
    /// "New isolated session" is offered.
    pub isolate: bool,
    /// A chosen conversation is resumed by its id.
    pub resume: bool,
    /// A conversation is forked by its id.
    pub fork: bool,
    /// It can be held to reading: a [`crate::ClientMsg::SpawnReview`] may name it. Absent when it can't, and
    /// from a supervisor that does not say.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub review: bool,
    /// It takes a first message: a [`crate::ClientMsg::SpawnTask`] may name it. Absent as `review` is.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub task: bool,
}
