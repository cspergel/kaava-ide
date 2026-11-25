"""The comparison page: the live app against the prototype and the base mockup, as counts over time.

Usage (from the repo root):
    python docs/design/tools/compare.py

Writes docs/design/compare/index.html, its shots (lossless WebP) and appends this run to
docs/design/compare/history.json. Plan Task 16 (docs/plans/2026-11-24-kaava-look.md).

What it does:
1. builds the app's comparison bundle (`vite build --mode compare`: Tauri's APIs stood in for by
   src/testing/tauri-shim.ts), serves it on 127.0.0.1, and starts the fake supervisor
   (apps/desktop/scripts/fake-supervisor.mjs: a fixed scenario from the committed recordings);
2. opens the app and the prototype in headless Edge (Playwright, channel "msedge", the engine
   WebView2 uses) at 1440x900 with reduced motion, in each state the prototype's screenshots show
   **where the app has it**;
3. measures, for each state:
   - layout: each zone's box (DESIGN §3) in the app against the same zone in the prototype, within
     1 px;
   - colour: each zone's flat colour (the most common colour of the zone: text and icons do not
     pull it) in the app's screenshot against the prototype's, CIE76 delta E within 2;
   - states: which of the prototype's states the app has at all;
4. writes the page (per state: side by side, an onion-skin slider and a difference view, with the
   base mockup beside them as a reference only), with counts, never percentages (DESIGN principle 9);
5. appends {commit, date, counts} to history.json; the page lists every run.

Needs what screenshots.py needs (Python Playwright, Microsoft Edge, Pillow), and the desktop app's
node_modules. Nothing is downloaded. Headless Edge has no window, so nothing takes the foreground.
"""
from __future__ import annotations

import contextlib
import datetime as dt
import functools
import html
import http.server
import io
import json
import math
import os
import subprocess
import sys
import tempfile
import threading
from collections import Counter
from pathlib import Path

REPO = Path(__file__).resolve().parents[3]
DESIGN = REPO / "docs" / "design"
DESKTOP = REPO / "apps" / "desktop"
# The app measured: this repo's, or another tree's (`--source <repo>`, a worktree of an earlier
# commit, for a "before").
SOURCE = DESKTOP
OUT = DESIGN / "compare"
PROTOTYPE = DESIGN / "prototype" / "index.html"
MOCKUP = REPO / "planning docs" / "mockups" / "ChatGPT Image Nov 22, 2026, 11_53_13 AM.png"
W, H = 1440, 900
# The prototype's own screenshots (screenshots.py: the same Edge, size and settings as here), shown
# on the page from where they are committed, so they are not stored twice.
PROTO_SHOTS = "../prototype/screenshots"

LAYOUT_TOLERANCE_PX = 1
COLOUR_TOLERANCE_DE = 2.0

# Small windows (the app only; the prototype is drawn for 1440x900): each of the header's controls
# whole in the header's room, from the work column's left edge (the project name bleeds into the
# padding on hover) to the header's right edge (past it a control is cut off, or runs under the
# rail), and none squeezed to nothing. At 640x400 Customize ran 15 px past it and the name was 12 px.
NARROW_SIZES = [(640, 400), (800, 500), (1280, 820)]
NARROW_CONTROLS = [("project name", ".crumbs .proj-name"), ("status pill", ".header .pill"), ("Customize", ".header .customize")]
NARROW_MIN_WIDTH = 24

# Every state the prototype's screenshots show (docs/design/prototype/screenshots), with the
# prototype's query, and how the app is brought there: None if the app does not have it yet.
STATES = [
    # name, prototype query, app setup (None: not built)
    ("s01-agents", "", {"layout": "agents"}),
    ("s01-focus", "layout=focus&toast=0", {"layout": "focus", "toast": False}),
    ("s01-dev", "layout=dev&toast=0", None),
    # Customize open at its layouts: the app lists them in the menu itself, the prototype in a flyout.
    ("customize-layout", "open=layout&toast=0", {"layout": "agents", "open": "customize", "toast": False}),
    ("plan-preview", "open=plan&plan=feature&toast=0", None),
    ("peek-agent", "open=peek&peek=impl&toast=0", None),
    ("attention-queue", "sim=need&open=queue", {"layout": "agents", "open": "queue"}),
    ("s01-light-agents", "theme=light&toast=0", {"layout": "agents", "theme": "light", "toast": False}),
    ("sidebar-alerts", "sim=done,need", {"layout": "agents"}),
    ("split-focus-watch", "split=h2&watch=ss2&toast=0", {"layout": "agents", "split": True, "toast": False}),
    ("split-collision", "sim=collision&toast=0", None),
    ("build-map", "view=map&map=kaava&task=2.4&toast=0", None),
    ("build-map-revision", "sim=plan&toast=0", None),
]

# The zones of DESIGN §3, by the class both the app and the prototype give them: (check, selector,
# the box's side or size). A zone absent in a state (the rail in Focus) is checked absent in both.
ZONES = [
    ("top bar height", ".topbar", "height"),
    ("sidebar width", ".sidebar", "width"),
    ("header height", ".work .header", "height"),
    ("tab row height", ".tabrow", "height"),
    ("rail width", ".rail", "width"),
    ("status bar height", ".statusbar", "height"),
    ("terminal panel left", ".stage", "left"),
    ("terminal panel top", ".stage", "top"),
    ("terminal panel width", ".stage", "width"),
    ("terminal panel height", ".stage", "height"),
]
SPLIT_ZONES = [("pane header height", ".pane-head", "height")]

# Elements inside the zones, where density and type show (added with the polish pass, C2): (check,
# the app's selector, the prototype's, the box's side or size, or "font": the computed font size).
# The first match of each selector; one absent in either page is not compared.
ELEMENTS = [
    ("project row height", ".projects .proj", ".projects .proj", "height"),
    ("project name size", ".projects .proj .name", ".projects .proj .name", "font"),
    ("sidebar heading size", ".side-head h2", ".side-head h2", "font"),
    ("tab height", "#tabs .tab", ".tabs .tab", "height"),
    ("tab text size", "#tabs .tab", ".tabs .tab", "font"),
    ("terminal strip height", ".strip", ".term-head", "height"),
    ("rail heading size", ".rail h2", ".rail-head h2", "font"),
    ("rail card height", ".rail .card", ".rail .card", "height"),
    ("status bar text size", ".statusbar .sb", ".statusbar .sb", "font"),
    ("brand mark width", ".brand svg", ".brand svg", "width"),
    ("brand word size", ".brand b", ".brand b", "font"),
    ("Customize height", ".header .customize", ".header .customize", "height"),
    ("pill height", ".header .pill", ".header .pill", "height"),
]

# The zones whose flat colour is compared (selector of the zone, in both).
COLOUR_ZONES = [
    ("top bar", ".topbar"),
    ("sidebar", ".sidebar"),
    ("header", ".work .header"),
    ("rail", ".rail"),
    ("status bar", ".statusbar"),
    ("terminal", ".stage"),
]


# ---- the checks (pure; test_compare.py) ----

def zone_ok(app: float | None, proto: float | None, tolerance: float = LAYOUT_TOLERANCE_PX) -> bool:
    """A zone's side or size matches within `tolerance` px; absent in both also matches."""
    if app is None or proto is None:
        return app is None and proto is None
    return abs(app - proto) <= tolerance


def flat_colour(image, box: tuple[int, int, int, int]) -> tuple[int, int, int]:
    """The most common colour of `box` (left, top, right, bottom) in `image` (a Pillow image): a
    zone's flat background, which text strokes and icons, a small share of its pixels, do not move
    (a mean would)."""
    region = image.convert("RGB").crop(box)
    counts = Counter(region.get_flattened_data() if hasattr(region, "get_flattened_data") else region.getdata())
    return counts.most_common(1)[0][0]


def _lab(rgb: tuple[int, int, int]) -> tuple[float, float, float]:
    def lin(c: float) -> float:
        c /= 255
        return c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4
    r, g, b = (lin(c) for c in rgb)
    x = (0.4124 * r + 0.3576 * g + 0.1805 * b) / 0.95047
    y = 0.2126 * r + 0.7152 * g + 0.0722 * b
    z = (0.0193 * r + 0.1192 * g + 0.9505 * b) / 1.08883
    f = lambda t: t ** (1 / 3) if t > 216 / 24389 else (24389 / 27 * t + 16) / 116  # noqa: E731
    fx, fy, fz = f(x), f(y), f(z)
    return 116 * fy - 16, 500 * (fx - fy), 200 * (fy - fz)


def delta_e(a: tuple[int, int, int], b: tuple[int, int, int]) -> float:
    """CIE76 colour difference."""
    return math.dist(_lab(a), _lab(b))


def colour_ok(a: tuple[int, int, int], b: tuple[int, int, int], tolerance: float = COLOUR_TOLERANCE_DE) -> bool:
    return delta_e(a, b) <= tolerance


def state_list(states=STATES) -> list[tuple[str, str]]:
    """Each of the prototype's states, "built" or "not built": a state the app does not have is
    counted as not built, never as a failed check."""
    return [(name, "built" if setup is not None else "not built") for name, _q, setup in states]


def append_history(history: list[dict], run: dict) -> list[dict]:
    """The history with `run` added at the end; earlier runs are kept exactly as they were."""
    return [*history, dict(run)]


def fits(box: dict | None, bounds: dict | None, min_width: float = NARROW_MIN_WIDTH) -> bool:
    """A control's box (left, width) lies whole within `bounds` (left, width: the header's room),
    within half a pixel, and is at least `min_width` wide: not cut off, not under the next zone, not
    squeezed away."""
    if not box or not bounds:
        return False
    return (box["width"] >= min_width and box["left"] >= bounds["left"] - 0.5
            and box["left"] + box["width"] <= bounds["left"] + bounds["width"] + 0.5)


def counts_line(c: dict) -> str:
    line = f"Layout {c['layout'][0]} of {c['layout'][1]} · Colour {c['colour'][0]} of {c['colour'][1]} · States {c['states'][0]} of {c['states'][1]} built"
    return line + (f" · Fit {c['fit'][0]} of {c['fit'][1]}" if "fit" in c else "")


# ---- driving the app and the prototype ----

@contextlib.contextmanager
def serve_dir(root: Path):
    class Quiet(http.server.SimpleHTTPRequestHandler):
        def log_message(self, *args) -> None:  # no line per request
            pass

    handler = functools.partial(Quiet, directory=str(root))
    httpd = http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler)
    t = threading.Thread(target=httpd.serve_forever, daemon=True)
    t.start()
    try:
        yield httpd.server_address[1]
    finally:
        httpd.shutdown()


@contextlib.contextmanager
def fake_supervisor():
    """Starts the fake supervisor (no console window) and stops it, by its own handle, at the end."""
    flags = getattr(subprocess, "CREATE_NO_WINDOW", 0)
    proc = subprocess.Popen(["node", str(SOURCE / "scripts" / "fake-supervisor.mjs")], stdout=subprocess.PIPE, text=True, creationflags=flags)
    try:
        line = proc.stdout.readline().strip()
        if not line.startswith("port "):
            raise RuntimeError(f"fake supervisor did not start: {line!r}")
        yield int(line.split()[1])
    finally:
        proc.terminate()
        proc.wait(timeout=10)


def build_bundle(out: Path) -> None:
    pnpm = "pnpm.cmd" if os.name == "nt" else "pnpm"
    subprocess.run([pnpm, "exec", "vite", "build", "--mode", "compare", "--outDir", str(out), "--emptyOutDir"], cwd=SOURCE, check=True,
                   stdout=subprocess.DEVNULL, creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))


BOXES_JS = """(sels) => Object.fromEntries(sels.map((s) => {
  const el = document.querySelector(s);
  if (!el) return [s, null];
  const r = el.getBoundingClientRect();
  if (r.width === 0 && r.height === 0) return [s, null];
  return [s, { left: r.left, top: r.top, width: r.width, height: r.height, font: parseFloat(getComputedStyle(el).fontSize) }];
}))"""


def boxes(page, selectors: list[str]) -> dict:
    return page.evaluate(BOXES_JS, selectors)


def shoot_prototype(browser, query: str):
    page = browser.new_page(viewport={"width": W, "height": H}, device_scale_factor=1)
    page.emulate_media(reduced_motion="reduce")
    page.goto(PROTOTYPE.as_uri() + "?" + "&".join(x for x in (query, "demo=0") if x))
    page.wait_for_load_state("networkidle")
    page.evaluate("document.fonts.ready")
    page.wait_for_timeout(350)
    return page


def shoot_app(browser, http_port: int, fake_port: int, setup: dict, size: tuple[int, int] = (W, H)):
    page = browser.new_page(viewport={"width": size[0], "height": size[1]}, device_scale_factor=1)
    page.emulate_media(reduced_motion="reduce")
    prefs = {"kaava.layout": setup.get("layout", "agents"), "kaava.theme": setup.get("theme", "dark")}
    page.add_init_script("".join(f"localStorage.setItem({json.dumps(k)}, {json.dumps(v)});" for k, v in prefs.items()))
    page.goto(f"http://127.0.0.1:{http_port}/index.html?port={fake_port}")
    # Every project row, the shown terminal drawn, and the alerts in (the ends come 200 ms after).
    page.wait_for_function("document.querySelectorAll('#sidebar [data-project]').length >= 7")
    page.wait_for_selector(".pane.active .xterm-screen")
    page.wait_for_timeout(900)
    if setup.get("open") == "queue":
        page.click("#header .pill")
        page.wait_for_selector("#overlays [role='dialog']")
    if setup.get("open") == "customize":
        page.click("#header .customize")
        page.wait_for_selector("#overlays .customize-menu")
        page.mouse.move(0, H - 1)
    if setup.get("split"):
        page.click("#tab-actions .split-btn")
        page.click("#overlays [role='menuitemradio']:has-text('Side by side')")
        page.wait_for_selector("#paneheads .cell")
        page.click("#paneheads .cell-b [aria-label='Watch only: refuse typing in this pane']")
    if setup.get("toast") is False:
        page.add_style_tag(content=".toast-region { display: none !important; }")
    page.evaluate("document.fonts.ready")
    page.wait_for_timeout(400)
    return page


def png_of(page):
    from PIL import Image
    return Image.open(io.BytesIO(page.screenshot(type="png"))).convert("RGB")


def save_webp(img, path: Path) -> None:
    img.save(path, "WEBP", lossless=True, quality=100, method=6)


def measure(app_page, proto_page, app_img, proto_img, split: bool) -> dict:
    zones = ZONES + (SPLIT_ZONES if split else [])
    sels = sorted({s for _n, s, _k in zones} | {s for _n, s in COLOUR_ZONES})
    a, p = boxes(app_page, sels), boxes(proto_page, sels)
    layout = []
    for name, sel, key in zones:
        av = a[sel][key] if a.get(sel) else None
        pv = p[sel][key] if p.get(sel) else None
        layout.append({"check": name, "app": av, "prototype": pv, "ok": zone_ok(av, pv)})
    ae = boxes(app_page, sorted({e[1] for e in ELEMENTS}))
    pe = boxes(proto_page, sorted({e[2] for e in ELEMENTS}))
    for name, asel, psel, key in ELEMENTS:
        if not ae.get(asel) or not pe.get(psel):
            continue
        av, pv = ae[asel][key], pe[psel][key]
        layout.append({"check": name, "app": av, "prototype": pv, "ok": zone_ok(av, pv)})
    colour = []
    for name, sel in COLOUR_ZONES:
        ab, pb = a.get(sel), p.get(sel)
        if not ab or not pb:
            continue
        box = lambda b: (int(b["left"]) + 1, int(b["top"]) + 1, int(b["left"] + b["width"]) - 1, int(b["top"] + b["height"]) - 1)  # noqa: E731
        ac, pc = flat_colour(app_img, box(ab)), flat_colour(proto_img, box(pb))
        colour.append({"check": name, "app": "#%02x%02x%02x" % ac, "prototype": "#%02x%02x%02x" % pc, "deltaE": round(delta_e(ac, pc), 2), "ok": colour_ok(ac, pc)})
    return {"layout": layout, "colour": colour}


def commit(where: Path = REPO) -> str:
    """The tree's commit, `+changes` if the app's sources differ from it."""
    try:
        sha = subprocess.run(["git", "rev-parse", "--short", "HEAD"], cwd=where, capture_output=True, text=True, check=True).stdout.strip()
        dirty = subprocess.run(["git", "status", "--porcelain", "--", "."], cwd=where, capture_output=True, text=True, check=True).stdout.strip()
        return sha + ("+changes" if dirty else "")
    except (OSError, subprocess.CalledProcessError):
        return "unknown"


# ---- the page ----

PAGE_CSS = """
:root { color-scheme: dark; --bg: #0a1120; --fg: #e6ebf5; --muted: #9aa6bd; --line: #2a3a58; --ok: #4fbf8a; --bad: #e0625a; --accent: #d6b25e; }
* { box-sizing: border-box; }
body { margin: 0; background: var(--bg); color: var(--fg); font: 14px/1.45 "Segoe UI Variable", "Segoe UI", system-ui, sans-serif; }
main { max-width: 1480px; margin: 0 auto; padding: 24px 16px 64px; }
h1 { font-size: 22px; margin: 0 0 4px; } h2 { font-size: 17px; margin: 0; } p { color: var(--muted); margin: 4px 0 16px; }
.totals { font-size: 16px; color: var(--accent); margin: 8px 0 20px; }
table { border-collapse: collapse; font-size: 13px; }
td, th { border-bottom: 1px solid var(--line); padding: 4px 10px 4px 0; text-align: left; font-weight: 400; }
th { color: var(--muted); }
.ok { color: var(--ok); } .bad { color: var(--bad); } .nb { color: var(--muted); }
section.state { border-top: 1px solid var(--line); padding: 20px 0; }
.head { display: flex; gap: 16px; align-items: baseline; flex-wrap: wrap; }
.views { display: flex; gap: 8px; margin: 12px 0; }
.views label { border: 1px solid var(--line); border-radius: 6px; padding: 3px 10px; cursor: pointer; }
.views input { display: none; }
.views input:checked + span { color: var(--accent); }
.pair { display: grid; grid-template-columns: 1fr 1fr; gap: 8px; }
.pair figure, .stack { margin: 0; }
figcaption { color: var(--muted); font-size: 12px; margin-bottom: 4px; }
img { width: 100%; height: auto; display: block; border: 1px solid var(--line); }
.stack { position: relative; max-width: 1440px; }
.stack img + img { position: absolute; inset: 0; }
.diff img + img { mix-blend-mode: difference; }
.view { display: none; } .state[data-view="side"] .side, .state[data-view="onion"] .onion, .state[data-view="diff"] .diff { display: block; }
.state[data-view="side"] .side.pair { display: grid; }
details { margin-top: 10px; } summary { cursor: pointer; color: var(--muted); }
.ref { max-width: 720px; }
"""

PAGE_JS = """
document.querySelectorAll('.state').forEach((s) => {
  s.querySelectorAll('.views input').forEach((i) => i.addEventListener('change', () => { s.dataset.view = i.value; }));
  const r = s.querySelector('input[type=range]');
  const top = s.querySelector('.onion img + img');
  if (r && top) r.addEventListener('input', () => { top.style.opacity = r.value / 100; });
});
"""


def render_page(results: list[dict], totals: dict, history: list[dict], mockup: str | None, fit: list[dict] | None = None) -> str:
    e = html.escape
    rows = []
    for r in results:
        name = e(r["name"])
        if r["status"] != "built":
            rows.append(f'<section class="state"><div class="head"><h2>{name}</h2><span class="nb">not built in the app yet</span></div>'
                        f'<figure class="ref"><figcaption>Prototype</figcaption><img src="{PROTO_SHOTS}/{name}.webp" alt="The prototype: {name}" loading="lazy"></figure></section>')
            continue
        lay = r["checks"]["layout"]
        col = r["checks"]["colour"]
        lo, co = sum(c["ok"] for c in lay), sum(c["ok"] for c in col)
        table = "".join(
            f'<tr><td>{e(c["check"])}</td><td>{"" if c["app"] is None else round(c["app"], 1)}</td><td>{"" if c["prototype"] is None else round(c["prototype"], 1)}</td>'
            f'<td class="{"ok" if c["ok"] else "bad"}">{"match" if c["ok"] else "differs"}</td></tr>' for c in lay)
        ctable = "".join(
            f'<tr><td>{e(c["check"])}</td><td>{c["app"]}</td><td>{c["prototype"]}</td><td>{c["deltaE"]}</td>'
            f'<td class="{"ok" if c["ok"] else "bad"}">{"match" if c["ok"] else "differs"}</td></tr>' for c in col)
        app, proto = f"shots/{name}-app.webp", f"{PROTO_SHOTS}/{name}.webp"
        rows.append(f"""<section class="state" data-view="side"><div class="head"><h2>{name}</h2><span>Layout {lo} of {len(lay)} · Colour {co} of {len(col)}</span></div>
<div class="views"><label><input type="radio" name="v-{name}" value="side" checked><span>Side by side</span></label><label><input type="radio" name="v-{name}" value="onion"><span>Onion skin</span></label><label><input type="radio" name="v-{name}" value="diff"><span>Difference</span></label></div>
<div class="view side pair"><figure><figcaption>The app</figcaption><img src="{app}" alt="The app: {name}" loading="lazy"></figure><figure><figcaption>The prototype</figcaption><img src="{proto}" alt="The prototype: {name}" loading="lazy"></figure></div>
<div class="view onion"><input type="range" min="0" max="100" value="50" aria-label="The app's opacity over the prototype"><div class="stack"><img src="{proto}" alt=""><img src="{app}" alt="" style="opacity:.5"></div></div>
<div class="view diff"><div class="stack"><img src="{proto}" alt=""><img src="{app}" alt=""></div></div>
<details><summary>The checks</summary><table><tr><th>Layout</th><th>app px</th><th>prototype px</th><th></th></tr>{table}</table>
<table><tr><th>Colour</th><th>app</th><th>prototype</th><th>delta E</th><th></th></tr>{ctable}</table></details></section>""")
    hist = "".join(f'<tr><td>{e(h["date"])}</td><td>{e(h["commit"])}</td><td>{e(counts_line(h["counts"]))}</td></tr>' for h in reversed(history))
    ref = (f'<details><summary>The base mockup (a reference only: other size and content, not compared)</summary>'
           f'<figure class="ref"><img src="shots/{mockup}" alt="The base mockup" loading="lazy"></figure></details>') if mockup else ""
    if fit:
        ftable = "".join(f'<tr><td>{e(f["size"])}</td><td>{e(f["check"])}</td><td>{"" if not f["box"] else round(f["box"]["width"], 1)}</td>'
                         f'<td class="{"ok" if f["ok"] else "bad"}">{"fits" if f["ok"] else "cut off"}</td></tr>' for f in fit)
        ref += (f'<h2 style="margin-top:20px">Small windows</h2><p>The app alone, in the Agents layout: each of the header\'s controls whole between the work column\'s left edge '
                f'and the header\'s right edge (not cut off, not under the rail) and at least {NARROW_MIN_WIDTH} px wide.</p>'
                f'<table><tr><th>Window</th><th>Control</th><th>width px</th><th></th></tr>{ftable}</table>')
    return f"""<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>Kaava against the prototype</title><style>{PAGE_CSS}</style></head>
<body><main>
<h1>Kaava against the prototype</h1>
<p>The live app (headless Edge, 1440x900, a fixed scenario from the committed recordings) beside the prototype's screenshots. Layout: each zone of DESIGN §3 within {LAYOUT_TOLERANCE_PX} px of the prototype's. Colour: each zone's flat colour within delta E {COLOUR_TOLERANCE_DE:g} of the prototype's. Written by docs/design/tools/compare.py.</p>
<div class="totals">{e(counts_line(totals))}</div>
{ref}
<h2 style="margin-top:20px">Runs</h2><table><tr><th>Date</th><th>Commit</th><th>Counts</th></tr>{hist}</table>
{''.join(rows)}
</main><script>{PAGE_JS}</script></body></html>
"""


def main() -> int:
    global SOURCE
    if "--source" in sys.argv:
        SOURCE = Path(sys.argv[sys.argv.index("--source") + 1]).resolve() / "apps" / "desktop"
    from PIL import Image
    from playwright.sync_api import sync_playwright

    shots = OUT / "shots"
    shots.mkdir(parents=True, exist_ok=True)
    results, fit = [], []
    with tempfile.TemporaryDirectory(prefix="kaava-compare-") as tmp:
        bundle = Path(tmp) / "dist"
        build_bundle(bundle)
        with serve_dir(bundle) as http_port, fake_supervisor() as fake_port, sync_playwright() as p:
            browser = p.chromium.launch(channel="msedge", headless=True)
            for name, query, setup in STATES:
                proto_page = shoot_prototype(browser, query)
                proto_img = png_of(proto_page)
                if setup is None:
                    proto_page.close()
                    results.append({"name": name, "status": "not built"})
                    print(f"{name}: not built")
                    continue
                app_page = shoot_app(browser, http_port, fake_port, setup)
                app_img = png_of(app_page)
                save_webp(app_img, shots / f"{name}-app.webp")
                checks = measure(app_page, proto_page, app_img, proto_img, bool(setup.get("split")))
                app_page.close()
                proto_page.close()
                results.append({"name": name, "status": "built", "checks": checks})
                print(f"{name}: layout {sum(c['ok'] for c in checks['layout'])} of {len(checks['layout'])}, colour {sum(c['ok'] for c in checks['colour'])} of {len(checks['colour'])}")
            for w, h in NARROW_SIZES:
                app_page = shoot_app(browser, http_port, fake_port, {"layout": "agents", "toast": False}, (w, h))
                got = boxes(app_page, [".work", ".work .header"] + [s for _n, s in NARROW_CONTROLS])
                app_page.close()
                work, header = got.get(".work"), got.get(".work .header")
                room = {"left": work["left"], "width": header["left"] + header["width"] - work["left"]} if work and header else None
                for label, sel in NARROW_CONTROLS:
                    ok = fits(got.get(sel), room)
                    fit.append({"size": f"{w}x{h}", "check": label, "box": got.get(sel), "ok": ok})
                print(f"narrow {w}x{h}: {sum(f['ok'] for f in fit if f['size'] == f'{w}x{h}')} of {len(NARROW_CONTROLS)} fit")
            browser.close()
    mockup = None
    if MOCKUP.exists():
        img = Image.open(MOCKUP).convert("RGB")
        img.thumbnail((1200, 1200))
        img.save(shots / "mockup.webp", "WEBP", quality=82, method=6)
        mockup = "mockup.webp"
    built = [r for r in results if r["status"] == "built"]
    totals = {
        "layout": [sum(c["ok"] for r in built for c in r["checks"]["layout"]), sum(len(r["checks"]["layout"]) for r in built)],
        "colour": [sum(c["ok"] for r in built for c in r["checks"]["colour"]), sum(len(r["checks"]["colour"]) for r in built)],
        "states": [len(built), len(results)],
        "fit": [sum(f["ok"] for f in fit), len(fit)],
    }
    hist_path = OUT / "history.json"
    history = json.loads(hist_path.read_text(encoding="utf-8")) if hist_path.exists() else []
    history = append_history(history, {"commit": commit(SOURCE), "date": dt.datetime.now().strftime("%Y-%m-%d %H:%M"), "counts": totals})
    hist_path.write_text(json.dumps(history, indent=1) + "\n", encoding="utf-8", newline="\n")
    (OUT / "results.json").write_text(json.dumps(results, indent=1) + "\n", encoding="utf-8", newline="\n")
    (OUT / "index.html").write_text(render_page(results, totals, history, mockup, fit), encoding="utf-8", newline="\n")
    keep = {f"{r['name']}-app.webp" for r in results if r["status"] == "built"} | ({mockup} if mockup else set())
    for f in shots.iterdir():
        if f.name not in keep:
            f.unlink()
    size = sum(f.stat().st_size for f in shots.iterdir())
    print(counts_line(totals), f"· shots {size / 1024 / 1024:.2f} MB")
    return 0


if __name__ == "__main__":
    sys.exit(main())
