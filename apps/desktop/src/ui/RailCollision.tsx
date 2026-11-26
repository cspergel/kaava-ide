// A rail card's collision line (the radar plan, Task 8; DESIGN §7c): "Collision with ② · 3 files",
// which shows the other session when clicked. CR8's alert: "Edited the shared copy · 1 file". CR3's
// note on a lead: "Within this session: 2 subagents edited x.rs" (words only, never Needs you). It's
// one line of fixed height (radar.css `.rail-coll`): an update changes its words, never the card's
// height (the Spy's A1 lesson). It's absent while the session collides in nothing, and reads only
// its own computed until then, so another card's collision leaves this one alone.
import type { JSX } from 'preact';
import { useComputed } from '@preact/signals';
import type { RailLine } from '../state/collisions';
import { railLineFor } from '../state/collisionViews';
import type { Actions, Store } from '../state/store';
import { Chip } from './Chip';

const files = (n: number): string => `${n} file${n === 1 ? '' : 's'}`;

export function RailCollision({ store, actions, session }: { store: Store; actions: Actions; session: number }): JSX.Element | null {
  // A string, so an equal line doesn't render the card's line again.
  const key = useComputed(() => {
    const l = railLineFor(store.collisions.value, session);
    return l ? JSON.stringify(l) : '';
  }).value;
  if (!key) return null;
  const l = JSON.parse(key) as RailLine;
  if (l.kind === 'within') {
    return (
      <p class="rail-coll" data-kind="within" title="Two of this session's subagents edited the same file. The session owns them: it can give them their own worktrees.">
        {`Within this session: ${l.files === 1 ? `2 subagents edited ${l.file}` : `subagents edited the same ${files(l.files)}`}`}
      </p>
    );
  }
  if (l.kind === 'outside' || l.other === null) {
    return (
      <button type="button" class="rail-coll" data-kind="outside" onClick={() => actions.activate(session)}>
        {`Edited the shared copy · ${files(l.files)}`}
      </button>
    );
  }
  const other = l.other;
  const facts = store.sessions.value.find((s) => s.id === other);
  const title = facts?.title ?? `S${String(other).padStart(2, '0')}`;
  const what = l.level === 'changed_under' ? 'Changed while' : 'Collision with';
  return (
    <button type="button" class="rail-coll" data-kind="with" aria-label={`${what} ${title} · ${files(l.files)}: show ${title}`} onClick={() => actions.activate(other)}>
      {what}
      {facts ? <Chip n={facts.chip} /> : ` ${title} `}
      {l.level === 'changed_under' ? 'worked' : ''}
      {` · ${files(l.files)}`}
    </button>
  );
}
