# Kaava design spec: S01 and the workspace around it

Status: **decisions recorded** (2026-11-23). The user's choices are in §14. This is the Phase 0 "Kaava look" step in `docs/ROADMAP.md`. Nothing here changes application code.

- Base design: `planning docs/mockups/ChatGPT Image Nov 22, 2026, 11_53_13 AM.png` (gold/amber Kaava).
- Tokens: `tokens.json` (source) and `tokens.css` (generated).
- Prototype: `prototype/index.html`. It is fully offline, with no web fonts and no network requests. Screenshots (8 shots at 1440×900, lossless WebP) are in `prototype/screenshots/`.
- Sources: the blueprint (sections 1, 2, 3, 6, 7 and 9 especially), the mockups, and the user's decisions recorded in this brief.

> The user's vision: *"work on multiple things at the same time from a shared workspace and be able to flip into projects and be alerted when agents are done and easily customize HOW you work in a visually pleasing place — and not run out of CPU when running a lot."*
>
> And the guiding principle: *"We don't want the IDE to be overwhelming either. Efficient, fast, useful, but has everything I wanted."*

---

## 1. Principles

Each principle answers one part of the vision. When two conflict, the earlier one wins.

1. **Idle costs nothing** (*"not run out of CPU"*). With nothing changing, the chrome draws zero frames. Effects are painted once, never animated in a loop. Off-screen previews stop. See §11. This is a gate, not a preference.
2. **The terminal is the work** (*"work on multiple things"*). S01 is a real PTY and always takes most of the screen. You type into it. Every other surface opens on demand and gives the space back afterwards (blueprint 1.2, 2.1).
3. **Calm by default, power one click away** (*"not overwhelming… but has everything I wanted"*). The default screen shows only what you need right now: the terminal, the status pill and a one-line status bar. Everything else (the team message field, the agent rail, the inspector, the preview grid, Start, Strategy Studio) stays **one click or one shortcut away**. It is never removed, and it is not on screen until you ask for it. New projects open in Focus. A feature has to earn a permanent pixel. Otherwise it lives behind Customize, the palette, or a small affordance where you would look for it. This is progressive disclosure, not hiding: every hidden surface has a visible way in, and the palette lists them all.
4. **Flip without losing your place** (*"flip into projects"*). Switching projects is one click or one key. It keeps each project's layout, tabs and scroll position, and restarts nothing. Agents in other projects keep running and stay visible as status.
5. **Calm, but you can't miss it** (*"be alerted when agents are done"*). Every "needs you" event shows in four places at once (§7). None of them takes focus, pulses forever or plays sound by default. Each alert waits until you deal with it.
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
│   ├─ Projects (binders): status dot + count or word ("3", "Review", "Done")
│   └─ Destinations: Mission Control · Agent Room · Strategy Studio · Agent Mesh · Settings
├─ Work column (the current project)
│   ├─ Header: breadcrumb (project ▾ / task id / task) · status pill · Customize
│   ├─ Session tabs: S01 Project Control Terminal · S02… · Shell · + · (Previews, Agents only) · Split · New Terminal
│   ├─ Stage: terminal (title strip has the "Message team" affordance), plus whatever the preset adds
│   └─ Team message field, ONLY WHEN SUMMONED: Start · To: · Mode: · Message the team… · model · mic · send · close
├─ Agent rail (Agents; slim in Dev; hidden in Focus): Lead, subagents, teammates · Team Controls · Recent Activity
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

**What the default screen shows** (principle 3). A new project opens in **Focus**: the terminal, the header with the status pill and Customize, the session tabs, a collapsed sidebar with status dots, and the status bar with the layout switcher. There is no composer, no rail and no preview grid. Each of those is one click away: **Message team** in the terminal strip, **Agents** or **Dev** in the status bar, and **Previews** in the Agents tab row.

**What changed from the mockups:**

- **The rail is Claude-only.** It shows the Lead (the S01 session), its native subagents (Explore, Plan…) and agent-team teammates. Gemini, Codex and DeepSeek are removed. Avatars use role glyphs and identity colours, not provider logos, so other providers can slot in later without a redesign.
- **The window controls are Windows caption buttons** (minimise, maximise, close) on the right, not macOS traffic lights. The "Pro" badge is dropped until there are tiers.
- **The launcher cards at the bottom of the teal mockup are not used.** They repeat the sidebar destinations. Team Controls and Recent Activity from that mockup are kept, in the rail.
- **Customize** keeps all eight rows from the base mockup. It adds the **Appearance** block from the 11_53_48 mockup: theme, accent, density, terminal font ("Windows Terminal", see §12a) and ambient light.
- **The mockups' permanent composer is dropped.** The team message field is summoned (§3).
- **The layout presets moved** from the sidebar to a compact switcher in the status bar. The sidebar only lists projects and destinations.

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
| Team message field | **hidden by default.** 60px tall, 10px above, only while summoned | Start · To · Mode · message · model · mic · send · close | Takes the gold frame while open. |
| Agent rail | 300px (260–420). 284px under 1600px. 52px slim | cards, Team Controls, Recent Activity | Rounded panel inset 8px, as in the mockup. Scrolls independently. |
| Status bar | 30px | build and session facts · layout switcher (right) | 12px text, the smallest UI size. |
| Toast | as wide as the rail, bottom right | one alert at a time | Over the rail in Agents. In Focus and Dev it sits bottom right over the stage, and moves above the team field when the field is open, so it never covers send. |

**Terminal panel title strip:** gold title "*Project* — Primary Project Controlling Terminal", then the role ("Orchestrator · agent team"), then a quiet **Message team** button (with its `Ctrl Shift Enter` hint where there is room; icon-only in Dev under 1600px), the worktree chip and a "⋯" menu. The PTY below uses the user's Windows Terminal font and size (§12a), falling back to Cascadia Mono, 15px / 1.4. The transcript in the prototype is styled HTML. In the app it is xterm output drawn with the `terminal.*` palette.

**The team message field and the one-input rule.** You type into the terminal: the real prompt is the PTY, and nothing else on screen takes text by default. The blueprint (2.3) allows one input owner at a time. The team field is how you message the whole team or one teammate without going through the Lead's prompt, and it appears **only when summoned**:

- **Summon:** the **Message team** button in the terminal title strip, **Ctrl+Shift+Enter**, the palette ("Message the team…"), or **Start** (Ctrl+Shift+S or a palette "Start: …" row), which summons the field with Start open.
- **While open:** the field takes focus and the gold frame. The terminal loses its frame, its caret dims, and the strip says "Typing goes to the team · Esc returns here". The **To / Mode / model** chips set routing and mode; they take no text.
- **Dismiss:** Enter sends and closes, and so do Esc, the close button and Ctrl+Shift+Enter again. Focus goes straight back to the terminal. The field never stays open as a second, competing text box.

---

## 4. Layout presets and customisation

| Preset | Default key | What shows | Rail | Sidebar |
|---|---|---|---|---|
| **Focus** (default for new projects) | none | Terminal only | hidden; the pill and toast still report | collapsed to 56px icons, with status dots on the project icons |
| **Dev** | none | Terminal + inspector (Changes / Code / Preview tabs), about 52/48 | slim 52px avatar strip; clicking an avatar opens Peek | full |
| **Agents** | none | Terminal + agent rail. The preview grid is **off by default**; the **Previews** button in the tab row adds it under the terminal | full | full |
| **Custom** | none | any saved arrangement (the prototype shows "Review day") | per layout | per layout |

**How customisation works:**

- **Switching.** There are three ways in, all one click or one command away:
  - the **compact switcher at the right of the status bar** (Focus · Dev · Agents, plus ▾ for Custom layouts and layout options);
  - **Customize → Layout & panels**;
  - the palette ("Layout: …").

  Switching is **instant, with no animation**. Animating panel widths would re-measure and reflow the terminal every frame. One resize at the end is cheaper and clearer.
- **No default shortcuts.** Windows Terminal uses Ctrl+Alt+1…9 to switch tabs, and that habit must keep working. So presets ship with no keys. **Customize → Layout & panels → Bind keys to presets…** lets you assign your own, and conflicts with the PTY and Windows Terminal habits are flagged (§9). The palette rows show "no key bound" until you bind one.
- **Remembered per project.** Each project keeps its last preset, panel sizes and inserted panels (`kaava.layout.<project>` in the prototype; SQLite in the app, roadmap Phase 1). New projects start in Focus. "Remember layout per project" can be turned off to use one global layout. "Reset *project* layout" returns to Focus.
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
| Idle / queued / paused | hollow ring | `#8590a6` | `#525c78` | "Queued", "Paused" |

"Needs you" is **coral-orange** (decided), not the brand gold, so an alert never looks like a selection. The bell badge, the pill's attention glyph, the "Review" chip and plan gates all use it.

**Four surfaces, one event.** When an agent in *any* project finishes or needs you:

1. **Toast** (bottom right; `role="status"`, polite live region). One at a time, with a count if more are waiting.
   - Never takes focus.
   - Rises once in 180ms; no pulsing.
   - "Done" toasts fold into the bell after 8s.
   - "Needs you" toasts **stay** until handled.
   - Actions: **View** (opens the queue at that item) and **Later** (keeps it in the queue). Nothing gets lost.
2. **Sidebar status dot and word** on the project row ("Review", "Done", "3"). In Focus the dot sits on the project icon. It clears once the work is seen.
3. **Status pill** in the header: "4 working · 1 needs review". It counts across projects. Clicking it opens the queue. When a new "needs you" arrives, the ring on the attention glyph **plays twice (700ms each) and then stops**; with reduced motion it doesn't play.
4. **Attention queue** (pill, bell, toast View, or Ctrl+Shift+J). A 420px popover:
   - tabs **Needs you · Finished · Working**;
   - items grouped "Needs you", then "Finished while you were away";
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

## 8. Component inventory

Every interactive component has **default, hover, focus-visible, active/pressed, disabled**. The extra states for each are listed below.

| Component | Variants | Extra states | Notes |
|---|---|---|---|
| Button | default, quiet (gold tint), solid (gold), ghost | loading (label stays, spinner replaces icon) | **One solid gold button per view at most.** |
| Icon button | 34×34 | with badge | Always has an `aria-label`. |
| Nav item (top) | — | current (gold outline and text) | |
| Project row | — | current; working, done, needs you, failed, idle; collapsed | Status shows as a word plus a dot, never colour alone. |
| Destination row | — | collapsed (icon only, with tooltip) | |
| Layout switcher (status bar) | Focus, Dev, Agents, ▾ (Custom + options) | pressed (gold text + accent outline) | 24px buttons in the 30px status bar. The only always-visible preset control. |
| Status pill | — | has-attention (ring plays twice on arrival) | |
| Session tab | — | selected (gold outline + tint), unseen-done dot, needs-you dot, dragging | Identity colour only on the tab glyph. |
| Terminal panel | — | input owner (gold frame), not owner (default border), disconnected / resumable (banner) | Disconnected state follows roadmap Phase 1 recovery. |
| Inspector | Changes, Code, Preview | empty ("No changes in s-024 yet"), loading (skeleton rows) | |
| Diff | — | hunk header, added, removed | Tints are status tints at 14%. |
| Team message field | — | hidden (default), summoned (gold frame, focused), sending | Summoned from the terminal strip button, Ctrl+Shift+Enter, Start or the palette. Esc dismisses. |
| "Message team" button (terminal strip) | label + key hint, icon-only | pressed while the field is open | Quiet ghost button; never solid. |
| Team field chip (select) | To, Mode, model | open | |
| Agent card | lead, teammate, subagent line | working, done, needs you (attention tint + "Needs review" chip), failed, queued; peeked (gold border); slim | Progress = tasks done / total, coloured by identity. |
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

Kaava must never steal keys that the shell or Claude Code expects (terminal parity is a gate). App shortcuts therefore use **Ctrl+Shift**, as Windows Terminal does. Plain Ctrl+letter always goes to the PTY. Kaava ships no default **Ctrl+Alt** shortcuts, because Windows Terminal uses Ctrl+Alt+1…9 for tabs.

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
| Ctrl+Tab / Ctrl+Shift+Tab | Next / previous session tab | always (Windows Terminal parity) |
| Esc | Close the top layer: overlay, then Studio, then the team field. Focus returns to the input owner. | Esc is only taken when a Kaava layer is open; otherwise it reaches the PTY |
| F6 | Cycle sidebar → work → rail → status bar | always |

**The palette** groups results as **Insert panel · Start · Layout · Jump to · Playbooks · Commands**. Use ↑↓ to move, Enter to choose, Esc to close. Each row shows its shortcut, or "no key bound", so the palette also teaches the keys. "Start" holds the five Start shapes, "Start: custom…", and "Message the team…". "Jump to" lists "needs you" items first. Typing filters across all groups. A prefix narrows the mode: `>` commands, `@` sessions, `#` projects. Every surface hidden by default (principle 3) has a palette row. All shortcuts can be rebound in Customize. Conflicts with the PTY and with Windows Terminal's defaults are flagged when you bind (blueprint 2.3).

**Focus contract:** opening a toast, an alert or Peek **never** moves focus. Closing any overlay moves focus back to the input owner: the team field while it is summoned, otherwise the terminal.

---

## 10. Accessibility

**Contrast targets:** WCAG AA. Text and status text ≥ 4.5:1. Focus rings, icons and control boundaries ≥ 3:1 (1.4.11). The ratios come from `tools/build_tokens.py`, which checks each colour against every UI surface (canvas, chrome, surface 1–3, hover, selected) and reports the worst case. **Re-checked 2026-11-23** after these decisions (tokens v0.2.0): the colours are unchanged, the new pieces use existing pairs (the status-bar switcher's pressed state is `text.accent` on `surface.selected`, and the "Typing goes to the team" note is `text.muted` on the terminal), and **0 pairs fail**.

| Pair (worst surface) | Dark | Light |
|---|---|---|
| Primary text | 12.48 | 12.16 |
| Secondary text | 6.94 | 6.04 |
| Muted text (timestamps, hints) | 4.83 | 5.05 |
| Gold text (`text.accent`) | 10.71 | 5.09 |
| Status: working / done / needs you / failed | 7.13 / 9.32 / 7.61 / 5.59 | 4.72 / 5.00 / 4.99 / 5.18 |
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

- **Status never relies on colour.** Each one has a glyph shape and a word (§7).
- Live regions: the toast is `role="status"` (polite); the queue is a dialog.
- Menus use the menu / menuitem / menuitemradio / menuitemcheckbox roles; tabs use tablist / tab.
- Every icon-only button has an `aria-label` and a tooltip that includes its shortcut.
- **Smallest UI text is 12px.** Mini screens (Peek and tiles) render at 11.5px; they are pictures, not UI text.
- **Reduced motion:** every duration becomes 0, and the arrival ring and caret blink are off.
- **Forced colors / high contrast:** borders become `CanvasText`, the gold frame becomes `Highlight`, and status glyphs keep their shapes. To build.
- Hit targets are ≥ 24×24 (WCAG 2.5.8). The main controls are 32–42px.

---

## 11. Motion and effects budget

| Rule | Budget |
|---|---|
| **Idle frames** | **0 fps** from the chrome when nothing changes. The one exception is the caret blink: xterm's blink (530ms steps), stopped when the window loses focus. The prototype stops it after 6 blinks to show that it can be bounded. |
| Allowed animated properties | `opacity` and `transform` only (compositor-only). Colour transitions on hover, at most 120ms. |
| Durations | fast 120ms (hover, press, exits) · base 180ms (menus, popovers, Peek, toast) · slow 240ms (Studio sheet). Entrances use exponential ease-out; exits are faster than entrances. |
| Layout changes | **Instant.** Preset switches, panel resizes, the rail collapsing and the team field appearing are never animated, because animating them would reflow the terminal every frame. |
| Infinite animations | **None.** No spinners that rotate forever (the tests ring is a static fraction), no shimmer, no pulsing dots, no animated gradients or backgrounds. |
| Event-driven emphasis | The "needs you" arrival ring plays **twice (2 × 700ms), then stops**. The toast rises once. |
| Blur | **None.** No `backdrop-filter` anywhere. The palette scrim is a flat 45% tint. |
| Glow and gradient | **Static only.** One gold frame on the panel that owns input (`shadow.activePanel`, with a vertical offset). A gold wash at 12% on the active tab and the terminal title strip. The warm corner light in the sidebar is painted once and can be turned off. |
| Shadows | Three neutral elevation levels (cards, popovers, toast/sheet), all with vertical offset. |
| Live previews | Peek ≤ 4 fps while open. Preview grid ≤ 2 fps per tile. Both are 0 when hidden, minimised or scrolled away. |
| Status updates | Batched to at most 4 UI updates/s per project. Counters update in place, with no count-up animation. |
| Reduced motion | All durations become 0; the arrival ring and caret blink are off. |

**How to check:** a soak test with 20 sessions and 5 teammates working, where the Performance panel should show no recurring animation frames from the chrome. This becomes a test in the performance work (roadmap gates G1 and G7).

---

## 12. Light theme

**Ivory / Navy / Gold** (blueprint 9, "launch-ready light option"):

- Ivory and stone chrome (`#f2ede2`, `#f7f3ea`, `#fdfbf6`).
- Navy text (`#15213b`).
- Darker gold for text and icons (`#7a5512`, `#9c7020`), so they pass on ivory.
- A brighter gold fill (`#d4a84a`) with navy text for the solid button.
- Status colours are darkened to pass AA on ivory.

**Dark islands.** The terminal **stays dark** in the light theme, as do the preview tiles, the diff and the Peek screen. A light terminal hurts ANSI readability and differs from the user's Windows Terminal. These islands carry the class `k-dark`, which re-applies the dark tokens inside them, so their gold title, borders and dim text stay correct. A light terminal palette is a later option (separate ANSI palette, blueprint 9.2).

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
- **When:** at startup and when the file changes. A file-change notification triggers the re-read, never polling ("idle costs nothing"). A change re-measures the terminal once.
- **Fallback:** if the file is missing, unreadable or has no font set, the terminal uses `font.mono` **Cascadia Mono** (WT's own default) at `fontSize.terminal` **15px** and `lineHeight.terminal` **1.4**. The prototype always shows the fallback values.
- **Shown to the user:** Customize → Appearance → **Terminal font: "Windows Terminal"**. Opening it shows the resolved face and size ("Cascadia Mono · 12pt, from your PowerShell profile") and an optional Kaava-only override. An override is stored in Kaava's settings, never in WT's.

Diffs, file names and the Peek screens use `font.mono` at their own fixed sizes (13px, 12.5px, 11.5px), not the WT size, because they are pictures of output rather than the live terminal.

---

## 13. Out of scope for now

- Providers other than Claude: Gemini, Codex and DeepSeek sessions, the Agent Mesh cross-provider UI, provider logos. Identity colours and role glyphs are ready for them.
- Mission Control, the full Agent Room, Usage Hub and Review Packet screens. They are reachable as destinations, but their design comes later.
- The Strategy Studio visual graph editor. Studio is the compact list editor described here.
- Pop out, multi-monitor and pinned floating panels. Only Tab, Split and Float are designed.
- Sound design, OS notification wording, the mobile companion.
- Onboarding and empty project states beyond the inspector empty state.
- Custom theme editor UI (Accent, Density and Ambient appear only as menu rows).
- The "Bind keys to presets…" dialog and the terminal-font override dialog. They appear only as menu rows.
- A light terminal palette.
- Building any of this in `apps/desktop`. This is the spec; the build follows the Phase 0 decision.

---

## 14. Decided

The user's decisions (2026-11-23). They are final and are applied throughout this spec, the tokens and the prototype. The guiding principle behind them is principle 3: *calm by default, power one click away.*

| # | Topic | Decision | Where it shows |
|---|---|---|---|
| 1 | Ctrl+K | **Ctrl+K inside the terminal goes to the shell** (kill-line), as in Windows Terminal. Kaava never binds plain Ctrl+K. The palette is **Ctrl+Shift+K**, with **Ctrl+Shift+P** as an alias. | §9; the top-bar Search hint reads `Ctrl Shift K` |
| 2 | Composer | **No composer by default.** You type into the terminal. The team message field (routing chips + "Message the team") appears only when summoned: the **Message team** button in the terminal strip, or **Ctrl+Shift+Enter**. Start chips are reachable from the summoned field and from the palette. | §3, §5, §9 |
| 3 | UI font | **Segoe UI Variable** (native; nothing to ship). Fallbacks: Segoe UI, system-ui, then Inter. The Google Fonts dependency is removed, so the prototype is fully offline. | §12a, `font.ui` |
| 4 | Terminal font and size | **Follow the user's Windows Terminal profile**, read read-only from WT's `settings.json` at runtime; Kaava never writes there. Fallback: Cascadia Mono, 15px / 1.4 (what the prototype shows). | §12a, `font.mono`, `fontSize.terminal`, `lineHeight.terminal` |
| 5 | "Needs you" colour | **Coral-orange** (`status.attention`), distinct from the gold accent. | §7 |
| 6 | Default preset | **New projects open in Focus.** Agents and Dev are one click away in the status-bar switcher. The prototype opens in Focus. | §2, §4 |
| 7 | Preview grid | **Off by default** in Agents. The Previews button turns it on. | §4, §6 |
| 8 | Ambient light | **Keep the static warm corner light.** Painted once, can be turned off in Customize → Appearance. | §3, §11 |
| 9 | Layout shortcuts | **No default global shortcuts for presets**, so Windows Terminal's Ctrl+Alt+n keeps working. Presets switch from the compact status-bar switcher, Customize → Layout & panels, and the palette. Users bind their own keys in **Customize → Layout & panels → Bind keys to presets…** | §4, §9 |

No open questions remain from this round.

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

Output of `python docs/design/tools/build_tokens.py` (2026-11-23, tokens v0.2.0). Each row is the ratio of the colour against each UI surface; the last column is the worst case and the verdict.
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
| focus `#f0d48c` | 3.0 | 13.79 | 12.94 | 12.71 | 12.11 | 11.50 | 10.71 | 10.73 | **10.71** pass |
| accent.base `#d6b25e` | 3.0 | 9.88 | 9.27 | 9.11 | 8.68 | 8.24 | 7.67 | 7.68 | **7.67** pass |
| border.strong `#6b7c9e` | 3.0 | 4.76 | 4.46 | 4.38 | 4.18 | 3.97 | 3.69 | 3.70 | **3.69** pass |

Solid gold button: text.onAccent on accent.fill = **9.17** pass (4.5)
Quiet gold button: text.accent on accent.quiet = **9.24** pass (4.5)
Quiet gold button: text.primary on accent.quiet = **10.76**

Terminal on `#071227` (4.5 each): foreground 14.06, red 6.73, green 11.21, yellow 10.94, blue 7.83, magenta 7.09, cyan 11.81, white 12.36, brightBlack 5.81, brightRed 8.57, brightGreen 13.46, brightYellow 13.80, brightBlue 10.51, brightMagenta 9.90, brightCyan 14.20, brightWhite 18.67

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
| focus `#8a5f10` | 3.0 | 4.28 | 4.83 | 5.09 | 5.45 | 5.64 | 4.49 | 4.38 | **4.28** pass |
| accent.base `#9c7020` | 3.0 | 3.36 | 3.79 | 3.99 | 4.27 | 4.42 | 3.52 | 3.43 | **3.36** pass |
| border.strong `#82755b` | 3.0 | 3.44 | 3.87 | 4.08 | 4.37 | 4.52 | 3.60 | 3.51 | **3.44** pass |

Solid gold button: text.onAccent on accent.fill = **7.24** pass (4.5)
Quiet gold button: text.accent on accent.quiet = **5.30** pass (4.5)
Quiet gold button: text.primary on accent.quiet = **12.67**

Terminal on `#0b1428` (4.5 each): foreground 13.82, red 6.61, green 11.02, yellow 10.75, blue 7.69, magenta 6.96, cyan 11.60, white 12.14, brightBlack 5.71, brightRed 8.42, brightGreen 13.22, brightYellow 13.56, brightBlue 10.32, brightMagenta 9.72, brightCyan 13.95, brightWhite 18.34

0 failing pair(s)
