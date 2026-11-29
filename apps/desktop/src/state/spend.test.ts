// Smart mode's Spend model (state/spend.ts; the Chief of Staff plan, Part S, SM3): budgets at their
// exact boundaries, "est." on every estimate, the allowlist flag, the drill-down's honest
// comparison, and the shared fixture (crates/kaava-ipc/fixtures/smart_msgs.json).
import { describe, expect, it } from 'vitest';
import fixtures from '../../../../crates/kaava-ipc/fixtures/smart_msgs.json';
import { agentName, allowlist, budgetMark, checkFacts, checkSpend, drift, factWords, nodeOf, spendLine, tokens, wrapUp } from './spend';

const SPEND = fixtures.lead_spend;

describe('the spend', () => {
  it('reads the fixture whole, and refuses a damaged one', () => {
    expect(checkSpend(SPEND)).toEqual(SPEND);
    expect(checkSpend({ ...SPEND, agents: -1 })).toBeNull();
    expect(checkSpend({ ...SPEND, models: [{ model: 'opus' }] })).toBeNull();
    expect(checkSpend(undefined)).toBeNull();
    expect(checkSpend({ agents: 1, passed: 0, failed: 0, retried: 0 })).toEqual({ agents: 1, passed: 0, failed: 0, retried: 0, models: [], est: false });
  });

  it('says a lead\'s spend as the plan does, "est." on every estimate', () => {
    const l = spendLine('kaava-supervisor-lead', checkSpend(SPEND), undefined);
    expect(l.words).toBe('kaava-supervisor-lead: est. 410k tokens · 9 agents: 3 haiku / 4 sonnet / 2 opus · 2 retried · 1 failed');
    const exact = spendLine('l', { ...checkSpend(SPEND)!, est: false }, undefined);
    expect(exact.words.startsWith('l: 410k tokens')).toBe(true);
    // No figure in the reports: the lead tab's usage stands in, said so, and estimated.
    expect(spendLine('l', { ...checkSpend(SPEND)!, tokens: undefined }, undefined, 120_000).words).toContain("est. 120k tokens (its tab's usage)");
    expect(spendLine('l', null, undefined).words).toBe('l: no token figure yet');
  });

  it('marks the budget amber at exactly 80 % and red at exactly 100 %', () => {
    expect([budgetMark(479_999, 600_000), budgetMark(480_000, 600_000), budgetMark(599_999, 600_000), budgetMark(600_000, 600_000), budgetMark(900_000, 600_000)]).toEqual(['ok', 'warn', 'warn', 'over', 'over']);
    const node = { label: 'Supervisor lead', role: 'team_lead', models: 'smart' as const, budget: 600_000 };
    expect(spendLine('kaava-supervisor-lead', checkSpend(SPEND), node).budget).toEqual({ words: 'est. 410k of 600k tokens', mark: 'ok' });
    expect(spendLine('kaava-supervisor-lead', { ...checkSpend(SPEND)!, tokens: 480_000 }, node).budget?.mark).toBe('warn');
    expect(spendLine('kaava-supervisor-lead', { ...checkSpend(SPEND)!, tokens: 600_000 }, node).budget?.mark).toBe('over');
    expect(spendLine('kaava-supervisor-lead', null, node).budget, 'no figure: no mark, never a guess').toBeUndefined();
    // The wrap-up is a composer fill with its caret, no command.
    const w = wrapUp('kaava-supervisor-lead', 'est. 600k of 600k tokens');
    expect(w.endsWith('▌')).toBe(true);
    expect(w).not.toMatch(/^\//);
  });

  it("flags a Smart lead's model outside its allowlist, only for a Smart lead", () => {
    const node = { label: 'Desktop lead', models: 'smart' as const, allowed: ['haiku', 'sonnet'] };
    expect(spendLine('kaava-desktop-lead', checkSpend(SPEND), node).outside).toBe('kaava-desktop-lead used opus; allowed: haiku, sonnet');
    expect(spendLine('kaava-desktop-lead', checkSpend(SPEND), { ...node, models: 'fixed' }).outside).toBeUndefined();
    expect(spendLine('kaava-desktop-lead', checkSpend(SPEND), { ...node, allowed: [] }).outside, 'the default allows opus').toBeUndefined();
    expect(allowlist({ label: 'x', allowed: ['Fable', 'haiku'] })).toEqual(['haiku', 'fable']);
  });

  it("names a lead as the supervisor's agent files do", () => {
    expect(agentName('Supervisor lead')).toBe('kaava-supervisor-lead');
    expect(agentName('DB: "main"\n---')).toBe('kaava-db-main');
    expect(agentName('日本')).toBe('kaava-agent');
    expect(agentName('a'.repeat(60))).toBe(`kaava-${'a'.repeat(40)}`);
    const team = { lead: { label: 'Chief of Staff', models: 'smart' as const, budget: 9 }, teams: [{ label: 'Desktop lead' }, { label: 'Supervisor lead', budget: 5 }] };
    expect(nodeOf(team, 'kaava-supervisor-lead')?.budget).toBe(5);
    // E2E run 4: the main lead reports as "kaava-lead"; its node is the team's own lead.
    expect(nodeOf(team, 'kaava-lead')?.budget).toBe(9);
    expect(nodeOf(team, 'kaava-chief-of-staff')?.budget).toBe(9);
    expect(nodeOf(team, 'kaava-docs-lead')).toBeUndefined();
    expect([tokens(950), tokens(410_000), tokens(1_250_000)]).toEqual(['950', '410k', '1.25M']);
  });
});

describe('the drill-down', () => {
  const facts = checkFacts(fixtures.server.find((e) => e.name === 'spawn_facts')!.json)!;

  it('reads the fixture whole, and refuses a damaged reply', () => {
    expect(facts.spawns).toHaveLength(2);
    expect(facts.more).toBe(2);
    expect(checkFacts(fixtures.server.find((e) => e.name === 'spawn_facts_none')!.json)).toEqual({ session_id: 4, spawns: [], more: 0, found: false });
    expect(checkFacts({ type: 'spawn_facts', session_id: 1, spawns: [{ id: 3, depth: 1 }] })).toBeNull();
    expect(checkFacts({ type: 'cos', session_id: 1 })).toBeNull();
  });

  it('says each call, and where the transcripts and the reports disagree, both ways', () => {
    expect(factWords(facts.spawns[0])).toBe("kaava-supervisor-impl-1 · T02 cache schema · haiku · low · 4k tokens · a team lead's");
    // E2E run 4: a background call's status was shown raw; the lead's own outcome wins where it has one.
    const bg = { id: 'a9', agent_type: 'kaava-lead-sonnet-medium', description: 'T03 reader', model: 'sonnet', status: 'async_launched', depth: 1 };
    expect(factWords(bg)).toBe('kaava-lead-sonnet-medium · T03 reader · sonnet · started (async)');
    expect(factWords(bg, [{ ticket: 'T03', model: 'sonnet', outcome: 'pass' }])).toBe('kaava-lead-sonnet-medium · T03 reader · sonnet · pass');
    expect(factWords(bg, [{ ticket: 'T03', model: 'haiku', outcome: 'fail' }, { ticket: 'T04', outcome: 'pass' }]), 'another model or ticket').toContain('started (async)');
    expect(drift([{ model: 'haiku', n: 1 }], facts.spawns)).toEqual([]);
    expect(drift([{ model: 'opus', n: 1 }], facts.spawns)).toEqual(['seen haiku · not reported', 'reported opus · not seen']);
    expect(drift([{ model: 'opus', n: 1 }], []), 'nothing read: nothing said').toEqual([]);
  });
});
