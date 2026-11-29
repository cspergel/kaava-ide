//! Mockups as first-class inputs (docs/plans/2026-11-29-change-requests-and-mockups.md, §3.3,
//! §3.6, §3.7 and §5; [`FEATURE_MOCKUPS`]): the inbox Kaava stages attached files in, the image
//! reads the compare overlay asks for, and Capture of this PC's own pages. In a file of its own (as
//! `cos.rs`), so `messages.rs` holds only the variants.
//!
//! **Kaava writes nothing in the project** (R3): the inbox and the captures are in Kaava's own data
//! folder (`inbox\`, `captures\`); the lead copies a staged file into `{root}/mockups/` or
//! `{root}/shots/` itself. A capture is sealed; a staged file is not (the lead must read it as it
//! is), and is deleted once copied, after 7 days, or on Clear all.
//!
//! [`MockupFileKind`] and [`InboxEntryState`] only describe, so they are forward-compatible (crate
//! docs). The refusals ([`InboxRefusal`], [`ImageRefusal`], [`CaptureRefusal`]) and what a client
//! sends ([`InboxFrom`], [`CaptureTarget`]) stay strict.

use serde::{Deserialize, Serialize};

/// In [`crate::ServerMsg::Welcome`]'s `features`, only with [`crate::FEATURE_COS`] (§5): the
/// supervisor understands [`crate::ClientMsg::InboxStage`], [`crate::ClientMsg::InboxRemove`],
/// [`crate::ClientMsg::ImageRead`], [`crate::ClientMsg::CaptureAllow`],
/// [`crate::ClientMsg::Capture`] and [`crate::ClientMsg::CaptureHand`], sends
/// [`crate::ServerMsg::InboxStaged`], [`crate::ServerMsg::InboxState`], [`crate::ServerMsg::Image`]
/// and [`crate::ServerMsg::Captured`], and `cos` carries the mockups, the shots, the Look row, the
/// reviews' scores and the look history.
pub const FEATURE_MOCKUPS: &str = "mockups";

/// The most files one sheet stages, and the largest (bytes; §3.6).
pub const INBOX_MAX_FILES: usize = 10;
pub const INBOX_MAX_BYTES: u64 = 20 * 1024 * 1024;
/// Days a staged file that was never copied is kept.
pub const INBOX_DAYS: u32 = 7;
/// The most of a new mockup or shot read before the overlay opens it: its header (§3.3, CM6).
pub const HEADER_BYTES: usize = 32;
/// The largest image an [`crate::ClientMsg::ImageRead`] returns, and the largest HTML mockup (as
/// text).
pub const IMAGE_MAX_BYTES: u64 = 20 * 1024 * 1024;
pub const HTML_MAX_BYTES: u64 = 2 * 1024 * 1024;
/// A capture's Edge process is killed after this (ms), and a project keeps at most this much of
/// captures (bytes; oldest first out).
pub const CAPTURE_TIMEOUT_MS: u64 = 20_000;
pub const CAPTURE_MAX_BYTES: u64 = 64 * 1024 * 1024;

/// A mockup's or shot's file type (§3.3): what Kaava reads it as. An SVG is shown as an image, so
/// its scripts never run; HTML in a sandboxed frame with no scripts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MockupFileKind {
    Png,
    /// `.jpg` or `.jpeg`.
    Jpeg,
    Webp,
    Gif,
    Svg,
    /// `.html` or `.htm`.
    Html,
    #[serde(other)]
    Unknown,
}

/// Where a staged file comes from: a dropped file's path (Tauri's drag-drop event gives it; the
/// supervisor copies it) or a picked or pasted file's bytes (base64, at most
/// [`INBOX_MAX_BYTES`] decoded).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InboxFrom {
    Path(String),
    Bytes(String),
}

/// Why a file was not staged (strict: the sheet says why).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InboxRefusal {
    /// Over [`INBOX_MAX_BYTES`].
    TooLarge,
    /// The project has [`INBOX_MAX_FILES`] staged already.
    TooMany,
    /// Not one of §3.3's types.
    WrongType,
    /// The path is not there, or is not a file.
    NotFound,
    /// It could not be read (or the bytes are not base64).
    Unreadable,
}

/// A staged file's state (the `cos` watch confirms a copy by size, then hash).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InboxEntryState {
    Staged,
    /// The lead's copy was seen (same size and sha256): Kaava's copy is deleted.
    Copied,
    #[serde(other)]
    Unknown,
}

/// One staged file ([`crate::ServerMsg::InboxState`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InboxEntry {
    pub id: String,
    /// The original file name, from memory (never in the path); absent after a restart.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub state: InboxEntryState,
    /// Where the lead's copy was seen, relative to the project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copied_to: Option<String>,
}

/// Why an image was not read (strict).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageRefusal {
    /// Not under `{root}/mockups/` or `{root}/shots/` (in the read root), the inbox or a capture.
    OutsideRoots,
    /// Over [`IMAGE_MAX_BYTES`] (an HTML mockup: [`HTML_MAX_BYTES`]).
    TooLarge,
    NotFound,
    /// Not one of §3.3's types.
    WrongType,
}

/// What Capture renders (§3.7): a URL on this PC (`localhost`, `127.0.0.1` or `[::1]`, any port),
/// or a file under the project or the lead's worktree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureTarget {
    Url(String),
    File(String),
}

/// Why a capture was not made (strict).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureRefusal {
    /// Not this PC's own page: "Kaava captures only this PC's own pages".
    NotLocal,
    /// A file outside the project and the lead's worktree.
    OutsideProject,
    /// The origin has no OK for this project yet ([`crate::ClientMsg::CaptureAllow`]).
    NotAllowed,
    /// No Microsoft Edge: "save a screenshot into shots/ instead".
    NoEdge,
    /// Killed after [`CAPTURE_TIMEOUT_MS`].
    TimedOut,
    /// Edge ran and wrote no image.
    Failed,
}
