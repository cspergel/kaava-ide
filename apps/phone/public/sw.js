// The phone app's service worker (the phone companion plan, §2.10): it keeps the app shell, so
// the installed app opens while the PC can't be reached, and shows the PC's alerts (Task 10).
//
// - Only this origin's GETs are touched: anything else (another origin, a POST) is left alone, and
//   the app makes no such request anyway (its CSP allows only this origin).
// - Network first, then the kept copy: an update from the PC is taken as soon as it answers, and
//   only answers from the PC itself are kept (updates come only from where the app was installed).
const CACHE = 'kaava-phone-v2';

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
// - The payload is the PC's `{ title, body, session? }` and more (kaava-ipc's PushPayload): the
//   content level's words and the session a tap opens. Only those are read, each strictly.
// - Every push shows a notification (iOS requires one each time; the PC sends no silent push): a
//   payload that can't be read shows a plain one, never nothing and never a guess.
// - A tap opens the app at that session: its question is answered in Kaava, whatever program asks.
const GENERIC = { title: 'Kaava', body: 'Something changed: open Kaava' };

function alertOf(data) {
  let p = null;
  try {
    p = data ? data.json() : null;
  } catch (e) {
    p = null;
  }
  const ok = p && typeof p === 'object' && typeof p.title === 'string' && typeof p.body === 'string' && p.title.length <= 64 && p.body.length <= 512;
  if (!ok) return { title: GENERIC.title, body: GENERIC.body, session: null };
  const session = Number.isInteger(p.session) && p.session >= 0 && p.session <= 0xffffffff ? p.session : null;
  return { title: p.title, body: p.body, session };
}

self.addEventListener('push', (event) => {
  const a = alertOf(event.data);
  event.waitUntil(self.registration.showNotification(a.title, { body: a.body, tag: 'kaava-' + (a.session === null ? 'test' : a.session), data: { session: a.session } }));
});

// The app at `session`: an open window of this origin is told and focused; with none, a new one.
function openApp(session) {
  return self.clients.matchAll({ type: 'window', includeUncontrolled: true }).then((list) => {
    const mine = list.filter((c) => new URL(c.url).origin === self.location.origin);
    if (mine.length > 0) {
      mine[0].postMessage({ type: 'kaava-open', session });
      return Promise.resolve(mine[0].focus ? mine[0].focus() : undefined).catch(() => {});
    }
    return self.clients.openWindow(session === null ? './' : './#session=' + session);
  });
}

self.addEventListener('notificationclick', (event) => {
  event.notification.close();
  const d = event.notification.data;
  event.waitUntil(openApp(d && Number.isInteger(d.session) ? d.session : null));
});
