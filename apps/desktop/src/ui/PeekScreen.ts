// The picture of a screen (the Spy plan, Task 6; D5): a PeekScreen (peek.ts: rows of style runs,
// the supervisor's engine's visible screen) drawn as DOM, in the terminal palette's colours. No
// xterm.js, no canvas, no WebGL context: a row is a div, a run a span placed at its column. Used by
// Peek, the preview grid's tiles, and the timeline's stored frames (the same shape on the wire).
//
// - `drawScreen(host, screen, palette)` draws into `host`, again on each frame: only the rows that
//   changed are rebuilt (a quiet status line costs one row). Text goes in as text, never as HTML.
// - `paletteOf(theme)`: the 256 colours, the foreground and background from xterm.js's theme
//   (the one the terminals are drawn with: Customize's Terminal colours).
// - `screenRows(screen)`: each row's text, blank-filled to its width (tests, accessible names).
// Its styles (`.pk-screen`, `.pk-row`) are ui/peek.css's: a chunk that draws with it and not through
// ui/Peek.tsx (which adds them) adds them itself, `import css from './peek.css?inline'` and
// `adoptCss('peek', css)` (ui/adopt-css.ts: a plain CSS import is dropped from a lazy chunk's build).
import type { ITheme } from '@xterm/xterm';
import { BOLD, DIM, HIDDEN, INVERSE, ITALIC, STRIKE, UNDERLINE, type PeekColour, type PeekScreen, type PeekStyle } from '../peek';

export interface ScreenPalette {
  fg: string;
  bg: string;
  cursor: string;
  /** The 256 palette colours. */
  colours: readonly string[];
}

const ANSI: ReadonlyArray<keyof ITheme> = [
  'black', 'red', 'green', 'yellow', 'blue', 'magenta', 'cyan', 'white',
  'brightBlack', 'brightRed', 'brightGreen', 'brightYellow', 'brightBlue', 'brightMagenta', 'brightCyan', 'brightWhite',
];
// xterm.js's own defaults, for a theme that leaves one out.
const XTERM_16 = ['#2e3436', '#cc0000', '#4e9a06', '#c4a000', '#3465a4', '#75507b', '#06989a', '#d3d7cf', '#555753', '#ef2929', '#8ae234', '#fce94f', '#729fcf', '#ad7fa8', '#34e2e2', '#eeeeec'];

const hex2 = (n: number): string => n.toString(16).padStart(2, '0');

/** The palette of an xterm.js theme: its 16 colours, then the 6x6x6 cube and the 24 greys. */
export function paletteOf(theme: ITheme): ScreenPalette {
  const colours: string[] = ANSI.map((k, i) => (typeof theme[k] === 'string' ? (theme[k] as string) : XTERM_16[i]));
  const levels = [0, 95, 135, 175, 215, 255];
  for (let i = 0; i < 216; i++) colours.push(`#${hex2(levels[Math.floor(i / 36)])}${hex2(levels[Math.floor(i / 6) % 6])}${hex2(levels[i % 6])}`);
  for (let i = 0; i < 24; i++) colours.push(`#${hex2(8 + i * 10).repeat(3)}`);
  (theme.extendedAnsi ?? []).forEach((c, i) => {
    if (i + 16 < 256) colours[i + 16] = c;
  });
  const fg = theme.foreground ?? '#ffffff';
  return { fg, bg: theme.background ?? '#000000', cursor: theme.cursor ?? fg, colours };
}

/** A run's colours: inverse swapped, bold in the bright colour as xterm.js draws it (0-7 to 8-15). `bg` null: the screen's own. */
export function runColours(style: PeekStyle, p: ScreenPalette): { fg: string; bg: string | null } {
  const [f, b, attrs] = style;
  const pick = (c: PeekColour, bold: boolean): string | null => (c === null ? null : typeof c === 'string' ? c : p.colours[bold && c < 8 ? c + 8 : c]);
  let fg = pick(f, (attrs & BOLD) !== 0) ?? p.fg;
  let bg = pick(b, false);
  if (attrs & INVERSE) [fg, bg] = [bg ?? p.bg, fg];
  return { fg, bg };
}

/** Each row's text, blank-filled to `cols` (a wide glyph's second cell takes no character). */
export function screenRows(s: PeekScreen): string[] {
  return s.lines.map((line) => {
    let out = '';
    let at = 0;
    for (const [col, cells, , text] of line) {
      out += ' '.repeat(col - at) + text;
      at = col + cells;
    }
    return out + ' '.repeat(s.cols - at);
  });
}

interface Drawn {
  keys: string[];
  palette: ScreenPalette;
}
const drawn = new WeakMap<HTMLElement, Drawn>();

/** Counters (tests): rows built since the start. */
export const screenCounters = { rows: 0 };

/**
 * Draws `s` into `host` (a `.pk-screen`): one `.pk-row` per row, one span per run at its column
 * (`left` in `ch`), the cursor as a `.pk-cursor`. Rows that did not change since the last draw
 * into this host, in the same palette, are left as they are.
 */
export function drawScreen(host: HTMLElement, s: PeekScreen, p: ScreenPalette): void {
  const doc = host.ownerDocument;
  let d = drawn.get(host);
  if (!d || d.palette !== p) {
    d = { keys: [], palette: p };
    drawn.set(host, d);
  }
  host.classList.add('pk-screen');
  host.style.setProperty('--pk-cols', String(s.cols));
  host.style.setProperty('--pk-rows', String(s.rows));
  host.style.color = p.fg;
  host.style.background = p.bg;
  while (host.children.length > s.rows) host.lastElementChild!.remove();
  while (host.children.length < s.rows) {
    const row = doc.createElement('div');
    row.className = 'pk-row';
    host.append(row);
  }
  d.keys.length = Math.min(d.keys.length, s.rows);
  for (let y = 0; y < s.rows; y++) {
    const line = s.lines[y];
    const cursor = s.cursor && s.cursor[1] === y ? s.cursor[0] : -1;
    const key = JSON.stringify([cursor, line.map(([c, n, st, t]) => [c, n, s.styles[st], t])]);
    if (d.keys[y] === key) continue;
    d.keys[y] = key;
    screenCounters.rows++;
    const row = host.children[y] as HTMLElement;
    const spans: HTMLElement[] = [];
    for (const [col, cells, st, text] of line) {
      const span = doc.createElement('span');
      span.textContent = text;
      span.style.left = `${col}ch`;
      span.style.width = `${cells}ch`;
      const style = s.styles[st];
      const { fg, bg } = runColours(style, p);
      const attrs = style[2];
      if (fg !== p.fg) span.style.color = fg;
      if (bg !== null) span.style.background = bg;
      if (attrs & BOLD) span.style.fontWeight = '700';
      if (attrs & ITALIC) span.style.fontStyle = 'italic';
      if (attrs & DIM) span.style.opacity = '0.6';
      const lines = [attrs & UNDERLINE ? 'underline' : '', attrs & STRIKE ? 'line-through' : ''].filter(Boolean).join(' ');
      if (lines) span.style.textDecoration = lines;
      if (attrs & HIDDEN) span.style.visibility = 'hidden';
      spans.push(span);
    }
    if (cursor >= 0) {
      const c = doc.createElement('span');
      c.className = 'pk-cursor';
      c.style.left = `${cursor}ch`;
      c.style.background = p.cursor;
      spans.push(c);
    }
    row.replaceChildren(...spans);
  }
}

/**
 * The scale that fits a screen of `cols` x `rows` into `box` (CSS pixels) at a font of `fontPx`:
 * never more than 1 (a small screen is not blown up), never under `min` (a picture, not a smudge;
 * the rest is cut off at the right, and at the top: the bottom rows, where a prompt is, stay).
 */
export function fitScale(cols: number, rows: number, box: { width: number; height: number }, fontPx: number, min = 0.45): number {
  const w = cols * fontPx * 0.6;
  const h = rows * fontPx * 1.2;
  return Math.max(min, Math.min(1, box.width / w, box.height / h));
}
