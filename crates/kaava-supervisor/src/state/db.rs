//! `state.db`: one SQLite file in the state folder, opened with what the persistence research
//! measured (docs/research/2026-11-25-persistence-privacy.md §2).
//!
//! - **Every open** sets `journal_mode=WAL` and `synchronous=NORMAL` (40 kills mid-write left no
//!   damaged or torn database; a power cut may roll back the last transaction, which the next save
//!   rewrites), `foreign_keys=ON`, `secure_delete=ON` (deleted rows are zeroed, §4.4),
//!   `temp_store=MEMORY` and `journal_size_limit` ([`policy::JOURNAL_SIZE_LIMIT`]: SQLite never cuts
//!   the WAL back otherwise). `auto_vacuum=INCREMENTAL` is set once, at creation, before the first
//!   table. The busy timeout stays at rusqlite's 5 s.
//! - **Migrations** run on `PRAGMA user_version`: [`MIGRATIONS`] in order, each step in one
//!   transaction with its version bump, forward only.
//! - **A newer file than this code knows** (a downgrade) is opened read-only and the log says so.
//!   It is never migrated down or wiped; every write to it fails.
//! - **After an unclean end** (no `clean_shutdown` setting: it is written by a graceful stop
//!   ([`Db::mark_clean`]) and cleared at every open), `PRAGMA quick_check` runs. A file that fails
//!   it, or is not a database at all (SQLite says `SQLITE_NOTADB` or `SQLITE_CORRUPT`), is set
//!   aside as `state.db.corrupt-<Unix ms>` (with its `-wal` and `-shm`), and a new one is created.
//!   Any other failure (busy, locked, an I/O error, a file that cannot be opened) sets nothing
//!   aside: the open fails, the supervisor runs with nothing saved, and the file is kept as it is.
//!   What can still be read of a set-aside file comes into the new one ([`super::salvage`]), which is
//!   made whole, as `state.db.new`, before the damaged one is moved: cut short, it is tried again.
//!   Set-aside files are deleted once what they hold is [`policy::CORRUPT_KEEP`] old (by their last
//!   write, not the set-aside), and by Clear all.
//!
//! Only the state thread ([`super::Store`]) opens the file; nothing here is shared between threads.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context, Result, anyhow};
use rusqlite::{Connection, OpenFlags, OptionalExtension};

use super::{
    Clock, guard,
    keys::{self, Keys},
    policy,
    seal::{self, Dpapi, Kind, OpenError, Sealed, Wrap},
};

/// The database's file name in the state folder.
pub const FILE: &str = "state.db";

/// The schema's migrations, in order: step `i` takes `user_version` from `i` to `i + 1`.
pub const MIGRATIONS: &[&str] = &[
    include_str!("migrations/0001_init.sql"),
    // Lane V-A's timeline (the review plan): renumbered at the merge if another lane's migration
    // takes 2 first.
    include_str!("migrations/0002_timeline.sql"),
    // Lane V-B's review marks (the review plan, Task 5).
    include_str!("migrations/0003_reviews.sql"),
    // The controller's plan versions (its plan, M1.5): file 0005, step 4.
    include_str!("migrations/0005_plan_versions.sql"),
    // The quota forecaster's usage counts (its plan, Task 2): file 0006, step 5. The files are
    // applied in their numbers' order (0004 was never taken; neither had shipped when ordered).
    include_str!("migrations/0006_usage.sql"),
    // Project binders (their plan, Task 1): file 0007, step 6.
    include_str!("migrations/0007_binders.sql"),
    // Launch profiles (the adapters plan, Task B1): file 0008, step 7.
    include_str!("migrations/0008_profiles.sql"),
    // The key store (the adapters plan, Task B2): file 0009, step 8.
    include_str!("migrations/0009_secrets.sql"),
    // Push channels (the phone companion plan, Part 1): file 0010, step 9.
    include_str!("migrations/0010_push.sql"),
    // The Remote Control link (the phone companion plan, Task 4): file 0011, step 10.
    include_str!("migrations/0011_remote_link.sql"),
    // Starts from the phone (the phone companion plan, "Decided 2026-11-27: start from phone"):
    // file 0012, step 11.
    include_str!("migrations/0012_phone_starts.sql"),
    // Playbooks and their runs (the controller plan, M2.2): file 0013, step 12.
    include_str!("migrations/0013_playbooks.sql"),
    // A project's model and effort, and the approved Claude settings writes (the adapters plan,
    // "Decided 2026-11-27"): file 0014, step 13.
    include_str!("migrations/0014_project_models.sql"),
    // The phone's keys and paired devices (the phone companion plan, Task 6): file 0015, step 14.
    include_str!("migrations/0015_phone_devices.sql"),
    // "Undo last change" for the approved Claude settings writes: each record keeps the file's
    // bytes before and after, wrapped (the adapters plan, "Decided 2026-11-27 (the user): model
    // and effort, easy to change"): file 0016, step 15.
    include_str!("migrations/0016_setting_undo.sql"),
    // Web Push to the installed phone app (the phone companion plan, Task 10): file 0017, step 16.
    include_str!("migrations/0017_phone_push.sql"),
    // Team Builder's approved subagent files ("Decided 2026-11-28"): file 0018, step 17.
    include_str!("migrations/0018_agent_files.sql"),
    // One Undo for the agent files and the lead's effortLevel: file 0019, step 18.
    include_str!("migrations/0019_agent_files_effort.sql"),
    // The Chief of Staff's settings, dismissed offers and finished runs: file 0020, step 19.
    include_str!("migrations/0020_cos.sql"),
    // The same Approve's write in a Chief of Staff lead's worktree (its E2E fixes): file 0021, step 20.
    include_str!("migrations/0021_agent_files_mirror.sql"),
    // Smart mode's routing ledger (the Chief of Staff plan, Part S): file 0022, step 21.
    include_str!("migrations/0022_routing_ledger.sql"),
    // The Chief of Staff goals read per project, for "first run" (its E2E run 4): file 0023, step 22.
    include_str!("migrations/0023_cos_goals.sql"),
    // Change requests and mockups (their plan, §3): frozen spec revisions, the inbox, capture
    // origins and captures, the look history: file 0024, step 23 (the next free number at merge).
    include_str!("migrations/0024_cos_changes.sql"),
    // Shell profiles' command, folder, icon and colour (kaava_ipc::shell): file 0025, step 24.
    include_str!("migrations/0025_shell_profiles.sql"),
    // ACP sessions' ids, folder and profile (the ACP plan, §2.6): file 0026, step 25.
    include_str!("migrations/0026_acp_sessions.sql"),
    // New project's record of each create (docs/plans/2026-11-29-new-project.md): file 0027, step 26
    // (written as 0026; renumbered at merge, ACP-S having taken 0026 first).
    include_str!("migrations/0027_project_creates.sql"),
    // Missions (kaava-native's next stretch, Step 2): file 0028, step 27.
    include_str!("migrations/0028_missions.sql"),
    // What phones did (Kaava Remote): file 0029, step 28.
    include_str!("migrations/0029_phone_log.sql"),
];

/// The schema version this code writes.
pub const LATEST: u32 = MIGRATIONS.len() as u32;

/// The setting a graceful stop writes and every open clears.
const CLEAN: &str = "clean_shutdown";

/// What opening the database found and did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Opened {
    /// A new file (none before, or the old one was set aside).
    pub created: bool,
    /// The schema version now.
    pub version: u32,
    /// The version it was migrated from (`None`: no migration ran).
    pub migrated_from: Option<u32>,
    /// A newer file than this code knows: opened read-only.
    pub read_only: bool,
    /// `quick_check` ran (the last run did not end cleanly).
    pub quick_checked: bool,
    /// Where a damaged file was set aside.
    pub set_aside: Option<PathBuf>,
    /// How many sessions were still read from it ([`super::salvage`]).
    pub salvaged: usize,
}

/// The open database: one connection, used by one thread, and the day keys it seals with.
pub struct Db {
    conn: Connection,
    path: PathBuf,
    read_only: bool,
    clock: Clock,
    /// `None` for a read-only (newer) file, and a schema without keys (tests).
    keys: Option<Keys>,
}

impl Db {
    /// Opens (creating, migrating or setting aside as needed: see the module docs) `state.db` in
    /// the state folder `dir`, which must exist. Refused for a test's real state folder and for a
    /// network folder ([`guard`]).
    pub fn open(dir: &Path, clock: Clock) -> Result<(Self, Opened)> {
        Self::open_with(dir, clock, Arc::new(Dpapi))
    }

    /// As [`Self::open`], with day keys wrapped by `wrap` instead of DPAPI (tests).
    pub fn open_with(dir: &Path, clock: Clock, wrap: Arc<dyn Wrap>) -> Result<(Self, Opened)> {
        guard::check_state_dir(dir)?;
        Self::open_path(&dir.join(FILE), clock, wrap, MIGRATIONS)
    }

    /// As [`Self::open_with`], with the migrations given (tests).
    pub(crate) fn open_path(path: &Path, clock: Clock, wrap: Arc<dyn Wrap>, steps: &[&str]) -> Result<(Self, Opened)> {
        let now = clock();
        if let Some(dir) = path.parent() {
            remove_old_set_aside(dir, now);
        }
        let mut opened = Opened::default();
        finish_replacing(path, &mut opened)?;
        let existed = std::fs::metadata(path).is_ok_and(|m| m.len() > 0);
        if existed {
            match peek_version(path) {
                Ok(v) if v > steps.len() as u32 => {
                    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)
                        .with_context(|| format!("open {} read-only", path.display()))?;
                    eprintln!("state.db is schema version {v}, newer than this supervisor's {}: opened read-only, nothing will be saved", steps.len());
                    let db = Db { conn, path: path.to_path_buf(), read_only: true, clock, keys: None };
                    return Ok((db, Opened { version: v, read_only: true, ..opened }));
                }
                Ok(_) => {}
                Err(e) if is_damage(&e) => {
                    eprintln!("state.db cannot be read ({}): setting it aside", sqlite_code(&e));
                    replace(path, now, steps, &mut opened)?;
                }
                Err(e) => return Err(not_now(&e)),
            }
        }
        let mut conn = open_rw(path)?;
        if existed && opened.set_aside.is_none() && !was_clean(&conn) {
            opened.quick_checked = true;
            if !quick_check_passes(&conn).map_err(|e| not_now(&e))? {
                drop(conn);
                eprintln!("state.db failed its integrity check after an unclean end: setting it aside");
                replace(path, now, steps, &mut opened)?;
                conn = open_rw(path)?;
            }
        }
        let creating = user_version(&conn)? == 0 && table_count(&conn)? == 0;
        apply_pragmas(&conn, creating)?;
        opened.migrated_from = migrate(&mut conn, steps)?.or(opened.migrated_from);
        opened.version = user_version(&conn)?;
        opened.created = creating || opened.set_aside.is_some();
        conn.execute("DELETE FROM settings WHERE key = ?1", [CLEAN]).context("clear the clean-shutdown mark")?;
        // Project binders (their plan, Task 1): the first open after migration 0007 fills them from
        // the projects, once. A failure leaves its mark for the next open, and this one goes on.
        if let Err(e) = crate::binders::store::fill_pending(&mut conn, now) {
            eprintln!("state.db: could not fill the binders from the projects: {e:#}");
        }
        let has_keys = conn.query_row("SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'keys'", [], |r| r.get::<_, u32>(0))? == 1;
        let keys = if has_keys { Some(Keys::load(&conn, wrap)?) } else { None };
        Ok((Db { conn, path: path.to_path_buf(), read_only: false, clock, keys }, opened))
    }

    /// The connection, for the state's own modules (and tests). Only the state thread has one.
    pub fn conn(&mut self) -> &mut Connection {
        &mut self.conn
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Opened read-only (a newer file: see the module docs).
    pub fn read_only(&self) -> bool {
        self.read_only
    }

    /// Now, in Unix ms, by this database's clock (injected in tests).
    pub fn now_ms(&self) -> i64 {
        (self.clock)()
    }

    /// What wraps keys (`None`: a read-only file): the key store's too (`state::secrets`).
    pub fn wrap(&self) -> Option<Arc<dyn Wrap>> {
        self.keys.as_ref().map(|k| Arc::clone(k.wrap()))
    }

    /// The day keys (`None`: a read-only file).
    pub fn keys(&self) -> Option<&Keys> {
        self.keys.as_ref()
    }

    pub(crate) fn keys_mut(&mut self) -> Option<&mut Keys> {
        self.keys.as_mut()
    }

    /// The connection and the keys at once (a key made inside a transaction).
    pub(crate) fn conn_and_keys(&mut self) -> (&Connection, Option<&mut Keys>) {
        (&self.conn, self.keys.as_mut())
    }

    /// Seals `plain` as a record of `kind` and `format` for the session `session_uuid`, under
    /// today's key (made, wrapped and stored if this is the day's first seal).
    pub fn seal(&mut self, kind: Kind, format: u32, session_uuid: &str, plain: &[u8]) -> Result<Sealed> {
        // Live tabs' keys never reach a sealed record (AP11: a title, a command line, a brief, a
        // label; screens and frames are masked before they are compressed).
        let plain = super::redact::global().scrub(plain);
        let plain = &plain[..];
        let now = self.now_ms();
        let day = keys::local_day(now);
        let keys = self.keys.as_mut().ok_or_else(|| anyhow!("state.db is read-only: nothing is sealed"))?;
        let (id, key) = keys.today(&self.conn, &day, now)?;
        seal::seal(key, id, kind, format, session_uuid, plain)
    }

    /// Opens a record sealed by [`Self::seal`] as the same kind, format and session.
    pub fn open_sealed(&self, sealed: &Sealed, kind: Kind, format: u32, session_uuid: &str) -> Result<Vec<u8>, OpenError> {
        let key = self.keys.as_ref().ok_or(OpenError::Unreadable)?.get(sealed.key_id)?;
        seal::open(key, sealed, kind, format, session_uuid)
    }

    /// A graceful stop: marks the file as cleanly closed (the next open skips `quick_check`) and
    /// checkpoints the WAL into the file, truncating it. Nothing for a read-only file.
    pub fn mark_clean(&mut self) -> Result<()> {
        if self.read_only {
            return Ok(());
        }
        self.conn
            .execute("INSERT INTO settings (key, value) VALUES (?1, '1') ON CONFLICT(key) DO UPDATE SET value = excluded.value", [CLEAN])
            .context("mark state.db clean")?;
        self.conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(())).context("checkpoint state.db")?;
        Ok(())
    }
}

/// Whether `e` says the file is damaged (not a database, or corrupt), the only failures that set
/// it aside. Busy, locked, I/O errors and the like are about now, not the file.
fn is_damage(e: &rusqlite::Error) -> bool {
    matches!(e.sqlite_error_code(), Some(rusqlite::ErrorCode::NotADatabase | rusqlite::ErrorCode::DatabaseCorrupt))
}

/// The open's error for a failure that is not damage: the file is kept as it is, and this run saves
/// nothing.
fn not_now(e: &rusqlite::Error) -> anyhow::Error {
    anyhow!("state.db cannot be opened now ({}): it is kept as it is, and nothing is saved this run", sqlite_code(e))
}

/// SQLite's error code name, for the log: never a message that could hold data.
fn sqlite_code(e: &rusqlite::Error) -> String {
    match e.sqlite_error_code() {
        Some(code) => format!("{code:?}"),
        None => "error".into(),
    }
}

/// The name of the file that is to take a damaged one's place, while it is made.
const NEW: &str = ".new";

/// A new file in the place of the damaged one at `path`, with what can still be read of it, at the
/// newest schema version. It is made whole beside it first; then the damaged one is set aside, and the
/// new one takes its name. So as long as a file is at `path`, a new one beside it is not finished, or not
/// known to be: it is started over. Once none is, the new one is whole ([`finish_replacing`]).
fn replace(path: &Path, now: i64, steps: &[&str], opened: &mut Opened) -> Result<()> {
    let new = with_suffix(path, NEW);
    remove_new(path)?;
    let mut conn = open_rw(&new)?;
    // One file, on the disk at each commit: nothing beside it is needed when it is renamed.
    conn.execute_batch("PRAGMA auto_vacuum = INCREMENTAL; PRAGMA journal_mode = DELETE; PRAGMA synchronous = FULL; PRAGMA foreign_keys = ON; PRAGMA secure_delete = ON; PRAGMA temp_store = MEMORY;")?;
    // Read at the damaged file's own schema version.
    if let Some(v) = super::salvage::version(path).filter(|v| (1..=steps.len() as u32).contains(v)) {
        migrate(&mut conn, &steps[..v as usize])?;
        match super::salvage::take(path, &mut conn) {
            Ok(n) => {
                opened.salvaged = n;
                eprintln!("state.db: {n} sessions were read from the damaged file");
            }
            // The new file's trouble, not the damaged one's: tried again at the next start.
            Err(e) if e.downcast_ref::<rusqlite::Error>().is_some_and(no_room) => return Err(e.context("write what the damaged state.db still holds")),
            Err(e) => eprintln!("state.db: nothing could be read from the damaged file: {e:#}"),
        }
    }
    opened.migrated_from = migrate(&mut conn, steps)?;
    conn.close().map_err(|(_, e)| e).context("close the new state.db")?;
    opened.set_aside = Some(set_aside(path, now)?);
    std::fs::rename(&new, path).context("put the new state.db in place")
}

/// [`replace`], if it was cut short once the damaged file was moved. Whatever else is left of one goes.
fn finish_replacing(path: &Path, opened: &mut Opened) -> Result<()> {
    let new = with_suffix(path, NEW);
    if path.exists() || !new.exists() {
        // Tried again when it is needed.
        let _ = remove_new(path);
        return Ok(());
    }
    // Only what is known of the file itself makes it no good. Trouble opening or reading it now (another
    // program holds it, the disk) says nothing of it: it holds the user's tabs, so it stays for the next
    // start (found 2026-12-29).
    let looked = Connection::open_with_flags(&new, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX)
        .and_then(|c| Ok(c.query_row("PRAGMA user_version", [], |r| r.get::<_, u32>(0))? > 0 && quick_check_passes(&c)?));
    let whole = match looked {
        Ok(whole) => whole,
        Err(e) if is_damage(&e) => false,
        Err(e) => return Err(not_now(&e)),
    };
    if !whole {
        return remove_new(path);
    }
    // The damaged file's own WAL, not moved yet, never stays beside the new one.
    let aside = newest_set_aside(path);
    for suffix in ["-wal", "-shm"] {
        let left = with_suffix(path, suffix);
        if left.exists() && !aside.as_ref().map(|a| with_suffix(a, suffix)).is_some_and(|to| !to.exists() && std::fs::rename(&left, to).is_ok()) {
            std::fs::remove_file(&left).with_context(|| format!("take away {}", left.display()))?;
        }
    }
    std::fs::rename(&new, path).context("put the new state.db in place")?;
    eprintln!("state.db: the new file made from a damaged one is in place now");
    opened.set_aside = aside;
    Ok(())
}

/// Takes away a new file that was not finished, with what SQLite keeps beside it.
fn remove_new(path: &Path) -> Result<()> {
    let new = with_suffix(path, NEW);
    for suffix in ["-journal", "-wal", "-shm", ""] {
        let p = with_suffix(&new, suffix);
        match std::fs::remove_file(&p) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e).with_context(|| format!("take away {}", p.display())),
            _ => {}
        }
    }
    Ok(())
}

fn newest_set_aside(path: &Path) -> Option<PathBuf> {
    let at = |e: &std::fs::DirEntry| e.file_name().to_str()?.strip_prefix(&format!("{FILE}.corrupt-"))?.parse::<i64>().ok();
    std::fs::read_dir(path.parent()?).ok()?.flatten().filter_map(|e| Some((at(&e)?, e.path()))).max().map(|(_, p)| p)
}

/// Whether `e` is of a disk that takes no more now.
pub(super) fn no_room(e: &rusqlite::Error) -> bool {
    matches!(e.sqlite_error_code(), Some(rusqlite::ErrorCode::DiskFull | rusqlite::ErrorCode::SystemIoFailure))
}

fn open_rw(path: &Path) -> Result<Connection> {
    Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE | OpenFlags::SQLITE_OPEN_NO_MUTEX)
        .with_context(|| format!("open {}", path.display()))
}

/// The file's schema version, read without changing it.
fn peek_version(path: &Path) -> rusqlite::Result<u32> {
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    conn.query_row("PRAGMA user_version", [], |r| r.get(0))
}

fn user_version(conn: &Connection) -> Result<u32> {
    Ok(conn.query_row("PRAGMA user_version", [], |r| r.get(0))?)
}

fn table_count(conn: &Connection) -> Result<u32> {
    Ok(conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get(0))?)
}

/// Whether the last run marked the file clean. Anything unreadable counts as not.
fn was_clean(conn: &Connection) -> bool {
    conn.query_row("SELECT value FROM settings WHERE key = ?1", [CLEAN], |r| r.get::<_, String>(0)).optional().is_ok_and(|v| v.as_deref() == Some("1"))
}

/// `PRAGMA quick_check` says "ok". A damage error (a page too damaged to read) is a failure; any
/// other error is returned (see [`is_damage`]).
fn quick_check_passes(conn: &Connection) -> rusqlite::Result<bool> {
    match conn.query_row("PRAGMA quick_check", [], |r| r.get::<_, String>(0)) {
        Ok(v) => Ok(v == "ok"),
        Err(e) if is_damage(&e) => Ok(false),
        Err(e) => Err(e),
    }
}

fn apply_pragmas(conn: &Connection, creating: bool) -> Result<()> {
    if creating {
        // Only takes effect before the first table.
        conn.execute_batch("PRAGMA auto_vacuum = INCREMENTAL;")?;
    }
    let mode: String = conn.query_row("PRAGMA journal_mode = WAL", [], |r| r.get(0))?;
    anyhow::ensure!(mode.eq_ignore_ascii_case("wal"), "state.db would not switch to WAL (journal_mode {mode})");
    conn.execute_batch(&format!(
        "PRAGMA synchronous = NORMAL; PRAGMA foreign_keys = ON; PRAGMA secure_delete = ON; PRAGMA temp_store = MEMORY; PRAGMA journal_size_limit = {};",
        policy::JOURNAL_SIZE_LIMIT
    ))?;
    Ok(())
}

/// Applies the steps after the file's version, each in one transaction with its version bump.
/// Returns the version it started from, if any step ran.
pub(crate) fn migrate(conn: &mut Connection, steps: &[&str]) -> Result<Option<u32>> {
    let from = user_version(conn)?;
    if from as usize >= steps.len() {
        return Ok(None);
    }
    for (i, sql) in steps.iter().enumerate().skip(from as usize) {
        let version = i as u32 + 1;
        let tx = conn.transaction()?;
        tx.execute_batch(sql).with_context(|| format!("state.db migration {version}"))?;
        tx.pragma_update(None, "user_version", version)?;
        tx.commit().with_context(|| format!("commit state.db migration {version}"))?;
    }
    Ok(Some(from))
}

/// The name a damaged file set aside at `now` gets.
fn set_aside_name(now: i64) -> String {
    format!("{FILE}.corrupt-{now}")
}

/// Moves `path`, then its `-wal` and `-shm`, to its set-aside name. Returns where the file went. If any
/// move fails, the ones done are undone, so the file is never left without its WAL. Cut short, the file
/// is moved and its WAL is not: [`finish_replacing`] sees to that before another file has its name.
fn set_aside(path: &Path, now: i64) -> Result<PathBuf> {
    let to = path.with_file_name(set_aside_name(now));
    let mut moved: Vec<(PathBuf, PathBuf)> = Vec::new();
    let undo = |moved: &[(PathBuf, PathBuf)]| {
        for (from, to) in moved.iter().rev() {
            let _ = std::fs::rename(to, from);
        }
    };
    for suffix in ["", "-wal", "-shm"] {
        let from = with_suffix(path, suffix);
        if from.exists() {
            let dest = with_suffix(&to, suffix);
            if let Err(e) = std::fs::rename(&from, &dest) {
                undo(&moved);
                return Err(e).with_context(|| format!("set aside {}", from.display()));
            }
            moved.push((from, dest));
        }
    }
    Ok(to)
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}

/// Deletes set-aside files (and their `-wal` and `-shm`) whose contents are older than
/// [`policy::CORRUPT_KEEP`]: their age is from their last write (the rename keeps it), or from the
/// set-aside if that is earlier, so a file that sat damaged for days is not given a fresh period.
/// Only files of exactly that name pattern in `dir`, nothing else, nothing recursive.
fn remove_old_set_aside(dir: &Path, now: i64) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let keep_ms = policy::CORRUPT_KEEP.as_millis() as i64;
    for e in entries.flatten() {
        let name = e.file_name();
        let Some(name) = name.to_str() else { continue };
        let Some(rest) = name.strip_prefix(&format!("{FILE}.corrupt-")) else { continue };
        let stamp = rest.strip_suffix("-wal").or_else(|| rest.strip_suffix("-shm")).unwrap_or(rest);
        let Ok(at) = stamp.parse::<i64>() else { continue };
        let written = e.metadata().ok().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis() as i64);
        let at = written.map_or(at, |w| w.min(at));
        if now - at > keep_ms && e.file_type().is_ok_and(|t| t.is_file()) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T0: i64 = 1_764_000_000_000;

    fn clock_at(ms: i64) -> Clock {
        Arc::new(move || ms)
    }

    fn open(dir: &Path) -> (Db, Opened) {
        Db::open(dir, clock_at(T0)).unwrap()
    }

    fn pragma<T: rusqlite::types::FromSql>(db: &mut Db, name: &str) -> T {
        db.conn().query_row(&format!("PRAGMA {name}"), [], |r| r.get(0)).unwrap()
    }

    fn wal_len(dir: &Path) -> u64 {
        std::fs::metadata(dir.join("state.db-wal")).map(|m| m.len()).unwrap_or(0)
    }

    #[test]
    fn a_new_file_is_at_the_latest_version_with_every_setting() {
        let dir = tempfile::tempdir().unwrap();
        let (mut db, opened) = open(dir.path());
        assert_eq!(opened, Opened { created: true, version: LATEST, migrated_from: Some(0), ..Opened::default() });
        // 2: the timeline; 3: the review marks; 4: the plan versions (0005); 5: the usage counts (0006);
        // 6: the project binders (0007); 7: the launch profiles (0008); 8: the key store (0009);
        // 9: push channels (0010); 10: the Remote Control link (0011); 11: starts from the phone (0012);
        // 12: playbooks and their runs (0013); 13: project models and the approved settings writes (0014).; 14: the phone's keys and paired devices (0015); 15: the settings writes' undo (0016);
        // 16: the phone's push subscriptions and VAPID key (0017); 17: the approved agent files (0018);
        // 18: the settings write on an agent files write's Approve (0019); 19: the Chief of Staff (0020);
        // 20: a lead worktree's agent files write on the same Approve (0021); 21: the routing ledger (0022); 22: the goals read (0023);
        // 23: change requests and mockups (0024); 24: shell profiles' command (0025).
        // 25: ACP sessions (0026).
        // 26: New project's creates (0027).
        // 27: missions (0028).
        // 28: what phones did (0029).
        assert_eq!(LATEST, 28);
        assert_eq!(pragma::<u32>(&mut db, "user_version"), 28);
        assert_eq!(pragma::<String>(&mut db, "journal_mode"), "wal");
        assert_eq!(pragma::<i64>(&mut db, "secure_delete"), 1, "deleted rows must be zeroed");
        assert_eq!(pragma::<i64>(&mut db, "auto_vacuum"), 2, "incremental");
        assert_eq!(pragma::<i64>(&mut db, "synchronous"), 1, "normal");
        assert_eq!(pragma::<i64>(&mut db, "foreign_keys"), 1);
        assert_eq!(pragma::<i64>(&mut db, "temp_store"), 2, "memory");
        assert_eq!(pragma::<i64>(&mut db, "journal_size_limit"), 8 << 20);
        let tables: Vec<String> =
            db.conn().prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name").unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
        // sqlite_sequence: SQLite's own, for keys' AUTOINCREMENT (a key id is never reused).
        assert_eq!(tables, ["acp_sessions", "agent_file_entries", "agent_file_writes", "agent_links", "binder_roots", "binders", "capture_origins", "captures", "claude_setting_writes", "cos_folders", "cos_goals", "cos_offers", "cos_runs", "inbox", "keys", "layouts", "look_history", "missions", "phone_devices", "phone_keys", "phone_log", "phone_push", "phone_starts", "phone_vapid", "plan_versions", "playbooks", "profiles", "project_creates", "project_models", "project_profiles", "projects", "push_channels", "reviews", "routing_ledger", "runs", "secrets", "sessions", "settings", "snapshots", "spec_revs", "sqlite_sequence", "tabs", "timeline_frames", "timeline_git", "usage_buckets", "usage_events", "usage_files", "usage_kaava", "windows"]);
    }

    #[test]
    fn a_second_open_migrates_nothing_and_keeps_what_was_written() {
        let dir = tempfile::tempdir().unwrap();
        let (mut db, _) = open(dir.path());
        db.conn().execute("INSERT INTO settings (key, value) VALUES ('theme', 'dark')", []).unwrap();
        drop(db);
        let (mut db, opened) = open(dir.path());
        assert_eq!(opened, Opened { version: LATEST, quick_checked: true, ..Opened::default() });
        let theme: String = db.conn().query_row("SELECT value FROM settings WHERE key = 'theme'", [], |r| r.get(0)).unwrap();
        assert_eq!(theme, "dark");
        // The settings are applied at every open, not only at creation.
        assert_eq!(pragma::<i64>(&mut db, "secure_delete"), 1);
        assert_eq!(pragma::<i64>(&mut db, "journal_size_limit"), 8 << 20);
    }

    #[test]
    fn a_file_newer_than_the_code_opens_read_only_and_is_left_as_it_was() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        {
            let c = Connection::open(&path).unwrap();
            c.execute_batch("PRAGMA user_version = 99; CREATE TABLE future (x); INSERT INTO future VALUES (1);").unwrap();
        }
        let before = std::fs::read(&path).unwrap();
        let (mut db, opened) = open(dir.path());
        assert_eq!(opened, Opened { version: 99, read_only: true, ..Opened::default() });
        assert!(db.read_only());
        assert!(db.conn().execute("INSERT INTO future VALUES (2)", []).is_err(), "a write to a newer file");
        assert!(db.mark_clean().is_ok(), "a graceful stop writes nothing to it");
        drop(db);
        assert_eq!(std::fs::read(&path).unwrap(), before, "the newer file was changed");
        assert!(!dir.path().join("state.db-wal").exists());
    }

    /// A file with `filler`'s 4th leaf page overwritten, as a crash mid-write on a bad disk could
    /// leave it. `clean`: the run before ended gracefully.
    fn damaged(dir: &Path, clean: bool) {
        let (mut db, _) = open(dir);
        db.conn().execute_batch("CREATE TABLE filler (x BLOB); WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 300) INSERT INTO filler SELECT randomblob(2000) FROM n;").unwrap();
        let page: i64 = db.conn().query_row("SELECT pageno FROM dbstat WHERE name = 'filler' AND pagetype = 'leaf' ORDER BY pageno LIMIT 1 OFFSET 3", [], |r| r.get(0)).unwrap();
        let size: i64 = pragma(&mut db, "page_size");
        if clean {
            db.mark_clean().unwrap();
        }
        drop(db); // closing checkpoints the WAL into the file
        let path = dir.join(FILE);
        let mut bytes = std::fs::read(&path).unwrap();
        let at = ((page - 1) * size) as usize;
        bytes[at..at + size as usize].fill(0xa5);
        std::fs::write(&path, bytes).unwrap();
    }

    #[test]
    fn a_damaged_file_after_an_unclean_end_is_set_aside_and_replaced() {
        let dir = tempfile::tempdir().unwrap();
        damaged(dir.path(), false);
        let damaged_bytes = std::fs::read(dir.path().join(FILE)).unwrap();
        let (mut db, opened) = Db::open(dir.path(), clock_at(T0 + 5)).unwrap();
        assert!(opened.quick_checked);
        assert!(opened.created, "{opened:?}");
        let aside = opened.set_aside.clone().expect("set aside");
        assert_eq!(aside, dir.path().join(format!("state.db.corrupt-{}", T0 + 5)));
        assert_eq!(std::fs::read(&aside).unwrap(), damaged_bytes, "the damaged file is kept as it was");
        assert_eq!(pragma::<u32>(&mut db, "user_version"), LATEST);
        let filler: u32 = db.conn().query_row("SELECT count(*) FROM sqlite_master WHERE name = 'filler'", [], |r| r.get(0)).unwrap();
        assert_eq!(filler, 0, "the new file starts empty");
        assert_eq!(pragma::<String>(&mut db, "quick_check"), "ok");
    }

    /// One bad page (a saved screen's, or the sessions' own) used to lose every tab with it.
    #[test]
    fn a_damaged_file_gives_back_its_tabs_and_layout() {
        use super::super::records;
        let uuid = |n: usize| format!("0b6f2c1e-8d1a-4c3e-9f00-{n:012}");
        for hurt in ["snapshots", "sessions"] {
            let dir = tempfile::tempdir().unwrap();
            let (mut db, _) = open(dir.path());
            let tabs: Vec<_> = (0..60).map(|n| kaava_ipc::TabRecord { position: n as u32, session_key: uuid(n), project: Some(format!(r"C:\p{}", n % 3)) }).collect();
            for n in 0..60 {
                let new = records::NewSession { uuid: uuid(n), run_id: "r".into(), program: kaava_ipc::Program::Shell, cwd: format!(r"C:\p{}\{}", n % 3, "x".repeat(300)), cols: 80, rows: 24, cmdline: "x".into() };
                records::session_spawned(&mut db, &new).unwrap();
                let noise: Vec<u8> = (0..9000u32).map(|i| (i.wrapping_mul(2654435761).wrapping_add(n as u32) >> 11) as u8 % 95 + 32).collect();
                let snap = super::super::snapshots::Snapshot { stream: noise, cols: 80, rows: 24, stream_offset: 14, kitty_flags: 0, alt_screen: false, width_table: 1 };
                super::super::snapshots::store(&mut db, &uuid(n), &snap).unwrap();
            }
            let layout = serde_json::json!({ "v": 1, "projects": ["C:\\p0", "C:\\p1"] });
            records::save_layout(&mut db, "native", &tabs, &layout).unwrap();
            records::set_setting(&mut db, "restore_mode", "tabs").unwrap();
            let (page, size): (i64, i64) = (db.conn().query_row("SELECT pageno FROM dbstat WHERE name = ?1 AND pagetype = 'leaf' ORDER BY pageno LIMIT 1 OFFSET 2", [hurt], |r| r.get(0)).unwrap(), pragma(&mut db, "page_size"));
            drop(db);
            let path = dir.path().join(FILE);
            let mut bytes = std::fs::read(&path).unwrap();
            let at = ((page - 1) * size) as usize;
            bytes[at..at + size as usize].fill(0xa5);
            std::fs::write(&path, &bytes).unwrap();

            let (mut db, opened) = open(dir.path());
            assert!(opened.set_aside.is_some() && opened.created, "{hurt}: {opened:?}");
            assert_eq!(std::fs::read(opened.set_aside.as_ref().unwrap()).unwrap(), bytes, "the damaged file is only read");
            let st = records::load_state(&mut db, "native").unwrap();
            assert_eq!(st.layout, Some(layout), "{hurt}");
            assert_eq!(st.restore_mode, kaava_ipc::RestoreMode::Tabs);
            assert_eq!(st.tabs.len(), opened.salvaged);
            // Of the sessions, all but the bad page's.
            assert!(if hurt == "sessions" { (40..60).contains(&st.tabs.len()) } else { st.tabs.len() == 60 }, "{hurt}: {}", st.tabs.len());
            assert!(st.tabs.iter().all(|t| t.project.is_some()));
            records::settle_at_open(&mut db).unwrap();
            let back = records::restorable(&mut db).unwrap();
            assert_eq!(back.len(), st.tabs.len());
            // Their screens open, under their own keys.
            let screens = back.iter().filter(|r| matches!(super::super::snapshots::load(&mut db, &r.uuid), Ok(Some(_)))).count();
            assert!(screens > 40, "{hurt}: {screens}");
            assert_eq!(pragma::<String>(&mut db, "integrity_check"), "ok");
            assert_eq!(db.conn().prepare("PRAGMA foreign_key_check").unwrap().query_map([], |_| Ok(())).unwrap().count(), 0);
        }
    }

    /// Three tabs and a layout in a file with one bad page of something else. Its bytes.
    fn damaged_with_tabs(dir: &Path) -> Vec<u8> {
        use super::super::records;
        let (mut db, _) = open(dir);
        let uuid = |n: u32| format!("0b6f2c1e-8d1a-4c3e-9f00-{n:012}");
        for n in 0..3 {
            let new = records::NewSession { uuid: uuid(n), run_id: "r".into(), program: kaava_ipc::Program::Shell, cwd: r"C:\p".into(), cols: 80, rows: 24, cmdline: "x".into() };
            records::session_spawned(&mut db, &new).unwrap();
        }
        let tabs: Vec<_> = (0..3).map(|n| kaava_ipc::TabRecord { position: n, session_key: uuid(n), project: None }).collect();
        records::save_layout(&mut db, "native", &tabs, &serde_json::json!({ "v": 1 })).unwrap();
        drop(db);
        damaged(dir, false);
        std::fs::read(dir.join(FILE)).unwrap()
    }

    fn tabs(db: &mut Db) -> usize {
        super::super::records::load_state(db, "native").unwrap().tabs.len()
    }

    /// 2026-12-28, must fail: the damaged file was set aside before the new one held what it gave back: a
    /// supervisor killed between the two started with nothing, for good. Here at each point it can be.
    #[test]
    fn a_rescue_cut_short_anywhere_is_finished_at_the_next_start() {
        let from = tempfile::tempdir().unwrap();
        let bytes = damaged_with_tabs(from.path());
        // The file it makes, finished, as it is before it takes the other's place.
        let done = {
            std::fs::write(from.path().join(FILE), &bytes).unwrap();
            let (mut db, _) = open(from.path());
            db.conn().query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(())).unwrap();
            drop(db);
            std::fs::read(from.path().join(FILE)).unwrap()
        };
        let (new, aside) = (format!("{FILE}.new"), set_aside_name(T0 - 5));
        let at = |files: &[(&str, &[u8])]| {
            let dir = tempfile::tempdir().unwrap();
            for (n, b) in files {
                std::fs::write(dir.path().join(n), b).unwrap();
            }
            let (mut db, opened) = open(dir.path());
            assert_eq!(tabs(&mut db), 3, "{:?}", files.iter().map(|f| f.0).collect::<Vec<_>>());
            assert_eq!(pragma::<String>(&mut db, "integrity_check"), "ok");
            assert!(opened.created && opened.set_aside.as_ref().is_some_and(|p| std::fs::read(p).unwrap() == bytes), "{opened:?}");
            drop(db);
            let left: Vec<String> = std::fs::read_dir(dir.path()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.contains(".new")).collect();
            assert!(left.is_empty(), "{left:?}");
            let (mut db, opened) = open(dir.path());
            assert_eq!((tabs(&mut db), opened.set_aside, opened.created), (3, None, false), "and it is over");
        };
        // While it is made: whatever is there of it is started over.
        at(&[(FILE, &bytes)]);
        at(&[(FILE, &bytes), (&new, &done[..5000]), (&format!("{new}-journal"), b"half"), (&format!("{new}-wal"), b"half")]);
        at(&[(FILE, &bytes), (&new, &done)]);
        // The damaged file moved, its WAL not yet; then that too.
        at(&[(&aside, &bytes), (&format!("{FILE}-wal"), b"the damaged file's"), (&new, &done)]);
        at(&[(&aside, &bytes), (&new, &done)]);
    }

    /// A new file that can't be made or put in place leaves the damaged one where it is, for the next start.
    #[test]
    fn a_rescue_that_cannot_be_finished_now_keeps_the_file() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = tempfile::tempdir().unwrap();
        let bytes = damaged_with_tabs(dir.path());
        let path = dir.path().join(FILE);
        std::fs::create_dir(dir.path().join(format!("{FILE}.new"))).unwrap();
        assert!(Db::open(dir.path(), clock_at(T0)).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        std::fs::remove_dir(dir.path().join(format!("{FILE}.new"))).unwrap();
        // Held by another program: readable, not movable.
        let held = std::fs::OpenOptions::new().read(true).share_mode(1 | 2).open(&path).unwrap();
        assert!(Db::open(dir.path(), clock_at(T0)).is_err());
        drop(held);
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        assert_eq!(tabs(&mut open(dir.path()).0), 3);
    }

    /// 2026-12-29, must fail: the new file, whole, held by another program at the next start (a virus scan),
    /// counted as not whole and was deleted, and every tab with it.
    #[test]
    fn a_finished_rescue_that_cannot_be_opened_now_is_kept() {
        use std::os::windows::fs::OpenOptionsExt;
        let from = tempfile::tempdir().unwrap();
        let bytes = damaged_with_tabs(from.path());
        std::fs::write(from.path().join(FILE), &bytes).unwrap();
        let (mut db, _) = open(from.path());
        db.conn().query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(())).unwrap();
        drop(db);
        let dir = tempfile::tempdir().unwrap();
        let new = dir.path().join(format!("{FILE}.new"));
        std::fs::copy(from.path().join(FILE), &new).unwrap();
        std::fs::write(dir.path().join(set_aside_name(T0 - 5)), &bytes).unwrap();
        // Closed to every reader, but free to be deleted.
        let held = std::fs::OpenOptions::new().read(true).share_mode(4).open(&new).unwrap();
        assert!(Db::open(dir.path(), clock_at(T0)).is_err());
        drop(held);
        assert!(new.exists() && !dir.path().join(FILE).exists());
        assert_eq!(tabs(&mut open(dir.path()).0), 3);
        // One that is no database goes, as before.
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(format!("{FILE}.new")), vec![7u8; 8192]).unwrap();
        assert_eq!(tabs(&mut open(dir.path()).0), 0);
        assert!(!dir.path().join(format!("{FILE}.new")).exists());
    }

    /// 2026-12-28, must fail: one value of the wrong kind in what was read of a damaged file, and the new
    /// one opened at no start (a key's), or gave back no tabs (a window's size, a tab's place).
    #[test]
    fn no_value_of_the_wrong_kind_comes_out_of_a_damaged_file() {
        for bad in [
            "UPDATE keys SET day = x'00'",
            "UPDATE keys SET wrapped = 'text'",
            "UPDATE tabs SET position = -1 WHERE position = 2",
            "UPDATE tabs SET position = 4294967296 WHERE position = 2",
            "UPDATE tabs SET position = 2.5 WHERE position = 2",
            "UPDATE tabs SET client = x'00' WHERE position = 2",
            "UPDATE settings SET value = x'00'",
            "UPDATE settings SET key = x'00' WHERE key = 'theme'",
            "UPDATE projects SET path = x'00'",
            "UPDATE layouts SET json = x'00'",
            "UPDATE layouts SET json = 'not json'",
            "UPDATE windows SET monitor = x'00'",
            "UPDATE windows SET x = 'left'",
            "UPDATE windows SET y = 99999999999",
            "UPDATE windows SET width = -1",
            "UPDATE windows SET height = 1.5",
            "UPDATE windows SET dpi = x'00'",
            "UPDATE windows SET maximized = 'yes'",
            "UPDATE sessions SET cwd = x'00', exit_code = 'x', last_saved_at = 1.5 WHERE uuid LIKE '%2'",
            "UPDATE sessions SET cols = 'wide' WHERE uuid LIKE '%2'",
        ] {
            let dir = tempfile::tempdir().unwrap();
            damaged_with_tabs(dir.path());
            let path = dir.path().join(FILE);
            {
                let c = Connection::open(&path).unwrap();
                c.execute_batch(
                    "INSERT INTO settings (key, value) VALUES ('theme', 'dark');
                     INSERT INTO windows (client, monitor, x, y, width, height, dpi, updated_at) VALUES ('native', 'm', 1, 2, 3, 4, 96, 0);
                     INSERT INTO projects (path, created_at) VALUES ('C:/q', 0); UPDATE tabs SET project_id = (SELECT max(id) FROM projects);",
                )
                .unwrap();
                assert!(c.execute(bad, []).unwrap() > 0, "{bad}");
            }
            let (mut db, opened) = Db::open(dir.path(), clock_at(T0)).unwrap_or_else(|e| panic!("{bad}: {e:#}"));
            assert!(opened.set_aside.is_some(), "{bad}");
            let st = super::super::records::load_state(&mut db, "native").unwrap_or_else(|e| panic!("{bad}: {e:#}"));
            let gone = ["tabs", "sessions SET cols"].iter().any(|t| bad.contains(&format!("UPDATE {t}")));
            assert_eq!(st.tabs.len(), if gone { 2 } else { 3 }, "{bad}");
            assert_eq!(st.window.is_some(), !bad.contains("windows") || bad.contains("monitor"), "{bad}");
            super::super::records::settle_at_open(&mut db).unwrap();
            assert_eq!(super::super::records::restorable(&mut db).unwrap_or_else(|e| panic!("{bad}: {e:#}")).len(), st.tabs.len(), "{bad}");
            db.seal(Kind::Title, 1, "s", b"t").unwrap_or_else(|e| panic!("{bad}: {e:#}"));
            drop(db);
            open(dir.path());
        }
    }

    #[test]
    fn a_clean_end_skips_the_check() {
        let dir = tempfile::tempdir().unwrap();
        damaged(dir.path(), true);
        let (mut db, opened) = open(dir.path());
        assert_eq!(opened, Opened { version: LATEST, ..Opened::default() }, "quick_check ran after a clean end");
        let filler: u32 = db.conn().query_row("SELECT count(*) FROM sqlite_master WHERE name = 'filler'", [], |r| r.get(0)).unwrap();
        assert_eq!(filler, 1, "the file was kept");
        drop(db);
        // The mark is cleared at open: the next open, after this unclean end, checks (and finds the damage).
        let (_, opened) = open(dir.path());
        assert!(opened.quick_checked && opened.set_aside.is_some(), "{opened:?}");
    }

    #[test]
    fn a_file_that_is_not_a_database_is_set_aside() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(FILE), b"this is not an SQLite file, but long enough to have a header").unwrap();
        let (_, opened) = open(dir.path());
        assert!(opened.created && opened.set_aside.is_some(), "{opened:?}");
    }

    /// Review fix 3: a failure that is not damage (here SQLite's busy: another connection holds
    /// the file's write lock) sets nothing aside: the open fails and says so, and the file stays.
    #[test]
    fn a_busy_file_is_not_set_aside() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        let holder = Connection::open(&path).unwrap();
        holder.execute_batch("CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL); INSERT INTO settings VALUES ('theme', 'dark');").unwrap();
        holder.execute_batch("BEGIN EXCLUSIVE; INSERT INTO settings VALUES ('ambient', 'on');").unwrap();
        let err = Db::open(dir.path(), clock_at(T0)).err().expect("opened through another connection's exclusive lock");
        assert!(format!("{err:#}").contains("kept as it is"), "{err:#}");
        let aside: Vec<String> = std::fs::read_dir(dir.path()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.contains("corrupt")).collect();
        assert_eq!(aside, Vec::<String>::new(), "a busy file was set aside");
        holder.execute_batch("COMMIT;").unwrap();
        let theme: String = holder.query_row("SELECT value FROM settings WHERE key = 'theme'", [], |r| r.get(0)).unwrap();
        assert_eq!(theme, "dark");
    }

    #[test]
    fn only_damage_sets_a_file_aside() {
        let err = |code| rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(code), None);
        for code in [rusqlite::ffi::SQLITE_NOTADB, rusqlite::ffi::SQLITE_CORRUPT] {
            assert!(is_damage(&err(code)), "{code}");
        }
        for code in [rusqlite::ffi::SQLITE_BUSY, rusqlite::ffi::SQLITE_LOCKED, rusqlite::ffi::SQLITE_IOERR, rusqlite::ffi::SQLITE_CANTOPEN, rusqlite::ffi::SQLITE_FULL, rusqlite::ffi::SQLITE_PERM] {
            assert!(!is_damage(&err(code)), "{code}");
        }
    }

    /// A set-aside that cannot move the main file (it is held open) undoes the moves of its `-wal`
    /// and `-shm`: the file is never left without its WAL.
    #[test]
    fn a_set_aside_that_fails_part_way_is_undone() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        std::fs::write(&path, b"main").unwrap();
        std::fs::write(with_suffix(&path, "-wal"), b"wal").unwrap();
        std::fs::write(with_suffix(&path, "-shm"), b"shm").unwrap();
        // Held without FILE_SHARE_DELETE: it cannot be renamed while this is open.
        const FILE_SHARE_READ: u32 = 1;
        let held = std::fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(&path).unwrap();
        assert!(set_aside(&path, T0).is_err());
        assert!(!with_suffix(&dir.path().join(set_aside_name(T0)), "").exists());
        drop(held);
        // The same when it is the WAL that can't be moved.
        let held = std::fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(with_suffix(&path, "-wal")).unwrap();
        assert!(set_aside(&path, T0).is_err());
        drop(held);
        for (suffix, bytes) in [("", &b"main"[..]), ("-wal", b"wal"), ("-shm", b"shm")] {
            assert_eq!(std::fs::read(with_suffix(&path, suffix)).unwrap(), bytes, "state.db{suffix} was left moved");
            assert!(!with_suffix(&dir.path().join(set_aside_name(T0)), suffix).exists());
        }
    }

    /// Review fix 6: a set-aside file's age counts from its last write, so one set aside today
    /// whose contents were written 8 days ago goes now.
    #[test]
    fn a_set_aside_files_age_is_its_contents_age() {
        let dir = tempfile::tempdir().unwrap();
        let keep = policy::CORRUPT_KEEP.as_millis() as i64;
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
        let fresh = dir.path().join(format!("state.db.corrupt-{now}"));
        let old_contents = dir.path().join(format!("state.db.corrupt-{}", now - 1));
        let recent_contents = dir.path().join(format!("state.db.corrupt-{}", now - 2));
        for p in [&fresh, &old_contents, &recent_contents] {
            std::fs::write(p, b"x").unwrap();
        }
        let at = |ms: i64| std::time::UNIX_EPOCH + std::time::Duration::from_millis(ms as u64);
        std::fs::File::options().write(true).open(&old_contents).unwrap().set_modified(at(now - keep - 1000)).unwrap();
        std::fs::File::options().write(true).open(&recent_contents).unwrap().set_modified(at(now - keep + 60_000)).unwrap();
        remove_old_set_aside(dir.path(), now);
        assert_eq!([fresh.exists(), old_contents.exists(), recent_contents.exists()], [true, false, true]);
    }

    #[test]
    fn set_aside_files_are_deleted_after_their_time_and_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let keep = policy::CORRUPT_KEEP.as_millis() as i64;
        let old = T0 - keep - 1;
        let edge = T0 - keep; // exactly the period: kept
        let names = [
            format!("state.db.corrupt-{old}"),
            format!("state.db.corrupt-{old}-wal"),
            format!("state.db.corrupt-{old}-shm"),
            format!("state.db.corrupt-{edge}"),
            format!("state.db.corrupt-{}", T0 - 1),
            format!("other.corrupt-{old}"),
            format!("state.db.corrupt-{old}.txt"),
        ];
        for n in &names {
            std::fs::write(dir.path().join(n), b"x").unwrap();
        }
        let _ = open(dir.path());
        let left: Vec<bool> = names.iter().map(|n| dir.path().join(n).exists()).collect();
        assert_eq!(left, [false, false, false, true, true, true, true]);
    }

    #[test]
    fn the_wal_is_cut_back_to_its_limit_after_a_checkpoint() {
        let dir = tempfile::tempdir().unwrap();
        let (mut db, _) = open(dir.path());
        db.conn().execute_batch("CREATE TABLE big (x BLOB); WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 20) INSERT INTO big SELECT randomblob(1000000) FROM n;").unwrap();
        assert!(wal_len(dir.path()) > 20_000_000, "the 20 MB transaction is in the WAL: {}", wal_len(dir.path()));
        db.conn().query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |_| Ok(())).unwrap();
        // The next write starts the WAL over, and its commit cuts the file back.
        db.conn().execute("INSERT INTO settings (key, value) VALUES ('theme', 'light')", []).unwrap();
        let len = wal_len(dir.path());
        assert!(len <= 8 << 20, "WAL {len} bytes after a checkpoint");
    }

    #[test]
    fn a_failed_migration_leaves_the_file_at_the_version_before_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        let steps = ["CREATE TABLE one (x);", "CREATE TABLE half (x); INSERT INTO no_such_table VALUES (1);"];
        let err = Db::open_path(&path, clock_at(T0), Arc::new(Dpapi), &steps).err().expect("the second step fails");
        assert!(format!("{err:#}").contains("migration 2"), "{err:#}");
        let c = Connection::open(&path).unwrap();
        assert_eq!(c.query_row("PRAGMA user_version", [], |r| r.get::<_, u32>(0)).unwrap(), 1, "step 1 committed, step 2 not");
        let tables: Vec<String> = c.prepare("SELECT name FROM sqlite_master ORDER BY name").unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
        assert_eq!(tables, ["one"], "half of step 2 was kept");
        drop(c);
        // A fixed step 2 runs from version 1 on the next open.
        let steps = ["CREATE TABLE one (x);", "CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);"];
        let (_, opened) = Db::open_path(&path, clock_at(T0), Arc::new(Dpapi), &steps).unwrap();
        assert_eq!((opened.migrated_from, opened.version), (Some(1), 2));
    }

    #[test]
    fn a_graceful_stop_marks_the_file_and_an_open_clears_the_mark() {
        let dir = tempfile::tempdir().unwrap();
        let mark = |db: &mut Db| db.conn().query_row("SELECT value FROM settings WHERE key = 'clean_shutdown'", [], |r| r.get::<_, String>(0)).optional().unwrap();
        let (mut db, _) = open(dir.path());
        assert_eq!(mark(&mut db), None);
        db.mark_clean().unwrap();
        assert_eq!(mark(&mut db).as_deref(), Some("1"));
        assert_eq!(wal_len(dir.path()), 0, "the WAL is truncated at a graceful stop");
        drop(db);
        let (mut db, opened) = open(dir.path());
        assert!(!opened.quick_checked);
        assert_eq!(mark(&mut db), None, "the mark outlived the open");
    }

    /// The guard runs before anything is opened. Proven on a stand-in for `%LOCALAPPDATA%`
    /// (guard.rs, tests/state_guard.rs): a test never opens the real folder, even to check it is
    /// refused.
    #[test]
    fn open_refuses_a_network_folder_before_touching_it() {
        let dir = tempfile::tempdir().unwrap();
        let local = dir.path().to_string_lossy().into_owned();
        let (drive, rest) = local.split_once(r":\").expect("a drive-letter temp folder");
        let net = PathBuf::from(format!(r"\\localhost\{}$\{rest}", drive.to_lowercase()));
        let err = Db::open(&net, clock_at(T0)).err().expect("refused");
        assert!(err.to_string().contains("local disk"), "{err}");
    }
}
