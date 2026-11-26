// @vitest-environment jsdom
// main.ts's usage block (the quota forecaster, Task 6), in jsdom with a fake WebSocket and Tauri
// (review.main.test.ts's way): `watch_usage` once per connection, only to a supervisor that lists
// FEATURE_USAGE; a `usage` reaches the status bar; opening the segment sends `watch_usage` again;
// Lower effort… opens the composer with `/effort low` and sends nothing; Interrupt is never sent to
// a supervisor without FEATURE_INTERRUPT; Copy writes exactly the entry.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import fixtures from '../../../crates/kaava-ipc/fixtures/usage_msgs.json';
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
  /** The usage, interrupt, hold and compose messages sent so far, by type. */
  usage(): string[] {
    return this.sent.filter((m) => ['watch_usage', 'set_usage_setting', 'statusline_snippet', 'interrupt', 'set_hold', 'compose'].includes(String(m.type))).map((m) => String(m.type));
  }
}

const INDEX_BODY = INDEX_HTML.replace(/^[\s\S]*<body>|<\/body>[\s\S]*$/g, '').replace(/<script[\s\S]*?<\/script>/g, '');
const claude = (id: number): SessionInfo => ({ session_id: id, title: `S0${id} · Claude`, program: 'claude', alive: true, exit_code: null });
const USAGE = fixtures.server.find((f) => f.name === 'usage_exact_soon')!.json;

async function start(features: string[]): Promise<FakeSocket> {
  vi.resetModules();
  FakeSocket.all = [];
  document.body.innerHTML = INDEX_BODY;
  await import('./main');
  const ws = await vi.waitFor(() => FakeSocket.all[0] ?? Promise.reject(new Error('no socket yet')));
  ws.open();
  ws.receive({ type: 'welcome', supervisor_version: '0.0.1', features });
  return ws;
}

const segment = async (): Promise<HTMLButtonElement> =>
  vi.waitFor(() => document.querySelector<HTMLButtonElement>('#statusbar button.sb.usage') ?? Promise.reject(new Error('no usage segment yet')), { timeout: 2000, interval: 5 });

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

describe("main.ts's usage block", () => {
  it('sends `watch_usage` once per connection to a supervisor that lists `usage`, and never to one that does not', async () => {
    const ws = await start(['usage']);
    ws.receive({ type: 'sessions', sessions: [claude(1)] });
    ws.receive({ type: 'sessions', sessions: [claude(1)] });
    expect(ws.usage()).toEqual(['watch_usage']);
    ws.drop();
    const again = await vi.waitFor(() => FakeSocket.all[1] ?? Promise.reject(new Error('no reconnect yet')), { timeout: REFIND_DELAY_MS + 2000 });
    again.open();
    again.receive({ type: 'welcome', supervisor_version: '0.0.1', features: [] });
    again.receive({ type: 'sessions', sessions: [claude(1)] });
    again.receive(USAGE);
    expect(again.usage()).toEqual([]);
    // Once the chrome has drawn this connection's tab (a bounded wait), still no segment.
    await vi.waitFor(() => document.querySelector('#rail [data-session-card="1"]') ?? Promise.reject(new Error('no card yet')), { timeout: 2000, interval: 5 });
    // The chunk that would take it, loaded and done (the same promise main.ts's message waits on).
    await (await import('./ui/usage-lazy')).loadUsage();
    await new Promise((r) => setTimeout(r, 50));
    expect(document.querySelector('#statusbar button.sb.usage'), 'no feature: no segment, even with a stray usage').toBeNull();
  });

  it('shows a `usage` on the bar, asks again on each opening, and sends Lower effort… nowhere', async () => {
    const ws = await start(['usage', 'compose']);
    ws.receive({ type: 'sessions', sessions: [claude(1), claude(2)] });
    ws.receive(USAGE);
    const b = await segment();
    expect(b.textContent).toMatch(/^5h 62% · resets/);
    b.click();
    expect(ws.usage()).toEqual(['watch_usage', 'watch_usage']);
    const effort = await vi.waitFor(() => document.querySelector<HTMLButtonElement>('[data-usage-act="effort"]') ?? Promise.reject(new Error('no Lower effort yet')), { timeout: 2000, interval: 5 });
    expect(document.querySelector('[data-usage-act="interrupt"]'), 'no FEATURE_INTERRUPT: no Interrupt').toBeNull();
    effort.click();
    const field = await vi.waitFor(() => document.querySelector<HTMLTextAreaElement>('#composer textarea') ?? Promise.reject(new Error('no composer yet')), { timeout: 2000, interval: 5 });
    expect(field.value).toBe('/effort low');
    expect(ws.usage(), 'nothing typed: the user sends it').toEqual(['watch_usage', 'watch_usage']);
  });

  it("sends the forecaster's Interrupt through the radar's question, once per session, and its Hold as the radar's", async () => {
    const ws = await start(['usage', 'interrupt', 'signals']);
    ws.receive({ type: 'sessions', sessions: [claude(1), claude(2)] });
    for (const id of [1, 2]) ws.receive({ type: 'signals', session_id: id, title: '✶ Claude Code', cursor_hidden: false });
    ws.receive(USAGE);
    (await segment()).click();
    const act = (a: string): Promise<HTMLButtonElement> =>
      vi.waitFor(() => document.querySelector<HTMLButtonElement>(`[data-usage-agent="2"] [data-usage-act="${a}"]`) ?? Promise.reject(new Error(`no ${a} yet`)), { timeout: 2000, interval: 5 });
    (await act('interrupt')).click();
    const ask = await vi.waitFor(() => document.querySelector<HTMLElement>('#overlays [role="dialog"][aria-label^="Interrupt"]') ?? Promise.reject(new Error('no question yet')), { timeout: 2000, interval: 5 });
    expect(ws.usage(), 'asked first').toEqual(['watch_usage', 'watch_usage']);
    [...ask.querySelectorAll('button')].find((b) => b.textContent === 'Interrupt')!.click();
    expect(ws.sent.filter((m) => m.type === 'interrupt')).toEqual([{ type: 'interrupt', session_id: 2 }]);
    (await act('interrupt')).click();
    expect(ws.sent.filter((m) => m.type === 'interrupt').length, 'asked once per session').toBe(2);
    (await act('hold')).click();
    expect(ws.sent.filter((m) => m.type === 'set_hold')).toEqual([{ type: 'set_hold', session_id: 2, on: true }]);
    await vi.waitFor(() => document.querySelector('.tab .held') ?? Promise.reject(new Error('no Held chip yet')), { timeout: 2000, interval: 5 });
  });

  it('copies exactly the entry, and sets a ceiling', async () => {
    const writeText = vi.fn(async () => {});
    vi.stubGlobal('navigator', { ...navigator, clipboard: { writeText, readText: vi.fn() } });
    const ws = await start(['usage']);
    ws.receive({ type: 'sessions', sessions: [claude(1)] });
    ws.receive(USAGE);
    ws.receive(fixtures.server.find((f) => f.name === 'statusline_snippet')!.json);
    const b = await segment();
    b.click();
    const turnOn = await vi.waitFor(() => document.querySelector<HTMLButtonElement>('[data-usage-act="sheet"]') ?? Promise.reject(new Error('no popover yet')), { timeout: 2000, interval: 5 });
    turnOn.click();
    expect(ws.usage()).toEqual(['watch_usage', 'watch_usage', 'statusline_snippet']);
    const copy = await vi.waitFor(() => document.querySelector<HTMLButtonElement>('[data-usage-copy]') ?? Promise.reject(new Error('no sheet yet')), { timeout: 2000, interval: 5 });
    copy.click();
    expect(writeText).toHaveBeenCalledWith(fixtures.server.find((f) => f.name === 'statusline_snippet')!.json.snippet!.entry);
    const input = document.querySelector<HTMLInputElement>('[data-usage-setting="ceiling_5h_usd"]')!;
    input.value = '18.5';
    input.dispatchEvent(new Event('change'));
    expect(ws.sent.at(-1)).toEqual({ type: 'set_usage_setting', key: 'ceiling_5h_usd', value: '18.5' });
  });
});
