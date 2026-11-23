// The kitty keyboard protocol encoder of Windows Terminal 1.25, ported from microsoft/terminal
// src/terminal/input/terminalInput.cpp: `HandleKey` from the point where the kitty flags are not 0
// (win32-input-mode is then skipped: "ConPTY assumes that W32IM always remains enabled. We have to
// prefer the kitty keyboard protocol, because otherwise it would never be used."), `_encodeKitty`,
// `_getKittyFunctionalKeyCode`, `_encodeRegular`, `_formatEncodingHelper`, `_formatFallback` and the
// `KeyboardHelper` lookups. Pure: it takes a Windows key event (`KittyKey`) and a keyboard layout
// lookup, and returns what WT would send, raw (it reaches the app as typed characters: OpenConsole
// passes an unknown `CSI … u` through to it).
//
// What is not ported, and why it does not matter here:
// - WT works out repeats itself (the same key down twice); the caller says (KeyboardEvent.repeat).
// - VK_PACKET / zero-VK synthesized keys: never produced by a browser keydown.
// - Lone surrogate halves: a browser hands over whole code points.
// - The 50 ms Left-Ctrl timing that tells a real Ctrl+AltGr from AltGr alone: a browser gives no
//   such timestamps, so Ctrl with AltGr reads as AltGr (as WT does within 50 ms).
// - Input modes other than DECCKM (cursor keys): the keypad (DECKPAM) and backarrow (DECBKM) modes,
//   LNM, VT52 and 8-bit C1 controls keep their defaults; ConPTY sessions do not change them.

/** No code point (`InvalidCodepoint`): the layout has no character for the key in that state. */
export const INVALID = 0x110000;

/**
 * A Windows key event, as WT's `SanitizedKeyEvent` sees it: virtual key, scan code (with an
 * 0xE0xx prefix for extended keys, if known), the character (`uChar`, 0 for none), the
 * `dwControlKeyState` flags, key down or up, and whether it is an auto-repeat.
 */
export interface KittyKey {
  vk: number;
  sc: number;
  ch: number;
  state: number;
  down: boolean;
  repeat: boolean;
}

/**
 * What the keyboard layout types for `vk` with the modifiers in `state` (SHIFT_PRESSED,
 * CAPSLOCK_ON, and LEFT_CTRL_PRESSED | RIGHT_ALT_PRESSED for AltGr): WT's `getKeyboardKey`, which
 * asks ToUnicodeEx. One code point, or INVALID (none, a dead key, or more than one).
 */
export type Layout = (vk: number, state: number) => number;

/** Input modes the app can change that the encoder looks at. */
export interface KittyModes {
  /** DECCKM: cursor keys send SS3 (`ESC O A`) rather than CSI, where no kitty flag decides. */
  cursorKeys?: boolean;
}

// Kitty enhancement flags.
const DISAMBIGUATE = 1;
const EVENT_TYPES = 2;
const ALTERNATE_KEYS = 4;
const ALL_KEYS = 8;
const ASSOCIATED_TEXT = 16;

// dwControlKeyState.
const RIGHT_ALT_PRESSED = 0x01;
const LEFT_ALT_PRESSED = 0x02;
const RIGHT_CTRL_PRESSED = 0x04;
const LEFT_CTRL_PRESSED = 0x08;
const SHIFT_PRESSED = 0x10;
const NUMLOCK_ON = 0x20;
const CAPSLOCK_ON = 0x80;
const ENHANCED_KEY = 0x100;
const ALT_PRESSED = RIGHT_ALT_PRESSED | LEFT_ALT_PRESSED;
const CTRL_PRESSED = RIGHT_CTRL_PRESSED | LEFT_CTRL_PRESSED;

// CSI modifier bits (the parameter is 1 + these).
const CSI_SHIFT = 1;
const CSI_ALT = 2;
const CSI_CTRL = 4;

const TEXT = 0; // KittyKeyCodeTextSentinel: not a functional key
const LEGACY = 1; // KittyKeyCodeLegacySentinel: fall back to the legacy encoding

const VK_BACK = 0x08, VK_TAB = 0x09, VK_CLEAR = 0x0c, VK_RETURN = 0x0d, VK_SHIFT = 0x10, VK_CONTROL = 0x11, VK_MENU = 0x12;
const VK_PAUSE = 0x13, VK_ESCAPE = 0x1b, VK_SPACE = 0x20, VK_PRIOR = 0x21, VK_NEXT = 0x22, VK_END = 0x23, VK_HOME = 0x24;
const VK_LEFT = 0x25, VK_UP = 0x26, VK_RIGHT = 0x27, VK_DOWN = 0x28, VK_INSERT = 0x2d, VK_DELETE = 0x2e;
const VK_NUMPAD0 = 0x60, VK_NUMPAD9 = 0x69, VK_F1 = 0x70, VK_F3 = 0x72, VK_F4 = 0x73, VK_F5 = 0x74, VK_F20 = 0x83;
const VK_LSHIFT = 0xa0, VK_RSHIFT = 0xa1, VK_LCONTROL = 0xa2, VK_RCONTROL = 0xa3, VK_LMENU = 0xa4, VK_RMENU = 0xa5;

/** `_getKittyFunctionalKeyCode`'s table: VK → kitty key code (or a sentinel). */
const FUNCTIONAL: Readonly<Record<number, number>> = {
  0x14: 57358, 0x91: 57359, 0x90: 57360, 0x2c: 57361, 0x13: 57362, 0x5d: 57363, // CAPS, SCROLL, NUM, PRINT, PAUSE, MENU
  0x70: LEGACY, 0x71: LEGACY, 0x72: LEGACY, 0x73: LEGACY, 0x74: LEGACY, 0x75: LEGACY, // F1-F6
  0x76: LEGACY, 0x77: LEGACY, 0x78: LEGACY, 0x79: LEGACY, 0x7a: LEGACY, 0x7b: LEGACY, // F7-F12
  0x7c: 57376, 0x7d: 57377, 0x7e: 57378, 0x7f: 57379, 0x80: 57380, 0x81: 57381, // F13-F18
  0x82: 57382, 0x83: 57383, 0x84: 57384, 0x85: 57385, 0x86: 57386, 0x87: 57387, // F19-F24
  0x60: 57399, 0x61: 57400, 0x62: 57401, 0x63: 57402, 0x64: 57403, // KP_0-KP_4
  0x65: 57404, 0x66: 57405, 0x67: 57406, 0x68: 57407, 0x69: 57408, // KP_5-KP_9
  0x6e: 57409, 0x6f: 57410, 0x6a: 57411, 0x6d: 57412, 0x6b: 57413, 0x6c: 57416, // KP . / * - + separator
  // Not enhanced: the keypad's navigation keys.
  0x25: 57417, 0x27: 57418, 0x26: 57419, 0x28: 57420, 0x21: 57421, 0x22: 57422, 0x24: 57423, 0x23: 57424, 0x2d: 57425, 0x2e: 57426,
  0x0c: LEGACY, // KP_BEGIN
  0xb3: 57430, 0xb2: 57432, 0xb0: 57435, 0xb1: 57436, 0xae: 57438, 0xaf: 57439, 0xad: 57440, // media, volume
  0xa0: 57441, 0xa2: 57442, 0xa4: 57443, 0x5b: 57444, 0xa1: 57447, 0xa3: 57448, 0xa5: 57449, 0x5c: 57450, // modifiers, Win
};

function functionalKeyCode(vkey: number, scanCode: number, enhanced: boolean): number {
  switch (vkey) {
    case VK_ESCAPE:
      return 27;
    case VK_RETURN:
      return enhanced ? 57414 : 13;
    case VK_TAB:
      return 9;
    case VK_BACK:
      return 127;
    case VK_LEFT: case VK_RIGHT: case VK_UP: case VK_DOWN: case VK_PRIOR: case VK_NEXT:
    case VK_HOME: case VK_END: case VK_INSERT: case VK_DELETE:
      if (enhanced) return LEGACY;
      break;
    case VK_SHIFT:
      vkey = scanCode === 0x36 ? VK_RSHIFT : VK_LSHIFT;
      break;
    case VK_CONTROL:
      vkey = enhanced ? VK_RCONTROL : VK_LCONTROL;
      break;
    case VK_MENU:
      vkey = enhanced ? VK_RMENU : VK_LMENU;
      break;
  }
  return FUNCTIONAL[vkey & 0xff] ?? TEXT;
}

/** `getKittyUSBaseKey`'s tables: the PC-101 key at a scan code, [plain, extended (E0)]. */
const US_BASE: readonly [Readonly<Record<number, number>>, Readonly<Record<number, number>>] = [
  {
    0x01: 0x1b, 0x02: 0x31, 0x03: 0x32, 0x04: 0x33, 0x05: 0x34, 0x06: 0x35, 0x07: 0x36, 0x08: 0x37, 0x09: 0x38, 0x0a: 0x39,
    0x0b: 0x30, 0x0c: 0x2d, 0x0d: 0x3d, 0x0e: 0x7f, 0x0f: 0x09, 0x10: 0x71, 0x11: 0x77, 0x12: 0x65, 0x13: 0x72, 0x14: 0x74,
    0x15: 0x79, 0x16: 0x75, 0x17: 0x69, 0x18: 0x6f, 0x19: 0x70, 0x1a: 0x5b, 0x1b: 0x5d, 0x1c: 0x0d, 0x1d: 57442, 0x1e: 0x61,
    0x1f: 0x73, 0x20: 0x64, 0x21: 0x66, 0x22: 0x67, 0x23: 0x68, 0x24: 0x6a, 0x25: 0x6b, 0x26: 0x6c, 0x27: 0x3b, 0x28: 0x27,
    0x29: 0x60, 0x2a: 57441, 0x2b: 0x5c, 0x2c: 0x7a, 0x2d: 0x78, 0x2e: 0x63, 0x2f: 0x76, 0x30: 0x62, 0x31: 0x6e, 0x32: 0x6d,
    0x33: 0x2c, 0x34: 0x2e, 0x35: 0x2f, 0x36: 57447, 0x37: 57411, 0x38: 57443, 0x39: 0x20, 0x3a: 57358, 0x45: 57360,
    0x46: 57359, 0x47: 57423, 0x48: 57419, 0x49: 57421, 0x4a: 57412, 0x4b: 57417, 0x4d: 57418, 0x4e: 57413, 0x4f: 57424,
    0x50: 57420, 0x51: 57422, 0x52: 57425, 0x53: 57426, 0x54: 57361, 0x56: 0x5c, 0x64: 57376, 0x65: 57377, 0x66: 57378,
    0x67: 57379, 0x68: 57380, 0x69: 57381, 0x6a: 57382, 0x6b: 57383, 0x6c: 57384, 0x6d: 57385, 0x6e: 57386, 0x76: 57387,
    0x7c: 0x09,
  },
  {
    0x10: 57436, 0x19: 57435, 0x1c: 57414, 0x1d: 57448, 0x20: 57440, 0x22: 57430, 0x24: 57432, 0x2e: 57438, 0x30: 57439,
    0x35: 57410, 0x37: 57361, 0x38: 57449, 0x46: 0x03, 0x5b: 57444, 0x5c: 57450, 0x5d: 57363,
  },
];

function usBaseKey(key: KittyKey): number {
  if (key.sc === 0xe11d) return 57362; // PAUSE
  const prefix = key.sc & 0xff00;
  const scanCode = key.sc & 0xff;
  if ((prefix !== 0 && prefix !== 0xe000) || scanCode >= 128) return INVALID;
  const enhanced = prefix === 0xe000 || (key.state & ENHANCED_KEY) !== 0;
  return US_BASE[enhanced ? 1 : 0][scanCode] ?? INVALID;
}

interface Sanitized extends KittyKey {
  altGr: boolean;
  ctrl: boolean;
  alt: boolean;
  shift: boolean;
}

/** WT's `EncodingHelper`. */
interface Encoding {
  csiUnicodeKeyCode: number;
  csiAltKeyCodeShifted: number;
  csiAltKeyCodeBase: number;
  csiModifier: number;
  csiEventType: number;
  csiTextAsCodepoint: number;
  csiFinal: string;
  ss3Final: string;
  plain: string;
  altPrefix: boolean;
}

const toLower = (cp: number): number => {
  if (cp >= INVALID) return cp;
  const lower = String.fromCodePoint(cp).toLowerCase();
  const first = lower.codePointAt(0)!;
  return lower.length === String.fromCodePoint(first).length ? first : INVALID;
};

/** `getKeyboardKeyHelper`: the layout's character with `remove` cleared and `add` set; AltGr stays. */
function layoutKey(layout: Layout, key: Sanitized, remove: number, add: number): number {
  let state = (key.state & ~remove) | add;
  if (key.altGr) state |= LEFT_CTRL_PRESSED | RIGHT_ALT_PRESSED;
  return layout(key.vk, state);
}

const baseKey = (layout: Layout, key: Sanitized) => toLower(layoutKey(layout, key, ALT_PRESSED | CTRL_PRESSED | SHIFT_PRESSED | CAPSLOCK_ON, 0));
const shiftedKey = (layout: Layout, key: Sanitized) => layoutKey(layout, key, ALT_PRESSED | CTRL_PRESSED | CAPSLOCK_ON, SHIFT_PRESSED);
const unmodifiedKey = (layout: Layout, key: Sanitized) => layoutKey(layout, key, ALT_PRESSED | CTRL_PRESSED, 0);

const isModifierVk = (vk: number): boolean => (vk >= VK_SHIFT && vk <= VK_MENU) || (vk >= VK_LSHIFT && vk <= VK_RMENU);
const isFunctional = (cp: number): boolean => (cp > LEGACY && cp <= 0x1f) || (cp >= 0x7f && cp <= 0x9f) || (cp >= 0xe000 && cp <= 0xf8ff);
const isValidText = (cp: number): boolean => (cp > 0x1f && cp < 0x7f) || (cp > 0x9f && cp < INVALID);

/** `_makeCtrlChar`. */
function ctrlChar(ch: number): number {
  if (ch >= 0x40 && ch <= 0x7e) return ch & 0b11111;
  if (ch === 0x20) return 0x00;
  if (ch === 0x2f) return 0x1f;
  if (ch === 0x3f) return 0x7f;
  if (ch >= 0x32 && ch <= 0x38) return [0, 27, 28, 29, 30, 31, 127][ch - 0x32];
  return ch;
}

/**
 * The bytes Windows Terminal sends for `k` while the app's kitty flags are `flags` (not 0), or ''
 * for nothing at all.
 */
export function encodeKitty(k: KittyKey, flags: number, layout: Layout, modes: KittyModes = {}): string {
  const { vk, state, down } = k;
  if (down && vk >= VK_NUMPAD0 && vk <= VK_NUMPAD9 && (state === LEFT_ALT_PRESSED || state === RIGHT_ALT_PRESSED)) {
    return ''; // Alt+Numpad composition: the character comes with the Alt release
  }
  // Modifier keys are never reported again while held, and only with ReportAllKeysAsEscapeCodes.
  if (isModifierVk(vk) && (k.repeat || !(flags & ALL_KEYS))) return '';
  if (!down) {
    if (state & NUMLOCK_ON && vk === VK_MENU && k.ch !== 0) return String.fromCodePoint(k.ch);
    if (!(flags & EVENT_TYPES)) return '';
    if (!(flags & ALL_KEYS) && ((vk === VK_RETURN && !(state & ENHANCED_KEY)) || vk === VK_TAB || vk === VK_BACK)) return '';
  }
  const anyCtrl = (state & CTRL_PRESSED) !== 0;
  const bothCtrl = (state & CTRL_PRESSED) === CTRL_PRESSED;
  const anyAlt = (state & ALT_PRESSED) !== 0;
  const bothAlt = (state & ALT_PRESSED) === ALT_PRESSED;
  const altGr = anyAlt && anyCtrl && k.ch > 0x20 && k.ch !== 0x7f;
  const key: Sanitized = {
    ...k,
    altGr,
    ctrl: bothCtrl || (anyCtrl && !altGr),
    alt: bothAlt || (anyAlt && !altGr),
    shift: (state & SHIFT_PRESSED) !== 0,
  };
  const enc: Encoding = {
    csiUnicodeKeyCode: 0, csiAltKeyCodeShifted: 0, csiAltKeyCodeBase: 0, csiEventType: 0, csiTextAsCodepoint: 0,
    csiModifier: (key.ctrl ? CSI_CTRL : 0) | (key.alt ? CSI_ALT : 0) | (key.shift ? CSI_SHIFT : 0),
    csiFinal: '', ss3Final: '', plain: '', altPrefix: false,
  };
  if (!encodeKittyFields(enc, key, flags, layout)) encodeRegular(enc, key, flags, modes);
  return formatEncoding(enc, key) ?? formatFallback(key, layout);
}

/** `_encodeKitty`: true when it settled on a `CSI … u` (or other kitty) sequence. */
function encodeKittyFields(enc: Encoding, key: Sanitized, flags: number, layout: Layout): boolean {
  const fk = functionalKeyCode(key.vk, key.sc, (key.state & ENHANCED_KEY) !== 0);
  if (flags & DISAMBIGUATE && fk > LEGACY) {
    if (fk === 27 || (fk <= 127 && enc.csiModifier !== 0) || (fk >= 57399 && fk <= 57427)) {
      enc.csiUnicodeKeyCode = fk;
      enc.csiFinal = 'u';
    }
  }
  if (flags & EVENT_TYPES) {
    if (!key.down) enc.csiEventType = 3;
    else if (key.repeat) enc.csiEventType = 2;
  }
  if (flags & ALL_KEYS || (flags & DISAMBIGUATE && fk === TEXT && enc.csiModifier > CSI_SHIFT) || enc.csiEventType === 3) {
    if (isFunctional(fk)) {
      enc.csiUnicodeKeyCode = fk;
      enc.csiFinal = 'u';
    } else if (fk === TEXT) {
      const cp = baseKey(layout, key);
      if (cp < INVALID) {
        enc.csiUnicodeKeyCode = cp;
        enc.csiFinal = 'u';
      }
    }
    if (flags & ASSOCIATED_TEXT && enc.csiEventType !== 3 && isValidText(key.ch)) enc.csiTextAsCodepoint = key.ch;
  }
  if (flags & ALTERNATE_KEYS && enc.csiUnicodeKeyCode) {
    if (fk === TEXT && key.shift) {
      const cp = shiftedKey(layout, key);
      if (cp < INVALID) enc.csiAltKeyCodeShifted = cp;
    }
    if (key.sc) {
      const cp = usBaseKey(key);
      if (cp < INVALID && cp !== enc.csiUnicodeKeyCode) enc.csiAltKeyCodeBase = cp;
    }
  }
  if (isFunctional(enc.csiUnicodeKeyCode) || flags & ALL_KEYS) {
    if (key.state & CAPSLOCK_ON) enc.csiModifier |= 64;
    if (key.state & NUMLOCK_ON) enc.csiModifier |= 128;
  }
  return enc.csiFinal !== '';
}

/** `_encodeRegular`, in ANSI mode with the default input modes but DECCKM. */
function encodeRegular(enc: Encoding, key: Sanitized, flags: number, modes: KittyModes): void {
  const modified = enc.csiModifier !== 0;
  const kitty = (flags & (DISAMBIGUATE | EVENT_TYPES | ALL_KEYS)) !== 0;
  const cursor = (fin: string) => {
    if (kitty || modified || !modes.cursorKeys) enc.csiFinal = fin;
    else enc.ss3Final = fin;
  };
  const vk = key.vk;
  switch (vk) {
    case VK_BACK:
      enc.altPrefix = true;
      enc.plain = key.ctrl ? '\b' : '\x7f'; // DECBKM reset: Backspace is DEL, Ctrl swaps
      break;
    case VK_TAB:
      enc.altPrefix = true;
      enc.plain = key.shift ? '\x1b[Z' : '\t';
      break;
    case VK_RETURN:
      enc.altPrefix = true;
      enc.plain = key.ctrl ? '\n' : '\r';
      break;
    case VK_PAUSE:
      enc.plain = '\x1a';
      break;
    case VK_F1: case VK_F1 + 1: case VK_F3: case VK_F4:
      if (kitty && vk === VK_F3) {
        enc.csiFinal = '~';
        enc.csiUnicodeKeyCode = 13;
      } else if (kitty || modified) {
        enc.csiFinal = String.fromCharCode(0x50 + vk - VK_F1);
      } else {
        enc.ss3Final = String.fromCharCode(0x50 + vk - VK_F1);
      }
      break;
    case VK_LEFT: case VK_UP: case VK_RIGHT: case VK_DOWN:
      cursor('DACB'[vk - VK_LEFT]);
      break;
    case VK_CLEAR:
      cursor('E');
      break;
    case VK_HOME:
      cursor('H');
      break;
    case VK_END:
      cursor('F');
      break;
    case VK_INSERT: case VK_DELETE:
      enc.csiFinal = '~';
      enc.csiUnicodeKeyCode = 2 + (vk - VK_INSERT);
      break;
    case VK_PRIOR: case VK_NEXT:
      enc.csiFinal = '~';
      enc.csiUnicodeKeyCode = 5 + (vk - VK_PRIOR);
      break;
    default:
      if (vk >= VK_F5 && vk <= VK_F20) {
        enc.csiFinal = '~';
        enc.csiUnicodeKeyCode = [15, 17, 18, 19, 20, 21, 23, 24, 25, 26, 28, 29, 31, 32, 33, 34][vk - VK_F5];
      }
  }
}

/** `_formatEncodingHelper`; null when the encoding is empty. */
function formatEncoding(enc: Encoding, key: Sanitized): string | null {
  let seq = enc.altPrefix && key.alt ? '\x1b' : '';
  if (enc.csiFinal) {
    if (enc.csiModifier || enc.csiEventType) {
      enc.csiModifier += 1;
      enc.csiUnicodeKeyCode = Math.max(enc.csiUnicodeKeyCode, 1);
    }
    seq += '\x1b[';
    if (enc.csiUnicodeKeyCode) seq += enc.csiUnicodeKeyCode;
    if (enc.csiAltKeyCodeShifted || enc.csiAltKeyCodeBase) {
      seq += ':';
      if (enc.csiAltKeyCodeShifted) seq += enc.csiAltKeyCodeShifted;
      if (enc.csiAltKeyCodeBase) seq += `:${enc.csiAltKeyCodeBase}`;
    }
    if (enc.csiModifier || enc.csiTextAsCodepoint) {
      seq += ';';
      if (enc.csiModifier) {
        seq += enc.csiModifier;
        if (enc.csiEventType) seq += `:${enc.csiEventType}`;
      }
      if (enc.csiTextAsCodepoint) seq += `;${enc.csiTextAsCodepoint}`;
    }
    return seq + enc.csiFinal;
  }
  if (enc.ss3Final) return `${seq}\x1bO${enc.ss3Final}`;
  if (enc.plain) return seq + enc.plain;
  return null;
}

/** `_formatFallback`: the key's character, with Ctrl and Alt applied as a legacy terminal would. */
function formatFallback(key: Sanitized, layout: Layout): string {
  if (!key.down) return '';
  let cp = key.ch;
  const ctrlSpace = key.ctrl && key.vk === VK_SPACE;
  if (cp !== 0 && !ctrlSpace) {
    if (key.ctrl) cp = ctrlChar(cp);
  } else if (key.alt || key.ctrl) {
    cp = unmodifiedKey(layout, key);
    if (cp >= INVALID) return '';
    if (key.ctrl) {
      cp = ctrlChar(cp);
      if (cp >= 0x20 && key.vk >= 0x32 && key.vk <= 0x5a) cp = ctrlChar(key.vk);
    }
  } else {
    return '';
  }
  return (key.alt ? '\x1b' : '') + String.fromCodePoint(cp);
}
