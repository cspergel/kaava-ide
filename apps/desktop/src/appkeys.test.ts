// The keys Kaava takes from the terminal (plan Task 12, DESIGN §9), checked exhaustively: every key
// of a full keyboard, with every combination of Ctrl, Shift, Alt and the Windows key, pressed and
// released, under win32-input-mode or not, with kitty flags off, 0 or 31 (every report), with a
// selection or not, split or not. `decideKey` with the app keys must give exactly today's decision
// (the same call without them) for every one, except the listed keys, which give `app`.
import { describe, expect, it } from 'vitest';
import { appKey, chromeKey, stepTab, type AppAction } from './appkeys';
import { decideKey, type KittyInput } from './keyhandler';
import type { KeyLike } from './keys';

/** [key, code, Windows virtual-key code] of a US keyboard. */
const KEYS: Array<[string, string, number]> = [
  ...'abcdefghijklmnopqrstuvwxyz'.split('').map((c): [string, string, number] => [c, `Key${c.toUpperCase()}`, c.toUpperCase().charCodeAt(0)]),
  ...'0123456789'.split('').map((d): [string, string, number] => [d, `Digit${d}`, 0x30 + Number(d)]),
  ...Array.from({ length: 12 }, (_, i): [string, string, number] => [`F${i + 1}`, `F${i + 1}`, 0x70 + i]),
  ['ArrowLeft', 'ArrowLeft', 0x25], ['ArrowUp', 'ArrowUp', 0x26], ['ArrowRight', 'ArrowRight', 0x27], ['ArrowDown', 'ArrowDown', 0x28],
  ['Tab', 'Tab', 0x09], ['Enter', 'Enter', 0x0d], ['Escape', 'Escape', 0x1b], ['Backspace', 'Backspace', 0x08], [' ', 'Space', 0x20],
  ['Delete', 'Delete', 0x2e], ['Insert', 'Insert', 0x2d], ['Home', 'Home', 0x24], ['End', 'End', 0x23], ['PageUp', 'PageUp', 0x21], ['PageDown', 'PageDown', 0x22],
  ['-', 'Minus', 0xbd], ['=', 'Equal', 0xbb], ['[', 'BracketLeft', 0xdb], [']', 'BracketRight', 0xdd], ['\\', 'Backslash', 0xdc], [';', 'Semicolon', 0xba],
  ["'", 'Quote', 0xde], [',', 'Comma', 0xbc], ['.', 'Period', 0xbe], ['/', 'Slash', 0xbf], ['`', 'Backquote', 0xc0],
  ...'0123456789'.split('').map((d): [string, string, number] => [d, `Numpad${d}`, 0x60 + Number(d)]),
  ['+', 'NumpadAdd', 0x6b], ['-', 'NumpadSubtract', 0x6d], ['*', 'NumpadMultiply', 0x6a], ['/', 'NumpadDivide', 0x6f], ['Enter', 'NumpadEnter', 0x0d], ['.', 'NumpadDecimal', 0x6e],
  ['Shift', 'ShiftLeft', 0x10], ['Control', 'ControlLeft', 0x11], ['Alt', 'AltLeft', 0x12], ['Meta', 'MetaLeft', 0x5b], ['ContextMenu', 'ContextMenu', 0x5d],
  ['Pause', 'Pause', 0x13], ['CapsLock', 'CapsLock', 0x14], ['Cancel', 'Pause', 0x03],
];

const MODS = Array.from({ length: 16 }, (_, i) => ({ ctrlKey: !!(i & 1), shiftKey: !!(i & 2), altKey: !!(i & 4), metaKey: !!(i & 8) }));
const KITTY: Array<KittyInput | null> = [null, { flags: 0, cursorKeys: false }, { flags: 31, cursorKeys: false }];

/** The listed keys, as DESIGN §9 says them (independently of appkeys.ts). */
function listed(code: string, m: (typeof MODS)[number], split: boolean): AppAction | null {
  const exactly = (c: boolean, s: boolean, a: boolean) => m.ctrlKey === c && m.shiftKey === s && m.altKey === a && !m.metaKey;
  if (code === 'Tab' && exactly(true, false, false)) return 'nextTab';
  if (code === 'Tab' && exactly(true, true, false)) return 'prevTab';
  if (code === 'KeyJ' && exactly(true, true, false)) return 'attention';
  // The controller plan, M1.3: the composer (either Enter key).
  if ((code === 'Enter' || code === 'NumpadEnter') && exactly(true, true, false)) return 'compose';
  // M1.4: Start, in the composer.
  if (code === 'KeyS' && exactly(true, true, false)) return 'start';
  // Task 15: WT's splitPane keys, split or not ("plus" and "minus" are the main keyboard's).
  if (code === 'Equal' && exactly(false, true, true)) return 'splitSide';
  if (code === 'Minus' && exactly(false, true, true)) return 'splitStacked';
  const pane: Record<string, AppAction> = { ArrowLeft: 'paneLeft', ArrowRight: 'paneRight', ArrowUp: 'paneUp', ArrowDown: 'paneDown' };
  if (split && code in pane && exactly(false, false, true)) return pane[code];
  // The multi-pane layouts: Alt+1 to Alt+4 (the main keyboard's digits), only while split.
  const into: Record<string, AppAction> = { Digit1: 'inPane1', Digit2: 'inPane2', Digit3: 'inPane3', Digit4: 'inPane4' };
  if (split && code in into && exactly(false, false, true)) return into[code];
  return null;
}

describe('the app keys, against every other key', () => {
  it('take exactly the listed keys, and give every other key exactly the decision it has today', () => {
    let checked = 0;
    const taken = new Set<string>();
    for (const [k, code, keyCode] of KEYS) {
      for (const m of MODS) {
        for (const type of ['keydown', 'keyup']) {
          const ev: KeyLike = { type, key: m.shiftKey && k.length === 1 ? k.toUpperCase() : k, code, keyCode, ...m };
          for (const split of [false, true]) {
            const want = listed(code, m, split);
            for (const win32 of [false, true]) {
              for (const kitty of KITTY) {
                for (const selection of [false, true]) {
                  const today = decideKey(ev, selection, win32, kitty);
                  const now = decideKey(ev, selection, win32, kitty, { split });
                  if (want) {
                    expect([code, m, type, split, now]).toEqual([code, m, type, split, { do: 'app', action: want }]);
                    taken.add(`${split ? 'split ' : ''}${code} ${JSON.stringify(m)}`);
                  } else {
                    expect([code, m, type, split, win32, kitty?.flags, selection, now]).toEqual([code, m, type, split, win32, kitty?.flags, selection, today]);
                  }
                  checked++;
                }
              }
            }
          }
        }
      }
    }
    expect(checked).toBeGreaterThan(40_000);
    // Ctrl+Tab, Ctrl+Shift+Tab, Ctrl+Shift+J (each split or not); the four Alt+Arrows while split;
    // Alt+Shift+Plus and Alt+Shift+Minus, split or not; Alt+1 to Alt+4 while split; Ctrl+Shift+Enter
    // on either Enter, split or not (the composer, the controller plan's M1.3); Ctrl+Shift+S, split
    // or not (Start, M1.4).
    expect(taken.size).toBe(3 + 3 + 4 + 4 + 4 + 4 + 2);
  });

  it('Alt+Left is the PTY\'s until a split is open', () => {
    const altLeft: KeyLike = { type: 'keydown', key: 'ArrowLeft', code: 'ArrowLeft', keyCode: 0x25, ctrlKey: false, shiftKey: false, altKey: true, metaKey: false };
    expect(decideKey(altLeft, false, true, null, { split: false })).toEqual(decideKey(altLeft, false, true, null));
    expect(decideKey(altLeft, false, true, null, { split: false }).do).toBe('send');
    expect(decideKey(altLeft, false, true, null, { split: true })).toEqual({ do: 'app', action: 'paneLeft' });
  });

  it('Alt+1 to Alt+4 are the PTY\'s (readline and PSReadLine digit-argument) until a split is open; Alt+5 and the numpad stay the PTY\'s', () => {
    const alt = (code: string, keyCode: number): KeyLike => ({ type: 'keydown', key: code.slice(-1), code, keyCode, ctrlKey: false, shiftKey: false, altKey: true, metaKey: false });
    expect(decideKey(alt('Digit3', 0x33), false, true, null, { split: false })).toEqual(decideKey(alt('Digit3', 0x33), false, true, null));
    expect(decideKey(alt('Digit3', 0x33), false, true, null, { split: true })).toEqual({ do: 'app', action: 'inPane3' });
    expect(decideKey(alt('Digit5', 0x35), false, true, null, { split: true })).toEqual(decideKey(alt('Digit5', 0x35), false, true, null));
    expect(decideKey(alt('Numpad1', 0x61), false, true, null, { split: true })).toEqual(decideKey(alt('Numpad1', 0x61), false, true, null));
  });

  it('come before the kitty encoder: with every kitty report on, Ctrl+Shift+J is still Kaava\'s', () => {
    const j: KeyLike = { type: 'keydown', key: 'J', code: 'KeyJ', keyCode: 0x4a, ctrlKey: true, shiftKey: true, altKey: false, metaKey: false };
    expect(decideKey(j, false, true, { flags: 31, cursorKeys: false }).do, 'today: the kitty encoder sends it').toBe('send');
    expect(decideKey(j, false, true, { flags: 31, cursorKeys: false }, { split: false })).toEqual({ do: 'app', action: 'attention' });
  });

  it('never take a key that is not a press or a release', () => {
    expect(appKey({ type: 'keypress', key: 'Tab', code: 'Tab', keyCode: 9, ctrlKey: true, shiftKey: false, altKey: false, metaKey: false }, { split: false })).toBeNull();
  });
});

describe('the chrome keys (DESIGN §9 "chrome only")', () => {
  it('take Ctrl+Q alone, on its key-down, of every key and every modifier', () => {
    const taken: string[] = [];
    for (const [k, code, keyCode] of KEYS) {
      for (const m of MODS) {
        for (const type of ['keydown', 'keyup', 'keypress']) {
          if (chromeKey({ type, key: k, code, keyCode, ...m })) taken.push(`${type} ${code} ${JSON.stringify(m)}`);
        }
      }
    }
    expect(taken).toEqual([`keydown KeyQ ${JSON.stringify({ ctrlKey: true, shiftKey: false, altKey: false, metaKey: false })}`]);
  });

  it('leave Ctrl+Q to the PTY in the terminal (XON), as today, split or not, kitty or not', () => {
    const q: KeyLike = { type: 'keydown', key: 'q', code: 'KeyQ', keyCode: 0x51, ctrlKey: true, shiftKey: false, altKey: false, metaKey: false };
    for (const split of [false, true]) {
      for (const win32 of [false, true]) {
        for (const kitty of KITTY) {
          const now = decideKey(q, false, win32, kitty, { split });
          expect(now).toEqual(decideKey(q, false, win32, kitty));
          expect(now.do).not.toBe('app');
        }
      }
    }
    expect(decideKey(q, false, true, null, { split: false }).do, 'a win32-input-mode key record').toBe('send');
  });
});

describe('stepTab', () => {
  it('moves through the tabs and wraps around, both ways', () => {
    expect(stepTab(['a', 'b', 'c'], 'a', 1)).toBe('b');
    expect(stepTab(['a', 'b', 'c'], 'c', 1)).toBe('a');
    expect(stepTab(['a', 'b', 'c'], 'a', -1)).toBe('c');
    expect(stepTab(['a', 'b', 'c'], 'b', -1)).toBe('a');
  });
  it('one tab stays; none gives none; from no tab shown, the first or the last', () => {
    expect(stepTab(['a'], 'a', 1)).toBe('a');
    expect(stepTab([], null, 1)).toBeNull();
    expect(stepTab(['a', 'b'], null, 1)).toBe('a');
    expect(stepTab(['a', 'b'], 'z', -1)).toBe('b');
  });
});
