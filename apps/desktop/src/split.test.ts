// The two-pane split, pure (split.ts; DESIGN §7b, plan Task 15).
import { describe, expect, it } from 'vitest';
import { nearestPane, openSplit, paneOf, replacePane, setLocked, typeIn, watchOnly, type Direction } from './split';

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
