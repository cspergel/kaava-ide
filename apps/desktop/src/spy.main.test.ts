// @vitest-environment jsdom
// The Spy through the real main.ts (the Spy plan, Task 5): a `spy` reaches the rail, its feed
// (spyFeed.ts) loaded with the first one, and messages taken in their order.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import serverFixtures from '../../../crates/kaava-ipc/fixtures/server_msgs.json';
import { startApp, stubApp } from './testing/fake-socket';
import type { SessionInfo } from './protocol';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(async (cmd: string) => (cmd === 'caret_blink' ? 530 : { port: 1, token: 'tok' })) }));
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: vi.fn() }));

const SPY = structuredClone(serverFixtures.find((f) => f.name === 'spy')!.json) as { session_id: number; spy: { children: Array<{ id: string; state: string }> } };
const claude = (id: number): SessionInfo => ({ session_id: id, title: `S0${id} · Claude`, program: 'claude', alive: true, exit_code: null, cwd: 'C:\\Work' });
const kids = (): Array<[string, string]> => [...document.querySelectorAll<HTMLElement>('#rail .kid')].map((k) => [k.dataset.kid!, k.dataset.state!]);

beforeEach(() => {
  stubApp();
});
afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe('the Spy in the app', () => {
  it('a `spy` reaches the rail; the next one, sent right after, wins (their order kept)', async () => {
    const ws = await startApp(['focus', 'pause', 'snapshot', 'spy']);
    ws.receive({ type: 'sessions', sessions: [claude(SPY.session_id)] });
    expect(ws.sent.some((m) => m.type === 'watch_spy')).toBe(true);
    ws.receive(SPY);
    const done = structuredClone(SPY);
    done.spy.children = done.spy.children.map((c) => ({ ...c, state: 'done' }));
    ws.receive(done);
    await vi.waitFor(() => expect(kids().length).toBe(SPY.spy.children.length), { timeout: 2000 });
    await vi.waitFor(() => expect(kids().every(([, state]) => state === 'done')).toBe(true), { timeout: 2000 });
  });

  // SM1: with the supervisor's `spy_batch`, the page asks for `watch_spy_batched`, and one `spies`
  // reaches every session's card in it.
  it('asks for batched states where offered, and a `spies` reaches each of its sessions', async () => {
    const ws = await startApp(['focus', 'pause', 'snapshot', 'spy', 'spy_batch']);
    ws.receive({ type: 'sessions', sessions: [claude(4), claude(5)] });
    expect(ws.sent.some((m) => m.type === 'watch_spy_batched')).toBe(true);
    expect(ws.sent.some((m) => m.type === 'watch_spy')).toBe(false);
    ws.receive({ type: 'spies', spies: [{ session_id: 4, spy: SPY.spy }, { session_id: 5, spy: { ...SPY.spy, children: [{ ...SPY.spy.children[0], id: 'z5' }] } }] });
    await vi.waitFor(() => expect(kids().map(([id]) => id).sort()).toEqual([...SPY.spy.children.map((c) => c.id), 'z5'].sort()), { timeout: 2000 });
  });
});
