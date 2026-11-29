//! A goal's spec revisions (docs/plans/2026-11-29-change-requests-and-mockups.md, §3.2; CM-A2):
//! `spec.md`'s front matter (`rev`, `at`, `change`; a spec without it is rev 1), its frozen copies
//! `spec-revs/rev-<k>.md`, the revisions missing from the numbering, and a frozen file that changed
//! after Kaava first saw it. Read-only, quiet counts, never fixed.
//!
//! **Small reads** (CM6): a frozen file is hashed once per size and modification time (the
//! [`Frozen`] cache); its first hash is Kaava's record (`state.db` `spec_revs`: hashes only), so an
//! edit after it is flagged across restarts.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::SystemTime,
};

use kaava_ipc::cos::{FrozenRev, SpecRev};
use sha2::{Digest, Sha256};

/// The most frozen revisions read per goal.
pub const FROZEN_MAX: usize = 64;
/// The largest frozen file hashed (bytes); a larger one is listed, not hashed.
pub const FROZEN_HASH_MAX: u64 = 4 << 20;

/// A Markdown file's front matter (between `---` lines at its very top): its `key: value` lines,
/// keys lower-cased, values trimmed and unquoted. None when the file has none, or it never closes.
pub fn front_matter(text: &str) -> Option<Vec<(String, String)>> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut lines = text.lines();
    if lines.next()?.trim_end() != "---" {
        return None;
    }
    let mut out = Vec::new();
    for l in lines.take(200) {
        if l.trim_end() == "---" {
            return Some(out);
        }
        if let Some((k, v)) = l.split_once(':') {
            let k = k.trim();
            if !k.is_empty() && !k.contains(' ') && !l.starts_with([' ', '\t']) {
                out.push((k.to_ascii_lowercase(), v.trim().trim_matches(['"', '\'']).to_owned()));
            }
        }
    }
    None
}

/// The value of `key` in a front matter.
pub fn get<'a>(fm: &'a [(String, String)], key: &str) -> Option<&'a str> {
    fm.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str()).filter(|v| !v.is_empty())
}

/// A revision number: a whole number from 1.
pub fn rev_word(s: &str) -> Option<u32> {
    s.trim().parse::<u32>().ok().filter(|n| *n >= 1)
}

/// `rev-<k>.md` (any case) → `k`.
fn frozen_rev(name: &str) -> Option<u32> {
    let l = name.to_ascii_lowercase();
    rev_word(l.strip_prefix("rev-")?.strip_suffix(".md")?)
}

/// The frozen files' hashes Kaava keeps between builds: per file, its size and time and its hash.
#[derive(Default)]
pub struct Frozen {
    files: HashMap<PathBuf, (Option<SystemTime>, u64, Option<String>)>,
    /// Frozen files hashed (CM6's counter).
    pub hashes: u64,
}

impl Frozen {
    /// `p`'s sha256 (hex), read again only when its size or time changed; none when it is larger
    /// than [`FROZEN_HASH_MAX`] or can't be read.
    fn hash(&mut self, p: &Path) -> Option<String> {
        let meta = std::fs::metadata(p).ok()?;
        let (mtime, len) = (meta.modified().ok(), meta.len());
        if let Some((t, l, h)) = self.files.get(p)
            && *t == mtime
            && *l == len
        {
            return h.clone();
        }
        let h = (len <= FROZEN_HASH_MAX).then(|| std::fs::read(p).ok()).flatten().map(|b| hex(&Sha256::digest(&b)));
        self.hashes += 1;
        if self.files.len() >= 1024 {
            self.files.clear();
        }
        self.files.insert(p.to_path_buf(), (mtime, len, h.clone()));
        h
    }
}

/// Bytes as lower-case hex.
pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// One goal's [`SpecRev`]: `spec` is `spec.md`'s text (none: no spec, no revision), `dir` the
/// goal's folder, `rel` it relative to the project. `known` holds Kaava's first hashes of this
/// goal's frozen files, by revision; each frozen file seen for the first time is pushed to `seen`
/// (to be recorded).
pub fn read(spec: Option<&str>, dir: &Path, rel: &str, known: &[(u32, String)], frozen: &mut Frozen, seen: &mut Vec<(u32, String)>) -> Option<SpecRev> {
    let spec = spec?;
    let fm = front_matter(spec).unwrap_or_default();
    let rev = get(&fm, "rev").and_then(rev_word).unwrap_or(1);
    let mut out = SpecRev { rev, at: get(&fm, "at").map(str::to_owned), change: get(&fm, "change").filter(|c| crate::build_plan::change_id(c)).map(str::to_owned), frozen: vec![], gaps: vec![] };
    let revs = dir.join("spec-revs");
    let mut files: Vec<(u32, String)> = super::names(&revs, ".md").into_iter().filter_map(|n| Some((frozen_rev(&n)?, n))).collect();
    files.sort_by_key(|(k, _)| *k);
    files.dedup_by_key(|(k, _)| *k);
    for (k, n) in files.into_iter().take(FROZEN_MAX) {
        let edited = match frozen.hash(&revs.join(&n)) {
            Some(h) => match known.iter().find(|(r, _)| *r == k) {
                Some((_, first)) => *first != h,
                None => {
                    seen.push((k, h));
                    false
                }
            },
            None => false,
        };
        out.frozen.push(FrozenRev { rev: k, path: format!("{rel}/spec-revs/{n}"), edited });
    }
    out.gaps = (1..rev).filter(|k| !out.frozen.iter().any(|f| f.rev == *k)).take(FROZEN_MAX).collect();
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(p: &Path, text: &str) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    /// §3.2: front matter read as written; none is rev 1; a front matter that never closes is
    /// none; an indented or spaced key is no key.
    #[test]
    fn the_front_matter_is_read_as_written() {
        let fm = front_matter("---\nrev: 2\nat: 2026-11-29\nchange: \"C1\"\n  nested: x\nbad key: y\n---\n# Spec\n").unwrap();
        assert_eq!((get(&fm, "rev"), get(&fm, "at"), get(&fm, "change"), get(&fm, "nested"), get(&fm, "bad key")), (Some("2"), Some("2026-11-29"), Some("C1"), None, None));
        assert!(front_matter("# Spec\n---\nrev: 2\n---\n").is_none() && front_matter("---\nrev: 2\n").is_none());
        assert_eq!(front_matter("\u{feff}---\r\nrev: 3\r\n---\r\n").map(|f| get(&f, "rev").map(str::to_owned)), Some(Some("3".into())));
        assert!(rev_word("0").is_none() && rev_word("-1").is_none() && rev_word("2.0").is_none() && rev_word("x").is_none());
    }

    /// §3.2's checks: the numbering's gaps (a revision below the current with no frozen file),
    /// each frozen file listed with its path, and one edited after Kaava first saw it flagged.
    /// Hashes only once per size and time (CM6); a new file is pushed to be recorded.
    #[test]
    fn gaps_and_edited_frozen_files_are_flagged() {
        let d = tempfile::tempdir().unwrap();
        let g = d.path().join("g");
        write(&g.join("spec-revs").join("rev-1.md"), "# rev 1\n");
        write(&g.join("spec-revs").join("rev-3.md"), "# rev 3\n");
        write(&g.join("spec-revs").join("notes.md"), "not a revision\n");
        let spec = "---\nrev: 4\nchange: C2\n---\n";
        let (mut fz, mut seen) = (Frozen::default(), Vec::new());
        let s = read(Some(spec), &g, "docs/cos/g", &[], &mut fz, &mut seen).unwrap();
        assert_eq!((s.rev, s.change.as_deref(), s.gaps.as_slice()), (4, Some("C2"), &[2][..]));
        assert_eq!(s.frozen.iter().map(|f| (f.rev, f.path.as_str(), f.edited)).collect::<Vec<_>>(), [(1, "docs/cos/g/spec-revs/rev-1.md", false), (3, "docs/cos/g/spec-revs/rev-3.md", false)]);
        assert_eq!((seen.len(), fz.hashes), (2, 2));
        // Again with what was recorded: nothing new, nothing hashed again.
        let known = seen.clone();
        let mut again = Vec::new();
        let s = read(Some(spec), &g, "docs/cos/g", &known, &mut fz, &mut again).unwrap();
        assert!(again.is_empty() && fz.hashes == 2 && s.frozen.iter().all(|f| !f.edited));
        // rev-1 edited after it was frozen: flagged, never fixed.
        write(&g.join("spec-revs").join("rev-1.md"), "# rev 1, edited\n");
        let s = read(Some(spec), &g, "docs/cos/g", &known, &mut fz, &mut again).unwrap();
        assert_eq!(s.frozen.iter().map(|f| f.edited).collect::<Vec<_>>(), [true, false]);
        assert_eq!(std::fs::read_to_string(g.join("spec-revs").join("rev-1.md")).unwrap(), "# rev 1, edited\n", "never fixed");
        // No front matter: rev 1, no gaps; no spec: none.
        let s = read(Some("# Spec\n"), &d.path().join("h"), "docs/cos/h", &[], &mut fz, &mut again).unwrap();
        assert_eq!((s.rev, s.gaps.len(), s.frozen.len(), s.change), (1, 0, 0, None));
        assert!(read(None, &g, "docs/cos/g", &[], &mut fz, &mut again).is_none());
        // A change that is no `C<n>` is no change.
        assert_eq!(read(Some("---\nchange: soon\n---\n"), &g, "x", &[], &mut fz, &mut again).unwrap().change, None);
    }
}
