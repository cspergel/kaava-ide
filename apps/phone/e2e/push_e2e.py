"""Web Push end to end, headless (the phone companion plan, Task 10). The real supervisor
(`kaava-supervisor run`, KAAVA_TEST=1, a scratch state folder) with the fake Claude, the real bridge it
starts when Phone turns on, a desktop client this script plays, the built PWA paired over the
encrypted channel, and a stand-in push service this script runs on http://127.0.0.1 (KAAVA_TEST=1 is
the only way the PC posts to a plain loopback endpoint). Chromium only (its new headless mode, which
grants notifications; WebKit isn't installed and isn't downloaded). Loopback only; every wait bounded.

    python apps/phone/e2e/push_e2e.py [--target <cargo target folder>]

- The page is made to look installed (an init script: `navigator.standalone`, `display-mode:
  standalone`), with notifications granted; `PushManager.prototype.subscribe` is stubbed to give a
  subscription whose endpoint is the stand-in and whose keys this script made (P-256, 16-byte auth).
  The browser's own push service would be Google's, which a test may not reach.
- **Turn on alerts** (the tap; nothing asked on load) → the desktop's device list shows push on.
- A Done from the fake Claude → one POST to the stand-in. This script checks it on its own, with
  `cryptography`, never the PC's code: the VAPID JWT (ES256, `aud` the stand-in's origin, `exp` within
  24 h, `sub`), its `k` equal to the key the phone was given, `Content-Encoding: aes128gcm`, and RFC
  8291's decryption (its decryptor first proved on RFC 8291's own example). The plaintext must be
  exactly `{"title":"Kaava","body":"App · S01 Done","session":<id>}`, and hold no marker typed as the
  prompt or in the folder names.
- That plaintext delivered to the service worker (`ServiceWorker.deliverPushMessage`): the
  notification's words; a tap on it opens that session's screen.
- The desktop's **Send test** → a POST with the test words, and the device's status says sent.
- **Revoke** on the desktop → a Done in another project → no POST in 3 s.
Cleanup, even on a failure: as companion.py (the supervisor's own stop, then PIDs, never names).
"""

import argparse
import base64
import hashlib
import hmac
import http.server
import json
import os
import shutil
import sys
import tempfile
import threading
import time
from pathlib import Path

from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import ec
from cryptography.hazmat.primitives.asymmetric.utils import encode_dss_signature
from cryptography.hazmat.primitives.ciphers.aead import AESGCM
from playwright.sync_api import sync_playwright

sys.path.insert(0, str(Path(__file__).resolve().parent))
from companion import ROOT, RESULTS, T, Desktop, World, build, ok, serve_build  # noqa: E402

MARKER = "MARKER-PROMPT-91"


def b64d(s: str) -> bytes:
    return base64.urlsafe_b64decode(s + "=" * (-len(s) % 4))


def b64e(b: bytes) -> str:
    return base64.urlsafe_b64encode(b).rstrip(b"=").decode()


def hm(key: bytes, data: bytes) -> bytes:
    return hmac.new(key, data, hashlib.sha256).digest()


def decrypt(body: bytes, ua_private: ec.EllipticCurvePrivateKey, auth: bytes) -> bytes:
    """RFC 8291 (with RFC 8188's aes128gcm), written here from the RFCs, as the user agent does it."""
    salt, rs, idlen = body[:16], int.from_bytes(body[16:20], "big"), body[20]
    as_public = body[21 : 21 + idlen]
    ct = body[21 + idlen :]
    assert idlen == 65 and as_public[0] == 4, "the key id is the PC's uncompressed P-256 key"
    assert len(ct) <= rs, "one record"
    ua_public = ua_private.public_key().public_bytes(serialization.Encoding.X962, serialization.PublicFormat.UncompressedPoint)
    ecdh = ua_private.exchange(ec.ECDH(), ec.EllipticCurvePublicKey.from_encoded_point(ec.SECP256R1(), as_public))
    ikm = hm(hm(auth, ecdh), b"WebPush: info\x00" + ua_public + as_public + b"\x01")
    prk = hm(salt, ikm)
    cek = hm(prk, b"Content-Encoding: aes128gcm\x00\x01")[:16]
    nonce = hm(prk, b"Content-Encoding: nonce\x00\x01")[:12]
    padded = AESGCM(cek).decrypt(nonce, ct, None)
    end = padded.rstrip(b"\x00")
    assert end.endswith(b"\x02"), "the last record's delimiter"
    return end[:-1]


def rfc8291_example() -> None:
    """The decryptor against RFC 8291's Appendix A, so it is right on its own."""
    ua = ec.derive_private_key(int.from_bytes(b64d("q1dXpw3UpT5VOmu_cf_v6ih07Aems3njxI-JWgLcM94"), "big"), ec.SECP256R1())
    header = b64d("DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8")
    ct = b64d("8pfeW0KbunFT06SuDKoJH9Ql87S1QUrdirN6GcG7sFz1y1sqLgVi1VhjVkHsUoEsbI_0LpXMuGvnzQ")
    assert decrypt(header + ct, ua, b64d("BTBZMqHH6r4Tts7J_aSIgg")) == b"When I grow up, I want to be a watermelon"
    try:
        decrypt(header + ct[:-1] + bytes([ct[-1] ^ 1]), ua, b64d("BTBZMqHH6r4Tts7J_aSIgg"))
    except Exception:
        return
    raise AssertionError("a changed byte decrypted")


def check_vapid(authz: str, origin: str, want_key: str) -> None:
    assert authz.startswith("vapid "), authz[:20]
    parts = dict(p.strip().split("=", 1) for p in authz[len("vapid ") :].split(","))
    assert parts["k"] == want_key, "k is not the key the phone was given"
    h, p, s = parts["t"].split(".")
    assert json.loads(b64d(h)) == {"typ": "JWT", "alg": "ES256"}, b64d(h)
    claims = json.loads(b64d(p))
    assert claims["aud"] == origin, claims
    assert time.time() < claims["exp"] <= time.time() + 24 * 3600 + 60, claims
    assert claims.get("sub", "").startswith(("mailto:", "https:")), claims
    sig = b64d(s)
    assert len(sig) == 64
    der = encode_dss_signature(int.from_bytes(sig[:32], "big"), int.from_bytes(sig[32:], "big"))
    ec.EllipticCurvePublicKey.from_encoded_point(ec.SECP256R1(), b64d(parts["k"])).verify(der, f"{h}.{p}".encode(), ec.ECDSA(hashes.SHA256()))


class PushService:
    """The stand-in push service: records each POST, answers 201."""

    def __init__(self):
        self.posts: list = []
        me = self

        class H(http.server.BaseHTTPRequestHandler):
            def do_POST(self):  # noqa: N802
                n = int(self.headers.get("content-length", "0"))
                me.posts.append({"path": self.path, "headers": {k.lower(): v for k, v in self.headers.items()}, "body": self.rfile.read(n)})
                self.send_response(201)
                self.send_header("content-length", "0")
                self.end_headers()

            def log_message(self, *a):
                pass

        self.server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), H)
        self.origin = f"http://127.0.0.1:{self.server.server_address[1]}"
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def close(self) -> None:
        self.server.shutdown()
        self.server.server_close()


INIT = """(() => {
  const K = %s;
  Object.defineProperty(Navigator.prototype, 'standalone', { get: () => true, configurable: true });
  const mm = window.matchMedia.bind(window);
  window.matchMedia = (q) => (q.includes('display-mode: standalone') ? { matches: true, media: q, onchange: null, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} } : mm(q));
  window.__asked = 0;
  const ask = Notification.requestPermission.bind(Notification);
  Notification.requestPermission = (...a) => { window.__asked += 1; return ask(...a); };
  const b64 = (u8) => btoa(String.fromCharCode(...u8)).replace(/\\+/g, '-').replace(/\\//g, '_').replace(/=+$/, '');
  let current = null;
  window.__subscribes = 0;
  PushManager.prototype.getSubscription = function () { return Promise.resolve(current); };
  PushManager.prototype.subscribe = function (o) {
    const key = new Uint8Array(o.applicationServerKey);
    window.__vapidKey = b64(key);
    window.__subscribes += 1;
    current = { endpoint: K.endpoint, options: { applicationServerKey: key.buffer }, toJSON: () => ({ endpoint: K.endpoint, expirationTime: null, keys: { p256dh: K.p256dh, auth: K.auth } }), unsubscribe: () => { current = null; return Promise.resolve(true); } };
    return Promise.resolve(current);
  };
})();"""


def steps(world: World, dist: Path, ep: dict, context, page, svc: PushService) -> None:
    pump = lambda s: page.wait_for_timeout(int(s * 1000))  # noqa: E731
    ua = ec.generate_private_key(ec.SECP256R1())
    auth = os.urandom(16)
    endpoint = f"{svc.origin}/push/{b64e(os.urandom(12))}"
    keys = {"endpoint": endpoint, "p256dh": b64e(ua.public_key().public_bytes(serialization.Encoding.X962, serialization.PublicFormat.UncompressedPoint)), "auth": b64e(auth)}
    context.add_init_script(INIT % json.dumps(keys))

    d = Desktop(ep, pump)
    assert "phone_push" in d.welcome["features"], d.welcome["features"]
    d.send({"type": "load_state", "client": "desktop"})
    d.expect(lambda m: m["type"] == "state", "state")
    d.send({"type": "phone_devices"})
    a1, s1 = d.spawn(world.app), d.spawn(world.site)
    d.send({"type": "save_layout", "client": "desktop", "tabs": [{"position": 0, "session_key": a1["key"], "project": str(world.app)}, {"position": 1, "session_key": s1["key"], "project": str(world.site)}], "layout": {"v": 1, "preset": "agents", "split": None, "shown": None, "chips": {a1["key"]: 1, s1["key"]: 1}}})
    A1, S1 = a1["session_id"], s1["session_id"]

    # Pairing, as companion.py pairs.
    d.send({"type": "set_setting", "key": "phone", "value": "on"})
    port = world.bridge_port(pump)
    origin = f"http://127.0.0.1:{port}"
    refused: list = []
    serve_build(context, port, dist, refused)
    context.grant_permissions(["notifications"], origin=origin)
    cdp = context.new_cdp_session(page)
    regs: list = []
    cdp.on("ServiceWorker.workerRegistrationUpdated", lambda e: regs.extend(r["registrationId"] for r in e["registrations"] if r["scopeURL"].startswith(origin) and not r.get("isDeleted")))
    cdp.send("ServiceWorker.enable")
    d.send({"type": "pair_start"})
    offer = d.expect(lambda m: m["type"] == "pair_offer", "pair_offer")
    page.goto(f"{origin}/#pair=v1.{offer['secret']}.ts")
    d.expect(lambda m: m["type"] == "pair_pending", "pair_pending")
    d.send({"type": "pair_confirm", "offer_id": offer["offer_id"], "name": "Test phone"})
    page.wait_for_function("() => document.querySelector('.brand .pc') && !document.querySelector('.link-words')", timeout=T * 1000)
    page.wait_for_selector("button.row[aria-label^='App · S01']", timeout=T * 1000)
    ok("paired, live, with the PC's chips")

    # ---- Turn on alerts: one tap ----
    page.wait_for_selector("text=Turn on alerts", timeout=T * 1000)
    page.wait_for_function("() => [...document.querySelectorAll('button')].some((b) => b.textContent === 'Turn on alerts' && !b.disabled)", timeout=T * 1000)
    assert page.evaluate("[window.__asked, window.__subscribes]") == [0, 0], "asked before the tap"
    page.click("text=Turn on alerts")
    page.wait_for_selector("text=Turn off alerts", timeout=T * 1000)
    assert page.evaluate("[window.__asked, window.__subscribes]") == [1, 1]
    vapid = page.evaluate("window.__vapidKey")
    dev = d.expect(lambda m: m["type"] == "phone_devices" and any(x.get("push") for x in m["devices"]), "a device with push")
    device = next(x for x in dev["devices"] if x.get("push"))
    ok(f"Turn on alerts: one tap, one permission ask; the desktop shows push on for {device['name']}")

    # ---- A Done → one POST, checked on its own ----
    rfc8291_example()
    d.say(A1, f"{MARKER} fix it", "fake-claude prompt")
    d.say(A1, "busy", "fake-claude now")
    pump(1)
    d.say(A1, "idle", "fake-claude now")
    end = time.time() + T
    while not svc.posts:
        assert time.time() < end, "no push reached the stand-in"
        pump(0.05)
    pump(0.5)
    assert len(svc.posts) == 1, f"{len(svc.posts)} posts for one Done"
    post = svc.posts[0]
    assert post["path"] == endpoint[len(svc.origin) :], post["path"]
    hd = post["headers"]
    assert hd["content-encoding"] == "aes128gcm" and hd["content-type"] == "application/octet-stream" and int(hd["ttl"]) > 0, hd
    check_vapid(hd["authorization"], svc.origin, vapid)
    assert MARKER.encode() not in post["body"]
    plain = decrypt(post["body"], ua, auth)
    want = {"title": "Kaava", "body": "App · S01 Done", "session": A1}
    assert json.loads(plain) == want, plain
    assert list(json.loads(plain)) == ["title", "body", "session"] and MARKER not in plain.decode() and "work" not in plain.decode()
    ok(f"a Done: one POST; VAPID ES256 checked (aud {svc.origin}, k the phone's key); RFC 8291 decrypted here: {plain.decode()}")

    # ---- That plaintext to the service worker: the notification, and its tap ----
    reg = None
    end = time.time() + T
    while reg is None:
        reg = regs[-1] if regs else None
        assert reg or time.time() < end, "no service worker"
        pump(0.05)
    cdp.send("ServiceWorker.deliverPushMessage", {"origin": origin, "registrationId": reg, "data": plain.decode()})
    notes = "navigator.serviceWorker.ready.then((r) => r.getNotifications()).then((ns) => ns.map((n) => [n.title, n.body, n.data]))"
    page.wait_for_function(f"() => {notes}.then((ns) => ns.length > 0)", timeout=T * 1000)
    assert page.evaluate(notes) == [["Kaava", "App · S01 Done", {"session": A1}]], page.evaluate(notes)
    worker = next(w for w in context.service_workers if w.url.startswith(origin))
    worker.evaluate("self.registration.getNotifications().then(([n]) => self.dispatchEvent(new NotificationEvent('notificationclick', { notification: n })))")
    page.wait_for_function("() => (document.querySelector('#s-title')?.textContent ?? '').startsWith('App · S01')", timeout=T * 1000)
    ok("the service worker showed 'Kaava / App · S01 Done'; its tap opened App · S01")
    page.click("text=‹ Workspace")

    # ---- Send test ----
    d.send({"type": "phone_push_test", "device_id": device["id"]})
    end = time.time() + T
    while len(svc.posts) < 2:
        assert time.time() < end, "Send test sent nothing"
        pump(0.05)
    test = json.loads(decrypt(svc.posts[1]["body"], ua, auth))
    assert test == {"title": "Kaava", "body": "Kaava · a test message: push works"}, test
    check_vapid(svc.posts[1]["headers"]["authorization"], svc.origin, vapid)
    d.expect(lambda m: m["type"] == "phone_devices" and any(x["id"] == device["id"] and (x.get("push") or {}).get("last", {}).get("state") == "sent" for x in m["devices"]), "the test's status")
    ok("Send test: a POST with the test words; the desktop says sent")

    # ---- Revoke: no more pushes ----
    d.send({"type": "phone_revoke", "device_id": device["id"]})
    d.expect(lambda m: m["type"] == "phone_devices" and all(x["id"] != device["id"] for x in m["devices"]), "the device gone")
    d.say(S1, "busy", "fake-claude now")
    pump(1)
    d.say(S1, "idle", "fake-claude now")
    pump(3)
    assert len(svc.posts) == 2, f"a revoked phone was pushed: {len(svc.posts) - 2} more"
    ok("Revoke: a Done in another project, no POST in 3 s")
    assert refused == [], f"the page asked for another origin: {refused}"
    ok("no request from the page beyond the bridge's origin")


def main() -> int:
    sys.stdout.reconfigure(encoding="utf-8")
    sys.stderr.reconfigure(encoding="utf-8")
    ap = argparse.ArgumentParser()
    ap.add_argument("--target", default=os.environ.get("CARGO_TARGET_DIR", str(ROOT / "target")))
    a = ap.parse_args()
    scratch = Path(tempfile.mkdtemp(prefix="kaava-push-e2e-"))
    dist = scratch / "dist"
    build(dist)
    world = World(Path(a.target), scratch)
    svc = PushService()
    try:
        ep = world.start()
        with sync_playwright() as pw:
            browser = pw.chromium.launch(channel="chromium")
            try:
                context = browser.new_context()
                page = context.new_page()
                try:
                    steps(world, dist, ep, context, page, svc)
                except Exception:
                    try:
                        print("the phone showed:", page.inner_text("body")[:3000], file=sys.stderr)
                    except Exception:
                        pass
                    raise
            finally:
                browser.close()
    finally:
        svc.close()
        world.stop()
        shutil.rmtree(scratch, ignore_errors=True)
    print(f"{len(RESULTS)} passed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
