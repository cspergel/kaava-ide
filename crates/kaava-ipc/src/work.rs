//! What two agents in one folder need to know of each other's work (docs/PLAN-together.md in
//! kaava-native): what changed in the project since one of them last looked, and how the last test run
//! they started went. Read by the supervisor when the desktop asks ([`crate::ClientMsg::Work`]); no model
//! writes it, and none of it is guessed.
use serde::{Deserialize, Serialize};

/// In [`crate::ServerMsg::Welcome`]'s `features`: [`crate::ClientMsg::Work`] is understood, and
/// [`crate::ClientMsg::Talk`] and [`crate::ClientMsg::TalkStep`] are answered to the desktop with Kaava
/// Remote off too (to a phone only while it is on).
pub const FEATURE_TALK_DESK: &str = "talk_desk";

/// What changed in a session's project, secrets masked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Work {
    /// Counted from the `since` the answer names to the files as they are now. Its `tree` is the `since`
    /// of a later question. Paths are relative to the project's root.
    pub changes: crate::TaskChanges,
    /// The files as they were at the last commit are what `changes` is counted from: none was named, or
    /// the one named is no longer there.
    #[serde(default, skip_serializing_if = "is_false")]
    pub from_commit: bool,
}

fn is_false(b: &bool) -> bool {
    !*b
}
