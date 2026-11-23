import { describe, expect, it } from 'vitest';
import { KEYS, clipboardAction, encodeKey, filterPaste, leaveToOs, type KeyLike } from './keys';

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
  it('copies on Ctrl+Shift+C only with a selection; otherwise the key goes to the app', () => {
    // WT: CopySelectionToClipboard returns false with no selection, so the binding is Handled(false).
    expect(clipboardAction({ ...C, key: 'C', ctrlKey: true, shiftKey: true }, true)).toBe('copy');
    expect(clipboardAction({ ...C, key: 'C', ctrlKey: true, shiftKey: true }, false)).toBe('passthrough');
  });
  it('matches bindings by virtual key, as WT does, so non-Latin layouts copy and paste too', () => {
    expect(clipboardAction(key('с', 'KeyC', 0x43, ctrl), true)).toBe('copy'); // Russian: KeyC types U+0441
    expect(clipboardAction(key('с', 'KeyC', 0x43, ctrl), false)).toBe('passthrough');
    expect(clipboardAction(key('м', 'KeyV', 0x56, ctrl), false)).toBe('paste'); // Russian: KeyV types U+043C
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
  it('leaves Ctrl+Shift+Insert to the app: WT binds only ctrl+insert and shift+insert', () => {
    // microsoft/terminal src/cascadia/TerminalSettingsModel/defaults.json has no ctrl+shift+insert.
    const ins = key('Insert', 'Insert', 0x2d, { ctrlKey: true, shiftKey: true });
    expect(clipboardAction(ins, true)).toBe('passthrough');
    expect(clipboardAction(ins, false)).toBe('passthrough');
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
const SHIFT = 0x10, LCTRL = 0x08, LALT = 0x02, RALT = 0x01, ENHANCED = 0x100;
const NUMLOCK = 0x20, SCROLLLOCK = 0x40, CAPSLOCK = 0x80;
const mods = (on: string[]) => ({ getModifierState: (k: string) => on.includes(k) });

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
  it('Ctrl+letter carries the control character on non-Latin layouts too (from the virtual key)', () => {
    // conhost does the same: _makeCtrlChar(key.virtualKey) in microsoft/terminal terminalInput.cpp.
    expect(encodeKey(key('с', 'KeyC', 0x43, ctrl), true)).toBe(rec(0x43, 0x2e, 3, LCTRL)); // Russian, U+0441
    expect(encodeKey(key('С', 'KeyC', 0x43, { ctrlKey: true, shiftKey: true }), true)).toBe(rec(0x43, 0x2e, 3, LCTRL | SHIFT));
    expect(encodeKey(key('ζ', 'KeyZ', 0x5a, ctrl), true)).toBe(rec(0x5a, 0x2c, 0x1a, LCTRL)); // Greek, U+03B6
    expect(encodeKey(key('ד', 'KeyS', 0x53, ctrl), true)).toBe(rec(0x53, 0x1f, 0x13, LCTRL)); // Hebrew, U+05D3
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
    expect(encodeKey({ ...enter, ...mods(['CapsLock', 'NumLock']) }, true)).toBe(rec(0x0d, 0x1c, 13, CAPSLOCK | NUMLOCK));
    expect(encodeKey({ ...enter, ...mods(['NumLock']) }, true)).toBe(rec(0x0d, 0x1c, 13, NUMLOCK));
    expect(encodeKey({ ...enter, ...mods(['CapsLock']) }, true)).toBe(rec(0x0d, 0x1c, 13, CAPSLOCK));
    expect(encodeKey({ ...enter, ...mods(['ScrollLock']) }, true)).toBe(rec(0x0d, 0x1c, 13, SCROLLLOCK));
  });
  it('Ctrl+Alt is AltGr only when it types a character; real Ctrl+Alt+letter is a key record', () => {
    // US layout: Ctrl+Alt+A types nothing, and WT sends VK_A with LEFT_CTRL|LEFT_ALT and no character.
    expect(encodeKey(key('a', 'KeyA', 0x41, { ctrlKey: true, altKey: true, ...mods([]) }), true)).toBe(rec(0x41, 0x1e, 0, 0x0a));
    expect(encodeKey(key('7', 'Digit7', 0x37, { ctrlKey: true, altKey: true, ...mods([]) }), true)).toBe(rec(0x37, 0x08, 0, 0x0a));
    // German AltGr+Q types '@': text for xterm, from the AltGr key or from left Ctrl+Alt (Windows treats both alike).
    expect(encodeKey(key('@', 'KeyQ', 0x51, { ctrlKey: true, altKey: true, ...mods(['AltGraph']) }), true)).toBeNull();
    expect(encodeKey(key('@', 'KeyQ', 0x51, { ctrlKey: true, altKey: true, ...mods([]) }), true)).toBeNull();
    // German AltGr+A types nothing: WT sends VK_A with AltGr's state, LEFT_CTRL|RIGHT_ALT.
    expect(encodeKey(key('a', 'KeyA', 0x41, { ctrlKey: true, altKey: true, ...mods(['AltGraph']) }), true)).toBe(rec(0x41, 0x1e, 0, LCTRL | RALT));
  });
  it('sends no record without a virtual key or scan code, as WT drops them (Terminal::SendKeyEvent)', () => {
    expect(encodeKey(key('Unidentified', '', 0), true)).toBeNull();
    expect(encodeKey(key('Unidentified', '', 0xff), true)).toBeNull();
    expect(encodeKey(key('Unidentified', 'KeyA', 0xff, ctrl), true)).toBeNull(); // vk >= 0xff, GH#7064
    expect(encodeKey(key('AudioVolumeUp', 'AudioVolumeUp', 0xaf), true)).toBeNull(); // no scan code known
    expect(encodeKey(key('MediaPlayPause', 'MediaPlayPause', 0xb3), true)).toBeNull();
    expect(encodeKey(key('F13', 'F13', 0x7c), true)).toBeNull();
    expect(encodeKey(key('Unidentified', 'KeyA', 0, ctrl), true)).toBe(rec(0x41, 0x1e, 1, LCTRL)); // the table supplies both
  });
  it('leaves Alt+F4 and Alt+Space to the OS (WT binds them to closeWindow and openSystemMenu)', () => {
    const f4 = key('F4', 'F4', 0x73, alt);
    const space = key(' ', 'Space', 0x20, alt);
    expect(encodeKey(f4, true)).toBeNull();
    expect(encodeKey(space, true)).toBeNull();
    expect(leaveToOs(f4)).toBe(true);
    expect(leaveToOs(space)).toBe(true);
    expect(leaveToOs({ ...f4, type: 'keyup' })).toBe(true);
    // Only the exact chords are bound; the rest go to the app.
    expect(leaveToOs(key('F4', 'F4', 0x73))).toBe(false);
    expect(leaveToOs(key('F4', 'F4', 0x73, { altKey: true, shiftKey: true }))).toBe(false);
    expect(leaveToOs(key('F4', 'F4', 0x73, { altKey: true, ctrlKey: true }))).toBe(false);
    expect(leaveToOs(key('F5', 'F5', 0x74, alt))).toBe(false);
    expect(leaveToOs(key('x', 'KeyX', 0x58, alt))).toBe(false);
    expect(encodeKey(key('F4', 'F4', 0x73, { altKey: true, shiftKey: true }), true)).toBe(rec(0x73, 0x3e, 0, LALT | SHIFT));
    expect(encodeKey(key('F4', 'F4', 0x73), true)).toBe(rec(0x73, 0x3e, 0, 0));
  });
  it('Ctrl+Shift+C and Ctrl+Shift+Insert reach the app as key records when not copying', () => {
    expect(encodeKey(key('C', 'KeyC', 0x43, { ctrlKey: true, shiftKey: true }), true)).toBe(rec(0x43, 0x2e, 3, LCTRL | SHIFT));
    expect(encodeKey(key('Insert', 'Insert', 0x2d, { ctrlKey: true, shiftKey: true }), true)).toBe(rec(0x2d, 0x52, 0, LCTRL | SHIFT | ENHANCED));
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

// Pause and Ctrl+Break, as WebView2 (Chromium) reports them on Windows. Ctrl+Pause makes the keyboard
// send E0 46 (Break), which Windows reports as VK_CANCEL (0x03) with scan code 0x46 and the extended
// flag (MapVirtualKeyW(VK_CANCEL, MAPVK_VK_TO_VSC_EX) is 0xE046 on this machine). Chromium maps that
// scan code to code "Pause" (kCtrlPauseScanCode 0xE046 -> kPauseScanCode 0x0045,
// ui/events/keycodes/keyboard_code_conversion_win.cc). Plain Pause is VK_PAUSE (0x13) with lParam
// scan code 0x45, not extended. WT sends the record built from what Windows reported, with uChar from
// ToUnicodeEx: 0x03 for VK_CANCEL alone or with Ctrl, nothing with Ctrl+Shift or Ctrl+Alt (checked
// on this machine's US layout), nothing for VK_PAUSE. conhost raises CTRL_BREAK_EVENT for a key-down
// whose VK is VK_CANCEL with Ctrl and without Alt (HandleGenericKeyEvent, src/host/input.cpp).
describe('encodeKey: Pause and Ctrl+Break', () => {
  it('Ctrl+Break is VK_CANCEL, scan code 0x46, enhanced, with ^C as its character', () => {
    expect(encodeKey(key('Cancel', 'Pause', 3, ctrl), true)).toBe('\x1b[3;70;3;1;264;1_\x1b[3;70;3;0;264;1_');
  });
  it('Ctrl+Break keeps the other modifiers; with Shift it has no character', () => {
    expect(encodeKey(key('Cancel', 'Pause', 3, { ctrlKey: true, shiftKey: true }), true)).toBe('\x1b[3;70;0;1;280;1_\x1b[3;70;0;0;280;1_');
  });
  it('Ctrl+Break is recognised by its virtual key even without a code', () => {
    expect(encodeKey(key('Cancel', '', 3, ctrl), true)).toBe('\x1b[3;70;3;1;264;1_\x1b[3;70;3;0;264;1_');
  });
  it('Pause is VK_PAUSE, scan code 0x45, not enhanced, with no character', () => {
    expect(encodeKey(key('Pause', 'Pause', 0x13), true)).toBe('\x1b[19;69;0;1;0;1_\x1b[19;69;0;0;0;1_');
    expect(encodeKey(key('Pause', 'Pause', 0x13, shift), true)).toBe('\x1b[19;69;0;1;16;1_\x1b[19;69;0;0;16;1_');
  });
  it('Pause and Ctrl+Break are not clipboard keys and are not left to the OS', () => {
    expect(clipboardAction(key('Cancel', 'Pause', 3, ctrl), true)).toBe('passthrough');
    expect(leaveToOs(key('Cancel', 'Pause', 3, ctrl))).toBe(false);
    expect(leaveToOs(key('Pause', 'Pause', 0x13))).toBe(false);
  });
});

// Set-1 scan codes are the "Scan 1 Make" column of Microsoft's table in Keyboard Input Overview >
// Scan Codes (learn.microsoft.com/windows/win32/inputdev/about-keyboard-input#scan-codes). A 0xE0xx
// code is its low byte plus the enhanced-key flag. Virtual keys are winuser.h's VK_* values
// (learn.microsoft.com/windows/win32/inputdev/virtual-key-codes). Typed out from those pages in
// keyboard-row order, not read from the KEYS table. Pause is the exception: its make code is
// E1 1D 45, and Windows reports it in a key message as scan code 0x45, not extended (Chromium's
// kPauseScanCode, ui/events/keycodes/keyboard_code_conversion_win.cc), which WT passes on.
const E = true;
const SCAN_SET_1: Record<string, [vk: number, sc: number, enhanced?: boolean]> = {
  Escape: [0x1b, 0x01], F1: [0x70, 0x3b], F2: [0x71, 0x3c], F3: [0x72, 0x3d], F4: [0x73, 0x3e],
  F5: [0x74, 0x3f], F6: [0x75, 0x40], F7: [0x76, 0x41], F8: [0x77, 0x42], F9: [0x78, 0x43],
  F10: [0x79, 0x44], F11: [0x7a, 0x57], F12: [0x7b, 0x58],
  Backquote: [0xc0, 0x29], Digit1: [0x31, 0x02], Digit2: [0x32, 0x03], Digit3: [0x33, 0x04],
  Digit4: [0x34, 0x05], Digit5: [0x35, 0x06], Digit6: [0x36, 0x07], Digit7: [0x37, 0x08],
  Digit8: [0x38, 0x09], Digit9: [0x39, 0x0a], Digit0: [0x30, 0x0b], Minus: [0xbd, 0x0c],
  Equal: [0xbb, 0x0d], Backspace: [0x08, 0x0e],
  Tab: [0x09, 0x0f], KeyQ: [0x51, 0x10], KeyW: [0x57, 0x11], KeyE: [0x45, 0x12], KeyR: [0x52, 0x13],
  KeyT: [0x54, 0x14], KeyY: [0x59, 0x15], KeyU: [0x55, 0x16], KeyI: [0x49, 0x17], KeyO: [0x4f, 0x18],
  KeyP: [0x50, 0x19], BracketLeft: [0xdb, 0x1a], BracketRight: [0xdd, 0x1b], Backslash: [0xdc, 0x2b],
  KeyA: [0x41, 0x1e], KeyS: [0x53, 0x1f], KeyD: [0x44, 0x20], KeyF: [0x46, 0x21], KeyG: [0x47, 0x22],
  KeyH: [0x48, 0x23], KeyJ: [0x4a, 0x24], KeyK: [0x4b, 0x25], KeyL: [0x4c, 0x26], Semicolon: [0xba, 0x27],
  Quote: [0xde, 0x28], Enter: [0x0d, 0x1c],
  IntlBackslash: [0xe2, 0x56], KeyZ: [0x5a, 0x2c], KeyX: [0x58, 0x2d], KeyC: [0x43, 0x2e], KeyV: [0x56, 0x2f],
  KeyB: [0x42, 0x30], KeyN: [0x4e, 0x31], KeyM: [0x4d, 0x32], Comma: [0xbc, 0x33], Period: [0xbe, 0x34],
  Slash: [0xbf, 0x35],
  Space: [0x20, 0x39], ContextMenu: [0x5d, 0x5d, E], Pause: [0x13, 0x45],
  Insert: [0x2d, 0x52, E], Home: [0x24, 0x47, E], PageUp: [0x21, 0x49, E],
  Delete: [0x2e, 0x53, E], End: [0x23, 0x4f, E], PageDown: [0x22, 0x51, E],
  ArrowUp: [0x26, 0x48, E], ArrowLeft: [0x25, 0x4b, E], ArrowDown: [0x28, 0x50, E], ArrowRight: [0x27, 0x4d, E],
  NumpadDivide: [0x6f, 0x35, E], NumpadMultiply: [0x6a, 0x37], NumpadSubtract: [0x6d, 0x4a],
  Numpad7: [0x67, 0x47], Numpad8: [0x68, 0x48], Numpad9: [0x69, 0x49], NumpadAdd: [0x6b, 0x4e],
  Numpad4: [0x64, 0x4b], Numpad5: [0x65, 0x4c], Numpad6: [0x66, 0x4d],
  Numpad1: [0x61, 0x4f], Numpad2: [0x62, 0x50], Numpad3: [0x63, 0x51], NumpadEnter: [0x0d, 0x1c, E],
  Numpad0: [0x60, 0x52], NumpadDecimal: [0x6e, 0x53],
};

describe('key table (Windows set-1 scan codes)', () => {
  it('knows exactly the keys of the reference table', () => {
    expect(Object.keys(KEYS).sort()).toEqual(Object.keys(SCAN_SET_1).sort());
  });
  it.each(Object.entries(SCAN_SET_1))('%s has its Windows virtual key, scan code and enhanced flag', (code, [vk, sc, enhanced]) => {
    // keyCode 0 makes the encoder take the virtual key from its table as well.
    expect(encodeKey(key('Unidentified', code, 0), true)).toBe(rec(vk, sc, 0, enhanced ? ENHANCED : 0));
  });
});
