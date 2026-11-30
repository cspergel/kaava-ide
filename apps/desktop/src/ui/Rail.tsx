// The agent rail (plan Task 9, DESIGN §2): the current project's terminals, each under its chip
// (state/chips.ts, the number on its tab and its pane), with its session as a card and, under it,
// the agents working for that session; then the project's Recent Activity. A card per terminal
// (keyed, so a state change re-renders it in place): an avatar with its agent's icon in its chip's
// colour and its state's glyph, its chip, name and kind, where it is (a pane, or not shown), its
// state and topic; the whole card shows its terminal (in a pane if it is not on screen), and ⋯ (on
// hover or focus) its actions. Recent Activity is the status model's last 8 state changes of this
// project: a timeline of clock times, glyphs and words.
// The agents under a terminal (a Claude session's subagents and teammates) come from
// `Store.children`, which the Spy writes (the Spy plan, Task 5: read-only, from Claude Code's own
// files): each a row with its state's glyph and word, its name, its last tool call, its tool-call
// count and the clock time it started (never a ticking duration, D3). Finished ones fold after the
// third into `N done`, lost ones into one line, unfinished ones past the fifth into `+ N more`
// (SM1: 40 a lead); nested ones indent a step. The terminal's card gains
// one line: its own tool call now, and `Subagents 2 of 3 done` (a count, never a bar). A row's click
// shows its terminal and opens its detail (SpyDetail, its own chunk) over the rail only.
// A Done or ended agent card expands into its review instead (the review cards plan, RV1): see
// ReviewSlot.tsx (the chevron, the Reviewed mark, the slot) and ReviewCard.tsx (its own chunk).
import { Component, type JSX } from 'preact';
import { useRef, useState } from 'preact/hooks';
import { useComputed } from '@preact/signals';
import { CHILD_WORD, callsWords, leadLine } from '../spy';
import { programLabel } from '../state/agents';
import { chipColour } from '../state/chips';
import { titleWords, type SessionState, type SessionView } from '../state/status';
import type { Actions, ChildAgent, SessionFacts, SpyLead, Store } from '../state/store';
import { Chip } from './Chip';
import { Icon } from './icons';
import { clockTime, projectName } from './names';
import { rectOf } from './Popover';
import { Glyph } from './StateBadge';
import { ReviewMarkWords, ReviewSlot, reviewable } from './ReviewSlot';
import { radarChunk } from './radar-lazy';
// Peek (the Spy plan, Task 6): the card's Peek button and Space.
import { PeekButton, peekKey } from './PeekLayer';
import { AcpPart } from './acp/lazy';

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

/**
 * How often each child row and each terminal's card rendered (tests' counters: a child that did not
 * change is not rendered again, and a terminal's Spy update renders its own card only).
 */
export const railCounters = { kid: 0, card: 0 };

const NO_KIDS: readonly ChildAgent[] = [];

/** A child's state as the shared vocabulary's glyph (DESIGN §7): lost is ended, unknown is idle. */
const KID_GLYPH: Record<NonNullable<ChildAgent['state']>, SessionState> = { working: 'working', done: 'done', failed: 'failed', lost: 'ended', unknown: 'idle' };

interface KidProps {
  kid: ChildAgent;
  /** Opens its detail (and shows its terminal). */
  open: (kid: ChildAgent, row: HTMLElement) => void;
}

/** One child's row; rendered again only when its own facts change (main.ts keeps an unchanged child's object). */
class KidRow extends Component<KidProps> {
  shouldComponentUpdate(next: KidProps): boolean {
    return next.kid !== this.props.kid;
  }

  render({ kid, open }: KidProps): JSX.Element {
    railCounters.kid++;
    const word = kid.state ? CHILD_WORD[kid.state] : kid.word;
    const role = kid.role === 'subagent' ? 'Subagent' : 'Teammate';
    return (
      <li class="kid" data-kid={kid.id} data-state={kid.state} data-depth={kid.depth && kid.depth > 1 ? Math.min(kid.depth, 3) : undefined}>
        <button type="button" class="menu-row" data-opens="spy" aria-label={`${kid.name}: ${word ?? role}`} onClick={(e) => open(kid, e.currentTarget)}>
          {kid.state ? <SpyRow kid={kid} word={word} /> : (
            <>
              <span class="name">{kid.name}</span> <span class="role">{role}</span>
              {kid.word && <span class="word">{kid.word}</span>}
            </>
          )}
        </button>
      </li>
    );
  }
}

/** A Spy child's lines: its state and name; its last call; its count and start. */
function SpyRow({ kid, word }: { kid: ChildAgent; word: string | undefined }): JSX.Element {
  return (
    <>
      <span class="l1">
        {kid.state && <Glyph state={KID_GLYPH[kid.state]} />}
        {word && <span class="word">{word}</span>}
        <span class="name">{kid.name}</span>
      </span>
      {kid.detail && <span class="l2 what">{kid.detail}</span>}
      <span class="l3">
        {kid.tools !== undefined && <span class="calls">{callsWords(kid.tools)}</span>}
        {kid.since ? <span class="since">since {clockTime(kid.since)}</span> : null}
      </span>
    </>
  );
}

/** How many finished children stay listed before the rest fold into "N done". */
export const DONE_SHOWN = 3;
/** How many of a terminal's unfinished children are listed before the rest fold into "+ N more" (SM1's K6: 40 a lead). */
export const LISTED_MAX = 5;

/** A terminal's children: working, failed and unknown ones listed; done ones after the third folded; lost ones in one line. */
function Kids({ facts, kids, lead, open }: { facts: SessionFacts; kids: readonly ChildAgent[]; lead: SpyLead | undefined; open: KidProps['open'] }): JSX.Element | null {
  const [doneOpen, setDoneOpen] = useState(false);
  const [lostOpen, setLostOpen] = useState(false);
  const [moreOpen, setMoreOpen] = useState(false);
  const done = kids.filter((k) => k.state === 'done');
  const lost = kids.filter((k) => k.state === 'lost');
  // The oldest finished fold: the newest DONE_SHOWN stay.
  const folded = new Set(doneOpen ? [] : done.slice(0, Math.max(0, done.length - DONE_SHOWN)).map((k) => k.id));
  const listed = kids.filter((k) => k.state !== 'lost' && !folded.has(k.id));
  // Past LISTED_MAX unfinished ones, the rest fold into "+ N more" (the card's line counts them
  // all); the done ones kept above stay, in their places.
  const active = listed.filter((k) => k.state !== 'done');
  const more = active.length - LISTED_MAX;
  const over = new Set(more > 0 && !moreOpen ? active.slice(LISTED_MAX).map((k) => k.id) : []);
  const shown = over.size ? listed.filter((k) => !over.has(k.id)) : listed;
  const doneHidden = folded.size + (lead?.folded.done ?? 0);
  const lostCount = lost.length + (lead?.folded.lost ?? 0);
  if (kids.length === 0 && lostCount === 0 && doneHidden === 0) return null;
  return (
    <ul class="kids" aria-label={`Agents of terminal ${facts.chip}`}>
      {shown.map((k) => (
        <KidRow key={k.id} kid={k} open={open} />
      ))}
      {more > 0 && (
        <li class="fold">
          <button type="button" class="menu-row" aria-expanded={moreOpen} onClick={() => setMoreOpen(!moreOpen)}>
            {moreOpen ? 'Fewer' : `+ ${more} more`}
          </button>
        </li>
      )}
      {(doneHidden > 0 || (doneOpen && done.length > DONE_SHOWN)) && (
        <li class="fold">
          <button type="button" class="menu-row" aria-expanded={doneOpen} onClick={() => setDoneOpen(!doneOpen)}>
            {doneOpen ? 'Fewer' : `${doneHidden} done`}
          </button>
        </li>
      )}
      {lostCount > 0 && (
        <li class="fold">
          <button type="button" class="menu-row" aria-expanded={lostOpen} onClick={() => setLostOpen(!lostOpen)}>
            {`${lostCount} lost when the session ended`}
          </button>
        </li>
      )}
      {lostOpen && lost.map((k) => <KidRow key={k.id} kid={k} open={open} />)}
    </ul>
  );
}

function SessionCard({ store, actions, facts, view, shown }: Props & { facts: SessionFacts; view: SessionView | undefined; shown: boolean }): JSX.Element {
  railCounters.card++;
  // Its own agents and lead, each a computed of its own: another terminal's Spy update (the maps
  // change) leaves this card alone unless its own entry changed (main.ts keeps an unchanged one).
  const kids = useComputed(() => store.children.value.get(facts.id) ?? NO_KIDS).value;
  const lead = useComputed(() => store.spy.value.get(facts.id)).value;
  const state = view?.state ?? 'starting';
  const word = view?.word ?? 'Starting';
  const menuOpen = store.overlay.value?.kind === 'session' && store.overlay.value.session === facts.id;
  const radar = radarChunk.value;
  const kind = programLabel(facts.program);
  // The topic the agent set (its title in words), if it is not the supervisor's own title.
  const topic = titleWords(view?.title);
  const line = topic && topic !== facts.title && topic !== kind ? topic : null;
  const where = whereShown(store, facts.id);
  // The Spy's line: what its own agent does now, and its subagents counted. `Waiting: …` only
  // while the terminal already says Needs you: it explains, it never raises one.
  const spyLine = leadLine(lead, state === 'needsYou');
  // The review card (ReviewSlot.tsx; the review cards plan, RV1): its mark and whether it is the
  // one expanded, each a computed of its own, so another card's mark or review leaves this one alone.
  const mark = useComputed(() => store.review.marks.value.get(facts.id)).value;
  const expanded = useComputed(() => store.review.open.value === facts.id).value;
  const reviewOn = store.review.on.value;
  const canReview = reviewable(reviewOn, facts, state, mark);
  // Its usage this window (the quota forecaster; words made by the `usage` chunk): a computed of its
  // own, and an unchanged card's words keep their object, so another card's update leaves it alone.
  const usage = useComputed(() => (facts.program === 'claude' ? store.usage.view.value?.cards.get(facts.id) : undefined)).value;
  const usageLine = usage?.line;
  const usageHit = usage?.hit;
  const openBtn = useRef<HTMLButtonElement>(null);
  const onCard = (): void => (expanded ? actions.reviewClose?.(facts.id) : canReview && actions.reviewOpen ? actions.reviewOpen(facts.id) : actions.activate(facts.id));
  const open = (kid: ChildAgent, row: HTMLElement): void => {
    actions.activate(facts.id);
    const railEl = row.closest('.rail') ?? row;
    store.overlay.value = { kind: 'spy', anchor: rectOf(row), rail: rectOf(railEl), session: facts.id, child: kid.id };
    actions.spyDetail(facts.id, kid.id);
  };
  return (
    <li class={`term-g c${chipColour(facts.chip)}`}>
      <div class={`card${state === 'needsYou' ? ' needs' : ''}`} data-session-card={facts.id} aria-current={shown ? 'true' : undefined} aria-label={`${facts.title}: ${word}`}>
        {/* The whole card shows its terminal (click, Enter or Space); ⋯ shows on hover or focus. */}
        <button
          type="button"
          class="card-open"
          ref={openBtn}
          aria-label={canReview || expanded ? `Review ${facts.title}` : `Open ${facts.title}`}
          aria-expanded={canReview || expanded ? expanded : undefined}
          onClick={onCard}
          onKeyDown={(e) => peekKey(e, actions, facts)}
        >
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
            <ReviewMarkWords on={reviewOn} facts={facts} can={canReview} mark={mark} />
          </span>
          {/* Kept (empty) while the Spy knows the session, so a call that ends never changes the card's height. */}
          {lead && (
            <span class="row3" title={spyLine ?? undefined}>
              {spyLine}
            </span>
          )}
          {usageHit && (
            <span class="row3 limit" data-usage-hit>
              {usageHit}
            </span>
          )}
          {usageLine && (
            <span class="row3" data-usage title={usageLine}>
              {usageLine}
            </span>
          )}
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
        <PeekButton actions={actions} facts={facts} />
      </div>
      {/* The collision radar's line (RailCollision.tsx, in the radar's lazy chunk): absent while it collides in nothing. */}
      {radar && <radar.RailCollision store={store} actions={actions} session={facts.id} />}
      {expanded && <ReviewSlot store={store} actions={actions} facts={facts} back={openBtn} />}
      <Kids facts={facts} kids={kids} lead={lead} open={open} />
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
  return (
    <>
      <h2>{name ? `Sessions in ${name}` : 'Sessions'}</h2>
      <div class="rail-body">
        {sessions.length === 0 ? (
          <p class="note">No session in {name ?? 'this project'} yet.</p>
        ) : (
          <ul class="cards" aria-label="Terminals and their agents">
            {sessions.map((s) => (
              <SessionCard key={s.id} store={store} actions={actions} facts={s} view={view.sessions.get(s.id)} shown={store.shown.value === s.id} />
            ))}
          </ul>
        )}
        <AcpPart n="Rail" store={store} actions={actions} />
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
      </div>
    </>
  );
}
