// A Chief of Staff card's answer, as every card shows it (ui/cosAnswer.ts `answerView`): sending,
// sent, waiting and why, or failed and why, with **Retry** (the user's click: the same answer
// again, to the lead's tab) wherever the answer failed or waits only on this window.
import type { JSX } from 'preact';
import type { AnswerView } from './cosAnswer';

export function AnswerState({ a, retry, class: cls = 'bm-sub' }: { a: AnswerView | null; retry: () => void; class?: string }): JSX.Element | null {
  if (!a) return null;
  return (
    <>
      <span class={cls} data-answer={a.at}>
        {a.words}
      </span>
      {a.retry && (
        <button type="button" class="btn btn-ghost" data-retry onClick={retry}>
          Retry
        </button>
      )}
    </>
  );
}
