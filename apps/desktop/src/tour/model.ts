// The first-run tour's model (docs/plans/2026-11-26-first-run-orientation.md, Task O1): pure, no
// DOM. Five stops, each a small callout beside the thing it names (never a modal, never a scrim),
// found by its `data-tour` attribute at each stop, so a stop whose target moved is still found and
// one whose target is gone (the rail in Focus) is skipped. This is not a beginner mode: the tour
// only points at what is already there.
//
// It lives in the tour's own chunk (src/tour/Tour.tsx imports it): nothing of it is loaded once
// the tour has been dismissed.

import type { SessionId } from '../state/status';
import type { Store } from '../state/store';

/** A session shown on screen (the tab shown, or a pane of the split) that needs you, if any. */
export function needsYouShown(store: Store): SessionId | null {
  const shown = store.split.value?.panes.map((p) => p.session) ?? [store.shown.value];
  return shown.find((id) => id !== null && store.status.value.sessions.get(id)?.state === 'needsYou') ?? null;
}

export type StopId = 'projects' | 'tabs' | 'status' | 'agents' | 'customize';
export type Side = 'below' | 'right' | 'left' | 'above';

export interface Stop {
  id: StopId;
  /** The target's `data-tour` selector. */
  target: string;
  title: string;
  /** One or two lines; '' for a stop whose body is drawn (the status pill's three words). */
  text: string;
  /** Where the callout may go beside its target, in order of preference. */
  sides: readonly Side[];
  /**
   * Stop 1 with no project yet: it points at + and Browse… instead, and waits for a first project
   * (Skip stays), so the rest of the tour fits the user's own project.
   */
  wait?: { target: string; title: string; text: string };
}

export const STOPS: readonly Stop[] = [
  {
    id: 'projects',
    target: '[data-tour="projects"]',
    title: 'Projects',
    text: 'Each folder is a project. Its colour and word say whether it needs you.',
    sides: ['right', 'below'],
    wait: {
      target: '[data-tour="add"]',
      title: 'Add your first project',
      text: 'Each folder is a project. Its colour and word say whether it needs you. Press + and type a folder, or use Browse…',
    },
  },
  {
    id: 'tabs',
    target: '[data-tour="tabs"]',
    title: 'Tabs and panes',
    text: 'Each terminal is a tab. Drag a tab onto the stage to show it in a pane; Alt+1…4 picks a pane.',
    sides: ['below', 'right', 'above'],
  },
  { id: 'status', target: '[data-tour="status"]', title: 'The status pill', text: '', sides: ['below', 'left'] },
  {
    id: 'agents',
    target: '[data-tour="agents"]',
    title: 'The Agents rail',
    text: 'The numbered chips tie each terminal to its card and its agents.',
    sides: ['left', 'below'],
  },
  {
    id: 'customize',
    target: '[data-tour="customize"]',
    title: 'Customize',
    text: 'Theme, layout and terminal colours are here, and so is this tour.',
    sides: ['below', 'left'],
  },
];

/** What a stop shows: its own target and words, or (stop 1 with no project) the waiting ones. */
export const shown = (stop: Stop, hasProject: boolean): { target: string; title: string; text: string; waiting: boolean } =>
  stop.wait && !hasProject ? { ...stop.wait, waiting: true } : { ...stop, waiting: false };

/** Where the tour is: a stop (an index into STOPS), paused, or over. */
export interface TourState {
  at: number;
  paused: boolean;
  done: boolean;
}

/** Whether stop `i`'s target is on the page now (present, with a size). */
export type Has = (i: number) => boolean;

/** The nearest stop with a target from `s` in direction `d`, or null. */
function seek(s: TourState, has: Has, d: number): TourState | null {
  for (let i = s.at + d; i >= 0 && i < STOPS.length; i += d) if (has(i)) return { ...s, at: i };
  return null;
}

/** Skip, Done or Esc: over, from any stop, paused or not. */
export const close = (s: TourState): TourState => ({ ...s, paused: false, done: true });

/** The next stop with a target; past the last, the tour is over (Done). */
export const next = (s: TourState, has: Has): TourState => (s.done ? s : (seek(s, has, 1) ?? close(s)));

/** The stop before with a target; on the first, it stays (Back never wraps round). */
export const back = (s: TourState, has: Has): TourState => (s.done ? s : (seek(s, has, -1) ?? s));

/** The first stop with a target, or over (none has one: at stop 1, which the callout then ends). */
export const begin = (has: Has): TourState => seek({ at: -1, paused: false, done: false }, has, 1) ?? { at: 0, paused: false, done: true };

export const pause = (s: TourState): TourState => ({ ...s, paused: true });
export const resume = (s: TourState): TourState => ({ ...s, paused: false });

/** "2 of 5": the stop's place among the stops on the page now, and how many those are. */
export function position(s: TourState, has: Has): { n: number; of: number } {
  const on = STOPS.map((_, i) => has(i));
  return { n: on.filter((o, i) => o && i <= s.at).length, of: on.filter(Boolean).length };
}

export interface Box {
  left: number;
  top: number;
  right: number;
  bottom: number;
}

export interface Placement {
  x: number;
  y: number;
  side: Side;
  /**
   * The pointer's offset along the callout's edge that faces the target, in px; null when the
   * callout was moved along that edge past the target (aside, off the stage), so it has none.
   */
  arrow: number | null;
}

/** The callout's gap from its target, and its least margin from the window's edge. */
export const GAP = 10;
export const MARGIN = 8;
/** The pointer keeps this far from the callout's corners. */
const ARROW_INSET = 16;

export const overlaps = (a: Box, b: Box): boolean => a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom;

const clamp = (v: number, lo: number, hi: number): number => Math.max(lo, Math.min(v, hi));

/**
 * Where the callout goes beside `target`: the first of the stop's sides where it is whole inside
 * the window and off its target, lined up with the target. While a session on screen needs you
 * (`needsYou`), a callout that would overlap the stage (where every pane is) is never placed: each
 * side is tried lined up, then moved along that side clear of the stage (over the rail, say), and
 * with none of those the answer is 'pause', so the tour waits rather than cover a terminal that
 * asks for input. Otherwise, with no side that fits, the first side, kept inside the window.
 */
export function place(
  stop: Pick<Stop, 'sides'>,
  target: Box,
  callout: { w: number; h: number },
  stage: Box | null,
  view: { w: number; h: number },
  needsYou: boolean,
): Placement | 'pause' {
  const { w, h } = callout;
  const maxX = view.w - w - MARGIN;
  const maxY = view.h - h - MARGIN;
  const cx = (target.left + target.right) / 2;
  const cy = (target.top + target.bottom) / 2;
  // Lined up with the target: above or below, by its nearer edge (its right edge in the window's
  // right half); beside it, by its top.
  const alongX = clamp(cx > view.w / 2 ? target.right - w : target.left, MARGIN, maxX);
  const alongY = clamp(target.top, MARGIN, maxY);
  const vertical = (side: Side): boolean => side === 'below' || side === 'above';
  const at = (side: Side, x0: number, y0: number): Placement => {
    const x = side === 'right' ? target.right + GAP : side === 'left' ? target.left - GAP - w : x0;
    const y = side === 'below' ? target.bottom + GAP : side === 'above' ? target.top - GAP - h : y0;
    // The pointer, where the callout's edge still faces the target.
    const v = vertical(side);
    const facing = v ? target.left < x + w && x < target.right : target.top < y + h && y < target.bottom;
    const arrow = !facing ? null : v ? clamp(cx - x, ARROW_INSET, w - ARROW_INSET) : clamp(cy - y, ARROW_INSET, h - ARROW_INSET);
    return { x, y, side, arrow };
  };
  const box = (p: Placement): Box => ({ left: p.x, top: p.y, right: p.x + w, bottom: p.y + h });
  const fits = (p: Placement): boolean =>
    p.x >= MARGIN && p.y >= MARGIN && p.x <= maxX && p.y <= maxY && !overlaps(box(p), target) && !(needsYou && stage !== null && overlaps(box(p), stage));
  const tries = stop.sides.map((side) => at(side, alongX, alongY));
  if (needsYou && stage) {
    // Each side again, moved along it clear of the stage: past its right or left edge, or below or above it.
    for (const side of stop.sides) {
      const asides = vertical(side) ? [stage.right + GAP, stage.left - GAP - w] : [stage.bottom + GAP, stage.top - GAP - h];
      for (const a of asides) tries.push(vertical(side) ? at(side, a, alongY) : at(side, alongX, a));
    }
  }
  const found = tries.find(fits);
  if (found) return found;
  if (needsYou) return 'pause';
  const first = tries[0] ?? at('below', alongX, alongY);
  return { ...first, x: clamp(first.x, MARGIN, Math.max(MARGIN, maxX)), y: clamp(first.y, MARGIN, Math.max(MARGIN, maxY)) };
}
