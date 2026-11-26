// Peek on the wire, and what the chrome peeks (the Spy plan, Task 6; DESIGN §6). Main bundle: the
// parser, the hub that turns what the UI shows into `peek_start` / `peek_stop`, and the open state.
// The drawing (ui/PeekScreen.ts) and the popover and grid (ui/Peek.tsx) are a chunk of their own.
//
// - `peek_start { session_id, fps }` (only if `welcome.features` lists FEATURE_PEEK): the
//   supervisor sends `peek` with the session's visible screen at once, then whenever its output
//   moved, at most `fps` a second (1-4), none while it is quiet, until `peek_stop`. At most 4
//   sessions per connection (a Peek and the grid's 3 tiles).
// - A screen is rows of style runs (crates/kaava-ipc/src/peek.rs): `styles` is `[fg, bg, attrs]`
//   (a colour is null for the terminal's own, 0-255 a palette index, or "#rrggbb"), each run
//   `[col, cells, style, text]`. Columns no run covers are blank. A stored timeline frame is sent
//   in the same shape, so ui/PeekScreen.ts draws both.
// - Cost: nothing runs while no preview is open. No timer, no listener, no message: the hover
//   delay is armed by a pointer on a tab and cleared when it leaves, Esc and outside clicks are
//   listened to only while a Peek is open, and the supervisor is asked for nothing while the page
//   is hidden (the window minimized).
import { signal, type ReadonlySignal, type Signal } from '@preact/signals';
import { DELAY_PEEK } from './design/tokens';
import type { SessionId } from './protocol';
import type { Rect } from './state/store';

/** In `welcome.features`: the supervisor understands `peek_start` and `peek_stop`. */
export const FEATURE_PEEK = 'peek';
/** The most sessions one connection may peek at once. */
export const MAX_PEEKS = 4;
/** A Peek's frames a second at most (DESIGN §6), and a grid tile's. */
export const PEEK_FPS = 4;
export const TILE_FPS = 2;
/** How long a pointer rests on a tab before its Peek opens (`delay.peek`). */
export const HOVER_MS = DELAY_PEEK;

export const BOLD = 1;
export const DIM = 2;
export const ITALIC = 4;
export const UNDERLINE = 8;
export const INVERSE = 16;
export const STRIKE = 32;
export const HIDDEN = 64;

/** null: the terminal's own colour; 0-255: a palette index; "#rrggbb". */
export type PeekColour = number | string | null;
export type PeekStyle = [fg: PeekColour, bg: PeekColour, attrs: number];
export type PeekRun = [col: number, cells: number, style: number, text: string];

/** A session's visible screen, as rows of runs. */
export interface PeekScreen {
  cols: number;
  rows: number;
  alt?: boolean;
  /** `[col, row]` while the cursor is shown. */
  cursor?: [number, number];
  styles: PeekStyle[];
  lines: PeekRun[][];
}

export type PeekMsg = { type: 'peek'; session_id: SessionId; screen: PeekScreen };
export type PeekClientMsg = { type: 'peek_start'; session_id: SessionId; fps: number } | { type: 'peek_stop'; session_id: SessionId };

export const peekMsg = {
  start: (session_id: SessionId, fps: number): PeekClientMsg => ({ type: 'peek_start', session_id, fps }),
  stop: (session_id: SessionId): PeekClientMsg => ({ type: 'peek_stop', session_id }),
};

type Obj = Record<string, unknown>;
const isObj = (v: unknown): v is Obj => typeof v === 'object' && v !== null && !Array.isArray(v);
const isInt = (v: unknown, min: number, max: number): v is number => Number.isInteger(v) && (v as number) >= min && (v as number) <= max;
const isColour = (v: unknown): boolean => v === null || isInt(v, 0, 255) || (typeof v === 'string' && /^#[0-9a-f]{6}$/.test(v));
const isStyle = (v: unknown): boolean => Array.isArray(v) && v.length === 3 && isColour(v[0]) && isColour(v[1]) && isInt(v[2], 0, 255);

/**
 * Whether `v` is exactly a screen: a size of 1-1000 by 1-500, as many lines as rows, each line's
 * runs in order inside the row, never overlapping, each naming a style of the table. Exported for
 * the timeline, whose stored frames come in the same shape.
 */
export function isScreen(v: unknown): v is PeekScreen {
  if (!isObj(v) || !isInt(v.cols, 1, 1000) || !isInt(v.rows, 1, 500)) return false;
  const { cols, rows } = v;
  if (v.alt !== undefined && typeof v.alt !== 'boolean') return false;
  if (v.cursor !== undefined && !(Array.isArray(v.cursor) && v.cursor.length === 2 && isInt(v.cursor[0], 0, cols - 1) && isInt(v.cursor[1], 0, rows - 1))) return false;
  if (!Array.isArray(v.styles) || !v.styles.every(isStyle)) return false;
  const styles = v.styles.length;
  if (!Array.isArray(v.lines) || v.lines.length !== rows) return false;
  return v.lines.every((line: unknown) => {
    if (!Array.isArray(line)) return false;
    let end = 0;
    return line.every((r: unknown) => {
      if (!Array.isArray(r) || r.length !== 4 || !isInt(r[0], end, cols - 1) || !isInt(r[1], 1, cols) || !isInt(r[2], 0, styles - 1) || typeof r[3] !== 'string') return false;
      end = r[0] + r[1];
      return end <= cols;
    });
  });
}

/** A `peek` as the supervisor sends one, or null (never half-understood). */
export function parsePeek(m: Obj): PeekMsg | null {
  return isInt(m.session_id, 0, 0xffff_ffff) && isScreen(m.screen) ? (m as unknown as PeekMsg) : null;
}

/**
 * What the UI peeks, as the supervisor is asked for it: each surface that shows a session
 * (`want`) adds itself, and the session is peeked at the fastest any of them asks, while the page
 * is shown and the connection says FEATURE_PEEK. At most MAX_PEEKS sessions: past that, the ones
 * asked for first. Each session's latest screen is a signal of its own (`frameOf`), so a tile
 * draws again only for its own session's frame.
 */
export class PeekHub {
  private wants = new Map<SessionId, Map<number, number>>();
  /** What the supervisor was asked for: session → fps. */
  private asked = new Map<SessionId, number>();
  private frames = new Map<SessionId, Signal<PeekScreen | undefined>>();
  private next = 0;
  private enabled = false;
  private hidden = false;

  constructor(private send: (m: PeekClientMsg) => void) {}

  /** `id` is shown at up to `fps`: until the returned release is called. */
  want(id: SessionId, fps: number): () => void {
    const token = this.next++;
    let mine = this.wants.get(id);
    if (!mine) this.wants.set(id, (mine = new Map()));
    mine.set(token, fps);
    this.sync();
    return () => {
      const m = this.wants.get(id);
      if (!m?.delete(token)) return;
      if (m.size === 0) this.wants.delete(id);
      this.sync();
    };
  }

  /** Session `id`'s latest screen while it is peeked (undefined before the first, and after). */
  frameOf(id: SessionId): ReadonlySignal<PeekScreen | undefined> {
    return this.frame(id);
  }

  private frame(id: SessionId): Signal<PeekScreen | undefined> {
    let s = this.frames.get(id);
    if (!s) this.frames.set(id, (s = signal<PeekScreen | undefined>(undefined)));
    return s;
  }

  /** After each `welcome` (`enabled`: it lists FEATURE_PEEK), or a lost connection (false): what was asked is gone with it. */
  reset(enabled: boolean): void {
    this.asked.clear();
    this.enabled = enabled;
    this.sync();
  }

  /** The page is hidden (the window minimized) or shown again: nothing is peeked while hidden. */
  setHidden(hidden: boolean): void {
    this.hidden = hidden;
    this.sync();
  }

  /** A `peek`: drawn only while its session is asked for (one on its way after a stop is dropped). */
  take(m: PeekMsg): void {
    if (this.asked.has(m.session_id)) this.frame(m.session_id).value = m.screen;
  }

  /** The sessions the supervisor is asked for now, and at what fps (tests). */
  active(): ReadonlyMap<SessionId, number> {
    return this.asked;
  }

  private sync(): void {
    const want = new Map<SessionId, number>();
    if (this.enabled && !this.hidden) {
      for (const [id, m] of this.wants) {
        if (want.size === MAX_PEEKS) break;
        want.set(id, Math.min(PEEK_FPS, Math.max(...m.values())));
      }
    }
    for (const id of [...this.asked.keys()]) {
      if (want.has(id)) continue;
      this.asked.delete(id);
      // A connection lost: nothing to stop. A frame kept would be stale next time.
      if (this.enabled) this.send(peekMsg.stop(id));
      const f = this.frames.get(id);
      if (f) f.value = undefined;
    }
    for (const [id, fps] of want) {
      if (this.asked.get(id) === fps) continue;
      this.asked.set(id, fps);
      this.send(peekMsg.start(id, fps));
    }
  }
}

/** Where a Peek opens from: a tab (below it), a rail card (to its left), a grid tile (above it). */
export type PeekFrom = 'tab' | 'card' | 'tile';

export interface PeekOpen {
  session: SessionId;
  anchor: Rect;
  from: PeekFrom;
  /** Opened by a pointer resting on a tab: it closes when the pointer leaves. */
  hover: boolean;
}

/** The Peek popover's size (DESIGN §6). */
export const PEEK_W = 420;
export const PEEK_H = 264;
const GAP = 6;
const EDGE = 8;

const overlaps = (a: Rect, b: Rect): boolean => a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom;
const clamp = (v: number, lo: number, hi: number): number => Math.max(lo, Math.min(v, hi));

/**
 * Where a Peek of `PEEK_W` x `PEEK_H` goes: below a tab, left of a card, above a tile, kept in the
 * window (`view`). `avoid` is the shown terminal's box while it needs you: a Peek never covers it.
 * Placed over it, the Peek moves beside it (left, then right) at the same height; if neither fits,
 * it does not open (null).
 */
export function peekPlace(anchor: Rect, from: PeekFrom, view: { width: number; height: number }, avoid: Rect | null): { left: number; top: number } | null {
  const fitX = (x: number): number => clamp(x, EDGE, view.width - PEEK_W - EDGE);
  const fitY = (y: number): number => clamp(y, EDGE, view.height - PEEK_H - EDGE);
  const at =
    from === 'tab'
      ? { left: fitX(anchor.left), top: fitY(anchor.bottom + GAP) }
      : from === 'card'
        ? { left: fitX(anchor.left - PEEK_W - GAP), top: fitY(anchor.top) }
        : { left: fitX(anchor.left), top: fitY(anchor.top - PEEK_H - GAP) };
  const box = (p: { left: number; top: number }): Rect => ({ left: p.left, top: p.top, right: p.left + PEEK_W, bottom: p.top + PEEK_H });
  if (!avoid || !overlaps(box(at), avoid)) return at;
  for (const left of [avoid.left - PEEK_W - GAP, avoid.right + GAP]) {
    const p = { left, top: at.top };
    if (left >= EDGE && left + PEEK_W <= view.width - EDGE && !overlaps(box(p), avoid)) return p;
  }
  return null;
}

/**
 * The chrome's Peek: which one is open (one at a time), and whether the current project shows the
 * preview grid. Open, it listens for Esc and for a press outside it (and its trigger); closed, it
 * listens for nothing.
 */
export class PeekUi {
  readonly open: Signal<PeekOpen | null> = signal(null);
  /** The projects whose preview grid is on (remembered once on, `kaava.previews`). */
  readonly gridProjects: Signal<ReadonlySet<string>>;
  private listening = false;

  constructor(
    readonly hub: PeekHub,
    private doc: Document,
    private storage: { read: () => string | null; write: (v: string) => void } = { read: () => null, write: () => {} },
  ) {
    let saved: unknown = null;
    try {
      saved = JSON.parse(storage.read() ?? 'null');
    } catch {
      saved = null;
    }
    this.gridProjects = signal(new Set(Array.isArray(saved) ? saved.filter((p): p is string => typeof p === 'string') : []));
  }

  /** Opens session `id`'s Peek from `anchor` (another one closes); the same one again from a click closes it. */
  show(session: SessionId, anchor: Rect, from: PeekFrom, hover: boolean): void {
    const was = this.open.peek();
    if (!hover && was && was.session === session && was.from === from && !was.hover) {
      this.close();
      return;
    }
    this.open.value = { session, anchor, from, hover };
    if (!this.listening) {
      this.listening = true;
      this.doc.addEventListener('keydown', this.onKey, true);
      this.doc.addEventListener('pointerdown', this.onPress, true);
    }
  }

  close(): void {
    this.open.value = null;
    if (this.listening) {
      this.listening = false;
      this.doc.removeEventListener('keydown', this.onKey, true);
      this.doc.removeEventListener('pointerdown', this.onPress, true);
    }
  }

  /** Whether `project`'s preview grid is on. */
  gridOn(project: string | null): boolean {
    return project !== null && this.gridProjects.value.has(project);
  }

  toggleGrid(project: string): void {
    const next = new Set(this.gridProjects.peek());
    if (!next.delete(project)) next.add(project);
    this.gridProjects.value = next;
    this.storage.write(JSON.stringify([...next]));
  }

  // Esc closes it (the key still reaches the terminal: a Peek takes no keyboard).
  private onKey = (e: KeyboardEvent): void => {
    if (e.key === 'Escape') this.close();
  };

  // A press outside the Peek and anything that opens one closes it.
  private onPress = (e: Event): void => {
    const t = e.target as Element | null;
    if (t?.closest?.('.peek, [data-opens="peek"]')) return;
    this.close();
  };
}

/**
 * A tab's Peek: a pointer resting on it for HOVER_MS opens it, leaving the tab closes it; Space on
 * the focused tab opens it (Enter still shows the tab). None while `skip` says so (the tab shown, a
 * restored tab with no screen). The only timer is the hover's, armed by the pointer entering and
 * cleared by it leaving. Returns the unbind.
 */
export function bindTabPeek(button: HTMLElement, session: SessionId, ui: PeekUi, skip: () => boolean, rect: (el: Element) => Rect): () => void {
  let timer: ReturnType<typeof setTimeout> | null = null;
  const clear = (): void => {
    if (timer !== null) clearTimeout(timer);
    timer = null;
  };
  const enter = (): void => {
    clear();
    if (skip()) return;
    timer = setTimeout(() => {
      timer = null;
      if (!skip()) ui.show(session, rect(button), 'tab', true);
    }, HOVER_MS);
  };
  const leave = (): void => {
    clear();
    const o = ui.open.peek();
    if (o?.hover && o.session === session) ui.close();
  };
  const key = (e: KeyboardEvent): void => {
    if (e.key !== ' ' || e.repeat || skip()) return;
    e.preventDefault();
    ui.show(session, rect(button), 'tab', false);
  };
  // A press on the tab (it is about to be shown) closes its Peek.
  const press = (): void => {
    clear();
    if (ui.open.peek()?.session === session) ui.close();
  };
  button.addEventListener('pointerenter', enter);
  button.addEventListener('pointerleave', leave);
  button.addEventListener('pointerdown', press);
  button.addEventListener('keydown', key);
  return () => {
    press();
    button.removeEventListener('pointerenter', enter);
    button.removeEventListener('pointerleave', leave);
    button.removeEventListener('pointerdown', press);
    button.removeEventListener('keydown', key);
  };
}
