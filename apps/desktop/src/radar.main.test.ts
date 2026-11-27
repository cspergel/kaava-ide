// @vitest-environment jsdom
// main.ts's collision radar block (the radar plan, Task 8), in jsdom with a fake WebSocket and Tauri
// (review.main.test.ts's way):
// - `watch_collisions` goes once per connection, and only to a supervisor that lists `collisions`;
// - while nothing collides, nothing is done: no strip, the banner's chunk never loaded;
// - a collision shows the strip above the shown terminal, which is refitted once (counters.fit);
//   updates while it's up refit nothing; its clearing refits once more;
// - Not now sends `collision_dismiss` for every collision merged into the banner.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import fixtures from '../../../crates/kaava-ipc/fixtures/radar_msgs.json';
import type { SessionInfo } from './protocol';
import { REFIND_DELAY_MS } from './reconnect';
import INDEX_HTML from '../index.html?raw';
import { stubBrowser } from './testing/dom-terminal';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(async (cmd: string) => (cmd === 'caret_blink' ? 530 : { port: 1, token: 'tok' })) }));
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: vi.fn() }));

type Listener = (ev: { data?: unknown }) => void;
class FakeSocket {
  static readonly OPEN = 1;
  static all: FakeSocket[] = [];
  readyState = 0;
  binaryType = '';
  sent: Array<Record<string, unknown>> = [];
  private listeners = new Map<string, Listener[]>();
  constructor(readonly url: string) {
    FakeSocket.all.push(this);
  }
  addEventListener(type: string, fn: Listener): void {
    this.listeners.set(type, [...(this.listeners.get(type) ?? []), fn]);
  }
  send(data: string): void {
    this.sent.push(JSON.parse(data) as Record<string, unknown>);
  }
  close(): void {
    this.readyState = 3;
  }
  private emit(type: string, ev: { data?: unknown } = {}): void {
    for (const fn of this.listeners.get(type) ?? []) fn(ev);
  }
  open(): void {
    this.readyState = FakeSocket.OPEN;
    this.emit('open');
  }
  receive(m: object): void {
    this.emit('message', { data: JSON.stringify(m) });
  }
  drop(): void {
    this.readyState = 3;
    this.emit('close');
  }
  /** The radar's messages sent so far, as `type id`. */
  radar(): string[] {
    return this.sent.filter((m) => m.type === 'watch_collisions' || m.type === 'collision_dismiss').map((m) => (m.id === undefined ? String(m.type) : `${m.type} ${m.id}`));
  }
}

const INDEX_BODY = INDEX_HTML.replace(/^[\s\S]*<body>|<\/body>[\s\S]*$/g, '').replace(/<script[\s\S]*?<\/script>/g, '');
const claude = (id: number): SessionInfo => ({ session_id: id, title: `S0${id} · Claude`, program: 'claude', alive: true, exit_code: null });
const L1 = fixtures.server.find((f) => f.name === 'collision_both_edited')!.json;
const CLEARED = fixtures.server.find((f) => f.name === 'collision_cleared')!.json;
const L2 = { ...L1, id: 'changed_under-2-3-00c0ffee00c0ffee', level: 'changed_under', more: 0 };

async function start(features: string[]): Promise<{ ws: FakeSocket; counters: { fit: number } }> {
  vi.resetModules();
  FakeSocket.all = [];
  document.head.querySelectorAll('style[data-kaava]').forEach((s) => s.remove());
  document.body.innerHTML = INDEX_BODY;
  await import('./main');
  const { counters } = await import('./state/store');
  const ws = await vi.waitFor(() => FakeSocket.all[0] ?? Promise.reject(new Error('no socket yet')));
  ws.open();
  ws.receive({ type: 'welcome', supervisor_version: '0.0.1', features });
  return { ws, counters };
}

/** Until `get` gives something (a bounded wait). */
const until = <T,>(get: () => T | null | undefined | false, what: string, timeout = 3000): Promise<T> =>
  vi.waitFor(() => get() || Promise.reject(new Error(`no ${what} yet`)), { timeout, interval: 5 }) as Promise<T>;
/** The shown pane (the tab on screen). */
const shownPane = (): HTMLElement | null => document.querySelector<HTMLElement>('#panes .pane.active');
const settle = (ms: number): Promise<void> => new Promise((r) => setTimeout(r, ms));

beforeEach(() => {
  vi.stubGlobal('requestIdleCallback', () => 0);
  stubBrowser();
  vi.stubGlobal('WebSocket', FakeSocket);
  vi.stubGlobal('ResizeObserver', class { observe(): void {} disconnect(): void {} });
  vi.stubGlobal('requestAnimationFrame', (cb: FrameRequestCallback) => (cb(performance.now()), 0));
  vi.spyOn(console, 'warn').mockImplementation(() => {});
});
afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe("main.ts's collision radar", () => {
  it('sends `watch_collisions` once per connection to a supervisor that lists `collisions`, never to one that does not', async () => {
    const { ws } = await start(['collisions']);
    ws.receive({ type: 'sessions', sessions: [claude(2)] });
    ws.receive({ type: 'sessions', sessions: [claude(2)] });
    expect(ws.radar()).toEqual(['watch_collisions']);
    ws.drop();
    const again = await until(() => FakeSocket.all[1], 'reconnect', REFIND_DELAY_MS + 2000);
    again.open();
    again.receive({ type: 'welcome', supervisor_version: '0.0.1', features: [] });
    again.receive({ type: 'sessions', sessions: [claude(2)] });
    expect(again.radar()).toEqual([]);
  });

  it('does nothing while nothing collides: no strip, no refit, the banner never loaded', async () => {
    const { ws, counters } = await start(['collisions']);
    ws.receive({ type: 'sessions', sessions: [claude(2), claude(3)] });
    await until(shownPane, 'shown pane');
    await settle(100);
    const fits = counters.fit;
    // An L3 is the review cards': no banner either.
    ws.receive(fixtures.server.find((f) => f.name === 'collision_merge_overlap')!.json);
    await settle(700);
    expect(document.querySelector('.collision-strip')).toBeNull();
    expect(counters.fit).toBe(fits);
    expect(document.querySelector('style[data-kaava="collision"]')).toBeNull();
  });

  it('refits the shown terminal once when the strip shows and once when it goes, never for its updates; Not now dismisses both', async () => {
    const { ws, counters } = await start(['collisions']);
    ws.receive({ type: 'sessions', sessions: [claude(2), claude(3)] });
    const pane = await until(shownPane, 'shown pane');
    await settle(100);
    const fits = counters.fit;
    ws.receive(L1);
    await until(() => pane.querySelector('.collision-strip .coll'), 'banner');
    expect(pane.classList.contains('has-collision')).toBe(true);
    expect(document.querySelector('style[data-kaava="collision"]')).not.toBeNull();
    expect(counters.fit).toBe(fits + 1);
    // Updates while it's up: an L2 of the same pair merged in, then the L1's files changing.
    ws.receive(L2);
    for (let i = 1; i <= 4; i++) ws.receive({ ...L1, more: 2 + i });
    // The last: the L1's 1 file + 6 more (the L2 names the same file: listed once).
    await until(() => /and 6 more files/.test(pane.querySelector('.coll')?.textContent ?? ''), 'last update', 3000);
    expect(pane.querySelector('.coll')!.textContent).toContain('It also changed on disk');
    expect(counters.fit).toBe(fits + 1);
    expect(pane.querySelectorAll('.collision-strip').length).toBe(1);
    // Not now: both merged collisions dismissed (the supervisor clears them).
    [...pane.querySelectorAll<HTMLButtonElement>('.coll button')].find((b) => b.textContent === 'Not now')!.click();
    expect(ws.radar()).toEqual(['watch_collisions', `collision_dismiss ${L1.id}`, `collision_dismiss ${L2.id}`]);
    ws.receive(CLEARED);
    ws.receive({ type: 'collision_cleared', id: L2.id, reason: 'dismissed' });
    await until(() => pane.querySelector('.collision-strip') === null, 'strip gone');
    expect(pane.classList.contains('has-collision')).toBe(false);
    expect(counters.fit).toBe(fits + 2);
  });

  it("draws the hidden side's banner when its tab is shown, not before (gate X1)", async () => {
    const { ws } = await start(['collisions']);
    ws.receive({ type: 'sessions', sessions: [claude(2), claude(3)] });
    const pane = await until(shownPane, 'shown pane');
    ws.receive(L1);
    await until(() => pane.querySelector('.collision-strip .coll'), 'banner');
    const strips = [...document.querySelectorAll<HTMLElement>('#panes .collision-strip')];
    const hidden = strips.find((s) => !s.closest('.pane')!.classList.contains('active'))!;
    // The other side's pane has its strip (its room kept), still empty while hidden.
    expect([strips.length, hidden.childElementCount]).toEqual([2, 0]);
    [...document.querySelectorAll<HTMLButtonElement>('#tabs button.tab')].find((b) => !b.classList.contains('active'))!.click();
    expect(hidden.closest('.pane')!.classList.contains('active')).toBe(true);
    expect(hidden.querySelector('.coll')?.textContent).toContain('is also editing');
  });
});
