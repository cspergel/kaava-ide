// The timeline strip's model (the review cards plan, Task 8, §2.2), part of the `Timeline` chunk:
// pure, no DOM. What the supervisor sends is checked here (never half-understood: an event of a
// kind it doesn't know is skipped, a frame that is not exactly a screen is "not available"), and
// the strip's cursor, its glyphs and the popover's words are made from it.
//
// - **Events** come oldest first and live; `add` keeps one per (track, ref), in time order.
// - **The cursor** is an index into the events. ←/→ step one event, Home/End go to the ends, a
//   drag picks the event nearest the pointer's time. The popover shows the frame nearest at or
//   before the cursor and the git point nearest at or before it.
// - **Requests** (`AtQueue`): at most one `timeline_at` in flight; a move while one is in flight
//   only remembers the latest place, asked for when the answer comes. Answers are kept (a few
//   dozen), so moving back asks for nothing.
import { isScreen, type PeekScreen } from '../peek';

export type Kind = 'turn_end' | 'needs_you' | 'prompt' | 'frame' | 'exit' | 'commit' | 'status';
const FRAME_KINDS: readonly Kind[] = ['turn_end', 'needs_you', 'prompt', 'frame', 'exit'];
const KINDS: readonly Kind[] = [...FRAME_KINDS, 'commit', 'status'];

export interface TEvent {
  at: number;
  kind: Kind;
  ref: number;
}

export interface GitFile {
  path: string;
  old_path?: string;
  added?: number;
  removed?: number;
}

export interface Dirty {
  changed: number;
  staged: number;
  modified: number;
  untracked: number;
  conflicted: number;
}

export interface GitPoint {
  head?: string;
  branch?: string;
  commits?: number;
  dirty?: Dirty;
  files?: GitFile[];
  more?: number;
}

export interface FrameAt {
  ref: number;
  at: number;
  kind: Kind;
  screen: PeekScreen;
}

export interface GitAt {
  ref: number;
  at: number;
  point: GitPoint;
}

type Obj = Record<string, unknown>;
const isObj = (v: unknown): v is Obj => typeof v === 'object' && v !== null && !Array.isArray(v);
const isU = (v: unknown, max = Number.MAX_SAFE_INTEGER): v is number => Number.isInteger(v) && (v as number) >= 0 && (v as number) <= max;
const optU = (v: unknown): boolean => v === undefined || isU(v, 0xffff_ffff);
const optS = (v: unknown): boolean => v === undefined || typeof v === 'string';

export const isFrameKind = (k: Kind): boolean => FRAME_KINDS.includes(k);

/** An event, or null: a kind this desktop doesn't know (a newer supervisor's) is skipped, not guessed. */
export function parseEvent(v: unknown): TEvent | null {
  if (!isObj(v) || !isU(v.at) || !isU(v.ref) || typeof v.kind !== 'string' || !KINDS.includes(v.kind as Kind)) return null;
  return { at: v.at, kind: v.kind as Kind, ref: v.ref };
}

function isGitFile(v: unknown): v is GitFile {
  return isObj(v) && typeof v.path === 'string' && optS(v.old_path) && optU(v.added) && optU(v.removed);
}

function isDirty(v: unknown): v is Dirty {
  return isObj(v) && ['changed', 'staged', 'modified', 'untracked', 'conflicted'].every((k) => isU(v[k], 0xffff_ffff));
}

export function parseGitPoint(v: unknown): GitPoint | null {
  if (!isObj(v) || !optS(v.head) || !optS(v.branch) || !optU(v.commits) || !optU(v.more)) return null;
  if (v.dirty !== undefined && !isDirty(v.dirty)) return null;
  if (v.files !== undefined && !(Array.isArray(v.files) && v.files.every(isGitFile))) return null;
  return v as GitPoint;
}

/** A `timeline_at`'s frame and point, each null when absent or not exactly what it should be. */
export function parseAt(m: { frame?: unknown; git?: unknown }): { frame: FrameAt | null; git: GitAt | null } {
  const f = m.frame;
  const frame = isObj(f) && isU(f.ref) && isU(f.at) && typeof f.kind === 'string' && FRAME_KINDS.includes(f.kind as Kind) && isScreen(f.screen) ? (f as unknown as FrameAt) : null;
  const g = m.git;
  const point = isObj(g) && isU(g.ref) && isU(g.at) ? parseGitPoint(g.point) : null;
  return { frame, git: point && isObj(g) ? { ref: g.ref as number, at: g.at as number, point } : null };
}

const order = (a: TEvent, b: TEvent): number => a.at - b.at || Number(!isFrameKind(a.kind)) - Number(!isFrameKind(b.kind)) || a.ref - b.ref;
const track = (e: TEvent): string => `${isFrameKind(e.kind) ? 'f' : 'g'}${e.ref}`;

/** The events, in time order, one per (track, ref). */
export class Events {
  readonly list: TEvent[] = [];
  private seen = new Set<string>();

  /** Adds `e`; false when it was there already (a listed event also sent live). */
  add(e: TEvent): boolean {
    const k = track(e);
    if (this.seen.has(k)) return false;
    this.seen.add(k);
    let i = this.list.length;
    while (i > 0 && order(this.list[i - 1], e) > 0) i--;
    this.list.splice(i, 0, e);
    return true;
  }

  /** The nearest event of the frames' track (`frames`) or the git track at or before index `i`. */
  before(i: number, frames: boolean): TEvent | undefined {
    for (let j = Math.min(i, this.list.length - 1); j >= 0; j--) if (isFrameKind(this.list[j].kind) === frames) return this.list[j];
    return undefined;
  }

  /** The index of the event nearest time `at`. */
  nearest(at: number): number {
    let best = 0;
    for (let i = 1; i < this.list.length; i++) if (Math.abs(this.list[i].at - at) < Math.abs(this.list[best].at - at)) best = i;
    return best;
  }
}

/** The cursor after a key: ←/→ one event, Home/End the ends; null for any other key. */
export function stepped(key: string, at: number | null, n: number): number | null {
  if (n === 0) return null;
  const last = n - 1;
  switch (key) {
    case 'ArrowLeft':
      return at === null ? last : Math.max(0, at - 1);
    case 'ArrowRight':
      return at === null ? last : Math.min(last, at + 1);
    case 'Home':
      return 0;
    case 'End':
      return last;
    default:
      return null;
  }
}

/** Which of two events' glyphs a crowded slot of the strip shows (the higher first). */
const RANK: Record<Kind, number> = { needs_you: 6, turn_end: 5, commit: 4, prompt: 3, exit: 2, status: 1, frame: 0 };

export const GLYPH: Record<Kind, string> = { prompt: '●', turn_end: '✓', needs_you: '◎', commit: '◇', exit: '■', status: '·', frame: '|' };
export const WORD: Record<Kind, string> = {
  prompt: 'Prompt sent',
  turn_end: 'Turn ended',
  needs_you: 'Needed you',
  commit: 'Commit',
  exit: 'Session ended',
  status: 'Files changed',
  frame: 'Working',
};

export interface Slot<K extends string = Kind> {
  /** Its place along the strip, 0 to 1. */
  x: number;
  kind: K;
  /** How many events it stands for. */
  n: number;
}

/**
 * The strip's glyphs: the events on real time across the span, at most `slots` of them (the strip
 * is narrow; a slot shows its most telling event, by `rank`), so the strip's size never grows with
 * the session's length. The Build Map's timeline folds its own kinds the same way (M2.6).
 */
export function slots<K extends string = Kind>(list: readonly { at: number; kind: K }[], slots: number, rank: Readonly<Record<K, number>> = RANK as Record<K, number>): Slot<K>[] {
  if (list.length === 0) return [];
  const from = list[0].at, span = Math.max(1, list[list.length - 1].at - from);
  const out = new Map<number, Slot<K>>();
  for (const e of list) {
    const i = list.length === 1 ? 0 : Math.min(slots - 1, Math.floor(((e.at - from) / span) * slots));
    const s = out.get(i);
    if (!s) out.set(i, { x: list.length === 1 ? 0 : (e.at - from) / span, kind: e.kind, n: 1 });
    else {
      s.n++;
      if (rank[e.kind] > rank[s.kind]) s.kind = e.kind;
    }
  }
  return [...out.values()];
}

/** The index of the event a pointer at `x` (0 to 1 along the strip) is nearest. */
export function indexAtX(ev: Events, x: number): number {
  const l = ev.list;
  if (l.length === 0) return -1;
  const from = l[0].at, span = l[l.length - 1].at - from;
  return ev.nearest(from + Math.max(0, Math.min(1, x)) * span);
}

/** The popover's git line: "HEAD a1b2c3d · main · 2 commits since start · 4 files changed". Only what was read. */
export function gitLine(p: GitPoint): string {
  const parts: string[] = [];
  if (p.head) parts.push(`HEAD ${p.head}`);
  if (p.branch) parts.push(p.branch);
  if (p.commits !== undefined) parts.push(`${p.commits} commit${p.commits === 1 ? '' : 's'} since start`);
  if (p.dirty) parts.push(p.dirty.changed === 0 ? 'no uncommitted changes' : `${p.dirty.changed} file${p.dirty.changed === 1 ? '' : 's'} changed`);
  return parts.join(' · ') || 'Nothing read at this point';
}

/** A file's line: its path (a rename as `old → new`) and its counts, or "binary". */
export function fileLine(f: GitFile): string {
  const path = f.old_path ? `${f.old_path} → ${f.path}` : f.path;
  return f.added === undefined && f.removed === undefined ? `${path}  binary` : `${path}  +${f.added ?? 0} −${f.removed ?? 0}`;
}

/** The most answers kept per track. */
export const KEPT = 32;

/**
 * One `timeline_at` in flight at most (V7): `want` asks for what is not kept yet, or remembers it
 * while one is in flight; `answered` takes the answer and asks for the latest place wanted since,
 * if it still needs anything.
 */
export class AtQueue {
  readonly frames = new Map<number, FrameAt | null>();
  readonly gits = new Map<number, GitAt | null>();
  private asking: { frame?: number; git?: number } | null = null;
  private next: [number | undefined, number | undefined] | null = null;
  /** Requests sent (tests). */
  sent = 0;

  constructor(private send: (frame?: number, git?: number) => void) {}

  /** Wants frame `frame` and point `git` shown: true when both are kept already (nothing to ask). */
  want(frame: number | undefined, git: number | undefined): boolean {
    const f = frame !== undefined && !this.frames.has(frame) ? frame : undefined;
    const g = git !== undefined && !this.gits.has(git) ? git : undefined;
    if (f === undefined && g === undefined) {
      this.next = null;
      return true;
    }
    if (this.asking) {
      this.next = [frame, git];
      return false;
    }
    this.asking = { frame: f, git: g };
    this.sent++;
    this.send(f, g);
    return false;
  }

  /** The answer came: kept (a ref asked for and not in it is kept as gone). */
  answered(got: { frame: FrameAt | null; git: GitAt | null }): void {
    const asked = this.asking;
    if (!asked) return; // none in flight (one asked before a reconnect)
    this.asking = null;
    if (asked.frame !== undefined) keep(this.frames, asked.frame, got.frame?.ref === asked.frame ? got.frame : null);
    if (asked.git !== undefined) keep(this.gits, asked.git, got.git?.ref === asked.git ? got.git : null);
    const n = this.next;
    this.next = null;
    if (n) this.want(n[0], n[1]);
  }
}

function keep<T>(m: Map<number, T>, k: number, v: T): void {
  m.delete(k);
  m.set(k, v);
  while (m.size > KEPT) m.delete(m.keys().next().value as number);
}
