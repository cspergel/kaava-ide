// @vitest-environment jsdom
// Kaava's own title bar (plan Task 11): the real main.ts in the real index.html, with Tauri's window
// module standing in for the window. Each caption button calls its window API; the middle one
// follows whether the window is maximized; the top bar is the drag region, its controls are not.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { startApp, stubApp } from './testing/fake-socket';
import { GLYPHS, isDragRegion } from './ui/Caption';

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
    // The window's own events (the placement and the end-of-session flush, Phase 1): none here.
    listen: vi.fn(async () => () => {}),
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

  it("a right-click on the drag region opens the window's system menu (at the cursor, lib.rs), as in Windows Terminal; on a control it does not", async () => {
    await startApp();
    const { invoke } = await import('@tauri-apps/api/core');
    const menus = (): number => vi.mocked(invoke).mock.calls.filter(([cmd]) => cmd === 'system_menu').length;
    const rightClick = (el: Element): boolean => el.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, button: 2 }));
    const bar = document.querySelector<HTMLElement>('#topbar')!;
    // The bar itself, the brand's word and the Terminal view: each is the drag region.
    for (const [i, el] of [bar, bar.querySelector('.brand b')!, bar.querySelector('.view')!].entries()) {
      expect(rightClick(el), 'the webview shows no menu of its own').toBe(false);
      expect(menus(), `right-click ${i + 1}`).toBe(i + 1);
    }
    // The caption buttons, the theme button and the bell are controls: no system menu.
    const controls = [...bar.querySelectorAll('button')];
    expect(controls.length).toBeGreaterThanOrEqual(5);
    for (const el of controls) {
      rightClick(el.firstElementChild ?? el);
      rightClick(el);
    }
    expect(menus()).toBe(3);
    // Elsewhere in the window (the terminal's own right-click is copy and paste): no system menu.
    rightClick(document.querySelector('#header')!);
    expect(menus()).toBe(3);
  });
});

describe("isDragRegion (Tauri's rule for its drag region, which the right-click follows)", () => {
  it('deep drag regions, clickable elements, explicit off and bare regions', () => {
    document.body.innerHTML = `<header id="bar" data-tauri-drag-region="deep"><span id="t">x</span><button id="b"><span id="bs">b</span></button>
      <a id="a">a</a><input id="i"><label id="l">l</label><span id="r" role="menuitem">m</span><span id="ti" tabindex="0">t</span><span id="tm" tabindex="-1">t</span>
      <span id="ce" contenteditable="true">c</span><span id="cf" contenteditable="false">c</span><div id="off" data-tauri-drag-region="false"><span id="offc">o</span></div>
      <button id="db" data-tauri-drag-region="deep">d</button></header><div id="bare" data-tauri-drag-region><span id="barec">c</span></div><div id="none"><span id="nonec">n</span></div>`;
    const at = (id: string): boolean => isDragRegion(document.getElementById(id)!);
    expect(['bar', 't', 'tm', 'cf', 'db', 'bare'].filter(at), 'drag').toEqual(['bar', 't', 'tm', 'cf', 'db', 'bare']);
    expect(['b', 'bs', 'a', 'i', 'l', 'r', 'ti', 'ce', 'off', 'offc', 'barec', 'none', 'nonec'].filter(at), 'not drag').toEqual([]);
  });
});
