# R: platform optimization (research, 2026-11-24)

This is the research step "R: platform optimization" from `docs/ROADMAP.md` §1. It covers seven items: what each one is, its expected gain on our numbers, its risks, its parity with Windows Terminal (WT), how to build it, how to measure it, and a recommendation.

- **Baseline** (plan `2026-11-23-headless-vt.md`, Task 12 and "G1 fix: as built"; spike results doc, "Final measurements"):
  - Agents-all-day load (8 claude-like + 1 flood): Kaava 17.45 / 16.57 % of a core (UI 3.3–3.5, supervisor 13.3–13.9), against WT 1.25's 25.9 %.
  - Typical load (8 claude-like): 4.3–4.7 %.
  - Idle: 0.62–0.78 %, all of it the UI.
  - Memory: working set 428–435 MiB and private 247–258 MiB, against WT's 160 / 206. Most of it is WebView2.
  - Under the flood, OpenConsole costs about 50 % of a core, the same in Kaava and WT. The supervisor makes about 61 000 reads/s (about 110 000 context switches/s).
- **Measured here:** release builds of the supervisor at `efdc5d4` in a scratch worktree, with the user's Kaava left running. That means noise, so every build was run alternately in 3 rounds, best of each. An idle scratch supervisor was sampled with perf counters.
- **Not done:**
  - Nothing was downloaded or installed.
  - Nothing was posted upstream.
  - No whole-app run was made, because one needs the release desktop with its own identifier, as in Task 12. That is the next step for every "needs measurement" item below.

## Ranked build list (best gain for least risk first)

| # | Build | Item | Expected gain | Risk | Recommendation |
|---|---|---|---|---|---|
| 1 | Keep the endpoint file without polling: a change notification on the state directory instead of the 2 s `keep_endpoint` sleep | 5 | Idle supervisor wakeups: about 5 → about 0 context switches/s (measured: this timer is all of a scratch supervisor's idle wakeups) | Very low | **Ship** |
| 2 | WebView2 when minimized or inactive: `SetIsVisible(false)` on minimize (wry never does it), and `MemoryUsageTargetLevel = Low` while minimized or unfocused for a while, then `Normal` | 3 | Timers and compositing throttled while minimized (blink and idle UI CPU → about 0). Working set trimmed while inactive (size unknown; private bytes change little) | Low: both are documented and recommended by Microsoft. A minimized UI's JS is slowed, but our WebSocket stays up (no `TrySuspend`) | **Ship**, measure the size |
| 3 | Supervisor-only release profile with `lto = "fat"`, `codegen-units = 1`, `panic = "unwind"` kept | 4 | Parse paths +9 to +17 % (measured). Whole app about 0.1–0.5 points, because after the G1 fix the engine is about 0.4 points of the flood load. Exe 2.50 → 2.08 MB | Very low. Build: release from clean 15 → 31 s, incremental 4 → 20 s | **Ship** (supervisor only) |
| 4 | Kaava creates its own pseudoconsole (`conpty.rs` instead of portable-pty) with WT's pipes (an overlapped duplex pipe, 128 KiB quota) and a reader that gathers a flood into large reads | 2 | Supervisor under the flood: about 13–14 % → an estimated 2–4 % (an earlier trial of reading less often measured 2–4 % but was capped by the 4 KiB pipe). Whole app 17 % → about 6–8 %. The flooding program stops blocking on a full pipe | Medium: it replaces the spawn path (command line, environment block, process attributes, close and drain order). The tests that exist cover it | **Ship after measurement**; the biggest CPU win |
| 5 | ConPTY flags as WT 1.25 passes them, built with #4 (portable-pty hard-codes `0x7`). Drop `0x2 \| 0x4`, which are no-ops in 1.25. `INHERIT_CURSOR` only for a restored session, as WT does. Choose a `GLYPH_WIDTH_*` | 1, 2 | A new session no longer waits on the CPR round trip. Also parity | Low for the first two. The glyph width is a **parity decision** (below) | **Ship** the first two. The width **needs measurement and the user's choice** |
| 6 | WebView2 settings: general autofill off; tracking prevention off (`EnableTrackingPrevention = false`, documented as skipping code) | 3 | Small: less code run per page and none of the "Suggestions" UI on xterm's textarea. Not measurable on its own | Very low | **Ship** |
| 7 | Cursor blink as WT does it: the system caret blink time (`GetCaretBlinkTime`, about 530 ms by default, against xterm.js's fixed 600), and no blinking when Windows turns blinking off (`SM_CARETBLINKINGENABLED`) | 3, 5 | Parity. With blinking off, the idle UI loses its last periodic wakeup | Low (6.0.0 has no interval option: either a small patch or blink on/off only) | **Ship** the on/off part; the rate **needs a patch decision** |
| 8 | PGO of the parse hot path (cargo-pgo, or `-Cprofile-generate` / `-use`) | 4 | At most a further 5–15 % on the parse; under 0.5 points of the whole app | Low at run time; heavier build pipeline | **Skip for now. Needs a download (ask the user):** `rustup component add llvm-tools-preview` and `cargo install cargo-pgo` |
| 9 | Efficiency mode (EcoQoS) for a background tab's process tree, opt-in | 6 | Lower power and frequency for background work; little CPU-time saving on our numbers | **High for agents:** builds and tests started by Claude Code run on E-cores at low frequency | **Skip by default.** At most an opt-in experiment later, measured |
| 10 | OpenConsole "passthrough mode" | 1 | None: **it no longer exists**. Since WT 1.22, ConPTY passes the app's VT through by design | Flag `0x8` now means `GLYPH_WIDTH_GRAPHEMES` | **Skip** |
| 11 | Upstream reports | 7 | Lets us drop patches | None to the code; posting needs the user's OK | See §7: two new reports are worth making, the others are already reported or fixed |

**As built (2026-11-24): ranks 1, 2, 3, 6 and 7.** Each item's section ends with an "As built" note holding its measurements. In short:
- **#1 Endpoint keeper** (§5): idle scratch supervisor 3.64 → 0.21 context switches/s, medians of 3 rounds. That leaves about one wakeup a minute, the 60 s fallback.
- **#2 WebView2 minimized** (§3): UI working set 410 → 112 MiB, private bytes −20 MiB, UI CPU about 4 % → 0.5–0.75 % (typical load). With a flood in the tab shown, 22 % → 0.4 %. The connection stays up, and the restore shows everything (a 673 KB catch-up drawn in 35–40 ms).
- **#3 LTO profile** (§4): the parse is +6 to +14 % (claude-like +14 %). But the `yes` held scan **really regresses, −14 to −17 %** (every round), about +0.3 points of a core for `yes`.
- **#6 Autofill and tracking prevention off** (§3).
- **#7 No blink when Windows turns it off** (§3). The rate is not built (it would need a second xterm.js patch).

**As built (2026-11-24): ranks 4 and 5** (§2 and §1 have the notes):
- **#4 Kaava's own pseudoconsole** (§2): WT 1.25's 128 KiB overlapped duplex pipe, and a reader that paces its reads during a flood. Under the agents-all-day load the supervisor falls from 13.4 to 2.6 % of a core and its context switches from 113 000 to 930 a second; the flood writes 12 % faster. **The whole app: 18.2 → 6.6 % of a core**, against WT's 25.9 %. portable-pty is gone.
- **#5 Flags as WT passes them** (§1): inherit-cursor only for a restored session, the two dead bits dropped, and **wcswidth** as the glyph width: the probe's 22 cases put OpenConsole's cursor where Kaava's terminal does in 21 with wcswidth, in 14 with graphemes (the old effective mode, and WT's).

**Needs the user's OK or input:**
- Downloads for PGO: `llvm-tools-preview` and `cargo-pgo`.
- The glyph-width parity decision (#5): built as the probe decided (wcswidth, Kaava's renderer), which differs from WT's own graphemes; see §1's "As built".
- The upstream posts (§7).
- Rebuilding the user's Kaava to try any of this (it ends its live tabs).

The Windows Performance Toolkit is **already installed**, at `C:\Program Files (x86)\Windows Kits\10\Windows Performance Toolkit`, with `xperf.exe`, `wpr.exe`, `wpa.exe` and `wpaexporter.exe`. Nothing has to be downloaded for wakeup tracing. Kernel tracing does need an elevated prompt, and this session is not elevated.

---

## 1. OpenConsole's "passthrough mode"

### Findings
- **Passthrough mode was removed before 1.25.**
  - Experimental passthrough came in with microsoft/terminal [#11264](https://github.com/microsoft/terminal/pull/11264) (2022, `experimental.connection.passthroughMode`).
  - It was removed in [#16954](https://github.com/microsoft/terminal/pull/16954) (2024-03-28, "Remove VtApiRoutines"). The PR says it "fails to address other pain points (performance, out-of-sync issues after resize, etc.)".
  - What replaced it is [#17510](https://github.com/microsoft/terminal/pull/17510), "Goodbye VtEngine" (merged 2024-08-01, shipped in WT 1.22). Console API calls are translated to VT synchronously, and "any VT output that an application generates will now be given to the terminal unmodified". It closes the old passthrough issue [#1173](https://github.com/microsoft/terminal/issues/1173). The [v1.22.2362.0 release notes](https://github.com/microsoft/terminal/releases/tag/v1.22.2362.0) describe it as "direct API->VT translation rather than 'rendering' a point-in-time snapshot".
- **Our bundle confirms it.** The strings in `vendor/conpty/1.25.261109001/x64/conpty.dll` build OpenConsole's command line as `"%s" --headless %s%s%s--width %hd --height %hd --signal 0x%tx --server 0x%tx`. The only options are `--inheritcursor`, `--textMeasurement graphemes|wcswidth|console` and `--ambiguousIsWide`. There is no `--passthrough`, `--vtmode`, `--resizeQuirk` or `--win32input`, and OpenConsole.exe has no such strings either.
- **The flags in 1.25** ([`src/inc/conpty-static.h` @ v1.25.3131.0](https://github.com/microsoft/terminal/blob/v1.25.3131.0/src/inc/conpty-static.h), [`src/winconpty/winconpty.h`](https://github.com/microsoft/terminal/blob/v1.25.3131.0/src/winconpty/winconpty.h)):
  - `PSEUDOCONSOLE_INHERIT_CURSOR 0x1`
  - `PSEUDOCONSOLE_GLYPH_WIDTH__MASK 0x18`, with `_GRAPHEMES 0x08`, `_WCSWIDTH 0x10` and `_CONSOLE 0x18`
  - `PSEUDOCONSOLE_AMBIGUOUS_IS_WIDE 0x20` ([#19864](https://github.com/microsoft/terminal/pull/19864))
  - `RESIZE_QUIRK` (0x2) went in #17510 and `WIN32_INPUT_MODE` (0x4) in [#16916](https://github.com/microsoft/terminal/pull/16916). Nothing tests those bits any more.
  - **The old `PSEUDOCONSOLE_PASSTHROUGH_MODE` value 0x8 is now `GLYPH_WIDTH_GRAPHEMES`.** portable-pty 0.9.0 still defines `PSEUDOCONSOLE_PASSTHROUGH_MODE: DWORD = 0x8` (`#[allow(dead_code)]`, `src/win/psuedocon.rs`). Setting it would silently switch on grapheme clustering.
- **WT 1.25 by default** ([`ConptyConnection.cpp` L262–295](https://github.com/microsoft/terminal/blob/v1.25.3131.0/src/cascadia/TerminalConnection/ConptyConnection.cpp), [`TerminalPage.cpp`](https://github.com/microsoft/terminal/blob/v1.25.3131.0/src/cascadia/TerminalApp/TerminalPage.cpp) L1472–1484 and L3704–3707):
  - Its flags start at 0.
  - It adds `GLYPH_WIDTH_GRAPHEMES` (0x08) because `compatibility.textMeasurement` defaults to Graphemes.
  - It adds `INHERIT_CURSOR` only for a session with a session id, that is a restored or restarted one.
  - It adds `AMBIGUOUS_IS_WIDE` only if `compatibility.ambiguousWidth` is Wide (the default is Narrow).
  - **A new WT tab therefore passes 0x08. Kaava (portable-pty) passes 0x07: inherit cursor plus two dead bits, and no width.**
  - After creating it, WT calls resize, reparent, optional show/hide, then `ConptyReleasePseudoConsole` (L442–451).
- **Why OpenConsole still costs about 50 % under a flood:** it is not re-rendering any more.
  - `WriteCharsVT` ([`src/host/_stream.cpp`](https://github.com/microsoft/terminal/blob/v1.25.3131.0/src/host/_stream.cpp) ~L395–463) parses every client write into conhost's own buffer (`stateMachine.ProcessString`) and copies the original bytes to the VT writer.
  - The copy is verbatim except for two things: LF becomes CRLF without `DISABLE_NEWLINE_AUTO_RETURN`, and `?1004h` / `?9001h` are added again after RIS or a DECSET of 1004 or 9001.
  - It makes one WriteFile per client write (§2). The cost is the parse, the buffer upkeep and one ConDrv message plus one pipe write per line. WT pays exactly the same, which is why both terminals showed the same workload CPU.
- **What we rely on, in 1.25 without passthrough:**
  - **CPR and DA1.** ConPTY no longer answers terminal queries. [`src/host/outputStream.cpp` L50–58](https://github.com/microsoft/terminal/blob/v1.25.3131.0/src/host/outputStream.cpp) says "ConPTY should not respond to requests. That's the job of the terminal." That is already how Kaava works: the engine answers CPR, DSR and DECRQM (plan Task 8). At startup ([`VtIo.cpp` ~L183–215](https://github.com/microsoft/terminal/blob/v1.25.3131.0/src/host/VtIo.cpp)) OpenConsole sends `ESC[6n` only with `INHERIT_CURSOR`, then always `ESC[c ESC[?1004h ESC[?9001h`. With `INHERIT_CURSOR` it waits up to 1 s for the DA1 reply. That matches `pty.rs`'s captured `ESC[1t ESC[6n ESC[c ESC[?1004h ESC[?9001h`.
  - **win32-input-mode and focus events.** OpenConsole always requests both (`?9001h`, `?1004h`) and requests them again after RIS ([`adaptDispatch.cpp`](https://github.com/microsoft/terminal/blob/v1.25.3131.0/src/terminal/adapter/adaptDispatch.cpp) ~L1869, ~L1895). #17510 lists one open problem: focus events are injected without checking that the VT parser is in its ground state.
  - **Kitty keyboard.** In ConPTY mode conhost ignores the KKP set, push, pop and query sequences (`adaptDispatch.cpp` L2077–2125, `if (_api.IsConPTY()) return;`). They reach the terminal verbatim, which is what Kaava's `FEATURE_KITTY` tracking relies on.
  - **Resize and reflow.** `RESIZE_QUIRK` is gone. #17510 notes that `WriteCharsLegacy` emits `\r\n` to force a delayed EOL wrap, which "breaks text reflow on window resize". WT and Kaava share that.

### Expected gain, risk, parity
- **Gain:** none from passthrough itself.
- **What could change OpenConsole's flood cost:**
  - Its synchronous blocking writes: with a 4 KiB pipe, OpenConsole blocks on a full pipe. §2 removes that.
  - The program writing in larger pieces, which we don't control.
- **Risk:** using portable-pty's `PASSTHROUGH_MODE` constant would turn grapheme clustering on.
- **Parity:**
  - Kaava differs from WT in two places: `INHERIT_CURSOR` on every session, and no glyph-width flag.
  - **Glyph width is a real parity question.** WT measures with graphemes by default. Kaava draws with xterm.js 6 and unicode11, which do not cluster (plan: "Grapheme clustering (xterm.js 6 + unicode11 does not cluster, so neither may the engine)"; "Windows Terminal (grapheme mode) differs from both").
  - If OpenConsole clusters while xterm.js does not, the cursor positions they keep for ZWJ emoji, flags and combining sequences can differ. Passing `GLYPH_WIDTH_WCSWIDTH` (0x10) is probably the closest to xterm.js. Passing `GRAPHEMES` matches WT's flags but not Kaava's renderer.
  - Which mode OpenConsole uses when no flag is passed (Kaava today) was not traced. (Since measured: graphemes, see "As built" below.)

### Implementation sketch
This is part of §2, since portable-pty hard-codes the flags:
- `flags = (restored ? PSEUDOCONSOLE_INHERIT_CURSOR : 0) | width`.
- `StartupRequests` in `pty.rs` keeps answering DA1, and the CPR only when one is sent. Without `INHERIT_CURSOR`, OpenConsole does not wait for DA1, so a new session starts sooner.

### Measurement plan
- **Width:** a probe session that prints, then sends `ESC[6n` and reads the CPR, for each of: none, 0x08, 0x10, 0x18.
  - ZWJ family emoji `👨‍👩‍👧`, flag `🇫🇮`, `e` + U+0301, VS16 `❤️`, CJK, U+00A7 (ambiguous).
  - Compare each CPR with xterm.js 6 + unicode11's cursor after the same bytes (`@xterm/headless`, as in the fidelity harness), and with WT's on-screen result (by hand, not launched by an agent).
- **Startup:** time from spawn to the first prompt byte with and without `INHERIT_CURSOR`, pwsh and cmd, 20 runs each.

### Recommendation
- **Skip** passthrough.
- **Ship** the flag cleanup with §2.
- The width needs the measurement and **the user's choice**: match WT's flags (graphemes) or Kaava's renderer (wcswidth).

### As built (2026-11-24): ConPTY flags (rank 5)
- **What changed** (`crates/kaava-supervisor/src/conpty.rs` `session_flags`, `pty.rs`):
  - A bundled session's flags are `GLYPH_WIDTH` (`0x10`, wcswidth), plus `INHERIT_CURSOR` for a restored one (`SpawnSpec::restored`, as WT sets it only for a connection with a session id). `RESIZE_QUIRK` and `WIN32_INPUT_MODE` are gone; nothing uses portable-pty's 0x8.
  - **Restored sessions:** Kaava has none yet (every spawn is new; reattaching to a live session makes no console). The field is there for session recovery, and the tests create restored sessions.
  - **The inbox conhost keeps 0x7.** It predates 1.22 (its startup output is the old `ESC[?9001h ESC[?1004h ESC[6n`), so 0x2 and 0x4 still mean something to it, and 0x8 would be its passthrough mode.
  - `StartupRequests` looks for the console's CPR only when the console inherits the cursor. Without the flag OpenConsole sends none, so the first `ESC[6n` of a new session is its program's, and must go to the terminal; looking for it would have answered the program `1;1` from the filter. DA1 is still answered and stripped (OpenConsole always asks).
- **Startup:** no measurable gain. Spawn to first prompt, 20 runs each, median: cmd 22.1 ms new against 21.7 restored; Windows PowerShell 170.6 against 169.8. The CPR round trip was the supervisor answering itself, a few microseconds.
- **The glyph-width probe** (`tests/glyph_width.rs`; `cargo test --test glyph_width -- --ignored --nocapture`). The helper `kaava-test-width` writes each case at the start of a cleared line with `WriteConsoleW` (VT processing on) and reads OpenConsole's cursor with `GetConsoleScreenBufferInfo`, in a console created with each mode. The terminal's column is the engine's `cursor_report` after the same bytes; `@xterm/headless` 6.0.0 + unicode11 0.9.0 gives the same column on all 22 (scratch `xwidth.mjs`). Bold: differs from the terminal.

  | Case | Terminal (engine = xterm.js unicode11) | none | graphemes (0x08) | **wcswidth (0x10)** | console (0x18) |
  |---|---|---|---|---|---|
  | `ab` | 2 | 2 | 2 | 2 | 2 |
  | CJK `中文` | 4 | 4 | 4 | 4 | 4 |
  | ambiguous U+00A7 | 1 | 1 | 1 | 1 | 1 |
  | `e` + U+0301 | 1 | 1 | 1 | 1 | **2** |
  | `a` + two combining marks | 1 | 1 | 1 | 1 | **3** |
  | precomposed `é` | 1 | 1 | 1 | 1 | 1 |
  | VS16 heart U+2764 U+FE0F | 1 | **2** | **2** | 1 | **2** |
  | VS16 smiley U+263A U+FE0F | 1 | **2** | **2** | 1 | **2** |
  | VS15 watch U+231A U+FE0E | 2 | 2 | 2 | 2 | **3** |
  | wide emoji watch U+231A | 2 | 2 | 2 | 2 | 2 |
  | emoji U+1F600 | 2 | 2 | 2 | 2 | 2 |
  | thumbs up + skin tone | 4 | **2** | **2** | 4 | 4 |
  | ZWJ family `👨‍👩‍👧` | 6 | **2** | **2** | 6 | **8** |
  | ZWJ rainbow flag | 3 | **2** | **2** | 3 | **5** |
  | flag `🇫🇮` | 2 | 2 | 2 | 2 | 2 |
  | keycap `1️⃣` | 1 | **2** | **2** | 1 | **3** |
  | Devanagari conjunct `क्षि` | 3 | **2** | **2** | 3 | **4** |
  | Hangul jamo L V T | 2 | 2 | 2 | **4** | **4** |
  | zero-width space between two letters | 2 | 2 | 2 | 2 | **3** |
  | halfwidth katakana | 1 | 1 | 1 | 1 | 1 |
  | fullwidth `Ａ` | 2 | 2 | 2 | 2 | 2 |
  | text after the ZWJ family | 8 | **4** | **4** | 8 | **10** |
  | **agree, of 22** | | 14 | 14 | **21** | 10 |

  - "none" behaves exactly as graphemes: OpenConsole's default is graphemes, so that was the old effective mode, and the mode WT passes.
  - **Chosen: wcswidth**, the most matches. Its one miss is a conjoining jamo vowel and final, 0 columns to unicode11 and 1 each to wcswidth. Under graphemes, 8 cases are off instead, all of them emoji or Indic text an agent prints.
  - **Parity:** this is Kaava's renderer's measure, not WT's flags. WT clusters graphemes because its renderer does. A program that asks the console where its cursor is (PSReadLine, `[Console]::CursorLeft`) now gets the column Kaava draws.
- **Tests:**
  - `glyph_width::a_sessions_console_host_measures_text_as_its_terminal_does`: new and restored sessions agree with the engine on all but the jamo case. On the old path 8 cases differ.
  - `pty_session::new_and_restored_sessions_get_their_own_conpty_flags` reads each OpenConsole's command line: a new session has no `--inheritcursor`, a restored one has it, both `--textMeasurement wcswidth`. On the old path the new session has `--inheritcursor` and no measurement.
  - `pty_session::a_new_sessions_first_cursor_query_is_its_programs_and_goes_to_the_terminal` (`kaava-test-cpr --prefix abc`): the program's `ESC[6n` reaches `on_output` and the terminal's `1;4` reaches the program.
  - `pty::tests::a_new_sessions_console_is_answered_only_its_device_attributes_request`, `conpty::tests::sessions_get_windows_terminals_flags`.
  - **Mutants, all killed:** inherit-cursor always; `restored` ignored; the old 0x7; graphemes; no width; the CPR always looked for.

---

## 2. Kaava-created ConPTY pipes with large buffers

### Findings
- **portable-pty 0.9.0** (local source `~/.cargo/registry/src/*/portable-pty-0.9.0/src/win/conpty.rs` and `psuedocon.rs`):
  - It creates two anonymous synchronous pipes with `filedescriptor::Pipe::new()`, which is `CreatePipe(&mut read, &mut write, &mut sa, 0)`. That is the default size, which we observed as about 4 KiB.
  - It calls `CreatePseudoConsole` with flags `0x7`.
  - It never calls `ReleasePseudoConsole`.
- **WT 1.25:**
  - It creates one **overlapped duplex unnamed pipe with a 128 KiB quota**: `Utils::CreateOverlappedPipe(PIPE_ACCESS_DUPLEX, 128 * 1024)` ([`ConptyConnection.cpp` L411–413](https://github.com/microsoft/terminal/blob/v1.25.3131.0/src/cascadia/TerminalConnection/ConptyConnection.cpp)). It is implemented in [`src/types/utils.cpp` L768–884](https://github.com/microsoft/terminal/blob/v1.25.3131.0/src/types/utils.cpp) with `NtCreateNamedPipeFile` on `\Device\NamedPipe\` and an empty name.
  - The same client handle is passed as both hInput and hOutput.
  - Its reader (`_OutputThread`, L737–841) is one thread with a 128 KiB buffer and an overlapped `ReadFile`. It **issues the next read before handing the previous chunk to the UI**, so lines pile up in the pipe while WT parses and reads come back large. It adds no deliberate delay.
  - WT 1.21 still used `CreatePipe(..., 0)` with a 4 KiB read buffer, which is portable-pty's model. #17510 added overlapped I/O "because now that output cannot be 'skipped' anymore".
  - Microsoft's [CreatePseudoConsole doc](https://learn.microsoft.com/en-us/windows/console/createpseudoconsole) still says the handles are "restricted to synchronous I/O". WT 1.25 passes overlapped handles anyway, and OpenConsole detects them (`Utils::HandleWantsOverlappedIo`, VtIo.cpp L751–757) and writes overlapped.
- **OpenConsole's writer** ([`VtIo.cpp` L97–104, L435–556](https://github.com/microsoft/terminal/blob/v1.25.3131.0/src/host/VtIo.cpp)):
  - Output collects in a back buffer while "corked". Each client `WriteConsole` is one `Writer` whose `Submit()` flushes, which is **one `WriteFile` per client write**. No batching across client writes was found.
  - The loadgen flood writes one line per console write (`kaava-loadgen.rs`: "a flood is one console write per line, as a test runner's is"), which is the 61 000 writes/s.
  - On a synchronous pipe every one of those writes blocks OpenConsole's API thread whenever the 4 KiB pipe is full.
- **Pipe sizing** ([CreatePipe](https://learn.microsoft.com/en-us/windows/win32/api/namedpipeapi/nf-namedpipeapi-createpipe)):
  - `nSize` "is only a suggestion", and 0 means the default.
  - ReadFile on a pipe returns when a write completes on the other end, so each read returns what is there.
  - WriteFile on a full pipe waits for a read.
- **So what decides the read rate:**
  - A bigger quota does not cut OpenConsole's write count.
  - It lets bytes collect without blocking the writer, but only if the reader is not already waiting. A reader blocked in ReadFile wakes for every write, which is today's 61 000 reads/s.
  - The read rate therefore comes down only if the reader reads less often: either pipelined like WT (which only helps while each chunk's handling takes time) or by deliberately waiting a little during a flood.
  - The spike results doc already tried reading less often: the supervisor fell to 2–4 %, but the 4 KiB pipe slowed the program by 18–63 %. A 128 KiB quota (WT's) or larger removes that limit: 4.7 MiB/s × 2 ms is about 10 KiB, and even a 15.6 ms default-resolution wait is about 73 KiB.

### Expected gain
- **Reads:** about 61 000/s → about 500–1 000/s under the loadgen flood, with a wait of about 1–2 ms between reads once reads come back to back.
- **Supervisor under the agents-all-day load:** 13.3–13.9 % → an estimated 2–4 %, from the earlier trial (which had the pipe as its limit) and G1 (b)'s engine share of about 0.4 points.
- **Whole app:** about 17 % → about 6–8 % of a core, against WT's 25.9 %.
- **OpenConsole:** may save its blocking waits (fewer context switches). Its per-line parse is unchanged.
- **The `yes` case** (G1 c): OpenConsole already writes large there (22 000 context switches/s), so the gain is small.

### Risks
- **Spawn path.** Replacing portable-pty means owning:
  - the command line and its quoting;
  - the environment block (`CREATE_UNICODE_ENVIRONMENT`, sorted, double-NUL);
  - `PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE` (0x00020016) via `InitializeProcThreadAttributeList` / `UpdateProcThreadAttribute`;
  - `STARTF_USESTDHANDLES` with invalid handles (portable-pty's own comment explains why);
  - the close and drain order that `pty.rs`'s waiter depends on (`ClosePseudoConsole` after the child exits, then the reader's EOF).
- **ReleasePseudoConsole** (WT calls it) changes when output ends: OpenConsole exits when its last client leaves, and the reader gets `ERROR_BROKEN_PIPE`. Adopting it is optional; it would simplify the waiter.
- **Latency.** The wait must only apply during a flood. A read after a quiet gap must go straight on, or G3's 0.2 ms echo suffers. A rule: wait only if the previous read returned less than 32 KiB within 1 ms of the one before it.
- **Overlapped vs synchronous.** Overlapped matches WT exactly but needs `GetOverlappedResult` handling and cancellation on close. A synchronous anonymous pipe with a large `nSize` plus the flood wait is simpler, but 1.25's OpenConsole would then write synchronously (it can block, just far less often).

### Parity
- Better than today: WT 1.25 uses the 128 KiB overlapped duplex pipe.
- The program-visible behaviour stays the same: the same OpenConsole, and the same bytes in the same order. Only read sizes change.

### Implementation sketch
- **New module** `crates/kaava-supervisor/src/conpty.rs`, about 350 lines with tests:
  1. **Pipe.** `CreateNamedPipeW(r"\\.\pipe\kaava-<pid>-<uuid>", PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED | FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS, 1, 128 KiB, 128 KiB, 0, sa)`. The `sa` is a DACL for the current user only. The client end is `CreateFileW(name, GENERIC_READ | GENERIC_WRITE, 0, sa, OPEN_EXISTING, FILE_FLAG_OVERLAPPED)`.
     - WT's `NtCreateNamedPipeFile` with an empty name avoids a discoverable name but is an ntdll API. The named form with `FIRST_PIPE_INSTANCE`, a random name and a user-only DACL is the usual safe substitute.
     - A cheaper first step for measuring: `CreatePipe` × 2 with `nSize = 1 MiB`, synchronous.
  2. **CreatePseudoConsole.** Resolve `ConptyCreatePseudoConsole`, `ConptyResizePseudoConsole`, `ConptyClosePseudoConsole` and `ConptyReleasePseudoConsole` with `GetProcAddress` from the module `dll_search::load_conpty` already loaded by full path, falling back to kernel32's `CreatePseudoConsole` for the inbox host. Pass the flags from §1.
  3. **Child.** `CreateProcessW` with `EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT`. Port portable-pty's `CommandBuilder` quoting and environment block (`cmdbuilder.rs`), or keep portable-pty for `CommandBuilder` only.
  4. **Reader thread.** A 128 KiB buffer and overlapped `ReadFile`, with the next read issued before `on_output` (WT's pipelining). In a flood, a `WaitForSingleObject` of the read's event delayed about 1 ms with a high-resolution waitable timer (`CREATE_WAITABLE_TIMER_HIGH_RESOLUTION`, which Rust's `thread::sleep` also uses), so that more bytes are in the pipe when the read completes.
  5. Keep `PtyHandles`, `StartupRequests`, the waiter and `on_exit` as they are. Only `spawn`'s first half and the reader loop change.
- **Files:**
  - `crates/kaava-supervisor/src/pty.rs` (spawn, reader)
  - new `conpty.rs`
  - `Cargo.toml`: windows-sys features `Win32_System_Pipes`, `Win32_System_Console`, `Win32_System_Threading`, `Win32_Storage_FileSystem`, `Win32_System_IO`
  - portable-pty can then leave the supervisor's dependencies.
- **Tests:**
  - The ones that exist: `pty_session.rs`, `conpty_bundled.rs`, `conpty_half_bundle.rs`, `shutdown_race.rs`, `server_e2e.rs`.
  - New: a flood's read count stays under a bound, so a test fails when every line is its own read; the program's write rate is not slowed against a reader that never waits; and echo latency after a quiet gap stays inside G3.

### Measurement plan
- Count reads in the reader (a debug counter, or the `\Thread(kaava-supervisor*)\Context Switches/sec` counter as in Task 12).
- Measure supervisor CPU with `perf-sample.ps1` for G1 (a), (b) and (c), 4 rounds alternating against `efdc5d4`.
- Check the program's write rate with loadgen, which reports MiB/s, and `yes`. It must not drop.
- Check G3 echo latency (idle and under the flood), G7, and the whole app against WT's 25.9 %.

### Recommendation
**Ship after measurement.** This is the largest CPU win on the table, and it removes a structural difference from WT.

### As built (2026-11-24): Kaava's own pseudoconsole (rank 4)
- **What portable-pty 0.9 did, and what does it now** (`crates/kaava-supervisor/src/conpty.rs`, `pty.rs`; portable-pty left the workspace):

  | portable-pty | Now |
  |---|---|
  | Two anonymous synchronous pipes, `CreatePipe(.., 0)`: 4 KiB | Bundled 1.25: one unnamed overlapped duplex pipe, 128 KiB each way, made through the pipe driver as WT's `Utils::CreateOverlappedPipe` makes it (`NtCreateNamedPipeFile` with an empty name under `\Device\NamedPipe\`, so there is no name to find). Its client end goes to ConPTY as both input and output and is then closed. The inbox conhost (no bundle) keeps two synchronous pipes, with a 128 KiB size hint: it predates 1.22 and does blocking I/O on both |
  | `LoadLibrary("conpty.dll")` by bare name, else kernel32 | `ConptyCreatePseudoConsole`, `...Resize...`, `...Close...` from the module `dll_search::load_conpty` loaded by full path (`bundled_conpty_module`), else kernel32's. Nothing is loaded by name; the DLL search hardening stays |
  | Flags 0x7 for every session | `session_flags` (§1, "As built") |
  | `CommandBuilder`: argv quoting (`ArgvQuote`), PATH and PATHEXT search in the child's own environment, an environment block keyed by lowercase name (the last setting wins, sorted), the directory if it is one, else USERPROFILE, else none | `conpty::Command`, ported rule for rule, each rule unit-tested. One difference: `env: None` (tests only) is now the supervisor's environment, without portable-pty's overlay of the registry's |
  | `STARTUPINFOEXW` with `PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE`, `STARTF_USESTDHANDLES` with invalid handles, `bInheritHandles` FALSE, `EXTENDED_STARTUPINFO_PRESENT \| CREATE_UNICODE_ENVIRONMENT` | The same (`PseudoConsole::spawn`) |
  | `ResizePseudoConsole`; `ClosePseudoConsole` when the master drops | The same |
  | The child's handle, `wait`, `GetExitCodeProcess` | The process handle itself (no duplicate needed now), the same wait. No job object: neither portable-pty nor WT 1.25 uses one, and one would change what outlives a closed tab |
  | A blocking `Read` on a duplicated read end; a `Write` on the input end | `conpty::Reader` and `Writer`: overlapped `ReadFile` / `WriteFile`, each thread with its own event, waited with `GetOverlappedResult`; `ERROR_BROKEN_PIPE` is the end. A read still pending after the waiter's 3 s drain bound is cancelled (`CancelIoEx`), so the reader thread ends too |

  The fresh environment (`TERM_PROGRAM=kaava`, no `TERM` or `WT_SESSION`), the working directory, the exit codes, the close order (child exit, then close, then drain, then `on_exit`), Ctrl+C and Ctrl+Break, win32-input-mode, kitty and focus events are all as before, under the tests that held them.
- **The reader** (`pty.rs` `Pacer`). A larger pipe alone does not cut the reads: a read waiting on the pipe returns with each of OpenConsole's writes, one per line. So once 8 reads in a row come back within 1 ms of being issued, the next is issued no sooner than **2 ms** after the last; the lines collect in the pipe meanwhile. A read that had to wait for its output (a keystroke's echo after a quiet moment) ends the pacing at once, and one after a read of 64 KiB or more is issued at once. The buffer is 128 KiB.
  - 1 ms was tried as well (3 rounds of G1 (a) against 2 ms): the supervisor 6.3–6.5 % against 3.6–4.3, and no better echo. Not kept.
- **Measured** with Task 12's method: release builds (the shipped `release-supervisor` profile) in scratch target dirs, old = `98744ab`, new = this tree (each with its desktop, built from the same desktop source); a scratch state dir per run (and a scratch WebView2 profile and identifier `ai.kaava.desktop.g7test` for the whole app and G7); `mload.ps1` / `measure.ps1` / `perf-sample.ps1` as in "G1 fix: as built"; old and new alternated round by round, medians of 4. The user's own supervisor (`target\debug`) ran throughout, and their release Kaava from 07:12, during the later whole-app rounds, G7 and the interval check. Scratch: session scratchpad `op/m`.

  | % of one core (median of 4) | Old | New |
  |---|---|---|
  | **G1 (a)** bench flood (a fast client takes everything) | 17.28 (16.74–19.38) | **4.39** (3.89–5.14) |
  | **G1 (b)** 8 claude-like + 1 flood, no client | 13.43 (12.30–14.32) | **2.56** (2.02–3.04) |
  | **G1 (c)** `yes` in a shell | 4.86 (4.44–6.93) | **2.61** (2.26–3.27) |

  | Wakeups and rates | Old | New |
  |---|---|---|
  | (b) context switches/s, all supervisor threads | 113 134 (108 738–114 868) | **931** (930–933) |
  | (b) the busiest thread (the flood's reader) | 111 240 | **739** |
  | (c) context switches/s | 21 904 | **776** |
  | reads, `kaava-test-flood 200000` (13.6 MB) through `pty::spawn` | 199 519, 68 B each (largest 2 176) | **1 364, 9 970 B each** |
  | (b) the flood's rate | 4.75 MiB/s (4.65–4.88) | **5.32** (5.16–5.45), +12 % |
  | (a) the flood as the bench's client gets it | 4.74–4.83 MiB/s in 975 frames/s of 5.1 KB | 5.06–5.15 MiB/s in 421–424 frames/s of 12.7 KB |
  | (c) `yes` | 16.09 MiB/s | 16.20 MiB/s |
  | (b) OpenConsole | 49.1 % (45.0–51.1) | 44.2 % (42.7–46.7), while writing 12 % more |
  | (b) supervisor private bytes | 10.3 MiB | 11.0 MiB (the 128 KiB read buffers) |

  - **The whole app** (`app2.ps1`: the release desktop over a scratch supervisor, the WT comparison's load at 160x45, tab 1 shown, 60 s after 25 s). % of one core:

  | Load | Old: UI / supervisor / **overhead** | New: UI / supervisor / **overhead** |
  |---|---|---|
  | agents-all-day: 8 claude-like + 1 flood (4 rounds) | 3.8–4.5 / 14.1–14.9 / **18.05–19.43 (median 18.2)** | 3.6–4.2 / 2.3–2.9 / **6.48–6.63 (median 6.6)** |
  | typical: 8 claude-like (2 rounds) | 5.1 / 5.3, 0.60 / 0.83, **5.72 / 6.14** | 5.2 / 5.6, 0.42 / 0.73, **5.56 / 6.32** |
  | idle: 9 shells (2 rounds) | 1.4 / 1.2, 0.0, **1.40 / 1.17** | 1.9 / 1.3, 0.0, **1.85 / 1.27** |

    Working set 424–439 / 428–436 MiB and private bytes 246–256 / 245–263 MiB, old / new: unchanged. Windows Terminal 1.25 on the agents load: **25.9 %**. The typical and idle cases are the UI's and unchanged (the idle spread is the UI's, whose code is the same in both).
  - **G3, echo latency** (300 samples, ms): idle (8 runs each) p95 0.28–0.29 / 0.28–0.30, p99 0.33–0.40 / 0.30–0.37 old / new: unchanged. **Under the bench flood** (7 runs each) p95 0.11–0.14 → **0.14–0.21**, p99 0.14–0.28 → 0.18–0.28: about 0.05 ms worse at p95, against a budget of 15 ms. The flood now reaches the session in 10 KB pieces every 2 ms rather than a line at a time, so an echo that lands behind one waits for it (each is parsed under the `sessions` lock, Risk 7); the 1 ms variant was no better (p95 0.16–0.18).
  - **G7, tab show** (`g7.ps1`, orders A / B), ms: the flood tab first 38.7 / 44.1 old, 41.9 / 42.6 new; later 32.8–40.3 old, 32.8–39.8 new; the other shows 12.6–20.7 old, 12.5–17.6 new. Unchanged. The flood tab itself streams at 4.84–5.17 MiB/s against 4.30–4.39.
- **Tests:**
  - Kept, all passing: `pty_session` (17 before), `server_e2e`, `supervisor_process` (its own-console test now runs the supervisor in a `conpty::PseudoConsole` instead of portable-pty's), `environment`, `conpty_bundled`, `conpty_half_bundle`, `dll_search`, `shutdown_race`, `launch_race`, `the_real_binarys_sessions_run_under_the_openconsole_beside_it`. `reader_releases_the_writer...` now runs a new and a restored session; the resize test checks the height too.
  - New, failing on the old path where marked (the old path was run with the same tests adapted, scratch `op-old/.../old_path.rs`):
    - `pty_session::a_flood_comes_back_in_large_reads`: at least 6 KiB a read on average (the old 4 KiB pipe can never give that). **Old: 68 B.**
    - `no_handle_of_the_supervisor_leaks_into_a_sessions_program`: an inheritable pipe end of the supervisor's; the read end sees the pipe's end once the test closes its copy, so the program holds none.
    - `an_exit_code_with_every_bit_set_is_reported_whole` (`exit -1` is 4294967295).
    - `closing_a_running_program_ends_its_reader_and_reports_the_exit`: at the pty layer, the close reaches the program's handler, `on_exit` follows, and the reader ends with nothing after it.
    - `the_program_starts_in_the_sessions_directory`.
    - `conpty` unit tests: quoting (every MSVC rule), the found program and the command line, the environment block (case-insensitive order, the last setting wins, double NUL), the directory fallback, the duplex pipe both ways past its quota and its end, a cancelled read. `pty::tests`: the pacer (a waiting session is read at once, a short burst is not a flood, a flood is read once per interval until a read waits, a half-full buffer is followed at once).
  - **Mutants, all killed** (session scratchpad `op/mutate.py`, with an unchanged baseline that passes): no pacing; the busy count never reset; no large-read exception; a 4 KiB read buffer; a 4 KiB pipe quota; inherited handles; a 16-bit exit code; no `TERM_PROGRAM`; the spec's environment not cleared; the directory ignored (killed only once `the_program_starts_in_the_sessions_directory` was added); no argument quoting; a case-sensitive environment; no resize; no close after the exit; a kill that does not close the console.
- **Left open:**
  - The small G3 rise under a flood (above). Feeding the engine outside the `sessions` lock (Risk 7) is the way to take it back.
  - The probe compares OpenConsole with xterm.js, not with WT's screen: WT was not launched.

---

## 3. WebView2 memory and background work

### Findings
- **`MemoryUsageTargetLevel`** ([ICoreWebView2_19](https://learn.microsoft.com/en-us/microsoft-edge/webview2/reference/win32/icorewebview2_19), SDK 1.0.1823.32, runtime 114+):
  - It is for "inactive apps that still want to run scripts and/or keep network connections alive and therefore could not call TrySuspend". That is us: the UI holds the supervisor's WebSocket.
  - "Scripts will not be impacted and continue to run."
  - Low "could potentially cause memory for some WebView browser processes to be swapped out to disk", with a cost when touched again.
  - The recommended pattern is Low when inactive and Normal when active; it is not reset automatically. It is best effort.
  - Don't combine it with `TrySuspend` / `Resume`, which set it themselves.
  - The performance guide ([performance.md](https://github.com/MicrosoftDocs/edge-developer/blob/main/microsoft-edge/webview2/concepts/performance.md)) and the [spec](https://github.com/MicrosoftEdge/WebView2Feedback/blob/main/specs/MemoryUsageTargetLevel.md) use the minimize case as their example.
- **`TrySuspend`** ([ICoreWebView2_3](https://learn.microsoft.com/en-us/microsoft-edge/webview2/reference/win32/icorewebview2_3)) pauses script timers. **Not for us**: our socket and its handlers would stop being serviced.
- **`IsVisible = false`** ([ICoreWebView2Controller](https://learn.microsoft.com/en-us/microsoft-edge/webview2/reference/win32/icorewebview2controller)):
  - "For performance reasons, developers should set the IsVisible property ... to FALSE when the app window is minimized." Chromium then throttles animations and tasks, and WebView2 purges some caches.
  - **wry does not do it**: its WM_SIZE handler skips `SIZE_MINIMIZED`. The Tauri maintainers say so in [tauri#5250](https://github.com/tauri-apps/tauri/issues/5250) ("On Windows, we don't hide the webview when the window is minimized").
  - Tauri's `background_throttling` builder option is "Unsupported" on Windows (tauri 2.12.7 `webview/webview_window.rs`).
- **What Tauri 2.12.7 and wry 0.57.3 expose** (local sources):
  - Builder: `additional_browser_args`, `browser_extensions_enabled` (default false), `general_autofill_enabled` (default **true**), `data_directory`, `incognito`, `scroll_bar_style`.
  - wry has `set_memory_usage_level` (ICoreWebView2_19), but Tauri does not surface it.
  - Kaava already reaches the controller through `window.with_webview(...)` (`apps/desktop/src-tauri/src/lib.rs`, `webview2::disable_browser_shortcuts`, webview2-com 0.39). `SetIsVisible`, the ICoreWebView2_19 cast and the Settings4 / Settings8 casts all go the same way.
- **Defaults today:**
  - wry passes `--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection`. Passing `additional_browser_args` *replaces* these, so any change must repeat them.
  - Extensions are off (WebView2's default is FALSE, [EnvironmentOptions6](https://github.com/MicrosoftDocs/webview2-win32-reference/blob/main/1-0-4314-35/icorewebview2environmentoptions6.md)).
  - Password autosave is off (WebView2's default is FALSE, [Settings4](https://github.com/MicrosoftDocs/webview2-win32-reference/blob/main/1-0-4314-35/icorewebview2settings4.md)).
  - General autofill is **on**.
  - Tracking prevention is on (Balanced).
  - SmartScreen reputation checks are off through wry's feature flag. The supported API is `IsReputationCheckingRequired` on ICoreWebView2Settings**8** ([doc](https://github.com/MicrosoftDocs/webview2-win32-reference/blob/main/1-0-4314-35/icorewebview2settings8.md)).
- **Browser args** ([WebView2 browser flags](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/webview-features-flags)):
  - Microsoft: "Apps in production shouldn't use WebView2 browser flags". Flags can change or go at any time.
  - `--renderer-process-limit`, `--js-flags` and `msWebOOUI` are not on its list.
  - `disable-gpu` is listed but discouraged (the GPU "is critical for performance").
  - **Safe:** only the documented APIs:
    - `EnableTrackingPrevention = false` ([EnvironmentOptions5](https://github.com/MicrosoftDocs/webview2-win32-reference/blob/main/1-0-4314-35/icorewebview2environmentoptions5.md): "Disabling this feature ... also improves runtime performance by skipping related code"; fine for an app showing only its own content);
    - general autofill off;
    - `IsReputationCheckingRequired = false`.
  - **Not adopted:** any further `--disable-features`, renderer limits, js-flags.
- **Processes.** WebView2 runs browser, renderer, GPU, utility and crashpad processes. Microsoft documents no way to drop any of them. `GetProcessExtendedInfos` ([Environment13](https://github.com/MicrosoftDocs/webview2-win32-reference/blob/main/1-0-4314-35/icorewebview2environment13.md)) attributes memory per process and is the tool for measuring this.
- **Cursor blink** (xterm.js 6.0.0 and the webgl addon 0.19.0, local source):
  - `CursorBlinkStateManager` runs `setInterval(600 ms)`, then `requestAnimationFrame`, then `_requestRedrawCursor`. Each toggle is a WebGL frame (backgrounds and glyphs drawn) and a compositor frame, so about 1.7 frames/s while focused.
  - It pauses on blur (`WebglRenderer.handleBlur`).
  - **6.0.0 never stops blinking while focused.** A 5-minute idle stop came after 6.0.0 ([xterm.js#5523](https://github.com/xtermjs/xterm.js/pull/5523), 6.1 beta).
  - **WT** ([`terminalrenderdata.cpp`](https://github.com/microsoft/terminal/blob/main/src/cascadia/TerminalCore/terminalrenderdata.cpp), [`renderer.cpp`](https://github.com/microsoft/terminal/blob/main/src/renderer/base/renderer.cpp), [`ControlCore.cpp`](https://github.com/microsoft/terminal/blob/main/src/cascadia/TerminalControl/ControlCore.cpp)):
    - It blinks at `GetCaretBlinkTime()` (no blinking for INFINITE or over 10 s) and not at all when `SM_CARETBLINKINGENABLED` is 0.
    - It stops its blink timer when unfocused.
    - It does not stop after idle.
  - So Kaava matches WT on focus, differs on the rate (600 ms against the system's, 530 ms by default), and ignores the accessibility setting. The 5-minute idle stop would be a *divergence* from WT.

### Expected gain
- **Minimized:** `IsVisible(false)` throttles timers and stops compositing, so the idle UI goes to about 0 while minimized; today it is 0.6–0.8 %, mostly the blink and WebView2's own timers. `MemoryUsageTargetLevel = Low` trims the working set by an unknown amount; private bytes change less. The 430 MiB working set is the number that moves.
- **Visible and in use:** no memory gain. WebView2's fixed baseline (about 250 MiB private against WT's 206) stays. **No setting found closes that gap.**
- **Blink off (system setting):** removes the last periodic UI wakeup.

### Risks
- A Low-memory window restored after a long time pays for page-ins on the first frames. Measure the G7-like show time after a restore.
- `IsVisible(false)` stops rAF, so a minimized UI parses nothing. That is fine: it is already the hidden-tab model, and the supervisor holds the state.
- Autofill off: none.
- Tracking prevention off: none for our own local content. It is per environment and must match every webview in the profile, or creation fails with `ERROR_INVALID_STATE`.

### Parity
- Not visible to programs.
- The blink rate and the "turn off blinking" setting are parity fixes toward WT.

### Implementation sketch
- **`apps/desktop/src-tauri/src/lib.rs`:**
  - Subclass or listen for the main window's minimize and restore (Tauri `WindowEvent::Resized` plus `is_minimized()`, or `WindowEvent::Focused`).
  - In `with_webview`: `controller.SetIsVisible(!minimized)`, and `core.cast::<ICoreWebView2_19>()?.SetMemoryUsageTargetLevel(LOW)` when minimized or unfocused for over N minutes, `NORMAL` on restore or focus.
  - At creation: `.general_autofill_enabled(false)`. For tracking prevention, environment options are not exposed by Tauri for `EnableTrackingPrevention`: check `PlatformWebview::environment()`; otherwise set it on the profile with `ICoreWebView2Profile3::SetPreferredTrackingPreventionLevel(NONE)`.
- **`apps/desktop/src/main.ts`:**
  - Get the caret blink time from a Tauri command (`GetCaretBlinkTime`, `GetSystemMetrics(SM_CARETBLINKINGENABLED)`) and set `cursorBlink` from it.
  - The rate needs a small xterm.js patch (`BLINK_INTERVAL` in the webgl addon), or accept 600 ms.

### Measurement plan
- `perf-sample.ps1 -DesktopPid` with a scratch identifier, as in Task 12, comparing visible / minimized / minimized + Low / unfocused + Low. 60 s each, after 25 s to settle, recording WS and private bytes per WebView2 process (or `GetProcessExtendedInfos`).
- Idle UI with `cursorBlink: true` against `false`, 4 rounds. That gives the blink's share of the 0.6–0.8 %.
- Show time of a tab after restoring from 10 minutes minimized at Low.

### Recommendation
- **Ship** minimize handling (IsVisible + MemoryUsageTargetLevel) and autofill off.
- **Ship** tracking prevention off if the profile API works.
- **Ship** the blink-off setting.
- The blink rate needs a patch decision.
- **Skip** extra browser flags.

### As built (2026-11-24): WebView2 minimized (rank 2)
- **What changed:**
  - **`apps/desktop/src-tauri/src/lib.rs`.** `on_window_event` watches `Resized` (a minimize and a restore each resize) and `Focused` (a second chance), and asks `is_minimized()`.
    - The `Minimized` tracker turns that into one change per minimize and one per restore.
    - The change goes through `with_webview` to `webview2::set_minimized`. On minimize that is `controller.SetIsVisible(false)` plus `ICoreWebView2_19::SetMemoryUsageTargetLevel(LOW)`; on restore, `SetIsVisible(true)` plus `NORMAL`. No `TrySuspend`.
    - Only on minimize, not on loss of focus. An unfocused but visible window keeps drawing, as WT does, and already stops the blink.
  - **`apps/desktop/src/visibility.ts` and `main.ts`.** The page sees `IsVisible(false)` as `document.visibilityState` "hidden".
    - Hidden, Chromium throttles timers and stops `requestAnimationFrame`. xterm.js parses its writes from timers, and it throws away writes once 50 MB are pending.
    - So while hidden, **the tab shown is paused exactly as a hidden tab is**. The supervisor streams it on while its output is light, and holds it while it is heavy.
    - Showing the page again resumes it as a tab switch does: the catch-up is appended, timed as the new measure `kaava:restore`.
    - A reconnect while hidden pauses the tab shown too, and the show resumes it.
    - Without `pause` (an older supervisor) nothing changes. An ended tab is not paused.
- **Checked in the real app**, a release desktop built from this tree with `pnpm tauri build --no-bundle` and the scratch identifier `ai.kaava.desktop.g7test`.
  - Each run had a scratch state dir and WebView2 profile, two shell sessions at 160x45, and tab 1 shown. The window was minimized with `ShowWindow(SW_MINIMIZE)` and restored with `SW_RESTORE`, and the page was driven over CDP (session scratchpad `plat/min/run.ps1`, `minrun.mjs`).
  - While minimized, the tab shown's session ran a 20 s `kaava-loadgen flood`, then printed `L00001`–`L02000` and `END-MARK`.

  | | old build (226fce2) | new build |
  |---|---|---|
  | `visibilityState` while minimized | visible (wry never hides it) | **hidden** |
  | WebSocket while minimized (`#status`, offline dim) | connected | connected, all 28 s |
  | after the restore | the screen ends `L01999`, `L02000`, `END-MARK`, prompt | the same: `L01957`–`L02000` contiguous, then `END-MARK` and the prompt (DOM renderer run, read from the rows) |
  | `kaava:restore` (show to catch-up drawn) | – | 40 ms for a 673 KB catch-up (DOM renderer); 34.8 ms for 672 KB (WebGL) |
  | WebGL after the restore | – | the 3 canvases kept, no context loss, no console errors |
  | tab switch away and back | 2 `kaava:switch` measures, the screen unchanged | the same |
  | CPR round trip (`kaava-test-cpr`, 8 queries) | 0 ms shown and minimized | **0 ms shown and minimized**: queries are not held up |

  - A third build, the new one without the page's pause (listener disabled), also showed the whole screen after the 20 s flood. The supervisor's own backlog limits (a resync once 8 MiB or 500 ms behind) kept the throttled page from reaching xterm.js's 50 MB limit. So the pause is not what makes the restore complete in this case. What it buys is the UI's CPU while minimized under load, and freedom from that limit under a longer flood (below).
- **Measured: working set and private bytes, minimized against restored.**
  - Same harness, `perf-sample.ps1 -DesktopPid` (the UI group: kaava-desktop and its WebView2 processes), 8 claude-like sessions (the "typical" load), tab 1 shown.
  - Each run sampled 60 s restored after 25 s to settle, then 60 s minimized after 25 s, then 30 s restored again after 10 s.
  - Two rounds alternated old and new. UI, MiB and % of one core:

  | UI (kaava-desktop + WebView2), typical load | restored: WS / private / CPU | minimized (after 25 s): WS / private / CPU | restored again (after 10 s): WS / private |
  |---|---|---|---|
  | old build, round 1 / 2 | 409 / 230 / 3.2 % · 409 / 240 / 3.5 % | 407 / 227 / 3.9 % · 405 / 233 / 3.8 % | 413 / 232 · 411 / 239 |
  | **new build, round 1 / 2** | 413 / 234 / 4.0 % · 407 / 228 / 4.3 % | **112 / 212 / 0.52 % · 112 / 210 / 0.75 %** | 182 / 228 · 183 / 226 |

  - **Minimized, the working set falls from about 410 to 112 MiB (−73 %)**, private bytes by about 20 MiB (−9 %), and UI CPU from about 4 % to 0.5–0.75 % of a core.
  - The old build changes nothing when minimized. Its page stays visible, and it keeps drawing and parsing.
  - On restore, the working set comes back lazily (182 MiB 10 s later), with no visible cost: the `kaava:restore` above was 35–40 ms.
  - The supervisor is the same in both builds, at 20–27 MiB WS and 15–22 MiB private.
- **Measured under a flood in the tab shown** (1 `kaava-loadgen flood` shown + 3 claude-like; 30 s samples after 15 s; one round each):

  | UI | restored: WS / private / CPU | minimized: WS / private / CPU |
  |---|---|---|
  | old build | 480 / 312 / 25.4 % | 468 / 298 / **26.7 %** |
  | new build without the page's pause | 479 / 312 / 22.8 % | 126 / 237 / **16.1 %** |
  | **new build** | 480 / 314 / 22.3 % | **79 / 239 / 0.42 %** |

  - Hidden alone still has the throttled page parse the shown flood (16 % of a core).
  - With the tab shown paused, the supervisor holds the flood and the UI does nothing while minimized. That is the reason for the pause.
- **Tests:**
  - `visibility.test.ts`: the rule. Hiding pauses a streaming live tab; showing resumes a paused one; nothing without `pause`; an ended tab is not paused but is resumed; a tab that is neither streaming nor paused is left alone.
  - `main.test.ts` "pauses the tab shown while the page is hidden":
    - hidden sends `pause 1`; shown sends `resume 1`, the catch-up is appended with no reset, and one `kaava:restore` (and no `kaava:switch`) is measured;
    - tab switches pause and resume as before afterwards;
    - a reconnect while hidden pauses the tab shown as well, and showing the page resumes it;
    - an ended tab, and a supervisor without `pause`, get nothing.
  - `lib.rs` `the_webview_is_told_of_each_minimize_and_restore_once`: the `Minimized` tracker.
  - **Mutants, all killed:**
    - visibility: an ended tab paused; no resume on show; no pause on hide; `canPause` ignored;
    - main.ts: no listener; a restore while hidden attaching the tab shown; the restore timed as a switch;
    - lib.rs: told on every resize; never told of a restore.
- **Left open:**
  - No Low memory target for a window that is unfocused but visible. The research suggested one after "unfocused for a while". It would need a timer, and a page-in on every refocus, for an unknown gain. WT does nothing like it.
  - The 10-minute-minimized show time was not measured; only a ~30 s minimize was.

### As built (2026-11-24): autofill and tracking prevention off (rank 6)
- **What changed** (`apps/desktop/src-tauri/src/lib.rs`):
  - `.general_autofill_enabled(false)` on the window's builder. wry passes it to `ICoreWebView2Settings4::SetIsGeneralAutofillEnabled`.
  - `webview2::disable_tracking_prevention`, called in the same `with_webview` as the shortcuts: `ICoreWebView2_13::Profile` → `ICoreWebView2Profile3::SetPreferredTrackingPreventionLevel(NONE)`.
  - `PlatformWebview` gives no access to the environment options. wry creates the environment itself and sets only browser args, extensions, language and scroll-bar style, so `EnableTrackingPrevention = false` (the option documented as skipping the code) cannot be set without patching wry. The profile level is the documented alternative. It turns tracking prevention off for this profile, but Microsoft does not say whether it also skips the code.
  - No browser flags were added.
- **Checked:** both took effect without error in the 13 scratch desktop runs of rank 2 (above). wry fails the webview's creation if its autofill setter fails, and `disable_tracking_prevention` logs to `desktop.log` on failure; no scratch `desktop.log` had such a line. Neither setting can be read back from the page.
- **Not measurable on its own**, as expected. No test: it is two COM setters with no logic, and the WebView2 runtime cannot run under `cargo test`.

### As built (2026-11-24): cursor blink on/off (rank 7)
- **What changed:**
  - A Tauri command `caret_blink` (`lib.rs`, permission `allow-caret-blink`) reads `GetSystemMetrics(SM_CARETBLINKINGENABLED)` and `GetCaretBlinkTime()`.
  - `blink_interval` applies WT 1.25's rule (`Terminal::GetBlinkInterval`): it blinks only if blinking is enabled and the time is 1–10 000 ms. INFINITE (0xFFFFFFFF, "turn off caret blinking"), anything over 10 s, and 0 (an error) all mean no blink.
  - `main.ts` sets `cursorBlink` from the result, for new tabs and for tabs already open when the answer comes. Until the answer comes, cursors blink as before.
  - Unfocused behaviour is unchanged (xterm.js stops blinking on blur, as WT does). No idle stop was added: WT has none.
- **The rate was not built.** xterm.js 6.0.0's interval is a constant in two bundles, the WebGL addon's `CursorBlinkStateManager` and the core's DOM renderer, and it has no option. The existing pnpm patch covers `@xterm/xterm` only. Following the system rate (530 ms by default, against 600) would take a second patch on `@xterm/addon-webgl` and a side channel to hand both bundles the interval. That is more than "small and clean", so it was skipped. It is the one remaining blink difference from WT.
- **Tests:**
  - `lib.rs` `the_cursor_blinks_only_at_a_real_caret_blink_time` covers 530, 1, 10 000, INFINITE, 10 001, 0 and blinking disabled.
  - `main.test.ts` "follows Windows' caret blink setting": a tab blinks at a caret blink time; no tab blinks when the setting is off; a tab made before the setting was read stops blinking once it is.
  - **Mutants, all killed:**
    - 0 counted as a time;
    - INFINITE counted as a time;
    - `SM_CARETBLINKINGENABLED` ignored;
    - the setting ignored in `main.ts`;
    - open tabs not updated;
    - new tabs not updated.

---

## 4. Supervisor build optimizations

### Measured
- **Setup:**
  - Worktree at `efdc5d4`, Rust 1.100.0, x86_64-pc-windows-msvc.
  - Profiles set with environment variables, nothing committed: `base` (today's release: no LTO, 16 codegen units, opt-level 3); `thin` (`CARGO_PROFILE_RELEASE_LTO=thin`); `fat1` (`LTO=fat`, `CODEGEN_UNITS=1`).
  - `panic` left at unwind in all three.
  - Each build ran the release perf tests `engine::cold::tests::cold_writer_throughput`, `engine::cold::tests::short_line_flood_throughput` and `vendored_engine` `short_line_floods` (p24, p27), with `KAAVA_PERF_ROUNDS=5`.
  - Builds alternated base → thin → fat1, 3 rounds. The table gives the best per build.

| MiB/s (best) | base | thin | fat1 | fat1 vs base |
|---|---|---|---|---|
| `Engine::feed`, flood | 158.0 | 156.2 | 161.4 | +2.2 % |
| `Engine::feed`, claude-like | 238.0 | 248.3 | 276.4 | **+16.1 %** |
| `Engine::feed`, torture | 145.6 | 145.5 | 158.1 | **+8.6 %** |
| parse alone (drain): flood / claude-like / torture | 275.0 / 259.9 / 174.8 | 270.5 / 266.7 / 177.1 | 307.4 / 304.0 / 192.8 | +12 / +17 / +10 % |
| held (`feed_deferred`), claude-like | 234.0 | 248.2 | 273.0 | +16.7 % |
| short lines, 4 KiB: `y\r\n` / `hello world` / `line\e[K` | 26.4 / 72.6 / 63.8 | 26.5 / 74.2 / 64.5 | 27.6 / 77.3 / 68.1 | +4.5 / +6.5 / +6.7 % |
| held scan (p27): `yes` 64 KiB / loadgen flood 64 KiB | 1005 / 1128 | 966 / 1163 | 887 / 1162 | −12 % / +3 % (noise band about ±7 %: thin vs base ranged −7 to +6) |

| Build cost | base | thin | fat1 |
|---|---|---|---|
| `cargo build --release -p kaava-supervisor` from clean | 15 s | 15 s | 31 s |
| + the lib and `vendored_engine` test binaries | 13 s | 17 s | 36 s |
| incremental after touching one engine file | 4 s | 7 s | 20 s |
| `kaava-supervisor.exe` | 2.50 MB | 2.54 MB | 2.08 MB |

### Findings
- **Thin LTO:** within noise. Not worth it.
- **Fat LTO with one codegen unit:**
  - +9 to +17 % on the full parse, with the largest gain on claude-like output (the real agents' load).
  - Small on short lines.
  - A possible −12 % on the `yes` held scan, which needs rechecking: it was one case, a scan at about 1 GB/s.
- **On the whole app the gain is small:**
  - After the G1 fix, the engine adds about 0.4 points under the agents-all-day load and 2 points for `yes`. Most of the supervisor's 13–14 % is the read path (§2).
  - Estimate: under 0.5 points on the flood load, about 0 typical and idle.
  - It also speeds snapshot building and the settle (G6 / G7) by a similar 10 %.
- **`panic = "unwind"`** is untouched by all of this. LTO does not change unwinding.
- **PGO:**
  - rustc docs: [profile-guided-optimization](https://doc.rust-lang.org/rustc/profile-guided-optimization.html).
  - [cargo-pgo](https://github.com/Kobzol/cargo-pgo) 0.3.0 supports Windows: it has a Windows CI job, and its changelog has "Fix resolve of `llvm-profdata` on Windows".
  - `-Cprofile-generate` with `panic=unwind` on MSVC was fixed in 2021 ([rust#61002](https://github.com/rust-lang/rust/issues/61002), [rust#87307](https://github.com/rust-lang/rust/pull/87307)).
  - It needs `llvm-profdata` from `rustup component add llvm-tools-preview`. That is **not installed here**, and no other LLVM is on the machine.
  - Typical PGO gains on parser-like code are 5–15 % over LTO. That is not measured here and is far below a point of the whole app.

### Implementation sketch
- In the workspace `Cargo.toml`: `[profile.release-supervisor] inherits = "release"`, `lto = "fat"`, `codegen-units = 1`, `panic = "unwind"` (explicit, with a comment pointing to engine containment).
- In `apps/desktop/scripts/prepare-supervisor.mjs`: `--profile release-supervisor` for a release build. Its exe path (`target/release-supervisor/`) and `build.rs`'s ConPTY copy into `target/<profile>/` must follow.
- `lto` cannot be set per package in `[profile.release.package.*]`, so this keeps the desktop exe's release build as it is. Setting it on `[profile.release]` would also fat-LTO the Tauri app, a much bigger build.
- A test or check: `cargo build --profile release-supervisor` produces the exe beside the ConPTY files.

### Measurement plan
- Repeat this table on an idle machine (with the user's Kaava stopped, by the user).
- G1 (a), (b), (c) and G6 / G7 with the supervisor built both ways.

### Recommendation
- **Ship** fat LTO + cgu 1 for the supervisor only, as a custom profile. The cost is about 16 s more per release build.
- **Skip PGO for now** (needs a download, ask the user). Revisit if a parse-bound case reappears.

### As built (2026-11-24): the supervisor's LTO profile (rank 3)
- **What changed:**
  - The workspace `Cargo.toml` has `[profile.release-supervisor]`: `inherits = "release"`, `lto = "fat"`, `codegen-units = 1`, and `panic = "unwind"` stated, with a comment pointing to the engine's `catch_unwind` (`session.rs` `with_engine`).
  - The desktop's release build, `dev`, and every test keep their profiles.
- **The production path follows** (`apps/desktop/scripts/prepare-supervisor.mjs`, the Tauri `beforeDevCommand` / `beforeBuildCommand`):
  - A release build runs `cargo build -p kaava-supervisor --bin kaava-supervisor --profile release-supervisor`. It builds the exe alone, because each helper bin would be another fat-LTO link.
  - It then installs `kaava-supervisor.exe`, `conpty.dll` and `OpenConsole.exe` from `target/release-supervisor/` into `target/release/`, beside `kaava-desktop.exe`, where the desktop looks for it. `build.rs` already put the ConPTY files next to the profile's exe. It finds the profile directory from `OUT_DIR`, so a custom profile needs no change there.
  - The install skips a file that is already there byte for byte. A running supervisor locks its exe and its sessions lock `OpenConsole.exe`, so an install with nothing new still succeeds.
  - A file that differs is removed, then copied. Writing into it is not safe: cargo hard-links `target/release/kaava-supervisor.exe` to `deps/`, and the first version of the install wrote the LTO exe into the release profile's own artifact that way.
  - It makes `target/release/` on a fresh target. The first scratch `tauri build` failed there with ENOENT.
  - A destination that is in use (EBUSY, EPERM, EACCES) goes through the same decision as cargo's lock error (`afterLockedExe`): the supervisor is stopped only if it is this state directory's and runs that very exe; then the step is retried.
  - Debug builds are unchanged.
  - Bundling (`bundle.active` false, `tauri.bundle.json`) only adds the ConPTY resources. Nothing in the repo yet puts `kaava-supervisor.exe` into an installer. When bundling is switched on, it must take the exe from `target/release/` (the installed LTO build).
- **Checked end to end:**
  - `pnpm tauri build --no-bundle` with the scratch identifier on an empty target dir ran `release-supervisor` ("Finished `release-supervisor` profile ... 27.5 s"), installed the three files, then built the desktop.
  - `target/release/kaava-supervisor.exe` is the 2 095 104-byte LTO exe; the plain release exe is 2 520 064 bytes.
  - A second run with nothing new installed nothing.
- **Re-measured** (226fce2 + this profile; the user's Kaava, a VS Code and a WT were running, so the machine was not idle):
  - The research's benches, built `base` (`--release`) and `fat1` (`--profile release-supervisor`) in two scratch target dirs, ran alternately, 6 rounds each, with `KAAVA_PERF_ROUNDS=5` (each round is a best of 5). The table gives the **median of the 6 rounds**, and the spread of fat1/base per round.

  | MiB/s (median of 6) | base | fat1 | fat1 vs base | per round |
  |---|---|---|---|---|
  | `Engine::feed`: flood / claude-like / torture | 160.3 / 241.2 / 144.4 | 170.3 / 274.0 / 156.3 | +6.2 / **+13.6** / +8.2 % | +5.6..+7.7 / +13.0..+14.8 / +5.8..+8.9 % |
  | parse alone (drain): flood / claude-like / torture | 277.1 / 261.4 / 173.1 | 302.4 / 298.6 / 190.6 | +9.1 / +14.2 / +10.1 % | all rounds +7 to +15 % |
  | held (`feed_deferred`): flood / claude-like / torture | 270.4 / 238.9 / 144.6 | 280.2 / 272.5 / 155.4 | +3.7 / +14.1 / +7.5 % | +1.7 to +15.8 % |
  | short lines: `y\r\n` / `hello world` / `line\e[K` / 120 columns | 26.7 / 74.0 / 64.7 / 250.6 | 27.4 / 77.8 / 67.7 / 265.1 | +2.8 / +5.1 / +4.6 / +5.8 % | |
  | short lines: LF-only / CRLF | 11.4 / 23.1 | 11.3 / 23.2 | −0.4 / +0.4 % | within ±3 % |
  | **held scan (p27): `yes` 64 KiB / 16 KiB** | 1006.5 / 1005.8 | 861.5 / 837.8 | **−14.4 / −16.7 %** | **−18.4..−11.4 / −18.0..−5.9 %** |
  | held scan (p27): `hello world` 64 / 16 KiB | 1848.8 / 1863.2 | 2010.9 / 2003.2 | +8.8 / +7.5 % | −1.6 to +16.5 % |
  | held scan (p27): loadgen flood 64 / 16 KiB | 1077.1 / 1049.3 | 1162.0 / 1163.2 | +7.9 / +10.9 % | +5.9 to +12.7 % |
  | p24 feed: LF / CRLF / `yes` / line EL, 64 KiB | 21.7 / 44.0 / 40.8 / 78.5 | 21.0 / 41.5 / 42.1 / 80.6 | −3.0 / **−5.7** / +3.3 / +2.7 % | CRLF −8.6..−3.9 % |
  | p24 feed: LF / CRLF / `yes` / line EL, 4 KiB | 8.0 / 23.4 / 26.2 / 64.8 | 8.0 / 23.6 / 27.6 / 67.0 | +0.6 / +0.6 / +5.2 / +3.6 % | |

  | Build cost (this run) | base | fat1 |
  |---|---|---|
  | `cargo build -p kaava-supervisor --bin kaava-supervisor` from clean | 13.9 s | 26.7 s |
  | + the lib and `vendored_engine` test binaries | 12.7 s | 35.4 s |
  | the exe again after touching `engine/cold.rs` | 4.9 s | 19.1 s |
  | `kaava-supervisor.exe` | 2 520 064 B | 2 095 104 B |

- **The `yes` held scan really regresses.**
  - It is slower under LTO in each of the 6 paired rounds at both chunk sizes: −11 to −18 % at 64 KiB, −6 to −18 % at 16 KiB, median −14 / −17 %. The research's −12 % was not noise.
  - p24's CRLF case at 64 KiB chunks (−4 to −9 %) and LF at 64 KiB (−1 to −6 %) also lose a little.
  - `yes` is 3-byte lines, so the scan's per-line work dominates (`engine/mod.rs` `feed_deferred`, `plain.rs` `held.push`). The other held cases (longer lines) gain 8–11 %, so whatever one codegen unit changes in that loop, it costs only where the lines are tiny. The cause was not traced further.
  - **What it costs:** G1 (c) runs `yes` at 16.1 MiB/s through the scan. At 1 006 MiB/s that is 1.6 % of a core, and at 862 MiB/s 1.9 %. So the cost is about +0.3 points of a core for `yes`.
  - **What it buys:** claude-like output (the agents' load) is parsed 13–14 % faster, the flood's full parse 6–9 % faster, and the loadgen flood's held scan 8–11 % faster.
  - Shipped as built on that balance. If `yes`-like floods matter more than the agents' output, the place to look is the per-line work in the scan loop, not the profile.

---

## 5. Zero idle wakeups

### Tools on this PC
- **Already installed, nothing to download:**
  - `typeperf` / `Get-Counter`: `\Thread(<name>*)\Context Switches/sec`, the counter Task 12 used.
  - `wpr.exe` (inbox in System32, and in the Windows Performance Toolkit).
  - `xperf.exe`, `wpa.exe` and `wpaexporter.exe` (the Windows Performance Toolkit, already installed under `C:\Program Files (x86)\Windows Kits\10\`).
  - `powercfg.exe`.
- **Elevation:** kernel ETW (context switches with stacks, timer expirations) needs an elevated prompt, and so does `powercfg /energy`.
- **The method:**
  - `wpr -start CPU -start Power` (or `xperf -on PROC_THREAD+LOADER+CSWITCH+TIMER+DPC+INTERRUPT -stackwalk CSwitch+TimerSetPeriodic+TimerSetOneShot`) for 60 s idle, then `wpa` or `wpaexporter` to get CPU Usage (Precise), with "New Process", "New Thread Id" and "Ready Thread Stack" for wakeups per process and thread.
  - The Generic Events "Timer" table finds who arms periodic timers.
  - `powercfg /energy /duration 60` reports timer-resolution requests (a WebView2 or Chromium process holding 1 ms resolution would show here).
  - Without elevation, the per-thread context-switch counter gives wakeups per thread name (tokio workers, `pty-reader`, `pty-coalesce`), which is enough for the supervisor.

### Inventory: supervisor (`crates/kaava-supervisor/src`)

| Timer | Where | When it runs | Idle cost |
|---|---|---|---|
| `keep_endpoint`: `tokio::time::sleep(ENDPOINT_CHECK = 2 s)`, then a file read and compare | `main.rs` L32, L114–125 | always | **Measured:** a scratch supervisor with no sessions (its own state dir, 20 threads, 30 one-second samples) averaged 5.1 context switches/s, with every other second at 0. That is this 2 s timer and nothing else. 31 ms CPU in 30 s, about 0.1 % |
| connection `check` interval, `RESYNC_CHECK = 250 ms` | `server.rs` L360–389 | only while a lane is waiting to resync (the `select!` guard; an unpolled tokio interval arms no timer) | 0 |
| coalescer thread `pty-coalesce`, `COALESCE_WINDOW = 1 ms` | `session.rs` L223, L415–465 | only while output is held; it waits on a condvar otherwise | 0 |
| backlog `sleep_until` for lingering hidden output (`HIDDEN_LINGER = 250 ms`, `MAX_QUEUE_AGE = 500 ms`) | `backlog.rs` L95–101, L704–712 | only while lingering output is queued | 0 |
| hidden-tab hold-off (`HIDDEN_HOLD_OFF = 1 s`) and startup grace (`STARTUP_GRACE = 2 s`) | `session.rs` L159–163 | deadlines checked on output | 0 |
| console-control handler `sleep(3600 s)` | `main.rs` L265 | only after a close or logoff event | 0 |
| tokio multi-thread runtime: 16 workers (one per logical core) plus blocking threads | `main.rs` L49 | parks without a timeout when nothing is armed | 0 |

- With 9 idle shells, Task 12 measured 6.8–7.8 context switches/s for the supervisor: the keeper's about 5, plus about 2 to be identified (an xperf run attributes them).
- OpenConsole's own idle wakeups per session were not measured. WT has the same, so they are parity-neutral.

### Inventory: UI (`apps/desktop/src` and xterm.js)
- **App code has no periodic timer.** Every `setTimeout` is one-shot and event-driven:
  - the resize debounce, 75 ms (`resize.ts`);
  - the prefetch timeout and `requestIdleCallback`, only after a restore (`main.ts` L505–540);
  - reconnect retries, only when the link is down (`main.ts` L555–585);
  - the `ResizeObserver` (`main.ts` L712).
- **xterm.js 6.0.0 and the webgl addon 0.19.0:**
  - The cursor blink: `setInterval(600)` + rAF + a WebGL draw, while focused. **The only periodic timer when idle.**
  - The selection drag-scroll interval, only while dragging.
  - The scrollbar hide timers and the WriteBuffer `setTimeout`, only on output or scroll.
  - vs/base's listener-leak `setInterval(3000)`, only if `_enableListenerGCedWarning` (off).
- **WebView2's own timers** (GPU, browser, utility) remain, unmeasured. `powercfg /energy` or the xperf timer table finds them.

### Expected gain
- **Supervisor idle:** about 5 → about 0 wakeups/s.
- **UI idle:** focused, the blink stays (as in WT). Minimized, about 0 with §3. Unfocused, already no blink (`handleBlur`).
- This mostly helps battery and package C-states. In CPU terms the idle is already 0.6–0.8 %.

### Implementation sketch
- **`keep_endpoint` in `main.rs`:** watch the state directory with `FindFirstChangeNotificationW(state_dir, FALSE, FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE)`, on a blocking thread or as a `tokio::task::spawn_blocking` loop with `WaitForSingleObject(INFINITE)` plus a shutdown event, and run the same read, compare and rewrite on each change.
  - Keep a long fallback poll (for example 60 s) for a notification missed on a network or redirected profile path.
  - Test: the existing `supervisor_process` "a deleted or overwritten endpoint file is restored" tests, plus one that the file is back within 1 s, which the 2 s poll would fail.
- **UI:** blink per §3.

### Measurement plan
- Scratch supervisor idle, `Get-Counter '\Thread(<copy name>*)\Context Switches/sec'` for 30 s, before and after (script: session scratchpad `idle/idle.ps1`).
- Whole app idle with xperf (elevated, by the user) for the remaining WebView2 and OpenConsole wakeups.

### Recommendation
**Ship** the endpoint change notification and the blink items in §3.

### As built (2026-11-24): the endpoint keeper (rank 1)
- **What changed** (`crates/kaava-supervisor/src/dir_watch.rs`, `main.rs` `keep_endpoint`):
  - A thread of its own waits on `FindFirstChangeNotificationW(state_dir, FALSE, FILE_NAME | LAST_WRITE)` and wakes the keeper after each change. It re-arms with `FindNextChangeNotification` before the keeper checks, so a change during the check wakes it again.
  - The keeper's guarantees are kept. The check and the rewrite still run in the task that is dropped when `serve` returns, so nothing can bring the file back after removal. The rewrite is the same atomic, private write.
  - **A fallback poll of 60 s** covers a notification that never comes, for example on a network or redirected path.
  - **It polls every 2 s, as before, in two cases:** while a rewrite keeps failing, and if the directory cannot be watched. Should the notification ever stop re-arming, the watch thread also falls back to a 2 s poll.
- **Measured** with the method above: a renamed copy of the release exe, a scratch state dir, no sessions, and 60 one-second samples of `\Thread(<copy>*)\Context Switches/sec`. The runs alternated before (226fce2) and after, 3 rounds each:

  | | Mean context switches/s (3 rounds) | Seconds with any wakeup (of 60) |
  |---|---|---|
  | before: the 2 s sleep | 3.94 / 3.64 / 3.57 (median 3.64) | 36–39 |
  | after: change notification | 0.26 / 0.19 / 0.21 (median 0.21) | 2 |

  - Before, every other second has 3–9 switches: the 2 s timer.
  - After, there are two wakeups in 60 s. The 60 s fallback accounts for one (4–6 switches). The other is a one-off burst about 30 s after start (7–12 switches), which the "before" runs show as well, at 66–78 switches. It is not the keeper.
  - Steady state is therefore about one wakeup a minute, against 30 before.
- **Tests:**
  - `supervisor_process::a_deleted_endpoint_file_is_back_at_once`: the file is deleted three times running and must be back within 1 s each time. On the old code it fails in round 1 with "restored after 2.0072203s". Each deletion after the first comes just after a check, so the 2 s poll always takes about 2 s.
  - `a_failed_rewrite_is_retried_without_a_change_to_wait_for`: a directory named like the temp file makes the rewrite fail. Removing that directory is not a file-name change, so only the 2 s retry poll can put the file back.
  - `dir_watch` unit tests:
    - a file created, deleted or renamed over wakes the watch within 500 ms;
    - a quiet directory does not keep it awake;
    - the fallback wakes it;
    - dropping it stops its thread;
    - a missing directory is an error.
  - The existing `a_running_supervisor_restores_its_endpoint_file` passes unchanged.
- **Mutants, all killed:**
  - no re-arm (busy loop);
  - waiting on the stop event only;
  - a drop that does not stop the thread;
  - the fallback ignored;
  - the keeper polling every 2 s instead of waiting for the notification;
  - no retry while a rewrite fails.

---

## 6. Windows 11 efficiency mode (EcoQoS) for background tabs

### Findings
- **The API.** [`SetProcessInformation(ProcessPowerThrottling)`](https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-setprocessinformation) with `PROCESS_POWER_THROTTLING_EXECUTION_SPEED` makes a process EcoQoS: "reducing CPU frequency or using more power efficient cores". It "should not be used for performance critical or foreground user experiences".
  - `IGNORE_TIMER_RESOLUTION` ignores the process's timer-resolution requests.
  - ControlMask = 0 and StateMask = 0 give control back to the system.
  - The thread-level twin is [`SetThreadInformation(ThreadPowerThrottling)`](https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/ns-processthreadsapi-thread_power_throttling_state).
- **[QoS levels](https://learn.microsoft.com/en-us/windows/win32/procthread/quality-of-service):** Eco "always selects most efficient CPU frequency and schedules to efficient cores", even on AC.
  - Windows already derives QoS for "processes which directly own a window (or are descendants of window owning processes)" from the window's state: focused is High, visible is Medium, minimized or occluded is Low. Low throttles on battery only.
  - Whether Kaava's session processes count as descendants of the desktop window has not been checked: they are children of the detached supervisor, which the desktop starts.
- **Task Manager's efficiency mode** sets EcoQoS and lowers the base priority ([devblog](https://devblogs.microsoft.com/performance-diagnostics/reduce-process-interference-with-task-manager-efficiency-mode/)). Chromium already puts its background child processes in EcoQoS by default ([`process_win.cc`](https://chromium.googlesource.com/chromium/src/+/refs/heads/main/base/process/process_win.cc)), and WebView2 probably does the same (not confirmed).
- **Inheritance.** No source says EcoQoS passes to child processes, and the docs describe it as per process. A tab's tree (OpenConsole, pwsh, node / Claude Code, and the compilers and test runners Claude starts) would need each process set as it appears, for example from a job object's new-process notification (`JOB_OBJECT_MSG_NEW_PROCESS` through an I/O completion port), and reset when the tab is shown.

### Expected gain
- Small on our numbers. EcoQoS saves power by running work slower, not by doing less: a background agent's CPU time stays the same or grows.
- It helps battery and fan noise, and keeps background tabs off the P-cores the foreground uses.
- Whether this PC has E-cores was not checked (16 logical cores). Without E-cores the effect is frequency only.

### Risks
- **For agents, it is the wrong default.** A Claude Code tab in the background is usually *working*: running builds, tests or `cargo`. EcoQoS makes those slower, on battery and on AC alike.
- Claude Code's own process is mostly I/O-bound (waiting on the API), so its latency suffers little. The tools it spawns are what slows.
- A mis-tracked process tree leaves processes throttled after the tab is shown.
- It must never touch the supervisor or the UI's input path.

### Parity
- WT does nothing like this. Any version is a Kaava-only option, off by default.

### Implementation sketch (if ever)
- A per-tab "efficiency mode" toggle sent to the supervisor.
- The supervisor puts each session's tree in a job object (also useful for clean kills) and sets `PROCESS_POWER_THROTTLING_EXECUTION_SPEED` on each process in it, with an optional `IDLE_PRIORITY_CLASS`.
- It clears both on show or on the toggle.
- Files: `session.rs`, `pty.rs` (job assignment at spawn).

### Measurement plan
- A fixed `cargo build` of this repo in a background tab: wall time and energy (`powercfg /srumutil` or the Energy Estimation Engine counters) with and without the mode, on AC and battery.

### Recommendation
**Skip by default.** It is at most an opt-in, per-tab experiment after the items above, with a clear warning that background agent work gets slower.

---

## 7. Upstreaming our patches

All lookups are read-only (GitHub search and the default branches on 2026-11-24). **Nothing was filed, commented on or reacted to.**
- **One finding the user should know:** the user's GitHub account has already commented on xterm.js #6208 (below).
- **vte's maintainer on [vte#173](https://github.com/alacritty/vte/issues/173):** earlier reports were "likely closed for being LLM-assisted, which I generally don't look at". Any report should be written and checked by the user.

### xterm.js 6.0.0 (`apps/desktop/patches/@xterm__xterm@6.0.0.patch`, and workarounds in our code)

| Our item | Real upstream bug? | Upstream state | Action (needs the user's OK) |
|---|---|---|---|
| **Hidden-pane render.** Patch: `RenderService.handleSelectionChanged` renders nothing while paused, and the full refresh owed redraws later | Yes | Exact match: [#6208](https://github.com/xtermjs/xterm.js/issues/6208), open (2026-10-05); **the user's account has commented there.** Fix PR [#6283](https://github.com/xtermjs/xterm.js/pull/6283), open, unreviewed. [#5769](https://github.com/xtermjs/xterm.js/pull/5769) (merged after 6.0.0) covers the no-selection case on master | None needed. Optionally a review or test note on #6283 |
| **Scrollbar timer per line.** Patch: `Viewport` syncs on scroll once per task (`queueMicrotask`), not once per line | Yes (a performance bug) | Master still calls `_sync()` per line. Partial matches: [#6102](https://github.com/xtermjs/xterm.js/issues/6102) (the hide-timer `cancelAndSet` antipattern), [#6106](https://github.com/xtermjs/xterm.js/issues/6106) (setTimeout pressure from `_scheduleHide`), [#6123](https://github.com/xtermjs/xterm.js/issues/6123). No PR coalesces `_sync` | **A comment on #6102** with our numbers (10 000 lines → 20 000 syncs) and the microtask patch, or a small PR |
| **UTF-8 decoder split after `E2 80`.** Worked around: frames end on whole characters (`utf8-split.test.ts`) | Yes | **Fixed on master**: [#6003](https://github.com/xtermjs/xterm.js/issues/6003) closed by [#6004](https://github.com/xtermjs/xterm.js/pull/6004) (merged 2026-06-06). Only in 6.1.0 betas | **Nothing to report.** Drop the workaround with 6.1 (keep the test, which then expects the fix). Remove this item from ROADMAP §1 |
| **Narrowing a full buffer overwrites the newest rows** (`_reflowSmaller`'s batched `lines.set(i--)` wraps to negative indices once the list is full) | Yes (data loss in the live UI) | **Not reported.** Still on master (Buffer.ts ~L495–540). Related but different: [#6331](https://github.com/xtermjs/xterm.js/issues/6331), [#6130](https://github.com/xtermjs/xterm.js/issues/6130), [#6163](https://github.com/xtermjs/xterm.js/issues/6163), [#6063](https://github.com/xtermjs/xterm.js/issues/6063) | **A new issue**, with the reproduction from plan Risks (`recorded_flood-tail_flips`: a full 10 000-line buffer narrowed to 2 columns) |

### vte 0.15.0 (`vendor/vte/README.md`)
Most patches (P5–P27) make vte behave as xterm.js 6.0.0 does. They are **not upstream bugs**: alacritty's choices differ on purpose (C1 handling, invalid UTF-8 as U+FFFD, SGR 21, charsets, OSC limits). Only these are candidates:

| Patch | Real upstream bug? | Upstream state | Action |
|---|---|---|---|
| **P9, `advance_partial_utf8` returns `valid_bytes - old_bytes`** (drops the character after a split one) | Yes | Exact matches [#159](https://github.com/alacritty/vte/issues/159) and [#168](https://github.com/alacritty/vte/issues/168) were closed without a fix. [#173](https://github.com/alacritty/vte/issues/173) is open and confirmed by the maintainer. **Fix PR [#174](https://github.com/alacritty/vte/pull/174) by the maintainer**, opened 2026-11-24, not merged. It returns `c.len_utf8() - old_bytes` and also sends a split C1 (≤ U+009F) to `execute`, which is our P14 | **Nothing to report.** Watch #174, then drop that hunk of P9 (and maybe P14) on the next vte release |
| **P14** (a split UTF-8 C1 printed instead of executed) | Yes, for split input (split and whole input differ) | Covered by #173 / #174 | As above |
| **P5** (`SyncState` preallocates 2 MiB per `Processor`) | A memory issue, not a correctness bug | No issue found; master still has `Vec::with_capacity(SYNC_BUFFER_SIZE)` | A possible small PR (allocate on the first `?2026h`). Low value to us: P5 stays harmless |
| **P19** (an unbounded OSC buffer with `std`) | Disputed | [#151](https://github.com/alacritty/vte/issues/151) closed ("So don't do that."); [PR #160](https://github.com/alacritty/vte/pull/160) (an opt-in cap) open since 2026-09 | Nothing; we keep P19 |
| **alacritty_terminal P1** (`MAX_CACHE_SIZE` 1 000 rows, 2.9 MB for the first history row at 120 columns) | A memory issue | No specific issue (the general [alacritty#5438](https://github.com/alacritty/alacritty/issues/5438)) | Optional issue. Alacritty runs one terminal per window, so it matters less to them |

The other alacritty_terminal patches (P2–P28) are xterm.js-parity ports or accessors. P28's overflow is in our own P7 code. None are upstream bugs.

### Recommendation
- **Two new posts are worth making** (with the user's OK):
  - an xterm.js issue for the narrowing overwrite;
  - a comment or PR on xterm.js #6102 for the per-line `_sync`.
- **Drop** the UTF-8 item from the report list (it is fixed upstream).
- **Wait** on vte #174.
- **The hidden-pane render** is already reported, with a fix PR open.

---

## Appendix: commands and data
- **Worktree:** `git worktree add --detach <scratchpad>\opt-research efdc5d4`.
- **Builds:** `CARGO_TARGET_DIR=<scratchpad>\lto\t-<name> cargo build --release -p kaava-supervisor --bin kaava-supervisor`, then `cargo test --release -p kaava-supervisor --lib --test vendored_engine --no-run`. The profile was set with `CARGO_PROFILE_RELEASE_LTO` / `CARGO_PROFILE_RELEASE_CODEGEN_UNITS`.
- **Benches:** `<lib test exe> --ignored --nocapture --exact engine::cold::tests::cold_writer_throughput` (and `short_line_flood_throughput`), and `<vendored_engine exe> --ignored --nocapture short_line_floods`, with `KAAVA_PERF_ROUNDS=5` and builds alternating, 3 rounds.
- **Idle:** a copy of the release exe renamed `kopt-idle.exe`, `run` with a scratch `KAAVA_STATE_DIR`, `Get-Counter '\Thread(kopt-idle*)\Context Switches/sec' -SampleInterval 1 -MaxSamples 30`.
- **ConPTY exports** (read from `conpty.dll`'s export table): `ClearPseudoConsole`, `ClosePseudoConsole`, `ConptyClearPseudoConsole`, `ConptyClosePseudoConsole`, `ConptyCreatePseudoConsole`, `ConptyCreatePseudoConsoleAsUser`, `ConptyPackPseudoConsole`, `ConptyReleasePseudoConsole`, `ConptyReparentPseudoConsole`, `ConptyResizePseudoConsole`, `ConptyShowHidePseudoConsole`, `CreatePseudoConsole`, `ReleasePseudoConsole`, `ResizePseudoConsole`.
- **Not verified:**
  - that NuGet 1.25.261109001 is built from tag v1.25.3131.0 (its flags, options and exports match the 1.25 branch);
  - OpenConsole's text measurement with no flag (since measured: graphemes, §1 "As built");
  - the real default size of an anonymous pipe;
  - whether EcoQoS is inherited;
  - how much `MemoryUsageTargetLevel = Low` actually trims.
