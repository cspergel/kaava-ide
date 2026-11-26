// Peek's way in, in the main bundle (the Spy plan, Task 6): the card's Peek button, the tab row's
// Previews button, and the two layers that load ui/Peek.tsx (its own chunk) the first time a Peek
// opens or a project's preview grid is on. Until then nothing of Peek is loaded or running.
import type { ComponentType, JSX } from 'preact';
import { useEffect, useState } from 'preact/hooks';
import type { PeekUi } from '../peek';
import type { Actions, SessionFacts, Store } from '../state/store';
import { Icon } from './icons';
import { rectOf } from './Popover';

type PeekModule = typeof import('./Peek');
type LayerProps = Parameters<PeekModule['PeekPopover']>[0];
let loaded: PeekModule | null = null;

/** Peek's chunk: loaded once, on the first `need`, then kept. */
function usePeekModule(need: boolean): PeekModule | null {
  const [m, setM] = useState<PeekModule | null>(() => loaded);
  useEffect(() => {
    if (!need || m) return;
    let live = true;
    void import('./Peek').then((mod) => {
      loaded = mod;
      if (live) setM(() => mod);
    });
    return () => {
      live = false;
    };
  }, [need]);
  return m;
}

/** The open Peek, fixed over the window (rendered by main.ts into a layer of its own). */
export function PeekLayer(props: LayerProps): JSX.Element | null {
  const open = props.ui.open.value !== null;
  const m = usePeekModule(open);
  const Popover = m?.PeekPopover as ComponentType<LayerProps> | undefined;
  return open && Popover ? <Popover {...props} /> : null;
}

/** The preview grid under the stage, for a project that has it on. */
export function GridLayer(props: LayerProps): JSX.Element | null {
  const on = props.ui.gridOn(props.store.current.value);
  const m = usePeekModule(on);
  const Grid = m?.PreviewGrid as ComponentType<LayerProps> | undefined;
  return on && Grid ? <Grid {...props} /> : null;
}

/** A rail card's Peek button (D6: the card's click keeps opening its terminal). */
export function PeekButton({ actions, facts }: { actions: Actions; facts: SessionFacts }): JSX.Element | null {
  const ui = actions.peek;
  if (!ui || !facts.alive) return null;
  const open = ui.open.value?.session === facts.id && ui.open.value.from === 'card';
  return (
    <button
      type="button"
      class="icon-btn peek-btn"
      data-opens="peek"
      aria-label={`Peek ${facts.title}`}
      title="Peek: a live picture of its screen (Space)"
      aria-expanded={open}
      onClick={(e) => ui.show(facts.id, rectOf(e.currentTarget.closest('.card') ?? e.currentTarget), 'card', false)}
    >
      <Icon name="eye" />
    </button>
  );
}

/** Space on a focused rail card opens its Peek (D6); Enter and a click still open its terminal. */
export function peekKey(e: KeyboardEvent, actions: Actions, facts: SessionFacts): void {
  if (e.key !== ' ' || e.repeat || !actions.peek || !facts.alive) return;
  e.preventDefault();
  const card = (e.currentTarget as Element).closest('.card') ?? (e.currentTarget as Element);
  actions.peek.show(facts.id, rectOf(card), 'card', false);
}

/** The tab row's Previews: the current project's preview grid on or off (DESIGN §6, off by default). */
export function PreviewsButton({ store, actions }: { store: Store; actions: Actions }): JSX.Element | null {
  const ui = actions.peek;
  const project = store.current.value;
  if (!ui || project === null) return null;
  const on = ui.gridOn(project);
  return (
    <button type="button" class="btn previews-btn" aria-pressed={on} title="Previews: live pictures of this project's other terminals" onClick={() => ui.toggleGrid(project)}>
      <Icon name="eye" />
      <span class="t">Previews</span>
    </button>
  );
}
