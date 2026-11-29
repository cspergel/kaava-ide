// @vitest-environment jsdom
// The Build Map's Graph view after change requests (docs/plans/2026-11-29-change-requests-and-
// mockups.md, §2.4; CM-B3), from a real store with the contract's `plan_changes`: the reopened
// tickets in Ready or Blocked with their mark, the cancelled ones only in the collapsed Cancelled row
// (struck through, with the reason), "waits on cancelled T07", the design pass's look tag; and the
// phases board's counts leave the cancelled out.
import { afterEach, describe, expect, it, vi } from 'vitest';
import fixtures from '../../../../crates/kaava-ipc/fixtures/cos_change_msgs.json';
import type { PlanMsg } from '../plan';
import { mount } from '../testing/render';
import { world } from '../testing/status-world';
import { Overlays } from './mount';

let unmounts: (() => void)[] = [];
afterEach(() => {
  for (const u of unmounts) u();
  unmounts = [];
});

const PLAN = fixtures.server.find((e) => e.name === 'plan_changes')!.json as unknown as PlanMsg;
const until = <T,>(get: () => T | null | undefined | false, what: string): Promise<T> =>
  vi.waitFor(() => get() || Promise.reject(new Error(`no ${what} yet`)), { timeout: 5000, interval: 5 }) as Promise<T>;

async function open(features = ['plan', 'cos', 'compose']): Promise<HTMLElement> {
  const w = world({ App: [1, 2] });
  const send = vi.fn();
  w.store.plans.connect(send, features);
  w.store.cos.connect(send, features);
  w.store.composer.connect(vi.fn(), features);
  w.store.plans.sync(w.store.projects.value);
  const m = mount(<Overlays store={w.store} actions={w.actions} />);
  unmounts.push(m.unmount);
  w.store.plans.take({ ...PLAN, path: 'C:\\Work\\App' });
  w.store.plans.openMap(w.key('App'));
  return m.root;
}

describe('the Graph after a change request', () => {
  it('shows reopened tickets with their mark, cancelled ones only in the Cancelled row, and who waits on one', async () => {
    const root = await open();
    const g = await until(() => root.querySelector<HTMLElement>('[data-graph]'), 'graph');
    const col = (id: string) => [...g.querySelectorAll<HTMLElement>(`[data-col="${id}"] [data-task]`)].map((t) => t.dataset.task);
    expect(col('ready')).toEqual(['T05', 'T09', 'T10']);
    expect(col('blocked')).toEqual(['T06', 'T08', 'T11', 'T12']);
    expect(col('merged')).toEqual(['T01']);
    expect(g.querySelector('[data-task="T05"] [data-marks]')!.textContent).toBe('↺ reopened · C1');
    expect(g.querySelector('[data-task="T08"] [data-marks]')!.textContent).toBe('waits on cancelled T07');
    expect(g.querySelector('[data-task="T12"] [data-marks]')!.textContent).toBe('look · themes');
    const row = await until(() => g.querySelector<HTMLDetailsElement>('[data-cancelled]'), 'cancelled row');
    expect(row.open).toBe(false);
    expect(row.querySelector('summary')!.textContent).toBe('Cancelled (2)');
    expect([...row.querySelectorAll('li')].map((l) => l.textContent)).toEqual(['T04 Theme store · re-split (C1)', 'T07 Font picker · font picker dropped (C1)']);
    expect(row.querySelector('s')!.textContent).toBe('T04 Theme store');
    expect(g.querySelector('[data-task="T07"]')).toBeNull();
    expect(g.textContent).toContain("T09 names change C9, which the plan's changes don't list");
  });

  it("a reopened ticket's detail keeps its old merge as evidence", async () => {
    const root = await open();
    const g = await until(() => root.querySelector<HTMLElement>('[data-graph]'), 'graph');
    g.querySelector<HTMLButtonElement>('[data-task="T05"]')!.click();
    const d = await until(() => root.querySelector<HTMLElement>('[aria-label="Ticket T05"]'), 'detail');
    expect(d.textContent).toContain('merged a1b2c3d before C1');
    expect(d.textContent).toContain('↺ reopened · C1');
  });
});
