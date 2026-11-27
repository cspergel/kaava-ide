# Project binders: implementation plan

> **For Claude:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task by task.

**Goal:** a project becomes a **binder**, one saved unit that holds:
- the folders that belong together (one repository, or several repositories and plain folders);
- the git worktrees of those repositories;
- the tabs working in any of them;
- its own layout.

Switching to a binder brings all of that back, and closing one stops costing anything. In practice:
- **Nothing changes for a one-folder project.** Every project today is already a binder of one folder.
- **A project can hold more folders:** "Add folder to project…" (the API and the web app as one project, say).
- **A repository's worktrees show under its project,** read-only, with their tabs. This includes a resumed isolated session, which today lands in a project of its own (Phase 1's "Deferred").
- **A project can be closed** and reopened later with its tabs, its screens and its layout, through Phase 1's restore. A closed project costs nothing.
- **The layout is kept per binder,** as it is per project today.

This is the roadmap's "Project binders, tabs and splits, layout restore… binders are still to come" (Phase 1), after its "R: project model". Tabs, three- and four-pane splits, the window's placement and per-project layouts are already built. This plan adds the grouping.

The documents this builds on:
- `docs/research/2026-11-27-project-model.md` (**PM**): the survey of VS Code, Zed, JetBrains, Paradev, Conductor, Orca and Windows Terminal, and its five findings.
- `docs/plans/2026-11-25-phase1-persistence-recovery.md` ("Phase 1"):
  - `state.db` and its `projects`, `tabs` and `layouts` tables (Task 2's schema);
  - the window's placement (Task 5) and the relaunch with its restore modes (Task 6);
  - saving and restoring screens (Tasks 7–8), Clear and expiry (Task 9);
  - the link and Resume (Tasks 10–11). D4: Kaava never starts `claude` by itself.
  - its "Deferred" row "Resuming an isolated session".
- `docs/plans/2026-11-24-kaava-look.md` ("the look"): Decision 3 (a project is a working directory), "each project keeps its own layout", and gates K1–K11 (K4: a project switch ≤ 50 ms).
- `docs/design/DESIGN.md`: §2 (the Workspaces sidebar), §4 (remembered per project), §7a (project states), §7b (the split, saved per project), §7c (own copy), §9 (Ctrl+1…9), §14 rows 10–13.
- `docs/plans/2026-11-26-master-controller.md` ("the controller plan"): MC2 (Kaava types only text the user sees first), the composer, Mission Control (M1.7), the Build Map's plan file per project (row 19).
- `docs/plans/2026-11-27-collision-radar.md` ("the radar"): CR4's path keys (`radar/path_key.rs`), reused here.
- `docs/research/2026-11-24-repo-safety.md` (**RS**) and `docs/plans/2026-11-26-repo-safety-harness.md`: the never list N1–N16, checks S1–S11, and `worktree.rs`, which reads `.git` and runs no git.

**The hard rules** (the user's):
- Kaava starts `claude` exactly as typed: argv is the program alone for a plain tab, with the documented flags only for an action the user clicked (`--worktree`, `--resume`, `--fork-session`). **This plan adds no flag**: never `--add-dir`.
- Kaava never edits Claude Code's config or anything under `~/.claude` (N7), and never writes into a project's folders (N6).
- **This plan runs no git command at all**, mutating or not. Worktrees are read from the repository's own files, as `worktree.rs` already does. Worktrees are made only by `claude --worktree` (built), and Kaava never removes one.
- **No idle cost:** a closed binder has no watch, no thread and no timer. An open one costs nothing until something in it changes.
- Windows first. Claude first, through an adapter seam others can use.

---

## 1. Decisions (provisional; each is a question at the end)

- **PB1. Every project is a binder.** A binder of one folder is what a project is today. It is made by itself when a folder is first seen, as a project is now (**implicit**). Naming it, adding a folder or closing it makes it **explicit**. A user who never adds a folder sees no change.

  The UI keeps the word **Project** (question 1). Every tool surveyed calls this unit a project (PM, comparison), and DESIGN already does. "Binder" is the record's name in the code and these docs.
- **PB2. What a binder holds.**

  | Part | What | From |
  |---|---|---|
  | Roots | 1–16 folders, in order; the first is the **primary** (the default name, the default folder for **+**, the Build Map's plan) | the user; the first folder seen |
  | Worktrees | each root repository's linked worktrees, read-only | the repository's files (PB5) |
  | Tabs | the tabs in it, in order, by session key | Phase 1's `tabs` |
  | Layout | preset, split (arrangement, panes, typing pane, Watch only), the tab shown, the sidebar row expanded or not | the layout record (PB10) |
  | Defaults | "Save screens" for new tabs (Phase 1's P5, per folder as today) | `projects` |

  **Not held:** Claude's settings, environment variables, scripts, keys. A launch profile per binder comes with the roadmap's launch profiles. No column for it is added until then.
- **PB3. Which binder a tab is in: one rule, in the supervisor.** It is run at spawn, at restore and when roots change, first match wins:
  1. **the tab's own binder,** if it has one: the one it was opened from or moved to;
  2. **the innermost root** that holds the tab's start folder (`SessionInfo.cwd`), compared by CR4's keys;
  3. **a worktree of a root's repository:** the folder is a linked worktree whose common git folder is a root's, read from its `.git` file (PB5). Before that file exists, the Claude adapter's own rule: `<repo>\.claude\worktrees\<name>` belongs to `<repo>` (PB12);
  4. otherwise **a new implicit binder** for that folder (today's behaviour).

  A tab moves only when the user moves it (drag its tab onto a project row, or **Move to project ▸**), never because its agent changed folder. The supervisor owns the rule, so kaava-native gets the same answer.
- **PB4. One folder, one binder.** A root belongs to at most one binder. Adding a folder that is another binder's root asks: **Move it here** (it leaves the other) or Cancel. Nested roots are allowed, and the innermost wins: a monorepo binder and a binder for one of its packages can live side by side (question 3).
- **PB5. Worktrees are shown, never made or removed by binders.** For each root that is a repository's main checkout:
  - **Read:**
    - the common git folder's `worktrees\<id>\gitdir` (the path of each linked worktree's `.git` file), `HEAD` (branch or detached commit) and `locked`, as git's repository layout documents them;
    - each worktree's own `.git` file, to confirm it points back.
  - **Not done:** no git spawn and no lock. It is what `worktree.rs` already reads. Tests compare it with `git worktree list --porcelain` as an oracle, in the test build only.
  - **Shown:** the path, the branch or `detached <short id>`, **Locked**, **Missing** (its folder is gone: git calls it prunable), whether Claude Code made it (it is under `.claude\worktrees\`), and the tabs in it.
  - **When:** read when the binder is first shown and again when the repo watcher sees `worktrees\` change in the common git folder. Never on a timer.
  - **Making** a worktree stays `claude --worktree` (built). **Removing** one is not offered (N9, N10). Claude Code removes its own after its checks. Missing ones are not pruned (N14).
- **PB6. Stored in `state.db`, never in a repository** (N6, PM finding 5).
  - New tables come from the next free migration (§2.1). Paths are plain (P2).
  - **The binder's name is plain too,** like `projects.name` and the paths it is usually made from. A sealed value lives on a day key that expires after 7 days (Phase 1, decided 1), and a project's name must outlive that (question 6).
  - A binder file to share or move to another PC is **export only, later**, to a folder the user picks outside every worktree (question 5).
  - Import of a VS Code `.code-workspace` (its `folders[].path` and `name`) is a cheap read, and is deferred.
- **PB7. Open and closed.**
  - **Open** binders are the sidebar's rows.
  - **Closed** ones are listed under **All projects…** (the project menu and the palette's `#`).
  - **Closing a binder with live tabs asks**, naming them:
    - **Keep them running** (the default): the binder stays open;
    - **End them and close**, the same as closing each tab;
    - Cancel.

    Nothing is ended without that click.
  - A closed binder has no watch (repo, plan, worktrees), no thread and no timer, and costs nothing.
- **PB8. Reopening is Phase 1's restore, for one binder.**
  - Its tabs come back in order, with its layout.
  - A shell continues under its saved screen if the screen is still kept (`reopen`), else in a fresh shell in its folder.
  - A Claude tab comes back **ended**, with its screen and **Resume** (D4): Kaava never starts `claude` by itself.
  - **Resume all (N)** is offered once, as one confirmed click that lists each conversation. Each goes through Phase 1's checks in turn (never a second writer; Fork instead when it is live elsewhere) (question 8).
  - The restore mode (Nothing, Tabs, Tabs and screens) applies as it does at launch.
- **PB9. The sidebar stays calm** (DESIGN principle 3).
  - **One row per open binder,** 48 px and two lines, as a project row is today.
  - §7a's states are summed over every root and worktree of the binder, with the same precedence and acknowledgement.
  - A binder of more than one folder says so on its second line ("3 folders · 2 need you").
  - A chevron, shown only when there is more than one root or a worktree with a tab, expands the row into its roots and those worktrees, each one line with its tabs' glyphs. Collapsed by default; the state is kept per binder.
  - Ctrl+1…9 switch binders, as they switch projects today (§9).
- **PB10. The layout is kept per binder,** in the desktop's own layout record (still `v: 1`):
  - **an implicit binder's layout stays where it is**, under `projects[<folder key>]`. Nothing moves, and an older build reads it as before;
  - **an explicit binder's** goes under the new `binders[<binder id>]` (`preset`, `split`, `shown`, `expanded`). An older build ignores it and shows that binder's tabs by folder, as today;
  - **making a binder explicit** moves its entry from `projects` to `binders` once.
- **PB11. Several folders, one Claude.** A Claude tab starts in one folder, exactly as typed.
  - **+** lists **New Claude tab in ▸** and **New terminal in ▸** with each root (the primary first). New isolated session needs a repository root.
  - For the other folders, a linked Claude tab's ⋯ menu offers **Give this session the project's other folders…**. The composer opens with one `/add-dir <path>` line per other root (Claude Code's own command, PM finding 2). Nothing is sent until Enter (MC2). It is offered only when the tab is Idle.
  - Kaava never adds `--add-dir` and never writes `additionalDirectories`.
- **PB12. The adapter seam.** Membership and the worktree list use agent-neutral facts: folders and the repository's files. The one agent-specific fact, where the agent keeps its own worktrees, is a function of the adapter:
  - `agents::claude::worktree_home(folder) -> Option<PathBuf>`: `<repo>\.claude\worktrees\<name>` gives `<repo>`;
  - in a small `agents::WorktreeHome` trait, the first piece of the roadmap's `AgentAdapter`.

  Codex or Gemini CLI add their own. Rule 3's git check covers any agent that makes standard linked worktrees.
- **PB13. Tasks and scripts: none.** Kaava runs no setup, run or teardown script and links no shared folders (PM finding 4; N6, N15). A worktree is prepared by Claude Code (`.worktreeinclude`) or by the user.
  - The Build Map's plan stays per folder (`docs/BUILD-PLAN.md`, row 19). A binder's header chip shows its primary root's plan.
  - Mission Control lists one row per binder, with a sub-line for each other root that has a plan (question 11).
- **PB14. One window.** A binder in its own window (Windows Terminal's named windows, Zed's `-n`) is deferred. The window's placement stays per client (Phase 1, Task 5).

## 2. Design

### 2.1 The record (migration `00NN_binders.sql`, the next free number when Task 1 lands)

```sql
CREATE TABLE binders (
  id             TEXT PRIMARY KEY,           -- a UUID, stable
  name           TEXT,                       -- plain (PB6); null: the primary root's folder name
  explicit       INTEGER NOT NULL DEFAULT 0, -- PB1
  open           INTEGER NOT NULL DEFAULT 1, -- PB7
  position       INTEGER,                    -- the sidebar's order (open ones)
  created_at     INTEGER NOT NULL,
  last_opened_at INTEGER
);
CREATE TABLE binder_roots (
  binder_id TEXT NOT NULL REFERENCES binders ON DELETE CASCADE,
  position  INTEGER NOT NULL,                -- 0 is the primary
  path      TEXT NOT NULL,                   -- as the user wrote it, tidied
  path_key  TEXT NOT NULL UNIQUE,            -- CR4's key: PB4, one folder one binder
  PRIMARY KEY (binder_id, position)
);
ALTER TABLE tabs ADD COLUMN binder_id TEXT;  -- PB3 rule 1; null in rows an older build wrote
```

- `projects` stays as it is: the per-folder "save screens" default and its name.
- **The first open** after the migration makes one implicit binder per `projects` row that has a tab, in the tabs' order, and sets each tab's `binder_id`. An older build ignores both tables and the column.
- **Caps:** 64 binders, 16 roots each, 200 worktrees per repository. Past a cap, the rest are counted ("+12 worktrees"), not listed.
- **Forget project** deletes the record only, and is refused while it has live tabs. No file is touched: there is nothing of Kaava's in the folders.

### 2.2 Membership (`crates/kaava-supervisor/src/binders/membership.rs`, pure)

`resolve(start_folder, tab_binder, roots, repos, adapter) -> (binder_id | New, via: tab | root | worktree | own, worktree?)`, PB3's four rules.
- **Roots** are kept as CR4 keys in a list sorted by length, so the innermost root wins in one pass: O(roots), at most 1 024.
- **`repos`** maps each root that is a main checkout to its common git folder, and each known linked worktree to its common folder (§2.3).
- **When it runs:** at spawn, at restore, and for every live session when a root is added, removed or moved (at most 64 × 16 checks).
- The UI is told only what changed (§4).

### 2.3 Worktrees (`binders/worktrees.rs`)

**Reading** a main checkout's worktrees (PB5):
- `<common>\worktrees\*\` has, for each worktree:
  - `gitdir`: one line, the absolute path of the worktree's `.git` file;
  - `HEAD`: `ref: refs/heads/<branch>` or an object id;
  - `locked`: present when locked.
- The worktree's own `.git` file says `gitdir: <common>\worktrees\<id>`, and is checked both ways.
- **Missing:** the `gitdir` target is gone.

**Reading a folder:** a folder whose `.git` is a file is a linked worktree. Its common folder is that file's target's `commondir` (relative, resolved), as git's repository layout documents it. That is how PB3's rule 3 finds a worktree's repository with no git run.

**Bounds:**
- every read uses shared access, and nothing is ever opened for writing (S1 holds `.git` byte-identical);
- at most 200 entries, each file capped at 4 KiB;
- a damaged entry is skipped and counted ("1 worktree couldn't be read"), never "fixed".

**Change:** the repo watcher's git-folder filter gains the common folder's `worktrees\` entries (made, removed, `HEAD` and `locked` changed). It hands them to a new hook `RepoHub::on_worktrees(common)`, which arms one read 300 ms later (re-armed, 1 s at most). One thread is shared with the binders' other work, and there is no deadline while nothing is due. A binder that isn't shown has its list read on its first show only.

### 2.4 The sidebar and the project menu

```
┌ Workspaces ──────────────────────────────┐
│ ▾ ◉ Shop                     Needs you   │  ← an explicit binder, expanded
│     3 folders · 1 needs you · 2 working  │
│     api           ① ② ◐                  │  ← its roots, one line each, with their tabs' chips
│       └ own copy · worktree-kaava-s03 ③  │  ← a linked worktree with a tab (Claude's)
│     web           ④ ✓                    │
│     infra         —                      │
│   ○ Notes                                │  ← an implicit one-folder project, as today
│     idle                                 │
│ ─────────────────────────────────────────│
│   All projects…  (2 closed)              │
│   Mission Control                        │
└──────────────────────────────────────────┘
```

**The row's menu** (right-click, or ⋯ on hover):
- **Add folder to project…** (the existing path box);
- **Rename…**;
- **Remove folder ▸** (the record only; refused for the folder of a live tab, whose tab must move first);
- **Make primary ▸**;
- **New Claude tab in ▸**, **New terminal in ▸**;
- **Close project** (PB7), **Forget project** (closed ones only).

**The other surfaces:**
- **All projects…** is a list of every binder: open ones first, then closed ones by last opened, each with its folders and when it was last open. **Open** reopens one (PB8).
- **The header's breadcrumb** reads "Shop ▾ / web" when the shown tab is not in the primary root.
- **Moving a tab:** drag it onto another row, or **Move to project ▸** in its ⋯ menu. The supervisor records it (PB3 rule 1).

**UI code:** all of the above except the row itself and its chevron is one lazy chunk `binders`, its CSS through `adoptCss`. The main CSS is 49.7 of K7's 50 KB, so it gains only the chevron and the nested row's indent (≤ 0.2 KB).

### 2.5 Switching

Switching binders is today's project switch (main.ts `enterProject`, renamed `enterBinder`, and its `parked` splits):
- the leaving binder's split is parked;
- the coming one's preset is applied before its panes are fitted;
- only the panes that come on screen are resumed and fitted.

No binder work runs on a switch: membership is already known, and the worktree list is read once, at the first show. K4 holds (W3).

### 2.6 Close and reopen

**Close** (PB7), with live tabs, opens a popover (not a modal):

```
Close Shop?
  Running: ① api · Lead (Working), ④ web · Shell
  [Keep them running]  [End them and close]  Cancel
```

**End them and close** ends each tab as a tab close would. The binder's tabs and layout are saved at that moment (Phase 1's `Flush` first, so each screen is the latest), and `open` becomes false. Its repo watches, plan watches and worktree reads are released.

**Reopen:**
1. `set_binder_open { id, open: true }`;
2. the supervisor answers with the binder's restorable sessions, as `load_state` does for a launch, scoped to that binder;
3. `planRestore` runs for those tabs only, in the restore mode the user chose;
4. the layout comes back from PB10's record.

Claude tabs come back ended with Resume. **Resume all (N)** (PB8) is a button in the restored binder's empty strip area. It shows the list and runs Phase 1's `resume_agent` one tab at a time, each with its checks. A refusal is said on that tab and the rest go on.

### 2.7 What it costs

| State | Supervisor | UI |
|---|---|---|
| Closed binder | nothing: no watch, no thread, no row in memory beyond the record | a line in All projects… only when that list is open |
| Open, not shown | its tabs' existing costs (paused panes); its repo watch as today; no worktree read after the first | its row, redrawn only on a state change (K5's 4 a second per project) |
| Open, idle | 0 wakeups, 0 reads, 0 timers | 0 frames (K2) |
| A root added | one membership pass over live sessions; one worktree read of that root | one `binders` and one `membership` message |

---

## 3. Gates (W1–W12)

Measured in Task 0 (the baseline, main at this plan's branch point) and again in Task 10, medians of 4 rounds, bins alternated, on a quiet PC.

| # | Gate | Budget | How |
|---|---|---|---|
| W1 | **CPU, whole app,** the `binders` case: the `signals` load (8 Claude stand-ins + 1 flood), spread over 6 binders, two of 3 roots, one repository with 4 linked worktrees, the shown binder switched every 10 s | supervisor ≤ baseline **+ 0.1** points; UI ≤ **+ 0.1** (inside E1's and K1's budgets) | `ui-perf.ps1 -Case binders -Rounds 4` (new case, Task 0) |
| W2 | **Idle costs nothing** | `idlewake`'s 9 shells in 3 binders, plus 2 closed binders, 60 s: **0** binder wakeups, **0** worktree reads, **0** timers armed; supervisor context switches/s ≤ baseline + 1 (E2); UI 0 frames, 0 recalcs unfocused (K2). A closed binder: **0** watches | the binders' counters (test hook); `idlewake`; `idle` |
| W3 | **Binder switch** (K4) | click a row → its shown tab drawn: median ≤ **50 ms** in each of floodToFlood, floodToClaude, claudeToFlood, and into a 3-root binder shown in a 4-pane grid; at most 3 of 56 switches over 50, none over **60** (as measured for K4 at 46188b9) | the `projects` case extended (`kaava:project`) |
| W4 | **Reopen a closed binder** of 8 tabs (5 shells with saved screens, 3 Claude tabs ended) | first tab drawn ≤ **150 ms** after the click; each restored tab's first show ≤ **50 ms** (G7); **0** `claude` processes started | a `kaava:reopen` mark; e2e with the fake Claude counting spawns |
| W5 | **Relaunch** with binders | E4 holds: `restore20` spread over 6 binders, launch to first drawn output ≤ baseline **+ 150 ms**; the supervisor's open ≤ 20 ms; every binder's preset, split (arrangement, panes, typing pane, Watch only), tab shown and expanded state equal to what was saved | `ui-perf.ps1 -Case startup` with a prepared state; `relaunch.test.ts` extended |
| W6 | **The membership matrix** (Task 2) | **0 wrong** across M1–M18; every worktree case grouped under its repository's binder; a moved tab never moves back by itself | unit tests; e2e with the fake Claude and a fixture repository |
| W7 | **Read-only** | S1: every `.git` byte-identical after the worktree reads; **0** git processes started by `binders/` (a spawn counter); **0** files opened for writing under any root (a handle counter); S5 and S6 unchanged; `harness.py static` passes, its S5s extended to `binders/` | the harness; `binders` tests |
| W8 | **Parity** | E14 unchanged: a new Claude tab's argv is `[exe]` in exactly the chosen root, its environment the user's; `--add-dir` and `additionalDirectories` appear nowhere in the supervisor or the desktop outside tests; `/add-dir` reaches a PTY only through the composer's send (MC2) | `parity_claude.rs` extended; a source scan |
| W9 | **Worktree latency** | a worktree added or removed by an outside `git worktree add`/`remove` → its row shown or gone: p95 ≤ **1.5 s**; reads ≤ 1 per burst per repository | e2e with sandboxed git (the harness's `rs_common` guards) |
| W10 | **Memory** | 64 binders × 16 roots and 4 repositories × 200 worktrees: the binders' state ≤ **1 MiB**; supervisor private bytes ≤ 130 MiB (G5) | `kaava-echo-bench --scenario agents` with the binders filled |
| W11 | **UI weight** | main JS **+ ≤ 1.5 KB** gzip; main CSS **+ ≤ 0.2 KB** (K7's 50 KB held); the lazy chunk `binders` ≤ **6 KB** gzip, measured alone; K6 ≤ 1 500 nodes with 6 binders, all expanded | `vite build` sizes; the K6 count |
| W12 | **Privacy** | E8 holds: no terminal output, title or transcript text in `binders` or `binder_roots`; only paths, names, ids, times and flags. Clear all leaves binders (they are not screens) and clears their tabs' screens as before | `state_privacy.rs` extended |

---

## 4. Protocol (additive; behind `welcome.features`)

**`FEATURE_BINDERS = "binders"`** (Tasks 1–4, 7):
- `ClientMsg::WatchBinders` (once per connection) → at once and on each change (at most 2 a second in all):
  - `ServerMsg::Binders { binders: [{ id, name?, explicit, open, position?, roots: [{ path, repo?: { common_dir, main: bool } , missing?: true }], last_opened_at? }] }`, the whole list (≤ 64);
  - `ServerMsg::Membership { entries: [{ session_id, binder_id, via: tab | root | worktree | own, worktree?: { path, branch? } }] }`, only the entries that changed after the first.
- `ClientMsg::SaveBinder { id?, name?, roots: [path], primary? }` → `ServerMsg::BinderSaved { id }` or `ServerMsg::BinderRefused { id?, reason: missing | not_a_folder | taken | too_many | empty | live_tab, path?, by? }`. `taken` names the other binder (`by`) for PB4's **Move it here**, which is a second `SaveBinder` with `move: true`.
- `ClientMsg::SetBinderOpen { id, open }` → on `open: true`, `ServerMsg::BinderState { id, tabs: [TabRecord], sessions: [SessionInfo] }` (§2.6). Closing replies with `BinderClosed { id }` once flushed.
- `ClientMsg::MoveTab { session_id, binder_id }` → a `Membership` entry with `via: tab`.
- `ClientMsg::ForgetBinder { id }` → `BinderForgotten { id }` or `BinderRefused { reason: live_tab }`.
- `ClientMsg::WatchWorktrees { binder_id }` / `UnwatchWorktrees { binder_id }` → `ServerMsg::Worktrees { binder_id, repos: [{ root, common_dir, worktrees: [{ path, branch?, head, detached, locked, missing, by_agent?: "claude-code" }], more: u32, unreadable: u32 }] }`, at once and on each change.
- `TabRecord` gains `binder?: String` (sent and kept only with the feature). The layout JSON is the client's own (PB10).

A `protocol-v1` client (kaava-native M1), and any client that doesn't list the feature, sees none of it. Its tabs are kept as before, by folder. Every message gets fixtures (`fixtures/binders_msgs.json`), contract tests both ways, `server_contract.rs`'s every-variant count, and the v1-client test.

---

## 5. Conventions

As the radar (§5):
- scratch state and Claude folders, `KAAVA_TEST=1`, `$env:CARGO_TARGET_DIR = "$env:TEMP\kaava-binders-target"`;
- tests that fail first, and are mutation-checked;
- git in tests only through the harness's sandboxed helpers (`GIT_CONFIG_GLOBAL` sandboxed, junction-safe delete);
- **no real Claude at all.** No recording is needed: Claude's worktree folder rule is already in `worktree.rs` and its fixtures.

---

## 6. Tasks

### Task 0: Baseline and the `binders` load
**Files:** `kaava-loadgen` (sessions spread over folders, with a fixture repository and 4 linked worktrees made by the harness's sandboxed git), `ui-perf.ps1` / `ui-perf.mjs` (`-Case binders`; the `projects` case gains the 3-root grid switch), this plan ("Baseline").
**Built:** W1's load; the baseline W1, W2, W3, W5, W10, W11. **0.75 h.**

**As built (lane W-A): the load only; nothing measured yet** (the quiet round is scheduled separately):
- **`ui-perf.ps1 -Case binders`:** signals' load (`claude-session:8,flood`, the `claude-signals` stand-in) over 60 s, its sessions in W1's folders, the shown binder switched every 10 s by a click on its row. A build before binders has no binder row, so the click falls back to the primary folder's row (`w1RowNames`). Measures: `W1.ui`, `W1.supervisor`, `W1.switchesClicked`, and each switch's `kaava:project`.
- **The layout** is `ui-perf-lib.mjs` `W1_LOAD`. Six binders: Shop (`shop\api`, `shop\web`, `shop\infra`), Mono (`mono\core`, `mono\ui`, `mono\docs`), and Notes, Lab, Site and Tools. The 9 sessions sit in `shop\api`, its Claude worktree `kaava-w1`, `shop\web`, `mono\core`, `mono\ui`, `notes`, `lab`, `site` and `tools` (the flood). Every binder has a tab.
- **The binders are saved before the desktop starts,** by `ui-perf.mjs binders <state> <root>`, one `save_binder` each. A supervisor before binders answers with an error, which is accepted, so the baseline runs the same load over the same folders, one project per folder.
- **The fixture** is `scripts/repo-safety/binders_load.py <tag>`, made fresh per run under `%TEMP%\kaava-repo-safety\fixtures\binders-<tag>`. It uses the harness's sandboxed git (`rs_common.git`: no inherited `GIT_*`, a sandbox global config, refused outside the scratch root). `shop\api` is a repository with 4 linked worktrees:
  - Claude Code's `.claude\worktrees\kaava-w1`;
  - `wt\api-fix`, locked;
  - `wt\api-old`, detached;
  - `wt\api-gone`, its folder deleted by hand, so it is prunable.

  It was built once to check it against `git worktree list --porcelain`, then removed with `--remove`. Kaava itself runs no git.
- **Tests:** 4 vitest cases in `ui-perf-lib.test.mjs`:
  - every session is in a binder, and every binder has a tab;
  - there are two 3-root binders;
  - the 10 s switch boundary;
  - the fallback row;
  - the roots are under the fixture.

  **Mutants (5, all killed):** the switches rounded up; no fallback row; a binder with no tab; roots not under the fixture; one 3-root binder only.
- **Not built:** the `projects` case's 3-root grid switch (W3's fourth case) needs a binder row in the sidebar (lane W-C's Task 6), so it is left for Task 10.

### Task 1: The record
**Files:** `crates/kaava-supervisor/src/state/migrations/00NN_binders.sql`, `state/records.rs` (binders, roots, `tabs.binder_id`, the first-open fill from `projects`), `state/db.rs` (`MIGRATIONS`).
**Built:** §2.1, its caps, PB4's uniqueness, Forget's refusal.
**Tests:** a new file; an older file with 3 projects and 5 tabs fills 3 implicit binders in order; a root taken (refused, `by` named); a move; 16 roots, then a 17th refused; Forget with a live tab refused; `db.rs`'s new-file test lists the new tables (the only existing assertion changed, by the migration itself).
**Mutants:** the uniqueness on `path` instead of `path_key` (case); the fill ordering by id, not by tab; Forget deleting a live tab's row; the fill run twice. **1 h.**

**As built (lane W-A, built to the recommended answers: "Project" in the UI, one folder one binder with the innermost winning, `state.db` only, names plain, close keeps tabs running):**
- **Migration `0007_binders.sql`, step 6** (`LATEST` 6). §2.1's two tables as written, `tabs.binder_id` with `REFERENCES binders ON DELETE SET NULL`. No sealed kind: nothing in it is sealed (W12).
- **The types** are in `crates/kaava-supervisor/src/binders/record.rs`, pure, for lane W-B: `Binder { id, name, explicit, open, position, roots, created_at, last_opened_at }`, `BinderRoot { path, key }` (`key` is CR4's fold of the tidied path; `record::root_key`, `record::holds` for "inside"), `Refusal` (missing, not_a_folder, taken `{ by }`, too_many, empty, live_tab, unknown) and PB3's `Via { Tab, Root, Worktree, Own }`; the caps `MAX_BINDERS` 64, `MAX_ROOTS` 16, `MAX_WORKTREES` 200.
- **The rows** are `binders/store.rs` (not `state/records.rs`, so the lanes' edits stay apart): `save` (PB4's `taken` naming the other binder, `take` to move it; a binder left with no folder goes, its tabs with the folder; a folder it already had is kept when it's gone now; `live_in` refuses removing a folder with a live tab, M12), `implicit` (rule 4; at the cap an unused implicit binder makes room), `set_open` (closing makes it explicit), `forget` (refused while a tab of it is live; else the record and its ended tabs' rows), `set_tab_binder`, `tab_binders`.
- **The first-open fill runs in Rust,** not in the migration's SQL: a root's key is CR4's fold, which SQL can't do. The migration writes a `binders_fill` mark, and `fill_pending` (called by `Db::open_path`) deletes it in its own transaction, so it runs once even across a crash. Two `projects` rows that are one folder fill one binder.
- **A tab's binder outlives `save_layout`,** which rewrites a client's tab rows: `records::save_layout` keeps each session's `binder_id` (two lines in that file, in their own block).
- **Tests** (`binders::record`, `binders::store`, 15): all §2.1's, plus the 64-binder cap, the implicit binder's room, refused folders, the primary, close/reopen order and the layout save. `db.rs`'s new-file test lists the two tables and version 6 (the only existing assertion changed). Seen failing first: 4 of them before the fill and the layout hook existed.
- **Mutants (15, all killed):** the key without the fold (case); the fill by project id; Forget without the live check; the fill's mark kept (run twice); a taken folder moved without `move`; 16 roots refused; 17 kept; the tab's binder lost at a layout save; room made by a binder in use; closing left implicit; a removed folder's live tab ignored; a binder emptied by a move kept; a new folder not probed; a 65th binder kept; the fill not run at open.

### Task 2: Membership, and its matrix
**Files:** `binders/membership.rs` (pure), `agents/mod.rs` (`WorktreeHome`), `agents/claude/worktree.rs` (`worktree_home`), `tests/binders_matrix.rs`.

| # | Case | Expected |
|---|---|---|
| M1 | A tab in `C:\Work\Shop\api`, a binder rooted there | that binder, `root` |
| M2 | The same folder spelled `c:/work/shop/API/` | the same |
| M3 | Roots `C:\Work\Mono` and `C:\Work\Mono\pkg\ui`, a tab in `…\pkg\ui\src` | the `ui` binder (innermost) |
| M4 | A tab in `C:\Work\Shop\api\.claude\worktrees\kaava-s03` before its `.git` file exists | Shop, `worktree` (the adapter's rule) |
| M5 | The same once its `.git` file points at `api`'s common folder | Shop, `worktree`, with the branch |
| M6 | A linked worktree outside the repository (`C:\wt\api-fix`, made by the user's own git) | Shop, `worktree` (rule 3) |
| M7 | A resumed isolated session (its folder is the worktree's, Phase 1's "Deferred") | Shop, `worktree`, not a new project |
| M8 | A folder in no root and no repository | a new implicit binder, `own` |
| M9 | A tab moved to Notes, its folder in Shop | Notes, `tab`; stays after a restart and after roots change |
| M10 | A tab's saved binder forgotten | rules 2–4 again |
| M11 | A root removed while a tab of another root is live | that tab unchanged |
| M12 | A root removed while its own tab is live | refused (`live_tab`) |
| M13 | A folder that is another binder's root added | refused `taken`, then moved with `move` |
| M14 | A `.git` file pointing nowhere | rule 4; counted as unreadable |
| M15 | A network folder or a OneDrive folder as a root | allowed (binders write nothing; only `--worktree` refuses them, N13) |
| M16 | A subst or mapped drive spelling of a root | its own key (no resolution; named in the risks) |
| M17 | 64 binders × 16 roots, 64 sessions | bounded; one pass ≤ 1 ms |
| M18 | A shell tab and a Claude tab in one worktree | both in Shop, same worktree |
| M19 | A tab in `C:\Work\app` when `C:\Work` has only an implicit binder (rule 4's) | a new implicit binder of its own, `own`, as today (question 2); a tab in `C:\Work` itself is `C:\Work`'s |
| M20 | The same folder when `C:\Work` is an explicit binder's root | that binder, `root` (rule 2's innermost match is for the user's binders); an explicit outer root holds a folder past an implicit inner one |
| M21 | A worktree of a repository whose main checkout has only an implicit binder | that binder, `worktree` (PB1: "a repository's worktrees show under its project"; M7); a folder inside the checkout that is no worktree is its own |

**Mutants:** the outermost root winning; the case-sensitive key; rule 3 skipped (M6 a new project); a moved tab re-resolved on a root change; the adapter's rule applied to a plain folder named `worktrees`. **Gate:** W6. **1 h.**

**As built (2026-11-26, lane W-B):**
- `binders/membership.rs`, pure, on Task 1's record types (`record::{Binder, BinderRoot, Via, root_key, tidy}`): an `Index` of every binder's roots (`Index::of(&store::list(..))`, keyed by the record's `path_key`) and the linked worktrees Task 3's reader found. `resolve(start, tab_binder, home)` is PB3's rule and gives `Member { binder (None: rule 4, the store's `implicit`), via, worktree? }`; `pass` resolves the live tabs and returns only the ones that changed (Task 4's `membership` message).
- **How it plugs into the record:** `store::save`'s `live_in(key)` is `index.live_in(key, live, home).is_some()`: the live tab that is in the binder through that root (rule 2, or rule 3 through a worktree of it), never one there by its own binder (rule 1). `empty`, `too_many`, `taken` and `move` are the store's (W-A); the matrix's M11–M13, M15 and M16 run through `store::save` in a scratch `state.db` with membership as `live_in`. (Before W-A's types landed, a local `check_save` did the same; it is gone.)
- **Lookups walk the folder's ancestors** in a map of root keys, so a resolve costs the folder's depth, not the number of roots: M17's pass over 64 × 16 roots and 64 tabs takes about 0.37 ms in a debug build (best of 20), under its 1 ms.
- **Rule 3 places a worktree as the main checkout's same folder would be,** by rule 2: a monorepo's worktree at `pkg\ui\src` goes to the `ui` binder, its top to the monorepo's. A worktree inside a root (Claude Code's, inside its repository) is the worktree's, not the root's, unless the root is itself inside the worktree. A bare repository's worktree has no main checkout, so rule 3 cannot place it (rule 4).
- **The adapter seam:** `agents::WorktreeHome` (with `NoHome`), and Claude's `worktree::worktree_home` (`Homes`): `<repo>\.claude\worktrees\<name>`, or a folder in it, gives `<repo>`, its folder and its name; any case, the innermost if nested. The caller passes it for every tab, shell or Claude: a shell in Claude's worktree folder is in that worktree too.
- **Rule 1 is only the binder a tab was opened from or moved to.** A binder found by rules 2–4 is not the tab's own, so it follows the roots as they change (M9, M11). Task 4 keeps the two apart in `tabs.binder_id`.
- **Tests:** `tests/binders_matrix.rs`, M1–M18 but M14 (its unreadable `.git` file is Task 3's), each with its boundary (`apix`, the roots' parent, a sibling package, a relative folder, a pinned tab, a root that stays spelled another way); seen failing first against a stub (16 of 18; M8 and M16 expect rule 4). Unit tests for the ancestors, a drive root, and `worktree_home`.
- **Mutants, before W-A's types (all 11 killed):** the outermost root winning (M3, M6); the case-sensitive key (M2, M6, M12, M13, M15); rule 3 skipped (M4–M7, M12, M18); a moved tab re-resolved on a root change (M9); the adapter's rule on a plain `worktrees` folder (M4); a root claiming the worktrees inside it (M4, M5, M7); no live-tab check (M12); `move` ignored (M13); the agent's rule over a known linked worktree (M5); a forgotten tab binder still winning (M9, M10); no root cap (the caps test, now the store's own tests).
- **Mutants, on W-A's types:** see Task 3's note (run together).

### Task 3: Worktrees, read from the repository's files
**Files:** `binders/worktrees.rs`, `repo/watch.rs` (the git-folder filter gains `worktrees\`; `RepoHub::on_worktrees`; nothing else in the hub), tests.
**Built:** §2.3: the reader, its bounds, the hook, the 300 ms read, no timer while nothing is due.
**Tests:**
- fixtures made by sandboxed git: none; 4 linked worktrees, one locked, one detached, one deleted by hand (Missing), one Claude-made;
- the reader equals `git worktree list --porcelain` on each;
- a damaged `gitdir` is skipped and counted;
- 250 worktrees give 200 and `more: 50`;
- a real watch: `git worktree add` heard once per burst;
- S1's snapshot of `.git` byte-identical across all of it.

**Mutants:** a file opened for writing; a missing worktree listed as present; `HEAD`'s ref read as detached; a read per event (no coalescing); a timer while idle. **Gates:** W7, W9. **1 h.**

**As built (2026-11-26, lane W-B):**
- `binders/worktrees.rs`: `list(common, home)` reads `<common>\worktrees\<id>\{gitdir, HEAD, locked}`, resolves a branch's commit from its loose ref, else `packed-refs` (read once per list), and checks each worktree's own `.git` file names its entry back. Every file is opened read-only with Rust's default sharing and read at most 4 KiB; `gitdir` may be relative (git's `worktree.useRelativePaths`). Past `record::MAX_WORKTREES` the rest are counted (`more`), not read; a damaged entry (empty, over 4 KiB, not a `.git` path, no or bad `HEAD`, a `..` ref, a `.git` file naming another entry) is skipped and counted (`unreadable`). `by_agent` comes from the adapter (`WorktreeHome::agent`, `"claude-code"`).
- `read_folder(folder)`: the nearest `.git` at or above it: `Main` (a folder, or a `.git` file whose git folder has no `commondir`: a submodule, `--separate-git-dir`), `Linked` (`commondir` resolved; the main checkout is the common folder's parent when that is `.git`; `None` for a bare repository) or `Unreadable` (M14: a `.git` file pointing nowhere). `Folder::linked()` is membership's `Linked`.
- **The hook,** as the radar's path hook: the filter gains `Filter::worktrees` (the common folder, relative to the watched folder) and `worktrees_change(rel)`, true for `worktrees`, `worktrees\<id>` and its `HEAD`, `locked`, `gitdir`; `RepoHub::on_worktrees` is told the common folder from the classify callback, on the watch thread. **The event's bits are not changed,** so such a change alone runs no status and the filter's existing assertions hold (`.git\worktrees\wt1\HEAD` is still dropped for the status). `Place::common_in` joins `git_dir_in` (one shared helper).
- **The reads:** `Coalesce` (pure: one read 300 ms after a repository's last notice, at most 1 s after its first; `deadline()` is `None` while nothing is armed) and `Reads`, its thread, started by the first notice, waiting with no deadline while idle (its counters: reads, timed and untimed waits). Task 4 may fold it into the binders' own thread.
- **S5s** now scans `binders/` too (seen failing with an `fs::write` planted in `worktrees.rs`); `store.rs`'s rusqlite writes are not file write calls. No new S-check: S3a already holds git's name to `git.rs`.
- **Tests:** `tests/binders_worktrees.rs` on scratch repositories made through `scratch_git` (the harness's guards): none, then 5 linked worktrees (plain with a commit, locked with a reason, detached, deleted by hand, Claude Code's) equal to `git worktree list --porcelain`, with refs loose and then packed, and `.git` byte-identical across the reads (S1's snapshot); a folder's repository and membership from it (M6's shape); 8 hand-made damaged entries (1 listed, 7 counted) and M14; 250 entries (200 + 50, and exactly 200 + 0); every file held open by the test allowing others to read only, still read the same; and a real watch (the hub with a stand-in for git that answers from the files): two `git worktree add --detach` and a `lock` came as 44 notices and gave **one** read 0.64 s after the burst's last command (W9 ≤ 1.5 s), a `lock` alone a read and no status, then no timed wait while idle. **`git::spawns()` is 0** at the end of every test: nothing in the binary runs git through `git.rs` (the fixtures' git is the test's own). Unit tests for `Coalesce`, the `Reads` thread, and the filter.
- **Mutants (all 20 killed, Tasks 2 and 3 on W-A's types):** a file opened for writing (the shared-access test); a missing worktree listed as present, `HEAD`'s ref read as detached, `packed-refs` ignored (the oracle); a read per notice and a timer while idle (the real watch); the backlink not checked (the damaged entries); no cap at 200; no main checkout from `commondir` (a folder's repository, the watch); the hub not telling a root watch's change, and `worktrees\` changes running a status (the real watch); the filter taking every `worktrees\` file (its unit test). Task 2 again: the outermost root winning, the case-sensitive key, rule 3 skipped, a moved tab re-resolved, a root claiming the worktrees inside it, `live_in` never finding a tab, `live_in` counting a pinned tab (M12), a drive root's key not trimmed (its unit test).

### Task 4: Wiring and the `binders` messages
**Files:** `binders/mod.rs` (owns the binders, the membership, the worktree lists; on the state thread for writes, its own small thread for reads), `session.rs` (membership at spawn and restore), `server.rs`, `crates/kaava-ipc/src/binders.rs`, `messages.rs` (`FEATURE_BINDERS`, its variants in their own blocks at the end of both enums), fixtures, contract tests; `tests/binders_e2e.rs`.
**Built:** §4: the watch, the coalescing (2 a second), `SaveBinder`, `SetBinderOpen` with §2.6's close (watches released) and the scoped restore answer, `MoveTab`, `ForgetBinder`, `WatchWorktrees`.
**Tests:**
- e2e with the fake Claude:
  - two roots, a tab each;
  - a third root added: one `binders` and no `membership` for unaffected tabs;
  - a worktree tab grouped;
  - close and reopen: the scoped answer holds exactly the binder's tabs;
  - a closed binder: 0 watches;
- W2's idle minute;
- a v1 client sees none of it.

**Mutants:** the whole membership list resent on every change; a closed binder still watched; reopen answering every session; the feature's messages sent to a connection without it. **1 h.**

**As built (lane W-A), in two commits:**

**The protocol, written first** (`crates/kaava-ipc/src/binders.rs`, `fixtures/binders_msgs.json`: 10 client and 19 server entries; `tests/binders_contract.rs`, both ways; `server_contract.rs`'s every-variant count includes them).
- §4's messages are as written. Every variant sits in its own block at the end of its enum.
- **`BinderRefusal` gains `unknown`** (no binder, or no session, of that id).
- **`SaveBinder`'s `move` is `take` in Rust,** since `move` is a keyword (`#[serde(rename = "move")]`).
- **`TabRecord` is unchanged** (no `binder` field). A tab's binder reaches the client through `membership`, restored sessions included. The supervisor keeps it across `save_layout` (Task 1), so a protocol-v1 client's save loses nothing.
- **Mutants (6, all killed):** `move` sent as `take`; a root's `missing: false` sent; the worktree counts optional (the test first missed it, and was split per field); the refusal words camel-cased; an unknown `via` read as `own`; the fixture left out of the every-variant count.

**The wiring** (`binders/hub.rs`; `server.rs`; `session.rs`).
- **`FEATURE_BINDERS` is listed last in `features()`,** with `state.db` only.
- **The hub owns the record's cache, the membership and the watchers.**
  - One thread, parked on a condition variable while nothing is due, so there is no timer when idle.
  - A change (a session started or removed, through `SessionManager::binders_on`, a hook called from `start_process` and the removal of an ended session) wakes it for one pass. The pass runs lane W-B's `membership::Index::pass` over every session, restored ones included, and makes rule 4's implicit binders.
  - Each watcher gets the whole list if it changed, and the entries that changed, one send per 500 ms at most. A new watcher gets the whole state at once.
- **The requests run on a blocking thread** (each waits on the state thread) and answer their connection only:
  - `save_binder` checks M12 with membership's `check_save` against the live tabs, then saves through `store::save`;
  - `set_binder_open` closes after the manager's `flush`, releases the binder's worktree watches and answers `binder_closed`. Opening answers `binder_state`: this connection's `load_state` client's tabs in that binder, and its restored sessions. Nothing is started;
  - `move_tab` sets rule 1. A move made before the tab has a row is written again after the next `save_layout`, so it outlives a restart;
  - `forget_binder` is refused while a live session is in the binder;
  - `watch_worktrees` reads with `hub::read_repo`, lane W-B's Task 3 reader (`worktrees::read_folder`, then `worktrees::list`; no git run). A root that isn't a main checkout gets no entry. It is read again when the repo watcher's `RepoHub::on_worktrees` hook fires, through W-B's `worktrees::Reads` coalescer (one read per burst). That only works for repositories a client watches (`watch_repo`). A closed binder takes no worktree watch. (Wired after merging binders-b at 8f3271b.)
  - Rule 3 from the repository's files: each session's folder is read once (`worktrees::read_folder(..).linked()`), and the result goes to `Index::with_linked`.
- **Decided while building** (a doubt for the morning):
  - **an implicit binder's folder is taken without asking** when it is added to a project (`store::save`), since it is nothing but the folder a tab was opened in. Only an explicit binder answers `taken`;
  - **a session in its implicit binder's own folder reads `via: own`,** not `root`.
- **For lane W-C's desktop** (its notes after bdf16a6):
  - **A closed binder's tab rows are the supervisor's.** The desktop's `save_layout` lists only the open binders' tabs. So when a client saves its tabs, `records::save_layout` keeps that client's rows that belong to closed binders and that it didn't list: they go after the listed ones, in their old order (`store::closed_rows_of`, `keep_closed_rows`). A row it does list is the client's, written once. An open binder's unlisted tab goes, as before.
  - **Closing pins the binder's tabs to it** (PB3's rule 1, `store::pin_tabs`) unless one was moved elsewhere. That is how the rows above are found, and a reopen after a relaunch finds them too. The tabs are resolved at the close itself, not taken from the last pass: under load, a tab started a moment before may not be placed yet, and the first full run lost one that way.
  - **The first answer to `watch_binders` comes from memory and `state.db` only,** because the desktop's launch waits on it. A new watcher's pass reads no session folder (rule 3's `.git` files). A session whose folder isn't read yet gets no implicit binder, since its folder may be a linked worktree's, and no entry. The next pass, after the 500 ms pace, reads those folders and sends what changed.
  - **Tests:**
    - `store.rs` unit test: a closed binder's tabs outlive a layout save without them.
    - e2e: close, save without the tabs, relaunch, reopen, and the tab is back.
    - e2e on a 20-tab state: the first `binders` and `membership` arrive in 1.0 ms (best of 3; asserted under 50 ms, each under 500 ms), with 0 folder reads before the answer and 20 after the pace.
  - **Mutants (7, all killed):**
    - the closed rows not written back;
    - the tabs not pinned at close;
    - an open binder's unlisted rows kept;
    - a listed closed row written twice;
    - the first answer reading the folders;
    - an unread folder given an implicit binder;
    - the unread folders never read after.
- **Implicit binders hold their own folder only** (the user's decision on question 2, after the first report; `membership.rs`'s `root_of`, `Index::of` carrying the record's `explicit`):
  - **Rule 2's inside and innermost match is for explicit binders' roots only.** An implicit binder (rule 4's, made for a tab's folder) holds exactly that folder. So a tab in `C:\Work\app` never joins `C:\Work`'s implicit binder: it gets one of its own, as a one-folder project does today (M19). Under an explicit root, the tab joins that binder (M20).
  - **Rule 3 follows the plan rather than the stricter reading** ("only when the main checkout's folder belongs to an explicit binder"). PB1 says "a repository's worktrees show under its project", and M7 says the same. So an implicit binder whose root is exactly the main checkout's folder holds that repository's worktrees, and any folder inside them (M21). An implicit binder of a folder inside the checkout holds none, and neither does a plain folder inside the checkout that is no worktree. If the stricter reading is wanted, it is one argument in `decide`: `root_of(&mapped, "")`, the mutant Q2-5 below.
  - **Matrix cases M19–M21** (`tests/binders_matrix.rs`, its own block). They fail on the old rule.
  - **`binders_e2e.rs` waits for the entries it expects** (`collect_entries`: until they come, bounded at 15 s, then 700 ms more) instead of a fixed 1.5 s window. Under the whole workspace's load, one run's pass came later than the window. The windows that assert nothing comes stay fixed.
  - **Mutants (5, all killed):**
    - the old rule (an implicit root holds every folder inside it);
    - the record's `explicit` not carried into the index;
    - an explicit root treated as exact-only;
    - rule 3 matched on the mapped folder instead of the main checkout;
    - rule 3 never for an implicit binder.
- **Tests (`tests/binders_e2e.rs`, 8, real shells, no Claude, every wait bounded):**
  - two roots with a tab each, then a third root: one `binders` and no `membership`; a fourth root (another tab's folder): that entry alone;
  - a shell in `api\.claude\worktrees\kaava-s03` is in Shop `via: worktree`;
  - a tab moved before its row exists stays after the roots change and after a restart;
  - close, then reopen: exactly the binder's tabs and restored sessions, and none started;
  - closing saves the screens first (a tab's output from just before is in its saved screen); a closed binder has 0 worktree watches and refuses a new one;
  - idle: no pass, no send, at most one wakeup in 3 s (a condition variable may wake once by itself; W2's minute is Task 10's);
  - a new watcher is sent the whole state at once;
  - a connection that never watched is sent nothing;
  - the refusals `taken` (naming the binder), `live_tab` (a folder, and Forget), `unknown` and `missing`;
  - eight spawns are coalesced to at most one message per 500 ms.

  `server.rs`'s feature-list test gains `binders` (the only existing assertion changed).
- **After the merge of binders-b:** one more e2e test. A shell in a linked worktree outside the repository is `via: worktree` with its branch (M6, from its `.git` file). `watch_worktrees` lists it. A `git worktree add` by the test's own sandboxed git is sent again. 3 more mutants, all killed: rule 3's linked worktrees not given to membership; the repo watcher's change not passed on; M12 not checked through membership.
- **Mutants (17, all killed):** the whole membership resent; a closed binder still watched; reopen answering every session; every connection made a watcher; no pace; a 200 ms timer while idle; rule 1 ignored; a move lost at the layout save; no implicit binder; `own` said `root`; binders listed without `state.db`; M12 unchecked; Forget ignoring a live session; a new watcher not sent the state (it survived at first, and the idle test gained the late watcher); an implicit binder's folder answered `taken` (`store.rs`'s new test); the reopened binder's tabs unfiltered; no flush before close.

### Task 5: The desktop's model
**Files:** `apps/desktop/src/state/projects.ts` (a project is a binder; implicit ones keyed as today; `ProjectInfo` gains `binder`, `roots`, `explicit`), `state/store.ts`, `state/persist.ts` (PB10's `binders`; an explicit binder's entry moved from `projects` once), `restore.ts` (`planRestore` scoped to one binder's tabs), `main.ts` (`enterProject` → `enterBinder`; the tab's project from `membership` when the feature is listed, else by folder as today), `protocol.ts`; tests.
**Built:** the store side of PB1–PB4, PB8 and PB10; the scoped restore; moving a tab.
**Tests:**
- `projects.test.ts`: existing cases unchanged, plus binders;
- `persist.test.ts`: an old record reads as before; an explicit binder's layout round trip; the one-time move;
- `projectlayouts.test.ts`: each binder's split parked and back; a switch fits only the panes on screen;
- `relaunch.test.ts`: W5's equality;
- `restore.test.ts`: the scoped plan spawns no Claude.

**Mutants:** membership ignored (the folder used); an implicit binder's layout moved; the one-time move run twice; reopen restoring another binder's tabs; a switch refitting hidden tabs. **1.5 h.**

**As built (lane W-C, Task 5):**
- **Where it lives.** Main JS had 0.23 KB of room (179.77 of K7's 180), so the model and its glue are a lazy chunk, `Binders` (`apps/desktop/src/binders/`: `proto.ts`, `model.ts`, `Binders.ts`; 3.3 KB), loaded only when a welcome lists the feature. The main bundle keeps the handles (`binders/lazy.ts`), the store's `binders` view, `Projects.bind` (a binder's primary folder and name), the status model's `moved` event, `LayoutRecord.binders` kept as it came, and a few lines in `main.ts`.
- **Room made for it**, the same behaviour otherwise:
  - the recovery brief is drawn from a chunk of its own (`Brief`, 0.9 KB), loaded when the first brief comes; it is now a dialog that takes the keyboard and closes on Esc, giving the keyboard back to the terminal (DESIGN §8);
  - the breadcrumb's ▾ (`ProjectMenu`) moved into the binders' UI chunk `BinderUi`.
  - Main JS 179.58 KB (−0.19), first load 185.30 KB (−0.18).
- **Keys.** An implicit binder is keyed by its primary folder's key, as a project is today; an explicit one by `binder:<id>`. Making one explicit re-keys its tabs, parked split, preset, last tab shown and expanded row once.
- **The welcome waits** for the first `binders` and `membership` (at most 2 s, `READY_MS`) before `load_state`/`list`, so every tab is made in its binder's project and every kept split finds its tabs.
- **Messages.** The main bundle's parser does not know them: a control frame it refuses goes to the chunk, which checks it whole. A value import of `protocol.ts` from a chunk made the build split Preact's hooks out of the main bundle, so the chunk checks sessions and tabs with its own copy of the rules.
- **Fixtures.** Until lane W-A's `crates/kaava-ipc/fixtures/binders_msgs.json` lands, `binders/provisional_msgs.json` stands in, written from §4. Choices made there for W-A to confirm: snake-case `type`s; `save_binder.primary` is a path; `binders[].roots` has at least one.
- **A tab moved** by membership leaves any parked split of another project and takes its state and alerts with it. One on screen leaves the split shown and is followed into its project.
- **PB10.** On save, `projects` keeps the implicit binders' entries and `binders[<id>]` takes the explicit ones' (with `shown`), every binder's `expanded`, and the closed binders' own layouts. On load, an explicit binder with no preset or split under `binders` yet takes its folder's entry: the one-time move. An entry it already has is never overwritten.
- **Tests:** `binders/proto.test.ts`, `binders/model.test.ts`, `binders.main.test.ts` (the gate and its bound, grouping, moves, the one-time move, W5's saved-equals-restored, a switch that fits only its panes and publishes nothing, a closed binder that costs nothing), `projects.test.ts`, `persist.test.ts` and `brief.test.ts` extended. 21 mutants: 19 killed. Two are equivalent:
  - the one-time move's merge order: the fields are disjoint by its guard;
  - a closed binder listed among the open keys: only open binders are bound, so it has no row anyway.

### Task 6: The sidebar, the menu, All projects…
**Files:** `ui/Sidebar.tsx` and `ui/ProjectRow.tsx` (the row's chevron and the nested lines only), `ui/BinderMenu.tsx`, `ui/AllProjects.tsx`, `ui/binders.css` (the lazy chunk `binders`, through `adoptCss`), `ui/Header.tsx` (the breadcrumb's root), the tab's ⋯ menu (Move to project ▸; its rows in `state/store.ts`'s menu model, drawn by `ui/TerminalStrip.tsx`), the **+** menu (New Claude tab in ▸, New terminal in ▸); tests.
**Built:** §2.4, PB9 and PB11's **+** rows. Drag a tab onto a row to move it.
**Tests:**
- the row's words and counts summed over roots and worktrees, with §7a's precedence;
- the chevron only when there is something under it;
- collapsed by default, and the state kept;
- the menu's rows and refusals said;
- **New Claude tab in ▸ api** spawns exactly `('claude')` in `api`'s folder (E14);
- Ctrl+1…9 over binders;
- K6 with 6 binders expanded;
- no motion (K11's lint).

**Mutants:** a binder's counts from its primary root only; the chevron always shown; the spawn in the primary root whatever was chosen; the chunk loaded at start (it loads on the first menu, chevron or All projects…). **Gate:** W11. **1.5 h.**

**As built (lane W-C, Task 6):**
- **The UI chunk `BinderUi`** (3.0 KB, its CSS `binders/binders.css` through `adoptCss`) holds:
  - the breadcrumb's ▾ with All projects…;
  - the row's menu: Add folder to project… (the sidebar's path box), Rename…, Remove folder ▸, Make primary ▸, New Claude tab in ▸, New terminal in ▸;
  - All projects…;
  - the nested lines;
  - the + menu's rows for the other folders;
  - the tab ⋯ menu's Move to project ▸.
- **What the main bundle draws:**
  - the row's "N folders · …" line;
  - the chevron;
  - the sidebar's All projects… (N closed);
  - the breadcrumb's "/ web";
  - one overlay kind (`part`) for the chunk's popovers.
- **The chunk loads** on the first menu, chevron or All projects…. The sidebar's right-click and drop handlers are the model chunk's. Main JS 179.95 KB, main CSS 45.67 KB (+0.16).
- **The row's menu opens on a right-click** on the row; the ⋯ on hover is not built. A refusal is said in the popover that asked; `taken` offers Move it here. Remove folder ▸ marks the folder of a live tab, and a click on it says why and sends nothing.
- **The nested lines render again only on their own signals**, never on a project switch: Preact's signals skip a component whose props are the same.
- **Not built:** Ctrl+1…9. It was never built for projects either (DESIGN §9 lists it), and it would take keys from the PTY in `keyhandler.ts`.
- **Tests:** `binders.ui.main.test.ts`:
  - the row's states and counts summed over roots and the worktree;
  - the chevron only with something under it;
  - collapsed by default, with the chunk loaded only then;
  - the menu's rows and saves, with `taken` and Move it here, Remove folder's refusal, and the supervisor's refusals said;
  - New Claude tab in ▸ web spawning exactly `claude` in `web` (E14), and the + menu likewise;
  - Move to project ▸ and a drop;
  - K6 with 6 binders of 3 folders expanded (≤ 1 500 nodes);
  - a switch rendering no nested line.
  15 mutants: 14 killed. One is equivalent: a custom `shouldComponentUpdate` returning true, since Preact's signals already skip same-props renders. The lines are a plain function component now.

### Task 7: Close and reopen
**Files:** `ui/CloseBinder.tsx` (in the chunk), `main.ts` (close: `flush`, then `set_binder_open false`; reopen: the scoped restore), `ui/ResumeAll.tsx` (in the chunk); tests.
**Built:** §2.6: the popover, Keep them running, End them and close, reopen, Resume all with its list and one Phase 1 `resume_agent` at a time.
**Tests:**
- close with no live tab: closed at once;
- with live tabs: the popover names them; Keep sends nothing; End ends each one and then closes;
- reopen restores the tabs and the layout, with Claude tabs ended (0 `claude` spawned until a click);
- Resume all: the confirmation lists each; one refused (live elsewhere) is said and the rest go on;
- W4's mark.

**Mutants:** close ending tabs without the click; reopen starting `claude`; Resume all in parallel (two at once); a refusal stopping the rest; no flush before close. **Gate:** W4. **1 h.**

**As built (lane W-C, Task 7):**
- **Close project** is the row menu's last row.
  - **No live tab:** the desktop sends `flush`, and on `flushed` it sends `set_binder_open false`. The supervisor flushes again itself (lane W-A).
  - **With live tabs:** the CloseBinder popover names each tab by its chip, title and state, Working first. Keep them running has the focus and sends nothing. End them and close closes each tab as its close button does, then waits for them to end (`END_MS`, 5 s at most) and closes. One that doesn't end keeps the project open and says so.
  - **On `binder_closed`:**
    - another project is shown first;
    - the binder's preset, split, tab shown and expanded row are kept (`closedLayouts`, saved under `binders[<id>]`);
    - its tabs leave the desktop: detached, not killed.
- **Open** is in All projects…: `set_binder_open true`. `binder_state` runs Phase 1's `planRestore` for that binder alone (`first: false`, no tab ids, nothing pending), in the restore mode chosen:
  - its tabs are made in its project, in order, with its layout (`restoreLayout`);
  - a shell is continued with `reopen`, 100 ms apart;
  - a Claude tab comes back ended. The glue never carries out a plan's `spawn`.
- **Resume all (N)** is offered once, as a popover over the strip when the reopened binder has ended Claude tabs, rather than a button in the strip: a strip button would have cost main bytes. It lists each conversation, and one click resumes them one at a time through Phase 1's `resume_check`. The next goes on that one's `resumed` or `resume_refused` (main.ts shows the refusal, a fork offered when it is live elsewhere), or after 10 s.
- **W4's mark:** `kaava:reopen`, from the click on Open to the next frame after the tabs are made.
- **Main JS 179.98 KB.** The main bundle gained only the host's five functions and one call, `told(m)`, for `flushed` and the Resume answers.
- **Tests:** `binders.close.main.test.ts` (8) and `restore.test.ts` (2 scoped cases). 18 mutants: 17 killed. One is equivalent: `claude` put in the plan's `pending`, since the glue never spawns what a plan asks.
- **At a relaunch,** the desktop leaves a closed binder's sessions out of its restore (`Binders.ts` `open`, by membership). They get no tab, and the first restore never removes them as sessions no saved tab names. They wait for the reopen.
- **A doubt for lane W-A:** the desktop's `save_layout` no longer lists a closed binder's tabs, and the supervisor must keep their rows for `binder_state`.

### Task 8: Several folders in one Claude; Mission Control and the Build Map chip
**Files:** the tab's ⋯ menu (`state/store.ts`, `ui/TerminalStrip.tsx`: Give this session the project's other folders…), `state/composeLogic.ts` (the `/add-dir` lines as a composer fill), `ui/MissionControl.tsx` (one row per binder, a sub-line per other root with a plan), `ui/Header.tsx` (`PlanChip` from the primary root); tests.
**Built:** PB11's composer fill (offered for a linked, Idle Claude tab in a binder of more than one root; nothing sent until Enter); PB13's Mission Control grouping.
**Tests:**
- the fill: one `/add-dir` line per other root, quoted when the path has spaces; offered only when Idle; nothing sent;
- Mission Control's rows by binder, with §7a's order kept;
- the chip from the primary root only.

**Mutants:** the fill sent on choosing; offered while Working; the primary root among the lines; a binder's second plan lost. **0.75 h.**

**As built (lane W-C, Task 8; desktop only):**
- **Room for it.** The Spy's feed (`spyFeed` and its helpers) moved from `spy.ts` to a chunk of its own, `spyFeed.ts` (0.96 KB), loaded with the first `spy`; every `spy` waits on that one promise, so their order holds. Main JS fell to 179.30 KB.
  - Preact's `batch` is handed in from `main.ts`. A lazy chunk that imports `@preact/signals`, or `protocol.ts`, makes the build split Preact's hooks out of the main bundle (`k7.test.ts` holds that).
- **Give this session the project's other folders…** is a row of the tab's ⋯ menu (the UI chunk's `MoveTo` part). It is offered for a live, linked Claude tab that is Idle, in a binder of more than one folder, while the composer is wired.
  - Choosing it opens the composer to that tab with one `/add-dir <path>` line per folder but the tab's own (a worktree's tab counts as its repository's), quoted when the path has a space (`model.ts` `addDirLines`).
  - Nothing is sent until Enter (MC2). Kaava adds no flag.
- **The Build Map chip.** `state/plans.ts` took a `plan` by its folder's key, so an explicit binder's chip and map had none. It now finds the project watching that folder, so the chip is the primary folder's plan, whichever folder the shown tab is in.
- **Mission Control.** It has one row per binder, as the sidebar does. Each other folder with a plan has a sub-line: "└ web · Phase 1/2 · 0/1", in the Build Map chunk. Those folders are watched through `plans.more` (the binders' glue gives each open binder's other folders), each by its folder's key.
- **Tests:** `binders.plan.main.test.ts` (4), `model.test.ts` (`addDirLines`), `spy.main.test.ts` (a `spy` through main.ts, in order) and `spy.test.ts` (one batch). 12 mutants: 11 killed. One is equivalent: the binder's folder count check, since a one-folder binder gives no lines and so no row anyway.

### Task 9: The resumed isolated session, and the tab's worktree marker
**Files:** `session.rs` (`SessionInfo.worktree` for a tab whose folder is a linked worktree: name and branch from §2.3), `main.ts` (the marker from it), tests.
**Built:** Phase 1's "Deferred" row: a Resume of an isolated tab lands in its repository's binder (M7) and shows "own copy · <branch>".
**Tests:** e2e with the fake Claude: an isolated tab ended, then resumed: same binder, marker shown, argv exactly `[claude, "--resume", <id>]` (E13). **Mutants:** the marker from the old tab only (lost after a relaunch); the resumed tab in a new project. **0.5 h.**

**As built (2026-11-27, lane W-B; the supervisor's side):**
- `binders::worktrees::marker(folder)`: the worktree marker of a tab that starts in a linked worktree: its folder's name and the branch its `HEAD` names (`(detached)` when detached), read from the files; before the `.git` file exists, Claude Code's folder rule (`worktree-<name>`); `None` elsewhere.
- **`resume_agent`** (Resume, Fork and Choose alike) gives the fresh tab `SessionInfo.worktree = marker(the checked folder)`, through a new last argument of `spawn_linked` (`None` at its three other callers). So the marker is there from the spawn: kept in `state.db` as an isolated session's is, the radar sees the tab in its own copy, and the desktop's existing marker ("Own copy … on branch …", `main.ts`) shows it. A resume that relocated to the main checkout gets none. The marker is the folder's, never the old tab's: a plain Claude tab opened in a worktree carries none, and its resume does.
- **At restore** a kept marker is read again from the tab's folder while that is still the worktree it names, so a worktree of the user's own git keeps its real branch after a relaunch; otherwise Claude Code's naming, as before (an isolated session's own tab starts in the repository, so its restore is unchanged).
- **Membership** of the resumed tab is M7: its start folder is the worktree's, so rule 3 puts it in its repository's binder (the wiring that sends it is Task 4's).
- **Not done here:** "Give `SessionInfo.worktree` to every tab whose folder is a linked worktree" (a plain new tab or shell): today's tests and the radar read `worktree` as "an isolated session", so only resumed tabs get it; membership's `worktree` carries the fact for every tab (Task 4 can send it).
- **Tests:** `tests/binders_resume_e2e.rs`, the real supervisor and the fake Claude in a `scratch_git` repository: "New isolated session" (the fake makes and enters `.claude\worktrees\<name>`), ended, its folder made a real linked worktree on `worktree-<name>`, resumed: argv exactly `[…, "--resume", <id>]`, its folder the worktree's, its marker `{name, worktree-<name>}`, membership Shop via `worktree` (from the files, and from the adapter's rule alone); a plain Claude tab in the user's own worktree `fix` outside the repository: no marker, its resume `{fix, fix}`, Shop via `worktree`; both tabs saved, the supervisor stopped and started: both markers back, `fix`'s branch from the files.
- **Mutants (all 4 killed by it):** no marker on a resume (the code before this task); the marker from the old tab only; the restore naming the branch by Claude's rule only; the marker's branch by Claude's rule, not the files. "The resumed tab in a new project" is membership's (M7's mutants, Task 2).

### Task 10: Gates, docs, hands-on
- W1–W12, 4 rounds, alternated.
- DESIGN §2 (the sidebar's binders), §4 and §7b ("saved per project" now per binder), §7a (summed over roots and worktrees), §13 ("As built"), §14 (the user's answers).
- `docs/ROADMAP.md`, and "As built" notes here.

**Hands-on (H-B1), with the user's real tabs, no new Claude prompts needed:**
- add a second folder to a project: one row, "2 folders";
- **+** in each folder;
- a `claude --worktree` tab under its repository, then ended and resumed: still there, with the marker;
- move a tab to another project, relaunch: it stays;
- close a project with a live shell: asked; Keep; then End and close; reopen: tabs, screens and split back, the Claude tab ended with Resume;
- Ctrl+1…9;
- the `/add-dir` fill, sent by the user.

**1.25 h** (+ ~1 h wall clock of measuring).

---

## 7. Size, order and parallel work

| Task | What | Agent hours | Depends on | Lane |
|---|---|---|---|---|
| 0 | baseline, `binders` load | 0.75 | main at the branch point | W-A |
| 1 | the record | 1 | — | W-A |
| 2 | membership, matrix | 1 | 1's types; the radar's `path_key.rs` (built) | W-B (pure) |
| 3 | worktrees from files | 1 | the repo watcher (built) | W-B |
| 4 | wiring, messages | 1 | 1, 2, 3 | W-A |
| 5 | the desktop's model | 1.5 | 4's fixtures (written first, in 4's first hour) | W-C |
| 6 | sidebar, menu, All projects… | 1.5 | 5 | W-C |
| 7 | close and reopen | 1 | 4, 5 | W-C |
| 8 | `/add-dir` fill, Mission Control, chip | 0.75 | 5; the composer (built) | W-B, after 3 |
| 9 | the resumed isolated session | 0.5 | 2, 4 | W-B |
| 10 | gates, docs, hands-on | 1.25 (+ ~1 h wall clock) | all | last |
| | **Total** | **≈ 11.25** | | |

- **Three parallel worktrees:**
  - **W-A** (the supervisor's data and wiring: 0 → 1 → 4);
  - **W-B** (pure model and reads: 2 → 3 → 9 → 8);
  - **W-C** (the desktop: 5 → 6 → 7, from 4's fixtures).

  With three agents, about **5 agent hours elapsed** before Task 10.
- **Runs in parallel with** the quiet measuring round's other plans, except that Tasks 0 and 10 need the quiet PC (serialized with the other plans' measuring).
- **Merge friction:**
  - `messages.rs` and the fixtures (append-only blocks);
  - `repo/watch.rs` (one filter entry and one hook, as the radar's);
  - `main.ts`'s project switch, which the radar's strips and the Build Map's chip also touch;
  - the migration number, the next free one when Task 1 lands.

**Human checkpoints:**
- **H-Q:** the questions below, before Task 5 (the word, one folder one binder, close's default).
- **H-B1:** the hands-on round (Task 10). No real Claude prompts are needed; a Resume in it uses an existing conversation, with the user's OK.
- **Measuring windows:** Tasks 0 and 10 need a quiet PC (about 1 h each).

---

## 8. Risks

1. **A tab lands in a project the user didn't expect** (a folder inside two roots, a worktree outside the repository). *Mitigation:* PB3's fixed order with the tab's own binder first; Move to project ▸; the matrix's 0-wrong gate (W6); the reason shown in the tab's tooltip ("In Shop: a worktree of api").
2. **Path identity on Windows** (case, `\\?\`, 8.3 names, subst and mapped drives, junctions). *Mitigation:* CR4's keys. Subst and mapped drives are not resolved (M16), so the same folder through two drive letters is two keys; the docs say so. Kaava never follows a junction to decide membership.
3. **Reading git's own files** could break with a future git layout. *Mitigation:* only documented files (`gitdir`, `commondir`, `HEAD`, `locked`); the test oracle `git worktree list --porcelain` runs on each fixture; an unreadable entry is counted, never guessed.
4. **A root's folder is renamed or deleted.** *Mitigation:* the root shows **Missing** and keeps its place; nothing is removed by itself; Remove folder is a click.
5. **Sidebar clutter** against "calm by default". *Mitigation:* one row per binder, collapsed by default; worktrees shown only with a tab in them; the rest in All projects….
6. **The CSS budget.** Main CSS is at 49.7 of 50 KB. *Mitigation:* everything but the chevron and indent in the lazy chunk (W11).
7. **Claude Code moves its worktrees** from `.claude\worktrees\`. *Mitigation:* rule 3 (the `.git` file's `commondir`) finds any standard linked worktree once it exists; the adapter's rule only covers the first moments.
8. **Two clients change binders at once** (kaava-native later). *Mitigation:* the supervisor owns the records, the last write wins per binder, and every client is sent the whole list on each change.
9. **Close's "End them" ends an agent mid-turn.** *Mitigation:* the popover names each tab with its state; Keep is the default; Working tabs are listed first.

## 9. Deferred

| What | Why | Where |
|---|---|---|
| Export and import of a binder file | sharing and moving PCs; must never be written into a worktree (N6) | after the hands-on, if asked |
| "Open a VS Code workspace…" (read `folders[]` from a `.code-workspace`) | cheap, but no one has asked | with export |
| A binder in its own window | one window today; Windows Terminal's named windows are the model | with multi-window |
| A launch profile per binder | the roadmap's launch profiles | that step |
| Setup, run or teardown scripts; shared `node_modules` links | Kaava runs nothing by itself (N6, N15) | not planned |
| Removing worktrees | the mutating wrapper and the safe-remove flow (N9, N10) | with the repo-safety mutating work |
| Binders synced across PCs | a server feature | the Pro idea, undecided |
| Membership for other agents' worktree folders | their adapters | the adapters step |

---

## Questions for the user

1. **The word in the UI:** keep **Project** everywhere, with "binder" only in the code and these docs (PB1). *Recommended: yes.* Every tool surveyed says project, and so does DESIGN.
2. **Every project is a binder;** one-folder projects are made by themselves, as today (PB1). *Recommended: yes.* Nothing changes until you add a folder.
3. **One folder, one project,** with nested folders allowed and the innermost winning (PB4). *Recommended: yes.* A folder in two projects would make "which project is this tab in" a guess.
4. **Worktrees under their repository's project,** read from the repository's own files, with no git run; never made or removed by binders (PB5). *Recommended: yes.* This is how Zed, Orca and Paradev show them.
5. **Kept in Kaava's state only,** never as a file in a repository; an export to a folder you choose, later (PB6). *Recommended: yes.*
6. **The project's name is stored plain,** like its folder paths, not sealed. A sealed value expires with its 7-day key, and a name must outlive that (PB6). *Recommended: yes.*
7. **Closing a project with running tabs asks,** and keeps them running by default; nothing is ended without your click (PB7). *Recommended: yes.*
8. **Reopening:** Claude tabs come back ended with Resume each, plus one **Resume all (N)** that lists the conversations first and resumes them one at a time through the usual checks (PB8). *Recommended: yes, with the list.*
9. **Several folders in one Claude session:** Kaava never adds `--add-dir`; it offers the composer filled with `/add-dir` lines for you to send (PB11). *Recommended: yes.*
10. **No setup or teardown scripts, no shared `node_modules` links,** unlike Paradev, Conductor and Orca (PB13). *Recommended: yes* (not planned).
11. **Mission Control and the Build Map:** one row per project, a sub-line for each other folder with a plan; the header chip from the main folder's plan (PB13). *Recommended: yes.*

**Decided 2026-11-27** (the user, answering the list): every question takes its recommended answer. The desktop lane (W-C: Tasks 5-7) may start.
