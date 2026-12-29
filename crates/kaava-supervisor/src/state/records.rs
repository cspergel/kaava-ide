//! The rows `state.db` keeps of sessions, tabs, windows, layouts, projects and settings (Phase 1
//! plan, Task 4). Every function here runs on the state thread, given the [`Db`].
//!
//! - **A session's row** is written at spawn (`live`, with its program, folder, size, run id,
//!   sealed command line, and `save_screen` from its project's default), updated at exit
//!   (`exited`, with the code and the time), and deleted with everything under it when the user
//!   removes the session (a `kill` of an ended one).
//! - **Lost sessions:** at open, a row still `live` under another run id was running when that run
//!   ended (a crash, a kill, a reboot: the same path). It becomes `lost`, ended at its last save
//!   (its creation if it never saved). A non-live row that no tab names is deleted then too: no
//!   client can show it again.
//! - **Layout and placement** are small transactions of their own; a layout's tabs and its JSON
//!   are one.
//! - **Settings** are an allow-list ([`check_setting`]).

use std::collections::BTreeMap;

use anyhow::{Context, Result, bail};
use kaava_ipc::{MAX_LAYOUT_BYTES, Program, RestoreMode, TabRecord, WindowPlacement};
use rusqlite::{OptionalExtension, Transaction, params};

use super::{Db, Kind, expiry, policy};

/// A session as its row is written at spawn. Its `Debug` leaves the command line out (P2: it may
/// hold a secret).
#[derive(Clone)]
pub struct NewSession {
    pub uuid: String,
    pub run_id: String,
    pub program: Program,
    pub cwd: String,
    pub cols: u16,
    pub rows: u16,
    /// The program and its arguments, as started: sealed (P2).
    pub cmdline: String,
}

impl std::fmt::Debug for NewSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NewSession")
            .field("uuid", &self.uuid)
            .field("run_id", &self.run_id)
            .field("program", &self.program)
            .field("cols", &self.cols)
            .field("rows", &self.rows)
            .field("cmdline", &format_args!("<{} bytes>", self.cmdline.len()))
            .finish_non_exhaustive()
    }
}

fn program_name(p: Program) -> &'static str {
    match p {
        Program::Claude => "claude",
        Program::Shell => "shell",
        // Never stored: a spawn of it is refused (`SessionManager::spawn_linked`).
        Program::Unknown => "unknown",
    }
}

/// The program a shell tab that ran a profile's command has in its row (`kaava_ipc::shell`): it
/// comes back as a shell ([`RestoredRow::ran_command`]) that is never continued as PowerShell.
pub const SHELL_COMMAND: &str = "shell_command";

fn program_of(name: &str) -> Option<Program> {
    match name {
        "claude" => Some(Program::Claude),
        "shell" => Some(Program::Shell),
        _ => None,
    }
}

/// A non-Claude agent's tab (the adapters plan, AP14): its row's program is the agent's id
/// (`codex`), so it comes back as that agent's ended tab ([`RestoredRow::agent`]), never as a shell
/// to continue. On the wire it is still `shell`.
pub fn session_agent(db: &mut Db, uuid: &str, agent: &str) -> Result<()> {
    db.conn().execute("UPDATE sessions SET program = ?2 WHERE uuid = ?1", params![uuid, agent])?;
    Ok(())
}

/// The row of a session that has just started.
pub fn session_spawned(db: &mut Db, s: &NewSession) -> Result<()> {
    let now = db.now_ms();
    let cmdline = db.seal(Kind::Cmdline, expiry::COLUMN_FORMAT, &s.uuid, s.cmdline.as_bytes())?.to_column();
    db.conn()
        .execute(
            "INSERT INTO sessions (uuid, run_id, program, cwd, cols, rows, state, cmdline_sealed, save_screen, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'live', ?7, coalesce((SELECT save_screens FROM projects WHERE path = ?4), 1), ?8)",
            params![s.uuid, s.run_id, program_name(s.program), s.cwd, s.cols, s.rows, cmdline, now],
        )
        .context("record a new session")?;
    Ok(())
}

/// A restored shell continued in this run (`reopen`): live again, in `cwd`, at its size.
pub fn session_reopened(db: &mut Db, uuid: &str, run_id: &str, cwd: &str, cols: u16, rows: u16) -> Result<()> {
    db.conn()
        .execute(
            "UPDATE sessions SET state = 'live', run_id = ?2, cwd = ?3, cols = ?4, rows = ?5, exit_code = NULL, ended_at = NULL WHERE uuid = ?1",
            params![uuid, run_id, cwd, cols, rows],
        )
        .context("record a continued session")?;
    Ok(())
}

/// What `reopen` changes in a session's row, as it was before: put back if its shell will not start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowBefore {
    pub state: String,
    pub run_id: String,
    pub cwd: Option<String>,
    pub cols: u16,
    pub rows: u16,
    pub exit_code: Option<u32>,
    pub ended_at: Option<i64>,
}

/// Session `uuid`'s row as `reopen` would change it (`None`: no such row).
pub fn row_before(db: &mut Db, uuid: &str) -> Result<Option<RowBefore>> {
    Ok(db
        .conn()
        .query_row("SELECT state, run_id, cwd, cols, rows, exit_code, ended_at FROM sessions WHERE uuid = ?1", [uuid], |r| {
            Ok(RowBefore { state: r.get(0)?, run_id: r.get(1)?, cwd: r.get(2)?, cols: r.get(3)?, rows: r.get(4)?, exit_code: r.get(5)?, ended_at: r.get(6)? })
        })
        .optional()?)
}

/// A `reopen` whose shell did not start: the row as it was before ([`row_before`]).
pub fn session_reopen_undone(db: &mut Db, uuid: &str, before: &RowBefore) -> Result<()> {
    db.conn()
        .execute(
            "UPDATE sessions SET state = ?2, run_id = ?3, cwd = ?4, cols = ?5, rows = ?6, exit_code = ?7, ended_at = ?8 WHERE uuid = ?1",
            params![uuid, before.state, before.run_id, before.cwd, before.cols, before.rows, before.exit_code, before.ended_at],
        )
        .context("undo a continued session")?;
    Ok(())
}

/// A Claude tab's repository at its start (Task 12): `HEAD` and the branch, for the brief's git
/// part.
pub fn session_spawn_git(db: &mut Db, uuid: &str, head: Option<&str>, branch: Option<&str>) -> Result<()> {
    db.conn().execute("UPDATE sessions SET spawn_head = ?2, spawn_branch = ?3 WHERE uuid = ?1", params![uuid, head, branch]).context("record a tab's git at its start")?;
    Ok(())
}

/// A session's `HEAD` and branch at its start.
pub fn session_spawn_git_of(db: &mut Db, uuid: &str) -> Result<(Option<String>, Option<String>)> {
    Ok(db.conn().query_row("SELECT spawn_head, spawn_branch FROM sessions WHERE uuid = ?1", [uuid], |r| Ok((r.get(0)?, r.get(1)?))).optional()?.unwrap_or((None, None)))
}

/// The brief kept for session `uuid`'s latest conversation (Task 12): its plaintext (opened), and
/// the transcript length it was built from. `None` if there is none, or it will not open.
pub fn brief_kept(db: &mut Db, uuid: &str) -> Result<Option<(Vec<u8>, i64)>> {
    let row: Option<(Option<Vec<u8>>, Option<i64>)> = db
        .conn()
        .query_row("SELECT brief_sealed, transcript_offset FROM agent_links WHERE session_uuid = ?1 ORDER BY seq DESC LIMIT 1", [uuid], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    let Some((Some(sealed), Some(offset))) = row else { return Ok(None) };
    let opened = super::Sealed::from_column(&sealed).ok().and_then(|s| db.open_sealed(&s, Kind::Brief, expiry::COLUMN_FORMAT, uuid).ok());
    Ok(opened.map(|plain| (plain, offset)))
}

/// Keeps session `uuid`'s brief, sealed (P2), on its latest conversation's row, with the transcript
/// it was built from and that transcript's length.
pub fn brief_keep(db: &mut Db, uuid: &str, plain: &[u8], transcript: &str, len: i64) -> Result<()> {
    let sealed = db.seal(Kind::Brief, expiry::COLUMN_FORMAT, uuid, plain)?.to_column();
    let now = db.now_ms();
    db.conn()
        .execute(
            "UPDATE agent_links SET brief_sealed = ?2, brief_at = ?3, transcript_path = ?4, transcript_offset = ?5
             WHERE session_uuid = ?1 AND seq = (SELECT max(seq) FROM agent_links WHERE session_uuid = ?1)",
            params![uuid, sealed, now, transcript, len],
        )
        .context("keep a brief")?;
    Ok(())
}

/// A tab resumed from session `from` (D13): its row says so.
pub fn session_resumed_from(db: &mut Db, uuid: &str, from: &str) -> Result<()> {
    db.conn().execute("UPDATE sessions SET resumed_from = ?2 WHERE uuid = ?1", params![uuid, from]).context("record a resumed tab")?;
    Ok(())
}

/// A Claude tab's process: its id and creation time (FILETIME ticks), as its pid file names them.
pub fn session_child(db: &mut Db, uuid: &str, pid: u32, proc_start: u64) -> Result<()> {
    db.conn().execute("UPDATE sessions SET pid = ?2, proc_start = ?3 WHERE uuid = ?1", params![uuid, pid, proc_start as i64]).context("record a Claude tab's process")?;
    Ok(())
}

/// A Claude tab's link (Task 10): a new conversation is a new `agent_links` row (the history keeps
/// every id the tab had, L5); the same one with a moved folder updates its latest row.
pub fn link_seen(db: &mut Db, uuid: &str, conversation_id: &str, cwd: Option<&str>, new_conversation: bool) -> Result<()> {
    let now = db.now_ms();
    let c = db.conn();
    if new_conversation {
        c.execute(
            "INSERT INTO agent_links (session_uuid, seq, adapter, conversation_id, cwd, source, detected_at)
             VALUES (?1, (SELECT coalesce(max(seq), 0) + 1 FROM agent_links WHERE session_uuid = ?1), 'claude-code', ?2, ?3, 'pidfile', ?4)",
            params![uuid, conversation_id, cwd, now],
        )
        .context("record a Claude tab's conversation")?;
    } else {
        c.execute(
            "UPDATE agent_links SET cwd = ?3 WHERE session_uuid = ?1 AND conversation_id = ?2 AND seq = (SELECT max(seq) FROM agent_links WHERE session_uuid = ?1)",
            params![uuid, conversation_id, cwd],
        )
        .context("record a Claude tab's folder")?;
    }
    Ok(())
}

/// Every session's latest link: its conversation id and folder, by session uuid.
pub fn latest_links(db: &mut Db) -> Result<std::collections::HashMap<String, (String, Option<String>)>> {
    let mut stmt = db.conn().prepare(
        "SELECT l.session_uuid, l.conversation_id, l.cwd FROM agent_links l
         WHERE l.seq = (SELECT max(seq) FROM agent_links WHERE session_uuid = l.session_uuid)",
    )?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, (r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?))))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// A session's program has exited (`code`: its exit code, if it had one).
pub fn session_exited(db: &mut Db, uuid: &str, code: Option<u32>) -> Result<()> {
    let now = db.now_ms();
    db.conn()
        .execute("UPDATE sessions SET state = 'exited', exit_code = ?2, ended_at = ?3 WHERE uuid = ?1", params![uuid, code, now])
        .context("record a session's exit")?;
    Ok(())
}

/// The user removed a session: its row and everything under it (its screen, its links, its tab)
/// go.
pub fn session_removed(db: &mut Db, uuid: &str) -> Result<()> {
    db.conn().execute("DELETE FROM sessions WHERE uuid = ?1", [uuid]).context("remove a session")?;
    Ok(())
}

/// At the database's open, before any session of this run exists: every row still `live` was
/// running when an earlier run ended, and becomes `lost`, ended at its last save (its creation if it
/// never saved). Runs before expiry, which then counts its retention as an ended session's (a live
/// one's screen would be sealed again instead). Returns how many.
pub fn settle_at_open(db: &mut Db) -> Result<usize> {
    Ok(db.conn().execute("UPDATE sessions SET state = 'lost', ended_at = coalesce(last_saved_at, created_at) WHERE state = 'live'", [])?)
}

/// At open: rows still `live` under another run become `lost`, ended at their last save (their
/// creation if they never saved); then rows that have ended and that no tab names are deleted.
/// Returns (lost, deleted).
pub fn settle_earlier_runs(db: &mut Db, run_id: &str) -> Result<(usize, usize)> {
    let tx = db.conn().transaction()?;
    let lost = tx.execute("UPDATE sessions SET state = 'lost', ended_at = coalesce(last_saved_at, created_at) WHERE state = 'live' AND run_id <> ?1", [run_id])?;
    let orphans = tx.execute("DELETE FROM sessions WHERE state <> 'live' AND uuid NOT IN (SELECT session_uuid FROM tabs)", [])?;
    tx.commit()?;
    Ok((lost, orphans))
}

/// A session kept for its tab, as the manager brings it back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoredRow {
    pub uuid: String,
    pub program: Program,
    pub cwd: Option<String>,
    pub cols: u16,
    pub rows: u16,
    pub lost: bool,
    pub exit_code: Option<u32>,
    pub last_saved_at: Option<u64>,
    pub save_screen: bool,
    /// Whether it has a saved screen.
    pub has_screen: bool,
    /// The agent its row names when the wire's program can't ([`session_agent`]): `program` is
    /// then `Shell`.
    pub agent: Option<String>,
    /// It ran a shell profile's command ([`SHELL_COMMAND`]), not PowerShell: never continued.
    pub ran_command: bool,
}

/// Every ended or lost session a tab names, in creation order.
pub fn restorable(db: &mut Db) -> Result<Vec<RestoredRow>> {
    let mut stmt = db.conn().prepare(
        "SELECT uuid, program, cwd, cols, rows, state, exit_code, last_saved_at, save_screen, uuid IN (SELECT session_uuid FROM snapshots) FROM sessions
         WHERE state IN ('exited', 'killed', 'lost') AND uuid IN (SELECT session_uuid FROM tabs) ORDER BY created_at, uuid",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, Option<String>>(2)?,
            r.get::<_, i64>(3)?,
            r.get::<_, i64>(4)?,
            r.get::<_, String>(5)?,
            r.get::<_, Option<i64>>(6)?,
            r.get::<_, Option<i64>>(7)?,
            r.get::<_, bool>(8)?,
            r.get::<_, bool>(9)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (uuid, program, cwd, cols, rows, state, exit_code, saved, save_screen, has_screen) = row?;
        // A row of an agent this build has an adapter for, by its id; one it doesn't know is not
        // brought back (as an unknown program never was).
        let ran_command = program == SHELL_COMMAND;
        let (program, agent) = match program_of(&program) {
            Some(p) => (p, None),
            None if ran_command => (Program::Shell, None),
            None if crate::agents::adapter(&program).is_some() => (Program::Shell, Some(program)),
            None => continue,
        };
        out.push(RestoredRow {
            uuid,
            program,
            agent,
            ran_command,
            cwd,
            cols: cols.clamp(1, i64::from(u16::MAX)) as u16,
            rows: rows.clamp(1, i64::from(u16::MAX)) as u16,
            lost: state == "lost",
            exit_code: exit_code.and_then(|c| u32::try_from(c).ok()),
            last_saved_at: saved.and_then(|t| u64::try_from(t).ok()),
            save_screen,
            has_screen,
        });
    }
    Ok(out)
}

/// Whether new sessions in the folder `cwd` save their screens: its project's default (P5), on
/// when it has none.
pub fn project_saves(db: &mut Db, cwd: &str) -> Result<bool> {
    Ok(db.conn().query_row("SELECT save_screens FROM projects WHERE path = ?1", [cwd], |r| r.get::<_, bool>(0)).optional()?.unwrap_or(true))
}

/// Session `uuid`'s screen is saved (`on`) or never: off, its saved screen is deleted at once,
/// and its old frames go from the WAL.
pub fn set_save_screen(db: &mut Db, uuid: &str, on: bool) -> Result<()> {
    db.conn().execute("UPDATE sessions SET save_screen = ?2 WHERE uuid = ?1", params![uuid, on])?;
    if !on {
        super::expiry::clear_session(db, uuid)?;
    }
    Ok(())
}

/// The default for new sessions in the project of folder `path` (P5).
pub fn set_project_save_screens(db: &mut Db, path: &str, on: bool) -> Result<()> {
    let now = db.now_ms();
    db.conn().execute(
        "INSERT INTO projects (path, save_screens, created_at) VALUES (?1, ?2, ?3) ON CONFLICT(path) DO UPDATE SET save_screens = excluded.save_screens",
        params![path, on, now],
    )?;
    Ok(())
}

/// A client name: 1-32 of `a-z`, `0-9`, `-`, `_`.
pub fn check_client(client: &str) -> Result<()> {
    if client.is_empty() || client.len() > 32 || !client.bytes().all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_')) {
        bail!("bad client name {client:?}: 1-32 of a-z, 0-9, - and _");
    }
    Ok(())
}

/// A placement the supervisor keeps: a real size, a DPI Windows can have.
pub fn check_placement(p: &WindowPlacement) -> Result<()> {
    if !(1..=100_000).contains(&p.width) || !(1..=100_000).contains(&p.height) {
        bail!("bad window size {}x{}", p.width, p.height);
    }
    if !(24..=1920).contains(&p.dpi) {
        bail!("bad window DPI {}", p.dpi);
    }
    if p.x.unsigned_abs() > 1_000_000 || p.y.unsigned_abs() > 1_000_000 {
        bail!("bad window position {},{}", p.x, p.y);
    }
    if p.monitor.as_ref().is_some_and(|m| m.len() > 256) {
        bail!("monitor name too long");
    }
    Ok(())
}

/// A layout the supervisor keeps: at most 256 tabs at distinct positions, each naming a session
/// by its key, and the client's JSON at most [`MAX_LAYOUT_BYTES`].
pub fn check_layout(tabs: &[TabRecord], layout: &serde_json::Value) -> Result<()> {
    if tabs.len() > 256 {
        bail!("too many tabs ({})", tabs.len());
    }
    let mut positions: Vec<u32> = tabs.iter().map(|t| t.position).collect();
    positions.sort_unstable();
    if positions.windows(2).any(|w| w[0] == w[1]) {
        bail!("two tabs at one position");
    }
    for t in tabs {
        if !is_uuid(&t.session_key) {
            bail!("bad session key {:?}", t.session_key);
        }
        if t.project.as_ref().is_some_and(|p| p.is_empty() || p.len() > 4096) {
            bail!("bad project folder");
        }
    }
    let len = serde_json::to_string(layout)?.len();
    if len > MAX_LAYOUT_BYTES {
        bail!("layout too large ({len} bytes, at most {MAX_LAYOUT_BYTES})");
    }
    Ok(())
}

/// A canonical lowercase UUID, as session keys are.
pub fn is_uuid(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 36 && b.iter().enumerate().all(|(i, c)| if [8, 13, 18, 23].contains(&i) { *c == b'-' } else { matches!(c, b'0'..=b'9' | b'a'..=b'f') })
}

/// `client`'s window placement.
pub fn save_window(db: &mut Db, client: &str, p: &WindowPlacement) -> Result<()> {
    let now = db.now_ms();
    db.conn()
        .execute(
            "INSERT INTO windows (client, monitor, x, y, width, height, dpi, maximized, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(client) DO UPDATE SET monitor = excluded.monitor, x = excluded.x, y = excluded.y, width = excluded.width,
             height = excluded.height, dpi = excluded.dpi, maximized = excluded.maximized, updated_at = excluded.updated_at",
            params![client, p.monitor, p.x, p.y, p.width, p.height, p.dpi, p.maximized, now],
        )
        .context("save the window placement")?;
    Ok(())
}

/// `client`'s tabs and layout, replacing what it had, in one transaction. A tab whose session has
/// no row is left out.
pub fn save_layout(db: &mut Db, client: &str, tabs: &[TabRecord], layout: &serde_json::Value) -> Result<()> {
    save_layout_with(db, client, tabs, layout, |_| Ok(()))
}

/// As [`save_layout`], with `between` run after the tabs are written and before the layout is
/// (tests: a failure there must leave neither).
pub(crate) fn save_layout_with(db: &mut Db, client: &str, tabs: &[TabRecord], layout: &serde_json::Value, between: impl FnOnce(&Transaction) -> Result<()>) -> Result<()> {
    let now = db.now_ms();
    let json = serde_json::to_string(layout)?;
    let tx = db.conn().transaction()?;
    // Project binders (their plan, Task 1): a tab's binder is the supervisor's (PB3's rule 1), kept
    // across the client's rewrite of its rows.
    let binders = crate::binders::store::tab_binders_of(&tx, client)?;
    // And a closed binder's rows, which the client no longer lists (lane W-C), are kept for its reopen.
    let closed = crate::binders::store::closed_rows_of(&tx, client)?;
    tx.execute("DELETE FROM tabs WHERE client = ?1", [client])?;
    for t in tabs {
        if let Some(path) = &t.project {
            tx.execute("INSERT INTO projects (path, created_at) VALUES (?1, ?2) ON CONFLICT(path) DO NOTHING", params![path, now])?;
        }
        tx.execute(
            "INSERT INTO tabs (client, position, session_uuid, project_id)
             SELECT ?1, ?2, uuid, (SELECT id FROM projects WHERE path = ?4) FROM sessions WHERE uuid = ?3",
            params![client, t.position, t.session_key, t.project],
        )?;
    }
    crate::binders::store::keep_tab_binders(&tx, client, &binders)?;
    crate::binders::store::keep_closed_rows(&tx, client, &closed)?;
    between(&tx)?;
    tx.execute(
        "INSERT INTO layouts (client, project_path, json, updated_at) VALUES (?1, '', ?2, ?3)
         ON CONFLICT(client, project_path) DO UPDATE SET json = excluded.json, updated_at = excluded.updated_at",
        params![client, json, now],
    )?;
    tx.commit().context("save the layout")?;
    Ok(())
}

/// The settings a client may set, and what each may hold. `tour_seen`: the first-run tour was
/// dismissed (the desktop's src/tour), so it never opens by itself again. `phone`: `on` or `off`, the
/// phone companion's switch (its plan, CP9): `kaava-bridge` runs only while it is `on`.
/// `phone_start`: `on` or `off`, "Allow starting sessions from my phone" (the phone companion
/// plan, "Decided 2026-11-27: start from phone"; off unless set): the desktop's alone, never the bridge's.
/// `quit_note`: `due` or `seen`, Quit Kaava's one-time note (the Phase 1 plan, "Decided 2026-11-27
/// (the user): Quit Kaava"): `due` once the window was closed while sessions ran, `seen` once the
/// next launch showed it. `os_notify`: `on` or `off`, Customize → Windows notifications (the review
/// cards plan, Task 9; off unless set): the supervisor shows them, the window open or not.
const SETTINGS: &[&str] = &["restore_mode", "retention_days", "theme", "ambient", "terminal_colours", "recent_folders", "tour_seen", "phone", "phone_start", "quit_note", "os_notify", "agent_hooks", "mission_titles", "phone_remote"];

/// Refuses a setting off the allow-list, or a value it may not hold.
pub fn check_setting(key: &str, value: &str) -> Result<()> {
    if !SETTINGS.contains(&key) {
        bail!("unknown setting {key:?}");
    }
    let ok = match key {
        "restore_mode" => restore_mode_of(value).is_some(),
        "retention_days" => value.parse::<u32>().is_ok_and(|d| (1..=365).contains(&d)) && !value.starts_with('+') && !value.starts_with('0'),
        "phone" | "phone_start" | "os_notify" | "agent_hooks" | "mission_titles" | "phone_remote" => matches!(value, "on" | "off"),
        "quit_note" => matches!(value, "due" | "seen"),
        "recent_folders" => value.len() <= 64 * 1024 && serde_json::from_str::<Vec<String>>(value).is_ok(),
        _ => !value.is_empty() && value.len() <= 64 && value.bytes().all(|b| b.is_ascii_graphic() || b == b' '),
    };
    if !ok {
        bail!("bad value for setting {key:?}");
    }
    Ok(())
}

pub(crate) fn restore_mode_of(v: &str) -> Option<RestoreMode> {
    match v {
        "nothing" => Some(RestoreMode::Nothing),
        "tabs" => Some(RestoreMode::Tabs),
        "tabs_and_screens" => Some(RestoreMode::TabsAndScreens),
        _ => None,
    }
}

/// Sets an allowed setting ([`check_setting`]).
pub fn set_setting(db: &mut Db, key: &str, value: &str) -> Result<()> {
    check_setting(key, value)?;
    db.conn()
        .execute("INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value", params![key, value])
        .context("save a setting")?;
    Ok(())
}

/// The supervisor's own settings for isolated sessions (never a client's: off the allow-list, and
/// not in [`load_state`]'s): each session's worktree name, by session key; and the repositories
/// whose user said no to `.claude/worktrees/` in their `.gitignore`, by root.
const WORKTREES: &str = "session_worktrees";
const UNIGNORED: &str = "worktrees_unignored";

fn own_setting(db: &mut Db, key: &str) -> Result<Option<String>> {
    Ok(db.conn().query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| r.get(0)).optional()?)
}

fn put_own_setting(db: &mut Db, key: &str, value: String) -> Result<()> {
    db.conn()
        .execute("INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value", params![key, value])
        .with_context(|| format!("save {key}"))?;
    Ok(())
}

fn worktree_map(db: &mut Db) -> Result<BTreeMap<String, String>> {
    Ok(own_setting(db, WORKTREES)?.and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default())
}

/// Session `uuid` is isolated, in Claude Code's worktree `name`.
pub fn session_worktree(db: &mut Db, uuid: &str, name: &str) -> Result<()> {
    let mut all = worktree_map(db)?;
    all.insert(uuid.to_owned(), name.to_owned());
    put_own_setting(db, WORKTREES, serde_json::to_string(&all)?)
}

/// The isolated sessions' worktrees, by session key, keeping only the sessions `keep` names (at
/// open: those restored; the others' rows are gone).
pub fn session_worktrees(db: &mut Db, keep: impl Fn(&str) -> bool) -> Result<BTreeMap<String, String>> {
    let all = worktree_map(db)?;
    let kept: BTreeMap<String, String> = all.iter().filter(|(k, _)| keep(k)).map(|(k, v)| (k.clone(), v.clone())).collect();
    if kept.len() != all.len() {
        put_own_setting(db, WORKTREES, serde_json::to_string(&kept)?)?;
    }
    Ok(kept)
}

/// Kaava Remote's PIN, as its salted hash (`desk::Pin`). Never a client's setting: off the
/// allow-list, and not in [`load_state`]'s.
const PHONE_PIN: &str = "phone_pin";

pub fn phone_pin(db: &mut Db) -> Result<Option<String>> {
    own_setting(db, PHONE_PIN)
}

/// Keeps the PIN's hash, or (`None`) forgets it. The wrong tries go with the PIN they were at.
pub fn set_phone_pin(db: &mut Db, hash: Option<String>) -> Result<()> {
    let tx = db.conn().unchecked_transaction()?;
    tx.execute("DELETE FROM settings WHERE key IN (?1, ?2)", [PHONE_PIN, PHONE_PIN_TRIES])?;
    if let Some(h) = hash {
        tx.execute("INSERT INTO settings (key, value) VALUES (?1, ?2)", [PHONE_PIN, &h])?;
    }
    Ok(tx.commit()?)
}

/// Each phone's wrong tries at the PIN, by its id: a restart gives none back. As private as the PIN.
const PHONE_PIN_TRIES: &str = "phone_pin_tries";

pub fn phone_pin_tries(db: &mut Db) -> Result<BTreeMap<String, u8>> {
    Ok(own_setting(db, PHONE_PIN_TRIES)?.and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default())
}

pub fn set_phone_pin_tries(db: &mut Db, wrong: &BTreeMap<String, u8>) -> Result<()> {
    put_own_setting(db, PHONE_PIN_TRIES, serde_json::to_string(wrong)?)
}

/// The supervisor's own record of the desktop's bundle identifier (the review cards plan, Task 9):
/// its toasts' AppUserModelID, for the toasts shown while no desktop is connected. Never a
/// client's setting (off the allow-list); set only from `os_notify_status`, checked.
const OS_NOTIFY_APP_ID: &str = "os_notify_app_id";

/// The desktop's identifier, as last told (`None`: never told, or no longer one Kaava takes).
pub fn os_notify_app_id(db: &mut Db) -> Result<Option<String>> {
    Ok(own_setting(db, OS_NOTIFY_APP_ID)?.filter(|id| kaava_ipc::os_notify::identifier_ok(id)))
}

/// Keeps the desktop's identifier (refused unless it is one Kaava takes).
pub fn set_os_notify_app_id(db: &mut Db, id: &str) -> Result<()> {
    if !kaava_ipc::os_notify::identifier_ok(id) {
        bail!("not Kaava's identifier");
    }
    put_own_setting(db, OS_NOTIFY_APP_ID, id.to_owned())
}

/// Whether Windows notifications are on (the `os_notify` setting; off unless set).
pub fn os_notify_on(db: &mut Db) -> Result<bool> {
    Ok(own_setting(db, "os_notify")?.as_deref() == Some("on"))
}

/// The repositories whose user said no to the ignore rule.
pub fn worktrees_unignored(db: &mut Db) -> Result<Vec<String>> {
    Ok(own_setting(db, UNIGNORED)?.and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default())
}

/// The user said no to the ignore rule for the repository at `root`: never asked again.
pub fn worktrees_unignored_add(db: &mut Db, root: &str) -> Result<()> {
    let mut all = worktrees_unignored(db)?;
    if !all.iter().any(|r| r == root) {
        all.push(root.to_owned());
        put_own_setting(db, UNIGNORED, serde_json::to_string(&all)?)?;
    }
    Ok(())
}

/// What [`kaava_ipc::ServerMsg::State`] carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedState {
    pub restore_mode: RestoreMode,
    pub retention_days: u32,
    pub window: Option<WindowPlacement>,
    pub tabs: Vec<TabRecord>,
    pub layout: Option<serde_json::Value>,
    pub settings: BTreeMap<String, String>,
}

/// `client`'s saved state.
pub fn load_state(db: &mut Db, client: &str) -> Result<SavedState> {
    let retention_days = expiry::retention_days(db);
    let c = db.conn();
    let mode: Option<String> = c.query_row("SELECT value FROM settings WHERE key = 'restore_mode'", [], |r| r.get(0)).optional()?;
    let restore_mode = mode.as_deref().and_then(restore_mode_of).unwrap_or(policy::DEFAULT_RESTORE_MODE);
    let window = c
        .query_row("SELECT monitor, x, y, width, height, dpi, maximized FROM windows WHERE client = ?1", [client], |r| {
            Ok(WindowPlacement { monitor: r.get(0)?, x: r.get(1)?, y: r.get(2)?, width: r.get(3)?, height: r.get(4)?, dpi: r.get(5)?, maximized: r.get(6)? })
        })
        .optional()?;
    let tabs = {
        let mut stmt = c.prepare("SELECT t.position, t.session_uuid, p.path FROM tabs t LEFT JOIN projects p ON p.id = t.project_id WHERE t.client = ?1 ORDER BY t.position")?;
        stmt.query_map([client], |r| Ok(TabRecord { position: r.get(0)?, session_key: r.get(1)?, project: r.get(2)? }))?.collect::<rusqlite::Result<Vec<_>>>()?
    };
    let layout: Option<String> = c.query_row("SELECT json FROM layouts WHERE client = ?1 AND project_path = ''", [client], |r| r.get(0)).optional()?;
    let layout = layout.and_then(|j| serde_json::from_str(&j).ok());
    let settings = {
        let mut stmt = c.prepare("SELECT key, value FROM settings WHERE key IN ('theme', 'ambient', 'terminal_colours', 'recent_folders', 'tour_seen', 'phone', 'phone_start', 'quit_note', 'os_notify', 'agent_hooks', 'mission_titles', 'phone_remote') ORDER BY key")?;
        stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?.collect::<rusqlite::Result<BTreeMap<_, _>>>()?
    };
    Ok(SavedState { restore_mode, retention_days, window, tabs, layout, settings })
}

#[cfg(test)]
mod tests {
    use std::sync::{
        Arc,
        atomic::{AtomicI64, Ordering},
    };

    use super::*;
    use crate::state::{Clock, Sealed};

    const T: i64 = 1_764_072_000_000;
    const A: &str = "0b6f2c1e-8d1a-4c3e-9f00-1234567890ab";
    const B: &str = "f47ac10b-58cc-4372-a567-0e02b2c3d479";

    fn open(dir: &std::path::Path) -> (Db, Arc<AtomicI64>) {
        let at = Arc::new(AtomicI64::new(T));
        let read = Arc::clone(&at);
        let clock: Clock = Arc::new(move || read.load(Ordering::SeqCst));
        (Db::open(dir, clock).unwrap().0, at)
    }

    fn spawned(db: &mut Db, uuid: &str, run: &str) {
        let s = NewSession { uuid: uuid.into(), run_id: run.into(), program: Program::Shell, cwd: r"C:\work".into(), cols: 120, rows: 30, cmdline: "pwsh.exe -NoLogo secret-arg".into() };
        session_spawned(db, &s).unwrap();
    }

    fn row(db: &mut Db, uuid: &str) -> Option<(String, Option<i64>, Option<i64>, i64)> {
        db.conn().query_row("SELECT state, exit_code, ended_at, save_screen FROM sessions WHERE uuid = ?1", [uuid], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).optional().unwrap()
    }

    fn tab(uuid: &str, position: u32) -> TabRecord {
        TabRecord { position, session_key: uuid.into(), project: None }
    }

    /// Every setting a client may set is read back (the two with fields of their own aside): one left
    /// out of the query would be forgotten at each start (three were, until 2026-12-21).
    #[test]
    fn every_setting_kept_is_read_back() {
        let dir = tempfile::tempdir().unwrap();
        let (mut db, _) = open(dir.path());
        for key in SETTINGS.iter().filter(|k| !matches!(**k, "restore_mode" | "retention_days")) {
            let value = ["on", "due", "[]", "x"].into_iter().find(|v| check_setting(key, v).is_ok()).unwrap_or_else(|| panic!("no value for {key}"));
            set_setting(&mut db, key, value).unwrap();
            assert_eq!(load_state(&mut db, "native").unwrap().settings.get(*key).map(String::as_str), Some(value), "{key}");
        }
    }

    #[test]
    fn a_session_is_live_at_spawn_exited_at_exit_and_gone_when_removed() {
        let dir = tempfile::tempdir().unwrap();
        let (mut db, at) = open(dir.path());
        spawned(&mut db, A, "run-1");
        assert_eq!(row(&mut db, A), Some(("live".into(), None, None, 1)));
        let (cwd, cols, rows, run, sealed): (String, i64, i64, String, Vec<u8>) =
            db.conn().query_row("SELECT cwd, cols, rows, run_id, cmdline_sealed FROM sessions WHERE uuid = ?1", [A], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))).unwrap();
        assert_eq!((cwd.as_str(), cols, rows, run.as_str()), (r"C:\work", 120, 30, "run-1"));
        assert!(!sealed.windows(10).any(|w| w == b"secret-arg"), "the command line is stored in the clear");
        let s = Sealed::from_column(&sealed).unwrap();
        assert_eq!(db.open_sealed(&s, Kind::Cmdline, expiry::COLUMN_FORMAT, A).unwrap(), b"pwsh.exe -NoLogo secret-arg");
        at.store(T + 5000, Ordering::SeqCst);
        session_exited(&mut db, A, Some(0xC000_013A)).unwrap();
        assert_eq!(row(&mut db, A), Some(("exited".into(), Some(0xC000_013A), Some(T + 5000), 1)));
        save_layout(&mut db, "desktop", &[tab(A, 0)], &serde_json::json!({})).unwrap();
        db.conn().execute("INSERT INTO agent_links (session_uuid, seq, adapter, conversation_id, source, detected_at) VALUES (?1, 1, 'claude-code', 'c', 'pidfile', 0)", [A]).unwrap();
        session_removed(&mut db, A).unwrap();
        assert_eq!(row(&mut db, A), None);
        let left: (i64, i64) = db.conn().query_row("SELECT (SELECT count(*) FROM tabs), (SELECT count(*) FROM agent_links)", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!(left, (0, 0), "a removed session's tab and links stayed");
    }

    #[test]
    fn a_project_that_saves_no_screens_gives_its_new_sessions_none() {
        let dir = tempfile::tempdir().unwrap();
        let (mut db, _) = open(dir.path());
        db.conn().execute(r"INSERT INTO projects (path, save_screens, created_at) VALUES ('C:\work', 0, 0)", []).unwrap();
        spawned(&mut db, A, "run-1");
        assert_eq!(row(&mut db, A).unwrap().3, 0);
    }

    #[test]
    fn a_session_live_under_another_run_is_lost_ended_at_its_last_save() {
        let dir = tempfile::tempdir().unwrap();
        let (mut db, at) = open(dir.path());
        spawned(&mut db, A, "run-1");
        spawned(&mut db, B, "run-1");
        db.conn().execute("UPDATE sessions SET last_saved_at = ?1 WHERE uuid = ?2", params![T + 1234, A]).unwrap();
        save_layout(&mut db, "desktop", &[tab(A, 0), tab(B, 1)], &serde_json::json!({})).unwrap();
        let mine = "0f0e0d0c-0b0a-4908-8706-050403020100";
        spawned(&mut db, mine, "run-2");
        at.store(T + 99_000, Ordering::SeqCst);
        assert_eq!(settle_earlier_runs(&mut db, "run-2").unwrap(), (2, 0));
        assert_eq!(row(&mut db, A), Some(("lost".into(), None, Some(T + 1234), 1)), "ended at its last save, not at the open");
        assert_eq!(row(&mut db, B), Some(("lost".into(), None, Some(T), 1)), "never saved: ended at its creation");
        assert_eq!(row(&mut db, mine).unwrap().0, "live", "this run's own session");
        let restored = restorable(&mut db).unwrap();
        assert_eq!(restored.iter().map(|r| (r.uuid.as_str(), r.lost)).collect::<Vec<_>>(), [(A, true), (B, true)]);
        assert_eq!(restored[0].last_saved_at, Some((T + 1234) as u64));
        assert_eq!((restored[0].cols, restored[0].rows, restored[0].cwd.as_deref()), (120, 30, Some(r"C:\work")));
    }

    #[test]
    fn an_ended_session_no_tab_names_is_deleted_at_open() {
        let dir = tempfile::tempdir().unwrap();
        let (mut db, _) = open(dir.path());
        spawned(&mut db, A, "run-1");
        spawned(&mut db, B, "run-1");
        session_exited(&mut db, A, Some(1)).unwrap();
        save_layout(&mut db, "desktop", &[tab(B, 0)], &serde_json::json!({})).unwrap();
        assert_eq!(settle_earlier_runs(&mut db, "run-2").unwrap(), (1, 1));
        assert_eq!(row(&mut db, A), None, "no tab: no one can show it again");
        assert_eq!(row(&mut db, B).unwrap().0, "lost");
    }

    #[test]
    fn window_and_layout_come_back_as_saved() {
        let dir = tempfile::tempdir().unwrap();
        let (mut db, _) = open(dir.path());
        assert_eq!(
            load_state(&mut db, "desktop").unwrap(),
            SavedState { restore_mode: RestoreMode::TabsAndScreens, retention_days: 7, window: None, tabs: vec![], layout: None, settings: BTreeMap::new() }
        );
        spawned(&mut db, A, "run-1");
        spawned(&mut db, B, "run-1");
        let w = WindowPlacement { monitor: Some(r"\\.\DISPLAY2".into()), x: -1900, y: 40, width: 1600, height: 900, dpi: 144, maximized: true };
        save_window(&mut db, "desktop", &w).unwrap();
        let tabs = vec![TabRecord { position: 0, session_key: B.into(), project: Some(r"C:\work\app".into()) }, tab(A, 1)];
        let layout = serde_json::json!({"preset": "focus", "split": {"mode": "side", "ratio": 0.5}});
        save_layout(&mut db, "desktop", &tabs, &layout).unwrap();
        set_setting(&mut db, "theme", "dark").unwrap();
        set_setting(&mut db, "restore_mode", "tabs").unwrap();
        set_setting(&mut db, "retention_days", "30").unwrap();
        let got = load_state(&mut db, "desktop").unwrap();
        assert_eq!(got.window, Some(w.clone()));
        assert_eq!(got.tabs, tabs);
        assert_eq!(got.layout, Some(layout));
        assert_eq!((got.restore_mode, got.retention_days), (RestoreMode::Tabs, 30));
        assert_eq!(got.settings, BTreeMap::from([("theme".to_string(), "dark".to_string())]));
        let other = load_state(&mut db, "native").unwrap();
        assert_eq!((other.window, other.tabs.len(), other.layout), (None, 0, None), "another client's state");
        // A second save replaces the first; a tab whose session has no row is left out.
        let gone = "9d2c2a51-2f3e-4b8e-9d7a-2c6d1a0e5f11";
        save_layout(&mut db, "desktop", &[tab(A, 0), tab(gone, 1)], &serde_json::json!({"preset": "grid"})).unwrap();
        let got = load_state(&mut db, "desktop").unwrap();
        assert_eq!(got.tabs, [tab(A, 0)]);
        assert_eq!(got.layout, Some(serde_json::json!({"preset": "grid"})));
    }

    #[test]
    fn a_layout_is_saved_whole_or_not_at_all() {
        let dir = tempfile::tempdir().unwrap();
        let (mut db, _) = open(dir.path());
        spawned(&mut db, A, "run-1");
        spawned(&mut db, B, "run-1");
        save_layout(&mut db, "desktop", &[tab(A, 0)], &serde_json::json!({"v": 1})).unwrap();
        let failed = save_layout_with(&mut db, "desktop", &[tab(B, 0), tab(A, 1)], &serde_json::json!({"v": 2}), |_| bail!("the disk filled up"));
        assert!(failed.is_err());
        let got = load_state(&mut db, "desktop").unwrap();
        assert_eq!((got.tabs, got.layout), (vec![tab(A, 0)], Some(serde_json::json!({"v": 1}))), "half a layout was kept");
    }

    #[test]
    fn only_allowed_settings_with_allowed_values_are_kept() {
        let dir = tempfile::tempdir().unwrap();
        let (mut db, _) = open(dir.path());
        for (k, v) in [("clean_shutdown", "1"), ("token", "x"), ("Theme", "dark"), ("", "x")] {
            assert!(set_setting(&mut db, k, v).is_err(), "{k}");
        }
        for (k, v) in [
            ("restore_mode", "everything"),
            ("restore_mode", ""),
            ("retention_days", "0"),
            ("retention_days", "366"),
            ("retention_days", "07"),
            ("retention_days", "+7"),
            ("retention_days", "7.5"),
            ("theme", ""),
            ("theme", &"x".repeat(65)),
            ("theme", "dark\n"),
            ("recent_folders", "C:\\x"),
            ("recent_folders", "[1]"),
        ] {
            assert!(set_setting(&mut db, k, v).is_err(), "{k}={v:?}");
        }
        for (k, v) in [("restore_mode", "nothing"), ("retention_days", "1"), ("retention_days", "365"), ("theme", &"x".repeat(64)), ("recent_folders", r#"["C:\\a","D:\\b"]"#)] {
            set_setting(&mut db, k, v).unwrap_or_else(|e| panic!("{k}={v:?}: {e}"));
        }
        let keys: Vec<String> = db.conn().prepare("SELECT key FROM settings ORDER BY key").unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
        assert_eq!(keys, ["recent_folders", "restore_mode", "retention_days", "theme"]);
    }

    #[test]
    fn tour_seen_is_allowed_kept_and_given_back_with_the_state() {
        let dir = tempfile::tempdir().unwrap();
        let (mut db, _) = open(dir.path());
        assert!(load_state(&mut db, "desktop").unwrap().settings.is_empty(), "a new database says nothing of the tour");
        for bad in ["", "1\n", &"1".repeat(65)] {
            assert!(set_setting(&mut db, "tour_seen", bad).is_err(), "{bad:?}");
        }
        assert!(set_setting(&mut db, "Tour_seen", "1").is_err());
        set_setting(&mut db, "tour_seen", "1").unwrap();
        set_setting(&mut db, "tour_seen", "1").unwrap();
        let settings = load_state(&mut db, "desktop").unwrap().settings;
        assert_eq!(settings.get("tour_seen").map(String::as_str), Some("1"));
        assert_eq!(settings.len(), 1, "one row, however often it is written");
    }

    /// Quit Kaava's one-time note (the Phase 1 plan, "Decided 2026-11-27 (the user): Quit Kaava"):
    /// `due` when the window was first closed with sessions running, `seen` once shown; nothing
    /// else. Kept, one row, and given back with the state as `tour_seen` is.
    #[test]
    fn quit_note_is_due_or_seen_kept_and_given_back_with_the_state() {
        let dir = tempfile::tempdir().unwrap();
        let (mut db, _) = open(dir.path());
        for bad in ["", "1", "Due", "seen\n", "shown"] {
            assert!(set_setting(&mut db, "quit_note", bad).is_err(), "{bad:?}");
        }
        assert!(load_state(&mut db, "desktop").unwrap().settings.is_empty(), "a refused value is not kept");
        set_setting(&mut db, "quit_note", "due").unwrap();
        assert_eq!(load_state(&mut db, "desktop").unwrap().settings.get("quit_note").map(String::as_str), Some("due"));
        set_setting(&mut db, "quit_note", "seen").unwrap();
        let settings = load_state(&mut db, "desktop").unwrap().settings;
        assert_eq!(settings.get("quit_note").map(String::as_str), Some("seen"));
        assert_eq!(settings.len(), 1, "one row");
    }

    /// Windows notifications' switch (the review cards plan, Task 9): `on` or `off`, off unless set,
    /// given back with the state; the desktop's identifier is the supervisor's own, never in it.
    #[test]
    fn os_notify_is_on_or_off_and_the_identifier_is_kept_apart() {
        let dir = tempfile::tempdir().unwrap();
        let (mut db, _) = open(dir.path());
        assert!(!os_notify_on(&mut db).unwrap(), "off unless set");
        for bad in ["", "On", "1", "yes"] {
            assert!(set_setting(&mut db, "os_notify", bad).is_err(), "{bad:?}");
        }
        set_setting(&mut db, "os_notify", "on").unwrap();
        assert!(os_notify_on(&mut db).unwrap());
        assert_eq!(load_state(&mut db, "desktop").unwrap().settings.get("os_notify").map(String::as_str), Some("on"));
        set_setting(&mut db, "os_notify", "off").unwrap();
        assert!(!os_notify_on(&mut db).unwrap());
        assert_eq!(os_notify_app_id(&mut db).unwrap(), None);
        assert!(set_os_notify_app_id(&mut db, "com.other.app").is_err());
        set_os_notify_app_id(&mut db, "ai.kaava.desktop.g7test").unwrap();
        assert_eq!(os_notify_app_id(&mut db).unwrap().as_deref(), Some("ai.kaava.desktop.g7test"));
        assert!(set_setting(&mut db, "os_notify_app_id", "ai.kaava.desktop").is_err(), "not a client's setting");
        assert!(!load_state(&mut db, "desktop").unwrap().settings.contains_key("os_notify_app_id"));
    }

    #[test]
    fn layouts_and_placements_out_of_bounds_are_refused() {
        let w = WindowPlacement { monitor: None, x: 0, y: 0, width: 800, height: 600, dpi: 96, maximized: false };
        assert!(check_placement(&w).is_ok());
        for bad in [WindowPlacement { width: 0, ..w.clone() }, WindowPlacement { height: 0, ..w.clone() }, WindowPlacement { dpi: 0, ..w.clone() }, WindowPlacement { x: i32::MIN, ..w.clone() }] {
            assert!(check_placement(&bad).is_err(), "{bad:?}");
        }
        assert!(check_layout(&[tab(A, 0), tab(B, 0)], &serde_json::json!({})).is_err(), "two tabs at one position");
        assert!(check_layout(&[tab("not-a-key", 0)], &serde_json::json!({})).is_err());
        assert!(check_layout(&[tab(&A.to_uppercase(), 0)], &serde_json::json!({})).is_err());
        let big = serde_json::json!({"x": "y".repeat(MAX_LAYOUT_BYTES)});
        assert!(check_layout(&[], &big).is_err());
        let edge = serde_json::Value::String("y".repeat(MAX_LAYOUT_BYTES - 2));
        assert!(check_layout(&[], &edge).is_ok(), "exactly the limit");
        for c in ["desktop", "native", "a", &"a".repeat(32)] {
            assert!(check_client(c).is_ok(), "{c}");
        }
        for c in ["", "Desktop", "a b", &"a".repeat(33), "../x"] {
            assert!(check_client(c).is_err(), "{c}");
        }
    }

    #[test]
    fn isolated_sessions_worktrees_and_the_ignore_answers_are_kept_and_never_a_clients() {
        let dir = tempfile::tempdir().unwrap();
        let (mut db, _) = open(dir.path());
        session_worktree(&mut db, A, "kaava-s01-lint").unwrap();
        session_worktree(&mut db, B, "kaava-s02").unwrap();
        assert_eq!(session_worktrees(&mut db, |_| true).unwrap().get(A).map(String::as_str), Some("kaava-s01-lint"));
        // At open only the restored sessions' are kept: the others are gone for good.
        let kept = session_worktrees(&mut db, |k| k == B).unwrap();
        assert_eq!(kept.into_iter().collect::<Vec<_>>(), [(B.to_owned(), "kaava-s02".to_owned())]);
        assert_eq!(session_worktrees(&mut db, |_| true).unwrap().len(), 1, "A's was not removed");
        worktrees_unignored_add(&mut db, r"c:\work\app").unwrap();
        worktrees_unignored_add(&mut db, r"c:\work\app").unwrap();
        assert_eq!(worktrees_unignored(&mut db).unwrap(), [r"c:\work\app"]);
        // Neither is a client's to set or to read.
        for k in [WORKTREES, UNIGNORED] {
            assert!(set_setting(&mut db, k, "{}").is_err(), "{k}");
        }
        assert!(load_state(&mut db, "desktop").unwrap().settings.is_empty());
    }
}
