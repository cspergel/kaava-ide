// The project binders' UI chunk (the binders plan, Task 6; W11): the project menus and dialogs,
// loaded on the first menu (binders/lazy.ts `Part`). So far the breadcrumb's ▾, moved here from
// the main bundle (ui/Header.tsx) to make room for the binders' glue there.
import type { JSX } from 'preact';
import type { Actions, Rect, Store } from '../state/store';
import { Popover, type CloseReason } from '../ui/Popover';
import { Glyph } from '../ui/StateBadge';

interface Props {
  store: Store;
  actions: Actions;
}

/** The breadcrumb's ▾: every shown project, with its state, to switch to. */
export function ProjectMenu({ store, actions, anchor, onClose }: Props & { anchor: Rect; onClose: (r: CloseReason) => void }): JSX.Element {
  const rows = new Map(store.status.value.rows.map((r) => [r.project, r]));
  return (
    <Popover anchor={anchor} role="menu" label="Projects" class="menu" trigger="projects" onClose={onClose}>
      {store.projects.value.map((p) => {
        const row = rows.get(p.key);
        return (
          <button
            type="button"
            role="menuitemradio"
            aria-checked={p.key === store.current.value}
            class="menu-row"
            key={p.key}
            data-autofocus={p.key === store.current.value ? '' : undefined}
            onClick={() => {
              onClose('done');
              actions.openProject(p.key);
            }}
          >
            <Glyph state={row?.state ?? 'idle'} />
            <span class="lbl">{p.name}</span>
            <span class="hint">{row?.counts ?? 'Idle'}</span>
          </button>
        );
      })}
    </Popover>
  );
}
