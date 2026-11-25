# R: persistence and privacy (research, 2026-11-25)

This is the research step "R: persistence and privacy" from `docs/ROADMAP.md` §3. It feeds two Phase 1 build steps:
- **Persistence:** sessions, engine snapshots and layout survive a supervisor restart and a reboot.
- **Session recovery** (the user's priority): one-click Resume with the old screen, and a recovery brief.

It also feeds the design rows that wait on Phase 1 storage: per-project layout (`docs/design/DESIGN.md` §4, §7b) and alerts that survive a reload (`docs/plans/2026-11-24-kaava-look.md`, "Deferred").

- **Measured here,** on the user's PC, with throwaway programs in the session scratchpad (`…\scratchpad\research-persist\`, not committed):
  - a Rust bench built offline on Kaava's own engine (`kaava_supervisor::engine`), rusqlite 0.37.0 (bundled SQLite 3.50.2), zstd 0.13.3 and windows-sys 0.61 (DPAPI and CNG);
  - two Python scripts using only the standard library.

  Method and raw numbers are in Appendix A. Every file they wrote is under the scratchpad.
- **Read from source:** Windows Terminal's code on `main` at `bc5e242` (a sub-agent read it; the links are in Appendix B), SQLite 3.50.2's `os_win.c` (in the cargo cache), rusqlite and libsqlite3-sys' build options, and Kaava's supervisor (`engine/`, `session.rs`, `conpty.rs`, `pty.rs`, `main.rs`) and `kaava-ipc`.
- **Read-only checks on this PC:**
  - the **file names and sizes** in Windows Terminal's `LocalState`;
  - the **key names** in its `state.json`;
  - whether its `settings.json` sets `firstWindowPreference`.

  No buffer file was opened (there are none, see §1.6).
- **Not done:** no downloads (every crate came from the local cargo cache with `--offline`), no installs, no posts. Windows Terminal was not launched. The user's Kaava, its supervisor and `%LOCALAPPDATA%\Kaava` were not touched. No code in the repo changed.

## Top recommendations

1. **The supervisor owns one SQLite database, `state.db`, in its state directory** (`kaava_ipc::paths::state_dir()`: `%LOCALAPPDATA%\Kaava`, or `KAAVA_STATE_DIR`).
   - One connection, on a persistence thread of its own, so it is the only writer.
   - The UI reads and writes layout and window placement through new, additive protocol messages, in the pattern of `FEATURE_SNAPSHOT`.
   - Why the supervisor: it is the long-lived process, the only one that knows the sessions, and kaava-native will be a second client of the same state.
   - Settings, all measured or verified (§2):
     - `journal_mode=WAL`, `synchronous=NORMAL`: 40 kills mid-write left 0 corrupt or torn databases;
     - `secure_delete=ON`, `temp_store=MEMORY`, `journal_size_limit` = 8 MiB, `auto_vacuum=INCREMENTAL` (set at creation);
     - rusqlite's default 5 s busy timeout.
2. **Persist the engine's snapshot as it is.** `Engine::snapshot()` is already a VT stream that rebuilds the whole state in a freshly reset xterm.js or engine, and it round-trips byte for byte (G11).
   - It carries more than Windows Terminal saves: the alternate screen, the cursor and saved cursor, the modes, the title, tab stops and hyperlinks. WT saves only the main buffer's text and attributes.
   - **Pipeline:** compress with zstd level 1, seal with AES-256-GCM, and store as a blob with its header fields in columns.
   - **Size:** a 10 000-line Claude-like session is 1.17 MB raw and **161 KB stored**. The worst case (every cell its own truecolor fg and bg) is 3.4 MB raw and 1.07 MB stored.
   - **Bound:** the engine already caps the size: the cold history at 1 MiB of text, the hot history at 1.5 MiB of cells, 10 000 lines in all.
3. **When to write.** A session is dirty when its delivered offset has moved since its last save. A dirty session is saved:
   - 2 s after its output goes quiet;
   - at most every 30 s while it keeps writing, and every 60 s for a "heavy" (flooding) session;
   - at once when it exits;
   - on `stop`;
   - on a new `flush` message, which the UI sends when Windows tells it the session is ending.

   **How:** only the snapshot is built under the `sessions` lock (1.6 ms for 10 000 Claude-like lines). Compression, sealing and the write run on the persistence thread.

   **Cost:** about **3.3 ms of CPU per full save**. For the agents load (8 Claude-like tabs and a flood), that is about 0.1 % of a core, against the app's 6.6 % (§3.4).
4. **Envelope encryption, not DPAPI per snapshot.**
   - **DPAPI is slow for bulk data:** 46 ms per MiB (22 MB/s). About half of that CPU time is spent outside Kaava's process.
   - **The scheme:** a random 256-bit **day key** is wrapped once with DPAPI (CurrentUser scope, 0.2 ms), and each record is sealed with AES-256-GCM through Windows CNG (`bcrypt.dll`, already in windows-sys).
   - **Speed:** 5–5.8 GB/s, 0.03 ms for 160 KB. No new crate.
   - **Expiry by key:** day keys older than the retention period are deleted. That also makes every leftover copy unreadable: freelist pages, WAL frames, NTFS clusters and backups (§4.3).
5. **Clear really deletes.** Clear and expiry:
   1. delete the rows (with `secure_delete=ON`, SQLite zeroes the pages);
   2. run `wal_checkpoint(TRUNCATE)`;
   3. Clear all also deletes every key.

   Measured: with the default `secure_delete=OFF`, deleted text stayed in both the database and the WAL. `FAST` left it too, because snapshots live on overflow pages. With `ON` and a `TRUNCATE` checkpoint, none was left (§4.4).
6. **Restore like Windows Terminal, plus what WT can't do** (§5):
   - **Shell tabs:** a new shell starts under the old screen, as WT does. The pseudoconsole gets `INHERIT_CURSOR`, which `conpty::session_flags(.., restored: true)` already supports. A grey `[Restored <date> <time>]` line goes between the old output and the new.
   - **Claude tabs** come back as **ended**, with their last screen and a Resume action. That action is the seam for "R: Claude Code sessions". Kaava never starts `claude` on its own.
   - **Viewing a restored tab needs no engine:** the stored stream is already the attach frame.
7. **Sessions get a stable identity.** `SessionId` is a `u32` counter that restarts with each supervisor run (`session.rs`, `next_id`).
   - Persisted sessions need a UUID; the `uuid` crate is already a dependency.
   - It is added to `SessionInfo` as an optional field.
   - It keys the snapshot, the tab, the alerts and the agent link.
8. **A supervisor restart is the same case as a reboot.** Sessions do not outlive the supervisor: it owns the pseudoconsoles, and the reconnect code already says "the supervisor has stopped, and its sessions with it".
   - So there is one recovery path: rows that were live under an earlier supervisor run are marked `lost`.
   - At most the last 30 s of a busy session's output is lost; an idle session loses nothing.
9. **Don't count on the supervisor hearing about a shutdown.** Microsoft's docs say `CTRL_SHUTDOWN_EVENT` and `CTRL_LOGOFF_EVENT` reach only services ("Interactive applications are not present by the time the system sends this signal"). The supervisor's handler for them will not run at a reboot.
   - The saves above bound the loss.
   - The UI turns `WM_QUERYENDSESSION` into a `flush`, as WT persists from its own `WM_ENDSESSION` handler.
10. **Tests and agents never touch the real state.** `KAAVA_STATE_DIR` already overrides the state directory.
    - Every test sets it to a temporary directory.
    - The database layer refuses to open `%LOCALAPPDATA%\Kaava\state.db` from a test build or when `KAAVA_TEST` is set: a guard and a test, like the repo-safety never list.
    - The bench for this doc used only the scratchpad.

## Proposed policy for secrets (the user decides)

The user's starting point: saved scrollback is encrypted at rest with DPAPI (CurrentUser), expires after about 7 days, and has a Clear button. The proposal keeps all three and makes them concrete.

| # | Policy | Why |
|---|---|---|
| P1 | **Saved screens are encrypted at rest:** AES-256-GCM, under day keys that are DPAPI-wrapped (CurrentUser) | DPAPI's guarantee, at 0.03 ms instead of 7 ms per 160 KB. One DPAPI call per day, not per save (§4.1) |
| P2 | **Also encrypted: everything copied from terminal output or typed by the user.** That covers tab and window titles, alert text, recovery briefs, a command line and the last output lines. **Plain:** paths, ids, sizes, times, layout geometry, settings | Claude Code's title is a summary of the user's first prompt ("✳ Basic arithmetic question", from the signals research). Paths stay plain: they are needed for lookups, and they are already in plain text in Claude's own `~/.claude/projects/<path>` folder names and in Windows' recent lists (§4.5) |
| P3 | **Expiry: 7 days after a session ended**, measured from its last save. A live session's snapshot never expires while it runs. Day keys older than 8 days are destroyed | Crypto-shredding also bounds leftover copies, not only rows (§4.3) |
| P4 | **Clear:** "Clear saved screens" for all sessions, plus one per tab, in the tab's menu. Clear all also rotates the keys. A live tab is saved again at its next save, unless saving is off for it | Real deletion (§4.4) |
| P5 | **"Don't save this tab's screen"** per tab, with a per-project default. Default: on (saved). With it off, layout and metadata are still saved, so Resume still works | The user decides per tab what is never written; no guessing (§4.6) |
| P6 | **If decryption fails, discard and say so once.** The tab comes back with its layout and the line `[Saved screen can't be opened: it was saved under another Windows sign-in or the key was lost]`. The data is deleted at its normal expiry. Startup never blocks or prompts | DPAPI can't recover after an admin password reset or on another PC (§4.2) |
| P7 | **Never in a snapshot, a log or the database in plain text:** API keys (the roadmap's key store) and the session's environment. Logs carry ids and sizes, never content | As now (`main.rs`: "Nothing here logs the token or any session's environment") |

## Needs the user's decision

1. **The policy above, P1–P7.** In particular:
   - **P2, metadata scope.** Recommended: encrypt anything that came from terminal output or the user's typing, and keep paths and geometry plain. The alternative, encrypting paths too, costs nothing in CPU. It does lose SQL lookups by path: a keyed hash would be needed to find a project by its folder.
   - **P3, retention.** 7 days is the user's figure; 1 day and 30 days are the other sensible points. The day-key scheme works with any of them.
2. **What a relaunch restores.** WT has three values for `firstWindowPreference`: `defaultProfile`, `persistedLayout` (tabs and panes only) and `persistedLayoutAndContent` (plus screens).
   - **Recommendation:** the same three, with **layout and screens as the default**. That matches what the user asked for: sessions survive a reboot.
   - WT's own default is `defaultProfile`, and this PC's WT is on that default (§1.6).
3. **Shell tabs on restore.** Recommended: a new shell starts at once under the old screen, in the saved folder (WT parity). The alternative: the tab shows "ended" until it is clicked, which costs nothing at startup when there are many tabs.
4. **Claude tabs on restore.** Recommended: never start `claude` by itself. Show the last screen and a Resume button. What Resume runs comes from "R: Claude Code sessions".
5. **Relaunch after a Windows Update restart.** WT calls `RegisterApplicationRestart(…, RESTART_NO_CRASH | RESTART_NO_HANG)` on `WM_QUERYENDSESSION`. Recommended: the same for Kaava's UI, so that after an update reboot Kaava comes back with its tabs, without the user opening it.
6. **A hidden window in the supervisor.** This would let the supervisor hear `WM_ENDSESSION` itself, for when the UI is closed but sessions run. It means loading user32 into the supervisor, which it does not load today. Recommended: not now. Rely on the 2 s and 30 s saves and the UI's `flush`, measure what a reboot loses in the Phase 1 hands-on round, and revisit then.

## 1. How Windows Terminal persists and restores buffers

Everything here is from WT's source on `main` (`bc5e242`) and its release notes. Links with line numbers are in Appendix B; "WE" is `WindowEmperor.cpp`.

### 1.1 The setting
- **`firstWindowPreference` takes three values on main:**
  - `defaultProfile`, the default;
  - `persistedLayout`: tabs and panes, no buffer files;
  - `persistedLayoutAndContent`: tabs, panes and buffers.

  These came in #19341, first shipped in **1.25.622.0**. The old value `persistedWindowLayout` is read as `persistedLayoutAndContent` and rewritten to that name (`TerminalSettingsSerializationHelpers.h` L281–290). So the "layout but no buffers" option the user might want exists in WT, since #18757 asked for it.
- **The docs page is out of date.** learn.microsoft.com's startup settings page (updated 2025-08-21) still lists only `defaultProfile` and `persistedWindowLayout`. It says WT saves "not any contents of those panes", which has been wrong since 1.21.

### 1.2 What is stored, and where
- **The folder:**
  - packaged: `%LOCALAPPDATA%\Packages\Microsoft.WindowsTerminal_8wekyb3d8bbwe\LocalState\`;
  - unpackaged: `%LOCALAPPDATA%\Microsoft\Windows Terminal\`;
  - portable: a `settings\` folder next to the exe.

  Source: `FileUtils.cpp` L11–58.
- **`state.json`** (`elevated-state.json` for an elevated instance) holds `persistedWindowLayouts`. Each entry has:
  - `tabLayout`: a list of actions (`newTab`, the split-pane actions, `switchToTab`, `renameWindow`, `setTabColor`, `renameTab`, `focusPane`) with each pane's `profile`, `startingDirectory`, `tabTitle`, `commandline`, `suppressApplicationTitle`, `tabColor` and **`sessionId`** (a GUID);
  - `initialPosition`, `initialSize`, `launchMode`.

  The starting directory is the one the shell reported, if it is valid, otherwise the profile's. The colour scheme is not saved (GH#9800). Writes to `state.json` are throttled: 1 s, debounced, trailing.
- **Buffers:** one file per pane, `buffer_{sessionGuid}.txt`, or `elevated_{guid}.txt` for elevated instances, which also get a High-integrity label (WE L1387–1403, #19546).

### 1.3 Format
- **Call chain:** `TermControl::PersistTo` (only for a control that was initialized) → `ControlCore::PersistTo` → `Terminal::SerializeMainBuffer` → `TextBuffer::SerializeTo` (`textBuffer.cpp` L2450–2771).
- **Encoding:** **UTF-16LE with a BOM, as VT text**, written in 32 KiB chunks.
- **What it keeps:**
  - SGR: bold, faint, italic, blink, invisible, strikethrough, overline, reverse and the underline styles;
  - colours: 16, 256 and RGB, foreground, background and underline;
  - OSC 8 hyperlinks;
  - DEC double-width and double-height lines;
  - soft wraps, so text reflows on restore;
  - trailing blanks trimmed, with `ESC[K` where the attributes are not the defaults.
- **What it leaves out:** the **alternate screen** (main buffer only), **the cursor position, the title and every mode**.
- **Size limit: none.** WT writes from row 0 to the last non-blank row: the whole scrollback (`historySize`, default 9001) plus the viewport, uncompressed, at 2 bytes a character.
- The release notes say so plainly: the snapshots are "human-readable (albeit UTF-16) VT-encoded text in your package's local state directory". **They are not encrypted.**

### 1.4 When it writes
- **Buffers are written only in `_finalizeSessionPersistence()`** (WE L1361–1475). It runs:
  - when the message loop ends: a normal quit, or the last window closing, which persistence keeps alive for this (#18623);
  - **synchronously inside the `WM_ENDSESSION` handler** (WE L1300–1304, #17714, #18912).
- **Layout autosave:** every **5 minutes** (`_setupSessionPersistence`, WE L1326–1338). **This writes the layout only, never buffers.**
- **Periodic buffer saving** (PR #19805, for #19804, "no buffer save on crash, BSOD or kill") is **open, not merged**.
- On `WM_QUERYENDSESSION`, WT registers itself for relaunch with `RegisterApplicationRestart(…, RESTART_NO_CRASH | RESTART_NO_HANG)`.

### 1.5 Restore
- **Startup:** each saved window is replayed as `wt -w new -s <idx>`. A pane with a `sessionId` gets `control.RestoreFromPath(path)` (`TerminalPage.cpp` L3870–3904). The same GUID becomes the new connection's session id and its `WT_SESSION`, so the next save goes to the same file.
- **`ControlCore::RestoreFromPath`** (L1924–2031):
  - It requires the BOM.
  - It feeds the file through `Terminal::Write` in 32K-character chunks: the VT is parsed again.
  - It moves to column 0 and appends `ESC[100;37m  [Restored <date> <time>]ESC[K ESC[m CRLF`. The time is the file's last-write time.
- **The process is not resumed.** A fresh shell starts from the profile's `commandline` in the saved directory, after the restore, on a background thread (`TermControl.cpp` L1413–1484).
- **ConPTY:** such a pane's pseudoconsole is created with **`PSEUDOCONSOLE_INHERIT_CURSOR`**. Without it, ConPTY's first `CSI 2 J` would push the restored text into the scrollback (#17334, fixing #17274). The new shell's output starts under the marker line.

### 1.6 Crash, kill and clean exit
- **On a crash or a kill, no buffers are written** (the sub-agent read this from the code; it was not tested). `state.json` holds the last 5-minute layout.
  - Panes restored in a run that later crashes keep their GUIDs, so the next start shows **the older buffer from the last clean exit**. That matches the "previous day's state" report in #17179.
  - Tabs opened during the crashed run come back empty.
- **Cleanup:** the next finalize deletes every buffer file that was not written in that run (WE L1449–1474). With `persistedLayout`, it deletes all of them.
- **Known issues:**
  - #20765: a startup hang with 62 buffer files totalling 27 MB, the largest 3.3 MB. The cause was split panes, but the issue asks for a per-pane cap, and none exists.
  - #17883: panes that had exited are restarted on restore.
  - #19526: elevated and unelevated instances deleted each other's buffers.
- **A possible WT bug, from the code (not confirmed):** the file is opened with `CREATE_ALWAYS` before `PersistTo`, which writes nothing for a control that was never initialized. A restored tab that is never shown could lose its saved content at the next exit.
- **On this PC:** WT 1.25.3131.0, packaged. `LocalState` holds only `settings.json` (3.5 KB) and `state.json` (515 B), and **no buffer files**. `state.json` has `persistedWindowLayouts` with 0 entries, and `settings.json` sets no `firstWindowPreference`. So the user runs WT with session restore off, the default. Only key names and counts were read.

### 1.7 Parity table

| | Windows Terminal (`persistedLayoutAndContent`) | Kaava (recommended) |
|---|---|---|
| Layout: windows, tabs, panes, folder, title, size and position | yes; autosaved every 5 min | yes, at once on each change (small transactions, 0.02 ms) |
| Screen content | main buffer: text, SGR, links, wraps | **everything the engine has**: both screens, cursor, saved cursor, modes, title, tab stops, links (§3.1) |
| Alternate screen (Claude Code's fullscreen TUI) | **lost**: a WT-restored Claude tab shows what was on the main screen | kept, shown on the ended tab |
| Format | UTF-16 VT text, plain | Kaava's snapshot VT (UTF-8), zstd, AES-GCM |
| Size bound | none | the engine's caps; ≤ ~1.1 MB stored per session, measured worst case |
| When buffers are written | clean exit and `WM_ENDSESSION` only | idle 2 s / every 30 s / exit / stop / flush |
| After a crash or kill | the previous clean exit's buffers, or none | ≤ 30 s old |
| Restored process | a new shell, `INHERIT_CURSOR`, under a `[Restored …]` line | the same for shells; Claude tabs ended, with Resume |
| Turning screens off | `persistedLayout` | the same setting, plus per-tab and per-project |
| Expiry, clear, encryption | none; files deleted when no longer referenced | 7 days, Clear, encrypted (P1–P6) |

Kaava matches WT's visible behaviour: the same three restore modes, the marker line, `INHERIT_CURSOR`, and a fresh shell in the saved folder. It differs only where WT loses data (crash, alternate screen) or keeps it in plain text.

## 2. SQLite for session and layout state

### 2.1 WAL, synchronous and crash safety
- **SQLite's docs:**
  - "WAL mode is safe from corruption with synchronous=NORMAL … A transaction committed in WAL mode with synchronous=NORMAL might roll back following a power loss or system crash. **Transactions are durable across application crashes regardless of the synchronous setting**."
  - With NORMAL, "the WAL file is synchronized before each checkpoint … but no sync operations occur during most transactions". FULL adds a sync of the WAL after every commit.
- **Measured** (rusqlite bundled 3.50.2, C: NTFS, medians):

  | | small transaction (a layout change) | one 150 KB blob | 20 × 150 KB in one transaction |
  |---|---|---|---|
  | `synchronous=OFF` | 0.014 ms | 0.36 ms | 6.7 ms |
  | **`synchronous=NORMAL`** | **0.019 ms** | **0.40 ms** | 11.9 ms |
  | `synchronous=FULL` | 0.45 ms | 0.81 ms | 10.8 ms |

  A `wal_checkpoint(TRUNCATE)` of 6.8 MB took 0.46 ms (the OS cache absorbs it).
- **Crash test:** a writer process committed transactions of 1–200 KB in a loop, each writing two rows that must agree. It was killed (`TerminateProcess`, by its own handle) 150–550 ms into each of 40 runs, then the database was reopened. **40 kills: 0 failed `integrity_check`, 0 torn transactions**, 23 531 commits in all.
- **Recommendation: WAL + NORMAL.** Everything Kaava stores is rebuilt every 30 s at most, so losing the last transaction to a power cut costs at most what the next save would have written. FULL's 0.45 ms per commit buys nothing here. Two settings follow:
  - **`journal_size_limit` = 8 MiB.** The WAL is not truncated after a checkpoint; it reached 6.8 MB in the bench.
  - **`wal_autocheckpoint` stays at its default** of 1000 pages.

### 2.2 Antivirus, indexer and locks
- **SQLite already retries.** Its Windows VFS retries a `ReadFile`, `WriteFile` or `DeleteFile` that fails with `ERROR_ACCESS_DENIED`, `ERROR_SHARING_VIOLATION` or `ERROR_LOCK_VIOLATION`, "probably caused by antivirus software": 10 times, sleeping 25 ms × (n + 1). That is up to 1.4 s (`sqlite3.c` L49358–49420, `SQLITE_WIN32_IOERR_RETRY`).
- **Defender scans on open and close.** One long-lived connection opens the file once, so steady writes are not rescanned. A per-snapshot file would be a new file every save (§3.5).
- **Windows Search does not index `%LOCALAPPDATA%` by default.**
- **Known Folder Move** (OneDrive) covers Desktop, Documents and Pictures, not AppData. This PC's Documents is redirected, but `%LOCALAPPDATA%` is local.
- **WAL needs a local disk.** It doesn't work on network filesystems, so `state_dir` stays local. A `KAAVA_STATE_DIR` on a network path should be refused with a clear error.
- **`busy_timeout` 5 s** is rusqlite's default (`inner_connection.rs` L119). With one writer it only matters if a second process, such as a test or a DB browser, opens the file.
- **Access:** `%LOCALAPPDATA%` already allows only the user, SYSTEM and Administrators. Kaava sets no ACL of its own.

### 2.3 Where the file goes
- **`%LOCALAPPDATA%\Kaava\state.db`,** with `-wal` and `-shm` beside it. The state directory already exists, with `supervisor.log` and the endpoint file, and is not roamed.
- **Tests and agents:** `KAAVA_STATE_DIR` (`kaava-ipc/src/paths.rs`) already overrides the state directory, and the tests that start a supervisor process set it (`supervisor_process.rs`, `launch_race.rs`, `perf_echo.rs`). Phase 1 adds two things:
  - a guard: `state.db` refuses to open under the real `%LOCALAPPDATA%\Kaava` when `cfg(test)` is set or `KAAVA_TEST=1`;
  - a test proving the guard, written to fail first.

  An agent working on Kaava sets `KAAVA_STATE_DIR` to its scratchpad. The repo's instructions should say so.
- **Not packaged.** Kaava is not an MSIX package, so `%LOCALAPPDATA%` is not virtualized. If it ever is packaged, the path becomes the package's `LocalCache`, as WT's `LocalState` shows.

### 2.4 Schema sketch

```sql
-- PRAGMAs at every open: journal_mode=WAL; synchronous=NORMAL; foreign_keys=ON (bundled default);
-- secure_delete=ON; temp_store=MEMORY; journal_size_limit=8388608.
-- At creation only: auto_vacuum=INCREMENTAL (must precede the first table).
PRAGMA user_version = 1;

CREATE TABLE keys (            -- day keys (§4.1)
  id         INTEGER PRIMARY KEY,
  day        TEXT NOT NULL UNIQUE,          -- '2026-11-25', local date
  wrapped    BLOB NOT NULL,                 -- CryptProtectData(key, entropy 'kaava-state-key-v1')
  created_at INTEGER NOT NULL
);

CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);  -- theme, ambient,
  -- restore mode (§ decision 2), retention days, save-screens default

CREATE TABLE projects (
  id             INTEGER PRIMARY KEY,
  path           TEXT NOT NULL UNIQUE,       -- plain (P2)
  name           TEXT,
  save_screens   INTEGER NOT NULL DEFAULT 1, -- P5 per-project default
  created_at     INTEGER NOT NULL,
  last_opened_at INTEGER
);

CREATE TABLE sessions (
  uuid          TEXT PRIMARY KEY,            -- stable across runs (rec. 7)
  run_id        TEXT NOT NULL,               -- the supervisor run that owned it
  project_id    INTEGER REFERENCES projects ON DELETE SET NULL,
  program       TEXT NOT NULL,               -- 'claude' | 'shell' (the adapter's name later)
  cwd           TEXT,
  cols INTEGER NOT NULL, rows INTEGER NOT NULL,
  state         TEXT NOT NULL,               -- 'live' | 'exited' | 'killed' | 'lost'
  exit_code     INTEGER,
  title_sealed  BLOB,                        -- P2
  save_screen   INTEGER NOT NULL DEFAULT 1,  -- P5
  created_at INTEGER NOT NULL, ended_at INTEGER, last_saved_at INTEGER
);

CREATE TABLE snapshots (       -- one per session, replaced on each save
  session_uuid TEXT PRIMARY KEY REFERENCES sessions ON DELETE CASCADE,
  key_id       INTEGER NOT NULL REFERENCES keys,
  format       INTEGER NOT NULL,             -- 1 = engine snapshot VT, zstd, AES-256-GCM
  engine       TEXT NOT NULL,                -- supervisor version that wrote it
  width_table  INTEGER NOT NULL,             -- engine::width's table version
  cols INTEGER NOT NULL, rows INTEGER NOT NULL,
  stream_offset INTEGER NOT NULL,            -- delivered bytes at the save (dirty tracking)
  kitty_flags  INTEGER NOT NULL,             -- not in the VT stream (vt.rs tracks them)
  alt_screen   INTEGER NOT NULL,
  raw_len      INTEGER NOT NULL,
  written_at   INTEGER NOT NULL,
  data         BLOB NOT NULL                 -- nonce(12) | ciphertext | tag(16)
);

CREATE TABLE agent_links (     -- the seam for session recovery (§5.3)
  session_uuid    TEXT PRIMARY KEY REFERENCES sessions ON DELETE CASCADE,
  adapter         TEXT NOT NULL,             -- 'claude-code'
  conversation_id TEXT,                      -- found read-only (R: Claude Code sessions)
  transcript_path TEXT,
  detected_at     INTEGER NOT NULL
);

CREATE TABLE windows (
  id INTEGER PRIMARY KEY, client TEXT NOT NULL,      -- 'desktop' | 'native'
  monitor TEXT, x INTEGER, y INTEGER, width INTEGER, height INTEGER,
  dpi INTEGER, maximized INTEGER NOT NULL DEFAULT 0, updated_at INTEGER NOT NULL
);

CREATE TABLE tabs (
  id INTEGER PRIMARY KEY,
  window_id    INTEGER NOT NULL REFERENCES windows ON DELETE CASCADE,
  project_id   INTEGER REFERENCES projects ON DELETE SET NULL,
  position     INTEGER NOT NULL,
  session_uuid TEXT REFERENCES sessions ON DELETE SET NULL,
  label_sealed BLOB                                  -- a user-set tab name (P2)
);

CREATE TABLE layouts (         -- per project and client: preset, panel sizes, split arrangement
  project_id INTEGER REFERENCES projects ON DELETE CASCADE,   -- NULL = the global layout
  client     TEXT NOT NULL,
  json       TEXT NOT NULL,                          -- what kaava.layout / kaava.split hold today
  updated_at INTEGER NOT NULL,
  PRIMARY KEY (project_id, client)
);

CREATE TABLE alerts (          -- "persist until handled" (DESIGN.md §7)
  id INTEGER PRIMARY KEY,
  session_uuid TEXT NOT NULL REFERENCES sessions ON DELETE CASCADE,
  kind        TEXT NOT NULL,                         -- 'needs_you' | 'done' | 'failed'
  raised_at   INTEGER NOT NULL,
  acknowledged_at INTEGER,
  text_sealed BLOB
);
CREATE INDEX alerts_open ON alerts(session_uuid) WHERE acknowledged_at IS NULL;
```

**Notes for the plan:**
- **Snapshots get a table of their own,** so a layout read never touches blob pages.
- **The desktop app's `localStorage` keys** (`kaava.cwd`, `kaava.projects.recent`, `kaava.layout`, `kaava.theme`, `kaava.ambient`, and `kaava.split.*` once built) move once into `settings`, `projects` and `layouts`. They are then removed from `localStorage`, which WebView2 keeps in plain text in its profile folder (Decision 7 of the Kaava look plan anticipated this).
- **The window is created hidden,** placed from `windows` once the supervisor answers, then shown. This fixes "size and position aren't remembered" (roadmap §3) with no flash. A saved position is checked against the current monitors before use.

### 2.5 Migrations
- **Use `PRAGMA user_version`.** Keep an ordered list of SQL steps embedded with `include_str!`, each applied in one transaction with the version bump. Forward only.
- **`rusqlite_migration` 2.3.0** does exactly this and is in the cargo cache. It is about 30 lines to write by hand, so hand-rolled is recommended: no new dependency.
- **A newer database than the code knows** (a downgrade) is opened read-only, and Kaava says so. It is never migrated down or wiped.
- **A database that fails `PRAGMA quick_check` at open** is renamed to `state.db.corrupt-<time>` and a new one is created. The old one is deleted after the retention period. Layout is lost; nothing else breaks.
- **Snapshots carry their own `format`,** so a new snapshot writer does not need a schema migration.

### 2.6 What rusqlite's `bundled` feature costs

Measured with clean builds of a trivial program, with and without `rusqlite = { version = "=0.37.0", features = ["bundled"] }`. The release profile matched `release-supervisor`: fat LTO, one codegen unit.

| | trivial program | + rusqlite bundled | added |
|---|---|---|---|
| clean release build | 1.4 s | 13.0 s | **+11.6 s** (the C compile of the 9 MB `sqlite3.c`, once per clean build) |
| clean debug build | 0.4 s | 4.0 s | +3.6 s |
| release binary | 131 584 B | 1 756 672 B | **+1.6 MB** |

- **Incremental builds pay nothing:** `libsqlite3-sys` is compiled once.
- **The bundled build enables** FTS3/5, JSON, RTREE, STAT4, DBSTAT and the load-extension code (`libsqlite3-sys` `build.rs` L125–140). `LIBSQLITE3_FLAGS` can trim it, with `SQLITE_OMIT_LOAD_EXTENSION` and `SQLITE_DEFAULT_WAL_SYNCHRONOUS=1`, if the 1.6 MB matters. It is about 15 % of the supervisor's size class, so it is probably not worth a custom build.
- **Windows' own `winsqlite3.dll`** is SQLite 3.53.4, newer than the bundled 3.50.2. rusqlite 0.37 has no feature to link it. Not recommended: Windows would choose the version and its options.

## 3. The snapshot format for scrollback and screen

### 3.1 What the engine serializes

`engine::snapshot::write` (`snapshot.rs` L1527–1726) emits a VT stream for a terminal just reset (`ESC c`). In order, it writes:
- the alternate buffer's saved cursor;
- the cold history: whole logical lines older than the hot part, already serialized as VT, rewrapped by xterm.js at the client's width;
- with the alternate screen up: the main screen, its tab stops, scroll region and cursor, then `?1049h`;
- the active screen's rows, with pens, OSC 8 links (dead links kept dead), wide characters and wraps;
- the saved cursor (DECSC) with its pen, charsets and pending-wrap state;
- the scroll region;
- the modes: app cursor and keypad, mouse 9/1000/1002/1003/1005/1006, focus 1004, bracketed paste 2004, alternate scroll 1007, 1042, IRM, LNM, autowrap, reverse wraparound 45, win32-input 9001;
- DECSCUSR, only if the app set one;
- the title (OSC 2);
- the tab stops;
- origin mode;
- the cursor, including xterm.js's pending wrap at `cols` and at `cols + 1`;
- the pen and link, the charsets, and DECTCEM.

`snapshot::audit` checks that a stream holds only these sequences: no query, no OSC 52, no DCS, no C1.

**Not in the stream:**
- the **kitty keyboard flags** (`vt.rs` tracks them; stored in their own column, as the headless-VT plan said);
- dynamic colours (OSC 4/10/11/12), which xterm.js keeps but the engine does not;
- the raw ring.

A restored shell gets none of them anyway (§5.2).

**Why VT and not a binary grid dump:**
- It is what the live attach path already sends, tested against xterm.js by the differential suites, so a restore uses the proven path.
- It needs no schema for cells, and stays readable by any later engine version.
- It is no larger than a grid dump after compression: 10 000 Claude-like lines, 1.17 MB raw, compress to 161 KB.

The one thing that can drift between versions is character width: a new Unicode table changes where wide characters fall. So `width_table` is stored, and a mismatch is accepted (the text is all there) but logged.

### 3.2 Sizes, measured

Medians; the engine was fed in 4 KiB `feed_deferred` chunks, then settled. "Stored" = zstd-1 + 28 bytes of GCM framing.

| Session | Raw snapshot | Build (under the lock) | zstd-1 | Stored | `Engine::restore` |
|---|---|---|---|---|---|
| Claude Code 2.1.330, fullscreen TUI, at a question (fixture `kaava-env-turns`, first 23 801 B, 120×30) | 2 392 B | 0.02 ms | 759 B, 0.01 ms | **787 B** | 0.1 ms |
| Claude Code, a turn done (`wt-env-long-turn`, 35 988 B) | 2 340 B | 0.02 ms | 726 B | 754 B | 0.1 ms |
| plain flood, 50 000 lines (the engine keeps 10 000) | 895 822 B | 0.32 ms | 11 209 B, 0.19 ms | 11 KB | 4.0 ms |
| Claude-like output (truecolor diffs, box drawing), 1 000 lines | 225 574 B | 0.43 ms | 32 334 B, 0.21 ms | 32 KB | 1.4 ms |
| Claude-like, 50 000 lines (kept: 10 000), 120×30 | 1 170 906 B | 1.57 ms | 161 023 B, 1.26 ms | **161 KB** | 8.3 ms |
| the same at 200×60 | 1 123 168 B | 1.41 ms | 154 552 B, 1.21 ms | 155 KB | 8.0 ms |
| worst case: every cell its own truecolor fg and bg, 20 000 lines | 3 404 370 B | 7.20 ms | 1 065 319 B, 6.88 ms | **1.07 MB** | 18.5 ms |

- **Every case round-tripped:** the snapshot of the restored engine equals the original byte for byte.
- **zstd-3 was no smaller and up to 40 % slower,** so use level 1.
- **zstd is a new dependency** (`zstd` 0.13.3, whose `zstd-sys` compiles the C library, like `libsqlite3-sys`). Its build cost was not measured on its own; the plan should. Without compression, stored snapshots would be 7× larger (1.17 MB for 10 000 Claude-like lines), and so would the write volume in §3.4.
- **Claude Code's fullscreen renderer keeps almost nothing in the terminal.** The conversation is redrawn on the alternate screen, so a Claude tab's snapshot is about 1 KB stored: the last frame. The conversation's history is in Claude Code's transcript, not the scrollback. This matters for recovery: for Claude tabs, the snapshot is the "last screen", and the transcript is the record (§5.3).

### 3.3 The budget
- **Per session:** the engine bounds it, at 10 000 lines, a 1 MiB cold cap and a 1.5 MiB hot cap. A busy shell with full history stores about 160 KB; the measured worst case is 1.07 MB. No extra per-session cap is needed.
- **Overall:** the plan's 20 sessions take about 3.2 MB typically and 22 MB in the worst case.
  - **Cap stored snapshots at 64 MiB.** Past it, the snapshots of the oldest ended sessions are dropped first, keeping their metadata and Resume.
  - Live sessions are never dropped.
- **WT, for comparison:** WT has no cap. It stores 9001 rows of UTF-16 per pane, uncompressed: one user had 27 MB in 62 files (#20765).

### 3.4 How often to write, and what it costs
- **The cost per save** of a 10 000-line Claude-like session: 1.57 ms snapshot + 1.26 ms zstd + 0.03 ms GCM + 0.4 ms SQLite = **3.3 ms**. Only the 1.57 ms is under the `sessions` lock, within G6's 2 ms. A Claude fullscreen tab costs about 0.05 ms.
- **The agents load** (8 Claude-like tabs + 1 flood; Kaava 6.6 %, WT 25.9 %):
  - All 9 sessions are busy all the time, so each is saved every 30 s, or 60 s for the flood: 8 × 3.3 ms / 30 s + 3.3 ms / 60 s ≈ 0.94 ms/s, **about 0.1 % of a core**.
  - The flood tab must first settle its held lines: 5.4–5.8 ms under the lock, once per 60 s (headless-VT plan, G6 after the G1 fix). That is why a heavy session is saved half as often.
  - At idle, nothing is dirty, so nothing runs: no timer is armed while nothing changes, as with the signals timer.
- **Write volume:** a shell that keeps writing with full history writes about 160 KB every 30 s, about 460 MB a day, doubled by the WAL checkpoint. Claude fullscreen tabs write about 1 KB. The plan should report this; it is small against SSD endurance. If it matters, back off to 120 s for a session whose last save was over 100 KB.
- **The triggers,** by priority:
  1. **exit:** the final screen, at once;
  2. **`flush`** from the UI on `WM_QUERYENDSESSION`, and `stop`: every dirty session, synchronously. 20 × 3.3 ms ≈ 70 ms, within the 5 s Windows gives a GUI app;
  3. **idle:** 2 s after the session's last output;
  4. **periodic:** 30 s since the last save (60 s for heavy), staggered so sessions don't save in the same tick.

  Saves run at below-normal thread priority.

### 3.5 Whole snapshots or increments
- **Whole snapshots, for Phase 1.** An incremental design would append cold lines as they leave the hot part and rewrite only the hot part and the screen. That is harder than it looks:
  - the cold history evicts from its front (caps);
  - its rendering depends on the width (`render_cold` lays lines out at the client's `cols`);
  - links can die after their line went cold, which the snapshot resolves at write time (`dead_links`).

  It would save about 0.1 % of a core and some disk writes. Revisit only if the write volume in §3.4 shows up in measurements.
- **A blob in SQLite, or one file per session** (WT's way)? Measured: 0.84 ms (1.39 ms with `fsync`) to write and replace a 160 KB file, against 0.25–0.45 ms for a blob. Both are cheap.
  - **For SQLite:** one atomic transaction with the metadata, no orphan files, one place to clear, and in-file zeroing with `secure_delete` (§4.4).
  - **For files:** no WAL double write.

  Recommended: SQLite. SQLite's own guidance ([internal vs external BLOBs](https://www.sqlite.org/intern-v-extern-blob.html)) puts blobs under about 100 KB as faster in the database, and ours are mostly 1–160 KB.

### 3.6 Restoring into xterm.js exactly
- **Viewing a restored, ended session takes no engine.** The supervisor decrypts and decompresses the blob and runs `snapshot::audit` on it, which also catches a stream from a buggy older version. It sends `Attached { cols, rows }` with the stored size, then the stream: exactly the live snapshot path (`FEATURE_SNAPSHOT`), where the client resets, sizes to `cols × rows`, writes, then fits. The decrypted bytes are held only while a client attaches.
- **Then the marker line,** the same for every client: `ESC[100;37m  [Restored <date> <time>]ESC[K ESC[m CRLF`, WT's own sequence and text. It is written after the stream, at column 0.
- **Restore at the stored size, then resize.** The client fits after writing, so a changed window size reflows through xterm.js's normal resize, as with any attach.
- **A continued session** (a shell restarted under its screen, §5.2) builds an engine with `Engine::restore(cols, rows, stream)`, at 8 ms for 10 000 lines and 18.5 ms in the worst case. Then come the marker and the new process. From then on its snapshots include the old history, as WT's buffer does.
- **Tests for the plan:**
  - every committed fixture: store, load, and the restored stream equals the saved snapshot;
  - `snapshot::audit` passes on every loaded stream;
  - the xterm.js differential (the existing `xterm-dump.mjs` comparison) on a restored session gives the same rows as the live one;
  - a mutant that drops `kitty_flags` or `width_table` from the record fails.

## 4. Secrets in terminal output

### 4.1 DPAPI, measured, and why it should wrap keys rather than data

`CryptProtectData` / `CryptUnprotectData` with `CRYPTPROTECT_UI_FORBIDDEN` and an entropy blob, CurrentUser scope, random data, medians of 15:

| Size | Protect | Unprotect | Overhead |
|---|---|---|---|
| 64 B | 0.21 ms | 0.17 ms | +230 B |
| 1 KiB | 0.27 ms | 0.25 ms | +230 B |
| 64 KiB | 3.4 ms | 3.1 ms | +230 B |
| 1 MiB | **46 ms** | 45 ms | +230 B |
| 16 MiB | 731 ms | 729 ms | +230 B |

- **DPAPI runs at about 22 MB/s.** For 16 MiB, Kaava's process used 359–375 ms of CPU out of 732–764 ms of wall time. The rest happens in another process, presumably the LSA's DPAPI service. That process's CPU could not be read without admin, so this is inferred. **That CPU would not show in Kaava's own per-process measurements.** It would still count against the machine, so the CPU gate would miss it.
- **AES-256-GCM through CNG** (`BCryptEncrypt` with `BCRYPT_CHAIN_MODE_GCM`, a 12-byte random nonce, a 16-byte tag): **5.0 GB/s at 1 MiB (0.20 ms), 5.8 GB/s at 16 MiB**, in-process. CNG is `bcrypt.dll`, part of windows-sys' `Win32_Security_Cryptography` feature, the same feature DPAPI needs. No new crate.
- **Design:** a 256-bit key from `BCryptGenRandom` per local day, wrapped with DPAPI, stored in `keys`, unwrapped once into supervisor memory. Each record is `nonce | AES-GCM(zstd(plain)) | tag`. The AAD is the record kind, the format, the session UUID and the key id, so a blob moved to another row fails to open.
- **The cost:** one DPAPI call per day to wrap. At startup, up to 8 unwraps for the retention period's keys, 0.2 ms each.
- **Error codes seen:** a wrong entropy, a flipped byte and a truncated blob all failed `CryptUnprotectData` with **13 (`ERROR_INVALID_DATA`)**. A GCM record opened with the wrong AAD failed with **`0xC000A002` (`STATUS_AUTH_TAG_MISMATCH`)**. Any failure is handled the same way (§4.2).
- **What this protects against, and what it doesn't:**
  - **It protects:** other Windows users on the PC; a disk or backup read without the user's password; copies in sync and backup tools; and **anything that greps the user's files, including coding agents**. That last case is real for Kaava's users.
  - **It does not protect against** malware or an agent running as the user that calls DPAPI itself, which is DPAPI's documented limit. The entropy string is not a secret; it only stops generic "decrypt every DPAPI blob" tools.

### 4.2 DPAPI failure modes, and what to do
- **Another PC, or a profile restored elsewhere.** The docs say decryption "usually can only be done on the computer where the data was encrypted. However, a user with a roaming profile can decrypt the data from another computer". `%LOCALAPPDATA%` does not roam anyway, so a copy of `state.db` only arrives on another PC by a manual restore, and then it can't be opened.
- **A password reset by an administrator** (not a change by the user). Microsoft's `CryptUpdateProtectedState` docs say master keys become stale when "a local user's password has been administratively reset". Recovery needs the old password. Domain accounts can recover through the domain controller's backup key; local and Microsoft accounts have no such path. A normal password change re-wraps the master keys and breaks nothing.
- **The response is always the same (P6):**
  - Never block or prompt at startup.
  - If a day key won't unwrap, create a new key for today. Every record under the old key reads as "can't be opened".
  - Show the layout, tabs and plain metadata as usual. Each affected tab gets one notice line instead of its screen.
  - Keep the unreadable records until their normal expiry, in case the old password is restored, then delete them with their keys.
  - Log the failure (`supervisor.log`: key id and error code only), once per key.
- **Integrity:** GCM's tag rejects a damaged or edited blob. It is handled the same way, with a different notice: "saved screen was damaged".

### 4.3 Expiry by day keys (crypto-shredding)
- **Expiry deletes rows:** a session ended more than 7 days ago loses its snapshot, alerts and sealed title. Rows are not the only copies, though. Old WAL frames are still in the file until it is reused or truncated, and NTFS clusters of truncated or replaced files are freed but not wiped.
- **Destroying the key covers every copy at once.** A live session is re-sealed under today's key at every save, so only ended sessions keep old keys. Deleting day keys older than retention + 1 day makes every remnant of their records unreadable, wherever it is.
- **Run expiry at startup and once a day,** at idle priority: delete the expired rows, then the expired keys, then `wal_checkpoint(TRUNCATE)` and `PRAGMA incremental_vacuum` to give the space back.

### 4.4 How Clear and expiry delete: measured

A table of 50 rows, each with a 10 KB blob and a title holding a marker string. The test counts the marker's occurrences in the database file and in the WAL file after each step (SQLite 3.50.2, WAL + NORMAL):

| `secure_delete` | after insert + checkpoint | after `DELETE` | after `PASSIVE` checkpoint | after `TRUNCATE` checkpoint | after `VACUUM` |
|---|---|---|---|---|---|
| **OFF** (default) | db 10 036, wal 11 906 | db 10 036, wal 12 010 | db 10 024, wal 12 010 | **db 10 024**, wal 0 | db 0, wal 0 |
| FAST | 10 000 / 10 040 | 10 000 / 10 108 | **9 988** / 10 108 | 9 988 / 0 | 0 / 0 |
| **ON** | 10 000 / 10 040 | 10 000 / **4 000** | db 0, wal 4 000 | **db 0, wal 0** | 0 / 0 |

- **OFF:** deleted text stays in free pages until a `VACUUM` rewrites the file.
- **FAST:** "leaves forensic traces on freelist pages" (SQLite's docs), and blobs live on overflow pages, so it does not help here.
- **ON:** zeroes the pages, but the **WAL keeps the old frames until it is truncated**. `journal_size_limit` alone keeps 8 MiB of history.
- **So Clear is:**
  1. `DELETE`, with `secure_delete=ON` set at every open;
  2. `wal_checkpoint(TRUNCATE)`;
  3. for Clear all, delete every key too, and create a new one.
- **The cost of `ON`:** replacing a 150 KB blob went from 0.24–0.25 ms to 0.35–0.46 ms (two runs, Python's sqlite3). That is negligible.
- **Encrypted data needs this too.** The key outlives a cleared row, so a cleared row's ciphertext could otherwise still be opened by the same user. Clear all also discards the keys. Clearing one tab relies on step 1 and step 2 alone, which the test above verifies. Plain metadata (paths) needs it in any case.

### 4.5 Does metadata need encryption too?
- **Titles do.** Claude Code's title is a summary of the first prompt; a shell's title is often the running command line, with its arguments.
- **Alert text and the recovery brief** are copied from output.
- **Paths and folder names can be sensitive** (a client's name, a private project), but they are already in plain text in Claude Code's `~/.claude/projects/<encoded path>` folders, in Windows' recent lists and jump lists, and in git's config.
- **Hence P2:** seal what came from output or typing; keep paths, ids and geometry plain. The cost is nil either way, so this is a judgement for the user (decision 1).
- **Kaava's copy is not the only copy.** Claude Code keeps its own transcripts in plain JSONL under `~/.claude/projects/`, with every tool's output, a larger record of the same secrets ("R: Claude Code sessions" will detail the format). Today the desktop app also keeps recent project paths in WebView2's `localStorage`, in plain text in its profile folder (§2.4 moves them). Encrypting Kaava's store is still right: it is the one Kaava controls, and it would otherwise be the only copy of shell output on disk. The UI should not promise more than that. Suggested wording: "Kaava's saved screens are encrypted. Claude Code keeps its own transcripts."

### 4.6 Excluding a session
- **Per tab: "Don't save this tab's screen" (P5).** The session's snapshot is never written, and any existing one is deleted at once. Layout, folder and the agent link are still saved, so the tab comes back as ended with Resume, and with a notice line instead of a screen.
- **A per-project default,** for a project that handles secrets.
- **No heuristics.** Detecting password prompts or secret-looking strings would be unreliable: a missed secret is a false promise, and a false hit silently loses a screen. Programs turn echo off at a password prompt, so typed passwords usually don't reach the output; pasted tokens, printed keys and `env` dumps do.
- **Not now:** an "incognito" tab that also guarantees nothing stays in the supervisor's memory after it ends.

## 5. Restart and reboot behaviour

### 5.1 What "survives" means, concretely
- **The processes don't survive.** A reboot ends every process. A supervisor exit or crash ends every session too: the supervisor owns the pseudoconsoles, so closing them ends the consoles and their programs. The desktop app already shows "the supervisor has stopped, and its sessions with it". **So what survives is the state, not the process:**
  - the windows, tabs, splits and per-project layout;
  - each session's folder, program, size, title and last screen;
  - its open alerts;
  - its link to the agent's conversation.
- **The same path serves a supervisor restart (an update, a crash) and a reboot.** At startup, the new run gets a `run_id`. Every `sessions` row still `live` with another `run_id` is marked `lost`, with `ended_at` set to its last save.
- **What a session can lose:** the output since its last save. That is at most 30 s for a busy session (60 s for a flood) and nothing for one that had been idle 2 s.
- **Startup stays flat.** The supervisor opens the database, migrates, and unwraps the day keys (≤ 8 × 0.2 ms). It decrypts nothing else until a client attaches a restored tab.

### 5.2 The restore, step by step
1. **The UI** creates its window hidden, gets its placement and tabs from the supervisor, shows the window, and attaches each tab's session as now.
2. **An ended or lost session** is attached as described in §3.6: the stored stream, then the marker line. `SessionInfo` gains two optional fields, `key` (the UUID) and `restored`, and `state` tells the UI it is not running.
3. **A shell tab** (WT parity, decision 3) continues:
   - The engine is rebuilt with `Engine::restore`.
   - The terminal is put back to a state a new shell can use: `?1049l` if the alternate screen was up, DECSTR, and off for mouse, focus, bracketed paste, app cursor and keypad. Kitty flags are reset to 0, and the title is cleared.
   - Then come the marker and a new shell in the saved folder, with `SpawnSpec.restored = true`. That flag gives the pseudoconsole `INHERIT_CURSOR` (`conpty::session_flags`). Under it, the console asks for the cursor position (`ESC[6n`) before the child runs, and the supervisor answers from the engine. That path exists and is tested (`pty.rs` L190, L576–590).
   - **WT does not need the mode reset,** because it never saves modes. Kaava does: otherwise a dead TUI's mouse mode would leak into the new shell.
4. **A Claude tab** stays ended (decision 4), with its last screen.
   - Its alternate screen, Claude's last frame, is shown as is.
   - When the user resumes, the plan should consider **flattening** that frame into the main buffer first: its rows written as plain lines above the marker. Claude Code enters the alternate screen again, which would otherwise hide the old frame for good.
   - The engine needs a small new writer for this, `snapshot_flattened`, built on the existing row writer.

### 5.3 The seam for session recovery
- **`agent_links` holds the link.** It is filled read-only by the agent adapter (Claude Code first), from the transcript that appears after the spawn (the user's design in "Session recovery"). No flags and no config changes.
- **A sketch of the adapter interface,** for the plan to refine with "R: Claude Code sessions":
  - `detect(session) -> Option<AgentLink>`;
  - `resume_spec(link, cwd) -> Option<SpawnSpec>`;
  - `brief(link) -> RecoveryBrief`.

  The persistence layer stores the link and the brief's sealed text. It knows nothing about Claude.
- **Resume replaces the tab's process, not the tab.** The same `uuid` stays, so its saved screen above the resumed session and its alerts stay with it.
- **The recovery brief** (transcript tail, git diff and branch, last output) is built when Resume isn't possible. It is stored sealed like a title, because it is copied from output.

### 5.4 Proposed checks for the build plan

Each test fails when its behaviour is broken; each mutant listed must make a test fail.

| # | Check | How |
|---|---|---|
| T1 | A supervisor killed mid-save loses nothing older than its last save, and the database opens clean | The bench's kill loop, against the real supervisor: `TerminateProcess` on its PID at random points, 40 rounds. `integrity_check` = ok, and each restored snapshot equals the last saved one |
| T2 | Restored stream = saved snapshot, for every fixture and the torture prefix; `audit` passes | Unit test; mutant: drop the kitty flags column |
| T3 | Clear leaves no marker in `state.db` or `-wal` | §4.4's test, as a test; mutants: `secure_delete` off, no `TRUNCATE` |
| T4 | Expiry: a session ended 8 days ago (clock injected) has no snapshot and no key | Unit test; mutant: keys not deleted |
| T5 | An unreadable key or blob gives the notice line and a normal start | Corrupt a wrapped key and a blob in a temp DB |
| T6 | A restored shell starts under its screen with the cursor below the marker, and no mode of the dead program is set | e2e with `kaava-test-ctrl-report` / `kaava-test-cpr`; mutant: no `INHERIT_CURSOR`, no mode reset |
| T7 | Saving costs ≤ 0.3 % of a core under the agents load, and nothing at idle | The perf harness's agents load, A/B with saving off; the idle wakeup count unchanged |
| T8 | Tests never open the real state directory | The `KAAVA_TEST` guard, with a test that it refuses |
| B1 | Startup with 20 restored sessions of 10 000 lines stays flat | Time from launch to first paint, against no restore |

---

## Appendix A: method and data

- **Machine:** Windows 11 Home 10.0.26200, C: NTFS. Defender real-time protection on (repo-safety doc, Appendix A). rustc / cargo 1.100.0, Python 3.12.7.
- **Bench:** `…\scratchpad\research-persist\bench` (Rust 2024, release, fat LTO, `codegen-units = 1`), built `--offline` against the worktree's `kaava-supervisor` with its vendored `vte` and `alacritty_terminal` patches. The dependencies were rusqlite 0.37.0 (`bundled`, SQLite 3.50.2), zstd 0.13.3 and windows-sys 0.61.2. The subcommands:
  - **`snap`:** each case is fed to `Engine::new(cols, rows)` in 4 KiB `feed_deferred` chunks, then `settle()`. Snapshot median of 9; zstd `bulk::compress` levels 1 and 3, median of 9; DPAPI of the zstd-1 output, median of 9; `Engine::restore` median of 5; then a byte compare of the restored engine's snapshot. The workloads:
    - "Claude-like": 7-line cycles of a coloured bullet, a dim gutter, two truecolor diff lines with backgrounds and 6–15 coloured words, box drawing, and a plain line;
    - "dense": each cell a random truecolor fg and bg.
  - **`dpapi`:** random data from 64 B to 16 MiB, median of 15, protect and unprotect, then the three failure cases.
  - **`gcm`:** CNG AES-256-GCM, median of 15. The DPAPI CPU split comes from `GetProcessTimes` before and after one 16 MiB protect (two runs: 375/732 and 359/739 ms CPU/wall). Reading lsass's CPU was not permitted (it showed empty).
  - **`sqlite`:** three fresh databases per `synchronous` value: 41 small `INSERT OR REPLACE`s, 21 single 150 KB blob replaces, 9 transactions of 20 blobs; WAL size before and checkpoint time after.
  - **`secdel`:** §4.4. 50 rows × (a title with the marker + 200 copies of the marker in a blob); the marker was counted with a byte search of each file after each step.
  - **`crash`:** a child `writer` process (WAL + NORMAL) commits two-row transactions of 1–200 KB in a loop. The parent kills it by its own handle after 150–550 ms (40 rounds), then checks `integrity_check` and that the two rows agree.
- **Size builds:** `…\research-persist\size-base` and `size-sql`, timed with `Measure-Command { cargo build [--release] --offline }` from clean.
- **Python:** `filewrite.py` (60 replaces of a 160 KB file through a temp file and `os.replace`, with and without `os.fsync`) and `secdel_cost.py` (200 replaces of a 150 KB blob with `secure_delete` OFF and ON, twice). Both ran with `python -I` and wrote only under `…\research-persist\data\`.
- **Raw output:**

```text
dpapi: 64 B 0.206/0.169 ms | 1 KiB 0.273/0.251 | 64 KiB 3.374/3.056 | 1 MiB 46.070/44.799 | 4 MiB 183.857/179.756 | 16 MiB 730.867/729.186; overhead 230 B
dpapi failures: wrong entropy 13, flipped byte 13, truncated 13
gcm: data key wrap 0.209 ms, unwrap 0.169 ms, wrapped 262 B; 1 MiB 0.200/0.175 ms; 16 MiB 2.764/2.579 ms; wrong aad 0xc000a002
dpapi 16 MiB: wall 732 ms, own CPU 375 ms (run 2: 764/359; run 3: 739/359)
sqlite OFF:    small 0.014 | blob 0.358 | 20 blobs 6.66 | wal 6802152 B | ckpt 0.43 ms
sqlite NORMAL: small 0.019 | blob 0.397 | 20 blobs 11.93 | wal 6802152 B | ckpt 0.46 ms
sqlite FULL:   small 0.449 | blob 0.808 | 20 blobs 10.83 | wal 6802152 B | ckpt 0.46 ms
crash: 40 kills mid-write, 0 bad, 23531 transactions committed
file replace 160 KB: 0.84 ms (p90 1.11), with fsync 1.39 ms (p90 1.58)
secure_delete blob replace: OFF 0.244 / 0.252 ms, ON 0.353 / 0.455 ms
build: trivial 1.4 s release / 0.4 s debug, 131584 B; + rusqlite bundled 13.0 s / 4.0 s, 1756672 B
```

## Appendix B: sources

- **Windows Terminal** at `bc5e242` (`https://github.com/microsoft/terminal/blob/bc5e242/…`):
  - `src/cascadia/WindowsTerminal/WindowEmperor.cpp`: L582–596 restore launch; L717 finalize at loop end; L1124–1130 last window kept; L1293–1304 `WM_QUERYENDSESSION` / `WM_ENDSESSION`; L1326–1359 the 5-minute layout autosave; L1361–1475 `_finalizeSessionPersistence`, file names, the elevated label, cleanup.
  - `src/cascadia/TerminalApp/TerminalPage.cpp`: L1629–1631 `inheritCursor`; L2322–2420 layout and workspaces; L3870–3904 `RestoreFromPath`.
  - `src/cascadia/TerminalApp/TerminalPaneContent.cpp`: L87–151, the pane's persisted arguments.
  - `src/cascadia/TerminalApp/Tab.cpp`: L569–629.
  - `src/cascadia/TerminalControl/ControlCore.cpp`: L1918–2031, `PersistTo` and `RestoreFromPath`.
  - `src/cascadia/TerminalControl/TermControl.cpp`: L1413–1484, L2544–2558.
  - `src/buffer/out/textBuffer.cpp`: L2450–2771, `SerializeTo` and `_SerializeRow`.
  - `src/cascadia/TerminalConnection/ConptyConnection.cpp`: L61, L258, L264–273.
  - `src/cascadia/TerminalSettingsModel/`: `ApplicationState.cpp` L16–22, L96–106; `FileUtils.cpp` L11–58; `TerminalSettingsSerializationHelpers.h` L281–290; `GlobalAppSettings.idl` L40–45.
  - Issues and PRs: [#961](https://github.com/microsoft/terminal/issues/961), [#16598](https://github.com/microsoft/terminal/pull/16598) (buffer restore, first in v1.21.1272.0), [#17022](https://github.com/microsoft/terminal/pull/17022), [#17179](https://github.com/microsoft/terminal/issues/17179), [#17274](https://github.com/microsoft/terminal/issues/17274), [#17334](https://github.com/microsoft/terminal/pull/17334), [#17714](https://github.com/microsoft/terminal/pull/17714), [#17883](https://github.com/microsoft/terminal/issues/17883), [#18525](https://github.com/microsoft/terminal/issues/18525), [#18623](https://github.com/microsoft/terminal/pull/18623), [#18757](https://github.com/microsoft/terminal/issues/18757), [#18912](https://github.com/microsoft/terminal/pull/18912), [#19341](https://github.com/microsoft/terminal/pull/19341), [#19526](https://github.com/microsoft/terminal/issues/19526), [#19546](https://github.com/microsoft/terminal/pull/19546), [#19804](https://github.com/microsoft/terminal/issues/19804), [#19805](https://github.com/microsoft/terminal/pull/19805), [#20765](https://github.com/microsoft/terminal/issues/20765).
  - Docs: [Startup settings](https://learn.microsoft.com/en-us/windows/terminal/customize-settings/startup).
- **SQLite:** [PRAGMA reference](https://www.sqlite.org/pragma.html) (synchronous, secure_delete, journal_size_limit, auto_vacuum, user_version), [Write-ahead logging](https://www.sqlite.org/wal.html), [How to corrupt an SQLite database](https://www.sqlite.org/howtocorrupt.html), [Internal versus external BLOBs](https://www.sqlite.org/intern-v-extern-blob.html). Also `sqlite3.c` 3.50.2 L49358–49420 (the Windows I/O retry), from `libsqlite3-sys-0.35.0` in the cargo cache; `libsqlite3-sys` `build.rs` L125–140 and L287–298; rusqlite 0.37.0 `inner_connection.rs` L119.
- **Microsoft:** [CryptProtectData](https://learn.microsoft.com/en-us/windows/win32/api/dpapi/nf-dpapi-cryptprotectdata), [CryptUnprotectData](https://learn.microsoft.com/windows/win32/api/dpapi/nf-dpapi-cryptunprotectdata), [CryptUpdateProtectedState](https://learn.microsoft.com/en-us/windows/desktop/api/Dpapi/nf-dpapi-cryptupdateprotectedstate) (stale master keys after an admin reset), [DPAPI backup keys on AD domain controllers](https://learn.microsoft.com/en-us/windows/win32/seccng/cng-dpapi-backup-keys-on-ad-domain-controllers), [Example C program: CryptProtectData](https://learn.microsoft.com/en-ie/Windows/Win32/seccrypto/example-c-program-using-cryptprotectdata), [HandlerRoutine](https://learn.microsoft.com/en-us/windows/console/handlerroutine) (shutdown and logoff signals reach only services; timeouts), [BCryptEncrypt](https://learn.microsoft.com/en-us/windows/win32/api/bcrypt/nf-bcrypt-bcryptencrypt).
- **Kaava:**
  - `crates/kaava-supervisor/src/engine/{mod.rs, snapshot.rs, cold.rs}`, `session.rs` (module docs), `conpty.rs` (`session_flags`), `pty.rs` (`restored`), `main.rs` (the console handler, `RAW_RING`);
  - `crates/kaava-ipc/src/{messages.rs, paths.rs}`;
  - `docs/plans/2026-11-23-headless-vt.md` (G6, G11, the persistence hook);
  - `docs/spikes/2026-11-22-terminal-spike-results.md` (the agents load);
  - `docs/research/2026-11-24-claude-terminal-signals.md` (titles).
