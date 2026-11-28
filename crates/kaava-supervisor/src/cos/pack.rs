//! The context pack (the Chief of Staff plan, §2.5a): `<folder>/context/<section>.md`, each starting
//! with `<!-- kaava-pack rev=<commit> at=<date> -->`, each claim a list line citing a file (and a
//! line) or a commit. Kaava reads it, counts its claims and the files they cite, and marks a section
//! **stale** when a file it cites changed since its `rev` (one `diff-tree --name-only` per pack rev
//! and HEAD: [`Freshen`], CS7). Citations are parsed once per section change.

use std::collections::{BTreeSet, HashMap};

use kaava_ipc::cos::{Freshness, PackSection};

/// The most cited files shown stale per section.
pub const STALE_SHOWN: usize = 20;

/// One section file, parsed (its citations kept for the freshness check).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Section {
    pub name: String,
    pub rev: Option<String>,
    pub at: Option<String>,
    pub claims: u32,
    /// Distinct files its claims cite, `/`-separated, as written.
    pub cited: BTreeSet<String>,
}

/// The marker's `rev` and `at`, from the file's first non-empty line.
fn marker(text: &str) -> (Option<String>, Option<String>) {
    let Some(first) = text.lines().map(str::trim).find(|l| !l.is_empty()) else { return (None, None) };
    let Some(body) = first.strip_prefix("<!--").and_then(|b| b.strip_suffix("-->")).map(str::trim).and_then(|b| b.strip_prefix("kaava-pack")) else { return (None, None) };
    let mut rev = None;
    let mut at = None;
    for part in body.split_whitespace() {
        if let Some(v) = part.strip_prefix("rev=") {
            rev = Some(v).filter(|v| crate::git::plain_ref(v)).map(str::to_owned);
        } else if let Some(v) = part.strip_prefix("at=") {
            at = Some(v.chars().take(32).collect());
        }
    }
    (rev, at)
}

/// A token that cites a file: a relative path with a `/` or an extension, plain characters only,
/// optionally `:line` (or `:line-line`) after it. Its path, or none.
pub fn cited_file(token: &str) -> Option<String> {
    let punct = |c: char| matches!(c, '`' | '(' | ')' | '[' | ']' | ',' | ';' | '"' | '\'' | '<' | '>' | '—' | '–');
    let t = token.trim_start_matches(punct).trim_end_matches(|c: char| punct(c) || c == '.');
    let path = match t.split_once(':') {
        Some((p, line)) if !line.is_empty() && line.bytes().all(|b| b.is_ascii_digit() || b == b'-') => p,
        Some(_) => return None,
        None => t,
    };
    let path = path.trim_start_matches("./");
    let last = path.rsplit('/').next()?;
    let has_ext = last.rsplit_once('.').is_some_and(|(stem, ext)| !stem.is_empty() && !ext.is_empty() && ext.len() <= 8 && ext.as_bytes()[0].is_ascii_alphabetic() && ext.bytes().all(|b| b.is_ascii_alphanumeric()));
    (has_ext && crate::git::plain_path(path)).then(|| path.to_owned())
}

/// Section `name`'s text, parsed.
pub fn parse(name: &str, text: &str) -> Section {
    let (rev, at) = marker(text);
    let mut s = Section { name: name.to_owned(), rev, at, ..Section::default() };
    for line in text.lines().map(str::trim_start).filter(|l| l.starts_with("- ") || l.starts_with("* ")) {
        s.claims += 1;
        for tok in line[2..].split_whitespace() {
            if let Some(f) = cited_file(tok) {
                s.cited.insert(f);
            }
        }
    }
    s
}

/// The files changed between two commits, by (from, to): one read per pair, ever (CS7).
#[derive(Debug, Default)]
pub struct Freshen {
    changed: HashMap<(String, String), Option<BTreeSet<String>>>,
    /// `diff-tree` reads made (the test's counter).
    pub reads: u64,
}

impl Freshen {
    /// Section `s`'s wire form, against `head` (the integration worktree's HEAD): stale where a
    /// cited file is among the files `diff` says changed since its `rev`.
    pub fn section(&mut self, s: &Section, head: Option<&str>, diff: &mut dyn FnMut(&str, &str) -> Option<Vec<String>>) -> PackSection {
        let mut out = PackSection { name: s.name.clone(), rev: s.rev.clone(), at: s.at.clone(), claims: s.claims, cited: s.cited.len() as u32, freshness: Freshness::Unchecked, stale_files: vec![], stale: 0 };
        let (Some(rev), Some(head)) = (s.rev.as_deref(), head) else { return out };
        let key = (rev.to_owned(), head.to_owned());
        if !self.changed.contains_key(&key) {
            if self.changed.len() >= 64 {
                self.changed.clear();
            }
            self.reads += 1;
            let got = if rev == head { Some(BTreeSet::new()) } else { diff(rev, head).map(|v| v.into_iter().collect()) };
            self.changed.insert(key.clone(), got);
        }
        let Some(Some(changed)) = self.changed.get(&key) else { return out };
        let stale: Vec<&String> = s.cited.iter().filter(|f| changed.contains(*f)).collect();
        out.stale = stale.len() as u32;
        out.stale_files = stale.into_iter().take(STALE_SHOWN).cloned().collect();
        out.freshness = if out.stale == 0 { Freshness::Fresh } else { Freshness::Stale };
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECTION: &str = "<!-- kaava-pack rev=a1b2c3d at=2026-11-28 -->\n# Interfaces\n\
        - (2026-11-28, a1b2c3d) `PlanTask` carries the v2 fields. — crates/kaava-ipc/src/plan.rs:136\n\
        - (2026-11-28) The reader is pure (src/build_plan.rs:88-122).\n\
        - (2026-11-28) Not a file: v2.0, https://example.com/x.rs, a:b, ../up.rs\n\
        Prose src/ignored.rs is no claim.\n";

    #[test]
    fn a_section_is_its_marker_claims_and_citations() {
        let s = parse("interfaces", SECTION);
        assert_eq!((s.rev.as_deref(), s.at.as_deref(), s.claims), (Some("a1b2c3d"), Some("2026-11-28"), 3));
        assert_eq!(s.cited.iter().map(String::as_str).collect::<Vec<_>>(), ["crates/kaava-ipc/src/plan.rs", "src/build_plan.rs"]);
        assert_eq!(parse("x", "# no marker\n- a\n").rev, None);
        assert_eq!(parse("x", "<!-- kaava-pack rev=--output=x at=1 -->\n").rev, None, "an option is no rev");
    }

    /// CS7: one diff per (rev, HEAD), however many sections and reads; stale names the cited files.
    #[test]
    fn freshness_reads_git_once_per_rev_and_head() {
        let s = parse("interfaces", SECTION);
        let t = parse("commands", "<!-- kaava-pack rev=a1b2c3d at=2026-11-28 -->\n- `cargo test` — Cargo.toml\n");
        let mut f = Freshen::default();
        let calls = std::cell::Cell::new(0);
        let mut diff = |from: &str, to: &str| {
            calls.set(calls.get() + 1);
            assert_eq!((from, to), ("a1b2c3d", "ffff000"));
            Some(vec!["src/build_plan.rs".to_owned(), "README.md".to_owned()])
        };
        for _ in 0..3 {
            let a = f.section(&s, Some("ffff000"), &mut diff);
            assert_eq!((a.freshness, a.stale, a.stale_files.as_slice()), (Freshness::Stale, 1, &["src/build_plan.rs".to_owned()][..]));
            assert_eq!(f.section(&t, Some("ffff000"), &mut diff).freshness, Freshness::Fresh);
        }
        assert_eq!((calls.get(), f.reads), (1, 1));
        assert_eq!(f.section(&s, None, &mut diff).freshness, Freshness::Unchecked, "no HEAD");
        assert_eq!(f.section(&parse("p", "- a\n"), Some("ffff000"), &mut diff).freshness, Freshness::Unchecked, "no rev");
        assert_eq!(f.section(&s, Some("a1b2c3d"), &mut diff).freshness, Freshness::Fresh, "HEAD is the rev: nothing changed, no read");
        assert_eq!(calls.get(), 1);
        let mut none = |_: &str, _: &str| None;
        assert_eq!(Freshen::default().section(&s, Some("eeee111"), &mut none).freshness, Freshness::Unchecked, "git couldn't say");
    }
}
