// The split (DESIGN §7b; plan Task 15, and the multi-pane layouts after it), pure: which session is
// in which of two to four panes, which pane takes the keyboard, and which panes are Watch only.
// main.ts carries it out (every pane streams, the typing pane is the `focus` session, a Watch-only
// pane's input is refused before it reaches its session); ui/PaneHeads.tsx draws the headers.

/**
 * Side by side (two columns), stacked (two rows), one large pane and two stacked beside it
 * ("One + two"), three columns, or a 2 x 2 grid.
 */
export type Arrangement = 'side' | 'stacked' | 'main3' | 'cols3' | 'grid';

export type Direction = 'left' | 'right' | 'up' | 'down';

/** A pane, 0 to 3, in reading order (left to right, then top to bottom; the large pane first). */
export type PaneIndex = number;

/**
 * Each arrangement's panes as boxes on a 6 x 2 grid: [x, y, width, height]. Alt+Arrow's geometry,
 * and the panes' places on the page (main.ts and the headers put them in `--x --y --w --h`).
 */
export const BOXES: Record<Arrangement, ReadonlyArray<readonly [number, number, number, number]>> = {
  side: [[0, 0, 3, 2], [3, 0, 3, 2]],
  stacked: [[0, 0, 6, 1], [0, 1, 6, 1]],
  main3: [[0, 0, 3, 2], [3, 0, 3, 1], [3, 1, 3, 1]],
  cols3: [[0, 0, 2, 2], [2, 0, 2, 2], [4, 0, 2, 2]],
  grid: [[0, 0, 3, 1], [3, 0, 3, 1], [0, 1, 3, 1], [3, 1, 3, 1]],
};

/**
 * A pane's box as its CSS `inset` (top right bottom left): its share of the stage on the 6 x 2
 * grid, with a gutter between boxes, and `below` added to its top (a pane sits under its header).
 * An inset rather than custom properties: those are inherited, so changing them restyles every
 * element inside the pane (the terminal's too) on each show, where an inset restyles the pane alone.
 */
export function boxInset([x, y, w, h]: readonly number[], below?: string): string {
  const at = (n: number, of: number, plus?: string): string => (n || plus ? `calc(${n} * (100% + var(--k-size-gutter)) / ${of}${plus ? ` + ${plus}` : ''})` : '0');
  return `${at(y, 2, below)} ${at(6 - x - w, 6)} ${at(2 - y - h, 2)} ${at(x, 6)}`;
}

/** How many panes an arrangement has. */
export const paneCount = (a: Arrangement): number => BOXES[a].length;

/** The arrangement for `n` panes when none is asked for: side by side, One + two, the grid. */
export const ARRANGEMENT_FOR: Record<number, Arrangement> = { 2: 'side', 3: 'main3', 4: 'grid' };

export interface Split<T> {
  arrangement: Arrangement;
  /** The sessions in the panes, as many as the arrangement has, each once. */
  panes: readonly T[];
  /** The pane that takes the keyboard; null while every pane is Watch only. */
  typing: PaneIndex | null;
  /** Watch only, per pane: the pane refuses all input. */
  locked: readonly boolean[];
}

/** A split of `tabs` (as many as the arrangement has), the first with the keyboard, none locked. */
export function openSplit<T>(arrangement: Arrangement, ...tabs: T[]): Split<T> {
  return { arrangement, panes: tabs, typing: 0, locked: tabs.map(() => false) };
}

/**
 * The pane Alt+Arrow moves the keyboard to from pane `from`: the nearest pane wholly that way that
 * shares some of its edge (the most of it, then the first), skipping a Watch-only one for the next
 * beyond it. Null: none that way (the keyboard stays).
 */
export function nearestPane<T>(split: Split<T>, from: PaneIndex | null, dir: Direction): PaneIndex | null {
  if (from === null) return null;
  const boxes = BOXES[split.arrangement];
  const [x, y, w, h] = boxes[from];
  let best: PaneIndex | null = null;
  let bestKey = Infinity;
  boxes.forEach(([bx, by, bw, bh], i) => {
    if (i === from || split.locked[i]) return;
    // Its distance that way (a pane behind or beside is not that way), and the edge it shares.
    const along = dir === 'right' ? bx - (x + w) : dir === 'left' ? x - (bx + bw) : dir === 'down' ? by - (y + h) : y - (by + bh);
    const shared = dir === 'left' || dir === 'right' ? Math.min(y + h, by + bh) - Math.max(y, by) : Math.min(x + w, bx + bw) - Math.max(x, bx);
    if (along < 0 || shared <= 0) return;
    const key = along * 100 - shared;
    if (key < bestKey) {
      bestKey = key;
      best = i;
    }
  });
  return best;
}

/**
 * The keyboard to pane `pane` (a click on it, Alt+Arrow): refused (null) if it is Watch only, and
 * the keyboard then stays where it was.
 */
export function typeIn<T>(split: Split<T>, pane: PaneIndex): Split<T> | null {
  if (split.locked[pane]) return null;
  return { ...split, typing: pane };
}

/** The first pane after `from` (wrapping around) that is not locked, or null. */
function nextUnlocked(locked: readonly boolean[], from: PaneIndex): PaneIndex | null {
  for (let k = 1; k <= locked.length; k++) {
    const i = (from + k) % locked.length;
    if (!locked[i]) return i;
  }
  return null;
}

/**
 * Pane `pane` Watch only (`locked`) or not. Locking the typing pane moves the keyboard to the next
 * pane that is not locked; with every pane locked, none takes input. Unlocking a pane while none
 * types gives it the keyboard.
 */
export function setLocked<T>(split: Split<T>, pane: PaneIndex, locked: boolean): Split<T> {
  const next = split.locked.map((l, i) => (i === pane ? locked : l));
  let typing = split.typing;
  if (locked && typing === pane) typing = nextUnlocked(next, pane);
  if (!locked && typing === null) typing = pane;
  return { ...split, locked: next, typing };
}

/**
 * Session `tab` shown in pane `pane`. Not on screen: it takes the pane (unlocked, with the
 * keyboard), and the session there leaves the screen. Already in another pane: the two swap, each
 * with its own Watch only; the keyboard goes with `tab` unless it is Watch only, and otherwise stays
 * with the session that had it.
 */
export function replacePane<T>(split: Split<T>, pane: PaneIndex, tab: T): Split<T> {
  const from = split.panes.indexOf(tab);
  const panes = [...split.panes];
  const locked = [...split.locked];
  if (from < 0) {
    panes[pane] = tab;
    locked[pane] = false;
    return { ...split, panes, locked, typing: pane };
  }
  if (from === pane) return typeIn(split, pane) ?? split;
  [panes[from], panes[pane]] = [panes[pane], panes[from]];
  [locked[from], locked[pane]] = [locked[pane], locked[from]];
  const had = split.typing === null ? null : split.panes[split.typing];
  const typing = !locked[pane] ? pane : had === null ? null : panes.indexOf(had);
  return { ...split, panes, locked, typing };
}

/**
 * `split` with `tab` in pane `pane` in place of what was there, all else as it was: its Watch only
 * and which pane types (a Resume reusing its tab: the same pane, its session new).
 */
export function swapIn<T>(split: Split<T>, pane: PaneIndex, tab: T): Split<T> {
  const panes = [...split.panes];
  panes[pane] = tab;
  return { ...split, panes };
}

/**
 * The split in another arrangement: the panes it keeps stay as they are, in order; with fewer, the
 * typing pane's session is kept (in the last pane kept) if it would have gone; with more, the new
 * panes take `more` in order (sessions not on screen). Null: `more` has too few.
 */
export function arrange<T>(split: Split<T>, arrangement: Arrangement, more: readonly T[]): Split<T> | null {
  const n = paneCount(arrangement);
  const extra = [...new Set(more)].filter((t) => !split.panes.includes(t)).slice(0, Math.max(0, n - split.panes.length));
  const panes = [...split.panes, ...extra].slice(0, n);
  if (panes.length < n) return null;
  const locked = [...split.locked, ...extra.map(() => false)].slice(0, n);
  let typing = split.typing;
  if (typing !== null && typing >= n) {
    panes[n - 1] = split.panes[typing];
    locked[n - 1] = split.locked[typing];
    typing = n - 1;
  }
  return { arrangement, panes, locked, typing };
}

/**
 * Pane `pane` taken out (Remove from split, or its tab closed): the others keep their order, in the
 * arrangement for as many. The keyboard stays with the session that had it; if that was this one,
 * it goes to the first pane that is not Watch only. Null: one pane is left (no split).
 */
export function removePaneAt<T>(split: Split<T>, pane: PaneIndex): Split<T> | null {
  const panes = split.panes.filter((_, i) => i !== pane);
  if (panes.length < 2) return null;
  const locked = split.locked.filter((_, i) => i !== pane);
  const had = split.typing === null || split.typing === pane ? null : split.panes[split.typing];
  const free = locked.indexOf(false);
  return { arrangement: ARRANGEMENT_FOR[panes.length], panes, locked, typing: had !== null ? panes.indexOf(had) : free < 0 ? null : free };
}

/**
 * Alt+Shift+Plus (`plus`) and Alt+Shift+Minus (`minus`), Windows Terminal's split keys: from one
 * session, side by side or stacked; from the other key's arrangement, this key's with as many
 * panes; pressed again, a pane more (Plus: three columns, then the grid; Minus: One + two, then
 * the grid). Null: no more panes (the grid).
 */
export function keyArrangement(current: Arrangement | null, key: 'plus' | 'minus'): Arrangement | null {
  const family: Array<Arrangement | null> = key === 'plus' ? [null, 'side', 'cols3', 'grid'] : [null, 'stacked', 'main3', 'grid'];
  const n = current === null ? 1 : paneCount(current);
  return family[n - 1] === current ? (family[n] ?? null) : family[n - 1];
}

/** The pane `tab` is in, or null. */
export function paneOf<T>(split: Split<T> | null, tab: T): PaneIndex | null {
  const i = split ? split.panes.indexOf(tab) : -1;
  return i < 0 ? null : i;
}

/** Whether `tab` is in a Watch-only pane: nothing typed, pasted or dropped there is sent. */
export function watchOnly<T>(split: Split<T> | null, tab: T): boolean {
  const pane = paneOf(split, tab);
  return pane !== null && split!.locked[pane];
}
