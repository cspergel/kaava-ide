//! The fenced blocks Kaava reads (the Chief of Staff plan, §3.3): `kaava-questions` (in the lead's
//! reply), `kaava-review` (in `reviews/*.md`) and `kaava-offer` (in `log/retros/*.md`). Each is the
//! newest block of its fence in its text, strict JSON, checked whole: a bad block is ignored and
//! named ([`BlockError`]), never half-read (CS4).

use kaava_ipc::cos::{BlockError, Finding, MAX_FINDINGS, MAX_QUESTION_CHARS, MAX_QUESTIONS, Offer, OfferKind, OfferSource, QuestionsBlock, Severity};
use serde::Deserialize;

/// The newest block of `fence` (its opening line starts with it, then ends or has white space)
/// in `text`: its body and the line (1-based) of its opening fence. An unclosed block is none.
pub fn newest(text: &str, fence: &str) -> Option<(String, u32)> {
    let mut found = None;
    let mut open: Option<(u32, Vec<&str>)> = None;
    for (n, line) in text.lines().enumerate() {
        let t = line.trim_start();
        match &mut open {
            None => {
                if let Some(rest) = t.strip_prefix(fence)
                    && rest.trim().is_empty()
                {
                    open = Some((n as u32 + 1, Vec::new()));
                }
            }
            Some((at, body)) => {
                if t.trim_end() == "```" {
                    found = Some((body.join("\n"), *at));
                    open = None;
                } else {
                    body.push(line);
                }
            }
        }
    }
    found
}

/// A serde error as a [`BlockError`] at its line in the file (the block's opening line `at`).
fn json_error(e: &serde_json::Error, at: u32) -> BlockError {
    BlockError { line: Some(at + e.line() as u32), message: format!("the block's JSON: {e}") }
}

/// A `kaava-questions` block's text, checked whole: within the limits, every question with its
/// number, text and recommendation. Its error's line and column are within the text.
pub fn questions(text: &str) -> Result<QuestionsBlock, (Option<u32>, Option<u32>, String)> {
    let b: QuestionsBlock = serde_json::from_str(text).map_err(|e| (Some(e.line() as u32), Some(e.column() as u32), e.to_string()))?;
    if b.questions.len() > MAX_QUESTIONS {
        return Err((None, None, format!("{} questions: at most {MAX_QUESTIONS} a round", b.questions.len())));
    }
    for q in &b.questions {
        let long = [&q.q, &q.recommended].into_iter().chain(q.why.as_ref()).any(|s| s.chars().count() > MAX_QUESTION_CHARS);
        if long {
            return Err((None, None, format!("question {} is longer than {MAX_QUESTION_CHARS} characters", q.n)));
        }
        if q.q.trim().is_empty() || q.recommended.trim().is_empty() {
            return Err((None, None, format!("question {} has no text or no recommended answer", q.n)));
        }
    }
    if b.done && b.summary.as_deref().is_none_or(|s| s.trim().is_empty()) {
        return Err((None, None, "\"done\": true with no summary".into()));
    }
    Ok(b)
}

#[derive(Deserialize)]
struct RawReview {
    axis: String,
    #[serde(default)]
    findings: Vec<RawFinding>,
    #[serde(default)]
    summary: Option<String>,
}

#[derive(Deserialize)]
struct RawFinding {
    severity: Severity,
    #[serde(default)]
    file: Option<String>,
    #[serde(default)]
    line: Option<u32>,
    text: String,
}

/// A review: its findings in the reviewer's order (never re-ranked), at most [`MAX_FINDINGS`]
/// (the rest counted), and its summary; or why its block was not read. `axis` is the file's own
/// (`standards` or `spec`): a block that names the other axis is refused, never moved.
pub fn review(text: &str, axis: &str) -> Result<(Vec<Finding>, u32, Option<String>), BlockError> {
    let Some((body, at)) = newest(text, kaava_ipc::cos::REVIEW_FENCE) else { return Err(BlockError { line: None, message: "no ```kaava-review block".into() }) };
    let r: RawReview = serde_json::from_str(&body).map_err(|e| json_error(&e, at))?;
    if r.axis.trim() != axis {
        return Err(BlockError { line: Some(at), message: format!("the block's axis is {:?}, in the {axis} review", r.axis) });
    }
    let more = r.findings.len().saturating_sub(MAX_FINDINGS) as u32;
    let findings = r
        .findings
        .into_iter()
        .take(MAX_FINDINGS)
        .map(|f| Finding { severity: f.severity, file: f.file.filter(|s| !s.trim().is_empty()), line: f.line, text: cap(f.text.trim(), 600) })
        .filter(|f| !f.text.is_empty())
        .collect();
    Ok((findings, more, r.summary.map(|s| cap(s.trim(), 400)).filter(|s| !s.is_empty())))
}

#[derive(Deserialize)]
struct RawOffer {
    id: String,
    #[serde(default)]
    at: Option<String>,
    kind: OfferKind,
    #[serde(default)]
    role: Option<String>,
    text: String,
}

/// A retro's `kaava-offer` block (at most one per retro, §2.7), from file `file` (relative to the
/// project): the offer, or why not.
pub fn offer(text: &str, file: &str) -> Result<Offer, BlockError> {
    let Some((body, at)) = newest(text, kaava_ipc::cos::OFFER_FENCE) else { return Err(BlockError { line: None, message: "no ```kaava-offer block".into() }) };
    let o: RawOffer = serde_json::from_str(&body).map_err(|e| json_error(&e, at))?;
    let id = o.id.trim();
    if id.is_empty() || id.len() > 64 || id.contains(['\n', '\r', ':']) || o.text.trim().is_empty() {
        return Err(BlockError { line: Some(at), message: "an offer needs an id (no ':') and a text".into() });
    }
    Ok(Offer { id: id.to_owned(), at: o.at.map(|s| cap(s.trim(), 32)), kind: o.kind, source: OfferSource::Retro, trigger: None, role: o.role.map(|s| cap(s.trim(), 64)), text: cap(o.text.trim(), 600), file: Some(file.to_owned()), lead: None, note: None })
}

fn cap(s: &str, max: usize) -> String {
    match s.char_indices().nth(max) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_closed_block_is_read() {
        let t = "x\n```kaava-review\n{\"a\":1}\n```\nprose\n```kaava-review\n{\"a\":2}\n```\n```kaava-review\n{\"a\":3}\n";
        assert_eq!(newest(t, "```kaava-review"), Some(("{\"a\":2}".into(), 6)), "the unclosed third is no block");
        assert_eq!(newest("```kaava-reviewer\n{}\n```\n", "```kaava-review"), None, "another fence");
    }

    #[test]
    fn a_review_keeps_its_order_and_caps_its_findings() {
        let mut findings: Vec<String> = (0..45).map(|i| format!(r#"{{"severity":"low","text":"f{i}"}}"#)).collect();
        findings.insert(0, r#"{"severity":"critical","file":"src/x.rs","line":40,"text":"first"}"#.into());
        let md = format!("# Standards\n\n```kaava-review\n{{\"axis\":\"standards\",\"findings\":[{}],\"summary\":\"s\"}}\n```\n", findings.join(","));
        let (f, more, summary) = review(&md, "standards").unwrap();
        assert_eq!((f.len(), more, summary.as_deref()), (MAX_FINDINGS, 6, Some("s")));
        assert_eq!((f[0].severity, f[0].line, f[0].text.as_str()), (Severity::Unknown, Some(40), "first"));
        assert_eq!(f[1].text, "f0", "the reviewer's order");
        assert!(review(&md, "spec").is_err(), "the other axis is refused");
        assert_eq!(review("no block", "spec").unwrap_err().message, "no ```kaava-review block");
        let bad = review("\n```kaava-review\n{\"axis\": \"spec\",\n}\n```\n", "spec").unwrap_err();
        assert_eq!(bad.line, Some(4), "{bad:?}");
    }

    #[test]
    fn questions_are_checked_whole() {
        let ok = r#"{"round": 2, "questions": [{"n": 1, "q": "Disk?", "recommended": "Yes", "why": "restart"}], "done": false, "summary": null}"#;
        assert_eq!(questions(ok).unwrap().questions.len(), 1);
        let many = format!(r#"{{"round": 1, "questions": [{}]}}"#, (1..=13).map(|n| format!(r#"{{"n": {n}, "q": "q", "recommended": "r"}}"#)).collect::<Vec<_>>().join(","));
        assert!(questions(&many).unwrap_err().2.contains("at most 12"));
        let long = format!(r#"{{"round": 1, "questions": [{{"n": 1, "q": "{}", "recommended": "r"}}]}}"#, "q".repeat(601));
        assert!(questions(&long).is_err());
        assert!(questions(r#"{"round": 1, "questions": [{"n": 1, "q": "q"}]}"#).is_err(), "no recommendation");
        assert!(questions(r#"{"round": 3, "done": true}"#).is_err(), "done needs a summary");
        assert!(questions(r#"{"round": 3, "done": true, "summary": "S"}"#).unwrap().done);
        let e = questions("{\"round\": 2,").unwrap_err();
        assert_eq!((e.0, e.1), (Some(1), Some(12)));
    }

    #[test]
    fn an_offer_needs_an_id_and_a_text() {
        let md = "# Retro\n```kaava-offer\n{\"id\": \"R3\", \"at\": \"2026-11-28\", \"kind\": \"brief_tweak\", \"role\": \"implementer\", \"text\": \"run the crate's tests\"}\n```\n";
        let o = offer(md, "docs/cos/log/retros/a.md").unwrap();
        assert_eq!((o.id.as_str(), o.kind, o.source, o.file.as_deref()), ("R3", OfferKind::BriefTweak, OfferSource::Retro, Some("docs/cos/log/retros/a.md")));
        assert!(offer("```kaava-offer\n{\"id\": \"tries:T1\", \"kind\": \"environment\", \"text\": \"t\"}\n```\n", "f").is_err(), "':' is Kaava's own ids'");
        assert_eq!(offer("```kaava-offer\n{\"id\": \"R1\", \"kind\": \"magic\", \"text\": \"t\"}\n```\n", "f").unwrap().kind, OfferKind::Unknown);
    }

    /// CS4's fuzz pass over the blocks: every cut of a good review never panics and never yields a
    /// finding that is not in the text.
    #[test]
    fn a_damaged_block_never_panics_or_invents_a_finding() {
        let md = "```kaava-review\n{\"axis\":\"spec\",\"findings\":[{\"severity\":\"high\",\"text\":\"alpha\"},{\"severity\":\"low\",\"text\":\"beta\"}],\"summary\":\"s\"}\n```\n";
        for cut in 0..md.len() {
            if !md.is_char_boundary(cut) {
                continue;
            }
            if let Ok((f, _, _)) = review(&md[..cut], "spec") {
                assert!(f.iter().all(|x| x.text == "alpha" || x.text == "beta"));
            }
            let _ = questions(&md[..cut]);
            let _ = offer(&md[..cut], "f");
        }
    }
}
