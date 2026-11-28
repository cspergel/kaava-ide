//! Smart mode's routing ledger (docs/plans/2026-11-28-chief-of-staff-teams.md, Part S, §S.5;
//! migration 0022): each spawn a team lead reported in its report file's `spawned`, as tags and
//! numbers (its model, effort, role, its ticket's area and size, outcome, tries, tokens), dated,
//! and the offers made from it once there is enough evidence.
//!
//! **Offers only** (SM5): nothing here writes a file or types. An offer is a [`Offer`] card; its
//! Accept is the agent-files preview's one Approve (the line goes into that lead's brief, with
//! Undo). The rows are filled from the report lines the Chief of Staff's watch already reads
//! ([`super::reports::Tail::take_fresh`]): no read of its own, no timer.
//!
//! Privacy (CS12): no prompt, goal or report text. The model is its alias, the effort one of Claude
//! Code's words, the outcome one of four tags, the role one of the roles' keys, the spawn's
//! identity a hash. Rows expire after [`KEEP_DAYS`]; Clear all deletes them ([`clear`]).

use anyhow::{Context, Result};
use kaava_ipc::cos::{CosRole, Offer, OfferKind, OfferSource, OfferTrigger, Spawned, model_alias};
use kaava_ipc::plan::{BuildPlan, TaskSize};
use rusqlite::params;

use crate::state::Db;

/// How long a row is kept.
pub const KEEP_DAYS: i64 = 90;
/// An offer needs this many samples of the choice it is about (and of the cheaper one it compares
/// with).
pub const MIN_SAMPLES: u32 = 5;
/// A choice that failed (or was retried) at least this share of the time, in percent, is offered
/// one tier up.
pub const RAISE_FAIL_PCT: u32 = 60;
/// A cheaper choice that passed at least this share of the time, in percent, beside a dearer one
/// that passed every time, is offered one tier down.
pub const LOWER_PASS_PCT: u32 = 80;
/// The most rows read for the offers.
pub const ROWS_READ: usize = 5000;

/// One row (see the migration).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub lead: String,
    pub spawn: String,
    pub at: u64,
    pub role: String,
    pub area: Option<String>,
    pub size: Option<String>,
    pub model: String,
    pub effort: Option<String>,
    pub outcome: String,
    pub tries: u32,
    pub tokens: Option<u64>,
}

/// The FNV-1a hash of `s`, hex: a spawn's identity without its words.
fn hash(s: &str) -> String {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for b in s.bytes() {
        h = (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
    }
    format!("{h:016x}")
}

fn role_tag(r: Option<&str>) -> String {
    let r = r.map(|r| r.trim().to_ascii_lowercase().replace([' ', '-'], "_"));
    let known = [CosRole::Architect, CosRole::Scout, CosRole::TeamLead, CosRole::Implementer, CosRole::Merger, CosRole::ReviewerStandards, CosRole::ReviewerSpec];
    match r {
        Some(r) => known.iter().map(|k| k.key()).find(|k| *k == r).unwrap_or("other").to_owned(),
        None => "other".to_owned(),
    }
}

fn effort_tag(e: Option<&str>) -> Option<String> {
    let e = e?.trim().to_ascii_lowercase();
    ["low", "medium", "high", "xhigh", "max"].contains(&e.as_str()).then_some(e)
}

/// A slug of an area: lower-case ASCII letters, digits and `-`, at most 40.
fn area_tag(a: &str) -> Option<String> {
    let s = crate::agents::claude::agent_files::slug(a);
    (!s.is_empty()).then_some(s)
}

/// The row for spawn `s` (identity `key`) of lead `lead`, read in a line of time `at` (else `now`):
/// its ticket's area and size from `plan`.
pub fn row_of(lead: &str, key: &str, at: Option<u64>, s: &Spawned, plan: Option<&BuildPlan>, now: u64) -> Row {
    let task = plan.and_then(|p| s.ticket.as_deref().and_then(|t| p.tasks.iter().find(|k| k.id.eq_ignore_ascii_case(t))));
    let size = task.and_then(|t| t.size).and_then(|z| match z {
        TaskSize::S => Some("S"),
        TaskSize::M => Some("M"),
        TaskSize::L => Some("L"),
        _ => None,
    });
    Row {
        lead: lead.to_owned(),
        spawn: hash(key),
        at: at.unwrap_or(now),
        role: role_tag(s.role.as_deref()),
        area: task.and_then(|t| t.area.as_deref()).and_then(area_tag),
        size: size.map(str::to_owned),
        model: s.model.as_deref().map_or("unknown", |m| model_alias(m).unwrap_or("other")).to_owned(),
        effort: effort_tag(s.effort.as_deref()),
        outcome: super::reports::outcome_tag(s.outcome.as_deref()).to_owned(),
        tries: s.tries.unwrap_or(1).clamp(1, 99),
        tokens: s.tokens,
    }
}

/// Records `rows` for project `project`: a spawn read again replaces its row (an outcome come in),
/// never doubles it.
pub fn record(db: &mut Db, project: &str, rows: &[Row]) -> Result<()> {
    let c = db.conn();
    for r in rows {
        c.execute(
            "INSERT INTO routing_ledger (project, lead, spawn, at, role, area, size, model, effort, outcome, tries, tokens) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12) \
             ON CONFLICT(project, lead, spawn) DO UPDATE SET at = excluded.at, role = excluded.role, area = excluded.area, size = excluded.size, model = excluded.model, effort = excluded.effort, outcome = excluded.outcome, tries = excluded.tries, tokens = excluded.tokens",
            params![project, r.lead, r.spawn, r.at.min(i64::MAX as u64) as i64, r.role, r.area, r.size, r.model, r.effort, r.outcome, r.tries, r.tokens.map(|t| t.min(i64::MAX as u64) as i64)],
        )
        .context("record a routing ledger row")?;
    }
    Ok(())
}

/// Project `project`'s rows, newest first (at most [`ROWS_READ`]).
pub fn rows(db: &mut Db, project: &str) -> Result<Vec<Row>> {
    let mut stmt = db.conn().prepare("SELECT lead, spawn, at, role, area, size, model, effort, outcome, tries, tokens FROM routing_ledger WHERE project = ?1 ORDER BY at DESC LIMIT ?2")?;
    let out = stmt
        .query_map(params![project, ROWS_READ as i64], |r| {
            Ok(Row {
                lead: r.get(0)?,
                spawn: r.get(1)?,
                at: r.get::<_, i64>(2)?.max(0) as u64,
                role: r.get(3)?,
                area: r.get(4)?,
                size: r.get(5)?,
                model: r.get(6)?,
                effort: r.get(7)?,
                outcome: r.get(8)?,
                tries: r.get::<_, i64>(9)?.clamp(0, 99) as u32,
                tokens: r.get::<_, Option<i64>>(10)?.map(|t| t.max(0) as u64),
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(out)
}

/// Rows older than [`KEEP_DAYS`] go.
pub fn expire(db: &mut Db, now_ms: i64) -> Result<usize> {
    Ok(db.conn().execute("DELETE FROM routing_ledger WHERE at < ?1", [now_ms - KEEP_DAYS * 24 * 3600 * 1000])?)
}

/// Clear all: every row.
pub fn clear(c: &rusqlite::Connection) -> rusqlite::Result<()> {
    c.execute("DELETE FROM routing_ledger", []).map(|_| ())
}

/// The next model up, for a raise.
fn up(m: &str) -> Option<&'static str> {
    match m {
        "haiku" => Some("sonnet"),
        "sonnet" => Some("opus"),
        _ => None,
    }
}

fn cap1(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or_else(String::new, |f| f.to_uppercase().collect::<String>() + c.as_str())
}

/// The offers the ledger's evidence makes (§S.5), each about one lead's tickets of one size:
/// - **raise:** a model that failed (or was retried) at least [`RAISE_FAIL_PCT`] % of
///   [`MIN_SAMPLES`] or more spawns, offered one tier up;
/// - **lower:** a model that passed every one of [`MIN_SAMPLES`] or more spawns, beside the model
///   one tier cheaper that passed at least [`LOWER_PASS_PCT`] % of its own [`MIN_SAMPLES`] or more,
///   offered one tier down.
///
/// Rows with no size or an unknown model are no evidence. Each offer's id is stable
/// (`route:<lead>:<size>:<model>:up|down`) so a dismissal holds. Pure.
pub fn offers(rows: &[Row]) -> Vec<Offer> {
    use std::collections::BTreeMap;
    // (lead, size, model) → (n, passed, failed or retried, tokens of the failed ones).
    type Key = (String, String, String);
    let mut g: BTreeMap<Key, (u32, u32, u32, u64)> = BTreeMap::new();
    for r in rows {
        let Some(size) = &r.size else { continue };
        if !kaava_ipc::cos::SMART_MODELS.contains(&r.model.as_str()) {
            continue;
        }
        let e = g.entry((r.lead.clone(), size.clone(), r.model.clone())).or_default();
        e.0 += 1;
        match r.outcome.as_str() {
            "pass" if r.tries <= 1 => e.1 += 1,
            "fail" | "retried" => {
                e.2 += 1;
                e.3 = e.3.saturating_add(r.tokens.unwrap_or(0));
            }
            // A pass on a later try: the model passed, but only after a failed one.
            "pass" => e.1 += 1,
            _ => {}
        }
    }
    let mut out = Vec::new();
    for ((lead, size, model), (n, passed, failed, wasted)) in &g {
        if *n < MIN_SAMPLES {
            continue;
        }
        if failed * 100 >= RAISE_FAIL_PCT * n
            && let Some(next) = up(model)
        {
            let tokens = if *wasted > 0 { format!(" (est. {}k tokens on them)", wasted.div_ceil(1000)) } else { String::new() };
            out.push(Offer {
                id: format!("route:{lead}:{size}:{model}:up"),
                at: None,
                kind: OfferKind::BriefTweak,
                source: OfferSource::Ledger,
                trigger: Some(OfferTrigger::Routing),
                role: Some(CosRole::TeamLead.key().to_owned()),
                text: format!("{} failed or was retried on {failed} of {n} size {size} spawns of {lead}{tokens}. Start size {size} tickets on {next} in {lead}'s brief?", cap1(model)),
                file: None,
                lead: Some(lead.clone()),
                note: Some(format!("Start size {size} tickets on {next}, not {model} (the routing ledger: {model} failed or was retried on {failed} of {n}).")),
            });
        }
        if passed == n {
            let cheaper = match model.as_str() {
                "opus" => "sonnet",
                "sonnet" => "haiku",
                _ => continue,
            };
            if let Some((cn, cp, _, _)) = g.get(&(lead.clone(), size.clone(), cheaper.to_owned()))
                && *cn >= MIN_SAMPLES
                && cp * 100 >= LOWER_PASS_PCT * cn
            {
                out.push(Offer {
                    id: format!("route:{lead}:{size}:{model}:down"),
                    at: None,
                    kind: OfferKind::BriefTweak,
                    source: OfferSource::Ledger,
                    trigger: Some(OfferTrigger::Routing),
                    role: Some(CosRole::TeamLead.key().to_owned()),
                    text: format!("{} passed {passed} of {n} size {size} spawns of {lead}; {cheaper} also passed {cp} of {cn}. Lower size {size} tickets to {cheaper} in {lead}'s brief?", cap1(model)),
                    file: None,
                    lead: Some(lead.clone()),
                    note: Some(format!("Start size {size} tickets on {cheaper}, not {model} (the routing ledger: {cheaper} passed {cp} of {cn}).")),
                });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(lead: &str, size: &str, model: &str, outcome: &str, n: usize) -> Vec<Row> {
        (0..n).map(|i| Row { lead: lead.into(), spawn: format!("{model}{outcome}{i}"), at: 1, role: "implementer".into(), area: None, size: Some(size.into()), model: model.into(), effort: None, outcome: outcome.into(), tries: 1, tokens: Some(20_000) }).collect()
    }

    /// §S.5's first example: haiku failed 4 of 5 M tickets → raise to sonnet, with the tokens.
    #[test]
    fn a_model_that_fails_most_of_five_is_offered_one_tier_up() {
        let mut rows = row("kaava-supervisor-lead", "M", "haiku", "fail", 4);
        rows.extend(row("kaava-supervisor-lead", "M", "haiku", "pass", 1));
        let o = offers(&rows);
        assert_eq!(o.len(), 1, "{o:?}");
        assert_eq!(o[0].id, "route:kaava-supervisor-lead:M:haiku:up");
        assert_eq!((o[0].kind, o[0].source, o[0].lead.as_deref()), (OfferKind::BriefTweak, OfferSource::Ledger, Some("kaava-supervisor-lead")));
        assert!(o[0].text.contains("4 of 5") && o[0].text.contains("est. 80k tokens") && o[0].text.contains("on sonnet"), "{}", o[0].text);
        assert!(o[0].note.as_deref().unwrap().starts_with("Start size M tickets on sonnet"));
    }

    /// Fewer than 5 samples, or a fail share under 60 %, is no evidence; opus has no tier above.
    #[test]
    fn too_few_samples_or_a_small_difference_makes_no_offer() {
        assert!(offers(&row("l", "M", "haiku", "fail", 4)).is_empty(), "4 samples");
        let mut rows = row("l", "M", "haiku", "fail", 2);
        rows.extend(row("l", "M", "haiku", "pass", 3));
        assert!(offers(&rows).is_empty(), "2 of 5 failed");
        assert!(offers(&row("l", "M", "opus", "fail", 9)).is_empty(), "nothing above opus");
        let mut nosize = row("l", "M", "haiku", "fail", 6);
        nosize.iter_mut().for_each(|r| r.size = None);
        assert!(offers(&nosize).is_empty(), "no size, no evidence");
    }

    /// §S.5's second example: opus passed 6 of 6 S tickets that sonnet also passes → lower.
    #[test]
    fn a_dear_model_that_always_passes_beside_a_cheap_one_that_does_is_offered_one_tier_down() {
        let mut rows = row("l", "S", "opus", "pass", 6);
        rows.extend(row("l", "S", "sonnet", "pass", 5));
        let o = offers(&rows);
        assert_eq!(o.iter().map(|o| o.id.as_str()).collect::<Vec<_>>(), ["route:l:S:opus:down"]);
        assert!(o[0].text.contains("6 of 6") && o[0].text.contains("sonnet also passed 5 of 5"));
        // The cheaper one with too few samples, or failing: none.
        assert!(offers(&row("l", "S", "opus", "pass", 6)).is_empty());
        let mut rows = row("l", "S", "opus", "pass", 6);
        rows.extend(row("l", "S", "sonnet", "fail", 5));
        assert!(offers(&rows).iter().all(|o| !o.id.ends_with(":down")));
    }

    /// The ledger keeps one row per spawn: read again (a restart re-reads the report file), it is
    /// replaced, not doubled; rows expire after 90 days; Clear all deletes them.
    #[test]
    fn a_spawn_read_again_is_one_row_and_rows_expire() {
        let dir = tempfile::tempdir().unwrap();
        let (mut db, _) = Db::open(dir.path(), std::sync::Arc::new(|| 1_795_700_000_000)).unwrap();
        let s = Spawned { role: Some("implementer".into()), ticket: Some("T02".into()), model: Some("claude-haiku-4".into()), effort: Some("low".into()), outcome: None, tries: Some(1), tokens: None };
        let plan: BuildPlan = serde_json::from_value(serde_json::json!({ "schema": "kaava.build-plan/2", "title": "t", "phases": [], "tasks": [{ "id": "T02", "phase": "S1", "name": "x", "state": "working", "size": "M", "area": "Supervisor core" }] })).unwrap();
        let r = row_of("kaava-lead", "t02|implementer|haiku|low|1", Some(5), &s, Some(&plan), 9);
        assert_eq!((r.model.as_str(), r.size.as_deref(), r.area.as_deref(), r.outcome.as_str(), r.effort.as_deref()), ("haiku", Some("M"), Some("supervisor-core"), "other", Some("low")));
        assert!(!r.spawn.contains("t02"), "the identity is a hash, no words");
        record(&mut db, "p", std::slice::from_ref(&r)).unwrap();
        let done = row_of("kaava-lead", "t02|implementer|haiku|low|1", Some(6), &Spawned { outcome: Some("pass".into()), ..s.clone() }, Some(&plan), 9);
        record(&mut db, "p", &[done]).unwrap();
        let rows = rows(&mut db, "p").unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].outcome, "pass");
        assert_eq!(expire(&mut db, 6 + KEEP_DAYS * 24 * 3600 * 1000).unwrap(), 0, "exactly 90 days: kept");
        assert_eq!(expire(&mut db, 7 + KEEP_DAYS * 24 * 3600 * 1000).unwrap(), 1);
        record(&mut db, "p", &rows).unwrap();
        clear(db.conn()).unwrap();
        assert!(super::rows(&mut db, "p").unwrap().is_empty());
    }

    /// Words a lead wrote never reach a row: an odd role, effort or outcome is a tag.
    #[test]
    fn a_row_holds_tags_only() {
        let s = Spawned { role: Some("Implementer of secret plan".into()), ticket: None, model: Some("gpt-x".into()), effort: Some("very hard".into()), outcome: Some("it went great".into()), tries: Some(500), tokens: Some(3) };
        let r = row_of("l", "k", None, &s, None, 42);
        assert_eq!((r.role.as_str(), r.model.as_str(), r.effort, r.outcome.as_str(), r.tries, r.at), ("other", "other", None, "other", 99, 42));
    }
}
