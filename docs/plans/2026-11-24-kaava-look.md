# Phase 0 · The Kaava look: implementation plan

> **For Claude:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task by task.

**Goal:** the live app gets the look and the shape decided in `docs/design/DESIGN.md`, around the terminal that Phase 0 Experiment 1 already proved. In practice:
- **The design system in the app.** Colour, type, spacing, radius and motion tokens, dark and light, generated from `docs/design/tokens.json` (v0.3.0) by the same tool that checks their contrast. No hand-typed colour anywhere else.
- **The S01 / Agents shell around the live terminal.** The prototype's layout (top bar, Workspaces sidebar, header row, session tabs, the terminal panel, the agent rail, the status bar) with the Agents preset as the default and Focus one click away.
- **Projects with status.** Sessions grouped by the folder they run in. Each project row shows **Needs you / Failed / Done / Working / Idle** with a glyph, a word and a colour, under DESIGN §7a's precedence and acknowledgement rules.
- **Alerts when an agent is done or needs you.** The four surfaces of DESIGN §7 (toast, project row, status pill, attention queue), plus the bell. None takes focus, none loops.
- **The terminal area keeps every behaviour it has today:** keys, paste, right-click, focus reports, Shift+Enter, IME, hidden-tab pausing, snapshots, the 50 ms tab show.
- **A screenshot-vs-mockup comparison page.** The user's mockup-tracking idea: the real app's screens next to the prototype's and the base mockup, with honest counts of what matches.

Only what today's data supports is built. Everything that needs Phase 1 (persistence, transcripts, binders, the Build Map's plan file, recovery) is listed in "Deferred", with the reason.

**Decisions made here (coordinator, under the user's delegation of design decisions):**
1. **Framework: Preact + `@preact/signals` for the chrome; the terminal area stays imperative.** Reasons and the alternatives weighed are under "Framework choice".
2. **"Needs you" is detected from the session's output stream, in the supervisor, read-only.** No Claude Code hooks, no config writes, no flags (blueprint 1.2, "native by default"). What exactly Claude Code emits is a research task (Task 3) before the detector is built (Task 13).
3. **A project is a working directory**, taken from the session's resolved `cwd`. The supervisor reports it (Task 2, an additive optional field). Grouping, worktrees and binders are Phase 1's project model.
4. **Presets built: Agents (default) and Focus.** Dev needs the inspector (Changes / Code / Preview), which has no data source yet; it is not shown until it does.
5. **Destinations (Mission Control, Agent Room, Strategy Studio, Agent Mesh, Settings), the top bar's other session views, the command palette, Peek, the preview grid and the team message field are not rendered in this step.** Each would be a pixel that does nothing yet (principle 3: "a feature has to earn a permanent pixel"). Every surface built here has a visible way in (bell, pill, switcher, Customize), so nothing needs the palette yet.
6. **The terminal's line height follows Windows Terminal, not the prototype.** DESIGN §12a's fallback "15px / 1.4" was the HTML prototype's. Parity is a gate, and xterm.js's `lineHeight: 1.4` would show about 30 % fewer rows than WT in the same window. The app uses WT's font face and size when found, Cascadia Mono 12pt (WT's own default) when not, and line height 1.0 (the font's own height, as WT) unless the WT profile sets `font.cellHeight`. DESIGN §12a is corrected in Task 17.
7. **Stopgap storage is `localStorage`, as `kaava.cwd` is today:** the theme, the layout preset, ambient light on or off, and up to 10 recent project folders. Nothing about sessions or alerts is stored. Phase 1 moves these keys into SQLite.

**Questions for the user** (the only ones; everything else is decided above):
- **Q1. Frameless window?** DESIGN §2 puts Windows caption buttons (minimise, maximise, close) in Kaava's own top bar, as Windows Terminal does. Doing that in Tauri 2 (`decorations: false`) loses one thing: the Snap Layouts flyout when hovering the maximise button. Win+Z, drag-to-edge snapping, double-click to maximise and the resize borders still work. *Recommended: yes, frameless as designed* (Task 11). Until answered, the shell is built under the native title bar (Task 10), so nothing waits on it.
- **Q2. Two-pane split view now?** The roadmap lists "tabs and splits" under Phase 1; the round-2 feedback asked for split view. Split view needs no Phase 1 data. *Recommended: build two panes (side by side, stacked) with one typing pane and Watch only in this step* (Task 15); three and four panes, and saving the arrangement, stay in Phase 1. If the answer is no, Task 15 and its gate are dropped, and Task 12 leaves the split keys to the PTY.
- **Q3. May the research spend a few real Claude prompts?** To learn what Claude Code writes to the terminal when it is working, finished, or waiting on a permission or a question, Task 3 must record real turns: about 5 short prompts in a scratch folder, on the user's account. *Recommended: yes.*

**Architecture:**

```
index.html: one CSS grid, static containers (never re-created)
┌ #topbar ───────────────────────────────────────────────────────────────┐  Preact root
├ #sidebar ┬ #header (breadcrumb · pill · Customize) ──────────┬ #rail ──┤  Preact roots
│ projects │ #tabrow: #tabs (imperative buttons) · + · Split  │ session │
│ + states │ #stage: terminal panel = strip (Preact) + #panes │ cards,  │
│          │          (#panes: xterm.js, owned by main.ts)    │ activity│
├ #statusbar (connection · counts · layout switcher) ──────────┴─────────┤  Preact root
└ #overlays (toast, attention queue, menus: position: fixed) ────────────┘  Preact root
```

- **One store, two writers' rules.** `src/state/store.ts` holds signals: sessions (with `cwd`, signals, alive, exit code), the current project, the session shown, the layout, the theme. `main.ts` (the terminal glue) writes session facts into it at the points where it already changes the DOM today. The chrome only reads it, and calls `actions` that main.ts implements (`activate`, `spawn`, `kill`, `openProject`, `focusTerminal`).
- **Two pure models.** `src/state/status.ts` turns events (`exited`, `activity`, signals, input sent, visits) into each session's state and each project's alerts, by DESIGN §7a. `src/state/projects.ts` turns `cwd`s into projects. Both have no DOM and no timers, and are tested table by table.
- **Render on events only.** The status model's output is published to the chrome at most 4 times a second per project (leading and trailing edge, one `setTimeout` armed only while something changed). Output frames never touch the store. With nothing changing, no timer, no `requestAnimationFrame` and no CSS animation is running.
- **The terminal area is not the framework's.** `#panes` and the tab buttons stay created and owned by `main.ts`, as today. Preact renders into sibling containers and never into `#panes`, so it can never re-create an xterm.js host, steal focus from the textarea, or reflow a terminal.
- **The supervisor adds two things, both additive and behind `welcome.features`:** each session's resolved `cwd` (Task 2), and a `signals` stream (Task 13): the terminal title, OSC 9;4 progress, bells and, if Task 3 shows it is needed, a screen marker. It is sent only to a client that asks for it (`watch_signals`), as `focus` is. kaava-native, built against `protocol-v1`, never asks and sees no change.

**Tech stack additions:**
- Runtime: `preact` and `@preact/signals` (about 6 KB min+gzip together), pinned to exact versions at least two weeks old, installed in Task 5 with the user's OK.
- JSX through Vite's own transform (automatic runtime, `importSource: 'preact'`). No Babel, no `@preact/preset-vite`.
- Nothing else. No component library, no CSS framework, no icon font: icons are the prototype's inline SVG symbols, and colours come only from tokens.

**Scope:** Windows only, Claude Code and PowerShell, as in Phase 0. The supervisor gains `cwd` and `signals`. The desktop gains the shell, the tokens, the status and project models, the alerts, the keys of DESIGN §9 that this step needs, WT's terminal font, two-pane split (Q2) and the comparison page.

**Out of scope:** see "Deferred to Phase 1 and later" at the end.

---

## Framework choice

The chrome has about 15 components with the states of DESIGN §8 (project row, state badge, tab glyph, pill, toast, queue item, rail card, menus, layout switcher). Lists are keyed and change a row at a time. Updates are rare (status changes, at most 4 a second per project) and must never touch the terminal.

| | Vanilla TS (today) | **Preact + signals** | Solid | Lit (lit-html, light DOM) |
|---|---|---|---|---|
| Shipped size (min+gz) | 0 | ~4.5 KB + ~1.6 KB | ~7 KB | ~3–5 KB |
| Build | none | Vite's JSX transform (oxc), nothing added | needs `vite-plugin-solid` and Babel | none (tagged templates) |
| Update cost | whatever is hand-written | a signal bound in JSX updates its text node directly, without re-rendering the component; otherwise a small VDOM diff of one component | finest-grained, no VDOM | diff of a template's dynamic parts |
| Keyed lists | hand-written reconciliation, the usual source of bugs | built in | built in | `repeat` directive |
| Types | full | full (TSX checked by `tsc`) | full | templates unchecked without an analyzer |
| Tests | DOM by hand | `render()` into jsdom (already a dev dependency), no testing library | needs `@solidjs/testing-library` or similar | `render()` into jsdom |
| Risk to the terminal | none | none if it never renders into `#panes` | same | shadow DOM breaks xterm.css; light DOM required |

**Recommendation: Preact with `@preact/signals`.** It costs about 6 KB on a 505 KB bundle (xterm.js and its WebGL addon). It adds no build plugin. The TSX is type-checked by the existing `tsc --noEmit`. Signals give Solid-like updates (one text node, one attribute) where it matters, the pill and the row counts, and the same signals are usable from the imperative tab row with `effect()`. Components render into jsdom with no extra test dependency. Vanilla would need hand-written keyed lists and popover focus handling, which is where bugs would hide. Solid's runtime is the best, but it needs a Babel-based compiler. Lit's templates are untyped, and its default shadow DOM conflicts with xterm.css.

**Kept small by rule:** no router, no global CSS-in-JS, no component library, no animation library. One `render()` per static container. Components read signals and call actions; they hold no session state of their own.

---

## Performance and parity gates

Each is measured in Task 0 (baseline, at `12cd364`) and again in Task 17, with the same harness and load. A FAIL blocks the merge, or gets a recorded deferral with the user's agreement. "Points" are % of one core. Medians of 4 rounds where CPU is measured, alternating baseline and new builds round by round, as the platform-optimization work did.

| # | Gate | Budget | Baseline (today) | How |
|---|---|---|---|---|
| K1 | **Whole app, agents-all-day** (8 claude-like + 1 flood, tab 1 shown, 160x45 sessions, window 1280x820); and the same with the 8 as Claude sessions with live title and cursor signals (the `signals` case, added after Task 13) | overhead ≤ baseline + 0.5 points; UI ≤ baseline + 0.5, in both cases | overhead 6.6 % (UI 3.6–4.2, supervisor 2.3–2.9) | `perf-sample.ps1 -App kaava -DesktopPid …`, 60 s after 25 s to settle |
| K2 | **Idle UI** (9 shells at their prompt; window shown and focused, then unfocused) | ≤ baseline + 0.2 points each; **0 animation frames and 0 style recalcs from the chrome** over 10 s unfocused | 0.86–1.53 % (focused, caret blink) | `perf-sample.ps1`; CDP `Performance.getMetrics` deltas (`RecalcStyleCount`, `LayoutCount`, `TaskDuration`) and an rAF counter |
| K3 | **Tab show (G7)**, the four cases of the headless VT plan's Task 12 (10 000-line tab first show, quiet 4 MiB tab, the flood tab first and later shows, a 10 s catch-up), in **Agents** and in **Focus** | ≤ 50 ms each | 9.9–47.8 ms | the `kaava:switch` measure over CDP (Task 0's harness) |
| K4 | **Project switch** (click a project row → its shown tab drawn), from and to a project whose shown tab floods | ≤ 50 ms | (new) | a `kaava:project` measure, same harness |
| K5 | **Status storm:** 20 sessions in 10 projects, each changing state 10 times a second for 20 s. The gate is this storm (the user's decision, 2026-11-25); `stormheld`, each state held past the supervisor's 300 ms settle, is recorded as a stress figure, not a gate | ≤ 4 chrome renders a second per project; **0 terminal fits**; UI ≤ the same load without signals + 0.5 points | (new) | render counter and `kaava:fit` marks over CDP; `perf-sample.ps1` |
| K6 | **Chrome DOM size**, 20 sessions in 10 projects, queue closed | ≤ 1 500 nodes outside `#panes` | ~40 | CDP `DOM.getDocument` count minus `#panes`'s subtree |
| K7 | **Bundle** | JS +≤ 30 KB min+gzip; CSS ≤ 40 KB unminified | JS 505 KB min (`index-*.js`), CSS 6 KB | `vite build`, sizes printed by the harness |
| K8 | **Supervisor signals cost**, agents-all-day with `watch_signals` on vs off | supervisor ≤ +0.3 points; echo latency within G3's budgets (idle p95 ≤ 1 ms, p99 ≤ 5 ms; flood p95 ≤ 15 ms, p99 ≤ 50 ms) | supervisor 2.3–2.9 % | `perf-sample.ps1`; `kaava-echo-bench --scenario flood` / `idle` |
| K9 | **UI memory**, typical load (8 claude-like) | private bytes ≤ baseline + 15 MiB | 254–255 MiB | `perf-sample.ps1` |
| K10 | **Parity:** every existing test passes with its assertions unchanged; the keyboard table (Task 12) shows only DESIGN §9's keys taken; the hands-on ★ checks pass again | exact | all pass | `pnpm test`; Task 17's hands-on round with the user |
| K11 | **Contrast and token use:** `build_tokens.py --check` 0 failing pairs; the app's CSS has no colour literal outside the generated tokens, no `backdrop-filter`, no infinite animation, and keyframes animate only `opacity` and `transform` | exact | 0 failing pairs | `python docs/design/tools/build_tokens.py --check`; `styles.lint.test.ts` (Task 1) |

Notes:
- **K3 in Agents is not the same pane as before.** The sidebar and rail take 512 px of a 1280 px window, so the pane is about 90 columns instead of 156. Snapshots are smaller and shows should be faster; **Focus** keeps the full width and is the like-for-like comparison with the headless VT plan's Task 12.
- **K2's chrome frames** are counted with xterm.js's caret blink off (Windows' setting, or the `caret_blink` mock), so the only thing that could draw is the chrome.

---

## Conventions for every task

As in the previous plans:
- Paths are relative to the repo root. The shell is PowerShell 5.1: chain with `;` and `if ($?) { … }`, not `&&`.
- **Tests must earn their pass:** real output, a boundary and a failing case, never a value the test made itself. Each new test is seen failing first, and each task's core is mutation-checked: break the code on purpose and watch a test fail. Each task lists the mutants to kill. **No snapshot tests** of rendered markup: tests assert roles, accessible names, words, classes that carry meaning, focus, and the messages sent to the supervisor.
- **Existing tests keep their assertions.** `main.test.ts`'s fixture changes once, in Task 5, to load the real `index.html` body; the assertions do not change. Any other edit to an existing test is called out in its task and reviewed.
- **Never build into the user's `target\` while their Kaava runs from `target\debug`.** Use `$env:CARGO_TARGET_DIR = "$env:TEMP\kaava-look-target"` for every Rust build and test, and a scratch `KAAVA_STATE_DIR` for anything that starts a supervisor. Never touch `%LOCALAPPDATA%\Kaava`.
- **Desktop runs for measuring use the harness's identifier `ai.kaava.desktop.perftest`; the user's hands-on test copy uses `ai.kaava.desktop.g7test`** (each its own WebView2 profile, so neither's `localStorage` is the user's), built with `pnpm tauri build --no-bundle` into the scratch target: `ui-perf.ps1 -BuildOnly` takes `-Identifier`, perftest by default; the hands-on copy is built with `-Identifier ai.kaava.desktop.g7test`. Two identifiers, because Kaava's single-instance plugin focuses the first window of an identifier and exits a second launch of it: a harness run must never meet the user's copy. (Before 2026-11-25 both used g7test.)
- Commit per task.

Verification commands used below:
- **TS:** `cd apps\desktop; pnpm test; if ($?) { pnpm typecheck }`
- **Tokens:** `python docs/design/tools/build_tokens.py --check`
- **Rust:** `$env:CARGO_TARGET_DIR = "$env:TEMP\kaava-look-target"; cargo test -p kaava-ipc; if ($?) { cargo test -p kaava-supervisor }`

---

### Task 0: The UI perf harness, committed, and the baseline

Every gate in this plan is a UI measure, and the G7 / whole-app harness of the last two plans lived in session scratchpads (`fin/m`, `op/m`, `plat/min`). It is rebuilt here and committed, so Task 17 measures with exactly what Task 0 measured.

**Files:**
- Create: `apps/desktop/scripts/ui-perf.mjs` (the driver), `apps/desktop/scripts/ui-perf-lib.mjs` (pure parts), `apps/desktop/scripts/ui-perf-lib.test.mjs`
- Create: `scripts/ui-perf.ps1` (builds the scratch-identifier desktop, launches it with a scratch state dir and WebView2 profile, runs the load, runs the driver, runs `perf-sample.ps1`)
- Modify: this plan, "Baseline" below

**What the driver does** (Node 22's built-in `WebSocket`, no dependency; CDP on WebView2 via `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9333`):
- **G7 / K3:** clicks tab buttons in two orders and reads the `kaava:switch` measures, as the headless VT plan's Task 12 did.
- **K4:** clicks project rows and reads `kaava:project` (once Task 5 exists; skipped before).
- **K2 / K5:** `Performance.enable`, then `Performance.getMetrics` before and after a window of N seconds; injects a counter on `requestAnimationFrame` and reads the `kaava:fit` and `kaava:render` marks.
- **K6:** counts DOM nodes outside `#panes`.
- **K7:** reads the sizes of `dist/assets/*`.
- Writes one JSON per run; `ui-perf-lib.mjs` turns runs into medians and the gate verdicts.

**Steps:**
1. Failing tests in `ui-perf-lib.test.mjs`: metric deltas (a counter that went backwards is an error, not a negative), the median of an even count, the verdict at exactly the budget (pass) and one unit over (fail), and the node count excluding a subtree.
2. Write `ui-perf-lib.mjs`, `ui-perf.mjs`, `scripts/ui-perf.ps1`.
3. Run the baseline at `12cd364`: K1, K2, K3 (Focus only: there is no Agents yet), K6, K7, K9, and K8's supervisor and echo numbers. Write the numbers into "Baseline" below.

**Verification:** `cd apps\desktop; pnpm test -- ui-perf-lib`, then `.\scripts\ui-perf.ps1 -Case g7,idle,whole -Rounds 4` produces a JSON with every number, and the user's own Kaava keeps running.

**Commit:** `perf(harness): the UI perf harness (G7, idle frames, whole app), committed; the Kaava look baseline`.

**Baseline** (2026-11-24, `12cd364`, release build with the scratch identifier, built from a worktree of that commit: `%TEMP%\kaava-look\bin-baseline-12cd364`; `.\scripts\ui-perf.ps1 -Case g7,idle,whole,typical,echo,bundle -Rounds 4`, 14:30-14:58 UTC, 0 failed runs). Medians of 4 rounds, ranges in brackets, % of one core. **Noise:** the user was working in VS Code on this PC throughout, and the user's own Kaava supervisor (`target\release`, 5 sessions) was running; Task 17 alternates the baseline and new bins round by round with this harness, which cancels most of that.

| # | Baseline at `12cd364` |
|---|---|
| K1 | agents-all-day (8 claude-like + 1 flood, tab 1 shown, 160x45, window 1280x820 at 125 %): **overhead 8.11** (7.80-8.37) = UI **4.98** (4.63-5.44) + supervisor **3.13** (2.91-3.20). Above the platform-optimization's 6.6; see the noise note |
| K2 | 9 shells at their prompt. UI **1.12** (0.83-1.35) focused, **0.08** (0.00-0.42) unfocused. Over 10 s focused: 34 animation frames asked for (32-34, the caret blink), 0 style recalcs, 0 layouts. Over 10 s unfocused: **0 animation frames, 0 style recalcs, 0 layouts**, task time 0.0 ms. No `kaava:fit` or `kaava:render` marks exist yet |
| K3 | Focus (the full-width app), each case's `kaava:switch`: 10 000-line tab, first show **15.1 ms** (10.0-21.0); quiet 4 MiB tab, first show **24.4** (9.6-31.9); flood, first show **44.2** (38.9-49.3); flood, later shows **39.7** (32.8-49.2, 12 shows); 10 s catch-up **13.1** (10.5-18.2, 8 shows). Every show within 50 ms |
| K4 | none yet (no projects before Task 5) |
| K5 | none yet (needs signals, Task 13) |
| K6 | DOM nodes outside `#panes`, every node counted (text nodes and `<head>` included): **72** (9 tabs, idle), **74** (8), **80** (9), **90** (11). The "~40" above counted elements only |
| K7 | JS **504.8 KB** min (134.5 KB gzip), CSS **6.1 KB** |
| K8 | supervisor under agents-all-day **3.13** (as K1). Echo (`kaava-echo-bench --scenario flood`, no UI): idle p95 **0.27 ms**, p99 **0.34** (0.32-0.50); under the flood p95 **0.19**, p99 **0.24** (0.19-0.35) |
| K9 | 8 claude-like: UI private bytes **246.2 MiB** at the end of the sample (236.2-250.2), the most seen **246.6** (243.4-251.8) |
| K10 | every test passes (877 TS tests, the Rust workspace) |
| K11 | `build_tokens.py --check`: 0 failing pairs |

**As built (Task 0):**
- `apps/desktop/scripts/ui-perf-lib.mjs` holds the pure parts: metric deltas, the median, verdicts, the DOM node count, the load spec, the G7 click orders, a synthetic Claude-like capture, the echo bench's output, and the summary. It has 22 tests in `ui-perf-lib.test.mjs`, seen failing first (no module).
  - Mutants killed, 9 of 9 real ones: a delta allowed to go negative, the even median taking the upper value, the median sorting in place, the verdict strict at the budget, the verdict loose by one, the excluded element's subtree counted, shadow roots skipped, the capture cut short of its size, a zero count accepted. One more was equivalent: deleting the children of a skipped element.
- `apps/desktop/scripts/ui-perf.mjs` is the driver. `load` spawns the sessions. `drive` runs `g7`, `idle`, `whole` and `typical` over CDP, calling `perf-sample.ps1` itself so that CDP focus emulation lasts through the sample. `bundle`, `echo` and `summary` read the other results.
- `scripts/ui-perf.ps1`:
  - `-BuildOnly`, `-Label` and `-Source` build a bin.
  - `-Bin` takes several bins, alternated round by round.
  - It prints the medians at the end. Results go to `%TEMP%\kaava-look\perf-*`.
- **Deviations:**
  - The quiet 4 MiB tab is a synthetic Claude-like capture made by `claudeLikeText`: coloured lines, boxes, and spinner lines redrawn in place. The headless VT plan used a real capture, kept in a session scratchpad, which could hold private text.
  - The 10 000-line tab is `kaava-loadgen flood --frames 10000`, where the headless VT plan used a 2 s flood.
  - K3's numbers are therefore not those of the headless VT plan's Task 12.
- **The measured window never takes the user's place.** The user works in other windows on this PC.
  - The first attempt restored the window whenever it was minimized. That popped it back up each time the user minimized it, and was dropped.
  - The window is now moved right of every monitor as soon as it exists: restored, same size, never activated.
  - Chromium's occlusion tracking is off (`--disable-features=CalculateNativeWinOcclusion`), so the page stays visible and draws (65-102 animation frames a second there).
  - "Focused" is CDP focus emulation, with the shown terminal's textarea focused.
  - When the launch itself took the foreground (Windows allows that after the user has been idle), the foreground was handed straight back: 635 ms in all over the 16 launches of the baseline, 49-60 ms each.
  - A run whose page is hidden at its start or end fails instead of counting. The first full attempt was discarded for that reason: the user had minimized the window, so the page was hidden and the tab shown paused.
- K3 is measured in Focus only, as planned. K4 and K5 are skipped until Tasks 5 and 13.

**As built (the foreground guard, added after Task 8).** In Task 8's runs the measured window was still the foreground window at the 25 s check in 11 of 16 runs, so the user's keys could have gone into it. `ui-perf.ps1` now watches every UI run from the launch to the stop:
- **Every 50 ms** (`-GuardMs`; about 63 ms with PowerShell's overhead), if any window of the desktop process is the foreground window, the foreground goes back to the window the user had last. That window is kept across runs. The hand-back tries, in order: `SetForegroundWindow`; the same with this thread attached to the foreground thread's input; `SwitchToThisWindow`; and as a last resort, minimize then restore without activation. It never sends input.
  - The first smoke test showed why the layers are needed. The second launch in a row could not be handed back with a plain `SetForegroundWindow` (no valid target, then refused), and held the foreground for 6.2 s. With the layers, the attached-input step took it back.
- **Each poll is logged** to `<run>.guard.tsv`: time, phase, in front or not, and the last-input tick (`GetLastInputInfo`). `ui-perf.mjs guard` turns the log into the run's verdict with `ui-perf-lib` `guardRun`, written to `<run>.guard.json` and into the run's JSON.
  - The time in front is counted as an upper bound: each incident runs from the last poll before it to the first poll after it.
  - **More than 200 ms in all fails the run** (`-MaxFrontMs`). Two failed runs stop the harness.
- **The user's activity.** The driver starts only once the user has been idle for 10 s (`-UserIdleSeconds`, `idleGate`), waiting at most 300 s. Any input while the driver measures makes the run `retry-user-active`. Retries go up to 2 (`-Retries`, `guardNext`), and then the run is skipped. Retried, skipped and failed runs keep their files, and `summarize` leaves them out of the medians. The summary prints every run's foreground time, incidents, inputs and verdict.
- **Tests:** 16 new in `ui-perf-lib.test.mjs`, seen failing first (no functions).
  - **Mutants killed, 18 of 18:** the incident counted from its own poll, or to its last poll; failing at exactly 200 ms; the budget option ignored; input counted in every phase; the first drive poll not compared with the one before; a run that never drove not skipped; user activity winning over a foreground failure; an empty log passing; a foreground failure retried; the retries off by one; an unknown verdict counted; the idle gate strict; the idle gate never skipping; the summary counting rejected runs; the summary dropping runs that have no guard (older results); the parser accepting a bad flag; the parser accepting an extra field (it lived at first, so a test was added).

---

### Task 1: The design tokens in the app

**Files:**
- Modify: `docs/design/tools/build_tokens.py` (also writes the app's copies; `--check` also fails if they are stale)
- Create (generated, never edited by hand): `apps/desktop/src/design/tokens.css`, `apps/desktop/src/design/tokens.ts`
- Create: `apps/desktop/src/design/tokens.test.ts`, `apps/desktop/src/styles.lint.test.ts`
- Modify: `apps/desktop/src/styles.css` (every colour, size and font from `--k-*`), `apps/desktop/src/main.ts` (`NAVY_GOLD` replaced by the generated terminal theme)

**What is generated:**
- `tokens.css`: exactly `docs/design/tokens.css` (dark on `:root`, light on `[data-theme="light"]`, auto by media query, the `.k-dark` islands, reduced motion).
- `tokens.ts`:
  - `TERMINAL_THEME: ITheme` from `themes.dark.terminal` (xterm.js's canvas and WebGL renderers cannot read CSS variables; the terminal is a dark island in both themes, DESIGN §12);
  - the durations JS needs as numbers: `DUR_PULSE`, `DUR_HIGHLIGHT`, `DELAY_TOAST_COLLAPSE`, `DELAY_PEEK`;
  - the layout sizes JS needs: none today (CSS does the layout); the module exports only what a caller uses.

**Theme switching:** `<html data-theme="dark|light|auto">`, set before first paint from `localStorage['kaava.theme']` (default `dark`) by a few lines at the top of `main.ts`. The terminal panel and its strip carry `k-dark`.

**The terminal palette changes** from the hand-picked `NAVY_GOLD` to `terminal.*`, which `build_tokens.py` checks: all 16 ANSI colours and the foreground ≥ 4.5:1 on the terminal background, `brightBlack` included (5.81), which `NAVY_GOLD`'s `#5c6370` does not reach. The background becomes `#071227` (`surface.terminal`).

**Steps:**
1. Failing tests:
   - `tokens.test.ts`: for **every** `$value` leaf of `tokens.json`, the variable named by the generator's rule (`--k-…`, kebab-cased, with the group prefixes) appears in `src/design/tokens.css` with that value, in the right block (dark leaves in `:root`, light leaves in `[data-theme="light"]`); `TERMINAL_THEME` equals `themes.dark.terminal` key by key; `DUR_PULSE` equals `motion.duration.pulse`. Fails today (no files), and fails whenever `tokens.json` changes without regenerating.
   - `styles.lint.test.ts`: every `.css` under `src/` except `design/tokens.css`: no `#rgb`/`#rrggbb`, `rgb(`, `hsl(` literal; no `backdrop-filter`; no `infinite`; every `@keyframes` block sets only `opacity` and `transform`; every `animation` declaration sits under a selector that a `prefers-reduced-motion: reduce` block turns off. Seen failing on today's `styles.css` (it has hex colours).
2. Extend `build_tokens.py` (`APP = repo/apps/desktop/src/design`), regenerate, rewrite `styles.css` on tokens, swap the theme in `main.ts`.
3. Mutants: a stale `tokens.css` (one value edited), a missing light block, a terminal colour off by one, a keyframe animating `width`, an `animation` with no reduced-motion override.

**Verification:** Tokens; TS. By eye (`pnpm tauri dev` with the scratch identifier): the app looks as before, in the new colours.

**Commit:** `feat(desktop): design tokens generated from tokens.json; the terminal uses the checked ANSI palette`.

**As built (Task 1):**
- **The generator.** `build_tokens.py` also writes `apps/desktop/src/design/tokens.css`, exactly `docs/design/tokens.css`, and `tokens.ts`.
  - `tokens.ts` holds `TERMINAL_THEME` (its `selection` becomes xterm.js's `selectionBackground`), `DUR_PULSE` 700, `DUR_HIGHLIGHT` 900, `DELAY_TOAST_COLLAPSE` 8000 and `DELAY_PEEK` 400.
  - `--check` also fails, naming the file, when either copy is stale. Line endings are ignored, since git may check them out as CRLF.
- **`motion.budget` is not CSS.** Its leaves are numbers for code, and the generator's rule never emitted them. `tokens.test.ts` names it as the one exclusion, and fails if any other group of `tokens.json` goes unchecked.
- **The theme.** `styles.css` now takes every colour, font, font size and spacing from `--k-*`. Sizes are unchanged (the pane padding is `space-3 space-2 0 space-5`, as before).
  - Literal sizes are left only where no token exists: the 5 px and 3 px paddings, and `#cwd`'s 280 px, which goes in Task 5.
  - Surfaces: canvas for `body`, chrome for the toolbar and status bar, `surface.terminal` for `#panes`. Tabs and buttons gained the `surface.hover` hover.
- **`main.ts`** uses `TERMINAL_THEME`. It sets `<html data-theme>` from `localStorage['kaava.theme']` through `design/theme.ts` `storedTheme`, which gives dark when nothing is stored, when the value is anything else, or when storage throws. `#panes` carries `k-dark`.
- **Tests,** each seen failing first:
  - `tokens.test.ts`, 7 tests (failing at first: no files);
  - `styles.lint.test.ts`, the lint's own 4 cases plus each CSS file (failing at first: 7 findings in today's `styles.css`, all hex colours);
  - `theme.test.ts`, 2 tests (failing at first: no module).
  - `src/testing/node-e2e.d.ts`, the tests' Node typings, gained `path.dirname`, `path.resolve` and `path.relative`, `readdirSync` with file types, and `fileURLToPath(string)`.
- **Mutants killed, 10 of 10:**
  - a stale `tokens.css`, caught by the test and by `--check`;
  - a missing light block;
  - a terminal colour off by one, caught by the test and by `--check`;
  - a keyframe animating `width`;
  - an `animation` with no reduced-motion override;
  - a colour literal in `styles.css`;
  - a wrong `DUR_PULSE`;
  - `storedTheme` keeping an unknown value.
- **Not done here:** the by-eye check under `pnpm tauri dev`. The window would sit on the user's screen. A CDP screenshot of the off-screen scratch build stands in for it; see the report.

---

### Task 2: Protocol: each session's working directory (`SessionInfo.cwd`)

Today `SessionInfo` has no folder, so a UI that reconnects cannot tell which project a session belongs to; the folder is only in the `#cwd` box at spawn time.

**Files:**
- Modify: `crates/kaava-ipc/src/messages.rs` (`SessionInfo.cwd: Option<String>`, `#[serde(default, skip_serializing_if = "Option::is_none")]`)
- Modify: `crates/kaava-supervisor/src/session.rs` (keep the **resolved** cwd: the spawn's `cwd`, or the user's profile folder when it was null, as the console was started)
- Modify: `crates/kaava-ipc/fixtures/server_msgs.json` (one `sessions` and one `spawned` case with `cwd`; the existing cases without it stay)
- Modify: `apps/desktop/src/protocol.ts` (`cwd?: string`; `isSession` accepts it absent or a string, rejects any other type), `protocol.test.ts`
- Modify: `crates/kaava-ipc/tests/contract.rs`, `server_contract.rs`

**Compatibility:** additive and optional. An older supervisor omits it; the UI then groups such sessions under one project named "Sessions". A `protocol-v1` client ignores the field: `SessionInfo` has no `deny_unknown_fields` (a test pins that, below). `protocol.ts`'s rules gain one line.

**Steps:**
1. Failing tests:
   - Rust: a `SessionInfo` JSON with `cwd` deserializes into a struct **without** the field (a local copy of v1's `SessionInfo`, the shape kaava-native has), and one without `cwd` deserializes into the new struct as `None`;
   - Rust e2e (`server_e2e.rs`): spawn with `cwd = <tempdir>` → `spawned` and `sessions` carry that path; spawn with `null` → the profile folder (`USERPROFILE` of the session's environment);
   - TS: the fixtures parse; `cwd: 5` is rejected; an absent `cwd` is accepted.
2. Implement.
3. Mutants: `cwd` always null, the request's null passed through unresolved, `skip_serializing_if` dropped (older fixtures then differ), `isSession` accepting a number.

**Verification:** Rust; TS.

**Commit:** `feat(protocol): sessions report their working directory (optional, additive)`.

**As built (Task 2):**
- **The field.** `SessionInfo.cwd: Option<String>` has `#[serde(default, skip_serializing_if = "Option::is_none")]`.
  - `SessionManager::spawn` sets it from the spec's resolved `cwd`. `programs::spawn_spec` resolves it to the folder asked for, or to the profile environment's `USERPROFILE` when that was null or blank.
  - A spawn into a missing folder is refused as before, so the console never falls back silently.
- **Fixtures.** `spawned_cwd` and `sessions_cwd` are new; the second has a UNC path. The existing entries are unchanged and still serialize without the field.
- **`protocol.ts`.** `cwd?: string`. `isSession` rejects any other type, `null` included: the supervisor never sends one. The protocol rules gained one line.
- **Tests:**
  - `server_contract.rs` checks the fixture in both directions, new entries included.
  - `a_protocol_v1_client_reads_a_session_that_has_a_cwd` deserializes into a local copy of v1's `SessionInfo`.
  - `a_session_from_an_older_supervisor_has_no_cwd_and_is_sent_without_one`.
  - `server_e2e.rs` `sessions_report_the_folder_they_run_in`:
    - a temp dir in, the same path out in `spawned` and `sessions`;
    - `Get-Location` in the shell prints it;
    - null gives `USERPROFILE`.
  - TS: the folder parsed when it is a string, absent when the session has none, and `5`, `null`, `true`, an array or an object rejected.
- **Changes to existing tests: construction only.** The `SessionInfo` literals in `contract.rs`, `server_contract.rs`'s `info()`, and the unit tests in `backlog.rs`, `server.rs` and `session.rs` gained `cwd: None`. No assertion changed.
- **Seen failing first:**
  - the contract tests did not compile without the field (E0560, E0609);
  - the TS rejection test failed against the old `isSession`;
  - the e2e test failed with the field always `None` (left `None`, right the profile folder).
- **Mutants killed, 6 of 6:**
  - `cwd` always null;
  - the request's null passed through unresolved;
  - `skip_serializing_if` dropped;
  - `isSession` accepting a number;
  - `isSession` accepting null;
  - `isSession` ignoring `cwd`.

---

### Task 3: R: what Claude Code tells the terminal

"Done" and "needs you" for a session that does not exit must come from what Claude Code writes to its terminal. Kaava will not install hooks, change Claude's settings or pass flags (blueprint 1.2). This research finds which signals exist in Kaava's sessions and how reliable each is. **Needs the user's OK for real prompts (Q3).**

**Files:**
- Create: `docs/research/2026-11-2x-claude-terminal-signals.md`
- Create: `crates/kaava-supervisor/tests/fixtures/claude-signals/*.bin` (recorded raw output, from a scratch folder with nothing private in it; each file checked by eye before commit) and a `README.md` listing each recording's Claude Code version, scenario and environment
- No product code. Recording uses a scratch supervisor and `SessionManager::raw_scrollback` (the headless VT plan's Task 12 added it), or `kaava-engine-dump`.

**Scenarios** (each recorded in Kaava's environment, and again with `WT_SESSION` / `WT_PROFILE_ID` set as Windows Terminal sets them, to see whether Claude Code changes what it emits; and once in Windows Terminal itself, watched by eye (its tab title and taskbar progress), since WT records no raw output, to know what parity looks like):
1. start and sit at the prompt;
2. a short turn that finishes (working → idle);
3. a turn that asks for a permission (an edit or a shell command in the default permission mode), then answered;
4. a turn that asks the user a question;
5. a long turn left running while the tab is hidden;
6. `/exit` and Ctrl+C twice.

**What to catalogue, per scenario, with timestamps:**
- OSC 0 / OSC 2 titles (Claude Code sets a title; does it change between working and idle, and is a spinner glyph animated in it?);
- OSC 9;4 progress (ConEmu / Windows Terminal taskbar progress): set while working, cleared when done?
- BEL (0x07 outside a string) and OSC 9 / OSC 777 / OSC 99 notifications, which Claude Code's notification channel may use when it waits;
- mode changes that track the prompt (focus reports `?1004`, bracketed paste `?2004`, cursor visibility `?25`);
- **screen markers** on the engine's screen, as a last resort: the working line's "esc to interrupt", the permission prompt's options, the empty prompt box.

**Decision rule written into the doc,** in order of preference, each with its measured precision on the recordings:
1. standard sequences (OSC 9;4, BEL, OSC 9/777/99, OSC 2) over screen text;
2. a signal must separate *working*, *idle after work* and *waiting on the user* in every recording, with **no false "needs you" in any working recording**;
3. a screen marker is used only if no sequence separates *waiting* from *idle*, and then only on the bottom rows of the engine's screen, matched as whole phrases;
4. what Kaava would have to change to receive a better signal (for example setting `WT_SESSION`) is written up as a parity question for the user, not done.

**Verification:** the doc's table has every scenario × signal; each fixture replays through `kaava-engine-dump` to the screen the doc describes.

**Commit:** `docs: R what Claude Code tells the terminal (working, done, needs you), with recordings`.

**As built:** `docs/research/2026-11-24-claude-terminal-signals.md`, recordings in `crates/kaava-supervisor/tests/fixtures/claude-signals/` (Claude Code 2.1.330, 5 turns). Claude Code writes no OSC 9;4, BEL or OSC 9/777/99 here, with or without `WT_SESSION`. The rule for Tasks 4 and 13: **working** when the OSC 0 title starts with a spinner glyph (`◐`/`◑`, anything but `✳`); otherwise **needs you** when the cursor is hidden (DECTCEM); otherwise **idle / done**; each state counts after holding 300 ms. On the recordings: every sample agrees with the hand labels (3 782 of 3 782), with 5 of 5 "needs you", 5 of 5 "done" and no false change. No screen marker is needed. The Windows Terminal by-eye check moves to the next hands-on round, and `WT_SESSION` parity is a question for the user (the doc, section 5).

---

### Task 4: The status model (pure)

**Files:**
- Create: `apps/desktop/src/state/status.ts`, `status.test.ts`

**Model:**
- **Session state** (what the session is, shown where the session is: tab, pane header, rail card): `starting`, `working`, `idle`, `needsYou`, `done` (exited 0, or idle after a turn while unseen), `failed` (exited non-zero, or ended with its supervisor), `ended` (closed by the user: no alert). Words and glyphs from DESIGN §7.
- **Events in:** `spawned`, `exited(code)`, `killedByUser`, `supervisorGone`, `activity`, `signals(title, progress, bell, marker)` (Task 13's facts, mapped by Task 3's rule), `inputSent` (the user typed into that session), `shown(session)` / `visited(project)`, `markAllSeen`, `windowFocus(boolean)`.
- **Project alerts** (the unseen part: sidebar, pill, bell, queue): per project, the sets of unseen Done, unseen Failed, Needs-you (with a "lit" flag while unseen), and the working count.
- **Rules,** each a test, from DESIGN §7 and §7a:
  - precedence **needs you > failed > done > working > idle** for a row's colour; the counts line lists every non-zero count in that order ("2 need you · 1 done");
  - **visiting a project** acknowledges its Done and Failed and unlights its Needs-you rows; **the Needs-you badge stays until the agent is answered** (its signals leave "waiting", or the user sends it input);
  - an event in the current project for a session **on screen** (shown, window focused) lights nothing and raises no toast; it pulses that session's tab;
  - **Mark all seen** acknowledges every Done and Failed and unlights every row, and never clears a Needs-you badge;
  - repeated events merge (a second bell while already Needs-you is one item);
  - a session the user closed raises nothing; a supervisor that went away marks its sessions failed with the reason "the supervisor stopped";
  - toasts: one at a time with a count; Done and Failed fold into the bell after `DELAY_TOAST_COLLAPSE`; Needs-you stays until handled (decided rows 10, 18). The model says *what* to show and *until when*; the component owns the one timer;
  - **without signals** (an older supervisor, or a session whose program emits none, such as a shell): `exited` gives Done or Failed, `activity` keeps today's dot, and nothing is called Working or Needs you. The model never guesses.
- **Outputs:** per-project row view (colour state, badge word, counts line, lit, arrival kind for the one-time pulse or highlight, accessible name such as "DippMe: 2 need you, 1 done, new"), the pill's counts, the bell's count (Needs you only), the queue's groups, the toast.
- **Throttle helper:** `publishThrottled(fn, 250)` (leading and trailing, one `setTimeout` armed only while there are changes), used by the store in Task 5.

**Steps:**
1. Failing tests, table-driven, one per rule above plus: the accessible name of each state; the arrival kind set only on the event that caused it and cleared by the next publish; "1 need you" vs "2 need you" wording; a project with only shells is never Working; the throttle publishes at once, then at most once per 250 ms, and leaves **no timer pending** once quiet (`vi.getTimerCount() === 0`).
2. Implement.
3. Mutants: precedence order swapped (failed over needs you), visiting clears the Needs-you badge, Mark all seen clears Needs-you, an on-screen event raises a toast, the closed session alerts, the throttle leaves its timer armed, the fallback calls a session Working on `activity`.

**Verification:** TS.

**Commit:** `feat(desktop): the status model (session states, project alerts, acknowledgement), pure`.

**As built (Task 4):**
- **The files.**
  - `src/state/status.ts`: `StatusModel` (`apply(event)`, and `publish(nameOf)`, which returns every surface's view and clears the one-time arrivals), `countsLine`, and `publishThrottled`.
  - `src/state/agents.ts`: the agent adapters.
  - `src/state/status.test.ts`: 44 tests, seen failing first (no module, then no Claude rule).
- **Agent-agnostic (the user's constraint, 2026-11-24).** Kaava will one day host other agent CLIs (Codex, Gemini), so the model knows nothing about Claude: states, precedence and acknowledgement are generic.
  - Agent-specific detection sits behind `AgentAdapter { id, detect({ program, title }), classify(signals) -> working | waiting | idle | unknown }`. Signals are raw facts: title, OSC 9;4 progress, bell, marker and the settled cursor visibility. The model keeps each session's latest values (a `signals` event carries what changed; a bell counts for its own event only) and asks the adapter about them.
  - `CLAUDE` is the only adapter. It detects `program === 'claude'`. Task 3's research landed while this task was built, so the adapter carries its rule instead of the planned stub: **working** while the title starts with a spinner glyph and a space (anything but `✳`); otherwise **waiting** (Needs you) while the cursor is hidden; otherwise **idle**. With neither a title nor the cursor known, it says `unknown`. A bell, progress or a marker alone says nothing about Claude Code. The 300 ms hold is the supervisor's (Task 13 sends settled values). Until Task 13 sends signals, no session gets any, so today every session shows only the neutral states.
  - A session no adapter detects (a shell, another CLI) is never Working or Needs you: it shows Starting, then Idle with the activity dot, then Done or Failed from its exit.
  - Tests cover these: an unknown program ("codex", "gemini", "shell", "") sending every kind of signal, Claude's spinner title and hidden cursor included; the Claude rule, case by case (14 cases); a Claude session through the research recording's sequence, with both orders of title and cursor at a permission prompt; and the model asking only the adapter that detects the session.
- **Interpretations, each with a test:**
  - *On screen* means shown, in the current project, with the window focused. *Here* means in the current project with the window focused.
  - An event *here* lights nothing and adds no unseen Done or Failed, because it is already seen. It still raises a toast when the session is not on screen, and it pulses the tab.
  - With the window unfocused, the current project alerts like any other.
  - Done means the signals went working → idle while the session was off screen. On screen, the same change is Idle.
  - An exit code of null is Failed.
  - Input sent answers a Needs you, and the state becomes Idle until signals say more: Working is not guessed.
  - Failed toasts fold after `DELAY_TOAST_COLLAPSE`, as Done toasts do (DESIGN decided row 18).
  - Events added to the plan's list: `removed` (the tab was closed), `toastTimeout` (the toast component's one timer), and `toastLater`.
- **Open point for the user.** The constraint's wording says "working/idle from activity" for a session with no adapter. This plan says nothing is called Working without signals, and one of its listed mutants is exactly that. `activity` comes only for a held hidden tab, so calling it Working would be a guess. The plan's rule is kept: such a session is Idle with the dot. Changing it is one line plus one test.
- **Mutants killed, 25 of 25:**
  - precedence: failed over needs you, and done over failed;
  - acknowledgement: visiting clears the Needs you badge, Mark all seen clears Needs you, the current project lights its row;
  - on screen: a Needs you raises a toast, a Done or Failed raises a toast (it lived at first; the on-screen exit test was added);
  - closing and stopping: the closed session alerts on its exit, a supervisor that stops spares its live sessions;
  - the throttle: it leaves its timer armed, it does not publish at once;
  - agents: the fallback calls activity Working, an unknown program's bell is Needs you;
  - the Claude rule: a bell is Needs you, the `✳` title counts as working, any non-`✳` title is working, the cursor is ignored, the cursor is checked before the title, no facts is idle;
  - the model classifies only the event's own signals, not the session's latest (it lived at first; the cursor-then-title order was added to the test);
  - a repeated waiting signal makes a new item;
  - the wording "1 need you";
  - an arrival not cleared by `publish`;
  - Done toasts that never fold;
  - input that does not answer.

---

### Task 5: The shell, the framework and the store

**Files:**
- Modify: `apps/desktop/package.json` (exact `preact`, `@preact/signals`), `pnpm-lock.yaml`, `tsconfig.json` (`"jsx": "react-jsx"`, `"jsxImportSource": "preact"`), `vite.config.ts` (the JSX transform's automatic runtime and import source)
- Modify: `apps/desktop/index.html` (the grid of static containers in "Architecture"; `#tabs` and `#panes` keep their ids)
- Create: `apps/desktop/src/state/store.ts` (signals and the `actions` interface), `apps/desktop/src/state/projects.ts`, `projects.test.ts`
- Create: `apps/desktop/src/ui/mount.tsx` (one `render()` per container), `apps/desktop/src/ui/shell.css`, `apps/desktop/src/ui/icons.tsx` (the prototype's SVG symbols that are used, inline)
- Create: `apps/desktop/src/testing/render.ts` (renders synchronously in tests: `options.debounceRendering = (cb) => cb()`)
- Modify: `apps/desktop/src/main.ts` (writes session facts into the store; implements `actions`; `Tab.activity` becomes a field, mirrored to the button's class; spawn takes the current project's folder instead of `#cwd`), `main.test.ts` (fixture only, below)
- Create: `apps/desktop/src/shell.test.ts`

**Projects model (`projects.ts`, pure):**
- key: the `cwd` normalized for Windows (drive letter case, `/` → `\`, no trailing separator, compared case-insensitively; UNC kept); name: the folder's last segment, with the parent added only when two projects share a name;
- order: first seen, stable; the current project; each project's last shown session;
- recent folders: up to 10 in `localStorage['kaava.projects.recent']`, so a project with no live session can still be opened from the sidebar's **+** (a path box with the recent list; no folder dialog, which would need a plugin install).

**Layout (Agents, DESIGN §3):** top bar 48 px, sidebar 248 px (228 under 1600 px wide), header 52, tab row 40, stage with 8 px gutters, rail 300 (284 under 1600), status bar 30. **Every track has a fixed size**, and the chrome regions get `contain: strict` (or `layout paint` where content height varies), so a changing count or word can never change the stage's size and refit a terminal. Under 1200 px the rail goes slim (52 px); under 960 px the sidebar collapses to 56 px, so the terminal keeps ≥ 60 % of the window (DESIGN §3).

**`main.test.ts`'s fixture:** `start()` loads the body of the real `apps/desktop/index.html` instead of its hand-written six elements. Every assertion stays. (This makes the tests cover the real markup; the hand-written fixture would have let the shell drift from what the tests check.)

**Steps:**
1. Failing tests:
   - `projects.test.ts`: `C:\Work\App\` and `c:/work/app` are one project; `\\server\share\x` stays UNC; two `app` folders get their parents in the name; order is stable when a project's sessions all close and one reopens; the recent list is capped at 10, most recent first, and survives a throwing `localStorage`.
   - `shell.test.ts` (the real `main.ts`, jsdom, the fake WebSocket of `main.test.ts` moved into `testing/fake-socket.ts`):
     - sessions with two `cwd`s make two project rows; the tab row shows only the current project's tabs (`hidden` on the others);
     - clicking the other project's row shows its last shown tab: the socket gets `pause` for the tab left and `resume` (or `attach`) for the tab shown, and a `kaava:project` measure is recorded when its catch-up is drawn;
     - **a store update never fits a terminal:** with `FitAddon.prototype.fit` spied, 100 status changes cause 0 calls; a layout preset switch causes exactly 1 for the shown tab;
     - Preact never renders inside `#panes` (a MutationObserver on `#panes` sees only xterm.js's own nodes while the chrome re-renders).
   - `main.test.ts` passes unchanged in its assertions.
2. Install the two packages (with the user's OK), set up JSX, write the shell, the store and the mount.
3. Mutants: a project key that is case-sensitive, `spawn` ignoring the current project, a status publish that calls `fit`, the tab filter showing every project's tabs, the chrome rendering into `#panes`.

**Verification:** TS; `pnpm build` and K7's sizes; by eye in the scratch-identifier app at 1280x820 and 1920x1080.

**Commit:** `feat(desktop): the Agents shell around the terminal, with projects from each session's folder`.

**As built (Task 5):**
- **Packages** (the user's OK, 2026-11-24): `preact` **11.2.0** (2026-11-06) and `@preact/signals` **2.11.4** (2026-10-27; it brings `@preact/signals-core` 1.14.5, 2026-10-27), exact versions, with the lockfile. JSX: `tsconfig` `react-jsx` with `jsxImportSource: preact`, and Vite's own oxc transform (`oxc.jsx`, automatic runtime). No plugin.
- **The shell.** `index.html` is the grid of static containers: `#topbar`, `#sidebar`, `#header`, the tab row (`#tabs`, main.ts's, and `#tab-actions`), the terminal panel (`#strip`, `#panes`, `#term-empty`), `#rail`, the status bar (`#status`, main.ts's, and `#statusbar`) and `#overlays`. `ui/shell.css` has every track fixed (DESIGN §3's sizes; 228 / 284 under 1600 px; the rail slim under 1200, the sidebar collapsed under 960) and `contain: strict` on every chrome region. `ui/mount.tsx` renders one root per container.
  - The top bar has room at its right for Task 11's caption buttons (Q1 yes). The terminal panel is one child of the stage grid, so Task 15's two panes (Q2 yes) can sit beside it without changing the grid.
  - The rail track exists in Agents (Task 9 fills it); until then it shows the project's name and Task 9's one muted line.
- **`state/projects.ts`** (pure): folder keys as Windows compares paths (case, `/`, trailing separator; UNC kept; a drive root is `c:\`), names from the last segment with the parent folder added only while two shown projects share a name, first-seen order, each project's last shown session, and the recent folders (`kaava.projects.recent`, 10, most recent first; storage that throws or holds garbage gives `[]`). The old `kaava.cwd` box value seeds an empty recent list once.
- **`state/store.ts`**: signals (sessions in tab order, shown, current project, the shown projects, the status view, connection, layout, recent folders) and the `Actions` main.ts implements (`activate`, `spawn`, `kill`, `close`, `openProject`, `openFolder`, `focusTerminal`, `setLayout`, `feed`). The status model is published through `publishThrottled(…, 250)`. Counters for the harness (`window.kaavaCounters.render`, `.fit`) instead of performance marks, which would pile up all day.
- **`main.ts`**: writes the session facts and the status events (spawned, exited, killed by the user, removed, supervisor gone, activity, shown, visited, window focus, input that answers a Needs you) where it already changed the DOM. `Tab.activity` is a field mirrored to the class; `Tab.project` hides the other projects' tab buttons. A project row shows that project's last shown tab (else its first), pausing the tab left, timed as `kaava:project`; a project with no tab is shown empty (the tab left is paused). Closing a project's last tab keeps the project current, empty. Spawns use the current project's folder (`#cwd` is gone). Every fit goes through one `fitTab` (counted); the ResizeObserver fits only when the panes' size really changed.
- **Status model addition:** `spawned` takes `ended: { code }` for a session restored already ended (a reload, a reconnect): Done or Failed by its code, no alert, no toast. Two tests.
- **The + path box** in the sidebar: a folder path and the recent folders; Enter opens it as a project with no session yet ("No session in Gamma yet", with New Claude session / New shell).
- **Tests,** seen failing first: `projects.test.ts` 12 (no module), `shell.test.ts` 11 (the real main.ts in the real `index.html`; at first they failed for the missing Tauri mock, then three for real: the path box's focus, the throttle's timer, a wrong measure count in the test). `main.test.ts`: only the fixture changed (the real `index.html` body, through `?raw`); all 41 assertions pass unchanged. Deviation: its fake WebSocket was **copied** to `testing/fake-socket.ts`, not moved, so `main.test.ts` changes in its fixture only.
- **Mutants killed, 13 of 13:** a case-sensitive project key, `spawn` ignoring the current project, a status publish that fits the shown terminal, the tab filter showing every project's tabs, the chrome rendering into `#panes` (two variants), a project row timed as a tab switch, a project row showing its first tab instead of its last shown, a project row not pausing the tab left, the recent list stored uncapped (it lived at first: a stored-length check was added), same-named projects not told apart, the UNC prefix lost, a restored ended session alerting.
- **Gates:** K7 (bin `look-task5`, `vite build`): JS **543.6 KB** min, **148.5 KB** gzip (baseline 504.8 / 134.5: **+14.0 KB gzip**, budget +30), CSS **26.8 KB** (budget 40; the tokens of Task 1 are most of it). By eye: a CDP screenshot of the off-screen scratch build at 1280x820 with four projects (one Done, one Failed from real shell exits) matches the S01 layout's zones.

---

### Task 6: Sidebar: project rows with their states

**Files:**
- Create: `apps/desktop/src/ui/Sidebar.tsx`, `ProjectRow.tsx`, `StateBadge.tsx` (one component for rows, tabs, panes and cards, DESIGN §8), `Sidebar.test.tsx`
- Modify: `apps/desktop/src/ui/shell.css`

**Built:** "Workspaces" with **+** (Task 5's path box); one 48 px row per project (`size.projRow`, fixed height so a state change never moves the list): folder icon in the state colour, name, solid badge ("Needs you", "Failed") or tinted ("✓ Done"), the counts line, the lit tint (`status.attentionRow`, `errorRow`, `doneRow`) and 3 px edge while unseen; the current project's selected style; the collapsed 56 px variant for Focus, with the glyph on the folder's corner and the words in `title` and the accessible name.

**Motion:** on arrival only, from the model's arrival kind: the Needs-you ring (opacity, 2 × `dur.pulse`), the Done / Failed highlight (opacity, once, `dur.highlight`). Rows are keyed by project, so a re-render never restarts an animation (the element is kept). None under reduced motion (the lint of Task 1 enforces the override).

**Not rendered:** the destinations (Decision 5).

**Steps:**
1. Failing tests (`render()` into jsdom from a store state):
   - every state of DESIGN §7a has its word visible in the expanded row and in the accessible name of the collapsed one; colour is never the only difference (each state's row differs from the others in its text or glyph shape, checked pairwise);
   - clicking a row calls `actions.openProject` and, through the model, clears Done and Failed and unlights Needs-you, while the "Needs you" badge stays;
   - a state change re-renders one row: the other rows' elements are the same objects before and after (`===`);
   - the arrival class is present after the event's publish and gone after the next, on the same element.
2. Implement.
3. Mutants: the word dropped from the collapsed accessible name, unkeyed rows (elements replaced), the arrival class left on, the badge cleared by a visit.

**Verification:** TS; by eye against `docs/design/prototype/screenshots/sidebar-alerts.webp`.

**Commit:** `feat(desktop): project rows show needs you, failed, done, working and idle`.

**As built (Task 6):**
- `ui/StateBadge.tsx`: the one state vocabulary (`Glyph`, `StateBadge`, and the glyph class, kind and word of each state) for rows now and tabs, the pill and the queue next. Glyph shapes: half circle (working), dot in a ring (needs you), diamond (failed), solid dot (done), hollow ring (idle).
- `ui/ProjectRow.tsx`: 48 px whatever the state; folder in the state colour; the badge (solid Needs you or Failed, tinted Done); the counts line with its glyph; `data-lit` (tint and 3 px edge) for unseen Needs you and Failed only (Done has its badge, DESIGN §7a); `pulse` / `flash` (`err` for Failed) from the model's arrival, on that publish only. The accessible name is the model's label ("NeedsProj: 1 needs you, new") in both forms.
- **Collapsed** (Focus, or a window under 960 px, `store.collapsed`; main.ts puts `data-sidebar` on `#app` from it and follows `matchMedia`): the 40 px tile with the glyph on the folder's corner, the words in the tooltip and the accessible name. The + is not shown collapsed (Task 7 moves the path box to the overlay layer, where a collapsed sidebar can open it).
- **Motion:** opacity only, `k-pulse` twice and `k-flash` once, both off under reduced motion (the lint of Task 1 passes).
- **Deviation:** the arrival class goes on the next publish, as the plan's test says. A publish within 1.4 s (another event, at most 4 a second) cuts a running pulse short; the steady state is unchanged.
- **Tests:** `Sidebar.test.tsx`, 7, from a real store and status model; all 7 seen failing against Task 5's sidebar.
- **Mutants killed, 8 of 8:** the word dropped from the collapsed accessible name, unkeyed rows (caught by a row above going), the pulse left on, the highlight left on, the badge cleared by a visit, one glyph for every collapsed row, Done lit like Failed (it lived at first; the lit check per state was added), the badge word dropped.
- **By eye** (`look-task6` bin, off screen, CDP screenshot at 1280x820): Done (tinted green badge, green folder) and Failed (solid red badge, red tint and edge) from real shell exits, as in `sidebar-alerts.webp`. Needs you and Working need signals (Task 13); they are covered by the tests only.

---

### Task 7: Header, status pill, bell, toast and attention queue

**Files:**
- Create: `apps/desktop/src/ui/Header.tsx` (breadcrumb: project ▾ / session; the pill; Customize), `StatusPill.tsx`, `Toast.tsx`, `AttentionQueue.tsx`, `Popover.tsx` (position: fixed, focus management, Esc), and their tests
- Modify: `apps/desktop/src/ui/shell.css`

**Built (DESIGN §7):**
- **Pill:** "3 need you · 1 failed · 2 done · 11 working", non-zero counts in precedence order, across projects; its ring plays twice on a new Needs-you, then stops. Clicking opens the queue.
- **Bell** (top bar): badge counts Needs-you only; opens the queue.
- **Toast:** bottom right, as wide as the rail; `role="status"`; rises once (`dur.base`); one at a time with "+n more"; **View** opens the queue at the item, **Later** keeps it in the queue. Done and Failed fold into the bell after 8 s (one `setTimeout`, armed only while such a toast is up). Needs-you stays.
- **Attention queue:** 420 px dialog; tabs Needs you · Finished · Working; groups Needs you (newest first), Failed, Finished while you were away; each item: project · session, one line (the session's title from signals, or its exit), the time as a clock time (no ticking "2 min ago", so nothing re-renders while it is open), **Open session**, **Later**; footer **Mark all seen**. Opening it moves focus into it; Esc or closing returns focus to the input owner (`actions.focusTerminal()`).

**Steps:**
1. Failing tests:
   - **the focus contract:** with the shown terminal's textarea focused, a toast arriving leaves `document.activeElement` unchanged; opening the queue moves focus into it; Esc returns it to the same textarea;
   - Done toast: present, then gone after 8 s of fake time, and **no timer pending afterwards**; Needs-you toast still present after 60 s;
   - Mark all seen empties Finished and keeps the Needs-you group;
   - Open session calls `actions.activate` for that session (and switches project), and the socket gets the `resume`;
   - the pill's text for each combination of counts, and its absence at all-zero.
2. Implement.
3. Mutants: a toast that calls `focus()`, a fold timer that is never cleared, Esc not restoring focus, Mark all seen clearing Needs-you, the bell counting Done.

**Verification:** TS; by eye against `attention-queue.webp`.

**Commit:** `feat(desktop): alerts: the status pill, bell, toast and attention queue`.

**As built (Task 7):**
- **Files** (grouped, not one per component): `ui/Alerts.tsx` (`StatusPill`, `Bell`, `Toast`, `AttentionQueue`), `ui/Header.tsx` (`TopBar`, `Header`, `ProjectMenu`), `ui/Popover.tsx`, `ui/names.ts` (how an alert is put in words: "Tessera · S05 · Shell failed", "Exited with code 3", clock times), `testing/status-world.ts` (a real store and model for component tests).
- **The overlay layer.** `store.overlay` holds the one open popover (`queue`, `projects`, `pathbox`); `#overlays` renders it with the toast. Popovers are `position: fixed` there, so no contained chrome region clips them. Opening moves focus in (`data-autofocus`, else the first control); Esc, or a close button, closes and calls `actions.focusTerminal()`; a click outside closes and leaves focus where the click put it; a click on a trigger (`data-opens`) toggles. Menus move with the arrow keys, Home and End.
- **Pill:** each count with its glyph, non-zero only, in precedence order, across projects; absent at all zero; the Needs you glyph is a new element on each new Needs you, so its ring (twice, 700 ms, off under reduced motion) plays once per arrival. **Bell** (top bar): its badge counts Needs you only. **Breadcrumb:** "project ▾ / session"; ▾ opens a menu of the shown projects with their states.
- **Toast:** in a `role="status"` region that is always there; one at a time with "+n more" (Needs you first, as the model sorts); rises once (`k-rise`, off under reduced motion); View opens the queue at its item (focus on its Open session), Later keeps it in the queue. Its one timer (`useLayoutEffect`, cleared on change) folds Done and Failed at the model's `until`; none for Needs you. In Focus it moves bottom right over the stage.
- **Queue:** 420 px dialog "Attention", tabs Needs you (all three groups, as the prototype) · Finished (Failed and Finished) · Working; Open session (closes it and shows the session in its project), Later, Mark all seen.
- **The sidebar's path box** moved into the overlay layer, so the collapsed sidebar's + opens it too.
- **Deviations:** no Customize button yet (Task 10 builds its menu; a button that opens nothing would be a pixel that does nothing), and no "Ctrl+Shift+J jump to next" hint in the queue's footer until Task 12 takes the key. Queue items have no "Review PR" (no data source).
- **Tests,** all 15 seen failing with the surfaces stubbed out: `Alerts.test.tsx` 13 (pill text for each combination and absent at zero; the ring a new element per arrival; the bell; Done folds at 8 s with no timer left; Needs you still there at 60 s with no timer; Later clears the timer; one toast with "+2 more"; View focuses the item; open, Esc, toggle; groups and clock times; Mark all seen; Open session; the Working tab) and 2 in `shell.test.ts` with the real main.ts (the focus contract: a toast leaves the focused textarea focused, the queue takes focus, Esc gives it back to the same textarea; Open session sends `pause 1`, `resume 4`, `focus 4`).
- **Mutants killed, 10 of 10:** a toast that calls `focus()`, a fold timer never cleared, Esc not giving focus back, Mark all seen clearing Needs you, the bell counting Done, the pill out of precedence order, the queue opening without focus, View not opening at its item, the Needs you toast folding, Open session leaving the queue open.
- **Gates:** K7 (`look-task7`): JS 554.0 KB min, **151.5 KB gzip** (+17.0 over the baseline, budget +30); CSS **36.8 KB** (budget 40). By eye (CDP, off screen, 1280x820): the toast for a real failed shell over the rail with "+1 more", and the queue with its Failed and Finished groups, as `attention-queue.webp`.

---

### Task 8: The terminal panel, the tab row and the status bar

**Files:**
- Create: `apps/desktop/src/ui/TerminalStrip.tsx`, `StatusBar.tsx`, `LayoutSwitcher.tsx`, tests
- Modify: `apps/desktop/src/main.ts` (tab buttons get the state glyph and word through a signals `effect()` per tab; the **+** menu: New Claude session, New shell, in the current project), `apps/desktop/src/ui/shell.css`

**Built:**
- **Terminal panel:** a 46 px title strip, `k-dark`: gold title "*Project* — *session title*" (the OSC title from signals, else the supervisor's "S01 · Claude"), the program's role, a ⋯ menu (Kill session, Close tab). The static gold frame (`shadow.activePanel`) while the terminal holds focus (`:focus-within`): a repaint on focus change, nothing at idle. The PTY area keeps today's padding rules (`content-box`, which the FitAddon needs).
- **Tabs:** the state glyph (half circle, ring-dot, diamond, ✓, hollow ring) and, for Needs you and Failed, the word; the arrival pulse for an event in the current project (§7a rule 3); close as today. Classes `tab`, `active`, `activity`, `exited` kept, so `main.test.ts` keeps working.
- **Status bar:** the connection status (today's `#status`), "n sessions · m working", and at the right the layout switcher **Focus · Agents** (24 px buttons, pressed = gold text and outline). Switching is instant, with no transition (DESIGN §4), and refits once.
- **Focus preset:** sidebar collapsed (Task 6's variant), rail hidden; the pill and toast still report.

**Steps:**
1. Failing tests:
   - a tab's glyph and word follow its session's state, and its button element is the same object across state changes;
   - Kill in the ⋯ menu sends `kill` and the model then raises **no** alert for it (`killedByUser`);
   - the switcher: Focus hides the rail and collapses the sidebar, the shown terminal is fitted exactly once, and the preset survives a reload through `localStorage['kaava.layout']`;
   - the strip's title follows a signals title change.
2. Implement.
3. Mutants: the glyph written into a new button each update, a kill that raises Failed, two fits per switch, the preset not persisted.

**Verification:** TS; K3 in both presets with the harness; by eye against `s01-agents.webp` and `s01-focus.webp`.

**Commit:** `feat(desktop): the terminal panel strip, tab states and the Focus / Agents switcher`.

**As built (Task 8):**
- **Agent-agnostic words.** `AgentAdapter` gained optional `label` ("Claude Code") and `launch` (`{ program: 'claude', label: 'New Claude session' }`); `programLabel` and `launchers` in `agents.ts` give the strip's program name and the + menu's rows. No surface names Claude; a program no adapter knows is "Shell" (or its own name).
- **`ui/TerminalStrip.tsx`**: the 46 px strip (gold "Project — title", the title the program set, else the supervisor's; the program's name; ⋯ with Kill session for a live session and Close tab), and the tab row's + (`#new-session`) with its menu (each launcher, "in *Project*"). The panel's gold frame is `.term:focus-within`. The empty state's buttons come from the same launchers.
- **Tab states** (`ui/tabState.ts`): main.ts adds a glyph span and a word span to each of its buttons, and one signals `effect()` per tab writes the glyph class, the word (Needs you, Failed), `data-state`, the accessible name ("S01 · Shell: Idle") and the one-time `pulse`, each only when it changed. The effect is disposed when the tab goes. `tab`, `active`, `activity`, `exited` are unchanged.
- **`ui/StatusBar.tsx`**: "n sessions · m working", and the switcher Focus · Agents (`data-layout-option`, `aria-pressed`). `actions.setLayout` stores `kaava.layout`, sets `#app[data-layout]` and `data-sidebar`, and fits the shown terminal once; the same preset again does nothing. The ResizeObserver then sees the size it was fitted at and does not fit again.
- **The harness** (`ui-perf.ps1` / `ui-perf.mjs`): `-Layout focus|agents` clicks the switcher before measuring (labels `<bin>@<layout>`); `-LayoutAtStart` reloads the page in that preset first; `kaava:fit` and `kaava:render` are read from `window.kaavaCounters`.
- **Tests,** all 13 new ones seen failing with the strip, the status bar and the tab binding stubbed out: `TerminalStrip.test.tsx` 7 (the strip's title follows the program's title; ⋯ for live and ended sessions; "Shell" for a shell; the tab's glyph, word, `data-state` and name through working, needs you, done, failed on the same elements; the pulse once; unbound stops; the status bar's counts and switcher) and 4 in `shell.test.ts` with the real main.ts (a tab's word on the same button, and a closed tab no longer following; Kill sends `kill 1` and its exit raises nothing even off screen; Focus collapses the sidebar, fits once, not again for the same preset, survives a reload; the + menu). Two Task 5 tests now start sessions through the + menu.
- **Mutants killed, 11 of 11:** the glyph written into a new element each update, a kill that raises Failed (it lived at first: the killed session was on screen, where nothing alerts anyway; the test now moves to another tab before the exit arrives), two fits per switch, the preset not persisted, the same preset refitting, the strip ignoring the program's title, the tab pulse never cleared, the Failed word missing on the tab, Focus not collapsing the sidebar, a removed tab still following (it lived at first; the closed-tab check was added), the + menu's Claude row named outside the adapter.
- **Gates** (bins `baseline-12cd364` and `look-task8`, alternated round by round, 4 rounds, 0 failed runs; the user's own Kaava running, and the user working on this PC):
  - **K3, Agents** (the pane is narrower than the baseline's full width): history first **17.6 ms** (baseline 13.9), quiet 4 MiB first **19.8** (22.1), flood first **39.5** (43.1), flood later **35.9** (38.6; max 43.4), catch-up **15.4** (17.1). Every show within 50 ms.
  - **K3, Focus, switched just before measuring:** history first **35.6** (baseline 14.2), quiet 4 MiB first **41.9** (26.2), flood first 41.4 (42.9), flood later 37.4 (37.2), catch-up 18.1 (16.7). Every show within 50 ms (max 45.1). The first two are slower because the hidden tabs had been drawn in the background at the Agents width and reflow when first shown.
  - **K3, Focus from the start** (`-LayoutAtStart`, like for like): history first **17.2** (baseline 21.1), quiet 4 MiB first **20.5** (20.9), flood first 41.0 (40.0), flood later 35.9 (37.4; **one show of 12 at 51.4 ms**, over budget; the baseline went over too in the first series, 53.1 and 54.9), catch-up 17.7 (14.4).
  - **K1** (Agents): overhead **7.75** (baseline 8.17) = UI **4.56** (4.67) + supervisor 3.11 (3.33).
  - **K2** (Agents): UI focused **1.06** (0.91, +0.15, budget +0.2), unfocused **0.13** (0.13). Over 10 s unfocused: **0 animation frames, 0 style recalcs, 0 layouts, 0 fits, 0 chrome publishes**; focused: 34 frames (the caret), 0 recalcs, as the baseline.
  - **K6:** **190** nodes outside `#panes` with 11 tabs in Focus, 197 in Agents, 179 with 9 (baseline 90 / 76); budget 1 500.
  - **K7:** JS 557.8 KB min, **152.4 KB gzip** (+17.9, budget +30); CSS **39.0 KB** (budget 40: little room is left for Tasks 9 and 10).
- **By eye** (CDP, off screen): Agents at 1280x820 and 1920x1080, Focus at 1280x820: the strip, a Failed tab with its word, Done and Failed rows, the toast over the rail (bottom right over the stage in Focus), the switcher.
- **Not built here:** the strip's "Message team" (no team routing yet) and the worktree chip (§7c).

**As built (follow-ups to Task 8, decided under the user's delegation):**
- **Hidden tabs are refitted in idle time after a Focus / Agents switch.** The shown terminal is fitted at once, as before. Each hidden tab is then resized to the shown one's size in idle time, one tab per idle callback, as the prefetch draws snapshots after a reconnect. A show after that reflows nothing. An attached hidden tab hears of it as any resize (its PTY follows, debounced); a paused one is told when shown. Each refit counts in `kaava:fit`.
  - Test (`shell.test.ts`, seen failing first): after a switch, exactly one resize at once (the shown tab), then one per idle callback for the 3 hidden tabs (one in the same project, two in the other), then none; showing a hidden tab, or another project's row, resizes nothing; the same back to Agents.
  - Mutants killed, 4 of 4 real ones: no refit; every hidden tab in one idle callback; the refit done at once instead of in idle time; only the first hidden tab refitted. One more was equivalent: the shown tab included (it always has the size it is compared with).
- **The dark tokens are emitted once.** `build_tokens.py` wrote the dark theme three times: `:root`, the light island and the auto island under a media query. It is now one block for `:root, :root[data-theme="light"] .k-dark, :root[data-theme="auto"] .k-dark`. An island in auto is dark whichever theme the OS picks, so it needs no media query. `tokens.css` went from 16.8 KB to 11.2 KB; the prototype's inlined copy follows. **Deviation:** the light block itself stays twice (forced light, and auto in a light OS). A media query cannot be one item of a selector list, so emitting it once would need JavaScript to resolve auto.
  - `tokens.test.ts`'s block reader now takes selector lists, and its existing assertions pass on both the old and the new file. A new test checks the auto island, and the count of every `name: value` pair: the dark ones once, the light ones twice, and the terminal palette, which is the same in both themes, three times. It was seen failing on the old file.
  - Mutants killed, 7 of 7: either island left out of the list; the islands emitted again in a block of their own; the auto light block dropped; the dark values left out of the list block; and `--check` and the test both catch a stale copy.
- **An exited tab is no longer struck through or dimmed.** DESIGN §8 lists no such state for a session tab; its glyph and word say Done or Failed. `styles.lint.test.ts` checks that no rule for `.exited` sets text decoration, opacity or a filter (seen failing on the old rule).

---

### Task 9: The agent rail (sessions of this project)

**Files:**
- Create: `apps/desktop/src/ui/Rail.tsx`, `SessionCard.tsx`, `RecentActivity.tsx`, tests

**Built with today's data:** one card per session of the current project: identity glyph (colour by session, `identity.*` tokens), title, program, the state badge, **Open** (shows it) and ⋯ (Kill). Under them, **Recent Activity**: the last 8 state changes of this project's sessions, from the status model, with clock times. The rail scrolls on its own.

**Not built, and said once in the rail in muted text:** "Subagents and teammates appear here once Kaava can read Claude's session transcripts." Lead / subagent / teammate roles, progress "2/5" and Team Controls need the transcript reader (Phase 1, "R: Claude Code sessions"); a session's progress is never guessed (principle 9).

**Steps:**
1. Failing tests: cards keyed by session (same element after a state change); Open activates that session; the activity list caps at 8, newest first; a project with no sessions shows the empty line, not a blank rail.
2. Implement.
3. Mutants: unkeyed cards, the cap off by one, Open activating the wrong session.

**Verification:** TS; K6 with 20 sessions.

**Commit:** `feat(desktop): the agent rail lists the project's sessions and their recent activity`.

**As built (Task 9):**
- **Files** (grouped, as in Task 7): `ui/Rail.tsx` holds `Rail` and `SessionCard`, with Recent Activity inline; `ui/Rail.test.tsx`. The rail's old placeholder in `mount.tsx` is gone.
- **Cards:** one per session of the current project (orphans left out), keyed by session.
  - Each has: the identity glyph, from the eight `identity.*` tokens in turn by session id (`.ident-1` to `-8`); the supervisor's title; the program's name from its agent adapter; the state badge (Task 6's `StateBadge`); **Open** (`actions.activate`); and **⋯**, which opens the strip's session menu (Kill session, Close tab).
  - The shown session's card has `aria-current` and the accent border. The accessible name is "S02 · Claude: Needs you".
- **Recent Activity** comes from the status model: `StatusModel.apply` notes every session state an event changed, per project, newest first, at most `RECENT_MAX` = 8, with the name the session had then. `StatusView.recent` carries it. Each line is a clock time, the name and the word.
- **The rail scrolls on its own** (`.rail-body`, inside the contained rail), and the muted line about subagents and teammates stays. A project with no session says "No session in *Project* yet."
- **Tests,** seen failing first:
  - `status.test.ts` 4 (the cap and order, changes only, a closed session and a supervisor gone, an empty project), failing on the model without a log;
  - `Rail.test.tsx` 6 (cards of the current project only, with title, program, word and name; the same elements across changes, and the shown one marked; identity by session; Open and ⋯; activity capped at 8, newest first, with a clock time, no other project; the empty project);
  - `shell.test.ts` 1, K6 with the real `main.ts`: 20 Claude sessions in 10 projects, nodes outside `#panes` (see the gates).
- **Found by the screenshots, fixed:** a shown shell stayed **Starting** for ever in the model, and the rail's card said so while its tab and row said Idle. A shown tab gets no `activity` (only hidden tabs do), and a plain shell sends no signals. Two fixes, each with a test seen failing first:
  - a session no adapter knows leaves Starting at its first signals;
  - `main.ts` tells the model a tab's first output frame while shown, with a new `output` event, once per tab (frames otherwise never touch the store). It makes a Starting session Idle, with no activity dot.
- **Mutants killed, 10 of 10:** the plan's three (unkeyed cards, the cap off by one, Open activating the wrong session), plus the rail as before this task, cards from every project, activity oldest first, an unchanged state noted, the shown card not marked, the identity shifted by one, and the identity not wrapping at 8. A first identity mutant changed nothing (malformed), and was replaced by the last two.
- **Gates:**
  - **K6:** **424** nodes outside `#panes` (budget 1 500). That is jsdom's count with the real `main.ts` and `index.html`: 20 Claude sessions in 10 projects, two cards and their activity in the rail, the queue closed. CDP's count of the live app (Task 8: 190 with 11 tabs) also counts xterm.js's helpers outside the panes; Task 17 measures it again with the harness.
  - **K7** (`vite build` with Tasks 9 and 12): JS 562.5 KB min, **155.5 KB gzip** (+21.0 over the baseline, budget +30); CSS **36.3 KB** (budget 40; it was 39.0 before the tokens were deduplicated).

---

### Task 10: Top bar, theme and Customize (under the native title bar)

**Files:**
- Create: `apps/desktop/src/ui/TopBar.tsx`, `CustomizeMenu.tsx`, tests

**Built:** brand; the **Terminal** view as the only session view (the others are not shown: Decision 5); theme button (dark ↔ light; Auto in Customize); bell (Task 7). **Customize** has only rows that work: **Appearance** (Theme: Dark · Light · Auto; Ambient light on / off) and **Layout & panels** (Focus · Agents). Ambient light is a static radial gradient on a non-scrolling pseudo-element of the sidebar, painted once (`contain: paint`), off with `data-ambient="off"`.

**Steps:**
1. Failing tests: the theme button flips `data-theme` and persists it; Auto follows `prefers-color-scheme` (matchMedia stub) and the terminal stays dark in light (`k-dark` on the panel); Customize is a `menu` with `menuitemradio`s, arrow keys move, Esc closes and returns focus to the terminal.
2. Implement.
3. Mutants: the theme not persisted, `k-dark` missing in light, Esc leaving focus in the menu.

**Verification:** TS; by eye against `s01-light-agents.webp`.

**Commit:** `feat(desktop): top bar, theme (dark, light, auto) and a Customize menu of what works`.

**As built (Task 10, `c0d9c23`):**
- **Files** (grouped, as in Tasks 7 and 9): `ui/Customize.tsx` holds `ThemeButton`, `CustomizeButton` and `CustomizeMenu`; `TopBar` stays in `ui/Header.tsx`; `design/theme.ts` gained `shownTheme`, `flippedTheme` and `storedAmbient`.
- **The top bar:** the brand, the **Terminal** view (the only session view built; a static label with the active view's gold outline, not a link that does nothing), the theme button and the bell.
  - **The theme button** switches to the other of the theme *on screen*. Under Auto, that is the theme Windows asks for (`prefers-color-scheme`, followed live through `matchMedia`). Its icon and accessible name ("Switch to light theme") follow the same rule. A click is an explicit choice: Auto is chosen in Customize.
- **Customize**, beside the status pill, is a `menu` with only rows that work:
  - **Theme** (Dark · Light · Auto, `menuitemradio`);
  - **Ambient light** (`menuitemcheckbox`);
  - Task 14's terminal font line, said and not chosen;
  - **Layout & panels** (Focus · Agents, `menuitemradio`).

  Opening it focuses the theme in use. The arrows, Home and End move. A choice applies at once and the menu stays open. Esc closes it and gives the keyboard back to the terminal (Task 7's popover).
- **Stored:** `kaava.theme` and `kaava.ambient` in `localStorage` (Decision 7), applied before the first paint as `<html data-theme>` and `<html data-ambient>`. The theme and ambient light are CSS only: nothing is refitted. The terminal panel and the panes keep `k-dark` in every theme.
- **Deviation:** ambient light stays the sidebar's existing background layer (Task 5), switched off by `:root[data-ambient="off"]`, not a new pseudo-element: it is static and the sidebar is `contain: strict` already.
- **Tests,** all 4 new `shell.test.ts` ones seen failing on the app before this task (the real `main.ts`):
  - the button flips dark and light, stores the theme, and a reload starts in it, with the terminal a dark island;
  - Auto follows Windows, and a change of Windows' theme;
  - Customize's roles, names and checked states, focus on the theme in use, the arrows around, and Esc back to the same textarea;
  - choices apply at once with the menu open, ambient off is stored and survives a reload, Focus is applied, and reopening focuses the theme chosen.

  `theme.test.ts` gained 3 (failing at first: no functions).
- **Existing tests changed** (construction only, as in Task 2): the `Actions` literals of `testing/status-world.ts` and `Sidebar.test.tsx` gained the new actions. No assertion changed.
- **Mutants killed, 12 of 12:**
  - the plan's three: the theme not stored, `k-dark` missing on the terminal panel, Esc from Customize leaving the keyboard in the page;
  - Auto not following a change, and the button flipping the stored theme instead of the one on screen;
  - the button's words from the stored theme;
  - the theme not applied to the page;
  - ambient not stored, and ambient on at every start;
  - focus not on the theme in use;
  - a choice closing the menu;
  - the ambient row as a radio.
- **By eye** (CDP, off screen, the final build): `scratchpad\look-shots\look-light.png` and `look-light-customize.png`, the light theme with the terminal a dark island, as `s01-light-agents.webp`; `look-customize.png` in dark.

### Task 11: Frameless window with Windows caption buttons (if Q1 is yes)

**Files:**
- Modify: `apps/desktop/src-tauri/tauri.conf.json` (`"decorations": false` on `main`), `capabilities/default.json` (window minimize, toggle maximize, close, start dragging), `src-tauri/src/lib.rs` tests
- Create: `apps/desktop/src/ui/CaptionButtons.tsx`, test

**Built:** the top bar is the drag region (`data-tauri-drag-region`, double-click maximizes); minimise, maximise/restore and close at the right, 46 x 48 px each, Windows' own glyphs (Segoe Fluent Icons, which Windows 11 ships), close turning red on hover as Windows does.

**Steps:**
1. Failing tests: Rust: the main window config is undecorated and the capability lists exactly the four window permissions; TS: each button calls its window API (the Tauri window module mocked), the maximise glyph follows the window's maximized state.
2. Implement.
3. **Hands-on with the user:** Win+Z snap layouts, drag to an edge, double-click the bar, resize from every edge and corner, Alt+Space menu, the window at 125 % and 150 % scale, minimize and restore (the WebView2 minimize work of the platform optimization must still apply).

**Verification:** Rust (`cargo test -p kaava-desktop`); TS; the hands-on list.

**Commit:** `feat(desktop): Kaava draws its own title bar, with Windows caption buttons`.

**As built (Task 11, `574db65`; Q1 answered yes):**
- **The window:** `"decorations": false` on `main`; resizable, maximizable and minimizable as before.
  - tao keeps `WS_CAPTION`, `WS_SYSMENU`, `WS_SIZEBOX` and `WS_MAXIMIZEBOX` on an undecorated window and removes only the frame (`WM_NCCALCSIZE`). Windows therefore still offers Aero Snap, Win+Z, the system menu and the maximized state.
  - tao answers `WM_NCHITTEST` for the borders, and Tauri's undecorated-resizing handler covers the edges the webview would hide, so the resize borders stay too.
- **The top bar is the drag region:** `data-tauri-drag-region="deep"` on `#topbar`. Every part of it that is not a control drags the window (`start_dragging`, which is Windows' own caption drag, so it snaps). A double-click there maximizes and restores (`internal_toggle_maximize`). Tauri's drag script leaves buttons alone.
- **`ui/Caption.tsx`:** minimize, maximize or restore, and close at the far right, 46 px by the bar's full 48 px.
  - Glyphs: Segoe Fluent Icons' ChromeMinimize, ChromeMaximize, ChromeRestore and ChromeClose (Segoe MDL2 Assets on Windows 10).
  - Close turns red on hover: two new tokens, `color.caption.closeHover` (Windows' `#c42b1c`) and `color.caption.onClose`. `build_tokens.py --check` checks the pair, at 5.66:1.
  - Not in the tab order, as in Windows Terminal.
  - The middle button follows the window: `isMaximized()` at start and after each resize. A maximize and a restore are both resizes.
  - `main.ts` holds the window (`getCurrentWindow()`, null in jsdom) and carries out `actions.minimize`, `toggleMaximize` and `closeWindow`.
- **Permissions** (`capabilities/default.json`), exactly these, and checked by a test:
  - `core:window:allow-start-dragging` and `allow-internal-toggle-maximize` (the drag region);
  - `allow-minimize`, `allow-toggle-maximize` and `allow-close` (the buttons);
  - `allow-is-maximized`, and `core:event:allow-listen` / `allow-unlisten` (the resize the glyph follows).
  - **Deviation:** the plan said "exactly the four window permissions". The drag region's double-click and the maximized glyph need these four more.
- **Alt+Space opens the system menu** (an addition).
  - WebView2 reports Alt+Space as a system key-down (`AcceleratorKeyPressed`). `lib.rs` marks it handled and sends the window `WM_SYSCOMMAND SC_KEYMENU` with a space, which is what Windows itself sends for Alt+Space. The menu shows at the window's corner.
  - This matches Windows Terminal's default `openSystemMenu` binding, so the PTY never sees Alt+Space, as in WT.
  - Ctrl+Alt+Space and every AltGr chord still reach the PTY, as does Alt with any other key.
  - It is done in the host, not in `appkeys.ts`, so the exhaustive key table of Task 12 and its assertions are unchanged.
- **Tests,** each seen failing first:
  - Rust 2, failing on a stub: the window undecorated (resizable, maximizable, minimizable) with exactly the permissions above, and `opens_system_menu`, which takes only a system key-down of Space without Ctrl;
  - `caption.test.ts` 3, with the real `main.ts` and Tauri's window module mocked, seen failing on the app without the buttons:
    - each button calls its API once and is out of the tab order;
    - the glyph and name follow the window through resizes;
    - the bar is the deep drag region and no control in it is marked as one.
- **Mutants killed, 11 of 11:**
  - TS: minimize maximizing, the glyph not following a resize, the label always Maximize, the drag region only the bar itself, a caption button in the tab order, close not wired;
  - Rust: the window decorated, an extra window permission, Ctrl ignored, any key kind, any key.
- **The foreground guard holds for the frameless window.** The final build's `shots` run had one incident, the launch, 45.5 ms, taken back by the first step (`SetForegroundWindow`). The window was moved off screen as before; nothing differs for an undecorated window there (same `SetWindowPos`, never activated).
- **By eye:** `scratchpad\look-shots\look-titlebar.png` (the bar cropped: brand, Terminal, theme, bell, the three caption buttons). The harness's `shots` case now takes it, and Customize and the light theme, after its other shots (`--shots-look`).
- **By hand, for the user's hands-on round** (none can be driven here without the window taking the foreground):
  1. Win+Z on the focused window shows the snap layouts. Hovering the maximize button shows **no** flyout: Q1's known loss.
  2. Drag the bar to the left, right and top edges and to a corner: it snaps. Drag it off a maximized state: it restores under the cursor.
  3. Double-click the bar (the brand, the empty middle): maximize, then restore. Double-click a button does nothing else.
  4. Resize from every edge and corner, the top edge included, at 100 %, 125 % and 150 % scale.
  5. Alt+Space, with the keyboard in a terminal: the system menu opens at the window's corner (Restore, Move, Size, Minimize, Maximize, Close). Its Move and Size work with the arrows. Ctrl+Alt+Space still reaches the shell.
  6. Minimize and restore with the button and from the taskbar. The shown tab resumes (the WebView2 minimize work). The middle glyph is Restore while maximized, Maximize otherwise.
  7. Close with the button: Kaava closes as with the native button, and `desktop.log` records a close request.
  8. The window keeps a 1 px border and a shadow, with rounded corners on Windows 11, in both themes.
  9. **Not built: right-click on the bar opening the system menu at the cursor**, which Windows Terminal does. It is a question for the user.

---

### Task 12: The keys of DESIGN §9 that this step needs

**Files:**
- Modify: `apps/desktop/src/keyhandler.ts` (a new decision `{ do: 'app'; action }`, checked after the OS keys and the clipboard, before kitty and win32), `keyhandler.test.ts`
- Create: `apps/desktop/src/appkeys.ts` (the table), `appkeys.test.ts`
- Modify: `apps/desktop/src/main.ts` (carries out `app` decisions: preventDefault, stopPropagation, nothing to the PTY)

**Taken by Kaava (Windows Terminal takes the same ones, so the shell never saw them there either):**
- **Ctrl+Tab / Ctrl+Shift+Tab:** next / previous tab of the current project (WT's `nextTab` / `prevTab`);
- **Ctrl+Shift+J:** open the attention queue, or jump to the next Needs-you item;
- with Task 15: **Alt+Shift+Plus / Alt+Shift+Minus** (split side by side / stacked; WT's `splitPane`), and **Alt+Arrow only while split** (WT's `moveFocus`);
- **Esc** only when a Kaava layer is open, which then has focus, so the terminal's handler never sees it.

Nothing else changes: **Ctrl+K, Ctrl+Alt+anything, plain Ctrl+letter, Alt+Arrow when not split** still reach the PTY.

**Steps:**
1. Failing tests:
   - `appkeys.test.ts` **exhaustive table:** every key the existing `keys.test.ts` / `kitty.test.ts` cases use, crossed with every modifier combination, with kitty flags 0 and 31 and win32 on and off: `decideKey` gives exactly today's decision for every case except the listed keys, which give `app`. Fails if a listed key leaks to the PTY or if anything else is taken;
   - Alt+Left gives `app` only when the split flag is set, and today's `send` otherwise;
   - in the real `main.ts`: Ctrl+Tab switches to the next tab of the project (the socket sees `pause` / `resume`) and sends no `input`.
2. Implement.
3. Mutants: Ctrl+Tab still sent to the PTY as well, Alt+Arrow taken when not split, Ctrl+Shift+J checked after the kitty branch (taken by the encoder with flags on).

**Verification:** TS.

**Commit:** `feat(desktop): app keys (Ctrl+Tab, Ctrl+Shift+J), the rest unchanged and checked exhaustively`.

**As built (Task 12):**
- **`appkeys.ts`** holds the table. Keys are matched by Windows virtual-key code (as WT binds them) and by exact modifiers:
  - Ctrl+Tab and Ctrl+Shift+Tab step through the current project's tabs (`stepTab`, wrapping);
  - Ctrl+Shift+J opens the attention queue;
  - Alt+←↑→↓ are taken only while split (`split` is always false until Task 15).

  A taken key's key-up is taken too (nothing done), so the PTY never sees half a key. Alt+Shift+Plus / Minus wait for Task 15.
- **`decideKey`** gained an optional last argument, the app-key context, and a decision `{ do: 'app', action }`. It is checked after the OS keys and the clipboard, and before kitty and win32. Called without it, the decision is exactly as before, so the existing tests run unchanged. The terminal's key handler in `main.ts` passes `{ split: false }`, and on `app` calls preventDefault and stopPropagation, acts on the key-down, and sends nothing.
- **Ctrl+Shift+J:**
  - From the terminal, it opens the queue at Needs you, anchored at the bell, with focus on the newest Needs you's Open session.
  - In the queue (which has focus, so the terminal's handler never sees the key), it moves the keyboard to the next item's Open session, wrapping.
  - The queue's footer now shows the hint that Task 7 left out until this key was taken.
- **Tests,** seen failing first:
  - `appkeys.test.ts`, **the exhaustive table:** 98 keys of a US keyboard (letters, digits, F-keys, arrows, editing keys, punctuation, the numpad, the modifiers alone, Pause, Caps Lock and Cancel). Each is crossed with all 16 combinations of Ctrl, Shift, Alt and Win, pressed and released, split or not, win32 on and off, kitty off, 0 or 31, and a selection or not: 75 264 cases. Every one gives exactly today's decision (the same call without the context), except the 10 listed (key, modifiers) pairs, which give `app`. Then Alt+Left only while split, Ctrl+Shift+J before the kitty encoder at flags 31, no keypress taken, and `stepTab`.
  - `shell.test.ts` 3, with the real `main.ts`:
    - Ctrl+Tab sends `pause 1`, `resize 2`, `resume 2`, `focus 2` and no `input`, wraps within the project, and Ctrl+Shift+Tab goes back;
    - Ctrl+Shift+J opens the queue on the newest Needs you, and in the queue moves to the next and around;
    - Ctrl+K, Ctrl+R and Alt+Left still send input.
  - The queue's listener is registered with the render (`useLayoutEffect`). The test caught that a `useEffect`, which runs after the next frame, missed a key pressed right after opening.
- **Mutants killed, 11 of 11:**
  - the plan's three: Ctrl+Tab sent to the PTY as well, Alt+Arrow taken when not split, the app keys checked after the kitty branch;
  - loose modifiers (Ctrl+Shift+Alt+Tab taken), the key-up left to the PTY, Ctrl+J taken without Shift;
  - Ctrl+Shift+Tab stepping forward (it lived at first: with two tabs, forward and back are the same; a third tab was added to the test), Ctrl+Tab stepping across projects, `stepTab` not wrapping;
  - the queue's next not wrapping, and Ctrl+Shift+J opening the queue at no item.
- **Parity after Tasks 9, 12 and 13** (bins `baseline-12cd364` and `look-0c49fd1`, alternated round by round, 4 rounds, `-Layout agents`, the standard loads; 24 runs, none failed, retried or skipped; the user's own Kaava was running):
  - **K3 (Agents):** history first **18.2 ms** (baseline 22.1), quiet 4 MiB first **24.7** (24.0), flood first **42.3** (48.3), flood later **36.7** (39.1), catch-up **18.8** (18.1). The slowest single show was 45.8 ms, where the baseline's was 61.7. Every show within 50 ms: **PASS**.
  - **K2:** UI focused **0.65 %** (1.51), unfocused **0.10** (0.05, +0.05, budget +0.2). Over 10 s unfocused: **0 animation frames, 0 style recalcs, 0 layouts, 0 fits, 0 chrome renders**; focused, 34 frames (the caret), as the baseline: **PASS**.
  - **K1:** overhead **7.72** (7.37, **+0.35**, budget +0.5) = UI **4.82** (4.72, +0.10) + supervisor **2.94** (2.67): **PASS**. The supervisor's +0.27 under the standard load is within K8's +0.3, but close. Under the signals load the difference was +0.05 (Task 13), so this is likely noise; Task 17 measures it again.
  - **K6** (CDP, the live app, 9-11 tabs): **388** nodes outside `#panes` (331-434; baseline 80): **PASS** (1 500).
  - **The foreground guard:** 24 runs, 1 incident each (the launch), 39-94 ms, **1.81 s in all**. None was over 200 ms, and the user gave no input while any run measured.
- **Not taken here:** the keys while focus is outside a terminal (in the sidebar, say: DESIGN's "always"), F6, Ctrl+1…9, the palette keys (no palette yet), and the split keys (Task 15).

---

### Task 13: Supervisor: the `signals` stream (`FEATURE_SIGNALS`)

Built after Task 3, to its decision rule. The shape below assumes standard sequences carry most of it; Task 3 may drop a field or add the screen marker.

**Files:**
- Modify: `crates/kaava-supervisor/src/vt.rs` (the scanner already walks OSC/DCS/SOS/PM/APC strings to skip them: it now also yields `Title`, `Progress(state, value)`, `Notify` and `Bell` events; a BEL that ends an OSC is not a bell)
- Modify: `crates/kaava-supervisor/src/session.rs` (per-session `Signals` state, updated in `Session::send` beside the kitty scanner; changes coalesced to at most 4 a second per session; a screen marker, if Task 3 needs one, evaluated on the engine's bottom rows only after new output, at most every 250 ms, never on a timer when quiet)
- Modify: `crates/kaava-ipc/src/messages.rs` (`ClientMsg::WatchSignals`, `ServerMsg::Signals { session_id, title?, progress?, bell, marker? }`, `SessionInfo.signals?`, `FEATURE_SIGNALS = "signals"`), fixtures, contract tests
- Modify: `crates/kaava-supervisor/src/server.rs` (send `signals` only to connections that sent `watch_signals`)
- Modify: `apps/desktop/src/protocol.ts`, `protocol.test.ts`, `main.ts` (sends `watch_signals` after `welcome` when listed, as `focus`), `state/store.ts` (feeds the status model)

**Steps:**
1. Failing tests:
   - `vt.rs`: each Task 3 recording yields the events the research doc lists, at the same offsets; an OSC split across two chunks (at every byte boundary) yields the same events; BEL inside or ending an OSC is not a bell; C1 `\x9d` OSC is handled as the scanner handles it today;
   - `session.rs`: 100 title changes in 100 ms make at most one `signals` per 250 ms, and the last one carries the final title; a quiet session sends nothing more;
   - `server_e2e.rs`: a helper that prints `ESC]0;t\x07` and a bell: a watching client gets `signals`, a client that did not ask gets nothing and no `error`; `sessions` carries the latest signals after a reconnect;
   - TS: the fixtures parse; a supervisor without the feature is never sent `watch_signals` (as the `focus` test does).
2. Implement.
3. Mutants: the OSC-terminating BEL counted, no coalescing, `signals` sent to a non-watching client, `watch_signals` sent to an old supervisor, the marker evaluated on a timer.
4. **K8:** agents-all-day and echo benches, watching on vs off, 4 rounds each.

**Verification:** Rust; TS; K8.

**Commit:** `feat(supervisor): signals (title, progress, bell) for clients that watch them`.

**As built (Task 13):**
- **What is read.** `vt.rs`'s scanner keeps what the output says about the session (`OutputSignals`, read with `Scanner::signals()` after each chunk). It holds:
  - the title (OSC 0 and OSC 2);
  - the cursor (DECTCEM `?25`; RIS and DECSTR show it again, as in xterm.js);
  - OSC 9;4 progress;
  - a count of bells (BEL outside a string) and notifications: OSC 9 with text, OSC 777 `notify`, and OSC 99. ConEmu's numbered OSC 9 commands, such as `9;9;<dir>`, which many Windows prompts send, do not count.

  An OSC ends as in xterm.js: at BEL, ST or ESC, while CAN and SUB abort it. The C1 forms count too. Only OSCs whose number can set a signal are kept, at most 1 KiB of text, and a title is cut at a whole character.
  - **Deviation:** the signals are scanner state, not new `VtEvent`s. Existing tests compare complete event lists (one has `?25` among other modes and expects no event for it), so new events would have changed their assertions. The session's no-escape fast path now looks for BEL too.
- **Settled and coalesced** (`src/signals.rs`, `Settler`, pure). The facts are sent once all of them have held 300 ms unchanged, at most one message per 250 ms per session, the last state winning. A bell goes at the next chance, with the settled facts. A watcher is told only what has settled. With nothing pending, no timer is armed.
  - The hold is over all the facts together, so at the end of a turn that asks a permission (the title turns idle about 15 ms before the prompt hides the cursor) the client is told "waiting" once and never "idle" in between, so there is no false Done.
  - The timer is a thread of its own (`SignalTimers`, a condvar with a timeout), so the coalescer's high-resolution sleeps are never held up by a 300 ms deadline.
- **Protocol** (`FEATURE_SIGNALS = "signals"`):
  - `ClientMsg::WatchSignals`; once per connection, and a second one is ignored.
  - `ServerMsg::Signals { session_id, title?, cursor_hidden, progress?, bell }`. Each message carries all that is known, not only what changed.
  - A connection that watches gets every session's signals, whether or not it is attached. It starts with what the other watchers were last told about each live session.
  - **Deviation:** `SessionInfo.signals` was not added. That message at watch time makes it unneeded, so `SessionInfo`, and the v1 shape kaava-native has, are unchanged.
  - The marker field was dropped: Task 3 needs no screen marker.
- **The desktop** sends `watch_signals` once per connection, after the `sessions` list is restored (so the tabs exist), and only to a supervisor that lists the feature. It feeds each `signals` message for a session it has a tab for into the status model, whose Claude adapter (Task 4) classifies it. Live Needs you and Working therefore now appear in the app.
- **The recordings, replayed** (`session.rs` tests, through the session's real `deliver` path: scanner, engine and settler, on a virtual clock at the recorded times):
  - at every chunk of all three recordings, the scanner's title and cursor equal the engine's (`Term::title`, `SHOW_CURSOR`);
  - the settled stream agrees with every hand-labelled 100 ms sample (the research's scoring), with no two messages within 250 ms;
  - the streams are committed as `tests/fixtures/claude-signals/*.signals.json` (38, 34 and 5 messages). A test checks the code still produces them byte for byte (`KAAVA_BLESS=1` rewrites them).
  - `apps/desktop/src/state/signals.replay.test.ts` feeds those streams, parsed by `protocol.ts`, through the real status model and Claude adapter, with the session off screen:
    - **5 of 5 Needs you** (two trust dialogs, two permissions, one question), each shown about 0.3 s after its labelled start (297-300 ms), and no other;
    - **5 of 5 Done** (P1, P2, P3, the accidental prompt, P5);
    - **8 of 8 working spells** shown as Working, and Working only then;
    - the labelled state held through every spell, so there is no false Needs you;
    - nothing at all for the focus recording.
  - With the hold set to 0 and the streams re-blessed, this test fails (extra Needs you, false Done).
- **Tests,** each seen failing first: `vt.rs` 9 new (titles in every form, at every split, bells in and out of strings, the cursor, progress and notifications, the cap, no new events); `signals.rs` 7 (failing on a stub); `session.rs` 7 (100 titles in 100 ms make one message with the last, 300 ms after it, and then no timer; changes that settle are sent at most 4 a second; a bell in plain text; an ended session sends nothing; a late watcher, dropped watchers; and the two replays); `server_e2e.rs` 1 (a watcher gets the title and the bell from a real shell; a connection that did not ask gets no signals and no error; a late watcher is told the latest at once; watching twice is watching once); `kaava-loadgen` 1; TS: `protocol.test.ts` 1, `shell.test.ts` 4, `signals.replay.test.ts` 5.
- **Existing tests changed** (lists of every message or feature, which the new ones must join; no other assertion changed): the client fixture count (13 to 14) in `contract.rs`, the welcome's feature list in `server_e2e.rs` and `server.rs`'s `kitty_is_offered_only_under_the_bundled_console_host`, and the list of tags in `protocol.test.ts`; `server_understands_every_message_of_the_shared_fixture` sends the new `watch_signals`; `kaava-echo-bench` matches the new message.
- **Mutants killed:** Rust 21 of 22 and TS 12 of 12.
  - Rust: the plan's (the OSC-ending BEL counted, no coalescing, signals to a connection that did not watch), plus no hold; a contrary change not restarting the hold; a bell waiting for a change; ESC not ending an OSC; CAN not aborting one; C1 ST not ending one; the scanner's and the session's fast paths skipping a BEL; ConEmu commands ringing; DECSTR or RIS leaving the cursor hidden; every OSC kept; no timer armed; a new watcher told nothing; an ended session still sending; a dropped watcher kept; `watch_signals` ignored, or counted twice.
  - The survivor is equivalent: "OSC 1 sets the title", since OSC 1 never reaches the dispatch.
  - TS: `watch_signals` sent to an old supervisor, sent on every list, not sent again on a new connection, or sent before the tabs exist; the cursor or the title not passed on; signals not fed; a mistyped title, any progress, or an unbounded progress state accepted; the adapter ignoring the cursor; Done also on screen (killed by `status.test.ts`).
  - "The marker evaluated on a timer" does not apply: there is no marker.
- **For K8** the load generator has a new mode, `claude-signals`: claude-like, plus Claude Code's signals (each frame drawn with the cursor hidden, a spinner title every 12 frames). `kaava-echo-bench` gained `--claude-mode`, and `ui-perf.ps1` gained `-ClaudeMode` and `-ToolBin`, so the baseline bin gets exactly the same load from the new tools.
- **Gate K8** (bins `baseline-12cd364` and `look-task13`, the commit above, alternated round by round, 4 rounds; the load was agents-all-day with Claude Code's signals, `claude-signals:8` plus a flood, from `look-task13`'s tools for both bins; 0 failed or retried runs; the user's own Kaava was running):
  - **Supervisor: 3.00 % (2.89-3.20) against 2.95 (2.47-3.09), +0.05 points** (budget +0.3): **PASS**.
  - **Echo** (`kaava-echo-bench --scenario flood --claude-mode claude-signals`): idle p95 **0.26 ms** / p99 **0.33** (baseline 0.27 / 0.32); under the flood, p95 **0.17** / p99 **0.21** (baseline 0.17 / 0.23). Within G3 (idle p95 ≤ 1, p99 ≤ 5; flood p95 ≤ 15, p99 ≤ 50): **PASS**.
  - **The UI under this load: 5.85 % (4.89-6.71) against 5.15 (4.66-5.44), +0.70 points**, over K1's +0.5 for the UI.
    - The baseline gets no signals. The new build's eight working sessions each retitle once a second, and every publish (at most 4 a second) re-renders the chrome.
    - That is K1's question (Task 17), not K8's. Today's K1 load (claude-like, no titles) does not exercise it. Recorded as an open point with a fix proposed in the report.
  - **The foreground guard:** 8 runs, 1 incident each (the launch), 44-85 ms, **573 ms in all**; none over 200 ms; no retries.

**As built (the UI cost under live signals, `7447088`; decided under the user's delegation):**
- **A title whose spinner glyph turns is not published.**
  - The store keeps one title signal per session (`store.titleOf`). `StatusModel.apply` now returns false when an event changed nothing but a title's spinner glyph (`spinnerOnly`): the same text after one glyph, a space and nothing else changed (no bell, cursor, progress or marker), with the same agent and state. The store then publishes nothing.
  - The strip binds the shown session's title signal to its one text node (`useComputed`), so the turn of a glyph rewrites that text node and nothing renders. The model still keeps the latest title for the next real publish.
  - Every other surface shows the title only through a publish. Their glyph is the one of the last state change: the queue strips it anyway (`alertLine`), and a tab's accessible name keeps it until then.
- **Tests,** seen failing first:
  - `status.test.ts` 7: `spinnerOnly`; quiet while Working with the latest title kept; not quiet for a state change, a new text, a bell, the cursor or progress; a shell quiet once out of Starting; Starting to Working, and an agent found, not quiet; every other event a change.
  - `shell.test.ts` 1, with the real `main.ts`. Three Claude sessions in two projects, working, then 20 spinner-only retitles of each, each in a task of its own, give 0 publishes, 0 component renders (Preact's `options.diffed`), and only `characterData` mutations of the strip's title text, which ends on the latest title. A state change then publishes exactly once.
  - On the code before this change, it fails at "0 publishes" (3).
  - `testing/render.ts` makes @preact/signals' text-node writes synchronous in component tests, as `debounceRendering` does for renders. Without it, Task 8's strip test, whose assertions are unchanged, would read the text before the write.
- **Mutants killed, 12 of 12:**
  - the store publishing every event;
  - a state change counted quiet (it lived at first: every other change came with a toast or a pulse; the Starting to Working test was added);
  - a new agent counted quiet;
  - the strip rendering the title itself, the store's title signal not set, and the strip ignoring it;
  - the cursor, progress or a bell ignored;
  - the text not compared;
  - the same title counted as spinner-only;
  - a letter counted as a glyph.
- **The harness's `signals` case** is part of K1 from now on, so Task 17 measures it.
  - It runs agents-all-day with the 8 sessions started as **Claude sessions**. The supervisor runs `kaava-loadgen` copied as `claude-signals.exe` under `KAAVA_CLAUDE_PATH`; a copy named after a mode runs that mode, seeded by its pid, when started with no arguments.
  - That gives Claude-like output with Claude Code's title and cursor signals, so the UI shows all 8 Working and each retitles about once a second. The flood is the ninth session.
  - It records `K1s.ui`, `K1s.supervisor`, `K1s.overhead`, the chrome's publishes a second (`K1s.rendersPerSecond`), and the page's counters over 10 s.
  - It also records **`K1s.uiCdp`**: the UI's CPU from WebView2's own per-process times (`SystemInfo.getProcessInfo`: browser, GPU, renderer, network), beside perf-sample's sampled figure. `whole` records `K1.uiCdp` the same way. `-Profile` saves the page's CPU profile.
  - **Deviation:** the stand-in is the committed load generator, not the scratch replayer used for the screenshots, so that Task 17 can run it again. The replayer plays a recording once and then waits, which cannot hold a 60 s load.
  - Its mutants: 4 of 4 killed (arguments ignored, the name's case kept, no seed, any name a stand-in).
- **What the CPU turned out to be.**
  - With the fix, the chrome publishes **0** times a second under this load; before it, 2.0 (2.0-3.1).
  - The page's own work is the same as the baseline's. Over 10 s: 480 against 483 animation frames, 40 style recalcs in both, 50 layouts against 40 (the strip's text, once a second), and task time 0.10 s against 0.10 s. The CPU profiles show 0.27 s of 40 s of script in both.
  - The UI figure moves about 1 point from run to run on its own. In one pair the baseline measured 5.30 and the fix 4.25, while WebView2's own times for the same pair were 5.05 and 5.11.
  - The +0.70 of Task 13 and a first series here (UI 5.18 against 4.55) were measured while builds and mutation runs shared the machine. They are not counted.
  - The gate's numbers are the quiet series below.
- **Gates:** see "Parity after Tasks 10, 11 and 14" below.

---

### Task 14: Windows Terminal's font and size in the terminal

DESIGN §12a, decided row 4, with Decision 6's line height.

**Files:**
- Create: `apps/desktop/src-tauri/src/wt_font.rs` (+ tests), a `terminal_font` command in `lib.rs`, its permission file
- Modify: `apps/desktop/src/main.ts` (asks once at start and on window focus; applies `fontFamily`, `fontSize`, `lineHeight` to every terminal and refits the shown ones once; the measure terminal too, so new tabs spawn at the right size)

**Reading, read-only (`File::open`, never an open for writing):**
- the first that exists of the Store, Preview and unpackaged `settings.json` (DESIGN §12a lists the paths);
- JSONC: comments and trailing commas removed by a small tested function (no new crate);
- the profile matching the session's shell (by `commandline` or `source`), else `defaultProfile`; `profiles.defaults` then the profile, as WT layers them; `font.face` / `fontFace`, `font.size` / `fontSize` (points → px at 96 dpi), `font.weight`, `font.cellHeight`;
- **re-read when the window gets focus**, not on a timer and not with a watcher thread: a changed font applies the next time the user comes back to Kaava;
- fallback: Cascadia Mono, 12pt (16 px), line height 1.0.

**Steps:**
1. Failing tests (Rust): comments and trailing commas, a `//` inside a string kept; legacy keys; defaults overridden by the profile; 12pt → 16 px; a missing or broken file → the fallback; a profile chosen by `source` ("Windows.Terminal.PowershellCore"). TS (`main.test.ts` style): a changed font refits the shown terminal once and changes the size sent to the PTY.
2. Implement.
3. Mutants: points not converted, defaults applied after the profile, a broken file throwing instead of falling back.
4. **Hands-on:** same columns and rows as WT side by side at the same window size, with the user's real profile.

**Verification:** Rust; TS; the side-by-side.

**Commit:** `feat(desktop): the terminal uses your Windows Terminal font and size (read-only)`.

**As built (Task 14, `f4984e6`):**
- **`src-tauri/src/wt_font.rs`** reads the first of the Store, Preview and unpackaged `settings.json` that opens. It uses `File::open` and `read_to_string` only; nothing writes to Windows Terminal's settings, and a test checks that reading changes no file.
  - **JSONC:** comments and trailing commas are removed by `strip_jsonc`. Strings are kept exactly, escaped quotes included.
  - **The profile:**
    - It is the one that runs Kaava's shell. That is PowerShell 7 when `pwsh.exe` is on PATH, as the supervisor picks it, matched by `source` `Windows.Terminal.PowershellCore` or by the program its `commandline` starts. Otherwise it is Windows PowerShell, by its `commandline`.
    - Hidden profiles are skipped. With no match, the `defaultProfile` is used.
    - `profiles.defaults` is layered under it, and in each layer `font.*` wins over the legacy key: face, size, weight (WT's names as CSS weights), and `font.cellHeight` as a plain multiple (a value in px or pt is not read).
  - Points become CSS px at 96 dpi (12pt = 16 px).
  - **Fallback:** Cascadia Mono 12pt, weight 400, line height 1.0, with `profile: null`. It applies when nothing is installed, or the file is unreadable, unparsable, not an object, or sets no font or no value of the right type.
  - `serde_json` became a normal dependency of `kaava-desktop`. It was already its dev-dependency and in the build through Tauri, so it is not a new package.
- **`terminal_font`** is a command with its own permission (`allow-terminal-font`), run on the blocking pool. It never fails.
- **`terminalFont.ts`** (pure) does three things: it checks a reply (anything else is ignored), turns the face list into a CSS family (each face quoted, then Cascadia Mono, Consolas, monospace), and writes Customize's words.
- **`main.ts`:**
  - It asks at start and on every window focus. There is no timer and no file watcher; a changed font applies when the user comes back to Kaava.
  - A new font goes to `TERMINAL_OPTIONS` (new tabs) and the measure terminal (spawn sizes). The shown terminal gets it and is fitted once, and its new size goes to the PTY like any resize. Hidden tabs are resized in idle time, as after a layout switch, and get the font itself when next shown: a `display: none` pane cannot measure its cells.
  - The same font again does nothing.
  - Line height is 1.0 unless `cellHeight` says otherwise (Decision 6). The fallback replaces today's 14 px: WT's own default is 12pt, 16 px.
- **Customize** says it: "Terminal font: Cascadia Mono, 12 pt · Windows Terminal's default", or "… · from Windows Terminal (PowerShell)".
  - On this PC, WT is installed and its settings set no font, so the fallback is exactly what WT shows (`look-customize.png`).
- **Tests:**
  - **Rust,** 11 in `wt_font.rs`. The 5 that test reading and parsing were seen failing on a stub (`resolve` giving the fallback, `strip_jsonc` doing nothing). They cover:
    - comments and trailing commas, with `//` and `/* */` kept inside strings and escaped quotes;
    - the profile by `source`, and by `commandline`;
    - defaults layered under the profile, and 13.5pt → 18 px, 12pt → 16 px;
    - legacy keys, with `font.*` winning in its layer;
    - weight and cell height;
    - the default profile when no profile runs the shell, and when that profile is hidden;
    - the fallback for no file, broken JSON, empty, no font, not an object, and wrong types;
    - the first file that exists read, with none changed;
    - command-line program names.
  - **TS:** `terminalFont.test.ts` 5, and `font.test.ts` 4 with the real `main.ts`:
    - a changed font on window focus fits the shown terminal once and sends its new size, once; the same font on the next focus fits nothing and sends nothing; the hidden tab gets the font, family, size and line height, when shown, at the new size;
    - a new tab is spawned at the size the font gives;
    - a reply that is not a font leaves 16 px, line height 1;
    - Customize's line.
- **Mutants killed, 24 of 24:**
  - Rust 12: the plan's three (points not converted, defaults applied after the profile, a broken file panicking instead of falling back), and:
    - the legacy key winning in its layer;
    - a hidden profile matched (it lived at first: the hidden-profile test was added);
    - comments stripped inside strings;
    - trailing commas kept;
    - an escaped quote ending the string;
    - the source ignored;
    - the default profile not used;
    - a cell height in px read (it lived at first: the test's "20px" became "1.2px");
    - weights not rounded.
  - TS 12:
    - the font not given to the shown terminal;
    - no fit after a change;
    - a hidden tab not given the font when shown;
    - the measure terminal keeping the old font;
    - the same font applied again;
    - focus not re-reading;
    - any reply taken as a font;
    - the fallback at 14 px;
    - the line height not passed;
    - faces not quoted;
    - `sameFont` ignoring the size;
    - the Customize line always naming a profile.
- **For the hands-on round:** Kaava and Windows Terminal side by side at the same window size, with the user's real profile. They should show the same columns and rows, in Focus, where the terminal has the full width. Then change WT's font size, switch back to Kaava, and the terminal follows.

**Parity after Tasks 10, 11 and 14, and the UI under live signals.**
- **Setup:**
  - Bins: `baseline-12cd364`, `look-0c49fd1` (the build before the signals fix, in the signals case only) and `look-f4984e6` (all of this).
  - Alternated round by round, 4 rounds, `-Layout agents`, every bin given `look-f4984e6`'s load tools. Nothing else of mine ran on the PC during the series; the user's own Kaava was running.
  - 36 runs: none failed, retried or skipped.
  - `uiCdp` is the second view of the UI's CPU from WebView2's own process times. Its query adds about 0.4 points of browser-process CPU to every bin alike.
- **K1, the `signals` case** (8 Claude sessions working, with live titles and cursor, plus the flood):

  | | baseline | before the fix | final |
  |---|---|---|---|
  | UI (perf-sample) | 4.95 (4.71-5.10) | 5.81 (4.84-6.35), +0.86 | **5.63** (5.20-6.09), **+0.68** |
  | UI (WebView2's times) | 5.01 (4.74-5.17) | 5.66 (5.29-5.70), +0.65 | **5.49** (5.21-5.89), **+0.48** |
  | supervisor | 2.78 | 3.35 | 3.21, +0.43 |
  | overhead | 7.59 | 9.04 | **8.65, +1.06** |
  | chrome publishes a second | 0 | 2.53 | **0** |

  - **The UI is +0.68 by perf-sample: FAIL** against +0.5. It is +0.48 by WebView2's own times, just inside. **The overhead is +1.06: FAIL.**
  - The fix took 0.18 points off the UI (0.17 by WebView2's times) and every chrome publish. What is left is spread across processes: browser +0.19, renderer +0.22, GPU +0.09, network service +0.05.
  - The page's own work is the baseline's. Over 10 s: 483 against 482 frames, 40 recalcs, 50 layouts against 40 (the strip's text once a second), and task time 0.11 s against 0.11 s.
  - The supervisor's +0.43 is over K8's +0.3 in this case. Task 13's K8, with the same signals from shell sessions, was +0.05.
- **K1, the `whole` case:** UI **4.50** (4.24-5.41) against 5.23 (4.84-5.36), −0.73 by perf-sample. By WebView2's times it is 4.83 against 4.81, +0.02. Overhead 7.35 against 7.88. **PASS.**
- **K2 (9 shells at their prompt):**
  - UI focused **1.74** (1.45-2.34) against 1.35 (0.78-1.82), +0.39.
  - Unfocused **0.34** (0.05-0.62) against 0.05 (0.05-0.10), +0.29.
  - **Both are over the +0.2 budget by perf-sample.** The page did nothing: over 10 s unfocused, **0 animation frames, 0 style recalcs, 0 layouts, 0 fits, 0 chrome renders, 0.0 s of task time** in both builds; focused, 34 frames (the caret) and 0 recalcs in both.
  - A diagnostic pair with WebView2's times had the final build's unfocused UI at 0.48 and 1.21 against the baseline's 0.52 and 0.50. The 1.21 was one spike, in the browser process (0.85) and the network service (0.32).
  - Recorded as **not shown to pass**. Task 17 measures it again.
- **K3 (Agents):**
  - history first **23.4 ms** (baseline 18.2), quiet 4 MiB first **23.6** (27.0), flood first **48.2** (49.5), flood later **35.4** (38.6), catch-up **21.6** (14.2).
  - Medians within 50 ms: **PASS.** One show of 32 went over 50: a flood first show at 55.0 ms. The baseline had 3 of 32 over (50.2, 50.7, 53.2).
  - The terminal font is now 16 px (WT's 12pt), not 14, so the pane holds fewer cells than before.
- **K6:** 408 nodes outside `#panes` (357-460, 9-11 tabs); 419 in the signals case. Budget 1 500: **PASS.**
- **K7:** JS 585.6 KB min, **159.6 KB gzip** (+25.1, budget +30); CSS **37.5 KB** (budget 40): **PASS.**
- **K11:** `build_tokens.py --check`, 0 failing pairs; the style lint passes.
- **The foreground guard:** 37 runs (the series and the `shots` run), 1 incident each (the launch), 44-97 ms, 2.75 s in all. None was over 200 ms, and the user gave no input while any run measured.

**Follow-ups after Tasks 10, 11 and 14 (the owner's decisions):**
- **A1. The supervisor tells a spinner's turn only where it is seen (`b1abde7`).**
  - `signals.rs` gained `Teller`, one per watching connection, after the session's `Settler`: a settled message whose only change from what *that connection* was told is the turn of the title's spinner glyph (`spinner_only`: one glyph that is not a letter, digit, space or Claude Code's idle mark `✳`, a space, the same text; the same cursor and progress; no bell) is held back. It is sent at most once per `SPINNER_GAP` (1 s) for the session the connection names with `focus`, and not at all for any other, until it is named. Every other change (the idle mark, a permission's hidden cursor, a new text, progress, a bell) goes out as it settles, as before.
  - The session arms the signals timer for a held turn's due time only while the client shows that session; with nothing pending, nothing is armed. `focus` from a watching connection looks at that session at once (`SessionManager::signals_shown`), so the shown tab's title is never more than 1 s behind.
  - The protocol doc of `ServerMsg::Signals` says so; the message's shape is unchanged.
  - **Tests,** each seen failing on the code before (a pass-through `Teller`): `signals.rs` 5 (what is a turn, at its edges; a session not shown is told no turn and is told the latest when shown; the shown one at most once a second, held at 999 ms and told at exactly 1000; a state change right after a held turn goes at once; sessions apart, priming, forgetting), `session.rs` 3 (Claude's 960 ms spinner through the real delivery path and timers: the client that does not show it is told the first title and the turn's end only, the one that shows it never twice within a second and never more than a second behind, the turn's end at the moment it settles for both; a client that comes to show a session is told its held turn at once, and nothing is armed for a session not shown; the three recordings: every settled change but the turns is told at once, and what a client that does not show the session is told still agrees with every hand label), `server_e2e.rs` 1 (a real shell's `◐`/`◑` titles: held for 1.5 s while another session is the focus, told within 1 s of `focus` naming it). The timers' test helper now fails at once on a check that re-arms itself for the time it fired (a busy timer) instead of hanging.
  - **Mutants killed, 17 of 17:** every message to every watcher (the code before); the idle mark a spinner glyph; the text not compared; the same glyph a turn; the cursor ignored; progress ignored; a bell held with a turn; the boundary (`<` as `<=`: a hang, now a failure); no gap for the shown session; turns told for sessions not shown; the gap not restarted when told; `forget` keeping the session; the server not looking at a newly shown session; no timer for a held turn; a due held turn not looked at; a connection showing every session; a new watcher not primed.
- **A2. Right-click on the title bar's drag region opens the system menu at the cursor.**
  - `ui/Caption.tsx`'s `isDragRegion` is Tauri 2.12's own rule for its drag region (its `drag.js`), so a right-click opens the menu exactly where a press drags the window; a right-click on any control in the bar does nothing.
  - `lib.rs`'s `system_menu` command (its own permission, `allow-system-menu`) runs on the window's thread: it sets the system menu's items as Windows Terminal does (`IslandWindow::OpenSystemMenu`: Restore only while maximized; Move, Size and Maximize only while not; Minimize and Close always), shows it at the cursor (`GetCursorPos`, `TrackPopupMenu` with `TPM_RETURNCMD`) and posts the picked command as `WM_SYSCOMMAND`. Alt+Space is as built.
  - **Tests:** Rust 2 (the items per state, with Windows' command numbers; the page's own permissions, exactly), TS 2 (the right-click on the bar, the brand's word and the Terminal view opens it, on every button of the bar it does not, nor elsewhere; `isDragRegion` against Tauri's rule: deep regions, every clickable kind, `"false"`, bare regions).
- **A3. Tab accessible names carry no spinner glyph.** The status model's `label` is the title in words (`titleWords`: the title without its leading glyph and space, Claude Code's `✳` included) and the state word: "Fix the build: Working", the same as the glyph turns. Task 8's strip test expected "✳ Fixing the build: Needs you"; its expectation is now "Fixing the build: Needs you" (the owner's decision), exact as before.
- **A4. The Snap Layouts flyout** is recorded as a known gap in "Deferred", with the likely route (`WM_NCHITTEST` answering `HTMAXBUTTON` over the button).
  - **Gate (K1, the `signals` case, counted series):** A1 alone, UI 5.11 against the baseline's 5.07 (+0.04; WebView2's times +0.06), supervisor 2.82 against 3.08, overhead 7.93 against 8.08 (−0.15): **PASS** (it was +0.68 and +1.06 before A1). A first series run while I built and tested on the same PC is not counted. See "Gates after Task 17, step 1".


---

### Task 15: Two-pane split view (if Q2 is yes)

DESIGN §7b, two panes only.

**Files:**
- Modify: `apps/desktop/src/main.ts` (**"shown" becomes a set of up to two tabs**: both stream, neither is paused; the typing pane is the `focus` session; `releaseHidden` keeps WebGL for both; prefetch skips both), `apps/desktop/src/webgl.ts` if needed
- Create: `apps/desktop/src/split.ts` (pure: arrangement, the typing pane, Watch only, Alt+Arrow's nearest pane), `split.test.ts`, `apps/desktop/src/ui/PaneHeader.tsx`, `SplitMenu.tsx`
- Modify: `apps/desktop/src/session.ts` only if Watch only cannot be enforced in `main.ts` (preferred: refuse in `main.ts` before `view.onData`, for typed keys, paste, drop and right-click paste)

**Built:** **Split ▾** in the tab row (Side by side, Stacked, One session); a 58 px pane header (session · project · state badge · "⌨ Typing here" or the dashed "🔒 Watch only"; the lock toggle; ⋯ with Watch only and Remove from split); the typing pane has the gold frame; the other pane's screen at `fx.paneDim` (0.86, a static compositor opacity); click or Alt+Arrow moves the keyboard; clicking a Watch-only pane shows "Watch only: typing is off here. Unlock to type" for 2.5 s and the keyboard stays. The arrangement lasts for the session of the UI only (Phase 1 saves it).

**Not built:** the checkout chip ("shared copy · branch"), Isolate this session, the collision banner: they need the repo-safety research and the Spy (DESIGN §7c, §13).

**Steps:**
1. Failing tests:
   - `split.test.ts`: Alt+Right from the left pane picks the right one, and skips a Watch-only pane; locking the typing pane moves the keyboard to the other, and with both locked no pane takes input;
   - real `main.ts`: entering a split sends `resume` for the second session and no `pause` for either; `focus` names the typing pane and changes on Alt+Arrow; **a Watch-only pane sends no `input` for typed text, a paste, a dropped file or a right-click paste**; leaving the split pauses the session that left the screen.
2. Implement.
3. Mutants: the non-typing pane paused, Watch only checked for keys but not paste, `focus` naming the wrong pane, WebGL released for the second pane.
4. **Gate:** whole app with a split of two claude-like sessions, and with one claude-like + the flood: UI ≤ the one-tab case for the same sessions + 1 point; K3 for a tab shown into a pane.

**Verification:** TS; the split gate; hands-on: paste into the typing pane while the other floods.

**Commit:** `feat(desktop): two-pane split, one pane types, Watch only refuses input`.

**As built (Task 15; Q2 answered yes):**
- **`split.ts`** (pure) holds the split: the two panes' sessions, the arrangement (side by side, stacked), the typing pane (null while both are Watch only) and the locks. It answers Alt+Arrow's nearest pane (skipping a Watch-only one; with two panes nothing is beyond it), a click on a pane (refused on a Watch-only one), locking (the typing pane's lock moves the keyboard to the other pane if it is unlocked; with both locked none types; unlocking a pane while none types gives it the keyboard), and a session put into a pane (unlocked, with the keyboard).
- **`main.ts`:** "shown" is now the tabs on screen, `shownTabs()`: the split's two, or the one shown.
  - `activate` keeps its contract for one tab. In a split, a tab already in a pane takes the keyboard there (no pause, no resume); a tab of the same project that is not on screen goes into the typing pane (the one it replaces is paused); a tab of another project ends the split.
  - `show` pauses what left the screen and resumes what came on (each timed as `kaava:switch`), gives each tab on screen the font and a WebGL renderer, and fits each. `releaseAllBut` (webgl.ts) keeps both panes' renderers.
  - Prefetch, `activity`, the first-output event and the snapshot fit skip both panes; the visibility change (minimize) pauses and resumes both; a layout switch, a new font and a resize of the panes fit both.
  - `focus` names the typing pane. Alt+Arrow and a press on the other pane move the keyboard and send only `focus`.
  - **Watch only** is enforced before input reaches the session. xterm.js's core fires `onUserInput` just before an `onData` that is user input (typed keys, IME, paste, a click or wheel report), never before a reply to the program's query; `main.ts` drops the user's `onData` for a Watch-only pane and sends the replies. Its own paste and right-click paste are refused before `answered` (a Needs you stays), `drop` and `dragover` are refused, and a press on the pane never reaches xterm.js (no mouse report, no focus): it shows "Watch only: typing is off here. Unlock to type." for 2.5 s and the keyboard stays.
  - **Deviation:** the plan's "refuse before `view.onData`" is done in `term.onData`, with xterm.js's `onUserInput` (an internal of 6.0.0's core, read through `_core.coreService`, which addons use the same way). Refusing every `onData` of a Watch-only pane would leave its program's queries unanswered (a DSR at a prompt would hang it).
- **The status model** takes `shown` with `beside`, the split's other pane: a session beside the shown one is on screen too, so its Done or Failed raises no toast, and coming beside clears its alert as showing it does.
- **The chrome:** Split ▾ in the tab row (Side by side, Stacked: disabled with fewer than two sessions in the project; One session); each pane's 58 px header in `#paneheads` over `#panes` (session in words, project, state badge, "Typing here" or the dashed "Watch only", the lock, ⋯ with Watch only and Remove from split); the typing pane's gold frame; the other pane's screen at `fx.paneDim`. In a split the strip is hidden and each pane is a card of its own. Keys: Alt+Shift+Plus (side by side) and Alt+Shift+Minus (stacked), WT's `splitPane`, taken split or not; Alt+Arrow while split.
- **Not built:** three and four panes, remembering the arrangement per project (Phase 1), the checkout chip, Isolate this session and the collision banner (DESIGN §7c). Leaving the project ends the split.
- **After the owner's review of the split's screenshot (`db0a839`):** the pane header is one row at 58 px (DESIGN's second line holds the checkout chip, not built): the title takes the room and is cut last; the project is cut first and hides in a pane under 480 px; the badge, the pill (its icon alone under 400 px, its words in the tooltip and the pane's name), the lock and ⋯ stay on the line. Checked at 1280 px in Agents (each pane about 360 px wide). The garbled terminal text of the comparison's shots was the replay, not Kaava: Claude Code's recordings are 120 columns of absolute cursor moves, and a plain headless xterm.js parsing them at 88 columns shows the same "hWhat is 2+2" and stray rules. The fake supervisor now sends them as snapshots at 120 x 30, which the app draws at that size and then fits to the pane (Claude's alternate screen is cut at the pane's edge, not re-wrapped).
- **The split gate:** see "Gates after Task 17, step 1".

**As built later: the multi-pane layouts (up to four panes, swapping, terminal chips).** The owner: "What if someone wants 5+ terminals open and to view 3 at once? An easy way to swap around is needed within a workspace … you should be able to easily see what agents belong to what terminal."
- **`split.ts`** takes two to four panes: side by side, stacked, One + two (`main3`), three columns (`cols3`) and the grid, each a list of boxes on a 6 x 2 grid (`BOXES`). Alt+Arrow is geometric (the nearest pane wholly that way sharing an edge, skipping a Watch-only one for the next beyond it); locking the typing pane moves the keyboard to the next unlocked pane, wrapping. `replacePane` swaps a session already on screen with the one in the target pane (each keeps its Watch only; the keyboard goes with the shown session unless it is Watch only), `arrange` grows (the next tabs not on screen) or shrinks (the typing session kept), `removePaneAt` takes one pane out, and `keyArrangement` is the split keys' walk.
- **Placement:** each pane on screen, and each header cell, gets its box as an inline `inset` (split.ts `boxInset`), replacing the side and stacked rules. main.ts writes it only when the box changes. **K3 fix (`7d9c268`):** the first build used four inherited custom properties (`--x --y --w --h`) and wrote them again for every pane at every show. That restyled each whole pane, the terminal's elements included, before the shown tab's catch-up was drawn. In a headless Edge trace of a show into a pane, the show's style recalc was 59 elements, against 39 at polish 3 and 41 with the fix. The round's K3 regression, 45.5 → 62.1 ms, is about one 16.7 ms frame. Headless timings stayed within noise, so the fix still needs the quiet K3 run.
- **Swapping** (`Actions.showIn`): a tab dragged onto a pane's screen or header (`application/x-kaava-tab`; a file drop on a Watch-only pane is still refused), a tab's right-click (Show in pane 1…4, `TabMenu`), Alt+1…4 while split, and each pane header's picker (`PanePicker`). A pane past the split's last grows it (`ARRANGEMENT_FOR`).
- **Keys:** Alt+Shift+Plus and Minus keep their two-pane meaning and, pressed again, add a pane (Plus: three columns, then the grid; Minus: One + two, then the grid). Alt+1…4 are Kaava's only while split: readline's and PSReadLine's digit-argument keep them otherwise, as Alt+Arrow (appkeys.test.ts lists them).
- **Terminal chips** (`state/chips.ts`, tokens `chip.1`…`chip.6` and `chip.on`): a terminal's number in its project, the lowest free one when it opens, on its tab, its pane header and its rail card. `build_tokens.py` checks each colour: the numeral at 4.5:1, the chip at 3:1 on every surface, and delta E 20 from every status colour, the accent and the other chips. The rail's avatar takes the chip's colour (it was an identity colour by session id); the rail lists the terminals in chip order with the pane each is in, and `Store.children` is the slot for a session's subagents and teammates (the Claude link, Phase 1 Task 10, writes it).
- **Kept:** the layout record (still `v: 1`) takes three- and four-pane splits and `chips` (by session key). A two-pane record an older build saved reads as before; an older build reading a three- or four-pane record refuses it as a whole (its preset and tab shown included) and starts with defaults. A kept split whose tab did not come back keeps the panes that did (two or more). The supervisor stores the record as it is (no Rust change).
- **The status model** takes every pane beside the shown one (`beside` is a list).
- **Refits:** a new arrangement of the same sessions and the window's ResizeObserver fit only the panes whose size changed (`paneResized`); a layout switch still fits every pane on screen (each changes size).
- **Harness:** `split3c`, `split3f`, `split4c` and `split4f` (`ui-perf.ps1`), as splitc and splitf: One + two or the grid on whole's load, claude-like only or with the flood in the last pane; `K3.<case>` is the slowest show of the panes resumed. Not measured yet.
- **Not built:** the per-project arrangement (leaving the project still ends the split), the checkout chip, the palette rows.

**As built later: each project keeps its own layout (DESIGN §7b "Saved per project", §4).**
- **The split:** leaving a project parks its split as it is (main.ts `parked`: the arrangement, the tabs in the panes, the typing pane, Watch only); its panes are paused like any hidden tab. Coming back (its row, or one of its tabs from anywhere) brings the split back: a tab in it takes the keyboard there (not in a Watch-only pane), one off it goes into the typing pane. A tab closed while its project is away leaves that split (with one pane left, there is none).
- **The preset:** Agents or Focus, chosen in a project, comes back with it; a project where none was chosen keeps the one on screen. It is applied before the panes coming on screen are fitted, so a switch fits nothing more than before.
- **Cost:** a switch resumes and fits only the panes that come on screen, and schedules no idle refit of the hidden tabs (`projectlayouts.test.ts` counts the fits, with a hidden tab at another size).
- **Kept:** the layout record (still `v: 1`) gains `projects`, each other project's preset and split by project key; `preset` and `split` stay the current project's. An older record reads as before, an older build ignores `projects`, and one project's entry that does not read is left out alone.
- **Tests:** `projectlayouts.test.ts` (the real main.ts with the fake supervisor). **Mutants: 18 of 18 killed**, with the isolation ones (`isolation.test.ts`): not parked, not brought back, Watch only ignored, a closed tab left in a parked split, `projects` not saved, not restored, the preset not applied, not remembered, a switch that refits the hidden tabs, a switch that resumes the project's other tabs, and the eight isolated-session mutants.


---

### Task 16: The comparison page (the app against the prototype and the mockup)

The user's mockup-tracking idea for Kaava itself. Importing mockups into any project is Phase 1 (binder import); this is the Phase 0 version, for Kaava's own build.

**Files:**
- Create: `apps/desktop/scripts/fake-supervisor.mjs` (a Node WebSocket server speaking the protocol, replaying the committed recordings and scripted `signals`, so screens are deterministic; uses Node's built-in modules only), `apps/desktop/src/testing/tauri-shim.ts` (answers `ensure_supervisor` with the fake's port; aliased in **only** under `vite build --mode compare`)
- Create: `docs/design/tools/compare.py`, `docs/design/tools/test_compare.py` (stdlib `unittest`)
- Create (generated): `docs/design/compare/index.html`, `docs/design/compare/shots/*.webp`, `docs/design/compare/history.json`

**What `compare.py` does** (Playwright with the Edge channel and Pillow, which `screenshots.py` already uses; no new install):
1. builds the compare bundle, starts the fake supervisor, opens the app in headless Edge (Chromium, WebView2's engine) at 1440x900 with reduced motion;
2. drives it into the states the prototype's screenshots show **where the app has them**: `s01-agents`, `s01-focus`, `s01-light-agents`, `sidebar-alerts`, `attention-queue`, and `split-focus-watch` with Task 15;
3. measures, for each state:
   - **layout checks:** each zone of DESIGN §3 from `getBoundingClientRect` against its size (top bar 48, sidebar 228 at this width, header 52, tab row 40, rail 284, status bar 30, …), pass within ±1 px;
   - **colour checks:** the app's screenshot sampled at each zone's flat region against its token (ΔE ≤ 2);
   - **state checks:** which of the prototype's states exist in the app;
4. writes the page: per state, the app and the prototype **side by side**, an **onion-skin slider** and a **difference** view (static CSS blend), the base mockup beside them as reference only (it is not pixel-comparable: different size and content), and the counts: "Layout 11 of 12 · Colour 9 of 10 · States 6 of 13 built". Never a percentage (principle 9);
5. appends `{commit, date, counts}` to `history.json`; the page lists the runs as counts over time.

The page is offline (no network, no fonts to fetch), like the prototype. Shots are lossless WebP, about 1 MB in total; only the latest set is kept (git history has the older ones).

**Steps:**
1. Failing tests (`test_compare.py`): the zone check passes at exactly ±1 px and fails at 2; the colour sampler on a synthetic image returns the flat colour and ignores a text stroke inside the region; the history appends and never rewrites an earlier run; the state list marks a missing app state as "not built", not as a failure.
2. Implement.
3. Mutants: the tolerance widened, the sampler taking the mean (text pulls it off), the history rewritten.

**Verification:** `python -m unittest docs/design/tools/test_compare.py`; `python docs/design/tools/compare.py` writes the page; open `docs/design/compare/index.html`.

**Commit:** `feat(design): the comparison page: the app against the prototype and the mockup, as counts over time`.

**As built (Task 16, `16e6047`):**
- **`scripts/fake-supervisor.mjs`** speaks protocol-v1 over a WebSocket of its own (the handshake and frames by hand: Node's built-in modules only). Its scenario is the prototype's sidebar: StreamSnag with three Claude sessions working and a shell, Kaava and DippMe needing you, Arcminute working, DotFlow done, Tessera failed, CertaCase idle. Each Claude session's screen is a committed recording (Task 3) replayed up to a moment of the state it shows; its title and cursor are the scripted `signals`; the ends come as live `exited` messages, so Done and Failed are raised as in use.
- **`src/testing/tauri-shim.ts`** answers `ensure_supervisor` with the fake's port (from the page's URL) and the other commands with their fallbacks. `vite.config.ts` aliases Tauri's modules to it **only** under `--mode compare`; the app's own build is checked not to contain it.
- **`docs/design/tools/compare.py`** builds that bundle, serves it on 127.0.0.1, starts the fake (no console window, stopped by its own handle), and opens the app and the prototype in headless Edge at 1440x900 with reduced motion. Headless Edge has no window, so nothing takes the foreground.
  - **States:** the 13 of the prototype's screenshots; the app has 6 (`s01-agents`, `s01-focus`, `s01-light-agents`, `sidebar-alerts`, `attention-queue`, `split-focus-watch`), each driven as a user would (stored preferences, a click on the pill, Split ▾ and the lock). The other 7 are listed "not built", never failed.
  - **Layout:** each zone of DESIGN §3 (top bar, sidebar, header, tab row, rail, status bar, the stage's four sides; the pane header while split), by the class both pages give it, within 1 px of the prototype's. A zone absent in both (the rail in Focus) matches.
  - **Colour:** each zone's most common colour in the app's screenshot against the same zone in the prototype's, CIE76 delta E within 2. **Deviation:** the reference is the prototype's painted colour of the zone, not the token's value read from `tokens.json`: it is what the token looks like on screen there, with its gradients and overlays.
  - **The page** (`docs/design/compare/index.html`, offline): per state, side by side, an onion-skin slider and a difference view (CSS `mix-blend-mode`), the checks in a table, and the base mockup once, as a reference. The prototype's images are its committed screenshots (`../prototype/screenshots`), not stored twice: the app's shots are about 0.6 MB.
  - **History:** each run appends `{commit, date, counts}` (`+changes` when the tree differs from the commit) to `history.json`; the page lists every run.
- **Tests,** `test_compare.py` 8, seen failing first (no module): the zone check at exactly 1 px and failing at 2 (and 1.01 over), absent in one page; the sampler on a synthetic image with heavy text strokes returns the flat colour where a mean would fail the colour check; the history appends and keeps every earlier run as it was; a state the app lacks is "not built"; counts in words, no percentage.
- **Mutants killed, 8 of 8:** the tolerance widened, the colour tolerance widened, the sampler taking the mean, the history rewritten, the history keeping a reference to the run, a missing state counted failed, a zone absent in one page matching, a percentage.
- **First run:** Layout 61 of 61 · Colour 29 of 35 · States 6 of 13 built. The 6 colour misses are the rail (its cards cover less of it than the prototype's taller cards do) and, in the queue state, the terminal (the prototype's queue covers more of it).
- **Seen:** the recordings were made at 120 columns; replayed in a narrower pane, Claude Code's drawing is clipped and wrapped in places. The page is a reference for layout and colour, not for terminal content.

### The polish pass (after Task 16; the owner's review against the prototype)

The owner compared the app with the prototype and the base mockup: "definitely doesn't look as polished". The target is the prototype, for what the app already has; no surface is added for a feature that does not exist.

**As built (`878ef0b`):**
- **Density and type: the cause is the display's scale, not the CSS.** The app's screenshot the review used (`look-customize.png`) is 1600x1025 pixels for a 1280x820 window: Windows' 125 % scale, which WebView2 applies to everything, as to every app. The prototype's screenshots are at 100 %. At the same CSS width the comparison page now checks the elements where density shows: project rows, tabs, the strip, the Customize button and the pill heights, and the sizes of the sidebar's and the rail's headings, project names, tab text and status-bar text **all match the prototype within 1 px** before this pass. What differed: the brand (26 px mark, 17 px word; the prototype's is 30 and 19) and the rail cards (91 px; the prototype's are 116, with a progress row the app has no data for).
- **Frames:** the terminal panel keeps the prototype's gold frame and soft glow, static (`shadow.activePanel`), not only while the terminal has focus. The active tab has the gold edge over a top-lit tint.
- **Depth, static:** the rail is lit from above (a gradient from `surface.2`) with `shadow.1`; its cards are lifted the same way. Nothing animates and nothing repaints at idle (K2).
- **Tab icons:** Claude Code's spark (the prototype's `i-spark`) on a Claude tab, the terminal on a shell's, beside the state's glyph (the glyph stays first: Task 8's assertion).
- **Rail cards:** an avatar circle with the agent's icon in the session's identity colour and the state's glyph on its corner; name and kind on one line (the kind only when the title does not already say it); the state word and the topic below. The whole card is one button that opens the session (Enter and Space press it); ⋯ shows on hover or keyboard focus and is next in the tab order. Recent activity is a timeline: the time, the state's glyph, the words, the state word never wrapping alone.
- **Customize:** an icon per row (moon, sun, half-moon, ambient, Focus, Agents); a chosen row has the gold word, the gold left mark and the check, the same for every radio and checkbox row.
- **Status bar:** a dot and "Connected" (Connecting…, Reconnecting…, Disconnected, Error); the supervisor's full words are the dot's tooltip and stay in `#status`, visually hidden, for screen readers and main.ts's tests. No version number.
- **The toast's title** wraps to two lines instead of cutting the session's name.
- **The logo:** the prototype's mark (one stroke, `accent.deep` to `accent.strong`) at 30 px and its 19 px wordmark.
- **The CSS** was merged into the rules it changes (no overrides left at the end of the file), and the old card and Open-button rules were removed.
- **Tests,** `ui/polish.test.tsx` 8, seen failing on the code before: the card's one native button opens its session and holds the card, no Open button left; ⋯ is a button right after it in the tab order and opens the actions; the avatar's icon, identity and glyph, and the Needs-you card; the activity row's parts; the tabs' icons by program, glyph first; `connectionWord` for every connection text, never the version, and the dot with the full words on hover; Customize's icons and exactly the chosen rows checked. Every existing test passes unchanged (Rail's "Open shows that session" finds the card's button by its name "Open S02 · Claude").
- **Mutants killed, 9 of 9:** the card not opening, its control not a button, ⋯ out of the tab order, no glyph on the avatar, no glyph in the activity row, the version shown, every Customize row checked, a shell tab with the spark, the icon before the glyph.
- **The comparison page, before and after** (both with the element checks added in this pass): **Layout 117 of 133 → 128 of 133** · Colour 29 of 35 → 29 of 35 · States 6 of 13. Left: the rail cards' height (68 against the prototype's 116: the prototype's cards carry a progress row and subagents, which need Claude's transcripts) in each of the 5 states with a rail. The colour misses are as in Task 16.
- **K6, K7, K11 after the pass:** see Task 17's gate tables.


---

### Task 17: Measure every gate, the hands-on round, and the docs

**Files:**
- Modify: this plan ("As built" per task, every gate's number before and after)
- Modify: `docs/design/DESIGN.md` (status line; §12a's line height per Decision 6; an "As built in the app" note in §13 listing what is rendered and what is deferred), `docs/design/README.md`, `docs/ROADMAP.md`

**Steps:**
1. K1–K11 with Task 0's harness, 4 rounds where CPU is measured, alternating baseline and new builds.
2. **Hands-on with the user** (release build, scratch identifier first, then their own build if they choose):
   - the parity checks ★29–★36 of the spike plan again: keys, multi-line paste as one paste, Shift+Enter, Ctrl+C, focus in and out, right-click copy and paste, IME, tab switching across 8 tabs;
   - the new ones: a Claude session finishing in another project lights its row and shows a toast without taking focus; a permission prompt shows Needs you in the row, pill, bell and tab; visiting clears Done but not Needs you; answering clears it; Focus ↔ Agents; light theme; WT's font; split and Watch only (Task 15); the title bar (Task 11).
3. Fix what fails, or record a deferral with the user's agreement.

**Commit:** `docs: the Kaava look as built, gates measured, hands-on round`.

**As built (Task 17, step 1: every gate measured; the hands-on round is step 2, with the user):**

**Gates after Task 17, step 1.**
- **Setup:**
  - Bins: `baseline-12cd364`, `look-b1abde7` (A1, the supervisor's spinner rule, for the `signals` case only) and `look-878ef0b` (everything: A1–A4, Tasks 15 and 16, the polish pass). Every bin was given `look-878ef0b`'s load tools.
  - Alternated round by round, 4 rounds, `-Layout agents` (and K3 again in `-Layout focus`). Nothing else of mine ran on the PC during the series; the user's own Kaava was running, and the user worked at the PC (runs with their input were retried, as the harness does).
  - 64 counted runs (signals 12, main 30, Focus 8, split 16), 5 retried or skipped for the user's input, and **1 failed by the foreground guard** (below).
  - A first series of the `signals` case (baseline against `look-b1abde7`, `perf-a1-signals`) ran while I built and tested on the same PC: **not counted**; this series replaces it.
  - "Points" are % of one core; `uiCdp` is WebView2's own process times, the second view of the UI's CPU.

| # | Gate | Budget | Baseline | Final (`878ef0b`) | Verdict |
|---|---|---|---|---|---|
| K1 | Whole app, agents-all-day (`whole`) | UI ≤ +0.5; overhead ≤ +0.5 | UI 4.99 (4.27-5.46), uiCdp 4.86; supervisor 2.93; overhead 7.92 | UI **5.02** (3.77-5.51), **+0.03**; uiCdp 4.87, +0.01; supervisor 2.81; overhead **7.67, −0.25** | **PASS** |
| K1 | the `signals` case (8 Claude sessions with live titles and cursor, plus the flood) | UI ≤ +0.5; overhead ≤ +0.5 | UI 5.07 (4.63-5.28), uiCdp 5.00; supervisor 3.08; overhead 8.08 | UI **4.82** (4.50-5.18), **−0.25**; uiCdp 5.28, +0.28; supervisor 2.63, −0.45; overhead **7.54, −0.54**. A1 alone (`b1abde7`): UI 5.11, +0.04; uiCdp 5.06, +0.06; supervisor 2.82; overhead 7.93, −0.15 | **PASS** (was FAIL: +0.68 UI, +1.06 overhead at `f4984e6`) |
| K2 | Idle UI, 9 shells | ≤ +0.2 each; 0 frames and 0 recalcs from the chrome over 10 s unfocused | focused 1.27 (0.88-1.61); unfocused 0.21 (0-1.14) | focused **1.04** (0.88-1.97), **−0.23**; unfocused **0.31** (0.10-0.52), **+0.10**. Over 10 s unfocused: 0 frames, 0 recalcs, 0 layouts, 0 fits, 0 renders, 0.0 s task time; focused: 34 frames (the caret), 0 recalcs, as the baseline | **PASS** (not shown at `f4984e6`) |
| K3 | Tab show (G7), Agents | ≤ 50 ms each | history 20.1, quiet 4 MiB 27.9, flood first 45.4, flood later 37.6, catch-up 18.7; slowest 47.4 | history **21.7**, quiet **26.4**, flood first **44.2**, flood later **37.2**, catch-up **18.6**; 1 show of 32 over 50 (a flood first show, 50.2) | medians **PASS**; 1 of 32 over by 0.2 ms |
| K3 | Tab show, Focus | ≤ 50 ms each | history 21.5, quiet 23.3, flood first 47.3, flood later 38.3, catch-up 17.6; 2 of 40 over 50 (51.1, 54.8) | history **21.8**, quiet **22.6**, flood first **45.6**, flood later **38.9**, catch-up **18.8**; 1 of 32 over 50 (55.3, a flood first show) | medians **PASS**; the flood first show goes over now and then in both builds |
| K3 | A tab shown into a split pane | ≤ 50 ms | (new) | a claude-like tab **47.4** (46.3-57.5); the flood **58.3** (55.1-60.4). An earlier series of the same cases (`perf-d-split2`): 50.9 and 52.7 | claude-like **PASS** by its median, but over 50 in the other series and in 1 run of 4; the flood **FAIL** |
| K4 | Project switch | ≤ 50 ms | (new) | **not measured:** the harness's loads put every session in one folder, and it has no `kaava:project` case yet | **not measured** |
| K5 | Status storm, 20 sessions in 10 projects | ≤ 4 renders a second per project; 0 fits; UI ≤ +0.5 | (new) | **not measured** as such: the harness has no storm load. Under the `signals` load (8 sessions retitling once a second): 0 chrome publishes a second, 0 fits; `shell.test.ts` checks 0 publishes and 0 renders for spinner turns | **not measured** |
| K6 | Chrome DOM, outside `#panes` | ≤ 1 500 | 80 | **474** (403-529), Agents; 503 in the `signals` case; 521 in Focus | **PASS** |
| K7 | Bundle | JS +≤ 30 KB gzip; CSS ≤ 40 KB | JS 504.8 KB min, 134.5 KB gzip; CSS 6.1 KB | JS 598.3 KB min, **163.3 KB gzip, +28.8**; CSS **44.6 KB** (41.4 after Task 15, before the polish pass; 45.0 after the one-row pane header, `db0a839`) | JS **PASS**; **CSS FAIL** |
| K8 | Supervisor signals cost; echo | supervisor ≤ +0.3; G3 echo budgets | supervisor 2.93 (whole), 3.08 (signals); echo idle p95 0.28 / p99 0.36 ms, flood p95 0.18 / p99 0.27 ms | supervisor 2.81 (whole, −0.12), 2.63 (signals, −0.45); echo idle p95 **0.28** / p99 **0.35**, flood p95 **0.18** / p99 **0.26** | **PASS** |
| K9 | UI memory, 8 claude-like | private bytes ≤ +15 MiB | at the sample's end 243.6 MiB (242.5-246.8); the most seen 258.6 | at the end **223.9** (223.8-228.7), **−19.7**; the most seen **304.8** (293.8-305.1), **+46.2** | end **PASS**; the most seen over by 31 MiB (n = 3 each: one round skipped for the user's input) |
| K10 | Parity | every existing test, assertions unchanged; the key table; the hands-on ★ checks | all pass | every test passes: TS 1 051 (5 skipped), Rust workspace every crate. Assertions changed, each by the owner's decision or the plan: the strip test's tab name without the glyph (A3), the key table's count with Alt+Shift+Plus / Minus (Task 15, foreseen by Task 12), and the `Actions` literals in two tests (construction). The hands-on ★ checks are step 2 | tests **PASS**; hands-on pending |
| K11 | Contrast and token use | 0 failing pairs; the style lint | 0 failing | `build_tokens.py --check`: **0 failing pairs**; `styles.lint.test.ts` passes (no colour literal outside the tokens, no `backdrop-filter`, no infinite animation) | **PASS** |

- **The split gate (Task 15):** the same series alternated each split with its one-tab case (`perf-d-split3`, 16 runs, all counted):
  - two claude-like sessions side by side (`splitc`): UI **5.72** (4.34-7.15) against **4.94** with one of them shown (`whole`): **+0.78, PASS** (budget +1). By WebView2's times 6.12 against 4.81, +1.31.
  - a claude-like session and the flood side by side (`splitf`): UI **29.35** (26.19-30.95) against **26.71** with the flood shown alone (`floodone`, a case added for this): **+2.64, FAIL**. Against `whole` (the flood hidden, as the plan's wording could also mean) it is +24: a flood on screen is parsed and drawn whole, by design. Supervisor 9.74 against 5.04: it streams the flood to a client that shows it.
  - The split costs more than its second terminal's drawing: both panes refit when the split opens (the strip goes), and each pane keeps a WebGL renderer. Not investigated further here.
  - The first run of these cases (`perf-d-split`) failed to open the split: the driver picked the menu's row before the menu rendered. That run was stopped (its processes, by PID), the driver fixed (`4dee789`), and the cases run again.
- **What did not pass, and the questions it raises:**
  - **K7's CSS, 44.6 KB against 40.** Task 15's split added 3.9 KB and the polish pass 3.2 KB after it was merged into the rules it changes. Of the 44.6: the generated tokens 8.3 KB (both themes), xterm.js's stylesheet 4.0 KB, the chrome the rest. Not cut further here: it would mean dropping the polish or the split's styles. A question for the owner (below).
  - **K9's most-seen private bytes,** 304.8 against 258.6 MiB: the end of the sample is 20 MiB under the baseline, the peak 46 MiB over it. Not investigated here; likely the hidden tabs' snapshots drawn in the background at start (prefetch) and the WebGL atlases, both of which the baseline does not have. A question below.
  - **K4 and K5** have no harness case yet.
- **The foreground guard:** every counted run had one incident, the launch (44-98 ms), taken back by the guard's first step. **One run failed:** the baseline's `typical` run of round 4, second attempt, held the foreground 477.2 ms in 7 incidents (the launch, then six of 64-75 ms about 183 s in, while the harness waited for the user to be idle; each taken back by `SetForegroundWindow` with attached input). It was not counted, and the harness went on (one failure does not stop it). Totals: signals 907.8 ms over 12 runs, main 3 040.5 ms over 35 runs, Focus 717.3 ms over 9, split 569 + 1 237.5 ms over 24. The user gave no input while any counted run measured.

**The hands-on round (Task 17, step 2), for the owner and the user.** Not done in step 1: each needs the window in the foreground and a person at it. A release build with the scratch identifier first (`ui-perf.ps1 -BuildOnly`, then the bin's `kaava-desktop.exe` under the g7test identifier), then the user's own build if they choose.
- **Parity (the spike plan's ★29–★36):** keys; a multi-line paste arrives as one paste; Shift+Enter; Ctrl+C; focus in and out; right-click copy and paste; IME; switching across 8 tabs.
- **Alerts:** a Claude session finishing in another project lights its row and shows a toast, and focus stays where it was; a permission prompt shows Needs you in the row, the pill, the bell and the tab; visiting clears Done but not Needs you; answering clears it.
- **The look:** Focus ↔ Agents; the light theme and Auto; the terminal panel's gold frame and the active tab's in both themes; the rail cards open their session on a click and with Enter, and ⋯ shows on hover and on Tab; the status bar's dot and "Connected", the full words on hover; the toast's title on two lines.
- **Windows Terminal's font:** Kaava and WT side by side at the same window size show the same columns and rows (Focus); a font size changed in WT applies when Kaava gets focus again.
- **Split and Watch only (Task 15):** Split ▾ → Side by side and Stacked, and Alt+Shift+Plus / Minus; Alt+Arrow and a click move the keyboard (the gold frame and "Typing here" follow); a paste into the typing pane while the other floods arrives whole; the lock makes a pane Watch only: typing, a paste, a right-click paste and a dropped file there send nothing, a click says "Watch only: typing is off here. Unlock to type." for 2.5 s and the keyboard stays; locking the typing pane moves the keyboard; Remove from split keeps the session running; with a Claude session in the other pane, its title still turns its glyph only when that pane types (the supervisor's spinner rule).
- **The title bar (Task 11's nine checks):**
  1. Win+Z on the focused window shows the snap layouts; hovering the maximize button shows **no** flyout (the known gap, deferred).
  2. Drag the bar to the left, right and top edges and to a corner: it snaps. Drag it off a maximized state: it restores under the cursor.
  3. Double-click the bar (the brand, the empty middle): maximize, then restore. A double-click on a button does nothing else.
  4. Resize from every edge and corner, the top edge included, at 100 %, 125 % and 150 % scale.
  5. Alt+Space with the keyboard in a terminal: the system menu opens at the window's corner (Restore, Move, Size, Minimize, Maximize, Close); Move and Size work with the arrows; Ctrl+Alt+Space still reaches the shell.
  6. Minimize and restore with the button and from the taskbar; the shown tab resumes; the middle glyph is Restore while maximized, Maximize otherwise.
  7. Close with the button: Kaava closes as with the native button, and `desktop.log` records a close request.
  8. The window keeps a 1 px border and a shadow, with rounded corners on Windows 11, in both themes.
  9. **Right-click on the bar (A2, now built):** on the brand, the Terminal label and the empty middle, the system menu opens **at the cursor**, with Restore enabled only while maximized and Move, Size and Maximize only while not; each item works (Move and Size with the arrows); a right-click on the theme button, the bell or a caption button opens nothing; Alt+Space still opens it at the corner.

### Task 17 follow-ups: the gates that did not pass, K4 and K5, and Terminal colours

The owner's list after step 1, one commit each, in this order.

**As built (1. K9's most-seen memory, `38c112e`).**
- **Investigated first.** A run of `typical` with every WebView2 process's private bytes logged every 0.5 s (read-only, by the desktop's process tree) showed the peak was neither the JS heap (6-9 MiB, flat) nor the renderer: **the GPU process**, which grew 60-80 MiB for about 8 s and fell back.
- Its timing followed the driver, not the app: with a 120 s settle the jump moved to the drive's start. Each of the driver's first steps was then run alone, 15 s apart, during a long settle: only `SystemInfo.getProcessInfo` (the `uiCdp` probe, WebView2's process times, added after Task 13) moved it, 105 → 168 MiB, back to 105 within 8 s. The probe ran just before perf-sample's first snapshot, so the snapshots counted it as the UI's most memory.
- Neither snapshot prefetch nor the WebGL atlases held the peak: the renderer stayed at 54-63 MiB, and the GPU process at 104-109 MiB between jumps, in both builds.
- **Fix:** the `typical` case (K9) no longer asks for process times (K9's `uiCdp` goes; K1 keeps it). No app change.
- **Evidence,** the same bins, 2 rounds each: the most seen **230.9-234.3 MiB** against the baseline's 244.3-248.6, the end 222.5-224.2 against 238.2-246.5. The gate series below: the most seen **228.7 against 247.1, −18.4: PASS**.

**As built (2. The split's double refit, `6870df0`).**
- `show()` fitted every tab on screen before resuming the one that came on, so opening a split reflowed the pane already shown (its width halves) before the new pane's `resume` was sent. Now what came on screen is fitted and resumed first; what stayed is fitted after that, and only if its pane is not the size it was last fitted at (`Tab.fittedTo`). A tab put into the typing pane leaves the other pane alone.
- **Test** (`splitview.test.ts`, seen failing on the code before): pane 2 fitted, `resume 2` sent, then pane 1 fitted; a tab into the typing pane fits only itself; the other pane, resized, is fitted again.
- **Mutants killed, 4 of 4:** every tab fitted before the resumes (the code before), the stayed pane always fitted, never fitted, fitted before the resume.
- **Measured** (the split series below, before and after alternated): a tab shown into a pane, claude-like 49.7 → **46.0 ms**, the flood 54.1 → **52.9 ms (still over 50)**; the split's CPU gate is unchanged by it (`splitf` **+3.08, FAIL**).

**As built (3. K7's CSS, `56f557a`).**
- `build_tokens.py` writes the app's `tokens.css` with only the `--k-*` names the app's CSS, TS, TSX and HTML use (not the generated files, not tests): 51 of 144 variables are unused, the file goes from 11.4 to 7.9 KB. `docs/design/tokens.css` and the prototype keep every token, and the contrast report still checks every token; `--check` still fails on a stale copy.
- **Tests,** seen failing first: `tokens.test.ts` (the app copy is the docs copy with only the used names; an unused token such as `--k-space-0` is absent, every used one present; the earlier per-leaf checks now run on `docs/design/tokens.css`, every token), `test_build_tokens.py` (what counts as a use; an unused token not emitted; the full copy and the report keep every token).
- **Mutants killed, 5 of 5:** tests counted as uses, the generated files counted, `keep` ignored, every duration under reduced motion, HTML not scanned (it lived at first; an HTML file was added to the test).
- **Result: 45.0 → 42.2 KB, still over 40.** Stopped there, as asked. **The next biggest cause is the chrome's own `shell.css`:** about 30 KB of the 42.2 minified (xterm.js's stylesheet about 4 KB, the pruned tokens about 5.5, `styles.css` about 2.8). Its largest sections, unminified: project states 5.6 KB, the rail 5.4, the split 4.6, the attention queue 2.9. The light tokens are also written twice (the light theme, and Auto's media query). After Terminal colours (item 5) the CSS is 42.6 KB.

**As built (4. Harness cases for K4 and K5, `a57b995`, `fca51cd`).**
- `projects` (K4): 8 sessions in 4 folders made in the run's directory: alpha and beta each a flood first (so a click on the project shows it) and a claude-like session, gamma and delta two claude-like each. The project rows are clicked in turn from alpha (`ui-perf-lib` `K4_ORDER`, 14 switches), each timed as `kaava:project`, by case: floodToFlood (6), floodToClaude (4), claudeToFlood (4).
- `storm` (K5, as the plan defines it): 20 Claude sessions in 10 folders, each changing state 10 times a second (`kaava-loadgen claude-storm`: working, idle, needs you in turn, under `KAAVA_CLAUDE_PATH`), sampled 20 s: the chrome's publishes a second, the fits, the tab state changes the page showed, the page's work over 10 s, the UI's CPU.
- `stormheld` (added): the same with each state held 332 ms (`claude-storm-held`), past the supervisor's 300 ms settle, so the changes reach the UI. At the plan's 10 a second no state holds 300 ms, the supervisor settles every change away, and the UI is told nothing: the plan's case alone would pass without testing the chrome.
- `stormq`: the same 20 sessions' output with no signals (claude-like shells), K5's comparison.
- **The baseline cannot run either:** it has no projects (Task 5) and no signals (Task 13). Both are measured on the final build only.
- **Tests,** seen failing first: `ui-perf-lib` 5 (the K4 load by folder, the case names, the order from alpha measuring each case at least 4 times, K5's 20 sessions two to a folder, folder paths) and `kaava-loadgen` 1 (the storm's states in turn at 10 a second; held 4 frames; the spinner; claude-like frames). **Mutants killed, 8 of 8.**

**As built (5. Terminal colours, `d010141`; the user approved it).**
- **Customize → Terminal colours:** Match theme (the default), Always dark, Windows Terminal's scheme. Stored as `kaava.terminalColors`.
- **The light palette** is `themes.light.terminal` (it was a copy of the dark one): background `#fcfaf5`, foreground navy, cursor `accent.deep`, a gold selection and 16 ANSI colours. `build_tokens.py --check` holds it to the dark palette's pairs (every colour and the foreground 4.5:1, also at `fx.paneDim`: brightBlack 6.39 → 4.60) and now also checks the cursor at 3:1 and that each theme's `surface.terminal` is its terminal background (no seam). In it the white slots are strong text and black is the background's family, as the dark palette's black is its background's: PowerShell's numbers (bright white) and types (white) stay readable.
- **Windows Terminal's scheme** (`wt_scheme.rs`, read-only, the font's profile and layering): `colorScheme` from the profile, else `profiles.defaults`, else Campbell; a name or `{ "dark", "light" }`; the user's `schemes` first, then WT's 16 built-in schemes, embedded from WT 1.25's `defaults.json` (read from the installed package, MIT, attributed); a missing name gives Campbell and says so; a profile's own `foreground`, `background`, `cursorColor`, `selectionBackground` win. The reply is xterm.js's theme ready to set (purple as magenta, the cursor's text the background, the selection translucent), whether it is light, and Customize's words; `terminal_font` replies it beside the font's unchanged fields, from the same one read.
- **Applying** (`main.ts`): `theme` is set on every shown terminal at once, hidden tabs when next shown (no per-frame cost), new tabs through the options; the same colours again set nothing. The panel and the panes take `k-dark` or `k-light` (a light island added to `tokens.css`'s light block, so a light WT scheme in the dark theme has light chrome) and a WT scheme's background.
- **The hint:** the first time the terminal turns light with a Claude session open, "Claude Code has its own colours: run /theme in Claude and pick a light theme." Dismissed, it is remembered (`kaava.claudeHint`) and never shown again. Kaava never edits Claude's config.
- **K7's JS:** Terminal colours first cost 1.7 KB gzip, over the +30 budget. Moving the scheme's conversion and words to Rust, one stored-choice reader for the theme, layout, ambient and colours (`storedChoice`), and smaller checks brought it to **164.465 KB, +29.98** (17 bytes under).
- **Tests,** seen failing first: Rust 12 (`wt_scheme.rs` 11, `lib.rs` 1: profile, defaults, built-in, missing → Campbell, broken files, a user scheme over a built-in, per theme, profile overrides, xterm theme and tone, the words, **no file changed by reading**, the reply's shape); `terminalColors.test.ts` 8 (the resolver per choice, per theme and Auto); `colors.test.ts` 8 with the real `main.ts` (the shown terminal set once, a hidden one when shown, the island; the same choice or scheme again sets nothing; Auto; Always dark stored and reloaded; the WT scheme, its background and words; a changed scheme on focus; **the hint once**, and not without Claude or with a dark terminal); `tokens.test.ts` 1.
- **Assertions changed, by the user's decision** (Match theme is the default): `shell.test.ts`'s two theme tests now expect the panel light in light and in Auto with Windows light (they expected a dark island); the Customize item list and `polish.test.tsx`'s count gain the three rows; two `Actions` literals gain the two actions.
- **Mutants killed, 22 of 23** (Rust 7, TS 15). One lived: the tone's threshold 0.179 → 0.18, equivalent at the tested greys.
- **Screenshots** (headless Edge, the compare bundle and the fake supervisor's recordings at their recorded size): `tc-light-match.png`, `tc-dark.png` (Always dark in light), `tc-wt-scheme.png` (Campbell, this PC's WT default, in light), `tc-customize.png`, `tc-split-light.png`.

**As built (6.)** `.gitignore` ignores `__pycache__/` (`7582363`).

**Gates after the follow-ups.**
- **Setup:**
  - Bins: `baseline-12cd364`, `look-9d5847a` (before the follow-ups; the split series only) and `look-7582363` (all six items; `fca51cd` after it changes only the harness). Every bin was given `look-7582363`'s load tools. 4 rounds, alternated round by round, `-Layout agents` (K3 also `-Layout focus`).
  - **Other load on the PC, 22:33-23:15 EST** (another agent's cargo builds and timing loops, then about 1,190 background Claude sessions from the user's episodic-memory plugin): rounds 1-3 of the main series ran then and **were run again** (01:07-01:55); the main series' numbers are those three rounds and the clean round 4. The split, K4/K5 and Focus series ran 23:39-01:07, with only a docs-only agent beside them.
  - 127 runs: 96 counted in the medians, 30 of the disturbed rounds set aside, 1 retried for the user's input; none failed by the foreground guard.

| # | Gate | Budget | Baseline | Final (`7582363`) | Verdict |
|---|---|---|---|---|---|
| K1 | `whole` | UI ≤ +0.5; overhead ≤ +0.5 | UI 5.25 (4.55-6.34), uiCdp 4.82; supervisor 2.82; overhead 8.01 | UI **5.25** (4.99-6.63), **+0.00**; uiCdp 5.25, +0.43; supervisor 2.80; overhead **7.98, −0.03** | **PASS** |
| K1 | `signals` | UI ≤ +0.5; overhead ≤ +0.5 | UI 5.21 (4.68-5.64), uiCdp 4.97; supervisor 2.74; overhead 8.15 | UI **4.88** (4.60-6.19), **−0.33**; uiCdp 5.21, +0.24; supervisor 3.15; overhead **8.18, +0.03**; 0 chrome publishes a second | **PASS** |
| K2 | Idle UI, 9 shells | ≤ +0.2 each; 0 frames and recalcs unfocused | focused 1.22 (0.83-1.66); unfocused 0.65 (0.05-1.45) | focused **1.48** (0.83-1.97), **+0.26**; unfocused **0.13** (0-0.57), **−0.52**. Over 10 s unfocused 0 frames, 0 recalcs, 0 layouts, 0 fits, 0 renders, 0.0 s task time; focused 33 frames (the caret) against 34, 0 recalcs, task time 0.01 s in both | unfocused **PASS**; focused **over by 0.06** by perf-sample, with the page doing the same work as the baseline's |
| K3 | Tab show, Agents | ≤ 50 ms each | history 20.3, quiet 25.8, flood first 47.4, flood later 37.8, catch-up 17.2; 0 of 32 over 50 | history **20.2**, quiet **24.2**, flood first **47.5**, flood later **35.8**, catch-up **18.6**; 2 of 32 over 50 (51.6 a flood first show, 50.3 a later one) | medians **PASS** |
| K3 | Tab show, Focus | ≤ 50 ms each | history 18.8, quiet 26.0, flood first 40.3, flood later 37.7, catch-up 13.0; 2 of 32 over 50 (51.8, 55.2) | history **20.1**, quiet **23.1**, flood first **42.3**, flood later **39.6**, catch-up **17.2**; **0 of 32 over 50** | **PASS** |
| K3 | A tab shown into a split pane | ≤ 50 ms | before (`9d5847a`): claude-like 49.7 (44.2-58.2), the flood 54.1 (52.4-55.4) | claude-like **46.0** (45.7-55.4), the flood **52.9** (51.1-55.7) | claude-like **PASS** by its median (1 run of 4 over); **the flood FAIL**, 1.3 ms better than before |
| K4 | Project switch, from and to a flooding project | ≤ 50 ms | the baseline has no projects: **cannot run** | floodToFlood **36.6** (29.1-55.4, 4 of 24 over 50), floodToClaude **19.6** (9.2-25.4), claudeToFlood **35.6** (30.1-49.3) | medians **PASS**; 4 of 24 flood-to-flood switches over 50 (51.6-55.4), as K3's flood shows |
| K5 | Status storm, 20 sessions in 10 projects | ≤ 4 renders a second per project; 0 fits; UI ≤ the load without signals + 0.5 | the baseline has no signals: **cannot run** | the plan's storm (10 changes a second): **0** renders a second, **0** fits, 0 state changes reach the UI (the supervisor's 300 ms settle absorbs them), UI **5.25** against **5.21** without signals, **+0.04** (uiCdp +1.57). Held past the settle (`stormheld`: 40 tab state changes a second): **3.96** renders a second in all, **0** fits, UI **17.85** against 5.21, **+12.6**; style recalcs 725 against 40 over 10 s, task time 0.41 s against 0.15 | the plan's storm **PASS**; held past the settle (a stress figure, not a gate: the user's decision): renders and fits within, UI +12.6 |
| K6 | Chrome DOM | ≤ 1 500 | 80 | **474** (403-529); 642 under `stormheld` | **PASS** |
| K7 | Bundle | JS +≤ 30 KB gzip; CSS ≤ 40 KB | JS 504.8 KB min, 134.482 KB gzip; CSS 6.1 KB | JS 601.6 KB min, **164.465 KB gzip, +29.98**; CSS **42.6 KB** (45.0 before item 3, 42.2 after it, +0.4 with Terminal colours) | JS **PASS** (17 bytes under); **CSS FAIL** |
| K9 | UI memory, 8 claude-like | private bytes ≤ +15 MiB | at the end 245.9 (238.8-248.0); the most seen 247.1 (246.1-248.5) | at the end **222.9** (220.1-227.0), **−23.0**; the most seen **228.7** (228.1-230.7), **−18.4** | **PASS** (was +46.2 on the most seen) |
| K10 | Parity | every test, assertions unchanged except by decision | | TS 1 074 (5 skipped), Rust workspace all pass. Changed by the user's decision (Terminal colours): two theme tests in `shell.test.ts`; extended by new rows: the Customize list, `polish.test.tsx`'s count; construction: two `Actions` literals; `tokens.test.ts`'s per-leaf checks moved to `docs/design/tokens.css` (item 3) | tests **PASS**; hands-on pending |
| K11 | Contrast and token use | 0 failing pairs; the lint | 0 | `build_tokens.py --check` **0 failing pairs**, both terminal palettes included, with the new cursor and seam checks; the style lint passes | **PASS** |

- **The split gate (Task 15),** each against its one-tab case in the same bin and series:
  - `splitc`: final **5.36** against `whole` 4.53, **+0.83, PASS** (before: 4.95 against 4.94, +0.01).
  - `splitf`: final **30.43** against `floodone` 27.35, **+3.08, FAIL** (before: 28.35 against 26.80, +1.55; Task 17's series: +2.64). The supervisor streams the flood at about 10 % against 4.7 % with it alone: the flood at half width makes more rows. Item 2 fits and resumes the new pane first; it does not change the steady state the sample measures, and the series' noise (±2 points on `splitf`) is larger than any effect it could have there.
- **The foreground guard:** every one of the 127 runs above had one incident, the launch, 42-105 ms. Earlier in this work, outside the counted series: a diagnostic `typical` run held it **209.4 ms** in one incident at its launch (failed, not counted; my memory pollers were running beside it), and **one run held it 2 239 ms in 4 incidents**: I started a second harness while a diagnostic one was still running, their guards each took the other's window for the user's and handed the foreground between them (failed, not counted; never repeated: every later series ran one at a time).

### The next round: K7's CSS and the storm's motion (the owner's decisions)

**As built (K7's CSS, `631d715`).**
- The app's `tokens.css` writes each theme once: `main.ts` resolves Auto and says the theme shown on `<html data-scheme>` (`paintTheme`, at start, on a theme change and on Windows' change), so the light values need no copy under `prefers-color-scheme`. `docs/design/tokens.css` and the prototype keep their own form.
- `shell.css`: the one-line cut (nowrap, hidden, ellipsis) and the centred row (flex, centre) are each one rule naming the 11 and 22 rules that used them; the Watch-only note and the Claude colours hint share their box.
- **CSS 42.6 → 39.9 KB (39 920 bytes): PASS.**
- **The look is unchanged.** Every element's computed style, `::before` and `::after` included, in 20 states (dark and light; Agents, Focus, the queue, the split, each menu and popover open) is the same before and after; the one difference is a toast's height, where its text wraps by the scenario's timing. Before/after screenshots of Agents, dark and light, are pixel-identical. The comparison page: **Layout 128 of 133**, Colour 28 of 35, States 6 of 13, the same as before.
- **Tests,** seen failing first: `tokens.test.ts` (the app copy's blocks are the docs copy's for the names used, each light value once, no `prefers-color-scheme`, no `data-theme`), `shell.test.ts` (`data-scheme` follows the theme, Auto by Windows and its change, and a reload).

**As built (the storm's motion, `fc06c58`).** The user's rule: a brief pulse when a state starts, then steady, never animating forever.
- The status model moves each project at most once per `motion.delay.arrivalGap` (3 s, a new token): its row's pulse or highlight and its tab's pulse share one gate. An arrival is still set only by its event and cleared by the next publish.
- The pill's ring plays at most once per gap, and its class lasts only while it plays; the toast keeps one element while one is up (it rises when it appears, not again for a newer toast in its place).
- **Tests,** seen failing on the code before: `status.test.ts` 2 (a storm moves a row once; not again 1 ms short of the gap, again at exactly the gap; another project not held back; the tab's pulse likewise), `Alerts.test.tsx` 2 (the ring; the toast's one element). The arrival test's Done now comes past the gap (setup only).
- **Measured** (03:28-04:25 EST, the PC quiet but for a read-only review; bin `look-fc06c58`, built from the worktree; 4 rounds alternated; 40 runs, all counted, each with one launch incident of the foreground guard, at most 99.4 ms):

  | # | Gate | Budget | Before / baseline | This round (`fc06c58`) | Verdict |
  |---|---|---|---|---|---|
  | K5 | `stormheld` (40 tab state changes a second) against `stormq` (no signals) | UI ≤ +0.5; ≤ 4 renders a second; 0 fits | `look-7582363` alternated with it: UI 17.63 against 6.81, **+10.8**; uiCdp 18.05 against 5.95; style recalcs 749 per 10 s; task time 0.43 s | UI **13.69** against 7.66, **+6.0**; uiCdp **13.37** against 6.04, +7.3; **3.92** renders a second; **0** fits; style recalcs **393** per 10 s; task time 0.34 s | a stress figure, not a gate (the user's decision): renders and fits within, UI +6.0, about half the cost gone: what is left is the 40 state changes a second themselves, drawn in the rows, tabs and rail at 4 publishes a second |
  | K1 | `whole` | UI ≤ +0.5; overhead ≤ +0.5 | baseline UI 4.93, overhead 7.84 | UI **5.03, +0.10**; overhead **7.67, −0.17** | **PASS** |
  | K1 | `signals` | UI ≤ +0.5; overhead ≤ +0.5 | baseline UI 5.07, overhead 7.85 | UI **5.27, +0.20**; overhead **8.09, +0.24**; 0 chrome publishes a second | **PASS** |
  | K2 | Idle UI, 9 shells | ≤ +0.2 each; 0 frames and recalcs unfocused | baseline focused 1.17, unfocused 0.44 | focused **1.14, −0.03**; unfocused **0.29, −0.15**; over 10 s unfocused 0 frames, 0 recalcs, 0 layouts, 0 fits, 0 renders | **PASS** |

**K7's JS after this round: 164.544 KB gzip, +30.06, over the +30 budget by 62 bytes.** The Auto attribute costs 9 bytes, saved elsewhere (`setLayout` through `remember`); the motion gate, the ring's gap and the toast cost about 60. Smaller forms of the icons and of the token palettes were tried and saved nothing after gzip. The budget is with the user.

**Merged onto main (`b19236e`: polish 2 and 3, the multi-pane layouts, Phase 1 Tasks 10-11), branch `look-k7-k5-merge`.**
- **Kept:**
  - The app's `tokens.css` with each theme once on `<html data-scheme>`. `main.ts`'s `setTheme`, which now also saves the theme to the supervisor, calls `paintTheme`.
  - The arrival-motion gate (`status.ts`, `Alerts.tsx`, `motion.delay.arrivalGap`).
- **Dropped:** `shell.css`'s merged one-line and centred-row rules. Polish 2 and 3 rewrote most of the rules they named, and main's `shell.css` is kept as it is, so the look is main's.
- **The look:** every element's computed style was compared, `::before` and `::after` included. That covers the 20 states above plus Auto, loaded under Windows light and dark and switched live to the other (24 states). The only differences are the scenario's timing, which differs between runs of either tree: which rows still carry their arrival class, and which toast is up (two toasts of different heights).
- **Bundle,** main → merged, measured the harness's way (`ui-perf.mjs bundle`, zlib level 9):
  - CSS **49 801 → 47 604 bytes** (−2 197).
  - JS 622 759 → 622 964 bytes, **gzip 171 345 → 171 438** (+93): **+36.96 KB** over the baseline.

**Recorded as known costs (the owner's decision): a flood in a split pane.** A tab shown into a split pane while it floods takes 52.9 ms (budget 50), and a split of a claude-like session and the flood costs +3.08 points of UI against the flood alone (budget +1): the flood at half width is parsed and drawn whole and makes more rows (the supervisor runs at about 10 % against 4.7 % with it alone). No work planned; revisit if the hands-on round shows lag.

### The gates on main `4ac6539` (polish 2 and 3, multi-pane layouts, Phase 1 Tasks 10-11), 2026-11-25

- **Setup:**
  - Bins: `perftest-008bf9a` (the follow-ups and the K7 CSS work up to `008bf9a`), `perftest-a3b83db` (polish 3, before the multi-pane layouts; the split series only) and `perftest-4ac6539` (main). Each was built from a clean worktree with the harness identifier `ai.kaava.desktop.perftest` and given `4ac6539`'s load tools. The harness and guard are `c8f6e44`'s. Runs were one at a time, `-Layout agents`, 4 rounds alternated round by round, and a check before each series that no cargo, rustc, tsc, vite or vitest was running.
  - **`look-k7-k5` is not in these bins.** Its commits (`631d715`, `fc06c58`, `c15654e`, `add98ac`) are not on main. So the head bin has neither the light-tokens-once CSS change nor the arrival-motion gate, and K7's CSS and K5 below are main without them.
  - **Other load:** another agent ran a `du` over a 50 000-file folder for about 2 minutes, ending shortly before 15:54 EST. The runs then (round 3 of `whole` and `signals`, 15:48-15:57) are inside their series' ranges and were kept.
  - **A second `whole` series** was run (`perf-r4-whole2`, 4 more alternated rounds). The first series' `whole` medians had the head over K1's overhead budget. Round by round, the head-minus-baseline overhead was −0.23, +1.64, −0.06 and +1.22. The second series had the head lower in every figure. The verdict uses all 8 rounds of each bin.
  - **K2 top-up:** in the main series 2 of the head's 4 `idle` runs were skipped for the user's input. Two more alternated rounds (`perf-r4-idle2`) give the head 4 counted runs and the baseline 6.

| # | Gate | Budget | Before | `4ac6539` | Verdict |
|---|---|---|---|---|---|
| K1 / E1 | `whole` | K1: UI ≤ +0.5, overhead ≤ +0.5. E1: overhead ≤ +0.3, supervisor ≤ +0.3, UI ≤ +0.2 | `008bf9a`, 8 rounds: UI 4.79, uiCdp 4.95, supervisor 3.07, overhead 7.84 | UI **4.30, −0.49**; uiCdp 4.56, −0.39; supervisor **3.11, +0.04**; overhead **7.13, −0.71** (first series alone: UI +0.34, supervisor +0.34, overhead +0.66; second alone: −0.62, −0.38, −0.90) | **PASS** on 8 rounds. The first 4 alone would fail by overhead, and the second pass by about as much the other way: the noise is ±1 point |
| K1 / E1 | `signals` (8 Claude stand-ins writing pid files, and the flood) | as above | UI 5.04 (4.24-6.68), uiCdp 5.24, supervisor 3.39, overhead 8.57 | UI **4.19, −0.85** (4.03-5.04, n=3: round 2 skipped 3 times for the user's input); uiCdp 5.06; supervisor **3.59, +0.20**; overhead **7.77, −0.80**; 0 chrome renders a second | **PASS** |
| K2 | Idle UI, 9 shells | ≤ +0.2 each; 0 frames and 0 recalcs unfocused | focused 1.33, unfocused 0.08 (n=6) | focused **1.30, −0.03**; unfocused **0.16, +0.08** (n=4). Over 10 s unfocused: 0 frames, 0 recalcs, 0 layouts, 0 fits, 0 renders. Focused: 34 frames (the caret) against 33, 0 recalcs | **PASS** |
| E2 | Idle wakeups, 9 shells (`idlewake`, 60 s) | supervisor context switches/s ≤ baseline + 1; 0 saves and 0 saver wakeups | 0.08 a second (0.07-0.08, n=3) | **0.05** (0.05-0.10, n=4). The link and watch threads add no wakeups. There is no saver yet (Task 7), so its counters were not read | switches **PASS**; saver counters **not applicable yet** |
| K3 | A tab shown into a split pane | ≤ 50 ms | `a3b83db`: claude-like 45.5 (44.1-60.6), the flood 49.0 (46.1-58.6) | claude-like **62.1** (45.4-67.5; 59.7 in the 3/4-pane series), the flood **58.5** (52.4-77.2) | **FAIL**, and a **regression of about 15 ms** (claude-like) and 9 ms (the flood) since polish 3. It is the multi-pane layouts or Tasks 10-11; not yet bisected |
| Split | `splitc`, `splitf` against `a3b83db` | the split gate: +1 against the one-tab case | `splitc` UI 4.79, supervisor 2.96; `splitf` UI 26.76, supervisor 9.99 | `splitc` UI **4.69, −0.10**, supervisor 3.20; against `whole` in the same bin (3/4-pane series) **4.76 vs 4.42, +0.34**. `splitf` UI **27.42, +0.66**, supervisor 9.84 | `splitc` **PASS**; `splitf` unchanged, still the known cost (+3.08 against `floodone`, Task 17 follow-ups) |
| K7 | Bundle | JS ≤ 134.482 + 30 KB gzip (the user's decision pending; +45 proposed); CSS ≤ 50 KB (raised by the user) | `008bf9a`: JS 612.9 KB min, 168.069 gzip; CSS 42.96 KB | JS 622.8 KB min, **171.345 KB gzip, +36.86** (+3.28 since `008bf9a`); CSS **49.80 KB** | CSS **PASS** (0.2 KB under 50); JS **FAIL** at +30, within the proposed +45 |

- **Three and four panes** (`4ac6539` only, 4 rounds, all 24 runs counted; `whole` and `splitc` in the same series):

| Case | Visible | UI | uiCdp | Supervisor | K3 (slowest pane shown) |
|---|---|---|---|---|---|
| `whole` | 1 claude-like | 4.42 (4.13-4.68) | 4.50 | 2.86 | |
| `splitc` | 2 claude-like | 4.76 (4.42-5.67) | 4.88 | 2.89 | 59.7 |
| `split3c` | 3 claude-like | 6.02 (4.92-6.29) | 5.52 | 3.12 | 60.6 (57.9-69.9) |
| `split4c` | 4 claude-like | 5.46 (4.63-7.39) | 5.47 | 2.96 | 68.8 (65.0-74.3) |
| `split3f` | 2 claude-like + the flood | 27.12 (25.9-28.3) | 26.74 | 9.45 | 82.0 (76.1-88.8) |
| `split4f` | 3 claude-like + the flood | 27.29 (25.9-29.0) | 27.07 | 9.35 | 86.6 (81.6-87.0) |

  - **CPU:** each extra visible claude-like pane costs about **0.35 points** (uiCdp, the steadier figure: 4.50 → 4.88 → 5.52 → 5.47). `split3c`'s perf-sample UI, 6.02, is the noisiest figure. The supervisor stays flat, since it sends the same output whatever is shown. With the flood in a pane, the flood is the cost: 27 points of UI and 9.4 of supervisor, the same with 2, 3 or 4 panes (`splitf` 27.42).
  - **Show time:** K3 here is the slowest pane of a layout shown all at once. It grows with the panes, 60-69 ms claude-like and 82-87 ms with the flood. That is over K3's 50 ms, which was set for one tab.
  - **Proposed gates:**
    - **CPU:** an N-pane case ≤ its one-tab case + 1 + 0.5 × (N − 2), by uiCdp. That is the split gate's +1 for two panes, then half a point a pane. Today: `split3c` **+1.02 against a budget of 1.5, PASS**; `split4c` **+0.97 against 2.0, PASS**. By perf-sample UI, `split3c` is +1.60, over by 0.1. The `f` cases ≤ `splitf` + 0.5 × (N − 2): `split3f` −0.30 and `split4f` −0.13 against `splitf`, from a different series, **PASS**.
    - **Show:** a layout shown all at once ≤ 50 ms + 10 ms a pane past the first. That is 60 for two, 70 for three, 80 for four. Today claude-like `splitc` 59.7, `split3c` 60.6 and `split4c` 68.8 **PASS**; with the flood `split3f` 82.0 and `split4f` 86.6 **FAIL**. The flood's first show is already near K3's budget alone.
  - **Four panes open all day:** not too costly in CPU. Four claude-like panes cost about 1 point of a core more than one. The flood is the expensive case with or without panes. Not measured: four panes idle (K2 is one tab), and memory with four panes.
- **The foreground guard** (`c8f6e44`): **104 runs** in the round (main series 47, split 21, 3/4-pane 24, the K2 top-up 4, the second `whole` 8) and the visibility check before it.
  - Every run was "on a monitor" for **28-91 ms** at its launch. That is Kaava's window shown by Tauri, before the guard's first poll moves it off the virtual screen. It was **in front 0 ms** in 103 of the 104.
  - **One incident:** `signals`, head, round 2, attempt 2. The user was active (699 inputs, so the run was retried anyway). 11.8 s after the launch, in the settle, the window was found in front, off every monitor. Deactivating it (hide, show without activating) did not take it out of the front, and the kill-switch stopped that run's desktop (by its PID) 11 ms later. **93.2 ms in front** in all, under the 200 ms limit. The kill-switch fired once in the round; the stop rule allowed 2.
  - How an off-screen tool window with `WS_EX_NOACTIVATE` came to the front while the user was typing is not known yet.
  - **A harness bug it showed:** after the kill, the once-a-second re-check went on reporting "came back on screen or minimized" for the dead window (169 lines) until the run's timeout. It did nothing, since `MoveAway` refuses a window that is not the run's, but it should stop once the desktop is stopped.
- Results: `%TEMP%\kaava-look\perf-r4-k12e2`, `perf-r4-split2`, `perf-r4-split34`, `perf-r4-idle2`, `perf-r4-whole2`, `perf-r4-vis` (the visibility check).

**The look's gates on main `46188b9`** (the final quiet round, 2026-11-26; the table is in the Phase 1 plan, "The final quiet round"):
- K1 against `0b4b474` PASS: `whole` UI −0.31, overhead −0.44; `signals` UI −0.14, overhead +0.20.
- K2 PASS.
- K3 into a split pane: claude-like 48.0 ms PASS (the K3 fix: 56.2 and 58.6 ms at a3b83db and 4ac6539); the flood 52.5 ms FAIL.
- The 3/4-pane gates proposed in the 4ac6539 round: all PASS. uiCdp +0.31 and +0.87 against 1.5 and 2.0; shows 48.5-69.6 ms against 60-80.
- K4 PASS by its medians: 36.2, 23.4 and 34.4 ms; 3 of 56 switches over 50.
- K6 548 PASS.
- K7 against the new baseline `0b4b474`: main JS −0.9 KB gzip, CSS +1.3 KB.

**K3 re-measured on main `24da598`:**
- **The claude-like show into a split pane:** head 58.3, a3b83db 57.4, 4ac6539 59.3 ms. Each bin's runs fall into two groups, about 42-47 and 57-61 ms, so it is over 50 for all three alike; the K3 fix did not make the head worse.
- **The flood:** the head 50.4 against 48.5 and 48.0. With the tour open (`-FirstLaunch`), the head's flood show is 48.9: the tour fix holds.

### Why a split's show was faster with the tour open (the show-speed lane, 2026-11-27)

**The question:** `split3f` and `split4f` showed 10-20 ms faster with the first-run tour open (`-FirstLaunch`). Was the tour doing something by accident that every show could get?

**The cause: a cold GPU pipeline cache, not the tour.** Every harness run had a new WebView2 profile, so the GPU process compiled each Graphite (Dawn, D3D11 FXC) pipeline the first time it drew that kind of quad.
- **The show** (traces with `gpu.dawn`, `605f8ef`, tour seen): the split's first show is the page's first draw of an image with opacity, the dimmed panes at `fx.paneDim`. Its pipeline (`PerEdgeAAQuadRenderStep + … AlphaOnlyPaintColor`) compiled for 23-27 ms during the show. Meanwhile:
  - the GPU main thread waited about 20 ms in `FinishPaintRenderPass`;
  - the new panes' WebGL setup waited 21 ms behind it in `CheckFramebufferStatus`. That is most of the 30 ms IntersectionObserver render task, against 14 ms with the tour open;
  - the catch-up landed later with it.
  - The typing pane's glow (`$1DBlur16`) compiled for another 14-23 ms near the end.
- **The tour:** its callout rises with an opacity animation, so it compiled that same pipeline at startup. A trace of the tour opened and skipped before the show caught it doing so, and that show then compiled nothing of its own.
- **Repeat shows:** in the same page, all pipelines are already compiled. Eight repeats came in at 33-46 ms with the tour open or closed, against 67-94 ms (traced) for the first.
- **A profile that has run Kaava before** keeps the pipelines on disk (`GPUPersistentCache\DawnGraphiteCache`), and each loads in about 0.3 ms. A user pays the compile once per new profile, or after a WebView2 update, not once per launch. So there is nothing in the app to fix: no visible-change-free warm-up would help a returning user.

**The harness fix** (`7fa72ab`): `-GpuCache warm`, the default.
- Each bin keeps the GPU caches of its last run in `<bin>\gpu-cache`, and its next run starts with them. They are copied once the run's own WebView2 processes have exited.
- A bin with no caches yet gets a warm-up run first. It goes under `<out>\warmup` and is never counted.
- `-GpuCache cold`, or a bin folder's `gpu-cache-mode.txt`, measures a new profile's first launch.
- Traces now also record `blink.user_timing` (the measures) and `gpu.dawn` (the pipeline compiles), and each run records `gpuCache`.

**Measured** (`605f8ef`; same-series medians, 3 rounds each, all runs counted, the user idle):

| Series | `split3f` | `split4f` | `splitc` | `splitf` |
|---|---|---|---|---|
| Cold, tour seen (the old harness) | 78.9 / 75.1 | 89.0 / 98.3 | 58.1 | 47.5 |
| Cold, tour open | 69.4 | 85.2 | | |
| Warm, tour seen (the new default) | 69.7 / 58.8 | 69.2 / 88.3 | 28.0 | 72.1 |
| Warm, tour open | 66.7 | 74.1 | | |

- **The first series** (four bins alternated) used a fixed seed cache. Warm and tour seen is level with warm and tour open: once the cache is warm, the tour gives nothing more.
- **The second figures** come from later series with the carried-over caches, warm and cold alternated.
- **`splitf` with warm caches:** 72.1 is 2 runs of 72-74 and one of 43.4, while cold had two of 47 and one of 99. These runs fall into two groups about one frame apart, as K3's re-measure found, so 3 rounds cannot separate the two settings here.
- **No idle or CPU cost** (the harness fix changes no app code). `whole` uiCdp: warm 5.12, cold 4.68. K2 focused UI: 1.19 against 2.02; unfocused: 0.16 against 0.26. The split cases' uiCdp are level, within 1 point.
- **A series run while another lane built or ran its tests** read 20-50 ms high on every show. It is not counted here. Series need a quiet machine as well as the lock.

### K7 after the bundle trim (the bundle-trim lane, 2026-11-26)

**How it is measured now:** `pnpm k7` (`apps/desktop/scripts/k7.mjs`) builds into a temporary folder and prints every size, gzip level 9, in KB of 1 000 bytes, and exits 1 if one is over its budget. `src/k7.test.ts` runs the same build (about 0.5 s) in `pnpm test`. It holds the same budgets, and it checks which modules stay out of the main bundle. The budgets are: main JS (`index-*.js` alone, as the lanes measured it) ≤ 190 KB (raised from 180 by the user on 2026-11-27); main CSS ≤ 50 KB; each lazy chunk measured alone under its plan's cap (Collision 5, Usage 6, ReviewCard 8, Timeline 6, BuildMap 12, Start 3), or 6 KB where its plan set none. Vite's own reporter reads about 1 % higher than gzip level 9.

| Measure | Before (`c92b746`) | After |
|---|---|---|
| Main JS (`index`) | 184.97 KB | **179.22 KB** |
| First load (`index` + Preact's `jsxRuntime`, 5.72) | 190.68 KB | 184.93 KB |
| Main CSS | 49.98 KB | **45.51 KB** |
| `Collision` | 4.97 | 4.99 |
| `Composer` | 2.62 | 2.64 |
| `ReviewCard` / `Timeline` / `BuildMap` / `Usage` | 5.78 / 4.04 / 5.55 / 5.41 | 5.79 / 4.04 / 5.55 / 5.43 |
| `Peek` / `SpyDetail` / `RepoDetail` / `Tour` / `Start` / `playbooks` | 3.47 / 1.06 / 1.32 / 3.27 / 0.46 / 0.60 | unchanged (`Start` 0.47) |
| New: `RadarLines` / `collisionViews` / `composeLogic` / `alerts-css` | — | 1.77 / 1.25 / 1.45 / 1.46 |

**What moved:**
- **Tauri's `Window` class** (`@tauri-apps/api/window`, with `dpi` and `image`): −3.0 KB. `src/appwindow.ts` makes main.ts's six calls on the same commands (`plugin:window|…`, and the event plugin's `listen` aimed at this window), under the same permissions.
- **The radar's lines** go to the `RadarLines` chunk: the rail card's line, the queue's Collisions group, the pill's count and the strips' placer (`collisionStrip.ts`). `state/collisionViews.ts` (the `collisionViews` chunk, shared with the banner's) takes what they show: `bannerFor`, `railLineFor`, `queueItems`, `offered`, `fileName`, and Interrupt's `refusedWords`. main.ts loads the chunk with the first collision; until then the rail, the queue and the pill draw nothing of the radar. The tab's word (`collides`) and the paced book (`collisionFeed`) stay in main. The line's CSS (`radar.css`) goes with the chunk. This saved 1.5 KB of JS and 0.3 KB of CSS.
- **The composer's words and field logic** go to `state/composeLogic.ts`: the templates, `applyMode`, the receipts' and groups' words, and Mode, To and Send. Only the lazy chunks import the module, and evaluating it gives every composer its logic. `state/compose.ts` keeps the signals and what main calls: summon, Ask for changes, a Start chip, the receipts, Cancel and Send now. This saved 0.9 KB.
- **The toast's and the attention queue's CSS** go to the `alerts-css` chunk (CSS only; `toast.css`, `queue.css`): −2.1 KB of CSS. The toast's two-line title (the polish pass's override) is merged into `.toast b`. The queue's frame rule stays in `shell.css` (`Popover.test.tsx` holds its caps). Their JS stays in main: the tests open them synchronously, and the toast's region is a live region that must be in the page.
- **No modulepreload polyfill** (`build.modulePreload.polyfill: false`): WebView2 preloads modules itself. This saved 0.3 KB.

**Preloaded on idle:** only `alerts-css`. main.ts requests it once, in the first idle time after startup. The toast and the queue also request it as they show. Every other chunk loads on first use. `src/lazy.main.test.ts` checks this: the radar's chunk is absent until a collision; the composer's logic until Message team; `alerts-css` until the idle time or the first toast. No new timer was added.

**Mutants (9, all killed):** RailCollision statically in main; Tauri's `Window` back in main; the radar loaded at startup; `alerts-css` loaded at once and not on idle; `alerts-css` never preloaded; the toast never asking for its CSS; the rail ignoring the loaded chunk; the composer's logic never given; `blocked` coalescing a null (not blocked) into "loading".

**Not done, for a later lane:**
- Customize, the split menus, the brief and the queue's JS (about 3 KB gzip together). main-level tests open them synchronously, so they stay in main unless those tests wait.
- WebGL's addon (about 30 KB gzip). It is the first paint's renderer.

---

## Size

| Tasks | What | Estimate (focused days) |
|---|---|---|
| 0 | harness and baseline | ≈ 1 |
| 1, 2 | tokens; `cwd` | ≈ 1 |
| 3 | research (with the user's prompts) | ≈ 1 |
| 4, 5 | status and project models; shell and store | ≈ 2–3 |
| 6–10, 12 | the chrome and the keys | ≈ 3–4 |
| 11, 14 | title bar; WT font | ≈ 1–2 |
| 13 | signals in the supervisor | ≈ 1–2 |
| 15 | split | ≈ 2 |
| 16 | comparison page | ≈ 1–2 |
| 17 | gates, hands-on, docs | ≈ 1 |

The chrome (Tasks 5–12) can start before Task 3 ends: the status model's fallback path works with today's `exited` and `activity`, and Task 13 only adds facts.

---

## Risks

1. **The chrome resizes the terminal.** A count or word that changes width, a scrollbar appearing, or a font loading late would change the stage and refit (and, for the shown tab, send a resize to the PTY and reflow it). *Mitigation:* fixed grid tracks, `contain` on every chrome region, Segoe UI Variable (installed, no late font), and the `fit` spy and `kaava:fit` marks in Tasks 5, 8 and K5.
2. **Hidden panes are hidden the one way that pauses xterm.js.** Phase 0 measured `visibility: hidden`, off-screen and `content-visibility` as worse than `display: none` with the patch. *Mitigation:* the shell never hides a pane any other way; split panes are shown, not hidden.
3. **False "needs you" teaches the user to ignore alerts.** *Mitigation:* Task 3's rule (no false positive in any working recording), standard sequences before screen text, and the model never guessing without signals.
4. **Claude Code changes what it prints.** Titles and screen text change between versions. *Mitigation:* prefer OSC 9;4 and bells; the recordings name their Claude Code version; a rule that stops matching degrades to the no-signals fallback (Done and Failed from exits only), never to a wrong Needs-you. Re-record when Claude Code updates and a test fails.
5. **Protocol drift with kaava-native.** *Mitigation:* additive only, behind `welcome.features`, opt-in per connection (`watch_signals`), and a test that a v1-shaped `SessionInfo` still deserializes.
6. **WebView2 paint costs.** Large box-shadows, gradients and opacity over a WebGL canvas. *Mitigation:* shadows and the ambient light are static and repaint only on focus or theme change; no `backdrop-filter`, no infinite animation (lint, Task 1); K2's 0-frames check.
7. **Weakened tests.** The fixture change in `main.test.ts` and the move to a Preact tab row could quietly weaken parity tests. *Mitigation:* the tab row stays imperative with the same classes; the fixture becomes the real `index.html`; assertions unchanged; reviewed in Task 5.
8. **Frameless window side effects** (Task 11): snap, resize borders, DPI, the minimize handling. *Mitigation:* the user's answer to Q1, the hands-on list, and Task 10 works without it.
9. **Split view breaks the one-shown-tab assumptions** in pause, prefetch, WebGL release and `focus`. *Mitigation:* "shown" becomes an explicit set with its own tests, Watch only enforced before input reaches the session, and the split gate.
10. **Stopgap `localStorage` diverges from Phase 1's SQLite.** *Mitigation:* few keys, all `kaava.`-prefixed and listed in Decision 7, migrated once in Phase 1.

---

## Deferred to Phase 1 and later

| Surface (DESIGN) | Why not now | Where it goes |
|---|---|---|
| Layout, split arrangement and Previews remembered **per project** (§4, §7b) | needs persisted layout state; one global preset is kept in `localStorage` meanwhile | Phase 1: persistence, "layout restore". **Closed:** each project's own split and preset (`e142a7a`), kept across a relaunch (Phase 1 Tasks 4 and 6) |
| Projects with no live session beyond the 10 recent folders; project grouping, worktrees, binders | needs the project model research | Phase 1: "R: project model", binders |
| Done / Failed alerts surviving a UI reload or reboot | alerts live in the UI's memory; nothing about sessions is stored | Phase 1: persistence |
| Window size and position restored | found in the hands-on test; part of layout restore | Phase 1. **Closed:** Phase 1 Task 5 (gate E15) |
| Lead / subagents / teammates, progress "2/5", Team Controls in the rail (§2, §8) | needs Claude's transcripts, read-only | Phase 1: "R: Claude Code sessions" (Spy) |
| Disconnected / resumable banner and Resume (§8, terminal panel) | needs session recovery | Phase 1: session recovery. **Closed in part:** Resume, Fork, Choose conversation… and the brief on an ended Claude tab (Phase 1 Tasks 11 and 12); no banner |
| **Build Map** and its header chip (§7d) | needs the plan file watcher (`docs/BUILD-PLAN.md`, decided row 19), git and test results per project | Phase 1, with binders |
| Collision banner, Isolate this session, the checkout chip (§7c) | detection needs the Spy; worktrees need the repo-safety research | Phase 0 "R: repo safety", then Phase 1 |
| Three- and four-pane splits, pane resize | Q2 scopes split to two panes | Phase 1: tabs and splits. **Closed:** three- and four-pane splits (`b743f47`); pane resize still to come |
| Peek and the preview grid (§6) | need a screen subscription at ≤ 4 fps (a new protocol message, the supervisor already holds every screen) | the step after this one |
| Command palette, Insert panel (§9) | nothing built here is reachable only through them | with Customize's next rows |
| Team message field, Start, plan preview, Strategy Studio (§3, §5) | need agent-team routing and playbooks | later, after transcripts |
| Dev preset and the inspector; the top bar's Conversation / Code / Preview / Files / Changes (§2, §4) | no data source yet | later |
| Status bar branch, sync, build, tests, usage | need git and test reporting | Phase 1 binders |
| Sound and OS notifications (§7) | off by default anyway | later, Customize → Notifications |
| Forced colours / high contrast (§10, "to build") | not needed for the gates; checked once the chrome settles | the step after this one |
| Mockup import into any project (the user's idea, in full) | needs binder import | Phase 1 binders |
| **Known cost:** a flooding session shown in a split pane: 52.9 ms to show it (K3, budget 50), +3.08 UI points against the flood alone (the split gate, budget +1) | the flood at half width makes more rows, all parsed and drawn; the supervisor streams it at about twice the CPU | recorded by the owner; revisit after the hands-on round if it lags |
| **Known gap:** the Snap Layouts flyout when hovering the maximize button (Task 11, Q1's known loss; Win+Z, drag-to-edge snapping and the system menu all work) | Windows shows the flyout only for a window that answers `WM_NCHITTEST` with `HTMAXBUTTON` over its maximize button; Kaava's button is in the webview, which takes the hit test. The likely route: a subclass of the window procedure (or WebView2's non-client region support) answering `HTMAXBUTTON` over the button's rectangle, as the page reports it, and the click then handled as Windows' own maximize. It needs care with the WebView2 child window and hands-on checks at every scale | deferred by the owner; after the hands-on round |

**Decided 2026-11-26** (the user: "whatever you think is best"):
- **K3 revised:** each case's median show ≤ **60 ms** and ≤ the older bins' median **+ 5 ms** in the same series. Every bin's claude-like show falls in two groups (about 42-47 and 57-61 ms) whatever the code, so a 50 ms cap on a 4-round median passes or fails by which group the rounds land in. Single shows over 60 ms are still reported.

**Decided 2026-11-27** (the user): the K7 main-JS budget is **190 KB** gzip (was 180; main was at 179.95). Per-plan caps and lazy chunks stay the rule; the headroom is for the next features, not a reason to stop lazy-loading.

**Measured 2026-11-28 (quiet round)** (main `bf1b317`, bin `perftest-bf1b317`; conditions as in the Spy plan's Task 13, "Measured 2026-11-28 (quiet round)"; 4 rounds, tour seen, GPU caches warm, the bins alternated, the order flipped each round):

| Case | Budget | `a3b83db-hw` | `4ac6539-hw` | Head `bf1b317` | Verdict |
|---|---|---|---|---|---|
| K3 `splitc` (a claude-like tab into a split pane) | median ≤ 60 ms and ≤ the older bins' + 5 | 32.4 (29.8-36.3) | 32.9 (27.4-35.3) | **31.5** (30.0-33.9) | **PASS** |
| K3 `splitf` (the flood into a split pane) | the same | 44.3 (39.7-47.7) | 43.4 (41.8-46.6) | **43.7** (41.6-49.8) | **PASS** |
| `split3c` (One + two, claude-like) | ≤ 70 ms; ≤ the older bin + 5 | | 41.6 (40.0-45.8) | **45.2** (41.5-47.6), +3.6 | **PASS** |
| `split3f` (One + two, with the flood) | ≤ 70; + 5 | | 55.2 (54.1-59.6) | **59.3** (55.9-61.6), +4.1 | **PASS** |
| `split4c` (the grid, claude-like) | ≤ 80; + 5 | | 50.2 (45.9-56.7) | **52.3** (46.0-57.7), +2.1 | **PASS** |
| `split4f` (the grid, with the flood) | ≤ 80; + 5 | | 67.2 (64.2-74.5) | **69.9** (68.0-72.6), +2.7 | **PASS** |

- **Every bin showed faster than in earlier rounds,** older bins included:
  - the claude-like show by about 20 ms (53-58 at `4a11aae`);
  - the flood by about 4 ms;
  - `split3f` and `split4f` by 15-17 ms (76.4 and 84.9 at `4a11aae`).
- **No single counted K3 show was over 60 ms.** The only ones near it (56 and 59.6) were warm-up runs, not counted. The bimodal 42-47 / 57-61 ms groups didn't appear, with every bin's GPU caches warm from its own earlier runs.
- **The pane CPU** (uiCdp, head against `4ac6539-hw`): `split3c` 4.47 against 4.52; `split4c` 4.82 against 4.80; `split3f` 25.20 against 24.82; `split4f` 25.55 against 25.33. All level.
- **Results:** `%TEMP%\kaava-quiet\perf-k3`, `perf-panes`.

**Measured 2026-11-29 (overnight round)** (main `8c98829`, bin `perftest-8c98829`; conditions as in the Spy plan's Task 13, "Measured 2026-11-29 (overnight round)"; one round of each, `bf1b317` and the head alternated, to catch a regression):

| Case | Budget | `bf1b317` | Head `8c98829` | Verdict |
|---|---|---|---|---|
| K3 `splitc` | ≤ 60 ms and ≤ the older bin + 5 | 26.8 | **29.2** (+2.4) | **PASS** |
| K3 `splitf` | the same | 45.2 | **45.0** | **PASS** |
| `split3c` | ≤ 70; + 5 | 39.3 | **45.4** (+6.1) | **PASS on the cap**; +6.1 over the old bin's one show (one round each; last round's medians were 45.2 against 41.6) |
| `split3f` | ≤ 70; + 5 | 58.6 | **55.6** | **PASS** |
| `split4c` | ≤ 80; + 5 | 53.4 | **46.8** | **PASS** |
| `split4f` | ≤ 80; + 5 | 70.7 | **68.2** | **PASS** |

- **The pane CPU** (uiCdp, head against `bf1b317`): `split3c` 4.50 against 4.70, `split4c` 4.87 against 4.88, `split3f` 25.82 against 25.10, `split4f` 25.39 against 25.67. All level.
- **`split3c`:** a single show each, and the head's 45.4 is its own last-round median (45.2). The old bin's 39.3 is its fastest yet. One round can't hold the "+ 5" either way; the 4-round medians last time passed.
- **K7** (`pnpm k7`): main JS **186.71 / 190 KB**, CSS **46.29 / 50 KB**: **PASS** (the Spy plan's Task 13 lists the chunks).
- **Results:** `%TEMP%\kaava-overnight\perf-regress`.

**Measured 2026-11-30 (overnight round)** (main `3b3125c`, bin `perftest-3b3125c`, against `perftest-e292a06`; the method, noise and folders are in the Spy plan's Task 13, "Measured 2026-11-30 (overnight round)"; one round, the two bins alternated):

| Case | Budget | `e292a06` | Head `3b3125c` | Verdict |
|---|---|---|---|---|
| K3 `splitc` | ≤ 60 ms and ≤ the older bin + 5 | 46.8 | **45.6** | **PASS** |
| K3 `splitf` | the same | 42.3 | **44.9** (+2.6) | **PASS** |

- The pane CPU (uiCdp): `splitc` 4.33 against 4.43, `splitf` 26.10 against 25.38: level. K7: main JS **187.76 / 200 KB**, CSS **46.33 / 50**: **PASS**.
