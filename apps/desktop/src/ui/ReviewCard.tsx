// The expanded review card (the review cards plan, Task 7, §2.1), its own chunk (`ReviewCard`,
// loaded on the first open, its styles with it): what a Done or ended agent was asked, what changed
// and whose, the checks it ran, the risks with their evidence, and Approve / Ask for changes / Open.
// It sits in the rail under its card (RV1), as wide as the rail; long lists cap at 8 rows and say how
// many more. Static: nothing animates, nothing ticks (clock times only).
//
// Keys, while the keyboard is in it: Esc collapses it (the keyboard back to its card), Enter opens
// its terminal, A approves, C asks for changes (when offered), ↑/↓ move between its sections.
//
// It renders again only for its own review (`store.review.current`), its Approve and the offer of
// Ask for changes: a status publish that re-renders the rail passes it by (shouldComponentUpdate),
// and another card's review or mark never reaches it.
import { Component, type JSX } from 'preact';
import { useEffect, useState } from 'preact/hooks';
import { parseReview, reviewView, shortName, ROWS_SHOWN, type FileChip, type FileGroup, type Review, type ReviewView } from '../state/review';
import type { SessionId } from '../protocol';
import { receiptWords } from '../state/composeLogic';
import { Chip } from './Chip';
import { clockTime } from './names';
import type { SlotProps } from './ReviewSlot';
import { Glyph } from './StateBadge';
// The Chief of Staff lead's two axes, Standards | Spec (its plan, §2.6).
import { ReviewAxes } from './ReviewAxes';
import css from './review.css?inline';
// The timeline strip (the review cards plan, Task 8): its own chunk, loaded by an open card.
import { timelineLink } from '../timeline';

/** How often a review card rendered (tests' counter: only its own messages render it). */
export const reviewCounters = { card: 0 };

let styled = false;
/** The chunk's styles, once, the first time a card renders (the tour's way: tour.css). */
function addStyles(): void {
  if (styled || typeof document === 'undefined') return;
  styled = true;
  const el = document.createElement('style');
  el.dataset.chunk = 'review';
  el.textContent = css;
  document.head.append(el);
}

const CHECK_GLYPH = { running: 'working', passed: 'done', failed: 'failed', finished: 'idle' } as const;

export class ReviewCard extends Component<SlotProps> {
  private root: HTMLElement | null = null;
  /** The last review checked and turned into a view, kept while the same object is current. */
  private seen: { raw: Record<string, unknown>; review: Review | null; view: ReviewView | null } | null = null;

  shouldComponentUpdate(next: SlotProps, state: object): boolean {
    const a = this.props.facts, b = next.facts;
    // Its own signals (the review, the Approve, the offer) render it by themselves; a new facts
    // object with the same facts (each sessions update) does not.
    return state !== this.state || a.id !== b.id || a.title !== b.title || a.alive !== b.alive || a.exitCode !== b.exitCode || a.program !== b.program;
  }

  componentDidMount(): void {
    // Opened from its card (a click or a key there): the keyboard comes into the review, so its keys
    // work at once. Never taken from anywhere else (a terminal keeps it).
    const active = document.activeElement;
    if (active === this.props.back.current || active === document.body || active === null) this.root?.focus();
  }

  /** Collapsed: the slot gives the keyboard back to the card as it goes (ReviewSlot). */
  private close(): void {
    this.props.actions.reviewClose?.(this.props.facts.id);
  }

  private approve(shown: boolean): void {
    const { store, actions, facts } = this.props;
    // Once: a second press (or A) while it is on its way sends nothing more.
    if (!shown || store.review.approving.peek() === facts.id) return;
    actions.reviewApprove?.(facts.id);
  }

  private ask(): void {
    const { store, actions, facts } = this.props;
    if (!store.review.ask.peek() || facts.program !== 'claude') return;
    actions.askForChanges?.(facts.id, !facts.alive);
  }

  private onKey(e: KeyboardEvent, shown: boolean): void {
    if (e.ctrlKey || e.altKey || e.metaKey) return;
    const onButton = (e.target as HTMLElement | null)?.closest('button') !== null;
    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      this.close();
    } else if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      const stops = [...(this.root?.querySelectorAll<HTMLElement>('[data-sec]') ?? [])];
      const at = stops.findIndex((s) => s.contains(e.target as Node));
      const to = stops[Math.max(0, Math.min(stops.length - 1, e.key === 'ArrowDown' ? at + 1 : at < 0 ? 0 : at - 1))];
      if (to) {
        e.preventDefault();
        to.focus();
      }
    } else if (onButton) {
      return; // Enter and Space press the button itself
    } else if (e.key === 'Enter') {
      e.preventDefault();
      this.props.actions.activate(this.props.facts.id);
    } else if (e.key === 'a' || e.key === 'A') {
      e.preventDefault();
      this.approve(shown);
    } else if (e.key === 'c' || e.key === 'C') {
      e.preventDefault();
      this.ask();
    }
  }

  /** The current review for this card, checked once per message. */
  private current(): { review: Review | null; view: ReviewView | null } | null {
    const { store, facts } = this.props;
    const cur = store.review.current.value;
    if (!cur || cur.session !== facts.id) return null;
    if (this.seen?.raw !== cur.review) {
      const review = parseReview(cur.review);
      const chips = new Map(store.sessions.peek().filter((s) => s.project === facts.project).map((s) => [s.id, s.chip]));
      const view = review ? reviewView(review, { name: shortName(facts.title), chipOf: (id: SessionId) => chips.get(id), clock: clockTime }) : null;
      this.seen = { raw: cur.review, review, view };
    }
    return this.seen;
  }

  render({ store, actions, facts }: SlotProps): JSX.Element {
    reviewCounters.card++;
    addStyles();
    const got = this.current();
    const v = got?.view ?? null;
    const approving = store.review.approving.value === facts.id;
    const ask = store.review.ask.value && facts.program === 'claude';
    const ended = !facts.alive;
    const shown = v !== null;
    return (
      <section
        class="review"
        aria-label={`Review of ${facts.title}`}
        aria-busy={got === null ? 'true' : undefined}
        tabIndex={-1}
        ref={(el) => {
          this.root = el;
        }}
        onKeyDown={(e) => this.onKey(e, shown)}
      >
        {got === null ? (
          <p class="note">Reading the review…</p>
        ) : v === null ? (
          <p class="note">This review could not be read (a newer or damaged message). Nothing is shown rather than a guess.</p>
        ) : (
          <>
            <p class="rv-window" title={v.base}>
              {v.window}
              {ended && <span>{facts.exitCode === null ? ' · Ended' : ` · Ended · exit ${facts.exitCode}`}</span>}
              {got?.review?.state === 'changes_asked' && <span> · Changes asked</span>}
            </p>
            <Asked v={v} />
            <div class="rv-sec" data-sec="changes" tabIndex={-1}>
              <h4>
                Changes
                {v.changes.summary && <span class="rv-sum">{v.changes.summary}</span>}
                <span class="rv-place">{v.changes.place}</span>
              </h4>
              {v.changes.unknown && <p class="note">{v.changes.unknown}</p>}
              {v.changes.groups.map((g) => (
                <Group key={g.label} g={g} />
              ))}
              {v.changes.untracked && (
                <p class="rv-line" title={v.changes.untracked.title}>
                  {v.changes.untracked.text}
                </p>
              )}
              {v.changes.commits && <p class="rv-line">{v.changes.commits}</p>}
              {v.changes.more && <p class="rv-line">{v.changes.more}</p>}
            </div>
            <div class="rv-sec" data-sec="checks" tabIndex={-1}>
              <h4>Checks</h4>
              {v.checks === null ? (
                <p class="note" title="Kaava saw no test or build run by this session in the window: it has no result to show">
                  No tests seen in this review
                </p>
              ) : (
                <ul class="rv-list">
                  {v.checks.map((k, i) => (
                    <li key={i} data-check={k.state}>
                      <Glyph state={CHECK_GLYPH[k.state]} />
                      <span class="rv-what">
                        {k.text}
                        <span class="rv-sub">{k.sub}</span>
                        {k.stale && <span class="rv-stale">{k.stale}</span>}
                      </span>
                    </li>
                  ))}
                </ul>
              )}
            </div>
            <div class="rv-sec" data-sec="risks" tabIndex={-1}>
              <h4>Risks</h4>
              {v.risks.length === 0 ? (
                <p class="note" title={v.risksChecked}>
                  None found
                </p>
              ) : (
                <ul class="rv-list">
                  {v.risks.map((r, i) => (
                    <li key={i} title={r.evidence}>
                      <Glyph state={r.glyph} />
                      <span class="rv-what">{r.text}</span>
                    </li>
                  ))}
                </ul>
              )}
            </div>
          </>
        )}
        <ReviewAxes store={store} facts={facts} />
        {timelineLink.on && <TimelineSlot facts={facts} />}
        <div class="rv-actions" data-sec="actions">
          <button type="button" class="btn btn-quiet" disabled={!shown || approving} title="Kaava's own mark: it commits, merges and pushes nothing" onClick={() => this.approve(shown)}>
            {approving ? 'Approving…' : 'Approve'}
          </button>
          {/* Behind the controller's composer (main.ts `openComposer`): absent until it is built. */}
          {ask && (
            <button type="button" class="btn" onClick={() => this.ask()}>
              {ended ? 'Resume and send' : 'Ask for changes'}
            </button>
          )}
          <button type="button" class="btn" onClick={() => actions.activate(facts.id)}>
            Open
          </button>
        </div>
        <AskedReceipt store={store} id={facts.id} />
      </section>
    );
  }
}

/**
 * The receipts row under the actions (Task 7; the controller plan's MC5): this card's note in
 * flight, as the composer's receipts say it (Sent, Delivered, Started, Held with Cancel and Send
 * now). Nothing when the composer's last message did not go to this tab.
 */
function AskedReceipt({ store, id }: { store: SlotProps['store']; id: SessionId }): JSX.Element | null {
  const r = store.composer.sent.value?.receipts.get(id);
  if (!r) return null;
  return (
    <p class="rv-receipt" aria-live="polite">
      <span class={`w-${r.state}`}>Changes asked · {receiptWords(r)}</span>
      {r.state === 'held' && (
        <>
          <button type="button" class="btn btn-ghost rv-more" onClick={() => store.composer.cancelHeld(id)}>
            Cancel
          </button>
          <button type="button" class="btn rv-more" onClick={() => store.composer.sendNow(id)}>
            Send now
          </button>
        </>
      )}
    </p>
  );
}

/** A prompt is shown at two lines unless it is short; "More" shows it whole. */
const LONG_PROMPT = 90;

function Asked({ v }: { v: ReviewView }): JSX.Element {
  const [whole, setWhole] = useState(false);
  const a = v.asked;
  const long = !('missing' in a) && ((a.first?.length ?? 0) > LONG_PROMPT || (a.last?.length ?? 0) > LONG_PROMPT);
  return (
    <div class="rv-sec" data-sec="asked" tabIndex={-1}>
      <h4>Asked</h4>
      {'missing' in a ? (
        <p class="note">{a.missing}</p>
      ) : a.first === undefined ? (
        <p class="note">No prompt in this review</p>
      ) : (
        <>
          <p class={`rv-prompt${whole ? ' whole' : ''}`}>“{a.first}”</p>
          {a.last !== undefined && <p class={`rv-prompt${whole ? ' whole' : ''}`}>… “{a.last}”</p>}
          {(a.more || (long && !whole)) && (
            <p class="rv-line">
              {a.more}
              {long && !whole && (
                <button type="button" class="btn btn-ghost rv-more" onClick={() => setWhole(true)}>
                  More
                </button>
              )}
            </p>
          )}
        </>
      )}
    </div>
  );
}

function FileChips({ chips }: { chips: FileChip[] }): JSX.Element {
  return (
    <>
      {chips.map((c) => (
        <span key={c.kind} class={`rv-chip ${c.kind}`} title={c.title}>
          {c.kind === 'also' || c.kind === 'elsewhere' ? '⚠ ' : ''}
          {c.text}
          {c.chips?.map((n) => (
            <Chip key={n} n={n} />
          ))}
        </span>
      ))}
    </>
  );
}

/** A group of files: 8 rows, then "+N more" shows the rest it holds. */
function Group({ g }: { g: FileGroup }): JSX.Element {
  const [whole, setWhole] = useState(false);
  const rows = whole ? g.rows : g.rows.slice(0, ROWS_SHOWN);
  const hidden = g.rows.length - rows.length;
  return (
    <div class="rv-group">
      <p class="rv-glabel">
        {g.label}
        {g.note && <span class="rv-gnote"> ({g.note})</span>}
      </p>
      <ul class="rv-files">
        {rows.map((r) => (
          <li key={r.path} title={r.title}>
            <span class="rv-path">{r.path}</span>
            {r.counts && <span class="rv-n">{r.counts}</span>}
            <FileChips chips={r.chips} />
          </li>
        ))}
      </ul>
      {hidden > 0 && (
        <button type="button" class="btn btn-ghost rv-more" onClick={() => setWhole(true)}>
          +{hidden} more
        </button>
      )}
    </div>
  );
}

type StripComponent = typeof import('./Timeline').TimelineStrip;
let strip: StripComponent | null = null;

/** The timeline strip under the review, from its own chunk (`Timeline`), loaded on the first open. */
function TimelineSlot({ facts }: { facts: SlotProps['facts'] }): JSX.Element | null {
  const [Strip, setStrip] = useState<StripComponent | null>(() => strip);
  useEffect(() => {
    if (Strip) return;
    let live = true;
    void import('./Timeline').then((m) => {
      strip = m.TimelineStrip;
      if (live) setStrip(() => m.TimelineStrip);
    });
    return () => {
      live = false;
    };
  }, []);
  return Strip ? <Strip facts={facts} /> : null;
}
