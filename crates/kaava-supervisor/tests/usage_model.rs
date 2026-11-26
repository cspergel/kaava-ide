//! The quota forecaster's model (its plan's Task 4): cases F1 to F10, and the synthetic usage
//! fixtures of Task 1 read into its inputs. Pure: no clock, no files but the fixtures.

use std::collections::HashMap;

use kaava_supervisor::usage::{
    model::{self, Attribution, CeilingFrom, ExactPoint, HitWindow, Inputs, LimitHit, NoForecast, Settings, Source, Tokens, Unit, UsageEvent, UserCeiling, Warn, Who, MIN},
    statusline::SessionExact,
};
use serde_json::Value;

/// 2026-11-26 12:00 UTC.
const T0: u64 = 1_795_694_400_000;
const H: u64 = 60 * MIN;

fn ev(at_ms: u64, session: &str, attribution: Attribution, model: &str, tokens: Tokens) -> UsageEvent {
    UsageEvent { at_ms, session: session.into(), attribution, model: model.into(), tokens }
}

fn out(n: u64) -> Tokens {
    Tokens { output: n, ..Default::default() }
}

fn pt(at_ms: u64, used_pct: f64, resets_at_ms: u64) -> ExactPoint {
    ExactPoint { at_ms, used_pct, resets_at_s: resets_at_ms / 1000 }
}

struct Case {
    now: u64,
    events: Vec<UsageEvent>,
    exact: Vec<ExactPoint>,
    week: Vec<ExactPoint>,
    hits: Vec<LimitHit>,
    learned: Option<model::LearnedCeiling>,
    settings: Settings,
    sessions: HashMap<String, SessionExact>,
}

impl Case {
    fn new(now: u64) -> Self {
        Self { now, events: Vec::new(), exact: Vec::new(), week: Vec::new(), hits: Vec::new(), learned: None, settings: Settings::default(), sessions: HashMap::new() }
    }
    fn run(&self) -> model::Model {
        model::run(&Inputs {
            now_ms: self.now,
            events: &self.events,
            exact_5h: &self.exact,
            exact_7d: &self.week,
            hits: &self.hits,
            learned: self.learned,
            sessions_exact: &self.sessions,
            settings: &self.settings,
        })
    }
}

/// The usage fixtures, read as the reader will (Task 2): one event per `message.id` with its
/// largest output; attribution by `entrypoint`.
fn fixture_events(name: &str, attribution: Option<Attribution>) -> (Vec<UsageEvent>, Vec<LimitHit>) {
    let bytes = std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude-sessions").join(name)).unwrap();
    let mut by_id: Vec<(String, UsageEvent)> = Vec::new();
    let mut hits = Vec::new();
    for line in bytes.split(|&b| b == b'\n').filter(|l| !l.is_empty()) {
        let r: Value = serde_json::from_slice(line).unwrap();
        if r["type"] != "assistant" {
            continue;
        }
        let at = kaava_supervisor::agents::claude::clock::parse(r["timestamp"].as_str().unwrap()).unwrap();
        let session = r["sessionId"].as_str().unwrap().to_owned();
        if r["isApiErrorMessage"] == true {
            if r["error"] == "rate_limit" {
                let info = &r["apiErrorParams"]["rate_limit_info"];
                hits.push(LimitHit { at_ms: at, session, window: HitWindow::from_type(info["rateLimitType"].as_str().unwrap_or("")), resets_at_s: info["resetsAt"].as_u64() });
            }
            continue;
        }
        let u = &r["message"]["usage"];
        let n = |k: &str| u[k].as_u64().unwrap_or(0);
        let tokens = Tokens {
            input: n("input_tokens"),
            output: n("output_tokens"),
            cache_write_5m: u["cache_creation"]["ephemeral_5m_input_tokens"].as_u64().unwrap_or(0),
            cache_write_1h: u["cache_creation"]["ephemeral_1h_input_tokens"].as_u64().unwrap_or(0),
            cache_read: n("cache_read_input_tokens"),
        };
        let attribution = attribution.unwrap_or(match r["entrypoint"].as_str() {
            Some("cli") => Attribution::KaavaTab,
            _ => Attribution::Background,
        });
        let e = ev(at, &session, attribution, r["message"]["model"].as_str().unwrap(), tokens);
        let id = r["message"]["id"].as_str().unwrap().to_owned();
        match by_id.iter_mut().find(|(k, _)| *k == id) {
            Some((_, old)) if e.tokens.output > old.tokens.output => *old = e,
            Some(_) => {}
            None => by_id.push((id, e)),
        }
    }
    (by_id.into_iter().map(|(_, e)| e).collect(), hits)
}

fn sum(events: &[UsageEvent]) -> [u64; 4] {
    events.iter().fold([0; 4], |a, e| [a[0] + e.tokens.input, a[1] + e.tokens.output, a[2] + e.tokens.cache_write(), a[3] + e.tokens.cache_read])
}

#[test]
fn the_fixtures_give_the_readmes_totals_one_count_per_message() {
    let cases: [(&str, [u64; 4], usize); 4] = [
        ("usage-split-records.jsonl", [12, 1775, 13_200, 78_900], 4),
        ("usage-subagent.jsonl", [8, 860, 9_500, 8_000], 2),
        ("sdk-background-usage.jsonl", [5, 240, 5_600, 5_200], 2),
        ("sdk-background-usage-2.0.77.jsonl", [2_100, 105, 0, 0], 2),
    ];
    for (name, totals, messages) in cases {
        let (events, _) = fixture_events(name, None);
        assert_eq!(sum(&events), totals, "{name}");
        assert_eq!(events.len(), messages, "{name}");
    }
    let (events, _) = fixture_events("sdk-background-usage.jsonl", None);
    assert!(events.iter().all(|e| e.attribution == Attribution::Background), "entrypoint sdk-ts is background");
    let (events, _) = fixture_events("sdk-background-usage-2.0.77.jsonl", None);
    assert!(events.iter().all(|e| e.attribution == Attribution::Background), "no entrypoint is background");
}

/// The model over a whole morning of the fixtures: the main session, its subagent and the plugin.
#[test]
fn the_fixtures_window_level_and_shares() {
    let (mut events, _) = fixture_events("usage-split-records.jsonl", None);
    events.extend(fixture_events("usage-subagent.jsonl", None).0);
    events.extend(fixture_events("sdk-background-usage.jsonl", None).0);
    events.sort_by_key(|e| e.at_ms);
    let first = events[0].at_ms;
    let mut c = Case::new(first + 10 * MIN);
    c.events = events;
    let m = c.run();
    let w = &m.five_hour;
    assert_eq!(w.source, Source::Estimate);
    assert_eq!(w.start_est_ms, Some(first), "the window starts at the first usage, not rounded");
    assert_eq!(w.resets_at_ms, Some(first + 5 * H));
    assert_eq!(w.level_tokens, [12 + 1775 + 13_200 + 78_900, 8 + 860 + 9_500 + 8_000, 5 + 240 + 5_600 + 5_200].iter().sum::<u64>());
    assert_eq!(w.no_forecast, Some(NoForecast::NoCeiling));
    assert!(w.unpriced_models.is_empty(), "opus 5.5 and fable 5.2 are priced");
    assert_eq!(m.share_unit, Unit::CostEq);
    // One Kaava tab (the session with its subagent) and the plugin.
    assert_eq!(m.sessions.len(), 1);
    let s = &m.sessions[0];
    assert!((s.share_15m + m.other.share_15m - 1.0).abs() < 1e-9);
    assert_eq!(m.other.kinds, [Attribution::Background]);
    assert!(s.cost_eq_window > 0.0 && m.other.cost_eq_window > 0.0);
}

/// F1: Exact, 40 % to 52 % over 15 minutes, resets in 2 h: a hit about an hour on, before the
/// reset; `soon` (exactly 60 minutes is within 60).
#[test]
fn f1_exact_pace_projects_a_hit_before_the_reset() {
    let now = T0;
    let resets = now + 2 * H;
    let mut c = Case::new(now);
    c.exact = [40.0, 44.0, 48.0, 52.0].iter().enumerate().map(|(k, p)| pt(now - 15 * MIN + k as u64 * 5 * MIN, *p, resets)).collect();
    let w = c.run().five_hour;
    assert_eq!(w.source, Source::ClaudeCode);
    assert_eq!(w.level_pct, Some(52.0), "the last sample, unchanged");
    assert_eq!(w.resets_at_ms, Some(resets));
    assert_eq!(w.start_est_ms, Some(resets - 5 * H));
    let p = w.pace_15m.unwrap();
    assert!((p - 0.8).abs() < 1e-9, "{p}");
    let f = w.forecast.unwrap();
    assert_eq!(f.at_ms, now + 60 * MIN);
    assert!(f.before_reset);
    assert_eq!(w.warn, Warn::Soon);
    assert_eq!(w.ceiling, None, "Exact needs no ceiling of Kaava's");
    // A minute slower: 61 minutes away is not within 60.
    c.exact = [40.0, 43.95, 47.9, 51.85].iter().enumerate().map(|(k, p)| pt(now - 15 * MIN + k as u64 * 5 * MIN, *p, resets)).collect();
    let w = c.run().five_hour;
    assert!(w.forecast.unwrap().at_ms > now + 60 * MIN);
    assert_eq!(w.warn, Warn::None);
    // Two minutes on with no new sample: the hit time is counted from the last sample, not now.
    c.exact = [40.0, 44.0, 48.0, 52.0].iter().enumerate().map(|(k, p)| pt(now - 15 * MIN + k as u64 * 5 * MIN, *p, resets)).collect();
    c.now = now + 2 * MIN;
    assert_eq!(c.run().five_hour.forecast.unwrap().at_ms, now + 60 * MIN);
}

/// The range: a pace that picked up in the last 5 minutes brings the early end forward.
#[test]
fn the_forecast_has_a_range_from_the_5_and_15_minute_paces() {
    let now = T0;
    let resets = now + 4 * H;
    let mut c = Case::new(now);
    c.exact = vec![pt(now - 12 * MIN, 40.0, resets), pt(now - 8 * MIN, 42.0, resets), pt(now - 4 * MIN, 44.0, resets), pt(now - 2 * MIN, 46.0, resets), pt(now, 48.0, resets)];
    let w = c.run().five_hour;
    let (p15, p5) = (w.pace_15m.unwrap(), w.pace_5m.unwrap());
    assert!((p5 - 1.0).abs() < 1e-9 && p15 < p5, "{p15} {p5}");
    let f = w.forecast.unwrap();
    assert_eq!(f.from_ms, now + 52 * MIN, "52 points left at 1 a minute");
    assert_eq!(f.to_ms, f.at_ms, "the 15-minute pace is the slower end and the estimate");
    assert!(f.from_ms < f.at_ms);
}

/// F2: Exact, 90 % to 91 % over 15 minutes, resets in 20 minutes: the reset comes first, so no
/// warning, even at 90 % (the plan's decision for F2: QF6's 90 % rule yields to a pace that shows
/// the reset first).
#[test]
fn f2_no_warning_when_the_reset_comes_first() {
    let now = T0;
    let resets = now + 20 * MIN;
    let mut c = Case::new(now);
    c.exact = vec![pt(now - 15 * MIN, 90.0, resets), pt(now - 10 * MIN, 90.33, resets), pt(now - 5 * MIN, 90.67, resets), pt(now, 91.0, resets)];
    let w = c.run().five_hour;
    let f = w.forecast.unwrap();
    assert!(!f.before_reset && f.at_ms > resets);
    assert_eq!(w.warn, Warn::None);
    // At 91 % with no pace known (one sample), the 90 % rule warns.
    c.exact = vec![pt(now, 91.0, resets)];
    let w = c.run().five_hour;
    assert_eq!((w.forecast, w.no_forecast, w.warn), (None, Some(NoForecast::TooFewSamples), Warn::Imminent));
    // At 89.9 %: below the threshold.
    c.exact = vec![pt(now, 89.9, resets)];
    assert_eq!(c.run().five_hour.warn, Warn::None);
}

/// A hit within 20 minutes is `imminent`; 100 % used is `hit`.
#[test]
fn imminent_within_20_minutes_and_hit_at_100() {
    let now = T0;
    let resets = now + 3 * H;
    let mut c = Case::new(now);
    c.exact = vec![pt(now - 10 * MIN, 60.0, resets), pt(now - 5 * MIN, 70.0, resets), pt(now, 80.0, resets)];
    let w = c.run().five_hour;
    assert_eq!(w.forecast.unwrap().at_ms, now + 10 * MIN);
    assert_eq!(w.warn, Warn::Imminent);
    c.exact.push(pt(now + 1, 100.0, resets));
    c.now += 1;
    assert_eq!(c.run().five_hour.warn, Warn::Hit);
}

/// No forecast from too few samples: one, or three spanning under 5 minutes.
#[test]
fn a_forecast_needs_three_samples_over_five_minutes() {
    let now = T0;
    let r = now + H;
    let mut c = Case::new(now);
    c.exact = vec![pt(now, 50.0, r)];
    assert_eq!(c.run().five_hour.no_forecast, Some(NoForecast::TooFewSamples));
    c.exact = vec![pt(now - 10 * MIN, 40.0, r), pt(now, 50.0, r)];
    assert_eq!(c.run().five_hour.no_forecast, Some(NoForecast::TooFewSamples), "two samples");
    c.exact = vec![pt(now - 4 * MIN, 40.0, r), pt(now - 2 * MIN, 45.0, r), pt(now, 50.0, r)];
    assert_eq!(c.run().five_hour.no_forecast, Some(NoForecast::TooFewSamples), "three in 4 minutes");
    c.exact.insert(0, pt(now - 5 * MIN, 37.5, r));
    assert!(c.run().five_hour.forecast.is_some(), "four spanning exactly 5 minutes");
    c.exact = vec![pt(now - 10 * MIN, 50.0, r), pt(now - 5 * MIN, 50.0, r), pt(now, 50.0, r)];
    assert_eq!(c.run().five_hour.no_forecast, Some(NoForecast::NotRising));
}

/// F3: Estimate with no ceiling: tokens and pace, no percentage, no forecast, and why.
#[test]
fn f3_estimate_without_a_ceiling_never_forecasts() {
    let now = T0 + 2 * H;
    let mut c = Case::new(now);
    c.events = (0..20).map(|k| ev(T0 + k * 6 * MIN, "s1", Attribution::KaavaTab, "claude-opus-5-5", out(10_000))).collect();
    c.events.push(ev(now - MIN, "s1", Attribution::KaavaTab, "claude-opus-5-5", out(30_000)));
    let w = c.run().five_hour;
    assert_eq!(w.source, Source::Estimate);
    assert_eq!(w.level_pct, None, "no percentage of a ceiling nobody gave");
    assert_eq!((w.forecast, w.ceiling), (None, None));
    assert_eq!(w.no_forecast, Some(NoForecast::NoCeiling));
    assert_eq!(w.level_tokens, 230_000);
    assert!((w.tokens_per_min_15m - (10_000.0 * 2.0 + 30_000.0) / 15.0).abs() < 1e-9, "{}", w.tokens_per_min_15m);
    assert_eq!(w.warn, Warn::None);
}

/// F4: Estimate with a learned ceiling: a forecast, labelled as the ceiling's, with its date.
#[test]
fn f4_estimate_with_a_learned_ceiling_forecasts_with_its_date() {
    // Yesterday: a 5-hour limit hit at $50 of usage.
    let y = T0 - 24 * H;
    let past: Vec<UsageEvent> = (0..10).map(|k| ev(y + k * 10 * MIN, "s0", Attribution::KaavaTab, "claude-opus-5-5", out(250_000))).collect();
    let hit = LimitHit { at_ms: y + 95 * MIN, session: "s0".into(), window: HitWindow::FiveHour, resets_at_s: None };
    let learned = model::learn(&past, &hit, false).unwrap();
    assert_eq!((learned.cost_eq, learned.tokens, learned.at_ms), (Some(50.0), 2_500_000, hit.at_ms));
    assert_eq!(model::learn(&past, &hit, true), None, "not when another device's use is known in it");
    assert_eq!(model::learn(&past, &LimitHit { window: HitWindow::SevenDay, ..hit.clone() }, false), None, "a weekly hit is no 5-hour ceiling");
    assert_eq!(model::learn(&past, &LimitHit { window: HitWindow::Unknown, ..hit.clone() }, false), None);
    // Today: $1 a minute (50 000 output tokens of Opus 5.5) for 15 minutes, $15 so far.
    let now = T0 + 15 * MIN;
    let mut c = Case::new(now);
    c.learned = Some(learned);
    c.events = (1..=15).map(|k| ev(T0 + k * MIN, "s1", Attribution::KaavaTab, "claude-opus-5-5", out(50_000))).collect();
    let w = c.run().five_hour;
    assert_eq!(w.source, Source::Estimate);
    assert_eq!(w.ceiling.unwrap().from, CeilingFrom::Learned { at_ms: hit.at_ms });
    assert_eq!(w.unit, Unit::CostEq);
    assert!((w.level_cost_eq - 15.0).abs() < 1e-9);
    let f = w.forecast.unwrap();
    assert_eq!(f.at_ms, now + 35 * MIN, "$35 left at $1 a minute");
    assert!(f.before_reset);
    assert_eq!(w.warn, Warn::Soon);
    // The user's own ceiling comes first, here in tokens.
    c.settings.ceiling_5h = Some(UserCeiling { cost_eq: None, tokens: Some(1_000_000) });
    let w = c.run().five_hour;
    assert_eq!((w.ceiling.unwrap().from, w.unit), (CeilingFrom::User, Unit::Tokens));
    assert_eq!(w.forecast.unwrap().at_ms, now + 5 * MIN, "250 000 tokens left at 50 000 a minute");
    assert_eq!(w.warn, Warn::Imminent);
}

/// F5: no usage for 10 minutes: idle, no hit time.
#[test]
fn f5_ten_quiet_minutes_are_idle() {
    let mut c = Case::new(T0 + 30 * MIN);
    c.settings.ceiling_5h = Some(UserCeiling { cost_eq: Some(100.0), tokens: None });
    c.events = (0..=20).map(|k| ev(T0 + k * MIN, "s1", Attribution::KaavaTab, "claude-opus-5-5", out(50_000))).collect();
    let w = c.run().five_hour;
    assert!(w.idle);
    assert_eq!((w.forecast, w.no_forecast), (None, Some(NoForecast::Idle)));
    c.now -= 1;
    let w = c.run().five_hour;
    assert!(!w.idle && w.forecast.is_some(), "a millisecond under 10 minutes: not idle");
}

/// F6: Exact samples stop: the level stays, "as of" its time; the forecast goes after 10 minutes.
#[test]
fn f6_stale_samples_keep_the_level_as_of_its_time() {
    let r = T0 + 4 * H;
    let mut c = Case::new(T0);
    c.exact = vec![pt(T0 - 10 * MIN, 30.0, r), pt(T0 - 5 * MIN, 32.0, r), pt(T0, 34.5, r)];
    assert!(c.run().five_hour.forecast.is_some());
    c.now = T0 + 10 * MIN;
    let w = c.run().five_hour;
    assert_eq!((w.level_pct, w.as_of_ms), (Some(34.5), Some(T0)), "the last sample's level, unchanged");
    assert_eq!((w.forecast, w.no_forecast), (None, Some(NoForecast::Stale)));
    assert_eq!(w.source, Source::ClaudeCode);
}

/// F7: a window boundary: the next window starts at the next usage (estimate), or at `resets_at`
/// − 5 h (Exact).
#[test]
fn f7_a_new_window_starts_at_the_next_usage_or_at_the_reset() {
    let e = |at| ev(at, "s1", Attribution::KaavaTab, "claude-opus-5-5", out(1000));
    let events = vec![e(T0), e(T0 + 2 * H), e(T0 + 5 * H), e(T0 + 6 * H)];
    assert_eq!(model::window_start(&events, T0 + 4 * H), Some(T0));
    assert_eq!(model::window_start(&events, T0 + 5 * H - 1), Some(T0), "a millisecond before its end");
    assert_eq!(model::window_start(&events, T0 + 5 * H), Some(T0 + 5 * H), "usage exactly at the end starts the next");
    assert_eq!(model::window_start(&events, T0 + 10 * H), None, "past the last window's end, no window until the next usage");
    let mut c = Case::new(T0 + 7 * H);
    c.events = events;
    let w = c.run().five_hour;
    assert_eq!((w.start_est_ms, w.level_tokens), (Some(T0 + 5 * H), 2000));
    c.now = T0 + 11 * H;
    assert_eq!(c.run().five_hour.no_forecast, Some(NoForecast::NoWindow));
    // Exact: the reset says where the window began.
    let mut c = Case::new(T0);
    c.exact = vec![pt(T0, 10.0, T0 + 3 * H)];
    assert_eq!(c.run().five_hour.start_est_ms, Some(T0 - 2 * H));
}

/// F8: background activity is 60 % of the pace: it tops the suggestions.
#[test]
fn f8_background_use_tops_the_suggestions() {
    let now = T0 + 15 * MIN;
    let mut c = Case::new(now);
    for k in 1..=10 {
        let at = T0 + k * MIN;
        c.events.push(ev(at, "s1", Attribution::KaavaTab, "claude-opus-5-5", out(2_500)));
        c.events.push(ev(at, "s2", Attribution::KaavaTab, "claude-opus-5-5", out(1_500)));
        c.events.push(ev(at, "plugin", Attribution::Background, "claude-opus-5-5", out(5_000)));
        c.events.push(ev(at, "other", Attribution::OtherTerminal, "claude-opus-5-5", out(1_000)));
    }
    let m = c.run();
    assert!((m.other.share_15m - 0.6).abs() < 1e-9, "{}", m.other.share_15m);
    assert_eq!(m.other.kinds, [Attribution::OtherTerminal, Attribution::Background]);
    let order: Vec<Who> = m.suggestions.iter().map(|(w, _)| w.clone()).collect();
    assert_eq!(order, [Who::Other, Who::Session("s1".into()), Who::Session("s2".into())]);
    let total: f64 = m.suggestions.iter().map(|(_, s)| s).sum();
    assert!((total - 1.0).abs() < 1e-9);
}

/// F9: a limit-hit record (the fixture's: weekly, with its reset): `hit`, with the reset.
#[test]
fn f9_a_limit_hit_is_hit_with_its_reset() {
    let (events, hits) = fixture_events("limit-hit.jsonl", Some(Attribution::KaavaTab));
    assert_eq!(hits.len(), 1, "the rate_limit record only, not the server or auth errors");
    let h = &hits[0];
    assert_eq!((h.window, h.resets_at_s), (HitWindow::SevenDay, Some(1_796_029_200)));
    let mut c = Case::new(h.at_ms + MIN);
    c.events = events;
    c.hits = hits.clone();
    let m = c.run();
    let w = &m.five_hour;
    assert_eq!(w.warn, Warn::Hit);
    assert_eq!((w.hit_at_ms, w.hit_window, w.hit_resets_at_ms), (Some(h.at_ms), Some(HitWindow::SevenDay), Some(1_796_029_200_000)));
    assert_eq!(m.sessions[0].limit_hit_at_ms, Some(h.at_ms), "the session's card says so");
    // After its reset it no longer holds.
    c.now = 1_796_029_200_000;
    c.events.clear();
    assert_eq!(c.run().five_hour.warn, Warn::None);
    // A 5-hour hit with no reset known holds for its window.
    let mut c = Case::new(T0 + H);
    c.events = vec![ev(T0, "s1", Attribution::KaavaTab, "claude-opus-5-5", out(10))];
    c.hits = vec![LimitHit { at_ms: T0 + 30 * MIN, session: "s1".into(), window: HitWindow::Unknown, resets_at_s: None }];
    let w = c.run().five_hour;
    assert_eq!((w.warn, w.hit_resets_at_ms), (Warn::Hit, None));
    c.now = T0 + 5 * H;
    assert_eq!(c.run().five_hour.warn, Warn::None, "its window over");
}

/// F10: an unknown model: raw tokens for it, said so; shares in tokens; no dollar forecast.
#[test]
fn f10_an_unknown_model_counts_in_tokens_and_says_so() {
    let now = T0 + 15 * MIN;
    let mut c = Case::new(now);
    for k in 1..=10 {
        c.events.push(ev(T0 + k * MIN, "s1", Attribution::KaavaTab, "claude-opus-5-5", out(3_000)));
        c.events.push(ev(T0 + k * MIN, "s2", Attribution::KaavaTab, "claude-next-9", out(1_000)));
    }
    c.settings.ceiling_5h = Some(UserCeiling { cost_eq: Some(50.0), tokens: None });
    let m = c.run();
    assert_eq!(m.five_hour.unpriced_models, ["claude-next-9"]);
    assert_eq!(m.share_unit, Unit::Tokens);
    let s2 = m.sessions.iter().find(|s| s.session_id == "s2").unwrap();
    assert!((s2.share_15m - 0.25).abs() < 1e-9, "{}", s2.share_15m);
    assert_eq!(s2.cost_eq_window, 0.0);
    assert!((m.five_hour.level_cost_eq - 30_000.0 * 20.0 / 1e6).abs() < 1e-9, "priced models only");
    assert_eq!((m.five_hour.forecast, m.five_hour.no_forecast), (None, Some(NoForecast::Unpriced)));
    // With a token ceiling it forecasts in tokens.
    c.settings.ceiling_5h = Some(UserCeiling { cost_eq: Some(50.0), tokens: Some(100_000) });
    let w = c.run().five_hour;
    assert_eq!(w.unit, Unit::Tokens);
    assert!(w.forecast.is_some());
}

/// Each tab's own numbers, and Claude Code's per session when the status line reports them.
#[test]
fn a_tabs_card_line_has_its_window_and_claude_codes_context() {
    let mut c = Case::new(T0 + 15 * MIN);
    c.events = vec![ev(T0 + MIN, "s1", Attribution::KaavaTab, "claude-opus-5-5", Tokens { input: 100, output: 2_000, cache_read: 30_000, ..Default::default() })];
    c.sessions.insert("s1".into(), SessionExact { at_ms: T0, model_id: None, context_pct: Some(78.0), context_size: Some(1_000_000), cost_usd: Some(3.5) });
    let m = c.run();
    let s = &m.sessions[0];
    assert_eq!((s.tokens_window, s.context_pct, s.cost_usd_cc), (32_100, Some(78.0), Some(3.5)));
    assert!((s.pace_15m - 32_100.0 / 15.0).abs() < 1e-9);
    assert!((s.share_15m - 1.0).abs() < 1e-9);
    assert_eq!(m.other, model::OtherUsage::default());
}

/// The weekly window, from Claude Code only.
#[test]
fn the_weekly_window_is_claude_codes_level_and_reset() {
    let mut c = Case::new(T0);
    c.week = vec![pt(T0 - MIN, 41.2, T0 + 72 * H)];
    let w = c.run().seven_day.unwrap();
    assert_eq!((w.source, w.level_pct, w.resets_at_ms, w.forecast), (Source::ClaudeCode, Some(41.2), Some(T0 + 72 * H), None));
    c.now = T0 + 72 * H;
    assert_eq!(c.run().seven_day, None, "dropped at its reset");
}
