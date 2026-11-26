// @vitest-environment jsdom
// First launch, dismissal and reopening (plan Task O3), in the real main.ts over the real
// index.html (testing/fake-socket.ts), with a spy on the tour's loader (tour/gate.ts `loadTour`,
// the one dynamic import): a first launch imports the chunk once, a second after the State reply in
// idle time; with `tour_seen` set, or on an existing install, it is never imported; the dismissal
// writes `tour_seen` once; and Customize → Show the tour opens it whatever was seen.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { FakeSocket, startApp, stubApp } from '../testing/fake-socket';
import type { TourHost } from './gate';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(async (cmd: string) => (cmd === 'caret_blink' ? 530 : { port: 1, token: 'tok' })) }));
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: vi.fn() }));
/** The loader, spied on: what main.ts would import, and each tour it ran. */
const tour = vi.hoisted(() => ({ load: vi.fn(), hosts: [] as TourHost[] }));
vi.mock('./gate', async (original) => ({ ...(await original<typeof import('./gate')>()), loadTour: () => tour.load() }));

let runIdle: () => void;
beforeEach(() => {
  ({ runIdle } = stubApp());
  tour.hosts = [];
  tour.load.mockReset();
  tour.load.mockImplementation(async () => ({ runTour: (h: TourHost) => void tour.hosts.push(h) }));
});
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  localStorage.clear();
});

const flush = async (): Promise<void> => {
  for (let i = 0; i < 5; i++) await Promise.resolve();
};

/** The app over a supervisor that keeps state, told `state` and then an empty list. */
async function launch(state: Record<string, unknown>): Promise<FakeSocket> {
  const ws = await startApp(['focus', 'persist']);
  tour.load.mockClear();
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
  ws.receive({ type: 'state', restore_mode: 'tabs_and_screens', retention_days: 7, tabs: [], settings: {}, ...state });
  ws.receive({ type: 'sessions', sessions: [] });
  return ws;
}

/** `ms` pass, with idle time after each second. */
async function wait(ms: number): Promise<void> {
  for (let t = 0; t < ms; t += 1000) {
    vi.advanceTimersByTime(1000);
    runIdle();
  }
  await flush();
}

const tourSeenWrites = (ws: FakeSocket): number => ws.sent.filter((m) => m.type === 'set_setting' && m.key === 'tour_seen').length;

function showTheTour(): void {
  document.querySelector<HTMLButtonElement>('#header [data-tour="customize"]')!.click();
  const row = [...document.querySelectorAll<HTMLButtonElement>('#overlays [role="menuitem"]')].find((b) => b.textContent === 'Show the tour');
  if (!row) throw new Error('no Show the tour row in Customize');
  row.click();
}

describe('a first launch', () => {
  it('imports the tour exactly once, a second after the State reply, in idle time', async () => {
    await launch({});
    expect(tour.load, 'not at start').not.toHaveBeenCalled();
    vi.advanceTimersByTime(999);
    runIdle();
    expect(tour.load).not.toHaveBeenCalled();
    await wait(1000);
    expect(tour.load).toHaveBeenCalledTimes(1);
    expect(tour.hosts).toHaveLength(1);
    await wait(10_000);
    expect(tour.load).toHaveBeenCalledTimes(1);
  });

  it('writes tour_seen exactly once when dismissed, and Customize opens it again', async () => {
    const ws = await launch({});
    await wait(1000);
    expect(tourSeenWrites(ws)).toBe(0);
    tour.hosts[0].onEnd();
    expect(ws.sent.filter((m) => m.type === 'set_setting' && m.key === 'tour_seen')).toEqual([{ type: 'set_setting', key: 'tour_seen', value: '1' }]);
    showTheTour();
    await flush();
    expect(tour.hosts).toHaveLength(2);
    tour.hosts[1].onEnd();
    expect(tourSeenWrites(ws), 'once').toBe(1);
  });
});

describe('with tour_seen set', () => {
  it('the tour is never imported', async () => {
    await launch({ settings: { tour_seen: '1' } });
    await wait(10_000);
    expect(tour.load).not.toHaveBeenCalled();
  });

  it('Customize → Show the tour imports it and runs it from stop 1', async () => {
    await launch({ settings: { tour_seen: '1' } });
    showTheTour();
    await flush();
    expect(tour.load).toHaveBeenCalledTimes(1);
    expect(tour.hosts).toHaveLength(1);
    expect(document.querySelector('#overlays .customize-menu'), 'the menu closed').toBeNull();
  });
});

describe('an existing install, upgraded (question 1: first launches only)', () => {
  const key = '00000000-0000-4000-8000-000000000001';
  for (const [what, state] of [
    ['saved tabs and no setting', { tabs: [{ position: 0, session_key: key, project: 'C:\\Work\\Alpha' }] }],
    ['a saved window and no tabs', { window: { x: 10, y: 10, width: 1200, height: 800, dpi: 96, maximized: false } }],
    ['only its recent folders', { settings: { recent_folders: '["C:\\\\Work\\\\Alpha"]' } }],
  ] as const) {
    it(`with ${what} never gets the tour`, async () => {
      await launch(state);
      await wait(10_000);
      expect(tour.load).not.toHaveBeenCalled();
    });
  }

  it("with Kaava's own keys in the webview never gets it", async () => {
    localStorage.setItem('kaava.theme', 'dark');
    await launch({});
    await wait(10_000);
    expect(tour.load).not.toHaveBeenCalled();
  });
});

describe('a supervisor that keeps no state', () => {
  it('never opens the tour by itself (it could never remember it was seen)', async () => {
    const ws = await startApp(['focus']);
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    ws.receive({ type: 'sessions', sessions: [] });
    await wait(10_000);
    expect(tour.load).not.toHaveBeenCalled();
  });
});
