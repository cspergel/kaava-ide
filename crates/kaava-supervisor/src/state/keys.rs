//! Day keys (P1, the persistence research §4.1): one random 256-bit key per local day, made at the
//! day's first seal, wrapped by DPAPI and kept in the `keys` table. At open every key is unwrapped
//! once into memory (at most retention + grace of them, 0.2 ms each), so a day costs one DPAPI wrap
//! however many records are sealed.
//!
//! **A key that will not unwrap** (another Windows sign-in, an administrator's password reset:
//! §4.2) is skipped, never retried and never a prompt: its records open as unreadable, and a new
//! key is made for today even if the day already had one. It is logged once, by id and error code
//! only, and deleted with its records at the normal expiry, in case the old password comes back.

use std::{collections::HashMap, sync::Arc};

use anyhow::{Context, Result};
use rusqlite::Connection;

use super::seal::{self, KeyBytes, OpenError, Wrap};

enum Loaded {
    Ready { key: KeyBytes, day: String },
    /// Would not unwrap (its error code is in `Keys::failed`).
    Unreadable,
}

/// Every day key, as unwrapped at open (and made since).
pub struct Keys {
    wrap: Arc<dyn Wrap>,
    loaded: HashMap<i64, Loaded>,
    /// Keys that would not unwrap, as (id, error code): each logged once, at load.
    failed: Vec<(i64, u32)>,
}

impl Keys {
    /// Unwraps every key in `conn`'s `keys` table.
    pub fn load(conn: &Connection, wrap: Arc<dyn Wrap>) -> Result<Self> {
        let mut loaded = HashMap::new();
        let mut failed = Vec::new();
        let mut stmt = conn.prepare("SELECT id, day, wrapped FROM keys")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, Vec<u8>>(2)?)))?;
        for row in rows {
            let (id, day, wrapped) = row?;
            match seal::unwrap_key(&*wrap, &wrapped) {
                Ok(key) => loaded.insert(id, Loaded::Ready { key, day }),
                Err(code) => {
                    eprintln!("state key {id} would not unwrap (error {code}): what it sealed opens as unreadable");
                    failed.push((id, code));
                    loaded.insert(id, Loaded::Unreadable)
                }
            };
        }
        drop(stmt);
        Ok(Keys { wrap, loaded, failed })
    }

    /// Today's key (`day`, the local date): the newest of the day that unwrapped, else a new one,
    /// wrapped and stored at `now` (Unix ms).
    pub fn today(&mut self, conn: &Connection, day: &str, now: i64) -> Result<(i64, &KeyBytes)> {
        let found = self.loaded.iter().filter_map(|(id, l)| matches!(l, Loaded::Ready { day: d, .. } if d == day).then_some(*id)).max();
        let id = match found {
            Some(id) => id,
            None => {
                let (id, key) = self.make(conn, day, now)?;
                self.adopt(id, key, day);
                id
            }
        };
        match &self.loaded[&id] {
            Loaded::Ready { key, .. } => Ok((id, key)),
            Loaded::Unreadable => unreachable!("today's key is always one that unwrapped"),
        }
    }

    /// A new key for `day`, wrapped and stored at `now` (in `conn`'s transaction, if one is open),
    /// but not yet in memory: [`Self::adopt`] takes it in, once what stored it has committed.
    pub fn make(&self, conn: &Connection, day: &str, now: i64) -> Result<(i64, KeyBytes)> {
        let key = KeyBytes::random()?;
        let wrapped = seal::wrap_key(&*self.wrap, &key)?;
        conn.execute("INSERT INTO keys (day, wrapped, created_at) VALUES (?1, ?2, ?3)", (day, wrapped, now)).context("store a new day key")?;
        Ok((conn.last_insert_rowid(), key))
    }

    /// Takes key `id` (made by [`Self::make`]) into memory.
    pub fn adopt(&mut self, id: i64, key: KeyBytes, day: &str) {
        self.loaded.insert(id, Loaded::Ready { key, day: day.to_owned() });
    }

    /// Key `id`, to open a record: unreadable if it is gone or would not unwrap.
    pub fn get(&self, id: i64) -> Result<&KeyBytes, OpenError> {
        match self.loaded.get(&id) {
            Some(Loaded::Ready { key, .. }) => Ok(key),
            Some(Loaded::Unreadable) | None => Err(OpenError::Unreadable),
        }
    }

    /// Drops deleted keys from memory.
    pub fn forget(&mut self, ids: &[i64]) {
        for id in ids {
            self.loaded.remove(id);
        }
    }

    /// What wraps them (DPAPI, or a test's stand-in): the key store wraps its keys with it too.
    pub fn wrap(&self) -> &Arc<dyn Wrap> {
        &self.wrap
    }

    /// The keys that would not unwrap at load, as (id, Windows error code).
    pub fn failed(&self) -> &[(i64, u32)] {
        &self.failed
    }
}

/// FILETIME ticks (100 ns) between 1601-01-01 and 1970-01-01.
const EPOCH_1601: i64 = 116_444_736_000_000_000;

/// The local date (`YYYY-MM-DD`) at `unix_ms`, in this PC's time zone.
///
/// (The key's day follows the wall clock, daylight saving included: a day of 23 or 25 hours is one
/// key either way. Noted, not handled: a key's day only names it.)
pub fn local_day(unix_ms: i64) -> String {
    day_of(local_ms(unix_ms))
}

/// The date (`YYYY-MM-DD`) of a wall clock reading given as Unix ms (`local_ms`).
pub fn day_of(local_ms: i64) -> String {
    let (y, m, d) = civil_from_days(local_ms.div_euclid(86_400_000));
    format!("{y:04}-{m:02}-{d:02}")
}

/// The local hour and minute at `unix_ms`, in this PC's time zone.
pub fn local_hour_minute(unix_ms: i64) -> (u32, u32) {
    hour_minute_of(local_ms(unix_ms))
}

/// The hour and minute of a wall clock reading given as Unix ms.
pub fn hour_minute_of(local_ms: i64) -> (u32, u32) {
    let in_day = local_ms.rem_euclid(86_400_000);
    ((in_day / 3_600_000) as u32, (in_day / 60_000 % 60) as u32)
}

/// `unix_ms` moved to this PC's local time (as Unix ms of the same wall clock reading).
pub fn local_ms(unix_ms: i64) -> i64 {
    use windows_sys::Win32::{Foundation::FILETIME, Storage::FileSystem::FileTimeToLocalFileTime};
    let ticks = unix_ms.saturating_mul(10_000).saturating_add(EPOCH_1601).max(0) as u64;
    let utc = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let mut local = FILETIME::default();
    // SAFETY: two valid FILETIMEs.
    if unsafe { FileTimeToLocalFileTime(&utc, &mut local) } == 0 {
        return unix_ms;
    }
    let local_ticks = (u64::from(local.dwHighDateTime) << 32) | u64::from(local.dwLowDateTime);
    (local_ticks as i64 - EPOCH_1601) / 10_000
}

/// Days since 1970-01-01 to (year, month, day), proleptic Gregorian (Howard Hinnant's algorithm).
pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_calendar_is_right_at_its_edges() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(-1), (1969, 12, 31));
        assert_eq!(civil_from_days(59), (1970, 3, 1));
        assert_eq!(civil_from_days(11_016), (2000, 2, 29), "a leap day of a year divisible by 400");
        assert_eq!(civil_from_days(20_782), (2026, 11, 25));
        assert_eq!(civil_from_days(-719_468), (0, 3, 1));
    }

    /// The date and time of a wall clock reading, at the day's edges: independent of this PC's zone.
    #[test]
    fn a_wall_clock_reading_has_its_date_and_time_at_the_edges_of_a_day() {
        let midnight = 1_764_028_800_000; // 2025-11-25 00:00 as a wall clock reading
        assert_eq!(day_of(midnight), "2025-11-25");
        assert_eq!(day_of(midnight - 1), "2025-11-24", "a millisecond before midnight");
        assert_eq!(day_of(midnight + 86_400_000 - 1), "2025-11-25");
        assert_eq!(day_of(midnight + 86_400_000), "2025-11-26");
        assert_eq!(hour_minute_of(midnight), (0, 0));
        assert_eq!(hour_minute_of(midnight - 1), (23, 59));
        assert_eq!(hour_minute_of(midnight + 21 * 3_600_000 + 7 * 60_000 + 59_999), (21, 7));
        assert_eq!(day_of(-1), "1969-12-31");
    }

    /// The local reading is this PC's zone's: whatever the zone, `local_day` is `day_of` it, and it
    /// moves on by one date a day.
    #[test]
    fn a_local_day_is_the_date_of_the_local_reading() {
        let t = 1_764_072_000_000;
        let offset = local_ms(t) - t;
        assert!(offset.abs() <= 14 * 3_600_000, "a zone offset of {offset} ms");
        assert_eq!(local_day(t), day_of(t + offset));
        assert_eq!(local_hour_minute(t), hour_minute_of(t + offset));
        assert_ne!(local_day(t + 86_400_000), local_day(t));
    }
}
