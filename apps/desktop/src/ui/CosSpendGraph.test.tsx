// @vitest-environment jsdom
// Smart mode's Spend view in the Build Map's Graph view (the Chief of Staff plan, Part S, §S.4):
// loaded as its own chunk only once a lead's report carries `spend` (a `cos` message of a Smart
// supervisor); a desktop's Graph without spawns shows no Spend and loads nothing. From a real store
// with the shared fixtures (cos_msgs.json's `plan_v2` and `cos`, smart_msgs.json's `lead_spend`).
import { afterEach, describe, expect, it, vi } from 'vitest';
import fixtures from '../../../../crates/kaava-ipc/fixtures/cos_msgs.json';
import smart from '../../../../crates/kaava-ipc/fixtures/smart_msgs.json';
import type { PlanMsg } from '../plan';
import type { CosMsg } from '../state/cos';
import { mount } from '../testing/render';
import { world } from '../testing/status-world';
import { Overlays } from './mount';

let unmounts: (() => void)[] = [];
afterEach(() => {
  for (const u of unmounts) u();
  unmounts = [];
  vi.useRealTimers();
});

const PLAN = fixtures.server.find((e) => e.name === 'plan_v2')!.json as unknown as PlanMsg;
const COS = fixtures.server.find((e) => e.name === 'cos')!.json as unknown as CosMsg;

async function graphWith(cos: CosMsg): Promise<{ root: HTMLElement; send: ReturnType<typeof vi.fn> }> {
  vi.useFakeTimers({ toFake: ['Date'] });
  vi.setSystemTime(COS.cos.at as number);
  const w = world({ App: [1, 2, 3] });
  const send = vi.fn();
  const features = ['plan', 'cos', 'compose'];
  w.store.plans.connect(send, features);
  w.store.cos.connect(send, features);
  w.store.composer.connect(vi.fn(), features);
  w.store.plans.sync(w.store.projects.value);
  const m = mount(<Overlays store={w.store} actions={w.actions} />);
  unmounts.push(m.unmount);
  w.store.plans.take({ ...PLAN, path: 'C:\\Work\\App' });
  w.store.plans.openMap(w.key('App'));
  await vi.waitFor(() => m.root.querySelector('[data-graph]') ?? Promise.reject(new Error('no graph yet')), { timeout: 5000, interval: 5 });
  w.store.cos.take(cos);
  await vi.dynamicImportSettled();
  return { root: m.root, send };
}

describe('the Spend view in the Graph', () => {
  it("shows a lead's spend once its report carries one", async () => {
    const cos = structuredClone(COS) as unknown as { cos: { goals: Array<{ reports: Array<Record<string, unknown>> }> } };
    cos.cos.goals[0].reports[0].spend = smart.lead_spend;
    const { root, send } = await graphWith(cos as unknown as CosMsg);
    const spend = await vi.waitFor(() => root.querySelector<HTMLElement>('[data-spend]') ?? Promise.reject(new Error('no spend yet')), { timeout: 5000, interval: 5 });
    expect(spend.textContent).toContain('est. 410k tokens · 9 agents: 3 haiku / 4 sonnet / 2 opus · 2 retried');
    expect(send.mock.calls.map((c) => c[0].type).filter((t) => t !== 'watch_cos' && t !== 'watch_plan')).toEqual([]);
  });

  it('shows no Spend without spawns', async () => {
    const { root } = await graphWith(COS);
    expect(root.querySelector('[data-graph]')).not.toBeNull();
    expect(root.querySelector('[data-spend]')).toBeNull();
  });
});
