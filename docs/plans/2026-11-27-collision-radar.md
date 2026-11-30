# Collision radar with one-click isolation: implementation plan

> **For Claude:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task by task.

**Goal:** warn when two agents touch the same file, say which agents and on what evidence, and offer a way out in one click:
- **move this one to its own worktree** (isolation through Claude Code's own `--worktree`, or a fresh isolated session handed a brief);
- **interrupt it**, or **hold** Kaava's messages to it.

This is the blueprint's collision radar, designed in DESIGN §7c (decided row 15) and deferred by the Spy plan until the Spy's file-touch data existed. It is one of the user's agreed standout features (2026-11-25).

The documents this builds on:
- `docs/plans/2026-11-26-agent-spy-status-bar.md` ("the Spy plan"):
  - the tailer (Task 2), the Spy model and watch (Tasks 3–4), which already parse every `tool_use`;
  - the filtered file watcher (Task 9), which names each changed file;
  - the repo watcher (Task 10): dirty state, `HEAD`, the cached status.

  Its "Deferred" table lists the collision banner as next: "needs the Spy's files-touched per session … and Isolate needs the worktree flow".
- `docs/plans/2026-11-26-master-controller.md` ("the controller plan"):
  - MC2's safe-typing checks and the send primitive (M1.1), used here for Esc and for a visible prompt;
  - MC3's hold;
  - M3.2's decision, accepted by the user: **Interrupt, not Pause** ("Claude has no pause; Esc is an interrupt").
- `docs/plans/2026-11-25-phase1-persistence-recovery.md` ("Phase 1"): the link (Task 10), Resume and its checks (Task 11: never a second writer, Fork instead), the brief (Task 12).
- `agents/claude/worktree.rs` (built 2026-11-25): "New isolated session" runs exactly `claude --worktree kaava-s<NN>-<slug>`, the only place `--worktree` is built; the preflight refuses a network, OneDrive or Dropbox folder and over-long roots (N13); Kaava runs no git there.
- `docs/research/2026-11-25-claude-sessions.md` (**C**):
  - §6: resume by id works from another folder; `--fork-session` writes a new file and leaves the original untouched;
  - "Decisions", item 7: use the fork for "Isolate this session". `/cd` and `EnterWorktree` were **not tested**.
- `docs/research/2026-11-24-repo-safety.md` (**RS**):
  - rec. 1 (Claude owns its worktrees), rec. 2 (isolating a running session; carry edits as a patch; never `git stash`);
  - §5 (two agents in one working tree overwrite each other);
  - the never list N1–N16.
- `docs/design/DESIGN.md` §7c (the banner, Isolate, "Pause one", Not now), §7 (Needs you), §7b (chips), §14 rows 15 and 17 (row 17: isolating a running session starts a fresh session in a new worktree handed a recovery brief; "revisit after the Claude Code sessions research").
- `docs/plans/2026-11-27-review-cards-timeline.md` ("the review plan"): its "Files another agent also touched" risk reads this plan's index.

**The hard rules** (the user's):
- Kaava never writes under Claude's folder or its config (N7). The radar reads only what the Spy already reads.
- Kaava starts `claude` only on a click, with the documented flags for that action only (`--worktree <name>`, `--resume <id>`, `--fork-session`), each built in its one module.
- **This plan runs no mutating git command.** Worktrees are made by Claude Code (`--worktree`, or its own `EnterWorktree` tool). Uncommitted edits are carried by the agent, through a visible prompt, not by Kaava. A Kaava-made patch flow (`git diff --binary`, `git apply`) needs the wrapper's mutating API (S3b, N3, N11, S11), and is deferred.
- Kaava types into a session only under MC2, and only text the user can see first.
- **Honest only:** the banner says what was seen and what Kaava can't tell ("Kaava can't tell whether the edits conflict").

---

## 1. Decisions (provisional; each is a question at the end)

- **CR1. Evidence levels.** Each collision is one of these, by its strongest evidence:

  | Level | Evidence | Shown as |
  |---|---|---|
  | **L1 · Both edited** | two sessions in **the same worktree** each named the file in an `Edit`, `Write`, `MultiEdit` or `NotebookEdit` call (or a `file-history-delta.trackingPath`), lead or subagent, since the file was last clean | the banner, a **Needs you** item (DESIGN §7c) |
  | **L2 · Changed under it** | a session edited the file, and then the file changed on disk at a moment no edit call of that session explains, while another session was working in that worktree | the banner, quieter wording ("changed by something else: maybe S03's command, a formatter, or you"); not a Needs-you item unless it repeats |
  | **L3 · Merge overlap** | the same repository-relative path changed in **two different worktrees** of one repository (own copies, or an own copy and the shared copy) | no banner: a risk on both review cards ("merging both may conflict") and a line in the Changes detail |

  Reads never collide: a `Read` or `Grep` of a file another agent edits raises nothing.
- **CR2. "Since the file was last clean."** A pair expires when git shows the file clean again (committed or reverted, from the repo watcher's status), or when either session has ended for 10 minutes (an ended session can't write; what it left uncommitted becomes a note on the other's review card). An edit, a commit, then the other agent's edit is sequential work, not a collision. An edit, then the other agent's edit, with the file still dirty, is one, however long apart. (DESIGN §7c's sketch said "in the last 2 minutes"; dirty-since is closer to the real risk, an overwrite or a mixed commit. The banner still says how long ago each edit was.)
- **CR3. A lead's own subagents count, at a lower level.** Two subagents of one lead editing one file at once is a real risk (parallel subagents are the common case), but the lead owns them. Shown as an L1 note on that lead's card ("within S01: Explore #2 and general-purpose #3 both edited `x.rs`"), not a banner and not Needs you. The offer is a visible prompt to the lead ("Ask S01 to give its subagents their own worktrees": the subagent front matter's `isolation: worktree`, from Claude Code's sub-agents doc as the controller plan §1.1 cites it), never a config edit.
- **CR4. Path identity.** A file is keyed by (worktree root, its path relative to the root), compared as Windows does: case-insensitive (ordinal upper-case folding, as NTFS's default), `/` and `\` alike, `\\?\` and `.`/`..` removed, a relative path resolved against the record's own `cwd`. No file is opened to find its identity. A path outside every known worktree is still tracked by its full path, so two agents editing the same file outside a repo are caught too. Per-directory case sensitivity and junctions inside a worktree are named in the risks.
- **CR5. The banner is DESIGN §7c's,** with one change: **"Pause one ▾" becomes "Interrupt one ▾"** (the controller plan's M3.2, decided). Actions:
  - **Isolate this session:** CR7.
  - **Interrupt one ▾:** Esc into the chosen session, only while it is Working. It is confirmed once per session, and the confirmation can be turned off.
  - **Hold:** Kaava stops typing to it. The composer's sends are held, and the controller's playbook steps (M2) don't advance. The agent's current turn is not affected, and the banner says so.
  - **Not now:** dismisses this collision. A new edit of the same file by either session warns again.
- **CR6. No automatic action, ever.** The radar never interrupts, holds, isolates or messages by itself (question 3).
- **CR7. "Isolate this session" is a ladder.** Kaava uses the best mechanism a recording has proven, and falls back to the next. Every rung keeps the conversation's history, and none runs a mutating git command from Kaava.
  1. **Claude moves itself** (preferred, if H-X1 shows it works). Kaava types, through the composer and visibly, a prompt asking the session to enter a new worktree with Claude Code's own `EnterWorktree` tool, named `kaava-s<NN>-<slug>`, and to carry its own uncommitted edits to the listed files. The session stays alive, its Claude-owned guard applies, and "the transcript follows" (RS rec. 2, quoting the worktrees doc). Kaava confirms the move from the transcript's `worktree-state` record and the pid file's `cwd`.
  2. **End, then resume in its own worktree with Claude's guard,** if H-X1 shows `claude --worktree <name> --resume <id>` is accepted and works:
     - the session must be Idle;
     - the user confirms;
     - Kaava ends the old process as the user's own close would;
     - Phase 1's Resume checks run (never a second writer);
     - then `claude --worktree <name> --resume <id>` starts in a fresh tab, built in `worktree.rs` and `resume.rs` together;
     - a visible first prompt tells it where it now is and which uncommitted files to carry.
  3. **A fresh isolated session handed the brief** (DESIGN row 17's decided shape, always available, no recording needed):
     - `claude --worktree <name>` (built today);
     - once it is linked and Idle, a visible, editable first prompt made from the recovery brief: the last prompt, the files touched, the uncommitted files, and where the shared copy is;
     - the old session is offered **Interrupt** and stays as it is, or is closed by the user.

  **The fork rung is not used for a live session.** `--resume <id> --fork-session` from a new folder carries the history, but the original keeps running in the shared copy: two agents with one history, still colliding. It stays available after the original has ended (Phase 1's Fork instead).
- **CR8. After a move, the radar keeps watching.** An isolated session's edit call naming a path outside its own worktree raises **"S03 edited the shared copy after it was isolated"** (an L1-strength alert). Conversation history holds the shared copy's absolute paths, so a moved agent may still use them. Claude's own guard (rungs 1 and 2) blocks this; rung 3 relies on the prompt and on this check.
- **CR9. Kept in memory only.** The touch index and the collisions are rebuilt after a supervisor restart from the Spy's catch-up (the last 8 MiB of each linked transcript, and the meta files), plus the repo watcher's first status. Nothing is stored, so there is nothing to expire or clear. Dismissals are in memory too.

## 2. Design

### 2.1 The touch index

Per worktree, a map from a file key (CR4) to its touches: `(session, child?, last_edit_at, edits: u16, via: edit_tool | disk_change)`. It is fed by:
- **The Spy's events** (no new reads). Every `ToolUse` of an edit tool, lead or child, adds a touch. The tailer already parses these lines, because its prefilter holds `"tool_use"`. `file-history-delta` lines add `trackingPath`, relative to the record's `cwd`; `"trackingPath"` joins the prefilter.
- **The filtered watcher's events** (Spy plan, Task 9): a changed path that is in the index for that worktree is checked:
  - Was there an edit call for it by any session within ±2 s? If so, the change is that call's, and nothing more happens.
  - If not, it is a disk change. When the file's toucher isn't the only working session there, the disk change makes an L2 candidate.

  Paths not in the index cost one hash lookup.
- **The repo watcher's status:** a file reported clean drops its touches (CR2). A `HEAD` change re-checks the touched files from the new status.

**Bounds:**
- at most 2 000 files per session (older clean ones dropped first) and 64 sessions per worktree;
- the index for 20 sessions × 2 000 files is ≤ 4 MiB;
- the check per Spy event is O(1).

### 2.2 The collision model (pure)

Inputs: the index, the sessions' states (Working, Idle, Needs you, ended), their worktrees and branches, dismissals. Outputs: collisions `{ id, level, worktree, files: [key], sessions: [{ session, child?, last_edit_at }], since, dirty }`.
- Files colliding between the same pair are grouped into one collision with a file list, so ten files are one banner, not ten.
- L3 compares the touched sets of different worktrees of one repository (their common git dir, from the repo watcher's `rev-parse`), by relative path.

### 2.3 The banner, and where it shows

```
┌ terminal ③ S03 · Tests ───────────────────────────────────────────────────────┐
│ ◎ Possible collision. ② S02 · Lint is also editing src/reader/progress.ts      │
│   (and 2 more files) in the shared copy.                                       │
│   Edited by both since it was last committed: S02 at 14:02, S03 at 14:05.      │
│   Kaava can't tell whether the edits conflict.                                 │
│   [Isolate this session]  [Interrupt one ▾]  [Hold ▾]  Not now                  │
└────────────────────────────────────────────────────────────────────────────────┘
```

- Inline at the top of the terminal panel (and in each affected pane when split), DESIGN §7c's attention tint and coral edge, **no motion**. It sits above the terminal in its own track, and the terminal refits once when it appears and once when it goes. That is a resize, but rare. The alternative is an overlay, which would cover the terminal's top rows (question 7).
- Both tabs say "Collision"; both rail cards get a line ("Collision with ② · 3 files"); the pill counts it; the attention queue lists it first with **Show both** (which splits the two side by side, the second Watch only).
- The file list (first 3, then "+N"), each file with who edited it when; the tooltip gives the evidence and the limits.
- L2's wording: "`progress.ts` changed while S02 and S03 were working, and S02's edits don't explain it. Something else changed it: maybe S03's command, a formatter, or you."
- An ended or Needs-you session in the pair: Interrupt is offered only for a Working one; for Needs you, the banner says "S03 is waiting for you: answer it first".

### 2.4 The Isolate flow

```
Isolate S03?                                             (a popover, not a modal)
  S03 moves into its own copy: .claude/worktrees/kaava-s03-tests
  on branch worktree-kaava-s03-tests, from HEAD a1b2c3d.
  How: S03 will be asked to move itself (EnterWorktree).        ← the rung in use
  Its uncommitted edits in the shared copy:
    src/reader/progress.ts   (also edited by S02: stays in the shared copy too)
    src/reader/tests.ts      (only S03)
  S03 will be asked to bring these over. Kaava changes no files itself.
  The prompt it will get (editable):
  ┌──────────────────────────────────────────────────────────────────────────┐
  │ Please move into a new worktree named kaava-s03-tests with EnterWorktree,│
  │ then copy your uncommitted changes to src/reader/progress.ts and         │
  │ src/reader/tests.ts from <shared copy> into it, and from now on edit     │
  │ only files inside the worktree.                                          │
  └──────────────────────────────────────────────────────────────────────────┘
                                         [Cancel]   [Isolate S03]
```

1. **Checks** (refusals named, none typed):
   - the session is a linked Claude tab in a git repository;
   - `worktree.rs`'s preflight passes (N13; no OneDrive, Dropbox or network folder);
   - the session is not already isolated;
   - for rungs 1 and 3, MC2 passes (a Working session's prompt is Held until its turn ends, MC3; Needs you is refused);
   - for rung 2, the session is Idle and Phase 1's Resume checks pass.
2. **The preview** (above): the rung, the name and branch, the uncommitted files from the index and the status, grouped "only this session" and "also another's", and the exact prompt, editable.
3. **On confirm:**
   - **rung 1:** the prompt is typed (MC1, with a receipt);
   - **rung 2:** the old process ends, Resume runs, the prompt is held until the new tab is Idle;
   - **rung 3:** a new tab starts, the brief prompt is held until it is Idle, and the old session is offered Interrupt.
4. **Confirmed by evidence, never by assumption:**
   - rung 1: the session's `worktree-state` record and its pid file's `cwd` show the new worktree;
   - rungs 2 and 3: the new tab's link and `cwd`.

   Within 2 minutes the chip turns "own copy · `worktree-kaava-s03-tests`" and the banner clears in both panes, and a toast names the branch. Without that evidence, the popover says "S03 hasn't moved yet: it may still be working on the request".
5. **CR8's watch** starts.

### 2.5 Interrupt and Hold

- **Interrupt** sends `ESC` (one byte, `0x1b`) into the PTY through the controller plan's primitive. It is refused unless the session is a linked Claude tab, alive and settled **Working** (never Needs you: Esc there answers the dialog; never Idle: Esc at an idle prompt clears the user's draft). Claude stops the turn; the screen says "Interrupted". It is built once here, as the primitive for the controller's M3.2.
- **Hold** is Kaava-side only: a flag on the session that MC3 already honours (held messages stay held) and that the playbook runner will (M2). The tab shows a "Held" chip with **Release**. It doesn't stop the agent: the banner and the chip both say "Kaava won't send it more messages; its current turn continues".
- **Not built: suspending the process** (`NtSuspendProcess` or a job object). It would freeze the agent mid-stream, so its API request could time out and its child processes (a test run, a dev server) would hang or keep running unsuspended. A true pause would need Claude's support (question 8).

---

## 3. Gates (X1–X10)

Measured in Task 0 (the baseline: the Spy plan's head with the repo watcher) and again in Task 9; medians of 4 rounds, bins alternated.

| # | Gate | Budget | How |
|---|---|---|---|
| X1 | **CPU, whole app,** the Spy plan's `spy` case plus edits: 8 Claude stand-ins in 2 shared worktrees, each editing a file every 2 s from a pool of 50 (so collisions happen), with R2's build storm in one | supervisor ≤ baseline **+ 0.1** points; UI ≤ **+ 0.1** with banners shown and static | `ui-perf.ps1 -Case collide -Rounds 4` (new case) |
| X2 | **Idle costs nothing** | 8 stand-ins at their prompt, 60 s, with an active collision banner: **0** radar wakeups, 0 timers, 0 git spawns; UI 0 frames (K2) | the radar's counters; `idlewake`; harness case: `idlebanner` (collide's stand-ins at their prompt after their edits, banners up: the UI's 10 s, then the switches and git spawns) |
| X3 | **Latency** | the second session's `Edit` line written → the banner drawn: p95 ≤ **1 s** (the Spy's A3 500 ms + the model + one render); a file reported clean → the banner gone p95 ≤ **2.5 s** (R3's 2 s + render) | e2e with the fake Claude and a UI mark |
| X4 | **The detection matrix** (Task 4) | **0 false L1** across the matrix; every L1 case found; L2 only where specified | unit tests; the e2e cases |
| X5 | **Memory** | 20 sessions × 2 000 touched files: the index ≤ **4 MiB**; supervisor private bytes ≤ 130 MiB (G5) | `kaava-echo-bench --scenario agents` with the index filled |
| X6 | **Read-only** | the radar opens no file (a handle counter: 0 handles from `radar/`); the Spy's A5 unchanged; S1 unchanged; no write call in `radar/` (S5s extended) | test build counters; `harness.py static` |
| X7 | **Isolate is safe** | each refusal named, 0 bytes typed and 0 processes started for a refused case; rung 2 never starts a second writer (Phase 1's E13 checks run); the argv exactly `[claude, "--worktree", <name>]` (rung 3) or `[claude, "--worktree", <name>, "--resume", <id>]` (rung 2, only if H-X1 enables it); Kaava runs **0** mutating git commands (a spawn log: only the read-only allow-list) | `isolate.rs` tests; e2e with the fake Claude printing argv; the parity source test extended |
| X8 | **Interrupt is safe** | Esc only into a Working linked Claude tab; **0** bytes into Needs you, Idle, a shell, Watch only, or a state flipping to Needs you between the check and the write (C1's race test) | `compose.rs` matrix extended |
| X9 | **Honest words** | every banner names its evidence and its limit; L2 never says "S03 changed it"; no collision shown for an isolated pair (L3 only on review cards) | UI tests over the model's outputs |
| X10 | **UI weight** | main bundle **+ ≤ 0.6 KB** gzip JS, **+ ≤ 0.4 KB** CSS (the tab word, the rail line, the trigger); lazy chunk `collision` (banner, Isolate popover) ≤ **5 KB** gzip, measured alone; K6, K11 held | `vite build` sizes |

**First figures, 2026-11-27** (the Phase 1 plan, "The harness's new gates"; 2 rounds on a PC that was not quiet: first figures, not verdicts): **X1** (`collide` against `edits`, one bin, 4 rounds in one series): supervisor −0.13 (PASS); UI **+3.40**, uiCdp +2.90 (**FAIL**: the banners shown cost the page about 3 points; a 2-round series before it disagreed, so worth a quiet repeat). **X3** (`radarlag`): the banner p95 824 ms (PASS); cleared p95 3 935 ms (**FAIL** against 2.5 s).

**Fixed since** (branch `sup-gates`, `c5e8ec5`; the Phase 1 plan, "The supervisor's gates"): **X3** cleared p95 **1591** ms (20 probes; 3564 before): a collided file that changes with no edit call to explain it asks the repo hub for a prompt status of its worktree, spaced as outside a storm; only a status still clears a collision.

**The UI's third pass, 2026-11-27** (the Phase 1 plan, "The UI's regressions, a third pass"): the banners hopped between pairs and files with every edit in a shared pool (the latest pair chosen each write), the hidden panes' banners were redrawn with every write, and each message was compared as JSON. Now a banner keeps its pair and the file it names first while they still collide at the strongest level (the latest pair is chosen when it first shows, when its pair clears, or when a stronger one comes), a hidden pane's banner is drawn when shown, and a collision is compared field by field. **X1** (2 rounds, head and fix in one series): head +0.76, fixed **−0.21** (uiCdp −0.32): **PASS**. Found, not fixed: `edits`' and `review`'s own L2 banners (a stand-in's own write judged unexplained), which make X1's baseline noisy.

**Measured 2026-11-28 (quiet round)** (main `bf1b317`, bin `perftest-bf1b317`; conditions as in the Spy plan's Task 13, "Measured 2026-11-28 (quiet round)"; 4 rounds, `collide` and `edits` in one series on the head; `radarlag` 4 runs of 5 probes):

| # | Case | Budget | Measured | Verdict |
|---|---|---|---|---|
| X1 supervisor | `collide` against `edits` | ≤ +0.1 | 5.12 (4.60-5.75) against 4.97 (4.86-5.15): **+0.15** | **FAIL** |
| X1 UI | the same, 8 banners up, static (0 strips made or dropped, 0 fits) | ≤ +0.1 | 5.36 (4.73-6.63) against 5.41 (5.33-5.77): **−0.05**; uiCdp 5.63 against 5.25 (+0.38) | **PASS** by perf-sample; over by uiCdp |
| X2 | `idlewake` (no banner up) | 0 radar wakeups | 0 from the radar and the repo hub | **PASS** without a banner; with an active banner: not measured (no idle case with one) |
| X3 | `radarlag`, 20 probes | banner p95 ≤ 1 s; cleared p95 ≤ 2.5 s | banner median 465, p95 **728** ms; cleared median 1058, p95 **1503** ms | **PASS**, both |
| X10 | `pnpm k7` | `Collision` ≤ 5 KB | **5.00 / 5.00** | **PASS**, at the cap |

- **X1, likely cause:** collisions keep flowing while the banners stand still.
  - **The supervisor:** the named round shows the `radar` thread at 0.21 % of a core under `collide`, against 0.05 under `edits`. That is the +0.15.
  - **The page:** the trace shows **16.8 `collision` messages a second, 118 KiB a second**, under `collide` (none under `edits`). The renderer's main thread is 23.7 ms a second, against 21.1, with `FunctionCall` up 0.9 ms a second.
  - So a static set of banners is re-sent (and re-compared) with each edit in the pool.
  - Trace: `perf-trace-cpu\run-collide-perftest-bf1b317-r1.trace.json`.
- **Not measured:** X4-X9 (their tests and benches).

**Fixed since, 2026-11-28 (branch `worktree-agent-ac8921a7b9f1507dc`; X1 fixed, awaiting re-measure):** the radar sent a collision again whenever any field of it changed, and with each edit in the pool its agents' edit times did. A collision is now sent again only when what it says changes (`radar/mod.rs` `says_the_same`): its level, sessions, worktrees, counts, `dirty`, its files and each file's agents, and each agent's last edit to the minute (the banner, the rail and the queue show clock times, `14:05`). The files' order is not compared (a banner keeps the file it named first). The clients keep the copy they have; the radar keeps the latest edit for a dismissal. The model still runs at most twice a second on a change (not skipped for a time-only change: an edit can also clear, evict or end a pair). Test: `a_collision_that_says_the_same_is_not_sent_again` (three more edits in one minute send nothing; the next minute and a new shared file each send it once).

**Measured 2026-11-29 (overnight round)** (main `8c98829`, bin `perftest-8c98829`; conditions as in the Spy plan's Task 13, "Measured 2026-11-29 (overnight round)"; `collide` and `edits` in one series of 4 rounds with `perftest-bf1b317` alternated, then a `-ProfiledPair` series of `collide` (2 rounds); `idlebanner` 2 runs; `radarlag` 1 run of 5 probes):

| # | Case | Budget | Measured (head) | Verdict |
|---|---|---|---|---|
| X1 supervisor | `collide` against `edits` | ≤ +0.1 | 7.12 (5.43-9.57) against 4.73 (3.85-5.74): **+2.39**. Per round: 5.95, 8.28, 5.43, 9.57 against 4.71, 5.74, 3.85, 4.76. `bf1b317` in the same series: 4.91 against 4.51, +0.40 | **FAIL** |
| X1 UI | the same, 8 banners up | ≤ +0.1 | 6.51 (5.69-8.57) against 5.49 (4.94-6.44): **+1.02**; uiCdp 6.00 against 5.69 (**+0.31**). `bf1b317`: −0.71 (uiCdp +0.17) | **FAIL** |
| X2 | `idlebanner`: 8 stand-ins at their prompt after their colliding edits, 8 banners up; the page 10 s unfocused, then 60 s of the supervisor's switches | 0 radar wakeups, 0 git spawns; UI 0 frames | `radar` **0** switches; UI **0** frames, recalcs, layouts, fits, renders; the supervisor 0.65 switches a second (`log-redact` 0.29, `kaava-state` 0.15); **6 git spawns** in each run (`DiffNumstat` 4, `LogCount` 2, in one burst) | radar and UI **PASS**; git spawns **FAIL** |
| X3 | `radarlag`, 5 probes (1 run) | banner p95 ≤ 1 s; cleared p95 ≤ 2.5 s | banner median 417, the most **472** ms; cleared median 961, the most **1 120** ms (`bf1b317`: 461 / 703, 1 024 / 1 605) | **PASS**, both |
| X10 | `pnpm k7` | `Collision` ≤ 5 KB | **4.99 / 5.00** | **PASS**, at the cap |

- **X1, likely cause: bursts in the supervisor in two of the head's runs, not the radar's thread.**
  - **The bursts:** the head's `collide` rounds 2 and 4 (8.28 and 9.57) are 3-5 points over its other four runs (4.50-5.95, the profiled pair's two included). Pooled over all six, the head's `collide` is 5.69 against `edits`' 4.76 (7 runs): +0.93. The old bin's is 4.91 against 4.89: +0.02.
  - **The radar itself:** in the profiled pair, `radar` is 0.12-0.19 % of a core on the head and 0.12-0.14 on `bf1b317` (0.06 under `edits`). The fix (a collision sent again only when what it says changes) is in: the radar's own share is about +0.1 over `edits`, at the budget. `claude-spy` is 0.35-0.63 on the head (0.56-0.92 on the old bin); every other named thread is under 0.05.
  - **Where the bursts are:** the profiled runs caught none. Their per-thread sampler (every 5 s, Windows' Thread counters) sees only threads alive at a sample: work on a thread that starts and ends between samples counts in the process's CPU (what perf-sample reads) but in no thread. In those runs the gap between the two is 0.7-0.9 points, as under `edits`. So a burst would be short-lived supervisor work. New since `bf1b317` and running under this load are the agent-teams reader (M3.1), the Chief of Staff's watch, and the Windows notifications. A profiled run that catches a burst (or an ETW trace of the supervisor) would name it.
- **X1 UI:** pooled, the head is +0.49 (uiCdp +0.52) over `edits`, with 8 banners up and static (0 strips made, 0 fits). The old bin is −1.18 in the same series: its `edits` runs are high in 6 of 7 (5.75-7.79). At this noise, X1 UI's +0.1 can't be shown either way.
- **X1, against the last round:** last round's gap was +0.15 (supervisor) with the banners re-sent with each edit. On the old bin this round it's +0.40; on the head +2.39, and two of the head's four `collide` rounds are far above the rest (8.28, 9.57). So something new since `bf1b317` costs the supervisor under this load, in bursts.
- **X2's spawns, likely cause:** they are one burst about 50 s into the idle minute: four `DiffNumstat` and two `LogCount`, the shape of the timeline's turn-end git points (one `diff-index --numstat` per worktree at a turn end, at most one per worktree per 60 s). The stand-ins' one turn ends just before the idle minute (`--idle-after 10`), and the 60 s spacing pushes the second worktree's points into it. Not the radar. `log-redact` (0.29 a second) is the supervisor's log writer; the harness's `KAAVA_GIT_STATS=1` lines are some of what it writes. Neither is a radar wakeup.
- **Results:** `%TEMP%\kaava-overnight\perf-cpu`, `perf-prof2`, `perf-idlecases`, `perf-regress`.

**Measured 2026-11-29 (re-measure round)** (main `7b04cd3`, bin `perftest-7b04cd3`, against `perftest-8c98829`; the method is in the Spy plan's Task 13, "Measured 2026-11-29 (re-measure round)"; `collide`, `edits` and `review` in one series with `-GitStats` (every scratch supervisor's git spawns by call on its stderr), 3 rounds (the fourth paused for the user)):

| # | Case | Budget | `8c98829` | Head `7b04cd3` | Verdict |
|---|---|---|---|---|---|
| X1 supervisor | `collide` against `edits` | ≤ +0.1 | 5.36 (5.20-6.11) against 6.14 (4.16-6.60): −0.78 | **7.15** (5.74-8.11) against 4.71 (4.32-5.15): **+2.44** | **FAIL** (the old bin −0.78 in the same series) |
| X1 UI | the same, 8 banners up and static (0 strips, 0 fits) | ≤ +0.1 | 5.74 against 5.90: −0.16 (uiCdp 6.23 against 5.77, +0.46) | **6.58** against 6.27: **+0.31** (uiCdp 6.23 against 5.71, **+0.52**) | **FAIL** |
| X1 git spawns | per run (about 85 s of spawns), both cases | | `collide` and `edits` alike: **88** `Status`, 2 `Where`, 2 `CheckIgnore` in every run | the same, **88 / 2 / 2** in every run of both cases | |
| X2 | `idlebanner` (after `bdec888`) | 0 radar wakeups, 0 git spawns; UI 0 frames | | **not run:** paused for the user | |

- **The suspect, tested:** "every git status runs on a short-lived `repo-git` thread, and only `collide` asks for extra statuses (the radar's prompt statuses)". It doesn't hold: in every run of both bins, `collide` and `edits` start exactly the same git calls, 88 statuses each, with the same busiest 5 s (12). The radar's prompt check (`radar/mod.rs` `disk_changed`) asked for none in this load: each collided file's change is explained by the stand-in's own edit call. So the statuses' short-lived threads are the same in both cases and can't be X1's gap.
- **What X1's supervisor figure is, then:** the supervisor's CPU in this load (two worktrees, 9 sessions, the build storm) moves by 1-3 points from run to run in all three cases and both bins. On the head, `collide` was high in all three rounds (5.74, 7.15, 8.11); on `8c98829`, `edits` was high twice (6.60, 6.14) and `collide` wasn't. With the same git calls in both cases, the head's `collide` excess is in work that isn't git: the radar's model and its sends, or the bursts last round's profiled pair couldn't name. At 3 rounds, on this load, X1's +0.1 can't be called either way; the head's three high `collide` runs are the one consistent sign.
- **Not done:** a profiled or ETW run to catch a burst. The 5 s thread sampler misses threads shorter than its gap, and ETW's CPU sampling (`wpr`) needs an elevated prompt this round doesn't have. With the git spawns ruled out, the next look is the radar's own thread at 1 s (the profiled pair's `-ThreadEvery 1`) on `collide` alone.
- **Results:** `%TEMP%\kaava-remeasure\perf-x1all`, `perf-x1\c<k>\run-*\state\supervisor.err` (the spawn lines, kept).

**Measured 2026-11-29 (evening round)** (main `e8a7424`, bin `perftest-e8a7424`, against `perftest-7b04cd3`; the method is in the Spy plan's Task 13, "Measured 2026-11-29 (evening round)"; `collide`, `edits` and `review` with `-GitStats`, 3 rounds for `collide` and `edits` (rounds 2 and 3 marked noisy; the third stopped for the user after them); `idlebanner` 2 rounds):

| # | Case | Budget | `7b04cd3` | Head `e8a7424` | Verdict |
|---|---|---|---|---|---|
| X1 supervisor | `collide` against `edits` | ≤ +0.1 | 5.93 (5.25-6.70) against 4.97 (4.83-5.77): **+0.96**. With the re-measure round's 3: 6.32 against 4.90, +1.41 | **8.65** (5.53-9.88) against 5.77 (5.74-5.82): **+2.88** | **FAIL** |
| X1 UI | the same, 8 banners up and static | ≤ +0.1 | 6.06 against 5.17: +0.89 (uiCdp +0.47) | 6.08 against 5.61: **+0.47** (uiCdp 5.92 against 5.58, **+0.34**) | **FAIL** |
| X1 git spawns | per run, both cases | | **88** `Status`, 2 `Where`, 2 `CheckIgnore`, alike | the same in every run | |
| X2 | `idlebanner`, 2 rounds (round 2 noisy) | 0 radar wakeups, 0 git spawns; UI 0 frames | radar 0, **0** git spawns, UI 0; 0.19-0.22 switches a second | radar **0**, **0** git spawns, UI **0** frames, recalcs, layouts and renders; 0.28-0.32 switches a second; 8 banners | **PASS** (the overnight round's 6 spawns are gone: `bdec888`) |

- **X1:** the head's `collide` bursts again (9.88 and 8.65 in two of three rounds; 5.53 in the third). Its `edits` is steady (5.74-5.82), and the git calls are the same in both cases. On `7b04cd3` the gap is about +1 over six rounds. So what the radar plan's X1 measures here is real and above budget on both bins, larger on the head. It comes in bursts the git counts don't explain. The next look is still a 1 s profiled pair of `collide` alone (or ETW from an elevated prompt).
- **Results:** `%TEMP%\kaava-evening\perf-x1`, `perf-x2`.

**Measured 2026-11-30 (overnight round)** (main `3b3125c`, bin `perftest-3b3125c`, against `perftest-e292a06`; the method, noise and folders are in the Spy plan's Task 13, "Measured 2026-11-30 (overnight round)"; `collide`, `edits` and `review` with `-GitStats`, 5 rounds (3, then 2 more after 02:27), the bins alternated, none noisy; then `collide` alone as a `-ProfiledPair` with `-ThreadEvery 1`, 2 rounds):

| # | Case | Budget | `e292a06` | Head `3b3125c` | Verdict |
|---|---|---|---|---|---|
| X1 supervisor | `collide` against `edits`, 5 rounds | ≤ +0.1 | 5.17 against 4.68: **+0.49** | 5.30 (4.21-6.91) against 4.76 (4.00-7.38): **+0.54** | **FAIL** |
| X1 UI | the same, 8 banners up and static | ≤ +0.1 | 5.12 against 5.75: −0.63; uiCdp 5.63 against 5.29, +0.34 | 6.21 against 4.99: **+1.22**; uiCdp 5.96 against 5.11, **+0.85** | **FAIL** |
| X1 git spawns | per run, both cases | | 88 `Status`, 2 `Where`, 2 `CheckIgnore`, alike | the same in every run | |

- **The bursts are not `collide`'s alone:** tonight the head's highest run of all is an `edits` one (7.38), and the old bin's `collide` has its own (6.60). Over 5 rounds both bins sit about +0.5 over `edits`, so the head is no worse than `e292a06` on the supervisor half. The UI half is worse on the head (uiCdp +0.85 against +0.34): the banners' page cost, not the radar.
- **The 1 s profiled pair (`perf-x1prof`, 4 runs of `collide`):** no burst came in them (4.55-5.49). Their named threads at 1 s:
  - `pty-reader` 2.5-2.9 (9 of them);
  - `claude-spy` 0.40-0.52, `tokio-rt-worker` 0.30-0.49, `radar` 0.12-0.30 (`e292a06` 0.14-0.19);
  - `pty-coalesce`, `fs-watch-spy`, `kaava-saver`, `repo-hub`, `signals` each under 0.1;
  - no `repo-git`, `review` or other short-lived name seen even at 1 s.
  - The process's CPU is 0.3-2.0 points over the sum of its sampled threads. That is work on threads that live less than a second (the 88 `repo-git` status threads a run among them, the same number under `edits`), or the last second of a thread that ended.
  - So at 1 s the sampler still can't name it; ETW from an elevated prompt is what's left. On this evidence the radar's own thread is about +0.1 to +0.2 over `edits`, and the rest of X1's supervisor half is this load's spread, the same on both bins.
- **Results:** `%TEMP%\kaava-night2\perf-x1`, `perf-x1b`, `perf-x1prof` (`*.threads.jsonl`, `*.trace.json`).

---

## 4. Protocol (additive; behind `welcome.features`)

**`FEATURE_COLLISIONS = "collisions"`** (Tasks 2–5):
- `ClientMsg::WatchCollisions` → `ServerMsg::Collision { id, level: both_edited | changed_under | merge_overlap | within_lead, worktree, files: [{ path, by: [{ session_id, child?, at }] }], more: u32, since, dirty }` at once and on each change (at most 2 a second in all), and `ServerMsg::CollisionCleared { id, reason: clean | ended | dismissed | isolated }`.
- `ClientMsg::CollisionDismiss { id }`.
- `ClientMsg::TouchedFiles { session_id }` → `ServerMsg::TouchedFiles { session_id, files: [{ path, at, edits, dirty }] }`, for the review plan and the Isolate preview.

**`FEATURE_INTERRUPT = "interrupt"`** (Task 6), shared with the controller plan's M3.2:
- `ClientMsg::Interrupt { session_id }` → `ServerMsg::Interrupted { session_id }` or `ServerMsg::InterruptRefused { session_id, reason }`.
- `ClientMsg::SetHold { session_id, on }` → the session's `held` in `SessionInfo` (sent only when true).

**`FEATURE_ISOLATE = "isolate"`** (Task 7):
- `ClientMsg::IsolateCheck { session_id }` → `ServerMsg::IsolatePlan { session_id, plan_id, rung: enter_worktree | resume_in_worktree | fresh_with_brief, name, branch, base, files: [{ path, also_by: [SessionId] }], prompt }` or `ServerMsg::IsolateRefused { session_id, reason }`.
- `ClientMsg::Isolate { session_id, plan_id, prompt }` (the prompt as the user left it) → receipts as the controller's `Receipt`, then `ServerMsg::Isolated { session_id, new_session_id?, worktree, branch }` once the evidence shows it, or `ServerMsg::IsolatePending { session_id, reason }`.

Every message gets fixtures, contract tests both ways, and the v1-client test.

---

## 5. Conventions

As the review plan (§5): scratch state and Claude folders, `KAAVA_TEST=1`, `$env:CARGO_TARGET_DIR = "$env:TEMP\kaava-radar-target"`, tests that fail first and are mutation-checked, no real Claude except the recording H-X1 with the user's OK.

---

## 6. Tasks

### Task 0: Baseline and the `collide` load
**Files:** `fake_claude.rs` (`edit <path>`, `subedit <child> <path>`, `shell-write <path>`: writes the file with no edit record, as a formatter would), `kaava-loadgen` (`claude-collide`), `ui-perf.ps1` (`-Case collide`), this plan ("Baseline").
**Built:** X1's load; the baseline X1, X2, X5, X10. **0.5 h.**

### Task 1: The recording (H-X1, needs the user's OK)
**What:** real Claude Code, in `%TEMP%\kaava-claude-tests\<a–l>` (the folders the user excluded from the episodic-memory plugin; see the cost warning below), in a throwaway repo, through Kaava's own spawn path. **Four short runs:**
1. A session asked to call `EnterWorktree`: does it create `.claude/worktrees/<name>` and switch its `cwd`? What records does the transcript get (`worktree-state`)? Does the pid file's `cwd` follow? Does the guard then refuse an edit to the main checkout?
2. `claude --worktree <name> --resume <id>`: accepted? Does the resumed session land in the new worktree with its history and Claude's guard?
3. `claude --resume <id> --fork-session` started inside a worktree folder: which folder does it work in (confirming C§6's note)?
4. After rung 1 or 2, an edit by absolute path into the shared copy: refused by Claude, or done?

**Output:** a short appendix to `docs/research/2026-11-25-claude-sessions.md` ("Isolation shapes, 2026-11-2x"), cleaned fixtures (`isolate-enter-worktree.jsonl`, `isolate-resume-worktree.jsonl`), and the ladder's rungs enabled or not, by fact.
**Cost warning (the user's own note):** each real prompt in a new folder can wake the user's episodic-memory plugin, which once spawned about 1 190 background sessions after 13 prompts. The excluded `%TEMP%\kaava-claude-tests` folders avoid this; the run says how many prompts it used (about 8).
**1 h** (+ the user's OK; can wait: rung 3 needs no recording).

### Task 2: Path keys and the touch index
**Files:** `crates/kaava-supervisor/src/radar/path_key.rs`, `radar/index.rs`; modify `agents/claude/tail.rs` (`"trackingPath"` in the prefilter), `agents/claude/spy.rs` (edit touches out of `ToolUse` events, lead and children).
**Built:** CR4's keys; §2.1's index from the Spy's events and the repo status; the bounds.
**Tests:** keys: `C:\Repo\src\A.rs` = `c:/repo/src/a.rs` = `\\?\C:\Repo\src\..\src\A.rs`; a relative `file_path` against the record's `cwd`; a path in a linked worktree keyed to that worktree, not the main checkout; outside every repo by its full path. Index: lead and child edits; `trackingPath`; clean drops; 2 000-file fold; a `Read` adds nothing.
**Mutants:** case-sensitive keys; the worktree of the main checkout used for a linked worktree's file; reads counted as touches; clean never dropping. **1 h.**

**As built (2026-11-26):**
- **Keys** (`radar/path_key.rs`): CR4 as written, plus Win32's own rule that a name's trailing dots and spaces are dropped. Folding is per character, one to one (`ß` stays). A root-relative `\x` takes the `cwd`'s drive; a drive-relative `D:x` takes the `cwd` only on `D:` (else `D:\x`: another drive's current folder is not known). `Roots` holds each worktree root with its repository (the common git folder), and a file belongs to the innermost root that holds it. A root learned later (the first status of a worktree comes after the Spy's catch-up) re-keys the files it holds.
- **The Spy's side** (`tail.rs`, `spy_watch.rs`; not `spy.rs`: the Spy model stays as it was): `"trackingPath"` joins the prefilter, and a read's `Batch::edits` carries each edit call's file whole (a `ToolUse` target is capped at 80 characters) with its record's `cwd`. A `file-history-delta` has no `cwd` and no session id; it takes the file's last `cwd`, as the brief already reads it. `Reader` turns them into `Touched` (`Edit`, `Done` for an edit call's result, `Restarted` when a transcript is read again from its start), lead and children apart, and `SpyWatch::on_touch` hands them over outside its lock, as `on_edit` does. The `Event` enum is unchanged, so no existing test's event list moved.
- **The index** (`radar/index.rs`): one entry per file (by a hash of the folded full path, checked on every hit), a touch per (session, lead or subagent), with its edit count, its open calls, and its first and last call and last result times. **CR2's "clean" uses the result time**, not the call's. A file is dropped from the index when a status of its worktree that *began after the touch's last result* doesn't list it. A call still waiting for its result (a permission prompt) is never dropped, and a status that began before the write can't drop it. A touch read after a clean status (the catch-up after a restart) is checked against that status at once. A failed edit call takes its count back. Bounds: 2 000 files per session (its oldest settled file goes first, then its oldest) and 64 touches per file.
- **The status** (`radar/status.rs`): the repo watcher's own `status --porcelain=v2` output, handed over by a new `RepoHub::on_status` hook (root, common git folder, start time, output) outside the hub's lock. No git is run for it. Paths come with C-quoting undone (`core.quotePath`), both sides of a rename are counted, and an untracked folder covers everything under it. Past 50 000 paths, every file counts as changed.
- **API for the review plan:** `Radar::touched_files(session) -> Vec<kaava_ipc::TouchedFile>` (`SessionManager::radar()`), the latest file first, each with:
  - `path`, `at`, `edits`;
  - `dirty` (from the last status; absent when none is known);
  - `also_by`: other sessions in the same folder, ended ones included;
  - `also_elsewhere`: the same repository-relative path in another worktree of the repository.
- **X5 is not met at its worst case.** 20 sessions × 2 000 distinct files is about **6.5 MiB** by the index's own estimate (`heap_bytes`), against the 4 MiB budget. The weight is the table's power-of-two buckets plus a heap path and a touch list per file. The test holds it under 7 MiB. Two ways to meet 4 MiB: a per-session cap of about 1 200 files, or a string arena with inline touches (about 1 h).

  **As built, X5 (2026-11-26): met, with the 2 000-file cap kept.** 20 × 2 000 files now hold **3.77 MiB** (3 951 699 bytes, counted by an allocator), down from 6.54 MiB (6 860 858 bytes) counted the same way.
  - **Layout** (`radar/index.rs`): the files are a dense list of 56-byte slots. Each slot holds the first touch inline (more go on the heap), its root as a `u32`, and its path as an offset into one shared string of `\0`-ended paths.
  - **The table** is `hashbrown::HashTable<u32>`: 5 bytes a bucket, slot numbers only. Hashbrown 0.15.5 was already in the lock. A file's id is still the hash of its folded full path, but it isn't stored: it's computed again from the slot (root's fold, then the path folded char by char, FNV-1a with a splitmix finaliser), so no full path is built for a lookup.
  - **Disk notes** live in a side map, keyed by the file's id.
  - **Growth:** the slots and the paths grow by an eighth, not by doubling. A removed slot takes the last one's place, and its table entry is re-pointed. The paths are rewritten once 64 KiB, and half of them, are paths of files gone.
  - **The view `Entry<'_>`** keeps the old fields (`root`, `touches`, `disk`, `path()`), so callers changed by three lines: two `for t in e.touches` in `model.rs` and one `e.disk` in a `disk.rs` test.
  - **Tests:**
    - `tests/radar_memory.rs` counts the real bytes at the worst case (≤ 4 MiB, with the estimate within 10 %) and the cost per file at 1, 5, 13 and 40 sessions.
    - `index.rs`'s X5 test is tightened to 4 MiB.
    - A churn test, 40 rounds of 1 000 files edited and then committed, checks that the paths are given back and every kept file is still found and spelled as before.
- **Tests:** `radar/path_key.rs` (CR4's spellings, `..` at the root, `cwd` resolution, the innermost worktree), `radar/status.rs`, `radar/index.rs` (lead and child, keyed to its own worktree, the clean rule's edges, the file history after a clean status, failed edits, the 2 000-file fold, 64 touchers, forget and remove, `touched_files`, X5), `tests/radar_touch.rs` (the fixture's `Write` and `file-history-delta`; only edit tools write; the Reader's touches, a child's own `cwd`, a restart; the radar fed end to end).

### Task 3: Disk changes against the index (L2)
**Files:** `radar/disk.rs`; modify `repo/watch.rs` (hands changed paths in the index to the radar; nothing else).
**Built:** §2.1's ±2 s rule; L2 candidates; only while another session works in that worktree.
**Tests:** the fake Claude's `edit` then the file's change → no L2 (explained); `shell-write` by S03 into S02's file → L2; a write under `target\` → never reaches the radar (the Spy plan's filter); the user's editor saving S02's file while S03 works → L2 with "or you".
**Mutants:** the window ±0 (every edit becomes L2); L2 when the toucher works alone; paths outside the index checked against the index's file list (a cost counter). **0.75 h.**

**As built (2026-11-26):**
- **The hook:** `repo/watch.rs` gains `RepoHub::on_path(PathHook)`, set once. The root watches' filters call it with the worktree's root and the path, for each event they keep as a worktree file (`WORKTREE`). The git folder's events, `target\`, `node_modules\` and ignored folders never reach it: the filter drops them first, or no watch covers them. Nothing else in the hub changed.
- **`radar/disk.rs`:** a changed path costs one hash lookup (the index's `lookups` counter). A touched file's change waits `SETTLE` = 2.5 s (the ±2 s window, plus the Spy's own read delay, so the edit call's record is in by then) and is then judged.
  - **Explained** if any session's call for the file still awaits its result, if its last call or last result is within 2 s, or if the change falls between them.
  - **Otherwise an L2 candidate,** but only if a session that is not one of the file's touchers was working in that worktree when the file changed. The file's disk note then holds the time, those suspects and a count.
  - A burst of notices for one save is one change. A file clean by judgement time says nothing.
- **Session facts** (`Radar::claude_tab`, `linked`, `activity`, `ended`): a session's worktree is looked up from its folder at each use, so a root learned later counts. Task 5 wires them.
- **Not yet:** the judgement runs on `Radar::settle(now)`. The thread that calls it when due is Task 5's.
- **Tests:** `radar/disk.rs` (an edit's own write and the window's edge; a pending call; another session's write while it works, as L2 in the model; the toucher alone; a session in another worktree; the one-lookup cost; clean before judgement) and `repo/watch.rs`'s `the_path_hook_hears_the_worktrees_own_files_only` (a real watch with the fake git: `src\a.rs` heard, `target\` and `.git\index` never).
- **Not built:** the fake Claude's `shell-write`. The unit tests stand in for it, with no process.

**As built, the judgement waits for the Spy (2026-11-27, branch `radar-l2`, `1ec7ba6`):** `SETTLE` guessed the Spy's read delay (2 s + 500 ms), and the Spy reads a subagent's transcript at most every 2 s (`MINOR_EVERY`), so under load a session's own write could be judged before its edit call was in: the false L2 banners of `edits` and `review` (the Phase 1 plan, "The UI's regressions, a third pass"). `5a1d4af`'s take-back made them flash and clear. Now:
- **The Spy says how far it has read** (`SpyWatch::read_through`): `None` when no change notice of the session waits and its last read is handed over; else the start of its last read handed over (Unix ms). A read counts only after its records reach the hooks (the radar's touches first, then `on_read`), so the radar can't take a read as done before its edit calls are in. A tab with nothing watched is never caught up.
- **A change is judged** no sooner than `SETTLE`, now **2.1 s** (the window and the notices' delivery), and only when every session it waits on (those working in the worktree when it changed, and the file's touchers: a lead idle while its subagent edits is a toucher, not a working session) is caught up or read from past the window's end (change + 2 s). Else it is held.
- **A held change** is judged again when the Spy hands a read over (`Radar::spy_read`, wired to `on_read`), or at **`BOUND` (5 s)** whatever the Spy has read. Its one timer is the bound; while nothing is held, `spy_read` is an atomic load and nothing else (X2). The radar asks the Spy outside its lock. The take-back stays, for a change judged at its bound.
- **Tests** (`radar/mod.rs`, `spy_watch.rs`, `tests/radar_touch.rs`): an own write read late shows no banner at any point; a genuine outside change is L2 at 2.1 s with the Spy caught up, and as soon as the Spy reads past it when behind; a Spy that stops reading holds it to the bound and no longer; no wake, poll or timer from the Spy's reads while nothing is held; the read-through from a real transcript and the hand-over rule. 13 mutants, all killed.
- **`KAAVA_RADAR_TRACE`** set in the supervisor's environment: each L2 candidate (its file, the touches' call and result times and how far the Spy had read, relative to the change) and each late call of a noted file goes to stderr.
- **Measured** (2026-11-27, `24ae2be` against `1ec7ba6`, 2-round series, 0 ms in front in every run; the harness now counts the strips put up and taken down over each sample, and the refits). The PC was shared, and the user was often active, so many runs were retries. Every run's banners are counted below; a retried run's mechanism counts are as good as a counted one's.
  - **Quiet:** `edits` and `review` had no banner on either bin in 30 runs (11 base, 19 fixed), except one fixed `review` run, a retry with 665 inputs during it: 8 L2 banners up before the sample and static through it (0 strips up or down). It isn't the Spy's lag (that flashes and clears through the take-back). The likely cause is a change notice stamped more than 2 s after the write, so neither the window nor the take-back matches. Not reproduced since (18 runs of the fix with the trace on, 10 quiet and 8 loaded: 0 candidates). The trace is there to say which when it shows again.
  - **Loaded** (16 spinning processes, run only while the user was idle): base `edits` flashed the false L2 (**20 strips up, 20 down, 4 refits** of the shown terminal in one 60 s sample; 0 in the other 3 base runs); the fix **0** in 4 runs, with no L2 candidate in its trace. A file-system load (8 processes writing, reading and deleting files) gave 0 on both bins.
  - **X1** (`collide` − `edits`, one series, both bins): base UI +0.74 (uiCdp +0.21), fixed **−0.21** (uiCdp −0.01); supervisor 0.00 and −0.54. **X3**, 15 counted probes each: banner p95 735 ms (base) and **858 ms** (fixed), medians 378 and 447; cleared p95 1599 and **1542 ms**. Both within budget; L1 and the clearing don't go through the held judgement.

**As built, two missed wakes (2026-11-27, branch `robust-m3`):** latency, not CPU. The thread drops its lock to send its messages and ask for prompt statuses. A feed that lands in that window sets its flag under the lock, but its `notify_one` finds no waiter. The old guard (`changed && next.is_none()`) covered only the case with no timer armed. With one armed (a held change's 2.9 s bound, say), the thread waited it out:
- **(a) a lost `changed`:** the model's run waited for the timer, not RUN_EVERY;
- **(b) a lost `reread`:** a held change was judged at its bound, not on the Spy's read.
- **Fix:** after the window the thread waits only if nothing is pending. Pending means `changed` became true since `next` was computed (it was false then; a run held back for RUN_EVERY is in `next` already), or `reread` is set while a change is held. Idle is unchanged: no feed, no extra wake, and the strict wake-count tests are untouched.
- **Tests** (`radar/mod.rs`): a test-only hook (`State::in_window`) runs a feed in the thread's next unlocked window, started by a bare wake, and the `parked`/`armed` probe reads the thread at its first park after. `a_change_landing_while_the_thread_is_unlocked_is_not_held_to_its_timer`: no feed costs one wake and keeps the bound's timer; a change just after a run is owed RUN_EVERY at most and costs at most 3 wakes; with no timer, the old guard's case. `a_spy_read_landing_while_the_thread_is_unlocked_is_not_held_to_the_bound`: judged on the read, not at the bound; a read with nothing held costs one wake and no ask. Both failed before the fix. Mutants: the old guard (a fails), the `reread` clause dropped (b fails), `!owed` dropped (2.5 million wakes in the held-back run: a fails), all killed; `reread` without `disk.waiting()` is equivalent (a read sets it only while a change is held, and the next look takes it).

### Task 4: The collision model and its matrix
**Files:** `radar/model.rs` (pure), `tests/radar_matrix.rs`.

| # | Case | Expected |
|---|---|---|
| M1 | S02 and S03 in the shared copy edit `a.rs`, still dirty | L1, one collision |
| M2 | S02 edits `a.rs`, commits it, S03 edits it | none (sequential) |
| M3 | S02 and S03 edit 10 common files | one collision, 10 files |
| M4 | S02 (own copy) and S03 (shared copy) edit `a.rs` | L3 only, no banner |
| M5 | Two own copies edit `a.rs` | L3 only |
| M6 | Two subagents of S01 edit `a.rs` | within-lead note on S01, no banner |
| M7 | S01's subagent and S02 edit `a.rs` | L1, naming "S01 › Explore #2" |
| M8 | S02 reads `a.rs`, S03 edits it | none |
| M9 | S02 edits `a.rs` and ends; 11 minutes later S03 edits it, still dirty | no banner (S02 ended over 10 minutes ago and can no longer write); a note on S03's review: "also edited by S02 earlier, uncommitted" |
| M9b | The same, S03's edit 3 minutes after S02 ended | L1 (S02's last edits may still be arriving, and the user may resume it) |
| M10 | `a.rs` vs `A.rs` (case) | the same file |
| M11 | Dismissed, then S02 edits `a.rs` again | warns again |
| M12 | Dismissed, nothing new | stays dismissed |
| M13 | S03 isolated, then edits `<shared>/a.rs` by absolute path | CR8's alert |
| M14 | Supervisor restart mid-collision | rebuilt from the catch-up, same collision |
| M15 | 64 sessions in one worktree | bounded, no panic |

**Mutants:** the dirty rule dropped (M2 fails); L3 shown as a banner; within-lead as Needs you; dismissals never re-arming; M9's ended session still counted. **Gate:** X4. **1 h.**

**As built (2026-11-26):**
- **The model** (`radar/model.rs`, pure): `collisions(&Inputs { index, sessions, dismissed, now }) -> Outcome { shown, hidden }`.
- **A fifth level, `edited_outside`,** is CR8's alert, as its own collision of one session. The protocol's level list gains it.
- **Groups:** one collision per (level, folder, pair of sessions); within-lead and edited-outside have one session.
  - Ids are stable: `<level>-<a>-<b>-<hash of the folded root>`, so the catch-up after a restart rebuilds the same id (M14).
  - An L1 and an L2 for the same pair are two collisions, not one with mixed evidence. The UI may merge them.
  - 64 sessions on one file would be 2 016 pairs: at most 128 collisions are shown (M15).
- **Hidden, with the reason** (`Hidden::Ended | Isolated | Dismissed`), so Task 5 can say why a collision cleared:
  - a pair with a session that ended over 10 minutes ago (exactly 10 minutes still counts);
  - a pair whose isolated side's edits there all came before its isolation;
  - a dismissed collision, until any of its edits is newer than the one it was dismissed at.
- **Within-lead** needs two distinct subagents. The lead and one of its own subagents is the lead's own work, and raises nothing.
- **L3 needs one repository:** the same common git folder, two worktrees, two sessions. `other_worktree` names the second worktree.
- **CR8 needs the repository too:** a file in another worktree of the session's own repository, edited at or after `isolated_since`. A path outside every worktree is not the shared copy.
- **`since`** is the second side's first edit of a file, the earliest over the collision's files. **`latest`** is the last edit in it (what a dismissal holds against). **`dirty`** means every listed file is changed per the last status. At most 20 files are listed; `more` counts the rest.
- **Tests:** `tests/radar_matrix.rs`, M1–M15, with boundaries. No L2 cases here: they need Task 3's disk notes, and its tests cover them.

### Task 5: Wiring and the `collisions` messages
**Files:** `radar/mod.rs` (owns the index and the model, on the Spy's thread), `server.rs`, `crates/kaava-ipc/src/messages.rs` (`FEATURE_COLLISIONS`), fixtures, contract tests; `tests/radar_e2e.rs`.
**Built:** the model run on each index change, coalesced to 2 a second; the messages; `TouchedFiles`.
**Tests:** e2e M1, M2, M13 with the fake Claude; X2 (an idle minute with a collision up: 0 wakeups); X3. **Mutants:** the model run per event without coalescing (a count); messages sent while nothing changed. **0.75 h.**

**As built (2026-11-26):**
- **Protocol**, additive, behind `welcome.features` `"collisions"`. The types live in `kaava-ipc/src/radar.rs`; the variants sit in their own blocks at the end of both enums in `messages.rs`.
  - `ClientMsg::WatchCollisions` (once per connection), `CollisionDismiss { id }`, `TouchedFiles { session_id }`.
  - `ServerMsg::Collision { id, level, sessions, worktree, other_worktree?, files: [{ path, by: [{ session_id, child?, at }] }], more, since, dirty }`. Two fields more than §4: `sessions`, and `other_worktree` for L3. `level` is one of `both_edited | changed_under | merge_overlap | within_lead | edited_outside`; the last is CR8's.
  - `ServerMsg::CollisionCleared { id, reason: clean | ended | dismissed | isolated }`.
  - `ServerMsg::TouchedFiles { session_id, files }`.
  - Fixtures: `fixtures/radar_msgs.json`, with contract tests both ways in `tests/radar_contract.rs`. `server_contract.rs`'s every-variant check reads that file too, as it does the repo one. The welcome feature lists in `server_e2e.rs` and in `server.rs`'s two feature tests gain `"collisions"`. Those are the only existing assertions extended.
- **`radar/mod.rs`:** the `Radar` holds the index, the disk queue, the sessions' facts, the dismissals and what each listener was sent, behind one lock. Its feeds only update that state and wake its thread. The thread:
  - runs the model at most every 500 ms;
  - judges disk changes when due, and re-runs the model when an ended session's 10 minutes are up;
  - sends only what changed: a collision new or different, or a `collision_cleared` with the model's reason (`clean` when it is simply gone);
  - arms no timer while nothing is due (X2).
  - **Ids** hold for a pair whatever the folder, so a root learned after its files keeps the id. A test covers it, `a_root_learned_later_keeps_the_collisions_id`. L3's id also names its worktree.
- **Wiring** (`session.rs`, `agents/claude/watch.rs`, `server.rs`):
  - the Spy's touches;
  - the pid file's `status` (`OnStatus` now passes it, beside `waitingFor`);
  - the link's `cwd`;
  - the tab's start (isolated when started with `--worktree`), its end and its removal;
  - the repo watcher's statuses and paths;
  - the radar's thread stops with the session manager.
- **Read-only (X6):** S5s now scans `src/radar/` too.
- **Tests:**
  - `tests/radar_e2e.rs`, the fake Claude in two tabs: M1 with X3's latency (one debug sample, about 0.1 s), `touched_files`, X2 (4 s idle: no run, no wake, no message), a status that changes nothing sends nothing, dismiss then warn again, the coalescing (at most 2 runs a second), and M2. The repo status there is handed to the radar directly, as the hub's hook would: no git repository is made.
  - The hub's `on_status` hook has its own test, with the fake git.
  - In the e2e, the fake's `busy` reaches the radar's facts through the pid watch.
  - The radar's own tests (`radar/mod.rs`): M13 (an isolated tab, its link in its worktree, an edit of the shared copy), an ended session's pair cleared as `ended` after 10 minutes and not before, an L2 judged by the thread, a burst of 50 edits in 300 ms running the model at most twice, a closed tab's collision cleared.
  - Not run with the fake Claude: M13 needs a real `--worktree` spawn, which needs a git repository.

### Task 6: Interrupt and Hold
**Files:** `compose.rs` (the controller plan's M1.1; built here if M1.1 hasn't merged, as the smallest piece of it: the checks under the session lock and one write), `session.rs` (`held`), `messages.rs` (`FEATURE_INTERRUPT`), tests.
**Built:** §2.5. **Tests:** X8's matrix. **Mutants:** Esc into Needs you; the check outside the lock; Hold blocking the agent's own output (it must not). **0.5 h.**

**As built (2026-11-26):** questions 3, 8 and 9 take their recommended answers.
- **Protocol** (`FEATURE_INTERRUPT = "interrupt"`, appended to `features()`; types in `kaava-ipc/src/actions.rs`, variants in their own blocks of `messages.rs`): `ClientMsg::Interrupt { session_id }` → `ServerMsg::Interrupted { session_id }` or `InterruptRefused { session_id, reason }` (the composer's `ReceiptReason`, plus `not_working`); `ClientMsg::SetHold { session_id, on }`, no reply; `SessionInfo.held` (sent only as `true`). `ReceiptReason` gains `on_hold` and `not_working`. Fixture `fixtures/radar_actions_msgs.json` (`tests/radar_actions_contract.rs`, counted by `server_contract.rs`'s every-variant check).
- **Interrupt** (`compose::interrupt`, `SessionManager::interrupt`): exactly `ESC` through `type_checked`, which now runs the race hook between its check and its write. Settled Working only; Idle (`not_working`), Needs you, settling, starting, a shell or an end are refused. A draft, a recent key and Hold don't refuse it (it's the user's own click).
- **Hold** (`compose::check` reads `Recipient::on_hold`, after the bracketed-paste check): every copy that may wait waits (`on_hold`), Send now included; one that may not is skipped. Release re-checks a waiting copy at once. `SessionManager::is_held` is there for M2's playbook runner. The program's output and the user's keys are untouched. No process suspension.
- **The fake Claude:** a lone ESC ending a read is the Esc key: while `busy` it turns idle (`fake-claude interrupted`).
- **UI** (the `collision` chunk; `state/radarActions.ts` in main): one Working side is named on its button, two are "Interrupt one ▾" (a menu in `#overlays`); a Needs-you side reads "S03 is waiting for you: answer it first."; an idle side is offered nothing. Q9: the first Interrupt of a session asks (Cancel, Interrupt, "Don't ask again" kept in localStorage `kaava.interrupt.noAsk`). Hold reads Release once held; the tab gets a Held chip (`.tword.held`, no new CSS) whose click releases. A refusal is a note in the toast's corner. Strips redraw (never refit) when the pair's states or Hold change (`StripDeps.extra`).
- **Tests:** `compose.rs` (X8's matrix, Hold's), `session.rs` (one ESC into Working and none elsewhere, the lock race, Hold and Release, output under Hold), `tests/radar_actions_e2e.rs` (the fake's bytes: exactly `1b` into Working, nothing into Idle, Needs you, a shell; a held tab's message held while the user's own keys go; Release types it once), `state/radarActions.test.ts`, `ui/CollisionActions.test.tsx`, `radarActions.main.test.ts`. One assertion changed nowhere; `Collision.test.tsx`'s button list still holds.
- **Mutants (22, all killed):** Esc into Needs you; Esc into Idle; Esc while settling; two ESCs; the check outside the lock; Hold ignored; Send now beating Hold; Release not re-checked; Hold blocking output; Interrupt refused by Hold; no question; a question every time; "Don't ask again" not kept; Cancel as yes; a waiting side offered; the menu interrupting both; Hold never releasing; no chip on attach; the chip not releasing; the strip ignoring the pair's states; any refusal word read; Interrupt and Hold offered without the feature.

### Task 7: Isolate
**Files:** `crates/kaava-supervisor/src/radar/isolate.rs` (the checks, the rung choice, the prompt text, the evidence watch), `agents/claude/worktree.rs` (rung 2's argv, if enabled: `worktree.rs` builds `--worktree`, `resume.rs` builds `--resume`; the parity source test allows the pair only through `isolate.rs` calling both), `agents/claude/brief.rs` (rung 3's prompt from the brief), `messages.rs` (`FEATURE_ISOLATE`), tests.
**Built:** §2.4. The rungs gated by a constant set from Task 1's facts (rung 3 always on). The prompt texts are data, editable in the preview. The evidence watch: `worktree-state` and `relocated` records (the Spy's tailer; `"worktreeSession"` and `"relocated"` in its prefilter), the pid file's `cwd`, the new tab's link. CR8 armed after the move.
**Tests:** X7: each refusal; each rung's sequence with the fake Claude (it can emit a `worktree-state` record on request); a move never confirmed → pending, not "isolated"; the argv exactly; 0 mutating git commands (a spawn log); the brief prompt holds no transcript text beyond the brief's caps.
**Mutants:** rung 2 without the Resume checks (a second writer); "isolated" shown on the receipt instead of the evidence; the prompt sent without the preview's edits; the old session closed without a click (rung 3). **2 h.**

**As built (2026-11-26): rung 3 only** (CR7; rungs 1-2 wait on H-X1).
- **Protocol** (`FEATURE_ISOLATE = "isolate"`, after `"interrupt"`): `ClientMsg::IsolateCheck { session_id }` → `ServerMsg::IsolatePlan { session_id, plan_id, rung, name, branch, base?, folder, shared, files: [{ path, also_by }], prompt }` (two fields more than §4: `folder`, the worktree's, and `shared`) or `IsolateRefused { session_id, reason, detail? }` (`no_session | not_claude | ended | not_linked | isolated | not_a_repo | network | synced | too_long | no_name | stale | no_rung`). `ClientMsg::Isolate { session_id, plan_id, prompt }` → `spawned`, `IsolatePending { session_id, new_session_id?, reason: starting | not_linked | elsewhere | ended }`, the prompt's `receipt`s (id `isolate-<plan_id>`), then `Isolated { session_id, new_session_id, worktree, branch }`.
- **`radar/isolate.rs`** (pure): `check`, `choose` over `RUNGS` (both upper rungs `false`), `refused` (worktree.rs's refusals), `prompt` (from the brief: where it is, the last request at `brief::TEXT_CAP`, at most 20 uncommitted files with who else edited them, how to carry them; control characters made spaces), `evidence` (the new tab's link inside its worktree, by Windows' rules). Its source runs no process and writes no file (a test reads it).
- **`SessionManager::isolate_check` / `isolate`:** the plan is named `kaava-s<NN>` for the *old* session (`spawn_linked` takes the id to name it for); the latest plan per session is kept, and Isolate refuses another `stale`, or one whose name was taken since. The prompt is checked as the composer will check it before anything starts. Then exactly `claude --worktree <name>` in the session's folder, and the prompt *as the user left it* is held by the composer until the new tab is linked and Idle (MC7, then MC2). The old session is left as it is. `LinkHub` watches the new tab's link (`isolated` only from it; `isolate_pending` when the reason changes; `ended` on its exit). CR8 holds for the new tab from its start (it's `--worktree`).
- **The fake Claude:** sidecar `<exe>.worktree-enter` makes `.claude/worktrees/<name>` at the repository's root and works there, as Claude Code does.
- **UI** (`ui/IsolatePopover.tsx`, in the `collision` chunk): the popover asks for the plan, shows the folder, branch and base, the files ("only this session", "also edited by …: it stays in the shared copy too"), and the prompt in an editable box; only Isolate sends, with the box's text. Then the receipts, the pending words, and, on `isolated` only, "S03's work goes on in S05…" with Interrupt S03 and Close S03 (each a click).
- **How rungs 1-2 plug in:** set the flag in `RUNGS`, give `choose` the precondition (rung 2: settled Idle and Phase 1's Resume checks), and give `isolate` the arm (rung 1: the move prompt typed into the old session via `compose`, evidence from its `worktree-state` record and pid file `cwd`; rung 2: end the old process as a close does, then `worktree::args` + `resume::args` together, from `isolate.rs` only, the parity guard extended for that pair).
- **Tests:** `radar/isolate.rs` (refusals, the ladder, the prompt word for word, its caps, the evidence, the source scan), `tests/isolate_e2e.rs` (the fake: refusals start nothing; the plan; `stale`; the argv exactly `claude --worktree kaava-s<NN>`; the edited prompt's exact bytes into the new tab, none into the old, which stays alive; `isolated` from the evidence; without it, `isolate_pending elsewhere` and never `isolated`), the contract, `state/radarActions.test.ts`, `ui/IsolatePopover.test.tsx`, `radarActions.main.test.ts`.
- **Mutants (15, all killed):** rung 1 on by default; rung 2 without Idle; `isolated` without the evidence; `isolated` at the start; the prompt without the user's edits; the old session closed; a stale plan accepted; an isolated session isolated again; control characters let through; the last request uncapped; the file list uncapped; the popover isolating on the plan's arrival; its edits dropped; a receipt shown as isolated; Isolate offered without the feature.
- **K7 / X10** (`vite build` against 52d37e2): main CSS 49.71 kB (unchanged); `collision` chunk 4.99 kB gzip (was 2.18; budget 5); main JS 658.94 kB min / 184.54 kB gzip (+4.4 kB min, +1.27 kB gzip, over X10's +0.6 KB, as Task 8 already was).

### Task 8: The banner, the tab word, the rail line, the queue
**Files:** `apps/desktop/src/ui/Collision.tsx` and `ui/IsolatePopover.tsx` (lazy chunk `collision`), `state/collisions.ts` (pure), `state/status.ts` (a collision is a Needs-you item; precedence unchanged), `ui/Rail.tsx`, `ui/TerminalStrip.tsx`, `ui/Alerts.tsx` (Show both), `ui/shell.css` (tab word only), `protocol.ts`, `main.ts`; tests.
**Built:** §2.3 and §2.4's popover; Interrupt one ▾ (only Working sessions listed); Hold ▾ with Release on the tab; Not now; Show both (a split, the second Watch only). The terminal refits once on show and once on hide (question 7).
**Tests:** X9's words per level; the banner in both panes when split, only the typing pane takes keys (DESIGN §7b); no motion (K11's lint); the queue's order; Show both. **Mutants:** an L3 banner; "S03 changed it" for L2; Interrupt offered for Needs you; the banner animating. **1.25 h.**

**As built (2026-11-26):** questions 1, 3 and 7 take their recommended answers: a strip above the terminal; L1 as a banner, L2 as a quieter one, L3 only on review cards; nothing automatic.
- **`state/collisions.ts`** (main bundle, pure): the wire and the store, plus the banner model, the rail line, the queue items and `offered`.
  - The wire: `parseCollisionMsg`, checked whole, and `collisionMsg`.
  - The store: `applyCollision` returns the same map when nothing changed.
  - **Pacing:** `collisionFeed` gathers a round for 50 ms into one store write, and writes at most once per 500 ms. No timer until a message comes (X2).
  - **The banner model `bannerFor`:** an L1 and an L2 of one pair are merged into one banner, worded by the L1 ("It also changed on disk…"). Not now dismisses every id in it. Another pair the session collides in is counted ("Also in 1 other collision"). CR8's `edited_outside` is its own banner. L3 and `within_lead` are never a banner.
- **`state/collisionWords.ts`** (lazy): the words, X9. Each banner names its evidence and its limit. L2 says "Something else changed it: maybe S03's command, a formatter, or you", never who.
- **The strip** (`ui/collisionStrip.ts`, main): the pane gets `.has-collision`, whose padding is the strip's fixed height (88 px), and a `.collision-strip` child.
  - The terminal is refitted once when the strip comes and once when it goes, only for a pane on screen. A hidden tab is fitted when shown, as before.
  - An update redraws the strip only. A banner that says the same thing isn't drawn again.
  - With no collision and no strip, a sync looks at no tab.
- **The chunk `collision`** (`ui/Collision.tsx`, `ui/collision.css` as `?inline` through `adoptCss`) holds the banner, its words and the strip's track CSS. main.ts loads it the first time something collides, and before the first strip goes up, so the one refit has the CSS in. Actions shown: Open the other session, Show both, Not now.
- **The tab word** (`tabState.ts`): "Collision" unless Needs you or Failed already speaks, plus `data-collision`.
- **The rail line** (`ui/RailCollision.tsx`; Rail.tsx gains 3 lines): "Collision with ② · 2 files" opens the other session. L2 alone reads "Changed while ② worked". CR8 reads "Edited the shared copy". CR3's note on the lead reads "Within this session: 2 subagents edited x.rs". It's one line of fixed height.
- **The queue and the pill** (`ui/QueueCollisions.tsx`; Alerts.tsx gains a few lines): a Collisions group first in Needs you, with Show both (a side split, the second pane Watch only) and Not now. The pill counts "1 collision". L2 isn't a Needs-you item (CR1). **`state/status.ts` is unchanged**: collisions are counted beside the status model, not inside it, so its precedence and the bell are as they were.
- **Hooks not built** (`CollisionActions` in `state/collisions.ts`; filled in main.ts's `collisionActions`): each shows only when `offered` sees both its feature in `welcome.features` and its action given.
  - `isolate(session)` belongs to Task 7, behind FEATURE_ISOLATE `"isolate"`. It opens `ui/IsolatePopover.tsx` (in the chunk), which sends `isolate_check`, then `isolate`.
  - `interrupt(session)` and `hold(session, on)` belong to Task 6, behind FEATURE_INTERRUPT `"interrupt"`, on the controller's send primitive. The banner lists Interrupt only for the pair's Working sessions.
- **Not built:**
  - the Isolate popover (Task 7);
  - the "Interrupt one ▾" menu and the Held chip on the tab (Task 6);
  - "S03 is waiting for you: answer it first" for a Needs-you side, which belongs with Interrupt;
  - keys in a non-typing pane's banner: its buttons take clicks like any chrome.
- **Tests:**
  - `state/collisions.test.ts`: the fixtures both ways, refusals, the book, the feed's pacing with a fake clock, merging, the words per level, the rail, the queue, `offered`.
  - `ui/Collision.test.tsx`: the strip's refits (none while nothing collides, 1 on show, none for 10 updates, 1 on hide, none for a hidden pane), split panes, the banner's buttons and words, the rail, the queue, the pill, the tab word, and the CSS (a fixed height, one line each, no motion, the CSS as text in the chunk).
  - `radar.main.test.ts`: main.ts with a fake socket. `watch_collisions` goes once and only with the feature. Nothing collides: no strip, no refit, and the chunk is never loaded. One collision: `counters.fit` +1. L2 and 4 updates: +0. Not now dismisses both ids. Cleared: +1.
  - 22 mutants, all killed.
- **K7 / X10** (`vite build`, against the merge base with no radar UI):
  - CSS 49.46 kB (+0.36, budget +0.4; K7 50 KB held).
  - The `collision` chunk 5.20 kB min, 2.18 kB gzip (budget 5 KB).
  - Main JS 641.46 kB min, 178.78 kB gzip: **+9.4 kB min, +3.0 kB gzip, over X10's +0.6 KB.** The main-bundle part is the wire's check, the feed, the banner model, the rail line, the queue group, the strip host and the wiring. Moving the queue group and the rail line into the chunk too would cut it, at the cost of a load on first render.

### Task 9: Gates, docs, hands-on
X1–X10, 4 rounds alternated; DESIGN §7c updated (Interrupt one, Hold, the evidence levels, the ladder); `docs/ROADMAP.md`; "As built" notes.
**Hands-on (H-X2):** two Claude tabs in one repo asked to edit the same file: the banner within a second, in both panes, naming the file and the other tab; Not now, then another edit: it warns again; a commit clears it; Isolate one: the preview, the prompt, the move, the chip, the banner gone; Interrupt one: Esc, "Interrupted"; Hold: the composer holds a message.
**1.25 h** (+ ~1 h wall clock of measuring).

---

## 7. Size, order and parallel work

| Task | What | Agent hours | Depends on | Lane |
|---|---|---|---|---|
| 0 | baseline, `collide` load | 0.5 | the Spy plan's Task 0a | X-A |
| 1 | the isolation recording | 1 | **H-X1** | any time; only rungs 1–2 wait on it |
| 2 | path keys, the touch index | 1 | the Spy plan's Tasks 2–4 | X-A |
| 3 | disk changes (L2) | 0.75 | 2; the Spy plan's Tasks 9–10 | X-A |
| 4 | the model and matrix | 1 | 2 | X-B (pure; from Task 2's types) |
| 5 | wiring, messages | 0.75 | 3, 4 | X-A |
| 6 | Interrupt, Hold | 0.5 | (the controller's M1.1, or builds its core) | X-C, from the start |
| 7 | Isolate | 2 | 5, 6; Phase 1's Resume and brief (built); Task 1 for rungs 1–2 | X-C |
| 8 | the UI | 1.25 | 5 (fixtures), 7 for the popover | X-B |
| 9 | gates, docs, hands-on | 1.25 (+ ~1 h wall clock) | all | last |
| | **Total** | **≈ 10** | | |

- **Three parallel worktrees:** **X-A** (data: 0 → 2 → 3 → 5), **X-B** (model and UI: 4, then 8), **X-C** (actions: 6 → 7). With three agents, about 4.5 agent hours elapsed before Task 9.
- **This plan runs in parallel with the quota forecaster** (they share nothing but `messages.rs`) and **feeds the review plan** (its Task 3 reads `TouchedFiles` and L3).
- **Merge friction:** `messages.rs` and fixtures; `tail.rs`'s prefilter list (append only); `compose.rs` with the controller plan (whichever lands first owns the module; the other adds its arms).

**Human checkpoints:**
- **H-X1:** the recording (Task 1): about 8 real prompts in the excluded test folders. Rung 3 ships without it.
- **H-Q:** the questions below, before Task 8.
- **H-X2:** the hands-on round.
- Measuring windows: Tasks 0 and 9 need a quiet PC (about 1 h each), serialized with the other plans' measuring.

---

## 8. Risks

1. **False alarms erode trust.** *Mitigation:* L1 needs two edit calls on the same dirty file; L2 is worded as "something else" and not a Needs-you item; L3 is never a banner; within-lead is a note; X4's 0-false gate.
2. **Missed collisions** from shell commands (a `sed` by both agents, a codegen step). *Mitigation:* L2 catches the second writer when the first had edited the file through its tools; the review plan's "Also changed in this folder" shows the rest. A pair of shell-only writers is not caught, and the docs say so.
3. **Path identity on Windows** (case, 8.3 names, junctions, per-directory case sensitivity). *Mitigation:* CR4's keys; 8.3 names are rare in tool calls (Claude writes long paths); junctions inside a worktree are noted (RS N15 says Kaava never makes them).
4. **Isolation by prompt depends on the agent's cooperation** (rungs 1 and 3). *Mitigation:* the preview shows the exact words; the evidence watch confirms the move; CR8 catches edits outside the worktree afterwards; rung 2 (Claude's guard) when H-X1 proves it.
5. **Interrupting at the wrong moment** (a dialog appears as Esc is sent). *Mitigation:* the check and the write under the session lock; Working only; the settled state; C1's race test.
6. **The terminal refits for the banner.** *Mitigation:* once per show and hide; question 7 offers an overlay instead.
7. **Claude Code changes `EnterWorktree` or `--worktree`.** *Mitigation:* the ladder falls back to rung 3, which uses only the built `--worktree`; recordings pinned to a version.

## 9. Deferred

| What | Why | Where |
|---|---|---|
| Kaava carrying uncommitted edits itself (`git diff --binary HEAD` + `git apply` in the new worktree) | needs the mutating wrapper (S3b, N3, N11, S11) and a confirmed "Copies" flow; the agent can carry its own edits | with the repo-safety mutating work |
| A true pause (suspending the process tree) | stalls API streams and child processes; needs Claude's support | not planned |
| Collisions for shell tabs' own commands | no transcript, so no attribution; shell integration (OSC 133) gives commands, not files | not planned |
| Semantic conflict prediction (would the edits conflict?) | needs the diffs of both sides at hunk level; the Review Packet | with the Review Packet |
| Port collisions ("S02's dev server is using 1420", RS §5) | a different signal (`GetExtendedTcpTable`) | later, as a radar companion |
| Other agent CLIs | the adapter seam | the adapters step |

---

## Questions for the user

1. **Evidence levels (CR1):** a banner for "both edited" (L1) and "changed under it" (L2, quieter); merge overlaps between worktrees (L3) only on review cards. *Recommended: yes.*
2. **When a pair counts (CR2):** both edited it while it stayed uncommitted, however long apart, instead of DESIGN's "within 2 minutes". *Recommended: yes.* A 2-minute window misses the slow overwrite, which is the common one.
3. **Never automatic (CR6):** the radar warns and offers; it never interrupts, holds or isolates by itself. *Recommended: yes.*
4. **Subagents of one lead (CR3):** a note on the lead's card, not a banner. *Recommended: yes.* The lead owns its subagents; Kaava offers a visible prompt asking it to isolate them.
5. **Isolate's ladder (CR7):** Claude moves itself (`EnterWorktree`), or ends and resumes in its own worktree, or a fresh isolated session with the brief, whichever is proven. Kaava runs no mutating git, and the agent carries its own edits through a visible prompt. *Recommended: yes,* with rung 3 shipping first.
6. **The recording H-X1:** about 8 real prompts in the excluded `%TEMP%\kaava-claude-tests` folders, to prove rungs 1 and 2. *Recommended: yes, when you want rungs 1–2;* rung 3 doesn't need it.
7. **The banner's place:** a strip above the terminal, which makes it refit once on show and once on hide, or an overlay over the terminal's top rows. *Recommended: the strip.* Covering Claude's screen is worse than one resize.
8. **"Pause one" becomes "Interrupt one" plus "Hold"** (the controller plan's M3.2, already decided). No process suspension. *Recommended: yes.*
9. **Interrupt's confirmation:** confirm once per session, with "don't ask again". *Recommended: yes.*

**Decided 2026-11-26** (the user: "whatever you think is best"): every question above takes its recommended answer. Anything that needs real Claude prompts (a recording, a checkpoint) still waits for the user's go, with the plugin's side cost stated first.
