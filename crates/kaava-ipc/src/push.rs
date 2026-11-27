//! Push channels and the trigger feed (`docs/plans/2026-11-27-phone-companion.md`, Part 1; the
//! review cards plan, Part B §B2–B6). In a file of its own (as `profiles.rs`), so `messages.rs`
//! holds only the variants.
//!
//! - **The trigger feed** ([`FEATURE_TRIGGERS`]): a client that sends
//!   [`crate::ClientMsg::WatchTriggers`] is told each [`crate::ServerMsg::Trigger`]: a tab Done,
//!   Needs you for 60 s, or Failed (a non-zero exit Kaava didn't cause). It is what ntfy and the
//!   webhook send from, and what the phone companion will.
//! - **Push channels** ([`FEATURE_PUSH`]): ntfy and a webhook, each **off by default**, each with its
//!   own switch, content level ([`PushLevel::Minimal`] by default), and last status. Secrets (an
//!   ntfy access token, the webhook's URL and its secret header) live in the key store and are
//!   **write-only**: sent once ([`crate::ClientMsg::PushKey`]), never sent back. What a client is
//!   told of a webhook is its host.

use serde::{Deserialize, Serialize};

use crate::SessionId;

/// In [`crate::ServerMsg::Welcome`]'s `features`: the supervisor understands
/// [`crate::ClientMsg::WatchTriggers`] and sends [`crate::ServerMsg::Trigger`].
pub const FEATURE_TRIGGERS: &str = "triggers";
/// In [`crate::ServerMsg::Welcome`]'s `features`: the supervisor understands
/// [`crate::ClientMsg::PushChannels`], [`crate::ClientMsg::PushSave`], [`crate::ClientMsg::PushKey`]
/// and [`crate::ClientMsg::PushTest`]. Listed only while its state database is open.
pub const FEATURE_PUSH: &str = "push";

/// The longest server or webhook URL, in bytes.
pub const MAX_PUSH_URL: usize = 2048;

/// What happened to a tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TriggerKind {
    /// Its settled state went from Working to Idle: a turn ended.
    Done,
    /// It has been settled Needs you for 60 s, unanswered.
    NeedsYou,
    /// Its process exited with a non-zero code that Kaava didn't cause (a kill or a stop).
    Failed,
    /// A value this build doesn't know (a newer supervisor's): the message carrying it still
    /// parses, and the value is shown as not known, never guessed (crate docs, "Forward
    /// compatibility"). Never sent by this build.
    #[serde(other)]
    Unknown,
}

/// A push channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PushKind {
    Ntfy,
    Webhook,
}

/// How much a message says (B2.3). Never at any level: prompts, replies, screen text, diffs,
/// commands, paths, or Claude's title.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PushLevel {
    /// The project, the tab's chip and the state: "App · S02 Done".
    #[default]
    Minimal,
    /// Adds counts: "5 files · Tests 877 passed".
    Summary,
    /// Adds the edited files' names (never their folders).
    Detailed,
}

/// Where a channel stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PushState {
    /// The last message was accepted.
    Sent,
    /// The last message failed after its tries: the channel is paused until it is saved, switched
    /// on again or a test goes through.
    Failed,
    /// A value this build doesn't know (a newer supervisor's): the message carrying it still
    /// parses, and the value is shown as not known, never guessed (crate docs, "Forward
    /// compatibility"). Never sent by this build.
    #[serde(other)]
    Unknown,
}

/// A channel's last status.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PushLast {
    pub state: PushState,
    /// When (Unix ms).
    pub at: u64,
    /// Why it failed, in a few words ("HTTP 401", "could not connect"); never a URL or a key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// One channel as a client sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PushChannel {
    pub kind: PushKind,
    pub on: bool,
    pub level: PushLevel,
    /// ntfy: its server's URL (`https://ntfy.sh`, or self-hosted). Webhook: its URL's host only
    /// (the URL is in the key store: Slack's and Discord's carry their secret in the path).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub url: String,
    /// ntfy: the topic, made at random by the supervisor; subscribe to it on the phone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topic: Option<String>,
    /// Webhook: the secret header's name (its value is a key).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub header: Option<String>,
    /// ntfy: an access token is set. Webhook: a secret header value is set.
    #[serde(default, skip_serializing_if = "is_false")]
    pub key_set: bool,
    /// Webhook: its URL is set.
    #[serde(default, skip_serializing_if = "is_false")]
    pub url_set: bool,
    /// Paused after a failure (see [`PushState::Failed`]).
    #[serde(default, skip_serializing_if = "is_false")]
    pub paused: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<PushLast>,
    /// Quiet hours (B2.4), local time, as minutes from midnight `[from, to)`: nothing is sent then
    /// (a test still is). `from > to` spans midnight.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quiet: Option<[u16; 2]>,
    /// Exactly the body a Done in "App", tab 2, would send at this level (B2.2; gate N2).
    pub preview: String,
}

/// What a client changes of a channel ([`crate::ClientMsg::PushSave`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PushEdit {
    pub kind: PushKind,
    pub on: bool,
    pub level: PushLevel,
    /// ntfy: the server's URL (absent keeps it). Ignored for a webhook (its URL is a key).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// Webhook: the secret header's name (absent keeps it, `""` clears it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub header: Option<String>,
    /// ntfy: make a new random topic (the phone must subscribe again).
    #[serde(default, skip_serializing_if = "is_false")]
    pub new_topic: bool,
    /// Quiet hours, as [`PushChannel::quiet`] (absent keeps them; `[n, n]` clears them).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quiet: Option<[u16; 2]>,
}

/// Which key of a channel [`crate::ClientMsg::PushKey`] sets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PushKeySlot {
    /// ntfy's access token, or the webhook's secret header value.
    Token,
    /// The webhook's URL.
    Url,
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// A tab's trigger, as [`crate::ServerMsg::Trigger`] carries it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trigger {
    pub session_id: SessionId,
    pub kind: TriggerKind,
    /// Unix ms.
    pub at: u64,
}
