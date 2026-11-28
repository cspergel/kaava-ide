//! The readers over a whole folder (CS4, CS7, CS10, CS13): a goal's files on disk, a stand-in git.

use std::{
    path::Path,
    sync::atomic::{AtomicU32, Ordering},
};

use kaava_ipc::cos::{CosLeadTab, Freshness, Leeway, OfferTrigger, ReportState, TicketIssue};

use super::*;

/// git's stand-in: HEAD, each branch's commits not in the integration branch, the files changed.
struct FakeGit {
    head: Option<String>,
    ahead_calls: AtomicU32,
    diff_calls: AtomicU32,
}

impl CosGit for FakeGit {
    fn head(&self, _: &Path) -> Option<String> {
        self.head.clone()
    }
    fn ahead(&self, _: &Path, base: &str, tip: &str) -> Option<u32> {
        self.ahead_calls.fetch_add(1, Ordering::Relaxed);
        assert_eq!(base, "cos/offline-reading");
        match tip {
            "worktree-agent-a1" => Some(0),
            "worktree-agent-a2" => Some(2),
            _ => None,
        }
    }
    fn changed(&self, _: &Path, _: &str, _: &str) -> Option<Vec<String>> {
        self.diff_calls.fetch_add(1, Ordering::Relaxed);
        Some(vec!["src/cache.rs".into()])
    }
}

fn git() -> FakeGit {
    FakeGit { head: Some("ffff000".into()), ahead_calls: AtomicU32::new(0), diff_calls: AtomicU32::new(0) }
}

fn write(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel.replace('/', "\\"));
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

const PLAN: &str = r#"# Plan
```json
{"schema": "kaava.build-plan/2", "cos": {"folder": "docs/cos/offline-reading", "integration": "cos/offline-reading"},
 "phases": [{"id": "S1", "name": "Offline"}],
 "tasks": [
  {"id": "T01", "phase": "S1", "name": "Schema", "state": "done", "ticket": "docs/cos/offline-reading/tickets/01-schema.md", "branch": "worktree-agent-a1", "owner": "kaava-supervisor-lead"},
  {"id": "T02", "phase": "S1", "name": "Cache", "state": "working", "ticket": "docs/cos/offline-reading/tickets/02-cache.md", "branch": "worktree-agent-a2", "owner": "kaava-supervisor-lead", "tries": 3},
  {"id": "T05", "phase": "S1", "name": "Missing", "state": "not_started", "ticket": "docs/cos/offline-reading/tickets/05-missing.md", "owner": "kaava-docs-lead"}
 ]}
```
"#;

/// A whole goal: a project folder with a plan, a spec, tickets, a report, the reviews, a log, a pack
/// and a retro.
fn project() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    write(r, "docs/BUILD-PLAN.md", PLAN);
    let g = "docs/cos/offline-reading";
    write(r, &format!("{g}/spec.md"), "# Spec\n");
    write(r, &format!("{g}/tickets/01-schema.md"), "---\nid: T01\ntitle: Schema\n---\n## Goal\nx\n## Report\nMerged; used interfaces#cache and commands, and context/pitfalls.md.\n## Notes\nmodules\n");
    write(r, &format!("{g}/tickets/02-cache.md"), "---\nid: T02\n---\n## Report\n\n");
    write(r, &format!("{g}/tickets/03-stray.md"), "---\nid: T99\n---\n");
    write(r, &format!("{g}/tickets/04-notes.md"), "no front matter\n");
    write(
        r,
        &format!("{g}/reports/kaava-supervisor-lead.jsonl"),
        "{\"v\":1,\"at\":\"2026-11-28T14:00:00Z\",\"kind\":\"started\",\"ticket\":\"T01\",\"running\":1}\n\
         {\"v\":1,\"at\":\"2026-11-28T14:30:00Z\",\"kind\":\"done\",\"ticket\":\"T01\",\"running\":1,\"spawned\":[{\"tokens\":1000}]}\n\
         {\"v\":1,\"at\":\"2026-11-28T14:31:00Z\",\"kind\":\"replan\",\"id\":\"R1\",\"outcome\":\"Split T02\"}\n\
         not json\n",
    );
    write(r, &format!("{g}/reviews/standards.md"), "# Standards\n```kaava-review\n{\"axis\":\"standards\",\"findings\":[{\"severity\":\"high\",\"file\":\"src/cache.rs\",\"line\":40,\"text\":\"unwrap\"}],\"summary\":\"one\"}\n```\n");
    write(r, &format!("{g}/reviews/spec.md"), "# Spec review, no block\n");
    write(r, "docs/cos/log/index.md", "- [Cache](cache.md) — 2026-11-28\n");
    write(r, "docs/cos/log/cache.md", "- (2026-11-28) keyed by URL\n- undated\n");
    write(r, "docs/cos/log/retros/2026-11-28-tests.md", "```kaava-offer\n{\"id\": \"R3\", \"kind\": \"brief_tweak\", \"role\": \"implementer\", \"text\": \"run the crate's tests\"}\n```\n");
    write(r, "docs/cos/context/interfaces.md", "<!-- kaava-pack rev=a1b2c3d at=2026-11-28 -->\n- (2026-11-28) The cache — src/cache.rs:40\n");
    write(r, "docs/cos/context/commands.md", "<!-- kaava-pack rev=a1b2c3d at=2026-11-28 -->\n- `cargo test` — Cargo.toml\n");
    d
}

const NOW: u64 = 1_795_874_400_000 + 3_600_000; // 2026-11-28T15:00Z-ish: well past 2N of 14:31

fn build_at(dir: &Path, settings: &Settings, leads: &[CosLeadTab], tab: &dyn Fn(SessionId) -> Option<TabState>, hidden: &[String], cache: &mut Cache, g: &FakeGit) -> (CosState, Vec<Run>) {
    let plan_bytes = std::fs::read(dir.join("docs").join("BUILD-PLAN.md")).unwrap();
    let plan = crate::build_plan::parse_file(&plan_bytes, true).unwrap();
    let i = Inputs { project: dir, settings, plan: Some(&plan), leads, tab, now: NOW, hidden, effect: vec![], git: g, routing: vec![] };
    build(&i, cache)
}

#[test]
fn a_goal_reads_whole_and_honestly() {
    let d = project();
    let g = git();
    let mut cache = Cache::default();
    let settings = Settings { leeway: Some(Leeway::Ask), ..Settings::default() };
    let leads = [CosLeadTab { lead: "kaava-lead".into(), session_id: 1 }];
    let before = crate::cos::tests::tree_hash(d.path());
    let (s, runs) = build_at(d.path(), &settings, &leads, &|_| Some(TabState::Ended), &[], &mut cache, &g);
    assert!(s.found && runs.is_empty(), "no final line: no run");
    let goal = &s.goals[0];
    assert_eq!(goal.slug, "offline-reading");
    assert_eq!(goal.spec.as_deref(), Some("docs/cos/offline-reading/spec.md"));
    assert!(!goal.contracts);
    // Tickets: ids checked against the plan, the report's citations.
    let t: Vec<(Option<&str>, Option<TicketIssue>, bool)> = goal.tickets.iter().map(|t| (t.id.as_deref(), t.issue, t.report)).collect();
    assert_eq!(t, [(Some("T01"), None, true), (Some("T02"), None, false), (Some("T99"), Some(TicketIssue::NotInPlan), false), (None, Some(TicketIssue::NoId), false)]);
    assert_eq!(goal.tickets[0].cites, ["interfaces#cache", "commands", "pitfalls"], "the Notes section's word is no citation");
    assert_eq!(goal.missing, ["T05"]);
    // Reports: the file's lead, the plan's owner with no file, the client's tab lead.
    let r: Vec<(&str, ReportState)> = goal.reports.iter().map(|r| (r.lead.as_str(), r.state)).collect();
    assert_eq!(r, [("kaava-supervisor-lead", ReportState::Late), ("kaava-docs-lead", ReportState::NoReports), ("kaava-lead", ReportState::EndedNoFinal)]);
    let sup = &goal.reports[0];
    assert_eq!((sup.recent.len(), sup.bad_lines, sup.running), (3, 1, Some(1)));
    assert!(sup.recent[2].mismatch, "a replan at Ask without ack");
    // Reviews side by side; the spec's missing block named.
    assert_eq!(goal.reviews.standards.as_ref().unwrap().findings[0].line, Some(40));
    assert_eq!(goal.reviews.spec.as_ref().unwrap().error.as_ref().unwrap().message, "no ```kaava-review block");
    // Log, pack, merges, offers.
    assert_eq!((s.log.pages, s.log.undated), (1, 1));
    let fresh: Vec<(&str, Freshness)> = s.pack.sections.iter().map(|x| (x.name.as_str(), x.freshness)).collect();
    assert_eq!(fresh, [("commands", Freshness::Fresh), ("interfaces", Freshness::Stale)]);
    let merges: Vec<(&str, Option<u32>)> = s.merges.iter().map(|m| (m.task.as_str(), m.ahead)).collect();
    assert_eq!(merges, [("T01", Some(0)), ("T02", Some(2))]);
    let offers: Vec<(&str, Option<OfferTrigger>)> = s.offers.iter().map(|o| (o.id.as_str(), o.trigger)).collect();
    assert_eq!(offers, [("tries:T02", Some(OfferTrigger::Tries)), ("late:kaava-supervisor-lead", Some(OfferTrigger::LateReport)), ("stale:interfaces", Some(OfferTrigger::StalePack)), ("R3", None)]);
    // CS2: read only.
    assert_eq!(crate::cos::tests::tree_hash(d.path()), before, "Kaava wrote nothing in the project");
    // CS7: a second build reads no report byte and makes no git read again.
    let bytes = cache.report_bytes();
    let (s2, _) = build_at(d.path(), &settings, &leads, &|_| Some(TabState::Working), &["R3".into(), "tries:T02".into()], &mut cache, &g);
    assert_eq!(cache.report_bytes(), bytes);
    assert_eq!((g.ahead_calls.load(Ordering::Relaxed), g.diff_calls.load(Ordering::Relaxed)), (2, 1));
    assert_eq!(s2.offers.iter().map(|o| o.id.as_str()).collect::<Vec<_>>(), ["late:kaava-supervisor-lead", "stale:interfaces"], "the dismissed ones are hidden");
    assert_eq!(s2.goals[0].reports[2].state, ReportState::NoReports, "the tab works now: no report yet, not ended");
}

/// A final line: one run, its numbers from the reports and the plan (§2.10's Effect).
#[test]
fn a_final_line_is_one_run() {
    let d = project();
    write(d.path(), "docs/cos/offline-reading/reports/kaava-supervisor-lead.jsonl", "{\"at\":\"2026-11-28T14:00:00Z\",\"kind\":\"started\",\"ticket\":\"T01\"}\n{\"at\":\"2026-11-28T14:30:00Z\",\"kind\":\"done\",\"ticket\":\"T01\",\"spend\":{\"tokens\":5000}}\n{\"at\":\"2026-11-28T15:00:00Z\",\"kind\":\"final\"}\n");
    let g = git();
    let mut cache = Cache::default();
    let (_, runs) = build_at(d.path(), &Settings { leeway: Some(Leeway::Plan), ..Settings::default() }, &[], &|_| None, &[], &mut cache, &g);
    assert_eq!(runs.len(), 1);
    let r = &runs[0];
    assert_eq!(r.run, run_id("offline-reading", r.run.rsplit_once('@').unwrap().1.parse().unwrap()));
    assert!(!r.run.contains("offline"), "no goal words in state.db (CS12)");
    assert_eq!((r.level, r.tickets, r.median_merge_ms, r.tokens, r.est, r.reworked, r.findings), (Leeway::Plan, 1, Some(30 * 60_000), Some(5000), false, 1, 1));
}

/// No folder: found false, nothing read; a folder that is not plain is refused.
#[test]
fn no_folder_is_nothing_and_a_bad_folder_is_refused() {
    let d = tempfile::tempdir().unwrap();
    let g = git();
    let i = Inputs { project: d.path(), settings: &Settings::default(), plan: None, leads: &[], tab: &|_| None, now: NOW, hidden: &[], effect: vec![], git: &g, routing: vec![] };
    let (s, _) = build(&i, &mut Cache::default());
    assert!(!s.found && s.goals.is_empty());
    for bad in ["", "../x", "C:\\x", "/abs", "docs/../x", "-x", "a b"] {
        assert!(!folder_ok(bad), "{bad}");
    }
    assert!(folder_ok("docs/cos") && folder_ok("notes/cos/"));
}

/// CS4: a damaged report file, ticket and review never panic the build or invent a ticket.
#[test]
fn damaged_files_never_panic_or_invent() {
    let d = project();
    let g = git();
    let rep = "docs/cos/offline-reading/reports/kaava-supervisor-lead.jsonl";
    let full = std::fs::read(d.path().join(rep.replace('/', "\\"))).unwrap();
    let mut seed = 0x1234_5678_9abc_def1u64;
    for _ in 0..60 {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        let mut b = full.clone();
        let i = (seed as usize) % b.len();
        b[i] = (seed >> 32) as u8;
        b.truncate((seed as usize >> 8) % (b.len() + 1));
        std::fs::write(d.path().join(rep.replace('/', "\\")), &b).unwrap();
        let (s, _) = build_at(d.path(), &Settings::default(), &[], &|_| None, &[], &mut Cache::default(), &g);
        let tickets: Vec<&str> = s.goals[0].tickets.iter().filter_map(|t| t.id.as_deref()).collect();
        assert_eq!(tickets, ["T01", "T02", "T99"]);
        assert!(s.goals[0].reports[0].recent.len() <= 3);
    }
}

/// Part S (§S.4, §S.5, SM1, SM5): a Smart lead's report lines feed the routing ledger (each spawn
/// once, with its ticket's size from the plan) and the lead's spend; the ledger's offers show
/// after Kaava's evidence and hide when dismissed; and the build's reads do not grow with the
/// spawns: 4 or 40 subagents, it reads only the report file's bytes and writes nothing.
#[test]
fn a_smart_leads_spawns_feed_the_ledger_and_cost_only_their_report_bytes() {
    let g = git();
    let sizes: Vec<(u32, u64, u64)> = [4u32, 40].into_iter().map(|n| {
        let d = project();
        let file = d.path().join("docs\\cos\\offline-reading\\reports\\kaava-desktop-lead.jsonl");
        let mut text = String::new();
        for k in 0..n {
            text.push_str(&format!("{{\"v\":1,\"at\":\"2026-11-28T14:00:00Z\",\"kind\":\"done\",\"ticket\":\"T02\",\"running\":0,\"spawned\":[{{\"role\":\"implementer\",\"ticket\":\"T02\",\"model\":\"haiku\",\"effort\":\"low\",\"tries\":{},\"outcome\":\"fail\",\"tokens\":1000}}]}}\n", k + 1));
        }
        std::fs::write(&file, &text).unwrap();
        let before = tree_hash(d.path());
        let mut cache = Cache::default();
        let (s, _) = build_at(d.path(), &Settings::default(), &[], &|_| None, &[], &mut cache, &g);
        let lead = s.goals[0].reports.iter().find(|r| r.lead == "kaava-desktop-lead").unwrap();
        assert_eq!(lead.spend.as_ref().unwrap().agents, n, "each try is its own spawn");
        let mine: Vec<&ledger::Row> = cache.ledger.iter().filter(|r| r.lead == "kaava-desktop-lead").collect();
        assert_eq!(mine.len(), n as usize, "one row per spawn");
        assert!(mine.iter().all(|r| r.model == "haiku" && r.outcome == "fail"));
        assert_eq!(tree_hash(d.path()), before, "SM5: the ledger changes no file");
        // Read again: only what was appended since (nothing), no new row.
        cache.ledger.clear();
        let reads = cache.report_bytes();
        build_at(d.path(), &Settings::default(), &[], &|_| None, &[], &mut cache, &g);
        assert!(cache.ledger.is_empty());
        (n, reads, cache.report_bytes() - reads)
    }).collect();
    let supervisor_file = project().path().join("docs\\cos\\offline-reading\\reports\\kaava-supervisor-lead.jsonl").metadata().unwrap().len();
    for (n, first, again) in &sizes {
        let line = 260u64;
        assert!(*first <= supervisor_file + u64::from(*n) * line, "{n} spawns: the first build read {first} bytes, the report files only");
        assert_eq!(*again, 0, "{n} spawns: a build with nothing appended reads nothing");
    }

    // The ledger's offers: shown after the evidence, before the retros; a dismissal hides one.
    let d = project();
    let plan_bytes = std::fs::read(d.path().join("docs").join("BUILD-PLAN.md")).unwrap();
    let plan = crate::build_plan::parse_file(&plan_bytes, true).unwrap();
    let rows: Vec<ledger::Row> = (0..5).map(|k| ledger::Row { lead: "kaava-desktop-lead".into(), spawn: format!("s{k}"), at: 1, role: "implementer".into(), area: None, size: Some("M".into()), model: "haiku".into(), effort: Some("low".into()), outcome: "fail".into(), tries: 1, tokens: None }).collect();
    let routing = ledger::offers(&rows);
    let build_with = |hidden: &[String]| {
        let i = Inputs { project: d.path(), settings: &Settings::default(), plan: Some(&plan), leads: &[], tab: &|_| None, now: NOW, hidden, effect: vec![], git: &g, routing: routing.clone() };
        build(&i, &mut Cache::default()).0.offers
    };
    let offers = build_with(&[]);
    let ids: Vec<&str> = offers.iter().map(|o| o.id.as_str()).collect();
    let at = ids.iter().position(|i| *i == "route:kaava-desktop-lead:M:haiku:up").expect("the ledger's offer");
    assert!(at > ids.iter().position(|i| i.starts_with("tries:")).unwrap() && at < ids.iter().position(|i| *i == "R3").unwrap(), "{ids:?}");
    assert!(!build_with(&["route:kaava-desktop-lead:M:haiku:up".into()]).iter().any(|o| o.source == kaava_ipc::cos::OfferSource::Ledger));
}

/// A folder's files and their bytes, hashed (CS2's tree hash).
pub fn tree_hash(root: &Path) -> u64 {
    let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
    fn walk(d: &Path, root: &Path, out: &mut Vec<(String, Vec<u8>)>) {
        for e in std::fs::read_dir(d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, root, out);
            } else {
                out.push((p.strip_prefix(root).unwrap().to_string_lossy().into_owned(), std::fs::read(&p).unwrap()));
            }
        }
    }
    walk(root, root, &mut entries);
    entries.sort();
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for (n, b) in entries {
        for byte in n.bytes().chain(b) {
            h = (h ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3);
        }
    }
    h
}
