# R: what Claude Code tells the terminal (research, 2026-11-24)

This is Task 3 of `docs/plans/2026-11-24-kaava-look.md`. "Done" and "needs you" for a session that does not exit have to come from what Claude Code writes to its terminal, because Kaava installs no hooks, changes no settings and passes no flags (blueprint 1.2). This note records what Claude Code 2.1.330 actually writes in Kaava's sessions, and gives the rule Task 13 (the supervisor's `signals` stream) and Task 4 (the status model) should build on.

- **Recorded here** with the user's OK (plan Q3): 5 real Claude Code turns on the user's account, in two new scratch folders under the session scratchpad. `claude` ran exactly as the user runs it: their settings, no flags, no env changes beyond the `WT_SESSION` variant below. The recordings are committed in `crates/kaava-supervisor/tests/fixtures/claude-signals/` (see its README). Private content was redacted at the same byte length.
- **Not done:** the plan's "once in Windows Terminal itself, watched by eye" step. Windows Terminal was not launched; it is a check for the next hands-on round (section 6). No downloads, installs or posts. The user's own Kaava, `%LOCALAPPDATA%\Kaava` and Claude config were not touched.

## Answers

1. **Working is in the title.** While a turn runs, Claude Code sets the title (OSC 0) to `◐ <topic>` / `◑ <topic>`, the glyph alternating about every 0.96 s. When the turn ends, the title becomes `✳ <topic>` within 20 ms of the "esc to interrupt" line going away. The title separated working from not-working in every sample of every recording (section 4).
2. **"Needs you" is not in any standard sequence.** No OSC 9;4 progress, no BEL, no OSC 9 / 777 / 99 notification was written in any recording, in Kaava's environment or with `WT_SESSION` set. While Claude Code waits on a permission or a question the title is `✳ <topic>`, the same as idle.
3. **"Needs you" is in the cursor mode.** While Claude Code waits on the user (folder trust, a permission, an `AskUserQuestion`), the cursor stays hidden (DECTCEM `?25` reset) for the whole wait. At the idle prompt and while working it stays shown. Claude Code toggles `?25` around every frame it draws (about 270 pairs in 2.5 minutes), so only the settled state counts: "hidden, with no `?25h` after it, for 300 ms". This separated waiting from idle in every sample (section 4). It is a mode, not screen text, so the plan's last-resort screen marker is not needed.
4. **Setting `WT_SESSION` changes nothing the detector reads** (same titles, same cursor behaviour, still no OSC 9;4 or bell). It does change how Claude Code draws: synchronized output and Unicode glyphs. That is a parity question for the user (section 5), not a signals question.

## 1. Method

**Recorder** (throwaway, in the scratchpad, not committed): a small binary on Kaava's own crates. It builds the session exactly as the supervisor does, `programs::spawn_spec(Program::Claude, cwd, 120, 30)`: the user's fresh environment, `claude.exe` resolved through the npm shim, the bundled OpenConsole, and `TERM_PROGRAM=kaava`, `COLORTERM=truecolor` from `pty.rs`. It runs the session in a `SessionManager` and polls `SessionManager::raw_scrollback` every 10 ms, writing the new bytes and a timestamp. Input came from a control file and went through `send_input` (an arrow, `1`, Enter, `ESC m`, `ESC [O`, Ctrl+C as `0x03`).

**No client was attached**, so the supervisor answered Claude Code's terminal queries itself, with exactly xterm.js's replies (`vt.rs`). That is what a hidden tab gets. A shown tab differs only in who answers: its xterm.js gives the same replies. Claude Code asks, at start: XTVERSION (`CSI > 0 q`, unanswered, as in xterm.js), kitty flags (`CSI ? u`), `OSC 7501 ; ?` (unanswered), DA1 and CPR.

**Analysis:** each recording was replayed through the session engine (`kaava_supervisor::engine`, the code behind `kaava-engine-dump`) chunk by chunk as recorded. The title, the cursor mode, the screen buffer and the bottom 12 rows were read after every chunk. Each 100 ms was labelled by hand from the screens (working, idle, waiting), leaving 0.5 s around each change unscored, and every candidate rule was scored against the labels.

**Versions and settings:** Claude Code 2.1.330 (native `claude.exe`), Opus 5.5 at high effort, Windows 11 26200, bundled OpenConsole 1.25.261109001. The user's Claude settings that matter here (read, not changed): `tui: fullscreen` (the alternate-screen renderer), no `preferredNotifChannel` (so "auto"), the default permission mode "auto" (switched to manual in-session with alt+m, as a user would, to get permission prompts), a status line command, and two Stop hooks.

**Turns spent: 5.** P1 "What is 2+2?", P2 "Create a file hello.txt containing the word hi", P3 "Use the AskUserQuestion tool…", one accidental turn (`/exit` mangled by Git Bash's path conversion into `C:/Program Files/Git/exit` and sent; Claude answered in 3 s), and P5 "Run `ping -n 15 127.0.0.1`…" with `WT_SESSION` set. A third session (no turns) tested focus reports at the idle prompt.

**Side effects on the user's machine,** all ordinary Claude Code use: two folders marked trusted in `~/.claude.json`, three transcripts under `~/.claude/projects/` for the scratch folders, and a remote-control link shown in each session (the user has `remoteControlAtStartup`).

## 2. What Claude Code writes

| Signal | Seen? | Detail |
|---|---|---|
| **OSC 0 title** | yes, the main signal | `claude` at launch; `✳ Claude Code` at the first prompt; `◐`/`◑` + topic while working, alternating every ~0.96 s (one OSC a second per working session); `✳` + topic when not working; `OSC 0 ;` (empty) on exit. The topic is a summary of the first prompt ("Basic arithmetic question", "Ping 127.0.0.1 last line") and did not change with later prompts. OSC 2 is never used. |
| **OSC 9;4 progress** | never | The code turns it on only for ConEmu, Ghostty ≥ 1.2 and iTerm2 ≥ 3.6.6, and explicitly off when `WT_SESSION` is set. So Windows Terminal gets none either. |
| **BEL, OSC 9 / 777 / 99** | never | With `preferredNotifChannel` unset ("auto"), Claude Code notifies only on iTerm2 (OSC 9), kitty (OSC 99), Ghostty (OSC 777) and Apple Terminal (bell); anywhere else the channel is "no method available". A user who sets `preferredNotifChannel` to `terminal_bell` would get a BEL in Kaava and WT alike (not tried: it is the user's config). |
| **`?25` cursor** | yes | Hidden for the whole of every wait on the user; shown at the idle prompt and while working, apart from the per-frame `?25l … ?25h` pairs. |
| **`?1049` alternate screen** | yes | Entered when the TUI starts (after the trust dialog, which is drawn on the normal screen), left on exit. Constant during the session, so not a state signal. |
| **`?1004` focus, `?2004` paste, mouse `1000/1002/1003/1006`, kitty `CSI > 5 u`** | yes, noise | Set at start, cleared on exit. Claude Code also re-asserts them after every input byte it reads (focus reports included), so a mode write is not a signal. Focus out (`ESC [O`) and back in at the idle prompt changed nothing on screen and left the cursor shown. |
| **`?2026` synchronized output** | only with `WT_SESSION` | 304 frames in the WT-variant recording, none in Kaava's environment (section 5). |
| **OSC 8 hyperlinks** | yes | The trust dialog's "Security guide" and the remote-control link. Not a signal. |
| **OSC 7501 ; ?** | queried once at start | An undocumented "program status" query. If a terminal answers it, Claude Code switches from the title to status records that include a "blocked" state. Kaava, like xterm.js and WT, does not answer it (section 5). |
| **Screen text** | yes | Working: "esc to interrupt" in the footer and the spinner line. Permission: "Do you want to create hello.txt?" / "Do you want to proceed?", "Esc to cancel · Tab to amend". Question: "Enter to select · ↑/↓ to navigate · Esc to cancel". Trust dialog: "Enter to confirm · Esc to cancel", **at the top of the screen**. Ctrl+C once: "Press Ctrl-C again to exit" for about 0.8 s. |

## 3. Scenario × signal

Times are seconds from launch, from `kaava-env-turns` (Kaava's environment) unless marked WT (`wt-env-long-turn`, with `WT_SESSION` and `WT_PROFILE_ID` set). "—" means nothing of that kind was written.

| Scenario | OSC 0 title | OSC 9;4 | BEL / OSC 9 / 777 / 99 | Modes | Screen (bottom rows) |
|---|---|---|---|---|---|
| **1. Start, sit at the prompt** | `claude` (0.4), then `✳ Claude Code` at the prompt (57.9) | — | — | alt screen, mouse, focus, paste set; cursor shown at the prompt from 57.9 | `> Try "…"` prompt box, footer "⏵⏵ auto mode on" |
| 1a. First run in a new folder: trust dialog | `claude` | — | — | normal screen; **cursor hidden** 1.8 → 57.2 (WT: 0.4 → 24.6) | dialog at the **top** rows; bottom rows empty |
| **2. Short turn that finishes** (P1, 5.6 s) | `◐`/`◑` from 0.1 s after Enter (79.9 → 85.4), then `✳ Basic arithmetic question` (85.45) | — | — | cursor shown throughout | "esc to interrupt" until 85.47; then "✻ Worked for 5s · done" |
| **3. Permission, then answered** (P2 Write; WT: P5 shell) | `◑`/`◐` 116.1 → 119.8; `✳` while waiting (119.8 → 140.0); `◐`/`◑` again after the answer; `✳` at 143.2 (WT: `✳` 51.7 → 71.3) | — | — | **cursor hidden** 119.8 → 140.0 (WT: 51.7 → 71.3), shown again on the answer | "Do you want to create hello.txt?", "Esc to cancel · Tab to amend"; prompt box gone |
| **4. A question** (P3 AskUserQuestion) | `◑`/`◐` 158.1 → 162.4; `✳` while waiting (162.4 → 182.6) | — | — | **cursor hidden** 162.4 → 182.6 | "Enter to select · ↑/↓ to navigate · Esc to cancel" |
| **5. Long turn, tab hidden** (WT P5, 20 s of ping after the permission; no client attached) | `◑`/`◐` 71.3 → 91.2, 21 changes; `✳` at 91.24 | — | — | cursor shown throughout | "esc to interrupt", "(ctrl+b to run in background)" |
| **6a. `/exit`** | `OSC 0 ;` (empty) | — | — | mouse, focus, paste off; `?1049l`; then exit code 0 | normal screen: "Resume this session with: claude --resume …" |
| **6b. Ctrl+C twice** (WT) | `✳` unchanged until exit, then empty | — | — | cursor shown; same teardown, exit 0 | "Press Ctrl-C again to exit" for ~0.8 s after the first press. Presses 1.4 s apart did not exit; 0.66 s apart did. |
| Focus out / in at the prompt (`kaava-env-focus`) | unchanged `✳ Claude Code` | — | — | modes re-asserted, cursor shown | unchanged |

The `WT_SESSION` variant showed the same title glyphs, the same cursor behaviour in scenarios 1a and 3, and still no OSC 9;4, BEL or notification.

## 4. The decision rule, and its precision

**Recommended (in this order):**

1. **Working:** the title starts with a spinner glyph and a space: anything but `✳` (seen: `◐` U+25D0, `◑` U+25D1).
2. **Needs you:** otherwise, if the cursor is hidden (DECTCEM reset, no `?25h` since).
3. **Idle** (and **Done**, when the previous state was Working): otherwise.
4. A state counts only after it has held for **300 ms** with no contrary chunk. This absorbs the per-frame `?25l … ?25h` pairs and the moment at the end of a turn when the title has flipped to `✳` but the permission prompt is not drawn yet. Without the hold, the end of a turn that asks for permission would show a false "Done" for a few milliseconds.
5. Before the first title (`claude` or empty), only "needs you" (the trust dialog) or "starting" applies. On `exited`, the supervisor's exit event wins, as today.

This is rule 1 of the plan's order (standard sequences: OSC 0 and DECTCEM) and needs no screen text (rule 3 of the plan is not needed).

**Per-sample agreement with the hand labels** (every 100 ms, 0.5 s left unscored around each labelled change):

| Rule | `kaava-env-turns` (2 329 samples) | `wt-env-long-turn` (1 453 samples) | "Needs you" precision | False "needs you" while working |
|---|---|---|---|---|
| **title + cursor (recommended)** | 2 329 / 2 329 | 1 453 / 1 453 | 930 / 930 and 418 / 418; recall the same | **0** |
| title alone | 1 399 / 2 329 | 1 035 / 1 453 | never says "needs you": every waiting sample (930, 418) reads as idle | 0 |
| screen phrases, bottom 12 rows ("esc to interrupt"; "Esc to cancel", "Enter to select", "Enter to confirm") | 1 784 / 2 329 | 1 221 / 1 453 | 385 / 385 and 186 / 186, but recall 41 % and 44 %: the trust dialog is drawn at the top | 0 |

The title alone was right on every working sample (188 / 188 and 236 / 236) and never said "working" when it wasn't.

**Per event**, simulating the rule with the 300 ms hold on the recorded chunks: 8 of 8 working episodes, 5 of 5 "done" (P1, P2, P3, the accidental turn, P5), 5 of 5 "needs you" (two trust dialogs, two permissions, one question), **no other state change**. `kaava-env-focus` (focus out and in at the prompt) produced none. Each change is reported 300 ms after it happens.

**Where it can be wrong** (not covered by these recordings):
- **The renderer.** Every recording ran under the user's `tui: fullscreen`. Claude Code's default inline renderer may manage the cursor differently. Kaava is for this user first, but check the cursor rule under the default renderer before relying on it for anyone else; the screen phrases are the fallback for "needs you".
- **Pickers the user opens** (`/model`, `/resume`, `/config`) probably hide the cursor too. They would read as "needs you" on a tab the user is already looking at. The status model's "acknowledged on visit" rule (DESIGN §7a) covers it.
- **`CLAUDE_CODE_DISABLE_TERMINAL_TITLE`** turns the title off. A user who sets it loses "working"; treat the session as unknown rather than idle.
- **Not exercised:** subagents, background tasks (ctrl+b), plan-mode approval, auto mode's own prompts, API errors and rate limits, compaction, a turn interrupted with Esc. "Failed" still comes only from the exit code.
- **One Claude Code version.** The glyphs and the cursor behaviour are implementation details and can change with any release. The fixtures make that visible: rerun the detector's tests on a new recording after a Claude Code update.

**For Task 13** (the `signals` stream): the supervisor's engine already holds the title and the cursor mode, so the stream needs no screen reading. Send the *settled* values: the title when it changes, coalesced (it changes once a second per working session, which K5 and K8 should see), and the cursor's visibility after the 300 ms hold, not every `?25` (a pair for every frame Claude Code draws). Keep OSC 9;4 and BEL in the stream as the plan says, for other programs and for a user who sets `preferredNotifChannel`; Claude Code itself sends neither here.

## 5. Parity questions for the user (not done)

1. **`WT_SESSION` in Kaava's sessions?** With `WT_SESSION` set, Claude Code draws differently. It uses synchronized output (DEC 2026) for every frame, so a terminal shows each frame whole. It also uses Unicode glyphs: `❯` for the prompt and the selected option, where Kaava's sessions get `>` and `[ ]`. In Windows Terminal the user sees the `❯` version. Kaava does not set `WT_SESSION` today (`docs/plans/2026-11-22-phase0-terminal-spike.md`: "does not fake `WT_SESSION`"). The variable also switches off other Claude Code code paths keyed on Windows Terminal, which were not reviewed. Options:
   - (a) leave as is (honest, but not WT's look);
   - (b) set `WT_SESSION` (WT's look, but every tool then believes it is in Windows Terminal);
   - (c) answer XTVERSION, so Claude Code probes DEC 2026 by DECRQM and gets an honest answer. It asks XTVERSION today and gets no reply, as from xterm.js; with a reply it would identify the terminal by name. This changes the supervisor's "exactly xterm.js's replies" rule, and would not bring the Unicode glyphs.

   The signals are the same either way.
2. **OSC 7501 program status?** Claude Code asks `OSC 7501 ; ?` at start. A terminal that replies gets explicit status records, with a "blocked" state, instead of the title. That would be the most direct "needs you" signal. It is undocumented, and WT does not answer it. Worth a look only if the title-and-cursor rule breaks in a later Claude Code. Not recommended now.
3. **Notification channel:** if the user wants a bell from Claude Code in Kaava and WT alike, setting `preferredNotifChannel` to `terminal_bell` in their own Claude config gives a BEL that the `signals` stream already carries. This is their choice; Kaava does not need it.

## 6. For the next hands-on round (Windows Terminal, by eye)

Run one short turn and one permission prompt in a Windows Terminal tab and watch:
- the tab title: `◐`/`◑ <topic>` while working, `✳ <topic>` when done and while waiting;
- the taskbar button: no progress (expected, since Claude Code turns progress off under `WT_SESSION`);
- no bell or flash at the end of a turn or at the permission prompt;
- the `❯` glyphs, to compare with Kaava's `>` (question 1 above).

## 7. The recordings

`crates/kaava-supervisor/tests/fixtures/claude-signals/` (the README there lists each file, its scenarios, offsets to cut at, and the redactions):
- `kaava-env-turns.bin` (41 KB): scenarios 1, 1a, 2, 3, 4, 6a in Kaava's environment;
- `wt-env-long-turn.bin` (37 KB): scenarios 1, 1a, 3, 5, 6b with `WT_SESSION` / `WT_PROFILE_ID`;
- `kaava-env-focus.bin` (3 KB): the idle prompt with focus out and in, then `/exit`.

Each has a `.times.tsv` (when each chunk arrived), a `.marks.tsv` (what was typed, when) and, for the first two, the hand labels the precision above was scored against (`.labels.tsv`). Every prefix listed in the README replays through `kaava-engine-dump <file> 120 30` to the screen this note describes.
