// A session tab's state (DESIGN §7a, "Session tab"): the glyph, and for Needs you and Failed the
// word, on main.ts's own tab button. The tab row stays imperative (main.ts creates and owns the
// buttons, as the terminal's code expects); this binds one button to the status view with one
// signals effect, writing only what changed, so the button and its children stay the same
// elements whatever the state. A tab pulses once for an event in the current project.
import { effect } from '@preact/signals';
import type { SessionId } from '../state/status';
import type { Store } from '../state/store';
import { GLYPH_CLASS, STATE_KIND, STATE_WORD } from './StateBadge';

export interface TabParts {
  button: HTMLElement;
  /** The glyph's span (class `st …`). */
  glyph: HTMLElement;
  /** The word's span (Needs you, Failed; empty otherwise). */
  word: HTMLElement;
}

/** Creates the glyph and word spans for a tab button (glyph first, then the word, before the label). */
export function tabParts(button: HTMLElement): TabParts {
  const glyph = document.createElement('span');
  glyph.className = 'st st-idle';
  glyph.setAttribute('aria-hidden', 'true');
  const word = document.createElement('span');
  word.className = 'tword';
  button.prepend(glyph, word);
  return { button, glyph, word };
}

/** Keeps `parts` showing session `id`'s state; returns the disposer (call it when the tab goes). */
export function bindTabState(parts: TabParts, store: Store, id: SessionId): () => void {
  let pulsed = false;
  return effect(() => {
    const v = store.status.value.sessions.get(id);
    const state = v?.state ?? 'starting';
    const glyph = `st ${GLYPH_CLASS[v?.glyph ?? 'ring']}`;
    if (parts.glyph.className !== glyph) parts.glyph.className = glyph;
    const word = state === 'needsYou' || state === 'failed' ? STATE_WORD[state] : '';
    if (parts.word.textContent !== word) parts.word.textContent = word;
    const kind = STATE_KIND[state];
    if (parts.button.dataset.state !== kind) parts.button.dataset.state = kind;
    // The accessible name carries the state in words for every state ("S01 · Claude: Working").
    const label = v?.label;
    if (label && parts.button.getAttribute('aria-label') !== label) parts.button.setAttribute('aria-label', label);
    const pulse = v?.pulse ?? false;
    if (pulse !== pulsed) {
      parts.button.classList.toggle('pulse', pulse);
      pulsed = pulse;
    }
  });
}
