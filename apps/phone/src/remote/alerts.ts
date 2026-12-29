// Turning alerts on and off (Web Push; the PC sends them, `phone_push`): asked only on the user's tap,
// and only where the phone can (an iPhone: from the Home Screen).
import type { Client } from './client';

/** The tab a tapped alert opened the app at (`#session=<n>`, public/sw.js), or null. */
export function tapped(hash: string): number | null {
  const m = /^#session=(\d{1,10})$/.exec(hash);
  return m && Number(m[1]) <= 0xffff_ffff ? Number(m[1]) : null;
}

export function alertsPossible(env: { installed: boolean; ios: boolean }): boolean {
  return (!env.ios || env.installed) && 'Notification' in window && 'serviceWorker' in navigator && 'PushManager' in window;
}

const bytes = (b64: string): Uint8Array<ArrayBuffer> => Uint8Array.from(atob(b64.replace(/-/g, '+').replace(/_/g, '/')), (ch) => ch.charCodeAt(0));
const b64url = (b: ArrayBuffer | null): string => btoa(String.fromCharCode(...new Uint8Array(b ?? new ArrayBuffer(0)))).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');

/** Asks, subscribes and tells the PC: null, or why it isn't on. */
export async function alertsOn(c: Client): Promise<string | null> {
  const key = c.push?.key;
  if (typeof key !== 'string') return "The PC isn't connected.";
  try {
    // First in the tap: iOS lets only a user's gesture ask.
    const p = await Notification.requestPermission();
    if (p !== 'granted') return p === 'denied' ? "Notifications are blocked for Kaava in the phone's Settings." : 'Not turned on: notifications were not allowed.';
    const reg = await navigator.serviceWorker.ready;
    const old = await reg.pushManager.getSubscription();
    const sub = old ?? (await reg.pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: bytes(key) }));
    c.sendPush({ type: 'phone_push', op: 'subscribe', subscription: { endpoint: sub.endpoint, p256dh: b64url(sub.getKey('p256dh')), auth: b64url(sub.getKey('auth')) } });
    return null;
  } catch {
    return "This phone couldn't turn alerts on.";
  }
}

/** How long the PC has to say that it forgot this phone's alerts. */
const END_MS = 2_000;

/** Ends this phone's alerts, here and at the PC. False: neither could be done. */
export async function alertsEnd(c: Client, wait = (ms: number): Promise<void> => new Promise((ok) => setTimeout(ok, ms))): Promise<boolean> {
  let here = false;
  try {
    // Not `ready`, which never comes where there is no worker.
    const sub = await (await navigator.serviceWorker?.getRegistration())?.pushManager?.getSubscription();
    here = !sub || (await sub.unsubscribe());
  } catch {
    /* the PC forgets it all the same */
  }
  if (c.push?.on !== true) return here;
  if (!c.sendPush({ type: 'phone_push', op: 'unsubscribe' })) return here;
  for (let n = 0; n < END_MS / 50 && c.push?.on === true; n += 1) await wait(50);
  return here || c.push?.on !== true;
}
