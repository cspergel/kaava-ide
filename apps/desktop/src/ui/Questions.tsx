// The Chief of Staff's questions panel (docs/plans/2026-11-28-chief-of-staff-teams.md, §2.2), in the
// `Cos` chunk: the lead's newest `kaava-questions` round, read-only from its transcript after its
// turn ends (an event, never a timer). Each question shows its recommendation, a Yes (on by
// default) and the user's own words. **Answer and Confirm only fill the composer**: the user's
// Enter sends them (R2, CS1). A missing or broken block says so, and the tab works as usual.
import type { JSX } from 'preact';
import { useState } from 'preact/hooks';
import type { QuestionsReply } from '../runs';
import { answerText, type Answer } from '../state/cosPrompts';

export interface QuestionsProps {
  /** The lead's chip (`S01`). */
  who: string;
  reply: QuestionsReply | null;
  /** Fills the composer for the lead with `text` (never sends). */
  fill: (text: string) => void;
  /** The Confirm text (the spec and the tickets as agreed). */
  confirm: string;
  /** Reads the newest block again (the user's click). */
  read: () => void;
}

export function Questions(p: QuestionsProps): JSX.Element {
  const b = p.reply?.block;
  const [answers, setAnswers] = useState<Answer[]>([]);
  const at = (i: number): Answer => answers[i] ?? { yes: true, text: '' };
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
  if (b.done) {
    return (
      <section class="st-step" aria-label="Questions">
        <p class="st-text">{b.summary ?? ''}</p>
        <p class="st-row">
          <button type="button" class="btn btn-quiet" onClick={() => p.fill(p.confirm)}>
            Confirm
          </button>
          <span class="st-note">Fills the composer; your Enter sends it.</span>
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
        <button type="button" class="btn btn-quiet" onClick={() => (p.fill(answerText(b, answers)), setAnswers([]))}>
          Answer
        </button>
        <span class="st-note">{`Round ${b.round}: fills the composer; your Enter sends it.`}</span>
      </p>
    </section>
  );
}
