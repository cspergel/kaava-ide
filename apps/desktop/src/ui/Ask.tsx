// A question in the page (its own chunk), in place of window.confirm, alert and prompt: those block
// the page, and with it the WebView's every call, until answered (an E2E run saw the page hang on
// one after a supervisor restart). The words and choices are the ones the blocking dialog had. It
// opens with the focus on its words, never on a button, so a key typed for a terminal can't answer
// it: its action runs only on a click of OK (or Enter on OK, or in its field, once focused there).
// Tab goes round its controls; Esc is its Cancel; a click elsewhere leaves it unanswered.
import type { JSX } from 'preact';
import { useLayoutEffect, useRef } from 'preact/hooks';
import css from './ask.css?inline';
import { adoptCss } from './adopt-css';
import { Popover, type CloseReason } from './Popover';
import type { Ask, AskChoice, Rect } from '../state/store';

interface Props {
  ask: Ask;
  anchor: Rect | null;
  onClose: (r: CloseReason) => void;
}

export function AskDialog({ ask, anchor, onClose }: Props): JSX.Element {
  adoptCss('ask', css);
  const field = useRef<HTMLInputElement>(null);
  // Its first value, once: what is typed then is the user's.
  useLayoutEffect(() => {
    if (field.current) field.current.value = ask.input ?? '';
  }, []);
  const done = (choice: AskChoice): void => {
    const value = field.current?.value ?? '';
    // Answered, then closed: the next question waiting (main.ts) shows once this one has gone.
    ask.answer(choice, value);
    onClose(choice === 'dismiss' ? 'outside' : 'escape');
  };
  const cancel = ask.cancel === undefined ? 'Cancel' : ask.cancel;
  return (
    <Popover anchor={anchor} align="end" role="dialog" label={ask.label} class="menu ask" trigger="ask" trap onClose={(r) => done(r === 'escape' ? 'cancel' : 'dismiss')}>
      <div class="ask-text" tabIndex={-1} data-autofocus={ask.input === undefined ? '' : undefined}>
        {ask.text.split('\n\n').map((p, i) => (
          <p key={i}>{p}</p>
        ))}
      </div>
      {ask.input !== undefined && (
        <input
          ref={field}
          class="ask-field"
          aria-label={ask.label}
          data-autofocus
          onKeyDown={(e) => {
            if (e.key !== 'Enter') return;
            e.preventDefault();
            done('ok');
          }}
        />
      )}
      <div class="ask-acts">
        <button type="button" class="btn btn-quiet" data-ask="ok" onClick={() => done('ok')}>
          {ask.ok ?? 'OK'}
        </button>
        {cancel !== null && (
          <button type="button" class="btn btn-ghost" data-ask="cancel" onClick={() => done('cancel')}>
            {cancel}
          </button>
        )}
      </div>
    </Popover>
  );
}
