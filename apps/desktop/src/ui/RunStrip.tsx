// The run strip (the controller plan, M2.4; Q12's recommended answer: one line under the stage,
// shown only while the shown project has a run), its own lazy chunk with its CSS. It reads one
// signal, the shown project's run (ui/mount.tsx's `LazyRunStrip` computes it), so it is drawn
// again only when that run changes: never for another project's run, a preset saved, or a tick
// (there is none).
//
// - **The line:** the step the run is at ("Step 2 of 4"), its state (waiting, ready, held, sent,
//   finished…, with its evidence in the tooltip), **Send ▸** (ready; "Send anyway" while waiting;
//   off while held), **Skip step**, **Steps** (every step and its state) and **End run**.
// - **Send ▸ fills the composer** with the step's To, Mode and text; the user's Enter sends it
//   (state/runs.ts `sendStep`). Never a Needs-you item, never a toast.
// - **The retarget question** (MC15), once, after an Isolate of a tab later steps name.
import type { ReadonlySignal } from '@preact/signals';
import type { JSX } from 'preact';
import { useState } from 'preact/hooks';
import { runsLink, type RunView } from '../runs';
import { bind, current, endRun, MODE_WORD, retarget, sendable, sendStep, skipStep, stateWords, tabWord } from '../state/runs';
import type { Actions, Store } from '../state/store';
import { adoptCss } from './adopt-css';
import css from './runstrip.css?inline';

bind(runsLink);

/** How often the strip rendered (tests' counter). */
export const stripCounters = { strip: 0 };

interface Props {
  store: Store;
  actions: Actions;
  run: ReadonlySignal<RunView | null>;
}

export function RunStrip({ store, run }: Props): JSX.Element | null {
  stripCounters.strip++;
  adoptCss('runstrip', css);
  const [open, setOpen] = useState(false);
  const r = run.value;
  if (!r) return null;
  const at = current(r);
  const ids = r.steps.map((s) => s.id);
  const ask = r.asks?.[0];
  const tabs = (s: RunView['steps'][number]): string => (s.sessions.length > 0 ? s.sessions.map((id) => tabWord(store, id)).join(', ') : `${s.new_tabs ?? 0} new tab${s.new_tabs === 1 ? '' : 's'}`);
  return (
    <div class="run-strip" role="region" aria-label={`Run: ${r.name}`}>
      <p class="rs-line">
        <span class="rs-name">{`▸ ${r.name}`}</span>
        {at ? (
          <>
            <span class="rs-at">{`Step ${at.i + 1} of ${r.steps.length}`}</span>
            <span class={`rs-state s-${at.step.state}`} title={at.step.evidence?.detail}>
              {stateWords(at.step, ids)}
            </span>
            {(at.step.state === 'ready' || at.step.state === 'waiting' || at.step.state === 'held') && (
              <button
                type="button"
                class={at.step.state === 'ready' ? 'btn btn-quiet' : 'btn'}
                disabled={!sendable(at.step)}
                title={at.step.state === 'held' ? 'Its tab is held: Release it first' : `Puts step ${at.i + 1} in the composer for ${tabs(at.step)}; Enter sends it`}
                onClick={() => sendStep(store, r, at.step)}
              >
                {at.step.state === 'waiting' ? 'Send anyway' : 'Send ▸'}
              </button>
            )}
            {at.step.state !== 'sent' && (
              <button type="button" class="btn" onClick={() => skipStep(r, at.step.id)}>
                Skip step
              </button>
            )}
          </>
        ) : (
          <span class="rs-at">Every step is done</span>
        )}
        <span class="rs-end">
          <button type="button" class="btn" aria-expanded={open} onClick={() => setOpen(!open)}>
            Steps
          </button>
          <button type="button" class="btn" onClick={() => endRun(r)}>
            End run
          </button>
        </span>
      </p>
      {r.note && (
        <p class="rs-note" role="status">
          {r.note}
        </p>
      )}
      {ask && (
        <p class="rs-ask">
          {`${tabWord(store, ask.from)} was isolated into ${tabWord(store, ask.to)}. Send its next step${ask.steps.length === 1 ? '' : 's'} to ${tabWord(store, ask.to)} instead?`}
          <button type="button" class="btn" onClick={() => retarget(r, ask.from, ask.to, false)}>
            {`Send to ${tabWord(store, ask.to)}`}
          </button>
          <button type="button" class="btn" onClick={() => retarget(r, ask.from, ask.to, true)}>
            {`Keep ${tabWord(store, ask.from)}`}
          </button>
        </p>
      )}
      {open && (
        <ol class="rs-steps" aria-label="Steps">
          {r.steps.map((s, i) => (
            <li key={s.id} class={i === at?.i ? 'now' : undefined} title={s.evidence?.detail}>
              {`${i + 1} · ${tabs(s)} · ${MODE_WORD[s.mode]} · suits /effort ${s.effort} · ${stateWords(s, ids)}`}
            </li>
          ))}
        </ol>
      )}
    </div>
  );
}
