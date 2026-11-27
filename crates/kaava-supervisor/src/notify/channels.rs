//! A channel's saved settings (`push_channels`, migration 0010) and its rate (B2.5; gate N4): at
//! most one message per project per [`PROJECT_GAP_MS`], and [`PER_HOUR`] in any hour, as the
//! Windows notification (`osNotify.ts`). A repeat inside them is dropped, not queued (B2.7: no
//! queue), as the Windows notification drops it.

use std::collections::{HashMap, VecDeque};

use anyhow::Result;
use kaava_ipc::{PushKind, PushLevel};
use rusqlite::{OptionalExtension, params};

use crate::state::Db;

/// B2.5: one message per project per this long at most.
pub const PROJECT_GAP_MS: u64 = 2 * 60_000;
/// B2.5: at most this many in any hour, per channel.
pub const PER_HOUR: usize = 30;
const HOUR_MS: u64 = 60 * 60_000;

/// A channel's settings, as kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub kind: PushKind,
    pub on: bool,
    pub level: PushLevel,
    /// ntfy: the server URL; webhook: its URL's host (for the client to show).
    pub url: String,
    pub topic: Option<String>,
    pub header: Option<String>,
    /// The key store's id of ntfy's token or the webhook's secret header value.
    pub key_id: Option<i64>,
    /// The key store's id of the webhook's URL.
    pub url_id: Option<i64>,
    /// Quiet hours, local minutes from midnight `[from, to)` (B2.4).
    pub quiet: Option<[u16; 2]>,
}

impl Config {
    /// A channel never saved: off, Minimal.
    pub fn new(kind: PushKind) -> Self {
        let url = if kind == PushKind::Ntfy { super::ntfy::DEFAULT_SERVER.to_owned() } else { String::new() };
        Config { kind, on: false, level: PushLevel::Minimal, url, topic: None, header: None, key_id: None, url_id: None, quiet: None }
    }
}

pub fn kind_name(k: PushKind) -> &'static str {
    match k {
        PushKind::Ntfy => "ntfy",
        PushKind::Webhook => "webhook",
    }
}

fn level_name(l: PushLevel) -> &'static str {
    match l {
        PushLevel::Minimal => "minimal",
        PushLevel::Summary => "summary",
        PushLevel::Detailed => "detailed",
    }
}

fn level_of(s: &str) -> PushLevel {
    match s {
        "summary" => PushLevel::Summary,
        "detailed" => PushLevel::Detailed,
        // Anything else is the safest level.
        _ => PushLevel::Minimal,
    }
}

/// Channel `kind`'s settings (a new one's if it was never saved).
pub fn load(db: &mut Db, kind: PushKind) -> Result<Config> {
    let row = db
        .conn()
        .query_row("SELECT on_, level, url, topic, header, key_id, url_id, quiet_from, quiet_to FROM push_channels WHERE kind = ?1", [kind_name(kind)], |r| {
            Ok(Config { kind, on: r.get::<_, i64>(0)? != 0, level: level_of(&r.get::<_, String>(1)?), url: r.get(2)?, topic: r.get(3)?, header: r.get(4)?, key_id: r.get(5)?, url_id: r.get(6)?, quiet: quiet_of(r.get(7)?, r.get(8)?) })
        })
        .optional()?;
    Ok(row.unwrap_or_else(|| Config::new(kind)))
}

pub fn save(db: &mut Db, c: &Config) -> Result<()> {
    let now = db.now_ms();
    db.conn().execute(
        "INSERT INTO push_channels (kind, on_, level, url, topic, header, key_id, url_id, quiet_from, quiet_to, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
         ON CONFLICT(kind) DO UPDATE SET on_ = ?2, level = ?3, url = ?4, topic = ?5, header = ?6, key_id = ?7, url_id = ?8, quiet_from = ?9, quiet_to = ?10, updated_at = ?11",
        params![kind_name(c.kind), c.on as i64, level_name(c.level), c.url, c.topic, c.header, c.key_id, c.url_id, c.quiet.map(|q| q[0]), c.quiet.map(|q| q[1]), now],
    )?;
    Ok(())
}

/// Quiet hours as kept: both ends, each a minute of the day, and not the same.
fn quiet_of(from: Option<u16>, to: Option<u16>) -> Option<[u16; 2]> {
    check_quiet([from?, to?])
}

/// Quiet hours as given: `None` if they are no span (equal ends: none) or not minutes of a day.
pub fn check_quiet(q: [u16; 2]) -> Option<[u16; 2]> {
    (q[0] < DAY_MIN && q[1] < DAY_MIN && q[0] != q[1]).then_some(q)
}

const DAY_MIN: u16 = 24 * 60;

/// Whether `minute` (local, from midnight) falls in quiet hours `q`, `[from, to)`; spanning
/// midnight when `from > to`.
pub fn is_quiet(q: Option<[u16; 2]>, minute: u16) -> bool {
    match q {
        Some([from, to]) if from < to => (from..to).contains(&minute),
        Some([from, to]) => minute >= from || minute < to,
        None => false,
    }
}

/// One channel's rate.
#[derive(Debug, Default)]
pub struct Rate {
    by_project: HashMap<String, u64>,
    sent: VecDeque<u64>,
}

impl Rate {
    /// Whether a message about `project` may go at `now` (Unix ms); if so it is counted. `None`
    /// (a test message) counts toward the hour only.
    pub fn take(&mut self, project: Option<&str>, now: u64) -> bool {
        while self.sent.front().is_some_and(|t| *t + HOUR_MS <= now) {
            self.sent.pop_front();
        }
        if self.sent.len() >= PER_HOUR {
            return false;
        }
        if let Some(p) = project {
            if self.by_project.get(p).is_some_and(|prev| now.saturating_sub(*prev) < PROJECT_GAP_MS) {
                return false;
            }
            self.by_project.insert(p.to_owned(), now);
        }
        self.sent.push_back(now);
        true
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    const T0: u64 = 1_795_700_000_000;

    #[test]
    fn one_per_project_per_2_minutes() {
        let mut r = Rate::default();
        assert!(r.take(Some("App"), T0));
        assert!(!r.take(Some("App"), T0 + PROJECT_GAP_MS - 1), "1 ms short");
        assert!(r.take(Some("Shop"), T0 + 1), "another project");
        assert!(r.take(Some("App"), T0 + PROJECT_GAP_MS), "at the gap");
        assert!(!r.take(Some("App"), T0 + PROJECT_GAP_MS + 1));
    }

    #[test]
    fn thirty_an_hour_and_the_hours_boundary() {
        let mut r = Rate::default();
        for i in 0..PER_HOUR as u64 {
            assert!(r.take(Some(&format!("p{i}")), T0 + i), "{i}");
        }
        assert!(!r.take(Some("p-new"), T0 + 100), "the 31st");
        assert!(!r.take(None, T0 + 100), "a test counts toward the hour too");
        assert!(!r.take(Some("p-new"), T0 + HOUR_MS - 1), "1 ms short of the first one's hour");
        assert!(r.take(Some("p-new"), T0 + HOUR_MS), "the first one is an hour old");
        assert!(!r.take(Some("p-other"), T0 + HOUR_MS), "only one left the hour");
    }

    #[test]
    fn quiet_hours_at_their_edges() {
        let night = Some([22 * 60, 7 * 60]);
        assert!(is_quiet(night, 22 * 60) && is_quiet(night, 23 * 60 + 59) && is_quiet(night, 0) && is_quiet(night, 7 * 60 - 1));
        assert!(!is_quiet(night, 7 * 60) && !is_quiet(night, 22 * 60 - 1) && !is_quiet(night, 12 * 60));
        let lunch = Some([12 * 60, 13 * 60]);
        assert!(is_quiet(lunch, 12 * 60) && !is_quiet(lunch, 13 * 60) && !is_quiet(lunch, 11 * 60 + 59));
        assert!(!is_quiet(None, 0));
        assert_eq!(check_quiet([600, 600]), None, "equal ends: none");
        assert_eq!(check_quiet([1440, 0]), None);
        assert_eq!(check_quiet([1439, 0]), Some([1439, 0]));
    }

    #[test]
    fn settings_round_trip_and_a_new_channel_is_off() {
        let dir = tempfile::tempdir().unwrap();
        let (mut db, _) = Db::open(dir.path(), Arc::new(|| T0 as i64)).unwrap();
        let n = load(&mut db, PushKind::Ntfy).unwrap();
        assert_eq!((n.on, n.level, n.url.as_str(), n.topic.clone()), (false, PushLevel::Minimal, "https://ntfy.sh", None));
        assert!(!load(&mut db, PushKind::Webhook).unwrap().on);
        let c = Config { on: true, level: PushLevel::Detailed, topic: Some("kaava-x".into()), key_id: Some(4), quiet: Some([1320, 420]), ..n };
        save(&mut db, &c).unwrap();
        assert_eq!(load(&mut db, PushKind::Ntfy).unwrap(), c);
        let w = Config { on: true, url: "hooks.example.com".into(), header: Some("Authorization".into()), url_id: Some(5), ..Config::new(PushKind::Webhook) };
        save(&mut db, &w).unwrap();
        save(&mut db, &Config { on: false, ..w.clone() }).unwrap();
        assert_eq!(load(&mut db, PushKind::Webhook).unwrap(), Config { on: false, ..w });
        db.conn().execute("UPDATE push_channels SET level = 'loud' WHERE kind = 'ntfy'", []).unwrap();
        assert_eq!(load(&mut db, PushKind::Ntfy).unwrap().level, PushLevel::Minimal, "an unknown level reads as Minimal");
    }
}
