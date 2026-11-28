// @vitest-environment jsdom
// Mission Control (the controller plan, M1.7): the sidebar's destination row (only while the
// supervisor reads plans), every project with a plan with its chip, its attention and its tabs,
// Needs you first; a click opens that project's Build Map; Esc gives the keyboard back.
import { afterEach, describe, expect, it, vi } from 'vitest';
import fixtures from '../../../../crates/kaava-ipc/fixtures/plan_msgs.json';
import runFixtures from '../../../../crates/kaava-ipc/fixtures/playbooks_msgs.json';
import { connectRuns, runsLink, type RunView } from '../runs';
import '../state/composeLogic';
import { take } from '../state/runs';
import { byRole } from '../testing/render';
import type { PlanMsg } from '../plan';
import { mount } from '../testing/render';
import { waiting, working, world, type World } from '../testing/status-world';
import { Overlays } from './mount';
import { Sidebar } from './Sidebar';

let unmounts: (() => void)[] = [];
afterEach(() => {
  for (const u of unmounts) u();
  unmounts = [];
  connectRuns(null, []);
});

const FULL = fixtures.server.find((e) => e.name === 'plan_full')!.json as unknown as PlanMsg;

function setup(on = true): { w: World; root: HTMLElement } {
  const w = world({ Alpha: [1], Beta: [2, 3], Gamma: [4] });
  w.store.plans.connect(vi.fn(), on ? ['plan'] : []);
  w.store.plans.sync(w.store.projects.value);
  const m = mount(
    <>
      <Sidebar store={w.store} actions={w.actions} />
      <Overlays store={w.store} actions={w.actions} />
    </>,
  );
  unmounts.push(m.unmount);
  return { w, root: m.root };
}

const give = (w: World, name: string, msg: PlanMsg): void => w.store.plans.take({ ...msg, path: `C:\\Work\\${name}` });
const sheet = (root: HTMLElement): HTMLElement | null => root.querySelector<HTMLElement>('section.bm-sheet');
const loaded = async (root: HTMLElement): Promise<HTMLElement> => vi.waitFor(() => sheet(root) ?? Promise.reject(new Error('no sheet yet')), { timeout: 5000, interval: 5 });

describe('Mission Control', () => {
  it('has no destination row while the supervisor reads no plans', () => {
    const { root } = setup(false);
    expect(root.querySelector('[data-mission]')).toBeNull();
  });

  it('lists the projects with a plan, Needs you first, each with its chip, attention and tabs; a click opens its Build Map', async () => {
    const { w, root } = setup();
    give(w, 'Alpha', FULL);
    give(w, 'Beta', FULL);
    give(w, 'Gamma', fixtures.server.find((e) => e.name === 'plan_none')!.json as unknown as PlanMsg);
    w.feed(waiting(3));
    root.querySelector<HTMLButtonElement>('[data-mission]')!.click();
    const s = await loaded(root);
    expect(s.getAttribute('aria-label')).toBe('Mission Control');
    const rows = [...s.querySelectorAll<HTMLButtonElement>('.mc-row')];
    expect(rows.map((r) => r.querySelector('.mc-name')!.textContent)).toEqual(['Beta', 'Alpha']);
    expect(rows[0].querySelector('.mc-chip')!.textContent).toBe('Phase 1/2 · 1/2');
    expect(rows[0].querySelector('.mc-counts')!.textContent).toMatch(/need/);
    expect(rows[0].querySelectorAll('.mc-tab')).toHaveLength(2);
    expect(s.textContent).toContain('1 project without a plan');
    expect(s.textContent).not.toMatch(/%/);
    rows[0].click();
    await vi.waitFor(() => (sheet(root)?.getAttribute('aria-label') === 'Build Map · Beta' ? true : Promise.reject(new Error('not the map'))), { timeout: 5000, interval: 5 });
    expect(w.store.plans.open.value).toEqual({ view: 'map', project: w.key('Beta') });
  });

  it('offers each project read without a plan, whose click opens its empty state; one not read yet is not offered', async () => {
    const { w, root } = setup();
    const NONE = fixtures.server.find((e) => e.name === 'plan_none')!.json as unknown as PlanMsg;
    give(w, 'Alpha', FULL);
    give(w, 'Gamma', NONE);
    w.store.plans.openMission();
    const s = await loaded(root);
    expect(s.textContent).toContain('2 projects without a plan'); // Beta: not read yet, counted
    const none = [...s.querySelectorAll<HTMLButtonElement>('.mc-none')];
    expect(none.map((b) => b.querySelector('.mc-name')!.textContent)).toEqual(['Gamma']);
    expect(none[0].textContent).toContain('No plan · Create');
    expect([...s.querySelectorAll('.mc-row')].map((r) => r.querySelector('.mc-name')!.textContent)).toEqual(['Alpha']);
    none[0].click();
    await vi.waitFor(() => (sheet(root)?.getAttribute('aria-label') === 'Build Map · Gamma' ? true : Promise.reject(new Error('not the map'))), { timeout: 5000, interval: 5 });
    expect(sheet(root)!.textContent).toContain('Create a build plan');
  });

  it('says when no project has a plan; Esc closes it and gives the keyboard back', async () => {
    const { w, root } = setup();
    w.store.plans.openMission();
    const s = await loaded(root);
    expect(s.textContent).toContain('No project has a build plan yet');
    s.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
    expect(sheet(root)).toBeNull();
    expect(w.actions.focusTerminal).toHaveBeenCalled();
  });
});

// M2 ("Decided 2026-11-27": Mission Control is the entry point; the Studio is a compact sheet).
describe("Mission Control's runs and presets", () => {
  const RUN = (runFixtures.server.find((e) => e.name === 'run')!.json as unknown as { run: RunView }).run;
  async function withRuns() {
    const sent: Array<Record<string, unknown>> = [];
    connectRuns((m) => sent.push(m), ['playbooks']);
    await vi.dynamicImportSettled();
    take(JSON.stringify(runFixtures.server.find((e) => e.name === 'playbooks')!.json));
    const r = setup();
    give(r.w, 'Alpha', FULL);
    give(r.w, 'Beta', FULL);
    take(JSON.stringify({ type: 'run', run: { ...RUN, project: 'C:\\Work\\Beta' } }));
    sent.length = 0;
    r.w.store.plans.openMission();
    return { ...r, sent, s: await loaded(r.root) };
  }

  it('shows a project\'s active run as one line whose ▸ shows the project and fills its composer, sending nothing', async () => {
    const { w, s, sent } = await withRuns();
    const beta = [...s.querySelectorAll('.mc-list li')].find((li) => li.querySelector('.mc-name')!.textContent === 'Beta')!;
    expect(beta.querySelector('.mc-run span')!.textContent).toBe('Run: Fix an issue · Step 2 of 3 · ready');
    const compose: unknown[] = [];
    w.store.composer.connect((m) => compose.push(m), ['compose']);
    byRole(beta, 'button', 'Put step 2 of Fix an issue in the composer')[0].click();
    expect(w.actions.openProject).toHaveBeenCalledWith(w.key('Beta'));
    expect([w.store.plans.open.value, w.store.composer.open.value, w.store.composer.text.value]).toEqual([null, true, 'Fix it; show the test passing.']);
    expect([compose, sent]).toEqual([[], []]);
  });

  it("offers a project without a run its presets, its saved one first, and Presets… opens Studio for it", async () => {
    const { w, s } = await withRuns();
    const alpha = [...s.querySelectorAll('.mc-list li')].find((li) => li.querySelector('.mc-name')!.textContent === 'Alpha')!;
    // Three reviews is scoped to C:\Work\App: not Alpha's. The built-in follows.
    expect([...alpha.querySelectorAll('.mc-run button')].map((b) => b.textContent)).toEqual(['▸ Fix an issue', 'Presets…', 'Team…']);
    byRole(alpha, 'button', 'Team…')[0].click();
    expect([runsLink.team.value, runsLink.studio.value]).toEqual([{ project: w.key('Alpha'), folder: 'C:\\Work\\Alpha' }, null]);
    runsLink.team.value = null;
    byRole(alpha, 'button', '▸ Fix an issue')[0].click();
    expect(runsLink.studio.value).toEqual({ project: w.key('Alpha'), folder: 'C:\\Work\\Alpha', id: 'builtin:fix-issue', preview: true });
    byRole(alpha, 'button', 'Presets…')[0].click();
    expect(runsLink.studio.value).toEqual({ project: w.key('Alpha'), folder: 'C:\\Work\\Alpha', preview: false });
    await vi.waitFor(() => document.querySelector('section.studio') ?? Promise.reject(new Error('no Studio yet')), { timeout: 5000, interval: 5 });
  });

  it("offers Chief of Staff… with the Chief of Staff feature, counting a project's late reports from the kept cos message", async () => {
    const { w, s } = await withRuns();
    const alpha = (): Element => [...s.querySelectorAll('.mc-list li')].find((li) => li.querySelector('.mc-name')!.textContent === 'Alpha')!;
    expect(byRole(alpha(), 'button', 'Chief of Staff…'), 'no cos feature: not offered').toEqual([]);
    w.store.cos.connect(() => {}, ['cos']);
    const release = w.store.cos.view(w.key('Alpha'), 'C:\\Work\\Alpha');
    const report = (state: string) => ({ lead: `l-${state}`, state });
    w.store.cos.take({ type: 'cos', cos: { project: 'C:\\Work\\Alpha', goals: [{ reports: [report('late'), report('fresh')] }, { reports: [report('late')] }] } });
    const entry = await vi.waitFor(() => alpha().querySelector<HTMLButtonElement>('button[title^="Chief of Staff"]') ?? Promise.reject(new Error('no entry yet')));
    expect(entry.textContent).toBe('Chief of Staff… 2 late');
    entry.click();
    expect(runsLink.cos.value).toEqual({ project: w.key('Alpha'), folder: 'C:\\Work\\Alpha' });
    runsLink.cos.value = null;
    release();
    w.store.cos.connect(null, []);
  });

  it('shows no run line or presets while the supervisor keeps no playbooks', async () => {
    const { s } = await withRuns();
    connectRuns(null, []);
    expect(s.querySelector('.mc-run')).toBeNull();
  });
});

// M3.2: a running team's row gets Interrupt… and Stop…, two taps each, naming who is affected.
describe("Mission Control's team controls (M3.2)", () => {
  const RUN = (runFixtures.server.find((e) => e.name === 'run')!.json as unknown as { run: RunView }).run;
  async function team(features: string[] = ['plan', 'interrupt']) {
    connectRuns(() => {}, ['playbooks']);
    await vi.dynamicImportSettled();
    const r = setup();
    r.w.store.plans.connect(vi.fn(), features);
    r.w.store.plans.sync(r.w.store.projects.value);
    give(r.w, 'Alpha', FULL);
    give(r.w, 'Beta', FULL);
    take(JSON.stringify({ type: 'run', run: { ...RUN, project: 'C:\\Work\\Beta', steps: RUN.steps.map((x, i) => ({ ...x, sessions: i === 0 ? [2, 3] : [] })) } }));
    r.w.store.plans.openMission();
    const s = await loaded(r.root);
    const li = (name: string): HTMLElement => [...s.querySelectorAll<HTMLElement>('.mc-list li')].find((x) => x.querySelector('.mc-name')!.textContent === name)!;
    return { ...r, s, li };
  }

  it("offers them on a running team's row only, Interrupt only while one of it works", async () => {
    const { w, li } = await team();
    expect(byRole(li('Alpha'), 'button', 'Stop…')).toEqual([]);
    expect((byRole(li('Beta'), 'button', 'Interrupt…')[0] as HTMLButtonElement).disabled).toBe(true);
    expect((byRole(li('Beta'), 'button', 'Stop…')[0] as HTMLButtonElement).disabled).toBe(false);
    w.feed(working(3));
    expect((byRole(li('Beta'), 'button', 'Interrupt…')[0] as HTMLButtonElement).disabled).toBe(false);
  });

  it('Interrupt: the first tap names who (a Working tab only), the second sends Esc to the chosen; Cancel sends nothing', async () => {
    const { w, li } = await team();
    w.feed(working(2), working(3));
    byRole(li('Beta'), 'button', 'Interrupt…')[0].click();
    expect(w.actions.interruptMany).not.toHaveBeenCalled();
    const ask = li('Beta').querySelector<HTMLElement>('[role="group"]')!;
    expect(ask.getAttribute('aria-label')).toBe('Interrupt Fix an issue');
    expect(ask.textContent).toContain('nothing else is typed');
    byRole(ask, 'button', 'Cancel')[0].click();
    expect(w.actions.interruptMany).not.toHaveBeenCalled();
    byRole(li('Beta'), 'button', 'Interrupt…')[0].click();
    const boxes = [...li('Beta').querySelectorAll<HTMLInputElement>('[role="group"] input[type="checkbox"]')];
    expect(boxes.map((b) => b.checked)).toEqual([true, true]);
    // One agent of the set: S02 left out.
    boxes[0].click();
    byRole(li('Beta'), 'button', 'Interrupt S03')[0].click();
    expect(w.actions.interruptMany).toHaveBeenCalledExactlyOnceWith([3]);
    expect(w.actions.close).not.toHaveBeenCalled();
    // S02 stops working: offered no more, and the set is S03 alone.
    w.feed({ type: 'signals', session: 2, signals: { title: '✳ Claude Code', cursorHidden: false } });
    byRole(li('Beta'), 'button', 'Interrupt…')[0].click();
    expect(li('Beta').querySelector('[role="group"]')!.textContent).toContain('S02 (not working)');
    byRole(li('Beta'), 'button', 'Interrupt S03')[0].click();
    expect(w.actions.interruptMany.mock.calls).toEqual([[[3]], [[3]]]);
  });

  it("Stop: the first tap names who, the second closes the chosen tabs as the user's own close", async () => {
    const { w, li } = await team();
    byRole(li('Beta'), 'button', 'Stop…')[0].click();
    expect(w.actions.close).not.toHaveBeenCalled();
    expect(byRole(li('Beta'), 'button', 'Stop S02 and S03')).toHaveLength(1);
    li('Beta').querySelectorAll<HTMLInputElement>('[role="group"] input[type="checkbox"]')[1].click();
    byRole(li('Beta'), 'button', 'Stop S02')[0].click();
    expect(w.actions.close.mock.calls).toEqual([[2]]);
    expect([w.actions.kill, w.actions.interruptMany].map((f) => f.mock.calls.length)).toEqual([0, 0]);
  });

  it('offers no Interrupt without the supervisor\'s `interrupt`; Stop stays', async () => {
    const { w, li } = await team(['plan']);
    w.feed(working(3));
    expect((byRole(li('Beta'), 'button', 'Interrupt…')[0] as HTMLButtonElement).disabled).toBe(true);
    expect((byRole(li('Beta'), 'button', 'Stop…')[0] as HTMLButtonElement).disabled).toBe(false);
  });
});

// M3.3: one board of every project Kaava has opened (the shown ones and the recent folders), each
// with its current phase, attention first; the recent ones' plans are read only while it is open.
describe('Mission Control across projects (M3.3)', () => {
  const DELTA: PlanMsg = {
    ...FULL,
    plan: { ...FULL.plan!, tasks: (FULL.plan!.tasks as Array<Record<string, unknown>>).map((t) => (t.phase === '1' ? { ...t, state: 'done' } : t)) },
  };

  it('lists the recent projects too, attention first by their tabs or their current phase, and reads them only while open', async () => {
    const send = vi.fn();
    const w = world({ Alpha: [1], Beta: [2] });
    w.store.recent.value = ['C:\\Work\\Delta', 'c:\\work\\beta', 'C:\\Work\\Echo'];
    w.store.plans.connect(send, ['plan']);
    w.store.plans.sync(w.store.projects.value);
    const m = mount(
      <>
        <Sidebar store={w.store} actions={w.actions} />
        <Overlays store={w.store} actions={w.actions} />
      </>,
    );
    unmounts.push(m.unmount);
    const watched = (): string[] => send.mock.calls.map(([x]) => `${x.type} ${x.path}`);
    expect(watched()).toEqual(['watch_plan C:\\Work\\Alpha', 'watch_plan C:\\Work\\Beta']);
    give(w, 'Alpha', FULL);
    give(w, 'Beta', FULL);
    w.store.plans.openMission();
    const s = await loaded(m.root);
    // Beta is shown already: not read twice.
    expect(watched().slice(2)).toEqual(['watch_plan C:\\Work\\Delta', 'watch_plan C:\\Work\\Echo']);
    give(w, 'Delta', DELTA);
    w.store.plans.take({ ...(fixtures.server.find((e) => e.name === 'plan_none')!.json as unknown as PlanMsg), path: 'C:\\Work\\Echo' });
    const rows = [...s.querySelectorAll<HTMLButtonElement>('.mc-row')];
    // Delta's current phase has a task that needs you: first, with no tab open.
    expect(rows.map((r) => r.querySelector('.mc-name')!.textContent)).toEqual(['Delta', 'Alpha', 'Beta']);
    expect([rows[0].querySelector('.mc-chip')!.textContent, rows[0].querySelector('.mc-phase')!.textContent, rows[0].querySelector('.mc-counts')!.textContent]).toEqual(['Phase 2/2 · 0/5', 'Reader', '1 task needs you']);
    expect(rows[0].querySelectorAll('.mc-tab')).toHaveLength(0);
    expect(rows[1].querySelector('.mc-phase')!.textContent).toBe('Storage');
    // Echo was read and has no plan: counted with the shown ones not read as without one.
    expect(s.textContent).toContain('1 project without a plan');
    // A recent project's row opens it, then its Build Map.
    rows[0].click();
    expect(w.actions.openFolder).toHaveBeenCalledExactlyOnceWith('C:\\Work\\Delta');
    expect(w.store.plans.open.value).toEqual({ view: 'map', project: 'c:\\work\\delta' });
    // Closed: the recent ones are let go (no idle cost).
    expect(watched().slice(4)).toEqual(['unwatch_plan C:\\Work\\Delta', 'unwatch_plan C:\\Work\\Echo']);
  });

  it("a shown project's row opens its map without opening a folder", async () => {
    const { w, root } = setup();
    w.store.recent.value = ['C:\\Work\\Alpha'];
    give(w, 'Alpha', FULL);
    w.store.plans.openMission();
    const s = await loaded(root);
    expect(s.querySelectorAll('.mc-row')).toHaveLength(1);
    s.querySelector<HTMLButtonElement>('.mc-row')!.click();
    expect(w.actions.openFolder).not.toHaveBeenCalled();
    expect(w.store.plans.open.value).toEqual({ view: 'map', project: w.key('Alpha') });
  });
});
