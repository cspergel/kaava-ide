//! The project log's mechanical lint (the Chief of Staff plan, §2.5): counts over
//! `<folder>/log/`, read-only, never fixed by Kaava. A claim is a list line (`- …`) of a page; the
//! index (`index.md`) lists pages as `- [Title](page.md) — date`.

use std::path::Path;

use kaava_ipc::cos::LogLint;

/// The most pages read, and the largest one (bytes); the rest are counted as pages, not linted.
pub const PAGES_MAX: usize = 200;
pub const PAGE_MAX: u64 = 256 << 10;

/// The `.md` file names directly in `dir` (lower case kept as written), sorted.
pub fn md_names(dir: &Path) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(dir)
        .map(|rd| rd.filter_map(Result::ok).filter(|e| e.file_type().is_ok_and(|t| t.is_file())).filter_map(|e| e.file_name().into_string().ok()).filter(|n| n.to_ascii_lowercase().ends_with(".md")).collect())
        .unwrap_or_default();
    out.sort();
    out
}

/// A file's text, if it is at most `max` bytes.
pub fn small_text(p: &Path, max: u64) -> Option<String> {
    let meta = std::fs::metadata(p).ok()?;
    if meta.len() > max {
        return None;
    }
    let bytes = std::fs::read(p).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// Whether `s` holds a date `YYYY-MM-DD`.
pub fn dated(s: &str) -> bool {
    let b = s.as_bytes();
    b.windows(10).any(|w| w[..4].iter().all(u8::is_ascii_digit) && w[4] == b'-' && w[5..7].iter().all(u8::is_ascii_digit) && w[7] == b'-' && w[8..].iter().all(u8::is_ascii_digit))
}

/// The page links of an index's list lines: `[…](page.md)` targets, plain names only.
fn index_links(index: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in index.lines().map(str::trim_start).filter(|l| l.starts_with("- ") || l.starts_with("* ")) {
        let mut rest = line;
        while let Some(i) = rest.find("](") {
            let after = &rest[i + 2..];
            let Some(end) = after.find(')') else { break };
            let target = after[..end].trim().split('#').next().unwrap_or_default();
            if target.to_ascii_lowercase().ends_with(".md") && !target.contains("://") {
                out.push(target.trim_start_matches("./").to_owned());
            }
            rest = &after[end..];
        }
    }
    out
}

/// Whether `claim` says "currently" or "now" as a word (present tense in a dated claim).
fn present(claim: &str) -> bool {
    claim.split(|c: char| !c.is_alphanumeric()).any(|w| w.eq_ignore_ascii_case("currently") || w.eq_ignore_ascii_case("now"))
}

/// The lint of `log` (the log folder). Nothing there: all zero.
pub fn lint(log: &Path) -> LogLint {
    let mut out = LogLint::default();
    let names = md_names(log);
    let index = names.iter().find(|n| n.eq_ignore_ascii_case("index.md")).cloned();
    let pages: Vec<&String> = names.iter().filter(|n| Some(*n) != index.as_ref()).collect();
    out.pages = pages.len() as u32;
    out.retros = md_names(&log.join("retros")).len() as u32;
    let links = index.as_ref().and_then(|i| small_text(&log.join(i), PAGE_MAX)).map(|t| index_links(&t)).unwrap_or_default();
    out.index = index.is_some();
    if index.is_some() {
        let listed = |p: &str| links.iter().any(|l| l.eq_ignore_ascii_case(p));
        out.orphans = pages.iter().filter(|p| !listed(p)).count() as u32;
        out.dangling = links.iter().filter(|l| l.contains(['/', '\\']) || !names.iter().any(|n| n.eq_ignore_ascii_case(l))).count() as u32;
    } else {
        out.orphans = pages.len() as u32;
    }
    for p in pages.into_iter().take(PAGES_MAX) {
        let Some(text) = small_text(&log.join(p), PAGE_MAX) else { continue };
        for line in text.lines().map(str::trim_start).filter(|l| l.starts_with("- ") || l.starts_with("* ")) {
            let claim = &line[2..];
            if !dated(claim) {
                out.undated += 1;
            }
            if claim.contains("~~") && !(claim.to_ascii_lowercase().contains("superseded") && claim.contains("](")) {
                out.unlinked_strikes += 1;
            }
            // Present tense in what is still claimed (a struck-through part is history).
            let live: String = claim.split("~~").step_by(2).collect();
            if present(&live) {
                out.present_tense += 1;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lint_counts_and_never_fixes() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path();
        std::fs::write(log.join("index.md"), "# Log\n- [Cache design](cache.md) — 2026-11-28\n- [Gone](gone.md) — 2026-11-28\n").unwrap();
        let cache = "# Cache\n\
            - (2026-11-28, a1b2c3d) The cache is keyed by URL. — src/cache.rs:40\n\
            - The cache is currently in memory.\n\
            - ~~(2026-11-27) Pages are kept a day.~~ superseded 2026-11-28 → [later](cache.md#ttl)\n\
            - ~~(2026-11-27) Pages are kept forever.~~\n\
            - (2026-11-28) It is now on disk.\n\
            Prose with now in it is no claim.\n";
        std::fs::write(log.join("cache.md"), cache).unwrap();
        std::fs::write(log.join("orphan.md"), "- (2026-11-28) a claim\n").unwrap();
        std::fs::create_dir(log.join("retros")).unwrap();
        std::fs::write(log.join("retros").join("2026-11-28-tests.md"), "x").unwrap();
        let before = std::fs::read(log.join("cache.md")).unwrap();
        let l = lint(log);
        assert_eq!(l, LogLint { index: true, pages: 2, undated: 1, orphans: 1, dangling: 1, unlinked_strikes: 1, present_tense: 2, retros: 1 });
        assert_eq!(std::fs::read(log.join("cache.md")).unwrap(), before, "read only");
        assert_eq!(lint(&log.join("nothing")), LogLint::default());
    }

    #[test]
    fn a_date_is_four_two_two_digits() {
        assert!(dated("(2026-11-28, a1b2c3d)") && !dated("2026-1-28") && !dated("no date") && !dated("20261128"));
    }
}
