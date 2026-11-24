"""Render the prototype in headless Edge and save screenshots, plus a mockup-vs-prototype comparison.

Usage (from the repo root):
    python docs/design/tools/screenshots.py

Needs: Python Playwright (`pip install playwright`) and Microsoft Edge (uses channel="msedge",
so no browser download). Pillow for the comparison image.
"""
from pathlib import Path

from playwright.sync_api import sync_playwright

DESIGN = Path(__file__).resolve().parent.parent
PAGE = (DESIGN / "prototype" / "index.html").as_uri()
OUT = DESIGN / "prototype" / "screenshots"
MOCKUP = DESIGN.parent.parent / "planning docs" / "mockups" / "ChatGPT Image Nov 22, 2026, 11_53_13 AM.png"

SHOTS = [
    # name, width, height, query
    ("s01-agents-1920", 1920, 1080, ""),
    ("s01-agents-1440", 1440, 900, ""),
    ("s01-agents-preview-grid-1920", 1920, 1080, "grid=1&toast=0"),
    ("s01-focus-1920", 1920, 1080, "layout=focus"),
    ("s01-dev-1920", 1920, 1080, "layout=dev&toast=0"),
    ("s01-dev-1440", 1440, 900, "layout=dev&toast=0"),
    ("s01-light-agents-1920", 1920, 1080, "theme=light"),
    ("s01-light-dev-1440", 1440, 900, "theme=light&layout=dev&toast=0"),
    ("customize-layout-1920", 1920, 1080, "open=layout&toast=0"),
    ("customize-1440", 1440, 900, "open=customize&toast=0"),
    ("start-1440", 1440, 900, "open=start&toast=0"),
    ("plan-preview-1440", 1440, 900, "open=plan&plan=feature&toast=0"),
    ("peek-agent-1920", 1920, 1080, "open=peek&peek=impl&toast=0"),
    ("peek-tab-1440", 1440, 900, "open=tabpeek&toast=0"),
    ("attention-queue-1440", 1440, 900, "open=queue"),
    ("palette-insert-1920", 1920, 1080, "open=insert&toast=0"),
    ("strategy-studio-1920", 1920, 1080, "open=studio&toast=0"),
    ("strategy-studio-light-1440", 1440, 900, "open=studio&toast=0&theme=light"),
]


def compare(proto: Path, out: Path) -> None:
    """Stack the base mockup (scaled to the same width) above the prototype screenshot."""
    from PIL import Image, ImageDraw

    a = Image.open(MOCKUP).convert("RGB")
    b = Image.open(proto).convert("RGB")
    w = b.width
    a = a.resize((w, round(a.height * w / a.width)), Image.LANCZOS)
    band = 44
    img = Image.new("RGB", (w, a.height + b.height + band * 2), (2, 9, 20))
    d = ImageDraw.Draw(img)
    d.text((16, 14), "Base mockup (ChatGPT Image Nov 22, 2026, 11_53_13 AM.png), scaled", fill=(240, 212, 140))
    img.paste(a, (0, band))
    d.text((16, a.height + band + 14), f"Prototype: {proto.name}", fill=(240, 212, 140))
    img.paste(b, (0, a.height + band * 2))
    img.save(out, optimize=True)


def main() -> None:
    OUT.mkdir(parents=True, exist_ok=True)
    with sync_playwright() as p:
        browser = p.chromium.launch(channel="msedge", headless=True)
        for name, w, h, query in SHOTS:
            page = browser.new_page(viewport={"width": w, "height": h}, device_scale_factor=1)
            page.emulate_media(reduced_motion="reduce")  # screenshots without mid-transition frames
            page.goto(PAGE + ("?" + query if query else ""))
            page.wait_for_load_state("networkidle")
            page.evaluate("document.fonts.ready")
            page.wait_for_timeout(350)
            page.screenshot(path=str(OUT / f"{name}.png"))
            page.close()
            print("saved", name)
        browser.close()
    if MOCKUP.exists():
        compare(OUT / "s01-agents-1920.png", OUT / "compare-base-vs-agents-1920.png")
        print("saved compare-base-vs-agents-1920")


if __name__ == "__main__":
    main()
