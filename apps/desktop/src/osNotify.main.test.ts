// @vitest-environment jsdom
// main.ts's part of the Windows notification (the review cards plan, Task 9): the real main.ts with
// the fake supervisor, Tauri's `invoke` and this window mocked, so no notification is ever shown and
// nothing takes the foreground. Off by default; Customize turns it on (and it stays on); a tab Done
// while the window isn't focused calls the notification plugin with Minimal words and the tab's id;
// nothing while focused; the click's event opens that tab.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { FakeSocket, startApp, stubApp } from './testing/fake-socket';
import type { SessionInfo } from './protocol';

const tauri = vi.hoisted(() => ({ calls: [] as Array<[string, unknown]> }));
vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(async (cmd: string, args?: unknown) => {
    tauri.calls.push([cmd, args]);
    return cmd === 'caret_blink' ? 530 : { port: 1, token: 'tok' };
  }),
}));
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: vi.fn() }));
/** This window: its events' handlers, by name (the click's `kaava://notify-open` among them). */
const win = vi.hoisted(() => ({
  handlers: new Map<string, (e: { payload: unknown }) => void>(),
  minimize: async () => {},
  toggleMaximize: async () => {},
  close: async () => {},
  isMaximized: async () => false,
  onResized: async () => () => {},
  listen: async (event: string, fn: (e: { payload: unknown }) => void) => {
    win.handlers.set(event, fn);
    return () => {};
  },
}));
vi.mock('./appwindow', () => ({ getCurrentWindow: () => win }));

const APP = 'C:\\Work\\App';
const claude = (id: number, cwd = APP): SessionInfo => ({ session_id: id, title: `S0${id} · Claude`, program: 'claude', alive: true, exit_code: null, cwd });
const notes = (): unknown[] => tauri.calls.filter(([c]) => c === 'plugin:notification|notify').map(([, a]) => a);
const settle = (): Promise<void> => new Promise((r) => setTimeout(r, 300)); // the status model publishes within 250 ms

async function app(other = false): Promise<FakeSocket> {
  const ws = await startApp(['focus', 'kitty', 'pause', 'snapshot', 'persist']); // Customize's row comes with a supervisor that keeps state
  ws.receive({ type: 'state', restore_mode: 'tabs_and_screens', retention_days: 7, tabs: [], settings: {} });
  ws.receive({ type: 'sessions', sessions: [claude(1), claude(2), claude(3, other ? 'C:\\Work\\Other' : APP)] });
  await vi.waitFor(() => (document.querySelectorAll('#tabs button.tab').length === 3 ? true : Promise.reject(new Error('no tabs yet'))), { timeout: 5000, interval: 5 });
  return ws;
}

let focused = false;
beforeEach(() => {
  stubApp();
  tauri.calls = [];
  win.handlers.clear();
  focused = false;
  vi.spyOn(document, 'hasFocus').mockImplementation(() => focused);
});

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  localStorage.clear();
});

describe('the Windows notification, in the app', () => {
  it('is off by default: a tab Done in the background shows nothing', async () => {
    const ws = await app();
    ws.receive({ type: 'exited', session_id: 2, exit_code: 0 });
    await settle();
    expect(document.querySelectorAll('#tabs button.tab.exited')).toHaveLength(1);
    expect(notes()).toEqual([]);
    expect(localStorage.getItem('kaava.osNotify')).toBe('off');
  });

  it('once Customize turns it on: Minimal words for the tab Done in the background, none while focused; the click opens that tab', async () => {
    const ws = await app();
    document.querySelector<HTMLButtonElement>('[data-opens="customize"]')!.click();
    const row = await vi.waitFor(() => document.querySelector<HTMLButtonElement>('[data-os-notify]') ?? Promise.reject(new Error('no row')), { timeout: 5000, interval: 5 });
    expect(row.getAttribute('aria-checked')).toBe('false');
    row.click();
    expect(localStorage.getItem('kaava.osNotify')).toBe('on');
    await settle(); // the chunk loads
    focused = true;
    ws.receive({ type: 'exited', session_id: 2, exit_code: 0 });
    await settle();
    expect(document.querySelectorAll('#tabs button.tab.exited')).toHaveLength(1); // it did end
    expect(notes()).toEqual([]);
    focused = false;
    ws.receive({ type: 'exited', session_id: 3, exit_code: 0 });
    await vi.waitFor(() => (notes().length === 1 ? true : Promise.reject(new Error('no notification'))), { timeout: 5000, interval: 5 });
    expect(notes()).toEqual([{ options: { id: 3, title: 'Kaava', body: 'App · S03 Done' } }]);
    const tab = (n: number): HTMLButtonElement => document.querySelectorAll<HTMLButtonElement>('#tabs button.tab')[n];
    expect(tab(2).getAttribute('aria-selected')).toBe('false');
    win.handlers.get('kaava://notify-open')!({ payload: 3 });
    await vi.waitFor(() => (tab(2).getAttribute('aria-selected') === 'true' ? true : Promise.reject(new Error('not opened'))), { timeout: 5000, interval: 5 });
  });

  it('stays on across a launch, and off again stops it', async () => {
    localStorage.setItem('kaava.osNotify', 'on');
    const ws = await app(true); // its S03 in another project: no 2-minute gap holds it back
    await settle();
    ws.receive({ type: 'exited', session_id: 2, exit_code: 0 });
    await vi.waitFor(() => (notes().length === 1 ? true : Promise.reject(new Error('no notification'))), { timeout: 5000, interval: 5 });
    document.querySelector<HTMLButtonElement>('[data-opens="customize"]')!.click();
    const row = await vi.waitFor(() => document.querySelector<HTMLButtonElement>('[data-os-notify]') ?? Promise.reject(new Error('no row')), { timeout: 5000, interval: 5 });
    expect(row.getAttribute('aria-checked')).toBe('true');
    row.click();
    ws.receive({ type: 'exited', session_id: 3, exit_code: 0 });
    await settle();
    expect(document.querySelectorAll('#tabs button.tab.exited')).toHaveLength(2);
    expect(notes()).toHaveLength(1);
    expect(localStorage.getItem('kaava.osNotify')).toBe('off');
  });
});
