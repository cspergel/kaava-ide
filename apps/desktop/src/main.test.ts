// @vitest-environment jsdom
// main.ts itself, in jsdom: real xterm.js terminals and DOM, a fake WebSocket and Tauri. Checks
// the wiring of `focus` (protocol.ts): which tab is shown is told to a supervisor that lists the
// feature, on every tab switch, after every restore (a reconnect included) and for a tab the
// user just spawned; a supervisor that does not list it is never sent one.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { REFIND_DELAY_MS } from './reconnect';
import type { SessionInfo } from './protocol';
import { stubBrowser } from './testing/dom-terminal';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(async () => ({ port: 1, token: 'tok' })) }));
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: vi.fn() }));

type Listener = (ev: { data?: unknown }) => void;

class FakeSocket {
  static readonly OPEN = 1;
  static all: FakeSocket[] = [];
  readyState = 0;
  binaryType = '';
  /** Every message the app sent, parsed. */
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
  /** The session ids of the `focus` messages sent so far, in order. */
  focused(): unknown[] {
    return this.sent.filter((m) => m.type === 'focus').map((m) => m.session_id);
  }
}

const session = (id: number): SessionInfo => ({ session_id: id, title: `S0${id} · Shell`, program: 'shell', alive: true, exit_code: null });

/** Loads a fresh main.ts and returns its first socket, open and welcomed with `features`. */
async function start(features: string[] | undefined): Promise<FakeSocket> {
  vi.resetModules();
  FakeSocket.all = [];
  document.body.innerHTML = `
    <div id="tabs"></div><button id="new-claude"></button><button id="new-shell"></button>
    <input id="cwd" /><main id="panes"></main><span id="status"></span>`;
  await import('./main');
  const ws = await vi.waitFor(() => FakeSocket.all[0] ?? Promise.reject(new Error('no socket yet')));
  ws.open();
  welcome(ws, features);
  return ws;
}

function welcome(ws: FakeSocket, features: string[] | undefined): void {
  ws.receive(features === undefined ? { type: 'welcome', supervisor_version: '0.0.1' } : { type: 'welcome', supervisor_version: '0.0.1', features });
}

const tabButtons = (): HTMLButtonElement[] => [...document.querySelectorAll<HTMLButtonElement>('#tabs button.tab')];

beforeEach(() => {
  stubBrowser();
  vi.stubGlobal('WebSocket', FakeSocket);
  vi.stubGlobal('ResizeObserver', class { observe(): void {} disconnect(): void {} });
  vi.spyOn(console, 'warn').mockImplementation(() => {}); // no WebGL in jsdom: the DOM renderer is used
});

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe('main.ts tells a supervisor that lists `focus` which tab is shown', () => {
  it('after the restore, once its tabs are attached', async () => {
    const ws = await start(['focus']);
    ws.receive({ type: 'sessions', sessions: [session(1), session(2)] });
    const attached = ws.sent.map((m) => m.type).lastIndexOf('attach');
    expect(ws.sent.slice(attached + 1)).toEqual([{ type: 'focus', session_id: 1 }]);
  });

  it('on every tab switch', async () => {
    const ws = await start(['focus']);
    ws.receive({ type: 'sessions', sessions: [session(1), session(2)] });
    const before = ws.focused().length;
    tabButtons()[1].click();
    tabButtons()[0].click();
    expect(ws.focused().slice(before)).toEqual([2, 1]);
  });

  it('for a tab it spawned, which is shown at once', async () => {
    const ws = await start(['focus']);
    ws.receive({ type: 'sessions', sessions: [session(1)] });
    ws.receive({ type: 'spawned', session: session(7) });
    expect(ws.focused().at(-1)).toBe(7);
    expect(ws.sent.at(-1)).toEqual({ type: 'attach', session_id: 7 });
  });

  it('after a reconnect, which knows no focus yet, for the tab still shown', async () => {
    const ws = await start(['focus']);
    ws.receive({ type: 'sessions', sessions: [session(1), session(2)] });
    tabButtons()[1].click();
    ws.drop();
    const again = await vi.waitFor(() => FakeSocket.all[1] ?? Promise.reject(new Error('no reconnect yet')), { timeout: REFIND_DELAY_MS + 2000 });
    again.open();
    welcome(again, ['focus']);
    again.receive({ type: 'sessions', sessions: [session(1), session(2)] });
    expect(again.focused()).toEqual([2]);
    expect(again.sent.at(-1)).toEqual({ type: 'focus', session_id: 2 });
  });
});

describe('main.ts never sends `focus` to a supervisor that does not list it', () => {
  for (const [name, features] of [['an older one (no features)', undefined], ['one that lists others', ['later']]] as const) {
    it(`${name}: not after the restore, a tab switch or a spawn`, async () => {
      const ws = await start(features === undefined ? undefined : [...features]);
      ws.receive({ type: 'sessions', sessions: [session(1), session(2)] });
      tabButtons()[1].click();
      ws.receive({ type: 'spawned', session: session(3) });
      expect(ws.sent.map((m) => m.type)).toEqual(['hello', 'list', 'attach', 'attach', 'attach']);
    });
  }
});
