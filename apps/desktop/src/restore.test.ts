import { describe, expect, it } from 'vitest';
import type { Program, SessionInfo, TabRecord } from './protocol';
import { planRestore, type SavedTabs } from './restore';

const s = (id: number, alive = true): SessionInfo => ({ session_id: id, title: `S0${id} · Shell`, program: 'shell', alive, exit_code: alive ? null : 0 });

/** The key of session `id` in these tests. */
const key = (id: number): string => `00000000-0000-4000-8000-${String(id).padStart(12, '0')}`;
/** A session with its key; `restored`: kept from an earlier run (ended, no process). */
const k = (id: number, program: Program = 'shell', restored = false, cwd = `C:\\p${id}`): SessionInfo => ({
  session_id: id, title: `S0${id}`, program, alive: !restored, exit_code: null, cwd, key: key(id), ...(restored ? { restored: { screen: 'none', lost: true } } : {}),
});
const tab = (id: number, position: number): TabRecord => ({ position, session_key: key(id) });
const saved = (mode: SavedTabs['mode'], ...tabs: TabRecord[]): SavedTabs => ({ mode, tabs });

describe('planRestore: what a `sessions` reply after a welcome does to the tabs', () => {
  it('first start with no sessions: spawns Claude', () => {
    expect(planRestore({ first: true, tabIds: [], sessions: [], pending: [] })).toEqual({ create: [], attach: [], orphan: [], spawn: ['claude'] });
  });

  it("first start: a tab for each of the supervisor's sessions, all attached, in its order", () => {
    expect(planRestore({ first: true, tabIds: [], sessions: [s(2), s(1, false)], pending: [] })).toEqual({
      create: [s(2), s(1, false)],
      attach: [2, 1],
      orphan: [],
      spawn: [],
    });
  });

  it('a reconnect reattaches the existing tabs and adds tabs for sessions started meanwhile', () => {
    expect(planRestore({ first: false, tabIds: [1, 2], sessions: [s(1), s(2), s(5)], pending: [] })).toEqual({
      create: [s(5)],
      attach: [1, 2, 5],
      orphan: [],
      spawn: [],
    });
  });

  it('a tab whose session is no longer listed is orphaned: shown as ended, never attached', () => {
    expect(planRestore({ first: false, tabIds: [1, 2], sessions: [s(2)], pending: [] })).toEqual({ create: [], attach: [2], orphan: [1], spawn: [] });
  });

  it('a reconnect with no sessions spawns nothing by itself', () => {
    expect(planRestore({ first: false, tabIds: [], sessions: [], pending: [] }).spawn).toEqual([]);
  });

  it('spawns what the user asked for while there was no supervisor, instead of the default Claude', () => {
    expect(planRestore({ first: true, tabIds: [], sessions: [], pending: ['shell'] }).spawn).toEqual(['shell']);
    expect(planRestore({ first: false, tabIds: [], sessions: [s(1)], pending: ['claude', 'shell'] }).spawn).toEqual(['claude', 'shell']);
  });

  it('without saved state, removes nothing and starts no fresh shell', () => {
    const plan = planRestore({ first: true, tabIds: [], sessions: [s(2), s(1, false)], pending: [] });
    expect([plan.drop ?? [], plan.fresh ?? []]).toEqual([[], []]);
  });
});

describe('planRestore with the tabs a supervisor kept (Phase 1, Task 6)', () => {
  it('Tabs: 3 saved tabs come back in their saved order, no Claude is spawned', () => {
    const sessions = [k(1, 'claude', true), k(2, 'shell', true), k(3, 'claude', true)];
    const plan = planRestore({ first: true, tabIds: [], sessions, pending: [], saved: saved('tabs', tab(3, 0), tab(1, 2), tab(2, 1)) });
    expect(plan.create.map((x) => x.session_id)).toEqual([3, 2, 1]);
    expect(plan.spawn).toEqual([]);
    expect(plan.drop).toEqual([]);
  });

  it("a restored shell's tab gets a fresh shell in its saved folder; a restored Claude tab comes back ended", () => {
    const sessions = [k(1, 'claude', true), k(2, 'shell', true, 'C:\\work')];
    const plan = planRestore({ first: true, tabIds: [], sessions, pending: [], saved: saved('tabs_and_screens', tab(1, 0), tab(2, 1)) });
    expect(plan.fresh).toEqual([{ replaces: 2, cwd: 'C:\\work' }]);
    expect(plan.create.map((x) => x.session_id)).toEqual([1, 2]);
  });

  // A non-Claude agent's tab (FEATURE_AGENTS, AP14) is a shell on the wire with `agent` set: it comes
  // back ended, as a Claude tab does (its Resume is its adapter's, on the user's click), and is never
  // continued as a shell: a `reopen` of it would put PowerShell where Codex was.
  it("a restored Codex tab comes back ended, never as a fresh shell; a plain shell beside it is continued", () => {
    const codex: SessionInfo = { ...k(3, 'shell', true, 'C:\\codex'), agent: 'codex' };
    const other: SessionInfo = { ...k(4, 'shell', true), agent: 'some-other-agent' };
    const sessions = [codex, k(2, 'shell', true, 'C:\\work'), other];
    for (const mode of ['tabs', 'tabs_and_screens'] as const) {
      const plan = planRestore({ first: true, tabIds: [], sessions, pending: [], saved: saved(mode, tab(3, 0), tab(2, 1), tab(4, 2)) });
      expect(plan.fresh, mode).toEqual([{ replaces: 2, cwd: 'C:\\work' }]);
      expect(plan.create.map((x) => [x.session_id, x.alive, x.agent]), mode).toEqual([[3, false, 'codex'], [2, false, undefined], [4, false, 'some-other-agent']]);
      expect([plan.spawn, plan.drop], mode).toEqual([[], []]);
      expect(plan.attach, 'shown ended: attached, as a Claude tab is').toEqual([3, 2, 4]);
    }
  });

  it('Nothing: spawns one Claude as today, and removes what was kept', () => {
    const sessions = [k(1, 'claude', true), k(2, 'shell', true)];
    const plan = planRestore({ first: true, tabIds: [], sessions, pending: [], saved: saved('nothing', tab(1, 0), tab(2, 1)) });
    expect(plan).toEqual({ create: [], attach: [], orphan: [], spawn: ['claude'], drop: [1, 2], fresh: [] });
  });

  it('a saved tab whose session the supervisor no longer lists is dropped; a kept session no tab names is removed', () => {
    const sessions = [k(1, 'shell', true), k(4, 'claude', true)];
    const plan = planRestore({ first: true, tabIds: [], sessions, pending: [], saved: saved('tabs', tab(9, 0), tab(1, 1)) });
    expect(plan.create.map((x) => x.session_id)).toEqual([1]);
    expect(plan.drop).toEqual([4]);
    expect(plan.attach).toEqual([1]);
  });

  it('sessions still running (the window closed, the supervisor not) keep their saved order, then any started since', () => {
    const sessions = [k(1), k(2), k(5)];
    const plan = planRestore({ first: true, tabIds: [], sessions, pending: [], saved: saved('tabs', tab(2, 0), tab(1, 1)) });
    expect(plan.create.map((x) => x.session_id)).toEqual([2, 1, 5]);
    expect([plan.fresh, plan.drop, plan.spawn]).toEqual([[], [], []]);
  });

  it('saved tabs that all name nothing leave the start as a fresh one: one Claude', () => {
    const plan = planRestore({ first: true, tabIds: [], sessions: [], pending: [], saved: saved('tabs', tab(9, 0)) });
    expect(plan.spawn).toEqual(['claude']);
  });
});

// Project binders (the binders plan, PB8): a reopen is Phase 1's restore for one binder's tabs
// alone (binders/Binders.ts): no tab of another binder is touched, and no Claude starts.
describe('planRestore scoped to one reopened binder', () => {
  it('brings its tabs back in their order, its Claude tab ended, a shell continued; nothing spawned, no other tab orphaned', () => {
    const plan = planRestore({ first: false, tabIds: [], sessions: [k(8, 'claude', true), k(7, 'shell', true)], pending: [], saved: saved('tabs_and_screens', tab(7, 0), tab(8, 1)) });
    expect(plan.create.map((x) => [x.session_id, x.alive])).toEqual([[7, false], [8, false]]);
    expect(plan.spawn, 'no Claude started').toEqual([]);
    expect(plan.orphan).toEqual([]);
    expect(plan.fresh).toEqual([{ replaces: 7, cwd: 'C:\\p7' }]);
  });

  it("a reopened binder's Codex tab comes back ended too, never continued as a shell", () => {
    const plan = planRestore({ first: false, tabIds: [], sessions: [{ ...k(9, 'shell', true), agent: 'codex' }], pending: [], saved: saved('tabs', tab(9, 0)) });
    expect(plan.create.map((x) => [x.session_id, x.alive])).toEqual([[9, false]]);
    expect([plan.fresh, plan.spawn]).toEqual([[], []]);
  });

  it('with Nothing as the restore mode, its kept sessions are removed and nothing is spawned either', () => {
    const plan = planRestore({ first: false, tabIds: [], sessions: [k(8, 'claude', true)], pending: [], saved: saved('nothing', tab(8, 0)) });
    expect([plan.create, plan.spawn, plan.drop]).toEqual([[], [], [8]]);
  });
});
