// @vitest-environment jsdom
// The picture of a screen (ui/PeekScreen.ts), against the engine itself: peek_screens.json holds
// each VT fixture's screen as the supervisor sends it and the rows `kaava-engine-dump` prints for
// it (crates/kaava-supervisor/src/peek.rs writes it and checks it is current). Drawn, every row
// reads as the dump's, cell for cell; its colours are the palette's.
import { describe, expect, it } from 'vitest';
import screens from '../../../../crates/kaava-ipc/fixtures/peek_screens.json';
import { TERMINAL_THEME } from '../design/tokens';
import { BOLD, DIM, HIDDEN, INVERSE, ITALIC, isScreen, STRIKE, UNDERLINE, type PeekScreen } from '../peek';
import { drawScreen, fitScale, paletteOf, runColours, screenCounters, screenRows } from './PeekScreen';

const palette = paletteOf(TERMINAL_THEME);

/** A drawn row back to its text: each span's text at the column its `left` names, gaps blank. */
function drawnRows(host: HTMLElement, cols: number): string[] {
  return [...host.children].map((row) => {
    const cells: string[] = Array(cols).fill(' ');
    for (const span of row.children as HTMLCollectionOf<HTMLElement>) {
      if (span.classList.contains('pk-cursor')) continue;
      const col = parseInt(span.style.left, 10);
      const width = parseInt(span.style.width, 10);
      // The run's text starts in its first cell; its other cells are taken by it.
      cells[col] = span.textContent ?? '';
      for (let i = 1; i < width; i++) cells[col + i] = '';
    }
    return cells.join('');
  });
}

describe('the picture of a screen', () => {
  it('every fixture parses as a screen, and draws as the engine dump’s rows', () => {
    expect(screens.map((s) => s.name)).toEqual(['claude-like', 'flood-tail', 'torture']);
    for (const f of screens) {
      expect(isScreen(f.screen), f.name).toBe(true);
      const s = f.screen as PeekScreen;
      expect(screenRows(s), f.name).toEqual(f.rows);
      const host = document.createElement('div');
      drawScreen(host, s, palette);
      expect(host.children).toHaveLength(s.rows);
      expect(drawnRows(host, s.cols), f.name).toEqual(f.rows);
    }
  });

  it('draws again only the rows that changed', () => {
    const s = JSON.parse(JSON.stringify(screens[0].screen)) as PeekScreen;
    const host = document.createElement('div');
    drawScreen(host, s, palette);
    const before = screenCounters.rows;
    drawScreen(host, s, palette);
    expect(screenCounters.rows - before).toBe(0);
    s.lines[3] = [[0, 4, 0, 'NEW!']];
    drawScreen(host, s, palette);
    expect(screenCounters.rows - before).toBe(1);
    expect(drawnRows(host, s.cols)[3].trimEnd()).toBe('NEW!');
    // Another palette draws everything again.
    drawScreen(host, s, paletteOf({ ...TERMINAL_THEME }));
    expect(screenCounters.rows - before).toBe(1 + s.rows);
  });

  it('a screen that scrolled moves its rows up and builds only the new ones (A8: a tile of a working session)', () => {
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
    const host = document.createElement('div');
    drawScreen(host, at(0, '⠋ Working… (1s)'), palette);
    const rowsBefore = [...host.children];
    const before = screenCounters.rows;
    const next = at(1, '⠙ Working… (1s)');
    drawScreen(host, next, palette);
    expect(screenCounters.rows - before).toBe(2); // the new line and the status, not all 12
    expect(drawnRows(host, 40)).toEqual(screenRows(next));
    // The rows kept are the same elements, a row higher; the top one is gone.
    expect(host.children[0]).toBe(rowsBefore[1]);
    expect(host.children[9]).toBe(rowsBefore[10]);
    expect(host.children).toHaveLength(12);
    // Three lines at once, and the cursor's row still drawn with its cursor.
    const three = at(4, '⠹ Working… (2s)');
    drawScreen(host, three, palette);
    expect(screenCounters.rows - before).toBe(2 + 4);
    expect(drawnRows(host, 40)).toEqual(screenRows(three));
    expect(host.children[11].querySelector('.pk-cursor')).not.toBeNull();
    expect(host.querySelectorAll('.pk-cursor')).toHaveLength(1);
  });

  it('cuts to its cells only a run that can draw past them: not plain ASCII, or italic', () => {
    const host = document.createElement('div');
    const s: PeekScreen = { cols: 40, rows: 1, styles: [[null, null, 0], [null, null, ITALIC]], lines: [[[0, 5, 0, 'plain'], [6, 2, 0, '⠋'], [9, 4, 0, '日本'], [14, 6, 1, 'italic']]] };
    drawScreen(host, s, palette);
    const spans = [...host.firstElementChild!.children];
    expect(spans.map((x) => x.classList.contains('pk-clip'))).toEqual([false, true, true, true]);
  });

  it('a screen scrolled many times is placed from 0 again, its rows still in order', () => {
    const host = document.createElement('div');
    const at = (n: number): PeekScreen => ({ cols: 10, rows: 3, styles: [[null, null, 0]], lines: [0, 1, 2].map((y) => [[0, String(n + y).length, 0, String(n + y)]]) });
    for (let n = 0; n <= 10_001; n += 1) drawScreen(host, at(n), palette);
    expect(drawnRows(host, 10).map((r) => r.trim())).toEqual(['10001', '10002', '10003']);
    // A length in rows (1.2em each), as the DOM gives it back (`calc(2.4em)`).
    const rows = (css: string): number => Math.round(parseFloat(css.replace(/^.*?calc\(/, '')) / 1.2);
    expect([...host.children].map((r) => rows((r as HTMLElement).style.top))).toEqual([0, 1, 2]);
    expect(host.style.transform).toBe('');
    drawScreen(host, at(10_002), palette);
    expect(rows(host.style.transform)).toBe(-1);
    expect([...host.children].map((r) => rows((r as HTMLElement).style.top))).toEqual([1, 2, 3]);
  });

  it('puts text in as text, never as markup', () => {
    const host = document.createElement('div');
    drawScreen(host, { cols: 30, rows: 1, styles: [[null, null, 0]], lines: [[[0, 22, 0, '<img src=x onerror=1>!']]] }, palette);
    expect(host.querySelector('img')).toBeNull();
    expect(host.textContent).toBe('<img src=x onerror=1>!');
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
    const host = document.createElement('div');
    const s: PeekScreen = { cols: 10, rows: 1, cursor: [8, 0], styles: [[null, 4, BOLD | DIM | UNDERLINE | STRIKE], [null, null, HIDDEN]], lines: [[[0, 3, 0, 'abc'], [4, 3, 1, 'pwd']]] };
    drawScreen(host, s, palette);
    const [a, hidden, cursor] = [...host.firstElementChild!.children] as HTMLElement[];
    expect([a.style.fontWeight, a.style.opacity, a.style.textDecoration, a.style.background !== '']).toEqual(['700', '0.6', 'underline line-through', true]);
    expect(hidden.style.visibility).toBe('hidden');
    expect(cursor.classList.contains('pk-cursor')).toBe(true);
    expect(cursor.style.left).toBe('8ch');
  });

  it('fits a screen into its box, never up and never below the floor', () => {
    expect(fitScale(40, 10, { width: 1000, height: 1000 }, 11.5)).toBe(1);
    const k = fitScale(120, 30, { width: 418, height: 188 }, 11.5);
    expect(k).toBeCloseTo(Math.min(418 / (120 * 11.5 * 0.6), 188 / (30 * 11.5 * 1.2)));
    expect(fitScale(1000, 500, { width: 300, height: 180 }, 11.5)).toBe(0.45);
  });
});
