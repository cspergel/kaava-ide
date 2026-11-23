import { describe, expect, it } from 'vitest';
import type { KeyLike } from './keys';
import { decideKey } from './keyhandler';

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
