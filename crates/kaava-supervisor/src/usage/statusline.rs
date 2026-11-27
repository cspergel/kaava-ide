//! Exact limits (the quota forecaster plan, §2.3 and Task 3): the samples Kaava's status-line
//! command (`crates/kaava-statusline`) writes, one file per Claude session, read back here.
//!
//! - **Kaava's own files.** The folder is `<state dir>/usage/statusline/`; the command writes each
//!   file whole (a temporary and a rename). A file is read with an open, one read, a close, and
//!   only when its size or write time changed ([`Exact::scan`]). [`sweep`] deletes files not
//!   written for 24 hours.
//! - **The series:** every rate-limit window's samples, from every session, as one account-wide
//!   series (each session reports the same account's numbers). A window is dropped once its
//!   `resets_at` passes, as Claude Code drops it (the statusline doc). A sample without a window
//!   leaves that window's last point standing until its reset: the field comes and goes (only
//!   "after the first API response in the session").
//! - **The watch:** a change notification on the folder ([`watch`]), which wakes only when a file
//!   in it is written.

use std::{
    collections::HashMap,
    io::{self, Read},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use kaava_statusline::Sample;

use crate::dir_watch::DirWatch;

/// The longest sample file read (the command writes well under 2 KB).
pub const SAMPLE_MAX: u64 = 64 << 10;
/// How long a sample file is kept after its last write.
pub const KEEP: Duration = Duration::from_secs(24 * 3600);
/// How far back the series keeps points (the 15-minute pace of QF5), besides each window's latest.
pub const SPAN_MS: u64 = 15 * 60_000;
/// Two samples of one window name the same window if their resets differ by at most this much (the
/// reset is a property of the window; a little jitter between responses is not a new window).
pub const SAME_WINDOW_S: u64 = 300;

/// The samples' folder in Kaava's state directory.
pub fn dir(state_dir: &Path) -> PathBuf {
    kaava_statusline::SUBDIR.iter().fold(state_dir.to_path_buf(), |p, s| p.join(s))
}

/// Which rate-limit window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    FiveHour,
    SevenDay,
    Spend,
}

/// One sample of one window: the level Anthropic computed (`used_percentage`, 0 to 100 or, for a
/// spend limit, above), when the sample was written, and when the window resets (epoch seconds).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExactPoint {
    pub at_ms: u64,
    pub used_pct: f64,
    pub resets_at_s: u64,
}

impl ExactPoint {
    /// Whether the window has reset by `now_ms`.
    pub fn reset_by(&self, now_ms: u64) -> bool {
        self.resets_at_s.saturating_mul(1000) <= now_ms
    }
}

/// A session's own numbers from its latest sample.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SessionExact {
    pub at_ms: u64,
    pub model_id: Option<String>,
    pub context_pct: Option<f64>,
    pub context_size: Option<u64>,
    /// `cost.total_cost_usd`: Claude Code's estimate at API prices.
    pub cost_usd: Option<f64>,
}

/// Reads a sample file (open, one read, close), if it is one and its name is its session's.
pub fn read_sample(path: &Path) -> Option<Sample> {
    let f = crate::agents::claude::tail::open_shared(path).ok()?;
    let mut bytes = Vec::new();
    f.take(SAMPLE_MAX + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > SAMPLE_MAX {
        return None;
    }
    let s = kaava_statusline::parse_sample(&bytes)?;
    let stem = path.file_stem()?.to_str()?;
    (path.extension().is_some_and(|e| e == "json") && stem == s.session_id).then_some(s)
}

/// The samples read so far, as series (see the module docs).
#[derive(Debug, Default)]
pub struct Exact {
    seen: HashMap<PathBuf, (u64, SystemTime)>,
    series: HashMap<Kind, Vec<ExactPoint>>,
    sessions: HashMap<String, SessionExact>,
    /// Sample files read: tests' counter.
    pub reads: u64,
}

impl Exact {
    pub fn new() -> Self {
        Self::default()
    }

    /// Takes one sample in. Whether anything changed.
    pub fn ingest(&mut self, s: &Sample) -> bool {
        let mut changed = false;
        if let Some(r) = &s.rate_limits {
            let windows = [
                (Kind::FiveHour, r.five_hour.map(|w| (w.used_percentage, w.resets_at))),
                (Kind::SevenDay, r.seven_day.map(|w| (w.used_percentage, w.resets_at))),
                (Kind::Spend, r.spend_limit.as_ref().map(|w| (w.used_percentage, w.resets_at))),
            ];
            for (kind, w) in windows {
                let Some((used_pct, resets_at_s)) = w else { continue };
                let p = ExactPoint { at_ms: s.at_ms, used_pct, resets_at_s };
                let v = self.series.entry(kind).or_default();
                if v.contains(&p) {
                    continue;
                }
                let at = v.partition_point(|q| q.at_ms <= p.at_ms);
                v.insert(at, p);
                changed = true;
            }
        }
        let e = self.sessions.entry(s.session_id.clone()).or_default();
        if s.at_ms >= e.at_ms {
            let c = s.context_window.as_ref();
            let next = SessionExact {
                at_ms: s.at_ms,
                model_id: s.model_id.clone(),
                context_pct: c.and_then(|c| c.used_percentage),
                context_size: c.and_then(|c| c.context_window_size),
                cost_usd: s.cost.as_ref().and_then(|c| c.total_cost_usd),
            };
            changed |= *e != next;
            *e = next;
        }
        changed
    }

    /// Reads every sample file in `dir` whose size or write time changed since it was last read.
    /// How many were read.
    pub fn scan(&mut self, dir: &Path) -> usize {
        let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
        let mut n = 0;
        for e in entries.flatten() {
            let p = e.path();
            if p.extension().is_none_or(|x| x != "json") {
                continue;
            }
            let Ok(meta) = e.metadata() else { continue };
            let stamp = (meta.len(), meta.modified().unwrap_or(SystemTime::UNIX_EPOCH));
            if self.seen.get(&p) == Some(&stamp) {
                continue;
            }
            self.seen.insert(p.clone(), stamp);
            self.reads += 1;
            n += 1;
            if let Some(s) = read_sample(&p) {
                self.ingest(&s);
            }
        }
        n
    }

    /// The window's points that count at `now_ms`: those of its latest window (not reset yet), from
    /// the last [`SPAN_MS`], and its latest point however old (the level "as of" its time). Empty
    /// once the window has reset.
    pub fn points(&self, kind: Kind, now_ms: u64) -> Vec<ExactPoint> {
        let Some(v) = self.series.get(&kind) else { return Vec::new() };
        let Some(last) = v.iter().rev().find(|p| !p.reset_by(now_ms)) else { return Vec::new() };
        let from = now_ms.saturating_sub(SPAN_MS);
        let mut out: Vec<ExactPoint> = v.iter().filter(|p| !p.reset_by(now_ms) && p.resets_at_s.abs_diff(last.resets_at_s) <= SAME_WINDOW_S && p.at_ms >= from).copied().collect();
        if out.last() != Some(last) {
            out.retain(|p| p.at_ms < last.at_ms);
            out.push(*last);
        }
        out
    }

    /// Drops what [`Self::points`] can no longer return.
    pub fn prune(&mut self, now_ms: u64) {
        let keep: Vec<(Kind, Vec<ExactPoint>)> = self.series.keys().map(|k| (*k, self.points(*k, now_ms))).collect();
        self.series = keep.into_iter().filter(|(_, v)| !v.is_empty()).collect();
    }

    /// A session's latest numbers.
    pub fn session(&self, id: &str) -> Option<&SessionExact> {
        self.sessions.get(id)
    }

    /// Whether any sample has been read at all.
    pub fn any(&self) -> bool {
        !self.sessions.is_empty()
    }

    /// When the latest sample read was written (Unix ms).
    pub fn last_sample_at(&self) -> Option<u64> {
        self.sessions.values().map(|s| s.at_ms).max()
    }
}

/// Deletes the sample files in `dir` (Kaava's own) not written for [`KEEP`], and temporaries a
/// killed command left for an hour. How many were deleted.
pub fn sweep(dir: &Path, now: SystemTime) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    let mut n = 0;
    for e in entries.flatten() {
        let p = e.path();
        let keep = match p.extension().and_then(|x| x.to_str()) {
            Some("json") => KEEP,
            Some("tmp") => Duration::from_secs(3600),
            _ => continue,
        };
        let age = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| now.duration_since(t).ok());
        if age.is_some_and(|a| a > keep) && e.file_type().is_ok_and(|t| t.is_file()) && std::fs::remove_file(&p).is_ok() {
            n += 1;
        }
    }
    n
}

/// Calls `wake` when a file in `dir` is written (made first if missing: it is Kaava's own folder).
pub fn watch(dir: &Path, wake: impl Fn() + Send + 'static) -> io::Result<DirWatch> {
    std::fs::create_dir_all(dir)?;
    DirWatch::start_named("dir-watch-statusline", dir, Duration::from_secs(3600), Duration::from_secs(10), wake)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaava_statusline::{RateLimits, Window};

    const H: u64 = 3_600_000;
    /// 2026-11-26 12:00 UTC.
    const T0: u64 = 1_795_694_400_000;

    fn sample(session: &str, at_ms: u64, five: Option<(f64, u64)>, seven: Option<(f64, u64)>) -> Sample {
        let w = |x: Option<(f64, u64)>| x.map(|(used_percentage, resets_at)| Window { used_percentage, resets_at });
        Sample {
            v: 1,
            at_ms,
            session_id: session.into(),
            model_id: None,
            rate_limits: (five.is_some() || seven.is_some()).then(|| RateLimits { five_hour: w(five), seven_day: w(seven), spend_limit: None }),
            context_window: None,
            cost: None,
        }
    }

    fn resets(at_ms: u64) -> u64 {
        at_ms / 1000
    }

    #[test]
    fn the_last_sample_is_the_level_exactly_and_every_session_feeds_one_series() {
        let mut x = Exact::new();
        let r = resets(T0 + 2 * H);
        assert!(x.ingest(&sample("a", T0, Some((40.0, r)), None)));
        assert!(x.ingest(&sample("b", T0 + 300_000, Some((46.25, r)), None)));
        assert!(!x.ingest(&sample("b", T0 + 300_000, Some((46.25, r)), None)), "the same sample twice changes nothing");
        let p = x.points(Kind::FiveHour, T0 + 301_000);
        assert_eq!(p.iter().map(|p| p.used_pct).collect::<Vec<_>>(), [40.0, 46.25]);
        assert_eq!(p.last().unwrap().resets_at_s, r, "passed through unchanged");
        assert!(x.points(Kind::SevenDay, T0).is_empty());
    }

    #[test]
    fn a_window_is_dropped_when_its_reset_passes_not_before() {
        let mut x = Exact::new();
        let r = resets(T0 + H);
        x.ingest(&sample("a", T0, Some((90.0, r)), None));
        assert_eq!(x.points(Kind::FiveHour, r * 1000 - 1).len(), 1, "a millisecond before the reset: kept");
        assert!(x.points(Kind::FiveHour, r * 1000).is_empty(), "at the reset: dropped");
        x.prune(r * 1000);
        assert!(x.series.is_empty());
    }

    #[test]
    fn a_sample_without_the_window_keeps_its_last_point_until_the_reset() {
        let mut x = Exact::new();
        let r = resets(T0 + H);
        x.ingest(&sample("a", T0, Some((12.0, r)), None));
        x.ingest(&sample("a", T0 + 60_000, None, Some((3.0, resets(T0 + 100 * H)))));
        assert_eq!(x.points(Kind::FiveHour, T0 + 120_000).last().map(|p| p.used_pct), Some(12.0));
        assert_eq!(x.points(Kind::SevenDay, T0 + 120_000).len(), 1);
    }

    #[test]
    fn the_series_is_the_last_15_minutes_of_the_current_window_and_its_latest_point() {
        let mut x = Exact::new();
        let old = resets(T0);
        let r = resets(T0 + 3 * H);
        x.ingest(&sample("a", T0 - 60_000, Some((99.0, old)), None));
        for (i, pct) in [10.0, 11.0, 12.0, 13.0].into_iter().enumerate() {
            x.ingest(&sample("a", T0 + i as u64 * 5 * 60_000, Some((pct, r)), None));
        }
        // At T0 + 20 min the window is [T0 + 5 min, T0 + 20 min]: T0 itself is past the span.
        let now = T0 + 20 * 60_000;
        let p = x.points(Kind::FiveHour, now);
        assert_eq!(p.iter().map(|p| p.used_pct).collect::<Vec<_>>(), [11.0, 12.0, 13.0]);
        assert!(p.iter().all(|p| p.resets_at_s == r), "the reset window's point is not in it");
        // An hour on with no sample: the latest point alone, as of its time.
        let p = x.points(Kind::FiveHour, T0 + H + 15 * 60_000);
        assert_eq!(p, [ExactPoint { at_ms: T0 + 15 * 60_000, used_pct: 13.0, resets_at_s: r }]);
        // A reset a few seconds off is the same window; one far off is another.
        x.ingest(&sample("b", now + 1, Some((13.5, r + 30)), None));
        assert_eq!(x.points(Kind::FiveHour, now + 2).iter().map(|p| p.used_pct).collect::<Vec<_>>(), [12.0, 13.0, 13.5]);
        x.ingest(&sample("b", now + 2, Some((1.0, r + 5 * 3600)), None));
        assert_eq!(x.points(Kind::FiveHour, now + 3).iter().map(|p| p.used_pct).collect::<Vec<_>>(), [1.0]);
    }

    #[test]
    fn a_scan_reads_a_changed_file_once_and_skips_what_is_not_a_sample() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        let s = sample("3f6c2a91-5e0d-4b7a-9c18-0a2e4d6b8f13", T0, Some((5.0, resets(T0 + H))), None);
        kaava_statusline::write_sample(d, &s).unwrap();
        // A sample under another file name than its session's (not one the command writes).
        let misnamed = sample("3f6c2a91-5e0d-4b7a-9c18-0a2e4d6b8f13", T0 - 1000, Some((77.0, resets(T0 + H))), None);
        std::fs::write(d.join("other.json"), serde_json::to_vec(&misnamed).unwrap()).unwrap();
        std::fs::write(d.join("x.json.tmp"), b"{").unwrap();
        std::fs::write(d.join("junk.json"), b"{\"v\":1}").unwrap();
        let mut x = Exact::new();
        assert_eq!(x.scan(d), 3, "three .json files read");
        assert_eq!(x.scan(d), 0, "nothing changed: nothing read");
        assert_eq!(x.points(Kind::FiveHour, T0).len(), 1, "only the file named after its session counts");
        assert!(x.session("3f6c2a91-5e0d-4b7a-9c18-0a2e4d6b8f13").is_some());
        let mut s2 = s.clone();
        s2.at_ms += 1000;
        s2.rate_limits.as_mut().unwrap().five_hour.as_mut().unwrap().used_percentage = 6.5;
        kaava_statusline::write_sample(d, &s2).unwrap();
        assert_eq!(x.scan(d), 1);
        assert_eq!(x.points(Kind::FiveHour, T0 + 2000).last().unwrap().used_pct, 6.5);
    }

    #[test]
    fn a_file_over_the_cap_is_not_read() {
        let dir = tempfile::tempdir().unwrap();
        let s = sample("s", T0, Some((5.0, 9)), None);
        let mut bytes = serde_json::to_vec(&s).unwrap();
        let p = dir.path().join("s.json");
        bytes.resize(SAMPLE_MAX as usize, b' ');
        std::fs::write(&p, &bytes).unwrap();
        assert!(read_sample(&p).is_some(), "at the cap: read");
        bytes.push(b' ');
        std::fs::write(&p, &bytes).unwrap();
        assert!(read_sample(&p).is_none(), "one byte over: not");
    }

    #[test]
    fn the_sweep_deletes_day_old_samples_and_hour_old_temporaries_only() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        for n in ["old.json", "new.json", "old.tmp", "new.tmp", "notes.txt"] {
            std::fs::write(d.join(n), b"{}").unwrap();
        }
        let now = SystemTime::now();
        let set = |n: &str, age: Duration| {
            let f = std::fs::OpenOptions::new().write(true).open(d.join(n)).unwrap();
            f.set_modified(now - age).unwrap();
        };
        set("old.json", KEEP + Duration::from_secs(60));
        set("new.json", KEEP - Duration::from_secs(60));
        set("old.tmp", Duration::from_secs(3700));
        set("new.tmp", Duration::from_secs(3500));
        set("notes.txt", KEEP * 2);
        assert_eq!(sweep(d, now), 2);
        let mut left: Vec<String> = std::fs::read_dir(d).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        left.sort();
        assert_eq!(left, ["new.json", "new.tmp", "notes.txt"]);
    }

    #[test]
    fn the_watch_wakes_on_a_write() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path().join("usage").join("statusline");
        let (tx, rx) = std::sync::mpsc::channel();
        let _w = watch(&d, move || {
            let _ = tx.send(());
        })
        .unwrap();
        kaava_statusline::write_sample(&d, &sample("s", T0, None, None)).unwrap();
        rx.recv_timeout(Duration::from_secs(10)).expect("woken within 10 s");
    }
}
