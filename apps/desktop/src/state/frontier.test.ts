// The Graph view's model (state/frontier.ts) over the shared fixtures (cos_msgs.json's `plan_v2` and
// `cos`): five columns never merged, Ready only from the supervisor's frontier, a cycle never
// Ready, the graph's flags, the leads' lines (fresh, late at 2N, never late with nothing running),
// caps, the evidence and the stale marks (MC10), and the v2 fields checked (CS4).
import { describe, expect, it } from 'vitest';
import fixtures from '../../../../crates/kaava-ipc/fixtures/cos_msgs.json';
import { checkPlan, type Plan } from './buildmap';
import { checkCos } from './cosView';
import { checkFrontier, graphView, v2Tasks, type GraphCtx } from './frontier';
import { shapeFromGraph } from './teamShape';

const PLAN_MSG = fixtures.server.find((e) => e.name === 'plan_v2')!.json as unknown as { plan: Record<string, unknown>; frontier: unknown };
const COS = checkCos((fixtures.server.find((e) => e.name === 'cos')!.json as { cos: unknown }).cos)!;
const plan = checkPlan(PLAN_MSG.plan)!;
const fr = checkFrontier(PLAN_MSG.frontier)!;
const clock = (at: number): string => new Date(at).toISOString().slice(11, 16);
const ctx = (over: Partial<GraphCtx> = {}): GraphCtx => ({ cos: COS, goal: COS.goals[0], now: COS.at, clock, ...over });
const view = (p: Plan = plan, over: Partial<GraphCtx> = {}) => graphView(p, v2Tasks(p)!, fr, ctx(over));
type COS_LINE = (typeof COS.goals)[number]['reports'][number]['recent'][number];
const ids = (g: ReturnType<typeof view>) => Object.fromEntries(g.columns.map((c) => [c.id, c.cards.map((k) => k.id)]));

describe('the columns', () => {
  it('puts each ticket in exactly one of five columns, Ready only from the frontier', () => {
    const g = view();
    expect(g.columns.map((c) => c.name)).toEqual(['Ready', 'Running', 'Blocked', 'In review', 'Merged']);
    expect(ids(g)).toEqual({ ready: ['T03'], running: ['T02'], blocked: ['T04', 'T05', 'T06'], review: [], merged: ['T01'] });
    const blocked = g.columns[2].cards;
    expect(blocked.map((c) => c.sub)).toEqual(['← T02, T09', '← T06', '← T05']);
    expect(g.columns[4].cards[0].sub).toBe('a1b2c3d');
  });

  it('never makes a ticket Ready the frontier does not name, whatever its after says (a cycle, an unknown state)', () => {
    const noReady = graphView(plan, v2Tasks(plan)!, { ...fr, ready: [] }, ctx());
    expect(noReady.columns[0].cards).toEqual([]);
    const odd = checkPlan({ ...PLAN_MSG.plan, tasks: [{ id: 'X1', phase: 'S1', name: 'Odd', state: 'unknown' }] })!;
    const g = graphView(odd, v2Tasks(odd)!, { ...fr, ready: ['X1'] }, ctx());
    expect(ids(g).blocked).toEqual(['X1']);
    expect(g.columns[2].cards[0].sub).toBe('state unknown');
  });

  it('shows in review and failed (in Running, with its red mark)', () => {
    const p = checkPlan({ ...PLAN_MSG.plan, tasks: [{ id: 'A', phase: 'S1', name: 'a', state: 'in_review' }, { id: 'B', phase: 'S1', name: 'b', state: 'failed', tries: 2 }] })!;
    const g = view(p);
    expect(ids(g)).toMatchObject({ review: ['A'], running: ['B'] });
    expect(g.columns[1].cards[0]).toMatchObject({ failed: true, glyph: 'failed', meta: 'tries 2' });
  });

  // The E2E run (2026-11-28): a ticket whose newest report line says blocked (running 0) showed in
  // Running because the plan still said working.
  it("puts a ticket whose lead's newest line about it says blocked in Blocked, never Running", () => {
    const p = checkPlan({ ...PLAN_MSG.plan, tasks: [{ id: 'B1', phase: 'S1', name: 'b', state: 'working', owner: 'kaava-lead' }, { id: 'B2', phase: 'S1', name: 'c', state: 'working' }] })!;
    const line = (ticket: string, kind: string, at: number) => ({ kind, ticket, at, decisions: [], spawned: [], ack: false, mismatch: false }) as COS_LINE;
    const lead = { lead: 'kaava-lead', state: 'fresh' as const, running: 0, final_seen: false, bad_lines: 0, last_at: 3, recent: [line('B1', 'started', 1), line('B2', 'blocked', 2), line('B1', 'blocked', 3)] };
    const g = view(p, { goal: { ...COS.goals[0], reports: [lead] } });
    expect(ids(g)).toMatchObject({ running: [], blocked: ['B1', 'B2'] });
    expect(g.columns[2].cards[0]).toMatchObject({ sub: "blocked · kaava-lead's report", stale: 'Blocked? · the report says blocked, the plan says working' });
    // A later line about it (it started again) puts it back in Running.
    const again = { ...lead, recent: [...lead.recent, line('B1', 'retry', 4)] };
    expect(ids(view(p, { goal: { ...COS.goals[0], reports: [again] } })).running).toEqual(['B1']);
  });

  it("warns that the scouts haven't run when tickets started with no pack section, and only then", () => {
    expect(view().noScouts).toBeNull(); // the fixture's pack has 3 sections
    const bare = { ...COS, pack: [] };
    expect(view(plan, { cos: bare }).noScouts).toBe("Scouts haven't run yet: 2 tickets started with the context pack at 0/6.");
    const fresh = checkPlan({ ...PLAN_MSG.plan, tasks: [{ id: 'A', phase: 'S1', name: 'a', state: 'not_started' }] })!;
    expect(view(fresh, { cos: bare }).noScouts).toBeNull();
    expect(view(plan, { cos: null }).noScouts).toBeNull();
  });

  it("flags the graph's problems, and never fixes them", () => {
    const g = view();
    expect(g.check).toBe('Graph: 6 tickets, 2 areas, widest ready frontier 2; 1 cycle');
    expect(g.flags).toEqual(['Cycle: T05 → T06 → T05 (never Ready)', 'T04 is after T09, which is no ticket of the plan', 'T03 is used twice', "T05's ticket file is missing", 'T04 is size L: to be split']);
  });
});

// E2E run 2 (2026-11-28): the Build Map said "widest ready frontier 1" while the sheet said 2 and
// Ready showed 2 (two areas, one ready ticket each: the supervisor's per-area widths, maxed).
describe('E2E run 2: one widest frontier', () => {
  it("says the sheet's number: the phase's open graph, whatever the areas", () => {
    const shape = shapeFromGraph({ plan: PLAN_MSG.plan, slug: 'g', root: 'docs/cos', live: 0, cap: 8, leeway: 'ask' })!;
    expect(view().check).toContain(`widest ready frontier ${shape.widest}`);
    const two = checkPlan({ ...PLAN_MSG.plan, tasks: [
      { id: 'A1', phase: 'S1', name: 'a', state: 'not_started', after: [], area: 'api' },
      { id: 'B1', phase: 'S1', name: 'b', state: 'not_started', after: [], area: 'ui' },
      { id: 'C1', phase: 'S1', name: 'c', state: 'not_started', after: ['A1', 'B1'], area: 'ui' },
    ] })!;
    const areas = { ...fr, ready: ['A1', 'B1'], blocked: [{ task: 'C1', waits: ['A1', 'B1'] }], cycles: [], areas: [{ area: 'api', tasks: 1, widest: 1 }, { area: 'ui', tasks: 2, widest: 1 }] };
    const g = graphView(two, v2Tasks(two)!, areas, ctx());
    expect(g.ready).toEqual(['A1', 'B1']);
    expect(g.check).toContain('widest ready frontier 2');
    expect(shapeFromGraph({ plan: { ...PLAN_MSG.plan, tasks: two.tasks }, slug: 'g', root: 'docs/cos', live: 0, cap: 8, leeway: 'ask' })!.widest).toBe(2);
  });
});

describe('the leads', () => {
  it("say each lead's report state, from its file", () => {
    const g = view();
    expect(g.leads.map((l) => [l.lead, l.state, l.ask])).toEqual([
      ['kaava-supervisor-lead', 'fresh', false],
      ['kaava-desktop-lead', 'late', true],
      ['kaava-lead', 'ended_no_final', true],
      ['kaava-docs-lead', 'none', true],
    ]);
    expect(g.leads[0].words).toBe(`2 running · last report ${clock(1795700131000)} · Opus 1`);
    expect(g.leads[1].words).toBe(`report late (no line since ${clock(1795697860000)})`);
    expect(g.scouts).toBe('Scouts: pack 3/6 sections, 1 stale');
  });

  it('goes late at twice the heartbeat by the event clock, and only while work runs', () => {
    const at = 1795700131000 + 20 * 60_000;
    expect(view(plan, { now: at - 1 }).leads[0].state).toBe('fresh');
    expect(view(plan, { now: at }).leads[0].state).toBe('late');
    // Nothing running: its line says 0, no ticket of its is working, its tab is not Working.
    const idle = { ...COS.goals[0], reports: [{ ...COS.goals[0].reports[0], running: 0 }] };
    const quiet = checkPlan({ ...PLAN_MSG.plan, tasks: (PLAN_MSG.plan.tasks as Record<string, unknown>[]).map((t) => ({ ...t, state: t.state === 'working' ? 'in_review' : t.state })) })!;
    expect(view(quiet, { now: at + 1e9, goal: idle }).leads[0].state).toBe('fresh');
    expect(view(quiet, { now: at, goal: idle, tabWorking: () => true }).leads[0].state).toBe('late');
  });

  it("shows a lead past the team's cap in amber words", () => {
    expect(view(plan, { caps: { total: 12, parallel: 1 } }).leads[0].cap).toBe('2 running · cap 1');
    expect(view(plan, { caps: { total: 4, parallel: 4 } }).leads[0].cap).toBe('5 out · cap 4');
    expect(view(plan, { caps: { total: 12, parallel: 4 } }).leads[0].cap).toBeUndefined();
  });
});

describe('the evidence and the stale marks', () => {
  it("shows the lead's last report, the merge check and the pack beside each ticket", () => {
    const g = view();
    const t02 = g.columns[1].cards[0];
    expect(t02.evidence).toEqual([`kaava-supervisor-lead: done ${clock(1795700131000)}`, 'worktree-agent-a2: 2 commits not in cos/offline-reading']);
    expect(t02.meta).toBe(`opus·medium · tries 1 · report ${clock(1795700131000)}`);
    expect(t02.scout.words).toBe('stale · 2 cited files changed since a1b2c3d');
    // The report says done, the plan says working: shown, never decided.
    expect(t02.stale).toBe('Done? · the report says done, the plan says working');
    expect(g.columns[4].cards[0].evidence).toEqual(['merged, confirmed']);
  });

  it("marks a merged ticket whose branch isn't in the integration branch, and a working one whose lead is late", () => {
    const cos = { ...COS, merges: [{ task: 'T01', branch: 'b1', integration: 'cos/offline-reading', ahead: 2 }] };
    expect(view(plan, { cos }).columns[4].cards[0].stale).toBe("Merged? · T01's branch has 2 commits not in cos/offline-reading");
    const late = checkPlan({ ...PLAN_MSG.plan, tasks: [{ id: 'T09', phase: 'S1', name: 'x', state: 'working', owner: 'kaava-desktop-lead' }] })!;
    expect(view(late).columns[1].cards[0].stale).toBe('Working? · report late');
  });
});

describe('the v2 fields (CS4)', () => {
  it('refuses a task whose v2 field is of the wrong kind, and a frontier that is not one', () => {
    expect(v2Tasks(checkPlan({ ...PLAN_MSG.plan, tasks: [{ id: 'A', phase: 'S1', name: 'a', state: 'done', tries: '1' }] })!)).toBeNull();
    expect(v2Tasks(checkPlan({ ...PLAN_MSG.plan, tasks: [{ id: 'A', phase: 'S1', name: 'a', state: 'done', context: [1] }] })!)).toBeNull();
    expect(checkFrontier(undefined)).toBeNull();
    expect(checkFrontier({ ready: 'T01' })).toBeNull();
    expect(checkFrontier({ blocked: [{ task: 'A' }] })).toBeNull();
    expect(checkFrontier({})).toEqual({ ready: [], blocked: [], cycles: [], dangling: [], duplicates: [], areas: [], large: [], cancelled: [], waits_on_cancelled: [] });
  });
});
