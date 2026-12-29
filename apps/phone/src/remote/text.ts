// What Kaava Remote reads out of a screen's rows (docs/design/phone-remote/DESIGN.md, 3.3 and 7.2),
// pure: a row's text, rows joined back into paragraphs, and the numbered choices of a question. It
// knows no program: a question is "numbered rows, exactly one of them marked, at the end".

/** `[fg, bg, attrs]`: null, a palette index, or "#rrggbb" (kaava-ipc's PeekStyle). */
export type Style = [string | number | null, string | number | null, number];
export interface Run {
  col: number;
  cells: number;
  style: Style;
  text: string;
}
export interface Row {
  runs: Run[];
  /** The terminal wrapped it: its text goes on in the next row. */
  wrapped: boolean;
}

export const DIM = 2;

/** A row's text, each run at its column, nothing at the end: as the PC compares it (`remote::row_text`). */
export function rowText(r: Row): string {
  let out = '';
  let at = 0;
  for (const run of r.runs) {
    if (run.col > at) out += ' '.repeat(run.col - at);
    out += run.text;
    at = run.col + run.cells;
  }
  return out.replace(/\s+$/u, '');
}

const DRAWN = /[─━═]{8,}/;
/** A dashed line around part of a question (Claude's, around a command or a file): it parts nothing. */
const DASHED = /^\s*[╌╍┄┅┈┉]{8,}\s*$/;
const BOX = /[─━│┌└├╭╰]/;
const LIST = /^\s*([-•*●⎿$]|\d+[.)])\s/;

/**
 * Rows back to paragraphs. A row the terminal wrapped is joined as it is. For text a program wrapped
 * by hand, a row is joined to the next only if the next row's first word would not have fitted, the
 * indent does not shrink, and neither row is drawn or starts a list.
 */
export function joinRows(rows: Row[], cols?: number): string {
  const text = rows.map((r) =>
    rowText(r)
      .replace(/^\s*[│┃]\s?/, '')
      .replace(/\s*[│┃]\s*$/, ''),
  );
  const w = cols ?? Math.max(0, ...text.map((t) => t.length));
  const indent = (s: string): number => s.search(/\S/);
  let out = '';
  text.forEach((l, i) => {
    const p = text[i - 1];
    if (i > 0 && rows[i - 1].wrapped) {
      out += l;
      return;
    }
    const near = p !== undefined && p.trim() !== '' && l.trim() !== '';
    const fits = near && p.length + 1 + l.trim().split(/\s/)[0].length <= w;
    const apart = LIST.test(l) || BOX.test(l) || (p !== undefined && BOX.test(p));
    if (near && !fits && !apart && indent(l) >= indent(p)) out += ` ${l.trim()}`;
    else out += (i > 0 ? '\n' : '') + l;
  });
  const lines = out.split('\n');
  const least = Math.min(99, ...lines.filter((l) => l.trim()).map(indent));
  return lines.map((l) => l.slice(least)).join('\n');
}

/**
 * The row of an agent's text box (the last one that starts with its mark), if `text` is still in it;
 * else -1. A sent text is shown above with the same mark, but the box is always under it.
 */
export function boxHolds(rows: Row[], text: string): number {
  const flat = (t: string): string => t.replace(/\[Image #\d+\]/g, '').replace(/\s+/g, ' ').trim();
  let at = rows.length - 1;
  while (at >= 0 && !/^\s*[│┃]?\s*[›❯>](\s|$)/.test(rowText(rows[at]))) at -= 1;
  if (at < 0) return -1;
  const own = flat(rowText(rows[at]).replace(/^\s*[│┃]?\s*[›❯>]/, '').replace(/[│┃]\s*$/, ''));
  const want = flat(text).slice(0, 24);
  // A few letters could be in the box's own hint: they must be all of it.
  return want !== '' && ((want.length < 8 ? own === want : own.includes(want)) || /\[Pasted (text|content)\b/i.test(own)) ? at : -1;
}

/** A choice as its button says it, without the key that takes it at the PC: "Yes, proceed (y)". */
export const choiceWords = (t: string): string => t.replace(/\s+\((?:[a-z]|esc|enter|tab)\)$/i, '');
export interface Choice {
  text: string;
  /** Dimmed words under it. */
  sub: string;
  /** Its row, in the rows given. */
  row: number;
}
/** A piece of a question: what it is about (a command, a file's lines) or words around it. */
export interface Part {
  code: boolean;
  text: string;
}
export interface Menu {
  /** The program's own words above the choices. */
  body: string;
  /** The same words, with what would be run or written set apart. */
  parts: Part[];
  choices: Choice[];
  /** Which one is marked. */
  at: number;
  /** The first row of `body`. */
  top: number;
  /** The last row with anything on it. */
  end: number;
}

const CHOICE = /^(\s*)([❯›>▸➤●]?)(\s*)(\d{1,2})[.)]\s+(\S.*?)\s*$/;
/** Whether row `b`, under a choice's row `a`, is words about it: dimmed, or another colour than its words. */
function quieter(b: Row, a: Row): boolean {
  const said = (r: Row): Run[] => r.runs.filter((x) => x.text.trim());
  const [under, own] = [said(b), said(a).at(-1)];
  return under.some((r) => (r.style[2] & DIM) !== 0) || (own !== undefined && under.length > 0 && under.every((r) => r.style[0] !== own.style[0]));
}
/** Checkbox rows (`[ ]`, `[x]`, `☐`, `☑`): several may be picked, so a tap would not answer. */
const TICK = /^(\[[ xX✓✔*]\]|[☐☑☒◻◼◯◉])\s/;

/**
 * A question's words in pieces. What stands between two dashed lines is what is asked about (Claude's
 * way); with no such lines, a paragraph that starts with `$ ` or is indented under the rest is. Only
 * the look depends on it: every word is kept either way.
 */
export function partsOf(rows: Row[], cols?: number): Part[] {
  const out: Part[] = [];
  const add = (code: boolean, some: Row[]): void => {
    const text = joinRows(some, cols).replace(/^(\s*\n)+|\s+$/g, '');
    if (text) out.push({ code, text });
  };
  const dashes = rows.flatMap((r, i) => (DASHED.test(rowText(r)) ? [i] : []));
  const boxed = dashes.length === 2;
  const paragraphs = (some: Row[]): Row[][] => {
    const all: Row[][] = [[]];
    for (const r of some) rowText(r).replace(/[│┃]/g, '').trim() && !DASHED.test(rowText(r)) ? all[all.length - 1].push(r) : all.push([]);
    return all.filter((p) => p.length > 0);
  };
  if (boxed) {
    for (const p of paragraphs(rows.slice(0, dashes[0]))) add(false, p);
    add(true, rows.slice(dashes[0] + 1, dashes[1]));
    for (const p of paragraphs(rows.slice(dashes[1] + 1))) add(false, p);
    return out;
  }
  const indent = (r: Row): number => rowText(r).replace(/[│┃]/g, ' ').search(/\S/);
  const all = paragraphs(rows);
  const least = Math.min(99, ...all.flat().map(indent));
  for (const p of all) add(/^[\s│┃]*\$ /.test(rowText(p[0])) || p.every((r) => indent(r) >= least + 2), p);
  return out;
}

/**
 * The question a screen ends with, or null unless it is certain: rows numbered 1, 2, 3… in one column
 * (2 to 9), exactly one marked, nothing but a few lines after them, no checkboxes. Null means "show
 * the text and the keys", never a guess.
 */
export function readMenu(all: Row[], cols?: number): Menu | null {
  const rows = all.map((r) => (DASHED.test(rowText(r)) ? { runs: [], wrapped: false } : r));
  const strip = (s: string): string => s.replace(/^\s*[│┃|]/, (m) => ' '.repeat(m.length)).replace(/[│┃|]\s*$/, '');
  const text = rows.map((r) => strip(rowText(r)));
  let end = text.length - 1;
  while (end >= 0 && !text[end].trim()) end -= 1;
  const hits: Array<{ i: number; n: number; mark: boolean; text: string; col: number }> = [];
  for (let i = Math.max(0, end - 40); i <= end; i += 1) {
    const m = CHOICE.exec(text[i]);
    if (m) hits.push({ i, n: Number(m[4]), mark: m[2] !== '', text: m[5], col: text[i].search(/\d/) });
  }
  let run: typeof hits | null = null;
  for (let s = hits.length - 1; s >= 0 && !run; s -= 1) {
    if (hits[s].n !== 1) continue;
    run = [hits[s]];
    for (let k = s + 1; k < hits.length && hits[k].n === run.length + 1 && hits[k].col === hits[s].col; k += 1) run.push(hits[k]);
  }
  if (!run || run.length < 2 || run.length > 9) return null;
  if (run.filter((h) => h.mark).length !== 1) return null;
  if (end - run[run.length - 1].i > 6) return null;
  if (run.some((h) => TICK.test(h.text))) return null;
  const choices = run.map((h, k) => {
    const to = k + 1 < run!.length ? run![k + 1].i : end + 1;
    let words = h.text;
    let sub = '';
    for (let i = h.i + 1; i < to; i += 1) {
      const l = text[i];
      if (!l.trim() || l.search(/\S/) <= h.col) break;
      if (quieter(rows[i], rows[h.i])) sub += (sub ? ' ' : '') + l.trim();
      else words += rows[i - 1].wrapped ? l.trim() : ` ${l.trim()}`;
    }
    return { text: words, sub, row: h.i };
  });
  // The words above: up to a drawn line, 24 rows, or a paragraph that starts further left than the one
  // next to the choices (the end of what came before).
  const from = Math.max(0, run[0].i - 24);
  let top = run[0].i - 1;
  let near: number | null = null;
  while (top >= from) {
    if (DRAWN.test(text[top])) break;
    if (!text[top].trim()) {
      top -= 1;
      continue;
    }
    let a = top;
    let left = 99;
    while (a >= from && text[a].trim() && !DRAWN.test(text[a])) {
      left = Math.min(left, text[a].search(/\S/));
      a -= 1;
    }
    if (near === null) near = left;
    else if (left < near) break;
    top = a;
  }
  const body = joinRows(rows.slice(top + 1, run[0].i), cols)
    .replace(/^\n+|\s+$/g, '')
    .replace(/\n{3,}/g, '\n\n');
  return { body, parts: partsOf(all.slice(top + 1, run[0].i), cols), choices, at: run.findIndex((h) => h.mark), top: top + 1, end };
}

const PLAIN: Record<string, string> = { '“': '"', '”': '"', '„': '"', '‘': "'", '’': "'", '—': '--', '–': '-', '…': '...' };
/** iOS's curly quotes, dashes and ellipsis back to what was typed. */
export const plain = (t: string): string => t.replace(/[“”„‘’—–…]/g, (c) => PLAIN[c]);
export const isSmart = (c: string): boolean => c in PLAIN;

// ---- An answer's Markdown ----

export type Inline = { kind: 'text' | 'code' | 'bold'; text: string } | { kind: 'link'; text: string; url: string };
export type Block =
  | { kind: 'heading' | 'p'; inline: Inline[] }
  | { kind: 'ul' | 'ol'; items: Inline[][] }
  | { kind: 'table'; head: Inline[][]; rows: Inline[][][] }
  | { kind: 'pre'; text: string };

export function inline(t: string): Inline[] {
  const out: Inline[] = [];
  const re = /`([^`]+)`|\*\*(.+?)\*\*|\[([^\]]+)\]\((https?:\/\/[^\s)]+)\)|(https?:\/\/[^\s<>()]*[^\s<>().,;:!?'"])/g;
  let at = 0;
  for (let m = re.exec(t); m; m = re.exec(t)) {
    if (m.index > at) out.push({ kind: 'text', text: t.slice(at, m.index) });
    if (m[1] !== undefined) out.push({ kind: 'code', text: m[1] });
    else if (m[2] !== undefined) out.push({ kind: 'bold', text: m[2].replace(/`/g, '') });
    else if (m[4] !== undefined) out.push({ kind: 'link', text: m[3], url: m[4] });
    else out.push({ kind: 'link', text: m[5], url: m[5] });
    at = re.lastIndex;
  }
  if (at < t.length) out.push({ kind: 'text', text: t.slice(at) });
  return out;
}

/** An answer's first words, without its Markdown: one line for a list of tabs. */
export function gist(md: string): string {
  for (const b of markdown(md.slice(0, 2000))) {
    if (b.kind === 'pre' || b.kind === 'heading' || b.kind === 'table') continue;
    const t = ('items' in b ? b.items[0] : b.inline).map((i) => i.text).join('').trim();
    if (t) return t.length > 160 ? `${t.slice(0, 159)}…` : t;
  }
  return '';
}

/** A table row's cells: a `|` in code or after a backslash is no border. */
function cells(l: string): Inline[][] {
  const out = [''];
  for (const m of l.trim().replace(/^\||(?<!\\)\|$/g, '').matchAll(/`[^`]*`|\\\||\||[^`|\\]+|./g)) {
    if (m[0] === '|') out.push('');
    else out[out.length - 1] += m[0].replace(/\\\|/g, '|');
  }
  return out.map((c) => inline(c.trim()));
}
/** An answer's blocks: headings, paragraphs, lists, tables, code. */
export function markdown(src: string): Block[] {
  const out: Block[] = [];
  const lines = src.replace(/\r\n?/g, '\n').split('\n');
  let para: string[] = [];
  const flush = (): void => {
    if (para.length > 0) out.push({ kind: 'p', inline: inline(para.join(' ')) });
    para = [];
  };
  for (let i = 0; i < lines.length; i += 1) {
    const l = lines[i];
    const fence = /^\s*(```+|~~~+)/.exec(l);
    if (fence) {
      flush();
      const code: string[] = [];
      for (i += 1; i < lines.length && !lines[i].trim().startsWith(fence[1]); i += 1) code.push(lines[i]);
      out.push({ kind: 'pre', text: code.join('\n') });
      continue;
    }
    if (/^\s*\|.*\|\s*$/.test(l)) {
      flush();
      const table: string[] = [];
      for (; i < lines.length && /^\s*\|.*\|\s*$/.test(lines[i]); i += 1) table.push(lines[i].trim());
      i -= 1;
      const ruled = table.length > 1 && /^[\s|:-]*-[\s|:-]*$/.test(table[1]);
      if (!ruled) out.push({ kind: 'pre', text: table.join('\n') });
      else {
        const head = cells(table[0]);
        out.push({ kind: 'table', head, rows: table.slice(2).map((r) => cells(r)).map((r) => head.map((_, k) => r[k] ?? [])) });
      }
      continue;
    }
    const head = /^\s{0,3}#{1,6}\s+(.*?)\s*#*\s*$/.exec(l);
    if (head) {
      flush();
      out.push({ kind: 'heading', inline: inline(head[1]) });
      continue;
    }
    const item = /^\s*(?:([-*+])|(\d+)[.)])\s+(.*)$/.exec(l);
    if (item) {
      flush();
      const kind = item[1] ? 'ul' : 'ol';
      const last = out[out.length - 1];
      if (last?.kind === kind && i > 0 && lines[i - 1].trim() !== '') last.items.push(inline(item[3]));
      else if (last?.kind === kind && kind === 'ol' && Number(item[2]) === last.items.length + 1) last.items.push(inline(item[3]));
      else out.push({ kind, items: [inline(item[3])] });
      continue;
    }
    if (!l.trim()) {
      flush();
      continue;
    }
    const last = out[out.length - 1];
    // A list item's next line, indented under it.
    if (para.length === 0 && /^\s{2,}\S/.test(l) && (last?.kind === 'ul' || last?.kind === 'ol') && lines[i - 1]?.trim()) {
      last.items[last.items.length - 1].push(...inline(` ${l.trim()}`));
      continue;
    }
    if (/^\s*([-*_])(\s*\1){2,}\s*$/.test(l)) {
      flush();
      continue;
    }
    para.push(l.trim());
  }
  flush();
  return out;
}
