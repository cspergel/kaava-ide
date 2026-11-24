# docs/design

The Kaava design direction for review: the Phase 0 "Kaava look" step in `docs/ROADMAP.md`. Design only; no application code changes.

| File | What it is |
|---|---|
| `DESIGN.md` | The spec: principles (including *calm by default, power one click away*), structure, the S01 layout, presets, Start / playbooks / Strategy Studio, Peek, alerts, components, keyboard, accessibility and the contrast report, the motion budget, the light theme, typography, scope, and the user's decisions (§14, "Decided"). |
| `tokens.json` | Design tokens, the **source of truth**: dark (Navy Gold) and light (Ivory / Navy / Gold) colour, the terminal ANSI palette, type, spacing, radius, elevation, motion and layout sizes. Measured values are noted in `$description`. |
| `tokens.css` | CSS custom properties (`--k-*`) generated from `tokens.json`. Do not edit by hand. |
| `prototype/index.html` | A single self-contained static prototype of the S01 screen. The tokens are inlined. Fully offline: no web fonts, no network requests (UI text is Segoe UI Variable). |
| `prototype/screenshots/` | Eight headless-Edge renders at 1440×900, lossless WebP (about 0.8 MB in total): `s01-focus` (the default), `s01-agents`, `s01-dev`, `customize-layout`, `plan-preview` (team field summoned), `peek-agent`, `attention-queue`, `s01-light-agents`. |
| `tools/build_tokens.py` | Regenerates `tokens.css`, inlines it into the prototype, and prints the WCAG contrast report. `--check` exits 1 if any pair fails. |
| `tools/screenshots.py` | Re-renders the screenshot set with Playwright (Edge channel, no browser download), encodes lossless WebP with Pillow, and removes any image not in the set. |

## View the prototype

Open `docs/design/prototype/index.html` in Edge or Chrome. It opens the way a new project does: **Focus**, with only the terminal. Things to try:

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
`?layout=focus|dev|agents`, `&theme=light`, `&grid=1`, `&toast=0`, `&composer=1`, `&open=customize|layout|start|plan|peek|tabpeek|queue|palette|insert|studio`.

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
4. The terminal font and size follow the user's Windows Terminal profile (read-only). Fallback: Cascadia Mono, 15px / 1.4.
5. "Needs you" alerts are coral-orange.
6. New projects open in Focus.
7. The preview grid is off by default in Agents.
8. The static warm corner light stays.
9. Layout presets have no default global shortcuts. Use the status-bar switcher, Customize or the palette, or bind your own keys.
