//! The look (docs/plans/2026-11-29-change-requests-and-mockups.md, §2.6, §2.8, §3.3, §3.5 and
//! "Decided 2026-11-29"; CM-A3): the mockups index (`{root}/mockups/index.md`'s `kaava-mockups`
//! block), the shots in `{root}/shots/` by their names, the review's Look row with whether each
//! file it names is there, and each screen's look over time (`state.db` `look_history`: counts,
//! never text).
//!
//! **Small reads** (CM6): a mockup's or shot's file costs one header read ([`HEADER_BYTES`]) per
//! size and time ([`Headers`]); nothing else of it is read until the overlay asks
//! ([`kaava_ipc::ClientMsg::ImageRead`]). **Never invented:** an entry with no screen or file is
//! left out, a shot whose name doesn't fit is "unnamed" (no screen), a file the review names that
//! isn't there is "not found", never matched to another; no score is computed.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::SystemTime,
};

use kaava_ipc::{
    cos::{BlockError, LookHistory, LookPair, LookVerdict, MAX_LOOK_HISTORY, MAX_MOCKUPS, MOCKUPS_FENCE, MockupEntry, ReviewScore, ScoreAxis, ScoreTotal, ShotEntry},
    mockups::{HEADER_BYTES, MockupFileKind},
};
use serde_json::Value;

use crate::mockups::{image, kind_of, plain_rel};

/// The most shots listed (newest first).
pub const SHOTS_MAX: usize = 200;

/// A file's modification time and size, and what its header said.
type Seen = (Option<SystemTime>, u64, Option<(u32, u32)>);

/// The images' header sizes Kaava keeps between builds: per file, its size and time and what its
/// header said.
#[derive(Default)]
pub struct Headers {
    files: HashMap<PathBuf, Seen>,
    /// Header reads made (CM6's counter), and their bytes.
    pub reads: u64,
    pub bytes: u64,
}

impl Headers {
    /// `p`'s pixel size from its header (`kind`'s), read again only when its size or time changed.
    pub fn size(&mut self, p: &Path, kind: MockupFileKind, meta: &std::fs::Metadata) -> Option<(u32, u32)> {
        if !matches!(kind, MockupFileKind::Png | MockupFileKind::Gif | MockupFileKind::Webp) {
            return None;
        }
        let (mtime, len) = (meta.modified().ok(), meta.len());
        if let Some((t, l, wh)) = self.files.get(p)
            && *t == mtime
            && *l == len
        {
            return *wh;
        }
        let head = image::header(p);
        self.reads += 1;
        self.bytes += head.as_ref().map_or(0, |h| h.len() as u64);
        debug_assert!(head.as_ref().is_none_or(|h| h.len() <= HEADER_BYTES));
        let wh = head.and_then(|h| image::size(kind, &h));
        if self.files.len() >= 1024 {
            self.files.clear();
        }
        self.files.insert(p.to_path_buf(), (mtime, len, wh));
        wh
    }
}

fn word(v: Option<&Value>) -> Option<String> {
    v.and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty() && s.chars().count() <= 64 && !s.contains(['\n', '\r'])).map(str::to_owned)
}

fn path_of(v: Option<&Value>) -> Option<String> {
    v.and_then(Value::as_str).map(str::trim).filter(|s| plain_rel(s)).map(str::to_owned)
}

/// The mockups index of the Chief of Staff folder `root` (§3.3): its newest `kaava-mockups` block,
/// strict JSON, its entries in order (at most [`MAX_MOCKUPS`]) with each file's size, type and
/// header size, or why the block was not read. No index file: nothing, and no error.
pub fn index(root: &Path, headers: &mut Headers) -> (Vec<MockupEntry>, Option<BlockError>) {
    let p = root.join("mockups").join("index.md");
    if !p.is_file() {
        return (Vec::new(), None);
    }
    let Some(text) = super::log::small_text(&p, super::FILE_MAX) else { return (Vec::new(), Some(BlockError { line: None, message: "larger than 64 KiB: not read".into() })) };
    let Some((body, at)) = super::blocks::newest(&text, MOCKUPS_FENCE) else { return (Vec::new(), Some(BlockError { line: None, message: "no ```kaava-mockups block".into() })) };
    let v: Value = match serde_json::from_str(&body) {
        Ok(v) => v,
        Err(e) => return (Vec::new(), Some(BlockError { line: Some(at + e.line() as u32), message: format!("the block's JSON: {e}") })),
    };
    let Some(list) = v.get("mockups").and_then(Value::as_array) else { return (Vec::new(), Some(BlockError { line: Some(at), message: "the block has no \"mockups\" list".into() })) };
    let mut out = Vec::new();
    for m in list.iter().take(MAX_MOCKUPS) {
        let (Some(screen), Some(file)) = (word(m.get("screen")), path_of(m.get("file"))) else { continue };
        let kind = kind_of(&file);
        let full = root.join(file.replace('/', "\\"));
        let meta = std::fs::metadata(&full).ok().filter(std::fs::Metadata::is_file);
        let wh = meta.as_ref().and_then(|md| headers.size(&full, kind, md));
        let superseded_by = path_of(m.get("superseded_by"));
        out.push(MockupEntry {
            screen,
            current: superseded_by.is_none(),
            added: word(m.get("added")),
            change: word(m.get("change")).filter(|c| crate::build_plan::change_id(c)),
            source: word(m.get("source")),
            superseded_by,
            kind,
            bytes: meta.as_ref().map_or(0, std::fs::Metadata::len),
            w: wh.map(|x| x.0),
            h: wh.map(|x| x.1),
            missing: meta.is_none(),
            file,
        });
    }
    (out, None)
}

/// A shot's name, `<screen>.<ticket or "na">.<YYYYMMDD-HHMM>.<ext>` (§3.3): its screen, ticket
/// and the wall-clock time its name says (as Unix ms of that reading). None when it doesn't fit.
pub fn shot_name(name: &str) -> Option<(String, Option<String>, i64)> {
    let parts: Vec<&str> = name.split('.').collect();
    let [screen, ticket, stamp, _ext] = parts.as_slice() else { return None };
    let ok = |s: &str| !s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if !ok(screen) || !ok(ticket) {
        return None;
    }
    let (date, time) = stamp.split_once('-')?;
    if date.len() != 8 || time.len() != 4 || !date.bytes().chain(time.bytes()).all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (y, m, d) = (date[..4].parse::<i64>().ok()?, date[4..6].parse::<u32>().ok()?, date[6..].parse::<u32>().ok()?);
    let (hh, mm) = (time[..2].parse::<i64>().ok()?, time[2..].parse::<i64>().ok()?);
    if !(1..=12).contains(&m) || d == 0 || d > days_in(y, m) || hh > 23 || mm > 59 {
        return None;
    }
    let wall = days_from_civil(y, m, d) * 86_400_000 + hh * 3_600_000 + mm * 60_000;
    Some(((*screen).to_owned(), (!ticket.eq_ignore_ascii_case("na")).then(|| (*ticket).to_owned()), wall))
}

fn days_in(y: i64, m: u32) -> u32 {
    match m {
        2 if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Days since 1970-01-01 of a civil date (Howard Hinnant's algorithm).
pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = i64::from((m + 9) % 12);
    let doy = (153 * mp + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// A `YYYY-MM-DD` date's days since 1970-01-01.
fn day_of(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    Some(days_from_civil(s[..4].parse().ok()?, s[5..7].parse().ok()?, s[8..].parse().ok()?))
}

/// The wall-clock reading `wall` (this PC's local time, as Unix ms of that reading) as Unix ms.
pub fn local_to_unix(wall: i64) -> i64 {
    let offset = crate::state::keys::local_ms(wall) - wall;
    wall - offset
}

/// The images in `{root}/shots/`, newest first (by their names' times; unnamed ones last, by
/// name), at most [`SHOTS_MAX`]: each paired by its screen with that screen's current mockup in
/// `mockups`, and marked when it was taken before that mockup was added. `to_unix` turns a name's
/// wall-clock time into Unix ms ([`local_to_unix`]).
pub fn shots(root: &Path, mockups: &[MockupEntry], headers: &mut Headers, to_unix: &dyn Fn(i64) -> i64) -> Vec<ShotEntry> {
    let dir = root.join("shots");
    let Ok(rd) = std::fs::read_dir(&dir) else { return Vec::new() };
    let mut named: Vec<(i64, ShotEntry)> = Vec::new();
    let mut unnamed: Vec<ShotEntry> = Vec::new();
    for e in rd.filter_map(Result::ok).filter(|e| e.file_type().is_ok_and(|t| t.is_file())).take(4 * SHOTS_MAX) {
        let Ok(name) = e.file_name().into_string() else { continue };
        let kind = kind_of(&name);
        if !matches!(kind, MockupFileKind::Png | MockupFileKind::Jpeg | MockupFileKind::Webp | MockupFileKind::Gif) {
            continue;
        }
        let wh = e.metadata().ok().and_then(|md| headers.size(&e.path(), kind, &md));
        let file = format!("shots/{name}");
        match shot_name(&name) {
            Some((screen, ticket, wall)) => {
                let shot_day = wall.div_euclid(86_400_000);
                let current = mockups.iter().find(|m| m.current && m.screen == screen);
                let before_mockup = current.and_then(|m| m.added.as_deref()).and_then(day_of).is_some_and(|added| shot_day < added);
                let at = to_unix(wall);
                named.push((wall, ShotEntry { screen: Some(screen), ticket, file, at: u64::try_from(at).ok(), w: wh.map(|x| x.0), h: wh.map(|x| x.1), before_mockup }));
            }
            None => unnamed.push(ShotEntry { screen: None, ticket: None, file, at: None, w: wh.map(|x| x.0), h: wh.map(|x| x.1), before_mockup: false }),
        }
    }
    named.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.file.cmp(&b.1.file)));
    unnamed.sort_by(|a, b| a.file.cmp(&b.file));
    named.into_iter().map(|(_, s)| s).chain(unnamed).take(SHOTS_MAX).collect()
}

/// The Look row's pairs with whether each file they name is in the Chief of Staff folder `root`
/// (a path that isn't plain is never looked for: not found).
pub fn found(root: &Path, look: &mut [LookPair]) {
    let there = |p: &Option<String>| p.as_deref().is_some_and(|p| plain_rel(p) && root.join(p.replace('/', "\\")).is_file());
    for l in look {
        l.mockup_found = there(&l.mockup);
        l.shot_found = there(&l.shot);
    }
}

/// One `look_history` row (§2.8): a review block read, as counts. `look` and `usability` are each
/// a score's criteria summed and how many.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub goal: String,
    pub screen: String,
    pub mockup: Option<String>,
    pub at: u64,
    pub rev: Option<u32>,
    pub verdict: LookVerdict,
    pub notes: u32,
    pub look: Option<(u32, u32)>,
    pub usability: Option<(u32, u32)>,
}

impl Row {
    pub fn wire(&self) -> LookHistory {
        let mut scores = Vec::new();
        for (axis, s) in [(ScoreAxis::Look, self.look), (ScoreAxis::Usability, self.usability)] {
            if let Some((total, criteria)) = s {
                scores.push(ScoreTotal { axis, total, criteria });
            }
        }
        LookHistory { screen: self.screen.clone(), at: self.at, rev: self.rev, verdict: self.verdict, notes: self.notes, scores }
    }
}

/// A screen's score on `axis` among `scores`, summed: its criteria's total and how many.
fn total(scores: &[ReviewScore], axis: ScoreAxis, screen: &str) -> Option<(u32, u32)> {
    let s = scores.iter().find(|s| s.axis == axis && s.screen == screen).filter(|s| !s.criteria.is_empty())?;
    Some((s.criteria.iter().map(|c| u32::from(c.score)).sum(), s.criteria.len() as u32))
}

/// The rows a review read at `at` makes: one per screen of its Look row that was compared (a
/// `no_shot` screen is no point of its closeness), with the Spec review's look score and the
/// Standards review's usability score for that screen.
pub fn rows(goal: &str, at: u64, rev: Option<u32>, look: &[LookPair], spec_scores: &[ReviewScore], standards_scores: &[ReviewScore]) -> Vec<Row> {
    look.iter()
        .filter(|l| l.verdict != LookVerdict::NoShot)
        .map(|l| Row {
            goal: goal.to_owned(),
            screen: l.screen.clone(),
            mockup: l.mockup.clone(),
            at,
            rev,
            verdict: l.verdict,
            notes: l.notes.len() as u32 + l.more,
            look: total(spec_scores, ScoreAxis::Look, &l.screen),
            usability: total(standards_scores, ScoreAxis::Usability, &l.screen),
        })
        .collect()
}

/// A goal's look history from `rows` (oldest first, ties in their order), at most
/// [`MAX_LOOK_HISTORY`] per screen (the newest kept).
pub fn history(rows: &[Row], goal: &str) -> Vec<LookHistory> {
    let mut mine: Vec<&Row> = rows.iter().filter(|r| r.goal == goal).collect();
    mine.sort_by_key(|r| r.at);
    let mut per: HashMap<&str, usize> = HashMap::new();
    for r in &mine {
        *per.entry(r.screen.as_str()).or_default() += 1;
    }
    let mut seen: HashMap<&str, usize> = HashMap::new();
    mine.into_iter()
        .filter(|r| {
            let n = seen.entry(r.screen.as_str()).or_default();
            *n += 1;
            per[r.screen.as_str()] - *n < MAX_LOOK_HISTORY
        })
        .map(Row::wire)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// §3.3's names: screen, ticket or `na`, a valid time, an extension; anything else is none.
    #[test]
    fn a_shot_is_named_by_convention_or_unnamed() {
        let (s, t, wall) = shot_name("themes.T05.20261129-1402.png").unwrap();
        assert_eq!((s.as_str(), t.as_deref(), wall), ("themes", Some("T05"), 1_795_960_920_000));
        assert_eq!(shot_name("settings.na.20261128-1600.webp").unwrap().1, None);
        assert_eq!(shot_name("s01-agents.NA.20240229-0000.png").unwrap().2, days_from_civil(2024, 2, 29) * 86_400_000);
        for bad in ["notes.png", "themes.T05.png", "themes.T05.20261129-1402.x.png", "themes.T05.20261329-1402.png", "themes.T05.20250229-1402.png", "themes.T05.20261129-2460.png", "the mes.T05.20261129-1402.png", "themes..20261129-1402.png", "themes.T05.2026112-1402.png"] {
            assert!(shot_name(bad).is_none(), "{bad}");
        }
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(days_from_civil(2026, 11, 29), 20_786);
    }

    /// The look history: oldest first, ties in their order, the newest 20 per screen.
    #[test]
    fn the_history_keeps_the_newest_twenty_per_screen() {
        let row = |screen: &str, at: u64| Row { goal: "g".into(), screen: screen.into(), mockup: None, at, rev: None, verdict: LookVerdict::Close, notes: 1, look: None, usability: None };
        let mut rows: Vec<Row> = (0..25).map(|i| row("a", 100 + i)).collect();
        rows.push(row("b", 110));
        rows.push(Row { goal: "other".into(), ..row("a", 1) });
        let h = history(&rows, "g");
        assert_eq!(h.iter().filter(|x| x.screen == "a").count(), MAX_LOOK_HISTORY);
        assert_eq!(h.iter().find(|x| x.screen == "a").unwrap().at, 105, "the oldest five dropped");
        assert_eq!(h.iter().filter(|x| x.screen == "b").count(), 1);
        assert!(h.windows(2).all(|w| w[0].at <= w[1].at));
    }
}
