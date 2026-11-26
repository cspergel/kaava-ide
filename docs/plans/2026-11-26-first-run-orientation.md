# First-run orientation: implementation plan

> **For Claude:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task by task.

**Goal:** on Kaava's first launch, a short tour that can be skipped points at the five things worth knowing. Afterwards it costs nothing, and it can be reopened from Customize. **This is not a beginner mode.** The user said no to one, so nothing in the app changes shape for a new user. The tour only points at what is already there.

**The five stops** (each a small callout next to its target, never a modal):
1. **Projects** (the sidebar): "Each folder is a project. Its colour and word say whether it needs you." With no project yet, the callout points at **+** and **Browse…**, says "Add your first project", and waits for it, so the tour fits the user's own first project.
2. **Tabs and panes** (the tab row and Split): "Each terminal is a tab. Drag a tab onto the stage to show it in a pane; Alt+1…4 picks a pane."
3. **The status pill** (the header): the three words with their glyphs, drawn by the real `StateBadge` component: **Needs you** (an agent waits on you), **Done** (finished since you last looked), **Working**.
4. **The Agents rail and terminal chips:** "The numbered chips tie each terminal to its card and its agents."
5. **Customize:** "Theme, layout and terminal colours are here, and so is this tour."

The sources: DESIGN §1 principle 3 (calm by default; every hidden surface has a visible way in), §7 (the status vocabulary), §7b (chips, swapping), §10 (accessibility), §11 (the motion budget); the Kaava look plan's K2, K7 and K11; and the Spy plan's question 1 on the bundle budget.

**Constraints** (the user's), and how each is met:

| Constraint | How |
|---|---|
| **No work at all after it's dismissed** | The tour is a **lazy chunk**. The main bundle holds only a check of one setting (`tour_seen`, already in the `State` reply's `settings`) and the Customize row. Once the tour is dismissed, its module is never imported again: no listener, no observer, no timer. A test asserts the dynamic import is never called when `tour_seen` is set. |
| **Never covers the terminal while a session needs input** | No scrim, ever: the callouts are small and anchored to their targets. Before each stop is placed, the shown terminal's state is checked. If a session shown on screen is **Needs you**, a callout that would overlap any pane is placed outside the stage, or the tour **pauses** ("Paused while S02 needs you · Resume") until the state clears. The tour also never takes keyboard focus away from a terminal that needs you. |
| **Both themes, keyboard-accessible** | Tokens only (K11 lint): the callout uses `surface.3`, `shadow.3`, `edge.highlight` and the gold focus ring, as menus do. The callout is `role="dialog"` with `aria-modal="false"`, labelled "Kaava tour, 2 of 5". Focus goes to it when it opens and back to the terminal when it closes. Keys: **Enter** or **→** next, **←** back, **Esc** closes. With reduced motion, nothing moves; otherwise one 180 ms rise per callout, using opacity and transform only. |
| **Plays well with the user's first project** | Stop 1 adapts: with no project it points at + and Browse…, and continues on its own once a project opens (one `effect` on the projects signal, which lives only while the tour is open). The tour never opens a folder picker by itself. |
| **Minimal JS and CSS** | The main bundle gets **≤ 0.3 KB gzip** JS and **0 CSS** (the callout's styles live in the chunk). The chunk is **≤ 2.5 KB gzip** JS including **≤ 0.8 KB** CSS. It reuses `Popover`'s placement (`rectOf`) and `StateBadge`. No library is added. |

**When it shows:** on a first launch only, meaning `state.db` was just created with no saved tabs and `tour_seen` is unset. An existing install, such as the user's own, doesn't get it on upgrade (question 1). It waits for the first paint and the supervisor's `State` reply, so it never delays startup (Phase 1's E4). It then opens one second after the window is shown and idle, and not at all if a session needs input then.

---

## Tasks

Conventions as in Phase 1 and the Spy plan: tests seen failing first, mutation-checked, existing tests' assertions unchanged, desktop runs with the scratch identifier, never the user's state.

### Task O1: The tour model (pure)
**Files:** create `apps/desktop/src/tour/model.ts` and `model.test.ts`.
**Built:**
- The five stops as data: an id, the target's `data-tour` selector, the words, and an optional "wait for" condition (stop 1's "a project exists").
- `next`, `back`, `close`, `pause` and `resume`.
- `place(stop, targetRect, stageRect, needsYou)`, which returns a placement or `pause`. A stop whose target is missing (for example the rail hidden in Focus) is skipped and never crashes.

**Tests:**
- The order of the stops.
- Stop 1 with and without a project.
- A missing target is skipped.
- `place` never returns a rect that overlaps the stage while `needsYou` is true.
- `close` ends the tour from any stop.

**Mutants:**
- An overlap allowed under Needs you.
- A missing target throws.
- Back from stop 1 goes to stop 5.

**0.5 h.**

### Task O2: The callout and the anchors
**Files:**
- Create `apps/desktop/src/tour/Tour.tsx` and `tour.css` (both in the lazy chunk).
- Add `data-tour` attributes to `ui/Sidebar.tsx`, the tab row, `ui/Header.tsx` (pill), `ui/Rail.tsx` and `ui/Customize.tsx`.
- Create `tour.test.tsx`.

**Built:**
- The callout: a title, one or two lines, "2 of 5", **Back**, **Next** (or **Done**) and **Skip tour**, plus a small pointer toward the target.
- Focus moves to the callout and comes back on close.
- Esc closes the callout.
- The pause line, shown when a session needs you.
- The placement is recomputed only on a window resize or a target's resize, through one `ResizeObserver` that exists only while the tour is open.

**Tests:**
- Run against the real `index.html` fixture (as `main.test.ts` uses): every anchor exists in the rendered app.
- The keyboard path end to end.
- Focus returns to the terminal.
- Under a Needs-you state the callout is outside the stage or paused.
- Both themes render with tokens only (K11's lint).
- No element is left in the DOM after close.

**Mutants:**
- Focus not returned.
- The observer left connected after close.
- The callout shown over a pane that needs you.

**0.75 h.**

### Task O3: First launch, dismissal and reopening
**Files:**
- `apps/desktop/src/main.ts`: the one-setting check and the dynamic `import('./tour/Tour')`.
- `ui/Customize.tsx`: a "Show the tour" row.
- The supervisor's `SetSetting` allow-list gains `tour_seen` (`crates/kaava-supervisor/src/server.rs` or wherever the list lives), with its contract test.
- `main.test.ts`.

**Built:**
- On a first launch, the tour opens as described above.
- Skip, Done or Esc writes `tour_seen` once through `SetSetting`.
- The Customize row imports the chunk on demand and runs the tour from stop 1, whatever `tour_seen` says.

**Tests:**
- With `tour_seen` set, the import is never called (a spy on the loader).
- A first launch (empty state, no setting) imports the chunk exactly once.
- Dismissal writes the setting exactly once.
- Reopening from Customize works after dismissal.
- An existing install with saved tabs and no setting doesn't open the tour (question 1).

**Mutants:**
- The import called eagerly.
- The setting written on every stop.
- The tour shown to an existing install.

**0.5 h.**

### Task O4: Gates and the hands-on check
**Gates:**
- **K2:** 0 chrome frames over 10 s, both with the tour open and idle on a stop and after it is dismissed.
- **K7:** main bundle +0.3 KB gzip JS and 0 CSS; the chunk measured alone at 2.5 KB or less.
- **K11.**
- **K3/E4:** startup isn't slower with the tour pending (the `startup` case).

**Hands-on (the user):**
- A fresh scratch-identifier install: the tour starts, stop 1 waits for Browse…, and the user's first project continues it.
- Partway through, a Claude tab hits a permission prompt and the tour pauses.
- Esc, then reopen it from Customize.
- Both themes.
- Keyboard only.

**0.5 h** + a short measuring run.

**Total: ≈ 2.75 agent hours.**
- O1 can start at once.
- O2 depends on O1.
- O3 can run in parallel with O2 once O1's data shape is fixed.
- O4 comes last.

The tour touches only chrome files that the Spy and master-controller plans also touch (`Rail.tsx`, `Header.tsx`, `Customize.tsx`), and only adds attributes. Merge it after them or before them; it's a trivial conflict either way.

**Human checkpoints:**
- The questions below.
- The hands-on check in O4.

---

## Risks

1. **A tour that nags.** *Mitigation:*
   - It shows once, only on a first launch.
   - Skip is on every stop.
   - It never reopens by itself.
2. **Callouts pointing at things that moved** (layout presets, a collapsed sidebar in Focus). *Mitigation:*
   - Targets are found by `data-tour` at each stop.
   - A missing target is skipped.
   - Tests run against the real rendered app.
3. **Cost leaking after dismissal.** *Mitigation:*
   - The lazy chunk.
   - The loader-spy test.
   - K2 measured after dismissal.
4. **Covering a session that needs the user.** *Mitigation:*
   - No scrim.
   - The placement rule and the pause.
   - Tested under a Needs-you state.

## Deferred

- **Tours for later surfaces** (the composer, the Build Map, Peek). Each can add a stop to the same model when it ships, and the tour stays at five stops or fewer by replacing, not adding.
- **Localization.** All UI text is English today.

## As built (O1–O3, 2026-11-25)

Built in `apps/desktop/src/tour/` (`model.ts`, `Tour.tsx`, `tour.css`, `gate.ts`), with the anchors, the Customize row and the supervisor's `tour_seen` setting. Decisions made while building, kept by the coordinator:

1. **"A project" for stop 1 is a folder the user opened** (`store.recent` not empty). A first launch spawns Claude in the home folder, which already shows in the sidebar, so "no project yet" can't mean an empty sidebar.
2. **The pause line has no Resume button.** It reads "Paused while S02 needs you" with Skip tour, and the tour resumes by itself once no shown session needs you. A Resume while one still does would have nothing safe to do.
3. **On a first launch the tour waits and retries each second** while a session needs you, rather than not opening at all. Otherwise Claude's first-run trust prompt would keep it from ever showing.
4. **Stop 3 points at the header's right side,** where the pill sits, not at the pill. The pill draws nothing while every session is idle.

Also as built:

- **What counts as a first launch:** nothing saved at all in the State reply (no tabs, window, layout or setting, `tour_seen` included).
- **Moving aside under Needs you:** each side is tried lined up with its target, then moved along that side clear of the stage (for example over the rail).
- **Where the Customize row shows:** only with a supervisor that keeps state, the only kind that can remember the tour was seen.
- **The callout's materials:** it reuses the menus' `.pop` class. Its rise is a CSS keyframe that replays because each stop is a new callout.

**Bytes** (tsc and `vite build`, gzip level 9, against main 0f89b93):

- **Main bundle:** +341 B JS and 0 CSS, about 34 B over the 0.3 KB budget. Vite's preload helper would have added about 0.7 KB more. It is replaced by a plain call in `vite.config.ts` (`kaava:no-preload`), which is safe because the app's one dynamic import has nothing to preload.
- **Chunk:** 3207 B gzip JS (6965 raw), CSS included. That is about 0.7 KB over the 2.5 KB estimate. The words are about 440 B and the CSS about 450 B; the rest is placement, keys and focus.

## Questions for the user

**Decided 2026-11-25:** the user accepted every recommended answer below ("Sure to your questions", in reply to "recommended ok"). Treat each recommendation as the decision.

1. **Existing installs:** show the tour once after the upgrade, or only on true first launches? *Recommended: first launches only.* You can open it from Customize.
2. **The five stops and their words** as listed. *Recommended: as written.* Should stop 2 mention Watch only, or keep to drag and Alt+1…4? *Recommended: keep it short; leave Watch only out.*
3. **Esc:** close for good, the same as Skip, or close for this launch only? *Recommended: for good* (reopen it from Customize). A tour that comes back is the nagging kind.
4. **The tour waits on stop 1** until a first project exists, rather than skipping ahead. *Recommended: wait, with Skip still there.* The other stops make more sense with a project open.
