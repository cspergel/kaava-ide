//! The change-request and mockups contract (docs/plans/2026-11-29-change-requests-and-mockups.md,
//! §3 and §5; [`FEATURE_COS_CHANGES`], [`FEATURE_MOCKUPS`]; task CM-A0), shared with the frontend
//! through `fixtures/cos_change_msgs.json`:
//! - each entry parses, and that value serializes to exactly the entry (nothing renamed, dropped
//!   or added); the client's messages and the small replies parse to exactly the value here;
//! - a v1 client, and a reader from before this plan, are unchanged: the old shapes serialize as
//!   before, and an older reader's copy of the types reads the new messages with the new fields
//!   ignored, the new states unknown and the new report kinds other;
//! - the lead's own files (`plan_v2_changes_sample.md`, `cos_mockups_index.md`,
//!   `cos_review_look.md`, `cos_change_reports.jsonl`) hold the shapes the readers (CM-A1 to
//!   CM-A7) are built against, and agree with what the fixture says the supervisor sends.
//!
//! In a file of its own, so the other fixture files' counts stay as they are.
use std::collections::{BTreeMap, BTreeSet};

use kaava_ipc::{
    ClientMsg, FEATURE_COS_CHANGES, FEATURE_MOCKUPS, ServerMsg,
    cos::{ChangeMismatchKind, CosGoal, CosReview, CosReviews, CosState, Criterion, LookNote, LookVerdict, MAX_LOOK_NOTE_CHARS, MAX_LOOK_NOTES, MAX_LOOK_SCREENS, MAX_MOCKUPS, NotifiedTicket, NotifyHow, ReportKind, ReportLine, ReviewScore, SCORE_MAX, SCORE_MIN, ScoreAxis, Severity},
    mockups::{CaptureRefusal, CaptureTarget, ImageRefusal, InboxEntry, InboxEntryState, InboxFrom, InboxRefusal, MockupFileKind},
    plan::{BuildPlan, ChangeKind, ChangeState, PlanFrontier, PlanPhase, PlanTask, Resplit, TaskKind, TaskState, V2_CHANGE_IDS_MAX, V2_CHANGES_MAX, V2_SUMMARY_MAX, V2_TASK_MOCKUPS_MAX, V2_WHY_MAX},
};
use serde_json::{Value, json};

const FIXTURE: &str = include_str!("../fixtures/cos_change_msgs.json");
const PLAN_MD: &str = include_str!("../fixtures/plan_v2_changes_sample.md");
const INDEX_MD: &str = include_str!("../fixtures/cos_mockups_index.md");
const REVIEW_MD: &str = include_str!("../fixtures/cos_review_look.md");
const REPORTS: &str = include_str!("../fixtures/cos_change_reports.jsonl");

const APP: &str = r"C:\Work\App";
const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";

fn entries(side: &str) -> Vec<(String, Value)> {
    let raw: Value = serde_json::from_str(FIXTURE).unwrap();
    raw[side].as_array().unwrap().iter().map(|e| (e["name"].as_str().unwrap().to_owned(), e["json"].clone())).collect()
}

fn entry(side: &str, name: &str) -> Value {
    entries(side).into_iter().find(|(n, _)| n == name).unwrap_or_else(|| panic!("no {side} entry {name}")).1
}

/// The first fenced block opening with `fence` in `md`, its body.
fn block<'a>(md: &'a str, fence: &str) -> &'a str {
    let start = md.find(fence).unwrap_or_else(|| panic!("no {fence}")) + fence.len();
    let body = &md[start..];
    let body = &body[body.find('\n').unwrap() + 1..];
    &body[..body.find("\n```").unwrap()]
}

fn client(name: &str) -> ClientMsg {
    match name {
        "inbox_stage_path" => ClientMsg::InboxStage { project: APP.into(), from: InboxFrom::Path(r"C:\Work\Drop\themes-v2.png".into()), name: "themes-v2.png".into() },
        "inbox_stage_bytes" => ClientMsg::InboxStage { project: APP.into(), from: InboxFrom::Bytes(PNG.into()), name: "pasted.png".into() },
        "inbox_remove" => ClientMsg::InboxRemove { id: "ib-20261129-140200-a1b2c3d4".into() },
        "image_read" => ClientMsg::ImageRead { project: APP.into(), path: "docs/cos/mockups/2026-11-29-themes.png".into() },
        "image_read_capture" => ClientMsg::ImageRead { project: APP.into(), path: "capture:cap-20261129-151000".into() },
        "capture_allow" => ClientMsg::CaptureAllow { project: APP.into(), origin: "http://localhost:5173".into() },
        "capture_url" => ClientMsg::Capture { project: APP.into(), target: CaptureTarget::Url("http://localhost:5173/settings".into()), w: 1440, h: 900, screen: Some("settings".into()) },
        "capture_file" => ClientMsg::Capture { project: APP.into(), target: CaptureTarget::File(r"C:\Work\App\docs\cos\mockups\2026-11-28-account-narrow.html".into()), w: 390, h: 844, screen: None },
        "capture_hand" => ClientMsg::CaptureHand { id: "cap-20261129-151000".into() },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

/// The small replies, exactly; `None` for the large ones (checked field by field below).
fn server(name: &str) -> Option<ServerMsg> {
    let s = |v: &str| Some(v.to_owned());
    Some(match name {
        "inbox_staged" => ServerMsg::InboxStaged {
            project: APP.into(),
            name: "themes-v2.png".into(),
            id: s("ib-20261129-140200-a1b2c3d4"),
            path: s(r"C:\Kaava\data\inbox\p-3f2a\20261129-140200-a1b2c3d4.png"),
            sha256: s("a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f90"),
            bytes: Some(1_258_291),
            kind: Some(MockupFileKind::Png),
            w: Some(1536),
            h: Some(1024),
            refused: None,
        },
        "inbox_staged_html" => ServerMsg::InboxStaged {
            project: APP.into(),
            name: "account-narrow.html".into(),
            id: s("ib-20261129-140210-0f1e2d3c"),
            path: s(r"C:\Kaava\data\inbox\p-3f2a\20261129-140210-0f1e2d3c.html"),
            sha256: s("0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c4b5a69788796a5b4c3d2e1f0"),
            bytes: Some(38_912),
            kind: Some(MockupFileKind::Html),
            w: None,
            h: None,
            refused: None,
        },
        "inbox_staged_refused" => ServerMsg::InboxStaged { project: APP.into(), name: "brief.pdf".into(), id: None, path: None, sha256: None, bytes: None, kind: None, w: None, h: None, refused: Some(InboxRefusal::WrongType) },
        "inbox_state" => ServerMsg::InboxState {
            project: APP.into(),
            entries: vec![
                InboxEntry { id: "ib-20261129-140200-a1b2c3d4".into(), name: Some("themes-v2.png".into()), state: InboxEntryState::Copied, copied_to: Some("docs/cos/mockups/2026-11-29-themes.png".into()) },
                InboxEntry { id: "ib-20261129-140210-0f1e2d3c".into(), name: Some("account-narrow.html".into()), state: InboxEntryState::Staged, copied_to: None },
                InboxEntry { id: "ib-20261127-090000-99aa88bb".into(), name: None, state: InboxEntryState::Staged, copied_to: None },
            ],
        },
        "inbox_state_empty" => ServerMsg::InboxState { project: r"C:\Work\New".into(), entries: vec![] },
        "image" => ServerMsg::Image { project: APP.into(), path: "docs/cos/mockups/2026-11-29-themes.png".into(), mime: s("image/png"), data: s(PNG), text: None, w: Some(1536), h: Some(1024), refused: None },
        "image_html" => ServerMsg::Image {
            project: APP.into(),
            path: "docs/cos/mockups/2026-11-28-account-narrow.html".into(),
            mime: s("text/html"),
            data: None,
            text: s(r#"<!doctype html><html><head><link rel="stylesheet" href="https://cdn.example.com/x.css"></head><body><main data-zone="account">Account</main></body></html>"#),
            w: None,
            h: None,
            refused: None,
        },
        "image_refused" => ServerMsg::Image { project: APP.into(), path: "src/secret.png".into(), mime: None, data: None, text: None, w: None, h: None, refused: Some(ImageRefusal::OutsideRoots) },
        "captured" => ServerMsg::Captured { project: APP.into(), id: Some("cap-20261129-151000".into()), at: Some(1_795_965_000_000), w: Some(1440), h: Some(900), screen: Some("settings".into()), refused: None },
        "captured_refused" => ServerMsg::Captured { project: APP.into(), id: None, at: None, w: None, h: None, screen: None, refused: Some(CaptureRefusal::NotLocal) },
        "cos_changes" | "cos_mockups_error" | "plan_changes" => return None,
        other => panic!("fixture entry {other:?} has no expected value"),
    })
}

#[test]
fn the_change_messages_match_the_shared_fixture_both_ways() {
    assert_eq!((FEATURE_COS_CHANGES, FEATURE_MOCKUPS), ("cos_changes", "mockups"));
    for (name, j) in entries("client") {
        assert_eq!(serde_json::from_value::<ClientMsg>(j.clone()).unwrap_or_else(|e| panic!("{name}: {e}")), client(&name), "{name}: parse");
        assert_eq!(serde_json::to_value(client(&name)).unwrap(), j, "{name}: serialize");
    }
    for (name, j) in entries("server") {
        let got = serde_json::from_value::<ServerMsg>(j.clone()).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(serde_json::to_value(&got).unwrap(), j, "{name}: sent again, exactly the entry");
        if let Some(want) = server(&name) {
            assert_eq!(got, want, "{name}: parse");
        }
    }
}

fn cos(name: &str) -> CosState {
    let ServerMsg::Cos { cos } = serde_json::from_value(entry("server", name)).unwrap() else { panic!("{name}: not a cos") };
    *cos
}

fn plan_msg() -> (BuildPlan, PlanFrontier) {
    let ServerMsg::Plan { plan, frontier, .. } = serde_json::from_value(entry("server", "plan_changes")).unwrap() else { panic!("not a plan") };
    (*plan.unwrap(), *frontier.unwrap())
}

/// The large entries land in the right fields (the round trip above proves nothing is lost).
#[test]
fn the_cos_and_plan_entries_say_what_the_plan_describes() {
    let c = cos("cos_changes");
    let g = &c.goals[0];
    // §3.4: every new kind, in the leads' order, with its own fields.
    let kinds: Vec<ReportKind> = g.reports.iter().flat_map(|r| r.recent.iter().map(|l| l.kind)).collect();
    use ReportKind as K;
    assert_eq!(kinds, [K::ChangePlan, K::ChangeNotified, K::Rescout, K::ChangeApplied, K::ChangePlan, K::LookQuestion, K::Feasibility]);
    let lines: Vec<&ReportLine> = g.reports.iter().flat_map(|r| r.recent.iter()).collect();
    let plan = lines[0];
    assert_eq!((plan.id.as_deref(), plan.change.as_deref(), plan.rev, plan.ack, plan.unaffected), (Some("C1"), Some("C1"), Some(2), true, Some(9)));
    assert_eq!((plan.reopened.len(), plan.added.len(), plan.cancelled.as_slice()), (2, 2, ["T07".to_owned()].as_slice()));
    assert_eq!(plan.resplit, [Resplit { from: "T04".into(), into: vec!["T10".into(), "T11".into()] }]);
    assert_eq!(lines[1].tickets, [NotifiedTicket { ticket: "T05".into(), how: NotifyHow::Finishing }, NotifiedTicket { ticket: "T07".into(), how: NotifyHow::Stopped }]);
    assert_eq!(lines[2].sections, ["interfaces#themes"]);
    assert!(lines[4].design_pass && !lines[4].ack, "a look-only change at Plan, then go goes ahead");
    assert_eq!((lines[5].id.as_deref(), lines[5].ack, lines[5].screen.as_deref(), lines[5].mockup.as_deref()), (Some("Q4"), true, Some("themes"), Some("mockups/2026-11-29-themes.png")));
    let feas = lines[6];
    assert_eq!((feas.criteria.len(), feas.gaps.len()), (5, 4));
    assert!(feas.criteria.iter().all(|c| (SCORE_MIN..=SCORE_MAX).contains(&c.score) && c.reason.is_some()));
    // The two axes' scores, and the Look row: its own list, never merged into either axis.
    let (std, spec) = (g.reviews.standards.as_ref().unwrap(), g.reviews.spec.as_ref().unwrap());
    assert_eq!((std.scores[0].axis, std.scores[0].criteria.len()), (ScoreAxis::Usability, 6));
    assert_eq!((spec.scores[0].axis, spec.scores[0].criteria.len()), (ScoreAxis::Look, 5));
    let verdicts: Vec<(&str, LookVerdict, usize, bool, bool)> = g.reviews.look.iter().map(|p| (p.screen.as_str(), p.verdict, p.notes.len(), p.mockup_found, p.shot_found)).collect();
    assert_eq!(verdicts, [("themes", LookVerdict::Close, 2, true, true), ("settings", LookVerdict::Matches, 0, true, true), ("account-narrow", LookVerdict::NoShot, 0, true, false)]);
    // §3.2: the spec's revision and its frozen copies; a gap and an edited frozen file shown.
    assert_eq!(g.spec_rev.as_ref().map(|s| (s.rev, s.frozen.len(), s.gaps.len())), Some((2, 1, 0)));
    let other = c.goals[1].spec_rev.as_ref().unwrap();
    assert_eq!((other.rev, other.frozen[0].edited, other.gaps.as_slice()), (3, true, [2].as_slice()));
    // §2.4: the change history, newest first, with Kaava's state and its mismatch.
    let ch: Vec<(&str, ChangeState)> = g.changes.iter().map(|c| (c.id.as_str(), c.state)).collect();
    assert_eq!(ch, [("C2", ChangeState::Replanning), ("C1", ChangeState::Applied)]);
    let m = &g.changes[1].mismatches[0];
    assert_eq!((m.kind, m.list.as_deref(), m.said, m.found), (ChangeMismatchKind::Counts, Some("added"), Some(2), Some(1)));
    assert_eq!((g.dangling_changes[0].task.as_str(), g.dangling_changes[0].change.as_str()), ("T09", "C9"));
    // §2.8: counts over time, never a percentage; the scores as totals a client divides.
    let themes: Vec<(LookVerdict, u32)> = g.look_history.iter().filter(|h| h.screen == "themes").map(|h| (h.verdict, h.notes)).collect();
    assert_eq!(themes, [(LookVerdict::Differs, 5), (LookVerdict::Close, 2)]);
    assert_eq!((g.look_history[1].scores[0].total, g.look_history[1].scores[0].criteria), (20, 5));
    // §3.3: one current mockup per screen here; the superseded one kept; a missing file said so.
    let current: Vec<&str> = c.mockups.iter().filter(|m| m.current).map(|m| m.screen.as_str()).collect();
    assert_eq!(current, ["themes", "settings", "account-narrow", "login"]);
    assert!(c.mockups.iter().any(|m| m.superseded_by.is_some() && !m.current));
    assert!(c.mockups.iter().any(|m| m.missing && m.bytes == 0));
    assert_eq!(c.mockups[3].kind, MockupFileKind::Html);
    assert!(c.mockups[3].w.is_none(), "an HTML mockup has no pixel size of its own");
    // Shots: one taken before its mockup changed, one unnamed (no screen, never guessed).
    assert!(c.shots.iter().any(|s| s.before_mockup));
    assert!(c.shots.iter().any(|s| s.screen.is_none() && s.ticket.is_none()));
    assert!(cos("cos_mockups_error").mockups_error.is_some());

    // §3.1: the plan's states, fields and changes; the frontier's cancelled rules.
    let (p, f) = plan_msg();
    let state = |id: &str| p.tasks.iter().find(|t| t.id == id).unwrap();
    assert_eq!((state("T05").state, state("T05").merged.as_deref()), (TaskState::Reopened, Some("a1b2c3d")), "a reopened ticket keeps its old merge as evidence");
    assert_eq!((state("T07").state, state("T07").why.as_deref()), (TaskState::Cancelled, Some("font picker dropped (C1)")));
    assert_eq!((state("T04").split_into.len(), state("T10").split_from.as_deref()), (2, Some("T04")));
    assert_eq!((state("T12").kind, state("T12").mockups.as_slice()), (Some(TaskKind::DesignPass), ["themes".to_owned()].as_slice()));
    assert_eq!(p.phases[0].spec_rev, Some(2));
    assert_eq!(p.changes.iter().map(|c| (c.id.as_str(), c.kind, c.state)).collect::<Vec<_>>(), [("C1", Some(ChangeKind::Feature), Some(ChangeState::Applied)), ("C2", Some(ChangeKind::Design), Some(ChangeState::Replanning))]);
    assert_eq!(f.cancelled, ["T04", "T07"]);
    assert!(!f.ready.iter().any(|r| f.cancelled.contains(r)), "a cancelled ticket is never Ready");
    assert_eq!((f.waits_on_cancelled[0].id.as_str(), f.waits_on_cancelled[0].on.as_str()), ("T08", "T07"));
    assert!(f.ready.contains(&"T05".to_owned()), "a reopened ticket is Ready like a not-started one");
}

/// A protocol-v1 client and a desktop from before this plan are unchanged: the shapes they knew
/// serialize exactly as before (every addition is absent when empty).
#[test]
fn a_v1_client_is_unchanged_by_the_change_fields() {
    assert_eq!(serde_json::to_value(PlanTask::new("1.1", "1", "Schema", TaskState::Done)).unwrap(), json!({"id": "1.1", "phase": "1", "name": "Schema", "state": "done"}));
    assert_eq!(serde_json::to_value(PlanPhase { id: "1".into(), name: "P".into(), ..PlanPhase::default() }).unwrap(), json!({"id": "1", "name": "P"}));
    assert_eq!(serde_json::to_value(BuildPlan::default()).unwrap(), json!({"phases": [], "tasks": []}));
    assert_eq!(serde_json::to_value(PlanFrontier::default()).unwrap(), json!({}));
    let line = ReportLine { kind: ReportKind::Done, ticket: Some("T02".into()), outcome: Some("Merged.".into()), ..ReportLine::default() };
    assert_eq!(serde_json::to_value(&line).unwrap(), json!({"kind": "done", "ticket": "T02", "outcome": "Merged."}));
    assert_eq!(serde_json::to_value(CosReviews::default()).unwrap(), json!({}));
    assert_eq!(serde_json::to_value(CosReview { file: "r.md".into(), ..CosReview::default() }).unwrap(), json!({"file": "r.md"}));
    assert_eq!(serde_json::to_value(CosGoal { slug: "g".into(), ..CosGoal::default() }).unwrap(), json!({"slug": "g", "reviews": {}}));
    // The cos_msgs.json fixture (before this plan) still parses and is sent again exactly.
    let old: Value = serde_json::from_str(include_str!("../fixtures/cos_msgs.json")).unwrap();
    for e in old["server"].as_array().unwrap() {
        let m: ServerMsg = serde_json::from_value(e["json"].clone()).unwrap();
        assert_eq!(serde_json::to_value(m).unwrap(), e["json"], "{}", e["name"]);
    }
}

/// An older reader (kaava-native's copy, a desktop or phone one version behind) reads every new
/// message as before: new fields ignored, the new plan states unknown, the new report kinds other,
/// and no message fails. Its types are copied here as they were before this plan.
#[test]
fn an_older_reader_ignores_the_new_fields_states_and_kinds() {
    #[derive(serde::Deserialize, Debug, PartialEq, Clone, Copy)]
    #[serde(rename_all = "snake_case")]
    enum OldState {
        NotStarted,
        Working,
        NeedsYou,
        InReview,
        Done,
        Failed,
        #[serde(other)]
        Unknown,
    }
    #[derive(serde::Deserialize, Debug, PartialEq, Clone, Copy)]
    #[serde(rename_all = "snake_case")]
    enum OldKind {
        Started,
        Done,
        Failed,
        Blocked,
        Retry,
        NeedsYou,
        Heartbeat,
        Budget,
        Final,
        Replan,
        Scope,
        Reroute,
        Outside,
        Phase,
        #[serde(other)]
        Other,
    }
    #[derive(serde::Deserialize, Debug)]
    struct OldTask {
        id: String,
        state: OldState,
        #[serde(default)]
        after: Vec<String>,
        merged: Option<String>,
    }
    #[derive(serde::Deserialize, Debug)]
    struct OldPlan {
        phases: Vec<serde_json::Map<String, Value>>,
        tasks: Vec<OldTask>,
    }
    #[derive(serde::Deserialize, Debug)]
    struct OldFrontier {
        #[serde(default)]
        ready: Vec<String>,
        #[serde(default)]
        blocked: Vec<Value>,
    }
    #[derive(serde::Deserialize, Debug)]
    struct OldLine {
        kind: OldKind,
        outcome: Option<String>,
        id: Option<String>,
        #[serde(default)]
        ack: bool,
    }
    #[derive(serde::Deserialize, Debug)]
    struct OldLead {
        lead: String,
        #[serde(default)]
        recent: Vec<OldLine>,
    }
    #[derive(serde::Deserialize, Debug)]
    struct OldReview {
        file: String,
        #[serde(default)]
        findings: Vec<Value>,
    }
    #[derive(serde::Deserialize, Debug, Default)]
    struct OldReviews {
        standards: Option<OldReview>,
        spec: Option<OldReview>,
    }
    #[derive(serde::Deserialize, Debug)]
    struct OldGoal {
        slug: String,
        #[serde(default)]
        reports: Vec<OldLead>,
        #[serde(default)]
        reviews: OldReviews,
    }
    #[derive(serde::Deserialize, Debug)]
    struct OldCos {
        project: String,
        #[serde(default)]
        goals: Vec<OldGoal>,
    }
    #[derive(serde::Deserialize, Debug)]
    #[serde(tag = "type", rename_all = "snake_case")]
    enum OldMsg {
        Plan { plan: Option<OldPlan>, frontier: Option<OldFrontier> },
        Cos { cos: OldCos },
    }

    // The plan with `reopened` and `cancelled`: the states unknown, nothing else lost or refused.
    let OldMsg::Plan { plan, frontier } = serde_json::from_value::<OldMsg>(entry("server", "plan_changes")).unwrap() else { panic!("not a plan") };
    let plan = plan.unwrap();
    assert_eq!(plan.phases.len(), 1);
    let states: BTreeMap<&str, OldState> = plan.tasks.iter().map(|t| (t.id.as_str(), t.state)).collect();
    assert_eq!(plan.tasks.len(), 10, "no task dropped");
    for id in ["T04", "T05", "T06", "T07"] {
        assert_eq!(states[id], OldState::Unknown, "{id}");
    }
    assert_eq!((states["T01"], states["T08"]), (OldState::Done, OldState::NotStarted));
    let t05 = plan.tasks.iter().find(|t| t.id == "T05").unwrap();
    assert_eq!((t05.after.as_slice(), t05.merged.as_deref()), (["T01".to_owned()].as_slice(), Some("a1b2c3d")));
    let frontier = frontier.unwrap();
    assert_eq!((frontier.ready.len(), frontier.blocked.len()), (3, 4));

    // The cos message: the new kinds read as other, their ids and acks kept (an older Kaava still
    // shows a waiting card for them); the new goal and state fields ignored.
    let OldMsg::Cos { cos } = serde_json::from_value::<OldMsg>(entry("server", "cos_changes")).unwrap() else { panic!("not a cos") };
    assert_eq!((cos.project.as_str(), cos.goals.len()), (APP, 2));
    let g = &cos.goals[0];
    assert_eq!(g.slug, "settings-page");
    let lines: Vec<&OldLine> = g.reports.iter().flat_map(|r| r.recent.iter()).collect();
    assert_eq!(lines.len(), 7);
    assert!(lines.iter().all(|l| l.kind == OldKind::Other && l.outcome.is_some()));
    assert_eq!(lines.iter().filter(|l| l.ack).map(|l| l.id.as_deref().unwrap()).collect::<Vec<_>>(), ["C1", "Q4"]);
    assert_eq!(g.reports.iter().map(|r| r.lead.as_str()).collect::<Vec<_>>(), ["kaava-lead", "kaava-ui-lead"]);
    let r = &g.reviews;
    assert_eq!((r.standards.as_ref().unwrap().findings.len(), r.spec.as_ref().unwrap().file.as_str()), (1, "docs/cos/settings-page/reviews/spec.md"));
    let OldMsg::Cos { cos } = serde_json::from_value::<OldMsg>(entry("server", "cos_mockups_error")).unwrap() else { panic!("not a cos") };
    assert!(cos.goals.is_empty());

    // This build's own types read a word a later build adds as unknown, and the rest as usual.
    let later = |v: Value| serde_json::from_value::<ReportLine>(v).unwrap();
    assert_eq!(later(json!({"kind": "change_merged", "change": "C1", "rev": 2, "outcome": "x"})).kind, ReportKind::Other);
    assert_eq!(later(json!({"kind": "change_notified", "tickets": [{"ticket": "T05", "how": "paused"}]})).tickets[0].how, NotifyHow::Unknown);
    // The new messages are new types: an older client skips them (it doesn't know the tag), and
    // they are never in an older message.
    for (name, j) in entries("server") {
        let t = j["type"].as_str().unwrap();
        assert!(["cos", "plan", "inbox_staged", "inbox_state", "image", "captured"].contains(&t), "{name}");
    }
}

/// The forward-compatible enums read a word this build doesn't know as unknown; the refusals and
/// what a client sends stay strict.
#[test]
fn unknown_words_read_as_unknown_or_are_refused() {
    let word = |s: &str| json!(s);
    assert_eq!(serde_json::from_value::<TaskState>(word("paused")).unwrap(), TaskState::Unknown);
    assert_eq!(serde_json::from_value::<TaskState>(word("reopened")).unwrap(), TaskState::Reopened);
    assert_eq!(serde_json::from_value::<TaskState>(word("cancelled")).unwrap(), TaskState::Cancelled);
    assert_eq!(serde_json::from_value::<TaskKind>(word("spike")).unwrap(), TaskKind::Unknown);
    assert_eq!(serde_json::from_value::<ChangeKind>(word("refactor")).unwrap(), ChangeKind::Unknown);
    assert_eq!(serde_json::from_value::<ChangeState>(word("parked")).unwrap(), ChangeState::Unknown);
    assert_eq!(serde_json::from_value::<ChangeMismatchKind>(word("odd")).unwrap(), ChangeMismatchKind::Unknown);
    assert_eq!(serde_json::from_value::<NotifyHow>(word("paused")).unwrap(), NotifyHow::Unknown);
    assert_eq!(serde_json::from_value::<ScoreAxis>(word("delight")).unwrap(), ScoreAxis::Unknown);
    assert_eq!(serde_json::from_value::<LookVerdict>(word("perfect")).unwrap(), LookVerdict::Unknown);
    assert_eq!(serde_json::from_value::<MockupFileKind>(word("avif")).unwrap(), MockupFileKind::Unknown);
    assert_eq!(serde_json::from_value::<InboxEntryState>(word("expired")).unwrap(), InboxEntryState::Unknown);
    // Strict: a refusal is acted on as told; what a client sends is never guessed.
    assert!(serde_json::from_value::<InboxRefusal>(word("busy")).is_err());
    assert!(serde_json::from_value::<ImageRefusal>(word("busy")).is_err());
    assert!(serde_json::from_value::<CaptureRefusal>(word("busy")).is_err());
    assert!(serde_json::from_value::<ClientMsg>(json!({"type": "inbox_stage", "project": APP, "from": {"url": "https://example.com/x.png"}, "name": "x.png"})).is_err(), "Kaava never fetches a URL");
    assert!(serde_json::from_value::<ClientMsg>(json!({"type": "inbox_stage", "project": APP, "name": "x.png"})).is_err(), "a file comes from a path or bytes");
    assert!(serde_json::from_value::<ClientMsg>(json!({"type": "capture", "project": APP, "target": {"host": "example.com"}, "w": 1, "h": 1})).is_err());
    assert!(serde_json::from_value::<ClientMsg>(json!({"type": "capture", "project": APP, "target": {"url": "http://localhost"}})).is_err(), "a size is never assumed");
    // Every word of the enums, as the fixtures and the plan spell them.
    for (w, s) in [("not_started", TaskState::NotStarted), ("reopened", TaskState::Reopened), ("cancelled", TaskState::Cancelled)] {
        assert_eq!(serde_json::to_value(s).unwrap(), word(w));
    }
    assert_eq!(serde_json::to_value([TaskKind::Build, TaskKind::DesignPass]).unwrap(), json!(["build", "design_pass"]));
    assert_eq!(serde_json::to_value([ChangeKind::Feature, ChangeKind::Design, ChangeKind::ScopeCut, ChangeKind::Other]).unwrap(), json!(["feature", "design", "scope_cut", "other"]));
    assert_eq!(serde_json::to_value([ChangeState::Sent, ChangeState::Replanning, ChangeState::Waiting, ChangeState::Applied, ChangeState::Declined]).unwrap(), json!(["sent", "replanning", "waiting", "applied", "declined"]));
    use ReportKind as K;
    assert_eq!(serde_json::to_value([K::ChangePlan, K::ChangeNotified, K::Rescout, K::ChangeApplied, K::LookQuestion, K::Feasibility]).unwrap(), json!(["change_plan", "change_notified", "rescout", "change_applied", "look_question", "feasibility"]));
    assert_eq!(serde_json::to_value([NotifyHow::Stopped, NotifyHow::Finishing, NotifyHow::Rebriefed]).unwrap(), json!(["stopped", "finishing", "rebriefed"]));
    assert_eq!(serde_json::to_value([LookVerdict::Matches, LookVerdict::Close, LookVerdict::Differs, LookVerdict::NoShot]).unwrap(), json!(["matches", "close", "differs", "no_shot"]));
    let kinds = [MockupFileKind::Png, MockupFileKind::Jpeg, MockupFileKind::Webp, MockupFileKind::Gif, MockupFileKind::Svg, MockupFileKind::Html];
    assert_eq!(serde_json::to_value(kinds).unwrap(), json!(["png", "jpeg", "webp", "gif", "svg", "html"]));
    // Which kinds wait (CM-A7, §2.4's table): by kind, `change_plan` at Ask only, `look_question` at
    // every level; the others never.
    use kaava_ipc::cos::Leeway as L;
    let new = [K::ChangePlan, K::ChangeNotified, K::Rescout, K::ChangeApplied, K::LookQuestion, K::Feasibility];
    let waits = |l: L| new.iter().copied().filter(|k| l.waits(*k)).collect::<Vec<_>>();
    assert_eq!((waits(L::Ask), waits(L::Plan), waits(L::Goal)), (vec![K::ChangePlan, K::LookQuestion], vec![K::LookQuestion], vec![K::LookQuestion]));
}

/// CM11: a `change_plan` waits exactly at §2.4's levels: at Ask always; at Plan, then go, when it
/// cancels a ticket or reopens a merged (`done`, or with a `merged` commit) one; at Goal-level
/// never. Re-splits, additions and reopening a not-yet-merged ticket go ahead.
#[test]
fn a_change_plan_waits_by_the_leeway_and_what_it_says() {
    use kaava_ipc::{
        cos::{Leeway as L, ReportKind as K, ReportLine},
        plan::{BuildPlan, PlanTask, TaskState},
    };
    let line = |reopened: &[&str], cancelled: &[&str], added: &[&str]| ReportLine {
        kind: K::ChangePlan,
        reopened: reopened.iter().map(|s| (*s).to_owned()).collect(),
        cancelled: cancelled.iter().map(|s| (*s).to_owned()).collect(),
        added: added.iter().map(|s| (*s).to_owned()).collect(),
        ..ReportLine::default()
    };
    let plan = BuildPlan {
        tasks: vec![
            PlanTask::new("T01", "S1", "done", TaskState::Done),
            PlanTask { merged: Some("abc".into()), ..PlanTask::new("T02", "S1", "reopened, merged before", TaskState::Reopened) },
            PlanTask::new("T03", "S1", "working", TaskState::Working),
        ],
        ..BuildPlan::default()
    };
    let p = Some(&plan);
    let cases: [(ReportLine, [bool; 3]); 6] = [
        (line(&[], &["T03"], &[]), [true, true, false]),
        (line(&["T01"], &[], &[]), [true, true, false]),
        (line(&["T02"], &[], &[]), [true, true, false]),
        (line(&["T03"], &[], &["T09"]), [true, false, false]),
        (line(&[], &[], &["T09"]), [true, false, false]),
        (line(&["T99"], &[], &[]), [true, false, false]),
    ];
    for (l, want) in &cases {
        let got = [L::Ask, L::Plan, L::Goal].map(|lv| lv.waits_line(l, p));
        assert_eq!(&got, want, "{:?} {:?} {:?}", l.reopened, l.cancelled, l.added);
    }
    // With no plan, a reopened ticket's state isn't known: only cancellations decide at Plan.
    assert!(!L::Plan.waits_line(&line(&["T01"], &[], &[]), None) && L::Plan.waits_line(&line(&[], &["T03"], &[]), None));
    // A look question waits everywhere; a feasibility line nowhere; an old kind as before.
    let k = |kind| ReportLine { kind, ..ReportLine::default() };
    for lv in [L::Ask, L::Plan, L::Goal] {
        assert!(lv.waits_line(&k(K::LookQuestion), p) && !lv.waits_line(&k(K::Feasibility), p) && !lv.waits_line(&k(K::ChangeApplied), p));
        assert_eq!(lv.waits_line(&k(K::Scope), p), lv.waits(K::Scope));
    }
}

/// A Look row as compared: screen, mockup, shot, verdict, notes.
type LookRow = (String, Option<String>, Option<String>, LookVerdict, Vec<LookNote>);

/// The lead's own files, as the readers will meet them, against the plan's limits and the
/// fixture's messages.
#[test]
fn the_leads_files_hold_their_shapes() {
    // The plan: its block reads as the wire's plan (the same names), and is the fixture's plan.
    let raw: Value = serde_json::from_str(block(PLAN_MD, "```json")).unwrap();
    assert_eq!(raw["schema"], "kaava.build-plan/2");
    let read: BuildPlan = serde_json::from_value(raw).unwrap();
    let (sent, _) = plan_msg();
    assert_eq!(read.tasks, sent.tasks);
    assert_eq!((read.phases, read.changes.clone(), read.revisions, read.cos), (sent.phases, sent.changes, sent.revisions, sent.cos));
    assert!(read.changes.len() <= V2_CHANGES_MAX);
    for c in &read.changes {
        assert!(c.id.starts_with('C') && c.summary.as_ref().is_none_or(|s| s.chars().count() <= V2_SUMMARY_MAX));
        assert!([&c.reopened, &c.added, &c.cancelled].iter().all(|l| l.len() <= V2_CHANGE_IDS_MAX));
    }
    for t in &read.tasks {
        assert!(t.mockups.len() <= V2_TASK_MOCKUPS_MAX && t.why.as_ref().is_none_or(|w| w.chars().count() <= V2_WHY_MAX), "{}", t.id);
    }

    // The mockups index: strict JSON, at most 100 entries, one current per screen here, each file
    // of a type §3.3 reads, a supersedes / superseded_by pair that agrees.
    let idx: Value = serde_json::from_str(block(INDEX_MD, kaava_ipc::cos::MOCKUPS_FENCE)).unwrap();
    assert_eq!(idx["v"], 1);
    let list = idx["mockups"].as_array().unwrap();
    assert!(list.len() <= MAX_MOCKUPS);
    let mut current: BTreeMap<&str, u32> = BTreeMap::new();
    for m in list {
        let (screen, file) = (m["screen"].as_str().unwrap(), m["file"].as_str().unwrap());
        assert!(file.starts_with("mockups/") && [".png", ".jpg", ".jpeg", ".webp", ".gif", ".svg", ".html", ".htm"].iter().any(|e| file.ends_with(e)), "{file}");
        if m.get("superseded_by").is_none() {
            *current.entry(screen).or_default() += 1;
        }
    }
    assert!(current.values().all(|n| *n == 1));
    assert_eq!(list[0]["supersedes"], list[1]["file"]);
    assert_eq!(list[1]["superseded_by"], list[0]["file"]);
    // The supervisor's index (the fixture) is this one, in order, with what it read of each file.
    let c = cos("cos_changes");
    assert_eq!(c.mockups.iter().map(|m| (m.screen.as_str(), m.file.as_str(), m.current)).collect::<Vec<_>>(), list.iter().map(|m| (m["screen"].as_str().unwrap(), m["file"].as_str().unwrap(), m.get("superseded_by").is_none())).collect::<Vec<_>>());

    // The review block: `look` and `scores` beside `findings`; the limits of §3.5; the scores 1-5.
    let rv: Value = serde_json::from_str(block(REVIEW_MD, kaava_ipc::cos::REVIEW_FENCE)).unwrap();
    assert_eq!(rv["axis"], "spec");
    let look = rv["look"].as_array().unwrap();
    assert!(look.len() <= MAX_LOOK_SCREENS);
    for p in look {
        serde_json::from_value::<LookVerdict>(p["verdict"].clone()).unwrap();
        let notes: Vec<LookNote> = serde_json::from_value(p["notes"].clone()).unwrap();
        assert!(notes.len() <= MAX_LOOK_NOTES && notes.iter().all(|n| n.text.chars().count() <= MAX_LOOK_NOTE_CHARS && n.severity != Severity::Unknown));
    }
    let scores: Vec<ReviewScore> = serde_json::from_value(rv["scores"].clone()).unwrap();
    assert!(scores.iter().flat_map(|s| &s.criteria).all(|c| (SCORE_MIN..=SCORE_MAX).contains(&c.score)));
    // …and the fixture's Look row and spec scores are this block's, with `found` per file.
    let g = &c.goals[0];
    let sent_look: Vec<LookRow> = g.reviews.look.iter().map(|p| (p.screen.clone(), p.mockup.clone(), p.shot.clone(), p.verdict, p.notes.clone())).collect();
    let file_look: Vec<LookRow> = look
        .iter()
        .map(|p| (p["screen"].as_str().unwrap().to_owned(), p["mockup"].as_str().map(str::to_owned), p["shot"].as_str().map(str::to_owned), serde_json::from_value(p["verdict"].clone()).unwrap(), serde_json::from_value(p["notes"].clone()).unwrap()))
        .collect();
    assert_eq!(sent_look, file_look);
    assert_eq!(g.reviews.spec.as_ref().unwrap().scores, scores);

    // The report lines: one of each new kind (the two leads' files in one sample), each kind's
    // fields of the right shape, and the fixture's lines are these, in order.
    let lines: Vec<Value> = REPORTS.lines().filter(|l| !l.trim().is_empty()).map(|l| serde_json::from_str(l).unwrap()).collect();
    let kinds: Vec<ReportKind> = lines.iter().map(|l| serde_json::from_value(l["kind"].clone()).unwrap()).collect();
    assert!(!kinds.contains(&ReportKind::Other));
    let seen: BTreeSet<String> = lines.iter().map(|l| l["kind"].as_str().unwrap().to_owned()).collect();
    assert_eq!(seen, ["change_applied", "change_notified", "change_plan", "feasibility", "look_question", "rescout"].map(String::from).into_iter().collect());
    for l in &lines {
        assert_eq!(l["v"], 1);
        assert!(l["outcome"].as_str().is_some_and(|o| o.chars().count() <= kaava_ipc::cos::MAX_OUTCOME_CHARS));
        match l["kind"].as_str().unwrap() {
            "change_plan" => {
                assert_eq!(l["id"], l["change"], "a change's id is its change id");
                let _: Vec<Resplit> = serde_json::from_value(l["resplit"].clone()).unwrap();
            }
            "change_notified" => {
                let t: Vec<NotifiedTicket> = serde_json::from_value(l["tickets"].clone()).unwrap();
                assert!(t.iter().all(|t| t.how != NotifyHow::Unknown));
            }
            "look_question" => assert!(l["id"].as_str().unwrap().starts_with('Q') && l["ack"] == true),
            "feasibility" => {
                let c: Vec<Criterion> = serde_json::from_value(l["criteria"].clone()).unwrap();
                assert!(c.iter().all(|c| (SCORE_MIN..=SCORE_MAX).contains(&c.score) && c.reason.is_some()));
                assert!(!l["gaps"].as_array().unwrap().is_empty());
            }
            _ => {}
        }
    }
    let sent_kinds: Vec<ReportKind> = g.reports.iter().flat_map(|r| r.recent.iter().map(|l| l.kind)).collect();
    assert_eq!(sent_kinds, kinds);
    let sent_ids: Vec<Option<&str>> = g.reports.iter().flat_map(|r| r.recent.iter().map(|l| l.id.as_deref())).collect();
    assert_eq!(sent_ids, lines.iter().map(|l| l["id"].as_str()).collect::<Vec<_>>());
    // The lead's change_plan says 2 added; the plan has 1: the fixture's C1 shows that mismatch.
    assert_eq!(lines[0]["added"].as_array().unwrap().len(), 2);
    assert_eq!(read.changes[0].added.len(), 1);
}
