# Kaava roadmap (agreed 2026-11-23)

Order agreed with the user. **R** marks a research step that must finish before the build step it feeds. Each phase keeps the same gates: speed, native parity with Windows Terminal, and tests that fail when the behaviour is broken.

## 1. Wrap up the headless terminal engine (in progress)
- Full review of the engine work. This includes challenging every `snapshot::unwritable` reason.
- Final measurements (plan Task 12):
  - against Windows Terminal: G1 CPU, memory with 20 tabs, G7 tab-show time;
  - against VS Code, once the user's VS Code sessions are free.
- Hands-on checks with the user (★29–★37 in the plan). Rebuild the user's Kaava first, which ends its live tabs, so ask before doing it.
- Results doc, and the pass/fail decision for Phase 0 · Experiment 1.
- Upstream reports, each posted only with the user's OK:
  - xterm.js `Utf8ToUtf32` drops characters split after `E2 80`;
  - xterm.js overwrites its own newest rows when a full buffer is narrowed;
  - vte drops a character after a UTF-8 sequence split between calls.
- Tag a stable protocol version. This unblocks kaava-native M1.
- **R: platform optimization.** Researched on 2026-11-24 in `docs/research/2026-11-24-platform-optimization.md`, which has the ranked build list.
  - Passthrough mode no longer exists in ConPTY 1.25.
  - The big win is Kaava creating its own pseudoconsole with large overlapped pipes, as WT 1.25 does.
  - xterm.js has already fixed the UTF-8 split on master (6.1), and vte has a fix PR open (#174), so neither needs a report from us.
  - **Built on 2026-11-24: the low-risk ranks 1, 2, 3, 6 and 7** (the endpoint keeper's change notification, WebView2 minimized, the supervisor's LTO profile, autofill and tracking prevention off, no cursor blink when Windows turns it off). The research doc has an "As built" note with the measured numbers for each. Left: ranks 4–5 (Kaava's own pseudoconsole and WT's ConPTY flags), and the blink rate.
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
- **Kaava look:**
  - a design system: tokens for colour, type, spacing, radius and motion, in dark and light;
  - the S01 Project Control Terminal layout built around the live terminal;
  - a screenshot-vs-mockup comparison view (the user's mockup-tracking idea).
- **R: repo safety on Windows.** Topics: git worktrees, file locks (Defender, indexers), long paths, CRLF/autocrlf behaviour, and what Kaava must never do to a repo.
- **Project switching benchmark and repo-safety checks.**

## 3. Phase 1: Kaava as an everyday tool
- **R: persistence and privacy.** Topics:
  - How Windows Terminal persists and restores buffers. Match it for parity.
  - SQLite (WAL, crash safety) for session and layout state.
  - The persisted snapshot format and its size limits.
  - **Terminal output can contain secrets.** Decide what is kept on disk, for how long, whether it is encrypted at rest (DPAPI), and how the user clears it.
- **R: Claude Code sessions.** Topics:
  - where transcripts live and their format;
  - `--resume`, `--continue`, `--session-id` and `--fork-session`;
  - how compaction shows up;
  - how to link a tab to its conversation **read-only**, with no flags and no config changes, to keep parity.
- **Persistence:** sessions, engine snapshots and layout survive a supervisor restart and a reboot.
- **Session recovery (user priority):**
  - one-click Resume of the exact Claude conversation with its screen;
  - a recovery brief when resume isn't possible: transcript tail, git diff and branch, last output.
- **R: project model.** How Paradev/Superset, VS Code workspaces and Zed model projects, worktrees and tasks. Keep it light, then design binders.
- **Project binders, tabs and splits, layout restore.**

## Alongside, low priority
- **kaava-native** (separate private repo): M1 is one live tab from the supervisor in a GPUI window, built against the tagged protocol.
