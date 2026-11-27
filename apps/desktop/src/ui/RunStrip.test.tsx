// @vitest-environment jsdom
// The run strip (the controller plan, M2.4): one line under the stage while the shown project has a
// run, drawn again only when that run changes (never for another project's run, a preset list, or
// a tick: there is no timer); Send ▸ fills the composer and only the user's Enter sends; Skip step,
// End run and the one-time retarget question each send their message on the click, and a held
// step's Send is off.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import fixtures from '../../../../crates/kaava-ipc/fixtures/playbooks_msgs.json';
import { connectRuns, type RunView } from '../runs';
import '../state/composeLogic';
import { take } from '../state/runs';
import { byRole, mount } from '../testing/render';
import { world } from '../testing/status-world';
import { LazyRunStrip } from './mount';
import { stripCounters } from './RunStrip';

const RUN = (fixtures.server.find((e) => e.name === 'run')!.json as unknown as { run: RunView }).run;
const give = (folder: string, edit: (r: RunView) => void = () => {}, id = 'r-app'): void => {
  const r = structuredClone(RUN);
  r.project = folder;
  r.run_id = id;
  edit(r);
  take(JSON.stringify({ type: 'run', run: r }));
};

let sent: Array<Record<string, unknown>>;
let unmount: (() => void) | null = null;
beforeEach(async () => {
  sent = [];
  connectRuns((m) => sent.push(m), ['playbooks']);
  await vi.dynamicImportSettled(); // the chunk starts: it watches the runs
  expect(sent).toEqual([{ type: 'watch_runs' }, { type: 'playbooks' }]);
  sent = [];
});
afterEach(() => {
  unmount?.();
  unmount = null;
  connectRuns(null, []);
});

async function setup() {
  const w = world({ App: [1, 5], Web: [2] });
  const compose: unknown[] = [];
  w.store.composer.connect((m) => compose.push(m), ['compose']);
  const m = mount(<LazyRunStrip store={w.store} actions={w.actions} />);
  unmount = m.unmount;
  return { w, root: m.root, compose };
}
const strip = async (root: HTMLElement): Promise<HTMLElement> => vi.waitFor(() => root.querySelector<HTMLElement>('.run-strip') ?? Promise.reject(new Error('no strip yet')), { timeout: 5000, interval: 5 });

describe('the run strip', () => {
  it('is not there while the shown project has no run, and nothing is loaded for it', async () => {
    const { root } = await setup();
    give('C:\\Work\\Web', undefined, 'r-web');
    await vi.dynamicImportSettled();
    expect(root.querySelector('.run-strip')).toBeNull();
  });

  it("shows the step it is at, its state with the evidence, and draws again only on its own run's changes", async () => {
    const { root } = await setup();
    give('C:\\Work\\App');
    const s = await strip(root);
    expect(s.querySelector('.rs-line')!.textContent).toContain('▸ Fix an issue');
    expect(s.querySelector('.rs-at')!.textContent).toBe('Step 2 of 3');
    expect(s.querySelector('.rs-state')!.textContent).toBe('ready: S01 ended its turn; no subagents running');
    vi.useFakeTimers();
    const n = stripCounters.strip;
    give('C:\\Work\\Web', undefined, 'r-web'); // another project's run
    give('C:\\Work\\App'); // the same run again
    take(JSON.stringify(fixtures.server.find((e) => e.name === 'playbooks')!.json)); // a preset list
    expect(stripCounters.strip - n, 'drawn for nothing of its own').toBe(0);
    give('C:\\Work\\App', (r) => ((r.steps[1].state = 'sent'), (r.steps[2].state = 'ready')));
    expect(stripCounters.strip - n, 'its own run changed: once').toBe(1);
    expect(s.querySelector('.rs-at')!.textContent).toBe('Step 3 of 3');
    expect(vi.getTimerCount(), 'no timer').toBe(0);
    vi.useRealTimers();
  });

  it('fills the composer on Send ▸, and only Enter sends, with the step\'s compose id', async () => {
    const { w, root, compose } = await setup();
    give('C:\\Work\\App');
    const s = await strip(root);
    byRole(s, 'button', 'Send ▸')[0].click();
    expect([w.store.composer.open.value, w.store.composer.text.value]).toEqual([true, 'Fix it; show the test passing.']);
    expect(compose).toEqual([]);
    expect(sent).toEqual([]);
    w.store.composer.submit();
    expect(compose).toMatchObject([{ id: 'run-0123456789ab-fix', to: [1] }]);
  });

  it('says Send anyway while waiting, and turns Send off while held', async () => {
    const { root } = await setup();
    give('C:\\Work\\App', (r) => (r.steps[1].state = 'waiting'));
    const s = await strip(root);
    expect(byRole(s, 'button', 'Send anyway')).toHaveLength(1);
    give('C:\\Work\\App', (r) => (r.steps[1].state = 'held'));
    const send = byRole(s, 'button', 'Send ▸')[0] as HTMLButtonElement;
    expect([send.disabled, s.querySelector('.rs-state')!.textContent]).toEqual([true, 'held: Release on its tab first']);
  });

  it('skips the step, ends the run, and answers the retarget question once, each on its click', async () => {
    const { root } = await setup();
    give('C:\\Work\\App');
    const s = await strip(root);
    expect(s.querySelector('.rs-ask')!.textContent).toContain('S01 was isolated into S05. Send its next step to S05 instead?');
    byRole(s, 'button', 'Send to S05')[0].click();
    byRole(s, 'button', 'Keep S01')[0].click();
    byRole(s, 'button', 'Skip step')[0].click();
    byRole(s, 'button', 'End run')[0].click();
    expect(sent).toEqual([
      { type: 'run_retarget', run_id: 'r-app', from: 1, to: 5 },
      { type: 'run_retarget', run_id: 'r-app', from: 1, to: 5, keep: true },
      { type: 'run_skip', run_id: 'r-app', step: 'fix' },
      { type: 'run_end', run_id: 'r-app' },
    ]);
    // Steps: every step with its state; a refusal of one of its actions under the line.
    byRole(s, 'button', 'Steps')[0].click();
    expect([...s.querySelectorAll('.rs-steps li')].map((li) => li.textContent)).toEqual([
      '1 · S01 · Plan first · suits /effort high · finished',
      '2 · S01 · Ask · suits /effort medium · ready: S01 ended its turn; no subagents running',
      '3 · 1 new tab · Review · suits /effort low · waiting after you approve step 2',
    ]);
    take(JSON.stringify({ type: 'run_refused', reason: 'step_done', run_id: 'r-app', step: 'fix' }));
    expect(s.querySelector('.rs-note')!.textContent).toBe('That step is done');
    take(JSON.stringify({ type: 'run_ended', run_id: 'r-app', reason: 'ended' }));
    expect(root.querySelector('.run-strip')).toBeNull();
  });
});
