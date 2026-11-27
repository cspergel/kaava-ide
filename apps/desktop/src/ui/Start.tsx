// Start (the controller plan, M1.4; DESIGN §5, cut down): a popover at the composer's left with
// the five one-step playbooks (state/playbooks.ts), in its own chunk, loaded the first time Start
// opens. A chip fills To (the project's lead tab), Mode and the text, the caret where the user's
// words go; nothing is sent until Enter. "Start a new Claude tab for this" (MC7) starts a plain
// Claude tab on the click, exactly as the + menu does, and makes it the message's recipient.
import type { JSX } from 'preact';
import { fill, PLAYBOOKS } from '../state/playbooks';
import { MODE_LABEL } from '../state/composeLogic';
import type { Actions, Rect, Store } from '../state/store';
import { Popover, type CloseReason } from './Popover';
import { StartPresets } from './StartPresets';

interface Props {
  store: Store;
  actions: Actions;
  anchor: Rect;
  onClose: (reason: CloseReason) => void;
}

export function Start({ store, actions, anchor, onClose }: Props): JSX.Element {
  const c = store.composer;
  return (
    <Popover anchor={anchor} up role="menu" label="Start" class="menu start" trigger="start" onClose={onClose}>
      <StartPresets store={store} onClose={onClose} part="saved" />
      {PLAYBOOKS.map((p) => (
        <button
          type="button"
          role="menuitem"
          class="menu-row"
          key={p.id}
          onClick={() => {
            c.play({ mode: p.mode, ...fill(p) });
            onClose('done');
          }}
        >
          <span class="lbl">{p.label}</span>
          <span class="hint">
            {MODE_LABEL[p.mode]} · suits /effort {p.effort}
          </span>
        </button>
      ))}
      <StartPresets store={store} onClose={onClose} part="more" />
      <div class="menu-sep" />
      <button
        type="button"
        role="menuitem"
        class="menu-row"
        onClick={() => {
          c.newTab(() => actions.spawn('claude'));
          onClose('done');
        }}
      >
        <span class="lbl">Start a new Claude tab for this</span>
        <span class="hint">sends once it is ready</span>
      </button>
    </Popover>
  );
}
