// Keyboard parity with Windows Terminal (WT).
//
// Every ConPTY session asks its terminal for win32-input-mode: ConPTY's first output is
// `ESC[?9001h` (seen on this machine's inbox conpty; microsoft/terminal src/host/VtIo.cpp). WT
// honours it and sends every key as a full Windows key record, `CSI Vk;Sc;Uc;Kd;Cs;Rc _`
// (doc/specs/#4999). xterm.js 6.0 does not support the mode and sends plain VT instead. ConPTY
// still translates VT into key records, but VT cannot express some keys, and mixing the two
// misbehaves:
// - Shift+Enter is `\r` in VT: the Shift is lost (no newline in Claude Code, no AddLine in PSReadLine).
// - Ctrl+Space is NUL, which ConPTY reads as Ctrl+Shift+2.
// - Ctrl+Shift+letter and most Ctrl+punctuation send nothing at all from xterm.js.
// - Once ConPTY has seen one win32 record, it holds back a trailing ESC or ESC+char, because
//   a sequence may have been split (src/terminal/parser/stateMachine.cpp). So a lone Esc,
//   Alt+x or Alt+Backspace sent as VT waits for the next keystroke.
//
// So, while a session is in win32-input-mode, every key press that is not plain text is sent as
// the key record WT would send: key-down then key-up, sent at once. Plain text is left to xterm.js:
// unmodified or shifted printable keys, IME composition, dead keys, and AltGr characters. It
// reaches ConPTY as characters, and ConPTY turns them into the same key records. Those inputs
// are never ESC-led, so they never mix badly with win32 records.
// Pastes stay text too, bracketed when the app enables mode 2004, as in WT.
//
// Known gaps compared with WT, all harmless to Claude Code and PowerShell:
// - modifier-only presses are not sent;
// - the key-up is sent with the key-down, not on release;
// - an auto-repeat is a fresh down/up pair rather than another key-down;
// - right Ctrl/Alt are reported as left.

export type KeyAction = 'copy' | 'paste' | 'passthrough';

/** The parts of a `KeyboardEvent` used here (a real `KeyboardEvent` satisfies it). */
export interface KeyLike {
  type: string;
  key: string;
  code: string;
  /** Windows virtual-key code on Windows WebView2; 229 while an IME is composing. */
  keyCode: number;
  ctrlKey: boolean;
  shiftKey: boolean;
  altKey: boolean;
  metaKey: boolean;
  isComposing?: boolean;
  getModifierState?(key: string): boolean;
}

/**
 * Windows Terminal's default clipboard bindings. Ctrl+C copies only when text is selected:
 * otherwise it must reach the process as ^C. Ctrl+Shift+C always copies. Ctrl+V and Ctrl+Shift+V
 * paste. Ctrl+Insert copies a selection, and Shift+Insert pastes. Ctrl+Alt is AltGr on many
 * layouts, so it is never intercepted.
 */
export function clipboardAction(e: KeyLike, hasSelection: boolean): KeyAction {
  if (e.type !== 'keydown' || e.altKey || e.metaKey) return 'passthrough';
  if (e.key === 'Insert') {
    if (e.ctrlKey && !e.shiftKey) return hasSelection ? 'copy' : 'passthrough';
    if (e.shiftKey && !e.ctrlKey) return 'paste';
    return 'passthrough';
  }
  if (!e.ctrlKey) return 'passthrough';
  const k = e.key.toLowerCase();
  if (k === 'c') return e.shiftKey || hasSelection ? 'copy' : 'passthrough';
  if (k === 'v') return 'paste';
  return 'passthrough';
}

/**
 * Prepares pasted text as Windows Terminal does (microsoft/terminal src/types/utils.cpp,
 * `FilterStringForPaste`): CRLF and LF become CR, and every C0 control except tab, plus DEL and
 * all C1 controls, is removed. Removing ESC means a paste can never end bracketed paste early.
 * xterm.js 6.0 converts newlines but does not filter, so the caller filters, then calls
 * `Terminal.paste`, which adds the bracketed-paste markers when the app enabled mode 2004.
 */
export function filterPaste(text: string): string {
  return text.replace(/\r?\n/g, '\r').replace(/[\x00-\x08\x0b\x0c\x0e-\x1f\x7f-\x9f]/g, '');
}

// Win32 dwControlKeyState flags.
const LEFT_ALT_PRESSED = 0x02;
const LEFT_CTRL_PRESSED = 0x08;
const SHIFT_PRESSED = 0x10;
const NUMLOCK_ON = 0x20;
const SCROLLLOCK_ON = 0x40;
const CAPSLOCK_ON = 0x80;
const ENHANCED_KEY = 0x100;

/** `KeyboardEvent.code` → [virtual-key code, set-1 scan code]. VK is the fallback for a missing keyCode. */
const KEYS: Record<string, readonly [number, number]> = {
  Escape: [0x1b, 0x01], Backspace: [0x08, 0x0e], Tab: [0x09, 0x0f], Enter: [0x0d, 0x1c], Space: [0x20, 0x39],
  Digit1: [0x31, 0x02], Digit2: [0x32, 0x03], Digit3: [0x33, 0x04], Digit4: [0x34, 0x05], Digit5: [0x35, 0x06],
  Digit6: [0x36, 0x07], Digit7: [0x37, 0x08], Digit8: [0x38, 0x09], Digit9: [0x39, 0x0a], Digit0: [0x30, 0x0b],
  Minus: [0xbd, 0x0c], Equal: [0xbb, 0x0d], BracketLeft: [0xdb, 0x1a], BracketRight: [0xdd, 0x1b],
  Semicolon: [0xba, 0x27], Quote: [0xde, 0x28], Backquote: [0xc0, 0x29], Backslash: [0xdc, 0x2b],
  Comma: [0xbc, 0x33], Period: [0xbe, 0x34], Slash: [0xbf, 0x35], IntlBackslash: [0xe2, 0x56],
  KeyQ: [0x51, 0x10], KeyW: [0x57, 0x11], KeyE: [0x45, 0x12], KeyR: [0x52, 0x13], KeyT: [0x54, 0x14],
  KeyY: [0x59, 0x15], KeyU: [0x55, 0x16], KeyI: [0x49, 0x17], KeyO: [0x4f, 0x18], KeyP: [0x50, 0x19],
  KeyA: [0x41, 0x1e], KeyS: [0x53, 0x1f], KeyD: [0x44, 0x20], KeyF: [0x46, 0x21], KeyG: [0x47, 0x22],
  KeyH: [0x48, 0x23], KeyJ: [0x4a, 0x24], KeyK: [0x4b, 0x25], KeyL: [0x4c, 0x26],
  KeyZ: [0x5a, 0x2c], KeyX: [0x58, 0x2d], KeyC: [0x43, 0x2e], KeyV: [0x56, 0x2f], KeyB: [0x42, 0x30],
  KeyN: [0x4e, 0x31], KeyM: [0x4d, 0x32],
  F1: [0x70, 0x3b], F2: [0x71, 0x3c], F3: [0x72, 0x3d], F4: [0x73, 0x3e], F5: [0x74, 0x3f], F6: [0x75, 0x40],
  F7: [0x76, 0x41], F8: [0x77, 0x42], F9: [0x78, 0x43], F10: [0x79, 0x44], F11: [0x7a, 0x57], F12: [0x7b, 0x58],
  Numpad7: [0x67, 0x47], Numpad8: [0x68, 0x48], Numpad9: [0x69, 0x49], NumpadSubtract: [0x6d, 0x4a],
  Numpad4: [0x64, 0x4b], Numpad5: [0x65, 0x4c], Numpad6: [0x66, 0x4d], NumpadAdd: [0x6b, 0x4e],
  Numpad1: [0x61, 0x4f], Numpad2: [0x62, 0x50], Numpad3: [0x63, 0x51], Numpad0: [0x60, 0x52],
  NumpadDecimal: [0x6e, 0x53], NumpadMultiply: [0x6a, 0x37], NumpadDivide: [0x6f, 0x35], NumpadEnter: [0x0d, 0x1c],
  Home: [0x24, 0x47], ArrowUp: [0x26, 0x48], PageUp: [0x21, 0x49], ArrowLeft: [0x25, 0x4b],
  ArrowRight: [0x27, 0x4d], End: [0x23, 0x4f], ArrowDown: [0x28, 0x50], PageDown: [0x22, 0x51],
  Insert: [0x2d, 0x52], Delete: [0x2e, 0x53], ContextMenu: [0x5d, 0x5d],
};

const ENHANCED = new Set([
  'Home', 'End', 'PageUp', 'PageDown', 'Insert', 'Delete', 'ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight',
  'NumpadEnter', 'NumpadDivide', 'ContextMenu',
]);

const MODIFIER_KEYS = new Set(['Shift', 'Control', 'Alt', 'AltGraph', 'Meta', 'OS', 'CapsLock', 'NumLock', 'ScrollLock', 'Fn']);

/** Ctrl+punctuation characters on Windows; any other Ctrl+symbol has no character. */
const CTRL_PUNCT: Record<string, number> = { '[': 0x1b, '\\': 0x1c, ']': 0x1d, '^': 0x1e, '_': 0x1f };

/** A single printable character (not a named key such as "Enter" or "F5"). */
const isPrintable = (key: string): boolean => {
  const cp = key.codePointAt(0);
  return cp !== undefined && key.length === (cp > 0xffff ? 2 : 1) && cp >= 0x20 && cp !== 0x7f;
};

/** The character Windows puts in the key record (uChar). */
function unicodeChar(e: KeyLike): number {
  switch (e.key) {
    case 'Enter': return e.ctrlKey ? 0x0a : 0x0d;
    case 'Backspace': return e.ctrlKey ? 0x7f : 0x08;
    case 'Tab': return 0x09;
    case 'Escape': return 0x1b;
  }
  if (!isPrintable(e.key)) return 0; // arrows, F-keys, Home, Delete…
  const cp = e.key.codePointAt(0)!;
  if (!e.ctrlKey || cp === 0x20) return cp;
  const lower = cp | 0x20;
  if (lower >= 0x61 && lower <= 0x7a) return lower - 0x60; // Ctrl+A = 0x01 … Ctrl+Z = 0x1a
  return CTRL_PUNCT[e.key] ?? 0;
}

function controlKeyState(e: KeyLike): number {
  let cs = 0;
  if (e.shiftKey) cs |= SHIFT_PRESSED;
  if (e.ctrlKey) cs |= LEFT_CTRL_PRESSED;
  if (e.altKey) cs |= LEFT_ALT_PRESSED;
  if (ENHANCED.has(e.code)) cs |= ENHANCED_KEY;
  if (e.getModifierState?.('NumLock')) cs |= NUMLOCK_ON;
  if (e.getModifierState?.('ScrollLock')) cs |= SCROLLLOCK_ON;
  if (e.getModifierState?.('CapsLock')) cs |= CAPSLOCK_ON;
  return cs;
}

/**
 * The bytes Windows Terminal sends for this key press: a win32-input-mode key-down record followed
 * by its key-up. Returns null when the key should be left to xterm.js: text, IME composition,
 * dead keys, AltGr characters, modifier-only presses, key-ups, the Windows key, or a session that
 * is not in win32-input-mode.
 */
export function encodeKey(e: KeyLike, win32InputMode: boolean): string | null {
  if (!win32InputMode || e.type !== 'keydown' || e.metaKey) return null;
  if (e.isComposing || e.keyCode === 229 || e.key === 'Dead' || MODIFIER_KEYS.has(e.key)) return null;
  if (isPrintable(e.key) && (!(e.ctrlKey || e.altKey) || (e.ctrlKey && e.altKey))) return null; // text, AltGr
  const known = KEYS[e.code];
  const vk = e.keyCode || known?.[0] || 0;
  const sc = known?.[1] ?? 0;
  const uc = unicodeChar(e);
  const cs = controlKeyState(e);
  return `\x1b[${vk};${sc};${uc};1;${cs};1_\x1b[${vk};${sc};${uc};0;${cs};1_`;
}
