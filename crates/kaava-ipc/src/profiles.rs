//! Launch profiles and the key store (`docs/plans/2026-11-27-agent-adapters-and-profiles.md`, Part
//! B; [`FEATURE_PROFILES`]). A profile is a named set of environment variables for a tab's start,
//! like a Windows Terminal profile: it sets and removes variables and nothing else (AP5). No
//! arguments, no working folder, and Kaava writes no agent's config. In a file of its own (as
//! `binders.rs`), so `messages.rs` holds only the variants.
//!
//! **The default is "Your environment"** ([`YOUR_ENVIRONMENT`]): nothing is added, and a tab
//! started with it is exactly today's (E14).
//!
//! **Keys are write-only** (AP10): a client sends a value once ([`crate::ClientMsg::SecretSet`])
//! and is told only [`SecretInfo`] (its id, name and times). No message carries a value back,
//! and a profile names a key by its id ([`ProfileVar::secret_id`]), never by its value.

use serde::{Deserialize, Serialize};

/// In [`crate::ServerMsg::Welcome`]'s `features`: the supervisor understands
/// [`crate::ClientMsg::Profiles`], [`crate::ClientMsg::ProfileSave`],
/// [`crate::ClientMsg::ProfileDelete`], [`crate::ClientMsg::ProjectProfile`],
/// [`crate::ClientMsg::SecretSet`], [`crate::ClientMsg::SecretDelete`] and
/// [`crate::ClientMsg::Secrets`], and `profile` in [`crate::ClientMsg::Spawn`],
/// [`crate::ClientMsg::SpawnIsolated`] and [`crate::ClientMsg::ResumeAgent`]. Listed only while
/// its state database is open.
pub const FEATURE_PROFILES: &str = "profiles";

/// The profile id that means "Your environment": the user's own environment, nothing added. Sent
/// as a spawn's `profile` to start a tab without its project's default profile.
pub const YOUR_ENVIRONMENT: &str = "default";

/// The most profiles kept.
pub const MAX_PROFILES: usize = 64;
/// The most variables one profile sets and removes, together.
pub const MAX_PROFILE_VARS: usize = 64;
/// The most keys kept.
pub const MAX_SECRETS: usize = 64;
/// The longest key value, in bytes.
pub const MAX_SECRET_BYTES: usize = 4096;
/// The longest name (of a profile, a key or a variable), in bytes.
pub const MAX_NAME_BYTES: usize = 128;
/// The longest plain value, in bytes (Windows' own limit for one variable is 32 767 characters).
pub const MAX_VALUE_BYTES: usize = 8192;

/// One launch profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    /// A UUID v4, stable; empty in a [`crate::ClientMsg::ProfileSave`] of a new one.
    pub id: String,
    pub name: String,
    /// The agent it is for: `claude`, `codex`, `grok`, `qwen`, `opencode`, or `shell` (any tab). Only
    /// the precedence warnings and the templates read it: any tab may use any profile.
    pub agent: String,
    /// Variables set (replacing the user's own of that name, compared without case).
    #[serde(default)]
    pub set: Vec<ProfileVar>,
    /// Variables removed from the user's environment.
    #[serde(default)]
    pub unset: Vec<String>,
    /// How many live tabs started with it (in [`crate::ServerMsg::Profiles`] only).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub used_by: u32,
    /// The variables it sets that the user's own Claude settings also set in their `env` block,
    /// where they win over the tab's environment (AC §3.1; read for their names only, never
    /// written). In [`crate::ServerMsg::Profiles`] only, for a `claude` profile.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub overridden: Vec<String>,
    /// ([`crate::FEATURE_SHELL_COMMAND`]) A shell profile's command, starting folder, icon and
    /// colour: only for `agent: "shell"`. Kept for the client to send in the `spawn` the user
    /// clicks; a profile's id alone never starts its command (the phone's start included).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// Boxed: it would make `ClientMsg` (which carries a profile in `profile_save`) larger.
    pub shell: Option<Box<crate::ShellSpec>>,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// One variable a profile sets: a plain value, or a key from the key store, by id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileVar {
    pub name: String,
    /// The value, for anything that is not a secret (a base URL, a region, a model name). Kept
    /// plain, as settings are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    /// A key from the key store ([`SecretInfo::id`]): its value is unsealed only at a spawn, into
    /// that spawn's environment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret_id: Option<i64>,
}

impl ProfileVar {
    pub fn plain(name: &str, value: &str) -> Self {
        Self { name: name.into(), value: Some(value.into()), secret_id: None }
    }

    pub fn secret(name: &str, id: i64) -> Self {
        Self { name: name.into(), value: None, secret_id: Some(id) }
    }
}

/// A project's default profile, in [`crate::ServerMsg::Profiles`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectProfile {
    /// The project's folder, as its tabs' `cwd`.
    pub project: String,
    pub profile_id: String,
}

/// What a client is told of a key: never its value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretInfo {
    pub id: i64,
    pub name: String,
    /// When it was set (Unix ms).
    pub set_at: u64,
    /// When a tab last started with it (Unix ms).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used_at: Option<u64>,
}

/// A profile as a tab started with it ([`crate::SessionInfo::profile`]): sent only when it is not
/// "Your environment".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TabProfile {
    pub id: String,
    pub name: String,
}

/// A profile template (AP8): the documented variable names, a link to the doc, and for an agent
/// that keeps its provider in config, that config's exact text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileTemplate {
    pub id: String,
    pub name: String,
    pub agent: String,
    pub doc: String,
    pub set: Vec<TemplateVar>,
    #[serde(default)]
    pub unset: Vec<String>,
    pub notes: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config: Option<TemplateConfig>,
    /// The adapter it waits for (`Codex CLI`): absent, a tab can start with it today.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waits: Option<String>,
}

/// One variable of a template.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TemplateVar {
    pub name: String,
    /// The documented value (absent for a key or a folder).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    /// An example for the user to change (a region, a model).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub edit: bool,
    /// The user's key, from the key store.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub secret: bool,
    /// The profile's own folder, which Kaava makes on the user's click (the user's Q15).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub folder: bool,
}

/// The config file a template's folder holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TemplateConfig {
    pub file: String,
    pub text: String,
}

/// A key's value in [`crate::ClientMsg::SecretSet`]: on the wire as a plain string, never printed
/// (`Debug` shows nothing of it), and zeroed when dropped.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SecretText(String);

impl SecretText {
    pub fn new(value: String) -> Self {
        SecretText(value)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for SecretText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SecretText(..)")
    }
}

impl Drop for SecretText {
    fn drop(&mut self) {
        // SAFETY: zeroes are valid UTF-8, and the string is cleared right after.
        for b in unsafe { self.0.as_mut_vec() }.iter_mut() {
            // SAFETY: a plain write through a valid reference; volatile so it is not optimized out.
            unsafe { std::ptr::write_volatile(b, 0) };
        }
        self.0.clear();
    }
}

/// Why a profile was not saved, or a tab not started with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProfileRefusal {
    /// A name that is not a Windows variable name, a name twice, or a name both set and removed.
    BadName,
    /// `PATH`, `PATHEXT`, `SystemRoot`, `ComSpec`, `USERPROFILE`, `TEMP` or `TMP` (a mistake there
    /// breaks every program the tab starts), or one the terminal sets itself.
    Reserved,
    /// A value too long or with a NUL; a variable with both a value and a key, or neither.
    BadValue,
    /// A key it names is not in the key store.
    MissingKey,
    /// `ANTHROPIC_BASE_URL` to a host that is not Anthropic's, with no `ANTHROPIC_AUTH_TOKEN`:
    /// Claude would send the user's Claude sign-in to that host (AC §3.1).
    SignInToHost,
    /// Too many profiles, variables or keys, or a name too long.
    TooMany,
    /// No such profile.
    Unknown,
}
