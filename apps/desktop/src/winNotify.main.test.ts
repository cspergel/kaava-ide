// @vitest-environment jsdom
// main.ts's part of the Windows notification (the review cards plan, Task 9, "Decided 2026-11-28":
// the supervisor shows it): the real main.ts with the fake supervisor, Tauri's `invoke` and this
// window mocked, so no notification is shown and nothing takes the foreground. This build's
// identifier is told at the welcome; Customize's switch is the supervisor's `os_notify` setting;
// a click (`notify_open`) brings the window up at that tab; a launch for a tab opens it; an older
// build's switch in this window's storage moves once. No notification plugin is ever called.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import fixtures from '../../../crates/kaava-ipc/fixtures/os_notify_msgs.json';
import { FakeSocket, startApp, stubApp } from './testing/fake-socket';
import type { SessionInfo } from './protocol';

const IDENTIFIER = 'ai.kaava.desktop.g7test';
const tauri = vi.hoisted(() => ({ calls: [] as Array<[string, unknown]>, open: null as number | null }));
vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(async (cmd: string, args?: unknown) => {
    tauri.calls.push([cmd, args]);
    if (cmd === 'launch_info') return { identifier: 'ai.kaava.desktop.g7test', open: tauri.open };
    return cmd === 'caret_blink' ? 530 : { port: 1, token: 'tok' };
  }),
}));
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: vi.fn() }));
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
const claude = (id: number): SessionInfo => ({ session_id: id, title: `S0${id} · Claude`, program: 'claude', alive: true, exit_code: null, cwd: APP });
const fx = (name: string): Record<string, unknown> => fixtures.server.find((e) => e.name === name)!.json as Record<string, unknown>;
const tab = (n: number): HTMLButtonElement => document.querySelectorAll<HTMLButtonElement>('#tabs button.tab')[n];
const until = <T>(f: () => T | null | undefined | false): Promise<T> => vi.waitFor(() => f() || Promise.reject(new Error('not yet')), { timeout: 5000, interval: 5 }) as Promise<T>;

async function app(features = ['focus', 'kitty', 'pause', 'snapshot', 'persist', 'os_notify'], settings: Record<string, string> = {}): Promise<FakeSocket> {
  const ws = await startApp(features);
  ws.receive({ type: 'state', restore_mode: 'tabs_and_screens', retention_days: 7, tabs: [], settings });
  ws.receive({ type: 'sessions', sessions: [claude(1), claude(2), claude(3)] });
  await until(() => document.querySelectorAll('#tabs button.tab').length === 3);
  return ws;
}

async function customizeRow(): Promise<HTMLButtonElement> {
  document.querySelector<HTMLButtonElement>('[data-opens="customize"]')!.click();
  return until(() => document.querySelector<HTMLButtonElement>('[data-os-notify]'));
}

beforeEach(() => {
  stubApp();
  tauri.calls = [];
  tauri.open = null;
  win.handlers.clear();
});

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  localStorage.clear();
});

describe('the Windows notification, in the app', () => {
  it('tells the supervisor this build’s identifier, and its switch is the supervisor’s setting', async () => {
    const ws = await app();
    await until(() => ws.sent.find((m) => m.type === 'os_notify_status'));
    expect(ws.sent.filter((m) => m.type === 'os_notify_status')).toEqual([{ type: 'os_notify_status', identifier: IDENTIFIER }]);
    ws.receive(fx('os_notify_missing'));
    const row = await customizeRow();
    expect(row.getAttribute('aria-checked')).toBe('true');
    // On, with no shortcut: Customize says Windows won't show them yet.
    expect(document.querySelector('[data-os-notify-missing]')?.textContent).toContain('until the Start-menu shortcut is made');
    expect(document.querySelector('[data-opens="win-notify"]')?.textContent).toBe('Turn on Windows notifications…');
    row.click();
    expect(ws.sent.filter((m) => m.type === 'set_setting' && m.key === 'os_notify')).toEqual([{ type: 'set_setting', key: 'os_notify', value: 'off' }]);
    expect(row.getAttribute('aria-checked')).toBe('false');
    expect(tauri.calls.some(([c]) => c.startsWith('plugin:notification'))).toBe(false);
  });

  it('is off from the state when the setting is, and has no row without the feature', async () => {
    const ws = await app(['focus', 'kitty', 'pause', 'snapshot', 'persist']);
    document.querySelector<HTMLButtonElement>('[data-opens="customize"]')!.click();
    await until(() => document.querySelector('.customize-menu'));
    expect(document.querySelector('[data-os-notify]')).toBeNull();
    await new Promise((r) => setTimeout(r, 50));
    expect(ws.sent.some((m) => m.type === 'os_notify_status' || (m.type === 'set_setting' && m.key === 'os_notify'))).toBe(false);
  });

  it('opens the clicked tab and asks the window to the front on `notify_open`', async () => {
    const ws = await app();
    expect(tab(2).getAttribute('aria-selected')).toBe('false');
    ws.receive(fx('notify_open'));
    await until(() => tab(2).getAttribute('aria-selected') === 'true');
    expect(tauri.calls.filter(([c]) => c === 'bring_to_front')).toHaveLength(1);
    // A second launch's event opens one too.
    win.handlers.get('kaava://notify-open')!({ payload: 1 });
    await until(() => tab(0).getAttribute('aria-selected') === 'true');
  });

  it('opens the tab its launch was started for, once the sessions are there', async () => {
    tauri.open = 3;
    await app();
    await until(() => tab(2).getAttribute('aria-selected') === 'true');
  });

  it('moves an older build’s switch from this window’s storage once, and forgets it', async () => {
    localStorage.setItem('kaava.osNotify', 'on');
    const ws = await app();
    expect(ws.sent.filter((m) => m.type === 'set_setting' && m.key === 'os_notify')).toEqual([{ type: 'set_setting', key: 'os_notify', value: 'on' }]);
    expect(localStorage.getItem('kaava.osNotify')).toBeNull();
  });

  it('does not move it over the supervisor’s own answer', async () => {
    localStorage.setItem('kaava.osNotify', 'on');
    const ws = await app(undefined, { os_notify: 'off' });
    expect(ws.sent.some((m) => m.type === 'set_setting' && m.key === 'os_notify')).toBe(false);
    expect(localStorage.getItem('kaava.osNotify')).toBeNull();
    const row = await customizeRow();
    expect(row.getAttribute('aria-checked')).toBe('false');
  });
});
