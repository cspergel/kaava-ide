// The collision radar on the wire and in words (docs/plans/2026-11-27-collision-radar.md, Task 8),
// pure: no DOM, no timers but the ones given. The supervisor reads which files each session's
// agents edited (from Claude Code's own files, read-only) and sends a `collision` for each pair that
// edited one file since it was last clean; this turns them into the banner's, the tab's, the rail's
// and the queue's words.
//
// - `watch_collisions` (only if `welcome.features` lists FEATURE_COLLISIONS; once per connection):
//   from then on a `collision` for each one, new or changed (all that is known of it), and a
//   `collision_cleared` for each one gone, at most 2 rounds a second. `collision_dismiss` is Not now.
// - Levels (CR1): L1 `both_edited` and CR8's `edited_outside` are a banner and a Needs-you item; L2
//   `changed_under` is a quieter banner, not in the queue; L3 `merge_overlap` is never a banner (the
//   review cards show it); `within_lead` is a line on the lead's card only (CR3).
// - The supervisor sends an L1 and an L2 of one pair as two collisions; here they are one banner,
//   worded by the stronger, and Not now dismisses both.
// - Honest only (X9): each banner says what was seen and what Kaava can't tell; L2 never says who
//   changed the file. Times are clock times, never a ticking duration.
// - Never automatic (CR6): nothing here acts; every action is the user's click.
import type { SessionId } from './status';

/** In `welcome.features`: the supervisor understands `watch_collisions`, `collision_dismiss`, `touched_files`. */
export const FEATURE_COLLISIONS = 'collisions';
/**
 * Not built yet (the radar plan's Tasks 6 and 7; `interrupt` is shared with the controller plan's
 * M3.2): the banner offers Interrupt one and Hold only when `welcome.features` lists
 * FEATURE_INTERRUPT, and Isolate this session only when it lists FEATURE_ISOLATE, and the app has
 * given the matching action (`CollisionActions`). Until then they are not shown at all.
 */
export const FEATURE_INTERRUPT = 'interrupt';
export const FEATURE_ISOLATE = 'isolate';

export type CollisionLevel = 'both_edited' | 'changed_under' | 'merge_overlap' | 'within_lead' | 'edited_outside';
const LEVELS: readonly string[] = ['both_edited', 'changed_under', 'merge_overlap', 'within_lead', 'edited_outside'];
export type ClearReason = 'clean' | 'ended' | 'dismissed' | 'isolated';
const REASONS: readonly string[] = ['clean', 'ended', 'dismissed', 'isolated'];

export interface CollisionBy {
  session_id: SessionId;
  /** The subagent (the Spy's id); absent for the lead. */
  child?: string;
  /** Its last edit of the file; for an L2 suspect (the file's last `by`), when the file changed. */
  at: number;
}

export interface CollisionFile {
  path: string;
  by: CollisionBy[];
}

export interface Collision {
  id: string;
  level: CollisionLevel;
  /** The pair (one for `within_lead` and `edited_outside`), by id. */
  sessions: SessionId[];
  worktree: string;
  other_worktree?: string;
  /** At most 20; `more` counts the rest. */
  files: CollisionFile[];
  more: number;
  since: number;
  /** Every listed file is changed per the last status. */
  dirty: boolean;
}

export interface TouchedFile {
  path: string;
  at: number;
  edits: number;
  dirty?: boolean;
  also_by?: SessionId[];
  also_elsewhere?: SessionId[];
}

export type CollisionServerMsg =
  | ({ type: 'collision' } & Collision)
  | { type: 'collision_cleared'; id: string; reason: ClearReason }
  | { type: 'touched_files'; session_id: SessionId; files: TouchedFile[] };
export type CollisionClientMsg = { type: 'watch_collisions' } | { type: 'collision_dismiss'; id: string } | { type: 'touched_files'; session_id: SessionId };

export const collisionMsg = {
  watch: (): CollisionClientMsg => ({ type: 'watch_collisions' }),
  dismiss: (id: string): CollisionClientMsg => ({ type: 'collision_dismiss', id }),
  touchedFiles: (session_id: SessionId): CollisionClientMsg => ({ type: 'touched_files', session_id }),
};

type Obj = Record<string, unknown>;
const isObj = (v: unknown): v is Obj => typeof v === 'object' && v !== null && !Array.isArray(v);
const isU32 = (v: unknown): v is number => Number.isInteger(v) && (v as number) >= 0 && (v as number) <= 0xffff_ffff;
const isTime = (v: unknown): v is number => Number.isSafeInteger(v) && (v as number) >= 0;
const isIds = (v: unknown): v is SessionId[] => Array.isArray(v) && v.every(isU32);
const isBy = (v: unknown): boolean => isObj(v) && isU32(v.session_id) && (v.child === undefined || typeof v.child === 'string') && isTime(v.at);
const isFile = (v: unknown): boolean => isObj(v) && typeof v.path === 'string' && Array.isArray(v.by) && v.by.every(isBy);
const isTouched = (v: unknown): boolean =>
  isObj(v) && typeof v.path === 'string' && isTime(v.at) && isU32(v.edits) && (v.dirty === undefined || typeof v.dirty === 'boolean') &&
  (v.also_by === undefined || isIds(v.also_by)) && (v.also_elsewhere === undefined || isIds(v.also_elsewhere));

/** A `collision`, `collision_cleared` or `touched_files` as the supervisor sends one, or null (never half-understood). */
export function parseCollisionMsg(m: Obj): CollisionServerMsg | null {
  switch (m.type) {
    case 'collision':
      return typeof m.id === 'string' && typeof m.level === 'string' && LEVELS.includes(m.level) && isIds(m.sessions) && m.sessions.length >= 1 &&
        typeof m.worktree === 'string' && (m.other_worktree === undefined || typeof m.other_worktree === 'string') &&
        Array.isArray(m.files) && m.files.every(isFile) && isU32(m.more) && isTime(m.since) && typeof m.dirty === 'boolean'
        ? (m as CollisionServerMsg)
        : null;
    case 'collision_cleared':
      return typeof m.id === 'string' && typeof m.reason === 'string' && REASONS.includes(m.reason) ? (m as CollisionServerMsg) : null;
    case 'touched_files':
      return isU32(m.session_id) && Array.isArray(m.files) && m.files.every(isTouched) ? (m as CollisionServerMsg) : null;
    default:
      return null;
  }
}

export type Collisions = ReadonlyMap<string, Collision>;
export const NO_COLLISIONS: Collisions = new Map();

/** `book` with `m` applied: the same map when nothing changed (so nothing that reads it renders again). */
export function applyCollision(book: Collisions, m: Extract<CollisionServerMsg, { type: 'collision' | 'collision_cleared' }>): Collisions {
  if (m.type === 'collision_cleared') {
    if (!book.has(m.id)) return book;
    const next = new Map(book);
    next.delete(m.id);
    return next;
  }
  const { type: _type, ...c } = m;
  const old = book.get(c.id);
  if (old && JSON.stringify(old) === JSON.stringify(c)) return book;
  return new Map(book).set(c.id, c);
}

// ---- Pacing (the Spy's A1 lesson: every store write re-lays out what reads it). ----

/** One round of the supervisor's messages (sent back to back) is gathered for this long: one write. */
export const COLLISION_GATHER_MS = 50;
/** And at most one write this often (the supervisor's own pace: 2 rounds a second). */
export const COLLISION_GAP_MS = 500;

export interface Timers {
  now(): number;
  set(fn: () => void, ms: number): unknown;
  clear(handle: unknown): void;
}

/**
 * The radar's messages into `write` (main.ts: the store's `collisions`): a round's messages
 * gathered for COLLISION_GATHER_MS into one write, and at most one write per COLLISION_GAP_MS. No
 * timer is armed until a message comes (X2: nothing while idle), and a round that changed nothing
 * writes nothing.
 */
export function collisionFeed(read: () => Collisions, write: (c: Collisions) => void, timers: Timers): (m: Extract<CollisionServerMsg, { type: 'collision' | 'collision_cleared' }>) => void {
  const pending: Array<Extract<CollisionServerMsg, { type: 'collision' | 'collision_cleared' }>> = [];
  let last = Number.NEGATIVE_INFINITY;
  let timer: unknown;
  const flush = (): void => {
    timer = undefined;
    last = timers.now();
    const before = read();
    let book = before;
    for (const m of pending.splice(0)) book = applyCollision(book, m);
    if (book !== before) write(book);
  };
  return (m) => {
    pending.push(m);
    if (timer !== undefined) return;
    const now = timers.now();
    timer = timers.set(flush, Math.max(COLLISION_GATHER_MS, last + COLLISION_GAP_MS - now));
  };
}

// ---- What each surface shows. ----

/** The levels that are a banner (CR1): L1, L2 and CR8's alert. */
const BANNER: ReadonlySet<CollisionLevel> = new Set(['both_edited', 'changed_under', 'edited_outside']);
/** Which of a pair's collisions words the banner: the strongest evidence first. */
const RANK: Record<CollisionLevel, number> = { both_edited: 0, edited_outside: 1, changed_under: 2, within_lead: 3, merge_overlap: 4 };

/** One session's banner: its strongest pair's collisions, merged. */
export interface Banner {
  /** Every collision merged into it (Not now dismisses them all). */
  ids: string[];
  level: 'both_edited' | 'changed_under' | 'edited_outside';
  /** The session the banner is shown for. */
  me: SessionId;
  /** The other session of the pair (null for `edited_outside`). */
  other: SessionId | null;
  /** The pair's files, L1's first, each once. */
  files: CollisionFile[];
  /** Files beyond `files`. */
  more: number;
  worktree: string;
  dirty: boolean;
  /** An L2 merged into an L1 of the same pair: the file also changed on disk unexplained. */
  alsoChangedUnder: boolean;
  /** Other pairs this session collides in, not shown. */
  others: number;
}

/** The pair's key, as `me` sees it: the other session, or `me` for one-session levels. */
const otherOf = (c: Collision, me: SessionId): SessionId | null => c.sessions.find((s) => s !== me) ?? null;

/** Session `me`'s banner, or null (none of its collisions is a banner's). */
export function bannerFor(book: Collisions, me: SessionId): Banner | null {
  if (book.size === 0) return null;
  const pairs = new Map<string, Collision[]>();
  for (const c of book.values()) {
    if (!BANNER.has(c.level) || !c.sessions.includes(me)) continue;
    const key = c.level === 'edited_outside' ? `self` : `with-${otherOf(c, me)}`;
    const list = pairs.get(key);
    if (list) list.push(c);
    else pairs.set(key, [c]);
  }
  if (pairs.size === 0) return null;
  const groups = [...pairs.values()].map((g) => g.sort((a, b) => RANK[a.level] - RANK[b.level] || a.id.localeCompare(b.id)));
  const latest = (g: Collision[]): number => Math.max(...g.flatMap((c) => c.files.flatMap((f) => f.by.map((b) => b.at))), 0);
  groups.sort((a, b) => RANK[a[0].level] - RANK[b[0].level] || latest(b) - latest(a) || a[0].id.localeCompare(b[0].id));
  const g = groups[0];
  const head = g[0];
  const files: CollisionFile[] = [];
  const seen = new Set<string>();
  for (const c of g) for (const f of c.files) if (!seen.has(f.path.toUpperCase())) {
    seen.add(f.path.toUpperCase());
    files.push(f);
  }
  return {
    ids: g.map((c) => c.id),
    level: head.level as Banner['level'],
    me,
    other: head.level === 'edited_outside' ? null : otherOf(head, me),
    files,
    more: g.reduce((n, c) => n + c.more, 0),
    worktree: head.worktree,
    dirty: g.every((c) => c.dirty),
    alsoChangedUnder: head.level === 'both_edited' && g.some((c) => c.level === 'changed_under'),
    others: groups.length - 1,
  };
}

/** Whether any session has a banner (main.ts loads the banner's chunk only then). */
export const hasBanner = (book: Collisions): boolean => book.size > 0 && [...book.values()].some((c) => BANNER.has(c.level));

/** Whether session `me`'s tab says "Collision" (it has a banner). */
export const collides = (book: Collisions, me: SessionId): boolean => book.size > 0 && [...book.values()].some((c) => BANNER.has(c.level) && c.sessions.includes(me));

/** The last part of a path ("progress.ts"), either separator. */
export const fileName = (path: string): string => path.slice(Math.max(path.lastIndexOf('\\'), path.lastIndexOf('/')) + 1) || path;

/** A rail card's line (DESIGN §7c), or null: the other's chip and the file count, so it never wraps. */
export interface RailLine {
  /** `with`: "Collision with ② · 3 files"; `outside`: CR8; `within`: CR3's note on the lead. */
  kind: 'with' | 'outside' | 'within';
  /** The pair's evidence (`with`: L1, or L2 alone, which is worded more quietly). */
  level: CollisionLevel;
  other: SessionId | null;
  files: number;
  /** The first file's name (CR3's note names it). */
  file: string;
}

/** Session `me`'s rail line: its banner's pair, else CR3's within-lead note. L3 is the review card's. */
export function railLineFor(book: Collisions, me: SessionId): RailLine | null {
  if (book.size === 0) return null;
  const b = bannerFor(book, me);
  if (b) return { kind: b.level === 'edited_outside' ? 'outside' : 'with', level: b.level, other: b.other, files: b.files.length + b.more, file: b.files[0] ? fileName(b.files[0].path) : '' };
  const within = [...book.values()].find((c) => c.level === 'within_lead' && c.sessions[0] === me);
  return within ? { kind: 'within', level: 'within_lead', other: null, files: within.files.length + within.more, file: within.files[0] ? fileName(within.files[0].path) : '' } : null;
}

/** A queue item: one per pair, L1 and CR8 only (L2 is not a Needs-you item, CR1). */
export interface CollisionItem {
  ids: string[];
  level: 'both_edited' | 'edited_outside';
  sessions: SessionId[];
  files: number;
  file: string;
  at: number;
}

/** The attention queue's collisions, the latest first (it lists them before Needs you). */
export function queueItems(book: Collisions): CollisionItem[] {
  if (book.size === 0) return [];
  const byPair = new Map<string, CollisionItem>();
  for (const c of book.values()) {
    if (c.level !== 'both_edited' && c.level !== 'edited_outside') continue;
    const key = `${c.level === 'edited_outside' ? 'o' : 'p'}:${[...c.sessions].sort((a, b) => a - b).join('-')}`;
    const at = Math.max(c.since, ...c.files.flatMap((f) => f.by.map((b) => b.at)));
    const item = byPair.get(key);
    if (item) {
      item.ids.push(c.id);
      item.files += c.files.length + c.more;
      item.at = Math.max(item.at, at);
    } else {
      byPair.set(key, { ids: [c.id], level: c.level, sessions: [...c.sessions].sort((a, b) => a - b), files: c.files.length + c.more, file: c.files[0] ? fileName(c.files[0].path) : '', at });
    }
  }
  return [...byPair.values()].sort((a, b) => b.at - a.at || a.ids[0].localeCompare(b.ids[0]));
}

/** The actions a banner offers (main.ts gives them). Optional ones are hidden until they exist. */
export interface CollisionActions {
  /** Not now: `collision_dismiss` for each id (a new edit of a file warns again). */
  dismiss(ids: readonly string[]): void;
  /** Shows the other session (its tab, or its pane). */
  open(session: SessionId): void;
  /** Splits the two side by side, the second Watch only. */
  showBoth(a: SessionId, b: SessionId): void;
  /**
   * Hook for Task 7 (Isolate): opens the Isolate popover for `session` (`isolate_check`, then
   * `isolate`). Shown only while FEATURE_ISOLATE is in `welcome.features` and this is given.
   */
  isolate?(session: SessionId): void;
  /**
   * Hooks for Task 6 (Interrupt, Hold), on the controller's send primitive: Esc into a Working
   * session (`interrupt`), and `set_hold`. Shown only while FEATURE_INTERRUPT is in
   * `welcome.features` and these are given.
   */
  interrupt?(session: SessionId): void;
  hold?(session: SessionId, on: boolean): void;
}

/** Which of the optional actions the banner shows: each needs its feature and its action. */
export function offered(features: readonly string[], a: CollisionActions): { isolate: boolean; interrupt: boolean; hold: boolean } {
  return {
    isolate: features.includes(FEATURE_ISOLATE) && typeof a.isolate === 'function',
    interrupt: features.includes(FEATURE_INTERRUPT) && typeof a.interrupt === 'function',
    hold: features.includes(FEATURE_INTERRUPT) && typeof a.hold === 'function',
  };
}
