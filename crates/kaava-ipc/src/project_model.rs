//! A project's model and effort for its new Claude tabs (the adapters plan, "Decided 2026-11-27
//! (the user): per-project model and effort"; [`FEATURE_PROJECT_MODEL`]). In a file of its own, as
//! `profiles.rs`, so `messages.rs` holds only the variants.
//!
//! **Environment first.** A project's model and effort are merged into each new Claude tab's
//! environment, over its launch profile's, as Claude Code documents them: `ANTHROPIC_MODEL` and
//! `CLAUDE_CODE_EFFORT_LEVEL` (code.claude.com/docs/en/env-vars). Never an argument, never a typed
//! `/model` or `/effort`. A running tab keeps the environment it started with.
//!
//! **One narrow exception to "Kaava never edits Claude's config":** Claude Code's documented
//! `CLAUDE_CODE_EFFORT_LEVEL` *pins* a tab's effort (it "takes precedence over `--effort`,
//! `/effort`"), so an effort the user can still change in the tab is a settings key only:
//! `effortLevel`. Kaava may write that one key into the **project's**
//! `.claude/settings.local.json`, and only after the user approves the exact change, shown as a
//! diff ([`ClientMsg::ClaudeSettingPreview`](crate::ClientMsg::ClaudeSettingPreview), then
//! [`ClientMsg::ClaudeSettingWrite`](crate::ClientMsg::ClaudeSettingWrite) with the preview's
//! token). Never `~/.claude/settings.json`, never a committed `.claude/settings.json`.

use serde::{Deserialize, Serialize};

/// In [`crate::ServerMsg::Welcome`]'s `features`: the supervisor understands
/// [`crate::ClientMsg::ProjectModels`], [`crate::ClientMsg::ProjectModelSet`],
/// [`crate::ClientMsg::ClaudeSettingPreview`] and [`crate::ClientMsg::ClaudeSettingWrite`]. Listed
/// only while its state database is open.
pub const FEATURE_PROJECT_MODEL: &str = "project_model";

/// The longest model name a project names (as a playbook step's).
pub const MAX_MODEL: usize = 64;

/// A project's model and effort for its new Claude tabs, by folder (as a tab's `cwd`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectModel {
    pub project: String,
    /// An alias (`opus`) or a model's name, as `ANTHROPIC_MODEL`; absent: Claude's own choice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// `low`, `medium`, `high`, `xhigh` or `max`, as `CLAUDE_CODE_EFFORT_LEVEL`; absent: none set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// In [`crate::ServerMsg::ProjectModels`] only: of `ANTHROPIC_MODEL` and
    /// `CLAUDE_CODE_EFFORT_LEVEL`, those the project's default launch profile also sets (the
    /// project's setting replaces them).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub profile_sets: Vec<String>,
    /// In `project_models` only: those the user's own Claude settings set in their `env` block,
    /// which wins over a tab's environment (read for names only, never written).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub settings_win: Vec<String>,
    /// In `project_models` only: `effortLevel` in the project's `.claude/settings.local.json` as it
    /// reads now (read only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_effort: Option<String>,
}

impl ProjectModel {
    pub fn new(project: &str, model: Option<&str>, effort: Option<&str>) -> Self {
        ProjectModel { project: project.into(), model: model.map(str::to_owned), effort: effort.map(str::to_owned), profile_sets: Vec::new(), settings_win: Vec::new(), local_effort: None }
    }
}

/// A model the picker offers: Claude Code's documented aliases and model names
/// (code.claude.com/docs/en/model-config).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelChoice {
    /// The value, as `ANTHROPIC_MODEL` takes it.
    pub id: String,
    /// What the docs say it is.
    pub label: String,
}

/// The one Claude settings key Kaava may write, and only with approval: no other key exists here,
/// so no other can be asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClaudeSettingKey {
    /// `effortLevel`: the default effort, which `/effort` can still change in the tab.
    #[serde(rename = "effortLevel")]
    EffortLevel,
}

impl ClaudeSettingKey {
    /// The key as it is in the file.
    pub fn json_key(self) -> &'static str {
        match self {
            ClaudeSettingKey::EffortLevel => "effortLevel",
        }
    }
}

/// Whether git keeps the file out of commits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GitIgnore {
    /// Ignored (by `.gitignore`, `info/exclude` or the user's global excludes).
    Ignored,
    /// Not ignored and not tracked: it could be committed. The dialog says so; Kaava does not
    /// edit `.gitignore`.
    NotIgnored,
    /// The folder is not in a git repository.
    NoRepo,
    /// Git could not be asked; also any value this build doesn't know (crate docs, "Forward
    /// compatibility").
    #[serde(other)]
    Unknown,
}

/// One line of a preview's diff: `-` removed, `+` added, ` ` unchanged around them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffLine {
    pub op: String,
    pub text: String,
}

/// The exact change Kaava would make, for the user to approve ([`crate::ServerMsg::ClaudeSettingPreview`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingPreview {
    /// Names this change: sent back in [`crate::ClientMsg::ClaudeSettingWrite`]. It is good once,
    /// for a few minutes, and only while the file is exactly as it was read.
    pub token: String,
    pub project: String,
    /// The file's full path (always `<project>\.claude\settings.local.json`).
    pub file: String,
    pub key: ClaudeSettingKey,
    /// The new value (absent: the key is removed).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    /// The file does not exist yet: it would be made.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub creates: bool,
    /// The change, line by line (empty: nothing would change).
    pub diff: Vec<DiffLine>,
    /// It undoes the write with this id (from its record), instead of setting `value`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undo: Option<i64>,
    /// The file would be deleted: the undo of the write that created it, which leaves only `{}`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub removes: bool,
    pub git: GitIgnore,
    /// When the token stops being good (Unix ms).
    pub expires_at: u64,
}

/// A change Kaava made to a project's `.claude/settings.local.json`, after the user approved it:
/// what changed, when, and in which project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingWrite {
    pub id: i64,
    pub project: String,
    pub file: String,
    pub key: ClaudeSettingKey,
    /// The key's value before, as JSON text (absent: it was not set).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    /// Its value after, as JSON text (absent: removed).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    /// Unix ms.
    pub at: u64,
    /// In [`crate::ServerMsg::ProjectModels`]: the last write to its file, whose record keeps what
    /// an undo needs (the file's bytes before and after, sealed, and whether Kaava created it):
    /// "Undo last change" may be asked for it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub undoable: bool,
    /// This write undid the write with this id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undoes: Option<i64>,
}

/// Why a project's model or effort, or a settings change, was not made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectModelRefusal {
    /// A model that is not an alias or a model's name, or an effort that is not a level.
    BadValue,
    /// The project's folder is not an existing absolute folder.
    NotAFolder,
    /// The existing file is not a JSON object Kaava can read: it is never overwritten.
    Malformed,
    /// The file is tracked by git (committed): Kaava never edits a committed settings file.
    Committed,
    /// The file would be in Claude's own folder (`~/.claude`, `CLAUDE_CONFIG_DIR`), or is reached
    /// through a link: never.
    NotProjectLocal,
    /// The token is unknown, used or expired, or the file changed since the preview: preview again.
    Stale,
    /// The file could not be written (it is left as it was).
    WriteFailed,
}
