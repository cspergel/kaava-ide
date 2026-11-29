//! The Chief of Staff's contract (docs/plans/2026-11-28-chief-of-staff-teams.md, §5;
//! [`FEATURE_COS`]), shared with the frontend through `fixtures/cos_msgs.json`: each entry parses
//! to exactly the value here, and that value serializes to exactly the entry. In a file of its own,
//! so the other fixture files' counts stay as they are. Also: a v1 client (and a desktop before this
//! plan) is unchanged, the forward-compatible enums read a word they don't know as unknown, and the
//! leeway table is §2.10's.
use kaava_ipc::{
    ClientMsg, FEATURE_COS, ServerMsg,
    cos::{
        ArchitectModel, ArchitectPick, BlockError, CosGoal, CosLeadTab, CosReview, CosReviews, CosRole, CosSettings, CosState, CosTicket, Finding, Freshness, LeadReport, Leeway, LeewayEffect, LogLint, MergeCheck, Offer, OfferKind, OfferSource, OfferTrigger, PackSection, PackState, Question,
        QuestionsBlock, ReportKind, ReportLine, ReportState, Severity, Spawned, Spend, TicketIssue,
    },
    plan::{AreaWidth, BlockedTask, BuildPlan, DanglingAfter, PlanCos, PlanFrontier, PlanPhase, PlanSource, PlanTask, TaskSize, TaskState},
    playbooks::{Effort, TeamLimits, TeamNode, TeamSpec},
};
use serde_json::{Value, json};

fn entries(side: &str) -> Vec<(String, Value)> {
    let raw: Value = serde_json::from_str(include_str!("../fixtures/cos_msgs.json")).unwrap();
    raw[side].as_array().unwrap().iter().map(|e| (e["name"].as_str().unwrap().to_owned(), e["json"].clone())).collect()
}

const APP: &str = r"C:\Work\App";
const GOAL: &str = "docs/cos/offline-reading";

fn client(name: &str) -> ClientMsg {
    match name {
        "cos_folder" => ClientMsg::CosFolder { project: APP.into() },
        "set_cos_folder" => ClientMsg::SetCosFolder { project: APP.into(), folder: "docs/cos".into(), leeway: Some(Leeway::Plan), heartbeat_min: Some(10) },
        "set_cos_folder_only" => ClientMsg::SetCosFolder { project: APP.into(), folder: "notes/cos".into(), leeway: None, heartbeat_min: None },
        "watch_cos" => ClientMsg::WatchCos { project: APP.into(), leads: vec![CosLeadTab { lead: "kaava-lead".into(), session_id: 1 }, CosLeadTab { lead: "kaava-desktop-lead".into(), session_id: 4 }] },
        "watch_cos_plain" => ClientMsg::WatchCos { project: APP.into(), leads: vec![] },
        "unwatch_cos" => ClientMsg::UnwatchCos { project: APP.into() },
        "questions_reply" => ClientMsg::QuestionsReply { session_id: 1, after: 1_795_700_000_000 },
        "offer_dismiss_never" => ClientMsg::OfferDismiss { project: APP.into(), id: "tries:T04".into(), never: true },
        "offer_dismiss_not_now" => ClientMsg::OfferDismiss { project: APP.into(), id: "R3".into(), never: false },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

fn line(at: Option<u64>, kind: ReportKind, outcome: &str) -> ReportLine {
    ReportLine { at, kind, ticket: None, outcome: Some(outcome.into()), decisions: vec![], running: None, out: None, spawned: vec![], spend: None, id: None, ack: false, mismatch: false, ..ReportLine::default() }
}

fn lead(name: &str, state: ReportState) -> LeadReport {
    LeadReport { lead: name.into(), file: None, last_at: None, state, running: None, out: None, final_seen: false, recent: vec![], bad_lines: 0, spend: None }
}

fn ticket(file: &str, id: Option<&str>) -> CosTicket {
    CosTicket { file: format!("{GOAL}/tickets/{file}"), id: id.map(str::to_owned), issue: None, report: false, cites: vec![] }
}

fn merge(task: &str, branch: &str, ahead: Option<u32>) -> MergeCheck {
    MergeCheck { task: task.into(), branch: branch.into(), integration: "cos/offline-reading".into(), ahead }
}

fn full() -> CosState {
    let sup = LeadReport {
        file: Some(format!("{GOAL}/reports/kaava-supervisor-lead.jsonl")),
        last_at: Some(1_795_700_131_000),
        running: Some(2),
        out: Some(5),
        recent: vec![
            ReportLine { ticket: Some("T02".into()), running: Some(1), out: Some(3), ..line(Some(1_795_699_800_000), ReportKind::Started, "Started T02 on opus medium.") },
            ReportLine {
                ticket: Some("T02".into()),
                decisions: vec!["T07 needs a migration: OK?".into()],
                running: Some(2),
                out: Some(5),
                spawned: vec![Spawned { role: Some("implementer".into()), ticket: Some("T02".into()), model: Some("opus".into()), effort: Some("medium".into()), outcome: Some("pass".into()), tries: Some(1), tokens: None }],
                spend: Some(Spend { tokens: None, est: true }),
                ..line(Some(1_795_700_131_000), ReportKind::Done, "Merged a1b2c3d; 6 tests added, all pass.")
            },
            ReportLine { id: Some("R12".into()), ack: true, ..line(Some(1_795_700_131_000), ReportKind::Scope, "T07 grows a migration.") },
            ReportLine { id: Some("R13".into()), ..line(Some(1_795_700_131_000), ReportKind::Replan, "Split T08 in two.") },
            line(None, ReportKind::Other, "A kind this build doesn't know."),
        ],
        bad_lines: 1,
        ..lead("kaava-supervisor-lead", ReportState::Fresh)
    };
    let desk = LeadReport { file: Some(format!("{GOAL}/reports/kaava-desktop-lead.jsonl")), last_at: Some(1_795_697_860_000), running: Some(1), ..lead("kaava-desktop-lead", ReportState::Late) };
    CosState {
        project: APP.into(),
        folder: "docs/cos".into(),
        found: true,
        settings: CosSettings { leeway: Some(Leeway::Plan), heartbeat_min: 10 },
        at: 1_795_700_400_000,
        goals: vec![CosGoal {
            slug: "offline-reading".into(),
            spec: Some(format!("{GOAL}/spec.md")),
            contracts: true,
            tickets: vec![
                CosTicket { report: true, cites: vec!["interfaces#cache".into(), "commands".into()], ..ticket("01-schema.md", Some("T01")) },
                CosTicket { report: true, ..ticket("02-cache-schema.md", Some("T02")) },
                CosTicket { issue: Some(TicketIssue::NotInPlan), ..ticket("03-stray.md", Some("T99")) },
                CosTicket { issue: Some(TicketIssue::NoId), ..ticket("04-notes.md", None) },
            ],
            missing: vec!["T05".into()],
            reports: vec![sup, desk, lead("kaava-lead", ReportState::EndedNoFinal), lead("kaava-docs-lead", ReportState::NoReports)],
            reviews: CosReviews {
                standards: Some(CosReview {
                    file: format!("{GOAL}/reviews/standards.md"),
                    at: Some(1_795_700_300_000),
                    findings: vec![
                        Finding { severity: Severity::High, file: Some("src/cache.rs".into()), line: Some(40), text: "unwrap on a file read.".into() },
                        Finding { severity: Severity::Low, file: None, line: None, text: "A helper name says nothing.".into() },
                    ],
                    more: 0,
                    summary: Some("Two findings; one blocks.".into()),
                    error: None,
                    scores: vec![],
                }),
                spec: Some(CosReview { file: format!("{GOAL}/reviews/spec.md"), at: None, findings: vec![], more: 0, summary: None, error: Some(BlockError { line: Some(12), message: "no ```kaava-review block".into() }), scores: vec![] }),
                look: vec![],
            },
            ..CosGoal::default()
        }],
        log: LogLint { index: true, pages: 4, undated: 1, orphans: 1, dangling: 0, unlinked_strikes: 1, present_tense: 2, retros: 1 },
        pack: PackState {
            sections: vec![
                PackSection { name: "interfaces".into(), rev: Some("a1b2c3d".into()), at: Some("2026-11-28".into()), claims: 12, cited: 5, freshness: Freshness::Stale, stale_files: vec!["src/cache.rs".into(), "src/net.rs".into()], stale: 2 },
                PackSection { name: "commands".into(), rev: Some("a1b2c3d".into()), at: Some("2026-11-28".into()), claims: 3, cited: 1, freshness: Freshness::Fresh, stale_files: vec![], stale: 0 },
                PackSection { name: "pitfalls".into(), rev: None, at: None, claims: 0, cited: 0, freshness: Freshness::Unchecked, stale_files: vec![], stale: 0 },
            ],
        },
        offers: vec![
            Offer { id: "tries:T04".into(), at: None, kind: OfferKind::Environment, source: OfferSource::Evidence, trigger: Some(OfferTrigger::Tries), role: None, text: "T04 needed 3 tries; ask the lead for a retro?".into(), file: None, lead: None, note: None },
            Offer {
                id: "R3".into(),
                at: Some("2026-11-28".into()),
                kind: OfferKind::BriefTweak,
                source: OfferSource::Retro,
                trigger: None,
                role: Some("implementer".into()),
                text: "implementers: run the crate's tests, not the workspace's".into(),
                file: Some("docs/cos/log/retros/2026-11-28-tests.md".into()),
                lead: None,
                note: None,
            },
        ],
        merges: vec![merge("T01", "worktree-agent-a1", Some(0)), merge("T02", "worktree-agent-a2", Some(2)), merge("T03", "worktree-agent-a3", None)],
        effect: vec![LeewayEffect { level: Leeway::Plan, runs: 3, median_merge_ms: Some(2_280_000), tickets: 21, tokens: Some(2_940_000), est: true, reworked: 2, findings: 5 }],
        root: None,
        known_goals: vec![],
        mockups: vec![],
        mockups_error: None,
        shots: vec![],
    }
}

fn v2_plan() -> BuildPlan {
    let t = |id: &str, name: &str, state| PlanTask::new(id, "S1", name, state);
    BuildPlan {
        title: Some("Offline reading".into()),
        phases: vec![PlanPhase { id: "S1".into(), name: "Offline reading (spec)".into(), goal: None, spec: Some(format!("{GOAL}/spec.md")), spec_rev: None }],
        tasks: vec![
            PlanTask { area: Some("supervisor".into()), size: Some(TaskSize::S), ticket: Some(format!("{GOAL}/tickets/01-schema.md")), tries: Some(1), merged: Some("a1b2c3d".into()), ..t("T01", "Schema", TaskState::Done) },
            PlanTask {
                does: Some("keeps pages".into()),
                after: vec!["T01".into()],
                area: Some("supervisor".into()),
                size: Some(TaskSize::M),
                ticket: Some(format!("{GOAL}/tickets/02-cache-schema.md")),
                owner: Some("kaava-supervisor-lead".into()),
                branch: Some("worktree-agent-a2".into()),
                context: vec!["interfaces#cache".into(), "commands#tests".into()],
                model: Some("opus".into()),
                effort: Some("medium".into()),
                tries: Some(1),
                ..t("T02", "Cache schema", TaskState::Working)
            },
            PlanTask { after: vec!["T01".into()], area: Some("desktop".into()), size: Some(TaskSize::M), ..t("T03", "Reader", TaskState::NotStarted) },
            PlanTask { after: vec!["T02".into(), "T09".into()], area: Some("desktop".into()), size: Some(TaskSize::L), ..t("T04", "Resume", TaskState::NotStarted) },
            PlanTask { after: vec!["T06".into()], ..t("T05", "Loop A", TaskState::NotStarted) },
            PlanTask { after: vec!["T05".into()], ..t("T06", "Loop B", TaskState::NotStarted) },
        ],
        dropped: 1,
        v2: true,
        cos: Some(PlanCos { folder: Some(GOAL.into()), integration: Some("cos/offline-reading".into()) }),
        duplicates: vec!["T03".into()],
        ..BuildPlan::default()
    }
}

fn server(name: &str) -> ServerMsg {
    let q = |session_id| ServerMsg::QuestionsReply { session_id, text: None, at: None, block: None, line: None, column: None, message: None };
    match name {
        "cos" => ServerMsg::Cos { cos: Box::new(full()) },
        "cos_empty" => ServerMsg::Cos {
            cos: Box::new(CosState {
                project: r"C:\Work\New".into(),
                folder: "docs/cos".into(),
                found: false,
                settings: CosSettings { leeway: None, heartbeat_min: 10 },
                at: 1_795_700_400_000,
                goals: vec![],
                log: LogLint::default(),
                pack: PackState::default(),
                offers: vec![],
                merges: vec![],
                effect: vec![],
                root: None,
                known_goals: vec![],
                mockups: vec![],
                mockups_error: None,
                shots: vec![],
            }),
        },
        "questions_reply" => {
            let ServerMsg::QuestionsReply { session_id, .. } = q(1) else { unreachable!() };
            ServerMsg::QuestionsReply {
                session_id,
                text: Some("{ \"round\": 2, … }".into()),
                at: Some(1_795_700_100_000),
                block: Some(Box::new(QuestionsBlock {
                    round: 2,
                    questions: vec![
                        Question { n: 1, q: "Keep the cache on disk?".into(), recommended: "Yes, under the app's data folder.".into(), why: Some("It must survive a restart.".into()) },
                        Question { n: 2, q: "Resume a half-read page?".into(), recommended: "Yes, by its scroll offset.".into(), why: None },
                    ],
                    done: false,
                    summary: None,
                })),
                line: None,
                column: None,
                message: None,
            }
        }
        "questions_reply_done" => ServerMsg::QuestionsReply {
            session_id: 1,
            text: Some("{ \"done\": true, … }".into()),
            at: Some(1_795_700_200_000),
            block: Some(Box::new(QuestionsBlock { round: 3, questions: vec![], done: true, summary: Some("Disk cache, keyed by URL; resume by offset.".into()) })),
            line: None,
            column: None,
            message: None,
        },
        "questions_reply_error" => ServerMsg::QuestionsReply {
            session_id: 1,
            text: Some("{ \"round\": 2,".into()),
            at: Some(1_795_700_100_000),
            block: None,
            line: Some(1),
            column: Some(13),
            message: Some("EOF while parsing an object at line 1 column 13".into()),
        },
        "questions_reply_none" => q(1),
        "plan_v2" => ServerMsg::Plan {
            path: APP.into(),
            file: Some("docs/BUILD-PLAN.md".into()),
            plan: Some(Box::new(v2_plan())),
            error: None,
            seen_at: Some(1_795_700_000_000),
            versions: vec![1_795_700_000_000],
            commits: vec![],
            source: Some(PlanSource::BuildPlan),
            changed: vec![],
            frontier: Some(Box::new(PlanFrontier {
                ready: vec!["T03".into()],
                blocked: vec![
                    BlockedTask { task: "T04".into(), waits: vec!["T02".into(), "T09".into()] },
                    BlockedTask { task: "T05".into(), waits: vec!["T06".into()] },
                    BlockedTask { task: "T06".into(), waits: vec!["T05".into()] },
                ],
                cycles: vec![vec!["T05".into(), "T06".into()]],
                dangling: vec![DanglingAfter { task: "T04".into(), after: "T09".into() }],
                duplicates: vec!["T03".into()],
                areas: vec![
                    AreaWidth { area: Some("supervisor".into()), tasks: 2, widest: 1 },
                    AreaWidth { area: Some("desktop".into()), tasks: 2, widest: 1 },
                    AreaWidth { area: None, tasks: 2, widest: 0 },
                ],
                large: vec!["T04".into()],
                ..PlanFrontier::default()
            })),
        },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

#[test]
fn the_cos_messages_match_the_shared_fixture_both_ways() {
    assert_eq!(FEATURE_COS, "cos");
    for (name, j) in entries("client") {
        assert_eq!(serde_json::from_value::<ClientMsg>(j.clone()).unwrap_or_else(|e| panic!("{name}: {e}")), client(&name), "{name}: parse");
        assert_eq!(serde_json::to_value(client(&name)).unwrap(), j, "{name}: serialize");
    }
    for (name, j) in entries("server") {
        assert_eq!(serde_json::from_value::<ServerMsg>(j.clone()).unwrap_or_else(|e| panic!("{name}: {e}")), server(&name), "{name}: parse");
        assert_eq!(serde_json::to_value(server(&name)).unwrap(), j, "{name}: serialize");
    }
}

/// A protocol-v1 client (kaava-native's copy) and a desktop from before this plan are unchanged: a
/// v1 plan, a v1 task, a team without the new fields serialize exactly as before; a `plan` with the
/// v2 fields and `frontier` still parses as the v1 shape (no `deny_unknown_fields` anywhere on it).
#[test]
fn a_v1_client_is_unchanged_by_the_cos_fields() {
    assert_eq!(serde_json::to_value(PlanTask::new("1.1", "1", "Schema", TaskState::Done)).unwrap(), json!({"id": "1.1", "phase": "1", "name": "Schema", "state": "done"}));
    assert_eq!(serde_json::to_value(BuildPlan::default()).unwrap(), json!({"phases": [], "tasks": []}));
    assert_eq!(serde_json::to_value(PlanPhase { id: "1".into(), name: "P".into(), ..PlanPhase::default() }).unwrap(), json!({"id": "1", "name": "P"}));
    let node = TeamNode { label: "Lead".into(), model: None, effort: None, subagent_model: None, subagent_effort: None, subagents: vec![], picks: vec![], tab: true, worktree: false, role: None, notes: None, models: None, budget: None, allowed: vec![] };
    let team = TeamSpec { name: "T".into(), lead: node, teams: vec![], limits: TeamLimits { total: 4, parallel: 2 }, agent_files: false, architect: None, leeway: None, cos: None };
    assert_eq!(serde_json::to_value(&team).unwrap(), json!({"name": "T", "lead": {"label": "Lead", "subagents": [], "tab": true}, "teams": [], "limits": {"total": 4, "parallel": 2}}));

    // The v1 shapes, as a v1 client keeps them.
    #[derive(serde::Deserialize, Debug, PartialEq)]
    struct V1Task {
        id: String,
        phase: String,
        name: String,
        state: String,
        #[serde(default)]
        after: Vec<String>,
    }
    #[derive(serde::Deserialize, Debug)]
    struct V1Plan {
        tasks: Vec<V1Task>,
    }
    #[derive(serde::Deserialize, Debug)]
    #[serde(tag = "type", rename_all = "snake_case")]
    enum V1Msg {
        Plan { path: String, plan: Option<V1Plan>, versions: Vec<u64> },
    }
    let v2 = entries("server").into_iter().find(|(n, _)| n == "plan_v2").unwrap().1;
    let V1Msg::Plan { path, plan, versions } = serde_json::from_value::<V1Msg>(v2).unwrap();
    assert_eq!((path.as_str(), versions.len()), (APP, 1));
    let tasks = plan.unwrap().tasks;
    assert_eq!(tasks.len(), 6);
    assert_eq!(tasks[1], V1Task { id: "T02".into(), phase: "S1".into(), name: "Cache schema".into(), state: "working".into(), after: vec!["T01".into()] });
    // A v1 `plan` (no frontier) still parses here.
    let ServerMsg::Plan { frontier, .. } = serde_json::from_value::<ServerMsg>(json!({"type": "plan", "path": "C:\\a", "versions": []})).unwrap() else { panic!("not a plan") };
    assert_eq!(frontier, None);
}

/// The forward-compatible enums read a word this build doesn't know as unknown (the rest of the
/// message as usual); the strict ones refuse it.
#[test]
fn unknown_words_read_as_unknown_or_are_refused() {
    let one = |v: Value| serde_json::from_value::<ReportLine>(v).unwrap().kind;
    assert_eq!(one(json!({"kind": "celebrate"})), ReportKind::Other);
    assert_eq!(serde_json::from_value::<ReportState>(json!("asleep")).unwrap(), ReportState::Unknown);
    assert_eq!(serde_json::from_value::<ReportState>(json!("none")).unwrap(), ReportState::NoReports);
    assert_eq!(serde_json::from_value::<Severity>(json!("critical")).unwrap(), Severity::Unknown);
    assert_eq!(serde_json::from_value::<TicketIssue>(json!("odd")).unwrap(), TicketIssue::Unknown);
    assert_eq!(serde_json::from_value::<Freshness>(json!("ripe")).unwrap(), Freshness::Unknown);
    assert_eq!(serde_json::from_value::<OfferKind>(json!("tool")).unwrap(), OfferKind::Unknown);
    assert_eq!(serde_json::from_value::<OfferSource>(json!("ai")).unwrap(), OfferSource::Unknown);
    assert_eq!(serde_json::from_value::<OfferTrigger>(json!("moon")).unwrap(), OfferTrigger::Unknown);
    assert_eq!(serde_json::from_value::<TaskSize>(json!("XL")).unwrap(), TaskSize::Unknown);
    // Strict: a level, a role, an architect's model decide a brief.
    assert!(serde_json::from_value::<Leeway>(json!("yolo")).is_err());
    assert!(serde_json::from_value::<CosRole>(json!("boss")).is_err());
    assert!(serde_json::from_value::<ArchitectModel>(json!("haiku")).is_err());
    assert!(serde_json::from_value::<ClientMsg>(json!({"type": "set_cos_folder", "project": "C:\\a", "folder": "docs/cos", "leeway": "free"})).is_err());
    assert!(serde_json::from_value::<ClientMsg>(json!({"type": "set_cos_folder", "project": "C:\\a"})).is_err(), "a folder is never assumed");
    assert!(serde_json::from_value::<ClientMsg>(json!({"type": "questions_reply", "session_id": 1})).is_err());
    assert!(serde_json::from_value::<ClientMsg>(json!({"type": "offer_dismiss", "project": "C:\\a"})).is_err());
    // The team's new fields, both ways.
    let pick = ArchitectPick { model: ArchitectModel::Opus, effort: Some(Effort::Xhigh) };
    assert_eq!(serde_json::to_value(pick).unwrap(), json!({"model": "opus", "effort": "xhigh"}));
    assert_eq!(serde_json::from_value::<ArchitectPick>(json!({"model": "fable"})).unwrap(), ArchitectPick { model: ArchitectModel::Fable, effort: None });
    for (word, role) in [("architect", CosRole::Architect), ("scout", CosRole::Scout), ("team_lead", CosRole::TeamLead), ("implementer", CosRole::Implementer), ("merger", CosRole::Merger), ("reviewer_standards", CosRole::ReviewerStandards), ("reviewer_spec", CosRole::ReviewerSpec)] {
        assert_eq!(serde_json::from_value::<CosRole>(json!(word)).unwrap(), role);
    }
}

/// §2.10's table: what waits at each level; `budget` and `outside` always.
#[test]
fn the_leeway_levels_wait_on_their_kinds() {
    use ReportKind as K;
    let all = [K::Started, K::Done, K::Failed, K::Blocked, K::Retry, K::NeedsYou, K::Heartbeat, K::Budget, K::Final, K::Replan, K::Scope, K::Reroute, K::Outside, K::Phase, K::Other];
    let waits = |l: Leeway| all.iter().copied().filter(|k| l.waits(*k)).collect::<Vec<_>>();
    assert_eq!(waits(Leeway::Ask), [K::Budget, K::Replan, K::Scope, K::Reroute, K::Outside, K::Phase]);
    assert_eq!(waits(Leeway::Plan), [K::Budget, K::Scope, K::Outside]);
    assert_eq!(waits(Leeway::Goal), [K::Budget, K::Outside]);
    assert_eq!(serde_json::to_value([Leeway::Ask, Leeway::Plan, Leeway::Goal]).unwrap(), json!(["ask", "plan", "goal"]));
}

/// `fixtures/cos_roles.md` (§4.3): a body per role and per leeway level, each at most 2 000
/// characters, with only the renderer's placeholders; the scout writes only the pack, the
/// implementer starts from the integration tip in its own worktree, the merger never touches main,
/// and each level's line names exactly the kinds §2.10 says wait.
#[test]
fn the_role_bodies_fixture_holds_its_shape() {
    let md = include_str!("../fixtures/cos_roles.md").replace("\r\n", "\n");
    let mut sections: Vec<(&str, String)> = Vec::new();
    for part in md.split("\n## ").skip(1) {
        let (head, body) = part.split_once('\n').unwrap();
        sections.push((head.trim(), body.trim().to_owned()));
    }
    let keys: Vec<&str> = sections.iter().map(|(k, _)| *k).collect();
    assert_eq!(keys, ["architect", "scout", "team_lead", "implementer", "merger", "reviewer_standards", "reviewer_spec", "leeway: ask", "leeway: plan", "leeway: goal", "models: fixed", "models: smart"]);
    let known = ["{goal}", "{root}", "{folder}", "{integration}", "{name}", "{area}", "{total}", "{parallel}", "{n}", "{fixed}", "{leeway}", "{allowed}", "{tiers}"];
    for (k, body) in &sections {
        assert!(body.chars().count() <= 2000, "{k}: {} characters", body.chars().count());
        let mut rest = body.as_str();
        while let Some(i) = rest.find('{') {
            let end = rest[i..].find('}').map_or(rest.len(), |e| i + e + 1);
            let p = &rest[i..end];
            assert!(known.contains(&p), "{k}: placeholder {p}");
            rest = &rest[end..];
        }
        assert!(!body.contains("/model") && !body.contains("/effort"), "{k}: names a command");
    }
    let body = |k: &str| sections.iter().find(|(x, _)| *x == k).unwrap().1.clone();
    assert!(body("scout").contains("only under {root}/context/") && body("architect").contains("{root}/log/index.md"));
    // The folder is a placeholder everywhere: a project's own folder works (§2.2, question 2).
    for (k, b) in &sections {
        assert!(!b.contains("docs/cos"), "{k}: names docs/cos: use {{root}}");
    }
    assert!(body("implementer").contains("own worktree") && body("implementer").contains("{integration}"));
    assert!(body("merger").contains("Never touch main, never push"));
    // E2E run 3: a denied tool is a blocked line with an id and an ack (the merger's `git merge`
    // was denied, and no card showed); an answered ack's line repeats its id (its card stayed).
    for k in ["merger", "team_lead"] {
        assert!(body(k).contains("When a tool is denied") && body(k).contains("\"blocked\"") && body(k).contains("\"ack\": true"), "{k}");
    }
    // E2E run 4: auto mode denied the merger's merges and the worktree guard refused compound and
    // heredoc commands; a refused command is never run again without the user's answer.
    for k in ["merger", "implementer"] {
        assert!(body(k).contains("no heredocs, no `&&` chains") && body(k).to_lowercase().contains("never run a refused command again"), "{k}");
    }
    assert!(body("team_lead").contains("never re-run a refused command"));
    for k in ["leeway: ask", "leeway: plan", "leeway: goal"] {
        assert!(body(k).contains("The line that answers it repeats the same \"id\""), "{k}");
    }
    // Part S (§S.1, §S.2): Fixed starts agents by name with no model or effort; Smart is the routing
    // brief: cheap first, the allowlist, one tier up only on a model failure, at most twice, and each
    // spawn's model, effort, outcome and tokens reported. No settings key, no environment variable.
    assert!(body("models: fixed").contains("no model or effort of your own"));
    let smart = body("models: smart");
    for want in ["{allowed}", "{tiers}", "Cheap first", "one tier up only if", "at most twice", "\"spawned\"", "haiku, low", "sonnet, medium", "opus, medium to high"] {
        assert!(smart.contains(want), "models: smart lacks {want}");
    }
    for never in ["CLAUDE_CODE_EFFORT_LEVEL", "availableModels", "deniedModels"] {
        assert!(!smart.contains(never), "models: smart names {never}");
    }
    for (k, level) in [("leeway: ask", Leeway::Ask), ("leeway: plan", Leeway::Plan), ("leeway: goal", Leeway::Goal)] {
        let b = body(k);
        let waits = b.split("For a").nth(1).unwrap().split("write the report line").next().unwrap().to_owned();
        for kind in [ReportKind::Replan, ReportKind::Scope, ReportKind::Reroute, ReportKind::Budget, ReportKind::Outside, ReportKind::Phase] {
            let word = serde_json::to_value(kind).unwrap().as_str().unwrap().to_owned();
            assert_eq!(waits.contains(&word), level.waits(kind), "{k}: {word}");
        }
        // The change-request kinds (docs/plans/2026-11-29-change-requests-and-mockups.md, §2.4):
        // the level's "Change requests:" sentence says what `Leeway::waits_line` decides.
        let changes = b.split("Change requests: ").nth(1).unwrap_or_else(|| panic!("{k}: no change-request line"));
        let clause = |kind: &str| changes.split("; ").find(|c| c.starts_with(&format!("\"{kind}\" "))).unwrap_or_else(|| panic!("{k}: no {kind} clause")).to_owned();
        let line = |kind: ReportKind, reopened: &[&str], cancelled: &[&str]| ReportLine {
            kind,
            reopened: reopened.iter().map(|s| (*s).to_owned()).collect(),
            cancelled: cancelled.iter().map(|s| (*s).to_owned()).collect(),
            ..ReportLine::default()
        };
        let plan = BuildPlan { tasks: vec![PlanTask::new("T01", "S1", "done", TaskState::Done), PlanTask::new("T03", "S1", "working", TaskState::Working)], ..BuildPlan::default() };
        let p = Some(&plan);
        let (cuts, reopens_merged, reopens_open) = (line(ReportKind::ChangePlan, &[], &["T03"]), line(ReportKind::ChangePlan, &["T01"], &[]), line(ReportKind::ChangePlan, &["T03"], &[]));
        let cp = clause("change_plan");
        let want = match (level.waits_line(&cuts, p), level.waits_line(&reopens_merged, p), level.waits_line(&reopens_open, p)) {
            (true, true, true) => "always waits",
            (true, true, false) => "waits only if it cancels a ticket or reopens a merged one",
            (false, false, false) => "never waits",
            other => panic!("{k}: no words for {other:?}"),
        };
        assert!(cp.contains(want), "{k}: {cp}");
        for (kind, word) in [(ReportKind::LookQuestion, "look_question"), (ReportKind::Feasibility, "feasibility")] {
            let c = clause(word);
            let waits = level.waits_line(&line(kind, &[], &[]), p);
            assert!(c.contains(if waits { "always waits" } else { "never waits" }), "{k}: {c}");
        }
    }
}
