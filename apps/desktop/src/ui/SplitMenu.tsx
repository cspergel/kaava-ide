// The tab row's Split ▾ (DESIGN §7b, plan Task 15): Side by side, Stacked, One session. Two panes
// only (three and four are Phase 1's). An arrangement that needs more sessions than the project
// has is disabled. Also a split pane's ⋯ menu: Watch only, Remove from split.
import type { JSX } from 'preact';
import type { Arrangement, PaneIndex } from '../split';
import type { Actions, Rect, Store } from '../state/store';
import { Icon } from './icons';
import { Popover, rectOf, type CloseReason } from './Popover';

interface Props {
  store: Store;
  actions: Actions;
}

/** The current project's live sessions (a split needs two). */
function sessionsHere(store: Store): number {
  const project = store.current.value;
  return store.sessions.value.filter((s) => s.project === project && !s.orphan).length;
}

export function SplitButton({ store }: Props): JSX.Element {
  const open = store.overlay.value?.kind === 'split';
  const on = store.split.value !== null;
  return (
    <button
      type="button"
      class="btn split-btn"
      data-opens="split"
      aria-haspopup="menu"
      aria-expanded={open}
      aria-pressed={on}
      title="Split: two sessions at once (Alt+Shift+Plus, Alt+Shift+Minus)"
      disabled={store.shown.value === null}
      onClick={(e) => (store.overlay.value = open ? null : { kind: 'split', anchor: rectOf(e.currentTarget) })}
    >
      <Icon name="split" />
      <span class="t">Split</span>
      <Icon name="chevDown" class="i-sm" />
    </button>
  );
}

const ROWS: Array<{ arrangement: Arrangement; label: string; keys: string; icon: 'split' | 'stacked' }> = [
  { arrangement: 'side', label: 'Side by side', keys: 'Alt Shift +', icon: 'split' },
  { arrangement: 'stacked', label: 'Stacked', keys: 'Alt Shift −', icon: 'stacked' },
];

export function SplitMenu({ store, actions, anchor, onClose }: Props & { anchor: Rect; onClose: (r: CloseReason) => void }): JSX.Element {
  const split = store.split.value;
  const enough = sessionsHere(store) >= 2;
  const pick = (arrangement: Arrangement | null): void => {
    onClose('escape');
    actions.setSplit(arrangement);
  };
  return (
    <Popover anchor={anchor} align="end" role="menu" label="Split" class="menu split-menu" trigger="split" onClose={onClose}>
      {ROWS.map((r) => (
        <button
          type="button"
          role="menuitemradio"
          class="menu-row"
          key={r.arrangement}
          aria-checked={split?.arrangement === r.arrangement}
          disabled={!enough}
          onClick={() => pick(r.arrangement)}
        >
          <Icon name={r.icon} />
          <span class="lbl">
            {r.label}
            <small>{enough ? 'Two sessions' : 'Needs two sessions in this project'}</small>
          </span>
          <kbd>{r.keys}</kbd>
        </button>
      ))}
      <div class="menu-sep" />
      <button type="button" role="menuitemradio" class="menu-row" aria-checked={split === null} onClick={() => pick(null)}>
        <Icon name="terminal" />
        <span class="lbl">One session (no split)</span>
      </button>
      <div class="menu-foot">
        One pane takes your typing; <kbd>Alt</kbd> + arrows moves it, as in Windows Terminal.
      </div>
    </Popover>
  );
}

/** A split pane's ⋯: Watch only (a checkbox) and Remove from split (its session keeps running). */
export function PaneMenu({ store, actions, anchor, pane, onClose }: Props & { anchor: Rect; pane: PaneIndex; onClose: (r: CloseReason) => void }): JSX.Element {
  const locked = store.split.value?.panes[pane].locked ?? false;
  const pick = (act: () => void): void => {
    onClose('escape');
    act();
  };
  return (
    <Popover anchor={anchor} align="end" role="menu" label="Pane options" class="menu" trigger={`pane-${pane}`} onClose={onClose}>
      <button type="button" role="menuitemcheckbox" class="menu-row" aria-checked={locked} onClick={() => pick(() => actions.lockPane(pane, !locked))}>
        <Icon name="lock" />
        <span class="lbl">Watch only</span>
      </button>
      <button type="button" role="menuitem" class="menu-row" onClick={() => pick(() => actions.removePane(pane))}>
        <Icon name="x" />
        <span class="lbl">Remove from split</span>
        <span class="hint">keeps it running</span>
      </button>
    </Popover>
  );
}
