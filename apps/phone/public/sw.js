// The phone app's service worker (the phone companion plan, §2.10): it keeps the app shell, so
// the installed app opens while the PC can't be reached, and shows the PC's alerts (Task 10).
//
// - Only this origin's GETs are touched: anything else (another origin, a POST) is left alone, and
//   the app makes no such request anyway (its CSP allows only this origin).
// - Network first, then the kept copy: an update from the PC is taken as soon as it answers, and
//   only answers from the PC itself are kept (updates come only from where the app was installed).
const CACHE = 'kaava-phone-v1';

self.addEventListener('install', () => self.skipWaiting());
self.addEventListener('activate', (event) => event.waitUntil(self.clients.claim()));

self.addEventListener('fetch', (event) => {
  const req = event.request;
  if (req.method !== 'GET' || new URL(req.url).origin !== self.location.origin) return;
  event.respondWith(
    fetch(req).then(
      (res) => {
        if (res.ok && res.type === 'basic') {
          const copy = res.clone();
          event.waitUntil(caches.open(CACHE).then((c) => c.put(req, copy)));
        }
        return res;
      },
      () => caches.open(CACHE).then((c) => c.match(req)).then((hit) => hit || Response.error()),
    ),
  );
});

// ---- Alerts (Task 10): Web Push from the PC, already decrypted by the browser (RFC 8291) ----
//
// - The payload is the PC's `{ title, body, session?, tool?, kind?, link? }` (kaava-ipc's
//   PushPayload): the content level's words, the session a tap opens, and for a Needs you what it
//   waits for and the session's Remote Control link (the ACP plan's §2.7, phone approvals). Only
//   those are read, each strictly (src/alerts.ts's `parsePushPayload` is the same rule); anything
//   else in it is ignored. The link is never shown: it is kept in the notification's data for the tap.
// - Every push shows a notification (iOS requires one each time; the PC sends no silent push): a
//   payload that can't be read shows a plain one, never nothing and never a guess.
// - A tap opens the app at that session: an open window is told (`kaava-open`) and focused; with none,
//   a new one at `#session=<n>`.
// - A Needs you's tap opens its link, checked again here (Remote Control's shape, strictly), in
//   Claude: its dialog is waiting there. Kaava answers nothing. With no good link, or where opening it
//   fails (or the platform is one the hands-on round marks as not handing off), the tap opens the
//   app at that session with Open in Claude first (`#session=<n>&open=claude`).
const GENERIC = { title: 'Kaava', body: 'Something changed: open Kaava' };
const KINDS = ['permission', 'question', 'dialog'];
const TOOL = /^[A-Za-z0-9_:]{1,24}$/;
// User agents whose tap won't hand a link to Claude (filled from H-PA1's findings; none yet).
const NO_HANDOFF = [];

// Remote Control's link shape (crates/kaava-ipc/src/bridge.rs `remote_link_matches`; src/starts.ts
// `remoteLinkOk`, held to the same fixture cases): https, the host exactly claude.ai, a path under
// /code/ with something after it, no `..`, visible ASCII, at most 2048 bytes.
function linkOk(url) {
  if (typeof url !== 'string' || url.length > 2048 || !/^[\x21-\x7e]+$/.test(url)) return false;
  const at = url.indexOf('://');
  if (at < 0 || url.slice(0, at).toLowerCase() !== 'https') return false;
  const rest = url.slice(at + 3);
  const end = rest.search(/[/?#]/);
  const host = end < 0 ? rest : rest.slice(0, end);
  if (host.toLowerCase() !== 'claude.ai') return false;
  const path = end < 0 ? '' : rest.slice(end);
  if (!path.startsWith('/code/')) return false;
  const tail = path.slice(6);
  return tail.length > 0 && !/^[/?#]/.test(tail) && !path.includes('/../') && !path.endsWith('/..');
}

function alertOf(data) {
  let p = null;
  try {
    p = data ? data.json() : null;
  } catch (e) {
    p = null;
  }
  const ok = p && typeof p === 'object' && typeof p.title === 'string' && typeof p.body === 'string' && p.title.length <= 64 && p.body.length <= 512;
  if (!ok) return { title: GENERIC.title, body: GENERIC.body, session: null, kind: null, link: null };
  const session = Number.isInteger(p.session) && p.session >= 0 && p.session <= 0xffffffff ? p.session : null;
  const kind = session !== null && KINDS.includes(p.kind) ? p.kind : null;
  const link = kind !== null && linkOk(p.link) ? p.link : null;
  return { title: p.title, body: p.body, session, kind, link };
}

self.addEventListener('push', (event) => {
  const a = alertOf(event.data);
  const data = { session: a.session };
  if (a.kind !== null) data.kind = a.kind;
  if (a.link !== null) data.link = a.link;
  event.waitUntil(self.registration.showNotification(a.title, { body: a.body, tag: 'kaava-' + (a.session === null ? 'test' : a.session), data }));
});

// The app at `session`: an open window of this origin is told and focused; with none, a new one.
function openApp(session, claude) {
  return self.clients.matchAll({ type: 'window', includeUncontrolled: true }).then((list) => {
    const mine = list.filter((c) => new URL(c.url).origin === self.location.origin);
    if (mine.length > 0) {
      const c = mine[0];
      c.postMessage(claude ? { type: 'kaava-open', session, claude: true } : { type: 'kaava-open', session });
      return Promise.resolve(c.focus ? c.focus() : undefined).catch(() => {});
    }
    return self.clients.openWindow(session === null ? './' : './#session=' + session + (claude ? '&open=claude' : ''));
  });
}

function handsOff() {
  const ua = (self.navigator && self.navigator.userAgent) || '';
  return !NO_HANDOFF.some((re) => re.test(ua));
}

self.addEventListener('notificationclick', (event) => {
  event.notification.close();
  const d = event.notification.data;
  const session = d && Number.isInteger(d.session) ? d.session : null;
  const waits = session !== null && d && KINDS.includes(d.kind);
  // The link, checked again before use: whatever the notification's data says.
  const link = waits && linkOk(d.link) ? d.link : null;
  if (link !== null && handsOff()) {
    event.waitUntil(
      Promise.resolve()
        .then(() => self.clients.openWindow(link))
        .catch(() => openApp(session, true)),
    );
    return;
  }
  event.waitUntil(openApp(session, waits));
});
