// @vitest-environment jsdom
// main.ts's `client_features` (CM-A1): sent once after each `welcome` that lists `cos_changes`,
// before the watches that welcome sets up (so the plans come in the new shape, not sent twice),
// and never to a supervisor that doesn't list it.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { REFIND_DELAY_MS } from './reconnect';
import { FakeSocket, startApp, stubApp } from './testing/fake-socket';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(async (cmd: string) => (cmd === 'caret_blink' ? 530 : { port: 1, token: 'tok' })) }));
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: vi.fn() }));

const sentFeatures = (ws: FakeSocket) => ws.sent.filter((m) => m.type === 'client_features');
const FEATURES = ['focus', 'pause', 'snapshot', 'plan', 'cos', 'cos_changes'];

beforeEach(() => {
  stubApp();
});
afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe('client_features in the app', () => {
  it('is sent exactly once per welcome that lists cos_changes, before its watches', async () => {
    const ws = await startApp(FEATURES);
    ws.receive({ type: 'sessions', sessions: [] });
    expect(sentFeatures(ws)).toEqual([{ type: 'client_features', features: ['cos_changes'] }]);
    // The first thing the welcome sends (before its watches, `load_state` or `list`).
    expect(ws.sent.findIndex((m) => m.type === 'client_features')).toBe(ws.sent.findIndex((m) => m.type !== 'hello'));
    // A reconnect is a new welcome: sent once on it too.
    ws.drop();
    const again = await vi.waitFor(() => FakeSocket.all[1] ?? Promise.reject(new Error('no reconnect yet')), { timeout: REFIND_DELAY_MS + 2000 });
    again.open();
    again.receive({ type: 'welcome', supervisor_version: '0.0.1', features: FEATURES });
    again.receive({ type: 'sessions', sessions: [] });
    expect(sentFeatures(again)).toEqual([{ type: 'client_features', features: ['cos_changes'] }]);
    expect(sentFeatures(ws)).toHaveLength(1);
  });

  it('is not sent when the welcome does not list cos_changes', async () => {
    const ws = await startApp(['focus', 'pause', 'snapshot', 'plan', 'cos']);
    ws.receive({ type: 'sessions', sessions: [] });
    expect(sentFeatures(ws)).toEqual([]);
    ws.drop();
    const again = await vi.waitFor(() => FakeSocket.all[1] ?? Promise.reject(new Error('no reconnect yet')), { timeout: REFIND_DELAY_MS + 2000 });
    again.open();
    again.receive({ type: 'welcome', supervisor_version: '0.0.1' });
    expect(sentFeatures(again)).toEqual([]);
  });
});
