//! Per-agent models and efforts for a Team Builder team, through Claude Code subagent files that
//! the user approved ("Decided 2026-11-28 (the user): per-individual-subagent models and effort",
//! docs/plans/2026-11-26-master-controller.md, Team Builder; [`FEATURE_AGENT_FILES`]).
//!
//! **Optional, and only as approved.** A team that opts in (`TeamSpec::agent_files`) has one
//! Claude Code subagent definition per node that Claude starts as a subagent (each subagent, and
//! each team lead without a tab of its own): `kaava-<slug>.md` in the project's
//! `.claude/agents/kaava/` folder, with its `name`, a `description` from the user's label,
//! `model`, `effort`, a `color` per team, `isolation: worktree` when the protection check found a
//! shared working tree, and a short body on its role. The folder's own `.gitignore` (`*`) keeps
//! them out of git. Kaava writes them only after the user saw every file's full text and approved
//! ([`ClientMsg::AgentFilesPreview`](crate::ClientMsg::AgentFilesPreview), then
//! [`ClientMsg::AgentFilesWrite`](crate::ClientMsg::AgentFilesWrite) with the preview's token and
//! the exact texts shown). It never overwrites a file it didn't write (its marker line and its
//! recorded hash both decide), never writes outside that folder but the approved `effortLevel` of
//! the project's `.claude/settings.local.json`, and adds no launch flag: `claude` starts exactly as
//! typed.
//!
//! **The lead's effort.** Claude Code's `CLAUDE_CODE_EFFORT_LEVEL` beats every subagent's own
//! `effort`, so a team with agent files never sets it: the lead's effort goes into the project's
//! `effortLevel` (the already-approved settings write, previewed with the files and written on the
//! same Approve), and the team's tabs start without the variable.

use serde::{Deserialize, Serialize};

use crate::project_model::{DiffLine, GitIgnore, SettingPreview};

/// In [`crate::ServerMsg::Welcome`]'s `features`: the supervisor understands
/// [`crate::ClientMsg::AgentFiles`], [`crate::ClientMsg::AgentFilesPreview`] and
/// [`crate::ClientMsg::AgentFilesWrite`]. Listed only while its state database is open.
pub const FEATURE_AGENT_FILES: &str = "agent_files";

/// The folder, under the project's `.claude/agents/` (Claude Code scans that folder recursively).
pub const AGENT_FILES_DIR: &str = "kaava";

/// What a file in a preview would become.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileAction {
    /// It does not exist yet: made with `text`.
    Create,
    /// Kaava's own file, replaced by `text`.
    Replace,
    /// Kaava's own file, no longer in the team (or an undo of the write that made it): deleted.
    Remove,
    /// Any value this build doesn't know (crate docs, "Forward compatibility").
    #[serde(other)]
    Unknown,
}

/// One file of a preview: its name in the folder, what happens to it, its full new text (empty
/// for a removal), and the change line by line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentFileChange {
    /// The file's name in `.claude/agents/kaava/` (`kaava-api.md`, `.gitignore`).
    pub file: String,
    /// The subagent's `name` in it (absent: not a definition, the folder's `.gitignore`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    pub action: FileAction,
    /// Its whole text after the change (empty: removed).
    #[serde(default)]
    pub text: String,
    pub diff: Vec<DiffLine>,
}

/// The exact change, for the user to approve ([`crate::ServerMsg::AgentFilesPreview`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentFilesPreview {
    /// Names this change: sent back in [`crate::ClientMsg::AgentFilesWrite`], good once, for a few
    /// minutes, and only while every file is exactly as it was read.
    pub token: String,
    pub project: String,
    /// The folder's full path (`<project>\.claude\agents\kaava`).
    pub folder: String,
    /// Every file that changes (none: nothing would).
    pub files: Vec<AgentFileChange>,
    /// The files that stay as they are (Kaava's, already as wanted).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unchanged: Vec<String>,
    /// The lead's effort as `effortLevel` in the project's settings file, written on the same
    /// Approve (absent: no change there, or the effort is one a settings file doesn't take).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setting: Option<SettingPreview>,
    /// Why the lead's effort is not in the settings preview, in words (`max`, or a refusal there).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setting_note: Option<String>,
    /// It undoes the write with this id (from its record).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undo: Option<i64>,
    pub git: GitIgnore,
    /// When the token stops being good (Unix ms).
    pub expires_at: u64,
    /// ([`crate::FEATURE_COS_WORKTREE`]) The same change in the team's lead's own worktree (its
    /// `.claude/agents/kaava/`): a Claude session there picks up new agent files from its own
    /// folder, not the main checkout's. Written on the same Approve, undone by the same Undo, all
    /// or nothing. Absent: no lead worktree (or, for an Undo, the worktree is gone: `setting_note`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mirror: Option<MirrorPreview>,
}

/// [`AgentFilesPreview::mirror`]: the lead worktree's folder and its files' change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MirrorPreview {
    /// The folder's full path (`<worktree>\.claude\agents\kaava`).
    pub folder: String,
    pub files: Vec<AgentFileChange>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unchanged: Vec<String>,
}

/// A file's approved text, as the client sends it back: it must be exactly the preview's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovedFile {
    pub file: String,
    #[serde(default)]
    pub text: String,
}

/// A write Kaava made to a project's agent files, after the user approved it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentFilesWrite {
    pub id: i64,
    pub project: String,
    /// The files it made, replaced or removed.
    pub files: Vec<String>,
    /// Unix ms.
    pub at: u64,
    /// The project's last write, whose record keeps every file as it was before: "Undo" may be
    /// asked for it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub undoable: bool,
    /// This write undid the write with this id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undoes: Option<i64>,
}

/// Why agent files were not previewed or written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentFilesRefusal {
    /// The team doesn't pass the checks (a label, a model, an effort).
    BadTeam,
    /// The project's folder is not an existing absolute folder.
    NotAFolder,
    /// In Claude's own folder (`~/.claude`, `CLAUDE_CONFIG_DIR`), or reached through a link.
    NotProjectLocal,
    /// A file of that name is there and Kaava didn't write it: never overwritten.
    Foreign,
    /// Kaava's file changed since Kaava wrote it: never overwritten or removed.
    Edited,
    /// Another subagent file in `.claude/agents/` already has that `name` (Claude loads one).
    NameTaken,
    /// A file there is tracked by git (committed): Kaava never changes a committed file.
    Committed,
    /// The token is unknown, used or expired, or a file changed since the preview: preview again.
    Stale,
    /// The texts sent back are not exactly the preview's: nothing is written.
    Mismatch,
    /// A file could not be written (every file is left as it was).
    WriteFailed,
    /// Any value this build doesn't know.
    #[serde(other)]
    Unknown,
}
