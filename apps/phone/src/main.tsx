// The phone app's entry: Kaava Remote (docs/design/phone-remote/DESIGN.md). It pairs or connects
// (channel/run.ts), and draws what the PC says (remote/). Its only network is the bridge's channel on
// this same origin: the page's Content-Security-Policy allows nothing else (vite.config.ts).
import './remote/remote.css';
import { browserSocket } from './channel/link';
import { createLink } from './channel/run';
import { indexedDbStore } from './channel/store';
import { Client } from './remote/client';
import { tapped as tabFromHash } from './remote/alerts';
import { createApp } from './remote/app';
import type { Phone } from './phone';

function storage(): Storage | null {
  try {
    return window.localStorage;
  } catch {
    return null;
  }
}
const kept = storage();
const ios = /iPhone|iPad|iPod/.test(navigator.userAgent) || (navigator.platform === 'MacIntel' && navigator.maxTouchPoints > 1);
const installed = matchMedia('(display-mode: standalone)').matches || (navigator as { standalone?: boolean }).standalone === true;

const client = new Client({ get: (k) => kept?.getItem(k) ?? null, set: (k, v) => kept?.setItem(k, v) });
// A tapped alert opened the app at `#session=<n>`: that tab, once the PC names it.
const tapped = tabFromHash(location.hash);
const clearHash = (): void => history.replaceState(null, '', location.pathname + location.search);
if (tapped !== null) clearHash();

const link = createLink(
  { attach: (t) => client.attach(t), detach: () => client.dropped('lost'), unreachable: () => client.dropped('lost') } as Pick<Phone, 'attach' | 'detach' | 'unreachable'> as Phone,
  {
    open: browserSocket(location),
    store: indexedDbStore(),
    userAgent: navigator.userAgent,
    // On an iPhone, Safari and the Home Screen app keep separate pairings: a code opened in Safari is
    // left for the app rather than spent here.
    fragment: { read: () => (ios && !installed ? '' : location.hash), clear: clearHash },
    hidden: () => document.visibilityState === 'hidden',
    onVisible: (fn) => {
      document.addEventListener('visibilitychange', fn);
      return () => document.removeEventListener('visibilitychange', fn);
    },
  },
);
const app = createApp(document.getElementById('remote')!, client, link, { ios, installed, camera: !!navigator.mediaDevices?.getUserMedia, kept });
if (tapped !== null) app.openWhenKnown(tapped);
void link.start();

// The service worker keeps the app, so the installed one opens (and can explain) while the PC can't be
// reached; and shows the PC's alerts. Only over https (Tailscale Serve's).
if (window.isSecureContext && 'serviceWorker' in navigator && import.meta.env.PROD) {
  // The build stamps sw.js, so a new version of the page is a new worker: asked for whenever the app is
  // opened or brought back (iOS wakes a Home Screen app without loading it again), and taken by a reload.
  const had = navigator.serviceWorker.controller !== null;
  let first = !had;
  navigator.serviceWorker.addEventListener('controllerchange', () => (first ? (first = false) : app.update()));
  navigator.serviceWorker
    .register('./sw.js', { updateViaCache: 'none' })
    .then((r) => document.addEventListener('visibilitychange', () => document.visibilityState === 'visible' && void r.update().catch(() => {})))
    .catch(() => {});
  navigator.serviceWorker.addEventListener('message', (e: MessageEvent) => {
    const d = e.data as { type?: unknown; session?: unknown } | null;
    if (d?.type === 'kaava-open' && Number.isInteger(d.session) && (d.session as number) >= 0) app.openWhenKnown(d.session as number);
  });
}
