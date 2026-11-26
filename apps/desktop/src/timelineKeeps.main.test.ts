// @vitest-environment jsdom
// main.ts's part of Customize's timelines line (the review cards plan, RV10): the real main.ts with
// the fake supervisor of testing/fake-socket.ts. Opening Customize asks for the shown project's
// folder (`timeline_keeps`), only from a supervisor that keeps timelines; its reply reaches the line.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import fixtures from '../../../crates/kaava-ipc/fixtures/timeline_keeps_msgs.json';
import { FakeSocket, startApp, stubApp } from './testing/fake-socket';
import type { SessionInfo } from './protocol';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(async (cmd: string) => (cmd === 'caret_blink' ? 530 : { port: 1, token: 'tok' })) }));
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: vi.fn() }));

const APP = 'C:\\Work\\App';
const claude: SessionInfo = { session_id: 1, title: 'S01 · Claude', program: 'claude', alive: true, exit_code: null, cwd: APP };

async function app(features: string[]): Promise<FakeSocket> {
  const ws = await startApp(features);
  ws.receive({ type: 'state', restore_mode: 'tabs_and_screens', retention_days: 7, tabs: [], settings: {} });
  ws.receive({ type: 'sessions', sessions: [claude] });
  await vi.waitFor(() => document.querySelector('#tabs button.tab') ?? Promise.reject(new Error('no tab yet')), { timeout: 5000, interval: 5 });
  document.querySelector<HTMLButtonElement>('[data-opens="customize"]')!.click();
  return ws;
}

const asked = (ws: FakeSocket): unknown[] => ws.sent.filter((m) => m.type === 'timeline_keeps');

beforeEach(() => {
  stubApp();
});

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  localStorage.clear();
});

describe("Customize's timelines line, in the app", () => {
  it('asks for the shown project when Customize opens, and shows the reply', async () => {
    const ws = await app(['persist', 'timeline']);
    await vi.waitFor(() => (asked(ws).length === 1 ? true : Promise.reject(new Error('not asked'))), { timeout: 5000, interval: 5 });
    expect(asked(ws)).toEqual([{ type: 'timeline_keeps', path: APP }]);
    ws.receive({ ...fixtures.server.find((e) => e.name === 'timeline_keeps')!.json, path: APP });
    await vi.waitFor(() => (document.querySelector('[data-timelines]')?.textContent === 'Timelines: kept 7 days, 3.1 MB' ? true : Promise.reject(new Error('no line'))), { timeout: 5000, interval: 5 });
  });

  it('asks nothing of a supervisor that keeps no timelines', async () => {
    const ws = await app(['persist']);
    await vi.waitFor(() => document.querySelector('.customize-menu') ?? Promise.reject(new Error('no menu')), { timeout: 5000, interval: 5 });
    await new Promise((r) => setTimeout(r, 50));
    expect(asked(ws)).toEqual([]);
    expect(document.querySelector('[data-timelines]')).toBeNull();
  });
});
