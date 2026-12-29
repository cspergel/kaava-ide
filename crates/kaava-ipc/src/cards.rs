//! Result cards (kaava-native `docs/PLAN-next-stretch.md`, Step 3; [`FEATURE_CARDS`]): what a finished
//! agent did, read from its own transcript, and a badge from fixed rules (no model call).
//!
//! - A client that sees [`FEATURE_CARDS`] in `welcome` may send [`crate::ClientMsg::WatchCards`]: it is
//!   sent every card at once ([`crate::ServerMsg::Card`] each), then each one made or made again.
//! - **A badge says only what was seen.** [`Why`] is the rule that gave it; a client words it, and never
//!   says more ("no test run seen", not "untested").
//! - The desktop's alone: a report's text and the files' names stay on this PC (never to a phone).
use serde::{Deserialize, Serialize};

use crate::{SessionId, repo::CheckState};

pub const FEATURE_CARDS: &str = "result_cards";

/// The feature: a tab's **own** agent has a card too ([`ResultCard::agent`] empty), of its last turn alone:
/// from the prompt that began it (one sent while it worked is part of it) to its end. Made each time its turn
/// ends, in the last one's place, even with no file and no check in it. Two cases send none, so a client that
/// saw the tab work again hides the old card until another comes: a turn too long to read back, and a
/// conversation with no prompt in it.
pub const FEATURE_TURN_CARDS: &str = "turn_cards";

/// The most of a report a card carries, in bytes, cut at a character.
pub const MAX_CARD_REPORT: usize = 8 * 1024;
/// The most files and checks a card lists; the rest are counted.
pub const MAX_CARD_FILES: usize = 40;
pub const MAX_CARD_CHECKS: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Badge {
    /// What it reports and what was seen disagree.
    Contradicted,
    Unverified,
    Verified,
    /// Nothing to verify: no change of a file was seen (a search, a review), or it did not finish.
    #[default]
    #[serde(other)]
    None,
}

/// Why it has its badge.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "rule", rename_all = "snake_case")]
pub enum Why {
    /// Its last test or build failed; `said`: its report says something went wrong. Not said:
    /// [`Badge::Contradicted`].
    LastFailed {
        #[serde(default)]
        said: bool,
    },
    /// It changed files, and no test run was seen (`built`: a build was).
    NoTests {
        #[serde(default)]
        built: bool,
    },
    /// It changed `files` files after its last passing test.
    EditsAfter { files: u32 },
    /// After its last passing test it ran a shell command that may have changed files.
    CommandAfter,
    /// Nothing said whether its last test passed.
    Unclear,
    /// It changed a file that decides how everything else is checked or run.
    Watched { file: String },
    /// Its tests passed after its last change.
    Passed,
    /// The only files it changed are notes (Markdown, text) or in a temporary folder.
    OnlyNotes,
    /// No change of a file was seen.
    #[default]
    #[serde(other)]
    NoChanges,
}

/// One test or build it ran.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardCheck {
    /// The command's first line, 80 characters at most.
    pub command: String,
    #[serde(default)]
    pub tests: bool,
    pub state: CheckState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub passed: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<u32>,
}

/// One file it changed, with the lines its edits added and removed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardFile {
    pub path: String,
    pub added: u32,
    pub removed: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ResultCard {
    pub session_id: SessionId,
    /// The agent's id, as in the Spy's [`crate::Child`]; empty: the tab's own ([`FEATURE_TURN_CARDS`]), whose
    /// `name` is empty too.
    pub agent: String,
    pub name: String,
    /// It ended without finishing (failed, or its session went away; a turn: interrupted, or ended by an
    /// error, as its records say).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub failed: bool,
    /// Unix ms. A Grok turn's: to the minute.
    pub started_at: u64,
    pub finished_at: u64,
    #[serde(default)]
    pub badge: Badge,
    #[serde(default)]
    pub why: Why,
    /// Its last message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub report_cut: bool,
    /// In the order it changed them first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<CardFile>,
    /// All of its files' counts, the ones not listed too.
    #[serde(default)]
    pub files_n: u32,
    #[serde(default)]
    pub added: u32,
    #[serde(default)]
    pub removed: u32,
    /// The latest, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checks: Vec<CardCheck>,
    /// All of its test runs that ended, and how many of them failed (the others did not all pass: a
    /// [`CardCheck::state`] of `finished` says only that it ended).
    #[serde(default)]
    pub tests_n: u32,
    #[serde(default)]
    pub tests_failed: u32,
}
