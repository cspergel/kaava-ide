// @vitest-environment jsdom
// The picture of a screen (ui/PeekScreen.ts), against the engine itself: peek_screens.json holds
// each VT fixture's screen as the supervisor sends it and the rows `kaava-engine-dump` prints for
// it (crates/kaava-supervisor/src/peek.rs writes it and checks it is current). Drawn on a canvas
// (testing/canvas2d.ts logs what is drawn), every run lands at its row and cell in its colours,
// and a frame draws only what changed (A8).
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import screens from '../../../../crates/kaava-ipc/fixtures/peek_screens.json';
import { TERMINAL_THEME } from '../design/tokens';
import { BOLD, DIM, HIDDEN, INVERSE, ITALIC, isScreen, STRIKE, UNDERLINE, type PeekScreen } from '../peek';
import { fakeCanvas, layoutReads, type Call, type FakeContext2D } from '../testing/canvas2d';
import { drawnTextOf, drawScreen, fitScale, paletteOf, runColours, SCREEN_PX, screenCounters, screenRows } from './PeekScreen';

const palette = paletteOf(TERMINAL_THEME);
/** The fake font's cell: 7 px wide; a 1.2 line of 13.8 px, its baseline 9.9 down (ascent 9, descent 3). */
const CW = 7;
const P = SCREEN_PX * 1.2;

let ctxOf: (c: HTMLCanvasElement) => FakeContext2D;
beforeEach(() => {
  ctxOf = fakeCanvas();
});
afterEach(() => vi.restoreAllMocks());

/** A canvas showing all of `s` at scale 1 (the box its size), drawn once; its context's log emptied. */
function shown(s: PeekScreen): { canvas: HTMLCanvasElement; ctx: FakeContext2D; draw: (next: PeekScreen) => Call[] } {
  const canvas = document.createElement('canvas');
  const view = { width: s.cols * CW, height: Math.round(s.rows * P), scale: 1 };
  drawScreen(canvas, s, palette, view);
  const ctx = ctxOf(canvas);
  ctx.take();
  return { canvas, ctx, draw: (next) => (drawScreen(canvas, next, palette, view), ctx.take()) };
}

/** Each fillText as [row, col, text] (`base`: rows scrolled since the canvas was set up). */
function texts(calls: Call[], rows: number, base = 0): Array<[number, number, string]> {
  const H = Math.round(rows * P);
  const top = (a: number): number => H - Math.round((base + rows) * P) + Math.round(a * P);
  return calls
    .filter((c) => c.op === 'fillText')
    .map((c) => {
      const [text, x, y] = c.args as [string, number, number];
      const row = Array.from({ length: rows }, (_, r) => r).find((r) => top(base + r) + 9 === y);
      return [row ?? -1, x / CW, text];
    });
}

/** The rows a frame drew (each starts with a clip to its band). */
const rowsDrawn = (calls: Call[]): number => calls.filter((c, i) => c.op === 'rect' && calls[i - 1]?.op === 'beginPath' && calls[i - 2]?.op === 'setTransform').length;

describe('the picture of a screen', () => {
  it('every fixture parses as a screen, and draws each run at its row and cell in its colours', () => {
    expect(screens.map((s) => s.name)).toEqual(['claude-like', 'flood-tail', 'torture']);
    for (const f of screens) {
      expect(isScreen(f.screen), f.name).toBe(true);
      const s = f.screen as PeekScreen;
      expect(screenRows(s), f.name).toEqual(f.rows);
      const canvas = document.createElement('canvas');
      drawScreen(canvas, s, palette, { width: s.cols * CW, height: Math.round(s.rows * P), scale: 1 });
      const calls = ctxOf(canvas).take();
      const want = s.lines.flatMap((line, y) => line.filter((r) => !(s.styles[r[2]][2] & HIDDEN)).map((r) => [y, r[0], r[3]]));
      expect(texts(calls, s.rows), f.name).toEqual(want);
      const fills = calls.filter((c) => c.op === 'fillText').map((c) => c.fill);
      expect(fills, f.name).toEqual(s.lines.flatMap((line) => line.filter((r) => !(s.styles[r[2]][2] & HIDDEN)).map((r) => runColours(s.styles[r[2]], palette).fg)));
      expect(drawnTextOf(canvas)).toBe(s.lines.flatMap((l) => l.map((r) => r[3])).join(''));
    }
  });

  it('sizes the canvas to its box in device pixels and draws at the fit’s scale', () => {
    vi.spyOn(window, 'devicePixelRatio', 'get').mockReturnValue(1.5);
    const canvas = document.createElement('canvas');
    const s: PeekScreen = { cols: 120, rows: 60, styles: [[null, null, 0]], lines: Array.from({ length: 60 }, (_, y) => [[0, 6, 0, `row ${String(y).padStart(2, '0')}`]]) };
    drawScreen(canvas, s, palette, { width: 300, height: 186, scale: 0.45 });
    expect([canvas.width, canvas.height]).toEqual([450, 279]);
    const calls = ctxOf(canvas).take();
    const text = calls.filter((c) => c.op === 'fillText');
    expect(new Set(text.map((c) => c.scale))).toEqual(new Set([0.45 * 1.5]));
    // Cut off at the top: only the rows that reach into the box are drawn (30 of 60), the bottom one last.
    const p = P * 0.675;
    const into = Array.from({ length: 60 }, (_, y) => y).filter((y) => 279 - Math.round(60 * p) + Math.round((y + 1) * p) > 0);
    expect(into).toHaveLength(30);
    expect(text.map((c) => c.args[0])).toEqual(into.map((y) => `row ${String(y).padStart(2, '0')}`));
    expect(rowsDrawn(calls)).toBe(30);
  });

  it('draws again only the rows that changed', () => {
    const s = JSON.parse(JSON.stringify(screens[0].screen)) as PeekScreen;
    const { canvas, ctx, draw } = shown(s);
    expect(draw(s)).toEqual([]);
    s.lines[3] = [[0, 4, 0, 'NEW!']];
    const calls = draw(s);
    expect(rowsDrawn(calls)).toBe(1);
    expect(texts(calls, s.rows)).toEqual([[3, 0, 'NEW!']]);
    // Another palette draws everything again.
    drawScreen(canvas, s, paletteOf({ ...TERMINAL_THEME }), { width: s.cols * CW, height: Math.round(s.rows * P), scale: 1 });
    expect(rowsDrawn(ctx.take())).toBe(s.rows);
  });

  it('a frame with nothing new draws nothing (A8: a quiet tile); the cursor moved, its two rows', () => {
    const s = JSON.parse(JSON.stringify(screens[0].screen)) as PeekScreen;
    const { draw } = shown(s);
    expect(draw(JSON.parse(JSON.stringify(s)) as PeekScreen)).toEqual([]);
    const calls = draw({ ...s, cursor: [0, 0] });
    expect(rowsDrawn(calls)).toBe(2);
    // The cursor: its cell over the row, in the palette's cursor colour at 0.7.
    const cursor = calls.filter((c) => c.op === 'fillRect' && c.fill === palette.cursor);
    expect(cursor.map((c) => [c.args[0], c.args[2], c.alpha])).toEqual([[0, CW, 0.7]]);
  });

  it('a screen that scrolled is moved up on the canvas and draws only its new lines, its status and the cursor’s rows (A8: a tile of a working session)', () => {
    // Claude Code at work: a line of output every half second above a status line that redraws.
    // At a tile's 2 fps each frame is the last one scrolled by a line or more, with a new status:
    // every row's place changed, but only the new lines and the status are new.
    const at = (n: number, status: string): PeekScreen => ({
      cols: 40,
      rows: 12,
      cursor: [2, 11],
      styles: [[null, null, 0], [3, null, BOLD]],
      lines: [...Array.from({ length: 11 }, (_, y) => [[0, 4, 1, `L${String(n + y).padStart(2, '0')}`], [5, 10, 0, `output ${n + y}`]] as PeekScreen['lines'][number]), [[0, status.length, 0, status]]],
    });
    const { draw } = shown(at(0, '⠋ Working… (1s)'));
    const shifts = screenCounters.shifts;
    const calls = draw(at(1, '⠙ Working… (1s)'));
    expect(screenCounters.shifts - shifts).toBe(1);
    // One copy of the canvas onto itself, a whole number of pixels up (row 1's place to row 0's), replacing what was there.
    const copy = calls.filter((c) => c.op === 'drawImage');
    expect(copy).toHaveLength(1);
    const by = Math.round(13 * P) - Math.round(12 * P);
    expect([copy[0].args[0] instanceof HTMLCanvasElement, copy[0].args[2], copy[0].args[6], copy[0].composite, copy[0].scale]).toEqual([true, by, 0, 'copy', 1]);
    // Then the new line (row 10) and the status (11, with the cursor), and the row the cursor was on (10): not all 12.
    expect(rowsDrawn(calls)).toBe(2);
    expect(texts(calls, 12, 1).map(([y, , t]) => [y, t])).toEqual([[10, 'L11'], [10, 'output 11'], [11, '⠙ Working… (1s)']]);
    // Three lines at once.
    const three = draw(at(4, '⠹ Working… (2s)'));
    expect(rowsDrawn(three)).toBe(4);
    expect(texts(three, 12, 4).map(([y, , t]) => [y, t])).toEqual([[8, 'L12'], [8, 'output 12'], [9, 'L13'], [9, 'output 13'], [10, 'L14'], [10, 'output 14'], [11, '⠹ Working… (2s)']]);
  });

  it('a frame reads no layout or style (A8)', () => {
    const s = JSON.parse(JSON.stringify(screens[0].screen)) as PeekScreen;
    const { draw } = shown(s);
    const reads = layoutReads();
    s.lines.push(s.lines.shift()!);
    draw(s);
    draw({ ...s, cursor: [1, 1] });
    draw(s);
    expect(reads()).toBe(0);
  });

  it('cuts to its cells only a run that can draw past them: not plain ASCII, or italic', () => {
    const s: PeekScreen = { cols: 40, rows: 1, styles: [[null, null, 0], [null, null, ITALIC]], lines: [[[0, 5, 0, 'plain'], [6, 2, 0, '⠋'], [9, 4, 0, '日本'], [14, 6, 1, 'italic']]] };
    const canvas = document.createElement('canvas');
    drawScreen(canvas, s, palette, { width: 280, height: 14, scale: 1 });
    const calls = ctxOf(canvas).take();
    const cut = calls.filter((c) => c.op === 'fillText').map((c) => calls[calls.indexOf(c) - 1].op === 'clip');
    expect(cut).toEqual([false, true, true, true]);
    // A cut is its run's cells.
    const rects = calls.filter((c, i) => c.op === 'rect' && calls[i + 1]?.op === 'clip' && calls[i - 1]?.op === 'beginPath' && calls[i - 2]?.op === 'save');
    expect(rects.map((c) => [c.args[0], c.args[2]])).toEqual([[6 * CW, 2 * CW], [9 * CW, 4 * CW], [14 * CW, 6 * CW]]);
  });

  it('draws text as text, never as markup', () => {
    const canvas = document.createElement('canvas');
    drawScreen(canvas, { cols: 30, rows: 1, styles: [[null, null, 0]], lines: [[[0, 22, 0, '<img src=x onerror=1>!']]] }, palette, { width: 210, height: 14, scale: 1 });
    expect(canvas.childNodes).toHaveLength(0);
    expect(ctxOf(canvas).calls.filter((c) => c.op === 'fillText').map((c) => c.args[0])).toEqual(['<img src=x onerror=1>!']);
  });

  it('colours a run from the palette: an index, bold in the bright colour, RGB, inverse, the defaults', () => {
    expect(runColours([1, null, 0], palette)).toEqual({ fg: palette.colours[1], bg: null });
    expect(runColours([1, null, BOLD], palette)).toEqual({ fg: palette.colours[9], bg: null });
    // The boundary: 8 and up are not made brighter.
    expect(runColours([8, null, BOLD], palette).fg).toBe(palette.colours[8]);
    expect(runColours(['#0102ff', 196, 0], palette)).toEqual({ fg: '#0102ff', bg: '#ff0000' });
    expect(runColours([null, null, INVERSE], palette)).toEqual({ fg: palette.bg, bg: palette.fg });
    expect(runColours([2, 4, INVERSE], palette)).toEqual({ fg: palette.colours[4], bg: palette.colours[2] });
    expect(palette.colours).toHaveLength(256);
    expect([palette.colours[16], palette.colours[231], palette.colours[232], palette.colours[255]]).toEqual(['#000000', '#ffffff', '#080808', '#eeeeee']);
    expect(palette.colours[1]).toBe(TERMINAL_THEME.red);
  });

  it('draws the attributes and the cursor', () => {
    const s: PeekScreen = { cols: 10, rows: 1, cursor: [8, 0], styles: [[null, 4, BOLD | DIM | UNDERLINE | STRIKE], [null, null, HIDDEN], [2, null, ITALIC]], lines: [[[0, 3, 0, 'abc'], [4, 3, 1, 'pwd'], [7, 1, 2, 'i']]] };
    const { canvas, draw } = shown({ ...s, lines: [[]] });
    const calls = draw(s);
    const text = calls.filter((c) => c.op === 'fillText');
    // The hidden run is not drawn.
    expect(text.map((c) => c.args[0])).toEqual(['abc', 'i']);
    expect(text[0].font).toMatch(/^700 11\.5px /);
    expect(text[0].alpha).toBe(0.6);
    expect(text[1].font).toMatch(/^italic 11\.5px /);
    // Its background (the cells' width, the line's height), then underline and strike over its cells.
    const rects = calls.filter((c) => c.op === 'fillRect').map((c) => [c.fill, c.args[0], c.args[2], c.alpha]);
    expect(rects).toContainEqual([palette.colours[4], 0, 3 * CW, 0.6]);
    expect(rects.filter((r) => r[0] === palette.fg && r[2] === 3 * CW)).toHaveLength(2);
    expect(rects.at(-1)).toEqual([palette.cursor, 8 * CW, CW, 0.7]);
    // No cursor: its row drawn again without it.
    const gone = draw({ ...s, cursor: undefined });
    expect(rowsDrawn(gone)).toBe(1);
    expect(gone.filter((c) => c.op === 'fillRect' && c.fill === palette.cursor)).toEqual([]);
    expect(drawnTextOf(canvas)).toBe('abcpwdi');
  });

  it('draws nothing without a 2D context, and keeps what it would have drawn', () => {
    vi.restoreAllMocks();
    vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(null);
    const canvas = document.createElement('canvas');
    drawScreen(canvas, screens[0].screen as PeekScreen, palette, { width: 300, height: 186, scale: 0.45 });
    expect(drawnTextOf(canvas)).toContain((screens[0].screen as PeekScreen).lines[0][0]?.[3] ?? '');
  });

  it('fits a screen into its box, never up and never below the floor', () => {
    expect(fitScale(40, 10, { width: 1000, height: 1000 }, 11.5)).toBe(1);
    const k = fitScale(120, 30, { width: 418, height: 188 }, 11.5);
    expect(k).toBeCloseTo(Math.min(418 / (120 * 11.5 * 0.6), 188 / (30 * 11.5 * 1.2)));
    expect(fitScale(1000, 500, { width: 300, height: 180 }, 11.5)).toBe(0.45);
  });
});
