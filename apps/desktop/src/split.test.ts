// The two-pane split, pure (split.ts; DESIGN §7b, plan Task 15).
import { describe, expect, it } from 'vitest';
import { BOXES, arrange, keyArrangement, nearestPane, openSplit, paneCount, paneOf, removePaneAt, replacePane, setLocked, swapIn, typeIn, watchOnly, type Arrangement, type Direction } from './split';

describe('Alt+Arrow: the nearest pane that way', () => {
  it('side by side: Right from the left pane, Left from the right one; up and down go nowhere', () => {
    const s = openSplit('side', 'a', 'b');
    expect(nearestPane(s, 0, 'right')).toBe(1);
    expect(nearestPane(s, 1, 'left')).toBe(0);
    const none: Array<[0 | 1, Direction]> = [[0, 'left'], [1, 'right'], [0, 'up'], [0, 'down'], [1, 'up'], [1, 'down']];
    for (const [from, dir] of none) expect(nearestPane(s, from, dir), `${from} ${dir}`).toBeNull();
  });

  it('stacked: Down from the top pane, Up from the bottom one; left and right go nowhere', () => {
    const s = openSplit('stacked', 'a', 'b');
    expect(nearestPane(s, 0, 'down')).toBe(1);
    expect(nearestPane(s, 1, 'up')).toBe(0);
    const none: Array<[0 | 1, Direction]> = [[0, 'up'], [1, 'down'], [0, 'left'], [0, 'right'], [1, 'left'], [1, 'right']];
    for (const [from, dir] of none) expect(nearestPane(s, from, dir), `${from} ${dir}`).toBeNull();
  });

  it('skips a Watch-only pane (with two panes, nothing is beyond it), and goes nowhere while none types', () => {
    const s = setLocked(openSplit('side', 'a', 'b'), 1, true);
    expect(nearestPane(s, 0, 'right')).toBeNull();
    expect(nearestPane(setLocked(openSplit('side', 'a', 'b'), 0, true), 1, 'left')).toBeNull();
    expect(nearestPane(setLocked(setLocked(openSplit('side', 'a', 'b'), 0, true), 1, true), null, 'right')).toBeNull();
  });
});

describe('Watch only', () => {
  it('locking the typing pane moves the keyboard to the other; with both locked no pane takes input', () => {
    let s = openSplit('side', 'a', 'b');
    expect(s.typing).toBe(0);
    s = setLocked(s, 0, true);
    expect([s.typing, s.locked]).toEqual([1, [true, false]]);
    s = setLocked(s, 1, true);
    expect([s.typing, s.locked]).toEqual([null, [true, true]]);
    expect(watchOnly(s, 'a') && watchOnly(s, 'b')).toBe(true);
    // Unlocking a pane while none types gives it the keyboard.
    s = setLocked(s, 1, false);
    expect([s.typing, s.locked]).toEqual([1, [true, false]]);
    expect([watchOnly(s, 'a'), watchOnly(s, 'b'), watchOnly(s, 'c')]).toEqual([true, false, false]);
  });

  it('locking the pane that does not type leaves the keyboard where it is', () => {
    const s = setLocked(openSplit('stacked', 'a', 'b'), 1, true);
    expect([s.typing, s.locked]).toEqual([0, [false, true]]);
    expect(setLocked(s, 0, false).typing, 'unlocking the typing pane changes nothing').toBe(0);
  });

  it('a Watch-only pane refuses the keyboard (a click on it, Alt+Arrow); an unlocked one takes it', () => {
    const s = setLocked(openSplit('side', 'a', 'b'), 1, true);
    expect(typeIn(s, 1)).toBeNull();
    expect(typeIn(setLocked(s, 1, false), 1)?.typing).toBe(1);
    expect(typeIn(s, 0)?.typing).toBe(0);
  });
});

describe('panes', () => {
  it('a session put into a pane is unlocked and takes the keyboard; paneOf finds each', () => {
    let s = setLocked(setLocked(openSplit('side', 'a', 'b'), 0, true), 1, true);
    s = replacePane(s, 1, 'c');
    expect([s.panes, s.typing, s.locked]).toEqual([['a', 'c'], 1, [true, false]]);
    expect([paneOf(s, 'a'), paneOf(s, 'c'), paneOf(s, 'b'), paneOf(null, 'a')]).toEqual([0, 1, null, null]);
  });
});

// The multi-pane layouts: three and four panes.
describe('three and four panes', () => {
  it('Alt+Arrow follows the boxes: the grid, One + two and three columns; a Watch-only pane is skipped for the next one beyond it', () => {
    const g = openSplit('grid', 'a', 'b', 'c', 'd');
    expect([nearestPane(g, 0, 'right'), nearestPane(g, 0, 'down'), nearestPane(g, 3, 'left'), nearestPane(g, 3, 'up'), nearestPane(g, 0, 'left'), nearestPane(g, 3, 'down')]).toEqual([1, 2, 2, 1, null, null]);
    const m = openSplit('main3', 'a', 'b', 'c');
    // From the large pane, right is the first of the two that share its edge; from either, left is it.
    expect([nearestPane(m, 0, 'right'), nearestPane(m, 1, 'down'), nearestPane(m, 2, 'up'), nearestPane(m, 2, 'left'), nearestPane(m, 1, 'left')]).toEqual([1, 2, 1, 0, 0]);
    const c = setLocked(openSplit('cols3', 'a', 'b', 'c'), 1, true);
    expect([nearestPane(c, 0, 'right'), nearestPane(c, 2, 'left')], 'past the locked middle column').toEqual([2, 0]);
    expect(nearestPane(setLocked(g, 1, true), 0, 'right'), 'nothing beyond it in the grid').toBeNull();
  });

  it('locking the typing pane moves the keyboard to the next pane not locked (wrapping); every pane locked: none types', () => {
    let s = setLocked(openSplit('grid', 'a', 'b', 'c', 'd'), 1, true);
    s = setLocked(s, 0, true);
    expect(s.typing).toBe(2);
    s = setLocked(setLocked(s, 3, true), 2, true);
    expect([s.typing, s.locked]).toEqual([null, [true, true, true, true]]);
    expect(setLocked(s, 3, false).typing).toBe(3);
    const w = setLocked(openSplit('main3', 'a', 'b', 'c'), 0, true);
    expect(setLocked({ ...w, typing: 2 }, 2, true).typing, 'wraps around to the first not locked').toBe(1);
  });

  it('a session on screen put into another pane swaps with the one there, each with its own Watch only; the keyboard goes with it unless it is Watch only', () => {
    const s = setLocked(openSplit('grid', 'a', 'b', 'c', 'd'), 3, true);
    const t = replacePane(s, 2, 'a');
    expect([t.panes, t.locked, t.typing]).toEqual([['c', 'b', 'a', 'd'], [false, false, false, true], 2]);
    // 'd' is Watch only: it moves, still locked, and the keyboard stays with 'a' (now in pane 4).
    const u = replacePane(s, 0, 'd');
    expect([u.panes, u.locked, u.typing]).toEqual([['d', 'b', 'c', 'a'], [true, false, false, false], 3]);
    // Into the pane it is in: the keyboard goes there (refused if Watch only).
    expect(replacePane(s, 1, 'b').typing).toBe(1);
    expect(replacePane(s, 3, 'd')).toEqual(s);
    // Off screen: it takes the pane, unlocked, with the keyboard.
    const v = replacePane(s, 3, 'e');
    expect([v.panes, v.locked, v.typing]).toEqual([['a', 'b', 'c', 'e'], [false, false, false, false], 3]);
  });

  it('arrange: more panes take the next sessions not on screen; fewer keep the typing session; too few sessions: none', () => {
    const one = openSplit('side', 'a');
    expect(arrange(one, 'grid', ['a', 'b', 'c', 'd', 'e'])?.panes).toEqual(['a', 'b', 'c', 'd']);
    expect(arrange(one, 'grid', ['b', 'c']), 'needs four').toBeNull();
    expect(arrange(one, 'main3', ['b', 'b', 'c'])?.panes, 'each session once').toEqual(['a', 'b', 'c']);
    const g = setLocked({ ...openSplit('grid', 'a', 'b', 'c', 'd'), typing: 3 }, 1, true);
    const s = arrange(g, 'side', [])!;
    expect([s.arrangement, s.panes, s.locked, s.typing]).toEqual(['side', ['a', 'd'], [false, false], 1]);
    const t = arrange(g, 'cols3', [])!;
    expect([t.panes, t.locked, t.typing]).toEqual([['a', 'b', 'd'], [false, true, false], 2]);
  });

  it('removePaneAt: the others keep their order in the arrangement for as many; the keyboard stays with its session, or goes to the first pane not locked', () => {
    const g = setLocked(openSplit('grid', 'a', 'b', 'c', 'd'), 0, true); // b types
    const r = removePaneAt(g, 2)!;
    expect([r.arrangement, r.panes, r.typing, r.locked]).toEqual(['main3', ['a', 'b', 'd'], 1, [true, false, false]]);
    const t = removePaneAt(r, 1)!;
    expect([t.arrangement, t.panes, t.typing]).toEqual(['side', ['a', 'd'], 1]);
    expect(removePaneAt(t, 0), 'one left: no split').toBeNull();
  });

  it("Windows Terminal's split keys: the same key again adds a pane, the other switches the arrangement", () => {
    const walk = (keys: Array<'plus' | 'minus'>): Array<string | null> => {
      let a: Arrangement | null = null;
      return keys.map((k) => (a = keyArrangement(a, k) ?? a));
    };
    expect(walk(['plus', 'plus', 'plus', 'plus'])).toEqual(['side', 'cols3', 'grid', 'grid']);
    expect(walk(['minus', 'minus', 'minus'])).toEqual(['stacked', 'main3', 'grid']);
    expect(walk(['plus', 'minus', 'plus', 'minus', 'minus', 'plus'])).toEqual(['side', 'stacked', 'side', 'stacked', 'main3', 'cols3']);
    expect(keyArrangement('grid', 'plus')).toBeNull();
  });

  it('each arrangement tiles the 6 x 2 grid exactly once', () => {
    for (const [name, boxes] of Object.entries(BOXES)) {
      const cells = new Map<string, number>();
      for (const [x, y, w, h] of boxes) for (let i = x; i < x + w; i++) for (let j = y; j < y + h; j++) cells.set(`${i},${j}`, (cells.get(`${i},${j}`) ?? 0) + 1);
      expect([cells.size, [...cells.values()].every((n) => n === 1)], name).toEqual([12, true]);
      expect(paneCount(name as Arrangement)).toBe(boxes.length);
    }
  });
});

// A Resume reuses its tab (decided 2026-11-27): the resumed session takes the old one's pane.
describe('swapIn', () => {
  it('puts the tab in that pane only, its Watch only and the typing pane as they were', () => {
    const typing = typeIn(setLocked(openSplit('main3', 'a', 'b', 'c'), 1, true), 2)!;
    expect(swapIn(typing, 1, 'n')).toEqual({ ...typing, panes: ['a', 'n', 'c'] });
    expect(swapIn(typing, 1, 'n').locked, 'Watch only stays with the pane').toEqual(typing.locked);
    expect(swapIn(typing, 2, 'n').typing, 'the typing pane keeps the keyboard').toBe(2);
    expect(typing.panes, 'the split it was given unchanged').toEqual(['a', 'b', 'c']);
  });
});
