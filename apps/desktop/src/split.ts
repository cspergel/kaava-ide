// The two-pane split (DESIGN §7b, plan Task 15), pure: which session is in which pane, which pane
// takes the keyboard, and which panes are Watch only. main.ts carries it out (both panes stream,
// the typing pane is the `focus` session, a Watch-only pane's input is refused before it reaches
// its session); ui/PaneHeads.tsx draws the pane headers. Two panes only: three and four, and
// remembering the arrangement per project, are Phase 1's.

/** Side by side (two columns) or stacked (two rows). */
export type Arrangement = 'side' | 'stacked';

export type Direction = 'left' | 'right' | 'up' | 'down';

export type PaneIndex = 0 | 1;

export interface Split<T> {
  arrangement: Arrangement;
  /** The sessions in the first (left or top) and the second pane. */
  panes: readonly [T, T];
  /** The pane that takes the keyboard; null while both are Watch only. */
  typing: PaneIndex | null;
  /** Watch only: the pane refuses all input. */
  locked: readonly [boolean, boolean];
}

const other = (i: PaneIndex): PaneIndex => (i === 0 ? 1 : 0);

/** A split of `typing` (first pane, with the keyboard) and `second`, neither locked. */
export function openSplit<T>(arrangement: Arrangement, typing: T, second: T): Split<T> {
  return { arrangement, panes: [typing, second], typing: 0, locked: [false, false] };
}

/**
 * The pane Alt+Arrow moves the keyboard to from pane `from`: the nearest pane that way, skipping a
 * Watch-only one (with two panes, nothing is beyond it). Null: none that way (the keyboard stays).
 */
export function nearestPane<T>(split: Split<T>, from: PaneIndex | null, dir: Direction): PaneIndex | null {
  if (from === null) return null;
  const forward = split.arrangement === 'side' ? 'right' : 'down';
  const back = split.arrangement === 'side' ? 'left' : 'up';
  const to = dir === forward && from === 0 ? 1 : dir === back && from === 1 ? 0 : null;
  return to !== null && !split.locked[to] ? to : null;
}

/**
 * The keyboard to pane `pane` (a click on it, Alt+Arrow): refused (null) if it is Watch only, and
 * the keyboard then stays where it was.
 */
export function typeIn<T>(split: Split<T>, pane: PaneIndex): Split<T> | null {
  if (split.locked[pane]) return null;
  return { ...split, typing: pane };
}

/**
 * Pane `pane` Watch only (`locked`) or not. Locking the typing pane moves the keyboard to the
 * other pane if it is not locked; with both locked, no pane takes input. Unlocking a pane while
 * none types gives it the keyboard.
 */
export function setLocked<T>(split: Split<T>, pane: PaneIndex, locked: boolean): Split<T> {
  const next: [boolean, boolean] = [split.locked[0], split.locked[1]];
  next[pane] = locked;
  let typing = split.typing;
  if (locked && typing === pane) typing = next[other(pane)] ? null : other(pane);
  if (!locked && typing === null) typing = pane;
  return { ...split, locked: next, typing };
}

/** Session `tab` into pane `pane` (a tab clicked that is not on screen): unlocked, with the keyboard. */
export function replacePane<T>(split: Split<T>, pane: PaneIndex, tab: T): Split<T> {
  const panes: [T, T] = [split.panes[0], split.panes[1]];
  panes[pane] = tab;
  const locked: [boolean, boolean] = [split.locked[0], split.locked[1]];
  locked[pane] = false;
  return { ...split, panes, locked, typing: pane };
}

/** The pane `tab` is in, or null. */
export function paneOf<T>(split: Split<T> | null, tab: T): PaneIndex | null {
  if (!split) return null;
  return split.panes[0] === tab ? 0 : split.panes[1] === tab ? 1 : null;
}

/** Whether `tab` is in a Watch-only pane: nothing typed, pasted or dropped there is sent. */
export function watchOnly<T>(split: Split<T> | null, tab: T): boolean {
  const pane = paneOf(split, tab);
  return pane !== null && split!.locked[pane];
}
