// @vitest-environment jsdom
// The terminal font from Windows Terminal (plan Task 14): the real main.ts in the real index.html,
// with `terminal_font` answering what a WT profile says. A changed font fits the shown terminal
// once and sends its new size to the PTY; hidden tabs take it when shown; the same font again does
// nothing; a reply that is not a font leaves WT's default (Cascadia Mono 12pt).
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Terminal } from '@xterm/xterm';
import { session, startApp, stubApp } from './testing/fake-socket';
import type { TerminalFont } from './terminalFont';

const wt = vi.hoisted(() => ({ font: null as unknown }));
vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(async (cmd: string) => (cmd === 'caret_blink' ? 530 : cmd === 'terminal_font' ? wt.font : { port: 1, token: 'tok' })),
}));
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: vi.fn() }));

const A = 'C:\\Work\\Alpha';
const font = (over: Partial<TerminalFont> = {}): TerminalFont => ({ face: 'Cascadia Code', sizePt: 12, sizePx: 16, weight: 400, lineHeight: 1, profile: 'PowerShell', ...over });
/** A pane of 1280 x 720 px: the cells a font of this size and line height fits in it. */
const cellsFor = (o: { fontSize?: number; lineHeight?: number }) => ({ cols: Math.floor(1280 / ((o.fontSize ?? 0) * 0.6)), rows: Math.floor(720 / ((o.fontSize ?? 0) * (o.lineHeight ?? 1))) });

let fits: ReturnType<typeof vi.spyOn>;
beforeEach(() => {
  stubApp();
  wt.font = font();
});

/** main.ts, fresh, with jsdom's missing layout stood in for: a pane of 1280 x 720 px (`cellsFor`). */
async function start() {
  const ws = await startApp();
  const { FitAddon } = await import('@xterm/addon-fit'); // the instances main.ts uses
  vi.spyOn(FitAddon.prototype, 'proposeDimensions').mockImplementation(function (this: { _terminal?: Terminal }) {
    return cellsFor(this._terminal!.options);
  });
  fits = vi.spyOn(FitAddon.prototype, 'fit');
  return ws;
}

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  localStorage.clear();
});

const settle = (): Promise<void> => new Promise((r) => setTimeout(r, 0));
/** Two shell tabs in one project, the first shown and streaming. */
async function twoTabs() {
  const ws = await start();
  await settle();
  ws.receive({ type: 'sessions', sessions: [session(1, A), session(2, A)] });
  ws.receive({ type: 'attached', session: session(1, A), kitty_flags: 0, catch_up: true });
  ws.receiveOutput(1, 'PS> ');
  await settle();
  return ws;
}
/** The resizes sent since `from`, as `id colsxrows`. */
const resizes = (ws: { sent: Array<Record<string, unknown>> }, from: number): string[] =>
  ws.sent.slice(from).filter((m) => m.type === 'resize').map((m) => `${m.session_id} ${m.cols}x${m.rows}`);

describe('the terminal font from Windows Terminal', () => {
  it("a changed font fits the shown terminal once and sends its new size; the same font again does nothing; a hidden tab takes it when shown", async () => {
    const ws = await twoTabs();
    const before = cellsFor({ fontSize: 16, lineHeight: 1 });
    // The first font: what WT says, 12pt (16 px), as the fallback: no change to apply.
    expect(ws.sent.filter((m) => m.type === 'spawn')).toEqual([]);
    const from = ws.sent.length;
    fits.mockClear();
    wt.font = font({ face: 'JetBrains Mono', sizePt: 15, sizePx: 20, lineHeight: 1.2 });
    window.dispatchEvent(new Event('focus'));
    await vi.waitFor(() => expect(fits).toHaveBeenCalledTimes(1));
    const now = cellsFor({ fontSize: 20, lineHeight: 1.2 });
    expect(now).not.toEqual(before);
    await vi.waitFor(() => expect(resizes(ws, from)).toContain(`1 ${now.cols}x${now.rows}`));
    await new Promise((r) => setTimeout(r, 300)); // past the resize debounce
    expect(resizes(ws, from).filter((m) => m.startsWith('1 ')), 'one resize for the shown terminal').toEqual([`1 ${now.cols}x${now.rows}`]);
    // The same font on the next focus: nothing.
    const again = ws.sent.length;
    fits.mockClear();
    window.dispatchEvent(new Event('focus'));
    await new Promise((r) => setTimeout(r, 300));
    expect(fits).not.toHaveBeenCalled();
    expect(resizes(ws, again)).toEqual([]);
    // The hidden tab takes the font when shown, and is fitted at its size.
    fits.mockClear();
    const show = ws.sent.length;
    document.querySelectorAll<HTMLButtonElement>('#tabs button.tab')[1].click();
    expect(fits).toHaveBeenCalledTimes(1);
    const shownTerm = (fits.mock.contexts[0] as { _terminal: Terminal })._terminal;
    expect([shownTerm.options.fontFamily, shownTerm.options.fontSize, shownTerm.options.lineHeight]).toEqual(['"JetBrains Mono", "Cascadia Mono", "Consolas", monospace', 20, 1.2]);
    expect(resizes(ws, show)).toContain(`2 ${now.cols}x${now.rows}`);
  });

  it('a new tab is spawned at the size the font gives', async () => {
    wt.font = font({ sizePx: 24, sizePt: 18 });
    const ws = await twoTabs();
    const from = ws.sent.length;
    document.querySelector<HTMLButtonElement>('#new-session')!.click();
    [...document.querySelectorAll<HTMLButtonElement>('#overlays [role="menuitem"]')].find((b) => b.textContent?.includes('New shell'))!.click();
    const spawn = ws.sent.slice(from).find((m) => m.type === 'spawn') as { cols: number; rows: number } | undefined;
    expect(spawn && { cols: spawn.cols, rows: spawn.rows }).toEqual(cellsFor({ fontSize: 24, lineHeight: 1 }));
  });

  it("a reply that is not a font leaves Windows Terminal's default, Cascadia Mono 12pt, line height 1", async () => {
    wt.font = { port: 1, token: 'tok' };
    const ws = await twoTabs();
    const from = ws.sent.length;
    document.querySelector<HTMLButtonElement>('#new-session')!.click();
    [...document.querySelectorAll<HTMLButtonElement>('#overlays [role="menuitem"]')].find((b) => b.textContent?.includes('New shell'))!.click();
    const spawn = ws.sent.slice(from).find((m) => m.type === 'spawn') as { cols: number; rows: number } | undefined;
    expect(spawn && { cols: spawn.cols, rows: spawn.rows }).toEqual(cellsFor({ fontSize: 16, lineHeight: 1 }));
  });

  it('Customize says which font, and where it came from', async () => {
    wt.font = font({ face: 'Cascadia Code', sizePt: 11, sizePx: 11 * (96 / 72) });
    await twoTabs();
    document.querySelector<HTMLButtonElement>('#header [data-opens="customize"]')!.click();
    expect(document.querySelector('#overlays .menu-note')!.textContent).toBe('Terminal font: Cascadia Code, 11 pt · from Windows Terminal (PowerShell)');
  });
});
