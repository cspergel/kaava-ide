// @vitest-environment jsdom
// The alert surfaces (plan Task 7, DESIGN §7): the pill, the bell, the toast and the attention
// queue, from a real store and status model. The focus contract and Open session's pause /
// resume are checked with the real main.ts in shell.test.ts.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { mount } from '../testing/render';
import { waiting, working, world, type World } from '../testing/status-world';
import { Header, TopBar } from './Header';
import { Overlays } from './mount';

let unmount: (() => void) | null = null;
beforeEach(() => {
  vi.useFakeTimers();
  vi.setSystemTime(new Date('2026-11-24T14:05:00'));
});
afterEach(() => {
  unmount?.();
  unmount = null;
  vi.useRealTimers();
});

/** The top bar, the header and the overlay layer, as the app mounts them. */
function chrome(w: World): HTMLElement {
  const m = mount(
    <>
      <div id="topbar">
        <TopBar store={w.store} actions={w.actions} />
      </div>
      <div id="header">
        <Header store={w.store} actions={w.actions} />
      </div>
      <div id="overlays">
        <Overlays store={w.store} actions={w.actions} />
      </div>
    </>,
  );
  unmount = m.unmount;
  return m.root;
}

const $ = <T extends HTMLElement = HTMLElement>(root: ParentNode, sel: string): T | null => root.querySelector<T>(sel);
const text = (el: Element | null): string => (el?.textContent ?? '').replace(/\s+/g, ' ').trim();
const pill = (root: HTMLElement): HTMLButtonElement | null => $(root, '.pill');
const bell = (root: HTMLElement): HTMLButtonElement => $(root, '.bell')!;
const toast = (root: HTMLElement): HTMLElement | null => $(root, '.toast');
const queue = (root: HTMLElement): HTMLElement | null => $(root, '[role="dialog"][aria-label="Attention"]');
const group = (root: HTMLElement, name: string): HTMLElement | null => $(root, `section[aria-label="${name}"]`);
const button = (root: ParentNode, name: string): HTMLButtonElement => {
  const b = [...root.querySelectorAll<HTMLButtonElement>('button')].find((x) => text(x) === name);
  if (!b) throw new Error(`no button ${name}`);
  return b;
};
/** Lets the store's publish timer (250 ms, re-armed once by a trailing publish) run out: only the chrome's own timers are then left. */
const settle = (): void => {
  vi.advanceTimersByTime(1_000);
};

describe('the status pill', () => {
  it('lists every non-zero count in precedence order, across projects, and is absent at all zero', () => {
    const w = world({ Home: [1], A: [2, 3, 4], B: [5, 6, 7, 8] });
    const root = chrome(w);
    expect(pill(root), 'all zero').toBeNull();
    w.feed(working(5));
    expect(text(pill(root))).toBe('1 working');
    w.feed({ type: 'exited', session: 4, code: 0 });
    expect(text(pill(root))).toBe('1 done · 1 working');
    w.feed({ type: 'exited', session: 6, code: 9 });
    expect(text(pill(root))).toBe('1 failed · 1 done · 1 working');
    w.feed(working(2), waiting(2));
    expect(text(pill(root))).toBe('1 needs you · 1 failed · 1 done · 1 working');
    w.feed(working(7), waiting(7));
    expect(text(pill(root))).toBe('2 need you · 1 failed · 1 done · 1 working');
    expect(pill(root)!.getAttribute('aria-label')).toBe('Attention: 2 need you · 1 failed · 1 done · 1 working');
    w.feed({ type: 'markAllSeen' }, { type: 'signals', session: 5, signals: { title: '✳ done', cursorHidden: false } });
    expect(text(pill(root)), 'Done and Failed seen; the Working turn ended (a new Done)').toBe('2 need you · 1 done');
    w.feed({ type: 'inputSent', session: 2 }, { type: 'inputSent', session: 7 }, { type: 'visited', project: w.key('B') });
    expect(pill(root), 'answered and seen: all zero again').toBeNull();
  });

  it('plays the ring on a new Needs you: a new glyph element each arrival, none before', () => {
    const w = world({ Home: [1], A: [2, 3] });
    const root = chrome(w);
    w.feed(working(2));
    expect($(root, '.pill .arrive')).toBeNull();
    w.feed(waiting(2));
    const first = $(root, '.pill .st-attention.arrive');
    expect(first).not.toBeNull();
    w.feed({ type: 'exited', session: 3, code: 0 });
    expect($(root, '.pill .st-attention'), 'no new Needs you: the same element').toBe(first);
    w.feed({ type: 'inputSent', session: 2 }, working(2));
    w.feed(waiting(2));
    expect($(root, '.pill .st-attention.arrive')).not.toBe(first);
  });
});

describe('the bell', () => {
  it('counts Needs you only', () => {
    const w = world({ Home: [1], A: [2, 3, 4] });
    const root = chrome(w);
    w.feed({ type: 'exited', session: 3, code: 0 }, { type: 'exited', session: 4, code: 1 });
    expect($(bell(root), '.badge'), 'Done and Failed are not counted').toBeNull();
    expect(bell(root).getAttribute('aria-label')).toBe('Attention: nothing needs you');
    w.feed(working(2), waiting(2));
    expect(text($(bell(root), '.badge'))).toBe('1');
    expect(bell(root).getAttribute('aria-label')).toBe('Attention: 1 needs you');
  });
});

describe('the toast', () => {
  it('a Done toast folds into the bell after 8 s, and leaves no timer pending', () => {
    const w = world({ Home: [1], A: [2] });
    const root = chrome(w);
    settle();
    w.feed({ type: 'exited', session: 2, code: 0 });
    expect(text($(toast(root)!, 'b'))).toBe('A · S02 · Claude finished');
    expect($(root, '.toast-region')!.getAttribute('role')).toBe('status');
    vi.advanceTimersByTime(7_999);
    expect(toast(root)).not.toBeNull();
    vi.advanceTimersByTime(1);
    expect(toast(root)).toBeNull();
    settle();
    expect(vi.getTimerCount()).toBe(0);
    expect(w.store.status.peek().queue.finished.map((i) => i.session), 'still in the queue').toEqual([2]);
  });

  it('a Needs you toast stays (60 s later it is there), with no timer for it', () => {
    const w = world({ Home: [1], A: [2] });
    const root = chrome(w);
    w.feed(working(2), waiting(2));
    settle();
    expect(vi.getTimerCount(), 'nothing armed for a Needs you toast').toBe(0);
    vi.advanceTimersByTime(60_000);
    expect(text($(toast(root)!, 'b'))).toBe('A · S02 · Claude needs you');
    expect(text($(toast(root)!, 'small'))).toBe('Waiting for you: Fixing the build');
  });

  it('Later puts a Done toast away at once and clears its timer; the item stays in the queue', () => {
    const w = world({ Home: [1], A: [2] });
    const root = chrome(w);
    w.feed({ type: 'exited', session: 2, code: 0 });
    button(toast(root)!, 'Later').click();
    expect(toast(root)).toBeNull();
    settle();
    expect(vi.getTimerCount()).toBe(0);
    expect(w.store.status.peek().queue.finished).toHaveLength(1);
  });

  it('one at a time, with a count of the rest; Needs you first', () => {
    const w = world({ Home: [1], A: [2, 3, 4] });
    const root = chrome(w);
    w.feed({ type: 'exited', session: 3, code: 0 }, working(2), waiting(2), { type: 'exited', session: 4, code: 5 });
    expect(root.querySelectorAll('.toast')).toHaveLength(1);
    expect(text($(toast(root)!, 'b'))).toBe('A · S02 · Claude needs you');
    expect(text($(toast(root)!, '.more'))).toBe('+2 more');
  });

  it('View opens the queue at its item', () => {
    const w = world({ Home: [1], A: [2] });
    const root = chrome(w);
    w.feed({ type: 'exited', session: 2, code: 3 });
    button(toast(root)!, 'View').click();
    expect(queue(root)).not.toBeNull();
    const item = $(queue(root)!, '[data-session="2"]')!;
    expect(document.activeElement).toBe(button(item, 'Open session'));
  });
});

describe('the attention queue', () => {
  it('opens from the bell or the pill with focus inside; Esc closes it and gives the keyboard to the terminal', () => {
    const w = world({ Home: [1], A: [2] });
    const root = chrome(w);
    w.feed(working(2), waiting(2));
    bell(root).click();
    expect(queue(root)!.contains(document.activeElement)).toBe(true);
    document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    expect(queue(root)).toBeNull();
    expect(w.actions.focusTerminal).toHaveBeenCalledTimes(1);
    pill(root)!.click();
    expect(queue(root)).not.toBeNull();
    pill(root)!.click();
    expect(queue(root), 'the pill toggles it').toBeNull();
  });

  it('groups Needs you (newest first), Failed, and Finished while you were away, with clock times', () => {
    const w = world({ Home: [1], A: [2, 3], B: [4, 5] });
    const root = chrome(w);
    w.feed(working(2), waiting(2));
    vi.setSystemTime(new Date('2026-11-24T14:07:00'));
    w.feed(working(4), waiting(4), { type: 'exited', session: 3, code: 2 }, { type: 'exited', session: 5, code: 0 });
    bell(root).click();
    const q = queue(root)!;
    expect([...q.querySelectorAll('section')].map((s) => s.getAttribute('aria-label'))).toEqual(['Needs you', 'Failed', 'Finished while you were away']);
    expect([...group(q, 'Needs you')!.querySelectorAll('.t')].map(text)).toEqual(['B · S04 · Claude', 'A · S02 · Claude']);
    expect(text($(group(q, 'Failed')!, '.d'))).toBe('Exited with code 2');
    const times = [...group(q, 'Needs you')!.querySelectorAll('time')].map(text);
    expect(times[1]).toMatch(/^\d{2}:05/);
    expect(times[0]).toMatch(/^\d{2}:07/);
  });

  it('Mark all seen empties Finished and keeps the Needs you group', () => {
    const w = world({ Home: [1], A: [2, 3], B: [4] });
    const root = chrome(w);
    w.feed(working(2), waiting(2), { type: 'exited', session: 3, code: 0 }, { type: 'exited', session: 4, code: 1 });
    bell(root).click();
    button(queue(root)!, 'Mark all seen').click();
    const q = queue(root)!;
    expect(group(q, 'Finished while you were away')).toBeNull();
    expect(group(q, 'Failed')).toBeNull();
    expect([...group(q, 'Needs you')!.querySelectorAll('.t')].map(text)).toEqual(['A · S02 · Claude']);
    expect(text($(bell(root), '.badge'))).toBe('1');
  });

  it('Open session shows that session (in its project) and closes the queue', () => {
    const w = world({ Home: [1], A: [2] });
    const root = chrome(w);
    w.feed(working(2), waiting(2));
    bell(root).click();
    button(queue(root)!, 'Open session').click();
    expect(w.actions.activate).toHaveBeenCalledWith(2);
    expect(queue(root)).toBeNull();
    expect(w.store.current.peek()).toBe(w.key('A'));
  });

  it('the Working tab lists the sessions at work', () => {
    const w = world({ Home: [1], A: [2, 3] });
    const root = chrome(w);
    w.feed(working(3));
    bell(root).click();
    button(queue(root)!, 'Working 1').click();
    expect([...queue(root)!.querySelectorAll('.t')].map(text)).toEqual(['A · S03 · Claude']);
  });
});
