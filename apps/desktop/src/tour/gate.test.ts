// @vitest-environment jsdom
// The tour's piece in the main bundle (plan Task O3): what a first launch is, which shown session
// needs you, and the gate: one second, idle time, a shown page and no one waiting before the tour
// opens; one import per opening; `tour_seen` written at the first dismissal only.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { StateMsg } from '../protocol';
import { waiting, working, world } from '../testing/status-world';
import { firstLaunch, tourGate, type TourHost } from './gate';
import { needsYouShown } from './model';

const state = (over: Partial<StateMsg> = {}): StateMsg => ({ type: 'state', restore_mode: 'tabs_and_screens', retention_days: 7, tabs: [], settings: {}, ...over });

describe('a first launch', () => {
  it('is a state database with nothing saved', () => {
    expect(firstLaunch(state())).toBe(true);
  });

  it('is not an existing install: saved tabs, a window, a layout or any setting', () => {
    expect(firstLaunch(state({ tabs: [{ position: 0, session_key: '00000000-0000-4000-8000-000000000001', project: 'C:\\Work' }] }))).toBe(false);
    expect(firstLaunch(state({ window: { x: 0, y: 0, width: 800, height: 600, dpi: 96, maximized: false } }))).toBe(false);
    expect(firstLaunch(state({ layout: { v: 1 } }))).toBe(false);
    expect(firstLaunch(state({ settings: { theme: 'light' } }))).toBe(false);
    expect(firstLaunch(state({ settings: { recent_folders: '["C:\\\\Work"]' } }))).toBe(false);
  });

  it('is never one once the tour was dismissed', () => {
    expect(firstLaunch(state({ settings: { tour_seen: '1' } }))).toBe(false);
  });
});

describe('a session shown that needs you', () => {
  it('is the tab shown, or a pane of the split; a hidden one is not', () => {
    const w = world({ Alpha: [1, 2, 3] });
    expect(needsYouShown(w.store)).toBeNull();
    w.feed(waiting(2));
    expect(needsYouShown(w.store), 'S02 is hidden').toBeNull();
    w.store.split.value = { arrangement: 'side', panes: [{ session: 1, locked: false }, { session: 2, locked: true }], typing: 0, notice: null };
    expect(needsYouShown(w.store), 'S02 in pane 2').toBe(2);
    w.store.split.value = null;
    w.feed(waiting(1));
    expect(needsYouShown(w.store)).toBe(1);
  });
});

describe('the gate', () => {
  let idle: Array<() => void>;
  let runs: TourHost[];
  let page: boolean;
  const flush = async (): Promise<void> => {
    for (let i = 0; i < 5; i++) await Promise.resolve();
  };
  const wait1 = async (): Promise<void> => {
    vi.advanceTimersByTime(1000);
    runIdle();
    await flush();
  };
  const runIdle = (): void => {
    const due = idle;
    idle = [];
    for (const fn of due) fn();
  };
  function gate(w = world({ Alpha: [1] }), seen = vi.fn(() => true)) {
    const load = vi.fn(async () => ({ runTour: (h: TourHost) => void runs.push(h) }));
    const focus = vi.fn();
    const g = tourGate(w.store, focus, load, seen, (fn) => void idle.push(fn));
    return { g, load, seen, focus, w };
  }

  beforeEach(() => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    idle = [];
    runs = [];
    page = true;
    Object.defineProperty(document, 'hidden', { configurable: true, get: () => !page });
  });
  afterEach(() => {
    vi.useRealTimers();
    delete (document as { hidden?: boolean }).hidden;
  });

  it('opens a first launch one second after, in idle time, importing the chunk once', async () => {
    const { g, load } = gate();
    g.soon();
    g.soon();
    vi.advanceTimersByTime(999);
    runIdle();
    expect(load).not.toHaveBeenCalled();
    vi.advanceTimersByTime(1);
    expect(load, 'not before idle time').not.toHaveBeenCalled();
    runIdle();
    await flush();
    expect(load).toHaveBeenCalledTimes(1);
    expect(runs).toHaveLength(1);
    vi.advanceTimersByTime(5000);
    runIdle();
    expect(load, 'once').toHaveBeenCalledTimes(1);
  });

  it('waits while a session needs you (shown or not), and opens once none does', async () => {
    const { g, load, w } = gate(world({ Alpha: [1, 2] }));
    w.feed(waiting(2));
    g.soon();
    for (let i = 0; i < 3; i++) {
      vi.advanceTimersByTime(1000);
      runIdle();
    }
    await flush();
    expect(load).not.toHaveBeenCalled();
    w.feed(working(2));
    vi.advanceTimersByTime(1000);
    runIdle();
    await flush();
    expect(load).toHaveBeenCalledTimes(1);
  });

  it('waits while the page is hidden (the window minimized)', async () => {
    const { g, load } = gate();
    page = false;
    g.soon();
    vi.advanceTimersByTime(1000);
    runIdle();
    await flush();
    expect(load).not.toHaveBeenCalled();
    page = true;
    vi.advanceTimersByTime(1000);
    runIdle();
    await flush();
    expect(load).toHaveBeenCalledTimes(1);
  });

  it('stops for good when its idle time is dropped (a window gone): no timer left', async () => {
    const { g, load } = gate();
    g.soon();
    vi.advanceTimersByTime(1000);
    idle = []; // dropped
    vi.advanceTimersByTime(5000);
    await flush();
    expect(load).not.toHaveBeenCalled();
    expect(vi.getTimerCount()).toBe(0);
  });

  it('never imports anything until asked', () => {
    const { load } = gate();
    vi.advanceTimersByTime(10_000);
    runIdle();
    expect(load).not.toHaveBeenCalled();
    expect(vi.getTimerCount()).toBe(0);
  });

  it('a first launch opened from Customize first is not opened again by its timer once dismissed', async () => {
    const { g, load } = gate();
    g.soon();
    g.run();
    await flush();
    runs[0].onEnd();
    await wait1();
    await wait1();
    expect(load).toHaveBeenCalledTimes(1);
  });

  it('run (Customize) opens it at once, not twice while open, and again after it ends', async () => {
    const { g, load } = gate();
    g.run();
    g.run();
    await flush();
    expect(runs).toHaveLength(1);
    runs[0].onEnd();
    g.run();
    await flush();
    expect(runs).toHaveLength(2);
    expect(load).toHaveBeenCalledTimes(2);
  });

  it('writes tour_seen at the first dismissal only; one that could not be sent is tried at the next', async () => {
    const seen = vi.fn(() => false);
    const { g } = gate(world({ Alpha: [1] }), seen);
    g.run();
    await flush();
    runs[0].onEnd();
    expect(seen).toHaveBeenCalledTimes(1);
    seen.mockImplementation(() => true);
    g.run();
    await flush();
    runs[1].onEnd();
    g.run();
    await flush();
    runs[2].onEnd();
    expect(seen).toHaveBeenCalledTimes(2);
  });

  it('hands the chunk the store and the way back to the terminal', async () => {
    const { g, focus, w } = gate();
    g.run();
    await flush();
    expect(runs[0].store).toBe(w.store);
    runs[0].focusTerminal();
    expect(focus).toHaveBeenCalledTimes(1);
  });
});
