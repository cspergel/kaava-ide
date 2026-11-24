"""Generate tokens.css from tokens.json and print the WCAG contrast report.

Usage (from the repo root):
    python docs/design/tools/build_tokens.py          # writes docs/design/tokens.css, prints the report
    python docs/design/tools/build_tokens.py --check  # exits 1 if any required pair fails

No third-party packages.
"""
import json
import re
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
DESIGN = HERE.parent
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


def build_css() -> str:
    dark = theme_vars(TOKENS["themes"]["dark"])
    light = theme_vars(TOKENS["themes"]["light"])
    parts = [
        "/* Kaava design tokens. GENERATED from tokens.json by tools/build_tokens.py; do not edit by hand. */\n",
        "/* Dark (Navy Gold) is the default. Set data-theme=\"light\" on <html> for Ivory / Navy / Gold,\n"
        "   or data-theme=\"auto\" to follow the OS. */\n\n",
        block(":root", shared_vars() + [("color-scheme", "dark")] + dark),
        "\n",
        block(':root[data-theme="light"]', [("color-scheme", "light")] + light),
        "\n@media (prefers-color-scheme: light) {\n",
        "  " + block(':root[data-theme="auto"]', [("color-scheme", "light")] + light, indent="    ").replace("\n}", "\n  }"),
        "}\n",
        "\n/* Dark islands: terminal surfaces (terminal panel, preview tiles, diff, Peek screen) stay dark in the\n"
        "   light theme, so their chrome uses the dark text and border tokens. Mark them class=\"k-dark\". */\n",
        block(':root[data-theme="light"] .k-dark', [("color-scheme", "dark")] + dark),
        "@media (prefers-color-scheme: light) {\n",
        "  " + block(':root[data-theme="auto"] .k-dark', [("color-scheme", "dark")] + dark, indent="    ").replace("\n}", "\n  }"),
        "}\n",
        "\n/* Reduced motion: every duration collapses to zero. One-shot attention pulses are removed in components. */\n",
        "@media (prefers-reduced-motion: reduce) {\n  :root { --k-dur-fast: 0ms; --k-dur-base: 0ms; --k-dur-slow: 0ms; }\n}\n",
    ]
    return "".join(parts)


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
            "color.surface.3", "color.surface.hover", "color.surface.selected"]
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
        # unfocused split pane: the screen is drawn at effect.paneDim opacity
        dim = float(TOKENS["effect"]["paneDim"]["$value"])
        worst = min((ratio(mix(t[f"terminal.{k}"], bg, dim), bg), k) for k in TERMINAL_FG)
        ok = worst[0] >= 4.5
        fails += 0 if ok else 1
        lines.append(f"Unfocused split pane, screen at {dim} opacity: worst is {worst[1]} **{worst[0]:.2f}** {'pass' if ok else 'FAIL'} (4.5)")
        more, f2 = state_report(t)
        lines += more
        fails += f2
    return "\n".join(lines), fails


def main():
    css = build_css()
    if "--check" not in sys.argv:
        (DESIGN / "tokens.css").write_text(css, encoding="utf-8", newline="\n")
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
    if "--check" in sys.argv and fails:
        sys.exit(1)


if __name__ == "__main__":
    main()
