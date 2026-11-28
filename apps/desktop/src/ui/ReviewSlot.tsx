// The review cards in the rail (the review cards plan, Task 7, §2.1), the main bundle's part: which
// card expands (RV1), its chevron and its Reviewed mark, and the slot the expanded review fills from
// its own chunk (ui/ReviewCard.tsx, loaded on the first open). Rail.tsx uses these and nothing else
// of the review, so its own lines stay few (other lanes edit it too).
//
// RV1: a click on a **Done** or **ended** agent card expands its review in place, without switching
// the terminal; Working, Needs-you and Idle cards keep opening their terminal (the Spy plan's D6).
// A reviewed card (an Approve, and nothing since) is a normal card again: "✓ Reviewed 14:10".
import type { JSX } from 'preact';
import { useEffect, useRef, useState } from 'preact/hooks';
import { isReviewed, type ReviewMark } from '../review';
import type { SessionState } from '../state/status';
import type { Actions, SessionFacts, Store } from '../state/store';
import { clockTime } from './names';

/** Whether a click on this card expands its review (RV1) instead of showing its terminal. */
export function reviewable(on: boolean, facts: SessionFacts, state: SessionState, mark: ReviewMark | undefined): boolean {
  return on && facts.program === 'claude' && (state === 'done' || !facts.alive) && !isReviewed(mark);
}

/** The card's review words in its second row: the Review chevron, or the calm Reviewed mark. */
export function ReviewMarkWords({ on, facts, can, mark }: { on: boolean; facts: SessionFacts; can: boolean; mark: ReviewMark | undefined }): JSX.Element | null {
  if (can) {
    preloadCard();
    return <span class="where rv">Review ›</span>;
  }
  if (on && facts.program === 'claude' && isReviewed(mark)) return <span class="where rvd">✓ Reviewed {clockTime(mark!.reviewed_at!)}</span>;
  return null;
}

type CardComponent = typeof import('./ReviewCard').ReviewCard;
let loaded: CardComponent | null = null;
let preloading = false;

/**
 * The card's chunk, fetched in idle time once a card first offers its review (V6: the first card's
 * click then waits for the supervisor's review only, not for the chunk too). Once; a failed fetch
 * is tried again by the next offer, or by the slot's own import.
 */
export function preloadCard(): void {
  // Idle time only (WebView2 has it): with no idle callback, the click loads it, as before.
  if (loaded || preloading || typeof requestIdleCallback !== 'function') return;
  preloading = true;
  requestIdleCallback(
    () =>
      void import('./ReviewCard').then(
        (m) => (loaded ??= m.ReviewCard),
        () => (preloading = false),
      ),
    { timeout: 2000 },
  );
}

/** Whether the card's chunk is loaded (tests). */
export const cardLoaded = (): boolean => loaded !== null;

export interface SlotProps {
  store: Store;
  actions: Actions;
  facts: SessionFacts;
  /** The card's own button: the keyboard goes back to it on Esc, or when the review closes under it. */
  back: { current: HTMLButtonElement | null };
}

/**
 * The expanded review under its card: at once a shell ("Reading the review…"), then the card's
 * chunk. Its review is closed when it goes (collapsed, the tab closed, another project shown), and
 * the keyboard, if it was in it, goes back to the card.
 */
export function ReviewSlot(props: SlotProps): JSX.Element {
  const [Card, setCard] = useState<CardComponent | null>(() => loaded);
  const root = useRef<HTMLDivElement>(null);
  const { actions, facts, back } = props;
  useEffect(() => {
    let live = true;
    if (!Card)
      void import('./ReviewCard').then((m) => {
        loaded = m.ReviewCard;
        if (live) setCard(() => m.ReviewCard);
      });
    return () => {
      live = false;
      const inside = root.current?.contains(document.activeElement) ?? false;
      actions.reviewClose?.(facts.id);
      if (inside) back.current?.focus();
    };
  }, [facts.id]);
  return (
    <div class="review-slot" ref={root}>
      {Card ? <Card {...props} /> : <p class="note">Reading the review…</p>}
    </div>
  );
}
