// The agent rail (plan Task 9, DESIGN §2): the current project's terminals, each under its chip
// (state/chips.ts, the number on its tab and its pane), with its session as a card and, under it,
// the agents working for that session; then the project's Recent Activity. A card per terminal
// (keyed, so a state change re-renders it in place): an avatar with its agent's icon in its chip's
// colour and its state's glyph, its chip, name and kind, where it is (a pane, or not shown), its
// state and topic; the whole card shows its terminal (in a pane if it is not on screen), and ⋯ (on
// hover or focus) its actions. Recent Activity is the status model's last 8 state changes of this
// project: a timeline of clock times, glyphs and words.
// The agents under a terminal (a Claude session's subagents and teammates) come from
// `Store.children`, which the read-only Claude link (Phase 1, Task 10) will write; until then the
// rail says so once, in muted text: nothing is guessed (principle 9).
import type { JSX } from 'preact';
import { programLabel } from '../state/agents';
import { chipColour } from '../state/chips';
import { titleWords, type SessionView } from '../state/status';
import type { Actions, ChildAgent, SessionFacts, Store } from '../state/store';
import { Chip } from './Chip';
import { Icon } from './icons';
import { clockTime, projectName } from './names';
import { rectOf } from './Popover';
import { Glyph } from './StateBadge';

interface Props {
  store: Store;
  actions: Actions;
}

/** The agent's icon on a card's avatar: Claude Code's spark, a shell's terminal. */
export function agentIcon(program: string): 'spark' | 'terminal' {
  return program === 'claude' ? 'spark' : 'terminal';
}

/** Which pane of the split a terminal is in ("Pane 2"), or null (no split, or not on screen). */
function whereShown(store: Store, id: number): string | null {
  const at = store.split.value?.panes.findIndex((p) => p.session === id) ?? -1;
  return at < 0 ? null : `Pane ${at + 1}`;
}

function SessionCard({ store, actions, facts, view, shown, kids }: Props & { facts: SessionFacts; view: SessionView | undefined; shown: boolean; kids: readonly ChildAgent[] }): JSX.Element {
  const state = view?.state ?? 'starting';
  const word = view?.word ?? 'Starting';
  const menuOpen = store.overlay.value?.kind === 'session' && store.overlay.value.session === facts.id;
  const kind = programLabel(facts.program);
  // The topic the agent set (its title in words), if it is not the supervisor's own title.
  const topic = titleWords(view?.title);
  const line = topic && topic !== facts.title && topic !== kind ? topic : null;
  const where = whereShown(store, facts.id);
  return (
    <li class={`term-g c${chipColour(facts.chip)}`}>
      <div class={`card${state === 'needsYou' ? ' needs' : ''}`} data-session-card={facts.id} aria-current={shown ? 'true' : undefined} aria-label={`${facts.title}: ${word}`}>
        {/* The whole card shows its terminal (click, Enter or Space); ⋯ shows on hover or focus. */}
        <button type="button" class="card-open" aria-label={`Open ${facts.title}`} onClick={() => actions.activate(facts.id)}>
          <span class="ava" aria-hidden="true">
            <Icon name={agentIcon(facts.program)} />
            <Glyph state={state} class="ava-st" />
          </span>
          <span class="row1">
            <Chip n={facts.chip} />
            <b class="title">{facts.title}</b>
            {!facts.title.endsWith(kind) && <span class="program">{kind}</span>}
          </span>
          <span class="row2">
            <span class="word">{word}</span>
            {line && <span class="topic">{line}</span>}
            {where && <span class="where">{where}</span>}
            {facts.link === 'linked' && <span class="where">Conversation saved</span>}
            {facts.link === 'not_linked' && (
              <span class="where" title="No pid file of its own from Claude Code: Resume can't name this conversation">
                Not linked
              </span>
            )}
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
      </div>
      {kids.length > 0 && (
        <ul class="kids" aria-label={`Agents of terminal ${facts.chip}`}>
          {kids.map((k) => (
            <li key={k.id}>
              <button type="button" class="menu-row" onClick={() => actions.activate(facts.id)}>
                <span class="name">{k.name}</span> <span class="role">{k.role === 'subagent' ? 'Subagent' : 'Teammate'}</span>
                {k.word && <span class="word">{k.word}</span>}
              </button>
            </li>
          ))}
        </ul>
      )}
    </li>
  );
}

export function Rail({ store, actions }: Props): JSX.Element {
  const current = store.current.value;
  const name = current === null ? null : projectName(store, current);
  const view = store.status.value;
  // Grouped by terminal, in chip order.
  const sessions = store.sessions.value.filter((s) => s.project === current && !s.orphan).sort((a, b) => a.chip - b.chip);
  const recent = current === null ? [] : (view.recent.get(current) ?? []);
  const children = store.children.value;
  return (
    <>
      <h2>{name ? `Sessions in ${name}` : 'Sessions'}</h2>
      <div class="rail-body">
        {sessions.length === 0 ? (
          <p class="note">No session in {name ?? 'this project'} yet.</p>
        ) : (
          <ul class="cards" aria-label="Terminals and their agents">
            {sessions.map((s) => (
              <SessionCard key={s.id} store={store} actions={actions} facts={s} view={view.sessions.get(s.id)} shown={store.shown.value === s.id} kids={children.get(s.id) ?? []} />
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
