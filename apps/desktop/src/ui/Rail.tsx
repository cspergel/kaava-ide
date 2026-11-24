// The agent rail (plan Task 9, DESIGN §2): the current project's sessions as cards, and its
// Recent Activity, with today's data. A card per session (keyed, so a state change re-renders it
// in place): an avatar with its agent's icon in its identity colour and its state's glyph, its name
// and kind, its state and topic; the whole card opens it, and ⋯ (on hover or focus) its actions.
// Recent Activity is the status model's last 8 state changes of this project: a timeline of clock
// times, glyphs and words.
// Lead / subagent / teammate roles, progress and Team Controls need Claude's transcripts (Phase 1),
// and are named once, in muted text: nothing is guessed (principle 9).
import type { JSX } from 'preact';
import { programLabel } from '../state/agents';
import { titleWords, type SessionView } from '../state/status';
import type { Actions, SessionFacts, Store } from '../state/store';
import { Icon } from './icons';
import { clockTime, projectName } from './names';
import { rectOf } from './Popover';
import { Glyph } from './StateBadge';

interface Props {
  store: Store;
  actions: Actions;
}

/** DESIGN's eight identity colours (`identity.*`), one per session, in turn. */
const IDENTITIES = 8;
const identity = (id: number): number => ((id - 1) % IDENTITIES + IDENTITIES) % IDENTITIES + 1;

/** The agent's icon on a card's avatar: Claude Code's spark, a shell's terminal. */
export function agentIcon(program: string): 'spark' | 'terminal' {
  return program === 'claude' ? 'spark' : 'terminal';
}

function SessionCard({ store, actions, facts, view, shown }: Props & { facts: SessionFacts; view: SessionView | undefined; shown: boolean }): JSX.Element {
  const state = view?.state ?? 'starting';
  const word = view?.word ?? 'Starting';
  const menuOpen = store.overlay.value?.kind === 'session' && store.overlay.value.session === facts.id;
  const kind = programLabel(facts.program);
  // The topic the agent set (its title in words), if it is not the supervisor's own title.
  const topic = titleWords(view?.title);
  const line = topic && topic !== facts.title && topic !== kind ? topic : null;
  return (
    <li class={`card${state === 'needsYou' ? ' needs' : ''}`} data-session-card={facts.id} aria-current={shown ? 'true' : undefined} aria-label={`${facts.title}: ${word}`}>
      {/* The whole card opens the session (click, Enter or Space); ⋯ shows on hover or focus. */}
      <button type="button" class="card-open" aria-label={`Open ${facts.title}`} onClick={() => actions.activate(facts.id)}>
        <span class={`ava ident ident-${identity(facts.id)}`} aria-hidden="true">
          <Icon name={agentIcon(facts.program)} />
          <Glyph state={state} class="ava-st" />
        </span>
        <span class="row1">
          <b class="title">{facts.title}</b>
          {!facts.title.endsWith(kind) && <span class="program">{kind}</span>}
        </span>
        <span class="row2">
          <span class="word">{word}</span>
          {line && <span class="topic">{line}</span>}
        </span>
      </button>
      <button
        type="button"
        class="icon-btn more"
        data-opens="session"
        aria-label={`${facts.title}: session actions`}
        aria-haspopup="menu"
        aria-expanded={menuOpen}
        onClick={(e) => (store.overlay.value = menuOpen ? null : { kind: 'session', anchor: rectOf(e.currentTarget), session: facts.id })}
      >
        <Icon name="more" />
      </button>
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
                <time>{clockTime(r.at)}</time>
                <Glyph state={r.state} />
                <span class="what">
                  <span class="name">{titleWords(r.name) ?? r.name}</span> <span class="word">{r.word}</span>
                </span>
              </li>
            ))}
          </ol>
        )}
        <p class="note">Subagents and teammates appear here once Kaava can read Claude's session transcripts.</p>
      </div>
    </>
  );
}
