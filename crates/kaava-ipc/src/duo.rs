//! Two agents on one thing, begun from a phone (Kaava Remote): "Build, then critique" (one does the
//! job, the other looks for problems, the first fixes them) and "Let them discuss it". The desktop's
//! window runs both, by its own rules; a phone only asks, and is told what the window says of them.
//!
//! - [`crate::ClientMsg::DuoStart`] from the phone goes to the desktop as
//!   [`crate::ServerMsg::DuoAsked`], which it answers with [`crate::ClientMsg::DuoTaken`]; the phone
//!   hears [`crate::ServerMsg::DuoStarted`]. An `id` begins one, however often it is asked.
//! - What is under way, and how the last one ended, is in [`crate::RemoteWorkspace::duos`].
//! - [`crate::ClientMsg::DuoStop`] names one [`RemoteDuo::run`], so it never ends another.
use serde::{Deserialize, Serialize};

use crate::SessionId;

/// In [`crate::ServerMsg::Welcome`]'s `features`: this module's messages are understood. Whether the
/// desktop's window does is [`crate::RemoteWorkspace::duo`].
pub const FEATURE_PHONE_DUO: &str = "phone_duo";
/// How long an `id` is remembered. The phone asks again with the same one for a little less.
pub const DUO_KEPT: std::time::Duration = std::time::Duration::from_secs(60);
/// The longest reason passed on to a phone, in characters.
pub const MAX_DUO_WHY: usize = 300;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DuoKind {
    /// The text is a job for the tab named; the other agent critiques what it did.
    Critique,
    /// The text is a question the two discuss.
    Discuss,
}

/// One of them, under way or over, as the desktop words it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteDuo {
    /// The desktop's number for this one, never used again.
    pub run: u64,
    /// The two tabs; the second is missing while its agent is being started.
    pub tabs: Vec<SessionId>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub on: bool,
    /// "Claude builds, then Codex looks for problems"; "2 problems found, 2 fixed".
    pub words: String,
    /// What else there is to say of the end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub more: Option<String>,
    /// When it ended (Unix ms).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<u64>,
}
