// The quota forecaster's messages (FEATURE_USAGE; crates/kaava-ipc/src/usage.rs, the plan
// docs/plans/2026-11-27-quota-forecaster.md §4): the types and the envelope's check (the main
// bundle's); the builders and the full check are usage-check.ts's (the `usage` chunk's). In files
// of their own so the other lanes' protocol additions don't collide (as compose.ts).
//
// Rules:
// - `watch_usage` (only if `welcome.features` lists FEATURE_USAGE): a `usage` at once, the model
//   run then, and one on each change after it (at most one a second, none while nothing changes).
//   The client sends it again when the usage popover opens, to have the reset and idle facts as of
//   then: that is how they are kept true without a timer here.
// - Every number says where it came from: `source` `claude_code` ("from Claude Code", Anthropic's
//   own figure from the opt-in status line) or `estimate` ("est.", Kaava's arithmetic).
// - A word this file does not know is refused, never guessed at: the whole message is dropped.

export const FEATURE_USAGE = 'usage';
/** The radar plan's Interrupt and Hold (its Task 6): offered only when the supervisor lists it. */
export const FEATURE_INTERRUPT = 'interrupt';

export type UsageSettingKey = 'ceiling_5h_usd' | 'ceiling_5h_tokens' | 'warn_minutes_soon' | 'warn_minutes_imminent' | 'warn_pct';

export type UsageSource = 'claude_code' | 'estimate';
export type UsageUnit = 'pct' | 'cost_eq' | 'tokens';
export type NoForecast = 'no_ceiling' | 'idle' | 'stale' | 'too_few_samples' | 'not_rising' | 'unpriced' | 'no_window';
export type UsageWarn = 'none' | 'soon' | 'imminent' | 'hit';
export type HitWindow = 'five_hour' | 'seven_day' | 'unknown';
export type OtherKind = 'other_terminal' | 'background' | 'ended_tab';

export interface UsageCeiling {
  cost_eq?: number;
  tokens?: number;
  from: 'user' | 'learned';
  learned_at?: number;
}

export interface UsageForecast {
  at: number;
  from: number;
  to: number;
  before_reset: boolean;
}

export interface UsageHit {
  at: number;
  window: HitWindow;
  resets_at?: number;
}

export interface UsageWindow {
  source: UsageSource;
  level_pct?: number;
  as_of?: number;
  level_cost_eq: number;
  level_tokens: number;
  resets_at?: number;
  start_est?: number;
  ceiling?: UsageCeiling;
  unit: UsageUnit;
  pace_5m?: number;
  pace_15m?: number;
  tokens_per_min_15m: number;
  idle: boolean;
  forecast?: UsageForecast;
  no_forecast?: NoForecast;
  warn: UsageWarn;
  hit?: UsageHit;
  unpriced_models?: string[];
}

export interface SessionUsage {
  session_id: number;
  tokens_window: number;
  cost_eq_window: number;
  pace_15m: number;
  share_15m: number;
  context_pct?: number;
  cost_usd_cc?: number;
  limit_hit_at?: number;
}

export interface OtherUsage {
  tokens_window: number;
  cost_eq_window: number;
  share_15m: number;
  kinds: OtherKind[];
}

export interface UsageSettings {
  ceiling_5h_usd?: number;
  ceiling_5h_tokens?: number;
  warn_minutes_soon: number;
  warn_minutes_imminent: number;
  warn_pct: number;
}

export interface UsageState {
  at: number;
  five_hour: UsageWindow;
  seven_day?: UsageWindow;
  sessions: SessionUsage[];
  other: OtherUsage;
  share_unit: UsageUnit;
  exact: { on: boolean; last_sample_at?: number };
  settings: UsageSettings;
}

export interface StatuslineSnippet {
  entry?: string;
  command?: string;
  existing_command?: string;
  installed_path: string;
  already: boolean;
  note?: string;
}

export type UsageServerMsg = { type: 'usage'; usage: UsageState } | { type: 'statusline_snippet'; snippet: StatuslineSnippet };

export type UsageClientMsg =
  | { type: 'watch_usage' }
  | { type: 'set_usage_setting'; key: UsageSettingKey; value: string }
  | { type: 'statusline_snippet' }
  // The radar plan's (FEATURE_INTERRUPT), sent only when the supervisor lists it.
  | { type: 'interrupt'; session_id: number }
  | { type: 'set_hold'; session_id: number; on: boolean };

/**
 * The envelope only (protocol.ts, the main bundle): `usage` and `snippet` are objects. Their fields
 * are checked by the `usage` chunk when it takes them (state/usage.ts `take`), as the review
 * card's chunk checks a review.
 */
export function parseUsageMsg(m: Record<string, unknown>): UsageServerMsg | null {
  const body = m.type === 'usage' ? m.usage : m.snippet;
  return typeof body === 'object' && body !== null && !Array.isArray(body) ? (m as unknown as UsageServerMsg) : null;
}
