// Pairing a phone, on the PC (the phone companion plan, §2.2, CP5; Task 6): the Phone chunk's model,
// pure. It reads the supervisor's pairing messages (crates/kaava-ipc/src/phone_pair.rs; strict: a
// message not exactly of its shape is not taken) and keeps the one pairing sheet's step:
// - `offer`: the QR's link and the typed code, until `expires_at`;
// - `pending`: a phone finished the handshake; its six digits, the name it suggests;
// - `ended`: why it ended, in words.
// The secret and the code live only in the `offer` step: any other step drops them, so they leave
// the page with the sheet. Never logged.
import { signal } from '@preact/signals';
import type { Serve } from './PhoneServe';

export type Suite = 'x25519' | 'p256';
export interface Device {
  id: string;
  name: string;
  suite: Suite;
  paired_at: number;
  last_seen?: number;
  /** Web Push (Task 10): present while the phone's subscription is kept; its last send this run. */
  push?: DevicePush;
}
export interface DevicePush {
  since: number;
  last?: { state: 'sent' | 'failed' | 'unknown'; at: number; detail?: string };
}
export type PairEnd = 'paired' | 'expired' | 'tries' | 'cancelled' | 'replaced' | 'left' | 'failed';
export type PairRefusal = 'off' | 'unknown' | 'name' | 'full' | 'no_device' | 'no_push' | 'store';

export type Step =
  | { step: 'asking' }
  | { step: 'offer'; offerId: string; secret: string; code: string; expiresAt: number; port: number | null }
  | { step: 'pending'; offerId: string; sas: string; name: string; suite: Suite; until: number }
  | { step: 'ended'; reason: PairEnd | PairRefusal };

type Obj = Record<string, unknown>;
const isObj = (v: unknown): v is Obj => typeof v === 'object' && v !== null && !Array.isArray(v);
const isTime = (v: unknown): v is number => Number.isSafeInteger(v) && (v as number) >= 0;
const isId = (v: unknown): v is string => typeof v === 'string' && /^[A-Za-z0-9._-]{1,64}$/.test(v);
const isSuite = (v: unknown): v is Suite => v === 'x25519' || v === 'p256';
const ENDS: readonly string[] = ['paired', 'expired', 'tries', 'cancelled', 'replaced', 'left', 'failed'];
const REFUSALS: readonly string[] = ['off', 'unknown', 'name', 'full', 'no_device', 'no_push', 'store'];

export type PairMsg =
  | { type: 'phone_devices'; devices: Device[] }
  | { type: 'pair_offer'; offer_id: string; secret: string; code: string; expires_at: number; port: number | null }
  | { type: 'pair_pending'; offer_id: string; sas: string; name: string; suite: Suite; until: number }
  | { type: 'pair_ended'; offer_id: string; reason: PairEnd }
  | { type: 'pair_refused'; reason: PairRefusal; offer_id?: string };

const isLast = (l: unknown): boolean =>
  isObj(l) && (l.state === 'sent' || l.state === 'failed' || l.state === 'unknown') && isTime(l.at) && (l.detail === undefined || typeof l.detail === 'string');
const isPush = (p: unknown): boolean => p === undefined || (isObj(p) && isTime(p.since) && (p.last === undefined || isLast(p.last)));
const isDevice = (d: unknown): d is Device =>
  isObj(d) && isId(d.id) && typeof d.name === 'string' && isSuite(d.suite) && isTime(d.paired_at) && (d.last_seen === undefined || isTime(d.last_seen)) && isPush(d.push);

/** One of the pairing messages, or null. */
export function parsePairMsg(raw: string): PairMsg | null {
  let m: unknown;
  try {
    m = JSON.parse(raw);
  } catch {
    return null;
  }
  if (!isObj(m)) return null;
  switch (m.type) {
    case 'phone_devices':
      return Array.isArray(m.devices) && m.devices.every(isDevice) ? (m as PairMsg) : null;
    case 'pair_offer':
      return isId(m.offer_id) && typeof m.secret === 'string' && /^[A-Za-z0-9_-]{22}$/.test(m.secret) && typeof m.code === 'string' && /^[0-9A-Z]{10}$/.test(m.code) && isTime(m.expires_at) && (m.port === null || m.port === undefined || (Number.isInteger(m.port) && (m.port as number) > 0 && (m.port as number) < 65536))
        ? { type: 'pair_offer', offer_id: m.offer_id, secret: m.secret, code: m.code, expires_at: m.expires_at, port: (m.port as number | undefined) ?? null }
        : null;
    case 'pair_pending':
      return isId(m.offer_id) && typeof m.sas === 'string' && /^\d{6}$/.test(m.sas) && typeof m.name === 'string' && isSuite(m.suite) && isTime(m.until) ? (m as PairMsg) : null;
    case 'pair_ended':
      return isId(m.offer_id) && ENDS.includes(m.reason as string) ? (m as PairMsg) : null;
    case 'pair_refused':
      return REFUSALS.includes(m.reason as string) && (m.offer_id === undefined || isId(m.offer_id)) ? (m as PairMsg) : null;
    default:
      return null;
  }
}

/** The QR's link: the address the phone opens, the secret in the fragment only (never sent to a server). */
export function pairUrl(origin: string, secret: string): string {
  return `${origin.replace(/\/+$/, '')}/#pair=v1.${secret}.ts`;
}

/** An address the phone can open: `https://host[:port]`, nothing after it (or `http://127.0.0.1` to test). */
export function originOk(origin: string): boolean {
  let u: URL;
  try {
    u = new URL(origin);
  } catch {
    return false;
  }
  const loopback = u.protocol === 'http:' && (u.hostname === '127.0.0.1' || u.hostname === 'localhost');
  return (u.protocol === 'https:' || loopback) && !u.username && !u.password && (u.pathname === '/' || u.pathname === '') && !u.search && !u.hash && !origin.trim().endsWith('?');
}

export const formatCode = (code: string): string => `${code.slice(0, 5)}-${code.slice(5)}`;
export const formatSas = (sas: string): string => `${sas.slice(0, 3)} ${sas.slice(3)}`;

/** `m:ss` until `at`. */
export function countdown(at: number, now: number): string {
  const s = Math.max(0, Math.ceil((at - now) / 1000));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`;
}

export function endWords(reason: PairEnd | PairRefusal): string {
  switch (reason) {
    case 'paired':
      return 'Paired.';
    case 'expired':
      return 'The code expired: nothing was paired.';
    case 'tries':
      return 'The code was tried 5 times without the right answer, so it no longer works.';
    case 'cancelled':
      return 'Cancelled: nothing was paired.';
    case 'replaced':
      return 'A newer pairing replaced this one.';
    case 'left':
      return 'The phone left before Pair: nothing was paired.';
    case 'failed':
      return 'The pairing stopped (the bridge stopped, or the device could not be saved).';
    case 'off':
      return 'Turn Phone on first.';
    case 'unknown':
      return 'That pairing is no longer waiting.';
    case 'name':
      return 'A name of 1 to 64 characters, please.';
    case 'full':
      return 'Sixteen phones are paired: revoke one first.';
    case 'no_device':
      return 'That phone is no longer paired.';
    case 'no_push':
      return 'Alerts are off on that phone: turn them on in the Kaava app on the phone first.';
    case 'store':
      return "Kaava's state file said no: nothing changed.";
  }
}

/** The chunk's state: the devices, the pairing sheet's step (null: closed), and the last Tailscale check ('checking' while one runs). */
export const phonePair = {
  devices: signal<Device[] | null>(null),
  step: signal<Step | null>(null),
  serve: signal<Serve | 'checking' | null>(null),
  /** Send test (Task 10): the phone asked for, then the PC's refusal in words if it refused. */
  testing: signal<{ device: string; words: string | null } | null>(null),
};

/** A phone's alerts, in words: on since when, and the last send's status. */
export function pushWords(d: Device, clock: (at: number) => string): string {
  if (!d.push) return 'Alerts off (turn them on in the Kaava app on the phone)';
  const last = d.push.last;
  const tail = !last ? '' : last.state === 'sent' ? ` · last sent ${clock(last.at)}` : last.state === 'failed' ? ` · failed ${clock(last.at)}${last.detail ? `: ${last.detail}` : ''}` : '';
  return `Alerts on since ${clock(d.push.since)}${tail}`;
}

/** The address the phone opens, once the check says Serve is ready. */
export function readyUrl(s: Serve | 'checking' | null): string | null {
  return s !== null && s !== 'checking' && s.serve.state === 'ready' ? s.serve.url : null;
}

/** Takes one message into the state; whether it was a pairing message. */
export function take(raw: string): boolean {
  const m = parsePairMsg(raw);
  if (!m) return false;
  const step = phonePair.step.peek();
  const mine = (id: string): boolean => step !== null && 'offerId' in step && step.offerId === id;
  switch (m.type) {
    case 'phone_devices':
      phonePair.devices.value = m.devices;
      // Send test's answer is the device's new status.
      if (phonePair.testing.peek()?.words === null) phonePair.testing.value = null;
      break;
    case 'pair_offer':
      if (step?.step === 'asking') phonePair.step.value = { step: 'offer', offerId: m.offer_id, secret: m.secret, code: m.code, expiresAt: m.expires_at, port: m.port };
      break;
    case 'pair_pending':
      if (mine(m.offer_id)) phonePair.step.value = { step: 'pending', offerId: m.offer_id, sas: m.sas, name: m.name, suite: m.suite, until: m.until };
      break;
    case 'pair_ended':
      if (mine(m.offer_id)) phonePair.step.value = { step: 'ended', reason: m.reason };
      break;
    case 'pair_refused': {
      const t = phonePair.testing.peek();
      if (t && t.words === null && m.offer_id === undefined) {
        phonePair.testing.value = { device: t.device, words: endWords(m.reason) };
        break;
      }
      if (step && step.step !== 'ended' && (m.offer_id === undefined || mine(m.offer_id))) phonePair.step.value = { step: 'ended', reason: m.reason };
      break;
    }
  }
  return true;
}
