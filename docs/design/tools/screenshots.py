"""Render the prototype in headless Edge and save the essential screenshot set as lossless WebP.

Usage (from the repo root):
    python docs/design/tools/screenshots.py

Needs: Python Playwright (`pip install playwright`) and Microsoft Edge (uses channel="msedge",
so no browser download). Pillow with WebP support for the lossless encode.

The set is deliberately small (8 shots at 1440x900). Any other image in the folder is removed,
so the folder always matches SHOTS.
"""
import io
from pathlib import Path

from PIL import Image
from playwright.sync_api import sync_playwright

DESIGN = Path(__file__).resolve().parent.parent
PAGE = (DESIGN / "prototype" / "index.html").as_uri()
OUT = DESIGN / "prototype" / "screenshots"
W, H = 1440, 900

SHOTS = [
    # name, query
    ("s01-focus", ""),                                   # the default: Focus, with a "done" toast
    ("s01-agents", "layout=agents&toast=0"),
    ("s01-dev", "layout=dev&toast=0"),
    ("customize-layout", "open=layout&toast=0"),         # Customize + Layout & panels flyout
    ("plan-preview", "open=plan&plan=feature&toast=0"),  # team field summoned, Start -> plan preview
    ("peek-agent", "layout=agents&open=peek&peek=impl&toast=0"),
    ("attention-queue", "open=queue"),
    ("s01-light-agents", "theme=light&layout=agents&toast=0"),
]


def main() -> None:
    OUT.mkdir(parents=True, exist_ok=True)
    keep = set()
    with sync_playwright() as p:
        browser = p.chromium.launch(channel="msedge", headless=True)
        for name, query in SHOTS:
            page = browser.new_page(viewport={"width": W, "height": H}, device_scale_factor=1)
            page.emulate_media(reduced_motion="reduce")  # screenshots without mid-transition frames
            page.goto(PAGE + ("?" + query if query else ""))
            page.wait_for_load_state("networkidle")
            page.evaluate("document.fonts.ready")
            page.wait_for_timeout(350)
            png = page.screenshot(type="png")
            page.close()
            out = OUT / f"{name}.webp"
            Image.open(io.BytesIO(png)).convert("RGB").save(out, "WEBP", lossless=True, quality=100, method=6)
            keep.add(out.name)
            print(f"saved {out.name}  {out.stat().st_size / 1024:.0f} KB")
        browser.close()
    for f in OUT.iterdir():
        if f.suffix.lower() in {".png", ".jpg", ".jpeg", ".webp"} and f.name not in keep:
            f.unlink()
            print("removed", f.name)
    total = sum((OUT / n).stat().st_size for n in keep)
    print(f"total {total / 1024 / 1024:.2f} MB for {len(keep)} shots")


if __name__ == "__main__":
    main()
