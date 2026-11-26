// clockTime (names.ts): the words of toLocaleTimeString with hour and minute, from one formatter.
import { afterEach, describe, expect, it, vi } from 'vitest';
import { clockTime } from './names';
import { bannerWords } from '../state/collisionWords';
import type { Banner } from '../state/collisions';

afterEach(() => vi.restoreAllMocks());

describe('clockTime', () => {
  it("says what toLocaleTimeString says for the hour and minute", () => {
    for (let i = 0; i < 200; i++) {
      const at = Date.UTC(2026, 10, 26) + i * 7_777_777;
      expect(clockTime(at)).toBe(new Date(at).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' }));
    }
  });

  it("builds no formatter per call: a banner's tooltip of 60 files by two sessions never calls toLocaleTimeString (gate A1)", () => {
    clockTime(0); // the one formatter, made before counting
    const perCall = vi.spyOn(Date.prototype, 'toLocaleTimeString');
    const at = Date.UTC(2026, 10, 26, 14, 2);
    const files = Array.from({ length: 60 }, (_, i) => ({ path: `C:\\work\\src\\file_${i}.ts`, by: [{ session_id: 2, at: at + i }, { session_id: 3, at: at + 2 * i }] }));
    const b = { ids: ['c1'], level: 'both_edited', me: 2, other: 3, files, more: 0, worktree: 'C:\\work', dirty: true, alsoChangedUnder: false, others: 0 } as unknown as Banner;
    const words = bannerWords(b, { name: (s) => `S0${s}`, time: clockTime });
    expect(words.tooltip.split('\n')).toHaveLength(61);
    expect(words.tooltip).toContain(`S02 at ${clockTime(at)}`);
    expect(perCall).not.toHaveBeenCalled();
  });
});
