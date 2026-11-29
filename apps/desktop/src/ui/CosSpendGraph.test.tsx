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

  // E2E run 4: a Smart main lead (a flat tree, its team approved and loaded with no Save) had no
  // budget chip and no allowlist flag: its report is "kaava-lead", its node the team's own lead.
  it("gives a Smart main lead its budget chip and allowlist flag, from the approved team", async () => {
    const { runsLink } = await import('../runs');
    const team = { name: 'Chief of Staff · g', lead: { label: 'Chief of Staff', subagents: [], tab: true, models: 'smart' as const, budget: 500_000, allowed: ['haiku', 'sonnet'] }, teams: [], limits: { total: 4, parallel: 2 }, agent_files: true };
    runsLink.playbooks.value = [{ id: 'p-old', name: 'old', steps: [], builtin: false, updated: 1, project: 'C:\\Work\\App', team: { ...team, lead: { label: 'Chief of Staff', subagents: [], tab: true } } }];
    runsLink.approved.value = { folder: 'C:\\Work\\App', spec: team, at: 2 };
    try {
      for (const [tokens, mark] of [[400_000, 'warn'], [500_000, 'over'], [399_999, 'ok']] as const) {
        const cos = structuredClone(COS) as unknown as { cos: { goals: Array<{ reports: Array<Record<string, unknown>> }> } };
        cos.cos.goals[0].reports = [{ ...cos.cos.goals[0].reports[0], lead: 'kaava-lead', spend: { ...smart.lead_spend, tokens } }];
        const { root, send } = await graphWith(cos as unknown as CosMsg);
        const li = await vi.waitFor(() => root.querySelector<HTMLElement>('[data-spend] li') ?? Promise.reject(new Error('no spend yet')), { timeout: 5000, interval: 5 });
        expect(li.querySelector('[data-mark]')?.getAttribute('data-mark'), li.textContent ?? '').toBe(mark);
        expect(li.textContent).toContain('of 500k tokens');
        expect(li.textContent).toContain('kaava-lead used opus; allowed: haiku, sonnet');
        const wrap = [...li.querySelectorAll('button')].find((b) => b.textContent === 'Ask the lead to wrap up');
        expect(!!wrap, `wrap up at ${mark}`).toBe(mark === 'over');
        wrap?.click();
        expect(send.mock.calls.map((c) => c[0].type), 'a fill only: nothing sent').not.toContain('compose');
        for (const u of unmounts) u();
        unmounts = [];
      }
    } finally {
      runsLink.playbooks.value = [];
      runsLink.approved.value = null;
    }
  });

  it('shows no Spend without spawns', async () => {
    const { root } = await graphWith(COS);
    expect(root.querySelector('[data-graph]')).not.toBeNull();
    expect(root.querySelector('[data-spend]')).toBeNull();
  });
});
