//! The usage counts in `state.db` (the quota forecaster plan, §2.4 and QF8; migration 0006): per
//! minute, conversation, model and entry point, the four token counts; each transcript's offset by
//! its file identity; limit hits; the conversations that were Kaava tabs'. Numbers, ids, model
//! names and paths only (P2).
//!
//! - **One transaction** ([`flush`]): the counts and the offsets that cover them are written
//!   together, so a crash leaves both as they were, and the next run counts those lines once.
//! - **Kept [`KEEP_MS`]** (8 days): [`expire`], in the daily pass; [`clear`] in Clear all.

use std::collections::HashMap;

use anyhow::Result;
use rusqlite::{OptionalExtension, params};

use super::{prices::Tokens, record::Entry};
use crate::state::Db;

/// How long counts are kept (the weekly view, QF8).
pub const KEEP_MS: i64 = 8 * 24 * 3600 * 1000;

/// A minute's counts' key.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BucketKey {
    pub minute: i64,
    pub conversation: String,
    pub model: String,
    pub entry: Entry,
}

/// A transcript's place: its identity, where it is, and how far it has been counted, with the last
/// messages counted in it (`(sessionId, message.id, requestId, output)`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileRow {
    pub identity: (u32, u64),
    pub path: String,
    pub read_to: u64,
    pub keys: Vec<(String, String, Option<String>, u64)>,
    pub last_read: i64,
}

/// A limit hit, and the window's estimated level then.
#[derive(Debug, Clone, PartialEq)]
pub struct HitRow {
    pub at: i64,
    pub conversation: String,
    pub limit_type: String,
    pub resets_at: Option<i64>,
    pub level_cost_eq: Option<f64>,
    pub level_tokens: Option<i64>,
}

/// What is to be written at the next flush.
#[derive(Debug, Default)]
pub struct Pending {
    pub buckets: HashMap<BucketKey, Tokens>,
    pub files: HashMap<(u32, u64), FileRow>,
    pub hits: Vec<HitRow>,
    pub kaava: Vec<(String, i64)>,
}

impl Pending {
    pub fn is_empty(&self) -> bool {
        self.buckets.is_empty() && self.files.is_empty() && self.hits.is_empty() && self.kaava.is_empty()
    }

    pub fn add(&mut self, key: BucketKey, t: &Tokens) {
        let b = self.buckets.entry(key).or_default();
        b.input += t.input;
        b.output += t.output;
        b.cache_write_5m += t.cache_write_5m;
        b.cache_write_1h += t.cache_write_1h;
        b.cache_read += t.cache_read;
    }
}

fn entry_word(e: Entry) -> &'static str {
    match e {
        Entry::Cli => "cli",
        Entry::Sdk => "sdk",
    }
}

fn i(n: u64) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

/// The keys as stored: one message a line, its four fields tab-separated (ids hold no tab or newline:
/// the parse caps them, and a key that has one is not stored).
fn keys_text(keys: &[(String, String, Option<String>, u64)]) -> String {
    let clean = |s: &str| !s.contains(['\t', '\n']);
    keys.iter()
        .filter(|(s, m, r, _)| clean(s) && clean(m) && r.as_deref().is_none_or(clean))
        .map(|(s, m, r, o)| format!("{s}\t{m}\t{}\t{o}", r.as_deref().unwrap_or("")))
        .collect::<Vec<_>>()
        .join("\n")
}

fn parse_keys(text: &str) -> Vec<(String, String, Option<String>, u64)> {
    text.lines()
        .filter_map(|l| {
            let mut p = l.split('\t');
            let (s, m, r, o) = (p.next()?, p.next()?, p.next()?, p.next()?.parse().ok()?);
            Some((s.to_owned(), m.to_owned(), (!r.is_empty()).then(|| r.to_owned()), o))
        })
        .collect()
}

/// Writes `p` in one transaction (see the module docs); `fail_between` is a test's crash between
/// the counts and the offsets (the transaction is then rolled back, as a kill would leave it).
pub fn flush_with(db: &mut Db, p: &Pending, fail_between: bool) -> Result<()> {
    let tx = db.conn().transaction()?;
    {
        let mut up = tx.prepare_cached(
            "INSERT INTO usage_buckets (minute, conversation, model, entry, input, output, cache_write_5m, cache_write_1h, cache_read) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT (minute, conversation, model, entry) DO UPDATE SET input = input + excluded.input, output = output + excluded.output,
             cache_write_5m = cache_write_5m + excluded.cache_write_5m, cache_write_1h = cache_write_1h + excluded.cache_write_1h, cache_read = cache_read + excluded.cache_read",
        )?;
        for (k, t) in &p.buckets {
            up.execute(params![k.minute, k.conversation, k.model, entry_word(k.entry), i(t.input), i(t.output), i(t.cache_write_5m), i(t.cache_write_1h), i(t.cache_read)])?;
        }
        if fail_between {
            anyhow::bail!("a test's crash between the counts and the offsets");
        }
        let mut f = tx.prepare_cached(
            "INSERT INTO usage_files (volume, file_index, path, read_to, keys, last_read) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT (volume, file_index) DO UPDATE SET path = excluded.path, read_to = excluded.read_to, keys = excluded.keys, last_read = excluded.last_read",
        )?;
        for r in p.files.values() {
            f.execute(params![i64::from(r.identity.0), r.identity.1 as i64, r.path, i(r.read_to), keys_text(&r.keys), r.last_read])?;
        }
        let mut h = tx.prepare_cached("INSERT OR IGNORE INTO usage_events (at, conversation, limit_type, resets_at, level_cost_eq, level_tokens) VALUES (?1, ?2, ?3, ?4, ?5, ?6)")?;
        for r in &p.hits {
            h.execute(params![r.at, r.conversation, r.limit_type, r.resets_at, r.level_cost_eq, r.level_tokens])?;
        }
        let mut k = tx.prepare_cached("INSERT OR IGNORE INTO usage_kaava (conversation, at) VALUES (?1, ?2)")?;
        for (c, at) in &p.kaava {
            k.execute(params![c, at])?;
        }
    }
    tx.commit()?;
    Ok(())
}

pub fn flush(db: &mut Db, p: &Pending) -> Result<()> {
    flush_with(db, p, false)
}

/// What a run starts from.
#[derive(Debug, Default)]
pub struct Loaded {
    /// Minutes since `since_ms`, oldest first: `(minute, conversation, model, entry, tokens)`.
    pub buckets: Vec<(i64, String, String, Entry, Tokens)>,
    pub files: Vec<FileRow>,
    pub hits: Vec<HitRow>,
    pub kaava: Vec<String>,
}

/// Reads back what [`flush`] wrote: the counts from `since_ms` on, every file, hits and Kaava's
/// conversations.
pub fn load(db: &mut Db, since_ms: i64) -> Result<Loaded> {
    let c = db.conn();
    let u = |v: i64| u64::try_from(v).unwrap_or(0);
    let buckets = c
        .prepare("SELECT minute, conversation, model, entry, input, output, cache_write_5m, cache_write_1h, cache_read FROM usage_buckets WHERE minute >= ?1 ORDER BY minute")?
        .query_map([since_ms.div_euclid(60_000)], |r| {
            let entry = if r.get::<_, String>(3)? == "sdk" { Entry::Sdk } else { Entry::Cli };
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, entry, Tokens { input: u(r.get(4)?), output: u(r.get(5)?), cache_write_5m: u(r.get(6)?), cache_write_1h: u(r.get(7)?), cache_read: u(r.get(8)?) }))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let files = c
        .prepare("SELECT volume, file_index, path, read_to, keys, last_read FROM usage_files")?
        .query_map([], |r| {
            let (v, f): (i64, i64) = (r.get(0)?, r.get(1)?);
            Ok(FileRow { identity: (u32::try_from(v).unwrap_or(0), f as u64), path: r.get(2)?, read_to: u(r.get(3)?), keys: parse_keys(&r.get::<_, String>(4)?), last_read: r.get(5)? })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let hits = c
        .prepare("SELECT at, conversation, limit_type, resets_at, level_cost_eq, level_tokens FROM usage_events ORDER BY at")?
        .query_map([], |r| Ok(HitRow { at: r.get(0)?, conversation: r.get(1)?, limit_type: r.get(2)?, resets_at: r.get(3)?, level_cost_eq: r.get(4)?, level_tokens: r.get(5)? }))?
        .collect::<rusqlite::Result<_>>()?;
    let kaava = c.prepare("SELECT conversation FROM usage_kaava")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    Ok(Loaded { buckets, files, hits, kaava })
}

/// Deletes what is older than [`KEEP_MS`] at `now_ms`. How many rows went.
pub fn expire(db: &mut Db, now_ms: i64) -> Result<usize> {
    let before = now_ms - KEEP_MS;
    let tx = db.conn().transaction()?;
    let mut n = tx.execute("DELETE FROM usage_buckets WHERE minute < ?1", [before.div_euclid(60_000)])?;
    n += tx.execute("DELETE FROM usage_files WHERE last_read < ?1", [before])?;
    n += tx.execute("DELETE FROM usage_events WHERE at < ?1", [before])?;
    n += tx.execute("DELETE FROM usage_kaava WHERE at < ?1", [before])?;
    tx.commit()?;
    Ok(n)
}

/// Clear all: every usage row.
pub fn clear(c: &rusqlite::Connection) -> rusqlite::Result<()> {
    c.execute_batch("DELETE FROM usage_buckets; DELETE FROM usage_files; DELETE FROM usage_events; DELETE FROM usage_kaava;")
}

/// The window level stored with the latest 5-hour hit, if any (a learned ceiling's source).
pub fn latest_hit(db: &mut Db) -> Result<Option<HitRow>> {
    Ok(db
        .conn()
        .query_row("SELECT at, conversation, limit_type, resets_at, level_cost_eq, level_tokens FROM usage_events ORDER BY at DESC LIMIT 1", [], |r| {
            Ok(HitRow { at: r.get(0)?, conversation: r.get(1)?, limit_type: r.get(2)?, resets_at: r.get(3)?, level_cost_eq: r.get(4)?, level_tokens: r.get(5)? })
        })
        .optional()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> (tempfile::TempDir, Db) {
        let dir = tempfile::tempdir().unwrap();
        let (db, _) = Db::open(dir.path(), crate::state::system_clock()).unwrap();
        (dir, db)
    }

    fn pending(minute: i64, out: u64, read_to: u64) -> Pending {
        let mut p = Pending::default();
        p.add(BucketKey { minute, conversation: "c1".into(), model: "claude-opus-5-5".into(), entry: Entry::Cli }, &Tokens { output: out, ..Default::default() });
        p.files.insert((7, u64::MAX - 1), FileRow { identity: (7, u64::MAX - 1), path: r"C:\x\c1.jsonl".into(), read_to, keys: vec![("c1".into(), "msg_a".into(), Some("req_a".into()), out), ("c1".into(), "msg_b".into(), None, 3)], last_read: 1 });
        p
    }

    #[test]
    fn counts_add_up_and_offsets_and_keys_come_back() {
        let (_d, mut db) = db();
        flush(&mut db, &pending(100, 5, 50)).unwrap();
        flush(&mut db, &pending(100, 7, 90)).unwrap();
        let l = load(&mut db, 0).unwrap();
        assert_eq!(l.buckets.len(), 1);
        assert_eq!(l.buckets[0].4.output, 12, "one minute's counts add up");
        assert_eq!(l.files.len(), 1);
        assert_eq!((l.files[0].identity, l.files[0].read_to), ((7, u64::MAX - 1), 90), "the file index's 64 bits whole");
        assert_eq!(l.files[0].keys, [("c1".into(), "msg_a".into(), Some("req_a".into()), 7), ("c1".into(), "msg_b".into(), None, 3)]);
    }

    #[test]
    fn a_crash_between_the_counts_and_the_offsets_writes_neither() {
        let (_d, mut db) = db();
        flush(&mut db, &pending(100, 5, 50)).unwrap();
        assert!(flush_with(&mut db, &pending(100, 7, 90), true).is_err());
        let l = load(&mut db, 0).unwrap();
        assert_eq!((l.buckets[0].4.output, l.files[0].read_to), (5, 50), "both as they were");
    }

    #[test]
    fn expiry_keeps_eight_days_and_clear_takes_everything() {
        let (_d, mut db) = db();
        let now: i64 = 1_795_694_400_000;
        let keep_from = (now - KEEP_MS) / 60_000;
        let mut p = pending(keep_from - 1, 1, 1);
        p.add(BucketKey { minute: keep_from, conversation: "c2".into(), model: "m".into(), entry: Entry::Sdk }, &Tokens { input: 2, ..Default::default() });
        p.files.get_mut(&(7, u64::MAX - 1)).unwrap().last_read = now;
        p.hits.push(HitRow { at: now - KEEP_MS - 1, conversation: "c1".into(), limit_type: "x".into(), resets_at: None, level_cost_eq: None, level_tokens: None });
        p.kaava.push(("c1".into(), now));
        flush(&mut db, &p).unwrap();
        assert_eq!(expire(&mut db, now).unwrap(), 2, "the minute before 8 days and the old hit");
        let l = load(&mut db, 0).unwrap();
        assert_eq!(l.buckets.iter().map(|b| (b.0, b.3)).collect::<Vec<_>>(), [(keep_from, Entry::Sdk)], "the boundary minute kept");
        assert_eq!((l.files.len(), l.hits.len(), l.kaava.len()), (1, 0, 1));
        clear(db.conn()).unwrap();
        let l = load(&mut db, 0).unwrap();
        assert_eq!((l.buckets.len(), l.files.len(), l.hits.len(), l.kaava.len()), (0, 0, 0, 0));
    }
}
