// The tab row's Split ▾ (DESIGN §7b): Side by side, Stacked, One + two, Three columns, Grid, and
// One session. An arrangement that needs more sessions than the project has is disabled. Also a
// split pane's ⋯ menu (Watch only, Remove from split), a tab's right-click menu (Show in pane 1 to
// 4) and a pane header's picker (which of the project's terminals the pane shows): each terminal
// with its chip, and where it is now.
import type { JSX } from 'preact';
import { paneCount, type Arrangement, type PaneIndex } from '../split';
import type { Actions, Rect, SessionFacts, Store } from '../state/store';
import type { SessionId } from '../state/status';
import { Chip } from './Chip';
import { Icon, type IconName } from './icons';
import { Popover, rectOf, type CloseReason } from './Popover';

interface Props {
  store: Store;
  actions: Actions;
}

type MenuProps = Props & { anchor: Rect; onClose: (r: CloseReason) => void };

/** The current project's live sessions: the terminals a pane can show. */
function sessionsHere(store: Store): SessionFacts[] {
  const project = store.current.value;
  return store.sessions.value.filter((s) => s.project === project && !s.orphan);
}

/** Where a session is: "Pane 2", or "Not shown". */
function whereIs(store: Store, id: SessionId): string {
  const split = store.split.value;
  const at = split ? split.panes.findIndex((p) => p.session === id) : store.shown.value === id ? 0 : -1;
  return at < 0 ? 'Not shown' : `Pane ${at + 1}`;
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
      title="Split: up to four sessions at once (Alt+Shift+Plus, Alt+Shift+Minus)"
      disabled={store.shown.value === null}
      onClick={(e) => (store.overlay.value = open ? null : { kind: 'split', anchor: rectOf(e.currentTarget) })}
    >
      <Icon name="split" />
      <span class="t">Split</span>
      <Icon name="chevDown" class="i-sm" />
    </button>
  );
}

const ROWS: Array<{ arrangement: Arrangement; label: string; keys?: string; icon: IconName }> = [
  { arrangement: 'side', label: 'Side by side', keys: 'Alt Shift +', icon: 'split' },
  { arrangement: 'stacked', label: 'Stacked', keys: 'Alt Shift −', icon: 'stacked' },
  { arrangement: 'main3', label: 'One + two', icon: 'main3' },
  { arrangement: 'cols3', label: 'Three columns', icon: 'cols3' },
  { arrangement: 'grid', label: 'Grid', icon: 'grid' },
];
const WORDS = ['', '', 'Two', 'Three', 'Four'];

export function SplitMenu({ store, actions, anchor, onClose }: MenuProps): JSX.Element {
  const split = store.split.value;
  const here = sessionsHere(store).length;
  const pick = (arrangement: Arrangement | null): void => {
    onClose('escape');
    actions.setSplit(arrangement);
  };
  return (
    <Popover anchor={anchor} align="end" role="menu" label="Split" class="menu split-menu" trigger="split" onClose={onClose}>
      {ROWS.map((r) => {
        const n = paneCount(r.arrangement);
        return (
          <button type="button" role="menuitemradio" class="menu-row" key={r.arrangement} aria-checked={split?.arrangement === r.arrangement} disabled={here < n} onClick={() => pick(r.arrangement)}>
            <Icon name={r.icon} />
            <span class="lbl">
              {r.label}
              <small>{here >= n ? `${WORDS[n]} sessions` : `Needs ${WORDS[n].toLowerCase()} sessions in this project`}</small>
            </span>
            {r.keys && <kbd>{r.keys}</kbd>}
          </button>
        );
      })}
      <div class="menu-sep" />
      <button type="button" role="menuitemradio" class="menu-row" aria-checked={split === null} onClick={() => pick(null)}>
        <Icon name="terminal" />
        <span class="lbl">One session (no split)</span>
      </button>
      <div class="menu-foot">
        One pane takes your typing; <kbd>Alt</kbd> + arrows moves it, as in Windows Terminal. <kbd>Alt</kbd> + <kbd>1</kbd>…<kbd>4</kbd> puts the current tab in that pane; drag a tab onto a pane to show it there.
      </div>
    </Popover>
  );
}

/** A split pane's ⋯: Watch only (a checkbox) and Remove from split (its session keeps running). */
export function PaneMenu({ store, actions, anchor, pane, onClose }: MenuProps & { pane: PaneIndex }): JSX.Element {
  const locked = store.split.value?.panes[pane]?.locked ?? false;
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

/**
 * A tab's right-click menu: Show in pane 1 to 4. The pane it is in is checked; a pane past the
 * split's last makes the split as big, and needs as many sessions in the project.
 */
export function TabMenu({ store, actions, anchor, session, onClose }: MenuProps & { session: SessionId }): JSX.Element {
  const facts = store.sessions.value.find((s) => s.id === session);
  const here = sessionsHere(store).length;
  const where = whereIs(store, session);
  const split = store.split.value !== null;
  return (
    <Popover anchor={anchor} role="menu" label={`${facts?.title ?? 'Tab'}: show in a pane`} class="menu" trigger="tab" onClose={onClose}>
      {facts && (
        <div class="menu-title">
          <Chip n={facts.chip} /> {facts.title}
        </div>
      )}
      {[0, 1, 2, 3].map((pane) => (
        <button
          type="button"
          role="menuitemradio"
          class="menu-row"
          key={pane}
          aria-checked={where === `Pane ${pane + 1}`}
          disabled={!facts || facts.orphan || pane >= Math.max(here, 1)}
          onClick={() => {
            onClose('escape');
            actions.showIn(session, pane);
          }}
        >
          <span class="lbl">Show in pane {pane + 1}</span>
          {/* Alt+N is Kaava's only while split (otherwise the shell's). */}
          {split && <kbd>Alt {pane + 1}</kbd>}
        </button>
      ))}
    </Popover>
  );
}

/** A pane header's picker: each of the project's terminals, by chip, and where it is; one picked is shown in this pane. */
export function PanePicker({ store, actions, anchor, pane, onClose }: MenuProps & { pane: PaneIndex }): JSX.Element {
  const shown = store.split.value?.panes[pane]?.session;
  return (
    <Popover anchor={anchor} role="menu" label={`Pane ${pane + 1} shows`} class="menu picker" trigger={`picker-${pane}`} onClose={onClose}>
      {[...sessionsHere(store)]
        .sort((a, b) => a.chip - b.chip)
        .map((s) => (
          <button
            type="button"
            role="menuitemradio"
            class="menu-row"
            key={s.id}
            aria-checked={s.id === shown}
            onClick={() => {
              onClose('escape');
              actions.showIn(s.id, pane);
            }}
          >
            <Chip n={s.chip} />
            <span class="lbl">{s.title}</span>
            <span class="hint">{whereIs(store, s.id)}</span>
          </button>
        ))}
    </Popover>
  );
}
