// @vitest-environment jsdom
// Ctrl+Shift+S opens Start with no tab open (the user's report on e2568b9: "Ctrl+Shift+S did
// nothing", just after adding workspaces with the +): the real main.ts in the real index.html with
// the fake supervisor. Kaava's keys were taken only by a terminal's key handler, so with no terminal
// (or the keyboard in the sidebar) nothing opened. Now a key-down outside a terminal opens Start too,
// and New project… is in it when the supervisor lists `project_create`: zero tabs, zero projects.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { FakeSocket, startApp, stubApp } from './testing/fake-socket';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(async (cmd: string) => (cmd === 'caret_blink' ? 530 : { port: 1, token: 'tok' })) }));
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: vi.fn() }));
vi.mock('@xterm/addon-webgl', () => ({
  WebglAddon: class {
    activate(): void {}
    onContextLoss(): void {}
    dispose(): void {}
  },
}));

const FEATURES = ['focus', 'kitty', 'pause', 'snapshot', 'persist', 'project_create'];

async function launch(): Promise<FakeSocket> {
  const ws = await startApp(FEATURES);
  ws.receive({ type: 'state', restore_mode: 'tabs_and_screens', retention_days: 7, tabs: [], settings: {} });
  ws.receive({ type: 'sessions', sessions: [] });
  return ws;
}

const ctrlShiftS = (target: EventTarget): void =>
  void target.dispatchEvent(new KeyboardEvent('keydown', { key: 'S', code: 'KeyS', keyCode: 0x53, ctrlKey: true, shiftKey: true, bubbles: true, cancelable: true }));
const start = async (): Promise<HTMLElement> =>
  vi.waitFor(() => document.querySelector<HTMLElement>('[role="menu"][aria-label="Start"]') ?? Promise.reject(new Error('no Start')), { timeout: 5000, interval: 5 });

beforeEach(() => {
  stubApp();
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  localStorage.clear();
});

describe('Ctrl+Shift+S with no tab open', () => {
  it('opens Start from the window, with New project… in it', async () => {
    await launch();
    expect(document.querySelector('#sidebar [data-project]'), 'no project yet').toBeNull();
    expect(document.querySelector('#term-empty')!.textContent).toContain('No projects yet.');
    ctrlShiftS(document.body);
    const menu = await start();
    expect([...menu.querySelectorAll('.menu-row .lbl')].map((l) => l.textContent)).toContain('New project…');
    // The two doors first: New project…, then Run this project….
    expect([...menu.querySelectorAll('.menu-row .lbl')].slice(0, 2).map((l) => l.textContent)).toEqual(['New project…', 'Run this project…']);
  });

  it('opens Start with the keyboard in the sidebar', async () => {
    await launch();
    const plus = document.querySelector<HTMLButtonElement>('#sidebar [data-opens="pathbox"]')!;
    plus.focus();
    ctrlShiftS(plus);
    await start();
  });
});
