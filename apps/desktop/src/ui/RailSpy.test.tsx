// @vitest-environment jsdom
// The rail shows the Spy (the Spy plan, Task 5): each terminal's children under its card, a row per
// child with its state's glyph and word, name, last call, count and start (a clock time, no timer);
// finished ones folded after the third, lost ones in one line, nested ones indented; the card's
// own line (its tool now, "Subagents 2 of 3 done"); a child that did not change is not rendered
// again; a row opens its detail over the rail only. From a real store and status model.
import { batch } from '@preact/signals';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { spyPlace, type SpyChild, type SpyInfo } from '../spy';
import { childrenOf, leadOf, sameLead } from '../spyFeed';
import { mount } from '../testing/render';
import { waiting, working, world, type World } from '../testing/status-world';
import { LISTED_MAX, Rail, railCounters } from './Rail';
import { SpyDetail } from './SpyDetail';

let unmount: (() => void) | null = null;
afterEach(() => {
  unmount?.();
  unmount = null;
  vi.useRealTimers();
});

function rail(w: World): HTMLElement {
  const m = mount(<Rail store={w.store} actions={w.actions} />);
  unmount = m.unmount;
  return m.root;
}

const T0 = new Date(2026, 10, 25, 14, 2).getTime();

function kid(id: string, state: SpyChild['state'], extra: Partial<SpyChild> = {}): SpyChild {
  return { id, kind: 'subagent', name: `Job ${id}`, state, started_at: T0, tools: 3, depth: 1, ...extra };
}

function info(children: SpyChild[], extra: Partial<SpyInfo> = {}): SpyInfo {
  return { lead: { tools: 0 }, children, folded: { done: 0, failed: 0, lost: 0 }, ...extra };
}

/** What main.ts does with a `spy` for session `id` (an unchanged lead keeps its object). */
function spy(w: World, id: number, s: SpyInfo): void {
  const lead = leadOf(s);
  const old = w.store.spy.peek().get(id);
  batch(() => {
    w.store.children.value = new Map([...w.store.children.peek(), [id, childrenOf(s, w.store.children.peek().get(id))]]);
    w.store.spy.value = new Map([...w.store.spy.peek(), [id, old && sameLead(old, lead) ? old : lead]]);
  });
}

const rows = (root: HTMLElement): HTMLElement[] => [...root.querySelectorAll<HTMLElement>('.kids li.kid')];
const cardOf = (root: HTMLElement, id: number): HTMLElement => root.querySelector<HTMLElement>(`[data-session-card="${id}"]`)!;

describe('the rail with the Spy', () => {
  it("lists each child with its state's glyph and word, its name, last call, count and start", () => {
    const w = world({ Alpha: [1] });
    const root = rail(w);
    spy(w, 1, info([
      kid('w', 'working', { last_tool: { name: 'Edit', target: 'src/reader/progress.ts', since: T0 } }),
      kid('d', 'done'),
      kid('f', 'failed'),
      kid('u', 'unknown', { tools: 1 }),
    ]));
    const r = rows(root);
    expect(r.map((x) => x.dataset.state)).toEqual(['working', 'done', 'failed', 'unknown']);
    expect(r.map((x) => x.querySelector('.st')!.className)).toEqual(['st st-working', 'st st-done', 'st st-error', 'st st-idle']);
    expect(r.map((x) => x.querySelector('.word')!.textContent)).toEqual(['Working', 'Done', 'Failed', 'Unknown']);
    const first = r[0];
    expect(first.querySelector('.name')!.textContent).toBe('Job w');
    expect(first.querySelector('.what')!.textContent).toBe('Editing `src/reader/progress.ts`');
    expect(first.querySelector('.calls')!.textContent).toBe('3 tool calls');
    expect(r[3].querySelector('.calls')!.textContent).toBe('1 tool call');
    expect(first.querySelector('.since')!.textContent).toMatch(/^since \d\d:\d\d/);
    // Honest: no percentage, no bar.
    expect(root.textContent).not.toMatch(/%/);
    expect(root.querySelector('progress, [role="progressbar"]')).toBeNull();
  });

  it('folds finished children after the third into "N done" (and the supervisor\'s folded ones), lost ones into one line', () => {
    const w = world({ Alpha: [1] });
    const root = rail(w);
    spy(w, 1, info([kid('a', 'done'), kid('b', 'done'), kid('c', 'done'), kid('d', 'done'), kid('e', 'done'), kid('x', 'working'), kid('l1', 'lost'), kid('l2', 'lost')], { folded: { done: 4, failed: 0, lost: 1 } }));
    expect(rows(root).map((x) => x.dataset.kid)).toEqual(['c', 'd', 'e', 'x']);
    const folds = [...root.querySelectorAll<HTMLButtonElement>('.kids .fold button')];
    expect(folds.map((b) => b.textContent)).toEqual(['6 done', '3 lost when the session ended']);
    folds[0].click();
    expect(rows(root).map((x) => x.dataset.kid)).toEqual(['a', 'b', 'c', 'd', 'e', 'x']);
    root.querySelectorAll<HTMLButtonElement>('.kids .fold button')[1].click();
    expect(rows(root).map((x) => x.dataset.kid)).toContain('l2');
  });

  // SM1's K6 (2026-11-29): 3 Smart leads with 40 subagents each put 2 552 nodes in the chrome
  // (826 with 4 each). Past LISTED_MAX rows a lead's children fold into "+ N more"; the card's
  // line still counts them all.
  it('lists at most LISTED_MAX children a lead, the rest in "+ N more": the DOM stays bounded at 40', () => {
    const many = (n: number): SpyChild[] => Array.from({ length: n }, (_, k) => kid(`k${k}`, 'working', { last_tool: { name: 'Read', target: `src/f${k}.ts`, since: T0 } }));
    const nodes = (n: number): number => {
      const w = world({ Alpha: [1, 2, 3] });
      const root = rail(w);
      for (const id of [1, 2, 3]) spy(w, id, info(many(n)));
      const count = root.querySelectorAll('*').length;
      unmount?.();
      unmount = null;
      return count;
    };
    const four = nodes(4);
    const forty = nodes(40);
    expect(forty - four, `${four} nodes with 4 a lead, ${forty} with 40`).toBeLessThanOrEqual(3 * 20);
    const w = world({ Alpha: [1] });
    const root = rail(w);
    spy(w, 1, info(many(40)));
    expect(rows(root)).toHaveLength(LISTED_MAX);
    const more = root.querySelector<HTMLButtonElement>('.kids .fold button')!;
    expect(more.textContent).toBe(`+ ${40 - LISTED_MAX} more`);
    expect(cardOf(root, 1).querySelector('.row3')!.textContent).toBe('Subagents 0 of 40 done');
    more.click();
    expect(rows(root)).toHaveLength(40);
    root.querySelector<HTMLButtonElement>('.kids .fold button')!.click();
    expect(rows(root)).toHaveLength(LISTED_MAX);
  });

  it('indents a nested child a step', () => {
    const w = world({ Alpha: [1] });
    const root = rail(w);
    spy(w, 1, info([kid('p', 'working'), kid('k', 'working', { depth: 2, parent: 'p' })]));
    const [p, k] = rows(root);
    expect(p.dataset.depth).toBeUndefined();
    expect(k.dataset.depth).toBe('2');
  });

  it("gives the terminal's card one line: its tool now and its subagents counted; Waiting only while it says Needs you", () => {
    const w = world({ Alpha: [1] });
    const root = rail(w);
    const tool = { name: 'PowerShell', target: 'pnpm test', since: T0, waiting: 'permission prompt' };
    spy(w, 1, info([kid('a', 'done'), kid('b', 'done'), kid('c', 'working')], { lead: { tool, tools: 4 } }));
    w.feed(working(1));
    const line = () => cardOf(root, 1).querySelector('.row3')?.textContent;
    expect(line()).toBe('Running `pnpm test` · Subagents 2 of 3 done');
    w.feed(waiting(1));
    expect(line()).toBe('Waiting: permission prompt · Subagents 2 of 3 done');
    // The Spy explains a Needs you; it never raises one.
    w.feed(working(1));
    expect(cardOf(root, 1).classList.contains('needs')).toBe(false);
    expect(cardOf(root, 1).textContent).toContain('Working');
  });

  // Gate A1: a call that ends must not take the line away (the card would change height, and every
  // card under it move, on each of the session's calls).
  it("keeps the card's Spy line, empty, while the session has no call now and no subagents", () => {
    const w = world({ Alpha: [1] });
    const root = rail(w);
    expect(cardOf(root, 1).querySelector('.row3')).toBeNull();
    spy(w, 1, info([], { lead: { tool: { name: 'Bash', target: 'ls', since: T0 }, tools: 1 } }));
    const row = cardOf(root, 1).querySelector<HTMLElement>('.row3');
    expect(row?.textContent).toBe('Running `ls`');
    expect(row?.title).toBe('Running `ls`');
    spy(w, 1, info([], { lead: { tools: 1 } }));
    expect(cardOf(root, 1).querySelector('.row3')).toBe(row);
    expect(row!.textContent).toBe('');
  });

  it('a child that did not change is not rendered again', () => {
    const w = world({ Alpha: [1] });
    const root = rail(w);
    spy(w, 1, info([kid('a', 'working'), kid('b', 'working'), kid('c', 'working')]));
    expect(rows(root)).toHaveLength(3);
    const before = railCounters.kid;
    spy(w, 1, info([kid('a', 'working'), kid('b', 'working', { tools: 4 }), kid('c', 'working')]));
    expect(railCounters.kid - before).toBe(1);
    expect(rows(root)[1].querySelector('.calls')!.textContent).toBe('4 tool calls');
  });

  // Gate A1: the rail's cost per Spy message. Another terminal's update, or one that changed
  // nothing, renders no card; a terminal's own renders its own card only.
  it("renders only the card whose terminal's Spy changed", () => {
    const w = world({ Alpha: [1, 2, 3] });
    const root = rail(w);
    spy(w, 1, info([kid('a', 'working')]));
    spy(w, 2, info([kid('b', 'working')], { lead: { tools: 2 } }));
    expect(rows(root)).toHaveLength(2);
    const cards = railCounters.card;
    spy(w, 2, info([kid('b', 'working', { tools: 5 })], { lead: { tools: 3 } }));
    expect(railCounters.card - cards, "session 2's update").toBe(1);
    const again = railCounters.card;
    spy(w, 1, info([kid('a', 'working')]));
    spy(w, 2, info([kid('b', 'working', { tools: 5 })], { lead: { tools: 3 } }));
    expect(railCounters.card - again, 'updates that changed nothing').toBe(0);
    expect(cardOf(root, 2).parentElement!.querySelector('.calls')!.textContent).toBe('5 tool calls');
  });

  it('arms no timer: a start is a clock time, never a ticking duration', () => {
    vi.useFakeTimers();
    const w = world({ Alpha: [1] });
    const root = rail(w);
    spy(w, 1, info([kid('a', 'working')], { lead: { tools: 1, tool: { name: 'Bash', target: 'sleep 9', since: T0 } } }));
    vi.advanceTimersByTime(5000);
    const since = rows(root)[0].querySelector('.since')!.textContent;
    const renders = railCounters.kid;
    vi.advanceTimersByTime(5 * 60_000);
    expect(vi.getTimerCount()).toBe(0);
    expect(rows(root)[0].querySelector('.since')!.textContent).toBe(since);
    expect(railCounters.kid).toBe(renders);
  });

  it("a row's click shows its terminal and opens its detail over the rail, asking for its calls", () => {
    const w = world({ Alpha: [1, 2] });
    const root = rail(w);
    spy(w, 2, info([kid('a', 'working')]));
    rows(root)[0].querySelector('button')!.click();
    expect(w.actions.activate).toHaveBeenCalledWith(2);
    expect(w.actions.spyDetail).toHaveBeenCalledWith(2, 'a');
    expect(w.store.overlay.value).toMatchObject({ kind: 'spy', session: 2, child: 'a' });
  });
});

describe('the detail popover', () => {
  it('stays inside the rail, wherever the row is: never over the terminal', () => {
    const r = { left: 960, right: 1260, top: 100, bottom: 800 };
    for (const row of [{ top: 120, bottom: 150 }, { top: 700, bottom: 790 }, { top: 0, bottom: 5 }]) {
      const at = spyPlace(row, r, 284, 320);
      expect(at.left).toBeGreaterThanOrEqual(r.left);
      expect(at.left + at.width).toBeLessThanOrEqual(r.right);
      expect(at.top).toBeGreaterThanOrEqual(r.top);
      expect(at.top + 320).toBeLessThanOrEqual(r.bottom);
    }
    // A narrow rail: narrower popover, still inside.
    const thin = spyPlace({ top: 120, bottom: 150 }, { left: 1000, right: 1200, top: 0, bottom: 900 }, 284, 320);
    expect(thin.left + thin.width).toBeLessThanOrEqual(1200);
  });

  it("lists the child's last calls once they come, with its type, model and branch", () => {
    const w = world({ Alpha: [1] });
    spy(w, 1, info([kid('a', 'working', { agent_type: 'Explore', model: 'claude-opus-5-5', branch: 'worktree-agent-a' })]));
    const anchor = { top: 200, bottom: 230, left: 980, right: 1240 };
    const railBox = { top: 60, bottom: 800, left: 960, right: 1260 };
    const m = mount(<SpyDetail store={w.store} anchor={anchor} rail={railBox} session={1} child="a" onClose={() => {}} />);
    unmount = m.unmount;
    const pop = document.querySelector<HTMLElement>('.spypop')!;
    expect(pop.textContent).toContain('Reading…');
    expect(parseFloat(pop.style.left)).toBeGreaterThanOrEqual(railBox.left);
    expect([...pop.querySelectorAll('dd')].map((d) => d.textContent)).toEqual(['Explore', 'claude-opus-5-5', 'worktree-agent-a', expect.stringMatching(/\d\d:\d\d/)]);
    w.store.spyDetail.value = { session: 1, child: 'a', tools: [{ name: 'Read', target: 'C:\\w\\a.ts', since: T0 }, { name: 'Bash', target: 'cargo test', since: T0 }] };
    expect([...pop.querySelectorAll('.spy-tools .what')].map((x) => x.textContent)).toEqual(['Reading `C:\\w\\a.ts`', 'Running `cargo test`']);
  });
});
