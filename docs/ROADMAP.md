# Kaava roadmap (agreed 2026-11-23)

Order agreed with the user. **R** marks a research step that must finish before the build step it feeds. Each phase keeps the same gates: speed, native parity with Windows Terminal, and tests that fail when the behaviour is broken.

## 1. Wrap up the headless terminal engine (done 2026-11-24)
- **Done:** the review, the final measurements, the G1 fix, the hands-on test with the user (all ★ checks pass), and the results doc. **Phase 0 · Experiment 1 passes:** 6.6 % of a core against Windows Terminal's 25.9 % on the same load. See `docs/spikes/2026-11-22-terminal-spike-results.md`, "Hands-on test with the user".
- **The protocol is tagged `protocol-v1`.** This unblocks kaava-native M1.
- **Still open:**
  - against VS Code, once the user's VS Code sessions are free;
  - upstream reports, each posted only with the user's OK: the xterm.js narrowing overwrite (unreported) and a comment on xterm.js #6102 about the scrollbar timer per line. The UTF-8 split items are fixed or in fix upstream.
- **R: platform optimization.** Researched on 2026-11-24 in `docs/research/2026-11-24-platform-optimization.md`, which has the ranked build list.
  - Passthrough mode no longer exists in ConPTY 1.25.
  - The big win is Kaava creating its own pseudoconsole with large overlapped pipes, as WT 1.25 does.
  - xterm.js has already fixed the UTF-8 split on master (6.1), and vte has a fix PR open (#174), so neither needs a report from us.
  - **Built on 2026-11-24: the low-risk ranks 1, 2, 3, 6 and 7** (the endpoint keeper's change notification, WebView2 minimized, the supervisor's LTO profile, autofill and tracking prevention off, no cursor blink when Windows turns it off). The research doc has an "As built" note with the measured numbers for each. Ranks 4–5 were built the same day: Kaava's own pseudoconsole, WT's ConPTY flags, and wcswidth glyph width. The whole app went from 18.2 % to 6.6 % of a core. Left: the blink rate. PGO was declined by the user, so there are no tool downloads.
  - The original list follows. This step was added on 2026-11-23 at the user's request. Measure each item on the user's PC, ship the clear wins, and check WT parity for anything that changes behaviour.
  1. OpenConsole's experimental **passthrough mode**: about 50 % of a core went to OpenConsole re-rendering under a flood. Research WT's default and the parity implications. It may ship as an option.
  2. **Kaava-created ConPTY pipes with large buffers**, which also means creating the pseudoconsole ourselves. That cuts the ~60k small reads/s, the main supervisor flood cost.
  3. **WebView2 memory:**
     - `MemoryUsageTargetLevel` set to low when minimized or idle;
     - autofill, password autosave, extensions and background services disabled;
     - measure the baseline.
  4. **Supervisor build optimizations:** LTO, codegen-units, PGO on the parse hot path. Keep `panic=unwind` for engine containment.
  5. **Zero idle wakeups**, measured with Windows tooling. Includes the endpoint keeper's 2 s check.
  6. Optional and opt-in only: Windows 11 **efficiency mode** for background tabs.
  7. **Upstream reports**, each only with the user's OK:
     - xterm.js: hidden-pane render, the scrollbar timer per line, the UTF-8 decoder split, and the narrowing overwrite;
     - vte: the split UTF-8 character.

     Drop our patches once these are fixed upstream.

## 2. Phase 0, remaining experiments
- **R: design direction.** The mockups in `planning docs/mockups/` differ: Kaava Dark, Kaava Studio, StreamSnag Control Terminal, and two RelayDeck variants.
  - Survey them.
  - Pull out the shared tokens and the differences.
  - **The user picks the locked direction.** The blueprint's exit gate is "locked design rendered".
- **Kaava look (built 2026-11-24; the hands-on round with the user is next):** `docs/plans/2026-11-24-kaava-look.md`.
  - a design system: tokens for colour, type, spacing, radius and motion, in dark and light;
  - the S01 Project Control Terminal layout built around the live terminal, with Focus and Agents, project states and alerts ("Needs you" from Claude Code's terminal signals, read-only), Kaava's own title bar, Windows Terminal's font, and a two-pane split with Watch only;
  - a screenshot-vs-mockup comparison view (the user's mockup-tracking idea): `docs/design/compare/index.html`, counts over time.
  - Still open: the hands-on round, the gates that did not pass (see the plan's "Gates after Task 17, step 1"), and the Snap Layouts flyout (deferred).
- **R: repo safety on Windows.** Topics: git worktrees, file locks (Defender, indexers), long paths, CRLF/autocrlf behaviour, and what Kaava must never do to a repo.
- **Project switching benchmark and repo-safety checks.**

## 3. Phase 1: Kaava as an everyday tool
- **R: persistence and privacy.** Topics:
  - How Windows Terminal persists and restores buffers. Match it for parity.
  - SQLite (WAL, crash safety) for session and layout state.
  - The persisted snapshot format and its size limits.
  - **Terminal output can contain secrets.** Decide what is kept on disk, for how long, whether it is encrypted at rest (DPAPI), and how the user clears it.
  - **Researched on 2026-11-25** in `docs/research/2026-11-25-persistence-privacy.md`: one supervisor-owned `state.db` (WAL), the engine snapshot stored zstd-compressed and sealed with AES-256-GCM under DPAPI-wrapped day keys, saves at 2 s idle and every 30 s, and shell tabs restored under their old screen as Windows Terminal does. Its policy P1–P7 is for the user to confirm.
- **R: Claude Code sessions.** Topics:
  - where transcripts live and their format;
  - `--resume`, `--continue`, `--session-id` and `--fork-session`;
  - how compaction shows up;
  - how to link a tab to its conversation **read-only**, with no flags and no config changes, to keep parity.
  - **Researched on 2026-11-25** in `docs/research/2026-11-25-claude-sessions.md` (13 real prompts, scratch folders only). Link a tab through Claude's own per-process file `~/.claude/sessions/<pid>.json` (session id, cwd, busy/waiting/idle), matched by PID and process start time; watching the transcript folder is unreliable here because a plugin writes its own transcripts there. Resume runs `claude --resume <id>` in a fresh tab; the in-flight tool call is not rerun. Decisions for the user are listed there.
- **Plan for persistence and session recovery:** `docs/plans/2026-11-25-phase1-persistence-recovery.md` (Tasks 0–13, gates E1–E17). Its provisional decisions are listed under "Questions for the user" there.
- **Persistence:** sessions, engine snapshots and layout survive a supervisor restart and a reboot.
- **Session recovery (user priority):**
  - one-click Resume of the exact Claude conversation with its screen;
  - a recovery brief when resume isn't possible: transcript tail, git diff and branch, last output.
- **Status (2026-11-25):** Tasks 0–12 are built and on main. Task 13 has measured the gates: the plan's "Gates measured in Task 13" has the table.
  - The supervisor was killed 40 times under load (E5), and every test suite was run again.
  - Still open: the hands-on round (`docs/hands-on/phase1.md`), and one combined K-series round of the look's gates on the final main.
  - Built alongside: each project's own split and preset, three- and four-pane splits, and New isolated session (Claude Code's own `claude --worktree`).
- **R: project model.** How Paradev/Superset, VS Code workspaces and Zed model projects, worktrees and tasks. Keep it light, then design binders.
  - **Researched on 2026-11-26** in `docs/research/2026-11-27-project-model.md` (VS Code, Zed, JetBrains, Paradev, Conductor, Orca, Windows Terminal). Agent-first tools group each repository's worktrees under it. Several folders in one unit is an ordered list of roots. Layout is kept per unit and swapped whole. Worktree setup scripts and shared-folder links are out for Kaava (N6, N15).
  - **Planned** in `docs/plans/2026-11-27-project-binders.md`:
    - every project is a binder: one or more folders, its repositories' worktrees (read from git's own files, no git run), its tabs and its layout;
    - open or closed, with a closed one costing nothing;
    - gates W1–W12, about 11 agent hours.

    Its questions are for the user.
- **Project binders, tabs and splits, layout restore.** Layout restore includes the window's size and position: the hands-on test found these aren't remembered across a relaunch. Two-pane split exists (the Kaava look); three and four panes and the arrangement saved per project come here. *Built since:* the window's size and position (Phase 1 Task 5), the tabs and layout (Task 6), three- and four-pane splits, and each project's own split and preset; binders are still to come.

## 4. After Phase 1: seeing and steering many agents (built 2026-11-26)
Built on main, before their gates and hands-on rounds. Each plan's "As built" notes have the details and the deviations. The hands-on list for all of them is `docs/hands-on/features-2026-11-26.md`.
- **Agent Spy, Peek and the status bar** (`docs/plans/2026-11-26-agent-spy-status-bar.md`). Built:
  - the Spy: subagents under their tab in the rail, read-only from Claude's transcripts (Tasks 0a–5);
  - Peek and the preview grid (Task 6);
  - the filtered watcher, the repo watcher and the status bar's git facts (Tasks 9, 10, 12).

  **In progress:** Task 11, build and test facts from the runs tabs made. Until it lands, the status bar shows no Build or Tests and review cards show no checks. **Not built:** teammates (Task 7, waits for a recorded agent-team run, H2) and shell-integration marks (Task 8, optional). **Gates:** A1's CPU still failed at the re-measure on main 24da598 (supervisor +0.65, UI +1.38, against the revised +0.4 and +0.7). B3 passed there. Task 13's other gates are not measured.
- **First-run tour** (`docs/plans/2026-11-26-first-run-orientation.md`): five callouts on a first launch only, reopened from Customize (O1–O3). Still open: O4's gates and its hands-on check.
- **Review cards and the session timeline** (`docs/plans/2026-11-27-review-cards-timeline.md`, Part A). Built:
  - a Done or ended card expands in the rail into Asked, Changes, Checks and Risks;
  - Approve (Kaava's own mark: no git);
  - Ask for changes and Resume and send, through the composer;
  - the timeline strip with sealed screen frames and git points.

  Not built: the transcript steps track. Part B (remote notifications) is a design, not scheduled. Task 9, the Windows notification, is built in the supervisor (decided 2026-11-28: the `windows` crate's WinRT toast, shown with the window closed too; `tauri-plugin-notification` removed from the desktop); Windows shows it once the user makes the Start-menu shortcut from Customize. Its hand checks (a real toast, a click) are the plan's.
- **Collision radar** (`docs/plans/2026-11-27-collision-radar.md`). Built:
  - the touch index, at 3.77 MiB for 20 × 2 000 files (X5 met);
  - disk changes against it (L2), the model and its matrix, and the `collisions` messages;
  - the banner, the tab word, the rail line and the queue group;
  - **Interrupt one** (one Esc into a Working tab) and **Hold**;
  - **Isolate this session**, rung 3 only: a fresh `claude --worktree` session handed a brief.
- **Quota and limit forecaster** (`docs/plans/2026-11-27-quota-forecaster.md`). Honest sources only: Claude Code's own 5-hour and weekly percentages, through a status-line command the user adds to their own settings (Kaava shows the line with Copy and never writes it); and token-rate estimates from this PC's transcripts, labelled "est." everywhere. Built: Tasks 1–7 (the shapes, the reader, the status-line command, the model, the messages, the status-bar segment, the card line, the popover and Customize → Usage, the docs). Not built: Exact-mode weight fitting.
- **Master controller, M1** (`docs/plans/2026-11-26-master-controller.md`). Built (M1.0–M1.7):
  - the send primitive, with its safe-typing checks under the session lock;
  - receipts from the transcript;
  - the composer, with Message team and Ctrl+Shift+Enter;
  - the Start chips;
  - the plan file reader for `docs/BUILD-PLAN.md`;
  - the Build Map board with its header chip, and Mission Control.
- **Master controller, M2** (built 2026-11-27, before H-M1; each task's "As built" in the plan): multi-step playbooks where every step is a click (the plan preview, the run strip, Strategy Studio and Team Builder); isolated steps through the radar's Isolate; the Build Map's timeline from the plan file's history; task evidence and the stale mark; Kaava's own `docs/plans/*.md` as a plan source; the permission mode shown, never switched. Its **[H-M1]** points keep their provisional answers until H-M1.
- **Master controller, M3** (built): M3.2 team controls (Interrupt…, Stop…), M3.3 Mission Control across projects, **M3.1** an agent team's task list as a second Build Map source ("can lag") and teammates "via the lead" in To, and **M3.4** the composer's Relay Mode (cross-session messaging through one tab). M3.1 reads Claude's team files read-only, against an **assumed** format until a recording (H-M3.1) confirms it.
- **Chief of Staff teams** (`docs/plans/2026-11-28-chief-of-staff-teams.md`): the base flow (lanes CS-A, CS-B, CS-C and the joint lane) and **Smart mode** (SM-A, SM-B) are built. Its hands-on and measuring series are still to do.
- **Change requests and mockups** (`docs/plans/2026-11-29-change-requests-and-mockups.md`, planned 2026-11-28): "Change or add…" mid-build (a spec revision, tickets reopened or cancelled) and outside mockups as the source of truth for the look, with a side-by-side review; about 15 agent hours in two lanes, its questions for the user.

## What remains
- **The hands-on rounds,** each with real Claude and the user's OK:
  - Phase 1's (`docs/hands-on/phase1.md`);
  - the Spy's H3, the tour's O4 and the forecaster's H-U2;
  - **H-V2** (review cards), **H-X2** (the radar, including whether Interrupt's lone Esc works under ConPTY with the real Claude) and **H-M1** (the controller). The steps are in `docs/hands-on/features-2026-11-26.md`.
- **The overnight round of 2026-11-30: done on `3b3125c`** ("before" `e292a06`; 23:00-04:16, the planned list done by 02:27, then more rounds of the widest gates). The sections are "Measured 2026-11-30 (overnight round)" in the Spy, radar, review, controller, forecaster, Look, Chief of Staff, change-requests and ACP plans. 0 ms in front and on a monitor, no input; one round noisy (A8's third, another session's Python tools).
  - **Pass:**
    - A1 UI (+0.01); A2/E2 and K2, level with `e292a06` (ACP loads nothing for a Claude-only user);
    - AA2 (`acpidle`, new: 8 fake ACP agents Idle, 0.06 switches a second, 0 frames);
    - CM5 (`cmidle`: the watched folders, 0 wakeups, 0 frames);
    - C17 on the head (cold 106 ms, cached 4, scrub 15, 0 spawns);
    - SM1's messages (1.5 a second) and wakeups; K6 (at most 993; `smart40` 888, was 2 552);
    - V6's fixture's shell and cached opens (4, 4, 4, 4 git spawns, as designed); V1's git reads (4 + 2);
    - K3 `splitc` / `splitf`, U7 both halves;
    - K7 (main JS 187.76 / 200; `AcpUi` 11.35 / 14, lazy).
  - **Fail:**
    - **A8's grid UI:** +1.12 (uiCdp, 8 rounds), from +1.42. The tiles are cheap to build now; their frames' paint, layerize and lifecycle remain (the renderer's main thread 22.6 against 15.8 ms a second).
    - **A1 supervisor:** +0.45 (4 rounds; `e292a06` +0.51).
    - **X1:** supervisor +0.54 (`e292a06` +0.49, 5 rounds), UI uiCdp +0.85. The 1 s profiled pair names nothing new: `radar` 0.12-0.30, and 0.3-2.0 points on threads shorter than a second.
    - **V1:** supervisor +0.65, UI uiCdp +0.24 (5 rounds).
    - **SM1 supervisor:** +0.15 (6 rounds), from +0.33.
    - **V6 at its fixture:** cold median 294 ms, but the first run of a series is about 600 (the large repository cold on disk). **V6 light:** one cold at 317 ms.
  - **Not run:** AA2's bytes to clients and timers (the case counts switches and frames); CM5's sheet and overlay surfaces; CS9 and the rest of the Chief of Staff set (passed on the re-measure round).
- **The evening round: part done 2026-11-29 on `e8a7424`** ("before" `7b04cd3`; stopped at 19:30 when the user came back; 0 ms in front and on a monitor, the one run with input retried). Sections "Measured 2026-11-29 (evening round)" in the Spy, radar, review and change-requests plans.
  - **Pass:**
    - X2 with a banner: 0 git spawns, radar 0, UI 0 (`bdec888`);
    - K7: main JS 187.16 / 200;
    - V1's git reads back to 4 `DiffNumstat` + 2 `LogCount` a run (`b9a25c6`);
    - A8's tiles at 2 fps, 0 frames after close.
  - **Fail:**
    - **A8's grid UI:** +0.81 (uiCdp +1.42), against +2.73 overnight. What's left is paint (5.7 against 1.4 ms a second), layerizing (2.4 against 0.8) and layout in the tiles' frames; script is small now.
    - **X1:** supervisor +2.88 (bursts of 8.65 and 9.88 in 2 of 3 runs, with the same 88 statuses as `edits`); UI +0.47.
    - **V1:** supervisor +1.53, UI +0.26 (uiCdp +0.52), 2 rounds.
  - **Not reached:**
    - V6 light and V6 at its fixture (`reviewbig`);
    - C17 and K2;
    - SM1 (`smart4` / `smart40`, with the rail cap and `spy_batch`);
    - CM5 (`cmidle`, added to the harness on the measuring branch).
- **The re-measure round: part done 2026-11-29 on `7b04cd3`** (after the X2, A1 and A8 fix lanes and the harness gaps; "before" `8c98829`). Each affected plan has its "Measured 2026-11-29 (re-measure round)" section; the method is the Spy plan's Task 13. It paused at 09:40 when the user came back: 0 ms in front and on a monitor, the one run with input not counted.
  - **Pass:** A1 UI (−0.27; uiCdp +0.22), K7 (main JS 186.72 / 190; CosBoard 3.00 / 3 at its cap), CS6 supervisor (0.00 against `cosbase`), CS6 UI shown, CS8 at 60 tickets (first render 2.0 ms, re-render 1.3 ms, 460 nodes), CS9 (board p95 123 ms; questions panel 11 ms), SM1's wakeups (level from 4 to 40 subagents), V6's fixture's shell (1.6 ms) and cached opens (2.2 ms).
  - **Fail:**
    - **A1 supervisor** +0.64 (the head and `8c98829` level, so `3a0f38d` doesn't show; without the busiest round +0.31).
    - **X1** supervisor +2.44, UI +0.31 (uiCdp +0.52), 3 rounds. The suspect (extra statuses on short-lived `repo-git` threads under `collide`) is ruled out: `collide` and `edits` start exactly the same git calls, 88 statuses a run each.
    - **V6 at its fixture** (`reviewbig`, now running): cold 357-612 ms against 300, waiting on its four git reads of the large repository.
    - **SM1** supervisor +0.33 with 40 subagents a lead against 4; the page's messages 2.45-2.5 a second against 2; K6 2 552 nodes under `smart40`.
    - **V1 supervisor** +1.43 (3 rounds; the old bin −1.12 in the same series: this load's noise). CS6 UI hidden +0.08 by the letter.
  - **Found:** the review load's turn-end git reads doubled on the head (8 `DiffNumstat`, 4 `LogCount` a run against 4 and 2), likely from `bdec888`.
  - **Still to run** (needs the user away): A8 `peekgrid` against `whole` and its trace; X2 `idlebanner`; X1's fourth round; V6 light (`reviewlag`), C17 (`plantimeline`) and K2 (`idle`), one round each. `scripts\ui-perf.ps1` on this branch has `reviewbig`'s 60 s turn (with 8 s it failed again: a turn ending before the desktop is up leaves the tab Idle) and `-GitStats`.
- **The overnight measuring round: done 2026-11-29 on `8c98829`.** Each plan's gate table has its "Measured 2026-11-29 (overnight round)" section; the conditions and the noise are in the Spy plan's Task 13. The PC was busier than last round (other agents' WSL and Python work), so each round waited for 30 s under 10 % CPU first, and the noisy rounds are named. 0 ms in front and 0 ms on a monitor in every run.
  - **Fixed and now passing:** U1 (supervisor −0.26, UI −0.09); A1 UI (+0.06); V6 light (cold p95 137 ms, seen before p95 9 ms).
  - **Pass (new cases):** C13 (`runidle`), C14 UI (strip hidden and shown), CS5 (`cosidle`), CS6 supervisor (0.00), CS8 at 12 tickets, U7's status-line half (p95 281 ms), V7's latency (p95 9 ms), C17 cached and its scrub.
  - **Pass (the repeat since `bf1b317`):** A2/E2, K2, K6 (the most 1 236), K7 (main JS 186.71 / 190), A8 (Peek), A9, X3, U2, U7, C5, C6, C7, K3 and the pane shows (one round; `split3c` +6.1 over the old bin's single show).
  - **Fail:**
    - **A1 supervisor:** +0.44 against +0.4 (last round +0.50): the Spy's thread, a little cheaper.
    - **X1:** supervisor +2.39, UI +1.02 (uiCdp +0.31), against the old bin's +0.40 in the same series (last round +0.15). Two of the head's six `collide` runs burst 3-5 points; pooled it's +0.93. The radar's own thread is about +0.1 (the fix works); the bursts are short-lived supervisor work the 5 s thread sampler can't name.
    - **V1 with a card open:** supervisor +6.90, UI +0.79: the open review rebuilt at its 2-a-second cap while its stand-in keeps working, on short-lived threads; the old bin costs the same, so it's the design, not a regression.
    - **A8's grid:** UI +2.73 for 3 tiles at 2 fps: the tiles' drawing forces style and layout about 120 times a second (the renderer's main thread 30 against 15 ms a second).
    - **X2 with a banner:** radar 0 and UI 0, but 6 git spawns in the idle minute: the timeline's deferred turn-end points, not the radar.
    - **C17 cold:** one of 4 colds 354 ms (the others 105-107): the series' first run.
    - **V1 UI** (no card): +0.44 pooled over 7 rounds, by the letter (+0.0). The profiled pair puts the head's gap in the renderer (main thread +0.24, worker pool +0.20, compositor +0.14), but the old bin shows −0.49 there in the same series: not separable from noise.
    - **C14 supervisor:** `spyrun` +0.23 by the letter, `spyrunstrip` −0.07 with the same run: noise.
  - **No figure:**
    - V6 at its own fixture: `reviewbig`'s only tab is the shown one, so its turn end leaves it Idle, never Done, and the card never offers its review. A harness fix (show another tab).
    - CS6 UI (no baseline case: the hidden half 0.93 is above the shown half 0.23), CS8 at 60 tickets, CS9, SM1 (`smart4` and `smart40` don't exist), V7's 0 git spawns (the case counts the load's own spawns).
- **The quiet measuring round: done 2026-11-28 on `bf1b317`** (each plan's "Measured 2026-11-28 (quiet round)"); its failures are re-measured above.
- **Review cards: the local OS notification** (Task 9): built in the supervisor (decided 2026-11-28, option B). Waits on its hand checks: the Start-menu shortcut made by the user's click, a real toast, a click with the window open and with it closed.
- **Collision radar: Isolate's rungs 1–2** (Claude moves itself; end, then resume in its own worktree). They need the recording **H-X1** (about 8 real prompts in the excluded test folders).
- **Master controller, after H-M1:** M2's **[H-M1]** points (the built-ins' words, what "finished" means, the stale minutes, the run strip's place) and its "Not built (after H-M1)" list in the plan. **H-M3.1:** one recorded agent-team run (the user turns agent teams on; Kaava never does), so M3.1's reader is checked against real files.
- **Chief of Staff and Smart mode:** their hands-on round; CS6 UI's baseline case, CS8 at 60 tickets and CS9 in the harness; SM1's `smart4` and `smart40` cases (their plan, §6 and Part S; CS5, CS6's supervisor and CS8 at 12 tickets passed in the overnight round).
- **Project binders** (see Phase 1's "R: project model").
- **Multi-provider adapters** (the next section).
- **Launch prep:** parked.
- **kaava-native** (below).

## Later: every major agent CLI and model provider (a goal from 2026-11-24)
The user's words: "we should be able to work with all major providers and distributors of models easily." Claude comes first. Every phase keeps the door open:
- **Agent adapters.** Status signals, session recovery and transcripts, Spy, worktree creation and the Build Map lead role sit behind one adapter interface, with Claude Code as the first adapter. Adding Codex, Gemini CLI and others means writing an adapter plus recording its signals (as the Kaava look's Task 3 does for Claude).
- **R: launch profiles.** Providers and distributors (Anthropic, AWS Bedrock, Google Vertex, OpenRouter, local models such as Ollama) are mostly chosen by how an agent CLI is started. A profile sets a tab's start environment, like Windows Terminal profiles, per tab or per project. Kaava never edits the agents' own config files.
- **Key store.** API keys are encrypted at rest with DPAPI and passed only to the tab whose profile needs them. They are never written into a project, a log or a snapshot.
- **Researched and planned on 2026-11-26.**
  - The research is `docs/research/2026-11-27-agent-clis-and-providers.md`: ten CLIs and the provider variables per CLI. It also covers Orca's approach, which Kaava doesn't adopt: hooks written into each CLI's config, and an answer to the OSC 7501 probe.
  - The plan is `docs/plans/2026-11-27-agent-adapters-and-profiles.md`, about 25 agent hours:
    - Part A puts Claude behind the adapter seam, with no change of behaviour;
    - Part B is launch profiles and the key store;
    - Part C is **Codex CLI as the second adapter**.
    - **Part D (added 2026-11-29, the user: "ACP … great"): one ACP adapter.**
      - The Agent Client Protocol is a JSON-RPC protocol that many agents now speak (T3 Code drives Cursor, OpenCode, Kiro and others through it).
      - One adapter covers all of them, with structured turns, tool calls and permission requests instead of screen signals.
      - Claude and Codex keep their real terminal tabs. ACP is for agents whose own TUI Kaava doesn't model, so an ACP tab is a Kaava-drawn conversation, not a terminal.
      - Not yet planned in detail. It needs a research step first (the protocol version, which agents, and whether its permission requests fit Kaava's "never answers for you" rule).
      - **Researched and planned 2026-11-29:** `docs/research/2026-11-29-acp.md` and `docs/plans/2026-11-29-acp-adapter.md` (about 18 agent hours, phone approvals included as Task X9; its questions are at the end).
- **Phone approvals (the user, 2026-11-29: "one tap to Remote Control").**
  - The phone companion's "Needs you" push says what's waiting: the session, the tool and the command.
  - One tap opens exactly that session's dialog in Claude's own Remote Control, where the user approves.
  - Kaava still never types into a tab or answers a dialog. This sharpens the companion plan's "Open in Claude" (`docs/plans/2026-11-27-phone-companion.md`, CP13) into the approval path.

    Its questions for the user are at the end.
  - Found along the way:
    - Codex can't be pointed at another provider by environment alone, so its profiles use a `CODEX_HOME` folder the user prepares.
    - Claude's own settings `env` block beats a tab's environment, so the profile editor warns.
    - The supervisor applies Claude's title rule to every session (`timeline/capture.rs`). Part A fixes that.

## Alongside, low priority
- **kaava-native** (separate private repo): M1 is one live tab from the supervisor in a GPUI window, built against the tagged protocol.
