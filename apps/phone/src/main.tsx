// The phone app's entry (the phone companion plan, Task 8). The channel (Task 6) is not built yet,
// so the app opens on the last workspace it kept (CP12's Minimal summary), said to be unconnected;
// the dev page (dev.html) drives the same views through an in-memory channel.
//
// No network here: the app opens no connection of its own (the real channel will be the bridge's,
// on this same origin; the page's Content-Security-Policy allows nothing else, vite.config.ts).
import { render } from 'preact';
import '../../../docs/design/tokens.css';
import './styles.css';
import { createPhone, documentVisibility } from './phone';
import { loadSummary, type KeyValue } from './summary';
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
render(<App phone={phone} summary={kept ? loadSummary(kept) : null} />, document.getElementById('app')!);

// The service worker caches the app shell (public/sw.js), so the installed app opens while the PC
// can't be reached. Only in a secure context (Tailscale Serve's https), where it is allowed.
if (window.isSecureContext && 'serviceWorker' in navigator && import.meta.env.PROD) {
  navigator.serviceWorker.register('./sw.js').catch(() => {});
}
