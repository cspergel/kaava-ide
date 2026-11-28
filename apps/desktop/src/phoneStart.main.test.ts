// @vitest-environment jsdom
// Start from phone on the desktop (the phone companion plan, "Decided 2026-11-27: start from phone"):
// the real main.ts with the fake supervisor.
// - Customize → Phone only with a supervisor that lists `phone_start`; the switch is off until the
//   state says otherwise, and it sends the one setting; nothing is sent before it is touched.
// - The supervisor's `phone_started` (crates/kaava-ipc/fixtures/phone_start_msgs.json) makes the
//   tab, "Started from phone (device)", and never takes the window's tab away; a Resume from the
//   phone reuses the old tab, as the PC's own Resume does (decided 2026-11-27).
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import fixtures from '../../../crates/kaava-ipc/fixtures/phone_start_msgs.json';
import { parseServerMsg } from './protocol';
import { startApp, stubApp, type FakeSocket } from './testing/fake-socket';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(async (cmd: string) => (cmd === 'caret_blink' ? 530 : { port: 1, token: 'tok' })) }));
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: vi.fn() }));

const server = (name: string): Record<string, unknown> => fixtures.server.find((e) => e.name === name)!.json as Record<string, unknown>;
const FEATURES = ['focus', 'kitty', 'pause', 'snapshot', 'persist', 'phone_start'];
const tabs = (): HTMLButtonElement[] => [...document.querySelectorAll<HTMLButtonElement>('#tabs button.tab')];
const labels = (): string[] => tabs().map((b) => b.querySelector('.label')!.textContent!);

beforeEach(() => stubApp());
afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  localStorage.clear();
});

async function customize(features: string[], settings: Record<string, string> = {}): Promise<{ ws: FakeSocket; row: HTMLButtonElement | null }> {
  const ws = await startApp(features);
  ws.receive({ type: 'state', restore_mode: 'tabs', retention_days: 7, tabs: [], settings });
  document.querySelector<HTMLButtonElement>('[data-opens="customize"]')!.click();
  await vi.waitFor(() => document.querySelector('[data-clear-saved]') ?? Promise.reject(new Error('no menu')), { timeout: 5000, interval: 5 });
  return { ws, row: document.querySelector<HTMLButtonElement>('[data-opens="phone"]') };
}

const setSettings = (ws: FakeSocket) => ws.sent.filter((m) => m.type === 'set_setting' && m.key === 'phone_start');

describe('the phone_start messages', () => {
  it('parse as the supervisor writes them, and a mistyped started_from is no session', () => {
    for (const name of ['phone_started', 'phone_started_resume']) expect(parseServerMsg(JSON.stringify(server(name))), name).toEqual(server(name));
    const s = server('phone_started').session as Record<string, unknown>;
    for (const started_from of [null, 'Test phone', { device: 'x' }, { device: 1, at: 0 }, { device: 'x', at: -1 }]) {
      expect(parseServerMsg(JSON.stringify({ type: 'phone_started', session: { ...s, started_from } })), JSON.stringify(started_from)).toBeNull();
    }
    expect(parseServerMsg(JSON.stringify({ ...server('phone_started'), from: 'S04' }))).toBeNull();
  });
});

describe('Customize → Phone', () => {
  it('has no row without the supervisor’s phone_start, and sends nothing', async () => {
    const { ws, row } = await customize(['focus', 'kitty', 'pause', 'snapshot', 'persist']);
    expect(row).toBeNull();
    expect(setSettings(ws)).toEqual([]);
  });

  it('is off by default, opens its chunk, and sends the setting only when the switch is used', async () => {
    const { ws, row } = await customize(FEATURES);
    expect(row!.textContent).toContain('Starts off');
    row!.click();
    const sw = await vi.waitFor(() => document.querySelector<HTMLButtonElement>('[data-phone-start]') ?? Promise.reject(new Error('no chunk')), { timeout: 5000, interval: 5 });
    expect(sw.getAttribute('aria-checked')).toBe('false');
    expect(document.querySelector('[data-phone-start-note]')!.textContent).toContain('claude --resume');
    expect(setSettings(ws), 'nothing sent by opening it').toEqual([]);
    sw.click();
    expect(setSettings(ws)).toEqual([{ type: 'set_setting', key: 'phone_start', value: 'on' }]);
    expect(document.querySelector('[data-phone-start]')!.getAttribute('aria-checked')).toBe('true');
    document.querySelector<HTMLButtonElement>('[data-phone-start]')!.click();
    expect(setSettings(ws).at(-1)).toEqual({ type: 'set_setting', key: 'phone_start', value: 'off' });
  });

  it('shows the setting the state says', async () => {
    const { row } = await customize(FEATURES, { phone_start: 'on' });
    expect(row!.textContent).toContain('Starts allowed');
  });
});

describe('a tab started from the phone', () => {
  async function app(): Promise<FakeSocket> {
    const ws = await startApp(FEATURES);
    const claude = (id: number, alive: boolean) => ({ session_id: id, title: `S0${id} · Claude Code`, program: 'claude', alive, exit_code: alive ? null : 0, cwd: 'C:\\work\\App' });
    ws.receive({ type: 'sessions', sessions: [claude(2, true), claude(4, false)] });
    tabs()[0].click();
    return ws;
  }

  it('is made with its mark, and the tab shown stays shown', async () => {
    const ws = await app();
    const from = ws.sent.length;
    ws.receive(server('phone_started'));
    expect(labels()).toEqual(['S02 · Claude Code', 'S04 · Claude Code', 'S07 · Claude Code']);
    const mark = tabs()[2].querySelector('[data-from-phone]')!;
    expect(mark.getAttribute('title')).toBe('Started from phone (Test phone)');
    expect(mark.getAttribute('aria-label')).toBe('Started from phone (Test phone)');
    expect(tabs()[0].getAttribute('aria-selected'), 'not taken away').toBe('true');
    expect(ws.since(from)).toContain('pause 7');
    expect(tabs()[0].querySelector('[data-from-phone]')).toBeNull();
    // The same twice (the phone's own reply and the desktop's): one tab.
    ws.receive(server('phone_started'));
    expect(tabs().length).toBe(3);
  });

  // Changed 2026-11-27 ("Resume reuses the tab"): this asserted ['S02', 'Before · S04', 'S08'].
  it('resumed from the phone, it takes the old tab’s place; the tab shown stays shown', async () => {
    const ws = await app();
    ws.receive(server('phone_started_resume'));
    expect(labels()).toEqual(['S02 · Claude Code', 'S08 · Claude Code']);
    expect(tabs()[1].querySelector('[data-from-phone]')!.getAttribute('title')).toBe('Started from phone (Test phone)');
    expect(tabs()[0].getAttribute('aria-selected')).toBe('true');
  });
});
