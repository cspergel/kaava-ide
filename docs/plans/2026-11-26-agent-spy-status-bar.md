# Agent Spy, Peek and the status bar: implementation plan

> **For Claude:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task by task.

**Goal:** see what every agent is doing, and where each repo stands, without switching tabs and without running anything. In practice:
- **Spy.** A Claude tab's subagents (and, later, its agent-team teammates) appear under their terminal's chip in the Agents rail, live. Each shows what it is, its state, its last tool call and its tool-call count. The terminal's card shows its own current tool call and "Subagents 2 of 3 done". Everything comes from Claude Code's own transcript files, **read-only**.
- **Peek.** A live mini picture of any tab's screen, from the supervisor's headless engine, at most 4 frames a second while open and nothing while closed. It starts no process.
- **The status bar.** For the folder of the shown tab: the branch, ahead/behind its upstream, the number of changed files, a conflict or an operation in progress (merge, rebase), and **build and test state taken from runs Kaava saw** (a `cargo test` or `pnpm test` that a Claude tab ran, or, in a shell tab, a command its shell integration reported). Kaava never runs a build, a test or a `git fetch` itself.

The documents this plan builds on, all read in full:
- `docs/research/2026-11-25-claude-sessions.md` ("the Claude research"): §-numbers with a **C** prefix (C§8) point there. §8 is the Spy sketch; §3 the record types.
- `docs/research/2026-11-24-repo-safety.md` ("repo safety"): **RS** prefix. §7 is the cheap-watching design; B1–B7 and S1–S11 are its benchmarks and safety checks; N1–N16 its never list.
- `docs/research/2026-11-24-claude-terminal-signals.md`: the title and cursor rule the status model already uses.
- `docs/plans/2026-11-25-phase1-persistence-recovery.md` ("Phase 1"): Task 10 (the Claude link, built), Task 11 (Resume, built), Task 12 (`git.rs` and the transcript tail reader, being built on `phase1-brief`).
- `docs/design/DESIGN.md`: §2 (the rail), §6 (Peek and the preview grid), §7 (the status vocabulary), §7a, §7b (terminal chips), §7c (collisions), §11 (the motion budget).
- The user's notes: the agent-spy idea ("Peek" and "Spy", 2026-11-23), the design direction (the gold 11_53_13 mockup: the Agent Team rail with progress, the status bar with branch, Sync, Build and Tests), and the priorities (speed and parity are gates).

**The hard rules** (the user's, not provisional; as in Phase 1):
- Kaava starts `claude` exactly as the user asked. The Spy adds no flag, no environment variable, no hook and no plugin.
- Kaava never writes under Claude's folder (`~/.claude`, or `CLAUDE_CONFIG_DIR`) or `~/.claude.json`. Transcripts, `.meta.json` files and team files are read, never written, renamed, deleted or locked.
- Kaava never runs a build or a test, and never runs a git command that writes: no `fetch`, no `status` that takes `index.lock` (RS N1, N2). Every git call goes through Phase 1's `git.rs`.
- **Honest progress only** (DESIGN principle 9): counts of real things ("2 of 3 done", "14 tool calls", "877 passed"), never a percentage, never a guess. Something that can't be read shows as unknown.

**Decisions made here** (coordinator's, under the user's delegation; listed again as questions at the end):
- **D1. Subagents come from their `.meta.json` files first, then the transcripts.** The meta files in `<session>/subagents/` list every subagent with `finished`, `agentType`, `description`, `toolUseId`, `spawnDepth` and `parentAgentId` (C§8; fixture `subagent.meta.json`). That set is complete even for a session Kaava started watching late. The lead's transcript adds the launch and the `<task-notification>` end; each subagent's own transcript adds its activity.
- **D2. A subagent's state is one of Working, Done, Failed, Lost and Unknown.** *Lost:* the Claude process ended while the subagent hadn't finished (as the brief says, C§7). *Unknown:* the records don't say. No other state is inferred.
- **D3. No live clocks.** A child shows "since 14:02", never a ticking "2m 13s". A ticking counter is a timer that wakes the UI every second for every child (DESIGN §11).
- **D4. Commands are shown as their first line, capped at 80 characters, in memory only.** The terminal itself shows the full command, so the rail shows nothing the screen doesn't. Nothing from a transcript is stored in `state.db` or written to a log (Phase 1, D11 and E8).
- **D5. Peek sends text rows with style runs, not a VT stream.** A second xterm.js per Peek would cost a WebGL context and a parser; a 30 × 120 picture is about 4 KB of JSON. The mini view is a picture to show a screen's shape (DESIGN §6); reading happens after Open.
- **D6. A rail card's click keeps opening its terminal,** as built and tested. Peek opens from a 400 ms hover on a tab (DESIGN §6), from Space on a focused tab or card, and from a small Peek button on the card. DESIGN §6 had a card click open Peek; the as-built rail made the click open the terminal, and the hands-on round liked it.
- **D7. The status bar describes the shown tab's folder.** Tabs of one project can run in different worktrees (`claude --worktree`), so "the project's branch" can be wrong. The folder is a Claude tab's latest linked `cwd`, else the tab's start folder.
- **D8. Build and test facts are evidence, labelled with where they came from.** Each says which tab ran which command when ("Tests 877 passed · `pnpm test` in S01 · 14:02"), and turns "stale" once the worktree changes after the run.
- **D9. A failing test raises no alert.** Agents run tests that fail on purpose (this repo's own plans say "each new test is seen failing first"). Failed alerts stay with exits, as today. The status bar shows the failure.
- **D10. The repo watcher is Kaava's own, on `ReadDirectoryChangesW`, with no new crate.** The existing `dir_watch.rs` (`FindFirstChangeNotificationW`) can't say which file changed, so it can't drop the thousands of events a build writes into `target\` or `node_modules\` before they wake anything (RS §7). The `notify` crate would do it at a cost in build time and size. A watcher on `windows-sys`, as `dir_watch.rs` is, is about 250 lines.
- **D11. Kaava never fetches.** "Behind" is as of the last fetch someone else ran; the status bar says when (`FETCH_HEAD`'s time).
- **D12. Teammates are built only after one recorded team run.** Agent teams are experimental, off by default (`CLAUDE_CODE_EXPERIMENTAL_AGENT_TEAMS=1` in the environment or settings) and off on this PC (C§5, §8). On native Windows they run in-process only: split panes need tmux or iTerm2, and Windows Terminal is not a backend ([agent teams](https://code.claude.com/docs/en/agent-teams); [claude-code#24384](https://github.com/anthropics/claude-code/issues/24384), open; both accessed 2026-11-25). Their files are documented, but no fixture exists. The teammate task waits for a recording, which needs the user's OK (human checkpoint H2).

**Architecture:**

```
desktop (Tauri + WebView2)                         kaava-supervisor
┌──────────────────────────────┐   127.0.0.1 WS   ┌──────────────────────────────────────────────────┐
│ store.ts: children, spy,     │ ◀── + "spy" ────▶│ agents/claude/                                    │
│   repo (per folder), peek    │     + "peek"     │   tail.rs   offset tailer, split on \n only       │
│ ui/Rail.tsx  (kids, lead)    │     + "repo"     │   spy.rs    pure: records in, SpyState out        │
│ ui/Peek.tsx  (popover, grid) │                  │   spy_watch.rs  dir_watch on the transcript folder │
│ ui/StatusBar.tsx (git, checks)│                 │               + subagents/ ; ≤ 4 msgs/s/session    │
└──────────────────────────────┘                  │   checks.rs build/test classifier + summaries     │
                                                  │ peek.rs     engine grid → rows + runs, ≤ 4 fps    │
  ~/.claude/projects/<f>/<id>.jsonl ─(read)──────▶│ repo/                                             │
  ~/.claude/projects/<f>/<id>/subagents/*  ─(read)▶│   fs_watch.rs ReadDirectoryChangesW, filtered    │
  <worktree>\ and its git dir ──(change notices)─▶│   repo_watch.rs debounce, in-flight caps, poll    │
  git.exe ◀── git.rs (Phase 1 Task 12, read-only) │   state files read directly (MERGE_HEAD, rebase-*)│
                                                  │ vt.rs  + OSC 133 / 633 marks (shell integration)  │
                                                  └──────────────────────────────────────────────────┘
```

- **The supervisor does the reading.** It already holds the link (Task 10) and every screen (the engine). The UI only renders what it is sent, so kaava-native gets the same data.
- **No timer while nothing changes.** Every watcher is a change notification. The only timers are debounce deadlines armed by an event, Peek's frame timer while a Peek is open, and the repo safety poll, which is skipped (no git spawn) when no file time changed.
- **The Claude adapter stays an adapter.** The Spy, the checks classifier and the teammate reader sit in `agents/claude/`. The protocol speaks of "children", "tools" and "checks", not Claude.
- **Everything new on the wire is additive,** behind three `welcome.features` (`spy`, `peek`, `repo`), opt-in per connection, as Phase 1.

**New crates:** none. `ReadDirectoryChangesW` and overlapped I/O come from `windows-sys` (features `Win32_Storage_FileSystem` and `Win32_System_IO`, already in the build or a feature flag away). JSON lines parse with `serde_json`, already a dependency. Nothing is added to the desktop.

**Scope:** Windows only. Claude Code tabs and PowerShell tabs, as today. A `claude` typed inside a shell tab is not linked (Phase 1, D15), so it gets no Spy.

---

## Performance, safety and parity gates

Measured in Task 0 (the baseline, at this plan's branch point) and again in Task 13, with Phase 1's harness: medians of 4 rounds, the baseline and new bins alternated round by round. "Points" are % of one core. A FAIL blocks the merge, or gets a recorded deferral with the user's agreement.

**Spy and Peek (A1–A10):**

| # | Gate | Budget | How |
|---|---|---|---|
| A1 | **CPU, whole app,** the `signals` case plus transcripts: 8 Claude stand-ins, each appending to a lead transcript at a realistic rate (one tool call every 2 s, a 300 KB `api-request-blob`-sized line per turn), 2 subagents each, and a stand-in for the plugin's noise (a new file in the same project folder every second). **Decided (the user, 2026-11-26): A1 measures the Spy with each stand-in on its own files; the radar's cost under collisions is X1** (the radar plan; `ui-perf.ps1 -Case collide,edits`) | supervisor ≤ baseline **+ 0.3** points; UI ≤ **+ 0.2** | `ui-perf.ps1 -Case spy -Rounds 4` (new case, Task 0) |
| A2 | **Idle costs nothing.** 8 linked Claude stand-ins at their prompt, 60 s | **0** transcript reads, **0** spy messages, supervisor context switches/s ≤ baseline + 1; UI 0 frames (K2) | the Spy's read counter (test hook); `idlewake` |
| A3 | **Latency.** A transcript line or meta file written → the rail row changed | p95 ≤ **500 ms** (100 ms debounce + 250 ms coalescing) | e2e with the fake Claude and a UI mark |
| A4 | **The Spy matrix** (Task 3) | **0 wrong children, 0 wrong states.** Unknown is the only allowed failure | unit tests over the fixtures; e2e for the marked cases |
| A5 | **Read-only, and never in Claude's way** | the fake Claude folder's tree (names, sizes, write times) unchanged by the whole Spy suite; the fake Claude renames a `.meta.json.tmp`, moves a transcript (worktree exit) and deletes a pid file while the Spy reads: **0** failures on its side; no handle on a Claude file open longer than one read | `spy_readonly.rs`; a handle counter in the test build |
| A6 | **Bounded memory.** A session with 200 subagents and a 64 MiB transcript | at most 64 children kept in detail (older finished ones folded into counts), 8 tool calls per child; supervisor private bytes, 20 sessions, ≤ **130 MiB** (G5); first catch-up of a 64 MiB transcript ≤ **200 ms**, reading at most its last 8 MiB plus the meta files | `kaava-echo-bench --scenario agents`; `spy_bench` |
| A7 | **Privacy.** A marker string in a fixture's tool input and tool output | **0** occurrences in `state.db`, `-wal`, `supervisor.log` (UTF-8 and UTF-16LE), after linking, spying and a relaunch; the rail's command text ≤ 80 characters, first line only | `state_privacy.rs` extended (Phase 1's E8) |
| A8 | **Peek cost.** One Peek open on a flood tab; the preview grid with 3 tiles | ≤ **4** frames/s per Peek, ≤ **2** per grid tile; the frame built under the session lock in ≤ **0.5 ms**; UI ≤ **+ 0.5** points while open; **0** frames and no timer armed once closed or while minimized | Peek's frame counter; `ui-perf.ps1 -Case peek`; harness cases: `echopeek` (a Peek), `peekgrid` (the grid: each of 3 tiles' frames a second, the UI against `whole`, 0 frames once closed) |
| A9 | **Echo stays fast** with a Peek open on a flood tab | G3: idle p95 ≤ 1 ms, p99 ≤ 5; flood p95 ≤ 15, p99 ≤ 50 | `kaava-echo-bench --scenario flood` with a peek client |
| A10 | **Parity** | Phase 1's E14 unchanged (a new Claude tab's argv is `[exe]`, its environment the user's); no process started by the Spy or Peek (a process-creation counter in the test build); every existing test passes with its assertions unchanged | `parity_claude.rs`; `cargo test`; `pnpm test` |

**First figures, 2026-11-27** (the Phase 1 plan, "The harness's new gates"; 2 rounds on a PC that was not quiet: first figures, not verdicts): **A1** with each stand-in on its own files (no banner up): supervisor −0.15 (PASS), UI **+1.55** (**FAIL**, as with the banners). **A8** (`echopeek`): 3.81 frames a second; the grid's copy under the lock p99 0.03 ms (PASS); the whole hold, the engine settling the flood's pending output first, p50 4.97 and p99 13.1 ms. **A9** PASS (flood p95 0.17, p99 0.54 ms).

**The UI's third pass, 2026-11-27** (the Phase 1 plan, "The UI's regressions, a third pass"): with no banner up, the Spy's page cost is its once-a-second rail update (24 text changes a second; about 2 ms of the renderer's main thread and 1.5 ms of the GPU's per update) and its messages. A terminal's group scrolled out of the rail now skips its layout, paint and raster (`content-visibility`). **A1** (2 rounds, three bins in one series): head +0.99, fixed +1.01; 4 rounds pooled +0.83 (uiCdp +0.70): **at the budget, not under it**. The lever left is the pace of counts and calls (`SPY_MINOR_MS`, 1 s → 2 s): the user's call.

**The status bar (R1–R10).** R1–R6 are repo safety's own benchmarks and checks, run on its fixtures (Task 0b builds them):

| # | Gate | Budget | How |
|---|---|---|---|
| R1 | **B2, idle cost of watching.** 10 worktrees of *large* (50 000 files), no activity, 10 minutes | ≤ **0.1 %** of a core over watching off; ≤ 1 git spawn per worktree per 5 min, and **0** when no file time changed | `scripts/repo-safety/bench.py idle`; the wrapper's spawn counter |
| R2 | **B3, cost under activity.** A scripted agent edits 1 file/s in each of 5 worktrees; `cargo build` and `pnpm install` run in one | ≤ **1** status per worktree per 500 ms; watching ≤ **1 %** of a core; events under `target\` and `node_modules\` wake nothing (a counter); the UI frame budget held | `bench.py storm` |
| R3 | **B4, freshness.** A file write, a commit, a merge conflict | the status bar changed p95 ≤ **2 s** (dirty, ahead/behind), ≤ **1 s** (conflict, from `MERGE_HEAD`) | `bench.py fresh` with a UI mark |
| R4 | **B5, no lock contention caused by Kaava.** The add + commit loop for 60 s per fixture while Kaava watches | **0** `index.lock` failures | `scripts/repo-safety/lock_test.py` |
| R5 | **S1, `.git` untouched.** Every read path (watch, status, ahead/behind, check-ignore, the checks reader) for 10 minutes of the R2 activity | the `.git` tree (paths, sizes, write times, hashes, `index` time) byte-identical | `scripts/repo-safety/s1.py` |
| R6 | **S3, the wrapper's lists.** | `fetch`, `pull`, `gc`, `maintenance`, `stash`, `config` (any write) refused; no `Command::new("git")` outside `git.rs` (source test) | `git.rs` table test (Phase 1) extended |
| R7 | **B1, project switch.** Five projects, 10+ live sessions, 100 switches | **0** synchronous git spawns on the switch path; the status bar's facts come from the cache; K4 still ≤ 50 ms | `ui-perf.ps1 -Case project` (K4) with the spawn counter |
| R8 | **The checks matrix** (Task 11) | each runner fixture classified right; unknown commands never called a build or a test; **0** false "passed"; stale after a worktree change | `checks.rs` unit tests |
| R9 | **Overflow.** A burst that overflows the 64 KB watch buffer | exactly one full status, no dirty state lost | `fs_watch.rs` test with a tiny buffer |
| R10 | **Minimized.** | **0** safety polls and **0** git spawns while minimized; caught up within 1 s of the restore | `ui-perf.ps1 -Case idle` minimized, the spawn counter |

**UI gates, on top:** K2 (0 chrome frames idle), K5 (status storm ≤ 4 chrome renders/s per project, 0 terminal fits), K6 (chrome DOM ≤ 1 500 nodes with 20 sessions × 5 children each), K11 (no colour literal, no infinite animation). **The bundle (K7):** JS is 17 bytes under its +30 KB gzip budget and CSS is over its 40 KB budget (42.6 KB) after the Kaava look. This plan therefore takes **+5 KB gzip JS and +1.5 KB CSS** in the main bundle at most, and puts Peek's grid and the Spy's detail popover in a chunk loaded on first use, measured on its own (≤ 6 KB gzip). See question 1: the K7 budget needs the user's call before any of the three plans ships UI.

---

## Protocol (additive; behind `welcome.features`)

**`FEATURE_SPY = "spy"`** (Tasks 4, 5, 9):
- `ClientMsg::WatchSpy` → `ServerMsg::Spy { session_id, spy }` for every linked agent session, at once and on each change; at most 4 a second per session; none while nothing changes. Every message carries all that is known, as `signals` does.
- `spy`: `lead: { tool?: ToolNow, tools: u32 }`, `children: [Child]`, `folded: { done: u32, failed: u32, lost: u32 }`, `plan?: { done: u32, total: u32 }`.
  - `ToolNow`: `{ name, target?, since, waiting? }`. `target` is a path, or a command's first line capped at 80 characters (D4). `waiting` is the pid file's `waitingFor` text, only while the terminal already says Needs you (Phase 1, E12: it explains, never alarms).
  - `Child`: `{ id, kind: subagent | teammate, name, agent_type?, model?, state: working | done | failed | lost | unknown, started_at, finished_at?, tools: u32, last_tool?: ToolNow, depth: u8, parent?: id, branch? }`. `name` is the subagent's `description` (capped at 80) or a teammate's name.
  - `plan` only when the lead keeps a task list Kaava can read: the latest `TodoWrite` input, or the `TaskCreate` / `TaskUpdate` calls in its transcript: "Plan 3 of 7". Optional, because it is usually empty: the task tools replaced `TodoWrite`, and on current models they are off unless the user turns them on ([tools reference](https://code.claude.com/docs/en/tools-reference), "Task tool availability", accessed 2026-11-25); this PC's sessions had no todo tool at all (C§7; the worktree fixture says so).
- `ClientMsg::SpyDetail { session_id, child }` → `ServerMsg::SpyDetail { session_id, child, tools: [ToolNow] }`: the child's last 8 tool calls, for the popover. Memory only.

**`FEATURE_PEEK = "peek"`** (Task 6):
- `ClientMsg::PeekStart { session_id, fps: 1..=4 }` and `ClientMsg::PeekStop { session_id }`. A connection may hold at most 4 peeks (one Peek plus a 3-tile grid).
- `ServerMsg::Peek { session_id, cols, rows, lines: [{ text, runs: [[start, len, fg, bg, flags]] }], cursor? }`: the visible screen (the alternate screen when the program is on it). `fg` and `bg` are palette indices 0–255 or `#rrggbb`; `flags` bold, dim, italic, underline, inverse. Sent once at start, then only when the session's output counter changed since the last frame, at most `fps` a second.

**`FEATURE_REPO = "repo"`** (Tasks 10, 11, 12):
- `ClientMsg::WatchRepo { path }` and `ClientMsg::UnwatchRepo { path }`. The UI watches the folders of shown tabs and of the current project's tabs; the supervisor shares one watch per worktree between clients.
- `ServerMsg::Repo { path, repo }`, at once and on each change. `repo` is `null` outside a git repository, else:
  - `root`, `branch` (absent when detached), `head` (short id), `upstream?`, `ahead?`, `behind?`, `fetched_at?` (`FETCH_HEAD`'s time);
  - `dirty: { staged, modified, untracked, conflicted }` (counts from `status --porcelain=v2`);
  - `op?`: `merge`, `rebase`, `cherry_pick`, `revert` (from the state files, no spawn);
  - `checks: { build?: Check, tests?: Check }`. `Check`: `{ state: running | passed | failed, runner, command, passed?, failed?, total?, session_id, at, stale }`;
  - `checked_at`.

Every message goes into `crates/kaava-ipc/fixtures/*.json` with contract tests both ways, and a test that a v1-shaped client ignores them (the Kaava look's Task 2 pattern).

---

## Conventions for every task

As in Phase 1 ("Conventions for every task"): paths relative to the repo root; PowerShell 5.1; tests must earn their pass (seen failing first, a boundary and a failing case, mutation-checked, each task lists its mutants); existing tests keep their assertions; `$env:CARGO_TARGET_DIR = "$env:TEMP\kaava-spy-target"`; `KAAVA_STATE_DIR` and `KAAVA_CLAUDE_CONFIG_DIR` point at scratch folders with `KAAVA_TEST=1`; never the user's `%LOCALAPPDATA%\Kaava`, `~/.claude`, running Kaava or `%TEMP%\kaava-test`; **no real Claude runs** (the fixtures and the fake Claude cover every test; the only exception is H2, with the user's OK); desktop runs use the scratch identifier; commit per task with an "As built" note.

Verification commands: **TS** `cd apps\desktop; pnpm test; if ($?) { pnpm typecheck }`. **Rust** `$env:CARGO_TARGET_DIR = "$env:TEMP\kaava-spy-target"; $env:KAAVA_TEST = "1"; cargo test -p kaava-ipc; if ($?) { cargo test -p kaava-supervisor }`.

---

### Task 0a: The Spy's harness and baseline

**Files:** `crates/kaava-supervisor/tests/helpers/fake_claude.rs` (more stdin commands), `src/bin/kaava-loadgen.rs` (`claude-transcripts` mode), `apps/desktop/scripts/ui-perf*.mjs` and `scripts/ui-perf.ps1` (cases `spy` and `peek`), this plan ("Baseline").

**Built:**
- The fake Claude learns: `agent <id> <description>` (writes the lead's `Agent` `tool_use`, its async result, then `subagents/agent-<id>.meta.json` through a `.tmp` and a rename, as Claude does), `subtool <id> <name> <target>`, `finish <id> [failed]` (the meta's `finished`, then a `<task-notification>` in the lead), `tool <name> <target>` and `result` (lead tool calls), `blob` (a 300 KB `api-request-blob` line), `worktree-exit` (moves the transcript and its folder, as C§4 says).
- `kaava-loadgen claude-transcripts`: A1's load, including the plugin-noise stand-in (a new `agent-<hex>.jsonl` in the same folder every second).
- The baseline: A1, A2, A8, A9, K2, K5, K6, K7 at the branch point.

**Steps:** failing tests for each new fake-Claude command against the fixtures' shapes (`subagent.meta.json`, `worktree-subagent-compact-relocated.jsonl`); then the commands; mutants: the meta written in place instead of renamed; the notification before the meta. Then the baseline run.

**Gate:** none of its own. **Commit:** `perf(harness): transcript and peek load cases; the Spy baseline`.

**As built (2026-11-26):** the fake Claude's commands as listed, in the fixtures' shapes (`tests/fake_claude_spy.rs`: the launch's keys are the fixture's, a meta file is never seen half written, the meta says `finished` before the notification, `worktree-exit` moves the file and its folder); its records' times come from `agents/claude/clock.rs`. `kaava-loadgen claude-transcripts` (a pid file in the scratch Claude folder named by a `<exe>.claude-dir` sidecar, a tool call every 2 s answered 1 s later, a 300 KB `api-request-blob` every 10 s, 2 subagents with a call every 2 s each, a plugin-noise file every second) and the `spy` case of `ui-perf.ps1` / `ui-perf.mjs` (signals' load, `KAAVA_CLAUDE_CONFIG_DIR` set for the scratch supervisor; measures `A1.ui`, `A1.supervisor`, `A1.uiCdp`, `A1.rendersPerSecond`). **Not done here:** the `peek` case (Task 6's, not tonight's lanes), and the baseline run itself: measuring is left to the one round scheduled for every lane.

### Task 0b: Repo safety's fixtures and benchmark scripts

The repo-safety research proposed `scripts/repo-safety/` (RS "Automation"); it doesn't exist yet. This task builds what R1–R5 need.

**Files:** `scripts/repo-safety/make_fixtures.py` (*small* 800 files, *large* 50 000 in 500 folders, each with 1, 5 and 10 linked worktrees; a variant with a junction to an outside folder), `bench.py` (`idle`, `storm`, `fresh`), `lock_test.py` (the add + commit loop), `s1.py` (the `.git` tree hash), a README. Python standard library only, as the research's own scripts. Fixtures go under `%TEMP%\kaava-repo-fixtures`, never in a real repo.

**Steps:** `s1.py` sees a planted change (an `index` time moved) as a FAIL, and an untouched tree as a PASS; `lock_test.py` with plain `git status` polling reproduces the research's failures (81–127 of 370–438) before Kaava is involved, which proves the harness works.

**Gate:** none of its own. **Commit:** `test(repo-safety): fixtures, the lock loop and the .git hash, from the research`.

**As built (2026-11-26):** the harness already existed (`docs/plans/2026-11-26-repo-safety-harness.md`:
fixtures, S1, B5's lock loop), so this task extended it instead: `scripts/repo-safety/rs_watch.py` and
`harness.py watch` run S1, B2, B3, B4 and B5 against the supervisor's own watcher
(`kaava-repo-watch`, Task 10's hub alone). First run on *small* with 5 worktrees: S1, B2, B4, B5
PASS; B3 failed on CPU (2.5 % of a core against 1 %: the watcher's side of 5 git spawns a second,
about 4.5 ms each). After the storm cap (Task 10's "edit storm"): B3 at 0.36-1.50 % over four runs (median 0.74 %, one of four over 1 %), B4 PASS
with no storm begun. Numbers are in the harness plan's "With Kaava watching". R1 as specified (10 × *large*,
10 minutes) is left to the measuring round.

### Task 1: Read the shapes Kaava doesn't have fixtures for (research, structure only)

Three shapes the fixtures don't hold: the result of a finished shell tool call (`Bash` or `PowerShell`: is there an exit code field, is `is_error` set on a non-zero exit, and where does long output spill to); the `<task-notification>`'s status values (completed, failed, killed?); and a foreground (not background) subagent's result.

**Method:** as the Claude research did: **field names and record types only** from the user's existing transcripts, read-only. No content, path or output is copied. Synthetic fixture lines are then written from the field names, with made-up values, into `tests/fixtures/claude-sessions/` and listed in its README. **No Claude run.** Needs the user's OK (human checkpoint **H1**), as the Claude research had.

**Output:** a short appendix to `docs/research/2026-11-25-claude-sessions.md` ("Spy shapes, 2026-11-26") and three synthetic fixtures: `bash-result-ok.jsonl`, `bash-result-failed.jsonl`, `subagent-foreground.jsonl`. If a shape isn't found (for example no exit code anywhere), Task 11 says "passed" or "failed" only from what *is* there, and otherwise "finished".

**Commit:** `docs(research): tool-result and task-notification shapes, structure only; synthetic fixtures`.

**As built (2026-11-26):** the appendix "Spy shapes, 2026-11-26" and the three fixtures, as planned (H1 approved). What it found, in short: no exit code field anywhere (failed is `is_error: true`, the code an `Exit code N` line); long output spills to `tool-results\` (`persistedOutputPath`); notification statuses `completed`, `failed`, `killed`; current Claude Code mostly delivers a notification as an `attachment` `queued_command` (and its `queue-operation` `enqueue`), not a user record, so the tailer reads all three and nothing else; a background shell's end is a notification too, so a notification never makes a child; a foreground result names its `agentId` with `status: "completed"`; meta `finished` is true or absent, never false; `model` is mostly `pickedEffortModel`; no `TaskCreate` / `TaskUpdate` call exists in any transcript, so S15 is `TodoWrite` only.

### Task 2: The transcript tailer

**Files:** create `crates/kaava-supervisor/src/agents/claude/tail.rs`; reuse the line splitter of Phase 1 Task 12's `transcript.rs` (on `phase1-brief`; move it into `tail.rs` if Task 12 has merged, else build here and let Task 12 reuse it).

**Built:**
- A `Tail` per file: the offset read to, a carried partial line, the file's size and write time.
- **Read, then close.** Each read opens the file with `FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE`, reads from the offset to the end, and closes it. No handle is kept between reads, so Claude's renames and moves never fail (A5).
- Split on `\n` only (C§3: U+2028 inside strings). A last line without `\n` is held, not parsed. A file that shrank or changed identity (a move) is read again from its start.
- **A prefilter before JSON:** a line is parsed only if it holds one of the byte strings the Spy needs (`"tool_use"`, `"tool_result"`, `<task-notification>`, `"compact_boundary"`, `"derived-from"`, `"TodoWrite"`), found with `memchr::memmem` (already in the build through `regex`; else a plain search). A 300 KB `api-request-blob` line is skipped without parsing.
- Parsed records become events: `ToolUse { id, name, target, sidechain }`, `ToolResult { id, is_error, async_agent? }`, `TaskNotification { task_id, status? }`, `Compacted`, `Todos { done, total }`.
- **First read of a big file:** only the last 8 MiB, from the first `\n` in it (A6). What came before is covered by the meta files (D1).

**Steps:** failing tests over every fixture (the right events, in order); U+2028 in a string; a torn last line held, then completed by the next append; a 64 MiB synthetic file's first read within 200 ms and at most 8 MiB read; the file moved mid-tail; a handle-count test. Mutants: universal-newline splitting; the torn line parsed; the handle kept open; no prefilter (a timing test fails); reading the whole file at first.

**Gate:** A5 (the tailer's half), A6 (catch-up). **Commit:** `feat(supervisor): a read-only transcript tailer: offsets, \n only, no handle kept`.

**As built (2026-11-26):** `agents/claude/tail.rs`. Phase 1's `transcript.rs` stays as it is (the brief reads a window, not by offset); the tailer shares its rule (split on `\n` only, a torn line never parsed). Every open is `File::open` (on Windows, Rust's default share mode is all three flags; `open_shared` documents it and a test renames, moves and deletes a file held open). A file's identity is its volume serial and file index (`GetFileInformationByHandle` on the read's own handle), so a moved transcript is read on and a replaced one read again. The prefilter's needles are quoted tokens (`"tool_use"` does not match `"tool_use_id"`). `Tail::parsed`, `reads` and `bytes` are the test counters (the prefilter mutant fails on `parsed`, not on a timing; the 200 ms timing is an `#[ignore]` release test). Tests: `tests/claude_tail.rs`.

### Task 3: The Spy model

**Files:** create `crates/kaava-supervisor/src/agents/claude/spy.rs` (pure: events and meta files in, `SpyState` out, with a clock given by the caller), `tests/claude_spy.rs`.

**Built:** the lead's tool now (a `tool_use` in the main chain with no result yet), its tool count; the children, from the meta files (D1) joined to the lead's `Agent` calls by `toolUseId`; each child's state (D2), last tool and count from its own transcript; nesting by `parentAgentId` and `spawnDepth`; folding (more than 64 children: the oldest finished fold into counts); `plan` from the latest `TodoWrite` input when there is one.

**The matrix** (A4). Unit tests over the fixtures with a fake clock; the ones marked e2e also run live with the fake Claude (Task 4).

| # | Case | Expected |
|---|---|---|
| S1 | Background subagent launched, then finished (`worktree-subagent-compact-relocated.jsonl` + `subagent.meta.json`) (e2e) | Working from the launch, Done at the notification or the meta's `finished`, whichever first |
| S2 | Foreground subagent (Task 1's fixture) | Working from its meta file, Done at the lead's tool result |
| S3 | A subagent that fails (`finish <id> failed`, or an `is_error` result) | Failed |
| S4 | The Claude process ends with a subagent running (e2e) | Lost |
| S5 | Nested: a subagent's own subagent (`spawnDepth` 2, `parentAgentId`) | listed under its parent, depth 2 |
| S6 | Kaava starts watching mid-session (a 64 MiB transcript, 5 finished and 1 running subagent) | all 6 from the meta files; activity only for the running one |
| S7 | `/clear` while a subagent runs (the link's new id) | the new conversation starts with no children; the old ones are not shown under it |
| S8 | A resumed conversation (`resumed-after-kill.jsonl`) | earlier unfinished subagents shown as Lost, folded; none as Working |
| S9 | Compaction during a subagent (`compact_boundary`) | nothing changes |
| S10 | A worktree-isolated subagent (`worktreePath`, `worktreeBranch` in the meta) | its branch shown |
| S11 | The plugin's SDK transcripts in the same folder (`plugin-sdk-noise.jsonl`, `agent-<hex>.jsonl` at project level) | never a child: children come only from the linked session's own `subagents/` folder |
| S12 | A meta file half written (the `.tmp` before its rename), or not JSON | ignored until the rename; a bad file is Unknown, never a guess |
| S13 | A lead tool call waiting on permission (`permission-denied.jsonl`) with the pid file's `waitingFor` | `tool.waiting = "permission prompt"` only while the terminal says Needs you |
| S14 | 200 subagents | 64 in detail, the rest folded into counts |
| S15 | A `TodoWrite` with 3 of 7 completed, or `TaskCreate` × 7 and `TaskUpdate` completed × 3 | `plan` 3 of 7; none when there is no todo or task record |

**Mutants:** the meta file ignored (S6 fails); the notification ignored (S1 relies on the meta only); a process end not marking Lost; children kept across `/clear`; the project folder's `agent-*.jsonl` taken as children (S11); the `.tmp` read; no folding; Needs-you raised by `waitingFor`.

**Gate:** A4. **Commit:** `feat(supervisor): the Spy model: subagents and the lead's tool, from meta files and transcripts`.

**As built (2026-11-26):** `agents/claude/spy.rs`, the matrix in `tests/claude_spy.rs` (S1-S15, plus a moved transcript followed, and D4/E9: nothing but names, first lines and descriptions is sent). S8's rule: a child not finished whose last write (file time or record time) is before this process's start is Lost. A failure wins over a finish (a meta's `finished` doesn't say how); a notification status Kaava doesn't know is Unknown. Children are listed as a tree (each after its parent), the oldest finished folded past 64; working ones are never folded. S6, S7, S11 and S12 run on scratch folders through the watch's `Reader` (no thread).

### Task 4: The Spy's watch and the `spy` messages

**Files:** create `crates/kaava-supervisor/src/agents/claude/spy_watch.rs`; modify `session.rs`, `server.rs`, `crates/kaava-ipc/src/messages.rs` (`FEATURE_SPY`, `WatchSpy`, `Spy`, `SpyDetail`), fixtures and contract tests; `tests/claude_spy_e2e.rs`.

**Built:**
- For each linked live Claude session: one `DirWatch` (the existing `dir_watch.rs`) on the transcript's folder, and one on `<id>/subagents/` once it exists (the folder watch sees it appear; a folder not there yet is looked at when the lead's first `Agent` call is read). A notification re-reads only this session's files whose size or write time changed. The plugin's churn in the same folder costs one size check per notification, which A1 measures with the noise stand-in. (If A1 fails on that cost, Task 4 switches to Task 10's `fs_watch.rs`, which names the file and drops the rest unread.)
- Debounce 100 ms after a notification, then read; send at most one `Spy` per 250 ms per session (`signals`' coalescing, reused).
- Follow the link: a new conversation id (Task 10's history) moves the watch to the new transcript; a moved transcript (worktree exit) is found by id (Task 10's `locate.rs`).
- On the process's end: one last read, Lost for every unfinished child, the watches stopped.

**Steps:** failing e2e tests with the fake Claude: S1, S4, a `/clear` (S7), a worktree exit while watched; A2 (no read in 60 s idle); A3's latency. Mutants: every file re-read on each notification (the read counter); no coalescing (a message count); the watch not moved on `/clear`; watches left running after the session ends.

**Gate:** A2, A3, A5. **Commit:** `feat(supervisor): watch linked sessions' transcripts and send the Spy, read-only`.

**As built (2026-11-26):** `agents/claude/spy_watch.rs` (`Reader`, `SpyWatch`, `SpyHub`), `kaava-ipc/src/spy.rs` (the types, `FEATURE_SPY`), the arms in `messages.rs` in their own block, fixture entries `watch_spy`, `spy_detail` (client) and `spy`, `spy_empty`, `spy_detail` (server). **One recursive notification on the project folder** (`DirWatch::start_tree`, `FILE_NOTIFY_CHANGE_SIZE` added for appends), never one inside the conversation's `<id>/`: the first build watched `<id>/subagents/` itself, and the fake Claude's worktree exit then failed to move `<id>/` ("Access is denied"), exactly the A5 failure; the e2e and a mutant now hold it. While a project folder doesn't exist yet, `projects/` is watched for new folders only (`start_folders`). The pid-file watch tells the Spy what a tab waits for (`PidWatch::on_status`). Watches are dropped outside the Spy's lock (a watch's thread takes it to notify). Only a tab with nothing to watch (no `projects/` at all) is looked at, every 2 s; nothing else is timed. The e2e (`tests/claude_spy_e2e.rs`, in-process, the fake Claude) runs S1, S4, S7, a worktree's exit, A2 (4 s idle: 0 reads, 0 messages), A3 (printed) and the coalescing, then A5's tree check; A3 measured about 55 ms from the typed command to the `spy` message (debug build, one sample). `server_e2e`'s fixture test exercises `watch_spy` and `spy_detail`. The `features` lists in `server.rs`'s tests gained `"spy"` (the list is the one thing every new feature changes).

### Task 5: The rail shows the Spy

**Files:** modify `apps/desktop/src/protocol.ts`, `main.ts`, `state/store.ts` (`ChildAgent` gains `state`, `detail`, `tools`, `since`, `depth`; `spyOf` per session), `ui/Rail.tsx`, `ui/shell.css`; create `ui/SpyDetail.tsx` (lazy chunk); tests `Rail.test.tsx`, `spy.test.ts`.

**Built:**
- Under each terminal's card, its children, in launch order, each a row: the state glyph and word (DESIGN §7), the name, the last tool ("Editing `src/reader/progress.ts`", "Running `cargo test`"), "14 tool calls", "since 14:02". Nested children indent one step. Finished ones fold after the third into "3 done" (an expander). Lost ones fold into "2 lost when the session ended".
- **The terminal's card** gains one line: its own tool now ("Running `pnpm test`", "Waiting: permission prompt") and "Subagents 2 of 3 done" when it has any. This is the honest form of the mockup's progress bar: a count, not a bar.
- A child row's click opens **SpyDetail**: a small popover with its last 8 tool calls, its type, model, branch and times. It never covers the terminal while that terminal's session needs input (Needs you): it opens over the rail only.
- The rail's muted note ("Subagents and teammates appear here once…") goes.
- Every update is batched into the status model's 4 updates/s per project (K5). No live clock (D3).

**Steps:** failing tests: rows per state with glyph and word; folding; nesting; the card's line; no element re-rendered for a child that didn't change (a render counter); the popover's placement rule. Mutants: a percentage rendered; a live timer created (a fake-timer test); every child re-rendered per message; the popover over the terminal.

**Gate:** K2, K5, K6, K7 (main bundle and the lazy chunk). **Commit:** `feat(desktop): subagents under their terminal in the rail, live, read-only`.

**As built (2026-11-26):** `src/spy.ts` (parse, words, merge), `store.ts` (`ChildAgent` gains `state`, `detail`, `tools`, `since`, `depth` and the detail's facts; `spy` per session; `spyDetail`), `main.ts` (its own block: `watch_spy`, the messages taken at most 4 times a second in all, an unchanged child keeping its object), `ui/Rail.tsx` (rows as class components that skip an unchanged child; `N done` and `N lost when the session ended` folds; the card's line), `ui/SpyDetail.tsx` and `ui/spy.css` (a chunk of their own, loaded on the first open). A row's click shows its terminal **and** opens the detail (the rail test's "a child shows its terminal" kept); the detail sits inside the rail's box, whatever the terminal's state. Tests: `spy.test.ts`, `ui/RailSpy.test.tsx`. The rail test's assertion of the old note was turned into its absence; `protocol.test.ts`'s list of tags gained `spy` and `spy_detail`.


**A1 follow-up (2026-11-26):** the measuring round found A1 failing on the `spy` case (supervisor 2.96 → 3.77, +0.81 against +0.3; UI 4.62 → 6.00, +1.38 against +0.2). The causes, from the code: each of the 8 sessions held its own recursive change notification on the same project folder, so every write there (every stand-in's lead and subagent files, and the plugin noise) woke all 8; each session read up to 4 times a second, statting its files and listing its folder each time; and a message went whenever anything changed, tool counts every second. In the UI the rail read the whole `children` and `spy` maps, so every flush rendered every card, and an unchanged child list was a new array. The fix: **one watch per project folder** for all its sessions, on `repo::fs_watch` (`ReadDirectoryChangesW`, which names the file: the plan's own fallback above), its filter keeping only the tracked conversations' own files, so the plugin's never wake anything; **a read of only what changed** (a lead write reads the lead, a subagent's the subagents' folder), paced by what changed (a child's calls once a second); **a state change sent at once, counts and calls at most once a second per session** (`significant`, `MINOR_EVERY`); in the UI, **each card subscribes to its own computed entries** and an unchanged list keeps its array. Tests that fail on the old behaviour: `tests/claude_spy_load.rs` (three sessions, two subagents each writing every 100 ms, noise all the while: one watch, no read or message from the noise, at most one message a second per session, a finish within 800 ms) and the rail's per-card render count. Also fixed on the way: an ended session's last state is sent at once (held back for pacing, it was lost with its entry; the e2e caught it), and `main.ts` writes `children` and `spy` in one `batch` (a card read both and rendered twice). **Smoke run** (not the gate; release bins, the supervisor alone with a `watch_spy` client, the 8 `claude-transcripts` stand-ins in one folder, 60 s windows): supervisor 0.50 / 0.30 % of a core with nothing linked, 0.47 / 0.47 % on 46188b9, 0.62 / 0.40 / 0.69 / 0.50 % with this fix; 0.5 messages a second per session in both builds. So under this load the Spy's own supervisor cost is about 0.1-0.2 points, before and after, within the noise. A1 measured +0.81 against the pre-Spy, pre-status-bar baseline with the UI attached and the flood running: part of that is not the Spy's (the case's sessions run in the profile folder, which the status bar watches when it is shown). Splitting it needs the same case with the Spy off (`KAAVA_CLAUDE_CONFIG_DIR` an empty folder).
### Task 6: Peek and the preview grid

**Files:** create `crates/kaava-supervisor/src/peek.rs` (rows and runs from the engine's grid), modify `session.rs`, `server.rs`, `messages.rs` (`FEATURE_PEEK`), fixtures; create `apps/desktop/src/ui/Peek.tsx` (lazy chunk), modify `ui/TerminalStrip.tsx`/tab row (hover), `ui/Rail.tsx` (a Peek button), `main.ts`.

**Built:**
- **Supervisor:** under the session lock, copy the visible grid's cells (30 × 120 is about 3 600 cells); outside it, group them into rows of text with style runs (D5). One timer per open Peek, armed only while the session's output counter moved since the last frame; at most `fps` a second; nothing armed when quiet. A held heavy session still peeks: the engine parses every byte whether a client streams it or not.
- **Desktop:** Peek as DESIGN §6: 420 × 264, a header (the terminal's chip, name, state word and Spy line), the screen as an 11.5 px mono "dark island" in the terminal palette's colours, a footer with **Open** (Enter) and "Live, 4 fps max". Opens on a 400 ms hover of a tab, Space on a focused tab or card, or the card's Peek button (D6). It takes no keyboard focus from the terminal on hover; Esc closes it.
- **The preview grid** (DESIGN §6, off by default): the Previews button in the tab row; up to 3 tiles at 2 fps, Needs-you first; stopped when hidden, minimized or scrolled away.
- **Never over a session that needs input:** a Peek or grid tile that would cover the shown terminal while it says Needs you opens beside it instead, or not at all.

**Steps:** failing tests: rows equal the engine's screen for the snapshot fixtures (a differential against `kaava-engine-dump`'s text); runs for SGR colours, bold and inverse; the alternate screen; no frame while the output counter is still; ≤ 4 a second under a flood; PeekStop disarms the timer; the 5th Peek refused. UI: the hover delay; Esc; the grid's order and its stop when hidden. Mutants: the frame built under the lock (a lock-time test); a frame sent with no change; the timer left armed after stop; the grid drawing while minimized.

**Gate:** A8, A9, K2, K7. **Commit:** `feat: Peek and the preview grid, from the supervisor's engine, at most 4 fps and only while open`.

**As built (2026-11-26):**
- **The picture is the timeline's frame** (`timeline/frame.rs`, merged first): `Grid::copy` under the session lock, `Frame::build` off it, then `peek::screen` makes it the wire's `PeekScreen` (`kaava-ipc/src/peek.rs`). The protocol differs from the sketch above in shape only: `peek { session_id, screen: { cols, rows, alt?, cursor?: [col, row], styles: [[fg, bg, attrs]], lines: [[[col, cells, style, text]]] } }`, a style table as the codec has (a colour `null`, 0-255 or `"#rrggbb"`; the flag bits are the codec's, a test holds them equal). A stored timeline frame is sent and drawn the same way.
- **Supervisor:** `peek.rs` (`Book`: pure, clock given; `Sink`), `session.rs` (`PeekTimers`: one thread, started at the first deadline; a session holds the timer only while peeked, so its output costs Peek one `None` check otherwise; with nothing armed the thread waits on a condvar with no timeout). A deadline is armed only by output (`sent_at + 1/fps`, or now); a frame whose session shows nothing new is not sent; the first frame goes at `peek_start`. At most 4 peeks per connection, fps 1-4 (an `error` otherwise); a connection's peeks go when it closes. A newer frame replaces one still queued toward the client (`Backlog::send_replacing`), so a slow reader holds one per peek. Counters: `peek_frames()`, `peeks()` (open, armed).
- **Desktop:** `peek.ts` (main bundle: parser, `PeekHub` — each surface `want`s a session at an fps, the hub asks for the fastest, at most 4, nothing while the page is hidden or the welcome lacks `peek`, and drops a frame that comes after a stop; `PeekUi` — the open Peek, Esc and outside presses listened to only while one is open, the grid's projects remembered under `kaava.previews`; `peekPlace`; `bindTabPeek` — 400 ms hover, Space, a press on the tab closes). `ui/PeekLayer.tsx` (main bundle: the card's Peek button, Space on a card, the tab row's **Previews**, and the two layers that load the chunk on first use). `ui/Peek.tsx`, `ui/PeekScreen.ts`, `ui/peek.css` (the chunk: the popover, the grid, the renderer). The renderer draws DOM, a div per row and a span per run at its column (`ch`), text as text, only changed rows rebuilt, the palette from the terminals' xterm.js theme (bold in the bright colour, as xterm.js); it scales the screen to fit (never up, never under 0.45) and keeps the bottom rows. The grid is a row under the stage (`.work`'s fourth row), up to 3 tiles at 2 fps, Needs you first, the shown and split terminals left out; a tile out of view (IntersectionObserver) asks for nothing.
- **Never over a terminal that needs you:** `peekPlace` moves the Peek beside the shown terminal's box (left, then right) when it would cover it while any terminal on screen needs you, or does not open it (and asks for nothing).
- **Tests:** `peek.rs` (Book, the differential: each VT fixture's screen is its frame and its rows the dump's; `peek_screens.json` must be what the engine makes now, `KAAVA_WRITE_FIXTURES=1` rewrites it), `session.rs` (no peek: nothing armed, no thread; paced on output; built and sent with the lock free; stop and forget; the alternate screen; the limits; the real thread under steady output, then quiet after stop), `backlog.rs` (the replacement), `tests/peek_e2e.rs` (a real shell, unattached: the marker shows, 8 frames in 2 s of a 2 MiB/s flood, none after stop, gone with the connection, fps 5 refused), `kaava-ipc/tests/peek_contract.rs` (fixtures both ways, the colour's boundaries); desktop `peek.test.ts`, `ui/PeekScreen.test.ts` (draws each fixture as the dump's rows), `ui/Peek.test.tsx` (the popover, no focus taken, never over Needs you, nothing loaded, asked, timed or listened to while closed, the grid's order and its stop while minimized, the card's button and Space).
- **K7** (vite build, against d7b18cf): main JS 174.71 → 176.92 KB gzip (+2.2), main CSS 48.98 → 49.23 KB; the Peek chunk 2.79 KB gzip JS + 0.68 KB gzip CSS (1.93 KB raw).
- **For the timeline (stored frames):** `peek::screen(&timeline::frame::open(...)?)` on the supervisor; on the desktop `isScreen` (peek.ts) to check it, then `ScreenView` (ui/Peek.tsx, which adds peek.css) or `drawScreen(host, screen, paletteOf(theme))` (ui/PeekScreen.ts). A chunk that uses `drawScreen` without `ScreenView` adds the styles through the same helper as Peek: `import css from './peek.css?inline'` and `adoptCss('peek', css)` (ui/adopt-css.ts). A plain `import './peek.css'` in a lazy chunk is dropped from the built app (the `kaava:no-preload` plugin), and `lazy-css.lint.test.ts` fails on it.
- **A9's client:** `kaava-echo-bench --scenario flood --peek` opens a Peek at 4 fps on each flood tab on the bench's own connection. Not run here (the measuring round's).
- **Not done here:** the `peek` case of `ui-perf.ps1` (A8's UI half, the measuring round's); a tile's "paused" and "ended" states beyond the footer's "Ended"; the palette's "Live preview grid" entry (no palette yet).

### Task 7: Teammates (after H2)

**Waits for** one recorded agent-team run (H2): Claude Code with agent teams on, in a scratch folder, recorded the way the Claude research recorded its runs, with the files under `teams/` and `tasks/` and each teammate's transcript captured, cleaned and committed as fixtures with their Claude Code version. Agent teams are enabled by the user's own setting or environment; Kaava never sets either (the hard rules).

**What the docs say** ([agent teams](https://code.claude.com/docs/en/agent-teams), accessed 2026-11-25): the team is `session-<first 8 of the id>`; `teams/<team>/config.json` holds a `members` array (name, agent id, agent type; the lead is `team-lead`) and is **deleted when the session ends**; `tasks/<team>/` persists; tasks are pending, in progress or completed, with owners and dependencies (blocked until they finish); mailboxes are `teams/<team>/inboxes/<name>.json`; "task status can lag"; one team per session, no nesting; `/resume` doesn't restore in-process teammates. The task files' JSON layout is not documented, which is why the recording comes first.

**Built (sketch; finalised from the recording):** read `teams/<team>/config.json`'s members and `tasks/<team>/` read-only through `fs_watch` or `dir_watch`; each teammate a `Child { kind: teammate }` under the lead's terminal, with its name, state and its current task; `plan` from the team's task list ("Tasks 3 of 7 done"), which is the honest source the mockup's "2 tasks completed · 2 in progress" needs. Teammates shown in their own terminal (split-pane mode) are linked to that tab by their pid file if Kaava started it, else listed as "in another terminal".

**Gate:** A4 extended (T1–T8 from the recording), A5. **Commit:** `feat: agent-team teammates and their task list in the rail, read-only`.

### Task 8: Shell integration marks (optional)

Windows Terminal reads OSC 133 (FinalTerm) prompt and command marks when a user's prompt emits them, and VS Code's OSC 633 adds the command line. `vt.rs` reads neither today.

**Built:** the scanner keeps, per session, the last `133;C` (command started) and `133;D;<exit>` (finished), and the command line from `633;E`, or else the screen text between `133;B` and `133;C` read from the engine. These feed Task 11's checks for shell tabs. **Kaava never injects them** into a prompt or a profile; a shell that emits none gives no build or test facts, and the status bar says so ("shell tabs report runs only with shell integration").

**Steps:** failing tests with recorded byte streams of a PowerShell prompt that emits WT's documented 133 sequences (synthetic, written from WT's documentation), split across chunks; a `D` without `C`; an exit code missing. Mutants: the exit taken from the wrong mark; marks in an OSC string inside another sequence.

**Gate:** K8 (signals cost) unchanged; E14. **Commit:** `feat(supervisor): read shell-integration command marks (OSC 133/633) when a shell sends them`.

### Task 9: The filtered file watcher

**Files:** create `crates/kaava-supervisor/src/repo/fs_watch.rs`.

**Built:** `ReadDirectoryChangesW` with overlapped I/O, recursive, a 64 KB buffer per watch; one thread for up to 63 watches (`WaitForMultipleObjects`). Each event's relative path is checked against the watch's filter *before* anything wakes: the git dir's paths are classified (`HEAD`, `index`, `refs/…`, `packed-refs`, `MERGE_HEAD`, `CHERRY_PICK_HEAD`, `REVERT_HEAD`, `rebase-merge/`, `rebase-apply/`, `FETCH_HEAD`); everything else in `.git\` is dropped; worktree paths under ignored heavy folders are dropped. The ignored set is a built-in list (`node_modules`, `target`, `dist`, `build`, `.next`, `.venv`, `__pycache__`) plus the repo's own top-level folders that `git check-ignore --stdin` names once when the watch starts (one read-only spawn; added to `git.rs`'s allow-list). An overflow (0 bytes back) means "everything changed": one full status (R9).

**Steps:** failing tests in a scratch folder: a write under `target\` wakes nothing (counter); a write in `src\` wakes once; `MERGE_HEAD` created is classified; the overflow with a 1 KB buffer; 63 watches on one thread; a watch stopped closes its handle. Mutants: the filter after the wake; overflow ignored; the `.git` interior not dropped.

**Gate:** R9; R2's filter counter. **Commit:** `feat(supervisor): a filtered recursive file watcher (ReadDirectoryChangesW)`.

**As built (2026-11-26):** `src/repo/fs_watch.rs`, about 330 lines on `windows-sys` (no new crate). A
pool of threads, each waiting on its control event and up to 63 watches; the folder opened with
every share flag and closed before `remove` returns; the filter gets the event's relative path
(`\`-separated, decoded into a reused buffer) and returns bits or 0; `on_change` gets one union per
completed read; each thread takes at most 100 reads a second (a build's writes come in batches:
0.31 % of a core for 1 490 dropped events a second, 1.6 % unpaced). 0 bytes and
`ERROR_NOTIFY_ENUM_DIR` are `OVERFLOW`; a folder gone or a read that
cannot be re-armed is `GONE`, once. Counters: events seen, kept, wakes, overflows. Tests (10): a
build under `target\` (300 writes) reaches the filter and wakes nothing; one write in `src\` wakes
it within 2 s and then never again; relative paths; the overflow of a 256-byte buffer; 63 watches on
one thread, the 64th starts a second; a removed watch's handle closed (an exclusive open of the
folder fails while the watch exists and succeeds after `remove`); renames and deletes never blocked;
a folder deleted is `GONE`; a missing folder refused. Mutants killed: the filter after the wake
(every event kept), the overflow ignored.

### Task 10: The repo watcher and the `repo` messages

**Depends on** Phase 1 Task 12 (`git.rs`) being merged, and Task 9.

**Files:** create `crates/kaava-supervisor/src/repo/mod.rs`, `repo/watch.rs`, `repo/state_files.rs`; modify `git.rs` (allow `status --porcelain=v2 --branch`, `check-ignore --stdin`; refuse `fetch`, `pull`), `server.rs`, `messages.rs` (`FEATURE_REPO`, `WatchRepo`, `UnwatchRepo`, `Repo`), fixtures; `tests/repo_watch.rs`.

**Built** (RS §7, step by step):
1. **Where:** `rev-parse --show-toplevel --absolute-git-dir --git-common-dir` once per folder, cached. A folder outside a repo gets `repo: null` and no watch.
2. **Conflict and operations, no spawn:** the state files read directly in the worktree's git dir (`.git\` or `.git\worktrees\<id>\`).
3. **Branch, ahead/behind and dirty:** one `status --porcelain=v2 --branch` through `git.rs` (`--no-optional-locks`, `gc.auto=0`, `maintenance.auto=false`, a null stdin, the real `git.exe`). `# branch.ab` gives ahead/behind when there is an upstream; Claude's `worktree-<name>` branches have none, and the bar says "no upstream" (a base comparison is the Review Packet's, later). `FETCH_HEAD`'s time is "as of".
4. **When:** after a change notice, debounced 400 ms; at most one status in flight per worktree and two across the app. A Spy event of an `Edit` or `Write` in that worktree also asks for one (RS §7, item 4).
5. **The safety poll:** 60 s for the shown tab's worktree, 5 min for the others, none while minimized; skipped with no spawn when `HEAD`'s and `index`'s times and the watcher's dirty flag haven't changed. Idle priority.
6. **Sharing:** one watch per worktree whatever the number of tabs or clients; stopped 30 s after its last watcher leaves.

**Steps:** failing tests against scratch repos: each `op`; dirty counts for staged, modified, untracked and conflicted; ahead/behind with an upstream; "no upstream"; a linked worktree's own git dir; the debounce (10 writes in 100 ms → one status); the in-flight caps; the poll skipped when nothing changed (spawn counter 0); minimized → no poll; `index.lock` never created by Kaava during a status (watched by a second watcher). Mutants: `--no-optional-locks` dropped (R4 and S1 fail); the poll not skipped; status run on the project-switch path; `fetch` allowed.

**Gate:** R1, R3, R4, R5, R6, R7, R10. **Commit:** `feat(supervisor): repo state per worktree, event-driven, read-only`.

**As built (2026-11-26):**
- `src/repo/mod.rs` (the filters, `status --porcelain=v2 --branch` parsed, the state files, where
  a folder's repository is), `src/repo/watch.rs` (the hub), `src/bin/kaava-repo-watch.rs` (the hub
  alone, for the harness: Task 0b). `git.rs` gains `Call::Where` (`rev-parse --path-format=absolute
  --show-toplevel --git-dir --git-common-dir`) and `Call::CheckIgnore` (`check-ignore --stdin -z`,
  the only call with a stdin; its exit 1 is "none ignored"), a spawn counter, and a table test that
  every call's subcommand is in `SUBCOMMANDS` and none names `fetch`, `pull`, `gc`, `stash`,
  `config` or another writer (R6). `Call` is a closed enum, so nothing else can be asked for.
- **Protocol** (`crates/kaava-ipc/src/repo.rs`, its own fixture file `fixtures/repo_msgs.json` and
  `tests/repo_contract.rs`, so the shared fixture files' counts are untouched): `watch_repo`,
  `unwatch_repo`, `repo_view { shown?, minimized? }` (one message for "which folder is shown" and
  "the window is minimized", in place of a fourth message), `repo { path, repo | null }`. The state
  adds `dirty.changed` (paths listed: a file staged and modified is one, the bar's "3 changed") and
  `op: am` (`rebase-apply/applying`) to the plan's shape; `checks` is defined (Task 11's) and never
  sent yet.
- **Watches:** a main checkout is one recursive watch (its `.git` classified in it); a linked
  worktree two (its folder, and the common git folder filtered to its own `worktrees\<id>\` and the
  shared refs). Dropped before any wake: `objects\`, `logs\`, locks, hooks, `lfs\`, other worktrees'
  folders, `node_modules`, `target`, `.next`, `.venv`, `__pycache__` at any depth, the top-level
  folders `check-ignore` names, and `.claude\worktrees\*\` inside a main checkout. **Deviation:**
  `dist` and `build` are not in the any-depth list: they are dropped only where the repository
  ignores them (a tracked `build\` is common, and its edits must not be lost).
- **When:** debounce 400 ms after the last event (100 ms for a state file), 1 s after the first at
  most, 500 ms between the starts of two statuses of one worktree; at most one git run per worktree
  and two in all (resolves included); the safety poll at 60 s for a shown folder and 5 min for the
  others, a file-time compare that spawns nothing unless `HEAD` or `index` moved; nothing for a
  minimized client (its changes kept, caught up when shown); a worktree's watch stops 30 s after
  its last watcher leaves. A `repo` message only when something but `checked_at` changed. `watch`
  never runs git: a known folder is answered from the cache, an unknown one queued.
- **The edit storm** (the coordinator's decision on B3, 2026-11-26): a storm is app-wide, more than
  4 status triggers within 2 s across worktrees (a trigger is a worktree's change notice at least
  500 ms after its last one, so one worktree alone, at most 4 a window, never starts one, and
  neither does an edit-commit cycle: B4's single worktree changes faster than each of B3's five,
  so a per-worktree rule could not tell them apart); it ends after 2 s with no trigger. In a storm
  the shown folder's worktree gets a status every 2 s, each other busy one every 2 s × their number;
  a state file's change (a conflict) is never held. Every wait in the watcher is bounded (5 s).
- **B3's CPU fix** (2026-11-26, branch `b3-watch-cpu`): the watcher's CPU in B3 is almost all
  `CreateProcess` in the parent's kernel: about 16 M cycles a spawn, and about 1 spawn in 50 takes
  1.2 G cycles (250 ms) instead, for `git.exe` and for `hostname.exe` alike (a probe of 600
  spawns). 67 spawns a run then cost about 0.3 s plus 1-2 of those 250 ms spikes: the runs'
  spread (0.36-1.75 % over eight runs) is how many spikes each drew, not something that
  accumulates (in time order last night's four were 1.27, 1.55, 0.94, 1.75). Two cuts:
  - **Fewer spawns in a storm:** each worktree's storm gap doubles while its statuses come back
    unchanged, up to 4× (the shown one 2, 4, 8 s; each other one 8, 16, 32 s with four busy); a
    status that changed something, the storm's end or the worktree becoming the shown one resets
    it. Outside a storm nothing changed (B4's single worktree never starts one). The test's storm:
    39 statuses in 4 s before, 14 after.
  - **The build never queued:** the root is watched as a tree (`repo::tree`): its own entries,
    each top-level folder that can matter whole, `.git` whole, `.claude` without its `worktrees`.
    `target\`, `node_modules\`, ignored top-level folders and Claude Code's worktrees inside a
    main checkout (B3's build runs in one) are never queued: 400 writes there, 0 events (804
    before). A top-level folder made or renamed later is listed again before the status its
    change runs. Past 64 top-level folders, one recursive watch as before.
- `?` lines for Claude Code's worktrees are left out where the user said no to the ignore rule
  (`worktree::hides`, through `SessionManager::worktrees_unignored`).
- **The Spy's hint** (wired after the Spy merged, 2026-11-26): the Spy's reader collects the files
  the lead's and the children's `Write`, `Edit`, `MultiEdit` and `NotebookEdit` calls name
  (`spy_watch::edited`; a path capped at 80 characters keeps its folder, which is what counts), and
  its thread hands them, outside its lock, to the hook the server sets
  (`SessionManager::spy_on_edit`): `RepoHub::touched`, a change notice for the watched worktree the
  file is in. Tests: `edit_calls_name_their_files` (the edit tools only, the cap's `…` dropped) and
  `an_edit_call_asks_for_a_status_of_its_worktree` (a status with no file event; nothing for a file
  outside, or in a sibling folder that only starts with the root's name). The few lines in
  `server.rs` that join the two have no test of their own.
- **Tests:** `repo::tests` (9: the filters, the status parser, the state files, the place),
  `repo::watch::tests` (11, a stand-in git and real file events: the first watch, outside a
  repository, R7's cache with git hanging, ten writes one status, dropped paths run nothing and
  `MERGE_HEAD` runs one within 1 s, two in flight at most, the poll spawns nothing, minimized runs
  nothing and catches up within 1 s, one watch shared and stopped after the linger, hides, refusals),
  `tests/repo_watch.rs` (5, a real supervisor and real git: every fact of the bar as a repository
  moves through untracked, staged, committed, ahead of an upstream, a conflicted merge and its abort;
  a linked worktree's own state; null outside a repository and nothing for a client that never asks;
  every fixture message understood; and N1/N2: five rounds of stale stat info and a real edit while
  watched, `index.lock` never seen and `.git`, the index's bytes included, unchanged).
- **Mutants killed:** the `.git` interior not dropped; heavy folders not dropped; no debounce; no
  in-flight cap; the poll never skipped; a minimized client still run; git on the watch path; hides
  ignored; a status that runs `fetch`; `--no-optional-locks` and `GIT_OPTIONAL_LOCKS` both dropped
  (the e2e test sees the index rewritten).

### Task 11: Build and test facts

**Files:** create `crates/kaava-supervisor/src/agents/claude/checks.rs` (from the Spy's events), `src/checks.rs` (the runner table and summary parsers, agent-neutral); modify `repo/watch.rs` (joins checks to worktrees, marks them stale), `tests/checks.rs`.

**Built:**
- **Classifier.** A shell tool call's command (`Bash` or `PowerShell`, as Claude names them here) is split on `&&`, `;`, `|` and `if ($?) { … }`; any part that matches the runner table is the check. Table: `cargo test|nextest|build|check|clippy`, `pnpm|npm|yarn|bun [run] test|build`, `vitest`, `jest`, `pytest`, `go test|build`, `dotnet test|build`, `tsc`. Anything else is never a check (R8).
- **Result.** Running from the `tool_use` until its result; then passed or failed from what Task 1 found (`is_error`, an exit code field, or an "Exit code N" line). If none of these exists, the check says "finished", never "passed".
- **Counts** only where the runner prints its own summary, parsed from the result's tail (and from the spilled `tool-results\` file when the output was too long, read-only): cargo's `test result: ok. N passed; M failed` summed over crates; vitest's `Tests  N passed | M failed (T)`; jest's `Tests: M failed, N passed, T total`; pytest's `N passed, M failed in`; dotnet's `Passed!  - Failed: M, Passed: N`. No summary: no counts.
- **Which worktree:** the record's own `cwd` field, matched to a watched worktree.
- **Stale:** a watched worktree's change notice after the run's end marks its checks `stale`; the bar dims them and says "before the latest changes".
- Shell tabs: Task 8's marks feed the same classifier, when present.

**Steps:** failing tests: every runner's pass and fail fixture (synthetic summaries written from each runner's documented output); a chained PowerShell line; `echo cargo test` not a check (the classifier reads commands, not words in strings: a quoted argument never matches); `git commit -m "fix tests"` not a check; no exit information → "finished"; stale after a write; two tabs in one worktree (the latest run wins). Mutants: the first token only (chains missed); a missing exit read as passed; counts guessed from line counts; stale never set.

**Gate:** R8. **Commit:** `feat: build and test state from runs the tabs made, never from running anything`.

**As built (2026-11-26):**
- **Files:** `src/checks/mod.rs` (agent-neutral: the classifier and the outcome), `checks/summary.rs` (the runners' summary lines), `checks/book.rs` (the runs seen, per worktree, in memory); `agents/claude/checks.rs` (a transcript's shell calls and results, fed by the tailer's own parse: `Batch::checks`, no read of its own but a spilled output's tail). The Spy's reader hands the runs on (`SpyWatch::on_checks`, lead and children) to the book, which `SessionManager::checks()` holds. Tests: `tests/checks.rs` (15), one in `repo::watch::tests`, one more step in `tests/review_marks.rs`, `apps/desktop/src/state/buildmap-checks.test.ts` (4). Fixture: `bash-checks.jsonl` (synthetic, in the fixtures' README).
- **The runner table, as built.** *Tests:* `cargo test|t`, `cargo nextest run`, `npm test|t` and `npm run test…`, `pnpm|yarn|bun test` and `… run test…` or a bare `test:*` script, `vitest`, `jest`, `pytest` (also `python|py -m pytest`, `uv|poetry|pipenv run`), `go test`, `dotnet test`, `make test`. *Build:* `cargo build|b|check|c|clippy`, the `build*`, `lint*` and `typecheck` scripts of npm, pnpm, yarn and bun, `bun build`, `tsc`, `go build`, `dotnet build`, `make` with no target or `all`, `build` (and `clean` with them). Wrappers: `npx`, `pnpx`, `bunx`, `npm exec|x`, `pnpm exec|dlx`, `env`, `time`, a `NAME=value` prefix, PowerShell's `&`, a full path to the program (`.exe`, `.cmd`). Any other program, subcommand or `make` target is not a check (`cargo run`, `cargo fmt`, `pnpm install`, `pnpm dev`, `make clean`, `go vet`, `bash -c "…"`).
- **The command's parts:** split on `&&`, `||`, `;`, `|`, new lines and blocks; quotes group a word and make it an argument, never a runner; `2>&1` is a word; POSIX and PowerShell line continuations keep one command. PowerShell's `if ($?) {` and `if ($LASTEXITCODE -eq 0) {` are `&&`; another block's head (`if (…)`, `foreach`) leaves what follows unknown. Two parts of one kind in one call are one check, named by the last.
- **Deviation: the exit is a part's only where the chain makes it so.** No exit code field exists (Task 1): a success is `is_error: false`, a failure `is_error: true` with an `Exit code N` first line, and anything else (interrupted, timed out, an error result without that line) is unknown. A success passes a part only if nothing but `&&` follows it; a failure is the last part's only after `;`, or after nothing but setup (`cd`, `Set-Location`, `pushd`, an environment variable) chained with `&&`. So `cargo test | tail` or `cargo build && cargo test` that failed say nothing from their exit; the summary decides. The state: failed if the exit (where it is the part's) or a summary line says so; passed if one of them says so and neither says failed; else finished. A test run whose output says it didn't compile (`error: could not compile`, `error TS…`) failed. Never "passed" from a line count.
- **Counts,** summed over a run's summary lines: cargo's `test result:` (one per test binary), nextest's `Summary […] N tests run:`, vitest's `Tests  …(T)`, jest's `Tests: …, T total`, pytest's `… in 0.4s` (errors counted as failed), dotnet's `Passed!`/`Failed!` and .NET 10's `Test summary:`, bun's `N pass`/`N fail` only under its `Ran N tests`; go's `ok`/`FAIL` lines give a state, no counts. `total` only where every line printed one. ANSI colours stripped. Builds have no counts.
- **The spilled output** (`<persisted-output>`): `<conversation>\tool-results\<call id>.txt`, the path built from the transcript's own folder and the call's id (a plain name only), never the record's `persistedOutputPath`; its last 64 KiB, opened shared, closed at once. Else the content's last 64 KiB.
- **In the background** (`run_in_background`): running until the `<task-notification>` naming its call (`failed`: failed; `completed`, `killed`: finished, because "completed" is not a test verdict). A session's end finishes its runs still running.
- **Privacy:** the output is read in memory for its summary and dropped; a run keeps its kind, runner, state, counts, times, folder and the command's first line (80 characters, D4). Nothing is stored or logged; the fixture's markers in an output and a command's second line are checked absent.
- **Which worktree:** the record's `cwd`, else the tab's; its repository from the folder's `.git` (`GitFiles::find`, no spawn), so a worktree inside a main checkout (`.claude\worktrees\x`) keeps its own runs. A run in no repository is dropped.
- **The book and the bar:** 32 runs per worktree; `RepoState.checks` is the latest-started build and the latest-started test run, any tab's (two tabs in one worktree: the latest wins). A run's start or end sends the worktree's cached state again with it at once, no git (`RepoHub::checks_changed`). **Stale:** a worktree change notice (the watcher's worktree or overflow bits) 1 s or more after a run's end (the run's own last writes come sooner); a running check is never stale. A Spy edit hint alone doesn't mark it: a catch-up read's old edits would.
- **The review card:** `review()` gives the assembler each session's latest run of each runner in the worktree (`Book::latest`); the assembler keeps this session's, in the window, with `edits_after` (Task 3). The review's cache key gains the checks, so a run's end builds it again.
- **The Build Map** (the controller plan's MC10): a task's evidence gains its owner tab's own runs, in the status bar's words ("Tests 877 passed (before the latest changes)", "Build failed"), from `store.repos` (`state/buildmap-checks.ts`, one line in `buildmap.ts`'s card and one in `BuildMap.tsx`; the `BuildMap` chunk only). Never "verified".
- **Shell tabs:** not built (Task 8's marks are not built).
- **An existing assertion changed:** `review_marks.rs`'s end-to-end test said the review's `checks` were empty after the fake Claude's `tool Bash cargo test` and `result`; that held only while checks were never filled. It now asserts that one check: the session's `cargo test`, passed, no counts, no edit after it.
- **Found on the way:** a POSIX `\` line continuation split the command in two (the fixture's multi-line `cargo build` caught it); fixed, with PowerShell's backtick and CRLF.
- **Mutants (32, all killed; M8 only after a test was added):** quotes not grouping; the first part only; no exit read as passed; an error result with no exit line read as success; counts from `... ok` lines; stale never set; the grace boundary exclusive; a running check stale (survived until the test changed the worktree long after the start); the latest by arrival; a nested worktree's run given to the main checkout; a session's end leaving runs running; the spilled output not read; read from its start; a background run ended at its launch; the exit passing a part whatever follows; a failure given to a part not last; any part taken as setup; `if ($?)` not `&&`; the command kept whole (D4); a summary's failure ignored; `2>&1`'s `&` a separator; the tailer's hook off; the tab's folder not given; the hub never resending; a status without the book's checks; a change notice not told to the book; the review without the checks; its cache key without them; and in the desktop, another tab's runs counted, stale not said, one worktree's run said twice, the board without the evidence.

### Task 12: The status bar

**Files:** modify `apps/desktop/src/ui/StatusBar.tsx`, `state/store.ts` (`repoOf(folder)`), `main.ts`, `protocol.ts`, `ui/shell.css`; create `ui/RepoDetail.tsx` (lazy chunk); tests.

**Built** (the mockup's bar, honest): at the left, after the connection dot:
- **Branch** (a branch glyph and its name; "detached at `ab12cd3`"). Read-only: no ▾ branch switcher (question 6).
- **Sync:** "✓ in sync", "↑2 ↓1", "no upstream". Its title: "as of the last fetch, 14:02. Kaava never fetches."
- **Changes:** "3 changed" (nothing when clean). **Conflict** or **Rebasing** in the attention colour when `op` or `conflicted` says so. A conflict is a Needs-you item only when no agent is working in that worktree (RS §7, step 1).
- **Build** and **Tests:** a glyph and a word: "Tests 877 passed", "Tests 2 failed", "Build passed", "Tests running" (the static half glyph; no spinner), dimmed with "stale" when stale; absent when no run was seen.
- A click on any of them opens **RepoDetail** (a small popover): the folder, branch, upstream and fetch time, the dirty breakdown, the operation, and each check's command, tab, time and counts, with **Show tab**.
- The right side keeps the layout switcher. The status bar never changes height or width-steals from the terminal (fixed tracks; Kaava look risk 1).

**Steps:** failing tests: each state's words; stale dimming; no fact for a folder outside a repo; the shown tab switch changes the facts without a request (the cache); a long branch name truncated with its full name in the title. Mutants: a percentage or a fraction while running; a spinner animation (K11's lint); the bar's height changing.

**Gate:** R7, K2, K5, K7, K11. **Commit:** `feat(desktop): branch, sync, changes, conflicts, build and tests in the status bar`.

**As built (2026-11-26):**
- `src/repo.ts` (the messages, their parser, and `RepoWatch`: the folders to watch, sent as deltas),
  `ui/StatusBar.tsx` (`RepoFacts`, `repoFacts` and the words), `ui/RepoDetail.tsx` with
  `ui/repo-detail.css` (a chunk of their own, loaded on first open), `state/store.ts` (`repos`,
  `repoFolder`, `repoOf`), `ui/Popover.tsx` (`up`: above its trigger), and main.ts glue in one
  block (`syncRepos` after the tabs, the tab shown, a link's folder or the page's visibility change).
- **Deviation:** the UI watches the folders of every open tab (64 at most, the shown one first), not
  only the current project's: a project switch then always finds its facts in the supervisor's
  cache (R7), and an idle watch costs nothing (B2).
- The bar: branch (detached: "detached at ab12cd3"; truncated at 180 px with the full name in its
  title), sync ("✓ in sync", "↑2 ↓1", "no upstream", "upstream gone"; its title "As of the last
  fetch, 14:02. Kaava never fetches."), "3 changed", "Conflict" or the operation ("Rebasing"…) in
  the attention colour, Build and Tests with the status glyphs (running: the static half circle),
  dimmed with "stale". One button, its 24 px track, no motion; nothing outside a repository or while
  unknown. **Not built:** a conflict as a Needs-you item when no agent works there (needs the Spy).
- **Tests:** `repo.test.ts` (9: the fixture both ways, malformed states refused, the deltas, the
  view, D7's linked folder, the 64 cap, a supervisor without the feature), `ui/RepoFacts.test.tsx`
  (8), `repobar.test.ts` (4, the real main.ts with the fake socket). **Mutants killed (14 of 14):**
  a fraction or a percentage while running, stale never dimmed, a spinner class, the bar's height,
  an animation, watches re-sent on every sync, minimized not told, the start folder over the linked
  one, an unwatched folder's message kept, a malformed state parsed, no 64 cap, the bar following
  the first tab instead of the shown one, the bar shown outside a repository.
- **Bytes** (`tsc --noEmit` and `vite build`, against 0b4b474): main JS 175.40 → 178.13 KB gzip
  (**+2.73 KB**), main CSS 47.60 → 48.16 KB (**+0.56 KB**, +0.09 KB gzip); the RepoDetail chunk
  0.97 KB gzip JS and 0.34 KB gzip CSS, loaded on first open.
- Screenshots (headless Edge, the comparison bundle and the fake supervisor's repo scenario): the
  bar with ahead/behind and checks, a conflict, no upstream with tests running, failed and stale,
  detached and rebasing, outside a repository (nothing), RepoDetail open, light, and 800 px wide
  (the layout switcher stays whole).

### Task 13: Measure every gate, the docs and the hands-on list

**Steps:** A1–A10 and R1–R10 with Task 0's harness and Task 0b's fixtures, 4 rounds, the Task 0 bin alternated with the final; K2, K5, K6, K7, K11; the "As built" notes; `docs/ROADMAP.md`; DESIGN §6, §7c and §13 updated with what was built.

**The hands-on list for the user** (human checkpoint **H3**; a release build with the scratch identifier first; real Claude, the user's account):
1. A Claude tab that launches two background subagents: both appear under its chip within a second, with their names and last tools; "Subagents 0 of 2 done", then "2 of 2". Click one: its last tool calls.
2. Close the tab while a subagent runs: it shows Lost.
3. Hover a busy tab: Peek shows its screen, live; it closes when the pointer leaves; the terminal kept the keyboard.
4. The preview grid on, then the window minimized: Task Manager shows Kaava idle.
5. In a repo: edit a file, commit, start a merge with a conflict: the bar follows within 2 s, the conflict within 1 s. `git status` in a shell during all this never complains about `index.lock`.
6. Ask Claude to run the tests: "Tests running", then the result with its counts and "S01 · 14:02"; edit a file: "stale".
7. Ten projects open, nothing happening, 10 minutes: Kaava's CPU stays where it was.
8. The questions below, answered.

**Commit:** `docs: the Spy, Peek and the status bar as built, gates measured`.

**Measured in the final quiet round** (main `46188b9`, 2026-11-26; the full table is in `docs/plans/2026-11-25-phase1-persistence-recovery.md`, "The final quiet round"):
- **A1** (`spy`, 0b4b474-hw → head, 4 rounds): supervisor 2.96 → 3.77 (**+0.81**), UI 4.62 → 6.00 (**+1.38**): **FAIL**, both; the Spy's agent is on it.
- **A2:** context switches 0.06 → 0.05 a second, **PASS**; its read and message counters are the test hook's.
- **R1 / B2** (11 checkouts of *large*, 600 s): 0.0026 % of a core, 0 git spawns: **PASS**.
- **R2 / B3** (4 runs): 67 statuses for 300 edits each time and the build waking nothing, **PASS**; the watcher's CPU 0.94-1.75 %, median **1.41 %**, **FAIL** against 1 %.
- **K2** PASS; **K6** 548 chrome nodes (most 858), PASS.
- **K7** against 0b4b474: main JS −0.9 KB gzip, CSS +1.3 KB; the SpyDetail chunk 1.1 KB, RepoDetail 1.3, Tour 3.2, and the chunks' shared jsxRuntime 5.7 KB gzip: **PASS**.
- **Not measured:** A3-A10, R3-R10 (their tests and benches), K5, K11.

**Re-measured on main `24da598`** (after the Spy's cost fix and B3's backoff; the table is in the Phase 1 plan, "The re-measure on main 24da598"):
- **A1:** supervisor +0.65, UI +1.38: **FAIL**. The Spy itself, on against off on the same bin, is supervisor +0.34 and UI +1.61.
- **B3:** the watcher 0.25-0.36 % of a core over four runs (median 0.33 %), 30 statuses each: **PASS**.
- **K6:** 844 with the Spy's rows. **K7:** main JS −0.9 KB gzip, CSS +1.3 KB. Both **PASS**.

**Measured on main `4a11aae`** (the table is in the Phase 1 plan, "The round on main 4a11aae"):
- **A1:** supervisor +0.37 (budget +0.4) **PASS**; UI +1.40 (budget +0.7) **FAIL**. The Spy itself is UI +1.89 (on against off).
- **A2 idle:** 0.68 context switches a second against 0.06: within +1, but something new wakes while idle.
- **A9 with a Peek on the flood tab:** PASS.
- **B2:** 0 % of a core, 0 git spawns: **PASS**.
- **B3:** median 0.37 % (0.28-0.56), every run under 1 %: **PASS**.
- **K7:** main JS 179.75 / 180 KB: **PASS**.

**Measured 2026-11-28 (quiet round)** (main `bf1b317`, the bin `perftest-bf1b317` built with the harness's identifier; 00:52-05:00 EST, one series at a time under `%TEMP%\kaava-measure.lock`)
- **The PC:** each series started at under 10 % CPU over 10 s. Other processes used about 1.5-2.5 % of the PC throughout (an RGB lighting app, Task Manager). From 01:41 a screen-recorder app of the user's also used a steady 0.4 of a core. That was left alone; the runs it overlapped are marked in each plan.
- **Foreground:** 0 ms in front, 0 ms on a monitor, no input; every run was counted (none retried or skipped).
- **Method:** medians of 4 rounds, with the bins alternated. The A1 baseline is `0b4b474-hw`, with the head's tools for both bins.
- **Extra runs for the failures:** 1 round with `-Trace`, and 1 round with a read-only sampler of the supervisor's CPU per thread name.
- **Results:** `%TEMP%\kaava-quiet` (`perf-a1`, `perf-idle`, `perf-echo`, `perf-trace-*`, `supthreads-*.jsonl`).

| # | Case | Budget | Baseline `0b4b474-hw` | Head `bf1b317` | Verdict |
|---|---|---|---|---|---|
| A1 supervisor | `spy`, Spy counts and calls at 2 s | ≤ +0.4 | 3.00 (2.83-3.72) | **3.50** (3.33-3.90), **+0.50**. Paired: +0.18, +0.50, +0.26, +0.73. The trace rounds +0.83, +0.15; the named round +0.78 | **FAIL** |
| A1 UI | the same | ≤ +0.7 | 4.55 (4.16-5.20); uiCdp 4.73 | **5.27** (4.63-5.56), **+0.72**; uiCdp 5.19 (**+0.46**). Paired: +0.83, +0.88, +1.12, −0.57 | **FAIL by 0.02** (perf-sample); uiCdp is under the budget |
| A2 / E2 | `idlewake`, 9 shells, 60 s | switches ≤ baseline + 1 | 0.049 a second (0.048-0.065) | **0.057** (0.049-0.097). Every feature thread (usage, repo hub, plan watch, statusline, binders, saver) at **0** | **PASS** |
| K2 | `idle`, 9 shells | unfocused 0 frames | focused 0.91, unfocused 0.16 | focused **0.68**, unfocused **0.13**: 0 frames, recalcs, layouts, fits and renders | **PASS** |
| A8 | `echopeek`, a Peek at 4 fps on the flood tab | ≤ 4 frames a second; the frame under the lock ≤ 0.5 ms | | **3.82** frames a second (3.82-3.91); the grid's copy p99 **0.04** ms. The whole hold of the lock, including the engine's settle of the flood's output, p99 5.88 ms | **PASS** |
| A9 | the same runs' echo | idle p95 ≤ 1, p99 ≤ 5; flood p95 ≤ 15, p99 ≤ 50 ms | | idle **0.28 / 0.33**; flood **0.16 / 0.30** | **PASS** |
| K6 | chrome DOM in every UI case | ≤ 1 500 | 565 | **914** under `spy`; the most is 990, under `collide` | **PASS** |
| K7 | `pnpm k7` | main JS ≤ 190 KB; CSS ≤ 50 KB; each chunk within its cap | | main JS **184.21**; CSS **46.29**; every chunk within its cap. Collision is at 5.00 / 5.00, Binders 5.77 / 6, Usage 5.44 / 6 | **PASS** |

- **A1, likely cause.**
  - **The supervisor:** the Spy's own thread. The named round shows `claude-spy` at 0.34 % of a core under `spy` (0.45-0.75 under the heavier loads), with the runtime up 0.08. The baseline has no Spy. The readers are level (`pty-reader` 2.1-2.4 in both bins).
  - **The UI:** the rail's updates. The trace shows 18.4 ms a second of the renderer's main thread under `spy`. At 2 s, the page's own CPU (uiCdp, +0.46) is under the budget, and the perf-sample figure is over by 0.02.
  - Trace: `perf-trace-cpu\run-spy-perftest-bf1b317-r1.trace.json`.
- **Not measured this round:** A3-A7 and A10 (their tests); A8's grid (not built in the harness); R1-R10 (repo safety's own benches); K5; K11.

**Fixed since, 2026-11-28 (branch `worktree-agent-ac8921a7b9f1507dc`; A1 cheap wins, awaiting re-measure):** no redesign. Each read of a working tab's lead made three file system calls before it read: is the transcript there, did it change, is its folder there (each a file open on Windows). Now it makes one: one stat answers the first two, and the folder isn't looked at while its transcript is seen in it. A folder gone since is the shared watch's `GONE`, which reads the lead again. Test: `a_lead_read_stats_its_transcript_once_and_its_folder_not_at_all`. A call's line that carries usage is also parsed once now, not twice (the forecaster plan, U1). The rail's half of A1 UI is unchanged here; the usage meter no longer redraws for nothing (U1).

**Measured 2026-11-29 (overnight round)** (main `8c98829`, the bin `perftest-8c98829` built with the harness's identifier and `CARGO_INCREMENTAL=0`; 23:20-06:30 EST, one series at a time, each run under `%TEMP%\kaava-measure.lock`, which `ui-perf.ps1` takes itself)
- **The PC was busier than last round.** Other agents' work ran through the night: the WSL VM (`vmmemwsl`, up to 2.5 cores in bursts), Python tools, Defender (`MsMpEng`, about 0.2 of a core, mostly scanning the runs' own files), a `dllhost` COM surrogate (0.3-1.1 cores, 23:20-00:10), the RGB lighting app and Task Manager (about 0.3 of a core together). From about 03:30 the screen-recorder app also used a steady 0.38 of a core, as last round.
- **The method, changed for the noise:**
  - Each series ran **one round at a time**. Before each round, the machine's CPU had to be under 10 % in three 10 s windows in a row (with nothing of the harness running); otherwise the round waited and re-checked every minute (the CPU series waited 50 min for its first round).
  - The bins' order flipped every round, as before; the rounds' runs were gathered and summarized together.
  - A sampler read every process's CPU every 15 s (the Process counters, so protected processes such as the WSL VM are seen). Each plan names the rounds it marks noisy: "others" (every process but the harness's own kinds) over 10 % of the machine for much of the round.
  - The first A1 series (23:20-23:35) ran before this method, with the WSL VM busy and the sampler blind to it: it is recorded, not counted. The CPU series' first attempt (00:03) was stopped after one run and redone.
- **Foreground:** **0 ms** in front and **0 ms** on a monitor in all 159 UI runs (the echo runs open no window); no input; every run counted (none retried, skipped or failed by the guard).
- **Bins:** the head `perftest-8c98829`; `perftest-bf1b317` (last round's head) as "before"; `0b4b474-hw` for A1, as before. The head's tools (load generator, echo bench) for every bin.
- **Results:** `%TEMP%\kaava-overnight` (`perf-<series>\all` holds each series' runs; `perf-<series>\c<k>` each round; `cpu-<series>.jsonl` the noise; `series-<series>.log`).

| # | Case | Budget | Before | Head `8c98829` | Verdict |
|---|---|---|---|---|---|
| A1 supervisor | `spy`, 4 rounds against `0b4b474-hw` | ≤ +0.4 | 3.07 (2.86-3.67) | **3.51** (3.22-3.79), **+0.44**. Paired by round: +0.49, +0.68, +0.12, +0.08 (round 4 noisy: the WSL VM at 2.45 cores). Last round +0.50 | **FAIL by 0.04** |
| A1 UI | the same | ≤ +0.7 | 4.83 (3.69-5.22); uiCdp 4.75 | **4.89** (4.39-6.65), **+0.06**; uiCdp 5.07 (+0.32). Last round +0.72 (uiCdp +0.46) | **PASS** |
| A2 / E2 | `idlewake`, 9 shells, 60 s (1 round) | switches ≤ baseline + 1 | `bf1b317` 0.14 a second | **0.13** a second; every feature thread (usage, repo hub, plan watch, statusline, binders, saver) at 0, `fs-watch-plan` 0.05 (`bf1b317` 0.06) | **PASS** |
| K2 | `idle`, 9 shells (1 round) | unfocused 0 frames | unfocused 0 (UI 0.00) | unfocused **0** frames, recalcs, layouts, fits and renders (UI 0.05) | **PASS** |
| A8 (Peek) | `echopeek` (1 round) | ≤ 4 frames a second; the frame's copy under the lock ≤ 0.5 ms | 3.82; copy p99 0.04 | **3.82** frames a second; copy p99 **0.03** ms (the whole hold with the flood's settle, p99 5.69) | **PASS** |
| A8 (the grid) | `peekgrid` against `whole`, 4 rounds | UI ≤ +0.5; each tile ≤ 4 fps; 0 frames closed | | UI 6.41 (5.07-6.81) against 3.68 (3.33-4.34): **+2.73**; uiCdp 6.22 against 3.99 (**+2.23**). Supervisor 3.02 against 3.05. Each of 3 tiles **2** frames a second; **0** frames in the 10 s after the grid closed | **FAIL** (UI); tiles and close PASS |
| A9 | `echopeek`'s echo (1 round) | idle p95 ≤ 1, p99 ≤ 5; flood p95 ≤ 15, p99 ≤ 50 ms | idle 0.28 / 0.31; flood 0.16 / 0.79 | idle **0.27 / 0.36**; flood **0.14 / 0.25** | **PASS** |
| K6 | chrome DOM in every UI case | ≤ 1 500 | | the most **1 236** (`reviewscrub`: a card and its timeline strip open); `spy` 914, `collide` 990, `reviewcard` 1 024 | **PASS** |
| K7 | `pnpm k7` | main JS ≤ 190 KB; CSS ≤ 50 KB; each chunk within its cap | 184.21; 46.29 | main JS **186.71**; CSS **46.29**; every chunk within its cap. At or near the cap: Collision 4.99 / 5, BuildMapGraph 4.93 / 5, CosBoard 2.99 / 3, cosFill 3.98 / 4, TeamBuilder 9.74 / 10, Binders 5.76 / 6 | **PASS** |

- **A1, against the last round:** the supervisor's gap is about the same (+0.44 against +0.50): the one-stat fix is in, and the Spy's thread is still most of it. The profiled pairs (`edits`, `review`, `collide` and `reviewcard`: `spy`'s load in two worktrees) show `claude-spy` at 0.35-0.65 % of a core on the head and 0.56-0.92 on `bf1b317`, so the lead reads did get cheaper, but not by the 0.1 the gate needs. The UI half passes (+0.06; uiCdp +0.32): with counts at 2 s and the usage meter quiet, the rail's updates are now within budget.
- **A8's grid, likely cause: forced layouts in the tiles' drawing.** Three tiles at 2 frames a second cost the page about 2.2-2.7 points. The trace round (`perf-trace\c1`, 5 s each, `whole` then `peekgrid`) has the renderer's main thread at **30.4 ms a second against 15.0**:
  - forced style and layout (`Blink.ForcedStyleAndLayout`) **119 times a second, 5.0 ms a second**, against none to speak of under `whole`: about 20 for each tile frame, so the tile code reads layout (a size or a position) after each write;
  - `BeginMainFrame` 15.1 against 7.3 ms a second, and `UpdateLifecycle` 6.6 against 2.6: the frames themselves cost twice as much;
  - script (`FunctionCall`) 10.8 against 5.0 ms a second, and `Receive mojo message` 7.7 (the 6 tile frames a second arriving).
  - The GPU process moves little (`CrGpuMain` 8.0 against 6.1 ms a second).
  - So the next lever is in the grid's tile renderer: write each frame's rows without reading layout between them (measure once per tile, not per row), and draw only the rows that changed.
  - **Read again (the fix lane), and fixed:** the forced count is the same under `whole` (626 in the 5 s against 615): those are the frame's own text-input and commit updates (`WillBeginMainFrame` and `Commit`, no script on the stack), not the tiles' code, which reads no layout. What the grid adds is the work behind them: each tile frame of a working session is the last one scrolled by a line, so every row's key changed and `drawScreen` built all ~40 rows again (2 172 spans in 5 s, 392 text shapings a second, 344 paints), each span its own clip. Now a scrolled screen keeps its rows where they are and moves the screen up (`scrolledBy`; rows placed absolutely, the host's `transform`, its fit as `scale`), so a frame builds its new line and its status only; and a run is clipped only when it can draw past its cells (not plain ASCII, or italic). A headless repro (3 tiles at 2 fps of a claude-like scroll, the app's CSS): the main thread's cost of the grid **11.3 → 5.5 ms a second** (paint 2.7 → 0.7, layout 2.9 → 0.8). The gate is still to be measured with `peekgrid`.
- **Not measured this round:** A3-A7 and A10 (their tests); R1-R10 (repo safety's own benches); K5; K11.

**Measured 2026-11-29 (re-measure round)** (main `7b04cd3`, the bin `perftest-7b04cd3` built with the harness's identifier and `CARGO_INCREMENTAL=0`; "before" is `perftest-8c98829`, and A1's baseline `0b4b474-hw` as before; 06:49-09:40 EST, then paused)
- **The method is the overnight round's:** one round at a time, each after three 10 s windows under 10 % CPU; the bins alternated, the order flipped every round; the 15 s per-process sampler; the head's tools for every bin. One addition: each round also waits for the user to have been idle 10 minutes.
- **The PC:** quieter than overnight. The screen recorder used a steady 0.38 of a core until about 08:40; the WSL VM came and went (0.2 of a core at most in a round's average). Other processes were over 10 % of the machine in 10-20 % of the samples of a few rounds; none is marked noisy.
- **The user came back at 09:40.** The X1 series' fourth round saw input (354 events in its first run, then 5 minutes without 10 s idle twice): that run was retried and then skipped by the guard, not counted. I paused the series there. A8, X2, X1's fourth round and the regression round wait for the user to be away again; this section says what is still to run.
- **Foreground:** 0 ms in front and 0 ms on a monitor in every run; the one run with input was not counted.
- **Harness changes on this branch:**
  - `reviewbig`'s stand-in works 60 s, not 8: a turn that ends before the desktop is up (the load's wait, the launch and the 25 s settle) leaves its tab Idle even when not shown, and the card never offers its review. With 8 s it failed again (both tabs Idle).
  - `-GitStats`: every case's scratch supervisor with `KAAVA_GIT_STATS=1`, for X1's per-run git spawns by call.
- **Results:** `%TEMP%\kaava-remeasure` (`perf-<series>\c<k>` for each round; `perf-newall`, `perf-x1all` gathered; `cpu-<series>.jsonl`; `series-<series>.log`).

| # | Case | Budget | `0b4b474-hw` | `8c98829` | Head `7b04cd3` | Verdict |
|---|---|---|---|---|---|---|
| A1 supervisor | `spy`, 4 rounds, the three bins in one series | ≤ +0.4 | 3.08 (2.73-3.51) | 3.73 (3.64-3.77), +0.65 | **3.72** (3.54-4.37), **+0.64** | **FAIL** |
| A1 UI | the same | ≤ +0.7 | 5.03 (4.42-5.30); uiCdp 4.93 | 5.73, +0.70; uiCdp 5.43 | **4.76** (4.71-5.51), **−0.27**; uiCdp 5.15 (**+0.22**) | **PASS** |
| K7 | `pnpm k7` | main JS ≤ 190; CSS ≤ 50; each chunk within its cap | | 186.71; 46.29 | main JS **186.72**; CSS **46.29**; Peek 3.84 (was 3.47) of 6; CosBoard **3.00 / 3.00** | **PASS**, CosBoard at its cap |

- **A1 supervisor:** the head and `8c98829` are level (3.72 against 3.73). So `3a0f38d` (a changed lead transcript looked at and read in one open) doesn't show at this resolution, and the gap to `0b4b474-hw` is +0.64 for both. Paired by round, the head against the baseline is +1.59, +0.16, +0.23, +0.96 (`8c98829`: +0.86, +0.34, +0.23, +1.04). The baseline's own spread (2.73-3.51) is most of that: without round 1 (the busiest, others 9.5 % on average), the head is +0.31 and `8c98829` +0.36. The overnight repeat's +0.44 sits in the same range. So A1's supervisor half is at the budget, give or take this PC's noise, on both bins; the gate needs more rounds than 4 to call, or a quieter machine.
- **A8's grid, the overnight diagnosis corrected:** the fix lane found the forced layouts are the frame's own (the same count under `whole`), and the grid's cost was each tile frame rebuilding all its rows after a one-line scroll (the bullet above). Its re-measure is in the "still to run" list.
- **Still to run (paused for the user):** A8 `peekgrid` against `whole` (4 rounds, the two bins), its trace round, and K2 `idle` (1 round).

**Measured 2026-11-29 (evening round)** (main `e8a7424`, the bin `perftest-e8a7424` built with the harness's identifier and `CARGO_INCREMENTAL=0`; "before" is `perftest-7b04cd3`; 17:09-19:32 EST, the user away; stopped when the user came back)
- **The method is the re-measure round's:** one round at a time after three 10 s windows under 10 % CPU and the user idle 10 minutes; the bins alternated with the order flipped; the head's tools for both bins; the 15 s per-process sampler.
- **One change:** a round now waits for quiet at most 8 minutes, then runs and is marked noisy. Other sessions on the PC kept the machine near 10 % most of the evening, so a strict 30 s under 10 % seldom came. The rounds marked noisy had others at 8-13 % on average (Python tools, Chrome, the RGB app); the quiet ones 6-7 %.
- **The user came back at about 19:30,** during the X1 series' third round. The one run that saw input (86 events) was retried, not counted. I stopped the series there.
- **Foreground:** 0 ms in front and 0 ms on a monitor in all 62 runs; 61 counted, the one with input retried.
- **Not reached:** V6 light (`reviewlag`), C17 (`plantimeline`), K2 (`idle`), `reviewbig`, `smart4` / `smart40`, and the new `cmidle` (CM5).
- **Results:** `%TEMP%\kaava-evening` (`perf-<series>\c<k>`, `perf-<series>\all`, `cpu-<series>.jsonl`, `series-<series>.log`).

| # | Case | Budget | `7b04cd3` | Head `e8a7424` | Verdict |
|---|---|---|---|---|---|
| A8 (the grid) | `peekgrid` against `whole`, 4 rounds | UI ≤ +0.5; each tile ≤ 4 fps; 0 frames closed | UI 5.82 against 3.99: +1.83; uiCdp 5.59 against 4.17, +1.42 | UI **5.06** (4.68-5.72) against 4.25 (3.54-4.39): **+0.81**; uiCdp 5.52 against 4.10, **+1.42**. Each of 3 tiles **1.9-2.0** fps; **0** frames after the grid closed | **FAIL** (UI); tiles and close PASS |
| K7 | `pnpm k7` | main JS ≤ **200** KB (the user's new cap); CSS ≤ 50 KB; each chunk within its cap | 186.72 | main JS **187.16**; CSS **46.29**; every chunk within its cap; near it: BuildMapGraph 4.97 / 5, Collision 4.99 / 5, TeamBuilder 9.76 / 10, cosFill 3.83 / 4, CosBoard 2.88 / 3 | **PASS** |

- **A8's grid, against the overnight round:** the scroll fix (`65fc19b`, in both bins here) took the grid's cost from +2.73 (`8c98829`) to +1.83 / +0.81 by perf-sample; by the page's own CPU (uiCdp) it is +1.42 on both bins, still about 3 times the budget.
- **A8's grid, what is left (the trace round, `perf-a8trace\c1`, 5 s each):** the renderer's main thread is **28.7 ms a second against 17.4** under `whole` (overnight: 30.4 against 15.0). Script is now small (`FunctionCall` 8.0 against 5.8 ms a second). The rest is the frame's own work, with more frames (27 a second against 23):
  - paint 5.7 against 1.4 ms a second (`Paint` 203 a second);
  - layerize and the compositing commit 2.4 against 0.8 ms a second (`PaintArtifactCompositor::Update` 7.4 a second against 4.2: the tiles' moving rows change the layer tree);
  - style and layout 3.1 against 1.3 ms a second.
  - So the next lever is the tiles' paint: each tile in its own composited layer that only translates when it scrolls (a stable `will-change: transform` host, so a scroll doesn't re-layerize), and fewer paints a frame.
  - **The paint lane (fix lane, 2026-11-29 evening), headless Chrome only, `peekgrid` still to run:** a repro of the real `PreviewGrid` (3 tiles at 2 fps of a claude-like scroll at their own phases, the app's CSS) on a page that draws a canvas at 23 frames a second (`whole`'s frame rate), 5 rounds, medians, the renderer's main thread in ms a second. Grid off 12.3-14.1 (23.3 frames a second). Grid on, before: **21.1**, 27.0 frames a second; script 5.8, style + layout 2.6, prepaint 1.3, paint 1.3, layerize 2.0 (`PaintArtifactCompositor::Update` 6 a second), commit 1.7. After: **17.8**, 24.6 frames a second; script 4.8, style + layout 1.5, prepaint 1.2, paint 1.1, layerize 0.7 (2 a second), commit 1.7. The grid's own cost about **7.9 → 4.6** ms a second.
    - What did it: the tiles draw on one beat (`onBeat` in `Peek.tsx`: a tile's frame waits for the grid's next 500 ms tick on a shared clock; its first frame, and a frame going away, at once; a timer only while a frame waits), so 3 tiles cost the page 2 frames a second, not 6. Each of those frames costs a whole lifecycle and a full layerize.
    - Also in: a scrolled row is placed again at the bottom, not removed and made again, and the cursor is one element for the screen, so no element comes or goes on a frame. Runs sit in the row's flow (inline-blocks with a margin, `vertical-align: top`), not absolutely placed, so they are not ~100 paint layers a tile. A frame with nothing new writes nothing, the fit (`scale`) included. `.pk-box` is `contain: strict`. Pixels: the grid's screenshots match the old build exactly after 0, 1, 4, 5, 10, 20, 30 and 45 frames. Two frames differ in 6 pixels by 1 level: the cursor's bottom edge, now painted after the row below it.
    - Tried and left out: `will-change: transform` on the moving screen, or on a strip inside it. Headless, it added paint (12 → 93 `Paint` a second; paint 1.2 → 2.0 ms a second) and saved no layerize: a composited transform change still ran `PaintArtifactCompositor::Update`. A strip under the scaled host also blurred the text after a scroll. Contain/isolation alone changed nothing measurable. Text: Cascadia Mono has no ligatures and the tiles have no text-shadow, animation, transition or caret, so nothing changed there.

**Measured 2026-11-30 (overnight round)** (main `3b3125c`, the bin `perftest-3b3125c` built with the harness's identifier and `CARGO_INCREMENTAL=0`; "before" is `perftest-e292a06`, built from an export of that commit; A1's baseline `0b4b474-hw` as before; 23:00-04:30 EST, nothing that opens the measured window before 23:00)
- **The method is the evening round's:**
  - one round at a time, after three 10 s windows under 10 % CPU with the user idle 10 minutes, each quiet wait capped at 8 minutes (then run and marked noisy);
  - the bins alternated, the order flipped every round; the head's tools for both bins;
  - the 15 s per-process sampler.
  - When the planned list was done at 02:27, I ran more rounds of the gates with the widest spread (A8, A1, SM1, V6's fixture, X1/V1) until 04:30.
- **The PC:**
  - Until about 00:00, another session's Python tools used 0.6-0.9 of a core (others 10-12 % in A8's rounds 2-4; round 3 marked noisy).
  - After midnight it was quiet: others 5.5-6.5 %, the RGB app and Task Manager mostly.
- **Foreground:** 0 ms in front and 0 ms on a monitor in every run; no input all night; no run retried.
- **Results:** `%TEMP%\kaava-night2` (`perf-<series>\c<k>` for each round, `\all` gathered, `cpu-<series>.jsonl`, `series-<series>.log`).

| # | Case | Budget | `0b4b474-hw` / `e292a06` | Head `3b3125c` | Verdict |
|---|---|---|---|---|---|
| A8 (the grid) | `peekgrid` against `whole`, 8 rounds | UI ≤ +0.5; each tile ≤ 4 fps; 0 frames closed | `e292a06`: UI 5.46 against 4.16, +1.30; uiCdp 5.55 against 4.22, +1.34 | UI **5.45** against 4.31: **+1.15**; uiCdp 5.34 against 4.22, **+1.12**. Each of 3 tiles 1.9-2.0 fps; **0** frames after close | **FAIL** (UI); tiles and close PASS |
| A1 supervisor | `spy`, 4 rounds, the three bins | ≤ +0.4 | `0b4b474-hw` 2.96; `e292a06` 3.47 (+0.51) | **3.41** (3.25-3.59), **+0.45** | **FAIL by 0.05** |
| A1 UI | the same | ≤ +0.7 | 4.79; `e292a06` 4.98 (+0.20) | **4.80**, **+0.01** (uiCdp 4.83 against 4.34, +0.50) | **PASS** |
| A2 / E2 | `idlewake`, 9 shells, 60 s, 2 rounds | switches ≤ baseline + 1 | `e292a06` 0.05-0.14 a second | **0.06-0.07**; no ACP thread, every feature thread at 0 | **PASS** (ACP level) |
| K2 | `idle`, 3 runs a bin | unfocused 0 frames | 0 | **0** frames, recalcs, layouts, fits, renders | **PASS** (ACP level) |
| K6 | chrome DOM, every UI case | ≤ 1 500 | | at most **993** (`collide`); `smart40` **888** (was 2 552 on `7b04cd3`) | **PASS** |
| K7 | `pnpm k7` | main JS ≤ 200 KB; CSS ≤ 50 KB; each chunk within its cap | `e8a7424` 187.16 | main JS **187.76** (+0.60 KB since `e8a7424`, likely the ACP tab's and New project's entry points); CSS 46.33; `AcpUi` **11.35 / 14** and `NewProject` 3.66 / 5 lazy; near their caps BuildMapGraph 4.97 / 5, Collision 4.99 / 5, TeamBuilder 9.77 / 10 | **PASS** |

- **A8's grid, against the evening round:** `6a7fd51` (one shared 500 ms beat, rows recycled, nothing written for an unchanged frame) moved the page's own CPU from +1.42 to **+1.12** (uiCdp, 8 rounds), still more than twice the budget. The trace round (`perf-a8trace\c1`, 5 s each) has the renderer's main thread at **22.6 ms a second against 15.8** under `whole` (evening: 28.7 against 17.4):
  - the frame's own work: `BeginMainFrame` 12.0 against 7.7 ms a second, `UpdateLifecycle` 5.8 against 2.7;
  - paint 3.8 against 1.2 ms a second; layerize 1.8 against 0.7; forced style and layout 2.3 against 1.1;
  - script 6.7 against 5.4 ms a second (now small).
  - So the tiles are cheap to build now; what's left is the frames they cause: 25 a second against 23, each heavier. The lever is still the tiles' paint and layer updates (each tile its own composited layer, translated on a scroll, not repainted).
  - **The canvas lane (fix lane, 2026-11-30), headless Chrome only, `peekgrid` still to run:** each screen (a grid tile, Peek, the timeline's frame, the phone's Peek) is now one 2D `<canvas>` the box's size (`drawScreen` in `PeekScreen.ts`), not rows of DOM. A row is drawn with `fillText` per run (Cascadia Mono via `--k-font-mono`, read once a page; bold, italic, dim, underline, strike, inverse and the 0.7 cursor as before), only when its key changed. A scrolled screen is copied up onto itself by whole device pixels (rows sit on a whole-pixel grid that moves with the picture), then its new lines, status line and the cursor's two rows are drawn; a frame with nothing new draws nothing and writes no element. No layout is read on a frame: the box size and the fit come from the caller (`ScreenView`), the font's cell is measured once. The box keeps `role="img"` and its aria-label (the last 3 rows), as before; the canvas itself has no text, as the old DOM's text was presentational under `role="img"`.
    - The same repro as the paint lane (3 tiles at 2 fps of a claude-like scroll on the beat, a canvas drawn at 23 fps behind it, the app's CSS), 5 rounds, medians, the renderer's main thread in ms a second. Grid off: 11.06 (main `056ab42`) / 11.27 (canvas), 23.4 frames a second. Grid on, `056ab42`: **16.31**, 24.4 frames a second; script 4.40, style + layout 1.49, prepaint 1.00, paint 0.86 (36 `Paint` a second), layerize 0.63 (2 a second), commit 1.44. Canvas: **13.85**, 24.6 frames a second; script 4.62 (`fillText` 0.9 of it), style + layout **0**, prepaint 0.80, paint **0** (0 `Paint`), layerize **0.03** (0 updates), commit 1.52. The grid's own cost **5.25 → 2.58** ms a second (−51 %): paint, layerize, style and layout are gone, the grid-off level; what's left is the script and the commit of the 2 beat frames a second. The GPU process's main thread is level (16.3 against 16.4 ms a second, 1 round).
    - Forced style and layout: none from the tiles (`ScreenView` reads no layout; a test spies every layout read through the grid's frames); the trace's forced ones are the page's own, as the earlier fix lane found.
    - Pixels (`pixels.mjs`, the grid 1482 x 232, the theme's background `#071227`): after 0 frames 2.3 % of the pixels differ, 1.5 % by more than 16 levels, mean 1.0 of 255 (glyph antialiasing; the baseline is snapped down to a whole device pixel as the DOM's lands). After scrolling (1-45 frames) 13-16 % differ: a row sits up to 1 device pixel off the DOM's place (the whole-pixel grid that moves with the picture; at 45 frames 1 px up is the better match, 2.2 % by more than 48 levels). Same font, colours and cursor; the text as crisp.
    - Fixed on the way: with a Terminal colours theme whose background is not `--k-surface-terminal`, the DOM screen showed the box's colour under its rows after the first scroll (the host's background moved up with its transform). The canvas fills the screen's rows with the theme's background.
- **ACP for a Claude-only user:** idle and K2 are level with `e292a06`, no ACP thread runs, and the ACP tab is a lazy 11.35 KB chunk; main JS grew 0.60 KB.

---

## Size

Effort is in **agent hours**, calibrated on Phase 1: its Tasks 0–9, estimated at 14–16 focused days, took about **8 agent hours**, so about half an agent hour per estimated day. Measuring rounds take wall-clock time on a quiet PC whatever the task (about an hour per full gate series).

| Task | What | Agent hours | Depends on | Parallel? |
|---|---|---|---|---|
| 0a | Spy harness, baseline | 1 | — | track A |
| 0b | repo-safety fixtures and scripts | 1 | — | track B, from the start |
| 1 | shapes, structure only | 0.5 | **H1** | any time before 11 |
| 2 | transcript tailer | 0.75 | (reuses Task 12's splitter if merged) | track A |
| 3 | Spy model and matrix | 1 | 2 | track A |
| 4 | Spy watch, `spy` messages | 1 | 0a, 3 | track A |
| 5 | the rail | 1 | 4 | track A |
| 6 | Peek and the grid | 1.25 | 0a | **track C, from the start** (engine only) |
| 7 | teammates | 1 | 4, 5, **H2** | later |
| 8 | shell integration marks | 0.75 | — | track C, any time |
| 9 | filtered watcher | 0.75 | — | track B, from the start |
| 10 | repo watcher, `repo` messages | 1.25 | 9, 0b, Phase 1 Task 12 merged | track B |
| 11 | build and test facts | 1 | 1, 2, 10 | joins A and B |
| 12 | the status bar | 1 | 10 (11 for checks) | track B |
| 13 | gates, docs, hands-on | 1.5 (+ ~2 h wall clock of measuring) | all | last |
| | **Total** | **≈ 14.5** (13.5 without teammates) | | |

- **Three parallel worktrees:** **A** (Spy: 0a → 2 → 3 → 4 → 5), **B** (status bar: 0b, 9 → 10 → 12), **C** (Peek 6, then marks 8). Task 11 joins A and B. With three agents, the elapsed time is about 6–7 agent hours before Task 13.
- **Merge friction:** `messages.rs`, the ipc fixtures and `server.rs` are touched by Tasks 4, 6, 10 and 11. Each adds its own enum arms and fixture entries; merge them in the order 6, 4, 10, 11.
- **Order of value:** Peek (Task 6) is the cheapest visible win and can ship alone. Then the rail's subagents (5), then the bar's git facts (12), then build and test (11).

**Human checkpoints:**
- **H1** (before Task 1): OK to read field names, structure only, from your existing transcripts, as the Claude research did. No content copied.
- **H2** (before Task 7): one recorded agent-team run, which needs agent teams turned on by you and a few real prompts in a scratch folder.
- **H3** (Task 13): the hands-on round above.
- **The K7 budget** (question 1), before any UI task merges.

---

## Risks

1. **Claude Code changes its transcript or meta format.** Both are internal (C§9). *Mitigation:* the meta files and transcripts are pinned to 2.1.330 fixtures; unknown fields and types are ignored; anything unreadable is Unknown, never a guess; the version is logged; after an update, re-record one prompt with a subagent and diff.
2. **Kaava's reads get in Claude's way** (a sharing violation when Claude renames a meta file or moves a transcript). *Mitigation:* open, read, close; all three share flags; A5's test with renames, moves and deletes under a reading Spy.
3. **The plugin's churn wakes the Spy constantly.** The episodic-memory plugin writes a new transcript into the same folder about every second during activity (C§5). *Mitigation:* one size check per wake (A1 measures it with a stand-in); switch to `fs_watch` names if it fails.
4. **A shown command leaks a secret** onto a screen being shared. *Mitigation:* D4 (first line, 80 characters, memory only; the terminal already shows it); question 4 offers "program and subcommand only".
5. **A false "passed".** *Mitigation:* the classifier reads only the command, never words in strings; "passed" needs an exit signal Task 1 found; otherwise "finished"; R8 fails on any false "passed".
6. **Git watching costs CPU or collides with agents.** *Mitigation:* RS §7 to the letter: events, filters, debounce, caps, `--no-optional-locks`, no fetch; R1–R5 on repo safety's own fixtures.
7. **`ReadDirectoryChangesW` misses events** (overflow, network folders). *Mitigation:* overflow means a full status (R9); the safety poll; network and OneDrive folders get a "watching may be slow" note (RS rec. 6).
8. **Bundle budgets.** K7's JS is at its limit and CSS over it. *Mitigation:* lazy chunks for every popover and the grid; the main-bundle cap above; question 1.
9. **Protocol drift with kaava-native.** *Mitigation:* three features, opt-in per connection, contract tests, a v1 client test.
10. **Teammate files differ from the docs.** *Mitigation:* D12: nothing is built before a recording.

---

## Deferred

| What | Why not now | Where it goes |
|---|---|---|
| The collision banner (DESIGN §7c) | needs the Spy's files-touched per session (Task 3 keeps the last tools; a per-file index is small) and Isolate needs the worktree flow | next, with the repo-safety worktree work |
| Ahead/behind against the base branch for isolated sessions | the Review Packet's job | with the Review Packet |
| Branch switching from the status bar | a checkout writes the worktree; never from a status bar click (question 6) | not planned |
| Usage and cost in the status bar (DESIGN §2's "usage") | Claude's `cost-state` records are skipped today; needs its own honest-source look | later |
| Encoding, line endings, language, runtime in the bar (the mockup's right side) | no source today; line-ending churn detection is RS rec. 7, for the Review Packet | later |
| A `claude` typed in a shell tab, spied | Phase 1 D15: not Kaava's child | with descendant linking |
| Peek of a teammate's own screen in split-pane mode | split panes need tmux or iTerm2, not on Windows | if teammates get their own terminals |
| Spy for other agent CLIs | the adapter seam is ready; Claude only now | the agent adapters step |

---

## Questions for the user

**Decided 2026-11-25:** the user accepted every recommended answer below ("Sure to your questions", in reply to "recommended ok"). Treat each recommendation as the decision.

Each is decided provisionally above. Confirm or change it.

1. **The bundle budget (K7).** JS is 17 bytes under +30 KB gzip and CSS is 2.6 KB over 40 KB after the Kaava look, so no new UI fits as it stands. *Recommended:* reset the baseline at today's main and give each plan its own budget (this one: +5 KB JS, +1.5 KB CSS in the main bundle), with on-demand surfaces (popovers, Peek, the grid, the tour, the Build Map) in lazy chunks measured separately. The alternative is cutting existing styles first.
2. **Subagent states: Working, Done, Failed, Lost, Unknown** (D2), and no live clocks (D3). *Recommended: yes.*
3. **Where Peek opens** (D6): a 400 ms tab hover, Space, and a Peek button on the card, while a card's click keeps opening its terminal. *Recommended: yes.* DESIGN §6 had a card click open Peek.
4. **Commands in the rail** (D4): the first line, 80 characters, memory only. *Recommended: yes.* The stricter option shows only the program and subcommand ("cargo test").
5. **A failing test raises no alert** (D9); the bar shows it. *Recommended: yes.* Agents run failing tests on purpose.
6. **No branch switcher in the status bar** (the mockup's ▾). *Recommended: no switcher;* the branch opens a read-only detail. Switching is a checkout, which writes your worktree.
7. **The status bar follows the shown tab's folder** (D7), not the project's root. *Recommended: yes,* because worktree tabs differ.
8. **Shell tabs' build and test facts only with shell integration** (Task 8): Kaava reads OSC 133/633 if your prompt sends them, never adds them. *Recommended: yes, as an optional task.* Do you want the one-line PowerShell snippet from Windows Terminal's docs shown as a hint (you'd add it to your own profile)?
9. **H1:** read field names (structure only) from your transcripts for three missing shapes. *Recommended: yes.* No content is copied.
10. **H2:** turn on agent teams yourself for one recorded scratch run, so teammates can be built against real files. *Recommended: yes, when you want teammates;* the rest of this plan doesn't need it.
11. **No new crate for the watcher** (D10). *Recommended: yes.* `notify` is the alternative, at a build-time and size cost to be measured.

**Decided 2026-11-26** (the user: "whatever you think is best"):
- **A1 budgets revised:** supervisor ≤ baseline **+ 0.4** points, UI ≤ **+ 0.7**, for the `spy` case: 8 sessions all busy at once, with a flood, is a stress figure, not typical use. The UI's share measured after e2cbc39 is about +0.6 (the next lever, a compositor layer for the rail, would likely cost the rail's ClearType text, a visible change, so it is not taken). The re-measure confirms or refutes it.
- **Storm backoff kept**, with the shown folder's worktree capped at **2×** its storm gap (`storm_backoff_shown`: a change in the tab in view shows within about 4 s in a storm); the others keep 4×.

**Decided 2026-11-27** (the user: "Spy can go to every 2 seconds"): counts and calls are sent and shown at most every **2 s** (`MINOR_EVERY` in `spy_watch.rs`, `SPY_MINOR_MS` in `spyFeed.ts`); state changes still within 250 ms. The A1 UI cost measured +0.83 pooled at 1 s against +0.7; the next round re-measures it at 2 s.
