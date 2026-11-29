// Web Push's messages on the phone (the phone companion plan, Task 10; crates/kaava-ipc/src/phone_push.rs),
// held to crates/kaava-ipc/fixtures/phone_push_msgs.json both ways (alerts.test.tsx):
// - `phone_push { op: state | subscribe | unsubscribe, subscription? }`, sent as it is (bridge_allow.json's
//   rule `own`: the bridge passes it on only from a channel that proved a paired device, and adds that
//   device itself);
// - `phone_push { key, on, refused?, skip_linked? }`: the PC's VAPID key, whether this phone's
//   subscription is kept, and whether its skip switch is on (`op: skip_linked`: no Needs you for a
//   session whose Remote Control link Claude's own push covers; off by default);
// - the push's payload (`parsePushPayload`, public/sw.js's rule): the words, the session, and for a
//   Needs you its kind, the tool the words name and the Remote Control link (never shown).
// The browser's side (the permission, the subscription) lives in the Alerts chunk (ui/Alerts.tsx), and
// asks only on the user's tap, never on load.

export type PushRefusal = 'host' | 'shape' | 'device' | 'store';
export type PushState = { type: 'phone_push'; key: string; on: boolean; refused?: PushRefusal; skip_linked?: true };
export type PushSubscriptionJson = { endpoint: string; p256dh: string; auth: string };
export type PushOut =
  | { type: 'phone_push'; op: 'state' }
  | { type: 'phone_push'; op: 'subscribe'; subscription: PushSubscriptionJson }
  | { type: 'phone_push'; op: 'unsubscribe' }
  | { type: 'phone_push'; op: 'skip_linked'; skip_linked: boolean };

import { remoteLinkOk } from './starts';
import { toolOk } from './shared';

const B64URL = /^[A-Za-z0-9_-]+$/;
const REFUSALS: readonly unknown[] = ['host', 'shape', 'device', 'store'];

/** The PC's `phone_push`, or null for anything not exactly it. */
export function parsePushState(m: Record<string, unknown>): PushState | null {
  if (typeof m.key !== 'string' || !B64URL.test(m.key) || typeof m.on !== 'boolean') return null;
  if (m.refused !== undefined && !REFUSALS.includes(m.refused)) return null;
  if (m.skip_linked !== undefined && m.skip_linked !== true) return null;
  const keys = Object.keys(m).filter((k) => k !== 'type' && k !== 'key' && k !== 'on' && k !== 'refused' && k !== 'skip_linked');
  if (keys.length > 0) return null;
  return { type: 'phone_push', key: m.key, on: m.on, ...(m.refused !== undefined ? { refused: m.refused as PushRefusal } : {}), ...(m.skip_linked === true ? { skip_linked: true as const } : {}) };
}

export const pushOut = {
  state: (): PushOut => ({ type: 'phone_push', op: 'state' }),
  subscribe: (s: PushSubscriptionJson): PushOut => ({ type: 'phone_push', op: 'subscribe', subscription: { endpoint: s.endpoint, p256dh: s.p256dh, auth: s.auth } }),
  unsubscribe: (): PushOut => ({ type: 'phone_push', op: 'unsubscribe' }),
  skipLinked: (on: boolean): PushOut => ({ type: 'phone_push', op: 'skip_linked', skip_linked: on }),
};

export type PushWait = 'permission' | 'question' | 'dialog';
const WAITS: readonly unknown[] = ['permission', 'question', 'dialog'];

/** A push's payload as public/sw.js reads it: each field strictly, a bad one dropped, anything else ignored. */
export type PushPayload = { title: string; body: string; session: number | null; tool: string | null; kind: PushWait | null; link: string | null };

/** public/sw.js's `alertOf`, the same rule (swPush.test.ts holds the two together): null for words it can't read. */
export function parsePushPayload(p: unknown): PushPayload | null {
  if (typeof p !== 'object' || p === null || Array.isArray(p)) return null;
  const m = p as Record<string, unknown>;
  if (typeof m.title !== 'string' || typeof m.body !== 'string' || m.title.length > 64 || m.body.length > 512) return null;
  const session = Number.isInteger(m.session) && (m.session as number) >= 0 && (m.session as number) <= 0xffff_ffff ? (m.session as number) : null;
  const kind = session !== null && WAITS.includes(m.kind) ? (m.kind as PushWait) : null;
  const tool = kind !== null && typeof m.tool === 'string' && toolOk(m.tool) ? m.tool : null;
  const link = kind !== null && typeof m.link === 'string' && remoteLinkOk(m.link) ? m.link : null;
  return { title: m.title, body: m.body, session, tool, kind, link };
}

/**
 * A `#session=<n>` address (a tapped notification opened the app), or null. Never the pairing
 * fragment. `&open=claude`: a Needs you's tap that didn't hand off to Claude: Open in Claude first.
 */
export function tapFromHash(hash: string): { session: number; claude: boolean } | null {
  const m = /^#session=(\d{1,10})(&open=claude)?$/.exec(hash);
  if (!m) return null;
  const n = Number(m[1]);
  return n <= 0xffff_ffff ? { session: n, claude: m[2] !== undefined } : null;
}

/** [`tapFromHash`]'s session. */
export function sessionFromHash(hash: string): number | null {
  return tapFromHash(hash)?.session ?? null;
}
