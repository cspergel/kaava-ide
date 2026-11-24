// The Windows caption buttons in Kaava's own title bar (DESIGN §2, plan Task 11): minimize,
// maximize or restore, and close, 46 px wide, with Windows' own glyphs (Segoe Fluent Icons, which
// Windows 11 ships; Segoe MDL2 Assets on Windows 10), close turning red on hover. Not in the tab
// order, as in Windows Terminal: Alt+Space opens the system menu for the keyboard. The rest of the
// top bar is the window's drag region (index.html), where a double-click maximizes.
import type { JSX } from 'preact';
import type { Actions, Store } from '../state/store';

interface Props {
  store: Store;
  actions: Actions;
}

/** Segoe Fluent Icons' ChromeMinimize, ChromeMaximize, ChromeRestore and ChromeClose. */
export const GLYPHS = { minimize: '\uE921', maximize: '\uE922', restore: '\uE923', close: '\uE8BB' } as const;

export function CaptionButtons({ store, actions }: Props): JSX.Element {
  const max = store.maximized.value;
  return (
    <div class="caption">
      <button type="button" tabIndex={-1} aria-label="Minimize" title="Minimize" onClick={() => actions.minimize()}>
        <span aria-hidden="true">{GLYPHS.minimize}</span>
      </button>
      <button type="button" tabIndex={-1} aria-label={max ? 'Restore' : 'Maximize'} title={max ? 'Restore Down' : 'Maximize'} onClick={() => actions.toggleMaximize()}>
        <span aria-hidden="true">{max ? GLYPHS.restore : GLYPHS.maximize}</span>
      </button>
      <button type="button" tabIndex={-1} class="close" aria-label="Close" title="Close" onClick={() => actions.closeWindow()}>
        <span aria-hidden="true">{GLYPHS.close}</span>
      </button>
    </div>
  );
}

const CLICKABLE_TAGS = new Set(['A', 'BUTTON', 'INPUT', 'SELECT', 'TEXTAREA', 'LABEL', 'SUMMARY']);
const INTERACTIVE_ROLES = new Set(['button', 'link', 'menuitem', 'tab', 'checkbox', 'radio', 'switch', 'option']);

/**
 * Whether `target` is in the window's drag region, by the rule of Tauri's own drag script (tauri
 * 2.12, `src/window/scripts/drag.js`), so that a right-click opens the system menu exactly where a
 * press would drag the window. From the target up: a clickable element (a button, a link, a form
 * field, an interactive role, a tab stop, contenteditable) not itself marked blocks; `"false"`
 * blocks; `"deep"` covers its whole subtree; a bare mark covers only itself.
 */
export function isDragRegion(target: EventTarget | null): boolean {
  for (let el = target instanceof HTMLElement ? target : null; el; el = el.parentElement) {
    const attr = el.getAttribute('data-tauri-drag-region');
    const clickable =
      CLICKABLE_TAGS.has(el.tagName) ||
      (el.hasAttribute('contenteditable') && el.getAttribute('contenteditable') !== 'false') ||
      (el.hasAttribute('tabindex') && el.getAttribute('tabindex') !== '-1') ||
      INTERACTIVE_ROLES.has(el.getAttribute('role') ?? '');
    if (clickable && attr === null) return false;
    if (attr === null) continue;
    if (attr === 'false') return false;
    if (attr === 'deep') return true;
    if (attr === '' || attr === 'true') return el === target;
  }
  return false;
}
