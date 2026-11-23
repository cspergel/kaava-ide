import { describe, expect, it } from 'vitest';
import { INVALID, encodeKitty, type KittyKey, type Layout } from './kitty';

// Mirrors microsoft/terminal src/terminal/adapter/ut_adapter/kittyKeyboardProtocol.cpp (Windows
// Terminal 1.25): the same inputs (virtual key, scan code, character, control key state) and the
// same expected output, copied as literals. Its tests run under the French (Standard, AZERTY)
// layout, 0001040c; `azerty` answers what ToUnicodeEx gives there for the keys they use.

const D = 1; // DisambiguateEscapeCodes
const E = 2; // ReportEventTypes
const A = 4; // ReportAlternateKeys
const K = 8; // ReportAllKeysAsEscapeCodes
const T = 16; // ReportAssociatedText

const RIGHT_ALT_PRESSED = 0x01;
const Alt = 0x02; // LEFT_ALT_PRESSED
const Ctrl = 0x08; // LEFT_CTRL_PRESSED
const Shift = 0x10;
const NUMLOCK_ON = 0x20;
const CAPSLOCK_ON = 0x80;
const ENHANCED_KEY = 0x100;

const VK = {
  BACK: 0x08, TAB: 0x09, CLEAR: 0x0c, RETURN: 0x0d, SHIFT: 0x10, CONTROL: 0x11, MENU: 0x12, PAUSE: 0x13, CAPITAL: 0x14,
  ESCAPE: 0x1b, PRIOR: 0x21, NEXT: 0x22, END: 0x23, HOME: 0x24, LEFT: 0x25, UP: 0x26, RIGHT: 0x27, DOWN: 0x28,
  SNAPSHOT: 0x2c, INSERT: 0x2d, DELETE: 0x2e, LWIN: 0x5b, RWIN: 0x5c, APPS: 0x5d,
  NUMPAD0: 0x60, NUMPAD5: 0x65, NUMPAD9: 0x69, MULTIPLY: 0x6a, ADD: 0x6b, SUBTRACT: 0x6d, DECIMAL: 0x6e, DIVIDE: 0x6f,
  F1: 0x70, F2: 0x71, F3: 0x72, F4: 0x73, F5: 0x74, F12: 0x7b, F13: 0x7c, F20: 0x83, F24: 0x87,
  NUMLOCK: 0x90, SCROLL: 0x91,
  VOLUME_MUTE: 0xad, VOLUME_DOWN: 0xae, VOLUME_UP: 0xaf, MEDIA_NEXT_TRACK: 0xb0, MEDIA_PREV_TRACK: 0xb1, MEDIA_STOP: 0xb2, MEDIA_PLAY_PAUSE: 0xb3,
  OEM_6: 0xdd,
  A: 0x41, B: 0x42, ONE: 0x31,
};

/** ToUnicodeEx under AZERTY for the keys the tests use; INVALID for a dead key or anything else. */
const azerty: Layout = (vk, state) => {
  const shift = (state & Shift) !== 0;
  const caps = (state & CAPSLOCK_ON) !== 0;
  const altGr = (state & Ctrl) !== 0 && (state & RIGHT_ALT_PRESSED) !== 0;
  const upper = shift !== caps;
  switch (vk) {
    case VK.A:
      return altGr ? (upper ? 0xc6 : 0xe6) : upper ? 0x41 : 0x61; // Æ æ A a
    case VK.B:
      return altGr ? INVALID : upper ? 0x42 : 0x62;
    case VK.ONE:
      return altGr ? INVALID : shift ? 0x31 : 0xe0; // 1 à
    default:
      return INVALID; // VK_OEM_6 is a dead key (¨ ^)
  }
};

type Case = [name: string, expected: string, flags: number, keyDown: boolean, vk: number, sc: number, ch: string | number, state: number];

const code = (ch: string | number): number => (typeof ch === 'number' ? ch : ch.codePointAt(0)!);
const key = (keyDown: boolean, vk: number, sc: number, ch: string | number, state: number, repeat = false): KittyKey => ({
  vk, sc, ch: code(ch), state, down: keyDown, repeat,
});

const CASES: Case[] = [
  // Core behavior: DisambiguateEscapeCodes (D)
  ['D Esc', '\x1b[27u', D, true, VK.ESCAPE, 1, 0, 0],
  ['D Ctrl+a', '\x1b[97;5u', D, true, VK.A, 0x10, 0, Ctrl],
  ['D Ctrl+Alt+a', 'æ', D, true, VK.A, 0x10, 'æ', Ctrl | Alt],
  ['D Shift+Alt+a', '\x1b[97;4u', D, true, VK.A, 0x10, 'A', Shift | Alt],
  ['D Shift+a', 'A', D, true, VK.A, 0x10, 'A', Shift],

  // Modifiers with AllKeys (K): all keys use CSI u
  ['K a', '\x1b[97u', K, true, VK.A, 0x10, 'a', 0],
  ['K Shift+a', '\x1b[97;2u', K, true, VK.A, 0x10, 'A', Shift],
  ['K Alt+a', '\x1b[97;3u', K, true, VK.A, 0x10, 'a', Alt],
  ['K Ctrl+a', '\x1b[97;5u', K, true, VK.A, 0x10, 0, Ctrl],
  ['K Shift+Alt+a', '\x1b[97;4u', K, true, VK.A, 0x10, 'A', Shift | Alt],
  ['K Shift+Ctrl+a', '\x1b[97;6u', K, true, VK.A, 0x10, 0, Shift | Ctrl],
  ['K Ctrl+Alt+a', '\x1b[230u', K, true, VK.A, 0x10, 'æ', Ctrl | Alt],
  ['K Shift+Ctrl+Alt+a', '\x1b[230;2u', K, true, VK.A, 0x10, 'Æ', Shift | Ctrl | Alt],
  ['K CapsLock+a', '\x1b[97;65u', K, true, VK.A, 0x10, 'A', CAPSLOCK_ON],
  ['K NumLock+a', '\x1b[97;129u', K, true, VK.A, 0x10, 'a', NUMLOCK_ON],
  ['K CapsLock+NumLock+a', '\x1b[97;193u', K, true, VK.A, 0x10, 'A', CAPSLOCK_ON | NUMLOCK_ON],
  ['K all mods', '\x1b[230;194u', K, true, VK.A, 0x10, 'Æ', Shift | Ctrl | Alt | CAPSLOCK_ON | NUMLOCK_ON],

  // Enter/Tab/Backspace: CSI u with K
  ['K Enter', '\x1b[13u', K, true, VK.RETURN, 0x1c, '\r', 0],
  ['K Tab', '\x1b[9u', K, true, VK.TAB, 0x0f, '\t', 0],
  ['K Backspace', '\x1b[127u', K, true, VK.BACK, 0x0e, '\b', 0],
  ['K Shift+Enter', '\x1b[13;2u', K, true, VK.RETURN, 0x1c, '\r', Shift],
  ['K Ctrl+Tab', '\x1b[9;5u', K, true, VK.TAB, 0x0f, '\t', Ctrl],
  ['K Alt+Backspace', '\x1b[127;3u', K, true, VK.BACK, 0x0e, '\b', Alt],
  ['K Shift+Tab', '\x1b[9;2u', K, true, VK.TAB, 0x0f, 0, Shift],

  // Event types (D|E, E|K): release sends ;1:3
  ['D|E Esc press', '\x1b[27u', D | E, true, VK.ESCAPE, 1, 0, 0],
  ['D|E Esc release', '\x1b[27;1:3u', D | E, false, VK.ESCAPE, 1, 0, 0],
  ['E|K a press', '\x1b[97u', E | K, true, VK.A, 0x10, 'a', 0],
  ['E|K a release', '\x1b[97;1:3u', E | K, false, VK.A, 0x10, 'a', 0],
  ['E|K Enter release', '\x1b[13;1:3u', E | K, false, VK.RETURN, 0x1c, '\r', 0],
  ['E|K Tab release', '\x1b[9;1:3u', E | K, false, VK.TAB, 0x0f, '\t', 0],
  ['E|K Backspace release', '\x1b[127;1:3u', E | K, false, VK.BACK, 0x0e, '\b', 0],
  ['D|E Shift+Esc press', '\x1b[27;2u', D | E, true, VK.ESCAPE, 1, 0, Shift],
  ['D|E Shift+Esc release', '\x1b[27;2:3u', D | E, false, VK.ESCAPE, 1, 0, Shift],

  // Keypad keys (D disambiguates, getting CSI u with PUA codes)
  ['D Numpad0', '\x1b[57399u', D, true, VK.NUMPAD0, 0x52, '0', 0],
  ['D Numpad5', '\x1b[57404u', D, true, VK.NUMPAD5, 0x4c, '5', 0],
  ['D Numpad9', '\x1b[57408u', D, true, VK.NUMPAD9, 0x49, '9', 0],
  ['D Numpad Decimal', '\x1b[57409u', D, true, VK.DECIMAL, 0x53, '.', 0],
  ['D Numpad Divide', '\x1b[57410u', D, true, VK.DIVIDE, 0x35, '/', ENHANCED_KEY],
  ['D Numpad Multiply', '\x1b[57411u', D, true, VK.MULTIPLY, 0x37, '*', 0],
  ['D Numpad Subtract', '\x1b[57412u', D, true, VK.SUBTRACT, 0x4a, '-', 0],
  ['D Numpad Add', '\x1b[57413u', D, true, VK.ADD, 0x4e, '+', 0],
  ['D Shift+Numpad5', '\x1b[57404;2u', D, true, VK.NUMPAD5, 0x4c, '5', Shift],

  // Lock keys and modifier keys (K reports them)
  ['K CapsLock key', '\x1b[57358u', K, true, VK.CAPITAL, 0x3a, 0, 0],
  ['K NumLock key', '\x1b[57360u', K, true, VK.NUMLOCK, 0x45, 0, ENHANCED_KEY],
  ['K ScrollLock key', '\x1b[57359u', K, true, VK.SCROLL, 0x46, 0, 0],
  ['K Left Shift', '\x1b[57441;2u', K, true, VK.SHIFT, 0x2a, 0, Shift],
  ['K Right Shift', '\x1b[57447;2u', K, true, VK.SHIFT, 0x36, 0, Shift],
  ['K Left Ctrl', '\x1b[57442;5u', K, true, VK.CONTROL, 0x1d, 0, Ctrl],
  ['K Right Ctrl', '\x1b[57448;5u', K, true, VK.CONTROL, 0x1d, 0, Ctrl | ENHANCED_KEY],
  ['K Left Alt', '\x1b[57443;3u', K, true, VK.MENU, 0x38, 0, Alt],
  ['K Right Alt', '\x1b[57449;3u', K, true, VK.MENU, 0x38, 0, RIGHT_ALT_PRESSED | ENHANCED_KEY],
  ['K Left Win', '\x1b[57444u', K, true, VK.LWIN, 0x5b, 0, ENHANCED_KEY],
  ['K Right Win', '\x1b[57450u', K, true, VK.RWIN, 0x5c, 0, ENHANCED_KEY],

  // Special keys
  ['K Pause', '\x1b[57362u', K, true, VK.PAUSE, 0x45, 0, 0],
  ['K PrintScreen', '\x1b[57361u', K, true, VK.SNAPSHOT, 0x37, 0, ENHANCED_KEY],
  ['K Menu', '\x1b[57363u', K, true, VK.APPS, 0x5d, 0, ENHANCED_KEY],

  // Navigation keys: enhanced=keypad keys with PUA codes
  ['K Keypad Home', '\x1b[57423u', K, true, VK.HOME, 0x47, 0, 0],
  ['K Keypad End', '\x1b[57424u', K, true, VK.END, 0x4f, 0, 0],
  ['K Keypad Insert', '\x1b[57425u', K, true, VK.INSERT, 0x52, 0, 0],
  ['K Keypad Delete', '\x1b[57426u', K, true, VK.DELETE, 0x53, 0, 0],
  ['K Keypad PageUp', '\x1b[57421u', K, true, VK.PRIOR, 0x49, 0, 0],
  ['K Keypad PageDown', '\x1b[57422u', K, true, VK.NEXT, 0x51, 0, 0],
  ['K Keypad Up', '\x1b[57419u', K, true, VK.UP, 0x48, 0, 0],
  ['K Keypad Down', '\x1b[57420u', K, true, VK.DOWN, 0x50, 0, 0],
  ['K Keypad Left', '\x1b[57417u', K, true, VK.LEFT, 0x4b, 0, 0],
  ['K Keypad Right', '\x1b[57418u', K, true, VK.RIGHT, 0x4d, 0, 0],

  // Media keys
  ['K Media Play/Pause', '\x1b[57430u', K, true, VK.MEDIA_PLAY_PAUSE, 0, 0, 0],
  ['K Media Stop', '\x1b[57432u', K, true, VK.MEDIA_STOP, 0, 0, 0],
  ['K Media Next', '\x1b[57435u', K, true, VK.MEDIA_NEXT_TRACK, 0, 0, 0],
  ['K Media Prev', '\x1b[57436u', K, true, VK.MEDIA_PREV_TRACK, 0, 0, 0],
  ['K Volume Down', '\x1b[57438u', K, true, VK.VOLUME_DOWN, 0, 0, 0],
  ['K Volume Up', '\x1b[57439u', K, true, VK.VOLUME_UP, 0, 0, 0],
  ['K Volume Mute', '\x1b[57440u', K, true, VK.VOLUME_MUTE, 0, 0, 0],

  // Function keys F13-F24 (PUA codes)
  ['K F13', '\x1b[57376u', K, true, VK.F13, 0x64, 0, 0],
  ['K F20', '\x1b[57383u', K, true, VK.F20, 0x6b, 0, 0],
  ['K F24', '\x1b[57387u', K, true, VK.F24, 0x76, 0, 0],
  ['K Shift+F13', '\x1b[57376;2u', K, true, VK.F13, 0x64, 0, Shift],

  // Alternate keys (A|K): shifted key and base layout key
  ['A|K Shift+a', '\x1b[97:65:113;2u', A | K, true, VK.A, 0x10, 'A', Shift],
  ['A|K Shift+1', '\x1b[224:49:49;2u', A | K, true, VK.ONE, 0x02, '!', Shift],
  ['A|K a (no shift)', '\x1b[97::113u', A | K, true, VK.A, 0x10, 'a', 0],

  // Associated text (K|T): text codepoint in 3rd param
  ['K|T Shift+a', '\x1b[97;2;65u', K | T, true, VK.A, 0x10, 'A', Shift],
  ['K|T Shift+1', '\x1b[224;2;33u', K | T, true, VK.ONE, 0x02, '!', Shift],
  ['K|T Ctrl+a', '\x1b[97;5u', K | T, true, VK.A, 0x10, 0, Ctrl], // control char omitted

  // Edge cases
  ['K Keypad Enter', '\x1b[57414u', K, true, VK.RETURN, 0x1c, '\r', ENHANCED_KEY],
  ['K Regular Enter', '\x1b[13u', K, true, VK.RETURN, 0x1c, '\r', 0],
  ['K Shift+Ctrl+Alt+Esc', '\x1b[27;8u', K, true, VK.ESCAPE, 1, 0, Shift | Ctrl | Alt],
  ['E|K CapsLock+a', '\x1b[97;65u', E | K, true, VK.A, 0x10, 'A', CAPSLOCK_ON],
  ['E|K all mods release', '\x1b[230;194:3u', E | K, false, VK.A, 0x10, 'Æ', Shift | Ctrl | Alt | CAPSLOCK_ON | NUMLOCK_ON],

  // F1-F4 with kitty flags (CSI instead of SS3, F3 special case)
  ['D F1', '\x1b[P', D, true, VK.F1, 0x3b, 0, 0],
  ['D F2', '\x1b[Q', D, true, VK.F2, 0x3c, 0, 0],
  ['D F3', '\x1b[13~', D, true, VK.F3, 0x3d, 0, 0], // F3 uses ~ per updated spec
  ['D F4', '\x1b[S', D, true, VK.F4, 0x3e, 0, 0],
  ['D Shift+F1', '\x1b[1;2P', D, true, VK.F1, 0x3b, 0, Shift],
  ['K F5', '\x1b[15~', K, true, VK.F5, 0x3f, 0, 0],
  ['K F12', '\x1b[24~', K, true, VK.F12, 0x58, 0, 0],
  ['K Shift+F5', '\x1b[15;2~', K, true, VK.F5, 0x3f, 0, Shift],

  // Navigation with ENHANCED_KEY (regular arrows, not keypad)
  ['K Up', '\x1b[A', K, true, VK.UP, 0x48, 0, ENHANCED_KEY],
  ['K Down', '\x1b[B', K, true, VK.DOWN, 0x50, 0, ENHANCED_KEY],
  ['K Right', '\x1b[C', K, true, VK.RIGHT, 0x4d, 0, ENHANCED_KEY],
  ['K Left', '\x1b[D', K, true, VK.LEFT, 0x4b, 0, ENHANCED_KEY],
  ['K Home', '\x1b[H', K, true, VK.HOME, 0x47, 0, ENHANCED_KEY],
  ['K End', '\x1b[F', K, true, VK.END, 0x4f, 0, ENHANCED_KEY],
  ['K Insert', '\x1b[2~', K, true, VK.INSERT, 0x52, 0, ENHANCED_KEY],
  ['K Delete', '\x1b[3~', K, true, VK.DELETE, 0x53, 0, ENHANCED_KEY],
  ['K PageUp', '\x1b[5~', K, true, VK.PRIOR, 0x49, 0, ENHANCED_KEY],
  ['K PageDown', '\x1b[6~', K, true, VK.NEXT, 0x51, 0, ENHANCED_KEY],
  ['K Shift+Up', '\x1b[1;2A', K, true, VK.UP, 0x48, 0, Shift | ENHANCED_KEY],
  ['K Ctrl+Home', '\x1b[1;5H', K, true, VK.HOME, 0x47, 0, Ctrl | ENHANCED_KEY],
  ['K Clear', '\x1b[E', K, true, VK.CLEAR, 0x4c, 0, ENHANCED_KEY],

  // Additional edge cases
  // F-key with event type
  ['E|K F1 release', '\x1b[1;1:3P', E | K, false, VK.F1, 0x3b, 0, 0],
  ['E|K F5 release', '\x1b[15;1:3~', E | K, false, VK.F5, 0x3f, 0, 0],
  // Navigation release
  ['E|K Up release', '\x1b[1;1:3A', E | K, false, VK.UP, 0x48, 0, ENHANCED_KEY],
  ['E|K Insert release', '\x1b[2;1:3~', E | K, false, VK.INSERT, 0x52, 0, ENHANCED_KEY],
  // Alternate keys with modifiers
  ['A|K Shift+Ctrl+a', '\x1b[97:65:113;6u', A | K, true, VK.A, 0x10, 0, Shift | Ctrl],
  // Associated text with plain key
  ['K|T a', '\x1b[97;;97u', K | T, true, VK.A, 0x10, 'a', 0],
  // Text not reported on release
  ['E|K|T a release', '\x1b[97;1:3u', E | K | T, false, VK.A, 0x10, 'a', 0],
  // Escape has no associated text
  ['K|T Esc', '\x1b[27u', K | T, true, VK.ESCAPE, 1, 0, 0],
  // Combined flags: alternate keys with locks
  ['A|K CapsLock+Shift+a', '\x1b[97:65:113;66u', A | K, true, VK.A, 0x10, 'a', CAPSLOCK_ON | Shift],
  // All flags combined
  ['A|K|T Shift+a', '\x1b[97:65:113;2;65u', A | K | T, true, VK.A, 0x10, 'A', Shift],

  // Release without EventTypes flag: no output
  ['K a release (no EventTypes)', '', K, false, VK.A, 0x10, 'a', 0],

  // Enter/Tab/Backspace release without AllKeys: no output
  ['D|E Enter press', '\r', D | E, true, VK.RETURN, 0x1c, '\r', 0],
  ['D|E Enter release', '', D | E, false, VK.RETURN, 0x1c, '\r', 0],
  ['D|E Keypad Enter release', '\x1b[57414;1:3u', D | E, false, VK.RETURN, 0x1c, '\r', ENHANCED_KEY],

  // Modifier key press/release
  ['D|E Left Shift press', '', D | E, true, VK.SHIFT, 0x2a, 0, Shift],
  ['D|E Left Shift release', '', D | E, false, VK.SHIFT, 0x2a, 0, 0],
  ['E|K Left Shift press', '\x1b[57441;2u', E | K, true, VK.SHIFT, 0x2a, 0, Shift],
  ['E|K Left Shift release', '\x1b[57441;1:3u', E | K, false, VK.SHIFT, 0x2a, 0, 0],

  // Lock key toggle (CapsLock)
  ['E|K CapsLock press', '\x1b[57358u', E | K, true, VK.CAPITAL, 0x3a, 0, 0],
  ['E|K CapsLock release (now on)', '\x1b[57358;65:3u', E | K, false, VK.CAPITAL, 0x3a, 0, CAPSLOCK_ON],

  // Associated text filtering
  ['K|T Shift+a (text)', '\x1b[97;2;65u', K | T, true, VK.A, 0x10, 'A', Shift],
  ['K|T Ctrl+a (control char filtered)', '\x1b[97;5u', K | T, true, VK.A, 0x10, 0, Ctrl],
  ['K|T Esc (no text)', '\x1b[27u', K | T, true, VK.ESCAPE, 1, 0, 0],
];

describe('encodeKitty (WT ut_adapter/kittyKeyboardProtocol.cpp, KeyPressTests)', () => {
  it('has every case of the WT table', () => {
    expect(CASES.length).toBe(132);
  });
  for (const [name, expected, flags, keyDown, vk, sc, ch, state] of CASES) {
    it(name, () => {
      expect(encodeKitty(key(keyDown, vk, sc, ch, state), flags, azerty)).toBe(expected);
    });
  }
});

describe('encodeKitty: repeats (WT KeyRepeatEvents, KeyRepeatWithModifiers)', () => {
  // WT works out a repeat itself (the same key down again); a browser says so (KeyboardEvent.repeat).
  it('reports a repeat as event type 2 and the release as 3', () => {
    expect(encodeKitty(key(true, VK.A, 0x10, 'a', 0), E | K, azerty)).toBe('\x1b[97u');
    expect(encodeKitty(key(true, VK.A, 0x10, 'a', 0, true), E | K, azerty)).toBe('\x1b[97;1:2u');
    expect(encodeKitty(key(false, VK.A, 0x10, 'a', 0), E | K, azerty)).toBe('\x1b[97;1:3u');
  });
  it('keeps the modifiers on a repeat', () => {
    expect(encodeKitty(key(true, VK.A, 0x10, 'A', Shift), E | K, azerty)).toBe('\x1b[97;2u');
    expect(encodeKitty(key(true, VK.A, 0x10, 'A', Shift, true), E | K, azerty)).toBe('\x1b[97;2:2u');
  });
  it('never reports a held modifier key again', () => {
    expect(encodeKitty(key(true, VK.SHIFT, 0x2a, 0, Shift, true), E | K, azerty)).toBe('');
  });
});

describe('encodeKitty: WT IgnoreDeadKey and USBaseKeys', () => {
  it('sends nothing for a dead key release', () => {
    expect(encodeKitty(key(false, VK.OEM_6, 0x0d, '¨', Shift), E, azerty)).toBe('');
  });
  it('reports the US base key by scan code, unless it is the key itself', () => {
    const ak = (sc: number, state = 0) => encodeKitty(key(true, VK.A, sc, 'a', state), A | K, azerty);
    expect(ak(0x10)).toBe('\x1b[97::113u');
    expect(ak(0x1e)).toBe('\x1b[97u');
    expect(ak(0x0e)).toBe('\x1b[97::127u');
    expect(ak(0x10, ENHANCED_KEY)).toBe('\x1b[97::57436u');
    expect(ak(0xe010)).toBe('\x1b[97::57436u');
    expect(ak(0x52, ENHANCED_KEY)).toBe('\x1b[97u');
    expect(ak(0x80)).toBe('\x1b[97u');
  });
});

describe('encodeKitty: edges of the port', () => {
  const us: Layout = (vk, state) => (vk === 0x20 ? 0x20 : vk >= 0x41 && vk <= 0x5a ? (state & Shift ? vk : vk + 0x20) : INVALID);
  it('takes Ctrl+Alt with a space or no character as Ctrl+Alt, not AltGr (WT: graphical codepoints only)', () => {
    expect(encodeKitty(key(true, 0x20, 0x39, ' ', Ctrl | Alt), K, us)).toBe('\x1b[32;7u');
    expect(encodeKitty(key(true, VK.A, 0x1e, 0, Ctrl | Alt), K, us)).toBe('\x1b[97;7u');
  });
  it('lower-cases the base key the layout gives (getKittyBaseKey)', () => {
    const upperOnly: Layout = () => 0x41;
    expect(encodeKitty(key(true, VK.A, 0x1e, 'A', 0), K, upperOnly)).toBe('\x1b[97u');
  });
});

describe('encodeKitty: what Claude Code (flags 5 = D|A) gets', () => {
  // US layout for these: the base key is the VK's letter.
  const us: Layout = (vk, state) => (vk === 0x20 ? 0x20 : vk >= 0x41 && vk <= 0x5a ? (state & Shift ? vk : vk + 0x20) : INVALID);
  const claude = (k: KittyKey) => encodeKitty(k, D | A, us);
  it('Shift+Enter is CSI 13;2u and plain Enter stays CR', () => {
    expect(claude(key(true, VK.RETURN, 0x1c, '\r', Shift))).toBe('\x1b[13;2u');
    expect(claude(key(true, VK.RETURN, 0x1c, '\r', 0))).toBe('\r');
  });
  it('Ctrl+C is CSI 99;5u, Esc is CSI 27u', () => {
    expect(claude(key(true, 0x43, 0x2e, 3, Ctrl))).toBe('\x1b[99;5u');
    expect(claude(key(true, VK.ESCAPE, 1, 0x1b, 0))).toBe('\x1b[27u');
  });
  it('legacy cursor keys follow DECCKM only when no D, E or K flag is set', () => {
    expect(encodeKitty(key(true, VK.UP, 0x48, 0, ENHANCED_KEY), A, us, { cursorKeys: true })).toBe('\x1bOA');
    expect(encodeKitty(key(true, VK.UP, 0x48, 0, ENHANCED_KEY), A, us, { cursorKeys: false })).toBe('\x1b[A');
    expect(encodeKitty(key(true, VK.UP, 0x48, 0, ENHANCED_KEY), D | A, us, { cursorKeys: true })).toBe('\x1b[A');
  });
  it('Alt+letter without D falls back to ESC-prefixed text, Ctrl+letter to its control character', () => {
    expect(encodeKitty(key(true, VK.A, 0x1e, 'a', Alt), A, us)).toBe('\x1ba');
    expect(encodeKitty(key(true, VK.A, 0x1e, 0, Ctrl), A, us)).toBe('\x01');
    expect(encodeKitty(key(true, 0x20, 0x39, ' ', Ctrl), A, us)).toBe('\x00');
  });
  it('Alt+Numpad digits compose a character and send nothing themselves', () => {
    expect(encodeKitty(key(true, VK.NUMPAD5, 0x4c, '5', Alt), D, us)).toBe('');
  });
});
