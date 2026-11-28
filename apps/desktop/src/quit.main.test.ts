// @vitest-environment jsdom
// Quit Kaava… (the Phase 1 plan, "Decided 2026-11-27 (the user): Quit Kaava"): the real main.ts in
// the real index.html, with the fake supervisor of testing/fake-socket.ts.
// - Customize → Quit Kaava… (and Ctrl+Q outside the terminal; in it Ctrl+Q stays the PTY's) opens
//   a dialog naming the live tabs.
// - Keep sessions running closes the window only; End all sessions and quit sends `shutdown`, then
//   closes the window once the supervisor has gone (or after QUIT_WAIT), and no new supervisor is
//   launched or looked for; Cancel sends nothing. With no live session: just Quit.
// - The first close with the X while sessions run writes `quit_note: due` and closes at once; the
//   next launch shows the note once and writes `seen`.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { FakeSocket, session, startApp, stubApp } from './testing/fake-socket';
import type { SessionInfo } from './protocol';

const tauri = vi.hoisted(() => ({ calls: [] as string[] }));
vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(async (cmd: string) => {
    tauri.calls.push(cmd);
    return cmd === 'caret_blink' ? 530 : { port: 1, token: 'tok' };
  }),
}));
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: vi.fn() }));
/** This window: its close is what a quit ends with. */
const win = vi.hoisted(() => ({
  minimize: vi.fn(async () => {}),
  toggleMaximize: vi.fn(async () => {}),
  close: vi.fn(async () => {}),
  isMaximized: vi.fn(async () => false),
  onResized: vi.fn(async () => () => {}),
  listen: vi.fn(async () => () => {}),
}));
vi.mock('./appwindow', () => ({ getCurrentWindow: () => win }));

const FEATURES = ['focus', 'kitty', 'pause', 'snapshot', 'persist'];
const A = 'C:\\Work\\Alpha';
const closes = (): number => win.close.mock.calls.length;

/** The app over a supervisor that keeps state, told `settings` and then `sessions`. */
async function launch(sessions: SessionInfo[], settings: Record<string, string> = {}): Promise<FakeSocket> {
  const ws = await startApp(FEATURES);
  ws.receive({ type: 'state', restore_mode: 'tabs_and_screens', retention_days: 7, tabs: [], settings });
  ws.receive({ type: 'sessions', sessions });
  tauri.calls = [];
  win.close.mockClear();
  return ws;
}

const openCustomize = (): void => document.querySelector<HTMLButtonElement>('[data-opens="customize"]')!.click();
const quitRow = (): HTMLButtonElement | null => document.querySelector<HTMLButtonElement>('[data-opens="quit"]');
const dialog = async (): Promise<HTMLElement> => vi.waitFor(() => document.querySelector<HTMLElement>('.quit') ?? Promise.reject(new Error('no dialog')), { timeout: 5000, interval: 5 });
const button = (root: ParentNode, text: string): HTMLButtonElement | undefined => [...root.querySelectorAll<HTMLButtonElement>('button')].find((b) => b.textContent?.trim() === text);
const ctrlQ = (target: EventTarget): void => void target.dispatchEvent(new KeyboardEvent('keydown', { key: 'q', code: 'KeyQ', keyCode: 0x51, ctrlKey: true, bubbles: true, cancelable: true }));
const ended = (id: number): SessionInfo => ({ ...session(id, A, 'claude'), alive: false, exit_code: 0 });

beforeEach(() => {
  stubApp();
  tauri.calls = [];
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  localStorage.clear();
});

describe('Quit Kaava…', () => {
  it('is in Customize with its key, and names the live tabs only', async () => {
    await launch([session(1, A, 'claude'), session(2, A), ended(3)]);
    openCustomize();
    const row = quitRow()!;
    expect(row.textContent).toContain('Quit Kaava…');
    expect(row.textContent).toContain('Ctrl+Q');
    row.click();
    const d = await dialog();
    expect([...d.querySelectorAll('[data-live] li')].map((l) => l.textContent)).toEqual(['Alpha: S01 · Claude', 'Alpha: S02 · Shell']);
    expect(d.textContent).toContain('2 sessions are running:');
    expect(['Keep sessions running', 'End all sessions and quit', 'Cancel'].map((t) => !!button(d, t))).toEqual([true, true, true]);
    expect(button(d, 'Quit')).toBeUndefined();
  });

  it('End all sessions and quit: shutdown, then the window closes once the supervisor has gone, and no other is started', async () => {
    const ws = await launch([session(1, A, 'claude')]);
    openCustomize();
    quitRow()!.click();
    const from = ws.sent.length;
    button(await dialog(), 'End all sessions and quit')!.click();
    expect(ws.sent.slice(from)).toEqual([{ type: 'shutdown' }]);
    expect(closes(), 'not before the supervisor has gone').toBe(0);
    expect(document.querySelector('[data-ending]')?.textContent).toContain('Ending sessions');
    ws.drop(); // the supervisor ended its sessions and exited
    await vi.waitFor(() => expect(closes()).toBe(1), { timeout: 2000 });
    // Quitting: no reconnect, no new supervisor, nothing looked for.
    await new Promise((r) => setTimeout(r, 50));
    expect(tauri.calls.filter((c) => c === 'ensure_supervisor' || c === 'find_supervisor')).toEqual([]);
    expect(FakeSocket.all).toHaveLength(1);
  });

  it("closes the window anyway when the supervisor doesn't go within the wait", async () => {
    const ws = await launch([session(1, A, 'claude')]);
    const { QUIT_WAIT_MS } = await import('./main');
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    openCustomize();
    quitRow()!.click();
    button(await dialog(), 'End all sessions and quit')!.click();
    expect(ws.sent.at(-1)).toEqual({ type: 'shutdown' });
    vi.advanceTimersByTime(QUIT_WAIT_MS - 1);
    expect(closes(), 'the boundary: not a millisecond early').toBe(0);
    vi.advanceTimersByTime(1);
    expect(closes()).toBe(1);
    ws.drop();
    expect(closes(), 'once').toBe(1);
  });

  it('Keep sessions running closes the window only; Cancel sends nothing', async () => {
    const ws = await launch([session(1, A, 'claude')]);
    openCustomize();
    quitRow()!.click();
    let from = ws.sent.length;
    button(await dialog(), 'Cancel')!.click();
    await vi.waitFor(() => expect(document.querySelector('.quit')).toBeNull(), { timeout: 2000 });
    expect(ws.sent.slice(from)).toEqual([]);
    expect(closes()).toBe(0);
    openCustomize();
    quitRow()!.click();
    from = ws.sent.length;
    button(await dialog(), 'Keep sessions running')!.click();
    expect(closes()).toBe(1);
    expect(ws.sent.slice(from).some((m) => m.type === 'shutdown')).toBe(false);
    expect(ws.sent.slice(from)).toContainEqual({ type: 'flush' });
  });

  it('with no live session offers just Quit, which ends the supervisor too', async () => {
    const ws = await launch([ended(3)]);
    openCustomize();
    quitRow()!.click();
    const d = await dialog();
    expect(d.querySelector('[data-live]')).toBeNull();
    expect([button(d, 'Keep sessions running'), button(d, 'End all sessions and quit')]).toEqual([undefined, undefined]);
    button(d, 'Quit')!.click();
    expect(ws.sent.at(-1)).toEqual({ type: 'shutdown' });
  });

  it('Ctrl+Q opens it outside the terminal; in the terminal Ctrl+Q is left to the PTY', async () => {
    await launch([session(1, A, 'claude')]);
    const xterm = document.createElement('div');
    xterm.className = 'xterm';
    const area = xterm.appendChild(document.createElement('textarea'));
    document.querySelector('#terminal')!.appendChild(xterm);
    ctrlQ(area);
    await new Promise((r) => setTimeout(r, 20));
    expect(document.querySelector('.quit'), 'the terminal keeps Ctrl+Q').toBeNull();
    ctrlQ(document.body);
    await dialog();
  });
});

describe('the first close with the X while sessions run', () => {
  const x = (): void => document.querySelector<HTMLButtonElement>('#topbar button.close[aria-label="Close"]')!.click();
  const notes = (ws: FakeSocket): Array<Record<string, unknown>> => ws.sent.filter((m) => m.type === 'set_setting' && m.key === 'quit_note');

  it('remembers the note in the supervisor and closes at once, never waiting for it', async () => {
    const ws = await launch([session(1, A, 'claude')]);
    x();
    expect(closes(), 'closed in the same turn, nothing awaited').toBe(1);
    expect(notes(ws)).toEqual([{ type: 'set_setting', key: 'quit_note', value: 'due' }]);
    expect(document.querySelector('[data-quit-note]'), 'not shown on the way out').toBeNull();
  });

  it('writes nothing when it was seen, or no session runs', async () => {
    let ws = await launch([session(1, A, 'claude')], { quit_note: 'seen' });
    x();
    expect(notes(ws)).toEqual([]);
    ws = await launch([ended(3)]);
    x();
    expect(notes(ws)).toEqual([]);
    expect(closes()).toBe(1);
  });

  it('the next launch shows it once, and remembers it was seen', async () => {
    const ws = await launch([session(1, A, 'claude')], { quit_note: 'due' });
    const note = await vi.waitFor(() => document.querySelector<HTMLElement>('[data-quit-note]') ?? Promise.reject(new Error('no note')), { timeout: 5000, interval: 5 });
    expect(note.textContent).toContain('Sessions are still running. Quit Kaava… ends them.');
    expect(note.contains(document.activeElement), 'it never takes the keyboard').toBe(false);
    expect(notes(ws)).toEqual([{ type: 'set_setting', key: 'quit_note', value: 'seen' }]);
    button(note, 'Got it')!.click();
    await vi.waitFor(() => expect(document.querySelector('[data-quit-note]')).toBeNull(), { timeout: 2000 });
    const again = await launch([session(1, A, 'claude')], { quit_note: 'seen' });
    await new Promise((r) => setTimeout(r, 20));
    expect(document.querySelector('[data-quit-note]')).toBeNull();
    expect(notes(again)).toEqual([]);
  });
});
