// @vitest-environment jsdom
// The Chief of Staff's dock (ui/CosDock.tsx, its host ui/mount.tsx `CosDockHost`) from a real store
// with the shared fixtures (cos_msgs.json's `plan_v2`, `cos` and `questions_reply`): shown only for
// a project whose plan has a Chief of Staff goal; its header, Needs you, Leads and Next from the
// fixture; its Acknowledge and the round's Answer send, once, in the panel ("Approve/Answer sends",
// the user's decision, 2026-11-30), and Tell only fills; collapsed per project, kept; the terminals
// refit once as it opens, collapses, opens again and goes.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import fixtures from '../../../../crates/kaava-ipc/fixtures/cos_msgs.json';
import type { PlanMsg } from '../plan';
import { connectRuns, runsLink, type QuestionsReply } from '../runs';
import type { CosMsg } from '../state/cos';
import { mount } from '../testing/render';
import { world, type World } from '../testing/status-world';
import { dockPlan } from './CosDock';
import { CosDockHost } from './mount';

const PLAN = fixtures.server.find((e) => e.name === 'plan_v2')!.json as unknown as PlanMsg;
const COS = fixtures.server.find((e) => e.name === 'cos')!.json as unknown as CosMsg;
const QS = fixtures.server.find((e) => e.name === 'questions_reply')!.json as unknown as QuestionsReply;

let unmounts: (() => void)[] = [];
beforeEach(() => localStorage.clear());
afterEach(() => {
  for (const u of unmounts) u();
  unmounts = [];
  runsLink.questions.value = null;
  runsLink.cos.value = null;
  connectRuns(null, []);
  vi.useRealTimers();
});

interface Setup {
  w: World;
  root: HTMLElement;
  send: ReturnType<typeof vi.fn>;
  compose: ReturnType<typeof vi.fn>;
}

const until = <T,>(get: () => T | null | undefined | false, what: string): Promise<T> =>
  vi.waitFor(() => get() || Promise.reject(new Error(`no ${what} yet`)), { timeout: 5000, interval: 5 }) as Promise<T>;
const button = (root: HTMLElement, text: string): HTMLButtonElement | undefined => [...root.querySelectorAll('button')].find((b) => b.textContent === text || b.getAttribute('aria-label') === text);
const watches = (send: ReturnType<typeof vi.fn>): unknown[] => send.mock.calls.map((c) => c[0]).filter((m) => m.type === 'watch_cos');

function setup(features = ['plan', 'cos', 'compose']): Setup {
  vi.useFakeTimers({ toFake: ['Date'] });
  vi.setSystemTime(COS.cos.at as number);
  const w = world({ App: [1, 2, 3], Other: [4] });
  const send = vi.fn();
  const compose = vi.fn();
  w.store.plans.connect(send, features);
  w.store.cos.connect(send, features);
  w.store.composer.connect(compose, features);
  w.store.plans.sync(w.store.projects.value);
  w.store.cos.setLeads(w.key('App'), [{ lead: 'kaava-lead', session_id: 1 }]);
  const m = mount(<CosDockHost store={w.store} actions={w.actions} />);
  unmounts.push(m.unmount);
  return { w, root: m.root, send, compose };
}

/** The plan (with a goal unless `plan` says otherwise), then the dock and its first `cos`. */
async function show(s: Setup, plan: PlanMsg = PLAN): Promise<HTMLElement> {
  s.w.store.plans.take({ ...plan, path: 'C:\\Work\\App' });
  const dock = await until(() => s.root.querySelector<HTMLElement>('.cdock'), 'dock');
  s.w.store.cos.take(COS);
  return dock;
}

const text = (root: HTMLElement, sec: string): string[] => [...root.querySelectorAll(`[data-sec="${sec}"] li`)].map((l) => l.textContent ?? '');

describe('the Chief of Staff dock', () => {
  it('shows only for a project whose plan has a Chief of Staff goal, and only while the supervisor reads it', async () => {
    const s = setup();
    const { cos: _, ...noGoal } = PLAN.plan as Record<string, unknown>;
    s.w.store.plans.take({ ...PLAN, plan: noGoal, path: 'C:\\Work\\App' });
    await new Promise((r) => setTimeout(r, 30));
    expect(s.root.querySelector('.cdock')).toBeNull();
    expect(s.root.innerHTML).toBe('');
    expect(watches(s.send)).toEqual([]);
    await show(s);
    expect(watches(s.send)).toHaveLength(1);
    // Another project (no plan): none; back: the dock again.
    s.w.store.current.value = s.w.key('Other');
    expect(s.root.querySelector('.cdock')).toBeNull();
    s.w.store.current.value = s.w.key('App');
    expect(s.root.querySelector('.cdock')).not.toBeNull();
  });

  it('is off without FEATURE_COS', async () => {
    const s = setup(['plan', 'compose']);
    s.w.store.plans.take({ ...PLAN, path: 'C:\\Work\\App' });
    await new Promise((r) => setTimeout(r, 30));
    expect(s.root.querySelector('.cdock')).toBeNull();
  });

  it('shows the header, Needs you, Leads and Next from the fixture', async () => {
    const s = setup();
    runsLink.questions.value = QS;
    const dock = await show(s);
    expect(dock.querySelector('h2')?.textContent).toBe('Offline reading');
    expect(dock.querySelector('[data-count]')?.textContent).toBe('1/6');
    expect(dock.querySelector('[role="progressbar"]')?.getAttribute('aria-valuenow')).toBe('1');
    expect(dock.querySelector('.cdock-sub')?.textContent).toBe('leeway: Plan, then go');
    // Needs you: R12 (scope waits at Plan, then go), the two offers, the round's two questions.
    expect(dock.querySelector('[data-sec="needs"] h3')?.textContent).toBe('Needs you (5)');
    // The round, answerable here: the sheet's own questions panel.
    expect([...dock.querySelectorAll('.cdock-qs .st-text')].map((q) => q.textContent)).toEqual(['1. Keep the cache on disk?', '2. Resume a half-read page?']);
    expect(dock.querySelector('.cdock-qs')?.textContent).toContain("Recommended: Yes, under the app's data folder.");
    expect(dock.querySelector('.cos-card[data-ack]')?.textContent).toContain('scope R12');
    expect(dock.querySelector('.cos-card[data-offer]')?.textContent).toContain('1 of 2');
    expect(text(dock, 'leads')).toEqual([
      "kaava-supervisor-lead: A kind this build doesn't know.",
      expect.stringMatching(/^kaava-desktop-lead: report late/),
      'kaava-lead: ended without a final report',
      'kaava-docs-lead: no reports yet',
    ]);
    expect(text(dock, 'next')).toEqual(['T03 Reader']);
    expect(dock.getAttribute('aria-label')).toBe('Chief of Staff');
  });

  it('counts done of the live tickets: a cancelled one is in neither', () => {
    const tasks = (PLAN.plan!.tasks as Record<string, unknown>[]).map((t) => (t.id === 'T06' ? { ...t, state: 'cancelled' } : t));
    expect(dockPlan({ tasks }, PLAN.frontier)).toMatchObject({ done: 1, total: 5, next: [{ id: 'T03', name: 'Reader' }] });
    // No frontier (a v1 plan): not started with every `after` done.
    expect(dockPlan({ tasks }, undefined).next.map((t) => t.id)).toEqual(['T03']);
  });

  // The user's decision, 2026-11-30 ("Approve/Answer sends"; ui/cosAnswer.ts): Acknowledge and the
  // round's Answer are the user's send, each once, to the lead's tab, held while it works. The round
  // is answered in the panel itself (never the sheet). Tell the Chief of Staff… still only fills.
  it("sends Acknowledge and the round's Answer from the panel, once each; Tell only fills the lead's composer", async () => {
    const s = setup();
    connectRuns(vi.fn(), ['playbooks']);
    runsLink.questions.value = QS;
    const dock = await show(s);
    const sent = s.send.mock.calls.length;
    button(dock, 'Acknowledge')!.click();
    expect(s.compose).toHaveBeenCalledTimes(1);
    expect(s.compose.mock.calls[0][0]).toMatchObject({ type: 'compose', to: [1], text: 'ack R12', hold: true });
    expect(s.w.store.composer.text.value, 'not filled').toBe('');
    // The round's Answer, in the panel: the recommendations (Yes), the user's own words kept.
    const d2 = await until(() => s.root.querySelector<HTMLElement>('.cdock'), 'dock');
    const words = d2.querySelector<HTMLInputElement>('input[aria-label="Answer 2"]')!;
    words.value = 'from the last line read';
    words.dispatchEvent(new Event('input', { bubbles: true }));
    button(d2, 'Answer')!.click();
    expect(s.compose).toHaveBeenCalledTimes(2);
    expect(s.compose.mock.calls[1][0]).toMatchObject({ type: 'compose', to: [1], text: '1. yes\n2. yes: from the last line read', hold: true });
    expect(runsLink.cos.value, 'never the sheet').toBeNull();
    // Once: the button is off and says it is sending; the round no longer counts as Needs you.
    await vi.waitFor(() => expect(button(d2, 'Answer')!.disabled).toBe(true));
    expect(d2.querySelector('[data-answer]')?.getAttribute('data-answer')).toBe('sending');
    button(d2, 'Answer')!.click();
    expect(s.compose).toHaveBeenCalledTimes(2);
    // Its two questions no longer count (the Ack card waits for the lead's word, as on the Build Map).
    expect(d2.querySelector('[data-sec="needs"] h3')?.textContent).toBe('Needs you (3)');
    s.w.store.composer.text.value = 'something';
    button(d2, 'Tell the Chief of Staff…')!.click();
    expect(s.w.store.composer.open.value).toBe(true);
    expect(s.w.store.composer.text.value).toBe('');
    expect(s.w.store.composer.to.value).toEqual([1]);
    button(d2, 'Map')!.click();
    expect(s.w.store.plans.open.value).toEqual({ view: 'map', project: s.w.key('App') });
    expect(s.compose, 'Tell and Map send nothing').toHaveBeenCalledTimes(2);
    expect(s.send.mock.calls.slice(sent).map((c) => c[0].type).filter((t) => t !== 'watch_cos' && t !== 'unwatch_cos')).toEqual([]);
  });

  it('collapses to a strip with the Needs-you count, kept per project', async () => {
    const s = setup();
    const dock = await show(s);
    button(dock, 'Collapse the Chief of Staff')!.click();
    const strip = s.root.querySelector<HTMLElement>('.cdock[data-collapsed]')!;
    expect(strip.querySelector('.cdock-badge')?.textContent).toBe('3');
    expect(strip.querySelector('button')?.getAttribute('aria-expanded')).toBe('false');
    expect(strip.querySelector('[data-sec]')).toBeNull();
    expect(JSON.parse(localStorage.getItem('kaava.cosDock')!)).toEqual({ [s.w.key('App')]: true });
    // A new window: still collapsed.
    for (const u of unmounts) u();
    unmounts = [];
    const m = mount(<CosDockHost store={s.w.store} actions={s.w.actions} />);
    unmounts.push(m.unmount);
    const again = await until(() => m.root.querySelector<HTMLElement>('.cdock'), 'dock');
    expect(again.hasAttribute('data-collapsed')).toBe(true);
    s.w.store.cos.take(COS); // the supervisor answers the new watch
    button(again, 'Show the Chief of Staff: 3 need you')!.click();
    expect(m.root.querySelector('.cdock[data-open]')).not.toBeNull();
    expect(JSON.parse(localStorage.getItem('kaava.cosDock')!)).toEqual({});
  });

  it('refits the terminals once as it shows, collapses, opens and goes', async () => {
    const s = setup();
    const refit = s.w.actions.refit as ReturnType<typeof vi.fn>;
    expect(refit).not.toHaveBeenCalled();
    const dock = await show(s);
    expect(refit).toHaveBeenCalledTimes(1);
    // Its own updates refit nothing.
    s.w.store.cos.take({ ...COS, cos: { ...COS.cos, at: (COS.cos.at as number) + 1 } });
    expect(refit).toHaveBeenCalledTimes(1);
    button(dock, 'Collapse the Chief of Staff')!.click();
    expect(refit).toHaveBeenCalledTimes(2);
    button(s.root, 'Show the Chief of Staff: 3 need you')!.click();
    expect(refit).toHaveBeenCalledTimes(3);
    s.w.store.current.value = s.w.key('Other');
    expect(s.root.querySelector('.cdock')).toBeNull();
    expect(refit).toHaveBeenCalledTimes(4);
  });
});
