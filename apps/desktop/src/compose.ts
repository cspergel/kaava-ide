// The composer's messages (FEATURE_COMPOSE; crates/kaava-ipc/src/compose.rs, the controller plan's
// M1.1): the types, their parser, and the builders. In a file of their own so the other lanes'
// protocol additions don't collide (as repo.ts and spy.ts).
//
// Rules (crates/kaava-supervisor/src/compose.rs):
// - `compose` (only if `welcome.features` lists FEATURE_COMPOSE) types `text` into each session of
//   `to`, exactly: a bracketed paste of it, then Enter. Each recipient is checked first, under its
//   session's lock, and is typed into only when typing is safe; `hold` lets a Working one's copy
//   wait for its turn to end. One `receipt` per recipient at once, and more as each moves on.
// - `cancel_held` and `send_held` ("Send now") act on one recipient's held copy.

export const FEATURE_COMPOSE = 'compose';
/** The supervisor's MAX_COMPOSE_BYTES, MAX_RECIPIENTS and MAX_COMPOSE_ID. */
export const MAX_COMPOSE_BYTES = 64 * 1024;
export const MAX_RECIPIENTS = 64;

export type ReceiptState = 'sent' | 'held' | 'skipped' | 'delivered' | 'started' | 'not_seen' | 'cancelled';
export type ReceiptReason =
  | 'not_claude' | 'ended' | 'no_session' | 'not_linked' | 'starting' | 'no_bracketed_paste' | 'needs_you'
  | 'working' | 'settling' | 'draft' | 'typing' | 'command_to_many' | 'already_holding' | 'watch_only' | 'client_gone'
  // The radar's Hold and Interrupt (FEATURE_INTERRUPT; state/radarActions.ts).
  | 'on_hold' | 'not_working'
  // A new folder's tab at Claude Code's trust dialog: held until the user answers it in the tab
  // (Kaava never does); `cancelled` with it if Claude exits there.
  | 'trust_folder';

const STATES: readonly string[] = ['sent', 'held', 'skipped', 'delivered', 'started', 'not_seen', 'cancelled'];
const REASONS: readonly string[] = [
  'not_claude', 'ended', 'no_session', 'not_linked', 'starting', 'no_bracketed_paste', 'needs_you',
  'working', 'settling', 'draft', 'typing', 'command_to_many', 'already_holding', 'watch_only', 'client_gone',
  'on_hold', 'not_working', 'trust_folder',
];
/** One of the reasons the supervisor gives (a receipt's, an `interrupt_refused`'s). */
export const isReceiptReason = (r: unknown): r is ReceiptReason => typeof r === 'string' && REASONS.includes(r);

export interface ReceiptMsg {
  type: 'receipt';
  id: string;
  session_id: number;
  state: ReceiptState;
  reason?: ReceiptReason;
}

export type ComposeClientMsg =
  | { type: 'compose'; id: string; to: number[]; text: string; hold: boolean }
  | { type: 'cancel_held'; id: string; session_id: number }
  | { type: 'send_held'; id: string; session_id: number };

export const composeMsg = {
  compose: (id: string, to: readonly number[], text: string, hold: boolean): ComposeClientMsg => ({ type: 'compose', id, to: [...to], text, hold }),
  cancelHeld: (id: string, session: number): ComposeClientMsg => ({ type: 'cancel_held', id, session_id: session }),
  sendHeld: (id: string, session: number): ComposeClientMsg => ({ type: 'send_held', id, session_id: session }),
};

const isId = (v: unknown): v is number => typeof v === 'number' && Number.isInteger(v) && v >= 0 && v <= 0xffffffff;

/** A `receipt`, checked field by field (null: not exactly one). */
export function parseReceipt(m: Record<string, unknown>): ReceiptMsg | null {
  return typeof m.id === 'string' && m.id.length > 0 && isId(m.session_id) &&
    typeof m.state === 'string' && STATES.includes(m.state) &&
    (m.reason === undefined || (typeof m.reason === 'string' && REASONS.includes(m.reason)))
    ? (m as unknown as ReceiptMsg)
    : null;
}
