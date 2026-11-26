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

// ---- Isolate (the radar plan, Task 7; CR7), only if `welcome.features` lists FEATURE_ISOLATE ----
// `isolate_check` asks for the plan (`isolate_plan`, or `isolate_refused`); `isolate` (from the
// popover's click only) starts it with the prompt as the user left it. Then the prompt's receipts
// (id `isolate-<plan_id>`), `isolate_pending` while the evidence isn't in, and `isolated` once the
// new tab's link is seen in its worktree. Kaava changes no file and runs no mutating git.

export type IsolateRung = 'enter_worktree' | 'resume_in_worktree' | 'fresh_with_brief';
const RUNGS: readonly string[] = ['enter_worktree', 'resume_in_worktree', 'fresh_with_brief'];
export type IsolateRefusal = 'no_session' | 'not_claude' | 'ended' | 'not_linked' | 'isolated' | 'not_a_repo' | 'network' | 'synced' | 'too_long' | 'no_name' | 'stale' | 'no_rung';
const REFUSALS: readonly string[] = ['no_session', 'not_claude', 'ended', 'not_linked', 'isolated', 'not_a_repo', 'network', 'synced', 'too_long', 'no_name', 'stale', 'no_rung'];
export type IsolatePending = 'starting' | 'not_linked' | 'elsewhere' | 'ended';
const PENDINGS: readonly string[] = ['starting', 'not_linked', 'elsewhere', 'ended'];

export interface IsolateFile {
  path: string;
  also_by?: SessionId[];
}

export interface IsolatePlanMsg {
  type: 'isolate_plan';
  session_id: SessionId;
  plan_id: string;
  rung: IsolateRung;
  name: string;
  branch: string;
  /** The commit it starts from (absent when git can't say). */
  base?: string;
  /** The worktree's folder, as Claude Code will make it. */
  folder: string;
  /** The shared copy: where the session works now. */
  shared: string;
  files: IsolateFile[];
  prompt: string;
}

export type IsolateServerMsg =
  | IsolatePlanMsg
  | { type: 'isolate_refused'; session_id: SessionId; reason: IsolateRefusal; detail?: string }
  | { type: 'isolated'; session_id: SessionId; new_session_id: SessionId; worktree: string; branch: string }
  | { type: 'isolate_pending'; session_id: SessionId; new_session_id?: SessionId; reason: IsolatePending };

export type IsolateClientMsg =
  | { type: 'isolate_check'; session_id: SessionId }
  | { type: 'isolate'; session_id: SessionId; plan_id: string; prompt: string };

export const isolateMsg = {
  check: (session_id: SessionId): IsolateClientMsg => ({ type: 'isolate_check', session_id }),
  isolate: (session_id: SessionId, plan_id: string, prompt: string): IsolateClientMsg => ({ type: 'isolate', session_id, plan_id, prompt }),
};

const isText = (v: unknown): v is string => typeof v === 'string';
const isIsoFile = (v: unknown): boolean =>
  typeof v === 'object' && v !== null && isText((v as IsolateFile).path) && ((v as IsolateFile).also_by === undefined || (Array.isArray((v as IsolateFile).also_by) && (v as IsolateFile).also_by!.every(isId)));

/** An `isolate_plan`, `isolate_refused`, `isolated` or `isolate_pending`, checked whole (null: not exactly one). */
export function parseIsolateMsg(m: Record<string, unknown>): IsolateServerMsg | null {
  const ok = ((): boolean => {
    switch (m.type) {
      case 'isolate_plan':
        return isId(m.session_id) && isText(m.plan_id) && m.plan_id.length > 0 && isText(m.rung) && RUNGS.includes(m.rung) && isText(m.name) && isText(m.branch) &&
          (m.base === undefined || isText(m.base)) && isText(m.folder) && isText(m.shared) && Array.isArray(m.files) && m.files.every(isIsoFile) && isText(m.prompt);
      case 'isolate_refused':
        return isId(m.session_id) && isText(m.reason) && REFUSALS.includes(m.reason) && (m.detail === undefined || isText(m.detail));
      case 'isolated':
        return isId(m.session_id) && isId(m.new_session_id) && isText(m.worktree) && isText(m.branch);
      case 'isolate_pending':
        return isId(m.session_id) && (m.new_session_id === undefined || isId(m.new_session_id)) && isText(m.reason) && PENDINGS.includes(m.reason);
      default:
        return false;
    }
  })();
  return ok ? (m as unknown as IsolateServerMsg) : null;
}
