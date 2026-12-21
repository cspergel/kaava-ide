//! The quota forecaster's messages (`docs/plans/2026-11-27-quota-forecaster.md`, §4;
//! [`FEATURE_USAGE`]): Claude Code's usage on this PC and its limits, from honest sources only.
//! Every number says where it came from: [`UsageSource::ClaudeCode`] for Anthropic's own figures
//! (the opt-in status line's `rate_limits`, passed through unchanged), [`UsageSource::Estimate`]
//! for Kaava's arithmetic over the transcripts ("est."). Times are Unix milliseconds. In a file of
//! its own (as `compose.rs`), so `messages.rs` holds only the variants.
//!
//! **The flow:** [`crate::ClientMsg::WatchUsage`] → a [`crate::ServerMsg::Usage`] at once (the
//! model run at that moment: a client sends it again to have the reset and idle facts as of now,
//! when its popover opens), then one on each change, at most one a second, none while nothing
//! changes. [`crate::ClientMsg::SetUsageSetting`] changes one setting of an allow-list
//! ([`USAGE_SETTINGS`]); [`crate::ClientMsg::StatuslineSnippet`] asks for the line the user may
//! add to their own Claude settings (Kaava shows it, and never writes it).

use serde::{Deserialize, Serialize};

use crate::SessionId;

/// In [`crate::ServerMsg::Welcome`]'s `features`: the supervisor understands
/// [`crate::ClientMsg::WatchUsage`], [`crate::ClientMsg::SetUsageSetting`] and
/// [`crate::ClientMsg::StatuslineSnippet`], and sends [`crate::ServerMsg::Usage`] and
/// [`crate::ServerMsg::StatuslineSnippet`].
pub const FEATURE_USAGE: &str = "usage";

/// The keys [`crate::ClientMsg::SetUsageSetting`] takes: the user's own 5-hour ceiling in dollars
/// at API prices or in tokens (a positive number; "" clears it), and the warning thresholds (whole
/// minutes from 1 to 600; a percentage from 1 to 100).
pub const USAGE_SETTINGS: [&str; 5] = ["ceiling_5h_usd", "ceiling_5h_tokens", "warn_minutes_soon", "warn_minutes_imminent", "warn_pct"];

/// Where a number came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UsageSource {
    /// Claude Code's own figure (the status line's `rate_limits`): "from Claude Code".
    ClaudeCode,
    /// Kaava's arithmetic over this PC's transcripts: "est.".
    Estimate,
}

/// What a level, a ceiling and a pace are counted in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UsageUnit {
    /// Percentage points of the window (Claude Code's).
    Pct,
    /// Dollars at API prices (est.; never a bill).
    CostEq,
    Tokens,
}

/// Why a window has no forecast.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoForecast {
    /// No ceiling to forecast against: "turn on exact limits, or enter yours".
    NoCeiling,
    /// No usage for 10 minutes.
    Idle,
    /// Claude Code's samples stopped coming: the level is as of `as_of`.
    Stale,
    TooFewSamples,
    NotRising,
    /// A dollar ceiling, and a model the price table lacks.
    Unpriced,
    /// No window now.
    NoWindow,
    /// A value this build doesn't know (a newer supervisor's): the message carrying it still
    /// parses, and the value is shown as not known, never guessed (crate docs, "Forward
    /// compatibility"). Never sent by this build.
    #[serde(other)]
    Unknown,
}

/// The warning (QF6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UsageWarn {
    None,
    /// A hit projected before the reset within the "soon" minutes: the attention colour.
    Soon,
    /// Within the "imminent" minutes, or at the warning percentage: one toast per window.
    Imminent,
    /// A limit was hit.
    Hit,
    /// A value this build doesn't know (a newer supervisor's): the message carrying it still
    /// parses, and the value is shown as not known, never guessed (crate docs, "Forward
    /// compatibility"). Never sent by this build.
    #[serde(other)]
    Unknown,
}

/// Which window a limit hit named.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HitWindow {
    FiveHour,
    SevenDay,
    /// Also any value this build doesn't know (a newer supervisor's): the message carrying it
    /// still parses (crate docs, "Forward compatibility").
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CeilingFrom {
    /// The user entered it.
    User,
    /// Learned from a limit hit here, at `learned_at`.
    Learned,
    /// A value this build doesn't know (a newer supervisor's): the message carrying it still
    /// parses, and the value is shown as not known, never guessed (crate docs, "Forward
    /// compatibility"). Never sent by this build.
    #[serde(other)]
    Unknown,
}

/// Who else used Claude Code on this PC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OtherKind {
    /// A Claude session in another terminal.
    OtherTerminal,
    /// An SDK session (a plugin's background work).
    Background,
    /// A Kaava tab that is no longer open (its usage still counts in the window).
    EndedTab,
    /// A value this build doesn't know (a newer supervisor's): the message carrying it still
    /// parses, and the value is shown as not known, never guessed (crate docs, "Forward
    /// compatibility"). Never sent by this build.
    #[serde(other)]
    Unknown,
}

/// A ceiling (est. mode only).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsageCeiling {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_eq: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens: Option<u64>,
    pub from: CeilingFrom,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub learned_at: Option<u64>,
}

/// A projected hit: about `at`, between `from` and `to` (the 15- and 5-minute paces).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageForecast {
    pub at: u64,
    pub from: u64,
    pub to: u64,
    pub before_reset: bool,
}

/// A limit hit that still holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageHit {
    pub at: u64,
    pub window: HitWindow,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resets_at: Option<u64>,
}

/// One window's state (the plan's §2.5).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsageWindow {
    pub source: UsageSource,
    /// Claude Code's `used_percentage`, unchanged (only with `source` `claude_code`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level_pct: Option<f64>,
    /// When the sample `level_pct` comes from was written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub as_of: Option<u64>,
    /// Est.: the window's usage in dollars at API prices (priced models only) and in tokens.
    pub level_cost_eq: f64,
    pub level_tokens: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resets_at: Option<u64>,
    /// When the window began (est.; with `claude_code`, its `resets_at` − 5 h).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_est: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ceiling: Option<UsageCeiling>,
    /// What `pace_5m` and `pace_15m` count, a minute.
    pub unit: UsageUnit,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pace_5m: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pace_15m: Option<f64>,
    /// Est.: tokens a minute over the last 15 minutes.
    pub tokens_per_min_15m: f64,
    pub idle: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forecast: Option<UsageForecast>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_forecast: Option<NoForecast>,
    pub warn: UsageWarn,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hit: Option<UsageHit>,
    /// Models the price table lacks, counted in tokens only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unpriced_models: Vec<String>,
}

/// An open Kaava tab's usage (est., but `context_pct` and `cost_usd_cc`: Claude Code's own, from
/// the status line; `cost_usd_cc` is "Claude Code's estimate at API prices").
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionUsage {
    pub session_id: SessionId,
    pub tokens_window: u64,
    pub cost_eq_window: f64,
    /// Tokens a minute over the last 15 minutes.
    pub pace_15m: f64,
    /// Its part of the last 15 minutes' usage (0 to 1), in `share_unit`.
    pub share_15m: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_pct: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_usd_cc: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit_hit_at: Option<u64>,
}

/// Everything else on this PC: "Other Claude Code activity on this PC".
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct OtherUsage {
    pub tokens_window: u64,
    pub cost_eq_window: f64,
    pub share_15m: f64,
    /// Who, in the last 15 minutes.
    #[serde(default)]
    pub kinds: Vec<OtherKind>,
}

/// Whether exact limits are on: a status-line sample has been read (`last_sample_at`: the latest).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct UsageExact {
    pub on: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_sample_at: Option<u64>,
}

/// The settings now ([`USAGE_SETTINGS`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsageSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ceiling_5h_usd: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ceiling_5h_tokens: Option<u64>,
    pub warn_minutes_soon: u32,
    pub warn_minutes_imminent: u32,
    pub warn_pct: f64,
}

impl Default for UsageSettings {
    fn default() -> Self {
        Self { ceiling_5h_usd: None, ceiling_5h_tokens: None, warn_minutes_soon: 60, warn_minutes_imminent: 20, warn_pct: 90.0 }
    }
}

/// [`crate::ServerMsg::Usage`]'s body: the model as of `at`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsageState {
    /// When the model ran (Unix ms).
    pub at: u64,
    pub five_hour: UsageWindow,
    /// Claude Code's weekly level and reset (exact limits only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seven_day: Option<UsageWindow>,
    /// Open Kaava tabs with usage in the window, by id.
    #[serde(default)]
    pub sessions: Vec<SessionUsage>,
    pub other: OtherUsage,
    /// What the shares are counted in: dollars when every model of the last 15 minutes is priced.
    pub share_unit: UsageUnit,
    pub exact: UsageExact,
    pub settings: UsageSettings,
    /// Codex CLI's own limits, for its plan (never mixed with Claude's windows): absent until a
    /// Codex turn in a Kaava tab has reported them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codex: Option<CodexUsage>,
}

/// Codex CLI's limits as its last `token_count` said (its rollout): Codex's own numbers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CodexUsage {
    /// Codex's plan (`plus`, `pro`, `prolite`, …), as it names it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<String>,
    /// When Codex said it (Unix ms).
    pub as_of: u64,
    /// Its windows, shortest first: each `used_pct` (it can pass 100), its length in minutes
    /// (10080: a week) and its reset (Unix ms).
    pub windows: Vec<CodexWindow>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CodexWindow {
    pub used_pct: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minutes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resets_at: Option<u64>,
}

// A message type must be `Eq` (as every `ServerMsg` is): the numbers here are finite, never NaN
// (the model makes none), so equality is total.
impl Eq for UsageState {}

/// [`crate::ServerMsg::StatuslineSnippet`]'s body: what the Customize → Usage sheet shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatuslineSnippet {
    /// The `"statusLine": {…}` entry to put in the settings, with Copy; absent when Kaava can't
    /// chain the user's own status line safely (`note` says why).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// The user's own `statusLine.command`, read from their settings (read-only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub existing_command: Option<String>,
    /// The status-line command's path, as written in `command`.
    pub installed_path: String,
    /// Their status line runs Kaava's command already.
    #[serde(default)]
    pub already: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}
