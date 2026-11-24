// @vitest-environment jsdom
// Kaava's own title bar (plan Task 11): the real main.ts in the real index.html, with Tauri's window
// module standing in for the window. Each caption button calls its window API; the middle one
// follows whether the window is maximized; the top bar is the drag region, its controls are not.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { startApp, stubApp } from './testing/fake-socket';
import { GLYPHS } from './ui/Caption';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(async (cmd: string) => (cmd === 'caret_blink' ? 530 : { port: 1, token: 'tok' })) }));
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: vi.fn() }));

/** The window, as main.ts sees it: what it was asked to do, and its maximized state. */
const win = vi.hoisted(() => {
  const w = {
    maximized: false,
    resized: [] as Array<() => void>,
    minimize: vi.fn(async () => {}),
    toggleMaximize: vi.fn(async () => {}),
    close: vi.fn(async () => {}),
    isMaximized: vi.fn(async () => w.maximized),
    onResized: vi.fn(async (cb: () => void) => {
      w.resized.push(cb);
      return () => {};
    }),
  };
  return w;
});
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: () => win }));

const button = (label: string): HTMLButtonElement => {
  const b = [...document.querySelectorAll<HTMLButtonElement>('#topbar .caption button')].find((el) => el.getAttribute('aria-label') === label);
  if (!b) throw new Error(`no caption button ${label}`);
  return b;
};
const glyphs = (): string[] => [...document.querySelectorAll('#topbar .caption button')].map((b) => b.textContent ?? '');

beforeEach(() => {
  stubApp();
  win.maximized = false;
  win.resized = [];
  for (const f of [win.minimize, win.toggleMaximize, win.close, win.isMaximized, win.onResized]) f.mockClear();
});

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  localStorage.clear();
});

describe("Kaava's own title bar", () => {
  it('minimize, maximize and close, at the right of the top bar, each call their window API once, and none is in the tab order', async () => {
    await startApp();
    expect([...document.querySelectorAll('#topbar .caption button')].map((b) => b.getAttribute('aria-label'))).toEqual(['Minimize', 'Maximize', 'Close']);
    expect(glyphs()).toEqual([GLYPHS.minimize, GLYPHS.maximize, GLYPHS.close]);
    expect([...document.querySelectorAll<HTMLButtonElement>('#topbar .caption button')].every((b) => b.tabIndex === -1)).toBe(true);
    button('Minimize').click();
    expect([win.minimize.mock.calls.length, win.toggleMaximize.mock.calls.length, win.close.mock.calls.length]).toEqual([1, 0, 0]);
    button('Maximize').click();
    expect([win.minimize.mock.calls.length, win.toggleMaximize.mock.calls.length, win.close.mock.calls.length]).toEqual([1, 1, 0]);
    button('Close').click();
    expect([win.minimize.mock.calls.length, win.toggleMaximize.mock.calls.length, win.close.mock.calls.length]).toEqual([1, 1, 1]);
  });

  it('the middle button follows the window: Restore while maximized, Maximize again once restored', async () => {
    win.maximized = true; // started maximized
    await startApp();
    await vi.waitFor(() => expect(glyphs()[1]).toBe(GLYPHS.restore));
    expect(button('Restore').title).toBe('Restore Down');
    expect(win.resized).toHaveLength(1);
    win.maximized = false;
    win.resized[0]();
    await vi.waitFor(() => expect(glyphs()[1]).toBe(GLYPHS.maximize));
    expect(button('Maximize')).toBeTruthy();
    win.maximized = true;
    win.resized[0]();
    await vi.waitFor(() => expect(button('Restore')).toBeTruthy());
  });

  it('the top bar drags the window (and a double-click there maximizes): it is the drag region, and no control in it is', async () => {
    await startApp();
    const bar = document.querySelector<HTMLElement>('#topbar')!;
    expect(bar.dataset.tauriDragRegion, 'the whole bar, its children included').toBe('deep');
    const marked = [...bar.querySelectorAll('[data-tauri-drag-region]')];
    expect(marked, 'a control marked as drag region would drag instead of click').toEqual([]);
    // Tauri's drag script leaves buttons alone (they are clickable); every control of the bar is one.
    const controls = [...bar.querySelectorAll<HTMLElement>('[role], [onclick], [tabindex]')].filter((el) => el.tagName !== 'BUTTON' && el.getAttribute('aria-current') === null);
    expect(controls).toEqual([]);
  });
});
