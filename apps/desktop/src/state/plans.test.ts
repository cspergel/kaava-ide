// The Build Map's state in the main bundle (the controller plan, M1.6): the projects watched while
// the supervisor offers FEATURE_PLAN, a plan of a project let go dropped, and the event clock: it
// moves on a plan message, a session's state turning and the map opening, and nothing else (no
// timer, open or closed).
import { signal } from '@preact/signals';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { createPlans } from './plans';
import type { ProjectInfo } from './projects';
import type { SessionView } from './status';

afterEach(() => vi.useRealTimers());

const proj = (name: string, folder: string | null = `C:\\Work\\${name}`): ProjectInfo => ({ key: folder ? folder.toLowerCase() : '', folder, name });
const v = (state: SessionView['state']): SessionView => ({ session: 1, project: '', state, word: state, glyph: 'ring', label: '', activity: false, pulse: false });

function setup() {
  let t = 1000;
  const states = signal<ReadonlyMap<number, SessionView>>(new Map());
  const p = createPlans({ states, clock: () => t });
  const send = vi.fn();
  return { p, send, states, at: (n: number) => (t = n) };
}

describe('the plans watched', () => {
  it('watches each shown project with a folder once the supervisor offers plans, and lets go of one no longer shown', () => {
    const { p, send } = setup();
    p.sync([proj('App'), proj('Other'), proj('None', null)]);
    expect(send).not.toHaveBeenCalled();
    p.connect(send, ['compose']);
    expect(send).not.toHaveBeenCalled(); // no FEATURE_PLAN: nothing asked
    p.connect(send, ['plan']);
    expect(send.mock.calls).toEqual([[{ type: 'watch_plan', path: 'C:\\Work\\App' }], [{ type: 'watch_plan', path: 'C:\\Work\\Other' }]]);
    send.mockClear();
    p.sync([proj('App')]);
    expect(send.mock.calls).toEqual([[{ type: 'unwatch_plan', path: 'C:\\Work\\Other' }]]);
    p.take({ type: 'plan', path: 'C:\\Work\\Other', versions: [] });
    expect(p.byProject.value.size).toBe(0);
    p.take({ type: 'plan', path: 'c:\\work\\app', versions: [] });
    expect([...p.byProject.value.keys()]).toEqual(['c:\\work\\app']);
    p.askVersion('c:\\work\\app', 5);
    p.askVersion('c:\\work\\app', 5);
    expect(send.mock.calls.slice(1)).toEqual([[{ type: 'plan_version', path: 'C:\\Work\\App', at: 5 }]]);
  });

  // The E2E run (2026-11-28): the lead wrote its plan in its own worktree; the Build Map read the main checkout's.
  it("reads a project's plan in its lead's worktree while told so, under the project's key, and back again", () => {
    const { p, send } = setup();
    const wt = 'C:\\Work\\App\\.claude\\worktrees\\kaava-s01-cos-g';
    p.sync([proj('App')]);
    p.connect(send, ['plan']);
    send.mockClear();
    p.redirect('c:\\work\\app', wt);
    p.redirect('c:\\work\\app', wt); // told again: nothing more
    expect(send.mock.calls).toEqual([[{ type: 'unwatch_plan', path: 'C:\\Work\\App' }], [{ type: 'watch_plan', path: wt }]]);
    p.take({ type: 'plan', path: wt, versions: [] });
    expect([...p.byProject.value.keys()]).toEqual(['c:\\work\\app']);
    send.mockClear();
    p.redirect('c:\\work\\app', null);
    expect(send.mock.calls).toEqual([[{ type: 'unwatch_plan', path: wt }], [{ type: 'watch_plan', path: 'C:\\Work\\App' }]]);
  });

  // E2E run 4: the plan header said "No plan" for 30 s after a Resume, until the lead's worktree was read again.
  it("keeps the last plan, re-reading, while a resumed lead's folder is said again; the next plan then decides", () => {
    const { p, send } = setup();
    const wt = 'C:\\Work\\App\\.claude\\worktrees\\kaava-s02-cos-g';
    const plan = { type: 'plan' as const, path: wt, versions: [], plan: { name: 'P' } };
    p.sync([proj('App')]);
    p.connect(send, ['plan']);
    p.redirect('c:\\work\\app', wt);
    p.take(plan);
    p.hold('c:\\work\\app');
    p.take({ type: 'plan', path: wt, versions: [] }); // a "no plan" read while it is re-read
    expect(p.byProject.value.get('c:\\work\\app')).toMatchObject({ plan: { name: 'P' }, rereading: true });
    p.redirect('c:\\work\\app', wt); // where it reads, said again
    p.take(plan);
    expect(p.byProject.value.get('c:\\work\\app')?.rereading).toBeUndefined();
    // Held, said again, and truly no plan there: "No plan".
    p.hold('c:\\work\\app');
    p.redirect('c:\\work\\app', wt);
    p.take({ type: 'plan', path: wt, versions: [] });
    expect(p.byProject.value.get('c:\\work\\app')?.plan).toBeUndefined();
  });

  it('a closed link forgets the watches; the next welcome watches again', () => {
    const { p, send } = setup();
    p.sync([proj('App')]);
    p.connect(send, ['plan']);
    p.connect(null, []);
    expect(p.on.value).toBe(false);
    send.mockClear();
    p.connect(send, ['plan']);
    expect(send.mock.calls).toEqual([[{ type: 'watch_plan', path: 'C:\\Work\\App' }]]);
  });
});

describe('the event clock', () => {
  it('moves on a plan, a state turning and an open; not on a state that stays; and arms no timer', () => {
    vi.useFakeTimers();
    const { p, send, states, at } = setup();
    p.sync([proj('App')]);
    p.connect(send, ['plan']);
    at(2000);
    states.value = new Map([[1, v('working')]]);
    expect(p.now.value).toBe(2000);
    expect(p.quiet.value.has(1)).toBe(false);
    at(3000);
    states.value = new Map([[1, v('idle')]]);
    expect([p.now.value, p.quiet.value.get(1)]).toEqual([3000, 3000]);
    at(4000);
    states.value = new Map([[1, v('idle')]]); // a new map, the same state
    expect(p.now.value).toBe(3000);
    at(5000);
    p.take({ type: 'plan', path: 'C:\\Work\\App', versions: [] });
    expect(p.now.value).toBe(5000);
    at(6000);
    p.openMap('c:\\work\\app');
    expect(p.now.value).toBe(6000);
    expect(vi.getTimerCount()).toBe(0);
  });
});

// ---- M2 (the controller plan, M2.6-M2.8): the history, a task's files, the versions kept, the source ----
describe('the M2 asks', () => {
  const app = 'c:\\work\\app';
  function on() {
    const { p, send } = setup();
    p.sync([proj('App')]);
    p.connect(send, ['plan', 'plan_history', 'plan_files', 'plan_source']);
    send.mockClear();
    return { p, send, of: (type: string) => send.mock.calls.map(([m]) => m).filter((m) => m.type === type) };
  }

  it('asks for a history once per newest version, and a task\'s files once per count of its commits', () => {
    const { p, of } = on();
    p.askHistory(app, 5);
    p.askHistory(app, 5);
    expect(of('plan_history')).toHaveLength(1);
    p.askHistory(app, 6);
    expect(of('plan_history')).toHaveLength(2);
    p.askFiles(app, '1.2', 1);
    p.askFiles(app, '1.2', 1);
    p.askFiles(app, '1.2', 2);
    expect(of('plan_task_files')).toHaveLength(2);
    p.askHistory('c:\\not\\watched', 1);
    expect(of('plan_history')).toHaveLength(2);
  });

  it('keeps the answers by project and task, and drops those of a project let go', () => {
    const { p } = on();
    p.take({ type: 'plan_history', path: 'C:\\Work\\App', versions: [] });
    p.take({ type: 'plan_task_files', path: 'C:\\Work\\App', task: '1.2', files: [], commits: 0 });
    p.take({ type: 'plan_history', path: 'C:\\Work\\Other', versions: [] });
    expect([...p.histories.value.keys()]).toEqual([app]);
    expect([...p.files.value.keys()]).toEqual([`${app}@1.2`]);
  });

  it('keeps 40 versions at most; one let go is asked for again; a git one is its own', () => {
    const { p, of } = on();
    p.askVersion(app, 0);
    for (let i = 0; i < 41; i++) p.take({ type: 'plan_version', path: 'C:\\Work\\App', at: i, plan: {} });
    expect(p.versions.value.size).toBe(40);
    expect(p.versions.value.has(`${app}@0`)).toBe(false);
    p.askVersion(app, 0); // let go: asked again
    p.askVersion(app, 0, 'a'.repeat(40));
    p.askVersion(app, 0, 'a'.repeat(40));
    expect(of('plan_version')).toEqual([{ type: 'plan_version', path: 'C:\\Work\\App', at: 0 }, { type: 'plan_version', path: 'C:\\Work\\App', at: 0 }, { type: 'plan_version', path: 'C:\\Work\\App', at: 0, rev: 'a'.repeat(40) }]);
    p.take({ type: 'plan_version', path: 'C:\\Work\\App', at: 0, rev: 'a'.repeat(40) });
    expect(p.versions.value.get(`${app}@0#${'a'.repeat(40)}`)).toBeNull();
  });

  it("sends the source, and forgets the other source's history so it is asked for again", () => {
    const { p, of } = on();
    p.askHistory(app, 1);
    p.take({ type: 'plan_history', path: 'C:\\Work\\App', versions: [] });
    p.setSource(app, 'kaava_plans');
    expect(of('set_plan_source')).toEqual([{ type: 'set_plan_source', path: 'C:\\Work\\App', source: 'kaava_plans' }]);
    expect(p.histories.value.size).toBe(0);
    p.askHistory(app, 1);
    expect(of('plan_history')).toHaveLength(2);
  });

  it('a new connection forgets what was asked and answered', () => {
    const { p, send, of } = on();
    p.askHistory(app, 1);
    p.take({ type: 'plan_history', path: 'C:\\Work\\App', versions: [] });
    p.connect(send, ['plan', 'plan_history']);
    expect(p.histories.value.size).toBe(0);
    expect(p.features.value).toEqual(['plan', 'plan_history']);
    p.askHistory(app, 1);
    expect(of('plan_history')).toHaveLength(2);
  });
});
