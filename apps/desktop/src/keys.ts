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
// - Once ConPTY has seen one win32 record, a lone ESC at the end of a read, or an incomplete
//   introducer such as `ESC [`, is held back in case the sequence was split
//   (src/terminal/parser/stateMachine.cpp). `ESC x` is complete and is dispatched at once. A held
//   ESC changes the meaning of the next key, not just its timing: Esc then z arrives as Alt+z.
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
// - right Ctrl/Alt are reported as left (AltGr is reported as WT does, LEFT_CTRL|RIGHT_ALT);
// - keys with no scan code in the table below (media keys, F13-F24) send no record.
//   WT asks MapVirtualKey for one; a browser cannot, so they are left to xterm.js and the OS;
// - Ctrl+Alt+letter on a non-Latin layout looks like an AltGr character (e.key is not the VK's
//   letter), so it is left to xterm.js, which sends nothing. WT sends the record with no character.
//
// Deferred:
// - CTRL_PUNCT is the US layout's Ctrl+punctuation table. Other layouts put other characters on
//   those keys (German Ctrl++, for example), and a browser has no ToUnicodeEx to ask what Windows
//   would give. Revisit in Phase 1.
// - Alt+Numpad composition (Alt held, digits typed on the numpad) arrives as several Alt+NumpadN
//   records plus the composed character. Whether ConPTY sees what WT sends is checked in Task 13.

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
 * Windows Terminal's default clipboard bindings (src/cascadia/TerminalSettingsModel/defaults.json,
 * plus the ctrl+c and ctrl+v that new WT settings add). A copy binding copies only when text is
 * selected; otherwise WT leaves the key unhandled and it reaches the app (Ctrl+C as ^C). The copy
 * keys are Ctrl+C, Ctrl+Shift+C and Ctrl+Insert. Ctrl+V, Ctrl+Shift+V and Shift+Insert paste.
 * Ctrl+Shift+Insert is not bound. Letters are matched by virtual key, as WT's key chords are, so
 * the bindings work on non-Latin layouts. Ctrl+Alt is AltGr on many layouts, so it is never
 * intercepted.
 */
export function clipboardAction(e: KeyLike, hasSelection: boolean): KeyAction {
  if (e.type !== 'keydown' || e.altKey || e.metaKey) return 'passthrough';
  if (e.key === 'Insert') {
    if (e.ctrlKey && !e.shiftKey) return hasSelection ? 'copy' : 'passthrough';
    if (e.shiftKey && !e.ctrlKey) return 'paste';
    return 'passthrough';
  }
  if (!e.ctrlKey) return 'passthrough';
  const k = isLetterVk(e.keyCode) ? String.fromCharCode(e.keyCode + 0x20) : e.key.toLowerCase();
  if (k === 'c') return hasSelection ? 'copy' : 'passthrough';
  if (k === 'v') return 'paste';
  return 'passthrough';
}

/**
 * Keys Windows Terminal binds by default to window actions, so they never reach the app: Alt+F4
 * (closeWindow) and Alt+Space (openSystemMenu). The key handler must return false for them
 * without calling preventDefault, so that xterm.js ignores them and the OS acts on them.
 */
export function leaveToOs(e: KeyLike): boolean {
  if (!e.altKey || e.ctrlKey || e.shiftKey || e.metaKey) return false;
  const vk = e.keyCode || KEYS[e.code]?.[0];
  return vk === VK_F4 || vk === VK_SPACE;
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
const RIGHT_ALT_PRESSED = 0x01;
const LEFT_ALT_PRESSED = 0x02;
const LEFT_CTRL_PRESSED = 0x08;
const SHIFT_PRESSED = 0x10;
const NUMLOCK_ON = 0x20;
const SCROLLLOCK_ON = 0x40;
const CAPSLOCK_ON = 0x80;
const ENHANCED_KEY = 0x100;

const VK_CANCEL = 0x03; // Ctrl+Break
const VK_SPACE = 0x20;
const VK_F4 = 0x73;
const isLetterVk = (vk: number): boolean => vk >= 0x41 && vk <= 0x5a; // VK_A to VK_Z
const isDigitVk = (vk: number): boolean => vk >= 0x30 && vk <= 0x39; // VK_0 to VK_9

/**
 * `KeyboardEvent.code` → [virtual-key code, set-1 scan code]. VK is the fallback for a missing
 * keyCode. Exported for its test only.
 */
export const KEYS: Readonly<Record<string, readonly [number, number]>> = {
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
  // Pause's make code is E1 1D 45; key messages report it as scan code 0x45, not extended.
  Pause: [0x13, 0x45],
};

/**
 * Ctrl+Break: the keyboard sends E0 46, which Windows reports as VK_CANCEL with scan code 0x46,
 * extended. Chromium gives it code "Pause" (like Pause itself) and keyCode VK_CANCEL, so it is
 * recognised by its virtual key. conhost raises CTRL_BREAK_EVENT for a VK_CANCEL key-down with Ctrl.
 */
const CTRL_BREAK_SC = 0x46;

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

/**
 * Whether Ctrl+Alt typed nothing: e.key is then the key's own letter or digit (the browser's
 * fallback), not a character from the layout's AltGr level such as German '@' on Q.
 */
const ctrlAltTypedNothing = (e: KeyLike, vk: number): boolean =>
  (isLetterVk(vk) || isDigitVk(vk)) && e.key.toUpperCase() === String.fromCharCode(vk);

/** The character Windows puts in the key record (uChar). */
function unicodeChar(e: KeyLike, vk: number): number {
  // ToUnicodeEx gives VK_CANCEL ^C, except with Shift or with Ctrl+Alt (US layout, as WT asks it).
  if (vk === VK_CANCEL) return e.shiftKey || (e.ctrlKey && e.altKey) ? 0 : 0x03;
  switch (e.key) {
    case 'Enter': return e.ctrlKey ? 0x0a : 0x0d;
    case 'Backspace': return e.ctrlKey ? 0x7f : 0x08;
    case 'Tab': return 0x09;
    case 'Escape': return 0x1b;
  }
  if (e.ctrlKey && e.altKey) return 0; // Ctrl+Alt that typed a character never reaches here
  // Ctrl+letter is a control character on every layout, taken from the virtual key as conhost
  // does (`_makeCtrlChar(key.virtualKey)`, src/terminal/input/terminalInput.cpp): Russian Ctrl+С is ^C.
  if (e.ctrlKey && isLetterVk(vk)) return vk - 0x40;
  if (!isPrintable(e.key)) return 0; // arrows, F-keys, Home, Delete…
  const cp = e.key.codePointAt(0)!;
  if (!e.ctrlKey || cp === 0x20) return cp;
  return CTRL_PUNCT[e.key] ?? 0;
}

function controlKeyState(e: KeyLike, vk: number): number {
  let cs = 0;
  if (e.shiftKey) cs |= SHIFT_PRESSED;
  if (e.ctrlKey) cs |= LEFT_CTRL_PRESSED;
  if (e.altKey) cs |= e.getModifierState?.('AltGraph') ? RIGHT_ALT_PRESSED : LEFT_ALT_PRESSED;
  if (vk === VK_CANCEL || ENHANCED.has(e.code)) cs |= ENHANCED_KEY;
  if (e.getModifierState?.('NumLock')) cs |= NUMLOCK_ON;
  if (e.getModifierState?.('ScrollLock')) cs |= SCROLLLOCK_ON;
  if (e.getModifierState?.('CapsLock')) cs |= CAPSLOCK_ON;
  return cs;
}

/**
 * The bytes Windows Terminal sends for this key press: a win32-input-mode key-down record followed
 * by its key-up. Returns null when the key should be left to xterm.js: text, IME composition,
 * dead keys, AltGr characters, modifier-only presses, key-ups, the Windows key, a key with no
 * virtual key or scan code (WT drops those too, `Terminal::SendKeyEvent`), or a session that is not
 * in win32-input-mode. It also returns null for the `leaveToOs` keys, but the caller must check
 * `leaveToOs` first: null alone means "give it to xterm.js", which would swallow them.
 */
export function encodeKey(e: KeyLike, win32InputMode: boolean): string | null {
  if (!win32InputMode || e.type !== 'keydown' || e.metaKey) return null;
  if (e.isComposing || e.keyCode === 229 || e.key === 'Dead' || MODIFIER_KEYS.has(e.key)) return null;
  if (leaveToOs(e)) return null;
  // WT drops a record whose vk is 0 or >= 0xff, or whose scan code is 0 once MapVirtualKey has
  // had a go (Terminal::SendKeyEvent, GH#7064 and GH#7495). Without MapVirtualKey, a code missing
  // from KEYS has no scan code, so it is dropped too (and vk is 0 only when the code is missing).
  const known = e.keyCode === VK_CANCEL ? ([VK_CANCEL, CTRL_BREAK_SC] as const) : KEYS[e.code];
  if (!known) return null;
  const [tableVk, sc] = known;
  const vk = e.keyCode || tableVk;
  if (vk >= 0xff) return null;
  if (isPrintable(e.key)) {
    if (!e.ctrlKey && !e.altKey) return null; // text
    if (e.ctrlKey && e.altKey && !ctrlAltTypedNothing(e, vk)) return null; // an AltGr character
  }
  const uc = unicodeChar(e, vk);
  const cs = controlKeyState(e, vk);
  return `\x1b[${vk};${sc};${uc};1;${cs};1_\x1b[${vk};${sc};${uc};0;${cs};1_`;
}
