// The Chief of Staff's questions panel (docs/plans/2026-11-28-chief-of-staff-teams.md, §2.2), in the
// `Cos` chunk: the lead's newest `kaava-questions` round, read-only from its transcript after its
// turn ends (an event, never a timer). Each question shows its recommendation, a Yes (on by
// default) and the user's own words. **Answer and Confirm send** (the user's decision, 2026-11-30:
// "Approve/Answer sends"; it was fill-only, R2, CS1, and in the first greenfield run the answer sat
// in a hidden composer): the click is the user's send, to the lead's tab, held while it works
// (ui/cosAnswer.ts). Once per round: the button then says sending, waiting or sent. A missing or
// broken block says so, and the tab works as usual.
import type { JSX } from 'preact';
import { useState } from 'preact/hooks';
import type { QuestionsReply } from '../runs';
import { answerText, type Answer } from '../state/cosPrompts';
import type { AnswerView } from './cosAnswer';

export interface QuestionsProps {
  /** The lead's chip (`S01`). */
  who: string;
  reply: QuestionsReply | null;
  /**
   * Sends `text` to the lead as this round's Answer (or its Confirm: `done`), the click being the
   * user's send (ui/cosAnswer.ts `answerLead`). Returns why it was refused, else null.
   */
  answer: (text: string, round: number, done: boolean) => string | null;
  /** This round's answer, once sent (null: none, it can be answered). */
  sent: (round: number, done: boolean) => AnswerView | null;
  /** The Confirm text (the spec and the tickets as agreed). */
  confirm: string;
  /** Reads the newest block again (the user's click). */
  read: () => void;
  /** Retry: this round's answer, as sent, again (ui/cosAnswer.ts `retryAnswer`). */
  retry?: (round: number, done: boolean) => void;
}

export function Questions(p: QuestionsProps): JSX.Element {
  const b = p.reply?.block;
  const [answers, setAnswers] = useState<Answer[]>([]);
  const at = (i: number): Answer => answers[i] ?? { yes: true, text: '' };
  const [refused, setRefused] = useState<string | null>(null);
  const set = (i: number, a: Partial<Answer>): void => setAnswers(Array.from({ length: Math.max(answers.length, i + 1) }, (_, k) => (k === i ? { ...at(k), ...a } : at(k))));
  if (!b) {
    const why = p.reply?.text && p.reply.message ? ` (${p.reply.line ? `line ${p.reply.line}: ` : ''}${p.reply.message})` : '';
    return (
      <section class="st-step" aria-label="Questions">
        <p class="st-note">{p.reply ? `No questions block in ${p.who}'s last reply${why}; answer in the tab.` : `Waiting for ${p.who}'s first round: it shows here when its turn ends.`}</p>
        <button type="button" class="btn" onClick={p.read}>
          Read the reply
        </button>
      </section>
    );
  }
  const out = p.sent(b.round, !!b.done);
  // A failed send may go again; one sent or waiting may not (a second click is refused).
  const busy = out !== null && out.at !== 'failed';
  const send = (text: string): boolean => {
    const why = p.answer(text, b.round, !!b.done);
    setRefused(why);
    return why === null;
  };
  // Retry: this round's answer, exactly as sent, again (it failed, or waits only on this window).
  const again = out?.retry && p.retry && (
    <button type="button" class="btn btn-ghost" data-retry onClick={() => p.retry!(b.round, !!b.done)}>
      Retry
    </button>
  );
  const status = (idle: string): string => (out ? `Round ${b.round}: ${out.words}${out.at === 'sent' ? ` to ${p.who}` : ''}` : (refused ?? idle));
  if (b.done) {
    return (
      <section class="st-step" aria-label="Questions">
        <p class="st-text">{b.summary ?? ''}</p>
        <p class="st-row">
          <button type="button" class="btn btn-quiet" disabled={busy} onClick={() => send(p.confirm)}>
            Confirm
          </button>
          <span class="st-note" data-answer={out?.at}>{status(`Sends your confirmation to ${p.who} (held while it works).`)}</span>
          {again}
        </p>
      </section>
    );
  }
  return (
    <section class="st-step" aria-label="Questions">
      <ol class="tb-subs">
        {b.questions.map((q, i) => (
          <li key={q.n}>
            <p class="st-text">{`${q.n}. ${q.q}`}</p>
            <p class="st-note">{`Recommended: ${q.recommended}${q.why ? ` (${q.why})` : ''}`}</p>
            <p class="st-row">
              <label>
                <input type="checkbox" checked={at(i).yes} onChange={(e) => set(i, { yes: e.currentTarget.checked })} /> Yes
              </label>
              <input class="grow" aria-label={`Answer ${q.n}`} placeholder={at(i).yes ? 'Anything to add (optional)' : 'Your answer'} value={at(i).text} onInput={(e) => set(i, { text: e.currentTarget.value })} />
            </p>
          </li>
        ))}
      </ol>
      <p class="st-row">
        <button type="button" class="btn btn-quiet" disabled={busy} onClick={() => send(answerText(b, answers)) && setAnswers([])}>
          Answer
        </button>
        <span class="st-note" data-answer={out?.at}>{status(`Round ${b.round}: sends your answers to ${p.who} (held while it works).`)}</span>
        {again}
      </p>
    </section>
  );
}
