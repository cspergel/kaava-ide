//! A binder's record (docs/plans/2026-11-27-project-binders.md, §2.1; Task 1): the types the other
//! binder modules share, pure (no database, no file). [`super::store`] keeps them in `state.db`.
//!
//! - **A binder** ([`Binder`]) is a project (PB1): 1 to [`MAX_ROOTS`] folders in order, the first
//!   the primary; a name or none (the primary's folder name); implicit or explicit; open or closed.
//! - **A root's key** ([`root_key`]) is CR4's (`radar/path_key.rs`): absolute, `\`-separated, no
//!   trailing `\`, folded as NTFS compares names. One key belongs to one binder (PB4); nested roots
//!   are allowed, and the innermost holds a folder ([`Via::Root`]).
//! - **Which binder a tab is in** is told by [`Via`] (PB3's four rules, in order).

use crate::radar::path_key;

/// The most binders kept, open and closed together (§2.1).
pub const MAX_BINDERS: usize = 64;
/// The most folders in one binder.
pub const MAX_ROOTS: usize = 16;
/// The most worktrees listed per repository; past it they are counted (§2.1).
pub const MAX_WORKTREES: usize = 200;
/// The longest name kept, in bytes.
pub const MAX_NAME: usize = 256;

/// A binder's id: a canonical lowercase UUID v4.
pub type BinderId = String;

/// One of a binder's folders.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BinderRoot {
    /// As the user wrote it, tidied ([`tidy`]): absolute, `\`-separated, case kept.
    pub path: String,
    /// [`root_key`] of `path`: what two spellings of one folder share.
    pub key: String,
}

impl BinderRoot {
    /// The root of folder `path`, or `None` for a path that isn't absolute ([`tidy`]).
    pub fn new(path: &str) -> Option<Self> {
        let path = tidy(path)?;
        let key = path_key::fold(&path);
        Some(Self { path, key })
    }
}

/// A binder as kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Binder {
    pub id: BinderId,
    /// The user's name for it (plain, PB6); `None`: the primary root's folder name.
    pub name: Option<String>,
    /// Named, given another folder or closed by the user (PB1). An implicit binder is one folder
    /// that was seen.
    pub explicit: bool,
    /// Shown in the sidebar (PB7); a closed one costs nothing.
    pub open: bool,
    /// Its place among the open ones.
    pub position: Option<u32>,
    /// 1 to [`MAX_ROOTS`], the primary first.
    pub roots: Vec<BinderRoot>,
    /// Unix ms.
    pub created_at: i64,
    pub last_opened_at: Option<i64>,
}

impl Binder {
    /// The primary root (every kept binder has one).
    pub fn primary(&self) -> Option<&BinderRoot> {
        self.roots.first()
    }

    /// The name shown: the user's, else the primary root's last folder name.
    pub fn shown_name(&self) -> String {
        if let Some(n) = &self.name {
            return n.clone();
        }
        let p = self.primary().map_or("", |r| r.path.as_str());
        p.rsplit('\\').find(|c| !c.is_empty()).unwrap_or(p).to_owned()
    }
}

/// Why a binder change was refused (§4's `binder_refused`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The folder doesn't exist (`path`).
    Missing { path: String },
    /// It exists and isn't a folder, or isn't an absolute path (`path`).
    NotAFolder { path: String },
    /// It is binder `by`'s root (PB4): "Move it here" sends the change again with `take`.
    Taken { path: String, by: BinderId },
    /// Past [`MAX_ROOTS`] folders, or [`MAX_BINDERS`] binders.
    TooMany,
    /// No folder at all.
    Empty,
    /// A live tab is in it (Forget), or in the folder being removed (`path`).
    LiveTab { path: Option<String> },
    /// No binder of that id.
    Unknown,
}

/// How a tab's binder was found (PB3's rules, in their order).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Via {
    /// Rule 1: the tab's own binder, the one it was opened from or moved to.
    Tab,
    /// Rule 2: the innermost root that holds its start folder.
    Root,
    /// Rule 3: a linked worktree of a root's repository (or, before its `.git` file exists, the
    /// agent adapter's own folder rule).
    Worktree,
    /// Rule 4: a binder of its own, made for its folder.
    Own,
}

/// `path` tidied for keeping: absolute (CR4's [`path_key::absolute`]: `/` and `\` alike, `\\?\`
/// removed, `.` and `..` resolved), case kept, without a trailing `\` (a drive's root keeps its
/// `\`: `C:\`). `None` for a relative or empty path, or one over CR4's length.
pub fn tidy(path: &str) -> Option<String> {
    let abs = path_key::absolute(path, None)?;
    let trimmed = abs.trim_end_matches('\\');
    // A drive's own root: `C:` alone would mean its current folder.
    if trimmed.len() == 2 && trimmed.as_bytes()[1] == b':' {
        return Some(format!("{trimmed}\\"));
    }
    Some(trimmed.to_owned())
}

/// The key of folder `path` ([`BinderRoot::key`]), or `None` ([`tidy`]).
pub fn root_key(path: &str) -> Option<String> {
    Some(path_key::fold(&tidy(path)?))
}

/// Whether the folder whose key is `folder` is root `root` or inside it (both keys).
pub fn holds(root: &str, folder: &str) -> bool {
    path_key::inside(folder, root)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_has_one_key_however_it_is_spelled() {
        let a = root_key(r"C:\Work\Shop\api").unwrap();
        for s in [r"c:/work/shop/API/", r"\\?\C:\Work\Shop\api", r"C:\Work\Shop\.\web\..\api\\"] {
            assert_eq!(root_key(s).as_deref(), Some(a.as_str()), "{s}");
        }
        assert_ne!(root_key(r"C:\Work\Shop\api2"), Some(a.clone()));
        assert_eq!(tidy(r"c:/work/shop/API/").as_deref(), Some(r"c:\work\shop\API"), "case kept, separators tidied");
        assert_eq!(tidy("C:/").as_deref(), Some(r"C:\"), "a drive's root keeps its backslash");
        assert_eq!(tidy(r"\\server\share\x\").as_deref(), Some(r"\\server\share\x"));
        for bad in ["", "relative\\x", "D:x", r"\\server"] {
            assert_eq!(tidy(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn a_root_holds_itself_and_what_is_inside_it_only() {
        let root = root_key(r"C:\Work\Mono").unwrap();
        assert!(holds(&root, &root_key(r"c:\work\mono").unwrap()));
        assert!(holds(&root, &root_key(r"C:\Work\Mono\pkg\ui").unwrap()));
        assert!(!holds(&root, &root_key(r"C:\Work\Monorail").unwrap()), "a sibling with the same prefix");
        assert!(!holds(&root, &root_key(r"C:\Work").unwrap()));
        let drive = root_key("C:\\").unwrap();
        assert!(holds(&drive, &root_key(r"C:\x").unwrap()));
        assert!(!holds(&drive, &root_key(r"D:\x").unwrap()));
    }

    #[test]
    fn a_binder_without_a_name_shows_its_primary_folders() {
        let b = Binder { id: "x".into(), name: None, explicit: false, open: true, position: Some(0), roots: vec![BinderRoot::new(r"C:\Work\Shop\api").unwrap()], created_at: 0, last_opened_at: None };
        assert_eq!(b.shown_name(), "api");
        assert_eq!(Binder { name: Some("Shop".into()), ..b.clone() }.shown_name(), "Shop");
        assert_eq!(Binder { roots: vec![BinderRoot::new("D:\\").unwrap()], ..b }.shown_name(), "D:");
    }
}
