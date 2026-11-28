// @vitest-environment jsdom
// The Build Map (the controller plan, M1.6), from a real store and status model, with the
// supervisor's own plan fixture: the header chip opens it; the board shows phases and cards with no
// percentage anywhere; ←/→ and ↑/↓ move across and within columns; a card's detail jumps to its
// session; Esc closes the detail, then the board (the keyboard back to the terminal); no plan:
// "Create a build plan" fills the composer and sends nothing; a bad plan keeps the last board; the
// revision banner; it renders only on its own signals; C6's DOM count; no timer.
import { afterEach, describe, expect, it, vi } from 'vitest';
import fixtures from '../../../../crates/kaava-ipc/fixtures/plan_msgs.json';
import m2 from '../../../../crates/kaava-ipc/fixtures/plan_m2_msgs.json';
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
    // Its goal's placeholder, selected (never "Plan  as phases"): Send waits for the user's words.
    expect(w.store.composer.text.value).toMatch(/^Plan ‹what to build› as phases and tasks in `docs\/BUILD-PLAN\.md`/);
    expect(w.store.composer.caret.value).toEqual([5, 20]);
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
    // The revision's `by` is the plan's own claim (the E2E run saw it name the wrong tab): said as the plan's.
    expect(banner.textContent).toContain('· its revision says by S01: 2.5 added Reason: found in review');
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

// ---- M2 (the controller plan, M2.6-M2.8): the timeline and scrubbing, a task's files and Peek, the source ----
describe('the timeline (M2.6)', () => {
  const ALL = ['plan', 'plan_history', 'plan_files', 'plan_source'];
  const HISTORY = m2.server.find((e) => e.name === 'plan_history')!.json as Record<string, unknown>;
  const REV = '9e6ccc40afb8c4db6689d563e9679e47f21c10cf';
  const at3 = 1795700000000;

  async function open(features = ALL) {
    const w = world({ App: [1, 2, 3] });
    const send = vi.fn();
    w.store.plans.connect(send, features);
    w.store.plans.sync(w.store.projects.value);
    const m = mount(<Overlays store={w.store} actions={w.actions} />);
    unmounts.push(m.unmount);
    w.store.plans.take({ ...FULL, path: 'C:\\Work\\App', seen_at: at3, versions: [at3], commits: [{ task: '1.1', commits: [{ hash: 'a'.repeat(40), subject: 'feat: 1.1', at: 1795550000000 }] }] });
    w.store.plans.openMap(w.key('App'));
    const s = await loaded(m.root);
    const sent = (type: string) => send.mock.calls.map(([x]) => x).filter((x) => x.type === type);
    return { w, root: m.root, s, send, sent };
  }
  const strip = (root: HTMLElement) => root.querySelector<HTMLElement>('.bm-tl-strip');

  it('asks for the history once when the board opens, not again on a render, and again at a new version', async () => {
    const { w, sent } = await open();
    expect(sent('plan_history')).toEqual([{ type: 'plan_history', path: 'C:\\Work\\App' }]);
    w.store.plans.take({ ...FULL, path: 'C:\\Work\\App', seen_at: at3, versions: [at3] });
    expect(sent('plan_history')).toHaveLength(1);
    w.store.plans.take({ ...FULL, path: 'C:\\Work\\App', seen_at: at3 + 5, versions: [at3, at3 + 5] });
    expect(sent('plan_history')).toHaveLength(2);
  });

  it('shows no strip without the feature (an M1 supervisor), and asks for nothing', async () => {
    const { root, sent } = await open(['plan']);
    expect(root.querySelector('.bm-tl')).toBeNull();
    expect(sent('plan_history')).toEqual([]);
  });

  it('draws the history on real time and scrubs back to a git version: asked for once, the board as it stood, then Live', async () => {
    const { w, root, sent } = await open();
    w.store.plans.take({ ...HISTORY, path: 'C:\\Work\\App' } as never);
    const st = strip(root)!;
    expect(st.getAttribute('aria-valuetext')).toBe('Live');
    // A completion and its version share a slot: the completion's glyph shows, its title says the rest.
    expect([...st.querySelectorAll('.bm-tl-g')].map((g) => g.textContent).join('')).toBe('◇|●●');
    expect(st.querySelectorAll('.bm-tl-g')[2].getAttribute('title')).toBe('Task done and 1 more');
    expect(root.querySelector('.bm-tl .bm-sub')!.textContent).toBe('1 older version in git could not be read · git history: the latest 50 commits');
    st.focus();
    key(st, 'Home'); // the first event: the oldest git version
    expect(sent('plan_version')).toEqual([{ type: 'plan_version', path: 'C:\\Work\\App', at: 1795500000000, rev: REV }]);
    expect(root.querySelector('[data-past]')!.textContent).toMatch(/^Viewing the build as of .*reading it…Live$/);
    expect(root.querySelectorAll('[data-task]')).toHaveLength(0); // never the live board under a past banner
    // The version: one task, working then; 2.x not yet in the plan.
    w.store.plans.take({ type: 'plan_version', path: 'C:\\Work\\App', at: 1795500000000, rev: REV, plan: { phases: [{ id: '1', name: 'Storage' }], tasks: [{ id: '1.1', phase: '1', name: 'Schema', state: 'working', owner: 'S02' }] } });
    expect([...root.querySelectorAll('[data-task]')].map((c) => (c as HTMLElement).dataset.task)).toEqual(['1.1']);
    expect(card(root, '1.1').textContent).toContain('Working');
    card(root, '1.1').click();
    expect(root.querySelector('.bm-detail')!.textContent).toContain('Evidence: none seen'); // no state now, no later commit
    // Back and forth: nothing asked again.
    key(st, 'ArrowRight');
    key(st, 'ArrowLeft');
    expect(sent('plan_version')).toHaveLength(1);
    card(root, '1.1').click(); // the detail closed: Esc is the strip's alone
    expect(root.querySelector('.bm-detail')).toBeNull();
    // Esc returns to Live first (the board stays open).
    key(st, 'Escape');
    expect(root.querySelector('[data-past]')).toBeNull();
    expect(root.querySelectorAll('[data-task]')).toHaveLength(7);
    expect(sheet(root)).not.toBeNull();
  });

  it('at the newest version shows the plan as it is with the evidence of then, asking for no version; the revision banner waits for Live', async () => {
    const { w, root, sent } = await open();
    w.store.plans.take({ ...FULL, path: 'C:\\Work\\App', seen_at: at3, versions: [1795600000000, at3] });
    w.store.plans.take({ ...HISTORY, path: 'C:\\Work\\App' } as never);
    const asked = sent('plan_version').length; // the banner's older version
    expect(root.querySelector('.bm-banner:not([data-past])')).not.toBeNull();
    const st = strip(root)!;
    key(st, 'End');
    expect(sent('plan_version')).toHaveLength(asked);
    expect(root.querySelectorAll('[data-task]')).toHaveLength(7);
    expect(root.querySelector('[data-past]')!.textContent).toMatch(/^Viewing the build as of /);
    expect(root.querySelector('.bm-banner:not([data-past])')).toBeNull();
    root.querySelector<HTMLButtonElement>('[data-past] button')!.click();
    expect(root.querySelector('[data-past]')).toBeNull();
    expect(root.querySelector('.bm-banner:not([data-past])')).not.toBeNull();
  });

  it('arms no timer, open, scrubbed or Live', async () => {
    const { w, root } = await open();
    vi.useFakeTimers({ toFake: ['setTimeout', 'setInterval', 'requestAnimationFrame'] });
    w.store.plans.take({ ...HISTORY, path: 'C:\\Work\\App' } as never);
    key(strip(root)!, 'Home');
    key(strip(root)!, 'Escape');
    expect(vi.getTimerCount()).toBe(0);
  });
});

describe("a task's files, Peek and the source (M2.7, M2.8)", () => {
  const FILES = m2.server.find((e) => e.name === 'plan_task_files')!.json as Record<string, unknown>;

  async function open(features = ['plan', 'plan_files', 'plan_source']) {
    const w = world({ App: [1, 2, 3] });
    const send = vi.fn();
    w.store.plans.connect(send, features);
    w.store.plans.sync(w.store.projects.value);
    const m = mount(<Overlays store={w.store} actions={w.actions} />);
    unmounts.push(m.unmount);
    w.store.plans.take({ ...FULL, path: 'C:\\Work\\App', commits: [{ task: '1.2', commits: [{ hash: 'b'.repeat(40), subject: 'feat: 1.2 cache' }] }] });
    w.store.plans.openMap(w.key('App'));
    const s = await loaded(m.root);
    return { w, root: m.root, s, sent: (type: string) => send.mock.calls.map(([x]) => x).filter((x) => x.type === type) };
  }

  it("asks for a task's files when its detail opens, once, and lists them; a task no commit names asks nothing", async () => {
    const { w, root, sent } = await open();
    expect(sent('plan_task_files')).toEqual([]);
    card(root, '1.1').click();
    expect(sent('plan_task_files')).toEqual([]);
    card(root, '1.2').click();
    expect(sent('plan_task_files')).toEqual([{ type: 'plan_task_files', path: 'C:\\Work\\App', task: '1.2' }]);
    w.store.plans.take({ ...FILES, path: 'C:\\Work\\App' } as never);
    const files = root.querySelector('[data-files]')!;
    expect(files.querySelector('.bm-sub')!.textContent).toBe('5 files changed in 3 commits · 1 not readable');
    expect([...files.querySelectorAll('li')].map((l) => l.textContent)).toEqual(['src/cache.rs +40 −3', 'src/new.rs +0 −0', 'img/logo.png binary']);
    expect(root.querySelector('.bm-commits code')!.textContent).toBe('bbbbbbb');
    card(root, '1.2').click();
    card(root, '1.2').click();
    expect(sent('plan_task_files')).toHaveLength(1);
  });

  it('asks for no files without the feature', async () => {
    const { root, sent } = await open(['plan']);
    card(root, '1.2').click();
    expect(sent('plan_task_files')).toEqual([]);
    expect(root.querySelector('select[aria-label="Plan source"]')).toBeNull();
  });

  it("opens Peek on the owner tab from the detail (only a live one)", async () => {
    const { w, root } = await open();
    const show = vi.fn();
    (w.actions as { peek?: unknown }).peek = { show, open: { value: null } };
    card(root, '1.2').click();
    const peek = [...root.querySelectorAll<HTMLButtonElement>('.bm-detail button')].find((b) => b.textContent === 'Peek')!;
    peek.click();
    expect(show).toHaveBeenCalledWith(2, expect.anything(), 'card', false);
    expect(peek.dataset.opens).toBe('peek');
    // The owner's tab ended: nothing to peek at.
    w.store.sessions.value = w.store.sessions.peek().map((f) => (f.id === 2 ? { ...f, alive: false } : f));
    expect([...root.querySelectorAll('.bm-detail button')].map((b) => b.textContent).filter(Boolean)).toEqual(['Jump to session']);
  });

  it("switches the source to Kaava's plans with the select, and sends only that", async () => {
    const { root, sent } = await open();
    const sel = root.querySelector<HTMLSelectElement>('select[aria-label="Plan source"]')!;
    expect(sel.value).toBe('build_plan');
    sel.value = 'kaava_plans';
    sel.dispatchEvent(new Event('change', { bubbles: true }));
    expect(sent('set_plan_source')).toEqual([{ type: 'set_plan_source', path: 'C:\\Work\\App', source: 'kaava_plans' }]);
  });

  it("is not redrawn by the Spy's pace (an owner's mode is read at the board's own events)", async () => {
    const { w } = await open();
    await Promise.resolve();
    const before = boardCounters.map;
    w.store.spy.value = new Map([[2, { tools: 3, done: 0, total: 0, folded: { done: 0, failed: 0, lost: 0 }, mode: 'plan' }]]);
    expect(boardCounters.map).toBe(before);
  });

  it("a Kaava plan's done task says its As built note is found", async () => {
    const { w, root } = await open();
    const KP = m2.server.find((e) => e.name === 'plan_m2')!.json as Record<string, unknown>;
    w.store.plans.take({ ...KP, path: 'C:\\Work\\App' } as never);
    card(root, 'M2.0').click();
    expect(root.querySelector('.bm-detail')!.textContent).toContain('Evidence: As built note found');
    expect(root.querySelector('.bm-src')!.textContent).toContain('docs/plans · read-only');
  });
});
