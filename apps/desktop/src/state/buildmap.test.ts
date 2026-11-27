// The Build Map's board, pure (the controller plan, M1.6): the plan checked whole, the columns and
// their counts, owners resolved to the project's tabs, the evidence beside each state, MC10's
// stale mark at exactly 10 minutes by the event clock, and no percentage anywhere.
import { describe, expect, it } from 'vitest';
import fixtures from '../../../../crates/kaava-ipc/fixtures/plan_msgs.json';
import { boardView, changedCards, checkCommits, checkPlan, planChanges, STALE_MS, type Ctx, type Plan } from './buildmap';
import type { SessionFacts } from './store';
import type { SessionView } from './status';

const FULL = fixtures.server.find((e) => e.name === 'plan_full')!.json as Record<string, unknown>;
const plan = (): Plan => checkPlan(FULL.plan)!;

const tab = (id: number, chip: number, alive = true): SessionFacts =>
  ({ id, title: `S0${chip}`, program: 'claude', folder: 'C:\\Work\\App', project: 'c:\\work\\app', alive, exitCode: null, orphan: false, saveScreen: true, chip }) as SessionFacts;
const view = (state: SessionView['state'], word: string): SessionView => ({ session: 0, project: '', state, word, glyph: 'ring', label: '', activity: false, pulse: false });

function ctx(over: Partial<Ctx> = {}): Ctx {
  return {
    sessions: [tab(11, 2), tab(12, 3)],
    states: new Map([[11, view('working', 'Working')], [12, view('needsYou', 'Needs you')]]),
    quiet: new Map(),
    commits: checkCommits(FULL.commits),
    now: 1_000_000,
    clock: (at) => `t${at}`,
    ...over,
  };
}

describe('checkPlan', () => {
  it('takes the fixture whole, and refuses a plan with any field of the wrong kind', () => {
    expect(plan().tasks).toHaveLength(7);
    expect(checkPlan({ ...(FULL.plan as object), tasks: [{ id: '1', phase: '1', name: 'x', state: 'blocked' }] })).toBeNull();
    expect(checkPlan({ ...(FULL.plan as object), phases: [{ id: 1, name: 'x' }] })).toBeNull();
    expect(checkPlan({ phases: [], tasks: [{ id: '1', phase: '1', name: 'x', state: 'done', after: [1] }] })).toBeNull();
    expect(checkPlan({ phases: [], tasks: [] })).toEqual({ phases: [], tasks: [], revisions: [], dropped: 0 });
    expect(checkPlan(null)).toBeNull();
  });
});

describe('boardView', () => {
  it('phases as columns in order, the first not all done is NOW, counts of real tasks', () => {
    const b = boardView(plan(), ctx());
    expect(b.columns.map((c) => [c.label, c.when])).toEqual([
      ['Phase 1 · NOW · 1 of 2', 'now'],
      ['Phase 2 · Next · 0 of 5', 'next'],
    ]);
    expect(b.chip).toBe('Phase 1 of 2 · Storage · Task 1 of 2 done');
    expect(JSON.stringify(b)).not.toMatch(/%|percent/i);
    expect(JSON.stringify(b)).not.toMatch(/verified/i);
  });

  it('resolves an owner to the tab with its chip and shows its state as evidence; a name that is no tab says so', () => {
    const b = boardView({ ...plan(), tasks: [...plan().tasks, { id: '9', phase: '2', name: 'x', state: 'working', owner: 'researcher', after: [] }] }, ctx());
    const card = (id: string) => b.columns.flatMap((c) => c.cards).find((c) => c.id === id)!;
    expect(card('1.2').owner).toEqual({ text: 'S02', session: 11, chip: 2, now: 'Working' });
    expect(card('1.2').evidence).toEqual(['S02 Working']);
    expect(card('2.1').evidence).toEqual(['S03 Needs you']);
    expect(card('9').evidence).toEqual(['researcher: not a tab of this project']);
    expect(card('1.1').evidence).toEqual(['3 commits name it']);
    expect(card('1.1').unblocks).toEqual(['1.2']);
    expect(card('2.1').unblocks).toEqual(['2.4']);
    expect(card('2.5').word).toBe('unknown');
  });

  it('a task whose phase the plan does not list gets a column of its own, said so', () => {
    const b = boardView({ ...plan(), tasks: [{ id: 'x', phase: '7', name: 'Lost', state: 'done', after: [] }] }, ctx());
    expect(b.columns.at(-1)!.name).toBe('Phase 7 (not in the plan’s list)'.replace('’', "'"));
  });
});

describe('MC10: the stale mark', () => {
  const working = (): Plan => ({ ...plan(), tasks: [{ id: '1.2', phase: '1', name: 'Cache', state: 'working', owner: 'S02', after: [] }] });
  const card = (c: Ctx) => boardView(working(), c).columns[0].cards[0];

  it('is said at 10 minutes of an idle owner by the event clock, and not 1 ms before', () => {
    const states = new Map([[11, view('idle', 'Idle')]]);
    expect(card(ctx({ states, quiet: new Map([[11, 1_000_000 - STALE_MS + 1]]) })).stale).toBeUndefined();
    expect(card(ctx({ states, quiet: new Map([[11, 1_000_000 - STALE_MS]]) })).stale).toBe(`Working? · S02 idle since t${1_000_000 - STALE_MS}`);
  });

  it('an ended owner says ended; a working owner, or one never seen quiet, is no mark', () => {
    expect(card(ctx({ sessions: [tab(11, 2, false)], quiet: new Map([[11, 0]]) })).stale).toBe('Working? · S02 ended since t0');
    expect(card(ctx({ quiet: new Map([[11, 0]]) })).stale).toBeUndefined();
    expect(card(ctx({ states: new Map([[11, view('idle', 'Idle')]]) })).stale).toBeUndefined();
  });
});

describe('versions', () => {
  it('lists what changed between two plans, and which cards changed', () => {
    const a = plan();
    const b: Plan = { ...a, tasks: [...a.tasks.slice(1).map((t) => (t.id === '1.2' ? { ...t, state: 'done' as const } : t)), { id: '3.1', phase: '2', name: 'New', state: 'not_started', after: [] }] };
    expect(planChanges(a, b)).toEqual(['1.2 Working → Done', '3.1 added: New', '1.1 removed: Schema']);
    expect([...changedCards(a, b)]).toEqual(['1.2', '3.1']);
    expect(changedCards(null, b).size).toBe(0);
  });
});

// ---- M2.7 and M2.8 (the controller plan): richer evidence, Kaava's plans, the board at a version ----
describe('the evidence on a card (M2.7)', () => {
  const card = (over: Partial<Ctx>, id = '1.2') => boardView(plan(), ctx(over)).columns.flatMap((c) => c.cards).find((c) => c.id === id)!;
  const since = new Map([['1.2', 500]]);

  it('says "Reviewed in Kaava" only for an Approve after the task last changed, with no work since', () => {
    const reviewed = (mark: { reviewed_at?: number; unreviewed_since?: number } | undefined) => card({ since, mark: (id) => (id === 11 ? mark : undefined) }).evidence.includes('Reviewed in Kaava');
    expect(reviewed({ reviewed_at: 501 })).toBe(true);
    expect(reviewed({ reviewed_at: 500 })).toBe(false); // the boundary: at the change is not after it
    expect(reviewed({ reviewed_at: 499 })).toBe(false);
    expect(reviewed({ reviewed_at: 501, unreviewed_since: 502 })).toBe(false);
    expect(reviewed(undefined)).toBe(false);
    expect(card({ mark: () => ({ reviewed_at: 501 }) }).evidence).not.toContain('Reviewed in Kaava'); // no since: never claimed
    expect(card({ since, mark: () => ({ reviewed_at: 501 }) }, '1.1').evidence).not.toContain('Reviewed in Kaava'); // no owner tab
  });

  it("shows the owner's permission mode beside its state, never 'verified'", () => {
    expect(card({ mode: (id) => (id === 11 ? 'plan mode' : null) }).evidence[0]).toBe('S02 Working · plan mode');
    expect(card({ mode: () => null }).evidence[0]).toBe('S02 Working');
    expect(JSON.stringify(boardView(plan(), ctx({ mode: () => 'auto mode', asBuilt: true })))).not.toMatch(/verified/i);
  });

  it("says a Kaava plan's done task has its As built note, the only evidence it has", () => {
    expect(card({ asBuilt: true }, '1.1').evidence).toContain('As built note found');
    expect(card({ asBuilt: true }, '1.2').evidence).not.toContain('As built note found'); // working
    expect(card({}, '1.1').evidence).not.toContain('As built note found');
  });

  it('at a past version: no owner state now, no checks, no stale mark; the commits given', () => {
    const c = card({ past: true, checks: () => ['Tests 877 passed'], quiet: new Map([[11, 0]]), states: new Map([[11, view('idle', 'Idle')]]), commits: [] });
    expect(c.evidence).toEqual([]);
    expect(c.stale).toBeUndefined();
    expect(c.owner?.chip).toBe(2); // still named
  });
});
