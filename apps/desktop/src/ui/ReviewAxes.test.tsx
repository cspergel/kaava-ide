// @vitest-environment jsdom
// The review card's two axes for a Chief of Staff lead (ui/ReviewAxes.tsx; the plan, §2.6), with the
// shared fixture (cos_msgs.json's `cos`, `plan_v2`): Standards | Spec side by side, never merged, each
// finding in its reviewer's order; a block that didn't parse said, nothing guessed; Kaava's citation
// check; Fix the findings fills the composer only; only on the lead's card; watched while it shows.
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { afterEach, describe, expect, it, vi } from 'vitest';
import changeFixtures from '../../../../crates/kaava-ipc/fixtures/cos_change_msgs.json';
import fixtures from '../../../../crates/kaava-ipc/fixtures/cos_msgs.json';
import type { PlanMsg } from '../plan';
import type { CosMsg } from '../state/cos';
import { mount } from '../testing/render';
import { world, type World } from '../testing/status-world';
import { ReviewAxes } from './ReviewAxes';

const PLAN = fixtures.server.find((e) => e.name === 'plan_v2')!.json as unknown as PlanMsg;
const COS = fixtures.server.find((e) => e.name === 'cos')!.json as unknown as CosMsg;

let unmount: (() => void) | null = null;
afterEach(() => {
  unmount?.();
  unmount = null;
});

function setup(lead: boolean): { w: World; root: HTMLElement; send: ReturnType<typeof vi.fn>; compose: ReturnType<typeof vi.fn> } {
  const w = world({ App: [1, 2] });
  const send = vi.fn();
  const compose = vi.fn();
  w.store.plans.connect(send, ['plan', 'cos']);
  w.store.plans.sync(w.store.projects.value);
  w.store.plans.take({ ...PLAN, path: 'C:\\Work\\App' });
  w.store.cos.connect(send, ['cos']);
  w.store.composer.connect(compose, ['compose']);
  if (lead) w.store.cos.setLeads(w.key('App'), [{ lead: 'kaava-lead', session_id: 1 }]);
  const facts = w.store.sessions.value[0];
  const m = mount(<ReviewAxes store={w.store} facts={facts} />);
  unmount = m.unmount;
  return { w, root: m.root, send, compose };
}

describe("the lead's review card", () => {
  it('shows Standards | Spec side by side, in the reviewers’ order, with Kaava’s check', async () => {
    const { w, root, send, compose } = setup(true);
    expect(send.mock.calls.map((c) => c[0])).toContainEqual({ type: 'watch_cos', project: 'C:\\Work\\App', leads: [{ lead: 'kaava-lead', session_id: 1 }] });
    w.store.cos.take(COS);
    const axes = await vi.waitFor(() => root.querySelector('.rv-axes') ?? Promise.reject(new Error('no axes')));
    const [std, spec] = [...axes.querySelectorAll<HTMLElement>('.rv-axis')];
    expect([std.dataset.axis, spec.dataset.axis]).toEqual(['standards', 'spec']);
    // In the reviewer's order (high, then low), never re-ranked or merged into one list.
    expect([...std.querySelectorAll('li')].map((l) => l.textContent)).toEqual(['high · unwrap on a file read.src/cache.rs:40', 'low · A helper name says nothing.']);
    expect(std.textContent).toContain('Two findings; one blocks.');
    expect(std.querySelector('[data-kaava]')!.textContent).toBe("Kaava's check: 1 of 2 reports cite the pack; T02 cites none");
    expect(spec.querySelectorAll('li')).toHaveLength(0);
    expect(spec.textContent).toBe('SpecNo review block read (line 12): no ```kaava-review block');
    [...root.querySelectorAll('button')].find((b) => b.textContent === 'Fix the findings')!.click();
    expect(w.store.composer.text.value).toBe('Fix the findings in docs/cos/offline-reading/reviews/standards.md in one fresh implementer, as implement-spec does; then report.');
    expect([...w.store.composer.to.value]).toEqual([1]);
    expect(compose).not.toHaveBeenCalled();
  });

  // E2E run 3: each finding wrapped one letter per line: `.rv-list li` is a grid whose first column
  // is 10px, and a finding had a single child, its text, in that column. Each now has its mark first.
  it('lays each finding out as the list grid expects: its mark, then its text', async () => {
    const { w, root } = setup(true);
    w.store.cos.take(COS);
    const axes = await vi.waitFor(() => root.querySelector('.rv-axes') ?? Promise.reject(new Error('no axes')));
    const items = [...axes.querySelectorAll('.rv-list li')];
    expect(items.length).toBeGreaterThan(0);
    for (const li of items) expect([...li.children].map((c) => c.className)).toEqual(['rv-sev', 'rv-what']);
    const css = readFileSync(path.join(path.dirname(fileURLToPath(import.meta.url)), 'review.css'), 'utf8');
    expect(css).toContain('.rail .review .rv-list li { display: grid; grid-template-columns: 10px minmax(0, 1fr);');
    expect(css).toMatch(/\.rail \.review \.rv-sev \{[^}]*var\(--k-/);
  });

  it("is not on another tab's card, and watches nothing there", () => {
    const { root, send } = setup(false);
    expect(root.querySelector('.rv-axes')).toBeNull();
    expect(send.mock.calls.map((c) => c[0]).filter((m) => m.type === 'watch_cos')).toEqual([]);
  });
});

describe("the lead's review card: the Look row (the change-requests plan, §2.6; CM-B4)", () => {
  it('adds the Look row, its own row under the two columns, once the Spec review has a look list; none without', async () => {
    const { w, root } = setup(true);
    w.store.cos.take(COS);
    await vi.waitFor(() => root.querySelector('.rv-axes') ?? Promise.reject(new Error('no axes')));
    await new Promise((r) => setTimeout(r, 20));
    expect(root.querySelector('[data-look]')).toBeNull();
    const cos = (changeFixtures.server.find((e) => e.name === 'cos_changes')!.json as unknown as CosMsg).cos;
    w.store.cos.take({ type: 'cos', cos: { ...cos, goals: (cos.goals as Record<string, unknown>[]).map((g) => ({ ...g, slug: 'offline-reading' })) } } as CosMsg);
    const look = await vi.waitFor(() => root.querySelector<HTMLElement>('[data-look]') ?? Promise.reject(new Error('no look row')));
    expect(look.parentElement!.querySelector('.rv-axes')).not.toBeNull();
    expect(look.closest('.rv-axes')).toBeNull(); // never merged into either column
    expect(look.querySelector('[data-screen="themes"] summary')!.textContent).toBe('Look 4.0 · Usability 3.7 · Feasibility 3.8 (judged)');
  });
});
