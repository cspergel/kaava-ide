"""Generate tokens.css from tokens.json and print the WCAG contrast report.

Usage (from the repo root):
    python docs/design/tools/build_tokens.py          # writes docs/design/tokens.css and the app's copies, prints the report
    python docs/design/tools/build_tokens.py --check  # exits 1 if any required pair fails, or the app's copies are stale

The app's copies (apps/desktop/src/design): tokens.css, docs/design/tokens.css with only the
variables the app's own CSS and TS reference (`referenced`: a `--k-*` name anywhere in
apps/desktop/src outside the generated files and the tests; gate K7, the CSS budget), and
tokens.ts, what the app's code needs as values (the terminal themes, which xterm.js's renderers
cannot read from CSS variables, and the durations timers need). docs/design/tokens.css and the
prototype keep every token; the contrast report checks every token, used or not.

No third-party packages.
"""
import json
import math
import re
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
DESIGN = HERE.parent
APP = DESIGN.parent.parent / "apps" / "desktop" / "src" / "design"
TOKENS = json.loads((DESIGN / "tokens.json").read_text(encoding="utf-8"))


def kebab(name: str) -> str:
    return re.sub(r"(?<!^)(?=[A-Z])", "-", name).lower()


def leaves(node, path=()):
    """Yield (path, value) for every {"$value": ...} leaf, skipping $-keys."""
    if isinstance(node, dict):
        if "$value" in node:
            yield path, node["$value"]
            return
        for k, v in node.items():
            if k.startswith("$"):
                continue
            yield from leaves(v, path + (k,))


def theme_vars(theme: dict) -> list[tuple[str, str]]:
    out = []
    for path, value in leaves(theme):
        head, rest = path[0], path[1:]
        if head == "color":
            name = "-".join(kebab(p) for p in rest)
        elif head == "terminal":
            name = "term-" + "-".join(kebab(p) for p in rest)
        else:  # shadow, ambient
            name = "-".join(kebab(p) for p in path)
        out.append((f"--k-{name}", value))
    return out


SHARED_PREFIX = {
    "font": "font", "fontSize": "fs", "lineHeight": "lh", "fontWeight": "fw",
    "space": "space", "radius": "radius", "layout": "size", "effect": "fx",
}


def shared_vars() -> list[tuple[str, str]]:
    out = []
    for group, prefix in SHARED_PREFIX.items():
        for path, value in leaves(TOKENS[group]):
            out.append((f"--k-{prefix}-" + "-".join(kebab(p) for p in path), value))
    motion = TOKENS["motion"]
    for key, prefix in (("duration", "dur"), ("easing", "ease"), ("delay", "delay")):
        for path, value in leaves(motion[key]):
            out.append((f"--k-{prefix}-" + "-".join(kebab(p) for p in path), value))
    return out


def block(selector: str, pairs, indent="  ") -> str:
    body = "\n".join(f"{indent}{k}: {v};" for k, v in pairs)
    return f"{selector} {{\n{body}\n}}\n"


APP_SRC = APP.parent
# The generated files do not count as uses, nor do the tests.
NOT_USES = {APP / "tokens.css", APP / "tokens.ts"}


def referenced(src: Path = APP_SRC, not_uses=None) -> set:
    """Every `--k-*` name the app's CSS, TS, TSX and HTML name (outside the generated files and tests)."""
    skip = NOT_USES if not_uses is None else not_uses
    names = set()
    for path in sorted(src.rglob("*")):
        if path.suffix not in (".css", ".ts", ".tsx", ".html") or path in skip or ".test." in path.name:
            continue
        names |= set(re.findall(r"--k-[a-z0-9-]+", path.read_text(encoding="utf-8")))
    return names


def build_css(keep=None) -> str:
    """tokens.css; with `keep` (a set of names), only those variables: the app's copy."""
    def used(pairs):
        return [(k, v) for k, v in pairs if keep is None or k in keep]
    dark = used(theme_vars(TOKENS["themes"]["dark"]))
    light = used(theme_vars(TOKENS["themes"]["light"]))
    durations = [k for k in ("--k-dur-fast", "--k-dur-base", "--k-dur-slow") if keep is None or k in keep]
    parts = [
        "/* Kaava design tokens. GENERATED from tokens.json by tools/build_tokens.py; do not edit by hand. */\n",
        "/* Dark (Navy Gold) is the default. Set data-theme=\"light\" on <html> for Ivory / Navy / Gold,\n"
        "   or data-theme=\"auto\" to follow the OS. */\n\n",
        block(":root", used(shared_vars())),
        "\n/* The dark theme, once: on :root, and on the dark islands. A surface that stays dark in the light\n"
        "   theme (the terminal panel with Terminal colours: Always dark, preview tiles, diff, Peek screen)\n"
        "   uses the dark text and border tokens: mark it class=\"k-dark\". In auto the islands need no\n"
        "   @media: they are dark whichever theme the OS picks. */\n",
        block(':root, :root[data-theme="light"] .k-dark, :root[data-theme="auto"] .k-dark', [("color-scheme", "dark")] + dark),
        "\n",
        "\n/* The light theme; and a light island (class=\"k-light\": the terminal panel when its colours are\n"
        "   light in the dark theme, Customize's Terminal colours) in any theme. */\n",
        block(':root[data-theme="light"], .k-light', [("color-scheme", "light")] + light),
        "\n@media (prefers-color-scheme: light) {\n",
        "  " + block(':root[data-theme="auto"]', [("color-scheme", "light")] + light, indent="    ").replace("\n}", "\n  }"),
        "}\n",
        "\n/* Reduced motion: every duration collapses to zero. One-shot attention pulses are removed in components. */\n",
        "@media (prefers-reduced-motion: reduce) {\n  :root { " + " ".join(f"{k}: 0ms;" for k in durations) + " }\n}\n",
    ]
    return "".join(parts)



def build_app_css(keep: set) -> str:
    """The app's tokens.css: only the variables in `keep`, and each theme once. The app resolves
    Auto itself and says what is shown on <html data-scheme="dark|light"> (main.ts, design/theme.ts),
    so the light values need no second copy under a prefers-color-scheme query."""
    def used(pairs):
        return [(k, v) for k, v in pairs if k in keep]
    dark = used(theme_vars(TOKENS["themes"]["dark"]))
    light = used(theme_vars(TOKENS["themes"]["light"]))
    durations = [k for k in ("--k-dur-fast", "--k-dur-base", "--k-dur-slow") if k in keep]
    return "".join([
        "/* Kaava design tokens for the app. GENERATED from tokens.json by tools/build_tokens.py; do not edit by hand.\n"
        "   Only the variables the app names. data-scheme on <html> is the theme shown (dark, or light: the\n"
        "   light theme, or Auto in a light Windows), set by main.ts before anything is drawn. */\n\n",
        block(":root", used(shared_vars())),
        "\n/* Dark: on :root, and on the dark islands (class=\"k-dark\") when light is shown. */\n",
        block(':root, :root[data-scheme="light"] .k-dark', [("color-scheme", "dark")] + dark),
        "\n/* Light: when shown, and on the light islands (class=\"k-light\") in any theme. */\n",
        block(':root[data-scheme="light"], .k-light', [("color-scheme", "light")] + light),
        "\n/* Reduced motion: every duration collapses to zero. One-shot attention pulses are removed in components. */\n",
        "@media (prefers-reduced-motion: reduce) {\n  :root { " + " ".join(f"{k}: 0ms;" for k in durations) + " }\n}\n",
    ])

# ---------- the app's tokens.ts ----------

# themes.dark.terminal key -> xterm.js ITheme key (the rest are the same).
ITHEME_KEY = {"selection": "selectionBackground"}
# (export, motion group, key): the durations the app's code needs as numbers (ms).
TS_DURATIONS = [
    ("DUR_PULSE", "duration", "pulse"),
    ("DUR_HIGHLIGHT", "duration", "highlight"),
    ("DELAY_TOAST_COLLAPSE", "delay", "toastCollapse"),
    ("DELAY_PEEK", "delay", "peek"),
    ("DELAY_ARRIVAL_GAP", "delay", "arrivalGap"),
]


def ms(value: str) -> int:
    m = re.fullmatch(r"(\d+)ms", value)
    if not m:
        raise ValueError(f"not a duration in ms: {value!r}")
    return int(m.group(1))


def build_ts() -> str:
    lines = [
        "// Kaava design tokens for code. GENERATED from docs/design/tokens.json by docs/design/tools/build_tokens.py;",
        "// do not edit by hand.",
        "import type { ITheme } from '@xterm/xterm';",
        "",
    ]
    for name, theme, doc in (
        ("TERMINAL_THEME", "dark", "themes.dark.terminal: the dark palette (Terminal colours: Always dark, and Match theme in the\n    dark theme). xterm.js's canvas and WebGL renderers cannot read CSS variables. */"),
        ("TERMINAL_THEME_LIGHT", "light", "themes.light.terminal: the light palette (Terminal colours: Match theme in the light theme). */"),
    ):
        lines.append(f"/** {doc}")
        lines.append(f"export const {name}: ITheme = {{")
        for path, value in leaves(TOKENS["themes"][theme]["terminal"]):
            lines.append(f"  {ITHEME_KEY.get(path[0], path[0])}: '{value}',")
        lines.append("};")
        lines.append("")
    for name, group, key in TS_DURATIONS:
        value = TOKENS["motion"][group][key]["$value"]
        lines.append(f"/** motion.{group}.{key} ({value}). */")
        lines.append(f"export const {name} = {ms(value)};")
    return "\n".join(lines) + "\n"


def app_files() -> dict:
    return {APP / "tokens.css": build_app_css(referenced()), APP / "tokens.ts": build_ts()}


def stale_app_files() -> list:
    """The app's copies that differ from what tokens.json gives (line endings aside: git may check them out as CRLF)."""
    out = []
    for path, want in app_files().items():
        have = path.read_text(encoding="utf-8").replace("\r\n", "\n") if path.exists() else None
        if have != want:
            out.append(path)
    return out


# ---------- contrast ----------

def hex_rgb(h: str):
    h = h.lstrip("#")
    return tuple(int(h[i:i + 2], 16) / 255 for i in (0, 2, 4))


def lum(rgb):
    def ch(c):
        return c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4
    r, g, b = (ch(c) for c in rgb)
    return 0.2126 * r + 0.7152 * g + 0.0722 * b


def ratio(a: str, b: str) -> float:
    la, lb = lum(hex_rgb(a)), lum(hex_rgb(b))
    hi, lo = max(la, lb), min(la, lb)
    return (hi + 0.05) / (lo + 0.05)


def flat(theme: dict) -> dict:
    return {".".join(p): v for p, v in leaves(theme)}


SURFACES = ["color.bg.canvas", "color.bg.chrome", "color.surface.1", "color.surface.2",
            "color.surface.3", "color.surface.hover", "color.surface.selected", "color.surface.selectedHi"]
TEXT_PAIRS = [  # (foreground, minimum) checked against every UI surface
    ("color.text.primary", 4.5), ("color.text.secondary", 4.5), ("color.text.muted", 4.5),
    ("color.text.accent", 4.5),
    ("color.status.working", 4.5), ("color.status.done", 4.5), ("color.status.attention", 4.5),
    ("color.status.error", 4.5), ("color.status.review", 4.5),
]
NONTEXT_PAIRS = [  # 3:1 for focus rings, icons, control boundaries (WCAG 1.4.11)
    ("color.focus", 3.0), ("color.accent.base", 3.0), ("color.border.strong", 3.0),
]
TERMINAL_FG = ["foreground", "red", "green", "yellow", "blue", "magenta", "cyan", "white",
               "brightBlack", "brightRed", "brightGreen", "brightYellow", "brightBlue",
               "brightMagenta", "brightCyan", "brightWhite"]


def mix(fg: str, bg: str, a: float) -> str:
    f, b = hex_rgb(fg), hex_rgb(bg)
    return "#" + "".join(f"{round((a * x + (1 - a) * y) * 255):02x}" for x, y in zip(f, b))


# Alert states (DESIGN.md 7a): text on the opaque lit rows, the solid badges, and the edge / folder colour (3:1).
ROW_PAIRS = [  # (row background, status colour)
    ("color.status.attentionRow", "color.status.attention"),
    ("color.status.errorRow", "color.status.error"),
    ("color.status.doneRow", "color.status.done"),
]
BADGES = [  # (label, text, fill)
    ("Needs you badge", "color.status.onAttention", "color.status.attention"),
    ("Failed badge", "color.status.onError", "color.status.error"),
    ("Done badge", "color.status.done", "color.status.doneRow"),
    ("Close button, hovered", "color.caption.onClose", "color.caption.closeHover"),
]


def state_report(t: dict) -> tuple[list[str], int]:
    lines, fails = ["", "| row | status text (4.5) | primary (4.5) | secondary (4.5) | status as edge / folder vs surface.1 and row (3) |", "|---|---|---|---|---|"], 0
    for row, st in ROW_PAIRS:
        bg = t[row]
        rs = [ratio(t[st], bg), ratio(t["color.text.primary"], bg), ratio(t["color.text.secondary"], bg)]
        edge = min(ratio(t[st], bg), ratio(t[st], t["color.surface.1"]))
        ok = all(r >= 4.5 for r in rs) and edge >= 3.0
        fails += 0 if ok else 1
        lines.append(f"| {row.split('.')[-1]} `{bg}` | {rs[0]:.2f} | {rs[1]:.2f} | {rs[2]:.2f} | {edge:.2f} {'pass' if ok else 'FAIL'} |")
    for label, fg, bg in BADGES:
        r = ratio(t[fg], t[bg])
        fails += 0 if r >= 4.5 else 1
        lines.append(f"{label}: {fg.replace('color.', '')} on {bg.replace('color.', '')} = **{r:.2f}** {'pass' if r >= 4.5 else 'FAIL'} (4.5)")
    return lines, fails


def lab(h: str) -> tuple[float, float, float]:
    def ch(c):
        return c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4
    r, g, b = (ch(c) for c in hex_rgb(h))
    x = (0.4124 * r + 0.3576 * g + 0.1805 * b) / 0.95047
    y = 0.2126 * r + 0.7152 * g + 0.0722 * b
    z = (0.0193 * r + 0.1192 * g + 0.9505 * b) / 1.08883
    f = lambda t: t ** (1 / 3) if t > 216 / 24389 else (24389 / 27 * t + 16) / 116  # noqa: E731
    return 116 * f(y) - 16, 500 * (f(x) - f(y)), 200 * (f(y) - f(z))


def delta_e(a: str, b: str) -> float:
    """CIE76 colour difference of two hex colours."""
    return math.dist(lab(a), lab(b))


# Terminal chips (DESIGN 7b): ownership colours that must never read as a state.
CHIP_APART = 20.0  # CIE76, from every status colour, the accent and each other chip
CHIP_STATUS = ["color.status.working", "color.status.done", "color.status.attention", "color.status.error",
               "color.status.idle", "color.status.review", "color.accent.base"]


def chip_report(t: dict) -> tuple[list[str], int]:
    """Each chip: its numeral (chip.on) at 4.5:1, the chip itself at 3:1 on every surface and the
    terminal panel (a pane header's), and at least CHIP_APART from every status colour, the accent
    and every other chip."""
    chips = sorted(k for k in t if k.startswith("color.chip.") and k != "color.chip.on")
    lines, fails = ["", "| chip | numeral (4.5) | worst surface (3) | nearest status or accent (dE 20) | nearest chip (dE 20) |", "|---|---|---|---|---|"], 0
    for c in chips:
        num = ratio(t["color.chip.on"], t[c])
        surf = min(ratio(t[c], t[s]) for s in SURFACES + ["color.surface.terminal"])
        near = min((delta_e(t[c], t[s]), s) for s in CHIP_STATUS)
        other = min(delta_e(t[c], t[o]) for o in chips if o != c)
        ok = num >= 4.5 and surf >= 3.0 and near[0] >= CHIP_APART and other >= CHIP_APART
        fails += 0 if ok else 1
        lines.append(f"| {c.split('.')[-1]} `{t[c]}` | {num:.2f} | {surf:.2f} | {near[1].replace('color.', '')} {near[0]:.1f} | {other:.1f} {'pass' if ok else 'FAIL'} |")
    return lines, fails


def report() -> tuple[str, int]:
    lines, fails = [], 0
    for name in ("dark", "light"):
        t = flat(TOKENS["themes"][name])
        lines.append(f"\n### {name}\n")
        lines.append("| foreground | min | " + " | ".join(s.split(".")[-1] for s in SURFACES) + " | worst |")
        lines.append("|---|---|" + "---|" * (len(SURFACES) + 1))
        for fg, need in TEXT_PAIRS + NONTEXT_PAIRS:
            rs = [ratio(t[fg], t[s]) for s in SURFACES]
            worst = min(rs)
            ok = worst >= need
            fails += 0 if ok else 1
            cells = " | ".join(f"{r:.2f}" for r in rs)
            lines.append(f"| {fg.replace('color.', '')} `{t[fg]}` | {need} | {cells} | **{worst:.2f}** {'pass' if ok else 'FAIL'} |")
        # solid accent button
        r = ratio(t["color.text.onAccent"], t["color.accent.fill"])
        fails += 0 if r >= 4.5 else 1
        lines.append(f"\nSolid gold button: text.onAccent on accent.fill = **{r:.2f}** {'pass' if r >= 4.5 else 'FAIL'} (4.5)")
        r = ratio(t["color.text.accent"], t["color.accent.quiet"])
        fails += 0 if r >= 4.5 else 1
        lines.append(f"Quiet gold button: text.accent on accent.quiet = **{r:.2f}** {'pass' if r >= 4.5 else 'FAIL'} (4.5)")
        r = ratio(t["color.text.accent"], t["color.accent.quietHover"])
        fails += 0 if r >= 4.5 else 1
        lines.append(f"Quiet gold button, hovered: text.accent on accent.quietHover = **{r:.2f}** {'pass' if r >= 4.5 else 'FAIL'} (4.5)")
        r = ratio(t["color.text.primary"], t["color.accent.quiet"])
        lines.append(f"Quiet gold button: text.primary on accent.quiet = **{r:.2f}**")
        bg = t["terminal.background"]
        row = []
        for k in TERMINAL_FG:
            rr = ratio(t[f"terminal.{k}"], bg)
            need = 4.5
            fails += 0 if rr >= need else 1
            row.append(f"{k} {rr:.2f}{'' if rr >= need else ' FAIL'}")
        lines.append(f"\nTerminal on `{bg}` (4.5 each): " + ", ".join(row))
        # The cursor, a non-text mark (3:1); and no seam: the terminal panel is the terminal's background.
        r = ratio(t["terminal.cursor"], bg)
        fails += 0 if r >= 3.0 else 1
        lines.append(f"Terminal cursor on its background = **{r:.2f}** {'pass' if r >= 3.0 else 'FAIL'} (3)")
        seam = t["color.surface.terminal"] == bg
        fails += 0 if seam else 1
        lines.append(f"Terminal panel (surface.terminal `{t['color.surface.terminal']}`) is the terminal's background: {'pass' if seam else 'FAIL'}")
        # unfocused split pane: the screen is drawn at effect.paneDim opacity
        dim = float(TOKENS["effect"]["paneDim"]["$value"])
        worst = min((ratio(mix(t[f"terminal.{k}"], bg, dim), bg), k) for k in TERMINAL_FG)
        ok = worst[0] >= 4.5
        fails += 0 if ok else 1
        lines.append(f"Unfocused split pane, screen at {dim} opacity: worst is {worst[1]} **{worst[0]:.2f}** {'pass' if ok else 'FAIL'} (4.5)")
        more, f2 = state_report(t)
        lines += more
        fails += f2
        more, f2 = chip_report(t)
        lines += more
        fails += f2
    return "\n".join(lines), fails


def main():
    css = build_css()
    if "--check" not in sys.argv:
        (DESIGN / "tokens.css").write_text(css, encoding="utf-8", newline="\n")
        APP.mkdir(parents=True, exist_ok=True)
        for path, text in app_files().items():
            path.write_text(text, encoding="utf-8", newline="\n")
        # The prototype must be one self-contained file, so the tokens are inlined between markers.
        proto = DESIGN / "prototype" / "index.html"
        if proto.exists():
            html = proto.read_text(encoding="utf-8")
            begin, end = "/* TOKENS:BEGIN */", "/* TOKENS:END */"
            if begin in html and end in html:
                head, rest = html.split(begin, 1)
                _, tail = rest.split(end, 1)
                proto.write_text(head + begin + "\n" + css + end + tail, encoding="utf-8", newline="\n")
    text, fails = report()
    print(text)
    print(f"\n{fails} failing pair(s)")
    stale = stale_app_files()
    for path in stale:
        print(f"STALE: {path} differs from tokens.json (run python docs/design/tools/build_tokens.py)")
    if "--check" in sys.argv and (fails or stale):
        sys.exit(1)


if __name__ == "__main__":
    main()
