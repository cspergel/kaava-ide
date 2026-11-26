// @vitest-environment jsdom
// The bundle-trim lane's lazy chunks in the real main.ts (K7; scripts/k7.mjs), with the fake
// supervisor: nothing of a chunk is loaded until its feature is first used, and each works once it
// is in. The one exception is the alerts' CSS (ui/alerts-css.ts), preloaded in the first idle time
// after startup:
// - the radar's lines (ui/RadarLines.tsx): loaded by the first collision, then the rail's line;
// - the composer's field logic (state/composeLogic.ts, in with the composer's chunk): loaded when
//   Message team summons it, then Enter sends exactly the field;
// - the alerts' CSS: in after the first idle time, not before; or with the first toast.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import fixtures from '../../../crates/kaava-ipc/fixtures/radar_msgs.json';
import { FakeSocket, session, startApp, stubApp } from './testing/fake-socket';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(async (cmd: string) => (cmd === 'caret_blink' ? 530 : { port: 1, token: 'tok' })) }));
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: vi.fn() }));

const until = <T,>(get: () => T | null | undefined | false, what: string, timeout = 3000): Promise<T> =>
  vi.waitFor(() => get() || Promise.reject(new Error(`no ${what} yet`)), { timeout, interval: 5 }) as Promise<T>;
const settle = (ms: number): Promise<void> => new Promise((r) => setTimeout(r, ms));
const style = (id: string): Element | null => document.head.querySelector(`style[data-kaava="${id}"]`);
const claude = (id: number) => session(id, 'C:\\Work\\App', 'claude');
const L1 = fixtures.server.find((f) => f.name === 'collision_both_edited')!.json;

let idle: { runIdle: () => void };
beforeEach(() => {
  idle = stubApp();
  document.head.querySelectorAll('style[data-kaava]').forEach((s) => s.remove());
});
afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

async function app(features: string[]): Promise<FakeSocket> {
  const ws = await startApp(['focus', 'pause', 'snapshot', ...features]);
  ws.receive({ type: 'sessions', sessions: [claude(2), claude(3)] });
  await until(() => document.querySelector('#rail [data-session-card="2"]'), 'rail card');
  return ws;
}

describe('the radar chunk', () => {
  it('is not loaded while nothing collides; the first collision loads it, and the card shows its line', async () => {
    const ws = await app(['collisions']);
    await settle(100);
    expect(style('radar'), 'nothing has collided').toBeNull();
    expect(document.querySelector('.rail-coll')).toBeNull();
    ws.receive(L1);
    const line = await until(() => document.querySelector('#rail .rail-coll'), "the card's line");
    expect(line.textContent).toContain('Collision with');
    expect(style('radar')).not.toBeNull();
  });
});

describe("the composer's field logic", () => {
  it('is not loaded until Message team summons it; then Enter sends exactly the field', async () => {
    const ws = await app(['compose']);
    await settle(100);
    expect(style('composer'), 'not summoned').toBeNull();
    expect(document.querySelector('#composer textarea')).toBeNull();
    document.querySelector<HTMLButtonElement>('#strip .message-team')!.click();
    const field = await until(() => document.querySelector<HTMLTextAreaElement>('#composer textarea'), 'the field');
    field.value = 'fix the lint';
    field.dispatchEvent(new Event('input', { bubbles: true }));
    field.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
    await until(() => ws.sent.find((m) => m.type === 'compose'), 'compose');
    expect(ws.sent.filter((m) => m.type === 'compose').map((m) => [m.to, m.text])).toEqual([[[2], 'fix the lint']]);
  });
});

describe("the alerts' CSS", () => {
  it('is in after the first idle time after startup, not before', async () => {
    await app([]);
    await settle(100);
    expect(style('toast'), 'before the idle time').toBeNull();
    expect(style('queue')).toBeNull();
    idle.runIdle();
    await until(() => style('toast'), "the toast's CSS");
    expect(style('queue')).not.toBeNull();
  });

  it('comes with the first toast if that is first', async () => {
    const ws = await app([]);
    ws.receive({ type: 'exited', session_id: 3, exit_code: 1 });
    await until(() => document.querySelector('#overlays .toast'), 'toast');
    await until(() => style('toast'), "the toast's CSS");
  });
});
