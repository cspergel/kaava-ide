//! The times in Claude Code's records: `timestamp` is UTC in RFC 3339 with milliseconds
//! (`2026-11-25T04:05:44.076Z`, C§3). The Spy speaks Unix milliseconds, as the rest of the protocol
//! does (`Restored::saved_at`).

use std::time::{SystemTime, UNIX_EPOCH};

/// Unix milliseconds of `t`, 0 before the epoch.
pub fn ms(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// Now, in Unix milliseconds.
pub fn now_ms() -> u64 {
    ms(SystemTime::now())
}

/// `ms` as Claude stamps a record.
pub fn iso(ms: u64) -> String {
    let (days, rem) = ((ms / 86_400_000) as i64, ms % 86_400_000);
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z", rem / 3_600_000, rem / 60_000 % 60, rem / 1000 % 60, rem % 1000)
}

/// Now, as Claude stamps a record.
pub fn now_iso() -> String {
    iso(now_ms())
}

/// A record's `timestamp` in Unix milliseconds: `YYYY-MM-DDTHH:MM:SS[.fff…]Z` only (what Claude
/// writes); anything else is `None`, never a guess.
pub fn parse(s: &str) -> Option<u64> {
    let b = s.as_bytes();
    if b.len() < 20 || b[4] != b'-' || b[7] != b'-' || b[10] != b'T' || b[13] != b':' || b[16] != b':' || *b.last()? != b'Z' {
        return None;
    }
    let num = |r: std::ops::Range<usize>| -> Option<i64> { s.get(r)?.bytes().try_fold(0i64, |n, c| c.is_ascii_digit().then(|| n * 10 + i64::from(c - b'0'))) };
    let (y, m, d, hh, mm, ss) = (num(0..4)?, num(5..7)?, num(8..10)?, num(11..13)?, num(14..16)?, num(17..19)?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) || hh > 23 || mm > 59 || ss > 60 {
        return None;
    }
    let frac = &s[19..s.len() - 1];
    let millis = match frac.strip_prefix('.') {
        None if frac.is_empty() => 0,
        Some(f) if !f.is_empty() && f.bytes().all(|c| c.is_ascii_digit()) => {
            let f3: String = f.chars().chain(std::iter::repeat('0')).take(3).collect();
            f3.parse::<i64>().ok()?
        }
        _ => return None,
    };
    // Howard Hinnant's days_from_civil.
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    u64::try_from(((days * 24 + hh) * 60 + mm) * 60_000 + ss * 1000 + millis).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claudes_timestamps_round_trip() {
        assert_eq!(parse("1970-01-01T00:00:00.000Z"), Some(0));
        // 2026-11-25T04:05:44.076Z, from .NET's DateTimeOffset.ToUnixTimeMilliseconds.
        assert_eq!(parse("2026-11-25T04:05:44.076Z"), Some(1_795_579_544_076));
        assert_eq!(iso(1_795_579_544_076), "2026-11-25T04:05:44.076Z");
        for ms in [0, 951_782_400_000, 1_709_164_800_123, 4_102_444_799_999] {
            assert_eq!(parse(&iso(ms)), Some(ms), "{}", iso(ms));
        }
        assert_eq!(parse("2026-11-25T04:05:44Z"), Some(1_795_579_544_000), "no fraction");
        assert_eq!(parse("2026-11-25T04:05:44.07Z"), Some(1_795_579_544_070));
    }

    #[test]
    fn anything_else_is_not_a_time() {
        for bad in ["", "@123", "2026-11-25 04:05:44.076Z", "2026-11-25T04:05:44.076", "2026-13-25T04:05:44.076Z", "2026-11-25T24:05:44.076Z", "2026-11-25T04:05:44.Z", "2026-11-25T04:05:44.07xZ", "２026-11-25T04:05:44.076Z"] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }
}
