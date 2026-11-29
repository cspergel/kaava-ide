//! Mockups as first-class inputs (docs/plans/2026-11-29-change-requests-and-mockups.md, §3.3,
//! §3.6, §3.7; [`kaava_ipc::FEATURE_MOCKUPS`]): the file types and their headers ([`image`]), the
//! inbox Kaava stages attached files in ([`inbox`]), and Capture of this PC's own pages in a
//! hidden headless Edge ([`capture`]).
//!
//! **Kaava writes nothing in the project** (R3, CM2): the inbox and the captures are folders of
//! Kaava's own data folder (the state folder: `inbox\`, `captures\`), each project in a folder
//! named by a hash of its key, never by its name.

pub mod capture;
pub mod image;
pub mod inbox;

use std::path::{Path, PathBuf};

use kaava_ipc::mockups::MockupFileKind;

/// The inbox's folder in the data folder `data`.
pub const INBOX_DIR: &str = "inbox";
/// The captures' folder in the data folder.
pub const CAPTURES_DIR: &str = "captures";

/// A file's type by its name's extension (§3.3); another is [`MockupFileKind::Unknown`].
pub fn kind_of(name: &str) -> MockupFileKind {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "png" => MockupFileKind::Png,
        "jpg" | "jpeg" => MockupFileKind::Jpeg,
        "webp" => MockupFileKind::Webp,
        "gif" => MockupFileKind::Gif,
        "svg" => MockupFileKind::Svg,
        "html" | "htm" => MockupFileKind::Html,
        _ => MockupFileKind::Unknown,
    }
}

/// The extension Kaava names a staged file of `kind` with.
pub fn ext_of(kind: MockupFileKind) -> Option<&'static str> {
    Some(match kind {
        MockupFileKind::Png => "png",
        MockupFileKind::Jpeg => "jpg",
        MockupFileKind::Webp => "webp",
        MockupFileKind::Gif => "gif",
        MockupFileKind::Svg => "svg",
        MockupFileKind::Html => "html",
        MockupFileKind::Unknown => return None,
    })
}

/// The word `state.db` keeps for `kind`.
pub fn kind_word(kind: MockupFileKind) -> &'static str {
    match kind {
        MockupFileKind::Png => "png",
        MockupFileKind::Jpeg => "jpeg",
        MockupFileKind::Webp => "webp",
        MockupFileKind::Gif => "gif",
        MockupFileKind::Svg => "svg",
        MockupFileKind::Html => "html",
        MockupFileKind::Unknown => "unknown",
    }
}

/// The kind `state.db`'s word names.
pub fn word_kind(w: &str) -> MockupFileKind {
    serde_json::from_value(serde_json::Value::String(w.to_owned())).unwrap_or(MockupFileKind::Unknown)
}

/// A project's folder name in the inbox and the captures: its key ([`crate::plan_watch::key_of`])
/// hashed (FNV-1a, 16 hex), so no project name is in a path of Kaava's.
pub fn project_dir(project: &str) -> String {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for b in crate::plan_watch::key_of(project).bytes() {
        h = (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
    }
    format!("p-{h:016x}")
}

/// The folder `data\<which>\<project>`.
pub fn folder(data: &Path, which: &str, project: &str) -> PathBuf {
    data.join(which).join(project_dir(project))
}

/// Whether `rel` is a plain relative path (`/`-separated, no `..`, no root, no drive): what a
/// mockup's or shot's path in the lead's files may be before it is joined to a folder.
pub fn plain_rel(rel: &str) -> bool {
    !rel.is_empty() && rel.len() <= 400 && !rel.contains(['\\', ':', '\0', '\n', '\r']) && !rel.starts_with('/') && rel.split('/').all(|p| !p.is_empty() && p != "." && p != "..")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_by_extension_and_plain_paths() {
        assert_eq!([kind_of("a.PNG"), kind_of("b.jpeg"), kind_of("c.JPG"), kind_of("d.htm"), kind_of("e.pdf"), kind_of("noext")], [MockupFileKind::Png, MockupFileKind::Jpeg, MockupFileKind::Jpeg, MockupFileKind::Html, MockupFileKind::Unknown, MockupFileKind::Unknown]);
        assert!(plain_rel("mockups/2026-11-29-themes.png"));
        for bad in ["", "../x.png", "mockups/../../x", "/x", "C:/x", "mockups\\x.png", "a//b", "./a"] {
            assert!(!plain_rel(bad), "{bad}");
        }
        assert_eq!(word_kind(kind_word(MockupFileKind::Webp)), MockupFileKind::Webp);
        let a = project_dir("C:\\Work\\App");
        assert!(a.starts_with("p-") && a.len() == 18 && !a.contains("App"));
        assert_eq!(a, project_dir("c:\\work\\app\\"), "the project's key, not its spelling");
    }
}
