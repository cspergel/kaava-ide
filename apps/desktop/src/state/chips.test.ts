// Terminal chips, pure (state/chips.ts): stable numbers, the lowest free one for a new terminal.
import { describe, expect, it } from 'vitest';
import { CHIP_COLOURS, chipColour, chipFor, freeChip } from './chips';

describe('terminal chips', () => {
  it('a new terminal takes the lowest number free: a gap left by a closed one first', () => {
    expect(freeChip([])).toBe(1);
    expect(freeChip([1, 2, 3])).toBe(4);
    expect(freeChip([1, 3, 4])).toBe(2);
    expect(freeChip([2, 3])).toBe(1);
  });

  it('the number kept from an earlier run, if free; else the lowest free one', () => {
    expect(chipFor([1, 2], 5)).toBe(5);
    expect(chipFor([1, 5], 5), 'taken').toBe(2);
    for (const bad of [0, -1, 2.5, Number.NaN]) expect(chipFor([1], bad), String(bad)).toBe(2);
    expect(chipFor([1])).toBe(2);
  });

  it('numbers keep as terminals open and close: each keeps its own', () => {
    const open: number[] = [];
    const add = (): number => {
      const n = chipFor(open);
      open.push(n);
      return n;
    };
    const close = (n: number): void => void open.splice(open.indexOf(n), 1);
    expect([add(), add(), add(), add()]).toEqual([1, 2, 3, 4]);
    close(2);
    close(1);
    expect(open, 'the others keep theirs').toEqual([3, 4]);
    expect([add(), add(), add()]).toEqual([1, 2, 5]);
  });

  it('colours go round: 1 to 6, then 1 again', () => {
    expect(CHIP_COLOURS).toBe(6);
    expect([1, 2, 6, 7, 12, 13].map(chipColour)).toEqual([1, 2, 6, 1, 6, 1]);
  });
});
