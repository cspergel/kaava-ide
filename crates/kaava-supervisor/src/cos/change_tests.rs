//! The change-request and mockups readers over a whole folder (CM-A2, CM-A3): the contract's
//! `cos_changes` message (`fixtures/cos_change_msgs.json`) made from files on disk, the lead's
//! as the fixtures write them, and compared with what the contract says the supervisor sends.

use std::path::Path;

use kaava_ipc::cos::Leeway;
use serde_json::Value;

use super::*;

struct NoGit;
impl CosGit for NoGit {
    fn head(&self, _: &Path) -> Option<String> {
        None
    }
    fn ahead(&self, _: &Path, _: &str, _: &str) -> Option<u32> {
        None
    }
    fn changed(&self, _: &Path, _: &str, _: &str) -> Option<Vec<String>> {
        None
    }
}

pub(super) fn write(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel.replace('/', "\\"));
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

/// The contract's `cos_changes` message.
pub(super) fn contract() -> Value {
    let msgs: Value = serde_json::from_str(include_str!("../../../kaava-ipc/fixtures/cos_change_msgs.json")).unwrap();
    msgs["server"].as_array().unwrap().iter().find(|m| m["name"] == "cos_changes").unwrap()["json"]["cos"].clone()
}

const G: &str = "docs/cos/settings-page";

/// The project the contract describes: the plan with two changes, the goal's spec at rev 2 with
/// rev 1 frozen, the two change records, the leads' report files; a second goal at rev 3 whose rev
/// 1 was edited after Kaava saw it and whose rev 2 was never frozen.
pub(super) fn project() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    write(r, "docs/BUILD-PLAN.md", include_str!("../../../kaava-ipc/fixtures/plan_v2_changes_sample.md"));
    write(r, &format!("{G}/spec.md"), "---\nrev: 2\nat: 2026-11-29\nchange: C1\nsupersedes: spec-revs/rev-1.md\n---\n# Spec\n\n## Revisions\n- rev 2 (2026-11-29, C1): themes.\n- rev 1 (2026-11-28): the interview.\n");
    write(r, &format!("{G}/spec-revs/rev-1.md"), "# Spec\n");
    write(r, &format!("{G}/changes/C1.md"), "---\nid: C1\nat: 2026-11-29T14:02:00Z\nkind: feature\nrev: 2\nstate: applied\n---\n## Request\nMARKER-change-words\n");
    write(r, &format!("{G}/changes/C2.md"), "---\nid: C2\nat: 2026-11-29T15:00:00Z\nkind: design\n---\n## Request\n");
    let lines: Vec<&str> = include_str!("../../../kaava-ipc/fixtures/cos_change_reports.jsonl").lines().collect();
    write(r, &format!("{G}/reports/kaava-lead.jsonl"), &(lines[..5].join("\n") + "\n"));
    write(r, &format!("{G}/reports/kaava-ui-lead.jsonl"), &(lines[5..].join("\n") + "\n"));
    write(r, "docs/cos/offline-reading/spec.md", "---\nrev: 3\n---\n# Spec\n");
    write(r, "docs/cos/offline-reading/spec-revs/rev-1.md", "# Spec, edited after it was frozen\n");
    // The mockups (CM-A3): the index, each file at the contract's size with a header of its pixel
    // size; the login mockup's file is missing.
    write(r, "docs/cos/mockups/index.md", include_str!("../../../kaava-ipc/fixtures/cos_mockups_index.md"));
    sized(r, "docs/cos/mockups/2026-11-29-themes.png", &png(1536, 1024), 1_258_291);
    sized(r, "docs/cos/mockups/2026-11-28-themes.png", &png(1536, 1024), 1_190_112);
    sized(r, "docs/cos/mockups/2026-11-28-settings.png", &png(1536, 1024), 1_302_114);
    sized(r, "docs/cos/mockups/2026-11-28-account-narrow.html", b"<!doctype html><html><body>", 38_912);
    // The shots, by name; one unnamed; a file that is no image (the lead's .gitignore).
    for n in ["themes.T05.20261129-1402.png", "settings.na.20261128-1600.png", "themes.T05.20261128-1100.png"] {
        sized(r, &format!("docs/cos/shots/{n}"), &png(1440, 900), 4096);
    }
    write(r, "docs/cos/shots/notes.png", "not a png");
    write(r, "docs/cos/shots/.gitignore", "*\n");
    // The reviews: the Spec review's block with its Look list and look score, the Standards
    // review's with its finding and usability score; both written at the contract's time.
    write(r, &format!("{G}/reviews/spec.md"), include_str!("../../../kaava-ipc/fixtures/cos_review_look.md"));
    let std = &want_goal("settings-page")["reviews"]["standards"];
    let block = serde_json::json!({ "axis": "standards", "findings": std["findings"], "summary": std["summary"], "scores": std["scores"] });
    write(r, &format!("{G}/reviews/standards.md"), &format!("# Standards\n\n```kaava-review\n{block}\n```\n"));
    for f in ["spec", "standards"] {
        let p = r.join(G.replace('/', "\\")).join("reviews").join(format!("{f}.md"));
        std::fs::File::options().write(true).open(p).unwrap().set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_millis(1_795_965_000_000)).unwrap();
    }
    d
}

fn png(w: u32, h: u32) -> Vec<u8> {
    crate::mockups::image::tests::png(w, h)
}

/// A file of `len` bytes that starts with `head`.
fn sized(root: &Path, rel: &str, head: &[u8], len: usize) {
    let mut b = head.to_vec();
    b.resize(len, 0);
    let p = root.join(rel.replace('/', "\\"));
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, b).unwrap();
}

pub(super) fn build_it(dir: &Path, cache: &mut Cache) -> CosState {
    let plan = crate::build_plan::parse_file(&std::fs::read(dir.join("docs").join("BUILD-PLAN.md")).unwrap(), true).unwrap();
    let settings = Settings { leeway: Some(Leeway::Plan), ..Settings::default() };
    let i = Inputs { project: dir, settings: &settings, plan: Some(&plan), leads: &[], tab: &|_| None, now: 1_795_966_200_000, hidden: &[], effect: vec![], git: &NoGit, routing: vec![] };
    build(&i, cache).0
}

fn goal<'a>(s: &'a CosState, slug: &str) -> &'a kaava_ipc::cos::CosGoal {
    s.goals.iter().find(|g| g.slug == slug).unwrap()
}

fn want_goal(slug: &str) -> Value {
    contract()["goals"].as_array().unwrap().iter().find(|g| g["slug"] == slug).unwrap().clone()
}

/// CM-A2: the spec revision, its frozen copies and gaps, the change entries with Kaava's state and
/// mismatches, and the dangling change, exactly as the contract's `cos_changes` says.
#[test]
fn the_change_requests_are_read_as_the_contract_says() {
    let d = project();
    let mut cache = Cache { spec_known_loaded: true, ..Cache::default() };
    // Kaava saw offline-reading's rev 1 before it was edited.
    cache.spec_known.push(("offline-reading".into(), 1, "0".repeat(64)));
    let s = build_it(d.path(), &mut cache);
    let (g, want) = (goal(&s, "settings-page"), want_goal("settings-page"));
    assert_eq!(serde_json::to_value(&g.spec_rev).unwrap(), want["spec_rev"]);
    assert_eq!(serde_json::to_value(&g.changes).unwrap(), want["changes"]);
    assert_eq!(serde_json::to_value(&g.dangling_changes).unwrap(), want["dangling_changes"]);
    let (o, want) = (goal(&s, "offline-reading"), want_goal("offline-reading"));
    assert_eq!(serde_json::to_value(&o.spec_rev).unwrap(), want["spec_rev"]);
    assert!(o.changes.is_empty(), "the plan's changes are the other goal's");
    // The first sight of settings-page's rev 1 is to be recorded; offline-reading's was already.
    assert_eq!(cache.spec_seen.iter().map(|(g, r, _)| (g.as_str(), *r)).collect::<Vec<_>>(), [("settings-page", 1)]);
}

/// §2.4's states and mismatches beyond the contract: a `change_plan` with `"ack": true` and no
/// answer waits (and the spec already at its revision is flagged), its answer ends the wait; one
/// that should have waited and didn't is `no_ack`; a change the lead's line names before the plan
/// has it is shown from the line; an entry naming a ticket the plan doesn't have, or a cancelled
/// one that isn't cancelled, is a count mismatch. Nothing is invented: no line, no entry.
#[test]
fn a_change_waits_until_answered_and_mismatches_are_shown() {
    let d = project();
    let r = d.path();
    // C3 waits (ack, cancels T08), and the spec was already written at its rev 3; C4 went ahead
    // at Plan, then go while it cancels a ticket; neither is in the plan yet.
    std::fs::OpenOptions::new()
        .append(true)
        .open(r.join(G.replace('/', "\\")).join("reports").join("kaava-lead.jsonl"))
        .and_then(|mut f| {
            std::io::Write::write_all(
                &mut f,
                b"{\"at\":\"2026-11-29T16:00:00Z\",\"kind\":\"change_plan\",\"id\":\"C3\",\"rev\":2,\"ack\":true,\"cancelled\":[\"T08\"]}\n{\"at\":\"2026-11-29T16:05:00Z\",\"kind\":\"change_plan\",\"id\":\"C4\",\"rev\":4,\"cancelled\":[\"T11\"]}\n",
            )
        })
        .unwrap();
    let mut cache = Cache { spec_known_loaded: true, ..Cache::default() };
    let s = build_it(r, &mut cache);
    let g = goal(&s, "settings-page");
    let ids: Vec<(&str, kaava_ipc::plan::ChangeState)> = g.changes.iter().map(|c| (c.id.as_str(), c.state)).collect();
    use kaava_ipc::{cos::ChangeMismatchKind as M, plan::ChangeState as S};
    assert_eq!(ids, [("C4", S::Replanning), ("C3", S::Waiting), ("C2", S::Replanning), ("C1", S::Applied)]);
    let kinds = |id: &str| g.changes.iter().find(|c| c.id == id).unwrap().mismatches.iter().map(|m| m.kind).collect::<Vec<_>>();
    assert_eq!((kinds("C3"), kinds("C4")), (vec![M::SpecBeforeAck], vec![M::NoAck]));
    assert_eq!(g.changes[1].cancelled, ["T08"], "from the line: the plan has no C3 yet");
    // The answer ("no C3: ..." repeats its id without ack): no longer waiting.
    std::fs::OpenOptions::new()
        .append(true)
        .open(r.join(G.replace('/', "\\")).join("reports").join("kaava-lead.jsonl"))
        .and_then(|mut f| std::io::Write::write_all(&mut f, b"{\"at\":\"2026-11-29T16:10:00Z\",\"kind\":\"change_plan\",\"id\":\"C3\",\"outcome\":\"declined by the user\"}\n"))
        .unwrap();
    let s = build_it(r, &mut cache);
    let c3 = goal(&s, "settings-page").changes.iter().find(|c| c.id == "C3").unwrap().clone();
    assert_eq!((c3.state, c3.mismatches.len()), (S::Replanning, 0), "{c3:?}");
    // The plan's entries against the line and the tasks: C2's line said added [T12] where the plan
    // says [T12, T77] and cancelled nothing where it says [T09]; C5 has no line, and names a ticket
    // the plan doesn't have and a "cancelled" one that isn't cancelled.
    let plan = include_str!("../../../kaava-ipc/fixtures/plan_v2_changes_sample.md")
        .replace(r#""added": ["T12"]"#, r#""added": ["T12", "T77"], "cancelled": ["T09"]"#)
        .replace(r#""record": "docs/cos/settings-page/changes/C2.md" }"#, r#""record": "docs/cos/settings-page/changes/C2.md" }, { "id": "C5", "state": "applied", "added": ["T77"], "cancelled": ["T09"] }"#);
    write(r, "docs/BUILD-PLAN.md", &plan);
    let s = build_it(r, &mut cache);
    let m = |id: &str| -> Vec<(String, u32, u32, Vec<String>)> {
        goal(&s, "settings-page").changes.iter().find(|c| c.id == id).unwrap().mismatches.iter().map(|m| (m.list.clone().unwrap(), m.said.unwrap(), m.found.unwrap(), m.ids.clone())).collect()
    };
    let v = |x: &[&str]| x.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
    assert_eq!(m("C2"), [("added".to_owned(), 1, 2, v(&["T12", "T77"])), ("cancelled".to_owned(), 0, 1, v(&["T09"]))]);
    assert_eq!(m("C5"), [("added".to_owned(), 1, 0, v(&[])), ("cancelled".to_owned(), 1, 0, v(&[]))]);
}

/// CM-A3: the mockups index, the shots (newest first, unnamed last, paired and marked when taken
/// before their screen's mockup), the reviews with their Look row (files found or not) and
/// scores, and the look history (an earlier review's row from Kaava's record, then this one's),
/// exactly as the contract's `cos_changes` says. A shot's time is its name's, read as this PC's
/// local time.
#[test]
fn the_mockups_shots_and_look_are_read_as_the_contract_says() {
    let d = project();
    let mut cache = Cache { spec_known_loaded: true, look_loaded: true, ..Cache::default() };
    cache.look_known.push(look::Row { goal: "settings-page".into(), screen: "themes".into(), mockup: Some("mockups/2026-11-28-themes.png".into()), at: 1_795_881_600_000, rev: Some(1), verdict: kaava_ipc::cos::LookVerdict::Differs, notes: 5, look: None, usability: None });
    let s = build_it(d.path(), &mut cache);
    let want = contract();
    assert_eq!(serde_json::to_value(&s.mockups).unwrap(), want["mockups"]);
    assert!(s.mockups_error.is_none());
    let mut shots = want["shots"].clone();
    for sh in shots.as_array_mut().unwrap() {
        if let Some(at) = sh["at"].as_i64() {
            sh["at"] = serde_json::json!(look::local_to_unix(at));
        }
    }
    assert_eq!(serde_json::to_value(&s.shots).unwrap(), shots);
    let g = goal(&s, "settings-page");
    let wg = want_goal("settings-page");
    assert_eq!(serde_json::to_value(&g.reviews).unwrap(), wg["reviews"]);
    assert_eq!(serde_json::to_value(&g.look_history).unwrap(), wg["look_history"]);
    // This review's rows are to be recorded (the earlier one was Kaava's already); a second build
    // of the same review makes none.
    assert_eq!(cache.look_seen.iter().map(|r| r.screen.as_str()).collect::<Vec<_>>(), ["themes", "settings"], "no_shot is no point");
    cache.look_seen.clear();
    build_it(d.path(), &mut cache);
    assert!(cache.look_seen.is_empty());
}

/// CM6: a mockup or shot costs one header read (at most 32 bytes) per size and time: a second
/// build reads no header again; a new shot costs one.
#[test]
fn an_image_costs_one_header_read() {
    let d = project();
    let mut cache = Cache { spec_known_loaded: true, look_loaded: true, ..Cache::default() };
    build_it(d.path(), &mut cache);
    // Three PNG mockups and four .png shots (the HTML mockup and the missing one need none).
    assert_eq!(cache.headers.reads, 7);
    assert!(cache.headers.bytes <= 7 * 32, "{}", cache.headers.bytes);
    build_it(d.path(), &mut cache);
    assert_eq!(cache.headers.reads, 7, "nothing read again");
    sized(d.path(), "docs/cos/shots/themes.T06.20261130-0900.png", &png(800, 600), 1 << 20);
    let s = build_it(d.path(), &mut cache);
    assert_eq!(cache.headers.reads, 8);
    assert_eq!((s.shots[0].file.as_str(), s.shots[0].w, s.shots[0].h), ("shots/themes.T06.20261130-0900.png", Some(800), Some(600)));
}

/// CM4 and CM10 on the index: a bad block is named and nothing of it is shown; an entry with no
/// screen or a file outside the folder is left out; a review's `look` entry with no verdict or
/// screen is left out, a note with no text too; a file the review names that isn't there is not
/// found, never matched to another.
#[test]
fn a_bad_index_or_look_entry_is_never_half_read() {
    let d = project();
    let r = d.path();
    write(r, "docs/cos/mockups/index.md", "# Mockups\n\n```kaava-mockups\n{ \"v\": 1, \"mockups\": [\n  { \"screen\": \"themes\" \"file\": \"mockups/a.png\" }\n]}\n```\n");
    let mut cache = Cache { spec_known_loaded: true, look_loaded: true, ..Cache::default() };
    let s = build_it(r, &mut cache);
    assert!(s.mockups.is_empty());
    let e = s.mockups_error.unwrap();
    assert_eq!(e.line, Some(5), "the bad entry's line in the file: {e:?}");
    assert!(e.message.contains("expected `,` or `}`"), "{e:?}");
    write(r, "docs/cos/mockups/index.md", "```kaava-mockups\n{\"mockups\": [{\"file\": \"mockups/a.png\"}, {\"screen\": \"x\", \"file\": \"../secret.png\"}, {\"screen\": \"y\", \"file\": \"mockups/2026-11-28-settings.png\", \"superseded_by\": \"mockups/z.png\"}]}\n```\n");
    let s = build_it(r, &mut cache);
    assert_eq!(s.mockups.iter().map(|m| (m.screen.as_str(), m.current)).collect::<Vec<_>>(), [("y", false)]);
    write(r, "docs/cos/mockups/index.md", "no block here\n");
    assert_eq!(build_it(r, &mut cache).mockups_error.unwrap().message, "no ```kaava-mockups block");
    write(
        r,
        &format!("{G}/reviews/spec.md"),
        "```kaava-review\n{\"axis\": \"spec\", \"look\": [{\"screen\": \"themes\"}, {\"verdict\": \"close\"}, {\"screen\": \"login\", \"mockup\": \"mockups/2026-11-27-login.png\", \"shot\": \"../../x.png\", \"verdict\": \"sparkles\", \"notes\": [{\"severity\": \"high\"}, {\"text\": \"one\"}]}], \"scores\": [{\"axis\": \"look\", \"criteria\": []}]}\n```\n",
    );
    let s = build_it(r, &mut cache);
    let g = goal(&s, "settings-page");
    let spec = g.reviews.spec.as_ref().unwrap();
    assert!(spec.error.is_none() && spec.scores.is_empty(), "{spec:?}");
    assert_eq!(g.reviews.look.len(), 1);
    let l = &g.reviews.look[0];
    assert_eq!((l.screen.as_str(), l.mockup_found, l.shot_found, l.verdict, l.notes.len()), ("login", false, false, kaava_ipc::cos::LookVerdict::Unknown, 1));
}

/// The damaged copies of `text` a fuzz pass reads: every cut, and `n` single flipped bytes.
fn damaged(text: &str, n: usize, mut seed: u64) -> Vec<Vec<u8>> {
    let b = text.as_bytes();
    let mut out: Vec<Vec<u8>> = (0..b.len()).step_by(3).map(|c| b[..c].to_vec()).collect();
    for _ in 0..n {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        let mut v = b.to_vec();
        let i = (seed as usize) % v.len();
        v[i] = (seed >> 32) as u8;
        out.push(v);
    }
    out
}

/// CM4's fuzz pass (CM-A8): the mockups index, the review block's look and scores, the change
/// report lines, a spec's front matter and shot names, cut and flipped: never a panic, and nothing
/// invented: only the screens and files the damaged text names, at most 12 notes a screen, every score 1-5, every
/// change id a `C<n>`, every list within its cap.
#[test]
fn a_damaged_look_or_change_file_never_invents() {
    // The index.
    let d = tempfile::tempdir().unwrap();
    let idx = include_str!("../../../kaava-ipc/fixtures/cos_mockups_index.md");
    let mut headers = look::Headers::default();
    for v in damaged(idx, 600, 0x1234_5678_9abc_def1) {
        let text = String::from_utf8_lossy(&v).into_owned();
        write(d.path(), "mockups/index.md", &text);
        let (m, e) = look::index(d.path(), &mut headers);
        assert!(m.is_empty() || e.is_none());
        assert!(m.len() <= kaava_ipc::cos::MAX_MOCKUPS);
        for x in &m {
            assert!(crate::mockups::plain_rel(&x.file) && text.contains(&x.screen) && text.contains(&x.file) && x.missing && x.bytes == 0, "{x:?}");
        }
    }
    // The review block.
    let review = include_str!("../../../kaava-ipc/fixtures/cos_review_look.md");
    for v in damaged(review, 1500, 0x0bad_cafe_f00d_d00d) {
        let text = String::from_utf8_lossy(&v).into_owned();
        if let Ok(b) = blocks::review_full(&text, "spec") {
            for l in &b.look {
                assert!(text.contains(&l.screen) && l.notes.len() <= kaava_ipc::cos::MAX_LOOK_NOTES, "{l:?}");
                assert!(l.notes.iter().all(|n| !n.text.is_empty() && n.text.chars().count() <= kaava_ipc::cos::MAX_LOOK_NOTE_CHARS + 1));
            }
            assert!(b.scores.iter().flat_map(|s| &s.criteria).all(|c| (1..=5).contains(&c.score)));
        }
    }
    // The report lines.
    for line in include_str!("../../../kaava-ipc/fixtures/cos_change_reports.jsonl").lines() {
        for v in damaged(line, 300, 0x5555_aaaa_1234_4321) {
            if let Some(l) = reports::parse_line(&v) {
                assert!(l.change.as_deref().is_none_or(crate::build_plan::change_id));
                assert!(l.criteria.iter().all(|c| (1..=5).contains(&c.score)) && l.criteria.len() <= reports::CRITERIA_MAX);
                assert!(l.reopened.len() <= reports::IDS_MAX && l.added.len() <= reports::IDS_MAX && l.cancelled.len() <= reports::IDS_MAX);
                assert!(l.rev.is_none_or(|r| r >= 1));
            }
        }
    }
    // A spec's front matter and shot names.
    for v in damaged("---\nrev: 2\nat: 2026-11-29\nchange: C1\n---\n# Spec\n", 500, 0x1111_2222_3333_4444) {
        if let Some(fm) = specrev::front_matter(&String::from_utf8_lossy(&v)) {
            assert!(specrev::get(&fm, "rev").and_then(specrev::rev_word).is_none_or(|r| r >= 1));
        }
    }
    for v in damaged("themes.T05.20261129-1402.png", 500, 0x9999_8888_7777_6666) {
        if let Some((s, t, wall)) = look::shot_name(&String::from_utf8_lossy(&v)) {
            assert!(!s.is_empty() && t.as_deref().is_none_or(|t| !t.is_empty()) && wall >= 0);
        }
    }
}

/// CS12 kept: a change record's words are read for its front matter only, and nothing of them is
/// in the message.
#[test]
fn a_change_record_is_read_for_its_front_matter_only() {
    let d = project();
    let s = build_it(d.path(), &mut Cache { spec_known_loaded: true, ..Cache::default() });
    assert!(!serde_json::to_string(&s).unwrap().contains("MARKER-change-words"));
}
