//! The Chief of Staff's rows in `state.db` (migration 0020; docs/plans/2026-11-28-chief-of-staff-teams.md,
//! §5): each project's folder, leeway level and heartbeat; the offers the user dismissed; and each
//! finished run's numbers for the Effect line. Plain rows: paths, ids, fixed words and numbers only
//! (CS12: no goal, report or offer text is ever stored).

use anyhow::{Context, Result};
use kaava_ipc::cos::{DEFAULT_FOLDER, EFFECT_MIN_RUNS, HEARTBEAT_MIN_MINUTES, HEARTBEAT_MINUTES, Leeway, LeewayEffect};
use rusqlite::{OptionalExtension, params};

use super::Db;

/// A dismissal: Not now hides an offer for this long; Never for this, for good.
pub const NOT_NOW_MS: i64 = 24 * 3600 * 1000;
/// The longest heartbeat a project may set (minutes).
pub const HEARTBEAT_MAX_MINUTES: u32 = 120;

/// A project's settings: its folder, its level (none: never set), its heartbeat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub folder: String,
    pub leeway: Option<Leeway>,
    pub heartbeat_min: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { folder: DEFAULT_FOLDER.into(), leeway: None, heartbeat_min: HEARTBEAT_MINUTES }
    }
}

fn word(l: Leeway) -> &'static str {
    match l {
        Leeway::Ask => "ask",
        Leeway::Plan => "plan",
        Leeway::Goal => "goal",
    }
}

fn level(w: &str) -> Option<Leeway> {
    match w {
        "ask" => Some(Leeway::Ask),
        "plan" => Some(Leeway::Plan),
        "goal" => Some(Leeway::Goal),
        _ => None,
    }
}

/// Project `project`'s settings (the defaults when none were set).
pub fn settings(db: &mut Db, project: &str) -> Result<Settings> {
    let row = db
        .conn()
        .query_row("SELECT folder, leeway, heartbeat_min FROM cos_folders WHERE project = ?1", [project], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, i64>(2)?)))
        .optional()?;
    Ok(match row {
        Some((folder, leeway, hb)) => Settings { folder, leeway: leeway.as_deref().and_then(level), heartbeat_min: u32::try_from(hb).unwrap_or(HEARTBEAT_MINUTES).clamp(HEARTBEAT_MIN_MINUTES, HEARTBEAT_MAX_MINUTES) },
        None => Settings::default(),
    })
}

/// Sets project `project`'s folder, and its level and heartbeat when given (absent: unchanged).
pub fn set(db: &mut Db, project: &str, folder: &str, leeway: Option<Leeway>, heartbeat_min: Option<u32>) -> Result<Settings> {
    let mut s = settings(db, project)?;
    s.folder = folder.to_owned();
    if let Some(l) = leeway {
        s.leeway = Some(l);
    }
    if let Some(h) = heartbeat_min {
        s.heartbeat_min = h.clamp(HEARTBEAT_MIN_MINUTES, HEARTBEAT_MAX_MINUTES);
    }
    db.conn()
        .execute(
            "INSERT INTO cos_folders (project, folder, leeway, heartbeat_min) VALUES (?1, ?2, ?3, ?4) \
             ON CONFLICT(project) DO UPDATE SET folder = excluded.folder, leeway = excluded.leeway, heartbeat_min = excluded.heartbeat_min",
            params![project, s.folder, s.leeway.map(word), s.heartbeat_min],
        )
        .context("save the Chief of Staff's settings")?;
    Ok(s)
}

/// Offer `id` dismissed (`never`: for good).
pub fn dismiss(db: &mut Db, project: &str, id: &str, never: bool) -> Result<()> {
    let at = db.now_ms();
    db.conn()
        .execute(
            "INSERT INTO cos_offers (project, id, state, at) VALUES (?1, ?2, ?3, ?4) ON CONFLICT(project, id) DO UPDATE SET state = excluded.state, at = excluded.at",
            params![project, id, if never { "never" } else { "not_now" }, at],
        )
        .context("save an offer's dismissal")?;
    Ok(())
}

/// The offers hidden now: every Never, and each Not now younger than [`NOT_NOW_MS`].
pub fn hidden(db: &mut Db, project: &str) -> Result<Vec<String>> {
    let now = db.now_ms();
    let mut stmt = db.conn().prepare("SELECT id FROM cos_offers WHERE project = ?1 AND (state = 'never' OR at > ?2) ORDER BY id")?;
    let rows = stmt.query_map(params![project, now - NOT_NOW_MS], |r| r.get::<_, String>(0))?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// How many goals [`goals`] gives at most (the newest).
pub const GOALS_MAX: usize = 64;

/// Notes that project `project`'s Chief of Staff folder holds goals `slugs` (each kept once, with
/// when it was first read).
pub fn note_goals(db: &mut Db, project: &str, slugs: &[String]) -> Result<()> {
    let at = db.now_ms();
    let tx = db.conn().unchecked_transaction()?;
    for s in slugs.iter().filter(|s| !s.is_empty() && s.len() <= 128) {
        tx.execute("INSERT OR IGNORE INTO cos_goals (project, slug, at) VALUES (?1, ?2, ?3)", params![project, s, at]).context("note a Chief of Staff goal")?;
    }
    tx.commit()?;
    Ok(())
}

/// Every goal Kaava has read in project `project` (E2E run 4: "first run" comes from here, never
/// from what one worktree holds): the ones [`note_goals`] kept and the goals of its recorded runs,
/// oldest first, at most [`GOALS_MAX`] (the newest).
pub fn goals(db: &mut Db, project: &str) -> Result<Vec<String>> {
    let mut stmt = db.conn().prepare(
        "SELECT slug, MIN(at) AS first FROM (SELECT slug, at FROM cos_goals WHERE project = ?1          UNION ALL SELECT substr(run, 1, instr(run, '@') - 1), at FROM cos_runs WHERE project = ?1 AND instr(run, '@') > 1)          GROUP BY slug ORDER BY first DESC, slug LIMIT ?2",
    )?;
    let mut out = stmt.query_map(params![project, GOALS_MAX as i64], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    out.reverse();
    Ok(out)
}

/// A finished run's numbers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub run: String,
    pub level: Leeway,
    pub tickets: u32,
    pub median_merge_ms: Option<u64>,
    pub tokens: Option<u64>,
    pub est: bool,
    pub reworked: u32,
    pub findings: u32,
}

/// Records run `r` of project `project`, once (a run read again is not counted twice).
pub fn record_run(db: &mut Db, project: &str, r: &Run) -> Result<bool> {
    let at = db.now_ms();
    let n = db
        .conn()
        .execute(
            "INSERT OR IGNORE INTO cos_runs (project, run, level, at, tickets, median_merge_ms, tokens, est, reworked, findings) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![project, r.run, word(r.level), at, r.tickets, r.median_merge_ms.map(|v| v.min(i64::MAX as u64) as i64), r.tokens.map(|v| v.min(i64::MAX as u64) as i64), r.est, r.reworked, r.findings],
        )
        .context("record a Chief of Staff run")?;
    Ok(n == 1)
}

/// The median of `v` (the lower of the two middles for an even count); none for none.
pub fn median(v: &mut [u64]) -> Option<u64> {
    if v.is_empty() {
        return None;
    }
    v.sort_unstable();
    Some(v[(v.len() - 1) / 2])
}

/// The Effect figures per level (CS13): only a level with [`EFFECT_MIN_RUNS`] runs or more; the
/// median over its runs' medians; totals; `est` when any run's tokens were estimated or missing.
pub fn effect(db: &mut Db, project: &str) -> Result<Vec<LeewayEffect>> {
    let mut stmt = db.conn().prepare("SELECT level, tickets, median_merge_ms, tokens, est, reworked, findings FROM cos_runs WHERE project = ?1 ORDER BY at")?;
    let rows = stmt
        .query_map([project], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, Option<i64>>(2)?, r.get::<_, Option<i64>>(3)?, r.get::<_, bool>(4)?, r.get::<_, i64>(5)?, r.get::<_, i64>(6)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut out = Vec::new();
    for lv in [Leeway::Ask, Leeway::Plan, Leeway::Goal] {
        let runs: Vec<_> = rows.iter().filter(|r| level(&r.0) == Some(lv)).collect();
        if (runs.len() as u32) < EFFECT_MIN_RUNS {
            continue;
        }
        let n = |v: i64| u32::try_from(v).unwrap_or(0);
        let mut medians: Vec<u64> = runs.iter().filter_map(|r| r.2).map(|v| v.max(0) as u64).collect();
        let tokens = runs.iter().try_fold(0u64, |a, r| r.3.map(|t| a.saturating_add(t.max(0) as u64)));
        let any_tokens = runs.iter().any(|r| r.3.is_some());
        out.push(LeewayEffect {
            level: lv,
            runs: runs.len() as u32,
            median_merge_ms: median(&mut medians),
            tickets: runs.iter().map(|r| n(r.1)).sum(),
            tokens: tokens.or_else(|| any_tokens.then(|| runs.iter().filter_map(|r| r.3).map(|t| t.max(0) as u64).sum())),
            est: runs.iter().any(|r| r.4 || r.3.is_none()),
            reworked: runs.iter().map(|r| n(r.5)).sum(),
            findings: runs.iter().map(|r| n(r.6)).sum(),
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> (tempfile::TempDir, Db) {
        let dir = tempfile::tempdir().unwrap();
        let (db, _) = Db::open(dir.path(), std::sync::Arc::new(|| 1_795_700_000_000)).unwrap();
        (dir, db)
    }

    #[test]
    fn settings_default_then_keep_what_was_set() {
        let (_d, mut db) = db();
        assert_eq!(settings(&mut db, "C:\\a").unwrap(), Settings::default());
        set(&mut db, "C:\\a", "notes/cos", Some(Leeway::Plan), Some(2)).unwrap();
        assert_eq!(settings(&mut db, "C:\\a").unwrap(), Settings { folder: "notes/cos".into(), leeway: Some(Leeway::Plan), heartbeat_min: HEARTBEAT_MIN_MINUTES });
        set(&mut db, "C:\\a", "docs/cos", None, None).unwrap();
        assert_eq!(settings(&mut db, "C:\\a").unwrap().leeway, Some(Leeway::Plan), "absent: unchanged");
    }

    #[test]
    fn a_dismissal_hides_an_offer() {
        let (_d, mut db) = db();
        dismiss(&mut db, "p", "R3", false).unwrap();
        dismiss(&mut db, "p", "tries:T04", true).unwrap();
        assert_eq!(hidden(&mut db, "p").unwrap(), ["R3", "tries:T04"]);
        db.conn().execute("UPDATE cos_offers SET at = at - ?1", [NOT_NOW_MS + 1]).unwrap();
        assert_eq!(hidden(&mut db, "p").unwrap(), ["tries:T04"], "Not now is over; Never stays");
        assert!(hidden(&mut db, "q").unwrap().is_empty());
    }

    /// E2E run 4: the goals read in a project, kept once each, with a recorded run's goal; another
    /// project's are not its.
    #[test]
    fn the_goals_read_are_kept_per_project() {
        let (_d, mut db) = db();
        assert!(goals(&mut db, "p").unwrap().is_empty());
        note_goals(&mut db, "p", &["goal-a".into()]).unwrap();
        note_goals(&mut db, "p", &["goal-a".into(), String::new()]).unwrap();
        note_goals(&mut db, "q", &["other".into()]).unwrap();
        assert_eq!(goals(&mut db, "p").unwrap(), ["goal-a"]);
        let run = Run { run: "goal-r@1795700000000".into(), level: Leeway::Ask, tickets: 1, median_merge_ms: None, tokens: None, est: true, reworked: 0, findings: 0 };
        record_run(&mut db, "p", &run).unwrap();
        let mut g = goals(&mut db, "p").unwrap();
        g.sort();
        assert_eq!(g, ["goal-a", "goal-r"], "a recorded run's goal counts");
        assert_eq!(goals(&mut db, "q").unwrap(), ["other"]);
    }

    /// CS13: no figures from fewer than 2 runs; once counted, a run read again isn't counted twice.
    #[test]
    fn effect_needs_two_runs_per_level() {
        let (_d, mut db) = db();
        let run = |name: &str, level, median, tokens| Run { run: name.into(), level, tickets: 3, median_merge_ms: Some(median), tokens, est: false, reworked: 1, findings: 2 };
        assert!(record_run(&mut db, "p", &run("a@1", Leeway::Plan, 100, Some(1000))).unwrap());
        assert!(!record_run(&mut db, "p", &run("a@1", Leeway::Plan, 100, Some(1000))).unwrap(), "once");
        record_run(&mut db, "p", &run("b@1", Leeway::Ask, 50, None)).unwrap();
        assert!(effect(&mut db, "p").unwrap().is_empty(), "one run per level: nothing shown");
        record_run(&mut db, "p", &run("c@1", Leeway::Plan, 300, Some(500))).unwrap();
        let e = effect(&mut db, "p").unwrap();
        assert_eq!(e, [LeewayEffect { level: Leeway::Plan, runs: 2, median_merge_ms: Some(100), tickets: 6, tokens: Some(1500), est: false, reworked: 2, findings: 4 }]);
        record_run(&mut db, "p", &run("d@1", Leeway::Ask, 70, None)).unwrap();
        let ask = effect(&mut db, "p").unwrap().into_iter().find(|x| x.level == Leeway::Ask).unwrap();
        assert_eq!((ask.tokens, ask.est), (None, true), "no figure: est, never a zero");
    }
}
