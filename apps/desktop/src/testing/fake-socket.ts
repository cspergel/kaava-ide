// The supervisor as the app's WebSocket sees it, for tests that run the real main.ts in jsdom
// (shell.test.ts and the chrome's tests). main.test.ts keeps its own copy, unchanged.
import { vi } from 'vitest';
import INDEX_HTML from '../../index.html?raw';
import type { SessionInfo } from '../protocol';
import { stubBrowser } from './dom-terminal';

type Listener = (ev: { data?: unknown }) => void;

export class FakeSocket {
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
  /** An output frame for session `id`, as the supervisor sends it. */
  receiveOutput(id: number, text: string): void {
    const payload = new TextEncoder().encode(text);
    const frame = new Uint8Array(4 + payload.length);
    new DataView(frame.buffer).setUint32(0, id, true);
    frame.set(payload, 4);
    this.emit('message', { data: frame.buffer });
  }
  /** The messages sent since `from`, as `type id` (`type` alone for those without a session). */
  since(from: number): string[] {
    return this.sent.slice(from).map((m) => (m.session_id === undefined ? String(m.type) : `${m.type} ${m.session_id}`));
  }
}

/** A session as the supervisor lists it; `cwd` is the folder it runs in. */
export const session = (id: number, cwd?: string, program: 'shell' | 'claude' = 'shell'): SessionInfo => ({
  session_id: id, title: `S${String(id).padStart(2, '0')} · ${program === 'claude' ? 'Claude' : 'Shell'}`, program, alive: true, exit_code: null, ...(cwd === undefined ? {} : { cwd }),
});

/** The real index.html's body, without its script tag. */
export const INDEX_BODY = INDEX_HTML.replace(/^[\s\S]*<body>|<\/body>[\s\S]*$/g, '').replace(/<script[\s\S]*?<\/script>/g, '');

/** What a test's `beforeEach` stubs so that main.ts runs in jsdom (as main.test.ts does). */
export function stubApp(): { runIdle: () => void } {
  let idle: (() => void)[] = [];
  vi.stubGlobal('requestIdleCallback', (cb: () => void) => idle.push(cb));
  stubBrowser();
  vi.stubGlobal('WebSocket', FakeSocket);
  vi.stubGlobal('ResizeObserver', class { observe(): void {} disconnect(): void {} });
  vi.stubGlobal('requestAnimationFrame', (cb: FrameRequestCallback) => {
    cb(performance.now());
    return 0;
  });
  vi.spyOn(console, 'warn').mockImplementation(() => {}); // no WebGL in jsdom
  return {
    runIdle: () => {
      const due = idle;
      idle = [];
      for (const fn of due) fn();
    },
  };
}

/**
 * Loads a fresh main.ts in the real index.html and returns its first socket, open and welcomed
 * with `features`. Preact then renders synchronously (its `debounceRendering`), so a test sees the
 * chrome as soon as the store changes.
 */
export async function startApp(features: string[] = ['focus', 'kitty', 'pause', 'snapshot']): Promise<FakeSocket> {
  vi.resetModules();
  FakeSocket.all = [];
  document.body.innerHTML = INDEX_BODY;
  await import('../main');
  const { options } = await import('preact'); // the instance main.ts uses
  options.debounceRendering = (cb) => cb();
  const ws = await vi.waitFor(() => FakeSocket.all[0] ?? Promise.reject(new Error('no socket yet')));
  ws.open();
  ws.receive({ type: 'welcome', supervisor_version: '0.0.1', features });
  return ws;
}
