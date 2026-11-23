import { clipboardAction, encodeKey, leaveToOs, type KeyLike } from './keys';

/**
 * What the terminal's custom key handler does with a key event (main.ts carries it out):
 * - `os`: return false without preventDefault, so xterm.js ignores it and Windows acts on it
 *   (Alt+F4 closes the window, Alt+Space opens the system menu).
 * - `copy`: copy the selection, if there is one (never an empty string); preventDefault.
 * - `paste`: return false without preventDefault, so the browser fires its native `paste`
 *   event, which main.ts filters and hands to `Terminal.paste`.
 * - `send`: send `data` (a win32-input-mode key record) through `Terminal.input`, then
 *   preventDefault and stopPropagation, or the browser acts on the key too (Shift+Enter's
 *   keypress adds a `\r`, Tab moves focus, WebView2 shortcuts fire).
 * - `xterm`: return true and let xterm.js handle it (text, IME, key-ups, non-win32 sessions).
 */
export type KeyDecision = { do: 'os' } | { do: 'copy' } | { do: 'paste' } | { do: 'send'; data: string } | { do: 'xterm' };

/** The order matters: `encodeKey` returns null for the OS keys too, and null means "xterm.js". */
export function decideKey(ev: KeyLike, hasSelection: boolean, win32: boolean): KeyDecision {
  if (leaveToOs(ev)) return { do: 'os' };
  const clip = clipboardAction(ev, hasSelection);
  if (clip !== 'passthrough') return { do: clip };
  const data = encodeKey(ev, win32);
  return data === null ? { do: 'xterm' } : { do: 'send', data };
}
