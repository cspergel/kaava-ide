//! Missions (kaava-native `docs/PLAN-next-stretch.md`, Step 2; [`FEATURE_MISSIONS`]): a lead's
//! turns grouped by goal, formed by the supervisor from the hook feed.
//!
//! - A client that sees [`FEATURE_MISSIONS`] in `welcome` may send
//!   [`crate::ClientMsg::WatchMissions`]: it is sent every mission at once
//!   ([`crate::ServerMsg::Mission`] each), then each change, and [`crate::ServerMsg::MissionGone`]
//!   for one merged away or dropped.
//! - **Titles only.** A prompt's text never leaves the supervisor; a title is 60 characters at
//!   most. Clients keep titles on this PC (not the phone, not notifications).
//! - The setting [`TITLES_SETTING`] (`on`, the default, or `off`) says whether the supervisor asks
//!   the model for titles (Claude Code in print mode, `haiku`, under the user's own login).
use serde::{Deserialize, Serialize};

/// In `welcome`'s `features`: the supervisor understands the missions' messages.
pub const FEATURE_MISSIONS: &str = "missions";
/// The supervisor's setting: name missions with the model (`on`/`off`).
pub const TITLES_SETTING: &str = "mission_titles";

/// Where a mission's title came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TitleFrom {
    /// The first line of the turn's prompt.
    Prompt,
    Branch,
    Plan,
    Model,
    User,
    #[default]
    #[serde(other)]
    Unknown,
}

/// One mission.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MissionInfo {
    pub id: u32,
    pub title: String,
    #[serde(default)]
    pub title_from: TitleFrom,
    /// The tabs (lead sessions) whose turns are in it.
    #[serde(default)]
    pub leads: Vec<crate::SessionId>,
    /// Unix ms.
    #[serde(default)]
    pub started_at: u64,
    #[serde(default)]
    pub last_at: u64,
    #[serde(default)]
    pub turns: u32,
    #[serde(default)]
    pub agents: u32,
    /// The model was asked for a title and has not answered.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub naming: bool,
}
