// The collision radar's actions on the wire (docs/plans/2026-11-27-collision-radar.md, Tasks 6-7;
// crates/kaava-ipc/src/actions.rs), pure. In a file of its own so the other lanes' protocol
// additions don't collide (as compose.ts and state/collisions.ts).
//
// - `interrupt` (only if `welcome.features` lists FEATURE_INTERRUPT): Esc, one byte, into a
//   session that is settled Working, checked by the supervisor under its lock with the write.
//   Answered by `interrupted`, or `interrupt_refused` with why (nothing was typed).
// - `set_hold` (the same feature): Kaava holds the session's messages (the composer's copies wait,
//   `on_hold`) until it's released. No reply; `SessionInfo.held` carries it. The agent's turn and
//   output, and the user's own keys, are not affected. There is no process suspension.
// - Never automatic (CR6): each is sent from a click only.
import { isReceiptReason, type ReceiptReason } from '../compose';
import type { SessionId } from './status';

export type RadarActionClientMsg =
  | { type: 'interrupt'; session_id: SessionId }
  | { type: 'set_hold'; session_id: SessionId; on: boolean };

export type RadarActionServerMsg =
  | { type: 'interrupted'; session_id: SessionId }
  | { type: 'interrupt_refused'; session_id: SessionId; reason: ReceiptReason };

export const radarActionMsg = {
  interrupt: (session_id: SessionId): RadarActionClientMsg => ({ type: 'interrupt', session_id }),
  setHold: (session_id: SessionId, on: boolean): RadarActionClientMsg => ({ type: 'set_hold', session_id, on }),
};

const isId = (v: unknown): v is number => Number.isInteger(v) && (v as number) >= 0 && (v as number) <= 0xffff_ffff;

/** An `interrupted` or `interrupt_refused`, checked whole (null: not exactly one). */
export function parseRadarActionMsg(m: Record<string, unknown>): RadarActionServerMsg | null {
  switch (m.type) {
    case 'interrupted':
      return isId(m.session_id) ? (m as unknown as RadarActionServerMsg) : null;
    case 'interrupt_refused':
      return isId(m.session_id) && isReceiptReason(m.reason) ? (m as unknown as RadarActionServerMsg) : null;
    default:
      return null;
  }
}

/** Why Interrupt didn't type, in words (the toast's). */
export function refusedWords(name: string, reason: ReceiptReason): string {
  switch (reason) {
    case 'not_working':
      return `${name} isn't working: nothing to interrupt, and Esc at its prompt would clear what's typed there.`;
    case 'needs_you':
      return `${name} is waiting for you: answer it first. Esc there would answer its question.`;
    case 'settling':
      return `${name} is changing state: try again in a moment.`;
    case 'ended':
      return `${name} has ended.`;
    default:
      return `${name} can't take an Esc now: nothing was sent.`;
  }
}

// ---- Q9: Interrupt is confirmed once per session, and the user can turn the question off. ----

/** The localStorage key for "don't ask again" (a per-viewer convenience; nothing else reads it). */
export const INTERRUPT_ASK_KEY = 'kaava.interrupt.noAsk';

/** Whether Interrupt of `session` asks first: not once it was confirmed for it, nor after "don't ask again". */
export function asksFirst(confirmed: ReadonlySet<SessionId>, noAsk: boolean, session: SessionId): boolean {
  return !noAsk && !confirmed.has(session);
}
