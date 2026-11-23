# Phase 0 · Experiment 1: terminal spike results

These are the results of the hands-on pass (plan Task 13), run on 2026-11-23 on the user's Windows 11 PC (build 26200).
- **Build tested:** `target\debug\kaava-desktop.exe` at commit `32236c5`.
- **Console host:** the inbox ConPTY (System32 `conhost.exe`).
- **Comparison terminal:** Windows Terminal 1.25.3131.0.

Status: **in progress.** Shift+Enter parity is being fixed by bundling Microsoft's ConPTY 1.25 and adding the Kitty keyboard protocol. Once that lands, the affected rows are re-run and the speed comparison is done.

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
| ★16 | Fresh environment | not yet run | Run by Claude after the rebuild |
| ★17 | Speed budgets | partial | See "Speed" below. The comparison against WT and VS Code on identical load is pending |
| ★18 | Feel under load | PASS | With 8 claude-like tabs and 1 flood tab hidden, typing felt "snappy" and tab switching was immediate |

## Other rows

| # | Check | Result | Notes |
|---|---|---|---|
| 8 | Shift+Enter | **FAIL → fixing** | WT 1.25 inserts a newline through the Kitty keyboard protocol; Kaava sends a plain Enter. Root cause and fix are below. Workaround until then: Ctrl+J or `\`+Enter |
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

1. **Shift+Enter: native-parity gap. Root cause found; fix approved and in progress.**
   - WT 1.25 implements the Kitty keyboard protocol. Its bundled OpenConsole passes Claude's `CSI ? u` / `CSI > 5 u` through to WT, WT sends Shift+Enter as `ESC[13;2u`, and OpenConsole hands those bytes to the app unchanged.
   - The inbox conhost answers DA1 itself, so Claude never sees a Kitty reply, and it drops raw Kitty input.
   - The fix:
     - bundle Microsoft.Windows.Console.ConPTY 1.25.261109001 (MIT, Microsoft-signed; approved by the user);
     - track Kitty flags in the supervisor;
     - add a frontend Kitty encoder ported from WT.
2. **Debug build opens a console window**, and closing it closes the UI (the sessions survive). The fix makes the desktop exe a GUI-subsystem program in debug builds too.
3. **One leaked console host.** The console host of the very first session (started 07:29:14) is still alive with no child process, after that Claude session exited via Ctrl+Break and its tab was closed. Console hosts from later sessions were cleaned up. To be investigated after the ConPTY change, since the host process changes.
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
