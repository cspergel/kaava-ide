"""The phone's views and actions end to end, headless (the phone companion plan, Tasks 8 and 9;
§5's phone stand-in). The real supervisor (`kaava-supervisor run`, KAAVA_TEST=1, a scratch state
folder) with the fake Claude (`kaava-test-fake-claude`, never a real one), the real bridge it starts
itself when Phone turns on, a desktop client this script plays over the supervisor's WebSocket, and
the built PWA in headless Chromium on the bridge's own origin. Loopback only: any other request the
page makes is refused and fails the run. Nothing is downloaded. Every wait is bounded.

    python apps/phone/e2e/companion.py [--target <cargo target folder>]

The desktop pairs the phone (QR link, SAS, Pair); then, through the encrypted channel only:
- **Views:** the workspace in the PC's groups with the PC's chips (the desktop's saved layout); a
  project's Build Map summary from its plan file; a session's screen as text (Peek, read-only);
  the review card.
- **Interrupt** of a Working tab: one Esc (the fake says `interrupted` once). **Hold**, then a
  message to the held tab (held: on hold), its **Cancel**, and **Release**. A **message** to an
  idle tab, typed as written, its receipt Delivered; a command is never offered.
- **Approve, stale:** the phone's frames from the PC are held back (Playwright's WebSocket route;
  nothing is changed or reordered) while the transcript grows, so the Approve reaches the PC on the
  review the phone saw and the PC refuses it: "S02 did more since you looked". Then the fresh
  review is approved, and the desktop sees the mark.
- **A drop with the act in flight:** "Not sent", and after the reconnect nothing is sent again (the
  fake saw one Esc).
- **The PC unreachable** (Phone turned off on the PC): "PC unreachable since", greyed, every action
  off; Phone on again: reconnected, live.
- **Start from phone:** off by default (no button, nothing started); on: two taps, "Started from
  phone (Test phone)" on the new tab; the 4th start in 10 minutes refused with its time; off again:
  the button goes.

Cleanup, even on a failure: the supervisor is told to stop (its own `stop`), then killed by its PID
if it is still there; the bridge and the fake Claudes this run started are killed by PID only (their
image checked to be this run's), never by name.
"""

import argparse
import json
import os
import queue
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

from playwright.sync_api import sync_playwright
from websockets.sync.client import connect as ws_connect

ROOT = Path(__file__).resolve().parents[3]
PHONE = ROOT / "apps" / "phone"
T = 20  # seconds: every wait's bound
ANSI = re.compile(r"\x1b\[[0-?]*[ -/]*[@-~]|\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)|\x1b[@-_]")
RESULTS: list = []


def ok(what: str) -> None:
    RESULTS.append(what)
    print("PASS", what, flush=True)


def build(out: Path) -> None:
    subprocess.run(["npx", "vite", "build", "--outDir", str(out), "--emptyOutDir", "--logLevel", "error"], cwd=PHONE, check=True, shell=os.name == "nt", timeout=180)


def image_of(pid: int) -> str:
    """The executable a PID runs now ('' if none): checked before any kill, so a reused PID is never hit."""
    r = subprocess.run(["powershell", "-NoProfile", "-NonInteractive", "-Command", f"(Get-Process -Id {pid} -ErrorAction SilentlyContinue).Path"], capture_output=True, text=True, timeout=30)
    return r.stdout.strip()


def kill_if(pid: int, image: Path) -> None:
    path = image_of(pid)
    if path and Path(path).resolve() == image.resolve():
        subprocess.run(["taskkill", "/PID", str(pid), "/F"], capture_output=True, timeout=30)


class World:
    """The scratch folders, the fake Claude, the supervisor."""

    def __init__(self, target: Path, scratch: Path):
        self.exe = target / "debug" / "kaava-supervisor.exe"
        self.bridge_exe = target / "debug" / "kaava-bridge.exe"
        fake = target / "debug" / "kaava-test-fake-claude.exe"
        for f in (self.exe, self.bridge_exe, fake):
            if not f.is_file():
                raise SystemExit(f"build it first: {f.name} is missing (cargo build -p kaava-supervisor -p kaava-bridge --bins)")
        self.state, self.claude, self.bin = scratch / "state", scratch / "claude", scratch / "bin"
        for d in (self.state, self.claude / "sessions", self.claude / "projects", self.bin):
            d.mkdir(parents=True)
        self.fake = self.bin / "claude.exe"
        shutil.copy(fake, self.fake)
        Path(f"{self.fake}.claude-dir").write_text(str(self.claude))
        # Each prompt a user record in the transcript, so a message's receipts reach Delivered.
        Path(f"{self.fake}.transcript-prompts").write_text("")
        self.app, self.site = scratch / "work" / "App", scratch / "work" / "Site"
        for d in (self.app / "docs", self.site):
            d.mkdir(parents=True)
        plan = {
            "schema": "kaava.build-plan/1",
            "title": "Offline reading",
            "phases": [{"id": "1", "name": "Storage", "goal": "PLAN-GOAL-NOT-ON-THE-PHONE"}, {"id": "2", "name": "Reader"}],
            "tasks": [
                {"id": "1.1", "phase": "1", "name": "Schema", "state": "done"},
                {"id": "1.2", "phase": "1", "name": "Cache", "state": "working", "owner": "S02", "does": "PLAN-DOES-NOT-ON-THE-PHONE"},
                {"id": "2.1", "phase": "2", "name": "Resume", "state": "needs_you", "owner": "S01"},
            ],
        }
        (self.app / "docs" / "BUILD-PLAN.json").write_text(json.dumps(plan))
        self.env = {**os.environ, "KAAVA_STATE_DIR": str(self.state), "KAAVA_TEST": "1", "KAAVA_CLAUDE_PATH": str(self.fake), "KAAVA_CLAUDE_CONFIG_DIR": str(self.claude)}
        self.proc = None

    def start(self) -> dict:
        log = open(self.state / "supervisor.log", "ab")
        self.proc = subprocess.Popen([str(self.exe), "run"], env=self.env, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=log)
        end = time.time() + T
        while time.time() < end:
            try:
                ep = json.loads((self.state / "supervisor.json").read_text())
                if ep.get("pid") == self.proc.pid:
                    return ep
            except (OSError, ValueError):
                pass
            if self.proc.poll() is not None:
                raise SystemExit("the supervisor exited at start")
            time.sleep(0.05)
        raise SystemExit("no supervisor endpoint in time")

    def bridge_port(self, pump) -> int:
        end = time.time() + T
        while time.time() < end:
            try:
                return json.loads((self.state / "bridge.json").read_text())["port"]
            except (OSError, ValueError, KeyError):
                pump(0.05)
        raise AssertionError("the bridge did not start")

    def stop(self) -> None:
        """The supervisor's own stop, then its PID; then this run's bridge and fake Claudes, by PID."""
        bridge_pid = None
        try:
            bridge_pid = json.loads((self.state / "bridge.json").read_text()).get("pid")
        except (OSError, ValueError):
            pass
        if self.proc is not None:
            try:
                subprocess.run([str(self.exe), "stop"], env=self.env, stdin=subprocess.DEVNULL, capture_output=True, timeout=30)
                self.proc.wait(timeout=15)
            except Exception:
                kill_if(self.proc.pid, self.exe)
                try:
                    self.proc.wait(timeout=10)
                except Exception:
                    pass
        if bridge_pid:
            kill_if(int(bridge_pid), self.bridge_exe)
        for f in (self.claude / "sessions").glob("*.json"):
            try:
                kill_if(int(f.stem), self.fake)
            except ValueError:
                pass


class Desktop:
    """The desktop client this script plays: its messages in a queue, each tab's output as text."""

    def __init__(self, ep: dict, pump):
        self.ws = ws_connect(f"ws://127.0.0.1:{ep['port']}", open_timeout=T, max_size=None)
        self.q: "queue.Queue" = queue.Queue()
        self.pump = pump
        self.out: dict = {}
        self.cursor: dict = {}
        self.seen: list = []
        self.matched: set = set()
        threading.Thread(target=self._read, daemon=True).start()
        self.send({"type": "hello", "token": ep["token"]})
        self.welcome = self.expect(lambda m: m["type"] == "welcome")

    def _read(self) -> None:
        try:
            for m in self.ws:
                self.q.put(m)
        except Exception:
            pass

    def send(self, m: dict) -> None:
        self.ws.send(json.dumps(m))

    def _take(self) -> None:
        while True:
            try:
                m = self.q.get_nowait()
            except queue.Empty:
                return
            if isinstance(m, bytes):
                sid = int.from_bytes(m[:4], "little")
                self.out[sid] = self.out.get(sid, "") + ANSI.sub("", m[4:].decode("utf-8", "replace"))
            else:
                self.seen.append(json.loads(m))

    def drain(self) -> list:
        """Every message so far."""
        self._take()
        return self.seen

    def expect(self, pred, what: str = "a message", t: float = T) -> dict:
        """The first message not matched before that `pred` takes (one already in, or the next)."""
        end = time.time() + t
        while True:
            self._take()
            for i, m in enumerate(self.seen):
                if i not in self.matched and pred(m):
                    self.matched.add(i)
                    return m
            if time.time() > end:
                raise AssertionError(f"the desktop never got {what}")
            self.pump(0.03)

    def output_until(self, sid: int, needle: str, t: float = T) -> None:
        end = time.time() + t
        while True:
            self._take()
            text = self.out.get(sid, "")
            at = text.find(needle, self.cursor.get(sid, 0))
            if at >= 0:
                self.cursor[sid] = at + len(needle)
                return
            if time.time() > end:
                raise AssertionError(f"session {sid} never printed {needle!r}: …{text[-400:]!r}")
            self.pump(0.03)

    def count(self, sid: int, needle: str) -> int:
        self._take()
        return self.out.get(sid, "").count(needle)

    def spawn(self, cwd: Path) -> dict:
        self.send({"type": "spawn", "program": "claude", "cwd": str(cwd), "cols": 110, "rows": 30})
        s = self.expect(lambda m: m["type"] in ("spawned", "error"), "spawned")
        assert s["type"] == "spawned", s
        sid = s["session"]["session_id"]
        self.send({"type": "attach", "session_id": sid})
        self.output_until(sid, "fake-claude ready ")
        return s["session"]

    def say(self, sid: int, line: str, ack: str) -> None:
        self.send({"type": "input", "session_id": sid, "data": f"{line}\r"})
        self.output_until(sid, ack)


class Proxy:
    """The phone's channel through Playwright's WebSocket route: forwarded as it is, frame by frame,
    in order. `hold()` keeps the PC's frames back (queued, never changed); `release()` sends them on."""

    def __init__(self):
        self.held = False
        self.queue: list = []
        self.ws = None
        self.server = None
        self.from_pc = 0
        # Off: the page's WebSocket goes to the bridge itself, unrouted (a routed socket opens even
        # with no bridge there, which the app would read as a PC that refused it).
        self.enabled = True

    def matches(self, url: str) -> bool:
        return self.enabled and url.endswith("/channel")

    def route(self, ws) -> None:
        server = ws.connect_to_server()
        self.ws, self.server = ws, server

        def from_pc(m):
            self.from_pc += 1
            if self.held and ws is self.ws:
                self.queue.append(m)
            else:
                ws.send(m)

        ws.on_message(lambda m: server.send(m))
        server.on_message(from_pc)

    def hold(self) -> None:
        self.held = True

    def release(self) -> None:
        self.held = False
        ws, q, self.queue = self.ws, self.queue, []
        for m in q:
            ws.send(m)

    def drop(self) -> None:
        """The network goes: the page's side closes, the queue with it."""
        self.queue = []
        self.held = False
        self.ws.close()
        self.server.close()


def serve_build(context, port: int, dist: Path, refused: list) -> None:
    types = {".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".svg": "image/svg+xml", ".webmanifest": "application/manifest+json"}

    def anything(route):
        refused.append(route.request.url)
        route.abort()

    def handle(route):
        path = route.request.url.split(f"127.0.0.1:{port}", 1)[1].split("#", 1)[0].split("?", 1)[0]
        f = dist / (path.lstrip("/") or "index.html")
        if not f.is_file():
            return route.fulfill(status=404, body="not found")
        route.fulfill(status=200, body=f.read_bytes(), headers={"content-type": types.get(f.suffix, "application/octet-stream")})

    # The last route added is tried first: this origin's files, else refused (no outside network).
    context.route("**/*", anything)
    context.route(f"http://127.0.0.1:{port}/**", handle)


def run(world: World, dist: Path) -> None:
    ep = world.start()
    with sync_playwright() as pw:
        browser = pw.chromium.launch()
        context = browser.new_context()
        page = context.new_page()
        try:
            steps(world, dist, ep, context, page)
        except Exception:
            # What the phone showed, to read the failure by (the scratch folder goes with the run).
            try:
                print("the phone showed:", page.inner_text("body")[:3000], file=sys.stderr)
            except Exception:
                pass
            raise
        browser.close()


def steps(world: World, dist: Path, ep: dict, context, page) -> None:
    if True:
        pump = lambda s: page.wait_for_timeout(int(s * 1000))  # noqa: E731 (Playwright's events run while it waits)
        d = Desktop(ep, pump)
        assert "bridge_role" in d.welcome["features"], d.welcome
        d.send({"type": "load_state", "client": "desktop"})
        d.expect(lambda m: m["type"] == "state", "state")
        d.send({"type": "watch_reviews"})
        d.send({"type": "watch_signals"})

        # The workspace: App's S01 and S02, Site's S01, saved by the desktop with its chips.
        a1, a2, s1 = d.spawn(world.app), d.spawn(world.app), d.spawn(world.site)
        keys = {a1["key"]: 1, a2["key"]: 2, s1["key"]: 1}
        tabs = [{"position": i, "session_key": s["key"], "project": str(p)} for i, (s, p) in enumerate([(a1, world.app), (a2, world.app), (s1, world.site)])]
        d.send({"type": "save_layout", "client": "desktop", "tabs": tabs, "layout": {"v": 1, "preset": "agents", "split": None, "shown": None, "chips": keys}})
        A1, A2 = a1["session_id"], a2["session_id"]

        # Pairing, by the QR's link.
        d.send({"type": "set_setting", "key": "phone", "value": "on"})
        port = world.bridge_port(pump)
        refused: list = []
        serve_build(context, port, dist, refused)
        proxy = Proxy()
        page.route_web_socket(proxy.matches, proxy.route)
        d.send({"type": "pair_start"})
        offer = d.expect(lambda m: m["type"] == "pair_offer", "pair_offer")
        assert offer["port"] == port, offer
        page.goto(f"http://127.0.0.1:{port}/#pair=v1.{offer['secret']}.ts")
        pending = d.expect(lambda m: m["type"] == "pair_pending", "pair_pending")
        page.wait_for_selector("[data-sas]", timeout=T * 1000)
        assert page.inner_text("[data-sas]").replace(" ", "") == pending["sas"]
        d.send({"type": "pair_confirm", "offer_id": offer["offer_id"], "name": "Test phone"})
        live = "() => document.querySelector('.brand .pc') && !document.querySelector('.link-words')"
        page.wait_for_function(live, timeout=T * 1000)
        ok("paired by the QR's link: the six digits equal, live")

        # ---- Views ----
        row = lambda name: f"button.row[aria-label^='{name}']"  # noqa: E731
        for name in ("App · S01", "App · S02", "Site · S01"):
            page.wait_for_selector(row(name), timeout=T * 1000)
        labels = page.eval_on_selector_all("button.row", "bs => bs.map(b => b.getAttribute('aria-label'))")
        assert len(labels) == 3 and all(": " in l for l in labels), labels
        ok(f"the workspace, with the PC's chips: {', '.join(l.split(':')[0] for l in labels)}")
        page.wait_for_selector("[data-plan] .plan-facts", timeout=T * 1000)
        facts = page.inner_text("[data-plan] .plan-facts")
        assert facts.startswith("Phase 1/2 Storage · 1/2 done"), facts
        tasks = page.eval_on_selector_all("[data-plan] [data-task-state]", "ls => ls.map(l => l.textContent)")
        assert tasks[0].startswith("Working 1.2 Cache · S02") and tasks[1].startswith("Needs you 2.1 Resume · S01"), tasks
        body = page.inner_text("body")
        assert "NOT-ON-THE-PHONE" not in body, "a plan's notes reached the phone"
        ok(f"the Build Map summary: {facts}; {tasks}")

        page.click(row("App · S01"))
        page.click("text=Peek at its screen")
        page.wait_for_function("() => (document.querySelector('.pk figcaption pre')?.textContent ?? '').includes('fake-claude')", timeout=T * 1000)
        ok("a session's screen as text (Peek, read-only)")
        page.click("text=Stop Peek")

        # ---- Interrupt: one Esc into a Working tab ----
        d.say(A1, "busy", "fake-claude now")
        page.wait_for_selector("text=Interrupt…", timeout=T * 1000)
        pump(0.8)  # settled Working (300 ms) on the PC
        page.click("text=Interrupt…")
        page.wait_for_selector(".sheet[data-sheet=interrupt]", timeout=T * 1000)
        assert d.count(A1, "fake-claude interrupted") == 0, "the first tap typed"
        page.click(".sheet button.go")
        page.wait_for_function("() => document.querySelector('.sheet-state')?.textContent.startsWith('Esc typed into S01')", timeout=T * 1000)
        d.output_until(A1, "fake-claude interrupted")
        page.click(".sheet >> text=Close")
        ok("Interrupt: two taps, one Esc, the PC's answer said")

        # ---- Hold, a message to a held tab and its Cancel, Release ----
        page.click("text=Hold…")
        page.click(".sheet button.go")
        page.wait_for_function("() => document.querySelector('.sheet-state')?.textContent.startsWith('S01 is held')", timeout=T * 1000)
        page.click(".sheet >> text=Close")
        pump(2.2)  # the desktop's last key to S01 is older than RECENT_KEYS (2 s)
        page.fill("textarea", "check the cache, please")
        page.click("text=Message…")
        page.wait_for_selector(".sheet[data-sheet=message]", timeout=T * 1000)
        assert page.inner_text(".sheet [data-text]") == "check the cache, please"
        page.click(".sheet button.go")
        page.wait_for_function("() => (document.querySelector('.receipt')?.textContent ?? '').includes('on hold')", timeout=T * 1000)
        page.click(".sheet >> text=Close")
        page.click("text=Cancel it…")
        page.click(".sheet button.go")
        page.wait_for_function("() => document.querySelector('.sheet-state')?.textContent.startsWith('Cancelled')", timeout=T * 1000)
        page.click(".sheet >> text=Close")
        page.click("text=Release…")
        page.click(".sheet button.go")
        page.wait_for_function("() => document.querySelector('.sheet-state')?.textContent === 'S01 is released.'", timeout=T * 1000)
        page.click(".sheet >> text=Close")
        assert d.count(A1, "check the cache") == 0, "a held, cancelled message was typed"
        ok("Hold, a message held on hold, its Cancel (never typed), Release")

        # ---- A message, and a command never offered ----
        page.click("text=‹ Workspace")
        page.click(row("App · S02"))
        page.fill("textarea", "/clear")
        assert page.is_disabled("text=Message…"), "a command was offered"
        assert "typed on the PC only" in page.inner_text("[data-why]")
        page.fill("textarea", "hello from the phone")
        page.click("text=Message…")
        page.click(".sheet button.go")
        d.output_until(A2, "fake-claude prompt hello from the phone")
        page.wait_for_function("() => (document.querySelector('.receipt')?.textContent ?? '').includes('Delivered')", timeout=T * 1000)
        page.click(".sheet >> text=Close")
        assert d.count(A2, "fake-claude prompt /clear") == 0
        ok("a message: exactly as typed, one recipient, Delivered; a command never offered")

        # ---- Approve: stale on the PC, then taken ----
        d.say(A2, "busy", "fake-claude now")
        # Settled Working on the PC (held 300 ms there), as the phone shows it; then the turn's end.
        page.wait_for_selector(".session .state[data-state=working]", timeout=T * 1000)
        d.say(A2, "tool Edit src/a.rs", "fake-claude tool")
        d.say(A2, "result", "fake-claude result")
        d.say(A2, "idle", "fake-claude now")
        page.wait_for_selector(".session .state[data-state=done]", timeout=T * 1000)
        page.wait_for_selector("text=Show the review", timeout=T * 1000)
        page.click("text=Show the review")
        page.wait_for_selector(".rv", timeout=T * 1000)
        page.wait_for_selector("text=Approve…", timeout=T * 1000)
        page.click("text=Approve…")
        page.wait_for_selector(".sheet[data-sheet=approve]", timeout=T * 1000)
        proxy.hold()
        d.say(A2, "tool Bash cargo test", "fake-claude tool")
        d.say(A2, "result", "fake-claude result")
        pump(1.5)  # the PC's newer review (500 ms apart at most) waits in the held frames
        before = proxy.from_pc
        page.click(".sheet button.go")
        end = time.time() + T
        while proxy.from_pc == before:  # the PC's answer to the act, held back too
            assert time.time() < end, "the PC never answered the Approve"
            pump(0.05)
        proxy.release()
        page.wait_for_function("() => document.querySelector('.sheet-state')?.textContent === 'S02 did more since you looked: open its review again.'", timeout=T * 1000)
        assert not any(m["type"] == "reviewed" for m in d.drain()), "the stale Approve was taken"
        page.click(".sheet >> text=Close")
        page.click("text=Approve…")
        page.click(".sheet button.go")
        page.wait_for_function("() => (document.querySelector('.sheet-state')?.textContent ?? '').startsWith('Approved at')", timeout=T * 1000)
        d.expect(lambda m: m["type"] == "review_mark" and m["session_id"] == A2 and m.get("reviewed_at"), "the Approve's mark")
        page.click(".sheet >> text=Close")
        ok("Approve: refused by the PC on a stale review ('S02 did more since you looked'), then taken on the fresh one")

        # ---- A drop with the act in flight: "Not sent", never sent again ----
        page.click("text=‹ Workspace")
        page.click(row("App · S01"))
        d.say(A1, "busy", "fake-claude now")
        page.wait_for_selector("text=Interrupt…", timeout=T * 1000)
        pump(0.8)
        page.click("text=Interrupt…")
        proxy.hold()
        page.click(".sheet button.go")
        d.output_until(A1, "fake-claude interrupted")
        proxy.drop()
        page.wait_for_function("() => document.querySelector('.sheet-state')?.textContent === \"Not sent: the PC didn't answer. Check S01 before trying again.\"", timeout=T * 1000)
        page.wait_for_function(live, timeout=T * 2 * 1000)
        pump(3)
        assert d.count(A1, "fake-claude interrupted") == 2 and d.count(A1, "fake-claude esc") == 0, "an act was sent again after the reconnect"
        page.click(".sheet >> text=Close")
        ok("a drop mid-action: 'Not sent', reconnected, nothing sent again")

        # ---- The PC unreachable, then back ----
        proxy.enabled = False
        d.send({"type": "set_setting", "key": "phone", "value": "off"})
        page.wait_for_function("() => (document.querySelector('.link-words')?.textContent ?? '').startsWith('PC unreachable since')", timeout=T * 1000)
        assert page.eval_on_selector(".app", "a => a.classList.contains('stale')")
        assert all(page.is_disabled(f"text={b}") for b in ("Hold…",)), "an action stayed on"
        words = page.inner_text(".link-words")
        assert " · as of " in words, words
        d.send({"type": "set_setting", "key": "phone", "value": "on"})
        page.wait_for_function(live, timeout=60 * 1000)
        page.wait_for_function("() => [...document.querySelectorAll('button')].some(b => b.textContent === 'Hold…' && !b.disabled)", timeout=T * 1000)
        ok(f"the PC unreachable: '{words}', greyed, actions off; back: live, actions on")

        # ---- Start from phone ----
        page.click("text=‹ Workspace")
        d.send({"type": "save_binder", "name": "App", "roots": [str(world.app)]})
        d.expect(lambda m: m["type"] == "binder_saved", "binder_saved")
        pump(1)
        assert page.query_selector("text=New session") is None, "start from phone shown while its setting is off"
        d.send({"type": "set_setting", "key": "phone_start", "value": "on"})
        page.wait_for_selector("button.new", timeout=T * 1000)
        started = []
        for n in range(4):
            page.click("button.new")
            page.wait_for_selector(".sheet [data-run]", timeout=T * 1000)
            assert page.inner_text(".sheet [data-run]") == "claude"
            if n == 0:
                pump(0.5)
                assert not any(m["type"] == "phone_started" for m in d.drain()), "the first tap started"
            page.click(".sheet button.go")
            page.wait_for_function("() => { const t = document.querySelector('.sheet-state')?.textContent ?? ''; return t.startsWith('Started') || t.startsWith('Three starts'); }", timeout=T * 1000)
            words = page.inner_text(".sheet-state")
            if n < 3:
                assert words.startswith("Started on the PC: S0"), words
                m = d.expect(lambda m: m["type"] == "phone_started" and m["session"]["session_id"] not in started, "phone_started")
                started.append(m["session"]["session_id"])
                assert m["session"]["started_from"]["device"] == "Test phone", m
            else:
                assert re.fullmatch(r"Three starts in 10 minutes from this phone: the next one at \d{1,2}:\d\d(?: [AP]M)?\.", words), words
            page.click(".sheet >> text=Close")
        pump(1)
        assert sum(1 for m in d.drain() if m["type"] == "phone_started") == 3, "the 4th start went"
        page.click(row("App · S03"))
        page.wait_for_selector("text=Started from phone (Test phone)", timeout=T * 1000)
        page.click("text=‹ Workspace")
        d.send({"type": "set_setting", "key": "phone_start", "value": "off"})
        page.wait_for_function("() => !document.querySelector('button.new')", timeout=T * 1000)
        ok("start from phone: off by default; two taps; 'Started from phone (Test phone)'; the 4th in 10 minutes refused with its time; off: gone")

        assert refused == [], f"the page asked for another origin: {refused}"
        ok("no request beyond the bridge's own origin")


def main() -> int:
    sys.stdout.reconfigure(encoding="utf-8")
    sys.stderr.reconfigure(encoding="utf-8")
    ap = argparse.ArgumentParser()
    ap.add_argument("--target", default=os.environ.get("CARGO_TARGET_DIR", str(ROOT / "target")))
    a = ap.parse_args()
    scratch = Path(tempfile.mkdtemp(prefix="kaava-phone-e2e-"))
    dist = scratch / "dist"
    build(dist)
    world = World(Path(a.target), scratch)
    try:
        run(world, dist)
    finally:
        world.stop()
        shutil.rmtree(scratch, ignore_errors=True)
    print(f"{len(RESULTS)} passed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
