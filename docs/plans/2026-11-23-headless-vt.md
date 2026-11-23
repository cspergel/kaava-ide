# Phase 0 · Headless VT in the supervisor: implementation plan

> **For Claude:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task by task.

**Goal:** the supervisor keeps every session's terminal state (screen, scrollback, modes, cursor, title) in a native headless VT. A full replay becomes an exact **screen snapshot**: a VT byte stream that rebuilds that state in a freshly reset xterm.js. This covers attach, reattach, resync, a restore's first show, and a catch-up the raw ring can no longer serve. The supervisor answers **CPR** for sessions no client sees. Any tab shows in **≤ 50 ms**, including one with 10 000 lines of history. The state can be persisted (the Phase 1 recovery hook). This fixes the accepted limitation in `docs/plans/2026-11-22-phase0-terminal-spike.md` (header, and Task 13 row 22): modes an app set once at startup are lost once the 4 MiB ring wraps.

**Architecture:** each `Session` owns an `Engine` (`crates/kaava-supervisor/src/engine/`). It is fed every delivered chunk in `Session::send`, under the `sessions` lock, at the same point as the raw scrollback and the kitty scanner. Its stream offset is therefore exactly `Chunk::end`, and a snapshot taken at attach is atomic with the subscription, as the replay is today.

The engine has three parts:
- **`alacritty_terminal`'s `Term`** (vendored, five small patches). It holds the screen plus a short *hot* history, which reflows on resize.
- **A *cold* history.** Rows that scroll off the hot history are serialized to VT text, stored as logical lines (about 80 B per line), and capped at 1 MiB. xterm.js reflows them itself when it draws them.
- **A serializer.** It writes cold history, hot history, screen and state as one VT stream.

Everything else stays:
- **The raw ring.** It shrinks from 4 MiB to 512 KiB and now serves only the pause feature's generic catch-up.
- **`vt.rs`.** It still owns the kitty flags (WT semantics), DA1 and the reply policy, and gains CPR / DSR and DECRQM from engine state.
- **The client.** It keeps xterm.js; it only learns the snapshot's size, so it can draw it at the size it was taken and then fit.

**Tech stack additions:** `alacritty_terminal` 0.26.0 (Apache-2.0) and `vte` 0.15.0 (Apache-2.0 OR MIT), both vendored under `vendor/` with a patch list, and `[patch.crates-io]` in the workspace `Cargo.toml`. Dev-only on the client: `@xterm/headless` 6.0.0 (MIT, the same xterm.js release as `@xterm/xterm`), for the fidelity harness.

**Scope:** Windows only, Claude Code + PowerShell, as Phase 0. The supervisor gets the engine, snapshots, cold history, CPR / DSR / DECRQM answering, and a persistable snapshot API (no disk writes yet). The UI keeps xterm.js and its web UI. The protocol change is additive, behind `welcome.features` `"snapshot"`.

**Out of scope:**
- A native renderer, or a native app.
- Writing snapshots to disk and restoring sessions across a supervisor restart (Phase 1 uses the hook from Task 3).
- Grapheme clustering (xterm.js 6 + unicode11 does not cluster, so neither may the engine).
- Kitty graphics and sixel.
- OSC 4/10/11/12 palette *sets* in snapshots (no Claude Code use found; noted under risks).
- A larger ConPTY pipe.
- Porting xterm.js's reflow into the engine (see Task 11 and the open decisions).

**Engine decision (2026-11-23, measured below):** `alacritty_terminal` 0.26.0, vendored with five patches.

Why it wins:
- It matched a reference xterm.js **cell for cell on realistic output** with a 300-line serializer. Over 0 differing cells in 1.2 million on the claude-like and flood streams, at 120×30 and across four resize sequences.
- It parses at **~200 MiB/s**, so a 3.7 MiB/s flood costs about 2 % of a core.
- It is pure Rust under MSVC, with no third-party binary in the one process whose survival *is* the product (every session dies with the supervisor).
- Zed ships it the same way: a fork pinned to a commit.

Its weaknesses, each handled by the plan:
- **Memory:** 2.94 KB per scrollback line at 120 columns, allocated 1000 rows at a time. Handled by the hot/cold split and patch P1.
- **A 2 MiB synchronized-update buffer per session.** Patch P5, plus `NoSync`.
- **Widths differ from xterm.js's unicode11 on 0.77 % of codepoints.** Patch P3 swaps in the same table.
- **Missing public accessors** for scroll region, main grid while the alternate screen is up, and history eviction. Patches P2 and P4.
- **Its kitty stack has a bug and non-WT semantics.** We keep `vt.rs` and switch the engine's kitty support off.
- **Blink, overline and SGR 21 (double underline) are not stored** (accepted; listed under risks).

**The runner-up is libghostty-vt 1.0.1**, through the `ghostty-vt` 0.9 crate. It is measured as better on raw numbers:
- 300–410 MiB/s, and ~1.0 KB per line.
- A built-in VT formatter that matched xterm.js on all three test streams with no code of ours.
- A binary snapshot for persistence.

It is not chosen for now:
- It is a two-week-old 1.0 written in Zig/C, inside the supervisor.
- On Windows it ships only a GNU-ABI static library. Ours is an MSVC build, so it links only with `rust-lld` (works, measured) or with a Zig 0.17 source build.
- The Rust binding is a one-person crate, 2 weeks old, whose README says "macOS is the only supported runtime".

The engine sits behind one module (`engine/`). Its interface is `feed`, `resize`, `snapshot`, `cursor`, `mode` and `drain_cold`, so swapping it later touches one module. This is open decision 1.

---

## Research results (2026-11-23, this PC: Windows 11 26200, 16 logical cores)

All numbers come from throwaway prototypes under the session scratchpad (`vt-research/`): a scratch `CARGO_TARGET_DIR`, scratch state directories, and release builds. Streams were captured through the real path (`SessionManager` + bundled OpenConsole 1.25, 120×30):
- `kaava-loadgen claude-like 60 --seed 1`: 61 KiB, 122 lines.
- `kaava-loadgen flood 10 --seed 1`: 45.7 MB, about 4.5 MiB/s.
- A **torture** stream: 204 KiB. It holds every SGR attribute, 16/256/truecolor, underline styles and colour, CJK, emoji, VS16, ZWJ, flags, combining marks, OSC 8, a title, DEC line drawing, 320-column wrapped lines, an Ink-like 6-line redraw under `?2026`, kitty push, a scroll region, `?25l`, the mouse and focus modes, bracketed paste, application cursor and keypad, and DECSCUSR.

### Candidates

| | alacritty_terminal 0.26.0 | libghostty-vt 1.0.1 (`ghostty-vt` 0.9.0) | vt100 0.18.1 | wezterm-term |
|---|---|---|---|---|
| Licence | Apache-2.0 (vte: Apache-2.0 OR MIT) | MIT (binding Apache-2.0) | MIT | MIT |
| Maintenance | 0.26.0 2026-04-06; commits to 2026-11-18; Zed uses a pinned fork | 1.0.0 2026-11-06, 1.0.1 2026-11-11; semver ABI promise (snapshot format excluded); Rust binding first published 2026-10-08, one maintainer | 3 releases in Oct 2026 | **not on crates.io** (only forks: `tattoy-wezterm-term`, `zeughaus-wezterm-term`); wezterm's last release 20240203 |
| Windows | pure Rust, MSVC: builds and runs | prebuilt is GNU-ABI only; MSVC needs `rust-lld` (`GHOSTTY_VT_PREBUILT_MSVC=1`, linked and ran here) or Zig 0.17 from source | pure Rust | not tried (not published) |
| Reflow on resize | yes, scrollback + screen (not the alternate screen) | yes, primary screen | **no** (rows truncated/padded): out | yes (per source) |
| Kitty flags | tracked, but a push onto a full stack removes from the *title* stack (bug), CSI = u bypasses the stack, alt-screen swap differs from WT: **keep `vt.rs`** | tracked (8-deep stack) | no | yes |
| OSC 8 | yes (per cell, `Arc`) | yes | no | yes |
| DECRQM | yes, from its modes | yes | no | yes |
| CPR / DSR 5 | yes (`Event::PtyWrite`) | yes | no | yes |
| Built-in VT serializer | **no** (plain text only): ours, Task 4 | **yes** (formatter: VT, with modes, scroll region, cursor, style, hyperlinks, charsets; no title, no DECSCUSR) | visible screen only | not checked |
| Parse, flood / claude-like / torture, 4 KiB chunks | **196 / 202–208 / 195 MiB/s** (183 at 80 B chunks) | 411 / 302 / 339 MiB/s (342 at 80 B) | 78 / 132 MiB/s | — |
| Memory, 120 cols, 2k / 5k / 10k lines of history (measured: counting allocator; ghostty: process private bytes over 10 terminals) | 5.72 / 14.15 / 28.14 MiB (2.94 KB/line; rows allocated 1000 at a time), **+ 2.00 MiB** vte sync buffer per session (patch P5); 0.17 MiB with no history | 2.29 / 5.33 / 10.28 MiB (~1.0 KB/line; 1.52 MiB floor per terminal) | 3.47 / 8.51 / 16.85 MiB | — |

CPU added to the supervisor (alacritty, fed in `Session::send` exactly as Task 6 will; `kaava-echo-bench --scenario flood`, fast client, `perf-sample.ps1 -App kaava` over 15 s of the 25 s hold; HEAD `5f448c6` against the same tree plus the engine; two rounds each): see the CPU table at the end of this section.

### Fidelity: snapshot vs a reference xterm.js

Method:
- **Reference:** `@xterm/headless` 6.0.0 + `@xterm/addon-unicode11` 0.9.0 (activeVersion `'11'`, as `main.ts`), 10 000 lines of scrollback, fed the raw capture.
- **Snapshot terminal:** a fresh one, given `FULL_RESET` then the prototype's snapshot.
- **Compared** bottom-aligned, every line and every cell: characters (combining marks included), width, fg, bg, attribute flags, underline style and colour, and the OSC 8 URI. Also `isWrapped`, the cursor, `term.modes`, cursor visibility, the alternate buffer and the title.
- **"Engine grid"** compares the engine's own cells with the reference, with no serializer in between.

| Stream (120×30) | Lines | Snapshot | Serialize | Cells differing (snapshot / engine grid) | Cursor, modes, title |
|---|---|---|---|---|---|
| claude-like | 122 | 10 KB | 0.08 ms | **0 / 0** | equal |
| flood, 10 000 lines of history | 10 030 | 782 KB | 6.6 ms | **0 / 0** of 1 203 600 | equal |
| torture | 151 | 29 KB | 0.23 ms | 720 / 530, all attribute flags: blink, overline and SGR 21 double underline, which alacritty does not store; 1 `isWrapped` flag (below) | equal |
| libghostty-vt formatter, torture (`unwrap` on) | 151 | 34 KB | 0.17 ms | **0** cells; same 1 `isWrapped` | title and DECSCUSR not emitted by its formatter |

- **The one `isWrapped` difference is a model difference, not a bug.** alacritty marks "continues on the next row" on the row that wraps; xterm.js marks "continues the previous row" on the next row. When a scroll region moves the second row away (`ESC[3;18r` then output), the two disagree about the row now below. It is cosmetic, and only affects how that line reflows later.
- **DECSCUSR:** the prototype always wrote it. With no app-set style, that turned Kaava's blinking cursor (`cursorBlink: true`) into a steady block. Task 4 writes it only when the app set one.
- **Snapshot size:** 78–84 B per line, against ~84 B per line raw for claude-like output. A 10 000-line snapshot is under 1 MB.

### Resize and reflow: engine vs xterm.js

ConPTY (OpenConsole 1.25) **emits nothing on a resize**. Measured: three resizes (120×30 → 80×30 → 100×24 → 140×30) of an idle session with 40 wrapped lines produced 0 bytes. Its 1.22+ source reflows its own buffer and later asks the terminal for the cursor (DSR CPR, a 500 ms wait). So the terminal, and the engine, must reflow on their own.

Each stream was fed at 120×30, then resized in both terminals, and the engine grid and its snapshot were compared with xterm.js:

| Stream | 80×30 | 80×30 → 100×24 | 60×20 → 140×40 | 200×50 |
|---|---|---|---|---|
| claude-like | 0 | 0 | 0 | 0 |
| flood (10 000 lines) | 0 | 0 | 0 | 0 |
| 40 × 155-column lines (wrapped) | 0 | 0 | 0 | 0 |
| torture prefix (wide chars, emoji, links, 320-column lines), cursor on the last row | 0 (flags only) | | | 0 (flags only) |
| the same, cursor moved up to row 10 (`ESC[10;20H`), content below it | **differs** (70 % of cells: rows shifted) | | **differs** | **differs** |
| 60 ASCII lines, cursor moved to row 10 | content equal, **cursor row differs** | | | rows differ |

**Agreement is exact whenever the cursor is on the last row of content.** That is a shell at its prompt, Claude Code's input box, and streaming output. It breaks when there is content below the cursor: alacritty keeps the screen bottom-anchored, xterm.js does not. libghostty-vt disagrees with xterm.js in the same cases, in other ways. A live tab whose terminal reflows differently from the engine diverges until the app redraws, which Claude Code does on every resize. Task 11 makes the engine authoritative after a resize; see open decision 2.

### Widths: engine vs xterm.js 6 + unicode11

Per-codepoint widths over all 1 114 112 codepoints:
- xterm.js: `unicodeService.wcwidth` with unicode11 active.
- alacritty: `unicode-width` 0.2.3, exactly what `Term::input` calls.
- libghostty-vt: the cursor advance with mode 2027 off.

Compared over the 149 186 codepoints assigned in Unicode 15:

| | differ from xterm.js | in the emoji blocks U+1F000–1FAFF | main classes |
|---|---|---|---|
| alacritty (`unicode-width`) | **1 146 (0.77 %)** | 114 | engine 2 / xterm 1: 817 (Unicode 12+ emoji such as 🫠 U+1FAE0, Yijing trigrams, some Khmer); engine 0 / xterm 1: 301 (soft hyphen, Arabic marks); engine 1 / xterm 0: 22 |
| libghostty-vt | 1 110 (0.74 %) | 140 | as alacritty, plus regional indicators (🇯 2 vs 1) |

Everything Claude Code and the loadgen draw agrees: ✓ ✗ ✅ 🚀 ❤ ⭐ ⚠ ⚙ ✨ 👀 🤖 👍, CJK, Hangul, box drawing, braille spinners, `…`, `●`, VS16 and ZWJ (both 0, no clustering on either side).

**A mismatch shifts the rest of its row in the snapshot**, and the live engine's cursor (CPR) with it. Patch P3 (Task 2) gives the engine xterm.js's own table, generated from the addon and checked by a cross-language fixture, so the count is **0**.

Windows Terminal itself (grapheme mode, its 1.22 default) differs from both: VS16 sequences take 2 cells, and a ZWJ sequence counts as one cluster. That gap between xterm.js and WT exists today and is unchanged here.

### Snapshot parse cost in xterm.js (headless, parsing only; min of 7 after a warm-up)

The medians (≈ 15 ms) are quantized by the write buffer's timer, so minimums are shown.

| Frame | Size | xterm.js parse |
|---|---|---|
| snapshot, 1 000 lines (flood / claude-like) | 78 / 84 KB | 3.2 / 1.6 ms |
| snapshot, 5 000 lines | 383 / 411 KB | 5.9 / 5.4 ms |
| snapshot, 10 000 lines | 764 / 819 KB | **9.9 / 11.7 ms** |
| today's whole raw replay, 4 MiB (flood / claude-like) | 4 MiB | 35.6 / 44.6 ms |

In WebView2 a 4 MiB replay measured 91–118 ms click-to-drawn (Task 12's last table), about 2.3× this parse. Expected for a 10 000-line snapshot: about 25–30 ms click-to-drawn.

### CPU added to the supervisor

Method:
- **Before:** HEAD `5f448c6`.
- **After:** the same tree with an `alacritty_terminal` `Term` (2 000 lines of history, `NoSync`) per session, fed in `Session::send`.
- Release builds in scratch target dirs, a scratch `KAAVA_STATE_DIR` per run.
- `kaava-echo-bench --scenario flood --hold-secs 25` (1 visible + 8 claude-like + 1 flood, all on the bench's connection, fast client).
- `perf-sample.ps1 -App kaava -StateDir … -Seconds 15` during the hold.

| Run | Flood rate | Supervisor CPU (% of one core) | Per MiB/s | Echo p50 / p95 / p99 (flood) | Supervisor private |
|---|---|---|---|---|---|
| before, round 1 | 4.34 MiB/s | 21.2 | 4.9 | 0.08 / 0.12 / 0.15 ms | 10.4 MiB |
| before, round 2 | 3.58 MiB/s | 19.8 | 5.5 | 0.12 / 0.18 / 0.22 ms | 10.3 MiB |
| engine, round 1 | 4.31 MiB/s | 17.8 | 4.1 | 0.08 / 0.13 / 0.20 ms | 10.3 MiB |
| engine, round 2 | 4.06 MiB/s | 20.0 | 4.9 | 0.11 / 0.17 / 0.33 ms (one 142 ms max) | 10.3 MiB |

- **No increase above run-to-run noise:** about ±2 points here, with the flood's own rate varying 3.6–4.3 MiB/s.
- **Expected cost from the parse throughput:** 4.3 MiB/s ÷ 196 MiB/s ≈ 2.2 % of a core.
- **The engine round 2 max of 142 ms** was a single sample (p99 0.33 ms). Task 12 reruns with more rounds to tell whether it is noise.
- **Idle echo** was 0.20 / 0.27–0.29 / 0.31–0.39 ms in all four runs.

---

## Performance and parity gates

Each is measured in Task 12. A FAIL blocks the merge, or gets a recorded deferral with the user's agreement.

| # | Gate | Budget | Measured in research |
|---|---|---|---|
| G1 | Supervisor CPU, `kaava-echo-bench --scenario flood` (fast client), engine on vs off | ≤ +3 points of one core (median of ≥ 4 rounds each) | 19.8–21.2 % before, 17.8–20.0 % with the engine: within noise; ≈ 2.2 % expected |
| G2 | Engine parse throughput, flood and claude-like captures, 4 KiB chunks (`engine_throughput`, ignored test) | ≥ 150 MiB/s | 196 / 202–208 MiB/s |
| G3 | Echo latency (unchanged gates) | idle p95 ≤ 1 ms, p99 ≤ 5 ms; flood p95 ≤ 15 ms, p99 ≤ 50 ms | idle 0.20 / 0.27 / 0.31 ms (base) |
| G4 | Memory, one busy session at 120×30 (engine + cold + raw ring, counting allocator) | ≤ 4 MiB; empty session ≤ 0.5 MiB | design: ≈ 1.5 + 1.0 + 0.5 = 3.0 MiB |
| G5 | Supervisor private bytes, 20 sessions (`--scenario agents`, each first filled to 10 000 lines) | ≤ 50 MiB + 4 MiB × 20 = 130 MiB | design: ≈ 20 + 20 × 3.0 = 80 MiB |
| G6 | Snapshot build under the `sessions` lock | ≤ 2 ms (hot 1 000 lines + cold copy); frame ≤ 1.1 MB for 10 000 lines | 0.65 ms for 1 000 lines; 782 KB for 10 030 |
| G7 | Tab show, click to drawn (WebView2, `kaava:switch`), for: a claude-like tab with 10 000 lines restored hidden; a quiet tab with 4 MiB of output; the tab flooding at 3.7 MiB/s | ≤ 50 ms each | today 94–118 ms (whole replays); snapshot parse 10–12 ms |
| G8 | Fidelity: claude-like, flood and torture captures at 120×30 vs reference xterm.js | 0 differing cells (torture: only blink, overline, SGR 21), cursor, modes and title equal, no visible `isWrapped` difference beyond the scroll-region case | 0 / 0 / 720 attribute-only |
| G9 | Reflow: the same streams resized as in the research table, cursor on the last row | 0 differing cells | 0 |
| G10 | Widths: engine vs xterm.js unicode11, every codepoint | 0 mismatches | 1 146 before P3 |
| G11 | Round trip: engine A → snapshot → fresh engine B → snapshot equals A's (byte for byte) | equal | (new) |
| G12 | Queries: every CPR, DSR 5, DECRQM, DA1 and kitty query answered exactly once, by the supervisor while no live client sees it, and identical to what xterm.js answers for the same stream (fixture) | exact | (new) |

---

## Memory strategy (budget: supervisor ≤ 50 MiB + 4 MiB per session; 20 sessions)

The constraint: alacritty costs 2.94 KB per history line at 120 columns, 30 MB for 10 000 lines, and allocates rows 1 000 at a time. 20 Claude tabs at 10 000 lines each would be 600 MB. xterm.js keeps its own 10 000 lines in the UI (`TERMINAL_OPTIONS.scrollback`), and a snapshot needs no more than that. Per session:

| Part | What | Cap | 120 cols |
|---|---|---|---|
| Hot engine | screen + the newest `hot_lines` rows of history, reflowing, cells at 24 B | `HOT_BUDGET` = 1.5 MiB → `hot_lines = clamp(HOT_BUDGET / (cols × 24 + 32) − rows, 200, 2000)`, so wide windows keep fewer rows, not more memory | ≈ 500 lines, 1.5 MiB |
| Cold history | rows evicted from the hot history, serialized at eviction (SGR, OSC 8; wrapped rows without a line break, so a logical line stays one), whole logical lines | `COLD_CAP` = 1 MiB and 10 000 − `hot_lines` lines | ≈ 12 000 lines at ~80 B |
| Raw ring | the last delivered bytes, for catch-ups only | `RAW_RING` = 512 KiB (was 4 MiB) | 0.5 MiB |
| vte buffer | removed by P5 (never used: `NoSync`) | 0 | 0 (was 2 MiB) |

- **A busy session costs about 3.0 MiB**, an idle shell well under 0.5 MiB (P1 makes the hot rows grow 64 at a time).
- **20 sessions:** ≈ 20 MiB base + 60 MiB = **80 MiB**, against a 130 MiB budget.
- **Why cold history is stored as text:** cold lines are VT text, so they reflow in xterm.js at whatever width the client has, and cost ~80 B per line instead of 2.9 KB. They do not reflow inside the engine: once a row has left the hot history, it never comes back on screen through a resize. That is the same limit as any terminal with a scrollback cap.
- **Compression is held in reserve.** If G5 fails, compress the cold ring (e.g. `lz4_flex`, pure Rust; flood text compresses about 4×). It is not built until a gate needs it.

---

## Protocol (additive; backward-compatible through `welcome.features`)

**`welcome.features` gains `"snapshot"` (`FEATURE_SNAPSHOT`).** It says: the frame after a plain `attached` (no `catch_up`) is a snapshot drawn at `attached.cols × attached.rows`.

**`attached` gains `cols` and `rows`** (u16). Both are optional, and are sent only with a plain `attached` from a supervisor that lists `snapshot`. They give the size the snapshot was taken at. The client:
1. resets, as today;
2. resizes its terminal to that size (ordered after the reset, through a write callback);
3. writes the frame;
4. once it is parsed, fits the pane (xterm.js reflows) and sends `resize` if the size differs.

**Unchanged:**
- `catch_up`: the frame is still only the bytes the client missed.
- `kitty_flags`: still the flags as of the end of the frame.
- The rule that queries in a replay or catch-up are never the client's to answer. A snapshot contains no queries; the reply guard stays as defence.
- The win32-input-mode state. The snapshot ends with `?9001h` when ConPTY set it, so `SessionView.win32` follows as it does from a replay.

**Compatibility:**

| UI | Supervisor | Behaviour |
|---|---|---|
| new | old | no `snapshot` feature: frames are raw replays, handled exactly as today |
| old | new | it ignores `cols`/`rows` and writes the snapshot at its own size. That is fine at the same size, and at another size it is no worse than today's raw replay at another size. The UI and supervisor ship together; this pairing only happens on a downgrade |
| new | new | snapshots, drawn at the right size, then fitted |

**What the supervisor sends** (its choice, as the protocol already says):

| Event | Frame |
|---|---|
| `attach`, a resync, a `resume` with no usable position | `attached` + snapshot |
| `resume` with a position the raw ring still holds, and at most `CATCH_UP_MAX` (256 KiB, ≈ 3 ms to parse) missed | `attached {catch_up}` + the missed bytes |
| `resume` with more missed | snapshot |
| Channel attach (`SessionManager::attach`, tests and tools) | unchanged: `Attachment::snapshot()` is the raw scrollback; `Attachment::screen` (new) is the snapshot |

The shared fixtures gain `welcome` listing `snapshot`, `attached_snapshot` (with `cols` 120, `rows` 30) and `attached_no_size`. `contract.rs`, `server_contract.rs` and `protocol.test.ts` check them, including the u16 range.

---

## Migration path (from the raw ring and catch-up)

The pause feature's generic catch-up (stream offsets, `Backlog::close` positions, `catch_up` frames, owed replies) is kept as is. What changes is only which frame a full replay holds, and how big the raw ring is.

1. **Shadow (Tasks 1–7):** the engine is fed and measured (G1–G6), but nothing reads it except tests (queries move to it in Task 7). No protocol change, and the raw replay is still what clients get. Revert by removing one call in `Session::send`.
2. **Snapshots (Tasks 8–10):** behind `FEATURE_SNAPSHOT`. Lanes opened without a usable catch-up get the snapshot frame; the raw ring stays 4 MiB for one task, so a revert is one constant.
3. **Catch-up rule and smaller ring (Task 9):** `CATCH_UP_MAX` and `RAW_RING = 512 KiB`. A catch-up that the ring can't serve, or that is bigger than `CATCH_UP_MAX`, becomes a snapshot, not a whole raw replay. The tests that pinned "wrapped ring → whole replay" now pin "→ snapshot".
4. **Queries (Task 7):** CPR / DSR 5 / DECRQM from engine state. DECRQM was always "not recognized" while detached; now it gives the engine's value.
5. **Docs (Task 13):** the accepted limitation and Task 13 row 22 in the Phase 0 plan are closed, and `FULL_RESET`'s comment in `session.ts` is updated.

**Persistence hook for Phase 1:** `Engine::snapshot()` is a VT stream that rebuilds the state in any terminal, xterm.js or a fresh `Engine` alike (G11). Persisting a session means writing:
- `snapshot()`;
- the kitty flags;
- the win32 flag;
- the title.

Restoring a dead session's history means feeding that stream into a fresh `Engine` (Task 3, `Engine::restore`).

---

## Conventions for every task

As in the Phase 0 plan:
- Paths are relative to the repo root.
- The shell is PowerShell; prefix `$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path";` if `cargo` is missing.
- Tests must earn their pass: real output of the unit, a boundary case and a failing case, never a value the test constructed itself. Each new test is seen failing first.
- Mutation-check each task's core: break the code deliberately and watch a test fail, as Phase 0's "Mutation-checked" notes did.
- Commit per task.
- **Never build into the user's `target\` while their Kaava runs from `target\debug`.** Use `$env:CARGO_TARGET_DIR = "$env:TEMP\kaava-vt-target"` for every build and test of this plan, and a scratch `KAAVA_STATE_DIR` for anything that starts a supervisor.

---

### Task 1: Vendor `vte` 0.15.0 and `alacritty_terminal` 0.26.0 with Kaava's patches

**Files:**
- Create: `vendor/vte/0.15.0/` (the crate as published: `cargo download` or the `.crate` from `~/.cargo/registry/cache`, unpacked), and `vendor/vte/0.15.0/KAAVA-PATCHES.md`
- Create: `vendor/alacritty_terminal/0.26.0/` (same), and `vendor/alacritty_terminal/0.26.0/KAAVA-PATCHES.md`
- Modify: `Cargo.toml` (workspace `[patch.crates-io]`)
- Modify: `crates/kaava-supervisor/Cargo.toml`
- Test: `crates/kaava-supervisor/tests/vendored_engine.rs`

The patches, each with its test (a test exercises the public behaviour; none asserts on a private field):
- **P1** `alacritty_terminal/src/grid/storage.rs`: `MAX_CACHE_SIZE` 1 000 → 64. Rows are allocated 64 at a time instead of 1 000 (1 000 rows at 120 columns is 2.9 MB, whatever the history limit).
- **P2** `alacritty_terminal/src/term/mod.rs`, new read accessors:
  - `pub fn scroll_region(&self) -> Range<Line>`;
  - `pub fn main_grid(&self) -> &Grid<Cell>` (`inactive_grid` while the alternate screen is up, else `grid`);
  - `pub fn active_charset(&self) -> CharsetIndex`;
  - `pub fn title(&self) -> Option<&str>`;
  - `pub fn cursor_style_set(&self) -> Option<CursorStyle>` (the app's DECSCUSR, `None` if never set).
- **P3** `Config::char_width: fn(char) -> Option<usize>`, defaulting to `UnicodeWidthChar::width`. It is used in `Term::input` in place of `c.width()`.
- **P4** `pub fn drain_history(&mut self, keep: usize, f: impl FnMut(&Row<Cell>))` on `Term`. It calls `f` for each history row beyond the newest `keep`, oldest first, then drops them (`raw.shrink_lines` and `max_scroll_limit` unchanged; the implementer checks with a test that the *oldest* rows go).
- **P5** `vte/src/ansi.rs` `SyncState::default`: `buffer: Vec::new()` instead of `Vec::with_capacity(SYNC_BUFFER_SIZE)` (2 MiB per `Processor`). It still grows on use, and Kaava never uses it.

`Cargo.toml` (workspace)
```toml
[patch.crates-io]
# Kaava's patched copies (see each KAAVA-PATCHES.md); versions must match exactly.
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
    index::Line,
    term::{Config, Term, test::TermSize},
    vte::ansi::{Processor, Timeout},
};

#[derive(Default)]
struct NoSync;
impl Timeout for NoSync {
    fn set_timeout(&mut self, _: std::time::Duration) {}
    fn clear_timeout(&mut self) {}
    fn pending_timeout(&self) -> bool { false }
}

fn term(history: usize, width: Option<fn(char) -> Option<usize>>) -> Term<VoidListener> {
    let mut cfg = Config { scrolling_history: history, ..Config::default() };
    if let Some(w) = width { cfg.char_width = w; }
    Term::new(cfg, &TermSize::new(120, 30), VoidListener)
}

#[test]
fn p5_a_processor_does_not_preallocate_the_sync_buffer() {
    // Counting allocator in tests/common: the bytes live after `Processor::new()`.
    let live = common::alloc::measure(|| Processor::<NoSync>::new());
    assert!(live < 64 * 1024, "Processor::new holds {live} bytes (was 2 MiB)");
}

#[test]
fn p1_history_rows_are_allocated_in_small_steps() {
    let (mut t, mut p) = (term(2_000, None), Processor::<NoSync>::new());
    let grown = common::alloc::measure_growth(|| p.advance(&mut t, &b"x\r\n".repeat(31))); // 1 row of history
    assert!(grown < 100 * 3_000, "one history row allocated {grown} bytes (was ~2.9 MB)");
}

#[test]
fn p2_scroll_region_title_and_main_grid_are_readable() {
    let (mut t, mut p) = (term(100, None), Processor::<NoSync>::new());
    p.advance(&mut t, b"main\x1b]2;hello\x07\x1b[3;18r\x1b[?1049halt");
    assert_eq!(t.scroll_region(), Line(2)..Line(18));
    assert_eq!(t.title(), Some("hello"));
    assert_eq!(t.main_grid()[Line(0)][alacritty_terminal::index::Column(0)].c, 'm');
}

#[test]
fn p3_the_configured_width_function_decides_cell_widths() {
    fn all_narrow(_: char) -> Option<usize> { Some(1) }
    let (mut t, mut p) = (term(0, Some(all_narrow)), Processor::<NoSync>::new());
    p.advance(&mut t, "日x".as_bytes());
    assert_eq!(t.grid().cursor.point.column.0, 2, "日 must take 1 cell under the configured table");
}

#[test]
fn p4_drain_history_hands_over_the_oldest_rows_and_keeps_the_newest() {
    let (mut t, mut p) = (term(1_000, None), Processor::<NoSync>::new());
    for n in 0..100 { p.advance(&mut t, format!("line {n}\r\n").as_bytes()); }
    let mut drained = Vec::new();
    t.drain_history(40, |row| drained.push(row[alacritty_terminal::index::Column(5)].c));
    assert_eq!(t.grid().history_size(), 40);
    assert_eq!(drained.len(), 71 - 40); // 100 lines + empty last row on a 30-row screen: 71 in history
    assert_eq!(drained[0], '0', "oldest first");
}
```

(`tests/common/alloc.rs`: a counting `#[global_allocator]` for this test binary, with `measure` and `measure_growth`; a file of its own, so other test binaries are untouched.)

**Step 2:** `cargo test -p kaava-supervisor --test vendored_engine`: it fails to compile (no `char_width`, `scroll_region`, `drain_history`); with the vendored copies unpatched, `p5` and `p1` fail on their numbers.

**Step 3:** apply P1–P5. Each `KAAVA-PATCHES.md` lists every hunk, why, and how to re-apply on an update.

**Step 4:** `cargo test -p kaava-supervisor --test vendored_engine` → 5 pass. Also `cargo tree -p kaava-supervisor -i vte` shows one `vte` (the path one).

**Step 5:** commit `build(supervisor): vendor alacritty_terminal 0.26 and vte 0.15 with Kaava's patches`.

The licence: both are Apache-2.0 (vte also MIT). Keep their `LICENSE-APACHE` files, and state the modification in each `KAAVA-PATCHES.md` (Apache-2.0 §4b). The README's "Third-party" section gets one line each, as for ConPTY.

---

### Task 2: xterm.js's unicode11 width table, in Rust, held to the addon by a fixture

**Files:**
- Create: `apps/desktop/scripts/dump-widths.mjs`
- Create: `crates/kaava-supervisor/fixtures/unicode11-widths.txt` (run-length ranges, `start end width` hex per line)
- Create: `crates/kaava-supervisor/src/engine/width.rs`, `src/engine/mod.rs` (module shell)
- Test: `apps/desktop/src/widths.test.ts`, `width.rs` (inline)

`dump-widths.mjs` (run with node; it uses the app's own `@xterm/headless` dev dependency, added in this task, at exactly `6.0.0`):
```js
// Writes xterm.js 6's unicode11 widths as ranges: the supervisor's engine must use exactly these
// (a different width shifts the rest of the row in a snapshot). `node scripts/dump-widths.mjs`.
import { writeFileSync } from 'node:fs';
import { Terminal } from '@xterm/headless';
import { Unicode11Addon } from '@xterm/addon-unicode11';
const t = new Terminal({ allowProposedApi: true });
t.loadAddon(new Unicode11Addon());
t.unicode.activeVersion = '11';
const w = (cp) => t._core.unicodeService.wcwidth(cp);
let out = '# xterm.js 6.0.0 + addon-unicode11 0.9.0 wcwidth, generated by apps/desktop/scripts/dump-widths.mjs\n';
for (let cp = 0, start = 0; cp <= 0x110000; cp++) {
  if (cp === 0x110000 || w(cp) !== w(start)) {
    out += `${start.toString(16)} ${(cp - 1).toString(16)} ${w(start)}\n`;
    start = cp;
  }
}
writeFileSync(new URL('../../../crates/kaava-supervisor/fixtures/unicode11-widths.txt', import.meta.url), out);
```

**Step 1: Failing tests**
- `widths.test.ts`: the fixture equals what the installed addon produces now. An addon upgrade that changes a width fails here, and so does the Rust side below.
- `width.rs`:

```rust
#[test]
fn every_codepoint_has_xterm_js_unicode11_width() {
    let fixture = include_str!("../../fixtures/unicode11-widths.txt");
    let mut checked = 0u32;
    for line in fixture.lines().filter(|l| !l.starts_with('#')) {
        let mut f = line.split(' ');
        let (a, b, w) = (u32::from_str_radix(f.next().unwrap(), 16).unwrap(), u32::from_str_radix(f.next().unwrap(), 16).unwrap(), f.next().unwrap().parse::<usize>().unwrap());
        for cp in a..=b {
            if let Some(c) = char::from_u32(cp) {
                // Controls are never printed (the parser executes them); the engine sees only cp >= 0x20.
                if cp >= 0x20 && !(0x7f..0xa0).contains(&cp) {
                    assert_eq!(char_width(c), Some(w), "U+{cp:04X}");
                    checked += 1;
                }
            }
        }
    }
    assert!(checked > 1_000_000);
}

#[test]
fn the_cases_that_differ_from_unicode_width_follow_xterm() {
    assert_eq!(char_width('\u{1FAE0}'), Some(1)); // 🫠, Unicode 14: unicode-width says 2
    assert_eq!(char_width('\u{AD}'), Some(1));    // soft hyphen: unicode-width says 0
    assert_eq!(char_width('\u{2630}'), Some(1));  // ☰ trigram
    assert_eq!(char_width('日'), Some(2));
    assert_eq!(char_width('\u{301}'), Some(0));   // combining acute
}
```

**Step 3: Implementation.** `width.rs` holds the ranges as a sorted `static` array (generated into `width_table.rs` by a `build.rs` step that reads the fixture, so the table and fixture can't drift). `char_width(c)` binary-searches it; there is an ASCII fast path for `c < '\u{300}'`.

**Step 4:** `pnpm test widths` and `cargo test -p kaava-supervisor engine::width` → pass.

**Step 5:** commit `feat(supervisor): xterm.js unicode11 widths for the engine, checked against the addon`.

---

### Task 3: `Engine`: a session's headless terminal

**Files:**
- Create: `crates/kaava-supervisor/src/engine/mod.rs`
- Modify: `crates/kaava-supervisor/src/lib.rs` (`pub mod engine;`)
- Test: inline

```rust
//! A session's terminal state: alacritty_terminal's `Term` (vendored, `vendor/alacritty_terminal`),
//! fed every delivered byte (see `session::Session::send`). Synchronized output (`?2026`) is
//! applied at once: a headless engine draws nothing, and holding bytes back would make its state
//! (and the snapshot, and CPR) lag the stream. Kitty flags stay in `vt.rs` (WT semantics), so the
//! engine's own kitty support is off.
use alacritty_terminal::{
    event::{Event, EventListener},
    grid::Dimensions,
    term::{Config, Term, TermMode, test::TermSize},
    vte::ansi::{Processor, Timeout},
};

pub mod cold;
pub mod snapshot;
pub mod width;

/// Bytes of cells the hot history may hold (see the plan's memory strategy).
pub const HOT_BUDGET: usize = 3 * 512 * 1024;
const CELL: usize = 24;
const ROW: usize = 32;

#[derive(Default)]
struct NoSync;
impl Timeout for NoSync {
    fn set_timeout(&mut self, _: std::time::Duration) {}
    fn clear_timeout(&mut self) {}
    fn pending_timeout(&self) -> bool {
        false
    }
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
    /// ConPTY's win32-input-mode (`?9001`), which the engine ignores but a snapshot must carry.
    win32: bool,
}

/// History rows the hot part keeps at `cols` × `rows`.
pub fn hot_lines(cols: usize, rows: usize) -> usize {
    (HOT_BUDGET / (cols * CELL + ROW)).saturating_sub(rows).clamp(200, 2_000)
}

impl Engine {
    pub fn new(cols: u16, rows: u16) -> Self {
        let (c, r) = (cols.max(1) as usize, rows.max(1) as usize);
        let cfg = Config { scrolling_history: hot_lines(c, r) + 64, kitty_keyboard: false, char_width: width::char_width, ..Config::default() };
        Self { term: Term::new(cfg, &TermSize::new(c, r), Silent), parser: Processor::new(), cold: cold::Cold::default(), win32: false }
    }

    /// Applies delivered output. Rows that leave the hot history go to the cold history.
    pub fn feed(&mut self, bytes: &[u8]) {
        self.parser.advance(&mut self.term, bytes);
        let keep = hot_lines(self.term.columns(), self.term.screen_lines());
        if self.term.grid().history_size() > keep + 32 {
            let cols = self.term.columns();
            let cold = &mut self.cold;
            self.term.drain_history(keep, |row| cold.push_row(row, cols));
        }
    }

    pub fn resize(&mut self, cols: u16, rows: u16) { /* Term::resize, then set_options with the new hot_lines + 64 */ }
    pub fn set_win32(&mut self, on: bool) { self.win32 = on; }
    /// The cursor as xterm.js reports it in a CPR: 1-based row and column of the active screen,
    /// origin mode ignored, and column `cols + 1` while a wrap is pending (xterm.js's `x == cols`).
    pub fn cursor_report(&self) -> (usize, usize) { /* ... */ }
    pub fn mode(&self) -> TermMode { *self.term.mode() }
    pub fn snapshot(&self, out: &mut Vec<u8>) { snapshot::write(&self.term, &self.cold, self.win32, out) }
    /// Phase 1: a fresh engine rebuilt from a stored snapshot (G11).
    pub fn restore(cols: u16, rows: u16, snapshot: &[u8]) -> Self { let mut e = Self::new(cols, rows); e.feed(b"\x1bc"); e.feed(snapshot); e }
}
```

**Step 1: Failing tests:**
- `synchronized_output_is_applied_at_once`: `?2026h` + text, with no `?2026l`, appears in the grid.
- `an_empty_engine_holds_little_memory`: counting allocator, < 512 KiB.
- `hot_lines_shrink_as_columns_grow`: 120 → about 500, 300 → about 200, clamped.
- `history_beyond_hot_lines_moves_to_cold_in_order`: feed 3 000 numbered lines; the hot history is ≤ `hot_lines` + 32; the cold history holds the oldest, in order, with nothing lost or duplicated (cold text + hot rows = all 3 000).
- `cursor_report_matches_xterm_for_pending_wrap_and_origin_mode`: write 120 `x` on a 120-column row → `(row, 121)`; DECOM with a scroll region → absolute rows, as xterm.js reports.
- `a_resize_reflows_and_keeps_the_hot_budget`.

**Step 3:** implement. Watch out: `feed` must never panic out of `Session::send` (see Task 6).

**Step 4:** `cargo test -p kaava-supervisor engine::` → pass.

**Step 5:** commit `feat(supervisor): the session engine (alacritty_terminal, synchronized output applied at once)`.

---

### Task 4: The snapshot serializer

**Files:**
- Create: `crates/kaava-supervisor/src/engine/snapshot.rs`
- Test: inline (Rust round trips), and Task 5's harness

What it writes, in order, assuming a terminal just reset (`ESC c`, which the client writes first):
1. **The cold history:** its bytes as stored (logical lines, each ending in `SGR 0` + CRLF).
2. **When the alternate screen is up, the main grid first:** its history and screen, the main cursor via CUP, then `?1049h`. That saves the main cursor and switches screens. (P2 `main_grid`; alacritty's alternate screen has no history.)
3. **The active grid's rows, oldest history row first.** For each row:
   - Trailing default blanks are trimmed, except on a wrapped row (`WRAPLINE` on its last cell): all its columns are written, and no CRLF follows. Its text then wraps in xterm.js, which sets `isWrapped` on the next line.
   - The pen only changes when the next cell's differs: `SGR 0;…`, fg/bg as 16/256/RGB, `4:n` underline styles, `58;2` or `58;5` underline colour.
   - OSC 8 opens and closes as the URI (and `id=`) changes; a link is closed at row end.
   - A wide char's spacer is skipped, and so is a leading wide-char spacer at a row end.
   - Zero-width chars follow their base char.
   - Between rows: `SGR 0` if the pen is not default, then CRLF. The last row ends with nothing.
4. **State:**
   - the saved cursor (CUP to it, its pen, `ESC 7`);
   - DECSTBM if not the full screen;
   - G0/G1 charsets (`ESC ( 0` …) and SO/SI;
   - modes: `?1h`, `ESC =`, `?1000h` / `?1002h` / `?1003h`, `?1005h` / `?1006h`, `?1004h`, `?2004h`, `4h`, `20h`, and `?7l` last (content needs wrap on);
   - `?9001h` if set;
   - DECSCUSR **only if the app set one** (P2 `cursor_style_set`; the prototype's unconditional one changed Kaava's blinking cursor);
   - OSC 2 title.
5. **The cursor:**
   - Origin mode: `?6h`, then CUP relative to the region.
   - A pending wrap: CUP to the last column and rewrite that cell (with its pen), which leaves the wrap pending exactly as it was.
   - Then the cursor's pen (the template: what the next text gets).
   - Then `?25l` if the cursor is hidden.

No query is ever written. The size is the engine's; `Session` passes it in `attached`.

**Step 1: Failing tests:**
- `round_trip_is_idempotent`: G11, over the three fixture streams of Task 5, the torture stream's prefix with the cursor moved, and the alternate screen.
- `wrapped_rows_are_written_without_a_line_break`.
- `trailing_background_cells_are_kept`.
- `an_unset_cursor_style_writes_no_decscusr`.
- `pending_wrap_is_restored`: after the round trip, the next char wraps in both.
- `origin_mode_cursor_is_relative_to_the_region`.
- `a_link_spanning_rows_is_reopened`.
- `no_query_is_written`: scan the output with `vt::Scanner`; no `Query`.
- Size: `snapshot_of_10k_flood_lines_is_under_1_1_mb_and_builds_in_under_8_ms` (an ignored perf test, release).

**Step 3: Implementation.** Start from the research prototype (`vt-research/ws/alac/src/main.rs`, `serialize`). Its output matched xterm.js cell for cell on the claude-like and flood streams. Restructure it into `write(term, cold, win32, out)` plus `row(row, cols, pen, link, out)`; `cold` uses `row` (Task 6).

**Step 4:** `cargo test -p kaava-supervisor engine::snapshot` → pass.

**Step 5:** commit `feat(supervisor): screen snapshots as a VT stream xterm.js can draw`.

---

### Task 5: Fidelity harness: the engine's snapshot against a reference xterm.js

**Files:**
- Create: `crates/kaava-supervisor/fixtures/vt/{claude-like,flood-tail,torture}.bin`. These are captured through `SessionManager` + OpenConsole by a new ignored test `tests/capture_fixtures.rs` (`cargo test -p kaava-supervisor --test capture_fixtures -- --ignored`), which writes them. `flood-tail` is the first 2 MiB of a 10 s flood, which keeps the repo small. The torture generator is `tests/helpers/torture.rs` (a new `[[bin]]`, `kaava-test-torture`, from the research prototype).
- Create: `crates/kaava-supervisor/tests/snapshot_fixtures.rs`. It writes `fixtures/vt/*.snap` (and `*.resized-*.snap` for the resize sequences) from the engine, and fails if a committed snapshot changed without `KAAVA_UPDATE_FIXTURES=1`.
- Create: `apps/desktop/src/snapshot.fidelity.test.ts`
- Modify: `apps/desktop/package.json`: devDependency `@xterm/headless` `6.0.0`, pinned to the same release as `@xterm/xterm`.

`snapshot.fidelity.test.ts` is the research `cmp.mjs` (reference terminal fed the raw stream, fresh terminal fed `FULL_RESET` + snapshot, bottom-aligned cell compare). It also compares `isWrapped`, cursor, `term.modes`, cursor visibility, the buffer type and the title. It asserts:
- 0 differing cells for claude-like and flood-tail;
- for torture: only `k` (blink), `o` (overline) and `u2`-from-SGR-21 differences, at the counted cells; only the one known `isWrapped` row (the scroll-region case, named in the test);
- the same for the resized snapshots, cursor on the last row (G9);
- that the snapshot's cursor style is `undefined` when the stream set none.

It runs in plain `pnpm test`, using the committed fixtures, so no supervisor is needed.

**Step 1:** write the test against today's raw scrollback as the "snapshot". It must fail (a raw ring that wrapped loses modes; here, a fixture fed past a small cap). Then switch to the engine's snapshot.

**Step 4:** `cargo test -p kaava-supervisor --test snapshot_fixtures` then `pnpm test snapshot.fidelity` → pass.

**Step 5:** commit `test: engine snapshots match a reference xterm.js cell for cell`.

---

### Task 6: The engine in the session (shadow), with cold history

**Files:**
- Create: `crates/kaava-supervisor/src/engine/cold.rs`
- Modify: `crates/kaava-supervisor/src/session.rs`:
  - `Session::new(info, cols, rows, raw_cap)`;
  - `send` feeds the engine;
  - `SessionManager::resize` flushes the coalescer, then resizes the engine, then the PTY;
  - engine panics are contained.
- Modify: `crates/kaava-supervisor/src/main.rs` (`SessionManager::new` unchanged in signature; it keeps the raw cap)
- Test: `cold.rs`, `session.rs` inline, and `tests/pty_session.rs`

- **`Cold`:** a `VecDeque<u8>` of serialized rows, plus a `VecDeque<u32>` of logical-line lengths.
  - `push_row` serializes with `snapshot::row` and closes a logical line at a non-wrapped row.
  - It evicts whole logical lines from the front past `COLD_CAP` (1 MiB) or `COLD_LINES` (10 000).
  - `write_to(out)` copies it.
- **Feeding at delivery.** `Session::send` calls `self.engine.feed(&chunk)` before `self.scrollback.push`, under the `sessions` lock, as the kitty scanner does. A snapshot taken under the same lock is then exactly the stream up to `delivered`. (Task 7 makes `Session::deliver` feed segment by segment around query marks; from then on `send` must not feed twice. One `feed_upto` helper owns it.)
- **Panics.** Every engine call goes through `catch_unwind(AssertUnwindSafe(…))`. A panic marks the session's engine broken: it is logged once in `supervisor.log`, the session falls back to raw replays, and nothing else changes. A panic under the `sessions` lock would otherwise poison the mutex and take every session down.
- **Resize order.** The client resizes xterm.js before it sends `resize`, so the output in flight is parsed at the new size there. The engine does the same: it flushes the held batch, then resizes, then resizes the PTY.

**Step 1: Failing tests:**
- `the_engine_sees_every_delivered_byte_once`: random chunking, coalescing and kitty splits; the engine grid equals an engine fed the concatenated stream.
- `a_panicking_engine_falls_back_to_raw_replays`: test hook `Engine::poison_for_test`.
- `resize_reaches_the_engine_after_held_output`.
- `cold_history_keeps_whole_logical_lines_and_its_caps`.
- `pty_session::a_long_session_stays_within_its_memory_budget`: ignored, release. 20 000 flood lines, counting allocator; engine + cold + raw ≤ 4 MiB (G4).

**Step 4:** `cargo test -p kaava-supervisor` (all) → pass. Run the echo bench (Task 12's method) for G1 now, before anything reads the engine. This is the shadow gate.

**Step 5:** commit `feat(supervisor): every session keeps a headless terminal (shadow: not yet sent)`.

---

### Task 7: CPR, DSR 5 and DECRQM from engine state (vt.rs)

**Files:**
- Modify: `crates/kaava-supervisor/src/vt.rs` (`Query::CursorPosition { private }`, `Query::Status`, `VtEvent::Win32Input(bool)`; the reply function takes the engine)
- Modify: `crates/kaava-supervisor/src/session.rs` (`deliver` feeds the engine up to each mark before computing its reply)
- Create: `apps/desktop/scripts/dump-replies.mjs` → `crates/kaava-supervisor/fixtures/xterm-replies.json`
- Create: `crates/kaava-supervisor/tests/helpers/cpr.rs` (`[[bin]] kaava-test-cpr`: prints `ESC[6n` every 2 s, reads the reply from its console input, logs the delay; used by hands-on check ★32 and by an e2e test here)
- Test: `vt.rs`, `session.rs` (inline), `apps/desktop/src/replies.test.ts`, `tests/server_e2e.rs` (`a_hidden_tabs_cpr_is_answered_within_100_ms` with `kaava-test-cpr`, paused)

- **The scanner** reports these, and `CSI ? 9001 h/l` as `Win32Input` (Session passes it to `Engine::set_win32`):
  - `CSI 6 n` → `CursorPosition { private: false }`;
  - `CSI ? 6 n` → `CursorPosition { private: true }`;
  - `CSI 5 n` → `Status`.
- **Replies:** `ESC[{r};{c}R` / `ESC[?{r};{c}R` from `Engine::cursor_report`, `ESC[0n`. DECRQM is answered from the engine's modes for every mode xterm.js 6's `requestMode` knows, and "0, not recognized" otherwise.
- **The format is xterm.js's.** `dump-replies.mjs` feeds a list of query streams to `@xterm/headless` and records its `onData` replies: CPR after pending wrap, under DECOM with a region, on the alternate screen, after a resize, and DECRQM for each mode set and reset. The Rust test asserts `vt::reply` gives the same bytes.
- **`Session::deliver` order:** marks are walked in stream order. For each, the engine is fed `chunk[prev..at]` before the reply is computed, so a CPR gets the cursor *at its point in the stream*. What follows the last mark is fed at the end, so every byte is fed exactly once. A chunk with no ESC (the fast path) is fed whole.
- **Policy unchanged:** exactly one reply; the client answers what it receives live, the supervisor answers what reaches no live client.

**Step 1: Failing tests:**
- `a_detached_sessions_cpr_is_answered_with_the_cursor_at_that_point`: feed `abc ESC[6n def ESC[6n` in one chunk, with no subscriber; owed replies `ESC[1;4R ESC[1;8R`.
- `a_cpr_in_output_a_live_client_receives_is_left_to_it`.
- `a_cpr_split_across_chunks_is_answered_once`.
- `replies_match_xterm_js` (fixture).
- `win32_input_mode_is_tracked_for_the_snapshot`.
- Mutation-check: feed the engine after the reply, not before; that must fail the first test.

**Step 4:** `cargo test -p kaava-supervisor vt:: session::`, `pnpm test replies` → pass.

**Step 5:** commit `feat(supervisor): answer CPR, DSR and DECRQM from the engine while no client sees the output`.

---

### Task 8: Protocol: `FEATURE_SNAPSHOT` and `attached.cols` / `rows`

**Files:**
- Modify: `crates/kaava-ipc/src/messages.rs`, `crates/kaava-ipc/fixtures/server_msgs.json`, `crates/kaava-ipc/tests/{contract.rs,server_contract.rs}`
- Modify: `crates/kaava-supervisor/src/server.rs` (`features`)
- Modify: `apps/desktop/src/protocol.ts`, `apps/desktop/src/protocol.test.ts`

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
        /// The size the snapshot that follows was taken at (only with FEATURE_SNAPSHOT, and only
        /// without `catch_up`): size the terminal to it, write the frame, then fit.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cols: Option<u16>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rows: Option<u16>,
    },
```

`protocol.ts` mirrors it: `cols?: number; rows?: number`, validated as u16 (`isU16`), both or neither. Its rules list gains the `snapshot` rule (the text from "Protocol" above).

**Step 1: Failing tests:**
- The fixtures: `welcome` lists `["focus", "kitty", "pause", "snapshot"]`; `attached_snapshot` has `cols` 120 and `rows` 30; `attached_no_size`.
- `protocol.test.ts` rejects: `cols` 65536, only one of the two, and `cols` with `catch_up`.
- `server.rs` `features` lists `snapshot` (also under the inbox conhost: the engine needs no console host).

**Step 4:** `cargo test -p kaava-ipc`, `cargo test -p kaava-supervisor server::`, `pnpm test protocol` → pass.

**Step 5:** commit `feat(ipc): snapshot feature, and attached's snapshot size`.

---

### Task 9: Snapshots for full replays; the catch-up rule; a 512 KiB raw ring

**Files:**
- Modify: `crates/kaava-supervisor/src/session.rs` (`open_lane`, `Attachment::screen`, `CATCH_UP_MAX`)
- Modify: `crates/kaava-supervisor/src/backlog.rs` (`open_at` takes the size, and passes it into `Attached`)
- Modify: `crates/kaava-supervisor/src/main.rs` (`RAW_RING = 512 * 1024`, was `SCROLLBACK_CAP` 4 MiB)
- Test: `session.rs` inline, `tests/server_e2e.rs`

```rust
/// A catch-up larger than this is sent as a snapshot instead: a snapshot of 10 000 lines parses in
/// about 10 ms in xterm.js, 256 KiB of raw output in about 3 ms, 4 MiB in 36-45 ms.
pub const CATCH_UP_MAX: u64 = 256 * 1024;

    fn open_lane(&self, s: &mut Session, backlog: &Arc<Backlog>, from: Option<u64>) -> Arc<Lane> {
        // ...
        match from {
            Some(from) if s.info.alive && from >= s.ring_start() && from <= end && end - from <= CATCH_UP_MAX => {
                /* catch-up, as today */
            }
            _ => match s.screen_frame() {
                // `Some((frame, cols, rows))` unless the engine is broken (Task 6): then the raw replay.
                Some((frame, cols, rows)) => backlog.open_at(&lane, info, kitty, frame, end, None, Some((cols, rows))),
                None => backlog.open_at(&lane, info, kitty, Self::replay_frame(s), end, None, None),
            },
        }
    }
```

`Attached` carries `cols` / `rows` only on connections whose supervisor lists `snapshot` (always, for this supervisor). An exited session gets a snapshot too: its last screen, then `Exited`.

**Step 1: Failing tests:**
- `attach_sends_a_snapshot_that_rebuilds_the_modes_after_the_ring_wrapped`: e2e. `?2004h ?25l ?1004h`, then 2 MiB of output; attach; the frame holds the modes and the last screen.
- `a_resume_within_catch_up_max_is_a_catch_up`.
- `a_resume_past_catch_up_max_is_a_snapshot`.
- `a_resume_past_the_ring_is_a_snapshot`: replaces `a_tab_resumed_after_its_scrollback_wrapped_is_replayed_whole`.
- `pausing_and_resuming_a_streaming_tab_loses_and_repeats_nothing`: unchanged. It still holds with catch-ups, and with resumes past `CATCH_UP_MAX` it compares the rebuilt screen through an `Engine` instead of bytes.
- `a_resync_sends_a_snapshot`.
- `restoring_full_tabs_to_a_slow_client_overruns_no_replay`: unchanged, but replays are now ≤ 1.1 MB each.
- Every query policy test still passes: a snapshot has no queries, and owed replies are unchanged.

**Step 4:** `cargo test --workspace` → pass.

**Step 5:** commit `feat(supervisor): full replays are screen snapshots; large catch-ups too; 512 KiB raw ring`.

---

### Task 10: Client: draw a snapshot at its size, then fit

**Files:**
- Modify: `apps/desktop/src/session.ts` (`TermSink.resize`, `onAttached(info, kitty, catchUp, size?)`), `session.test.ts`
- Modify: `apps/desktop/src/main.ts` (the `attached` case; `onCaughtUp` fits and sends the size), `main.test.ts`
- Modify: `apps/desktop/src/resize.ts` (`ResizeSender.markSent`), `resize.test.ts`

In `SessionView.onAttached`, a plain `attached` with a size:

```ts
if (!catchUp) this.term.reset();
if (size) this.term.write('', () => this.term.resize(size.cols, size.rows)); // after the reset, before the frame
```

`main.ts`:
- on `attached` with a size: `tab.resize.markSent(cols, rows)` (the PTY is at that size), with no immediate `sendNow`;
- `onCaughtUp`: `tab.fit.fit()` for the active tab (a hidden tab fits when shown, as now), then `resize.sendNow` if the fitted size differs;
- without a size (older supervisor): as today.

`FULL_RESET`'s comment no longer describes lost modes; it now says what the snapshot restores.

**Step 1: Failing tests:**
- `session.test.ts`:
  - `a_snapshot_is_drawn_at_its_size_after_the_reset`: the resize lands between reset and frame, checked through a recording `TermSink`;
  - `a_catch_up_never_resizes`.
- `main.test.ts`, with the real `main.ts` in jsdom and a fake WebSocket:
  - `after_a_snapshot_the_tab_is_fitted_and_its_size_sent_once`;
  - `an_older_supervisor_still_gets_its_size_at_attach`;
  - `a_hidden_restored_tab_is_fitted_when_shown`.
- Mutation-check: resize before the reset; and fitting before the parse.

**Step 4:** `pnpm test`, `pnpm typecheck` → pass.

**Step 5:** commit `feat(desktop): draw snapshots at the size they were taken, then fit`.

---

### Task 11: After a resize, the engine is authoritative (open decision 2; default per the user's choice)

**The research result:** when there is content below the cursor, xterm.js and the engine reflow differently. Rows shift, and so does the cursor row. A live tab that is resized then shows xterm.js's version, and the next snapshot (a tab switch, a reattach) shows the engine's.

**Option A (planned):** once a resize has settled, the supervisor resyncs the visible tab with a snapshot at the new size. It does this in `Conn::handle(Resize)`: after `manager.resize`, it re-opens the live lane with a snapshot, exactly like a resync. The snapshot is queued before any output the app writes after the resize, so OpenConsole's post-resize CPR reaches the client after the snapshot and is answered with the engine's cursor. ConPTY, the engine and xterm.js then agree.

Costs of option A:
- A reset of the visible terminal per settled resize (the client debounces at 75 ms): 2–12 ms to parse.
- The selection is lost.
- A view scrolled up into history jumps to the bottom.

It is gated:
- by `FEATURE_SNAPSHOT`;
- by a supervisor constant `RESYNC_ON_RESIZE`;
- to resizes whose reflow could differ: the cursor is not on the last non-blank row. In the common case (cursor at the bottom) nothing is sent, since the two agree (G9).

**Step 1: Failing tests:**
- `a_resize_with_content_below_the_cursor_resyncs_the_tab_with_a_snapshot`.
- `a_resize_with_the_cursor_on_the_last_row_sends_nothing`.
- `the_post_resize_cpr_is_answered_after_the_snapshot`: e2e under OpenConsole. Resize, then app output, then the CPR order.

**Step 5:** commit `feat(supervisor): resync a resized tab when its reflow could differ from the engine's`.

(Option B, porting xterm.js's `Buffer.resize` / `BufferReflow` into the vendored engine so they agree by construction, is bigger, ~600 lines. It is left to the user: open decision 2.)

---

### Task 12: Measure every gate; benchmarks and the numbers in this plan

**Files:**
- Modify: `crates/kaava-supervisor/src/bin/kaava-echo-bench.rs`:
  - `--fill-lines N`: each spawned session first writes N flood lines, then its load;
  - the `switch` scenario reports the snapshot frame size.
- Create: `crates/kaava-supervisor/tests/engine_perf.rs` (ignored; release):
  - `engine_throughput`: G2, on the Task 5 fixtures repeated to 200 MiB;
  - `snapshot_build_time`: G6;
  - `memory_per_session`: G4, with a counting allocator.
- Modify: `docs/plans/2026-11-23-headless-vt.md`: an "As built" section with every gate's number, before/after.

Method, as in Phase 0 Task 12:
- release binaries copied out of the scratch target;
- a scratch `KAAVA_STATE_DIR` per run;
- `perf-sample.ps1 -App kaava -StateDir <dir> -Seconds 15` during `--hold-secs 25`;
- two rounds each;
- "before" is HEAD at the start of this plan.

The runs:
- **G1, G3:** `--scenario flood`, then `idle`.
- **G5:** `--scenario agents --fill-lines 10000`.
- **G7:** with the UI, real WebView2 over CDP, the `kaava:switch` measure as in Phase 0. Cases: a claude-like tab filled to 10 000 lines and restored hidden, first show; a quiet tab with 4 MiB of output; the tab flooding at 3.7 MiB/s; a tab hidden 10 s (catch-up). Run it on a build with its own app identifier (as the Phase 0 pause measurement did), so the user's Kaava keeps running.

**Commit:** `perf: headless VT gates measured`.

---

### Task 13: Docs, and the hands-on checks

**Files:**
- Modify: `docs/plans/2026-11-22-phase0-terminal-spike.md`:
  - the header's accepted limitation: closed, pointing here;
  - Task 13 row 22's text;
  - Phase 0 Task 7's query policy ("CPR waits for a client") → answered.
- Modify: `docs/spikes/2026-11-22-terminal-spike-results.md`: new rows (below) once run by the user.
- Modify: `README.md` "Third-party": the vendored crates.

**Hands-on checks** (Task 13 style; ★ = gate). The user runs these on the new debug build, built with the scratch target dir, then `pnpm tauri build --debug --no-bundle` as in Phase 0:

| # | Check | How |
|---|-------|-----|
| ★29 | Modes after a wrapped reattach (replaces row 22) | Fill a Claude tab past 4 MiB of output (a long session, or `kaava-loadgen flood 2` in it before starting Claude), kill the UI, relaunch: multi-line paste is one bracketed paste, the cursor is as Claude left it (hidden or shown), focus in/out still reaches Claude. Same after `Stop-Process -Name kaava-desktop` with the tab hidden |
| ★30 | Snapshot fidelity by eye | Side by side with WT on the same Claude session state: the welcome box, colours, `✓ ✗ 日本語 🚀 ─│┌┐`, an OSC 8 link (Ctrl+click works after a reattach), the title |
| ★31 | Tab show speed | Restore 9 tabs, one with 10 000 lines of history and one flooding: every first show feels instant; `kaava:switch` ≤ 50 ms (G7) |
| ★32 | CPR while hidden | In a shell tab, hide it, and in another tab run something that makes the hidden tab's program ask for the cursor (`kaava-test-cpr`, a new helper that prints `ESC[6n` every 2 s and logs the reply time): every reply < 100 ms while hidden, and none is typed into the shell when the tab is shown |
| 33 | Resize during output | Drag-resize hard while Claude streams, then switch away and back: no lasting corruption; after Task 11, the tab looks the same before and after the switch |
| 34 | Scrollback depth after reattach | A tab with 10 000+ lines: after a UI restart, scroll to the top; about 10 000 lines are there (cold + hot), in order, with colours |
| 35 | Wide window | Maximize on the widest monitor, fill history, check `perf-sample.ps1`'s supervisor private bytes stays within G5 |
| 36 | Alternate screen | Run a full-screen program (e.g. `edit` or `vim` if installed), hide the tab, restart the UI: the program's screen is back; quit it: the shell's screen and history are back |
| 37 | Engine failure fallback | (Dev build only) `KAAVA_ENGINE_FAIL=1` makes the engine panic on its next feed: the session keeps streaming, a reattach falls back to the raw replay, `supervisor.log` says so once |

Commit: `docs: headless VT in the supervisor: limitation closed, hands-on checks`.

---

## Risks

1. **Reflow divergence.** It is measured, and only occurs with content below the cursor. Task 11 option A hides it at the cost of a reset per settled resize; option B removes it at the cost of a port. Until then, a resized tab can look different after a switch.
2. **Maintaining the alacritty fork.** Five patches, each with a test (Task 1). An update means re-applying them per `KAAVA-PATCHES.md` and rerunning Tasks 2 and 5; the fidelity harness catches regressions. Zed carries the same kind of fork.
3. **The width table drifts from xterm.js.** An xterm.js or unicode11 upgrade that changes a width fails `widths.test.ts` and the Rust fixture test. Moving the UI to `@xterm/addon-unicode-graphemes` would need grapheme clustering in the engine, which alacritty lacks (libghostty-vt has it). That would reopen the engine choice.
4. **Lock hold time.** The engine parses under the `sessions` lock, about 0.3 ms per 64 KiB batch at 200 MiB/s, and a snapshot is built under it (≤ 2 ms, G6). That is small next to the existing per-batch work. If G3 regresses, move the engine into a per-session lock: delivery order is already serialized per session.
5. **A panic in the engine** under the lock would poison it and end every session. Contained by `catch_unwind` with a raw-replay fallback (Task 6, check 37).
6. **Attributes alacritty does not store:** blink, overline, and SGR 21 as double underline. Lost in snapshots only (the live stream still draws them). Claude Code uses none of them. Fixable by more patch bits, if wanted.
7. **The `isWrapped` model difference** when a scroll region separates a wrapped pair of rows. This is cosmetic: that line reflows as two later.
8. **Palette changes (OSC 4/10/11/12 sets) and the title stack** are not in the snapshot. Claude Code queries OSC 11 and sets none; add them if a tool needs them.
9. **An old UI with a new supervisor** draws snapshots at its own size (downgrade only).
10. **Memory with very wide or many windows.** Hot rows scale with the budget, not the width (`hot_lines`). The cold ring is capped in bytes, so long lines mean fewer lines of history. G5 is measured at 120 columns, and check 35 covers a wide window.
11. **libghostty-vt as a later swap.** Its API is stable (1.x semver, ABI checked), but the Windows story (GNU-ABI prebuilt, `rust-lld`, Zig 0.17) and the binding's youth are why it is not chosen today. The `engine/` boundary keeps the swap to one module, plus a third-party binary entry like ConPTY's.

---

## Open decisions for the user

1. **Engine: alacritty_terminal (recommended) or libghostty-vt.**
   - libghostty-vt has measured advantages: 1.5–2× the parse speed, a third of the memory per line, a complete VT formatter with no code of ours, a binary snapshot and scrollback compression.
   - Its costs: a 2-week-old Zig/C library in the process every session depends on, a GNU-ABI static library (the supervisor would link with `rust-lld`, or the build would need Zig 0.17), a one-person Rust binding (or our own FFI over its C API), and a vendored binary with a recorded SHA-256, like ConPTY.
2. **Resize divergence:**
   - option A, a snapshot resync after a resize that could reflow differently (planned: Task 11; resets the visible terminal, loses the selection and the scroll position);
   - option B, port xterm.js's reflow into the engine (exact, bigger);
   - or accept it.
3. **Memory split:** `HOT_BUDGET` 1.5 MiB (≈ 500 reflowing lines at 120 columns) and `COLD_CAP` 1 MiB (≈ 12 000 lines). More hot lines means more history that reflows inside the engine, at 2.9 KB per line. Compressing cold history is held in reserve.
4. **The raw ring** shrinks to 512 KiB, since it now serves only catch-ups ≤ 256 KiB. Is that agreed, or should a larger raw ring be kept as a fallback for a broken engine (Task 6)?
5. **`@xterm/headless` 6.0.0 as a dev dependency** (MIT, the same project and release as `@xterm/xterm`), for the fidelity harness and the width and reply fixtures. The alternative is jsdom with the real xterm.js (`src/testing/dom-terminal.ts`), which works, but is slower.
