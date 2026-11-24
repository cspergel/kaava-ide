// One state vocabulary for every surface (DESIGN §7, §8): a glyph shape, a colour and a word.
// Rows, tabs, the pill, the queue and (later) cards and panes use these, so they always agree.
// Colour is never the only cue: each state has its own glyph shape and its word.
import type { JSX } from 'preact';
import type { Glyph as GlyphName, RowState, SessionState } from '../state/status';
import { Icon } from './icons';

/** The CSS class of each glyph shape (shell.css `.st-*`). */
export const GLYPH_CLASS: Record<GlyphName, string> = {
  half: 'st-working', // half-filled circle
  ringDot: 'st-attention', // a dot inside a ring
  diamond: 'st-error',
  check: 'st-done', // a solid dot (the badge itself carries the ✓)
  ring: 'st-idle', // hollow ring
};

/** The glyph of each state. */
export const STATE_GLYPH: Record<SessionState | RowState, GlyphName> = {
  starting: 'ring', working: 'half', idle: 'ring', needsYou: 'ringDot', done: 'check', failed: 'diamond', ended: 'ring',
};

/** The prototype's names for a state (`data-state`): attention, error, done, working, idle. */
export const STATE_KIND: Record<SessionState | RowState, string> = {
  starting: 'idle', working: 'working', idle: 'idle', needsYou: 'attention', done: 'done', failed: 'error', ended: 'idle',
};

export const STATE_WORD: Record<SessionState | RowState, string> = {
  starting: 'Starting', working: 'Working', idle: 'Idle', needsYou: 'Needs you', done: 'Done', failed: 'Failed', ended: 'Ended',
};

/** The state's glyph, decorative (the word is always beside it, or in the accessible name). */
export function Glyph({ state, class: cls }: { state: SessionState | RowState; class?: string }): JSX.Element {
  return <span class={`st ${GLYPH_CLASS[STATE_GLYPH[state]]}${cls ? ` ${cls}` : ''}`} aria-hidden="true" />;
}

/**
 * The badge: solid for Needs you and Failed, tinted for Done, glyph and word for the rest
 * (DESIGN §8 "State badge"). `word` overrides the state's own word ("3/5", "Paused").
 */
export function StateBadge({ state, word }: { state: SessionState | RowState; word?: string }): JSX.Element {
  const text = word ?? STATE_WORD[state];
  if (state === 'needsYou') return <span class="sbadge attention">{text}</span>;
  if (state === 'failed') return <span class="sbadge error">{text}</span>;
  if (state === 'done')
    return (
      <span class="sbadge done">
        <Icon name="check" />
        {text}
      </span>
    );
  return (
    <span class={`sbadge ${STATE_KIND[state]}`}>
      <Glyph state={state} />
      {text}
    </span>
  );
}
