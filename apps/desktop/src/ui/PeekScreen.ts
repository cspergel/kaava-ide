// The picture of a screen (the Spy plan, Task 6; D5): a PeekScreen (peek.ts: rows of style runs,
// the supervisor's engine's visible screen) drawn on a 2D canvas, in the terminal palette's colours.
// No xterm.js, no WebGL context: a canvas the box's size, its runs drawn with `fillText`. Used by
// Peek, the preview grid's tiles, and the timeline's stored frames (the same shape on the wire).
//
// - `drawScreen(canvas, screen, palette, view)` draws into `canvas`, again on each frame: only the
//   rows that changed are drawn again (a quiet status line costs one row), and a screen that
//   scrolled has its picture moved up, not drawn again (`scrolledBy`: a working session's frame
//   costs its new lines and its status line). A canvas is one paint layer with no style or layout
//   of its own, so a tile's frame costs the page no style, layout or DOM paint (A8).
// - `paletteOf(theme)`: the 256 colours, the foreground and background from xterm.js's theme
//   (the one the terminals are drawn with: Customize's Terminal colours).
// - `screenRows(screen)`: each row's text, blank-filled to its width (tests, accessible names).
// Its styles (`.pk-screen`) are ui/peek.css's: a chunk that draws with it and not through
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

/** The mini screen's font size (DESIGN §12a: a picture, not UI text), its line 1.2 of it. */
export const SCREEN_PX = 11.5;
const LINE = SCREEN_PX * 1.2;
/** `--k-font-mono` (tokens.css) when the page has none to read (tests). */
const MONO = '"Cascadia Mono", "Cascadia Code", Consolas, monospace';

/** Where a screen is shown: its box (CSS pixels) and the scale it is drawn at (`fitScale`). */
export interface ScreenView {
  width: number;
  height: number;
  scale: number;
}

/** The font's cell, measured once a page: its family, `ch` (the advance of "0") and the baseline in its 1.2 line. */
interface Cell {
  family: string;
  cw: number;
  baseline: number;
}
let cell: Cell | null = null;

function cellOf(ctx: CanvasRenderingContext2D, el: Element): Cell {
  if (cell) return cell;
  // Once a page, never on a frame: the token, so the canvas draws in the DOM's mono font.
  const doc = el.ownerDocument;
  const family = doc.defaultView?.getComputedStyle(doc.documentElement).getPropertyValue('--k-font-mono').trim() || MONO;
  ctx.font = `${SCREEN_PX}px ${family}`;
  const m = ctx.measureText('0');
  // As a line box: the font's ascent and descent rounded (Blink's), the leading split above and below.
  const a = Math.round(m.fontBoundingBoxAscent || SCREEN_PX * 0.8);
  const d = Math.round(m.fontBoundingBoxDescent || SCREEN_PX * 0.2);
  cell = { family, cw: m.width || SCREEN_PX * 0.6, baseline: (LINE - a - d) / 2 + a };
  return cell;
}

interface Drawn {
  ctx: CanvasRenderingContext2D | null;
  palette: ScreenPalette;
  /** What the canvas was set up for (its size, scale and the screen's): a change draws it all again. */
  setup: string;
  /** Each row's key as drawn (`undefined`: to draw), top first. */
  keys: (string | undefined)[];
  /** Rows scrolled since set up: screen row `y` is row `base + y` of the picture (its place, `top`). */
  base: number;
  /** The cursor as drawn (`col,row`), or ''. */
  at: string;
  /** The screen last drawn (its text: `drawnTextOf`). */
  screen: PeekScreen;
}
const drawn = new WeakMap<HTMLCanvasElement, Drawn>();

/** Text that may draw wider than its cells: anything but printable ASCII (1ch each in a mono font). */
const OVERFLOWS = /[^ -~]/;

/** Counters (tests): rows drawn, and frames whose picture was moved up (a scroll), since the start. */
export const screenCounters = { rows: 0, shifts: 0 };

/**
 * Draws `s` into `canvas` (a `.pk-screen` the size of its box, `view`): scaled by `view.scale`,
 * its bottom rows at the bottom (a taller or wider screen is cut off at the top and the right).
 * - Only the rows that changed since the last draw are drawn again, in the same palette, and a
 *   frame with nothing new draws nothing. A screen that scrolled has its picture copied up onto
 *   itself and draws its new lines, its status line and the cursor's rows: rows sit at whole
 *   device pixels (`top`), so a row moved up is the same pixels as the row drawn there.
 * - Text is drawn as text (`fillText`), never read as markup.
 * - No layout is read: the box comes from the caller, the font's cell is measured once a page.
 * Without a 2D context (tests) it draws nothing, and keeps what it would have drawn.
 */
export function drawScreen(canvas: HTMLCanvasElement, s: PeekScreen, p: ScreenPalette, view: ScreenView): void {
  const dpr = canvas.ownerDocument.defaultView?.devicePixelRatio || 1;
  const W = Math.round(view.width * dpr);
  const H = Math.round(view.height * dpr);
  const k = view.scale * dpr;
  const setup = `${W}x${H}@${k} ${s.cols}x${s.rows}`;
  let d = drawn.get(canvas);
  if (!d || d.palette !== p || d.setup !== setup) {
    if (canvas.width !== W) canvas.width = W;
    if (canvas.height !== H) canvas.height = H;
    const ctx = d ? d.ctx : canvas.getContext('2d');
    ctx?.clearRect(0, 0, W, H);
    d = { ctx, palette: p, setup, keys: [], base: 0, at: '', screen: s };
    drawn.set(canvas, d);
  }
  const it = d;
  it.screen = s;
  const { ctx, keys } = it;
  const P = LINE * k;
  // Row `a` of the picture starts at `top(a)`, whole device pixels; the screen's last row ends at the bottom.
  const top = (a: number): number => H - Math.round((it.base + s.rows) * P) + Math.round(a * P);
  const next = s.lines.map((line) => JSON.stringify(line.map(([c, n, st, t]) => [c, n, s.styles[st], t])));
  const cur = it.at ? Number(it.at.split(',')[1]) : -1;
  const n = scrolledBy(keys, next);
  if (n > 0) {
    const by = Math.round((it.base + n + s.rows) * P) - Math.round((it.base + s.rows) * P);
    keys.splice(0, n);
    it.base += n;
    screenCounters.shifts++;
    if (ctx) {
      ctx.save();
      ctx.setTransform(1, 0, 0, 1, 0, 0);
      ctx.globalCompositeOperation = 'copy';
      ctx.drawImage(canvas, 0, by, W, H - by, 0, 0, W, H - by);
      ctx.restore();
      const first = top(it.base);
      if (first > 0) ctx.clearRect(0, 0, W, first);
    }
  }
  const at = s.cursor ? `${s.cursor[0]},${s.cursor[1]}` : '';
  // The cursor's rows, where it was (moved up with the picture) and where it is, when either moved.
  const was = at !== it.at || n > 0 ? cur - n : -1;
  const now = at !== it.at || n > 0 ? (s.cursor?.[1] ?? -1) : -1;
  const g = ctx ? cellOf(ctx, canvas) : null;
  for (let y = 0; y < s.rows; y++) {
    if (keys[y] === next[y] && y !== was && y !== now) continue;
    keys[y] = next[y];
    const y1 = top(it.base + y + 1);
    if (y1 <= 0) continue; // above the box
    screenCounters.rows++;
    if (ctx && g) drawRow(ctx, g, s, p, y, top(it.base + y), y1, k, W);
  }
  keys.length = s.rows;
  it.at = at;
}

/** Row `y` of `s` into its band `y0..y1` (device pixels): the screen's background, the runs, the cursor over them. */
function drawRow(ctx: CanvasRenderingContext2D, g: Cell, s: PeekScreen, p: ScreenPalette, y: number, y0: number, y1: number, k: number, W: number): void {
  const t = y0 / k;
  const h = (y1 - y0) / k;
  const { cw } = g;
  // The baseline on a whole device pixel, down from the line's (as the DOM's text lands: A8's pixels).
  const base = (y0 + Math.floor(g.baseline * k)) / k;
  ctx.save();
  ctx.setTransform(k, 0, 0, k, 0, 0);
  ctx.beginPath();
  ctx.rect(0, t, W / k, h);
  ctx.clip();
  ctx.clearRect(0, t, W / k, h);
  ctx.fillStyle = p.bg;
  ctx.fillRect(0, t, s.cols * cw, h);
  let font = '';
  for (const [col, cells, st, text] of s.lines[y]) {
    const style = s.styles[st];
    const attrs = style[2];
    if (attrs & HIDDEN) continue;
    const { fg, bg } = runColours(style, p);
    const x = col * cw;
    const w = cells * cw;
    ctx.globalAlpha = attrs & DIM ? 0.6 : 1;
    if (bg !== null) {
      ctx.fillStyle = bg;
      ctx.fillRect(x, t, w, LINE);
    }
    const f = `${attrs & ITALIC ? 'italic ' : ''}${attrs & BOLD ? '700 ' : ''}${SCREEN_PX}px ${g.family}`;
    if (f !== font) ctx.font = font = f;
    ctx.fillStyle = fg;
    // Cut to its cells only a run that can draw past them (a glyph not in the mono font's ASCII, italic's overhang).
    const cut = (attrs & ITALIC) !== 0 || OVERFLOWS.test(text);
    if (cut) {
      ctx.save();
      ctx.beginPath();
      ctx.rect(x, t, w, h);
      ctx.clip();
    }
    ctx.fillText(text, x, base);
    if (cut) ctx.restore();
    if (attrs & UNDERLINE) ctx.fillRect(x, base + 1, w, 1);
    if (attrs & STRIKE) ctx.fillRect(x, base - SCREEN_PX * 0.3, w, 1);
  }
  if (s.cursor?.[1] === y) {
    ctx.globalAlpha = 0.7;
    ctx.fillStyle = p.cursor;
    ctx.fillRect(s.cursor[0] * cw, t, cw, LINE);
  }
  ctx.restore();
}

/** The text last drawn into `canvas`, its runs in order (tests: the picture's accessible name is its box's). */
export function drawnTextOf(canvas: HTMLCanvasElement): string {
  return drawn.get(canvas)?.screen.lines.flatMap((line) => line.map((r) => r[3])).join('') ?? '';
}

/**
 * How many rows the screen scrolled up since `drawn` (each drawn row's key, top first): the shift
 * `k` that lines up the most rows (`next[y]` drawn at `y + k`), if it lines up more than staying put
 * does; else 0. Only a choice of what to draw: the rows that still differ are drawn either way.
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
