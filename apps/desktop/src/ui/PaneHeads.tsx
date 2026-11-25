// The split panes' headers (DESIGN §7b, plan Task 15), in #paneheads over #panes: main.ts owns the
// panes and their terminals; this draws, for each of the two to four panes, its 58 px header and
// its frame, on one row: the terminal's chip and session (a picker: which of the project's
// terminals the pane shows), its project, its state badge, "Typing here" or the dashed "Watch
// only", the lock toggle and ⋯ (Watch only, Remove from split). DESIGN's second line holds the
// checkout chip, not built, so the row is one (the owner's review). The typing pane has the gold
// frame. A Watch-only pane pressed says so for 2.5 s. Each cell sits in its box of the
// arrangement (split.ts BOXES, as `--x --y --w --h`), as main.ts places its pane.
import type { JSX } from 'preact';
import { BOXES, type PaneIndex } from '../split';
import { titleWords } from '../state/status';
import type { Actions, SplitView, Store } from '../state/store';
import { Chip } from './Chip';
import { Icon } from './icons';
import { projectName, sessionName } from './names';
import { rectOf } from './Popover';
import { StateBadge } from './StateBadge';

interface Props {
  store: Store;
  actions: Actions;
}

/** A pane's box as the custom properties styles.css and shell.css place it by. */
const boxStyle = (box: readonly number[]): Record<string, string> => Object.fromEntries(box.map((v, i) => [`--${'xywh'[i]}`, String(v)]));

function PaneHead({ store, actions, split, pane }: Props & { split: SplitView; pane: PaneIndex }): JSX.Element {
  const { session, locked } = split.panes[pane];
  const typing = split.typing === pane;
  const view = store.status.value.sessions.get(session);
  const facts = store.sessions.value.find((s) => s.id === session);
  // The title in words (no spinner glyph): it is not sent again as the glyph turns (signals.rs).
  const name = titleWords(view?.title) ?? sessionName(store, session);
  const project = facts ? projectName(store, facts.project) : '';
  const menu = store.overlay.value;
  const open = menu?.kind === 'pane' && menu.pane === pane;
  const picking = menu?.kind === 'picker' && menu.pane === pane;
  const label = `${name}, ${project}${typing ? ', typing here' : ''}${locked ? ', watch only' : ''}`;
  return (
    <section
      class={`cell cell-${'abcd'[pane]}${typing ? ' typing' : ''}${locked ? ' watch' : ''}`}
      data-pane={pane}
      style={boxStyle(BOXES[split.arrangement][pane])}
      aria-label={label}
    >
      <div class="pane-head" onMouseDown={(e) => !typing && !(e.target as Element).closest('button') && actions.typeIn(pane)}>
        <div class="ph1">
          <button
            type="button"
            class="pick"
            data-opens={`picker-${pane}`}
            aria-haspopup="menu"
            aria-expanded={picking}
            aria-label={`Pane ${pane + 1} shows ${name}. Choose its terminal`}
            onClick={(e) => (store.overlay.value = picking ? null : { kind: 'picker', anchor: rectOf(e.currentTarget), pane })}
          >
            {facts && <Chip n={facts.chip} />}
            <b>{name}</b>
            <Icon name="chevDown" class="i-sm" />
          </button>
          <span class="proj-l">{project}</span>
          {view && view.state !== 'idle' && view.state !== 'starting' && <StateBadge state={view.state} />}
          <span class="grow" />
          {typing ? (
            <span class="typing-here" title="Typing here">
              <Icon name="kbd" />
              <span class="t">Typing here</span>
            </span>
          ) : locked ? (
            <span class="watchb" title="Watch only">
              <Icon name="lock" />
              <span class="t">Watch only</span>
            </span>
          ) : null}
        </div>
        <div class="ph2">
          <button
            type="button"
            class="icon-btn"
            aria-pressed={locked}
            aria-label={locked ? 'Watch only is on. Allow typing in this pane' : 'Watch only: refuse typing in this pane'}
            title={locked ? 'Unlock: allow typing' : 'Watch only'}
            onClick={() => actions.lockPane(pane, !locked)}
          >
            <Icon name={locked ? 'lock' : 'unlock'} />
          </button>
          <button
            type="button"
            class="icon-btn"
            data-opens={`pane-${pane}`}
            aria-haspopup="menu"
            aria-expanded={open}
            aria-label="Pane options"
            onClick={(e) => (store.overlay.value = open ? null : { kind: 'pane', anchor: rectOf(e.currentTarget), pane })}
          >
            <Icon name="more" />
          </button>
        </div>
      </div>
      {split.notice === pane && (
        <div class="watch-note" role="status">
          Watch only: typing is off here. Unlock to type.
        </div>
      )}
    </section>
  );
}

export function PaneHeads(props: Props): JSX.Element | null {
  const split = props.store.split.value;
  if (!split) return null;
  return (
    <div class="cells" data-arrangement={split.arrangement}>
      {split.panes.map((_, i) => (
        <PaneHead {...props} split={split} pane={i} key={i} />
      ))}
    </div>
  );
}
