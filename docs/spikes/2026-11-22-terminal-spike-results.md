# Phase 0 · Experiment 1: terminal spike results

These are the results of the hands-on pass (plan Task 13), run on 2026-11-23 on the user's Windows 11 PC (build 26200).
- **Build tested:** `target\debug\kaava-desktop.exe` at commit `32236c5`.
- **Console host:** the inbox ConPTY (System32 `conhost.exe`).
- **Comparison terminal:** Windows Terminal 1.25.3131.0.

Status: **in progress.** Shift+Enter is fixed (`72de85a`): sessions now run under Microsoft's bundled OpenConsole 1.25, the same console host as WT, with WT's Kitty keyboard encoding. Hidden tabs no longer cost the UI anything worth counting (2026-11-23). Under the WT comparison's load, Kaava's overhead is now 18-20 % of a core against WT's 26 % (it was 60 %). Hidden tabs now stream while light, so programs started and switched away from get their terminal queries answered (see below). Remaining: a hands-on pass of the new build (★17/★18 by the user), VS Code, and row 27, which the user chose to skip for now.

## Gate rows (★)

| # | Check | Result | Notes |
|---|---|---|---|
| ★1 | Truecolor + box drawing | PASS | Matches WT side by side |
| ★2 | Streaming + typing latency | PASS | |
| ★3 | Resize | PASS | |
| ★4 | Ctrl+C | PASS | |
| ★5 | Esc | PASS | |
| ★6 | Permission prompt | PASS | |
| ★7 | Copy / paste | PASS | |
| ★11 | Survival | PASS | Killed the UI mid-conversation and relaunched it. Tabs returned with their history, and Claude answered a new prompt. The supervisor (pid 66472) survived 4 UI kills and relaunches, plus Alt+F4 |
| ★14 | Claude config parity (`/mcp`, `/status`) | PASS | |
| ★15 | Desktop access | PASS | |
| ★16 | Fresh environment | PASS | A user variable set after Kaava started appeared in a new tab. `TERM_PROGRAM=kaava`, no `TERM`, no `WT_SESSION`, and no `CARGO_*`/`TAURI_*`/`CLAUDECODE`/`CLAUDE_CODE_*`/`npm_*` variables. Checked by Claude through a fresh supervisor session, and the probe variable was removed afterwards |
| ★17 | Speed budgets | **PASS vs WT (measured headless-driven; hands-on pending)** | Echo latency passes everywhere (p95 ≈ 0.25 ms). Under identical load (9 tabs, one flooding at 3.7 MiB/s, a claude-like one shown) Kaava's overhead was 60 % of a core against WT's 26 %, mostly WebView2 parsing the hidden flood. With hidden tabs paused it is **18-19 %** (renderer 1-1.5 %, supervisor 15 %); with light hidden tabs streaming again (so their queries are answered live) **18-20 %** (renderer 1.5-2.7 %). Still over the plan's flat 10 % budget under a flood: what is left is the supervisor reading ConPTY's ~61 000 small writes a second (see below). VS Code is not measured yet (the user's live sessions are there) |
| ★18 | Feel under load | PASS | With 8 claude-like tabs and 1 flood tab hidden, typing felt "snappy" and tab switching was immediate |

## Other rows

| # | Check | Result | Notes |
|---|---|---|---|
| 8 | Shift+Enter | **PASS (after fix)** | It failed on the inbox ConPTY. After bundling OpenConsole 1.25 and adding the Kitty keyboard protocol (`72de85a`), Shift+Enter makes a new line in Claude, confirmed by the user by hand |
| 9 | Unicode widths | PASS | |
| 10 | Shell tab | PASS | |
| 12 | `/exit` + × | PASS | |
| 13 / 27 | Stop / supervisor gone | skipped | The user chose to skip it for now |
| 20 | Replay under typing (~9 tabs) | PASS | "Almost instant." é and a Win+. emoji typed during the replay each arrived exactly once |
| 21 | Hidden flood resync | PASS | The flooded tab caught up and streamed with no repeated resets |
| 23 | Paste paths | PASS | Ctrl+V, Ctrl+Shift+V, Shift+Insert and right-click all paste; right-click with a selection copies |
| 24 | Tab-switch churn | PASS | |
| 25 | Bottom row + hard resize | PASS | |
| 26 | Single instance | PASS | The second launch brings the existing window forward. The debug build briefly flashes its console window (see the findings) |
| 28 | Links | PASS | Ctrl+click opens the browser; a plain click does nothing |
| keys | Ctrl+R (PSReadLine search) | PASS | It reaches the shell, and WebView2 doesn't reload |
| keys | F5, Ctrl+F, F12 | PASS | Nothing browser-like happens |
| keys | Alt+F4 | PASS | Closes Kaava; the sessions survive |
| keys | Ctrl+P | PASS | `^P` in PowerShell and Anaconda Prompt, the same as WT; in Claude it recalls the previous prompt |
| keys | Ctrl+Break | PASS | In Claude it exits cleanly and prints `claude --resume <id>`, which is Claude's own behaviour |
| vis | Flood in the visible tab | PASS | Ctrl+C stops it, with no flicker |

## Findings

1. **Shift+Enter: native-parity gap, now FIXED (`72de85a`).**
   - WT 1.25 implements the Kitty keyboard protocol. Its bundled OpenConsole passes Claude's `CSI ? u` / `CSI > 5 u` through to WT, WT sends Shift+Enter as `ESC[13;2u`, and OpenConsole hands those bytes to the app unchanged.
   - The inbox conhost answers DA1 itself, so Claude never sees a Kitty reply, and it drops raw Kitty input.
   - The fix:
     - bundle Microsoft.Windows.Console.ConPTY 1.25.261109001 (MIT, Microsoft-signed; approved by the user);
     - track Kitty flags in the supervisor;
     - add a frontend Kitty encoder ported from WT.
2. **Debug build opens a console window**, and closing it closes the UI (the sessions survive). The fix makes the desktop exe a GUI-subsystem program in debug builds too.
3. **Console host that outlived its session: probably not a leak.** The console host of the very first session (started 07:29:14) stayed alive with no child process after that Claude session exited via Ctrl+Break and its tab was closed. Console hosts from later sessions were cleaned up. It went away when the supervisor was stopped. The review could not reproduce a leak under either host. The likely explanation is the supervisor's own hidden console (`conhost.exe 0x4`, created by `CREATE_NO_WINDOW`), which lives as long as the supervisor does.
5. **A detached GUI app survives a session.** `dotflow.exe`, started from a load-test shell, kept running after `stop`, as a detached program would after closing a WT tab. It was left alone.
4. **The sampler misattributes WebView2.** `perf-sample.ps1` counts the UI's `msedgewebview2.exe` processes under "Programs" instead of "UI".

## Speed (measured on the user's PC, 9 hidden busy tabs: 8 claude-like + 1 flood at ~3.7 MiB/s, 30 s)

| Process group | CPU (% of one core) | Memory |
|---|---|---|
| Supervisor | 26.6 % | 23 MiB working set, 16 MiB private ✅ (budget 86 MiB) |
| Kaava UI (WebView2 renderer, misattributed in the sampler) | ~46 % | ~227 MiB working set for the main renderer |
| Flood tab's console host (workload, same in WT) | 52 % | |

- **Overhead gate:** under a 3.7 MiB/s flood, Kaava's own overhead is far above the flat 10 %-of-a-core budget. The hidden tab's output still has to be parsed to keep its terminal state current.
- **The meaningful comparison** is WT and VS Code on identical load. It is pending, and will be run after the ConPTY rebuild.
- **Headless benchmarks** (plan Task 12 table): echo p95 ≈ 0.2–0.3 ms idle, under flood and with 20 sessions.

## Speed comparison on identical load (2026-11-23, user's PC, 60 s each)

Load in each terminal: 8 `kaava-loadgen claude-like` tabs and 1 `flood` tab (about 3.7 MiB/s), all hidden but one. The workload itself (OpenConsole about 49 %, the flood generator about 31 %) was the same in both runs.

| | Windows Terminal 1.25 | Kaava debug build | Kaava release build |
|---|---|---|---|
| App overhead CPU (% of one core) | **25.9** (WindowsTerminal.exe) | 73.2 (UI 41.0 + supervisor 32.2) | **59.7** (UI 40.7 + supervisor 18.9) |
| Of which: WebView2 renderer | n/a | 35.4 | 35.8 |
| App working set / private, MiB | 160 / 206 | 582 / 369 | 561 / 355 |
| Supervisor private, MiB | n/a | 16.4 | 16.5 ✅ |

Where Kaava loses: the WebView2 renderer parses the hidden flood tab's output in xterm.js (about 36 % of a core). WT parses hidden tabs as well, but in native code. The memory gap is mostly WebView2's fixed baseline.

### After the fix: hidden tabs are paused (2026-11-23)

The UI no longer receives or parses a hidden tab's output. Hidden tabs are *paused* in the supervisor (a new, optional `pause` / `resume` in the protocol), which tells them only that new output came (a dot on the tab) and when the session ends, and answers the terminal queries in their output itself. A tab being shown is caught up atomically: with only the output it missed when the scrollback still holds it (its terminal is kept), else with the whole scrollback. Plan Task 8, "As built: hidden tabs are paused".

Measured on this PC with release builds before (`42b7c56`) and after, each run in its own scratch state and WebView2 profile beside the user's Kaava; same load as above; CPU over 60 s, two rounds.

| % of one core | Before | After | Windows Terminal 1.25 |
|---|---|---|---|
| WebView2 renderer | 32.8 / 32.9 | **1.5 / 1.1** | n/a |
| Other WebView2 + desktop exe | 6.5 / 6.4 | 2.2 / 1.8 | n/a |
| Supervisor | 19.9 / 19.2 | 15.5 / 15.0 | n/a |
| **Kaava overhead** | **59.2 / 58.5** | **19.2 / 17.9** | **25.9** |
| Renderer working set | 215 MiB | 105 MiB | |

The workload (OpenConsole about 50 %, the programs about 30 %) was the same in every run. What remains is the supervisor taking in ConPTY's output: OpenConsole writes one line per write, about 61 000 reads a second for this flood, and that is what the 15 % pays for (14.5 % with no UI at all). Reading less often would cut it to 2-4 %, but ConPTY's pipe holds only about 4 KiB, so it slows the program down (by 18-63 % in the tries): not adopted. A larger pipe needs Kaava to create the pseudoconsole itself (a Phase 1 candidate).

### Review: hidden tabs stream while light (2026-11-23)

Pausing every hidden tab had a cost. A program started and switched away from during its first second or two (Claude Code, nvim, fish, a WSL distribution) had its terminal queries answered by the supervisor, which can answer only a few: no cursor position, no colours, no DA2, XTVERSION or DECRQSS, and every DECRQM "not recognized". Now a hidden tab is held only while its session writes heavily: over 128 KiB/s, with bursts of 64 KiB, and for 1 s after. Otherwise it streams and its own terminal answers. A new session streams for its first 2 s whatever it writes. A held tab is caught up by itself once its session is light again. A flooding hidden tab still gets the supervisor's limited answers until the headless terminal exists; that is accepted. Plan Task 8, "As built: hidden tabs stream while light".

Measuring it found a bug in xterm.js 6.0.0: a hidden terminal re-rendered every row each time its output scrolled, measuring every glyph in its hidden pane. With 7 hidden claude-like tabs streaming, that cost the renderer 6 % of a core. Kaava now carries a small patch to xterm.js for it (to be reported upstream). Hidden tabs' output is also merged into a few messages a second, except output with a query in it.

| % of one core | Every hidden tab paused | Light hidden tabs stream (as built) | Windows Terminal 1.25 |
|---|---|---|---|
| WebView2 renderer | 1.1-1.4 | **1.5 / 2.7 / 1.5** | n/a |
| Supervisor | 13.3-15.5 | 14.6 / 14.7 / 15.6 | n/a |
| **Kaava overhead** | **15.8-19.1** (6 rounds) | **18.0 / 20.0 / 18.7** | **25.9** |

The first build of the policy, before those two fixes, measured 22-25 %.

**Tab switch, click to a caught-up, drawn screen** (real WebView2, measured in the page):

| Switching to | ms |
|---|---|
| A Claude-like tab hidden for seconds to a minute (catch-up, 1.5-61 KiB) | **17-26** |
| A tab restored hidden, first show (whole replay, 52 KiB) | 25 |
| A quiet tab with a full 4 MiB scrollback, first show | 94-118 |
| The tab flooding at 3.7 MiB/s (whole 4 MiB replay) | 91-101 |

Typing during a replay is not held back. The whole-replay cases go away with the headless terminal in the supervisor (next task), which replaces the replay with a screen snapshot.

Also found and fixed: `pnpm tauri build` (release) did not rebuild `target\release\kaava-supervisor.exe` or copy the bundled ConPTY next to it, so a release build would have shipped a stale supervisor on the inbox conhost. The cause: `prepare-supervisor.mjs` took `TAURI_ENV_DEBUG === 'false'` to mean a release build, but the Tauri CLI sets that variable only for debug builds (`true`) and leaves it unset for a release one. It now decides from the Tauri CLI's other variables (and takes `--release` / `--debug`), with a test, and a real release build was checked to rebuild the supervisor and put both ConPTY files beside it.

## Final measurements: the headless terminal in the supervisor (2026-11-24)

**In short:** the supervisor now keeps a full copy of every tab's terminal, and tabs show fast. Every tab shows in under 50 ms: a tab with 10 000 lines of history in about 13–15 ms (it was 85–118 ms), the flooding tab in 27–48 ms. Under the Windows Terminal comparison's load, Kaava costs 20.5–20.7 % of a core against Windows Terminal's 25.9 %. With 8 Claude-like tabs and no flood it costs 4–6 %, and with nothing happening about 1 %, all of it the UI. Twenty tabs, each with 10 000 lines, hold 78 MiB in the supervisor. Typing latency is unchanged at about 0.3 ms.

The cost is a fast stream of short lines in a hidden tab. Keeping that tab's terminal costs about 3.7 points of a core for the test-runner flood, against a budget of 3. For a real `yes` it costs about 35 points, and the program writes 17 % slower.

Measured on this PC with release builds, each in its own scratch state and WebView2 profile, beside the user's Kaava. The Windows Terminal figures are the ones above (same PC, same load). Details and every round are in `docs/plans/2026-11-23-headless-vt.md`, Task 12's "As built".

**Whole app, % of one core** (60 s, tabs at 160x45, tab 1 shown, the rest hidden):

| Load | Kaava UI | Supervisor | Kaava overhead | Windows Terminal 1.25 |
|---|---|---|---|---|
| 8 claude-like + 1 flood (~4.6 MiB/s) | 3.4 / 3.5 | 17.3 / 17.1 | **20.7 / 20.5** | **25.9** |
| 8 claude-like, no flood | 3.7 / 5.0 | 0.6 / 0.8 | **4.3 / 5.8** | not measured |
| idle: 9 shells at their prompt | 1.5 / 0.9 | 0.0 / 0.0 | **1.5 / 0.9** | not measured |

- **Memory:** Kaava's working set is 430 MiB and its private bytes 248–252 MiB, against Windows Terminal's 160 / 206 MiB. The supervisor's share is 19 MiB; the rest is mostly WebView2's fixed baseline, as before.
- **Kaava over time on the first load:** 59.7 % (hidden tabs parsed in the UI), then 18–20 % (hidden tabs paused, supervisor 15 %), now 20.5–20.7 % with the engine (supervisor 17 %).

**Supervisor CPU added by the engine** (the plan's gate G1: at most +3 points; engine on against the same build with the engine not fed, median of 4 rounds):

| Load | Added | Result |
|---|---|---|
| the echo bench's flood (a fast client takes everything) | +1.8 (19.1 vs 17.3) | PASS |
| 8 claude-like + 1 flood, no client attached | +3.7 (17.2 vs 13.5) | **FAIL**, by 0.7 |
| `yes` in a shell, through ConPTY (16.1 MiB/s without the engine, 13.4 with) | +35 (38.7 vs 3.7) | **FAIL** |

The engine parses a terminal's output at 250–260 MiB/s, but short lines cost per line: each one scrolls a row out of the screen, and the supervisor writes it to the tab's stored history. For `y\r\n` that comes to about 40 MiB/s. Batching or deferring that history write looked like the way out; the fix built the same day skips the lines instead (the update below).

**Tab show, click to drawn** (G7, budget 50 ms), ms: the 10 000-line tab 14.8 / 12.8; the quiet 4 MiB Claude tab 9.9 / 17.2; the flood tab 35.3 / 36.8 first, 26.6–47.8 later; a tab hidden for 10 s 10.0–13.1.

**Update, the same day: G1 passes.** A hidden tab no longer parses a flood of plain lines (printed text and CR LF) as it comes. It holds the newest of them back, about 10 600 at 120x30, and drops the older ones unparsed, because that many lines after them push them out of everything a snapshot shows; it applies only their line feeds and colours. A long run of such lines now costs a scan of its bytes, about 1 GiB/s. Snapshots stay exactly what they were (the fuzzers find the same, and 2 000 random streams give the same engine either way). Supervisor CPU added, against the same build not fed (4 rounds each, medians):

| Load | Added before | Added now | Result |
|---|---|---|---|
| the echo bench's flood | +1.8 | +0.7 (17.3 vs 16.6) | PASS |
| 8 claude-like + 1 flood, no client attached | +3.7 | +0.4 (13.6 vs 13.1) | PASS |
| `yes` in a shell, through ConPTY | +35 | +2.0 (5.5 vs 3.5) | PASS |

`yes` now writes 16.1 MiB/s, as fast as with no engine (it was 17 % slower). Under the Windows Terminal comparison's load, Kaava's overhead is 16.6–17.5 % of a core (supervisor 13.3–13.9), against Windows Terminal's 25.9 %. The cost moved to the moment a flooding tab is read: showing it parses the held lines first, up to about 6 ms more, so the flood tab now shows in 31–43 ms (it was 26–38 in the same session). Details: the plan's Task 12, "G1 fix: as built".

**Update: Kaava creates its own pseudoconsole (2026-11-24).** Sessions no longer go through portable-pty. Kaava makes each session's pseudoconsole as Windows Terminal 1.25 does: a 128 KiB overlapped pipe where portable-pty had 4 KiB, and a reader that takes a flood in reads of about 10 KB instead of one per line (the supervisor woke 113 000 times a second under the flood, now 930). Its flags are WT's, with one deliberate difference: the console measures text the way Kaava's terminal draws it (wcswidth), not WT's grapheme clustering, so programs that ask the console where the cursor is agree with what is on screen. Under the Windows Terminal comparison's load, **Kaava now costs 6.6 % of a core (it was 18.2 % the same day), against Windows Terminal's 25.9 %**; the supervisor's share fell from 14.4 to 2.8 %. The flooding program also writes 12 % faster. Typing latency is unchanged when idle and about 0.05 ms higher under a hidden flood (budget 15 ms); tab show is unchanged. Details: the research doc's §2, "As built", and the plan's Task 12, "Final measurements, after Kaava's own pseudoconsole".

| Load | Kaava UI | Supervisor | Kaava overhead | Windows Terminal 1.25 |
|---|---|---|---|---|
| 8 claude-like + 1 flood (~5 MiB/s) | 3.6–4.2 | 2.3–2.9 | **6.5–6.6** (was 18.1–19.4) | **25.9** |
| 8 claude-like, no flood | 5.2 / 5.6 | 0.4 / 0.7 | **5.6 / 6.3** | not measured |
| idle: 9 shells | 1.9 / 1.3 | 0.0 | **1.9 / 1.3** | not measured |

**Echo latency** (p95 / p99, ms): idle 0.28–0.30 / 0.32–0.44; under a hidden flood 0.13–0.14 / 0.21–0.31; with 20 sessions 0.29 / 0.35–0.41.

**Idle:** the supervisor uses 0.0–0.1 % of a core with 9 idle shells, and wakes about 7 times a second (its threads' context switches). With 8 claude-like tabs it wakes about 220 times a second at 0.1–0.2 %.

## Hands-on test with the user (2026-11-24)

These checks were run on the user's PC with release builds from main.
- **Round 1:** `98744ab`.
- **Round 2:** `d786e1e`, which has Kaava's own pseudoconsole and wcswidth glyph width.
- Each check maps to the plan's ★29–★36. All of them **passed**:

| Check | Plan row | Result |
|---|---|---|
| Tab switching across 8 tabs: Claude streaming, a 10 000-line tab, a loadgen flood, odd characters | ★31 | Pass: "everything seems good", every switch instant |
| Exact restore: close the window and relaunch (tabs keep running in the supervisor) | ★29, ★30 | Pass: every tab as left, Claude's screen, colours, `✓ ✗ 日本語 🚀 ─│┌┐` |
| Scrollback after the relaunch: to the top of the 10 000-line tab | 34 | Pass |
| Claude after the relaunch: multi-line paste is one paste, Shift+Enter is a new line, Ctrl+C, focus in and out | ★29 | Pass |
| New console layer: Claude's welcome screen, Shift+Enter, paste, Ctrl+C; PSReadLine cursor movement over `🚀👍🏽`; a flood with tab switches | (own pseudoconsole) | Pass |
| Resize with the cursor moved up into 100 printed lines, narrow and wide, switching away and back; again with Claude streaming | ★33 | Pass |
| Full-screen `edit`: resize, switch, relaunch, quit (the shell's screen and history back, reflowed) | ★36 | Pass |
| `kaava-test-cpr` in a hidden tab | ★32 | Pass: every reply 0 ms, rows counting up, nothing stray typed |

- **Not run:**
  - 35 (wide window memory). G5 measured it.
  - 37 (engine failure fallback). It needs a dev build, and `vendored_engine` / the session tests cover it.
  - The side-by-side with Windows Terminal from ★30. The characters and colours were checked by eye in Kaava only.
- **Found:** the window's size isn't remembered across a relaunch, so the user resized it by hand. That belongs to Phase 1's layout restore.

**Phase 0 · Experiment 1 (the terminal) passes.** Native parity checks pass, and tabs show in under 50 ms. Kaava now uses about a quarter of Windows Terminal's CPU under the same load: 6.6 % of a core against 25.9 %.
