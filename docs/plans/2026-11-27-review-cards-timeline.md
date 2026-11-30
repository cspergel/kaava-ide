# Review cards and the session timeline: implementation plan

> **For Claude:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task by task. Part A is planned to task level. Part B (remote notifications) is planned to scope: its local step is a task, and its hosted step is a design for a later decision.

**Goal:** when an agent finishes, the user reviews its work where they already look: the Agents rail. The user asked "doesn't our side panel of agents kind of do that?" (2026-11-25), so there is **no separate inbox**. Clicking a **Done** or **ended** card in the rail expands it, in place, into a review:
- **Asked:** what the agent was asked.
- **Changes:** the files changed, with a diff summary (+/− per file), read through `git.rs`, read-only.
- **Checks:** the tests and builds Kaava saw it run (the Spy plan's build/test facts).
- **Risks:** conflicts, background work lost, files another agent also touched, and the other risks listed in §2.4.
- **Actions:**
  - **Approve** marks it reviewed;
  - **Ask for changes** types the user's note into that agent, under the composer's safe-typing rules;
  - **Open** shows its terminal.
- **Timeline:** a strip to scrub through the session. It shows the supervisor's screen frames, the transcript's steps and the git state at points along the way.

Part B adds **remote notifications** (phone or email) as an add-on, local-first, and a possible Pro/hosted step.

The documents this builds on:
- `docs/plans/2026-11-26-agent-spy-status-bar.md` ("the Spy plan"):
  - the transcript tailer (Task 2), the Spy model and watch (Tasks 3–4);
  - Peek's frame rows (Task 6, D5);
  - the filtered watcher and the repo watcher (Tasks 9–10);
  - build and test facts (Task 11), and its gates A1–A10 and R1–R10.
- `docs/plans/2026-11-26-master-controller.md` ("the controller plan"): the send primitive and its safety rules MC2/MC3 (M1.1), receipts (M1.2), the composer (M1.3), and "Interrupt" in place of "Pause" (M3.2, decided).
- `docs/plans/2026-11-27-collision-radar.md` ("the radar plan"): the per-file touch index, which gives "files also touched by another agent".
- `docs/plans/2026-11-25-phase1-persistence-recovery.md` ("Phase 1"):
  - `state.db`, day keys and sealing (Tasks 2–3);
  - saving screens, with its 64 MiB cap (Task 7);
  - Clear, the 7-day expiry and "don't save this tab's screen" (Task 9; policy P1–P7);
  - the Claude link and Resume (Tasks 10–11);
  - `git.rs` and the recovery brief (Task 12).
- `docs/plans/2026-11-26-repo-safety-harness.md`: S1 (the `.git` tree is byte-identical), S1p/S1w (**never porcelain `git diff`**: it rewrites `.git/index`; `diff-index` doesn't), S6d (the line-ending-only detector), S9 (the shared-stash warning).
- `docs/research/2026-11-24-repo-safety.md` (**RS**): the never list N1–N16, rec. 7 (detect line endings, never fix them), S9's "review packet", N16 (Kaava never commits, pushes or merges on its own).
- `docs/research/2026-11-25-claude-sessions.md` (**C**): §3 record types, §6 resume, §7 the brief's rules.
- `docs/research/2026-11-25-persistence-privacy.md` (**P**): §3.2 snapshot sizes (a Claude fullscreen screen stores in about 0.8 KB), P1–P7.
- `docs/design/DESIGN.md`:
  - §2 (the rail);
  - §6 (Peek's dark island);
  - §7 (the status vocabulary, the four alert surfaces, and "OS notifications off by default");
  - §7c (collisions), §11 (the motion budget).
- The user's notes: standout features (2026-11-25), open-source and Pro (open core; Pro is server-backed; a phone companion was parked because Remote Control covers single sessions), budgets (K7 per plan, lazy chunks), the priorities (speed and parity are gates).

**The hard rules** (the user's, as in the plans above):
- Kaava never writes under Claude's folder and never edits Claude's config (RS N7). Transcripts are read, never written, renamed or locked.
- Kaava never runs a git command that writes, and never runs porcelain `git diff` (S1p). Every git call goes through `git.rs`. **Approve never commits, merges or pushes** (N16).
- Kaava types into a terminal only under the controller plan's MC2 rules, and only what the user can see and edit first.
- **Honest only** (DESIGN principle 9): counts of real things, with where each came from; "not seen" or "unknown" when Kaava doesn't know. "No tests seen" is never shown as "passed".
- Nothing from a transcript is stored beyond the brief's capped items (Phase 1, D11). Everything copied from a screen is sealed (P1, P2).

---

# Part A: review cards and the timeline

## 1. Decisions (provisional; each is a question at the end)

- **RV1. A click on a Done or ended card expands it into its review, in place.** It doesn't switch the terminal, so the user can review without leaving what they're in. **Open** (or Enter on the expanded card) shows the terminal.
  - Working, Needs-you and Idle cards keep the as-built click: open the terminal (the Spy plan's D6).
  - A Done card carries a small "Review" chevron, so the difference is visible.
  - One card is expanded at a time. Esc collapses it.
- **RV2. The review covers a window:** from the session's last **Approve** (a checkpoint) to now, or from the conversation's start if it was never approved. A checkpoint stores:
  - the session key and conversation id;
  - the transcript offset;
  - `HEAD`;
  - the time.

  No content. A new turn after an Approve makes the card Done again, with a review of the new window only.
- **RV3. "Changes" says whose they are.** A shared copy is everyone's folder, so its git diff mixes this agent's edits with other agents', the user's and any formatter's. The review joins two sources and labels each:
  - **"Edited by S02"**: files named in this session's (and its subagents') `Edit`, `Write`, `MultiEdit` and `NotebookEdit` calls in the window, each with git's +/− for it now.
  - **"Also changed in this folder"**: files git shows changed since the window's base that no edit call of this session named. These are shell commands (a formatter, `sed`, codegen), another agent, or the user. They're shown with that wording, never claimed for the agent.
  - In an **own copy** (`claude --worktree`, or a subagent's `worktreePath`), the worktree's diff against its base is the agent's. It is labelled "in its own copy · `worktree-…`".
- **RV4. Diff stats come from plumbing only.**
  - `diff-index --numstat --no-ext-diff --no-textconv <base> --` for the worktree against the base (the S1p fix, extended to `--numstat`).
  - `log <base>..HEAD` for commits.
  - The repo watcher's cached `status --porcelain=v2` for untracked files, shown with their size and never read for line counts.
  - The base is:
    - the checkpoint's `HEAD`;
    - else the session's `spawn_head` (Phase 1, Task 12);
    - else, for a worktree session, `worktree-state.originalHeadCommit` (C§3).
- **RV5. Line-ending-only files are flagged, never fixed** (RS rec. 7). A file whose changes vanish under `--ignore-cr-at-eol` shows the chip "line endings only". Task 4 first proves that `diff-index` honours that flag without touching the index.
- **RV6. Approve is Kaava's own mark.** It:
  - acknowledges the Done alert (the status model's "seen");
  - writes the checkpoint (RV2);
  - turns the card calm: "✓ Reviewed 14:10".

  It touches no git and no file. The Build Map may later show it as evidence ("reviewed in Kaava").
- **RV7. Ask for changes is a composer send to one recipient.** The user's note goes through the controller plan's M1.1 primitive (MC2's checks, MC3's hold for a Working agent, MC5's receipt), unchanged and visible, with no template added.
  - If the tab has **ended**, the button reads **Resume and send**. It runs Phase 1's Resume (its checks, a fresh tab), then holds the note until the new tab is linked and Idle, as the controller plan's MC7 does for a new tab.
  - It never types into a shell tab.
- **RV8. The timeline is captured on events, never on a clock while idle.** It has three tracks:
  1. **Screen frames,** sealed in `state.db`.
  2. **Transcript steps,** built in memory from the transcript when the timeline opens, and **never stored**.
  3. **Git points,** small sealed rows written when the repo watcher reports a change in a session's worktree.

  §2.5 has what is captured, when, its size and its expiry.
- **RV9. A frame is the visible screen only,** in Peek's row-and-run form (the Spy plan's D5), compressed with zstd level 1 and sealed. It is not a full snapshot with scrollback.
  - Under Claude's fullscreen renderer the screen *is* the frame: about 0.8 KB stored (P§3.2).
  - Under the inline renderer, or in a shell, the scrollback is the bulk of a snapshot, and a frame leaves it out: about 1–2 KB.
- **RV10. Frames follow the screens' privacy rules.** Sealed (P1), expired 7 days after capture (P3, by each frame's own time, so a session that has run for 9 days keeps only its last 7), cleared by Clear (P4), never captured for a tab whose screen isn't saved (P5) or under a restore mode other than *Tabs and screens*. By default **only agent tabs** (Claude) get a timeline. Shell tabs are an opt-in per project (question 6).
- **RV11. The review reads at open, not continuously.** The review is assembled by the supervisor when a card expands, cached by (transcript length, `HEAD`, the watcher's change counter), and dropped when the card collapses. The only always-on cost is the frame and git-point capture of RV8.

## 2. Design

### 2.1 The expanded card

The rail is 300 px wide (284 px under 1600 px). The review fits that width. Long lists cap and say how many more there are. A timeline frame opens beside the rail in a Peek-style popover (420 × 264, the dark island), so the rail never widens and the terminal never refits.

```
┌ ② S02 · Lint fixes ─────────────── ✓ Done 14:02 ┐
│ Asked  "Fix the lint errors in src/reader and   │
│         keep behaviour…"  · 2 more prompts ▸    │
│ Changes  5 files  +142 −37   in the shared copy │
│   Edited by S02                                  │
│   src/reader/progress.ts        +88 −20         │
│   src/reader/state.ts           +31 −9          │
│   src/reader/index.ts           +4  −1  ⚠ also ③│
│   Also changed in this folder (not by S02's edit │
│   tools)                                         │
│   package-lock.json             +19 −7          │
│   1 new file, untracked · 4.2 KB                 │
│ Checks  Tests 877 passed · pnpm test · 13:58    │
│         stale: 1 edit after the run             │
│ Risks   ◎ src/reader/index.ts also edited by ③  │
│         ◇ 1 subagent lost when the session ended │
│ Timeline ●──|─|─●──✓──◇──|──●──────●  [◀ ▶]     │
│ [Approve]  [Ask for changes]  [Open]            │
└──────────────────────────────────────────────────┘
```

- **Header:** the terminal chip, Claude's own title (the `ai-title`, labelled as Claude's in its tooltip), and the state with the time of the turn end, or "Ended 14:02 · exit 0".
- **Asked:**
  - the window's first and last prompts, each capped at 500 characters (the brief's cap) and shown at two lines with an expander;
  - "N more prompts" when there are more.

  Read from the transcript when the card opens, held in memory only (D11).
- **Changes:** RV3's two groups. Each file shows +/− from `--numstat` (binary: "binary"; renames as `old → new`). At most 8 rows per group are shown, then "+N more" (at most 100 in memory). Chips:
  - "line endings only" (RV5);
  - "⚠ also ③", another session's chip (from the radar plan's touch index);
  - "new".
- **Checks:** the latest check per runner seen in the window for this session's worktree (the Spy plan's `checks`):
  - its command, tab and time;
  - "stale: N edits after the run" when edit calls or a dirty change came after it.

  "No tests seen in this review" when none ran. Never "passed" without a run.
- **Risks** (§2.4): each one line, with its glyph from the status vocabulary and its evidence in the tooltip. None means the line reads "None found", with what was checked in its tooltip.
- **Actions:**
  - **Approve** (A);
  - **Ask for changes** (C), which opens the composer with `To:` set to this session and the field empty, and goes back to the card after the send;
  - **Open** (Enter).

  Keyboard: ↑/↓ moves between sections, ←/→ scrubs the timeline when it has focus.
- **States of the card:**
  - **Done:** unreviewed; the Review chevron.
  - **Reviewed:** a calm ✓ and the time; collapsed to the normal card.
  - **Changes asked:** Sent, then Delivered, then Working again, from the receipts.
  - **Ended:** as Done, plus "Resume and send".

### 2.2 The timeline strip

- **One track** with event glyphs on real time, the window's span:
  - ● a prompt;
  - | a tool call (thin);
  - ◐ a subagent start, ✓ / ◆ its end;
  - ✓ / ◆ a test or build result;
  - ◇ a commit;
  - ◎ a Needs-you;
  - the frame ticks under the track.
- **Scrubbing** (drag, ←/→, Home/End) moves a cursor. The popover beside the rail shows:
  - **the frame nearest before the cursor,** with its time;
  - **the step at the cursor** ("Edit `src/reader/state.ts`", "Ran `pnpm test` · 877 passed", the prompt's first line), capped as the Spy plan's D4 says;
  - **the git point nearest before it:** "HEAD `a1b2c3d` · 2 commits since start · 4 files changed", with its top files and +/−.
- **Live while the agent works:** a new event appends to the strip. The popover never covers a terminal that needs input (the Spy plan's Peek rule): it opens over the rail's side of the stage, or not at all.
- **Static drawing:** no animation. A cursor move redraws one popover; the strip itself redraws only when an event is added.

### 2.3 Where each section's facts come from

| Section | Source | Read when | Stored |
|---|---|---|---|
| Asked | the transcript's `user` records in the window (C§7's prompt filter) | card open | no (memory) |
| Edited by | the Spy tailer's `ToolUse` events of the session and its children, in the window | live (the radar's index) and at open | no |
| Diff stats | `git.rs`: `diff-index --numstat` (twice with RV5), `log`, the watcher's cached status | card open; cached | no |
| Checks | the Spy plan's `checks` for the worktree, filtered by session and window | live | no (memory, as the Spy plan) |
| Risks | §2.4 | card open | no |
| Checkpoint | Approve | Approve | `reviews` (plain: ids, offsets, times) |
| Frames | the engine's visible screen | RV8's events | `timeline_frames` (sealed) |
| Steps | the transcript, a forward pass with the brief's prefilter | timeline open | no |
| Git points | the repo watcher's `Repo` changes | each change, coalesced | `timeline_git` (sealed) |

### 2.4 Risks, with their evidence

| Risk | Evidence | Shown as |
|---|---|---|
| **Conflict or operation in progress** | the repo's `op` or `conflicted` (state files, no spawn) | ◎ "Merge conflict in 2 files" |
| **Background work lost** | the brief's lost async `Agent` calls; the Spy's Lost children; an interrupted tool call (`toolDenialKind: "interrupted"`) | ◇ "1 subagent lost when the session ended", "1 tool call interrupted: outcome unknown" |
| **Files another agent also touched** | the radar plan's touch index: the same file named by another session's edit calls (same folder), or changed in another worktree too (a later merge overlap) | ◎ "`index.ts` also edited by ③ in the shared copy" / ○ "also changed in ④'s own copy: merging both may conflict" |
| **Edits outside its own copy** | an isolated session's edit call whose `file_path` is outside its worktree root | ◎ "edited the shared copy: `src/x.ts`" |
| **Checks** | no run after its last edit; the last run failed; a run is stale | ○ "No tests seen after the last edit" / ◆ "Tests 2 failed" |
| **Line endings only** | RV5 | ○ "3 files changed only in line endings" |
| **Shared stash changed** | the line count of the common git dir's `logs/refs/stash`, read directly, at the window's start and now (S9) | ○ "the shared stash changed during this session (0 → 1)" |
| **Uncommitted work in a shared copy** | Edited-by files still dirty | ○ "4 of its files are uncommitted in the shared copy" |
| **A failed subagent** | the Spy's Failed children | ◆ "1 subagent failed" |

Each risk names its evidence and its limits in the tooltip ("seen in both transcripts; Kaava can't tell whether the edits conflict"), as DESIGN §7c asks of warnings.

### 2.5 What is captured, when, its size, sealing and expiry

**Frames** (`timeline_frames`: session key, `seq`, `at`, `trigger`, `cols`, `rows`, sealed `Kind::Frame`):

| Trigger | When | Notes |
|---|---|---|
| Turn end | the session settles Done or Idle after Working (the signals model's settled state, 300 ms hold) | the frame that matters most; never thinned |
| Needs you | it settles Needs you | never thinned |
| Prompt sent | 1 s after an Enter that followed printable input (the supervisor sees the user's bytes; the controller plan's draft tracker) | thinned second |
| Working | at most one every **60 s** while Working, and only if the output counter moved since the last frame | rides the saver's deadline scan (Phase 1, Task 7's `Schedule`); no new thread, no new timer kind while idle; thinned first |
| Exit | the session ends | never thinned |

- **Cost per frame:**
  - under the session lock: the visible grid copied, ≤ **0.5 ms** (the Spy plan's A8 budget for Peek's frame);
  - off the lock, on the persistence thread: rows and runs built, zstd, GCM and the insert, ≤ **1 ms**.
- **Size:** about 0.8 KB for a Claude fullscreen frame (P§3.2), up to about 2 KB for a busy 120 × 30 colour screen, at most about 8 KB for a 200 × 60 worst case.
- **Budget:** a session that works for an hour without stopping makes ≤ 60 working frames, plus its events: **≤ 150 KB an hour**, typically ≤ 60 KB.
- **Caps:** ≤ **4 MiB per session** and ≤ **32 MiB in all**, separate from Phase 1's 64 MiB of screens. Past a cap, thinning drops, oldest first:
  1. working frames down to one per 5 minutes;
  2. then prompt frames;
  3. then whole ended sessions.

  Turn-end, Needs-you and exit frames go last.

**Git points** (`timeline_git`: session key, `at`, sealed `Kind::GitPoint`):
- When the repo watcher sends a change for a worktree that holds a linked live session and either `HEAD` changed or the dirty counts changed. At most **one per 30 s per worktree**, and the last change in a quiet spell is always kept.
- Each point holds: `HEAD`, the branch, the commit count since the base, the dirty counts, and the top 20 changed paths with +/−.
  - The paths and counts come from **one** `diff-index --numstat`, run only at a **turn end** (at most one per worktree per 60 s, idle priority).
  - Points between turn ends carry counts only, from the cached status.
- About 0.3–2 KB each.

**Transcript steps:** never stored. Built when the timeline opens, by a forward pass over the window's part of the transcript, through the brief's prefilter (`tool_use`, `tool_result`, `task-notification`, `compact_boundary`), held in memory while the card is open, ≤ 2 000 steps (older ones folded into counts). If the transcript is gone (Claude's 30-day cleanup, or moved and not found), the steps track says so, and the frames and git points still show.

**Reviews** (`reviews`: session key, conversation id, transcript offset, `HEAD`, `at`): plain under P2 (ids, offsets, times). No note is stored: Ask for changes goes into the terminal, and Claude's transcript holds it.

**Sealing and expiry:**
- `Kind::Frame = 6` and `Kind::GitPoint = 7` are new kinds in `seal.rs`, under the same day keys.
- Expiry runs with Phase 1's daily pass: frames and points older than 7 days by their own `at`. A session's rows go with the session.
- Clear this tab and Clear all delete them, with `secure_delete`, `wal_checkpoint(TRUNCATE)` and `incremental_vacuum`, as Phase 1 Task 9 does.
- Key rotation on Clear all covers them, because they're under the same keys.
- **Customize → Saved screens** gains one line: "Timelines: kept 7 days, 3.1 MB" and a per-project "Keep timelines in <project>" toggle (default on for agent tabs).

---

## 3. Gates (V1–V12, on top of the Spy plan's A/R gates, the controller's C1–C4 and Phase 1's E gates)

Measured in Task 0 (the baseline: the Spy plan's head with build/test facts) and again in Task 10, with Phase 1's harness: medians of 4 rounds, the baseline and new bins alternated. Points are % of one core.

| # | Gate | Budget | How |
|---|---|---|---|
| V1 | **CPU, whole app,** the Spy plan's `spy` case (8 Claude stand-ins, a tool call every 2 s, turn ends every 60 s) with timelines on | supervisor ≤ baseline **+ 0.15** points; UI **+ 0.0** with no card open, ≤ **+ 0.2** with one card open and live | `ui-perf.ps1 -Case spy -Rounds 4`, alternated bins; harness cases: `review` (no card open), `reviewcard` (one card open and live) |
| V2 | **Idle costs nothing.** 8 linked stand-ins at their prompt, 60 s; a card expanded and idle | **0** frames, **0** git points, **0** git spawns, **0** transcript reads; supervisor context switches/s ≤ baseline + 1; UI 0 frames (K2) | the timeline's counters (test hook); `idlewake` |
| V3 | **Capture cost** | a frame under the lock ≤ **0.5 ms** p99; off the lock ≤ **1 ms** median; echo within G3 while capturing (idle p95 ≤ 1 ms, p99 ≤ 5; flood p95 ≤ 15, p99 ≤ 50) | `kaava-state-bench --timeline` (new mode); `kaava-echo-bench --scenario flood` with timelines on |
| V4 | **Wakeups** | the number of supervisor wakeups with timelines on equals the number without, plus the frames taken (no wakeup without a frame); 0 timers armed for a session at its prompt | the saver's wakeup counter, a 10-virtual-minute test |
| V5 | **Storage** | ≤ **150 KB** per working session-hour (A1's load, 1 h compressed to 6 virtual minutes); ≤ 4 MiB per session and ≤ 32 MiB in all, thinned in the stated order; E16's write volume still ≤ 400 MB an hour | the store's counters; the thinning test |
| V6 | **Review latency** | card click → the review drawn: p95 ≤ **300 ms** cold (a 64 MiB transcript, the *large* fixture with 200 dirty files, 4 git spawns), ≤ **50 ms** cached; the card's shell appears at once (≤ 16 ms) with sections filling in | e2e with a UI mark (`kaava:review`); harness case: `reviewbig` (the gate's own fixture: a 64 MiB transcript at its prompt in `review_load.py`'s large repository with 200 dirty files; `reviewlag` is the light probe) |
| V7 | **Scrub latency** | a cursor move → the popover's frame and step shown: p95 ≤ **50 ms**; 0 git spawns while scrubbing (points are stored) | e2e; harness case: `reviewscrub` (a 20-step scrub of an open card's strip, and its git spawns) |
| V8 | **Read-only** | S1 (the `.git` tree byte-identical, `index` bytes and time included) across every review path and every capture, with stale files present (S1p's trap); the fake Claude folder unchanged (A5); no write call in the review module (S5s extended) | `harness.py run` with the review stand-in; `spy_readonly.rs` extended |
| V9 | **Privacy** | a marker string in a screen, a prompt, a tool input and a file name: **0** plaintext occurrences (UTF-8 and UTF-16LE) in `state.db`, `-wal`, `-shm`, `supervisor.log`; after Clear and after expiry, also 0 occurrences of any 32-byte window of the cleared ciphertexts (E8 extended); no transcript text in any row beyond the brief's caps (E9 extended); P5 off → 0 frames | `state_privacy.rs`, `claude_brief.rs` extended |
| V10 | **Honest review** (the matrix in Task 6) | **0** files claimed for the wrong group; **0** "passed" without a run; **0** risks without evidence; unknown shown as unknown | unit tests over fixtures and scratch repos |
| V11 | **Ask for changes is safe** | the controller's C1 matrix through this button: **0** bytes typed into a refused case; an ended tab → Resume, then held until Idle, never typed into the old tab | e2e with the fake Claude |
| V12 | **UI weight** | main bundle **+ ≤ 1.0 KB** gzip JS, **+ ≤ 0.5 KB** CSS (the chevron, the Reviewed state); lazy chunks: `review` ≤ **8 KB** gzip, `timeline` ≤ **6 KB**, each measured alone; an expanded card ≤ **250** DOM nodes, K6 held; K11 (tokens only, no infinite animation) | `vite build` sizes; a DOM count test |

**First figures, 2026-11-27** (the Phase 1 plan, "The harness's new gates"; 2 rounds on a PC that was not quiet: first figures, not verdicts): **V1** (`review`, a turn ending every 60 s, against `edits`, the same worktrees with no turns; 4 rounds in one series): supervisor **+0.21**, UI **+0.76** (uiCdp +0.62), no card open: **FAIL**, both. **V6** (`reviewlag`, light: the stand-ins' small reviews) cold 240 and 531 ms, a card seen before 266 ms median: **FAIL** even light. V7 and V1 with a card open are not measured yet.

**Fixed since** (branch `sup-gates`, `c5e8ec5`; the Phase 1 plan, "The supervisor's gates"): **V1** supervisor half: the turn ends' git spawns' threads +0.25 → +0.02 % over `edits` (a round reads once per worktree and start commit, not per tab; the case's medians are noise-bound). **V6** light: cold 51 and 65 ms, seen before median 143 ms, p95 481 ms (the four git reads at once; the window parsed only where a prompt may be). The UI half of V1 is the `ui-cost-3` lane's.

**The UI's third pass, 2026-11-27** (the Phase 1 plan, "The UI's regressions, a third pass"): a turn-end wave costs the page little (2.3 ms a second more of its main thread over 15 s). The review load has radar banners of its own (L2s that come and go), made cheap by the radar's fix. **V1** (2 rounds, head and fix in one series): head +1.96, fixed **−0.06** (uiCdp +0.28): PASS within the noise; its cause on the head is not pinned down further, so worth a quiet repeat.

**Measured 2026-11-28 (quiet round)** (main `bf1b317`, bin `perftest-bf1b317`; the conditions, foreground record and folders are in the Spy plan's Task 13, "Measured 2026-11-28 (quiet round)"; 4 rounds, `review` and `edits` in one series on the head):

| # | Case | Budget | Measured | Verdict |
|---|---|---|---|---|
| V1 supervisor | `review` against `edits`, no card open | ≤ +0.15 | `review` 4.17 (4.08-7.12) against `edits` 4.97 (4.86-5.15): **−0.80**. The named round: 4.87 against 4.92 | **PASS** |
| V1 UI | the same | +0.0 | `review` 5.92 (4.16-6.94) against `edits` 5.41 (5.33-5.77): **+0.51**; uiCdp 5.62 against 5.25 (+0.37). The extra rounds: −0.31 (trace) and +0.60 (named) | **FAIL** |
| V2 | `idlewake`, 9 shells, 60 s (supervisor half) | 0 wakeups from timelines | `kaava-saver` and `kaava-timeline-git` at 0; the supervisor in all 0.057 a second | **PASS** (a card expanded and idle: not measured) |
| V6 (light) | `reviewlag`, 4 runs × (1 cold + 4 "seen before") | cold p95 ≤ 300 ms; cached ≤ 50 ms | cold 309.5, 64.5, 77.1, 310 (median 193, p95 **310**); seen before median 65.4, p95 **267** | **FAIL**: cold by 10 ms, cached clearly |
| V12 | `pnpm k7` | `ReviewCard` ≤ 8 KB, `Timeline` ≤ 6 KB | ReviewCard **5.82**, Timeline **2.54** (`timeline` 1.78); main within K7 | **PASS** |

- **V1 UI, likely cause:** the trace doesn't show it on the page's main thread. `review` and `edits` each spend 21.1 ms a second there, with timeline renders at 0.08-0.12 a second. The case's own spread (4.16-6.94) is as wide as the effect, and the extra rounds disagree (−0.31, +0.60). So it is probably the compositor and GPU processes or noise, not JS. A profiled pair would tell. Round 4's `review` ran as the screen recorder started (01:41). Trace: `perf-trace-cpu\run-review-perftest-bf1b317-r1.trace.json`.
- **V6, likely cause:** the two 310 ms colds are each run's first card, with the review chunk loaded then. "Seen before" is still not the cached path in this load: a stand-in's transcript grows every second, and its length is in the cache key. The gate's own case (a 64 MiB transcript, the *large* fixture) is still not in the harness.
- **Not measured:** V3, V4, V5 and V7-V11 (their benches and tests; V7 has no probe); V1 with a card open.

**Fixed since, 2026-11-28 (branch `worktree-agent-ac8921a7b9f1507dc`; V6 fixed, awaiting re-measure):**
- **The cause, corrected:** "seen before" never hit the supervisor's cache because RV11 drops it when the card collapses (`marks::Hub::close`), and `reviewlag` closes each card. The key's transcript length is right while a card is open: in this load the stand-ins' subagents write their files every second, so the review's diff really does change.
- **A card seen in the last minute** (`REVIEW_KEEP_MS`, 60 s) draws its last review at once, from the page's memory (`review.ts` `keepReview`/`keptReview`). Then the supervisor's new one replaces it as it comes (`review_open` is sent as before). The supervisor's RV11 is unchanged; there is no timer, and an old copy is dropped when looked at. An Approve of the copy is Kaava's own mark as before (the phone's `seen_to` still refuses a stale one). Test: `review.main.test.ts`, "draws a card seen in the last minute…".
- **The first card:** its chunk (`ReviewCard`, 5.81 KB, unchanged) is fetched in idle time once a card first offers its review (`ReviewSlot.tsx` `preloadCard`), so the click waits for the review only. Test: `ReviewSlot.test.tsx`.

**Measured 2026-11-29 (overnight round)** (main `8c98829`, bin `perftest-8c98829`; the conditions, noise record and folders are in the Spy plan's Task 13, "Measured 2026-11-29 (overnight round)"; `review`, `reviewcard` and `edits` in one series of 4 rounds with `perftest-bf1b317` alternated, then a `-ProfiledPair` series of `edits` and `review` (3 rounds) and one of `reviewcard` and `collide` (2 rounds); `reviewlag`, `reviewscrub` and `reviewbig` 4 runs each):

| # | Case | Budget | Measured (head) | Verdict |
|---|---|---|---|---|
| V1 supervisor | `review` against `edits`, no card open | ≤ +0.15 | the CPU series: 4.98 against 4.73 (**+0.25**); the profiled pair: 4.86 against 4.84 (+0.02); the 7 rounds pooled: 4.86 against 4.76, **+0.10** | **PASS** (pooled) |
| V1 UI | the same | +0.0 | the CPU series: 6.04 against 5.49 (**+0.55**; uiCdp +0.23); the profiled pair: 5.48 against 5.41 (+0.08; uiCdp +0.45); pooled 5.85 against 5.41, **+0.44** (uiCdp 5.62 against 5.14, +0.48). `bf1b317` in the same series, pooled: **−1.19** | **FAIL by the letter**; see the profiled pair below |
| V1 with a card open | `reviewcard` (the first card that offers its review, opened and kept open and live) against `edits` | supervisor ≤ +0.15; UI ≤ +0.2 | supervisor 11.63 (6.89-12.27) against 4.73: **+6.90**; UI 6.28 (5.36-7.07) against 5.49: **+0.79** (uiCdp 6.01 against 5.69, +0.32). Against `review` (the same load, no card): supervisor +6.65, UI +0.24. `bf1b317`: supervisor 6.90 (6.34-17.40) against 4.51, +2.39 | **FAIL**, both |
| V6 (light) | `reviewlag`, 4 runs × (1 cold + 4 seen before) | cold p95 ≤ 300 ms; cached ≤ 50 ms | cold 67.1, 67.8, 137.0, 119.2 (median 93.5, p95 **137**); seen before: 15 probes, median **1.4**, p95 **9.2** ms | **PASS**, both (last round 310 and 267) |
| V6 (its fixture) | `reviewbig`: a 64 MiB transcript at its prompt in the large repository, 200 dirty files | cold p95 ≤ 300 ms; cached ≤ 50; the shell ≤ 16 ms | **not measured:** in all 4 runs the card never offered its review (180 s) | **no figure** (a harness fault, below) |
| V7 | `reviewscrub`: a card's timeline strip scrubbed, End then 20 arrow keys, 4 runs | a move → the frame and step shown p95 ≤ 50 ms; 0 git spawns while scrubbing | 84 moves: median **1.5** ms, p95 **9.1**, the most 9.6. Git spawns over the scrub: 18, 18, 22, 22 (for example `Status` 9, `DiffNumstat` 6, `LogCount` 3) | latency **PASS**; spawns **not shown to be 0** (below) |

- **V1 UI, the profiled pair (where the difference sits):**
  - **On the head,** `review` against `edits` is +0.46 % of a core in the **renderer process**: its main thread (`CrRendererMain`) +0.24, its foreground worker pool +0.20, its compositor thread +0.14. The GPU process adds +0.22 (the driver's thread +0.18, `VizCompositorThread` +0.11). The browser process adds +0.17.
  - **On `bf1b317`,** in the same series, the same comparison is −0.49 in the renderer and −0.19 in the GPU process.
  - The supervisor's threads are level in both (`pty-reader` 2.6-2.9, `claude-spy` 0.5-0.8).
  - **So:** the head's gap is in the renderer, not the supervisor, the desktop or the GPU. But the old bin's gap moves as far the other way, with the same review code on the page except the head's two V6 changes (the kept copy and the idle-time chunk fetch). At this round's noise it can't be told from noise. A small real cost from those two changes is possible; a 6-round profiled pair on a quiet PC would settle it.
- **V1 with a card open, likely cause:** the supervisor recomputes the open card's review while its stand-in keeps working. In this load each stand-in's subagents write their files every second, so the open review's diff really changes, and the review is rebuilt and sent at its 2-a-second cap. In the profiled pair, the supervisor's long-lived threads under `reviewcard` are level with `collide` (`pty-reader` 2.54-2.91, `claude-spy` 0.36-0.69, `tokio-rt-worker` 0.36-0.51): **the +6 points are on threads that start and end between the sampler's 5 s looks** (the process's CPU 9.9-11.6 against its named threads' 3.8-4.2), so each rebuild runs on a short-lived thread. The git processes it starts count in Programs, not here. `bf1b317` costs the same with a card open (9.88 and 11.54 in the profiled pair), so this is the open card's design, not a regression: rebuild the open review only when a file it shows changes (or at most every few seconds while its tab is Working), not at the 2-a-second cap.
- **V6 (light), against the last round:** the fix works. The kept copy draws a card seen in the last minute in about 1.4 ms, and the idle-time chunk fetch took the first card's cold time from 310 to 61-137 ms.
- **`reviewbig`, the harness fault:** the case's one stand-in is the only tab, and tab 1 is shown, so its turn end (written at 07:53:13, a second after the supervisor started) leaves the tab Idle, not Done: a turn end seen in the shown tab is seen. A card offers its review only when its tab is Done or ended (`ReviewSlot.tsx` `reviewable`), so it never does. The fixture itself was built (65 MB of stand-in transcript, the large repository). A fix to the case, not the product: a second tab shown instead (or the stand-in's turn ended after the tab is switched away).
- **V7's spawns:** the window counts every git spawn the supervisor made while the 20 moves ran (about 3 s), and in this load the stand-ins edit files throughout: the repo watcher's `Status` and the open review's own refresh (`DiffNumstat`, `LogCount`, above). The scrub's `TimelineAt` reads stored points; none of the calls seen is one it makes. A case with a quiet load (no edits during the scrub) would show the scrub's own 0.
- **V2** (`idlewake`, 1 round, the supervisor half): `kaava-saver` 0, no timeline thread awake, 0.13 switches a second in all: **PASS**.
- **Not measured:** V2 with a card expanded and idle, V3-V5, V8-V11 (their benches and tests); V12 (`pnpm k7`: ReviewCard **6.53 KB** ≤ 8, Timeline **2.53** ≤ 6, `timeline` 1.79: **PASS**).
- **Results:** `%TEMP%\kaava-overnight\perf-cpu`, `perf-prof`, `perf-prof2` (with `*.threads.jsonl` and `*.trace.json`), `perf-lat`.

**Measured 2026-11-29 (re-measure round)** (main `7b04cd3`, bin `perftest-7b04cd3`; the method is in the Spy plan's Task 13, "Measured 2026-11-29 (re-measure round)"; `reviewbig` 4 runs, the head alone; `review` and `edits` in the X1 series with `perftest-8c98829` alternated, 3 rounds (the fourth paused for the user)):

| # | Case | Budget | Measured | Verdict |
|---|---|---|---|---|
| V6 at its fixture | `reviewbig`: a shell shown, a stand-in whose transcript is 64 MiB at its prompt in the large repository with 200 dirty files; 5 probes a run | cold p95 ≤ 300 ms (4 git spawns); cached ≤ 50 ms; the card's shell ≤ 16 ms | cold **357, 369, 612, 383** ms (median 376; the 612 in the busiest round); its shell **1.2-1.6** ms; **4** git spawns cold. Cached 16 probes **1.6-2.2** ms, the shell 0.6-1.1 ms; git spawns on the cached probes **4, 0, 4, 0** in every run | cold **FAIL**; shell and cached **PASS** |
| V1 supervisor | `review` against `edits`, no card | ≤ +0.15 | head 6.14 (5.51-6.58) against 4.71: **+1.43**; `8c98829` 5.02 against 6.14, −1.12 | **FAIL** by these 3 rounds; the old bin's −1.12 in the same series says this load's supervisor figure moves ±1.5 here |
| V1 UI | the same | +0.0 | head 6.00 against 6.27: **−0.27** (uiCdp 6.26 against 5.71, +0.55); `8c98829` −0.18 (uiCdp +0.43) | **PASS** by perf-sample; over by uiCdp |

- **V6 at its fixture, likely cause:** the cold review waits on its four git reads of the large repository (50 000 files, 200 dirty) and the 64 MiB transcript's window. The shell is drawn at once (1.2-1.6 ms) and the kept copy makes every later open about 2 ms. The four reads come back about 360 ms after the click, so the cold budget needs the reads to run while the card is still closed (when its tab turns Done, say), or a cheaper diff than the four.
- **The cached probes' git spawns (4, 0, 4, 0):** the page draws its kept copy at once, but the supervisor builds the review again on every second open, four git reads each time. The ones in between find its cache. Why every other open, and not every open (RV11 drops the cache when the card closes) or none, isn't explained by this round. It costs nothing on screen; it does cost four git processes every second reopen.
- **The review load's turn-end reads doubled on the head:** in every `review` run, the head starts **8 `DiffNumstat` and 4 `LogCount`** against `8c98829`'s **4 and 2** (the statuses are the same, 88). Each turn-end round now runs twice per worktree, likely `bdec888`'s change (a waiting round goes at once when no tab in the worktree works) adding a round rather than moving one. Worth a look in `timeline/hub.rs`.
- **Still to run (paused for the user):** V6 light (`reviewlag`, 1 run).
- **Results:** `%TEMP%\kaava-remeasure\perf-newall` (`reviewbig`), `perf-x1all`, `perf-x1\c<k>` (the spawn lines).

**Measured 2026-11-29 (evening round)** (main `e8a7424`, bin `perftest-e8a7424`, against `perftest-7b04cd3`; the method is in the Spy plan's Task 13, "Measured 2026-11-29 (evening round)"; `review` and `edits` in the X1 series with `-GitStats`, 2 rounds counted for `review` (round 2 noisy; the third stopped for the user)):

| # | Case | Budget | `7b04cd3` | Head `e8a7424` | Verdict |
|---|---|---|---|---|---|
| V1 supervisor | `review` against `edits`, no card | ≤ +0.15 | 6.14 against 5.37: +0.77 | 7.28 (7.23-7.33) against 5.76 (5.74-5.77): **+1.53** | **FAIL** |
| V1 UI | the same | +0.0 | 5.75 against 5.12: +0.63 (uiCdp +0.36) | 5.62 against 5.36: **+0.26** (uiCdp 5.98 against 5.46, **+0.52**) | **FAIL** |
| V1 git spawns | per `review` run | the turn-end round once per burst | **8** `DiffNumstat`, **4** `LogCount` | **4** `DiffNumstat`, **2** `LogCount` in both runs (statuses 88, as `edits`) | **fixed** (`b9a25c6`): back to one round per burst |

- **V1:** with its git reads halved, the head's `review` supervisor is still 1.5 points over `edits`, in both of its runs (7.23, 7.33). It looks like `collide` (the radar plan's X1): the supervisor higher with no extra git calls to explain it. This round ran no profiled pair to say which threads. Two rounds isn't enough to call it, but the head is above `7b04cd3` in both.
- **Not reached this round:** V6 light (`reviewlag`) and V6 at its fixture (`reviewbig`: is cold now under 300 ms? and are the cached reopens 4, 4, 4, 4 by design, with the cache no longer kept past a close?).
- **Results:** `%TEMP%\kaava-evening\perf-x1` (with each run's spawn lines in `state\supervisor.err`).

**Measured 2026-11-30 (overnight round)** (main `3b3125c`, bin `perftest-3b3125c`, against `perftest-e292a06`; the method, noise and folders are in the Spy plan's Task 13, "Measured 2026-11-30 (overnight round)"; `reviewlag` 1 round; `reviewbig` 2 rounds both bins, then 4 more on the head; `review` and `edits` in the X1 series, 5 rounds; then a 1 s profiled pair, 1 round):

| # | Case | Budget | `e292a06` | Head `3b3125c` | Verdict |
|---|---|---|---|---|---|
| V6 light | `reviewlag`, 1 run (1 cold, 3 seen before, the first card) | cold p95 ≤ 300 ms; cached ≤ 50 | cold 58.8; first card 306.8; seen before 1.0-10.1 | cold **316.7**; first card **305.7**; seen before **1.4-7.8** | cold **FAIL** by 17 ms (one probe); cached **PASS** |
| V6 at its fixture | `reviewbig`, 64 MiB transcript, the large repository; 2 runs (`e292a06`) and 6 (head) | cold p95 ≤ 300 ms (4 git spawns); cached ≤ 50 ms; the shell ≤ 16 ms | cold 300.9, 287.6; cached 1.7-2.4; 4 git spawns every open | cold **347, 291, 603, 296, 290, 290** (median **294**); shell **1.2-1.6** ms; cached **1.6-2.5** ms; git spawns **4** cold and **4, 4, 4, 4** cached | cold **FAIL** by p95 (median under); shell and cached **PASS** |
| V1 supervisor | `review` against `edits`, 5 rounds | ≤ +0.15 | 5.51 against 4.68: +0.83 | 5.41 against 4.76: **+0.65** | **FAIL** |
| V1 UI | the same | +0.0 | 5.43 against 5.75: −0.32 (uiCdp +0.05) | 5.15 against 4.99: **+0.16** (uiCdp 5.35 against 5.11, **+0.24**) | **FAIL** by the letter |
| V1 git reads | per `review` run | one turn-end round per burst | 4 `DiffNumstat` + 2 `LogCount` | **4 + 2** in every run | **PASS** |

- **V6 at its fixture:** cold is now about 290 ms when the large repository is in the file cache. The 603 ms (and the evening's 612) is the first `reviewbig` run of a series, with the repository's 50 000 files cold on disk, as C17's first colds are. With the cache warm, 4 of 6 colds are under 300 and the median is 294. The cached reopens are 4, 4, 4, 4 git spawns, as designed now that no cache is kept past a close, and still draw in about 2 ms from the page's copy.
- **V1, the 1 s profiled pair (`perf-v1prof`, 1 round):** the head's `review` and `edits` have the same named threads (`pty-reader` 2.7-3.0, `claude-spy` 0.37-0.47, `tokio-rt-worker` 0.33-0.42, nothing else above 0.12). Its process CPU in that round was 5.25 against 5.62 (`review` lower). V1's supervisor half is this load's spread plus the turn-end rounds, with nothing named behind it.
- **Results:** `%TEMP%\kaava-night2\perf-left` (`reviewlag`), `perf-rb`, `perf-rbb`, `perf-x1`, `perf-x1b`, `perf-v1prof`.

**The K7 cap for this plan** is V12's row, after the K7 reset the user decided (2026-11-25): its own budget, lazy chunks for everything on demand.

---

## 4. Protocol (additive; behind `welcome.features`)

**`FEATURE_REVIEW = "review"`** (Tasks 3, 5):
- `ClientMsg::ReviewOpen { session_id }` → `ServerMsg::Review { session_id, review }`, then again on each change while it stays open (at most 2 a second); `ClientMsg::ReviewClose { session_id }`.
  - `review`: `window: { from_at, to_at, base, base_kind: checkpoint | spawn | worktree_origin }`, `asked: { first?, last?, more: u32 }`, `changes: { place: shared | own_copy, branch?, edited: [FileStat], also: [FileStat], untracked: [{ path, bytes }], more: u32 }`, `checks: [Check]` (the Spy plan's shape), `risks: [{ kind, text, evidence, files?, sessions? }]`, `state: done | ended | reviewed | changes_asked`.
  - `FileStat`: `{ path, old_path?, added?, removed?, binary?, eol_only?, also_by?: [SessionId], new? }`.
- `ClientMsg::ReviewApprove { session_id }` → `ServerMsg::Reviewed { session_id, at }`.
- `ClientMsg::WatchReviews` → `ServerMsg::ReviewMark { session_id, reviewed_at?, unreviewed_since? }` for every agent session, at once and on each change. The rail uses this for the chevron and the Reviewed state without opening reviews.
- Ask for changes uses the controller plan's `Compose { to: [session_id], text, hold: true }` and its `Receipt`. "Resume and send" sends `ResumeAgent` (Phase 1), then `Compose` to the new session once it is linked and Idle (MC7's path).

**`FEATURE_TIMELINE = "timeline"`** (Tasks 2, 7):
- `ClientMsg::TimelineOpen { session_id }` → `ServerMsg::Timeline { session_id, from_at, to_at, events: [{ at, kind, ref }] }`, then `ServerMsg::TimelineEvent` appends while open. Kinds: `frame`, `prompt`, `tool`, `child_start`, `child_end`, `check`, `commit`, `needs_you`, `turn_end`, `compact`, `git`. `ref` is opaque.
- `ClientMsg::TimelineAt { session_id, frame?: ref, step?: ref, git?: ref }` → `ServerMsg::TimelineAt { session_id, frame?: PeekFrame, step?: { text, at }, git?: GitPoint }`. `PeekFrame` is the Spy plan's `Peek` body (`cols`, `rows`, `lines` with `runs`). `step.text` is capped (D4: 80 for a command, 500 for a prompt) and memory only.
- `ClientMsg::TimelineClose { session_id }`.

Every message goes into `crates/kaava-ipc/fixtures/*.json` with contract tests both ways, and a test that a v1-shaped client ignores them (the Kaava look's Task 2 pattern).

**Schema (one migration, numbered after the Spy plan's and the controller plan's at merge time):** `reviews`, `timeline_frames`, `timeline_git`; settings `timeline_agents` (default on), `timeline_shells` (default off), per project in the existing project-defaults table.

---

## 5. Conventions for every task

As in the Spy plan: paths relative to the repo root; PowerShell 5.1; tests earn their pass (seen failing first, a boundary and a failing case, mutation-checked, each task lists its mutants); existing tests keep their assertions; `$env:CARGO_TARGET_DIR = "$env:TEMP\kaava-review-target"`; `KAAVA_STATE_DIR` and `KAAVA_CLAUDE_CONFIG_DIR` point at scratch folders with `KAAVA_TEST=1`; never the user's `%LOCALAPPDATA%\Kaava`, `~/.claude`, running Kaava or `%TEMP%\kaava-test`; **no real Claude runs** (the fixtures and the fake Claude cover every test; the only exception is the hands-on round H-V2, by the user); scratch repos under `%TEMP%\kaava-repo-safety` through the harness's guards; commit per task with an "As built" note.

---

## 6. Tasks

### Task 0: Baseline and harness
**Files:** `crates/kaava-supervisor/tests/helpers/fake_claude.rs` (`turn` command: busy, a few tool calls, idle; `edit <path>` writes the file and the `Edit` record), `src/bin/kaava-state-bench.rs` (a `--timeline` mode), `scripts/ui-perf.ps1` (the `spy` case with turn ends), this plan ("Baseline").
**Built:** the fake Claude's turns and edits; the bench mode; the baseline V1–V4, V12 at the branch point.
**Mutants:** the `Edit` record written before the file; a turn that never settles. **0.75 h.**

### Task 1: The frame builder and codec
**Files:** `crates/kaava-supervisor/src/timeline/frame.rs`; reuses the Spy plan's `peek.rs` row builder (moved into a shared `screen_rows.rs` if Peek has merged; else built here and reused by Peek).
**Built:** the visible grid copied under the lock; rows and runs outside it; zstd level 1; `seal(Kind::Frame)`; the reverse for `TimelineAt`. The alternate screen when the program is on it.
**Tests:** a differential against `kaava-engine-dump`'s text for every snapshot fixture; SGR runs; wide glyphs; the round trip byte-exact; the lock time. **Mutants:** the frame built under the lock; the scrollback included (the size test fails); the frame stored plain (V9's grep). **0.75 h.**

**As built (2026-11-26, lane V-A):** `crates/kaava-supervisor/src/timeline/frame.rs`. Peek has not merged, so the row builder is built here, for Peek to reuse.
- **Under the lock,** `Grid::copy` clones the visible grid's cells and the cursor, nothing else: 48 µs median and 90 µs p99 at 120 × 30 in a debug build (V3's budget is 0.5 ms).
- **Off the lock,** `Frame::build` makes the runs. A run is a first column, a width in cells, a style and its text. A wide glyph is one char over two cells, and a combining mark joins the char before it. A zero-width cell with content of its own (P7) is a run of its own, so every run's first char starts a cell. Default blank cells are left out, and a gap between runs is blank.
- **A style** has fg and bg (default, an index or RGB) and seven attributes: bold, dim, italic, underline, inverse, strikethrough and hidden. Underline colours, links, blink and overline are not kept.
- **The encoding** (`Frame::encode`, `ENCODING = 1`) is a style table, then each row's runs as varints. `decode` refuses anything cut short, out of range or left over.
- **Sealing:** `frame::seal` / `frame::open` use zstd level 1, then `Kind::Frame` (6) for the row's id. `Kind::GitPoint` (7) is reserved in `seal.rs` too. The plain Debug output shows counts only, never text.
- **Measured stored sizes** (encoded → sealed) at 120 × 30: `claude-like` 1 941 → **464 B**, `flood-tail` 2 022 → **426 B**, `torture` 3 341 → **866 B**. At the largest of the three, 60 working frames an hour plus 26 event frames is **74 KB an hour**, under the 150 KB budget. The test holds that arithmetic.
- **Tests (11):**
  - the differential: every fixture's visible screen against `canonical::dump`, cell by cell (text, width, colours, attributes);
  - runs for SGR colours, wide glyphs and combining marks;
  - a zero-width cell;
  - the alternate screen and a hidden cursor;
  - no scrollback (5 000 history lines: the top visible row is in, the row above it out);
  - the byte-exact round trip;
  - damaged input refused, with the boundary (a run ending at the last column decodes, one cell more is refused);
  - no plaintext in a sealed frame (UTF-8 and UTF-16LE), and opening as another row, format or kind is Damaged;
  - the hourly budget;
  - Debug without text;
  - the lock time.
- **Mutants (9):** each was killed except where noted.
  - scrollback included;
  - stored plain;
  - a wide glyph's second half kept;
  - underline dropped;
  - decode accepting a run one cell past its row;
  - trailing blanks kept;
  - a zero-width cell joined to the run before it (it survived at first; `a_zero_width_cell_keeps_its_column` was added and kills it);
  - the cursor kept while hidden;
  - bytes left over accepted.
- **Not killed by a test:** "the frame built under the lock". The types keep it apart, since `Grid` holds cells and only the state thread calls `Frame::build`. Even with the build moved under the lock, the copy stays well inside 0.5 ms, so a timing test cannot tell the two apart.

### Task 2: Capture, storage, thinning, expiry and Clear
**Files:** `timeline/capture.rs`, `timeline/store.rs`, `state/migrations/000N_timeline.sql`, `state/expiry.rs`, `state/saver.rs` (the working-frame deadline in the existing scan), `seal.rs` (`Frame`, `GitPoint`), `server.rs`, `messages.rs` (`FEATURE_TIMELINE`, the events).
**Built:** §2.5's triggers and caps. The git point from the repo watcher's `Repo` message, coalesced. The turn-end `diff-index --numstat` through `git.rs`. The thinning order. Expiry by `at`. Clear (one tab, all) with the checkpoint and vacuum. P5 and the restore mode respected **at write time** (the review fix of Phase 1: a frame taken before "don't save" and written after it is dropped).
**Tests:** each trigger on a virtual clock; nothing captured at a prompt for 10 virtual minutes (V2, V4); a working session: one frame a minute, none when the screen didn't change; thinning keeps the turn-end frames; caps; expiry at 7 days by frame time on a live session; Clear; P5 off → 0 frames; the git point coalescing (10 changes in 10 s → 1 point, the last kept).
**Mutants:** a timer armed while idle; working frames every second; the turn-end frame thinned first; expiry by session end instead of frame time; Clear keeping frames; P5 ignored; the numstat run on every change instead of at turn ends. **1.5 h.**

**As built (2026-11-26, lane V-A): frames only.** Git points, the turn-end `numstat`, and the `FEATURE_TIMELINE` protocol (`messages.rs`, `server.rs`) are not built yet. The migration creates `timeline_git`, and expiry and Clear already cover it, but nothing writes to it.
- **The migration:** `state/migrations/0002_timeline.sql`, migration **2**, lane V-A's number. It is renumbered at the merge if V-B's `reviews` migration lands first.
  - It adds `timeline_frames` (plain columns: the session, `seq`, `at`, `trigger`, `cols`, `rows`, `key_id`, `format`, `raw_len`; the sealed `data`), with an index on `at`.
  - It adds `timeline_git` (the same shape, for later).
  - It adds two `projects` columns: `timeline_agents` (default 1) and `timeline_shells` (default 0). These are the per-project switches; nothing sets them from a client yet.
  - Both tables `ON DELETE CASCADE` from `sessions`.
- **Capture** (`timeline/capture.rs`) is pure, on the caller's clock.
  - The phase is read as the desktop reads it: a spinner title means working; otherwise a hidden cursor means Needs you; otherwise idle.
  - Turn end (working → idle) and Needs you (a change into it) are taken at once.
  - A prompt frame is taken 1 s after an Enter that followed printable input. Escape sequences such as arrows are not typing.
  - A working frame's deadline is armed only by output while the session works, at the later of (the last frame, the start of work) + 60 s, and only if output moved since the last frame.
- **Wiring** (`session.rs`):
  - The captures live in `SaveTimers`' state, and their deadlines join the saver's own (`SaveState::next` / `deadline`). No new thread or timer.
  - Settled signals (`pump_signals_for`, the 300 ms hold) feed the phase.
  - `send_input` feeds the prompt; `SaveTimers::exited` takes the exit frame.
  - Under the lock, `take_frame` only settles the engine and copies the grid. The state thread builds, seals and writes the frame.
  - A tab keeps a timeline by its project's default for its kind (agent on, shell off), looked up in the spawn's existing `store.exec`. A continued shell (`reopen`) keeps none for now.
  - `SessionManager::timeline_frames()` counts the frames taken.
- **Store** (`timeline/store.rs`):
  - At write time a frame is written only if all hold: the session's `save_screen` is on (P5), the restore mode is *Tabs and screens*, and its project keeps timelines for its kind of tab.
  - Caps (`policy::TIMELINE_SESSION_CAP` 4 MiB, `TIMELINE_CAP` 32 MiB): over a cap, thinning brings the total down to 90 % of it, so it runs once in a while. The order is:
    1. working frames within 5 min of the last kept one;
    2. prompts;
    3. (for the total only) whole ended sessions, first ended first;
    4. then by age.
  - Expiry runs in Phase 1's daily pass (`expiry::run`), by each frame's own `at`, after `min(7, retention_days)` days. The boundary is exclusive. The `min` exists so a frame never outlives its day key. Frames are not resealed: each expires before its key does (key deletion is retention + 1 day).
  - Clear this tab (`expiry::clear_session`, also reached by "Don't save this tab's screen") and Clear all (inside its transaction, before the key rotation) delete them, then truncate the WAL as before.
- **Storage against V5:** at the measured sizes (Task 1: 0.43–0.87 KB a frame), an hour of work is at most about **74 KB** (60 working frames plus events, at the largest fixture's size); a claude-like screen gives about 40 KB.
- **Tests (18 new, all in `--lib`):**
  - `capture` (9, the ninth: triggers round-trip as numbers):
    - the phase rule;
    - one frame a minute and the turn end;
    - none without output;
    - the 60 s boundary (1 ms early not due);
    - 10 virtual minutes at a prompt arm nothing;
    - Needs you and turn end only on the change;
    - the prompt's 1 s boundary, Enter alone, arrows;
    - a prompt moving the next working frame.
  - `store` (6):
    - round trip, seal and damage per plain column;
    - write-time P5, restore mode, and per-project agent/shell;
    - the session cap at its boundary and its order;
    - the total cap taking an ended session first;
    - expiry by frame time on a live session, at the 7-day boundary, with a shorter retention;
    - Clear this tab, Clear all, and a removed session.
  - `session` (3):
    - a turn end, Needs you, prompt (on the saver's own thread, waited for at most 10 s) and exit, the turn-end frame holding the screen of that moment;
    - a shell tab and an unsaved tab take nothing and arm nothing;
    - 600 one-second redraws at a prompt arm nothing.
- **Mutants (20; 19 killed):**
  - capture:
    - a deadline armed while idle;
    - working frames every second;
    - a turn end from Needs you → idle;
    - the prompt frame at the Enter instead of a second later;
    - no exit frame;
    - the turn-end frame not taken at the trigger.
  - P5 and settings:
    - P5 ignored at write time;
    - P5 ignored at capture time;
    - the restore mode ignored;
    - shell tabs on by default.
  - thinning:
    - every trigger treated as a working frame (turn ends thinned first);
    - prompts before crowded working frames;
    - ended sessions never first;
    - thinning at exactly the cap.
  - expiry:
    - by session end instead of frame time;
    - 1 ms late at the 7-day boundary;
    - the 7 days not shortened by a shorter retention.
  - Clear:
    - Clear this tab keeping frames;
    - Clear all keeping frames.
  - **Survived (equivalent):** a working frame taken with no output since the last frame. Its check in `due` is redundant: the deadline is armed only by output after the last frame, and any frame disarms it. It is kept as a second guard.
- **An existing test changed:** `db.rs`'s `a_new_file_is_at_the_latest_version_with_every_setting` now expects version 2 and the two new tables. Adding a migration has to change it.

### Task 3: The review assembler
**Files:** `crates/kaava-supervisor/src/review/mod.rs` (pure: inputs in, `Review` out), `review/sources.rs` (gathers the transcript window, the touch index, the cached repo state and the checks), `agents/claude/` (the window's prompts: reuses `transcript.rs`'s reader and the brief's prompt filter).
**Built:** RV2's window from the checkpoint; RV3's groups; RV4's base selection; §2.4's risks; the cache key (transcript length, `HEAD`, the watcher's change counter); one assembly at a time, on a below-normal thread; the card's shell answered first, sections as they're ready.
**Tests:** see Task 6's matrix (the pure half is here). **Mutants:** the git diff claimed as the agent's in a shared copy; the base taken from spawn when a checkpoint exists; risks computed from the wrong session's index; the cache not invalidated by a commit. **1.75 h.**

**As built (lane V-B, 2026-11-26):**
- **`review/assemble.rs`** (pure: `Inputs` in, `kaava_ipc::review::Review` out), **`review/sources.rs`** (the facts), **`review::review`** in `review/mod.rs` (gathers, assembles, caches; one at a time on a below-normal thread).
- **The radar's index, through a trait of the review's own:** `sources::Touches { fn touched_files(&self, session) -> Vec<TouchedFile> }`, implemented for `crate::radar::Radar` (the radar lane's `894888e`, merged here) and for tests' own. The server passes `manager.radar()`.
- **"Edited by" joins two sources**, as the radar lane advised: the radar's `touched_files` (still dirty, with `also_by` / `also_elsewhere`) and the window's own edit calls read from the transcript (`Write`, `Edit`, `MultiEdit`, `NotebookEdit`; the lead's and each subagent's `subagents/agent-*.jsonl`, marked with the meta's description), so a file the agent edited and then committed (dropped from the index) is still claimed. A path is matched case-insensitively, relative to the worktree's root; an edit outside the root is the "edited the shared copy" risk for an isolated session.
- **Git, four reads at card open** (`git.rs` only): `diff-index --numstat` twice (RV5), `rev-list --count`, `status --porcelain=v2` (untracked files with their size, never read; uncommitted files; conflicts). The operation from the state files, the stash from its reflog. No base (a shell tab, a tab started before Task 12's `spawn_head`, no Approve) is said: `changes.unknown: no_base`, git not asked.
- **The window:** a checkpoint of another conversation (a `/clear` since) is dropped; the base is the checkpoint's `HEAD`, else `spawn_head`, else `originalHeadCommit`; own copy when Kaava isolated it or the transcript has a `worktree-state`.
  - *Update (robustness lane):* a card opened the moment a Claude tab had started said "no commit to count from" for as long as it was open (two kaava-native runs). `spawn_head` was read by git on a thread after the spawn returned, so a review built in those moments found no base, and its cached copy (keyed on nothing that changes then) was served until the card closed. It is now read from the git folder's files (`repo::GitFiles`, as Approve reads `HEAD`; no process) and handed to the state thread before the spawn returns. `tests/review_marks.rs`: `a_card_opened_at_once_after_the_spawn_counts_from_the_tabs_head`. The words stay: with no base for the other reasons (a shell tab, a tab from before Task 12, a repository with no commit yet), "no commit to count from" is true.
- **Cache key** (RV11): the transcript's length, `HEAD` (from the files), the index's write time, the stash count, the touch index's size and latest edit, the mark and the checkpoint's time. The in-process test found the checkpoint missing from the first key (a review after Approve came from the cache): fixed.
- **Protocol:** `review_open { session_id }` → `review { session_id, review }`, again on each Spy change while open, coalesced, at least 500 ms apart and only when it changed; `review_close`. The types in `kaava-ipc/src/review.rs` (§4's shape; `FileStat` gains `also_elsewhere` and `child`; `Asked.missing` and `Changes.unknown` say what is not known; `ReviewCheck` is the Spy's `Check` flattened with `edits_after`). Fixtures `review_shared` and `review_unknown`; bad kinds, places, states and counts rejected.
- **Not built here:** the card's shell answered before the sections (one message); `changes_asked` (it needs the controller's receipts); **checks are always empty**, because the Spy plan's build and test facts (its Task 11) are not built on main: `RepoState.checks` is never filled. The assembler takes them, so H5/H6 run on fixed inputs. The stash's count at the window's start is kept in memory (at Approve, else when Kaava first looks), not in `reviews`: after a relaunch a stash change before the first look is not told.

### Task 4: `git.rs` additions, and S1 for them
**Files:** `crates/kaava-supervisor/src/git.rs` (`Call::DiffNumstat { base, ignore_cr: bool }` = `diff-index --no-color --no-ext-diff --no-textconv --numstat -M [--ignore-cr-at-eol] <base> --`; `Call::LogCount { base }` = `rev-list --count <base>..HEAD`), `scripts/repo-safety/rs_checks.py` (S1's read list gains both), the source tests.
**Built:** both calls with the wrapper's flags; the stash reflog line count read directly from `<common git dir>/logs/refs/stash` (no spawn; a missing file is 0).
**First step (a probe, as S1p was):** on the *small* fixture with stale files, run both calls and confirm that `.git` is byte-identical **and** that `--ignore-cr-at-eol` changes `diff-index --numstat`'s counts on v-eol's `planted-crlf` branch (S6d used `git diff base...head`, two commits; this is the worktree against a commit). If `diff-index` ignores the flag, RV5 uses `diff-tree --numstat --ignore-cr-at-eol <base> HEAD` for committed changes only, and says "line endings: committed changes only".
**Tests:** the argv (through the seam); S1 with teeth; S1w (no porcelain `"diff"`); the flag's effect. **Mutants:** porcelain `diff --numstat` (S1 fails on the index); `--textconv` left on; the stash file written (no: opened read-only, a handle test). **0.75 h.**

**As built (lane V-B, 2026-11-26):**
- **The probe passed: `diff-index` honours `--ignore-cr-at-eol`** for the worktree against a commit (the harness's new **S6i** on v-eol: a worktree on `planted-crlf` against `main` has 800 files with lines changed, all 800 with none under the flag; `real-edit` keeps its 2 lines). RV5 uses `diff-index` twice; no `diff-tree` fallback, and no "committed changes only" wording.
- `git.rs`: `Call::DiffNumstat { base, ignore_cr }` is `diff-index --no-color --no-ext-diff --no-textconv --numstat -M -z [--ignore-cr-at-eol] <base> --`: `-z` added, so a path is never quoted and a rename is `old\0new`. `Call::LogCount { base }` is `rev-list --count <base>..HEAD --`; `rev-list` joins `SUBCOMMANDS`. Both take a full object id only, as `Log` does.
- `git::diff_numstat(repo, base)` runs both and joins them (`join_eol`): a file with no line changed (stat info only, or its mode) is left out, a rename and a binary are kept, `eol_only` only for a file with lines changed and none under the flag. On git 2.51.1 `diff-index --numstat` itself lists no stat-only file (the join's filter is a guard). `git::log_count`; `git::stash_count(common)` reads `logs/refs/stash`'s lines with `File::open` (read-only), no spawn, a missing file 0.
- **S1 with teeth, in cargo:** `tests/review_git.rs` builds scratch repositories under `%TEMP%\kaava-repo-safety\cargo` (`tests/scratch_git/`, the harness's guards: not inside a repository, no overlap with `%TEMP%\kaava-test` or `%LOCALAPPDATA%\Kaava`), makes ten files stat-dirty, runs the three reads and finds `.git` identical; porcelain `git --no-optional-locks diff --numstat` on the same repository then changes `.git/index`, so the test can fail.
- **The harness:** S1's read paths now mirror `git.rs`'s argv exactly (with the first commit as the base), and include `diff-numstat`, `diff-numstat-eol`, `log-count` and the stash reflog read. A new static check, **S1c**, parses `git.rs`'s `Call` enum and `Call::args` and fails on a `Call` with no S1 read path (`rs_checks.S1_CALLS`), or a read path without one of its arguments (an argument given under an `if`, the CR flag, needs one path with it). `CheckIgnore` is exempt, covered by `harness.py watch`. Run: `harness.py run --fixtures small --variants eol --worktrees 1 --no-b5`: 12 PASS, 0 FAIL (S1 small and v-eol with 11 reads each, S6d, S6i, S1c, S1w).
- **Mutants (11, all killed):** porcelain `diff` for `DiffNumstat` (the argv test and, alone, the S1 cargo test on `.git/index`); `--textconv`; the reflog opened for writing (the read-only handle test); the CR flag never passed (the probe test); stat-only files kept; `eol_only` without its lines-changed guard; the range reversed; any revision accepted; a rename's paths swapped; blank reflog lines counted. S1c's own: `-M` dropped from one numstat path, no path with the CR flag, `LogCount` unmapped: each FAIL.

### Task 5: Approve and the review marks
**Files:** `review/marks.rs`, the migration's `reviews` table, `server.rs`, `messages.rs` (`FEATURE_REVIEW`: `ReviewOpen`, `Review`, `ReviewClose`, `ReviewApprove`, `Reviewed`, `WatchReviews`, `ReviewMark`), fixtures, contract tests.
**Built:** RV6; the mark per session; "unreviewed since" after a new turn; marks survive a relaunch (plain rows), and go with the session's rows.
**Tests:** Approve writes one row and acknowledges the Done; a new turn → unreviewed with the new window; a relaunch keeps the mark; Approve on a session with no transcript works (window from spawn). **Mutants:** Approve running any git (a spawn counter); the window not moved by Approve; the mark lost on relaunch. **0.75 h.**

**As built (lane V-B, 2026-11-26):**
- **Migration `0003_reviews.sql`** (numbered after the timeline lane's `0002_timeline.sql` on main d7b18cf; until this branch merges main it is the second migration): `reviews (session_uuid, seq, conversation_id, transcript_offset, head, at)`, one row per Approve, `ON DELETE CASCADE` with its session, plain under P2. `db.rs`'s new-file test now says version 2 and lists `reviews` among the tables (the only existing assertions changed, both by the migration itself).
- **Protocol** (`crates/kaava-ipc/src/review.rs`, its own block in `messages.rs`): `FEATURE_REVIEW = "review"`, offered only with the state database (`persist`); `review_approve { session_id }` → `reviewed { session_id, at }`; `watch_reviews` → `review_mark { session_id, reviewed_at?, unreviewed_since? }` for every agent session at once and on each change. Fixtures `fixtures/review_msgs.json`, `tests/review_contract.rs` both ways, bad values rejected, an older client skips them. `review_open`, `review` and `review_close` arrive with Task 3. The server's feature-list test gained `"review"` in its two `persist` lists.
- **`review/marks.rs`:** `approve`/`latest`/`latest_all` on the rows; `window_offset` (RV2: the checkpoint's offset when it is of this conversation and the transcript still reaches it, else 0: a `/clear` starts a new window); `mark` (reviewed while the transcript's length equals the checkpoint's; unreviewed since the first record after it otherwise, the checkpoint's time when no record has one; never approved: since the conversation's first record); the `Hub` (watchers, the marks told, the checkpoints). `review::approve` reads `HEAD` from the git folder's files (`repo::GitFiles`: `.git` folder or file, `commondir`, loose ref, `packed-refs`, detached), so **Approve spawns nothing**; it answers `reviewed` before the new mark goes out.
- **A new turn after Approve** is seen through a hook on the Spy's publish (`SpyHub::on_change`, wired by the server): a reviewed session's transcript length is compared with its checkpoint (one `stat`, and one read of at most 1 MiB from the offset for the time: `transcript::first_time_after`); an unreviewed one is not looked at again until its next Approve.
- **"Acknowledges the Done alert"** is the client's: `review_mark`'s `reviewed_at` is what the rail turns calm on (Task 7).
- **Tests:** `review/marks.rs` units (the boundary: one byte past the checkpoint is a new turn; a shorter transcript is unreviewed; a new conversation is not covered; no transcript); `transcript.rs` (the first time after an offset, a cut record skipped, a torn line never read); `tests/review_marks.rs`: in process, Approve on a shell tab in a scratch repository writes one row with the real `HEAD` and no offset, `git::spawns()` unchanged, a second Approve a second row, both kept after the store is reopened; refused for an unknown session or with no database; end to end with the real supervisor and the fake Claude: never approved → unreviewed; Approve → `reviewed` then a reviewed mark; a new turn → unreviewed from it; after a relaunch `watch_reviews` still gives the Approve's time. `tests/review_git.rs`: `GitFiles` against git's own answer (loose, packed, linked worktree, detached, outside).
- **Mutants (9, all killed):** `HEAD` read with git (the spawn counter); the window not moved by Approve; `latest_all` empty (the relaunch, in process and e2e); a grown transcript still reviewed; the Spy's change never reaching the marks (e2e); a new conversation covered by the old checkpoint; `review` offered without a database; an unchanged mark resent; `first_time_after` reading the cut record (survived first: a cut record seldom parses alone; a test with a line that does was added, then killed).

### Task 6: The honest-review matrix
Pure tests over `review/mod.rs` with fixtures and scratch repos (built by the harness's fixture code):

| # | Case | Expected |
|---|---|---|
| H1 | Shared copy, S02 edits 2 files, S03 edits 1 other, a formatter rewrites a 4th | Edited by S02: 2; Also changed: 2 (S03's and the formatter's), never claimed |
| H2 | Own copy (`--worktree`), the agent edits 3 files and runs `cargo fmt` | all 4 as the agent's, "in its own copy" |
| H3 | A checkpoint at 14:00, edits before and after | only the edits after 14:00 |
| H4 | A subagent's edit (its own transcript) | under the lead's Edited-by, marked with the child's name |
| H5 | No test run in the window | "No tests seen in this review"; no risk "tests failed" |
| H6 | A test run, then an edit | the check shown "stale: 1 edit after the run" and the risk "no tests seen after the last edit" |
| H7 | A CRLF-only rewrite of 3 files plus 1 real edit | 3 flagged "line endings only" (or "committed changes only", per Task 4) |
| H8 | A stash pushed in another worktree during the window | the stash risk with 0 → 1 |
| H9 | An isolated session edits a file in the main checkout | "edited the shared copy" risk |
| H10 | The transcript gone | Asked "not available (transcript removed)"; Changes from git only, all under "changed in this folder" |
| H11 | A merge conflict | the conflict risk; Changes still listed |
| H12 | 300 files changed | 8 shown per group, "+N more", 100 in memory |
| H13 | A rename | `old → new` with its counts |
| H14 | A binary file | "binary", no counts |

**Mutants:** listed in Task 3. **Gate:** V10. **0.5 h** (on top of Task 3).

**As built (lane V-B, 2026-11-26):** `crates/kaava-supervisor/tests/review_matrix.rs`, 17 tests: H1-H6, H9-H12 over fixed inputs; H7 (3 CRLF-only files and a real edit), H8 (a stash pushed in another worktree, 0 → 1), H11 (a real merge conflict), H13 and H14 (a rename, a binary, a new file, a stray untracked one) over scratch repositories read through `git.rs`; plus the base order (RV4), Asked's caps, and another session's edit of the same file. Every review there checks that each risk has its evidence. In `tests/review_marks.rs`: the review of a real tab in process (no base before an Approve, the checkpoint's after; an untracked file listed, never claimed; a commit since seen; the cached review with no git; the radar's index claims the session's own new file, never another session's), and end to end (`review_open` after Approve; after a `/clear` the old checkpoint covers nothing).
- **Gate V10 on these:** 0 files claimed for the wrong group, 0 "passed" without a run (checks are only ever this session's runs, and none are produced yet), 0 risks without evidence, unknown said (`missing`, `unknown`).
- **Mutants (17, all killed; one only after a test was added):** the folder's diff claimed in a shared copy; the base from spawn when a checkpoint exists; the wrong session's index; the cache not invalidated by a commit; edits before the checkpoint counted; an untracked file claimed; the line-endings flag dropped; another session's run counted; "no tests seen" not said; the conflict not told; the stash risk with no change; no cap on files held; the subagent's name lost; a subagent's edits from before the window read; a case-sensitive path key; the edit outside its own copy not told; and the checkpoint of another conversation kept (survived until the e2e test did a `/clear`).

### Task 7: The expanded card in the rail
**Files:** `apps/desktop/src/ui/ReviewCard.tsx` (lazy chunk `review`), `ui/Rail.tsx` (the chevron and expansion; the main bundle), `state/review.ts` (pure: the protocol's `Review` to the card's view), `protocol.ts`, `main.ts`, `ui/shell.css` (only the chevron and the Reviewed state; the card's own styles in the chunk); tests `ReviewCard.test.tsx`, `review.test.ts`.
**Built:** §2.1. RV1's click rule. Approve, Ask for changes (opens the composer with `To:` set; the controller plan's M1.3), Resume and send (RV7), Open. The receipts row under the actions while a note is in flight.
**Tests:** a Done card's click expands without switching the terminal; a Working card's click still opens the terminal (D6 unchanged, its existing test untouched); Esc collapses and focus returns to the card; sections render per state; caps and "+N more"; Ask for changes on an ended tab shows Resume and send; no percentage anywhere; the K6 count.
**Mutants:** the click switching the terminal; Approve sent twice; Ask for changes sent to a shell; a "passed" rendered from a missing check; every card re-rendered on one review update (a render counter). **1.75 h.**

**As built (lane V-C, 2026-11-26):** the card without the timeline strip (Task 8) and without the receipts row (it needs the controller's `Receipt`).
- **Files:**
  - `src/review.ts`: the protocol's own block (`FEATURE_REVIEW`, `reviewMsg`, the marks) and `takeReview`, the messages into the store. The envelopes are checked in `protocol.ts`'s switch.
  - `state/review.ts` (the chunk): `parseReview` (the whole `Review`, refused whole on any value it doesn't know) and `reviewView`, which is pure.
  - `ui/ReviewSlot.tsx` (main bundle): `reviewable` (RV1), the card's "Review ›" chevron and "✓ Reviewed 14:10", and the slot. The slot shows "Reading the review…" at once, then the chunk.
  - `ui/ReviewCard.tsx` and `ui/review.css` (the `ReviewCard` chunk). Its styles are added once as a `<style>`, the tour's way (`?inline`).
  - `Rail.tsx`: about 20 lines in `SessionCard`, computeds of its own for the mark and "open".
  - `store.ts` gains `review` (`on`, `ask`, `marks`, `open`, `current`, `approving`) and four optional actions.
  - `status.ts` gains the event `reviewed`: Approve sees the Done alert and its toast, as a show would (RV6).
  - `main.ts`: `watch_reviews` once per connection, only with the feature; the actions; one card open at a time.
- **RV1:** a click on a Done (unseen-turn) or ended Claude card expands it, unless its mark says reviewed. Every other card (a shell's, and any card while the supervisor doesn't list `review`) shows its terminal as before.
- **Checks:** always empty on main, so the card says "No tests seen in this review". A check, when one comes, is shown as its runner, its state and its counts, never "passed" without a run. *Update (2026-11-26):* the Spy plan's Task 11 fills them (its As built): the session's latest run of each runner in its worktree, in the window.
- **Ask for changes:** hidden until `store.review.ask`. main.ts sets that only when the supervisor lists `compose` **and** `openComposer` (main.ts, the review block) is set. **The controller's composer plugs in there:** it sets `openComposer(to, resume)` (`resume`: "Resume and send", MC7) and calls `reviewFeatures()`.
- **Tests:**
  - `review.test.ts` (18): the fixtures both ways, the boundaries, the view (RV3's groups, chips, own copy, unknowns, H5's "no pass without a run", risks with evidence), `takeReview`, and the status model's `reviewed`.
  - `ui/ReviewCard.test.tsx` (18): RV1 per state, sections, the 8-row cap, unreadable, the keys, Approve once, Ask for changes and Resume and send, render counts, and K6 (≤ 250 nodes).
  - `review.main.test.ts` (3): the real main.ts with a fake socket.
  - The UI tests were seen failing first (15 of 18) against main's `Rail.tsx`.
- **Mutants (29, 28 killed):**
  - the click switching the terminal;
  - Approve sent twice (the card's guard);
  - a shell tab reviewable;
  - "passed" from a missing check;
  - every card re-rendered on a review update;
  - a resent mark rendering its card;
  - the open card rendered on every publish (it survived at first; the sessions-update step was added and kills it);
  - the keyboard not given back (it survived while two places did it; now only the slot does);
  - Approve not acknowledging the Done;
  - `reviewed` keeping the toast;
  - 9 rows a group;
  - "Also changed" claimed;
  - the folder's changes merged into "Edited by";
  - a Working card reviewable;
  - an ended card not reviewable;
  - a reviewed card still asking;
  - no "Resume and send";
  - Ask shown without the composer;
  - Ask offered on `compose` with no composer wired;
  - `watch_reviews` without the feature;
  - a review kept for a card not open;
  - Approve before a review is shown;
  - an unknown review state accepted;
  - the open review not closed before another opens;
  - the review left open when its card goes;
  - a single prompt shown twice;
  - a non-object review accepted.
  - **Survived (covered by the other layer):** main.ts's own Approve guard removed. The card's guard still sends it once.
- **K7 / V12** (`vite build`, gzip level 9, against 02e4618). The `ReviewCard` chunk measured alone:

  | Measure | Value | Gate |
  |---|---|---|
  | Main JS | **+1.04 KB** gzip (172.83 → 173.87) | about 40 bytes over the +1.0 KB line |
  | Main CSS | **+0.12 KB** (48.99 → 49.11 KB) | under the 50 KB line |
  | `ReviewCard` chunk | **5.3 KB** gzip, styles included (`?inline`) | ≤ 8 KB |
  | Expanded card with 300 files | **≤ 250** DOM nodes | the K6 test |

- **Found on the way, not fixed here:** `vite.config.ts`'s `noPreload` helper (`load => load()`) drops the CSS that a lazy chunk imports. So `SpyDetail`'s `spy.css` and `RepoDetail`'s `repo-detail.css` are never loaded in a built app, though they work under `vite` dev and in tests. The review card uses the tour's `?inline` way instead.

### Task 8: The timeline strip and the frame popover
**Files:** `ui/Timeline.tsx` (lazy chunk `timeline`), `ui/Peek.tsx` (its screen renderer reused for frames; the Spy plan's Task 6), `state/timeline.ts`.
**Built:** §2.2. Drag and keys; the popover beside the rail with the frame, the step and the git point; live appends; the "never over a terminal that needs you" rule; nothing drawn while minimized.
**Tests:** a cursor move asks for one `TimelineAt` (debounced to one in flight); ←/→ step event by event; Home/End; the popover's placement rule; a live append redraws the strip once; reduced motion. **Mutants:** a request per pixel of drag; the popover over a Needs-you terminal; a timer while the strip is idle. **1.5 h.**

**As built (lane V-T, 2026-11-26): the rest of Task 2 (git points, the turn-end numstat, the protocol) and Task 8.**
- **Git points** (`timeline/points.rs`): `timeline_git` rows (no migration: 0002 made the table), sealed as `Kind::GitPoint` for `{uuid}|git|{seq}|{at}`, their JSON zstd-1 compressed first. Written only under the frames' write-time rule (`store::may_write`: P5, the restore mode, the project's switch). Expiry and Clear were already the frames'. Listing opens each point to mark a moved `HEAD` as a commit (points are few).
- **Capture** (`timeline/hub.rs`, the server's `timeline_hub`):
  - **Between turn ends:** the repo watcher's new `on_change` hook (a status that differs from the last). Each live session that keeps a timeline in that worktree (its root from the git folder's files) gets a counts point (`HEAD`, branch, dirty counts; no git run), unless it says nothing new. At most one per 30 s per session; the last change of a spell is written at the gap's end. One wait thread per spell, started by the change.
  - **At a turn end:** `SaveTimers::take_frame` tells the hub, which starts a below-normal thread. One round per worktree per 60 s, and the turn ends of a busy minute share the round at its end. Each round runs `git::diff_numstat` (the two `diff-index --numstat`) and `git::log_count` against the session's `spawn_head`, then writes the point: the top 20 files by lines, `more`, and the commits since the start. With no `spawn_head` there is no git run, only counts.
  - The points depend on the repo watcher. A worktree that no client watches gets only the turn ends' points.
- **Protocol** (`kaava-ipc/src/timeline.rs`, its own block in `messages.rs`; `"timeline"` last in `features()`, offered only with `persist`): `timeline_open` → `timeline { events, earlier? }` (oldest first, at most 4 000), then `timeline_event` live while it stays open (shown first, then listed: an event can come twice, never not at all); `timeline_at { frame?, git? }` → `timeline_at { frame?: { ref, at, kind, screen: PeekScreen }, git?: { ref, at, point } }` (absent: not asked, gone or unreadable); `timeline_close`. Kinds: `turn_end`, `needs_you`, `prompt`, `frame` (working), `exit` (frames), `commit`, `status` (points). The plan's `git` kind is named **`status`**: S3a's grep refuses a `"git"` literal in the desktop's code. Transcript steps (`tool`, `child_*`, `check`, `compact`) are not built; their kinds are added when they are. Fixtures `timeline_msgs.json`, `tests/timeline_contract.rs`.
- **Task 8, the UI:** `src/timeline.ts` (main bundle: the messages, the envelope, `timelineLink`), `state/timeline.ts` and `ui/Timeline.tsx` + `ui/timeline.css` (the `Timeline` chunk, its CSS `?inline` + `adoptCss`), loaded by the open review card (`TimelineSlot` in `ReviewCard.tsx`).
  - **The strip:** a slider of at most 40 glyph slots on real time, each showing its most telling event. ←/→ step one event, Home/End go to the ends, and a drag picks the nearest event.
  - **The popover:** Peek's 420 × 264 dark island, placed by `peekPlace` from the card and never over a needs-you terminal (it is then not shown). It is a layer on `body`, because the rail's `contain: strict` would clip it. It shows the frame at or before the cursor through `ScreenView` and the git point at or before it. Esc closes it first.
  - **Requests:** one `timeline_at` in flight (`AtQueue`), only the latest place asked for next, and answers kept (32 per track).
  - **Cost:** a live event redraws the strip once. No timer, no animation. Collapsed, it sends `timeline_close` and removes its layer.
- **Tests:**
  - `timeline_contract.rs` (6): the fixtures both ways, bad values rejected, the kinds' tracks, an older client.
  - `points` (4): sealed and listed with commits, no plaintext (UTF-8, UTF-16LE), damage; the write-time rule; files capped, most lines first; the gate at its boundary.
  - `hub` (4): a busy spell is one point carrying its last change, no git read between turn ends; one numstat round per worktree per gap, none without a start; live events to shown timelines only; idle does nothing.
  - `session` (2): the turn end and each stored frame told, a frame refused at write time not told, nothing at a prompt for 10 minutes; the listing and `timeline_at` (a frame as Peek's screen, gone ones absent).
  - `timeline_e2e.rs` (1): the real supervisor, the fake Claude and a scratch repository: live counts point, turn-end frame, then the numstat point with `a.rs`, `.git` byte-identical, listed, closed.
  - Desktop `timeline.test.ts` (7) and `ui/Timeline.test.tsx` (9). Among them, with no card open the timeline's timers equal those of a desktop without the feature, with no message and no sink; open and still, it sets no timer either.
  - Existing assertions changed: `server.rs`'s feature lists with `persist` gained `"timeline"`, and `server_contract.rs`'s coverage set reads the new fixture file.
- **Mutants (31, all killed; one only after a test was added):**
  - supervisor:
    - the gate's boundary;
    - a fire not restarting the gap;
    - a status that says nothing new offered;
    - a spell keeping its first change;
    - a round per session;
    - close keeping the connection;
    - a moved `HEAD` not a commit;
    - the first point a commit;
    - `may_write` skipped;
    - every frame a turn end;
    - `timeline` without the database;
    - a numstat with no start;
    - the listing without points;
    - a refused frame told (survived until the write-time case was added to the session test);
    - the watcher's change never told (e2e);
    - `ref`'s wire name;
    - an unknown kind taken.
  - desktop:
    - no request-in-flight guard;
    - the latest place not asked;
    - no dedupe;
    - the needs-you box ignored;
    - the sink kept after collapse;
    - no slot cap;
    - → past the end;
    - an unknown kind accepted;
    - Esc reaching the card;
    - a repeated event redrawing;
    - a git kind accepted as a frame;
    - the point looked up on the frames' track;
    - a poll while open;
    - a message while no card is open.
- **K7** (`vite build`, gzip level 9, against 7056192):

  | Measure | Before | After |
  |---|---|---|
  | Main JS | 178.33 KB | **178.57 KB (+0.24 KB)** |
  | Main CSS | 49.35 KB | 49.35 KB (the strip's CSS is in its chunk) |
  | `Timeline` chunk | — | **4.03 KB** (≤ 6 KB) |
  | `ReviewCard` chunk | 5.34 KB | 5.60 KB |

- **Not built here:**
  - the transcript steps track;
  - thinning or a cap for git points (they are small and rate-held; only frames are thinned);
  - re-opening a shown timeline after a reconnect (the strip keeps what it had);
  - holding back live redraws while the window is minimized.

**As built (Customize's timelines line, the hands-on gap, 2026-11-26):** §2.5's line and RV10's switches. **Protocol** (its own blocks at the end of `messages.rs`, under `FEATURE_TIMELINE`: no new feature flag; fixture `fixtures/timeline_keeps_msgs.json`, `tests/timeline_keeps_contract.rs`, counted by `server_contract.rs`'s coverage): `timeline_keeps { path }` and `set_timeline_keeps { path, agents, shells }` → `timeline_keeps { path, agents, shells, bytes, days }` (`bytes`: every timeline's frames and git points, sealed, as stored; `days`: `store::days`, 7 or the retention setting when shorter). A folder is 1 to `MAX_KEEPS_PATH` (4 096) bytes, else an `error`. Read and set on the state thread (`timeline::keeps`, `store::keeps` beside `set_project_keeps`). Off holds for live tabs at once (the write-time check, `may_write`); on, for the tabs started after (a session's capture is decided at its spawn). **Desktop:** Customize → Saved screens gains, under the retention note, "Timelines: kept 7 days, 3.1 MB" ("none yet" at 0; 1 024-based sizes) and "Keep timelines in <project>" with **Agent tabs** (on) and **Shell tabs** (off · may show secrets), the supervisor's answer shown, not the click's guess; only with a supervisor listing `timeline` and a project folder. One lazy chunk (`TimelineKeeps`, 1.0 KB gzip, existing menu classes, no CSS); `timeline.ts` gains the types, the envelope and `keepsLink`; main.ts hands `timeline_keeps` to the chunk's sink while the line is shown. **Tests:** Rust `store.rs` (1: defaults, set and read back for that folder only, the size as stored, the days against retention 3/6/7/30, the 4 096-byte boundary, a refused set writing nothing, the write-time check obeying the switch), `timeline_e2e.rs` (+1, the real supervisor and fake Claude: defaults; a frame stored after a turn end; switched off, a live tab's next turn end stores nothing; read back from another connection; an empty folder refused), the contract (3); desktop `ui/TimelineKeeps.test.tsx` (5: sizes and their boundaries, the check, the line and both switches with the fixture, another folder or a bad message ignored and the next project asked, nothing without `timeline`, the sink let go on close), `timelineKeeps.main.test.ts` (2: the real main.ts asks when Customize opens and shows the reply; nothing asked without `timeline`). **Mutants (24, all killed):** Rust: the set ignored; agents and shells swapped; a folder of 4 096 bytes refused; one of 4 097 taken; an empty folder taken; the size said as 0; the days ignoring retention; the shell switch read as the agent one; the server's set sent as a read; no write-time check. Desktop: no line drawn; the line without `timeline`; another folder's reply taken; a reply taken unchecked; not asked again for the next project; the sink kept after close; the agent switch flipping the shell one; the switch shown as clicked rather than as answered; the 1 MB boundary; a few bytes said as 0 KB; "1 days"; a 366-day message taken; the envelope refusing the message; main.ts dropping it. **K7:** main JS 179.29 → 179.44 KB gzip (+0.15: the envelope, the route and the lazy loader), main CSS +0.

### Task 9: The local OS notification (Part B, step 1)
See Part B §B3. **0.75 h** (+ the new-crate question).

**As built (Task 9, 2026-11-26):**
- **The crate (question 9: the plugin if ≤ +10 s clean build and ≤ +1 MB):** `tauri-plugin-notification` 2.8.1 (with `notify-rust` 4.19, `tauri-winrt-notification` 0.8.1; on Windows they share the `windows` 0.62 already in the build). Clean `cargo build --release -p kaava-desktop` in a fresh target, the release `kaava-desktop.exe`: **before** 9 475 584 bytes, **after** 10 312 192 bytes (**+836 608, 0.80 MiB**; the plugin registered but unused was +711 680). Time, on a quiet PC, alternated: before 56.6 s, after 65.3 s and 63.0 s (**about +6 to +9 s**). Three earlier rounds under the other lanes' builds were noise (before 89.9 / 119.2 / 134.3 s, plugin 78.2 / 114.4 / 97.5 s). Both lines hold: the plugin, not the `windows` crate's own toast or balloon tips.
- **Built:** off by default (DESIGN §7): Customize → **Windows notifications**, under the saved screens (shown with a supervisor that keeps state, so the existing Customize tests keep their row counts; `kaava.osNotify`, this window's storage). While on, `osNotify.ts` (**one lazy chunk**, 0.53 KB gzip, loaded and started only then; it imports no library, main.ts hands it `effect`, so it shares no chunk with the main bundle; no timer, no thread of its own: it runs on the status model's publishes) shows one when a tab turns **Done** or **Needs you** while the window isn't focused (`document.hasFocus()`), Minimal words only ("Kaava" / "App · S02 Done", "App · S03 needs you": the project, the chip, the state; never a title, prompt, path or screen text), at most one per project per 2 minutes and 30 an hour (B2.5; a repeat inside them is dropped, the bell and queue keep it). States already there when it starts raise nothing. The page calls the plugin's own `notify` (`notification:allow-notify`, nothing else of the plugin: a test holds it) with the session id as the notification's id. A click (`tap`) reaches `lib.rs`'s `notify_clicks` (the plugin's `on_action`): the window comes up as a second launch brings it (`focus_main_window`) and the page gets `kaava://notify-open` with the session id, and opens that tab.
- **Not built:** Review and Later actions on the toast (a click on its body only); Summary and Detailed levels; Failed; Needs you only after 60 s (B2.4 is for remote channels; in the background the in-window toast is unseen, so it is at once); merging repeats ("3 tabs done") needs a timer, so repeats are dropped instead; the setting in the supervisor's settings (it is this window's, like the theme's paint cache).
- **Tests (no toast is ever shown, nothing takes the foreground):** `osNotify.test.ts` (5, the real store and status model, the call mocked: the words, the tab, only unfocused, Working raises nothing; the start's states and the stop; the 2-minute gap 1 ms short and at it, per project; 30 an hour and the hour's boundary), `osNotify.main.test.ts` (3, the real main.ts, `invoke` and the window mocked: off by default; on from Customize, nothing while focused, the plugin's call exactly `{ options: { id: 3, title: 'Kaava', body: 'App · S03 Done' } }`, the click's event opening that tab; on across a launch and off stopping it), `lib.rs` (2: only a click on the body opens a tab, and only a real id; the page may use only the plugin's `notify`). Against a stub chunk 7 of the 8 desktop cases fail (the eighth, off by default, is held by its mutant).
- **Mutants (21, all killed; two only after their tests stopped hiding behind the 2-minute gap):** shown while focused; Needs you not raised; Working raised; the start's states raised; the gap inclusive; no gap; 31 an hour; an hour-old one still counted; the stop doing nothing; the tab's title in the words; the chip as the tab's id; on by default; off not stopping it; the click opening no tab; the plugin not given the tab's id; the focus never asked; Customize's row switching nothing; any action opening the tab; a negative id taken; the page not allowed to show one; the page allowed the plugin's listeners. Not covered by a test: `notify_clicks` being registered at setup (it needs the Tauri runtime; the hands-on check).
- **K7:** main JS 179.44 → 179.75 KB gzip (+0.31: the switch row, the store signal, the loader and the click route), main CSS +0; the main bundle still loads only `jsxRuntime` before it.
- **Hands-on (H-V2, not run here):** a release build in the background, a tab Done: the toast shows, and a click brings Kaava up at that tab. Run from `target\release` or `target\debug`, the plugin names the toast's app as Windows PowerShell (its own rule for a build that isn't installed); whether a click then also starts PowerShell is to be checked by hand.

**Measured 2026-11-28 (the crate question again: which process owns the toast, and with what):** the supervisor keeps running when the window closes, so a toast owned by the desktop stops with it. The prototype, `crates/kaava-supervisor/examples/toast_probe.rs`, is not wired in: two features, off by default (`proto-toast-winrt` for B, `proto-toast-crate` for A's own toast crate without Tauri), used by nothing else. Sizes are the probe exe under `release-supervisor`, without and with each (the supervisor has no `windows`/WinRT code today, so the probe's delta is the code a toast adds). No crate was downloaded: everything was already in `Cargo.lock` and the registry.

| | **A: `tauri-plugin-notification`** (built, in the desktop) | **A′: `tauri-winrt-notification`** (A's toast crate, in the supervisor) | **B: `windows` 0.62.2 WinRT** (in the supervisor) |
|---|---|---|---|
| Size | desktop exe **+836 608 B** (2026-11-26; +711 680 registered and unused) | probe 142 848 → 199 168 B, **+56 320 B** | probe 142 848 → 214 016 B, **+71 168 B** (with `Setting` and the `Failed` handler) |
| Compile | about +6 to +9 s clean (2026-11-26) | `windows` 3.9 s + the crate 0.4 s + `windows-version` 0.1 s (CPU; the supervisor's own 89 s dominates) | `windows` 2.7 s + `windows-core` family 2.6 s (CPU, about 4 s in series) |
| New crates | 5 new to the lock: the plugin, `notify-rust` 4.19, `tauri-winrt-notification` 0.8.1, `rand` 0.10, `chacha20` 0.10; and 4 more features of the locked `windows` | **0 new to the lock**; 12 new to the supervisor's tree (the `windows` 0.62 family, the crate, `windows-version`) | **0 new to the lock**; 10 new to the supervisor's tree (the `windows` 0.62 family); features `Data_Xml_Dom`, `Foundation`, `UI_Notifications` |
| Licences | all MIT OR Apache-2.0 | MIT OR Apache-2.0 | MIT OR Apache-2.0 |
| Idle, nothing pending | no thread at setup; **each shown toast parks one thread** (`notification`) until it is clicked or dismissed | nothing until a toast is shown (building one is plain data) | nothing until first use; making the notifier added 4 threads (COM's MTA and RPC pool), **none of them ran in 10 s idle**, all gone within about 150 s (8 → 1); 0 wakeups after |
| An id Windows doesn't know | `show` still says OK (the error is swallowed in its thread); the parked thread gets no event, and Windows kept the handlers (not let go 2 s after the toast was dropped, no event in 14 s), so it stays blocked (bounded by the 30 an hour) | `show` says OK, nothing comes back | `Show` says OK, **no `Failed`, no `Dismissed`: dropped silently** (measured, `Kaava.Prototype.Unregistered`) |
| Works with only the supervisor | **no** (a Tauri plugin needs the app; the toast ends with the window) | yes | yes |
| Click → which card | the notification's id (the session id), in process, only while the toast is on screen | `on_activated`'s argument, same limits | the toast's `launch` argument (`kaava-card:<session>`), read in `Activated`; same limits |

- **AppUserModelID (both):** an unpackaged exe's toast shows only under an id Windows can place (a Start-menu shortcut carrying it, or a registration). Measured: `Kaava.Prototype.Unregistered` was dropped silently; Windows PowerShell's id showed (one toast, "Kaava" / "Kaava test notification", `Dismissed` with TimedOut after about 7 s; it took no focus). `ToastNotifier.Setting` fails (0x80070490, Element not found) for all three ids tried, PowerShell's too, so it can't check beforehand. **So the plugin as built shows a PowerShell-named toast from `target\debug` or `target\release` and, from anywhere else, uses `ai.kaava.desktop`, which nothing registers (`bundle.active` is false: no installer, no shortcut), and shows nothing at all, with no error.**
- **Clicks after the toast left the screen** (from the notification centre) reach no process, for either option, unless Kaava registers a COM activator (a shortcut's `ToastActivatorCLSID` plus a `CLSID\…\LocalServer32` key) or a protocol: both are registry writes (S7, a user decision).
- **Focus Assist / Do not disturb:** Windows applies it to every toast whichever crate shows it (not tested: it would mean changing the PC's setting). B could also ask `SHQueryUserNotificationState` (shell32; in `windows-sys`'s `Win32_UI_Shell`) and stay quiet in presentation or full-screen mode.
- **Words:** unchanged: `notify/words.rs`'s `minimal` ("App · S02 Done"), title "Kaava"; never a title, prompt, path or screen text. B's prototype escapes the words into the toast's XML, and the card's id travels only in `launch`, which isn't shown.
- **Recommendation: B, in the supervisor**, if the user wants toasts while the window is closed: about 70 KB in the supervisor and nothing new in the lock, against the plugin's 0.80 MiB in the desktop (which could then go: −5 crates). The supervisor already holds the triggers, the rate and the words (`notify/`); "not while Kaava is in the foreground" becomes a `GetForegroundWindow` check against the connected desktop's process (or the desktop telling it its focus); a click tells a connected desktop to open that tab, or starts one with it. Over A′: B is about 60 lines of our own, reports `Failed`, and carries the card in `launch`; A′ sleeps 10 ms in every `show` and gives neither. If toasts only while the window is open are enough, the plugin stays as built, with the AUMID decision below either way.
- **User decisions:** (1) the swap above; (2) the toast's identity: **borrow PowerShell's id** always (works today, says "Windows PowerShell"), **a Start-menu shortcut Kaava makes** with `System.AppUserModel.ID` set (a file in the user's Start menu, no registry call; S7 passes, but it is a visible change to the user's shell), **a registry registration** (`HKCU\Software\Classes\AppUserModelId\<id>`; S7 forbids it today), or **an installer** that makes the shortcut (Tauri's NSIS/MSI templates are believed to set the id to `identifier`; not checked here); (3) whether clicks from the notification centre matter enough for a COM activator (registry).
- **Hand checks (not run: they would show more toasts, change settings or take the foreground):** Focus Assist on: the toast goes quietly to the notification centre; a click on a supervisor-shown toast while the desktop is open: does the desktop come to the front, or only flash (foreground rights pass to the process that showed it)?; a PowerShell-named toast clicked from the notification centre: does PowerShell start?; the probe's toast as seen (its text and the PowerShell name and icon; only its event was observed here).

**Decided 2026-11-28 (the user):** B, in the supervisor; `tauri-plugin-notification` goes; the toast's identity is **a Start-menu shortcut Kaava makes only on the user's click**; no registry entry (so no clicks from the notification centre).

**As built (Task 9, B in the supervisor, 2026-11-28):**
- **Protocol** (`crates/kaava-ipc/src/os_notify.rs`, `FEATURE_OS_NOTIFY` = `os_notify`; fixture `fixtures/os_notify_msgs.json`, `tests/os_notify_contract.rs`, counted by `server_contract.rs`): the switch is the setting `os_notify` (`on`/`off`, off unless set; `state.settings` carries it); `os_notify_status { identifier }` and `os_notify_shortcut { identifier, create }` → `os_notify { on, shortcut: { path, target, app_id, exists, ours }, message? }`; the server's `notify_open { session_id }`, sent only to desktop connections. `identifier` is the running desktop's bundle identifier (`launch_info`), checked (`ai.kaava.desktop` or one more lowercase segment), kept as the supervisor's own setting `os_notify_app_id` (off the client allow-list) for toasts shown while no desktop is connected. The bridge refuses both client messages and forwards neither server message (`bridge_allow.json`, 121 variants; `relay.rs`).
- **The toasts** (`crates/kaava-supervisor/src/notify/toast.rs`, Windows' side `win_toast.rs`): the trigger feed's Done, Needs you (after its minute) and Failed, only while `os_notify` is on (off adds no sink). Words: `words.rs` `minimal`, title "Kaava", XML-escaped (control characters dropped); the session only in `launch="kaava-card:<id>"`. **Not while Kaava is in the foreground:** `GetForegroundWindow` → its process, against the processes at the other end of the desktop connections (`load_state` client `desktop`), found by their loopback ports in `GetExtendedTcpTable`, looked up only when a toast is due; suppressed ones don't count against the rate. **Rate:** `channels::Rate` (one per project per 2 minutes, 30 an hour). **Idle:** the `ToastNotifier` is made on the first toast and dropped once no toast it showed is on screen (`Dismissed`/`Activated`/`Failed` let each go; at most 8 held); nothing of it exists while nothing is pending. A failing notifier or toast is logged once. **A click while on screen** (`Activated`): `AllowSetForegroundWindow(desktop pid)` (only what the click granted) and `notify_open` to the latest desktop connection, which calls `bring_to_front` and opens that tab; with none connected, `kaava-desktop.exe` beside the supervisor is started with `--open-session <id>`.
- **The shortcut** (`notify/shortcut.rs`): `<FOLDERID_Programs>\<name>.lnk` (`%APPDATA%\Microsoft\Windows\Start Menu\Programs`), "Kaava" for `ai.kaava.desktop`, "Kaava (test)" for `ai.kaava.desktop.g7test`, "Kaava (<segment>)" for another copy; pointing at the desktop exe beside the supervisor, `System.AppUserModel.ID` = the identifier, written through `IShellLinkW` + `IPropertyStore` + `IPersistFile::Save` (a file write; no registry call). Create refuses a file at that path that isn't Kaava's; Remove removes only a shortcut whose target and id are Kaava's. Only on the user's click; read on a blocking thread.
- **Desktop:** `tauri-plugin-notification` removed (Cargo.toml, `notification:allow-notify`, the click handler); two commands: `launch_info` (the bundle identifier and, once, the tab of `--open-session <id>`) and `bring_to_front`. The single-instance callback opens a second launch's `--open-session` tab (`kaava://notify-open`). `osNotify.ts` keeps only `minimal` (the phone imports it). Customize → **Windows notifications** (with a supervisor listing `os_notify`): the switch sends `set_setting os_notify`; **Turn on Windows notifications…** (or "…shortcut…" once made) opens the `WinNotify` chunk (1.11 KB gzip): the file's whole path, its target and id, "no registry entry", the notification-centre limit, Create / Remove shortcut, the supervisor's refusal. With the switch on and no shortcut, Customize says "Windows won't show them until the Start-menu shortcut is made". An older build's `kaava.osNotify` in the window's storage is moved once.
- **Safety:** S7 passes unchanged (shell-link COM is not on its list: no registry or elevation call). New **S5t** (`rs_static.py`, `harness.py static`, two selftests): in `shortcut.rs` only `write_link` and `remove_link` write (S5's calls or `.Save(`), and no other supervisor source names `IShellLinkW`, `IPersistFile`, `ShellLink`, `FOLDERID_Programs`, `PKEY_AppUserModel_ID` or "Start Menu".
- **Tests (no toast shown, no shortcut in the real Start menu, nothing takes the foreground):** Rust `toast.rs` (8: the XML escaping and the launch argument's round trip and refusals; off listens to nothing; idle holds no notifier, one made for two toasts and dropped after the last leaves; a desktop in front suppresses and isn't counted; the rate; a refused notifier logged; a click tells the latest desktop and allows its pid, or starts one; which triggers raise one), `shortcut.rs` (3, the real COM write **in a temporary folder only**: create reads back as ours, a foreign id, target or non-shortcut file refused by Remove and Create; the plan's names per identifier; the Programs folder), `win_toast.rs` (2: a loopback connection's owner found by ports; the desktop exe looked for beside the supervisor, a missing one never started), `records.rs` (1), the contract (3), the desktop's `lib.rs` (`--open-session` parsing, the supervisor's round trip; no plugin permission; the commands' permissions); desktop `winNotify.main.test.ts` (6, real main.ts: the identifier told at the welcome; the switch as the setting; the missing-shortcut note; `notify_open` brings the window up at that tab; a launch's tab opened; the old switch moved once, not over the supervisor's answer), `ui/WinNotify.test.tsx` (5: the exact path, target, id; Create only on click; Remove only for Kaava's; a foreign file and a refusal; the fixture parsed and malformed ones refused).
- **Sizes** (release builds into the shared target, HEAD cd13187 exported and built the same way; the desktop with the same placeholder `dist`): **supervisor** (`release-supervisor`) 17 645 568 → 17 895 936 bytes (**+250 368 B, +245 KiB**: the toast, the shell-link COM, the TCP table, the delay-load helper and the protocol; more than the probe's +70 KB, which had only the toast); **desktop** (`release`) 10 312 704 → 9 498 624 bytes (**−814 080 B, −0.78 MiB**). The supervisor's new DLLs (combase, the WinRT api set, ole32, oleaut32, propsys, shell32, user32, iphlpapi) are all **delay-loaded** (`build.rs` `DELAY_LOADED`, checked in the exe's import table): its start-up imports are HEAD's, unchanged. Cargo.lock: −8 packages (`tauri-plugin-notification`, `notify-rust`, `tauri-winrt-notification`, `mac-notification-sys`, `zbus`, `zbus_macros`, `zbus_utils`, `zruntime`), none added. **K7:** main JS 184.49 → 185.01 KB gzip (+0.52: the switch rows, the two messages, `launch_info`), main CSS +0, `WinNotify` chunk 1.11 KB.
- **Hand checks (H-V2, not run here: they make a real shortcut, show real toasts or take the foreground):** (1) Customize → Turn on Windows notifications… → Create: `Kaava.lnk` (or `Kaava (test).lnk`) appears in the Start menu with Kaava's icon; Remove shortcut deletes it. (2) The switch on, the window in the background, a tab Done: a toast "Kaava" / "App · S02 Done", named Kaava; none while Kaava's window is in front. (3) Click it with the window open: does the window come to the front (AllowSetForegroundWindow) or only flash? It opens that tab. (4) Close the window, a tab Done, click the toast: Kaava starts at that tab. (5) The toast left in the notification centre: a click there opens nothing (expected). (6) Focus Assist on: the toast goes quietly to the notification centre. (7) Idle: with the switch on and nothing pending, the supervisor's threads and wakeups are as before (`toast_probe idle` measured 4 COM threads after the first toast, gone within about 150 s).

### Task 10: Measure every gate, docs, hands-on
V1–V12 with Task 0's harness, 4 rounds alternated; the repo-safety harness's S1 with the review stand-in (run only when the PC is idle); the "As built" notes; `docs/ROADMAP.md`; DESIGN §2, §7 and §13 updated (the review in the rail; the timeline).
**The hands-on list (H-V2,** real Claude, the user's account, a release build with the scratch identifier):
1. Let a Claude tab finish a small task in a repo; click its Done card: the review appears without switching; Asked, Changes, Checks and Risks match what happened.
2. Have a second tab edit one of the same files: the review shows "also ③".
3. Approve: the card goes calm; a new prompt makes it Done again with only the new turn.
4. Ask for changes with a short note: it lands in that terminal (Delivered), and the card follows.
5. Close a tab, then Ask for changes: Resume and send works.
6. Scrub the timeline: frames, steps and git points line up with what you remember.
7. Customize → Saved screens shows the timelines' size; Clear all empties them.

**1.5 h** (+ about 1 h of measuring wall clock).

---

## 7. Size, order and parallel work

Effort is in **agent hours** (the user's note, 2026-11-25; Phase 1's Tasks 0–9 took about 8 agent hours against a 14–16 day estimate).

| Task | What | Agent hours | Depends on | Lane |
|---|---|---|---|---|
| 0 | baseline, fake Claude turns | 0.75 | the Spy plan's Task 0a | V-A |
| 1 | frame builder and codec | 0.75 | (the Spy plan's Task 6 if merged) | V-A, from the start |
| 2 | capture, storage, expiry, Clear | 1.5 | 1; the Spy plan's Task 10 for git points (frames first) | V-A |
| 3 | review assembler | 1.75 | the Spy plan's Tasks 2–4, 11; the radar plan's touch index (X-Task 2) | V-B |
| 4 | `git.rs` additions, S1 | 0.75 | — | V-B, from the start |
| 5 | Approve, marks | 0.75 | — | V-B, from the start |
| 6 | the honest-review matrix | 0.5 | 3, 4 | V-B |
| 7 | the card | 1.75 | 3, 5; the controller's M1.1 and M1.3 for Ask for changes | V-C |
| 8 | the timeline UI | 1.5 | 2, 7; the Spy plan's Task 6 (Peek's renderer) | V-C |
| 9 | the local OS notification | 0.75 | 5 | any |
| 10 | gates, docs, hands-on | 1.5 (+ ~1 h wall clock) | all | last |
| | **Part A total** | **≈ 12.25** | | |

- **Three parallel worktrees:** **V-A** (frames and capture: 0 → 1 → 2), **V-B** (the review's facts: 4, 5 at once, then 3 → 6), **V-C** (the UI: 7 → 8, starting when 3 and 5 have their protocol fixtures). With three agents, the elapsed time is about 5 agent hours before Task 10.
- **What can start before the Spy plan lands:** Tasks 1, 4 and 5, and Task 0's fake-Claude commands.
- **Merge friction:** `messages.rs`, the ipc fixtures and `server.rs` again (merge after the Spy plan's and the controller's protocol tasks); one migration, numbered at merge; `seal.rs`'s `Kind` gains two values (append only; never renumber).
- **Order of value:** the card with Changes and Checks (Tasks 3, 4, 7) is the visible win and can ship without the timeline; the timeline (1, 2, 8) follows.

**Human checkpoints:**
- **H-V1:** the questions below (RV1–RV11), before Task 7.
- **H-V2:** the hands-on round at Task 10.
- **The new crate for OS notifications** (question 9), before Task 9.
- Measuring windows: Task 0 and Task 10 need a quiet PC (about 1 h each); they serialize with every other plan's measuring.

---

## 8. Risks

1. **Attribution is wrong in a shared copy.** A shell command's edits can't be tied to a session. *Mitigation:* RV3's two groups with honest words; nothing outside edit calls is claimed; an own copy is the clean case, and the radar's Isolate makes it one click.
2. **Git reads write the index.** *Mitigation:* plumbing only (RV4), Task 4's probe before use, S1 with S1p's stale-file trap on every review path (V8).
3. **Frames hold secrets** (a token printed in a terminal). *Mitigation:* sealed, expired, cleared, P5, agent tabs only by default; V9.
4. **Storage creeps.** *Mitigation:* event triggers, one working frame a minute only when the screen changed, caps and thinning, the size in Customize; V5.
5. **Typing the wrong thing into an agent.** *Mitigation:* the controller's rules unchanged (C1 through V11); the note is the user's own text, visible; the receipt.
6. **Claude Code changes its transcript format.** *Mitigation:* the review's facts degrade to "not available", never a guess; fixtures pinned to 2.1.330, as the Spy plan says.
7. **The rail is narrow.** *Mitigation:* caps and "+N more", the frame popover beside the rail; if the hands-on round finds it cramped, a "Review in pane" variant (a read-only review in a split pane) is the fallback, not a separate inbox.
8. **Review latency on a huge repo.** *Mitigation:* the shell first, sections streamed, the cache; numstat at turn ends for the timeline only.

## 9. Deferred

| What | Why not now | Where |
|---|---|---|
| A full diff viewer (hunks, line comments sent back as a batch) | the Changes inspector and the Review Packet | with the Review Packet |
| Merge or create a PR from the review | N16; the Review Packet's job, always a user click with a named confirmation | the Review Packet |
| Reviewing a subagent on its own | its edits roll up into the lead's review (H4); subagents can't be addressed (the controller plan, MC6) | if the user asks |
| Timelines for shell tabs by default | more screens with secrets kept; question 6 | opt-in per project now |
| Scrubbing the transcript as text (a reader view) | content would be shown at length; the terminal and Claude's own `/resume` show it | later, if asked |
| Reviews for other agent CLIs | the adapter seam; Claude first | the adapters step |

---

# Part B: remote notifications (an add-on)

**What the user asked for (2026-11-25):** phone or email when an agent finishes or needs you, with the review summary. It needs something outside the PC, so it is framed as a likely **Pro / hosted** feature, opt-in only, with local-first options first.

## B1. What already exists, and what Claude Code already does

- **Kaava today:** the in-app toast, the bell, the pill and the attention queue (DESIGN §7). DESIGN §7 also specifies **OS notifications, off by default**, turned on in Customize → Notifications & alerts, and shown only when Kaava is in the background. That OS notification is **not built yet**: the toast is Kaava's own, inside the window.
- **Claude Code's Remote Control** ([remote control](https://code.claude.com/docs/en/remote-control), accessed 2026-11-25; the page shows no date):
  - It connects claude.ai/code or the Claude mobile app to a local session. Execution stays local; the connection is outbound HTTPS only.
  - It starts with `claude --remote-control` (`--rc`), `/remote-control`, `claude remote-control` (server mode) or the `remoteControlAtStartup` setting.
  - It works on Pro, Max, Ultra, Team and Enterprise. API keys, Bedrock, Vertex and a custom base URL are not supported.
  - **Push notifications exist:** "Push when Claude decides" and "Push when actions required", turned on in `/config`.
  - One remote session per interactive process. Server mode runs many (`--capacity`, default 32).
  - **The session transcript is stored on Anthropic's servers while connected.**
- **Claude Code's own local notifications** ([terminal config](https://code.claude.com/docs/en/terminal-config), accessed 2026-11-25): `preferredNotifChannel` (`auto` shows a desktop notification in Ghostty, Kitty or iTerm2, and mostly nothing elsewhere; or `terminal_bell`). Kaava already reads the bell (the signals' `bell`).
- **What that means for Kaava:**
  - Remote Control covers **one Claude session from the phone, including answering it**. For that, the user turns it on in Claude, and Kaava stays out of it. Kaava never adds `--remote-control`, because that would be a flag the user didn't choose.
  - What Remote Control doesn't give is **one notification stream for the whole workspace**: every project and every tab, with Kaava's review summary (files, tests, risks) and its "needs you" model, which works for any agent adapter, not just Claude. That is the gap Part B fills. Kaava's notification is about the workspace; Claude's own is about one conversation.

## B2. Principles (they hold for every channel)

1. **Off by default; opt-in per channel**, each with its own switch in Customize → Notifications & alerts.
2. **The user sees exactly what will leave the machine:** a live preview of the message for the selected content level, and **Send test**.
3. **Content levels**, the lowest by default:
   - **Minimal** (the default): "Kaava · DippMe · S02 Done", or "S03 needs you". No paths, no prompts, no titles.
   - **Summary:** adds counts: "5 files · Tests 877 passed · 1 risk".
   - **Detailed:** adds file names and the first risk's text. Opt-in, with a warning that file names can say what you're working on.

   **Never sent at any level:** prompts, replies, screen text, diffs, commands, paths outside the repo, or Claude's title (it summarises the user's first prompt, P2).
4. **Triggers:**
   - Needs you after 60 s unanswered (the default; DESIGN's toast already covers the first minute);
   - Done, and Failed;
   - optionally only while Kaava is in the background, minimized, or the PC is idle for N minutes;
   - quiet hours.
5. **Coalescing:** at most one message per project per 2 minutes (repeats merged: "3 tabs done"), and at most 30 an hour in all.
6. **Secrets** (a bot token, an ntfy access token, SMTP credentials) live in the roadmap's DPAPI-encrypted key store, never in `state.db` plain, a log or a project.
7. **Failure is quiet:** at most 3 tries with backoff, never blocking anything, and an error line in Customize. No queue survives a relaunch.
8. **Network is new for Kaava.** Today Kaava opens no outside connection. A channel that is turned on is the only code that may, through one module (`notify/egress.rs`), which a source test holds every other file to, as `git.rs` is held. Off means **0 outside connections** (gate N1).
9. **Never through the user's Claude subscription,** and never via Remote Control's servers (the user's note: never resell or proxy model access).

## B3. Step 1, local, no outside service: the Windows notification

- A Windows app notification when Kaava is in the background: "S02 Done · 5 files · Tests passed", with **Review** (opens Kaava at the expanded card) and **Later**. It goes to the phone only if the user's own Windows phone link mirrors notifications; that is Windows' setting, not Kaava's.
- **How:** WinRT `ToastNotificationManager` (or the Windows App SDK's `AppNotificationBuilder`, [app notifications](https://learn.microsoft.com/windows/apps/windows-app-sdk/notifications/app-notifications/), accessed 2026-11-25: local, no cloud; elevated apps can't show them, and Kaava runs asInvoker). That needs either the `tauri-plugin-notification` crate or the `windows` crate's WinRT bindings, so it is a **new dependency**, named with its build-time and size cost (question 9). The alternative with no new crate is `Shell_NotifyIconW` balloon tips through `windows-sys`, which look dated and don't support actions.
- Respects Windows' own Focus Assist / Do not disturb.
- **Task 9** of Part A: **0.75 h**. Gate: no notification while Kaava is in the foreground; the content level respected; a click opens the card; 0 outside connections.

## B4. Step 2, local-first channels the user hosts or picks (opt-in, later)

| Channel | What leaves the machine | E2E? | Notes |
|---|---|---|---|
| **ntfy, self-hosted** (or ntfy.sh, with explicit opt-in) | one HTTP POST per message to the user's own topic URL ([ntfy docs](https://docs.ntfy.sh/), accessed 2026-11-25: publish by PUT or POST; the server can be self-hosted) | **no** built-in end-to-end encryption in the docs; the E2E request ([ntfy#69](https://github.com/binwiederhier/ntfy/issues/69), opened 2021-12-29) appeared open when checked | best fit: the user owns the server; the phone app subscribes. Minimal content by default, because the server reads it |
| **Telegram bot** | one Bot API `sendMessage` to the user's own bot and chat | **no**: Telegram says only "secret chats" are end-to-end; bot messages are cloud chats ([Telegram FAQ](https://telegram.org/faq), accessed 2026-11-25; that bots aren't E2E is inferred from it, no page says so outright) | common and easy; Telegram's servers read it; Minimal by default |
| **Email (SMTP)** | the message, through the user's own SMTP account | depends on the provider (TLS in transit, readable at rest) | needs SMTP credentials in the key store; deliverability is the user's provider's problem |
| **A webhook** (any URL the user enters) | one POST with a JSON body the preview shows | the user's choice | covers Slack, Discord, Home Assistant and the like without a Kaava integration each |

Estimate: the egress module, the content levels and preview, ntfy and the webhook: **≈ 2.5 agent hours**; Telegram and SMTP: **≈ 1 h each**. Gates N1–N5 below. Not scheduled until the user asks (question 10).

**As built (2026-11-27):** ntfy and the webhook, with the trigger feed they share: `docs/plans/2026-11-27-phone-companion.md`, "Part 1 as built". Telegram and email are not built.

## B5. Step 3, Pro / hosted (design only; a decision for later)

The case for a hosted service is the phone without self-hosting: a push to the Kaava phone page or app, with E2E so the service sees nothing.

- **A sketch that keeps the content private:**
  - A small phone web app (a PWA) is paired with the desktop by QR code. The QR carries a key, so the desktop and phone share a secret the server never sees.
  - The desktop encrypts each message to the phone.
  - **Web Push already encrypts its payloads to the browser's key** ([RFC 8291](https://www.rfc-editor.org/rfc/rfc8291), Message Encryption for Web Push), and senders identify themselves with VAPID ([RFC 8292](https://www.rfc-editor.org/rfc/rfc8292)). So the push service (Google, Mozilla, Apple) carries ciphertext only.
  - iOS delivers Web Push to web apps added to the home screen, since iOS 16.4 ([WebKit blog](https://webkit.org/blog/13878/web-push-for-web-apps-on-ios-and-ipados/), 2023-02-16).
  - Kaava's server would only host the static PWA and hold the push subscription; with the shared key, even a richer "Summary" level stays unreadable to it.
- **What the server still learns:** that a message was sent, when, its size, and the subscription endpoint. That is stated in the opt-in text.
- **Where it fits the user's open-core note:** the local app stays complete (steps 1–2 are free and local). The hosted relay is server-backed, so it is a natural Pro item, next to sync and team workspaces. Answering a "needs you" from the phone is **not** in scope: Remote Control does that per session, and a whole-workspace companion was parked (the user's note, 2026-11-24).
- **Estimate:** ≈ 6–8 agent hours for a first version (the pairing, encryption, the PWA, the relay, the desktop side), plus hosting and a privacy page. Human checkpoints: the Pro decision, a domain, and hosting.

## B6. Gates for any outside channel (N1–N5)

| # | Gate | Budget |
|---|---|---|
| N1 | **No egress when off** | 0 connections to anything but 127.0.0.1 from the supervisor and the desktop, across the whole test suite and a 10-minute agents run (a socket counter in the test build, and `Get-NetTCPConnection` during the run); a source test: no HTTP client outside `notify/egress.rs` |
| N2 | **Exactly the preview** | the bytes sent equal the preview's for each level (a golden test with a local echo server); no field beyond the level's list |
| N3 | **Privacy** | a marker in a prompt, a screen, a title and a path: 0 occurrences in any payload at Minimal and Summary; tokens only in the key store (E8's grep extended to the key store's file being sealed) |
| N4 | **Rate** | ≤ 1 message per project per 2 minutes, ≤ 30 an hour, coalesced; quiet hours respected |
| N5 | **No cost when off** | 0 timers, 0 threads for notifications while every channel is off; the egress module not loaded |

---

## Questions for the user

Each has a recommended answer; the plan follows it until told otherwise.

1. **Click behaviour (RV1).** A click on a Done or ended card expands its review in place, without switching the terminal. Other cards keep opening their terminal. *Recommended: yes.* The alternative is that a click always opens the terminal and expands the review beside it, which switches you away from what you're in.
2. **What a review covers (RV2).** Everything since your last Approve of that session, or since its conversation started. *Recommended: yes.* The alternative is the last turn only, which hides earlier unreviewed work.
3. **Approve is Kaava's mark only (RV6).** It never commits, merges or pushes. *Recommended: yes.* Merging stays with the Review Packet, always a separate, confirmed click (N16).
4. **"Changes" in a shared copy (RV3).** It shows "Edited by S02" (from its edit calls) and "Also changed in this folder" (not claimed for it). *Recommended: yes.* Claiming the whole folder diff would be wrong whenever two agents share a folder.
5. **Ask for changes (RV7).** It types exactly your note, under the composer's rules, and offers "Resume and send" for an ended tab. *Recommended: yes.* Should Kaava offer an optional prefix such as "Review feedback:"? *Recommended: no;* your words only.
6. **Timelines are kept for agent tabs only (RV10),** 7 days, sealed, cleared with Clear. *Recommended: yes, agent tabs on and shell tabs off,* with a per-project switch. Shell screens more often show secrets.
7. **One working frame a minute** while an agent works (plus turn ends, Needs you, prompts and exit), ≤ 150 KB an hour per agent, with a 32 MiB cap overall. *Recommended: yes.* A frame every 30 s doubles storage for little gain; every 5 minutes misses steps.
8. **Transcript steps are never stored (RV8):** they're rebuilt from Claude's transcript when you open the timeline, so a timeline whose transcript is gone shows frames and git only. *Recommended: yes* (Phase 1's D11).
9. **A new crate for Windows notifications (B3):** `tauri-plugin-notification` or the `windows` crate's WinRT bindings, measured for build time and size before it's added; or no crate, with old-style balloon tips. *Recommended: the plugin, if it costs ≤ +10 s clean build and ≤ +1 MB;* otherwise ask again with the numbers.
10. **Remote channels (B4).** Build ntfy (self-hosted) and a webhook first, opt-in, Minimal content by default, after the OS notification? *Recommended: yes, but only when you ask;* not scheduled now. Telegram and email after.
11. **Pro relay (B5).** Keep it as a design until you decide on Pro. *Recommended: yes.* If it is built, end-to-end with QR pairing, so the server sees only that a message was sent.
12. **Remote Control.** Kaava never turns it on for you (no `--remote-control` added). If you use it, it is your Claude setting, and Kaava's notifications stay about the whole workspace. *Recommended: yes.*

**Decided 2026-11-26** (the user: "whatever you think is best"): every question above takes its recommended answer. Anything that needs real Claude prompts (a recording, a checkpoint) still waits for the user's go, with the plugin's side cost stated first.
