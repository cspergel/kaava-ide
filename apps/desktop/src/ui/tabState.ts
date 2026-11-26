// A session tab's state (DESIGN §7a, "Session tab"): the glyph, and for Needs you and Failed the
// word, on main.ts's own tab button. The tab row stays imperative (main.ts creates and owns the
// buttons, as the terminal's code expects); this binds one button to the status view with one
// signals effect, writing only what changed, so the button and its children stay the same
// elements whatever the state. A tab pulses once for an event in the current project.
import { effect } from '@preact/signals';
import type { SessionId } from '../state/status';
import type { Store } from '../state/store';
import { GLYPH_CLASS, STATE_KIND, STATE_WORD } from './StateBadge';
import { collides } from '../state/collisions';

export interface TabParts {
  button: HTMLElement;
  /** The glyph's span (class `st …`). */
  glyph: HTMLElement;
  /** The word's span (Needs you, Failed; empty otherwise). */
  word: HTMLElement;
}

/** The agent's icon on a tab (the prototype's): Claude Code's spark, a shell's terminal. */
const TAB_ICONS: Record<string, string> = {
  claude: '<path d="M11 3.5l1.9 5.1 5.1 1.9-5.1 1.9L11 17.5l-1.9-5.1L4 10.5l5.1-1.9z"/><path d="M18.5 15v5M16 17.5h5"/>',
  shell: '<rect x="3" y="4" width="18" height="16" rx="2.5"/><path d="M7 9l3 3-3 3M12.5 15H17"/>',
};

/**
 * Creates the glyph, icon and word spans for a tab button (the state's glyph, the program's icon,
 * then the word, before the label).
 */
export function tabParts(button: HTMLElement, program = 'shell'): TabParts {
  const icon = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  icon.setAttribute('class', `i tab-ico tab-ico-${program === 'claude' ? 'claude' : 'shell'}`);
  icon.setAttribute('viewBox', '0 0 24 24');
  icon.setAttribute('aria-hidden', 'true');
  icon.setAttribute('focusable', 'false');
  icon.innerHTML = TAB_ICONS[program] ?? TAB_ICONS.shell;
  const glyph = document.createElement('span');
  glyph.className = 'st st-idle';
  glyph.setAttribute('aria-hidden', 'true');
  const word = document.createElement('span');
  word.className = 'tword';
  button.prepend(glyph, icon, word);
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
    // A collision (the radar plan, Task 8) says "Collision" unless Needs you or Failed already speaks.
    const colliding = collides(store.collisions.value, id);
    const word = state === 'needsYou' || state === 'failed' ? STATE_WORD[state] : colliding ? 'Collision' : '';
    if (parts.word.textContent !== word) parts.word.textContent = word;
    if ((parts.button.dataset.collision !== undefined) !== colliding) parts.button.toggleAttribute('data-collision', colliding);
    const kind = STATE_KIND[state];
    if (parts.button.dataset.state !== kind) parts.button.dataset.state = kind;
    // The accessible name carries the state in words for every state ("S01 · Claude: Working").
    // An unlinked Claude tab says so (Phase 1, Task 10); a linked one adds nothing. An isolated one
    // names its own copy's branch.
    const facts = store.sessions.value.find((s) => s.id === id);
    const label = v?.label && `${v.label}${facts?.link === 'not_linked' ? ', not linked' : ''}${facts?.worktree ? `, own copy on ${facts.worktree}` : ''}`;
    if (label && parts.button.getAttribute('aria-label') !== label) parts.button.setAttribute('aria-label', label);
    const pulse = v?.pulse ?? false;
    if (pulse !== pulsed) {
      parts.button.classList.toggle('pulse', pulse);
      pulsed = pulse;
    }
  });
}
