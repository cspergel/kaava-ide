# Kaava design spec: S01 and the workspace around it

Status: **decisions recorded** (2026-11-23), **round 2 applied** (the user's feedback on the prototype): Agents is the default, project alert states (§7a), split view (§7b), isolation and collisions (§7c) and the Build Map (§7d). The user's choices are in §14. **Built in the app** (2026-11-24, `docs/plans/2026-11-24-kaava-look.md`): what today's data supports, listed in §13 "As built in the app"; the hands-on round with the user is still to come.

- Base design: `planning docs/mockups/ChatGPT Image Nov 22, 2026, 11_53_13 AM.png` (gold/amber Kaava).
- Tokens: `tokens.json` (source) and `tokens.css` (generated).
- Prototype: `prototype/index.html`. It is fully offline, with no web fonts and no network requests. Screenshots (13 shots at 1440×900, lossless WebP, about 1.6 MB) are in `prototype/screenshots/`.
- Sources: the blueprint (sections 1, 2, 3, 6, 7 and 9 especially), the mockups, and the user's decisions recorded in this brief.

> The user's vision: *"work on multiple things at the same time from a shared workspace and be able to flip into projects and be alerted when agents are done and easily customize HOW you work in a visually pleasing place — and not run out of CPU when running a lot."*
>
> And the guiding principle: *"We don't want the IDE to be overwhelming either. Efficient, fast, useful, but has everything I wanted."*

---

## 1. Principles

Each principle answers one part of the vision. When two conflict, the earlier one wins.

1. **Idle costs nothing** (*"not run out of CPU"*). With nothing changing, the chrome draws zero frames. Effects are painted once, never animated in a loop. Off-screen previews stop. See §11. This is a gate, not a preference.
2. **The terminal is the work** (*"work on multiple things"*). S01 is a real PTY and always takes most of the screen. You type into it. Every other surface opens on demand and gives the space back afterwards (blueprint 1.2, 2.1).
3. **Calm by default, power one click away** (*"not overwhelming… but has everything I wanted"*). The default screen shows only what you need right now: the terminal, your agents, the status pill and a one-line status bar. Everything else (the team message field, the inspector, the preview grid, the split view, the Build Map, Start, Strategy Studio) stays **one click or one shortcut away**. It is never removed, and it is not on screen until you ask for it. New projects open in **Agents**: the terminal plus the agent rail, with the preview grid off. A feature has to earn a permanent pixel. Otherwise it lives behind Customize, the palette, or a small affordance where you would look for it. This is progressive disclosure, not hiding: every hidden surface has a visible way in, and the palette lists them all.
4. **Flip without losing your place** (*"flip into projects"*). Switching projects is one click or one key. It keeps each project's layout, tabs and scroll position, and restarts nothing. Agents in other projects keep running and stay visible as status.
5. **Calm, but you can't miss it** (*"be alerted when agents are done"*). Every "needs you" event shows in four places at once (§7), and the project's folder itself changes colour and says why (§7a). None of them takes focus, pulses forever or plays sound by default. Each alert waits until you deal with it.
6. **You decide how the work runs** (*"customize HOW you work"*). Layouts, playbooks, team and permissions sit behind one **Customize** button and the command palette (Ctrl+Shift+K). You see a plan before anything runs. Customising never changes Claude Code's native behaviour unless you choose a playbook (blueprint 1.2, "Native by default").
7. **Native where it counts.** Kaava never takes a key the shell expects (§9). The terminal's font and size follow your Windows Terminal profile. The UI uses Windows 11's own font (§12a).
8. **Pleasing through restraint** (*"a visually pleasing place"*). Navy and graphite surfaces with one gold accent, used for focus, the current selection and the primary action. The richness comes from type, spacing, one static gold frame and one static warm corner light, not from glow or motion.
9. **Honest status.** Progress is shown as finished tasks out of total ("3/5"), never as a percentage guessed from tokens (blueprint 1.2, 7.1). Every status uses a shape and a word as well as a colour.

---

## 2. Information architecture

```
Kaava window
├─ Top bar ─ brand · session views (Terminal, Conversation, Code, Preview, Files, Changes) · Search Ctrl+Shift+K · theme · bell · account · caption buttons
├─ Workspaces sidebar (collapsed to icons in Focus)
│   ├─ Projects (folders): state colour, glyph, badge word and counts, e.g. "Needs you · 2 need you · 1 done" (§7a)
│   └─ Destinations: Mission Control (→ Build Map, §7d) · Agent Room · Strategy Studio · Agent Mesh · Settings
├─ Work column (the current project)
│   ├─ Header: breadcrumb (project ▾ / task id / task) · Build Map chip ("Phase 2/4 · 6/10") · status pill · Customize
│   ├─ Session tabs, each with its state and any "own copy" chip: S01 Project Control Terminal · S02… · Shell · + (shared or isolated) · (Previews, Agents only) · Split ▾ · New Terminal
│   ├─ Stage: the terminal (title strip has the "Message team" affordance) or 2–4 split panes (§7b), plus whatever the preset adds
│   └─ Team message field, ONLY WHEN SUMMONED: Start · To: · Mode: · Message the team… · model · mic · send · close
├─ Agent rail (Agents; slim in Dev; hidden in Focus): Lead, subagents, teammates · Team Controls · Recent Activity
├─ Build Map (Mission Control): takes the place of the work column and rail while open (§7d)
├─ Status bar: branch · sync · build · tests · usage · encoding · line endings · language · runtime · Layout [Focus | Dev | Agents | ▾]
└─ Overlays, all non-modal except the palette
    ├─ Customize menu, with Layout & panels and Saved playbooks flyouts
    ├─ Start popover, then Plan preview (both anchored to the summoned team field)
    ├─ Peek (on a tab, agent card or preview tile)
    ├─ Attention queue (from the pill, the bell or the toast)
    ├─ Command palette, with Insert panel mode (Ctrl+Shift+K or Ctrl+Shift+P; Ctrl+Shift+I)
    ├─ Strategy Studio sheet (compact, on demand)
    └─ Toast (bottom right)
```

**What the default screen shows** (principle 3). A new project opens in **Agents**: the full sidebar with every project's state, the header with the status pill and Customize, the session tabs, the terminal, the agent rail, and the status bar with the layout switcher. There is no composer, no preview grid and no split. Each is one click away: **Message team** in the terminal strip, **Previews** in the tab row, **Split ▾** beside it, and **Focus** or **Dev** in the status bar.

**What changed from the mockups:**

- **The rail is Claude-only.** It shows the Lead (the S01 session), its native subagents (Explore, Plan…) and agent-team teammates. Gemini, Codex and DeepSeek are removed. Avatars use role glyphs and identity colours, not provider logos, so other providers can slot in later without a redesign.
- **The window controls are Windows caption buttons** (minimise, maximise, close) on the right, not macOS traffic lights. The "Pro" badge is dropped until there are tiers.
- **The launcher cards at the bottom of the teal mockup are not used.** They repeat the sidebar destinations. Team Controls and Recent Activity from that mockup are kept, in the rail.
- **Customize** keeps all eight rows from the base mockup. It adds the **Appearance** block from the 11_53_48 mockup: theme, accent, density, terminal font ("Windows Terminal", see §12a) and ambient light.
- **The mockups' permanent composer is dropped.** The team message field is summoned (§3).
- **The layout presets moved** from the sidebar to a compact switcher in the status bar. The sidebar only lists projects and destinations.

**The status bar's "usage"** (the quota forecaster, `docs/plans/2026-11-27-quota-forecaster.md`; built 2026-11-26, before its gates). One fixed-width segment that truncates and never changes the bar's height:
- **Exact limits on** (Claude Code's own numbers, through the status-line command the user adds to their own settings): "5h 62% · resets 16:40", plus "hit ~15:20 est." when a hit is projected before the reset. "From Claude Code" is in its tooltip and accessible name (the width is fixed).
- **Otherwise an estimate**, "est." inline: "5h ≈ $18.40 est. · 22 k tok/min", or "pace: idle". With no ceiling, no forecast; the popover says why.
- **The attention colour** when a hit is projected within 60 minutes (and at a hit), with no motion and no toast; one toast per window at 20 minutes or 90 %, folded into the bell as Done is. A forecast names a clock time, never a countdown.
- **A click opens the usage popover** (a lazy chunk): both windows with their source, the pace and the forecast's range, the last 15 minutes by agent (est.) with "Other Claude Code activity on this PC", and the note that claude.ai and other devices share the limit. While a warning is up, each Working agent offers **Lower effort…** (the composer opens to it with `/effort low` in the field; the user sends it or not), and **Interrupt** and **Hold** once the radar's `interrupt` feature exists. Kaava never acts by itself.
- **Each agent card** gains one quiet line, "≈ 310 k tok this window · 12 k/min est." ("context 78%" from Claude Code when exact limits are on), and "Limit reached · resets 16:40" after a hit.
- **Customize → Usage…** shows the status-line line to add, with Copy, the user's own status line it keeps, the ceilings and the warning thresholds. Kaava never writes Claude's settings.

---

## 3. The S01 layout

Reference sizes at 1920×1080. All values are tokens (`--k-size-*`).

| Zone | Size | Contents | Notes |
|---|---|---|---|
| Top bar | 48px tall | brand, 6 session views, search, theme, bell, account, caption buttons | Chrome background (`bg.chrome`). Active view: gold outline and gold text. |
| Sidebar | 248px (200–360, resizable). 228px under 1600px wide. 56px collapsed (Focus) | projects, destinations | Flush panel with a static warm light in the bottom corner (`ambient`, kept on by default, can be turned off). |
| Header row | 52px | breadcrumb · pill · Customize | Pill and Customize are right-aligned. |
| Tab row | 40px | session tabs and actions | Under 1600px wide, Previews, Split and New Terminal become icon-only. |
| Stage | fills the rest | terminal panel, optional inspector or preview grid | 8px gutters. |
| Terminal panel | ≥ 60% of the window in every preset | 46px title strip + PTY | The static gold frame (`shadow.activePanel`) marks the input owner: the terminal, unless the team field is summoned. |
| Split panes | the terminal's area, in 2–4 panes | 58px header + PTY each | Only while split (§7b). The typing pane takes the gold frame and "Typing here"; the others dim to 0.86. |
| Team message field | **hidden by default.** 60px tall, 10px above, only while summoned | Start · To · Mode · message · model · mic · send · close | Takes the gold frame while open. |
| Agent rail | 300px (260–420). 284px under 1600px. 52px slim | cards, Team Controls, Recent Activity | Rounded panel inset 8px, as in the mockup. Scrolls independently. |
| Status bar | 30px | build and session facts · layout switcher (right) | 12px text, the smallest UI size. |
| Toast | as wide as the rail, bottom right | one alert at a time | Over the rail in Agents. In Focus and Dev it sits bottom right over the stage, and moves above the team field when the field is open, so it never covers send. |

**Terminal panel title strip:** gold title "*Project* — Primary Project Controlling Terminal", then the role ("Orchestrator · agent team"), then a quiet **Message team** button (with its `Ctrl Shift Enter` hint where there is room; icon-only in Dev under 1600px), the worktree chip and a "⋯" menu. The PTY below uses the user's Windows Terminal font and size (§12a), falling back to Cascadia Mono 12pt at line height 1.0, as WT (§12a). The transcript in the prototype is styled HTML. In the app it is xterm output drawn with the `terminal.*` palette.

**The team message field and the one-input rule.** You type into the terminal: the real prompt is the PTY, and nothing else on screen takes text by default. The blueprint (2.3) allows one input owner at a time. The team field is how you message the whole team or one teammate without going through the Lead's prompt, and it appears **only when summoned**:

- **Summon:** the **Message team** button in the terminal title strip, **Ctrl+Shift+Enter**, the palette ("Message the team…"), or **Start** (Ctrl+Shift+S or a palette "Start: …" row), which summons the field with Start open.
- **While open:** the field takes focus and the gold frame. The terminal loses its frame, its caret dims, and the strip says "Typing goes to the team · Esc returns here". The **To / Mode / model** chips set routing and mode; they take no text.
- **Dismiss:** Enter sends and closes, and so do Esc, the close button and Ctrl+Shift+Enter again. Focus goes straight back to the terminal. The field never stays open as a second, competing text box.

---

## 4. Layout presets and customisation

| Preset | Default key | What shows | Rail | Sidebar |
|---|---|---|---|---|
| **Focus** | none | Terminal only | hidden; the pill and toast still report | collapsed to 56px icons, with status dots on the project icons |
| **Dev** | none | Terminal + inspector (Changes / Code / Preview tabs), about 52/48 | slim 52px avatar strip; clicking an avatar opens Peek | full |
| **Agents** (default for new projects) | none | Terminal + agent rail. The preview grid is **off by default**; the **Previews** button in the tab row adds it under the terminal | full | full |
| **Custom** | none | any saved arrangement (the prototype shows "Review day") | per layout | per layout |

**How customisation works:**

- **Switching.** There are three ways in, all one click or one command away:
  - the **compact switcher at the right of the status bar** (Focus · Dev · Agents, plus ▾ for Custom layouts and layout options);
  - **Customize → Layout & panels**;
  - the palette ("Layout: …").

  Switching is **instant, with no animation**. Animating panel widths would re-measure and reflow the terminal every frame. One resize at the end is cheaper and clearer.
- **No default shortcuts.** Windows Terminal uses Ctrl+Alt+1…9 to switch tabs, and that habit must keep working. So presets ship with no keys. **Customize → Layout & panels → Bind keys to presets…** lets you assign your own, and conflicts with the PTY and Windows Terminal habits are flagged (§9). The palette rows show "no key bound" until you bind one.
- **Remembered per project.** Each project keeps its last preset, panel sizes and inserted panels (`kaava.layout.<project>` in the prototype; SQLite in the app, roadmap Phase 1). New projects start in Agents. "Remember layout per project" can be turned off to use one global layout. "Reset *project* layout" returns to Agents. The split arrangement is remembered per project too (§7b).
- **Insert panel** (Customize → Layout & panels → Insert panel…, Ctrl+Shift+I, or the palette). The palette filters to panels: Changes, Code editor, Preview, Files, Agent Room, Task board, Live preview grid, Usage, Terminal (new). Then choose a placement: **Tab · Split beside · Float**. Pop out and pin come later (blueprint 2.2).
- **Save current as custom…** names the current arrangement and adds it under Custom.
- **Customize changes the current project.** Hold Shift to apply to every project (shown in the menu footer).

---

## 5. Start, playbooks and Strategy Studio

The RelayDeck strategy screens are too big to keep on screen. Here they shrink into three nested steps, each opened only when needed.

**1. Start** (a small gold-tinted button at the left of the summoned team field; Ctrl+Shift+S summons the field with Start already open). The same five shapes are also palette rows ("Start: Build a feature", and so on), which go straight to the plan preview. Start is never on screen until you reach for it.
A 392px popover with five chips: **Build a feature · Fix an issue · Refactor · Plan & delegate · Review & QA**. Below them:

- **"Custom: just describe it"**: a single line plus a **Draft** button. Claude turns the plain words into a playbook draft. The draft then goes through the same plan preview.
- A **Saved** row with up to two recent playbooks and an "All playbooks" link.

**2. Plan preview** (540px, opens above the team field, which it summons if it isn't open). Nothing runs until you press **Run plan**. It shows:

- the goal, prefilled from the current prompt and editable;
- 3 to 5 numbered steps, each with the agent (identity avatar, name, model) and what it does;
- **gates** where you are asked, marked "gate" in the attention colour;
- the **permission envelope** as chips: "Edits in worktrees only · Asks before installs · Up to 3 teammates · Merge needs you".

Actions: **Run plan** (the solid gold button, the only one in view), Cancel, Save as playbook, Edit in Strategy Studio.

**3. Saved playbooks** live in Customize → Saved playbooks (flyout: list, default marker, "Open Strategy Studio").

**Strategy Studio is a compact editor**: a 500px sheet on the right, opened from Edit in Strategy Studio, Saved playbooks, the sidebar, or Ctrl+Shift+Y. It is never a permanent panel.

- Header: Strategy Studio · playbook switcher · close.
- Tabs: **Steps · Team · Rules · YAML**.
- A "Describe a change" line: Claude proposes an edit, shown as a diff before it applies (blueprint 5.1).
- **When**: trigger and scope.
- **Steps**: drag to reorder. Each row has an agent, a task, and a permission chip (read-only / worktree / gate).
- **Guards**: parallel limit, permissions, failure policy ("Retry 2×, then escalate to Lead, then you").
- Footer: version and save time · **Dry run** · **Save**.

Where Claude Code can express a playbook natively (subagent definitions, hooks, agent teams), Studio writes native config. Anything it can't express runs through Kaava's orchestrator and is labelled that way.

---

## 6. Peek

A live mini view of another session's screen, so you can check it without switching.

| Trigger | Opens | Closes |
|---|---|---|
| Hover a session tab for 400ms (`delay.peek`) | below the tab | moving off the tab |
| Click an agent card (rail) or avatar (slim rail) | to the left of the card; the card gets a gold outline | clicking again, Esc, or clicking outside |
| Click a preview tile | above the tile | as above |
| Keyboard: focus a tab or card, then Space | same | Esc |

**Contents** (420×264):

- a header with the identity avatar, name, model and role, plus a status chip with a word ("Working · 3/5");
- the session's last screen lines, in an 11.5px mono "dark island" (§12);
- a footer with **Open** (Enter), **Message** and **Pause**, and a "Live, 4 fps max" note.

The mini screen is a *picture* of the screen, there to show its shape. Reading happens after Open.

**Cost:** when Peek opens, it subscribes to that session's screen and draws at most **4 fps**, and only while open. It unsubscribes on close. The supervisor already holds every session's screen state (headless engine), so Peek starts no process and adds no PTY.

**Preview grid (Agents, off by default):** turned on with the **Previews** button in the Agents tab row or "Live preview grid" in the palette, and remembered per project once on. A 232px row of up to three tiles under the terminal. Each tile is a mini Peek with a status header. The grid draws at most **2 fps per tile**, stops entirely when the window is hidden or minimised, and stops any tile scrolled out of view. With more than three teammates, the row scrolls sideways. Teammates that need you sort first.

---

## 7. Alerts: impossible to miss, still calm

**Status vocabulary.** It is used everywhere: sidebar, pill, rail, tabs, queue, status bar. Each status has a shape, a colour and a word.

| Status | Glyph | Dark | Light | Word |
|---|---|---|---|---|
| Working | half-filled circle | `#5cb8f7` | `#1a62ab` | "working", "3/5" |
| Done (unseen) | solid dot / check | `#34e39c` | `#0b6b41` | "Done" |
| **Needs you** (review, permission, question, blocked) | dot inside a ring | `#ff9e5e` | `#9c4210` | "Review", "Needs you" |
| Failed | diamond | `#ff6b6b` | `#ab2833` | "Failed" |
| Idle / queued / paused / not started | hollow ring | `#8590a6` | `#525c78` | "Queued", "Paused", "Not started" |
| In review (Build Map tasks only) | square ring | `#b9a3ff` | `#5a3fb5` | "In review" |

"Needs you" is **coral-orange** (decided), not the brand gold, so an alert never looks like a selection. The bell badge, the pill's attention glyph, the "Review" chip and plan gates all use it.

**Four surfaces, one event.** When an agent in *any* project finishes or needs you:

1. **Toast** (bottom right; `role="status"`, polite live region). One at a time, with a count if more are waiting.
   - Never takes focus.
   - Rises once in 180ms; no pulsing.
   - "Done" toasts fold into the bell after 8s.
   - "Needs you" toasts **stay** until handled.
   - Actions: **View** (opens the queue at that item) and **Later** (keeps it in the queue). Nothing gets lost.
2. **The project's folder in the sidebar** changes colour and shows a badge word and counts ("Needs you · 2 need you · 1 done"). A Needs-you row also lights up and pulses twice on arrival. The states, precedence and acknowledgement rule are in §7a.
3. **Status pill** in the header: "3 need you · 1 failed · 2 done · 11 working", non-zero counts only, in precedence order. It counts across projects. Clicking it opens the queue. When a new "needs you" arrives, the ring on the attention glyph **plays twice (700ms each) and then stops**; with reduced motion it doesn't play.
4. **Attention queue** (pill, bell, toast View, or Ctrl+Shift+J). A 420px popover:
   - tabs **Needs you · Finished · Working**;
   - items grouped "Needs you" (newest first), "Failed", then "Finished while you were away";
   - each item has project · session, a one-line summary, the time, and inline actions (**Review PR**, **Open session**, **Later**);
   - footer: Ctrl+Shift+J jumps to the next item; **Mark all seen**.

The bell badge counts only "needs you".

**Rules (blueprint 2.3, 6.2):**

- Alerts never steal focus.
- Repeated events are merged.
- Alerts link to their project and session.
- They persist until handled.
- Sound and OS notifications are off by default and can be turned on in Customize → Notifications & alerts (OS toast only when Kaava is in the background).

---

## 7a. Project states in the sidebar

The project folders carry the alerts. A glance at the sidebar shows which projects need you, which failed, which finished and which are busy, without opening any of them.

**States.** Each state has a colour, a glyph shape and a word. In the expanded sidebar the word is always on screen; in the collapsed sidebar it is in the tooltip and the accessible name.

| State | When | Row, steady | On arrival | Clears |
|---|---|---|---|---|
| **Needs you** (coral) | an agent waits on input or a permission; a collision (§7c) | coral folder icon and a solid coral **"Needs you"** badge. While unseen, also a coral row tint (`status.attentionRow`) and a 3px coral left edge | a coral ring pulses on the row **twice** (2 × 700ms), then stops. The row stays lit | tint and edge: when you visit the project or open that session. Badge: when the agent is answered |
| **Failed** (red) | a run, build or test fails | red folder, solid red **"Failed"** badge, red tint (`status.errorRow`) and red edge | one highlight (900ms) | when you visit the project |
| **Done** (green) | a task finished | green folder and a **"✓ Done"** badge (green on `status.doneRow`) | one highlight (900ms) | when you visit the project, like unread mail |
| **Working** (blue) | agents are running | a half-filled blue glyph and "3 working" in the status line. No badge, no tint, no motion | nothing | — |
| **Idle** | nothing running | no decoration. The status line reads "Idle" | — | — |

**Precedence.** A row has one colour, chosen in this order: **needs you > failed > done > working > idle**. The status line under the name lists every non-zero count in the same order: "2 need you · 1 done", "1 failed · 1 working". Rows have a fixed height (48px, `size.projRow`), so a change of state never moves the list under the pointer.

**State and alert.** A session's *state* (working, done, failed, needs you, paused) always shows where the session is: its tab, its pane header, its rail card and its Build Map task. A project's *alerts* are the unseen part. They are what the sidebar, the pill, the bell and the queue add up.

**The acknowledgement rule.**

1. **Visiting a project** (making it current) acknowledges all of its **Done** and **Failed** alerts. The sidebar badge clears, the items leave the queue's Finished tab, and the pill stops counting them. The sessions keep their state: a finished tab still shows ✓ and a failed card still shows its diamond. Only the alert goes.
2. Visiting the project, or opening the session from the queue or a toast, turns off a **Needs you** row's tint and edge. The **"Needs you" badge stays until the agent is answered**, because the agent is still waiting. After you leave, the row shows the badge without the tint: seen, not yet answered. A new request lights the row and pulses again.
3. An event in the project you are in doesn't light its row, because you are already there. It pulses that session's tab instead. The toast appears only if the session isn't on screen.
4. **Mark all seen** in the queue acknowledges every Done and Failed and turns off every lit row. It never clears a Needs-you badge.

**The same states everywhere.** One model feeds every surface, so they always agree.

| Surface | Needs you | Failed | Done | Working |
|---|---|---|---|---|
| Sidebar row | coral folder and badge; tint and edge while unseen; pulse on arrival | red folder, badge, tint and edge until visited | green folder, "Done" badge until visited | glyph and "n working" |
| Session tab | coral tint, ring glyph and the word "Needs you" (or "Collision"); pulses on arrival in the current project | diamond and "Failed" | ✓ glyph | half glyph |
| Pane header (§7b) | "Needs you" or "Collision" badge | "Failed" badge | "✓ Done" badge | "◐ Working · 2/5" |
| Agent rail card | attention tint and "Needs you" badge | "Failed" badge | "Done" badge, or 3/3 | progress bar |
| Status pill | "3 need you"; the ring plays twice on arrival | "1 failed" | "2 done" | "11 working" |
| Attention queue | Needs you group, newest first, with actions | Failed group | Finished while you were away | Working tab |
| Bell badge | counts Needs you only | — | — | — |
| Toast | stays until handled | stays until handled | folds into the bell after 8s | none |

**Collapsed sidebar (Focus).** The 40px icon tile carries the folder colour, the tint and edge, and the status glyph on the folder's corner. The glyphs (ring-dot, diamond, solid dot, half circle) differ in shape, so colour is never the only cue. The words are in the tooltip and the accessible name: "DippMe: 2 need you, 1 done, new".

**Motion.** Only arrivals move: the Needs-you pulse (opacity only, two cycles) and the Done or Failed highlight (opacity only, once). Nothing loops. With `prefers-reduced-motion` neither plays; the steady state simply appears.

**Contrast.** The tints are opaque tokens so they can be checked. On its row tint, in both themes, every status colour and the primary and secondary text pass 4.5:1. The solid badges pass 4.5:1, and the edge and folder colours pass 3:1 (§10). Muted text is never used on a lit row.

---

## 7b. Split view: several sessions at once

Two to four sessions can be on screen at once. Only one of them takes your typing.

**Arrangements.** The **Split ▾** button in the tab row, the palette, or the keys in §9 offer: **Side by side** (2), **Stacked** (2), **One + two** (3: one large pane, two stacked beside it), **Three columns** (3), **Grid** (4) and **One session**. An arrangement that needs more sessions than the project has is disabled. A pane can also hold a session from another project, which is why every pane header names its project.

**Swapping.** Any number of terminals stay open; the panes choose which are on screen. Drag a tab onto a pane (its screen or its header), right-click a tab (**Show in pane 1…4**), press **Alt+1…4** while split, or use a pane header's picker (the chip and session name, ▾: the project's terminals, each with where it is). A session already in another pane swaps with the one there, each keeping its Watch only; a pane past the split's last makes the split as big.

**Terminal chips.** Each terminal of a project has a number (1, 2, 3…) in a colour (`chip.1`…`chip.6`, in turn), on its tab, its pane header and its rail card. A number stays the terminal's while it lives (a new one takes the lowest free) and comes back on a relaunch. Chips are ownership, never status: each colour is checked apart from every status colour and the accent (`build_tokens.py`). The rail lists the terminals in chip order and says which pane each is in; a Claude session's subagents and teammates go under their terminal's chip once Kaava reads its transcripts.

**One pane types.** Exactly one pane receives the keyboard.

- It has the static gold frame (`shadow.activePanel`), its session name in gold, and a **"⌨ Typing here"** label in its header.
- The other panes stay live but are slightly dimmed. Their screen is drawn at `effect.paneDim` opacity (0.86), the lowest value at which every ANSI colour still passes 4.5:1. Their headers stay at full strength. Only the typing pane shows a solid caret; the others show a hollow one.
- **Click a pane**, or press **Alt+Arrow**, to move the keyboard. Alt+Arrow picks the nearest pane in that direction and skips Watch-only panes.
- Clicking a tab that is already in a pane moves the keyboard there. Clicking a tab that isn't on screen puts that session into the typing pane.
- While the team field is summoned it owns input (§3). No pane has the frame, and the label reads "Typing goes to the team".

**Watch only.** Any pane can be locked with the lock button in its header, the pane menu or the palette.

- A Watch-only pane keeps streaming but refuses all input: keys, paste and drop are never sent.
- Clicking it shows "Watch only: typing is off here. Unlock to type" for 2.5s, and the keyboard stays where it was.
- Its header shows a dashed **"🔒 Watch only"** badge.
- Locking the typing pane moves the keyboard to the next unlocked pane. If every pane is locked, no pane takes input.

**Pane header** (58px, `size.paneHead`), on two lines:

1. identity glyph · **session** ("S01 · Lead") · project · state badge · *Typing here* or *Watch only*;
2. the checkout chip (**shared copy · branch** or **own copy · branch**, §7c) · the lock toggle · a ⋯ menu with Isolate this session, Watch only, Resume and Remove from split. Removing a pane keeps the session running.

**Saved per project.** The arrangement, which session is in which pane, the typing pane and the locks are remembered per project (`kaava.split.<project>` in the prototype; SQLite in the app). Flipping between projects swaps arrangements and restarts nothing.

**Cost.** Panes show sessions the supervisor already holds, so they add no process. The dim is a static compositor opacity, and nothing animates. Panes scrolled away or hidden follow the hidden-tab rules (§6, spike Task 8).

---

## 7c. Isolation and collisions

Two agents working in the same folder can overwrite each other's files. Kaava makes the risk visible and offers a way out, without changing how Claude Code runs.

**Shared copy and own copy.** Every session shows where it works:

- **shared copy · feature/offline-reader**: the project's folder, shared with the other non-isolated sessions. This is the default, and what plain Claude Code does.
- **own copy · kaava/s02-lint**: an **Isolated** session, running in its own git worktree of the project on its own branch.

The chip appears in the pane header, on the tab (just "own copy" under 1600px), on rail cards and in Peek. A session starts Isolated from **+ → New isolated session** or from a playbook step marked "worktree". A running session switches with **Isolate this session**, in the collision banner or the pane menu. Its edits come back as a branch for review; merging it is the Review Packet's job (out of scope here).

**The collision warning** (the blueprint's collision radar). When two non-isolated sessions in the same project edit the same file, both panes (or the terminal, when unsplit) show a calm inline banner:

> ◎ **Possible collision.** S03 · Claude is also editing `src/reader/progress.ts` in the shared copy.
> *Seen in both transcripts in the last 2 minutes. Kaava can't tell yet whether the edits conflict.*
> **Isolate this session** · **Pause one ▾** · Not now

- It uses the attention tint with a coral edge and no motion. It names the file, the other session, the evidence and its limits (the blueprint: "warnings explain evidence and limits").
- **Isolate this session** moves *this* session into its own copy. The banner clears in both panes, and a toast names the new branch.
- **Pause one** lists both sessions. The paused one shows "Paused" until it is resumed from its pane menu.
- **Not now** dismisses this warning. A new overlap warns again.
- A collision is a Needs-you item. The pill counts it, the queue lists it first (with "Show both"), and both tabs say "Collision".

**Where the data will come from.** This round designs the visuals and the interaction only.

- **Detecting** a collision will come from **read-only tailing of Claude Code's transcripts**, the planned **Spy** feature. Kaava reads each session's Edit and Write tool calls for file paths. It never injects anything and never changes Claude's config. Where transcripts live, and how to link a tab to its transcript read-only, is the roadmap's "R: Claude Code sessions" research (Phase 1).
- **Creating** the worktree, and moving a running session into one, belong to the **Phase 0 repo-safety research** ("R: repo safety on Windows": worktrees, file locks, long paths, CRLF). The hard case: a running Claude session can't change folder, so isolating it probably means resuming it inside the worktree, or a recovery brief, and carrying its uncommitted edits across safely.

---

## 7d. The Build Map

*Where does this project's build stand?* The Build Map is a board and a timeline of the project's plan. It moves along as agents finish real work.

**Where it lives.**

- **Mission Control → Build Map** (the sidebar destination) and the palette ("Build Map").
- The **progress chip** in the project header, "◫ Phase 2/4 · 6/10": the current phase, then its tasks done out of its tasks. The chip appears only for projects that have a plan, and opens the map.
- The map takes the place of the work column and the rail until **Back to terminal** or Esc.
- As a panel: Insert panel → **Build Map (compact)** puts the current phase under the terminal as a strip. It is listed, and designed later.

**Structure.**

- **Header:** a switcher for projects that have a plan; "Phase 2 of 4 · Headless VT engine · Task 6 of 10 done"; the plan-file chip ("docs/BUILD-PLAN.md · read-only").
- **Facts line,** milestones only: tasks done out of the total, commits, the last test run, and when the lead last updated the plan.
- **Phases as columns.** Each shows "Phase 2 of 4", its name, its goal, "6 of 10 done" and a row of pips, one per task, coloured by state. The pips are decoration; the count carries the information. Finished phases collapse to a compact list of ✓ rows. The current phase is the widest, with a gold outline and "Now"; later phases say "Next" and "Later".
- **Task cards:** the id and name (*what it is*), a line on *what it does*, the state badge with the agent on it now, and "after 2.3 · *where it fits*". States use the sidebar's vocabulary: **Not started** (hollow ring), **Working** (half circle), **Needs you** (ring-dot, coral tint and edge), **In review** (square ring, violet `status.review`), **Done** (✓) and **Failed** (diamond, red edge). In review counts as working in the project counts.
- **Dependencies:** "after 2.1, 2.2" on the card. Selecting a task outlines what it needs and what it unblocks with a dashed border, and the detail panel lists both as links. There are no connector lines; across 30 tasks they become a tangle.

**Honest progress.** Only real milestones count: tasks completed, tests passing, commits. There is never a percentage (principle 9, blueprint 1.2). Everything is a count: "Task 6 of 10 · Phase 2 of 4".

**Task detail.** Clicking a task opens a 380px panel over the right of the board (non-modal; Esc closes it): what it does, where it fits, Needs and Unblocks, files changed, test results, commits, start and finish times, and the agent and session. **Jump to session** is the one solid button. **Peek** opens the same live 4 fps Peek as §6.

**Timeline strip** (112px) along the bottom. It places task completions (green dots), test runs (blue rings), commits (ticks) and **plan revisions** (diamonds) on real time.

- Drag the scrubber to see the board as it stood then. Tasks added later disappear, done tasks go back to working or not started, and the label reads "Viewing the build as of Nov 23, 3:10 pm". **Live** returns to now.
- The scrubber is a native range input, so the arrow keys work. Revision diamonds are focusable.

**Plan revisions.** The lead agent owns the plan and keeps it current. When it changes mid-build (a task added, split, dropped or reordered):

- the board updates in place. Changed cards carry a small **Added** or **Split** tag and get the one-time highlight;
- a calm **revision banner** appears above the board: "**Plan updated 10:02 pm** by Lead: 2.8 split in two, 2.11 added. *Reason: …*". It has **Show changes**, a diff marked + added, − dropped and ~ changed, and a dismiss button;
- the timeline gains a diamond, ringed until the banner is dismissed. Clicking any diamond shows that revision;
- the header chip shows a small diamond until you have seen it.

**Data source.** Kaava reads, **read-only**:

- a **plan file the lead agent maintains** in the project: structured Markdown with a fenced JSON block, or plain JSON, at `docs/BUILD-PLAN.md` by default (set per project). It holds the phases and their goals; the tasks with id, name, purpose, where each fits, state, owner and dependencies; and a revision log with reasons;
- **git** (commits, and the files each task changed) and the **test results** the sessions report.

Kaava never writes the plan and never writes Claude's config. Keeping the plan current is a step in the lead agent's playbook ("Keep the Build Map plan", in Strategy Studio). A project without a plan file shows an empty state that says how to add that step.

**Cost.** A static render, redrawn only on events: a change to the plan file (a file watcher, never polling), a task event, a click or a scrub. Nothing animates at idle; the only motion is the one-time highlight on changed cards.

**The prototype's sample is Kaava's own build.** Phase 1, the terminal spike (15 tasks, done). Phase 2, the headless VT engine (now): vendoring, widths, the engine, the serializer, fidelity, the reflow port, wiring, measurements, hands-on checks, results. Phase 3, the Kaava look (next). Phase 4, the everyday tool: persistence, Claude sessions, recovery, binders. Names come from `docs/ROADMAP.md` and the two plans, and times and commit ids from git. States and test counts are illustrative. The map numbers the plan's own phases 1–4, which don't match the roadmap's "Phase 0 / Phase 1" labels. **Simulate → Plan change** splits 2.8 in two and adds 2.11.

---

## 8. Component inventory

Every interactive component has **default, hover, focus-visible, active/pressed, disabled**. The extra states for each are listed below.

| Component | Variants | Extra states | Notes |
|---|---|---|---|
| Button | default, quiet (gold tint), solid (gold), ghost | loading (label stays, spinner replaces icon) | **One solid gold button per view at most.** |
| Icon button | 34×34 | with badge | Always has an `aria-label`. |
| Nav item (top) | — | current (gold outline and text) | |
| Project row | — | current; needs you (lit: tint + edge; seen: badge only), failed, done, working, idle; pulse, highlight; collapsed | 48px, two lines: name + badge, then the counts. Word and glyph, never colour alone (§7a). |
| State badge | needs you, failed (solid); done (tinted); working, in review, idle, paused, not started (glyph + word) | — | One component for rows, tabs, panes, cards and tasks. |
| Destination row | — | collapsed (icon only, with tooltip) | |
| Layout switcher (status bar) | Focus, Dev, Agents, ▾ (Custom + options) | pressed (gold text + accent outline) | 24px buttons in the 30px status bar. The only always-visible preset control. |
| Status pill | — | has-attention (ring plays twice on arrival) | |
| Session tab | — | selected (gold outline + tint), in a pane (strong border), needs you / collision (tint + word), failed, done, paused, own copy chip; pulse; dragging | Identity colour only on the tab glyph. |
| Split pane | 2–4 per arrangement | typing (gold frame, "Typing here"), not typing (screen at 0.86), Watch only (dashed lock badge, refuses input) | §7b. |
| Checkout chip | shared copy · branch, own copy · branch | — | Pane header, tab, rail card, Peek (§7c). |
| Collision banner | — | — | Attention tint, coral edge, no motion; Isolate this session · Pause one ▾ · Not now (§7c). |
| Build Map phase | done (compact list), now (wide, gold outline), next, later | — | A count and pips (§7d). |
| Task card | — | not started, working, needs you, in review, done, failed; selected; related (dashed); Added / Split tag | §7d. |
| Task detail | — | — | 380px panel; Jump to session, Peek. |
| Revision banner | — | collapsed, changes shown | §7d. |
| Timeline strip | — | live, scrubbed ("Viewing … as of") | Native range input. |
| Progress chip | — | plan updated (diamond) | Header; only for projects with a plan. |
| Terminal panel | — | input owner (gold frame), not owner (default border), disconnected / resumable (banner) | Disconnected state follows roadmap Phase 1 recovery. |
| Inspector | Changes, Code, Preview | empty ("No changes in s-024 yet"), loading (skeleton rows) | |
| Diff | — | hunk header, added, removed | Tints are status tints at 14%. |
| Team message field | — | hidden (default), summoned (gold frame, focused), sending | Summoned from the terminal strip button, Ctrl+Shift+Enter, Start or the palette. Esc dismisses. |
| "Message team" button (terminal strip) | label + key hint, icon-only | pressed while the field is open | Quiet ghost button; never solid. |
| Team field chip (select) | To, Mode, model | open | |
| Agent card | lead, teammate, subagent line | working, done, needs you (attention tint + "Needs you" badge), failed, queued; peeked (gold border); slim | Progress = tasks done / total, coloured by identity. |
| Team Controls | Pause, Resume, Stop | requested → accepted → applied / failed (blueprint 5.3) | The label changes to "Pausing…" until the runtime acknowledges. |
| Activity row | — | by status | Time in tabular numerals. |
| Status bar item | — | ok, running (static ring showing 6/8), failed | |
| Toast | done, needs you, failed | collapsed into bell | |
| Popover / menu | menu, flyout, dialog | open, with a sub-flyout open | `position: fixed`, so it is never clipped by a panel. |
| Start chip | — | — | |
| Plan step | agent, gate | — | |
| Peek | tab, card, tile | live, paused (window hidden), ended | |
| Queue item | needs you, finished, working | handled (moves to Finished) | |
| Palette row | command, panel, layout, jump, playbook | active (keyboard) | |
| Studio step row | agent, gate | dragging, invalid (error text under the row) | |

---

## 9. Keyboard model

Kaava must never steal keys that the shell or Claude Code expects (terminal parity is a gate). App shortcuts therefore use **Ctrl+Shift**, as Windows Terminal does. Plain Ctrl+letter always goes to the PTY. Kaava ships no default **Ctrl+Alt** shortcuts, because Windows Terminal uses Ctrl+Alt+1…9 for tabs. **Split panes are the one exception to Ctrl+Shift:** they use Windows Terminal's own pane keys (Alt+Arrow, Alt+Shift+…), so the habit carries over, and the arrows are taken only while a split is open.

| Keys | Action | In terminal? |
|---|---|---|
| **Ctrl+Shift+K** | **Command palette** | always |
| Ctrl+Shift+P | Command palette (alias; the same key opens Windows Terminal's palette) | always |
| Ctrl+K | **Not bound by Kaava.** It reaches the shell (readline/PSReadLine kill-line), exactly as in Windows Terminal. | goes to the PTY |
| Ctrl+Shift+Enter | Summon / dismiss the team message field | always |
| Ctrl+Shift+S | Start (summons the team field with Start open) | always |
| Ctrl+Shift+I | Insert panel | always |
| Ctrl+Shift+Y | Strategy Studio | always |
| Ctrl+Shift+J | Attention queue / jump to the next item | always |
| (none) | Layout presets Focus / Dev / Agents / Custom | no default keys. Bind your own in Customize → Layout & panels → Bind keys to presets… |
| Ctrl+1…9 | Switch to project 1…9 | chrome only |
| Ctrl+Q | Quit Kaava… (Keep sessions running, or End all sessions and quit) | chrome only: in the terminal it reaches the PTY (XON), as in Windows Terminal |
| Ctrl+Tab / Ctrl+Shift+Tab | Next / previous session tab | always (Windows Terminal parity) |
| **Alt+←↑→↓** | Move the keyboard to the nearest split pane in that direction, skipping Watch-only panes | **only while split**; otherwise it reaches the PTY. Windows Terminal's own move-focus key |
| Alt+Shift+Plus / Alt+Shift+Minus | Split side by side / stacked; pressed again, add a pane (Plus: three columns, then the grid; Minus: One + two, then the grid); the other key switches the arrangement | always (Windows Terminal's split-pane keys) |
| Alt+1…4 | Put the current tab in that pane (swapping with the session there) | **only while split**; otherwise it reaches the PTY (readline's and PSReadLine's digit-argument). Windows Terminal binds no Alt+digit |
| Alt+Shift+←↑→↓ | Resize the typing pane (not in the prototype) | only while split (Windows Terminal's resize-pane keys) |
| (none) | Watch only, Build Map | palette rows; no default keys |
| Esc | Close the top layer: overlay, then the task detail, then the Build Map, then Studio, then the team field. Focus returns to the input owner. | Esc is only taken when a Kaava layer is open; otherwise it reaches the PTY |
| F6 | Cycle sidebar → work → rail → status bar | always |

**Why not Ctrl+Alt+Arrow for panes.** Windows Terminal 1.25's own `defaults.json` binds `ctrl+alt+left` to *move focus to the previous pane* (`Terminal.MoveFocusPrevious`); Kaava ships no Ctrl+Alt keys (above); and some Intel graphics drivers use Ctrl+Alt+Arrow to rotate the screen. **Alt+Arrow** is exactly Windows Terminal's pane-focus key (`Terminal.MoveFocusLeft` and so on), so it does what WT users expect.

**The palette** groups results as **Insert panel · Start · Layout · Jump to · Playbooks · Commands**. Use ↑↓ to move, Enter to choose, Esc to close. Each row shows its shortcut, or "no key bound", so the palette also teaches the keys. "Start" holds the five Start shapes, "Start: custom…", and "Message the team…". "Jump to" lists "needs you" items first. Typing filters across all groups. A prefix narrows the mode: `>` commands, `@` sessions, `#` projects. Every surface hidden by default (principle 3) has a palette row. All shortcuts can be rebound in Customize. Conflicts with the PTY and with Windows Terminal's defaults are flagged when you bind (blueprint 2.3).

**Focus contract:** opening a toast, an alert or Peek **never** moves focus. Closing any overlay moves focus back to the input owner: the team field while it is summoned, otherwise the typing pane (when split) or the terminal.

---

## 10. Accessibility

**Contrast targets:** WCAG AA. Text and status text ≥ 4.5:1. Focus rings, icons and control boundaries ≥ 3:1 (1.4.11). The ratios come from `tools/build_tokens.py`, which checks each colour against every UI surface (canvas, chrome, surface 1–3, hover, selected, and since the second polish pass the lit end of the selected fill, `surface.selectedHi`) and reports the worst case; it also checks the quiet gold button hovered. **Re-checked 2026-11-23 for round 2** (tokens v0.3.0). The script now also checks the lit-row tints (the status colour, primary and secondary text on each), the solid badges, the edge and folder colours at 3:1, the new `status.review`, and every ANSI colour at the unfocused-pane opacity. **0 pairs fail.**

| Pair (worst surface) | Dark | Light |
|---|---|---|
| Primary text | 12.48 | 12.16 |
| Secondary text | 6.94 | 6.04 |
| Muted text (timestamps, hints) | 4.83 | 5.05 |
| Gold text (`text.accent`) | 10.71 | 5.09 |
| Status: working / done / needs you / failed | 7.13 / 9.32 / 7.61 / 5.59 | 4.72 / 5.00 / 4.99 / 5.18 |
| Status: in review (`status.review`) | 7.20 | 5.67 |
| Needs-you row (`attentionRow`): coral / primary / secondary text | 6.72 / 11.01 / 6.12 | 5.04 / 12.29 / 6.11 |
| Failed row (`errorRow`): red / primary / secondary | 5.48 / 12.23 / 6.80 | 5.18 / 12.18 / 6.05 |
| Done badge (green on `doneRow`) | 8.32 | 5.15 |
| Solid badges: "Needs you" / "Failed" text on fill | 9.09 / 6.68 | 6.56 / 6.81 |
| Row edge and folder colour, worst of surface.1 and its row (3:1) | 5.48 | 5.04 |
| Unfocused split pane: every ANSI colour at 0.86 opacity | min 4.57 (brightBlack) | min 4.55 (brightBlack) |
| Focus ring (3:1) | 10.71 | 4.28 |
| Gold accent as icon or border (3:1) | 7.67 | 3.36 |
| Input boundary `border.strong` (3:1) | 3.69 | 3.44 |
| Solid gold button text | 9.17 | 7.24 |
| Quiet gold button text | 9.24 | 5.30 |
| Terminal, all 16 ANSI colours + foreground on the terminal background | min 5.81 (brightBlack) | min 5.71 (brightBlack) |

All pass. `brightBlack` (dim text) is kept at AA on purpose; most terminal themes fail there.

**Focus visibility:**

- A 2px `focus` ring with a 2px offset on every focusable element, `:focus-visible` only.
- The gold frame on the terminal shows which pane takes input, and it doesn't depend on colour alone: the inactive pane has no frame.

**Other requirements:**

- **Status never relies on colour.** Each one has a glyph shape and a word (§7). The sidebar shows the word; the collapsed sidebar keeps the glyph shape and puts the word in the tooltip and accessible name (§7a). Muted text is never placed on a lit row.
- **The input owner never relies on colour either:** the typing pane has the gold frame *and* a "Typing here" label, and a Watch-only pane has a dashed "Watch only" badge (§7b).
- Live regions: the toast is `role="status"` (polite); the queue is a dialog.
- Menus use the menu / menuitem / menuitemradio / menuitemcheckbox roles; tabs use tablist / tab.
- Every icon-only button has an `aria-label` and a tooltip that includes its shortcut.
- **Smallest UI text is 12px.** Mini screens (Peek and tiles) render at 11.5px; they are pictures, not UI text.
- **Reduced motion:** every duration becomes 0, and the arrival ring, the project-row pulse, the Done / Failed highlight and the caret blink are off. The steady state appears at once.
- **Forced colors / high contrast:** borders become `CanvasText`, the gold frame becomes `Highlight`, and status glyphs keep their shapes. To build.
- Hit targets are ≥ 24×24 (WCAG 2.5.8). The main controls are 32–42px.

---

## 11. Motion and effects budget

| Rule | Budget |
|---|---|
| **Idle frames** | **0 fps** from the chrome when nothing changes. The one exception is the caret blink: xterm's blink (530ms steps), stopped when the window loses focus. The prototype stops it after 6 blinks to show that it can be bounded. |
| Allowed animated properties | `opacity` and `transform` only (compositor-only). State transitions (hover, press, selection) on colour, background colour, border colour and box-shadow, at most 120ms (`dur.fast`, 0 under reduced motion), on chrome controls only; nothing transitions on the terminal panel. |
| Durations | fast 120ms (hover, press, exits) · base 180ms (menus, popovers, Peek, toast) · slow 240ms (Studio sheet). Entrances use exponential ease-out; exits are faster than entrances. |
| Layout changes | **Instant.** Preset switches, panel resizes, the rail collapsing and the team field appearing are never animated, because animating them would reflow the terminal every frame. |
| Infinite animations | **None.** No spinners that rotate forever (the tests ring is a static fraction), no shimmer, no pulsing dots, no animated gradients or backgrounds. |
| Event-driven emphasis | Needs you: a ring on the project row, the session tab and the pill glyph plays **twice (2 × 700ms, `dur.pulse`, opacity only), then stops**; the row stays lit without motion. Done / Failed: **one** 900ms highlight (`dur.highlight`). Build Map: one highlight on changed cards. The toast rises once. |
| Split view | Unfocused panes use a static opacity (`effect.paneDim`). Moving the keyboard between panes is instant. |
| Build Map | Static. Redrawn only on events: a plan-file change (file watcher), a task event, a click, a scrub. Scrubbing redraws once per input event, with no tweening. |
| Blur | **None.** No `backdrop-filter` anywhere. The palette scrim is a flat 45% tint. |
| Glow and gradient | **Static only.** One gold frame on the panel that owns input (`shadow.activePanel`, with a vertical offset). A gold wash on the terminal title strip. The warm corner light in the sidebar is painted once and can be turned off. Since the second polish pass (the user: "it feels flat"), the selected things are lit gold: the current project, tab, rail card, Terminal view, pressed preset and the empty state's tile take the selected fill (`surface.selectedHi` to `surface.selected`, text checked on both), a warm top edge (`edge.gold`) and a short gold light under them (`shadow.glow`, or a smaller one from `accent.glow` where the row is too short), always offset down, never a halo; Customize, the header's one gold control, glows the same way. The sidebar and the rail are tonal planes: a shade lighter at the top (surface 2 to 1, surface 3 to 2). **Third pass ("still flat" at a glance):** the terminal panel's frame is luminous, a 2px gold ring (`frame.hi` at its top and bottom edges and corners, `frame.lo` along the sides) with a warm outer glow (`shadow.frame`), drawn by the stage's pseudo-element under the panel, so nothing of it is in the terminal's layer; the current tab, project, rail card, Terminal view and Customize take the same gold as their border. The canvas has one static light on the app root (`canvasLight`: warm gold at the top centre, over the header), and the sidebar's corner light is now a blue-violet pool over the warm light (`ambient`); Ambient off removes both. The surfaces step further apart (chrome, surface 1–3, hover, borders), titles are bold (`fontWeight.bold`), and agent avatars are larger lit discs of their identity colour. |
| Shadows | Neutral levels, all with vertical offset: controls (`shadow.1`: buttons, tabs, the pill), cards (`shadow.raised`: rail cards), floating planes (`shadow.2`: the rail), and the top plane (`shadow.3`: popovers, menus, the toast). Every raised surface has a 1px lit top edge (`edge.highlight`); a pressed control sinks (`shadow.pressed`); the layout switcher is a sunken well. Shadows and gradients are on chrome only, never on the terminal panel or the xterm canvas. |
| Live previews | Peek ≤ 4 fps while open. Preview grid ≤ 2 fps per tile. Both are 0 when hidden, minimised or scrolled away. |
| Status updates | Batched to at most 4 UI updates/s per project. Counters update in place, with no count-up animation. |
| Reduced motion | All durations become 0; the arrival ring, row pulse, highlights and caret blink are off. |

**How to check:** a soak test with 20 sessions and 5 teammates working, where the Performance panel should show no recurring animation frames from the chrome. This becomes a test in the performance work (roadmap gates G1 and G7).

---

## 12. Light theme

**Ivory / Navy / Gold** (blueprint 9, "launch-ready light option"):

- Ivory and stone chrome (`#f2ede2`, `#f7f3ea`, `#fdfbf6`).
- Navy text (`#15213b`).
- Darker gold for text and icons (`#7a5512`, `#9c7020`), so they pass on ivory.
- A brighter gold fill (`#d4a84a`) with navy text for the solid button.
- Status colours are darkened to pass AA on ivory.

**Terminal colours** (Customize, Appearance; the user's decision, 2026-11-24):
- **Match theme** (the default): the light terminal palette (`themes.light.terminal`) in the light theme, the dark one in dark; Auto follows Windows. Both palettes are checked by `build_tokens.py`: the foreground and all 16 ANSI colours at 4.5:1 on the background, also at `fx.paneDim`, the cursor at 3:1, and the panel's `surface.terminal` equal to the terminal's background (no seam). In the light palette the white slots are the strong text and black is the background's family, as the dark palette's black is its background's, so PowerShell's numbers and types (bright white, white) stay readable.
- **Always dark**: the dark palette in every theme.
- **Windows Terminal's scheme**: the scheme of the profile the font comes from, read-only (`colorScheme`, layered as WT layers it; the user's `schemes`, then WT's built-in schemes, embedded; Campbell when none is named or found). Customize says which scheme and where it came from.

The terminal panel and the split panes take the terminal's colours: class `k-dark` (the dark tokens) or `k-light` (the light tokens) on the panel, and a Windows Terminal scheme's background. **Claude Code draws in its own colours**, which Kaava never changes: the first time the terminal turns light with a Claude session open, a hint says to run `/theme` in Claude and pick a light theme, until dismissed.

**Dark islands.** The preview tiles, the diff and the Peek screen stay dark in the light theme (class `k-dark`, which re-applies the dark tokens inside them, so their gold title, borders and dim text stay correct).

Theme options: **Dark · Light · Auto**, the last following the OS (`data-theme="auto"`). The layout and meaning never change with the theme (blueprint A3).

The Teal/Cyan theme (the "Noir Teal" mockup) is a later theme slot. It needs only a new `themes.*` block in `tokens.json`; the components already read semantic tokens.

---

## 12a. Typography

**UI font: Segoe UI Variable.** It is native on Windows 11, so there is nothing to ship or download, and it has the best ClearType rendering on Windows. The token `font.ui` is:

```
"Segoe UI Variable Text", "Segoe UI Variable", "Segoe UI", system-ui, "Inter", sans-serif
```

Segoe UI covers Windows 10, `system-ui` covers anything else, and Inter is used only if it is already installed. No web font is loaded, so the prototype makes **no network requests** and works fully offline. `font.features` is `normal` (no stylistic sets). Counters, times and fractions opt in to `font-variant-numeric: tabular-nums`.

**Terminal font and size: the user's Windows Terminal profile.** Parity with Windows Terminal is a gate, and the user already picked a face and size there. Kaava reads them; it does not ask again.

- **Where:** WT's `settings.json`, from the first that exists:
  1. `%LOCALAPPDATA%\Packages\Microsoft.WindowsTerminal_8wekyb3d8bbwe\LocalState\settings.json` (Store install);
  2. `…\Microsoft.WindowsTerminalPreview_8wekyb3d8bbwe\LocalState\settings.json` (Preview);
  3. `%LOCALAPPDATA%\Microsoft\Windows Terminal\settings.json` (unpackaged).
- **Read-only, always.** Kaava opens the file for reading only and **never writes to it**, not even to add a Kaava profile. It parses JSONC (comments and trailing commas allowed).
- **What:** the profile that matches the session's shell (by `commandline` or `source`, for example PowerShell 7 or Git Bash). If none matches, the `defaultProfile`. Values are layered as WT layers them: `profiles.defaults`, then the profile. Kaava reads:
  - `font.face`, and the legacy `fontFace`;
  - `font.size` in points, and the legacy `fontSize`, converted to px at 96 dpi (12pt = 16px) and then scaled by the OS like the rest of the UI;
  - `font.weight`;
  - `font.cellHeight` for line height, when set.
- **When:** at startup and whenever Kaava's window gets focus (as built: no file watcher and no polling, so "idle costs nothing"; a font changed in WT applies when the user comes back to Kaava). A change re-measures the terminal once.
- **Line height:** WT's: the font's own height (1.0) unless the profile sets `font.cellHeight`. Not the prototype's 1.4, which would show about 30 % fewer rows than WT in the same window (the look plan's Decision 6).
- **Fallback:** if the file is missing, unreadable or has no font set, the terminal uses `font.mono` **Cascadia Mono** (WT's own default) at **12pt (16px)**, WT's own default size, and line height **1.0**. The prototype's HTML terminal shows 15px / 1.4: those are a picture's values, not the live terminal's.
- **Shown to the user:** Customize → Appearance → **Terminal font: "Windows Terminal"**. Opening it shows the resolved face and size ("Cascadia Mono · 12pt, from your PowerShell profile") and an optional Kaava-only override. An override is stored in Kaava's settings, never in WT's.

Diffs, file names and the Peek screens use `font.mono` at their own fixed sizes (13px, 12.5px, 11.5px), not the WT size, because they are pictures of output rather than the live terminal.

---

## 13. Out of scope for now

- Providers other than Claude: Gemini, Codex and DeepSeek sessions, the Agent Mesh cross-provider UI, provider logos. Identity colours and role glyphs are ready for them.
- Mission Control, the full Agent Room, Usage Hub and Review Packet screens. They are reachable as destinations, but their design comes later. (The usage segment, its popover and Customize → Usage are designed in §2; the Usage Hub's history and charts are not.)
- The Strategy Studio visual graph editor. Studio is the compact list editor described here.
- Pop out, multi-monitor and pinned floating panels. Only Tab, Split and Float are designed.
- Sound design, OS notification wording, the mobile companion.
- Onboarding and empty project states beyond the inspector empty state.
- Custom theme editor UI (Accent, Density and Ambient appear only as menu rows).
- The "Bind keys to presets…" dialog and the terminal-font override dialog. They appear only as menu rows.
- **Collision detection and worktree creation.** §7c designs only the visuals and the interaction. Detection waits for the Spy transcript tailing, and worktrees for the repo-safety research.
- Merging an isolated session's branch back (the Review Packet).
- Drag handles for resizing panes, and moving panes between projects.
- Editing the plan from the Build Map. The map is read-only; the plan is the lead agent's.
- The compact Build Map panel (listed in Insert panel only).
- Building any of this in `apps/desktop`. This is the spec; the build follows the Phase 0 decision.

### As built in the app (Phase 0, the Kaava look)

Rendered, with today's data (`docs/plans/2026-11-24-kaava-look.md` has each task's notes and the gates):

- the tokens (dark, light, auto) generated from `tokens.json`, and the S01 shell: Kaava's own title bar with Windows' caption buttons (Alt+Space and a right-click on the bar open the system menu), the Workspaces sidebar with project states (§7a), the header with the status pill and Customize (Appearance, Layout & panels), the tab row with state glyphs and agent icons, the terminal panel with its strip, the agent rail (session cards and recent activity), the status bar with the layout switcher;
- **Focus** and **Agents** (Dev waits for the inspector's data);
- the four alert surfaces of §7 and the bell; "Needs you" read from Claude Code's terminal signals, read-only;
- the keys of §9 this step needs (Ctrl+Tab, Ctrl+Shift+J, Alt+Shift+Plus / Minus, Alt+Arrow while split);
- **the split** (§7b: two to four panes, side by side, stacked, One + two, three columns and the grid; one typing pane, Watch only; swapping by drag, Show in pane N, Alt+1…4 and the pane's picker; terminal chips, kept with the layout);
- the terminal in the user's Windows Terminal font and size (§12a), and its colours: Match theme, Always dark, or Windows Terminal's scheme (§12);
- the comparison page, `docs/design/compare/index.html`: the app against the prototype, as counts over time.

Not rendered yet: the destinations (Mission Control, Agent Room, Strategy Studio, Agent Mesh, Settings), the other session views, the command palette, Peek and the preview grid, the team message field, the per-project arrangement, the checkout chip, Isolate and the collision banner (§7c), the Build Map (§7d), Dev, the Snap Layouts flyout on the maximize button. Each waits for the data or the research the plan's "Deferred" table names.

### As built in the app (Phase 1, persistence and recovery)

Rendered (`docs/plans/2026-11-25-phase1-persistence-recovery.md` has each task's notes and the gates):

- **A relaunch:**
  - The window comes back where it was: monitor, size, maximized. It is shown once, already placed.
  - The tabs, their order and projects, and the split come back.
  - Each shell continues under its old screen, after a grey `[Restored <date time>]` line; the strip says "Saved <time>".
  - Claude tabs come back ended, with their last screen.
- **Restore modes** (Customize): Nothing, Tabs, Tabs and screens. Also in Customize: **Clear saved screens…**, which asks first.
- **A tab's ⋯ menu:** **Don't save this tab's screen** and **Clear this tab's saved screen**.
- **An ended Claude tab's strip:**
  - **Resume** when the tab is linked to its conversation; one click when the folder is the tab's own, otherwise it asks.
  - **Choose conversation…** when it isn't linked.
  - **Brief**: a panel with the last prompt, the call in flight, the files touched, and git since the tab started (branch, commits, diffstat, status). It shows only the sections that have something in them.
- **Resume's refusals:**
  - live in another Kaava tab: that tab opens;
  - live elsewhere: it offers **Fork**;
  - the folder is gone: it offers the start folder;
  - no transcript: the brief opens.
- **After a Resume** the fresh tab sits right after the old one. The old one is labelled **Before ·** and is read-only, with **Dismiss**.
- **The Claude card** says "Conversation saved" when the tab is linked and "Not linked" when it isn't. An unlinked tab's accessible name ends ", not linked".
- **The + menu's New isolated session:** Claude Code in its own worktree (`claude --worktree <name>`), and the tab shows the worktree marker and the branch.
- **The split and preset** are kept per project.

Not rendered yet:
- the before view placed in the split beside the resumed tab (it stays a tab);
- the "permission prompt" reason on the Needs-you line;
- alerts that survive a relaunch (D17);
- resuming an isolated session into its repository's project (the plan's "Deferred").

---

## 14. Decided

The user's decisions (2026-11-23). They are final and are applied throughout this spec, the tokens and the prototype. The guiding principle behind them is principle 3: *calm by default, power one click away.*

| # | Topic | Decision | Where it shows |
|---|---|---|---|
| 1 | Ctrl+K | **Ctrl+K inside the terminal goes to the shell** (kill-line), as in Windows Terminal. Kaava never binds plain Ctrl+K. The palette is **Ctrl+Shift+K**, with **Ctrl+Shift+P** as an alias. | §9; the top-bar Search hint reads `Ctrl Shift K` |
| 2 | Composer | **No composer by default.** You type into the terminal. The team message field (routing chips + "Message the team") appears only when summoned: the **Message team** button in the terminal strip, or **Ctrl+Shift+Enter**. Start chips are reachable from the summoned field and from the palette. | §3, §5, §9 |
| 3 | UI font | **Segoe UI Variable** (native; nothing to ship). Fallbacks: Segoe UI, system-ui, then Inter. The Google Fonts dependency is removed, so the prototype is fully offline. | §12a, `font.ui` |
| 4 | Terminal font and size | **Follow the user's Windows Terminal profile**, read read-only from WT's `settings.json` at runtime; Kaava never writes there. Fallback: Cascadia Mono 12pt (16px), line height 1.0 as WT (the look plan, Decision 6; the prototype shows 15px / 1.4). | §12a, `font.mono`, `fontSize.terminal`, `lineHeight.terminal` |
| 5 | "Needs you" colour | **Coral-orange** (`status.attention`), distinct from the gold accent. | §7 |
| 6 | Default preset | **New projects open in Agents** (terminal + agent rail); round 2 changed this from Focus. Focus and Dev are one click away in the status-bar switcher. The prototype opens in Agents. | §1, §2, §4 |
| 7 | Preview grid | **Off by default** in Agents. The Previews button turns it on. | §4, §6 |
| 8 | Ambient light | **Keep the static warm corner light.** Painted once, can be turned off in Customize → Appearance. (Polish 3: a blue-violet pool now sits over it in the lower left, and the canvas has a static gold light at the top centre; the same switch turns both off.) | §3, §11 |
| 9 | Layout shortcuts | **No default global shortcuts for presets**, so Windows Terminal's Ctrl+Alt+n keeps working. Presets switch from the compact status-bar switcher, Customize → Layout & panels, and the palette. Users bind their own keys in **Customize → Layout & panels → Bind keys to presets…** | §4, §9 |

**Round 2** (the user's feedback on the prototype, 2026-11-23):

| # | Topic | Decision | Where it shows |
|---|---|---|---|
| 10 | Project alerts | Project folders change colour and carry a word: **Needs you** (coral; pulses twice, then stays lit with a tint, a coral edge and a badge), **Failed** (red), **Done** (green, until visited), **Working** (blue, steady), **Idle** (nothing). | §7a |
| 11 | Status precedence | **needs you > failed > done > working > idle** sets a row's colour. The status line lists every count in that order ("2 need you · 1 done"). | §7a |
| 12 | Acknowledgement | Visiting a project acknowledges its Done and Failed alerts and turns off its Needs-you tint. The Needs-you badge stays until the agent is answered. A session's state stays visible where the session is. | §7a |
| 13 | Split view | 2–4 panes. One types (gold frame and "Typing here"); the others stay live, dimmed to 0.86. Any pane can be Watch only. Saved per project. | §7b |
| 14 | Pane focus key | **Alt+Arrow**, Windows Terminal's own pane key, only while split. Ctrl+Alt+Arrow was suggested, but Windows Terminal binds Ctrl+Alt+Left and Kaava takes no Ctrl+Alt keys, so, as the brief asked, a safe binding was picked. | §9 |
| 15 | Isolation and collisions | Isolated sessions run in their own worktree ("own copy · branch"). Two shared sessions editing one file get a calm banner in both panes with **Isolate this session** and **Pause one**. Design only: detection comes from read-only transcript tailing (Spy), worktrees from the Phase 0 repo-safety research. | §7c |
| 16 | Build Map | Mission Control → Build Map, with a header chip ("Phase 2/4 · 6/10"): phases, tasks, dependencies, a scrubbable timeline and plan revisions. Counts only, never percentages. Read-only from the lead's plan file, git and test results. | §7d |

**Round 2, resolved** (approved by the user, 2026-11-23):

| # | Topic | Decision | Where it shows |
|---|---|---|---|
| 17 | Isolating a running session | Start a **fresh session in the new worktree**, handed a **recovery brief** of what the old session was doing (the session-recovery feature). Keep the old session viewable. Revisit after the Claude Code sessions research, in case resuming across folders becomes possible. | §7c |
| 18 | Failed toasts | **Fold into the bell after about 8 s**, like Done. The project's red Failed badge stays until the project is visited, so a failure is never missed. | §7, §7a |
| 19 | Plan file | **`docs/BUILD-PLAN.md`** in each project, with a fenced JSON block that the lead agent keeps current. A **"Create a build plan"** playbook step sets one up for existing projects. | §7d |

---

## Appendix: measured colours

Sampled from the base mockup (1672×941) with Pillow: the median of a flat region, or the most common hue in a stroke. The JSON `$description` fields record each value as measured and adjusted.

| Role | Measured | Token |
|---|---|---|
| Panel gutters | `#010814` | `bg.canvas #020914` |
| Top / status bar | `#071326` / `#060f1f` | `bg.chrome #071224` |
| Sidebar / rail | `#0a1324` / `#0a1529` | `surface.1 #0a1426` |
| Composer / cards | `#101b2e` / `#0d182c` | `surface.2 #0e192e` |
| Terminal body | `#071227` | `surface.terminal #071227` |
| Gold frame stroke | `#d2ae5a` | `accent.base #d6b25e` (the app's existing accent) |
| Gold title text | `#fcea90` | `text.accent #f0d48c` (toned down) |
| Logo amber | `#b4843c` | `accent.deep #b4843c` |
| Selected nav fill | `#2e2620` | `surface.selected #2a2318` |
| Status green | `#00ea90` | `status.done #34e39c` |
| Progress blue / amber / violet / teal | `#36b4fc` / `#f6ae48` / `#9666f0` / `#18e4c0` | identity 3 / 2 / 1 / 4 |
| Terminal "Claude Code" pink, summary lime | `#e49cf0` / `#aefc6c` | `brightMagenta` / `brightGreen` |

## Appendix: full contrast report

Output of `python docs/design/tools/build_tokens.py` (2026-11-23, tokens v0.3.0). Each row is the ratio of the colour against each UI surface; the last column is the worst case and the verdict. Under each theme: the terminal colours, the unfocused-pane check, and the alert-state rows and badges (§7a).
#### Dark (Navy Gold)

| foreground | min | canvas | chrome | 1 | 2 | 3 | hover | selected | worst |
|---|---|---|---|---|---|---|---|---|---|
| text.primary `#ede6d6` | 4.5 | 16.06 | 15.07 | 14.80 | 14.11 | 13.39 | 12.48 | 12.49 | **12.48** pass |
| text.secondary `#a4aec0` | 4.5 | 8.93 | 8.38 | 8.23 | 7.85 | 7.45 | 6.94 | 6.95 | **6.94** pass |
| text.muted `#8590a6` | 4.5 | 6.22 | 5.83 | 5.73 | 5.46 | 5.18 | 4.83 | 4.84 | **4.83** pass |
| text.accent `#f0d48c` | 4.5 | 13.79 | 12.94 | 12.71 | 12.11 | 11.50 | 10.71 | 10.73 | **10.71** pass |
| status.working `#5cb8f7` | 4.5 | 9.18 | 8.61 | 8.46 | 8.06 | 7.66 | 7.13 | 7.14 | **7.13** pass |
| status.done `#34e39c` | 4.5 | 11.99 | 11.25 | 11.06 | 10.54 | 10.00 | 9.32 | 9.33 | **9.32** pass |
| status.attention `#ff9e5e` | 4.5 | 9.80 | 9.19 | 9.03 | 8.61 | 8.17 | 7.61 | 7.62 | **7.61** pass |
| status.error `#ff6b6b` | 4.5 | 7.19 | 6.75 | 6.63 | 6.32 | 6.00 | 5.59 | 5.60 | **5.59** pass |
| status.review `#b9a3ff` | 4.5 | 9.27 | 8.69 | 8.54 | 8.14 | 7.73 | 7.20 | 7.21 | **7.20** pass |
| focus `#f0d48c` | 3.0 | 13.79 | 12.94 | 12.71 | 12.11 | 11.50 | 10.71 | 10.73 | **10.71** pass |
| accent.base `#d6b25e` | 3.0 | 9.88 | 9.27 | 9.11 | 8.68 | 8.24 | 7.67 | 7.68 | **7.67** pass |
| border.strong `#6b7c9e` | 3.0 | 4.76 | 4.46 | 4.38 | 4.18 | 3.97 | 3.69 | 3.70 | **3.69** pass |

Solid gold button: text.onAccent on accent.fill = **9.17** pass (4.5)
Quiet gold button: text.accent on accent.quiet = **9.24** pass (4.5)
Quiet gold button: text.primary on accent.quiet = **10.76**

Terminal on `#071227` (4.5 each): foreground 14.06, red 6.73, green 11.21, yellow 10.94, blue 7.83, magenta 7.09, cyan 11.81, white 12.36, brightBlack 5.81, brightRed 8.57, brightGreen 13.46, brightYellow 13.80, brightBlue 10.51, brightMagenta 9.90, brightCyan 14.20, brightWhite 18.67
Unfocused split pane, screen at 0.86 opacity: worst is brightBlack **4.57** pass (4.5)

| row | status text (4.5) | primary (4.5) | secondary (4.5) | status as edge / folder vs surface.1 and row (3) |
|---|---|---|---|---|
| attentionRow `#342b30` | 6.72 | 11.01 | 6.12 | 6.72 pass |
| errorRow `#2f2130` | 5.48 | 12.23 | 6.80 | 5.48 pass |
| doneRow `#103137` | 8.32 | 11.14 | 6.19 | 8.32 pass |
Needs you badge: status.onAttention on status.attention = **9.09** pass (4.5)
Failed badge: status.onError on status.error = **6.68** pass (4.5)
Done badge: status.done on status.doneRow = **8.32** pass (4.5)

#### Light (Ivory / Navy / Gold)

| foreground | min | canvas | chrome | 1 | 2 | 3 | hover | selected | worst |
|---|---|---|---|---|---|---|---|---|---|
| text.primary `#15213b` | 4.5 | 12.16 | 13.70 | 14.45 | 15.47 | 16.00 | 12.75 | 12.43 | **12.16** pass |
| text.secondary `#45516b` | 4.5 | 6.04 | 6.81 | 7.18 | 7.68 | 7.95 | 6.33 | 6.18 | **6.04** pass |
| text.muted `#525c78` | 4.5 | 5.05 | 5.69 | 6.00 | 6.42 | 6.64 | 5.29 | 5.16 | **5.05** pass |
| text.accent `#7a5512` | 4.5 | 5.09 | 5.74 | 6.05 | 6.48 | 6.70 | 5.34 | 5.20 | **5.09** pass |
| status.working `#1a62ab` | 4.5 | 4.72 | 5.32 | 5.61 | 6.01 | 6.21 | 4.95 | 4.83 | **4.72** pass |
| status.done `#0b6b41` | 4.5 | 5.00 | 5.63 | 5.94 | 6.36 | 6.58 | 5.24 | 5.11 | **5.00** pass |
| status.attention `#9c4210` | 4.5 | 4.99 | 5.62 | 5.93 | 6.34 | 6.56 | 5.23 | 5.10 | **4.99** pass |
| status.error `#ab2833` | 4.5 | 5.18 | 5.83 | 6.15 | 6.59 | 6.81 | 5.43 | 5.29 | **5.18** pass |
| status.review `#5a3fb5` | 4.5 | 5.67 | 6.39 | 6.74 | 7.22 | 7.47 | 5.95 | 5.80 | **5.67** pass |
| focus `#8a5f10` | 3.0 | 4.28 | 4.83 | 5.09 | 5.45 | 5.64 | 4.49 | 4.38 | **4.28** pass |
| accent.base `#9c7020` | 3.0 | 3.36 | 3.79 | 3.99 | 4.27 | 4.42 | 3.52 | 3.43 | **3.36** pass |
| border.strong `#82755b` | 3.0 | 3.44 | 3.87 | 4.08 | 4.37 | 4.52 | 3.60 | 3.51 | **3.44** pass |

Solid gold button: text.onAccent on accent.fill = **7.24** pass (4.5)
Quiet gold button: text.accent on accent.quiet = **5.30** pass (4.5)
Quiet gold button: text.primary on accent.quiet = **12.67**

Terminal on `#0b1428` (4.5 each): foreground 13.82, red 6.61, green 11.02, yellow 10.75, blue 7.69, magenta 6.96, cyan 11.60, white 12.14, brightBlack 5.71, brightRed 8.42, brightGreen 13.22, brightYellow 13.56, brightBlue 10.32, brightMagenta 9.72, brightCyan 13.95, brightWhite 18.34
Unfocused split pane, screen at 0.86 opacity: worst is brightBlack **4.55** pass (4.5)

| row | status text (4.5) | primary (4.5) | secondary (4.5) | status as edge / folder vs surface.1 and row (3) |
|---|---|---|---|---|
| attentionRow `#f3decc` | 5.04 | 12.29 | 6.11 | 5.04 pass |
| errorRow `#f2dcd6` | 5.18 | 12.18 | 6.05 | 5.18 pass |
| doneRow `#dbe7d8` | 5.15 | 12.52 | 6.22 | 5.15 pass |
Needs you badge: status.onAttention on status.attention = **6.56** pass (4.5)
Failed badge: status.onError on status.error = **6.81** pass (4.5)
Done badge: status.done on status.doneRow = **5.15** pass (4.5)

0 failing pair(s)
