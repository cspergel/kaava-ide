# Kaava design spec: S01 and the workspace around it

Status: **draft for review** (2026-11-23). This is the Phase 0 "Kaava look" step in `docs/ROADMAP.md`. Nothing here changes application code.

- Base design: `planning docs/mockups/ChatGPT Image Nov 22, 2026, 11_53_13 AM.png` (gold/amber Kaava).
- Tokens: `tokens.json` (source) and `tokens.css` (generated).
- Prototype: `prototype/index.html`. Screenshots are in `prototype/screenshots/`.
- Sources: the blueprint (sections 1, 2, 3, 6, 7 and 9 especially), the mockups, and the user's decisions recorded in this brief.

> The user's vision: *"work on multiple things at the same time from a shared workspace and be able to flip into projects and be alerted when agents are done and easily customize HOW you work in a visually pleasing place — and not run out of CPU when running a lot."*

---

## 1. Principles

Each principle answers one part of the vision. When two conflict, the earlier one wins.

1. **Idle costs nothing** (*"not run out of CPU"*). With nothing changing, the chrome draws zero frames. Effects are painted once, never animated in a loop. Off-screen previews stop. See §11. This is a gate, not a preference.
2. **The terminal is the work** (*"work on multiple things"*). S01 is a real PTY and always takes most of the screen. Every other surface opens on demand and gives the space back afterwards (blueprint 1.2, 2.1).
3. **Flip without losing your place** (*"flip into projects"*). Switching projects is one click or one key. It keeps each project's layout, tabs and scroll position, and restarts nothing. Agents in other projects keep running and stay visible as status.
4. **Calm, but you can't miss it** (*"be alerted when agents are done"*). Every "needs you" event shows in four places at once (§7). None of them takes focus, pulses forever or plays sound by default. Each alert waits until you deal with it.
5. **You decide how the work runs** (*"customize HOW you work"*). Layouts, playbooks, team and permissions sit behind one **Customize** button and the Ctrl+K palette. You see a plan before anything runs. Customising never changes Claude Code's native behaviour unless you choose a playbook (blueprint 1.2, "Native by default").
6. **Pleasing through restraint** (*"a visually pleasing place"*). Navy and graphite surfaces with one gold accent, used for focus, the current selection and the primary action. The richness comes from type, spacing and one static gold frame, not from glow or motion.
7. **Honest status.** Progress is shown as finished tasks out of total ("3/5"), never as a percentage guessed from tokens (blueprint 1.2, 7.1). Every status uses a shape and a word as well as a colour.

---

## 2. Information architecture

```
Kaava window
├─ Top bar ─ brand · session views (Terminal, Conversation, Code, Preview, Files, Changes) · Search Ctrl+K · theme · bell · account · caption buttons
├─ Workspaces sidebar
│   ├─ Projects (binders): status dot + count or word ("3", "Review", "Done")
│   ├─ Destinations: Mission Control · Agent Room · Strategy Studio · Agent Mesh · Settings
│   └─ Layout presets: Focus · Dev · Agents · Custom (saved per project)
├─ Work column (the current project)
│   ├─ Header: breadcrumb (project ▾ / task id / task) · status pill · Customize
│   ├─ Session tabs: S01 Project Control Terminal · S02… · Shell · + · (Previews) · Split · New Terminal
│   ├─ Stage: terminal, plus whatever the preset adds (inspector, preview grid)
│   └─ Composer: Start · To: · Mode: · Message the team… · model · mic · send
├─ Agent rail: Lead, subagents, teammates · Team Controls · Recent Activity
├─ Status bar: branch · sync · build · tests · usage · encoding · line endings · language · runtime
└─ Overlays, all non-modal except the palette
    ├─ Customize menu, with Layout & panels and Saved playbooks flyouts
    ├─ Start popover, then Plan preview
    ├─ Peek (on a tab, agent card or preview tile)
    ├─ Attention queue (from the pill, the bell or the toast)
    ├─ Command palette, with Insert panel mode (Ctrl+K, Ctrl+Shift+I)
    ├─ Strategy Studio sheet (compact, on demand)
    └─ Toast (bottom right)
```

**What changed from the mockups:**

- **The rail is Claude-only.** It shows the Lead (the S01 session), its native subagents (Explore, Plan…) and agent-team teammates. Gemini, Codex and DeepSeek are removed. Avatars use role glyphs and identity colours, not provider logos, so other providers can slot in later without a redesign.
- **The window controls are Windows caption buttons** (minimise, maximise, close) on the right, not macOS traffic lights. The "Pro" badge is dropped until there are tiers.
- **The launcher cards at the bottom of the teal mockup are not used.** They repeat the sidebar destinations. Team Controls and Recent Activity from that mockup are kept, in the rail.
- **Customize** keeps all eight rows from the base mockup. It adds the **Appearance** block from the 11_53_48 mockup: theme, accent, density and ambient light.

---

## 3. The S01 layout

Reference sizes at 1920×1080. All values are tokens (`--k-size-*`).

| Zone | Size | Contents | Notes |
|---|---|---|---|
| Top bar | 48px tall | brand, 6 session views, search, theme, bell, account, caption buttons | Chrome background (`bg.chrome`). Active view: gold outline and gold text. |
| Sidebar | 248px (200–360, resizable). 228px under 1600px wide. 56px collapsed | projects, destinations, layout presets | Flush panel with a static warm light in the bottom corner (`ambient`, can be turned off). |
| Header row | 52px | breadcrumb · pill · Customize | Pill and Customize are right-aligned. |
| Tab row | 40px | session tabs and actions | Under 1600px wide, Previews, Split and New Terminal become icon-only. |
| Stage | fills the rest | terminal panel, optional inspector or preview grid | 8px gutters. |
| Terminal panel | ≥ 60% of the window in every preset | 46px title strip + PTY | The only element with the static gold frame (`shadow.activePanel`), because it owns the input. |
| Composer | 60px tall, 10px above | Start · To · Mode · ask · model · mic · send | Gold outline at 55%. |
| Agent rail | 300px (260–420). 284px under 1600px. 52px slim | cards, Team Controls, Recent Activity | Rounded panel inset 8px, as in the mockup. Scrolls independently. |
| Status bar | 30px | build and session facts | 12px text, the smallest UI size. |
| Toast | as wide as the rail, bottom right | one alert at a time | Over the rail in Agents. Above the composer in Focus and Dev, so it never covers send. |

**Terminal panel title strip:** gold title "*Project* — Primary Project Controlling Terminal", then the role ("Orchestrator · agent team"), then the worktree chip and a "⋯" menu. The PTY below uses `fontSize.terminal` 15px and `lineHeight.terminal` 1.4 in Cascadia Mono. The transcript in the prototype is styled HTML. In the app it is xterm output drawn with the `terminal.*` palette.

**The composer and the one-input rule.** The blueprint (2.3) allows one input owner at a time. The real prompt is the PTY. The composer's **To / Mode / model** chips set routing and mode. They don't take text. "Message the team…" (Ctrl+Shift+Enter) opens a one-line field for a message to the team or one teammate. While that field is open, the terminal shows that it isn't taking input, and Esc hands focus straight back. The composer never stays open as a second, competing text box.

---

## 4. Layout presets and customisation

| Preset | Key | What shows | Rail | Sidebar |
|---|---|---|---|---|
| **Focus** | Ctrl+Alt+1 | Terminal only | hidden; the pill and toast still report | collapsed to 56px icons, with status dots on the project icons |
| **Dev** | Ctrl+Alt+2 | Terminal + inspector (Changes / Code / Preview tabs), about 52/48 | slim 52px avatar strip; clicking an avatar opens Peek | full |
| **Agents** (default) | Ctrl+Alt+3 | Terminal + agent rail; the **Previews** button adds the preview grid under the terminal | full | full |
| **Custom** | Ctrl+Alt+4 | any saved arrangement (the prototype shows "Review day") | per layout | per layout |

**How customisation works:**

- **Switching.** Use the segmented control at the bottom of the sidebar, Customize → Layout & panels, or Ctrl+K "Layout: …". Switching is **instant, with no animation**. Animating panel widths would re-measure and reflow the terminal every frame. One resize at the end is cheaper and clearer.
- **Remembered per project.** Each project keeps its last preset, panel sizes and inserted panels (`kaava.layout.<project>` in the prototype; SQLite in the app, roadmap Phase 1). "Remember layout per project" can be turned off to use one global layout. "Reset *project* layout" returns to Agents.
- **Insert panel** (Customize → Layout & panels → Insert panel…, Ctrl+Shift+I, or Ctrl+K). The palette filters to panels: Changes, Code editor, Preview, Files, Agent Room, Task board, Live preview grid, Usage, Terminal (new). Then choose a placement: **Tab · Split beside · Float**. Pop out and pin come later (blueprint 2.2).
- **Save current as custom…** names the current arrangement and adds it under Custom.
- **Customize changes the current project.** Hold Shift to apply to every project (shown in the menu footer).

---

## 5. Start, playbooks and Strategy Studio

The RelayDeck strategy screens are too big to keep on screen. Here they shrink into three nested steps, each opened only when needed.

**1. Start** (a small gold-tinted button at the left of the composer; Ctrl+Shift+S).
A 392px popover with five chips: **Build a feature · Fix an issue · Refactor · Plan & delegate · Review & QA**. Below them:

- **"Custom: just describe it"**: a single line plus a **Draft** button. Claude turns the plain words into a playbook draft. The draft then goes through the same plan preview.
- A **Saved** row with up to two recent playbooks and an "All playbooks" link.

**2. Plan preview** (540px, opens above the composer). Nothing runs until you press **Run plan**. It shows:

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

**Preview grid (Agents, optional):** a 232px row of up to three tiles under the terminal. Each tile is a mini Peek with a status header. The grid draws at most **2 fps per tile**, stops entirely when the window is hidden or minimised, and stops any tile scrolled out of view. With more than three teammates, the row scrolls sideways. Teammates that need you sort first.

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

"Needs you" uses coral-orange rather than the brand gold, so an alert never looks like a selection.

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
| Layout segmented control | 4 options | pressed | Vertical when the sidebar is collapsed. |
| Status pill | — | has-attention (ring plays twice on arrival) | |
| Session tab | — | selected (gold outline + tint), unseen-done dot, needs-you dot, dragging | Identity colour only on the tab glyph. |
| Terminal panel | — | input owner (gold frame), not owner (default border), disconnected / resumable (banner) | Disconnected state follows roadmap Phase 1 recovery. |
| Inspector | Changes, Code, Preview | empty ("No changes in s-024 yet"), loading (skeleton rows) | |
| Diff | — | hunk header, added, removed | Tints are status tints at 14%. |
| Composer chip (select) | To, Mode, model | open | |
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

Kaava must never steal keys that the shell or Claude Code expects (terminal parity is a gate). App shortcuts therefore use **Ctrl+Shift** or **Ctrl+Alt**, as Windows Terminal does. Plain Ctrl+letter goes to the PTY when the terminal has focus.

| Keys | Action | In terminal? |
|---|---|---|
| **Ctrl+K** | Command palette | Only when focus is in the chrome. Inside the terminal, Ctrl+K reaches the shell (readline kill-line). **Open question 1.** |
| Ctrl+Shift+P / Ctrl+Shift+K | Command palette | always (Ctrl+Shift+P matches Windows Terminal) |
| Ctrl+Shift+I | Insert panel | always |
| Ctrl+Shift+S | Start | always |
| Ctrl+Shift+Y | Strategy Studio | always |
| Ctrl+Shift+J | Attention queue / jump to the next item | always |
| Ctrl+Shift+Enter | Message the team (composer field) | always |
| Ctrl+Alt+1…4 | Focus / Dev / Agents / Custom | always. Windows Terminal uses Ctrl+Alt+n to switch tabs, so habit may clash; see open question 9 |
| Ctrl+1…9 | Switch to project 1…9 | chrome only |
| Ctrl+Tab / Ctrl+Shift+Tab | Next / previous session tab | always (Windows Terminal parity) |
| Esc | Close the top overlay and return focus to the terminal | — |
| F6 | Cycle sidebar → work → rail → status bar | always |

**The palette** groups results as **Insert panel · Layout · Jump to · Playbooks · Commands**. Use ↑↓ to move, Enter to choose, Esc to close. Each row shows its shortcut, so the palette also teaches the keys. "Jump to" lists "needs you" items first. Typing filters across all groups. A prefix narrows the mode: `>` commands, `@` sessions, `#` projects. All shortcuts can be rebound, and conflicts with the PTY are detected (blueprint 2.3).

**Focus contract:** opening a toast, an alert or Peek **never** moves focus. Closing any overlay moves focus back to the terminal.

---

## 10. Accessibility

**Contrast targets:** WCAG AA. Text and status text ≥ 4.5:1. Focus rings, icons and control boundaries ≥ 3:1 (1.4.11). The ratios come from `tools/build_tokens.py`, which checks each colour against every UI surface (canvas, chrome, surface 1–3, hover, selected) and reports the worst case.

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
| Layout changes | **Instant.** Preset switches, panel resizes and the rail collapsing are never animated, because animating them would reflow the terminal every frame. |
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

## 13. Out of scope for now

- Providers other than Claude: Gemini, Codex and DeepSeek sessions, the Agent Mesh cross-provider UI, provider logos. Identity colours and role glyphs are ready for them.
- Mission Control, the full Agent Room, Usage Hub and Review Packet screens. They are reachable as destinations, but their design comes later.
- The Strategy Studio visual graph editor. Studio is the compact list editor described here.
- Pop out, multi-monitor and pinned floating panels. Only Tab, Split and Float are designed.
- Sound design, OS notification wording, the mobile companion.
- Onboarding and empty project states beyond the inspector empty state.
- Custom theme editor UI (Accent, Density and Ambient appear only as menu rows).
- A light terminal palette.
- Building any of this in `apps/desktop`. This is the spec; the build follows the Phase 0 decision.

---

## 14. Open questions for the user

These are listed in `README.md` and in the hand-off report.

1. **Ctrl+K inside the terminal:** should it open the palette, or go to the shell (readline kill-line, parity)? Proposed: the shell gets it; Ctrl+Shift+P/K always open the palette.
2. **The composer:** routing chips plus a summoned "Message the team" field (proposed, per blueprint 2.3), or a permanent text box as some mockups imply?
3. **UI font:** Inter, bundled (proposed; matches the mockups), or Segoe UI Variable (native, zero bundle, best ClearType)? Terminal: Cascadia Mono either way.
4. **Default terminal size:** 15px / 1.4 (prototype, closer to the mockup) or the user's Windows Terminal profile (12pt, line height 1.2) for exact parity?
5. **"Needs you" colour:** coral-orange (proposed, distinct from gold), or should alerts use the gold accent as in the mockup's bell dot?
6. **Default preset for new projects:** Agents (proposed) or Focus?
7. **Previews grid:** off by default in Agents (proposed), or on?
8. **The ambient corner light:** keep (static, can be turned off) or drop for a flatter look?
9. **Layout shortcuts:** Ctrl+Alt+1…4 for presets, or keep Ctrl+Alt+n for tabs (Windows Terminal habit) and move presets elsewhere (e.g. Ctrl+Shift+F1…F4)?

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
