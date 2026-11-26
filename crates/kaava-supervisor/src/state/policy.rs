//! What the state database keeps, and for how long: every policy value in one place.
//!
//! These follow the Phase 1 plan's provisional decisions (docs/plans/2026-11-25-phase1-persistence-recovery.md,
//! D1-D18, and the persistence research's P1-P7). The user confirms them; a changed answer is a
//! change here.

use std::time::Duration;

/// P3: a session's saved screen, sealed title, command line and briefs are kept this many days
/// after it ended (measured from its last save). The `retention_days` setting overrides it.
pub const RETENTION_DAYS: u32 = 7;

/// P3: a day key is destroyed this many days after the retention period (8 days in all), so a
/// record sealed late on its key's day still has its full retention.
pub const KEY_GRACE_DAYS: u32 = 1;

/// A damaged state file set aside at open (`state.db.corrupt-<time>`) is deleted after this long.
pub const CORRUPT_KEEP: Duration = Duration::from_secs(RETENTION_DAYS as u64 * 24 * 3600);

/// SQLite's `journal_size_limit`: the WAL is cut back to this after a checkpoint (it is not
/// truncated otherwise, and reached 6.8 MB in the research's bench).
pub const JOURNAL_SIZE_LIMIT: i64 = 8 << 20;

/// D2: what a relaunch restores, by default.
pub const DEFAULT_RESTORE_MODE: kaava_ipc::RestoreMode = kaava_ipc::RestoreMode::TabsAndScreens;

/// The most saved screens kept, in all (the persistence research §3.3): past it, the screens of the
/// ended sessions that saved longest ago are dropped first; a live session's never.
pub const SNAPSHOT_CAP: u64 = 64 << 20;

/// RV10: a timeline frame is kept this many days after it was taken (by its own time), or the
/// retention setting if that is shorter.
pub const TIMELINE_DAYS: u32 = 7;

/// §2.5: the most one session's timeline frames take; past it they are thinned
/// (`timeline::store`).
pub const TIMELINE_SESSION_CAP: u64 = 4 << 20;

/// §2.5: the most every timeline frame takes, in all, apart from the screens' [`SNAPSHOT_CAP`].
pub const TIMELINE_CAP: u64 = 32 << 20;
