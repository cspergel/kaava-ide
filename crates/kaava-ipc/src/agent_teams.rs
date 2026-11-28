//! Claude Code's agent teams, when the user runs them (the controller plan, M3.1;
//! [`FEATURE_AGENT_TEAMS`]): each live team's members and its shared task list, read by the
//! supervisor **read-only** from Claude's folder (`teams/<team>/config.json`,
//! `tasks/<team>/*.json`) and sent to the clients that watch. Kaava never turns agent teams on
//! (the Chief of Staff plan, decision 10), never writes those files, and never types to a teammate:
//! a teammate is reached "via the lead" (MC6), by text the user sends to the lead's tab.
//!
//! **The files' format is assumed, to confirm by recording** (the Spy plan's H2: no recorded team
//! run yet; Claude's docs name the folders, not the JSON). The reader takes what it knows and
//! ignores the rest; a file it can't read is named in [`AgentTeam::bad`], never a crash. Task
//! status "can lag" (Claude's own words): the Build Map labels this source so.

use serde::{Deserialize, Serialize};

use crate::SessionId;

/// In [`crate::ServerMsg::Welcome`]'s `features`: the supervisor understands
/// [`crate::ClientMsg::WatchAgentTeams`] and [`crate::ClientMsg::UnwatchAgentTeams`], and sends
/// [`crate::ServerMsg::AgentTeams`].
pub const FEATURE_AGENT_TEAMS: &str = "agent_teams";
/// The most live teams one message carries (the newest configs first).
pub const MAX_AGENT_TEAMS: usize = 8;
/// The most tasks kept per team (the rest counted in [`AgentTeam::dropped`]).
pub const MAX_TEAM_TASKS: usize = 200;
/// The most members kept per team.
pub const MAX_TEAM_MEMBERS: usize = 32;
/// The most bad files named per team.
pub const MAX_TEAM_BAD: usize = 8;
/// The longest name, subject or owner kept, in characters.
pub const MAX_TEAM_TEXT: usize = 120;

/// A team task's status, as Claude wrote it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TeamTaskStatus {
    Pending,
    InProgress,
    Completed,
    /// A word this build doesn't know (shown as "unknown", never guessed).
    #[serde(other)]
    Unknown,
}

/// One task of a team's shared list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamTask {
    pub id: String,
    /// Its subject (absent: the file had none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject: Option<String>,
    pub status: TeamTaskStatus,
    /// The teammate that claimed it, as Claude wrote it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    /// The tasks it waits on.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocked_by: Vec<String>,
}

/// One teammate (the lead itself is not listed).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamMember {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_type: Option<String>,
}

/// A file of the team's that could not be read: its name under Claude's folder
/// (`tasks/<team>/3.json`, never a full path) and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamBadFile {
    pub file: String,
    pub why: String,
}

/// One live team (its `config.json` is there).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentTeam {
    /// The team's folder name.
    pub name: String,
    /// The Kaava tab whose conversation leads it (absent: none of Kaava's linked tabs does).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<SessionId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub members: Vec<TeamMember>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tasks: Vec<TeamTask>,
    /// Task files left out: past [`MAX_TEAM_TASKS`], or with no id.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub dropped: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bad: Vec<TeamBadFile>,
    /// When it was read (ms since the epoch).
    pub read_at: u64,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}
