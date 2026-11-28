// The phone's actions (the phone companion plan, §2.6, CP2, CP7; Task 9), pure: no DOM, no timer.
//
// - **What is offered** (`offered`): only what the bridge's role can do, and only where the PC's
//   own checks could take it. Approve on a review the phone shows; Interrupt on a settled Working
//   Claude tab; Hold or Release on a live Claude tab; a message to one live Claude tab that doesn't
//   need you. A shell is never a recipient. Nothing else acts: no Send now, no Not now, no Kill,
//   no keys.
// - **Each act carries what it was based on** (`act`): Approve the review's `window.to_at` (the
//   supervisor's `seen_to`), every other one the session's state revision the sheet was opened
//   on. The bridge and the supervisor refuse a stale one, and the phone says so in the plan's words.
// - **A message** follows the bridge role's rules before it is even offered (`messageRefusal`):
//   one recipient, held (`hold: true`, never Send now), and no text starting with `/`, `!` or `#`
//   (crates/kaava-ipc/src/bridge.rs `bridge_compose`, held to bridge_msgs.json's cases).
import type { PhoneSession } from './model';

export type SessionId = number;

/** An act's own id (`A-Z a-z 0-9 - _ .`, at most 64: the bridge's MAX_ACT_ID). */
export type ActId = string;

export type ActionMsg =
  | { type: 'review_approve'; session_id: SessionId }
  | { type: 'interrupt'; session_id: SessionId }
  | { type: 'set_hold'; session_id: SessionId; on: boolean }
  | { type: 'compose'; id: string; to: [SessionId]; text: string; hold: true }
  | { type: 'cancel_held'; id: string; session_id: SessionId };

export interface Act {
  type: 'act';
  id: ActId;
  based_on: { kind: 'review' | 'state'; rev: number };
  msg: ActionMsg;
}

/** A message's own id: the act's, marked as the phone's (`phone-a5`). */
export const composeId = (act: ActId): string => `phone-${act}`;

export const acts = {
  approve: (id: ActId, toAt: number, session: SessionId): Act => ({ type: 'act', id, based_on: { kind: 'review', rev: toAt }, msg: { type: 'review_approve', session_id: session } }),
  interrupt: (id: ActId, rev: number, session: SessionId): Act => ({ type: 'act', id, based_on: { kind: 'state', rev }, msg: { type: 'interrupt', session_id: session } }),
  hold: (id: ActId, rev: number, session: SessionId, on: boolean): Act => ({ type: 'act', id, based_on: { kind: 'state', rev }, msg: { type: 'set_hold', session_id: session, on } }),
  /** One recipient, held: the only message the role takes. */
  compose: (id: ActId, rev: number, session: SessionId, text: string): Act => ({ type: 'act', id, based_on: { kind: 'state', rev }, msg: { type: 'compose', id: composeId(id), to: [session], text, hold: true } }),
  cancel: (id: ActId, rev: number, session: SessionId, message: string): Act => ({ type: 'act', id, based_on: { kind: 'state', rev }, msg: { type: 'cancel_held', id: message, session_id: session } }),
};

/** The composer's limit (MAX_COMPOSE_BYTES), in bytes of UTF-8. */
export const MAX_MESSAGE_BYTES = 64 * 1024;

/** Why a message can't go from the phone (the role's rules), in words; null: it can. */
export function messageRefusal(text: string): string | null {
  if (text.trim() === '') return 'Type a message first.';
  if (/^\s*[/!#]/.test(text)) return 'Commands (a message starting with /, ! or #) are typed on the PC only.';
  if (new TextEncoder().encode(text).length > MAX_MESSAGE_BYTES) return 'Too long for one message (64 KB at most).';
  // A control character (an ESC would end the paste early): the composer refuses the whole text.
  if (/[\u0000-\u0008\u000b-\u001f\u007f]/.test(text)) return 'It holds a control character: type it again as plain text.';
  return null;
}

/** What the phone offers on session `s` (nothing: none of it). */
export interface Offered {
  interrupt: boolean;
  /** Hold (`on`) or Release (`off`), or neither. */
  hold: 'on' | 'off' | null;
  /** A message: offered, or offered but not now (why, in words), or not at all (a shell, ended). */
  message: { ok: true } | { ok: false; why: string } | null;
}

/** The actions the PC's features allow on `s`, where its checks could take them. */
export function offered(s: PhoneSession, features: readonly string[]): Offered {
  const claude = s.program === 'claude' && s.alive;
  const role = features.includes('bridge_role');
  const radar = role && features.includes('interrupt') && claude;
  let message: Offered['message'] = null;
  if (role && features.includes('compose') && claude) {
    message = s.state === 'needsYou' ? { ok: false, why: `${s.tab} needs you: answer it in Claude first (Open in Claude, or on the PC).` } : { ok: true };
  }
  return { interrupt: radar && s.state === 'working', hold: radar ? (s.held ? 'off' : 'on') : null, message };
}

/** What a message to `s` will do, in the sheet's words. */
export function messageWhen(s: PhoneSession): string {
  if (s.held) return `${s.tab} is held: Kaava will keep it until you Release ${s.tab} (on the PC or here).`;
  if (s.state === 'working') return `${s.tab} is working: Kaava will type it when its turn ends.`;
  return `${s.tab} is at its prompt: Kaava will type it now, if nothing is typed there.`;
}

// ---- The replies ----

export type ReviewRefusal = 'stale' | 'unknown';
export interface ReviewRefused {
  type: 'review_refused';
  session_id: SessionId;
  reason: ReviewRefusal;
}

const isId = (v: unknown): v is number => Number.isInteger(v) && (v as number) >= 0 && (v as number) <= 0xffff_ffff;

/** `review_refused`, checked whole (the desktop's protocol.ts doesn't read it), or null. */
export function parseReviewRefused(m: Record<string, unknown>): ReviewRefused | null {
  return m.type === 'review_refused' && isId(m.session_id) && (m.reason === 'stale' || m.reason === 'unknown') && Object.keys(m).length === 3
    ? { type: 'review_refused', session_id: m.session_id, reason: m.reason }
    : null;
}

/** The plan's words for an Approve the PC refused. */
export function approveRefusedWords(tab: string, reason: ReviewRefusal): string {
  return reason === 'stale' ? `${tab} did more since you looked: open its review again.` : `The PC no longer has the review you saw: open it again.`;
}

/** An act the bridge didn't pass on, in words (`tab`: the session it was for). */
export function actRefusedWords(tab: string, reason: 'stale' | 'not_allowed' | 'not_connected'): string {
  switch (reason) {
    case 'stale':
      return `${tab} changed since you looked: check it before trying again.`;
    case 'not_connected':
      return 'Not sent: the bridge has no connection to Kaava on the PC.';
    case 'not_allowed':
      return 'Not allowed from the phone.';
  }
}

/** The channel dropped with the act in flight: the PC may or may not have it. Said, never retried. */
export const notSentWords = (tab: string): string => `Not sent: the PC didn't answer. Check ${tab} before trying again.`;

/** How long a sheet waits for the PC's answer, ms (then `noAnswerWords`; never retried). */
export const ANSWER_MS = 10_000;
export const noAnswerWords = (tab: string): string => `No answer from the PC in 10 seconds. Check ${tab} before trying again.`;
