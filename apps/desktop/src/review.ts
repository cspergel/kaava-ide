// The review on the wire (FEATURE_REVIEW; crates/kaava-ipc/src/review.rs; the review cards plan,
// docs/plans/2026-11-27-review-cards-timeline.md, §4), in a block of its own so the other lanes'
// protocol additions don't collide.
//
// - `watch_reviews` (only if `welcome.features` lists FEATURE_REVIEW; once per connection): from then
//   on a `review_mark` for every agent session, at once and on each change. The rail turns a card
//   calm on `reviewed_at` without opening its review.
// - `review_open` → `review` for that session, then again on each change while it stays open (at
//   most 2 a second); `review_close` stops them. One card is open at a time.
// - `review_approve` → `reviewed` (Kaava's own mark: no git, no file; RV6).
//
// Only the envelopes are checked in the main bundle (protocol.ts `parseServerMsg`, with its own
// checks). The review itself is checked by the card's chunk (state/review.ts `parseReview`), which
// shows "could not be read" for one it doesn't understand: never half-understood, never guessed.
import { batch } from '@preact/signals';
import type { SessionId } from './protocol';
import type { StatusEvent } from './state/status';
import type { Store } from './state/store';

/** In `welcome.features`: the supervisor understands the review messages. */
export const FEATURE_REVIEW = 'review';
/**
 * The master controller's composer (docs/plans/2026-11-26-master-controller.md, M1.1 and M1.3:
 * `FEATURE_COMPOSE = "compose"`). "Ask for changes" is offered only once the supervisor lists it
 * **and** the desktop has a composer to open (main.ts `openComposer`).
 */
export const FEATURE_COMPOSE = 'compose';

/** A session's review mark: reviewed at (its last Approve), unreviewed since (work after it). */
export interface ReviewMark {
  reviewed_at?: number;
  unreviewed_since?: number;
}

export type ReviewServerMsg =
  | ({ type: 'review_mark'; session_id: SessionId } & ReviewMark)
  | { type: 'reviewed'; session_id: SessionId; at: number }
  /** `review` is checked by the card (state/review.ts), not here. */
  | { type: 'review'; session_id: SessionId; review: Record<string, unknown> };

export type ReviewClientMsg =
  | { type: 'watch_reviews' }
  | { type: 'review_open'; session_id: SessionId }
  | { type: 'review_close'; session_id: SessionId }
  | { type: 'review_approve'; session_id: SessionId };

export const reviewMsg = {
  watch: (): ReviewClientMsg => ({ type: 'watch_reviews' }),
  open: (session_id: SessionId): ReviewClientMsg => ({ type: 'review_open', session_id }),
  close: (session_id: SessionId): ReviewClientMsg => ({ type: 'review_close', session_id }),
  approve: (session_id: SessionId): ReviewClientMsg => ({ type: 'review_approve', session_id }),
};

/**
 * A closed card's last review is kept this long (memory only), so the card opened again within it
 * draws that review at once (gate V6, "a card seen before"), then the supervisor's new one as soon
 * as it comes. The supervisor drops its own copy when the card collapses (RV11). No timer: an old
 * one is dropped when looked at.
 */
export const REVIEW_KEEP_MS = 60_000;

const kept = new Map<SessionId, { review: Record<string, unknown>; at: number }>();

/** Session `id`'s card closed at `now`, showing `review`: kept for REVIEW_KEEP_MS. */
export function keepReview(id: SessionId, review: Record<string, unknown>, now: number): void {
  for (const [k, v] of kept) if (now - v.at > REVIEW_KEEP_MS) kept.delete(k);
  kept.set(id, { review, at: now });
}

/** The review kept for session `id`, if its card closed within REVIEW_KEEP_MS of `now` (taken: kept once). */
export function keptReview(id: SessionId, now: number): Record<string, unknown> | null {
  const k = kept.get(id);
  kept.delete(id);
  return k && now - k.at <= REVIEW_KEEP_MS ? k.review : null;
}

/** Reviewed: an Approve, and nothing since. */
export const isReviewed = (mark: ReviewMark | undefined): boolean => mark?.reviewed_at !== undefined && mark.unreviewed_since === undefined;

/** Whether two marks say the same (so a card is not rendered again for nothing). */
export const sameMark = (a: ReviewMark | undefined, b: ReviewMark): boolean => a !== undefined && a.reviewed_at === b.reviewed_at && a.unreviewed_since === b.unreviewed_since;

/**
 * A review message into the store (main.ts gives it each one). A mark that did not change keeps its
 * object, so only the card whose mark changed renders again; a `review` for a card that is not open
 * is dropped (one closed since); `reviewed` collapses the card and acknowledges its Done alert
 * (`feed`, the status model's `reviewed`).
 */
export function takeReview(store: Pick<Store, 'review'>, m: ReviewServerMsg, feed: (e: StatusEvent) => void): void {
  const r = store.review;
  if (m.type === 'review') {
    if (r.open.peek() === m.session_id) r.current.value = { session: m.session_id, review: m.review };
    return;
  }
  const mark: ReviewMark = m.type === 'reviewed' ? { reviewed_at: m.at } : { reviewed_at: m.reviewed_at, unreviewed_since: m.unreviewed_since };
  // One batch: the card that reads its mark, the open card and the Approve renders once.
  batch(() => {
    if (!sameMark(r.marks.peek().get(m.session_id), mark)) r.marks.value = new Map(r.marks.peek()).set(m.session_id, mark);
    if (m.type !== 'reviewed') return;
    if (r.approving.peek() === m.session_id) r.approving.value = null;
    if (r.open.peek() === m.session_id) {
      r.open.value = null;
      r.current.value = null;
    }
  });
  if (m.type === 'reviewed') {
    kept.delete(m.session_id); // what it showed is reviewed now
    feed({ type: 'reviewed', at: m.at, session: m.session_id });
  }
}
