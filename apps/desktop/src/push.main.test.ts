// @vitest-environment jsdom
// main.ts's part of push channels (the phone companion plan, Part 1): the real main.ts with the
// fake supervisor. Customize → Phone and push only with a supervisor that lists `push`; opening it
// loads the chunk, which asks for the channels through main's socket, and main hands the
// supervisor's `push_channels` (a message its own parse doesn't know) to the chunk. No push
// message is sent before the chunk is opened.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import fixtures from '../../../crates/kaava-ipc/fixtures/push_msgs.json';
import { startApp, stubApp } from './testing/fake-socket';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(async (cmd: string) => (cmd === 'caret_blink' ? 530 : { port: 1, token: 'tok' })) }));
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: vi.fn() }));

const channels = fixtures.server.find((e) => e.name === 'push_channels')!.json;

beforeEach(() => stubApp());
afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  localStorage.clear();
});

async function customize(features: string[]): Promise<{ ws: Awaited<ReturnType<typeof startApp>>; row: HTMLButtonElement | null }> {
  const ws = await startApp(features);
  ws.receive({ type: 'state', restore_mode: 'tabs', retention_days: 7, tabs: [], settings: {} });
  document.querySelector<HTMLButtonElement>('[data-opens="customize"]')!.click();
  await vi.waitFor(() => document.querySelector('[data-clear-saved]') ?? Promise.reject(new Error('no menu')), { timeout: 5000, interval: 5 });
  return { ws, row: document.querySelector<HTMLButtonElement>('[data-opens="push"]') };
}

describe('push channels, in the app', () => {
  it('has no row, and sends nothing, without the supervisor’s push', async () => {
    const { ws, row } = await customize(['focus', 'kitty', 'pause', 'snapshot', 'persist']);
    expect(row).toBeNull();
    expect(ws.sent.filter((m) => String(m.type).startsWith('push'))).toEqual([]);
  });

  it('opens the chunk, which asks through main and is handed the channels', async () => {
    const { ws, row } = await customize(['focus', 'kitty', 'pause', 'snapshot', 'persist', 'push']);
    expect(ws.sent.filter((m) => String(m.type).startsWith('push'))).toEqual([]);
    row!.click();
    await vi.waitFor(() => (ws.sent.some((m) => m.type === 'push_channels') ? true : Promise.reject(new Error('not asked'))), { timeout: 5000, interval: 5 });
    ws.receive(channels);
    const topic = await vi.waitFor(() => document.querySelector('[data-topic]') ?? Promise.reject(new Error('not shown')), { timeout: 5000, interval: 5 });
    expect(topic.textContent).toBe('kaava-0123456789abcdef0123456789abcdef');
    document.querySelector<HTMLButtonElement>('[data-test="ntfy"]')!.click();
    expect(ws.sent.at(-1)).toEqual({ type: 'push_test', kind: 'ntfy' });
  });
});
