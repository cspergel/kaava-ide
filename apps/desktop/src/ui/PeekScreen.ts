// The picture of a screen (the Spy plan, Task 6; D5): a PeekScreen (peek.ts: rows of style runs,
// the supervisor's engine's visible screen) drawn as DOM, in the terminal palette's colours. No
// xterm.js, no canvas, no WebGL context: a row is a div, a run a span its cells wide. Used by
// Peek, the preview grid's tiles, and the timeline's stored frames (the same shape on the wire).
//
// - `drawScreen(host, screen, palette)` draws into `host`, again on each frame: only the rows that
//   changed are rebuilt (a quiet status line costs one row), and a screen that scrolled has its
//   rows moved up, not rebuilt (`scrolledBy`: a working session's frame costs its new lines and
//   its status line). Text goes in as text, never as HTML.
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
  palette: ScreenPalette;
  /** The rows, in screen order (top first). Never moved in the DOM: a row scrolled off the top is
   *  placed again at the bottom (`top`), so no row is added or taken away while the size holds. */
  rows: HTMLElement[];
  /** Each row's key as drawn (`undefined`: to build). */
  keys: (string | undefined)[];
  /** One for the screen, over the rows, placed as it moves (hidden while the screen has none). */
  cursor: HTMLElement;
  /** The cursor as placed: `col,row` (row counted from `base`), or '' while hidden. */
  at: string;
  cols: number;
  /** How many rows the screen scrolled since its rows were last placed (each row's `top` counts from there). */
  base: number;
}
const drawn = new WeakMap<HTMLElement, Drawn>();

/** Text that may draw wider than its cells: anything but printable ASCII (1ch each in a mono font). */
const OVERFLOWS = /[^ -~]/;

/** Past this many rows scrolled, the rows are placed again from 0 (a `top` stays a small number). */
const REBASE = 10_000;

/** Counters (tests): rows built since the start. */
export const screenCounters = { rows: 0 };

/** Puts `el` at row `at` (from the top of the host: `base + y` rows down, the host moved up by `base` rows). */
function place(el: HTMLElement, at: number): void {
  el.style.top = `calc(${at} * 1.2em)`;
}

/** A row's runs, in order: each a span its cells wide after the blank cells before it. */
function buildRow(row: HTMLElement, line: PeekScreen['lines'][number], s: PeekScreen, p: ScreenPalette): void {
  const doc = row.ownerDocument;
  const spans: HTMLElement[] = [];
  let at = 0;
  for (const [col, cells, st, text] of line) {
    const span = doc.createElement('span');
    span.textContent = text;
    // In the row's flow, not placed (an absolute span is a paint layer of its own: ~100 a tile).
    if (col > at) span.style.marginLeft = `${col - at}ch`;
    span.style.width = `${cells}ch`;
    at = col + cells;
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
    // Cut to its cells only a run that can draw past them (a glyph not in the mono font's ASCII,
    // italic's overhang): a clip each is a paint chunk of its own on every frame (A8).
    if (attrs & ITALIC || OVERFLOWS.test(text)) span.className = 'pk-clip';
    spans.push(span);
  }
  row.replaceChildren(...spans);
}

/**
 * Draws `s` into `host` (a `.pk-screen`): one `.pk-row` per row, one span per run in the row's
 * flow, and one `.pk-cursor` over them. Rows that did not change since the last draw into this
 * host, in the same palette, are left as they are, and a frame with nothing new writes nothing. A
 * screen that scrolled keeps its rows still on screen where they are and moves the host up
 * (`transform`; its scale is the caller's, `style.scale`); the rows that scrolled off are placed
 * again at the bottom for the new lines. No element is added, taken away or moved in the DOM
 * while the size holds, so a working session's frame lays out and paints its new lines, its
 * status line and the cursor, and makes no paint layer (A8).
 */
export function drawScreen(host: HTMLElement, s: PeekScreen, p: ScreenPalette): void {
  const doc = host.ownerDocument;
  let d = drawn.get(host);
  if (!d || d.palette !== p || d.cursor.parentElement !== host) {
    const cursor = doc.createElement('span');
    cursor.className = 'pk-cursor';
    cursor.style.background = p.cursor;
    cursor.style.visibility = 'hidden';
    host.replaceChildren(cursor);
    host.style.transform = '';
    host.classList.add('pk-screen');
    host.style.color = p.fg;
    host.style.background = p.bg;
    d = { palette: p, rows: [], keys: [], cursor, at: '', cols: -1, base: 0 };
    drawn.set(host, d);
  }
  if (d.cols !== s.cols) {
    d.cols = s.cols;
    host.style.setProperty('--pk-cols', String(s.cols));
  }
  const { rows, keys } = d;
  if (rows.length !== s.rows) {
    host.style.setProperty('--pk-rows', String(s.rows));
    for (const row of rows.splice(s.rows)) row.remove();
    keys.length = Math.min(keys.length, s.rows);
    while (rows.length < s.rows) {
      const row = doc.createElement('div');
      row.className = 'pk-row';
      place(row, d.base + rows.length);
      host.insertBefore(row, d.cursor);
      rows.push(row);
    }
  }
  const next = s.lines.map((line) => JSON.stringify(line.map(([c, n, st, t]) => [c, n, s.styles[st], t])));
  // Scrolled (a working session's output): the rows still on screen stay as they are and the
  // host moves up; the rows gone off the top are placed again at the bottom, for the new lines.
  const k = scrolledBy(keys, next);
  const base = d.base;
  if (k > 0) {
    const off = rows.splice(0, k);
    rows.push(...off);
    keys.splice(0, k);
    d.base += k;
    off.forEach((row, i) => place(row, d!.base + s.rows - k + i));
  }
  if (d.base > REBASE) {
    d.base = 0;
    rows.forEach((row, y) => place(row, y));
  }
  if (d.base !== base) host.style.transform = d.base === 0 ? '' : `translateY(calc(${-d.base} * 1.2em))`;
  for (let y = 0; y < s.rows; y++) {
    if (keys[y] === next[y]) continue;
    keys[y] = next[y];
    screenCounters.rows++;
    buildRow(rows[y], s.lines[y], s, p);
  }
  keys.length = s.rows;
  const at = s.cursor ? `${s.cursor[0]},${d.base + s.cursor[1]}` : '';
  if (at !== d.at) {
    if (s.cursor) {
      d.cursor.style.left = `${s.cursor[0]}ch`;
      place(d.cursor, d.base + s.cursor[1]);
    }
    if ((at === '') !== (d.at === '')) d.cursor.style.visibility = at === '' ? 'hidden' : '';
    d.at = at;
  }
}

/** The rows of a drawn host, top first (tests): in the order they are placed, not the DOM's. */
export function drawnRowsOf(host: HTMLElement): HTMLElement[] {
  return drawn.get(host)?.rows.slice() ?? [];
}

/**
 * How many rows the screen scrolled up since `drawn` (each drawn row's key, top first): the shift
 * `k` that lines up the most rows (`next[y]` drawn at `y + k`), if it lines up more than staying put
 * does; else 0. Only a choice of what to build: the rows that still differ are built either way.
 */
export function scrolledBy(drawn: readonly (string | undefined)[], next: readonly string[]): number {
  if (drawn.length < 2) return 0;
  const at = new Map<string, number[]>();
  drawn.forEach((key, i) => {
    if (key === undefined) return;
    const list = at.get(key);
    if (list) list.push(i);
    else at.set(key, [i]);
  });
  const votes = new Map<number, number>();
  let still = 0;
  for (let y = 0; y < next.length; y++) {
    if (drawn[y] === next[y]) still++;
    for (const i of at.get(next[y]) ?? []) if (i > y) votes.set(i - y, (votes.get(i - y) ?? 0) + 1);
  }
  let best = 0;
  let most = still;
  for (const [k, v] of votes) if (v > most) [best, most] = [k, v];
  return best;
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
