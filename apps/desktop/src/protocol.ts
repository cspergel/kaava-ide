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
// - `persist` (only if `welcome.features` lists FEATURE_PERSIST, which a supervisor lists only while
//   its state database is open): `load_state` asks for the client's saved state, answered by
//   `state` (other replies may come first), and opts the connection in to restored sessions: from
//   then on its `sessions` lists include sessions kept from earlier runs for their tabs, each with
//   `restored` (no process: `alive` false; `restored.lost` when it was still running as the last
//   run ended, so it has no exit code). A connection that never sent it never sees them.
//   `save_window`, `save_layout` and `set_setting` get no reply; a bad one (an unknown setting, a
//   bad value, two tabs at one position, a layout over 64 KiB) is an `error` and changes nothing.
//   A `kill` of a restored session removes it, and every row the supervisor kept of it. `flush`
//   saves every screen that changed since its last save, now; `flushed` says they are written.
//   `set_save_screen` turns one session's saving off (its saved screen is deleted at once) or on;
//   `set_project_save_screens` sets a project's default for new sessions; `clear_saved` deletes one
//   session's saved screen, or (no `session_id`) every saved screen, title, command line and brief
//   and every key, answered by `cleared`. A session with saving off says `save_screen: false`.
//   `reopen` continues a restored shell under its saved screen: `spawned` answers it with the same
//   session id and key (alive again), and its next `attached` brings the old screen, the marker and
//   the new prompt.
// - Sizes (`spawn`, `resize`): a session's terminal is at most 1000 columns by 500 rows. A larger
//   size is clamped to that (the console and the supervisor's terminal state both get the clamped
//   one; nothing tells the client), and one with 0 columns or rows is refused with an `error`
//   "bad size {cols}x{rows}: ..." and changes nothing.
// - Any other failure is an `error` whose message is human-readable text, e.g. "no session 3",
//   "already attached to session 3", "session 3 has exited", "session 3 is still starting",
//   "supervisor is stopping", "bad message: …", "spawn failed: …". Only UNAUTHORIZED is meant
//   to be matched on.
import { parseSpy, type SpyClientMsg, type SpyServerMsg } from './spy';
import { parseRepoMsg, type RepoClientMsg, type RepoMsg } from './repo';
import type { ReviewClientMsg, ReviewServerMsg } from './review';
import { parseCollisionMsg, type CollisionClientMsg, type CollisionServerMsg } from './state/collisions';
import { parsePeek, type PeekClientMsg, type PeekMsg } from './peek';
// The composer (FEATURE_COMPOSE): compose.ts.
import { parseReceipt, type ComposeClientMsg, type ReceiptMsg } from './compose';
// The timeline (FEATURE_TIMELINE): timeline.ts.
import { timelineEnvelope, type TimelineClientMsg, type TimelineKeepsMsg, type TimelineServerMsg } from './timeline';
// The quota forecaster (FEATURE_USAGE): usage.ts.
import { parseUsageMsg, type UsageClientMsg, type UsageServerMsg } from './usage';
// The Build Map (FEATURE_PLAN): plan.ts.
import { parsePlanMsg, type PlanClientMsg, type PlanServerMsg } from './plan';
// The Chief of Staff (FEATURE_COS): state/cos.ts.
import { parseCosMsg, type CosClientMsg, type CosMsg } from './state/cos';
// The radar's actions (FEATURE_INTERRUPT): state/radarActions.ts.
import { parseIsolateMsg, parseRadarActionMsg, type IsolateClientMsg, type IsolateServerMsg, type RadarActionClientMsg, type RadarActionServerMsg } from './state/radarActions';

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
  /** Present only on a session restored from the state database (FEATURE_PERSIST). */
  restored?: Restored;
  /** Sent only as false (FEATURE_PERSIST): this session's screen is never saved. */
  save_screen?: boolean;
  /** An isolated session's worktree (FEATURE_WORKTREE): Claude Code's, on its own branch. */
  worktree?: { name: string; branch: string };
  /** The launch profile it started with (FEATURE_PROFILES): absent, Your environment. */
  profile?: { id: string; name: string };
  /** Sent only as true (FEATURE_INTERRUPT): Kaava holds its messages (the radar's Hold) until released. */
  held?: boolean;
  /** (FEATURE_PHONE_START) Started or resumed from a phone: "Started from phone (device)". */
  started_from?: { device: string; at: number };
  /** A non-Claude agent's id (FEATURE_AGENTS): its `program` is then `shell` (AP14). */
  agent?: string;
}

/** What there is of a restored session's last screen. */
export type SavedScreen = 'saved' | 'none' | 'off' | 'expired' | 'unreadable' | 'damaged';

export interface Restored {
  /** When its screen was last saved (Unix ms); absent if it never was. */
  saved_at?: number;
  screen: SavedScreen;
  /** It was still running when an earlier supervisor run ended: no exit code. */
  lost: boolean;
}

/** What a relaunch brings back (the `restore_mode` setting). */
export type RestoreMode = 'nothing' | 'tabs' | 'tabs_and_screens';

/** A window's last normal rectangle (physical pixels), its monitor's DPI, and whether it was maximized. */
export interface WindowPlacement {
  monitor?: string;
  x: number;
  y: number;
  width: number;
  height: number;
  dpi: number;
  maximized: boolean;
}

/** One tab, in `save_layout` and `state`: its order, its session's key, its project's folder. */
export interface TabRecord {
  position: number;
  session_key: string;
  project?: string;
  /** Its binder (FEATURE_BINDERS, the binders plan PB3 rule 1). */
  binder?: string;
}

/** The reply to `load_state`. */
export interface StateMsg {
  type: 'state';
  restore_mode: RestoreMode;
  retention_days: number;
  window?: WindowPlacement;
  tabs: TabRecord[];
  layout?: unknown;
  settings: Record<string, string>;
}

/**
 * A shell profile's command (FEATURE_SHELL_COMMAND, crates/kaava-ipc/src/shell.rs): the program a
 * shell tab runs instead of PowerShell, and its arguments, each passed as one. Sent only in a shell
 * `spawn`, only to a supervisor whose `welcome` lists the feature, and only from a profile the user
 * clicked.
 */
export interface ShellCommand {
  exe: string;
  args: string[];
}

/** In `welcome.features`: `command` in a shell `spawn`, and `shell_suggestions`. */
export const FEATURE_SHELL_COMMAND = 'shell_command';

export type ClientMsg =
  | { type: 'hello'; token: string }
  | { type: 'spawn'; program: Program; cwd: string | null; cols: number; rows: number; profile?: string; command?: ShellCommand }
  // Agent CLIs beside Claude (FEATURE_AGENTS).
  | { type: 'agents' }
  | { type: 'spawn_agent'; agent: string; cwd: string | null; cols: number; rows: number }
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
  | { type: 'watch_signals' }
  | { type: 'watch_links' }
  | { type: 'resume_check'; session_id: SessionId }
  | { type: 'resume_agent'; session_id: SessionId; mode: ResumeMode; folder?: string; profile?: string; conversation?: string }
  | { type: 'brief'; session_id: SessionId }
  // Kaava's conversation picker (FEATURE_CONVERSATIONS): a folder's conversations; a Resume of one
  // in a project with no tab (a tab's own goes as `resume_agent`'s `conversation`).
  | { type: 'conversations'; cwd: string }
  | { type: 'resume_in'; cwd: string; conversation: string; mode: ResumeMode; cols: number; rows: number }
  | { type: 'load_state'; client: string }
  | { type: 'save_window'; client: string; placement: WindowPlacement }
  | { type: 'save_layout'; client: string; tabs: TabRecord[]; layout: unknown }
  | { type: 'set_setting'; key: string; value: string }
  // The Windows notification (FEATURE_OS_NOTIFY): this build's identifier, and the shortcut it needs.
  | { type: 'os_notify_status'; identifier: string }
  | { type: 'os_notify_shortcut'; identifier: string; create: boolean }
  | { type: 'flush' }
  | { type: 'set_save_screen'; session_id: SessionId; on: boolean }
  | { type: 'set_project_save_screens'; path: string; on: boolean }
  | { type: 'clear_saved'; session_id?: SessionId }
  | { type: 'reopen'; session_id: SessionId }
  | { type: 'spawn_isolated'; cwd: string; name?: string; cols: number; rows: number }
  | { type: 'ignore_worktrees'; path: string; add: boolean }
  /** Once after `welcome`: the features of it this desktop reads (today `cos_changes`; CM-A1). */
  | { type: 'client_features'; features: string[] }
  // The Spy (spy.ts).
  | SpyClientMsg
  // Repo watching (FEATURE_REPO): repo.ts.
  | RepoClientMsg
  // The review cards (FEATURE_REVIEW): review.ts.
  | ReviewClientMsg
  // The collision radar (FEATURE_COLLISIONS): state/collisions.ts.
  | CollisionClientMsg
  // Peek (FEATURE_PEEK): peek.ts.
  | PeekClientMsg
  // The composer (FEATURE_COMPOSE): compose.ts.
  | ComposeClientMsg
  // The timeline (FEATURE_TIMELINE): timeline.ts.
  | TimelineClientMsg
  // The quota forecaster (FEATURE_USAGE): usage.ts.
  | UsageClientMsg
  // The Build Map (FEATURE_PLAN): plan.ts.
  | PlanClientMsg
  // The Chief of Staff (FEATURE_COS): state/cos.ts.
  | CosClientMsg
  // The radar's actions (FEATURE_INTERRUPT): state/radarActions.ts.
  | RadarActionClientMsg
  // The radar's Isolate (FEATURE_ISOLATE): state/radarActions.ts.
  | IsolateClientMsg;

export type ServerMsg =
  | { type: 'welcome'; supervisor_version: string; features?: string[] }
  | { type: 'spawned'; session: SessionInfo }
  | { type: 'agents'; list: Array<{ id: string; installed: boolean; label?: string; kind?: string; found?: string }> }
  | { type: 'sessions'; sessions: SessionInfo[] }
  | { type: 'attached'; session: SessionInfo; kitty_flags?: number; catch_up?: boolean; cols?: number; rows?: number }
  | { type: 'kitty'; session_id: SessionId; flags: number }
  | { type: 'activity'; session_id: SessionId }
  // `killed`: Kaava ended it (a Kill, a close, the supervisor's stop): no failure, whatever its code.
  | { type: 'exited'; session_id: SessionId; exit_code: number | null; killed?: boolean }
  | { type: 'error'; message: string }
  | SignalsMsg
  | StateMsg
  | { type: 'flushed' }
  | { type: 'cleared'; session_id?: SessionId }
  | { type: 'link'; session_id: SessionId; link: AgentLink }
  | { type: 'resume_ready'; session_id: SessionId; folder: string; start_folder: boolean }
  | { type: 'resume_refused'; session_id: SessionId; reason: ResumeRefusal; live_session?: SessionId; folder?: string }
  | { type: 'resumed'; from: SessionId; session: SessionInfo }
  /** (FEATURE_PHONE_START) A tab started (or resumed: `from`) from a phone: the desktop makes its tab. */
  | { type: 'phone_started'; session: SessionInfo; from?: SessionId }
  | { type: 'worktree_ignore'; path: string }
  /** (FEATURE_OS_NOTIFY) The switch and the Start-menu shortcut; `message`: why a change wasn't made. */
  | { type: 'os_notify'; on: boolean; shortcut: OsShortcut; message?: string }
  /** (FEATURE_OS_NOTIFY) A Windows notification was clicked: open that tab. */
  | { type: 'notify_open'; session_id: SessionId }
  | { type: 'brief'; session_id: SessionId; brief: BriefInfo }
  | { type: 'conversations'; cwd: string; conversations: Conversation[] }
  // The Spy (spy.ts).
  | SpyServerMsg
  // Repo watching (FEATURE_REPO): repo.ts.
  | RepoMsg
  // The review cards (FEATURE_REVIEW): review.ts.
  | ReviewServerMsg
  // The collision radar (FEATURE_COLLISIONS): state/collisions.ts.
  | CollisionServerMsg
  // Peek (FEATURE_PEEK): peek.ts.
  | PeekMsg
  // The composer (FEATURE_COMPOSE): compose.ts.
  | ReceiptMsg
  // The timeline (FEATURE_TIMELINE): timeline.ts.
  | TimelineServerMsg
  | TimelineKeepsMsg
  // The quota forecaster (FEATURE_USAGE): usage.ts.
  | UsageServerMsg
  // The Build Map (FEATURE_PLAN): plan.ts.
  | PlanServerMsg
  // The Chief of Staff (FEATURE_COS): state/cos.ts.
  | CosMsg
  // The radar's actions (FEATURE_INTERRUPT): state/radarActions.ts.
  | RadarActionServerMsg
  // The radar's Isolate (FEATURE_ISOLATE): state/radarActions.ts.
  | IsolateServerMsg;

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

/**
 * In `welcome.features`: the supervisor keeps sessions, tabs, layout and window placement in its
 * state database, and understands `load_state`, `save_window`, `save_layout` and `set_setting`.
 */
export const FEATURE_PERSIST = 'persist';
/** `welcome.features`: Claude tabs are linked to their conversations (`watch_links`, `link`). */
export const FEATURE_AGENT_LINK = 'agent_link';
/** `welcome.features`: Kaava's conversation picker (`conversations`, `resume_in`, `resume_agent`'s `conversation`). */
export const FEATURE_CONVERSATIONS = 'conversations';
/**
 * The supervisor shows Windows notifications (the review cards plan, Task 9, "Decided 2026-11-28";
 * crates/kaava-ipc/src/os_notify.rs): the `os_notify` setting, `os_notify_status`,
 * `os_notify_shortcut`; it sends `os_notify` and `notify_open`.
 */
export const FEATURE_OS_NOTIFY = 'os_notify';

/** The Start-menu shortcut that gives Kaava's toasts their AppUserModelID (`os_notify`). */
export interface OsShortcut {
  /** The `.lnk` file, in full. */
  path: string;
  /** The desktop exe it points at. */
  target: string;
  app_id: string;
  exists: boolean;
  /** It points at `target` with `app_id`: Kaava's own, and the only kind Remove removes. */
  ours: boolean;
}
/** One conversation of a project folder (kaava-ipc conversations.rs): its prompt is for the picker only. */
export interface Conversation {
  id: string;
  /** Its first prompt, on one line. */
  prompt: string;
  /** When it was last active (Unix ms). */
  last_at: number;
  branch?: string;
  /** Its transcript's size. */
  bytes: number;
}
/**
 * `welcome.features`: isolated sessions, by Claude Code's own worktrees (`spawn_isolated`,
 * `ignore_worktrees`, `worktree_ignore`, `SessionInfo.worktree`).
 */
export const FEATURE_WORKTREE = 'worktree';

/** A Claude tab's link to its conversation, from Claude's own pid file (Phase 1, Task 10). */
export interface AgentLink {
  state: 'pending' | 'linked' | 'not_linked';
  conversation_id?: string;
  cwd?: string;
}
const LINK_STATES: readonly string[] = ['pending', 'linked', 'not_linked'];
/** Resume (Phase 1, Task 11): the tab's conversation, a fork of it, or Claude's own picker. */
export type ResumeMode = 'resume' | 'fork' | 'choose';
/** The recovery brief (Phase 1, Task 12): every item optional, left out when it can't be found. */
export interface BriefInfo {
  conversation_id?: string;
  saved: boolean;
  last_prompt?: string;
  last_reply?: string;
  in_flight?: string;
  files?: string[];
  files_since?: string;
  lost?: string[];
  compacted?: string;
  unreadable?: number;
  git_base?: string;
  git?: { branch_then?: string; branch_now?: string; log?: string[]; diff_stat?: string[]; status?: string[] };
}
const strings = (v: unknown): boolean => v === undefined || (Array.isArray(v) && v.every((x) => typeof x === 'string'));
const optText = (v: unknown): boolean => v === undefined || typeof v === 'string';
export type ResumeRefusal = 'not_linked' | 'no_transcript' | 'live_here' | 'live_elsewhere' | 'folder_missing' | 'profile_gone';
const REFUSALS: readonly string[] = ['not_linked', 'no_transcript', 'live_here', 'live_elsewhere', 'folder_missing', 'profile_gone'];

export const msg = {
  hello: (token: string): ClientMsg => ({ type: 'hello', token }),
  spawn: (program: Program, cwd: string | null, cols: number, rows: number, profile?: string, command?: ShellCommand): ClientMsg => ({
    type: 'spawn',
    program,
    cwd,
    cols,
    rows,
    ...(profile ? { profile } : {}),
    // A shell profile's program and its arguments, one each (never a string to split): a shell tab's only.
    ...(command && program === 'shell' ? { command: { exe: command.exe, args: [...command.args] } } : {}),
  }),
  spawnAgent: (agent: string, cwd: string | null, cols: number, rows: number): ClientMsg => ({ type: 'spawn_agent', agent, cwd, cols, rows }),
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
  watchLinks: (): ClientMsg => ({ type: 'watch_links' }),
  resumeCheck: (session_id: SessionId): ClientMsg => ({ type: 'resume_check', session_id }),
  brief: (session_id: SessionId): ClientMsg => ({ type: 'brief', session_id }),
  resumeAgent: (session_id: SessionId, mode: ResumeMode, folder?: string): ClientMsg => (folder === undefined ? { type: 'resume_agent', session_id, mode } : { type: 'resume_agent', session_id, mode, folder }),
  /** Kaava's picker (FEATURE_CONVERSATIONS): folder `cwd`'s conversations. */
  conversations: (cwd: string): ClientMsg => ({ type: 'conversations', cwd }),
  /** Resumes the conversation picked on ended tab `session_id` (its checks, then `claude --resume <id>`). */
  resumePicked: (session_id: SessionId, mode: ResumeMode, conversation: string): ClientMsg => ({ type: 'resume_agent', session_id, mode, conversation }),
  /** Resumes the conversation picked in folder `cwd`, which has no tab, in a new one. */
  resumeIn: (cwd: string, conversation: string, mode: ResumeMode, cols: number, rows: number): ClientMsg => ({ type: 'resume_in', cwd, conversation, mode, cols, rows }),
  loadState: (client: string): ClientMsg => ({ type: 'load_state', client }),
  saveWindow: (client: string, placement: WindowPlacement): ClientMsg => ({ type: 'save_window', client, placement }),
  saveLayout: (client: string, tabs: TabRecord[], layout: unknown): ClientMsg => ({ type: 'save_layout', client, tabs, layout }),
  setSetting: (key: string, value: string): ClientMsg => ({ type: 'set_setting', key, value }),
  /** (FEATURE_OS_NOTIFY) The switch and the shortcut for this build (`identifier`, its toasts' id). */
  osNotifyStatus: (identifier: string): ClientMsg => ({ type: 'os_notify_status', identifier }),
  /** (FEATURE_OS_NOTIFY) Makes (`create`) or removes the Start-menu shortcut: only on the user's click. */
  osNotifyShortcut: (identifier: string, create: boolean): ClientMsg => ({ type: 'os_notify_shortcut', identifier, create }),
  flush: (): ClientMsg => ({ type: 'flush' }),
  setSaveScreen: (session_id: SessionId, on: boolean): ClientMsg => ({ type: 'set_save_screen', session_id, on }),
  setProjectSaveScreens: (path: string, on: boolean): ClientMsg => ({ type: 'set_project_save_screens', path, on }),
  clearSaved: (session_id?: SessionId): ClientMsg => (session_id === undefined ? { type: 'clear_saved' } : { type: 'clear_saved', session_id }),
  reopen: (session_id: SessionId): ClientMsg => ({ type: 'reopen', session_id }),
  /** `name`: the user's words for it; none (or empty) leaves it unnamed. */
  spawnIsolated: (cwd: string, name: string, cols: number, rows: number): ClientMsg => ({ type: 'spawn_isolated', cwd, ...(name ? { name } : {}), cols, rows }),
  ignoreWorktrees: (path: string, add: boolean): ClientMsg => ({ type: 'ignore_worktrees', path, add }),
  clientFeatures: (features: string[]): ClientMsg => ({ type: 'client_features', features }),
};

/**
 * The `focus` to send for the tab shown, or null: none is shown, or the supervisor (`features`
 * from its `welcome`; absent from older ones) does not understand it.
 */
export function focusMsg(features: readonly string[] | undefined, shown: SessionId | null): ClientMsg | null {
  return shown !== null && (features ?? []).includes(FEATURE_FOCUS) ? msg.focus(shown) : null;
}

/**
 * The welcome features this desktop reads as well as is offered (CM-A1, `client_features`): with
 * `cos_changes`, the supervisor sends `plan` with the `reopened` and `cancelled` states and the
 * change-request fields (state/cosChangeTypes.ts `FEATURE_COS_CHANGES`); without this message, the
 * older shape, and the Build Map's change marks never show. With `acp` (ui/acp/lazy.ts), `agents`
 * lists the ACP agents too. One message names every word: each replaces the one before.
 */
export const CLIENT_READS = ['cos_changes', 'acp'] as const;

/**
 * The `client_features` to send once after a `welcome` (before the watches it sets up), or null
 * when the supervisor offers none of what this desktop reads (an older one would answer it with an
 * error). The phone never sends it: the bridge refuses it.
 */
export function clientFeaturesMsg(features: readonly string[] | undefined): ClientMsg | null {
  const reads = CLIENT_READS.filter((f) => (features ?? []).includes(f));
  return reads.length ? msg.clientFeatures(reads) : null;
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
const SCREENS: readonly string[] = ['saved', 'none', 'off', 'expired', 'unreadable', 'damaged'];
const RESTORE_MODES: readonly string[] = ['nothing', 'tabs', 'tabs_and_screens'];
const isU32 = isId;
const isI32 = (v: unknown): v is number => Number.isInteger(v) && (v as number) >= -0x8000_0000 && (v as number) <= 0x7fff_ffff;
/** Unix ms: a whole number from 0 up to 2^53 (the largest a double holds exactly). */
const isTime = (v: unknown): v is number => Number.isSafeInteger(v) && (v as number) >= 0;
const isRestored = (v: unknown): boolean =>
  isObj(v) && (v.saved_at === undefined || isTime(v.saved_at)) && typeof v.screen === 'string' && SCREENS.includes(v.screen) &&
  (v.lost === undefined || typeof v.lost === 'boolean');
const isSession = (v: unknown): v is SessionInfo =>
  isObj(v) && isId(v.session_id) && typeof v.title === 'string' && (v.program === 'claude' || v.program === 'shell') &&
  typeof v.alive === 'boolean' && isExitCode(v.exit_code) && (v.cwd === undefined || typeof v.cwd === 'string') &&
  (v.key === undefined || isUuid(v.key)) && (v.restored === undefined || isRestored(v.restored)) &&
  (v.save_screen === undefined || typeof v.save_screen === 'boolean') && (v.held === undefined || typeof v.held === 'boolean') &&
  (v.worktree === undefined || (isObj(v.worktree) && typeof v.worktree.name === 'string' && typeof v.worktree.branch === 'string')) &&
  (v.profile === undefined || (isObj(v.profile) && typeof v.profile.id === 'string' && typeof v.profile.name === 'string')) &&
  (v.started_from === undefined || (isObj(v.started_from) && typeof v.started_from.device === 'string' && isTime(v.started_from.at))) &&
  optText(v.agent);
/** A placement as the supervisor sends one: whole numbers, a size of at least 1. */
export const isPlacement = (v: unknown): v is WindowPlacement =>
  isObj(v) && (v.monitor === undefined || typeof v.monitor === 'string') && isI32(v.x) && isI32(v.y) &&
  isU32(v.width) && (v.width as number) >= 1 && isU32(v.height) && (v.height as number) >= 1 && isU32(v.dpi) && (v.dpi as number) >= 1 &&
  typeof v.maximized === 'boolean';
const isTab = (v: unknown): v is TabRecord =>
  isObj(v) && isU32(v.position) && isUuid(v.session_key) && (v.project === undefined || typeof v.project === 'string');
const isSettings = (v: unknown): boolean => isObj(v) && Object.values(v).every((x) => typeof x === 'string');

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
    case 'agents':
      return Array.isArray(m.list) && m.list.every((a) => isObj(a) && typeof a.id === 'string' && typeof a.installed === 'boolean') ? (m as ServerMsg) : null;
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
      return isId(m.session_id) && isExitCode(m.exit_code) && (m.killed === undefined || typeof m.killed === 'boolean') ? (m as ServerMsg) : null;
    case 'error':
      return typeof m.message === 'string' ? (m as ServerMsg) : null;
    case 'flushed':
      return m as ServerMsg;
    case 'cleared':
      return m.session_id === undefined || isId(m.session_id) ? (m as ServerMsg) : null;
    case 'resume_ready':
      return isId(m.session_id) && typeof m.folder === 'string' && typeof m.start_folder === 'boolean' ? (m as ServerMsg) : null;
    case 'resume_refused':
      return isId(m.session_id) && typeof m.reason === 'string' && REFUSALS.includes(m.reason) && (m.live_session === undefined || isId(m.live_session)) && (m.folder === undefined || typeof m.folder === 'string')
        ? (m as ServerMsg)
        : null;
    case 'resumed':
      return isId(m.from) && isSession(m.session) ? (m as ServerMsg) : null;
    case 'conversations':
      return typeof m.cwd === 'string' && Array.isArray(m.conversations) &&
        m.conversations.every((c) => isObj(c) && isUuid(c.id) && typeof c.prompt === 'string' && isTime(c.last_at) && optText(c.branch) && isTime(c.bytes))
        ? (m as ServerMsg)
        : null;
    case 'phone_started':
      return isSession(m.session) && (m.from === undefined || isId(m.from)) ? (m as ServerMsg) : null;
    case 'worktree_ignore':
      return typeof m.path === 'string' ? (m as ServerMsg) : null;
    case 'os_notify': {
      const s = m.shortcut as Record<string, unknown> | null;
      return typeof m.on === 'boolean' && isObj(s) && typeof s.path === 'string' && typeof s.target === 'string' && typeof s.app_id === 'string' && typeof s.exists === 'boolean' && typeof s.ours === 'boolean' && optText(m.message)
        ? (m as ServerMsg)
        : null;
    }
    case 'notify_open':
      return isId(m.session_id) ? (m as ServerMsg) : null;
    case 'brief': {
      const b = m.brief as Record<string, unknown> | null;
      const g = isObj(b) ? (b.git as Record<string, unknown> | undefined) : undefined;
      return isId(m.session_id) && isObj(b) && typeof b.saved === 'boolean' &&
        ['last_prompt', 'last_reply', 'in_flight', 'files_since', 'compacted', 'conversation_id', 'git_base'].every((k) => optText(b[k])) &&
        strings(b.files) && strings(b.lost) && (b.unreadable === undefined || isU32(b.unreadable)) &&
        (g === undefined || (isObj(g) && optText(g.branch_then) && optText(g.branch_now) && strings(g.log) && strings(g.diff_stat) && strings(g.status)))
        ? (m as ServerMsg)
        : null;
    }
    case 'link': {
      const l = m.link as Record<string, unknown> | null;
      return isId(m.session_id) && isObj(l) && typeof l.state === 'string' && LINK_STATES.includes(l.state) &&
        (l.conversation_id === undefined || isUuid(l.conversation_id)) && (l.cwd === undefined || typeof l.cwd === 'string')
        ? (m as ServerMsg)
        : null;
    }
    // The Spy (spy.ts).
    case 'spy':
    case 'spies':
    case 'spy_detail':
      return parseSpy(m);
    case 'state':
      return typeof m.restore_mode === 'string' && RESTORE_MODES.includes(m.restore_mode) &&
        isU32(m.retention_days) && (m.retention_days as number) >= 1 &&
        (m.window === undefined || isPlacement(m.window)) &&
        Array.isArray(m.tabs) && m.tabs.every(isTab) &&
        isSettings(m.settings)
        ? (m as ServerMsg)
        : null;
    case 'signals':
      return isId(m.session_id) &&
        (m.title === undefined || typeof m.title === 'string') &&
        (m.cursor_hidden === undefined || typeof m.cursor_hidden === 'boolean') &&
        (m.progress === undefined || isProgress(m.progress)) &&
        (m.bell === undefined || typeof m.bell === 'boolean')
        ? (m as ServerMsg)
        : null;
    // Repo watching (FEATURE_REPO): repo.ts.
    case 'repo':
      return parseRepoMsg(m);
    // The review cards (FEATURE_REVIEW): review.ts. The envelope only: the card's chunk checks the
    // review itself (state/review.ts `parseReview`).
    case 'review_mark':
      return isId(m.session_id) && (m.reviewed_at === undefined || isTime(m.reviewed_at)) && (m.unreviewed_since === undefined || isTime(m.unreviewed_since)) ? (m as ServerMsg) : null;
    case 'reviewed':
      return isId(m.session_id) && isTime(m.at) ? (m as ServerMsg) : null;
    case 'review':
      return isId(m.session_id) && isObj(m.review) ? (m as ServerMsg) : null;
    // The collision radar (FEATURE_COLLISIONS): state/collisions.ts.
    case 'collision':
    case 'collision_cleared':
    case 'touched_files':
      return parseCollisionMsg(m);
    // Peek (FEATURE_PEEK): peek.ts.
    case 'peek':
      return parsePeek(m);
    // The composer (FEATURE_COMPOSE): compose.ts.
    case 'receipt':
      return parseReceipt(m);
    // The timeline (FEATURE_TIMELINE): timeline.ts. The envelope only: the chunk checks the rest.
    case 'timeline':
    case 'timeline_event':
    case 'timeline_at':
    case 'timeline_keeps':
      return timelineEnvelope(m) ? (m as ServerMsg) : null;
    // The quota forecaster (FEATURE_USAGE): usage.ts.
    case 'usage':
    case 'statusline_snippet':
      return parseUsageMsg(m);
    // The Build Map (FEATURE_PLAN): plan.ts. The envelope only: the board's chunk checks the plan.
    case 'plan':
    case 'plan_version':
    case 'plan_history':
    case 'plan_task_files':
    case 'plan_survey':
      return parsePlanMsg(m);
    // The Chief of Staff (FEATURE_COS): state/cos.ts. The envelope only: the views' chunks check the rest.
    case 'cos':
      return parseCosMsg(m);
    // The radar's actions (FEATURE_INTERRUPT): state/radarActions.ts.
    case 'interrupted':
    case 'interrupt_refused':
      return parseRadarActionMsg(m);
    // The radar's Isolate (FEATURE_ISOLATE): state/radarActions.ts.
    case 'isolate_plan':
    case 'isolate_refused':
    case 'isolated':
    case 'isolate_pending':
      return parseIsolateMsg(m);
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
