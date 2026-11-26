// @vitest-environment jsdom
// The picture of a screen (ui/PeekScreen.ts), against the engine itself: peek_screens.json holds
// each VT fixture's screen as the supervisor sends it and the rows `kaava-engine-dump` prints for
// it (crates/kaava-supervisor/src/peek.rs writes it and checks it is current). Drawn, every row
// reads as the dump's, cell for cell; its colours are the palette's.
import { describe, expect, it } from 'vitest';
import screens from '../../../../crates/kaava-ipc/fixtures/peek_screens.json';
import { TERMINAL_THEME } from '../design/tokens';
import { BOLD, DIM, HIDDEN, INVERSE, isScreen, STRIKE, UNDERLINE, type PeekScreen } from '../peek';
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
