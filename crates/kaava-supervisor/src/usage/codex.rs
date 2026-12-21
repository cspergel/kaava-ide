//! Codex's usage, read-only (the adapters plan, §2.7 and Task C5): its rollouts' `token_count`
//! events. From openai/codex `57b493a` `protocol/src/protocol.rs` (verify with H-P1):
//!
//! - an `event_msg` whose payload `type` is `token_count` holds `info` (or `null`) with
//!   `total_token_usage` and `last_token_usage` (`input_tokens`, `cached_input_tokens`,
//!   `output_tokens`, `reasoning_output_tokens`, `total_tokens`), and `rate_limits` (or `null`)
//!   with `primary` and `secondary` windows: `used_percent` (a float; it **can exceed 100**),
//!   `window_minutes` and `resets_at` (**Unix seconds**), and `plan_type` (`plus`, `pro`, …);
//! - `rollout/src/policy.rs` keeps every `token_count` in the rollout.
//!
//! So the limits are Codex's own numbers, "from Codex", for the plan Codex names: never mixed with
//! Claude's windows (the account key is `codex:<plan>`, [`Limits::account`]). No provider is ever
//! called (AP13). Not wired to the meter yet: the forecaster's model takes Claude's windows only.

use std::{
    io::{Read, Seek, SeekFrom},
    path::Path,
};

use serde::Deserialize;

use crate::agents::{clock, codex::rollout};

/// A line is parsed only if it holds this.
pub const NEEDLE: &[u8] = b"\"token_count\"";
/// How much of a rollout's end [`latest`] reads.
pub const TAIL_MAX: u64 = 1 << 20;

/// Cumulative tokens of a session (`total_token_usage`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
pub struct Tokens {
    #[serde(default)]
    pub input_tokens: i64,
    #[serde(default)]
    pub cached_input_tokens: i64,
    #[serde(default)]
    pub output_tokens: i64,
    #[serde(default)]
    pub reasoning_output_tokens: i64,
    #[serde(default)]
    pub total_tokens: i64,
}

/// One rate-limit window as Codex reports it.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct Window {
    pub used_percent: f64,
    pub window_minutes: Option<i64>,
    /// Unix seconds.
    pub resets_at: Option<i64>,
}

/// A `token_count`'s limits.
#[derive(Debug, Clone, PartialEq)]
pub struct Limits {
    /// The line's time (Unix ms).
    pub at_ms: u64,
    pub plan: Option<String>,
    pub primary: Option<Window>,
    pub secondary: Option<Window>,
}

impl Limits {
    /// The forecaster's account key: Codex's windows are its plan's, never Claude's.
    pub fn account(&self) -> String {
        format!("codex:{}", self.plan.as_deref().unwrap_or("unknown"))
    }
}

/// What one `token_count` says.
#[derive(Debug, Clone, PartialEq)]
pub struct Count {
    pub at_ms: u64,
    pub total: Option<Tokens>,
    pub limits: Option<Limits>,
}

#[derive(Deserialize)]
struct Line {
    timestamp: String,
    #[serde(rename = "type")]
    kind: String,
    payload: Option<Payload>,
}

#[derive(Deserialize)]
struct Payload {
    #[serde(rename = "type")]
    kind: Option<String>,
    info: Option<Info>,
    rate_limits: Option<Rates>,
}

#[derive(Deserialize)]
struct Info {
    total_token_usage: Option<Tokens>,
}

#[derive(Deserialize)]
struct Rates {
    primary: Option<Window>,
    secondary: Option<Window>,
    plan_type: Option<String>,
}

/// One rollout line's `token_count`, or `None`.
pub fn parse(line: &[u8]) -> Option<Count> {
    memchr::memmem::find(line, NEEDLE)?;
    let l: Line = serde_json::from_slice(line).ok()?;
    let p = l.payload?;
    if l.kind != "event_msg" || p.kind.as_deref() != Some("token_count") {
        return None;
    }
    let at_ms = clock::parse(&l.timestamp)?;
    let limits = p.rate_limits.filter(|r| r.primary.is_some() || r.secondary.is_some()).map(|r| Limits { at_ms, plan: r.plan_type, primary: r.primary, secondary: r.secondary });
    Some(Count { at_ms, total: p.info.and_then(|i| i.total_token_usage), limits })
}

/// The newest limits any rollout under `home` reports: the last `token_count` with limits in the
/// end ([`TAIL_MAX`]) of the newest rollouts of the newest day folder that has any. Read-only,
/// each file opened shared and closed.
pub fn latest(home: &Path) -> Option<Limits> {
    let root = home.join(rollout::SESSIONS);
    for year in rollout::sorted_desc(&root) {
        for month in rollout::sorted_desc(&year) {
            for day in rollout::sorted_desc(&month) {
                let mut files: Vec<_> = std::fs::read_dir(&day)
                    .into_iter()
                    .flatten()
                    .flatten()
                    .filter(|e| e.file_name().to_str().and_then(rollout::name_id).is_some_and(|(_, zst)| !zst))
                    .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
                    .collect();
                files.sort_by_key(|f| std::cmp::Reverse(f.0));
                let found = files.iter().take(4).filter_map(|(_, p)| last_limits(p)).max_by_key(|l| l.at_ms);
                if found.is_some() {
                    return found;
                }
            }
        }
    }
    None
}

fn last_limits(path: &Path) -> Option<Limits> {
    let mut f = crate::agents::tail::open_shared(path).ok()?;
    let len = f.metadata().ok()?.len();
    f.seek(SeekFrom::Start(len.saturating_sub(TAIL_MAX))).ok()?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf).ok()?;
    drop(f);
    buf.split(|&b| b == b'\n').rev().filter_map(parse).find_map(|c| c.limits)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = include_str!("../../tests/fixtures/codex/legacy.rollout");
    const PAGINATED: &str = include_str!("../../tests/fixtures/codex/paginated.rollout");

    /// Codex CLI 0.179's recorded `token_count` (H-P1, 2026-12-20): one weekly window on its plan,
    /// no second one, as the meter sends it.
    #[test]
    fn codex_0179s_recorded_limits_are_one_weekly_window() {
        let fixture = include_str!("../../tests/fixtures/codex/recorded-0.179-turns.rollout");
        let last = fixture.lines().filter_map(|l| parse(l.as_bytes())).filter_map(|c| c.limits).next_back().unwrap();
        assert_eq!((last.plan.as_deref(), last.secondary), (Some("prolite"), None));
        assert_eq!(last.account(), "codex:prolite");
        let wire = super::super::service::codex_usage(&last);
        assert_eq!(wire.windows, [kaava_ipc::CodexWindow { used_pct: 14.0, minutes: Some(10080), resets_at: Some(1_798_327_295_000) }]);
        assert_eq!((wire.plan.as_deref(), wire.as_of), (Some("prolite"), last.at_ms));
    }

    #[test]
    fn a_token_count_gives_its_tokens_and_both_windows() {
        let counts: Vec<Count> = FIXTURE.lines().filter_map(|l| parse(l.as_bytes())).collect();
        assert_eq!(counts.len(), 1);
        let c = &counts[0];
        assert_eq!(c.total, Some(Tokens { input_tokens: 12000, cached_input_tokens: 8000, output_tokens: 900, reasoning_output_tokens: 300, total_tokens: 12900 }));
        let l = c.limits.as_ref().unwrap();
        assert_eq!(l.primary, Some(Window { used_percent: 12.5, window_minutes: Some(300), resets_at: Some(1_795_700_000) }));
        assert_eq!(l.secondary, Some(Window { used_percent: 40.0, window_minutes: Some(10080), resets_at: Some(1_796_200_000) }));
        assert_eq!(l.account(), "codex:plus");
        assert_eq!(l.at_ms, clock::parse("2026-11-27T09:15:23.000Z").unwrap());
    }

    #[test]
    fn no_info_and_over_a_hundred_percent_are_read_as_written() {
        let c: Vec<Count> = PAGINATED.lines().filter_map(|l| parse(l.as_bytes())).collect();
        assert_eq!(c[0].total, None, "info: null");
        let l = c[0].limits.as_ref().unwrap();
        assert_eq!((l.primary.unwrap().used_percent, l.secondary, l.account().as_str()), (101.5, None, "codex:pro"));
        assert_eq!(parse(br#"{"timestamp":"2026-11-27T09:15:23.000Z","type":"event_msg","payload":{"type":"token_count","info":null,"rate_limits":null}}"#).unwrap().limits, None);
        assert_eq!(parse(br#"{"timestamp":"2026-11-27T09:15:23.000Z","type":"event_msg","payload":{"type":"agent_message","message":"token_count"}}"#), None, "the word in a message is no count");
    }

    #[test]
    fn the_latest_limits_are_the_newest_rollouts_last() {
        let home = tempfile::tempdir().unwrap();
        assert_eq!(latest(home.path()), None);
        let old = home.path().join(r"sessions\2026\11\26");
        let new = home.path().join(r"sessions\2026\11\27");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::create_dir_all(&new).unwrap();
        std::fs::write(old.join("rollout-2026-11-26T10-00-00-019ac3f2-7d4e-7a10-9b2c-3e5f6a7b8c9d.jsonl"), FIXTURE).unwrap();
        assert_eq!(latest(home.path()).map(|l| l.account()), Some("codex:plus".into()), "an empty newer day is passed over");
        std::fs::write(new.join("rollout-2026-11-27T11-02-40-019ac412-0b1c-7e22-8a3d-4c5e6f708192.jsonl"), PAGINATED).unwrap();
        assert_eq!(latest(home.path()).map(|l| l.account()), Some("codex:pro".into()));
    }

    /// Only the day's newest rollouts are read (4, by write time): the newest of 6 is among them.
    #[test]
    fn of_many_rollouts_in_a_day_the_newest_written_are_read() {
        let home = tempfile::tempdir().unwrap();
        let day = home.path().join(r"sessions\2026\11\27");
        std::fs::create_dir_all(&day).unwrap();
        let base = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        for i in 0..6u64 {
            let plan = if i == 5 { "pro" } else { "plus" };
            let line = format!(r#"{{"timestamp":"2026-11-27T10:0{i}:00.000Z","type":"event_msg","payload":{{"type":"token_count","info":null,"rate_limits":{{"primary":{{"used_percent":1.0,"window_minutes":300,"resets_at":1795700000}},"plan_type":"{plan}"}}}}}}"#);
            let p = day.join(format!("rollout-2026-11-27T10-0{i}-00-019ac3f2-7d4e-7a10-9b2c-3e5f6a7b8c9{i}.jsonl"));
            std::fs::write(&p, line + "\n").unwrap();
            std::fs::File::options().write(true).open(&p).unwrap().set_modified(base + std::time::Duration::from_secs(60 * i)).unwrap();
        }
        assert_eq!(latest(home.path()).map(|l| l.account()), Some("codex:pro".into()));
    }
}
