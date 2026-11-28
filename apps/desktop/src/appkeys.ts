// The keys Kaava takes from the terminal (DESIGN §9, plan Task 12). Windows Terminal takes the same
// ones, so the shell never saw them there either. Every other key reaches the PTY exactly as
// before: Ctrl+K, plain Ctrl+letter, every Ctrl+Alt chord (AltGr included), and Alt+Arrow while
// there is no split. Alt+Shift+Plus and Alt+Shift+Minus split (Task 15), as in Windows Terminal.
// While split, Alt+1 to Alt+4 put the current tab in that pane (Windows Terminal binds no Alt+digit;
// the shells' digit-argument, readline's and PSReadLine's Alt+0…9, keeps them while not split).
// appkeys.test.ts checks that exhaustively against keyhandler.ts.
//
// Keys are matched by their Windows virtual-key code, as Windows Terminal binds them, and by
// exact modifiers: Ctrl+Shift+Alt+Tab is not Ctrl+Shift+Tab.
import type { KeyLike } from './keys';

export type AppAction =
  /** Ctrl+Tab / Ctrl+Shift+Tab: the next / previous tab of the current project (WT's nextTab / prevTab). */
  | 'nextTab'
  | 'prevTab'
  /** Ctrl+Shift+J: the attention queue (inside it, the next item). */
  | 'attention'
  /** Ctrl+Shift+Enter: the composer, "Message team" (the controller plan, M1.3; DESIGN §3). */
  | 'compose'
  /** Ctrl+Shift+S: Start, the one-step playbooks, in the composer (the controller plan, M1.4; DESIGN §5). */
  | 'start'
  /** Alt+Shift+Plus / Alt+Shift+Minus: a split side by side / stacked (WT's splitPane, Task 15). */
  | 'splitSide'
  | 'splitStacked'
  /** Alt+Arrow, only while split (Task 15): the keyboard to the nearest pane that way (WT's moveFocus). */
  | 'paneLeft'
  | 'paneRight'
  | 'paneUp'
  | 'paneDown'
  /** Alt+1 to Alt+4, only while split: the current tab into that pane (swapping with the one there). */
  | 'inPane1'
  | 'inPane2'
  | 'inPane3'
  | 'inPane4';

export interface AppKeyContext {
  /** A split is open (Task 15): only then are Alt+Arrow Kaava's. */
  split: boolean;
}

const VK_TAB = 0x09;
const VK_J = 0x4a;
const VK_RETURN = 0x0d;
const VK_S = 0x53;
/** The `=`/`+` and `-`/`_` keys (VK_OEM_PLUS, VK_OEM_MINUS): WT's "plus" and "minus". */
const VK_OEM_PLUS = 0xbb;
const VK_OEM_MINUS = 0xbd;
const ARROWS: Record<number, AppAction> = { 0x25: 'paneLeft', 0x26: 'paneUp', 0x27: 'paneRight', 0x28: 'paneDown' };

/** The modifiers held, as a set: `C`trl, `S`hift, `A`lt, `M`eta (the Windows key). */
const mods = (ev: KeyLike): string => `${ev.ctrlKey ? 'C' : ''}${ev.shiftKey ? 'S' : ''}${ev.altKey ? 'A' : ''}${ev.metaKey ? 'M' : ''}`;

/**
 * Kaava's action for this key event, or null: the key is the terminal's. Its key-up is Kaava's
 * too (taken, nothing done), so the PTY never sees half a key.
 */
export function appKey(ev: KeyLike, ctx: AppKeyContext): AppAction | null {
  if (ev.type !== 'keydown' && ev.type !== 'keyup') return null;
  const m = mods(ev);
  if (ev.keyCode === VK_TAB && m === 'C') return 'nextTab';
  if (ev.keyCode === VK_TAB && m === 'CS') return 'prevTab';
  if (ev.keyCode === VK_J && m === 'CS') return 'attention';
  if (ev.keyCode === VK_RETURN && m === 'CS') return 'compose';
  if (ev.keyCode === VK_S && m === 'CS') return 'start';
  if (ev.keyCode === VK_OEM_PLUS && m === 'SA') return 'splitSide';
  if (ev.keyCode === VK_OEM_MINUS && m === 'SA') return 'splitStacked';
  if (ctx.split && m === 'A') return ARROWS[ev.keyCode] ?? (ev.keyCode >= 0x31 && ev.keyCode <= 0x34 ? (`inPane${ev.keyCode - 0x30}` as AppAction) : null);
  return null;
}

/** Kaava's keys for the chrome only (DESIGN §9's "chrome only", as Ctrl+1…9). */
export type ChromeAction =
  /** Ctrl+Q: Quit Kaava… (Customize's row). */
  'quit';

const VK_Q = 0x51;

/**
 * Kaava's action for a key pressed outside the terminal (the sidebar, a menu, the window itself),
 * or null. Plain Ctrl+letter always reaches the PTY (§9), so these are never `appKey`s: in the
 * terminal Ctrl+Q stays the shell's (XON), exactly as in Windows Terminal, and main.ts looks at
 * them only for a key-down whose target is not in a terminal.
 */
export function chromeKey(ev: KeyLike): ChromeAction | null {
  return ev.type === 'keydown' && ev.keyCode === VK_Q && mods(ev) === 'C' ? 'quit' : null;
}

/**
 * The tab `step` places from `current` among `tabs` (the current project's, in order), wrapping
 * around; null with none. A current tab not among them (none shown) starts from the first.
 */
export function stepTab<T>(tabs: readonly T[], current: T | null, step: 1 | -1): T | null {
  if (tabs.length === 0) return null;
  const at = current === null ? -1 : tabs.indexOf(current);
  if (at < 0) return step === 1 ? tabs[0] : tabs[tabs.length - 1];
  return tabs[(at + step + tabs.length) % tabs.length];
}
