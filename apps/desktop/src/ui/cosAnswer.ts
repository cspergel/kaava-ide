// A Chief of Staff question's or offer's Approve or Answer (the user's decision, 2026-11-30:
// "Approve/Answer sends"). E2E: the user clicked Approve on the lead's question and "nothing happens
// in terminal": the answer only filled the composer, which was not shown, so nothing reached the
// lead. Now the click is the user's send: the answer goes **exactly as the card shows it** to the
// lead's one tab, through the composer's own `compose` with `hold` (state/compose.ts `deliver`),
// held while the lead works and sent at its prompt. Once per card; a card already answered, or no
// longer the lead's, is refused. The card says sending, waiting, sent or failed (and why).
//
// Only these answer buttons send. Goals, briefs, "Tell the CoS…", Decline…, Let it run… and every
// other Chief of Staff button still only fill the composer (ui/cosFill.ts `fill`), and Kaava never
// answers Claude's own permission or trust dialogs (the supervisor never types into Needs you).
//
// The Chief of Staff status panel calls `answerLead` (and shows `answerOf`) for its cards too.
import type { ReceiptReason } from '../compose';
import type { Delivery } from '../state/compose';
import { LEAD_NAME } from '../state/cosPrompts';
import { say, type Offer } from '../state/cosView';
import type { Store } from '../state/store';
import { fill } from './cosFill';

export type AnswerAt = 'sending' | 'waiting' | 'sent' | 'failed';

/** A card's answer, as the card shows it. */
export interface AnswerView {
  at: AnswerAt;
  /** "sent", "waiting: working · sends when it can", "failed: the lead's tab ended". */
  words: string;
  /** Exactly what was sent. */
  text: string;
}

const WHY: Partial<Record<ReceiptReason, string>> = {
  working: 'the lead is working',
  needs_you: 'the lead needs you first',
  draft: 'you have a draft there',
  typing: 'you were typing there',
  starting: 'the lead is still starting',
  settling: 'the lead is changing state',
  on_hold: 'on hold · Release on its tab',
  ended: "the lead's tab ended",
  no_session: "the lead's tab is gone",
  watch_only: "the lead's pane is Watch only",
  not_claude: 'not a Claude tab',
  not_linked: 'not linked to a conversation',
  no_bracketed_paste: "the tab can't take a paste",
  client_gone: 'the window closed',
};
const why = (r?: ReceiptReason): string => (r ? (WHY[r] ?? r.replace(/_/g, ' ')) : "the supervisor can't take messages");

/** A delivery's state and words (null: none). */
export function answerView(d: Delivery | undefined): AnswerView | null {
  if (!d) return null;
  const r = d.receipt;
  if (!r) return { at: 'sending', words: 'sending…', text: d.text };
  if (r.state === 'held' || d.again !== undefined) return { at: 'waiting', words: `waiting: ${why(r.reason)} · sends when it can`, text: d.text };
  if (r.state === 'skipped') return { at: 'failed', words: `failed: ${why(r.reason)}`, text: d.text };
  if (r.state === 'cancelled') return { at: 'failed', words: 'failed: cancelled', text: d.text };
  return { at: 'sent', words: 'sent', text: d.text };
}

/** The answer sent for card `key` (null: none yet). */
export const answerOf = (store: Store, key: string): AnswerView | null => answerView(store.composer.delivered.value.get(key));

/** Whether card `key` can still be answered: nothing sent, or what was sent failed. */
export const canAnswer = (store: Store, key: string): boolean => {
  const a = answerOf(store, key);
  return !a || a.at === 'failed';
};

/** A Chief of Staff card's Approve or Answer: what `answerLead` is given. */
export interface AnswerArgs {
  /** The card's key, one per question (`ackKey`, `offerKey`, `roundKey`): a second click is refused. */
  key: string;
  /** Exactly the answer the card shows (its `▌`, if any, is dropped: nothing waits for the user's words). */
  text: string;
  /** The lead's tab (cosFill.ts `leadTab`); none known: the composer is filled for the user instead, as before. */
  lead: number | undefined;
  /** Why the card is no longer the lead's (answered already, withdrawn): refused. Null: it is current. */
  stale?: string | null;
}

/**
 * Sends a card's answer to the lead at once (the click is the user's send), held while it works.
 * Returns null once it is on its way (its state: `answerOf`), else why it was refused: a card
 * answered already or stale. With no lead tab known it only fills the composer (and says so).
 */
export function answerLead(store: Store, a: AnswerArgs): string | null {
  if (a.stale) return `not sent: ${a.stale}`;
  if (!canAnswer(store, a.key)) return 'not sent: answered already';
  const text = a.text.replace('▌', '');
  if (a.lead === undefined) {
    fill(store, text);
    return 'no lead tab known: the composer has it, your Enter sends it';
  }
  return store.composer.deliver(a.key, a.lead, text) ? null : 'not sent: answered already';
}

/** An Ack card's key (as state/cosView.ts `isAnswered` keeps it). */
export const ackKey = (c: { lead: string; id: string; at?: number }): string => `ack:${c.lead}#${c.id}#${c.at ?? ''}`;
/** An offer card's key. */
export const offerKey = (id: string): string => `offer:${id}`;
/** A questions round's key: its Answer, or its Confirm (`done`), for the lead's tab in the goal begun at `run`. */
export const roundKey = (lead: number, run: number, round: number, done: boolean): string => `q:${lead}#${run}#${round}${done ? ':confirm' : ''}`;

/**
 * The goal's start for the lead's tab `lead`: its Chief of Staff lead record's `picked`, which the
 * sheet and Run plan… set to the goal's start. The `run` of its `roundKey`: the sheet, the dock and
 * the walkthrough's Watch view answer a round under one key, so a second click anywhere is refused.
 */
export const leadRun = (store: Store, project: string, lead: number | undefined): number =>
  (lead !== undefined ? store.cos.leads(project).find((l) => l.lead === LEAD_NAME && l.session_id === lead)?.picked : undefined) ?? 0;

/** Each goal's Confirm text (the spec and the tickets as agreed), by `lead#run`: kept where the goal began. */
const confirms = new Map<string, string>();
/** Keeps goal `run`'s Confirm text for the lead's tab `lead` (the sheet, Run plan…). */
export const keepConfirm = (lead: number, run: number, text: string): void => void confirms.set(`${lead}#${run}`, text);
/** The Confirm text kept for the lead's goal (undefined: not begun in this window). */
export const confirmOf = (lead: number, run: number): string | undefined => confirms.get(`${lead}#${run}`);

/** An Ack card (state/cosView.ts `AckCard`), as these need it. */
interface Ack {
  lead: string;
  id: string;
  kind: string;
  at?: number;
}

/**
 * An Ack card's answer and, once it is answered (by the user's own Enter: `answered`; or sent from
 * the card, not failed), its line: "kaava-lead · scope R12: sent · waiting for the lead". No line:
 * the card still asks (and `a`, if any, failed).
 */
export function ackState(store: Store, c: Ack, answered: boolean): { a: AnswerView | null; line: string | null } {
  const a = answerOf(store, ackKey(c));
  const words = a && a.at !== 'failed' ? a.words : answered ? 'answered' : null;
  return { a, line: words && `${c.lead} · ${c.kind} ${c.id}: ${words} · waiting for the lead` };
}

/** An Ack card's Acknowledge: `ack <id>` to the lead (stale once `answered`). Refused: why. */
export const sendAck = (store: Store, c: Ack, lead: number | undefined, answered: boolean): string | null =>
  answerLead(store, { key: ackKey(c), text: say.ack(c.id), lead, stale: answered ? 'answered already' : null });

/** An offer's Accept: its "Offer accepted: …" to the lead (stale once no longer offered). Refused: why. */
export const sendOffer = (store: Store, o: Offer, offered: readonly Offer[], lead: number | undefined): string | null =>
  answerLead(store, { key: offerKey(o.id), text: say.offer(o.text), lead, stale: offered.some((x) => x.id === o.id) ? null : 'the offer was withdrawn' });
