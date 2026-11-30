# Chief of Staff: from a goal to a running, logically shaped team (plan)

**Status:** planned 2026-11-28 on main `cd13187`. The base flow is built (lanes CS-A, CS-B and CS-C, then the joint lane: see "As built: the joint lane" in §7); Part S's lanes SM-A and SM-B are built too (see "As built: Smart mode" in Part S), its hands-on and measuring series still to do. The questions at the end were all answered "yes" on 2026-11-28: each recommended answer is decided.

**Credit.** The working pattern comes from Matt Pocock's skills (github.com/mattpocock/skills, MIT licence):
- `in-progress/chief-of-staff`;
- `engineering/to-spec`, `to-tickets`, `implement-spec` and `code-review`;
- `productivity/grilling`.

They were read on 2026-11-28 as public pages. Kaava adapts their ideas and copies none of their text. Kaava neither installs these skills nor depends on them. When a project already has them, Kaava may offer to use them (§2.9).

## 0. Goal

The user asked (2026-11-28) for Kaava to help build agent teams and swarms in a logical pattern. A user with a goal should get to a running team that is:
- **interviewed:** the decisions are made before work starts;
- **specified:** a spec, then tickets in a task graph with blocking edges;
- **shaped from that graph:** team leads per area, implementer slots per ready frontier, and a model and effort per role;
- **run on the Build Map:** ready, running, blocked and merged, unlocking as tickets merge;
- **remembered:** a dated project log;
- **reviewed** on two separate axes, Standards and Spec;
- **improved** by occasional retro offers.

Every step stays within Kaava's rules. Later, **Smart mode** (Part S) lets team leads pick each agent's model and effort themselves, within guardrails Kaava shows.

The pattern, as Kaava adapts it:
- **The Chief of Staff is the lead.** It is a coordinator that delegates to fresh-context subagents **by pointer**. A briefing is context pointers, the goal, what is ruled out, and the scope.
- **Results come back outcome first.** Each report leads with what happened and what needs a decision.
- **Memory is a dated wiki.** Every claim is dated, and a superseded claim is marked, never rewritten.
- **Large work goes spec → tickets → implement.** Each implementer works in its own worktree. One merger merges into one integration branch, and the review comes at the end.
- **Changes to the environment are offers only.** The user accepts them.

### The rules (non-negotiable; every part below keeps them)

- **R1.** `claude` starts exactly as the user typed it. Kaava changes the environment only: no `--agents`, never `--continue`. `claude --worktree <name>` is used only where an existing, approved path already uses it (Isolate, the runner's isolated step).
- **R2. Kaava never types into a Claude tab on its own.** It never types `/model` or `/effort`. Every prompt Kaava composes is put in the composer, where the user sees and can edit it, and only the user's Enter or click sends it. That is how Team Builder's existing launch works (`state/teams.ts` `interview`: "The lead's interview prompt fills the composer at launch; the user's Enter sends it").
- **R3. Kaava never edits `~/.claude` or any committed settings.** Kaava's only writes into a project are:
  - the approved `effortLevel` key in `.claude/settings.local.json`;
  - approved files in `.claude/agents/kaava/`.

  For each, the exact contents are previewed, there is one Approve, and there is Undo (`agent_files_write`, `write_files_approved`; the S5s allow-list is unchanged). **Everything else in the repo (the spec, tickets, plan, log, context pack, reports and reviews) is written by Claude agents in the user's sessions.** Kaava only reads it.
- **R4. Kaava runs no mutating git.** Branches, merges and commits are done by Claude agents (the merger subagent), never by Kaava. Kaava's git reads go through `git.rs` and are plumbing only, under S1. The one exception (decided by the user, 2026-11-29; docs/plans/2026-11-29-new-project.md): Kaava may run `git init` itself, on the user's click, only in a new, empty folder it just made for a new project. No add, no commit, no config writes, no hooks, no remote, never in an existing folder or repo. The Chief of Staff itself still runs none.
- **R5. No plugin is installed or relied on.** Skills already present are detected and offered, never required.
- **R6.** Low CPU and **0 idle wakeups**. Estimates are given in **agent hours**.

## 1. What exists and is reused

| Piece | Where | Used for |
|---|---|---|
| Team Builder: the tree, presets, Check, Launch, the interview prompt, the protection check (shared tree, load), saved teams | `ui/TeamBuilder.tsx`, `state/teams.ts`, `playbooks/format.rs` (`TeamSpec`, `check_team`) | step 3: the team shaped from the graph is a `TeamSpec` the user edits here |
| Describe, and the `kaava-team` block read from a reply | `playbooks/describe.rs` (`newest_block_of`), `TeamReply` | step 1: the same reader takes a `kaava-questions` block |
| Per-agent model and effort through approved files | `agents/claude/agent_files.rs`, `ui/AgentFiles.tsx`, `TeamNode.picks` | the role briefs as file bodies; the architect chip; Smart's routing brief |
| The playbook runner, the run strip, Strategy Studio | `playbooks/run.rs`, `hub.rs`, `ui/RunStrip`, Studio | the preset "Spec → tickets → parallel build" (§2.8) |
| The plan reader `kaava.build-plan/1` (it ignores unknown fields), the plan watch, sealed `plan_versions`, the timeline | `build_plan.rs`, `plan_watch.rs` | the task graph as schema v2, backward compatible (§3.1) |
| The plan survey | `plan_survey.rs` | finding an existing spec or tickets, and detecting skills |
| The Build Map board and evidence, Mission Control, team controls (Interrupt, Stop) | `ui/BuildMap.tsx`, `state/buildmap.ts`, `ui/TeamControls.tsx` | the run view (§2.4) |
| The Spy (`Child.model`, `agent_type`, `depth`, `branch`), Peek | `agents/claude/spy.rs`, `kaava-ipc/src/spy.rs` | drill-down only (§2.4) |
| Review cards (Asked, Changes, Checks, Risks; Approve) | the review plan, Part A | the two-axis section (§2.6) |
| The usage messages and the forecaster ("est.") | `usage/` | the budget per lead (Part S) |
| `git.rs` with an allow-list and S1 | `git.rs` | two new read-only calls (§3.5) |

**New:**
- the `cos` folder reader (the log, the context pack, the reports, the reviews, the offers);
- the questions panel;
- the shaper that turns a graph into a team;
- the role bodies;
- the frontier view;
- the log panel;
- the review's two-axis section;
- the offer cards;
- in Part S: spend, budgets and the routing ledger.

## 2. The user flow, step by step

### 2.1 Start

The user opens **Start → Chief of Staff…** (also under Team Builder's presets, Studio's Presets, and a Mission Control row). A small sheet opens (the `Cos` chunk):

```
┌ Chief of Staff · kaava-IDE ──────────────────────────────── ✕ ┐
│ Goal  [ add offline reading with resume ▌                    ] │
│ Folder  docs/cos/offline-reading/   (spec, tickets, pack, log) │
│ Lead  ① S01 (idle) ▾   or  ○ New Claude tab in its own worktree│
│ Found in this project: to-tickets, tdd skills → [Use them]     │
│                                [Cancel]   [Fill the composer]  │
└────────────────────────────────────────────────────────────────┘
```

1. The user types the goal.
2. The user confirms the folder (§3.0; question 2). The folder is a Kaava setting in `state.db`, and choosing it writes nothing to disk.
3. The user picks the lead: an existing idle Claude tab, or **New Claude tab in its own worktree**. A new tab is the runner's isolated step: exactly `claude --worktree kaava-s<NN>-cos-<slug>` (the isolated session's own name rule, `worktree.rs`: `kaava-s<NN>-` and the words `cos-<slug>` made a slug of at most 30 characters, so the goal's slug is cut at 26), started on this click (R1). Its branch becomes the integration branch (question 4).
4. **Fill the composer** puts the **interview prompt** (§4.1) into the composer, addressed to the lead. Nothing is sent until the user presses Enter (R2).

### 2.2 The interview (grilling, in the lead's tab, with Kaava's answer panel)

**Decided here (question 1): the lead interviews, in its own tab.** Kaava shows each round in a panel.

Why:
- **Kaava has no model of its own.** A design tree and good recommended answers need a model that has read the repo, so only the lead can produce them.
- **Facts are looked up, not asked.** The grilling pattern says a subagent looks up facts. The lead can start a cheap read-only scout for that, and Kaava can't.
- **Kaava's part is small.** It makes answering quick and keeps it visible, the same as Describe does with `kaava-team`.

The interview runs like this:
1. Each round, the lead writes its numbered questions in prose, plus one fenced `kaava-questions` block (§3.3). Each question has a recommended answer, worded so that "yes" accepts it. A round asks only the **frontier**: questions whose prerequisites are settled.
2. When the lead's turn ends, Kaava reads the newest block. This is `describe::newest_block_of` with the new fence, through `ClientMsg::QuestionsReply { session_id, after }`.
3. The **questions panel** (docked above the composer) shows each question with its recommendation, a **Yes** toggle (on by default) and an answer field.
4. **Answer** writes "1. yes / 2. no: keep the cache in memory / 3. yes" into the composer. The user presses Enter to send it.
5. When the lead's block says `"done": true` with a summary, the panel shows the summary and **Confirm**. Confirm fills the composer with "Confirmed. Write the spec and the tickets as agreed." The user sends it.

**Changed 2026-11-30 (the user's decision: "Approve/Answer sends").** In the first greenfield run the user clicked Approve on the lead's question and nothing happened in the terminal: the answer only filled the composer, which was not shown, so nothing reached the lead. Now **Answer and Confirm** (and on the Build Map, an Ack card's **Acknowledge** and an offer's **Accept**) send on the click: the click is the user's send. The text is exactly what steps 4 and 5 (and `ack <id>`, "Offer accepted: …") say, to the lead's one tab, through the composer's own `compose` with `hold` (held while the lead works; skipped at a dialog or a draft, it goes again at the tab's next state change). Once per card: the card says sending, waiting, sent or failed (and why), and a second click or a stale card is refused. Everything else (goals, briefs, the build prompt, Decline…, Let it run…, "Tell the CoS…") still only fills, and Kaava never answers Claude's own permission or trust dialogs. Code: `ui/cosAnswer.ts` (`answerLead`), `state/compose.ts` (`deliver`); tests: `ui/cosAnswer.test.tsx`, `ui/CosStart.test.tsx`, `cos.source.test.ts`.

If the block is missing or malformed, the panel says "No questions block in S01's last reply; answer in the tab", and the tab works as usual. The interview never depends on the panel.

### 2.3 Spec → tickets as a task graph

The lead (or the architect it starts, §2.3a) writes these files in the chosen folder:
- `spec.md`: to-spec's sections (Problem, Solution, User stories, Implementation decisions, Testing decisions, Out of scope, Notes);
- `contracts.md`: the interface contracts and risky decisions, as dated ADR-style entries;
- `tickets/NN-slug.md`: one tracer-bullet ticket per file (§3.2).

The graph goes into **`docs/BUILD-PLAN.md`**: a new phase per spec, a task per ticket, in **schema v2** (§3.1, question 3). That file is already a Build Map source, so the board, the revisions banner and the timeline work with no new watcher.

The lead stops for review. The Build Map opens in its **Graph** view (§2.4) showing the draft: every ticket, its blocking edges, its area and its size. Kaava's checks show in a quiet line, for example "Graph: 14 tickets, 3 areas, widest ready frontier 4; no cycles". A cycle, an `after` that names an unknown id, a ticket file that is missing, or an id used twice is flagged, never fixed.

The user then does one of two things:
- **Ask for changes**: the composer, prefilled with "Change the tickets: ▌";
- **Shape the team** (§2.3b).

#### 2.3a The architect tier (used sparingly)

The architect is a subagent node with role `architect`. It writes the information the others work from (the spec, `contracts.md`, the ticket briefs and the risky decisions), and then it is done. It is **not** a constant chat partner. The others read its artifacts by pointer.

- **Its model is a user pick (decided 2026-11-28; floor corrected the same day):** a chip, **Opus** or **Fable**, per team or per project.
  - **Opus** defaults to effort **high**, and the user may raise it to **xhigh** or **max**. The architect's picker offers nothing below Opus at high: no lower effort and no other model.
  - It works like the existing model and effort picker. The choice is written as the architect's agent file `model:` and `effort:`, with one Approve and Undo (§2.3b). Fable shows an effort chip only if its docs list effort levels.
  - `max` is fine here: it is a subagent file's `effort`, not a settings level.
- **When the lead's brief starts it:** cross-cutting design, real ambiguity left after the interview, or a high blast radius (a schema, a protocol, persistence, security). It is skipped for a goal with one area and no new interface, where the lead writes the spec itself.
- **Its spend is shown on a line of its own** (§2.4, Part S).

#### 2.3b The team, shaped from the graph

**Shape the team** opens Team Builder with a proposed tree from `shapeFromGraph(plan, preset)`, a pure function in the `teamShape` chunk:

```
Lead (tab, own worktree = integration branch)       Opus · high
├─ Architect                                          Opus · high   [Opus high▴ | Fable]
├─ Scouts ×2           read-only, write only the pack Sonnet · low
├─ Team lead: supervisor (subagent)                   Opus · high
│   └─ Implementers ×3 (= widest ready frontier, capped)  Opus · medium · own worktree
├─ Team lead: desktop (subagent)                      Opus · high
│   └─ Implementers ×2                                    Opus · medium · own worktree
├─ Merger (one, serial, in the lead's worktree)       Opus · low
└─ Reviewers: Standards, Spec (parallel, at the end)  Opus · medium
Limits: 12 agents out · 4 at once · this PC runs 8 comfortably
```

The shaping rules:
- **Team leads.** One team lead per `area` that has 3 or more tickets, at most 6 (the existing cap). With one area, or 6 or fewer tickets, the tree is flat: the lead starts implementers itself. A team lead is a **subagent** by default, so there is one session and one integration branch. **Own tab** is the existing option: that tab works on an area branch, and the lead's merger merges the area branch in.
- **Implementer slots.** One per ticket in that area's **widest ready frontier** (computed over the graph), capped by the area's share of the parallel limit and by `MAX_TEAM_SUBAGENTS` (8). Each implementer's file carries `isolation: worktree`. The protection check flags an implementer without it. Worktrees land under `.claude/worktrees/`, where the 2026-11-28 real-Claude run showed `.claude/agents/kaava/` is still visible.
- **Models and efforts.** The default comes from the user's preset, **Opus ladder**: the lead on Opus high, team leads Opus high, implementers Opus medium, the merger Opus low, reviewers Opus medium, scouts Sonnet low, and the architect as picked. The user's model preference is "Opus at varying effort". The user asked for cheaper scouts, so their default is Sonnet low, with Haiku offered. Every node keeps its pickers.
- **Caps.** Total and parallel come from the existing limits, prefilled from the graph: total = tickets + scouts + architect + merger + 2 reviewers + team leads; parallel = min(the widest frontier, "this PC runs N comfortably" minus the live tabs). The load warning is the existing one.
- **The protection check** is the existing shared-tree check, plus: every implementer isolated; one merger; the merger and the lead in the same tree (expected, and not flagged); scouts with `tools` limited (§4.3).

The user edits the tree (drag, labels, pickers) and clicks **Check**. Then **Per-agent models → Preview files** shows every `.claude/agents/kaava/kaava-*.md` with its **role body** (§4) and the lead's `effortLevel` line. One **Approve** writes them, through the existing path with its Undo. Then **Launch** puts the lead's **build prompt** (§4.2) in the composer, and the user's Enter sends it.

### 2.4 The run on the Build Map

**Status comes mainly from the leads (decided 2026-11-28).** Subagents report to their team lead. Each lead appends **outcome-first reports** at milestones and on a slow heartbeat. Those reports, read with the plan file, are Kaava's main source. Spying on individual subagents (the Spy's child list, Peek) is an **on-demand drill-down**, never the default feed.

**How a lead reports without Kaava typing anything. Chosen: an append-only report file per lead, beside the plan.** The file is `<folder>/reports/<lead-name>.jsonl`, one JSON object per line (§3.4). The plan file's task `state` stays the graph's truth, and the lead updates it at the same milestones.

Why this rather than a marked block in the lead's transcript:
- **Team leads are usually subagents.** A block in a subagent's transcript is in a sidechain file, and reading it continuously is exactly the per-subagent spying the user wants off by default. A file the team lead writes is read the same way whether that lead is a tab or a subagent.
- **Cheap to read.** An append-only file is read from its last offset (bytes appended since). There is no transcript parsing: transcript lines are large and often usage-laden, and the Spy's thread is A1's known cost.
- **Durable and adapter-neutral.** A report file survives compaction, a Kaava restart and a resume, and it works the same for a future Codex lead (the adapters plan). Transcript formats differ per CLI.
- **One file per lead,** so parallel team leads never interleave their appends.
- **The cost:** the files are in the repo. The `reports/` folder is gitignored by the lead (the lead's write, its own `.gitignore` of `*`). They are also useful history; question 2 covers keeping them.

**Cadence.**
- **Milestones, written at once:** `started`, `done` (merged), `failed`, `blocked`, `retry`, `needs_you`, `budget` (Part S), and `final`.
- **A heartbeat** while the lead has work running, **no more often than every N minutes** (N = 10 by default, at least 5; question 7). It carries the counts and what is running.
- No report is written when nothing is running.

**Stale or missing reports.** The line under each lead reads one of:
- "last report 14:02";
- **"report late"**: no line for 2 × N minutes while the lead's tab is Working or its plan has working tickets. It is amber.
- **"no reports yet"**: a lead the run started more than N minutes ago with no file.
- **"ended without a final report"**: the lead's tab ended or went Idle with tickets still `working`.

Each of these offers **Ask for a status**, which fills the composer with "Report status for your tickets in your report file: ▌". The user sends it (R2). Kaava never guesses a state from silence. A ticket the plan says is `working` while its lead is late shows "Working? · report late" (MC10's stale mark).

**The Graph view** (the Build Map's new toggle **Phases · Graph**, in the `BuildMapGraph` chunk) puts the current spec phase's tickets in five columns:

```
Ready (2)        Running (3)                  Blocked (5)        In review (1)   Merged (3)
○ T05 cache API  ◐ T02 schema · supervisor    ◌ T07 ← T02,T03    ◎ T04 · merger  ✓ T01 a1b2c3d
○ T06 settings   │ Opus·med · tries 1 · 14:02 ◌ T08 ← T05        │               ✓ T03 …
                 │ scouted ✓  report 14:02     …                 │
Supervisor lead: 3 running · 1 ready · last report 14:02 · Opus 3, Sonnet 2 · est. 410k tokens
Desktop lead:    report late (no line since 13:31) [Ask for a status]
Architect: done 13:10 · est. 95k tokens (Fable)       Scouts: pack 6/6 sections, 1 stale
```

The columns:
- **Ready:** `not_started`, and every ticket in its `after` list is `done`. Kaava computes this; it is never written.
- **Blocked:** `not_started` with an `after` not yet done. It names the tickets it waits on.
- **Running** is `working` or `needs_you`. **In review** is `in_review`. **Merged** is `done`, with the merge commit (§3.1 `merged`).
- **Failed** shows in Running with a red mark and its `tries`.

**Unlocking.** When a report or a plan change marks a ticket `done`, the frontier is recomputed (one render) and newly ready tickets move to Ready. **Starting their implementers is the lead's job** (the implement-spec loop in its brief). Kaava does not start them. If the lead is **Idle** while Ready is non-empty, Kaava offers **Nudge the lead**: the composer filled with "T05 and T06 are ready (their blockers merged). Start them within the limits." The user sends it.

**Caps.** A lead's reports carry `running` and `out`. Above the lead's parallel cap or total cap, its line shows "5 running · cap 4" in amber. Kaava never intervenes by typing. The hard cap is the optional `CLAUDE_CODE_MAX_CONCURRENT_SUBAGENTS` in the lead's tab environment (question 5; env only, R1).

**Evidence beside each ticket** (MC10, honest):
- the lead's last report about it;
- commits whose subject names its id (the existing `LogRecent`);
- **merged, confirmed** by `Call::Ahead` (§3.5): `rev-list --count <integration>..<branch>` is 0;
- "scouted ✓ / stale / not scouted" (§2.5a);
- the plan's `tries`.

A disagreement shows a stale mark. For example, the report says done but the branch is not in the integration branch: "Merged? · T02's branch has 2 commits not in cos/offline".

**Drill-down.** A ticket's **Peek** opens its implementer's screen when it is a tab. **Show subagents** expands the Spy's child list for that lead's tab, read on demand (Part S, §S.3).

### 2.5 Memory: the dated project log

The log lives at **`docs/cos/log/`**, project-wide and shared by every goal (question 2). The lead appends to it, and Kaava shows it read-only in **Log** (the Build Map's header menu; the `CosLog` chunk).

- **`index.md`** lists every page, one line each: `- [Cache design](cache.md) — 2026-11-28`.
- **Pages:** one topic each. **Every claim is dated** and, for code, tied to a commit: `- (2026-11-28, a1b2c3d) The cache is keyed by URL. — src/cache.rs:40`.
- **Superseded, never rewritten.** A claim that changes gets a new dated line. The old line is kept and marked `~~…~~ superseded 2026-11-29 → (link)`. Sources are cited, not copied.
- **Ingest, Query, Lint** are the lead's operations, written in its brief (§4.2). It queries the log before decisions and briefings, and ingests learnings after each milestone.
- **Kaava's mechanical lint**, shown as quiet counts, never fixed by Kaava:
  - undated claims;
  - pages not in `index.md`;
  - index lines without a page;
  - a strikethrough with no "superseded" link;
  - present-tense words ("currently", "now") in claims.

  **Ask the lead to lint** fills the composer.

Why the repo and not Kaava's data: the lead must be able to read and append to the log, and agents can't reach `state.db`. Kaava writing the log would also break R3.

#### 2.5a Context scouts and the context pack ("backbone information")

Before implementers start, the lead's brief has it start **scouts**: cheap, read-only agents on Sonnet low by default, Haiku offered. They write a **context pack** at **`docs/cos/context/`** (question 2), one file per section:
- `modules.md`: the files and modules involved;
- `interfaces.md`: the public interfaces and types;
- `conventions.md`: naming, errors and tests;
- `rules.md`: the invariants and the project's rules (its `CLAUDE.md`, its plans);
- `commands.md`: the build and test commands;
- `pitfalls.md`: the known pitfalls.

Each section file starts with `<!-- kaava-pack rev=<commit> at=<date> -->`. Each claim is a dated line that cites a file and line or a commit, in the log's style.

- **Scouts are read-only.** Their agent file has `tools: Read, Grep, Glob, Write`, and its body allows writes to the pack's files only. A tool list can't restrict paths. So Kaava checks after the fact: the collision radar's touch index for the scout's child lists every file it wrote. Any write outside `docs/cos/context/` is a **Risk** on the lead's review card ("Scout wrote src/x.rs"), never blocked silently and never fixed by Kaava.
- **Implementers get pointers, not pastes.** Each ticket's `context` field lists sections (`interfaces#plan-message`), and its brief says "read these sections first".
- **Freshness.** When the repo watcher sees HEAD change in the integration worktree (event-driven), Kaava makes one `Call::TreeDiffNames { from: <pack rev>, to: HEAD }` read (§3.5) per section rev. A section is **stale** when a file it cites changed. Its citations are parsed once per pack change.
- **On the Build Map:** each ticket shows **scouted ✓** (its sections exist and are fresh), **stale · 3 cited files changed since a1b2c3d**, or **not scouted**. **Re-scout stale sections** fills the composer for the lead with the section names.
- **Citation check, as a Standards item** (§2.6): each ticket's `## Report` section (§3.2) should name the pack sections the implementer used. The review card counts them: "5 of 6 reports cite the pack; T04 cites none". The count comes from the text and is never inferred.

### 2.6 Review: two axes, side by side

When every ticket is merged, the lead's brief starts **two reviewer subagents in parallel**, each on a fresh context and pointed at the integration branch's diff from its fixed point:
- **Standards** writes `<folder>/reviews/standards.md`. It checks the repo's documented standards (`CLAUDE.md`, `CONTRIBUTING.md`, the plans' conventions) and a baseline of code smells, where a documented standard wins and anything tooling already enforces is skipped.
- **Spec** writes `<folder>/reviews/spec.md`. It checks the code against `spec.md` and the tickets.

Each report is about 400 words. Each ends with a `kaava-review` block (§3.3) and a one-line summary.

The lead's review card (the review plan's expanded card) gains a **Review** section with **two columns, Standards | Spec, side by side, never merged or re-ranked**. Each column shows the findings with their file and line and the axis's one-line summary. Kaava adds one mechanical Standards item of its own, the pack-citation count (§2.5a), labelled "Kaava's check".

The card's actions:
- **Fix the findings**: the composer asks the lead to fix them in one fresh implementer, as implement-spec does;
- **Approve**: Kaava's own mark, no git (N16);
- **Open**.

The merge to `main` is the user's own act, in a session (question 4).

### 2.7 Retro offers

- **The lead's retros:** a retro after about 1 in 5 subagent sessions, failures first. It goes to `docs/cos/log/retros/YYYY-MM-DD-<topic>.md` with at most one `kaava-offer` block (§3.3).
- **Kaava's own triggers,** read from evidence:
  - a ticket with `tries ≥ 2`;
  - a stale report or pack;
  - a cap passed;
  - a scout writing outside the pack.

  Each becomes the same kind of offer, worded as a suggestion ("T04 needed 3 tries; ask the lead for a retro?").
- **Offers are cards, one at a time,** on the Build Map's footer, newest first, with **Accept**, **Not now** and **Never for this**:
  - A **brief tweak** (for example "implementers: run the crate's tests, not the workspace's") opens the agent-files preview with that role body's addendum. It goes through one Approve and has Undo. The addendum is kept in `TeamNode.notes`.
  - An **environment or convention** change (a lint rule, a test database) fills the composer for the lead: "Offer accepted: … Make the change and log it." The user sends it.
- Nothing is accepted automatically. A dismissal is kept in `state.db`.

### 2.8 The preset: "Spec → tickets → parallel build" in Strategy Studio

A built-in playbook (`state/playbooks.ts`, and Studio's Presets). Its steps:

| # | To | Text | Gate (`when`) |
|---|---|---|---|
| 1 | the lead | the interview prompt (§4.1) | ◇ the user's Confirm in the questions panel (new `when: questions_done`) |
| 2 | the lead | "Write the spec and tickets as agreed …" | ◇ the plan has the spec's phase with tickets (`tasks`, existing) |
| 3 | Team Builder | **Shape the team** (a UI step: nothing is sent) | ◇ the agent files approved (new `when: team_approved`) |
| 4 | the lead | the build prompt (§4.2) | ◇ every ticket `done` (`tasks`) |
| 5 | the lead | "Run the two-axis review …" | ◇ both review files read (new `when: reviews_read`) |

Each send is a click (C11). Studio shows the preset with its Steps · Text and can save variants, for example a flat team with no architect.

### 2.9 Skills already in the project

The plan survey also lists the **names** of skill folders that have a `SKILL.md`, read-only. It looks in the project's `.claude/skills/` and, for names only, in the user's `~/.claude/skills/`. It matches `grilling`, `to-spec`, `to-tickets`, `implement-spec`, `code-review` and `tdd`, with or without a plugin prefix. When some are found, the Chief of Staff sheet offers **Use them**. That only rewrites the composed prompts ("use your to-tickets skill to write the tickets, in the format below"). Kaava never installs, enables or requires one (R5).

### 2.10 The leeway dial (how much the architect and leads may decide alone)

The user's framing (2026-11-28): the speed of semi-autonomous builds depends on how much leeway the architect gets. The dial is a chip per team, or per project as its default. It is set by a click, and like every brief change it goes through the agent-files preview, one Approve and Undo, because each level is **written into the briefs** (the lead's build prompt and the architect's and team leads' files).

**The levels**, refined:

| Level | The user approves | The architect and leads may, on their own | Report kinds that wait for the user's **Acknowledge** |
|---|---|---|---|
| **1 · Ask** | the spec, the tickets, the team, then each phase's start | nothing beyond their tickets | `replan`, `scope`, `reroute`, `budget`, `outside`, `phase` |
| **2 · Plan, then go** | the spec and the tickets, once | re-split a ticket; add follow-up tickets inside the spec's scope; re-route models within the allowlist; reorder the frontier; all within the caps and budget | `scope`, `budget`, `outside` |
| **3 · Goal-level** | the goal, the budget and the guardrails (caps, allowlist, folder) | write and revise the spec and tickets themselves; reshape the team's slots within the caps | `budget`, `outside` (anything beyond the goal, or a change to the guardrails) |

How the levels work:
- **Acknowledge is the only way past a stop point.** A report line marked `"ack": true` (§3.4) tells the lead to wait. Its brief says to stop that branch of work until a message `ack <id>` (or `no <id>: …`) arrives. Kaava shows the line as a card on the Build Map with **Acknowledge** and **Decline…**. Each fills the composer, and the user sends it (R2).
- **At every level:**
  - Kaava never types;
  - writes are the approved ones only (R3), and Kaava runs no mutating git (R4);
  - caps and budget are enforced by warnings and stop points (the `budget` kind always waits);
  - the user sees every report and can **Stop** or **Interrupt** (M3.2's team controls).
- **On the Build Map:** the current level is shown in the header chip ("Leeway: Plan, then go") and on each lead's line when a team differs.
- **Its effect is measured,** per run and per level, from the reports and git:
  - **time to merged ticket:** `started` → `done` per ticket, the median;
  - **tokens per ticket:** from `spawned` and `spend`, "est." where estimated;
  - **rework rate:** tickets with `tries ≥ 2`, plus Spec and Standards findings per merged ticket.

  The Build Map's **Effect** line shows them by level, with the number of runs: "Plan, then go: median 38 min to merge · est. 140k tokens/ticket · rework 12 % (3 runs)". It never shows a comparison from fewer than 2 runs per level. The figures are kept in `state.db` (`cos_runs`: project, run, level, ticket counts, medians; numbers only).
- **The default is question 9.**

### 2.11 Claude Code's own features, used where they already do the work (checked against code.claude.com, 2026-11-28)

- **`/goal`** (code.claude.com/docs/en/goal; verified):
  - What it does: it sets a completion condition of up to 4 000 characters. After each turn, the small fast model judges the condition **from the conversation only** (it runs no command). The goal clears when met, when judged impossible, or on an error you have to fix. While subagents or background shells run, the evaluation waits, with check-ins every 30 minutes by default (`CLAUDE_CODE_GOAL_CHECKIN_MINUTES`).
  - Costs and requirements: evaluator tokens are billed on top. It needs workspace trust and hooks not disabled. It works only as a command at the start of a message in a **session**, so not inside a subagent.
  - **Use:** at leeway 2 and 3, the composed build prompt (§4.2) may start with `/goal every ticket of phase {id} in docs/BUILD-PLAN.md is done and {test command} exits 0, or stop after {N} turns`, behind a **Keep working until done (/goal)** checkbox, off by default. The user sends it. It is a single-recipient message, so MC2's rule against `/` to many still holds.
  - Implementers are subagents, so their briefs loop on their own tests (TDD) instead. A team lead in its own tab can get the same checkbox for its area.
  - Kaava never types `/goal` itself, and it shows the goal's state only from the transcript's verdict lines (to confirm in the recording).
- **Agent teams** (code.claude.com/docs/en/agent-teams; verified):
  - What they are: experimental, and on only with `CLAUDE_CODE_EXPERIMENTAL_AGENT_TEAMS=1`, which can be set through the environment. Teammates are separate Claude instances. A shared task list has pending, in progress and completed, dependencies shown as blocked, and claiming under file locking. It is kept at `~/.claude/tasks/{team-name}/`, the team config at `~/.claude/teams/{team-name}/config.json` (a `members` array), and mailboxes at `~/.claude/teams/{team-name}/inboxes/`.
  - Limits: no nested teams; a teammate's subagents run in the foreground; no resume of in-process teammates; task status can lag. On Windows without tmux, teammates run inside the lead's terminal. Turning teams on also turns named subagents into teammates.
  - **Kaava's choice (question 10):** team leads stay **Kaava tabs or subagents**, and Kaava does not set the variable. The existing rule ("Kaava never turns that experimental feature on") holds. If the user runs agent teams themselves, the controller plan's M3.1 applies: the team's task list is a second Build Map source, read-only from `~/.claude/tasks/{team-name}/` (its file format isn't documented; to record first), labelled "can lag", with teammates "via the lead" (MC6).
- **Agent view** (code.claude.com/docs/en/agent-view, research preview; verified): `claude agents` is one screen of background sessions, grouped by state (Working, Needs input, Idle, Completed, Failed, Stopped), with peek and reply. Background sessions edit in their own worktrees under `.claude/worktrees/`. It is a switcher: no dependency graph, no ticket frontier, no team leads, no per-node models, budgets or leeway. Kaava's Build Map is the plan view over the same kind of sessions, and the two coexist. Kaava doesn't read `~/.claude/jobs/*/state.json`, which the docs call unstable.

**Others, briefly** (from the project-model research, `docs/research/2026-11-27-project-model.md`, and public pages):
- **Conductor:** worktrees and diff review.
- **Orca:** a multi-agent IDE with mobile. It writes hooks and has opt-out telemetry.
- **AgentsRoom and Nimbalyst:** kanban built from cards.
- **Vibe Kanban:** community-maintained since April 2026.

None of them shows a **task graph with team leads, per-node models, budgets and a leeway dial**, read honestly from the agents' own files. That combination is Kaava's angle.

## 3. Data formats

### 3.0 The folder

The default is **`docs/cos/`**:
- `log/`, project-wide;
- `context/`, the pack, project-wide;
- `<goal-slug>/`: `spec.md`, `contracts.md`, `tickets/`, `reports/` (gitignored by the lead), `reviews/`.

The user can pick another folder under the repo. The choice is per project in `state.db` (`cos_folders`). Kaava writes nothing there (R3).

### 3.1 The plan, schema v2 (`kaava.build-plan/2`, in `docs/BUILD-PLAN.md`)

This is a superset of v1. `build_plan.rs` already ignores unknown fields, so a v1 reader shows a v2 plan as before.

```json
{
  "schema": "kaava.build-plan/2",
  "title": "Offline reading",
  "cos": { "folder": "docs/cos/offline-reading", "integration": "cos/offline-reading" },
  "phases": [{ "id": "S1", "name": "Offline reading (spec)", "spec": "docs/cos/offline-reading/spec.md" }],
  "tasks": [{
    "id": "T02", "phase": "S1", "name": "Cache schema", "does": "…",
    "state": "not_started | working | needs_you | in_review | done | failed",
    "after": ["T01"],
    "area": "supervisor", "size": "S | M | L",
    "ticket": "docs/cos/offline-reading/tickets/02-cache-schema.md",
    "owner": "kaava-supervisor-lead", "branch": "worktree-agent-…",
    "context": ["interfaces#cache", "commands#tests"],
    "model": "opus", "effort": "medium", "tries": 1, "merged": "a1b2c3d"
  }],
  "revisions": [{ "at": "2026-11-28T14:02:00Z", "by": "S01", "summary": "tickets written", "reason": "…" }]
}
```

- **Blocking edges** are `after`, as in v1. `done` means **merged into the integration branch**.
- **Sizes:** S is under an hour of one agent's work, M is one context window, L should be split (the shaper flags an L).
- **Limits:** 400 characters per text (as v1), 200 tasks, 16 `after` entries, 8 `context` entries.
- **Parser rules** (C8 and C18, extended): an unknown state shows as unknown; a cycle is reported once and its tickets are never Ready; a dangling `after` is named; 0 tickets are invented.

### 3.2 A ticket file (`tickets/NN-slug.md`, written by the lead or the architect)

```markdown
---
id: T02
title: Cache schema
area: supervisor
size: M
after: [T01]
context: [interfaces#cache, conventions#errors, commands#tests]
---
## Goal        (user-facing behaviour, one vertical slice through every layer)
## Acceptance  (the tests that must fail first, then pass)
## Out of scope
## Report      (the team lead fills it from the implementer's report: outcome first, decisions
                needed, model and effort, pack sections used, commits)
```

Kaava reads only the front matter's `id` (checked against the plan) and the `## Report` section (the citation check), each capped at 64 KiB.

### 3.3 Fenced blocks Kaava reads (each the newest of its fence; strict JSON; a bad block is ignored and named)

- **`kaava-questions`** (in the lead's reply), for example: `{ "round": 2, "questions": [{ "n": 1, "q": "…", "recommended": "…", "why": "…" }], "done": false, "summary": null }`. At most 12 questions and 600 characters each.
- **`kaava-review`** (in `reviews/*.md`), for example: `{ "axis": "standards | spec", "findings": [{ "severity": "high | medium | low", "file": "src/x.rs", "line": 40, "text": "…" }], "summary": "…" }`. At most 40 findings.
- **`kaava-offer`** (in `log/retros/*.md`), for example: `{ "id": "R3", "at": "2026-11-28", "kind": "brief_tweak | environment | convention", "role": "implementer", "text": "…" }`.

### 3.4 A lead's report line (`reports/<lead-name>.jsonl`, append-only)

```json
{"v":1,"at":"2026-11-28T14:02:11Z","lead":"kaava-supervisor-lead","kind":"done","ticket":"T02",
 "outcome":"Merged a1b2c3d; 6 tests added, all pass.","decisions":["T07 needs a migration: OK?"],
 "running":2,"out":5,"spawned":[{"role":"implementer","ticket":"T02","model":"opus","effort":"medium","outcome":"pass","tries":1,"tokens":null}],
 "spend":{"tokens":null,"est":true}}
```

- **`kind`** is one of `started`, `done`, `failed`, `blocked`, `retry`, `needs_you`, `heartbeat`, `budget` or `final`, or one of the leeway kinds `replan`, `scope`, `reroute`, `outside` and `phase` (§2.10).
- **Acknowledgement fields:** `"id": "R12"` (unique per lead) and `"ack": true` when the line waits for the user. Whether a kind waits is set by the leeway level in the lead's brief. When the brief says a kind waits and the line doesn't, Kaava shows it as a mismatch ("replan R12 went ahead without your Acknowledge at Ask"): honest, not blocked.
- **`outcome` comes first** and is at most 400 characters. `decisions` lists what needs the user.
- **`tokens`** is what the lead knows, from its Agent tool results (Part S). Otherwise it is null, and Kaava fills in "est." from the usage data.

**Reading.** Each file is read from its last offset, and only whole lines count. A file of 4 MiB or more is read from its last 256 KiB. An unknown `kind` is shown as "other", and a bad line is skipped and counted. Lines are kept in memory only: not stored, not sealed, and gone on restart. They are re-read from the file, which is the source.

### 3.5 Git reads (new `git.rs` calls; plumbing; S1 covers them)

- `Call::Ahead { base, tip }` runs `rev-list --count <base>..<tip>`: whether a ticket's branch is merged.
- `Call::TreeDiffNames { from, to }` runs `diff-tree -r --name-only -z <from> <to>`: the files changed since the pack's rev.

Both are refs or commit ids checked by `plain_path`'s sibling `plain_ref`, and never a worktree read or an index write.

## 4. The role briefs (agent-file bodies and the lead's prompts)

They are rendered by `agent_files.rs` per `TeamNode.role` (new field: `architect | scout | team_lead | implementer | merger | reviewer_standards | reviewer_spec`, absent meaning today's generic body). Labels, the folder and the limits are filled in. Each is at most 2 000 characters, shown in full in the preview, and the same Approve and Undo apply. The tone throughout: pointers, not pastes; outcome first.

### 4.1 The lead's interview prompt (composer; the user sends it)

> You are the Chief of Staff for this goal: {goal}. You coordinate; you delegate work to fresh-context subagents by pointer (files, commits, sections), never by pasting. First, interview me in rounds to settle the design. Keep a design tree; each round ask only the questions whose prerequisites are settled, numbered, each with your recommended answer worded so that "yes" accepts it. Look facts up yourself (start a read-only subagent if needed); ask me only for decisions. End each round with one ```kaava-questions block in this shape: {example}. When nothing is left to decide, send the block with "done": true and a short summary, and wait for my confirmation. Change no file until I confirm. Read docs/cos/log/index.md first if it exists.

### 4.2 The lead's build prompt (composer, after Approve; the user sends it)

> Build the spec in {folder} through its tickets in docs/BUILD-PLAN.md (phase {id}). Work on this worktree's branch {integration}: it is the integration branch. Loop: compute the ready frontier (not_started tickets whose `after` are all done); start one implementer per ready ticket by its agent name, within {total} agents out and {parallel} at once; each works in its own worktree. When one reports done, have kaava-merger merge its branch into {integration}, one merge at a time; set the ticket's state, `merged` and `tries` in the plan; recompute the frontier. Before the first implementer, have the scouts write or refresh docs/cos/context/ (sections named in the tickets). Use kaava-architect only for cross-cutting design, ambiguity or a high blast radius. Leeway is {level}: {the level's permissions from §2.10}; for {the kinds that wait}, write the report line with "ack": true and stop that branch of work until I send "ack <id>" or "no <id>: …". Report: append a line to {folder}/reports/{name}.jsonl at each started, done, failed, blocked or retry, and a heartbeat at most every {N} minutes while work runs (shape: {example}); ask your team leads to do the same in their own files. Keep docs/cos/log/ (dated claims, superseded never rewritten; query it before briefing). Run a short retro after about 1 in 5 subagent sessions, failures first, into log/retros/. Never merge into main, never push, and ask me before anything outside the spec.

### 4.3 Agent-file bodies (abridged here; the full text is a fixture, `fixtures/cos_roles.md`, tested)

- **`kaava-architect`:**
  - write spec.md, contracts.md and the ticket briefs for {goal}, from the interview summary and the log;
  - date every decision; mark superseded ones, never rewrite them;
  - no code; finish when the artifacts are written;
  - report outcome first: what you decided, what still needs the user.
- **`kaava-scout`** (`tools: Read, Grep, Glob, Write`):
  - read only;
  - write only under docs/cos/context/, in the sections named;
  - each claim on a line, dated, citing file:line or a commit;
  - put `<!-- kaava-pack rev=… at=… -->` first;
  - no opinions, no fixes;
  - report the sections written and anything surprising.
- **`kaava-<area>-lead`** (team lead):
  - own the area's tickets;
  - brief each implementer by pointer: the ticket file, its context sections, what is ruled out, the scope;
  - one implementer per ticket, in its own worktree;
  - collect their reports into each ticket's `## Report`;
  - append your report lines to reports/{name}.jsonl (milestones, and a heartbeat at most every {N} minutes);
  - stay within {total} and {parallel};
  - escalate decisions to the lead; don't make them.
- **`kaava-impl-<area>`** (`isolation: worktree`):
  - start from the integration branch's tip, and check that first;
  - read the ticket and its context sections;
  - TDD: a failing test first, then the code, then the test passing;
  - merge the integration tip into your branch before reporting;
  - report outcome first, then decisions needed, the pack sections used, your commits, and the model and effort you ran on.
- **`kaava-merger`:**
  - merge the named branch into {integration}, one at a time, in the lead's worktree;
  - resolve conflicts only where the intent is clear, otherwise stop and report;
  - run the tests after the merge;
  - never touch main, never push;
  - report the merge commit and the test result.
- **`kaava-review-standards`** and **`kaava-review-spec`:**
  - review `git diff {fixed}...HEAD` on one axis only;
  - write at most 400 words to reviews/{axis}.md, ending with a ```kaava-review block;
  - don't edit code.

## 5. Protocol additions (all behind `welcome.features`, additive)

**`FEATURE_COS = "cos"`**, listed only with `persist`:
- **The folder.** `ClientMsg::CosFolder { project }` → `ServerMsg::Cos { project, folder?, goals: [CosGoal], log: LogLint, pack: PackState, offers: [Offer] }`. `ClientMsg::SetCosFolder { project, folder }` is a Kaava setting.
  - `CosGoal { slug, spec?, tickets, reports: [LeadReport], reviews: { standards?, spec? } }`
  - `LeadReport { lead, last_at?, state: fresh | late | none | ended_no_final, running?, out?, recent: [ReportLine ≤ 20] }`
  - `PackState { sections: [{ name, rev?, at?, claims, stale_files }] }`
  - `LogLint { pages, undated, orphans, dangling, unlinked_strikes, present_tense }`
- **Watching.** `ClientMsg::WatchCos { project }` → `Cos` at once, then on each change, at most 2 a second. `UnwatchCos`.
- **The questions panel.** `ClientMsg::QuestionsReply { session_id, after }` → `ServerMsg::QuestionsReply { session_id, block?, line?, message? }`.
- **Offers.** `ClientMsg::OfferDismiss { project, id, never }` (state.db).
- **The plan.** `plan`'s tasks gain the v2 fields (optional, absent when empty). `plan` gains `frontier: { ready, blocked, cycles }`, computed by the supervisor so every client agrees.
- **The playbook runner.** It gains `when: questions_done | team_approved | reviews_read` (forward-compatible, as the existing `when`).
- **Agent files.** `TeamNode.role?`, `TeamNode.notes?` and `TeamSpec.architect?` (`{ model: opus | fable, effort?: high | xhigh | max }`; anything below Opus high is refused by `check_team`). Agent-file previews render the role bodies.
- **The bridge** (CP9) takes `watch_cos` read-only. It refuses `set_cos_folder`, `questions_reply` and `offer_dismiss`. The every-variant tests and `bridge_role.rs` are updated, and the relay forwards none of it.
  - **As built (2026-11-28): the phone refuses `watch_cos` too**, as it refuses every Chief of Staff message, and the joint lane left it so. **Open note:** `watch_cos` could later be allowed for the phone, read-only. It sends only what the folder holds (no write, no typing), so it fits CP9's read-only role. It would need the phone's own view of the Build Map's Graph and lead lines, a size check of the `cos` message on the relay, and the every-variant and `bridge_role.rs` tests changed with it. Until a phone plan asks for it, it stays refused.
- **Fixtures:** `fixtures/cos_msgs.json`, both ways, with the v1-client test as in every plan.

**Schema:** one migration, numbered at merge: `cos_folders (project, folder)`, `cos_offers (project, id, state, at)`. Both plain: paths and ids only.

## 6. Gates (CS1–CS12, on top of C1–C20, V, X, U and A)

| # | Gate | Budget | How |
|---|---|---|---|
| CS1 | **Never types without a click** | 0 bytes typed by the questions panel, Shape, Nudge, Ask for a status, Re-scout or offers until the user's send; no `/model` or `/effort` anywhere | source test (no `type_checked`, `compose` or `send_input` in `cos/`); e2e with the fake Claude |
| CS2 | **Writes only what was approved** | S5s's allow-list unchanged (agent files and the settings key only); 0 bytes written under the cos folder or `docs/BUILD-PLAN.md` by Kaava | `rs_static.s5_static`; tree hashes over an e2e run |
| CS3 | **No mutating git** | the two new calls on S1's list; the spawn log shows only allow-listed reads | `s1.py`; `git.rs` tests |
| CS4 | **Parsers never invent** | plan v2, tickets, reports, the log, pack citations and the three blocks, over fixtures and a fuzz pass: never a panic; 0 tickets, reports or findings invented; a cycle never Ready | unit tests; a fuzz corpus |
| CS5 | **Idle costs nothing** | a run with 3 leads, none reporting, 60 s: 0 cos wakeups; 0 timers (lateness is computed when a message is built or the view renders, never on a timer); UI 0 frames with the Graph view open | `idlewake`; fake timers; new harness case `cosidle` |
| CS6 | **CPU, from the leads** | 3 leads reporting each minute plus heartbeats, 12 tickets: supervisor ≤ baseline **+ 0.05**; UI **+ 0.0** with the board hidden, ≤ **+ 0.1** shown | `ui-perf.ps1` case `cosrun` (stand-in leads append lines) |
| CS7 | **Reads stay small** | a report append reads only the new bytes; a HEAD change makes ≤ 1 `TreeDiffNames` per pack rev; the log is re-read only on its folder's change | counters in tests |
| CS8 | **Graph view speed** | 60 tickets: first render ≤ **50 ms**, re-render after a change ≤ **16 ms**, DOM ≤ **900** nodes | CDP mark `kaava:cosgraph` |
| CS9 | **Freshness** | a report line appended → the board changed p95 ≤ **1 s**; a questions block → the panel shown ≤ **300 ms** after the turn end | e2e |
| CS10 | **Honest lateness** | "report late" exactly at 2N (fake clock), never while nothing runs; "ended without a final report" only from the tab's state | unit tests |
| CS11 | **Bundle** | main **+ ≤ 0.5 KB** gzip JS, **+ 0** CSS; lazy chunks alone: `Cos` (sheet, questions panel, offers) ≤ **6 KB**, `BuildMapGraph` ≤ **5 KB** (the `BuildMap` chunk +0: it is at 9.46 of 12), `CosLog` ≤ **3 KB**, `teamShape` ≤ **3 KB**, TeamBuilder ≤ its 10 KB cap, the review section ≤ **+ 1.5 KB** in its chunk | `pnpm k7`; `k7.test.ts` holds the new files out of main |
| CS13 | **Leeway is honest** | each level renders exactly its permissions and waiting kinds into the briefs (golden texts); an `ack` card from a line with an `id` that says `"ack": true` or whose kind waits at the level (E2E run 2); a mismatch shown, never hidden; Effect figures only with 2 or more runs per level, "est." where estimated | unit tests; `fixtures/cos_roles.md` per level |
| CS12 | **Privacy** | goals and report text: in memory only; a marker string in a goal: 0 plaintext in `state.db`, `-wal` and the log (the runner's sealing holds as C19) | `state_privacy.rs` extended |

## 7. Tasks and lanes (base flow)

The contract comes first: lane A's **CS-A0** lands the fixture (`fixtures/cos_msgs.json`, plan v2 samples, `fixtures/cos_roles.md`) in the first 0.5 h. Lanes B and C build against it.

### Lane CS-A: readers, protocol, git (supervisor + ipc). About 7.25 agent hours

**Owns:**
- `crates/kaava-ipc/src/cos.rs`, the `plan.rs` additions, `fixtures/cos_msgs.json`;
- `crates/kaava-supervisor/src/build_plan.rs` (v2 and the frontier);
- the new `cos/` (`mod.rs`, `reports.rs`, `log.rs`, `pack.rs`, `reviews.rs`, `offers.rs`, `watch.rs`);
- `git.rs` (the two calls), `plan_survey.rs` (skill names), `messages.rs`, `server.rs`, the migration, the bridge lists.

| Task | What | h |
|---|---|---|
| CS-A0 | the contract: fixtures, wire types, the v1-client test | 0.5 |
| CS-A1 | plan v2 and the frontier (ready, blocked, cycles, dangling); C8 and C18 extended | 1.0 |
| CS-A2 | reports: offset reading, lateness, `LeadReport`; CS7 and CS10 | 1.25 |
| CS-A7 | leeway: the ack kinds and mismatches, `cos_runs` and the Effect figures (medians from report times, tries, findings) | 0.75 |
| CS-A3 | the log lint, pack citations and freshness (`TreeDiffNames` on HEAD change), reviews and offers blocks | 1.5 |
| CS-A4 | the watcher (non-recursive per folder, `.md` and `.jsonl` only), `WatchCos`, coalescing ≤ 2/s; CS5 | 0.75 |
| CS-A5 | `Ahead` and merged evidence; skill detection; the bridge; the migration | 0.75 |
| CS-A6 | the fuzz corpus and the source tests (CS1, CS2, CS3) | 0.75 |

### Lane CS-B: interview, shaping and roles (desktop state + agent files). About 6.75 agent hours

**Owns:**
- `playbooks/format.rs` (`role`, `notes`, `architect_model`, the new `when`s), `playbooks/describe.rs` (the fence), `playbooks/run.rs` (the conditions);
- `agents/claude/agent_files.rs` (role bodies, `tools`), `fixtures/cos_roles.md`'s text;
- `apps/desktop/src/state/teams.ts`, the new `state/teamShape.ts`, `state/playbooks.ts` (the preset and the prompts), `ui/TeamBuilder.tsx` (Shape from plan, the architect chip, roles);
- the new `ui/Questions.tsx` and `ui/CosStart.tsx` (the `Cos` chunk).

| Task | What | h |
|---|---|---|
| CS-B1 | the prompts (§4.1, §4.2), the `kaava-questions` reader and the questions panel | 1.25 |
| CS-B2 | `shapeFromGraph`: areas, widest frontier per area, caps, the Opus ladder, the protection check's new items | 1.25 |
| CS-B3 | roles in the format and in agent files: bodies, `tools` for scouts, `isolation` for implementers, the architect chip through the approval and Undo | 1.5 |
| CS-B4 | the Chief of Staff sheet, the folder setting, Use them (skills), the Strategy Studio preset and its three `when`s | 1.0 |
| CS-B6 | the leeway dial: `TeamSpec.leeway`, its chip, the per-level brief text in the role bodies and the build prompt, through the agent-files approval; the optional `/goal` start of the build prompt (off by default) | 1.25 |
| CS-B5 | mutants by hand (send without a click, a shaped implementer without a worktree, a scout with Edit, the architect model not written) | 0.5 |

### Lane CS-C: the run view, log, review and offers (desktop UI). About 5.75 agent hours

**Owns:**
- the new `ui/BuildMapGraph.tsx`, `state/frontier.ts` (the view model only; the frontier comes from the supervisor), `ui/CosLog.tsx`, `ui/Offers.tsx`;
- the review card's two-axis section (`ui/Review*.tsx`, its chunk);
- `ui/BuildMap.tsx` (the Phases · Graph toggle and the header's Log, a few lines);
- `ui/MissionControl.tsx` (the row's Chief of Staff… entry and the late-report count);
- `state/cos.ts`.

| Task | What | h |
|---|---|---|
| CS-C1 | `state/cos.ts` (parse `Cos`, watch only while a view is open), the Graph view: columns, lead lines, caps, evidence, stale marks; CS8 | 2.0 |
| CS-C2 | Nudge, Ask for a status, Re-scout (composer fills only); scouted / stale per ticket | 0.75 |
| CS-C3 | the Log panel (read-only, lint counts, Ask the lead to lint) | 0.75 |
| CS-C4 | the review's Standards / Spec columns, Kaava's citation item; the offer cards and their routes (agent-files preview, or composer) | 1.0 |
| CS-C6 | the leeway chip on the Build Map, the Acknowledge / Decline cards (composer fills), the Effect line | 0.75 |
| CS-C5 | mutants by hand (columns merged, findings re-ranked, a late lead shown fresh, a timer for lateness) | 0.5 |

### Joint: gates, docs and hands-on. About 1.5 agent hours

- CS5, CS6, CS8 and CS9 with the harness's new cases `cosidle` and `cosrun`;
- DESIGN §5 and §7d updated;
- the As built notes;
- `docs/hands-on/` items.

**Base total: about 21.25 agent hours** (the leeway dial and `/goal` option included), about 8 elapsed with three lanes.

**Merge friction:**
- `messages.rs`, `server.rs` and the fixtures belong to lane A only.
- `TeamBuilder.tsx` belongs to lane B, and `BuildMap.tsx` to lane C (a toggle only).
- `agent_files.rs` belongs to lane B.
- The migration number is taken at merge.

### Hands-on checks (H-CS; real Claude only with the user's OK, in the excluded test folders, with the plugin side-cost warning first)

1. **The interview.** A goal → three rounds in the panel, Yes to all, then Confirm. Nothing is sent until each Enter. Check the tab's input history for stray bytes.
2. **Spec and tickets.** The Graph view matches the ticket files, and a planted cycle is flagged.
3. **Shape → Preview files → Approve → Undo → Approve.** The bytes match the preview. The `effortLevel` line goes back on Undo. `git status` shows nothing outside `.claude/agents/kaava/` and the settings key.
4. **A run of 4 tickets, 2 parallel.** Implementers in their own worktrees. Merges by kaava-merger. Ready unlocks after each merge. A lead stopped mid-run shows "report late" at 2N.
5. **Scouts.** The pack is written and cited. A commit to a cited file marks it stale. A planted scout write outside the pack shows as a Risk.
6. **The review.** Two columns, side by side; the citation count.
7. **Leeway.** At Ask, a lead's `replan` waits and shows an Acknowledge card. The card's composer fill sent → the lead goes on. At Plan, then go, the same re-split only reports. The header chip shows the level.
8. **To confirm by the recording:**
   - the `tools` front matter is applied;
   - the file's `effort` is applied (still open from 2026-11-28);
   - `CLAUDE_CODE_MAX_CONCURRENT_SUBAGENTS` caps a session;
   - a team lead subagent can start its own implementers (the depth of 3).
   - how `/goal`'s verdicts appear in the transcript (for showing the goal's state).

   **Recorded 2026-11-28** (Claude Code 2.1.330, `claude -p --setting-sources project,local --no-session-persistence --strict-mcp-config`, a scratch repo in the excluded test folder; about 9 short prompts on Haiku and Sonnet):
   - **`tools` is applied.** A `kaava-scout` file with `tools: Read, Grep, Glob`, asked to create a file with Write, answered "MISSING TOOL Write" and no file was made.
   - **Nesting works.** A `kaava-teamlead` subagent (Sonnet) started `kaava-heron`, which answered. The run's `modelUsage` shows Haiku, so the nested subagent ran on **its own file's** model.
   - **The concurrency cap works.** With `CLAUDE_CODE_MAX_CONCURRENT_SUBAGENTS=1`, three parallel Agent calls gave one run and two refusals: "Concurrent subagent limit reached. You can run 1 subagents at once."
   - **Token counts come back.** The Agent tool's result carries `totalTokens`; the result record's `modelUsage` lists output tokens per model.
   - **`/goal` in a headless run.** A synthetic assistant message says "Goal set: <condition>", then the model's own turns say when it is met (3 turns for a condition already true). Under Git Bash, a leading `/goal` is rewritten to a Windows path unless `MSYS_NO_PATHCONV=1`; Kaava's composer fill isn't affected.
   - **Still open: whether the file's `effort` is applied.** The comparison run was spoiled because custom subagents start in the background, so the lead finished before the subagent answered. Redo it with `background: false` in the test files.
   - **Recorded later on 2026-11-28 (the main session): the agent file's `effort` is applied.** Claude Code 2.1.330, `claude -p --setting-sources project,local`, a Haiku lead delegating the same reasoning problem to two Sonnet subagent files identical but for `effort: low` and `effort: max`: Sonnet's output tokens were **530 at low and 1 588 at max** (about 3×), the same answer (152) both times. One sample, but a large difference.
   - **Also found: `background: false` does not keep a subagent in the foreground.** The lead's first result said "still running" and a second result record came later. Don't rely on it; leads reporting by milestone lines stay the design.
   - **Still unrecorded: the Agent tool's per-call `effort`.** Smart mode doesn't depend on it (see "As built: Smart mode": a Smart lead sets effort by starting a tier agent whose file holds it).
   - **Learned:** custom subagents start in the background by default, so a lead's turn can end before its subagents report. That supports leads reporting by milestone lines rather than Kaava waiting on turns.

### As built: the joint lane (2026-11-28, on main `240c7b9`, lanes CS-A, CS-B and CS-C merged)

The joint lane wired the seams the three lanes left. Each seam has a test that fails without it: each was checked by hand-mutating the wiring and watching the test fail.

**The preset, end to end.** `builtin:cos` now turns ready through the supervisor (`tests/cos_run_e2e.rs`, with the fake Claude and no real Claude):
- **`questions_done:<id>`:** `cos::questions::reply` (the `questions_reply` handler) tells `RunHub::questions_done(id, at)` when the block it read parses and says `"done": true`. A round, or a damaged block, is not the fact. The fact comes from the panel's read, so it needs the questions panel open, or a click on its Read again. The fake Claude's new `say-hex` command writes the lead's reply.
- **`team_approved`:** `agent_files::write` now also says which project's team the user approved (an out parameter; its body, which `parity_claude.rs` reads, is unchanged). The `agent_files_write` handler then tells `RunHub::team_approved(key, now)`. An Undo, Stop using them, or a refused write is not an approval. A preview alone is not one either (the e2e test checks this).
- **`reviews_read`:** `CosHub::on_reviews` is told, at each build, a goal whose Standards and Spec reviews are both there and each block read whole (`cos::watch::reviews_at`; the time is the newer file's). The server feeds it to `RunHub::reviews_read`. It is read only while a client watches the folder (`watch_cos`), as the rest of the folder is.

**The desktop's seams.**
- **The sheet reads the project's saved settings.** `CosStart` watches the folder while it is open and starts from the saved folder and heartbeat. It uses the saved leeway level too, except on a project's **first** run: no goal in its folder yet means Ask (question 9). It sends `set_cos_folder` only for a change from what is saved. The interview prompt names the folder chosen.
- **`cos.setLeads`:** once the lead's tab is known, the sheet names it (`kaava-lead`, with a client-only `since` time that is never sent). The Graph view's lead lines and its composer fills (Nudge, Ask for a status, Re-scout) then target that tab.
- **An accepted brief-tweak offer** adds its note to every saved-team node and subagent pick of the offer's role (`TeamNode.notes`, `SubagentPick.notes`). It saves the team through Team Builder's own save (`savePreset`, `playbook_save` of the same id, its steps as saved). It also opens the agent-files preview, as before.
- **`{root}`:** the role bodies (`fixtures/cos_roles.md`) and the build and interview prompts name the Chief of Staff folder (`{root}`: the goal folder's parent) rather than `docs/cos`, so a project's own folder works. CS-A's fixture shape test holds the placeholder and that no body names `docs/cos`. The Studio preset's built-in text (`builtin:cos` in `format.rs`) still says `docs/cos`: the sheet's prompts are the ones the flow fills.
- **"No reports yet" has its grace.** A lead with no report file reads "starting · the first report is due by 14:12" for its first heartbeat (N minutes), with no Ask for a status. It reads "no reports yet" only after that. The start is the sheet's pick of the lead, else when this client first saw the lead, so a restarted Kaava never says it early. As with lateness, it is computed when the view renders (the event clock), never on a timer.
- **Mission Control:** each project's run row has **Chief of Staff…**, opening its sheet, while the supervisor lists `cos`. It shows "N late", the count of leads the supervisor marked late in the `cos` message already kept. No watch or timer is added for it: a project whose folder no view watches shows no count.
- **Drill-down, on demand:** a picked ticket in the Graph view gets **Peek**, the existing Peek of its implementer's tab: the tab on the ticket's branch, from the plan's merge check, or one whose worktree names the ticket. It also gets **Show subagents**: the lead tab's Spy children, those on the ticket's branch or naming it (else all), listed only on the click.

**The load-flaky watcher test** (`cos::watch::tests::a_report_line_reaches_the_watcher_and_idle_costs_nothing`). Under load it found a real fault: the coalescing measured `MIN_GAP` from a build's **end**. A change during a slow build could start the next build as soon as that build ended, so starts could come closer than 500 ms apart. The gap now counts from the build's **start** (`next_due`). The test keeps all it proves:
- builds begin at least `MIN_GAP` apart, read from the hub's record of build starts, and no more than 2 a second over the burst's real window;
- idle costs nothing: no build, and no message, over 2 s once the watch has settled (it waits for a quiet second rather than a fixed sleep);
- latency: the median of three appends is seen within a second, reading only the appended bytes.

A new test checks the coalescing on a made-up clock with builds that take 0, 300 and 700 ms: starts at least `MIN_GAP` apart, each change built within `SETTLE + MIN_GAP`, and the last change always built.

**The harness.**
- `scripts/ui-perf.ps1` has two new cases, both with stand-ins only:
  - `cosidle` (CS5): 3 Claude stand-ins at their prompt, in a project with a v2 plan of 12 tickets and 3 leads, none reporting (`ui-perf.mjs cosfolder`). The Graph view is open, then the page is left unfocused 10 s. Then the supervisor's switches are counted (Wake `CS5`).
  - `cosrun` (CS6): the same project, with 3 stand-in leads each appending a report line a minute (`ui-perf.mjs cosleads`, a node process the run starts and stops). It measures the UI's and the supervisor's CPU with the board shown, then with it closed.
- The Graph view times each render as the measure **`kaava:cosgraph`**: from the render's start to its DOM committed, with its tickets and nodes and whether it was the first. Both cases read it as CS8's first render and re-renders (`ui-perf-lib.mjs cosGraphMeasures`).
- The scripts parse, and their pure parts are unit-tested. **No measuring series was run** (they open windows).

**The bundle** (K7, gzip 9): main JS 185.59 of 190 KB. `BuildMapGraph` 4.26 of 5, `CosBoard` 2.70 of 3, `cosFill` 3.68 of 4, `CosStart` 2.98 of 6, `teamShape` 1.54 of 3, `BuildMap` 9.98 of 12. TeamBuilder is unchanged at 9.42 of 10: nothing was added to it.

**Gates now covered:**
- CS1, CS2 and CS3: kept, and the preset's e2e types nothing but the step sent.
- CS4: kept.
- CS5 and CS6: the harness cases exist; the recording is still to be made.
- CS7: kept.
- CS8: the CDP mark exists. jsdom holds the DOM cap and a loose time; the budgets are for the real app's recording.
- CS9: a report line reaches the watcher within a second (median of 3) in the unit test; the panel's ≤ 300 ms is still to be measured in the real app.
- CS10: now with the grace period.
- CS11: the bundle, as above.
- CS13: kept, with `{root}`.

**Still to do: hands-on and recording.**
- The H-CS checks above, with the user's OK for real Claude and the plugin side-cost warning first.
- A measuring series of `cosidle` and `cosrun` against a baseline bin: CS5's 0 wakeups and 0 frames, CS6's +0.05 and +0.1, and CS8's 50 ms and 16 ms from `kaava:cosgraph`.
- CS9's questions panel ≤ 300 ms after a turn's end, in the real app.
- The recording items of H-CS 8.
- DESIGN §5 and §7d are not updated yet.

### As built: the E2E fixes, 2026-11-28 (on main `f597a31`)

A real end-to-end run of the Chief of Staff found the bugs below. Each fix has a test written against the bug as the run saw it (it fails on `f597a31`). Nothing here types into a tab, adds a write outside the approved two, runs mutating git, or arms a timer.

- **P, the prompts (high, and privacy).** The Confirm named "schema kaava.build-plan/2" and nothing else, so the lead searched `~/.claude`, ran `find` over the user's home and read Kaava's own source. Now (`state/cosPrompts.ts`):
  - every prompt (interview, Confirm, build) says **"Look nothing up outside this project: everything you need about Kaava's formats is in this message."** (`LOOK_NOWHERE`);
  - the Confirm carries the formats inline: a compact v2 skeleton (`planSkeleton`: one phase with its `spec`, one task with `ticket`, `after`, `area`, `size` and `state`; the states and sizes in words), the ticket file's template (`TICKET_TEMPLATE`: front matter, Goal, Acceptance, Out of scope, Report) and the `{root}` layout (the goal's spec, contracts, tickets, reports with its `.gitignore`, reviews; the log and the pack beside them). It stays under 2 200 characters; the interview under 1 400; the build prompt under 4 000.
  - **The stop depends on the leeway** (`confirmText(folder, skills, leeway)`): Ask stops for the review; Plan, then go stops once for the spec and the tickets; Goal-level doesn't stop (it says when they are written and waits for the build prompt, since the team is approved in Kaava first).
- **B2, the lead's worktree (high).** The lead writes the plan and `docs/cos` in its own worktree; Kaava read the main checkout. Now:
  - `cos::roots::worktree_root` finds the project's place in a lead tab's own worktree (from Claude's link folder, else the start folder and the worktree's name), only for a worktree **of the project's own repository** that exists.
  - `CosHub` (behind the new `welcome.features` entry `cos_worktree`) reads and watches the plan and the folder there while a lead the client names works in it (`Watched::root`; the same non-recursive watches, 0 idle wakeups, read-only). The settings stay the project's. The `cos` message says where it read (`CosState::root`).
  - The desktop follows: `cos.onRoot` → `plans.redirect`, so the Build Map, the Graph, Shape the team, the reports, the log, the pack and the reviews all read the worktree's files.
- **B3, the agent files in the lead's worktree (high).** The lead, started before the Approve in `.claude/worktrees/<name>`, answered "agent type kaava-lib-impl-1 was not found". The earlier recording showed a session there **does** see the main checkout's `.claude/agents/kaava/` when the files exist at its start, so the likely cause is that Claude Code's agent hot reload watches only the session's own project folder (**wrong: observed 2026-11-28 in run 2, there is no hot reload at all; see "E2E run 2 fixes"**). So the same Approve also writes the identical files into the lead worktree's `.claude/agents/kaava/`: `agent_files_preview` takes the team's `lead`; the preview shows the worktree's files (`mirror`) with the project's; the same token, the same exact-text check, the same `write_files_approved` (nested inside the project's all-or-nothing write; S5s's allow-list unchanged; `parity_claude.rs` now holds both calls after the token and the text checks); the same foreign-file, edited-file, name-taken and committed-file refusals; the folder's own `.gitignore` there too. The worktree's write is recorded as its own row naming the project's (migration 0021, `mirror_of`), so the **same Undo** puts both back; a worktree that is gone by then leaves only the project's files to go back, with a note.
- **B1, an untrusted folder (high).** A new worktree lead in a folder Claude hasn't trusted exits at once ("Workspace trust not yet accepted…", exit 1), and the sheet waited on a dead tab. Now the sheet sees the lead tab end and says: "S03 ended (exit 1) before the interview. Claude needs you to trust this folder first: open a plain Claude tab here and accept its question (Kaava never accepts it for you), then try again." with **Open a plain Claude tab here** (a plain `claude` in the project, the user's click) and **Try again** (back to the start step, the goal kept). The composer is no longer addressed to the dead tab. The exit is what is seen; the error text itself is not read.
- **B4, state lost on close (medium).** The sheet's state (the goal, the folder, the pick, the leeway, the lead and its key, the round's read time, the team shaped and as edited in Team Builder) is kept per project for the window (`cosDrafts`, the `Cos` chunk's module state; Team Builder tells each edit back through `TeamOpen.keep`). Reopening resumes at its step; **Back to the team** reopens the edited tree; the interview prompt is filled again only after **Start over**.
- **B5, a blocked ticket in Running (medium).** A ticket whose lead's newest line about it says `blocked` is in Blocked ("blocked · kaava-lead's report"), with the mark "Blocked? · the report says blocked, the plan says working", whatever the plan still says; a later line about it (a `retry`, a `started`) puts it back.
- **B9, the grace (low).** The lead's "no reports yet" grace counts from the build prompt's fill (`cos.started`, from Team Builder's Fill the build prompt), not from picking the lead. **Nudge the lead** is hidden until then (the team approved and the build prompt filled).
- **B10, the worktree's name (low).** The name is the isolated session's own rule: the sheet sends the words `cos-<slug>`, so the worktree is `kaava-s<NN>-cos-<slug cut at 26>` (30 for the words), and the sheet and §2.1 say so.
- **B11, the sheet over the Build Map's header (low).** The sheet opens at 136 px from the top (`.studio.cos-sheet`), below the Build Map's title, chips and close.
- **B12, observability.** The supervisor logs one line when `questions_done`, `team_approved` or `reviews_read` becomes true, once per new value, with no path or text of the user's ("cos: questions_done (session 3)", "cos: team_approved", "cos: reviews_read"). The sheet shows its own steps without a Studio run: "Interview ✓ · Team approved ✓ · Build prompt filled 14:02" (Build running once a ticket is working).
- **Scouts.** The build prompt now starts the scouts first, has the lead wait for them, and says "Start no implementer while a section its ticket names is missing". The Graph says "Scouts haven't run yet: N tickets started with the context pack at 0/6." with **Ask the lead to run the scouts** (a composer fill).
- **B8, the Plan updated banner (low).** The plan's revision `by` is the plan's own claim (the run saw it name a tab that didn't make the edit). Attributing an edit from a tab's transcript tool calls is not simple (it needs the Spy's per-call file list for every tab), so the banner now says it as the plan's: "Plan updated 14:02 · its revision says by S03: …".
- **B7, "Sent · not seen in the transcript" stuck (low): not fixed, noted.** The receipts match a prompt's hash in the session's transcript (line ends and ends normalised, a long paste matches whole). Offline, every path delivers late lines (a late record still delivers a `not_seen`). The likely cause is the lead in its worktree: its transcript lives under the worktree's own project folder, and the link the receipts follow may name the main checkout's until Claude's pid file is read again. To check with the recording below.
- **B6, the frozen page after a supervisor restart (medium): investigated.**
  - **Fixed:** the lead link is kept by the session's **key** (stable across supervisor runs), not its id or chip: after a restart renumbers the tabs (S03 → S02), the Build Map, the sheet and the watch follow the same session (`cos` keeps `key` with each lead, re-finds it from the session list, and keeps the links in this browser).
  - **Not reproduced:** the freeze. A renderer at 0 % CPU with every CDP call hanging is what a JS modal dialog looks like to CDP: the page waits on it, and nothing runs. Resume of a restored tab has three such dialogs (`window.confirm` for a folder that is gone, a conversation open elsewhere, or a launch profile that is gone). A restored lead's worktree folder that Claude removed on its exit takes the first. So the likely cause is a confirm the test's driver couldn't see, not a hang. Replacing those confirms with in-page questions is a follow-up (it touches the Resume flow in `main.ts`, outside this lane).
- **B13 (not a bug):** `claude` starts exactly as typed; unchanged.

**Protocol (additive, `welcome.features` `cos_worktree`):** `CosState.root?`; `agent_files_preview.lead?`; `AgentFilesPreview.mirror?` (`MirrorPreview { folder, files, unchanged }`); `agent_files_write.mirror_files` (empty: absent). No new message: the phone's refusals are unchanged. **Schema:** migration 0021 (`agent_file_writes.mirror_of`).

**The bundle** (K7, gzip 9): main JS 185.97 of 190 KB (+0.38), CSS 46.29 of 50 (+0). `CosStart` 3.81 of 6, `BuildMapGraph` 4.65 of 5, `AgentFiles` 2.13 of 5, `TeamBuilder` 9.45 of 10 (+0.03: two lines), `CosBoard` 2.69, `cosFill` 3.68, `teamShape` 1.54, `BuildMap` 9.98.

**New recording items** (real Claude, with the user's OK and the plugin side-cost warning first):
- **Hot reload in a worktree:** a session started in `.claude/worktrees/<name>` before agent files are written: does it see files written then into the main checkout's `.claude/agents/kaava/`, into its own worktree's, or only after a new session? (B3's fix assumes its own folder.) **Recorded in run 2 (2026-11-28): only after a new session; a resumed conversation is one.**
- **The trust exit:** the exact text and exit code of `claude --worktree` in an untrusted folder, and whether trusting the project folder in a plain tab is enough for the worktree (B1).
- **Receipts in a worktree:** which transcript folder a worktree session's prompt lands in, and whether the receipts see it (B7).

### As built: the E2E run 2 fixes, 2026-11-28 (on main `91717ca`; the run itself on `8be405d`)

A second real end-to-end run (Claude Code 2.1.330) found the items below. Each fix has a test written against the bug as the run saw it, checked to fail without the fix. Nothing here types into a tab, adds a write outside the approved two, runs mutating git, arms a timer, or adds a protocol message: the phone's refusals are unchanged, and no `welcome.features` entry was needed (`resume_agent` is the existing message).

**The key finding: agent files are not hot-reloaded** into a running session (observed 2026-11-28), not from the main checkout's `.claude/agents/`, not from the session's own worktree's. The lead, started before the Approve, got "Agent type 'kaava-scout-1' not found"; once its conversation was resumed (a new process), every kaava-* role resolved with its file's model. B3's assumption (mirror the files, then hot reload) was wrong. The mirror stays, since the lead's conversation resumed in its worktree reads its own tree's files. The flow changed instead:

1. **Load the team (high).** After a team Approve while the lead runs, Team Builder's build step (`ui/CosBuild.tsx`, its own lazy chunk) says "Claude loads agent files only when a session starts" and shows **Load the team: restart the lead's conversation**. Its in-page question says the current turn will end. On Restart, the lead's tab is ended (the user's confirmed click, `kill`). Once it has ended (the tab's own event, no timer), its conversation is resumed with the existing `resume_agent` (`claude --resume <id>`, the allowed exception; never `--continue`), whose checks now pick the lead's worktree (item 2). **Fill the build prompt** shows only once the resumed lead is up: its link moved and marked `loaded` after the Approve, and its first signals in. An ended lead gets **Resume** (no kill). A refused Resume leaves "starting again" with **Try again** (main.ts says why). Tests: `CosBuild.test.tsx`.
2. **Resume of a worktree lead starts in its worktree (high).** Claude moves a worktree session's transcript into the main checkout's folder on exit and records `relocatedCwd` there. Resume preferred it, so the lead came back in the project folder, the lead link was lost, and the Build Map and Mission Control said "No build plan". Now:
   - `resume.rs` `check`: the link's `cwd` comes first when it is a Claude worktree (`.claude/worktrees/<name>`) that is still there; then `relocatedCwd`, the link's, the start folder, as before. A worktree that is gone resumes where it relocated.
   - The lead link follows a Resume: main.ts's `resumed` tells `cos.resumed(from, to, key)`, so the link takes the new id and key (stable across restarts, as B6), is marked `loaded`, and the watch is sent again with it. The sheet follows the moved link too.
   - `roots.rs` `worktree_root` also takes a start folder inside the worktree (a resumed tab's), so `CosHub` keeps reading the lead's worktree.
   - The sheet says the trust error only for a lead that ended **before its first round** (`CosDraft.round`, set when a round's block is read). After one, it offers **Resume the lead** (the existing Resume, with its folder question in the page).
   - The lead picker offers every live Claude tab whose folder is the project or one of its worktrees: working ones too (marked), a resumed tab (the old `!before` filter dropped those, hence "only New Claude tab"), and a `claude` typed in a shell tab, told by the leading glyph and space Claude Code puts in its title.
3. **The prompts** (`state/cosPrompts.ts`; the reviewers' bodies in `fixtures/cos_roles.md`):
   - **Names from the approved team** (`agentNames`, exactly `agent_files.rs` `render`'s rule: `kaava-<slug>`, then `-2`… for a taken name, a tab-less team lead before its subagents; a parity test holds the Rust test's tree). The build prompt names the scouts, the lead's implementers (each again for another ticket), the team leads, the merger, the reviewers, and the architect only when the team has one. Run 2's `kaava-scout` (the file was `kaava-scout-1`) and a removed architect can't recur.
   - **The review at the end:** the build prompt has the lead start the two reviewers once every ticket is merged, with the full `kaava-review` block (`REVIEW_EXAMPLE`: `axis`, `summary`, `findings` with `severity`, `file`, `line`, `text`, as `cos/blocks.rs` reads it). The reader has no verdict field, so the verdict leads the `summary` (which the two-axis section shows). The reviewers' bodies say the same in words (the fixture allows no braces).
   - **The cap count, decided:** "agents out" counts each implementer run, scout, team lead and the architect, and the merger and each reviewer **once** however many merges (a retry counts again). "At once" counts implementers running (the report's `running`). That is the sum `teamShape` makes the total, and what the Graph's cap mark compares `out` and `running` with, so a normal 3-ticket run fits without a budget ack (a test sums it).
   - **The Confirm** tells the lead to leave `{root}/context/` to the scouts (it showed "scouted" before any scout ran), unless the shaped team has none.
   - **"parallel..":** the interview prompt added a period after a goal that already ended with one. It keeps the goal's own end mark now.
   - The "Look nothing up outside this project" line stays in all three. The Studio preset's built-in text named `kaava-review-standards`; it names `kaava-reviewer-standards` and `kaava-reviewer-spec` now.
4. **One widest frontier.** The Build Map's Graph line took the largest of the supervisor's per-area widths (two areas with one ready ticket each: 1) while the sheet said 2. Both now use `teamShape.widestOpen` over the phase's open tickets: the same number in the sheet, Team Builder's Shape and the Graph. A test holds them equal; the contract's own v2 plan had the disagreement (1 against 2).
5. **Every waiting kind gets its card.** `cosView.acks(goal, level)` gives an Acknowledge / Decline card for a line with an `id` that says `"ack": true` **or** whose kind waits at the level (`WAITS`, cos.rs `Leeway::waiting`; `budget` at every level), until a later line carries its id without `ack`. Run 2's "ack B01" had to be typed in the terminal. A line that went ahead without `ack` still shows its mismatch too.
6. **The false collision.** "Edited the shared copy after it was isolated. S04 edited 2026-11-28.md" was in S04's own worktree: the radar took an isolated session's copy from the folder its link named (the one it started from). Now the session manager tells the radar each isolated tab's own worktree folder (`own_worktree`, from the worktree's name and the start folder; a link inside a Claude worktree names it too). The session's root is that worktree's, and CR8 never counts an edit inside it.
7. **The status bar** counted live sessions only ("2 sessions" with 3 tabs open, one ended). It counts every tab and names the ended ones: "3 sessions · 1 ended · 1 working".
8. **B7, the receipts in a worktree.** The Spy's reader looked for the transcript where the link's folder said, searched every project folder once (before the first prompt made the file), and watched only the link's folder. A worktree session's transcript, made later under the worktree's own project folder, was never found, so the receipts said "not seen". The reader now also knows the tab's own worktree (`SpyHub::own_worktree`): it looks there too (a stat, no search), and watches that folder, or `projects/` until it is made. The move to the main checkout's folder on exit is the reader's existing "moved: search by id".
9. **Team Builder kept only the last of several edits in one render tick.** Every edit is a functional update now (`setSpec((x) => …)`, an input's value read before the update); a test queues four edits in one tick.
10. **The harness note.** `lib.rs` honours `KAAVA_HARNESS_WINDOW` only for the identifier `ai.kaava.desktop.perftest`, and the product gate stays. The E2E driver (`scripts/cos-e2e.ps1`) isn't on main, so the note is here: a driver that places the window must launch the perftest build.

**Files:** `apps/desktop/src/state/cosPrompts.ts`, `cos.ts`, `cosView.ts`, `frontier.ts`, `teamShape.ts` (one export, `widestOpen`); `ui/CosStart.tsx`, `ui/CosBuild.tsx` (new), `ui/TeamBuilder.tsx` (the functional updates and the build step's loader), `ui/Offers.tsx` (one line), `ui/StatusBar.tsx`, `main.ts` (two lines); `crates/kaava-ipc/fixtures/cos_roles.md` (the reviewers' block in words); `crates/kaava-supervisor/src/agents/claude/resume.rs`, `spy_watch.rs`, `cos/roots.rs`, `radar/mod.rs`, `radar/model.rs`, `radar/disk.rs` and `tests/radar_matrix.rs` (the literals, and M13b), `session.rs`, `playbooks/format.rs` (the preset's reviewer names). Tests beside each.

**The bundle** (K7, gzip 9; with Smart mode merged, main `24c2adb`): main JS 186.46 of 190 KB, CSS 46.29 of 50. `TeamBuilder` 9.72 of 10 (this lane +0.15: the functional updates and the loader), `CosBuild` 1.02 (new), `CosStart` 4.20 of 6, `BuildMapGraph` 4.91 of 5, `cosFill` 3.73 of 4, `CosBoard` 2.81 of 3, `teamShape` 1.67 of 3, `SmartLead` 0.94.

**Recording items for run 3** (real Claude, with the user's OK and the plugin side-cost warning first):
- **Resume in the worktree:** does `claude --resume <id>`, started in the lead's worktree, find a transcript Claude moved to the main checkout's folder on an earlier exit? Load the team ends a running lead, so its transcript may have moved by the Resume. If it doesn't, Load the team needs "Resume in the project folder" as its way out.
- **Load the team end to end:** after the Restart, do the kaava-* roles resolve with their files' models in the resumed lead, from its worktree's mirror?
- **The pid file's `cwd`** of a `claude --worktree` session: the worktree, or the folder it was started from? (The radar's and the Spy's own-worktree fixes hold for both.)
- **The receipts** of a worktree lead: "delivered" for the build prompt and for an `ack B01`.
- **The cap:** a normal 3-ticket run with the new count asks for no budget ack.
- **The review:** the reviewers' blocks parse in the two-axis section, each summary starting with its verdict.

### As built: E2E run 3 fixes, 2026-11-28 (on main `5a3c146`)

The third real run went well: Load the team resolved every kaava-* role with its file's model, two tickets ran in parallel, and the review card showed both axes. It found the items below. Each fix has a test written against the bug as the run saw it, checked to fail without the fix. Nothing here types into a tab, adds a write outside the approved two, runs mutating git, arms a timer or a blocking dialog, or adds a protocol message (no `welcome.features` entry was needed; the phone's refusals are unchanged). No migration.

**Recording facts used** (run 3): `claude --resume <id>` run from the worktree finds a transcript Claude moved to the main checkout's folder on exit; a `--worktree` session's pid-file `cwd` is the worktree.

1. **The worktree plan found at once (high).** `CosHub::watch` resolved the lead's worktree only when the watch came, before Claude had made the worktree, and nothing sent it again. Now the session manager tells the hub each tab whose link changed (`SessionManager::on_link`, from `LinkHub::changed`, no lock held), and `CosHub::lead_moved` looks the root up again for the projects that tab leads, re-arming the watches there if it moved. Only on that event: 0 idle wakeups. Shape the team enables once the plan in the worktree is read. Test: `cos::watch::tests::a_leads_worktree_that_appears_after_the_watch_is_read_once_its_link_comes` (another tab's link and an unchanged root build nothing).
2. **Resume after a clean `/exit` (high).** A resumed tab had no `agent_links` row, so its Resume knew only its start folder and the relocated main checkout won. Now `follow_link` writes the link row of a Resume at its start (its conversation and folder), and `resume.rs` `check` prefers a Claude worktree still there from the link **or the start folder** over `relocatedCwd`. Tests: `resume::tests::a_resumed_tab_with_no_link_resumes_in_the_worktree_it_started_in`; `claude_link_e2e` E13 holds the resumed tab's row. The Build Map keeps the plan because the resumed lead starts in its worktree (`roots.rs` already reads it there, run 2).
3. **Findings one letter a line.** `ReviewAxes` findings had one child in the list's 10px grid column; each now has its mark (`.rv-sev`, tokens only) first, then its text. Test: `ReviewAxes.test.tsx` holds the structure and the grid rule.
4. **Load the team before this goal's Approve.** The lead link carries `picked` (client-only: the draft's `started`, set by Fill the composer); `CosBuild.stepOf` counts only an Approve since. Tests in `CosBuild.test.tsx`.
5. **An answered Ack card.** The build prompt and the three `leeway:` bodies say the line that answers an ack repeats its `"id"` with no `"ack"`. And the composer's last send now keeps its text (`composer.sent.text`): a send that starts "ack A1", "no A1" or "A1:" to the lead turns the card into "answered · waiting for the lead" (`cosView.isAnswered`, kept for the window). Tests: `BuildMapGraph.test.tsx`, `cos_contract.rs`, `cosPrompts.test.ts`.
6. **A denied action's card.** The merger's and team lead's bodies and the build prompt say: a denied tool is a `blocked` line with an `id` and `"ack": true` naming the denied action. Its card's **Let it run…** fills "B2: you may run the denied action yourself" (the user edits and sends it); Kaava never changes Claude's permission mode. Test with a fixture line in `BuildMapGraph.test.tsx`.
7. **The lead's review understated the work.** For a session a `cos` watch names as a lead (`marks::Hub::use_leads` → `CosHub::is_lead`), the review reads its Claude worktree (`Facts::worktree`: the link's, the start folder's, or its own) against its **merge base** with the main checkout's `HEAD` (new plumbing call `Call::MergeBase`, `merge-base <id> HEAD`, a full id only; S1 runs it: `rs_checks.py` `merge-base`, S1c covers it), shown as the worktree's origin; its checks come from that worktree's book, and a session in a Claude worktree is in its own copy. Test: `tests/review_git.rs` `a_leads_review_reads_its_worktree_branch_against_its_merge_base` (the branch's files and its scratch file as its own, never main's `.gitignore`; `.git` byte-identical).
8. **Back to the team once every ticket is merged.** Kept enabled with the saved team; with nothing pending it opens Team Builder read-only (`TeamOpen.done`, the tree `inert`), with no edit kept. Test in `CosStart.test.tsx`.
9. **Smart for small runs.** A Chief of Staff team's **own lead** may be Smart (a flat tree routes from it): the `SmartLead` chunk shows its row (`main`), `check_team` allows Smart on the lead of a `cos` team with agent files (still never `CLAUDE_CODE_EFFORT_LEVEL`: SM4), `render` writes its implementers `model: inherit` with no effort and its tier agents (its scouts, merger and reviewers keep their models), and the build prompt carries its routing brief (`smartBrief`: the allowlist, cheap first, one tier up at most twice, the tier agents by name, `spawned`). Opt-in, Fixed the default. Tests: `agent_files` `a_smart_main_lead_in_a_flat_tree…`, `format` `smart_models_are_checked_whole`, `cosPrompts.test.ts` (names as `render` names them), `SmartLead.test.tsx`.
10. **Minor.** The composer's To follows a Resume (main.ts), and a tab gone since is "A closed tab", never a stale "Session 2". "Ask (first run)" only for the project's first goal ever (`Offers.firstRun`: no other goal, no recorded run, its saved team this goal's). The receipts of a resumed lead: a transcript found where Claude moved it is followed into the tab's own folder once Claude writes it there, and that folder is watched meanwhile (`spy_watch` `follow_candidate`; a stat per candidate, only for such a tab). Tests beside each.
11. **A small-goal hint** (the user's ask, 2026-11-28). After the spec, a goal whose phase has 2 open tickets or fewer, all in one area (`teamShape.looksSmall`), gets a quiet line in the sheet: "This looks small: a single tab with /goal <finish condition> may be cheaper." with **Use Chief of Staff anyway** (this goal), **Fill a /goal prompt** (a plain Claude tab on the click, the composer holding `/goal the tests pass` with the condition selected; the user edits and sends it, Kaava never does) and **Never for this project** (kept in this browser). No dialog. Tests: the boundary (`teamShape.test.ts`, `CosStart.test.tsx`: 2 in one area shows it; 3, or 2 in two areas, doesn't) and that the fill sends nothing.

**The bundle** (K7, gzip 9): main JS 186.60 of 190 KB, CSS 46.29 of 50. `TeamBuilder` 9.74 of 10 (+0.02: the lead's Smart row and `inert`), `SmartLead` 1.01, `CosStart` 4.59 of 6, `CosBoard` 2.97 of 3, `cosFill` 3.91 of 4, `BuildMapGraph` 4.91 of 5, `teamShape` 1.70 of 3, `CosBuild` 1.04, `ReviewCard` 6.52 of 8.

**Checks for run 4** (real Claude, with the user's OK and the plugin side-cost warning first):
- A new worktree lead: Shape the team enables without reopening the sheet once the plan is written.
- Load the team, then a clean `/exit` and Resume: back in the worktree, the Build Map keeps the plan; the build prompt's receipt reads "delivered" within a few seconds.
- Where a resumed worktree session writes its new lines: its own folder (the fix assumes it), or the moved file.
- An ack answered from its card: "answered · waiting for the lead", then gone once the lead's line repeats its id.
- A denied tool: a `blocked` card, Let it run…, and the lead going on from the user's line.
- The lead's review: the integration branch's files and its tests (the merger's runs in the lead's worktree).
- A flat Smart lead: tier agents resolve by name with their files' models; `spawned` filled.
- The small-goal hint on a 2-ticket goal, and its `/goal` fill in a plain tab.

### As built: E2E run 4 fixes, 2026-11-28 (on main `6e89e44`)

Run 4 confirmed most of run 3's fixes (the plan found at once, Load the team, Resume in the worktree, denied-action cards, answered acks clearing, readable findings, Back to the team, Smart tiers with their models, Spend numbers, the small-goal hint). It found the items below. Each fix has a test written against the bug as the run saw it (it fails, or does not build, without the fix). Nothing here types into a tab, adds a write outside the approved two, runs mutating git, arms a timer or a blocking dialog, or adds a protocol message; one additive field (`cos.known_goals`, with FEATURE_COS, absent from an older supervisor) and one migration (**0023**, step 22, `cos_goals`: a project key and goal folder names only, plain under P1). The phone's refusals are unchanged.

**Recording facts used** (run 4, Claude Code 2.1.330): a composer paste is recorded in the transcript as `\n\n<pasted_content id="46be">\n…\n</pasted_content id="46be">\n`; a `--worktree` lead's `/exit` moves its link and its transcript to the main checkout (`relocated`), and the transcript's `worktree-state` records still name the worktree (`worktreeSession.worktreePath`), the last one `null`.

1. **Pasted prompts were never "delivered" (high).** `agents::record::Prompt::of` reads a transcript user message as `unpaste` makes it: each whole `<pasted_content …>` block (any id, any quoting, several, with the line ends around them) is its text, on its own line beside any typed text; a record with typed text beside a paste also matches the paste alone (`Prompt::alt`, `Prompt::matches`). Plain text, a short typed line and a broken tag are as they were. The review card's Asked (and the conversation picker, `brief::prompt`) shows the text, never the tag. Tests: `record::tests` (run 4's verbatim shape, two pastes, text before and after, id variations, CRLF), `receipts::tests::a_wrapped_paste_in_the_transcript_delivers_the_filled_message`, `brief::tests`.
2. **The lead's review read the main checkout (high).** The real cause was two: (a) the ended lead's facts named only the main checkout (`claude --worktree` typed there, its link moved there on `/exit`), so `Facts::worktree` found none; (b) `CosHub::is_lead` knew only the tabs an open watch named, so the ended S02 (the watch then naming S03) and a resumed tab before its watch came were no leads. Now `Facts::lead_worktree` falls back to the worktree the transcript last named (`locate::worktree_path`, still there; never the main checkout), and `CosHub` remembers every lead tab a watch named and the conversations they linked to (`lead_linked`, from the link hook and the watch; 64 each): a tab linked to a lead's conversation is a lead. A watch naming a lead rebuilds its open card. The review then diffs that worktree's branch against its merge base (`MergeBase`, as run 3) and takes its checks there. Tests: `tests/review_git.rs` `an_ended_leads_review_reads_the_worktree_its_transcript_names` (`.git` untouched; main's `.gitignore` never shown), `cos::watch::tests::an_ended_lead_and_its_resumed_tab_are_still_leads`, `locate::tests::a_relocated_transcript_still_names_its_worktree`.
3. **"Ask (first run)" on the second goal.** The supervisor notes each goal it reads per project (`state::cos::note_goals`, migration 0023) and sends `known_goals` (those, and the goals of recorded runs); `Offers.firstRun` is false when Kaava's record names any goal but this one, whatever one worktree holds. Tests: `cos::watch::tests::a_second_goals_worktree_still_knows_the_first_goal`, `state::cos::tests::the_goals_read_are_kept_per_project`, `BuildMapGraph.test.tsx`.
4. **No budget chip or allowlist flag for a Smart main lead.** `spend.nodeOf` takes the team: a team lead by its agent name, else the team's own lead for "kaava-lead" (or its own agent name). The Spend view reads the **approved** team (`cosFill.approvedTeam`: the spec the agent files' Approve was for, kept in `runsLink.approved` with no Save, else the newest saved team), and loads for a Smart main lead too. Tests: `CosSpendGraph.test.tsx` (amber at 80 %, red at 100 % with Ask the lead to wrap up, a fill only; opus outside haiku, sonnet flagged), `spend.test.ts`, `AgentFiles.test.tsx`.
5. **Minor.**
   - "No plan" for 30 s after a Resume: an ended lead's link moving to the main checkout no longer drops a worktree still there (`lead_moved`), and a resumed tab linked to a lead's conversation is looked up at its link, before the client's watch names it. The client keeps the last plan, marked "re-reading…", while a resumed lead's folder is said again (`plans.hold`, from `cos.resumed`); the next plan decides. Tests: `cos::watch::tests::a_resumed_leads_link_reads_its_worktree_at_once_and_an_ended_lead_keeps_it`, `plans.test.ts`.
   - The routing brief names only allowed tiers (each kind of ticket on its tier, else the next allowed one up, else the highest allowed at high): the build prompt's `smartBrief` and the team lead's file (`agent_files::allowed_tiers`). Tests: `cosPrompts.test.ts`, `agent_files` `a_smart_lead_gets_the_routing_brief…`.
   - Spawn facts: a background call reads "started (async)", and the lead's own `spawned` outcome for its ticket and model wins (`spend.factWords`). Test: `spend.test.ts`.
   - Fill a /goal prompt closes the Chief of Staff sheet and Mission Control first (the draft kept), so the filled composer shows. Test: `CosStart.test.tsx`.
   - Shutdown: the usage service's last flush is waited for before the store's close (`usage::service::stop_then_close`, from `main`), and a flush after a close is skipped quietly. Test: `usage::service::tests::the_last_flush_is_saved_before_the_store_closes`.
6. **Lead behaviour (brief text).** The merger's and implementer's bodies: simple single commands (no heredocs, no `&&` chains; a commit message with `-m`), and a denied tool is a blocked report, never run again (or a way round it) without the user's answer; the team lead's body and the build prompt say the same. Tests: `cos_contract.rs`, `cosPrompts.test.ts`.

**The bundle** (K7, gzip 9): main JS 186.71 of 190 KB, CSS 46.29 of 50. `TeamBuilder` 9.74 of 10, `CosBoard` 2.99 of 3, `cosFill` 3.98 of 4, `BuildMapGraph` 4.93 of 5, `CosSpend` 0.97, `CosStart` 4.61 of 6.

**Checks for run 5** (real Claude, with the user's OK and the plugin side-cost warning first):
- A filled build prompt (a paste): its receipt reads "delivered", then "started"; the review card's Asked shows the text, not a tag.
- The lead ended by `/exit`, then resumed: its review (both tabs') shows the integration branch's files and tests, never main's working tree; the plan header keeps the plan ("re-reading…" at most briefly).
- A second goal in a fresh worktree: "Leeway: Ask", not "(first run)".
- A Smart main lead with a budget, approved and loaded with no Save: its chip, amber then red, and a model outside its allowlist flagged.
- The routing brief with opus not allowed names no opus; Read its spawns shows outcomes, not "async_launched".
- Fill a /goal prompt from Mission Control: the composer is on top.
- Stop the supervisor: no "usage: the counts could not be saved" line in its log.
- The merger's merges under auto mode: single commands; a denial is a blocked card, not a retry.

### Measured 2026-11-29 (overnight round)

Main `8c98829`, bin `perftest-8c98829`; the conditions, noise record and folders are in the Spy plan's Task 13, "Measured 2026-11-29 (overnight round)". `cosrun` 4 runs, `cosidle` 2 runs, the head alone: `bf1b317` (the last round's bin) has no Chief of Staff, so there is no older bin to run these cases on.

| # | Case | Budget | Measured | Verdict |
|---|---|---|---|---|
| CS5 | `cosidle`: 3 stand-ins at their prompt, a v2 plan of 12 tickets and 3 leads, none reporting; the Graph view open, the page 10 s unfocused, then 60 s of the supervisor's switches | 0 cos wakeups; UI 0 frames with the Graph view open | `cos-watch` and `fs-watch-cos` **0** switches; the supervisor 0.23 a second in all (`usage` 0.06, `claude-link` and `dir-watch-*` 0.03-0.04); UI **0** frames, recalcs, layouts and renders, **0** Graph renders | **PASS** |
| CS6 supervisor | `cosrun`: the same, with 3 stand-in leads appending a report line a minute | ≤ baseline + 0.05 | **0.00** with the board shown and hidden (the most 0.05, once) | **PASS** (there is no baseline case, but nothing is left to add: at most 0.05) |
| CS6 UI | the same | +0.0 with the board hidden; ≤ +0.1 shown | shown **0.23** (0.05-0.57); hidden **0.93** (0.73-1.61) | **not settled:** no baseline case; the hidden half costs more than the shown one (below) |
| CS8 | `kaava:cosgraph` in both cases | first render ≤ 50 ms, re-render ≤ 16 ms, DOM ≤ 900, at **60** tickets | at **12** tickets: first render **1.0-1.1** ms; 2-3 re-renders in `cosrun`, the slowest **0.5** ms; **107** nodes | **PASS at 12 tickets**; 60 tickets not in the harness |
| CS9 | a report line → the board changed p95 ≤ 1 s; the questions panel ≤ 300 ms | | no harness probe | **not measured** |

- **CS6's hidden half, likely cause:** the hidden sample starts 2 s after the Build Map closes, so it holds the terminal pane coming back (its fit and redraw of the shown tab) and the rail's update with each lead's line. The shown half has none of that. There is no case with the same load and no leads, so how much of the 0.93 is the leads' cost can't be said; a `cosrun` with the leads off (or a longer settle after the close) is the missing baseline.
- **SM1 (`smart4` and `smart40`):** the cases don't exist (Part S, "As built"). Not measured.
- **K7's caps for this plan:** BuildMapGraph 4.93 / 5, CosBoard 2.99 / 3, cosFill 3.98 / 4, CosStart 4.61 / 6, teamShape 1.70 / 3, BuildMap 10.11 / 12, TeamBuilder 9.74 / 10, CosLog 0.76 / 3, CosSpend 0.97 / 6: all **PASS**, three at their cap.
- **Results:** `%TEMP%\kaava-overnight\perf-newcpu` (`cosrun`), `perf-idlecases` (`cosidle`).

### Measured 2026-11-29 (re-measure round)

Main `7b04cd3`, bin `perftest-7b04cd3`; the method is the overnight round's (the Spy plan's Task 13, "Measured 2026-11-29 (re-measure round)"). These are the first runs of the cases added in `3a759d5`: `cosbase`, `cos60`, `coslag`, `smart4` and `smart40`, each 4 runs, with `cosrun` again beside `cosbase`. The head alone: CS6 and SM1 are each a pair of cases on one bin. None of these cases failed for a harness fault; the questions panel's selectors worked first time.

| # | Case | Budget | Measured | Verdict |
|---|---|---|---|---|
| CS6 supervisor | `cosrun` against `cosbase` (the same load and driver, no lead reporting) | ≤ +0.05 | **0.00** against 0.00 (the shown half once 0.05) | **PASS** |
| CS6 UI, board hidden | the same | +0.0 | 0.81 (0.67-1.82) against 0.73 (0.52-1.76): **+0.08** | **FAIL by the letter**; inside `cosbase`'s own spread |
| CS6 UI, board shown | the same | ≤ +0.1 | 0.18 (0-0.99) against 0.73 (0.05-1.30): **−0.55** | **PASS** |
| CS8 | `cos60`: a plan of 60 tickets, the leads reporting every 10 s | first render ≤ 50 ms; re-render ≤ 16 ms; DOM ≤ 900 | first render **1.7-2.0** ms; 33 re-renders, the slowest **1.3** ms; the graph's DOM **460** nodes (the chrome 1 138) | **PASS** |
| CS9 board | `coslag`: a report line appended → the Graph view changed, 20 probes | p95 ≤ 1 s | median 113, the most **123** ms | **PASS** |
| CS9 questions panel | `coslag`: a `kaava-questions` reply appended while the lead works → its turn end to the round shown, 20 probes | ≤ 300 ms | median 10, the most **11** ms | **PASS** |
| SM1 supervisor | `smart40` (3 leads, 40 subagents each) against `smart4` (4 each), one call a second among them either way | ≤ +0.05 | 1.02 (0.94-1.07) against 0.68 (0.60-0.78): **+0.33** | **FAIL** |
| SM1 wakeups | the same: the supervisor's switches over 60 s after the driver | proportional to report lines; 0 per subagent | 216-228 a second against 216-221: **level** (`tokio-rt-worker` 114-121, `pty-reader` 37-38, `claude-spy` 20-26, `fs-watch-spy` 5-14, `cos-watch` 0.08-0.10) | **PASS** |
| SM1 messages to the page | the same | ≤ 2 a second | **2.45** (`smart40`) and **2.5** (`smart4`) | **FAIL**, both |
| K6 under `smart40` | chrome DOM | ≤ 1 500 | **2 552** (`smart4` 826) | **FAIL** |

- **CS6's hidden half:** `cosrun`'s 0.81 is `cosbase`'s 0.73 plus 0.08, and the runs pair up by conditions (both 1.76-1.82 in the same noisy round). So the leads' own cost with the board hidden is about 0.1 or less; what both halves pay is the pane's return after the board closes. The overnight round's "the hidden half costs more than the shown one" is the close and the pane's return, in both cases.
- **SM1, likely cause:**
  - **The supervisor's +0.33:** with 120 subagents the supervisor's switches stay level. So it isn't more wakeups; it's more work per wakeup: each lead's 40 subagent transcripts are tracked (seen, statted and listed) by the Spy, against 4. The Spy's thread switches a little more (21-26 against 20-22 a second). Smart mode's own reader (`spawn_facts`) isn't on a watch or timer, as built.
  - **The page:** 120 subagents put 2 552 chrome nodes on the page (likely the rail's subagent rows: 826 with 12), and its UI is +0.55 (5.45 against 4.90). The messages are 2.45-2.5 a second in both cases, so they don't grow with the subagents; what the extra half a message a second over the cap is wasn't broken down by kind.
  - **The next lever:** the rail's subagent rows capped or folded past a few per lead (the Spy plan's D2 rows), and the Spy's per-subagent tracking made lazy while "Show subagents" is off.
- **CS8, against the overnight round:** CS8 at 12 tickets measured 1.0-1.1 ms. At 60 tickets the first render is 1.7-2.0 ms, far under 50.
- **Results:** `%TEMP%\kaava-remeasure\perf-newall` (the smoke round's runs as r4, the three counted rounds as r1-r3), `series-smoke.log`, `series-newc.log`.

### Measured 2026-11-30 (overnight round)

Main `3b3125c`, bin `perftest-3b3125c`, against `perftest-e292a06` (both with the Smart fixes `132f0c4`, `40ea25d` and `e6af3e2`); the method is in the Spy plan's Task 13, "Measured 2026-11-30 (overnight round)". `smart4` and `smart40`: 2 rounds both bins, then 4 more on the head; none noisy.

| # | Case | Budget | `e292a06` (2 rounds) | Head `3b3125c` (6 rounds) | Verdict |
|---|---|---|---|---|---|
| SM1 supervisor | `smart40` against `smart4` | ≤ +0.05 | 0.47 against 0.88: −0.40 | 0.72 (0.55-0.94) against 0.57 (0.47-0.68): **+0.15** | **FAIL** (was +0.33 on `7b04cd3`) |
| SM1 wakeups | the switches over 60 s after | proportional to report lines | 209-219 against 213-214 a second | 211-222 against 205-216 a second: about 3 % more | **PASS** |
| SM1 messages to the page | both cases | ≤ 2 a second | 1.45-1.5 | **1.45-1.5** (was 2.45-2.5) | **PASS** |
| K6 under `smart40` | chrome DOM | ≤ 1 500 | 885 | **888** (`smart4` 831; was 2 552) | **PASS** |
| SM1 UI | `smart40` against `smart4` | (none set) | 4.42 against 5.05 | 4.76 against 4.85: **−0.09** | |

- **SM1, against the re-measure round:** the rail cap (5 rows and "N more") took the page from 2 552 nodes to 888, and the page's messages from 2.5 to 1.5 a second. The supervisor's extra for 40 subagents a lead fell from +0.33 to +0.15, still three times the budget. Its switches are only about 3 % more, so it is still a little more work per wake for more subagent files. The old bin's −0.40 over 2 rounds shows this pair's spread: 6 rounds on the head is the better figure.
- **Results:** `%TEMP%\kaava-night2\perf-sm`, `perf-smb`.

## Part S: Smart mode (a later phase, estimated separately)

**The user's ask (2026-11-28):** the user designates several team leads. Each lead then picks, on its own, whatever agents, models and efforts it judges right per task, for the fewest tokens at the accuracy the task's specificity needs.

**Facts** (code.claude.com/docs/en/sub-agents, read 2026-11-28):
- The Agent tool takes a per-call `model` (an alias: haiku, sonnet, opus or fable) and an `effort` (v2.1.292+). Both override the agent file's own fields.
- `CLAUDE_CODE_EFFORT_LEVEL` beats both, so **Smart mode never sets it**. A Smart team uses agent files, so it is already unset (`TabModels::agent_files`).
- **To confirm:** nesting depth 3 (`CLAUDE_CODE_MAX_SUBAGENT_SPAWN_DEPTH`), and 20 at once (`CLAUDE_CODE_MAX_CONCURRENT_SUBAGENTS`).
- `availableModels` and `deniedModels` are settings keys. Writing them would be a new approved key (question 6).

### S.1 (e) Fixed and Smart, and switching

- **Fixed** (the base flow): each node's model and effort are in its agent file, and the lead starts each agent by name with no `model` or `effort` argument. Its brief says so. What runs is what the tree shows.
- **Smart, per team lead** (question 6): the team lead's file carries the **routing brief** (§S.2). Its implementers' files are generic per role, with `model: inherit` and no `effort`, so the lead's per-call choice decides. The lead can still pick a role's file.
- **Switching** is a chip on each team lead, **Models: Fixed · Smart**, in Team Builder. It changes which bodies and front matter are rendered, so a switch is an agent-files preview with one Approve and Undo, and takes effect once the lead's conversation restarts (there is no hot reload: observed 2026-11-28, E2E run 2). A team can mix modes, one per lead. The architect stays the user's pick in both.

### S.2 (a) The routing brief (in each Smart team lead's agent file)

> Choose each agent's model and effort per task, for the fewest tokens at the accuracy the task needs.
>
> By kind:
> - **Look-ups, inventories, reading, summarising:** haiku, low.
> - **A well-specified ticket with tests that pin it** (a small blast radius, one module): sonnet, medium.
> - **An ambiguous ticket, a cross-module change, concurrency, persistence, security, a public interface, or a failing test you don't understand:** opus, medium to high.
> - **Cross-cutting design, or the contracts others depend on:** the architect (the user's pick), not you.
>
> Raise a tier for more ambiguity, risk or blast radius, and lower one when tests fully pin the behaviour. Cheap first: when an agent fails, first run the cheapest check that tells you why (the ticket's tests, a build). Retry one tier up only if the check shows the model, not the brief, was the problem, and retry at most twice. Fix a bad brief instead of escalating. Use only {allowed models}. Report each spawn's model, effort, outcome (pass, fail or retried) and tokens, if the Agent tool's result gives them, in your report line's `spawned`.

### S.3 (b) Guardrails Kaava sets without typing

- **Caps per lead.** Total and parallel, from Team Builder, are written into the lead's brief and checked against its report's `running` and `out`, with an amber chip above a cap. The hard cap is optional: `CLAUDE_CODE_MAX_CONCURRENT_SUBAGENTS` in the lead's own tab environment, only for a lead in its own tab (question 5).
- **An optional model allowlist** (question 6). Recommended: in the brief only (`{allowed models}`), with Kaava flagging any report line or Spy child whose model is outside it ("Desktop lead used opus; allowed: haiku, sonnet"). No new settings key.
- **A budget per lead** (question 6): a token budget per team lead, set in Team Builder (empty means none). It is shown live as "est. 410k of 600k". The source is the lead's own `spend` where it reports one, else the usage data's per-session estimate, labelled "est.". At 80 % Kaava shows an amber chip and the Windows notification (if on). At 100 % it turns red and offers **Ask the lead to wrap up**, a composer fill that the user sends. **Kaava never intervenes by typing.** The architect's spend is a line of its own.

### S.4 (c) Observability

- **The main feed is the leads' reports** (decided 2026-11-28): each spawn's `{role, ticket, model, effort, outcome, tries, tokens}` in `spawned`. Only the leads' report files are read continuously.
- **The Build Map's Spend view** (in the `BuildMapGraph` chunk): per lead, "Supervisor lead: est. 410k tokens · 9 agents: 3 haiku / 4 sonnet / 2 opus · 2 retried up", plus the architect's line and the scouts'.
- **The Spy and Peek are the drill-down.** **Show subagents** on a lead turns on reading its subagents' sidechain transcripts for that lead only, until closed. That shows the model (`Child.model`, already parsed), the tokens and the outcome from the Agent tool's result. The real run showed `resolvedModel` there. Its token fields are to confirm by recording H-S1.
- When the view is closed, a Smart run's subagents are not tailed. That helps A1 rather than costing it: the per-subagent read is today's Spy cost.
- When a report and the Spy disagree on a model, "reported opus · seen sonnet" is shown, honest both ways.

### S.5 (d) Learning by offer

- **The routing ledger** (`state.db`, `routing_ledger`: project, at, lead, role, kind tag, size, model, effort, outcome, tries, tokens?). It holds no prompt text, only tags and numbers. It is filled from the report lines, so each entry is a choice against its outcome. It expires after 90 days, and Clear all deletes it.
- **Offers from it** come only with enough evidence: 5 or more samples, and a difference that shows. Two examples:
  - "Haiku failed 4 of 5 `size: M` supervisor tickets and each was retried on sonnet (est. 120k tokens wasted). Raise M supervisor tickets to sonnet in the Supervisor lead's brief?"
  - "Opus at high passed 6 of 6 S tickets that sonnet at medium also passes. Lower S to sonnet?"

  **Accept** opens the agent-files preview with the brief's line changed, with one Approve and Undo. Each offer is dated in `docs/cos/log/` by the lead only if the user also sends the composer note offered beside it. Nothing is applied automatically.

### S.6 (f) Gates (SM1–SM5)

| # | Gate | Budget | How |
|---|---|---|---|
| SM1 | **Kaava's cost doesn't grow with spawns** | 3 leads with 4 and then 40 stand-in subagents, each lead reporting: the supervisor's CPU difference ≤ **0.05**; wakeups proportional to report lines only (0 per subagent while Show subagents is off); UI messages ≤ 2/s | `ui-perf.ps1` cases `smart4` and `smart40` |
| SM2 | **Drill-down is bounded** | Show subagents on for one lead with 20 children: supervisor ≤ the `spy` case's figure for 20 children; off again leaves 0 sidechain handles open | the Spy's counters |
| SM3 | **Budgets are honest** | "est." on every estimate; the 80 % and 100 % marks at their boundaries; 0 bytes typed at either | unit tests; e2e |
| SM4 | **Smart sets no effort variable** | `CLAUDE_CODE_EFFORT_LEVEL` absent from every Smart tab's environment, whatever the profile or project says; no `availableModels` or `deniedModels` written | `team_e2e.rs` extended; S5s |
| SM5 | **Offers only** | the ledger never changes a file; every offer's Accept is the agent-files Approve or a composer fill | source test; mutants |

### S.7 Tasks (two lanes, after the base flow). About 10 agent hours

- **H-S1 (first; the user's OK; about 6 real prompts in the excluded folders):** record a Smart lead spawning haiku, sonnet and opus with per-call `effort`. This confirms the Agent tool result's token fields, that the per-call effort is applied, the depth, and the concurrency env. 0.5 h.
- **Lane SM-A (supervisor), about 5 h.**
  - **Owns:** `cos/reports.rs` (`spawned`, `spend`), the new `cos/ledger.rs` with its migration, the Spy's on-demand sidechain switch (`agents/claude/spy_watch.rs`: a per-lead flag), `Child` gaining `effort?`, `tokens?` and `outcome?` (FEATURE `spy_spend`), the budget model over `usage/`, and the ledger's offers.
  - **Tasks:** the spawn fields and the spend sum (1.25 h); budgets and their warnings from usage (1.25 h); Show subagents on demand, SM1 and SM2 (1.5 h); the ledger and its offers (1 h).
- **Lane SM-B (desktop + agent files), about 4.5 h.**
  - **Owns:** `agent_files.rs` (the routing brief, `model: inherit` bodies, the Fixed · Smart render), `TeamBuilder.tsx` (the mode chip, the budget field, the allowlist), and the Spend view in `ui/BuildMapGraph.tsx`.
  - **Tasks:** the routing brief and the Smart render, with SM4 (1.5 h); the Team Builder chips and fields (1 h); the Spend view, the budget chips and the allowlist flags (1.5 h); mutants (0.5 h).
- **Joint gates and docs:** 0.5 h.

### As built: Smart mode (2026-11-28, lanes SM-A and SM-B, on main `8be405d`, `91717ca` merged)

Built as §S.1-§S.6 lay out, with the user's decisions of 2026-11-28 (opt-in per team lead, Fixed the default; leads choose model and effort by a routing brief; the architect the user's pick; the allowlist in the brief only; a token budget per lead with 80 % and 100 % marks, "est."; never `CLAUDE_CODE_EFFORT_LEVEL`; status from the leads' reports, the Spy a drill-down only; learning by offer only). Nothing types into a Claude tab; every button fills the composer; writes only through the approved agent-files path; no mutating git; `claude` starts exactly as typed; no timer.

**The effort design follows the recording.** The file's `effort` is applied; the per-call `effort` is not yet recorded. So a Smart lead gets **tier agents**: one file per (model, effort) of the ladder its allowlist holds (`SMART_TIERS`: haiku·low, sonnet·medium, opus·medium, opus·high, fable·high), each an implementer in its own worktree with `model` and `effort` in its front matter. The routing brief tells the lead to start the tier agent by name to set a model and an effort ("the Agent tool's own effort may not be applied"). Its own implementer slots are `model: inherit` with no effort, so the Agent tool's per-call `model` (recorded: applied) decides. Nothing depends on the per-call effort.

**SM-A (supervisor and ipc).**
- **Protocol** (additive, `welcome.features` `smart`, only with `persist`): `TeamNode.models` (`fixed | smart`, strict), `TeamNode.budget`, `TeamNode.allowed`; `LeadReport.spend` (`LeadSpend`: agents, per-model counts by alias, tokens, est, passed, failed, retried); `Offer.lead` and `Offer.note`; `OfferSource::Ledger`, `OfferTrigger::Routing` (both forward-compatible); `ClientMsg::SpawnFacts { session_id }` → `ServerMsg::SpawnFacts { spawns: [SpawnFact], more, found }`. Fixture `fixtures/smart_msgs.json`, test `tests/smart_contract.rs` (both ways, an older reader and an older team unchanged). **The bridge refuses `spawn_facts`** (bridge.rs, `bridge_allow.json`, the every-variant count), and the relay forwards none of it.
- **The routing brief** is fixture text (`fixtures/cos_roles.md`, `## models: smart`, with `{allowed}` and `{tiers}`; `## models: fixed` for a Fixed team lead: "start each agent by name, with no model or effort of your own"). The contract test holds its words (cheap first, one tier up only on a model failure, at most twice, report `spawned`) and that it names no `CLAUDE_CODE_EFFORT_LEVEL`, `availableModels` or `deniedModels`.
- **The Smart render** (`agent_files.rs`): only a Chief of Staff team lead without a tab (its file carries the brief); its implementers `model: inherit`, no effort; its tier files. `check_team` refuses Smart on anything but a `team_lead` subagent, Smart without agent files (so no tab of the team gets `CLAUDE_CODE_EFFORT_LEVEL`: SM4), an allowlist word outside the four aliases or twice, and a budget outside 1 to 10⁹ tokens. It all goes through the existing preview, the one Approve, Undo and the worktree mirror: no new write path (S5s unchanged).
- **Spend from the reports** (`cos/reports.rs`): each distinct spawn once (`spawn_key`: ticket, role, model alias, effort, try; a ticketless spawn is its line's own), its newest entry winning, so a lead naming a spawn in its `started` and `done` lines counts once. The Effect line's token sum now follows the same dedupe.
- **The routing ledger** (`cos/ledger.rs`, migration **0022** `routing_ledger`): one row per spawn, upserted (a restart re-reading a report file never doubles it), fed from the report lines the watch already reads (`Tail::take_fresh`), written through the store. Tags and numbers only: the model alias, an effort word, `pass | fail | retried | other`, a role key or `other`, the ticket's area as a slug and its size from the plan, tries, tokens; the spawn's identity is a hash. 90 days (expiry.rs), and Clear all deletes it.
- **Ledger offers** (`ledger::offers`, pure): per lead and ticket size, with 5 or more samples: a model failed or retried on 60 % or more is offered one tier up; a model that passed every time beside the next cheaper one that passed 80 % or more of its own 5 is offered one tier down. Stable ids (`route:<lead>:<size>:<model>:up|down`), so a dismissal holds; shown after Kaava's evidence and before the retros'.
- **Spawn facts, on request** (`agents/claude/spawns.rs`, `SessionManager::spawn_facts`): the tab's transcript (its last 16 MiB) and each `subagents/agent-*.jsonl` (64 at most, 4 MiB each; depth 2: a team lead subagent's own calls), read **once per click**: each Agent call's asked `model` and `effort`, its result's `resolvedModel`, `totalTokens` and `status`. Never watched. The Spy itself is unchanged: making its sidechain reads per-lead on-demand would have taken the collision radar's and the usage reader's subagent records with it, so the Smart feed is the report files and this one-shot read instead.

**SM-B (desktop).**
- **Team Builder**: a team lead with the `team_lead` role gets **Models: Fixed · Smart**, and when Smart, the allowlist (haiku, sonnet, opus ticked by default; fable offered) and a token budget, in a lazy chunk of its own (`SmartLead`, 0.94 KB), loaded only while the supervisor lists `smart` and the tree has a team lead. Smart is disabled without per-agent models or for a lead in its own tab, with why. It only edits the tree; the files change on Preview files → Approve.
- **The Spend view** (`CosSpend`, 0.96 KB, model in `state/spend.ts`, the `spend` chunk 1.42 KB), loaded by the Graph view once a lead's report carries `spend` or the saved team has a Smart lead: per lead "kaava-supervisor-lead: est. 410k tokens · 9 agents: 3 haiku / 4 sonnet / 2 opus · 2 retried"; where the reports give no tokens, the lead tab's own usage estimate (the forecaster's window), said so; the budget chip "est. 410k of 600k tokens", amber at exactly 80 % and red at exactly 100 %; at 100 % **Ask the lead to wrap up** (a composer fill); a Smart lead's model outside its allowlist flagged ("used opus; allowed: haiku, sonnet"); **Read its spawns** sends one `spawn_facts` and lists the calls with "seen sonnet · not reported" / "reported opus · not seen" where they and the reports disagree.
- **A ledger offer's Accept** adds its `note` to that one lead's notes in the saved team (`withNote(…, lead)`), saves it through Team Builder's save and opens the agent-files preview: one Approve, Undo. "from the routing ledger" on the card.

**Gates.**
- **SM1** (cost doesn't grow with spawns): the build reads only the report files' bytes for 4 or 40 spawns, and nothing on a rebuild with nothing appended (`cos::tests::a_smart_leads_spawns_feed_the_ledger_and_cost_only_their_report_bytes`); the transcripts' reader is called from `spawn_facts` alone, with no watch or timer (`tests/smart_source.rs`); the desktop's Smart files arm no timer (`smart.source.test.ts`). The `ui-perf.ps1` cases `smart4` and `smart40` are **not written**: the measuring series is still to do.
- **SM2** (drill-down bounded): the read is one pass, capped (64 files, 16 and 4 MiB, 64 calls kept with the rest counted), and holds no handle after it. The Spy's per-lead switch was not built (see above), so its counters' case is moot.
- **SM3** (budgets honest): "est." on every estimate, the marks at their boundaries, the wrap-up a fill that sends nothing (`state/spend.test.ts`, `ui/SmartLead.test.tsx`). The Windows notification at 80 % is **not built** (a follow-up: it needs a once-per-crossing memory in the main bundle).
- **SM4**: `check_team` refuses Smart without agent files; with agent files the effort variable is taken out over any project or profile value (`playbooks::ops` test, unchanged); the render and the brief name no effort variable or settings key (`agent_files` and source tests).
- **SM5**: the ledger is one of `src/cos/`'s readers, so CS1-CS3's source tests hold it (no write, no typing, no git); `smart_source.rs` adds that its offers are brief tweaks only; a build with the ledger changes no file (tree hash).

**The bundle** (K7, gzip 9, after merging main `91717ca`): main JS 186.37 of 190 KB (+0.11 of it Smart mode's two signals), CSS 46.29 of 50 (+0). `TeamBuilder` 9.57 of 10 (the lazy load and one line), `BuildMapGraph` 4.90 of 5, `CosBoard` 2.79 of 3, `CosSpend` 0.96, `SmartLead` 0.94, `spend` 1.42 (each of 6). `SmartLead` uses one hook so Rolldown keeps `preact/hooks` in Preact's own chunk (K7's first load test).

**Still to do.**
- **H-S1 (with the user's OK and the plugin side-cost warning first):** a Smart lead spawning haiku, sonnet and opus: whether the Agent tool's per-call `effort` is applied (until then tier agents carry effort), the token fields as `spawn_facts` reads them (`totalTokens`, `resolvedModel`), the nested depth, and whether a lead fills `spawned` as its brief asks.
- The `smart4` and `smart40` harness cases and their measuring series (SM1's ≤ 0.05 CPU).
- The Windows notification at 80 %; the architect's spend on a line of its own (its spawns are counted in its lead's line now).
- Hot reload: a Fixed · Smart switch applies to agents started after Claude reloads its agents (recording item above).

## Risks

- **A lead that doesn't report** (it ignores its brief): shown as late or missing, honestly, never guessed. Ask for a status is one click away.
- **The plan file and the reports disagree:** the plan's state drives the columns, and the report shows as evidence with a stale mark.
- **Agent file hot reload: there is none** (observed 2026-11-28, E2E run 2, Claude Code 2.1.330). Claude reads agent files when a session starts, so a mode switch or brief tweak applies once the lead's conversation is restarted (Team Builder's **Load the team**, a Resume) or in a new session.
- **The `tools` front matter** is from the docs, to confirm in H-CS. The radar's touch check is the backstop for scouts.
- **Depth.** Lead → team lead → implementer uses 2 of the reported 3 levels. An implementer starting its own subagents would hit the limit, and its brief says not to.
- **Repo noise** from the committed `docs/cos/`. The reports are gitignored. Question 2 lets the user choose a gitignored folder for everything.

## Questions for the user (2026-11-28): decided

The user answered "yes" to all ten on 2026-11-28: each recommended answer below is decided.

1. **The interview runs in the lead's tab** (grilling rounds), and Kaava shows each round in a questions panel where Yes is preselected. Answer fills the composer, and your Enter sends it. Kaava has no model to interview you itself. **Recommended: yes.** **Decided 2026-11-28 (the user): yes.**
2. **The folder is `docs/cos/` in the repo.** The spec, tickets, reviews, the project log (`docs/cos/log/`) and the context pack (`docs/cos/context/`) are committed by the agents with their work. The leads' `reports/` are gitignored. Kaava writes none of it and you can pick another folder per project. **Recommended: yes.** **Decided 2026-11-28 (the user): yes.**
3. **The task graph goes in `docs/BUILD-PLAN.md`** as schema v2: a phase per spec, a task per ticket, `after` as the blocking edges, and `area`, `size`, `ticket`, `context`, `tries` and `merged` added. It is the Build Map's existing source, with no second plan format. **Recommended: yes.** **Decided 2026-11-28 (the user): yes.**
4. **The integration branch is the lead's own worktree branch.** The lead starts as `claude --worktree kaava-s<NN>-cos-<slug>` (named as built, the E2E fixes), and one kaava-merger subagent merges each ticket into it, one at a time. The final merge into `main` is yours, in a session. Kaava never merges. **Recommended: yes.** **Decided 2026-11-28 (the user): yes.**
5. **A lead in its own tab gets `CLAUDE_CODE_MAX_CONCURRENT_SUBAGENTS` set to its parallel cap** in that tab's environment (env only, documented, to confirm in the recording) as a hard cap, beside Kaava's amber chip. **Recommended: yes.** **Decided 2026-11-28 (the user): yes.**
6. **Smart mode is opt-in, with guardrails Kaava shows but never enforces by typing.** Fixed per-node models stay the default; Smart is a chip per team lead (Fixed · Smart), switched through one agent-files Approve with Undo. The model allowlist lives in the lead's brief, and Kaava flags any spawn outside it rather than adding `availableModels` or `deniedModels` as a new approved settings key. Each Smart lead can have a token budget you set (empty by default). Kaava warns at 80 % and 100 %, labelled "est.", and offers "Ask the lead to wrap up". **Recommended: yes.** **Decided 2026-11-28 (the user): yes.**
7. **Leads report at each milestone and send a heartbeat no more often than every 10 minutes** (adjustable, at least 5). A lead is shown "report late" after 20 minutes of silence while work runs. **Recommended: yes.** **Decided 2026-11-28 (the user): yes.**
8. **Retro offers come from the leads' retros (about 1 in 5 subagent sessions, failures first) and from Kaava's evidence triggers** (tries ≥ 2, late reports, stale pack, a cap passed). They show one card at a time and are never applied without your Accept. **Recommended: yes.** **Decided 2026-11-28 (the user): yes.**
9. **The leeway dial defaults to "Plan, then go".** You approve the spec and tickets once, and the architect and leads then re-split, add follow-ups and re-route within the caps and budget, while scope changes, budget overruns and anything outside the plan wait for your Acknowledge. A project's first Chief of Staff run starts at "Ask" until you raise it. **Recommended: yes.** **Decided 2026-11-28 (the user): yes.**
10. **Team leads stay Kaava tabs or subagents, and Kaava does not turn on Claude Code's experimental agent teams.** If you run agent teams yourself, Kaava reads their task list read-only (`~/.claude/tasks/…`, after a recording confirms its format) as a second Build Map source labelled "can lag", as M3.1 planned. **Recommended: yes.** **Decided 2026-11-28 (the user): yes.**

**Settled 2026-11-28 (not questions):**
- **The leeway dial exists**, per team or project, set by click through the agent-files approval and Undo (§2.10). Only its default is question 9.
- **The architect's model** is your pick per team or project: Opus at high (raise it to xhigh or max) or Fable, never lower. It goes through the existing picker's approval and Undo.
- **Status comes from the leads' reports.** Subagent spying is an on-demand drill-down.
