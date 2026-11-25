// @vitest-environment jsdom
// main.ts itself, in jsdom: real xterm.js terminals and DOM, a fake WebSocket and Tauri. Checks
// the wiring of `focus` (protocol.ts): which tab is shown is told to a supervisor that lists the
// feature, on every tab switch, after every restore (a reconnect included) and for a tab the
// user just spawned; a supervisor that does not list it is never sent one.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { REFIND_DELAY_MS } from './reconnect';
import type { SessionInfo } from './protocol';
import INDEX_HTML from '../index.html?raw';
import { stubBrowser } from './testing/dom-terminal';

/** What `caret_blink` answers (lib.rs): Windows' caret blink time, or null for no blinking. */
const caret = vi.hoisted(() => ({ reply: (): Promise<number | null> => Promise.resolve(530) }));
/** Every Tauri command main.ts invoked, with its arguments. */
const tauri = vi.hoisted(() => ({ calls: [] as Array<[string, unknown]> }));
vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(async (cmd: string, args?: unknown) => {
    tauri.calls.push([cmd, args]);
    return cmd === 'caret_blink' ? caret.reply() : { port: 1, token: 'tok' };
  }),
}));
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

const session = (id: number): SessionInfo => ({ session_id: id, title: `S0${id} · Shell`, program: 'shell', alive: true, exit_code: null });

/** The real index.html's body (its markup is what main.ts runs in), without its script tag. */
const INDEX_BODY = INDEX_HTML.replace(/^[\s\S]*<body>|<\/body>[\s\S]*$/g, '')
  .replace(/<script[\s\S]*?<\/script>/g, '');

/** Loads a fresh main.ts and returns its first socket, open and welcomed with `features`. */
async function start(features: string[] | undefined): Promise<FakeSocket> {
  testStart = performance.now();
  tauri.calls = [];
  vi.resetModules();
  FakeSocket.all = [];
  document.body.innerHTML = INDEX_BODY;
  await import('./main');
  const ws = await vi.waitFor(() => FakeSocket.all[0] ?? Promise.reject(new Error('no socket yet')));
  ws.open();
  welcome(ws, features);
  return ws;
}

function welcome(ws: FakeSocket, features: string[] | undefined): void {
  ws.receive(features === undefined ? { type: 'welcome', supervisor_version: '0.0.1' } : { type: 'welcome', supervisor_version: '0.0.1', features });
}

/** Records every write main.ts makes to any terminal (parsed at once, so its callback runs at once). */
async function spyWrites(): Promise<string[]> {
  const { Terminal } = await import('@xterm/xterm'); // the instance main.ts uses
  const writes: string[] = [];
  vi.spyOn(Terminal.prototype, 'write').mockImplementation(function (this: unknown, data: string | Uint8Array, done?: () => void) {
    writes.push(typeof data === 'string' ? data : new TextDecoder().decode(data));
    done?.();
  });
  return writes;
}

/** When the current test started (`start`). */
let testStart = 0;

/**
 * The `kaava:switch` measures of the current test. Measures are global, and an earlier test's
 * terminals live on (each test loads main.ts afresh), so one of them can finish parsing and record
 * a measure during a later test: only those that started in this test are its own.
 */
const switches = (): PerformanceMeasure[] =>
  (performance.getEntriesByName('kaava:switch') as PerformanceMeasure[]).filter((m) => m.startTime >= testStart);

const tabButtons = (): HTMLButtonElement[] => [...document.querySelectorAll<HTMLButtonElement>('#tabs button.tab')];

/** What main.ts asked to run in idle time (`requestIdleCallback`), not run until `runIdle`. */
let idleQueue: (() => void)[] = [];
const runIdle = (): void => {
  const due = idleQueue;
  idleQueue = [];
  for (const fn of due) fn();
};

beforeEach(() => {
  idleQueue = [];
  vi.stubGlobal('requestIdleCallback', (cb: () => void) => idleQueue.push(cb));
  stubBrowser();
  vi.stubGlobal('WebSocket', FakeSocket);
  vi.stubGlobal('ResizeObserver', class { observe(): void {} disconnect(): void {} });
  // The next frame at once: a switch is measured in the same task as the parse that ends it, so a
  // test needs no delay to see that a measure was (or was not) made.
  vi.stubGlobal('requestAnimationFrame', (cb: FrameRequestCallback) => {
    cb(performance.now());
    return 0;
  });
  vi.spyOn(console, 'warn').mockImplementation(() => {}); // no WebGL in jsdom: the DOM renderer is used
});

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  delete (document as { visibilityState?: unknown }).visibilityState; // setVisibility's, if any
});

/** The page hidden or shown, as WebView2 does it when the desktop minimizes or restores the window. */
function setVisibility(state: 'hidden' | 'visible'): void {
  Object.defineProperty(document, 'visibilityState', { configurable: true, get: () => state });
  document.dispatchEvent(new Event('visibilitychange'));
}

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

describe('main.ts streams only the tab shown from a supervisor that lists `pause`', () => {
  const FEATURES = ['focus', 'kitty', 'pause'];

  it('after the restore, attaches the shown tab and pauses the hidden ones', async () => {
    const ws = await start(FEATURES);
    const from = ws.sent.length;
    ws.receive({ type: 'sessions', sessions: [session(1), session(2), session(3)] });
    expect(ws.since(from)).toEqual(['focus 1', 'attach 1', 'pause 2', 'pause 3', 'focus 1']);
  });

  it('on a tab switch, pauses the tab left and resumes the tab shown', async () => {
    const ws = await start(FEATURES);
    ws.receive({ type: 'sessions', sessions: [session(1), session(2)] });
    ws.receive({ type: 'attached', session: session(1), kitty_flags: 0 });
    const from = ws.sent.length;
    tabButtons()[1].click();
    // Its size first: it was never attached, so the PTY may be at any size.
    expect(ws.since(from)).toEqual(['pause 1', 'resize 2', 'resume 2', 'focus 2']);
    ws.receive({ type: 'attached', session: session(2), kitty_flags: 0 });
    const back = ws.sent.length;
    tabButtons()[0].click();
    expect(ws.since(back)).toEqual(['pause 2', 'resume 1', 'focus 1']);
  });

  it('for a tab it spawned, pauses the one it replaces and attaches the new one', async () => {
    const ws = await start(FEATURES);
    ws.receive({ type: 'sessions', sessions: [session(1)] });
    ws.receive({ type: 'attached', session: session(1), kitty_flags: 0 });
    const from = ws.sent.length;
    ws.receive({ type: 'spawned', session: session(7) });
    expect(ws.since(from)).toEqual(['pause 1', 'focus 7', 'attach 7']);
  });

  it('after a reconnect, attaches the tab still shown and pauses the rest', async () => {
    const ws = await start(FEATURES);
    ws.receive({ type: 'sessions', sessions: [session(1), session(2)] });
    tabButtons()[1].click();
    ws.drop();
    const again = await vi.waitFor(() => FakeSocket.all[1] ?? Promise.reject(new Error('no reconnect yet')), { timeout: REFIND_DELAY_MS + 2000 });
    again.open();
    welcome(again, FEATURES);
    const from = again.sent.length;
    again.receive({ type: 'sessions', sessions: [session(1), session(2)] });
    expect(again.since(from)).toEqual(['pause 1', 'attach 2', 'focus 2']);
  });

  it('marks a hidden tab that has new output, until it is shown; never the tab shown', async () => {
    const ws = await start(FEATURES);
    ws.receive({ type: 'sessions', sessions: [session(1), session(2)] });
    ws.receive({ type: 'activity', session_id: 1 });
    ws.receive({ type: 'activity', session_id: 2 });
    expect(tabButtons().map((b) => b.classList.contains('activity'))).toEqual([false, true]);
    tabButtons()[1].click();
    expect(tabButtons().map((b) => b.classList.contains('activity'))).toEqual([false, false]);
  });

  it('appends a catch-up to the terminal it kept, and times the switch; a plain attached still resets', async () => {
    const ws = await start(FEATURES);
    ws.receive({ type: 'sessions', sessions: [session(1), session(2)] });
    ws.receive({ type: 'attached', session: session(1), kitty_flags: 0 });
    tabButtons()[1].click(); // resume 2
    const { Terminal } = await import('@xterm/xterm'); // the instance main.ts uses
    const writes: string[] = [];
    vi.spyOn(Terminal.prototype, 'write').mockImplementation(function (this: unknown, data: string | Uint8Array, done?: () => void) {
      writes.push(typeof data === 'string' ? data : new TextDecoder().decode(data));
      done?.();
    });
    ws.receive({ type: 'attached', session: session(2), kitty_flags: 0, catch_up: true });
    ws.receiveOutput(2, 'what it missed');
    expect(writes).toEqual(['', '', 'what it missed']); // the kitty-flags and replay markers, then the catch-up: no reset
    await vi.waitFor(() => expect(switches()).toHaveLength(1));
    expect(switches()[0].detail).toEqual({ session: 2, bytes: 14 });
    writes.length = 0;
    ws.receive({ type: 'attached', session: session(2), kitty_flags: 0 });
    expect(writes[0]).toBe('\x1bc\x1b[?25h');
  });

  // Stale messages: a reply or resync queued before a later pause or switch arrives after it.

  it('a late attached for a tab paused meanwhile does not leave it paused when shown again', async () => {
    const ws = await start(FEATURES);
    ws.receive({ type: 'sessions', sessions: [session(1), session(2)] });
    ws.receive({ type: 'attached', session: session(1), kitty_flags: 0 });
    tabButtons()[1].click(); // pause 1, resume 2
    tabButtons()[0].click(); // pause 2, resume 1 -- before 2's attached arrives
    ws.receive({ type: 'attached', session: session(2), kitty_flags: 0, catch_up: true }); // in flight
    ws.receive({ type: 'attached', session: session(1), kitty_flags: 0, catch_up: true });
    const from = ws.sent.length;
    tabButtons()[1].click();
    expect(ws.since(from)).toEqual(['pause 1', 'resume 2', 'focus 2']);
  });

  it('an unsolicited resync of a tab that was paused meanwhile leaves it paused', async () => {
    const ws = await start(FEATURES);
    ws.receive({ type: 'sessions', sessions: [session(1), session(2)] });
    ws.receive({ type: 'attached', session: session(1), kitty_flags: 0 });
    tabButtons()[1].click(); // pause 1
    ws.receive({ type: 'attached', session: session(2), kitty_flags: 0, catch_up: true });
    ws.receiveOutput(2, '');
    tabButtons()[0].click(); // pause 2
    ws.receive({ type: 'attached', session: session(2), kitty_flags: 0 }); // a resync queued before the pause
    ws.receiveOutput(2, 'whole scrollback');
    ws.receive({ type: 'attached', session: session(1), kitty_flags: 0, catch_up: true });
    const from = ws.sent.length;
    tabButtons()[1].click();
    expect(ws.since(from)).toEqual(['pause 1', 'resume 2', 'focus 2']);
  });

  it('a catch-up that arrives after the tab was left again is written as a catch-up, and times nothing', async () => {
    const ws = await start(FEATURES);
    ws.receive({ type: 'sessions', sessions: [session(1), session(2)] });
    ws.receive({ type: 'attached', session: session(1), kitty_flags: 0 });
    const writes = await spyWrites();
    tabButtons()[1].click(); // resume 2: the switch is timed
    tabButtons()[0].click(); // pause 2 before its catch-up came
    ws.receive({ type: 'attached', session: session(2), kitty_flags: 0, catch_up: true });
    ws.receiveOutput(2, 'what it missed');
    expect(writes).toEqual(['', '', 'what it missed']); // no reset
    expect(switches()).toHaveLength(0);
  });

  it('a switch whose catch-up never came does not time a later resync', async () => {
    const ws = await start(FEATURES);
    ws.receive({ type: 'sessions', sessions: [session(1), session(2), session(3)] });
    ws.receive({ type: 'attached', session: session(1), kitty_flags: 0 });
    await spyWrites();
    tabButtons()[1].click(); // resume 2, timed; its lane is dropped by the next pause
    tabButtons()[2].click(); // pause 2, resume 3: the next switch
    ws.receive({ type: 'attached', session: session(2), kitty_flags: 0 }); // a resync, long after
    ws.receiveOutput(2, 'replay');
    expect(switches()).toHaveLength(0);
    ws.receive({ type: 'attached', session: session(3), kitty_flags: 0, catch_up: true });
    ws.receiveOutput(2, 'x');
    ws.receiveOutput(3, 'caught up');
    await vi.waitFor(() => expect(switches()).toHaveLength(1));
    expect(switches()[0].detail).toEqual({ session: 3, bytes: 9 });
  });

  it('a switch disarms the previous one even when the tab left is not paused', async () => {
    const ws = await start(FEATURES);
    ws.receive({ type: 'sessions', sessions: [session(1), { ...session(2), alive: false, exit_code: 0 }, session(3)] });
    ws.receive({ type: 'attached', session: session(1), kitty_flags: 0 });
    await spyWrites();
    tabButtons()[1].click(); // resume 2 (an ended tab restored hidden), timed
    ws.receive({ type: 'attached', session: { ...session(2), alive: false, exit_code: 0 }, kitty_flags: 0 });
    tabButtons()[2].click(); // 2 has ended: not paused; the next switch all the same
    ws.receiveOutput(2, 'its screen');
    expect(switches()).toHaveLength(0);
  });

  it('activity that was on its way when the tab was shown does not mark it', async () => {
    const ws = await start(FEATURES);
    ws.receive({ type: 'sessions', sessions: [session(1), session(2)] });
    tabButtons()[1].click();
    ws.receive({ type: 'activity', session_id: 2 }); // sent while it was paused
    expect(tabButtons().map((b) => b.classList.contains('activity'))).toEqual([false, false]);
  });

  it('a switch while the connection is down is what the restore attaches', async () => {
    const ws = await start(FEATURES);
    ws.receive({ type: 'sessions', sessions: [session(1), session(2), session(3)] });
    ws.drop();
    tabButtons()[2].click(); // nothing is sent: there is no connection
    const again = await vi.waitFor(() => FakeSocket.all[1] ?? Promise.reject(new Error('no reconnect yet')), { timeout: REFIND_DELAY_MS + 2000 });
    again.open();
    welcome(again, FEATURES);
    tabButtons()[1].click(); // welcomed, not yet restored: nothing is paused or resumed yet
    const from = again.sent.length;
    again.receive({ type: 'sessions', sessions: [session(1), session(2), session(3)] });
    expect(again.since(from)).toEqual(['pause 1', 'attach 2', 'pause 3', 'focus 2']);
    expect(again.sent.filter((m) => m.type === 'pause' || m.type === 'resume')).toHaveLength(2);
  });

  // Ended sessions have no more output: pausing them saves nothing.

  it('neither pauses nor resumes a tab whose session has ended once it shows the end', async () => {
    const ws = await start(FEATURES);
    ws.receive({ type: 'sessions', sessions: [session(1), session(2)] });
    ws.receive({ type: 'attached', session: session(1), kitty_flags: 0 });
    ws.receive({ type: 'exited', session_id: 1, exit_code: 0 });
    const from = ws.sent.length;
    tabButtons()[1].click();
    expect(ws.since(from)).toEqual(['resize 2', 'resume 2', 'focus 2']);
    const back = ws.sent.length;
    tabButtons()[0].click();
    expect(ws.since(back)).toEqual(['pause 2', 'focus 1']);
  });

  it('resumes an ended tab that was restored hidden, once, to show its screen', async () => {
    const ws = await start(FEATURES);
    ws.receive({ type: 'sessions', sessions: [session(1), { ...session(2), alive: false, exit_code: 1 }] });
    const from = ws.sent.length;
    tabButtons()[1].click();
    expect(ws.since(from)).toEqual(['pause 1', 'resume 2', 'focus 2']);
    ws.receive({ type: 'attached', session: { ...session(2), alive: false, exit_code: 1 }, kitty_flags: 0 });
    ws.receiveOutput(2, 'its screen');
    ws.receive({ type: 'exited', session_id: 2, exit_code: 1 });
    tabButtons()[0].click();
    const back = ws.sent.length;
    tabButtons()[1].click();
    expect(ws.since(back)).toEqual(['pause 1', 'focus 2']);
  });

  it('marks a hidden tab whose session ended as exited', async () => {
    const ws = await start(FEATURES);
    ws.receive({ type: 'sessions', sessions: [session(1), session(2)] });
    ws.receive({ type: 'exited', session_id: 2, exit_code: 0 });
    expect(tabButtons().map((b) => b.classList.contains('exited'))).toEqual([false, true]);
  });
});

describe('main.ts pauses the tab shown while the page is hidden (the window minimized), and catches it up when shown', () => {
  const FEATURES = ['focus', 'kitty', 'pause'];
  const restores = (): PerformanceMeasure[] =>
    (performance.getEntriesByName('kaava:restore') as PerformanceMeasure[]).filter((m) => m.startTime >= testStart);

  it('hidden: the tab shown is paused; shown: it is resumed, its catch-up appended and timed', async () => {
    const ws = await start(FEATURES);
    ws.receive({ type: 'sessions', sessions: [session(1), session(2)] });
    ws.receive({ type: 'attached', session: session(1), kitty_flags: 0 });
    const from = ws.sent.length;
    setVisibility('hidden');
    expect(ws.since(from)).toEqual(['pause 1']);
    const shown = ws.sent.length;
    setVisibility('visible');
    expect(ws.since(shown)).toEqual(['resume 1']);
    const writes = await spyWrites();
    ws.receive({ type: 'attached', session: session(1), kitty_flags: 0, catch_up: true });
    ws.receiveOutput(1, 'what arrived meanwhile');
    expect(writes).toEqual(['', '', 'what arrived meanwhile']); // no reset: appended to what it had
    await vi.waitFor(() => expect(restores()).toHaveLength(1));
    expect(restores()[0].detail).toEqual({ session: 1, bytes: 22 });
    expect(switches()).toHaveLength(0);
  });

  it('tab switches still pause and resume as before once the page is shown again', async () => {
    const ws = await start(FEATURES);
    ws.receive({ type: 'sessions', sessions: [session(1), session(2)] });
    ws.receive({ type: 'attached', session: session(1), kitty_flags: 0 });
    setVisibility('hidden');
    setVisibility('visible');
    ws.receive({ type: 'attached', session: session(1), kitty_flags: 0, catch_up: true });
    const from = ws.sent.length;
    tabButtons()[1].click();
    expect(ws.since(from)).toEqual(['pause 1', 'resize 2', 'resume 2', 'focus 2']);
  });

  it('a reconnect while hidden pauses the tab shown as well; showing the page resumes it', async () => {
    const ws = await start(FEATURES);
    ws.receive({ type: 'sessions', sessions: [session(1), session(2)] });
    setVisibility('hidden');
    ws.drop();
    const again = await vi.waitFor(() => FakeSocket.all[1] ?? Promise.reject(new Error('no reconnect yet')), { timeout: REFIND_DELAY_MS + 2000 });
    again.open();
    welcome(again, FEATURES);
    const from = again.sent.length;
    again.receive({ type: 'sessions', sessions: [session(1), session(2)] });
    expect(again.since(from)).toEqual(['pause 1', 'pause 2', 'focus 1']);
    const shown = again.sent.length;
    setVisibility('visible');
    // Its size first, as for any tab not attached on this connection.
    expect(again.since(shown)).toEqual(['resize 1', 'resume 1']);
  });

  it('an ended tab is not paused; a supervisor without pause is sent nothing', async () => {
    const ws = await start(FEATURES);
    ws.receive({ type: 'sessions', sessions: [session(1)] });
    ws.receive({ type: 'attached', session: session(1), kitty_flags: 0 });
    ws.receive({ type: 'exited', session_id: 1, exit_code: 0 });
    const from = ws.sent.length;
    setVisibility('hidden');
    setVisibility('visible');
    expect(ws.since(from)).toEqual([]);
    const old = await start(['focus']);
    old.receive({ type: 'sessions', sessions: [session(1)] });
    const before = old.sent.length;
    setVisibility('hidden');
    setVisibility('visible');
    expect(old.since(before)).toEqual([]);
  });
});

describe("main.ts's terminal wiring answers kitty's query live, never in a replay", () => {
  const inputs = (ws: FakeSocket) => ws.sent.filter((m) => m.type === 'input').map((m) => m.data);

  it('the replayed `CSI ? u` is swallowed, the live one answered once with the flags', async () => {
    const ws = await start(['focus', 'kitty']);
    ws.receive({ type: 'sessions', sessions: [session(1)] });
    ws.receive({ type: 'attached', session: session(1), kitty_flags: 5 });
    ws.receiveOutput(1, 'old prompt\x1b[?u'); // the replay: Claude asked this long ago
    ws.receiveOutput(1, 'now\x1b[?u'); // live
    await vi.waitFor(() => expect(inputs(ws)).toContain('\x1b[?5u'));
    await new Promise((r) => setTimeout(r, 50));
    expect(inputs(ws)).toEqual(['\x1b[?5u']);
  });

  it('is not answered at all for a supervisor that does not track kitty flags', async () => {
    const ws = await start(['focus']);
    ws.receive({ type: 'sessions', sessions: [session(1)] });
    ws.receive({ type: 'attached', session: session(1), kitty_flags: 0 });
    ws.receiveOutput(1, '');
    ws.receiveOutput(1, 'now\x1b[?u\x1b[c');
    await vi.waitFor(() => expect(inputs(ws).length).toBeGreaterThan(0));
    await new Promise((r) => setTimeout(r, 50));
    expect(inputs(ws)).toEqual(['\x1b[?1;2c']); // xterm.js's own DA1 reply only
  });
});

describe("main.ts follows Windows' caret blink setting (lib.rs `caret_blink`), as Windows Terminal does", () => {
  /** The terminals main.ts opens from now on. */
  async function opened(): Promise<Array<{ options: { cursorBlink?: boolean } }>> {
    const { Terminal } = await import('@xterm/xterm'); // the instance main.ts uses
    const terms: Array<{ options: { cursorBlink?: boolean } }> = [];
    const open = Terminal.prototype.open;
    vi.spyOn(Terminal.prototype, 'open').mockImplementation(function (this: InstanceType<typeof Terminal>, el: HTMLElement) {
      terms.push(this);
      open.call(this, el);
    });
    return terms;
  }

  afterEach(() => {
    caret.reply = () => Promise.resolve(530);
  });

  it('blinks at a caret blink time', async () => {
    const ws = await start(['focus']);
    const terms = await opened();
    ws.receive({ type: 'sessions', sessions: [session(1)] });
    expect(terms.map((t) => t.options.cursorBlink)).toEqual([true]);
  });

  it('does not blink when Windows has caret blinking turned off', async () => {
    caret.reply = () => Promise.resolve(null);
    const ws = await start(['focus']);
    const terms = await opened();
    ws.receive({ type: 'sessions', sessions: [session(1), session(2)] });
    expect(terms.map((t) => t.options.cursorBlink)).toEqual([false, false]);
  });

  it('a tab made before the setting was read stops blinking once it is', async () => {
    let answer: (ms: number | null) => void = () => {};
    caret.reply = () => new Promise((resolve) => (answer = resolve));
    const ws = await start(['focus']);
    const terms = await opened();
    ws.receive({ type: 'sessions', sessions: [session(1)] });
    expect(terms.map((t) => t.options.cursorBlink)).toEqual([true]);
    answer(null);
    await vi.waitFor(() => expect(terms.map((t) => t.options.cursorBlink)).toEqual([false]));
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

describe('main.ts draws a snapshot at the size it was taken at, then fits (FEATURE_SNAPSHOT)', () => {
  const FEATURES = ['focus', 'kitty', 'pause', 'snapshot'];
  const resizes = (ws: FakeSocket, id: number) => ws.sent.filter((m) => m.type === 'resize' && m.session_id === id).map((m) => `${m.cols}x${m.rows}`);
  /** The size the panes fit to (jsdom lays nothing out: the fit addon is told). */
  async function fitsTo(cols: number, rows: number): Promise<void> {
    const { FitAddon } = await import('@xterm/addon-fit'); // the instance main.ts uses
    vi.spyOn(FitAddon.prototype, 'proposeDimensions').mockReturnValue({ cols, rows });
  }
  /** The terminals main.ts made, in order, as xterm.js sees its own size. */
  async function terminals(): Promise<{ cols: number; rows: number }[]> {
    const { Terminal } = await import('@xterm/xterm');
    return made.filter((t) => t instanceof Terminal);
  }
  let made: { cols: number; rows: number }[] = [];
  beforeEach(async () => {
    made = [];
  });
  async function trackTerminals(): Promise<void> {
    const { Terminal } = await import('@xterm/xterm');
    const open = Terminal.prototype.open;
    vi.spyOn(Terminal.prototype, 'open').mockImplementation(function (this: InstanceType<typeof Terminal>, el: HTMLElement) {
      made.push(this);
      open.call(this, el);
    });
  }

  it('after a snapshot the tab shown is fitted, and its size sent once', async () => {
    const ws = await start(FEATURES);
    await fitsTo(90, 20);
    await trackTerminals();
    ws.receive({ type: 'sessions', sessions: [session(1)] });
    const [term] = (await terminals()).slice(-1);
    // What xterm.js does, in order: each resize, and each write as it finishes parsing.
    const events: string[] = [];
    const { Terminal } = await import('@xterm/xterm');
    const resize = Terminal.prototype.resize;
    vi.spyOn(Terminal.prototype, 'resize').mockImplementation(function (this: InstanceType<typeof Terminal>, cols: number, rows: number) {
      if (this === term) events.push(`resize ${cols}x${rows}`);
      resize.call(this, cols, rows);
    });
    const write = Terminal.prototype.write;
    vi.spyOn(Terminal.prototype, 'write').mockImplementation(function (this: InstanceType<typeof Terminal>, data: string | Uint8Array, done?: () => void) {
      const text = typeof data === 'string' ? data : new TextDecoder().decode(data);
      write.call(this, data, () => {
        if (this === term && text) events.push(`parsed ${text === '\x1bc\x1b[?25h' ? 'reset' : text}`);
        done?.();
      });
    });
    ws.receive({ type: 'attached', session: session(1), kitty_flags: 0, cols: 50, rows: 10 });
    expect(resizes(ws, 1), 'the PTY is at the snapshot size: nothing to send at attached').toEqual([]);
    ws.receiveOutput(1, 'snapshot');
    await vi.waitFor(() => expect(resizes(ws, 1)).toEqual(['90x20']));
    // Reset, sized as taken, drawn, then fitted.
    expect(events).toEqual(['parsed reset', 'resize 50x10', 'parsed snapshot', 'resize 90x20']);
    await new Promise((r) => setTimeout(r, 150)); // longer than the resize debounce
    expect(resizes(ws, 1), 'sent twice').toEqual(['90x20']);
  });

  it('a snapshot already at the pane size sends no resize', async () => {
    const ws = await start(FEATURES);
    await fitsTo(90, 20);
    ws.receive({ type: 'sessions', sessions: [session(1)] });
    ws.receive({ type: 'attached', session: session(1), kitty_flags: 0, cols: 90, rows: 20 });
    ws.receiveOutput(1, 'snapshot');
    await new Promise((r) => setTimeout(r, 150));
    expect(resizes(ws, 1)).toEqual([]);
  });

  it('an older supervisor (no size) still gets the terminal size at attach', async () => {
    const ws = await start(['focus', 'kitty', 'pause']);
    await fitsTo(90, 20);
    await trackTerminals();
    ws.receive({ type: 'sessions', sessions: [session(1)] });
    const [term] = (await terminals()).slice(-1);
    ws.receive({ type: 'attached', session: session(1), kitty_flags: 0 });
    expect(resizes(ws, 1)).toEqual([`${term.cols}x${term.rows}`]);
  });

  /** The fit addon proposes `pane` for the tabs' terminals, and `measured` for main.ts's measuring one (no scrollback). */
  async function fitsAs(pane: [number, number], measured: [number, number]): Promise<void> {
    const { FitAddon } = await import('@xterm/addon-fit');
    vi.spyOn(FitAddon.prototype, 'proposeDimensions').mockImplementation(function (this: { _terminal?: { options: { scrollback?: number } } }) {
      const [cols, rows] = this._terminal?.options.scrollback === 0 ? measured : pane;
      return { cols, rows };
    });
  }

  it('a hidden tab is fitted, and its PTY given that size, before it is resumed: its snapshot comes at the pane size', async () => {
    const ws = await start(FEATURES);
    // As in WebView2: the measuring terminal (DOM renderer) fits fewer columns than a shown one (WebGL).
    await fitsAs([90, 20], [88, 20]);
    await trackTerminals();
    ws.receive({ type: 'sessions', sessions: [session(1), session(2)] });
    const [, hiddenTerm] = (await terminals()).slice(-2);
    ws.receive({ type: 'attached', session: session(1), kitty_flags: 0, cols: 90, rows: 20 });
    ws.receiveOutput(1, 'shown');
    expect(`${hiddenTerm.cols}x${hiddenTerm.rows}`, 'created at the measured size').toBe('88x20');
    const from = ws.sent.length;
    tabButtons()[1].click();
    expect(ws.since(from)).toEqual(['pause 1', 'resize 2', 'resume 2', 'focus 2']);
    expect(resizes(ws, 2)).toEqual(['90x20']);
    ws.receive({ type: 'attached', session: session(2), kitty_flags: 0, cols: 90, rows: 20 });
    ws.receiveOutput(2, 'snapshot');
    await new Promise((r) => setTimeout(r, 150));
    expect(resizes(ws, 2), 'resized again after the snapshot').toEqual(['90x20']);
    expect(`${hiddenTerm.cols}x${hiddenTerm.rows}`).toBe('90x20');
  });

  it("after a restore, the hidden tabs' snapshots are drawn in idle time, one at a time, at the shown tab's size", async () => {
    const ws = await start(FEATURES);
    await fitsAs([90, 20], [88, 20]);
    ws.receive({ type: 'sessions', sessions: [session(1), session(2), session(3), session(4), session(5)] });
    ws.receive({ type: 'attached', session: session(1), kitty_flags: 0, cols: 90, rows: 20 });
    ws.receiveOutput(1, 'shown');
    // 3 floods (held: its activity, and no attached); 4 the supervisor attached by itself (light output).
    ws.receive({ type: 'activity', session_id: 3 });
    ws.receive({ type: 'attached', session: session(4), kitty_flags: 0, cols: 80, rows: 24 });
    ws.receiveOutput(4, 'light');
    const from = ws.sent.length;
    runIdle();
    expect(ws.since(from)).toEqual(['resize 2', 'resume 2']);
    expect(resizes(ws, 2)).toEqual(['90x20']);
    runIdle();
    expect(ws.since(from), 'a second one while the first is drawn').toEqual(['resize 2', 'resume 2']);
    ws.receive({ type: 'attached', session: session(2), kitty_flags: 0, cols: 90, rows: 20 });
    ws.receiveOutput(2, 'drawn hidden');
    await vi.waitFor(() => expect(ws.since(from)).toEqual(['resize 2', 'resume 2', 'pause 2']));
    runIdle();
    expect(ws.since(from).slice(3)).toEqual(['resize 5', 'resume 5']);
    ws.receive({ type: 'attached', session: session(5), kitty_flags: 0, cols: 90, rows: 20 });
    ws.receiveOutput(5, 'drawn hidden');
    await vi.waitFor(() => expect(ws.since(from).slice(5)).toEqual(['pause 5']));
    runIdle();
    expect(ws.since(from).length, 'only the quiet tabs never drawn').toBe(6);
    // Shown later: only a catch-up, at the size it already has.
    const shown = ws.sent.length;
    tabButtons()[1].click();
    expect(ws.since(shown)).toEqual(['pause 1', 'resume 2', 'focus 2']);
  });

  it('a tab shown while its snapshot is drawn in the background streams on', async () => {
    const ws = await start(FEATURES);
    await fitsTo(90, 20);
    ws.receive({ type: 'sessions', sessions: [session(1), session(2)] });
    ws.receive({ type: 'attached', session: session(1), kitty_flags: 0, cols: 90, rows: 20 });
    runIdle();
    const from = ws.sent.length;
    tabButtons()[1].click();
    expect(ws.since(from), 'resumed twice').toEqual(['pause 1', 'focus 2']);
    ws.receive({ type: 'attached', session: session(2), kitty_flags: 0, cols: 90, rows: 20 });
    ws.receiveOutput(2, 'snapshot');
    await new Promise((r) => setTimeout(r, 100));
    expect(ws.since(from), 'paused though shown').toEqual(['pause 1', 'focus 2']);
  });

  it('a background draw whose snapshot does not come is given up after 5 s: the tab is paused again', async () => {
    const ws = await start(FEATURES);
    await fitsTo(90, 20);
    ws.receive({ type: 'sessions', sessions: [session(1), session(2), session(3)] });
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    try {
      runIdle();
      const from = ws.sent.length;
      vi.advanceTimersByTime(4999);
      expect(ws.since(from)).toEqual([]);
      vi.advanceTimersByTime(1);
      expect(ws.since(from)).toEqual(['pause 2']);
      runIdle();
      expect(ws.since(from)).toEqual(['pause 2', 'resize 3', 'resume 3']);
    } finally {
      vi.useRealTimers();
    }
  });

  it('a supervisor without snapshots gets no background draws (each would be a whole raw replay)', async () => {
    const ws = await start(['focus', 'kitty', 'pause']);
    await fitsTo(90, 20);
    ws.receive({ type: 'sessions', sessions: [session(1), session(2)] });
    const from = ws.sent.length;
    runIdle();
    expect(ws.since(from)).toEqual([]);
  });

  it("a hidden tab's large frame is parsed in slices that end at line ends; the shown tab's whole", async () => {
    const ws = await start(FEATURES);
    await fitsTo(90, 20);
    await trackTerminals();
    ws.receive({ type: 'sessions', sessions: [session(1), session(2)] });
    const [shownTerm, hiddenTerm] = (await terminals()).slice(-2);
    const { Terminal } = await import('@xterm/xterm');
    // Recorded, not parsed (a DOM-rendered terminal in jsdom takes seconds over 300 KB).
    const written = new Map<unknown, string[]>();
    vi.spyOn(Terminal.prototype, 'write').mockImplementation(function (this: InstanceType<typeof Terminal>, data: string | Uint8Array, done?: () => void) {
      if (typeof data !== 'string') written.set(this, [...(written.get(this) ?? []), new TextDecoder().decode(data)]);
      done?.();
    });
    const frame = Array.from({ length: 3000 }, (_, i) => `line ${i} ${'x'.repeat(40)}\r\n`).join(''); // about 150 KB
    ws.receive({ type: 'attached', session: session(1), kitty_flags: 0, cols: 90, rows: 20 });
    ws.receiveOutput(1, frame);
    ws.receive({ type: 'attached', session: session(2), kitty_flags: 0, cols: 90, rows: 20 });
    ws.receiveOutput(2, frame);
    expect(written.get(shownTerm)).toEqual([frame]);
    const slices = written.get(hiddenTerm)!;
    expect(slices.length).toBe(3);
    expect(slices.join('')).toBe(frame);
    for (const slice of slices.slice(0, -1)) expect(slice.endsWith('\n')).toBe(true);
  });

  it('a hidden tab restored with a snapshot is fitted when it is shown, not before', async () => {
    const ws = await start(FEATURES);
    await fitsTo(90, 20);
    await trackTerminals();
    ws.receive({ type: 'sessions', sessions: [session(1), session(2)] });
    const [, hiddenTerm] = (await terminals()).slice(-2);
    ws.receive({ type: 'attached', session: session(1), kitty_flags: 0, cols: 90, rows: 20 });
    ws.receiveOutput(1, 'shown');
    // The hidden tab comes back by itself after its session's flood: a snapshot at 50x10.
    ws.receive({ type: 'attached', session: session(2), kitty_flags: 0, cols: 50, rows: 10 });
    ws.receiveOutput(2, 'hidden');
    await vi.waitFor(() => expect(`${hiddenTerm.cols}x${hiddenTerm.rows}`).toBe('50x10'));
    await new Promise((r) => setTimeout(r, 150));
    expect(resizes(ws, 2), 'a hidden tab was fitted').toEqual([]);
    tabButtons()[1].click();
    expect(`${hiddenTerm.cols}x${hiddenTerm.rows}`).toBe('90x20');
    await vi.waitFor(() => expect(resizes(ws, 2)).toEqual(['90x20']));
  });
});

describe('main.ts marks the first output a shown tab drew (the UI perf harness times startup to it)', () => {
  const marks = (): PerformanceEntry[] => performance.getEntriesByName('kaava:first-output').filter((m) => m.startTime >= testStart);

  it("once, at the shown tab's first output; not for a hidden tab, an empty frame or later output", async () => {
    const ws = await start(['focus', 'kitty', 'pause']);
    ws.receive({ type: 'sessions', sessions: [session(1), session(2)] });
    ws.receive({ type: 'attached', session: session(1), kitty_flags: 0 });
    ws.receiveOutput(2, 'hidden output'); // tab 2 is not shown
    ws.receiveOutput(1, ''); // a header-only replay: nothing drawn
    await new Promise((r) => setTimeout(r, 50));
    expect(marks()).toHaveLength(0);
    ws.receiveOutput(1, 'PS C:\\> ');
    await vi.waitFor(() => expect(marks()).toHaveLength(1));
    ws.receiveOutput(1, 'more');
    tabButtons()[1].click();
    ws.receiveOutput(2, 'later');
    await new Promise((r) => setTimeout(r, 50));
    expect(marks()).toHaveLength(1);
  });
});

describe('main.ts places the window once, where a supervisor that keeps state kept it', () => {
  const placements = (): unknown[] => tauri.calls.filter(([cmd]) => cmd === 'place_window').map(([, args]) => args);
  const W = { monitor: '\\\\.\\DISPLAY2', x: -1928, y: -8, width: 1600, height: 900, dpi: 144, maximized: true };

  it('asks for its state first, then for the list, and places the window with the saved placement, once', async () => {
    const ws = await start(['focus', 'persist']);
    const types = ws.sent.map((m) => m.type);
    expect(types.filter((t) => t === 'load_state'), 'asked once').toHaveLength(1);
    expect(types, 'the list before the state: it would have no kept sessions').not.toContain('list');
    expect(ws.sent.at(-1)).toEqual({ type: 'load_state', client: 'desktop' });
    expect(placements(), 'placed before the state came').toEqual([]);
    ws.receive({ type: 'state', restore_mode: 'tabs_and_screens', retention_days: 7, window: W, tabs: [], settings: {} });
    expect(placements()).toEqual([{ placement: W }]);
    expect(ws.sent.at(-1), 'the list once the state came').toEqual({ type: 'list' });
    ws.receive({ type: 'state', restore_mode: 'tabs_and_screens', retention_days: 7, tabs: [], settings: {} });
    expect(placements(), 'placed again').toEqual([{ placement: W }]);
  });

  it('a state with no window kept places it where Windows puts it', async () => {
    const ws = await start(['persist']);
    ws.receive({ type: 'state', restore_mode: 'tabs', retention_days: 7, tabs: [], settings: {} });
    expect(placements()).toEqual([{ placement: null }]);
  });

  it('a supervisor that keeps no state is not asked, and the window is placed at once', async () => {
    const ws = await start(['focus']);
    expect(ws.sent.some((m) => m.type === 'load_state')).toBe(false);
    expect(placements()).toEqual([{ placement: null }]);
  });

  it('a load_state that fails places the window where Windows puts it and asks for the list', async () => {
    const ws = await start(['persist']);
    ws.receive({ type: 'error', message: 'load_state failed: disk I/O error' });
    expect(placements()).toEqual([{ placement: null }]);
    expect(ws.sent.at(-1)).toEqual({ type: 'list' });
  });
});
