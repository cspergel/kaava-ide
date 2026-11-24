# Phase 0 · Headless VT in the supervisor: implementation plan

> **For Claude:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task by task.

**Goal:**
- **State:** the supervisor keeps every session's terminal state (screen, scrollback, modes, cursor, title) in a native headless VT.
- **Snapshots:** a full replay becomes an exact screen snapshot, a VT byte stream that rebuilds that state in a freshly reset xterm.js. This covers attach, reattach, resync, a restore's first show, and a catch-up the raw ring can no longer serve.
- **Queries:** the supervisor answers CPR for sessions no client sees.
- **Speed:** any tab shows in ≤ 50 ms, including one with 10 000 lines of history.
- **Reflow:** the engine and xterm.js reflow identically on resize, content below the cursor included.
- **Persistence:** the state can be persisted (the Phase 1 recovery hook).

This fixes the accepted limitation in `docs/plans/2026-11-22-phase0-terminal-spike.md` (its header, and Task 13 row 22): modes an app set once at startup are lost once the 4 MiB ring wraps.

**Decisions (2026-11-23, the user unless marked):**
1. **Engine: `alacritty_terminal` 0.26.0**, vendored with Kaava's patches; the vendoring is agreed. Licence: Apache-2.0, and `vte` is Apache-2.0 OR MIT. Each vendored crate keeps its licence and notice files, plus a `README.md` that records the upstream version, the crates.io checksum and every patch, as `vendor/conpty/` does.
2. **Resize: port xterm.js 6.0.0's reflow into the engine** (patch P7, Task 6). The engine and xterm.js then reflow identically. The port covers:
   - wrapped-line joining and splitting;
   - the cursor, and content below it;
   - the alternate screen, which does not reflow;
   - scrollback trimming;
   - wide characters at the wrap point.

   A cross-language test compares the engine's grid with a reference `@xterm/headless` cell by cell after each resize, on random and recorded streams. This replaces the earlier "resync after resize" task.
3. **Memory split (coordinator):** hot ≈ 1.5 MiB (the reflowing part), cold ≈ 1 MiB (serialized history).
4. **Raw ring (coordinator): 512 KiB, for catch-ups.** An engine that panics is contained. Its session then falls back to a full raw replay of what the ring holds. That loses modes past those 512 KiB, the old limitation, for that one session only; it is logged once.
5. **`@xterm/headless` 6.0.0 as a dev dependency of `apps/desktop` (coordinator):** for the fidelity, width, reply and reflow fixtures.

**Architecture:** each `Session` owns an `Engine` (`crates/kaava-supervisor/src/engine/`). It is fed every delivered chunk in `Session::send`, under the `sessions` lock, at the same point as the raw scrollback and the kitty scanner. Its stream offset is therefore exactly `Chunk::end`, and a snapshot taken at attach is atomic with the subscription, as the replay is today.

The engine has three parts:
- **The vendored `Term`.** It holds the screen plus a short *hot* history. Its resize is xterm.js's algorithm, ported to alacritty's grid.
- **A *cold* history.** Whole logical lines that scroll off the hot history are serialized to VT text (about 80 B per line) and capped at 1 MiB. When the client draws them, xterm.js wraps them at its current width, which is what its reflow produces for those lines.
- **A serializer.** It writes cold history, hot history, screen and state as one VT stream.

Everything else stays:
- **The raw ring.** It shrinks from 4 MiB to 512 KiB, and serves the pause feature's generic catch-up.
- **`vt.rs`.** It still owns the kitty flags (WT semantics), DA1 and the reply policy, and gains CPR / DSR and DECRQM from engine state.
- **The client.** It keeps xterm.js. It only learns the snapshot's size, so it can draw the snapshot at the size it was taken and then fit.

**Tech stack additions:**
- `alacritty_terminal` 0.26.0 and `vte` 0.15.0, under `vendor/`, through `[patch.crates-io]`.
- Dev-only on the client: `@xterm/headless` 6.0.0, the same xterm.js release as `@xterm/xterm`. Both are pinned exactly, since the engine's reflow and widths are xterm.js 6.0.0's.

**Scope:** Windows only, Claude Code + PowerShell, as in Phase 0. The supervisor gets:
- the engine, with xterm.js's widths and reflow;
- snapshots and cold history;
- CPR / DSR / DECRQM answering;
- a persistable snapshot API (no disk writes yet).

The UI keeps xterm.js and its web UI. The protocol change is additive, behind `welcome.features` `"snapshot"`.

**Out of scope:**
- A native renderer, or a native app.
- Writing snapshots to disk and restoring sessions across a supervisor restart (Phase 1 uses `Engine::restore`, Task 3).
- Grapheme clustering (xterm.js 6 + unicode11 does not cluster, so neither may the engine).
- Kitty graphics and sixel.
- OSC 4/10/11/12 palette *sets* and the title stack in snapshots (no Claude Code use found).
- A larger ConPTY pipe.
- Matching OpenConsole's own reflow: it differs from xterm.js's, today as before. OpenConsole re-learns the cursor with a CPR after a resize.

**Why alacritty_terminal (measured below):**
- It matched a reference xterm.js **cell for cell on realistic output** with a 300-line serializer: 0 differing cells in 1.2 million on the claude-like and flood streams, at 120×30 and across four resize sequences.
- It parses at **~200 MiB/s**: about 2 % of a core for a 3.7 MiB/s flood, which is within the measured noise.
- It is pure Rust under MSVC, with no third-party binary in the one process whose survival *is* the product.
- Zed ships it the same way: a fork pinned to a commit.

Each of its weaknesses is a patch:

| Weakness | Patch |
|---|---|
| Memory: 2.94 KB per history line at 120 columns, allocated 1 000 rows at a time | P1, plus the hot/cold split |
| A 2 MiB synchronized-update buffer per session | P5, plus `NoSync` |
| Widths differ from xterm.js's unicode11 on 0.77 % of codepoints | P3 |
| No public scroll region, main grid, title or history eviction | P2, P4 |
| No "written" bit, blink, overline or SGR 21 | P6 |
| Its reflow differs from xterm.js's | P7 |
| Its kitty stack has a bug and non-WT semantics | none: `vt.rs` stays, and the engine's kitty support is off |

**libghostty-vt 1.0.1** was measured as the runner-up and is not used:
- **For it:** 300–410 MiB/s; ~1.0 KB per line; a built-in VT formatter.
- **Against it:** Zig/C, 2 weeks old. Its Windows build is GNU-ABI only, so an MSVC binary needs `rust-lld` or Zig 0.17. Its Rust binding has one maintainer. Its reflow also differs from xterm.js's.

---

## Research results (2026-11-23, this PC: Windows 11 26200, 16 logical cores)

All numbers come from throwaway prototypes under the session scratchpad (`vt-research/`): a scratch `CARGO_TARGET_DIR`, scratch state directories, release builds. Streams were captured through the real path (`SessionManager` + bundled OpenConsole 1.25, 120×30):
- `kaava-loadgen claude-like 60 --seed 1`: 61 KiB, 122 lines.
- `kaava-loadgen flood 10 --seed 1`: 45.7 MB, about 4.5 MiB/s.
- A **torture** stream: 204 KiB. It holds every SGR attribute, 16/256/truecolor, underline styles and colour, CJK, emoji, VS16, ZWJ, flags, combining marks, OSC 8, a title, DEC line drawing, 320-column wrapped lines, an Ink-like 6-line redraw under `?2026`, kitty push, a scroll region, `?25l`, the mouse and focus modes, bracketed paste, application cursor and keypad, and DECSCUSR.

### Candidates

| | alacritty_terminal 0.26.0 | libghostty-vt 1.0.1 (`ghostty-vt` 0.9.0) | vt100 0.18.1 | wezterm-term |
|---|---|---|---|---|
| Licence | Apache-2.0 (vte: Apache-2.0 OR MIT) | MIT (binding Apache-2.0) | MIT | MIT |
| Maintenance | 0.26.0 2026-04-06; commits to 2026-11-18; Zed uses a pinned fork | 1.0.0 2026-11-06, 1.0.1 2026-11-11; semver ABI promise (snapshot format excluded); Rust binding first published 2026-10-08, one maintainer | 3 releases in Oct 2026 | **not on crates.io** (forks only); wezterm's last release 20240203 |
| Windows | pure Rust, MSVC | GNU-ABI prebuilt only; MSVC via `rust-lld` (linked and ran here) or Zig 0.17 | pure Rust | not published |
| Reflow on resize | yes (not the alternate screen); differs from xterm.js with content below the cursor | yes; differs too | **no**: out | yes (per source) |
| Kitty flags | buggy (a full-stack push removes from the *title* stack), non-WT semantics: **keep `vt.rs`** | tracked | no | yes |
| OSC 8, DECRQM, CPR | yes, yes, yes | yes, yes, yes | no | yes |
| Built-in VT serializer | no: ours (Task 4) | yes (no title, no DECSCUSR) | visible screen only | not checked |
| Parse: flood / claude-like / torture (4 KiB chunks) | **196 / 202–208 / 195 MiB/s** (183 at 80 B chunks) | 411 / 302 / 339 MiB/s | 78 / 132 MiB/s | — |
| Memory, 120 cols, 2k / 5k / 10k history lines (counting allocator; ghostty: private bytes over 10 terminals) | 5.72 / 14.15 / 28.14 MiB (2.94 KB/line, rows allocated 1 000 at a time), **+ 2.00 MiB** vte sync buffer per session; 0.17 MiB with no history | 2.29 / 5.33 / 10.28 MiB (1.52 MiB floor) | 3.47 / 8.51 / 16.85 MiB | — |

### CPU added to the supervisor

Method:
- **Before:** HEAD `5f448c6`.
- **After:** the same tree with a `Term` per session (2 000 lines, `NoSync`), fed in `Session::send`.
- Release builds in scratch target dirs, a scratch `KAAVA_STATE_DIR` per run.
- `kaava-echo-bench --scenario flood --hold-secs 25` (1 visible + 8 claude-like + 1 flood, all on the bench's connection, fast client).
- `perf-sample.ps1 -App kaava -StateDir … -Seconds 15` during the hold.

| Run | Flood rate | Supervisor CPU (% of one core) | Per MiB/s | Echo p50 / p95 / p99 (flood) | Supervisor private |
|---|---|---|---|---|---|
| before, round 1 | 4.34 MiB/s | 21.2 | 4.9 | 0.08 / 0.12 / 0.15 ms | 10.4 MiB |
| before, round 2 | 3.58 MiB/s | 19.8 | 5.5 | 0.12 / 0.18 / 0.22 ms | 10.3 MiB |
| engine, round 1 | 4.31 MiB/s | 17.8 | 4.1 | 0.08 / 0.13 / 0.20 ms | 10.3 MiB |
| engine, round 2 | 4.06 MiB/s | 20.0 | 4.9 | 0.11 / 0.17 / 0.33 ms (one 142 ms max) | 10.3 MiB |

- **No increase above run-to-run noise:** about ±2 points, with the flood's own rate varying 3.6–4.3 MiB/s.
- **Expected cost from the parse throughput:** 4.3 ÷ 196 ≈ 2.2 % of a core.
- **The 142 ms max** was one sample. Task 12 reruns with more rounds.
- **Idle echo** was 0.20 / 0.27–0.29 / 0.31–0.39 ms in all four runs.

### Fidelity: snapshot vs a reference xterm.js

Method:
- **Reference:** `@xterm/headless` 6.0.0 + `@xterm/addon-unicode11` 0.9.0 (`'11'`, as `main.ts`), 10 000 lines of scrollback, fed the raw capture.
- **Snapshot terminal:** a fresh one, given `FULL_RESET` then the prototype's snapshot.
- **Compared** bottom-aligned, every cell: characters (combining included), width, fg, bg, flags, underline style and colour, OSC 8 URI, plus `isWrapped`, the cursor, `term.modes`, cursor visibility, the alternate buffer and the title.
- **"Engine grid"** compares the engine's own cells with the reference, with no serializer in between.
- **Caveat:** the prototype compared `' '` and `''` as equal. Erased and written cells are told apart only after P6; Task 5 compares them strictly.

| Stream (120×30) | Lines | Snapshot | Serialize | Cells differing (snapshot / engine grid) | Cursor, modes, title |
|---|---|---|---|---|---|
| claude-like | 122 | 10 KB | 0.08 ms | **0 / 0** | equal |
| flood, 10 000 lines of history | 10 030 | 782 KB | 6.6 ms | **0 / 0** of 1 203 600 | equal |
| torture | 151 | 29 KB | 0.23 ms | 720 / 530, all blink, overline and SGR 21 (fixed by P6); 1 `isWrapped` (below) | equal |
| libghostty-vt formatter, torture (`unwrap`) | 151 | 34 KB | 0.17 ms | 0; the same 1 `isWrapped` | no title, no DECSCUSR |

- **The `isWrapped` case is a model difference.** alacritty marks "continues below" on the wrapping row, xterm.js "continues above" on the next row. When a scroll region moves the second row away, they disagree about the row now below. P7 makes the engine keep xterm.js's flag (Task 6).
- **DECSCUSR:** the prototype always wrote one. With no app-set style, that turned Kaava's blinking cursor into a steady block. Task 4 writes it only if the app set one.

### Resize and reflow: engine vs xterm.js (before P7)

ConPTY (OpenConsole 1.25) **emits nothing on a resize**. Measured: three resizes of an idle session produced 0 bytes. It reflows its own buffer and later asks the terminal for the cursor with a CPR, so the terminal (and the engine) must reflow on its own.

Each stream was fed at 120×30, then resized in both, and the engine grid and its snapshot were compared with xterm.js:

| Stream | 80×30 | 80×30 → 100×24 | 60×20 → 140×40 | 200×50 |
|---|---|---|---|---|
| claude-like | 0 | 0 | 0 | 0 |
| flood (10 000 lines) | 0 | 0 | 0 | 0 |
| 40 × 155-column wrapped lines | 0 | 0 | 0 | 0 |
| torture prefix (wide chars, emoji, links, 320-column lines), cursor on the last row | 0 (flags only) | | | 0 (flags only) |
| the same, cursor moved up to row 10, content below it | **70 % of cells differ** | | **differs** | **differs** |
| 60 ASCII lines, cursor moved to row 10 | content equal, **cursor row differs** | | | rows differ |

The causes, from xterm.js 6.0.0's sources (`src/common/buffer/Buffer.ts`, `BufferReflow.ts`), are what P7 ports:
- **Row changes are cursor-relative.** Rows shrinking pop blank lines below the cursor first, and only then scroll. Rows growing pull lines back from scrollback only when nothing is below the cursor. alacritty always keeps the bottom anchored.
- **The cursor's own wrapped line is never reflowed** (`reflowCursorLine` is `false` by default). When the columns shrink, it is truncated, and its tail is lost.
- **Trimmed length comes from "has content".** A written space counts, an erased cell does not, and a background-only cell does not.
- **Wide characters at a new wrap point** move to the next row and leave a null cell behind.
- **`savedY` and `ybase` are adjusted** by the reflow.

### Widths: engine vs xterm.js 6 + unicode11

Over the 149 186 codepoints assigned in Unicode 15:
- **alacritty differs on 1 146 (0.77 %).** 817 are 2 against 1 (Unicode 12+ emoji such as 🫠, the Yijing trigrams). 301 are 0 against 1 (soft hyphen, Arabic marks).
- **libghostty-vt differs on 1 110**, regional indicators included.
- **Everything Claude Code draws agrees:** ✓ ✗ ✅ 🚀 ❤ ⭐ ⚠ ⚙ ✨ 👀 🤖 👍, CJK, Hangul, box drawing, braille spinners, `…` and `●`; VS16 and ZWJ are 0 on both sides.

P3 (Task 2) gives the engine xterm.js's own table, checked by a fixture, which brings the count to 0. Windows Terminal (grapheme mode) differs from both; that gap is unchanged.

### Snapshot parse cost in xterm.js (headless, min of 7 after a warm-up; medians are timer-quantized)

| Frame | Size | Parse |
|---|---|---|
| snapshot, 1 000 lines (flood / claude-like) | 78 / 84 KB | 3.2 / 1.6 ms |
| snapshot, 5 000 lines | 383 / 411 KB | 5.9 / 5.4 ms |
| snapshot, 10 000 lines | 764 / 819 KB | **9.9 / 11.7 ms** |
| today's whole raw replay, 4 MiB (flood / claude-like) | 4 MiB | 35.6 / 44.6 ms |

In WebView2 a 4 MiB replay measured 91–118 ms click-to-drawn, about 2.3× this parse. Expected for a 10 000-line snapshot: about 25–30 ms.

---

## Performance and parity gates

Each is measured in Task 12. A FAIL blocks the merge, or gets a recorded deferral with the user's agreement.

Final results: Task 12, "As built" (release builds on this PC, 2026-11-24, at `5aa438d`), and its "G1 fix: as built" (after `fd433ba`), which closed G1.

| # | Gate | Budget | Research | Final | Result |
|---|---|---|---|---|---|
| G1 | Supervisor CPU, `--scenario flood` (fast client), engine on vs off, median of ≥ 4 rounds each | ≤ +3 points of one core | within noise; ≈ 2.2 % expected | After the G1 fix (Task 12, "G1 fix: as built"): (a) bench flood **+0.7** (17.3 vs 16.6); (b) the same 8 claude-like + 1 flood with no client attached **+0.4** (13.6 vs 13.1); (c) `yes` through ConPTY **+2.0** (5.5 vs 3.5), the program writing 16.1 MiB/s as without the engine. At `5aa438d`: +1.8, +3.7, +35 | PASS (each) |
| G2 | Engine parse throughput, flood and claude-like, 4 KiB chunks | ≥ 150 MiB/s | 196 / 202–208 | parse 278 / 256 (torture 175); `Engine::feed` with the cold writer 159 / 237 (torture 145; `fd433ba` in the same session 149 / 226 / 142: the same code); as a session feeds it (`Engine::feed_deferred`) 279 / 235 on these fixtures, 1 087–1 104 on a steady flood | PASS (the parse, and a session's feed); `Engine::feed` itself is unchanged, 149–159 between runs |
| G3 | Echo latency (unchanged gates) | idle p95 ≤ 1 ms, p99 ≤ 5 ms; flood p95 ≤ 15 ms, p99 ≤ 50 ms | idle 0.20 / 0.27 / 0.31 | idle p95 0.28–0.30, p99 0.32–0.41; flood p95 0.11–0.12, p99 0.16–0.22; 20 sessions p95 0.27–0.30, p99 0.35 ms (after the G1 fix) | PASS |
| G4 | One busy session at 120×30 (engine + cold + raw ring; counting allocator) | ≤ 4 MiB; empty session ≤ 0.5 MiB | design ≈ 3.0 MiB | 3.47 MiB (0.50 raw ring, 2.72 engine); 0.25 MiB with 10 lines; a flood held back (G1 fix) takes at most 41 KB more than a full engine, 1.3 MiB less while it is held | PASS |
| G5 | Supervisor private bytes, 20 sessions (`--scenario agents --fill-lines 10000`) | ≤ 130 MiB | design ≈ 80 MiB | 78.0 / 78.4 MiB; 78.9 / 79.1 after the G1 fix | PASS |
| G6 | Snapshot build under the `sessions` lock | ≤ 2 ms; frame ≤ 1.1 MB for 10 000 lines | 0.65 ms / 1 000 lines; 782 KB / 10 030 | 0.42 ms, 939 KB for 10 031 lines (0.46 ms after the G1 fix). A tab holding a flood's lines back parses them first: 1.3 ms more for `yes`, 5.4–5.8 ms for the loadgen flood | PASS for what it measures; **over 2 ms** for a snapshot of a tab holding a flood (G1 fix) |
| G7 | Tab show, click to drawn (WebView2, `kaava:switch`): a 10 000-line tab restored hidden; a quiet 4 MiB tab; the tab flooding at 3.7 MiB/s | ≤ 50 ms each | today 94–118 ms | 14.8 / 12.8; 9.9 / 17.2; 35.3 / 36.8 first, 26.6–47.8 later; catch-ups 10.0–13.1 ms. After the G1 fix, against `fd433ba` in the same session: the flood tab 42.5 / 40.6 first (37.9 / 35.1), 31.2–37.5 later (25.7–33.3) | PASS |
| G8 | Fidelity at fixed size (claude-like, flood-tail, torture) vs reference xterm.js, erased vs written cells told apart | 0 differing cells; cursor, modes and title equal | 0 / 0 / 720 (attributes P6 adds) | 0 / 0 / 0 (`snapshot.fidelity.test.ts`); differential 2 000 + 2 000 live: 0 unexplained | PASS |
| G9 | **Reflow:** the engine grid vs reference xterm.js after every resize: the recorded scenarios (Task 6) and ≥ 2 000 random seeds | 0 differing cells, `isWrapped`, cursor and saved cursor equal, after every step | today: 0 with the cursor on the last row, up to 70 % otherwise | 22 scenarios + 96 + 24 found; 2 000 seeds with resizes and 2 000 at a fixed size: 0 grid differences | PASS |
| G10 | Widths, every codepoint | 0 mismatches | 1 146 before P3 | 0 | PASS |
| G11 | Round trip: engine → snapshot → fresh engine → snapshot | byte for byte equal | (new) | every committed case | PASS |
| G12 | Queries: CPR, DSR 5, DECRQM, DA1 and kitty answered exactly once, and identical to xterm.js's replies (fixture) | exact | (new) | 71 fixture cases, `REPLIES_KNOWN` empty | PASS |
| G13 | Engine resize (P7) at 120 ↔ 80 columns with a full hot history (≈ 2 500 rows), under the lock | ≤ 3 ms | (new) | 0.92 ms (120 ↔ 80), 1.02 ms (60 ↔ 40); 0.63 / 0.93 ms after the G1 fix | PASS |

---

## Memory strategy (budget: supervisor ≤ 50 MiB + 4 MiB per session; 20 sessions)

alacritty costs 2.94 KB per history line at 120 columns: 30 MB for 10 000 lines, and 600 MB for 20 such tabs. xterm.js keeps 10 000 lines in the UI (`TERMINAL_OPTIONS.scrollback`); a snapshot needs no more. Per session:

| Part | What | Cap | 120 cols |
|---|---|---|---|
| Hot engine | screen + newest `hot_lines` history rows; reflows with P7 | `HOT_BUDGET` 1.5 MiB → `hot_lines = clamp(HOT_BUDGET / (cols × 24 + 32) − rows, 200, 2000)` | ≈ 500 lines |
| Cold history | whole logical lines evicted from the hot history, serialized in a form that does not depend on the width they had (SGR, OSC 8, written vs erased cells, runs of erased cells as gaps laid out at the snapshot's width; a wrapped row continues without a line break) | `COLD_CAP` 1 MiB and 10 000 lines (as built: not 10 000 − `hot_lines`, which fell at a narrower width and dropped lines for good); a line still open (one endless line) is held to 10 000 rows and the same bytes, its oldest rows dropped | ≈ 12 000 lines at ~80 B |
| Raw ring | last delivered bytes: catch-ups, and the fallback after an engine panic | `RAW_RING` 512 KiB (was 4 MiB) | 0.5 MiB |
| vte sync buffer | removed (P5; never used, given `NoSync`) | 0 | 0 (was 2 MiB) |

A busy session costs about 3.0 MiB, and an idle shell under 0.5 MiB (P1 grows rows 64 at a time). For 20 sessions that is ≈ 20 MiB base + 60 MiB = **80 MiB**, against 130 MiB.

**Why cold lines can stay text across resizes.** Only the hot part reflows inside the engine. Cold lines are drawn by xterm.js at the client's current width, and for whole logical lines xterm.js's reflow and xterm.js's autowrap produce the same rows. Task 6 tests exactly that: snapshot after resizes vs a reference that reflowed. The known exceptions are under Risks (5).

**Compression is held in reserve.** If G5 fails, compress the cold ring (e.g. `lz4_flex`); it is not built until a gate needs it.

---

## Protocol (additive; backward-compatible through `welcome.features`)

**`welcome.features` gains `"snapshot"` (`FEATURE_SNAPSHOT`).** It says: the frame after a plain `attached` (no `catch_up`) is a snapshot drawn at `attached.cols × attached.rows`.

**`attached` gains `cols` and `rows`** (u16). Both are optional, sent only with a plain `attached` from a supervisor that lists `snapshot`. The client:
1. resets, as today;
2. resizes its terminal to that size (ordered after the reset, through a write callback);
3. writes the frame;
4. once it is parsed, fits the pane (xterm.js reflows; the engine does the same when `resize` arrives) and sends `resize` if the size differs.

**Unchanged:**
- `catch_up`: the frame is still only the missed bytes.
- `kitty_flags`.
- The rule that queries in a replay or catch-up are not the client's to answer. A snapshot contains no queries; the reply guard stays.
- The win32-input-mode state. The snapshot ends with `?9001h` when ConPTY set it, so `SessionView.win32` follows.

**Compatibility:**

| UI | Supervisor | Behaviour |
|---|---|---|
| new | old | raw replays, exactly as today |
| old | new | it ignores `cols`/`rows` and draws the snapshot at its own size (only on a downgrade; no worse than today's raw replay at another size) |
| new | new | snapshots, at the right size |

**What the supervisor sends:**

| Event | Frame |
|---|---|
| `attach`, a resync, a `resume` with no usable position | `attached` + snapshot |
| `resume` within the raw ring and ≤ `CATCH_UP_MAX` (256 KiB, ≈ 3 ms to parse) missed | `attached {catch_up}` + missed bytes |
| `resume` with more missed | snapshot |
| the session's engine has panicked | `attached` (no size) + raw replay of the 512 KiB ring, as today |
| channel attach (tests, tools) | `Attachment::snapshot()` is still the raw scrollback; `Attachment::screen` (new) is the snapshot |

The shared fixtures gain `welcome` listing `snapshot`, `attached_snapshot` (`cols` 120, `rows` 30) and `attached_no_size`. `contract.rs`, `server_contract.rs` and `protocol.test.ts` check them, including the u16 range.

---

## Migration path (from the raw ring and catch-up)

The pause feature's generic catch-up (stream offsets, `Backlog::close` positions, `catch_up` frames, owed replies) is kept as is. What changes is only which frame a full replay holds, and the raw ring's size.

1. **The engine on its own (Tasks 1–6):** vendored crate, widths, engine, serializer, fixed-size fidelity, the reflow port. Nothing in the supervisor uses it yet.
2. **Shadow (Task 7):** the engine is fed in every session and measured (G1–G6). No protocol change, and clients still get raw replays. Revert by removing one call.
3. **Queries (Task 8):** CPR / DSR 5 / DECRQM from engine state. DECRQM was always "not recognized" while detached; it now gives real values.
4. **Snapshots (Tasks 9–11):** behind `FEATURE_SNAPSHOT`, plus the `CATCH_UP_MAX` rule and the 512 KiB ring. The tests that pinned "wrapped ring → whole replay" now pin "→ snapshot".
5. **Docs (Task 13):** the accepted limitation and Phase 0 Task 13 row 22 are closed, and `FULL_RESET`'s comment in `session.ts` is updated.

**Persistence hook for Phase 1:** `Engine::snapshot()` rebuilds the state in xterm.js or in a fresh `Engine` (G11). Persisting means writing the snapshot, the kitty flags, the win32 flag and the title. Restoring a dead session's history means `Engine::restore(cols, rows, bytes)`.

---

## Conventions for every task

As in the Phase 0 plan:
- Paths are relative to the repo root; the shell is PowerShell (prefix `$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path";` if needed).
- Tests must earn their pass: real output, a boundary and a failing case, never a value the test made itself. Each new test is seen failing first, and each task's core is mutation-checked: break the code deliberately and watch a test fail.
- Commit per task.
- **Never build into the user's `target\` while their Kaava runs from `target\debug`.** Use `$env:CARGO_TARGET_DIR = "$env:TEMP\kaava-vt-target"` for every build and test of this plan, and a scratch `KAAVA_STATE_DIR` for anything that starts a supervisor.

---

### Task 1: Vendor `vte` 0.15.0 and `alacritty_terminal` 0.26.0 with patches P1–P6

**Files:**
- Create: `vendor/vte/0.15.0/` and `vendor/alacritty_terminal/0.26.0/`. Each is the crate as published, unpacked from the `.crate` in `~/.cargo/registry/cache` (its `.crate` SHA-256 equals the `Cargo.lock` checksum; record it). Upstream files are kept: `LICENSE-APACHE`, `LICENSE-MIT` (vte), and a `NOTICE` if present.
- Create: `vendor/vte/0.15.0/README.md` and `vendor/alacritty_terminal/0.26.0/README.md`. Each records the upstream version, the crates.io URL and checksum, the licence, and every patch (what, why, and how to re-apply on an update), as `vendor/conpty/1.25.261109001/README.md` does for ConPTY. It also carries the Apache-2.0 §4(b) statement that the files were modified.
- Modify: `Cargo.toml` (workspace `[patch.crates-io]`), `crates/kaava-supervisor/Cargo.toml`, `README.md` ("Third-party binaries" becomes "Third-party code": two lines)
- Test: `crates/kaava-supervisor/tests/vendored_engine.rs`, `tests/common/alloc.rs` (a counting `#[global_allocator]` for that test binary only)

The patches:
- **P1** `grid/storage.rs`: `MAX_CACHE_SIZE` 1 000 → 64 (allocation granularity of history rows).
- **P2** `term/mod.rs`, read accessors:
  - `scroll_region() -> Range<Line>`;
  - `main_grid() -> &Grid<Cell>` (the inactive grid while the alternate screen is up);
  - `active_charset() -> CharsetIndex`;
  - `title() -> Option<&str>`;
  - `cursor_style_set() -> Option<CursorStyle>` (the app's DECSCUSR, `None` if never set).
- **P3** `Config::char_width: fn(char) -> Option<usize>`, defaulting to `UnicodeWidthChar::width`. It is used in `Term::input` instead of `c.width()`.
- **P4** `Term::drain_history(keep, f: impl FnMut(&Row<Cell>, bool /* continues below */))`. It hands over the history rows older than the newest `keep`, oldest first, then drops them. It **only cuts between logical lines**: it never leaves the hot part starting with a row that continues a drained one.
- **P5** `vte` `SyncState::default`: `Vec::new()` instead of `Vec::with_capacity(SYNC_BUFFER_SIZE)` (2 MiB per `Processor`).
- **P6** cell flags and attributes:
  - `Flags` goes from `u16` to `u32`. `Cell` stays 24 bytes (asserted).
  - New bits: `WRITTEN`, set by `Term::input` on the cell it prints and never by erase, scroll or reset fills (xterm.js's "has content"); `BLINK`, for SGR 5/6 and cleared by 25; `OVERLINE`, for SGR 53 and cleared by 55.
  - `vte`'s SGR table: `[21]` → `DoubleUnderline` (xterm.js's reading; was `CancelBold`); new `Attr::Overline` / `CancelOverline` for 53 / 55.

`Cargo.toml` (workspace)
```toml
[patch.crates-io]
# Kaava's patched copies: see vendor/*/README.md. Versions must match exactly.
vte = { path = "vendor/vte/0.15.0" }
alacritty_terminal = { path = "vendor/alacritty_terminal/0.26.0" }
```

`crates/kaava-supervisor/Cargo.toml`
```toml
alacritty_terminal = { version = "=0.26.0", default-features = false }
```

**Step 1: Failing tests** (`tests/vendored_engine.rs`)

```rust
use alacritty_terminal::{
    event::VoidListener,
    grid::Dimensions,
    index::{Column, Line},
    term::{Config, Term, cell::{Cell, Flags}, test::TermSize},
    vte::ansi::{Processor, Timeout},
};

mod common;

#[derive(Default)]
struct NoSync;
impl Timeout for NoSync {
    fn set_timeout(&mut self, _: std::time::Duration) {}
    fn clear_timeout(&mut self) {}
    fn pending_timeout(&self) -> bool { false }
}

fn term(history: usize) -> (Term<VoidListener>, Processor<NoSync>) {
    let cfg = Config { scrolling_history: history, ..Config::default() };
    (Term::new(cfg, &TermSize::new(120, 30), VoidListener), Processor::new())
}

#[test]
fn p5_a_processor_does_not_preallocate_the_sync_buffer() {
    let live = common::alloc::measure(|| Processor::<NoSync>::new());
    assert!(live < 64 * 1024, "Processor::new holds {live} bytes (was 2 MiB)");
}

#[test]
fn p1_history_rows_are_allocated_in_small_steps() {
    let (mut t, mut p) = term(2_000);
    let grown = common::alloc::measure_growth(|| p.advance(&mut t, &b"x\r\n".repeat(31))); // 1 history row
    assert!(grown < 100 * 3_000, "one history row allocated {grown} bytes (was ~2.9 MB)");
}

#[test]
fn p2_scroll_region_title_main_grid_and_cursor_style_are_readable() {
    let (mut t, mut p) = term(100);
    assert_eq!(t.cursor_style_set(), None);
    p.advance(&mut t, b"main\x1b]2;hello\x07\x1b[5 q\x1b[3;18r\x1b[?1049halt");
    assert_eq!(t.scroll_region(), Line(2)..Line(18));
    assert_eq!(t.title(), Some("hello"));
    assert_eq!(t.main_grid()[Line(0)][Column(0)].c, 'm');
    assert!(t.cursor_style_set().is_some());
}

#[test]
fn p3_the_configured_width_function_decides_cell_widths() {
    fn all_narrow(_: char) -> Option<usize> { Some(1) }
    let cfg = Config { char_width: all_narrow, ..Config::default() };
    let (mut t, mut p) = (Term::new(cfg, &TermSize::new(120, 30), VoidListener), Processor::<NoSync>::new());
    p.advance(&mut t, "日x".as_bytes());
    assert_eq!(t.grid().cursor.point.column.0, 2);
}

#[test]
fn p4_drain_history_hands_over_the_oldest_whole_lines() {
    let (mut t, mut p) = term(1_000);
    for n in 0..100 { p.advance(&mut t, format!("line {n}\r\n").as_bytes()); }
    let mut drained = Vec::new();
    t.drain_history(40, |row, _| drained.push(row[Column(5)].c));
    assert_eq!(t.grid().history_size(), 40);
    assert_eq!((drained.len(), drained[0]), (31, '0')); // 71 in history, oldest first
    // A logical line is never split: a 3-row wrapped line straddling the cut goes whole.
    let (mut t, mut p) = term(1_000);
    p.advance(&mut t, format!("{}\r\n", "w".repeat(300)).as_bytes());
    for n in 0..60 { p.advance(&mut t, format!("line {n}\r\n").as_bytes()); }
    let keep = t.grid().history_size() - 2; // the cut would fall inside the wrapped line
    t.drain_history(keep, |_, _| {});
    assert_eq!(t.grid().history_size(), keep - 1, "the line's last row went with its first two");
}

#[test]
fn p6_written_blink_overline_and_sgr21_are_kept_in_24_byte_cells() {
    assert_eq!(std::mem::size_of::<Cell>(), 24);
    let (mut t, mut p) = term(0);
    // Column 10 is written first, then erased by the EL.
    p.advance(&mut t, b"xxxxxxxxxxxx\ra \x1b[5mb\x1b[25m\x1b[53mc\x1b[55m\x1b[21md\x1b[24m\x1b[K");
    let row = &t.grid()[Line(0)];
    assert!(row[Column(1)].flags.contains(Flags::WRITTEN), "a written space has content");
    assert!(!row[Column(10)].flags.contains(Flags::WRITTEN), "an erased cell has none");
    assert!(row[Column(2)].flags.contains(Flags::BLINK));
    assert!(row[Column(3)].flags.contains(Flags::OVERLINE));
    assert!(row[Column(4)].flags.contains(Flags::DOUBLE_UNDERLINE));
}
```

**Step 2:** `cargo test -p kaava-supervisor --test vendored_engine` fails to compile without the patches (no `char_width`, `scroll_region`, `drain_history` or `WRITTEN`). With the copies vendored but unpatched, `p5` and `p1` fail on their numbers.

**Step 3:** apply P1–P6; every hunk is listed in the vendored `README.md`.

**Step 4:** → 6 pass. The vendored crates' own tests still pass (`cargo test --manifest-path vendor/alacritty_terminal/0.26.0/Cargo.toml`), with expectations updated only where P6 changes SGR 21. `cargo tree -i vte` shows only the path copy.

**Step 5:** commit `build(supervisor): vendor alacritty_terminal 0.26 and vte 0.15 with Kaava's patches`.

---

### Task 2: xterm.js's unicode11 width table, in Rust, held to the addon by a fixture

**Files:**
- Modify: `apps/desktop/package.json`:
  - devDependency `@xterm/headless` `6.0.0`;
  - `@xterm/xterm` and `@xterm/addon-unicode11` pinned to exactly `6.0.0` and `0.9.0` (no caret: the engine's widths and reflow are this release's).
- Create: `apps/desktop/scripts/dump-widths.mjs`
- Create: `crates/kaava-supervisor/fixtures/unicode11-widths.txt` (run-length ranges, `start end width`, hex)
- Create: `crates/kaava-supervisor/src/engine/width.rs` (+ `build.rs` generating `width_table.rs` from the fixture)
- Test: `apps/desktop/src/widths.test.ts`, `width.rs` inline

`dump-widths.mjs`
```js
// xterm.js 6's unicode11 widths as ranges: the supervisor's engine uses exactly these (a different
// width shifts the rest of the row in a snapshot). Run: node scripts/dump-widths.mjs
import { writeFileSync } from 'node:fs';
import { Terminal } from '@xterm/headless';
import { Unicode11Addon } from '@xterm/addon-unicode11';
const t = new Terminal({ allowProposedApi: true });
t.loadAddon(new Unicode11Addon());
t.unicode.activeVersion = '11';
const w = (cp) => t._core.unicodeService.wcwidth(cp);
let out = '# xterm.js 6.0.0 + addon-unicode11 0.9.0 wcwidth (scripts/dump-widths.mjs)\n';
for (let cp = 0, start = 0; cp <= 0x110000; cp++) {
  if (cp === 0x110000 || w(cp) !== w(start)) {
    out += `${start.toString(16)} ${(cp - 1).toString(16)} ${w(start)}\n`;
    start = cp;
  }
}
writeFileSync(new URL('../../../crates/kaava-supervisor/fixtures/unicode11-widths.txt', import.meta.url), out);
```

**Step 1: Failing tests:**
- `widths.test.ts`: the committed fixture equals what the installed addon produces now.
- `width.rs`:

```rust
#[test]
fn every_printable_codepoint_has_xterm_js_unicode11_width() {
    let mut checked = 0u32;
    for line in include_str!("../../fixtures/unicode11-widths.txt").lines().filter(|l| !l.starts_with('#')) {
        let f: Vec<&str> = line.split(' ').collect();
        let (a, b, w) = (u32::from_str_radix(f[0], 16).unwrap(), u32::from_str_radix(f[1], 16).unwrap(), f[2].parse::<usize>().unwrap());
        for cp in a.max(0x20)..=b {
            if (0x7f..0xa0).contains(&cp) { continue; } // controls are executed, never printed
            if let Some(c) = char::from_u32(cp) {
                assert_eq!(char_width(c), Some(w), "U+{cp:04X}");
                checked += 1;
            }
        }
    }
    assert!(checked > 1_000_000);
}

#[test]
fn the_cases_unicode_width_gets_differently_follow_xterm() {
    assert_eq!(char_width('\u{1FAE0}'), Some(1)); // 🫠 (Unicode 14): unicode-width 2
    assert_eq!(char_width('\u{AD}'), Some(1));    // soft hyphen: unicode-width 0
    assert_eq!(char_width('\u{2630}'), Some(1));  // ☰
    assert_eq!(char_width('日'), Some(2));
    assert_eq!(char_width('\u{301}'), Some(0));
}
```

**Step 3:** `build.rs` turns the fixture into a sorted `static` range table; `char_width` binary-searches it, with an ASCII fast path.

**Step 4:** `pnpm test widths`, `cargo test -p kaava-supervisor engine::width` → pass.

**Step 5:** commit `feat(supervisor): xterm.js unicode11 widths for the engine, checked against the addon`.

---

### Task 3: `Engine`: a session's headless terminal

**Files:**
- Create: `crates/kaava-supervisor/src/engine/mod.rs`; `src/lib.rs` (`pub mod engine;`)
- Test: inline

```rust
//! A session's terminal state: the vendored alacritty_terminal `Term` (vendor/alacritty_terminal),
//! fed every delivered byte (`session::Session::send`), resized as xterm.js 6.0.0 resizes (P7).
//! Synchronized output (`?2026`) is applied at once: a headless engine draws nothing, and holding
//! bytes back would make its state, its snapshot and its CPR answers lag the stream. Kitty flags
//! stay in `vt.rs` (WT semantics): the engine's own kitty support is off.
use alacritty_terminal::{
    event::{Event, EventListener},
    grid::Dimensions,
    term::{Config, Term, TermMode, test::TermSize},
    vte::ansi::{Processor, Timeout},
};

pub mod cold;
pub mod snapshot;
pub mod width;

/// Bytes of cells the hot history may hold (the plan's memory strategy).
pub const HOT_BUDGET: usize = 3 * 512 * 1024;
/// xterm.js's own minimum (`BufferService` `MINIMUM_COLS` / `MINIMUM_ROWS`).
pub const MIN_COLS: u16 = 2;
pub const MIN_ROWS: u16 = 1;

#[derive(Default)]
struct NoSync;
impl Timeout for NoSync {
    fn set_timeout(&mut self, _: std::time::Duration) {}
    fn clear_timeout(&mut self) {}
    fn pending_timeout(&self) -> bool { false }
}

/// The engine answers nothing itself: `vt.rs` and `Session` decide who answers each query.
#[derive(Clone, Copy)]
struct Silent;
impl EventListener for Silent {
    fn send_event(&self, _: Event) {}
}

pub struct Engine {
    term: Term<Silent>,
    parser: Processor<NoSync>,
    cold: cold::Cold,
    /// ConPTY's win32-input-mode (`?9001`): ignored by the engine, carried by a snapshot.
    win32: bool,
}

/// History rows the hot part keeps at `cols` × `rows`.
pub fn hot_lines(cols: usize, rows: usize) -> usize {
    (HOT_BUDGET / (cols * 24 + 32)).saturating_sub(rows).clamp(200, 2_000)
}

impl Engine {
    pub fn new(cols: u16, rows: u16) -> Self {
        let (c, r) = (cols.max(MIN_COLS) as usize, rows.max(MIN_ROWS) as usize);
        let cfg = Config { scrolling_history: hot_lines(c, r) + 64, kitty_keyboard: false, char_width: width::char_width, ..Config::default() };
        Self { term: Term::new(cfg, &TermSize::new(c, r), Silent), parser: Processor::new(), cold: cold::Cold::default(), win32: false }
    }

    /// Applies delivered output; whole lines leaving the hot history go to the cold history.
    pub fn feed(&mut self, bytes: &[u8]) {
        self.parser.advance(&mut self.term, bytes);
        let keep = hot_lines(self.term.columns(), self.term.screen_lines());
        if self.term.grid().history_size() > keep + 32 {
            let cold = &mut self.cold;
            self.term.drain_history(keep, |row, continues| cold.push_row(row, continues));
        }
    }

    /// xterm.js's resize (P7), clamped to xterm.js's minimum size; the hot budget follows.
    pub fn resize(&mut self, cols: u16, rows: u16) { /* Term::resize; set_options with the new hot_lines + 64 */ }
    pub fn set_win32(&mut self, on: bool) { self.win32 = on; }
    /// The cursor as xterm.js reports it (`InputHandler.deviceStatus`): `buffer.y + 1`, `buffer.x + 1`.
    /// Origin mode is ignored, and the column is `cols + 1` while a wrap is pending (xterm.js's `x == cols`).
    pub fn cursor_report(&self) -> (usize, usize) { /* … */ }
    pub fn mode(&self) -> TermMode { *self.term.mode() }
    pub fn snapshot(&self, out: &mut Vec<u8>) { snapshot::write(&self.term, &self.cold, self.win32, out) }
    /// Phase 1: a fresh engine rebuilt from a stored snapshot (G11).
    pub fn restore(cols: u16, rows: u16, snapshot: &[u8]) -> Self { let mut e = Self::new(cols, rows); e.feed(snapshot); e }
}
```

**Step 1: Failing tests:**
- `synchronized_output_is_applied_at_once`: `?2026h` + text with no `?2026l` is in the grid.
- `an_empty_engine_holds_little_memory`: < 512 KiB, counting allocator.
- `hot_lines_shrink_as_columns_grow`: 120 → about 500, 300 → 200, clamped.
- `history_beyond_hot_lines_moves_to_cold_in_order`: 3 000 numbered lines; cold text + hot rows = every line, once, in order.
- `cursor_report_matches_xterm_for_pending_wrap_and_origin_mode`.
- `sizes_are_clamped_to_xterms_minimum`: 0×0 → 2×1.

**Step 3:** implement. `feed` must never panic out of `Session::send` (Task 7 contains it).

**Step 4:** `cargo test -p kaava-supervisor engine::` → pass.

**Step 5:** commit `feat(supervisor): the session engine (alacritty_terminal, synchronized output applied at once)`.

---

### Task 4: The snapshot serializer

**Files:**
- Create: `crates/kaava-supervisor/src/engine/snapshot.rs`, `src/engine/cold.rs`
- Test: inline (round trips; Task 5 holds it to xterm.js)

It writes, in order, for a terminal just reset (`ESC c`, written by the client first):
1. **The cold history:** its bytes as stored (logical lines, each ending in `SGR 0` + CRLF).
2. **With the alternate screen up, the main grid first:** history and screen, the main cursor via CUP, then `?1049h` (saves the main cursor and switches screens).
3. **The active grid's rows, oldest first.** For each row:
   - **Cells marked `WRITTEN`** are written with their pen. Combining chars follow their base char. Wide chars are written once, skipping their spacer. A leading wide-char spacer at a row end is skipped.
   - **Erased cells (not `WRITTEN`)** are skipped with CUF. Where they run to the row's end, `EL` is written with the run's background if it is not the default, so they stay null cells with a background, as in xterm.js.
   - **A wrapped row** (xterm.js `isWrapped` on the next row, kept by P7) is written through its last column with no CRLF, so the text wraps in xterm.js and sets the same flag.
   - **The pen** changes only when the next cell's differs: `SGR 0;…`, 16/256/RGB, `4:n` underline styles, `58;2` / `58;5`, blink `5`, overline `53`.
   - **OSC 8** opens and closes (with `id=`) as the link changes, and closes at the row end.
   - **Between rows:** `SGR 0` if the pen is not default, then CRLF. The last row ends with nothing.
4. **State:**
   - the saved cursor (CUP, pen, `ESC 7`);
   - DECSTBM if it is not the full screen;
   - G0/G1 and SO/SI;
   - modes: `?1h`, `ESC =`, `?1000h`/`?1002h`/`?1003h`, `?1005h`/`?1006h`, `?1004h`, `?2004h`, `4h`, `20h`, and `?7l` last;
   - `?9001h` if set;
   - DECSCUSR only if the app set one;
   - OSC 2 title.
5. **The cursor:**
   - origin mode: `?6h`, then CUP relative to the region;
   - a pending wrap: CUP to the last column and rewrite that cell;
   - then the template pen;
   - then `?25l` if hidden.

No query is ever written.

`Cold` stores rows serialized by the same row writer (3), concatenated: a row that continues below gets no CRLF. It evicts whole logical lines past `COLD_CAP` (1 MiB) or `COLD_LINES` (10 000).

**Step 1: Failing tests:**
- `round_trip_is_idempotent` (G11): the Task 5 fixtures; the torture prefix with the cursor moved up; the alternate screen with history.
- `erased_cells_stay_erased_and_written_spaces_stay_written`.
- `trailing_background_cells_are_null_cells_with_background`.
- `wrapped_rows_are_written_without_a_line_break`.
- `an_unset_cursor_style_writes_no_decscusr`.
- `pending_wrap_is_restored`.
- `origin_mode_cursor_is_relative_to_the_region`.
- `a_link_spanning_rows_is_reopened`.
- `cold_keeps_whole_logical_lines_and_its_caps`.
- `no_query_is_written`: `vt::Scanner` finds no `Query` in any output.
- Ignored release perf test: `snapshot_of_10k_flood_lines_is_under_1_1_mb_and_builds_in_under_8_ms`.

**Step 3:** start from the research prototype's `serialize` (`vt-research/ws/alac/src/main.rs`): it matched xterm.js cell for cell on claude-like and flood. Add the erased-cell, blink, overline and cold-history parts.

**Step 4:** `cargo test -p kaava-supervisor engine::` → pass.

**Step 5:** commit `feat(supervisor): screen snapshots as a VT stream xterm.js can draw`.

---

### Task 5: Fidelity harness at a fixed size (Rust engine vs `@xterm/headless`)

**Files:**
- Create: `crates/kaava-supervisor/tests/helpers/torture.rs` (`[[bin]] kaava-test-torture`, from the research generator)
- Create: `crates/kaava-supervisor/tests/capture_fixtures.rs`. It is ignored, and writes `fixtures/vt/{claude-like,flood-tail,torture}.bin` through `SessionManager` + OpenConsole. `flood-tail` is the first 2 MiB of a flood.
- Create: `apps/desktop/scripts/xterm-dump.mjs`. It feeds a stream (and, for Task 6, resize steps) to `@xterm/headless` with the options Kaava uses (`scrollback: 10000`, unicode11, no `windowsPty`, no `windowsMode`, `reflowCursorLine` default). It prints the canonical grid:
  - one line per buffer row, with `isWrapped`;
  - each cell as `chars|width|written|fg|bg|flags|ulc|link`;
  - then the cursor, the saved cursor, `term.modes`, cursor visibility, the buffer type and the title.
- Create: `crates/kaava-supervisor/src/bin/kaava-engine-dump.rs` (test tool): the same canonical text from the engine (bottom-aligned; the engine's lines only).
- Create: `apps/desktop/src/snapshot.fidelity.test.ts` and `crates/kaava-supervisor/tests/snapshot_fixtures.rs`

How it runs:
- `snapshot_fixtures.rs` writes `fixtures/vt/*.snap` from the engine. It fails if a committed one changed, unless `KAAVA_UPDATE_FIXTURES=1`.
- `snapshot.fidelity.test.ts` reads each `.bin` and its `.snap`. It feeds the reference the raw stream and a fresh terminal `FULL_RESET` + the snapshot, and compares both canonical dumps line by line. Erased (`written` 0) and written cells are compared strictly. The test needs no supervisor: the fixtures are committed.
- A contract test in the same file asserts `main.ts`'s `TERMINAL_OPTIONS` sets no `windowsPty`, no `windowsMode` and no `reflowCursorLine`. Those would put xterm.js on another resize path than the one P7 ports.

**Step 1:** run the test with today's raw scrollback as the "snapshot", fed past a small cap. It fails on lost modes. Then switch to the engine's snapshot.

**Step 4:** 0 differences for all three, and cursor, modes and title equal (G8). `pnpm test snapshot.fidelity` and `cargo test -p kaava-supervisor --test snapshot_fixtures` → pass.

**Step 5:** commit `test: engine snapshots match a reference xterm.js cell for cell`.

**As built: the seeded differential at a fixed size (6592de9 and after).**
- **6592de9's message miscounts the cases.** It says "313 committed cases (13 targeted ones from the review, 300 seeds, and the 9 streams the live run found)". It committed 321: 12 targeted, 300 seeds and 9 found. Its "196 of 321" is right. The list has grown since; `differential.json` holds the current count.
- **The live runs** are ignored tests against a live reference xterm.js. They need node and `apps/desktop`'s `node_modules` (`pnpm install`). Run them from the repository root with a scratch `CARGO_TARGET_DIR`:

  ```text
  # P7's reflow fuzz: 2 000 seeds with resizes, then the same streams at a fixed size
  cargo test -p kaava-supervisor --release --test reflow_fuzz -- --ignored --nocapture random_streams_and_resizes_match_xterm_js
  KAAVA_FUZZ_RESIZES=0 cargo test -p kaava-supervisor --release --test reflow_fuzz -- --ignored --nocapture random_streams_and_resizes_match_xterm_js
  # The fixed-size differential, both alphabets (KAAVA_FUZZ_FOUND keeps found streams out of the committed cases)
  KAAVA_FUZZ_CASES=2000 KAAVA_FUZZ_ALPHABET=all KAAVA_FUZZ_FOUND=<scratch dir> cargo test -p kaava-supervisor --release --test snapshot_differential -- --ignored --nocapture differential_fuzz_against_xterm_js
  KAAVA_FUZZ_CASES=2000 KAAVA_FUZZ_ALPHABET=settled KAAVA_FUZZ_FOUND=<scratch dir> cargo test -p kaava-supervisor --release --test snapshot_differential -- --ignored --nocapture differential_fuzz_against_xterm_js
  ```

  Options: `KAAVA_FUZZ_SEEDS` and `KAAVA_FUZZ_FIRST` for the reflow fuzz, `KAAVA_FUZZ_FROM` for the differential (default 1 000 000).
- **What a run reports.** Grid differences are the engine's own model. A snapshot-only difference passes only in two cases:
  - `snapshot::unwritable` names why it cannot be written;
  - the seed is pinned in `SNAPSHOT_PINNED` (cold history, Risk 5).

  A named or pinned seed that draws as the reference fails the run. Each summary line gives the counts per reason.
- **At 5a6836c (P16) with the snapshot fixes:**
  - **reflow fuzz with resizes:** 0 grid, 0 unexplained, 188 named, 3 pinned;
  - **reflow fuzz at a fixed size:** 0 grid, 0 unexplained, 2 named;
  - **differential, All:** 4 engine-grid (pinned engine-side), 0 unexplained, 297 named (DeadLink 287, ReflowOnlyCell 5, PenNullInTheLastCell 3, PendingWrapOverErased 2), 8 pinned (cold dead links), 8 throws;
  - **differential, settled:** 0 engine-grid, 0 unexplained, 294 named (DeadLink 283, ReflowOnlyCell 8, PendingWrapOverErased 4, PenNullInTheLastCell 2), 11 pinned (cold dead links), 8 throws.

**As built: the adversarial review's snapshot findings (9355587 … 5b743ab).**
- **C1, a snapshot panic:** a hidden alternate buffer's saved column past the edge indexed its row out of bounds (9355587). The ignored panic fuzz `snapshot_differential::snapshots_of_random_streams_and_resizes_never_panic` covers it: random bytes, malformed and huge sequences, every ED 3 form, resizes, and snapshots with audits and round trips. 180 s on 16 threads: 1 580 163 cases, 0 panics, 0 audit failures (the review found 252 panics in 1.38 M). Its round-trip failures, bucketed by the first field that differs, were mostly G2/G3 (cce442a fixed them).
- **C2:** `Engine::new` / `resize` clamp to `MAX_COLS` 1 000 × `MAX_ROWS` 500 (f81deb7; about 28 MiB at the maximum).
- **I3, per-difference acceptance, and the continuation check** (27c9b06). After the snapshot is drawn, both terminals are fed the same suffix (DECRC, SO/SI with a line-drawing char, SGR 4, tabs, a stream of the alphabet, then DECSED), and compared again. The engine fed it too must still be the reference.
  - The first run found 493 / 487 seeds (All / settled) whose snapshot had lost state the engine held: the pen's hidden `extended`, the saved mapping and `HAS_EXTENDED`, G2/G3, tab stops, the alternate buffer's saved cursor, DECSCA, `?9`, and the main buffer's region under the alternate screen. cce442a, 3c4dc4e and 0c8497e write them.
  - **Left out of the suffix** (`accept::CONTINUATION_GAPS`): `?1049l`. The main buffer's saved cursor under an alternate screen entered by `?47h` / `?1047h` is not written: the snapshot enters by `?1049h`. Writing it first and entering by `?1047h` broke G11 on seed-111.
  - **Named per seed after the continuation only** (`accept::hidden_state`):
    - `HiddenPen`: a link or style the pen holds without `HAS_EXTENDED` where the saved pen is not the one in use. Only `?1047` with an alternate-slot DECSC/DECRC would make it.
    - `SavedAbove`: the saved line above the screen, absolute in xterm.js, which ED 3 then moves.
    - `AltTail`, `ColdReflow`.
    - `AfterResize`: 30 reflow seeds, not identified yet. The drawn history ends rows short after resizes. Identified since (Task 12's "As built"): 3 were the snapshot's and are fixed, 19 are `AltMaxLength` and 8 are `AltSavedOffScreen`, and the catch-all is gone.
  - Link fields are masked after the continuation where the state holds a link: which cells share one xterm.js link (one OSC 8 across rows) is not written.
- **Live, 2 000 seeds each, at 0e1cf5e** (0 unexplained in every run, before and after the continuation):
  - **differential, All:** 0 engine-grid (the 4 zero-width seeds match since P23), 182 named: DeadLink 174, ReflowOnlyCell 5, PendingWrapOverErased 3. 9 throws.
  - **differential, settled:** 147 named: DeadLink 138, ReflowOnlyCell 8, PendingWrapOverErased 4. HiddenPen 2 after the continuation. 8 throws.
  - **reflow fuzz with resizes:** 0 grid, 187 named: AltHistory 99, ReflowOnlyCell 53, SavedOffScreen 42, PendingWrapOverErased 9, PenNullInTheLastCell 3. After the continuation: SavedAbove 36, AfterResize 30. 4 known (47, 466, 1101, 1345). 40 throws.
  - **reflow fuzz at a fixed size:** 0 grid, 1 named (PendingWrapOverErased). SavedAbove 14 after the continuation.
  - Before (5a6836c, per-seed acceptance, no continuation): All 297 named and 8 pinned; settled 294 and 11; reflow 188 and 3 pinned.
- **I9, `Engine::feed` on short-line floods** (120x30, 4 KiB chunks, release, best of 9; `cold::tests::short_line_flood_throughput`), MiB/s, at the review (bc0bd02) / at 0e1cf5e (after P24) / after 5b743ab:
  - LF-only 4.1 / 10.1 / 9.8;
  - CRLF 8.7 / 19.5 / 19.3;
  - `y\r\n` 11.6 / 24.9 / 24.5;
  - `hello world\r\n` 33.5 / 55.1 / 56.3;
  - `line\e[K\r\n` 19.4 / 50.4 / 50.2;
  - 120-column lines 264 / 207.5 / 249.9.

  The cold side's cost is the line's cell count for `rows_at` (1cac981). 5b743ab counts a printable-ASCII line without a scan. The short-line gains are P24's.

**As built: the engine's own divergences from xterm.js, P10–P17 (893ee86 … cde5499).**
- **The first counts were short.** "342 of 2 000" (All) and "125" (settled) came from runs that ended when the node reference died on the first stream xterm.js throws on, after about 600 and 196 seeds. 7789d42 catches those (`{"threw": …}`) and lists them. Over the full 2 000 seeds at fcbae93:
  - All: 1 165 engine-grid differences, 7 snapshot-only, 8 throws;
  - settled: 1 227, 11 and 8.
- **Triage:** `triage_found_streams` (ignored, `KAAVA_TRIAGE_DIR`) binary-searches each found stream, cut at operation boundaries, for an operation that turns "equal" into "differs". That operation's sequence family and the fields that differ give its class.
- **The classes, each pinned by red-first differential streams** (`fixtures/vt/differential-found/<what>-<C>x<R>.bin`, or `targeted()` for P11), each with its mutants killed. Seeds are All / settled at fcbae93:

  | Class | Seeds | Real programs | Patch |
  |---|---|---|---|
  | DECSC saves the whole pen; SGR and the hidden `extended` part (`HAS_EXTENDED`) | 436 / 506, plus ~100 / 100 | DECSC/DECRC in prompts, tmux, vim, less; differs only with a link, an underline colour or a styled underline in the pen | P15 (4db5afa) |
  | REP repeats after any sequence, without the combining marks | 186 / 226 | ncurses with `rep` (htop, vim, mc); agrees there except for marks | P11 (6e5303c) |
  | Link lifetime: xterm.js drops a link's data with its last line marker | 182 / 156 | OSC 8 from ls, gcc, rg, delta, Claude Code, in full-screen apps or with ED | P13 (de9b7b0), P17 |
  | DECRC and charsets: global G0–G3 in xterm.js, only the mapping saved; `_` not mapped | 126 / 136 | ncurses line drawing with DECSC/DECRC | P11 |
  | ICH / DCH: `insertCells` / `deleteCells` (upstream's DCH kept the last cell) | 37 / 51 | readline, PSReadLine, vim | P16 (5a6836c) |
  | Mouse: resetting any protocol ends tracking | 19 / 15 | every TUI with a mouse | P11 |
  | IND / NEL keep `isWrapped`; SD's blank line has the default attributes | 36 / 18 | rare | P11 |
  | A non-ASCII char ends a CSI / ESC / SOS sequence (vte stayed in it) | ~45 / 0 | malformed output only | P16 |
  | Print-run start check, a wide char skipped with autowrap off, join width, VPR, CUF/CUB in origin mode, IL/DL ending a pending wrap, tab stops per buffer, HT at a pending wrap | ~40 / ~20 | rare | P16 |
  | A C1 control split between feeds; DECNKM `?66`; what RIS keeps (a hidden cursor, LNM, the title) | the wiring agent's replies fixture | PTY output is cut anywhere | P14 (d5e9506) |

- **Live counts after each patch,** engine-grid differences (All / settled):
  - fcbae93: 1 165 / 1 227;
  - P11: 932 / 1 005;
  - P13: 831 / 932;
  - P15: 94 / 90;
  - **P16 and P17 (5a6836c, cde5499): 4 / 0.**
  - Snapshot-only differences at the end: 0 unexplained on both alphabets. `snapshot::unwritable` names 298 (All) and 295 (settled), mostly DeadLink; 9 and 12 are pinned in the cold history; 8 throws each.
  - P7's reflow fuzz, 2 000 seeds: 0 grid differences, with resizes and at a fixed size.
- **Pinned, not matched** (modelled since, by P23 below). The All alphabet's last 4 seeds are one class: a zero-width char that joins nothing, printed at a pending wrap.
  - xterm.js writes it past its own row, and its `x` becomes cols + 1, which a grid cannot hold (`input_needs_wrap` is `x == cols`).
  - Only CPR (one column more) and a second such char (which wraps in xterm.js and not here) show it.
  - The settled alphabet never makes it.
- **Not ported (no fuzz alphabet reaches them; noted for completeness; invalid UTF-8, LS2 / LS3, the NRCS sets and X10 are ported since, by P18 and P22 below):**
  - invalid UTF-8, which vte prints as U+FFFD and xterm.js's decoder drops;
  - LS2 / LS3 (`ESC n` / `ESC o`) and the NRCS charsets other than DEC graphics (`ESC ( A`…);
  - X10 mouse (`?9`);
  - SGR 59 is ported as xterm.js has it, a white underline colour.
  - A resize replays xterm.js's reflow events on the hot rows' markers, but cold rows are not reflowed, so a main-buffer trim during a resize is not applied to them.
- **Feed boundaries (item 3).**
  - xterm.js's print run ends at every `write()`, or at every 131 072 code units of one, but nothing in its state depends on that. Its join state (`precedingJoinState`) lives in the parser across writes. The run-start check (`getWidth(x - 1) === 2`) cannot fire inside a run, and the run-end check is idempotent with the run going on.
  - Measured on 56 184 random single splits of 2 410 fuzz streams: 6 change xterm.js's state, all one xterm.js 6.0.0 bug in `Utf8ToUtf32.decode`. A multi-byte char split after a 0x80 continuation byte is dropped: its interim loop stops at the zero low bits, then overwrites them. That hits `E2 80 | xx`: … – — • ‘ ’ “ ” and the ZWJ.
  - The engine is chunk-independent: `vendored_engine::the_same_stream_in_any_chunks_gives_the_same_state` checks 1 200 seeded streams, whole vs random 1–200-byte chunks, for the same grid and snapshot. Its per-feed `end_print_run` is the same idempotent check.
  - Remaining: the client's xterm.js loses such a char when a frame ends inside it. Frames should end on UTF-8 boundaries (handed to the wiring side).
- **G2, the parse alone** (Term + Processor, the engine's config, release, 4 KiB chunks, 120×30, best of 5; this machine is shared, ±10 %), flood-tail / claude-like / torture in MiB/s:
  - fcbae93: 142 / 166 / 135;
  - P11: 132 / 161 / 134;
  - P12: ASCII width fast path, WRITTEN in one write, run-end reorder 167 / 188 / 152; then vte/Term ASCII runs 237 / 200 / 154; then the BMP width table 251 / 243 / 181;
  - P13: torture fell to 43 (every line feed of a full buffer walked every link marker);
  - P17 and HEAD: 222–256 / 204–220 / 172.
  - `Engine::feed`, with the cold writer, at HEAD: 160–165 / 176–210 / 149.
  - Upstream alacritty_terminal 0.26.0 in the same loop: 188–213.
  - Profiled with an in-process sampler (a thread suspends the parser every 0.5 ms and records its RIP; ETW needs admin).
- **G11 after P16:** a state only printing within one run makes (a wide char's first half kept with autowrap off) does not round-trip through a snapshot. It is pinned in `vendored_engine::p16_*` with xterm.js's rows, not as a differential case.

**As built: the engine side of the adversarial review, P18–P24 (0136491 … 3d10116).** Each is in the vendored READMEs and patch diffs; each was red first (a differential stream in `fixtures/vt/differential-found/` that differs from `@xterm/headless` before it and matches after, or a `vendored_engine::p<n>_*` test), with its core mutation-checked.
- **I8, memory and time bounds (P19, 0136491).**
  - vte drops an OSC whose payload passes xterm.js's `PAYLOAD_LIMIT` (10 000 000 UTF-16 code units; 10 000 000 'a' kept, 10 000 001 dropped, as `@xterm/headless` does) and frees its bytes. A 64 MiB unterminated OSC leaves under 1 MiB held (upstream: 128 MiB). That also bounds a title and a URI as xterm.js bounds them.
  - The 16th OSC parameter takes the rest of the string with its `;`s: a title or URI with many semicolons was cut short.
  - No title stack with `xterm_js`: `CSI 22 t` / `CSI 23 t` do nothing, as in xterm.js with no `windowOptions` (vim and neovim send them). `set_title` no longer keeps a long title's buffer.
  - A combining mark appends to its cell's combined string in place (`Row::push_combined`): 400 000 marks on one cell take about a second in a debug build, where the rebuild per mark was quadratic (it ran past 5 minutes).
- **I1, I2, I7 (P20, da9cb2b; the engine switched in 1cac981).** `Term::scrollback_clears()` counts every ED 3 that reaches `clear_screen(Saved)` on the main screen (`CSI 3 J`, `03 J`, `3;1 J`, `3:1 J`, the UTF-8 C1 CSI, DECSED `? 3 J`), also with no history left in the `Term`, and every RIS. `Term::set_rows_above(rows)`: ED 3 moves the saved cursor by the cold rows too, at most xterm.js's scrollback.
- **I5 (P21, 34eda03; P18, 88be8ed).** SL / SR and DECIC / DECDC (`insertCells` / `deleteCells` on every row of the region, at column 0 or at the cursor's `x`); DECSCA with DECSED / DECSEL (`Flags::PROTECTED`, `respectProtect`); `CSI 22/23 t` (P19); U+FEFF dropped (P18). Focused fuzzing against xterm.js after each, 300–600 streams per group (`scratchpad` tool, the base alphabet plus the group): 0 grid differences for SL/SR/DECIC/DECDC, DECSCA/DECSED/DECSEL, titles, alternate-screen modes, charsets, invalid UTF-8 and BOM.
- **Invalid UTF-8 (P18, 88be8ed).** `Processor::new` decodes as xterm.js's `Utf8ToUtf32` in every parser state: every byte not part of a valid character is dropped (upstream printed U+FFFD, or executed a lone 0x80..=0x9F as a C1 control), and U+FEFF too; a sequence cut at a feed's end is held. xterm.js's interim 0x80 split bug is not ported. **Reach, measured:** a file of all 256 bytes and the review's invalid sequences typed through a scratch session under the bundled OpenConsole comes out valid UTF-8 every time: with the OEM code page (`cmd /c type`) as its CP437 characters, with UTF-8 output (`[Console]::OutputEncoding`, a raw stdout write) with each invalid sequence as U+FFFD. So invalid UTF-8 does not reach the engine through ConPTY; U+FEFF does (EF BB BF passes through), so the BOM drop matters.
- **Modes and charsets (P22, 3b23fcb).** `?47` / `?1047` / `?1048` were already xterm.js's (P7; 0 differences in 300 focused streams). New: X10 mouse (`?9`, `TermMode::MOUSE_X10`); xterm.js's national replacement sets (its `CHARSETS` tables, `StandardCharset::xterm_map`); `ESC ( ) * + - .` designations and `ESC /` ignored; LS2 / LS3 / LS1R / LS2R / LS3R; `ESC % @` / `% G`; DECANM `?2h`. Accessors for the snapshot side: `StandardCharset::designation()`, `Term::alt_grid()`, `Term::tab_stops()`, and (P23) `Term::main_scroll_region()`.
- **x = cols + 1 (P23, cc79b15).** A zero-width char that joins nothing at a pending wrap is kept as an overflow at the cursor's point: the next one wraps, any print wraps from it, LF's `x--` leaves a wrap pending, ED / EL / resize / RIS / DECSTR end it, DECSC saves it. `Term::xterm_cursor_x()` (CPR is it plus 1) and `Term::xterm_saved_overflow()`. With the canonical dump and `cursor_report` reading them (the snapshot side's switch, 0c8497e), the 4 pinned All seeds (1 000 993, 1 001 055, 1 001 118, 1 001 683) match in the grid and the snapshot, and `ENGINE_PINNED` is empty.
- **I9, short-line floods (P24, 41703f4 and 3d10116).** Per scrolled row, `Engine::feed` allocated, filled and freed a 120-cell row (P4's drain freed the rows the next lines allocated again), and `line ESC[K` raised every row's `occ` to its width. Drained rows are now cached for the next ones (as many as the history grew by since the last drain; a drain with nothing new gives them back, so a session at rest holds what it did: `session_memory` 3.47 MiB busy), and an erase to the end writes only the used cells. `Engine::feed` at 120×30, MiB/s, before → after, 64 KiB chunks (the coalescer's flood size) / 4 KiB:

  | Input | 64 KiB chunks | 4 KiB chunks |
  |---|---|---|
  | LF only | 2.6 → 20 | 3.8 → 7.8 |
  | CRLF | 8.3 → 44 | 8.4 → 24 |
  | `y\r\n` | 11 → 41 | 11 → 27 |
  | `hello world\r\n` | | 32 → 72 |
  | `line\x1b[K\r\n` | 19 → 79 | 19 → 65 |
  | 120-column lines | | 222 → 225 |

  A `yes` flood at 3.7 MiB/s goes from about a third of a core to under a tenth. In 4 KiB feeds the cache is given back at the end of each one, so a quarter of the rows are still new; what is left per row is mostly the cold writer's (`Rows::cold_row`, `Cold::push_row` / `evict`), which is the snapshot side's. `vendored_engine::p24_short_line_floods_feed_fast_enough` (ignored, release) holds 64 KiB floors.
- **G2, the parse alone** (Term + Processor, 4 KiB chunks, best of 5), flood-tail / claude-like / torture, MiB/s: 245 / 230 / 170 at da9cb2b, 274 / 259 / 151–156 after P18 and P24. P18 validates the input once more (torture is mostly non-ASCII) and lets the ground state skip its own validation; `Engine::feed`: 158 / 211 / 142.
- **Licence:** `vendor/alacritty_terminal/LICENSE-xterm.js` and `vendor/vte/LICENSE-xterm.js` hold the `@xterm/xterm` 6.0.0 package's MIT notice, referenced from both READMEs for the ported files and data (fbc9e4e).
- **Live counts at 3d10116** (release, 2 000 seeds each), all four runs pass: reflow fuzz with resizes 0 grid differences (187 named, 4 known, 40 where xterm.js became inconsistent), at a fixed size 0 (1 named); differential, All 0 engine-grid and 0 pinned (182 named, 9 throws), settled 0 engine-grid (147 named, 8 throws).
- **Left then, done since (P25, c4c2ebf):** DECALN filled with the default pen where xterm.js's `screenAlignmentPattern` uses the current `fg` / `bg`. It also left the cursor where it was, and covered only the screen's width. See Task 12's "As built".

---

### Task 6: P7, xterm.js 6.0.0's resize and reflow ported to the engine, with a cross-language reflow test

**Files:**
- Create: `vendor/alacritty_terminal/0.26.0/src/grid/xterm_reflow.rs` (the port, ≈ 700 lines)
- Modify: `vendor/alacritty_terminal/0.26.0/src/term/mod.rs`. `Term::resize` calls `xterm_reflow::resize` for the active grid and the inactive grid. Each uses its own cursor and saved cursor, and gets `has_scrollback` = it is the main grid. alacritty's own `Grid::resize` is no longer used by Kaava, and its vi-cursor and selection updates are dropped from this path (Kaava uses neither).
- Modify: `vendor/alacritty_terminal/0.26.0/README.md` (P7, with the xterm.js commit it follows: the 6.0.0 tag)
- Create: `apps/desktop/scripts/reflow-scenarios.mjs` (generator + reference runner)
- Create: `crates/kaava-supervisor/fixtures/reflow/*.json`: scenarios plus their expected per-step canonical line hashes, cursors and saved cursors, from `@xterm/headless`
- Create: `crates/kaava-supervisor/tests/reflow_fixtures.rs`; `crates/kaava-supervisor/tests/reflow_fuzz.rs` (ignored: live, random)
- Create: `apps/desktop/src/reflow.fixtures.test.ts` (the committed expectations still match the installed xterm.js)

**What is ported**, from `node_modules/@xterm/xterm/src/common/buffer/` 6.0.0, as the configuration Kaava runs (non-Windows path: no `windowsPty`/`windowsMode`; `reflowCursorLine: false`).

`Buffer.resize(newCols, newRows)` runs these steps in order:
1. `maxLength` = rows + scrollback (10 000) for the main buffer, or rows for the alternate buffer (`_hasScrollback` false).
2. If the columns grow, every line is first extended with null cells.
3. **Rows grow:** for each new row, if `ybase > 0` and no line is below `ybase + y + addToY`, pull a line from scrollback (`ybase--`, `addToY++`). Else push a blank line.
4. **Rows shrink:** pop a blank line below the cursor if there is one, else `ybase++`.
5. Trim from the top past `maxLength` (`ybase`, `savedY` adjusted).
6. Clamp `x` to `newCols − 1` (a pending wrap is cleared) and `y` to `newRows − 1`, then `y += addToY`; clamp `savedX`. `scrollTop` = 0, `scrollBottom` = `newRows − 1`.
7. If reflow is enabled (main buffer only), `_reflow`: `_reflowLarger` or `_reflowSmaller` (below).
8. If the columns shrank, truncate every line.

`_reflowLarger` (`reflowLargerGetLinesToRemove`, `reflowLargerCreateNewLayout`, `reflowLargerApplyNewLayout`, `_reflowLargerAdjustViewport`):
- Join wrapped runs by `getWrappedLineTrimmedLength`, skipping the run that holds the cursor.
- Move a wide char that would end a row to the next row, leaving a null cell behind.
- Clear what is left, and remove trailing rows that only hold null cells.
- Then adjust the viewport: with `ybase` 0, `y--` and push a row while fewer than `newRows`; else `ybase--`. Then `savedY −= removed`.

`_reflowSmaller` (`reflowSmallerGetNewLineLengths`):
- Walk backwards. For each run that is wrapped or longer than `newCols`, skip it if it holds the cursor.
- Compute the new line lengths: `newCols`, or `newCols − 1` when a row would end with a wide char.
- Compute `trimmedLines`, add the new rows, and copy the cells in reverse.
- Null the cell after a line shortened for a wide char.
- Adjust the viewport (`y++` with `ybase` 0 and room, else `ybase++` bounded by `maxLength`), and set `savedY = min(savedY + added, ybase + newRows − 1)`.
- Insert the batched rows (`toInsert`) once, in one pass.

`getWrappedLineTrimmedLength`, and a line's trimmed length, are xterm.js's: the last cell with content (P6 `WRITTEN`) plus its width. So a written space counts, while an erased cell and a background-only cell do not.

**The model.** The port runs on a `Vec<Line>` view of alacritty's storage, oldest first:

| xterm.js | engine |
|---|---|
| `isWrapped` of row *i* | `WRAPLINE` on the last cell of row *i − 1* |
| `ybase` | `history_size` |
| `y`, `x` | the cursor; xterm.js's `x == cols` is `input_needs_wrap` |
| `savedX`, `savedY` | the saved cursor |
| a null cell | a default cell without `WRITTEN` |
| width 0 | `WIDE_CHAR_SPACER` |
| a null cell at a row end before a wide char | `LEADING_WIDE_CHAR_SPACER` |
| `ydisp` | not modelled (the engine never scrolls its view) |

After the port, the result is written back into `Storage`. Then `Engine::resize` drains the hot history to `hot_lines` (whole logical lines, P4).

**The xterm.js oddities ported as they are, not "fixed":**
- **The cursor's line.** With `reflowCursorLine` false, the cursor's own wrapped line is not reflowed, and when the columns shrink its tail is cut off.
- **Background-only trailing cells** are dropped from a line that reflows.
- **Combined (zero-width) data.** `BufferLine.copyCellsFrom` copies every combined entry at or after `srcCol` (its `FIXME`). The fuzz test decides whether that quirk is visible in cells. If it is, port it; if not, record that it is not.
- **The sanity break.** The `wrappedLines[destLineIndex] === undefined` check ends the copy loop. Port it as is.

**The tests (written first; they fail on alacritty's own resize, as the research measured):**
- **Scenarios** (`fixtures/reflow/*.json`): an initial size, then steps, each a base64 write or a `CxR` resize. After every resize, `reflow-scenarios.mjs` records the reference's canonical line hashes (SHA-256, 8 hex each), `isWrapped`, cursor, saved cursor and buffer type. `reflow_fixtures.rs` replays each scenario into an `Engine` and compares bottom-aligned over the engine's lines (all of them while the history is under `hot_lines`). On a mismatch it prints the first differing line both ways.
- **Recorded streams:** claude-like, flood-tail and torture, each through 120×30 → 80×30 → 100×24 → 60×20 → 140×40 → 200×50 → 120×30, and narrow ↔ wide flips 2 ↔ 200.
- **Targeted cases** (each its own scenario, named for what it pins):
  - `content_below_cursor_shrink_grow`: the research case, cursor moved up to row 10.
  - `cursor_line_wrapped_is_not_reflowed`: a long shell input line holding the cursor; shrink truncates it, grow does not join it.
  - `rows_shrink_pops_blank_lines_below_cursor_first`
  - `rows_grow_pulls_from_scrollback_only_when_nothing_is_below`
  - `wide_char_at_the_new_wrap_point`: both directions, at every column of a CJK line.
  - `wide_char_spacer_at_old_wrap_point_rejoins`
  - `combining_marks_across_a_wrap_point`
  - `written_spaces_vs_erased_cells_at_line_ends`
  - `background_only_trailing_cells`
  - `alt_screen_does_not_reflow_but_main_does`: resize while `?1049h`, then `?1049l`.
  - `saved_cursor_follows_reflow`: DECSC, reflow, DECRC.
  - `pending_wrap_at_resize`
  - `scroll_region_reset_by_resize`
  - `ink_redraw_region_then_resize`: a 6-row region redrawn with `CUU`, as the torture stream does.
  - `minimum_size_clamp`: 1×1 → 2×1.
- **Snapshot after resizes:** for every scenario, the engine's snapshot drawn into a fresh xterm.js at the final size equals the reference's whole buffer. This is the cold-history equivalence; its known exceptions are under Risks (5).
- **Random (`reflow_fuzz.rs`, ignored):** a seeded generator writes printable ASCII, CJK, emoji, combining marks, CR, LF, `CUP`/`CUU`/`CUD`, `EL`/`ED`, SGR (with backgrounds), scroll regions, `?1049h/l`, DECSC/DECRC and long lines, interleaved with 1–12 resizes between 2×1 and 220×70. It runs the reference live through `node apps/desktop/scripts/reflow-scenarios.mjs` and compares after every step. A failing seed is written to `fixtures/reflow/found-<seed>.json` (which becomes a regression scenario). Verification: 2 000 seeds clean (G9).
- **`reflow.fixtures.test.ts`** reruns every committed scenario in the installed xterm.js and asserts the recorded expectations. An xterm.js upgrade that changes reflow fails here and in Rust.
- **Perf:** `engine_resize_with_full_hot_history_is_under_3_ms` (ignored, release; G13).

**Step 2:** `cargo test -p kaava-supervisor --test reflow_fixtures` fails on `content_below_cursor_*`, `cursor_line_*`, `rows_*`, `saved_cursor_*` and `written_spaces_*` with alacritty's resize.

**Step 3:** write `xterm_reflow.rs` function for function against the TypeScript. Each Rust function names the xterm.js function and lines it ports, so a future xterm.js diff maps onto it.

**Step 4:** `cargo test -p kaava-supervisor --test reflow_fixtures`, `pnpm test reflow.fixtures`, then `cargo test -p kaava-supervisor --release --test reflow_fuzz -- --ignored` (2 000 seeds) → all clean. Record the seed count and run time here. Mutation-check:
- drop `addToY`;
- reflow the cursor line;
- trim by cell count instead of content;
- skip the wide-char null;
- forget `savedY`.

Each must fail a named scenario.

**Step 5:** commit `feat(engine): xterm.js 6.0.0's resize and reflow, so the engine and xterm.js reflow alike`.

**As built (2026-11-23):**
- **Commits.**
  - 717b52f: the row's `isWrapped` and the port.
  - 5ae145e: the port completed, with the tests.
  - 8fcd8d5: vte P9.
  - a6b654b: modes, and the review's cases.
  - a3af7b9 and 4a8f7ab: P8, a hyperlink flag the snapshot writer asked for.
- **Where it lives.** `Term::xterm_resize(size, scrollback, history_above)` sits beside alacritty's `Term::resize`, which stays as upstream. xterm.js's parser semantics are behind `Config::xterm_js`. This keeps the crate's own tests valid (139 unit, 45 ref, 1 doc; the 135 first written here was a miscount).
- **The model.** `isWrapped` became a flag on the row (`Row::wrapped`), kept by the parser as xterm.js keeps it. `WRAPLINE` marks the row above, so it loses the flag when a scroll region moves rows apart; Kaava no longer reads it. A row also keeps xterm.js's `_combined` map (`Row::combined`).
- **Fork size.** alacritty_terminal: +1 431 / −36 lines, of which `xterm_reflow.rs` is 681 (P1–P6 were +103). vte: +161 / −7.
- **Step 2** (on alacritty's own resize): 20 of the 21 scenarios failed. The one that passed was `scroll_region_reset_by_resize`; torture failed at step 0, on `isWrapped`.
- **Step 4.**
  - The fixtures: 21 recorded and targeted scenarios, 96 `parser_*` fixed-size differentials (the review's cases and six more), `region_after_resize`, and 24 `found-<seed>` regressions.
  - Random, with resizes (`reflow_fuzz`, release, 8 workers, 39 s): **2 000 seeds, 0 grid differences.**
    - 7 seeds are pinned as known, all cold-history cases (Risks 5).
    - On 40 seeds, xterm.js's own buffer becomes inconsistent or it throws (Risks 12). Those seeds are compared up to that step.
  - Random at a fixed size (`KAAVA_FUZZ_RESIZES=0`, 11 s): 2 000 seeds, 0 grid differences.
  - The snapshot drawn after the last step (`engine/snapshot.rs`) still differs on 328 of 2 000 resize seeds and 92 of 2 000 fixed-size ones. The committed cases are listed with reasons in `SNAPSHOT_KNOWN` (`reflow.fixtures.test.ts`).
- **G13:** 0.61 ms at most (120 ↔ 80 columns with a full hot history, and 60 ↔ 40 with ~1 500 rows).
- **Mutants**, each failing named scenarios:
  - dropping `addToY`: `rows_grow_pulls_from_scrollback_only_when_nothing_is_below`, `saved_cursor_follows_reflow`;
  - reflowing the cursor line: `cursor_line_wrapped_is_not_reflowed`, `content_below_cursor_shrink_grow`;
  - trimming by cells instead of content: `background_only_trailing_cells`;
  - skipping the wide-char null: `wide_char_at_the_new_wrap_point`, `wide_char_spacer_at_old_wrap_point_rejoins`;
  - forgetting `savedY`: `pending_wrap_at_resize`, `ink_redraw_region_then_resize` and others;
  - dropping popped slots: `found-77`;
  - vte's upstream partial-UTF-8 return: `vendored_engine::p9_a_char_after_a_utf8_sequence_split_between_calls_is_kept`.
- **The xterm.js behaviour reproduced as it is** (the fuzz found each one beyond the four listed above):
  - `CircularList.pop` leaves the line in its slot, so `_reflowSmaller` reflows lines it has just popped and inserts their rows.
  - A push into a full list drops the oldest line.
  - `copyCellsFrom` reads past a row's end as 0 (a width-0 cell), and copies combined strings by key (its FIXME).
  - An empty alternate buffer never shrinks its `maxLength`, so it keeps history. The alternate screen also keeps cells past its width when narrowed; `replaceCells` and EL 1 with a wrap pending reach into them.
  - `savedY` is absolute: it moves with scrolling, ED 3 and a cleared alternate buffer. `savedX` keeps a pending wrap.
  - LF, RI, ECH and DECRC end a pending wrap.
  - A print run's join state, and its end-of-run null.
  - On a one-row screen, the scroll recycles the old row as the new one.
- **An upstream vte bug** (P9): a character after a UTF-8 sequence split between two parse calls was dropped. The engine parses in 1 KiB steps, so real output can hit it.

---

### Task 7: The engine in the session (shadow)

**Files:**
- Modify: `crates/kaava-supervisor/src/session.rs`:
  - `Session::new(info, cols, rows, raw_cap)`;
  - `send` feeds the engine;
  - `SessionManager::resize` flushes the coalescer, then resizes the engine, then the PTY;
  - panic containment.
- Modify: `crates/kaava-supervisor/src/main.rs` (unchanged signature; the raw cap stays 4 MiB until Task 10)
- Test: `session.rs` inline, `tests/pty_session.rs`

- **Feeding at delivery.** `Session::send` feeds the engine before `scrollback.push`, under the `sessions` lock, as the kitty scanner does. A snapshot taken under that lock is then exactly the stream up to `delivered`. One `feed_upto` helper owns feeding; Task 8 makes `deliver` feed in segments around query marks, and nothing may be fed twice.
- **Panics.** Every engine call goes through `catch_unwind(AssertUnwindSafe(…))`. After a panic, the engine is dropped and the session is marked: it falls back to raw replays of its ring (decision 4), logged once in `supervisor.log`. A panic under the lock would otherwise poison it and end every session.
- **Resize order.** The client resizes xterm.js before it sends `resize`, so the bytes in flight are parsed at the new size there. The engine does the same: flush the held batch, resize, then resize the PTY.

**Step 1: Failing tests:**
- `the_engine_sees_every_delivered_byte_once`: random chunking, coalescing and kitty splits; equals an engine fed the concatenated stream.
- `a_panicking_engine_falls_back_to_raw_replays`: the hook `Engine::poison_for_test`; the session streams on, and an attach gets the raw ring with no size.
- `resize_reaches_the_engine_after_held_output`
- `pty_session::a_long_session_stays_within_its_memory_budget`: ignored, release; 20 000 flood lines; engine + cold ≤ 2.5 MiB (G4 with the 512 KiB ring).

**Step 4:** `cargo test -p kaava-supervisor` → pass; then G1 with Task 12's method (the shadow gate).

**Step 5:** commit `feat(supervisor): every session keeps a headless terminal (shadow: not yet sent)`.

**As built (0f66c70):**
- **Where it is fed.** Each session owns an `Engine` sized at spawn (`Session::new(info, cols, rows, raw_cap)`). `Session::send` feeds it under the `sessions` lock, after the hidden lanes are steered and before the scrollback push: exactly the delivered chunks (coalesced batches, split only at kitty changes), once each. Its state is then the stream up to `delivered`.
- **Print runs.** The engine ends xterm.js's print run at each feed's end. A client's writes are WebSocket frames, which the backlog may merge from several chunks, so that boundary can differ from a client's; the module docs say so.
- **Resize.** `SessionManager::resize` flushes the coalescer, resizes the engine, then the console, outside the lock.
- **Panics.** Every engine call goes through `catch_unwind`. A panic drops the engine, is logged once, and the session carries on with raw replays. `KAAVA_ENGINE_FAIL=1` in a debug build makes every engine fail at its first use (check 37).
- **Sizes** (9ae6a0d, 660391b): a client's `spawn` and `resize` size reached `Engine::new` and `resize` unchecked, and at 65 535 x 65 535 the failed allocation aborted the supervisor (no `catch_unwind` contains that). `session::session_size` clamps it to the engine's `MAX_COLS` x `MAX_ROWS` (1000 x 500) for the engine and the console alike, and refuses 0 with an error.
- **Tests,** each seen failing:
  - `the_engine_sees_every_delivered_byte_once`: 8 seeds, chunks of 1 to 4 000 bytes, merged or alone, kitty splits, cold history, against an engine fed the whole stream;
  - `a_panicking_engine_falls_back_to_raw_replays`;
  - `resize_reaches_the_engine_after_held_output`;
  - the memory test is `tests/session_memory.rs` (ignored, release: 20 000 flood lines at 120x30 through ConPTY), not `pty_session.rs`.
- **Mutants killed:** feeding twice, never feeding, a panic propagated, a failed engine kept, the resize before the held output.
- **G1** (`--scenario flood`, fast client, 4 rounds each, release, the engine's feed turned off for "off"): supervisor CPU median 21.7 % of one core with the engine, 18.9 % without: **+2.9 points** against a budget of +3. Live, a feed of about 4.6 KB costs about 46 µs, against 172 MiB/s standalone.

---

### Task 8: CPR, DSR 5 and DECRQM from engine state

**Files:**
- Modify: `crates/kaava-supervisor/src/vt.rs` (`Query::CursorPosition { private }`, `Query::Status`, `VtEvent::Win32Input(bool)`; `reply` takes the engine)
- Modify: `crates/kaava-supervisor/src/session.rs` (`deliver` feeds the engine up to each mark before computing its reply)
- Create: `apps/desktop/scripts/dump-replies.mjs` → `crates/kaava-supervisor/fixtures/xterm-replies.json`
- Create: `crates/kaava-supervisor/tests/helpers/cpr.rs` (`[[bin]] kaava-test-cpr`: prints `ESC[6n` every 2 s and logs how long its reply took; for an e2e test here and hands-on check ★32)
- Test: `vt.rs`, `session.rs` inline; `apps/desktop/src/replies.test.ts`; `tests/server_e2e.rs`

- **The scanner** reports these, and `CSI ? 9001 h/l` as `Win32Input` (passed to `Engine::set_win32`):
  - `CSI 6 n` → `CursorPosition { private: false }`;
  - `CSI ? 6 n` → `CursorPosition { private: true }`;
  - `CSI 5 n` → `Status`.
- **Replies are xterm.js's format.** CPR is `ESC[{r};{c}R` / `ESC[?{r};{c}R` from `Engine::cursor_report`; DSR 5 is `ESC[0n`. DECRQM covers every mode xterm.js 6's `requestMode` knows, with the engine's value, and 0 otherwise.
- **The format is checked against xterm.js.** `dump-replies.mjs` records xterm.js's actual `onData` replies for a list of query streams: CPR after a pending wrap, under DECOM with a region, on the alternate screen, after a resize; DECRQM for each mode set and reset. The Rust test asserts the same bytes.
- **`deliver` order:** marks are walked in stream order. The engine is fed `chunk[prev..at]` before each reply, so a CPR gets the cursor at its point in the stream. The tail is fed at the end, and every byte is fed exactly once.
- **The policy is unchanged:** exactly one reply. The client answers what it receives live; the supervisor answers what reaches no live client.

**Step 1: Failing tests:**
- `a_detached_sessions_cpr_is_answered_with_the_cursor_at_that_point`: `abc ESC[6n def ESC[6n` → `ESC[1;4R ESC[1;8R`.
- `a_cpr_in_output_a_live_client_receives_is_left_to_it`
- `a_cpr_split_across_chunks_is_answered_once`
- `replies_match_xterm_js` (fixture)
- `win32_input_mode_is_tracked_for_the_snapshot`
- e2e `a_hidden_tabs_cpr_is_answered_within_100_ms`: `kaava-test-cpr`, paused.
- Mutation-check: feed after the reply instead of before.

**Step 4:** `cargo test -p kaava-supervisor vt:: session::`, `--test server_e2e`, `pnpm test replies` → pass.

**Step 5:** commit `feat(supervisor): answer CPR, DSR and DECRQM from the engine while no client sees the output`.

**As built (ecc02d3):**
- **The policy is unchanged:** exactly one reply. The client answers what it is written live; the supervisor answers what reaches no live client, or is dropped unwritten. Replies are still computed at delivery and carried by their chunk (`Chunk::replies`).
- **A query is what xterm.js 6.0.0's parser takes for one.** The scanner reads the C1 forms (U+009B as UTF-8); a sub-parameter keeps a query; only the first parameter counts; values clamp at xterm.js's maximum. The kitty sequences keep WT's reading. DA1 is any `CSI c` whose first parameter is 0.
- **CPR and DECRQM are read from the engine at the query's point.** `Session::send` feeds it up to each such query, reads the reply, then feeds the rest: every byte once, and only after a sequence's final byte, so the pieces end no print run that one feed would not. DSR 5 is `CSI 0 n`.
- **DECRQM covers every mode xterm.js's `requestMode` knows.** Those the engine does not keep as xterm.js does are tracked beside it (`vt::XtermModes`):
  - the mouse protocol and the encoding (one of each, `?9` and `?1016` included);
  - `?2026`, synchronized output, which the engine applies at once;
  - `?12`, xterm.js's `cursorBlink` option, on in Kaava's terminals.

  `?9001` reaches the engine (`Engine::set_win32`) for the snapshot.
- **The fixture.** `dump-replies.mjs` records 71 reply cases from `@xterm/headless`: 67 writes and 4 resizes, in 63 named streams (ecc02d3's message says 70). `replies.test.ts` keeps it current. `replies_match_xterm_js` replays each through a session, whole and a byte at a time.
  - Three cases differed at ecc02d3, from the engine's state, and were listed in `REPLIES_KNOWN`, which fails once one of them matches.
  - P14 (d5e9506) fixed all three: a C1 control split between feeds, DECNKM, and what xterm.js's RIS keeps. `REPLIES_KNOWN` is empty.
- **e2e:** `a_hidden_tabs_cpr_is_answered_within_100_ms`, with the helper `kaava-test-cpr`: 5 replies, each in 0 ms.
- So a held hidden tab, its session flooding, now gets correct CPR and DECRQM answers. The limitation documented in `session.rs` is closed.

---

### Task 9: Protocol: `FEATURE_SNAPSHOT` and `attached.cols` / `rows`

**Files:**
- Modify: `crates/kaava-ipc/src/messages.rs`, `crates/kaava-ipc/fixtures/server_msgs.json`, `crates/kaava-ipc/tests/{contract.rs,server_contract.rs}`
- Modify: `crates/kaava-supervisor/src/server.rs` (`features`)
- Modify: `apps/desktop/src/protocol.ts`, `protocol.test.ts`

```rust
/// In [`ServerMsg::Welcome`]'s `features`: the frame after a plain `Attached` is a screen snapshot
/// (the session's screen, history and modes as a VT stream), drawn at `Attached::cols` × `rows`.
pub const FEATURE_SNAPSHOT: &str = "snapshot";

    Attached {
        session: SessionInfo,
        #[serde(default)]
        kitty_flags: u8,
        #[serde(default, skip_serializing_if = "is_false")]
        catch_up: bool,
        /// The size the snapshot that follows was taken at (only with FEATURE_SNAPSHOT, and never
        /// with `catch_up`): size the terminal to it, write the frame, then fit.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cols: Option<u16>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rows: Option<u16>,
    },
```

`protocol.ts` mirrors it (`cols?`, `rows?`, u16, both or neither, never with `catch_up`). Its rules list gains the `snapshot` rule.

**Step 1: Failing tests:**
- The fixtures `welcome` (with `snapshot`), `attached_snapshot` and `attached_no_size`, in both languages.
- `protocol.test.ts` rejects `cols` 65536, one without the other, and a size together with `catch_up`.
- `server::features` lists `snapshot` under either console host.

**Step 4:** `cargo test -p kaava-ipc`, `cargo test -p kaava-supervisor server::`, `pnpm test protocol` → pass.

**Step 5:** commit `feat(ipc): snapshot feature, and attached's snapshot size`.

**As built (e7a1304):**
- **`FEATURE_SNAPSHOT`** (`"snapshot"`) is listed by every supervisor from this commit on. At e7a1304 a plain `attached` still carried no size, and its frame was the raw scrollback; the snapshots came with Task 10.
- **`attached.cols` / `rows`:** u16, both or neither, never with `catch_up`. They are serialized only when present, so every other `attached` reads exactly as before.
- **Fixtures:** `welcome` lists `snapshot`; new `attached_snapshot` (120 x 30), `attached_snapshot_max` (65535 x 65535) and `attached_no_size`.
  - Both contract suites check them.
  - `contract.rs` also refuses 65536, -1, a string and a fraction.
  - `protocol.test.ts` refuses those, one without the other, and a size with `catch_up`.
- **Mutants killed:** no validation of the size, the u16 bound off by one, a size accepted with `catch_up`, one without the other accepted, the feature not offered, the size always serialized.

---

### Task 10: Snapshots for full replays; the catch-up rule; a 512 KiB raw ring

**Files:**
- Modify: `crates/kaava-supervisor/src/session.rs` (`open_lane`, `Attachment::screen`, `CATCH_UP_MAX`)
- Modify: `crates/kaava-supervisor/src/backlog.rs` (`open_at` takes the optional size, into `Attached`)
- Modify: `crates/kaava-supervisor/src/main.rs` (`RAW_RING = 512 * 1024`, was `SCROLLBACK_CAP` 4 MiB)
- Test: `session.rs` inline, `tests/server_e2e.rs`

```rust
/// A catch-up larger than this is sent as a snapshot instead: 10 000 lines of snapshot parse in
/// about 10 ms in xterm.js, 256 KiB of raw output in about 3 ms, 4 MiB in 36-45 ms.
pub const CATCH_UP_MAX: u64 = 256 * 1024;

    fn open_lane(&self, s: &mut Session, backlog: &Arc<Backlog>, from: Option<u64>) -> Arc<Lane> {
        // ...
        match from {
            Some(from) if s.info.alive && from >= s.ring_start() && from <= end && end - from <= CATCH_UP_MAX => {
                /* catch-up, as today */
            }
            _ => match s.screen_frame() {
                // `None` only after an engine panic (Task 7): the raw ring, as before this plan.
                Some((frame, cols, rows)) => backlog.open_at(&lane, info, kitty, frame, end, None, Some((cols, rows))),
                None => backlog.open_at(&lane, info, kitty, Self::replay_frame(s), end, None, None),
            },
        }
    }
```

An exited session gets a snapshot too (its last screen), then `Exited`.

**Step 1: Failing tests:**
- `attach_sends_a_snapshot_that_rebuilds_the_modes_after_the_ring_wrapped` (e2e): `?2004h ?25l ?1004h`, then 2 MiB of output.
- `a_resume_within_catch_up_max_is_a_catch_up`
- `a_resume_past_catch_up_max_is_a_snapshot`
- `a_resume_past_the_ring_is_a_snapshot`: replaces `a_tab_resumed_after_its_scrollback_wrapped_is_replayed_whole`.
- `a_resync_sends_a_snapshot`
- `pausing_and_resuming_a_streaming_tab_loses_and_repeats_nothing`: unchanged for catch-ups. A resume that becomes a snapshot is compared through an `Engine` rebuild.
- `restoring_full_tabs_to_a_slow_client_overruns_no_replay`: unchanged.
- Every query policy test still passes.

**Step 4:** `cargo test --workspace` → pass.

**Step 5:** commit `feat(supervisor): full replays are screen snapshots; large catch-ups too; 512 KiB raw ring`.

**As built (978bbf0, with 36376b2 and the e2e follow-up below):**
- **`Session::open_lane`.** A catch-up needs all of:
  - the session is alive;
  - the raw ring still holds everything since the client's position;
  - that is at most `CATCH_UP_MAX` (256 KiB, about 3 ms of parsing in xterm.js).

  Anything else gets a snapshot of the engine, with `attached.cols` / `rows` its size: an attach, a resync, a resume with no usable position or more missed, a held hidden tab coming back by itself after a flood, an ended session. Only a session whose engine has failed (now, while snapshotting, or before) gets the raw ring, with no size.
- **`steer_hidden`** reopens lanes with the session borrowed mutably, since a snapshot can fail and drop the engine. The engine is still fed after the steering, so a snapshot taken for a lane opened at a chunk is the stream up to it, and the chunk goes live after it.
- **`Attachment::screen`** (channel attaches: tests, tools) holds the snapshot and its size. `Attachment::snapshot()` is still the raw scrollback.
- **`main.rs`:** `RAW_RING` is 512 KiB (was 4 MiB).
- **Output frames end on whole characters** (the lead's requirement, beyond the plan).
  - A read that ends inside a UTF-8 sequence holds its first bytes back for the next read. At exit they go out as they are, before `Exited`.
  - Chunks, merged frames, catch-ups (at chunk ends) and snapshots then never split a character. xterm.js 6.0.0's decoder drops one split after a 0x80 continuation byte (… – — • ‘ ’ “ ” and the ZWJ; `utf8-split.test.ts` pins the bug).
  - Offsets count only delivered bytes, so catch-ups stay exact. The carry also keeps a C1 control's two bytes together.
- **`server.rs`:** a connection's backlog reaches the test hook before its welcome. That race made `a_hidden_flood_is_resynced_once_shown_not_while_it_floods` fail now and then.
- **Tests.** The e2e tests that pinned "wrapped ring: whole replay" and byte-exact replays now pin snapshots. Each is checked through an `Engine` rebuild (the terminal after snapshot + live output is the stream's up to there), plus byte-exactness since the last snapshot:
  - the seams of attaches during a flood;
  - resyncs of a stalled client, each a snapshot at 100x30;
  - 25 paused and resumed rounds;
  - the query-count test, its stream from the raw ring;
  - a held tab's comeback after a 4 MiB burst, now a snapshot;
  - a resume past the ring.

  New:
  - an attach after the ring wrapped rebuilds `?1004h` and `?9001h` (OpenConsole's opening modes, gone from the raw ring), at the size of the last resize;
  - a resume is a catch-up up to `CATCH_UP_MAX` and a snapshot past it;
  - a held tab that missed more comes back with a snapshot;
  - a snapshot that panics falls back to the ring;
  - no delivered chunk, and no frame a client is sent, ends inside a character;
  - an e2e flood of … through ConPTY. Measured, ConPTY did not split one in 20 000 lines: the unit tests are the ones that fail without the carry.
- **Mutants killed:** the limit off by one, no limit, never a catch-up, the size not sent, the size swapped, a raw replay though the engine works, the engine fed before the steering, the resize not reaching the engine, no UTF-8 carry, the carry dropped at exit, a 4-byte lead taken as 3.
- **Tests made robust on a loaded machine.**
  - 36376b2: `a_huge_paste_stalls_neither_the_connection_nor_other_sessions` bounds its requests by ten times their slowest of three runs with nothing else under way, never below the old 1.5 s and 3 s. A stall behind the paste would take 8 s or more; if the bounds pass 6 s, the run says so and does not judge.
  - e09df72: under the same load (every other workspace test binary running alongside), `server_e2e` failed in 4 of 6 runs, in four tests. Each judged by the rate its program meant to write, or by how fast the test itself read; a loaded machine slows ConPTY (and the reader) for longer than the rules look, and the supervisor then does the right thing.
    - `a_hidden_flood_is_resynced_once_shown_not_while_it_floods` and `a_hidden_session_is_judged_quiet_only_over_a_whole_check_window`: `OutputTimeline` samples the session's `output_bytes` (what the quiet rule reads). A resync fails the test only if no whole check window since the overrun was quiet by the rule's own measure.
    - `pausing_and_resuming_a_streaming_tab_loses_and_repeats_nothing`: it waits until the flood has written 256 KiB before flicking, and flicks until it has seen `ROUNDS / 3` catch-ups (at most four times as many rounds), judging its counts against the rounds it took.
    - `a_hidden_tab_is_held_through_a_burst_and_streams_again_by_itself_once_light`: an early comeback is checked against the policy (some whole hold-off light), and the run tried again, at most three times.
    - After: 10 runs, 32 of 32 each time. The rules rightly resynced after a quiet window 7 times meanwhile. Mutants killed: a hidden overrun session resynced at once, the rule judging before a whole window, a held tab reopened while heavy.
    - Not changed: `supervisor_process`'s `stop_waits_for_a_supervisor_that_is_already_shutting_down` failed 3 times in those runs; its 2 s `PING` stand-in can exit before `stop` starts.

---

### Task 11: Client: draw a snapshot at its size, then fit

**Files:**
- Modify: `apps/desktop/src/session.ts` (`TermSink.resize`; `onAttached(info, kitty, catchUp, size?)`), `session.test.ts`
- Modify: `apps/desktop/src/main.ts` (the `attached` case; `onCaughtUp` fits and sends the size), `main.test.ts`
- Modify: `apps/desktop/src/resize.ts` (`ResizeSender.markSent`), `resize.test.ts`

In `SessionView.onAttached`, for a plain `attached` with a size:

```ts
if (!catchUp) this.term.reset();
if (size) this.term.write('', () => this.term.resize(size.cols, size.rows)); // after the reset, before the frame
```

`main.ts`:
- on `attached` with a size: `tab.resize.markSent(cols, rows)`, with no immediate `sendNow`;
- `onCaughtUp`: `tab.fit.fit()` for the active tab (a hidden tab fits when shown), then `resize.sendNow` if the size differs;
- without a size (an older supervisor): as today.

`FULL_RESET`'s comment now says what the snapshot restores.

**Step 1: Failing tests:**
- `session.test.ts`:
  - `a_snapshot_is_drawn_at_its_size_after_the_reset`: recording `TermSink`;
  - `a_catch_up_never_resizes`.
- `main.test.ts` (the real `main.ts` in jsdom, fake WebSocket):
  - `after_a_snapshot_the_tab_is_fitted_and_its_size_sent_once`;
  - `an_older_supervisor_still_gets_its_size_at_attach`;
  - `a_hidden_restored_tab_is_fitted_when_shown`.
- Mutation-check: resize before the reset; fit before the parse.

**Step 4:** `pnpm test`, `pnpm typecheck` → pass.

**Step 5:** commit `feat(desktop): draw snapshots at the size they were taken, then fit`.

**As built (9fe997b, then G7: 8a1bff4 and 9627cdf):**
- **`session.ts`:** `TermSink.resize`. A plain `attached` with a size resets, then resizes the terminal to the snapshot's size from a write callback (after the reset, before the frame, in order with what xterm.js still has queued). Once the frame is parsed, it calls `onSnapshotDrawn`. A catch-up never resizes, nor does a replay without a size (an older supervisor). `FULL_RESET`'s comment says what the snapshot restores.
- **`main.ts`:**
  - at such an `attached`, the PTY is marked as already at the snapshot's size (`ResizeSender.markSent`: nothing pending goes out);
  - once the snapshot is drawn, the tab shown is fitted to its pane, and the size is sent at once if it changed;
  - a hidden tab is fitted when it is shown;
  - an older supervisor's `attached` is answered with the terminal's size, as before.
- **Tests,** seen failing first:
  - the parse order reset, resize, frame (a recording `TermSink`);
  - the drawn callback once, after the parse, with the size;
  - no resize for a catch-up or a raw replay;
  - in the real `main.ts` (jsdom): xterm.js resizes to the snapshot size, parses it, then fits, and the PTY gets one resize; none when the snapshot is the pane's size; an older supervisor still gets its size at attach; a hidden tab restored with a snapshot is fitted (and resized) only when shown;
  - `markSent` drops a pending resize and makes a request for that size a no-op.
- **Mutants killed (10):** resize before the reset, resized outside the write order, fit before the parse, a catch-up resized, the size sent at `attached` anyway, never fitted, a hidden tab fitted, the fitted size not sent, the size ignored, `markSent` keeping a pending resize.
- **G7 after Task 11 was not met.** The supervisor builds a snapshot in under a millisecond; the rest was the UI's. A WebView2 profile of the first show of the 10 000-line tab showed:
  - the fit after the snapshot reflowing every line (`BufferLine.resize` and `clone`, 30-40 ms): a hidden tab was resumed at whatever size its PTY had;
  - the scrollbar moved, and its hide timer reset, at every line;
  - the tab left drawn by its replacement DOM renderer while its pane was already hidden.
- **What fixed it** (9627cdf unless marked):
  - **The snapshot comes at the pane's size.** `activate()` loads the WebGL renderer and fits the pane before the resume, and sends that size first (`ResizeSender.sync`, unless it is the size last sent or marked). The engine resizes (its cold history is text: nothing to reflow), and xterm.js only parses the snapshot. WebGL comes before the fit because its cells are whole device pixels and the DOM renderer's are not (156 against 154 columns here).
  - **The panes are the window's width.** `body`'s grid had an `auto` column, which grows to the toolbar's min-content (every tab, `nowrap`). With 11 tabs the panes were 1 692-1 701 px in a 1 280 px window: columns were cut off on the right, and the width changed with the tab bar (an activity dot), so two fits disagreed. The column is `minmax(0, 1fr)`.
  - **Hidden tabs' snapshots are drawn in idle time** after a restore or reconnect (`requestIdleCallback`, one tab at a time).
    - The candidates: hidden, paused, not attached on this connection, alive, and with no `activity` since. A tab with `activity` and no `attached` is held (a flood) and would get a new snapshot when shown anyway; the supervisor attaches a light one by itself.
    - Each is resumed at the shown tab's size and paused again once its snapshot is parsed, or after 5 s without one; each tab once per connection. Its first show is then a catch-up.
    - A hidden tab's frame over 64 KiB is written in slices that end after a line feed (`slices.ts`), so its parse yields to the tab shown. A cut there parses as the whole; one inside a character does not (xterm.js's decoder).
    - The cost: one snapshot parse per quiet hidden tab per connection, and its xterm.js buffer, which before was allocated only when the tab was first shown.
  - **The tab left keeps its WebGL renderer for two more frames** (`webgl.ts` `releaseHidden`). Released at once, its replacement DOM renderer drew every row of its now hidden pane before xterm.js's IntersectionObserver paused it, measuring each glyph: about 8 ms a switch.
  - **xterm.js patch (8a1bff4).** Viewport synced its scrollbar at every buffer scroll, and each sync moved it twice, each move resetting the scrollbar's hide timer: 20 000 moves and timers for a 10 000-line snapshot. It now syncs once the task that scrolled is over (a microtask). `scroll-sync.test.ts`: 3 984 timers for 2 000 lines unpatched, fewer than 20 patched.
- **G7, measured** (release builds with their own app identifier, real WebView2 over CDP, the harness of Task 12: 11 restored tabs, sessions spawned at 160x45, the window 1280x820). Two launches each, the G7 tabs shown in two orders (A / B):

  | Show | Before (e49dd2a) | After (9627cdf) | After, shown before its background draw |
  |---|---|---|---|
  | 10 000-line tab, first show | 84.6 / 69.6 ms | **24.7 / 16.0** (a catch-up) | 48.9 / 35.7 |
  | quiet 4 MiB Claude tab, first show | 50.5 / 51.2 | **12.0 / 9.0** | 27.4 / 27.3 |
  | flood tab (3.9-4.1 MiB/s), first show | 76.4 / 100.4 | **42.4 / 38.1** | 39.1 / 47.1 |
  | flood tab, each later show (an 812 KB snapshot) | 59.7-73.5 | **27.5-40.0** | 32.8-44.2 |
  | a quiet tab hidden for 10 s (a catch-up) | 15.5-29.0 | **8.9-18.5** | 8.1-22.4 |

  - The CSS fix alone (pane 156 instead of 209 columns) changes none of these much: 93.9 / 60.4 ms for the 10 000-line tab, 52.7-92.0 for the flood.
  - Every show is within 50 ms, also before the background draw. The flood tab is the closest (47.1 ms once) and needs no smaller snapshot.

---

### Task 12: Measure every gate

**Files:**
- Modify: `crates/kaava-supervisor/src/bin/kaava-echo-bench.rs` (`--fill-lines N`; `switch` reports the snapshot size)
- Create: `crates/kaava-supervisor/tests/engine_perf.rs` (ignored, release): `engine_throughput` (G2), `snapshot_build_time` (G6), `memory_per_session` (G4), `engine_resize_time` (G13)
- Modify: this plan, with an "As built" section holding every gate's number, before and after.

Method, as in Phase 0 Task 12:
- release binaries copied out of the scratch target;
- a scratch `KAAVA_STATE_DIR` per run;
- `perf-sample.ps1 -App kaava -StateDir <dir> -Seconds 15` during `--hold-secs 25`;
- ≥ 4 rounds each for G1 (the research showed ±2 points of noise);
- "before" is HEAD at the start of this plan.

The runs:
- **G1, G3:** `--scenario flood`, then `idle`.
- **G5:** `--scenario agents --fill-lines 10000`.
- **G7:** with the UI, real WebView2 over CDP, the `kaava:switch` measure as in Phase 0, on a build with its own app identifier so the user's Kaava keeps running. Cases:
  - a 10 000-line claude-like tab restored hidden, first show;
  - a quiet 4 MiB tab;
  - the 3.7 MiB/s flood tab;
  - a tab hidden for 10 s (a catch-up).
- **G9:** the fuzz at 2 000 seeds, from Task 6, rerun on the final tree.

**Commit:** `perf: headless VT gates measured`.

**As built (2026-11-24, at `5aa438d`): every gate measured.** The gates table above has the results. All runs are on this PC (Windows 11 26200, 16 logical cores), with release builds in scratch target dirs, a scratch `KAAVA_STATE_DIR` per run, and the user's own Kaava (`target\debug`, `%LOCALAPPDATA%\Kaava`) left running and untouched. "Engine off" is the same tree with `Session::send`'s final `Engine::feed` call removed, which was the shadow variant of Task 7; queries still feed up to their mark. Every run's output is kept under the session scratchpad (`fin/m/out-*`).

**First, the cleanups this pass made** (each in its own commit):
- **Two flaky e2e tests (b53692d).**
  - `server_e2e::a_hidden_tabs_cpr_is_answered_within_100_ms` waited for its helper by attaching and detaching a channel every 20 ms. An attachment is a live client while it lasts, so a CPR delivered in that window was left to it and never answered ("cpr timeout"); load widened the window. Holding the poll's attachment for 150 ms made all five queries time out. The test now reads `SessionManager::raw_scrollback` (new, read without subscribing); with the same 150 ms hold it passes.
  - `supervisor_process::stop_waits_for_a_supervisor_that_is_already_shutting_down`: its stand-in (`PING -n 600`) now runs until the test ends it, after `stop` said it is waiting and kept waiting for 2 s. Mutants killed: `stop` returning at once; a closed port taken as "not running".
  - A third, found by the ten runs (d715f83): `server_e2e::pausing_and_resuming_a_streaming_tab_loses_and_repeats_nothing` requires frames that went out merged. Under the parallel load its session wrote slower than its tab read, so nothing queued ("no frame was merged", 1 of 3 runs). If nothing merged while flicking, the shown tab now stops reading for a moment until frames merge. With the flood slowed to 96 KiB/s, the old test fails and the new one passes.
  - **Proof:** 10 consecutive `cargo test --workspace` runs, each while every workspace test binary ran a second time alongside (`par.sh`: all 30 at once), with 0 failures in either (below).
- **DECALN, P25 (c4c2ebf).** It now follows xterm.js's `screenAlignmentPattern`:
  - the cursor goes home first: the region's top in origin mode, where the rows above stay;
  - every row from there is filled over its whole length;
  - each `E` has the pen's colours, SGR flags and DECSCA protection, with a new, empty `extended`;
  - combined strings go.

  Red first: five `differential-found/decaln-*` streams and the reflow scenario `decaln_fills_the_alternate_screens_whole_rows`. Seven mutants killed.
- **The 30 `AfterResize` seeds, identified (5c9d1cf).** The continuation check was bisected to the byte where the drawn terminal starts to differ, and xterm.js's hidden alternate buffer was read at that point.
  - **3 were the snapshot's: fixed** (seeds 1226, 1249, 1750). The alternate buffer's saved cursor was saved at a pending wrap. xterm.js keeps that as the number `cols` across a resize while the buffer is hidden, and the snapshot wrote it as `savedX == cols` at the new width. `alt_saved_cursor` now writes `savedX` as it is.
  - **P26**, found beside it: DECRC also dropped P23's `cols + 1` once the buffer was widened. The vendor patch also adds the accessor `Term::xterm_alt_max_length`.
  - **19 are `AltMaxLength`**. The alternate buffer's `maxLength` is more than its rows, since xterm.js never shrinks it while the buffer is empty. A line scrolled off its top therefore stays as history, where a fresh terminal drops it. Only a resize makes this, so no snapshot can write it.
  - **8 are `AltSavedOffScreen`**: the hidden alternate buffer's saved cursor is past `cols + 1` or below the screen, where CUP cannot put it.

  `accept::hidden_state` now names these two reasons; the catch-all is gone. Both are per-seed and apply after the continuation only, because what follows the difference cascades (a DECRC that lands on another row moves everything printed after it), so a spot cannot bound it.
- **Task 12's bench options (5aa438d).** `kaava-echo-bench --fill-lines N` makes every hidden session first write N flood lines (`kaava-loadgen flood --frames N`).

**The four live fuzzers on the final tree** (release, 2 000 seeds or cases each, the commands of Task 5's "As built"): all pass.

| Run | Grid | Unexplained | Named in the snapshot | After the continuation | Reference threw |
|---|---|---|---|---|---|
| reflow, with resizes | 0 | 0 | 187: AltHistory 99, ReflowOnlyCell 53, SavedOffScreen 42, PendingWrapOverErased 9, PenNullInTheLastCell 3 | AltMaxLength 19, AltSavedOffScreen 8, SavedAbove 35 (4 known) | 40 |
| reflow, fixed size | 0 | 0 | 1: PendingWrapOverErased | SavedAbove 14 | 0 |
| differential, All | 0 | 0 | 182: DeadLink 174, ReflowOnlyCell 5, PendingWrapOverErased 3 | none | 9 |
| differential, settled | 0 | 0 | 147: DeadLink 138, ReflowOnlyCell 8, PendingWrapOverErased 4 | HiddenPen 2 | 8 |

**G1, the supervisor's CPU added by the engine** (% of one core, `perf-sample.ps1` over 20 s during the hold). 4 rounds each, alternating on and off:

| Load | Engine on | Engine off | Median added | Gate (+3) |
|---|---|---|---|---|
| (a) `kaava-echo-bench --scenario flood` (1 visible + 8 claude-like + 1 flood, all on the bench's fast connection); flood 4.7–4.9 MiB/s | 19.22, 18.61, 19.69, 18.91 (median 19.07) | 17.67, 17.43, 17.19, 16.73 (17.31) | **+1.8** | PASS |
| (b) the agents-all-day load: 8 claude-like + 1 flood, no client attached (each session as a held hidden tab is to the supervisor); flood 4.6–4.9 MiB/s | 17.28, 17.20, 17.28, 16.42 (17.24) | 14.09, 13.54, 13.46, 11.76 (13.50) | **+3.7** | **FAIL** by 0.7 |
| (c) Git for Windows' `yes.exe` in a shell, through ConPTY | 38.06, 39.31, 37.21, 39.31 (38.7) | 3.81, 3.66, 4.36, 2.96 (3.7) | **+35** | **FAIL** |

- **(a) and (b) are the same flood, and the engine costs about 2 points more in (b).** In (a) the bench's client takes the whole stream, which costs the supervisor as much with the engine as without. The engine's own cost is what parsing 4.7 MiB/s of the loadgen's short coloured lines at about 140 MiB/s comes to, about 3.4 % of a core. (b) measures that alone, and its every on-round is above every off-round. The research's "within noise" (Task 7: +2.9) was measured the way (a) is.
- **(c): ConPTY delivers a `yes` flood at 16.1 MiB/s (15.9–16.4) with the engine off, and 13.4 MiB/s (13.3–13.5) with it on.** OpenConsole hands over large reads here, about 22 000 context switches a second against 110 000 for the loadgen flood, so without the engine the supervisor costs only 3.7 %.
  - The engine parses `y\r\n` at about 40 MiB/s in 64 KiB chunks (`vendored_engine::p24_short_line_floods_feed_fast_enough`: 40.0; 26.4 in 4 KiB). Each line is a scrolled row and a cold line, which caps it at about a third of a core.
  - Parsing under the `sessions` lock on the reader thread also slows the reads, so the program writes 17 % less.
  - This is the cost of a hidden tab holding a real short-line flood. P24 halved it, and what is left per row is the cold writer's (`Rows::cold_row`, `Cold::push_row` / `evict`).
- **Typical case, 8 claude-like tabs and no flood:** supervisor 0.08 / 0.23 % with the engine, 0.08 / 0.08 % without, about 220 context switches a second.
- **Idle, 9 shells at their prompt:** supervisor 0.08 / 0.00 %, 6.8 / 7.8 context switches a second (the `\Thread(kaava-supervisor*)\Context Switches/sec` counters, filtered by pid).

**G2:** `cold::tests::cold_writer_throughput` (release, 4 KiB chunks, best of 9), MiB/s:

| Stream | The parse alone (drain) | Serialize | `Engine::feed` |
|---|---|---|---|
| flood | 259.4 | 165.0 | 141.7 |
| claude-like | 249.5 | 235.8 | 228.2 |
| torture | 171.1 | 156.1 | 141.8 |

Short lines (`short_line_flood_throughput`, 4 KiB), MiB/s: LF 11.3, CRLF 23.5, `y\r\n` 26.6, `hello world\r\n` 74.0, `line\e[K\r\n` 65.4, 120-column lines 237.2.

**G3, echo latency** (`kaava-echo-bench`, 300 samples each, engine on), p50 / p95 / p99 in ms:
- idle (8 runs): 0.20–0.21 / 0.28–0.30 / 0.32–0.44;
- under the hidden flood (4 runs): 0.08 / 0.13–0.14 / 0.21–0.31;
- with 20 sessions, 19 of them filled with 10 000 lines (2 runs): 0.19 / 0.29 / 0.35–0.41;
- largest single sample 0.92 ms.

**G4** (`session_memory`, release, through ConPTY): 0.24 MiB for a session with 10 lines. 3.47 MiB with 20 000 flood lines: 0.50 MiB of raw ring and 2.72 MiB of engine (hot and cold).

**G5** (`--scenario agents --fill-lines 10000 --settle-secs 10`, 2 runs): supervisor private 78.4 / 78.0 MiB, working set 77 MiB. For comparison, the bench flood load (10 sessions) holds 12.3–12.8 MiB with the engine and 8.1–8.5 MiB without.

**G6** (`snapshot_of_10k_flood_lines…`, release): 0.42 ms and 938 921 bytes for 10 031 lines.

**G7** (the G7 harness of Task 11; a release desktop with the identifier `ai.kaava.desktop.g7test`, a scratch state dir and WebView2 profile; 11 restored tabs at 160x45; the pane 156x45), ms, orders A / B:

| Show | A | B |
|---|---|---|
| 10 000-line tab, first show | 14.8 | 12.8 |
| quiet 4 MiB Claude tab, first show | 9.9 | 17.2 |
| flood tab (4.5–4.7 MiB/s), first show | 35.3 | 36.8 |
| flood tab, later shows (812 KB snapshots) | 37.4, 26.6, 31.0 | 35.5, 47.8, 29.9 |
| a quiet tab hidden for 10 s (catch-up) | 13.1, 12.5 | 10.0, 13.1 |

**G13** (`reflow_fixtures`, ignored, release): the slowest resize was 0.92 ms (120 ↔ 80, up to 750 rows) and 1.02 ms (60 ↔ 40, up to 1 485 rows).

**The whole app.** `perf-sample.ps1 -DesktopPid` covers the release desktop (scratch identifier) and its supervisor; the load is as in the Windows Terminal comparison (160x45 tabs, tab 1 shown, the rest hidden, restored by the UI); 60 s, after 25 s to settle. % of one core:

| Load | UI | Supervisor | Kaava overhead | Working set / private, MiB |
|---|---|---|---|---|
| agents-all-day: 8 claude-like + 1 flood | 3.36 / 3.46 | 17.30 / 17.06 | **20.65 / 20.52** | 430 / 248–252 |
| typical: 8 claude-like, no flood | 3.69 / 5.02 | 0.60 / 0.75 | **4.29 / 5.77** | 429 / 254–255 |
| idle: 9 shells at their prompt | 1.53 / 0.86 | 0.00 / 0.00 | **1.53 / 0.86** | 396–402 / 217 |

Against the same load in Windows Terminal 1.25 (results doc: 25.9 % of a core, 160 MiB working set, 206 MiB private), Kaava's overhead is 20.5–20.7 %. It was 59.7 % before hidden tabs were paused, and 18–20 % after (supervisor 14.6–15.6), both before the engine. The engine's share is the supervisor's rise to 17.1–17.3, about 2 points. The UI is not quite idle with nothing happening, at 0.9–1.5 %. That is probably the shown tab's blinking cursor (`cursorBlink`) and WebView2's own timers, which this plan did not change; its wakeups were not counted.

**Ten runs under load.** Each of 10 consecutive `cargo test --workspace` runs had every workspace test binary running a second time beside it (`par.sh`). Results: all 10 passed with 0 failures, and so did every binary of the 10 loads (32 test binaries a run). Before d715f83, run 2 of 3 had failed in `pausing_and_resuming_a_streaming_tab_loses_and_repeats_nothing`.

**What failed, and why** (both closed by the G1 fix below, which also says what the lines here got wrong: the cold writer was not most of the cost):
- **G1 (b), +3.7 against +3, and G1 (c), +35.** Both are the engine's per-row cost on short lines, mostly the cold writer. A real `yes` flood in a hidden tab costs about a third of a core and slows the program by 17 %. Ways out, none built:
  - write cold lines lazily, from the rows at drain time in batches, or keep drained rows raw until a snapshot needs them;
  - let a held session skip the cold writer for a line the cold cap will evict before any snapshot could read it;
  - feed the engine outside the `sessions` lock, on the session's own thread (Risk 7).
- **G2's `Engine::feed` on flood, 142 MiB/s.** The gate is the parse (259, a PASS), but with the cold writer a flood is 8 MiB/s under the 150. This is the same cost as above.

---

### G1 fix: as built (2026-11-24, after `fd433ba`)

**Commits:** `feat(vendor): P27, plain lines skippable and the parser at rest`; `perf(engine): hold plain lines back, drop what a long run of them scrolls out (G1)`; this section.

**Where the time went.** Release, 120x30, the stages of `Engine::feed` timed apart (a scratch test, not kept), ns per line:

| Stream | vte, no-op handler | + `Term` (print, scroll) and drain, rows discarded | + cold serializer (`Rows::cold_row`) | + `Cold::push_row` | `Engine::feed` |
|---|---|---|---|---|---|
| `y\r\n`, 64 KiB chunks | 3.3 | 39.1 | 54.1 | 67.4 | 70.1 (110 in 4 KiB) |
| loadgen flood (`flood-tail.bin`, 74 B lines) | 106 | 264 | 378 | 441 | 446 |

- `yes` through ConPTY is pure `y\r\n` after a 26-byte prelude (3 s captured through `SessionManager`, 44 MB). At 16 MiB/s that is 5.6 M lines a second, so the +3 budget leaves about 5 ns a line.
- Even with no cold writer at all, the `Term` costs 39 ns a line: 22 % of a core. Candidates 1 and 2 of the diagnosis (batching or skipping the cold writer) remove at most the 31 ns above that, and candidate 3 (feeding outside the lock) moves the cost to another thread, not off the CPU. No per-line work fits the budget: lines have to be skipped unparsed.
- The 4 KiB figure's extra 40 ns are P24's row cache: each feed that ends between drains gives back the rows cached since, and the next feed allocates them again. Not fixed (the held path below does not go there).

**What was built.** A session feeds its engine with `Engine::feed_deferred` (`Session::send`), which holds plain lines back (`engine/plain.rs`):
- **A plain line** prints on the cursor's row and ends with CR LF: printable ASCII, UTF-8 characters from U+00A0 on but U+FEFF (which the parser drops; C1 controls are controls, vte P9), SGRs (`ESC [` digits, `;` and `:`, `m`; at most 48 bytes and 15 separators, so vte never ignores one), and lone CRs. Every CR-separated run fits on the row, counting one cell for ASCII and two for anything else, so nothing wraps. Anything else (TAB, BS, a bare LF, any other sequence) is not plain.
- **Lines are held** from a line's start where `Term::can_skip_plain_lines` holds (P27: `xterm_js`, the main screen, the whole screen as the scroll region, the cursor in the first column with no wrap pending, the viewport at the bottom, no link registered) and the parser is at rest (vte P27, `Processor::is_ground`). After output that is not plain, holding starts again from the next line's start, up to 4 times a feed while 4 KiB are left. Held lines are bytes in a `VecDeque`, with a mark every 64 lines, the offsets of the SGRs that start with a reset, and where each feed ended inside a line.
- **Dropping.** Once more than `keep_lines` + 512 are held (`keep_lines` = rows + `hot_lines` + `DRAIN_SLACK` + 10 000 + 64: 10 636 at 120x30), the oldest down to `keep_lines` (to a mark) are dropped unparsed. That many plain lines after a line scroll its row out of the screen, the hot history and the cold history's 10 000 lines, so nothing a snapshot shows, and nothing parsed later, depends on those rows. What else they do is applied without them: their SGRs from the last one that starts with a reset are parsed (the pen after them), and `Term::skip_plain_lines(n)` (P27) moves the cursor down to the bottom and counts the rest as scrolls (xterm.js's `ybase`, the saved cursor that follows the lines up, the vi cursor, the wrap flags of the rows the cursor goes onto). At the first drop, the rows the engine had are drained to the cold history and forgotten, as the lines held would push them out.
- **Memory.** While lines are held, the oldest cold lines that the held ones will push out go as they come (`Cold::forget_lines`, which gives back their memory), and the held buffer grows by a quarter at a time. Past 1 MiB held (wide rows of long lines), the oldest are parsed instead, to a mark, or all of it where there is none (a review fix, `28c6071`: a CR-only progress meter never ends its line, and was held without bound). A flood held at 120x30 takes at most 41 KB more than the full engine before it, and 1.3 MiB less once lines are dropped.
- **Settling.** Anything that reads the engine parses what is held first, in the pieces it came in (a feed's end inside a line ends xterm.js's print run, as it did): `Engine::settle` before a snapshot (`Session::screen_frame`), `Engine::feed` before a query's reply, `Engine::resize`. `snapshot` and `cursor_report` assert a settled engine, `term`, `cold` and `mode` in debug builds.

**Why it is exact.** The state after the dropped lines differs from the full parse only in rows that the `keep_lines` lines after them push out of the cold history's line cap (the line cap alone decides which lines stay once more than 10 000 newer complete lines follow; the byte cap can only drop more of the same old ones). The pen, cursor, saved cursor, `ybase`, wrap flags and print-run state are set as the full parse sets them, and the vte state after CR LF or an SGR is the same. Links are excluded (a line feed moves their markers, and a print registers its line). Without a drop, held lines are parsed exactly as they came, cut where the feeds were cut.

**Tests** (each red first or mutation-checked):
- `engine::tests::held_plain_lines_leave_the_engine_as_parsing_every_byte_does`: 12 random streams of 50 000 lines (plain lines with every kind of SGR, wide and non-ASCII text, CRs, exact-width lines; between them long lines, cursor moves, DECSC/DECRC, ED 3, the alternate screen, scroll regions, links, SU, RIS, a combining mark at a line's start, autowrap off), in random chunks, with random reads and resizes: the snapshot, the canonical dump and the CPR equal those of an engine fed every byte, also after `REVEAL` (DECRC, ED 3, DECRC, RI, a print at the bottom). At least 100 000 lines must be dropped (about 160 000 are). `held_plain_lines_fuzz` (ignored) runs 2 000 such cases: equal, 25.2 M lines dropped, on the final tree.
- `a_short_line_flood_is_dropped_but_the_lines_a_snapshot_shows`: a full engine, 5 000 held lines (the cold lines they push out go), a bold underlined pen set in a dropped line, 200 000 `yes` lines: all but the last `keep_lines` dropped, nothing left of the old rows while held, the same engine once settled, the pen on the next print.
- `held_lines_are_settled_by_a_snapshot_a_resize_and_any_other_output`: 10, `keep` + 512 (no drop), `keep` + 513 and 3 `keep` lines, then nothing, ED 3, the alternate screen there and back, left on, and an unfinished line; a resize while held.
- `a_link_after_dropped_lines_goes_where_xterm_js_drops_it` (`ybase` counts the dropped line feeds), `nothing_is_held_where_lines_could_not_be_dropped`, `held_lines_take_the_room_of_the_history_they_push_out` (memory, counting allocator), the classifier's own tests in `plain.rs`, and `vendored_engine::p27_*` (the parser at rest; where lines may be skipped; each line count from each row against the same lines parsed, then DECRC).
- `vendored_engine::p27_short_line_floods_held_back_cost_a_scan` (ignored, release): `yes`, `hello world` and the loadgen flood through `feed_deferred` in 64 and 16 KiB pieces, settled at the end, at least 400 MiB/s each (measured 954–1 023, 2 056–2 066 and 1 087–1 104; the old path does 41 and about 150). It prints the final settle: 1.29–1.32 ms (`yes`), 5.36–5.79 ms (loadgen flood).
- `snapshot_differential`'s engine is now fed as a session feeds it (`feed_deferred`, settled): the committed cases and the live fuzz go through the held path, the reflow fuzz through `feed`.
- **Mutants killed** (25 tried on the final tree, 22 killed; a script in the session scratchpad, `g1fix/mutate.py`): the saved cursor or the cursor not moved, the wrap flags kept, `ybase` unbounded, the link, alternate-screen, scroll-region and parser-at-rest checks dropped, the pen's SGRs not parsed or every SGR taken for a reset, `keep_lines` without the cold lines or short by the screen, the old rows kept, too many or no cold lines forgotten, the cold buffer not shrunk, the held buffer doubling, the cuts not replayed, wide characters counted one cell, a bare LF, a C1 control or an over-wide run taken for plain. **Equivalent, survived:** `ybase` not counted at all (the `keep_lines` lines parsed afterwards always fill xterm.js's scrollback), the parser-at-rest check without vte's upstream UTF-8 count (with `xterm_utf8` the held bytes are counted apart), and a first parameter with subparameters taken for a reset (`0:x` resets in vte and xterm.js alike). A redundant pen-link check was removed (a pen's link with no data registers nothing).

**The four live fuzzers on the final tree** (2 000 each, the commands of Task 5): the same as before, in every count: reflow with resizes 0 grid, 0 unexplained, 187 named (AltHistory 99, ReflowOnlyCell 53, SavedOffScreen 42, PendingWrapOverErased 9, PenNullInTheLastCell 3), after the continuation AltMaxLength 19, AltSavedOffScreen 8, SavedAbove 35 (4 known), 40 threw; fixed size 0 / 0, 1 named, SavedAbove 14; differential All 0 / 0, 182 named (DeadLink 174, ReflowOnlyCell 5, PendingWrapOverErased 3), 9 threw; settled 0 / 0, 147 named (DeadLink 138, ReflowOnlyCell 8, PendingWrapOverErased 4), HiddenPen 2, 8 threw.

**The gates again** (the method of "As built": release builds, scratch state dirs, `mload.ps1` / `measure.ps1` / `perf-sample.ps1`, 4 rounds alternating; "fd433ba" is `fin/bin-on`, "off" `fin/bin-off`, the build of the first G1 rounds). % of one core:

| G1 load | This change | `fd433ba` | Off | Added now (then) |
|---|---|---|---|---|
| (a) bench flood | 17.20, 17.59, 15.72, 17.43 (17.32) | 18.98, 18.60, 18.76, 19.92 (18.87) | 15.25, 16.97, 16.19, 20.31 (16.58) | **+0.7** (+2.3) |
| (b) 8 claude-like + 1 flood, no client | 14.24, 12.84, 13.16, 13.93 (13.55) | 16.35, 17.90, 16.35, 18.14 (17.13) | 11.43, 13.16, 13.07, 14.17 (13.12) | **+0.4** (+2.8 against that day's off, 14.32) |
| (c) `yes` through ConPTY | 6.07, 6.15, 4.36, 4.83 (5.45) | 36.21, 37.04, 38.94, 37.82 (37.43) | 3.42, 3.27, 3.58, 3.74 (3.50) | **+2.0** (+33.8) |

- The rows "this change" for (b) and (c) are the final build; a first build without the memory changes measured (b) 13.00, 12.99, 13.85, 13.32 against off 14.56, 14.24, 14.40, 13.23 and (c) 4.20, 5.06, 4.59, 5.68 against 4.36, 3.27, 3.50, 3.74 (+1.2), and is the build of (a), G7 and the whole app below.
- `yes` writes 16.06–16.27 MiB/s (off 16.11–16.25; `fd433ba` 13.35–13.39). The supervisor's private bytes: (c) 3.6–3.8 MiB (off 3.6, `fd433ba` 6.3–6.9); (b) 10.1–10.4 (off 7.5–7.7, `fd433ba` 11.9–12.2).
- What (c) still costs is the scan: about 3 ns a `y\r\n` (`p27_short_line_floods_held_back_cost_a_scan`).
- **Typical** (8 claude-like): 0.16 / 0.23 %, off 0.23 / 0.23, 220 context switches a second. **Idle** (9 shells): 0.00 / 0.16 %, off 0.08 / 0.00, 6.8–7.2.
- **G2** (`cold_writer_throughput`, now with a "held" mode): drain 277.7 / 256.1 / 175.3, serialize 184.6 / 245.4 / 157.3, `Engine::feed` 159.1 / 236.8 / 144.8, held 278.5 / 234.9 / 145.4 MiB/s (flood / claude-like / torture). The fixtures repeat their prelude every 2 MiB, which ends each run of held lines; a steady flood is the 1 087–1 104 above. `fd433ba` in the same session: drain 259.3 / 244.8 / 169.9, `Engine::feed` 149.1 / 226.2 / 142.3. `Engine::feed` itself did not change; G2's "8 short" was noise around 150.
- **G3:** idle p95 0.28–0.30, p99 0.32–0.41; under the bench flood p95 0.11–0.12, p99 0.16–0.22; 20 sessions p95 0.27–0.30, p99 0.35 ms.
- **G4** (`session_memory`): 3.47 MiB with 20 000 lines, 0.25 MiB with 10, as before.
- **G5:** 78.9 / 79.1 MiB private.
- **G6:** 0.46 ms, 938 921 bytes for 10 031 lines. **A tab holding a flood's lines settles them first:** 1.3 ms (`yes`), 5.4–5.8 ms (the loadgen flood) more under the lock, once. For such a tab the snapshot is over G6's 2 ms; nothing else is.
- **G7** (`g7/h/matrix.ps1`, this change against `fd433ba`'s supervisor, the same desktop, orders A / B), ms: the flood tab first 42.5 / 40.6 (35.1 / 37.9), later 37.0, 34.2, 35.4 / 37.5, 31.2, 36.4 (33.3, 26.2, 30.4 / 30.1, 25.7, 31.3); the other shows 8.1–24.4 (7.3–17.3). PASS; the flood tab's show is 5–7 ms slower, the settle.
- **G13:** 0.63 ms (120 ↔ 80), 0.93 ms (60 ↔ 40).
- **The whole app** (the Windows Terminal comparison's load): 8 claude-like + 1 flood **17.45 / 16.57 %** (UI 3.51 / 3.30, supervisor 13.94 / 13.26; it was 20.65 / 20.52); 8 claude-like **4.71 / 4.34**; idle **0.62 / 0.78**. Working set 428–435 MiB, private 247–258 MiB, as before.

**Review fixes** (after `2710f4a`): the hold cap above; P28 (`d2eec4a`), the saved cursor stopping at `i32::MIN / 2` instead of overflowing after 2^31 scrolls (older than this fix, which brought it to a few seconds of `yes`); a debug accessor left in P27 removed.

**Left as it is:**
- G6 for a tab holding a flood (above): a per-session lock (Risk 7) would take the settle off the other tabs.
- Plain lines are not held while a link is registered (until its markers are trimmed), on the alternate screen or in a scroll region, nor past 1 MiB of held bytes (about 10 000 lines of 100 bytes: wide rows of long lines).
- The settled `Engine::feed` (queries, restores, tests) parses every line, at the speeds above.

### Final measurements, after Kaava's own pseudoconsole (2026-11-24)

Platform optimization ranks 4 and 5 (`docs/research/2026-11-24-platform-optimization.md` §1, §2, "As built"): sessions now run in a pseudoconsole Kaava creates itself, with Windows Terminal 1.25's 128 KiB overlapped pipe, a reader that takes a flood in ~10 KB reads, and WT's flags (wcswidth for the glyph width). The method of "As built" above, against `98744ab` (ranks 1–3, 6, 7), 4 rounds alternating, medians; the user's own Kaava ran beside it for part of the time. % of one core:

| Gate or load | Before (`98744ab`) | After |
|---|---|---|
| G1 (a) bench flood, supervisor | 17.28 | **4.39** |
| G1 (b) 8 claude-like + 1 flood, no client, supervisor | 13.43 (113 000 context switches/s) | **2.56** (930/s) |
| G1 (c) `yes`, supervisor | 4.86 (16.1 MiB/s) | **2.61** (16.2 MiB/s) |
| The flood's rate, (b) | 4.75 MiB/s | 5.32 MiB/s |
| G3 echo idle, p95 / p99 ms | 0.28–0.29 / 0.33–0.40 | 0.28–0.30 / 0.30–0.37 |
| G3 echo under the bench flood, p95 / p99 ms | 0.11–0.14 / 0.14–0.28 | 0.14–0.21 / 0.18–0.28 (budget 15 / 50) |
| G7 flood tab, first show A / B, ms | 38.7 / 44.1 | 41.9 / 42.6 |
| G7 other shows, ms | 12.6–20.7 | 12.5–17.6 |
| **Whole app, agents-all-day** (UI + supervisor) | **18.2** (18.05–19.43) | **6.6** (6.48–6.63) |
| Whole app, typical | 5.72 / 6.14 | 5.56 / 6.32 |
| Whole app, idle | 1.40 / 1.17 | 1.85 / 1.27 |

Windows Terminal 1.25 on the agents-all-day load: 25.9 %. Memory is unchanged (working set 428–436 MiB, private 245–263). G3 under a flood is about 0.05 ms worse at p95 (the flood arrives in larger pieces, each parsed under the `sessions` lock), well inside its budget.

---

### Task 13: Docs, and the hands-on checks

**Files:**
- Modify: `docs/plans/2026-11-22-phase0-terminal-spike.md`:
  - the header's accepted limitation: closed, pointing here;
  - Task 13 row 22;
  - Task 7's query policy: CPR is now answered while detached.
- Modify: `docs/spikes/2026-11-22-terminal-spike-results.md`: the rows below, once the user runs them.
- Modify: `README.md` ("Third-party code").

**Hands-on checks** (★ = gate), on a debug build from the scratch target dir (`pnpm tauri build --debug --no-bundle`, as in Phase 0):

| # | Check | How |
|---|-------|-----|
| ★29 | Modes after a wrapped reattach (replaces row 22) | Fill a Claude tab past 4 MiB, kill the UI, relaunch: multi-line paste is one bracketed paste, the cursor is as Claude left it, focus in/out still reaches Claude. Same with the tab hidden |
| ★30 | Snapshot fidelity by eye | Side by side with WT: the welcome box, colours, `✓ ✗ 日本語 🚀 ─│┌┐`, an OSC 8 link (Ctrl+click works after a reattach), the title |
| ★31 | Tab show speed | Restore 9 tabs, one with 10 000 lines and one flooding: every first show feels instant; `kaava:switch` ≤ 50 ms (G7) |
| ★32 | CPR while hidden | `kaava-test-cpr` in a hidden tab: every reply < 100 ms while hidden, and nothing is typed into the shell when the tab is shown |
| ★33 | Resize with content below the cursor | In a shell, print 100 lines, move the cursor up (`Write-Host "$([char]27)[10;1H" -NoNewline`), drag-resize narrow and wide several times, switch away and back: the tab looks identical before and after the switch. Then the same with Claude streaming |
| 34 | Scrollback depth after reattach | A tab with 10 000+ lines: after a UI restart, scroll to the top; about 10 000 lines, in order, with colours |
| 35 | Wide window | Maximized on the widest monitor, history filled: `perf-sample.ps1`'s supervisor private bytes stays within G5 |
| 36 | Alternate screen | A full-screen program (`edit`, or `vim` if installed); hide the tab, restart the UI: its screen is back; resize while it runs; quit: the shell's screen and history are back, reflowed to the new width |
| 37 | Engine failure fallback | Dev build: `KAAVA_ENGINE_FAIL=1` makes the engine panic on its next feed. The session keeps streaming, a reattach shows the raw ring (with the old mode limitation), and `supervisor.log` says so once |

Commit: `docs: headless VT in the supervisor: limitation closed, hands-on checks`.

---

## Size

13 tasks, about **6–9 working days**:

| Tasks | What | Days |
|---|---|---|
| 1–5 | vendoring and the small patches, widths, the engine, the serializer, the fixed-size harness | ≈ 2–3 |
| 6 | the reflow port and its cross-language tests | ≈ 3–4 |
| 7–11 | session, queries, protocol, snapshots, client | ≈ 1.5–2 |
| 12–13 | measurements and docs | ≈ 0.5 |

The port is the largest single piece, and the one most likely to grow: each disagreement the fuzz finds costs a fixture and a fix.

---

## Risks

1. **Porting xterm.js's reflow faithfully** (the new risk this decision adds). The port reproduces behaviour, not intent, oddities included:
   - the cursor line is truncated when narrowing;
   - background-only cells are dropped on reflow;
   - the `copyCellsFrom` combined-data `FIXME`;
   - the "sanity check" break.

   The fuzz and the scenarios are the specification. A rare disagreement may survive 2 000 seeds. Each one found becomes a fixture.
2. **Coupling to the xterm.js release.** The engine now embeds xterm.js 6.0.0's reflow and widths, so `@xterm/xterm`, `@xterm/headless` and `@xterm/addon-unicode11` are pinned exactly. Upgrading xterm.js means rerunning Tasks 2, 5 and 6, and re-porting any reflow change. The fixture tests on both sides fail on such a change, so it cannot slip in silently.
3. **Fork size.** The patch set grows from a few dozen lines (P1–P6) to about 750 with `xterm_reflow.rs`. It is confined to one new file plus a call in `Term::resize`, so upstream updates rarely touch it. The vendored README lists every hunk. alacritty's own `Grid::resize` stays in the tree, unused by Kaava, which keeps upstream diffs small.
4. **The option contract.** xterm.js takes another resize path when `windowsPty` or `windowsMode` is set, and another reflow when `reflowCursorLine` is. A contract test (Task 5) pins `TERMINAL_OPTIONS`; changing one of them means re-porting.
5. **Cold history equivalence.** Lines in the cold history are re-wrapped by xterm.js when drawn instead of being reflowed, which is the same except for:
   - **background-only erased cells at the end of a cold line.** xterm.js's reflow would drop them on a width change, while a snapshot draws them;
   - **histories over 10 000 lines,** where xterm.js trims by its own row count and the engine by lines and bytes, so the oldest rows can differ by a few.

   Both are measured in Task 6's "snapshot after resizes" check and accepted there.
   **Measured in Task 6:**
   - **Cold history: pinned as known.** Seven random seeds differ where xterm.js counts rows the engine holds only as cold text.
     - The saved cursor: ED 3 and every reflowed line move xterm.js's absolute `savedY`.
     - Widening joins the hot rows into fewer than the screen holds, and xterm.js then pulls history rows back onto it.
   - **Cold history: the flood.** `recorded_flood-tail_flips` fills xterm.js's buffer, and its ring wraps. Narrowing to 2 columns then makes xterm.js overwrite its own newest rows, the cursor's included, with rows of its oldest lines (`lines.set(-k)` in `_reflowSmaller`'s batched insert). The engine keeps its rows in order. A tab with a full 10 000-line history that is narrowed hard shows that corruption in the live UI too.
   - **Cold history: ED 3.** It clears the cold history too (399e8d3). Since 1cac981 every form does, and RIS too (P20's `Term::scrollback_clears` replaced a byte scan for `CSI 3 J`). The saved cursor across it moves by the whole history, the cold rows at the width included (`Term::set_rows_above`, the review's I7). Reflow seeds 26, 597, 1 298, 1 326 and 1 444 match at every step now.
   - **Cold history: width.** Cold lines are written width-independent (fd1dad8): runs of erased cells (tabs, `CSI n G`, ECH) are laid out at the snapshot's width as xterm.js's reflow lays them out (`a\tb` held at 20 columns and drawn at 5 wraps as the reference does). A null cell that keeps a pen is held as one (`GAP_PEN_NULL`) and drawn as `Rows::row` draws one, at the width drawn.
   - **One endless line** (a 32 MiB `type` with no line break): its oldest rows are dropped past `COLD_CAP` or 10 000 rows, and the snapshot starts it on a wrapped row, as xterm.js's trimmed buffer starts. Past the byte cap the snapshot carries fewer rows than xterm.js keeps (at 120 columns, 8 738 cold rows against xterm.js's 10 000): the newest rows are drawn cell for cell, the count differs.
   **What a VT stream cannot write, as built.** `snapshot::unwritable(term, cold)` names each state below, and `snapshot::unwritable_where` says where each one shows in a dump (`Spot`). The fuzzers accept a snapshot difference only in the cells and fields a named reason predicts (`tests/common/accept.rs`, the review's I3). They fail on any other difference, and on a named reason that hides none. Each reason has a test that makes exactly that state (`what_a_snapshot_cannot_write_is_named`), and the committed cases pinned in `differential-pending.json` must be exactly the ones it names (`the_pending_snapshot_cases_are_the_unwritable_ones`). It reads the active grid, which is all a reference dump shows (plus the cold text's url ids for DeadLink).

   The adversarial review refuted five of the reasons: each was writable. Those constructions are built now (cce442a … 0e1cf5e), and the reasons are narrowed to what is left:
   - **`AltHistory`: the alternate screen's own history** (upheld). An empty alternate buffer keeps its `maxLength` when the rows shrink, so it then holds rows above its screen. Written there, they scroll away; only a resize makes them. Spot: the history and the line count.
   - **`SavedOffScreen`: a saved cursor past `cols + 1`, or below the screen where it cannot be put.**
     - **`savedX == cols + 1` is written** (0c8497e, with P23): at the pending wrap, a zero-width char after an SGR takes xterm.js's `x` one further, then DECSC.
     - **Past that:** an alternate buffer not shown keeps `savedX` unclamped across a resize. Only that resize makes it.
     - **Below the main screen, written** (688e9ef, 1cac981): DECSC on the last row under scaffold rows, which ED 3 then clears while leaving `savedY`. Under a cold history too, and past the rows a restored engine keeps hot: P20 moves a restored engine's saved line by its cold rows on ED 3, and `Cold::rows_at` counts them at the width.
     - **Still named:** below the alternate screen (it has no scrollback to scaffold with), and past xterm.js's scrollback.
   - **`ReflowOnlyCell`:** a wide char without its second half, or of width 1 (`copyCellsFrom`'s combined-data FIXME). Spot: every row from its line's last row up, since printing it lays the rest out again.
     - The review's last-column variant (autowrap off, a narrow char printed over the second half) was built and dropped (0e1cf5e): live settled seed 1 000 892 drew differently with an OSC 8 between the two chars. It is still named.
   - **`PendingWrapOverErased`: the cursor at a pending wrap over a cell erased since** (EL 1 reaches it), or the saved cursor at a pending wrap over a null cell that keeps a pen where `save_ahead` cannot save it first.
     - Only printing the cell reaches the pending wrap, and DECSC/DECRC would take the saved cursor's slot.
     - The review's SU construction (the row above printed through its last cell, a blank bottom row, the default region) is not built yet.
   - **`PenNullInTheLastCell`: a null cell that keeps a pen in the screen's last cell, after a wide char's second half.** Everywhere else it is written:
     - by RI (`last_cell_by_ri`);
     - or by xterm.js's print-run end (0e1cf5e, the review's construction): a wide char in the last two columns, a narrow char over its first half with the cell's pen (the second half becomes a null cell with the pen in use), then the cell before written again. No scroll, so a one-row screen too.
   - **`DeadLink`: a link xterm.js has dropped (P13), where the snapshot cannot make it dead again.** The review's construction is built (310050a): `?1049h OSC 8 ' ' ?1049l`. The link opened in the alternate buffer dies on leaving it, the pen keeps its url id, and the pen's SGR written again sets `HAS_EXTENDED`. It is used in the main screen's rows (one serves every dead link until another link opens), and for the pen, as the saved cursor is saved (`?1049h` saves as DECSC does). Still named, and written without a link:
     - with the alternate screen up;
     - with the saved cursor written ahead of the rows (it takes that slot);
     - for a row's first cell entered by a wrap, or the cursor at a pending wrap (`?1049l`'s DECRC ends the wrap);
     - in the cold history.

     Since 138ea83 the cold text keeps each link's url id (`GAP_LINK`), so a cold line never revives a dead link: drawn, the link opens only while `Term::link_alive` holds.
   - **`LoneSecondHalf`: a wide char's second half with no first half where ICH cannot make it** (upheld, moderate confidence). `Rows::row` makes one with a wide char two cells back, ICH 1 at its second half (xterm.js's `insertCells` nulls the first half and moves the second on), then the two cells before it written again.
     - **In the first two columns:** ICH leaves it two cells on at least, so only a reflow puts it there.
     - **After cells that are wide or keep a pen:** written again, those would be destroyed.
   - **`OriginAboveRegion`** (0e1cf5e): the cursor above the scroll region in origin mode, which CUP relative to the region cannot reach; it is written at the region's top. Before, the line was cast negative (`CSI 18446744073709551615;2H`, the review's audit failure, at adversarial-harness seeds 0xa8abb8d1fa016a39 and 0x283c2d7d41e44a9d, chunk-dependent through the harness's random feed sizes).
   - **Fixed in the writer:**
     - a one-row main screen whose first row continues one no longer there: a junk row wraps into it, and ED 3 clears it (688e9ef);
     - a null cell that keeps a pen, in a cold line (`GAP_PEN_NULL`), or in the screen's last cell by RI;
     - erased cells with a background to a cold line's end, which started at the wrong column after a default run;
     - a lone second half by ICH (`seed-18`);
     - a saved cursor at a pending wrap over a null cell that keeps a pen, saved ahead of the rows (live settled 1 001 694);
     - a cold line's row that a wrap filled with a background: the line's default cells are erased again (live All 1 001 453);
     - a gap count holding an LF byte (10 cells) no longer ends a cold line early.

     After the fixes, P7's reflow fuzz (2 000 seeds, at 5a6836c) has 0 unexplained differences, down from 280 at 8fb935f.
     - **With resizes:** 188 seeds named, by reason: AltHistory 99, SavedOffScreen 42, ReflowOnlyCell 53, PendingWrapOverErased 9, PenNullInTheLastCell 5.
     - **At a fixed size:** 2 seeds named, PendingWrapOverErased 1 and PenNullInTheLastCell 1.
   - **The cold history, which the detector cannot see** (it reads cells, and the cold part is text). These are pinned by seed with why: `SNAPSHOT_PINNED` in `tests/reflow_fuzz.rs` and `tests/snapshot_differential.rs`, plus `cold:` entries in `differential-pending.json`. A pinned seed that starts to match fails.
     - **The placeholder's pen.** xterm.js's reflow leaves a plain null cell before a wide char it moves to the next row. Printing the cold text again makes that cell with the wide char's pen. Reflow fuzz seeds 47 and 1345.
     - **Reflow through several widths** (seed 1184): fixed by 1cac981. The cold writer dropped a leading wide-char spacer that ended a row; it is a cell of the line, as xterm.js's plain null is. Its pin is gone.
     - **A link that died after its line went cold** (P13): fixed by 138ea83 (url ids in the cold text). Its 8 + 11 live pins are gone, and `DeadLink` names the cold case.
     - **Pending, writable:** none left. Settled 1 001 694 was a saved cursor over a null cell that keeps a pen. All 1 001 453 was a row a wrap filled. `seed-18` was a lone second half. All three are fixed above.
     - An earlier class, cells changed after their line went cold through the extended attributes they share with the pen, was the engine's: P15 (4db5afa) models xterm.js's AttributeData, and those seeds now draw as the reference.
6. **OpenConsole's reflow still differs from xterm.js's,** as it does today. An app's cursor-relative output right after a resize relies on ConPTY's CPR resync, and the engine now answers that CPR exactly as xterm.js would.
7. **Lock hold time.** Parsing runs under the `sessions` lock (≈ 0.3 ms per 64 KiB at 200 MiB/s), as do snapshots (≤ 2 ms, G6) and resizes (≤ 3 ms, G13). If G3 regresses, move the engine behind a per-session lock: delivery is already serialized per session. Since the G1 fix, a tab that holds a flood's plain lines back parses its last ≈ 10 600 of them when it is read: its snapshot, a query's reply or a resize then holds the lock for 1.3 ms (`yes`) to 5.4–5.8 ms (the loadgen flood) more, once. That is the price of a hidden flood costing next to nothing; a per-session lock would take it off the other tabs.
8. **A panic in the engine** under the lock would end every session. It is contained by `catch_unwind`; the session falls back to its raw ring, losing modes past 512 KiB, for that session only (decision 4; check 37).
9. **Palette sets (OSC 4/10/11/12) and the title stack are not in snapshots.** No Claude Code use was found.
10. **An old UI with a new supervisor** draws snapshots at its own size. This only happens on a downgrade.
11. **Very wide windows.** Hot rows are bounded by bytes, not width (`hot_lines`), and the cold ring by bytes, so wide output means fewer lines of history. G5 is measured at 120 columns; check 35 covers a wide window.
12. **xterm.js corrupting its own buffer.** On 40 of 2 000 random seeds, an alternate screen holding history grows past its `maxLength` on a resize. xterm.js then holds fewer lines than `ybase + rows`: its viewport covers lines that do not exist, and a print into one throws (`Cannot read properties of undefined`). A grid cannot hold that state, so the fuzz compares those seeds only up to it. What the user sees, measured on seeds 195, 14 and 321:
    - **After a snapshot**, the drawn screen is the engine's: the bottom rows, in order, one row away from the live viewport. It converges with the live terminal once the application redraws.
    - **On seed 321**, the live terminal throws at its next write, and the terminal drawn from the snapshot does not.
    - **So a reattach heals the state** rather than making it worse.

## Still open

Nothing blocks the plan. Two points are revisited with data:
- **cold compression**, only if G5 fails;
- **libghostty-vt**, only if a later need, such as grapheme clustering in the UI, reopens the engine choice. `engine/` keeps that swap to one module, but the reflow port would have to be redone for it.
