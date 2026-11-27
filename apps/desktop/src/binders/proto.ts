// The project binders' messages (FEATURE_BINDERS; docs/plans/2026-11-27-project-binders.md §4;
// crates/kaava-ipc/src/binders.rs): the types, the parser and the builders. In the `binders`
// chunk: the main bundle's parser does not know them (main.ts hands the chunk every control frame
// protocol.ts refuses), and this checks each whole, so a client never acts on a half-understood
// message. crates/kaava-ipc/fixtures/binders_msgs.json keeps both sides in sync.
//
// - `watch_binders` (once per connection, only if `welcome.features` lists FEATURE_BINDERS): a
//   `binders` (the whole list, at most 64) and a `membership` (every live session's binder) at
//   once, then on each change: `binders` whole, `membership` only the entries that changed.
// - `save_binder` names, adds or removes folders, or makes a project of them: `binder_saved`, or
//   `binder_refused` with why (`taken` names the other binder, `by`: a second `save_binder` with
//   `move: true` takes the folder from it).
// - `set_binder_open`: closing answers `binder_closed` once flushed; reopening answers
//   `binder_state`, the binder's restorable tabs and sessions, as `state` and `sessions` do at a
//   launch, scoped to that binder.
// - `move_tab`: a `membership` entry, `via: tab`. `forget_binder`: `binder_forgotten`, or refused.
// - `watch_worktrees` / `unwatch_worktrees`: `worktrees` at once and on each change.
import type { SessionId, SessionInfo, TabRecord } from '../protocol';

export interface BinderRoot {
  path: string;
  /** A repository's checkout: its common git folder, and whether this is the main checkout. */
  repo?: { common_dir: string; main: boolean };
  /** Its folder is gone: shown Missing, kept in its place. */
  missing?: boolean;
}

export interface BinderRecord {
  id: string;
  /** The user's name for it; none: the primary root's folder name. */
  name?: string;
  explicit: boolean;
  open: boolean;
  /** The sidebar's order (open ones). */
  position?: number;
  /** 1–16, the first the primary. */
  roots: BinderRoot[];
  last_opened_at?: number;
}

export type Via = 'tab' | 'root' | 'worktree' | 'own';

export interface MembershipEntry {
  session_id: SessionId;
  binder_id: string;
  via: Via;
  worktree?: { path: string; branch?: string };
}

/** `unknown`: no binder, or no session, of that id. */
export type BinderRefusal = 'missing' | 'not_a_folder' | 'taken' | 'too_many' | 'empty' | 'live_tab' | 'unknown';

export interface WorktreeInfo {
  path: string;
  branch?: string;
  head: string;
  detached: boolean;
  locked: boolean;
  missing: boolean;
  by_agent?: string;
}

export interface WorktreeRepo {
  root: string;
  common_dir: string;
  worktrees: WorktreeInfo[];
  /** Past the cap (200): counted, not listed. */
  more: number;
  /** Entries that could not be read: counted, never guessed. */
  unreadable: number;
}

export type BindersServerMsg =
  | { type: 'binders'; binders: BinderRecord[] }
  | { type: 'membership'; entries: MembershipEntry[] }
  | { type: 'binder_saved'; id: string }
  | { type: 'binder_refused'; id?: string; reason: BinderRefusal; path?: string; by?: string }
  | { type: 'binder_state'; id: string; tabs: TabRecord[]; sessions: SessionInfo[] }
  | { type: 'binder_closed'; id: string }
  | { type: 'binder_forgotten'; id: string }
  | { type: 'worktrees'; binder_id: string; repos: WorktreeRepo[] };

export type BindersClientMsg =
  | { type: 'watch_binders' }
  | { type: 'save_binder'; id?: string; name?: string; roots: string[]; primary?: string; move?: true }
  | { type: 'set_binder_open'; id: string; open: boolean }
  | { type: 'move_tab'; session_id: SessionId; binder_id: string }
  | { type: 'forget_binder'; id: string }
  | { type: 'watch_worktrees'; binder_id: string }
  | { type: 'unwatch_worktrees'; binder_id: string };

/** The message types the main bundle passes on (protocol.ts's envelope). */
export const BINDERS_TYPES = ['binders', 'membership', 'binder_saved', 'binder_refused', 'binder_state', 'binder_closed', 'binder_forgotten', 'worktrees'] as const;

export const bindersMsg = {
  watch: (): BindersClientMsg => ({ type: 'watch_binders' }),
  /** `id`: the binder to change (none: a new one); `move`: take a folder another binder holds (PB4). */
  save: (b: { id?: string; name?: string; roots: string[]; primary?: string; move?: boolean }): BindersClientMsg => ({
    type: 'save_binder',
    ...(b.id !== undefined ? { id: b.id } : {}),
    ...(b.name !== undefined ? { name: b.name } : {}),
    roots: [...b.roots],
    ...(b.primary !== undefined ? { primary: b.primary } : {}),
    ...(b.move ? { move: true as const } : {}),
  }),
  setOpen: (id: string, open: boolean): BindersClientMsg => ({ type: 'set_binder_open', id, open }),
  moveTab: (session_id: SessionId, binder_id: string): BindersClientMsg => ({ type: 'move_tab', session_id, binder_id }),
  forget: (id: string): BindersClientMsg => ({ type: 'forget_binder', id }),
  watchWorktrees: (binder_id: string): BindersClientMsg => ({ type: 'watch_worktrees', binder_id }),
  unwatchWorktrees: (binder_id: string): BindersClientMsg => ({ type: 'unwatch_worktrees', binder_id }),
};

type Obj = Record<string, unknown>;
const isObj = (v: unknown): v is Obj => typeof v === 'object' && v !== null && !Array.isArray(v);
const isId = (v: unknown): v is number => Number.isInteger(v) && (v as number) >= 0 && (v as number) <= 0xffff_ffff;
const isTime = (v: unknown): v is number => Number.isSafeInteger(v) && (v as number) >= 0;
const isText = (v: unknown): v is string => typeof v === 'string' && v !== '';
const optText = (v: unknown): boolean => v === undefined || typeof v === 'string';
const isBool = (v: unknown): v is boolean => typeof v === 'boolean';
const VIAS: readonly string[] = ['tab', 'root', 'worktree', 'own'];
const REFUSALS: readonly string[] = ['missing', 'not_a_folder', 'taken', 'too_many', 'empty', 'live_tab', 'unknown'];
/** The caps (§2.1): 64 binders, 16 roots each. */
export const MAX_BINDERS = 64;
export const MAX_ROOTS = 16;

const isRoot = (v: unknown): v is BinderRoot =>
  isObj(v) && isText(v.path) && (v.missing === undefined || isBool(v.missing)) &&
  (v.repo === undefined || (isObj(v.repo) && isText(v.repo.common_dir) && isBool(v.repo.main)));

const isBinder = (v: unknown): v is BinderRecord =>
  isObj(v) && isText(v.id) && optText(v.name) && isBool(v.explicit) && isBool(v.open) &&
  (v.position === undefined || isId(v.position)) && (v.last_opened_at === undefined || isTime(v.last_opened_at)) &&
  Array.isArray(v.roots) && v.roots.length >= 1 && v.roots.length <= MAX_ROOTS && v.roots.every(isRoot);

const isEntry = (v: unknown): v is MembershipEntry =>
  isObj(v) && isId(v.session_id) && isText(v.binder_id) && typeof v.via === 'string' && VIAS.includes(v.via) &&
  (v.worktree === undefined || (isObj(v.worktree) && isText(v.worktree.path) && optText(v.worktree.branch)));

const isWorktree = (v: unknown): v is WorktreeInfo =>
  isObj(v) && isText(v.path) && optText(v.branch) && typeof v.head === 'string' && isBool(v.detached) && isBool(v.locked) && isBool(v.missing) && optText(v.by_agent);

const isRepo = (v: unknown): v is WorktreeRepo =>
  isObj(v) && isText(v.root) && isText(v.common_dir) && Array.isArray(v.worktrees) && v.worktrees.every(isWorktree) && isId(v.more) && isId(v.unreadable);

/** A canonical UUID as the supervisor writes one (protocol.ts's rule). */
const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;
const isUuid = (v: unknown): v is string => typeof v === 'string' && UUID.test(v);
const SCREENS: readonly string[] = ['saved', 'none', 'off', 'expired', 'unreadable', 'damaged'];
/**
 * The scoped answer's sessions and tabs, by protocol.ts's own rules (`isSession`, `isTab`; written
 * again here: a value import of protocol.ts from a chunk makes the build split the main bundle).
 */
const isSession = (v: unknown): v is SessionInfo =>
  isObj(v) && isId(v.session_id) && typeof v.title === 'string' && (v.program === 'claude' || v.program === 'shell') && isBool(v.alive) &&
  (v.exit_code === null || isId(v.exit_code)) && optText(v.cwd) && (v.key === undefined || isUuid(v.key)) &&
  (v.restored === undefined || (isObj(v.restored) && (v.restored.saved_at === undefined || isTime(v.restored.saved_at)) && typeof v.restored.screen === 'string' && SCREENS.includes(v.restored.screen) && (v.restored.lost === undefined || isBool(v.restored.lost)))) &&
  (v.save_screen === undefined || isBool(v.save_screen)) && (v.held === undefined || isBool(v.held)) &&
  (v.worktree === undefined || (isObj(v.worktree) && typeof v.worktree.name === 'string' && typeof v.worktree.branch === 'string'));
const isTab = (v: unknown): v is TabRecord => isObj(v) && isId(v.position) && isUuid(v.session_key) && optText(v.project) && optText(v.binder);
const sessionsOk = (v: unknown): boolean => Array.isArray(v) && v.every(isSession);
const tabsOk = (v: unknown): boolean => Array.isArray(v) && v.every(isTab);

/** A binders message checked whole, or null (anything else, or one a field of which does not read). */
export function parseBindersMsg(m: unknown): BindersServerMsg | null {
  if (!isObj(m)) return null;
  const ok = (() => {
    switch (m.type) {
      case 'binders':
        return Array.isArray(m.binders) && m.binders.length <= MAX_BINDERS && m.binders.every(isBinder) && new Set(m.binders.map((b) => (b as BinderRecord).id)).size === m.binders.length;
      case 'membership':
        return Array.isArray(m.entries) && m.entries.every(isEntry);
      case 'binder_saved':
      case 'binder_closed':
      case 'binder_forgotten':
        return isText(m.id);
      case 'binder_refused':
        return (m.id === undefined || isText(m.id)) && typeof m.reason === 'string' && REFUSALS.includes(m.reason) && optText(m.path) && optText(m.by);
      case 'binder_state':
        return isText(m.id) && tabsOk(m.tabs) && sessionsOk(m.sessions);
      case 'worktrees':
        return isText(m.binder_id) && Array.isArray(m.repos) && m.repos.every(isRepo);
      default:
        return false;
    }
  })();
  return ok ? (m as unknown as BindersServerMsg) : null;
}
