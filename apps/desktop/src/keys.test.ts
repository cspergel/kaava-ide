import { describe, expect, it } from 'vitest';
import { clipboardAction, encodeKey, filterPaste, type KeyLike } from './keys';

describe('filterPaste (Windows Terminal FilterStringForPaste)', () => {
  it('turns CRLF and LF into CR, keeping lone CRs', () => {
    expect(filterPaste('a\r\nb\nc\rd')).toBe('a\rb\rc\rd');
    expect(filterPaste('\n\n')).toBe('\r\r');
  });
  it('removes C0 controls except tab and newlines, DEL and C1 controls, so a paste cannot end bracketed paste', () => {
    expect(filterPaste('x\x1b[201~rm -rf\x03\x7f\x9b\x85\x0b\x0c\x00y')).toBe('x[201~rm -rfy');
    expect(filterPaste('a\tb')).toBe('a\tb');
  });
  it('keeps ordinary Unicode, including astral characters', () => {
    expect(filterPaste('é → 😀 ▒')).toBe('é → 😀 ▒');
  });
});

/** A keydown as WebView2 reports it on Windows: `keyCode` is the Windows virtual-key code. */
const key = (k: string, code: string, keyCode: number, mods: Partial<KeyLike> = {}): KeyLike => ({
  type: 'keydown', key: k, code, keyCode, ctrlKey: false, shiftKey: false, altKey: false, metaKey: false, ...mods,
});
const ctrl = { ctrlKey: true };
const shift = { shiftKey: true };
const alt = { altKey: true };

const C = key('c', 'KeyC', 0x43);
const V = key('v', 'KeyV', 0x56);

describe('clipboardAction (Windows Terminal default bindings)', () => {
  it('passes Ctrl+C through when nothing is selected (the interrupt must reach Claude)', () => {
    expect(clipboardAction({ ...C, ...ctrl }, false)).toBe('passthrough');
  });
  it('copies on Ctrl+C when text is selected', () => {
    expect(clipboardAction({ ...C, ...ctrl }, true)).toBe('copy');
  });
  it('always copies on Ctrl+Shift+C', () => {
    expect(clipboardAction({ ...C, key: 'C', ctrlKey: true, shiftKey: true }, false)).toBe('copy');
  });
  it('pastes on Ctrl+V and Ctrl+Shift+V', () => {
    expect(clipboardAction({ ...V, ...ctrl }, false)).toBe('paste');
    expect(clipboardAction({ ...V, key: 'V', ctrlKey: true, shiftKey: true }, false)).toBe('paste');
  });
  it('copies on Ctrl+Insert only with a selection, and pastes on Shift+Insert', () => {
    const ins = key('Insert', 'Insert', 0x2d);
    expect(clipboardAction({ ...ins, ...ctrl }, true)).toBe('copy');
    expect(clipboardAction({ ...ins, ...ctrl }, false)).toBe('passthrough');
    expect(clipboardAction({ ...ins, ...shift }, false)).toBe('paste');
    expect(clipboardAction(ins, true)).toBe('passthrough');
  });
  it('never intercepts Ctrl+Alt (AltGr on many layouts)', () => {
    expect(clipboardAction({ ...V, ctrlKey: true, altKey: true }, false)).toBe('passthrough');
    expect(clipboardAction({ ...C, ctrlKey: true, altKey: true }, true)).toBe('passthrough');
  });
  it('ignores key-up events and unmodified letters', () => {
    expect(clipboardAction({ ...V, ...ctrl, type: 'keyup' }, false)).toBe('passthrough');
    expect(clipboardAction(V, true)).toBe('passthrough');
  });
});

// Expected bytes are Windows Terminal's win32-input-mode records, `CSI Vk;Sc;Uc;Kd;Cs;Rc _`
// (microsoft/terminal doc/specs/#4999), key-down then key-up. Vk/Sc/Uc/Cs are the values Windows
// itself reports for the physical key (VK_*, set-1 scan code, the character, the control-key state).
const rec = (vk: number, sc: number, uc: number, cs: number) =>
  `\x1b[${vk};${sc};${uc};1;${cs};1_\x1b[${vk};${sc};${uc};0;${cs};1_`;
const SHIFT = 0x10, LCTRL = 0x08, LALT = 0x02, ENHANCED = 0x100;

describe('encodeKey in win32-input-mode (what Windows Terminal sends to ConPTY)', () => {
  const enter = key('Enter', 'Enter', 0x0d);
  it('Shift+Enter keeps its Shift (Claude Code newline; PSReadLine AddLine)', () => {
    expect(encodeKey({ ...enter, ...shift }, true)).toBe(rec(0x0d, 0x1c, 13, SHIFT));
  });
  it('Enter, Ctrl+Enter (LF) and the numpad Enter (an enhanced key)', () => {
    expect(encodeKey(enter, true)).toBe(rec(0x0d, 0x1c, 13, 0));
    expect(encodeKey({ ...enter, ...ctrl }, true)).toBe(rec(0x0d, 0x1c, 10, LCTRL));
    expect(encodeKey(key('Enter', 'NumpadEnter', 0x0d), true)).toBe(rec(0x0d, 0x1c, 13, ENHANCED));
  });
  it('Esc is an unambiguous key record, never a bare ESC byte', () => {
    expect(encodeKey(key('Escape', 'Escape', 0x1b), true)).toBe(rec(0x1b, 0x01, 27, 0));
  });
  it('Ctrl+C is VK_C with ^C as its character (ConPTY raises CTRL_C_EVENT from it)', () => {
    expect(encodeKey({ ...C, ...ctrl }, true)).toBe(rec(0x43, 0x2e, 3, LCTRL));
  });
  it('Ctrl+letter with Shift still carries the control character', () => {
    expect(encodeKey({ ...key('A', 'KeyA', 0x41), ctrlKey: true, shiftKey: true }, true)).toBe(rec(0x41, 0x1e, 1, LCTRL | SHIFT));
  });
  it('Ctrl+punctuation carries the C0 character Windows assigns, or none', () => {
    expect(encodeKey({ ...key('[', 'BracketLeft', 0xdb), ...ctrl }, true)).toBe(rec(0xdb, 0x1a, 0x1b, LCTRL));
    expect(encodeKey({ ...key('\\', 'Backslash', 0xdc), ...ctrl }, true)).toBe(rec(0xdc, 0x2b, 0x1c, LCTRL));
    expect(encodeKey({ ...key(']', 'BracketRight', 0xdd), ...ctrl }, true)).toBe(rec(0xdd, 0x1b, 0x1d, LCTRL));
    expect(encodeKey({ ...key('@', 'Digit2', 0x32), ctrlKey: true, shiftKey: true }, true)).toBe(rec(0x32, 0x03, 0, LCTRL | SHIFT));
    expect(encodeKey({ ...key('^', 'Digit6', 0x36), ctrlKey: true, shiftKey: true }, true)).toBe(rec(0x36, 0x07, 0x1e, LCTRL | SHIFT));
    expect(encodeKey({ ...key('_', 'Minus', 0xbd), ctrlKey: true, shiftKey: true }, true)).toBe(rec(0xbd, 0x0c, 0x1f, LCTRL | SHIFT));
    expect(encodeKey({ ...key('1', 'Digit1', 0x31), ...ctrl }, true)).toBe(rec(0x31, 0x02, 0, LCTRL));
  });
  it('Alt+key keeps the typed character and LEFT_ALT, including VT introducers like Alt+[', () => {
    expect(encodeKey({ ...key('x', 'KeyX', 0x58), ...alt }, true)).toBe(rec(0x58, 0x2d, 0x78, LALT));
    expect(encodeKey({ ...key('X', 'KeyX', 0x58), altKey: true, shiftKey: true }, true)).toBe(rec(0x58, 0x2d, 0x58, LALT | SHIFT));
    expect(encodeKey({ ...key('[', 'BracketLeft', 0xdb), ...alt }, true)).toBe(rec(0xdb, 0x1a, 0x5b, LALT));
    expect(encodeKey({ ...key('v', 'KeyV', 0x56), ...alt }, true)).toBe(rec(0x56, 0x2f, 0x76, LALT)); // Claude: paste image
  });
  it('Backspace is ^H, Ctrl+Backspace is DEL (delete word), Alt+Backspace keeps Alt', () => {
    const bs = key('Backspace', 'Backspace', 0x08);
    expect(encodeKey(bs, true)).toBe(rec(0x08, 0x0e, 0x08, 0));
    expect(encodeKey({ ...bs, ...ctrl }, true)).toBe(rec(0x08, 0x0e, 0x7f, LCTRL));
    expect(encodeKey({ ...bs, ...alt }, true)).toBe(rec(0x08, 0x0e, 0x08, LALT));
  });
  it('function keys carry no character and keep their modifiers', () => {
    expect(encodeKey(key('F1', 'F1', 0x70), true)).toBe(rec(0x70, 0x3b, 0, 0));
    expect(encodeKey({ ...key('F5', 'F5', 0x74), ...shift }, true)).toBe(rec(0x74, 0x3f, 0, SHIFT));
    expect(encodeKey({ ...key('F10', 'F10', 0x79), ...ctrl }, true)).toBe(rec(0x79, 0x44, 0, LCTRL));
    expect(encodeKey(key('F12', 'F12', 0x7b), true)).toBe(rec(0x7b, 0x58, 0, 0));
  });
  it('navigation keys are enhanced keys', () => {
    expect(encodeKey(key('ArrowUp', 'ArrowUp', 0x26), true)).toBe(rec(0x26, 0x48, 0, ENHANCED));
    expect(encodeKey({ ...key('ArrowLeft', 'ArrowLeft', 0x25), ...ctrl }, true)).toBe(rec(0x25, 0x4b, 0, LCTRL | ENHANCED));
    expect(encodeKey(key('Delete', 'Delete', 0x2e), true)).toBe(rec(0x2e, 0x53, 0, ENHANCED));
    expect(encodeKey(key('PageDown', 'PageDown', 0x22), true)).toBe(rec(0x22, 0x51, 0, ENHANCED));
  });
  it('Tab and Shift+Tab; Ctrl+Space keeps Ctrl on the space bar (PSReadLine MenuComplete)', () => {
    const tab = key('Tab', 'Tab', 0x09);
    expect(encodeKey(tab, true)).toBe(rec(0x09, 0x0f, 9, 0));
    expect(encodeKey({ ...tab, ...shift }, true)).toBe(rec(0x09, 0x0f, 9, SHIFT));
    expect(encodeKey({ ...key(' ', 'Space', 0x20), ...ctrl }, true)).toBe(rec(0x20, 0x39, 32, LCTRL));
  });
  it('reports lock-key state as Windows does', () => {
    const locks = (on: string[]) => ({ getModifierState: (k: string) => on.includes(k) });
    expect(encodeKey({ ...enter, ...locks(['CapsLock', 'NumLock']) }, true)).toBe(rec(0x0d, 0x1c, 13, 0x80 | 0x20));
    expect(encodeKey({ ...enter, ...locks(['ScrollLock']) }, true)).toBe(rec(0x0d, 0x1c, 13, 0x40));
  });
  it('falls back to the code table when keyCode is missing', () => {
    expect(encodeKey({ ...key('Escape', 'Escape', 0) }, true)).toBe(rec(0x1b, 0x01, 27, 0));
  });
  it('leaves text, IME, dead keys, AltGr and modifier-only presses to xterm', () => {
    expect(encodeKey(key('a', 'KeyA', 0x41), true)).toBeNull();
    expect(encodeKey({ ...key('A', 'KeyA', 0x41), ...shift }, true)).toBeNull();
    expect(encodeKey(key(' ', 'Space', 0x20), true)).toBeNull();
    expect(encodeKey(key('é', 'KeyE', 0x45), true)).toBeNull();
    expect(encodeKey({ ...key('@', 'KeyQ', 0x51), ctrlKey: true, altKey: true }, true)).toBeNull(); // AltGr+Q (German)
    expect(encodeKey(key('Dead', 'BracketLeft', 0xdb), true)).toBeNull();
    expect(encodeKey(key('Process', 'KeyA', 229), true)).toBeNull();
    expect(encodeKey({ ...key('a', 'KeyA', 0x41), ...ctrl, isComposing: true }, true)).toBeNull();
    expect(encodeKey({ ...key('Shift', 'ShiftLeft', 0x10), ...shift }, true)).toBeNull();
    expect(encodeKey({ ...key('Control', 'ControlLeft', 0x11), ...ctrl }, true)).toBeNull();
    expect(encodeKey({ ...key('Meta', 'MetaLeft', 0x5b), metaKey: true }, true)).toBeNull();
    expect(encodeKey({ ...C, metaKey: true }, true)).toBeNull();
  });
  it('sends nothing extra on key-up: the down/up pair went out on key-down', () => {
    expect(encodeKey({ ...enter, ...shift, type: 'keyup' }, true)).toBeNull();
  });
  it('leaves everything to xterm when the session has not enabled win32-input-mode', () => {
    expect(encodeKey({ ...enter, ...shift }, false)).toBeNull();
    expect(encodeKey(key('Escape', 'Escape', 0x1b), false)).toBeNull();
  });
});
