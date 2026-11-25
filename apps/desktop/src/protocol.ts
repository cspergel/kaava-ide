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
// - `kitty` (only from a supervisor whose `welcome.features` lists FEATURE_KITTY): the session's
//   kitty keyboard flags changed. It comes in the session's stream exactly where its output changed
//   them (the output frame before it ends with the sequence that did), so apply it in order with
//   the output (after xterm.js has parsed what came before). `attached.kitty_flags` is the flags as
//   of the end of the replay that follows it (absent from older supervisors: 0).
// - Terminal queries in live output (DA1, CPR, DECRQM, kitty's `CSI ? u`, ...) are the client's to
//   answer; queries in a replay or a catch-up never are (the supervisor answered every query that
//   reached no live client, and a client answered the rest when it first received them).
// - `pause` / `resume` (only if `welcome.features` lists FEATURE_PAUSE): `pause` says the client
//   does not show a session (a hidden tab), attaching it first if needed, with no `attached` and
//   no replay. The supervisor decides what a hidden tab gets: while the session's output is light
//   it streams on as if shown (write it, and answer its queries, as usual: an app starting up
//   waits for its answers); while it is heavy (a flood) it is held: no output, `activity` once per
//   pause (new output came) and `exited` when the session ends. Output already on its way when it
//   is held still arrives: write it as usual (its queries are this client's to answer). Once the
//   session is light again the supervisor catches the hidden tab up by itself: an `attached` with
//   `catch_up: true` the client did not ask for, then the frame, then live output; the tab stays
//   hidden (only `pause` and `resume` say what the client asked for). `resume` (the tab is shown)
//   is always answered by `attached` and a frame, atomically: with `catch_up: true`, do not reset,
//   write the frame as is (it brings the terminal from where this connection left it to now: the
//   output it missed, or nothing for a tab that streamed while hidden); a plain `attached` means
//   reset, then the frame rebuilds the terminal (the scrollback, or a snapshot: below). What the frame holds is the
//   supervisor's choice; the client only follows `catch_up`. `resume` attaches a session that is
//   not attached. Neither gets any other reply. Pausing a session that has ended changes nothing
//   (nothing more comes); `exited` may still come more than once, and is shown once.
// - `snapshot` (only from a supervisor whose `welcome.features` lists FEATURE_SNAPSHOT): a plain
//   `attached` with `cols` and `rows` (u16s, both or neither, never with `catch_up`) means the frame
//   after it is a screen snapshot taken at that size. Reset, resize the terminal to `cols` x
//   `rows` (after the reset, before the frame), write the frame, and once it is parsed fit the
//   terminal and send `resize` if the size differs. A plain `attached` without them is followed by
//   the raw scrollback (an older supervisor, or a session whose snapshot failed): as before. A
//   snapshot holds no queries; a frame after `attached` is still never the client's to answer.
// - `watch_signals` (only if `welcome.features` lists FEATURE_SIGNALS; once per connection, a
//   second is ignored): the supervisor then sends `signals` for every session, attached or not,
//   starting with what it last said about each. Each `signals` carries everything known about the
//   session's output as of now, each value settled (held 300 ms): `title` (OSC 0 / 2; absent while
//   none was set), `cursor_hidden` (absent: shown), `progress` (OSC 9;4; absent: none yet) and
//   `bell` (a bell or notification since the previous one; sent only when true). At most 4 a
//   second per session, none while nothing changes. Never sent to a client that did not ask.
// - `SessionInfo.cwd` (optional): the folder the session runs in, as resolved when it started (the
//   spawn's `cwd`, or the user's profile folder for null). Absent from older supervisors; never null.
// - `SessionInfo.key` (optional): the session's stable key, a canonical lowercase UUID that stays
//   the same across supervisor runs, where `session_id` restarts at 1. Absent from older
//   supervisors; never null. A session whose key is anything else is not a session.
// - Sizes (`spawn`, `resize`): a session's terminal is at most 1000 columns by 500 rows. A larger
//   size is clamped to that (the console and the supervisor's terminal state both get the clamped
//   one; nothing tells the client), and one with 0 columns or rows is refused with an `error`
//   "bad size {cols}x{rows}: ..." and changes nothing.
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
  /** The folder it runs in (its project). Absent from an older supervisor; a string when present. */
  cwd?: string;
  /**
   * The session's stable key, the same across supervisor runs (unlike `session_id`): a canonical
   * lowercase UUID. Absent from an older supervisor.
   */
  key?: string;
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
  | { type: 'focus'; session_id: SessionId }
  | { type: 'pause'; session_id: SessionId }
  | { type: 'resume'; session_id: SessionId }
  | { type: 'watch_signals' };

export type ServerMsg =
  | { type: 'welcome'; supervisor_version: string; features?: string[] }
  | { type: 'spawned'; session: SessionInfo }
  | { type: 'sessions'; sessions: SessionInfo[] }
  | { type: 'attached'; session: SessionInfo; kitty_flags?: number; catch_up?: boolean; cols?: number; rows?: number }
  | { type: 'kitty'; session_id: SessionId; flags: number }
  | { type: 'activity'; session_id: SessionId }
  | { type: 'exited'; session_id: SessionId; exit_code: number | null }
  | { type: 'error'; message: string }
  | SignalsMsg;

/** What a session's output says about it (FEATURE_SIGNALS; see the rules above). */
export interface SignalsMsg {
  type: 'signals';
  session_id: SessionId;
  title?: string;
  cursor_hidden?: boolean;
  /** OSC 9;4: state 0 none, 1 normal, 2 error, 3 indeterminate, 4 paused; value 0-100. */
  progress?: { state: number; value: number };
  bell?: boolean;
}

/** The `error` message the server sends to a client whose `hello` is wrong, just before closing. */
export const UNAUTHORIZED = 'unauthorized';

/** In `welcome.features`: the supervisor understands `focus`. */
export const FEATURE_FOCUS = 'focus';

/**
 * In `welcome.features`: the supervisor tracks each session's kitty keyboard flags (`attached`'s
 * `kitty_flags`, `kitty`). Only then may the client answer `CSI ? u` or send kitty-encoded keys:
 * an older supervisor's console host swallows the protocol, so the app would never get them.
 */
export const FEATURE_KITTY = 'kitty';

/**
 * In `welcome.features`: the supervisor understands `pause` and `resume` (and sends `activity` and
 * `attached.catch_up`), so hidden tabs need not receive or parse their sessions' heavy output.
 */
export const FEATURE_PAUSE = 'pause';

/**
 * In `welcome.features`: a plain `attached` with `cols` and `rows` is followed by a screen
 * snapshot taken at that size (the session's screen, history and modes as a VT stream that
 * rebuilds them in a terminal just reset). The client resets, sizes its terminal to it, writes the
 * frame, then fits. Without them, the frame is the raw scrollback, as from an older supervisor.
 */
export const FEATURE_SNAPSHOT = 'snapshot';

/** In `welcome.features`: the supervisor understands `watch_signals` and sends `signals`. */
export const FEATURE_SIGNALS = 'signals';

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
  pause: (session_id: SessionId): ClientMsg => ({ type: 'pause', session_id }),
  resume: (session_id: SessionId): ClientMsg => ({ type: 'resume', session_id }),
  watchSignals: (): ClientMsg => ({ type: 'watch_signals' }),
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
const isU8 = (v: unknown): v is number => Number.isInteger(v) && (v as number) >= 0 && (v as number) <= 0xff;
const isU16 = (v: unknown): v is number => Number.isInteger(v) && (v as number) >= 0 && (v as number) <= 0xffff;
/** `attached`'s snapshot size: both or neither, u16s, and never with `catch_up`. */
const isSnapshotSize = (m: Obj): boolean =>
  (m.cols === undefined && m.rows === undefined) || (isU16(m.cols) && isU16(m.rows) && m.catch_up !== true);
const isProgress = (v: unknown): boolean =>
  isObj(v) && Number.isInteger(v.state) && (v.state as number) >= 0 && (v.state as number) <= 4 && Number.isInteger(v.value) && (v.value as number) >= 0 && (v.value as number) <= 100;
/** A canonical UUID as the supervisor writes one: lowercase hex, hyphenated 8-4-4-4-12. */
const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;
export const isUuid = (v: unknown): v is string => typeof v === 'string' && UUID.test(v);
const isSession = (v: unknown): v is SessionInfo =>
  isObj(v) && isId(v.session_id) && typeof v.title === 'string' && (v.program === 'claude' || v.program === 'shell') &&
  typeof v.alive === 'boolean' && isExitCode(v.exit_code) && (v.cwd === undefined || typeof v.cwd === 'string') &&
  (v.key === undefined || isUuid(v.key));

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
      return isSession(m.session) ? (m as ServerMsg) : null;
    case 'attached':
      return isSession(m.session) &&
        (m.kitty_flags === undefined || isU8(m.kitty_flags)) &&
        (m.catch_up === undefined || typeof m.catch_up === 'boolean') &&
        isSnapshotSize(m)
        ? (m as ServerMsg)
        : null;
    case 'kitty':
      return isId(m.session_id) && isU8(m.flags) ? (m as ServerMsg) : null;
    case 'activity':
      return isId(m.session_id) ? (m as ServerMsg) : null;
    case 'sessions':
      return Array.isArray(m.sessions) && m.sessions.every(isSession) ? (m as ServerMsg) : null;
    case 'exited':
      return isId(m.session_id) && isExitCode(m.exit_code) ? (m as ServerMsg) : null;
    case 'error':
      return typeof m.message === 'string' ? (m as ServerMsg) : null;
    case 'signals':
      return isId(m.session_id) &&
        (m.title === undefined || typeof m.title === 'string') &&
        (m.cursor_hidden === undefined || typeof m.cursor_hidden === 'boolean') &&
        (m.progress === undefined || isProgress(m.progress)) &&
        (m.bell === undefined || typeof m.bell === 'boolean')
        ? (m as ServerMsg)
        : null;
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
