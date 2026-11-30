# Change requests and mockups: "Change or add…" during a build, and mockups as the source of truth for the look (plan)

**Status:** planned 2026-11-28 on main `6e89e44`, for the two features the user agreed on that day. Nothing is built. The questions at the end each have a recommended answer, worded so that "yes" accepts it.

**Builds on:**
- `docs/plans/2026-11-28-chief-of-staff-teams.md` ("the CoS plan"): its rules R1–R6 (§0), the flow (§2), the formats (§3: plan v2, tickets, the fenced blocks, report lines), the leeway dial (§2.10) and its ack cards, the two-axis review (§2.6), and every "As built" section (the `{root}` placeholder, the lead's worktree as the read root, Load the team, answered acks, the bundle figures).
- `docs/plans/2026-11-27-review-cards-timeline.md` ("the review plan"): the expanded card, its popover beside the rail, honest-only (DESIGN principle 9), sealing and expiry.
- `docs/design/`: DESIGN §1 (principles), §6 (Peek's dark island), §7d (the Build Map, revisions banner); `compare/` and `tools/compare.py` (side by side, onion skin, difference, counts over time).
- `scripts/ui-perf.ps1` and `apps/desktop/scripts/ui-perf.mjs`: the harness that runs the app with no visible window and takes `Page.captureScreenshot` over CDP.
- The mockups in `planning docs/mockups/` (the gold Kaava base, `ChatGPT Image Nov 22, 2026, 11_53_13 AM.png`, and ten others).

## 0. Goal

### The user's context (2026-11-28)

> "it has been pretty amazing to build with markups from ChatGPT. The markups from Claude … seem to be lacking a little bit in comparison, but the build quality is better with Claude."

So the preferred workflow is: **outside mockups (from ChatGPT) are the source of truth for the look, and Claude builds to them.** Kaava makes importing mockups first-class rather than asking Claude to design.

### Two features

1. **"Change or add…" during a Chief of Staff build.** The user describes a new feature, a design change or a scope cut, attaches mockups, and Kaava fills a change-request prompt for the lead. The lead runs a mini re-plan: the mockups copied in, a spec revision, the tickets sorted (carry on, reopened, re-split, cancelled, added), in-flight implementers told, the touched parts of the context pack re-scouted. The Build Map shows the revision, waits where the leeway says so, and keeps a change history.
2. **Mockups as first-class inputs, and a closeness check.** Mockups come in at a goal's start or mid-build. The spec and tickets point at them by path, and every brief says the mockup decides the look. The review card gets a **side-by-side view**: the built screen next to its mockup, with the reviewer's notes on what differs. A similarity score comes later, optional, and only for what can honestly be measured.

This also covers the older "mockup tracking" idea (build against mockup, closeness over time). Kaava's own mockups are its first test case (§8).

### The rules (the CoS plan's §0, unchanged; every part below keeps them)

- **R1.** `claude` starts exactly as typed.
- **R2.** Kaava never types into a Claude tab. Every prompt is put in the composer, and only the user's Enter or click sends it.
- **R3.** The only writes into a project are the approved ones (the `effortLevel` key and `.claude/agents/kaava/`). **Kaava writes no mockup, shot, spec, ticket or plan into the project.** The agents do. Kaava's own files (the inbox and captures, §3.6–3.7) live in Kaava's data folder, never in the repo.
- **R4.** No mutating git. This plan adds no git call. (The one exception Kaava has, decided 2026-11-29, is New project's `git init` in the folder it just made: docs/plans/2026-11-29-new-project.md.)
- **R5.** No plugin is installed or relied on. No new Tauri plugin either: drops use Tauri's built-in drag-drop event, the picker a plain `<input type="file">`.
- **R6.** 0 idle wakeups, low CPU, estimates in agent hours.

## 1. What exists and is reused

| Piece | Where | Used for |
|---|---|---|
| The CoS sheet, its drafts per project, `{root}` | `ui/CosStart.tsx`, `state/cosPrompts.ts`, `cosDrafts` | the mockup drop at a goal's start; the button's second home |
| Plan v2, the frontier, the revisions banner, the timeline | `build_plan.rs`, `plan_watch.rs`, `state/frontier.ts`, DESIGN §7d | ticket states `reopened`, `cancelled`; the plan's `changes`; the revision diamond |
| The `cos` reader and watcher (non-recursive, `.md` and `.jsonl`, ≤ 2 builds a second, the lead's worktree as root) | `cos/watch.rs`, `cos/roots.rs` | three more folders: `mockups/`, `shots/`, the goal's `spec-revs/` and `changes/` |
| Report lines, `ReportKind` (`#[serde(other)]`), `Leeway::waiting`, ack cards, answered acks | `kaava-ipc/src/cos.rs`, `cosView.acks`, `cosView.isAnswered` | the change kinds and the look question (§3.4) |
| The `kaava-review` block reader (unknown fields ignored) | `cos/blocks.rs` | an optional `look` list (§3.5) |
| The two-axis review section, the review card | `ui/ReviewAxes.tsx`, the `ReviewCard` chunk | the Look row and its side-by-side (§2.6) |
| The role bodies, `{root}`, `LOOK_NOWHERE` | `fixtures/cos_roles.md`, `agent_files.rs`, `cosPrompts.ts` | "the mockup decides the look" in every brief (§4) |
| Composer fills and receipts | the controller plan, M1.1–M1.3 | every button here |
| Sealing, day keys, expiry, Clear all | Phase 1 Tasks 2–3 and 9 | captures kept sealed; the inbox's 7 days |
| The compare page's three views and counts | `docs/design/tools/compare.py` | the overlay's side by side, onion skin and difference (§2.6); the honest-score rules (§2.8) |
| The harness's windowless app and CDP capture | `ui-perf.ps1` (`KAAVA_HARNESS_WINDOW`, the perftest identifier), `ui-perf.mjs` (`Page.captureScreenshot`) | capturing Kaava's own app for its first test case (§2.7, §8) |

**New:**
- the **Change or add…** sheet (drop zone, picker, paste, screens, kind) and its prompt;
- the **inbox**: Kaava's staging folder for attached files, confirmed by hash once the lead copies them;
- the spec revision reader, frozen-revision check and change history;
- the mockup index and shot readers, and the pairing of shot to mockup;
- the **compare overlay** (side by side, onion skin, difference, notes);
- **Capture**: a loopback URL or a project file rendered by headless Edge with outside hosts blocked;
- the Look row on the review card.

## 2. The user flow, step by step

### 2.1 Mockups at a goal's start (the Chief of Staff sheet)

The sheet gains one optional row under Goal:

```
┌ Chief of Staff · my-app ─────────────────────────────────── ✕ ┐
│ Goal  [ add a settings page with themes ▌                    ] │
│ Mockups  ┌ Drop images or HTML here · [Choose files…] · Ctrl+V ┐│
│          │ ▣ settings.png   1536×1024 · 1.2 MB  screen [settings]││
│          │ ▣ themes.html    38 KB · self-contained  screen [themes]│
│          └─────────────────────────────────────────────────────┘│
│ Folder  docs/cos/settings-page/   Lead ① S01 (idle) ▾          │
│                                [Cancel]   [Fill the composer]  │
└────────────────────────────────────────────────────────────────┘
```

1. The user drops files (from Explorer), clicks **Choose files…**, or pastes an image (Ctrl+V) while the sheet has focus.
2. Each file is **staged** in Kaava's inbox (§3.6): Kaava copies it into its own data folder and hashes it. Nothing is written in the project. The row shows its name, size, pixel size (read from the file's header) and a **screen** name, prefilled from the file name as a slug and editable. Two files may share a screen (a desktop and a narrow variant: `settings`, `settings-narrow`).
3. **Fill the composer** puts the interview prompt in the composer as today, plus an **Attachments** paragraph (§4.1): each staged path with its screen and hash, and "read them during the interview; at Confirm, copy them into `{root}/mockups/`". The user presses Enter.
4. At **Confirm** (the questions panel), the Confirm text tells the lead to copy the files, write `{root}/mockups/index.md` (§3.3), and point the spec and the tickets at them. The lead does it in its own worktree.
5. When Kaava's watcher sees a file in `{root}/mockups/` with a staged file's size and hash, the row says **copied ✓ · mockups/2026-11-29-settings.png**, and Kaava deletes its staged copy.

### 2.2 "Change or add…" during a build

The button sits in two places: the Build Map's header when a CoS goal is open (Graph or Phases), and the CoS sheet's run step. It opens a small sheet (the `CosChange` lazy chunk):

```
┌ Change or add… · settings-page · spec rev 1 · Plan, then go ─ ✕ ┐
│ Kind  ◉ New feature  ○ Design change  ○ Scope cut  ○ Other      │
│ What  [ themes should follow the new mockup; drop the font picker ]│
│ Mockups  ┌ Drop images or HTML · [Choose files…] · Ctrl+V ┐       │
│          │ ▣ themes-v2.png 1536×1024 · replaces [themes ▾]  │       │
│          └───────────────────────────────────────────────────┘     │
│ ☐ Look only (no behaviour changes: one design-pass ticket)        │
│ Touches (optional)  ☑ T05 Themes UI  ☐ T06 Font picker  …         │
│ This goes to kaava-lead (S03). Kaava writes nothing; the lead      │
│ re-plans. At "Plan, then go" its plan waits for your Acknowledge   │
│ only if it cancels a ticket or reopens a merged one.               │
│                                   [Cancel]   [Fill the composer]  │
└────────────────────────────────────────────────────────────────────┘
```

1. **Kind:** New feature, Design change, Scope cut or Other. The kind changes only the prompt's wording.
2. **What:** free text, at most 2 000 characters, in memory only (as goals are, CS12).
3. **Mockups:** staged as in §2.1. A mockup can **replace** an existing screen (the menu lists the screens in `mockups/index.md`) or start a new one.
4. **Look only** (shown when the kind is Design change and at least one mockup is attached): the prompt asks for **one design-pass ticket** (§2.5) instead of a re-plan.
5. **Touches:** an optional hint, the open and merged tickets of the goal's phase. The lead decides what is affected; the hint is passed on as "the user thinks these are touched".
6. **Fill the composer** fills the **change-request prompt** (§4.2), addressed to the goal's lead, with a change id Kaava proposes (`C<n>`, one past the highest in the plan's `changes` and the lead's report lines). The user reads it, edits it if they like, and presses Enter (R2).

The sheet's state is kept per goal for the window, as the CoS drafts are (B4). A closed sheet with staged files keeps them in the inbox until sent, removed, or 7 days pass.

### 2.3 The lead's mini re-plan (written by the lead and its agents; Kaava reads)

The prompt asks the lead to work in this order, each step a file Kaava can read:
1. **Copy the mockups** into `{root}/mockups/YYYY-MM-DD-<screen>.<ext>` (`-2`, `-3` for a second the same day) and update `mockups/index.md`: the new entry, and the replaced one marked `superseded_by`, never removed.
2. **Write the change record** `{root}/<goal>/changes/C1.md` (§3.2): the request as the user gave it, the attachments, the decision.
3. **Propose the sorting** as one report line of kind `change_plan` (§3.4) with the ticket lists. At the leeway levels where it waits (§2.4), the line has `"ack": true` and the lead stops the re-plan there until "ack C1" or "no C1: …".
4. **Write the spec revision** (§3.1): freeze the current `spec.md` as `spec-revs/rev-1.md`, then revise `spec.md` as rev 2, with its Revisions line.
5. **Sort the tickets** in `docs/BUILD-PLAN.md` and the ticket files:
   - **unaffected** tickets carry on, untouched;
   - **affected, not started:** the ticket file is revised in place (its front matter gains `rev: 2` and `changes: [C1]`);
   - **affected, working or merged:** state `reopened`, with a `## Change C1` section in the ticket saying what changes;
   - **re-split:** the old ticket `cancelled` with `split_into`, the new ones with `split_from`;
   - **no longer wanted:** `cancelled`, with a one-line reason;
   - **new:** added to the graph with `after` edges, `rev: 2`, `changes: [C1]`;
   - the plan's `changes` entry (§3.1) and a `revisions` line ("C1: spec rev 2, 2 reopened, 1 added, 1 cancelled").
6. **Tell the affected in-flight implementers, through their team lead.** A running subagent can't be interrupted with a message mid-turn in general, so the brief gives the team lead three choices, and the lead reports which it took (`change_notified`): **stop** a cancelled ticket's implementer; for a reopened one, **let it finish** its current test cycle and re-brief it, or **stop** it and start a fresh implementer from the new ticket text when its work no longer applies.
7. **Re-scout** the pack sections the change touches (named in the tickets' `context`), with a `rescout` line.
8. **`change_applied`:** one line with the counts, once the plan and the spec are written.

### 2.4 The Build Map during and after a change

- **Header chip,** beside the leeway chip: **"Spec rev 2 · 2 reopened · 1 added · 1 cancelled"**, from the newest `changes` entry. Before the lead has written anything it says **"C1 sent · waiting for the lead"** (from the composer's receipt), and between `change_plan` and `change_applied` it says **"C1 · re-planning"**.
- **The revision banner** (DESIGN §7d) names the change: "Plan updated 14:02 · C1 · its revision says by kaava-lead: spec rev 2, T05 and T06 reopened, T09 added, T07 cancelled". **Show changes** lists them.
- **The Graph view's columns:**
  - a **reopened** ticket sits in Ready or Blocked like a not-started one, with the mark **"↺ reopened · C1"**; it is never Merged, even with a `merged` commit from before;
  - a ticket that is `done` but **built after** a reopened one it depends on keeps its column and gains "built on T05 before C1" (honest, not moved);
  - **cancelled** tickets leave the columns for a collapsed **"Cancelled (1)"** row under Merged, struck through, with the reason;
  - a ticket whose `after` names a cancelled ticket is **Blocked**, with "waits on cancelled T07": Kaava never treats a cancelled ticket as done, and never drops the edge itself;
  - a **design-pass** ticket shows a small "look" tag and its screens.
- **Acknowledge cards** (the existing `cosView.acks`): a `change_plan` line that waits shows the card **"C1: 2 reopened · 1 added · 1 cancelled (T07 Font picker)"** with **Acknowledge** ("ack C1") and **Decline…** ("no C1: ▌"), both composer fills. A `look_question` (§2.5) has its own card with the mockup's thumbnail. An answered card turns "answered · waiting for the lead", as built in run 3.
- **The change history** (the header menu's **Changes**, the `CosChanges` lazy chunk): one row per change, newest first: id, date, kind, "spec rev 1 → 2", the counts, its state (`sent`, `re-planning`, `waiting for you`, `applied`, `declined`), and links to `changes/C1.md`, the frozen and current spec, and the mockups it brought. Each row also has the **look history** of its screens (§2.8).
- **Mismatches,** shown, never fixed: a `change_applied` whose counts disagree with the plan ("C1 says 1 added; the plan has 2 with `changes: [C1]`"); a frozen revision edited after it was frozen ("spec-revs/rev-1.md changed after it was frozen"); a mockup in the index whose file is missing; a staged file not yet copied 10 minutes after `change_applied` (computed when the view renders, never on a timer).

**Leeway for changes** (question 4):

| Level | `change_plan` waits for your Acknowledge | Goes ahead and reports |
|---|---|---|
| **1 · Ask** | always | — |
| **2 · Plan, then go** | when it cancels a ticket or reopens a merged (`done`) one | re-splits, additions, reopening a not-yet-merged ticket |
| **3 · Goal-level** | never (but `budget` and `outside` still wait, as today) | everything inside the goal |

A `look_question` waits at **every** level, and stops only that ticket's branch of work.

### 2.5 A look-only change: one design-pass ticket

With **Look only** on, the prompt asks the lead for no re-plan: one new ticket of `kind: design_pass` with `mockups: [themes]`, `after` the tickets that built those screens, its `## Goal` "make <screens> match <mockup paths>; no behaviour changes", and its Acceptance the screens' shots matching the mockups (§2.6). The spec still gets a revision (the look changed), but the other tickets carry on. At Ask, the `change_plan` still waits; at the other levels it goes ahead.

**When Claude can't match the mockup** (any ticket, not only design passes): the implementer must not redesign. It reports what it can't match to its team lead, who writes a **`look_question`** line (§3.4): the screen, the mockup, what can't be matched and why (a font the project doesn't have, a layout the framework can't do, a missing asset, a contradiction with the spec), and its proposed nearest match. The card shows the mockup's thumbnail with **Answer…** ("Q4: ▌") and **Accept the nearest match** ("ack Q4"), both composer fills.

### 2.6 The review: the built screen beside its mockup

When the goal has mockups, the Spec reviewer also checks the look (question 6): for each screen in `mockups/index.md` that the goal's tickets touch, it pairs the newest shot (§3.3) with the current mockup and writes its notes in the `kaava-review` block's `look` list (§3.5). The review card's Review section gains a **Look** row under the Standards | Spec columns (its own row, never merged into either column):

```
Look (from the Spec review)  3 screens · 1 matches · 1 close · 1 differs
  ▣▣ settings   matches                                  [Compare]
  ▣▣ themes     close · 2 notes: header spacing; swatch radius
  ▣▣ account    differs · 4 notes · no shot for "account-narrow"
```

Each row has two 48 px thumbnails (mockup, shot) and **Compare**, which opens the **compare overlay** (the `MockupCompare` lazy chunk), beside the rail like Peek's popover but larger (960 × 600 at most, inside the window, never refitting the terminal):

```
┌ themes · mockup rev 2 (2026-11-29) ↔ shot T05 · 14:02 ───────── ✕ ┐
│ [Side by side] [Onion skin] [Difference]   mockup 1536×1024 · shot 1440×900│
│ ┌────────────── mockup ──────────────┐ ┌─────────────── built ───────────┐│
│ │                                    │ │                                 ││
│ └────────────────────────────────────┘ └─────────────────────────────────┘│
│ The Spec review's notes (2):                                         │
│  · medium · header: 24 px gap in the mockup, 12 px built (T05)       │
│  · low · swatches: square in the mockup, rounded built (T05)         │
│ [Ask for a design pass]  [Open the mockup]  [Open the shot]          │
└──────────────────────────────────────────────────────────────────────┘
```

- **Side by side** always. **Onion skin** (a slider over both, each scaled to the same width). **Difference** only when both images have the same pixel size; otherwise it is disabled with "the images differ in size (1536×1024, 1440×900): no difference view".
- **An HTML mockup** is shown in a sandboxed frame (`sandbox` with no scripts, a CSP of `default-src 'none'; img-src data:; style-src 'unsafe-inline'`): Kaava loads nothing for it. A mockup that needs outside files (a CDN stylesheet, web fonts, remote images; common in generated HTML) renders without them and says so: "this mockup loads 3 outside files; Kaava shows it without them. Ask for a PNG, or render it in the project (§4.3)".
- **The notes are the reviewer's**, with their severity, area and ticket. Kaava adds nothing of its own to them in the first version.
- **Ask for a design pass** fills the change-request prompt for a look-only change (§2.5) with this screen and the notes as its text; the user edits and sends it.
- **No shot** reads "no shot of themes yet: the implementer of T05 didn't save one" with **Ask for a shot** (a composer fill to the lead), or **Capture…** when the project is a web app (§2.7).

### 2.7 Where the built screen comes from (honest options)

Kaava must get the built screen **without a visible window, read-only**. It depends on what the project is:

| The project is | The shot comes from | Kaava's part |
|---|---|---|
| **any app** (the default, always offered) | the **implementer or reviewer saves a screenshot** into `{root}/shots/` (§3.3), with the project's own tools: its e2e runner, Playwright if the project already has it, an emulator's screenshot command, or the app's own capture | reads the file; pairs it by name |
| **a web app on this PC** (a dev server on `localhost`) | **Capture…**: Kaava renders the URL in **headless Microsoft Edge**, once per click, with your OK per origin | runs one headless Edge process with every outside host blocked (§3.7); keeps the capture sealed in its data folder |
| **a static page or an HTML file in the project** | **Capture…** of the file (a `file:` path under the project) | the same, no server needed |
| **a desktop app (not web)** | only the first row. Kaava doesn't capture other apps' windows: Windows' capture APIs need the window on screen (and show a capture border), and capturing another process's window is not read-only in spirit | none beyond reading `shots/` |
| **Kaava itself** (the first test case, §8) | the harness's windowless app: `ui-perf.ps1`'s perftest build over a scratch supervisor, its window placed past every monitor and never activated (`KAAVA_HARNESS_WINDOW`), taken with CDP `Page.captureScreenshot`; or `compare.py`'s headless Edge on the compare bundle with the fake supervisor (no window at all) | a developer path, run by the agent or by the user, never from the product. The shot is saved into `shots/` like any other |

- **A capture is the user's own eye, not the reviewer's.** It stays sealed in Kaava's data and shows in the overlay. **Hand to the lead** (the overlay's button on a capture) stages an unsealed copy in the inbox and fills the composer: "Here is a capture of http://localhost:5173/settings (screen settings), at <inbox path>, sha256 …: copy it into {root}/shots/ as settings.capture.<time>.png and use it in the review." The user sends it.
- **The reviewer and implementers need their own shots** for their notes (an agent reads a PNG with its Read tool). That is why the default row is the agents': it works for any kind of app and needs nothing from Kaava.

### 2.8 Closeness: what is measured, now and later

**First version: side by side plus notes, no score.** The verdict (`matches`, `close`, `differs`, `no_shot`) and every difference come from the reviewer's block. Kaava shows counts of real things: screens, verdicts, notes.

**The look history** (the mockup-tracking idea, closeness over time): each time a review block is read, Kaava keeps per screen `(goal, screen, mockup file, at, spec rev, verdict, notes count)` in `state.db` (`look_history`; numbers, names and paths only, no note text). The change history and the Look row show it as a line: **"themes: differs (5) → close (2) → matches · 3 reviews"**. Counts, never a percentage (DESIGN principle 9).

**Later, optional, off by default: a computed hint.** Honestly, a generated mockup is usually a different size, has placeholder text and invented icons, and is not pixel-exact, so a pixel difference or a single "% similar" would mislead. What can be measured with some meaning:
- **Palette:** the 6 most common flat colours of each image (as `compare.py`'s `flat_colour`), matched pairwise, counted within CIE76 delta E 5: "palette: 5 of 6 within ΔE 5". Robust to size and text.
- **Structure:** both images scaled to 64 × 40 grey, edge maps compared, as a count of matching cells: "structure: 2 140 of 2 560 cells" (a hint; text changes move it).
- **Layout zones** (only for a web app or Kaava itself, where the DOM is there): each named zone's box within N px, as `compare.py` does for Kaava's prototype. It needs the mockup to have zones too, so only for an HTML mockup with matching `data-zone` names.

Each is shown labelled **"hint"**, beside the reviewer's verdict and never instead of it. A later plan decides whether to build them, after the first version has been used.

### 2.9 Optional later: a design role on an OpenAI model

Noted only. Since ChatGPT's mockups are what the user prefers, a later step could add a **designer** role on an OpenAI model through Kaava's Codex adapter (the adapters plan, Part C): a Codex tab the user starts, briefed to write mockups into `{root}/mockups/` for the lead to build to. It would go to OpenAI through the user's own CLI and account, the user's choice; Kaava itself would still send nothing anywhere.

## 3. Data formats

All under the CoS folder `{root}` (the goal folder's parent; `docs/cos` by default), read in the lead's worktree when it has one (as built, B2). The goal folder is `{root}/<goal>/`.

```
{root}/
  mockups/                 committed (question 2)
    index.md               the lead's; a kaava-mockups block
    2026-11-29-themes.png
    2026-11-28-settings.png
  shots/                   gitignored by the lead (its own .gitignore of *)
    themes.T05.20261129-1402.png
  <goal>/
    spec.md                the current revision (front matter rev: N)
    spec-revs/rev-1.md     frozen copies, never edited
    changes/C1.md          one per change request
    tickets/ reports/ reviews/ contracts.md   (as before)
```

### 3.1 The plan (`kaava.build-plan/2`, additive)

The schema string stays `kaava.build-plan/2`: every addition is optional, and an older reader ignores it. The two new states are words an older build shows as "unknown" (`TaskState`'s `#[serde(other)]`), never guessed.

```json
{
  "phases": [{ "id": "S1", "name": "Settings page (spec)", "spec": "docs/cos/settings-page/spec.md", "spec_rev": 2 }],
  "tasks": [
    { "id": "T05", "state": "reopened", "rev": 2, "changes": ["C1"], "mockups": ["themes"], "merged": "a1b2c3d", "…": "…" },
    { "id": "T07", "state": "cancelled", "changes": ["C1"], "why": "font picker dropped (C1)" },
    { "id": "T04", "state": "cancelled", "split_into": ["T10", "T11"] },
    { "id": "T10", "state": "not_started", "split_from": "T04", "rev": 2, "changes": ["C1"] },
    { "id": "T12", "state": "not_started", "kind": "design_pass", "mockups": ["themes"], "after": ["T05"] }
  ],
  "changes": [{
    "id": "C1", "at": "2026-11-29T14:02:00Z", "kind": "feature | design | scope_cut | other",
    "summary": "themes follow the new mockup; font picker dropped", "rev": 2,
    "state": "replanning | applied | declined",
    "reopened": ["T05", "T06"], "added": ["T09"], "cancelled": ["T07"],
    "resplit": [{ "from": "T04", "into": ["T10", "T11"] }], "mockups": ["mockups/2026-11-29-themes.png"],
    "record": "docs/cos/settings-page/changes/C1.md"
  }]
}
```

- **`reopened`:** work that was started, in review or merged must change. For the frontier it is like `not_started`: Ready when every `after` is `done`, else Blocked. Its old `merged` stays as evidence ("merged a1b2c3d before C1").
- **`cancelled`:** never Ready, never counted as done. A ticket whose `after` names it is Blocked ("waits on cancelled T07") until the lead rewrites the edge. Cancelled tickets count in neither the phase's done nor its total ("6 of 9 · 1 cancelled").
- **Task fields:** `rev` (the spec revision the ticket was last written for), `changes`, `split_from`, `split_into`, `mockups` (screen names, ≤ 8), `kind` (`build` by default, or `design_pass`), `why` (≤ 400 characters).
- **Phase field:** `spec_rev`.
- **`changes`:** at most 50 entries, each list ≤ 64 ids, `summary` ≤ 400 characters. Ids are `C<n>`. An id in a task's `changes` that no entry names is shown as dangling, as a dangling `after` is.
- **Parser rules** (C8, C18 and CS4, extended): a cancelled ticket never Ready; a reopened ticket never Merged; counts never invented; a `changes` entry's lists checked against the tasks (mismatch shown, §2.4).

### 3.2 The spec revision and the change record

**`spec.md`** is always the current revision. Its front matter (new; a spec without it is rev 1):

```markdown
---
rev: 2
at: 2026-11-29
change: C1
supersedes: spec-revs/rev-1.md
---
… the sections as before (Problem, Solution, User stories, …), with a `## Mockups` section listing
the screens and their files …

## Revisions
- rev 2 (2026-11-29, C1): themes follow mockups/2026-11-29-themes.png; the font picker is out of
  scope. Superseded: "Solution" ¶3 and user story 4 of rev 1 (spec-revs/rev-1.md).
- rev 1 (2026-11-28): written from the interview.
```

- **Superseded, never deleted.** Before revising, the lead copies the current `spec.md` unchanged to `spec-revs/rev-<N>.md` (the log's rule: dated, superseded, never rewritten). A changed passage in `spec.md` carries `<!-- rev 2, C1: replaces rev 1 "Solution" ¶3 -->` before it.
- **Kaava's checks** (quiet counts, never fixed): the revisions are numbered 1…N with no gap; each `rev-<k>.md` for k < N exists; the Revisions list has one line per revision; **a frozen file changed after Kaava first saw it** (Kaava keeps `(project, goal, rev, sha256)` in `state.db`, `spec_revs`; hashes only) is flagged.

**`changes/C1.md`** (the lead's record of the request):

```markdown
---
id: C1
at: 2026-11-29T14:02:00Z
kind: feature
rev: 2
state: applied
---
## Request      (the user's words, as sent)
## Attachments  (each: the inbox path, its sha256, where it was copied)
## Decision     (the sorting and why; what was asked of the user, and the answer)
```

Kaava reads only the front matter (64 KiB cap). The plan's `changes` entry is the machine record; this file is the human one.

### 3.3 Mockups and shots

**`mockups/index.md`** (the lead's), prose plus one `kaava-mockups` block (the newest one is read, strict JSON, as §3.3 of the CoS plan):

```json
{ "v": 1, "mockups": [
  { "screen": "themes", "file": "mockups/2026-11-29-themes.png", "added": "2026-11-29", "change": "C1",
    "source": "chatgpt", "supersedes": "mockups/2026-11-28-themes.png", "notes": "dark variant only" },
  { "screen": "themes", "file": "mockups/2026-11-28-themes.png", "added": "2026-11-28",
    "superseded_by": "mockups/2026-11-29-themes.png" }
]}
```

- At most 100 entries. A screen's **current** mockup is its entry with no `superseded_by`. Two current entries for one screen are shown as a mismatch.
- `source` is free text (`chatgpt`, `figma`, `hand`): shown, never trusted.
- File types read: `.png`, `.jpg`, `.jpeg`, `.webp`, `.gif`, `.svg` (shown as an image, so its scripts never run), `.html`, `.htm`. Kaava reads each file's **header only** (≤ 32 bytes) for its pixel size, until the overlay opens it.

**Shots** are named by convention, so the agents need no index: `shots/<screen>.<ticket or "na">.<YYYYMMDD-HHMM>.png` (or `.jpg`, `.webp`), for example `shots/themes.T05.20261129-1402.png`. The screen name is the mockup's. Kaava pairs each screen's **newest** shot with its current mockup. A shot older than its screen's current mockup is "taken before the mockup changed". A file that doesn't fit the name is listed as "unnamed shot", never guessed.

### 3.4 Report lines (additive kinds)

Each new kind is a new `ReportKind` value; an older Kaava shows it as "other" (`#[serde(other)]`).

```json
{"v":1,"at":"…","lead":"kaava-lead","kind":"change_plan","id":"C1","change":"C1","rev":2,"ack":true,
 "outcome":"Re-plan for C1: 2 reopened, 1 added, 1 cancelled (T07 Font picker); 9 carry on.",
 "reopened":["T05","T06"],"added":["T09"],"cancelled":["T07"],"resplit":[],"unaffected":9,"design_pass":false}
{"v":1,"at":"…","lead":"kaava-lead","kind":"change_notified","change":"C1",
 "tickets":[{"ticket":"T05","how":"finishing"},{"ticket":"T07","how":"stopped"}],"outcome":"…"}
{"v":1,"at":"…","lead":"kaava-lead","kind":"rescout","change":"C1","sections":["interfaces#themes"],"outcome":"…"}
{"v":1,"at":"…","lead":"kaava-lead","kind":"change_applied","change":"C1","rev":2,"outcome":"Spec rev 2 written; plan sorted."}
{"v":1,"at":"…","lead":"kaava-ui-lead","kind":"look_question","id":"Q4","ack":true,"ticket":"T05","screen":"themes",
 "mockup":"mockups/2026-11-29-themes.png","outcome":"The mockup's font (a display serif) isn't in the project; nearest: Segoe UI Variable Display."}
```

- **`change_plan`** waits per §2.4's table: `Leeway::waiting` gains it at Ask; at Plan, then go, `Leeway::waits_line` (new) also looks at the line: it waits when `cancelled` is non-empty or `reopened` names a `done` ticket. Kaava checks the line against the brief as today: a `change_plan` that should have waited and didn't shows the mismatch.
- **`look_question`** waits at every level (like `budget`).
- **`change_notified.how`** is `stopped`, `finishing` or `rebriefed`.
- The answer to either is the existing rule: a later line that repeats its `id` without `ack`.
- Ids: a change's `id` is its change id; a look question's is `Q<n>`, unique per lead.

### 3.5 The review block's `look` list (additive, in `reviews/spec.md`)

```json
{ "axis": "spec", "summary": "…", "findings": [ … ],
  "look": [{ "screen": "themes", "mockup": "mockups/2026-11-29-themes.png",
             "shot": "shots/themes.T05.20261129-1402.png",
             "verdict": "matches | close | differs | no_shot",
             "notes": [{ "severity": "high | medium | low", "area": "header", "text": "…", "ticket": "T05" }] }] }
```

At most 20 screens and 12 notes each, 400 characters a note. `blocks.rs` already ignores unknown fields, so an older Kaava reads the block as before. A `look` entry naming a file that doesn't exist is shown as "not found", never matched to another. If the user later wants a separate Look reviewer (question 6), the same list moves to `reviews/look.md` with `"axis": "look"` and the reader takes either.

### 3.6 The inbox (Kaava's own data folder; never in the project)

- **Where:** `<Kaava's data folder>\inbox\<project id>\<YYYYMMDD-HHMMSS>-<8 hex of the sha256>.<ext>`. The original file name is kept in memory and in the prompt, not in the path.
- **What goes in:** a dropped file (Tauri's drag-drop event gives its path; the supervisor copies it), a picked file or a pasted image (the page gets the bytes and sends them). Up to **10 files per sheet, 20 MB each**; the types of §3.3. Anything else is refused with why.
- **A drag from a browser tab** (an image straight from a chat page): what Windows hands over is to record (CM-R2). If it is only a URL, the zone says "Save the image first, or copy it and paste it here (Ctrl+V)". **Kaava never fetches the URL.**
- **Copied ✓:** when the `cos` watch sees a new file in `{root}/mockups/` or `{root}/shots/` whose size equals a staged file's, it hashes that one file. A match marks the entry copied and deletes Kaava's staged copy. Nothing else is hashed.
- **Expiry:** a staged file not copied is deleted after **7 days** (the existing expiry pass, at start and on its own schedule; no new timer), on **Remove** in the sheet, and by **Clear all**. `state.db` `inbox` rows: id, project, staged path, sha256, bytes, kind, at, state. No content.
- **Not sealed,** because the lead must read the file as it is. That is why it is deleted once copied.

### 3.7 Captures (Kaava's own data folder; sealed)

- **What can be captured:** `http://` or `https://` on `localhost`, `127.0.0.1` or `[::1]` (any port), and `file:` paths under the project (its folders or the lead's worktree). Anything else is refused: "Kaava captures only this PC's own pages".
- **Your OK per origin:** the first capture of `http://localhost:5173` asks in the page "Let Kaava open http://localhost:5173 in a hidden Edge to capture it?" with **Allow for this project** (kept in `state.db` `capture_origins`) and **Just this once**.
- **How:** one process per click: the installed Microsoft Edge (found from the registry's App Paths, read-only), with `--headless`, `--screenshot=<capture path> --window-size=<w>,<h>`, a fresh `--user-data-dir` in Kaava's data folder (deleted after), `--no-first-run --disable-extensions --disable-sync --disable-background-networking --disable-component-update`, and **`--host-resolver-rules="MAP * ~NOTFOUND, EXCLUDE localhost, EXCLUDE 127.0.0.1"`**, so the page and Edge itself can reach no outside host. It is killed after 20 s. No window is ever shown. No Edge: "Capture needs Microsoft Edge; save a screenshot into shots/ instead."
- **Kept** sealed (AES-256-GCM under the day keys, as screen frames are), 7-day expiry, Clear all, and at most 64 MiB of captures per project, oldest first out. **Hand to the lead** writes an unsealed copy into the inbox (§3.6), and it follows the inbox's rules.

## 4. The briefs: the mockup decides the look

Every text below is fixture text (`fixtures/cos_roles.md`, `state/cosPrompts.ts`), tested for its words, and every body stays within its 2 000 characters. The `LOOK_NOWHERE` line becomes, when there are attachments: "Look nothing up outside this project, except the attached files named below."

### 4.1 The lead (the interview, the Confirm and the build prompt gain one paragraph when the goal has mockups)

> **Mockups.** The mockups are the source of truth for the look: layout, spacing, colour, type, icons and copy as shown. Don't redesign them, don't "improve" them, and don't ask Claude to make new ones. Point the spec's `## Mockups` section and each ticket's `mockups` at the screens. When an implementer can't match something, have its team lead write a `look_question` line and stop that ticket until I answer. Have each implementer of a ticket with mockups save a shot of each screen it touched into {root}/shots/ as `<screen>.<ticket>.<YYYYMMDD-HHMM>.png`, using the project's own tools, and ask me before installing anything for it. Attachments: {each: the inbox path, its screen, sha256}. Read them now; at Confirm, copy them into {root}/mockups/ as `YYYY-MM-DD-<screen>.<ext>` and write {root}/mockups/index.md with a ```kaava-mockups block: {example}.

### 4.2 The change-request prompt (composer; the user sends it)

> **Change C{n}** ({kind}) to the goal in {folder}, from me: "{what}". {Touched hint: "I think these tickets are touched: T05, T06."} Attachments: {each: inbox path, screen, replaces?, sha256}. Look nothing up outside this project, except the attached files. Do this in order: (1) copy the attachments into {root}/mockups/ (dated names) and update index.md, marking a replaced mockup `superseded_by`; (2) write {folder}/changes/C{n}.md; (3) decide what is affected and append one `change_plan` line to your report file with `"id":"C{n}"` and the lists (shape: {example}); {at this leeway: "wait for 'ack C{n}' or 'no C{n}: …' before going on" / "wait only if it cancels a ticket or reopens a merged one" / "go on"}; (4) freeze spec.md as spec-revs/rev-{N}.md and write rev {N+1} with its Revisions line; never delete superseded text; (5) sort the tickets in docs/BUILD-PLAN.md: unaffected carry on; affected ones revised, `reopened` (with a `## Change C{n}` section) or `cancelled` with a reason; re-splits with `split_from` and `split_into`; new ones with `after` edges; add the `changes` entry; (6) through each team lead, stop implementers of cancelled tickets and let reopened ones finish and re-brief them, or stop them if their work no longer applies; report `change_notified`; (7) have the scouts refresh the touched pack sections (`rescout`); (8) append `change_applied`. {Look only: "This is look-only: instead of (5), add one `design_pass` ticket for {screens}, after the tickets that built them, and change nothing else."}

It stays under 3 000 characters with 10 attachments. A golden text per leeway level is tested, as CS13's are.

### 4.3 The role bodies (one line or two each)

- **Architect:** "The mockups in {root}/mockups/ are the source of truth for the look. Write the spec's `## Mockups` section from index.md; never describe a look the mockups don't show; a contradiction between a mockup and the interview is a question for the lead, not your choice."
- **Team lead:** "Pass each implementer its ticket's mockups by path. When it can't match one, write a `look_question` line with an `id` and `"ack": true`, and stop that ticket only. On a change, report `change_notified` with what you did per ticket."
- **Implementer:** "Your ticket's mockups decide the look. Match them; don't redesign. What you can't match, report with the nearest match you propose, and wait. An HTML mockup: read its source; if it needs a picture, render it with the project's own tools into {root}/shots/ as `<screen>.mockup.<time>.png`, never into mockups/. Before reporting, save a shot of each screen you touched."
- **Spec reviewer:** "For each screen of the goal's mockups, compare the newest shot with the current mockup and add a `look` entry: a verdict (matches, close, differs, no_shot) and at most 12 notes with severity, area and ticket. Notes are what differs, not opinions on the design."
- **Scouts** are unchanged: the mockups are not pack sections.

## 5. Protocol additions (all behind `welcome.features`, additive)

**`FEATURE_COS_CHANGES = "cos_changes"`** and **`FEATURE_MOCKUPS = "mockups"`**, listed only with `cos` (and so with `persist`).

- **The `cos` message** (`CosGoal`, additive):
  - `spec_rev?: { rev, at?, change?, frozen: [{ rev, path, edited }], gaps: [u32] }`;
  - `changes: [ChangeEntry]` (from the plan, plus `state` and the mismatches of §2.4);
  - `mockups: [MockupEntry { screen, file, current, added?, change?, source?, kind, bytes, w?, h?, missing }]`;
  - `shots: [ShotEntry { screen?, ticket?, file, at?, w?, h?, before_mockup }]`;
  - `reviews.look?: [LookPair]` (§3.5, with `found` per file);
  - `look_history: [{ screen, at, rev, verdict, notes }]` (≤ 20 per screen).
- **The plan:** `TaskState::Reopened`, `TaskState::Cancelled`; the task and phase fields of §3.1; `Plan.changes`; `frontier` gains `cancelled: [id]` and `waits_on_cancelled: [{ id, on }]`.
- **Report kinds:** `ChangePlan`, `ChangeNotified`, `Rescout`, `ChangeApplied`, `LookQuestion`; `Leeway::waiting` and the new `Leeway::waits_line(&ReportLine, &Plan)`.
- **The inbox:** `ClientMsg::InboxStage { project, from: path | bytes (base64, ≤ 20 MB), name }` → `ServerMsg::InboxStaged { id, path, sha256, bytes, kind, w?, h?, refused? }`; `ClientMsg::InboxRemove { id }`; `ServerMsg::InboxState { project, entries: [{ id, name?, state: staged | copied, copied_to? }] }` with each `Cos` build.
- **Images:** `ClientMsg::ImageRead { project, path }` → `ServerMsg::Image { path, mime, data (base64), w, h, refused? }`. Only files under `{root}/mockups/` and `{root}/shots/` (in the read root), the inbox and the captures; 20 MB at most; an HTML mockup comes back as text, ≤ 2 MB. Read on the overlay's or the Look row's open only, never watched.
- **Captures:** `ClientMsg::CaptureAllow { project, origin }`; `ClientMsg::Capture { project, target: url | file, w, h, screen? }` → `ServerMsg::Captured { id, at, w, h, refused? }`; `ClientMsg::CaptureHand { id }` → `ServerMsg::InboxStaged`.
- **The bridge** (CP9): the phone refuses all of these, as it refuses every Chief of Staff message; the relay forwards none. The every-variant and `bridge_role.rs` tests are updated.
- **Fixtures:** `fixtures/cos_change_msgs.json` (both ways, the v1-client test, an older reader on a plan with `reopened` and `cancelled`).

**Schema:** one migration, numbered at merge: `spec_revs (project, goal, rev, sha256, seen_at)`, `inbox (id, project, path, sha256, bytes, kind, at, state)`, `capture_origins (project, origin)`, `look_history (project, goal, screen, mockup, at, rev, verdict, notes)`. Paths, hashes, words and numbers only.

## 6. Gates (CM1–CM12, on top of CS1–CS13)

| # | Gate | Budget | How |
|---|---|---|---|
| CM1 | **Never types without a click** | 0 bytes typed by Change or add…, Acknowledge, Decline, Answer, Ask for a design pass, Ask for a shot, Hand to the lead | CS1's source test over the new files; e2e with the fake Claude |
| CM2 | **Writes nothing into the project** | a run with 3 mockups dropped, a change filled and sent, and a stand-in lead copying them: Kaava's bytes under the project 0 (tree hash before and after, the stand-in's own writes excluded by its log); S5s's allow-list unchanged; Kaava's writes only under its data folder's `inbox\` and `captures\` | `rs_static.s5_static`; tree hashes; a source test that the inbox and capture paths are under the data folder |
| CM3 | **No mutating git, no new git call** | the spawn log shows no new git command | `s1.py` |
| CM4 | **Parsers never invent** | plan states and `changes`, spec front matter, frozen revs, `kaava-mockups`, shot names, `look`, the new report kinds, over fixtures and a fuzz pass: no panic; 0 tickets, screens, pairs or notes invented; a cancelled ticket never Ready or done; a reopened one never Merged | unit tests; the fuzz corpus extended |
| CM5 | **Idle costs nothing** | the change sheet open with 3 staged files, the overlay open, the Look row shown, 60 s: 0 supervisor wakeups, 0 timers, UI 0 frames; the "not copied after 10 minutes" mark computed at render | `idlewake`; fake timers; harness case `cmidle` |
| CM6 | **Reads stay small** | a new image in `mockups/` or `shots/` costs one header read (≤ 32 bytes); a hash only for a file whose size equals a staged file's; a change applied on a 60-ticket plan is one `cos` build | counters in tests |
| CM7 | **Privacy** | captures: 0 connections to anything but loopback during a capture of a page that references 3 outside hosts (the Edge processes' TCP table read during the run; a test page served on loopback); the inbox empty after a copy is seen, after 7 days (fake clock) and after Clear all; captures sealed (a marker in a captured page: 0 plaintext in Kaava's data folder outside the inbox); change text in memory only (a marker: 0 in `state.db`, `-wal`, the log) | `state_privacy.rs` extended; a capture e2e with no outside network needed |
| CM8 | **Capture is bounded** | one Edge process per click, gone within 20 s, its profile folder deleted; a refused URL starts nothing; a missing Edge says so | e2e with a stand-in `msedge.exe` |
| CM9 | **Speed** | a 5 MB PNG staged and its row shown ≤ 300 ms; the overlay opened with two 1536×1024 PNGs ≤ 400 ms the first time, ≤ 150 ms seen before; the Graph with the new marks on 60 tickets inside CS8's 50 ms and 16 ms | CDP marks `kaava:cmstage`, `kaava:cmcompare`; `kaava:cosgraph` |
| CM10 | **Honest look** | no score anywhere in the first version; every verdict and note from the block; "no shot", "not found", "taken before the mockup changed" and "renders without its outside files" shown when true; the difference view only for equal sizes | unit tests; mutants |
| CM11 | **Leeway for changes** | `change_plan` waits exactly at §2.4's levels (golden texts per level); a `look_question` waits at every level; a missing `ack` shown as a mismatch | unit tests; `fixtures/cos_roles.md` per level |
| CM12 | **Bundle** | see below | `pnpm k7`; `k7.test.ts` keeps the new files out of main |

**CM12's budgets** (K7, gzip 9). Today: main JS 186.60 of 190 KB, CSS 46.29 of 50, `TeamBuilder` 9.74 of 10, `BuildMapGraph` 4.91 of 5, `CosBoard` 2.97 of 3, `cosFill` 3.91 of 4, `CosStart` 4.59 of 6, `BuildMap` 9.98 of 12, `ReviewCard` 6.52 of 8.
- **main:** + ≤ 0.2 KB (the two feature names and the chip's text helper), CSS + ≤ 0.4 KB.
- **TeamBuilder, CosBoard, cosFill: + 0.** Nothing goes in them.
- **`BuildMapGraph`** has 0.09 KB left, so task CM-B0 first moves its ticket detail into a lazy `GraphDetail` chunk (≤ 1.5 KB) to free at least 0.6 KB; then the reopened, cancelled and waits-on marks, + ≤ 0.4 KB, and it stays ≤ 5.
- **`BuildMap`** + ≤ 0.2 KB (the Change or add… button, the chip, the Changes menu entry, each loading its chunk).
- **`CosStart`** + ≤ 0.4 KB (the mockups row's loader and the button).
- **New lazy chunks:** `CosChange` (the sheet, drop zone, picker, paste, staging rows, prompt) ≤ 5 KB; `CosChanges` (the history and look history) ≤ 3 KB; `MockupCompare` (the overlay, the three views, the sandboxed HTML frame, Capture) ≤ 5 KB; the `ReviewCard` chunk + ≤ 1.0 KB (the Look row), staying ≤ 8.
- The ack cards reuse `cosView.acks`; its two new kinds are words in the `WAITS` table (+ ≤ 0.05 KB where it lives).

## 7. Tasks and lanes

The contract comes first: lane A's **CM-A0** lands the fixtures (`fixtures/cos_change_msgs.json`, plan samples with `reopened`, `cancelled` and `changes`, a `kaava-mockups` block, a review block with `look`, the new report lines) in the first 0.5 h. Lane B builds against them.

### Lane CM-A: readers, inbox, capture, protocol (supervisor + ipc). About 7.25 agent hours

**Owns:**
- `crates/kaava-ipc/src/cos.rs` (the kinds, `Leeway`, the `CosGoal` additions), `plan.rs` (states and fields), the new `crates/kaava-ipc/src/mockups.rs` (inbox, image, capture types), `fixtures/cos_change_msgs.json`;
- `crates/kaava-supervisor/src/build_plan.rs` (states, `changes`, the frontier's cancelled rules);
- the new `cos/changes.rs`, `cos/specrev.rs`, `cos/look.rs` (mockups index, shot names, pairing, the look history), `cos/blocks.rs` (the `kaava-mockups` fence, the `look` list), `cos/watch.rs` (the new folders and the image header reads);
- the new `mockups/inbox.rs`, `mockups/capture.rs`, `mockups/image.rs`;
- `messages.rs`, `server.rs`, `expiry.rs` (the inbox and captures), the migration, the bridge lists.

| Task | What | h |
|---|---|---|
| CM-A0 | the contract: fixtures, wire types, the v1-client and older-reader tests | 0.5 |
| CM-A1 | plan states `reopened` and `cancelled`, the task and phase fields, `changes`, the frontier (cancelled never Ready, waits-on-cancelled, reopened never Merged), the mismatch checks | 1.0 |
| CM-A2 | the spec revision reader, frozen hashes (`spec_revs`), gaps, `changes/*.md` front matter | 0.75 |
| CM-A3 | `kaava-mockups`, shot names, pairing, `look` in the review block, `look_history`; the watcher's new folders with header-only reads (CM6) | 1.0 |
| CM-A4 | the inbox: stage from a path or bytes, types and caps, sha256, copied by size-then-hash, deletion, expiry, Clear all | 1.0 |
| CM-A5 | `ImageRead` with its allowed roots and caps | 0.5 |
| CM-A6 | capture: Edge from App Paths, the flags and host rules, 20 s kill, the profile folder deleted, sealing, origins, Hand to the lead; CM7's network check and CM8 with a stand-in `msedge.exe` | 1.25 |
| CM-A7 | the report kinds, `Leeway::waits_line`, the bridge refusals, the migration | 0.5 |
| CM-A8 | the fuzz corpus and the source tests (CM1–CM4) | 0.75 |

### Lane CM-B: sheets, briefs, Build Map, overlay (desktop + the role texts). About 7.0 agent hours

**Owns:**
- the new `ui/CosChange.tsx` (`CosChange` chunk), `ui/CosChanges.tsx` (`CosChanges`), `ui/MockupCompare.tsx` (`MockupCompare`), `ui/GraphDetail.tsx` (`GraphDetail`), `state/mockups.ts`, `state/changes.ts`;
- `state/cosPrompts.ts` (the change-request prompt, the mockups paragraph, `LOOK_NOWHERE`'s variant), `state/cosView.ts` (`WAITS` and the change cards);
- `ui/CosStart.tsx` (the mockups row, the button), `ui/BuildMap.tsx` (the button, the chip, the menu entry), `ui/BuildMapGraph.tsx` (the split and the marks), `ui/ReviewAxes.tsx` (the Look row);
- `crates/kaava-ipc/fixtures/cos_roles.md` (the role lines of §4.3) and its contract test's word checks.

| Task | What | h |
|---|---|---|
| CM-B0 | split `BuildMapGraph`'s ticket detail into `GraphDetail`; K7 shows the room | 0.5 |
| CM-B1 | the Change or add… sheet: kind, text, drop (Tauri's drag-drop paths), picker, paste, staging rows, screens and replaces, Look only, Touches; the mockups row on the CoS sheet; copied ✓ | 1.25 |
| CM-B2 | the prompts and briefs (§4): the change-request prompt per leeway level and Look only, the mockups paragraph in the interview, Confirm and build prompts, the role lines; golden texts (CM11) | 1.25 |
| CM-B3 | the Build Map: the header chip and its three states, the marks and the Cancelled row, the change and look-question cards, the change history with the look history, the mismatches | 1.25 |
| CM-B4 | the compare overlay: side by side, onion skin, difference at equal sizes, the sandboxed HTML frame and its outside-files note, the notes, Ask for a design pass, Ask for a shot; the review card's Look row | 1.5 |
| CM-B5 | Capture… in the overlay: the target field, the in-page OK per origin, Hand to the lead (a composer fill) | 0.5 |
| CM-B6 | mutants by hand (a send without a click, a cancelled ticket shown Ready, a score shown, the difference view at unequal sizes, the HTML frame with scripts on) | 0.75 |

### Joint: gates, docs, Kaava's own first test case. About 1.0 agent hour

- The harness case `cmidle` (CM5) and the CDP marks of CM9; K7 (CM12).
- The first test case (§8) as a fixture project with stand-ins.
- DESIGN §7d (the change chip, the Cancelled row) and the review section's Look row; the As built notes.
- `docs/hands-on/` items.

**Total: about 15.25 agent hours**, about 8 elapsed with two lanes.

**Merge friction:**
- `messages.rs`, `server.rs` and the fixtures belong to lane A, except `cos_roles.md`, which is lane B's (lane A's `cos_contract.rs` checks its shape; lane B adds the word checks).
- `BuildMapGraph.tsx` and `BuildMap.tsx` are lane B's. `cos/watch.rs` is lane A's.
- The migration number is taken at merge.

## 8. Kaava's own mockups: the first test case

The older "mockup tracking" idea started here, and the pieces exist:
- **The mockup:** `planning docs/mockups/ChatGPT Image Nov 22, 2026, 11_53_13 AM.png`, the gold Kaava base (DESIGN's base design), as screen `s01-agents`. The other ten are other directions and make a good stress set (sizes, a RelayDeck variant with a different layout).
- **The shot:** the harness's own capture of the S01 screen with no visible window: `compare.py`'s headless Edge over the compare bundle and the fake supervisor (`docs/design/compare/shots/s01-agents-app.webp`), or `ui-perf.ps1`'s off-screen perftest window over CDP.
- **The test:** a fixture project (made by the test, in the excluded test folder) whose `{root}/mockups/index.md` names the base mockup as `s01-agents`, and whose `shots/` holds `s01-agents.na.<time>.png` from the harness. With stand-ins only: the overlay shows them side by side; onion skin works; difference is disabled (1536×1024 against 1440×900, said so); a stand-in Spec review block with three notes fills the Look row; a second block with one note makes the look history "differs (3) → close (1)".
- **What it shows that `compare.py` doesn't:** `compare.py` compares the app with the **prototype** (same size, same content, so it can count zones within 1 px) and shows the mockup "as a reference only: other size and content, not compared". This feature is the honest version for mockups: side by side and a reviewer's notes, because a generated mockup can't be counted the same way.
- With the user's OK later: a real Spec reviewer's notes on the S01 screen against the gold mockup, as a hands-on check (H-CM 6).

## 9. Hands-on checks (H-CM; real Claude only with the user's OK, in the excluded test folders, with the plugin side-cost warning first)

1. **Mockups at the start.** Drop a PNG and an HTML file on the CoS sheet, paste a third with Ctrl+V. The composer holds the attachments; nothing is sent until Enter; `git status` in the project shows nothing from Kaava. After Confirm, each row turns "copied ✓" and the inbox is empty.
2. **A change mid-build at Plan, then go.** "Drop the font picker" on a 6-ticket run with one ticket merged and one working: the `change_plan` line waits (it cancels one), the card's Acknowledge fills "ack C1", and after the send the chip reads "Spec rev 2 · 1 reopened · 1 cancelled"; `spec-revs/rev-1.md` matches the old `spec.md`.
3. **The same at Goal-level:** no card; the chip moves on its own lines.
4. **Look only.** A new mockup for one screen: one `design_pass` ticket, nothing else touched.
5. **A look question.** A mockup with a font the project lacks: the card with its thumbnail; Answer fills the composer; only that ticket waits.
6. **The review's Look row and the overlay,** with shots saved by the implementers; on Kaava's own S01 against the gold mockup too (§8).
7. **Capture.** A Vite dev server on localhost: the OK question, then a capture; a page referencing an outside font renders without it; the Edge processes' connections were loopback only; no window appeared.
8. **To record:**
   - **CM-R1:** whether Claude Code asks permission to read the inbox file outside the project, and to copy it (if it does, that prompt is the user's answer; Kaava never accepts it);
   - **CM-R2:** what a drag of an image from a browser tab onto Kaava's window delivers (a file path, or only a URL);
   - how a team lead stops a running implementer subagent and whether it can re-brief one, in Claude Code 2.1.330 (the `change_notified` choices);
   - whether headless Edge's `--screenshot` honours `--window-size` for the full page or the viewport only.

The checklist form of these is `docs/hands-on/features-2026-11-29.md`.

## As built (2026-11-29)

The two lanes ran in parallel against CM-A0's contract and were merged together, then wired up in one integration pass.

- **CM-A (supervisor + ipc):** the contract (`fixtures/cos_change_msgs.json`, the plan samples, the wire types, the v1-client and older-reader tests); the plan's `reopened` and `cancelled` states, the task and phase fields, `changes` and the frontier's cancelled rules (CM-A1); spec revisions, frozen hashes and the change records (CM-A2); `kaava-mockups`, shot names, pairing, the review block's `look` and scores, the look history (CM-A3); the inbox (CM-A4); `image_read` in its allowed folders only (CM-A5); Capture in a hidden headless Edge, sealed, with outside hosts blocked (CM-A6, tested with a stand-in `msedge.exe`); the report kinds, `Leeway::waits_line` and the bridge refusals (CM-A7); the fuzz pass and the source gates (CM-A8).
- **CM-B (desktop + role texts):** `GraphDetail` split out of `BuildMapGraph` (CM-B0); the Change or add… sheet and the mockups row on the CoS sheet (CM-B1); the change-request prompt per leeway level, Look only, and "the mockup decides the look" in every brief and role body (CM-B2); the Build Map's change chip, marks, Cancelled row, change and look-question cards and the change history (CM-B3); the compare overlay and the review card's Look row (CM-B4) with Capture… (CM-B5); hand mutants, all killed (CM-B6).
- **The migration is 0024** (`0024_cos_changes.sql`, numbered at merge): `spec_revs`, `inbox`, `capture_origins`, `look_history`, and a **`captures`** table this plan didn't list: the sealed captures kept (id, project, sealed path, size, screen), for the 7-day and 64 MiB-a-project expiry and Clear all.
- **The reader handshake (`client_features`).** A plan with `reopened` or `cancelled` would make an older desktop's `checkPlan` refuse the whole plan, so the supervisor sends the old shape (those states as `unknown`, the change fields left out) until a connection says it reads `cos_changes`: `{"type":"client_features","features":["cos_changes"]}`, sent once after `welcome`, before the watches (if it comes later, the watched plans are sent again). The desktop sends it once per `welcome` that lists `cos_changes`, and never otherwise (`protocol.ts` `clientFeaturesMsg`, `clientFeatures.main.test.ts`; the shared fixture `client_msgs.json`). The phone never sends it, and the bridge refuses it (`bridge_allow.json`; the phone's built files don't contain the word).
- **Leeway, one rule on both sides.** The desktop's cards follow `Leeway::waits_line` exactly (`cosView.ts` `waitsLine`, given the plan's tasks): at Plan, then go, a `change_plan` waits when it cancels a ticket or reopens a merged one (`done`, or with a `merged` commit). The three `leeway:` sections of `cos_roles.md` each end with a "Change requests:" sentence (a `change_plan` always waits at Ask, at Plan only on a cancel or a reopened merged ticket, never at Goal-level; a `look_question` at every level; `feasibility` never), and `cos_contract.rs` checks those words against `waits_line`.
- **Not done yet:**
  - The mechanical usability facts (contrast against the design tokens; focus order and accessible names through CDP) have no contract types: the Usability row shows only the reviewer's judged scores.
  - The real-Edge CM7 check (the Edge processes' connections during a capture are loopback only) is hands-on **H-CM 7**; the tests use a stand-in.
  - The joint items: the harness case `cmidle` (CM5), CM9's CDP marks, DESIGN §7d's change chip and Cancelled row, and the first test case of §8 as a fixture project.

### Measured 2026-11-29 (evening round)

- **CM5's harness case `cmidle`, added on the measuring branch (not run yet):** it uses `cosidle`'s load, with a change applied. `ui-perf.mjs cosfolder --changes 1` writes:
  - `{root}/mockups/` with its `index.md` (a `kaava-mockups` block, one screen replaced) and two made-up mockups;
  - `{root}/shots/` with a shot;
  - the goal's `changes/C1.md` and `spec-revs/rev-1.md`.
- **What the case measures:** the four more folders the `cos` watch looks at, with nothing changing. The Graph view is open and the page is left unfocused for 10 s: 0 frames wanted. Then the supervisor's switches are counted for 60 s (Wake `CM5`: `cos-watch` and `fs-watch-cos` 0 wanted).
- **What it doesn't cover:** CM5's change sheet open with 3 staged files, the overlay and the Look row. The case covers the watched folders, not those surfaces.
- **Tests:** `ui-perf-lib.test.mjs` passes, and `COS_CASES` now includes `cmidle`.
- **Not run:** the evening round stopped for the user before it. K7 (`pnpm k7`, main `e8a7424`) passes for CM12's chunks: CosChange 2.94 / 5, CosChanges 2.40 / 3, MockupCompare 4.03 / 5, mockups 4.86 / 6, mockupText 1.05 / 6, lookcompare 0.61 / 6.

### Measured 2026-11-30 (overnight round)

Main `3b3125c`, bin `perftest-3b3125c`, against `perftest-e292a06`; the method is in the Spy plan's Task 13, "Measured 2026-11-30 (overnight round)". `cmidle` 2 rounds, the bins alternated.

| # | Case | Budget | `e292a06` | Head `3b3125c` | Verdict |
|---|---|---|---|---|---|
| CM5 (its watched folders) | `cmidle`: a change applied (`mockups\` with its index, `shots\`, `changes\C1.md`, `spec-revs\`), nothing changing; the Graph view open, 10 s unfocused, then 60 s of switches | 0 supervisor wakeups from the watch; UI 0 frames | `cos-watch` and `fs-watch-cos` 0; 0.20-0.21 switches a second; UI 0 | `cos-watch` and `fs-watch-cos` **0**; **0.19-0.22** switches a second in all (`claude-link` and `usage` 0.03-0.07); UI **0** frames, recalcs, layouts, renders, Graph renders | **PASS** |

- The case covers the four more folders the `cos` watch looks at. CM5's change sheet with 3 staged files, the overlay and the Look row open are not in it.
- K7 (CM12): CosChange 2.94 / 5, CosChanges 2.40 / 3, MockupCompare 4.03 / 5, mockups 4.86 / 6 (measured on `e8a7424`; not re-read on `3b3125c`): **PASS** there.

## Risks

- **The lead doesn't follow the order** (it edits the spec before the `change_plan` waits): shown as a mismatch (a spec rev newer than an unacknowledged `change_plan`), never blocked or undone.
- **Repo size:** mockups are committed. A file over 5 MB shows "large mockup (12 MB): committed with the goal" on its row before the send, so the user can shrink it first.
- **HTML mockups with outside files** render incomplete in Kaava, by design (privacy). The note says so; a PNG export is the fix.
- **Edge's own network:** the host rules block name lookups for every host but loopback. Edge could still try a literal IP; CM7 checks the processes' connections during a capture, and a failure there disables Capture until fixed.
- **Shots that don't exist:** the agents may not save them. "no shot" is shown honestly, with Ask for a shot. The first version never pretends to have looked.
- **A reviewer's eye is not a measurement:** its notes are labelled as the Spec review's, and the later hint (§2.8) stays a hint.

## Questions for the user

**All six decided "yes" by the user (2026-11-29).** On a score, the user asked "why not a similarity score?"; the answer and the agreed direction are in "The similarity score" below.

1. **Attached mockups go through Kaava's own inbox, never straight into your project.** Kaava copies each dropped, picked or pasted file into its data folder; the prompt gives the lead their paths and hashes; the lead copies them into `{root}/mockups/` with dated names. Kaava deletes its copy once it sees the lead's (same hash), or after 7 days, or on Clear all. **Recommended: yes.** **Decided 2026-11-29 (the user): yes.** **Decided 2026-11-29 (the user): yes.** **Decided 2026-11-29 (the user): yes.** **Decided 2026-11-29 (the user): yes.** **Decided 2026-11-29 (the user): yes.** **Decided 2026-11-29 (the user): yes.**
2. **Mockups are committed with the goal's other files; shots are not.** `{root}/mockups/` and its `index.md` are committed by the agents (the mockups are part of the spec), with a warning before the send for a file over 5 MB. `{root}/shots/` is gitignored by the lead, as `reports/` is. **Recommended: yes.**
3. **A spec revision keeps every old revision.** `spec.md` is always the current one, with `rev: N` in its front matter and a Revisions list; before each revision the lead freezes the old text as `spec-revs/rev-<N>.md`; Kaava flags a frozen file that changes. **Recommended: yes.**
4. **Change plans wait by leeway:** at Ask, always; at Plan, then go, only when the plan cancels a ticket or reopens a merged one; at Goal-level, never (budget and outside-the-goal still wait). A look question (something Claude can't match in a mockup) waits at every level, stopping only that ticket. **Recommended: yes.**
5. **Kaava's own capture is for this PC's own pages only.** Capture… opens a `localhost` URL or a file in the project in a hidden headless Edge, with every outside host blocked, after your OK per origin; captures stay sealed in Kaava's data unless you click Hand to the lead. For desktop apps and everything else, the implementers save screenshots into `{root}/shots/`. **Recommended: yes.**
6. **The Spec reviewer also checks the look** (no new reviewer): it adds a verdict and notes per screen, shown as a Look row with a side-by-side compare. The first version has no similarity score; a computed hint (palette and structure counts, labelled "hint") may come later, off by default. **Recommended: yes.**

## The similarity score (discussed 2026-11-29)

**Why there is no raw pixel score in the first version:** a mockup and the built screen differ in ways that aren't defects: placeholder text against real data, a font that renders differently, a different window size, platform anti-aliasing. A pixel or SSIM figure such as "72 %" can't tell those from real misses, so the same number can mean "nearly perfect" or "wrong layout". A number that misleads invites agents to tune for the number rather than the design.

**What can be meaningful, in order:**
1. **A rubric score from the Spec reviewer:** layout, colour, type, spacing and components, each 1–5 with a one-line reason, shown per screen as "Look 4.2 / 5" and charted over the change history. It costs only the reviewer's existing turn. It is a judgement, so it is labelled as one.
2. **A computed hint, off by default and labelled "hint":** the palette's distance to the design tokens, and for Kaava and web pages the DOM's structure (regions, their order and rough sizes) against regions marked on the mockup.
3. **A pixel difference only for same-size, same-content pairs** (Kaava's own screens against its own references), as the existing `compare.py` already does.

**Decided 2026-11-29 (the user): include the rubric score, plus a usability score and a feasibility score.** All three are judgements, labelled as such, each 1–5 per criterion with a one-line reason, shown per screen and charted over the change history:

- **Look** (Spec reviewer, after build): layout, colour, type, spacing, components, against the newest mockup.
- **Usability** (Standards reviewer, after build): clarity of labels and hierarchy; affordances (what's clickable looks clickable); keyboard reach and focus order; contrast and text size; empty, loading and error states; feedback after actions. Where Kaava can check something mechanically (contrast against the design tokens; focus order and accessible names in the DOM for Kaava and web pages, read through the existing CDP path), the reviewer is given those facts and the card marks them "checked" apart from the judged ones.
- **Feasibility** (the lead, or the architect when the team has one, **when a mockup is imported, before any ticket is built on it**): how realistic the mockup is to build here. Effort against the plan's sizes; platform limits (what the stack can't render as drawn); missing states the mockup doesn't show (empty, error, small screens); missing assets (icons, images, fonts and their licences); and conflicts with the existing design system. A low score raises a `look_question` with the specific gaps, so you can fix the mockup in ChatGPT before Claude spends tokens on it.

Formats: the reviewers' `kaava-review` block gains `scores: [{axis: look|usability, screen, criteria: [{name, score, reason}]}]`, and a new `feasibility` report line (`{kind: "feasibility", mockup, criteria: [...], gaps: [...]}`), both additive; older builds ignore them. The card shows "Look 4.2 · Usability 3.8 · Feasibility 4.5 (judged)". No score is ever a gate by itself; each criterion's reason is shown beside it.

Lane split: CM-A reads and checks the new fields (0.5 h); CM-B shows them, the chart over revisions, and the role-text changes for the reviewers and the lead (1.0 h); the mechanical usability facts are CM-A's (0.5 h). About 2 agent hours on top of the plan's 15.25.
