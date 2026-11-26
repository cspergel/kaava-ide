//! Which files a worktree's `git status --porcelain=v2 --branch` says are changed (the repo
//! watcher's status, not run again here): the radar's "clean" (CR2). Paths are relative to the
//! worktree's root, folded ([`super::path_key::fold`]) and `\`-separated.

use std::collections::HashSet;

use super::path_key::fold;

/// The most paths kept; past it, every file counts as changed (nothing is dropped as clean).
pub const MAX_PATHS: usize = 50_000;

/// The changed files of one status (see the module docs).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DirtySet {
    files: HashSet<String>,
    /// Untracked folders git lists whole (`? new/`): everything under them is changed.
    dirs: Vec<String>,
    /// More than [`MAX_PATHS`]: anything may be changed.
    overflow: bool,
}

impl DirtySet {
    /// The changed paths in `out` (`status --porcelain=v2`, not `-z`): tracked changes (both sides
    /// of a rename), conflicts, untracked files and folders.
    pub fn parse(out: &str) -> Self {
        let mut s = Self::default();
        for line in out.lines() {
            let path = match line.as_bytes().first() {
                Some(b'1') => line.splitn(9, ' ').nth(8),
                Some(b'2') => line.splitn(10, ' ').nth(9),
                Some(b'u') => line.splitn(11, ' ').nth(10),
                Some(b'?') => line.get(2..),
                _ => None,
            };
            let Some(path) = path else { continue };
            for p in path.split('\t') {
                s.add(&unquote(p));
            }
        }
        s
    }

    fn add(&mut self, p: &str) {
        if p.is_empty() {
            return;
        }
        if self.files.len() + self.dirs.len() >= MAX_PATHS {
            self.overflow = true;
            return;
        }
        let f = fold(&p.replace('/', "\\"));
        if f.ends_with('\\') {
            self.dirs.push(f);
        } else {
            self.files.insert(f);
        }
    }

    /// Whether the file at `rel` (relative to the root, folded, `\`-separated) is changed.
    pub fn contains(&self, rel: &str) -> bool {
        self.overflow || self.files.contains(rel) || self.dirs.iter().any(|d| rel.starts_with(d.as_str()))
    }

    /// Paths kept (tests).
    pub fn len(&self) -> usize {
        self.files.len() + self.dirs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0 && !self.overflow
    }
}

/// A path as git prints it: as is, or in double quotes with C escapes (`core.quotePath`: a byte
/// past ASCII as `\ooo`, and `\t`, `\n`, `\"`, `\\`…), the bytes read as UTF-8.
fn unquote(p: &str) -> String {
    let Some(inner) = p.strip_prefix('"').and_then(|r| r.strip_suffix('"')) else { return p.to_owned() };
    let b = inner.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'\\' || i + 1 == b.len() {
            out.push(b[i]);
            i += 1;
            continue;
        }
        let c = b[i + 1];
        i += 2;
        match c {
            b'0'..=b'7' => {
                let mut v = u32::from(c - b'0');
                for _ in 0..2 {
                    if let Some(&d @ b'0'..=b'7') = b.get(i) {
                        v = v * 8 + u32::from(d - b'0');
                        i += 1;
                    }
                }
                out.push(v as u8);
            }
            b'a' => out.push(7),
            b'b' => out.push(8),
            b't' => out.push(b'\t'),
            b'n' => out.push(b'\n'),
            b'v' => out.push(11),
            b'f' => out.push(12),
            b'r' => out.push(b'\r'),
            other => out.push(other),
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_of_changed_path_is_read() {
        let out = "# branch.oid 9e6ccc40afb8c4db6689d563e9679e47f21c10cf\n# branch.head main\n\
                   1 .M N... 100644 100644 100644 a b src/edited file.rs\n\
                   2 R. N... 100644 100644 100644 a b R100 src/new.rs\tsrc/old.rs\n\
                   u UU N... 100644 100644 100644 100644 a b c conflict.rs\n\
                   ? notes.txt\n? newdir/\n1 M. N... 100644 100644 100644 a b \"caf\\303\\251.rs\"\n";
        let s = DirtySet::parse(out);
        for p in [r"SRC\EDITED FILE.RS", r"SRC\NEW.RS", r"SRC\OLD.RS", "CONFLICT.RS", "NOTES.TXT", r"NEWDIR\A.RS", r"NEWDIR\DEEP\B.RS", "CAFÉ.RS"] {
            assert!(s.contains(p), "{p}");
        }
        for p in [r"SRC\A.RS", "MAIN", "BRANCH.HEAD", "NEWDIR", r"NEWDIRX\A.RS", r"SRC\EDITED"] {
            assert!(!s.contains(p), "{p}");
        }
        assert_eq!(s.len(), 7);
        assert!(DirtySet::parse("# branch.head main\n").is_empty());
    }

    #[test]
    fn a_quoted_path_is_unquoted() {
        assert_eq!(unquote(r#""a\tb\"c\\d""#), "a\tb\"c\\d");
        assert_eq!(unquote(r#""\303\244""#), "ä");
        assert_eq!(unquote("plain path"), "plain path");
    }

    /// Past the most paths, every file counts as changed: nothing is dropped as clean.
    #[test]
    fn too_many_paths_means_anything_may_be_changed() {
        let out: String = (0..=MAX_PATHS).map(|i| format!("? f{i}\n")).collect();
        let s = DirtySet::parse(&out);
        assert!(s.contains("NEVER-LISTED.RS"));
        let out: String = (0..MAX_PATHS).map(|i| format!("? f{i}\n")).collect();
        assert!(!DirtySet::parse(&out).contains("NEVER-LISTED.RS"), "exactly the most: still read");
    }
}
