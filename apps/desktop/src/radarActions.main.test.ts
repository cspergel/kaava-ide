// @vitest-environment jsdom
// main.ts's radar actions (the radar plan, Task 6), in jsdom with a fake WebSocket and Tauri
// (radar.main.test.ts's way):
// - nothing is sent by itself (CR6): a collision with a Working side sends no `interrupt` and no
//   `set_hold` until a click;
// - Interrupt asks first, once per session (Q9), and then sends exactly `interrupt` for the chosen
//   session; "Don't ask again" stops the question; a refusal says why;
// - Hold sends `set_hold`, the tab shows a Held chip whose click releases it, the banner reads
//   Release; an attach that says `held` shows the chip;
// - none of it without the `interrupt` feature.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import fixtures from '../../../crates/kaava-ipc/fixtures/radar_msgs.json';
import type { SessionInfo } from './protocol';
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
  /** The radar actions sent so far, as `type session [on]`. */
  acts(): string[] {
    return this.sent.filter((m) => m.type === 'interrupt' || m.type === 'set_hold').map((m) => `${m.type} ${m.session_id}${m.on === undefined ? '' : ` ${m.on}`}`);
  }
}

const INDEX_BODY = INDEX_HTML.replace(/^[\s\S]*<body>|<\/body>[\s\S]*$/g, '').replace(/<script[\s\S]*?<\/script>/g, '');
const claude = (id: number, more: Partial<SessionInfo> = {}): SessionInfo => ({ session_id: id, title: `S0${id} · Claude`, program: 'claude', alive: true, exit_code: null, ...more });
const L1 = fixtures.server.find((f) => f.name === 'collision_both_edited')!.json;
const BUSY = '✶ Claude Code';
const IDLE = '✳ Claude Code';

async function start(features: string[]): Promise<FakeSocket> {
  vi.resetModules();
  FakeSocket.all = [];
  document.head.querySelectorAll('style[data-kaava]').forEach((s) => s.remove());
  document.body.innerHTML = INDEX_BODY;
  await import('./main');
  const ws = await vi.waitFor(() => FakeSocket.all[0] ?? Promise.reject(new Error('no socket yet')));
  ws.open();
  ws.receive({ type: 'welcome', supervisor_version: '0.0.1', features });
  return ws;
}

const until = <T,>(get: () => T | null | undefined | false, what: string, timeout = 3000): Promise<T> =>
  vi.waitFor(() => get() || Promise.reject(new Error(`no ${what} yet`)), { timeout, interval: 5 }) as Promise<T>;
const settle = (ms: number): Promise<void> => new Promise((r) => setTimeout(r, ms));
const button = (root: ParentNode, label: string): HTMLButtonElement | undefined => [...root.querySelectorAll<HTMLButtonElement>('button')].find((b) => b.textContent === label);
const strip = (): HTMLElement | null => document.querySelector<HTMLElement>('#panes .pane.active .collision-strip .coll');
const tabOf = (id: number): HTMLElement => [...document.querySelectorAll<HTMLElement>('.tab')].find((t) => t.querySelector('.label')?.textContent === `S0${id} · Claude`)!;

/** Two Claude tabs colliding, S03 Working; the banner up on the shown one. */
async function colliding(features: string[]): Promise<FakeSocket> {
  const ws = await start(features);
  ws.receive({ type: 'sessions', sessions: [claude(2), claude(3)] });
  for (const id of [2, 3]) ws.receive({ type: 'signals', session_id: id, title: IDLE, cursor_hidden: false });
  ws.receive(L1);
  await until(strip, 'banner');
  ws.receive({ type: 'signals', session_id: 3, title: BUSY, cursor_hidden: false });
  return ws;
}

beforeEach(() => {
  vi.stubGlobal('requestIdleCallback', () => 0);
  stubBrowser();
  vi.stubGlobal('WebSocket', FakeSocket);
  vi.stubGlobal('ResizeObserver', class { observe(): void {} disconnect(): void {} });
  vi.stubGlobal('requestAnimationFrame', (cb: FrameRequestCallback) => (cb(performance.now()), 0));
  vi.spyOn(console, 'warn').mockImplementation(() => {});
  try {
    localStorage.clear();
  } catch {
    // no storage: nothing to clear
  }
});
afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe("main.ts's Interrupt and Hold", () => {
  it('sends nothing by itself, then asks once per session and sends exactly one interrupt per click', async () => {
    const ws = await colliding(['collisions', 'interrupt', 'signals']);
    const interrupt = await until(() => button(strip()!, 'Interrupt S03 · Claude'), 'Interrupt button');
    await settle(600);
    expect(ws.acts()).toEqual([]);
    interrupt.click();
    const ask = await until(() => document.querySelector('#overlays [role="dialog"]'), 'question');
    expect(ask.textContent).toContain('Interrupt S03 · Claude?');
    expect(ws.acts()).toEqual([]);
    button(ask, 'Interrupt')!.click();
    expect(ws.acts()).toEqual(['interrupt 3']);
    // The second time for the same session: no question.
    button(strip()!, 'Interrupt S03 · Claude')!.click();
    expect(document.querySelector('#overlays [role="dialog"]')).toBeNull();
    expect(ws.acts()).toEqual(['interrupt 3', 'interrupt 3']);
    // A refusal says why; nothing more is sent.
    ws.receive({ type: 'interrupt_refused', session_id: 3, reason: 'needs_you' });
    const note = await until(() => document.querySelector('#overlays [role="dialog"]'), 'note');
    expect(note.textContent).toContain('S03 · Claude is waiting for you: answer it first.');
    expect(ws.acts()).toEqual(['interrupt 3', 'interrupt 3']);
  });

  it('asks nothing after "Don\'t ask again", and Cancel sends nothing', async () => {
    const ws = await colliding(['collisions', 'interrupt', 'signals']);
    (await until(() => button(strip()!, 'Interrupt S03 · Claude'), 'Interrupt button')).click();
    let ask = await until(() => document.querySelector('#overlays [role="dialog"]'), 'question');
    button(ask, 'Cancel')!.click();
    expect(ws.acts()).toEqual([]);
    button(strip()!, 'Interrupt S03 · Claude')!.click();
    ask = await until(() => document.querySelector('#overlays [role="dialog"]'), 'question again');
    ask.querySelector<HTMLInputElement>('input[type="checkbox"]')!.click();
    button(ask, 'Interrupt')!.click();
    expect(ws.acts()).toEqual(['interrupt 3']);
    expect(localStorage.getItem('kaava.interrupt.noAsk')).toBe('1');
  });

  it('holds from the banner, shows Held on the tab, and the chip releases it', async () => {
    const ws = await colliding(['collisions', 'interrupt', 'signals']);
    (await until(() => button(strip()!, 'Hold'), 'Hold button')).click();
    expect(ws.acts()).toEqual(['set_hold 2 true']);
    const chip = await until(() => tabOf(2).querySelector<HTMLElement>('.held'), 'Held chip');
    expect(chip.textContent).toBe('Held');
    expect(chip.title).toContain("Kaava won't send it more messages; its current turn continues.");
    await until(() => button(strip()!, 'Release'), 'Release on the banner');
    chip.click();
    expect(ws.acts()).toEqual(['set_hold 2 true', 'set_hold 2 false']);
    expect(tabOf(2).querySelector('.held')).toBeNull();
    await until(() => button(strip()!, 'Hold'), 'Hold again');
  });

  it("shows the supervisor's Held on an attach (a reload of a held tab)", async () => {
    const ws = await start(['collisions', 'interrupt']);
    ws.receive({ type: 'sessions', sessions: [claude(2)] });
    await until(() => tabOf(2), 'tab');
    expect(tabOf(2).querySelector('.held')).toBeNull();
    ws.receive({ type: 'attached', session: claude(2, { held: true }), kitty_flags: 0 });
    await until(() => tabOf(2).querySelector('.held'), 'Held chip');
    expect(ws.acts()).toEqual([]);
  });

  it('Isolate (Task 7): the banner opens the popover, which asks for the plan; only its own click sends `isolate`', async () => {
    const ws = await colliding(['collisions', 'interrupt', 'isolate', 'signals']);
    const iso = (): string[] => ws.sent.filter((m) => String(m.type).startsWith('isolate')).map((m) => `${m.type} ${m.session_id}${m.plan_id ? ` ${m.plan_id}` : ''}`);
    await settle(600);
    expect(iso()).toEqual([]);
    (await until(() => button(strip()!, 'Isolate this session'), 'Isolate button')).click();
    expect(iso()).toEqual(['isolate_check 2']);
    const plan = (await import('../../../crates/kaava-ipc/fixtures/radar_actions_msgs.json')).default.server.find((f) => f.name === 'isolate_plan')!.json;
    ws.receive({ ...plan, session_id: 2, plan_id: '2-0' });
    const pop = await until(() => document.querySelector<HTMLElement>('#overlays .iso-pop'), 'Isolate popover');
    await until(() => button(pop, 'Isolate S02 · Claude'), 'Isolate S02 button');
    expect(iso()).toEqual(['isolate_check 2']);
    button(pop, 'Isolate S02 · Claude')!.click();
    expect(iso()).toEqual(['isolate_check 2', 'isolate 2 2-0']);
    expect(ws.sent.at(-1)!.prompt).toBe(plan.prompt);
    // Its prompt's receipts reach the popover; `isolated` only from the evidence.
    ws.receive({ type: 'receipt', id: 'isolate-2-0', session_id: 5, state: 'sent' });
    await until(() => /Its prompt was sent/.test(document.querySelector('#overlays .iso-pop')?.textContent ?? ''), 'receipt shown');
    ws.receive({ type: 'isolated', session_id: 2, new_session_id: 5, worktree: 'C:\\x', branch: 'worktree-kaava-s02' });
    await until(() => /own copy on worktree-kaava-s02/.test(document.querySelector('#overlays .iso-pop')?.textContent ?? ''), 'isolated shown');
  });

  it('offers neither without the `interrupt` feature', async () => {
    const ws = await colliding(['collisions', 'signals']);
    await settle(600);
    expect(button(strip()!, 'Interrupt S03 · Claude')).toBeUndefined();
    expect(button(strip()!, 'Hold')).toBeUndefined();
    expect(button(strip()!, 'Isolate this session')).toBeUndefined();
    expect(ws.acts()).toEqual([]);
  });
});
