// The collisions in the attention queue (the radar plan, Task 8; DESIGN §7c: "the queue lists it
// first, with Show both") and their count on the pill. L1 and CR8 only: L2 isn't a Needs-you item
// (CR1), and L3 is the review cards'. Show both splits the two side by side, the second Watch only;
// Not now dismisses the pair's collisions. Neither acts on an agent (CR6).
import type { JSX } from 'preact';
import { queueItems } from '../state/collisionViews';
import type { Actions, Store } from '../state/store';
import { clockTime, sessionName } from './names';
import { Glyph } from './StateBadge';

/** The queue's collisions now. */
export const queueCollisions = (store: Store): ReturnType<typeof queueItems> => queueItems(store.collisions.value);

/** The pill's part: "1 collision", or nothing. */
export function PillCollisions({ n }: { n: number }): JSX.Element | null {
  if (n === 0) return null;
  return (
    <span class="grp" key="collisions">
      <Glyph state="needsYou" />
      {`${n} collision${n === 1 ? '' : 's'}`}
    </span>
  );
}

/** The queue's Collisions group, before Needs you (none: nothing). */
export function QueueCollisions({ store, actions, done }: { store: Store; actions: Actions; done: () => void }): JSX.Element | null {
  const items = queueCollisions(store);
  if (items.length === 0) return null;
  return (
    <section aria-label="Collisions">
      <h5 class="q-group">Collisions</h5>
      <ul class="q-list">
        {items.map((it) => {
          const [a, b] = it.sessions;
          const names = it.sessions.map((s) => sessionName(store, s)).join(' and ');
          const more = it.files > 1 ? ` (and ${it.files - 1} more)` : '';
          return (
            <li class="q-item needsYou" key={it.ids.join(' ')} data-collision={it.ids[0]}>
              <Glyph state="needsYou" />
              <span class="t">{names}</span>
              <time dateTime={new Date(it.at).toISOString()}>{clockTime(it.at)}</time>
              <span class="d">{it.level === 'edited_outside' ? `Edited ${it.file}${more} in the shared copy after it was isolated` : `Both edited ${it.file}${more}; Kaava can't tell whether the edits conflict`}</span>
              <span class="acts">
                {b !== undefined && actions.showBoth ? (
                  <button type="button" class="btn" onClick={() => { done(); actions.showBoth!(a, b); }}>
                    Show both
                  </button>
                ) : (
                  <button type="button" class="btn" onClick={() => { done(); actions.activate(a); }}>
                    Open session
                  </button>
                )}
                {actions.dismissCollision && (
                  <button type="button" class="btn btn-ghost" onClick={() => actions.dismissCollision!(it.ids)}>
                    Not now
                  </button>
                )}
              </span>
            </li>
          );
        })}
      </ul>
    </section>
  );
}
