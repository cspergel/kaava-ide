# The master controller: research and phased plan

> **For Claude:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task by task. Phase M1 is planned to task level. M2 and M3 are planned to scope, to be detailed after M1's hands-on round.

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

### Phase M2: playbooks, the timeline, isolation (scope; detailed after H-M1)

| Step | What | Agent hours |
|---|---|---|
| M2.1 | The timeline strip and scrubbing (versions from `state.db` and the file's git history); task completions, test runs, commits and revisions on real time | 1.5 |
| M2.2 | Evidence richer on cards: files changed per task (commits), the stale rule tuned from H-M1 | 0.75 |
| M2.3 | The adapter for Kaava's own `docs/plans/*.md` (dogfood) | 0.75 |
| M2.4 | Multi-step playbooks: the plan preview, gates (Kaava waits for the step's recipient to settle Done, then for the user's OK), the runner as a pure state machine in the supervisor | 2 |
| M2.5 | Strategy Studio (Steps · Text), saved playbooks in `state.db`, Copy for native definitions (MC9) | 1.5 |
| M2.6 | "New isolated session": `claude --worktree <name>` on a click, from the composer and from playbook steps; the checkout chip (DESIGN §7c) | 1 |
| M2.7 | Claude's permission mode from Mode (Shift+Tab, read back from the transcript's `permission-mode` records), **only if** a recording (needs the user's OK) shows it can be read back reliably | 1 + a recording |
| | **M2 total** | **≈ 8.5** |

### Phase M3: teams and the wider view (scope)

| Step | What | Agent hours |
|---|---|---|
| M3.1 | Agent teams, when the user runs them: teammates as recipients "via the lead" (MC6); the team's task list as a second Build Map source, shown with its own label and "can lag" | 1.5 (after the Spy plan's Task 7) |
| M3.2 | Team controls: **Interrupt** (Esc to one agent or a chosen set, confirmed), **Stop** (closes the tab, as the user's own kill). No "Pause": Claude has none, and Esc is an interrupt, not a pause | 0.75 |
| M3.3 | Mission Control across projects: one board of every project's current phase, attention first | 1 |
| M3.4 | Relay through Claude's cross-session messaging: "Ask S01 to tell @api-worker …" as a Mode, for sessions Kaava didn't start | 0.5 |
| | **M3 total** | **≈ 3.75** |

**Total for all three phases: ≈ 22 agent hours** (M1 9.75, M2 8.5, M3 3.75), on top of the Spy plan's 14.5.

### Order, parallel work and checkpoints

- **Parallel worktrees in M1:** **D** (M1.0 → M1.1 → M1.3 → M1.4) can start at once, alongside the Spy plan; **E** (M1.5 → M1.6 → M1.7) starts when the Spy plan's Task 9 (`fs_watch`) is in, and its commit evidence when Task 10 (`git.rs` extended) is in. M1.2 joins once the Spy plan's Task 2 is in. With two agents, M1's elapsed time is about 5–6 agent hours.
- **Merge friction:** `messages.rs` and its fixtures again (merge after the Spy plan's protocol tasks); `state.db` gets one migration (`plan_versions`), which must follow Phase 1's numbering.
- **Human checkpoints:**
  - **H-Q** before M1: the design questions below (MC1–MC10 and the sketches).
  - **The K7 budget** (the Spy plan's question 1).
  - **H-M1** at M1.8: the hands-on round.
  - **H-M2.7**: a recording of Shift+Tab mode switching, only if Mode should change Claude's own mode.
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
