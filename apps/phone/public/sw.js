// The phone app's service worker (the phone companion plan, §2.10): it keeps the app shell, so
// the installed app opens while the PC can't be reached. Push is Task 10's.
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
