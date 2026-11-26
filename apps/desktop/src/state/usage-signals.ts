// The quota forecaster's state in the main bundle (FEATURE_USAGE): only what the status bar, the
// rail and the toast read, already in words. The words, the message check and the popover are the
// `usage` chunk's (ui/Usage.tsx, state/usage.ts), loaded when the supervisor's first `usage` comes:
// the main bundle carries no forecaster arithmetic. No timer here.
import type { Signal } from '@preact/signals';
import type { StatuslineSnippet, UsageState } from '../usage';
import type { Composer } from './compose';

/** The status-bar segment's words (state/usage.ts `segment`). */
export interface SegmentWords {
  text: string;
  /** Its full words, with where each number came from: the tooltip and the accessible name. */
  label: string;
  attention: boolean;
  source: 'claude_code' | 'estimate';
}

/** A rail card's usage line and hit line (state/usage.ts `cardLine`, `hitLine`). */
export interface CardWords {
  line: string;
  hit: string | null;
}

/** What the main bundle shows, in words: made by the chunk from each `usage`. */
export interface UsageView {
  segment: SegmentWords;
  /** By tab id; an unchanged card keeps its object, so its card is not drawn again. */
  cards: ReadonlyMap<number, CardWords>;
}

/** A toast (QF6): once per window, at `imminent`. */
export interface UsageToast {
  /** The window it is for (its start, or its reset): one toast each. */
  key: string;
  text: string;
  at: number;
}

/** The chrome's usage state (main.ts and the chunk write it from the supervisor's messages). */
export interface UsageSignals {
  /** The supervisor lists FEATURE_USAGE. */
  on: Signal<boolean>;
  /** The supervisor lists FEATURE_INTERRUPT (the radar plan's Interrupt and Hold). */
  interrupt: Signal<boolean>;
  /** The latest `usage`, checked (the chunk's `take`). */
  state: Signal<UsageState | null>;
  /** Its words for the bar and the cards. */
  view: Signal<UsageView | null>;
  /** The latest `statusline_snippet`, checked. */
  snippet: Signal<StatuslineSnippet | null>;
  /** The usage toast up now, if any (folded away like a Done toast). */
  toast: Signal<UsageToast | null>;
  /** The key of the window already toasted. */
  toasted: { last: string | null };
}

/** `signal` is the store's (state/store.ts). */
export function createUsageSignals(signal: <T>(v: T) => Signal<T>): UsageSignals {
  return {
    on: signal(false),
    interrupt: signal(false),
    state: signal<UsageState | null>(null),
    view: signal<UsageView | null>(null),
    snippet: signal<StatuslineSnippet | null>(null),
    toast: signal<UsageToast | null>(null),
    toasted: { last: null },
  };
}

/** The suggestion Lower effort… puts in the composer (QF7): Opus at a lower effort, never another model. */
export const LOWER_EFFORT = '/effort low';

/**
 * Lower effort… (QF7): the composer to this one tab, with `/effort low` in the field, shown and
 * editable. Nothing is sent: the user sends it, changes it, or closes the field.
 */
export function suggestLowerEffort(c: Composer, session: number): void {
  c.askFor(session);
  c.text.value = LOWER_EFFORT;
}
