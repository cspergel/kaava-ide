//! The Chief of Staff's readers (docs/plans/2026-11-28-chief-of-staff-teams.md, §2-§3, §5): what a
//! project's Chief of Staff folder (`docs/cos/` by default) holds, read-only, built into one
//! [`CosState`] for the clients that watch it ([`watch`]).
//!
//! **Kaava writes nothing there** (R3; CS2): every file is a Claude agent's. It reads `spec.md`'s
//! and `contracts.md`'s presence, each ticket's front matter id and `## Report` section (64 KiB at
//! most), each lead's report file from its last offset ([`reports`]), the two reviews' blocks, the
//! log's lint ([`log`]), the context pack's citations and freshness ([`pack`]), and the retros'
//! offers ([`blocks`]). Git: `rev-list --count` per ticket branch for merged evidence and
//! `diff-tree --name-only` per pack rev (git.rs's `Ahead` and `TreeDiffNames`, read-only, S1).

pub mod blocks;
pub mod changes;
pub mod ledger;
pub mod log;
pub mod look;
pub mod pack;
pub mod questions;
pub mod reports;
pub mod roots;
pub mod specrev;
pub mod watch;

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    time::SystemTime,
};

use kaava_ipc::{
    SessionId,
    cos::{CosGoal, CosLeadTab, CosReview, CosReviews, CosSettings, CosState, CosTicket, Leeway, MergeCheck, Offer, OfferKind, OfferSource, OfferTrigger, PackState, ReportState, TicketIssue},
    plan::{BuildPlan, PlanTask, TaskState},
};

use crate::state::cos::{Run, Settings};
use reports::{Facts, TabState, Tail};

/// The most goals, tickets, report files and retros read per folder (the rest are left out).
pub const GOALS_MAX: usize = 32;
pub const TICKETS_MAX: usize = 200;
pub const REPORT_FILES_MAX: usize = 16;
pub const RETROS_MAX: usize = 50;
/// The largest ticket, review, section or retro read (bytes).
pub const FILE_MAX: u64 = 64 << 10;
/// The folders of a Chief of Staff folder that are no goal.
pub const SHARED: [&str; 2] = ["log", "context"];
/// The pack's sections the plan names (§2.5a): what a report's citation may name besides the
/// sections the pack has.
pub const SECTIONS: [&str; 6] = ["modules", "interfaces", "conventions", "rules", "commands", "pitfalls"];

/// How the readers reach git: git.rs, or a test's stand-in. Each `None` is "git couldn't say".
pub trait CosGit: Send + Sync {
    /// The commit checked out in `project` (read from the files: no spawn).
    fn head(&self, project: &Path) -> Option<String>;
    /// `rev-list --count <base>..<tip>`.
    fn ahead(&self, project: &Path, base: &str, tip: &str) -> Option<u32>;
    /// `diff-tree --name-only <from> <to>`.
    fn changed(&self, project: &Path, from: &str, to: &str) -> Option<Vec<String>>;
}

/// git.rs's reads.
pub struct Git;

impl CosGit for Git {
    fn head(&self, project: &Path) -> Option<String> {
        crate::repo::GitFiles::find(project)?.head()
    }
    fn ahead(&self, project: &Path, base: &str, tip: &str) -> Option<u32> {
        crate::git::ahead(project, base, tip)
    }
    fn changed(&self, project: &Path, from: &str, to: &str) -> Option<Vec<String>> {
        crate::git::tree_diff_names(project, from, to)
    }
}

/// A finished run's id in `state.db`: the goal's folder name hashed (CS12: no goal words stored),
/// then its `final` line's time.
pub fn run_id(slug: &str, final_at: u64) -> String {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for b in slug.to_ascii_lowercase().bytes() {
        h = (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
    }
    format!("{h:016x}@{final_at}")
}

/// Whether `folder` may be a Chief of Staff folder: relative to the project, under it, plain.
pub fn folder_ok(folder: &str) -> bool {
    crate::git::plain_path(folder.trim_end_matches('/'))
}

/// What one project's reads keep between builds: report offsets, parsed sections, git answers.
#[derive(Default)]
pub struct Cache {
    tails: HashMap<PathBuf, Tail>,
    sections: HashMap<PathBuf, (Option<SystemTime>, u64, pack::Section)>,
    freshen: pack::Freshen,
    merges: HashMap<(String, String, Option<String>), Option<u32>>,
    /// Git `rev-list` reads made (tests).
    pub ahead_reads: u64,
    /// The routing ledger's rows since the last build's were taken (Part S, [`ledger`]): the
    /// spawns the report files' new lines named, for the watch to record.
    pub ledger: Vec<ledger::Row>,
    /// The frozen spec revisions' hashes (CM-A2, [`specrev`]).
    pub frozen: specrev::Frozen,
    /// Kaava's first hash of each frozen revision, `(goal, rev, sha256)`: `state.db`'s `spec_revs`,
    /// loaded by the watch ([`Cache::spec_known_loaded`]), with what this run first saw.
    pub spec_known: Vec<(String, u32, String)>,
    pub spec_known_loaded: bool,
    /// Frozen revisions first seen since the last build's were taken, for the watch to record.
    pub spec_seen: Vec<(String, u32, String)>,
    /// The mockups' and shots' header sizes (CM-A3, [`look::Headers`]).
    pub headers: look::Headers,
    /// The look history (`state.db`'s `look_history`, loaded by the watch with
    /// [`Cache::look_loaded`]), with the rows this run made; and those not yet recorded.
    pub look_known: Vec<look::Row>,
    pub look_loaded: bool,
    pub look_seen: Vec<look::Row>,
}

impl Cache {
    /// The bytes read from report files so far (CS7's counter).
    pub fn report_bytes(&self) -> u64 {
        self.tails.values().map(|t| t.bytes_read).sum()
    }
    /// `diff-tree` reads made (CS7's counter).
    pub fn diff_reads(&self) -> u64 {
        self.freshen.reads
    }
}

/// What a build is given besides the files.
pub struct Inputs<'a> {
    pub project: &'a Path,
    pub settings: &'a Settings,
    pub plan: Option<&'a BuildPlan>,
    pub leads: &'a [CosLeadTab],
    pub tab: &'a dyn Fn(SessionId) -> Option<TabState>,
    pub now: u64,
    /// Offers the user dismissed (hidden now).
    pub hidden: &'a [String],
    pub effect: Vec<kaava_ipc::cos::LeewayEffect>,
    pub git: &'a dyn CosGit,
    /// The routing ledger's offers ([`ledger::offers`], Part S), shown after Kaava's evidence.
    pub routing: Vec<Offer>,
}

/// The `.md` (or `.jsonl`) names directly in `dir`, sorted.
fn names(dir: &Path, ext: &str) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(dir)
        .map(|rd| rd.filter_map(Result::ok).filter(|e| e.file_type().is_ok_and(|t| t.is_file())).filter_map(|e| e.file_name().into_string().ok()).filter(|n| n.to_ascii_lowercase().ends_with(ext)).collect())
        .unwrap_or_default();
    out.sort();
    out
}

/// The folders directly in `dir`, sorted.
fn dirs(dir: &Path) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(dir).map(|rd| rd.filter_map(Result::ok).filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).filter_map(|e| e.file_name().into_string().ok()).collect()).unwrap_or_default();
    out.sort();
    out
}

fn stem(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |(s, _)| s)
}

/// A ticket's front matter `id` (between `---` lines at the top), if any.
fn front_id(text: &str) -> Option<String> {
    let mut lines = text.lines();
    if lines.next()?.trim() != "---" {
        return None;
    }
    for l in lines {
        let l = l.trim();
        if l == "---" {
            return None;
        }
        if let Some(v) = l.strip_prefix("id:") {
            let v = v.trim().trim_matches(['"', '\'']);
            return (!v.is_empty() && v.len() <= 64).then(|| v.to_owned());
        }
    }
    None
}

/// A ticket's `## Report` section text (to the next `## ` heading), trimmed.
fn report_section(text: &str) -> Option<String> {
    let mut out: Option<Vec<&str>> = None;
    for l in text.lines() {
        let t = l.trim_start();
        if let Some(head) = t.strip_prefix("## ") {
            if out.is_some() {
                break;
            }
            if head.split_whitespace().next().is_some_and(|w| w.eq_ignore_ascii_case("report")) {
                out = Some(Vec::new());
            }
            continue;
        }
        if let Some(v) = &mut out {
            v.push(l);
        }
    }
    out.map(|v| v.join("\n").trim().to_owned())
}

/// The pack sections a report names, in order, once each: `name`, `name.md` or `name#anchor`,
/// `name` one of `sections`.
pub fn cites(report: &str, sections: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for tok in report.split(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '(' | ')' | '[' | ']' | '`' | '"' | '\'')) {
        let tok = tok.trim_end_matches(['.', ':']);
        let (name, anchor) = match tok.split_once('#') {
            Some((n, a)) => (n, Some(a)),
            None => (tok, None),
        };
        let name = name.trim_start_matches("context/").strip_suffix(".md").unwrap_or(name.trim_start_matches("context/"));
        if name.is_empty() || !sections.iter().any(|s| s.eq_ignore_ascii_case(name)) {
            continue;
        }
        if anchor.is_some_and(|a| a.is_empty() || !a.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')) {
            continue;
        }
        let c = match anchor {
            Some(a) => format!("{name}#{a}"),
            None => name.to_owned(),
        };
        if !out.contains(&c) {
            out.push(c);
        }
    }
    out
}

fn working(t: &PlanTask) -> bool {
    matches!(t.state, TaskState::Working | TaskState::NeedsYou)
}

/// The tasks of `plan` that belong to the goal at `goal_rel` (its ticket under it, or the plan's
/// `cos.folder` naming it).
fn goal_tasks<'p>(plan: Option<&'p BuildPlan>, goal_rel: &str) -> Vec<&'p PlanTask> {
    let Some(p) = plan else { return Vec::new() };
    let whole = p.cos.as_ref().and_then(|c| c.folder.as_deref()).is_some_and(|f| f.trim_end_matches('/').eq_ignore_ascii_case(goal_rel));
    p.tasks.iter().filter(|t| whole || t.ticket.as_deref().is_some_and(|k| k.to_ascii_lowercase().starts_with(&format!("{}/", goal_rel.to_ascii_lowercase())))).collect()
}

/// Builds the project's [`CosState`] now, and the finished runs found (to record once each).
pub fn build(i: &Inputs<'_>, cache: &mut Cache) -> (CosState, Vec<Run>) {
    let folder = i.settings.folder.trim_end_matches('/').to_owned();
    let root = i.project.join(folder.replace('/', "\\"));
    let leeway = i.settings.leeway.unwrap_or(Leeway::Ask);
    let mut state = CosState {
        project: i.project.to_string_lossy().into_owned(),
        folder: folder.clone(),
        found: root.is_dir(),
        settings: CosSettings { leeway: i.settings.leeway, heartbeat_min: i.settings.heartbeat_min },
        at: i.now,
        goals: vec![],
        log: Default::default(),
        pack: PackState::default(),
        offers: vec![],
        merges: vec![],
        effect: i.effect.clone(),
        root: None,
        known_goals: vec![],
        mockups: vec![],
        mockups_error: None,
        shots: vec![],
    };
    if !state.found {
        return (state, Vec::new());
    }
    let head = i.git.head(i.project);
    // The mockups index and the shots (the change-request plan, §3.3): project-wide, as the folder.
    (state.mockups, state.mockups_error) = look::index(&root, &mut cache.headers);
    state.shots = look::shots(&root, &state.mockups, &mut cache.headers, &look::local_to_unix);
    // The pack, first: its sections are what a report may cite.
    let ctx = root.join("context");
    let mut section_names: Vec<String> = SECTIONS.iter().map(|s| (*s).to_owned()).collect();
    for n in names(&ctx, ".md") {
        let p = ctx.join(&n);
        let meta = std::fs::metadata(&p).ok();
        let (mtime, len) = (meta.as_ref().and_then(|m| m.modified().ok()), meta.as_ref().map_or(0, std::fs::Metadata::len));
        let fresh = cache.sections.get(&p).is_some_and(|(t, l, _)| *t == mtime && *l == len);
        if !fresh {
            let text = log::small_text(&p, FILE_MAX).unwrap_or_default();
            cache.sections.insert(p.clone(), (mtime, len, pack::parse(stem(&n), &text)));
        }
        let s = &cache.sections[&p].2;
        let mut diff = |from: &str, to: &str| i.git.changed(i.project, from, to);
        state.pack.sections.push(cache.freshen.section(s, head.as_deref(), &mut diff));
        if !section_names.iter().any(|x| x.eq_ignore_ascii_case(stem(&n))) {
            section_names.push(stem(&n).to_owned());
        }
    }
    state.log = log::lint(&root.join("log"));

    // Leads named by the client but by no file: shown in the goal the plan's `cos.folder` names
    // (or the only goal).
    let goal_dirs: Vec<String> = dirs(&root).into_iter().filter(|d| !SHARED.iter().any(|s| s.eq_ignore_ascii_case(d))).take(GOALS_MAX).collect();
    let plan_goal = i.plan.and_then(|p| p.cos.as_ref()).and_then(|c| c.folder.clone());
    let mut runs = Vec::new();
    let mut late: Vec<String> = Vec::new();
    for slug in &goal_dirs {
        let rel = format!("{folder}/{slug}");
        let dir = root.join(slug);
        let tasks = goal_tasks(i.plan, &rel);
        let plan_ids: HashSet<&str> = i.plan.map(|p| p.tasks.iter().map(|t| t.id.as_str()).collect()).unwrap_or_default();
        let mut goal = CosGoal { slug: slug.clone(), spec: dir.join("spec.md").is_file().then(|| format!("{rel}/spec.md")), contracts: dir.join("contracts.md").is_file(), tickets: vec![], missing: vec![], reports: vec![], reviews: CosReviews::default(), ..CosGoal::default() };
        // The spec's revision and its frozen copies (the change-request plan, §3.2).
        if goal.spec.is_some() {
            let text = log::small_text(&dir.join("spec.md"), FILE_MAX);
            let known: Vec<(u32, String)> = cache.spec_known.iter().filter(|(g, _, _)| g == slug).map(|(_, r, h)| (*r, h.clone())).collect();
            let mut seen = Vec::new();
            goal.spec_rev = specrev::read(Some(text.as_deref().unwrap_or("")), &dir, &rel, &known, &mut cache.frozen, &mut seen);
            for (r, h) in seen {
                cache.spec_known.push((slug.clone(), r, h.clone()));
                cache.spec_seen.push((slug.clone(), r, h));
            }
        }
        // Tickets.
        for n in names(&dir.join("tickets"), ".md").into_iter().take(TICKETS_MAX) {
            let file = format!("{rel}/tickets/{n}");
            let p = dir.join("tickets").join(&n);
            let mut t = CosTicket { file: file.clone(), id: None, issue: None, report: false, cites: vec![] };
            match log::small_text(&p, FILE_MAX) {
                None => t.issue = Some(TicketIssue::TooLarge),
                Some(text) => {
                    t.id = front_id(&text);
                    if let Some(r) = report_section(&text) {
                        t.report = !r.is_empty();
                        t.cites = cites(&r, &section_names);
                    }
                    let named = i.plan.and_then(|p| p.tasks.iter().find(|k| k.ticket.as_deref().is_some_and(|k| k.eq_ignore_ascii_case(&file))));
                    t.issue = match (&t.id, named) {
                        (None, _) => Some(TicketIssue::NoId),
                        (Some(id), Some(k)) if k.id != *id => Some(TicketIssue::IdDiffers),
                        (Some(id), _) if i.plan.is_some() && !plan_ids.contains(id.as_str()) => Some(TicketIssue::NotInPlan),
                        _ => None,
                    };
                }
            }
            goal.tickets.push(t);
        }
        goal.missing = tasks.iter().filter(|t| t.ticket.as_deref().is_some_and(|k| !i.project.join(k.replace('/', "\\")).is_file())).map(|t| t.id.clone()).collect();
        // Reviews, with the change-request plan's Look row and scores (§3.5, "Decided 2026-11-29").
        let review = |axis: &str| -> Option<(CosReview, Vec<kaava_ipc::cos::LookPair>)> {
            let p = dir.join("reviews").join(format!("{axis}.md"));
            let meta = std::fs::metadata(&p).ok()?;
            let file = format!("{rel}/reviews/{axis}.md");
            let at = meta.modified().ok().map(crate::agents::clock::ms);
            let text = log::small_text(&p, FILE_MAX);
            Some(match text.map(|t| blocks::review_full(&t, axis)) {
                Some(Ok(b)) => (CosReview { file, at, findings: b.findings, more: b.more, summary: b.summary, error: None, scores: b.scores }, b.look),
                Some(Err(e)) => (CosReview { file, at, findings: vec![], more: 0, summary: None, error: Some(e), scores: vec![] }, vec![]),
                None => (CosReview { file, at, findings: vec![], more: 0, summary: None, error: Some(kaava_ipc::cos::BlockError { line: None, message: "larger than 64 KiB: not read".into() }), scores: vec![] }, vec![]),
            })
        };
        let (standards, spec) = (review("standards"), review("spec"));
        // The Look row: the Spec review's `look`, or a separate Look review's (`reviews/look.md`).
        let (mut look, look_at) = match &spec {
            Some((r, l)) if !l.is_empty() => (l.clone(), r.at),
            _ => review("look").map_or((vec![], None), |(r, l)| (l, r.at)),
        };
        look::found(&root, &mut look);
        // Its look history: one row per screen each time the review is read (counts only).
        if let Some(at) = look_at {
            let none: Vec<kaava_ipc::cos::ReviewScore> = Vec::new();
            let spec_scores = spec.as_ref().map_or(&none, |(r, _)| &r.scores);
            let std_scores = standards.as_ref().map_or(&none, |(r, _)| &r.scores);
            for row in look::rows(slug, at, goal.spec_rev.as_ref().map(|s| s.rev), &look, spec_scores, std_scores) {
                if !cache.look_known.iter().any(|k| k.goal == row.goal && k.screen == row.screen && k.at == row.at) {
                    cache.look_known.push(row.clone());
                    cache.look_seen.push(row);
                }
            }
        }
        goal.look_history = look::history(&cache.look_known, slug);
        goal.reviews = CosReviews { standards: standards.map(|(r, _)| r), spec: spec.map(|(r, _)| r), look };
        // Reports.
        let mut leads: Vec<(String, Option<String>, Option<PathBuf>)> = names(&dir.join("reports"), ".jsonl").into_iter().take(REPORT_FILES_MAX).map(|n| (stem(&n).to_owned(), Some(format!("{rel}/reports/{n}")), Some(dir.join("reports").join(&n)))).collect();
        let this_goal = plan_goal.as_deref().is_some_and(|f| f.trim_end_matches('/').eq_ignore_ascii_case(&rel)) || (plan_goal.is_none() && goal_dirs.len() == 1);
        let mut extra: Vec<String> = tasks.iter().filter_map(|t| t.owner.clone()).filter(|o| o.starts_with("kaava-") && o.ends_with("-lead")).collect();
        if this_goal {
            extra.extend(i.leads.iter().map(|l| l.lead.clone()));
        }
        for e in extra {
            if !leads.iter().any(|(l, _, _)| l.eq_ignore_ascii_case(&e)) {
                leads.push((e, None, None));
            }
        }
        for (lead, file, path) in leads {
            let tail = path.as_ref().map(|p| {
                let t = cache.tails.entry(p.clone()).or_default();
                t.read(p);
                // Part S: the spawns new or changed since the last build, for the routing ledger.
                for (key, at, s) in t.take_fresh() {
                    cache.ledger.push(ledger::row_of(&lead, &key, at, &s, i.plan, i.now));
                }
                t.clone()
            });
            let tab_lead = i.leads.iter().find(|l| l.lead.eq_ignore_ascii_case(&lead));
            let owned: Vec<&&PlanTask> = tasks.iter().filter(|t| t.owner.as_deref().is_some_and(|o| o.eq_ignore_ascii_case(&lead))).collect();
            let tickets_working = if owned.is_empty() && tab_lead.is_some() { tasks.iter().any(|t| working(t)) } else { owned.iter().any(|t| working(t)) };
            let facts = Facts { now: i.now, heartbeat_min: i.settings.heartbeat_min, tab: tab_lead.and_then(|l| (i.tab)(l.session_id)), tickets_working };
            let st = reports::state_of(tail.as_ref(), facts);
            if st == ReportState::Late {
                late.push(lead.clone());
            }
            goal.reports.push(reports::report(&lead, file, tail.as_ref(), st, leeway, i.plan));
        }
        // The change requests (the change-request plan, §2.4, §3.1, §3.2).
        let records = changes::records(&dir, &rel);
        (goal.changes, goal.dangling_changes) = changes::entries(i.plan, &rel, this_goal, &records, &goal.reports, goal.spec_rev.as_ref(), &tasks);
        // A finished run (a `final` line): its numbers, recorded once (§2.10's Effect).
        let tails: Vec<&Tail> = goal.reports.iter().filter_map(|r| r.file.as_ref()).filter_map(|f| cache.tails.get(&i.project.join(f.replace('/', "\\")))).collect();
        if let Some(final_at) = tails.iter().filter_map(|t| t.final_seen.then_some(t.final_at.unwrap_or(0))).max() {
            let mut durations: Vec<u64> = Vec::new();
            for t in &tails {
                for (ticket, s) in &t.started {
                    if let Some(d) = tails.iter().filter_map(|u| u.done.get(ticket)).min() {
                        durations.push(d.saturating_sub(*s));
                    }
                }
            }
            let tickets = durations.len() as u32;
            let (mut tokens, mut est) = (Some(0u64), false);
            for t in &tails {
                let (tk, e) = t.tokens();
                est |= e;
                tokens = match (tokens, tk) {
                    (Some(a), Some(b)) => Some(a.saturating_add(b)),
                    _ => None,
                };
            }
            let findings = [&goal.reviews.standards, &goal.reviews.spec].into_iter().flatten().map(|r| r.findings.len() as u32 + r.more).sum();
            runs.push(Run {
                run: run_id(slug, final_at),
                level: leeway,
                tickets,
                median_merge_ms: crate::state::cos::median(&mut durations),
                tokens: tokens.filter(|_| !tails.is_empty()),
                est,
                reworked: tasks.iter().filter(|t| t.tries.is_some_and(|n| n >= 2)).count() as u32,
                findings,
            });
        }
        state.goals.push(goal);
    }

    // Merged evidence: each task with a branch, against the plan's integration branch.
    if let Some(p) = i.plan
        && let Some(integration) = p.cos.as_ref().and_then(|c| c.integration.clone())
    {
        for t in p.tasks.iter().filter(|t| t.branch.is_some()) {
            let branch = t.branch.clone().unwrap_or_default();
            let key = (integration.clone(), branch.clone(), head.clone());
            let ahead = match cache.merges.get(&key) {
                Some(a) => *a,
                None => {
                    cache.ahead_reads += 1;
                    let a = (crate::git::plain_ref(&integration) && crate::git::plain_ref(&branch)).then(|| i.git.ahead(i.project, &integration, &branch)).flatten();
                    if cache.merges.len() >= 512 {
                        cache.merges.clear();
                    }
                    cache.merges.insert(key, a);
                    a
                }
            };
            state.merges.push(MergeCheck { task: t.id.clone(), branch, integration: integration.clone(), ahead });
        }
    }

    // Offers: Kaava's evidence first (tries, late reports, stale sections), then the retros',
    // newest file first; the dismissed ones left out.
    let mut offers: Vec<Offer> = Vec::new();
    let evidence = |id: String, trigger, text: String| Offer { id, at: None, kind: OfferKind::Environment, source: OfferSource::Evidence, trigger: Some(trigger), role: None, text, file: None, lead: None, note: None };
    if let Some(p) = i.plan {
        for t in p.tasks.iter().filter(|t| t.tries.is_some_and(|n| n >= 2)) {
            offers.push(evidence(format!("tries:{}", t.id), OfferTrigger::Tries, format!("{} needed {} tries; ask the lead for a retro?", t.id, t.tries.unwrap_or(2))));
        }
    }
    for l in &late {
        offers.push(evidence(format!("late:{l}"), OfferTrigger::LateReport, format!("{l}'s report is late; ask it for a status, then a retro?")));
    }
    for s in state.pack.sections.iter().filter(|s| s.stale > 0) {
        offers.push(evidence(format!("stale:{}", s.name), OfferTrigger::StalePack, format!("The pack's {} section is stale ({} cited files changed); ask the lead to re-scout it?", s.name, s.stale)));
    }
    // The routing ledger's offers (Part S): after Kaava's evidence, before the retros'.
    for o in &i.routing {
        if !offers.iter().any(|x| x.id == o.id) {
            offers.push(o.clone());
        }
    }
    let retros = root.join("log").join("retros");
    let mut retro_names = names(&retros, ".md");
    retro_names.reverse();
    for n in retro_names.into_iter().take(RETROS_MAX) {
        let file = format!("{folder}/log/retros/{n}");
        if let Some(text) = log::small_text(&retros.join(&n), FILE_MAX)
            && let Ok(o) = blocks::offer(&text, &file)
            && !offers.iter().any(|x| x.id == o.id)
        {
            offers.push(o);
        }
    }
    offers.retain(|o| !i.hidden.contains(&o.id));
    state.offers = offers;
    (state, runs)
}

#[cfg(test)]
mod change_tests;
#[cfg(test)]
pub(crate) mod tests;
