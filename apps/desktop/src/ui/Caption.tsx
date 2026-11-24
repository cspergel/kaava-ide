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
