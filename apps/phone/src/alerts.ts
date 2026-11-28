// Web Push's messages on the phone (the phone companion plan, Task 10; crates/kaava-ipc/src/phone_push.rs),
// held to crates/kaava-ipc/fixtures/phone_push_msgs.json both ways (alerts.test.tsx):
// - `phone_push { op: state | subscribe | unsubscribe, subscription? }`, sent as it is (bridge_allow.json's
//   rule `own`: the bridge passes it on only from a channel that proved a paired device, and adds that
//   device itself);
// - `phone_push { key, on, refused? }`: the PC's VAPID key and whether this phone's subscription is kept.
// The browser's side (the permission, the subscription) lives in the Alerts chunk (ui/Alerts.tsx), and
// asks only on the user's tap, never on load.

export type PushRefusal = 'host' | 'shape' | 'device' | 'store';
export type PushState = { type: 'phone_push'; key: string; on: boolean; refused?: PushRefusal };
export type PushSubscriptionJson = { endpoint: string; p256dh: string; auth: string };
export type PushOut =
  | { type: 'phone_push'; op: 'state' }
  | { type: 'phone_push'; op: 'subscribe'; subscription: PushSubscriptionJson }
  | { type: 'phone_push'; op: 'unsubscribe' };

const B64URL = /^[A-Za-z0-9_-]+$/;
const REFUSALS: readonly unknown[] = ['host', 'shape', 'device', 'store'];

/** The PC's `phone_push`, or null for anything not exactly it. */
export function parsePushState(m: Record<string, unknown>): PushState | null {
  if (typeof m.key !== 'string' || !B64URL.test(m.key) || typeof m.on !== 'boolean') return null;
  if (m.refused !== undefined && !REFUSALS.includes(m.refused)) return null;
  const keys = Object.keys(m).filter((k) => k !== 'type' && k !== 'key' && k !== 'on' && k !== 'refused');
  if (keys.length > 0) return null;
  return { type: 'phone_push', key: m.key, on: m.on, ...(m.refused !== undefined ? { refused: m.refused as PushRefusal } : {}) };
}

export const pushOut = {
  state: (): PushOut => ({ type: 'phone_push', op: 'state' }),
  subscribe: (s: PushSubscriptionJson): PushOut => ({ type: 'phone_push', op: 'subscribe', subscription: { endpoint: s.endpoint, p256dh: s.p256dh, auth: s.auth } }),
  unsubscribe: (): PushOut => ({ type: 'phone_push', op: 'unsubscribe' }),
};

/** A `#session=<n>` address (a tapped notification opened the app), or null. Never the pairing fragment. */
export function sessionFromHash(hash: string): number | null {
  const m = /^#session=(\d{1,10})$/.exec(hash);
  if (!m) return null;
  const n = Number(m[1]);
  return n <= 0xffff_ffff ? n : null;
}
