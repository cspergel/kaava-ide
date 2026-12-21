//! Kaava's own conversation picker (the resume-ux lane; [`FEATURE_CONVERSATIONS`]): a project
//! folder's Claude conversations, listed read-only from Claude Code's transcripts, and a Resume of
//! the one picked. In a file of its own (as `bridge.rs`), so `messages.rs` holds only the variants.
//!
//! - [`crate::ClientMsg::Conversations`] `{ cwd }` → [`crate::ServerMsg::Conversations`]
//!   `{ cwd, conversations }`: newest first, at most [`MAX_CONVERSATIONS`]. The supervisor reads only
//!   each transcript's two ends (its first prompt, its branch, its last time), never a whole file.
//! - A pick on an ended tab: [`crate::ClientMsg::ResumeAgent`] with `conversation`, through Phase
//!   1's Resume (its checks, then exactly `claude --resume <id>`), answered as any Resume.
//! - A pick in a project with no tab: [`crate::ClientMsg::ResumeIn`], the same checks and argv in
//!   that folder, answered `spawned` (the new tab, linked from the start), or `resume_refused` with
//!   `session_id` 0 (no tab) and the `conversation`.
//!
//! The prompts are shown in the picker only: the supervisor sends them in this reply and stores,
//! seals and logs none of them. Every message here is refused for the bridge's role.

use serde::{Deserialize, Serialize};

/// In [`crate::ServerMsg::Welcome`]'s `features`: the supervisor understands
/// [`crate::ClientMsg::Conversations`], [`crate::ClientMsg::ResumeIn`] and `resume_agent`'s
/// `conversation`.
pub const FEATURE_CONVERSATIONS: &str = "conversations";
/// In [`crate::ServerMsg::Welcome`]'s `features` (2026-12-20): [`crate::ClientMsg::ResumeIn`]'s
/// `agent` is read (Codex's conversation resumed by Codex). An older supervisor ignores the field
/// and would ask Claude Code, so a client names another agent only when this is listed.
pub const FEATURE_RESUME_IN_AGENT: &str = "resume_in_agent";
/// The most conversations one reply lists.
pub const MAX_CONVERSATIONS: usize = 200;

/// One conversation of a project folder, as the picker shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Conversation {
    /// Its id (a UUID): what `claude --resume` is given.
    pub id: String,
    /// Its first prompt, on one line (160 characters at most, "…" when cut).
    pub prompt: String,
    /// When it was last active: its last record's time, Unix ms.
    pub last_at: u64,
    /// The git branch its records name, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// Its transcript's size, in bytes.
    pub bytes: u64,
}
