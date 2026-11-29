//! A goal's change requests as the views show them (docs/plans/2026-11-29-change-requests-and-mockups.md,
//! §2.4, §3.1, §3.2; CM-A2): the plan's `changes` entries, the lead's lines about each (a
//! `change_plan` not yet in the plan is shown too), and the human records `changes/C<n>.md` (their
//! front matter only), each with Kaava's state and the mismatches it found. Shown, never fixed;
//! nothing invented: an entry is the plan's, a line's or a record's.
//!
//! **State:** the plan's (or else the record's) `applied` or `declined`; else `waiting` while the
//! newest `change_plan` line said `"ack": true` and no later line repeats its id; else `applied`
//! once a `change_applied` line names it; else `replanning`.
//!
//! **Mismatches** ([`ChangeMismatchKind`]): a list of the lead's newest `change_plan` that differs
//! from the plan's entry, or an entry naming tickets the plan doesn't have (or a cancelled one that
//! isn't cancelled): `counts`; a `change_plan` that should have waited and didn't: `no_ack`; the
//! spec revised to the change's revision while its plan still waits: `spec_before_ack`.

use std::path::Path;

use kaava_ipc::{
    cos::{ChangeEntry, ChangeMismatch, ChangeMismatchKind, DanglingChange, LeadReport, ReportKind, ReportLine, SpecRev},
    plan::{BuildPlan, ChangeKind, ChangeState, PlanChange, TaskState},
};

use super::specrev::{front_matter, get, rev_word};

/// The most change records read per goal.
pub const RECORDS_MAX: usize = 50;

/// One `changes/C<n>.md`'s front matter (§3.2): Kaava reads nothing else of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    pub id: String,
    /// The file, relative to the project.
    pub file: String,
    pub at: Option<String>,
    pub kind: Option<ChangeKind>,
    pub rev: Option<u32>,
    pub state: Option<ChangeState>,
}

/// The goal's change records in `dir/changes/` (`rel`: the goal's folder relative to the project):
/// each `C<n>.md` whose front matter is read (64 KiB at most); the id is the file's, and a front
/// matter `id` that says another is ignored for the file's.
pub fn records(dir: &Path, rel: &str) -> Vec<Record> {
    let d = dir.join("changes");
    let mut out = Vec::new();
    for n in super::names(&d, ".md").into_iter().take(RECORDS_MAX) {
        let id = super::stem(&n).to_owned();
        if !crate::build_plan::change_id(&id) {
            continue;
        }
        let fm = super::log::small_text(&d.join(&n), super::FILE_MAX).and_then(|t| front_matter(&t)).unwrap_or_default();
        let kind = get(&fm, "kind").map(|k| serde_json::from_value(serde_json::Value::String(k.to_owned())).unwrap_or(ChangeKind::Unknown));
        let state = get(&fm, "state").map(|k| match k {
            "replanning" => ChangeState::Replanning,
            "applied" => ChangeState::Applied,
            "declined" => ChangeState::Declined,
            _ => ChangeState::Unknown,
        });
        out.push(Record { file: format!("{rel}/changes/{n}"), at: get(&fm, "at").map(str::to_owned), kind, rev: get(&fm, "rev").and_then(rev_word), state, id });
    }
    out
}

/// `C<n>`'s number, for the newest-first order.
fn number(id: &str) -> u64 {
    id[1..].parse().unwrap_or(0)
}

/// The lines of `reports` about change `id`, oldest first (a `change_plan` names it by `id` or
/// `change`; the others by `change`), with whether a later line answered each (repeats its id
/// without `ack`).
fn lines_of<'a>(reports: &'a [LeadReport], id: &str) -> Vec<(&'a ReportLine, bool)> {
    let mut out = Vec::new();
    for r in reports {
        for (i, l) in r.recent.iter().enumerate() {
            let about = l.change.as_deref() == Some(id) || (l.kind == ReportKind::ChangePlan && l.id.as_deref() == Some(id));
            if about {
                let answered = l.ack && l.id.as_deref().is_some_and(|x| r.recent[i + 1..].iter().any(|m| m.id.as_deref() == Some(x) && !m.ack));
                out.push((l, answered));
            }
        }
    }
    out.sort_by_key(|(l, _)| l.at.unwrap_or(0));
    out
}

/// The goal's change entries, newest first, and the tasks whose `changes` name a change no entry
/// has. `in_goal`: the plan's entries belong to this goal (its `cos.folder`, or the only goal); an
/// entry whose `record` is under `rel` belongs to it too.
pub fn entries(plan: Option<&BuildPlan>, rel: &str, in_goal: bool, records: &[Record], reports: &[LeadReport], spec_rev: Option<&SpecRev>, goal_tasks: &[&kaava_ipc::plan::PlanTask]) -> (Vec<ChangeEntry>, Vec<DanglingChange>) {
    let under = |f: &str| f.to_ascii_lowercase().starts_with(&format!("{}/", rel.to_ascii_lowercase()));
    let plan_entries: Vec<&PlanChange> = plan.map(|p| p.changes.iter().filter(|c| in_goal || c.record.as_deref().is_some_and(under)).collect()).unwrap_or_default();
    // Every id: the plan's, the lines', the records'.
    let mut ids: Vec<String> = plan_entries.iter().map(|c| c.id.clone()).collect();
    for r in reports {
        for l in &r.recent {
            let id = l.change.clone().or_else(|| (l.kind == ReportKind::ChangePlan).then(|| l.id.clone()).flatten()).filter(|c| crate::build_plan::change_id(c));
            if let Some(id) = id
                && !ids.contains(&id)
            {
                ids.push(id);
            }
        }
    }
    for r in records {
        if !ids.contains(&r.id) {
            ids.push(r.id.clone());
        }
    }
    let task = |id: &str| plan.and_then(|p| p.tasks.iter().find(|t| t.id == id));
    let mut out: Vec<ChangeEntry> = Vec::new();
    for id in &ids {
        let pe = plan_entries.iter().find(|c| c.id == *id).copied();
        let rec = records.iter().find(|r| r.id == *id);
        let lines = lines_of(reports, id);
        let newest_plan = lines.iter().rev().find(|(l, _)| l.kind == ReportKind::ChangePlan);
        let applied_line = lines.iter().any(|(l, _)| l.kind == ReportKind::ChangeApplied);
        let waiting = newest_plan.is_some_and(|(l, answered)| l.ack && !answered);
        let decided = pe.and_then(|c| c.state).filter(|s| matches!(s, ChangeState::Applied | ChangeState::Declined)).or_else(|| rec.and_then(|r| r.state).filter(|s| matches!(s, ChangeState::Applied | ChangeState::Declined)));
        let state = match decided {
            Some(s) => s,
            None if waiting => ChangeState::Waiting,
            None if applied_line => ChangeState::Applied,
            None => ChangeState::Replanning,
        };
        let from_line = |f: fn(&ReportLine) -> &Vec<String>| newest_plan.map(|(l, _)| f(l).clone()).unwrap_or_default();
        let mut e = ChangeEntry {
            id: id.clone(),
            at: pe.and_then(|c| c.at.clone()).or_else(|| rec.and_then(|r| r.at.clone())),
            kind: pe.and_then(|c| c.kind).or_else(|| rec.and_then(|r| r.kind)),
            summary: pe.and_then(|c| c.summary.clone()),
            // The plan's when it has the entry (a line's `rev` is a proposal); else the record's,
            // else the line's.
            rev: match pe {
                Some(c) => c.rev,
                None => rec.and_then(|r| r.rev).or_else(|| newest_plan.and_then(|(l, _)| l.rev)),
            },
            state,
            // The plan's lists when it has the entry; else what the lead's line proposed.
            reopened: pe.map_or_else(|| from_line(|l| &l.reopened), |c| c.reopened.clone()),
            added: pe.map_or_else(|| from_line(|l| &l.added), |c| c.added.clone()),
            cancelled: pe.map_or_else(|| from_line(|l| &l.cancelled), |c| c.cancelled.clone()),
            resplit: pe.map_or_else(|| newest_plan.map(|(l, _)| l.resplit.clone()).unwrap_or_default(), |c| c.resplit.clone()),
            mockups: pe.map(|c| c.mockups.clone()).unwrap_or_default(),
            record: rec.map(|r| r.file.clone()),
            mismatches: vec![],
        };
        // The lead's newest `change_plan` against the plan's entry, list by list.
        if let (Some(c), Some((l, _))) = (pe, newest_plan) {
            let mut same = |list: &str, said: &[String], found: &[String]| {
                let mut a: Vec<&String> = said.iter().collect();
                let mut b: Vec<&String> = found.iter().collect();
                a.sort();
                b.sort();
                if a != b {
                    e.mismatches.push(ChangeMismatch { kind: ChangeMismatchKind::Counts, list: Some(list.into()), said: Some(said.len() as u32), found: Some(found.len() as u32), ids: found.to_vec() });
                }
            };
            same("reopened", &l.reopened, &c.reopened);
            same("added", &l.added, &c.added);
            same("cancelled", &l.cancelled, &c.cancelled);
            let froms = |v: &[kaava_ipc::plan::Resplit]| v.iter().map(|r| r.from.clone()).collect::<Vec<_>>();
            same("resplit", &froms(&l.resplit), &froms(&c.resplit));
        }
        // The entry against the plan's tasks: a ticket it names that the plan doesn't have, or a
        // cancelled one that isn't cancelled.
        if let (Some(c), Some(_)) = (pe, plan) {
            for (list, named, ok) in [
                ("reopened", &c.reopened, (|_: TaskState| true) as fn(TaskState) -> bool),
                ("added", &c.added, |_| true),
                ("cancelled", &c.cancelled, |s| s == TaskState::Cancelled),
            ] {
                let found: Vec<String> = named.iter().filter(|t| task(t).is_some_and(|t| ok(t.state))).cloned().collect();
                if found.len() != named.len() && !e.mismatches.iter().any(|m| m.list.as_deref() == Some(list)) {
                    e.mismatches.push(ChangeMismatch { kind: ChangeMismatchKind::Counts, list: Some(list.into()), said: Some(named.len() as u32), found: Some(found.len() as u32), ids: found });
                }
            }
        }
        // A `change_plan` that should have waited and went ahead (its line's mark).
        if newest_plan.is_some_and(|(l, _)| l.mismatch) {
            e.mismatches.push(ChangeMismatch { kind: ChangeMismatchKind::NoAck, list: None, said: None, found: None, ids: vec![] });
        }
        // The spec revised to this change's revision while its plan still waits.
        if state == ChangeState::Waiting
            && let (Some(s), Some(r)) = (spec_rev, newest_plan.and_then(|(l, _)| l.rev).or(e.rev))
            && s.rev >= r
        {
            e.mismatches.push(ChangeMismatch { kind: ChangeMismatchKind::SpecBeforeAck, list: None, said: Some(r), found: Some(s.rev), ids: vec![] });
        }
        out.push(e);
    }
    out.sort_by_key(|a| std::cmp::Reverse(number(&a.id)));
    let known: Vec<&str> = plan.map(|p| p.changes.iter().map(|c| c.id.as_str()).collect()).unwrap_or_default();
    let mut dangling = Vec::new();
    for t in goal_tasks {
        for c in &t.changes {
            if !known.contains(&c.as_str()) && !out.iter().any(|e| e.id == *c) {
                dangling.push(DanglingChange { task: t.id.clone(), change: c.clone() });
            }
        }
    }
    (out, dangling)
}
