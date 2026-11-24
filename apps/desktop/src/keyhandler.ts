import { appKey, type AppAction, type AppKeyContext } from './appkeys';
import { encodeKitty, type Layout } from './kitty';
import { browserLayout, clipboardAction, encodeKey, kittyKey, leaveToOs, typesText, type KeyLike } from './keys';

/**
 * What the terminal's custom key handler does with a key event (main.ts carries it out):
 * - `os`: return false without preventDefault, so xterm.js ignores it and Windows acts on it
 *   (Alt+F4 closes the window, Alt+Space opens the system menu).
 * - `copy`: copy the selection, if there is one (never an empty string); preventDefault.
 * - `paste`: return false without preventDefault, so the browser fires its native `paste`
 *   event, which main.ts filters and hands to `Terminal.paste`.
 * - `send`: send `data` (a win32-input-mode key record, or kitty / legacy VT bytes) through
 *   `Terminal.input`, then preventDefault and stopPropagation, or the browser acts on the key too
 *   (Shift+Enter's keypress adds a `\r`, Tab moves focus, WebView2 shortcuts fire).
 * - `none`: send nothing, but preventDefault and stopPropagation as for `send` (the kitty encoder
 *   sends nothing for this key, as WT does: a modifier press without flag 8, Alt+Numpad digits).
 * - `xterm`: return true and let xterm.js handle it (text, IME, key-ups, non-win32 sessions).
 * - `app`: one of Kaava's own keys (appkeys.ts, DESIGN §9): carry out `action` on the key-down,
 *   preventDefault and stopPropagation; nothing reaches the PTY.
 */
export type KeyDecision =
  | { do: 'os' }
  | { do: 'copy' }
  | { do: 'paste' }
  | { do: 'send'; data: string }
  | { do: 'none' }
  | { do: 'xterm' }
  | { do: 'app'; action: AppAction };

/** The session's kitty keyboard state, as the key handler needs it. */
export interface KittyInput {
  /** The app's kitty flags (0: off); only when the supervisor tracks them (FEATURE_KITTY). */
  flags: number;
  /** DECCKM (xterm.js `modes.applicationCursorKeysMode`). */
  cursorKeys: boolean;
  /** The layout map (Keyboard Map API), if the webview gave one. */
  layoutMap?: ReadonlyMap<string, string> | null;
  /** Tests: the layout lookup to use instead of the browser's. */
  layout?: Layout;
}

const ALL_KEYS = 8;

/**
 * The order matters: `encodeKey` returns null for the OS keys too, and null means "xterm.js".
 * WT's own key bindings (copy, paste, the OS keys) come first whatever the app asked for; then, as
 * in WT's `TerminalInput::HandleKey`, kitty flags other than 0 mean the kitty encoder for every
 * key (Ctrl+letter, Esc and the keypad included), and only otherwise win32-input-mode. Kaava's own
 * keys (`app`, only when given: the terminal of the app passes them) come after the clipboard and
 * before both encoders, as WT's key bindings do.
 */
export function decideKey(ev: KeyLike & { repeat?: boolean }, hasSelection: boolean, win32: boolean, kitty: KittyInput | null = null, app?: AppKeyContext): KeyDecision {
  if (leaveToOs(ev)) return { do: 'os' };
  const clip = clipboardAction(ev, hasSelection);
  if (clip !== 'passthrough') return { do: clip };
  const action = app ? appKey(ev, app) : null;
  if (action) return { do: 'app', action };
  if (kitty && kitty.flags !== 0) return decideKitty(ev, kitty);
  const data = encodeKey(ev, win32);
  return data === null ? { do: 'xterm' } : { do: 'send', data };
}

/**
 * Key-downs that type text (without flag 8), IME composition and dead keys go to xterm.js, which
 * sends what WT's encoder would (the character). Key-ups are encoded too: with flag 2 (event
 * types) WT reports releases, sent here on the real release; without it they send nothing.
 */
function decideKitty(ev: KeyLike & { repeat?: boolean }, kitty: KittyInput): KeyDecision {
  if (ev.type !== 'keydown' && ev.type !== 'keyup') return { do: 'xterm' };
  if (ev.isComposing || ev.keyCode === 229 || ev.key === 'Dead') return { do: 'xterm' };
  // The Windows key with another key is the OS's; alone it is reported only with flag 8.
  if (ev.metaKey && !(ev.key === 'Meta' || ev.key === 'OS')) return { do: 'xterm' };
  if (ev.type === 'keydown' && !(kitty.flags & ALL_KEYS) && typesText(ev)) return { do: 'xterm' };
  const key = kittyKey(ev);
  if (!key) return { do: 'xterm' };
  const data = encodeKitty(key, kitty.flags, kitty.layout ?? browserLayout(ev, kitty.layoutMap), { cursorKeys: kitty.cursorKeys });
  if (data) return { do: 'send', data };
  return ev.type === 'keydown' ? { do: 'none' } : { do: 'xterm' };
}
