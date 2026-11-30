//! New project (docs/plans/2026-11-29-new-project.md; [`FEATURE_PROJECT_CREATE`]): a greenfield
//! project started entirely inside Kaava. "New project…" sends [`crate::ClientMsg::ProjectCreate`]
//! with a name, a parent folder, whether to make a git repository, and the plans and mockups the
//! user dropped; the supervisor makes the folder, and only there, on that click, runs `git init`
//! (the user's one exception to "Kaava never runs mutating git", decided 2026-11-29), copies the
//! files in, and adds the folder as a project. In a file of its own (as `mockups.rs`), so
//! `messages.rs` holds only the variants.
//!
//! The name check ([`name_problem`]) is pure and shared: the desktop says the same words before it
//! sends, and the supervisor checks again. What a client sends ([`NewFile`], [`NewFileKind`]) and
//! the refusals ([`CreateRefusal`]) stay strict.

use serde::{Deserialize, Serialize};

/// In [`crate::ServerMsg::Welcome`]'s `features`, only with `state.db` (the new folder becomes a
/// binder): the supervisor understands [`crate::ClientMsg::ProjectCreate`] and answers
/// [`crate::ServerMsg::ProjectCreated`] or [`crate::ServerMsg::ProjectCreateRefused`].
pub const FEATURE_PROJECT_CREATE: &str = "project_create";

/// The longest project name, in characters (a folder name, well inside `MAX_PATH` with its parent).
pub const NAME_MAX: usize = 64;
/// The most files one create copies in, and the largest (bytes): the inbox's caps (§3.6 of the
/// change-requests plan).
pub const FILES_MAX: usize = 10;
pub const FILE_MAX_BYTES: u64 = 20 * 1024 * 1024;
/// `git init` is killed after this (ms): it takes well under a second.
pub const GIT_INIT_TIMEOUT_MS: u64 = 20_000;

/// Where a dropped file goes in the new folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NewFileKind {
    /// A plan document: `docs/plans/<its name>`.
    Plan,
    /// A mockup (§3.3's types): `docs/cos/mockups/<YYYY-MM-DD>-<screen>.<ext>`, listed in
    /// `docs/cos/mockups/index.md`'s `kaava-mockups` block (the Chief of Staff's layout).
    Mockup,
}

/// One dropped file: its own name, where its bytes come from (a dropped file's path, or a picked
/// file's bytes as base64, as the inbox takes them), its kind, and a mockup's screen name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewFile {
    pub name: String,
    pub from: crate::mockups::InboxFrom,
    pub kind: NewFileKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen: Option<String>,
}

/// Why nothing was made (strict: the sheet says why). `path` in the reply names the folder when
/// it is about it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CreateRefusal {
    /// Not a Windows-safe folder name ([`name_problem`]).
    BadName,
    /// The parent is not an absolute path to an existing folder.
    BadParent,
    /// The parent is in Kaava's own data (`%LOCALAPPDATA%\Kaava`, the state folder).
    KaavaData,
    /// Something is already there by that name: a folder is never reused.
    Exists,
    /// A git repository was asked for inside another repository's folder: never.
    InsideRepo,
    /// A dropped file was refused (a bad name or type, too large, too many, unreadable).
    BadFile,
    /// The folder could not be made.
    CreateFailed,
    /// No git on this PC.
    NoGit,
    /// `git init` failed, timed out, or left anything but `.git` in the folder.
    GitFailed,
    /// The folder was made (and its repository) but a file could not be copied, or the project
    /// could not be added.
    Incomplete,
}

/// Words for [`name_problem`]'s answer, as the sheet shows them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameProblem {
    Empty,
    TooLong,
    /// A character Windows doesn't take in a name (`<>:"/\|?*` or a control character).
    BadChar,
    /// It ends with a dot or a space, or starts with a space (Windows drops or mangles them).
    BadEdge,
    /// A device name (`CON`, `NUL`, `COM1`…), with or without an extension.
    Reserved,
    /// `.` or `..`.
    Dots,
}

impl NameProblem {
    pub fn words(self) -> &'static str {
        match self {
            NameProblem::Empty => "a name, please",
            NameProblem::TooLong => "64 characters at most",
            NameProblem::BadChar => r#"no < > : " / \ | ? * or control characters"#,
            NameProblem::BadEdge => "no space or dot at the end, no space at the start",
            NameProblem::Reserved => "a name Windows keeps for a device (CON, NUL, COM1…)",
            NameProblem::Dots => "not . or ..",
        }
    }
}

/// The device names Windows keeps, in any case, with or without an extension (`nul.txt` too).
const RESERVED: [&str; 6] = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"];

/// Why `name` is no Windows-safe folder name (`None`: it is one): not empty, at most [`NAME_MAX`]
/// characters, none of `<>:"/\|?*` or a control character, no trailing dot or space and no leading
/// space, not `.`/`..`, and no device name (`CON`, `PRN`, `AUX`, `NUL`, `COM0`-`COM9`,
/// `LPT0`-`LPT9` and their superscript-digit forms, `CONIN$`, `CONOUT$`), with or without an
/// extension.
pub fn name_problem(name: &str) -> Option<NameProblem> {
    if name.is_empty() {
        return Some(NameProblem::Empty);
    }
    if name.chars().count() > NAME_MAX {
        return Some(NameProblem::TooLong);
    }
    if name.chars().any(|c| c < ' ' || c == '\u{7f}' || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')) {
        return Some(NameProblem::BadChar);
    }
    if name == "." || name == ".." {
        return Some(NameProblem::Dots);
    }
    if name.ends_with('.') || name.ends_with(' ') || name.starts_with(' ') {
        return Some(NameProblem::BadEdge);
    }
    // The part before the first dot, trailing spaces dropped (`NUL .txt` is NUL too).
    let stem = name.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    let numbered = |p: &str| {
        stem.strip_prefix(p).is_some_and(|d| {
            let mut cs = d.chars();
            matches!((cs.next(), cs.next()), (Some(c), None) if c.is_ascii_digit() || matches!(c, '¹' | '²' | '³'))
        })
    };
    if RESERVED.contains(&stem.as_str()) || numbered("COM") || numbered("LPT") {
        return Some(NameProblem::Reserved);
    }
    None
}

/// The plan documents' types (by extension, lower case).
pub const PLAN_TYPES: [&str; 5] = [".md", ".markdown", ".txt", ".pdf", ".docx"];
/// The mockups' (§3.3 of the change-requests plan).
pub const MOCKUP_TYPES: [&str; 8] = [".png", ".jpg", ".jpeg", ".webp", ".gif", ".svg", ".html", ".htm"];

/// What a dropped file is, by its extension: a plan, a mockup, or neither (`None`).
pub fn kind_of(name: &str) -> Option<NewFileKind> {
    let lower = name.to_ascii_lowercase();
    let ext = lower.rfind('.').map(|i| &lower[i..]).unwrap_or("");
    if PLAN_TYPES.contains(&ext) {
        Some(NewFileKind::Plan)
    } else if MOCKUP_TYPES.contains(&ext) {
        Some(NewFileKind::Mockup)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_windows_takes_and_those_it_doesnt() {
        for ok in ["my-app", "Shop 2", "a.b", ".config", "café", "COM10", "LPT", "console", "x".repeat(64).as_str(), "nul-app", "CONIN"] {
            assert_eq!(name_problem(ok), None, "{ok}");
        }
        let cases: &[(&str, NameProblem)] = &[
            ("", NameProblem::Empty),
            (&"x".repeat(65), NameProblem::TooLong),
            ("a/b", NameProblem::BadChar),
            ("a\\b", NameProblem::BadChar),
            ("a:b", NameProblem::BadChar),
            ("what?", NameProblem::BadChar),
            ("star*", NameProblem::BadChar),
            ("pipe|", NameProblem::BadChar),
            ("<x>", NameProblem::BadChar),
            ("q\"", NameProblem::BadChar),
            ("tab\tname", NameProblem::BadChar),
            ("bell\u{7}", NameProblem::BadChar),
            (".", NameProblem::Dots),
            ("..", NameProblem::Dots),
            ("app.", NameProblem::BadEdge),
            ("app ", NameProblem::BadEdge),
            (" app", NameProblem::BadEdge),
            ("CON", NameProblem::Reserved),
            ("con", NameProblem::Reserved),
            ("Nul.txt", NameProblem::Reserved),
            ("NUL .txt", NameProblem::Reserved),
            ("aux", NameProblem::Reserved),
            ("prn.md", NameProblem::Reserved),
            ("COM1", NameProblem::Reserved),
            ("com0", NameProblem::Reserved),
            ("LPT9.log", NameProblem::Reserved),
            ("COM¹", NameProblem::Reserved),
            ("lpt³", NameProblem::Reserved),
            ("CONOUT$", NameProblem::Reserved),
            ("conin$.x", NameProblem::Reserved),
        ];
        for (name, want) in cases {
            assert_eq!(name_problem(name), Some(*want), "{name:?}");
            assert!(!want.words().is_empty());
        }
    }

    #[test]
    fn a_file_is_a_plan_a_mockup_or_neither() {
        assert_eq!(kind_of("plan.MD"), Some(NewFileKind::Plan));
        assert_eq!(kind_of("brief.pdf"), Some(NewFileKind::Plan));
        assert_eq!(kind_of("home.png"), Some(NewFileKind::Mockup));
        assert_eq!(kind_of("themes.html"), Some(NewFileKind::Mockup));
        assert_eq!(kind_of("tool.exe"), None);
        assert_eq!(kind_of("README"), None);
    }
}
