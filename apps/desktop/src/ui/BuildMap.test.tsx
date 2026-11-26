// @vitest-environment jsdom
// The Build Map (the controller plan, M1.6), from a real store and status model, with the
// supervisor's own plan fixture: the header chip opens it; the board shows phases and cards with no
// percentage anywhere; ←/→ and ↑/↓ move across and within columns; a card's detail jumps to its
// session; Esc closes the detail, then the board (the keyboard back to the terminal); no plan:
// "Create a build plan" fills the composer and sends nothing; a bad plan keeps the last board; the
// revision banner; it renders only on its own signals; C6's DOM count; no timer.
import { afterEach, describe, expect, it, vi } from 'vitest';
import fixtures from '../../../../crates/kaava-ipc/fixtures/plan_msgs.json';
import type { PlanMsg } from '../plan';
import { mount } from '../testing/render';
import { world, type World } from '../testing/status-world';
import { boardCounters } from './BuildMap';
import { Header } from './Header';
import { Overlays } from './mount';

let unmounts: (() => void)[] = [];
afterEach(() => {
  for (const u of unmounts) u();
  unmounts = [];
  vi.useRealTimers();
});

const FULL = fixtures.server.find((e) => e.name === 'plan_full')!.json as unknown as PlanMsg;

function setup(): { w: World; root: HTMLElement; key: string } {
  const w = world({ App: [1, 2, 3] });
  const key = w.key('App');
  const send = vi.fn();
  w.store.plans.connect(send, ['plan']);
  w.store.plans.sync(w.store.projects.value);
  const m = mount(
    <>
      <Header store={w.store} actions={w.actions} />
      <Overlays store={w.store} actions={w.actions} />
    </>,
  );
  unmounts.push(m.unmount);
  return { w, root: m.root, key };
}

const give = (w: World, msg: PlanMsg): void => w.store.plans.take({ ...msg, path: 'C:\\Work\\App' });
const sheet = (root: HTMLElement): HTMLElement | null => root.querySelector<HTMLElement>('section.bm-sheet');
const loaded = async (root: HTMLElement): Promise<HTMLElement> => vi.waitFor(() => sheet(root) ?? Promise.reject(new Error('no board yet')), { timeout: 5000, interval: 5 });
const key = (el: Element, k: string): void => void el.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true }));
const card = (root: HTMLElement, id: string): HTMLButtonElement => root.querySelector<HTMLButtonElement>(`[data-task="${id}"]`)!;

describe('the header chip', () => {
  it('shows the phase now and its tasks done as counts, and opens the Build Map', async () => {
    const { w, root } = setup();
    expect(root.querySelector('[data-plan-chip]')).toBeNull();
    give(w, FULL);
    const chip = root.querySelector<HTMLButtonElement>('[data-plan-chip]')!;
    expect(chip.textContent).toBe('Phase 1/2 · 1/2');
    chip.click();
    const s = await loaded(root);
    expect(s.getAttribute('aria-label')).toBe('Build Map · App');
  });
});

describe("the header chip without a plan (the hands-on guide's gap: a way in to Create a build plan)", () => {
  const NONE = fixtures.server.find((e) => e.name === 'plan_none')!.json as unknown as PlanMsg;

  it('says "No plan · Create" once the supervisor has read none, and opens the empty state', async () => {
    const { w, root } = setup();
    const send = vi.fn();
    w.store.composer.connect(send, ['compose']);
    expect(root.querySelector('[data-plan-chip]')).toBeNull(); // not read yet: nothing to say
    give(w, NONE);
    const chip = root.querySelector<HTMLButtonElement>('[data-plan-chip]')!;
    expect(chip.textContent).toBe('No plan · Create');
    chip.click();
    const s = await loaded(root);
    expect(s.getAttribute('aria-label')).toBe('Build Map · App');
    const create = [...s.querySelectorAll('button')].find((b) => b.textContent === 'Create a build plan')!;
    expect(create.disabled).toBe(false);
    create.click();
    expect(w.store.composer.mode.value).toBe('delegate');
    expect(send).not.toHaveBeenCalled();
  });

  it('says the file is unreadable when no plan was ever read whole; a plan read gives the counts back', () => {
    const { w, root } = setup();
    give(w, { ...NONE, file: 'docs/BUILD-PLAN.md', error: { line: 3, message: 'expected value' } });
    expect(root.querySelector('[data-plan-chip]')!.textContent).toBe('Plan unreadable');
    give(w, FULL);
    expect(root.querySelector('[data-plan-chip]')!.textContent).toBe('Phase 1/2 · 1/2');
    // A plan read whole that names no phase: no counts to show, and it is no "No plan" either.
    give(w, { ...NONE, plan: { phases: [], tasks: [] } });
    expect(root.querySelector('[data-plan-chip]')).toBeNull();
  });

  it('is only for the project shown, and gone when the supervisor reads no plans', () => {
    const w = world({ App: [1], Other: [2] });
    w.store.plans.connect(vi.fn(), ['plan']);
    w.store.plans.sync(w.store.projects.value);
    const m = mount(<Header store={w.store} actions={w.actions} />);
    unmounts.push(m.unmount);
    w.store.plans.take({ ...NONE, path: 'C:\\Work\\Other' });
    w.store.current.value = w.key('App');
    expect(m.root.querySelector('[data-plan-chip]')).toBeNull();
    w.store.current.value = w.key('Other');
    expect(m.root.querySelector('[data-plan-chip]')!.textContent).toBe('No plan · Create');
    w.store.plans.connect(vi.fn(), []);
    expect(m.root.querySelector('[data-plan-chip]')).toBeNull();
  });
});

describe('the board', () => {
  it('shows each phase and its cards, the evidence and the owner, and no percentage anywhere', async () => {
    const { w, root, key: k } = setup();
    give(w, FULL);
    w.store.plans.openMap(k);
    const s = await loaded(root);
    expect([...s.querySelectorAll('.bm-col h3 .bm-count')].map((e) => e.textContent)).toEqual(['Phase 1 · NOW · 1 of 2', 'Phase 2 · Next · 0 of 5']);
    expect(s.querySelector('.bm-chip')!.textContent).toBe('Phase 1 of 2 · Storage · Task 1 of 2 done');
    expect(card(root, '1.2').textContent).toContain('Working');
    expect(card(root, '1.2').querySelector('.chip')!.textContent).toBe('2');
    expect(card(root, '2.4').textContent).toContain('after 2.1, 2.3');
    expect(s.textContent).not.toMatch(/%/);
    expect(s.querySelector('[style*="width"]')).toBeNull();
    expect(s.querySelector('progress, meter')).toBeNull();
  });

  it('moves across columns with ←/→ and within one with ↑/↓', async () => {
    const { w, root, key: k } = setup();
    give(w, FULL);
    w.store.plans.openMap(k);
    const s = await loaded(root);
    card(root, '1.1').focus();
    key(document.activeElement!, 'ArrowDown');
    expect((document.activeElement as HTMLElement).dataset.task).toBe('1.2');
    key(document.activeElement!, 'ArrowRight');
    expect((document.activeElement as HTMLElement).dataset.task).toBe('2.2');
    key(document.activeElement!, 'ArrowLeft');
    expect((document.activeElement as HTMLElement).dataset.task).toBe('1.2');
    key(document.activeElement!, 'ArrowLeft');
    expect((document.activeElement as HTMLElement).dataset.task, 'moved past the first column').toBe('1.2');
    expect(s.contains(document.activeElement)).toBe(true);
  });

  it('a card selected outlines what it needs and unblocks, and its detail jumps to its session; Esc closes the detail, then the board', async () => {
    const { w, root, key: k } = setup();
    give(w, FULL);
    w.store.plans.openMap(k);
    await loaded(root);
    card(root, '1.2').click();
    expect(card(root, '1.1').dataset.rel).toBe('needs');
    expect(card(root, '2.1').dataset.rel).toBeUndefined();
    const detail = root.querySelector('.bm-detail')!;
    expect(detail.textContent).toContain('Evidence: S02 Idle');
    [...detail.querySelectorAll('button')].find((b) => b.textContent === 'Jump to session')!.click();
    expect(w.actions.activate).toHaveBeenCalledWith(2);
    card(root, '1.2').focus();
    key(document.activeElement!, 'Escape');
    expect(root.querySelector('.bm-detail')).toBeNull();
    expect(sheet(root)).not.toBeNull();
    key(document.activeElement!, 'Escape');
    expect(sheet(root)).toBeNull();
    expect(w.actions.focusTerminal).toHaveBeenCalled();
  });

  it('no plan: "Create a build plan" fills the composer with Plan & delegate, and sends nothing', async () => {
    const { w, root, key: k } = setup();
    const send = vi.fn();
    w.store.composer.connect(send, ['compose']);
    give(w, fixtures.server.find((e) => e.name === 'plan_none')!.json as unknown as PlanMsg);
    w.store.plans.openMap(k);
    const s = await loaded(root);
    expect(s.textContent).toContain('No build plan in this project yet');
    [...s.querySelectorAll('button')].find((b) => b.textContent === 'Create a build plan')!.click();
    expect(w.store.plans.open.value).toBeNull();
    expect(w.store.composer.open.value).toBe(true);
    expect(w.store.composer.text.value).toMatch(/^Plan {2}?as phases and tasks in `docs\/BUILD-PLAN\.md`/);
    expect(w.store.composer.mode.value).toBe('delegate');
    expect(send).not.toHaveBeenCalled();
  });

  it('a plan that does not check keeps the last board; a file error is said with its line', async () => {
    const { w, root, key: k } = setup();
    give(w, FULL);
    w.store.plans.openMap(k);
    await loaded(root);
    give(w, { ...FULL, plan: { phases: 'not a list', tasks: [] } as unknown as Record<string, unknown> });
    expect(root.querySelectorAll('[data-task]')).toHaveLength(7);
    give(w, { ...FULL, error: { line: 12, message: 'x' } });
    expect(root.querySelector('.bm-err')!.textContent).toMatch(/^The plan file has an error at line 12; showing the version from /);
    expect(root.querySelectorAll('[data-task]')).toHaveLength(7);
  });

  it('the revision banner asks for the older version once, and Show changes lists what changed', async () => {
    const { w, root, key: k } = setup();
    const send = vi.fn();
    w.store.plans.connect(send, ['plan']);
    w.store.plans.sync(w.store.projects.value);
    give(w, FULL);
    w.store.plans.openMap(k);
    await loaded(root);
    expect(send.mock.calls.filter(([m]) => m.type === 'plan_version')).toEqual([[{ type: 'plan_version', path: 'C:\\Work\\App', at: 1795600000000 }]]);
    const older = { ...(FULL.plan as Record<string, unknown>), tasks: (FULL.plan!.tasks as Record<string, unknown>[]).slice(0, 6).map((t) => (t.id === '1.2' ? { ...t, state: 'not_started' } : t)) };
    w.store.plans.take({ type: 'plan_version', path: 'C:\\Work\\App', at: 1795600000000, plan: older });
    const banner = root.querySelector('.bm-banner')!;
    expect(banner.textContent).toContain('by S01: 2.5 added Reason: found in review');
    [...banner.querySelectorAll('button')].find((b) => b.textContent === 'Show changes')!.click();
    expect([...root.querySelectorAll('.bm-changes li')].map((l) => l.textContent)).toEqual(['1.2 Not started → Working', '2.5 added: Odd']);
    expect(card(root, '1.2').dataset.changed).toBe('');
    expect(card(root, '1.1').dataset.changed).toBeUndefined();
  });

  it('renders on its own signals only: another project shown or a terminal switched leaves it be', async () => {
    const { w, root, key: k } = setup();
    give(w, FULL);
    w.store.plans.openMap(k);
    await loaded(root);
    await Promise.resolve();
    const before = boardCounters.map;
    w.store.repoFolder.value = 'C:\\elsewhere';
    expect(boardCounters.map, 'a repo folder change').toBe(before);
    w.store.overlay.value = { kind: 'customize', anchor: { left: 0, top: 0, right: 1, bottom: 1, width: 1, height: 1 } } as never;
    expect(boardCounters.map, 'another overlay opened').toBe(before);
    give(w, FULL);
    expect(boardCounters.map).toBe(before + 1);
  });

  it('C6: 4 phases of 10 tasks stay under 900 DOM nodes; and nothing arms a timer', async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'setInterval', 'requestAnimationFrame'] });
    const { w, root, key: k } = setup();
    const phases = [1, 2, 3, 4].map((p) => ({ id: String(p), name: `Phase ${p}` }));
    const tasks = phases.flatMap((p) => Array.from({ length: 10 }, (_, i) => ({ id: `${p.id}.${i + 1}`, phase: p.id, name: `A task with a name ${i}`, state: i % 3 ? 'working' : 'done', owner: 'S02', after: i ? [`${p.id}.${i}`] : [] })));
    give(w, { ...FULL, plan: { phases, tasks }, commits: [] });
    w.store.plans.openMap(k);
    vi.useRealTimers();
    const s = await loaded(root);
    vi.useFakeTimers({ toFake: ['setTimeout', 'setInterval', 'requestAnimationFrame'] });
    give(w, { ...FULL, plan: { phases, tasks }, commits: [] });
    expect(vi.getTimerCount()).toBe(0);
    expect(s.querySelectorAll('[data-task]')).toHaveLength(40);
    expect(s.querySelectorAll('*').length).toBeLessThanOrEqual(900);
  });
});
