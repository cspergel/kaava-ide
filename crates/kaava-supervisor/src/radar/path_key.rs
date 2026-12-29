//! A file's identity for the collision radar (the radar plan, CR4), from its path alone: no file is
//! opened, no folder listed, nothing asked of Windows.
//!
//! - **Absolute, as Windows would read it** ([`absolute`]): `/` and `\` alike; `\\?\` and `\\.\`
//!   removed (`\\?\UNC\server\share` is `\\server\share`); `.` and `..` resolved, never above the
//!   drive or the share; a component's trailing dots and spaces dropped, as Win32 does; a relative
//!   path resolved against the record's own `cwd` (a root-relative `\x` takes the `cwd`'s drive or
//!   share, a drive-relative `D:x` takes the `cwd` only when it is on `D:`).
//! - **Compared as NTFS does by default** ([`fold`]): case-insensitive, by ordinal upper-case
//!   folding, one character to one (a character whose upper case is longer, like `ß`, stays as it
//!   is).
//! - **Keyed to a worktree** ([`Roots`]): a file belongs to the innermost known worktree root that
//!   holds it (a linked worktree inside a main checkout, `.claude\worktrees\<name>`, is its own), by
//!   its path relative to that root. A file in no known worktree is still a file, by its full path.
//!
//! Not handled (the plan's risks): 8.3 short names, junctions and links inside a worktree, and
//! folders made case-sensitive (`fsutil file setCaseSensitiveInfo`).

/// The longest path the radar keeps (a longer one is not a file any tool call names).
pub const PATH_MAX: usize = 4096;

/// `path` made absolute and normal (see the module docs), `\`-separated, spelled as given (case
/// kept). `cwd`: the folder a relative `path` is relative to. `None` for an empty path, one that
/// is relative with no absolute `cwd`, or one longer than [`PATH_MAX`].
pub fn absolute(path: &str, cwd: Option<&str>) -> Option<String> {
    if path.is_empty() || path.len() > PATH_MAX || path.contains('\0') {
        return None;
    }
    let p = plain(path);
    if let Some((prefix, rest)) = split_prefix(&p) {
        return normal(prefix, rest);
    }
    // Relative: to the cwd, which must itself be absolute.
    let base = absolute(cwd?, None)?;
    let (bp, brest) = split_prefix(&base)?;
    if p.starts_with('\\') {
        return normal(bp, &p); // root-relative: the cwd's drive or share
    }
    if let Some((drive, tail)) = drive_relative(&p) {
        if !bp.eq_ignore_ascii_case(drive) {
            return normal(drive, tail); // another drive's current folder is not known: its root
        }
        return normal(bp, &format!("{brest}\\{tail}"));
    }
    normal(bp, &format!("{brest}\\{p}"))
}

/// `prefix` (a drive `C:` or a share `\\server\share`) and the components in `rest`, resolved.
fn normal(prefix: &str, rest: &str) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    for c in rest.split('\\') {
        match c {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            _ => {
                let c = c.trim_end_matches(['.', ' ']);
                if !c.is_empty() {
                    parts.push(c);
                }
            }
        }
    }
    let mut out = String::with_capacity(prefix.len() + rest.len() + 1);
    out.push_str(prefix);
    for c in parts {
        out.push('\\');
        out.push_str(c);
    }
    if out.len() == prefix.len() {
        out.push('\\'); // the drive's or share's root itself
    }
    (out.len() <= PATH_MAX).then_some(out)
}

/// `p` `\`-separated, its `\\?\` or `\\.\` form undone: `\\?\C:\x` is `C:\x`, `\\?\UNC\server\share`
/// is `\\server\share`.
fn plain(p: &str) -> String {
    let q = p.replace('/', "\\");
    for pre in ["\\\\?\\UNC\\", "\\\\.\\UNC\\"] {
        // `get`: the byte there can be inside a character (`C:\projé\a.rs`; found 2026-12-29).
        if let (Some(head), Some(rest)) = (q.get(..pre.len()), q.get(pre.len()..))
            && head.eq_ignore_ascii_case(pre)
        {
            return format!("\\\\{rest}");
        }
    }
    match q.strip_prefix("\\\\?\\").or_else(|| q.strip_prefix("\\\\.\\")) {
        Some(r) => r.to_owned(),
        None => q,
    }
}

/// The absolute prefix of `p` ([`plain`]) and what follows it: `C:` for `C:\…`, `\\server\share` for
/// a share. `None` for a path that is not absolute.
fn split_prefix(p: &str) -> Option<(&str, &str)> {
    let b = p.as_bytes();
    if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b.len() == 2 || b[2] == b'\\') {
        return Some((&p[..2], &p[2..]));
    }
    let r = p.strip_prefix("\\\\")?;
    let (s, rest) = share(r)?;
    Some((&p[..2 + s.len()], rest))
}

/// `server\share` and what follows it, from the text after a leading `\\`.
fn share(r: &str) -> Option<(&str, &str)> {
    let mut it = r.match_indices('\\');
    let first = it.next().map_or(r.len(), |(i, _)| i);
    if first == 0 || first == r.len() {
        return None; // no server, or no share
    }
    let second = it.next().map_or(r.len(), |(i, _)| i);
    if second == first + 1 {
        return None; // an empty share name
    }
    Some((&r[..second], &r[second..]))
}

/// `D:x` (a drive with no `\` after it): the drive and the rest.
fn drive_relative(p: &str) -> Option<(&str, &str)> {
    let b = p.as_bytes();
    (b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && b.get(2) != Some(&b'\\')).then(|| (&p[..2], &p[2..]))
}

/// `s` folded for comparison as NTFS compares names: each character upper-cased when its upper
/// case is one character (ordinal, culture-free), else kept.
pub fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    out.extend(s.chars().map(fold_char));
    out
}

/// One character folded as [`fold`] folds it.
pub fn fold_char(c: char) -> char {
    if c.is_ascii() {
        return c.to_ascii_uppercase();
    }
    let mut up = c.to_uppercase();
    match (up.next(), up.next()) {
        (Some(u), None) => u,
        _ => c,
    }
}

/// A file's key: its absolute path as spelled ([`absolute`]) and as compared ([`fold`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathKey {
    pub shown: String,
    pub folded: String,
}

impl PathKey {
    /// The key of `path` (relative ones against `cwd`), or `None` (see [`absolute`]).
    pub fn new(path: &str, cwd: Option<&str>) -> Option<Self> {
        let shown = absolute(path, cwd)?;
        let folded = fold(&shown);
        Some(Self { shown, folded })
    }
}

/// Whether `folded` is `root` or inside it (both [`fold`]ed).
pub fn inside(folded: &str, root: &str) -> bool {
    let root = root.trim_end_matches('\\');
    folded.len() >= root.len() && folded.as_bytes()[..root.len()] == *root.as_bytes() && (folded.len() == root.len() || folded.as_bytes()[root.len()] == b'\\')
}

/// What follows `root` (and its `\`) in `full`, a path inside it ([`inside`] of their folds):
/// split by characters, as folding keeps their number.
pub fn rel_to<'a>(full: &'a str, root: &str) -> &'a str {
    let n = root.trim_end_matches('\\').chars().count() + 1;
    full.char_indices().nth(n).map_or("", |(i, _)| &full[i..])
}

/// The known worktree roots (from the repo watcher's places), each with its repository (its common
/// git folder): which one holds a file.
#[derive(Debug, Clone, Default)]
pub struct Roots {
    list: Vec<Root>,
}

/// A worktree's root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Root {
    /// As spelled (git's own spelling, `\`-separated, no trailing `\`).
    pub shown: String,
    pub folded: String,
    /// Its repository: the common git folder, folded. Two worktrees of one repository share it.
    pub repo: String,
}

impl Roots {
    /// Adds the worktree at `root` of the repository whose common git folder is `common` (both as
    /// git prints them). Its index, and whether it was new.
    pub fn add(&mut self, root: &str, common: &str) -> (usize, bool) {
        let shown = absolute(root, None).unwrap_or_else(|| root.replace('/', "\\"));
        let shown = shown.trim_end_matches('\\').to_owned();
        let folded = fold(&shown);
        let repo = fold(absolute(common, None).as_deref().unwrap_or(common).trim_end_matches('\\'));
        if let Some(i) = self.list.iter().position(|r| r.folded == folded) {
            let changed = self.list[i].repo != repo;
            self.list[i].repo = repo;
            return (i, changed);
        }
        self.list.push(Root { shown, folded, repo });
        (self.list.len() - 1, true)
    }

    /// The innermost root that holds `folded` (a folded absolute path), if any.
    pub fn locate(&self, folded: &str) -> Option<usize> {
        self.list.iter().enumerate().filter(|(_, r)| inside(folded, &r.folded)).max_by_key(|(_, r)| r.folded.len()).map(|(i, _)| i)
    }

    pub fn get(&self, i: usize) -> Option<&Root> {
        self.list.get(i)
    }

    pub fn len(&self) -> usize {
        self.list.len()
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// The index of the root spelled `root` (any case or separator), if known.
    pub fn find(&self, root: &str) -> Option<usize> {
        let f = fold(absolute(root, None).as_deref().unwrap_or(root).trim_end_matches('\\'));
        self.list.iter().position(|r| r.folded == f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(p: &str) -> String {
        PathKey::new(p, None).unwrap().folded
    }

    /// CR4's own example: one file, three spellings.
    #[test]
    fn one_file_spelled_three_ways_is_one_key() {
        let k = key(r"C:\Repo\src\A.rs");
        assert_eq!(k, r"C:\REPO\SRC\A.RS");
        assert_eq!(key("c:/repo/src/a.rs"), k);
        assert_eq!(key(r"\\?\C:\Repo\src\..\src\A.rs"), k);
        assert_eq!(key(r"C:\Repo\.\src\\A.rs"), k);
        assert_eq!(key(r"C:\Repo\src\A.rs. "), k, "Win32 drops a name's trailing dots and spaces");
        // A different file: never the same key.
        assert_ne!(key(r"C:\Repo\src\B.rs"), k);
        assert_ne!(key(r"C:\Repo\src\A.rs2"), k);
        assert_ne!(key(r"D:\Repo\src\A.rs"), k);
        assert_ne!(key(r"C:\Repo\src\A\rs"), k);
    }

    /// 2026-12-29, must fail: a character across the 8th byte ended the thread every tab's watch is on.
    #[test]
    fn a_character_anywhere_in_a_path_is_no_trouble() {
        assert_eq!(key(r"C:\projé\a.rs"), r"C:\PROJÉ\A.RS");
        for n in 0..12 {
            for c in ["é", "語", "😀"] {
                let p = format!(r"C:\{}{c}\a.rs", "x".repeat(n));
                assert_eq!(absolute(&p, None).unwrap(), p);
                assert_eq!(absolute(&format!(r"\\?\{p}"), None).unwrap(), p);
            }
        }
        assert_eq!(absolute(r"\\?\UNC\sérver\share\é", None).unwrap(), r"\\sérver\share\é");
    }

    /// Folding is NTFS's: one character to one, culture-free; `ß` has no one-character upper case.
    #[test]
    fn folding_is_ordinal_upper_case_one_to_one() {
        assert_eq!(fold("ä.rs"), "Ä.RS");
        assert_eq!(fold("straße"), "STRAßE");
        assert_eq!(fold("ǅ"), "Ǆ");
        assert_ne!(fold("a.rs"), fold("b.rs"));
    }

    #[test]
    fn a_relative_path_is_resolved_against_the_records_cwd() {
        let cwd = Some(r"C:\Repo\.claude\worktrees\wt1");
        assert_eq!(absolute("notes.txt", cwd).unwrap(), r"C:\Repo\.claude\worktrees\wt1\notes.txt");
        assert_eq!(absolute(r"..\..\..\src\a.rs", cwd).unwrap(), r"C:\Repo\src\a.rs");
        assert_eq!(absolute("src/./b.rs", cwd).unwrap(), r"C:\Repo\.claude\worktrees\wt1\src\b.rs");
        assert_eq!(absolute(r"\Windows\x", cwd).unwrap(), r"C:\Windows\x", "root-relative: the cwd's drive");
        assert_eq!(absolute("C:x.rs", cwd).unwrap(), r"C:\Repo\.claude\worktrees\wt1\x.rs", "the cwd's own drive");
        assert_eq!(absolute("D:x.rs", cwd).unwrap(), r"D:\x.rs", "another drive's current folder is not known");
        // No cwd, or a relative one: nothing to resolve against.
        assert_eq!(absolute("notes.txt", None), None);
        assert_eq!(absolute("notes.txt", Some("rel")), None);
        assert_eq!(absolute("", cwd), None);
        assert_eq!(absolute(&"a".repeat(PATH_MAX + 1), cwd), None);
    }

    /// `..` never climbs above the drive or the share.
    #[test]
    fn dot_dot_stops_at_the_root() {
        assert_eq!(absolute(r"C:\..\..\a.rs", None).unwrap(), r"C:\a.rs");
        assert_eq!(absolute(r"C:\a\..", None).unwrap(), r"C:\");
        assert_eq!(absolute(r"\\server\share\..\x", None).unwrap(), r"\\server\share\x");
        assert_eq!(absolute(r"\\?\UNC\server\share\x\..\y", None).unwrap(), r"\\server\share\y");
        assert_eq!(absolute(r"\\.\C:\a.rs", None).unwrap(), r"C:\a.rs");
        assert_eq!(key(r"\\SERVER\Share\Y"), PathKey::new(r"\\?\UNC\server\share\x\..\y", None).unwrap().folded);
        assert_eq!(absolute(r"\\server", None), None, "no share");
        assert_eq!(absolute(r"\\server\\x", None), None, "an empty share");
    }

    /// A file in a linked worktree inside a main checkout belongs to the linked worktree; one in no
    /// known worktree belongs to none (and is still keyed by its full path).
    #[test]
    fn a_file_belongs_to_the_innermost_worktree() {
        let mut roots = Roots::default();
        let (main, _) = roots.add("C:/Repo", "C:/Repo/.git");
        let (wt, new) = roots.add("C:/Repo/.claude/worktrees/kaava-s03", "C:/Repo/.git");
        assert!(new);
        assert_eq!(roots.add(r"c:\repo\", "C:/Repo/.git"), (main, false), "the same root, spelled another way");
        assert_eq!(roots.locate(&key(r"C:\Repo\src\a.rs")), Some(main));
        assert_eq!(roots.locate(&key(r"C:\Repo\.claude\worktrees\kaava-s03\src\a.rs")), Some(wt));
        assert_eq!(roots.locate(&key(r"C:\Repo\.claude\worktrees\kaava-s03")), Some(wt));
        assert_eq!(roots.locate(&key(r"C:\Repo\.claude\worktrees\kaava-s03x\a.rs")), Some(main), "a name that only starts the same");
        assert_eq!(roots.locate(&key(r"C:\Repository\a.rs")), None);
        assert_eq!(roots.locate(&key(r"C:\Users\me\notes.txt")), None);
        assert_eq!(roots.get(main).unwrap().repo, roots.get(wt).unwrap().repo, "one repository");
        assert_eq!(roots.find(r"C:\REPO"), Some(main));
    }
}
