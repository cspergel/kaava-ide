"""The PWA's service worker showing the PC's alerts, headless (the phone companion plan, Task 10).
Chromium only (WebKit isn't installed and isn't downloaded); loopback only; every wait is bounded.

    python apps/phone/e2e/push_sw.py

- Builds the PWA (vite) into a scratch folder and serves it on http://127.0.0.1:<port> from a thread
  of this script (loopback is a secure context, so the service worker registers).
- Grants notifications to that origin only, opens the app, and waits for its service worker.
- Delivers pushes through Chrome's DevTools protocol (`ServiceWorker.deliverPushMessage`): the
  payloads of crates/kaava-ipc/fixtures/phone_push_msgs.json, as the browser hands them to the
  worker once it has decrypted them. The worker must show exactly their title and words, tagged by
  session, with the session in its data; a payload it can't read still shows one plain notification.
- Taps one (a `notificationclick` dispatched in the worker): the open page is told that session.
- PA3 (phone approvals, the ACP plan's §2.7): a Needs you with a Remote Control link. Its link is
  never shown; one tap makes exactly one `openWindow`, to the link. Where the browser hands off (a
  tap with the user's activation), one new page at the link and no other window; where it refuses
  (a dispatched tap has no user activation), the app's own page is told the session with Open in
  Claude first, and no window opens. claude.ai is never reached: the link's page is answered here.
- Any other request to anything but this origin fails the run.
- Headless always: no window ever appears.
"""
import functools
import http.server
import json
import os
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

from playwright.sync_api import sync_playwright

ROOT = Path(__file__).resolve().parents[3]
PHONE = ROOT / "apps" / "phone"
FIXTURES = json.loads((ROOT / "crates" / "kaava-ipc" / "fixtures" / "phone_push_msgs.json").read_text(encoding="utf-8"))
T = 15  # seconds: every wait's bound


def build(out: Path) -> None:
    subprocess.run(["npx", "vite", "build", "--outDir", str(out), "--emptyOutDir", "--logLevel", "error"], cwd=PHONE, check=True, shell=os.name == "nt", timeout=180)


class Quiet(http.server.SimpleHTTPRequestHandler):
    extensions_map = {**http.server.SimpleHTTPRequestHandler.extensions_map, ".js": "text/javascript", ".webmanifest": "application/manifest+json", ".svg": "image/svg+xml"}

    def log_message(self, *a):  # noqa: D401 - silent
        pass


def payload(name: str) -> dict:
    return next(p["json"] for p in FIXTURES["payload"] if p["name"] == name)


def until(fn, what: str):
    end = time.time() + T
    while time.time() < end:
        v = fn()
        if v:
            return v
        time.sleep(0.05)
    raise AssertionError(f"timed out: {what}")


def main() -> int:
    outside: list[str] = []
    with tempfile.TemporaryDirectory(prefix="kaava-push-sw-") as tmp:
        dist = Path(tmp) / "dist"
        build(dist)
        server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(Quiet, directory=str(dist)))
        port = server.server_address[1]
        origin = f"http://127.0.0.1:{port}"
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            with sync_playwright() as pw:
                # The new headless mode (the same Chromium build): its headless shell reports notifications denied.
                browser = pw.chromium.launch(channel="chromium", headless=True)
                try:
                    context = browser.new_context()
                    context.set_default_timeout(T * 1000)
                    context.grant_permissions(["notifications"], origin=origin)
                    link = payload("needs_you_permission")["link"]
                    handed: list[str] = []
                    # The link's page is answered here: nothing reaches claude.ai.
                    context.route("https://claude.ai/**", lambda route: (handed.append(route.request.url), route.fulfill(status=200, content_type="text/html", body="stand-in")))
                    context.on("request", lambda r: None if r.url.startswith(origin + "/") or r.url.startswith(f"ws://127.0.0.1:{port}/") or r.url == link else outside.append(r.url))
                    page = context.new_page()
                    page.on("websocket", lambda ws: None if ws.url.startswith(f"ws://127.0.0.1:{port}/") else outside.append(ws.url))
                    cdp = context.new_cdp_session(page)
                    regs: list[str] = []
                    cdp.on("ServiceWorker.workerRegistrationUpdated", lambda e: regs.extend(r["registrationId"] for r in e["registrations"] if r["scopeURL"].startswith(origin) and not r.get("isDeleted")))
                    cdp.send("ServiceWorker.enable")
                    page.goto(origin + "/")
                    # The app registers its worker itself (main.tsx, built for production); wait until it controls.
                    page.wait_for_function("navigator.serviceWorker && navigator.serviceWorker.ready.then(() => true)", timeout=T * 1000)
                    reg = until(lambda: regs[-1] if regs else None, "the service worker's registration")
                    # The page listens for the worker's word, as main.tsx does.
                    page.evaluate("window.__opened = []; navigator.serviceWorker.addEventListener('message', (e) => window.__opened.push(e.data))")
                    assert page.evaluate("Notification.permission") == "granted"

                    def notes():
                        return page.evaluate("navigator.serviceWorker.ready.then((r) => r.getNotifications()).then((ns) => ns.map((n) => ({ title: n.title, body: n.body, tag: n.tag, data: n.data })))")

                    def push(data: str) -> None:
                        cdp.send("ServiceWorker.deliverPushMessage", {"origin": origin, "registrationId": reg, "data": data})

                    done = payload("done")
                    # A prompt-like field beside the words is never shown.
                    push(json.dumps({**done, "prompt": "MARKER-PROMPT fix the tests"}))
                    shown = until(lambda: [n for n in notes() if n["tag"] == "kaava-7"], "the Done notification")
                    assert shown == [{"title": "Kaava", "body": "App · S02 Done", "tag": "kaava-7", "data": {"session": 7}}], shown
                    assert "MARKER" not in json.dumps(notes())
                    push(json.dumps(payload("test")))
                    test = until(lambda: [n for n in notes() if n["tag"] == "kaava-test"], "the test notification")
                    assert test[0]["body"] == "Kaava · a test message: push works", test
                    # A payload it can't read: one plain notification all the same (iOS needs one per push).
                    page.evaluate("navigator.serviceWorker.ready.then((r) => r.getNotifications()).then((ns) => ns.forEach((n) => n.close()))")
                    until(lambda: notes() == [], "the notifications closed")
                    push("not json")
                    plain = until(lambda: notes(), "the plain notification")
                    assert [(n["title"], n["body"], n["data"]) for n in plain] == [("Kaava", "Something changed: open Kaava", {"session": None})], plain

                    # A tap on the Done one: the open page is told session 7, and the notification closes.
                    push(json.dumps(done))
                    until(lambda: [n for n in notes() if n["tag"] == "kaava-7"], "the Done notification again")
                    worker = until(lambda: next((w for w in context.service_workers if w.url.startswith(origin)), None), "the worker's handle")
                    worker.evaluate(
                        "self.registration.getNotifications({ tag: 'kaava-7' }).then(([n]) => self.dispatchEvent(new NotificationEvent('notificationclick', { notification: n })))"
                    )
                    got = until(lambda: page.evaluate("window.__opened"), "the page told of the tap")
                    assert got == [{"type": "kaava-open", "session": 7}], got
                    until(lambda: not [n for n in notes() if n["tag"] == "kaava-7"], "the tapped notification closed")

                    # PA3: a Needs you with a link. The words name the tool; the link is in the data only.
                    page.evaluate("window.__opened = []")
                    push(json.dumps(payload("needs_you_permission")))
                    needs = until(lambda: [n for n in notes() if n["tag"] == "kaava-3"], "the Needs you notification")
                    assert [(n["title"], n["body"]) for n in needs] == [("Kaava", "App · S03 needs you · Bash")], needs
                    assert needs[0]["data"] == {"session": 3, "kind": "permission", "link": link}, needs
                    assert "claude.ai" not in needs[0]["title"] + needs[0]["body"]
                    pages_before = len(context.pages)
                    # Count the worker's openWindow calls, then tap once.
                    worker.evaluate(
                        "self.__ow = []; const ow = self.clients.openWindow.bind(self.clients); self.clients.openWindow = (u) => { self.__ow.push(u); return ow(u); };"
                        " self.registration.getNotifications({ tag: 'kaava-3' }).then(([n]) => self.dispatchEvent(new NotificationEvent('notificationclick', { notification: n })))"
                    )
                    until(lambda: not [n for n in notes() if n["tag"] == "kaava-3"], "the Needs you notification closed")
                    calls = until(lambda: worker.evaluate("self.__ow.length ? self.__ow : null"), "the tap's openWindow")
                    time.sleep(1.0)
                    calls = worker.evaluate("self.__ow")
                    told = page.evaluate("window.__opened")
                    new_pages = context.pages[pages_before:]
                    if new_pages:
                        # Handed off: one page, at the link; the app was told nothing.
                        assert calls == [link], calls
                        assert [p.url for p in new_pages] == [link], [p.url for p in new_pages]
                        assert handed == [link] and told == [], (handed, told)
                        pa3 = "handed off: one page at the link"
                    else:
                        # Refused (no user activation for a dispatched tap): one try at the link, then the
                        # app's page told the session with Open in Claude first; no window, nothing fetched.
                        assert calls == [link], calls
                        assert told == [{"type": "kaava-open", "session": 3, "claude": True}], told
                        assert handed == [], handed
                        pa3 = "not handed off: the app told, Open in Claude first"
                    print(f"push_sw: PA3 {pa3}")
                finally:
                    browser.close()
        finally:
            server.shutdown()
            server.server_close()
    if outside:
        print(f"FAIL: requests outside this origin: {outside}")
        return 1
    print("push_sw: PASS (7 checks: words exact, test words, no extra field, plain for unreadable, tap tells the page, tap closes, PA3 one tap one window)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
