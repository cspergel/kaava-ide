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

/**
 * A card's answer, as the card shows it: always the truth (the user's run, 2026-11-30: an answer
 * skipped for a draft at the lead's Idle prompt said "waiting · sends when it can" and never went).
 */
export interface AnswerView {
  at: AnswerAt;
  /** "sent", "waiting: the lead is working · sends when its turn ends", "failed: the lead's tab ended · Retry". */
  words: string;
  /** Exactly what was sent. */
  text: string;
  /** The card offers Retry (`retryAnswer`): it failed, or waits only on this window (a dialog). */
  retry: boolean;
}

const WHY: Partial<Record<ReceiptReason, string>> = {
  working: 'the lead is working',
  needs_you: 'the lead needs you in its tab first (a permission or a question)',
  draft: "there is unsent text at the lead's prompt: send it or clear it (Esc) in its tab, then Retry",
  typing: "you were typing in the lead's tab just then: Retry",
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
  already_holding: "another message already waits for the lead: cancel it in the composer's receipts, or wait, then Retry",
  trust_folder: 'Claude asks whether to trust this folder: answer it in the tab',
};
const why = (r?: ReceiptReason): string => (r ? (WHY[r] ?? r.replace(/_/g, ' ')) : "the supervisor can't take messages");
/** When a held answer goes, as the supervisor holds it. */
const WHEN: Partial<Record<ReceiptReason, string>> = { working: 'sends when its turn ends', trust_folder: 'sends once it is answered' };

/** A delivery's state and words (null: none). */
export function answerView(d: Delivery | undefined): AnswerView | null {
  if (!d) return null;
  const r = d.receipt;
  const at = (a: AnswerAt, words: string, retry = false): AnswerView => ({ at: a, words, text: d.text, retry });
  if (!r) return at('sending', 'sending…');
  // Held by the supervisor: it types it itself the moment its check passes.
  if (r.state === 'held') return at('waiting', `waiting: ${why(r.reason)} · ${(r.reason && WHEN[r.reason]) ?? 'sends when it can'}`);
  // Skipped at a dialog: this window sends it again at the lead's next state change.
  if (d.again !== undefined) return at('waiting', `waiting: ${why(r.reason)} · sends once you have answered it there`, true);
  if (r.state === 'skipped') return at('failed', `failed: ${why(r.reason)}`, true);
  if (r.state === 'cancelled') return at('failed', 'failed: cancelled', true);
  return at('sent', 'sent');
}

/** The answer sent for card `key` (null: none yet). */
export const answerOf = (store: Store, key: string): AnswerView | null => answerView(store.composer.delivered.value.get(key));

/** Whether card `key` can still be answered: nothing sent, or what was sent failed. */
export const canAnswer = (store: Store, key: string): boolean => {
  const a = answerOf(store, key);
  return !a || a.at === 'failed';
};

/** The one place a Chief of Staff click sends (the composer's `deliver`): an answer, its Retry, a restart. */
const deliver = (store: Store, key: string, to: number, text: string): boolean => store.composer.deliver(key, to, text);

/**
 * Retry (the user's click): card `key`'s answer, exactly as it was sent, to the lead's tab again
 * (`lead`, the current one, else the tab it went to). Null once on its way, else why not.
 */
export function retryAnswer(store: Store, key: string, lead?: number): string | null {
  const d = store.composer.delivered.peek().get(key);
  if (!d) return 'nothing to retry';
  return deliver(store, key, lead ?? d.to, d.text) ? null : 'not sent again: it is on its way already';
}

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
  return deliver(store, a.key, a.lead, text) ? null : 'not sent: answered already';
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

/** Each run's brief (Run plan…'s Start sent it), by `lead#run`: Restart the run sends it again. */
const briefs = new Map<string, string>();
/** Keeps run `run`'s brief for the lead's tab `lead`. */
export const keepBrief = (lead: number, run: number, text: string): void => void briefs.set(`${lead}#${run}`, text);
/** The brief kept for the lead's run (undefined: not begun in this window). */
export const briefOf = (lead: number, run: number): string | undefined => briefs.get(`${lead}#${run}`);

/** What Restart the run sends before the brief: the lead drops whatever took it off the run. */
export const RESTART_LEAD = 'Restart: set aside what you were doing since my first message, and start this run again from the brief below.';

/**
 * Restart the run (the user's click, after the panel's confirm): the run's brief, again, to the
 * lead's tab, as a new run (its start now: a new `leadRun`, so its rounds are new keys and its
 * Confirm is carried over). Null once on its way, else why not.
 */
export function restartRun(store: Store, project: string, lead: number): string | null {
  const old = leadRun(store, project, lead);
  const brief = briefOf(lead, old);
  if (brief === undefined) return "this window doesn't know the run's brief: use Run plan… again";
  const run = Date.now();
  if (!deliver(store, `restart-${lead}#${run}`, lead, `${RESTART_LEAD}\n\n${brief}`)) return 'not sent: a restart is on its way already';
  keepBrief(lead, run, brief);
  const confirm = confirmOf(lead, old);
  if (confirm !== undefined) keepConfirm(lead, run, confirm);
  const ls = store.cos.leads(project);
  store.cos.setLeads(project, ls.map((l) => (l.lead === LEAD_NAME && l.session_id === lead ? { ...l, picked: run } : l)));
  return null;
}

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
