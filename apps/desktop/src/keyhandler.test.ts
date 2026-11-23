import { describe, expect, it } from 'vitest';
import type { KeyLike } from './keys';
import { decideKey, type KittyInput } from './keyhandler';

const key = (k: string, code: string, keyCode: number, mods: Partial<KeyLike> = {}): KeyLike => ({
  type: 'keydown', key: k, code, keyCode, ctrlKey: false, shiftKey: false, altKey: false, metaKey: false, ...mods,
});

describe('decideKey: the order of the terminal key handler', () => {
  it('leaves Alt+F4 and Alt+Space to the OS before anything else looks at them', () => {
    expect(decideKey(key('F4', 'F4', 0x73, { altKey: true }), true, true)).toEqual({ do: 'os' });
    expect(decideKey(key(' ', 'Space', 0x20, { altKey: true }), false, true)).toEqual({ do: 'os' });
    expect(decideKey(key('F4', 'F4', 0x73, { altKey: true }), false, false)).toEqual({ do: 'os' });
  });

  it('copies on Ctrl+C with a selection instead of sending it', () => {
    expect(decideKey(key('c', 'KeyC', 0x43, { ctrlKey: true }), true, true)).toEqual({ do: 'copy' });
  });

  it('sends Ctrl+C as its key record when nothing is selected', () => {
    expect(decideKey(key('c', 'KeyC', 0x43, { ctrlKey: true }), false, true)).toEqual({
      do: 'send', data: '\x1b[67;46;3;1;8;1_\x1b[67;46;3;0;8;1_',
    });
  });

  it('pastes on Ctrl+V and Shift+Insert rather than sending their key records', () => {
    expect(decideKey(key('v', 'KeyV', 0x56, { ctrlKey: true }), false, true)).toEqual({ do: 'paste' });
    expect(decideKey(key('Insert', 'Insert', 0x2d, { shiftKey: true }), true, true)).toEqual({ do: 'paste' });
  });

  it('sends Shift+Enter and Ctrl+Break as key records', () => {
    expect(decideKey(key('Enter', 'Enter', 0x0d, { shiftKey: true }), false, true)).toEqual({
      do: 'send', data: '\x1b[13;28;13;1;16;1_\x1b[13;28;13;0;16;1_',
    });
    expect(decideKey(key('Cancel', 'Pause', 3, { ctrlKey: true }), false, true)).toEqual({
      do: 'send', data: '\x1b[3;70;3;1;264;1_\x1b[3;70;3;0;264;1_',
    });
  });

  it('gives text, key-ups, and every key outside win32-input-mode to xterm.js', () => {
    expect(decideKey(key('a', 'KeyA', 0x41), false, true)).toEqual({ do: 'xterm' });
    expect(decideKey({ ...key('Enter', 'Enter', 0x0d), type: 'keyup' }, false, true)).toEqual({ do: 'xterm' });
    expect(decideKey(key('Enter', 'Enter', 0x0d, { shiftKey: true }), false, false)).toEqual({ do: 'xterm' });
    expect(decideKey(key('c', 'KeyC', 0x43, { ctrlKey: true }), false, false)).toEqual({ do: 'xterm' });
  });

  it('still copies and pastes outside win32-input-mode', () => {
    expect(decideKey(key('c', 'KeyC', 0x43, { ctrlKey: true }), true, false)).toEqual({ do: 'copy' });
    expect(decideKey(key('v', 'KeyV', 0x56, { ctrlKey: true }), false, false)).toEqual({ do: 'paste' });
  });
});

describe('decideKey with kitty flags set (WT: kitty takes precedence over win32-input-mode)', () => {
  const up = (k: KeyLike): KeyLike => ({ ...k, type: 'keyup' });
  const kitty = (flags: number, more: Partial<KittyInput> = {}): KittyInput => ({ flags, cursorKeys: false, layoutMap: null, ...more });
  const claude = kitty(5); // Claude Code 2.1: CSI > 5 u (disambiguate | alternate keys)
  const ENTER = key('Enter', 'Enter', 0x0d);
  const send = (data: string) => ({ do: 'send', data });

  it('sends Shift+Enter as CSI 13;2u, raw, and plain Enter as CR', () => {
    expect(decideKey({ ...ENTER, shiftKey: true }, false, true, claude)).toEqual(send('\x1b[13;2u'));
    expect(decideKey(ENTER, false, true, claude)).toEqual(send('\r'));
  });

  it('sends Ctrl+C as CSI 99;5u when nothing is selected, and still copies a selection', () => {
    const C = key('c', 'KeyC', 0x43, { ctrlKey: true });
    expect(decideKey(C, false, true, claude)).toEqual(send('\x1b[99;5u'));
    expect(decideKey(C, true, true, claude)).toEqual({ do: 'copy' });
  });

  it('sends Esc as CSI 27u and a keypad digit as its kitty key code', () => {
    expect(decideKey(key('Escape', 'Escape', 0x1b), false, true, claude)).toEqual(send('\x1b[27u'));
    expect(decideKey(key('5', 'Numpad5', 0x65), false, true, claude)).toEqual(send('\x1b[57404u'));
  });

  it('reports the base layout key of a non-US layout (alternate keys): German Ctrl+Z is on the US Y key', () => {
    const z = key('z', 'KeyY', 0x5a, { ctrlKey: true });
    expect(decideKey(z, false, true, kitty(5, { layoutMap: new Map([['KeyY', 'z']]) }))).toEqual(send('\x1b[122::121;5u'));
  });

  it('leaves text, IME composition and dead keys to xterm.js unless flag 8 asks for every key', () => {
    expect(decideKey(key('a', 'KeyA', 0x41), false, true, claude)).toEqual({ do: 'xterm' });
    expect(decideKey(key('A', 'KeyA', 0x41, { shiftKey: true }), false, true, claude)).toEqual({ do: 'xterm' });
    expect(decideKey(key('@', 'KeyQ', 0x51, { ctrlKey: true, altKey: true }), false, true, claude)).toEqual({ do: 'xterm' }); // AltGr
    expect(decideKey(key('Process', 'KeyA', 229), false, true, claude)).toEqual({ do: 'xterm' });
    expect(decideKey(key('Dead', 'BracketLeft', 0xdb), false, true, claude)).toEqual({ do: 'xterm' });
    expect(decideKey(key('a', 'KeyA', 0x41), false, true, kitty(8))).toEqual(send('\x1b[97u'));
  });

  it('sends nothing, and keeps the key from the browser, for a modifier press without flag 8', () => {
    expect(decideKey(key('Shift', 'ShiftLeft', 0x10, { shiftKey: true }), false, true, claude)).toEqual({ do: 'none' });
    expect(decideKey(key('Shift', 'ShiftRight', 0x10, { shiftKey: true }), false, true, kitty(8))).toEqual(send('\x1b[57447;2u'));
    expect(decideKey(key('Control', 'ControlRight', 0x11, { ctrlKey: true }), false, true, kitty(8))).toEqual(send('\x1b[57448;5u'));
  });

  it('sends key releases, on the real key-up, only with flag 2 (event types)', () => {
    const esc = key('Escape', 'Escape', 0x1b);
    expect(decideKey(up(esc), false, true, claude)).toEqual({ do: 'xterm' });
    expect(decideKey(up(esc), false, true, kitty(1 | 2))).toEqual(send('\x1b[27;1:3u'));
    // A text key's press goes to xterm.js; its release is still reported.
    expect(decideKey(key('a', 'KeyA', 0x41), false, true, kitty(1 | 2))).toEqual({ do: 'xterm' });
    expect(decideKey(up(key('a', 'KeyA', 0x41)), false, true, kitty(1 | 2))).toEqual(send('\x1b[97;1:3u'));
    // An auto-repeat is a repeat event.
    expect(decideKey({ ...esc, repeat: true } as KeyLike, false, true, kitty(1 | 2))).toEqual(send('\x1b[27;1:2u'));
  });

  it('sends Ctrl+Break as WT does under kitty: CSI 3;5u (ToUnicodeEx gives VK_CANCEL ^C), no CTRL_BREAK_EVENT', () => {
    expect(decideKey(key('Cancel', 'Pause', 0x03, { ctrlKey: true }), false, true, claude)).toEqual(send('\x1b[3;5u'));
  });

  it('follows DECCKM where no kitty flag decides', () => {
    const upArrow = key('ArrowUp', 'ArrowUp', 0x26);
    expect(decideKey(upArrow, false, true, kitty(4, { cursorKeys: true }))).toEqual(send('\x1bOA'));
    expect(decideKey(upArrow, false, true, kitty(4, { cursorKeys: false }))).toEqual(send('\x1b[A'));
  });

  it('keeps the OS keys, and the win32 encoder when the flags are 0', () => {
    expect(decideKey(key('F4', 'F4', 0x73, { altKey: true }), false, true, claude)).toEqual({ do: 'os' });
    expect(decideKey({ ...ENTER, shiftKey: true }, false, true, kitty(0))).toEqual(send('\x1b[13;28;13;1;16;1_\x1b[13;28;13;0;16;1_'));
    expect(decideKey({ ...ENTER, shiftKey: true }, false, true, null)).toEqual(send('\x1b[13;28;13;1;16;1_\x1b[13;28;13;0;16;1_'));
  });
});
