// The usage popover's words (the quota forecaster's §2.2): each window's level with its source,
// the pace and the forecast as clock times, the ceiling, and the shares. Only the popover's chunk
// (`usage`) imports this file, so its words cost the main bundle nothing; the segment's, the card
// line's and the toast's are state/usage.ts's (main bundle).
import type { NoForecast, SessionUsage, UsageState, UsageWindow } from '../usage';
import { EST, FROM_CC, clock, dollars, estLevel, exact, pct, tokens } from '../state/usage';

/** Why there is no forecast, in the meter's words. */
export const NO_FORECAST_WORDS: Record<NoForecast, string> = {
  no_ceiling: "Can't forecast without your limit: turn on exact limits, or enter yours",
  idle: 'Pace: idle (no usage for 10 minutes)',
  stale: "No new sample from Claude Code for 10 minutes: no forecast",
  too_few_samples: 'Not enough samples yet for a pace',
  not_rising: 'Pace: not rising',
  unpriced: 'A model here has no price yet: enter your limit in tokens to forecast',
  no_window: 'No 5-hour window has started',
};

/** A window's level line in the popover, with its source. */
export function levelLine(w: UsageWindow, userCeiling: boolean): { text: string; source: string } {
  if (exact(w)) {
    const asOf = w.idle && w.as_of !== undefined ? ` · as of ${clock(w.as_of)}` : '';
    return { text: `${pct(w.level_pct!)} used${w.resets_at !== undefined ? ` · resets ${clock(w.resets_at)}` : ''}${asOf}`, source: FROM_CC };
  }
  const parts = [`≈ ${estLevel(w)} at API prices`, `${tokens(w.level_tokens)} tok`];
  // A percentage only of a ceiling the user set (never one Kaava guessed).
  const c = w.ceiling;
  if (userCeiling && c && c.from === 'user') {
    const of = w.unit === 'tokens' && c.tokens ? w.level_tokens / c.tokens : c.cost_eq ? w.level_cost_eq / c.cost_eq : null;
    if (of !== null) parts.push(`${pct(of * 100)} of your limit`);
  }
  if (w.start_est !== undefined && w.resets_at !== undefined) parts.push(`window ${clock(w.start_est)}–${clock(w.resets_at)}`);
  return { text: parts.join(' · '), source: EST };
}

/** The pace line: the forecast with its range and whether it comes before the reset, or why none. */
export function paceLine(w: UsageWindow): string {
  if (w.warn === 'hit' && w.hit) return `Limit reached at ${clock(w.hit.at)}${w.hit.resets_at !== undefined ? ` · resets ${clock(w.hit.resets_at)}` : ''} · ${FROM_CC}`;
  const f = w.forecast;
  if (f) {
    const range = f.from !== f.to ? ` (${clock(f.from)}–${clock(f.to)})` : '';
    return `${f.before_reset ? '▲ hit' : 'At this pace, a hit'} about ${clock(f.at)}${range}, ${f.before_reset ? 'before the reset' : 'after the reset: the reset comes first'} · ${EST}`;
  }
  return w.no_forecast ? NO_FORECAST_WORDS[w.no_forecast] : `${tokens(w.tokens_per_min_15m)} tok/min · ${EST}`;
}

/** The ceiling's words: whose, and when learned. */
export function ceilingLine(w: UsageWindow): string | null {
  const c = w.ceiling;
  if (!c) return null;
  const amount = [c.cost_eq !== undefined ? dollars(c.cost_eq) : '', c.tokens !== undefined ? `${tokens(c.tokens)} tok` : ''].filter(Boolean).join(' or ');
  return c.from === 'user' ? `Your limit: ${amount}` : `Limit ${amount}, learned from a limit hit on ${new Date(c.learned_at ?? 0).toLocaleDateString()} · ${EST}`;
}

/** Share of the last 15 minutes ("48%"), est. */
export const share = (x: number): string => `${Math.round(x * 100)}%`;

const KIND_WORDS = { other_terminal: 'other terminals', background: 'background sessions', ended_tab: 'closed Kaava tabs' } as const;

/** "Other Claude Code activity on this PC" and who. */
export function otherWords(u: UsageState): string {
  const kinds = u.other.kinds.map((k) => KIND_WORDS[k]);
  return kinds.length > 0 ? `(${kinds.join(', ')})` : '';
}

/** The popover's agent rows: by share of the last 15 minutes, largest first. */
export function byShare(u: UsageState): SessionUsage[] {
  return [...u.sessions].sort((a, b) => b.share_15m - a.share_15m || a.session_id - b.session_id);
}

