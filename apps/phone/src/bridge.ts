// The phone's side of the bridge's messages (the phone companion plan, §2.3 and §4.2), inside the
// channel. The channel itself (Noise over WebCrypto, Task 6) and the transport (Tailscale Serve,
// Task 7) are not built yet: this file names what the views need from them, a `Transport` that
// carries JSON text both ways, and parses the companion's own few messages. Everything else is the
// supervisor's own `ServerMsg`, parsed by the desktop's protocol.ts (`parseServerMsg`).
//
// The shapes are crates/kaava-ipc/src/bridge.rs's `PhoneMsg` and `PhoneServerMsg`, held to
// crates/kaava-ipc/fixtures/phone_msgs.json both ways (bridge.test.ts):
// - `hello_phone { v, app_version }` → `welcome_phone { v, pc_name, features, transport, pc }`, or
//   `phone_refused { reason: update_pc | reload_app }` (another major version; the channel closes);
// - `rev { session_id, rev }`: a session's state revision, what an action's `based_on` names (Task 9);
// - `act_refused { id, reason }`: an action not passed on (Task 9's; parsed, not acted on here);
// - `pc { state: asleep | awake, at }` (the bridge's last word before the PC sleeps);
// - `ping` → `pong`.
// What the phone may send as it is: bridge_allow.json's `read` messages, and its one `own` (`phone_push`,
// alerts.ts), which the bridge passes on only for this channel's own paired device (the test holds it).
// A message that is not exactly one of these, nor a `ServerMsg`, is dropped: never half-understood.
import { parseServerMsg, type ClientMsg, type ServerMsg } from './shared';
import { parseStartMsg, START_TYPES, type StartAct, type StartMsg } from './starts';
import { parseReviewRefused, type Act, type ReviewRefused } from './actions';
import { parsePushState, type PushOut, type PushState } from './alerts';

/** The channel's major version this app speaks (§2.3: an unknown one is "Update" or "Reload"). */
export const PHONE_PROTOCOL = 1;
export const APP_VERSION = '0.0.1';

export type PcState = 'awake' | 'asleep';
export type TransportKind = 'tailscale' | 'relay';

export type PhoneServerMsg =
  | { type: 'welcome_phone'; v: number; pc_name: string; features: string[]; transport: TransportKind; pc: PcState }
  | { type: 'phone_refused'; reason: 'update_pc' | 'reload_app' }
  | { type: 'act_refused'; id: string; reason: 'stale' | 'not_allowed' | 'not_connected' }
  | { type: 'rev'; session_id: number; rev: number }
  | { type: 'pc'; state: PcState; at: number }
  | { type: 'pong' };

export type PhoneClientMsg = { type: 'hello_phone'; v: number; app_version: string } | { type: 'ping' };

/** What the phone sends through the bridge: its own messages, and the read-only subset of `ClientMsg` (§2.9). */
export type ReadOnlyClientMsg = Extract<
  ClientMsg,
  { type: 'list' | 'load_state' | 'watch_signals' | 'watch_reviews' | 'review_open' | 'review_close' | 'watch_collisions' | 'peek_start' | 'peek_stop' | 'watch_usage' | 'watch_links' | 'watch_plan' | 'unwatch_plan' | 'watch_spy' }
>;
/** Start from phone's: its read, and its two acts (starts.ts). */
export type OutMsg = PhoneClientMsg | ReadOnlyClientMsg | { type: 'start_options' } | StartAct | Act | PushOut;

/** A message from the bridge: the companion's own, start from phone's, or the supervisor's. */
export type InMsg = PhoneServerMsg | StartMsg | ReviewRefused | PushState | ServerMsg;

/**
 * The channel as the views see it: JSON text in and out, and its end. The real one (Task 6) is
 * Noise over the transport; tests and the dev page use `FakeTransport` (fake.ts).
 */
export interface Transport {
  send(text: string): void;
  /** Called with each message's text, in order. */
  onMessage(fn: (text: string) => void): void;
  /** Called once when the channel ends (closed, dropped, or failed to decrypt). */
  onClose(fn: () => void): void;
  close(): void;
}

type Obj = Record<string, unknown>;
const isObj = (v: unknown): v is Obj => typeof v === 'object' && v !== null && !Array.isArray(v);
const isTime = (v: unknown): v is number => Number.isSafeInteger(v) && (v as number) >= 0;
const isPc = (v: unknown): v is PcState => v === 'awake' || v === 'asleep';
const isId = (v: unknown): v is number => Number.isInteger(v) && (v as number) >= 0 && (v as number) <= 0xffff_ffff;

/** The companion's own messages, or null. */
export function parsePhoneMsg(m: Obj): PhoneServerMsg | null {
  switch (m.type) {
    case 'welcome_phone':
      return Number.isInteger(m.v) && (m.v as number) >= 1 && typeof m.pc_name === 'string' &&
        Array.isArray(m.features) && m.features.every((f) => typeof f === 'string') &&
        (m.transport === 'tailscale' || m.transport === 'relay') && isPc(m.pc)
        ? (m as unknown as PhoneServerMsg)
        : null;
    case 'phone_refused':
      return m.reason === 'update_pc' || m.reason === 'reload_app' ? { type: 'phone_refused', reason: m.reason } : null;
    case 'act_refused':
      return typeof m.id === 'string' && (m.reason === 'stale' || m.reason === 'not_allowed' || m.reason === 'not_connected')
        ? { type: 'act_refused', id: m.id, reason: m.reason }
        : null;
    case 'rev':
      return isId(m.session_id) && isTime(m.rev) ? { type: 'rev', session_id: m.session_id, rev: m.rev } : null;
    case 'pc':
      return isPc(m.state) && isTime(m.at) ? (m as unknown as PhoneServerMsg) : null;
    case 'pong':
      return { type: 'pong' };
    default:
      return null;
  }
}

const PHONE_TYPES: readonly unknown[] = ['welcome_phone', 'phone_refused', 'act_refused', 'rev', 'pc', 'pong'];

/** The words for `phone_refused`: the one thing to do. */
export const refusedWords = (reason: 'update_pc' | 'reload_app'): string =>
  reason === 'update_pc' ? 'Update Kaava on the PC: this app is newer.' : 'Reload the app: Kaava on the PC is newer.';

/** One message from the bridge, or null for anything not exactly understood. */
export function parseInMsg(text: string): InMsg | null {
  let m: unknown;
  try {
    m = JSON.parse(text);
  } catch {
    return null;
  }
  if (!isObj(m)) return null;
  if (PHONE_TYPES.includes(m.type)) return parsePhoneMsg(m);
  if (START_TYPES.includes(m.type)) return parseStartMsg(m);
  // Approve's refusal (the bridge role's `seen_to`; the desktop's protocol.ts doesn't read it).
  if (m.type === 'review_refused') return parseReviewRefused(m);
  // Web Push (Task 10): the PC's VAPID key and this phone's subscription (alerts.ts).
  if (m.type === 'phone_push') return parsePushState(m);
  return parseServerMsg(text);
}

/** What the version check says: nothing (the same major), or the one thing to do. */
export function versionWords(theirs: number, ours = PHONE_PROTOCOL): string | null {
  if (theirs === ours) return null;
  return refusedWords(theirs > ours ? 'reload_app' : 'update_pc');
}

export const out = {
  hello: (): PhoneClientMsg => ({ type: 'hello_phone', v: PHONE_PROTOCOL, app_version: APP_VERSION }),
  ping: (): PhoneClientMsg => ({ type: 'ping' }),
  list: (): ReadOnlyClientMsg => ({ type: 'list' }),
  /** The desktop's saved tabs, read-only (§2.5): its chips and projects, so the phone's S02 is the PC's. */
  loadState: (): ReadOnlyClientMsg => ({ type: 'load_state', client: 'desktop' }),
  watchSignals: (): ReadOnlyClientMsg => ({ type: 'watch_signals' }),
  watchReviews: (): ReadOnlyClientMsg => ({ type: 'watch_reviews' }),
  reviewOpen: (session_id: number): ReadOnlyClientMsg => ({ type: 'review_open', session_id }),
  reviewClose: (session_id: number): ReadOnlyClientMsg => ({ type: 'review_close', session_id }),
  watchCollisions: (): ReadOnlyClientMsg => ({ type: 'watch_collisions' }),
  watchUsage: (): ReadOnlyClientMsg => ({ type: 'watch_usage' }),
  /** The Spy: the phone keeps only what a waiting lead waits on (phone approvals' card). */
  watchSpy: (): ReadOnlyClientMsg => ({ type: 'watch_spy' }),
  peekStart: (session_id: number, fps: number): ReadOnlyClientMsg => ({ type: 'peek_start', session_id, fps }),
  peekStop: (session_id: number): ReadOnlyClientMsg => ({ type: 'peek_stop', session_id }),
  /** The Build Map's summary: a project's plan, by the folder a session there works in. */
  watchPlan: (path: string): ReadOnlyClientMsg => ({ type: 'watch_plan', path }),
  unwatchPlan: (path: string): ReadOnlyClientMsg => ({ type: 'unwatch_plan', path }),
};
