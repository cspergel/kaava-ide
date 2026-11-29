// Alerts on the phone (the phone companion plan, Task 10; a lazy chunk): Web Push to the installed app.
//
// - **Only the installed app can get alerts.** iOS gives `PushManager` and `Notification` to a web app
//   added to the Home Screen only (Task 0's spike: "app only"); in Safari's tab or another app's
//   in-app browser this row says "Add to Home Screen to get alerts", and offers no switch.
// - **The permission is asked only on the user's tap** (Turn on alerts), first thing in the tap, never
//   on load. Then the browser's subscription, made with the PC's VAPID key, goes to the PC over the
//   encrypted channel (`phone_push { op: subscribe }`); the PC answers whether it kept it.
// - **Turn off** drops the browser's subscription and tells the PC (`op: unsubscribe`).
// - Nothing is sent while the channel is down: the buttons are off, and say why.
// - **Skip when Claude covers it** (phone approvals; off by default, this phone only): while on, the PC
//   sends this phone no Needs you for a session with Remote Control on, whose dialog Claude's own push
//   ("Push when actions required") already names. Kaava's Done and Failed still come.
import { useEffect, useState } from 'preact/hooks';
import { pushOut, type PushRefusal, type PushSubscriptionJson } from '../alerts';
import type { Phone } from '../phone';

type Permission = 'default' | 'granted' | 'denied';

/** What the row needs of the browser (tests give their own). */
export interface PushEnv {
  /** Opened from the Home Screen (`display-mode: standalone`, or iOS's `navigator.standalone`). */
  installed(): boolean;
  /** A service worker, `PushManager` and `Notification` are here. */
  supported(): boolean;
  request(): Promise<Permission>;
  /** The browser's subscription for `key` (the PC's VAPID key), made or the one kept. */
  subscribe(key: Uint8Array): Promise<PushSubscriptionJson>;
  unsubscribe(): Promise<void>;
}

const fromB64url = (s: string): Uint8Array => {
  const b = atob(s.replace(/-/g, '+').replace(/_/g, '/') + '='.repeat((4 - (s.length % 4)) % 4));
  return Uint8Array.from(b, (c) => c.charCodeAt(0));
};

/** Whether a subscription's `applicationServerKey` is `key` (an unknown one is not). */
const sameKey = (have: ArrayBuffer | null, key: Uint8Array): boolean => {
  if (!have) return false;
  const a = new Uint8Array(have);
  return a.length === key.length && a.every((b, i) => b === key[i]);
};

/** The browser's own. */
export function browserPushEnv(w: Window & typeof globalThis = window): PushEnv {
  const nav = w.navigator as Navigator & { standalone?: boolean };
  const reg = (): Promise<ServiceWorkerRegistration> => nav.serviceWorker.ready;
  return {
    installed: () => nav.standalone === true || (typeof w.matchMedia === 'function' && w.matchMedia('(display-mode: standalone)').matches),
    supported: () => 'serviceWorker' in nav && 'PushManager' in w && 'Notification' in w,
    request: () => w.Notification.requestPermission(),
    subscribe: async (key) => {
      const r = await reg();
      const fresh = (): Promise<PushSubscription> => r.pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: key as BufferSource });
      // A subscription kept from before is reused only if it was made with this key: after Unpair all
      // the PC has a new VAPID key, and a push service refuses the old one's pushes.
      let sub = await r.pushManager.getSubscription();
      if (sub && !sameKey(sub.options?.applicationServerKey ?? null, key)) {
        await sub.unsubscribe();
        sub = null;
      }
      try {
        sub ??= await fresh();
      } catch {
        // The browser still holds one made with another key: drop it, and subscribe once more.
        await (await r.pushManager.getSubscription())?.unsubscribe();
        sub = await fresh();
      }
      const j = sub.toJSON();
      if (!j.endpoint || !j.keys?.p256dh || !j.keys?.auth) throw new Error('no keys');
      return { endpoint: j.endpoint, p256dh: j.keys.p256dh, auth: j.keys.auth };
    },
    unsubscribe: async () => {
      const sub = await (await reg()).pushManager.getSubscription();
      await sub?.unsubscribe();
    },
  };
}

export const ADD_TO_HOME = 'Add to Home Screen to get alerts';

const refusedWords: Record<PushRefusal, string> = {
  host: "The PC won't send to this phone's push service.",
  shape: "The PC couldn't read this phone's subscription.",
  device: "The PC doesn't know this phone any more: pair it again.",
  store: "The PC couldn't keep it: try again.",
};

export function Alerts({ phone, env }: { phone: Phone; env?: PushEnv }) {
  const [e] = useState(() => env ?? browserPushEnv());
  const [words, setWords] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const state = phone.push.value;
  const live = phone.view.value.link.kind === 'live';
  // The PC's answer ends a turn-on or turn-off; a refusal is said.
  useEffect(() => {
    if (!state) return;
    setBusy(false);
    if (state.refused) setWords(refusedWords[state.refused]);
  }, [state]);
  if (!e.installed() || !e.supported())
    return (
      <p class="alerts note" aria-label="Alerts">
        {ADD_TO_HOME}
      </p>
    );
  const turnOn = (): void => {
    if (!state || !live) return;
    const key = state.key;
    // First thing in the tap: iOS lets only a user's gesture ask.
    const asked = e.request();
    setBusy(true);
    setWords(null);
    void asked
      .then(async (p) => {
        if (p !== 'granted') {
          setBusy(false);
          setWords(p === 'denied' ? 'Notifications are blocked for Kaava in Settings.' : 'Not turned on: notifications were not allowed.');
          return;
        }
        const sub = await e.subscribe(fromB64url(key));
        if (!phone.sendPush(pushOut.subscribe(sub))) {
          setBusy(false);
          setWords("Not sent: the PC isn't connected.");
        }
      })
      .catch(() => {
        setBusy(false);
        setWords("This phone couldn't make a push subscription.");
      });
  };
  const turnOff = (): void => {
    if (!live) return;
    setBusy(true);
    setWords(null);
    void e
      .unsubscribe()
      .catch(() => {})
      .then(() => {
        if (!phone.sendPush(pushOut.unsubscribe())) {
          setBusy(false);
          setWords("Not sent: the PC isn't connected.");
        }
      });
  };
  const toggleSkip = (): void => {
    if (!state || !live) return;
    setBusy(true);
    setWords(null);
    if (!phone.sendPush(pushOut.skipLinked(state.skip_linked !== true))) {
      setBusy(false);
      setWords("Not sent: the PC isn't connected.");
    }
  };
  return (
    <section class="alerts" aria-labelledby="g-alerts">
      <h2 id="g-alerts">Alerts</h2>
      <p class="note" role="status">
        {!live ? 'Alerts can be changed once the PC is connected.' : !state ? 'Asking the PC…' : state.on ? 'Alerts on: Done, Needs you and Failed, in a few words.' : 'Alerts off.'}
      </p>
      {state?.on ? (
        <button type="button" class="act" disabled={!live || busy} onClick={turnOff}>
          Turn off alerts
        </button>
      ) : (
        <button type="button" class="act" disabled={!live || busy || !state} onClick={turnOn}>
          Turn on alerts
        </button>
      )}
      {state?.on ? (
        <label class="skip">
          <input type="checkbox" checked={state.skip_linked === true} disabled={!live || busy} onChange={toggleSkip} />{' '}
          Skip Kaava's Needs you when Claude's own push covers it (a session with Remote Control on)
        </label>
      ) : null}
      {words ? <p class="note">{words}</p> : null}
    </section>
  );
}
