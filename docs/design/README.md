# docs/design

The Kaava design direction: the Phase 0 "Kaava look" step in `docs/ROADMAP.md`. The spec, the tokens and the prototype live here; the app built from them is `apps/desktop` (`docs/plans/2026-11-24-kaava-look.md`), and `compare/` shows the two side by side.

| File | What it is |
|---|---|
| `DESIGN.md` | The spec: principles (including *calm by default, power one click away*), structure, the S01 layout, presets, Start / playbooks / Strategy Studio, Peek, alerts, **project states in the sidebar (§7a)**, **split view (§7b)**, **isolation and collisions (§7c)**, **the Build Map (§7d)**, components, keyboard, accessibility and the contrast report, the motion budget, the light theme, typography, scope, and the user's decisions (§14, "Decided"). |
| `tokens.json` | Design tokens, the **source of truth**: dark (Navy Gold) and light (Ivory / Navy / Gold) colour, the terminal ANSI palette, type, spacing, radius, elevation, motion and layout sizes. Measured values are noted in `$description`. |
| `tokens.css` | CSS custom properties (`--k-*`) generated from `tokens.json`. Do not edit by hand. |
| `prototype/index.html` | A single self-contained static prototype of the S01 screen. The tokens are inlined. Fully offline: no web fonts, no network requests (UI text is Segoe UI Variable). |
| `prototype/screenshots/` | Thirteen headless-Edge renders at 1440×900, lossless WebP (about 1.6 MB in total): `s01-agents` (the default), `s01-focus`, `s01-dev`, `customize-layout`, `plan-preview` (team field summoned), `peek-agent`, `attention-queue`, `s01-light-agents`, `sidebar-alerts` (every project state), `split-focus-watch` (one pane types, one is Watch only), `split-collision` (the collision banner), `build-map` (Kaava's own build, task detail open) and `build-map-revision` (a plan change). |
| `tools/build_tokens.py` | Regenerates `tokens.css`, inlines it into the prototype, and prints the WCAG contrast report, including the alert-row tints, the badges and the unfocused-pane opacity. `--check` exits 1 if any pair fails. |
| `tools/screenshots.py` | Re-renders the screenshot set with Playwright (Edge channel, no browser download), encodes lossless WebP with Pillow, and removes any image not in the set. |
| `compare/index.html` | **The comparison page:** the live app (headless Edge, a fixed scenario from the committed Claude recordings) beside the prototype's screenshots, per state, side by side, as an onion skin and as a difference, with counts: each zone and element within 1 px, each zone's colour within delta E 2, and how many of the prototype's states the app has. `history.json` keeps every run's counts. Offline. |
| `tools/compare.py` | Writes the comparison page (`python docs/design/tools/compare.py`; `--source <tree>` measures another worktree, for a "before"). Its checks are tested by `tools/test_compare.py`. Needs the desktop app's `node_modules`, Playwright and Pillow; downloads nothing. |

## View the prototype

Open `docs/design/prototype/index.html` in Edge or Chrome. It opens the way a new project does: **Agents**, with the terminal and the agent rail. Things to try:

- **Project states:** the sidebar shows every state at once: DippMe needs you (lit), Kaava needs you (seen), Tessera failed, DotFlow done, Arcminute working, CertaCase idle. The **Prototype · simulate** box at the bottom of the sidebar fires events: *Agent needs you* (Arcminute pulses twice, then stays lit), *Task finished* (CertaCase), *Task failed* (DotFlow, which shows precedence: failed beats done). Click a project to visit it: its Done and Failed badges clear, and a Needs-you badge stays until answered.
- **Split view:** **Split ▾** in the tab row, or **Alt+Shift+Plus** / **Alt+Shift+Minus**. Click a pane or press **Alt+Arrow** to move the keyboard (the gold frame and "Typing here" follow). The lock button in a pane header makes it **Watch only**. S02 is an isolated session ("own copy"). The arrangement is saved per project.
- **Collision:** *Collision* in the simulate box splits StreamSnag with S01 and S03 and shows the banner in both panes. Try **Isolate this session** or **Pause one**.
- **Build Map:** the **Phase 2/3 · 2/5** chip in the header, **Mission Control** in the sidebar, or the palette. Switch to **Kaava** for Kaava's own build. Click a task for its detail, drag the timeline to replay the build, and use *Plan change* in the simulate box to see a revision arrive.

- **Layout presets:** the switcher at the right of the status bar (Focus · Dev · Agents · ▾ for Custom), Customize → Layout & panels, or the palette. There are no default keys; Customize → Layout & panels → *Bind keys to presets…* is where you would set your own. Your choice is remembered for the project.
- **Previews** (in the Agents tab row) shows the live preview grid, which is off by default.
- **Message team** (in the terminal title strip) or **Ctrl+Shift+Enter** summons the team message field. Esc, Enter (send) or the × button dismisses it and hands focus back to the terminal.
- **Start** lives in the summoned field (or press Ctrl+Shift+S). Pick a chip to see the plan preview, then **Edit in Strategy Studio**. The palette also has "Start: …" rows.
- **Customize** opens the menu. Hover **Layout & panels** or **Saved playbooks** for their flyouts.
- **Peek:** hover a session tab for 0.4s, or click an agent card or preview tile.
- **Alerts:** click the status pill or the bell, or **View** on the toast (Ctrl+Shift+J also works).
- **Palette:** **Ctrl+Shift+K** (or Ctrl+Shift+P). Type to filter, use ↑↓ and Enter. Plain Ctrl+K is left to the shell. Ctrl+Shift+I opens Insert panel.
- **Theme:** the sun/moon button in the top bar, or Customize → Theme.

URL parameters for exact states (these are what the screenshots use):
`?layout=focus|dev|agents`, `&theme=light`, `&grid=1`, `&toast=0`, `&composer=1`, `&open=customize|layout|start|plan|peek|tabpeek|queue|palette|insert|studio|split`, `&split=h2|v2|h3|g4` with `&panes=ss1,ss3`, `&focus=0` and `&watch=ss2`, `&sim=need,done,fail,collision,plan`, `&view=map&map=kaava|streamsnag&task=2.4&asof=23%2015:00`, and `&demo=0` (hides the simulate box; every screenshot uses it). Only StreamSnag and Kaava have full content; the other projects show generated sessions.

## Rebuild

From the repo root:

```
python docs/design/tools/build_tokens.py      # after editing tokens.json; prints the WCAG report (--check exits 1 on failure)
python docs/design/tools/screenshots.py       # needs: pip install playwright pillow; uses installed Edge
```

## Decided

The user's decisions are recorded in `DESIGN.md` §14:

1. Ctrl+K in the terminal goes to the shell. The palette is Ctrl+Shift+K, with Ctrl+Shift+P as an alias.
2. No composer by default. The team message field is summoned (terminal-strip button or Ctrl+Shift+Enter). Start is reachable from it and from the palette.
3. The UI font is Segoe UI Variable (fallbacks: Segoe UI, system-ui, Inter). No Google Fonts; fully offline.
4. The terminal font and size follow the user's Windows Terminal profile (read-only). Fallback: Cascadia Mono 12pt, line height 1.0, as WT (the prototype shows 15px / 1.4).
5. "Needs you" alerts are coral-orange.
6. New projects open in **Agents** (changed from Focus in round 2).
7. The preview grid is off by default in Agents.
8. The static warm corner light stays.
9. Layout presets have no default global shortcuts. Use the status-bar switcher, Customize or the palette, or bind your own keys.

Round 2 (§14, rows 10–16):

10. Project folders change colour and carry a word: Needs you (coral; pulses twice, then stays lit), Failed (red), Done (green, until visited), Working (blue), Idle.
11. A row's colour follows **needs you > failed > done > working > idle**.
12. Visiting a project acknowledges its Done and Failed alerts; a Needs-you badge stays until the agent is answered.
13. Split view: 2–4 panes, one types, Watch only locks a pane, saved per project.
14. Panes move focus with **Alt+Arrow** (Windows Terminal's key), not Ctrl+Alt+Arrow, which Windows Terminal binds.
15. Isolated sessions get their own worktree ("own copy"); a collision banner offers Isolate or Pause. Design only for now.
16. The Build Map: phases, tasks, dependencies, a scrubbable timeline and plan revisions, read-only from the lead's plan file, git and tests. Counts only.
