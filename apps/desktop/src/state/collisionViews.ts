// What each collision surface shows, from the radar's book (state/collisions.ts): the banner's
// model, the rail's line, the queue's items, the banner's actions. Pure. Only the radar's lazy
// chunks use it (ui/RadarLines.tsx, ui/Collision.tsx): it costs the main bundle nothing, and runs
// only once something has collided (K7; scripts/k7.mjs).
import { BANNER, FEATURE_INTERRUPT, FEATURE_ISOLATE, type Banner, type Collision, type CollisionActions, type CollisionFile, type CollisionLevel, type Collisions, type RailLine, type CollisionItem } from './collisions';
import type { ReceiptReason } from '../compose';
import type { SessionId } from './status';

/** Which of a pair's collisions words the banner: the strongest evidence first. */
const RANK: Record<CollisionLevel, number> = { both_edited: 0, edited_outside: 1, changed_under: 2, within_lead: 3, merge_overlap: 4 };

/** The pair's key, as `me` sees it: the other session, or `me` for one-session levels. */
const otherOf = (c: Collision, me: SessionId): SessionId | null => c.sessions.find((s) => s !== me) ?? null;

/** Each book's banners so far: a book is never changed (`applyCollision` makes a new one). */
const made = new WeakMap<Collisions, Map<SessionId, Banner | null>>();

/**
 * Session `me`'s banner, or null (none of its collisions is a banner's). Made once per book: the
 * strips look again on every status publish and each rail card on every write (gate A1), and an
 * unchanged book hands back the same object.
 */
export function bannerFor(book: Collisions, me: SessionId): Banner | null {
  if (book.size === 0) return null;
  let mine = made.get(book);
  if (!mine) made.set(book, (mine = new Map()));
  let b = mine.get(me);
  if (b === undefined) mine.set(me, (b = makeBanner(book, me)));
  return b;
}

/**
 * The pair each session's banner showed last, and the file it named first: kept while they still
 * collide at the strongest level, so a banner doesn't hop between equal pairs (or files) with every
 * edit (gate X1: an edit a second in a shared pool changed every banner, rail line and tooltip
 * about twice a second; a banner that keeps its pair is static until something it says changes).
 */
const shown = new Map<SessionId, { key: string; file: string | undefined }>();

function makeBanner(book: Collisions, me: SessionId): Banner | null {
  const pairs = new Map<string, Collision[]>();
  for (const c of book.values()) {
    if (!BANNER.has(c.level) || !c.sessions.includes(me)) continue;
    const key = c.level === 'edited_outside' ? `self` : `with-${otherOf(c, me)}`;
    const list = pairs.get(key);
    if (list) list.push(c);
    else pairs.set(key, [c]);
  }
  if (pairs.size === 0) {
    shown.delete(me);
    return null;
  }
  const last = shown.get(me);
  const groups = [...pairs].map(([key, g]) => ({ key, g: g.sort((a, b) => RANK[a.level] - RANK[b.level] || a.id.localeCompare(b.id)) }));
  const latest = (g: Collision[]): number => Math.max(...g.flatMap((c) => c.files.flatMap((f) => f.by.map((b) => b.at))), 0);
  // The strongest evidence first; of equal ones, the pair shown last, then the latest.
  groups.sort((a, b) => RANK[a.g[0].level] - RANK[b.g[0].level] || Number(b.key === last?.key) - Number(a.key === last?.key) || latest(b.g) - latest(a.g) || a.g[0].id.localeCompare(b.g[0].id));
  const { key, g } = groups[0];
  const head = g[0];
  const files: CollisionFile[] = [];
  const seen = new Set<string>();
  for (const c of g) for (const f of c.files) if (!seen.has(f.path.toUpperCase())) {
    seen.add(f.path.toUpperCase());
    files.push(f);
  }
  // The same pair names the same file first while it is still listed.
  const at = key === last?.key ? files.findIndex((f) => f.path.toUpperCase() === last.file) : -1;
  if (at > 0) files.unshift(...files.splice(at, 1));
  shown.set(me, { key, file: files[0]?.path.toUpperCase() });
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

/** The last part of a path ("progress.ts"), either separator. */
export const fileName = (path: string): string => path.slice(Math.max(path.lastIndexOf('\\'), path.lastIndexOf('/')) + 1) || path;

/** Session `me`'s rail line: its banner's pair, else CR3's within-lead note. L3 is the review card's. */
export function railLineFor(book: Collisions, me: SessionId): RailLine | null {
  if (book.size === 0) return null;
  const b = bannerFor(book, me);
  if (b) return { kind: b.level === 'edited_outside' ? 'outside' : 'with', level: b.level, other: b.other, files: b.files.length + b.more, file: b.files[0] ? fileName(b.files[0].path) : '' };
  const within = [...book.values()].find((c) => c.level === 'within_lead' && c.sessions[0] === me);
  return within ? { kind: 'within', level: 'within_lead', other: null, files: within.files.length + within.more, file: within.files[0] ? fileName(within.files[0].path) : '' } : null;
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

/** Which of the optional actions the banner shows: each needs its feature and its action. */
export function offered(features: readonly string[], a: CollisionActions): { isolate: boolean; interrupt: boolean; hold: boolean } {
  return {
    isolate: features.includes(FEATURE_ISOLATE) && typeof a.isolate === 'function',
    interrupt: features.includes(FEATURE_INTERRUPT) && typeof a.interrupt === 'function',
    hold: features.includes(FEATURE_INTERRUPT) && typeof a.hold === 'function',
  };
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
