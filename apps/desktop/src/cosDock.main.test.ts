// @vitest-environment jsdom
// The Chief of Staff's dock in the real main.ts (ui/CosDock.tsx; ui/mount.tsx `CosDockHost`): the
// shown terminal is fitted once as the dock comes, once as it collapses, and once as it goes; its
// own updates fit nothing (the dock's column is fixed, no per-frame layout).
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import fixtures from '../../../crates/kaava-ipc/fixtures/cos_msgs.json';
import { FakeSocket, session, startApp, stubApp } from './testing/fake-socket';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(async (cmd: string) => (cmd === 'caret_blink' ? 530 : { port: 1, token: 'tok' })) }));
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: vi.fn() }));

const PLAN = fixtures.server.find((e) => e.name === 'plan_v2')!.json;
const COS = fixtures.server.find((e) => e.name === 'cos')!.json;
const until = <T,>(get: () => T | null | undefined | false, what: string, timeout = 3000): Promise<T> =>
  vi.waitFor(() => get() || Promise.reject(new Error(`no ${what} yet`)), { timeout, interval: 5 }) as Promise<T>;

beforeEach(() => {
  stubApp();
  localStorage.clear();
});
afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe("main.ts's Chief of Staff dock", () => {
  it('fits the shown terminal once as the dock shows, collapses and goes; never for its updates', async () => {
    const ws: FakeSocket = await startApp(['focus', 'pause', 'snapshot', 'plan', 'cos', 'compose']);
    const { counters } = await import('./state/store');
    ws.receive({ type: 'sessions', sessions: [session(1, 'C:\\Work\\App', 'claude')] });
    await until(() => document.querySelector('#panes .pane.active'), 'shown pane');
    const fits = counters.fit;
    ws.receive(PLAN);
    const dock = await until(() => document.querySelector<HTMLElement>('#cos-dock .cdock'), 'dock');
    expect(counters.fit).toBe(fits + 1);
    ws.receive(COS);
    ws.receive(PLAN);
    expect(counters.fit).toBe(fits + 1);
    dock.querySelector<HTMLButtonElement>('[aria-label="Collapse the Chief of Staff"]')!.click();
    expect(counters.fit).toBe(fits + 2);
    // The plan loses its goal: the dock goes, and the terminal is fitted once more.
    const { cos: _, ...plan } = PLAN.plan as Record<string, unknown>;
    ws.receive({ ...PLAN, plan });
    expect(document.querySelector('#cos-dock')!.innerHTML).toBe('');
    expect(counters.fit).toBe(fits + 3);
  });
});
