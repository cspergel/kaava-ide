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
    d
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

/// CS12 kept: a change record's words are read for its front matter only, and nothing of them is
/// in the message.
#[test]
fn a_change_record_is_read_for_its_front_matter_only() {
    let d = project();
    let s = build_it(d.path(), &mut Cache { spec_known_loaded: true, ..Cache::default() });
    assert!(!serde_json::to_string(&s).unwrap().contains("MARKER-change-words"));
}
