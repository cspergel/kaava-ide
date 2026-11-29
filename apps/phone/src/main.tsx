// The phone app's entry (the phone companion plan, Tasks 8 and 6). It opens on the last workspace it
// kept (CP12's Minimal summary), then pairs or connects (channel/run.ts): the QR's link pairs at
// once, a kept pairing connects with its key, and with neither the pairing screen asks for the
// typed code or a scan. The dev page (dev.html) drives the same views through an in-memory channel.
//
// Its only network is the bridge's channel on this same origin (`/channel`, channel/link.ts): the
// page's Content-Security-Policy allows nothing else (vite.config.ts).
import { render } from 'preact';
import '../../../docs/design/tokens.css';
import './styles.css';
import { browserSocket } from './channel/link';
import { createLink } from './channel/run';
import { indexedDbStore } from './channel/store';
import { createPhone, documentVisibility } from './phone';
import { loadSummary, type KeyValue } from './summary';
import { tapFromHash } from './alerts';
import { App } from './ui/App';

function storage(): KeyValue | null {
  try {
    return window.localStorage;
  } catch {
    return null;
  }
}

const kept = storage();
const phone = createPhone({ storage: kept, visibility: documentVisibility(document) });
// A tapped notification (public/sw.js) opened the app at `#session=<n>` (`&open=claude`: a Needs
// you whose link didn't open in Claude, so Open in Claude comes first): that session's screen opens
// once the PC names it. Read and cleared before the pairing link looks at the fragment.
const tapped = tapFromHash(location.hash);
if (tapped !== null) {
  history.replaceState(null, '', location.pathname + location.search);
  phone.openWhenKnown(tapped.session, tapped.claude);
}
const link = createLink(phone, {
  open: browserSocket(location),
  store: indexedDbStore(),
  userAgent: navigator.userAgent,
  fragment: { read: () => location.hash, clear: () => history.replaceState(null, '', location.pathname + location.search) },
  hidden: () => document.visibilityState === 'hidden',
  onVisible: (fn) => {
    document.addEventListener('visibilitychange', fn);
    return () => document.removeEventListener('visibilitychange', fn);
  },
});
const camera = !!navigator.mediaDevices?.getUserMedia;
render(<App phone={phone} summary={kept ? loadSummary(kept) : null} link={link} camera={camera} />, document.getElementById('app')!);
void link.start();

// The service worker caches the app shell (public/sw.js), so the installed app opens while the PC
// can't be reached. Only in a secure context (Tailscale Serve's https), where it is allowed.
if (window.isSecureContext && 'serviceWorker' in navigator && import.meta.env.PROD) {
  navigator.serviceWorker.register('./sw.js').catch(() => {});
  // A tapped notification while the app is open: the service worker names the session.
  navigator.serviceWorker.addEventListener('message', (e: MessageEvent) => {
    const d = e.data as { type?: unknown; session?: unknown; claude?: unknown } | null;
    if (d?.type === 'kaava-open' && Number.isInteger(d.session) && (d.session as number) >= 0) phone.openWhenKnown(d.session as number, d.claude === true);
  });
}
