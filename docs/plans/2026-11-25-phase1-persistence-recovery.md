# Phase 1 · Persistence and session recovery: implementation plan

> **For Claude:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task by task.

**Goal:** Kaava survives a relaunch, a supervisor restart and a reboot, and a Claude tab that ended can be resumed with one click. In practice:
- **Sessions get a stable identity** that outlives the supervisor run, and the supervisor keeps one SQLite database, `state.db`, as their record.
- **The window, its tabs and its layout come back** after a relaunch, including the window's size and position. The hands-on test found these aren't remembered.
- **Each tab's last screen comes back,** encrypted at rest. A shell tab gets a new shell under its old screen, as Windows Terminal does. A Claude tab comes back ended, with its last screen and a Resume action.
- **A Claude tab is linked to its conversation, read-only,** through Claude Code's own per-process file. The link shows on the tab and the rail.
- **Resume runs `claude --resume <id>` in a fresh tab,** after checks that refuse every case where it would do harm.
- **A recovery brief** says what was happening: the last prompt and reply, the tool call in flight, the files touched, the git branch and the diff since the tab started, and the last screen.
- **The user controls what is kept:** a Clear button, expiry after 7 days, and a per-tab "don't save this tab's screen".

The two research docs this plan builds on, both read in full:
- `docs/research/2026-11-25-persistence-privacy.md` ("the persistence research"): §-numbers below with a **P** prefix (P§3.4) point there. Its policy rows are P1–P7.
- `docs/research/2026-11-25-claude-sessions.md` ("the Claude research"): §-numbers with a **C** prefix (C§6).

**The hard parity rule** (the user's, not provisional):
- Kaava starts `claude` exactly as the user asked for it: no added flags, no added environment.
- Kaava never edits Claude Code's config or anything under `~/.claude`.
- Linking a tab to its conversation is read-only.
- A user-clicked Resume that starts `claude --resume <id>` in a fresh tab is allowed, and so are its two variants below (Fork instead, Choose conversation…), each only on a click.

**Decided by the user:**
1. **Saved scrollback is encrypted at rest, expires after about 7 days, and has a Clear button.** The research refines DPAPI into key-wrapping, adopted here: one random 256-bit key per local day, wrapped by DPAPI (CurrentUser), and every record sealed with AES-256-GCM through Windows CNG (P§4.1).
2. **Well-known crates are allowed** (rusqlite with `bundled`, zstd, a file watcher if needed), each named with its build-time and binary cost ("New crates" below). No tools, no installers.
3. **Session recovery is the user's top priority.**

**Provisional decisions (provisional, user to confirm).** Each follows the researchers' recommendation. They are listed again, as questions, in "Questions for the user".
- **Persistence:**
  - **D1. Policy P1–P7 as proposed** (P§"Proposed policy"). Titles, alert text, recovery briefs, command lines and the last output lines are encrypted. Paths, ids, sizes, times, layout and settings stay plain.
  - **D2. Three restore modes,** as Windows Terminal's `firstWindowPreference`: *Nothing* (a fresh Claude tab, as today), *Tabs* (layout only) and *Tabs and screens*. **Default: Tabs and screens.**
  - **D3. Shell tabs** start a new shell at once, under the old screen, with WT's `[Restored <date> <time>]` line between. Kaava resets the old program's modes first.
  - **D4. Claude tabs** come back ended, with their last screen and a Resume action. Kaava never starts `claude` by itself.
  - **D5. A per-tab "Don't save this tab's screen"**, with a per-project default.
  - **Deferred:** relaunch after a Windows Update restart (`RegisterApplicationRestart`), and a hidden window in the supervisor to hear the end of the session itself.
- **Claude:**
  - **D6. Link through `~/.claude/sessions/<pid>.json`,** matched on the PID and the process creation time, with `claude agents --json` as the fallback. On any mismatch the tab shows "not linked", and Resume becomes **Choose conversation…**, which opens `claude --resume`'s own picker in a fresh tab.
    - **Changed 2026-11-27 (hands-on):** Choose conversation… opens **Kaava's own picker** instead: the folder's conversations, read-only from Claude's transcripts (each file's first 64 KiB and last 16 KiB only), newest first, with a search box and the arrow keys. Each shows its first prompt, when it was last active, its branch and its size. A pick runs exactly `claude --resume <id>` through Resume's checks (`resume_agent`'s `conversation`). The empty project's screen offers it too ("Resume a conversation…", only when the folder has conversations; `resume_in`). Claude's own picker stays the fallback for a supervisor without `conversations`. The prompts are shown in the picker only: never stored, sealed, logged or sent to the phone.
  - **D7. Resume's folder** is the latest one Claude recorded, else the tab's start folder.
  - **D8. Never a second writer.** If the conversation is live elsewhere: switch to its Kaava tab, or offer **Fork instead** (`--resume <id> --fork-session`).
  - **D9. The old screen stays as a dismissable, read-only "before" view.**
    - **Changed 2026-11-27** (see "Decided 2026-11-27 (the user): Resume reuses the tab" below): the before view is no longer a tab. The old screen stays readable under the reused tab's **Brief**: its last screen (as text, selectable) and its recovery brief, one click away. There is no "Before · " tab and no Dismiss.
  - **D10. Never `--continue`.**
  - **D11. Store only ids, offsets and the brief,** never copies of transcript content.
  - **Deferred:** isolating a running session with `--resume <id> --fork-session` from a new worktree goes with the repo-safety work.

**Decisions made here** (coordinator, under the user's delegation; also in "Questions for the user"):
- **D12. Clear, expiry and the don't-save toggle come right after the screens are saved and restored (Task 9), before the Claude work.** The user's list put them eighth. Moved so that no build ever saves screens for days without a way to clear them. It is about a day of work, and the Claude tasks don't depend on it.
- **D13. A resumed Claude conversation gets a fresh tab, with a new session key, next to the old one.** The old tab stays as the "before" view (D9) until dismissed. The persistence research (P§5.3) had the resumed process replace the tab's. The user's rule says "a fresh tab", and the before view needs its own saved screen, so it keeps the old key.
  - A shell continued after a relaunch keeps its tab and its key (D3), as WT keeps a pane's GUID.
  - **Changed 2026-11-27:** the resumed session still has its own new key, but it takes the old tab's place (below).
- **D14. The Claude frame is not flattened into the main buffer** (P§5.2's `snapshot_flattened`). Resume runs in a fresh tab, so nothing would overwrite the old frame.
- **D15. A `claude` typed inside a shell tab is not linked.** It is a grandchild of the console, not Kaava's child, so the PID match does not apply. Matching descendants is deferred.
- **D16. The theme and ambient light stay mirrored in `localStorage`** as a paint cache, so the first paint is right before the supervisor answers. `state.db` holds the truth. Recent folders, the layout and the split move out of `localStorage` for good.
- **D17. No alerts are persisted in this plan.** After a reboot no process is still waiting, so there is no Needs you left to keep. Unseen Done and Failed surviving a reload stay deferred (the Kaava look's "Deferred" table) to the step after this.
- **D18. The marker line is written only to a main-screen stream.** A stream that ended on the alternate screen (Claude Code's fullscreen frame) gets none, because the line would scroll the frame. Its strip says when it was saved.

**Decided 2026-11-27 (the user): Resume reuses the tab.** Asked hands-on: "can I restore in that same terminal with a click?" Resume no longer opens a second tab beside a "Before · " one (D9, D13 as first built):
- The resumed session takes the old tab's **place**: the same position in the row, the same split pane (Watch only and the typing pane as they were, another project's parked split too), the same **chip**. It is shown if the old one was. A Resume from the phone does the same, and never takes the window's shown tab away.
- The old screen stays readable under the tab's **Brief**: its last screen as text and its recovery brief, kept in the window's memory for the new tab ("Before this Resume"). Once that brief is in, the old session is closed at the supervisor (what Dismiss did, done for the user), so it does not come back as an ended tab. After a relaunch the tab shows its own saved screen; the before view is not kept across it.
- The parity rules are unchanged: exactly `claude --resume <id>` (or `--fork-session` when the user picks Fork), never `--continue`, the same checks, and nothing starts without the click.
- Resumed into another folder (a moved conversation), it is that folder's project's tab: the old tab leaves its pane and the new one is shown as a fresh tab is.

**Decided 2026-11-27 (the user): Quit Kaava.** The user's words: "we need an easy way to exit kaava too." Closing the window still leaves the supervisor and its sessions running, on purpose. What was missing was a way to quit completely.

- **Quit Kaava…** is the last row of Customize. **Ctrl+Q** opens it too, but only outside the terminal (DESIGN §9 "chrome only", as Ctrl+1…9).
  - Plain Ctrl+letter always reaches the PTY, so Ctrl+Q is not an `appKey`. It is `appkeys.ts` `chromeKey`, and main.ts looks at it only for a key-down whose target is not in an `.xterm`.
  - In the terminal Ctrl+Q stays the shell's (XON), as in Windows Terminal: `decideKey` gives exactly today's decision for it, split or not, kitty or not.
- **The dialog** (`ui/Quit.tsx`, its own chunk, 1.15 KB gzip with `quit.css?inline`) names the live tabs ("Alpha: S01 · Claude") and offers three choices:
  - **Keep sessions running:** the window closes, as its X does (screens flushed first). The supervisor and its sessions run on.
  - **End all sessions and quit:** sends the protocol's existing `shutdown`. The supervisor does what it does at any stop: it stops accepting, waits for spawns under way, then `kill_all` ends its own sessions. Each session's exit saves its screen (`record_exit`, only if it changed). The state file is closed cleanly, the endpoint file is removed, and the process exits.
    - The window closes when its socket closes, or after `QUIT_WAIT_MS` (10 s) whatever happens; the supervisor's stop goes on without the window.
    - While quitting, a closed socket looks for no supervisor and launches none.
    - The next launch offers the tabs back, ended, with their last screens and Resume, as after any stop.
  - **Cancel** sends nothing.
  - With no live session, only **Quit** (and Cancel): it sends `shutdown` too, so nothing of Kaava is left running.
- **The first-close note.** It is shown **at the next launch**, not on close: in a closing window it could only be shown by holding the close up, and closing is never delayed.
  - The first time the window is closed with the X while sessions run, `set_setting quit_note due` goes out with the flush, and the window closes in the same turn.
  - The next launch's `state` carries `quit_note: due`. The note shows once, bottom right, never taking the keyboard: "Sessions are still running. Quit Kaava… ends them." `quit_note: seen` is written at once.
  - **Keep sessions running** also writes `seen`, since the user has just seen the choice.
  - `quit_note` is on the supervisor's settings allow-list (`due` or `seen`, nothing else) and comes back with the state, as `tour_seen` does. The bridge refuses `set_setting`, as before. No protocol variant was added.
- **No tray icon** for now.
- **Parity:**
  - The only thing ended is the supervisor's own sessions, through the stop path it already had: no other process is looked for or ended, and nothing runs git.
  - `state_sessions.rs` checks it live: after a client's `shutdown`, every process of the session's tree has exited, the supervisor is gone, and the next run lists the tab ended (not lost) with its last screen.
- **Tests:**
  - `quit.main.test.ts`, on the real main.ts (against the main.ts before it, 7 of its 9 tests failed):
    - the row and its key;
    - only live tabs named;
    - `shutdown` exactly, and no close until the socket closes;
    - no reconnect;
    - the wait's boundary (not a millisecond early);
    - Keep flushes and closes;
    - Cancel sends nothing;
    - no live session, only Quit;
    - Ctrl+Q in and out of the terminal;
    - the note written as `due`, with the window closed in the same turn; nothing when seen or with nothing running; shown once the next launch and `seen` written.
  - `appkeys.test.ts`: every key and modifier, of which only Ctrl+Q's key-down is a chrome key, and the PTY keeps it.
  - `records.rs`: `quit_note` takes `due` or `seen` and nothing else, is kept as one row, and comes back with the state.
- **Mutants, by hand, 13 of 13 caught:**
  - a closed socket while quitting reconnects;
  - End sends no `shutdown`;
  - End closes the window at once;
  - no fallback wait;
  - Ctrl+Q taken in the terminal;
  - the note is written with no live session;
  - the note is shown but `seen` is not written;
  - Ctrl+Shift+Q is taken too;
  - Keep ends the sessions;
  - the X waits before closing;
  - the dialog names ended tabs;
  - `quit_note` takes any word;
  - `quit_note` is not given back.
- **In the main bundle:** the row, the key, the quit and the note's trigger: +0.48 KB gzip (183.55 to 184.03 KB of 190).

**Architecture:**

```
desktop (Tauri + WebView2)                          kaava-supervisor
┌─────────────────────────────┐   127.0.0.1 WS     ┌───────────────────────────────────────────────┐
│ main.ts  store.ts  status.ts│ ◀── protocol-v1 ──▶│ server.rs ─ session.rs (SessionManager)        │
│  restore.ts (planRestore)   │   + "persist"      │   │  per session: key (UUID), engine, saver    │
│  persist.ts (pure)          │   + "agent_link"   │   │  state: dirty offset, heavy, save_screen   │
│ ui/: TerminalStrip, Rail,   │                    │   ▼                                            │
│      Customize, Brief       │                    │ state/ ── one persistence thread (below normal)│
│ src-tauri: placement.rs,    │                    │   saver.rs: idle 2 s · 30/60 s · exit · flush  │
│   end_session.rs            │                    │   seal.rs: day keys (DPAPI) + AES-GCM (CNG)    │
└─────────────────────────────┘                    │   db.rs: rusqlite, WAL, one connection ──▶ state.db
                                                   │ agents/claude/ (read-only)                     │
   ~/.claude/sessions/<pid>.json ──(dir_watch)────▶│   link.rs · pidfile.rs · folder.rs             │
   ~/.claude/projects/<folder>/<id>.jsonl ─(read)─▶│   transcript.rs (tail) · brief.rs              │
   git (read-only wrapper, git.rs) ◀──────────────│   resume.rs: the only builder of --resume      │
                                                   └───────────────────────────────────────────────┘
```

- **The supervisor owns the state** (P§rec. 1). It is the long-lived process, it knows the sessions, and kaava-native will be a second client of the same state. The UI reads and writes layout and placement through new messages.
- **One writer.** One rusqlite connection, owned by one persistence thread at below-normal priority. Everything else sends it work over a channel. Only the snapshot itself is built under the `sessions` lock (≤ 2 ms, G6); zstd, sealing and the write run on the persistence thread.
- **No timer while nothing changes.** The saver arms one deadline, the earliest of the dirty sessions'. With nothing dirty, nothing is armed, as with the signals timer.
- **The Claude adapter is an adapter.** `agents/claude/` implements `detect`, `resume_spec` and `brief` behind `agents::AgentAdapter` (P§5.3's sketch), so Codex or Gemini CLI can be added the same way (ROADMAP, "Later"). The persistence layer stores links and sealed briefs, and knows nothing about Claude.
- **Everything new on the wire is additive,** behind two `welcome.features`, and opt-in per connection. A `protocol-v1` client (kaava-native M1) never sees a restored session, a link or a new field it didn't ask for.

**New crates, and what they cost:**

| Crate | Why | Build time | Binary | Notes |
|---|---|---|---|---|
| `rusqlite = { version = "=0.37.0", features = ["bundled"] }` (pulls `libsqlite3-sys` 0.35.0, SQLite 3.50.2, and `cc`) | `state.db` | **+11.6 s** clean release, +3.6 s clean debug (measured, P§2.6); 0 on incremental builds. **Measured again (Task 2):** +17.9 s and +31.2 s over two rounds of the supervisor's fat-LTO profile | **+1.6 MB** (measured, P§2.6). **Measured again:** +2.0 MiB (2 092 544 bytes) on the supervisor | Compiles the 9 MB `sqlite3.c` with MSVC, which the build already needs. In the cargo cache. `LIBSQLITE3_FLAGS` trimming is not worth it (P§2.6) |
| `zstd = { version = "=0.13.3", default-features = false }` (pulls `zstd-sys`, compiles libzstd) | snapshots stored 7× smaller (P§3.2) | **Measured (Task 7):** −3.3 s and +0.7 s over two rounds (within the noise). Budget ≤ +15 s clean release: **within** | **+0.72 MiB** (759 296 bytes). Budget ≤ +1 MB: **within** | `default-features = false` drops the legacy decoders. Level 1 only. In the cargo cache. If it is over budget, Task 7 stops and asks |
| windows-sys feature `Win32_Security_Cryptography` | DPAPI (`CryptProtectData`) and CNG (`BCryptEncrypt`, `BCryptGenRandom`) | none: windows-sys is already a dependency | `bcrypt.dll` and `crypt32.dll` are Windows' own | No new crate |
| A file watcher | — | — | — | **None needed.** `crates/kaava-supervisor/src/dir_watch.rs` (`FindFirstChangeNotificationW`, the endpoint keeper's) already watches one folder's files with no polling. It watches `~/.claude/sessions/` too |
| Migrations | — | — | — | Hand-rolled on `PRAGMA user_version` (about 30 lines, P§2.5). `rusqlite_migration` is not added |

Measured on this machine (Task 7; clean `--profile release-supervisor` builds of the supervisor, one after another, two rounds, nothing else building): the branch point 31.5 s / 28.9 s and 2 103 296 bytes; with rusqlite 49.4 s / 60.1 s and 4 195 840 bytes; with rusqlite and zstd 46.1 s / 60.8 s and 4 955 136 bytes.

Nothing is added to the desktop: no npm package, no Rust crate. The Tauri side uses Tauri's own monitor and window calls, and declares the two Win32 functions it needs by hand, as `lib.rs` already does.

**Scope:** Windows only. Claude Code and PowerShell tabs, as today.

**Out of scope:** see "Deferred" at the end.

---

## Performance, safety and parity gates

Each gate is measured in Task 0 (the baseline, at this plan's branch point) where it has a baseline, and again in Task 13. "Points" are % of one core. CPU gates are medians of 4 rounds, alternating the baseline and new bins round by round, with `scripts/ui-perf.ps1` as the Kaava look did. A FAIL blocks the merge, or gets a recorded deferral with the user's agreement.

The CPU budget: the persistence research estimates saving at **about 0.1 % of a core** under the agents load (P§3.4), and the link watcher should add less. The budget is **+0.3 points**, three times the estimate, because the UI figure alone moves about 1 point from run to run (the Kaava look, Task 13).

| # | Gate | Budget | Baseline | How |
|---|---|---|---|---|
| E1 | **CPU, whole app,** the agents load (`whole`: 8 claude-like + 1 flood) and the `signals` case (8 Claude stand-ins that also write pid files, plus the flood), saving and linking on | overhead ≤ baseline **+ 0.3** points; supervisor ≤ **+ 0.3**; UI ≤ **+ 0.2** | Task 0 | `ui-perf.ps1 -Case whole,signals -Rounds 4`, alternated bins |
| E2 | **Idle costs nothing.** 9 shells at their prompt, 60 s after their last save | supervisor **0 saves and 0 saver wakeups** in 60 s; supervisor context switches/s ≤ baseline + 1; UI as K2 (0 frames, 0 recalcs unfocused) | Task 0 | the saver's counters (test hook); `ui-perf.ps1 -Case idle,idlewake` |
| E3 | **Save cost.** One save of a 10 000-line Claude-like session; a flood tab holding lines back | under the `sessions` lock **≤ 2 ms** (G6), ≤ 7 ms for a flood tab (measured 5.4–5.8, P§3.4); off the lock (zstd + GCM + SQLite) **≤ 3 ms** median; echo within G3 during saves (idle p95 ≤ 1 ms, p99 ≤ 5; flood p95 ≤ 15, p99 ≤ 50) | research numbers | `kaava-state-bench` (new); `kaava-echo-bench --scenario flood` with saving on |
| E4 | **Startup stays flat** with 20 restored sessions of 10 000 lines (P§B1) | launch to first drawn output **≤ baseline + 150 ms**; the supervisor's open, migrate and key unwrap **≤ 20 ms** (plus `quick_check` after an unclean end, ≤ 60 ms for a 64 MiB file); a restored tab's first show **≤ 50 ms** (G7) | Task 0 (no restore) | `ui-perf.ps1 -Case startup,g7` with a prepared scratch state dir |
| E5 | **Crash safety.** Kills in the middle of writes | **0** databases failing `integrity_check`; **0** half-written transactions (a session row and its snapshot always agree); each restored snapshot equals one that was committed | (new) | 40 kills of `kaava-test-state-writer`; 40 kills of the real supervisor under the agents load (Task 13) |
| E6 | **Restore fidelity** | byte-exact engine round trip through store, seal, open and load for every committed fixture and the torture prefix; `snapshot::audit` passes on every loaded stream; xterm.js shows the same screen: **0 differing cells**, cursor, modes and title equal | G11 | `snapshot_fixtures.rs` extended; the `xterm-dump.mjs` differential on restored streams |
| E7 | **A continued shell is clean** | cursor below the marker line; after the reset, the engine's modes equal a fresh engine's: **0** modes of the dead program left on | (new) | e2e with `kaava-test-cpr` and `kaava-test-ctrl-report` |
| E8 | **Privacy: no plaintext secret.** A marker string put in a session's output, its title, a brief and a command line | **0** occurrences (UTF-8 and UTF-16LE) in `state.db`, `-wal`, `-shm` and `supervisor.log` at any point; after Clear and after expiry also **0** occurrences of any 32-byte window of the cleared ciphertexts | (new) | `state_privacy.rs` greps the raw files |
| E9 | **Privacy: no transcript content stored** | after linking and briefing every fixture, every sealed value decrypted holds nothing from the fixtures beyond the brief's capped items; plain columns hold only ids, paths, offsets and numbers | (new) | `claude_brief.rs`, decrypting every sealed column |
| E10 | **Tests never open the real state** | the guard refuses `%LOCALAPPDATA%\Kaava\state.db` from a test build or under `KAAVA_TEST=1`, and the real `~/.claude` likewise; a test proves each refusal | (new) | `state_guard.rs` |
| E11 | **Linking: the 18-case matrix** (L1–L18, Task 10) | **18 of 18 right; 0 wrong links.** A wrong link fails the gate outright: "not linked" is the only allowed failure | (new) | unit tests over the fixtures; a live e2e test with a fake Claude that writes its own pid file |
| E12 | **No false Needs you from the pid file** | the signals replay unchanged (5 of 5 Needs you, 5 of 5 Done, 8 of 8 working spells, 0 false), with pid-file statuses injected at every sample, out of phase included | 5/5, 5/5, 0 false | `signals.replay.test.ts` extended |
| E13 | **Resume** | each bad case refused with its reason; the good case spawns exactly `[claude.exe, "--resume", <id>]` in exactly the recorded folder string; Fork exactly `--resume <id> --fork-session`; Choose exactly `--resume` | (new) | `claude_resume.rs`; e2e with the fake Claude printing its argv |
| E14 | **Parity** | a user-started `claude` gets args `[]` and exactly the user's environment; `--resume` and `--fork-session` appear only in `resume.rs`; `--continue` and `--session-id` appear nowhere in the supervisor outside tests; nothing under the Claude folder is written; every existing test passes with its assertions unchanged | all pass | `parity_claude.rs`; the fake Claude's tree hash; `cargo test`, `pnpm test` |
| E15 | **Window placement** | size, position, maximized state and monitor restored **exactly** (±0 px at the same scale) across a relaunch; a saved rectangle that is off every monitor is moved onto one; the window is shown once, already placed | (new) | `placement.rs` unit tests; a scratch-identifier e2e reading `GetWindowPlacement` |
| E16 | **Disk** | stored snapshots ≤ **64 MiB** (oldest ended sessions dropped first); writes under the agents load reported and **≤ 400 MB an hour** with the WAL | (new) | the saver's counters over a 10-minute agents run |
| E17 | **Footprint** | supervisor private bytes, 20 sessions, ≤ 130 MiB (G5); UI JS ≤ +10 KB gzip; CSS ≤ +2 KB | G5 79 MiB; K7 | `kaava-echo-bench --scenario agents`; `vite build` sizes |

Notes:
- **E1's `signals` case gains pid files.** `kaava-loadgen`'s `claude-signals` mode (the Claude stand-in) writes a pid file with a status change about once a second when started with a sidecar naming a scratch Claude folder (Task 10). E1 therefore includes the watcher's cost.
- **E5 cannot test a power cut.** WAL with `synchronous=NORMAL` may roll back the last transaction after one (P§2.1). That costs at most what the next save would have written.
- **E16's write volume:** a busy shell with full history writes about 160 KB a save (P§3.4). The agents load's 8 claude-like sessions are scrolling output, not Claude's fullscreen frame, so this load is the heavy case: about 155 MB an hour, twice that with the WAL. If E16 fails, a session whose last save was over 100 KB backs off to 120 s (P§3.4).
- **E1 and E2 on main `4ac6539` (Tasks 10-11; measured by the Kaava look's round of 2026-11-25, its plan has the tables).** E1's figures are against `008bf9a`, the bin before Tasks 10-11, with polish 2 and 3 and the multi-pane layouts between them.
  - **E1 `whole`, 8 alternated rounds:** overhead −0.71, supervisor +0.04, UI −0.49: **PASS**. The first 4 rounds alone had overhead +0.66 and supervisor +0.34, and the next 4 −0.90 and −0.38. That is the noise this budget sits in.
  - **E1 `signals`, with pid files:** overhead −0.80, supervisor **+0.20**, UI −0.85: **PASS**.
  - **E2:** supervisor context switches 0.05 a second against 0.08 (`idlewake`), so the link and watch threads add no wakeups; UI as K2: **PASS**. The saver's counters wait for Task 7.

---

## Protocol (additive; behind `welcome.features`)

Two features. A client sends none of these unless its `welcome` lists the feature, and the supervisor sends none of the new messages to a connection that didn't opt in.

**`FEATURE_PERSIST = "persist"`** (Tasks 1, 4, 6, 7, 8, 9):
- `SessionInfo` gains, each optional, `#[serde(default, skip_serializing_if = …)]`:
  - `key: Option<String>`: the session's UUID, stable across runs (Task 1). Sent to every client: a v1 client ignores it.
  - `restored: Option<Restored>` with `saved_at` (Unix ms), `screen` (`saved`, `none`, `off`, `expired`, `unreadable`, `damaged`) and `lost` (ended with an earlier supervisor run). Present only on a session restored from `state.db`.
  - `save_screen: Option<bool>`: sent only when false.
- `ClientMsg::LoadState { client }` → `ServerMsg::State { restore_mode, retention_days, window, tabs, layout, settings }`. It also opts the connection in: from then on its `sessions` lists include restored sessions, which other connections never see.
- `ClientMsg::SaveWindow { client, placement }` and `ClientMsg::SaveLayout { client, tabs, layout }`. No reply.
- `ClientMsg::SetSetting { key, value }`, for an allow-list of keys. No reply.
- `ClientMsg::Reopen { session_id }`: continue a restored shell under its screen (Task 8). Replies `Spawned`, with the same `key`.
- `ClientMsg::Flush` → `ServerMsg::Flushed`: every dirty session saved, synchronously.
- `ClientMsg::SetSaveScreen { session_id, on }` and `ClientMsg::SetProjectSaveScreens { path, on }`. No reply.
- `ClientMsg::ClearSaved { session_id: Option<SessionId> }` → `ServerMsg::Cleared { session_id }`.
- `ClientMsg::Kill` on a restored session removes it and every row it has, as `Kill` already removes an exited session from the list.

**`FEATURE_AGENT_LINK = "agent_link"`** (Tasks 10, 11, 12):
- `ClientMsg::WatchLinks` → `ServerMsg::Link { session_id, state, conversation?, status?, waiting_for? }` for every agent session, at once and on each change. `state` is `pending`, `linked` or `not_linked`. `status` is the pid file's `busy`, `waiting` or `idle`, only while the process lives.
- `ClientMsg::ResumeCheck { session_id, mode }` → `ServerMsg::ResumeCheck { session_id, mode, ok, reason?, folder?, live_session_id? }`. `mode` is `resume`, `fork` or `choose`. The UI uses it for the confirmation and the buttons.
- `ClientMsg::ResumeAgent { session_id, mode, folder }` runs the checks again, atomically with the spawn. It replies `Spawned` (with `resumed_from`, the old key), or `ServerMsg::ResumeRefused { session_id, mode, reason, live_session_id?, folder? }`.
  - **The name is not `Resume`:** `ClientMsg::Resume` already means "stream this paused session again".
- `ClientMsg::Brief { session_id }` → `ServerMsg::Brief { session_id, brief }`.

Every message goes into `crates/kaava-ipc/fixtures/*.json`, with contract tests in both directions, and a test that a v1-shaped `SessionInfo` still deserializes (the Kaava look's Task 2 pattern).

---

## Schema (migration 1)

The persistence research's sketch (P§2.4), with these changes:
- **No `alerts` table yet** (D17).
- **`sessions` gains:**
  - `resumed_from` (D13);
  - `pid` and `proc_start` (the child's, for the link);
  - `spawn_head` and `spawn_branch` (git at spawn, for the brief);
  - `cmdline_sealed` (P2);
  - `last_saved_offset`.
- **`agent_links` becomes a history:** `(session_uuid, seq)` as the key, with these columns:
  - `conversation_id`, `cwd` (as Claude recorded it), `source` (`pidfile` or `agents_json`), `detected_at`;
  - `transcript_path`, `transcript_offset`;
  - `brief_sealed`, `brief_at`.

  Each new id from `/clear`, `/resume` or a fork is a new row. The brief and the Spy use the history (C§"The recommended linker", step 3).

Every open sets `journal_mode=WAL; synchronous=NORMAL; foreign_keys=ON; secure_delete=ON; temp_store=MEMORY; journal_size_limit=8388608`. `auto_vacuum=INCREMENTAL` is set at creation, before the first table. The busy timeout stays at rusqlite's default of 5 s.

---

## Conventions for every task

As in the previous plans:
- Paths are relative to the repo root. The shell is PowerShell 5.1: chain with `;` and `if ($?) { … }`, not `&&`.
- **Tests must earn their pass:** real output, a boundary and a failing case, never a value the test made itself. Each new test is seen failing first. Each task's core is mutation-checked: break the code on purpose and watch a test fail. Each task lists the mutants to kill. No snapshot tests of rendered markup.
- **Existing tests keep their assertions.** A change to an existing test (a constructor gaining a field, a list of messages or features gaining one) is called out in its task.
- **Never build into the user's `target\` while their Kaava runs from it:** `$env:CARGO_TARGET_DIR = "$env:TEMP\kaava-p1-target"` for every Rust build and test.
- **Never touch the user's state:**
  - every test and every run that starts a supervisor sets `KAAVA_STATE_DIR` to a scratch folder and `KAAVA_TEST=1`;
  - Claude's folder is a scratch folder too (`KAAVA_CLAUDE_CONFIG_DIR`, Task 10);
  - never `%LOCALAPPDATA%\Kaava`, never the user's `~/.claude`, never the user's running Kaava or its supervisor.
- **No real Claude prompts.** The fixtures from the Claude research and a fake Claude (Task 10) cover every test. Real Claude is used only in the hands-on round, by the user.
- **Desktop runs** for measuring or hands-on use the scratch identifier `ai.kaava.desktop.g7test`, built with `ui-perf.ps1 -BuildOnly` into the scratch target.
- Commit per task. Each task gets an "As built" note when it is done, as in the Kaava look plan.

Verification commands used below:
- **TS:** `cd apps\desktop; pnpm test; if ($?) { pnpm typecheck }`
- **Rust:** `$env:CARGO_TARGET_DIR = "$env:TEMP\kaava-p1-target"; $env:KAAVA_TEST = "1"; cargo test -p kaava-ipc; if ($?) { cargo test -p kaava-supervisor }; if ($?) { cargo test -p kaava-desktop }`

---

### Task 0: The baseline, and the harness cases this plan needs

**Files:**
- Modify: `apps/desktop/scripts/ui-perf.mjs`, `ui-perf-lib.mjs`, `ui-perf-lib.test.mjs`, `scripts/ui-perf.ps1`
- Modify: `apps/desktop/src/main.ts` (one mark, `kaava:first-output`, when the first tab first draws output)
- Modify: this plan ("Baseline" below)

**Built:**
- **Two new harness cases:**
  - `startup`: launch to `kaava:first-output`, with a given scratch state directory, which may be prepared;
  - `idlewake`: the supervisor's context switches a second over 60 s idle, from `Get-Counter '\Thread(kaava-supervisor*)\Context Switches/sec'`. Windows' own counters: nothing to install.
- **The baseline** of E1, E2, E3's echo, E4 (no restore), E17, K2 and K3, from a bin built at this plan's branch point plus the mark.

**Not built:** the `restore20` state for E4 (Task 8 prepares it), the kill harness (Tasks 2 and 13).

**Steps:**
1. Failing tests in `ui-perf-lib.test.mjs`:
   - the startup verdict at exactly the budget (pass) and one unit over (fail);
   - a context-switch series whose counter resets mid-sample is an error, not a negative rate.
2. Add the mark, the cases and the parser.
3. Mutants: the verdict strict at the budget; the reset counted as a negative rate; `startup` timed from the window's show instead of the launch.
4. Build the baseline bin and run `-Case whole,signals,idle,idlewake,startup,g7,echo,bundle -Rounds 4`. Write the numbers below.

**Gate:** none of its own; it sets the baseline every other gate is measured against.

**Verification:** `cd apps\desktop; pnpm test -- ui-perf-lib`; the harness produces one JSON with every number, and the user's own Kaava keeps running.

**Commit:** `perf(harness): startup and idle-wakeup cases; the Phase 1 persistence baseline`.

**Baseline:** **measured** (2026-11-25, 05:50-06:50, the PC otherwise quiet), in the same series as the gates after Task 9 and the review's fixes: see "Gates measured after Task 9" below. The bins alternated round by round, as planned.
- **The bin:** `%TEMP%\kaava-p1\bin-baseline-9d5847a`, built from `%TEMP%\kaava-p1\src-9d5847a` (an export of 9d5847a, this plan's branch point, with Task 0's `kaava:first-output` mark applied, as `BASELINE.txt` there says) by `.\scripts\ui-perf.ps1 -Scratch kaava-p1 -BuildOnly -Label baseline-9d5847a -Source $env:TEMP\kaava-p1\src-9d5847a`, into the scratch target `%TEMP%\kaava-p1-target`. **Built** (its `commit.txt` says what it is); the first try found `-Scratch` replaced by its own path (PowerShell's names ignore case), fixed in Task 0's harness.
- **The run, in the quiet window:** `.\scripts\ui-perf.ps1 -Scratch kaava-p1 -Bin $env:TEMP\kaava-p1\bin-baseline-9d5847a -Case whole,signals,idle,idlewake,startup,g7,echo,bundle -Rounds 4`. E1, E2 (`idle`, `idlewake`), E3's echo, E4 (`startup`, no restore), E17 (`bundle`), K2 and K3: not measured yet.

**As built (Task 0):**
- **`-Scratch`** (default `kaava-look`) names the harness's scratch folder and its cargo target (`%TEMP%\<Scratch>-target`), so this plan's bins and runs never share the Kaava look's, which another agent may be using.
- **`startup`:** one shell; `ui-perf.ps1` reads the wall clock just before it starts the desktop, and the driver reads the page's `kaava:first-output` mark as `performance.timeOrigin + startTime` (`ui-perf-lib` `startupMs`), so the launch, not the page's own start, is the reference. `-StartupState <dir>` seeds the run's state folder (Task 8's `restore20`).
- **`idlewake`:** `idle`'s 9 shells; no driver. Every `-IdleWakeEvery` (5 s) for `-IdleWakeSeconds` (60 s) the script reads Windows' own Thread counters raw (`Context Switches/sec` with `ID Thread` and `ID Process`, through .NET's `PerformanceCounterCategory`, the data `Get-Counter` reads), only this run's supervisor's threads (the user's own supervisor has the same name), and `ui-perf-lib` `switchRate` counts each thread between the samples it is in. A count that goes backwards is an error.
- **The mark** is made once per page, when the first output a shown tab received has been parsed and the next frame drawn (`main.test.ts`).
- **Tests and mutants:** `ui-perf-lib.test.mjs` (startup at exactly baseline + 150 ms passes, 1 ms over fails; a reset counter is an error); `main.test.ts` (the mark: once, for a shown tab, not for an empty frame). Mutants killed: the verdict strict at the budget; the reset counted as a negative rate; startup timed from the page's start; the mark for a hidden tab, on an empty frame, on every frame, never.

---

### Task 1: Stable session keys

`SessionId` is a `u32` counter that restarts with every supervisor run (`session.rs`, `next_id`). Persisted sessions need a key that doesn't (P§rec. 7).

**Files:**
- Modify: `crates/kaava-ipc/src/messages.rs` (`SessionInfo.key: Option<String>`; `FEATURE_PERSIST`, listed in `welcome` only from Task 4 on), `crates/kaava-ipc/fixtures/server_msgs.json`, `crates/kaava-ipc/tests/contract.rs`, `server_contract.rs`
- Modify: `crates/kaava-supervisor/src/session.rs` (a UUID v4 per session at `spawn`, from the `uuid` crate already in the build; a `run_id` per `SessionManager`)
- Modify: `apps/desktop/src/protocol.ts` (`key?: string`; `isSession` accepts it absent or a UUID string), `protocol.test.ts`

**Built:** every new session has a key, sent in `spawned`, `sessions` and `attached`. A run id for the manager.

**Not built:** anything that stores the key (Task 4).

**Steps:**
1. Failing tests:
   - Rust:
     - two sessions get different keys, and a key is a canonical lowercase UUID v4;
     - a v1-shaped `SessionInfo` (a local copy without the field) reads a message that has `key`;
     - one without `key` reads as `None`.
   - e2e (`server_e2e.rs`): `spawned` and `sessions` carry the same key for a session.
   - TS: the key is parsed when it is a UUID; `5`, `null` and `"abc"` are rejected; an absent key is accepted.
2. Implement.
3. Mutants: the key taken from the `u32` id; the same key reused for every session; `skip_serializing_if` dropped; `isSession` accepting any string.

**Gate:** E14's "existing tests pass" (the `SessionInfo` literals in existing tests gain `key: None`: construction only).

**Verification:** Rust; TS.

**Commit:** `feat(protocol): sessions carry a stable key (UUID), additive`.

**As built (Task 1):**
- `SessionInfo.key`: a canonical lowercase UUID v4 from `uuid::Uuid::new_v4()` at `spawn` (`session::new_key`), sent in `spawned`, `sessions` and `attached`; left out when absent. The manager's `run_id` is a UUID v4 of its own.
- The desktop accepts a key only as a canonical lowercase UUID (`protocol.ts` `isUuid`), any other value makes the message not a session.
- **Tests:** `server_e2e.rs` `sessions_carry_a_key_no_other_session_or_run_shares` (two sessions, `spawned` / `sessions` / `attached`, and a second run's session 1); `session.rs` unit tests (the run id, 256 keys' digits all vary); `server_contract.rs` (a v1 `SessionInfo` reads a keyed one; no key reads `None` and is sent without the field; a number is refused); `protocol.test.ts`.
- **Mutants:** Rust, 4 of 4 killed: key from the u32 id; one key for every session; a constant run id; key sent as null when absent.

---

### Task 2: `state.db`, owned by the supervisor

**Files:**
- Modify: `crates/kaava-supervisor/Cargo.toml` (`rusqlite = { version = "=0.37.0", features = ["bundled"] }`)
- Create: `crates/kaava-supervisor/src/state/mod.rs` (the `Store` handle and its channel), `state/db.rs` (open, pragmas, migrations, the writer thread), `state/guard.rs` (the test guard), `state/migrations/0001_init.sql` (the schema above)
- Create: `crates/kaava-supervisor/tests/helpers/state_writer.rs` (`kaava-test-state-writer`: commits two-row transactions of 1–200 KB through `Store` in a loop), `tests/state_crash.rs`, `tests/state_guard.rs`
- Modify: `crates/kaava-supervisor/src/main.rs` (open the store at `run`, close it last at shutdown), `crates/kaava-supervisor/tests/common/mod.rs` (`KAAVA_TEST=1` wherever a supervisor is started)
- Modify: `README.md` ("Dev"): tests and agents set `KAAVA_STATE_DIR` to a scratch folder and `KAAVA_TEST=1`. The repo has no `CLAUDE.md`, and this plan doesn't add one

**Built:**
- **Open:** `state_dir()/state.db`. A `KAAVA_STATE_DIR` on a network path is refused, with an error that says WAL needs a local disk (P§2.2).
- **The pragmas** above, at every open. `auto_vacuum=INCREMENTAL` at creation.
- **Migrations** on `PRAGMA user_version`: an ordered list of `include_str!` steps, each applied with its version bump in one transaction, forward only.
  - A database newer than the code is opened read-only, and the log says so. It is never migrated down or wiped.
- **A damaged file.** After an unclean end (a `clean_shutdown` setting, set at a graceful stop and cleared at open), `PRAGMA quick_check` runs at open. A file that fails it is renamed `state.db.corrupt-<time>`, and a new one is created. The old one is deleted after the retention period.
  - If `quick_check` takes over 60 ms on a 64 MiB file (E4's budget), it moves to the persistence thread, and writes wait for it.
- **One writer thread**, at below-normal priority, holding the one connection. Everything else sends it `Op`s and gets replies on oneshot channels.
- **The guard** (`state/guard.rs`): `Store::open` refuses a path equal to `%LOCALAPPDATA%\Kaava\state.db` (compared after resolving both, case-insensitively) when built with `cfg(test)` or when `KAAVA_TEST=1`. The refusal names the variable to set.

**Not built:** what goes into the tables (Tasks 4 and 7), sealing (Task 3).

**Steps:**
1. Failing tests:
   - `db.rs`:
     - a new file has `user_version` 1, WAL, `secure_delete` on and `auto_vacuum` incremental;
     - a second open migrates nothing;
     - a file at version 99 opens read-only and refuses a write;
     - a file with a damaged page, after an unclean end, is renamed and replaced, while a clean end skips `quick_check`;
     - `journal_size_limit` holds the WAL under 8 MiB after a checkpoint of 20 MB of writes.
   - `state_guard.rs`: with `KAAVA_TEST=1` and `LOCALAPPDATA` pointed at a temporary folder holding `Kaava\`, opening the default path is refused, and opening a `KAAVA_STATE_DIR` beside it works. A network path (`\\localhost\c$\…`) is refused.
   - `state_crash.rs` (E5, first half): 40 runs of `kaava-test-state-writer`, each killed with `TerminateProcess` at a random 150–550 ms. After each: `integrity_check` = ok, and the two rows of every transaction agree.
2. Implement.
3. Mutants:
   - the writer helper's two rows committed in two transactions (the crash test must see a torn pair);
   - `secure_delete` off;
   - no version bump in a migration's transaction;
   - the downgrade migrated;
   - the guard comparing case-sensitively, or skipped under `KAAVA_TEST`;
   - the network check skipped;
   - the rename skipped.
4. **Measure the build cost** of `rusqlite` on this machine (clean release of the supervisor, before and after) and write it into this plan.

**Gate:** E5 (writer-helper half), E10 (state half).

**Verification:** Rust.

**Commit:** `feat(supervisor): state.db (WAL, secure delete, migrations, one writer), refused to tests outside a scratch folder`.

**As built (Task 2):**
- `state/db.rs` opens `state.db`; `state/mod.rs` `Store` owns the state thread (below-normal priority) that holds the one connection; `exec`, `exec_async` and `submit` hand it work, in order; a panic in one piece of work loses only that piece.
- **The clean mark** is the `clean_shutdown` setting: written by `Store::close` (a graceful stop, after every session's exit is recorded: `main.rs` waits up to 3 s for them), cleared at every open. Without it, `quick_check` runs; a failing file (or one that is not a database at all) is set aside with its `-wal` and `-shm` (those first, so no old WAL can be replayed into the new file).
- **The guard** (`state/guard.rs`) refuses, in a test build or under `KAAVA_TEST=1`, `%LOCALAPPDATA%\Kaava` **and anything under it** (stricter than the plan's "equal"), resolved (absolute, `..` folded, the existing part canonicalized) and compared in lower case. It runs first in `main`, before anything is created, for `run` **and `stop`** (a test can never stop the user's supervisor either: an addition), and again in every `Db::open`. A network folder (UNC, `\\?\UNC\`, or a drive Windows calls remote) is refused for `run`.
- **Schema:** the plan's, with two changes made while building Tasks 3 and 4: `keys.day` is not unique (a day whose key will not unwrap gets a second one), and `windows` keeps the monitor's `dpi` (a whole number) rather than a float `scale`. `snapshots.key_id` has no foreign key, so expiry can always delete a key.
- **Policy values** are all in `state/policy.rs`.
- **Tests:** `db.rs` (the settings of a new file; a second open; a version-99 file read-only and unchanged; a damaged page after an unclean end set aside, kept after a clean one; a non-database set aside; set-aside files deleted after their time, at the boundary; the WAL cut back to 8 MiB after a 20 MB transaction; a failed migration leaves the version before it; the clean mark), `guard.rs`, `mod.rs` (order, one thread, below-normal priority, a panic, the clean mark), `tests/state_guard.rs` (the real supervisor with a stand-in `LOCALAPPDATA`), `tests/state_crash.rs` (40 kills).
- **Mutants:** Rust, 9 of 9 killed: the writer's two rows in two transactions; secure_delete off; the version bump outside the migration's transaction; a newer file migrated; the guard case-sensitive; the guard skipped under KAAVA_TEST; the network check skipped; the damaged file not set aside; journal_size_limit dropped.
- **The build cost of rusqlite:** +17.9 s and +31.2 s over two rounds of clean `--profile release-supervisor` builds (P§2.6 measured +11.6 s on a plain release build), and +2.0 MiB; see "New crates".

---

### Task 3: Day keys and sealing

**Files:**
- Modify: `crates/kaava-supervisor/Cargo.toml` (windows-sys feature `Win32_Security_Cryptography`)
- Create: `crates/kaava-supervisor/src/state/seal.rs` (DPAPI wrap and unwrap; CNG AES-256-GCM; `BCryptGenRandom`), `state/keys.rs` (one key per local day, created at the first seal of the day; unwrapped once into memory at open)
- Create: `crates/kaava-supervisor/src/state/expiry.rs` (deleting old rows and keys, and re-sealing live rows; run at open and once a day, at idle priority)

**Built:**
- **`seal(kind, format, session_uuid, plain) -> Sealed`**: the record is `nonce(12) | ciphertext | tag(16)` under today's key. The AAD is the record kind, the format, the session UUID and the key id, so a blob moved to another row fails to open (P§4.1).
- **`open(record) -> Result<Plain, Unreadable | Damaged>`:**
  - a key that won't unwrap is `Unreadable`, logged once per key with its id and error code only;
  - a tag mismatch (`STATUS_AUTH_TAG_MISMATCH`) is `Damaged`.
- **Keys:** DPAPI with `CRYPTPROTECT_UI_FORBIDDEN` and the entropy `kaava-state-key-v1`. A key that won't unwrap at open is skipped: a new key is made for today, and startup never blocks or prompts (P6).
- **Expiry** (P3):
  1. a session ended more than `retention_days` (7) ago, by its last save, loses its snapshot, its sealed title, its command line and its briefs;
  2. any live row still under a key older than retention is re-sealed under today's key;
  3. keys older than retention + 1 day are deleted;
  4. then `wal_checkpoint(TRUNCATE)` and `PRAGMA incremental_vacuum`.

  The session row, its tab and its link ids stay, so a tab whose screen expired still has Resume.

**Not built:** the snapshot pipeline (Task 7), Clear (Task 9).

**Steps:**
1. Failing tests:
   - a seal opens; the same plaintext sealed twice gives different records (fresh nonces);
   - a flipped byte, a truncated record and a record moved to another session's row each fail as `Damaged`;
   - a wrapped key with a flipped byte fails as `Unreadable` and the store still opens, with a new key for today;
   - one DPAPI call per day: 100 seals in a day make 1 wrap (counted);
   - with an injected clock: a session ended 8 days ago has no snapshot, no sealed title and no key; one ended 6 days ago keeps all three;
   - a live session started 9 days ago still opens, because it was re-sealed.
2. Implement.
3. Mutants: the AAD without the session UUID; a fixed nonce; keys not deleted at expiry; the re-seal skipped; expiry measured from the start instead of the last save; a key per seal instead of per day; the DPAPI flag `UI_FORBIDDEN` dropped (caught by a test that checks the flags passed through a seam).

**Gate:** feeds E8 and E9; P6 behaviour.

**Verification:** Rust.

**Commit:** `feat(supervisor): day keys wrapped by DPAPI, records sealed with AES-256-GCM (CNG), expiry by key`.

**As built (Task 3):**
- `state/seal.rs`: CNG's AES-GCM pseudo-handle (`BCRYPT_AES_GCM_ALG_HANDLE`), a fresh 12-byte nonce per seal from `BCryptGenRandom`, the additional data `kaava-seal-v1 | kind | format | key id | session UUID`. A sealed column is `1 | key id (i64 LE) | record`. DPAPI behind the `Wrap` trait, always with `CRYPTPROTECT_UI_FORBIDDEN` and the entropy `kaava-state-key-v1`.
- `state/keys.rs`: the local day from `FileTimeToLocalFileTime` and a civil-date conversion (no new windows-sys feature). Keys that will not unwrap are listed (`Keys::failed`) and logged once by id and error code.
- `state/expiry.rs`: run by the state thread at open and every 24 h (its only timer). Its boundaries are exclusive: a session that ended exactly 7 days ago, or a key exactly 8 days old, is kept until the next run. The retention is the `retention_days` setting if it is 1-365, else 7.
- **Tests:** `seal.rs` (round trips, fresh nonces, flipped bytes, cut records, a record moved to another session, kind, format or key; DPAPI wrap and a flipped wrapping); `keys.rs` (the calendar); `expiry.rs` (one DPAPI wrap a day and one unwrap per key at open, flags and entropy through the seam; a key that will not unwrap; 8 days gone, 6 kept, exactly 7 kept, counted from the last save; a key at exactly retention + grace kept; a live session 9 days old re-sealed and still opening; the setting).
- **Mutants:** Rust, 7 of 7 killed: the AAD without the session UUID; a fixed nonce; keys not deleted at expiry; the re-seal skipped; expiry from the start, not the last save; a key per seal; UI_FORBIDDEN dropped.

---

### Task 4: Sessions and layout in the store; the `persist` messages

**Files:**
- Modify: `crates/kaava-ipc/src/messages.rs` (`FEATURE_PERSIST` listed in `welcome`; `LoadState`, `State`, `SaveWindow`, `SaveLayout`, `SetSetting`; `Restored`; `WindowPlacement { monitor, x, y, width, height, scale, maximized }`; `TabRecord { position, session_key, project }`), fixtures, contract tests
- Modify: `crates/kaava-supervisor/src/session.rs` (rows written at spawn, exit, kill and removal), `crates/kaava-supervisor/src/server.rs` (the messages; restored sessions listed only to connections that sent `LoadState`)
- Create: `crates/kaava-supervisor/src/state/records.rs` (sessions, tabs, windows, layouts, projects, settings)
- Modify: `apps/desktop/src/protocol.ts`, `protocol.test.ts`

**Built:**
- **A row per session:**
  - spawn: `live`, with program, cwd, size, run id, the sealed command line, and `save_screen` from the project's default;
  - exit: `exited` with the code;
  - removal by the user (`Kill` on an exited session, or closing a live tab): the row and everything under it deleted.
- **Lost sessions:** at open, rows still `live` under another run id become `lost`, with `ended_at` = their last save (P§5.1). A supervisor restart and a reboot take the same path.
- **Restored sessions in the manager.** Each lost or exited row with a tab becomes a `Session` with no PTY and no engine, and a fresh runtime `SessionId`, listed only to state clients. It is attachable (Task 8) and removable with `Kill`.
- **Layout and placement:**
  - `SaveWindow` and `SaveLayout` write one small transaction each (0.02 ms, P§2.1);
  - `State` answers with the last saved window, tabs, layout JSON and settings;
  - the settings are an allow-list: `restore_mode`, `retention_days`, `theme`, `ambient`, `terminal_colours`, and the recent folders.

**Not built:** the desktop's side (Tasks 5 and 6), screens (Tasks 7 and 8).

**Steps:**
1. Failing tests:
   - `records.rs`: spawn, exit and removal give the rows above; a row `live` under an old run id is `lost` after open, with `ended_at` = its last save; an unknown setting key is refused.
   - e2e: a supervisor stopped and started again on the same state dir lists the old session to a connection that sent `load_state`, with `restored.lost = false` and its exit code after a clean exit. Killed with `TerminateProcess`, it lists it with `lost = true`. A connection that never sent `load_state` sees an empty list.
   - Contract: every new message in both directions; a v1 `SessionInfo` still reads.
   - TS: the new messages parse; a bad placement (negative width, NaN) is rejected.
2. Implement.
3. Mutants: restored sessions listed to every connection; the lost marking skipped; `ended_at` set to the open time; a removed session's rows kept; `SaveLayout`'s tabs and layout written in two transactions (a seam that fails the second write leaves a half, which the test sees); a setting accepted off the allow-list.

**Gate:** E5 (no half-written layout), E14 (the welcome's feature list in existing tests gains `persist`: a list of features, called out).

**Verification:** Rust; TS.

**Commit:** `feat(supervisor): sessions, tabs, layout and window placement kept in state.db (protocol: persist)`.

**As built (Task 4):**
- **Rows:** written at spawn before the process starts (so its exit is never recorded first), with the command line sealed; `exited` at exit; deleted with everything under it by a `kill` of an ended session. Closing a live tab is a `kill` of a live session in today's desktop: its row is kept as exited until the tab, ended, is closed.
- **At open** (`records::settle_earlier_runs`): `live` rows of another run become `lost`, ended at their last save (their creation if they never saved); ended rows that no tab names are deleted (an addition: nothing could show them again, and they would otherwise accumulate).
- **Restored sessions** (`SessionManager::with_store`): no process, no engine, a fresh id, `SessionInfo.restored` (`screen: none` until Task 8), listed only by `list_with_restored` to a connection that sent `load_state`.
- **`persist` is listed only while `state.db` is open.** `load_state` replies `state` from a task of its own (other replies may come first); `save_window`, `save_layout` and `set_setting` are checked synchronously (client name, placement bounds, distinct tab positions, keys, a 64 KiB layout, the settings allow-list) and written by the state thread.
- `WindowPlacement` carries `dpi: u32` rather than the plan's `scale` (a float would cost the messages their `Eq`); the desktop converts.
- **Tests:** `records.rs` (spawn, exit, removal with its tab and links; the project's default; lost at the last save; orphans; window and layout round trips; a layout whole or not at all, through a seam that fails between tabs and JSON; the allow-list), `tests/state_sessions.rs` (a clean stop, then a kill of the supervisor, each restarted on the same folder), the contract tests both ways, `protocol.test.ts`.
- **Mutants:** Rust, 7 of 7 killed: restored sessions listed to every connection; the lost marking skipped; ended_at set to the open time; a removed session's rows kept; a layout's tabs and JSON in two transactions; a setting off the allow-list accepted; lost sessions not restored at all (e2e).

---

### Task 5: The window's size and position

The hands-on test found that the window's size and position aren't remembered (ROADMAP §3).

**Files:**
- Create: `apps/desktop/src-tauri/src/placement.rs` (pure `fit(saved, monitors) -> Placement`; the window's last normal rectangle, tracked)
- Modify: `apps/desktop/src-tauri/src/lib.rs` (`open_main_window` builds the window hidden; a `place_window` command; a show fallback after 1.5 s; placement events sent to the page)
- Modify: `apps/desktop/src/main.ts` (after `State`, calls `place_window`; forwards placement events as `save_window`, debounced 500 ms)

**Built:**
- **Hidden, placed, then shown.** The window is created with `visible(false)`. The page gets `State` and calls `place_window(placement)`. Rust fits the placement to the monitors (Tauri's `available_monitors()`), sets the size and position, maximizes if it was, and shows the window. **One show, no flash** (P§2.4).
  - With no supervisor answer in 1.5 s, the window is shown at its default, so Kaava never fails to appear.
- **`fit`:**
  - the saved rectangle is used as it is if its top 40 px band overlaps a monitor's work area by at least 100 px;
  - else it is centred on the monitor it was nearest to, or on the primary one, at its saved size clamped to the work area;
  - a saved scale that differs from the monitor's now is converted through logical pixels.
- **Saving:** on `Moved` and `Resized` while not minimized, Rust records the last *normal* rectangle (not the maximized one), the maximized flag, the monitor's name and scale, and emits `kaava://placement` to the page, which sends `save_window`.

**Not built:** several windows (Kaava has one); kaava-native's window (its own `client` row).

**Steps:**
1. Failing tests (`placement.rs`, table-driven):
   - on screen: kept exactly;
   - off every monitor (a monitor unplugged): moved onto the nearest;
   - partly off by more than the band: kept;
   - larger than the work area: clamped;
   - maximized: the normal rectangle kept, the flag kept;
   - 150 % saved, 100 % now: converted;
   - a minimized state is never saved or restored.
2. Implement.
3. Mutants: the maximized rectangle saved as the normal one; no off-screen check; the band check on the whole window instead of its top; the scale ignored; the window shown before it is placed (caught by an e2e that counts `WM_SHOWWINDOW` through a test hook); no fallback show.
4. **e2e** (scratch identifier, off-screen as the harness does): move and size the window, relaunch, read `GetWindowPlacement`: equal.

**Gate:** E15.

**Verification:** `cargo test -p kaava-desktop`; TS; the e2e.

**Commit:** `feat(desktop): the window comes back where it was, at its size, shown once`.

**As built (Task 5):**
- `placement.rs` `fit` and `Tracker`; `lib.rs` builds the window hidden, `place_window` fits, sizes, maximizes and shows it once (`Placing.shown`), and a thread shows it after 1.5 s if the page has not. Moves and resizes are tracked from the window's events and told to the page as `kaava://placement`.
- **What is saved** is the outer position and the inner size (what `set_position` and `set_size` take back), in physical pixels, with the monitor's DPI.
- The page (`placement.ts`) places once and saves the latest placement 500 ms after the moves stop.
- **Not built:** the relaunch e2e that reads `GetWindowPlacement`, and the `WM_SHOWWINDOW` count: both need the app run, which tonight's rules kept for the owner's window.
- **Tests:** `placement.rs` (the table of the plan, with the 100 px and the top-row boundaries), `placement.test.ts`, `main.test.ts` (placed once, from the state; at once without one; after a failed `load_state`).
- **Mutants:** Rust, 4 of 4 killed: the maximized rectangle saved as the normal one; no off-screen check; the band check on the whole window; the scale ignored.

---

### Task 6: The relaunch: tabs, layout and the restore modes

**Files:**
- Create: `apps/desktop/src/state/persist.ts` (pure: the one-time `localStorage` migration plan; the layout record), `persist.test.ts`
- Modify: `apps/desktop/src/restore.ts` (`planRestore` takes the restored tabs and the mode), `restore.test.ts` (new cases; the existing ones unchanged)
- Modify: `apps/desktop/src/main.ts` (sends `load_state` after `welcome` when `persist` is listed; builds tabs from it; sends `save_layout` on every tab, split or preset change, debounced 300 ms), `state/store.ts`, `state/status.ts` (a lost session shows Ended, never Failed)
- Modify: `apps/desktop/src/ui/Customize.tsx` ("When Kaava starts": Nothing · Tabs · Tabs and screens)

**Built:**
- **The relaunch,** by mode (D2):
  - *Nothing:* today's behaviour, a fresh Claude tab;
  - *Tabs:* every tab back in order, in its project, with the split and the preset. A shell tab starts a fresh shell in its saved folder (no old screen, as WT's `persistedLayout`). A Claude tab comes back ended, with Resume once Task 11 lands;
  - *Tabs and screens:* the same, plus each screen (Tasks 7 and 8).
- **The status model:** a lost session (`restored.lost`) is **Ended**, with "Ended when Kaava closed" as its word, and raises nothing. An exited one shows Done or Failed by its code, as `spawned … ended` does today.
- **`localStorage` moved once** (D16):
  - `kaava.projects.recent`, `kaava.cwd`, `kaava.layout` and any `kaava.split.*` go into `state.db`, then are removed, but only after the supervisor has confirmed the write (the next `State` holds them);
  - `kaava.theme`, `kaava.ambient` and the terminal-colour choice are written to `state.db` and stay in `localStorage` as the paint cache.
- **Switching to *Nothing* or *Tabs*** deletes every saved screen at once (as WT does with `persistedLayout`), through Task 9's Clear. Until Task 9, the setting only stops new saves.

**Not built:** per-project layout presets (with binders, "Deferred"). *Built later:* each project's own split and preset, kept in the layout record's `projects` through the same `save_layout` (`docs/plans/2026-11-24-kaava-look.md`, "each project keeps its own layout").

**Steps:**
1. Failing tests:
   - `restore.test.ts` (new cases): *Tabs* with 3 saved tabs and no live sessions makes 3 tabs and spawns no Claude; *Nothing* spawns one Claude as today; a saved tab whose key the supervisor no longer lists is dropped; the existing cases, with no state, behave as before.
   - `persist.test.ts`: the migration plan moves each key once, removes only after confirmation, keeps the paint cache, and does nothing on the second run.
   - `status.test.ts`: a lost session is Ended and raises nothing.
   - `shell.test.ts` (with the real `main.ts` and the fake supervisor): a relaunch restores the tab order, the split and the preset; changing them sends one `save_layout` per 300 ms.
2. Implement.
3. Mutants: the default Claude spawned on top of the restored tabs; keys removed before confirmation; the paint cache removed; a lost session shown Failed; `save_layout` sent on every event; the split not restored.

**Gate:** E14 (existing `restore.test.ts` and `main.test.ts` assertions unchanged).

**Verification:** TS; the fake-supervisor e2e.

**Commit:** `feat(desktop): a relaunch brings back the tabs, the split and the preset; restore modes in Customize`.

**As built (Task 6):**
- **The order of a start** with a supervisor that keeps state: `welcome`, `load_state`, `state` (the window placed, localStorage moved, the recent folders and paint cache taken from it), `list`, `sessions`, then the restore with the kept tabs. A failed `load_state` (an `error` while waiting) asks for the list at once and restores as before; nothing is then saved, so the kept tabs are never overwritten.
- **`planRestore`** (restore.ts) gains `saved` (the mode and the kept tabs) and, only then, `drop` and `fresh`; the existing cases compare equal as before.
- **A restored shell's tab** gets a fresh shell in its folder (`fresh`): the `spawned` that answers it is matched by folder (spawn replies carry no request id) and takes the tab's place in the order, the row and the split; the old session is removed. Task 8 replaced this with `reopen`: the same tab continues under its old screen, keeping its key.
- **The layout record** (state/persist.ts): `{ v: 1, preset, split: { arrangement, panes: [key, key], typing, locked }, shown }`, saved with the tabs at most once a 300 ms, only when it changed, and only once the kept tabs are back.
- **localStorage** (D16) moves as the plan says; from then on the recent folders, theme and ambient light are sent to the supervisor (`set_setting`), the theme and ambient light still also written to the paint cache.
- **Customize** has "When Kaava starts" only with a supervisor that keeps state.
- **Tests:** restore.test.ts (6 new cases, the 6 existing unchanged), persist.test.ts, status.test.ts (a lost session), relaunch.test.ts (the real main.ts with the fake supervisor: order, Nothing, Ended, the fresh shell in place (since Task 8: reopen), preset, split and tab shown, one save a burst, no save before the tabs are back or after a failed load_state, none without persist, Customize, the localStorage move), main.test.ts (Task 5's order test now expects the state first). The plan named shell.test.ts; the cases are in a file of their own, relaunch.test.ts.
- **Mutants killed (12 of 12):** the default Claude on top of the kept tabs; keys removed before confirmation; the paint cache removed; a lost session Failed; save_layout on every change; the split not restored; the preset not restored; the fresh shell not in place; kept sessions not removed; a layout saved before the kept tabs are back (killed once the test went through a failed load_state); a saved tab with no session kept; the restore mode not sent.

---

### Task 7: Saving screens

**Files:**
- Modify: `crates/kaava-supervisor/Cargo.toml` (`zstd = { version = "=0.13.3", default-features = false }`)
- Create: `crates/kaava-supervisor/src/state/saver.rs` (dirty tracking and the one deadline), `state/snapshots.rs` (the pipeline: zstd level 1, seal, write; the 64 MiB cap)
- Create: `crates/kaava-supervisor/src/bin/kaava-state-bench.rs` (E3's numbers, on the committed fixtures and synthetic loads)
- Modify: `crates/kaava-supervisor/src/session.rs` (the saver's hooks: output delivered, resize, exit; the snapshot built under the lock), `server.rs` (`Flush` / `Flushed`; flush on `Shutdown` and `stop`), `crates/kaava-ipc/src/messages.rs`
- Create: `apps/desktop/src-tauri/src/end_session.rs` (a window subclass: on `WM_QUERYENDSESSION`, tell the page to flush; on `WM_ENDSESSION`, wait at most 2 s for its answer)
- Modify: `apps/desktop/src/main.ts` (sends `flush` on that event and on window close; answers Rust when `flushed` arrives)

**Built:**
- **Dirty:** a session is dirty when its delivered offset (`output_bytes`) has moved since its last save, or it was resized.
- **When a dirty session is saved** (P§3.4):
  1. at once when it exits (the final screen);
  2. on `flush`, `Shutdown` and `stop`: every dirty session, synchronously (20 × 3.3 ms ≈ 70 ms);
  3. 2 s after its output goes quiet;
  4. 30 s after its last save while it keeps writing, or 60 s if it is heavy (the existing `HiddenPolicy` token bucket says so). Deadlines are staggered so sessions don't save in the same tick.
- **How:**
  - the snapshot is built under the `sessions` lock (`Engine::snapshot`);
  - the record keeps `kitty_flags`, `alt_screen`, `width_table`, `cols`, `rows`, `stream_offset` and `engine` (the supervisor's version) beside the blob;
  - compression, sealing and the write run on the persistence thread;
  - the session's `last_saved_offset` is written in the same transaction as its snapshot.
- **One deadline:** the saver keeps a min-heap of dirty sessions' deadlines and one condvar wait for the earliest. Nothing is armed while nothing is dirty.
- **Not saved:** a session whose `save_screen` is off, or under a restore mode other than *Tabs and screens*.
- **The cap:** past 64 MiB of stored snapshots, the snapshots of the oldest ended sessions are dropped first (P§3.3). Their rows stay. Live sessions are never dropped.
- **The end of the Windows session:** `WM_QUERYENDSESSION` makes the page send `flush`, and `WM_ENDSESSION` waits up to 2 s for `flushed`, as WT persists from its own `WM_ENDSESSION` (P§rec. 9). The supervisor's console handler does not run at a reboot (P§rec. 9), so this and the 2 s / 30 s saves are the whole defence.

**Not built:** incremental snapshots (P§3.5, deferred); restoring (Task 8).

**Steps:**
1. Failing tests (`saver.rs` on a virtual clock, `start_paused`):
   - one chunk, then quiet: one save at 2 s, then none;
   - continuous output for 95 s: saves at 30, 60 and 90 s; a heavy session at 60 s only;
   - an exit saves at once;
   - `flush` saves every dirty session and none that is clean;
   - nothing dirty: no deadline armed (the saver's `armed()` hook is false, and its wakeup counter does not move over 10 virtual minutes);
   - a session with saving off is never saved;
   - the cap drops the oldest ended session's snapshot first, never a live one.
   - `snapshots.rs`: the stored record opens to the exact snapshot; `kitty_flags` and `width_table` round-trip.
   - e2e: a shell prints a marker, goes quiet; 2 s later `state.db` holds a snapshot whose decrypted stream contains the marker (decrypted in the test, through `seal::open`).
   - Tauri: the subclass answers `WM_QUERYENDSESSION` with TRUE at once, and `WM_ENDSESSION` returns within 2 s when the page never answers.
2. Implement.
3. Mutants: the idle save never fires; the periodic save every chunk; heavy sessions at 30 s; the exit save skipped; a deadline armed while nothing is dirty; zstd skipped (the size check fails); the offset written in a separate transaction; the cap dropping live sessions; `WM_ENDSESSION` waiting forever.
4. **Measure the build cost** of `zstd` (clean release of the supervisor, before and after) and its binary size. Over the budget in "New crates": stop and ask.
5. **E3, E1, E2, E16:** `kaava-state-bench`; `ui-perf.ps1 -Case whole,signals,idle,idlewake`, alternated with the Task 0 bin.

**Gate:** E1, E2, E3, E16.

**Verification:** Rust; TS; `cargo test -p kaava-desktop`; the gates above.

**Commit:** `feat(supervisor): screens saved, compressed and sealed (idle 2 s, every 30 s, at exit and on flush)`.

**As built (Task 7):**
- `state/saver.rs` is the pure schedule (`Schedule`); `session.rs` `SaveTimers` is its thread and the hooks (output delivered, resize, exit, flush). The stagger is 100 ms a session over 10 slots. The deadlines are scanned (a few dozen sessions at most) rather than kept in a heap: the same behaviour, less code.
- **The exit save** happens in `record_exit`, before the row says the session exited, and only if the screen changed since its last save.
- **Screens are saved only under Tabs and screens** (the restore mode, read at open and on `set_setting`), and only for sessions whose own saving is on (Task 9).
- **`flush` / `flushed`:** the screens of every dirty session taken under the lock, then the call returns once the state thread has written them.
- **The end of the Windows session** (end_session.rs): a comctl32 window subclass. `WM_ENDSESSION` waits on a condvar for the page's `end_session_flushed`, 2 s at most. While it waits the window's thread is blocked, so the page's answer may only reach Rust after it: the flush itself was sent at `WM_QUERYENDSESSION`, and the supervisor writes it at once.
- **New crate: zstd =0.13.3**, `default-features = false`; the lockfile adds zstd, zstd-safe 7.2.4, zstd-sys 2.0.16+zstd.1.5.7 (pinned to the versions the research measured, which were in the cargo cache) and jobserver 0.1.35 (cc's).
- **Not built:** `kaava-state-bench` (E3's numbers); the mutant "the offset written in a separate transaction" (no test can see it short of a crash between the two writes).
- **Measured:** the zstd build cost and binary size, within budget ("New crates").
- **Not measured yet:** E1, E2, E3, E16.
- **Tests:** saver.rs (one save 2 s after a chunk, exactly; 30, 60, 90 s while writing, 60 s heavy; 2 s after the last output; the stagger; flush; saving off; nothing armed for 10 virtual minutes), snapshots.rs (the round trip with its record, compression, sealing; damaged; the cap), tests/state_saves.rs (real sessions: the idle save before the exit save, sealed in the file; a flush at once and no wakeup while nothing changes; nothing saved under Tabs), end_session.rs (TRUE at once; 2 s at most without an answer, sooner with one), relaunch.test.ts (closing the window flushes; the answer told to Rust once).
- **Mutants:** Rust, 10 of 10 killed: the idle save never fires; the periodic save at every chunk; heavy sessions every 30 s; a deadline armed while nothing is dirty; the exit save skipped; zstd skipped; the cap drops a live session's screen; saved under a mode that keeps no screens; WM_ENDSESSION waits forever; a flush leaves the saver armed.

---

### Task 8: Restoring screens

**Files:**
- Modify: `crates/kaava-supervisor/src/session.rs` (`Session::restored`: the attach frame is the stored stream; `Reopen`), `server.rs`
- Create: `crates/kaava-supervisor/src/state/restore.rs` (load, open, `snapshot::audit`; the marker line; the view-only and continue resets)
- Modify: `crates/kaava-supervisor/src/pty.rs`, `programs.rs` (a shell spec with `restored: true`)
- Modify: `crates/kaava-supervisor/tests/snapshot_fixtures.rs` (the round trip through the store), `apps/desktop/scripts/snapshot-differential.mjs` (restored streams)
- Modify: `apps/desktop/src/main.ts` (sends `reopen` for each restored shell tab, the shown one first, the rest 100 ms apart), `ui/TerminalStrip.tsx` (an ended tab's line: "Saved <time>", or the P6 notice)
- Modify: `apps/desktop/scripts/ui-perf.mjs` (prepares the `restore20` state for E4)

**Built:**
- **Viewing a restored session needs no engine** (P§3.6). On attach, the supervisor:
  1. opens the record and runs `snapshot::audit` on it;
  2. sends `Attached { cols, rows }` with the stored size, then the stream: the existing `FEATURE_SNAPSHOT` path;
  3. appends a **view-only reset**: mouse 1000/1002/1003/1005/1006, focus 1004 and bracketed paste 2004 off. Cells, cursor and screen are untouched, so the user can select and copy;
  4. appends the marker line `ESC[100;37m  [Restored <date> <time>]ESC[K ESC[m CRLF` (WT's sequence and text, with the date and time in the user's locale format), but only if the stream ended on the main screen (D18).

  The decrypted bytes are held only while a client attaches.
- **A notice instead of a screen** (P6) for a record that can't be opened:
  - unreadable: `[Saved screen can't be opened: it was saved under another Windows sign-in or the key was lost]`;
  - damaged: `[Saved screen was damaged]`;
  - expired, off or none: the strip says so, and the terminal is empty.
- **A shell tab continues** (D3), on `Reopen`:
  1. the engine is rebuilt with `Engine::restore(cols, rows, stream)` (8 ms for 10 000 lines);
  2. the **continue reset**: `?1049l` if the alternate screen was up, DECSTR, and off for mouse, focus, bracketed paste, app cursor and keypad, kitty flags 0, and the title cleared;
  3. the marker line;
  4. a new shell in the saved folder (the profile folder if that is gone, with a line saying so), with `SpawnSpec.restored = true`. That gives the console `INHERIT_CURSOR` (`conpty::session_flags`), and its cursor request is answered from the engine (`pty.rs`).

  The raw ring is seeded with the same bytes, so a client without `FEATURE_SNAPSHOT` replays the same screen. The session keeps its key and its tab, and its later saves include the old history, as WT's buffer does.
- **A Claude tab** stays ended, with its last screen (D4). Resume is Task 11.

**Not built:** flattening the Claude frame (D14).

**Steps:**
1. Failing tests:
   - `snapshot_fixtures.rs` (E6): every committed fixture and the torture prefix, through store, seal, open and load, equals the saved snapshot byte for byte, and `audit` passes. A record with `kitty_flags` dropped fails.
   - The differential (E6): xterm.js fed a restored stream shows the same rows, cursor, modes and title as when fed the live session's snapshot, with the view reset's modes as the one listed difference.
   - `restore.rs`: after the continue reset, the engine's modes equal `Engine::new`'s, for every fixture (E7). The view reset changes no cell. The marker goes after a main-screen stream and not after an alternate-screen one.
   - e2e (E7): a shell in `kaava-test-ctrl-report` mode with mouse and bracketed paste on; the supervisor stops and starts again; `reopen` gives a new shell whose first prompt is under the marker (the cursor from `kaava-test-cpr`), with no mouse or paste mode on.
   - e2e: a damaged blob and a key that won't unwrap each give their notice line and a normal start (P6).
   - TS: a restored tab draws the stream at its size, then fits; the strip shows "Saved <time>" and the notices.
2. Implement.
3. Mutants: no `INHERIT_CURSOR`; no continue reset; the reset missing the kitty flags; the marker on an alternate-screen stream; `audit` skipped; the raw ring not seeded; the decrypted stream kept after the attach; the shown tab reopened last.
4. **E4 and E17:** prepare 20 sessions of 10 000 lines in a scratch state dir, then `ui-perf.ps1 -Case startup,g7`.

**Gate:** E4, E6, E7, E17.

**Verification:** Rust; TS; the differential; E4.

**Commit:** `feat(supervisor): saved screens restored; shell tabs continue under their old screen, as Windows Terminal does`.

**As built (Task 8):**
- **Six commits** rather than one: viewing; `reopen`; the console's cursor and the strip's line; the notice tests; the gone folder; the differential.
- **Viewing:** `SessionManager::prepare_restored`, before an attach or a resume of a restored session, opens its saved screen on the state thread and leaves the frame for that attach's lane only (`open_lane` takes it): the audited stream, `restore::VIEW_RESET`, and the marker after a main-screen stream. The date and time in the marker are local, `YYYY-MM-DD HH:MM`, not the user's locale format (the strip's line is in the user's format). A screen that will not open gives its notice, and the session's `restored.screen` becomes `damaged` or `unreadable`.
- **`reopen { session_id }`** (a new client message under `persist`, answered by `spawned` with the same id and key): the engine rebuilt from the saved stream, the continue reset (which also sets autowrap on and the cursor shown, as a fresh terminal has them), the marker, a line if the folder is gone, the raw ring seeded with the same bytes, and a new shell whose console starts at the engine's cursor. `SpawnSpec::restored` is the cursor (`Option<(row, col)>`), not a bool: the console's cursor request is answered with it, where the plan had only `true`.
- **The desktop** sends `reopen` for each restored shell (the shown tab first, the rest 100 ms apart), in place of Task 6's fresh shell in a new tab; the `spawned` revives the same tab. Restored Claude tabs stay ended with their screen.
- **The strip** says "Saved <time>" (the time alone the same day) for a restored session whose screen is saved. The P6 notices are in the terminal, not the strip.
- **Not built:** the e2e with `kaava-test-ctrl-report` (E7 is covered by restore.rs over the engine's modes and by the e2e's prompt under the marker); flattening the Claude frame (D14, as planned); E4 and E17's `restore20` state in ui-perf.mjs.
- **Not measured yet:** E4, E17.
- **Tests:** restore.rs (the view reset changes no cell and turns the input modes off; the marker after a main-screen stream only; the audit; the continue reset leaves a fresh engine's modes and no title, E7; the stamp); pty.rs (the CPR answered with the given cursor); session.rs (the opened screen not kept after its attach; a continued shell's raw ring and engine hold the old screen, the reset, the marker and the folder line); snapshot_fixtures.rs (E6 through the state database); state_sessions.rs (a restored tab's last screen and marker, after a clean stop and after a kill; `reopen`: same id and key, a second client sees old screen, marker and new prompt in that order; a live session refused; the damaged and unreadable notices, then a normal start); snapshot.fidelity.test.ts (E6's differential for restored screens); relaunch.test.ts and TerminalStrip.test.tsx.
- **Mutants:** Rust, 14 of 17 killed: the marker over an alternate-screen frame; the audit skipped; no view reset; a restored screen never opened at attach; continue reset keeps the alternate screen; reopen without the old screen; the CPR answered with the origin; reopen at the origin; a damaged screen gives no notice; an unreadable screen called damaged; the raw ring not seeded; the decrypted stream kept after the attach; no line when the folder is gone; the line always. Survived: continue reset keeps the kitty flags (equivalent: the session's kitty flags are the scanner's, not the engine's, and a continued session's start at 0; the bytes stay for a client replaying the raw ring). Survived: continue reset keeps application cursor (equivalent: DECSTR, earlier in the same reset, already turns application cursor keys off (in the engine and in xterm.js); the explicit bytes stay). Survived: reopen of a live session (equivalent: `reopen` checks twice (before loading the screen, and again under the lock); the second still refuses). TS: savedAt never set; savedAt for an unreadable screen; shells spawned fresh, not reopened; no stagger; the shown tab not first; a revived tab still ended (killed once the test showed it ended first); no detach before the live attach; the label ignoring the date (killed once the label had its own test): 8 of 8 killed. The differential: bracketed paste or focus left on, the reset clearing the screen or homing the cursor: 4 of 4 killed.

---

### Task 9: Clear, expiry and "don't save this tab's screen"

**Files:**
- Modify: `crates/kaava-supervisor/src/state/expiry.rs` (Clear), `server.rs`, `crates/kaava-ipc/src/messages.rs` (`ClearSaved`, `Cleared`, `SetSaveScreen`, `SetProjectSaveScreens`)
- Create: `crates/kaava-supervisor/tests/state_privacy.rs` (E8)
- Modify: `apps/desktop/src/ui/Customize.tsx` (a "Saved screens" group), `ui/TerminalStrip.tsx` (the tab's ⋯), `main.ts`, `state/store.ts`

**Built:**
- **Clear** (P4, P§4.4):
  - *Clear this tab's saved screen:* delete its snapshot, then `wal_checkpoint(TRUNCATE)`;
  - *Clear saved screens* (all):
    1. delete every snapshot, sealed title, command line and brief;
    2. re-seal user-set tab labels under a new key (Kaava has none yet; the column exists);
    3. delete every other key;
    4. `wal_checkpoint(TRUNCATE)`, then `incremental_vacuum`.

    A live tab is saved again at its next save, unless saving is off for it.
- **Don't save this tab's screen** (P5): in the tab's ⋯, a checked item. Turning it off deletes the tab's snapshot at once. The layout, the folder and the link are still saved, so the tab comes back with Resume and a "not saved" line.
  - **The project default** is a Customize row while a project is current: "Save screens in <project>". It applies to new tabs. Existing tabs keep their own setting.
- **Customize, "Saved screens":**
  - the restore mode (Task 6);
  - "Kept for 7 days" (text only: `retention_days` is a setting, not offered in the UI until the user decides);
  - "Clear saved screens…", which asks first;
  - the honest line: "Kaava's saved screens are encrypted. Claude Code keeps its own transcripts." (P§4.5).
- **Switching to *Nothing* or *Tabs*** runs Clear all (Task 6's promise).

**Not built:** an incognito tab that guarantees nothing stays in memory (P§4.6, deferred).

**Steps:**
1. Failing tests (`state_privacy.rs`, E8): a session prints a marker, sets it as its title, and is spawned with a command line holding it; a brief with it is stored.
   - Before Clear: 0 occurrences in `state.db`, `-wal`, `-shm` and `supervisor.log`, as UTF-8 and UTF-16LE.
   - After *Clear this tab*: also 0 occurrences of any 32-byte window of its old ciphertext, in all three files.
   - After *Clear all*: the same for every session, and the `keys` table holds one new key.
   - After expiry (injected clock, 8 days): the same.
   - Saving off: no snapshot written over 60 s of output, and the existing one gone at once.
   - TS: the ⋯ item toggles and sends `set_save_screen`; Clear all asks first; the project row applies to new tabs only.
2. Implement.
3. Mutants: `secure_delete` off; no `TRUNCATE`; Clear all keeping the old keys; the title stored plain; the log line carrying the title; the toggle not deleting the existing snapshot; the project default applied to existing tabs.

**Gate:** E8.

**Verification:** Rust; TS.

**Commit:** `feat: clear saved screens, 7-day expiry, and "don't save this tab's screen" (per tab, per project default)`.

**As built (Task 9):**
- Clear this tab, Clear all, saving off per tab, the project default for new sessions (read at spawn), and the Customize and ⋯ rows, as the plan says. Clear all opens the tab labels before their keys go and seals them again; it always leaves one new key.
- Built before Task 8's second half (`reopen`), so that the build that saves screens already has Clear (D12).
- **Not built:** the project-default row in Customize (the supervisor's `state` does not say each project's default yet), and E8's grep of `supervisor.log` (the test runs the manager in-process; the supervisor logs ids and counts only).
- **Tests:** tests/state_privacy.rs (E8, four cases), relaunch.test.ts (the ⋯ toggle and Clear this tab; a kept session with saving off; Clear all asks first; switching mode clears; none without persist), protocol tests.
- **Mutants:** Rust, 6 of 6 killed: secure_delete off (E8); no TRUNCATE after Clear this tab; Clear all keeps the old keys; saving off keeps the saved screen; saving off still saves; key ids reused. TS: the toggle sends nothing; Clear all without asking; a mode without screens keeps them; the toggle's state not shown: all killed.

---

**As built (the review's fixes, after Task 9):** an independent review of Tasks 0-9 found these; each fix has a test that fails without it.
- **Settled before expiry:** at open, before the first expiry, every row still `live` (none of this run exists yet) becomes `lost`, ended at its last save. Before, expiry skipped those rows and sealed their screens again under today's key, so a 10-day-old screen outlived a crash.
- **The audit never quotes a screen:** its error is what it found and the byte offset. It used to cut a 24-byte excerpt, which could panic mid-character (killing the connection) and put decrypted text in `supervisor.log`. The supervisor's panic hook now logs the place of a panic, never its message.
- **Only damage sets a file aside:** `SQLITE_NOTADB` or `SQLITE_CORRUPT`. Busy, locked, I/O errors and the like fail the open ("kept as it is, and nothing is saved this run"). A set-aside that fails part way undoes the moves it made, so a file is never left without its WAL.
- **A save is checked when it is written:** `snapshots::store` writes only if the session's saving is on and the restore mode keeps screens, on the state thread, in queue order. A screen taken before "Don't save this tab's screen" or a mode change, and written after it, is dropped.
- **Clear all** changes the keys in memory only after its transaction commits. A piece of state-thread work that panics inside a transaction is rolled back. Clear all deletes the set-aside files too, and a set-aside file's age counts from its contents' last write.
- **No state-thread wait on the runtime:** opening a restored session's screen for an attach (or a resume) runs on the blocking pool; the reader loop attaches when it is done. `spawn`'s project default already ran inside `spawn_blocking`.
- **The guard in integration tests:** a cargo test harness (run from `deps`) counts as a test, and a test with no `LOCALAPPDATA` refuses every folder.
- **Checkpoints:** `wal_checkpoint(TRUNCATE)` that another reader stops short is an error, so Clear does not report success.
- **Smaller ones:** DPAPI's output is zeroed before it is freed. A snapshot's size, offset, kitty flags, alternate screen and width table are in its seal's associated data. A `reopen` whose shell will not start leaves the session restored, in memory and in its row. The `Debug` of `NewSession` and `Snapshot` leaves out the command line and the screen. The date and time tests no longer depend on the time zone. E8's `supervisor.log` search is built (`tests/state_sessions.rs`).
- **Deferred:** another client's restored sessions in the desktop's restore, and day keys across a daylight-saving change ("Deferred").

---

**Gates measured after Task 9 and the review's fixes** (2026-11-25, 05:50-06:50; nothing else running). `ui-perf.ps1 -Scratch kaava-p1 -Case whole,signals,idle,idlewake,startup,g7,echo,bundle -Rounds 4 -Bin bin-baseline-9d5847a,bin-efdb630 -StartupState restore20`: 48 runs, all counted, the measured window never in front (0 ms), no input. Medians of 4 rounds (K3: of every switch). The head bin is `efdb630`, the same tree as the branch's head; the baseline is the branch point `9d5847a`, so the head also carries main's work merged since (terminal colours, the token pruning). Points are % of one core.

| Gate | Baseline 9d5847a | Head | Budget | Verdict |
|---|---|---|---|---|
| E1 `whole`: overhead / supervisor / UI | 6.96 / 2.64 / 4.43 | 6.98 / 2.85 / 4.10 | +0.3 / +0.3 / +0.2 | **PASS** (+0.02 / +0.21 / −0.33) |
| E1 `signals`: overhead / supervisor / UI | 7.74 / 3.04 / 4.54 | 7.29 / 2.98 / 4.21 | +0.3 / +0.3 / +0.2 | **PASS** (−0.45 / −0.06 / −0.33). No pid files yet: the link watcher is Task 10 |
| E2 supervisor context switches/s, 9 idle shells | 0.06 | 0.05 | ≤ baseline + 1 | **PASS**. 0 saves and 0 saver wakeups while nothing changes: `state_saves.rs` (the saver's counters) |
| E2 / K2 UI, unfocused: frames, recalcs, layouts | 0 / 0 / 0 | 0 / 0 / 0 | 0 | **PASS** (focused: 34 and 33 frames, 0 recalcs) |
| E3 echo, idle p95 / p99 (ms) | 0.27 / 0.31 | 0.28 / 0.33 | ≤ 1 / ≤ 5 | **PASS**, saving on |
| E3 echo, flood p95 / p99 (ms) | 0.17 / 0.21 | 0.17 / 0.24 | ≤ 15 / ≤ 50 | **PASS**, saving on |
| E3 under-lock and off-lock save times | — | — | ≤ 2 ms (7 flood) / ≤ 3 ms | **not measured**: `kaava-state-bench` not built |
| E4 launch to first drawn output (ms) | 769 (range 623-990), no restore | 673 (669-674) with `restore20` | ≤ baseline + 150 | **PASS** (−97). `restore20`: 20 shells of 10 000 lines (`prepare_restore20`); each head run restored and continued all 20 (21 sessions in its state.db at the end) |
| E4 the supervisor's open, migrate and key unwrap; a restored tab's first show | — | — | ≤ 20 ms; ≤ 50 ms | not measured apart (inside the 673 ms above) |
| K3 first shows (ms): flood / history / quiet 4 MiB; flood later; catch-up | 37.7 / 21.7 / 20.6; 33.4; 16.3 | 39.3 / 19.8 / 23.3; 33.2; 16.4 | G7 ≤ 50 | **PASS** |
| E16 disk writes, agents load, 10 min (head only, every session hidden and saved) | — | 5 MiB in 600 s = **32 MiB an hour** (the process's WriteTransferCount, an upper bound: it counts its pipe writes too); snapshots 160 KB for 9 sessions | ≤ 400 MB an hour; ≤ 64 MiB stored | **PASS** |
| E17 supervisor private bytes, the echo bench's `agents` scenario (20 sessions), most seen, 2 rounds | 14.4 / 13.9 MiB | 14.6 / 14.5 MiB | ≤ 130 MiB | **PASS** (+0.3 MiB) |
| E17 / K7 bundle: JS gzip / CSS | 163.4 / 45.0 KB | 167.9 / 42.6 KB | +10 KB / +2 KB | **PASS** (+4.5 / −2.4: main's token pruning is in the head) |

Also: the clean release-supervisor builds for the crates' cost ("New crates"). Not measured: E3's save times (no bench), E4's parts, K6 (not a Phase 1 gate: chrome nodes 474 → 503, Customize's new rows).

---

### Task 10: The Claude link

**Files:**
- Create: `crates/kaava-supervisor/src/agents/mod.rs` (`AgentAdapter`: `detect`, `resume_spec`, `brief`)
- Create: `crates/kaava-supervisor/src/agents/claude/`:
  - `mod.rs`;
  - `folder.rs` (the project-folder encoder over UTF-16 code units, with the 200-character hash, C§2);
  - `pidfile.rs` (parse and accept);
  - `link.rs` (the matcher: pure, events in, link state out);
  - `watch.rs` (`dir_watch` on `sessions/`, filtered to Kaava's Claude children);
  - `agents_json.rs` (the `claude agents --json --cwd` fallback);
  - `locate.rs` (finding a transcript by id).
- Modify: `crates/kaava-supervisor/src/pty.rs` (the child's PID and creation time, from `GetProcessId` and `GetProcessTimes`), `session.rs` (`pid`, `proc_start` on the session and its row)
- Create: `crates/kaava-supervisor/tests/helpers/fake_claude.rs` (`kaava-test-fake-claude`), `tests/claude_link.rs` (the matrix), `tests/claude_link_e2e.rs`
- Modify: `crates/kaava-supervisor/src/bin/kaava-loadgen.rs` (`claude-signals` writes a pid file when a sidecar names a folder)
- Modify: `crates/kaava-ipc/src/messages.rs` (`FEATURE_AGENT_LINK`, `WatchLinks`, `Link`), fixtures, contract tests
- Modify: `apps/desktop/src/protocol.ts`, `main.ts`, `state/store.ts` (`linkOf`, one signal per session, as `titleOf`), `state/agents.ts` (the pid status as a corroborating fact), `state/signals.replay.test.ts`, `ui/Rail.tsx`, `ui/names.ts`, `ui/TerminalStrip.tsx`

**Built:**
- **Claude's folder** is `CLAUDE_CONFIG_DIR` from the tab's own environment if set, else `%USERPROFILE%\.claude`. `KAAVA_CLAUDE_CONFIG_DIR` in the supervisor's own environment overrides both, for tests. It is never passed to Claude. Under `KAAVA_TEST=1` the real folder is refused (E10).
- **At spawn,** a Claude session records its PID and creation time (FILETIME ticks, as `endpoint::process_started` gives them), and is `pending`.
- **The watch:** one `DirWatch` on `<claude>/sessions/`, started when the first Claude tab starts and stopped with the last. A change notification makes it re-read only `<pid>.json` for Kaava's live Claude children, skipping any whose size and write time haven't changed.
- **Accepting a pid file** (C§"The recommended linker"):
  - it parses (a JSON error is retried once, 50 ms later);
  - `pid` equals the child's PID **and** `procStart` equals its creation time;
  - `sessionId` is a canonical UUID.

  Anything else leaves the tab as it was. The Claude Code version is logged, without content.
- **Linked:** each new `sessionId` is a new `agent_links` row, written at once, so a crash keeps the last id. `cwd` and `status` are kept with it, and `waitingFor` is kept only in memory.
- **Not linked:**
  - still `pending` 10 s after the process started, with no trust dialog on screen (the cursor shown and the title set): `claude agents --json --cwd <cwd>` is run once (0.6 s, read-only, C§6);
  - its answer is accepted by the same PID and `procStart` rule;
  - else the tab is `not_linked`, for good.

  The trust dialog only delays the file (C§4), so `pending` lasts while it shows.
- **Finding the transcript** (C§linker step 4): `projects/<folder(cwd)>/<id>.jsonl` first, else `<id>.jsonl` in every project folder. A file is accepted only if its records carry that `sessionId`.
- **On the tab and the rail:**
  - the rail card says "Conversation saved" when linked and "Not linked" when not, with the reason in its title;
  - the tab's accessible name adds "not linked" only for an unlinked Claude tab;
  - no new pixel on a linked tab.
- **The pid file's `waiting` corroborates, never alarms** (E12). The adapter's rule is unchanged: Needs you comes only from the settled terminal signals (the cursor hidden, the title not a spinner). The pid status is a fact the adapter may read for one thing only: when the terminal already says waiting, the Needs-you line gains Claude's reason ("permission prompt"). A pid `waiting` with a working or idle terminal changes nothing. A pid `busy` never clears a Needs you.

**The matrix** (E11). The Claude research's 18 launches and its §5 scenarios, as 18 cases. Each case is a unit test of `link.rs` over the fixtures, with a fake clock and a fake folder. The ones marked e2e also run live, with the fake Claude.

| # | Case | Expected |
|---|---|---|
| L1 | Interactive start in a trusted folder (e2e) | `pending`, then linked within 2 s of the file; status `idle` |
| L2 | Untrusted folder: no file while the trust dialog shows | `pending` through the dialog (no fallback, no `not_linked`), linked after it |
| L3 | First prompt: the transcript appears about 0.8 s after Enter | the link unchanged; the transcript found by id; status `busy` |
| L4 | Two tabs started 62 ms apart in one folder (e2e) | two links, two ids, each tab its own |
| L5 | `/clear` (e2e: the fake rewrites `sessionId`) | a new link row within 1 s; the old one kept in the history |
| L6 | In-session `/resume <id>` and `/branch` | a new link row with the new id |
| L7 | Kaava's own Resume (`--resume <id>`) | linked to that id from the start |
| L8 | Fork (`--resume <id> --fork-session`) | linked to the new id from the start; the source untouched |
| L9 | `--worktree`, then exit with "Keep worktree" | `cwd` is the worktree; after exit the moved transcript is found by id in the main checkout's folder (fixture `worktree-subagent-compact-relocated.jsonl`) |
| L10 | Compaction | the link unchanged |
| L11 | Resume from another folder | the transcript found in the original folder by the id search (`resumed-after-kill.jsonl`) |
| L12 | The cwd spelled in lower case | linked; the transcript found (NTFS ignores case); the exact recorded spelling kept for Resume |
| L13 | Hard kill: the pid file is left behind (e2e) | the tab is ended, the last link kept; the stale file never re-links anything |
| L14 | A new process with a reused PID: a stale file whose `procStart` differs (e2e) | rejected; linked only when the child's own file is written |
| L15 | A torn or bad pid file: half-written JSON, no `sessionId`, an id that is not a UUID, a `pid` field that differs from the file name (e2e for the torn case) | retried once; a good second read links; else the previous state is kept, and a tab never linked becomes `not_linked` after the fallback |
| L16 | No pid file ever (a future Claude Code, or one that skips registration) | after 10 s, `claude agents --json` once; its entry accepted by PID and `procStart`; else `not_linked` |
| L17 | Claude outside Kaava: in another terminal, or typed inside a shell tab (D15) | never linked to a tab; counted as a live writer by Resume's check (Task 11) |
| L18 | The plugin's SDK transcripts in the same folder (`plugin-sdk-noise.jsonl`) | never picked: the linker doesn't watch transcript folders, and a transcript must carry the linked id |

**The fake Claude** (`kaava-test-fake-claude`). It is copied into a temporary folder with a sidecar `<exe>.claude-dir` naming the scratch Claude folder: the session's environment is the user's own, so a test can't pass it any other way. It runs as the supervisor's Claude through `KAAVA_CLAUDE_PATH`.
- **At start** it writes `sessions/<pid>.json` with its own PID and creation time, a `sessionId` (the one after `--resume`, else a new one), its cwd and `status: idle`.
- **On stdin commands** it acts as Claude would: `busy`, `waiting`, `idle`, `clear` (a new id), `prompt` (writes a transcript in the encoded folder), `exit` (deletes the file and exits 0) and `die` (exits without deleting).
- **It prints** its argv and a hash of its environment, for E13 and E14.

**Not built:** the Spy (transcript tailing for subagents and progress), descendants of a shell (D15), teammates.

**Steps:**
1. Failing tests:
   - `folder.rs`: the four vectors in the fixtures README, `ü` as one `-`, an emoji as two, exactly 200 and 201 characters;
   - `pidfile.rs`: the fixture `pid-file-waiting.json` parses; each bad shape in L15 is rejected;
   - `claude_link.rs`: L1–L18;
   - `claude_link_e2e.rs`: L1, L4, L5, L13, L14 and L15 against a real supervisor and the fake;
   - `signals.replay.test.ts` (E12): the three recordings with a pid status injected at every sample, `waiting` during every working spell and every idle spell: still 5 of 5 Needs you, 5 of 5 Done, 8 of 8 working spells, 0 false; a Needs-you line gains "permission prompt" only when both say waiting;
   - TS: `link` parsed; the rail and the accessible name.
2. Implement.
3. Mutants:
   - the `procStart` check dropped (L14 fails);
   - no retry (L15);
   - the first file in the folder taken (L18);
   - bytes instead of UTF-16 units in the encoder;
   - the fallback run while the trust dialog shows (L2);
   - a link row overwritten instead of appended (L5);
   - the watcher re-reading every file on every change (a read counter);
   - the pid `waiting` raising Needs you (E12);
   - the pid `busy` clearing it;
   - the real `~/.claude` read under `KAAVA_TEST`.
4. **E1 again**, with the `signals` case's pid files on.

**Gate:** E10 (the Claude half), E11, E12, E1.

**Verification:** Rust; TS; E1.

**Commit:** `feat(supervisor): Claude tabs linked to their conversation, read-only, by Claude's own pid file`.

**As built (Task 10):**
- **Two commits:** the supervisor and protocol; the desktop. No adapter trait yet (one agent): `agents/claude` is the adapter.
- **The matcher** (`link.rs`) is pure: pending, linked by an accepted file, each new id a new conversation (a new `agent_links` row), a moved `cwd` an update of its row, a torn read read again once 50 ms later, not linked 10 s after the start once the terminal shows Claude at its prompt (a title set, the cursor shown). A file accepted later still links a tab that was not linked. Nothing unlinks a tab: a deleted or bad file keeps the last link.
- **The watch** (`watch.rs`): one `DirWatch` per `sessions/` folder, started with its first Claude tab and stopped with its last; a folder Claude has not made yet is looked at once a second. A notification reads only Kaava's own children's `<pid>.json`, and only when its size or write time changed (a read counter proves it).
- **The child's pid and creation time** come from the process handle (`GetProcessId`, `GetProcessTimes`) and go to the session's row.
- **Protocol:** `watch_links`; `link { session_id, link: { state, conversation_id?, cwd? } }`. A watcher is told every link known at once (restored tabs' from their last `agent_links` row), then each change.
- **The desktop:** a linked Claude card says "Conversation saved", an unlinked one "Not linked" (its reason in the title); an unlinked tab's accessible name ends ", not linked". `Store.children` (main's slot for subagents) is not written: subagents need the Spy.
- **JS:** +0.83 KB minified, **+0.26 KB gzip**; CSS unchanged.
- **Not built:** the `claude agents --json --cwd` fallback (it runs Claude, and no real Claude runs here): a tab still pending at its prompt after 10 s is not linked. The pid file's status is parsed but not given to the status model, so E12 holds trivially (nothing from the pid file can raise or clear Needs you); the "permission prompt" reason on the Needs-you line is not built. The `claude-signals` loadgen's pid files (E1's watcher cost) are not built.
- **Tests:** the matrix as unit tests (`link.rs`: L1, L2, L5-L7, L9, L10, L12-L16; `watch.rs`: L4, L14, L17; `locate.rs`: L3, L9, L11, L12, L18); the folder vectors, 200 and 201 units, the Java hash; the pid file's fixture and bad shapes; `claude_link_e2e.rs` with `kaava-test-fake-claude` (no real Claude): L1, L4, L5, L13, L14, L15; `link.test.ts`.
- **Mutants: 18 of 18 killed:** procStart not checked (unit and live); no retry; any file of the id's name taken; bytes instead of UTF-16 units; not linked at the trust dialog; not linked a millisecond early; a new id not a new conversation; a link row overwritten; every file re-read; the real Claude folder read in a test; a link unlinked by a deleted file; a link never sent; the last links not told to a new watcher; TS: watch_links never sent; Not linked on a pending tab; every tab named not linked; a bad link message kept.
- **Not measured:** E1 with the watcher (needs the harness's measuring round).

---

### Task 11: Resume

**Files:**
- Create: `crates/kaava-supervisor/src/agents/claude/resume.rs` (the checks, and the **only** builder of `--resume` and `--fork-session` in the code), `tests/claude_resume.rs`, `tests/parity_claude.rs`
- Modify: `crates/kaava-supervisor/src/programs.rs` (`resume_spec(cwd, args)`: the user's environment exactly as `spawn_spec`, Claude's path, and the given args), `server.rs`, `crates/kaava-ipc/src/messages.rs` (`ResumeCheck`, `ResumeAgent`, `ResumeRefused`; `SessionInfo.resumed_from`), fixtures
- Modify: `apps/desktop/src/main.ts`, `state/store.ts`, `ui/TerminalStrip.tsx` (Resume, Choose conversation…, Open its tab, Fork instead, Dismiss), `restore.ts` (the new tab goes right after the old one)

**Built:**
- **The checks,** in order (C§6), each with its refusal reason:
  1. the tab is linked (`not_linked` → the button is **Choose conversation…**);
  2. a transcript exists for the id (`no_transcript`: "Nothing to resume: this session never got a prompt"; the brief opens instead);
  3. no live process holds the id. Every pid file in `sessions/` whose process is alive with a matching `procStart` is a writer: `live_here` (a Kaava tab: **Open its tab**) or `live_elsewhere` (another terminal: **Fork instead**);
  4. the folder: the transcript's last `relocated.relocatedCwd`, else the link's latest `cwd`, else the tab's start folder (D7), **spelled exactly as recorded**, and it still exists. If it doesn't: `folder_missing`, and the UI offers "Resume in <start folder>" or Cancel.
- **The command lines,** built only in `resume.rs`:
  - Resume: `claude --resume <id>`;
  - Fork instead: `claude --resume <id> --fork-session`;
  - Choose conversation…: `claude --resume`.

  Each runs with the user's own environment, exactly as a new Claude tab gets it, in the checked folder, in a **fresh tab with a new key** (D13), placed right after the old tab and shown.
- **One click.** Resume spawns at once when the folder is the tab's own start folder. The confirmation ("Resume in <folder>?") shows only when the folder differs or is missing.
- **The race:** `ResumeAgent` runs the checks again under the spawn's own guard. A writer that appears in between is caught there. One that appears after the spawn is Claude's own documented case (C§6, "Two `--resume <id>` at once"), and is named in the risks.
- **The before view** (D9): the old tab stays as it is, read-only, with "Before · " in its name and a **Dismiss** button. The split's Side by side puts it beside the new tab, Watch only. Dismiss closes it, which removes its rows.
- **The parity guard** (E14):
  - `spawn_spec(Program::Claude, …)` has args `[]` and exactly the user's environment;
  - the fake Claude started as a normal tab prints argv `[exe]` and the same environment hash as a shell's;
  - a source test reads `crates/kaava-supervisor/src/**/*.rs` and fails if `--resume` or `--fork-session` appears outside `resume.rs`, or `--continue` or `--session-id` appears anywhere outside tests;
  - the fake Claude folder's tree (names, sizes, write times) is unchanged by linking, every check and every brief.

**Not built:** isolating a running session in a new worktree (deferred to the repo-safety work).

**Steps:**
1. Failing tests (`claude_resume.rs`, E13): each refusal (not linked, no transcript, live in a Kaava tab, live elsewhere, folder missing, an id that is not a UUID); the good case's argv and cwd exactly; Fork's and Choose's argv exactly; a lowercase recorded folder used as it is; `relocatedCwd` preferred over the pid file's `cwd`; a stale pid file (dead process) not counted as a writer. `parity_claude.rs` as above.
   - e2e: an ended linked tab, `resume_agent` → the fake prints `[exe, "--resume", "<id>"]` in the folder; the new tab is linked to the same id (L7).
   - TS: the strip's buttons per state; one click with no confirmation in the start folder; the confirmation when the folder differs; the new tab placed after the old one; Dismiss removes the before tab.
2. Implement.
3. Mutants: the live check skipped; a stale pid file counted live; the folder canonicalized (the lowercase test); the spawn folder used instead of `relocatedCwd`; `--continue` used for Choose; an extra flag (`--verbose`) added to the argv; the environment given a variable; the checks not re-run at spawn; the old tab replaced instead of kept.

**Gate:** E13, E14.

**Verification:** Rust; TS.

**Commit:** `feat: one-click Resume of a Claude conversation in a fresh tab, after checks; never a second writer`.

**As built (Task 11):**
- **`agents/claude/resume.rs`** holds the checks and the only builder of `--resume` and `--fork-session`. The checks run in the plan's order: not linked; no transcript; a live writer (any pid file naming the id whose process runs with that `procStart`), told apart by the manager as one of Kaava's live tabs (by the child's pid) or another terminal; the folder (`relocatedCwd`, else the link's `cwd`, else the start folder, spelled as recorded, and still there).
- **Fork** runs Resume's checks without the live check (another writer is why it forks). **Choose** needs only the tab's start folder.
- **Protocol:** `resume_check` gets `resume_ready { folder, start_folder }` or `resume_refused { reason, live_session?, folder? }`. `resume_agent { mode: resume | fork | choose, folder? }` gets `resumed { from, session }` or `resume_refused`. `folder` is accepted only as the tab's own start folder, when the check said its folder is gone. The plan's `SessionInfo.resumed_from` is a field of `resumed` instead (no change to `SessionInfo`); the row's `resumed_from` is written.
- **The race:** `resume_agent` runs the checks again under the spawn guard. A tab resumed already makes a second Resume of the old tab `live_here` (tested).
- **The spawn:** `programs::resume_spec` is `spawn_spec(Claude)` (the user's own environment, Claude's path) with the arguments `resume::args` built. It uses the old tab's size, and a fresh tab with a new key. A Resume is linked to its id from the start (L7).
- **The desktop:** an ended Claude tab's strip has Resume (linked) or Choose conversation… (not linked); a tab a Resume came from has Dismiss.
  - One click when the folder is the tab's own; `confirm` ("Resume in <folder>?") otherwise.
  - The refusals: live here opens that tab; live elsewhere asks to Fork; folder missing asks to resume in the start folder; not linked runs Choose; no transcript says "Nothing to resume: this session never got a prompt."
  - The fresh tab goes right after the old one and is shown. The old one is labelled "Before · ", read-only, until Dismiss closes it (removing its rows).
- **Not built:** placing the before view in the split beside the new tab (it stays a tab); the brief instead of "nothing to resume" (Task 12).
- **JS:** +2.11 KB minified, **+0.65 KB gzip** (on top of Task 10's +0.26 KB); CSS unchanged (the strip's button uses `.btn .btn-quiet`).
- **Tests:** `resume.rs` (each mode's argv exactly; not linked; an id that is not a UUID; no transcript; a live writer, and a stale file that is not one; `alive` needs the creation time; the link's folder spelled as recorded, lower case kept; the start folder; a missing folder named; `relocatedCwd` before the link's); `claude_link_e2e.rs` E13 (live here, no transcript, ready in the start folder; Resume's argv exactly `[exe, "--resume", <id>]` in the folder, the same environment hash as a new Claude tab, linked from the start; a second Resume refused; Fork's and Choose's argv exactly; a new tab's argv is `[exe]`; Claude's folder unchanged by the checks); `parity_claude.rs` (E14: the flags in `resume.rs` only, `--continue` and `--session-id` in no code); `resume.test.ts`.
- **Mutants: 17 of 17 killed** (one, "a stale pid file counted live", once `alive` had its own test): the live check skipped (unit and live); a stale file counted live (unit and `alive`); the folder canonicalized; the link's folder before `relocatedCwd`; `--continue` for Choose (unit and parity); an extra flag; a variable added to the environment; the checks not run again at the spawn; a Resume not linked from the start; TS: one click asks anyway; elsewhere without asking; the new tab at the end; the old tab replaced; Choose sends a check.

---

### Task 12: Read-only git and the recovery brief

**Files:**
- Create: `crates/kaava-supervisor/src/git.rs` (the one module allowed to spawn git; read-only in this plan)
- Create: `crates/kaava-supervisor/src/agents/claude/transcript.rs` (the tail reader), `agents/claude/brief.rs`, `tests/claude_brief.rs`
- Modify: `crates/kaava-supervisor/src/session.rs` (at a Claude spawn, `HEAD` and the branch recorded off the spawn path), `server.rs`, `crates/kaava-ipc/src/messages.rs` (`Brief`), fixtures
- Create: `apps/desktop/src/ui/Brief.tsx`; modify `ui/TerminalStrip.tsx` (Brief), `main.ts`, `protocol.ts`

**Built:**
- **`git.rs`, per the repo-safety research (rec. 3):**
  - the real `git.exe`, found once from `git --exec-path`, never through a shell;
  - every call gets `--no-optional-locks`, `-c gc.auto=0`, `-c maintenance.auto=false`, `GIT_TERMINAL_PROMPT=0` and a null stdin, plus `-c core.fsmonitor=false` when the repo sets it to a hook path;
  - an allow-list: `rev-parse`, `symbolic-ref`, `log`, `diff --stat`, `status --porcelain=v2`;
  - a source test fails on any `Command::new("git")` outside `git.rs`.

  The repo-safety step extends this module; it doesn't replace it.
- **At a Claude spawn:** `rev-parse HEAD` and the branch, once, on a blocking task after the spawn has replied, so the spawn isn't slower (17 ms, repo-safety §5).
- **The brief** (C§7), built on request, on a background thread at below-normal priority, one at a time:
  - **Last user prompt and last assistant text:** the transcript read backwards in 4 MiB steps, split on `\n` only, a torn last line skipped, with C§7's filters (no sidechain, no meta, no compact summary, no command wrappers). Each is capped at 500 characters.
  - **The tool call in flight:** a `tool_use` with no `tool_result` of its id later in the main chain, or a `tool_result` with `toolDenialKind: "interrupted"`. It shows the tool name and its input's command or file path, capped at 200 characters, as "interrupted: outcome unknown".
  - **Files touched:** the `file_path` of `Write`, `Edit`, `MultiEdit` and `NotebookEdit` calls, and `file-history-delta.trackingPath`. A forward pass reads only lines that hold those names (memchr prefilter), over at most the last 64 MiB, and says "since <time>" when it stopped short. At most 100 files. **Git is the truth** for files changed by shell commands.
  - **Background work lost:** `Agent` calls launched async with no later `<task-notification>`.
  - **Compaction:** "compacted at <time> (manual or auto)".
  - **Git:** the branch at spawn and now, `log <spawnHEAD>..HEAD` (at most 20 subjects), `diff --stat <spawnHEAD>` and `status --porcelain=v2` (at most 50 lines). For a `--worktree` session the base is `worktree-state.originalHeadCommit`.
  - **The last screen:** the tab already shows it. The brief says so, and doesn't copy it.
  - **What couldn't be read:** unknown records and fields are ignored; unparseable lines are counted and reported. A missing transcript gives the git part, the screen and the id, and says no conversation was saved.
- **Stored sealed** (P2), in `agent_links.brief_sealed`, with the transcript's size and offset, and rebuilt only when the transcript has grown. Nothing else from the transcript is stored (D11).
- **The panel:** Brief on an ended Claude tab's strip opens it. It opens by itself when Resume is refused with `no_transcript` or the tab is not linked.

**Not built:** the Spy's live index of files touched (C§7: the brief does its own bounded pass); todos (rare here, C§7, optional).

**Steps:**
1. Failing tests (`claude_brief.rs`, over the fixtures):
   - `clear-then-killed-mid-tool.jsonl`: the in-flight `ping` call;
   - `truncated-mid-line.jsonl`: the torn line skipped, the same in-flight call;
   - `resumed-after-kill.jsonl`: interrupted, marked by the `toolDenialKind`;
   - `worktree-subagent-compact-relocated.jsonl`: `notes.txt` touched, the subagent finished (not lost), compaction found, `originalHeadCommit` as the git base;
   - `permission-denied.jsonl`: no call in flight (it was answered);
   - `plugin-sdk-noise.jsonl`: never read (a different id);
   - a string holding U+2028 doesn't split a record;
   - a 64 MiB synthetic transcript: the brief within 200 ms.
   - **E9:** every fixture's other text (tool results, replies past the cap) is absent from every decrypted sealed value, and every item is within its cap.
   - `git.rs`: the flags on every call (through a seam that records the argv); a subcommand off the allow-list refused; the source test.
   - e2e in a scratch repo: a commit and an edit after spawn show in the brief's log, diffstat and status; `index.lock` never appears while the brief runs.
   - TS: the panel's sections, and its opening on a refusal.
2. Implement.
3. Mutants: universal-newline splitting; the torn line parsed; a `tool_result` from a sidechain counted; the caps removed (E9 fails); `--no-optional-locks` dropped; the spawn waiting for git; the brief rebuilt on every request; the brief stored plain.

**Gate:** E9; E14 (the Claude folder's tree unchanged by briefs).

**Verification:** Rust; TS.

**Commit:** `feat: the recovery brief (transcript tail, tool in flight, files touched, git since spawn), read-only`.

**As built (Task 12):**
- **`git.rs`** is the only module that starts git.
  - It runs the real `git.exe` (from `git --exec-path`), never through a shell, with no console window (`CREATE_NO_WINDOW`).
  - Every call gets `--no-optional-locks` and `GIT_OPTIONAL_LOCKS=0`, `-c gc.auto=0`, `-c maintenance.auto=false`, `GIT_TERMINAL_PROMPT=0` and a null stdin.
  - It also gets `-c core.fsmonitor=false` on **every** call, not only when the repo sets a hook path. A brief runs git a handful of times, so the built-in daemon's speed doesn't matter, and no repo-configured program ever runs.
  - `diff` also gets `--no-ext-diff --no-textconv`.
  - The allow-list is an enum (`Call`): `rev-parse --verify HEAD`, `symbolic-ref --short`, `log`, `diff --stat`, `status --porcelain=v2 --branch`. A revision must be a full object id, so nothing reaches git as an option.
  - The parity guard (`parity_claude.rs`) also fails on a git process started outside `git.rs`. It now reads each file up to its `#[cfg(test)] mod` only: it used to stop at the first `#[cfg(test)]` attribute anywhere, and so missed most of `session.rs`.
- **At a Claude spawn,** `HEAD` and the branch are read on a thread of its own after the spawn has returned, and written to the row. No test can see the spawn not waiting, so no mutant covers it.
- **The brief:**
  - `transcript.rs` reads the last 64 MiB, splits on `\n` only, and never parses a torn last line or a cut window's partial first line.
  - `brief.rs` builds the items from it, pure.
  - The forward pass parses only lines holding a needle (`tool_use`, `trackingPath`, `compact_boundary`, `worktreeSession`, `task-notification`, `toolDenialKind`, `async_launched`). The backward pass parses only lines naming `"user"` or `"assistant"`, and stops once it has both items.
  - The plan's 4 MiB steps are one read of up to 64 MiB: 0.16 s in release for a 64 MiB file.
- **Kept sealed** (`agent_links.brief_sealed`, `Kind::Brief`): the transcript part only, with the transcript's path and length, rebuilt only when the length changes. The git part is read at each request and never stored.
- **The protocol:** `brief { session_id }` and `brief { session_id, brief }` (boxed in `ServerMsg`: it is the largest message). Empty items are left out on the wire.
- **The desktop:** Brief on an ended Claude tab's strip; the panel (`Brief.tsx`) shows only the sections with something in them, and says when no conversation was saved. A Resume refused with `no_transcript` opens the brief, in place of Task 11's alert.
- **The fixture `truncated-mid-line.jsonl`** cuts the `tool_use` record itself, so the plan's "the same in-flight call" can't be found. The test checks the call is not guessed: in flight none, nothing counted unreadable, the last prompt found.
- **Not built:** the Spy's live index (as planned); todos; the brief opening by itself for a tab that is not linked (it opens on `no_transcript`).
- **JS:** +2.43 KB minified, **+0.79 KB gzip**. **CSS:** +0.49 KB minified, +0.10 KB gzip (the panel's four rules).
- **Tests:** `claude_brief.rs`:
  - every fixture case; the caps at 500 and 501 characters;
  - tool results, notifications and reminders not prompts;
  - a torn tool call neither parsed nor counted; U+2028; E9 over six fixtures;
  - 64 MiB within 200 ms (release, ignored by default).

  `transcript.rs`, `brief.rs` and `git.rs` unit tests. `claude_link_e2e.rs`: in a scratch repository, a commit and an edit after the spawn in the log, diffstat and status; the branch at the start and now; `index.lock` never seen (polled every millisecond) and the index's write time unchanged; the brief kept sealed and not rebuilt with the transcript unchanged. `server_e2e.rs` and the contract tests; `brief.test.ts`.
- **Mutants: 18 of 18 killed.** Seven survived the first run and were killed once their tests could tell:
  - universal newlines;
  - the torn line parsed;
  - the text cap removed;
  - tool results kept as prompts;
  - a task notification as a prompt;
  - `--no-optional-locks` dropped (the test had compared the flags with the constant itself);
  - git started outside `git.rs` (the guard's scan).

  The other eleven were killed at once:
  - U+2028 splitting a record;
  - a sidechain's result counted;
  - a finished subagent counted lost;
  - another session's records read;
  - `GIT_OPTIONAL_LOCKS` dropped;
  - a revision not checked;
  - the brief rebuilt on every request;
  - the brief stored plain;
  - TS: the status header shown;
  - TS: an empty section shown;
  - TS: a bad brief kept.

---

### Task 13: Measure every gate, the kill tests, the docs and the hands-on list

**Files:**
- Create: `crates/kaava-supervisor/tests/state_supervisor_kill.rs` (`#[ignore]`, run by name: 40 kills of the real supervisor under the agents load)
- Modify: this plan ("As built" per task, every gate before and after), `docs/ROADMAP.md`, `docs/design/DESIGN.md` (the Resume and before-view surfaces as built), the Kaava look plan's "Deferred" rows that this plan closes

**Steps:**
1. **E5, second half:** the supervisor runs the agents load on a scratch state dir and is killed with `TerminateProcess` at a random point, 40 rounds. After each: `integrity_check` = ok; each session's restored snapshot equals one whose hash the supervisor logged as committed (a test-only log line, ids and hashes only); no session's row disagrees with its snapshot.
2. **E1–E4, E16, E17** with Task 0's harness, 4 rounds, alternating the Task 0 bin and the final one. E6–E15 are the test suites above, run once more at the final commit.
3. The hands-on round with the user (below). Fix what fails, or record a deferral with the user's agreement.

**Gate:** all of them.

**Commit:** `docs: persistence and session recovery as built, gates measured`.

**The hands-on list for the user.** A release build with the scratch identifier first, then the user's own build if they choose. Real Claude, the user's account.
1. **A reboot.** Before it:
   - three projects;
   - two Claude tabs, one mid-turn and one at a permission prompt;
   - two shells, one with a TUI open (`python`, or `less` from Git);
   - a split;
   - the window moved to the second monitor and resized.

   Reboot Windows and open Kaava. Check:
   - the window is back on that monitor, at that size, shown once with no flash;
   - the tabs, their order, their projects and the split are back;
   - the shells have new prompts under their old screens, after the grey `[Restored …]` line, and the TUI's mouse mode is gone;
   - the Claude tabs are ended, with their last frames and Resume.
2. **Resume:** one click on the mid-turn Claude tab. Claude redraws the conversation, and says the tool call was interrupted. The old tab is "Before ·", read-only. Text in it can be selected and copied. Side by side works, and Dismiss works.
3. **The command line** in Task Manager's Details tab: a normal Claude tab shows `claude.exe` with no arguments; the resumed tab shows `claude.exe --resume <id>`, and nothing more.
4. **A second writer:** run `claude --resume <id>` for the same conversation in Windows Terminal, then press Resume in Kaava. Kaava refuses and offers Fork instead. Fork opens a new conversation, and the Windows Terminal one is untouched.
5. **Not linked:** a `claude` typed in a shell tab is not linked and shows nothing new. Choose conversation… on a Claude tab opens Claude's own picker.
6. **The brief** on an ended Claude tab: the last prompt, the call in flight, the files touched, the branch, and the commits and diff since the tab started.
7. **Don't save this tab's screen** on one shell, then relaunch: the tab is back with "not saved" and no screen. Clear saved screens, then relaunch: no screens, and the tabs are back.
8. **The restore modes:** Nothing, Tabs, and Tabs and screens, each with a relaunch.
9. **A crash:** end `kaava-supervisor.exe` in Task Manager while a shell prints, then relaunch. The tabs come back, and at most the last 30 s of output is missing.
10. **A monitor unplugged** between runs: the window comes back on the remaining monitor.
11. **Speed:** switching to restored tabs feels like switching to live ones, and typing in a continued shell is as before.
12. **The questions below,** answered.

**The hands-on list, as of main `0b4b474`,** is `docs/hands-on/phase1.md`. It covers the 12 items above and adds the work merged beside this plan:
- each project's own split and preset;
- New isolated session;
- four panes and swapping;
- the folder picker;
- a monitor unplugged.

**Gates measured in Task 13** (2026-11-25, 20:28-22:20 EST; the PC quiet, other lanes waiting):
- **Bins:**
  - `perftest-9d5847a-hw` (the branch point with Task 0's mark) against `perftest-0b4b474-hw` (main). Each was built in a cargo target of its own, with the harness's window setting (below).
  - `-ToolBin` was the head's, so both bins ran exactly the same load. Task 9's round gave each bin its own tools.
- **The series:** `ui-perf.ps1 -Scratch kaava-p1 -Case whole,signals,idle,idlewake,startup,g7,echo,bundle -Rounds 4 -StartupState restore20`, alternated round by round. 51 runs: 48 counted, 3 retried for the user's input.
- **The foreground guard:** 0 ms in front, 0 ms on a monitor, no kill-switch.
- **E16 and E17** were measured right after, with no UI.
- **The K-series** (K1/K2 against the look's bins, K3's split shows, the 3/4-pane gates, K4) is left for one combined round on the final main (the coordinator's decision).

| Gate | Baseline 9d5847a | Head 0b4b474 | Budget | Verdict |
|---|---|---|---|---|
| E1 `whole`: overhead / supervisor / UI | 6.36 / 2.67 / 3.77 | 7.10 / 3.11 / 3.90 | +0.3 / +0.3 / +0.2 | **FAIL:** +0.74 / **+0.44** / +0.13. The supervisor's rise is steady round by round (+0.47, +0.44, +0.54, +0.44); the overhead's is not (−0.25, +1.30, −0.18, +1.09). Task 9 had +0.21, and Tasks 10-11 +0.04 (the Kaava look's 4ac6539 round). Being looked into |
| E1 `signals`: overhead / supervisor / UI | 7.36 / 3.02 / 4.51 | 7.59 / 2.87 / 4.71 | +0.3 / +0.3 / +0.2 | **PASS** (+0.23 / −0.15 / +0.20, the UI at the budget). The stand-in writes no pid files yet (Task 10's "not built") |
| E2 supervisor context switches/s, 9 idle shells | 0.03 | 0.07 | ≤ baseline + 1 | **PASS**. 0 saves and 0 saver wakeups while nothing changes: `state_saves.rs` |
| E2 / K2 unfocused: frames, recalcs, layouts, fits, renders | 0 / 0 / 0 / 0 / 0 | 0 / 0 / 0 / 0 / 0 | 0 | **PASS** (UI focused 1.12 → 1.51, unfocused 0.62 → 0.55) |
| E3 echo, idle p95 / p99 (ms) | 0.27 / 0.33 | 0.27 / 0.33 | ≤ 1 / ≤ 5 | **PASS**, saving on |
| E3 echo, flood p95 / p99 (ms) | 0.17 / 0.22 | 0.19 / 0.24 | ≤ 15 / ≤ 50 | **PASS**, saving on |
| E3 save, under the `sessions` lock: 10 000-line Claude-like / a flood tab holding lines back | — | 0.58 / 1.24 ms median (max 0.67 / 1.92) | ≤ 2 / ≤ 7 ms | **PASS** (`state_bench.rs`, release; snapshot 1.1 MB raw, 188 000 bytes held) |
| E3 save, off the lock (zstd + GCM + SQLite) | — | 0.70 ms median (max 0.96), 62 KB stored | ≤ 3 ms | **PASS** |
| E4 launch to first drawn output (ms) | 662 (625-1064), no restore | 1053 (748-1216) with `restore20` (21 tabs) | ≤ baseline + 150 | **FAIL:** +391 (paired +304, +559, +112, +82). Task 9 had −97. Both the launch-to-page part (head 298-582 against 285-510) and the page part (432-724 against 340-554) grew. Being looked into |
| G7 a restored tab's first show, etc. (ms): flood first / history / quiet 4 MiB / flood later / catch-up | 44.4 / 20.9 / 28.2 / 34.4 / 19.3 | 46.2 / 28.5 / 34.3 / 37.7 / 21.1 | ≤ 50 each | **PASS**, every case slower than the baseline |
| E5 crash safety: 40 kills of the real supervisor under the agents load | — | 40 of 40: `integrity_check` ok; 241 saved screens checked, each one the supervisor was committing (951 commits logged), each row agreeing with its screen and each screen opening | 0 damaged, 0 torn, every screen a committed one | **PASS** (`state_supervisor_kill.rs`, 23 minutes) |
| E5, the writer's 40 kills | — | `state_crash.rs` in the full run | as above | **PASS** |
| E6-E15 | | the suites at the final commit (below) | all pass | **PASS** |
| E16 disk, the head, the agents load for 600 s, every screen saved | — | 5.8 MiB written = **34.7 MiB an hour** (the process's WriteTransferCount, an upper bound); `state.db` and its WAL 4.3 MiB at the end | ≤ 400 MB an hour; ≤ 64 MiB stored | **PASS** |
| E17 supervisor private bytes, the echo bench's `agents` scenario (20 sessions), most seen, 2 rounds | 14.9 / 14.2 MiB | 14.7 / 14.6 MiB | ≤ 130 MiB | **PASS** |
| E17 bundle: JS gzip / CSS | 163.396 / 45.0 KB | 173.447 / 47.6 KB | +10 KB / +2 KB | **FAIL by 51 bytes / 0.6 KB.** The figure is main's whole growth since 9d5847a, not Phase 1's alone. Tasks 10, 11 and 12 add 0.26 + 0.65 + 0.79 KB gzip and 0.10 KB of CSS. Task 9's round measured +4.5 KB for Tasks 0-9, together with main's work merged by then. Since then main has added the multi-pane layouts, polish 2 and 3, and the per-project layouts. Under the per-plan reset (the user's decision), K7's new baseline is **0b4b474: JS 628 842 bytes, 173 447 gzip; CSS 47 602** |

**Looking into E1 and E4** (the same night, while other lanes built: counters and short runs, no gate series, so CPU figures carry the build load's noise):
- **E4.**
  - **No process the restore did not need.** During a `restore20` launch the head started 21 `powershell.exe` and 21 `OpenConsole.exe` (the shells continued, plus the startup case's own) and 6 WebView2 processes. No `git.exe`: Task 12's git runs only at a Claude tab's spawn and for a brief, and lane B's worktree code only for "New isolated session".
  - **`4ac6539` against `0b4b474`, 3 alternated `startup` runs each with `restore20`:** 759 / 734 / 776 ms against 760 / 740 / 1947 ms. That is the same, but for one run whose page part took 1546 ms.
  - **In the series,** three of the head's four runs had a slow launch-to-page part (497, 493, 583 ms, against about 300 elsewhere), and two a slower page part.
  - So no change since `4ac6539` explains it. What remains is a slow start now and then, in both parts. It is not yet known whether that comes from the restore or from the machine.
  - **The harness now measures the parts:** `E4.preMs` (launch to page), `E4.pageMs` (page to mark), and `E4.openMs`, the supervisor's own open, migrate and key unwrap. That last one is gated at 20 ms and was not measured before; it comes from the supervisor's open line, which now says how long the open took.
  - **Proposed:** E4 over 8 rounds in the quiet round, with the parts.
- **E1's supervisor.**
  - **Nothing on the output path has changed since `4ac6539`.** `server.rs` gained the isolated-session and brief messages only, `session.rs` gained the spawn-time git and the worktree, and no dependency moved.
  - **The supervisor alone** (whole's load, no UI, 60 s after 25 s): base 2.29 / 2.44, `4ac6539` 2.11 / 2.44, head 2.29 / 2.68, and head with Tabs (no screens saved) 2.86 / 2.21. No difference beyond the noise. I/O: the saver's 2.5-3 writes and about 5 KiB a second; reads alike.
  - **With the UI** (`whole`, 2 rounds, three bins): base 2.93, `4ac6539` 2.65, head 3.15.
  - So the steady +0.44 of the quiet series is Phase 1 as a whole against no persistence, Tasks 0-11, rather than anything since. Task 9 measured +0.21 for Tasks 0-9, and the look's round +0.04 for Tasks 10-11.
  - **Proposed:** in the quiet round, the head with `-RestoreMode tabs` beside the head and the baseline. The difference is the screen saver's share, and what is left over is the persist and link traffic.

Two findings came out of the setup:
- **tao ignores a window position on no monitor.** The harness's window was built at its default place (256,256) for about 80 ms. It is now built at the corner past the rightmost monitor.
- **A shared cargo target can mix trees.** Cargo keys a workspace crate's build without its absolute path, so two trees of the same crates can reuse each other's builds. 008bf9a's supervisor was compiled against 0b4b474's `kaava-ipc` and failed. The Kaava look's bins were checked: `a3b83db` and `f21c653` took 008bf9a's supervisor and engine, but those three commits have the same `crates` and `vendor`. `4ac6539` compiled its own workspace crates and took the vendored engine, which is unchanged. So the earlier comparisons stand.

**Tests at the final commit** (`phase1-task13`):
- `cargo test --workspace`: 742 passed, 0 failed, 26 ignored (benches and the long runs, run by name).
- Desktop: 1 236 passed, 5 skipped.
- `build_tokens.py --check` 0 failing pairs; the Python tools' tests 20 passed.
- The new tests, each seen failing first:
  - the commit log (`snapshots.rs`: only with both variables exactly "1", ids and hashes only);
  - the harness window's corner (`lib.rs`: one monitor at 125 %, two side by side, a tie);
  - the guard naming a window on a monitor and leaving out a layered window never drawn (`ui-perf-lib.test.mjs`).
- **Mutants:** 7 of 7 killed. Rust 5: the commit log on with one variable; FNV's prime changed; the log naming the compressed bytes, not the stored ones (the kill test fails at round 0); the corner of the leftmost monitor; the corner in physical units. Harness 2: the layered window counted; the window on a monitor not named.

**As built (Task 13):**
- **The kill test** (`tests/state_supervisor_kill.rs`, `#[ignore]`, run by name):
  - The real supervisor runs on a scratch state folder under the agents load: 8 claude-like sessions and a flood, plus 4 shells that write a 1 s burst every 3.5 s, so saves are frequent.
  - It is ended by `TerminateProcess` (on the test's own child handle) at a random 2–40 s, 40 times. Between rounds it starts again on the same folder.
  - After each kill:
    - `integrity_check` is ok;
    - every saved screen's bytes hash to one the supervisor logged just before committing it;
    - each screen's `last_saved_offset` is its own offset;
    - every screen opens (its seal covers the record's columns).
  - The log line is test-only: `snapshots::log_commit`, on only with `KAAVA_TEST=1` and `KAAVA_TEST_COMMITS=1`. It names the session id and the FNV-1a hash of the stored bytes, never the screen. It is written just before the commit, so a row found after a kill is always one the log named.
- **E3's bench** (`tests/state_bench.rs`, `#[ignore]`, release) is the plan's `kaava-state-bench`, as a test rather than a binary.
  - Under the lock it times what `Session::save_snapshot` does: settle the engine, then take its snapshot. Off the lock it times `snapshots::store` (zstd, GCM, SQLite) on a scratch `state.db`. Each figure is the median of 31.
  - The cases are a 10 000-line Claude-like session at 160x45, and a flood holding plain lines back (`feed_deferred`, 188 000 bytes held).
- **The harness, safer:**
  - `KAAVA_HARNESS_WINDOW` now builds the harness's window at the bottom-right corner of the monitor that reaches furthest right (`corner_past_monitors`). tao keeps a window's position only if it is on a monitor, edges included; otherwise it builds the window at its default place. That is why 996f969's position past every monitor appeared at 256,256 for about 80 ms. The window is then moved where the harness asked.
  - The guard names, read-only, each window of the run that comes onto a monitor (class, main or not, extended style, rectangle). It no longer counts a layered window that never had its attributes set, since Windows never draws one. The 18x18 helper window of the single-instance plugin (`<identifier>-sic`, `WS_VISIBLE` and `WS_EX_LAYERED` at 0,0) was the head's "92 ms on a monitor".
- **The baselines carry the same harness-only setting.** It is a backport of the change above, applied to scratch rebuilds only, under the perftest identifier and the variable, as Task 0's mark was applied to 9d5847a. Without it an old bin's window was activated at its first show:
  - the bins build the window hidden and show it with `SW_SHOW`;
  - once the user has been away long enough for Windows' foreground lock to lapse, that show takes the foreground;
  - in the first try of this round, the 9d5847a bin's window was in front 126 ms in, and the guard's kill-switch stopped it at 138 ms;
  - the round was stopped there and started again with the rebuilt bins.
- **Each bin in a cargo target of its own** (`%TEMP%\kaava-t13-<commit>-target`). Cargo keys a workspace crate's build without its absolute path. So two trees of the same crates sharing a target can reuse each other's builds when the older tree's files are older than the build: 008bf9a's supervisor was compiled against 0b4b474's `kaava-ipc` and failed. Bins built into one shared target from several trees, such as the Kaava look's `kaava-look-target`, may hold another tree's workspace crates.

**The final quiet round, main `46188b9`** (2026-11-26, 00:08-03:44 EST; every other lane finished, the user asleep):
- **Phase 1 complete,** with the tour, the Agent Spy, the status bar (repo watcher and storm cap) and the Spy's edits feeding the repo watcher.
- **Bins,** each built in a cargo target of its own:
  - `perftest-46188b9`, and a copy of it with `restore-mode.txt` = `tabs`, so one series alternates the head with itself saving no screens;
  - the baselines from Task 13: `9d5847a-hw` for the E-gates, `0b4b474-hw` for the K and A gates (the new K7 baseline), and `a3b83db-hw` and `4ac6539-hw` for K3.
- **Load:** the head's tools for every bin.
- **The harness:** `final-gates-46188b9`. It fixes the driver's `load`: 5f9c4ac had broken every run on main.
- **The foreground:**
  - 120 UI runs: all counted, 0 ms in front, 0 ms on a monitor, no kill-switch, no input.
  - The visibility check first: 0 and 0.
- **Not changed:** the screen saver's cadence (see E1).

| # | Gate | Budget | Before | Head `46188b9` | Verdict |
|---|---|---|---|---|---|
| E1 | `whole`, 9d5847a-hw → head, 4 rounds, each bin alternated with the head saving no screens | supervisor, overhead ≤ +0.3; UI ≤ +0.2 | supervisor 2.93, overhead 6.71, UI 3.60 | supervisor **2.99 (+0.06)**, overhead **6.76 (+0.05)**, UI **3.72 (+0.12)**. The head with Tabs (no screens saved): 2.91 / 6.38 / 3.46 | **PASS.** The screen saver costs about **0.08** points. Task 13's +0.44 does not come back, so the 2-minute cadence the user allowed is not needed and was not made |
| E4 | launch to first output, `restore20` (21 tabs), 8 rounds | ≤ baseline + 150 ms; the supervisor's open ≤ 20 ms | 629 ms (611-918), no restore; launch to page 297, page 329 | **746** ms (736-795): launch to page **299**, page **455**; the supervisor's open, migrate and key unwrap **5.6** ms (4.5-5.9) | **PASS (+117).** The restore costs the page about 126 ms; the launch part is the baseline's. The head was steady in all 8 runs; the baseline had three slow launches (527, 546, 399 ms), the variance that failed Task 13's 4 rounds |
| K1 | `whole`, 0b4b474-hw → head, Agents | UI ≤ +0.5; overhead ≤ +0.5 | UI 4.07, overhead 7.18 | UI **3.76 (−0.31)**, overhead **6.74 (−0.44)** | **PASS** |
| K1 | `signals` | as above | UI 4.43, overhead 7.58 | UI **4.29 (−0.14)**, overhead **7.78 (+0.20)** | **PASS** |
| K2 | idle, 9 shells | ≤ +0.2; unfocused 0 frames, 0 recalcs | focused 1.38, unfocused 0.08 | focused **1.09**, unfocused **0.10 (+0.02)**; 0 frames, 0 recalcs unfocused | **PASS** |
| A1 | the `spy` case: signals plus transcripts | supervisor ≤ +0.3; UI ≤ +0.2 | supervisor 2.96, UI 4.62 (uiCdp 4.57) | supervisor **3.77 (+0.81)**, UI **6.00 (+1.38)** (uiCdp 5.99, +1.42) | **FAIL**, both. The Spy's own cost under its load; its agent is fixing it (the coordinator) |
| A2 | `idlewake`, 9 shells, 60 s | context switches ≤ baseline + 1; 0 transcript reads, 0 spy messages | 0.06 a second | **0.05** a second | switches **PASS**; the read and message counters are the Spy's test hook, not read by the harness |
| R1 / B2 | idle cost of watching: 11 checkouts of *large* (50 000 files), 600 s, `kaava-repo-watch` | ≤ 0.1 % of a core; ≤ 1 git spawn per worktree per 5 min, 0 with no file change | — | **0.0026 %** (0.016 s of CPU), **0** git spawns, 30 safety polls all skipped, 0 file wakes | **PASS** (the fixture built and deleted; 1.7 TB free) |
| R2 / B3 | cost under activity: 5 checkouts of *small*, 1 edit a second each for 60 s with a build writing; 4 runs | watcher ≤ 1 % of a core; ≤ 1 status per worktree per 500 ms; the build alone wakes nothing | — | the watcher **0.94, 1.27, 1.55, 1.75 %** (median **1.41 %**); 67 statuses for 300 edits each run (bound 610); the build alone 0 kept events, 0 statuses, 0-0.47 % | statuses and the build **PASS**; **CPU FAIL** (one run of four under 1 %) |
| K3 | a tab shown into a split pane, Agents, 4 rounds | ≤ 50 ms | claude-like: a3b83db 56.2, 4ac6539 58.6; the flood: 45.5, 44.7 | claude-like **48.0**; the flood **52.5** | claude-like **PASS** (the K3 fix, 777c60b, 10 ms better than both); **the flood FAIL**, about 7 ms slower than both |
| 3/4 panes | the proposed gates. CPU: N panes ≤ one tab + 1 + 0.5 × (N − 2) by uiCdp. Show: ≤ 50 + 10 ms a pane after the first | | `whole` uiCdp 4.25; `splitf` 25.84 (the K3 series) | uiCdp: `split3c` 4.56 (+0.31 of 1.5), `split4c` 5.12 (+0.87 of 2.0), `split3f` 25.30, `split4f` 25.77 (≤ `splitf` + 0.5 and + 1.0). Shows: `splitc` 48.5, `split3c` 55.4, `split4c` 53.5, `split3f` 60.9, `split4f` 69.6 | **PASS**, all. With the flood, the shows are 21 and 17 ms better than in the 4ac6539 round (82.0, 86.6) |
| K4 | project switch, per-project layouts, 4 rounds | ≤ 50 ms | — | floodToFlood **36.2**, floodToClaude **23.4**, claudeToFlood **34.4**; 3 of 56 switches over 50 (the most 57.6) | medians **PASS** |
| K6 | chrome DOM | ≤ 1 500 | 534 | **548** (most 858); 366 in the K4 load | **PASS** |
| K7 | bundle against 0b4b474 (173 447 bytes JS gzip, 47 602 CSS) | the Spy plan: main JS ≤ +5 KB gzip, CSS ≤ +1.5 KB; a lazy chunk ≤ 6 KB gzip | | main JS 627 817 bytes, **172 523 gzip (−0.9 KB)**; CSS **48 902 (+1.3 KB)**; chunks: SpyDetail 0.70 + 0.38 KB, RepoDetail 0.99 + 0.35, Tour 3.22, jsxRuntime 5.72 (the lazy chunks' shared runtime) | **PASS** |

Results: `%TEMP%\kaava-p1\perf-fin-*` (UI) and `%TEMP%\kaava-repo-safety\results` (B2, B3).

**The re-measure on main `24da598`** (2026-11-26, 05:00-06:20 EST; quiet, the same guard and rules)
- **What changed since `46188b9`:**
  - the Spy's cost fix (`a243ea3`);
  - the tour no longer re-reads the layout (`edf3a6c`);
  - the harness sets `tour_seen` before each load (`e83415e`; `-FirstLaunch` leaves the tour open);
  - B3's storm backoff and the root watched as a tree (`409aaa1`).
- **The head** is `perftest-24da598`, in a cargo target of its own. There is also a copy of it with `spy-off.txt`: its supervisor's Claude folder is an empty one, so the Spy and the link see nothing while the stand-ins write as before.
- **Baselines:** as in the round above.
- **Foreground:** 40 UI runs and the visibility check, all counted. 0 ms in front, 0 ms on a monitor, no kill-switch.

| # | Gate | Budget | Baselines | Head `24da598` | Verdict |
|---|---|---|---|---|---|
| K3 | a tab shown into a split pane, Agents, tour seen, 4 rounds | ≤ 50 ms | claude-like: a3b83db 57.4, 4ac6539 59.3; the flood: 48.5, 48.0 | claude-like **58.3**; the flood **50.4** | **FAIL** for all three bins on the claude-like show, and the head is level with both. Each bin's runs fall into two groups, about 42-47 or 57-61 ms (head 41.9, 59.5, 59.4, 57.2). Last night all four of the head's runs fell low, 43.4-51.8 ms. The flood: the head 0.4 ms over, and 2 ms behind the older bins |
| K3, the tour open | `splitf`, the head alone, `-FirstLaunch`, 4 rounds | ≤ 50 ms | the head with the tour seen: 50.4 | **48.9** (44.9-53.5) | the tour fix holds: an open tour costs the show nothing |
| A1 | the `spy` case, 0b4b474-hw → head, 4 rounds, the head also with the Spy off | supervisor ≤ +0.3; UI ≤ +0.2 | supervisor 3.02, UI 4.99 (uiCdp 4.88) | supervisor **3.67 (+0.65)**, UI **6.37 (+1.38)** (uiCdp 6.09). The Spy off: supervisor 3.33 (+0.31), UI 4.76 (−0.23) | **FAIL**, both, though the supervisor is better than at 46188b9 (+0.81). The Spy itself is supervisor **+0.34** and UI **+1.61** (on against off). The rest of the supervisor's +0.31 is the head's other work under this load. The case's sessions run in a folder that is not a repository, so the status bar is not in this figure |
| R2 / B3 | 5 checkouts of *small*, 1 edit a second each for 60 s with a build writing; 4 runs | the watcher ≤ 1 % of a core | 46188b9: median 1.41 % | **0.330, 0.330, 0.355, 0.254 %** (median **0.33 %**); 30 statuses for 300 edits in each run; the build alone: 2 events seen, 0 kept, 0 % | **PASS**, every run. 5.2-7.3 ms of the watcher's CPU per status run. The harness doesn't report CreateProcess spikes as such |
| K6 | chrome DOM | ≤ 1 500 | | **570** (the split load), **844** (the Spy load, with its rail rows) | **PASS** |
| K7 | bundle against 0b4b474 | main JS ≤ +5 KB gzip, CSS ≤ +1.5 KB; a lazy chunk ≤ 6 KB | 173 447 / 47 602 | main JS 627 908 bytes, **172 570 gzip (−0.9 KB)**; CSS **48 902 (+1.3 KB)**; chunks SpyDetail 0.70 + 0.38 KB, RepoDetail 0.99 + 0.35, Tour 3.27, jsxRuntime 5.72 | **PASS** |

Results: `%TEMP%\kaava-p1\perf-fin2-*` and `%TEMP%\kaava-repo-safety\results`.

**The round on main `4a11aae`** (2026-11-26, 14:26-18:00 EST; the PC quiet, the user away)
- **What landed since `24da598`:** the Spy's second A1 fix, review cards and timelines, the collision radar, the quota forecaster, the master controller M1, and Peek with its preview grid.
- **The head** is `perftest-4a11aae` (it carries `kaava-statusline.exe`), built in a cargo target of its own, plus a copy of it with `spy-off.txt`.
- **Baselines:** `9d5847a-hw` (E), `0b4b474-hw` (K, A and the idle check), `a3b83db-hw` and `4ac6539-hw` (K3).
- **Load:** the head's tools for every bin; `tour_seen` set before each load.
- **Foreground:** 108 UI runs and the visibility check, all counted. 0 ms in front, 0 ms on a monitor, no kill-switch, no input.
- **Budgets:** the revised ones. A1 is supervisor ≤ +0.4 and UI ≤ +0.7. K3 is each case's median ≤ 60 ms and ≤ the older bins' median + 5 in the same series.

| # | Gate | Budget | Baseline(s) | Head `4a11aae` | Verdict |
|---|---|---|---|---|---|
| E1 | `whole` vs 9d5847a-hw, 4 rounds | overhead, supervisor ≤ +0.3; UI ≤ +0.2 | overhead 6.57, supervisor 2.65, UI 3.87 (uiCdp 3.69) | overhead **7.55 (+0.98)**, supervisor **3.12 (+0.47)**, UI **4.30 (+0.43)**; uiCdp 3.69 (**+0.00**) | **FAIL.** Paired rounds, supervisor: +0.65, −0.26, +0.83, +0.36. The UI's own CPU (uiCdp) is unchanged, so the overhead and perf-sample UI rise is the supervisor's and the WebView2 processes' other than the page. Against 46188b9's +0.06 it is a regression since then |
| E4 | `restore20`, 8 rounds | ≤ baseline + 150 ms; the open ≤ 20 ms | 624 ms (611-787); launch to page 291, page 332 | **742** ms (724-944): launch to page 291, page 446; open **6.2** ms | **PASS (+118).** Main JS at 179.75 KB did not move startup: the launch part is the baseline's, the page part as at 46188b9 (455) |
| A1 | `spy` vs 0b4b474-hw, the head also with the Spy off | supervisor ≤ +0.4; UI ≤ +0.7 | supervisor 3.26, UI 4.55 (uiCdp 4.27) | supervisor **3.63 (+0.37)**, UI **5.95 (+1.40)** (uiCdp 6.37, +2.10). The Spy off: supervisor 3.24 (−0.02), UI 4.06 (−0.49) | supervisor **PASS**; **UI FAIL.** The Spy itself (on against off) is supervisor +0.39 and UI +1.89 (uiCdp +1.97). K6 under it: 965 |
| A2 / E2 / idle | `idlewake` vs 0b4b474-hw (every feature on, nothing happening) | context switches ≤ baseline + 1; 0 wakeups from the new features | 0.06 a second | **0.68** a second (0.57-0.81) | within E2's +1, but **11 times the baseline**. The idle gates of the new features (radar X2, usage U2, the review V2 idle, controller C5, Peek closed) each say 0 wakeups, so something new wakes about once every 1.5 s. Not yet traced to a thread (see below) |
| K2 | `idle`, 9 shells | ≤ +0.2; unfocused 0 frames, 0 recalcs | focused 0.99, unfocused 0.65 | focused **1.17 (+0.18)**, unfocused **0.16**; 0 frames, 0 recalcs, 0 layouts, 0 fits, 0 renders unfocused | **PASS**: the chrome draws nothing while idle |
| K1 | `whole` vs 0b4b474-hw | UI ≤ +0.5; overhead ≤ +0.5 | UI 3.58, overhead 6.32 | UI **3.56 (−0.02)**, overhead **6.66 (+0.34)** | **PASS** |
| K1 | `signals` | as above | UI 4.02, overhead 6.70 | UI **4.00 (−0.02)**, overhead **7.58 (+0.88)**; supervisor 2.93 → 3.39 | UI PASS; **overhead FAIL** |
| K3 | split shows, 4 rounds | each median ≤ 60 and ≤ the older bins' + 5 | claude-like: a3b83db 58.4, 4ac6539 54.4; the flood: 46.4, 49.6 | claude-like **53.4**; the flood **48.0** | **PASS**, both |
| 3/4 panes | 2 rounds; the proposed gates | CPU: one tab + 1 + 0.5 × (N − 2) by uiCdp; show ≤ 50 + 10 a pane after the first | `whole` uiCdp 3.97, `splitf` 26.02 | uiCdp: `split3c` 4.51 (+0.54 of 1.5), `split4c` 4.90 (+0.93 of 2.0), `split3f` 25.48, `split4f` 25.79. Shows: `split3c` 67.1, `split4c` 67.3, `split3f` **76.4**, `split4f` **84.9** | CPU **PASS**. Shows: claude-like PASS; **with the flood FAIL** (budgets 70 and 80), and 15 ms slower than at 46188b9 (60.9, 69.6) |
| K4 | project switch, 4 rounds | ≤ 50 ms | | floodToFlood **37.0** (most 51.0), floodToClaude **23.6**, claudeToFlood **34.6** | **PASS** |
| K6 | chrome DOM | ≤ 1 500 | 520 | **583**; 634 (split load), 965 (Spy load), 388 (K4 load) | **PASS** |
| R1 / B2 | 11 checkouts of *large*, 600 s idle, `kaava-repo-watch` | ≤ 0.1 % of a core; 0 git spawns with no file change | | **0.0000 %** (0.000 s of CPU), 0 git spawns, 30 polls all skipped, 0 file wakes | **PASS** (fixture built and deleted) |
| R2 / B3 | 5 checkouts of *small*, 1 edit a second each for 60 s with a build writing; 4 runs | the watcher ≤ 1 % of a core | 24da598: median 0.33 % | **0.406, 0.558, 0.330, 0.279 %** (median **0.37 %**); 37 statuses for 300 edits each run; 6.8-9.3 ms a status run | **PASS**, every run |
| A9 | the echo bench's `flood` with a Peek at 4 fps on the flood tab (`--peek`) | idle p95 ≤ 1, p99 ≤ 5; flood p95 ≤ 15, p99 ≤ 50 ms | | idle **0.27 / 0.34**; flood **0.15 / 2.35** (max 5.27) ms; 0 resyncs | **PASS** |
| K7 | `pnpm k7` | main JS ≤ 180 KB gzip; CSS ≤ 50 KB; each lazy chunk its plan's cap (6 KB unless set) | | main JS **179.75 / 180** KB (first load with jsxRuntime 185.47); CSS **45.51 / 50**; every chunk under its cap, the closest Collision 4.99 / 5.00 and Usage 5.43 / 6.00 | **PASS**, with 0.25 KB left on main JS |

**Gates still unmeasured, and what each needs:**
- **V1 (timelines' CPU), X1 (the radar under edits), U1 (usage records on every assistant line):** each is the `spy` case with more load. A `spy` variant needs the stand-in (`kaava-loadgen claude-transcripts`) to write usage records and file edits into 2 shared worktrees. That is more than 30 minutes of loadgen work, so it was not done tonight. The plain `spy` figures above bound them from below.
- **V2/V4, X2, U2, C5 (the idle gates):** each counts its own wakeups and timers through a test hook. The harness sees only the supervisor's total, the 0.68 a second above. Tracing it needs per-thread counters with thread names (`GetThreadDescription`) in `idlewake`, which is about 30 minutes; not done.
- **V3, U3, U8, X5:** benches or e2e tests of their own (`spy_bench`, the status-line command 100 times, the echo bench's agents scenario with an index): run with the plans' own tests, not the UI harness.
- **X3, U7, C6, C7, V6, V7 (latencies):** UI marks the harness does not read yet.
- **A8 (Peek's frames a second, the frame under the lock ≤ 0.5 ms):** the echo bench doesn't print Peek's frame counter; it needs that counter in its `--peek` output.
- **The rest (V8-V11, X4, X6-X9, U4-U6, U9-U11, C1-C4, C8, C9):** the plans' unit and e2e tests.

**The supervisor's idle wakeups, traced** (2026-11-26, 17:45-21:00 EST; the `supervisor-idle` lane; the user back from about 19:50, so 6 of 24 runs in the last series were retried or skipped for input; 0 ms in front, 0 ms on a monitor throughout)
- **The harness now names each thread.** `idlewake` reads each supervisor thread's name with its count (`GetThreadDescription`; an unnamed one by where it started, `?module+0x..`), and reports the switches per name (`E2.thread.<name>`). The watcher threads carry whose watch they are (`fs-watch-usage`, `-plan`, `-repo`, `-spy`; `dir-watch-endpoint`, `-statusline`, `-link`, `-spy`).
- **What woke, on 4a11aae with the user's own Claude folder** (2 runs while a few agents worked): **5.72** a second (4.78-6.66). The usage service **2.49**, the file watches **2.19** (the usage service's watch on `projects\`, and the plan watch on the home folder), the runtime 0.51 (the `usage` messages), the state thread 0.41 (the usage flush), the endpoint keeper and `main` 0.09. Everything the idle gates name (radar, review, receipts, link, Spy, Peek, signals, saver, repo hub, plan thread) **0**. The round's 0.68 was the same thing with fewer agents at work: other Claude Code sessions writing their transcripts, and the home folder's files.
- **The fixes:**
  - the usage service is woken once per coalesced read, not once per transcript write it is told of (`c620d1c`; 40 writes in a second: 42 passes of its loop before, at most 12);
  - the plan watch waiting for `docs\` asks Windows for folder names only, so a home folder's own files never wake it (`85c98cc`; 40 writes: 80 events before, 0);
  - the harness gives each run's supervisor an empty Claude folder of its own (`projects\` and `sessions\` in it), never the user's: a run measures its own load, not the PC's (`03ae128`).
- **The figures, all with the run's own Claude folder:**

| Gate | Baseline | `4a11aae` | Fixed | Verdict |
|---|---|---|---|---|
| `idlewake`, switches a second (0b4b474-hw series, 2 rounds) | 0.06 (0.05-0.08) | 0.32 (0.13-0.50; the plan watch 0.08-0.44 while the user worked) | **0.11** (0.10-0.11) | **PASS** (≤ baseline + 1); what is left is the endpoint keeper's 60 s fallback (`dir-watch` and `main`, 2 a minute) and Windows' pool threads, as in the baseline |
| E1 `whole` vs 9d5847a-hw, 3 rounds | supervisor 2.81, overhead 6.50, UI 3.72 (uiCdp 4.15) | supervisor 2.76 (−0.05), overhead 7.23, UI 4.52 | supervisor **2.89 (+0.08)**, overhead 7.56 (+1.06), UI 4.24 (+0.52), uiCdp 4.09 (−0.06) | supervisor **PASS**: the round's +0.47 does not come back without the user's Claude folder. Overhead and UI **FAIL**, from WebView2's processes other than the page (uiCdp is level): the desktop lane's |
| K1 `signals` vs 0b4b474-hw, Agents, 2 rounds | supervisor 3.41, overhead 7.75, UI 4.34 | supervisor 2.89, overhead 8.55 (one run 9.54 with UI 6.97, the user at work) | supervisor **3.16 (−0.25)**, overhead **7.60 (−0.15)**, UI **4.45 (+0.11)** | **PASS** |
| K2 `idle`, 9 shells, 2 rounds | focused 1.35, unfocused 0.10 | 0.99, 0.03 | **1.01, 0.08** | **PASS** |

- **With the watchers' threads named** (`d745c66`, 2 rounds against 4a11aae): **0.13** (0.08-0.18) against 0.22 (0.18-0.26). What is left: `dir-watch-endpoint` and `main` (the endpoint keeper's 60 s fallback, 1-2 a minute each), Windows' pool threads (1-3 a minute), and in one run `fs-watch-plan` 4 a minute: folders made or removed in the home folder, which the plan watch must see (one of them could be `docs\`).
- **Per thread under `whole`** (a read-only side sampler, 10 s): the supervisor's CPU is the readers feeding the engines (`pty-reader`, 2.3-2.9 % of a core) and the runtime (0.2 %), the same in every bin; no feature thread shows. Its spread between runs (2.4-3.3) is as wide as any difference between the bins.
- **Not fixed, and why:** with other Claude Code sessions writing, the usage service's watch still wakes its own thread on each write Windows reports (about 2 a second with a few agents), and its read every 2 s, model run and message follow: the forecaster's job. Delaying the watch's re-arm until the read is due would fold those too, at the risk of an overflow (a full look); not tried tonight.

Results: `%TEMP%\kaava-supidle\perf-before-wake`, `perf-wake-quiet`, `perf-e1`, `perf-k1`, `perf-wake-named`; the sampler's `supthreads.jsonl`.

**The harness's new gates** (2026-11-27, 00:24-01:50 EST, branch `harness-gates`; a small series to prove each case, 2 rounds, then 4 rounds of the CPU cases)
- **Built:** `kaava-loadgen claude-transcripts` gives each stand-in files of its own (A1 decided so by the user, 2026-11-26: the radar's cost under collisions is X1), and takes `--collide N`, `--usage` and `--turn-every S`. `ui-perf.ps1` gains `collide`, `edits`, `usage`, `review` (CPU), `radarlag`, `usagelag`, `reviewlag`, `buildmap` (latencies, timed in the page from the harness's own write or click to a frame after the change: no mark in the app, main JS unchanged) and `echopeek` (A8 and A9).
- **Bins:** the head `perftest-2bd5680` (its own cargo target) and `0b4b474-hw`; the head's tools for both. The PC was not quiet: other lanes built and measured between the series (the lock was taken for each), and the two rounds of a case spread up to 2 points. Read these as first figures, not verdicts.
- **Foreground:** 40 UI runs, 0 ms in front, 0 ms on a monitor, no input.
- **Then 4 rounds of the CPU cases in one series** (01:17-01:50, the head alone: `spy`, `usage`, `edits`, `collide`, `review`, in that order each round), so that X1, U1 and V1 each have their comparison beside them. The X1, U1 and V1 rows give those; the 2-round figures first are in brackets.

| # | Case | Budget | Comparison | Head `2bd5680` | First verdict |
|---|---|---|---|---|---|
| A1 | `spy` vs 0b4b474-hw, each stand-in on its own files | supervisor ≤ +0.4; UI ≤ +0.7 | supervisor 2.99, UI 5.86 (uiCdp 6.05) | supervisor **2.84 (−0.15)**, UI **7.41 (+1.55)** (uiCdp 7.48, +1.43); 0 banners | supervisor PASS; **UI FAIL**, as at 4a11aae (+1.40, paired +1.48 and +1.64 here): the collision banners were not A1's UI cost |
| X1 | `collide` (8 stand-ins sharing 50 files in 2 worktrees, R2's build storm in one) vs `edits` (the same edits, none shared), 4 rounds | supervisor ≤ +0.1; UI ≤ +0.1 | supervisor 4.63, UI 6.01 (uiCdp 5.92) | supervisor **4.50 (−0.13)**, UI **9.41 (+3.40)**, uiCdp **8.82 (+2.90)**; 8 banners up. Paired UI: +2.1, +3.8, +3.3, +3.2 [2 rounds: −0.27, −0.86, uiCdp +0.24] | supervisor PASS; **UI FAIL**: banners shown cost the page about 3 points. The 2-round series disagreed, so worth a quiet repeat |
| U1 | `usage` vs `spy`, 4 rounds (the projects folder there from the start in `usage` only) | supervisor ≤ +0.2; UI ≤ +0.05 | supervisor 3.38, UI 6.37 (uiCdp 6.62) | supervisor **4.04 (+0.66)**, UI **6.41 (+0.04)** (uiCdp 6.80, +0.18) [2 rounds: 3.92, 6.65] | **supervisor FAIL**; UI PASS by perf-sample, over by uiCdp |
| V1 | `review` (a turn ending every 60 s, in the 2 worktrees) vs `edits` (the same worktrees and edits, no turns), 4 rounds | supervisor ≤ +0.15; UI +0.0 (no card open) | supervisor 4.63, UI 6.01 (uiCdp 5.92) | supervisor **4.84 (+0.21)**, UI **6.77 (+0.76)** (uiCdp 6.54, +0.62) [2 rounds: 6.61, 7.33] | **FAIL**, both: the supervisor just over, the UI clearly |
| X3 | `radarlag`, 10 probes | banner p95 ≤ 1 s; cleared p95 ≤ 2.5 s | | banner **385** median, p95 **824** ms; cleared **2480** median, p95 **3935** ms | banner PASS; **cleared FAIL** |
| U7 | `usagelag`, 10 probes each | linked ≤ 1 s, other files ≤ 2 s (p95) | | linked **115** median, p95 **718** ms; another terminal's **1752** median, p95 **2015** ms | linked PASS; other **FAIL by 15 ms** (2 s coalescing, then the 1 s send pacing) |
| C6 | `buildmap`, 4 phases of 40 tasks | first render ≤ 50 ms; DOM ≤ 900 | | first open **26.6** ms (with its chunk), again **4.1** ms; the sheet **510** nodes | **PASS**; the re-render after a change (≤ 16 ms) is not measured |
| C7 | `buildmap`, 10 saves | the board changed p95 ≤ 1 s | | median **487**, p95 **971** ms | **PASS**, close |
| V6 | `reviewlag`, light (the stand-ins' small reviews, not the 64 MiB fixture) | cold p95 ≤ 300 ms; cached ≤ 50 ms | | cold **240, 531** ms; a card seen before **266** median (127-460) | **FAIL** even light; "seen before" may not be cached (a new turn makes a new review) |
| A8 | `echopeek`: a Peek at 4 fps on the flood tab | ≤ 4 frames a second; the frame under the lock ≤ 0.5 ms | | **3.81** frames a second; the grid's copy p99 **0.03** ms; the whole hold of the lock (the engine settled with the flood's pending output, then the copy) p50 **4.97**, p99 **13.1** ms | frames and copy **PASS**; the hold is the engine's settle, not Peek's frame |
| A9 | the same run's echo | idle p95 ≤ 1, p99 ≤ 5; flood p95 ≤ 15, p99 ≤ 50 | | idle **0.42 / 1.42**; flood **0.17 / 0.54** ms | **PASS** |

**Still unmeasured, and why:**
- **The idle gates (V2/V4, X2, U2, C5):** per-thread wakeups with thread names in `idlewake`; the idle-wakeups lane owns that.
- **V7 (scrub):** no probe yet; it needs a session with timeline frames, the popover opened and its cursor moved, timed to the step shown.
- **C6's re-render ≤ 16 ms:** the probe sees when the board changed, not how long its render took; it needs a CDP trace around the save.
- **V6 as the gate says:** the 64 MiB transcript and the *large* fixture with 200 dirty files are not in the harness's load.
- **U7's status-line half** (a sample written → the meter ≤ 1 s) and **A8's grid** (3 tiles at ≤ 2 frames a second, UI ≤ +0.5 while open, 0 frames once closed): not built.
- **V1 with a card open and live:** not built (`reviewlag` opens cards, but measures latency, not CPU).
- **V3, U3, U8, X5:** benches of their own, as before.

**The `font`/`projectlayouts` cold-start flake:** not found. Seen once more in ~10 full `pnpm test` runs (a `font.test.ts` failure, its text lost to a filter), and never in 18 runs of the two files with a release build going, nor in 3 runs of 12 copies of each at once (81 file runs). Read against main.ts: the Split button is disabled only while no tab is shown (`store.shown` null); after `sessions` and `attached` the first tab is shown synchronously, and Preact renders synchronously in these tests, so the row can be missing only if no tab was activated (a current project with no tab) or the click met a disabled button. `projectlayouts.test.ts`'s `menuRow` now says the Split button's state, the tabs, the active ones and the rows shown, so the next failure names which.

**The supervisor's gates** (2026-11-27, 04:28-06:57 EST, branch `sup-gates`; `da19666` against `c5e8ec5`, alternated, 4 rounds of each case in three series; a side sampler beside each run: each supervisor thread's CPU time by name every 10 s, and the process's, so threads that came and went show as the difference; 0 ms in front in every run). The PC was not quiet (other lanes built and measured between the series; `spy`'s supervisor ranged 2.1-4.2 on one bin), so the CPU rows lean on the sampler.

| Gate | Cause, and its evidence | Fix, and its test | Before (`da19666`) | After (`c5e8ec5`) |
|---|---|---|---|---|
| U1 | the usage thread (0.26 % of a core in `usage`, 0.01-0.02 in `spy`): each model run, once a second while usage flowed, made every event of the day again (two strings cloned, the attribution looked up) and priced each up to four times; and each of the Spy's small batches (about 12 a second) woke the thread, though its change waits for the message's slot | the reader keeps its events in time order as they come and hands over the new ones; the service keeps the model's events between runs and makes only those (all again only on a link change), each priced once; a Spy batch joins a run already held for its slot without a wake. Tests: 12 events over 4 runs make 12, not all of them at each run; 20 batches in a second make at most 10 passes, not one each | supervisor `usage` − `spy` **+0.69** (medians); the usage thread 0.26 %, its watch 0.05 % | **+0.07**; the usage thread 0.19 %, its watch 0.02 %. What is left is reading the plugin's noise (a new file a second per stand-in, one open each): 0.17-0.19 % in `usagelag` too, which has no usage records at all |
| U7, other terminal | one read of all the other transcripts every 2 s: a quiet file's first line waited for the busy ones' next read (the plugin's noise keeps one armed all the time), then the model's run | the plan's rule, one read per file per 2 s: a file not read for 2 s is read 100 ms after its change (its change wakes the thread unless the armed read is within 500 ms), reads at least 500 ms apart, each taking every file due within 500 ms. Test: a quiet file's change while a busy one keeps the read armed is held at most 0.6 s (1.7-2 s on the old schedule), the busy one still read at most 3 times in 3 s of 10 writes a second | p95 **1865** ms (median 1773, 20 probes) | p95 **508** ms (median 263, 20 probes) |
| U7, linked | — | — | p95 206 ms | p95 348 ms: one probe of 20 at 2008 ms (see below), the other 19 at most 249 |
| V1, supervisor half | a turn end's git round read a numstat (two spawns) and a count (one) for each tab, though the tabs of one worktree that started at one commit get the same answer: in `review`'s load about 24 spawns a minute | a round reads once per worktree and start commit (and `HEAD` once per worktree). Test: a round of two tabs started together reads each once (3 of each per tab before) | supervisor `review` − `edits` **+0.23** (medians); the threads that came and went (git spawns' threads) +0.25 % over `edits` | **−0.53** (medians; noise, both cases were lower); those threads **+0.02** % over `edits` |
| V6 (light probe) | the four git reads of a review ran one after another, each a process start (3-5 ms of the supervisor's kernel time, 250 ms about once in 50 on this PC) and git's work; and every record of the window was parsed whole (each 300 KB API-request blob too) to find the prompts | the four run at once, each below normal priority; a record is parsed only until the window's first time is known, then only if it names `"user"`. Tests: at most 4 reads at once (1 in turn); a window of 53 records parses 3, with the same prompts, edits and first time | cold 138, 144, 412, 701 ms; a card seen before median 216, p95 481 ms | cold **51, 64, 65, 119** ms; seen before median **70**, p95 398 ms (max 563) |
| X3, cleared | a collision clears only when a status shows its files clean, and with 8 agents editing in 2 worktrees the hub is always in an edit storm: the shown worktree's statuses 2 s apart (4 s once they come back the same), another's 2-8 s. The 2.5 s budget (R3's 2 s + render) assumed no storm | the evidence rule is kept; what changes is when that status runs. A disk change of a file in a collision shown is looked at 700 ms later: if no edit call explains it (one waiting for its result, or called or answered within 1 s), the file went back (a delete, a revert, a checkout) and the radar asks the hub for a prompt status of that worktree (`RepoHub::prompt`: the next status spaced as outside a storm, once). An agent's own edits ask nothing, so X1's statuses do not grow. Tests: the radar asks once for an unexplained change and never for an edit's own write or an uncollided file's; the hub's prompted status in a storm has `min_gap`, the one after it the storm's again | p95 **3564** ms (median 1329, 20 probes) | p95 **1591** ms (median 1008, 20 probes); the banner p95 629 and 635 ms |

- **U7 linked:** the linked path is the Spy's tail and the model's run; the only change on it is that a batch arriving while a run is already held for its slot (within 1 s) joins that run. In `usagelag` nothing else changes usage, so no run is held when a linked probe's batch comes; the 2008 ms probe is the Spy's or the page's, not the service's schedule (its `held_ms` test is unchanged).
- **V6 is not yet the gate's case:** the light probe's transcripts are a few MiB, not 64 MiB, and their worktrees not the *large* fixture's 200 dirty files; and "seen before" is not the cached path in this load (a stand-in's transcript grows every second, and its length is in the cache key). The fixture case is still to build; the parse filter is what a 64 MiB window needs (most of its bytes are blobs and tool output).
- **Seen once:** 4 collision banners in one `review` run of the fixed bin (1 of 8 `review` runs, none in the other 31 CPU runs), with every stand-in on files of its own: the false L2 of the next item (the new prompt only starts a status sooner, which can only clear touches).
- **Not fixed:** `supervisor_process.rs`'s `a_failed_rewrite_is_retried_without_a_change_to_wait_for` failed once in a full `cargo test` at idle priority (the endpoint keeper's retry not within 6 s) and passed alone; not this lane's code.

- **The false L2 banners** (the `ui-cost-3` lane's finding: up to 8 "changed while two sessions worked" banners under `edits` and `review`, each stand-in on files of its own): a stand-in's write is judged `SETTLE` (2.5 s) after it, and when the Spy read its edit call later than that, the call was not there and another working session became the suspect. Now an edit call read for a file whose disk note is within the window (2 s) of the call's own time takes the note back, and the banner goes at the next run (`5a1d4af`; the test makes the note, a far call leaves it, the late call clears it). It can still show for the Spy's lag; making it never show needs the judgement to wait for the Spy to have read past the change, which the radar cannot see today. Not measured again.
  **Fixed properly** (branch `radar-l2`, `1ec7ba6`; the radar plan, Task 3's "As built, the judgement waits for the Spy"): the Spy says how far it has read each session, and a change is judged only once every session it waits on is read past it (no sooner than 2.1 s, no later than 5 s), so a session's own write is never judged before its edit call is in. Under a CPU load the base flashed 20 strips (4 refits) in one `edits` sample; the fix showed none in 4 runs. One static set of 8 L2 banners in a fix `review` run with the user active is not the Spy's lag; `KAAVA_RADAR_TRACE` is there to say what it is when it shows again.

Results: `%TEMP%\kaava-supgates\perf-cmp1`, `perf-cmp2`, `perf-cmp3`; the sampler's `supthreads-cmp*.jsonl`.

**The UI's regressions, a third pass** (2026-11-27, 02:30-06:40 EST, branch `ui-cost-3`; the head `03fd974` and its fixes, each bin built in its own target; the harness's GPU caches kept warm, show-speed's 7fa72ab cherry-picked, so every bin's runs start alike; the PC shared with other lanes, so 2-round series and the mechanism measured as well as the CPU)
- **How:** a probe on the page over CDP while the harness sampled (a MutationObserver counting mutations by region, JSON.stringify and parse wrapped, the banners' and rail lines' words every 250 ms, the supervisor's frames by type), with CPU profiles and traces.
- **X1 (`collide`):** the banners were never static. `bannerFor` chose each session's pair by the latest edit, and in a shared pool every edit makes another pair the latest, so each banner and rail line hopped between pairs and files with every write: 128 banner and 87 rail-line changes in 19 s. The 7 hidden panes' banners were redrawn with every write too, and `applyCollision` compared every message as JSON (74 stringify calls, 328 KB a second; `spy` has 16). **Fixed** (04f45d6): the pair and the file named first are kept while they still collide at the strongest level; a hidden pane's banner is drawn when its pane is shown; collisions are compared field by field. The probe after: no hidden banner drawn, the rail line 0.4 changes a second (was 5.7), 30 stringify calls and 12 KB a second. A profiled run each: the renderer 6.44 → 4.64 % of a core, the GPU 3.37 → 2.23, the page's main-thread task time 36.5 → 18.4 ms a second.
- **V1 (`review`):** the page's own turn ends are cheap (a trace from the first status publish of a turn-end wave: 2.3 ms a second more of the main thread over 15 s; no JS hot spot in a profiled run). The review load has collision banners of its own that come and go (the L2s below; the probe on the head: strips made and dropped about 0.5 a second, `V1.banners` 0-8 at a run's end), which X1's fix makes cheap. The series below measures V1 at about 0 with the fixes, but its cause on the head is not pinned down past that: a quiet repeat should confirm.
- **A1 (`spy`):** what is left is the Spy's own work: 24 text changes a second in the rail (8 card lines, 16 agent rows) and nothing else. Each update laid out, painted and rastered the whole rail although 3 of its 9 terminal groups are on screen (the scroller shows 665 px of 2088). **Fixed** (1ab25d2): `content-visibility: auto` on each group (its size kept, the card's shadow kept by `overflow-clip-margin`; screenshots match). Traced: the renderer's main thread 20.6 → 18.6 ms a second, the GPU's main 11.0 → 9.1; one paint of 315x298 per group on screen instead of the rail's 353x906.
- **Harness:** `banners` counts the strips up (a hidden pane's banner is drawn once shown), `bannersDrawn` the ones drawn (31414f7).

| Gate | Series (2 rounds each, 0 ms in front, no input) | Head `03fd974` | Fixed (`1ab25d2`) | Budget |
|---|---|---|---|---|
| X1 UI | `collide` − `edits`, one bin (06:01-06:21, both bins in one series) | **+0.76** (uiCdp +0.74; paired +1.24, +0.29) | **−0.21** (uiCdp −0.32; paired −0.29, −0.13) | +0.1: **PASS** |
| V1 UI | `review` − `edits`, one bin (the same series) | **+1.96** (uiCdp +1.54; paired +3.01, +0.90) | **−0.06** (uiCdp +0.28; paired +0.54, −0.66) | +0.0: **PASS** within the noise |
| A1 UI | `spy` − 0b4b474-hw (06:29-06:38, the three bins in one series) | **+0.99** (uiCdp +0.82) | **+1.01** (uiCdp +0.72); in the series before (06:22-06:28) +0.10 (uiCdp +0.35); the 4 rounds pooled **+0.83** (uiCdp +0.70) | +0.7: **at the budget, not under it** |

- **A1, what is left:** the Spy's own cost, on one bin with and without it (`spy-off.txt`, 2 rounds at 04:05-04:23): +1.0 (uiCdp +1.3). It is the once-a-second rail update: about 2 ms of the renderer's main thread, 1.5 ms of the GPU's and 0.5 ms of the compositor's per update in the traces, with the 8 `spy` messages a second. Content-visibility took the paint of the groups off screen, but the CPU figures can't tell its gain from the noise (about ±0.5 a run here). The lever left is the pace: counts and calls every 2 s instead of every second (spyFeed's `SPY_MINOR_MS`; a state change stays within 250 ms) would halve the updates. That is the Spy plan's once a second, so it is the user's call, not done here.

- **Found, not fixed (the radar's supervisor side):** `edits` and `review`, each stand-in on files of its own, show L2 banners ("file_25.ts changed while S01 and S03 were working, and S01's edits don't explain it", up to 8): a stand-in's own write judged unexplained (`radar/disk.rs`: an edit call explains a change within `WINDOW`, 2 s, judged `SETTLE`, 2.5 s, after it). Likely the transcript's Edit record read later than that under this load. They make X1's and V1's comparison noisy (the baseline has banners of its own, 0 or 8 by run) and refit the shown terminal each time one comes or goes.

---

## Size

| Tasks | What | Estimate (focused days) |
|---|---|---|
| 0 | harness cases and baseline | ≈ 0.5 |
| 1 | session keys | ≈ 0.5 |
| 2, 3 | `state.db`; day keys and sealing | ≈ 3–3.5 |
| 4, 5, 6 | sessions and layout in the store; window placement; the relaunch | ≈ 4–5 |
| 7, 8 | saving and restoring screens | ≈ 4–4.5 |
| 9 | Clear, expiry, don't save | ≈ 1–1.5 |
| 10 | the Claude link and its matrix | ≈ 2.5–3 |
| 11 | Resume | ≈ 1.5–2 |
| 12 | git and the brief | ≈ 2 |
| 13 | gates, kill tests, docs, hands-on | ≈ 1.5 |
| | **Total** | **≈ 21–24** |

- **Two parallel threads.** Tasks 10–12 (the Claude work) depend only on Tasks 1, 2, 3 and 4. They can run alongside Tasks 5–9 once Task 4 is in.
- **Order of value:** recovery is the user's priority. After Task 8, a reboot already brings back every tab and screen. After Task 11, a Claude conversation resumes with one click.

---

## Risks

1. **A wrong link is worse than none.** Resume would open someone else's conversation, or the plugin's. *Mitigation:*
   - the PID and creation-time match;
   - a transcript accepted only if it carries the id;
   - "not linked" as the only failure;
   - E11 fails outright on any wrong link.
2. **Claude Code changes its pid file or its transcript format.** The format is internal (C§9). *Mitigation:*
   - the fallback to `claude agents --json`, the documented interface;
   - the fixtures pinned to 2.1.330;
   - the version logged;
   - after an update, re-record one prompt, `/clear` and one resume, and diff the record types (C§9);
   - the brief ignores what it doesn't know.
3. **Two writers to one transcript** if another terminal resumes the same conversation between Kaava's check and its spawn. *Mitigation:* the checks run again at the spawn. The window that is left is under a second, and Claude Code documents the result ("messages from one of them can be missing").
4. **Secrets end up on disk in plain text anyway:**
   - Claude Code's own transcripts are plain JSONL;
   - WebView2's profile;
   - the page file and hibernation file;
   - crash dumps.

   *Mitigation:* Kaava's store is sealed; logs carry ids and sizes only (E8 greps `supervisor.log`); the recent folders leave `localStorage`; and the UI promises no more than "Kaava's saved screens are encrypted. Claude Code keeps its own transcripts." The page file and crash dumps are out of scope, and the docs say so.
5. **DPAPI can't open old keys** after an administrator resets the password, or on another PC. *Mitigation:* P6. Never block or prompt. Show a notice line. Delete at the normal expiry.
6. **Saving costs more than measured** on a flood tab: settling its held lines takes 5.4–5.8 ms under the lock. *Mitigation:* a heavy session is saved half as often; E3's lock budget; the snapshot is the only work under the lock.
7. **A reboot loses more than 30 s,** because the UI's flush may not reach the supervisor before Windows ends it. *Mitigation:* the 2 s idle save covers every session that had gone quiet. The hands-on reboot (item 1) and the crash test (item 9) measure what is lost. The supervisor's hidden window is the deferred fix.
8. **A continued shell inherits the dead program's state:** mouse mode, a kitty flag, a title. *Mitigation:* the continue reset, and E7's test that the modes equal a fresh engine's.
9. **Startup with many shells to continue** starts 20 shells at once. *Mitigation:* the shown tab first, the rest 100 ms apart; E4.
10. **Tests or agents touch the user's state.** *Mitigation:*
    - the guards for `state.db` and `~/.claude` under `KAAVA_TEST`, each with a test;
    - `KAAVA_STATE_DIR` in every test helper;
    - the repo's agent notes.
11. **The bundled C builds slow every clean build** (SQLite measured at +11.6 s; zstd to be measured). *Mitigation:* incremental builds pay nothing; zstd has a budget and a stop.
12. **A restored window lands off screen,** or at the wrong size after a scale change. *Mitigation:* `fit`'s table, E15, and hands-on item 10.
13. **Protocol drift with kaava-native.** *Mitigation:* two features, each opt-in per connection; restored sessions shown only to state clients; a v1 `SessionInfo` test for each new field.
14. **The one-time `localStorage` move loses the user's recent folders.** *Mitigation:* the keys are removed only after the supervisor confirms the write, and a second run does nothing.
15. **Git from the brief collides with an agent's git.** *Mitigation:* the wrapper's `--no-optional-locks` (measured in repo safety: 0 % failures with it), a read-only allow-list, and one call per spawn and per brief.

---

## Deferred

| What | Why not now | Where it goes |
|---|---|---|
| Relaunch after a Windows Update restart (`RegisterApplicationRestart` on `WM_QUERYENDSESSION`, as WT does) | the user deferred it | after the Phase 1 hands-on round |
| A hidden window in the supervisor, to hear `WM_ENDSESSION` while the UI is closed | it loads user32 into the supervisor; measure what a reboot loses first (P§decision 6) | after the hands-on round, if item 1 or 9 shows a loss |
| Isolating a running session (`--resume <id> --fork-session` from a new worktree, with the uncommitted-edit patch) | needs the worktree flow | the repo-safety work (design row 17) |
| **Resuming an isolated session** (follow-up, the user's call: not built now). "New isolated session" (`claude --worktree <name>`, `agents/claude/worktree.rs`) is built; a Resume of such a tab runs `claude --resume <id>` in the folder Claude recorded, which is the worktree's (`<repo>\.claude\worktrees\<name>`). The fresh tab then lands in a project of its own (its folder is the worktree's, not the repository's) and carries no worktree marker. To do: give the resumed tab the worktree (`SessionInfo.worktree`, from the tab it came from or the folder's `.claude\worktrees\<name>`) and group it under the repository's project | built after the isolation step was decided | the repo-safety work, with "Isolate this session" |
| Alerts that survive a reload (unseen Done and Failed) | D17: after a reboot nothing is still waiting; the table and its rules go with the next step | the step after this one |
| Per-project layout presets, three- and four-pane splits | needs the project model | Phase 1: "R: project model", binders. *Built since:* three- and four-pane splits, and each project's own split and preset (`docs/plans/2026-11-24-kaava-look.md`) |
| Incremental snapshots | about 0.1 % of a core and some writes; hard with cold-line eviction and width-dependent rendering (P§3.5) | only if E1 or E16 shows the need |
| Flattening the Claude frame into the main buffer | D14: Resume uses a fresh tab | not planned |
| Linking a `claude` typed inside a shell tab (descendant processes) | D15: not Kaava's child; needs a process-tree walk and its own matrix cases | with the Spy |
| The Spy: live transcript tailing, subagents, progress, teammates | its own step (ROADMAP "Agent spy") | after this plan |
| An incognito tab (nothing kept, even in memory, after it ends) | P§4.6 | later, if asked |
| Retention other than 7 days in the UI | the user's figure is 7; `retention_days` is a setting already | when the user asks |
| Trimming SQLite's build (`LIBSQLITE3_FLAGS`) | 1.6 MB is about 15 % of the supervisor's size class; not worth a custom build (P§2.6) | not planned |
| Another client's restored sessions in the desktop's restore (`planRestore` drops the restored sessions no desktop tab names: another client's, once kaava-native keeps state too) | only the desktop keeps state today; the review's item 9 | with kaava-native's state client |
| Day keys across a daylight-saving change | a key's day is the local wall-clock date: a 23- or 25-hour day is one key either way, and retention counts in milliseconds from the last save, not in days of keys, so nothing expires early or late by it. Noted, not handled | not planned |

---

## Questions for the user

Each is decided provisionally above, following the research. Confirm or change it in the morning.

1. **The privacy policy P1–P7** (D1). Titles, alert text, briefs and command lines are encrypted. Paths, ids, sizes, times and layout stay plain. *Recommended: yes.* Encrypting paths too costs nothing in CPU, but loses lookups by folder.
2. **Retention: 7 days** after a session ends, with keys destroyed after 8. *Recommended: 7.* The other sensible points are 1 and 30 days.
3. **What a relaunch restores** (D2): Nothing, Tabs, or Tabs and screens. *Recommended default: Tabs and screens.*
4. **Shell tabs start a new shell at once under their old screen** (D3), as WT does. *Recommended: yes.* The alternative waits for a click, which is cheaper at startup with many tabs.
5. **Claude tabs come back ended with Resume, never started by themselves** (D4). *Recommended: yes.*
6. **"Don't save this tab's screen" per tab, with a per-project default** (D5). *Recommended: yes, on (saved) by default.*
7. **The link through Claude's pid file, with `claude agents --json` as the fallback,** and "not linked" leading to Choose conversation… (D6). *Recommended: yes.*
8. **Resume's folder: the latest one Claude recorded** (D7), confirmed only when it differs from the tab's own. *Recommended: yes.*
9. **Never a second writer:** switch to the tab, or Fork instead (D8). *Recommended: yes.*
10. **The before view, read-only and dismissable** (D9), with the resumed conversation in a fresh tab beside it (D13). *Recommended: yes.*
11. **Never `--continue`** (D10), and **only ids, offsets and the short sealed brief stored** (D11). *Recommended: yes.* On this PC, `claude -p --continue` continues the episodic-memory plugin's sessions (C§6), which may matter for your own scripts.
12. **Coordinator's choices,** for a yes or no:
    - Clear and expiry built before the Claude work (D12);
    - no flattening of the Claude frame (D14);
    - a `claude` typed in a shell tab not linked for now (D15);
    - the theme kept in `localStorage` as a paint cache (D16);
    - no alerts persisted yet (D17);
    - no marker line over a fullscreen frame (D18).
