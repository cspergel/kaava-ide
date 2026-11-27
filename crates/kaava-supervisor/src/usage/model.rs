//! The model and the forecast (the quota forecaster plan, §2.5 and QF1 to QF7): **pure**. Usage,
//! status-line samples, limit hits and settings in; per window a level, a pace, a forecast and a
//! warning out, with every number saying where it came from ([`Source`]).
//!
//! - **Exact** (from Claude Code): the 5-hour window's level is the last status-line sample's
//!   `used_percentage` and its reset `resets_at`, unchanged. Its pace is the least-squares slope of
//!   the samples in the last 15 minutes (at least 3, spanning at least 5 minutes), and of the last
//!   5 minutes for the range (at least 2, spanning at least 2 minutes).
//! - **Estimate** (Kaava's arithmetic): the window starts at the first usage after the previous
//!   window's end (QF3, not rounded) and lasts 5 hours; its level is the usage since, in
//!   API-price-equivalent dollars ([`super::prices`]) or tokens. It forecasts only against a
//!   ceiling it can stand behind: the user's, or one learned from a limit hit here ([`learn`]).
//!   No ceiling, no forecast, and the reason says so ([`NoForecast`]).
//! - **The forecast** names a clock time, with a range from the 5- and 15-minute paces, and whether
//!   it comes before the reset. It is computed from the inputs only, never from a timer: with no
//!   new usage for 10 minutes the pace is idle and there is no hit time.
//! - **Warnings** (QF6): `hit` (a limit-hit record, or 100 % used), `imminent` (a hit projected
//!   before the reset within 20 minutes; or, in Exact mode, 90 % used unless the pace shows the
//!   reset coming first), `soon` (a hit before the reset within 60 minutes). The thresholds are
//!   settings.
//! - **Shares** (QF7): each Kaava tab's part of the last 15 minutes' usage, and "Other Claude Code
//!   activity on this PC" (other terminals, background SDK sessions) as one more, in dollars when
//!   every model is priced, else in tokens.
//!
//! The inputs are plain types ([`UsageEvent`], [`ExactPoint`], [`LimitHit`]) that the usage
//! reader (Task 2) and the status-line reader feed; a message is one event (deduplicated, its
//! largest output: Task 1's shapes).

use std::collections::{BTreeMap, HashMap};

pub use super::prices::Tokens;
use super::{prices, statusline::SessionExact};
pub use super::statusline::ExactPoint;

pub const MIN: u64 = 60_000;
/// The 5-hour window.
pub const WINDOW_MS: u64 = 5 * 60 * MIN;
/// No usage (or no sample) for this long: the pace is idle (F5), the Exact forecast hidden (F6).
pub const IDLE_MS: u64 = 10 * MIN;

/// Who used it (QF2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Attribution {
    /// A Kaava tab's session, or one of its subagents.
    KaavaTab,
    /// A Claude session in another terminal.
    OtherTerminal,
    /// An SDK session (a plugin's): `entrypoint` `sdk-*`, or none (2.0.77).
    Background,
}

/// One API message's usage: one event per message, however many records it was written as.
#[derive(Debug, Clone, PartialEq)]
pub struct UsageEvent {
    pub at_ms: u64,
    /// The Kaava tab's session id for [`Attribution::KaavaTab`]; the conversation id otherwise.
    pub session: String,
    pub attribution: Attribution,
    pub model: String,
    pub tokens: Tokens,
    /// Its cost at API prices ([`prices::cost`]), worked out once ([`Self::new`]): a model run
    /// looks at every event of the day several times.
    pub cost_eq: Option<f64>,
}

impl UsageEvent {
    pub fn new(at_ms: u64, session: String, attribution: Attribution, model: String, tokens: Tokens) -> Self {
        let cost_eq = if tokens.total() == 0 { Some(0.0) } else { prices::cost(&model, &tokens) };
        Self { at_ms, session, attribution, model, tokens, cost_eq }
    }
}

/// Which window a limit hit names (`apiErrorParams.rate_limit_info.rateLimitType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HitWindow {
    FiveHour,
    SevenDay,
    /// A name not known yet (Task 1 saw only weekly hits).
    Unknown,
}

impl HitWindow {
    /// From `rateLimitType`: a name that says the window plainly, else [`HitWindow::Unknown`].
    pub fn from_type(t: &str) -> Self {
        if t.starts_with("five_hour") {
            Self::FiveHour
        } else if t.starts_with("seven_day") {
            Self::SevenDay
        } else {
            Self::Unknown
        }
    }
}

/// A limit hit (an `isApiErrorMessage` record with `error: "rate_limit"`).
#[derive(Debug, Clone, PartialEq)]
pub struct LimitHit {
    pub at_ms: u64,
    pub session: String,
    pub window: HitWindow,
    pub resets_at_s: Option<u64>,
}

/// The user's own 5-hour ceiling, in dollars at API prices or in tokens.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct UserCeiling {
    pub cost_eq: Option<f64>,
    pub tokens: Option<u64>,
}

/// A ceiling learned from a limit hit here (QF5).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LearnedCeiling {
    pub cost_eq: Option<f64>,
    pub tokens: u64,
    pub at_ms: u64,
}

/// The settings (`SetUsageSetting`'s allow-list).
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub ceiling_5h: Option<UserCeiling>,
    pub warn_minutes_soon: u64,
    pub warn_minutes_imminent: u64,
    pub warn_pct: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Self { ceiling_5h: None, warn_minutes_soon: 60, warn_minutes_imminent: 20, warn_pct: 90.0 }
    }
}

/// What the model is run on.
#[derive(Debug, Clone, Copy)]
pub struct Inputs<'a> {
    pub now_ms: u64,
    /// Every usage event on this PC, oldest first, back to at least the last 5 idle hours.
    pub events: &'a [UsageEvent],
    /// The status-line series of the 5-hour and the weekly windows (`statusline::Exact::points`).
    pub exact_5h: &'a [ExactPoint],
    pub exact_7d: &'a [ExactPoint],
    pub hits: &'a [LimitHit],
    pub learned: Option<LearnedCeiling>,
    /// Each session's latest status-line numbers.
    pub sessions_exact: &'a HashMap<String, SessionExact>,
    pub settings: &'a Settings,
}

/// Where a number came from: Anthropic's own figure, or Kaava's arithmetic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    ClaudeCode,
    Estimate,
}

/// What a pace and a level are counted in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    /// Percentage points of the window (Exact).
    Pct,
    /// Dollars at API prices (est.).
    CostEq,
    Tokens,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CeilingFrom {
    User,
    Learned { at_ms: u64 },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ceiling {
    pub cost_eq: Option<f64>,
    pub tokens: Option<u64>,
    pub from: CeilingFrom,
}

/// The projected hit: about `at_ms`, between `from_ms` and `to_ms`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Forecast {
    pub at_ms: u64,
    pub from_ms: u64,
    pub to_ms: u64,
    pub before_reset: bool,
}

/// Why there is no forecast: the meter says so.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoForecast {
    /// Estimate mode without a ceiling: "turn on exact limits, or enter yours".
    NoCeiling,
    /// No usage for [`IDLE_MS`].
    Idle,
    /// Exact samples stopped coming ([`IDLE_MS`]): the level is "as of" its time.
    Stale,
    /// Too few samples yet for a pace.
    TooFewSamples,
    /// The level isn't rising.
    NotRising,
    /// A dollar ceiling, and a model the price table lacks in the window.
    Unpriced,
    /// No window now: none has started since the last one ended.
    NoWindow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Warn {
    None,
    Soon,
    Imminent,
    Hit,
}

/// One window's state.
#[derive(Debug, Clone, PartialEq)]
pub struct Window {
    pub source: Source,
    /// Exact: Claude Code's `used_percentage`, unchanged.
    pub level_pct: Option<f64>,
    /// The time of the sample `level_pct` is from.
    pub as_of_ms: Option<u64>,
    /// Est.: usage in the window, in dollars at API prices (priced models only) and in tokens.
    pub level_cost_eq: f64,
    pub level_tokens: u64,
    pub resets_at_ms: Option<u64>,
    /// When the window began, estimated (Exact: `resets_at` − 5 h).
    pub start_est_ms: Option<u64>,
    pub ceiling: Option<Ceiling>,
    /// The paces the forecast used, in `unit`s per minute.
    pub unit: Unit,
    pub pace_5m: Option<f64>,
    pub pace_15m: Option<f64>,
    /// Est.: tokens per minute over the last 15 minutes, for the meter ("22 k tok/min").
    pub tokens_per_min_15m: f64,
    pub idle: bool,
    pub forecast: Option<Forecast>,
    pub no_forecast: Option<NoForecast>,
    pub warn: Warn,
    /// A limit hit that still holds (QF6's `hit`): when, which window it named, and its reset.
    pub hit_at_ms: Option<u64>,
    pub hit_window: Option<HitWindow>,
    pub hit_resets_at_ms: Option<u64>,
    /// Models in the window the price table lacks: counted in tokens only, said so.
    pub unpriced_models: Vec<String>,
}

/// A Kaava tab's usage (est., except `context_pct` and `cost_usd_cc`, which are Claude Code's).
#[derive(Debug, Clone, PartialEq)]
pub struct SessionUsage {
    pub session_id: String,
    pub tokens_window: u64,
    pub cost_eq_window: f64,
    /// Tokens per minute over the last 15 minutes.
    pub pace_15m: f64,
    pub share_15m: f64,
    pub context_pct: Option<f64>,
    /// `cost.total_cost_usd`: Claude Code's estimate at API prices.
    pub cost_usd_cc: Option<f64>,
    pub limit_hit_at_ms: Option<u64>,
}

/// Everything on this PC that isn't a Kaava tab.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct OtherUsage {
    pub tokens_window: u64,
    pub cost_eq_window: f64,
    pub share_15m: f64,
    pub kinds: Vec<Attribution>,
}

/// Who a suggestion is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Who {
    Session(String),
    Other,
}

/// The model's output.
#[derive(Debug, Clone, PartialEq)]
pub struct Model {
    pub five_hour: Window,
    /// Exact only: the weekly level and reset (no forecast: deferred, the plan's §9).
    pub seven_day: Option<Window>,
    pub sessions: Vec<SessionUsage>,
    pub other: OtherUsage,
    /// The share unit: dollars when every model of the last 15 minutes is priced, else tokens.
    pub share_unit: Unit,
    /// By share of the last 15 minutes, largest first; only those with a share.
    pub suggestions: Vec<(Who, f64)>,
}

/// An event's cost at API prices; `None` for a model the table lacks. Nothing costs nothing, so a
/// `<synthetic>` message (Claude Code's own, zero usage) never makes a window "unpriced".
fn cost_of(e: &UsageEvent) -> Option<f64> {
    e.cost_eq
}

/// An event counted in `unit`: dollars (an unpriced model's as nothing) or tokens.
fn in_unit(unit: Unit, e: &UsageEvent) -> f64 {
    match unit {
        Unit::Tokens => e.tokens.total() as f64,
        _ => cost_of(e).unwrap_or(0.0),
    }
}

/// The estimated 5-hour window that holds `at_ms` (QF3): it starts at the first event after the
/// previous window's end. `None` if no window holds it.
pub fn window_start(events: &[UsageEvent], at_ms: u64) -> Option<u64> {
    let mut start: Option<u64> = None;
    for e in events.iter().take_while(|e| e.at_ms <= at_ms) {
        if start.is_none_or(|s| e.at_ms >= s + WINDOW_MS) {
            start = Some(e.at_ms);
        }
    }
    start.filter(|s| at_ms < s + WINDOW_MS)
}

/// The ceiling a limit hit teaches (QF5): the level of its window at the hit, if the hit names
/// the 5-hour window and no other device's use is known in that window. Dollars only when every
/// model in the window is priced.
pub fn learn(events: &[UsageEvent], hit: &LimitHit, other_device_use: bool) -> Option<LearnedCeiling> {
    if hit.window != HitWindow::FiveHour || other_device_use {
        return None;
    }
    let start = window_start(events, hit.at_ms)?;
    let inside: Vec<&UsageEvent> = events.iter().filter(|e| e.at_ms >= start && e.at_ms <= hit.at_ms).collect();
    let tokens = inside.iter().map(|e| e.tokens.total()).sum();
    let costs: Option<Vec<f64>> = inside.iter().map(|e| cost_of(e)).collect();
    Some(LearnedCeiling { cost_eq: costs.map(|c| c.iter().sum()), tokens, at_ms: hit.at_ms })
}

/// The least-squares slope of `points` (percentage points a minute), if they are at least `n`
/// spanning at least `span_ms`.
fn slope(points: &[ExactPoint], n: usize, span_ms: u64) -> Option<f64> {
    if points.len() < n || points.last()?.at_ms - points.first()?.at_ms < span_ms {
        return None;
    }
    let t0 = points[0].at_ms;
    let xs: Vec<f64> = points.iter().map(|p| (p.at_ms - t0) as f64 / MIN as f64).collect();
    let k = points.len() as f64;
    let (mx, my) = (xs.iter().sum::<f64>() / k, points.iter().map(|p| p.used_pct).sum::<f64>() / k);
    let sxx: f64 = xs.iter().map(|x| (x - mx).powi(2)).sum();
    let sxy: f64 = xs.iter().zip(points).map(|(x, p)| (x - mx) * (p.used_pct - my)).sum();
    (sxx > 0.0).then(|| sxy / sxx)
}

/// When `remaining` units run out from `from_ms` at `pace` units a minute.
fn eta(from_ms: u64, remaining: f64, pace: f64) -> u64 {
    let minutes = (remaining.max(0.0) / pace).min(1e9);
    from_ms.saturating_add((minutes * MIN as f64) as u64)
}

fn forecast(from_ms: u64, remaining: f64, pace_15m: f64, pace_5m: Option<f64>, resets_at_ms: u64) -> Forecast {
    let at = eta(from_ms, remaining, pace_15m);
    let other = pace_5m.filter(|p| *p > 0.0).map_or(at, |p| eta(from_ms, remaining, p));
    Forecast { at_ms: at, from_ms: at.min(other), to_ms: at.max(other), before_reset: at < resets_at_ms }
}

/// QF6's warning from a forecast and the level.
fn warn_of(now_ms: u64, f: Option<&Forecast>, exact_pct: Option<f64>, s: &Settings) -> Warn {
    let within = |mins: u64| f.is_some_and(|f| f.before_reset && f.at_ms <= now_ms + mins * MIN);
    if within(s.warn_minutes_imminent) {
        return Warn::Imminent;
    }
    // At warn_pct used, unless the pace shows the reset coming first (F2).
    if exact_pct.is_some_and(|p| p >= s.warn_pct) && f.is_none_or(|f| f.before_reset) {
        return Warn::Imminent;
    }
    if within(s.warn_minutes_soon) { Warn::Soon } else { Warn::None }
}

/// The weekly window from its samples (Exact only).
fn exact_week(now_ms: u64, points: &[ExactPoint], hits: &[LimitHit]) -> Option<Window> {
    let last = points.last().filter(|p| !p.reset_by(now_ms))?;
    let resets = last.resets_at_s * 1000;
    let hit_at = hits.iter().filter(|h| h.window == HitWindow::SevenDay && h.resets_at_s.is_none_or(|r| r * 1000 > now_ms)).map(|h| h.at_ms).max();
    Some(Window {
        source: Source::ClaudeCode,
        level_pct: Some(last.used_pct),
        as_of_ms: Some(last.at_ms),
        level_cost_eq: 0.0,
        level_tokens: 0,
        resets_at_ms: Some(resets),
        start_est_ms: None,
        ceiling: None,
        unit: Unit::Pct,
        pace_5m: None,
        pace_15m: None,
        tokens_per_min_15m: 0.0,
        idle: false,
        forecast: None,
        no_forecast: None,
        warn: if hit_at.is_some() || last.used_pct >= 100.0 { Warn::Hit } else { Warn::None },
        hit_at_ms: hit_at,
        hit_window: hit_at.map(|_| HitWindow::SevenDay),
        hit_resets_at_ms: hit_at.map(|_| resets),
        unpriced_models: Vec::new(),
    })
}

/// Runs the model (see the module docs).
pub fn run(i: &Inputs) -> Model {
    let now = i.now_ms;
    let s = i.settings;
    let past = |ms: u64| i.events.iter().filter(move |e| e.at_ms <= now && e.at_ms + ms > now);
    // Exact when a sample of the current window exists.
    let exact = i.exact_5h.last().filter(|p| !p.reset_by(now)).copied();
    let start = match exact {
        Some(p) => Some((p.resets_at_s * 1000).saturating_sub(WINDOW_MS)),
        None => window_start(i.events, now),
    };
    let in_window: Vec<&UsageEvent> = start.map(|st| i.events.iter().filter(|e| e.at_ms >= st && e.at_ms <= now).collect()).unwrap_or_default();
    let level_tokens: u64 = in_window.iter().map(|e| e.tokens.total()).sum();
    let level_cost_eq: f64 = in_window.iter().filter_map(|e| cost_of(e)).sum();
    let mut unpriced_models: Vec<String> = in_window.iter().filter(|e| cost_of(e).is_none()).map(|e| e.model.clone()).collect();
    unpriced_models.sort();
    unpriced_models.dedup();
    let tokens_per_min_15m = past(15 * MIN).map(|e| e.tokens.total()).sum::<u64>() as f64 / 15.0;
    let idle = past(IDLE_MS).next().is_none();
    let resets_at_ms = exact.map(|p| p.resets_at_s * 1000).or(start.map(|st| st + WINDOW_MS));

    // A limit hit that still holds: any window's, for no message gets through either way (F9). A
    // weekly one holds until its reset; any other (or one with no reset) within this window.
    let hit = i
        .hits
        .iter()
        .filter(|h| {
            h.at_ms <= now
                && match (h.window, h.resets_at_s) {
                    (HitWindow::SevenDay, Some(r)) => r * 1000 > now,
                    (_, r) => start.is_some_and(|st| h.at_ms >= st) && r.is_none_or(|r| r * 1000 > now),
                }
        })
        .max_by_key(|h| h.at_ms);

    let mut w = Window {
        source: if exact.is_some() { Source::ClaudeCode } else { Source::Estimate },
        level_pct: exact.map(|p| p.used_pct),
        as_of_ms: exact.map(|p| p.at_ms),
        level_cost_eq,
        level_tokens,
        resets_at_ms,
        start_est_ms: start,
        ceiling: None,
        unit: Unit::Pct,
        pace_5m: None,
        pace_15m: None,
        tokens_per_min_15m,
        idle,
        forecast: None,
        no_forecast: None,
        warn: Warn::None,
        hit_at_ms: hit.map(|h| h.at_ms),
        hit_window: hit.map(|h| h.window),
        hit_resets_at_ms: hit.and_then(|h| h.resets_at_s).map(|r| r * 1000),
        unpriced_models,
    };

    if let Some(last) = exact {
        let recent = |ms: u64| i.exact_5h.iter().filter(|p| !p.reset_by(now) && p.at_ms + ms > now && p.at_ms <= now).copied().collect::<Vec<_>>();
        w.pace_15m = slope(&recent(15 * MIN), 3, 5 * MIN);
        w.pace_5m = slope(&recent(5 * MIN), 2, 2 * MIN);
        let stale = last.at_ms + IDLE_MS <= now;
        w.idle = stale;
        match w.pace_15m {
            _ if stale => w.no_forecast = Some(NoForecast::Stale),
            None => w.no_forecast = Some(NoForecast::TooFewSamples),
            Some(p) if p <= 0.0 => w.no_forecast = Some(NoForecast::NotRising),
            Some(p) => w.forecast = Some(forecast(last.at_ms, 100.0 - last.used_pct, p, w.pace_5m, last.resets_at_s * 1000)),
        }
        w.warn = warn_of(now, w.forecast.as_ref(), Some(last.used_pct), s);
        if last.used_pct >= 100.0 {
            w.warn = Warn::Hit;
        }
    } else {
        let user = s.ceiling_5h.filter(|c| c.cost_eq.is_some() || c.tokens.is_some()).map(|c| Ceiling { cost_eq: c.cost_eq, tokens: c.tokens, from: CeilingFrom::User });
        let learned = i.learned.map(|l| Ceiling { cost_eq: l.cost_eq, tokens: Some(l.tokens), from: CeilingFrom::Learned { at_ms: l.at_ms } });
        w.ceiling = user.or(learned);
        let window_end = start.map(|st| st + WINDOW_MS);
        match (w.ceiling, window_end) {
            (_, None) => w.no_forecast = Some(NoForecast::NoWindow),
            (None, _) => w.no_forecast = Some(NoForecast::NoCeiling),
            _ if idle => w.no_forecast = Some(NoForecast::Idle),
            (Some(c), Some(end)) => {
                // Dollars when the ceiling has them and every model is priced; else tokens.
                let by_cost = c.cost_eq.filter(|_| w.unpriced_models.is_empty());
                let (unit, level, ceiling) = match (by_cost, c.tokens) {
                    (Some(cap), _) => (Unit::CostEq, level_cost_eq, cap),
                    (None, Some(cap)) => (Unit::Tokens, level_tokens as f64, cap as f64),
                    (None, None) => (Unit::CostEq, 0.0, 0.0),
                };
                w.unit = unit;
                if by_cost.is_none() && c.tokens.is_none() {
                    w.no_forecast = Some(NoForecast::Unpriced);
                } else {
                    let pace = |ms: u64| past(ms).map(|e| in_unit(unit, e)).sum::<f64>() / (ms / MIN) as f64;
                    let (p15, p5) = (pace(15 * MIN), pace(5 * MIN));
                    w.pace_15m = Some(p15);
                    w.pace_5m = Some(p5);
                    if level >= ceiling {
                        w.forecast = Some(Forecast { at_ms: now, from_ms: now, to_ms: now, before_reset: true });
                    } else if p15 > 0.0 {
                        w.forecast = Some(forecast(now, ceiling - level, p15, Some(p5), end));
                    } else {
                        w.no_forecast = Some(NoForecast::NotRising);
                    }
                }
            }
        }
        w.warn = warn_of(now, w.forecast.as_ref(), None, s);
    }
    if w.hit_at_ms.is_some() {
        w.warn = Warn::Hit;
    }

    // Shares of the last 15 minutes, and each tab's window.
    let recent: Vec<&UsageEvent> = past(15 * MIN).collect();
    let share_unit = if recent.iter().all(|e| cost_of(e).is_some()) { Unit::CostEq } else { Unit::Tokens };
    let amount = |e: &UsageEvent| in_unit(share_unit, e);
    let total: f64 = recent.iter().map(|e| amount(e)).sum();
    let share = |x: f64| if total > 0.0 { x / total } else { 0.0 };
    let mut tabs: BTreeMap<&str, (u64, f64, u64, f64)> = BTreeMap::new();
    let mut other = OtherUsage::default();
    for e in &in_window {
        if e.attribution == Attribution::KaavaTab {
            let t = tabs.entry(&e.session).or_default();
            t.0 += e.tokens.total();
            t.1 += cost_of(e).unwrap_or(0.0);
        } else {
            other.tokens_window += e.tokens.total();
            other.cost_eq_window += cost_of(e).unwrap_or(0.0);
        }
    }
    let mut other_amount = 0.0;
    for e in &recent {
        if e.attribution == Attribution::KaavaTab {
            let t = tabs.entry(&e.session).or_default();
            t.2 += e.tokens.total();
            t.3 += amount(e);
        } else {
            other_amount += amount(e);
            if !other.kinds.contains(&e.attribution) {
                other.kinds.push(e.attribution);
            }
        }
    }
    other.kinds.sort();
    other.share_15m = share(other_amount);
    let sessions: Vec<SessionUsage> = tabs
        .into_iter()
        .map(|(id, (tokens, cost, recent_tokens, recent_amount))| {
            let x = i.sessions_exact.get(id);
            SessionUsage {
                session_id: id.to_owned(),
                tokens_window: tokens,
                cost_eq_window: cost,
                pace_15m: recent_tokens as f64 / 15.0,
                share_15m: share(recent_amount),
                context_pct: x.and_then(|x| x.context_pct),
                cost_usd_cc: x.and_then(|x| x.cost_usd),
                limit_hit_at_ms: start.and_then(|st| i.hits.iter().filter(|h| h.session == id && h.at_ms >= st && h.at_ms <= now).map(|h| h.at_ms).max()),
            }
        })
        .collect();
    let mut suggestions: Vec<(Who, f64)> = sessions.iter().map(|s| (Who::Session(s.session_id.clone()), s.share_15m)).chain([(Who::Other, other.share_15m)]).filter(|(_, x)| *x > 0.0).collect();
    suggestions.sort_by(|a, b| b.1.total_cmp(&a.1));
    Model { five_hour: w, seven_day: exact_week(now, i.exact_7d, i.hits), sessions, other, share_unit, suggestions }
}
