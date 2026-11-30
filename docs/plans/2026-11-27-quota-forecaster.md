# Quota and limit forecaster: research and implementation plan

> **For Claude:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task by task.

**Goal:** a live usage meter for each agent and for the whole workspace, and a forecast such as "at this pace you'll hit your 5-hour limit at about 15:20, before it resets at 16:40". It warns in time and suggests which agents to interrupt, hold or turn down. It is one of the user's agreed standout features (2026-11-25), and it fills the status bar's "usage" slot (DESIGN §2), which the Spy plan deferred ("needs its own honest-source look").

**The user's condition:** research the honest data sources first, read-only. If the limit numbers aren't available locally, say so, and design around token-rate estimates, clearly labelled as estimates. Part 1 does that research; Part 2 is the design that follows from it.

The documents this builds on:
- `docs/plans/2026-11-26-agent-spy-status-bar.md` ("the Spy plan"): the tailer (Task 2) and its prefilter; the Spy's watch (Task 4); the filtered watcher (Task 9); the status bar (Task 12); D3 (no live clocks); A1's plugin-noise stand-in.
- `docs/plans/2026-11-26-master-controller.md` ("the controller plan"): the send primitive and MC2 (M1.1), for "Lower effort…"; MC9 (show native config as text with **Copy**, never write it); the user's model preference (Opus at different effort levels, not Haiku).
- `docs/plans/2026-11-27-collision-radar.md` ("the radar plan"): Interrupt and Hold (its Task 6, `FEATURE_INTERRUPT`).
- `docs/research/2026-11-25-claude-sessions.md` (**C**): §3 (record types; `cost-state` and `api-request*` skipped so far; `isApiErrorMessage`), §5 (the episodic-memory plugin's SDK sessions write transcripts into the same project folders).
- The user's notes: the plugin-cost incident (13 test prompts led to about 1 190 background Opus sessions on 2026-11-24, all of them on the user's quota); open-source/Pro ("usage and cost history across providers" as a Pro idea; never proxy model access); budgets (K7 per plan, lazy chunks); priorities.

**The hard rules:**
- Kaava never edits Claude's config, never adds a flag or an environment variable to a Claude tab, never reads Claude's network traffic, and never proxies it.
- Kaava reads transcripts read-only (the Spy plan's A5 rules: open, read, close; share flags; no handle kept).
- **Honest only.** Every number on screen says where it came from: **"from Claude Code"** for Anthropic's own figures, **"est."** for Kaava's arithmetic. No percentage is shown that Anthropic didn't compute, unless the user set the ceiling it is a percentage of. No ticking countdowns (the Spy plan's D3): a forecast names a clock time.

---

## Part 1: Research (2026-11-25, read-only, no Claude run)

A web survey of the official docs, the changelog and the best-known third-party tools. Pages accessed 2026-11-25. The official doc pages show no last-updated date, and the changelog's entries carry versions, not dates; where a date is known, it is in brackets. **Documented** means Anthropic's docs say it; **third-party** means others observed it; **inferred** is this plan's conclusion.

### 1.1 What each source gives

| Source | Token counts | Limit numbers (5 h, 7 day) | Can Kaava read it within its rules? |
|---|---|---|---|
| **Status line stdin JSON** ([statusline](https://code.claude.com/docs/en/statusline)) | per session: `context_window.total_input_tokens`, `.total_output_tokens`, `.current_usage.{input_tokens, output_tokens, cache_creation_input_tokens, cache_read_input_tokens}`, `.used_percentage`, `.context_window_size`; `cost.total_cost_usd`, durations, lines added/removed | **yes, documented:** `rate_limits.five_hour.{used_percentage, resets_at}` and `rate_limits.seven_day.{used_percentage, resets_at}`, 0–100, `resets_at` in Unix epoch seconds. "Only present for claude.ai Pro, Max, and Ultra subscribers … and only after the first API response in the session. Each window … may be independently absent, and Claude Code drops a window once its `resets_at` time passes." Also `spend_limit` behind a Claude apps gateway (v2.1.251+) | **only if the user opts in.** The status line is a command the user configures in `~/.claude/settings.json` (`statusLine`). Kaava never writes that file. The user can add Kaava's small status-line command themselves (§2.3). Added in **v2.1.80** ("Added `rate_limits` field to statusline scripts"); a third-party changelog digest dates that release [2026-03-19] ([digest](https://pricci1.github.io/cc-docs-changelog/posts/2026-03-19-232457.html); the line wasn't read in the changelog itself). Third-party reports of the field missing on some versions and plans: [claude-code#40094](https://github.com/anthropics/claude-code/issues/40094) |
| **`/usage`, `/status`, `/cost`** ([costs](https://code.claude.com/docs/en/costs); [Pro/Max help](https://support.claude.com/en/articles/11145838-use-claude-code-with-your-pro-or-max-plan)) | per session, on screen | subscribers: "plan usage bars", from a server "usage endpoint" (it can be rate limited: "Showing last-known usage", up to 60 minutes old) | **no:** shown in the terminal only, with no machine-readable output. Scraping the screen, or typing `/usage` into an agent, is out (fragile, and it types into the user's session) |
| **Transcripts** `~/.claude/projects/<folder>/<session>.jsonl` and `<session>/subagents/*.jsonl` ([.claude directory](https://code.claude.com/docs/en/claude-directory): documented as the transcript, kept `cleanupPeriodDays`, 30 by default; the format is internal) | each `assistant` record's `message.usage`: `input_tokens`, `output_tokens`, `cache_creation_input_tokens`, `cache_read_input_tokens`, and `message.model`. The Agent SDK's [cost tracking](https://code.claude.com/docs/en/agent-sdk/cost-tracking) documents these fields, and warns that **a step's `output_tokens` is a placeholder from `message_start`**, so **output counts summed from transcripts are probably low (inferred)** | **none.** No limit or reset field. A limit that was hit shows as an API-error assistant message (`isApiErrorMessage`, C§3), whose text is not a documented format | **yes,** read-only, as the Spy already does. These are Kaava's always-available source, and the basis of every estimate |
| **OpenTelemetry** ([monitoring](https://code.claude.com/docs/en/monitoring-usage)) | `claude_code.token.usage` (input, output, cacheRead, cacheCreation), `claude_code.cost.usage`; `api_request` and `api_error` events | **none** (a 429 shows only as `api_error.status_code`) | **no:** it needs telemetry environment variables at launch, which Kaava never adds. And it gives nothing that transcripts don't |
| **Hooks** ([hooks](https://code.claude.com/docs/en/hooks)) | narrow (`SessionStart` on resume: `context_tokens`) | **signals, not numbers:** `StopFailure` with `error: rate_limit`; `Notification` matchers `quota_auto_resume_fired`, `_stale`, `_disabled` | **no:** every hook is a settings edit (RS N7). Listed so the user knows they exist |
| **`anthropic-ratelimit-unified-*` response headers** | — | third-party: 5 h and 7 day utilization, reset and status headers observed on subscription traffic ([claude-code#12829](https://github.com/anthropics/claude-code/issues/12829), [#55333](https://github.com/anthropics/claude-code/issues/55333)). **Not in the official [rate limits](https://platform.claude.com/docs/en/api/rate-limits) page,** which lists only `anthropic-ratelimit-{requests,tokens,input-tokens,output-tokens}-*` | **never:** Kaava would have to sit between Claude and Anthropic. That is proxying, which the user ruled out |
| **`claude -p --output-format stream-json`'s `rate_limit_event`** (third-party, undocumented) | — | status, `resetsAt`, utilization | **no:** headless runs only; Kaava runs the interactive CLI |
| **`~/.claude/stats-cache.json`** ([.claude directory](https://code.claude.com/docs/en/claude-directory): "Aggregated token and cost counts shown by `/usage`") | aggregates, format undocumented | none | not used: undocumented format, and nothing transcripts lack |
| **Third-party tools:** [ccusage](https://ccusage.com/guide/blocks-reports), [Claude-Code-Usage-Monitor](https://github.com/Maciek-roboblog/Claude-Code-Usage-Monitor) | read transcripts | **estimates:** ccusage starts a 5-hour block at the first message "rounded down to the hour", and its default limit is "the largest completed block" in your own history. The Monitor uses fixed presets (Pro 19k, Max5 88k, Max20 220k tokens) or a P90 of the last 8 days, and **prefers the status line's `rate_limits` when available** | the approach, not the code: Kaava's estimate mode is in the same family, and says so |

**How the limits work, from the help centre:**
- "Pro and Max plans have a five-hour session limit and a weekly limit" (Ultra: weekly only) ([Pro/Max help](https://support.claude.com/en/articles/11145838-use-claude-code-with-your-pro-or-max-plan)).
- The session "starts with your first message to Claude and lasts for 5 hours" ([Max plan usage](https://support.claude.com/en/articles/11014257-about-claude-s-max-plan-usage)).
- **Limits are shared between Claude and Claude Code**, so claude.ai on the web, the desktop app and the phone all count.
- Weekly limits were announced [2025-07-28] and took effect [2025-08-28] ([TechCrunch](https://techcrunch.com/2025/07/28/anthropic-unveils-new-rate-limits-to-curb-claude-code-power-users/)).
- **The token budgets behind the limits are not published.**

### 1.2 What follows

1. **The limit numbers are available locally only through the status line,** and only to someone who configured one. Kaava may not configure it, so **exact limits are an opt-in the user turns on themselves** (§2.3). With it, the meter shows Anthropic's own `used_percentage` and `resets_at`: account-wide, including use outside Kaava and outside this PC.
2. **Without the opt-in, Kaava has token counts only** (transcripts), and:
   - **It doesn't know the ceiling.** The budgets are not published, and they vary by plan and model.
   - **It doesn't know the window's start for certain.** The help centre says "your first message", which may have been sent from claude.ai.
   - **It sees only this PC's Claude Code.** Web, desktop and phone use is invisible to it.
   - **Its output counts may be low** (the SDK's placeholder warning).

   So the estimate mode shows **tokens and pace, labelled "est."**, and forecasts a limit only against a ceiling it can stand behind: one the user entered, or one learned from a limit that was actually hit here (§2.4). Otherwise it says why it can't forecast.
3. **Background use is real use.** The user's episodic-memory plugin runs Agent SDK sessions whose transcripts land in the same project folders (C§5). On 2026-11-24 they used 0.88 M input, 0.12 M output, 12.8 M cache-read and 2.0 M cache-creation tokens in about 20 minutes. The forecaster counts every transcript on this PC, and shows what isn't a Kaava tab as **"Other Claude Code activity on this PC"**, so the user can see it.

---

## Part 2: Design

### 2.1 Decisions (provisional; each is a question at the end)

- **QF1. Two modes, always labelled.**
  - **Exact** (from Claude Code), when Kaava's status-line command has reported within the window. It shows `used_percentage` and `resets_at` for 5 h and 7 days, and per session `context_window.used_percentage` and `cost.total_cost_usd` (labelled "Claude Code's estimate at API prices").
  - **Estimate**, always available: tokens per window and pace, from transcripts.

  When both exist, the estimate's token pace is still used to say which agent burns fastest. Anthropic's number is the window's level; Kaava's split of it across agents is labelled "est.".
- **QF2. Count every transcript on this PC, attributed.** Every `assistant` record's `message.usage` in `~/.claude/projects/**` (the subagents' files included), **deduplicated by message id** (Claude Code writes one record per content block of a message, each with the same `message.id` and usage: third-party practice, which Task 1 confirms from the fixtures' structure). Each record is attributed to:
  - a **Kaava tab** (a linked session, or its subagents);
  - **another terminal** (a session in a pid file that isn't Kaava's child);
  - **background** (SDK sessions: `entrypoint` `sdk-*` or no entrypoint, as C§5 tells the plugin's apart).
- **QF3. The 5-hour window, estimated.** It starts at the first usage record after the previous window's end, across all of this PC's transcripts, and lasts 5 hours. It isn't rounded (ccusage rounds down to the hour; the help centre says "starts with your first message"). It is labelled "window est. 12:14–17:14". In Exact mode, `resets_at` replaces it (a start = `resets_at` − 5 h).
- **QF4. Weighting.** Limits depend on the model (the help centre) and the weights aren't published. The estimate uses **API-price-equivalent cost** as its common unit: a pinned, dated price table per model, from Anthropic's pricing page, with cache reads and writes priced as listed. It is labelled "≈ $ at API prices, est." and used **only to compare agents and pace**, never as a bill. A model missing from the table falls back to raw tokens and says so. In Exact mode, the per-model weights can be fitted from the window's percentage steps (Task 4), which makes the split better without claiming more.
- **QF5. A forecast needs a level and a ceiling.**
  - **Exact:** the level is `used_percentage` (out of 100). The pace is the slope of its samples over the last 15 minutes (at least 3 samples spanning ≥ 5 minutes), smoothed by the token pace in the same span.
  - **Estimate:** the level is the window's cost-equivalent, and the ceiling is one of:
    - **user-entered** ("my 5-hour limit is about $X or N tokens");
    - **learned:** the level at which a limit was actually hit here before (an `isApiErrorMessage` limit record, Task 1), and only if no other device's use is known in that window. Each learned ceiling is shown with its date and "learned from a limit hit on 2026-11-20".

    **No ceiling, no forecast:** the meter says "Can't forecast without your limit: turn on exact limits, or enter yours".
  - **The forecast** gives the clock time of the hit ("about 15:20"), with a range from the 5-minute and 15-minute paces ("15:05–15:40"), and whether it comes before the reset. It is recomputed when new usage arrives, never on a timer. With no new usage for 10 minutes it shows "pace: idle" and no hit time.
- **QF6. Warnings, calm.**
  - A projected hit before the reset and **within 60 minutes**: the status-bar meter turns to the attention colour, with no motion and no toast.
  - **Within 20 minutes,** or at **90 % used** (Exact): one toast per window ("At this pace you'll hit your 5-hour limit at about 15:20 · Show agents"), folded into the bell after 8 s as Done is.
  - A limit that **has been hit** (an API-error limit record in any linked session, or `used_percentage` ≥ 100): a Needs-you-style line on that session's card ("Limit reached · resets 16:40", when the reset is known).
  - None steals focus. The thresholds are settings.
- **QF7. Suggestions, never actions.** While a warning is up, the detail popover lists Working agents by their share of the last 15 minutes' pace, with three actions each:
  - **Interrupt** (the radar plan's Esc, confirmed);
  - **Hold** (no more messages from Kaava);
  - **Lower effort…**, which opens the composer to that one agent with `/effort low` in the field, visible and editable, under MC2. It follows the user's preference for Opus at different effort levels; Kaava never suggests a cheaper model unless asked.

  It also lists **Other Claude Code activity on this PC** with its share, because a plugin can be the biggest burner. Kaava never acts on its own (question 4).
- **QF8. No content stored.** Usage numbers aren't content. Kaava stores per-hour buckets (session, model, the four token counts, cost-equivalent) and per-file read offsets in `state.db`, plain under P2 (ids, numbers, paths). 8 days kept, for the weekly view. The status-line command writes only a whitelist of numeric fields (§2.3).

### 2.2 Where it shows

```
status bar:  ⎇ main · ✓ in sync · 3 changed · Tests 877 ✓ │ 5h 62% · resets 16:40 · hit ~15:20 ▲ │ Layout ▾
                                                            ^ Exact (from Claude Code)
             … │ 5h ≈ $18.40 est. · 22 k tok/min · window 12:14–17:14 │ …        ← Estimate, no ceiling
```

- **The status bar** (main bundle): one segment. Exact: "5h 62% · resets 16:40", plus "hit ~15:20" when a hit is projected before the reset. Estimate: "5h ≈ $18.40 est. · 22 k tok/min". The attention colour per QF6. Fixed width, truncating; the bar never changes height (the Spy plan's Task 12 rule).
- **The rail cards** gain one quiet line for agent tabs: "≈ 310 k tok this window · 12 k/min est." (Exact adds "context 78%"). It is updated with the card's batched updates (K5), never ticking.
- **The detail popover** (lazy chunk), from the segment:

```
┌ Usage · this PC ───────────────────────────────────────────────── ✕ ┐
│ 5-hour window   62 % used · resets 16:40          from Claude Code  │
│ Weekly          41 % used · resets Mon 09:00      from Claude Code  │
│ Pace            ▲ hit about 15:20 (15:05–15:40), before the reset   │
│─────────────────────────────────────────────────────────────────────│
│ Last 15 min, by agent (est.)                                        │
│ ③ S03 Tests     48 %   Working   [Interrupt] [Hold] [Lower effort…] │
│ ① S01 Lead      31 %   Working   [Interrupt] [Hold] [Lower effort…] │
│ ② S02 Lint       0 %   Idle                                         │
│ Other Claude Code activity on this PC  21 %  (background sessions)  │
│─────────────────────────────────────────────────────────────────────│
│ Counts only what this PC's Claude Code wrote; claude.ai and other   │
│ devices share your limit.            Exact limits: on · [Turn off…] │
└─────────────────────────────────────────────────────────────────────┘
```

- The words at the bottom change with the mode, and so do the "Exact limits" actions (`Turn on…` opens §2.3's sheet). The percentages in the agent list are shares of measured usage, which are real counts.

### 2.3 Exact limits: the opt-in status-line command

Kaava ships a tiny program, `kaava-statusline.exe`, and a sheet in Customize → Usage that shows the user the exact lines to add to their own Claude settings, with **Copy**, as the controller plan's MC9 shows native config. Kaava never writes the file.

- **What the user adds** (`~/.claude/settings.json`, their own edit; the docs say Windows runs status-line commands through Git Bash or PowerShell, with forward slashes in the path):
  - no existing status line: `"statusLine": { "type": "command", "command": "C:/…/Kaava/kaava-statusline.exe" }`;
  - an existing one, under Git Bash (which Claude uses on Windows when it is installed): `"command": "C:/…/Kaava/kaava-statusline.exe --tee | <their command>"`. The shim copies stdin to stdout byte for byte, and no extra shell starts.
  - an existing one, under PowerShell (no Git Bash): `"command": "C:/…/Kaava/kaava-statusline.exe --then <their command>"`, because PowerShell 5.1 re-encodes text piped between programs. The shim runs their command itself, with the same stdin.
  - Kaava fills in their current command for them to copy: it **reads** `statusLine.command` from their settings, read-only, to show it.
- **What it does, each time Claude runs it:**
  1. Reads the JSON from stdin.
  2. Writes **only** `session_id`, `model.id`, `rate_limits.*` (the percentages, `resets_at`, the spend-limit fields), `context_window.used_percentage`, `context_window.context_window_size`, `context_window.current_usage.*` (numbers) and `cost.total_cost_usd`, plus the time. It writes them to `%LOCALAPPDATA%\Kaava\usage\statusline\<session_id>.json`, through a temporary file and a rename. Nothing else: not the `cwd`, `transcript_path`, `workspace`, PR or git fields.
  3. With `--tee`, copies stdin to stdout unchanged for their command in the pipe. With `--then`, runs their command with the same stdin and passes its stdout and exit code through unchanged. Either way their status line looks exactly as before.
  4. With neither, prints nothing. Claude then shows an empty custom status line, which also hides some footer hints ("`? for shortcuts`"; the statusline doc). That is a visible change the user chooses by turning this on, and the sheet says so.
- **It never makes a network call and never reads anything else.** It is a small Rust binary with no dependencies beyond `serde_json` (already in the workspace), built in the release profile, signed with the app.
- **Its cost is Claude's process tree, paid per status-line update** (Claude debounces them at 300 ms). Gate U8 measures it, and the sheet says what it costs.
- **The supervisor** watches that folder (`dir_watch.rs`, as for `sessions/`), reads a changed file (open, read, close), and keeps the latest sample per window, as a series for the slope. A file for a session that ended is deleted by Kaava after 24 h. These are Kaava's own files.
- **Stale or absent:** with no sample in the current window (no Claude session has had a response since the window began, or the field is missing on this plan or version), the meter falls back to the estimate and says "exact limits: no data yet in this window".

### 2.4 The usage reader

- **Live, for linked sessions:** the Spy's tailer gains `"usage"` in its prefilter. An `assistant` line is then parsed into a usage-only struct: `message.id`, `requestId`, `message.model`, `message.usage`, `timestamp`, `isSidechain`, `isApiErrorMessage`, with everything else skipped by serde (`IgnoredAny`). No extra reads: the tailer already reads those bytes.
- **Everything else on this PC** (other terminals, background SDK sessions):
  - **one recursive `ReadDirectoryChangesW` watch** on `~/.claude/projects` (the Spy plan's `fs_watch.rs`, which names the file);
  - a changed `.jsonl` is tailed from its stored offset with the same prefilter, coalesced to one read per file per 2 s;
  - the plugin's churn (a new file a second) costs one tail read per file per 2 s, which A1's noise stand-in measures.
- **First scan** (at start, or after a gap):
  - only files whose write time falls in the last 8 days;
  - from the stored offset, or for a new file from its start (usage lines only);
  - on a below-normal thread, newest files first, so the current window is right within seconds, and the rest of the week fills in after.
- **Dedupe:** by `message.id` (plus `requestId` when present), per file and across a session's files (the main file and its subagents), with a bounded recent-id set per session (the last 4 096).
- **Buckets:** per (hour, session, model, attribution): `input`, `output`, `cache_create`, `cache_read`, `cost_eq`. They are written to `state.db` by the persistence thread, at most once a minute while usage flows, and stored with the file offsets in the same transaction, so a crash never double-counts.
- **A limit hit:** an `isApiErrorMessage` record whose shape matches the limit pattern Task 1 records (structure and a fixed marker, never the user's content) marks the window as "limit hit at <time>", with the level then. That is the learned ceiling of QF5.

### 2.5 The model (pure)

Inputs: buckets and live records (the estimate), status-line samples (Exact), the sessions' states, settings (ceilings, thresholds). Outputs: per window `{ source, level, ceiling?, resets_at?, start_est, pace_5m, pace_15m, forecast?: { at, from, to, before_reset }, warn: none | soon | imminent | hit }`, per session `{ tokens_window, cost_eq_window, pace_15m, share_15m, context_pct?, cost_usd_cc? }` and `other: { …, kinds }`. It is recomputed only when an input changes, at most twice a second.

---

## 3. Gates (U1–U12)

Measured in Task 0 (the baseline: the Spy plan's head) and again in Task 8; medians of 4 rounds, bins alternated. The synthetic transcripts copy the real record shapes (from Task 1's fixtures), with made-up values.

| # | Gate | Budget | How |
|---|---|---|---|
| U1 | **CPU, whole app,** the Spy plan's `spy` case with usage records on every assistant line, plus the plugin-noise stand-in (a new `agent-<hex>.jsonl` a second, each with 5 usage lines) and 2 "other terminal" transcripts | supervisor ≤ baseline **+ 0.2** points; UI ≤ **+ 0.05** | `ui-perf.ps1 -Case usage -Rounds 4` (new case) |
| U2 | **Idle costs nothing** | 60 s with no transcript growing: **0** usage reads, **0** model runs, **0** timers; UI 0 frames (K2); the status-line folder's watch wakes only on a write | the reader's counters; `idlewake` |
| U3 | **First scan** | 8 days of synthetic history, **2 GB** in 3 000 files: the current window right within **5 s**; the whole week within **60 s**, at below-normal priority, using ≤ 1 core; echo stays within G3 during it; a relaunch with the offsets stored reads ≤ **1 MB** | `usage_bench` (new); `kaava-echo-bench --scenario flood` during a scan |
| U4 | **Correct counts** | over the fixtures and a synthetic 10 000-message set with every message split over 1–4 records: totals **equal** the hand-made expected totals (0 double counts, 0 lost); a torn last line never counted; a crash between the bucket write and the offset write impossible (one transaction) | unit tests; a kill test (Phase 1's E5 pattern) |
| U5 | **Exact is passed through unchanged** | the status-line `used_percentage` and `resets_at` shown are the last sample's values, exactly; a window past its `resets_at` is dropped as the docs say | unit and e2e tests with the shim fed recorded-shape JSON |
| U6 | **Honest labels** | every number on screen carries "from Claude Code" or "est." (a render test over every state); **0** forecasts without a level and ceiling; **0** percentages of an unknown ceiling; no countdown and no timer in the UI (a fake-timer test) | UI tests |
| U7 | **Latency** | a usage line written → the meter changed p95 ≤ **2 s** (2 s coalescing for other files; ≤ 1 s for linked sessions through the Spy's tail); a status-line sample written → the meter p95 ≤ **1 s** | e2e with a UI mark; harness cases: `usagelag` (usage lines), `statuslag` (status-line samples through the bin's `kaava-statusline.exe`) |
| U8 | **The status-line command's cost** | wall time p95 ≤ **15 ms**, CPU ≤ **5 ms** a run (100 runs, Defender on, as installed); `--tee`'s stdout byte-identical to its stdin; with `--then`, the user's output and exit code byte-identical to running their command alone, and its stdin identical | `statusline_bench`; a differential test with a stand-in command |
| U9 | **Read-only and in nobody's way** | Claude's folder tree (names, sizes, write times) unchanged by the reader; no handle on a Claude file held longer than one read; the fake Claude's renames, moves and deletes during a scan: 0 failures (the Spy's A5); Kaava reads `settings.json` only to show the snippet, never writes it (a write-call grep over the module: S5s extended) | `usage_readonly.rs`; `harness.py static` |
| U10 | **Privacy** | a marker string in prompts, replies, tool inputs, `cwd` and `transcript_path`: **0** occurrences in `state.db`, `-wal`, `supervisor.log` and the status-line files (UTF-8 and UTF-16LE); the status-line files hold only the whitelist's keys (a schema test) | `state_privacy.rs` extended; the shim's tests |
| U11 | **Memory and disk** | supervisor private bytes + ≤ **8 MiB** with 3 000 tracked files; buckets for 8 days ≤ **2 MiB**; status-line files ≤ 2 KB each, removed 24 h after their session ends | `kaava-echo-bench --scenario agents`; the store's counters |
| U12 | **UI weight** | main bundle **+ ≤ 1.2 KB** gzip JS, **+ ≤ 0.5 KB** CSS (the segment and the card line); lazy chunk `usage` (the popover and the opt-in sheet) ≤ **6 KB**, measured alone; K6, K11 | `vite build` sizes |

**First figures, 2026-11-27** (the Phase 1 plan, "The harness's new gates"; 2 rounds on a PC that was not quiet: first figures, not verdicts): **U1** (`usage` against `spy`, 4 rounds in one series): supervisor **+0.66** (**FAIL**), UI +0.04 (PASS; uiCdp +0.18). **U7** (`usagelag`): a linked tab's line p95 718 ms (PASS); another terminal's p95 2 015 ms (**FAIL** by 15 ms: the 2 s coalescing, then the 1 s send pacing).

**Fixed since** (branch `sup-gates`, `c5e8ec5`; the Phase 1 plan, "The supervisor's gates"): **U1** supervisor **+0.07** (4 rounds; the usage thread 0.26 → 0.19 % of a core: the model's events kept between runs and priced once, the Spy's batches joining a run already held, no wake each); **U7** another terminal's p95 **509** ms (one read per file per 2 s, a quiet file's 100 ms after its change).

**Measured 2026-11-28 (quiet round)** (main `bf1b317`, bin `perftest-bf1b317`; conditions as in the Spy plan's Task 13, "Measured 2026-11-28 (quiet round)"; 4 rounds, `usage` and `spy` in one series on the head; `usagelag` 4 runs of 5 probes each):

| # | Case | Budget | Measured | Verdict |
|---|---|---|---|---|
| U1 supervisor | `usage` against `spy` | ≤ +0.2 | 4.17 (4.13-4.32) against 3.60 (3.38-4.29): **+0.57**. The named round: 3.98 against 3.46 (+0.52) | **FAIL** |
| U1 UI | the same | ≤ +0.05 | 5.60 (4.91-6.24) against 4.75 (4.42-4.99): **+0.85**; uiCdp 5.42 against 4.91 (+0.51) | **FAIL** |
| U2 | `idlewake`, 60 s with no transcript growing | 0 reads, 0 runs | the `usage` and `fs-watch-usage` threads 0; the statusline watch 0 | **PASS** (the supervisor half; its counters are the test hook's) |
| U7 | `usagelag`, 20 probes each | linked p95 ≤ 1 s; other files p95 ≤ 2 s | linked median 111, p95 **182** ms; another terminal's median 266, p95 **409** ms | **PASS**, both (the status-line half: not built) |
| U12 | `pnpm k7` | `Usage` ≤ 6 KB | **5.44** | **PASS** |

- **U1, likely cause:**
  - **The supervisor:** two threads. In the named round, `usage` is at 0.21 % of a core. `claude-spy` is at 0.75, against 0.34 under `spy`: the Spy reads the same transcripts, whose assistant lines now carry usage records, and the plugin-noise files carry 5 usage lines each. The c5e8ec5 fix took the model runs down; reading the usage lines is what remains.
  - **The page:** the once-a-second `usage` message (1.6 KiB a second) and the meter it redraws. In the trace, the renderer's main thread is 21.3 ms a second against 18.4 under `spy`, with paint 0.6 → 1.2 and layout 0.8 → 1.2 ms a second.
  - Trace: `perf-trace-cpu\run-usage-perftest-bf1b317-r1.trace.json`.
- **Not measured:** U3-U6 and U8-U11 (their benches and tests).

**Fixed since, 2026-11-28 (branch `worktree-agent-ac8921a7b9f1507dc`; U1 fixed, awaiting re-measure):**
- **The page:** each `usage` made a new view, so the status-bar segment and the rail redrew once a second, whatever they said. Now `state/usage.ts` `view` keeps the old view, its segment and its cards' map while their words are the same. A redraw comes only when the words shown change ("$18.40" to "$18.41", "22 k" to "23 k"). There is still no timer. Test: `usage.test.ts`, "draws the meter and the cards again only when their words change".
- **The supervisor:** the Spy parsed each call's line twice, once for its events and once for its usage (every assistant line carries usage). It now parses the line once and takes the usage from that parse (`usage::record::from_value`; test `a_parsed_lines_usage_is_its_own_parse`). The usage thread's own work is unchanged: it already runs on a change only, at most once a second. Its 1 s send pace is what U7's linked-tab latency needs.

**Measured 2026-11-29 (overnight round)** (main `8c98829`, bin `perftest-8c98829`; the conditions, noise record and folders are in the Spy plan's Task 13, "Measured 2026-11-29 (overnight round)"; `usage` and `spy` in one series of 4 rounds, `perftest-bf1b317` alternated with the head, the head's tools for both; `statuslag` 4 runs of 5 probes):

| # | Case | Budget | Measured (head) | Verdict |
|---|---|---|---|---|
| U1 supervisor | `usage` against `spy` | ≤ +0.2 | 3.61 (3.09-4.36) against 3.87 (3.74-4.47): **−0.26** | **PASS** |
| U1 UI | the same | ≤ +0.05 | 5.45 (5.30-6.00) against 5.54 (3.80-6.57): **−0.09**; uiCdp 5.90 against 5.92 (−0.02) | **PASS** |
| U2 | `idlewake`, 60 s, no transcript growing (1 round) | 0 reads, 0 runs | the `usage` and `fs-watch-usage` threads **0**; the statusline watch 0 | **PASS** (the supervisor half) |
| U7 linked / other | `usagelag` (1 run of 5 probes each) | p95 ≤ 1 s / ≤ 2 s | linked median 110, the most **236** ms; another terminal's median 223, the most **323** ms (`bf1b317`: 187 and 477) | **PASS**, both |
| U7 status line | `statuslag`, 20 probes: the bin's `kaava-statusline.exe` run as Claude Code would, to the meter's words changed | p95 ≤ 1 s | median **29** ms, p95 **281** ms (4 of 20 at 275-283 ms, the rest 25-57) | **PASS** |

- **U1, against the last round:** the head passes where `bf1b317` failed (+0.57 / +0.85). But `bf1b317` itself, in this series, measured −0.16 (supervisor) and +0.07 (UI; uiCdp +0.38), so the old bin's failure didn't reproduce either. The fix (one parse per line; the meter redrawn only when its words change) is in, and U1 passes on the head, but this round can't show how much of last round's gap the fix took and how much was the conditions.
- **U7's status-line half:** the four slow probes (about 280 ms) look like the meter's update waiting for the next send (the usage thread's 1 s pacing lands about a quarter of the time); none is near the budget.
- **Results:** `%TEMP%\kaava-overnight\perf-cpu`, `perf-lat` (`statuslag`), `perf-regress`.

**Measured 2026-11-30 (overnight round)** (main `3b3125c`, bin `perftest-3b3125c`, against `perftest-e292a06`; the method, noise and folders are in the Spy plan's Task 13, "Measured 2026-11-30 (overnight round)"; one round each):

| # | Case | Budget | `e292a06` | Head `3b3125c` | Verdict |
|---|---|---|---|---|---|
| U7 linked / other | `usagelag`, 5 probes each | p95 ≤ 1 s / ≤ 2 s | at most 140 / 477 ms | linked at most **120** ms; another terminal's at most **373** ms | **PASS** |
| U7 status line | `statuslag`, 5 probes | p95 ≤ 1 s | at most 58 ms | median 29, the most **290** ms | **PASS** |

---

## 4. Protocol (additive; behind `welcome.features`)

**`FEATURE_USAGE = "usage"`** (Tasks 2–5):
- `ClientMsg::WatchUsage` → `ServerMsg::Usage { windows: { five_hour?: Window, seven_day?: Window }, sessions: [SessionUsage], other: OtherUsage, exact: { on: bool, last_sample_at? } }` at once and on each change, at most once a second.
  - `Window`: `{ source: claude_code | estimate, level_pct?, level_cost_eq?, level_tokens?, resets_at?, start_est?, ceiling?: { cost_eq?, tokens?, from: user | learned, learned_at? }, pace_5m?, pace_15m?, forecast?: { at, from, to, before_reset }, warn, hit_at? }`.
  - `SessionUsage`: `{ session_id, tokens_window, cost_eq_window, pace_15m, share_15m, context_pct?, context_source?, cost_usd_cc?, limit_hit_at? }`.
  - `OtherUsage`: `{ tokens_window, cost_eq_window, share_15m, kinds: [other_terminal | background] }`.
- `ClientMsg::SetUsageSetting { key, value }` for an allow-list: `ceiling_5h`, `ceiling_7d`, `warn_minutes_soon` (60), `warn_minutes_imminent` (20), `warn_pct` (90).
- `ClientMsg::StatuslineSnippet` → `ServerMsg::StatuslineSnippet { command, existing_command?, installed_path }` (what the sheet shows; read-only).
- Interrupt and Hold use the radar plan's `FEATURE_INTERRUPT`; Lower effort… uses the controller plan's `Compose`.

Fixtures, contract tests both ways, and the v1-client test, as every plan.

**Schema (one migration, numbered at merge):** `usage_files` (path, file id, size, offset, last read), `usage_buckets` (hour, session key or conversation id, model, attribution, the five numbers), `usage_events` (limit hits: time, conversation id, window level). All plain (numbers, ids, paths; P2). Expiry: 8 days, in Phase 1's daily pass. **Clear all** clears these too.

---

## 5. Conventions

As the review plan (§5): scratch state and Claude folders, `KAAVA_TEST=1`, `$env:CARGO_TARGET_DIR = "$env:TEMP\kaava-usage-target"`, tests that fail first and are mutation-checked, synthetic transcripts with made-up values. **No real Claude runs.** The status-line command is tested with recorded-shape JSON written from the docs' field list. The user's own `settings.json` is never read in a test: a scratch file stands in for it.

---

## 6. Tasks

### Task 0: Baseline and the `usage` load
**Files:** `fake_claude.rs` (`usage <in> <out> <cc> <cr> [split N]` writes an assistant message split over N records, as Claude does; `limit-hit` writes an API-error record of Task 1's shape), `kaava-loadgen` (`claude-usage`: U1's load including the plugin stand-in), `ui-perf.ps1` (`-Case usage`), this plan ("Baseline").
**Built:** the load; the baseline U1, U2, U11, U12. **0.5 h.**

### Task 1: Usage shapes, structure only (H-U1)
**Method:** as the Spy plan's Task 1 (its H1): field names and record types only, from the user's existing transcripts, read-only. Nothing is copied: no content, no path, no output.
- How many records share a `message.id`, and does each carry the same `usage`?
- Is `requestId` present?
- Where do subagent records' usage live?
- What shape does an API-error limit record have (`isApiErrorMessage`, `error` and its type; whether the reset time appears as a field)?
- What does a `cost-state` record hold (field names only)?

For the limit record, the **marker** that identifies it is written down as a fixed string only if it is Claude Code's own wording, never the user's text.
**Output:** an appendix to `docs/research/2026-11-25-claude-sessions.md` ("Usage shapes, 2026-11-2x") and synthetic fixtures: `usage-split-records.jsonl`, `usage-subagent.jsonl`, `limit-hit.jsonl`, `sdk-background-usage.jsonl`. If no limit record is found, QF5's learned ceiling waits for one, and the user-entered ceiling works alone.
**0.5 h** (+ the user's OK).

**As built (2026-11-26):** the appendix "Usage shapes, 2026-11-26" in `docs/research/2026-11-25-claude-sessions.md`. Versions 2.0.77 and 2.1.306 to 2.1.330.
- **Shared `message.id`:** a message is written as 1 to 9+ records, all with one `requestId`. Their `usage` is identical, except that `output_tokens` grows in about 0.7 % of groups, with the last record the largest.
- **`requestId`:** present on all but 6 usage records (2.0.77 and `<synthetic>`).
- **Subagents' usage:** in their own `subagents/agent-*.jsonl` files, with the parent's `sessionId` (inline in 2.0.77).
- **A limit hit:** `isApiErrorMessage: true` with `error: "rate_limit"`, and its window and reset as fields: `apiErrorParams.rate_limit_info.rateLimitType` and `.resetsAt` (epoch seconds). Only weekly hits were found, so the 5-hour window's `rateLimitType` name is unconfirmed.
- **`cost-state`:** per-session running totals by model. Not used.

Fixtures: the four planned, plus `sdk-background-usage-2.0.77.jsonl` (the older SDK layout, which has no `entrypoint`), with their expected totals in the fixtures README. Nothing from the user's files is in them.

### Task 2: The usage reader
**Files:** `crates/kaava-supervisor/src/usage/reader.rs`, `usage/dedupe.rs`, `usage/buckets.rs`, `usage/attrib.rs`; modify `agents/claude/tail.rs` (`"usage"` in the prefilter; the usage-only parse), `state/migrations/000N_usage.sql`, `state/expiry.rs`.
**Built:** §2.4: the live path through the Spy's tail; the recursive watch on `projects/`; the first scan, newest first; dedupe; attribution (Kaava tab by the link; other terminal by a pid file not Kaava's; background by `entrypoint`); buckets with their offsets in one transaction; limit-hit marks; 8-day expiry.
**Tests:** U4's totals over the fixtures and the synthetic split set; a torn last line; a file moved mid-tail (re-read by identity); the plugin's SDK records attributed "background"; an other-terminal session attributed by its pid file; a relaunch reads only the new bytes; a kill between writes (no double count).
**Mutants:** no dedupe (U4 fails); dedupe across sessions by `message.id` alone, when two sessions could share an id after a fork (C§6 copies `uuid`s: dedupe is per session and its fork parent, by `requestId` too); the offset written in a separate transaction; output taken from the first record when a later one has a larger count (take the largest of a message's records); background counted as a Kaava tab. **1.75 h.**

**As built (2026-11-26):** `usage/record.rs`, `dedupe.rs`, `reader.rs`, `attrib.rs`, `buckets.rs`; `tail.rs`, `spy_watch.rs`; migration `0006_usage.sql` (numbered 0006 so the lanes alongside keep 0004 and 0005; applied fourth until they land); `tests/usage_reader.rs`.
- **The parse** (`record.rs`): a line holding `"usage"` (or a fork's `"derived-from"`), never an `api-request*` one, is read into structs that name only the ids, the model, the time, `entrypoint`, `isSidechain` and the four token counts (cache writes by lifetime when they add up, else all at the 5-minute rate). Serde skips everything else. A limit hit is `isApiErrorMessage` with `error: "rate_limit"`, its window and reset from `apiErrorParams.rate_limit_info` (that key is snake case; Task 1's fields inside it are camel case). Any other API error is nothing.
- **One count per message** (`dedupe.rs`): by `message.id` and `requestId`, within a conversation and its fork family (a `derived-from` with `via: "fork"` joins the two sets, in either reading order), the last 4 096 messages per family. A later record with a larger `output_tokens` adds only the difference.
- **The live path is the Spy's tail:** its prefilter gains the usage parse, and each read says the bytes its whole lines span. `spy_watch.rs` hands both to an `on_usage` hook, sent even with no record so the reader's offset follows. The reader counts those records with no read of its own. Only when its offset is behind where the batch starts (the tail's first read of a file over 8 MiB takes its end) does it read the file once itself.
- **Every other transcript** (`reader.rs`): read from its offset, by file identity (volume serial and file index, so a move keeps its place; a file that shrank starts over and counts nothing twice). A torn last line is left for the next read. Chunks of 8 MiB; a line over 16 MiB is skipped.
- **The one `projects/` watch** (`ProjectsWatch`, the Spy plan's `fs_watch.rs`, recursive). Its filter keeps only `<folder>\*.jsonl` and `<folder>\<conv>\subagents\agent-*.jsonl`, and drops the conversations the Spy reads (a shared set the service keeps). So the Spy's own files never wake it. Its one handle is on `projects/`. **It is not a second watch on any folder the Spy watches,** but it does cover them from above (see the open doubt in Task 5's note).
- **The first scan** (`scan_list`): every transcript written in the last 8 days, newest first, read in slices of 16 between the live inputs.
- **Attribution** (`attrib.rs`), applied when the model runs, never stored with the counts:
  - a conversation linked to an open tab is that tab's, its subagents' records too (they carry its `sessionId`);
  - one that was a Kaava tab's (kept in `usage_kaava`) is an ended tab's;
  - an `sdk-*` or absent `entrypoint` is background (QF2);
  - anything else is another terminal.
  - **Deviation:** "another terminal by a pid file not Kaava's" was not built. A CLI session no tab ever linked is another terminal, which is the same set without the pid-file read.
- **The rows** (`buckets.rs`): per minute, conversation, model and entry point. One transaction per flush holds the counts, each file's offset and its last 32 message keys (session, ids, output; plain ids under P2), and the hits with the window's level then. So a crash never double-counts, and a message split across the stored offset still counts once after a restart. In memory only the last day's events are kept. 8 days in the daily expiry pass; Clear all deletes them. S5s now also scans `reader.rs`, `record.rs`, `dedupe.rs` and `attrib.rs` for write calls.
- **Tests:**
  - `tests/usage_reader.rs` (11): the fixtures' README totals, with the subagent under its parent and the SDK sessions apart; 10 000 messages split over 1 to 4 records, appended in random pieces with reads between, equal to the expected totals; a torn line; a move; a relaunch reading only the new bytes; a crash between the writes; the Spy's tail path (including a torn line across two tail reads, and a 9 MiB file); a fork in both orders; old events kept in buckets only; the watch's filter; the first scan's order and bound.
  - 13 unit tests in the modules.
  - Seen failing: the limit-hit parse, against the fixture (the `rate_limit_info` key).
- **Mutants (17, all killed):**
  - the five planned: no dedupe; dedupe by `message.id` alone across conversations; offsets in a transaction of their own; the first record's output; background as a Kaava tab;
  - the tail's cut first read taken as all;
  - a torn line's bytes taken as read;
  - files by path rather than identity;
  - a restart forgetting the keys;
  - a fork's parent ignored;
  - the watch waking on the Spy's files;
  - the scan oldest first, or without its 8-day bound;
  - every API error as a hit;
  - the tail's span from the read's start rather than its first whole line (killed once the test read a line in two halves);
  - old events kept in memory;
  - expiry deleting its boundary minute.
- **Not done here:** U3's 2 GB first-scan timing and U1's CPU (Task 8 measures them).

### Task 3: Exact limits: the status-line command and its reader
**Files:** create `crates/kaava-statusline/` (a bin crate: `main.rs`, about 150 lines; `serde_json` only), its tests; `crates/kaava-supervisor/src/usage/statusline.rs` (the folder watch, the reader, the series); `apps/desktop/src-tauri` bundling (the exe next to the app).
**Built:** §2.3. The whitelist as a typed struct (a field not in it can't be written). Atomic writes. `--tee` (stdin copied to stdout byte for byte) and `--then`, with stdin passed through, stdout and the exit code passed back, and no shell added by Kaava (the command string is run as Claude would run it: the docs say through Git Bash when it exists, else PowerShell; the shim uses the same rule). The snippet builder (reads `statusLine.command` from the user's settings, read-only, and quotes it).
**Tests:** U5, U8, U10's whitelist; `--then` differential (output and exit code identical, stdin identical); a malformed stdin writes nothing and still runs `--then`; a missing `rate_limits` keeps the last sample until its `resets_at`; the folder written in a scratch dir in tests (`--dir`).
**Mutants:** the whole JSON written (the schema test fails); `cwd` kept; `--then`'s output altered (a trailing newline added); a window kept past `resets_at`; the snippet written into settings (a write-call grep). **1.5 h.**

**As built (2026-11-26):**
- **`crates/kaava-statusline`** (serde and `serde_json` only). Its library is the whitelist as typed structs (`Sample`, with `deny_unknown_fields`, so a file with any other key is refused on read); its binary is the command.
  - Writes go through a temporary file and a rename, one file per session (`<session_id>.json`). The id must be `[A-Za-z0-9_-]{1,128}` and not a Windows device name.
  - A value of the wrong type is left out, never guessed. Input over 1 MiB, or not JSON, writes nothing.
  - `--tee` copies stdin to stdout byte for byte. `--then <program> <args>…` runs the program directly (no shell), feeds it the same stdin from a thread, inherits stdout and stderr, and exits with its code (32 bits whole; 127 if it can't start). `--dir` is for tests.
- **How the user's own status line is kept** (`usage/snippet.rs`, read-only). Claude Code 2.1.330's own rules, read from its bundled code, decide the form: a status line runs through Git Bash when Git Bash is found (`CLAUDE_CODE_GIT_BASH_PATH`, then `C:\Program Files\Git\bin`, then `(x86)`, then beside the git on `PATH`), else through PowerShell (`-Command`).
  - **Git Bash:** `kaava-statusline --tee | <theirs>`, so their command runs in Claude's own shell exactly as before. A list or a comment (`;` `&` `|` `#` or a newline) is wrapped as `{ <theirs>⏎}`. A first word ending in `.sh` gets the `bash ` Claude would have added. The exe path takes forward slashes, and single quotes when it has a space, with no backslash anywhere.
  - **PowerShell:** `kaava-statusline --then <theirs>`, for a plain command only (PowerShell parses its words as before). A pipeline, a script block, a redirection, a `.ps1` run by name, or quotes of both kinds is refused with a note, never guessed.
  - Their other `statusLine` keys (`padding`, `refreshInterval`) are kept. A status line that already runs `kaava-statusline` is shown as it is. Unreadable settings offer nothing. With no status line, the shim runs alone, and the note says the line will be empty.
- **The reader** (`usage/statusline.rs`): `Exact` keeps one account-wide series per window (5-hour, weekly, spend), from every session's samples.
  - A window is dropped at its `resets_at`. A sample without a window keeps that window's last point until its reset. Resets within 5 minutes of each other count as one window.
  - `points()` gives the last 15 minutes of the current window plus its latest point, however old ("as of").
  - `scan()` reads a file only when its size or write time changed, and only a file named after its session. `sweep()` deletes samples not written for 24 h and temporaries older than an hour. `watch()` is the folder's change notification (wiring is Task 5).
- **Bundling:** `prepare-supervisor.mjs` builds `kaava-statusline` (its exe only, not the test stand-in) with the supervisor's profile, and a release build installs it beside the desktop exe.
- **S5s** now also scans `usage/snippet.rs`, and a unit test greps the module for write calls.
- **Tests:** the shim's 6 integration tests (fed recorded-shape JSON from the docs' field list, with a marker in every non-whitelisted field; a `--then` differential against a stand-in command) and 6 unit tests; 17 supervisor unit tests; 2 vitest cases. **34 mutants, all killed** (one survived at first, a misnamed file, and its test was fixed).
- **Not done here:** U8's timing (Task 8 measures it). A cancelled run's child under `--then` is not tied to the shim with a job object: if Claude Code kills the shim, their command finishes on its own.

### Task 4: The model and the forecast
**Files:** `usage/model.rs` (pure), `usage/prices.rs` (the pinned, dated price table; unknown models → raw tokens), `tests/usage_model.rs`.
**Built:** §2.5 and QF3–QF6. Window start estimates. Paces over 5 and 15 minutes. The forecast with its range and "before the reset". Learned and user ceilings. Exact-mode weight fitting (least squares of percentage steps on per-model cost-equivalent steps, used only for the split, and only with ≥ 5 steps). Warnings. Shares for the suggestions.

| # | Case | Expected |
|---|---|---|
| F1 | Exact: 40 % → 52 % over 15 min, resets in 2 h | hit about 1 h later, before the reset; `soon` |
| F2 | Exact: 90 % → 91 % over 15 min, resets in 20 min | no hit before the reset; `none` |
| F3 | Estimate, no ceiling | tokens and pace only; no forecast; the "can't forecast" reason |
| F4 | Estimate with a learned ceiling | a forecast labelled est. with the ceiling's date |
| F5 | No usage for 10 min | "pace: idle", no hit time |
| F6 | Exact samples stop arriving (no session active) | the level shown "as of 14:02"; the forecast hidden after 10 min |
| F7 | A window boundary passes | the new window starts at the next usage record (estimate), or at `resets_at` − 5 h (Exact) |
| F8 | Background activity is 60 % of the pace | it tops the suggestions as "Other Claude Code activity" |
| F9 | A limit-hit record | `hit`, with the reset when known |
| F10 | An unknown model | raw tokens for it, said so; shares still computed in tokens |

**Mutants:** a forecast from one sample; a percentage computed against no ceiling; the range dropped; background left out of the shares; F2 forecast after the reset. **1.5 h.**

**As built (2026-11-26):** `usage/model.rs` (pure), `usage/prices.rs`, `tests/usage_model.rs`.
- **Inputs, for Task 2's reader to feed:**
  - `UsageEvent` `{at_ms, session, attribution, model, tokens}`, one per API message, already deduplicated. `Tokens` has five kinds, with cache writes split 5 m / 1 h as the transcripts give them. `Attribution` is `KaavaTab`, `OtherTerminal` or `Background`.
  - `LimitHit` `{at_ms, session, window, resets_at_s}`, where `HitWindow::from_type` reads `rateLimitType`.
  - `ExactPoint` and `SessionExact` come from `statusline.rs`.
  - The test file reads Task 1's fixtures into these inputs, and their totals match the README's.
- **Outputs:** §2.5's shape. `Window` has `source`, the levels, `resets_at`, `start_est`, `ceiling`, the paces with their `unit`, `forecast {at, from, to, before_reset}`, a `no_forecast` reason, `warn`, the hit (time, window, reset) and `unpriced_models`. There are also `SessionUsage`, `OtherUsage`, and `suggestions` by 15-minute share.
- **Decisions made here:**
  - **F2 against QF6:** at 90 % used, the warning yields to a pace that shows the reset coming first. With no pace known, 90 % still warns `imminent`.
  - **A hit of any window is `hit`**, because no message gets through either way. A weekly hit holds until its `resetsAt`. Any other hit (including a 5-hour one, whose `rateLimitType` name is unconfirmed) holds within its window.
  - **The Exact hit time** is counted from the last sample's time, not from now.
  - **Unpriced models:** a model missing from the price table is counted in tokens, and the window lists it. A dollar ceiling then gives no forecast (`Unpriced`); a token ceiling still forecasts. Shares switch to tokens. A zero-usage `<synthetic>` message costs nothing and makes nothing unpriced.
  - **The weekly window** is Claude Code's level, reset and hit only (its forecast is deferred, §9).
- **Prices:** dated 2026-11-26, from the pricing page. Ids are matched without a `[1m]` or date suffix, and Haiku 5.5's long-prompt price applies above 100 000 prompt tokens. A test fails when a model in the fixtures has no row (Task 7's upkeep test).
- **Not done:**
  - Exact-mode weight fitting (least squares of percentage steps). It needs Task 2's per-model live cost steps, so the split uses the price table's dollars until then.
  - QF5's "smoothed by the token pace": the Exact pace is the samples' slope alone.
- **Tests:** F1 to F10 plus the range, sample-count, card-line, weekly and fixture cases (17), and 4 price tests, all seen failing against stubs first. **30 mutants, all killed** (the five planned, and 25 more: boundaries of 60 min, idle, stale, the window end and Haiku's 100 000; a rounded start or level; a learned ceiling over the user's; dollar forecasts and shares with an unpriced model; a hit ignored or held past its reset; the price table's suffix rules).

### Task 5: Wiring and the `usage` messages
**Files:** `usage/mod.rs`, `server.rs`, `crates/kaava-ipc/src/messages.rs` (`FEATURE_USAGE`), fixtures, contract tests; `tests/usage_e2e.rs`.
**Built:** the model run on input changes, at most twice a second; the messages, at most one a second; the settings; the snippet message.
**Tests:** U2 (60 s idle, 0 runs); U7's latencies. **Mutants:** a message per usage line (a count); a model run on a timer. **0.75 h.**

**As built (2026-11-26):** `usage/service.rs`, `session.rs` (`start_usage`, `usage()`), `server.rs`, `main.rs`; the protocol in `crates/kaava-ipc/src/usage.rs`, `messages.rs` (own blocks, after the composer's), the fixture `fixtures/usage_msgs.json` and `tests/usage_contract.rs`.
- **The protocol** (`FEATURE_USAGE = "usage"`, listed in `welcome.features` last, and only while the service runs: the `features` list itself is unchanged):
  - `ClientMsg::WatchUsage`: a `usage` at once, then on each change. Sent again (the popover's opening), it is answered at once, as of then.
  - `SetUsageSetting { key, value }`: `ceiling_5h_usd`, `ceiling_5h_tokens` ("" clears), `warn_minutes_soon`, `warn_minutes_imminent` (1 to 600), `warn_pct` (1 to 100). Anything else is an `error`. They are kept as `usage.*` rows in `settings`, off the client's allow-list.
  - `StatuslineSnippet` gets `ServerMsg::StatuslineSnippet { snippet: { entry?, command?, existing_command?, installed_path, already, note? } }`.
  - `ServerMsg::Usage { usage: { at, five_hour, seven_day?, sessions, other, share_unit, exact: { on, last_sample_at? }, settings } }`. A window is §4's, with the hit as `hit: { at, window, resets_at? }` and `unpriced_models`. `sessions` are open tabs by id. An ended tab's usage is in `other`, with the kind `ended_tab` beside `other_terminal` and `background`.
  - **Deviations from §4:** no `ceiling_7d`, since the weekly forecast is deferred (§9). The settings are echoed in every `usage`, so the sheet needs no request of its own.
- **The service:** one thread, below normal priority. Its inputs are the Spy's batches, the `projects/` watch's names, the status-line folder's watch, links, ends, settings and watches. The model runs on a change only, at most every 500 ms. A message goes only when what it says changed, at most one a second. With no store, the counts stay in memory. With one, they flush at most once a minute, in one transaction on the state thread, and once more at stop. Status-line samples a day old are swept at start.
- **No timer while idle.** The wait has no deadline unless something is due: a coalesced read, a held message, a flush, the scan's next slice. There is one one-shot: the moment the pace turns idle (10 minutes after the last usage), so the meter stops showing a pace. Nothing repeats, and once idle nothing is armed. A reset or a window's end is not timed: it is computed at the next event or when the popover opens (`watch_usage` again).
- **Tests:** in `service.rs` (7), because the backlog's test reader belongs to the crate (the plan named `tests/usage_e2e.rs`):
  - U2 over 1.5 s idle: 0 runs, 0 reads, 0 timed waits, 0 messages;
  - a second `watch_usage` answered;
  - a linked tab's usage through the Spy within U7's second, with no read of its own even past the coalescing; then ended, as other activity;
  - another terminal's file read within 3 s;
  - 20 lines in a second making at most one message a second;
  - settings checked at their boundaries, applied, and kept across a restart over the same `state.db`, whose stored offsets mean 0 bytes read again;
  - a status-line sample passed through exactly (U5);
  - the idle one-shot, then nothing.

  Also `server_e2e.rs`'s `the_usage_messages_are_served_while_the_usage_service_runs`, plus the contract test both ways and its refusals.
- **Mutants (12, all killed):**
  - the two planned: a message per usage line (no pacing); a model run every second;
  - a second `watch_usage` not answered;
  - no idle one-shot;
  - Claude Code's percentage rounded;
  - a link not told;
  - an ended tab left open;
  - a setting not checked (killed by both test files);
  - a setting not kept;
  - a linked conversation not kept from the reader's own watch;
  - `usage` listed without its service;
  - the Spy's batches dropped.
- **Not done here:** U2's full 60 s and U7's p95 (Task 8). Exact-mode weight fitting is still Task 4's open item.
- **Open doubt (the watch):** the reader's `projects/` watch is one recursive watch above the project folders the Spy watches, and its filter drops their files. So nothing is read twice, but Windows queues their changes for two watches. Folding the Spy's per-folder watches into this one would need the Spy to route through it.

### Task 6: The status-bar segment, the card line, the popover and the sheet
**Files:** `apps/desktop/src/ui/StatusBar.tsx` (the segment), `ui/Rail.tsx` (the card line), `ui/UsageDetail.tsx` and `ui/StatuslineSheet.tsx` (lazy chunk `usage`), `state/usage.ts` (pure), `state/status.ts` (QF6's toast and the hit line, through the existing toast rules), `ui/Customize.tsx` (Usage: exact limits, ceilings, thresholds), `protocol.ts`, `main.ts`; tests.
**Built:** §2.2. Interrupt and Hold (the radar plan's messages), Lower effort… (the composer with `/effort low` to one recipient). The sheet with the exact snippet and Copy, and what it costs (U8's measured numbers).
**Tests:** U6's labels in every state; the attention colour at `soon`; one toast per window at `imminent`; the hit line; no countdown and no timer; Copy puts exactly the snippet on the clipboard; the segment's fixed width. **Mutants:** "est." dropped from a number; a toast every update; a countdown; Lower effort… sent without the field shown. **1.75 h.**

**As built (2026-11-26):**
- **Files:**
  - `apps/desktop/src/usage.ts` (the messages and builders) and `usage-check.ts` (the strict check);
  - `state/usage-signals.ts` and `state/usage.ts` (pure: the words, the toast's once-per-window rule);
  - the `usage` chunk: `ui/Usage.tsx` (its entry), `ui/UsageDetail.tsx` (the popover), `ui/StatuslineSheet.tsx` (Customize → Usage…), `ui/UsageToast.tsx`, `ui/usage-words.ts`, `ui/usage.css` (`?inline`, adopted), `ui/usage-lazy.ts`;
  - changed: `StatusBar.tsx` (the segment), `Rail.tsx` (the card line and the hit line), `Customize.tsx`, `mount.tsx`, `store.ts`, `protocol.ts`, `main.ts`, `shell.css` (the segment and card lines only).
- **The main bundle stays small:** it only checks that `usage` and `snippet` are objects. The chunk, loaded with the first `usage`, checks every field, drops a message with an unknown word, and hands back ready-made words (`store.usage.view`), as the review card's chunk does.
- **The segment:**
  - Exact: "5h 62% · resets 16:40 · hit ~15:20 est.". "From Claude Code" is in its tooltip and accessible name: the segment's width is fixed (248 px), so the words don't fit inline. That is the plan's own §2.2 sketch.
  - Estimate: "5h ≈ $18.40 est. · 22 k tok/min", or "pace: idle".
  - After a hit: "Limit reached · resets …".
  - The attention colour at `soon`, `imminent` and `hit`, with no motion.
  - Clicking it sends `watch_usage` again and opens the popover.
- **The card line:** "≈ 310 k tok this window · 12 k/min est.", "· context 78% from Claude Code" when known, and the hit line in the attention colour.
- **The toast:** once per window at `imminent`. It goes through the toast region and folds after the shared delay by one timer, armed only while it is up. `state/status.ts` is untouched, because its queue items are session-bound and shared with other lanes.
- **The suggestions** show only while `warn` isn't `none`:
  - **Lower effort…** opens the composer to that one Claude tab with `/effort low` in the field. It sends nothing; it is offered only while the supervisor lists `compose`.
  - **Interrupt** (confirmed) and **Hold** appear only when `welcome.features` lists `interrupt` and the tab is Working. They send the radar plan's `interrupt` and `set_hold`. No such feature exists yet, so neither shows today.
- **Customize → Usage…** (only with the feature) shows:
  - the snippet's entry, with Copy (exactly the entry);
  - the user's own command, or the refusal note;
  - "Kaava never writes Claude's settings";
  - its cost: "not measured yet (gate U8)";
  - the five settings, each sent on change.
- **Tests (29):** `usage.test.ts` (4: the shared fixture both ways, refusals), `state/usage.test.ts` (10), `ui/Usage.test.tsx` (12, including a fake-timer test: 0 timers with the popover open once Preact's effects flush), `usage.main.test.ts` (3: main.ts's wiring with a fake socket).
- **Mutants:** 33 by hand, 32 killed. The one survivor is main.ts's second `interrupt` check on sending: the UI never shows the button without the feature (that check is killed), so the second can't be reached.
- **K7** (`vite build` alone): main JS 645.15 → 648.05 KB, **+0.88 KB gzip** (180.27 → 181.15; budget +1.2). Main CSS 49.35 → **49.64 KB** (+0.29; budget +0.5, and under the 50 KB cap). The `usage` chunk is 15.08 KB, **5.48 KB gzip** (budget 6).
  - **After merging main** (the radar UI's strip and rail line): main CSS came to 50 002 bytes. The segment's rule then dropped `font` and `color`, which the global `button` rule already sets, and it is **49 975 bytes**, 25 under the cap. Main JS is 657.48 KB, 184.15 KB gzip.

### Task 7: Docs and the price table's upkeep
`docs/ROADMAP.md`; DESIGN §2 ("usage" in the status bar) and §13; the price table's README (its source page and date, and the rule to update it with each new model, plus a test that fails when a model seen in the fixtures has no row). **0.25 h.**

**As built (2026-11-26):**
- `docs/ROADMAP.md`: the forecaster's entry and status.
- DESIGN §2: the usage segment, its popover, the card line and Customize → Usage. §13: the Usage Hub's history stays out of scope.
- `crates/kaava-supervisor/src/usage/README.md`: the modules, and the price table's source, date, update rule and upkeep test (`prices::tests::every_model_in_the_usage_fixtures_has_a_row`, Task 4's).

### Task 8: Gates and hands-on
U1–U12, 4 rounds alternated; "As built" notes.
**Hands-on (H-U2):** with real Claude, the user's account:
1. Without exact limits: the meter shows tokens and pace with "est.", and says why it can't forecast.
2. Turn on exact limits (you add the line yourself; Kaava shows it): after the next reply the meter shows Claude's percentage and reset time, matching `/usage`.
3. Two agents working: the popover splits the pace between them; Lower effort… opens the composer to one with `/effort low`.
4. Background activity (if the plugin runs) shows as "Other Claude Code activity".

**1.25 h** (+ ~1 h wall clock of measuring).

---

## 7. Size, order and parallel work

| Task | What | Agent hours | Depends on | Lane |
|---|---|---|---|---|
| 0 | baseline, `usage` load | 0.5 | the Spy plan's Task 0a | U-A |
| 1 | usage shapes, structure only | 0.5 | **H-U1** | before Task 2's fixtures are final |
| 2 | the usage reader | 1.75 | the Spy plan's Tasks 2 (tail) and 9 (`fs_watch`) | U-A |
| 3 | the status-line command and reader | 1.5 | — | **U-B, from the start** |
| 4 | the model and forecast | 1.5 | 2's types | U-C (pure), from the start with fixtures |
| 5 | wiring, messages | 0.75 | 2, 3, 4 | U-A |
| 6 | the UI | 1.75 | 5 (fixtures); the radar plan's Task 6 for Interrupt and Hold; the controller's M1.1 for Lower effort… | U-C |
| 7 | docs, price table upkeep | 0.25 | 4 | any |
| 8 | gates, hands-on | 1.25 (+ ~1 h wall clock) | all | last |
| | **Total** | **≈ 9.75** | | |

- **Three parallel worktrees:** **U-A** (reader: 0 → 2 → 5), **U-B** (the status-line command: 3), **U-C** (model, then UI: 4 → 6). With three agents, about 4.5 agent hours elapsed before Task 8.
- **Runs in parallel with the collision radar** (the agreed order, from the user's standout-features note: the radar and the forecaster are parallel lanes after the Spy). The two share only `messages.rs` and the Spy's prefilter list (append only).
- **What can ship first without the Spy plan:** Task 3 and the Exact half of the meter. The status-line samples need no transcript reading at all, so "5h 62% · resets 16:40" can ship before the reader does.

**Human checkpoints:**
- **H-U1:** OK to read field names (structure only) from your transcripts (Task 1).
- **H-Q:** the questions below.
- **Exact limits are yours to turn on:** an edit to your own Claude settings, which Kaava shows and never makes.
- **H-U2:** the hands-on round.
- Measuring windows: Tasks 0 and 8 (about 1 h each), serialized with the other plans' measuring.

---

## 8. Risks

1. **The estimate is mistaken for the truth.** *Mitigation:* "est." on every Kaava-made number; no forecast without a ceiling; the popover's footnote that claude.ai and other devices share the limit; Exact mode one click away.
2. **`rate_limits` goes missing** (some versions and plans, per third-party reports). *Mitigation:* the meter falls back to the estimate and says "no data yet in this window"; the window is dropped at `resets_at`, as the docs say.
3. **Claude Code changes the transcript's usage fields.** *Mitigation:* fixtures pinned to a version; unknown shapes counted as unreadable, never guessed; the version logged.
4. **Output undercount** (the SDK's placeholder warning). *Mitigation:* the largest count among a message's records; "est." labels; Exact mode doesn't depend on it.
5. **The status-line command slows Claude, or breaks the user's own status line.** *Mitigation:* U8's budget and differential; `--then` passes everything through; turning it off is the user deleting their line, and the sheet says how.
6. **The first scan is heavy** (transcripts reach hundreds of MB; the plugin writes thousands of files). *Mitigation:* 8 days only, newest first, usage lines only, offsets stored, below-normal priority, U3.
7. **Prices go stale.** *Mitigation:* the table is dated and only ranks agents; a test fails on a model without a row; Exact mode fits weights from Claude's own numbers.
8. **Suggestions feel like nagging.** *Mitigation:* the toast once per window; thresholds in settings; no action without a click.

## 9. Deferred

| What | Why | Where |
|---|---|---|
| Usage and cost history across providers, synced across PCs | a server; the user's open-core note lists it as Pro | Pro |
| Automatic holds at a threshold ("hold every agent at 95 %") | the user's view on automatic actions (question 4) | after the hands-on round |
| Weekly forecasts in estimate mode | a weekly ceiling is even less knowable; the weekly level shows in Exact mode | if asked |
| Per-model weekly windows (a separate weekly limit for one model, seen only in search snippets) | not in the documented `rate_limits` fields | when Claude Code documents it |
| Other agent CLIs' usage | the adapter seam: each CLI needs its own honest-source look | the adapters step |
| Reading `stats-cache.json` | undocumented format; nothing transcripts lack | not planned |

---

## Questions for the user

1. **Exact limits by your own opt-in (§2.3):** you add one line to your Claude settings (Kaava shows it with Copy and never writes it), and Kaava's small status-line command passes Claude's own 5-hour and weekly percentages to Kaava, keeping your existing status line exactly as it is. *Recommended: yes, offered in Customize → Usage, off until you add it.* It is the only honest local source of the limit numbers.
2. **Estimates without it (QF1–QF5):** tokens and pace labelled "est.", and a forecast only against a ceiling you enter or one learned from a limit actually hit here. *Recommended: yes.* Guessing your plan's budget from presets (as some tools do) would show numbers Kaava can't stand behind.
3. **Count background Claude Code activity on this PC** (other terminals, plugin sessions) and show it separately (QF2). *Recommended: yes.* Your plugin's sessions share your limit, and on 2026-11-24 they used far more than the 13 test prompts that woke them.
4. **Suggestions only, no automatic action (QF7):** Interrupt, Hold or Lower effort…, each on a click. *Recommended: yes.* An automatic hold at a threshold can come later if you want it.
5. **"Lower effort…" as the main suggestion** (Opus at a lower effort, per your preference), never "switch to a cheaper model" unless you ask. *Recommended: yes.*
6. **Warnings:** the meter turns to the attention colour when a hit is projected within 60 minutes, and one toast per window at 20 minutes or 90 %. *Recommended: yes,* with both numbers in settings.
7. **API-price-equivalent cost** as the estimate's common unit for comparing agents, from a dated table (QF4). *Recommended: yes,* labelled as an estimate and never shown as a bill.
8. **H-U1:** read field names (structure only) from your transcripts for the usage records and the limit-hit record. *Recommended: yes.* No content is copied.
9. **Keep 8 days of usage counts** (numbers only) for the weekly view, cleared with Clear all. *Recommended: yes.*

**Decided 2026-11-26** (the user: "whatever you think is best"): every question above takes its recommended answer. Anything that needs real Claude prompts (a recording, a checkpoint) still waits for the user's go, with the plugin's side cost stated first.
