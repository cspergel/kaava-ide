// @vitest-environment jsdom
// The Build Map's summary on the phone (Task 8, changed 2026-11-27): one `watch_plan` per project
// shown, by the folder a session there works in (a read the bridge's role takes only for such a
// folder), only when the PC lists the feature, again on a new channel, `unwatch_plan` when the
// project goes; the summary in the PC's own counts and words, the plan checked whole.
import { options, render } from 'preact';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import allow from '../../../crates/kaava-ipc/fixtures/bridge_allow.json';
import planMsgs from '../../../crates/kaava-ipc/fixtures/plan_msgs.json';
import { out } from './bridge';
import { FakeTransport, welcomePhone } from './fake';
import { createPhone, type Phone } from './phone';
import { utc } from './testing';
import { App } from './ui/App';

options.debounceRendering = (cb) => cb();
const WAIT = { timeout: 5000, interval: 5 };
type Fixture = { name: string; json: Record<string, unknown> };
const fx = (name: string): Record<string, unknown> => (planMsgs.server as Fixture[]).find((f) => f.name === name)!.json;
const APP = 'C:\\Work\\App';
const SITE = 'C:\\Work\\Site';
const claude = (id: number, cwd: string) => ({ session_id: id, title: `S0${id} · Claude Code`, program: 'claude', alive: true, exit_code: null, cwd });
/** The plan as the bridge sends it on (relay.rs `plan_summary`): no file, notes, commits or history. */
const summed = (m: Record<string, unknown>): Record<string, unknown> => {
  const plan = m.plan as { phases: Array<Record<string, unknown>>; tasks: Array<Record<string, unknown>>; title?: string; dropped?: number } | undefined;
  return {
    type: 'plan', path: m.path, versions: [], ...(m.seen_at !== undefined ? { seen_at: m.seen_at } : {}),
    ...(m.error ? { error: { ...(m.error as { line?: number }).line !== undefined ? { line: (m.error as { line: number }).line } : {}, message: "the plan file can't be read now" } } : {}),
    ...(plan ? { plan: { ...(plan.title ? { title: plan.title } : {}), phases: plan.phases.map(({ goal: _g, ...p }) => p), tasks: plan.tasks.map(({ does: _d, fits: _f, after: _a, ...t }) => t), ...(plan.dropped ? { dropped: plan.dropped } : {}) } } : {}),
  };
};

function live(features = ['signals', 'plan']): { phone: Phone; t: FakeTransport } {
  const phone = createPhone({ clock: utc, now: () => Date.UTC(2026, 10, 27, 14, 0), schedule: () => () => {} });
  const t = new FakeTransport();
  phone.attach(t);
  t.deliver(welcomePhone(features));
  t.deliver({ type: 'state', restore_mode: 'tabs', retention_days: 7, tabs: [], settings: {} });
  t.deliver({ type: 'sessions', sessions: [claude(1, APP), claude(2, APP), claude(3, SITE)] });
  return { phone, t };
}
const plans = (t: FakeTransport, from = 0) => t.sent.slice(from).filter((m) => m.type === 'watch_plan' || m.type === 'unwatch_plan').map((m) => `${m.type} ${m.path}`);

let root: HTMLElement;
beforeEach(() => {
  root = document.createElement('div');
  document.body.append(root);
});
afterEach(() => {
  render(null, root);
  root.remove();
});

describe('the plans asked for', () => {
  it('one watch per project, by a session’s own folder, once; only with the feature', () => {
    const { t } = live();
    expect(plans(t)).toEqual([`watch_plan ${APP}`, `watch_plan ${SITE}`]);
    t.deliver({ type: 'sessions', sessions: [claude(1, APP), claude(2, APP), claude(3, SITE)] });
    expect(plans(t)).toHaveLength(2);
    expect(plans(live(['signals']).t)).toEqual([]);
    // Each is a read the role takes as it is (bridge_allow.json), of exactly the fixture's shape.
    const rule = new Map((allow.messages as Array<{ rule: string; json: { type: string } }>).map((m) => [m.json.type, m.rule]));
    expect([rule.get(out.watchPlan(APP).type), rule.get(out.unwatchPlan(APP).type)]).toEqual(['read', 'read']);
  });

  it('a new project’s plan when a tab starts there; the plan let go when its last tab goes', () => {
    const { t } = live();
    const from = t.sent.length;
    t.deliver({ type: 'spawned', session: claude(4, 'C:\\Work\\Notes') });
    t.deliver({ type: 'sessions', sessions: [claude(1, APP), claude(4, 'C:\\Work\\Notes')] });
    expect(plans(t, from)).toEqual(['watch_plan C:\\Work\\Notes', `unwatch_plan ${SITE}`]);
  });

  it('asked again on a new channel, and nothing sent on a dropped one', () => {
    const { phone, t } = live();
    t.drop();
    const t2 = new FakeTransport();
    phone.attach(t2);
    t2.deliver(welcomePhone(['signals', 'plan']));
    t2.deliver({ type: 'state', restore_mode: 'tabs', retention_days: 7, tabs: [], settings: {} });
    expect(plans(t2), 'not before the list').toEqual([]);
    t2.deliver({ type: 'sessions', sessions: [claude(1, APP)] });
    expect(plans(t2)).toEqual([`watch_plan ${APP}`]);
  });
});

describe('the summary', () => {
  it('the phase now and its tasks done, then what needs you, works or failed, each owner’s tab and its state', async () => {
    const { phone, t } = live();
    t.deliver({ type: 'signals', session_id: 2, title: '◐ Cache', cursor_hidden: false });
    t.deliver(summed(fx('plan_full')));
    render(<App phone={phone} />, root);
    const li = await vi.waitFor(() => root.querySelector<HTMLElement>('[data-plan]') ?? Promise.reject(new Error('no plan')), WAIT);
    expect(root.querySelector('#g-plans')!.textContent).toBe('Build plans');
    expect(li.querySelector('.plan-head')!.textContent).toBe('App · Offline reading');
    expect(li.querySelector('.plan-facts')!.textContent).toBe('Phase 1/2 Storage · 1/2 done · all phases 1/7 done');
    expect([...li.querySelectorAll('[data-task-state]')].map((x) => x.textContent)).toEqual(['Working 1.2 Cache · S02 · Working', 'Needs you 2.1 Resume · S03', 'Failed 2.3 Fidelity']);
    expect(li.textContent).toContain(`Read at ${utc(1795700000000)}`);
    // Only App has a plan: Site's none is left out, and nothing else is shown of the plan.
    expect(root.querySelectorAll('[data-plan]')).toHaveLength(1);
    expect(root.textContent).not.toContain('keeps pages');
  });

  it('a project with no plan file is left out; an unreadable file is said with its line; a plan it can’t check is said, never half-shown', async () => {
    const { phone, t } = live();
    t.deliver(summed({ ...fx('plan_none'), path: SITE }));
    render(<App phone={phone} />, root);
    await new Promise((r) => setTimeout(r, 20));
    expect(root.querySelector('[data-plan]')).toBeNull();
    t.deliver(summed(fx('plan_error')));
    const li = await vi.waitFor(() => root.querySelector<HTMLElement>('[data-plan]') ?? Promise.reject(new Error('no plan')), WAIT);
    expect(li.textContent).toContain('The plan file can’t be read now (line 12): the last good plan is shown.');
    t.deliver({ type: 'plan', path: APP, versions: [], plan: { phases: [{ id: 1, name: 'x' }], tasks: [] } });
    await vi.waitFor(() => (li.textContent!.includes('This plan could not be read.') ? true : Promise.reject(new Error(li.textContent!))), WAIT);
  });

  it('reads a plan after a change request (reopened, cancelled), the cancelled counted in neither done nor total', async () => {
    // The relay passes the states through; the PC's own checkPlan names them now (CM-B3).
    const { phone, t } = live();
    t.deliver({ type: 'plan', path: APP, versions: [], plan: { title: 'Settings page', phases: [{ id: 'S1', name: 'Settings' }], tasks: [
      { id: 'T01', phase: 'S1', name: 'Shell', state: 'done' },
      { id: 'T05', phase: 'S1', name: 'Themes UI', state: 'reopened' },
      { id: 'T06', phase: 'S1', name: 'Preview', state: 'working' },
      { id: 'T07', phase: 'S1', name: 'Font picker', state: 'cancelled' },
    ] } });
    render(<App phone={phone} />, root);
    const li = await vi.waitFor(() => root.querySelector<HTMLElement>('[data-plan]') ?? Promise.reject(new Error('no plan')), WAIT);
    expect(li.textContent).not.toContain('This plan could not be read.');
    expect(li.querySelector('.plan-facts')!.textContent).toBe('Phase 1/1 Settings · 1/3 done · all phases 1/3 done · 1 cancelled');
    expect([...li.querySelectorAll<HTMLElement>('[data-task-state]')].map((e) => e.dataset.taskState)).toEqual(['working']);
  });

  it('nothing without the feature, whatever arrives', async () => {
    const { phone, t } = live(['signals']);
    t.deliver(summed(fx('plan_full')));
    render(<App phone={phone} />, root);
    await new Promise((r) => setTimeout(r, 20));
    expect(root.querySelector('#g-plans')).toBeNull();
  });
});
