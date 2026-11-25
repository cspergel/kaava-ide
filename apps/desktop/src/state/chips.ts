// Terminal chips, pure: each terminal (tab) of a project has a number, 1, 2, 3…, and the colour of
// that number (tokens `chip.1` to `chip.6`, in turn). Its tab, its pane's header and the rail show
// the chip, so which agents belong to which terminal can be seen at a glance.
//
// A number stays the terminal's while it lives: closing another tab changes no number, and a new
// tab takes the lowest number free in its project. The layout record keeps them (state/persist.ts
// `chips`), so a relaunch gives each kept tab its own number back.

/** How many chip colours there are (tokens `chip.1` to `chip.6`). */
export const CHIP_COLOURS = 6;

/** The lowest number from 1 that none of `taken` has. */
export function freeChip(taken: Iterable<number>): number {
  const used = new Set(taken);
  let n = 1;
  while (used.has(n)) n++;
  return n;
}

/** The number a new terminal takes: `wanted` (its number kept from an earlier run) if free, else the lowest free one. */
export function chipFor(taken: Iterable<number>, wanted?: number): number {
  const used = new Set(taken);
  return wanted !== undefined && wanted > 0 && Number.isInteger(wanted) && !used.has(wanted) ? wanted : freeChip(used);
}

/** The colour of chip `n`: 1 to CHIP_COLOURS, in turn. */
export const chipColour = (n: number): number => ((n - 1) % CHIP_COLOURS) + 1;
