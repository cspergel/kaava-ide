# Run plan…: one guided walkthrough (as built, 2026-11-30)

> **Superseded the same day by the two doors** (the user, after a real run: "2 entryways with customization after"). The four-step wizard and the interview brief are gone: **New project** (name, parent folder, plan → Go) and **Existing project** (Map it, Resume, Use this plan… → Go), with Smart / architect Opus / leeway Goal applied and shown in one line (Customize… before, "Change how it runs…" in the Chief of Staff panel after). The brief is autonomous (no interview; only real blockers, one question at a time). Code: `ui/Walkthrough.tsx`, `ui/WalkWatch.tsx`, `ui/RunOptions.tsx`, `state/walkthrough.ts`, `state/runDefaults.ts`. The trust hold, the once-only send and the Watch view below still hold.

The user, after first real use: "too complicated … open an existing project, set up my team and go based on plan, then control from phone or remote or desktop with seeing my agents work. Same for a new project." Then: "make it simple with a walkthrough. It should just lead you to each step no matter what." This is that walkthrough, the same for an existing and a new project.

## Entry points

- **Run plan…** under the current project's row in the sidebar, on the empty screen (and on the first-run screen), and first in Start (Ctrl+Shift+S).
- **New project…** ends by opening the walkthrough at its Plan step on the new folder, with the plans it copied in chosen (it no longer opens a Claude tab or the Chief of Staff sheet itself).
- A **Plan running** chip replaces Run plan… on a project whose plan runs; it reopens the walkthrough where it is.

## The steps (each one screen: a big title, a sentence of help, Back, Next; "Step 2 of 4")

1. **Project:** the current project preselected; another from the list; New project… or Add a folder….
2. **Plan:** the plan files found (`plan_find`, below; with an older supervisor the planning survey's files), newest preselected with its title and first lines; or **Pick a file…** (read in the page, at most 48 KB, sent with the brief); or **Type the goal**. None found: said, with pick or type offered.
3. **Team:** **Recommended for this project** (marked; the default), **Smart**, **Pick it myself** (Team Builder, or a saved team), **Solo**; one line each with its rough token cost; the architect (Opus or Fable, Opus by default) under the first three. The suggestion is `suggestTeam` (state/walkthrough.ts), local rules, no model call: the plan's tasks and phases (counted by the supervisor from headings and checkboxes), the folder's file count, extensions and top folders, a UI, mockups. A small plan in a small folder: Solo; up to 8 tasks: 1 lead; else a lead per area (backend or core, UI, tests) and an architect when it is large.
4. **How much it asks:** Ask, Plan, Goal (default: "stops only for real blockers"); then the summary card of the four choices and **Start ▶**.

## Start (the user's click is the send)

- Opens a Claude tab in the project folder: `claude`, exactly as the + menu starts it (no `--worktree`: a worktree lead in a folder Claude hasn't trusted exits at once, the Chief of Staff plan's B1; the implementers isolate in their own worktrees as that plan's agent files say).
- While that tab is **Needs you** before it was ever ready (Claude's first-run trust question), the walkthrough shows **Approve this folder in Claude** with **Show that tab**, and waits. Kaava never answers it.
- Once the tab is **Idle**, the brief (`briefFor`: the Chief of Staff's interview prompt with the plan as its brief, then the team and the leeway; Solo: a plain prompt) is sent **once** as a `compose` with `hold` (the supervisor's own rules type it). The Chief of Staff's links follow: `set_cos_folder` with the leeway, the lead tab (`cos.setLeads`), and the sheet's draft at the interview (`cosDrafts`).
- Claude exits first: **Claude stopped** with Retry. "Claude Code CLI not found": **Claude isn't installed here** with how to fix it, and Retry. The supervisor reconnecting: said.

## The Watch view (where it ends)

The project's agents (a click opens the tab), the live previews (the Peek grid, turned on once per run), the lead's line (working; needs you; a question for you with **Answer**; its brief held; ended with **Resume**), the Build Map line with **Open Build Map**, the Chief of Staff panel (`walkLink.cosPanel`, lane b's; until wired, **Open Chief of Staff**), and "Your phone shows this too. Pair it in Phone if you haven't."

## Protocol (additive, `welcome.features` `plan_find`)

`plan_find { path }` → `plan_found { path, files: [{ path, bytes, modified, title?, lines?, phases, tasks }], more?, repo: { files, capped?, exts?, top?, mockups? } }`. Read-only and capped (crates/kaava-supervisor/src/plan_find.rs): one walk of names and metadata (4000 entries, 6 deep; dot and generated folders not entered), the first 64 KB of the newest 16 plan files; no git. Plan files: `docs/plans/*.md`, `plans/*.md`, `PLAN.md`, `docs/PLAN.md`, `docs/BUILD-PLAN.md`, `*.plan.md` at the top or in `docs/`. The bridge refuses `plan_find`; the relay forwards no `plan_found`. Fixture: `crates/kaava-ipc/fixtures/plan_find_msgs.json`.

## Budgets

`Walkthrough` chunk 8 KB, `WalkWatch` 4 KB (K7). Main JS grows by about 0.5 KB.
