// Mirrors crates/kaava-ipc/src/messages.rs and frame.rs. The shared fixtures in
// crates/kaava-ipc/fixtures keep both sides in sync (protocol.test.ts here, tests/*contract.rs there).
//
// Protocol rules a client must follow (crates/kaava-supervisor/src/server.rs):
// - The first message is `hello` with the endpoint token. The reply is `welcome`, or
//   `error` "unauthorized" (UNAUTHORIZED) followed by the server closing the socket.
// - `spawned` replies may arrive in any order and interleaved with other replies (spawns run
//   concurrently): match them by `session.session_id`, never by request order.
// - Drop output frames (and `exited`) for sessions the client has no terminal for or has detached
//   from. `detach` gets no reply, and output already queued for it may still arrive.
// - Every `attached` — the reply to an attach or re-attach, or an unsolicited resync for a session
//   the client is already attached to (it fell more than 8 MiB or 500 ms behind) — means: reset that
//   session's terminal; the next output frame for it is always the replay of its whole scrollback
//   (a header-only frame when the scrollback is empty). For a session that has already exited,
//   `exited` follows the replay.
// - `kill` on a live session ends it and `exited` follows; on an exited session it removes it from
//   the list, with no reply.
// - `focus` (optional) names the session the client shows: the supervisor sends its output first
//   and overruns it last when the client falls behind; a hidden session that keeps flooding after
//   an overrun is resynced once it is shown or has quietened. Send it only if `welcome.features`
//   lists FEATURE_FOCUS (older supervisors answer an unknown message with an `error`), on every
//   tab switch and after every `welcome`. It gets no reply.
// - Any other failure is an `error` whose message is human-readable text, e.g. "no session 3",
//   "already attached to session 3", "session 3 has exited", "session 3 is still starting",
//   "supervisor is stopping", "bad message: …", "spawn failed: …". Only UNAUTHORIZED is meant
//   to be matched on.
export type SessionId = number;
export type Program = 'claude' | 'shell';

export interface SessionInfo {
  session_id: SessionId;
  title: string;
  program: Program;
  alive: boolean;
  exit_code: number | null;
}

export type ClientMsg =
  | { type: 'hello'; token: string }
  | { type: 'spawn'; program: Program; cwd: string | null; cols: number; rows: number }
  | { type: 'list' }
  | { type: 'attach'; session_id: SessionId }
  | { type: 'detach'; session_id: SessionId }
  | { type: 'input'; session_id: SessionId; data: string }
  | { type: 'resize'; session_id: SessionId; cols: number; rows: number }
  | { type: 'kill'; session_id: SessionId }
  | { type: 'shutdown' }
  | { type: 'focus'; session_id: SessionId };

export type ServerMsg =
  | { type: 'welcome'; supervisor_version: string; features?: string[] }
  | { type: 'spawned'; session: SessionInfo }
  | { type: 'sessions'; sessions: SessionInfo[] }
  | { type: 'attached'; session: SessionInfo }
  | { type: 'exited'; session_id: SessionId; exit_code: number | null }
  | { type: 'error'; message: string };

/** The `error` message the server sends to a client whose `hello` is wrong, just before closing. */
export const UNAUTHORIZED = 'unauthorized';

/** In `welcome.features`: the supervisor understands `focus`. */
export const FEATURE_FOCUS = 'focus';

export const msg = {
  hello: (token: string): ClientMsg => ({ type: 'hello', token }),
  spawn: (program: Program, cwd: string | null, cols: number, rows: number): ClientMsg => ({ type: 'spawn', program, cwd, cols, rows }),
  list: (): ClientMsg => ({ type: 'list' }),
  attach: (session_id: SessionId): ClientMsg => ({ type: 'attach', session_id }),
  detach: (session_id: SessionId): ClientMsg => ({ type: 'detach', session_id }),
  input: (session_id: SessionId, data: string): ClientMsg => ({ type: 'input', session_id, data }),
  resize: (session_id: SessionId, cols: number, rows: number): ClientMsg => ({ type: 'resize', session_id, cols, rows }),
  kill: (session_id: SessionId): ClientMsg => ({ type: 'kill', session_id }),
  shutdown: (): ClientMsg => ({ type: 'shutdown' }),
  focus: (session_id: SessionId): ClientMsg => ({ type: 'focus', session_id }),
};

/**
 * The `focus` to send for the tab shown, or null: none is shown, or the supervisor (`features`
 * from its `welcome`; absent from older ones) does not understand it.
 */
export function focusMsg(features: readonly string[] | undefined, shown: SessionId | null): ClientMsg | null {
  return shown !== null && (features ?? []).includes(FEATURE_FOCUS) ? msg.focus(shown) : null;
}

type Obj = Record<string, unknown>;
const isObj = (v: unknown): v is Obj => typeof v === 'object' && v !== null && !Array.isArray(v);
const isId = (v: unknown): v is number => Number.isInteger(v) && (v as number) >= 0 && (v as number) <= 0xffff_ffff;
const isExitCode = (v: unknown): boolean => v === null || isId(v);
const isSession = (v: unknown): v is SessionInfo =>
  isObj(v) && isId(v.session_id) && typeof v.title === 'string' && (v.program === 'claude' || v.program === 'shell') &&
  typeof v.alive === 'boolean' && isExitCode(v.exit_code);

/**
 * Parses a control (text) frame from the supervisor. Returns null for anything that is not a
 * well-formed `ServerMsg`, so a client never acts on a half-understood message. Control messages
 * are rare; this is not on the output hot path.
 */
export function parseServerMsg(text: string): ServerMsg | null {
  let m: unknown;
  try {
    m = JSON.parse(text);
  } catch {
    return null;
  }
  if (!isObj(m)) return null;
  switch (m.type) {
    case 'welcome':
      return typeof m.supervisor_version === 'string' &&
        (m.features === undefined || (Array.isArray(m.features) && m.features.every((f) => typeof f === 'string')))
        ? (m as ServerMsg)
        : null;
    case 'spawned':
    case 'attached':
      return isSession(m.session) ? (m as ServerMsg) : null;
    case 'sessions':
      return Array.isArray(m.sessions) && m.sessions.every(isSession) ? (m as ServerMsg) : null;
    case 'exited':
      return isId(m.session_id) && isExitCode(m.exit_code) ? (m as ServerMsg) : null;
    case 'error':
      return typeof m.message === 'string' ? (m as ServerMsg) : null;
    default:
      return null;
  }
}

/**
 * Binary PTY output frame: `[session_id u32 LE][bytes…]`. The payload is a view into `frame` (no
 * copy, no per-byte work): pass it straight to `Terminal.write`.
 */
export function decodeOutput(frame: ArrayBuffer): { sessionId: SessionId; data: Uint8Array } | null {
  if (frame.byteLength < 4) return null;
  return { sessionId: new DataView(frame).getUint32(0, true), data: new Uint8Array(frame, 4) };
}
