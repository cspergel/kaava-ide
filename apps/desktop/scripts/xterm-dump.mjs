// A reference xterm.js (@xterm/headless 6.0.0 + unicode11, the options Kaava's terminals use) and
// its state as canonical text, the same text `kaava-engine-dump` prints for the supervisor's
// engine (crates/kaava-supervisor/src/engine/canonical.rs), so the two compare line by line.
//   node scripts/xterm-dump.mjs <stream.bin> <cols> <rows>    prints the dump of a stream
//
// The dump: `size C R`; one `line <isWrapped> <cells>` per buffer row, oldest first, each cell
// `chars|width|written|fg|bg|flags|ulc|link` (runs of equal cells as `cell*N`); then the cursor
// (`x` is `cols` while a wrap is pending) and the saved cursor (where DECRC would put it), each
// with its pen `fg|bg|flags|ulc|link`, the scroll
// region, the modes, the character sets, the cursor style an app set, the visibility, the buffer
// and the title. `written` is xterm.js's "has content" (a printed space has it, an erased cell
// not). Synchronized output (`?2026`) is left out: the engine applies it at once by design.
import { readFileSync } from 'node:fs';
import { pathToFileURL } from 'node:url';
import headless from '@xterm/headless';
import { Unicode11Addon } from '@xterm/addon-unicode11';

const { Terminal } = headless;

/** A terminal as Kaava's (main.ts `TERMINAL_OPTIONS`: no windowsPty, no windowsMode, no reflowCursorLine). */
export function makeTerminal(cols, rows) {
  const t = new Terminal({ cols, rows, scrollback: 10_000, allowProposedApi: true });
  t.loadAddon(new Unicode11Addon());
  t.unicode.activeVersion = '11';
  t.kaavaTitle = '';
  t.onTitleChange((title) => (t.kaavaTitle = title));
  return t;
}

/** Writes `data` and resolves once it is parsed. */
export const write = (t, data) => new Promise((done) => t.write(data, done));

/** Writes a stream in 4 KiB chunks, as output arrives. */
export async function feed(t, bytes) {
  for (let at = 0; at < bytes.length; at += 4096) await write(t, bytes.subarray(at, at + 4096));
}

const hex = (s) => [...s].map((c) => c.codePointAt(0).toString(16)).join('+');
const escapeText = (s) => s.replace(/[^\x21-\x7e]|[%|*]/gu, (c) => '%' + c.codePointAt(0).toString(16) + ';');

function color(cell, fg) {
  if (fg ? cell.isFgDefault() : cell.isBgDefault()) return 'd';
  const v = fg ? cell.getFgColor() : cell.getBgColor();
  if (fg ? cell.isFgPalette() : cell.isBgPalette()) return 'p' + v;
  return 'r' + v.toString(16).padStart(6, '0');
}

/** `fg|bg|flags|ulc|link` of a cell or a pen (an `AttributeData`). */
function attrs(a, links) {
  let flags = '';
  if (a.isBold()) flags += 'b';
  if (a.isDim()) flags += 'd';
  if (a.isItalic()) flags += 'i';
  // `extended` is only loaded for cells that have extended attributes (else it is stale).
  const ext = a.hasExtendedAttrs() ? a.extended : null;
  // The stored underline (FgFlags.UNDERLINE) and style: `isUnderline()` and `underlineStyle` also
  // report a linked cell as (dashed) underlined, which is how xterm.js draws links.
  const underlined = (a.fg & 0x10000000) !== 0;
  if (underlined) flags += 'u' + ((ext ? (ext._ext >> 26) & 7 : 0) || 1);
  if (a.isBlink()) flags += 'k';
  if (a.isInverse()) flags += 'v';
  if (a.isInvisible()) flags += 'h';
  if (a.isStrikethrough()) flags += 's';
  if (a.isOverline()) flags += 'o';
  // The stored underline colour (its getters fall back to the foreground when there is none).
  let ulc = '';
  if (underlined && ext) {
    const u = ext.underlineColor;
    const mode = u & 0x3000000; // Attributes.CM_MASK: 0 default, P16, P256, RGB
    if (mode === 0x3000000) ulc = 'r' + (u & 0xffffff).toString(16).padStart(6, '0');
    else if (mode) ulc = 'p' + (u & 0xff);
  }
  const urlId = ext ? ext.urlId : 0;
  const link = urlId ? links.getLinkData(urlId)?.uri ?? '?' : '';
  return [color(a, true), color(a, false), flags, ulc, escapeText(link)].join('|');
}

/** The canonical text of `t`'s state. */
export function canonical(t) {
  const core = t._core;
  const buf = core._bufferService.buffer;
  const links = core._oscLinkService;
  const CellData = buf.getNullCell().constructor;
  const cd = new CellData();
  const out = [`size ${t.cols} ${t.rows}`];
  for (let y = 0; y < buf.lines.length; y++) {
    const line = buf.lines.get(y);
    const cells = [];
    for (let x = 0; x < t.cols; x++) {
      line.loadCell(x, cd);
      cells.push(`${hex(cd.getChars())}|${cd.getWidth()}|${line.hasContent(x) ? 1 : 0}|${attrs(cd, links)}`);
    }
    out.push(`line ${line.isWrapped ? 1 : 0} ${runs(cells)}`);
  }
  const m = t.modes;
  const dec = core.coreService.decPrivateModes;
  const cs = core._charsetService;
  const set = (g) => (cs._charsets[g] && cs._charsets[g]['q'] === '─' ? '0' : 'B');
  // With the pen each one writes with.
  out.push(`cursor ${buf.x} ${buf.y} ${attrs(core._inputHandler._curAttrData, links)}`);
  out.push(`saved ${buf.savedX} ${Math.max(buf.savedY - buf.ybase, 0)} ${attrs(buf.savedCurAttrData, links)}`);
  out.push(`region ${buf.scrollTop} ${buf.scrollBottom}`);
  out.push(
    `modes appCursor=${+m.applicationCursorKeysMode} appKeypad=${+m.applicationKeypadMode} bracketedPaste=${+m.bracketedPasteMode}` +
      ` focus=${+m.sendFocusMode} insert=${+m.insertMode} lnm=${+!!t.options.convertEol} mouse=${m.mouseTrackingMode}` +
      ` mouseEncoding=${core.coreMouseService.activeEncoding} origin=${+m.originMode} reverseWrap=${+m.reverseWraparoundMode} wrap=${+m.wraparoundMode}`,
  );
  out.push(`charsets g${cs.glevel} ${set(0)}${set(1)}`);
  out.push(`cursorStyle ${dec.cursorStyle ?? '-'} ${dec.cursorBlink === undefined ? '-' : +dec.cursorBlink}`);
  out.push(`cursorVisible ${+!core.coreService.isCursorHidden}`);
  out.push(`buffer ${t.buffer.active.type}`);
  out.push(`title ${escapeText(t.kaavaTitle)}`);
  return out.join('\n') + '\n';
}

/** Cells as `cell cell*3 cell`. */
function runs(cells) {
  const out = [];
  for (let i = 0; i < cells.length; ) {
    let n = 1;
    while (i + n < cells.length && cells[i + n] === cells[i]) n++;
    out.push(n > 1 ? `${cells[i]}*${n}` : cells[i]);
    i += n;
  }
  return out.join(' ');
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const [file, cols, rows] = process.argv.slice(2);
  const t = makeTerminal(Number(cols), Number(rows));
  await feed(t, readFileSync(file));
  process.stdout.write(canonical(t));
}
