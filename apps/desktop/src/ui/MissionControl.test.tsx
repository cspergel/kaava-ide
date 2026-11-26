// @vitest-environment jsdom
// Mission Control (the controller plan, M1.7): the sidebar's destination row (only while the
// supervisor reads plans), every project with a plan with its chip, its attention and its tabs,
// Needs you first; a click opens that project's Build Map; Esc gives the keyboard back.
import { afterEach, describe, expect, it, vi } from 'vitest';
import fixtures from '../../../../crates/kaava-ipc/fixtures/plan_msgs.json';
import type { PlanMsg } from '../plan';
import { mount } from '../testing/render';
import { waiting, world, type World } from '../testing/status-world';
import { Overlays } from './mount';
import { Sidebar } from './Sidebar';

let unmounts: (() => void)[] = [];
afterEach(() => {
  for (const u of unmounts) u();
  unmounts = [];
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
