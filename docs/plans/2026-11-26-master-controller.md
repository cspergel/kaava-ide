# The master controller: research and phased plan

> **For Claude:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task by task. Phases M1 and M2 are planned to task level (M2 on 2026-11-27, before M1's hands-on round H-M1: its points that wait on H-M1 are marked **[H-M1]**). M3 is planned to scope.

**Goal:** direct several agents from one place, as the user described: *"the goal is obviously to use agents and have a master controller"* (2026-11-25). Three surfaces from the chosen mockup (`planning docs/mockups/ChatGPT Image Nov 22, 2026, 11_53_13 AM.png`) and DESIGN §3, §5 and §7d:
- **The "To: / Mode:" composer** (DESIGN calls it the team message field): send one message to one agent, to several, or to all of a project's Claude tabs, and see each delivery land.
- **Mission Control and the Build Map:** a live board of a build ("Phase 2 of 4 · Task 6 of 10"), driven by the plan file the lead agent keeps, with honest progress only.
- **A compact Strategy Studio:** the preset strategies (Build a feature · Fix an issue · Refactor · Plan & delegate · Review & QA) folded into Start chips, a plan preview, and a small editor that opens on demand ("more streamlined, not so large", the user's design direction, 2026-11-23).

The documents this builds on:
- `docs/plans/2026-11-26-agent-spy-status-bar.md` ("the Spy plan"): the transcript tailer, the Spy, the filtered file watcher, the repo watcher and build/test facts. M1 depends on parts of it (named per task).
- `docs/research/2026-11-25-claude-sessions.md` (**C**), `docs/research/2026-11-24-repo-safety.md` (**RS**), `docs/research/2026-11-24-claude-terminal-signals.md`.
- `docs/design/DESIGN.md` §3 (the team field and the one-input rule), §5 (Start, the plan preview, Studio), §7d (the Build Map), §14 rows 2, 16 and 19 (decided: no composer by default; the Build Map; `docs/BUILD-PLAN.md`).
- The user's notes: the Build Map idea (2026-11-23: phases and tasks labelled, live, auto-updated when the lead revises the plan, a scrubbable timeline, the lead responsible for keeping the plan current), the design direction, the priorities.

**The hard rules** (the user's; they shape every choice below):
- Kaava starts `claude` exactly as the user asked, and only when the user asks. The only added flags are the documented ones for an action the user clicked (`--resume <id>`, `--fork-session`, `--worktree <name>`).
- Kaava never edits Claude Code's config, `~/.claude/**`, `~/.claude.json`, `.claude/settings*.json`, `CLAUDE.md`, hooks or agent definitions (RS N7). It never turns on agent teams or any other Claude feature for the user.
- Kaava writes nothing into a project's worktree (RS N6), and so never writes the plan file.
- Honest progress only: counts of real things, never a percentage or a guess (DESIGN principle 9).

---

## Part 1: Research (2026-11-25, read-only)

Two web surveys were run for this plan, read-only, with no sign-ups and no installs. Every fact below names its source; all pages were accessed on 2026-11-25, and dates in brackets are the source's own. The surveys' own words were checked against the primary pages they cite where it mattered (Claude Code's docs), and are marked "per <source>" where they come from a secondary or a single source.

### 1.1 How Claude Code's agents work today

**Subagents** ([sub-agents](https://code.claude.com/docs/en/sub-agents)):
- Built-in types include Explore, Plan and general-purpose; custom ones are Markdown files with YAML front matter in `.claude/agents/`, `~/.claude/agents/`, a plugin, or the `--agents` flag. Front matter can set `background`, `isolation: worktree` and `model`.
- Subagents Claude starts from the main conversation run **in the background by default**; Ctrl+B sends a foreground one to the background. Nesting is three deep by default and at most 20 run at once (environment variables change both).
- Progress shows in a panel under Claude's prompt (nested ones as a tree) and in `/tasks`; results come back as completion notifications. On disk: `projects/<folder>/<session>/subagents/agent-<id>.jsonl` and `.meta.json` (C§8; Kaava's fixtures).
- Claude itself can resume a subagent with `SendMessage`. **The user cannot address a subagent directly;** only the session that owns it can.

**Agent teams** ([agent teams](https://code.claude.com/docs/en/agent-teams)):
- **Experimental and off by default.** Turned on by `CLAUDE_CODE_EXPERIMENTAL_AGENT_TEAMS=1` in the environment or in settings, and only in interactive sessions (not `-p`, not the Agent SDK).
- A lead spawns teammates by calling the Agent tool with a `name`. Teammates talk through mailboxes (`~/.claude/teams/<team>/inboxes/<name>.json`) with `SendMessage`. **"To reach everyone, send one message per recipient":** there is no broadcast.
- A shared task list: pending, in progress, completed, with dependencies (blocked until they finish) and owners (assigned by the lead or self-claimed). Ctrl+T shows it. "Task status can lag."
- The user messages a teammate by selecting it in the lead's agent panel (Up/Down, Enter) and typing; plain text then goes to the teammate, slash commands to the lead.
- Files: `teams/session-<first 8 of id>/config.json` (members; deleted when the session ends), `tasks/<team>/` (persists). The task JSON layout is not documented.
- Limits: one team per session, no nesting, `/resume` doesn't restore in-process teammates, teammates' permission prompts appear in the lead's session.
- **Windows:** in-process only. Split panes need tmux or iTerm2; "Add Windows Terminal as a split-pane backend" is open ([claude-code#24384](https://github.com/anthropics/claude-code/issues/24384) [opened 2026-02-09]); a report that `teammateMode: "tmux"` is ignored on Windows was closed as not planned ([#26244](https://github.com/anthropics/claude-code/issues/26244) [2026-03-23]).
- Hooks `TeammateIdle`, `TaskCreated` and `TaskCompleted` exist ([hooks](https://code.claude.com/docs/en/hooks)), but every hook is a settings edit: not for Kaava.

**Task lists** ([tools reference](https://code.claude.com/docs/en/tools-reference), "Task tool availability"): `TaskCreate`, `TaskGet`, `TaskList` and `TaskUpdate` replaced `TodoWrite`; on current models the task tools are **off unless the user turns them on**, so a session's own task list is usually empty. Lists live in `~/.claude/tasks/`, one directory per list ([.claude directory](https://code.claude.com/docs/en/claude-directory)). **Consequence:** the Build Map cannot rely on Claude's own task list; a plan file the lead keeps is the dependable source, as DESIGN row 19 already decided.

**Agent view, `claude agents`** ([agent view](https://code.claude.com/docs/en/agent-view), research preview since v2.1.139):
- One screen for **background** sessions, grouped Pinned, Ready for review, Needs input, Working, Completed. Each row has a summary written by a Haiku-class model at each turn end, PR badges and an age. "Interactive sessions you have open in other terminals don't appear until you background them"; subagents and teammates get no rows.
- Space peeks and takes a reply to one session; Enter attaches; typing a prompt dispatches a new background session (into `.claude/worktrees/`, which may commit, push and open a draft PR; never merges). **No broadcast, and no documented non-interactive "send" command.**
- `claude agents --json` is "the supported way to read session state from outside Claude Code" (`cwd`, `kind`, `pid`, `status`, `waitingFor`, `sessionId`, `name`). Works on Windows.

**Ways an outside program can put work into a live interactive session:**

| Way | Needs a flag, setting or plugin | Fits Kaava's rules |
|---|---|---|
| **Typing into its terminal** (what Kaava already relays for the user) | none | **yes:** it is exactly what the user does |
| Claude's **cross-session messaging** (`SendMessage`, `@name`; on by default on native Windows from v2.1.234; [cross-session messaging](https://code.claude.com/docs/en/cross-session-messaging)) | none to use from inside Claude. The inbox is a per-session named pipe whose first line must carry a token exported only to that session's own hooks and Bash children | only **as a relay**: Kaava types "tell @api-worker …" into one session and Claude delivers it. Kaava can't post to the pipe itself without the token, and must not try |
| Channels ([channels](https://code.claude.com/docs/en/channels)) | `--channels plugin:…` at launch plus an installed plugin | no: an added flag and a plugin |
| Remote Control ([remote control](https://code.claude.com/docs/en/remote-control)) | `--remote-control` or `/remote-control`, a claude.ai login | no third-party interface |
| `claude -p`, `--input-format stream-json`, the Agent SDK ([headless](https://code.claude.com/docs/en/headless)) | a separate process | no: a second process on the same conversation breaks "never a second writer" (Phase 1, D8), and it isn't the user's terminal |
| Writing a teammate's `inboxes/*.json` | — | **never:** an undocumented write under `~/.claude` |

**Conclusion:** typing into the PTY is the only way that is documented, flag-free, config-free and identical to the user's own action. Kaava's controller is therefore a **typist with rules**: it types what the user wrote, into the sessions the user chose, only when it is safe to type, and proves each delivery from Claude's own transcript.

**Claude's permission modes** cycle with Shift+Tab in the prompt (the footer shows "⏵⏵ auto mode on", "⏸ plan mode on"; the transcript writes `permission-mode` records and each user record carries `permissionMode`, C§3). Switching modes by sending Shift+Tab is possible but blind unless Kaava reads the footer or the transcript after each press; it was not recorded in Kaava's research. Hence decision MC4 below.

### 1.2 What comparable tools do

| Tool | Windows | How it runs the agent | Sends to many? | Progress view, and its source |
|---|---|---|---|---|
| **Claude Code agent view / desktop app** | yes | first-party; background sessions | no ("one message per recipient") | state groups; Haiku-written summaries (costs tokens); teams' task list "can lag" |
| **Conductor** (Mac; per [docs](https://docs.conductor.build/installation), "not available for Windows or Linux yet") | no | its own bundled `claude`; injects system prompts; can set the agent-teams variable ([llms-full](https://www.conductor.build/llms-full.txt)) | no | a Checks tab: git, CI, todos ("todos must be complete before merge"). Per [Axios](https://axios.com/2026/11/04/meta-acquires-ai-coding-startup-conductor) [2026-11-04] it was acquired and is winding down |
| **Crystal → Nimbalyst** | Crystal: build-from-source beta; Nimbalyst: yes | not documented | no | Nimbalyst's kanban: cards **moved by hand** ([nimbalyst](https://nimbalyst.com/kanban-for-claude-code/)). Crystal deprecated (final v0.3.5 [2026-02-26], per [rywalker.com](https://rywalker.com/research/crystal)) |
| **Pane** (dcouple, AGPL) | yes | real xterm.js terminals, "no SDK"; **but registers an MCP server and installs a skill** in the agents' config ([README](https://github.com/dcouple/Pane)) | through an orchestrator agent ("Pane Chat") | blocked/working/done, self-reported over a custom OSC 7501 |
| **Sculptor** (Imbue) | no (Mac, Linux) | containers or worktrees (sources disagree) | no | none |
| **Claude Squad** | broken: no ConPTY path ([#275](https://github.com/smtg-ai/claude-squad/issues/275) [2026-04-07]) | tmux + the real CLI; `-y` auto-accepts | no | none |
| **Vibe Kanban** (sunsetting, [blog](https://www.vibekanban.com/blog/shutdown) [2026-04-10]) | unclear | **headless:** a pinned `claude-code` with `-p` stream-json, injected `Stop`/`PreToolUse` hooks ([source](https://raw.githubusercontent.com/BloopAI/vibe-kanban/main/crates/executors/src/executors/claude.rs)) | no | kanban of user-made tasks |
| **Superset → Paradev** | no (Mac, Linux experimental) | chat or terminals kept by a background process | no | Working / Ready for review / Waiting |
| **Uzi** | no (tmux) | real CLI in tmux | **yes:** `uzi prompt` sends one message to every agent ([docs](https://www.mintlify.com/devflowinc/uzi/commands/prompt)) | none |
| **Codex app** (Windows since [2026-03-04], [OpenAI](https://openai.com/index/introducing-the-codex-app/)) | yes | first-party, Codex only | no | a review queue |
| **Cursor 3 agents window** ([changelog](https://cursor.com/changelog/3-0) [2026-04-02]) | yes | its own agents; `/best-of-n` across worktrees | no | plans in chat |
| **VS Code agents window** ([docs](https://code.visualstudio.com/docs/agents/run/agents-window)) | yes | Claude sessions on the **Agent SDK** in a separate host | no | session list |
| **Zed terminal threads** ([blog](https://zed.dev/blog/terminal-threads) [2026-05-20]) | — | the real terminal, "the only way to keep using Claude Code in Zed with your existing Claude subscription"; says it **can't detect turn boundaries or steer** external agents | no | none |
| **Warp** | yes | real terminal; Claude notifications need a Warp plugin installed into Claude ([docs](https://docs.warp.dev/agents/cli-agents/claude-code/)) | no | attention dots |

**Patterns:** a worktree and branch per task everywhere; attention states (working, needs input, ready for review, done) in a sidebar; diff review with line comments sent back to the agent as a batch; one message to one agent at a time, with coordination handed to an orchestrator agent rather than a human fan-out.

**Gaps Kaava can fill:**
1. **Windows-native, the real interactive `claude`, and nothing changed in Claude's config.** Pane is closest but installs an MCP server and a skill; the tmux tools don't run on Windows; the rest run Claude headless, through the SDK, or as their own bundled binary.
2. **A human's message to a chosen set of interactive sessions, with a receipt per recipient.** Only Uzi broadcasts, without receipts, and not on Windows.
3. **A board from the lead's real plan, with its sources and staleness shown.** Nimbalyst's cards move by hand, agent view's summaries are model-written, teams' task status lags.
4. **Zero-token observation.** Kaava reads what Claude already writes; agent view spends tokens summarising.
5. **Turn boundaries.** Zed says it can't see them; Kaava already does (the title and cursor rule, 5/5 and 0 false in its recordings).

**Ideas borrowed** (each lands in a task below): "To:" offering attention groups as recipients (agent view's grouping); a fan-out shown as a per-recipient receipt row (Uzi's broadcast, made visible); holding a message for a busy agent until its turn ends (the desktop app's "waits until current work finishes"); data sources and staleness on every Build Map card (Pane's stall reminders, teams' "can lag"); presets that only prefill the composer and never write settings; review lenses for "Review & QA" (security, performance, tests); never merging automatically (agent view).

---

## Part 2: Design

### 2.1 Decisions (provisional; each is a question at the end)

- **MC1. The composer types into terminals, and nothing else.** A send is a bracketed paste of exactly the text shown, then Enter, into each chosen session's PTY. No hidden prefix, no flag, no pipe, no file.
- **MC2. It only types when typing is safe.** Per recipient, at the moment of sending, under the supervisor's session lock:
  - the session is a **linked Claude tab** (shells are never recipients: text into a shell runs commands);
  - it is **alive**, its program has bracketed paste on (`?2004`, which Claude sets), and its state is settled **Idle** or **Working** (never Needs you: keys typed into a permission dialog can answer it);
  - it has **no unsent draft:** the supervisor sees every byte the user sends to a session, so it knows whether printable input has gone in since the last Enter, Esc or Ctrl+C;
  - it is not a **Watch-only** pane (DESIGN §7b: Watch only refuses all input);
  - for more than one recipient, the text doesn't start with `/`, `!` or `#` (a slash command, a shell command or a memory note would run in every session).
  A recipient that fails a check is skipped and named ("S02 needs you first"), never typed into.
- **MC3. A busy agent's message waits in Kaava.** For a Working recipient, Kaava holds the message and types it when the agent settles Idle, re-checking MC2 then. Claude also queues typed input while it works, but a turn can end in a permission dialog, and keys must never land in one. "Send now" (Claude queues it) is a per-message option.
- **MC4. "Mode:" is a visible prompt template in M1, not a Claude setting.** Modes: **Ask** (the text as written), **Plan first** ("Plan this first and wait for my go-ahead before editing: …"), **Delegate** (to a lead: "Split this into tasks and use subagents; keep `docs/BUILD-PLAN.md` current: …"), **Review** ("Review … for correctness, security and tests; don't edit."). The template's words show in the field before sending and can be edited. Switching Claude's own permission mode by Shift+Tab is M2 at the earliest, after a recording proves Kaava can read the mode back.
- **MC5. Every delivery gets a receipt from Claude's own transcript.** *Sent* (typed), *Delivered* (a `user` record or a `queue-operation` enqueue with that text appeared in the session's transcript, read by the Spy's tailer), *Started* (its title turned to a spinner). A send with no delivery after 5 s says "not seen in the transcript": the honest failure.
- **MC6. "To:" lists terminals, not providers or models.** Recipients: one terminal (by chip and name), any set of them, **All Claude tabs in this project**, and the attention groups **Idle** and **Working**. Teammates (when the user runs agent teams) appear "via <lead>": Kaava types to the lead ("Message @researcher: …"), the only documented route. Subagents are shown, never addressable.
- **MC7. Kaava starts `claude` only on a click.** The composer offers "Start a new Claude tab for this" and, in M2, "…in its own worktree" (`claude --worktree <name>`, documented). The new tab starts plain; once it is linked and Idle, Kaava types the message as the user would. No playbook ever starts a session by itself.
- **MC8. The plan file is the lead's; Kaava only reads it.** `docs/BUILD-PLAN.md` (decided, row 19) with a fenced JSON block, schema below. Kaava sends the lead the "Create a build plan" or "Keep the Build Map plan" prompt on a click (visible text); the lead writes the file.
- **MC9. Strategy Studio never writes Claude's config.** DESIGN §5 said "Studio writes native config (subagent definitions, hooks, agent teams)". That breaks the hard rule (RS N7). Instead, Studio's playbooks live in Kaava's own `state.db`, run as prompts typed into tabs, and where a native definition would help, Studio shows it as text with **Copy** for the user to add themselves.
- **MC10. Honest progress on the board.** A task's state is what the plan file says, shown with **evidence** next to it (its owner tab's Spy state, commits naming its id, the last build and test facts) and a **stale** mark when they disagree for long (a task Working whose owner tab has been Idle or ended for 10 minutes: "Working? · S02 idle since 14:02"). No percentages anywhere.

### 2.2 The composer

Summoned only (DESIGN row 2): **Message team** in the terminal strip, **Ctrl+Shift+Enter**, the palette, or **Start** (Ctrl+Shift+S). While open it owns input (the gold frame; DESIGN §3); Enter sends and closes; Esc returns to the terminal.

```
┌ terminal (S01 · Lead) ────────────────────────────────────────────────────────────┐
│ … Claude's screen, dimmed caret: "Typing goes to the team · Esc returns here"     │
└────────────────────────────────────────────────────────────────────────────────────┘
┌ Start ▾ │ To: [① S01 Lead ✕] [③ S03 Tests ✕] [+]  │ Mode: [Plan first ▾] │  ➤  ✕ ┐
│ Plan this first and wait for my go-ahead before editing:                           │
│ add offline reading, with resume where the user left off▌                          │
├────────────────────────────────────────────────────────────────────────────────────┤
│ ① S01  Delivered · started 14:02:11     ③ S03  Held: working · sends when idle     │
│ ② S02  Skipped: needs you (permission prompt)                       [Send now ③]   │
└────────────────────────────────────────────────────────────────────────────────────┘
```

- **To:** chips in terminal-chip colours (DESIGN §7b). `+` opens a picker: the project's Claude tabs with their state words, then "All Claude tabs (4)", "All idle (2)", "All working (1)". Sending to more than one shows the list once more on Enter ("Send to 3 tabs?") unless it was picked as a group.
- **Mode:** Ask · Plan first · Delegate · Review (MC4). Changing it rewrites the template part of the text, never the user's own words.
- **The receipt row** appears after a send and stays until the field is summoned again or every receipt is final. Each row: chip, name, and Sent / Delivered / Started / Held / Skipped with the reason. A Held message can be cancelled.
- No model chip and no mic in M1: Kaava doesn't choose a session's model (that is `/model` inside Claude, the user's to type), and dictation is Windows' own (Win+H works in any text field).

### 2.3 Start, the plan preview and Strategy Studio

**Start** (DESIGN §5) is a 392 px popover at the field's left with the five chips. In **M1 each chip is a one-step playbook:** a prompt template, a default recipient (the project's lead tab, the one with chip ①, unless the user picks another) and a default Mode. Choosing one fills the field; nothing is sent until Enter.

| Chip | To | Mode | The text it puts in the field (editable) |
|---|---|---|---|
| Build a feature | the lead | Delegate | "Build: ▌. Write the plan into `docs/BUILD-PLAN.md` first (phases, tasks with ids, dependencies), keep it current as you go, use subagents for independent tasks, and run the tests before saying a task is done." |
| Fix an issue | the lead | Plan first | "Fix: ▌. Reproduce it with a failing test first, then fix it, then show the test passing." |
| Refactor | the lead | Plan first | "Refactor ▌ without changing behaviour. List what you'll change and why, then wait for my go-ahead." |
| Plan & delegate | the lead | Delegate | "Plan ▌ as phases and tasks in `docs/BUILD-PLAN.md`, then start the first phase with subagents." |
| Review & QA | the lead | Review | "Review ▌ with three subagents, one each for correctness, security and tests. Report findings; don't edit." |

**The plan preview** (DESIGN §5, 540 px) comes in M2, with multi-step playbooks: steps (recipient, prompt, gate), each gate a point where Kaava waits for the user's OK before typing the next step; and the **permission envelope** chips become *descriptions of what the prompts ask for*, never settings ("Asks the lead to use worktrees for edits" rather than "Edits in worktrees only"), because Kaava doesn't change Claude's permissions.

**Strategy Studio** (M2) is DESIGN §5's 500 px sheet, cut down: tabs **Steps · Text** (the YAML view, plain text for copy and paste), a playbook switcher, **Save**. "Team" and "Rules" are dropped from M2: they described native config Kaava won't write (MC9). Saved playbooks live in `state.db` and appear in Start's Saved row.

```
┌ Strategy Studio · [Build a feature ▾] ─────────────── ✕ ┐
│ Steps   Text                                            │
│ 1  ① Lead   "Plan … into docs/BUILD-PLAN.md"   ◇ gate   │
│ 2  ① Lead   "Start phase 1 with subagents"              │
│ 3  ③ new tab (own worktree)  "Write the tests for …"    │
│ 4  ① Lead   "Review ③'s branch; don't merge"   ◇ gate   │
│ + step                                                  │
│ Copy a subagent definition for your .claude/agents/ …   │
│                         Saved 14:02 · [Dry run] [Save]  │
└─────────────────────────────────────────────────────────┘
```

### 2.4 Mission Control and the Build Map

**Mission Control** (the sidebar destination) in M1 is one calm page: every project with a plan, its chip ("Phase 2/4 · 6/10"), its attention counts and its tabs' states, sorted Needs you first; a click opens that project's Build Map. Agent Room and Agent Mesh stay out of scope (DESIGN §13).

**The Build Map** follows DESIGN §7d. M1 builds the header chip, the board, the task detail and the revision banner; M2 adds the timeline and scrubbing.

```
┌ Build Map · kaava-IDE ▾   Phase 2 of 4 · Headless VT engine · Task 6 of 10 done ─────────┐
│ docs/BUILD-PLAN.md · read-only · updated by S01 at 14:02 · 41 commits · tests 877 passed ✓ │
├──────────────┬────────────────────────────────────────┬──────────────┬────────────────────┤
│ Phase 1 ✓    │ Phase 2 · NOW · 6 of 10                │ Phase 3 Next │ Phase 4 Later      │
│ ✓ 1.1 …      │ ┌ 2.6 Serializer ─────────────┐        │ ○ 3.1 …      │ ○ 4.1 …            │
│ ✓ 1.2 …      │ │ ◐ Working · ② S02           │        │ ○ 3.2 …      │                    │
│ (15 done)    │ │ writes snapshots · after 2.3│        │              │                    │
│              │ └─────────────────────────────┘        │              │                    │
│              │ ┌ 2.7 Fidelity ───────────────┐        │              │                    │
│              │ │ ◎ Needs you · ③ S03         │        │              │                    │
│              │ └─────────────────────────────┘        │              │                    │
│              │ ┌ 2.8 Reflow port ────────────┐        │              │                    │
│              │ │ ◐ Working? · ④ idle since 13:40 (stale)               │                    │
│              │ └─────────────────────────────┘        │              │                    │
├──────────────┴────────────────────────────────────────┴──────────────┴────────────────────┤
│ ◇ Plan updated 14:02 by S01: 2.8 split in two, 2.11 added. Reason: …  [Show changes] ✕     │
│ timeline (M2):  ●──●──◦──|──●──◇──●───────────────────────────────────────────── [Live]   │
└────────────────────────────────────────────────────────────────────────────────────────────┘
```

**The plan file, schema v1** (`docs/BUILD-PLAN.md`, the first fenced ```` ```json ```` block, or a `BUILD-PLAN.json`):

```json
{
  "schema": "kaava.build-plan/1",
  "title": "Offline reading",
  "phases": [{ "id": "1", "name": "Storage", "goal": "…" }],
  "tasks": [{
    "id": "1.2", "phase": "1", "name": "Schema", "does": "…", "fits": "…",
    "state": "not_started | working | needs_you | in_review | done | failed",
    "owner": "S02 or a subagent's name, optional",
    "after": ["1.1"]
  }],
  "revisions": [{ "at": "2026-11-26T14:02:00Z", "by": "S01", "summary": "2.8 split in two", "reason": "…" }]
}
```

- **Read-only, event-driven.** The Spy plan's filtered watcher (Task 9 there) watches the file; a change re-reads it, debounced 300 ms. A board update is one render.
- **Validation:** unknown fields are ignored; a task with an unknown state shows "unknown"; a JSON error keeps the last good board with a quiet banner ("The plan file has an error at line 12; showing the version from 14:01"). Never a half-parsed board.
- **Evidence beside each task** (MC10): its owner tab's state (by name or chip; a subagent owner by the Spy's child name), commits whose subject names the task id (`git log --grep` through `git.rs`), the worktree's last build and test facts (the Spy plan, Task 11), and the stale mark.
- **Kaava's own plans as the first sample** (the user's note): an adapter reads this repo's `docs/plans/*.md` (`### Task N:` headings; a task is done when its "As built (Task N)" note exists). Read-only, M2, behind a per-project setting.
- **Revisions:** each version of the plan Kaava sees is kept, parsed and sealed, in `state.db` (`plan_versions`: project, seen_at, hash, sealed JSON), with the same retention as screens. The banner compares the newest two; M2's timeline scrubs them. Git history of the file fills in versions from before Kaava watched (`git log -- docs/BUILD-PLAN.md` and `git show <rev>:docs/BUILD-PLAN.md`, added to `git.rs`'s allow-list).

---

**The user's model preference (2026-11-25):** for workflows, Strategy Studio presets, playbooks and the composer's modes, use **Opus at different effort levels**, not Haiku. For example: low for quick checks and reviews, medium for most building, high or max for planning and hard debugging. A step's model and effort apply in one of two ways: the preset starts its tab with Claude's own model and effort flags, an explicit user choice like `--worktree`; or the composer types `/model` and `/effort` into the session. Kaava never edits Claude's config.

**Superseded 2026-11-27** (the user's rules, restated for M2): neither way. `claude` starts exactly as typed, with no model or effort flag, and Kaava never types `/model` or `/effort`; it only suggests them. A step's model and effort are hints (MC16).

## Part 3: Phased plan

### Gates (C1–C10, on top of the Spy plan's and Phase 1's)

| # | Gate | Budget | How |
|---|---|---|---|
| C1 | **Typing safety:** the MC2 matrix (a shell; dead; no bracketed paste; Needs you; a draft typed and not sent; Watch only; `/` to many; a state flip to Needs you between the check and the write) | **0** bytes typed into any refused case; each refusal named | `compose.rs` unit tests; e2e with the fake Claude (it echoes what it receives) |
| C2 | **Exactly what was shown:** the bytes a recipient receives | `ESC[200~` + the shown text + `ESC[201~` + `\r`, nothing else; no environment or argv change (Phase 1 E14) | e2e byte compare; `parity_claude.rs` |
| C3 | **Held messages:** a Working recipient | typed within 500 ms of its settled Idle, after MC2 again; never if it settled Needs you; cancelled ones never | e2e with the fake Claude's `busy`/`idle`/`waiting` |
| C4 | **Receipts are honest** | Delivered only after the transcript shows the text; Started only after the spinner title; "not seen" after 5 s otherwise; 0 false Delivered | unit tests over the tailer's events; e2e |
| C5 | **Idle costs nothing:** composer closed, Build Map closed, Mission Control closed; and each open but idle | 0 chrome frames (K2); 0 timers; the plan watch wakes only on a change | `ui-perf.ps1 -Case idle`; fake timers |
| C6 | **Board speed:** 4 phases, 40 tasks | first render ≤ **50 ms**; re-render after a plan change ≤ **16 ms**; DOM ≤ **900** nodes | CDP marks, `kaava:buildmap` |
| C7 | **Freshness:** the plan file saved → the board changed | p95 ≤ **1 s** | e2e |
| C8 | **The plan parser:** fixtures and a fuzz corpus | never a crash; a bad file keeps the last good board; unknown states shown as unknown; 0 tasks invented | `build_plan.rs` tests |
| C9 | **Read-only:** the repo and Claude's folder | S1 (the `.git` tree) and the plan file's hash unchanged by every Build Map path; the fake Claude folder unchanged (Spy plan A5) | `s1.py`; tree hashes |
| C10 | **Bundle:** | main bundle **+ ≤ 3 KB** gzip JS, **+ ≤ 1 KB** CSS (the composer's shell and the chip); lazy chunks measured alone: Build Map ≤ 12 KB, Studio ≤ 8 KB, Start ≤ 3 KB | `vite build` sizes (see the Spy plan's question 1 on K7) |

**First figures, 2026-11-27** (the Phase 1 plan, "The harness's new gates"; 2 rounds on a PC that was not quiet: first figures, not verdicts): **C6** (`buildmap`) the first open 26.6 ms (its chunk loaded then), again 4.1 ms, the sheet 510 nodes: PASS (the re-render after a change is not measured). **C7** a save to the board changed p95 971 ms: PASS, close.

**Measured 2026-11-28 (quiet round)** (main `bf1b317`, bin `perftest-bf1b317`; conditions as in the Spy plan's Task 13, "Measured 2026-11-28 (quiet round)"; `buildmap` 4 runs; the idle cases alternated with `0b4b474-hw`):

| # | Case | Budget | Measured | Verdict |
|---|---|---|---|---|
| C5 | `idle` (composer, Build Map and Mission Control closed) and `idlewake` | 0 chrome frames; the plan watch wakes only on a change | unfocused 0 frames, 0 recalcs, 0 layouts; `plan-watch` and `fs-watch-plan` 0 wakeups in 60 s | **PASS** (each surface open but idle: not measured) |
| C6 | `buildmap`, 4 phases × 10 tasks | first render ≤ 50 ms; DOM ≤ 900 | first open **30.6** ms (30.0-30.9, its chunk loaded then), again **4.4**; the sheet **537** nodes | **PASS** (the re-render after a change, ≤ 16 ms: not measured) |
| C7 | `buildmap`, 20 saves | the board changed p95 ≤ 1 s | median **346**, p95 **362** ms (most 591) | **PASS** |
| C10 | `pnpm k7` | Build Map ≤ 12 KB, Start ≤ 3 KB | BuildMap **9.45**, Start **1.31** (Studio 6.58 against its revised 12) | **PASS** |

**Not measured:** C1-C4, C8 and C9 (their tests).

**Measured 2026-11-29 (overnight round)** (main `8c98829`, bin `perftest-8c98829`; conditions as in the Spy plan's Task 13, "Measured 2026-11-29 (overnight round)"; one round of each against `perftest-bf1b317`, to catch a regression since the last round):

| # | Case | Budget | `bf1b317` | Head `8c98829` | Verdict |
|---|---|---|---|---|---|
| C5 | `idle` and `idlewake` | 0 chrome frames; the plan watch wakes only on a change | unfocused 0 frames | unfocused **0** frames, recalcs and layouts; `plan-watch` 0 and `fs-watch-plan` 0.05 wakeups a second | **PASS** |
| C6 | `buildmap`, 4 phases × 10 tasks | first render ≤ 50 ms; DOM ≤ 900 | 31.4; again 5.2; 537 nodes | first open **30.7** ms (its chunk loaded then), again **4.8**; the sheet **537** nodes | **PASS** |
| C7 | `buildmap`, 5 saves | the board changed p95 ≤ 1 s | median 347 (342-362) | median **347**, the most **359** ms | **PASS** |
| C10 | `pnpm k7` | Build Map ≤ 12 KB, Start ≤ 3 KB | BuildMap 9.45, Start 1.31 (last round) | BuildMap **10.11**, Start **1.39** | **PASS** |

**Not measured:** C1-C4, C8 and C9 (their tests); C6's re-render after a change (≤ 16 ms).

### Phase M1 (the MVP): one message to many, and a board that tells the truth

**Depends on, from the Spy plan:** Task 2 (the tailer, for receipts), Task 4 (the Spy watch), Task 9 (the filtered watcher, for the plan file), Task 10 (`git.rs` extended, for commits). Tasks M1.1 and M1.2 can start before them.

#### M1.0: Baseline and the fake Claude's input echo
The fake Claude prints every byte it receives (hex) and acts on `busy`, `idle`, `waiting` and `draft` (pretends the prompt has text). Baseline K2, K5, K6, K7, C5. **0.5 h.**

**As built (M1.0, 2026-11-26):** the input echo only; the baseline measurement is left to the user's quiet-window round. `tests/helpers/fake_claude.rs`: its console input is raw and in VT mode, as Claude Code's is (line input, echo and processed input off; a pipe is left alone, so `fake_claude_spy.rs` runs as before); it sets `ESC[?2004h` at start, as Claude Code does; every read is printed in hex, 32 bytes a line (`fake-claude in 1b5b…`). Lines end at a CR or LF outside a paste; a paste's brackets are dropped from the line and a CR inside a paste stays in it, so a pasted `busy` + Enter acts as a typed one and a line that is no command prints `fake-claude prompt <text>`. `busy`, `waiting` and `idle` now also draw Claude's signals (a spinner title `✶ Claude Code`; the idle title `✳ Claude Code` with the cursor hidden; with it shown); `draft` prints `fake-claude draft`. Found: the bundled ConPTY passes a bracketed paste to a VT-input program byte for byte (`ESC[200~`, UTF-8, a CR inside it, `ESC[201~`, the Enter). Test: `tests/fake_claude_input.rs` (the bytes received equal the bytes sent; each state settles as its signals). **Mutants (6, all killed):** cooked console input; `busy` drawing the idle mark; `waiting` leaving the cursor shown; a paste's CR ending the line (killed only after the test also checked that no second prompt was printed); no `?2004h`; the last byte of each read not echoed.

#### M1.1: The send primitive in the supervisor
**Files:** `crates/kaava-supervisor/src/compose.rs` (pure checks + the bracketed write), `session.rs` (per session: draft-dirty from relayed input; the settled state from `signals`), `server.rs`, `messages.rs` (`FEATURE_COMPOSE = "compose"`: `ClientMsg::Compose { id, to: [SessionId], text, hold: bool }` → `ServerMsg::Receipt { id, session_id, state: sent | held | skipped | delivered | started | not_seen | cancelled, reason? }`; `ClientMsg::CancelHeld { id, session_id }`).
**Built:** MC2's checks under the session lock, atomically with the write; MC3's hold (one pending message per recipient, typed on the settled Idle after re-checking); the draft tracker (printable bytes since Enter/Esc/Ctrl+C, excluding Kaava's own writes).
**Tests:** C1, C2, C3. **Mutants:** the Needs-you check dropped; the check outside the lock (a race test flips the state between); the draft ignored; Kaava's own paste counted as a draft; a held message typed into Needs you; `/` allowed to many; no bracketed paste. **1.25 h.**

**As built (M1.1, 2026-11-26):**
- **Protocol** (`FEATURE_COMPOSE = "compose"`, its types in `crates/kaava-ipc/src/compose.rs`, the variants in their own blocks of `messages.rs`, the fixture `fixtures/compose_msgs.json` and `tests/compose_contract.rs`, so the other fixture files' counts stay): `ClientMsg::Compose { id, to, text, hold }` (`hold` required), `CancelHeld { id, session_id }`, and one more than planned, `SendHeld { id, session_id }` ("Send now" on a held copy, so the receipt row needs no cancel-and-resend). `ServerMsg::Receipt { id, session_id, state, reason? }`; states `sent | held | skipped | delivered | started | not_seen | cancelled` (the last-but-one three are M1.2's to send); reasons `not_claude, ended, no_session, not_linked, starting, no_bracketed_paste, needs_you, working, settling, draft, typing, command_to_many, already_holding, watch_only` (the client's own) `, client_gone`. Limits: 64 KiB of text, 64 recipients, ids of 1-64 `A-Z a-z 0-9 - _ .`. A bad message is an `error` and nothing is typed anywhere.
- **`crates/kaava-supervisor/src/compose.rs`** (pure): `check(&Recipient, Rule) -> Verdict { Type, Hold(reason), Skip(reason) }`, in MC2's order (Claude tab, not ended, no command to many, linked and started, bracketed paste on, settled, not Needs you, Working only if it may go now, no draft, no key in the last 2 s, the plan's risk 2). A copy that waits stays held through a Needs you, a draft or a key; only what can't change skips it then. A change not yet settled always holds (even for "Send now"), so nothing is typed while the state may be turning Needs you. `paste(text)`: `ESC[200~` + the text (CRLF, LF and CR each a CR, as a terminal pastes) + `ESC[201~` + CR; any other control character (C0, DEL, C1) refuses the whole text. `Draft`: the user's input only, in every encoding a Kaava terminal sends (plain VT, win32-input-mode records, kitty `CSI u`, bracketed pastes, split across inputs); dirty on text, a newline in the prompt, or Up/Down; clean on Enter, Esc, Ctrl+C; replies, focus and mouse reports are not keys.
- **`session.rs`:** per session `draft` (fed in `send_input`, never by Kaava's writes) and `held` (one at most). **The primitive for other lanes:** `SessionManager::type_checked(id, bytes, rule: impl FnOnce(&Recipient) -> Verdict) -> Verdict` reads the facts and writes in one hold of the `sessions` lock (the radar's Interrupt passes its own Working-only rule with `b"\x1b"`); `compose(id, to, text, wait, sink)`, `cancel_held`, `send_held`. A held copy is checked again at every signals poll (after the watchers are told, so a client sees the Idle before the `sent`) and when its tab's link changes (MC7's new tab); an exit skips it `ended`; a gone connection drops it. The engine is settled before its bracketed-paste mode is read. `Settler::settled()` gives the settled facts and whether a change is pending. Lock order: `sessions`, then the link hub's `links`.
- **Tests:** `compose.rs` (the MC2 matrix, first sent and held; the bytes; the message checks; the draft in each encoding; the 2 s boundary), `session.rs` (exactly once into an idle tab and Kaava's paste no draft; 0 bytes into a draft, a key just pressed, Needs you, bracketed paste off, a shell, an unknown session, `/` to many; held → typed at the settled Idle and not 1 ms before, held through Needs you, one per tab; Send now, Cancel, an exit; a starting tab's copy typed at its link; the race: a test hook between the check and the write finds the lock held), and `tests/compose_e2e.rs` with the fake Claude under the bundled ConPTY (the bytes the program received, compared in full at each step: C2 with a newline; a shell given nothing; Needs you and a draft given nothing; C3 typed 0.3 ms after the settled Idle reached the client, against 500 ms; a held copy through Needs you, then cancelled, never typed; Send now into Working; a new tab's copy typed once linked; `/clear` to two tabs typed nowhere; plain text to two typed into both; the tab's argv its program alone, E14). The fake gained `later <ms> <state>` (a state change with no key typed then). Existing tests extended, none weakened: the `features` lists in `server.rs`'s two tests and `server_e2e.rs`'s welcome gained `"compose"`; `server_contract.rs`'s "every `ServerMsg` has a fixture" counts `compose_msgs.json` as it counts `repo_msgs.json`. The e2e waits for the link and the settled Idle together (waiting for output drops messages that come meanwhile: a flake under load, fixed).
- **Mutants (28, all killed):** the Needs-you check dropped; a held copy typed into Needs you; the check outside the lock (the lock dropped and taken again around the hook); the draft ignored; Kaava's own paste counted as a draft; `/` allowed to many; the bracketed-paste check dropped; no brackets around the paste; newlines not made CRs; control characters let through; settling ignored; recent keys ignored; Working typed while it should wait; no check again at a settle; none at a link; Cancel ignored; an exit leaving the held copy; Send now still waiting; two held copies per tab; a shell typed into; a tab not linked typed into; Esc not ending a draft; Up no draft; a reply counted as a key; kitty Shift+Enter sending; the 2 s boundary inclusive; the engine's bracketed-paste mode ignored (survived at first: killed once the session test turned `?2004` off).

#### M1.2: Receipts from the transcript
**Files:** `agents/claude/receipts.rs` (matches the Spy tailer's `user` and `queue-operation` events to pending sends by text hash; the title's spinner from `signals`).
**Tests:** C4 over fixtures (`queue-operation` enqueue in the worktree fixture; a plain `user` prompt), a 5 s "not seen", a text that Claude shows as "[Pasted text #1]" still matched (the transcript holds the full text). **Mutants:** Delivered on Sent; Started without a spinner. **0.75 h.** (Needs the Spy plan's Task 2.)

**As built (M1.2, 2026-11-26):**
- **The tailer** (`agents/claude/tail.rs`) gains `Prompt { hash, at, queued }` in `Batch::prompts`: each `user` record's own text (not a tool result, not `isMeta`, not the compact summary, not a sidechain's) and each `queue-operation` enqueue's, as a hash only (`prompt_hash`: FNV-1a over the text with CR, CRLF and LF all `\n` and its ends trimmed, so a paste's CRs match Claude's `\n`s). Lines that may hold one pass a second needle list, `PROMPT_NEEDLES` (`NEEDLES` and its count unchanged). The Spy's `Reader` keeps the lead's prompts only (a subagent's transcript holds its lead's words to it), `SpyWatch::on_prompt` hands them on outside its lock.
- **`agents/claude/receipts.rs`** (the plan named it so): `Receipts`, one per supervisor in the link hub. `sent` (called with the `sent` receipt, under `sessions`: a held copy only once typed) records the hash, the time and whether the tab was spinning; `prompts` delivers the oldest waiting message of that tab with that hash recorded no earlier than its send less 50 ms (`SLACK_MS`), one message per record; `phase` (each signals poll, the settled title) marks a message started once delivered and seen spinning after a non-spinning state (a message queued into a working tab starts with the next turn, not the one under way); `tick` says `not_seen` once at 5 s (a late record still delivers), forgets a receipt at 10 min or when its connection has gone. One thread, started at the first send, waiting with no deadline while nothing is pending (at most an hourly wake to see the hub is gone). Lock order: `sessions`, then the receipts' own; nothing there takes `sessions`.
- **"Changes asked"** (the review card's Task 7): `Receipts::asked_since(session, checkpoint)`; `review::review` turns a Done or Ended review into `changes_asked` when Kaava typed a message into the tab since its checkpoint (applied to a cached review too: not part of the cache key). The card (`ui/ReviewCard.tsx`, its chunk) shows "· Changes asked" in its window line, and a receipts row under the actions while the composer's last message has a receipt for this tab ("Changes asked · Sent / Delivered / Started / Held… with Cancel and Send now").
- **Tests:** `receipts.rs` (7: the hash, the tailer's prompts and non-prompts, Delivered then Started and never on Sent alone, an older record of the same text, the queued case, not seen at 5 s and not 1 ms sooner then a late delivery, a gone connection and `asked_since`'s boundary); `session.rs` (`a_typed_message_gets_its_transcript_receipts`: through the manager, a held copy awaited only once typed); `tests/compose_receipts.rs` (the recorded fixtures' prompts, including the resumed session's `-p` enqueue, which the first run of the test found; the Reader's lead-only prompts); `ReviewCard.test.tsx` (3, seen failing first: the row per state and only for this tab, Cancel and Send now, the state word).
- **Mutants (17, all killed):** Delivered on Sent; Started without a spinner; Started on a spinner already there; an older record delivering; another tab's record delivering; one record delivering many; not seen 1 ms early; not seen said twice; a gone connection's receipts kept; the hash not folding line ends; a sidechain prompt counted; a meta record counted; no queued prompts; no prompt needles; no phase from the signals poll; a held message awaited at hold; a held message never awaited.
- **Not built:** an e2e with the fake Claude writing a transcript (the fake writes none); a mutant dropping the Spy loop's `on_prompt` call is covered by no test here.

#### M1.3: The composer UI
**Files:** `apps/desktop/src/ui/Composer.tsx` (main bundle: the field shell), `ui/ToPicker.tsx` (lazy), `state/compose.ts`, `main.ts`, `ui/TerminalStrip.tsx` (Message team), `ui/shell.css`.
**Built:** §2.2: summon, the one-input rule (the terminal's caret dims, the strip says so), To chips and picker with attention groups, Mode templates, the confirmation for many, the receipt row, Held → Cancel or Send now, Esc back to the terminal. Never covers a terminal that needs input (the field sits under the stage, never over it; DESIGN §3).
**Tests:** keyboard path end to end (Ctrl+Shift+Enter, Tab through chips, Enter, Esc); the template never touches the user's words; receipts render per state; focus returns to the terminal; K2 with the field open and idle. **Mutants:** focus left in the field after Esc; the template replacing the text; a group expanded to a shell. **1.5 h.**

**As built (M1.3, 2026-11-26):**
- **Files:** `apps/desktop/src/compose.ts` (the messages, their parser and builders; protocol.ts gained one line per union and one `case`), `state/compose.ts` (the composer's state: pure but for its signals, no DOM, no timer; created by `createStore` as `store.composer` from the store's own signals), `ui/Composer.tsx` + `ui/composer.css` (**one lazy chunk**, the CSS injected from `?inline` as the tour does, not the main bundle's shell as planned: the main CSS was at 48.98 of its 50 KB, and a summoned-only field costs nothing until summoned), `ui/mount.tsx` (`LazyComposer` in a new `#composer` host under the stage in `index.html`: empty, so no height, until summoned), `ui/TerminalStrip.tsx` (**Message team**, shown only while the supervisor lists `compose`; while open, "Typing goes to the team · Esc returns here"), `appkeys.ts` (`compose`: Ctrl+Shift+Enter, either Enter key), `main.ts` (`connect` at each welcome and close, `receipt` to the composer, the key). The ToPicker is in the composer's chunk (it is only ever opened from it), not a chunk of its own.
- **Built:** §2.2. To: chips in chip colours, `+` lists the project's live Claude tabs with their state words, then All Claude tabs / All idle / All working with their counts (a group is its tabs now; a shell is never a recipient, by hand or in a group). Mode: a native `<select>` (Ask, Plan first, Delegate, Review); switching swaps the template it put there and never the user's words; a template the user edited is kept as words and the new one goes around it. Enter sends (Shift+Enter is a new line, an IME composition is left alone) and closes, the keyboard back to the terminal; Esc closes with nothing sent (or, while "Send to 3 tabs?" shows, goes back to the field). Several tabs picked one by one ask once; a group sends at once. A tab in a Watch-only pane is skipped by the client (`watch_only`) and never sent to. Every send is `hold: true`; Send now is the receipt row's. The receipt row stays under the field after it closes, until dismissed or the next summon finds every receipt final; a held one has Cancel and Send now. No model chip, no mic (§2.2).
- **Tests:** `compose.test.ts` (the shared fixture both ways; bad receipts refused, the u32 boundary), `state/compose.test.ts` (templates never touch the words, an edited template kept, the empty boundary; summon sends nothing; exactly the text, once, held; nothing without recipients, words or the feature; the confirmation for many; groups never a shell; Watch only; receipts for the last message only; Cancel and Send now; no timer open or closed), `ui/Composer.test.tsx` (jsdom: Message team → the field has the keyboard → Shift+Enter a new line → Enter sends exactly the field and gives the keyboard back; Esc; the picker's rows; the confirmation and Esc back; a group; Mode in the field; receipts per state with Cancel and Send now; no Message team without the feature). The app-key exhaustive test lists Ctrl+Shift+Enter (its count of taken keys grew by 4, nothing else changed).
- **K7 / C10** (`vite build`): main JS 628.72 → 634.80 KB, **+2.24 KB gzip** (174.71 → 176.95; budget +3); main CSS 48.98 KB, **+0** (budget +1); the composer's chunk 7.39 KB, 2.65 KB gzip, its CSS included.
- **Mutants (16, all killed):** focus left in the field after Esc; the template replacing the text; the template swapped over an edited one; a group expanded to a shell; a shell added by hand; no confirmation for many; a Watch-only pane sent to; Shift+Enter sending; an older message's receipt shown; sent without hold; the field not focused on summon; Ctrl+Shift+Enter not taken; Message team offered without the feature; a template alone counted as a message; receipts cleared on summon while one is held; the strip's one-input note missing.
- **Not done here:** K2 with the field open and idle is the UI perf round's (no UI perf runs in this lane); the unit test shows no timer is armed.

#### M1.4: Start chips (one-step playbooks)
**Files:** `ui/Start.tsx` (lazy), `state/playbooks.ts` (the five built-ins of §2.3 as data).
**Built:** the popover, a chip fills To, Mode and the text; "Start a new Claude tab for this" (MC7: spawns plain `claude` on the click, then the message is Held until the tab is linked and Idle).
**Tests:** each chip's fill; nothing sent on choosing; the new-tab path spawns argv `[exe]` (E14) and types only after Idle. **0.75 h.**

**As built (M1.4, 2026-11-26):** `state/playbooks.ts` (the five chips of §2.3 as data, word for word; `▌` marks where the caret goes and is not kept) and `ui/Start.tsx`, **one lazy chunk** (0.95 KB gzip, against 3 KB), loaded from the composer's chunk the first time **Start ▾** (at the field's left) or **Ctrl+Shift+S** opens it (an app key: the summon and Start together). A chip fills To with the project's lead tab (the live Claude tab with the lowest chip, never a shell), the Mode and the text, the caret at the user's words; nothing is sent until Enter. Each chip names the Opus effort it suits ("suits /effort high"), the user's model preference, as a hint only: Kaava types no `/effort` or `/model` for the user. **Start a new Claude tab for this** (MC7) calls the same `spawn('claude')` as the + menu (a plain tab, argv the program alone: the supervisor e2e checks it, E14), and the first new Claude tab of the project that appears becomes the one recipient (Send says "The new Claude tab is starting…" until then); its message is held by the supervisor until the tab is linked and Idle (M1.1: `a_message_for_a_starting_tab_waits_for_its_link` and the e2e's new tab). **Tests:** `ui/Start.test.tsx` (the five, their caret marks and words, Opus efforts only; the popover's rows; each chip's To, Mode, text, caret, and nothing sent; the new tab: `spawn` called exactly `('claude')`, To set when it appears, Enter sends `hold: true` to it); the app-key test lists Ctrl+Shift+S (+2 taken keys). **Mutants (10, all killed):** a chip's To not the lead (the shell); the caret mark kept; sent on choosing; the new tab isolated (a flag added); the new tab never made the recipient; the Mode not set; Ctrl+Shift+S not taken; the caret not placed; Build a feature without the plan file; sending while the new tab starts.

**As built (merge with main e4325fe, 2026-11-26):** the review card's **Ask for changes** is wired: `main.ts` sets `openComposer` to `store.composer.askFor(to, resume)`: the composer opens with To the session, the field empty and Mode Ask; for an ended tab ("Resume and send") the card's click runs the tab's own Resume (`resume_check`, then ResumeAgent as the Resume button does), the resumed tab becomes the one recipient once it appears, and its message is held by the supervisor until the tab is linked and Idle (MC7). Nothing is sent until Enter. After the send the keyboard goes back to the terminal, not to the card (not built: the card has no focus target to give back to). The composer's chunk adds its CSS through `ui/adopt-css.ts` (`lazy-css.lint.test.ts`). `features()` now lists `repo`, `review`, `collisions`, `compose`, in that order. `review.main.test.ts`'s "no composer wired yet" assertion became "Approve, Resume and send, Open" (the composer is wired), with two new cases: no Ask for changes without `compose`; Resume and send sends `resume_check` and no `compose`. **Mutants (3, all killed):** the composer not wired to the card; an ended tab not resumed first; Ask for changes keeping an old draft. **K7 after the merge:** main JS 638.27 KB / 178.03 KB gzip, main CSS 49.10 KB (the composer adds none to either beyond M1.3's +2.24 KB gzip of JS); Composer 2.60 KB gzip, Start 0.95 KB gzip.

#### M1.5: The plan file reader and the `plan` messages
**Files:** `crates/kaava-supervisor/src/build_plan.rs` (find the block, parse schema v1, validate), `state/` (`plan_versions`, migration), `server.rs`, `messages.rs` (`FEATURE_PLAN = "plan"`: `WatchPlan { path }` → `Plan { path, plan?, error?, seen_at, versions }`; `PlanVersion { path, at }` → the sealed version, decrypted).
**Built:** MC8 and §2.4: the watch through the Spy plan's `fs_watch`; the last good plan kept on an error; each new version stored sealed; the task-id commit evidence through `git.rs` (`log --grep`, capped at 20).
**Tests:** C7, C8, C9; a 1 MB plan file parsed in ≤ 20 ms. **Mutants:** a half-parsed board on an error; the file written (a hash test); versions stored plain (E8's grep). **1.25 h.**

**As built (M1.5, 2026-11-26):**
- **Protocol** (`FEATURE_PLAN = "plan"`, appended last in `features()`; types in `crates/kaava-ipc/src/plan.rs`, the variants in their own blocks of `messages.rs`, fixture `fixtures/plan_msgs.json` and `tests/plan_contract.rs`, counted by `server_contract.rs`'s coverage as the other fixture files are): `watch_plan { path }`, `unwatch_plan { path }` (one more than planned: a project let go stops its watch), `plan_version { path, at }` → `plan { path, file?, plan?, error? { line?, message }, seen_at?, versions, commits? }` and `plan_version { path, at, plan? }`. `path` is the project's folder, echoed. `plan` is the last good plan; `commits`: per task, `{ task, commits: [{ hash, subject }], more }`. A task's states: `not_started | working | needs_you | in_review | done | failed | unknown`; `dropped` counts phases and tasks left out. At most 32 folders per connection.
- **`build_plan.rs`** (pure): `docs/BUILD-PLAN.md`'s first fence whose info string is `json` (backticks or tildes, CommonMark's closing rule; another language's block skipped; an unclosed block is no plan), else `docs/BUILD-PLAN.json` whole. Unknown fields ignored, an unknown state `unknown`, nothing invented (no id, phase or name, or a repeated id: dropped and counted), strings capped at 400 characters, lists capped. A JSON error is an error with the file's line. Commit evidence: a task id matched as a word only (`2.6` never in `12.6`, `2.61` or `v2.6.1`), 20 per task, `more` past that.
- **`plan_watch.rs`:** one `repo::fs_watch` watch per folder, **not recursive**: `docs\`'s own entries (only the two plan names pass the filter), or, until `docs\` exists, the folder's own entries for it to appear. The repo hub's recursive watches are untouched. A change arms a read 300 ms later (re-armed, 1 s after the first at most); one thread, no deadline while nothing is due. The file is read with `std::fs::read` (shared, never written); the same bytes again send nothing. A good plan that differs from the last (its parsed form's hash) is a version: stored sealed (`Kind::PlanVersion = 8`, AAD `project|plan|seen_at`) on the state thread, the newest 200 per project kept. The first read of a folder loads the versions kept and the last of them as the last good plan. Task evidence: one `git log --format=%h %s -n500 HEAD` per read of a good plan, through git.rs's new `Call::LogRecent { max }` (S1's read path `log-recent`, S1c passes), matched locally, rather than a `log --grep` per task as planned (one spawn instead of one per task).
- **Storage:** migration file `0005_plan_versions.sql` (0004 left free for the lane that takes it; db.rs's `MIGRATIONS` order is the schema's: here it is step 4): `plan_versions (project, seen_at, hash, plan_sealed)`. Expiry deletes versions older than the timeline's days (`timeline::store::days`), Clear all deletes them all. `db.rs`'s new-file test now says version 4 and lists `plan_versions` (the only existing assertions changed, by the migration itself); `server.rs`'s two feature tests and `server_e2e.rs`'s welcome gained `"plan"`.
- **Tests:** `build_plan.rs` (6: the first json block, errors with their lines, dropped and capped with the 400-character boundary, fences, commit words and the cap, a 1 MB plan in ≤ 20 ms release / 200 ms debug, a cut-and-flip fuzz pass that never panics or invents a task); `plan_watch.rs` (4, with real folders and a real store: read at the watch, a save seen in under a second (C7), a bad save keeping the last good plan with its line (C8), a second watcher told at once, the file unchanged (C9), versions sealed (no plan text in `state.db` or its WAL) and opened again, unwatch stopping the watch; a plan made later in a new `docs\`; another file in `docs\` reading nothing; versions expired one day past the boundary and kept one day inside, capped at 200, cleared by Clear all).
- **Mutants (17, all killed; one only after the test's read counter counted every read):** the last good plan dropped on an error; an unclosed block read (half a plan); the plan file written; versions stored plain; an error making a version; an unknown state guessed; a repeated task id kept; a task without a phase kept; an id matched inside a longer one; no cap on commits; another file waking a read; the same bytes sent again; versions never expiring; Clear all keeping versions; no cap on versions kept; no watch for `docs\` made later; a read with no debounce bound.
- **Not built:** the file's git history as older versions (§2.4; M2.1's timeline); the worktree's build and test facts as evidence (the Spy plan's Task 11 is not on main); a server e2e of `watch_plan` (the hub is tested in process; the server's dispatch is three lines). A mutant making the watch recursive is caught by no test (behaviour is the same; the code review is its check).

#### M1.6: The Build Map board and the header chip
**Files:** `ui/BuildMap.tsx`, `ui/TaskDetail.tsx` (one lazy chunk), `ui/Header.tsx` (the chip, main bundle), `state/buildmap.ts` (pure: plan + Spy + checks → cards with evidence and stale marks).
**Built:** DESIGN §7d's board without the timeline: phases as columns, task cards with state, owner and "after", selection outlining needs and unblocks, the detail panel with **Jump to session** and Peek (the Spy plan's Task 6), the revision banner with "Show changes" (a diff of the newest two versions), the empty state with a **Create a build plan** button that fills the composer (Start → Plan & delegate). Static; redrawn only on events; the one-time highlight on changed cards.
**Tests:** C6; stale after 10 minutes of an idle owner (fake clock, no timer: the mark is computed when an event arrives or the map opens, never ticked); no percentage anywhere (a render test); keyboard navigation across columns; both themes (K11). **Mutants:** a stale mark from a timer; progress as a bar width; a task without evidence shown as "verified". **2 h.**

**As built (M1.6, 2026-11-26):**
- **Files:** `src/plan.ts` (main bundle: the messages, the envelope's parser, the header chip's counts; `protocol.ts` gained one line per union and one `case`), `state/plans.ts` (main bundle, `store.plans`: the plans watched, the open board, the event clock and when each tab last stopped working; no timer), `state/buildmap.ts` (the chunk: `checkPlan`, whole or nothing; `boardView`; `planChanges`, `changedCards`), `ui/BuildMap.tsx` + `ui/buildmap.css` (**one lazy chunk** `BuildMap`, its CSS through `adopt-css`), `ui/mount.tsx` (`LazyBoard` in the overlay layer), `ui/Header.tsx` (`PlanChip`, existing button classes only: the main CSS gains nothing), `main.ts` (`connect` at each welcome and close, `plan`/`plan_version` to the store, `store.projects` → `sync`).
- **Built:** the board as one sheet over the work area: the header ("Build Map · App", the chip "Phase 1 of 2 · Storage · Task 1 of 2 done", ✕), the source line (the file, read-only, when seen, how many versions, how many tasks left out, and the file's error with its line while the last good plan shows), the revision banner (the newest two versions: the plan's last revision's `by`, `summary` and `reason`, "Show changes" listing what changed: added, removed, renamed, moved, a state moved on; ✕ dismisses it until the next version), phases as columns in the plan's order (a phase its tasks name but it does not list gets a column said so), labelled "Phase 2 · NOW · 6 of 10" (done, NOW, Next, Later), task cards (id, name, the state's glyph and word, the owner's chip or name, "after …"). Selecting a card outlines what it needs and what it unblocks (dashed), and opens its detail (the plan's state, does and fits, the evidence, needs and unblocks, its commits, **Jump to session**). A card that changed since the older version has a one-time outline fade (opacity only; none under reduced motion). Owners: "S02" (or "S2") is the project's terminal with chip 2; any other name is shown as text and said not to be a tab. Evidence: the owner tab's state word, the commits naming the task. Never "verified". Stale (MC10): a task Working whose owner has been idle or ended for 10 minutes or more by the event clock: "Working? · S02 idle since 14:02". The event clock moves on a plan message, a tab's state turning and the map opening (batched: one render per event). No plan: "No build plan in this project yet…" and **Create a build plan**, which closes the map and fills the composer with Start's Plan & delegate (To the lead, Mode Delegate, the caret at the words); nothing is sent. Keys: ←/→ across columns (skipping empty ones), ↑/↓ within one, Enter selects, Esc closes the detail, then the board (the keyboard back to the terminal). The header chip "Phase 2/4 · 6/10" shows only when the current project's plan names a phase, and opens its map.
- **Not built here:** Peek from the task detail (the detail has Jump to session only); the build and test facts as evidence (not on main; *update 2026-11-26:* the Spy plan's Task 11 adds the owner tab's runs to the evidence, its As built); both themes are tokens only (K11's visual check is the UI round's).
- **Tests:** `plan.test.ts` (4: the shared fixture both ways, bad envelopes, the chip's counts and its boundaries), `state/buildmap.test.ts` (7: `checkPlan` whole or nothing; columns, NOW and counts, no percentage, never "verified"; owners and evidence; a phase not listed; the stale mark at exactly 10 minutes and not 1 ms before, ended, working, never quiet; the changes), `state/plans.test.ts` (3: watched and let go, a closed link, the event clock with no timer), `ui/BuildMap.test.tsx` (9: the chip opens the map; the board with no `%`, no width style, no progress element; the keys; the outline, the detail and Jump; Esc twice; Create a build plan sends nothing; a plan that does not check keeps the board, an error with its line; the banner asks for the older version once and lists the changes, the changed card marked; renders on its own signals only; C6 with 4 phases of 10 tasks: 40 cards, ≤ 900 DOM nodes, no timer armed). The render-count test failed first (two renders per message: `batch` added).
- **Mutants (18, all killed):** a stale mark from a timer; progress as a bar width; a task without evidence shown as verified; the stale boundary exclusive; a working owner marked stale; a half-checked plan kept; the chip as a percentage; Create a build plan sending; Esc leaving the keyboard in the board; Esc closing the board with a detail open; arrows not crossing columns; two renders per plan message; a plan of a project let go kept; the clock moved by a state that stays; the needs outline missing; an owner resolved to the wrong chip; the older version never asked for; the chip counting every phase.
- **K7 / C10** (`vite build`, against the M1.5 commit): main JS 645.15 → 648.53 KB, **+1.11 KB gzip** (180.27 → 181.38; the controller's main-bundle total is now +3.35 KB with M1.3's +2.24, over C10's +3 KB line by 0.35 KB); main CSS 49.35 KB, **+0**; the `BuildMap` chunk 13.87 KB, **5.15 KB gzip** with its CSS (≤ 12 KB); Start's playbooks moved to a shared chunk (`playbooks`, 0.60 KB gzip; Start itself 0.46 KB).

#### M1.7: Mission Control
**Files:** `ui/MissionControl.tsx` (in the Build Map chunk), `ui/Sidebar.tsx` (the destination row).
**Built:** §2.4's page: projects with a plan, their chips and attention, Needs you first; a click opens the Build Map. **0.5 h.**

**As built (M1.7, 2026-11-26):** `ui/MissionControl.tsx`, in the `BuildMap` chunk (the board's `Board` draws it; its styles are `buildmap.css`'s `mc-*` rules), and **Mission Control** under the sidebar's projects (`ui/Sidebar.tsx`, existing button classes: the main CSS gains nothing), offered only while the supervisor lists `plan`. One sheet as the Build Map's: every shown project whose plan has been read whole, each a row with the status glyph of its row, its name, its chip ("Phase 1/2 · 1/2", counts), its attention counts ("1 needs you"), and its live tabs' chips and glyphs; sorted Needs you, Failed, Done, Working, Idle (stable: the sidebar's order within one); "N projects without a plan" under it; none: "No project has a build plan yet". A click opens that project's Build Map; Esc closes it, the keyboard back to the terminal. Projects come from the sidebar's shown projects (M1's scope; all projects across windows is M3.3). **Tests:** `ui/MissionControl.test.tsx` (3: no row without `plan`; the rows, their order, chip, counts and tabs, the count without a plan, no `%`, a click opening the map; none, and Esc). **Mutants (7, all killed):** the attention order ignored; a project without a plan listed; a row opening nothing; the row offered without plans; another project's tabs shown; Mission Control never drawn; no count of projects without a plan. **K7:** main JS 648.84 KB, 181.48 KB gzip (+0.10 over M1.6, the sidebar row); the `BuildMap` chunk 15.41 KB, **5.56 KB gzip** with Mission Control and the CSS; main CSS 49.35 KB, +0.

**As built (the hands-on gap, 2026-11-26):** the board's empty state has a way in. The header chip, once the supervisor has read the shown project and found no plan, says **No plan · Create** (**Plan unreadable** when the file is there but never read whole) and opens that project's Build Map, whose **Create a build plan** fills the composer as before (nothing sent). A plan read whole that names no phase still shows no chip. Mission Control lists, under "N projects without a plan", each project read and found without one as a quiet dashed row (`mc-none`, in the `BuildMap` chunk's CSS), whose click opens its empty state; a project not read yet is counted, not offered. Nothing of it runs while idle: both render on the plan messages already watched. **Tests:** `ui/BuildMap.test.tsx` (+3: the chip without a plan opens the empty state and Create sends nothing; Plan unreadable, then the counts, then no chip for a phaseless plan; only for the shown project, gone without `plan`), `ui/MissionControl.test.tsx` (+1: the rows without a plan, one not read yet left out, a click opens its empty state). All four failed on the code before. **K7:** main JS 179.22 → 179.29 KB gzip (+0.07, the chip's second form), main CSS +0, the `BuildMap` chunk 5.55 → 5.63 KB gzip. **Mutants (9, all killed):** the chip before the plan is read; the chip opening nothing; a file error said as "No plan"; a phaseless plan said as "No plan"; another project's chip; Mission Control offering a project not read yet; its row opening nothing; its rows not drawn; its row opening another project.

#### M1.8: Gates, docs and the hands-on round
C1–C10 and the Spy plan's K gates; DESIGN §3, §5, §7d and §14 updated with MC1–MC10 (after the user's answers); `docs/ROADMAP.md`. **Hands-on (H-M1):** with real Claude, the user's account: message three tabs at once (one working, one at a permission prompt, one idle) and watch the receipts; "Build a feature" on a small repo, and watch the lead create `docs/BUILD-PLAN.md` and the board fill and move; edit the plan by hand and see the revision banner. **1.25 h** + about 1 h of measuring wall clock.

**M1 total: ≈ 9.75 agent hours.**

### Phase M2: playbooks, the Build Map timeline, isolation (detailed 2026-11-27, before H-M1)

**Status:** planned to task level on 2026-11-27, before the user's hands-on round H-M1. Every point that depends on H-M1's findings is marked **[H-M1]** and says what is assumed until then; "What H-M1 must tell us" (after the risks) lists them in one place. Lane M-C (the Build Map's timeline, evidence and the dogfood adapter) and the pure cores of lane M-A can start before H-M1.

**What M2 can use now** (built since the M2 scope was written):
- **M1:** the composer and `type_checked` (MC2, MC3), receipts (Sent, Delivered, Started, "not seen"), the Start chips (`state/playbooks.ts`, each with its Opus effort hint), "Start a new Claude tab for this" (MC7), the plan reader with sealed `plan_versions` and the `LogRecent` commit evidence, the board, Mission Control.
- **The review plan:** review cards with Approve (RV6's checkpoint) and `WatchReviews` → `ReviewMark`; the session timeline strip (the `Timeline` chunk, `timeline_at`, frames and git points); the supervisor's turn-end hook (`SaveTimers::take_frame`).
- **The radar plan:** Hold (`SessionManager::is_held`, left there for M2's runner), Interrupt, and **Isolate rung 3** (`isolate_check` / `isolate`: exactly `claude --worktree kaava-s<NN>`, the prompt held until the new tab is linked and Idle, `Isolated` only from evidence, CR8's watch).
- **The forecaster:** the `usage` messages, QF6's warnings and QF7's suggestions.
- **Binders:** a project is a binder of roots; **New Claude tab in ▸** per root; the Build Map from the primary root (PB13); Mission Control's rows per binder.
- **Adapters and profiles:** `caps.composer`; launch profiles chosen per tab, environment only (AP5–AP7).
- **The phone companion:** the bridge role's allow-list (CP9) and `Trigger`s.
- **The Spy's checks** (its Task 11, `checks/book.rs`): tests and builds per worktree, for the Build Map's evidence.

**Decided 2026-11-27 (the user): Mission Control is the entry point; the Studio is a compact sheet.** Asked whether playbooks belong in Mission Control, the user wants it "streamlined, not so large": no new large surface.
- Each Mission Control project row keeps its plan chip and attention, and gains the project's **active run as one line** ("Run: Build a feature · Step 2 of 4 · ready ▸", where ▸ fills the composer exactly as the run strip's Send does) and a **Presets…** button, which opens the Strategy Studio sheet for that project.
- Saved presets come first, in that project's Start menu and on its row, then the built-ins. Start gets **Edit presets…**.
- The run strip is one line under the stage, for the shown project's active run (Q12's recommendation). Every step is a click (Q1), one active run per project (Q13), and effort and model are never typed (Q4).

**Decided 2026-11-27 (the user): Studio = Describe / Presets / Visual builder (tree) with model and effort pickers.** This replaces MC17's "Steps + Text only" and its dropping of "Describe a change". The user: "make it really easy to use either by description into model to auto set up or preconfigured or drag and drop into a tree with model and effort pickers" (the RelayDeck mockups' Strategy Studio: Describe / Visual Builder / YAML, preset chips).
- **Describe:** the Studio puts a request for a `kaava-playbook` block in the composer, for a Claude tab the user picks or a new one, and **the user's Enter sends it**. Kaava never calls a model or a provider itself. The reply is read read-only from that tab's transcript (`playbook_reply`), checked by the one parser and loaded into the builder for review. A block that doesn't parse shows its line and column and offers **Ask Claude to fix it**. Nothing runs until the user saves and starts it.
- **Presets:** the saved ones, the built-ins, and Start's one-step chips (`state/playbooks.ts`, which the existing-presets lane extends). One click loads one into the builder.
- **Visual builder:** the steps as a tree. Steps under the same parent run in parallel. A step after several branches is a **join**: `finished:a,b`, ready when **all** of them have finished. Drag and drop moves a step, and so do its Ready menu and Alt+↑/↓ from the keyboard. JSON stays as the advanced view.
- **Model and effort:** for a new tab, they go in its environment only, as a launch profile sets variables: `ANTHROPIC_MODEL`, and `CLAUDE_CODE_EFFORT_LEVEL`, both documented on code.claude.com's env-vars page (2026-11-27). For a step sent to a running tab, they are hints ("suits Opus · high"). Kaava never types `/model` or `/effort`, and never adds a flag. The default is Opus.

#### M2 decisions (provisional; each is a question at the end)

- **MC11. A playbook is a short list of composer sends, and every send is a click.**
  - A playbook has 1–6 steps. A step is a recipient, a Mode, a text (with `{goal}`), an Opus effort hint and a "ready when" condition.
  - Running one never types by itself. A step that becomes ready shows **Send ▸**, which fills the composer with that step's To, Mode and text, as a Start chip does. The user's Enter sends it, under MC2 and MC3 unchanged.
  - **Run plan** in the preview is the click for step 1 only.
  - This is the user's rule, "nothing automatic acts without a visible click", taken literally: the M2 scope's "gates" become every step boundary. Chaining steps without a click is not in M2 (question 1).
- **MC12. "Ready when" comes from evidence, never from an assumption.** The conditions:
  - **now:** ready at once (parallel steps).
  - **after step N finishes:** every recipient of step N has a Started receipt for it, has then settled Idle (or Done), **and** the Spy shows no child of it still running. **[H-M1]** Background subagents can outlive the lead's turn (§1.1). Until H-M1 shows otherwise, "turn ended and no children running" is taken as the honest "finished".
  - **after you Approve step N's review:** the review card's Approve (RV6) for each of step N's recipients, after the step was sent.
  - **after plan tasks are done:** the named tasks of the plan file read `done`, and none is marked stale (MC10). **[H-M1]** Usable only if leads keep the plan current. Until then it is offered in Studio but used by no built-in.

  A turn can end on a question ("Shall I go on?"). The step still counts as finished, and its card says "S01 ended its turn: read it before you send the next step", with **Open**. **[H-M1]** How often this happens decides whether "finished" needs more than the turn end.

  Ready is a calm word, never a Needs-you item. Send stays available before a step is ready, as **Send anyway**.
- **MC13. The runner is a pure state machine in the supervisor.**
  - It is fed by events the supervisor already has: the signals poll's settled states, receipts, the Spy's children, `ReviewMark`, plan messages, `Isolated` and Hold.
  - It has no thread and no timer of its own. It never calls `type_checked`: it only says which step is ready, and the composer sends. So every safety rule stays in one place.
  - Runs are kept in `state.db`, so they survive a UI reload and a supervisor restart, and a second window or the phone sees the same run.
- **MC14. The recipients a step can name:**
  - **the lead:** the project's Claude tab with the lowest chip, as Start's chips use;
  - **the tab an earlier step used** ("same as step 1");
  - **a tab you pick** in the preview;
  - **a new Claude tab** (MC7's path);
  - **a new isolated session** (`claude --worktree kaava-r<NN>-<step>`, MC15).

  At most 4 recipients per step and 4 new tabs per run. Never a shell, a Watch-only pane, or an agent whose adapter lacks `caps.composer`. In a binder of several folders, a new tab starts in the primary root unless the step names another root.
- **MC15. Isolation is the radar's Isolate, reused.**
  - **A new isolated session step** takes Isolate rung 3's spawn path: `worktree.rs`'s preflight and refusals, exactly `claude --worktree <name>`, and the step's text held until the tab is linked and Idle. The composer gets the same as **…in its own worktree** (MC7's M2 promise).
  - **Before a run,** the preview warns when two steps that may edit would run at once in tabs that share one copy: "② and ③ would both work in the shared copy at once. Give each its own copy?" One click turns them into isolated steps for this run. It is a warning; nothing is changed for you.
  - **During a run,** a collision's Isolate works as built. When `Isolated { session_id, new_session_id }` arrives for a tab the run's later steps name, the run asks once: "Send S03's next steps to S05 instead?" (a click).
  - **Hold** (CR5) holds the run's steps for that tab: they show "Held", and Send is disabled until Release.
  - Isolate's upper rungs (Claude moves itself; end, then resume in its own worktree) plug in through its `RUNGS` after H-X1. Nothing here changes for them.
- **MC16. Model and effort are hints, never typed.**
  - Each step names the Opus effort it suits (low, medium, high or max), shown on the step as "suits /effort high": the user's model preference, Opus at different efforts, never Haiku.
  - Kaava never types `/effort` or `/model`, and never adds `--model` or `--effort`. `claude` starts exactly as typed; an isolated step adds only `--worktree <name>`, the user's own choice in the playbook. Never `--continue`.
  - A step that starts a new tab may name one of the user's own **launch profiles** (the adapters plan, AP5: environment only). Without one, the tab gets the project's default profile, as any new tab does.
  - This replaces the 2026-11-25 note above Part 3 ("the preset starts its tab with Claude's own model and effort flags … or the composer types `/model` and `/effort`").
- **MC17. Strategy Studio is two tabs and a list.**
  - DESIGN §5's 500 px sheet, as §2.3 sketched it: **Steps** (one row per step: recipient, Mode, effort, ready when; Alt+↑/↓ reorders) and **Text** (the playbook as JSON, schema `kaava.playbook/1`, for copy and paste; no new parser crate).
  - **Dry run** is the preview with every refusal shown; it sends nothing. **Save** stores the playbook in `state.db`.
  - Dropped from DESIGN §5: **Team** and **Rules** (native config Kaava won't write, MC9), **Guards** ("Retry 2×, then escalate": nothing retries by itself), **When** (triggers, deferred), and **Describe a change** (Kaava would have to run a model). **Copy** for native definitions stays (MC9).
- **MC18. The Build Map's timeline is the plan's history on real time.**
  - One strip under the board (DESIGN §7d, 112 px) shows:
    - ◇ plan versions: from `plan_versions`, and for older ones the file's git history;
    - ● task completions;
    - | commits naming a task id;
    - ○ test and build results from the Spy's checks;
    - ▸ run steps sent;
    - ✓ reviews approved.
  - Dragging the scrubber shows the board as it stood at a version, built from that version's stored plan. **Live** returns to now.
  - The history is read once, when the strip opens. Scrubbing spawns nothing.
- **MC19. One active run per project; runs sealed and kept 7 days; saved playbooks plain.**
  - A run's goal and step texts are the user's words. They are sealed (a new `Kind::Run`), expire with the screens (7 days), and are cleared by Clear all.
  - Saved playbooks are the user's own templates. They are kept plain, as settings and binder names are (PB6), so that they outlive the day keys. Customize → Saved playbooks lists them, and the user can delete any.
- **MC20. Mode stays a template. Claude's permission mode is shown, never switched.**
  - The M2 scope's M2.7 (Shift+Tab from Mode) is dropped. It would be Kaava changing a Claude setting by keystroke.
  - Instead, each recipient's current permission mode is read from its transcript (the `permission-mode` records and each user record's `permissionMode`, C§3) and shown on the step and on the To chip ("plan mode"). A "Plan first" step to a tab in auto mode says so. The user switches with Shift+Tab, as always.

#### M2 design

##### Playbooks: the preview, the run strip and Studio

**Where a playbook starts:**
- **Start ▾:** the five chips stay one-step. Under them, **Saved** shows up to two playbooks and **All playbooks…**.
- The palette's **Playbooks** group, Customize → Saved playbooks, and Studio.

Choosing a multi-step playbook opens the preview.

**The plan preview** (DESIGN §5's 540 px, above the composer; lazy chunk `Run`):

```
┌ Build a feature · 3 steps ───────────────────────────────────────────── ✕ ┐
│ Goal  [offline reading, with resume where the user left off           ]   │
│ 1  ① S01 Lead       Plan first   suits /effort high    now                │
│    "Plan offline reading … in docs/BUILD-PLAN.md, then wait for my OK."   │
│ 2  ① S01 Lead       Delegate     suits /effort medium  after 1 finishes   │
│    "Start phase 1 with subagents; keep docs/BUILD-PLAN.md current."       │
│ 3  ✚ new tab        Review       suits /effort low     after you approve 2│
│    "Review the changes for offline reading … Don't edit."                 │
│ What the prompts ask for: plan first · subagents · no edits in step 3     │
│ Starts 1 new tab · 5h 62% · resets 16:40 (from Claude Code)               │
│ ⚠ S01 is in auto mode; step 1 asks it to plan first.                      │
│                 [Cancel] [Edit in Studio] [Save as playbook] [Run plan]   │
└───────────────────────────────────────────────────────────────────────────┘
```

- **Run plan** fills the composer with step 1 (MC11). Enter sends it, as any message. Nothing else starts.
- **Refusals** are shown per step, as Dry run shows them: "no lead tab in this project", "S02 is a shell", "not a git repository: no isolated session", or `worktree.rs`'s preflight ("a OneDrive folder").
- **The quota line** is the forecaster's segment, unchanged. Kaava doesn't forecast what a playbook will cost: it can't know.
- **The envelope** describes what the prompts ask for, never a setting (§2.3).

**The run strip** (one line under the stage, where the receipt row lives; shown only while the project has a run; in the `Run` chunk). **[H-M1]** The place follows H-M1's verdict on the receipt row (M1's question 14).

```
▸ Build a feature · step 2 of 3 · Ready: ① S01 finished step 1 at 14:22   [Send ▸] [Skip] [Open] ⋯  ✕
```

- **Expanded** (a click, or ↓): every step with its state and receipts, and the evidence for "ready" in its tooltip ("S01's turn ended 14:22; no subagents running").
  - The states: waiting, ready, sent (then the receipts' Delivered and Started), finished, approved, skipped, held, refused.
- **⋯:** Edit the remaining steps (Studio, for this run only), Retarget a step, End run.
- **When a step becomes ready:**
  - the strip's word turns "Ready", with the one-time highlight (none under reduced motion);
  - the bell gets one quiet line;
  - if Windows notifications are on, Minimal words ("App · step 2 ready").

  Never a Needs-you item, and never a toast that takes focus.
- **Mission Control's row and the Build Map's header** gain "Run: step 2 of 3 · ready" for a project with a run.

**Strategy Studio** (500 px sheet, Ctrl+Shift+Y; lazy chunk `Studio`):
- §2.3's sketch, with **Steps · Text**. A step row's recipient, Mode, effort and ready-when are compact native selects.
- The Text tab is a `<textarea>` of the JSON. The supervisor checks it whole on Save: an error names its line, and nothing is half-saved.
- The built-ins are read-only there, with **Duplicate**.

**The playbook format** (`kaava.playbook/1`):

```json
{
  "schema": "kaava.playbook/1",
  "name": "Build a feature",
  "steps": [
    { "id": "plan", "to": "lead", "mode": "plan", "effort": "high", "when": "now",
      "text": "Plan {goal} as phases and tasks in docs/BUILD-PLAN.md, then wait for my go-ahead." },
    { "id": "build", "to": "step:plan", "mode": "delegate", "effort": "medium", "when": "finished:plan",
      "text": "Start phase 1 with subagents, and keep docs/BUILD-PLAN.md current." },
    { "id": "review", "to": "new", "mode": "review", "effort": "low", "when": "approved:build",
      "text": "Review the changes for {goal} for correctness, security and tests. Don't edit." }
  ]
}
```

- **`to`:** `lead`, `step:<id>`, `pick`, `new` or `new_isolated`. The new ones take `count` (1–4), and optionally `root` (a binder root's index) and `profile` (a launch profile's id).
- **`when`:** `now`, `finished:<id>`, `approved:<id>`, or `tasks:<id>,<id>…` (plan task ids).
- **Substitutions:** `{goal}` (the preview's goal) and `{branch:<id>}` (the branch of an isolated step's worktree, once its link shows it). Nothing else.
- **Checking:** unknown fields are ignored. An unknown `to` or `when` refuses the playbook whole, named.
- **Caps:** 6 steps, 4 recipients a step, 4 new tabs a run, 4 000 characters a text, 64 saved playbooks.

**The built-ins** (multi-step, under the five one-step chips). **[H-M1]** Their steps and words are drafts until H-M1 shows how a real lead answers the one-step chips.

| Playbook | Steps (recipient · Mode · effort · ready when) |
|---|---|
| Build a feature | ① lead · Plan first · high · now → the same tab · Delegate · medium · after 1 finishes → a new tab · Review · low · after you approve 2 |
| Fix an issue | ① lead · Plan first · high · now ("reproduce it with a failing test, then stop") → the same tab · Ask · medium · after 1 finishes ("fix it; show the test passing") |
| Review & QA, three lenses | three new tabs · Review · low · now (correctness, security, tests; each "don't edit") |

Plan & delegate's fan-out, one isolated session per plan task, waits for H-M1 (question 7).

##### Isolation in playbooks (MC15)

- **One spawn path.** `SessionManager::isolate`'s rung 3 is factored into `spawn_isolated(root, name, held_text)`, used by Isolate, the composer's **…in its own worktree** and isolated steps.
  - Names are `kaava-r<NN>-<step id>`, checked against the repository's worktrees (the binders' `worktrees.rs` read) and refused if taken.
- **The shared-copy warning** in the preview. It shows when:
  - two steps can run at once (both `now`, or both after the same step);
  - each goes to a different existing tab in the same worktree;
  - and at least one of them is not a Review step.

  It offers **Isolate both steps** (their `to` becomes `new_isolated`, for this run only) and **Keep**.
- **Evidence afterwards.** An isolated step's tab is "own copy" only from its link (Isolate's `evidence`). Its review card says "in its own copy" (RV3). L3 overlaps between a run's isolated tabs show on their review cards, as built.
- **Retarget.** On `Isolated` for a tab that later steps name, the strip asks once (MC15), through `RunRetarget`.

##### The Build Map timeline (MC18)

**Sources,** read when the strip first opens for a plan, then appended live:
- `plan_versions` (Kaava's own, sealed): all kept, up to 200.
- **The file's git history,** for versions from before Kaava watched:
  - `git log --format=%H %ct -n 50 -- docs/BUILD-PLAN.md`, then `git cat-file blob <hash>:docs/BUILD-PLAN.md` for each;
  - at most 50 commits and 1 MB each, parsed by `build_plan.rs` and never stored;
  - two new read-only calls in `git.rs`, `Call::PathLog` and `Call::BlobAt`, each with its S1 probe.
- **Task completions:** the first version in which a task reads `done`.
- **Commits:** the `LogRecent` evidence already read, matched to task ids.
- **Checks:** the Spy's checks for the primary root (tests and builds, with their results).
- **Runs:** steps sent and finished, from the `Run` messages, merged in the desktop. No new timeline kind goes on the wire, so the session timeline's clients are untouched.
- **Reviews:** the Approve times of the plan's owner tabs, from `ReviewMark`.

**Scrubbing.** The board at a version is `boardView` over that version's plan, with evidence filtered to before its time: "Viewing the build as of Nov 23, 3:10 pm". A version is asked for once (`plan_version`, as the revision banner does) and kept (32 at most).

**Cost.** The strip lives in the `BuildMap` chunk. It is drawn on open and on an event, with at most 120 slots on real time (folded as the session strip's 40 are), and no timer.

##### Evidence and the dogfood adapter

The M2 scope's evidence and dogfood steps, unchanged in intent:
- **Files changed per task:** for each commit that names the task (already listed), `git diff-tree --no-commit-id --numstat -r <hash>` (plumbing, read-only), when the task detail opens only, at most 20 commits, cached by hash.
- **Checks for the task's owner:** the owner tab's runs from the Spy's checks ("Tests 877 passed · 14:02"), stale after its later edits (the review card's rule).
- **"Reviewed in Kaava"** (RV6), when the owner tab's review was approved after the task's last state change.
- **Peek** from the task detail (M1.6's gap), opened on the owner tab.
- **The stale rule's 10 minutes,** tuned from H-M1. **[H-M1]**
- **Kaava's own plans as a source** (M1's question 5, decided yes):
  - a per-project setting: "Plan file: `docs/BUILD-PLAN.md` · Kaava plans (`docs/plans/*.md`)";
  - the adapter reads each plan's task headings (`### Task N:`, `#### Task A1:`, `#### M1.1:`) and phase headings (`### Phase M2`, `### Part A`);
  - a task is **done** when an "As built" paragraph sits under its heading, labelled "As built note found", the only evidence it has; every other task is "not started", never guessed as working;
  - each plan is a group of columns, newest plan first; read-only, through the same non-recursive watch, on `docs\plans\`.

MC1–MC10 are unchanged. M1's chips, composer and board are unchanged except where named here.

#### M2 gates (C11–C20, on top of C1–C10)

Measured in M2.0 (the baseline: main with M1, the radar and the review plan) and again in M2.10, with Phase 1's harness: medians of 4 rounds, bins alternated. Points are % of one core.

| # | Gate | Budget | How |
|---|---|---|---|
| C11 | **Never types without a click** | the runner's module calls no write (a source test: no `type_checked`, `compose` or `send_input` in `playbooks/`); across the run matrix, the bytes typed are exactly the steps the user sent, each equal to the composer's text; **0** bytes for a ready step not clicked, a held tab, or a refused step | `playbooks/run.rs` tests; e2e with the fake Claude |
| C12 | **Ready is honest** | **0** false "ready" across the matrix: Sent with no Started; a turn end while a child runs; a turn end from before the send; an Approve from before the send; a plan task done in an unreadable plan; a stale task. Every "ready" names its evidence | unit tests over event fixtures |
| C13 | **Idle costs nothing** | a run waiting at a step, 8 idle stand-ins, 60 s: **0** runner wakeups beyond the events it is given, 0 timers, 0 threads added; the UI 0 frames with the strip shown (K2) | the runner's counters; `idlewake`; fake timers; harness case: `runidle` (8 stand-ins at their prompt, a run waiting at step 1, its strip shown: the UI's 10 s, then the supervisor's switches and git spawns) |
| C14 | **CPU** | the `spy` case with a run active: supervisor ≤ baseline **+ 0.05**; UI **+ 0.0** with the strip hidden, ≤ **+ 0.1** shown | `ui-perf.ps1 -Case spy -Rounds 4` with a run stand-in; harness cases: `spyrun` (strip hidden), `spyrunstrip` (shown), `spyrunoff` (no run: their comparison) |
| C15 | **New tabs start as typed** | argv exactly `[claude]` for a new step (E14) and `[claude, "--worktree", <name>]` for an isolated one (X7); a profile adds only its own variables (P2); **0** mutating git commands (the spawn log); X7's refusals; the held text typed only once the tab is linked and Idle | e2e with the fake Claude printing argv; the parity test extended |
| C16 | **Hold and retarget** | a held tab's step: Send disabled, and a `Compose` to it held (CR5); after `Isolated`, no step goes to the new tab without the retarget click | e2e |
| C17 | **Timeline: read-only and fast** | S1 across `PathLog` and `BlobAt`, with S1p's stale-file trap; the plan file's hash unchanged (C9); the strip open with 50 git versions: p95 ≤ **300 ms** cold, ≤ **50 ms** cached; a scrub → the board shown p95 ≤ **50 ms** with **0** git spawns; ≤ 120 slots | `s1.py`; CDP marks `kaava:plantimeline`; harness case: `plantimeline` (50 git versions from `plan_load.py`: a cold open and 4 cached ones, a 20-step scrub, its git spawns and slots; timed by the harness in the page, as the product has no mark yet) |
| C18 | **Parsers never invent** | `kaava.playbook/1` and the Kaava-plans adapter, over fixtures and a fuzz pass: never a panic; a bad playbook refused whole, with its line; **0** tasks invented; "done" only with an As built note; a 1 MB plan in ≤ 20 ms (release) | `playbook.rs`, `kaava_plans.rs` tests |
| C19 | **Privacy** | a marker string in a goal and a step text: **0** plaintext occurrences (UTF-8, UTF-16LE) in `state.db`, `-wal`, `-shm` and `supervisor.log` for runs; gone after Clear all and after expiry (E8's grep) | `state_privacy.rs` extended |
| C20 | **Bundle** | main **+ ≤ 0.5 KB** gzip JS (main is at 179.95 of K7's 190 KB), **+ 0** CSS; lazy chunks measured alone: `Run` (the preview and the strip) ≤ **6 KB**, `Studio` ≤ **8 KB**; the `BuildMap` chunk ≤ **+ 4 KB** for the timeline and evidence; K6, K11 held | `pnpm k7` |

**Measured 2026-11-28 (quiet round)** (main `bf1b317`; see C1-C10's "Measured 2026-11-28 (quiet round)"):
- **C20** (`pnpm k7`): **PASS.**
  - `runs` 3.27 KB and `RunStrip` 1.45 KB (the Run preview and strip, ≤ 6 KB).
  - `Studio` 6.58 KB (≤ 8).
  - `BuildMap` 9.45 KB (M1's 5.63 + 4 = 9.63).
  - Main JS 184.21 KB is within K7's 190. The main bundle's +0.5 KB share can't be told apart from the other features merged since M2 (binders, profiles, phone).
- **C13** (a run waiting, 8 idle stand-ins, `idlewake`) and **C14** (`spy` with a run active): **not measured.** The harness has no run stand-in: no case starts a playbook run, so these baselines are still open. The supervisor's idle total without a run is 0.057 a second (the playbooks hub has no thread of its own).
- **C17** (the plan timeline's 300 / 50 ms): **not measured.** There is no `kaava:plantimeline` probe in the harness.
- **C11, C12, C15, C16, C18 and C19:** their tests, not this round.

**Measured 2026-11-29 (overnight round)** (main `8c98829`, bin `perftest-8c98829`; conditions as in the Spy plan's Task 13, "Measured 2026-11-29 (overnight round)"; the head alone, as `bf1b317`'s run stand-in cases have no older bin to compare: `spyrunoff`, `spyrun` and `spyrunstrip` in one series of 4 rounds; `runidle` 2 runs; `plantimeline` 4 runs):

| # | Case | Budget | Measured | Verdict |
|---|---|---|---|---|
| C13 | `runidle`: 8 stand-ins at their prompt, a run waiting at step 1, its strip shown; the page 10 s unfocused, then 60 s of the supervisor's switches | 0 runner wakeups beyond its events; 0 threads added; UI 0 frames with the strip shown | UI **0** frames, recalcs, layouts, fits and renders (the strip shown); the supervisor 0.22 switches a second in all, from `claude-link`, `dir-watch-*`, `usage` and `kaava-state` (0.02-0.06 each); no runner thread, and no thread above 0.06; **0** git spawns | **PASS** |
| C14 supervisor | `spyrun` (a run active in the other project, its strip hidden) and `spyrunstrip` (the run in the shown project, its strip shown) against `spyrunoff` (no run) | ≤ +0.05 | `spyrun` 3.90 (3.61-4.03), `spyrunstrip` 3.60 (3.38-3.87), against 3.67 (3.33-4.21): **+0.23** and **−0.07** | **FAIL by the letter for `spyrun`**, PASS for `spyrunstrip` (below) |
| C14 UI | the same | +0.0 with the strip hidden; ≤ +0.1 shown | hidden: 4.89 against 5.08, **−0.19** (uiCdp −0.02); shown: 5.11 against 5.08, **+0.03** (uiCdp 4.70 against 4.89, −0.19); the strip up in every `spyrunstrip` run and in no `spyrun` run | **PASS**, both |
| C17 | `plantimeline`: a repository whose plan has 50 git versions; the strip opened cold, then 4 times cached; a 20-step scrub | cold p95 ≤ 300 ms; cached ≤ 50; a scrub step p95 ≤ 50 ms with 0 git spawns; ≤ 120 slots | cold **354.2**, 105.8, 107.0, 105.5 (median 106.4; the first run of the series is the 354); cached 16 opens, median **3.9**, the most 5.3; the scrub: 84 steps, median 8.7, the most **19.7** ms, **0** git spawns; **10** slots, 85 events | cold **FAIL** by one run (p95 354); cached, scrub and slots **PASS** |

- **C14's supervisor:** both cases run the same playbook run (only its project differs), and `spyrunstrip` is under `spyrunoff`. The +0.23 is within `spyrunoff`'s own spread (3.33-4.21), and the C13 count shows the run adds no thread and no wakeup at rest. Read it as noise, not a run's cost; four more rounds would settle the letter.
- **C17's cold open:** three of four colds are 105-107 ms. The fourth, 354 ms, was the series' first run: the timeline's lazy chunk and its first `PlanHistory` read on a cold disk cache (each run's repository is made fresh, so the git objects aren't in the file cache yet the first time). With 4 runs, p95 is the slowest one. Probably not the code; a run with the fixture's history read once first would show it.
- **Not measured:** C11, C12, C15, C16, C18 and C19 (their tests); C20 is in `pnpm k7`: `runs` 3.80 KB and `RunStrip` 1.45 (≤ 6), `Studio` 6.62 (≤ 8): **PASS**. `BuildMap` is **10.11 KB**, over C20's own 9.63 (M1's 5.63 + 4) but within the 12 KB cap `k7.mjs` now holds it to (the Chief of Staff's run view, log and Graph view went into it): **over C20's figure, within K7's**; which one governs is the owner's call.
- **Results:** `%TEMP%\kaava-overnight\perf-newcpu`, `perf-idlecases`, `perf-lat`.

**Measured 2026-11-30 (overnight round)** (main `3b3125c`, bin `perftest-3b3125c`, against `perftest-e292a06`; the method, noise and folders are in the Spy plan's Task 13, "Measured 2026-11-30 (overnight round)"; one round, then `plantimeline` again in no later series):

| # | Case | Budget | `e292a06` | Head `3b3125c` | Verdict |
|---|---|---|---|---|---|
| C17 | `plantimeline`: 50 git versions; a cold open and 4 cached; a 20-step scrub | cold p95 ≤ 300 ms; cached ≤ 50; scrub p95 ≤ 50 ms, 0 git spawns; ≤ 120 slots | cold **360.2** (its first run that night), cached 3.9-4.6, scrub at most 16.6, 0 spawns, 10 slots | cold **105.7**; cached **3.9-4.5**; scrub at most **14.6** ms, **0** git spawns; **10** slots | head **PASS** (one run) |

- **C17's slow colds** (360 here, 354 on the overnight round) are each the first `plantimeline` run of a bin in a series: likely the fixture repository's files not yet in the file cache. Every later cold is 105-107 ms.

#### M2 protocol (additive; behind `welcome.features`)

**`FEATURE_PLAYBOOKS = "playbooks"`** (M2.2), offered only with `persist` (its rows are in `state.db`):
- **Playbooks:** `ClientMsg::Playbooks` → `ServerMsg::Playbooks { list: [{ id, name, steps, builtin, updated }] }`; `PlaybookSave { playbook }` → the list, or an `error` naming the field and line; `PlaybookDelete { id }`.
- **The preview:** `ClientMsg::RunCheck { project, playbook_id | playbook, goal, picks: [{ step, session_id }] }` → `ServerMsg::RunPlan { plan_id, steps: [{ id, to: [Recipient], mode, effort, when, text, permission_mode?, refused?: { reason, detail? } }], shared_copy: [{ steps, worktree }] }`.
  - `Recipient`: `{ session_id }` or `{ new: { root, profile?, isolated?: { name, branch } } }`.
- **Starting:** `ClientMsg::RunStart { plan_id, isolate_steps?: [id] }` → `ServerMsg::Run { run_id, project, name, steps: [StepState] }`. It types nothing; the client then fills the composer with step 1.
- **Sending a step:** the composer's own `Compose { id: "run-<run_id>-<step>", … }`; the runner links a send to its step by that id, and the receipts are the composer's. A step to a new tab first sends `RunSpawn { run_id, step }`: plain `claude`, or `claude --worktree <name>`; then `spawned`, and `Run` with the new session ids. The composer's message to it is held as MC7's.
- **Changing a run:** `ClientMsg::RunSkip { run_id, step }`, `RunRetarget { run_id, step, from, to }`, `RunEnd { run_id }`.
- **Watching:** `ClientMsg::WatchRuns` → `ServerMsg::Run` at once for each active run and on each change (at most 2 a second), and `ServerMsg::RunEnded { run_id, reason: done | ended | cleared }`.
- `StepState`: `{ id, state: waiting | ready | sent | finished | approved | skipped | held | refused, sessions: [SessionId], ready_since?, evidence?: { kind: turn_end | approved | tasks, at, detail } }`.

**`FEATURE_PLAN_HISTORY = "plan_history"`** (M2.6): `ClientMsg::PlanHistory { path }` → `ServerMsg::PlanHistory { path, versions: [{ at, source: seen | git, rev? }] }`; `plan_version` takes `rev` in place of `at` for a git version (only with this feature).

**`FEATURE_PLAN_SOURCE = "plan_source"`** (M2.8): `ClientMsg::SetPlanSource { path, source: build_plan | kaava_plans }`; `plan` gains `source`.

**`FEATURE_PERMISSION_MODE = "permission_mode"`** (M2.9): `SessionInfo.permission_mode?`, sent only when the transcript has shown one. Claude's known values pass through; anything else is `other`, never guessed.

**The bridge** (CP9): `watch_runs` joins the bridge role's read-only allow-list. No run action does (question 14).

**Schema:** one migration, the next free number at merge (`0010_playbooks.sql` on today's main): `playbooks (id, name, body, created, updated)`, plain; `runs (id, project, started_at, ended_at, state, body_sealed)`, sealed as `Kind::Run = 10` (append only; never renumber). Runs expire after 7 days in Phase 1's daily pass; Clear all deletes them.

Every message gets fixtures, contract tests both ways, and the v1-client test, as every plan.

#### M2 tasks

Conventions as M1's and the review plan's §5: scratch state and Claude folders, `KAAVA_TEST=1`, tests seen failing first and mutation-checked, existing assertions kept, **no real Claude** outside the hands-on round, an "As built" note per task.

##### M2.0: Baseline, and a fake Claude that writes a transcript
The fake Claude writes a minimal transcript (a `user` record per prompt, `queue-operation` while `busy`, a child's meta file on `child <n>` and its end on `child-end <n>`) under `KAAVA_CLAUDE_CONFIG_DIR`, so receipts reach Delivered and Started end to end (M1.2's "Not built") and the runner's e2e sees children. Baseline C13 and C14. **0.75 h.**

**As built (M2.0, 2026-11-27, lane M-A, before H-M1):** the transcript half only; the baseline measurements (C13, C14) are left to the quiet-window round. `tests/helpers/fake_claude.rs`: sidecar `<exe>.transcript-prompts`, each prompt line a `user` record in the lead's transcript (the text, a CR as `\n`), so receipts reach Delivered and Started end to end; off by default, so every existing test runs as before. Children were there already (`agent <id> …` / `finish <id>`, the Spy plan's Task 0a), used in place of the planned `child` / `child-end`. No `queue-operation` while `busy` (nothing here needs it). Used by `tests/playbooks_e2e.rs`.

##### M2.1: The playbook format
**Files:** `crates/kaava-supervisor/src/playbooks/format.rs` (pure: parse, check, substitute), `crates/kaava-ipc/src/playbooks.rs`, `fixtures/playbook_*.json`; `apps/desktop/src/state/playbookSteps.ts` (Studio's step model and its JSON writer).
**Built:** `kaava.playbook/1` as §M2 design; the built-ins as data, in the supervisor only (Start's one-step chips stay where they are). One parser, in the supervisor; a shared fixture proves the desktop writes what it accepts.
**Tests:** C18's half; the caps at their boundaries; `{goal}` substituted once, never recursively. **Mutants:** an unknown `to` taken; a text over the cap kept; a half-checked playbook saved; `{goal}` inside the goal expanded again. **0.75 h.**

**As built (M2.1, 2026-11-27, lane M-A):**
- **`playbooks/format.rs`** (pure, one parser): `kaava.playbook/1` as §M2 design, checked whole (serde's own line and column for JSON and type errors; the step's line for the rest): `to` is `lead`, `step:<id>`, `pick`, `new`, `new_isolated` (`count` 1-4); `when` is `now`, `finished:<id>`, `approved:<id>`, `tasks:<ids>` (20 ids at most); a `step:` or `finished:`/`approved:` names an **earlier** step only; effort `low|medium|high|max`; step ids 1-16 of `a-z 0-9 _` from a letter (its compose id `run-<12 hex>-<id>` stays inside the composer's 64); a text 1-4 000 characters under the composer's own control-character rule (`compose::paste`, one rule in one place); `root` (an absolute folder) and `profile` for new tabs only; 6 steps, 4 new tabs a playbook. Unknown fields ignored. `{goal}` put in once (`str::replace` never reads the goal for another); `{branch:<id>}` once that step's tab is started. The three built-ins as data (Build a feature, Fix an issue, Review & QA three lenses; **[H-M1]** drafts), ids `builtin:*`, never stored; none uses `tasks:` (Q3).
- **Wire types** in `crates/kaava-ipc/src/playbooks.rs` (M2.2's protocol below). Not built here: `apps/desktop/src/state/playbookSteps.ts` (Studio's step model, lane M-B); the shared fixture is `fixtures/playbooks_msgs.json`.

##### M2.2: The runner, its storage and the `playbooks` messages
**Files:** `playbooks/run.rs` (the pure state machine: events in, step states out), `playbooks/hub.rs` (one per supervisor; fed from the signals poll, the receipts, the Spy watch, the review marks, the plan watch and Isolate's link hub; no thread), the migration, `seal.rs` (`Kind::Run`), `messages.rs`, `server.rs`.
**Built:** MC12, MC13 and MC19; `RunCheck`'s refusals (MC14); a send linked to its step by id; restart: runs read back, step states recomputed from fresh events, never assumed.
**Tests:** C11, C12, C13, C19; the conditions' matrix with fake clocks; a restart mid-run. **Mutants:** ready on Sent; ready with a child running; an Approve from before the send counted; the runner calling `compose`; a timer armed while waiting; the goal stored plain; two active runs in a project. **2 h.**

**As built (M2.2, 2026-11-27, lane M-A; the recommended answers to M2's questions 1-4, 8 and 13):**
- **The model** (`playbooks/run.rs`, pure): a `Run` (id, number, project, name, goal, steps, retarget asks) of `StepRun`s (the format's step with its own tabs, its new tabs' folder, profile and planned worktree names, and what was seen: each send's tab, sequence number and time, `started`, `finished`, `approved`; skipped; refused). Events in (`sent`, `started`, `approved`, `isolated`, `retarget`, `keep`, `spawned`, `advance` over a `World` of fresh facts), `view` out (the wire's `RunInfo`). A step's tabs: those it was sent to once sent (a user who changed To in the composer is honoured), else its own, else (`step:<id>`) that step's, recursively.
- **Readiness, as built** (C12; ordered by the hub's own sequence numbers, never clocks):
  - `now`: ready from the start (evidence `now`).
  - `finished:<id>`: every tab step `<id>` was sent to has its **Started** receipt for it, has **settled Idle (or ended) at a sequence number after the send**, with **no subagent of it running** (a child the Spy can't say counts as running), and, **[H-M1] behind `IDLE_AFTER_LAST_CHILD` (on)**, that Idle came after its last subagent ended (a lead told of a background subagent's end takes another turn). Needs you is no end. Evidence `turn_end`: "S01 ended its turn; no subagents running", at the turn's end.
  - `approved:<id>`: every tab it was sent to Approved (RV6) **after** the send (evidence `approved`).
  - `tasks:<ids>`: the project's plan file read whole and readable **now**, each task `done` (evidence `tasks`). (MC10's stale mark is for Working tasks only; a done task has none.) The facts come from the plan hub's reads, so only while a client watches that project's plan (the desktop watches every shown project's).
  - Finished and approved are sticky (each was an event seen); Hold, a tab's end and a plan read are read fresh at every evaluation. A step not sent whose tab is held is **held** (MC15: Send off until Release); whose tab ended or is gone, **refused `ended`** (Retarget or Skip are the user's). A run is **done** (and ends, `done`) once every step is finished, approved, skipped or refused as planned.
  - Not built: "Send anyway" is the client's (a `compose` with the step's id before it is ready counts as its send).
- **The hub** (`playbooks/hub.rs`, in the link hub beside the receipts): **no thread, no timer** (a source test holds `playbooks/` to no thread, sleep, condvar, `Instant::now` or arm, C13). Fed by: the receipts' `sent` and `started` by the message's id (`run-<run>-<step>`; a new `Receipts::on_receipt` hook), each **settled change** of a tab's signals (in `pump_signals_for`, one atomic load while no run is active), each exit, the Spy's published states (a new `SpyHub::on_state`: children running, the permission mode; kept even with no run active, so a child from before a run counts), Hold (`set_hold`), an Approve (the server, after its mark), each plan read (a new `PlanHub::on_plan`), and Isolate's `isolated` (the link hub). Its lock is a leaf (taken under `sessions`, the receipts', the plan hub's and the isolations' locks; it takes none but a connection's queue and hands storage to the state thread). Watchers are told a run only when its state changed (so no rate limit is needed: the plan's "at most 2 a second" holds by construction, changes being step boundaries). Expiry (7 days from its start, `expired`) is checked at each event and watch.
- **Storage** (`playbooks/store.rs`; migration **`0013_playbooks.sql`, step 12**; `Kind::Run = 10`): `playbooks (id, name, body, created, updated)`, plain (Q8), 64 at most; `runs (id, n, project, started_at, updated_at, ended_at, state, body_sealed)`, the whole run sealed for its id, written when what is kept changes; the daily pass deletes runs last written 7 days ago or more; Clear all deletes them (saved playbooks stay: the user's templates) and ends every active run `cleared`. **Restart:** active runs read back with every tab gone (a new supervisor run's ids name other tabs): sends, Started, finished and approved kept (each was seen); nothing reads ready from a tab of the last run; a step not sent to a gone tab reads refused `ended`.
- **One active run per project** (Q13): `run_start` refused `one_active_run` while the project (its folder, as Windows compares) has one, across a restart too.
- **Protocol** (`FEATURE_PLAYBOOKS = "playbooks"`, offered only with `persist`, last in `features()`; types in `crates/kaava-ipc/src/playbooks.rs`, the variants in their own blocks of `messages.rs`, fixture `fixtures/playbooks_msgs.json`, `tests/playbooks_contract.rs`, counted by `server_contract.rs`'s coverage): `playbooks` → `playbooks { list }`; `playbook_save { id?, text }` (the JSON text, checked whole by the one parser) → `playbooks` or **`playbook_refused { line?, column?, message }`** (one more than planned: the line must reach Studio); `playbook_delete { id }`; `run_check { project, playbook_id? | playbook?, goal, picks? }` → `run_plan { plan_id, project, name, goal, steps: [{ id, to: [{ session_id? | new: { root, profile?, isolated?: { name, branch } }, permission_mode? }], mode, effort, when, text, refused? }], shared_copy?, new_tabs }`; `run_start { plan_id, isolate_steps? }` → `run { run }`; `run_spawn { run_id, step, cols?, rows? }` → `spawned` per tab (and `worktree_ignore` when due), then `run`; `run_skip`; `run_retarget { run_id, from, to, step?, keep? }` (`keep`: the question answered no; one variant instead of two); `run_end`; `watch_runs` → `run` per active run now and at each change, `run_ended { run_id, reason: done | ended | cleared | expired }`; **`run_refused { reason, run_id?, step?, detail? }`** (one more than planned). `StepState` carries what Send ▸ needs (`to`, `mode`, `effort`, `when`, `text`, `compose_id`, `new_tabs`, `spawned`) beside `state`, `sessions`, `ready_since`, `evidence`, `refused`. Descriptive enums forward-compatible (`unknown`); refusals and `StepMode` strict. **The bridge refuses all ten new client messages** (`watch_runs` too, unlike the plan's read-only line: the task's instruction; no run is on the phone yet); `bridge_allow.json` and the every-variant test at **98** variants (was 88); the relay forwards none of the six new server messages.
- **Not built:** the C13/C14 measurements (no perf runs in this lane); a run step's ▸ on the Build Map's timeline (M2.6's strip can merge `run` messages now); the bell line and notifications on ready (M2.4's).

##### M2.3: New and isolated step tabs, the shared-copy warning, retarget and Hold
**Files:** `session.rs` (`spawn_isolated`, factored out of `isolate`), `radar/isolate.rs` (calls it), `playbooks/run.rs` (`RunSpawn`, `RunRetarget`), `compose.ts` / `Composer.tsx` (**…in its own worktree**).
**Built:** MC14 and MC15. A step's profile through `SpawnAgent { profile }`.
**Tests:** C15, C16; Isolate's own tests unchanged. **Mutants:** an isolated step with an extra flag; a taken name accepted; a retarget without the click; a held tab's step sent; the warning missing for two edit steps in one copy, or shown for two Review steps. **1.25 h.**

**As built (M2.3, 2026-11-27, lane M-A):**
- **One spawn path** (MC15): a new isolated step's tab goes through `spawn_linked` exactly as Isolate's rung 3 and New isolated session do; the name is `worktree.rs`'s (`plan_named`, factored out of `plan`: the same preflight and free-name loop, from the base `kaava-r<NN>-<step>`, `-<k>` for each of several), and the flag is `worktree.rs`'s `args` (`--worktree <name>`, nothing else). `SessionManager::spawn_isolated_named` (and a shared `ignore_ask` for the ignore-rule question). A plain new step's tab is exactly `claude` (`spawn_with`). Each with the step's launch profile, else the project's default (`choose_profile`, `spawn_spec_profiled`, as `spawn`). The composer's message to a new tab is held by the supervisor until it is linked and Idle (MC7, unchanged). Not done as planned: no `spawn_isolated(root, name, held_text)` refactor of `isolate` (its tests unchanged): the spawn is shared one level down, and the held text is the composer's own `compose`.
- **The preview's refusals** (MC14): no lead (the project's live Claude tab with the lowest chip whose folder is the project or inside it); no pick; a shell (`not_claude`); an agent without `caps.composer`; an ended tab; too many new tabs; `worktree.rs`'s preflight (`not_a_repo`, `network`, `synced`, `too_long`, `no_name`, with its words); a profile gone.
- **The shared-copy warning** (MC15): two steps that may run at once (the same `when`), to different tabs in one copy (an existing tab's repository root; a new plain tab's folder's), not both Review. `run_start { isolate_steps }` turns those steps into isolated new tabs for this run (their count their tabs'), names planned again, 4 new tabs at most.
- **Retarget** (MC15): on `isolated { from, new }` for a tab a step not sent names, each run asks once (`asks: [{ from, to, steps }]`); nothing goes to the new tab until `run_retarget` (all such steps, or one), and `keep` answers no. A sent step can't be retargeted. `to` must be a live Claude tab with `caps.composer`.
- **Hold** (CR5): a held tab's steps read `held`; the composer's message to it is held by the supervisor as before.
- **Not built** (lane M-B, the UI): the composer's **…in its own worktree**, the preview and the run strip; and the step's profile beyond what the playbook names.
- **Tests** (seen failing first where they could: the e2e's first runs failed on its own waits, and the restart test on a refusal it hadn't expected, which was the right answer): `playbooks/format.rs` (5: the built-ins; an unknown `to` or `when` with its line, a step named before it is defined, bad JSON's line and column, unknown fields ignored; every cap at its boundary and one past it; `{goal}` once, never inside itself, `{branch:}`; a cut-and-flip pass that never panics or passes a cap); `playbooks/run.rs` (9: C12's `finished:` matrix (Sent; no Started; a turn end from before the send; a child running; the child's end before the lead's next Idle; Needs you), a late Started, an ended tab, `approved:` only after the send and for every tab, Hold, `tasks:` (one of two, an unreadable plan), the retarget question once and only the click, a run done, a restart's gone tabs); `playbooks/hub.rs` (5: receipts by compose id and the turn's end, nothing told for another message or tab and no wake (C13's counter); one active run per project; Hold and a child from before the run; an Approve before the send; C19 (a marker in the goal and a step's text in no file of `state.db`, UTF-8 or UTF-16LE), a restart mid-run, Clear all, expiry at 7 days and not 1 ms before, the daily pass's delete); `playbooks/ops.rs` (3: the shared-copy matrix; `kaava-r<NN>-<step>` names, a taken one, no repository; saved playbooks checked whole, plain, listed, never over a built-in, deleted); `playbooks/mod.rs` (C11/C13 at the source: no send primitive, no thread, sleep, condvar, timer, and no `--model`, `--effort`, `--continue`, `--worktree`, `/effort`, `/model` in `playbooks/`); `kaava-ipc/tests/playbooks_contract.rs` (2) and the bridge's every-variant test; **`tests/playbooks_e2e.rs`** with the fake Claude (the preview's refusals, nothing started; the preview; Run plan types nothing; the step's compose, Sent, Delivered, Started; not ready with a subagent running, nor at its end before the lead's next turn; ready with its evidence; Hold and Release; an Isolate mid-run asks once, the step still on the old tab until the retarget; Approve makes the isolated step ready; its tab exactly `claude --worktree kaava-r01-review` in that worktree, the message typed once it is ready; each tab received exactly its steps' pastes and no `/effort` or `/model`; End run; a plain new step's tab exactly `claude`; a second `run_spawn` refused). Existing assertions changed only where the migration and the feature require: `db.rs`'s new-file test (version 12, two tables), `server.rs`'s two `persist` feature lists (`"playbooks"`), the bridge's 88 → 98.
- **Mutants (M2.0-M2.3; 46 run, 45 killed, 1 equivalent):** ready on Sent; ready with a child running; [H-M1] the Idle after the last child not required (unit and e2e); finished without Started; a turn end from before the send; Needs you as a turn end; approved with one tab of two; Hold ignored; a gone tab not refused; `tasks:` done in an unreadable plan; one task of two enough; the retarget asked twice; a retarget without the click; a sent step retargeted; a run never done; a restart keeping its tabs; two active runs in a project; watchers told an unchanged run; a run never expiring; expiry at the 7-day boundary (survived at first: killed once the test checked at the boundary through a watch, which expires); the goal stored plain; Clear all keeping the runs (survived at first: the cleared key hid the row; killed once the test counted rows); a child of unknown state not running (survived at first: killed by a new case); an unknown `to` taken; a text over the cap kept; `{goal}` expanded inside itself; a half-checked playbook saved; a built-in saved over; the shared-copy warning missing, shown for two Reviews, shown for two steps in one tab; a taken worktree name accepted; the runner calling `compose`; a timer armed while waiting; an isolated step named for its session; an isolated step with an extra flag; a step spawned twice; and each event not wired to the runner (the settled phase, `sent`, `started`, the Spy's state, Isolate, Approve, Hold), each killed by the e2e. **Equivalent:** "an Approve from before the send counted" (the sequence check in `Run::approved`): an Approve is applied at its event to the sends made so far, so no later send can meet an earlier Approve; the check stays as defence for sends read back after a restart.

##### M2.4: The plan preview and the run strip
**Files:** `ui/RunPreview.tsx`, `ui/RunStrip.tsx`, `state/runs.ts` (one lazy chunk `Run`), `ui/Start.tsx` (the Saved row), `ui/MissionControl.tsx` and the Build Map header (the run line), `main.ts`.
**Built:** §M2 design's preview and strip; Send ▸ fills the composer (To, Mode, text, caret); the bell line on ready; the quota line from `usage`; the permission-mode warning (M2.9's field, once there). **[H-M1]** The strip's place and words.
**Tests:** keyboard path (Start → a saved playbook → the preview → Run plan → Enter); nothing sent on Run plan alone; Send anyway; refusals shown; C20's chunk. **Mutants:** Run plan sending; Send ▸ sending without Enter; a ready step raised as Needs you; the strip drawn with no run. **1.5 h.**

##### M2.5: Strategy Studio
**Files:** `ui/Studio.tsx` (lazy chunk `Studio`), `state/playbookSteps.ts`, Customize → Saved playbooks, the palette's Playbooks group, `appkeys.ts` (Ctrl+Shift+Y).
**Built:** MC17: Steps · Text, Dry run, Save, Duplicate, Delete, Copy for a native subagent definition (text only, MC9).
**Tests:** Steps and Text agree both ways; a bad Text names its line and saves nothing; Dry run sends nothing; the built-ins read-only. **Mutants:** Save with an error; Dry run sending; a built-in edited in place; Ctrl+Shift+Y not taken. **1.25 h.**

**As built (M2.4 and M2.5, 2026-11-27, lane M-B, before H-M1; the two "Decided 2026-11-27" notes above M2's decisions):**
- **The main bundle** keeps only `runs.ts`: FEATURE_PLAYBOOKS, the signals (each project's active run by its folder's key, the playbooks, Studio's sheet and its last answer), and `connectRuns`, called at each welcome (and with null at each close), which loads the **`runs` chunk** (`state/runs.ts`) when the feature is listed. main.ts hands it the messages its own parse doesn't know, as it does for profiles and push. `ui/mount.tsx`: `LazyRunStrip` (one `useComputed`, the shown project's run) and `LazyStudio`.
- **The build trap, found:** a chunk that main loads with `import()` must not value-import the main module that loads it. `state/runs.ts` value-importing `runs.ts` split Preact's hooks out of the main bundle (`first load (index + hooks, jsxRuntime)`), as a chunk importing `@preact/signals` or `protocol.ts` does. So `state/runs.ts` imports only types from `runs.ts`, and the signals are handed in with `bind(runsLink)`: by `start` and by each chunk that uses it.
- **`state/runs.ts`** (the `runs` chunk): it checks `playbooks`, `playbook_refused`, `run_plan`, `run`, `run_ended`, `run_refused` and `playbook_reply` whole or not at all. A step's Mode is strict, and an unknown state reads `unknown`. A run that didn't change keeps its object, and so do the other projects' runs, so a strip is drawn only for its own run. A refusal of a run's action is put on that run as `note`.
  - **Send ▸** fills the composer: To (the step's tabs), Mode, text, the caret at the end, and the step's `compose_id` as the composer's `next`. `next` is used by the next Send only, and cleared by any other fill. A step to new tabs first sends `run_spawn` (its click), and fills the composer once the run says they started.
  - **Run plan** sends `run_start`, which types nothing. The project's next new run then fills its step 1 the same way and closes Studio. A refusal fills nothing.
  - There are no timers.
- **The run strip** (`ui/RunStrip.tsx`, chunk `RunStrip`, rendered in `#composer` above the composer). One line: the step the run is at ("Step 2 of 4"), its state with its evidence in the tooltip, then Send ▸ (Send anyway while waiting, off while held), Skip step, Steps (every step with its state) and End run. Under it, the run's last refusal, and the one-time retarget question after an Isolate: Send to S05 / Keep S01, each one `run_retarget`.
  - **Not built:** the one-time highlight and the bell line on ready, and Windows notifications. Its place waits for H-M1, Q12.
- **Mission Control** (in the `BuildMap` chunk): under each row (with or without a plan), the active run as one line, "Run: Fix an issue · Step 2 of 3 · ready ▸". Its ▸ shows the project, closes the sheet and fills the composer as Send ▸ does. A project with no run shows instead its first two presets (saved first) as "▸ name", which open Studio to run that preset. Every row has **Presets…**.
- **Start** (`ui/StartPresets.tsx`, in Start's chunk, two lines in `Start.tsx`): the project's saved presets above the chips. Under them, the built-in multi-step presets and **Edit presets…**. A preset opens Studio to run it, with its dry run asked at once.
- **Strategy Studio** (`ui/Studio.tsx`, chunk `Studio`, cap 12 KB in `k7.mjs`): a compact sheet, 560 px at most, over Mission Control or the work area. Tabs **Describe · Presets · Builder · JSON**. Name, Goal, Dry run; the dry run's lines; Duplicate (built-ins, read-only until then), Delete (saved, a second click), Save, Run plan.
  - **Describe:** `describeRequest` puts the user's words and the format into the composer for the tab picked (or a new Claude tab, started on the click). Nothing else is sent. When that tab's state turns from Working, or on **Read the reply**, `playbook_reply { session_id, after }` asks for the block. A valid one loads into the builder. A refused one shows "line L, column C: message" with **Ask Claude to fix it** (`fixRequest`, the composer again). A reply with none says so.
  - **Presets:** the saved ones (this project's or no project's), the built-ins, and Start's chips (`state/playbooks.ts`, as one-step drafts, the caret as `{goal}`). One click loads one.
  - **Builder** (`state/playbookSteps.ts`):
    - A step's parents are what its `when` names. It is indented one level deeper than its deepest parent.
    - Drag a step onto another to put it after that one; with Shift, beside its other parents (a join); onto Start, to run at once.
    - Its Ready menu offers every step that doesn't wait on it (never a loop), and a join with each of them. Alt+↑/↓ moves it in the list.
    - Every change reorders the list so each step follows what it names (`ordered`, stable). A loop is refused.
    - When a step goes, the joins forget it, a step that waited on it alone starts at once, and what went to its tabs goes to the lead.
    - Pickers: recipient (with the count for new tabs), Mode, model (Claude's default, Opus or Sonnet; Opus for a new step), effort, and ready-when, plus the text.
  - **JSON:** the same draft, two spaces, the format's key order. `crates/kaava-ipc/fixtures/playbook_studio.json` holds what `toJson` writes, and the supervisor's parser takes it whole (format.rs's test).
  - **Save** writes the project's folder into the preset, even into a pasted text that names another.
  - **Dry run** sends the draft's text. Run plan starts only the dry run shown, for this draft, goal and picks. The shared-copy warning's "Give each its own copy" checkbox sends `isolate_steps`.
- **The supervisor** (additive; the bridge refuses the new message, and its every-variant count is now **99**):
  - **Scoped presets:** a playbook may name its `project`, an absolute folder of 260 characters at most. `PlaybookInfo.project` lists it.
  - **The model:** a step may name its `model`: an alias or a model's name, 64 characters at most, of `A-Z a-z 0-9 . _ - [ ]`. `PlaybookStep`, `PlannedStep` and `StepState` carry it.
  - **Joins:** `finished:a,b` names earlier steps, each once. The runner keeps a join as `WhenRun::FinishedAll` with AND semantics, its evidence naming every tab. The one-step form stays `WhenRun::Finished`, so runs kept before joins read back as they were.
  - **A new tab's model and effort:** `profiles::model_effort_vars` and `profiles::merge_model_effort`, one shared merge for the project-model lane too, put `ANTHROPIC_MODEL` (when named) and `CLAUDE_CODE_EFFORT_LEVEL` in the step's new tab's environment, over the profile's. `ops::step_env`. Never an argument; the key store is untouched. **Caveat for the user:** Claude Code gives `CLAUDE_CODE_EFFORT_LEVEL` precedence over `/effort`, so in such a tab `/effort` won't change the effort.
  - **Describe's reader:** `playbooks/describe.rs` (pure) finds the newest closed ```` ```kaava-playbook ```` block in the conversation's main-chain assistant text written at or after `after`, in the last 8 MiB of the transcript. A subagent's or another conversation's block never counts. A block past the cap is cut one byte past it, so the parser refuses it. `ClientMsg::PlaybookReply` → `ServerMsg::PlaybookReply { session_id, text?, at?, line?, column?, message? }`, checked by `format::parse`. Nothing is saved or run.
- **Tests.** Written after the code. Each earned its pass under the mutation pass below, where each one fails on a wrong version.
  - **Desktop:** `state/runs.test.ts` (10), `state/playbookSteps.test.ts` (9, with the shared fixture), `ui/RunStrip.test.tsx` (5), `ui/Studio.test.tsx` (9), `ui/MissionControl.test.tsx` (+3), `ui/Start.test.tsx` (+2).
    - Render counts: the strip is drawn 0 times for another project's run, the same run again or a preset list, and once for its own change.
    - No timer, checked with fake timers in the runs, strip and Studio tests.
    - Every wait is `vi.waitFor` with a 5 s bound, or `vi.dynamicImportSettled`.
  - **Rust:** `format.rs` (+3: project, Studio's fixture, joins and model), `run.rs` (+1: a join's AND in either order, and the old form read back), `describe.rs` (3), `ops.rs` (+1 env, +2 scoped saves), `profiles.rs` (+1 merge).
  - **Contract and e2e:** the contract fixtures (`playbook_reply` both ways, the model), and the bridge's every-variant count at 99. `playbooks_e2e.rs`: a plain new step's tab has `ANTHROPIC_MODEL=sonnet` and `CLAUDE_CODE_EFFORT_LEVEL=low` in its environment while its argv stays exactly `claude`, and an isolated step's tab has its effort.
- **Mutants (40 run, 40 killed).** Two survived at first: "a refused Run plan still fills the next run" (killed once the next run's step 1 was ready) and "Save not scoped to the project" (killed once a pasted text named another folder).
  - **Desktop:** Send ▸ sending without Enter; a held step sendable; an unchanged run given a new object; the strip subscribed to every run; a refused Run plan filling the next run; Run plan filling before the run came; a new-tab step filled before its tabs started; another project's saved preset offered; built-ins before saved; half a playbook list taken; a run with an unknown Mode taken; the next message keeping the step id; a stale dry run started; Describe reading before the turn ended; another tab's reply loaded; Describe sending without Enter; Save not scoped; a built-in editable; Shift-drop making no join; the tree not reordered; a descendant offered as a parent; a join dropped whole when a parent went; the JSON keeping count 1; the JSON dropping the model; Mission Control's ▸ leaving the other project shown; the retarget keep flag reversed; Start's saved section showing the built-ins; the chunk never watching runs.
  - **Rust:** a join ready on one parent (OR); a join naming a step twice; a join naming a later step; a model with a space; a project not checked at 260; the merge case-sensitive; a new step's tab without its model; the step env not applied at the spawn (the e2e); a block from before the send; a subagent's block; a block not closed; a run kept with the old form unreadable.
- **Not built (after H-M1):** the strip's ready highlight, bell line and notifications; Ctrl+Shift+Y, the palette's Playbooks group and Customize → Saved playbooks; Copy for a native subagent definition; "Edit the remaining steps" for one run; the Build Map header's run line; the timeline's ▸ run steps; a step's launch-profile picker; `xhigh` effort.
- **K7:** main JS 181.13 → **181.56** KB (+0.43); main CSS +0. `runs` 2.93, `RunStrip` 1.45, `Studio` 7.25 (cap 12), `Start` 0.47 → 0.85, `BuildMap` 8.66 → 9.05 (cap 12). `k7.test.ts` holds the five new modules out of the main bundle, and the first load is index + jsxRuntime only. After merging main at 65cf641 (the planning presets): main JS **181.81** KB, `Studio` 7.29, `Start` 0.92. Studio's Presets now also lists Start's planning presets (`startRows`, for the project's survey). After merging main at 5efb973 (resume-ux): Start's two-line rows hold the saved presets above and Edit presets… below. **The placeholder rule is followed:** a dry run with no goal typed puts Start's `‹the goal›` in for `{goal}`. Send ▸ selects that placeholder in the composer, and the composer refuses Send while it is left (3 more mutants, all killed: the placeholder not selected, an empty goal sent empty, Start's saved presets after the chips). The bridge's every-variant count is now **102**: `playbook_reply` 101, after `conversations` and `resume_in`; (23, 79).

##### M2.6: The Build Map timeline
**Files:** `git.rs` (`Call::PathLog`, `Call::BlobAt`, with S1 probes and `harness.py static`'s S1c list), `plan_watch.rs` (`PlanHistory`), `state/buildmap.ts` (the board at a version), `ui/BuildMapTimeline.tsx` (in the `BuildMap` chunk).
**Built:** MC18 and §M2 design's sources, scrubbing and cost.
**Tests:** C17; the board as of a version (a task added later absent, a done task back to working); a git version unreadable → skipped and said; Live. **Mutants:** a git spawn per scrub; the plan file written; a version parsed twice; the strip ticking. **1.75 h.**

**As built (M2.6, 2026-11-27, lane M-C, before H-M1; Q15's recommended answer):**
- **git.rs:** `Call::PathLog { path, max }` (`log --no-color --no-renames --no-abbrev --raw --format=%H %ct -n<max> HEAD -- <path>`: each commit's time and the file's blob id after it; the path must be plain, `plain_path`: no option, no `:` magic, no glob, no `..`) and `Call::Blobs` (`cat-file --batch`, full blob ids on its stdin). One `cat-file --batch` for all the versions instead of a `cat-file blob <rev>:<path>` each as planned: two spawns for the whole history, and no path inside the repository to work out. `LogRecent`'s format is now `%H %ct %s` (the full id and the time: the timeline's commits, M2.7's files). `SUBCOMMANDS` gains `cat-file` and `diff-tree`. **S1:** `rs_checks.read_paths` gains `path-log`, `blobs` (fed the fixture's `CLAUDE.md` blob and an id that names nothing: `READ_INPUT`; `rs_common.run`/`git` take an input) and `commit-numstat`; S1c passes; `harness.py run --fixtures small --worktrees 1 --no-b5`: S1 passes on every variant (junction, submodule, LFS, long paths, line endings, 1 worktree), the index made stale first.
- **Protocol** (`FEATURE_PLAN_HISTORY = "plan_history"`; types in `plan.rs`, variants in their own blocks of `messages.rs`, fixture `fixtures/plan_m2_msgs.json`, `tests/plan_m2_contract.rs`, counted by `server_contract.rs`'s coverage; the bridge refuses the three new client messages, `bridge_allow.json`): `plan_history { path }` → `plan_history { path, versions: [{ at, source: seen | git_history, rev?, done? }], skipped?, more? }`; `plan_version` takes `rev` beside `at` (not in place of it: `at` is that commit's time; the reply echoes `rev`). The source word is `git_history`, not `git`: `harness.py static`'s S3a refuses the literal `"git"` in product code.
- **plan_watch.rs:** git is read through a `PlanGit` trait (`Git`: git.rs; a closure stays a stand-in for the recent commits only). `PlanHub::history`: the git part read once per folder (51 commits asked, `more` past 50; a blob over 1 MB, missing or not parsing whole skipped and counted; a commit that left the parsed plan as it was is no new version; only versions from before the first seen one), the seen versions' done tasks opened from the store once each; each version lists the tasks that first read `done` in it. `plan_version` with `rev` is answered from what was read: a scrub spawns nothing and parses nothing.
- **Desktop** (the `BuildMap` chunk): `state/planTimeline.ts` (the history checked whole or not at all; the events; the version at a time; the commits made by then) and `ui/BuildMapTimeline.tsx`. The session strip's `slots` (state/timeline.ts) now takes the kinds and their ranks, and `stepped` is shared; the two chunks share it in a small `timeline` chunk. The strip: ◇ a version, ● a completion, | a commit naming a task (one with a time), ○ the primary root's build and test runs, ✓ an owner tab's Approve; ≤ 120 slots; ←/→, Home/End, a drag; Esc (or **Live**) returns to now, a second Esc closes the board. Scrubbed: "Viewing the build as of Nov 23, 3:10 PM", the version asked once and kept (40 at most, `state/plans.ts`; one let go is asked again), the board that version's plan with the commits made by then and no owner state, check or stale mark; nothing is drawn while the version is read, and the revision banner waits for Live. The history is asked when the board shows a plan, and again when a new version arrives.
- **K7 / C20** (`pnpm k7`, M2.6-M2.9 together): main JS 179.95 → 180.43 KB gzip (**+0.48**, against +0.5: the messages' envelopes and the store's asks), main CSS **+0**; the `BuildMap` chunk 5.92 → 8.67 KB (**+2.75**, against +4; cap 12); `Composer` 2.64 → 2.86 KB; `Timeline` 4.04 → 2.53 KB, with the shared `timeline` chunk 1.79 KB; `permissionMode` 0.27 KB. `k7.test.ts` holds the three new modules out of the main bundle.
- **Not built:** ▸ run steps (no runner on main yet: M2.2); the git history of Kaava's own plans (many files; the strip shows their seen versions only); C17's `kaava:plantimeline` CDP marks (no UI perf runs in this lane).
- **Tests:** git.rs (the calls' arguments; what is not plain refused, the 256-character boundary; a path log's commits and blobs, a delete and a merge without one; a batch's blobs, a missing one, the cap and the cap plus one, a record cut short); `tests/plan_git.rs` (a scratch repository: two versions and their blobs, the cap, no spawn for what is no id, from a subfolder, `.git` and the plan file unchanged with the index stale); plan_watch.rs (the history read once and only before the first seen version, a bad version skipped and counted, a prose-only commit no version, the done tasks per version, a scrub's version with no git read, an unwatched folder; 51 commits say `more`); `state/planTimeline.test.ts` (8), `ui/BuildMap.test.tsx` (+6: asked once and at a new version; no strip without the feature; the strip's glyphs and note; Home → the git version asked once with its `rev`, nothing drawn until it comes, then the board as it stood, back and forth asks nothing, Esc → Live with the board open; the newest version asks nothing and hides the banner until Live; no timer); `state/plans.test.ts` (+5).
- **Mutants (all killed):** a git spawn per scrub; a version parsed twice (the history not kept); the plan file written (both sources); git versions after the first seen one kept; a prose-only commit made a version; an unreadable version not counted; a missing blob not counted; `more` not said; git history read for Kaava's plans; a path with `..` given to git; the blob cap exclusive; a deleted file's all-zero blob taken as a version; blob asks not filtered to ids (killed once `plan_git.rs` counted spawns); a commit time not read; the strip ticking (a timer); scrubbing showing the live board while the version is read; a git version asked without its `rev`; the history asked only once; a message asked twice; versions kept past 40; one let go never asked again (killed once the test asked for it first); `versionAt` and `pastCommits` exclusive at their boundaries; a commit with no time made an event; a seen version the history holds added again; a history version of an unknown source taken; a crowded slot not showing its most telling glyph; Esc on the strip closing the board (killed once the test closed the detail first); the revision banner shown while scrubbed (killed once the test had two versions).

##### M2.7: Richer evidence on cards
**Files:** `git.rs` (`Call::CommitNumstat`: `diff-tree --numstat`), `plan_watch.rs`, `state/buildmap.ts`, `ui/BuildMap.tsx` (the task detail, Peek).
**Built:** §M2 design's files per task, checks, "reviewed in Kaava", Peek; the stale minutes as a constant H-M1 sets. **[H-M1]**
**Tests:** numstat only at the detail's open, cached; checks stale after an edit; never "verified". **Mutants:** numstat at every plan read; a check from another worktree shown; "reviewed" before the last state change. **0.75 h.**

**As built (M2.7, 2026-11-27, lane M-C; the stale minutes wait for H-M1):**
- **git.rs:** `Call::CommitNumstat { rev }`: `diff-tree --no-color --no-ext-diff --no-textconv --no-commit-id --numstat -r -M -z --root <rev> --` (plumbing, two trees; a full id only; `--root` so a first commit has its files), parsed as `diff-index --numstat`.
- **Protocol** (`FEATURE_PLAN_FILES = "plan_files"`; the plan named no message for the files): `plan_task_files { path, task }` → `plan_task_files { path, task, files: [{ path, old_path?, added?, removed?, commits }], more?, commits, unread? }`; `plan.changed: [{ task, at }]`; a commit's `at`.
- **plan_watch.rs:** `task_files`: the commits naming the task (20 at most, as listed), each one's files read only then and cached by commit id (512), summed per file, most lines first, 50 listed; an abbreviated id (an older log's) is never given to git and is counted `unread`. `changed`: since when each task's state has been what it is, kept across versions for a state that stayed; a version loaded at start says its own time (later than the truth, never earlier).
- **Desktop:** the task detail asks for its files when it opens (once per count of its commits) and lists 8; **Peek** opens the owner tab's Peek (its own popover and `ScreenView`, only while the tab is live; Esc closes it); "Reviewed in Kaava" when the owner tab's Approve came after the task's `changed` time and nothing is unreviewed since (no time: never said); the owner's permission mode beside its state (M2.9); a Kaava plan's done task says "As built note found" (M2.8). The owner tab's runs (Task 11's `buildmap-checks.ts`) were there already, stale after its later edits as the status bar says. Commits show 7 characters of their full ids. Never "verified".
- **Not built:** the stale minutes from H-M1 (`STALE_MS` stays 10 minutes: Q16).
- **Tests:** plan_watch.rs (`changed` across three versions and at start; files read only when asked, summed, cached, an abbreviated id not given to git, a task with none); `state/buildmap.test.ts` (+4: "Reviewed in Kaava" after the change and not at it, not with work since, not without a time or an owner tab; the mode beside the state; As built only for done; a past board's evidence); `ui/BuildMap.test.tsx` (+3: files asked once at the detail's open, listed, none without the feature; Peek on a live owner, none on an ended one; not redrawn by the Spy's pace).
- **Mutants (all killed):** numstat at every plan read; numstat not cached; an abbreviated id given to git; a commit id that is not full given to diff-tree; `changed` not kept for a state that stayed; `changed` at start earlier than the kept version; "reviewed" at the change itself, and with work since; As built said for a task not done; a past board showing the owner's state now; files asked without the feature; Peek for an ended owner; the board subscribed to the Spy's pace. A check from another worktree: `checkEvidence` matches the owner tab's own session id (Task 11's, unchanged), so there is no worktree to confuse.

##### M2.8: Kaava's own plans as a source
**Files:** `crates/kaava-supervisor/src/kaava_plans.rs` (pure), `plan_watch.rs`, the project setting.
**Built:** §M2 design's adapter, over this repository's `docs/plans/*.md` as fixtures.
**Tests:** C18's half; the controller plan itself read as M1.0–M1.8 done and M2's tasks not started; a heading inside a code fence ignored. **Mutants:** "done" without an As built note; a fenced heading taken; another file in `docs\plans\` waking a read. **0.75 h.**

**As built (M2.8, 2026-11-27, lane M-C):**
- **`kaava_plans.rs`** (pure): each `docs/plans/*.md` (64 newest, 16 MiB in all) a group of columns, newest first by name; a phase is a `Phase <id>` or `Part <id>` heading, its tasks those under it at a lower level (a task before any is under a phase named after the file's title); a task heading is `Task <id>:` or `<id>:` (letters then digits and dots: `M1.1:`, `A1:`, `B5:`); **done** only when a line under it (or a lower heading of its section) starts `**As built` or `As built`, else **not started**; headings in fences ignored; an id repeated in a file dropped and counted, one in two files named with its file (`3 (collision-radar)`); a file that is not UTF-8 left out and counted.
- **Protocol** (`FEATURE_PLAN_SOURCE = "plan_source"`): `set_plan_source { path, source: build_plan | kaava_plans }`; `plan.source`. **The setting** is kept per folder in `state.db`'s settings (`plan_sources`, the supervisor's own, off the clients' allow-list), read on the hub's thread at a folder's first read. Each source keeps its own versions (`plan_versions.project` is the folder's key, `#kaava_plans` after it for Kaava's plans), so the banner and the timeline never compare a plan file with Kaava's plans.
- **The watch:** non-recursive on `docs\plans\`, only `.md` names wake a read (else on `docs\` for `plans` to appear, else on the folder for `docs`); the read hashes every file's name and bytes, so the same files again send nothing.
- **Desktop:** a select in the Build Map's source line (and its empty state): "Plan file: docs/BUILD-PLAN.md" · "Kaava plans (docs/plans/*.md)"; a done task's evidence is "As built note found".
- **Found:** the plan said M1.0–M1.8 read done; M1.8 has no As built note, so it reads not started (honest; the test says so).
- **Tests:** `kaava_plans.rs` (5: done only with a note, the next task's note not this one's, words that only mention it; ids and files; headings that are no tasks; this repository's plans (M1.0–M1.7 done, M1.8 and M2.10 not started, nothing invented); a 1 MB plan in ≤ 20 ms release (200 debug), every cut and 2000 flipped bytes never panic); plan_watch.rs (the source set, read from `docs\plans\`, a `.txt` wakes nothing, a change read, its own versions, kept for the next run, and back).
- **Mutants (all killed):** done without an As built note; a fenced heading taken; the next task's As built counted for this one; a repeated id kept; an id in two files not named with its file; another file in `docs\plans\` waking a read; the two sources sharing versions; the source not kept; the source select without the feature.

##### Planning presets for existing projects

**Decided 2026-11-27 (the user): planning presets for existing projects.** While testing, the user said: "For pre-existing projects we need better presets for the mission control planning." The only way in was **Create a build plan** (Start's Plan & delegate: "Plan ▌ as phases and tasks…, then start the first phase with subagents"), and it assumes a fresh start. A project with history, code and its own notes now gets presets that start from what is there. They are one-step playbooks as data, like the Start chips. Each fills the composer for the lead with a Mode and an Opus effort hint (a hint only; Kaava never types `/effort`), and none sends itself: the user's Enter does. The supervisor finds the project's own planning files, read-only, and the presets name them.

**As built (2026-11-27, lane `existing-presets`):**
- **The presets** (`state/playbooks.ts`, the `playbooks` chunk; no caret mark, the caret at the end). Each preset that writes the plan ends with the schema sentence: "Kaava reads the plan from the first ```json block in `docs/BUILD-PLAN.md`, in exactly this shape: `EXAMPLE`. A task's state is one of not_started, working, needs_you, in_review, done or failed; every id is unique, every task names a listed phase, and each text stays under 400 characters." `EXAMPLE` is one phase, one task and one revision of schema v1 (§2.4). `tests/plan_presets.rs` reads it from `playbooks.ts` through `build_plan::parse_file`, and the desktop reads it through `checkPlan`.
  - **Map this project** (Plan first, high): "Map this project as it stands into `docs/BUILD-PLAN.md`. Read the code, the recent git history and the notes already here (Kaava found …), without changing anything. Make a phase for each area of work: finished work is a `done` task only with evidence (name the commit or the file in its `does`), open work is `not_started`, and nothing is guessed as `working`. Add one revision saying the plan was mapped from the project's current state. Change no code and no other file, and stop once the plan is written so I can review it." + the schema.
  - **Import my existing plan** (Plan first, medium), offered only when there is something to import: "Import my existing plan from `ROADMAP.md`, `CHANGELOG.md` (its latest entries only), the “Roadmap” section of `README.md` and 3 more in `docs/plans/` into `docs/BUILD-PLAN.md`. Keep its phases, tasks and wording as written (shorten only a name that is too long), mark a task `done` only where it says so, and every other one `not_started`. If `docs/BUILD-PLAN.md` is already there, keep its text and add the block at its top. Leave every other file and the code as they are, and stop once the plan is written so I can review it." + the schema. A changelog alone is a history, so it offers no import. When the survey finds `docs/plans/` in Kaava's own format, those files are not imported: **Show docs/plans/ as Kaava plans** is offered instead, which is M2.8's `set_plan_source` and types nothing.
  - **Plan the next milestone** (Plan first, high): "Plan the next milestone. Read `docs/BUILD-PLAN.md` (if it isn't there yet, first map the project's current state into it, read-only) and the recent git history, then propose the next phase: its goal, and its tasks as `not_started`, each with what it does, how it fits and what it comes after. Add that phase to the plan with a revision saying why, change nothing else, and stop for my review before any work starts." + the schema.
  - **Pick up where we left off** (Plan first, medium): "Pick up where we left off. Read the recent git history, the uncommitted changes, `docs/BUILD-PLAN.md` and the notes here (Kaava found …), without changing anything, and tell me where things stand: what was finished last, what is half done, and what is still open. Then propose the next few tasks, in order, and stop for my review. Don't change any file yet."
  - **Stabilize** (Review, high): "Plan a stabilizing pass over this project. Find its weak spots by reading the code, the tests and the recent history, without changing anything: failing, flaky or missing tests, TODO and FIXME notes, dead code, unclear errors. Add them to `docs/BUILD-PLAN.md` as one new phase of `not_started` QA, cleanup and test tasks, the riskiest first, with a revision saying why. Change no code, and stop for my review." + the schema.
  - **Create a build plan**: Start's Plan & delegate, word for word, as before. The `{goal}` placeholder is the `resume-ux` lane's.
- **Order:** an existing project gets Map this project, Import (when offered), Pick up where we left off, Plan the next milestone, Stabilize, then Create a build plan. A new folder gets Create a build plan first, then the rest. A folder not surveyed yet, or an older supervisor's, is ordered as new, which is what the empty state always showed.
- **The survey** (`FEATURE_PLAN_SURVEY = "plan_survey"`, appended last in `features()`): `plan_survey { path }` → `plan_survey { path, existing, history, files: [{ path, bytes, section? }], more?, kaava_plans? }`. It is answered off the server's thread by `plan_survey.rs`, which reads metadata and capped reads and writes nothing. The rules:
  - **Files** (names and sizes only, each a regular file): `docs/BUILD-PLAN.md`, `ROADMAP.md`, `docs/ROADMAP.md`, `TODO.md`, `PLAN.md`, `docs/plans/*.md` (the newest 12 by name, `more` past that), `CHANGELOG.md` (its size only; the preset asks for its latest entries), and `README.md` only when a level 1-3 heading outside a code fence names a roadmap ("roadmap", "todo", "to do", "to-do", "planned", "next steps", "future work"). That heading is sent as `section`.
  - **Reads:** a README's first 64 KiB, and the first 256 KiB of each of the newest 8 `docs/plans/*.md` files. A character cut by the cap is dropped. Nothing else is read.
  - **Kaava's format:** a `docs/plans/*.md` file is in it when `kaava_plans::parse` finds a task in it with an As built note. Task headings alone are any plan.
  - **History:** one `rev-parse --verify -q HEAD` through `git.rs` (`Call::Head`, already on S1's list), and none for a folder that is not there.
  - **Existing:** history, or a planning file, or at least 3 files beyond a skeleton, counted in the folder and one level down, with 512 entries looked at in all. The skeleton is names starting with `.`, `README*`, `LICENSE*`/`LICENCE*`, `CLAUDE.md` and `AGENTS.md`. Generated folders (`node_modules`, `target`, `dist`, `build`, `venv`, `__pycache__`, `out`) are neither counted nor entered.
  - **The bridge** refuses `plan_survey`: it is in the allow-list fixture as refused, its variant is in the every-variant tests (99), and `bridge_role.rs` has 23 taken and 76 refused. The relay doesn't forward the reply.
- **Desktop:** `plan.ts` parses the message (the main bundle). `state/plans.ts` keeps `surveys` and has `askSurvey`, which asks once per connection, only from a supervisor that lists the feature, only for a watched project, and again each time a board opens. `ui/PlanPresets.tsx` is its own lazy chunk, with its CSS `presets.css` through `adoptCss`. The presets show in four places:
  - **The Build Map's empty state:** every preset, each with its Mode and effort hint.
  - **Mission Control's dashed rows:** each row keeps its click, which opens the empty state, and gains its first preset beside it ("Map this project" or "Create a build plan").
  - **The empty project's screen** ("No session in … yet"), once the project is read without a plan, loaded lazily from `mount.tsx`. There is no tab to send to, so a preset also starts a plain Claude tab, as Start's "Start a new Claude tab for this" does (MC7), and the message is held for it.
  - **Start:** rows like the chips (without Create, which is Plan & delegate), before the chips for an existing project and after them for a new one. `Start.tsx` only maps `startRows()` with one separator. Its layout and the placeholder logic are the `resume-ux` lane's.
- **Tests:**
  - `plan_survey.rs`: 5 tests on synthetic folders. They cover the named files and their order, a folder named like a file, an empty folder, and a folder that is not there; the `docs/plans` cap at its boundary; Kaava's format (tasks alone, a fenced task, the 8-file and 256 KiB caps, a cut character); a README section (fenced, level 4, no space, indented, past 64 KiB); and existing (a skeleton, history, 2 files against 3, two levels down).
  - `tests/plan_survey.rs`: a scratch repository. History is read through `git.rs` from the folder and a subfolder, with `.git` and the files unchanged; a folder outside git has none; a folder that is not there asks git nothing (the spawn counter).
  - `tests/plan_presets.rs`: the example through the reader.
  - `plan_survey_contract.rs`: the shared fixture both ways, and bad messages refused.
  - Desktop: `plan.test.ts` (the fixture and bad envelopes), `state/playbooks.test.ts` (5) and `ui/PlanPresets.test.tsx` (7). `Start.test.tsx`'s list of rows now has the presets, and its new-tab test clicks the last row.
  - The UI tests failed first against the base `BuildMap.tsx`, `MissionControl.tsx` and `Start.tsx` (5 of 7), and the plan tests against the base `plan.ts`.
- **Mutants (36, all killed; four only after a test was fixed or added):**
  - The survey: existing at 3 files made exclusive; the skeleton counted; a planning file not making a project existing; Kaava's format from task headings alone; every `docs/plans` file read; a plan file read whole; a README read whole; the files past the cap not counted; `docs/plans` oldest first; a fenced README heading taken; the changelog not looked for; a folder counted as a file (killed once the test made a folder named `ROADMAP.md`); two levels down counted (killed once the test had three folders); git asked about a folder that is not there; history with no commit.
  - The bridge: the phone allowed to survey (the rule moved to Read).
  - The schema: the example without a task id, through the reader and through `checkPlan`; its state misspelt.
  - The presets: the order ignoring `existing`; a changelog alone imported; Kaava's `docs/plans` imported; the changelog named whole; the files past the cap not said; Map without the schema; a caret mark in a preset; Start showing Create beside Plan & delegate.
  - The UI: a preset sending on choosing; the empty screen starting no tab; Start ignoring the survey; the empty screen's presets shown with a plan; asked without the feature; never surveyed again when a board opens; a negative size taken; a survey kept for a folder no project watches (killed once a test was added); Kaava plans offered without `plan_source` (killed once a test was added).
- **K7:** main JS 181.13 → 181.36 KB gzip (+0.23: the message, the store's surveys, the lazy loader), against 190. Main CSS 45.77 KB, +0 (`presets.css` comes with the `PlanPresets` chunk; `k7.test.ts` checks it). `PlanPresets` is 0.95 KB gzip, and the `BuildMap` chunk is 8.63 KB against its 12 KB cap (the presets left it for their own chunk). `playbooks` is 2.34 KB and Start 0.57 KB (cap 3). `k7.test.ts` keeps `PlanPresets.tsx` and `playbooks.ts` out of the main bundle.

##### M2.9: The permission mode, shown
**Files:** `agents/claude/tail.rs` (the `permission-mode` record and `permissionMode`, appended to the prefilter), `session.rs` (`SessionInfo.permission_mode`), the To chip and the step's line.
**Built:** MC20. **Tests:** fixtures for each known value; an unknown one `other`; nothing typed (a source test: no Shift+Tab byte sequence anywhere in `compose.rs`). **Mutants:** a guessed mode; Shift+Tab sent. **0.5 h.**

**As built (M2.9, 2026-11-27, in lane M-C at the user's request; Q11's recommended answer):**
- **Where:** in the Spy's lead (`Lead.permission_mode`, `FEATURE_PERMISSION_MODE = "permission_mode"`), not `SessionInfo` as planned: a `SessionInfo` is sent only in session lists, so a mode changed with Shift+Tab would never reach a client; the Spy's lead goes at each change. Claude's names pass through (`default`, `acceptEdits`, `plan`, `auto`, `bypassPermissions`, `dontAsk`); any other is `other`.
- **Records:** a user record of the lead's own (not a sidechain's, not another conversation's) gives its `permissionMode` in the parse it already had; a `permission-mode` record (which holds none of the prefilter's needles) is read by `records::mode_record`, only when its first 100 bytes say so, outside the tail's parsed lines (`agents_record_compat`'s golden counts unchanged). The Spy keeps the last one named (forgotten at a restart) and a change is significant (sent at once), on both sides.
- **Desktop:** the composer's To chips ("· plan mode"; none for the default), with the title "Shift+Tab in its tab changes it; Kaava never does"; a Plan first message to a tab in auto, accept-edits, bypass or don't-ask mode says "S01 is in auto mode; Plan first only asks it to plan first."; the Build Map's owner evidence ("S02 Working · plan mode"). The words are in a small lazy chunk (`state/permissionMode.ts`).
- **Not built:** the step's line (M2.4's preview, lane M-B).
- **Tests:** `tests/permission_mode.rs` (the recorded sessions' last modes; each known mode and an unknown one through the tailer and the Spy; a sidechain's and another conversation's not taken; a read naming none keeps it; no Shift+Tab in any encoding in `compose.rs`, `session.rs`, the records, the Spy or the plan watch); `plan_m2_contract.rs` (the lead fixtures, an unknown word refused on the wire and `other` through `of`); spy_watch.rs's significance (+1); `spy.test.ts` (+3), `plan.test.ts` (the lead fixtures parse; a mode of the wrong kind refused), `ui/Composer.test.tsx` (+1).
- **Mutants (all killed):** a guessed mode (an unknown read as default); Shift+Tab sent (a constant in `compose.rs`); a sidechain's mode taken; another conversation's mode record taken; `permission-mode` records not read; a mode change not significant (both sides); the default mode shown; the Plan first note for any mode; a mode of the wrong kind taken by the desktop.

##### Team Builder and the Opus team preset

**Decided 2026-11-27 (the user): Team Builder and the Opus team preset.** The user's words, in substance: "Can we add a preset of Opus 5.5 (or latest Opus available) as lead agent at high reasoning or more, for planning and executive decisions and orchestration, plus all required subagents as the same Opus model but at a lower reasoning level? I'd also love a small little dashboard where I can basically get a lead agent to start and add subagents, label them myself under the lead, and then Claude would ask me what I want them to do, how many to send out at maximum and how many parallel threads can go if approved and no major interference expected with our protections. The user could instead pick any agent model/effort … and even make teams for specific tasks this way in a visual manner, and give them a team lead (planning lead, backend lead etc.), all with their own subagents, and maybe even allow some of the lower-level agents to use lower models. A full tiered system to make what we already have with clicks a more visual way, just for easiness. Obviously it can be described too."

This is M3.1's "teams" without Claude's agent teams: Kaava never turns that experimental feature on (the hard rules), so a team is tabs Kaava starts on clicks, and subagents the lead starts.

**What Claude Code's public docs say** (read 2026-11-27, public pages only):
- https://code.claude.com/docs/en/env-vars:
  - `CLAUDE_CODE_SUBAGENT_MODEL`: "the default model for subagents, agent team teammates, and workflow agents that aren't assigned a model another way". It takes an alias such as `haiku` or a full model name. "Two sources take precedence over it: a model Claude passes when it spawns the agent, and a `model` field in the agent's definition, including `inherit`"; `CLAUDE_CODE_SUBAGENT_MODEL_FORCE=1` reverses that. `inherit` is the same as unset. (Before v2.1.251 it overrode both.)
  - `CLAUDE_CODE_SUBAGENT_EFFORT`: "the default effort level for subagents and workflow agents: `low`, `medium`, `high`, `xhigh`, or `max`. It doesn't apply to forks, forked skills, or teammates." It needs v2.1.315 or later.
  - `CLAUDE_CODE_EFFORT_LEVEL`: `low` to `max`; it "takes precedence over `--effort`, `/effort`, and the `modelSettings` and `effortLevel` settings".
  - `CLAUDE_CODE_MAX_SUBAGENT_SPAWN_DEPTH` (default 3: a subagent may start its own, three layers deep) and `CLAUDE_CODE_MAX_CONCURRENT_SUBAGENTS` (default 20 at once per session). Kaava sets neither.
  - `CLAUDE_CODE_EXPERIMENTAL_AGENT_TEAMS=1` turns agent teams on: "experimental and disabled by default". Not used.
- https://code.claude.com/docs/en/sub-agents:
  - The front matter of `.claude/agents/*.md` takes `model` (`sonnet`, `opus`, `haiku`, `fable`, a full id such as `claude-opus-5-5`, or `inherit`) and `effort` (`low` to `max`, "overrides the session effort level, but not the `CLAUDE_CODE_EFFORT_LEVEL` environment variable").
  - The `--agents` launch flag takes the same fields as JSON, `model` and `effort` among them.
  - A subagent's model is the first of: the model Claude passes when it starts it (an alias), its definition's `model`, `CLAUDE_CODE_SUBAGENT_MODEL`, then the main conversation's model.
  - **A subagent's effort** ("When a subagent has no `effort` field or parameter") is the first of: **`CLAUDE_CODE_EFFORT_LEVEL`, if set**; the effort of the subagent that started it, or a level for the current turn only; **`CLAUDE_CODE_SUBAGENT_EFFORT`**; then the level picked in the session. And `CLAUDE_CODE_EFFORT_LEVEL` "takes precedence over both" a definition's `effort` and the effort Claude passes when it starts one.
- https://code.claude.com/docs/en/model-config: `opus` "uses the latest Opus model"; on the Anthropic API that is Opus 5.5 (since v2.1.280), and an earlier one on some other providers (Microsoft Foundry: Opus 4.6). `ANTHROPIC_DEFAULT_OPUS_MODEL` pins what `opus` means. Opus 5.5 takes `low`, `medium`, `high`, `xhigh` and `max`, and defaults to `medium`. A session's effort resolves `CLAUDE_CODE_EFFORT_LEVEL` first, then a level picked in the session (`/effort`), `--effort`, the settings, the model's default.
- https://code.claude.com/docs/en/agent-teams: as Part 1, §1.1 (experimental, off by default). Not used.

**What that changes in the request.** The lead's `CLAUDE_CODE_EFFORT_LEVEL=high` and its subagents' `CLAUDE_CODE_SUBAGENT_EFFORT=medium` can't both hold in one tab: the first outranks the second, so every subagent would run at high. So the shared merge pins a tab's own effort only when its subagents' effort is none or the same, and otherwise **takes `CLAUDE_CODE_EFFORT_LEVEL` out of that tab's environment** (a value from the user's environment, a profile or the project's fixed effort too, since any of them would do the same). The lead's own effort is then the user's to pick: `/effort high` typed in its tab (a session pick ranks below only the variable, and doesn't reach its subagents, whose `CLAUDE_CODE_SUBAGENT_EFFORT` ranks above it), or the project's adjustable Claude default through the existing approval (`low` to `xhigh`; a settings file doesn't take `max`). Without either, Opus 5.5 runs at its default, `medium`. The sheet says so beside the lead's effort, with a link to the project's picker. The preset stays as asked: the lead on Opus at high, its subagents on Opus at medium.

**As built (2026-11-27, lane `team-builder`):**
- **The shared merge, extended** (`profiles.rs`): `SUBAGENT_MODEL_VAR`, `SUBAGENT_EFFORT_VAR`, `TabModels { model, effort, subagent_model, subagent_effort }` with `effort_pinned()`, `tab_vars` → `TabVars { set, unset }`, and `merge_tab_vars`. `merge_model_effort` is now that merge with nothing taken out, so the project's setting and every caller before are unchanged. The order on a new tab stays: the user's environment, the profile, the project's setting, then the step's (now with its subagents').
- **The format** (`playbooks/format.rs`, one parser): a step to new tabs may name `subagent_model` (as `model`) and `subagent_effort`; `xhigh` is an effort everywhere (`Effort::Xhigh` on the wire, forward-compatible as before). A playbook may carry its `team` (`TeamSpec`), checked whole by `check_team`: labels 1 to 40 characters with no control character, 6 team leads, 3 of them in tabs of their own (the lead's tab and theirs within a run's 4 new tabs), 8 subagents a node, models as a step's, known efforts, a worktree only with a tab, `1 <= parallel <= total <= 99`. `parse_team` reads a `kaava-team` block (`schema: kaava.team/1`).
- **The runner:** a step's subagents' model and effort are kept (`StepRun`, `SpawnPlan`) and merged at its spawn (`ops::step_env`, `merge_tab_vars`); `run_plan`'s steps gain `subagent_model`, `subagent_effort` and **`env`**: for a step to new tabs, the four names as its tab will start with them over the project's setting (`ops::env_lines`, through the same merge), one taken out said as such. No new message for the run itself, and nothing in it types.
- **Describe's reader:** `describe::newest_block_of` and `last_block_of` take the fence (`kaava-team` beside `kaava-playbook`; a fence that goes on with more of a word is another language's). `ClientMsg::TeamReply { session_id, after }` → `ServerMsg::TeamReply { session_id, text?, at?, team?, line?, column?, message? }`, the team only once `parse_team` took it whole. The bridge refuses it (`bridge_allow.json`; the every-variant tests at **114**; `bridge_role.rs` 23 taken, 91 refused); the relay forwards none of it.
- **Saved teams:** the playbook storage as it is (no migration): Save writes the run's playbook with the `team` beside its steps, scoped to the project; `playbooks` lists it with its `team`; a saved team opens Team Builder from Start, Mission Control and Studio's Presets (`state/runs.ts` `openPreset`). Studio keeps `team`, `subagent_model` and `subagent_effort` through an edit, and its effort picker gains `xhigh`.
- **The sheet** (`ui/TeamBuilder.tsx` + `state/teams.ts`, one lazy chunk; `team.css?inline` and Studio's `studio.css?inline` through `adoptCss`, the latter now a small shared chunk): Team · Describe, the presets (**Opus lead + Opus team** and the project's saved teams), the tree (the lead, team leads one level in, subagents one more), each node's label, model (Opus, Sonnet, Haiku, Claude's default) and effort (`low` to `max`) and its subagents' model and effort, and for a team lead **Own tab** and **Own worktree**. **+ team lead** (on the lead's subagents' model and effort), **+ subagent**, ✕. Drag: a team lead onto another takes its place, a subagent onto any node goes last there. Keys: Alt+↑/↓ on a team lead reorders it; on a subagent, it moves among its siblings, and past the first or last into the node above or below. The limits (most agents in all, most at once) and "this PC runs N comfortably". The lead's instructions, shown under a fold. **Check** sends `run_check` with the team's playbook; **Launch** (only for the dry run shown, of this tree and goal) sends `run_start`, then the existing runner fills the lead's step: `run_spawn` (that click's), the sheet closes, and the composer holds the lead's instructions with the step's compose id. The user's Enter sends them. Each team lead's tab is the run strip's Send ▸, a click each, with its brief in the composer.
- **The interview prompt** (`teams.ts` `interview`): the team with every label, model and effort, which team leads have tabs (and worktrees) and which the lead starts as subagents, the limits, then "1. Ask me what each team should do, and how many subagents each should use, within those limits. 2. Then propose the plan … 3. Wait for my go-ahead before you delegate, start a subagent or edit anything." With team-lead tabs, it asks the lead to write each one's task as a message the user can send. A team lead's tab gets a short brief and is told to wait for its task.
- **The protection check, read-only** (`teams.ts` `check`):
  - **Shared tree** (the collision radar's rule: two agents editing one working tree at once): the lead's tab and every team lead's own tab without its own worktree start in the project's copy, so two or more are flagged, with **Own worktree for each** (`claude --worktree`, the runner's isolated step, Isolate's spawn path). After Check, the supervisor's own shared-copy warning (MC15) shows too, with "Give each its own copy" (`isolate_steps`).
  - **Load:** live Claude tabs (every project's: they share the PC) + the new tabs + the parallel limit, against "this PC runs N comfortably". N is the user's number, kept in this window's storage (a convenience), first guessed as half the logical processors, 2 to 16. Above it, the sheet says the sum: "4 live Claude tabs + 2 new + 3 agents at once = 9, above the 8 this PC runs comfortably." A warning, not a stop.
  - Only what the supervisor would refuse stops a launch: an empty label or name, or instructions over a step's 4 000 characters.
- **Where it opens:** Mission Control's row (**Team…**, beside Presets…), Start (**Opus lead + Opus team** and **Team Builder…**, under the built-in presets), Studio (**Team…** in its header, and the preset at the end of its Presets). One of Studio and Team Builder is open at a time. Main gains `runsLink.team`, the `TeamSpec` types and `LazyTeam`.
- **K7** (`pnpm k7`): main JS 184.03 → **184.15** KB gzip (+0.12; 190); main CSS 46.29 KB, +0; the `TeamBuilder` chunk **7.49 KB** gzip (its cap 10 KB in `k7.mjs`); Studio's CSS is now a shared `studio` chunk of 0.90 KB (Studio itself 6.58 KB). `k7.test.ts` holds `TeamBuilder.tsx` and `state/teams.ts` out of the main bundle.
- **Tests:**
  - Rust: `profiles.rs` (the pinned rule at its boundary: the same effort pinned, another taken out, from wherever it came); `format.rs` (+4: the subagent fields and `xhigh` for new tabs only; every team cap at its boundary and one past it; a `kaava-team` block whole or with its line; the desktop's preset fixture parsed whole); `ops.rs` (+1: the preview's `env` is the spawn's merge, over a project's fixed `max`); `describe.rs` (+1: a team block by its own fence only); `kaava-ipc/tests/team_contract.rs` (the new fixture `team_msgs.json` both ways; `xhigh`; old messages read as before), the bridge's every-variant tests; **`tests/team_e2e.rs`** with the fake Claude: the check and Launch start no tab and type nothing; each tab starts at its own `run_spawn`, exactly `claude` (or exactly `claude --worktree kaava-r01-team1`), with `ANTHROPIC_MODEL`, `CLAUDE_CODE_SUBAGENT_MODEL` and `CLAUDE_CODE_SUBAGENT_EFFORT` in its environment, `CLAUDE_CODE_EFFORT_LEVEL` unset where the efforts differ and set where they match; nothing typed until the composer's `compose`, then exactly the lead's text and no `/effort` or `/model`.
  - Desktop: `state/teams.test.ts` (13: the preset's defaults and the shared fixture; add, rename, remove, the caps; keyboard and drag moves, re-parenting; tabs and worktrees; the limits; the launch's steps; the interview's words; the shared-tree warning; the load at the cap and one past it; the 4 000-character boundary), `ui/TeamBuilder.test.tsx` (the sheet on the preset with its hint; one sheet at a time; the tree by clicks and keys; both warnings on the sheet; Check, then Launch only for the dry run shown, the composer filled and nothing sent; a stale check; Save; Describe through the composer, a refused block, a malformed team, the team loaded), `Start.test.tsx` (+1 and its list), `MissionControl.test.tsx` (its row's buttons), no timer in any.
- **Mutants, by hand** (no `cargo mutants`; 33 run, 33 killed; one survived at first, "another tab's team reply loaded", killed once the test fed session 3's reply first):
  - **The six asked for:** the subagent env dropped (the unit test, and the e2e for the effort); the effort default inverted (the preset's lead medium and subagents high; and the pinned rule negated, caught by the e2e); a launch without a click (Check starting the run, and a dry run starting itself); the shared-tree warning skipped (the model's test and the sheet's); the parallel cap ignored, and inclusive at its boundary; an argument added to `claude` (`--model` pushed at the spawn, caught by the e2e's argv).
  - **Rust:** `CLAUDE_CODE_EFFORT_LEVEL` not taken out; the preview's `env` not the merge's; the step's subagents not given at the spawn; `xhigh` not taken; subagent fields taken for a running tab; parallel above total taken; four team tabs taken; a worktree without a tab taken; a saved team not checked; the team block read by the playbook's fence; a longer fence word taken.
  - **Desktop:** the interview without the limits; the interview not asking first; a worktree kept without its tab; a fourth team tab allowed; the keyboard re-parent dropped; Launch on before Check; a stale check kept; another tab's team reply loaded; a malformed team reply taken; the sheet left open at launch.
- **Not built:** per-subagent models (the question below; built 2026-11-28, below); a team lead's tab told its task by the lead directly (the user relays it, as MC6; Claude's cross-session messaging would be M3.4's relay); `CLAUDE_CODE_MAX_CONCURRENT_SUBAGENTS` as a hard cap per tab (documented, env only, but a per-tab cap is not the team's; a question for later); the team on the phone.

**Question for the user (deferred): one model and effort per subagent.** Today a team's subagents share one model and effort, set through `CLAUDE_CODE_SUBAGENT_MODEL` and `CLAUDE_CODE_SUBAGENT_EFFORT` in that team's tab. Claude Code can give each subagent its own model and effort in only two documented ways, and each crosses one of your rules:
1. **A subagent definition file** (`.claude/agents/<name>.md` in the project, with `model:` and `effort:`), written by Kaava only after you approve the exact file, as the project's `settings.local.json` key is now. It would be a second exception to "Kaava never writes Claude's config", it lands in the project's folder (git sees it unless ignored), and Claude would use it in every session there, not only Kaava's.
2. **The `--agents` launch argument** (the same definitions as JSON, for that one session only), added to the team's tabs. It leaves no file, but it is an argument Kaava adds to `claude`, a second exception beside `--worktree` and Resume.

Which would you prefer, if either? Until you answer, neither is built. **Answered 2026-11-28: option 1** (below).

**Decided 2026-11-28 (the user): per-individual-subagent models and effort, through approved subagent files (option 1).** Kaava may write subagent definition files into the project's `.claude/agents/kaava/` folder, only after the user approves the exact file contents (the full diff per file, one Approve), kept out of git, and Undo restores the previous files. No `--agents` flag: `claude` still starts exactly as typed. It is optional and guided: a team that doesn't opt in keeps the environment-only behaviour above. Because `CLAUDE_CODE_EFFORT_LEVEL` beats every subagent's own `effort`, a team with agent files never sets it: the lead's effort goes into the project's `effortLevel` in `.claude/settings.local.json` (the already-approved write), on the same Approve.

**What Claude Code's docs say about the files** (https://code.claude.com/docs/en/sub-agents, read 2026-11-28): Markdown with YAML front matter between `---` lines (the first line must be `---`); the body is the agent's system prompt. `name` (at most 256 characters, no `:`, not starting with `-`) and `description` are required; the project's `.claude/agents/` is scanned recursively and an agent is known by its `name` only (two files with one name: one loads); unknown fields are ignored; field names are camelCase. Fields used here: `model` (`sonnet`, `opus`, `haiku`, `fable`, `inherit` or a full id), `effort` (`low` to `max`), `color` (`red`, `blue`, `green`, `yellow`, `purple`, `orange`, `pink`, `cyan`), `isolation: worktree`. A subagent's model: the one Claude passes when it starts it, then its definition's `model`, then `CLAUDE_CODE_SUBAGENT_MODEL`, then the parent's. Its effort: `CLAUDE_CODE_EFFORT_LEVEL` above everything; else its definition's `effort` (or the one passed); else the spawner's, then `CLAUDE_CODE_SUBAGENT_EFFORT`. Claude Code watches `.claude/agents/` and picks up a change within seconds, no restart. **To confirm against the docs** (they came from a summary): nesting up to 3 layers (`CLAUDE_CODE_MAX_SUBAGENT_SPAWN_DEPTH`) and 20 at once (`CLAUDE_CODE_MAX_CONCURRENT_SUBAGENTS`); Kaava sets neither (not wired to the team's limits or tiers).

**The design.**
- **One file per node Claude starts as a subagent:** every subagent (the lead's and each team lead's), and each team lead without a tab of its own; the lead and a team lead in its own tab are sessions, not subagents, and get none. The file is `kaava-<slug>.md`, its `name` the same (`kaava-` + the label in `a-z 0-9 -`, at most 40, `kaava-agent` for a label with no such character, `-2`, `-3`… for a name taken earlier in the team). Front matter: Kaava's marker line (a YAML comment), `name`, `description` (from the label, the parent and the team's name: "API: a subagent of Backend lead in the Kaava team "Shop". Use it for the API part of Backend lead's work."), `model`, `effort`, `color` (one per team: the lead's subagents blue, then green, purple…), and `isolation: worktree` when the protection check found a shared working tree. Every string from the user is a double-quoted YAML scalar with every control character escaped, so a colon, a quote or a newline in a label is text. The body: its role, its parent, a team lead's own subagents by name, the team's limits. The folder's own `.gitignore` (`*`, itself included) keeps all of it out of git, so nothing outside the folder is touched for that (no change to the repository's `.gitignore`).
- **A model and effort per subagent:** `TeamNode.picks`, by index beside `subagents` (shorter, or a field absent: the node's `subagent_model` and `subagent_effort`), moved with its subagent by Alt+↑/↓, a drag and a removal. `TeamSpec.agent_files` says the team opted in; each of its steps then carries `agent_files`, and its tabs start with `CLAUDE_CODE_EFFORT_LEVEL` taken out (`profiles::TabModels::agent_files`: never pinned), the preview's `env` saying so. `CLAUDE_CODE_SUBAGENT_MODEL` and `CLAUDE_CODE_SUBAGENT_EFFORT` stay, for a subagent the lead starts without a file.
- **Kaava's files only:** a file there is Kaava's only when its bytes hash to the last write Kaava recorded for its name **and** it has the marker line. Anything else at a name the team would write or remove refuses the whole preview (`foreign`; `edited` when Kaava wrote it and it changed since); a file of another name in the folder is left alone; a subagent `name` another file in `.claude/agents/` already has refuses it (`name_taken`). Never through a link, never in Claude's own folder, a committed file refused (`committed`).
- **Approval:** `agent_files_preview { project, team, isolate? }` → `agent_files_preview { preview: { token, folder, files: [{ file, agent, action, text, diff }], unchanged, setting?, setting_note?, git, expires_at } }`, the settings change previewed through `project_model::preview` (its own token, held with this one). `agent_files_write { token, files: [{ file, text }] }`: the token's plan is taken (once, within 5 minutes), the texts sent must be exactly the plan's (`mismatch` otherwise, nothing written), then `write_files_approved` checks every file is byte for byte as shown and writes each through a temporary file and a rename (a failure puts the ones already changed back); the write is recorded; then the lead's `effortLevel` through `project_model::write` with the held token. `max` is no settings level: the note says to type `/effort max` in the lead's tab.
- **Undo:** `agent_files_preview { project, undo: <id> }` for the project's last write (not an undo): every file back to exactly its bytes from before, removed where that write made it, refused if any changed since; written on Approve as any. ~~The lead's `effortLevel` has its own Undo in the project's Model and effort.~~ **Changed 2026-11-28 (the user asked for one-click Undo):** the same Undo also puts the lead's `effortLevel` back to its value before that same Approve (absent stays absent: the key removed, the file deleted if that Approve made it and nothing else is in it), in the same preview (`setting`, the undo of that Approve's settings write) and the same Approve, all or nothing — see "Undo covers the lead's effort" below.
- **Undo covers the lead's effort (2026-11-28, lane `agent-files-undo-effort`):**
  - **The link:** migration **0019** adds `agent_file_writes.setting_write`, the `claude_setting_writes` row the same Approve wrote. An Approve that changes only the lead's effort (every file already as wanted) is recorded too, with no files, so its Undo is that effort's.
  - **By value, not by bytes:** `project_model::restore_preview` puts `effortLevel` back while the key still holds exactly what that Approve wrote (the file's other keys may have changed since; they are kept). The key holding another value now refuses the **whole** undo, with the values in words ("the project's effortLevel is medium now, not high as that Approve left it, so Kaava can't put it back to low"), and nothing changes. The key already back to its value from before (undone from Model and effort, or by hand) leaves the undo to the files, with a note.
  - **All or nothing:** `write_files_approved` takes the rest of the Approve as a closure, run once every file is as shown; it is the held settings token's `project_model::write`. If that refuses (the settings file changed between preview and Approve), every file goes back as it was and the whole Approve is refused (`stale`). No new write call site: the S5s allow-list and `parity_claude.rs`'s counts are unchanged. The forward Approve gets the same rule: a refused settings write now puts the files back too (it used to leave them and say "effortLevel wasn't changed").
  - **The two undo records, and why they don't fight:** the settings write that puts `effortLevel` back is recorded as the undo of the Approve's settings write (`undoes`), and an undo is never undone, so afterwards the Model and effort dialog offers no Undo for that file (it can't flip `effortLevel` back to the team's value), and an undo of the Approve's own settings write is refused there (not the last write). A later change in the dialog is undoable there as usual. The other way round: undoing the effort from the dialog first leaves the agent files' Undo to the files.
  - **Stop using them** keeps the files, and while `effortLevel` still holds the lead's effort from the newest Approve that set it (`ServerMsg::AgentFiles.effort_back`) it offers **Put effortLevel back…**: `agent_files_preview { project, undo, effort_only: true }`, a preview of only that line, one Approve. The files' record, and so their Undo, stay as they are.
  - **Tests:** the files and the effort back in one Approve, the settings file byte for byte as before, and the dialog then offering no Undo and refusing one of the Approve's write; absent stays absent (the file Approve made deleted); another value refuses the whole undo at the preview, and a change between preview and Approve refuses it at Approve with every file back as it was and the record kept; the effort put back first (Stop using them, or the dialog's Undo) leaves the undo to the files with a note; `write_files_approved` puts every file back (and the folder it made) when the rest of the Approve fails, and runs it when no file changes; the record's `setting_of` and `last_setting`; the fixtures (`agent_files_undo_preview`, `agent_files_effort_back`, `effort_back`). Desktop: Undo's preview shows the settings line ("back as it was") with the files, and Approve sends exactly the token and the texts shown; Stop using them offers the put-back and sends exactly `effort_only`. AgentFiles chunk 1.81 → **1.99 KB** of 5.
- **The guided flow** (Team Builder's **Per-agent models…**, shown when the supervisor lists `agent_files`): what this does and which files first; **Use per-agent models** turns on a model and effort picker per subagent in the tree (nothing sent); **Preview files** shows every file's lines and the settings change; **Approve** sends back exactly what was shown; then Kaava's files there, the settings outcome, **Undo last change…**, and **Stop using them** (the files stay until Undo or removal). The lead's instructions say each subagent has its own definition, named `kaava-<its label>`, to start by that name.

**As built (2026-11-28, lane `agent-files`):**
- **Wire** (`kaava_ipc::agent_files`, `FEATURE_AGENT_FILES = "agent_files"`, listed only with the state database): `ClientMsg::AgentFiles { project }`, `AgentFilesPreview { project, team?, isolate, undo? }`, `AgentFilesWrite { token, files }`; `ServerMsg::AgentFiles { project, files, writes, setting? }`, `AgentFilesPreview { preview }`, `AgentFilesRefused { reason, message }` (reasons forward-compatible). `TeamNode.picks` (`SubagentPick { model?, effort? }`), `TeamSpec.agent_files`, `PlaybookStep.agent_files`: optional, absent when empty. The bridge refuses all three client messages (an approval is the user's, at the PC; the every-variant tests at **116–118**, 119 in all; `bridge_role.rs` 26 taken, 93 refused); the relay forwards none of the replies. Fixture `fixtures/agent_files_msgs.json` (both ways), `team_msgs.json` with a pick and `agent_files`.
- **Supervisor:** `agents/claude/agent_files.rs` (pure render, `plan`, `plan_undo`, and `write_files_approved`, the only write: S5s's allow-list names it by its path, so a function of that name elsewhere is no exception); `agent_files.rs` (the preview's token, the text check, the record, the settings write; writes nothing itself, in S5s's scanned list with `state/agent_files.rs`); migration **0018** (`agent_file_writes`, `agent_file_entries`: each file's bytes before and SHA-256 after, plain); `format.rs` checks `picks` (no more than the subagents, models and efforts as a step's) and `agent_files` (new tabs only); `profiles::TabModels::agent_files`; `ops::step_env`, `StepRun` and `SpawnPlan` carry it. `parity_claude.rs`: `write_files_approved` is called from `agent_files::write` only, after the token and the texts are checked; `project_model::write` gains that one caller; no `--agents` anywhere.
- **Desktop:** `ui/AgentFiles.tsx`, a lazy chunk of its own (**1.81 KB** gzip, its cap 5 KB in `k7.mjs`, CSS `agentFiles.css?inline`), loaded from Team Builder by a click; the per-subagent pickers and the lead's effortLevel note in `TeamBuilder.tsx` (the chunk 7.57 → **8.29 KB** of 10); `state/teams.ts` `setPick`, `pickOf`, picks kept through every move; `runsLink.filesOn` and `runsLink.files` in main (main JS **184.24 KB** of 190); the `runs` chunk hands the three replies to the flow.
- **Tests:** Rust: the YAML scalar round trip (colons, quotes, newlines, `---` in a label, YAML's own line breaks), the front matter's shape whatever a label says; the slug and name rules and their uniqueness; one file per subagent node with its pick, its team's colour, `isolation` only when asked; nothing written until approved, then exactly the bytes; a foreign file (even one with the marker), an edited one, never overwritten or removed; a file changed between preview and Approve refused; Kaava's own replaced, and those the team lost removed; a name another file has refused; Undo exactly back, refused after a one-byte change, the folder gone when emptied; Claude's folder, a junction and a name outside the folder refused; the coordinator: no write without the token, once, before it expires, and only of exactly the texts shown (one character, a file left out, one twice: `mismatch`), the lead's `effortLevel` written with it, `max` noted, Undo restoring the first write's files; the record (known hashes per file and project, only the last write undoable); `TabModels` and `env_lines` with agent files (no `CLAUDE_CODE_EFFORT_LEVEL`, even over a project's `max`); `check_team`'s picks; the contract fixtures. Desktop: `state/teams.picks.test.ts` (picks through Alt+↑/↓, a drag, a removal; `agent_files` on every step and the lead's words), `ui/AgentFiles.test.tsx` (offered only with the feature; the explanation first and nothing written on opting in; Preview's request; every line shown; Approve sends exactly the preview's token and texts; the state after a write, Undo's request, a refusal shown).
- ~~**Open:** whether Claude Code reads `.claude/agents/kaava/` from a team lead's own worktree (a gitignored folder isn't in a new worktree: such a tab may not see the files; to check by hand); whether Claude Code honours a `.gitignore` when it scans `.claude/agents/` (it reads `settings.local.json`, which is usually ignored, so likely not; to check by hand, with no real Claude run in this lane); the nesting depth and concurrency limits above, to confirm.~~
- **Answered by a real Claude run (2026-11-28,** Claude Code 2.1.330, `claude -p --model haiku --setting-sources project,local --no-session-persistence --strict-mcp-config`, in a scratch repo with two Kaava-format files in `.claude/agents/kaava/`, the folder's own `.gitignore` being `*`):
  - **Gitignored files load.** From the repo root Claude listed `kaava-heron, kaava-otter`.
  - **A worktree under `.claude/worktrees/` sees the main checkout's folder.** From a linked worktree at `.claude/worktrees/lead` (where `claude --worktree` puts them; the `kaava` folder is absent in that worktree, being gitignored) Claude listed `kaava-heron, kaava-otter` too.
  - **The file's model is used.** A real delegation from a Sonnet lead in that worktree to `kaava-heron` (its file `model: "haiku"`) ran on `claude-haiku-5-5` (`resolvedModel` in the Agent tool's result); the lead ran on `claude-sonnet-5-5`. Kaava's quoted YAML scalars, escaped quotes included, parsed fine.
- **Still open (not verified):** whether the file's `effort` is applied (nothing in the output shows it); whether a file changed mid-session is picked up without a restart (hot reload); a worktree outside the repo's folder (Kaava's own isolation puts them under `.claude/worktrees/`, which works); the nesting depth and concurrency limits above. The hands-on item is in `docs/hands-on/features-2026-11-28.md`, "Per-agent models".

##### M2.10: Gates, docs and the hands-on round
C11–C20 with M2.0's harness; DESIGN §5 and §7d updated with MC11–MC20 (after the user's answers); `docs/ROADMAP.md`; As built notes.
**Hands-on (H-M2,** real Claude, the user's account, about 10 prompts in the excluded test folders; the plugin's side cost stated first):
1. Run **Build a feature** on a small repo: step 1 from Run plan and Enter only; step 2 turns Ready only once the lead's turn and its subagents have ended.
2. A turn that ends on a question: the strip says to read it first.
3. Approve the lead's review: step 3's new tab starts plain, and the text goes in once it's ready.
4. Two parallel steps in one shared copy: the warning, then Isolate both steps: two `claude --worktree` tabs, "own copy" on each.
5. A collision mid-run, Isolate from the banner, then the retarget question.
6. Hold a tab: its step can't be sent until Release.
7. Scrub the Build Map's timeline back to an older version, and Live.

**1.25 h** (+ about 1 h of measuring wall clock).

**M2 total: ≈ 12.5 agent hours** (the scope said 8.5: it grows by the fake Claude's transcript, the isolation step and its retarget, and the shown permission mode; M2.7's Shift+Tab hour is dropped).

#### M2 order, lanes and checkpoints

| Lane | Tasks | Agent hours | Starts |
|---|---|---|---|
| **M-A** (the runner, supervisor) | M2.0 → M2.1 → M2.2 → M2.3 | 4.75 | now: the pure cores; M2.2's condition set is a table that H-M1 may change |
| **M-B** (the UI) | M2.4 → M2.5, then M2.9 | 3.25 | after M2.1, on M2.2's fixtures; M2.4's place and words after H-M1 |
| **M-C** (the Build Map) | M2.8 → M2.7 → M2.6 | 3.25 | now; only M2.7's stale minutes wait for H-M1 |
| last | M2.10 | 1.25 | all |

- With three agents, about **5 agent hours** elapsed before M2.10.
- **Merge friction:** `messages.rs` and its fixtures; one migration, numbered at merge; `seal.rs`'s `Kind` gains one value; `tail.rs`'s prefilter (append only); `session.rs`'s `isolate` with the radar's lane (M2.3 only refactors it, its tests unchanged).
- **Human checkpoints:**
  - **H-M1** (M1.8), before M2.4's UI and the built-ins are final. Its findings fill every **[H-M1]** point.
  - **H-Q2:** the M2 questions below.
  - **H-M2:** the hands-on round at M2.10.
  - Measuring windows: M2.0 and M2.10 need a quiet PC (about 1 h each), serialized with the other plans' measuring.
  - **H-X1** stays optional: Isolate's upper rungs, if recorded, apply to isolated steps without changes here.

#### M2 risks

1. **A step's text answers the agent's question.** A turn that ends on "Shall I go on?" makes the next step read as the answer. *Mitigation:* every step is a click; the strip says the turn ended and offers Open; the step's text is visible and editable in the composer.
2. **"Finished" is wrong:** background subagents still running, or a lead that ends its turn saying it will continue. *Mitigation:* the children clause; the evidence shown on every Ready; Send anyway and waiting are both the user's.
3. **Playbooks grow into an orchestrator.** *Mitigation:* no step without a click, 6 steps, no retry, no branching, no triggers; MC9.
4. **Isolated steps multiply worktrees** (a full checkout each, dependencies installed again). *Mitigation:* at most 4 new tabs a run; the preview says how many it starts and that each is a full checkout; Kaava never removes a worktree (N9, N10), and binders list them.
5. **Isolated workers can't update the lead's plan:** their copy of `docs/BUILD-PLAN.md` is in their own worktree. *Mitigation:* the Build Map reads the primary root only and says so; the owner tab's state is the evidence; plan-task fan-out waits for H-M1.
6. **Quota burn** from parallel Opus sessions. *Mitigation:* the preview's quota line and new-tab count; effort hints; QF6 and QF7 unchanged.
7. **Git history on a huge repository.** *Mitigation:* 50 commits, read when the strip opens only, at idle priority, cached; C17.
8. **Saved playbooks hold the user's words in plain text.** *Mitigation:* question 8; Delete in Customize; runs sealed.
9. **Claude Code's behaviour changes** (turn ends, queued input, the transcript's mode records). *Mitigation:* receipts and evidence make a failure visible; fixtures pinned to a version.
10. **The main bundle** is at 179.95 of 190 KB. *Mitigation:* everything new is lazy; C20.

#### What H-M1 must tell us

| H-M1 finding | What it decides |
|---|---|
| Do sends to one and to several tabs reach Delivered and Started with real Claude, and how often is a message "not seen"? | whether MC12's "finished" can rest on the Started receipt |
| Does a lead's turn end while its background subagents still run, and does the rail show them until they end? | MC12's children clause, and whether it is enough |
| How often does a turn end on a question? | MC12's note; question 1 |
| Does "Build a feature" make the lead write `docs/BUILD-PLAN.md` and keep it current, in the schema? | the `tasks:` condition; the built-ins; question 7's fan-out |
| Did the stale mark ("Working? · idle since") fire when it should, at 10 minutes? | M2.7's stale minutes; question 16 |
| Do the Mode templates' words work (does "Plan first" make the lead wait)? | the built-ins' texts; question 6 |
| Is the receipt row under the field the right place (M1's question 14)? | the run strip's place; question 12 |
| Did any typed message land in a dialog or a draft (risk 1 of M1)? | whether Send anyway stays offered on a step |

### Phase M3: teams and the wider view (scope)

| Step | What | Agent hours |
|---|---|---|
| M3.1 | Agent teams, when the user runs them: teammates as recipients "via the lead" (MC6); the team's task list as a second Build Map source, shown with its own label and "can lag" | 1.5 (after the Spy plan's Task 7) |
| M3.2 | Team controls: **Interrupt** (Esc to one agent or a chosen set, confirmed), **Stop** (closes the tab, as the user's own kill). No "Pause": Claude has none, and Esc is an interrupt, not a pause | 0.75 |
| M3.3 | Mission Control across projects: one board of every project's current phase, attention first | 1 |
| M3.4 | Relay through Claude's cross-session messaging: "Ask S01 to tell @api-worker …" as a Mode, for sessions Kaava didn't start | 0.5 |
| | **M3 total** | **≈ 3.75** |

**As built, M3.2 (2026-11-27, branch `robust-m3`): team controls.** A running team is a project's active run: the live Claude tabs its steps went to (`state/teamControls.ts` `members`, once each, in chip order). No new message, so the bridge's lists are unchanged (114 variants, 25 taken, 89 refused).
- **Where:** Mission Control's row of a project with a run (after its run line), and **Team Builder's running view**: a "Running: <run>" line at the top of the sheet while its project has a run. Both use `ui/TeamControls.tsx`, a shared lazy chunk of 1.01 KB gzip.
- **Two taps, naming who:** **Interrupt…** and **Stop…** open a confirmation that names each member as a checkbox (all ticked: one agent or a chosen set). The second tap says who it reaches ("Interrupt S03", "Stop S02 and S03") and does it. Cancel does nothing.
- **Interrupt** is offered only while a member works, and to a supervisor that lists `interrupt`. It reaches only Working tabs (an idle one is shown "(not working)" and can't be ticked) and sends `interrupt` (Esc, one byte) per tab, the radar's message through the send primitive's own rule: the supervisor still refuses one that isn't Working. `Actions.interruptMany` (main.ts) asks no further question: the two taps were the confirmation.
- **Stop** closes each tab through `Actions.close`, the user's own close (`kill` for a live one).
- **No Pause:** Claude has none.
- **Tests:** `state/teamControls.test.ts` (3: the members, ended, shell and other tabs left out; whom each reaches, at one and none; the names), `ui/MissionControl.test.tsx` (+4: offered on a run's row only, Interrupt only while one works; the first tap sends nothing, the second exactly the chosen Working one, Cancel nothing, a member that stopped working not offered; Stop closes the chosen, never `kill` or `interrupt` from the chrome; no Interrupt without the feature), `ui/TeamBuilder.test.tsx` (+1: the running view and both controls), `teamControls.main.test.ts` (3, the real main.ts: nothing on the first tap, then exactly `interrupt 3`; Stop's `kill 2`, `kill 3`; no `interrupt` without the feature).

**As built, M3.3 (2026-11-27, branch `robust-m3`): Mission Control across projects.** Kaava is one window per instance (the single-instance plugin), so "every window's projects" are every project Kaava has open or has opened: the shown ones, then the recent folders (`kaava.projects.recent`, kept in storage that every window of the app shares), each once.
- **One board,** Mission Control's sheet as before, in the `BuildMap` chunk (**9.46 KB** gzip of 12, +0.41). Each row shows its chip, now with **the current phase's name** (`.mc-phase`), its attention and its tabs.
- **Attention first:** the order is the tabs' state as before, or the current phase's own marks when they ask more: a task that `needs_you` (Needs you) or `failed` (Failed), counted as "1 task needs you". So a project with no tab open still sorts by what its lead marked. Ties keep the sidebar's order, the recent projects after it.
- **No idle cost:** the recent folders' plans are watched (`Plans.wide`) only while the sheet is open, and let go when it closes.
- **A recent project's row** opens it as the path box does (`openFolder`), then its Build Map. A recent folder read without a plan is counted, not offered.
- **Tests:** `ui/MissionControl.test.tsx` (+2: the recent projects listed once each, watched on open and let go on close; the order by the current phase's marks; the phase's name; the count; a recent row's click; a shown row's opens no folder).
- **K7:** main JS 184.15 → **184.19** KB gzip (+0.04: `interruptMany` and `Plans.wide`); main CSS +0; TeamBuilder 7.57 KB (+0.08). `k7.test.ts` holds `TeamControls.tsx` and `state/teamControls.ts` out of the main bundle.
- **Mutants, by hand** (25 run, 25 killed):
  - **M3.2:** main's `interruptMany` sending nothing, or asking the radar's question; the first tap doing it (Interrupt and Stop); Stop killing instead of closing; the choice ignored; Interrupt without the feature, or with none working; who not named; Interrupt reaching idle tabs; ended or other tabs in the team; no controls on the row; no running view.
  - **M3.3:** the recent folders left out, or not deduped; never watched; kept watched after close; `wide` ignored by the plans; the plan's attention ignored, or taken from the whole plan; no phase name; a recent row opening no folder; a shown row opening one; the attention order ignored.
- **Not built:** projects of another Kaava install, or ones it never opened. The team's members by their labels (the run's steps name only `lead` and the team step ids).

**As built, M3.1 (2026-11-28): agent teams, when the user runs them.** Built before the Spy plan's Task 7 and its recording (H2), against an **assumed** file format, so the conservative reading throughout (each marked *[conservative]*). Kaava never turns agent teams on (the Chief of Staff plan, decision 10), never writes their files, and never types to a teammate.
- **The reader** (`agents/claude/teams.rs`), read-only from Claude's folder (`claude_dir(None)`, the supervisor's own; *[conservative]* a tab's own `CLAUDE_CONFIG_DIR` is not followed): a team is **live** while `teams/<team>/config.json` exists (Claude deletes it when the session ends), *[conservative]* so a finished team's persisted `tasks/<team>/` is not shown. Its teammates are the config's `members` but `team-lead`; its tasks are `tasks/<team>/*.json` (`id`, `subject`, `status` pending · in_progress · completed, else **unknown**, never guessed; `owner`; `blockedBy`), in id order; dot files (`.lock`, `.highwatermark`) are no tasks. Unknown fields are ignored; a file that isn't JSON, can't be read or is over 256 KB is **named** (`tasks/<team>/4.json can't be read: not JSON: line 2, column 0`; a name under Claude's folder, never a full path); a task with no id is dropped and counted. Caps: 8 teams (newest config first), 200 tasks, 32 members, 8 bad files.
- **Its lead:** the Kaava tab whose linked conversation is the config's `leadSessionId`, or whose team is named `session-<first 8 of its conversation id>` (the Spy plan's reading of the docs). A team led by no Kaava tab is sent with no tab and shown nowhere *[conservative]*.
- **The fixture** `tests/fixtures/agent-teams-assumed/` (its README: **assumed, to confirm by recording**; every file carries `"_fixture": "assumed, to confirm by recording"`).
- **The watch** (`TeamsHub`): only while a client watches. **Present-only:** with Claude's `teams` folder missing, `watch_agent_teams` is answered with no teams and nothing starts (no thread, no watch); each later watch looks again. Otherwise `repo::fs_watch` watches, **each non-recursive**: `teams\` and `tasks\` (folders only), each live team's `teams\<team>\` (only `config.json` wakes) and `tasks\<team>\` (only `.json` names wake). A change arms one read 250 ms later on the hub's thread, which otherwise waits with no deadline: **0 idle wakeups**. The whole list is sent only when it changed. The last watcher gone (or its connection), every watch stops and the thread ends.
- **Protocol** (additive, `welcome.features` `agent_teams`): `watch_agent_teams`, `unwatch_agent_teams`; `agent_teams { teams: [{ name, session_id?, members, tasks, dropped, bad, read_at }] }` (`fixtures/agent_teams_msgs.json`, both ways). **The phone bridge refuses both** (130 variants: 26 taken, 104 refused) and the relay forwards no `agent_teams`.
- **The Build Map's second source** (`ui/TeamTasks.tsx`, its own lazy chunk, loaded by the `BuildMap` chunk only while the supervisor lists `agent_teams`): above the plan's board, apart from it, one line per team led by a tab of this project: "Agent team tasks · kaava-demo · led by ③ S03 · read-only · **can lag** · 1 of 4 completed · 1 in progress · 1 pending · 1 unknown · seen 14:02 · teammates via the lead: @researcher, @api-worker" (its title: "…not yet confirmed by a recording"), then the tasks (`#2 Build the offline API · In progress · @api-worker · after 1`) and the bad files. Counts only, no percentage. *[conservative]* It is not merged into the plan's columns and drives no chip, run condition or Mission Control attention.
- **Teammates via the lead (MC6)** in the composer's To picker: while the picker is open (the only time it watches), each teammate of a team led by one of the project's tabs is a row "@api-worker · via S01". A pick puts **the lead alone** in To and `Message @api-worker: ` before the words (another teammate's prefix replaced, the words kept; Relay's template given back first). Nothing is sent but by the user's Enter; a teammate is never a recipient.
- **Watched** from `state/agentTeams.ts` (`useTeams`): once per view, counted (the first watch sends, the last close unwatches), again at each welcome and when a Claude tab links (its team's lead may be it).
- **Tests:** `agents::claude::teams` (5: the assumed fixture read defensively; odd values; the lead by conversation or name; nothing runs without the folder, and only live teams; a change seen, nothing read while idle, a lock file, a mailbox write and a write under a subfolder wake nothing, the config's removal ends the team, unwatch stops every watch and the thread, and no file written), `kaava-ipc/tests/agent_teams_contract.rs`, `bridge_contract.rs` (+2 variants), `ui/TeamTasks.test.tsx` (4), `ui/ComposerTeams.test.tsx` (2 of 4).
- **Open, after the recording (H-M3.1):** the real JSON of both files and whether the lead is named in `leadSessionId`; whether Claude writes a task in place or by rename (either wakes the `.json` watch); split-pane teammates "in another terminal"; teammates as `Child { kind: teammate }` in the rail (the Spy plan's Task 7).

**As built, M3.4 (2026-11-28): Relay.** A fifth Mode in the composer, **Relay**, for a session Kaava didn't start: its template is `Use cross-session messaging to tell @‹session name›: ` around the user's words, the session name selected when Relay is picked so typing replaces it, and Send refused until it is ("Replace ‹session name› with your words first", the Start chips' placeholder rule). It goes to **one** tab ("A relay goes through one tab" with more); that tab's Claude delivers it with its own cross-session messaging. The note under the field: "For a session Kaava didn't start: this tab passes it on with Claude's cross-session messaging (Claude Code 2.1.234 or later). Kaava only types to this tab." Kaava never writes a session's inbox pipe. No protocol change (the text is the user's, sent by `compose`). A Start chip is never Relay (`Playbook.mode` excludes it).
- *[conservative]* No list of other sessions' names: finding them would mean running `claude agents --json` (a `claude` Kaava wasn't asked to start). The user types the name.
- **Tests:** `ui/ComposerTeams.test.tsx` (2: the template, the refusals, exactly the field to one tab; the selection, and Ask giving the words back).
- **K7 (M3.1 and M3.4), after merging main `16385e9`:** main JS **186.59** of 190 KB gzip (this lane about +0.2: `agentTeams.ts`, the link and its signal, and main.ts's three lines); main CSS 46.29, +0; `TeamTasks` 0.77 KB and `agentTeams` 0.97 KB, new chunks; `Composer` 2.92 → 3.30, `composeLogic` 1.53 → 1.73, `BuildMap` 10.01 → 10.12 of 12; TeamBuilder 9.72 of 10, unchanged. `k7.test.ts` holds `TeamTasks.tsx` and `state/agentTeams.ts` out of the main bundle.
- **Mutants, by hand (24 run, 23 killed, 1 equivalent):**
  - **Supervisor (12):** the lead listed as a teammate; the lead's conversation ignored; a lock file waking a read; a team without its config listed; the thread started with no folder; a poll while idle; watches kept after the last unwatch; recursive watches (killed by the mailbox and subfolder writes); a bad config not named (survived at first: killed by a new case); a bad task file not named; in progress read as pending; a read that found nothing new sent (survived at first: killed by `an_unchanged_read_sends_nothing`).
  - **Desktop (12):** a teammate pick keeping the old recipients; the old teammate's prefix kept; a relay to many tabs; Relay with no session name to fill; another project's team shown; not watched again at a welcome; never let go; the team section loaded without the feature (survived at first: killed once the test counted its renders); no "can lag"; a bad file not named; an unknown status taken as given. **Equivalent:** the To picker's teammates drawn without the feature: `useTeams` then sends nothing and a welcome without it clears the teams, so there is nothing to draw.

**Total for all three phases: ≈ 26 agent hours** (M1 9.75, M2 12.5, M3 3.75), on top of the Spy plan's 14.5.

### Order, parallel work and checkpoints

- **Parallel worktrees in M1:** **D** (M1.0 → M1.1 → M1.3 → M1.4) can start at once, alongside the Spy plan; **E** (M1.5 → M1.6 → M1.7) starts when the Spy plan's Task 9 (`fs_watch`) is in, and its commit evidence when Task 10 (`git.rs` extended) is in. M1.2 joins once the Spy plan's Task 2 is in. With two agents, M1's elapsed time is about 5–6 agent hours.
- **Merge friction:** `messages.rs` and its fixtures again (merge after the Spy plan's protocol tasks); `state.db` gets one migration (`plan_versions`), which must follow Phase 1's numbering.
- **Human checkpoints:**
  - **H-Q** before M1: the design questions below (MC1–MC10 and the sketches).
  - **The K7 budget** (the Spy plan's question 1).
  - **H-M1** at M1.8: the hands-on round.
  - **H-M2.7** (a recording of Shift+Tab mode switching): dropped with M2's MC20; Mode stays a template, and the permission mode is shown, never switched.
  - **H-Q2** and **H-M2**: M2's questions and hands-on round (see "M2 order, lanes and checkpoints").
  - **H-M3.1**: depends on the user turning agent teams on (the Spy plan's H2).

---

## Risks

1. **Typing into the wrong moment.** A permission dialog appears between Kaava's check and its write, and the paste answers it. *Mitigation:* the check and the write are atomic under the session lock; the state is the settled one (300 ms hold); Held messages re-check; C1's race test. Residual: a dialog drawn in the same millisecond as the write. Bracketed paste makes Claude treat the bytes as pasted text, not keys, which a dialog is less likely to act on; the hands-on round checks it.
2. **Typing into the user's draft.** *Mitigation:* the draft tracker; a tab with keyboard focus that had keys in the last 2 s is skipped even if the draft looks empty.
3. **A broadcast multiplies a mistake** (a destructive instruction to every agent). *Mitigation:* the confirmation for many; no `/`, `!`, `#` to many; receipts; Interrupt (M3) to stop them.
4. **The lead doesn't keep the plan current.** Then the board lags. *Mitigation:* evidence and stale marks next to every state (MC10); the "Keep the Build Map plan" prompt is one click; the board says when the plan last changed.
5. **The plan schema drifts** as leads improvise. *Mitigation:* tolerant parsing (unknown fields ignored, unknown states shown as unknown), the schema line in every prompt that asks for the file, the last good board on an error.
6. **Claude Code's input handling changes** (bracketed paste, queued input, `[Pasted text]`). *Mitigation:* receipts make a failed delivery visible; the fake Claude's tests pin the bytes; re-record after an update.
7. **Mode templates feel like Kaava putting words in Claude's mouth.** *Mitigation:* the words are visible and editable before sending; Ask is the default.
8. **Scope creep toward an orchestrator.** Every comparable tool that orchestrated ended up running Claude headless or editing its config. *Mitigation:* the hard rules; Kaava types and reads, the lead orchestrates.
9. **Bundle budgets** (K7 at its limit). *Mitigation:* lazy chunks; C10.

---

## Deferred

| What | Why | Where |
|---|---|---|
| Model choice in the composer (the mockup's "Opus 5.5" chip) | a session's model is `/model` inside Claude; Kaava can't set it without typing a command for the user | not planned; maybe as a Mode that types `/model …` with the user's OK |
| The mic | Windows' own dictation (Win+H) works in the field | not planned |
| Agent Room, Agent Mesh | DESIGN §13 | later |
| Merging a branch from the board | the Review Packet's job; never automatic (RS N16) | with the Review Packet |
| Triggers (on a commit, on a schedule) | needs the M2 runner and the user's view on unattended typing | after M2 |
| Unattended steps (a step typed when the previous finishes, with no click) | the user's rule: nothing automatic acts without a visible click (MC11) | after H-M2, only if the user asks |
| "Custom: just describe it" with **Draft** (DESIGN §5) | Kaava would have to run a model, or have a session write a file Kaava then reads | not planned; the user can paste a playbook's JSON into Studio's Text tab |
| Branching, retries and failure policies in playbooks | nothing retries by itself; each step is the user's click (MC17) | not planned |
| Sending a run's step from the phone | CP3 (no spawn from the phone) and CP2's confirmed sheet; read-only first | after H-M2 |
| Switching Claude's permission mode from Mode (Shift+Tab) | a Claude setting changed by keystroke (MC20) | not planned |
| Other agent CLIs as recipients | the adapter seam is ready; Claude first | the agent adapters step |
| Posting to Claude's inbox pipe | needs a token Claude gives only to its own children; undocumented for outside callers | never, unless Claude documents it |

---

## Questions for the user (design input)

**Decided 2026-11-25:** the user accepted every recommended answer below ("Sure to your questions", in reply to "recommended ok"). Treat each recommendation as the decision.

Each has a recommended answer; the plan follows the recommendation until told otherwise.

1. **The composer types into terminals only** (MC1), as you would, with the rules of MC2. *Recommended: yes.* It is the only way that needs no flag, no setting and no plugin.
2. **Who can be a recipient** (MC6): Claude tabs of the current project (one, several, all, or the Idle / Working groups); never shells; subagents shown but not addressable; teammates via the lead. *Recommended: yes, project-scoped in M1;* all projects at once in M3, behind a confirmation.
3. **A busy agent's message waits in Kaava until its turn ends** (MC3), with "Send now" to let Claude queue it. *Recommended: wait.* A turn can end in a permission dialog, and keys must never land there.
4. **What "Mode:" means** (MC4): visible prompt templates (Ask, Plan first, Delegate, Review) in M1; switching Claude's own permission mode (Shift+Tab) only after a recording proves Kaava can read it back. *Recommended: templates first.* Which four modes, and their words, are yours to change.
5. **The plan file** (MC8): `docs/BUILD-PLAN.md` with a JSON block (already decided, row 19), written by the lead when you click "Create a build plan"; Kaava never writes it. Also read Kaava's own `docs/plans/*.md` as a second format, for dogfooding? *Recommended: yes to both,* the second in M2.
6. **Strategy Studio never writes Claude's config** (MC9): DESIGN §5 said it would write subagent definitions, hooks and agent teams. *Recommended: never write; show the text with Copy.* This changes a line of the design spec.
7. **Studio's size:** two tabs (Steps · Text) instead of four (Steps · Team · Rules · YAML), because Team and Rules described config Kaava won't write. *Recommended: two.* "More streamlined, not so large."
8. **The five Start chips and their texts** (§2.3). *Recommended: as written;* edit freely. Should "Build a feature" always ask for the plan file (so the board works), or only when you pick "Plan & delegate"? *Recommended: always,* since the board is the point.
9. **Plan versions kept, sealed, in `state.db`** for the revision banner and the timeline, with the screens' retention. *Recommended: yes.* The alternative is git history only, which misses the lead's uncommitted edits.
10. **Stale marks** (MC10): "Working?" when the owner tab has been idle or ended for 10 minutes. *Recommended: yes, 10 minutes.*
11. **"Interrupt" instead of "Pause"** in Team controls (M3). *Recommended: Interrupt.* Claude has no pause; Esc interrupts.
12. **Kaava starts `claude` for a message only on a click** ("Start a new Claude tab for this"; in M2 "…in its own worktree"). *Recommended: yes;* no playbook step ever starts a session without that click.
13. **Mission Control in M1** is a single list of projects with plans and attention; Agent Room later. *Recommended: yes.*
14. **The sketches** above (composer, Studio, board): do the layouts match what you pictured? In particular, should the receipt row stay under the field (as sketched) or appear as a toast?

## Questions for the user, phase M2 (2026-11-27)

Each has a recommended answer; the plan follows it until told otherwise. **[H-M1]** marks a question whose answer depends on what the hands-on round H-M1 shows: its recommendation is provisional until then.

1. **Every step is a click (MC11).** A playbook fills the composer with the next step when it is ready, and your Enter sends it; Run plan sends step 1 only. *Recommended: yes, for all of M2.* Steps that go on by themselves, without a click, are not built; ask again after H-M2 if you want them. **[H-M1]** If H-M1 shows that turn ends are reliable and rarely end on a question, this can be asked again then.
2. **What "finished" means (MC12):** the step's recipient got it (Started), its turn ended, and none of its subagents is still running. *Recommended: yes.* **[H-M1]** whether background subagents outlive the turn, and whether the rail shows them until they end.
3. **"After plan tasks are done" as a condition** (MC12). *Recommended: offered in Studio, and used by no built-in until H-M1 shows that leads keep `docs/BUILD-PLAN.md` current.* **[H-M1]**
4. **Effort and model are hints only (MC16).** Kaava never types `/effort` or `/model` and never adds a flag. A step that opens a new tab may name one of your own launch profiles. *Recommended: yes.* Should a ready step also offer to put `/effort high` in the composer (sent only on your Enter, as the forecaster's Lower effort… does)? *Recommended: no, a hint only,* so Kaava never prepares a Claude command for you.
5. **Isolation (MC15):** a "new isolated session" step is Isolate's rung 3 (`claude --worktree`). The preview warns when two steps would edit one shared copy at once, with one click to isolate both. After an Isolate mid-run, Kaava asks once before sending that tab's next steps to the new one. *Recommended: yes.*
6. **The built-in multi-step playbooks:** Build a feature (plan → build → a new tab's review), Fix an issue (reproduce → fix), and Review & QA with three lenses (three new tabs). The five one-step chips stay as they are. *Recommended: yes, as drafts.* **[H-M1]** Their words and steps are settled from how a real lead answered the one-step chips.
7. **Plan & delegate's fan-out:** one isolated session per plan task, each told to do its task. *Recommended: not in M2's built-ins.* Isolated workers can't update the lead's plan file, so the board would lag. **[H-M1]** whether the lead's plans are good enough to hand out.
8. **Where runs and playbooks are kept (MC19):** a run's goal and step texts sealed and kept 7 days, as screens are; saved playbooks plain, like settings, so they outlive the day keys. *Recommended: yes.* The alternative, sealing playbooks too, loses them after 7 days.
9. **Studio's Text tab is JSON** (`kaava.playbook/1`), not YAML (MC17). *Recommended: JSON:* no new parser crate, and it matches the plan file's JSON block.
10. **Studio drops Team, Rules, Guards, When and "Describe a change",** and DESIGN §5's "Custom: just describe it" with Draft is deferred (MC17). *Recommended: yes,* "not so large": the rest described native config, retries, or a model Kaava would have to run.
11. **The permission mode is shown, never switched (MC20).** The M2 scope's Shift+Tab step is dropped. *Recommended: yes.*
12. **The run strip's place:** one line under the stage, where the receipt row is, shown only while a run is active. *Recommended: yes.* **[H-M1]** If the receipt row felt wrong there, the strip moves with it (or into the Build Map's header).
13. **One active run per project.** *Recommended: yes.* Two runs in one project would wait on the same tabs.
14. **The phone sees runs, read-only.** No step is sent from the phone in M2 (CP3: no spawning from the phone). *Recommended: yes.*
15. **The Build Map timeline's sources (MC18),** including the plan file's git history (at most 50 commits, read-only, when the strip opens). *Recommended: yes.*
16. **The stale mark's 10 minutes** (MC10). *Recommended: keep 10 until H-M1 says otherwise.* **[H-M1]**
