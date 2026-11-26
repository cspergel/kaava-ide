// The quota forecaster's builders and full message check (usage.ts has the types), in the `usage`
// chunk only: main.ts hands each message to the chunk unchecked (its envelope aside), and the chunk
// checks it here before anything shows it. A word not known drops the whole message.
import type { StatuslineSnippet, UsageClientMsg, UsageSettingKey, UsageState } from './usage';

export const USAGE_SETTINGS: readonly UsageSettingKey[] = ['ceiling_5h_usd', 'ceiling_5h_tokens', 'warn_minutes_soon', 'warn_minutes_imminent', 'warn_pct'];

export const usageMsg = {
  watch: (): UsageClientMsg => ({ type: 'watch_usage' }),
  set: (key: UsageSettingKey, value: string): UsageClientMsg => ({ type: 'set_usage_setting', key, value }),
  snippet: (): UsageClientMsg => ({ type: 'statusline_snippet' }),
  interrupt: (session: number): UsageClientMsg => ({ type: 'interrupt', session_id: session }),
  hold: (session: number): UsageClientMsg => ({ type: 'set_hold', session_id: session, on: true }),
};

// The check is one small schema walk: each field a code, `?` before
// it when it may be absent. n: a finite number; c: a whole number from 0; i: a session id (u32);
// b: a boolean; s: a string; `a|b|c`: one of those words; [x]: an array of x; {…}: an object.
type Spec = string | Spec[] | { [k: string]: Spec };

const WINDOW: Spec = {
  source: 'claude_code|estimate', level_pct: '?n', as_of: '?c', level_cost_eq: 'n', level_tokens: 'c', resets_at: '?c', start_est: '?c',
  ceiling: { '?': '', cost_eq: '?n', tokens: '?c', from: 'user|learned', learned_at: '?c' },
  unit: 'pct|cost_eq|tokens', pace_5m: '?n', pace_15m: '?n', tokens_per_min_15m: 'n', idle: 'b',
  forecast: { '?': '', at: 'c', from: 'c', to: 'c', before_reset: 'b' },
  no_forecast: '?no_ceiling|idle|stale|too_few_samples|not_rising|unpriced|no_window', warn: 'none|soon|imminent|hit',
  hit: { '?': '', at: 'c', window: 'five_hour|seven_day|unknown', resets_at: '?c' }, unpriced_models: ['?s'],
};
const STATE: Spec = {
  at: 'c', five_hour: WINDOW, seven_day: { ...WINDOW, '?': '' },
  sessions: [{ session_id: 'i', tokens_window: 'c', cost_eq_window: 'n', pace_15m: 'n', share_15m: 'n', context_pct: '?n', cost_usd_cc: '?n', limit_hit_at: '?c' }],
  other: { tokens_window: 'c', cost_eq_window: 'n', share_15m: 'n', kinds: ['other_terminal|background|ended_tab'] },
  share_unit: 'pct|cost_eq|tokens', exact: { on: 'b', last_sample_at: '?c' },
  settings: { ceiling_5h_usd: '?n', ceiling_5h_tokens: '?c', warn_minutes_soon: 'c', warn_minutes_imminent: 'c', warn_pct: 'n' },
};
const SNIPPET: Spec = { entry: '?s', command: '?s', existing_command: '?s', installed_path: 's', already: 'b', note: '?s' };

const count = (v: unknown): boolean => Number.isInteger(v) && (v as number) >= 0;

/** Whether `v` is exactly what `spec` says (see above). */
function ok(v: unknown, spec: Spec): boolean {
  if (Array.isArray(spec)) {
    const item = spec[0] as Spec;
    // `['?s']`: an array that may be absent.
    if (typeof item === 'string' && item.startsWith('?')) return v === undefined || ok(v, [item.slice(1)]);
    return Array.isArray(v) && v.every((x) => ok(x, item));
  }
  if (typeof spec === 'object') {
    if (v === undefined) return '?' in spec;
    return typeof v === 'object' && v !== null && !Array.isArray(v) && Object.entries(spec).every(([k, f]) => k === '?' || ok((v as Record<string, unknown>)[k], f));
  }
  if (spec.startsWith('?')) return v === undefined || ok(v, spec.slice(1));
  switch (spec) {
    case 'n':
      return typeof v === 'number' && Number.isFinite(v);
    case 'c':
      return count(v);
    case 'i':
      return count(v) && (v as number) <= 0xffffffff;
    case 'b':
      return typeof v === 'boolean';
    case 's':
      return typeof v === 'string';
    default:
      return typeof v === 'string' && spec.split('|').includes(v);
  }
}

/** A `usage` body, checked field by field (the chunk's: main.ts hands the message over unchecked). */
export const checkUsage = (v: unknown): v is UsageState => ok(v, STATE);
/** A `statusline_snippet` body, checked. */
export const checkSnippet = (v: unknown): v is StatuslineSnippet => ok(v, SNIPPET);

