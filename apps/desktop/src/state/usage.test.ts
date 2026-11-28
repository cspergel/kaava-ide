import { describe, expect, it } from 'vitest';
import { signal } from '@preact/signals';
import fixtures from '../../../../crates/kaava-ipc/fixtures/usage_msgs.json';
import type { UsageState } from '../usage';
import { FROM_CC, cardLine, clock, hitLine, segment, take, toastFor, tokens } from './usage';
import { createUsageSignals } from './usage-signals';
import { levelLine, paceLine } from '../ui/usage-words';

const state = (name: string): UsageState => JSON.parse(JSON.stringify(fixtures.server.find((f) => f.name === name)!.json.usage)) as UsageState;
const ALL = ['usage_estimate_no_ceiling', 'usage_exact_soon', 'usage_learned_hit'];

/** Every text the meter shows for `u`. */
function texts(u: UsageState): string[] {
  const s = segment(u);
  const w = [u.five_hour, ...(u.seven_day ? [u.seven_day] : [])];
  return [s.text.includes('est.') ? s.text : `${s.text} [${s.label}]`, ...u.sessions.map(cardLine), ...w.map((x) => { const l = levelLine(x, true); return `${l.text} ${l.source}`; }), ...w.map(paceLine)];
}

describe('the usage words', () => {
  it('say Claude Code’s own level and reset, and the forecast as a clock time labelled est.', () => {
    const u = state('usage_exact_soon');
    const s = segment(u);
    expect(s.text).toBe(`5h 62% · resets ${clock(1795710000000)} · hit ~${clock(1795705200000)} est.`);
    expect(s.label).toContain(FROM_CC);
    expect(s.source).toBe('claude_code');
    expect(s.attention).toBe(true);
  });

  it('names no hit time when the reset comes first', () => {
    const u = state('usage_exact_soon');
    u.five_hour.forecast!.before_reset = false;
    expect(segment(u).text).toBe(`5h 62% · resets ${clock(1795710000000)}`);
    expect(paceLine(u.five_hour)).toContain('after the reset: the reset comes first');
  });

  it('give an estimate in dollars and pace, labelled est., with no percentage and no forecast without a ceiling', () => {
    const u = state('usage_estimate_no_ceiling');
    const s = segment(u);
    expect(s.text).toBe('5h ≈ $18.40 est. · 22 k tok/min');
    expect(s.attention).toBe(false);
    for (const t of texts(u)) expect(t, t).not.toMatch(/%/);
    expect(paceLine(u.five_hour)).toBe("Can't forecast without your limit: turn on exact limits, or enter yours");
    u.five_hour.idle = true;
    expect(segment(u).text).toBe('5h ≈ $18.40 est. · pace: idle');
  });

  it('counts an unpriced model in tokens, never in dollars', () => {
    const u = state('usage_estimate_no_ceiling');
    u.five_hour.unpriced_models = ['claude-new-9'];
    expect(segment(u).text).toBe('5h ≈ 3.1 M tok est. · 22 k tok/min');
  });

  it('shows a percentage of a ceiling only when the user set it', () => {
    const u = state('usage_learned_hit');
    expect(levelLine(u.five_hour, true).text, 'a learned ceiling: no percentage').not.toMatch(/%/);
    u.five_hour.ceiling = { cost_eq: 60, from: 'user' };
    expect(levelLine(u.five_hour, true).text).toContain('50% of your limit');
    expect(levelLine(u.five_hour, false).text, 'the boundary: not asked for').not.toMatch(/%/);
  });

  it('says a limit hit, with its reset when known', () => {
    const u = state('usage_learned_hit');
    expect(segment(u).text).toBe(`Limit reached · resets ${clock(1796029200000)}`);
    expect(segment(u).attention).toBe(true);
    expect(hitLine(u.sessions[0], u)).toBe(`Limit reached · resets ${clock(1796029200000)}`);
    delete u.five_hour.hit!.resets_at;
    expect(hitLine(u.sessions[0], u)).toBe('Limit reached');
    expect(hitLine(state('usage_exact_soon').sessions[0], state('usage_exact_soon')), 'no hit, no line').toBeNull();
  });

  it('labels every number in every state, and never counts down', () => {
    for (const name of ALL) {
      for (const t of texts(state(name))) {
        if (/\d/.test(t)) expect(/est\.|from Claude Code/.test(t), `${name}: ${t}`).toBe(true);
        expect(t, `${name}: ${t}`).not.toMatch(/\bin \d+ ?(s|sec|min|m|h|hours?)\b|\d+:\d\d:\d\d|\bleft\b|remaining/);
      }
    }
  });

  it('writes the card line with its source', () => {
    const [a] = state('usage_estimate_no_ceiling').sessions;
    expect(cardLine(a)).toBe('≈ 310 k tok this window · 12 k/min est.');
    const [b] = state('usage_exact_soon').sessions;
    expect(cardLine(b)).toBe('≈ 310 k tok this window · 12 k/min est. · context 78% from Claude Code');
  });

  it('writes tokens short, at their boundaries', () => {
    expect([tokens(999), tokens(1000), tokens(999_499), tokens(1_000_000), tokens(12_345_678)]).toEqual(['999', '1 k', '999 k', '1.0 M', '12 M']);
  });

  it('raises the toast once per window, at imminent only', () => {
    const u = state('usage_exact_soon');
    expect(toastFor(u, null).toast, 'soon: the colour only').toBeNull();
    u.five_hour.warn = 'imminent';
    const first = toastFor(u, null);
    expect(first.toast?.text).toBe(`At this pace you'll hit your 5-hour limit at about ${clock(1795705200000)} · est.`);
    expect(toastFor(u, first.last).toast, 'the same window again').toBeNull();
    u.five_hour.start_est = 1795692000000 + 5 * 3600_000;
    expect(toastFor(u, first.last).toast, 'the next window').not.toBeNull();
    const s = createUsageSignals(signal);
    expect(take(s, { ...u, five_hour: { ...u.five_hour, source: 'guess' } }), 'a word not known: not taken').toBe(false);
    expect([s.state.value, s.view.value, s.toast.value], 'nothing shown, no toast').toEqual([null, null, null]);
    take(s, u);
    s.toast.value = null; // folded away
    take(s, { ...u, at: u.at + 1000 });
    expect(s.toast.value, 'an update of the same window raises nothing').toBeNull();
  });

  it('draws the meter and the cards again only when their words change (U1)', () => {
    const s = createUsageSignals(signal);
    const u = state('usage_estimate_no_ceiling');
    take(s, u);
    const first = s.view.value!;
    let renders = 0;
    const stop = s.view.subscribe(() => renders++);
    renders = 0; // subscribe calls once at once
    // A second later: more tokens, the same words ("$18.40", "22 k tok/min", "310 k").
    const more = (x: UsageState, n: number): UsageState => ({
      ...x,
      at: x.at + n * 1000,
      five_hour: { ...x.five_hour, level_cost_eq: 18.4 + n * 0.001, level_tokens: x.five_hour.level_tokens + n * 50, tokens_per_min_15m: 22_000 + n * 10 },
      sessions: x.sessions.map((c) => ({ ...c, tokens_window: c.tokens_window + n * 40, pace_15m: c.pace_15m > 0 ? c.pace_15m + n : 0 })),
    });
    for (let n = 1; n <= 3; n++) take(s, more(u, n));
    expect(renders, 'the meter drawn again for words that did not change').toBe(0);
    expect(s.view.value).toBe(first);
    // The segment's words change (a cent more); the cards' do not: they keep their map.
    take(s, more(u, 10));
    expect(renders).toBe(1);
    expect(s.view.value!.segment.text).toBe('5h ≈ $18.41 est. · 22 k tok/min');
    expect(s.view.value!.cards).toBe(first.cards);
    // A card's words change: a new map, the other card's object kept.
    const v = s.view.value!;
    const one = more(u, 10);
    one.sessions[0].tokens_window = 400_000;
    take(s, one);
    expect(renders).toBe(2);
    expect(s.view.value!.cards).not.toBe(v.cards);
    expect(s.view.value!.cards.get(3)).toBe(v.cards.get(3));
    expect(s.view.value!.segment).toBe(v.segment);
    stop();
  });
});
