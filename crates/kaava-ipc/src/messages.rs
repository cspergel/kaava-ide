use serde::{Deserialize, Serialize};

pub type SessionId = u32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Program {
    Claude,
    Shell,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionInfo {
    pub session_id: SessionId,
    pub title: String,
    pub program: Program,
    pub alive: bool,
    pub exit_code: Option<u32>,
}

/// Client → supervisor, sent as WebSocket text frames.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMsg {
    Hello { token: String },
    Spawn { program: Program, cwd: Option<String>, cols: u16, rows: u16 },
    List,
    Attach { session_id: SessionId },
    Detach { session_id: SessionId },
    Input { session_id: SessionId, data: String },
    Resize { session_id: SessionId, cols: u16, rows: u16 },
    /// Kills a live session; removes an already-exited session from the list.
    Kill { session_id: SessionId },
    Shutdown,
    /// Optional, and only to a supervisor whose `welcome` lists [`FEATURE_FOCUS`]: the session the
    /// client shows. Its output is sent first and it is the last to be overrun when the client
    /// falls behind; a hidden session that keeps flooding after an overrun is resynced once it is
    /// shown or has quietened down. No reply. Sent on every tab switch, and after each `welcome`.
    Focus { session_id: SessionId },
}

/// In [`ServerMsg::Welcome`]'s `features`: the supervisor understands [`ClientMsg::Focus`].
pub const FEATURE_FOCUS: &str = "focus";

/// Supervisor → client text frames. PTY output travels as binary frames (see `frame`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMsg {
    /// `features`: optional messages this supervisor understands (e.g. [`FEATURE_FOCUS`]). Absent
    /// from older supervisors, so a client must not send such a message unless it is listed.
    Welcome {
        supervisor_version: String,
        #[serde(default)]
        features: Vec<String>,
    },
    Spawned { session: SessionInfo },
    Sessions { sessions: Vec<SessionInfo> },
    /// The reply to an attach, or an unsolicited resync. The next output frame for the session is
    /// always the replay of its scrollback (header-only when the scrollback is empty).
    Attached { session: SessionInfo },
    Exited { session_id: SessionId, exit_code: Option<u32> },
    Error { message: String },
}
