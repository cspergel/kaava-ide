// The agent rail (plan Task 9, DESIGN §2): the current project's sessions as cards, and its
// Recent Activity, with today's data. A card per session (keyed, so a state change re-renders it
// in place): its identity glyph, title, program and state, Open (shows it) and ⋯ (its actions).
// Recent Activity is the status model's last 8 state changes of this project, with clock times.
// Lead / subagent / teammate roles, progress and Team Controls need Claude's transcripts (Phase 1),
// and are named once, in muted text: nothing is guessed (principle 9).
import type { JSX } from 'preact';
import { programLabel } from '../state/agents';
import type { SessionView } from '../state/status';
import type { Actions, SessionFacts, Store } from '../state/store';
import { Icon } from './icons';
import { clockTime, projectName } from './names';
import { rectOf } from './Popover';
import { StateBadge } from './StateBadge';

interface Props {
  store: Store;
  actions: Actions;
}

/** DESIGN's eight identity colours (`identity.*`), one per session, in turn. */
const IDENTITIES = 8;
const identity = (id: number): number => ((id - 1) % IDENTITIES + IDENTITIES) % IDENTITIES + 1;

function SessionCard({ store, actions, facts, view, shown }: Props & { facts: SessionFacts; view: SessionView | undefined; shown: boolean }): JSX.Element {
  const state = view?.state ?? 'starting';
  const menuOpen = store.overlay.value?.kind === 'session' && store.overlay.value.session === facts.id;
  return (
    <li class="card" data-session-card={facts.id} aria-current={shown ? 'true' : undefined} aria-label={`${facts.title}: ${view?.word ?? 'Starting'}`}>
      <span class={`ident ident-${identity(facts.id)}`} aria-hidden="true" />
      <span class="who">
        <span class="title">{facts.title}</span>
        <span class="program">{programLabel(facts.program)}</span>
      </span>
      <StateBadge state={state} />
      <span class="acts">
        <button type="button" class="btn" aria-label={`Open ${facts.title}`} onClick={() => actions.activate(facts.id)}>
          Open
        </button>
        <button
          type="button"
          class="icon-btn"
          data-opens="session"
          aria-label={`${facts.title}: session actions`}
          aria-haspopup="menu"
          aria-expanded={menuOpen}
          onClick={(e) => (store.overlay.value = menuOpen ? null : { kind: 'session', anchor: rectOf(e.currentTarget), session: facts.id })}
        >
          <Icon name="more" />
        </button>
      </span>
    </li>
  );
}

export function Rail({ store, actions }: Props): JSX.Element {
  const current = store.current.value;
  const name = current === null ? null : projectName(store, current);
  const view = store.status.value;
  const sessions = store.sessions.value.filter((s) => s.project === current && !s.orphan);
  const recent = current === null ? [] : (view.recent.get(current) ?? []);
  return (
    <>
      <h2>{name ? `Sessions in ${name}` : 'Sessions'}</h2>
      <div class="rail-body">
        {sessions.length === 0 ? (
          <p class="note">No session in {name ?? 'this project'} yet.</p>
        ) : (
          <ul class="cards" aria-label="Sessions">
            {sessions.map((s) => (
              <SessionCard key={s.id} store={store} actions={actions} facts={s} view={view.sessions.get(s.id)} shown={store.shown.value === s.id} />
            ))}
          </ul>
        )}
        <h3>Recent activity</h3>
        {recent.length === 0 ? (
          <p class="note">Nothing yet.</p>
        ) : (
          <ol class="activity">
            {recent.map((r) => (
              <li key={`${r.session}-${r.at}-${r.state}`}>
                <time>{clockTime(r.at)}</time> <span class="name">{r.name}</span> <span class="word">{r.word}</span>
              </li>
            ))}
          </ol>
        )}
        <p class="note">Subagents and teammates appear here once Kaava can read Claude's session transcripts.</p>
      </div>
    </>
  );
}
