//! The runners' own summary lines, read from the tail of a run's output (the Spy plan, Task 11).
//! Counts only where the runner prints them; nothing is guessed from line counts.

/// What a test run's summary lines say, summed over the lines found (cargo prints one per test
/// binary, dotnet one per project).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Tests {
    pub passed: Option<u32>,
    pub failed: Option<u32>,
    pub total: Option<u32>,
    /// `Some(false)`: a line says something failed; `Some(true)`: summary lines were found and
    /// none says so; `None`: no summary line.
    pub ok: Option<bool>,
}

/// One summary line's counts: `total` only where the runner prints it.
#[derive(Debug, Clone, Copy)]
struct Line {
    passed: u32,
    failed: u32,
    total: Option<u32>,
    /// The line itself says it failed (cargo's `FAILED`), whatever its counts.
    failed_word: bool,
}

/// The test summary lines in `text`: cargo's `test result:`, nextest's `Summary […] N tests run:`,
/// vitest's `Tests  N failed | M passed (T)`, jest's `Tests: …, T total`, pytest's `N failed, M
/// passed in 0.4s`, dotnet's `Passed!  - Failed: …` and `Test summary: total: …`, bun's `N pass` /
/// `N fail` under `Ran N tests`, node's `# pass N` … after its `# tests N`, unittest's `OK` / `FAILED (…)`
/// under its `Ran N tests in`, deno's `ok | N passed | N failed`, and go's per-package `ok` / `FAIL` (no
/// counts).
pub fn tests(text: &str) -> Tests {
    let text = strip_ansi(text);
    let mut lines: Vec<Line> = Vec::new();
    let (mut go_ok, mut go_fail) = (false, false);
    let (mut bun_pass, mut bun_fail, mut bun_ran) = (None, None, None);
    let (mut node, mut python) = (None, None);
    for raw in text.lines() {
        let l = raw.trim();
        if let Some(line) = cargo(l).or_else(|| nextest(l)).or_else(|| vitest(l)).or_else(|| jest(l)).or_else(|| pytest(l)).or_else(|| dotnet(l)).or_else(|| deno(l)).or_else(|| unittest(l, &mut python)) {
            lines.push(line);
        } else if let Some((word, n)) = noded(l) {
            match (word, node.as_mut()) {
                ("tests", _) => lines.extend(node.replace(Node { total: n, ..Node::default() }).and_then(Node::line)),
                ("pass", Some(c)) => c.passed = Some(n),
                ("fail", Some(c)) => c.failed = Some(n),
                ("cancelled", Some(c)) => c.cancelled = n,
                _ => {}
            }
        } else if l.starts_with("--- FAIL:") || l == "FAIL" || l.starts_with("FAIL\t") {
            go_fail = true;
        } else if raw.starts_with("ok  \t") || raw.starts_with("ok \t") {
            go_ok = true;
        } else if let Some(n) = l.strip_suffix(" pass").and_then(num) {
            bun_pass = Some(n);
        } else if let Some(n) = l.strip_suffix(" fail").and_then(num) {
            bun_fail = Some(n);
        } else if let Some(r) = l.strip_prefix("Ran ") {
            bun_ran = r.split_once(" test").and_then(|(n, _)| num(n));
        }
    }
    lines.extend(node.and_then(Node::line));
    // bun's lines count only under its own "Ran N tests across" line.
    if let (Some(total), Some(passed)) = (bun_ran, bun_pass) {
        lines.push(Line { passed, failed: bun_fail.unwrap_or(0), total: Some(total), failed_word: false });
    }
    let mut out = Tests::default();
    if !lines.is_empty() {
        out.passed = Some(lines.iter().fold(0u32, |a, l| a.saturating_add(l.passed)));
        out.failed = Some(lines.iter().fold(0u32, |a, l| a.saturating_add(l.failed)));
        out.total = lines.iter().try_fold(0u32, |a, l| l.total.map(|t| a.saturating_add(t)));
    }
    let failed = lines.iter().any(|l| l.failed > 0 || l.failed_word) || go_fail;
    out.ok = if failed { Some(false) } else if !lines.is_empty() || go_ok { Some(true) } else { None };
    out
}

/// What a build's own lines say: `Some(false)` a line says it failed (cargo's `could not compile`,
/// tsc's `error TS…` or `Found N errors`, msbuild's `Build FAILED.`), `Some(true)` one says it
/// succeeded (msbuild's `Build succeeded.`), `None` neither.
pub fn build(text: &str) -> Option<bool> {
    let text = strip_ansi(text);
    let mut ok = None;
    for l in text.lines().map(str::trim) {
        let tsc_error = l.find("error TS").is_some_and(|i| l[i + 8..].starts_with(|c: char| c.is_ascii_digit()));
        let found_errors = l.strip_prefix("Found ").and_then(|r| r.split_once(" error")).and_then(|(n, _)| num(n)).is_some_and(|n| n > 0);
        if l.starts_with("error: could not compile") || tsc_error || found_errors || l == "Build FAILED." {
            return Some(false);
        }
        if l == "Build succeeded." {
            ok = Some(true);
        }
    }
    ok
}

fn num(s: &str) -> Option<u32> {
    let s = s.trim();
    (!s.is_empty() && s.chars().all(|c| c.is_ascii_digit())).then(|| s.parse().ok()).flatten()
}

/// `N word` segments: the count of each `word` named.
fn counted<'a>(segments: impl Iterator<Item = &'a str>, mut f: impl FnMut(&str, u32)) -> bool {
    let mut any = false;
    for seg in segments {
        let seg = seg.trim();
        let Some((n, word)) = seg.split_once(' ') else { continue };
        if let Some(n) = num(n) {
            f(word.trim(), n);
            any = true;
        }
    }
    any
}

/// `test result: ok. 3 passed; 0 failed; 0 ignored; …`
fn cargo(l: &str) -> Option<Line> {
    let r = l.strip_prefix("test result: ")?;
    let (verdict, rest) = r.split_once(". ")?;
    if verdict != "ok" && verdict != "FAILED" {
        return None;
    }
    let (mut passed, mut failed) = (None, None);
    counted(rest.split(';'), |w, n| match w {
        "passed" => passed = Some(n),
        "failed" => failed = Some(n),
        _ => {}
    });
    Some(Line { passed: passed?, failed: failed?, total: None, failed_word: verdict == "FAILED" })
}

/// `Summary [   1.204s] 14 tests run: 13 passed, 1 failed, 2 skipped`
fn nextest(l: &str) -> Option<Line> {
    let r = l.strip_prefix("Summary [")?;
    let (_, r) = r.split_once(']')?;
    let (total, counts) = r.split_once(" run:")?;
    let total = num(total.trim().strip_suffix(" tests").or_else(|| total.trim().strip_suffix(" test"))?)?;
    let (mut passed, mut failed) = (0, 0);
    counted(counts.split(','), |w, n| match w {
        "passed" => passed = n,
        "failed" | "timed out" => failed += n,
        _ => {}
    });
    Some(Line { passed, failed, total: Some(total), failed_word: false })
}

/// `Tests  2 failed | 40 passed | 1 skipped (43)`
fn vitest(l: &str) -> Option<Line> {
    let r = l.strip_prefix("Tests ")?;
    let (counts, total) = r.trim().strip_suffix(')')?.rsplit_once('(')?;
    let total = num(total)?;
    let (mut passed, mut failed) = (0, 0);
    let any = counted(counts.split('|'), |w, n| match w {
        "passed" => passed = n,
        "failed" => failed = n,
        _ => {}
    });
    any.then_some(Line { passed, failed, total: Some(total), failed_word: false })
}

/// `Tests:       3 failed, 21 passed, 24 total`
fn jest(l: &str) -> Option<Line> {
    let r = l.strip_prefix("Tests:")?;
    let (mut passed, mut failed, mut total) = (0, 0, None);
    counted(r.split(','), |w, n| match w {
        "passed" => passed = n,
        "failed" => failed = n,
        "total" => total = Some(n),
        _ => {}
    });
    Some(Line { passed, failed, total: Some(total?), failed_word: false })
}

/// `===== 2 failed, 10 passed, 1 skipped in 0.42s =====`, or `10 passed in 0.12s`.
fn pytest(l: &str) -> Option<Line> {
    let l = l.trim_matches(|c: char| c == '=' || c.is_whitespace());
    let (counts, time) = l.rsplit_once(" in ")?;
    let secs = time.split_whitespace().next()?.strip_suffix('s')?;
    if secs.is_empty() || !secs.chars().all(|c| c.is_ascii_digit() || c == '.') {
        return None;
    }
    let (mut passed, mut failed, mut known) = (0, 0, true);
    let mut seen = false;
    counted(counts.split(','), |w, n| match w {
        "passed" => (passed, seen) = (n, true),
        "failed" | "error" | "errors" => (failed, seen) = (failed + n, true),
        "skipped" | "xfailed" | "xpassed" | "warning" | "warnings" | "deselected" | "rerun" => {}
        _ => known = false,
    });
    (seen && known).then_some(Line { passed, failed, total: None, failed_word: false })
}

/// `Passed!  - Failed:     0, Passed:    12, Skipped:     0, Total:    12, …`, and .NET 10's
/// `Test summary: total: 8, failed: 0, succeeded: 8, skipped: 0, …`.
fn dotnet(l: &str) -> Option<Line> {
    let fields = if let Some(r) = l.strip_prefix("Passed!").or_else(|| l.strip_prefix("Failed!")) {
        r.trim_start().strip_prefix("- ")?
    } else {
        l.strip_prefix("Test summary:")?
    };
    let (mut passed, mut failed, mut total) = (None, None, None);
    for f in fields.split(',') {
        let Some((k, v)) = f.split_once(':') else { continue };
        let Some(n) = num(v) else { continue };
        match k.trim().to_lowercase().as_str() {
            "passed" | "succeeded" => passed = Some(n),
            "failed" => failed = Some(n),
            "total" => total = Some(n),
            _ => {}
        }
    }
    Some(Line { passed: passed?, failed: failed?, total, failed_word: l.starts_with("Failed!") })
}

/// Node's own runner prints one count a line, `# tests 3` first (`ℹ tests 3` in its other form).
#[derive(Default)]
struct Node {
    total: u32,
    passed: Option<u32>,
    failed: Option<u32>,
    /// Never run to their end: not passed.
    cancelled: u32,
}

impl Node {
    fn line(self) -> Option<Line> {
        Some(Line { passed: self.passed?, failed: self.failed?.saturating_add(self.cancelled), total: Some(self.total), failed_word: false })
    }
}

/// `# pass 3`: the word and its count.
fn noded(l: &str) -> Option<(&str, u32)> {
    let (word, n) = l.strip_prefix("# ").or_else(|| l.strip_prefix("\u{2139} "))?.split_once(' ')?;
    Some((word, num(n)?))
}

/// `Ran 4 tests in 0.001s`, kept in `ran` for the verdict after it: `OK`, `OK (skipped=1)` or
/// `FAILED (failures=1, errors=2)`.
fn unittest(l: &str, ran: &mut Option<u32>) -> Option<Line> {
    if let Some((n, _)) = l.strip_prefix("Ran ").and_then(|r| r.split_once(" tests in ").or_else(|| r.split_once(" test in "))) {
        *ran = num(n);
        return None;
    }
    let (verdict, counts) = l.split_once(" (").map_or((l, ""), |(v, c)| (v, c.trim_end_matches(')')));
    if verdict != "OK" && verdict != "FAILED" {
        return None;
    }
    let total = ran.take()?;
    let (mut failed, mut other) = (0u32, 0u32);
    for (k, n) in counts.split(',').filter_map(|c| c.split_once('=')).filter_map(|(k, n)| Some((k.trim(), num(n)?))) {
        match k {
            "failures" | "errors" | "unexpected successes" => failed = failed.saturating_add(n),
            _ => other = other.saturating_add(n),
        }
    }
    Some(Line { passed: total.saturating_sub(failed).saturating_sub(other), failed, total: Some(total), failed_word: verdict == "FAILED" })
}

/// `ok | 3 passed | 0 failed (12ms)`
fn deno(l: &str) -> Option<Line> {
    let r = l.strip_prefix("ok | ").or_else(|| l.strip_prefix("FAILED | "))?;
    let (counts, _) = r.split_once(" (")?;
    let (mut passed, mut failed) = (None, None);
    counted(counts.split('|'), |w, n| match w {
        "passed" => passed = Some(n),
        "failed" => failed = Some(n),
        _ => {}
    });
    Some(Line { passed: passed?, failed: failed?, total: None, failed_word: l.starts_with("FAILED") })
}

/// `text` without its ANSI escape sequences (colours around the counts).
pub(crate) fn strip_ansi(text: &str) -> std::borrow::Cow<'_, str> {
    if !text.contains('\u{1b}') {
        return std::borrow::Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            out.push(c);
            continue;
        }
        if chars.clone().next() == Some('[') {
            chars.next();
            for e in chars.by_ref() {
                if ('@'..='~').contains(&e) {
                    break;
                }
            }
        }
    }
    std::borrow::Cow::Owned(out)
}
