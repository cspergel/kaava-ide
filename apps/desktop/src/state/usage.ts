// The quota forecaster's words (the plan's §2.2, QF1, QF5 to QF7), pure: no DOM, no timer, no
// clock of its own. Every surface (the status-bar segment, the rail card's line, the popover, the
// toast) takes its words from here, so they always agree, and every number says where it came
// from: "from Claude Code" (Anthropic's own figure, passed through unchanged) or "est." (Kaava's
// arithmetic). A forecast is a clock time ("hit ~15:20"), never a countdown; no percentage is
// shown of a ceiling Anthropic didn't compute unless the user set it.
import type { SessionUsage, UsageState, UsageWindow } from '../usage';
import { checkSnippet, checkUsage } from '../usage-check';
import type { CardWords, UsageSignals, UsageToast, UsageView } from './usage-signals';

/** A clock time ("15:20"), as the rest of the chrome writes one (ui/names.ts `clockTime`). */
export function clock(at: number): string {
  return new Date(at).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
}

/** "310 k", "3.1 M", "820": tokens, short. */
export function tokens(n: number): string {
  if (n >= 1e6) return `${(n / 1e6).toFixed(n >= 1e7 ? 0 : 1)} M`;
  if (n >= 1e3) return `${Math.round(n / 1e3)} k`;
  return `${Math.round(n)}`;
}

/** "$18.40": dollars at API prices (est.; never a bill). */
export const dollars = (x: number): string => `$${x.toFixed(2)}`;

/** "62%": Claude Code's own percentage, as it gave it (rounded to a whole point for the bar). */
export const pct = (x: number): string => `${Math.round(x)}%`;

export const FROM_CC = 'from Claude Code';
export const EST = 'est.';

/** The window is Claude Code's own (exact limits on, a sample in this window). */
export const exact = (w: UsageWindow): boolean => w.source === 'claude_code' && w.level_pct !== undefined;

/** Whether the meter shows the attention colour (QF6): a hit projected soon, imminent, or a limit hit. */
export const attention = (w: UsageWindow): boolean => w.warn === 'soon' || w.warn === 'imminent' || w.warn === 'hit';

/** "hit ~15:20 est.": only for a forecast that comes before the reset (else the reset comes first). */
function hitWords(w: UsageWindow): string | null {
  return w.forecast && w.forecast.before_reset ? `hit ~${clock(w.forecast.at)} ${EST}` : null;
}

/** The level in est. mode: dollars when every model is priced, else tokens. */
export function estLevel(w: UsageWindow): string {
  return (w.unpriced_models?.length ?? 0) > 0 ? `${tokens(w.level_tokens)} tok` : dollars(w.level_cost_eq);
}

/** The status-bar segment (§2.2): its text, and its full words for the tooltip and screen readers. */
export function segment(u: UsageState): { text: string; label: string; attention: boolean; source: 'claude_code' | 'estimate' } {
  const w = u.five_hour;
  const parts: string[] = [];
  let label: string;
  if (w.warn === 'hit' && w.hit) {
    parts.push(`Limit reached${w.hit.resets_at !== undefined ? ` · resets ${clock(w.hit.resets_at)}` : ''}`);
    label = `${parts[0]}, ${w.hit.window === 'seven_day' ? 'weekly limit' : 'limit'} hit at ${clock(w.hit.at)}, ${FROM_CC}`;
  } else if (exact(w)) {
    parts.push(`5h ${pct(w.level_pct!)}`);
    if (w.resets_at !== undefined) parts.push(`resets ${clock(w.resets_at)}`);
    label = `5-hour window ${pct(w.level_pct!)} used, ${FROM_CC}${w.resets_at !== undefined ? `, resets ${clock(w.resets_at)}` : ''}`;
  } else {
    parts.push(`5h ≈ ${estLevel(w)} ${EST}`);
    parts.push(w.idle ? 'pace: idle' : `${tokens(w.tokens_per_min_15m)} tok/min`);
    label = `5-hour window about ${estLevel(w)} at API prices, ${EST} (Kaava's estimate from this PC's transcripts)`;
  }
  const hit = w.warn !== 'hit' ? hitWords(w) : null;
  if (hit) {
    parts.push(hit);
    label += `; at this pace the limit is hit at about ${clock(w.forecast!.at)}, ${EST}`;
  }
  return { text: parts.join(' · '), label, attention: attention(w), source: exact(w) ? 'claude_code' : 'estimate' };
}

/** A rail card's line (§2.2): "≈ 310 k tok this window · 12 k/min est." (+ "context 78% from Claude Code"). */
export function cardLine(s: SessionUsage): string {
  const out = `≈ ${tokens(s.tokens_window)} tok this window · ${tokens(s.pace_15m)}/min ${EST}`;
  return s.context_pct !== undefined ? `${out} · context ${pct(s.context_pct)} ${FROM_CC}` : out;
}

/** A card's hit line (QF6): "Limit reached · resets 16:40", the reset when known; null without a hit. */
export function hitLine(s: SessionUsage, u: UsageState): string | null {
  if (s.limit_hit_at === undefined) return null;
  const reset = u.five_hour.hit?.resets_at;
  return reset !== undefined ? `Limit reached · resets ${clock(reset)}` : 'Limit reached';
}

/**
 * Whether `u` raises the usage toast (QF6): at `imminent` (a hit within the "imminent" minutes, or
 * Claude Code's percentage at the warning level), once per window. `last`: the key of the window
 * already toasted. Returns the toast to show (or null) and the key to remember.
 */
export function toastFor(u: UsageState, last: string | null): { toast: UsageToast | null; last: string | null } {
  const w = u.five_hour;
  if (w.warn !== 'imminent') return { toast: null, last };
  const key = `5h:${w.start_est ?? w.resets_at ?? 'unknown'}`;
  if (key === last) return { toast: null, last };
  const text =
    w.forecast && w.forecast.before_reset
      ? `At this pace you'll hit your 5-hour limit at about ${clock(w.forecast.at)} · ${EST}`
      : exact(w)
        ? `Your 5-hour window is at ${pct(w.level_pct!)} · ${FROM_CC}`
        : 'Your 5-hour limit is close · est.';
  return { toast: { key, text, at: u.at }, last: key };
}

/** The view's card for `s`: `prev`'s object when its words are the same (its card is not drawn again). */
function card(s: SessionUsage, u: UsageState, prev: CardWords | undefined): CardWords {
  const next = { line: cardLine(s), hit: hitLine(s, u) };
  return prev && prev.line === next.line && prev.hit === next.hit ? prev : next;
}

/**
 * The main bundle's words for `u` (see state/usage-signals.ts): `prev` itself when every word is
 * the same (gate U1: a `usage` a second while tokens flow, whose words change far less often, drew
 * the status bar and the rail again each time), and each part `prev`'s while its words are.
 */
export function view(u: UsageState, prev: UsageView | null): UsageView {
  const next = segment(u);
  const p = prev?.segment;
  const seg = p && p.text === next.text && p.label === next.label && p.attention === next.attention && p.source === next.source ? p : next;
  const made = new Map(u.sessions.map((s) => [s.session_id, card(s, u, prev?.cards.get(s.session_id))]));
  const cards = prev && prev.cards.size === made.size && [...made].every(([id, c]) => prev.cards.get(id) === c) ? prev.cards : made;
  return prev && seg === prev.segment && cards === prev.cards ? prev : { segment: seg, cards };
}

/**
 * A `usage` came (main.ts hands it over unchecked): checked field by field (a word not known drops
 * the whole message, never guessed at), kept with its words, and the toast raised once per window.
 * Whether it was taken.
 */
export function take(s: UsageSignals, raw: unknown): boolean {
  if (!checkUsage(raw)) return false;
  s.state.value = raw;
  s.view.value = view(raw, s.view.peek());
  const t = toastFor(raw, s.toasted.last);
  s.toasted.last = t.last;
  if (t.toast) s.toast.value = t.toast;
  return true;
}

/** A `statusline_snippet` came: checked, kept. */
export function takeSnippet(s: UsageSignals, raw: unknown): boolean {
  if (!checkSnippet(raw)) return false;
  s.snippet.value = raw;
  return true;
}
