// Start from phone, the phone's side (the phone companion plan, "Decided 2026-11-27: start from
// phone"): the PC's messages for it, checked whole, and the two acts. Pure: no DOM, no timer.
//
// - `start_options { on, binders, profiles, resumable }`: what the PC lets this phone start now
//   (off: nothing, and no button shows). Each one received is counted: an act is based on the count
//   (`based_on: { kind: options, rev }`), so a sheet shown before the PC's last list is refused stale.
// - `start_refused { reason, session_id?, retry_at?, resume? }`; `phone_started { session, from? }`
//   is the supervisor's own (parsed by the desktop's protocol.ts).
// - `remote_link { session_id, url }`: the session's own Remote Control link, only of the strict
//   shape (https, host claude.ai, a path under /code/), the PC's own check ported.
//
// The acts carry ids from those lists and one switch: never a folder, a command, an argument or an
// environment value (the PC builds the command; the bridge refuses anything else).

export interface StartBinder {
  id: string;
  name: string;
  folder: string;
  isolate?: boolean;
}
export interface StartProfile {
  id: string;
  name: string;
}
export interface StartResumable {
  session_id: number;
  conversation_id: string;
  folder: string;
}
export interface StartOptions {
  type: 'start_options';
  on: boolean;
  binders: StartBinder[];
  profiles: StartProfile[];
  resumable: StartResumable[];
}
export type StartReason = 'off' | 'not_allowed' | 'unknown_binder' | 'unknown_profile' | 'folder_missing' | 'not_isolated' | 'rate_limited' | 'not_resumable' | 'failed';
export interface StartRefused {
  type: 'start_refused';
  reason: StartReason;
  session_id?: number;
  retry_at?: number;
  resume?: string;
}
export interface RemoteLink {
  type: 'remote_link';
  session_id: number;
  url: string;
}
export type StartMsg = StartOptions | StartRefused | RemoteLink;

/** "Your environment": a start with nothing added (the supervisor's YOUR_ENVIRONMENT). */
export const YOUR_ENVIRONMENT = 'default';

type Obj = Record<string, unknown>;
const isObj = (v: unknown): v is Obj => typeof v === 'object' && v !== null && !Array.isArray(v);
const isId = (v: unknown): v is number => Number.isInteger(v) && (v as number) >= 0 && (v as number) <= 0xffff_ffff;
const isTime = (v: unknown): v is number => Number.isSafeInteger(v) && (v as number) >= 0;
const str = (v: unknown): v is string => typeof v === 'string';
const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;
const REASONS: readonly string[] = ['off', 'not_allowed', 'unknown_binder', 'unknown_profile', 'folder_missing', 'not_isolated', 'rate_limited', 'not_resumable', 'failed'];

const isBinder = (b: unknown): b is StartBinder => isObj(b) && str(b.id) && str(b.name) && str(b.folder) && (b.isolate === undefined || typeof b.isolate === 'boolean');
const isProfile = (p: unknown): p is StartProfile => isObj(p) && str(p.id) && str(p.name);
const isResumable = (r: unknown): r is StartResumable => isObj(r) && isId(r.session_id) && str(r.conversation_id) && UUID.test(r.conversation_id) && str(r.folder);

/** The types this module reads. */
export const START_TYPES: readonly unknown[] = ['start_options', 'start_refused', 'remote_link'];

/** One of this module's messages, checked whole, or null. */
export function parseStartMsg(m: Obj): StartMsg | null {
  switch (m.type) {
    case 'start_options':
      return typeof m.on === 'boolean' && Array.isArray(m.binders) && m.binders.every(isBinder) && Array.isArray(m.profiles) && m.profiles.every(isProfile) && Array.isArray(m.resumable) && m.resumable.every(isResumable)
        ? (m as unknown as StartOptions)
        : null;
    case 'start_refused':
      return str(m.reason) && REASONS.includes(m.reason) && (m.session_id === undefined || isId(m.session_id)) && (m.retry_at === undefined || isTime(m.retry_at)) && (m.resume === undefined || str(m.resume))
        ? (m as unknown as StartRefused)
        : null;
    case 'remote_link':
      return isId(m.session_id) && str(m.url) && remoteLinkOk(m.url) ? { type: 'remote_link', session_id: m.session_id, url: m.url } : null;
    default:
      return null;
  }
}

/**
 * Remote Control's link shape, strictly (crates/kaava-ipc/src/bridge.rs `remote_link_matches`,
 * held to its fixture cases): `https`, the host exactly `claude.ai` (no port, no user), a path under
 * `/code/` with something after it, no `..`, visible ASCII, at most 2048 bytes.
 */
export function remoteLinkOk(url: string): boolean {
  if (url.length > 2048 || !/^[\x21-\x7e]+$/.test(url)) return false;
  const at = url.indexOf('://');
  if (at < 0 || url.slice(0, at).toLowerCase() !== 'https') return false;
  const rest = url.slice(at + 3);
  const end = rest.search(/[/?#]/);
  const host = end < 0 ? rest : rest.slice(0, end);
  if (host.toLowerCase() !== 'claude.ai') return false;
  const path = end < 0 ? '' : rest.slice(end);
  if (!path.startsWith('/code/')) return false;
  const tail = path.slice(6);
  return tail.length > 0 && !/^[/?#]/.test(tail) && !path.includes('/../') && !path.endsWith('/..');
}

/** An act's id: `A-Z a-z 0-9 - _ .`, at most 64 (the bridge's MAX_ACT_ID). */
export type ActId = string;

export type StartAct = {
  type: 'act';
  id: ActId;
  based_on: { kind: 'options' | 'state'; rev: number };
  msg: { type: 'start_session'; binder_id: string; profile_id?: string; isolated?: true } | { type: 'resume_session'; session_id: number };
};

export const starts = {
  /** A read (bridge_allow.json): what the PC lets this phone start. */
  options: (): { type: 'start_options' } => ({ type: 'start_options' }),
  /** A read: the Remote Control links, for Open in Claude. */
  watchLinks: (): { type: 'watch_links' } => ({ type: 'watch_links' }),
  /** A new session in binder `binder` (`profile`: an id from the list, or absent: the project's default). */
  start: (id: ActId, rev: number, binder: string, profile: string | null, isolated: boolean): StartAct => ({
    type: 'act', id, based_on: { kind: 'options', rev },
    msg: { type: 'start_session', binder_id: binder, ...(profile === null ? {} : { profile_id: profile }), ...(isolated ? { isolated: true as const } : {}) },
  }),
  /** Resume of ended session `session`, on its state `rev`. */
  resume: (id: ActId, rev: number, session: number): StartAct => ({ type: 'act', id, based_on: { kind: 'state', rev }, msg: { type: 'resume_session', session_id: session } }),
};

/** What will run, in the confirm sheet's words: exactly the command the PC builds. */
export function command(kind: 'start' | 'resume', opts: { isolated?: boolean; conversation?: string }): string {
  if (kind === 'resume') return `claude --resume ${opts.conversation ?? ''}`;
  return opts.isolated ? 'claude --worktree kaava-s<NN>' : 'claude';
}

const at = (clock: (t: number) => string, t: number | undefined): string => (t === undefined ? 'later' : `at ${clock(t)}`);

/** A refusal in words: what happened, and what to do. */
export function refusedWords(m: StartRefused | { type: 'act_refused'; reason: 'stale' | 'not_allowed' | 'not_connected' }, clock: (t: number) => string): string {
  if (m.type === 'act_refused') {
    if (m.reason === 'stale') return 'The PC’s list changed since you looked: check it and try again.';
    if (m.reason === 'not_connected') return 'Not sent: the bridge has no connection to Kaava on the PC.';
    return 'Not allowed from the phone.';
  }
  switch (m.reason) {
    case 'off':
      return 'Starting sessions from the phone is off on the PC (Customize, Phone).';
    case 'not_allowed':
      return 'Not allowed from this phone.';
    case 'unknown_binder':
      return 'That project is no longer on the PC.';
    case 'unknown_profile':
      return 'That launch profile is no longer on the PC.';
    case 'folder_missing':
      return 'The project’s folder is gone on the PC.';
    case 'not_isolated':
      return 'This project can’t have an isolated session (it needs a git repository on a local disk).';
    case 'rate_limited':
      return `Three starts in 10 minutes from this phone: the next one ${at(clock, m.retry_at)}.`;
    case 'not_resumable':
      return m.resume === 'live_here' || m.resume === 'live_elsewhere' ? 'It is running again on the PC: nothing to resume.' : 'It can’t be resumed now: check it on the PC.';
    case 'failed':
      return 'The PC tried and Claude didn’t start: check it on the PC.';
  }
}
