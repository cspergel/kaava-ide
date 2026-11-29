// The Graph view's model after change requests (docs/plans/2026-11-29-change-requests-and-
// mockups.md, §2.4, §3.1; CM4), over the contract's fixture (cos_change_msgs.json's `plan_changes`):
// a reopened ticket in Ready or Blocked, never Merged, its old merge as evidence; a cancelled one in
// the Cancelled row only, never Ready even when a frontier says so; "waits on cancelled"; "built on
// … before C1"; a design pass's screens; a change no entry names flagged; the phase's counts.
import { describe, expect, it } from 'vitest';
import fixtures from '../../../../crates/kaava-ipc/fixtures/cos_change_msgs.json';
import { boardView, checkPlan, type Ctx } from './buildmap';
import { checkFrontier, graphView, v2Tasks, type GraphCtx } from './frontier';

const MSG = fixtures.server.find((e) => e.name === 'plan_changes')!.json as unknown as { plan: Record<string, unknown>; frontier: unknown };
const plan = checkPlan(MSG.plan)!;
const fr = checkFrontier(MSG.frontier)!;
const ctx: GraphCtx = { cos: null, now: 0, clock: () => '14:02', changes: ['C1', 'C2'] };
const view = (p = plan, f = fr) => graphView(p, v2Tasks(p)!, f, ctx);
const ids = (g: ReturnType<typeof view>) => Object.fromEntries(g.columns.map((c) => [c.id, c.cards.map((k) => k.id)]));
const card = (g: ReturnType<typeof view>, id: string) => g.columns.flatMap((c) => c.cards).find((c) => c.id === id)!;

describe('a plan after change requests', () => {
  it('is read whole now that the Build Map names `reopened` and `cancelled`', () => {
    expect(plan).not.toBeNull();
    expect(fr.cancelled).toEqual(['T04', 'T07']);
    expect(fr.waits_on_cancelled).toEqual([{ id: 'T08', on: 'T07' }]);
  });

  it('puts reopened tickets in Ready or Blocked, cancelled ones in no column', () => {
    const g = view();
    expect(ids(g)).toEqual({ ready: ['T05', 'T09', 'T10'], running: [], blocked: ['T06', 'T08', 'T11', 'T12'], review: [], merged: ['T01'] });
    expect(g.cancelled).toEqual([
      { id: 'T04', name: 'Theme store', why: 're-split (C1)' },
      { id: 'T07', name: 'Font picker', why: 'font picker dropped (C1)' },
    ]);
  });

  it('marks them: reopened with its change, its old merge as evidence; waits on cancelled; a design pass', () => {
    const g = view();
    expect(card(g, 'T05').marks).toEqual(['↺ reopened · C1']);
    expect(card(g, 'T05').evidence).toContain('merged a1b2c3d before C1');
    expect(card(g, 'T06').marks).toEqual(['↺ reopened · C1']);
    expect(card(g, 'T08').marks).toEqual(['waits on cancelled T07']);
    expect(card(g, 'T12').marks).toEqual(['look · themes']);
    expect(card(g, 'T09').marks).toEqual([]);
  });

  it('never makes a cancelled ticket Ready, even when a frontier lists it; nor one after it', () => {
    const g = view(plan, { ...fr, ready: [...fr.ready, 'T07', 'T08'] });
    expect(g.columns.flatMap((c) => c.cards).map((c) => c.id)).not.toContain('T07');
    expect(ids(g).ready).not.toContain('T08');
    expect(g.ready).toEqual(['T05', 'T09', 'T10']);
    // A frontier that doesn't list it (a supervisor from before CM-A1) and calls it ready: still never Ready.
    const old = view(plan, { ...fr, cancelled: [], waits_on_cancelled: [], ready: [...fr.ready, 'T07'] });
    expect(old.columns.flatMap((c) => c.cards).map((c) => c.id)).not.toContain('T07');
    expect(old.cancelled.map((t) => t.id)).toEqual(['T04', 'T07']);
    expect(card(old, 'T08').marks).toEqual(['waits on cancelled T07']);
  });

  it('never makes a reopened ticket Merged, whatever its old merge commit', () => {
    expect(ids(view()).merged).not.toContain('T05');
  });

  it('keeps a done ticket built on a since-reopened one where it is, with "built on … before C1"', () => {
    const p = checkPlan({ ...MSG.plan, tasks: [...(MSG.plan.tasks as object[]), { id: 'T13', phase: 'S1', name: 'Theme docs', state: 'done', after: ['T05'] }] })!;
    const g = view(p);
    expect(ids(g).merged).toEqual(['T01', 'T13']);
    expect(card(g, 'T13').marks).toEqual(['built on T05 before C1']);
  });

  it("flags a ticket's change that the plan's changes don't list (shown, never fixed)", () => {
    expect(view().flags).toContain("T09 names change C9, which the plan's changes don't list");
  });

  it('counts a cancelled ticket in neither the phase done nor its total', () => {
    const b = boardView(plan, { sessions: [], states: new Map(), quiet: new Map(), commits: [], now: 0, clock: () => '' } as Ctx);
    expect(b.columns[0].label).toBe('Phase S1 · NOW · 1 of 8 · 2 cancelled');
    expect(b.columns[0].total).toBe(8);
  });
});
