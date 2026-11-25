// @vitest-environment jsdom
// Customize → Terminal colours in the real main.ts and index.html: the shown terminal takes the new
// palette at once (a hidden one when it is next shown), the panel's island follows, the same
// choice again sets nothing, the choice is stored, Windows Terminal's scheme comes from the
// `terminal_font` reply, and the one-time hint about Claude Code's own colours.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Terminal } from '@xterm/xterm';
import { session, startApp, stubApp, type FakeSocket } from './testing/fake-socket';
import { TERMINAL_THEME, TERMINAL_THEME_LIGHT } from './design/tokens';

const wt = vi.hoisted(() => ({ reply: null as unknown }));
vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(async (cmd: string) => (cmd === 'caret_blink' ? 530 : cmd === 'terminal_font' ? wt.reply : { port: 1, token: 'tok' })),
}));
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: vi.fn() }));

const A = 'C:\\Work\\Alpha';
const KEYS = ['foreground', 'background', 'cursor', 'selectionBackground', 'black', 'red', 'green', 'yellow', 'blue', 'magenta', 'cyan', 'white', 'brightBlack', 'brightRed', 'brightGreen', 'brightYellow', 'brightBlue', 'brightMagenta', 'brightCyan', 'brightWhite'];
const scheme = (name: string, background: string) => ({ name, missing: null, label: `${name} · from Windows Terminal (PowerShell)`, light: background === '#fafafa' || background === '#fdf6e3', theme: { ...Object.fromEntries(KEYS.map((k) => [k, '#336699'])), background, cursorAccent: background } });
const reply = (light = 'One Half Light') => ({
  face: 'Cascadia Mono', sizePt: 12, sizePx: 16, weight: 400, lineHeight: 1, profile: null,
  scheme: { profile: 'PowerShell', dark: scheme('One Half Dark', '#282c34'), light: scheme(light, '#fafafa') },
});

/** Every `theme` set on a terminal's options, from now: [the terminal, the theme]. */
let themeSets: Array<[Terminal, unknown]> = [];
async function watchThemes(): Promise<void> {
  const { Terminal } = await import('@xterm/xterm'); // the instance main.ts uses
  const desc = Object.getOwnPropertyDescriptor(Terminal.prototype, 'options')!;
  vi.spyOn(Terminal.prototype, 'options', 'get').mockImplementation(function (this: Terminal) {
    const real = desc.get!.call(this) as Record<string, unknown>;
    return new Proxy(real, {
      set: (o, k, v) => {
        if (k === 'theme') themeSets.push([this, v]);
        o[k as string] = v;
        return true;
      },
    });
  });
}

const html = (): HTMLElement => document.documentElement;
const panes = (): HTMLElement[] => [...document.querySelectorAll<HTMLElement>('#panes .pane:not(.measure)')];
const termOf = (t: Terminal): HTMLElement => t.element!.parentElement!;
const setsOn = (pane: HTMLElement): unknown[] => themeSets.filter(([t]) => termOf(t) === pane).map(([, v]) => v);
const island = (): string[] => ['#terminal', '#panes'].map((s) => [...document.querySelector(s)!.classList].filter((c) => c.startsWith('k-')).join(' '));
const themeButton = (): HTMLButtonElement => document.querySelector<HTMLButtonElement>('#topbar [data-theme-toggle]')!;
const openCustomize = (): HTMLElement => {
  if (!document.querySelector('#overlays [aria-label="Customize"]')) document.querySelector<HTMLButtonElement>('#header [data-opens="customize"]')!.click();
  return document.querySelector<HTMLElement>('#overlays [role="menu"][aria-label="Customize"]')!;
};
const row = (name: string): HTMLButtonElement => [...openCustomize().querySelectorAll<HTMLButtonElement>('[role^="menuitem"]')].find((b) => b.querySelector('.lbl')?.textContent === name)!;
const settle = (): Promise<void> => new Promise((r) => setTimeout(r, 0));

beforeEach(() => {
  stubApp();
  wt.reply = reply();
  themeSets = [];
});

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  localStorage.clear();
  delete html().dataset.theme;
});

/** Two tabs, the first shown, in the dark theme (the default). */
async function twoTabs(program: 'shell' | 'claude' = 'shell'): Promise<FakeSocket> {
  const ws = await startApp();
  await settle();
  ws.receive({ type: 'sessions', sessions: [session(1, A, program), session(2, A)] });
  ws.receive({ type: 'attached', session: session(1, A, program), kitty_flags: 0, catch_up: true });
  await watchThemes();
  return ws;
}

describe('Terminal colours: Match theme (the default)', () => {
  it('the light theme sets the light palette on the shown terminal once, the panel turns light, and a hidden tab takes it when shown', async () => {
    await twoTabs();
    expect(island(), 'dark: the dark island').toEqual(['k-dark', 'k-dark']);
    themeButton().click(); // light
    expect(html().dataset.theme).toBe('light');
    const [p1, p2] = panes();
    expect(setsOn(p1)).toEqual([TERMINAL_THEME_LIGHT]);
    expect(setsOn(p2), 'hidden: not yet').toEqual([]);
    expect(island()).toEqual(['k-light', 'k-light']);
    document.querySelectorAll<HTMLButtonElement>('#tabs button.tab')[1].click();
    expect(setsOn(p2), 'shown: now').toEqual([TERMINAL_THEME_LIGHT]);
    // Back to dark: the shown one at once.
    themeButton().click();
    expect(setsOn(p2)).toEqual([TERMINAL_THEME_LIGHT, TERMINAL_THEME]);
    expect(island()).toEqual(['k-dark', 'k-dark']);
  });

  it('the same choice again, and the same scheme on the next focus, set nothing', async () => {
    await twoTabs();
    themeButton().click();
    const n = themeSets.length;
    row('Match theme').click();
    window.dispatchEvent(new Event('focus'));
    await settle();
    await settle();
    expect(themeSets.length).toBe(n);
    // The theme button pressed twice: light, then dark again; then Light chosen when already light.
    row('Light').click();
    expect(themeSets.length).toBe(n);
  });

  it('Auto follows Windows', async () => {
    const listeners: Array<(e: { matches: boolean }) => void> = [];
    vi.stubGlobal('matchMedia', (q: string) => ({ matches: q.includes('dark'), media: q, addEventListener: (_: string, cb: (e: { matches: boolean }) => void) => q.includes('dark') && listeners.push(cb), removeEventListener() {}, addListener() {}, removeListener() {} }));
    await twoTabs();
    row('Auto').click();
    expect(setsOn(panes()[0]), 'Windows is dark').toEqual([]);
    for (const cb of listeners) cb({ matches: false });
    expect(setsOn(panes()[0]), 'Windows turned light').toEqual([TERMINAL_THEME_LIGHT]);
  });
});

describe('Terminal colours: Always dark and Windows Terminal\'s scheme', () => {
  it('Always dark keeps the dark palette and the dark island in the light theme; it is stored, and a reload starts with it', async () => {
    await twoTabs();
    themeButton().click();
    row('Always dark').click();
    expect(setsOn(panes()[0])).toEqual([TERMINAL_THEME_LIGHT, TERMINAL_THEME]);
    expect(island()).toEqual(['k-dark', 'k-dark']);
    expect(localStorage.getItem('kaava.terminalColors')).toBe('dark');
    expect(row('Always dark').getAttribute('aria-checked')).toBe('true');
    delete html().dataset.theme;
    await twoTabs(); // a reload, in light
    expect(island()).toEqual(['k-dark', 'k-dark']);
    expect(row('Always dark').getAttribute('aria-checked')).toBe('true');
  });

  it("Windows Terminal's scheme: the profile's scheme for the theme shown, the panel in its background, and Customize says where it came from", async () => {
    await twoTabs();
    await vi.waitFor(() => expect(document.querySelector('#overlays')).not.toBeNull());
    row("Windows Terminal's scheme").click();
    const set = setsOn(panes()[0]).at(-1) as Record<string, string>;
    expect([set.background, set.cursorAccent]).toEqual(['#282c34', '#282c34']);
    expect(['#terminal', '#panes'].map((s) => document.querySelector<HTMLElement>(s)!.style.getPropertyValue('--k-surface-terminal'))).toEqual(['#282c34', '#282c34']);
    expect(island()).toEqual(['k-dark', 'k-dark']);
    expect([...openCustomize().querySelectorAll('.menu-note')].map((n) => n.textContent)).toContain('Scheme: One Half Dark · from Windows Terminal (PowerShell)');
    themeButton().click(); // light: WT's light scheme, a light island
    expect((setsOn(panes()[0]).at(-1) as Record<string, string>).background).toBe('#fafafa');
    expect(island()).toEqual(['k-light', 'k-light']);
    // Back to Match theme: the panel's own background again.
    row('Match theme').click();
    expect(document.querySelector<HTMLElement>('#terminal')!.style.getPropertyValue('--k-surface-terminal')).toBe('');
  });

  it('a scheme changed in Windows Terminal applies on the next focus', async () => {
    await twoTabs();
    themeButton().click();
    row("Windows Terminal's scheme").click();
    const n = setsOn(panes()[0]).length;
    wt.reply = reply('Solarized Light');
    const light = (wt.reply as { scheme: { light: { theme: Record<string, string> } } }).scheme.light;
    light.theme = { ...light.theme, background: '#fdf6e3', cursorAccent: '#fdf6e3' };
    window.dispatchEvent(new Event('focus'));
    await vi.waitFor(() => expect(setsOn(panes()[0]).length).toBe(n + 1));
    expect((setsOn(panes()[0]).at(-1) as Record<string, string>).background).toBe('#fdf6e3');
  });
});

describe('the hint about Claude Code\'s own colours', () => {
  const hint = (): HTMLElement | null => document.querySelector('.claude-hint');

  it('shows when the terminal turns light with a Claude session open, until dismissed, and never again', async () => {
    await twoTabs('claude');
    expect(hint(), 'dark').toBeNull();
    themeButton().click();
    expect(hint()?.textContent).toContain('Claude Code has its own colours: run /theme in Claude and pick a light theme.');
    expect(document.activeElement?.closest('.claude-hint'), 'it takes no focus').toBeNull();
    hint()!.querySelector('button')!.click();
    expect(hint()).toBeNull();
    expect(localStorage.getItem('kaava.claudeHint')).toBe('off');
    themeButton().click();
    themeButton().click();
    expect(hint(), 'light again: not shown again').toBeNull();
    delete html().dataset.theme;
    await twoTabs('claude'); // a reload, in light
    expect(hint()).toBeNull();
  });

  it('does not show with no Claude session, or with the terminal kept dark', async () => {
    await twoTabs('shell');
    themeButton().click();
    expect(hint()).toBeNull();
    localStorage.clear();
    delete html().dataset.theme;
    await twoTabs('claude');
    row('Always dark').click();
    themeButton().click();
    expect(hint()).toBeNull();
  });
});
