# docs/design

The Kaava design direction for review: the Phase 0 "Kaava look" step in `docs/ROADMAP.md`. Design only; no application code changes.

| File | What it is |
|---|---|
| `DESIGN.md` | The spec: principles, structure, the S01 layout, presets, Start / playbooks / Strategy Studio, Peek, alerts, components, keyboard, accessibility, the motion budget, the light theme, scope and open questions. |
| `tokens.json` | Design tokens, the **source of truth**: dark (Navy Gold) and light (Ivory / Navy / Gold) colour, the terminal ANSI palette, type, spacing, radius, elevation, motion and layout sizes. Measured values are noted in `$description`. |
| `tokens.css` | CSS custom properties (`--k-*`) generated from `tokens.json`. Do not edit by hand. |
| `prototype/index.html` | A single self-contained static prototype of the S01 screen. The tokens are inlined; the only network request is Google Fonts (Inter). |
| `prototype/screenshots/` | Headless-Edge renders at 1920×1080 and 1440×900, plus `compare-base-vs-agents-1920.png` (the base mockup stacked above the prototype). |
| `tools/build_tokens.py` | Regenerates `tokens.css`, inlines it into the prototype, and prints the WCAG contrast report. `--check` exits 1 if any pair fails. |
| `tools/screenshots.py` | Re-renders every screenshot with Playwright (Edge channel, no browser download) and rebuilds the comparison image. |

## View the prototype

Open `docs/design/prototype/index.html` in Edge or Chrome. Things to try:

- **Layout presets:** Focus / Dev / Agents at the bottom of the sidebar, or Ctrl+Alt+1/2/3. Your choice is remembered for the project.
- **Previews** (in the Agents tab row) shows the optional live preview grid.
- **Customize** opens the menu. Hover **Layout & panels** or **Saved playbooks** for their flyouts.
- **Start** (left of the composer): pick a chip to see the plan preview, then **Edit in Strategy Studio**.
- **Peek:** hover a session tab for 0.4s, or click an agent card or preview tile.
- **Alerts:** click the status pill or the bell, or **View** on the toast (Ctrl+Shift+J also works).
- **Palette:** Ctrl+K (when the terminal isn't focused) or Ctrl+Shift+P. Ctrl+Shift+I opens Insert panel.
- **Theme:** the sun/moon button in the top bar, or Customize → Theme.

URL parameters for exact states (these are what the screenshots use):
`?layout=focus|dev|agents`, `&theme=light`, `&grid=1`, `&toast=0`, `&open=customize|layout|start|plan|peek|tabpeek|queue|palette|insert|studio`.

## Rebuild

From the repo root:

```
python docs/design/tools/build_tokens.py      # after editing tokens.json
python docs/design/tools/screenshots.py       # needs: pip install playwright pillow; uses installed Edge
```

## Decisions that need the user

See `DESIGN.md` §14:

- Ctrl+K inside the terminal;
- the composer model;
- the UI font (Inter or Segoe UI Variable);
- the default terminal size;
- the "needs you" colour;
- the default preset;
- whether the preview grid is on by default;
- the ambient light;
- the layout shortcuts.
