"""The PWA pairing with the real bridge, headless (the phone companion plan, §5's phone stand-in;
Task 6). Loopback only; nothing is downloaded; every wait is bounded.

    python apps/phone/e2e/pairing.py [--bridge <kaava-bridge.exe>] [--browser chromium|msedge]

- Builds the PWA (vite) into a scratch folder, and starts the real bridge binary with its stdin
  and stdout piped: this script is the supervisor's control link (keys, devices, Pair, Revoke).
- The page is the bridge's own origin (http://127.0.0.1:<port>): its files come from the build
  (Playwright serves them for that origin), its WebSocket goes to the bridge itself.
- A: the QR's link (#pair=...) pairs at once with X25519; the fragment leaves the address bar;
  the six digits equal the bridge's; Pair; the app goes live; its key in IndexedDB can't be exported.
- B: the typed code, with X25519 made to fail, so the P-256 fallback pairs; Pair; live.
- Revoke B: its next handshake is refused, the pairing is erased, the pairing screen comes back.
- A reloads and connects with its kept key.
"""

import argparse
import base64
import json
import os
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import queue
from pathlib import Path

from playwright.sync_api import sync_playwright

ROOT = Path(__file__).resolve().parents[3]
PHONE = ROOT / "apps" / "phone"
T = 15  # seconds: every wait's bound


def build(out: Path) -> None:
    subprocess.run(["npx", "vite", "build", "--outDir", str(out), "--emptyOutDir", "--logLevel", "error"], cwd=PHONE, check=True, shell=os.name == "nt", timeout=180)


class Bridge:
    def __init__(self, exe: str, state: Path):
        self.proc = subprocess.Popen([exe, "--state", str(state)], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
        self.lines: "queue.Queue[dict]" = queue.Queue()
        threading.Thread(target=self._read, daemon=True).start()
        end = time.time() + T
        while not (state / "bridge.json").exists():
            if time.time() > end:
                raise SystemExit("the bridge did not start")
            time.sleep(0.05)
        self.port = json.loads((state / "bridge.json").read_text())["port"]

    def _read(self) -> None:
        for line in self.proc.stdout:
            try:
                self.lines.put(json.loads(line))
            except ValueError:
                pass

    def tell(self, m: dict) -> None:
        self.proc.stdin.write((json.dumps(m) + "\n").encode())
        self.proc.stdin.flush()

    def said(self, t: str) -> dict:
        end = time.time() + T
        while True:
            left = end - time.time()
            if left <= 0:
                raise AssertionError(f"the bridge never said {t}")
            m = self.lines.get(timeout=left)
            if m.get("t") == t:
                return m

    def stop(self) -> None:
        # Its stop is its stdin's end (as the supervisor does it), then its handle, by its own pid.
        try:
            self.proc.stdin.close()
            self.proc.wait(timeout=5)
        except Exception:
            self.proc.kill()
            self.proc.wait(timeout=5)


def serve_build(context, port: int, dist: Path) -> None:
    types = {".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".svg": "image/svg+xml", ".webmanifest": "application/manifest+json"}

    def handle(route):
        path = route.request.url.split(f"127.0.0.1:{port}", 1)[1].split("#", 1)[0].split("?", 1)[0]
        f = dist / (path.lstrip("/") or "index.html")
        if not f.is_file():
            return route.fulfill(status=404, body="not found")
        route.fulfill(status=200, body=f.read_bytes(), headers={"content-type": types.get(f.suffix, "application/octet-stream")})

    context.route(f"http://127.0.0.1:{port}/**", handle)


STORED = """async () => {
  const db = await new Promise((ok, fail) => { const r = indexedDB.open('kaava-phone', 1); r.onupgradeneeded = () => r.result.createObjectStore('pairing'); r.onsuccess = () => ok(r.result); r.onerror = () => fail(r.error); });
  const p = await new Promise((ok) => { const r = db.transaction('pairing').objectStore('pairing').get('pc'); r.onsuccess = () => ok(r.result); r.onerror = () => ok(null); });
  db.close();
  if (!p) return null;
  let exported = true;
  try { await crypto.subtle.exportKey('pkcs8', p.key.privateKey); } catch { exported = false; }
  return { deviceId: p.deviceId, suite: p.suite, extractable: p.key.privateKey.extractable, exported };
}"""

NO_X25519 = """(() => {
  const real = crypto.subtle.generateKey.bind(crypto.subtle);
  crypto.subtle.generateKey = (alg, ...rest) => (alg && (alg === 'X25519' || alg.name === 'X25519')) ? Promise.reject(new DOMException('no X25519', 'NotSupportedError')) : real(alg, ...rest);
})();"""


def wait_text(page, selector: str, timeout_s: float = T) -> str:
    page.wait_for_selector(selector, timeout=timeout_s * 1000)
    return page.inner_text(selector)


def live(page) -> None:
    # Live: the channel's banner (connecting, unreachable) is gone and the PC's name is in the header.
    page.wait_for_function("() => document.querySelector('.brand .pc') && !document.querySelector('.link-words')", timeout=T * 1000)


def main() -> int:
    ap = argparse.ArgumentParser()
    target = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target"))
    ap.add_argument("--bridge", default=str(target / "debug" / "kaava-bridge.exe"))
    ap.add_argument("--browser", default="chromium")
    a = ap.parse_args()
    scratch = Path(tempfile.mkdtemp(prefix="kaava-pair-e2e-"))
    dist, state = scratch / "dist", scratch / "state"
    state.mkdir()
    build(dist)
    b = Bridge(a.bridge, state)
    results = []
    try:
        b.tell({"t": "keys"})
        b.tell({"t": "devices", "devices": []})
        b.said("keys_made")
        devices = []
        with sync_playwright() as pw:
            browser = pw.chromium.launch(channel=None if a.browser == "chromium" else a.browser)
            # A: the QR's link, X25519.
            ca = browser.new_context()
            serve_build(ca, b.port, dist)
            pa = ca.new_page()
            b.tell({"t": "pair_start", "offer_id": "po-a"})
            offer = b.said("offer")
            pa.goto(f"http://127.0.0.1:{b.port}/#pair=v1.{offer['secret']}.ts")
            pending = b.said("pending")
            shown = wait_text(pa, "[data-sas]").replace(" ", "")
            assert shown == pending["sas"], (shown, pending["sas"])
            assert pending["suite"] == "x25519", pending
            assert pa.evaluate("location.hash") == "", "the secret stayed in the address bar"
            dev_a = {"id": "ph-a", "name": pending["name"], "suite": pending["suite"], "public": pending["public"]}
            b.tell({"t": "pair_confirm", "offer_id": "po-a", "device": dev_a})
            devices.append(dev_a)
            live(pa)
            stored = pa.evaluate(STORED)
            assert stored == {"deviceId": "ph-a", "suite": "x25519", "extractable": False, "exported": False}, stored
            results.append("A: QR link, X25519, SAS equal, fragment cleared, live, key not exportable")

            # B: the typed code, P-256 (X25519 made to fail).
            cb = browser.new_context()
            cb.add_init_script(NO_X25519)
            serve_build(cb, b.port, dist)
            pb = cb.new_page()
            pb.goto(f"http://127.0.0.1:{b.port}/")
            pb.wait_for_selector("#pair-code-input", timeout=T * 1000)
            b.tell({"t": "pair_start", "offer_id": "po-b"})
            offer = b.said("offer")
            code = offer["code"]
            pb.fill("#pair-code-input", f"{code[:5].lower()}-{code[5:]}")
            pb.click(".pair-code button[type=submit]")
            pending = b.said("pending")
            assert pending["suite"] == "p256", pending
            assert wait_text(pb, "[data-sas]").replace(" ", "") == pending["sas"]
            dev_b = {"id": "ph-b", "name": pending["name"], "suite": "p256", "public": pending["public"]}
            b.tell({"t": "pair_confirm", "offer_id": "po-b", "device": dev_b})
            devices.append(dev_b)
            live(pb)
            assert pb.evaluate(STORED)["suite"] == "p256"
            results.append("B: typed code, P-256 fallback, SAS equal, live")

            # A wrong code: said, nothing kept.
            cw = browser.new_context()
            serve_build(cw, b.port, dist)
            pw_ = cw.new_page()
            pw_.goto(f"http://127.0.0.1:{b.port}/")
            b.tell({"t": "pair_start", "offer_id": "po-w"})
            b.said("offer")
            pw_.fill("#pair-code-input", "ZZZZZ-ZZZZZ")
            pw_.click(".pair-code button[type=submit]")
            words = wait_text(pw_, ".pair-words")
            assert "didn't take that code" in words, words
            assert pw_.evaluate(STORED) is None
            results.append("a wrong code: said, nothing kept")

            # Revoke B: closed at once, its next handshake refused, its pairing erased.
            b.tell({"t": "devices", "devices": [dev_a]})
            # The channel drops at once; the app's next try is refused, so it erases and says so.
            words = wait_text(pb, ".pair-words")
            assert "no longer knows this phone" in words, words
            assert pb.evaluate(STORED) is None, "the revoked pairing was kept"
            results.append("Revoke: dropped, refused, erased, pairing screen back")

            # A reloads: its kept key connects.
            pa.reload()
            live(pa)
            results.append("A reloaded: connected with its kept key")
            browser.close()
    finally:
        b.stop()
        shutil.rmtree(scratch, ignore_errors=True)
    for r in results:
        print("PASS", r)
    return 0


if __name__ == "__main__":
    sys.exit(main())
