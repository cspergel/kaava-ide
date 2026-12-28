// Small DOM pieces for Kaava Remote. Nothing here takes HTML from outside: text is always a text node
// (what a terminal prints is never markup), and the only markup is this file's own icons.
import { inline, markdown, type Inline, type Row, type Style } from './text';
import type { Kind, Mark, Tab } from './client';
import { again, columns, endWords, folderName, lineText, lines, type Command } from './shell';
import type { Step } from './talk';

type Child = Node | string | null | undefined | false;
type Attrs = Record<string, string | number | boolean | null | undefined | ((e: any) => void)>;

/** `h('button.btn.gold', { onclick }, 'Send')`: classes in the tag, `on…` as listeners. */
export function h(tag: string, attrs: Attrs | null = null, ...children: Child[]): HTMLElement {
  const [name, ...classes] = tag.split('.');
  const el = document.createElement(name || 'div');
  if (classes.length > 0) el.className = classes.join(' ');
  for (const [k, v] of Object.entries(attrs ?? {})) {
    if (typeof v === 'function') el.addEventListener(k.slice(2), v);
    else if (v === true) el.setAttribute(k, '');
    else if (v !== false && v !== null && v !== undefined) el.setAttribute(k, String(v));
  }
  el.append(...children.filter((c): c is Node | string => c !== null && c !== undefined && c !== false));
  return el;
}

/** Puts `children` in `el` in place of what it held, unless `key` says nothing changed. */
export function fill(el: HTMLElement, key: string, children: () => Child[]): boolean {
  if (el.dataset.k === key) return false;
  el.dataset.k = key;
  el.replaceChildren(...children().filter((c): c is Node | string => c !== null && c !== undefined && c !== false));
  return true;
}

const NS = 'http://www.w3.org/2000/svg';
function svg(size: number, box: number, body: string, cls = ''): SVGElement {
  const s = document.createElementNS(NS, 'svg');
  for (const [k, v] of Object.entries({ width: size, height: size, viewBox: `0 0 ${box} ${box}`, fill: 'none', stroke: 'currentColor', 'stroke-width': 2, 'stroke-linecap': 'round', 'stroke-linejoin': 'round', 'aria-hidden': 'true' })) s.setAttribute(k, String(v));
  if (cls) s.setAttribute('class', cls);
  s.innerHTML = body;
  return s;
}
const ICONS = {
  tabs: [20, '<rect x="7" y="3" width="14" height="14" rx="3"/><path d="M3 7v11a3 3 0 0 0 3 3h11"/>'],
  kaava: [24, '<path d="M2 17l7-10 6 8 7-10"/>'],
  back: [26, '<path d="M15 4l-8 8 8 8"/>'],
  plus: [22, '<path d="M12 5v14M5 12h14"/>'],
  x: [22, '<path d="M6 6l12 12M18 6L6 18"/>'],
  up: [24, '<path d="M12 19V5M5 12l7-7 7 7"/>'],
  down: [18, '<path d="M12 5v14M5 12l7 7 7-7"/>'],
  dots: [22, '<g fill="currentColor"><circle cx="5" cy="12" r="1.2"/><circle cx="12" cy="12" r="1.2"/><circle cx="19" cy="12" r="1.2"/></g>'],
  keys: [25, '<rect x="2.5" y="6" width="19" height="12.5" rx="2.5"/><path d="M6.5 10h.01M10.2 10h.01M13.8 10h.01M17.5 10h.01M8 14.5h8"/>'],
  fold: [16, '<path d="M9 5l7 7-7 7"/>'],
  gear: [24, '<path d="M4 7h9M17 7h3M4 17h3M11 17h9"/><circle cx="15" cy="7" r="2"/><circle cx="9" cy="17" r="2"/>'],
  stop: [22, '<rect x="6.5" y="6.5" width="11" height="11" rx="2.5" fill="currentColor"/>'],
  term: [22, '<rect x="3" y="4.5" width="18" height="15" rx="3"/><path d="M7 9.5l3 2.5-3 2.5M12.5 15H16"/>'],
  chat: [22, '<path d="M5 5h14a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2h-7l-4.5 3.5V17H5a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2z"/>'],
  copy: [18, '<rect x="8.5" y="8.5" width="11.5" height="11.5" rx="2.5"/><path d="M5.5 15.5A1.5 1.5 0 0 1 4 14V6a2 2 0 0 1 2-2h8a1.5 1.5 0 0 1 1.5 1.5"/>'],
  task: [22, '<rect x="3.5" y="8.5" width="12" height="12" rx="3"/><path d="M8.5 5.5a2 2 0 0 1 2-2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2"/><path d="M7 14.5l2 2 3.5-4"/>'],
  fit: [18, '<path d="M4 12h16M8 8l-4 4 4 4M16 8l4 4-4 4"/>'],
} as const;
export const icon = (k: keyof typeof ICONS): SVGElement => svg(ICONS[k][0], 24, ICONS[k][1]);

/** A state's own shape: never colour alone, and its word is always beside it. */
const MARKS: Record<Mark, string> = {
  // The PC's own shapes (kaava-native's cards_ui.rs): a diamond is a failure there, so it is here.
  need: '<circle cx="8" cy="8" r="5.8"/><circle cx="8" cy="8" r="2.5" fill="currentColor" stroke="none"/>',
  work: '<circle cx="8" cy="8" r="6"/><path d="M8 2a6 6 0 0 1 0 12z" fill="currentColor" stroke="none"/>',
  done: '<path d="M2.5 8.5l3.6 3.7L13.5 4"/>',
  fail: '<path d="M8 1.2 14.8 8 8 14.8 1.2 8z" fill="currentColor" stroke="none"/>',
  idle: '<circle cx="8" cy="8" r="5.5"/>',
};
export const mark = (m: Mark): SVGElement => svg(16, 16, MARKS[m], `g c-${m}`);
/** What a quiet tab runs, where its state would say nothing: the program's word is beside it too. */
const RUNS: Record<Kind, string> = {
  shell: '<path d="M3 4l4 4-4 4M8.5 12.2H13"/>',
  claude: '<path d="M8 2v12M2.8 5l10.4 6M13.2 5L2.8 11"/>',
  codex: '<path d="M8 1.8l5.4 3.1v6.2L8 14.2l-5.4-3.1V4.9z"/>',
};
export const tabMark = (t: Tab): SVGElement => (t.mark === 'idle' && t.alive ? svg(16, 16, RUNS[t.kind], 'g c-quiet') : mark(t.mark));

const COLORS = ['gold', 'blue', 'teal', 'green', 'violet', 'pink'];
/** The class of a project's colour on the PC, or of none. */
const tint = (c: string | null): string => (c !== null && COLORS.includes(c) ? `.p-${c}` : '');
/** A project's letter on its colour, as in the PC's sidebar. */
export const tile = (name: string, color: string | null): HTMLElement => h(`span.tile${tint(color)}`, { 'aria-hidden': 'true' }, ([...name.trim()][0] ?? '·').toUpperCase());
/** The colour alone, beside a project's name; nothing when it has none. */
export const spot = (color: string | null): HTMLElement | null => (tint(color) ? h(`span.spot${tint(color)}`, { 'aria-hidden': 'true' }) : null);

// ---- a terminal's row ----

const SIXTEEN = ['#1b1e27', '#ff6b6b', '#34e39c', '#e8c25e', '#5aaef5', '#b48cf2', '#5ee0e6', '#e6dfcf', '#8e99af', '#ff8f8f', '#6cf0b8', '#f5d98a', '#8cc8ff', '#cbaeff', '#93eef2', '#ffffff'];
const hex = (n: number): string => n.toString(16).padStart(2, '0');
export function colour(c: string | number | null): string | null {
  if (typeof c !== 'number') return c !== null && /^#[0-9a-f]{6}$/i.test(c) ? c : null;
  if (c < 16) return SIXTEEN[c] ?? null;
  if (c > 255) return null;
  if (c >= 232) return `#${hex(8 + (c - 232) * 10).repeat(3)}`;
  const step = (n: number): string => hex(n === 0 ? 0 : 55 + n * 40);
  const n = c - 16;
  return `#${step(Math.floor(n / 36))}${step(Math.floor(n / 6) % 6)}${step(n % 6)}`;
}
function dress(el: HTMLElement, [fg, bg, attrs]: Style): void {
  const has = (bit: number): boolean => (attrs & bit) !== 0;
  let f = colour(fg);
  let b = colour(bg);
  if (has(16)) [f, b] = [b ?? 'var(--term)', f ?? 'var(--ink)'];
  if (f) el.style.color = f;
  if (b) el.style.background = b;
  if (has(1)) el.style.fontWeight = '700';
  if (has(2)) el.style.opacity = '.72';
  if (has(4)) el.style.fontStyle = 'italic';
  if (has(8) || has(32)) el.style.textDecoration = `${has(8) ? 'underline' : ''} ${has(32) ? 'line-through' : ''}`.trim();
  if (has(64)) el.style.visibility = 'hidden';
}

const URL_RE = /https?:\/\/[^\s<>"'()]*[^\s<>"'().,;:!?]/g;
/** One row on the grid, `cell` px a column. Characters the font may draw wider get whole cells. */
export function rowEl(r: Row, cell: number): HTMLElement {
  const el = h('div.r');
  let at = 0;
  for (const run of r.runs) {
    if (run.col > at) el.append(' '.repeat(run.col - at));
    const span = h('span');
    dress(span, run.style);
    const plain = /^[\x20-\x7e]*$/.test(run.text);
    if (plain) {
      let from = 0;
      for (const m of run.text.matchAll(URL_RE)) {
        span.append(run.text.slice(from, m.index), h('a', { href: m[0], 'data-url': m[0] }, m[0]));
        from = m.index + m[0].length;
      }
      span.append(run.text.slice(from));
    } else {
      span.className = 'x';
      const chars = [...new Intl.Segmenter().segment(run.text)].map((s) => s.segment);
      // One width for all of them when it comes out whole, else the run as one box.
      if (run.cells === chars.length) for (const c of chars) /^[\x20-\x7e]$/.test(c) ? span.append(c) : span.append(box(c, cell));
      else if (run.cells === chars.length * 2) for (const c of chars) span.append(box(c, cell * 2));
      else span.append(box(run.text, run.cells * cell));
    }
    el.append(span);
    at = run.col + run.cells;
  }
  if (r.runs.length === 0) el.append(' ');
  return el;
}
/** What a command printed: a line is a line, whatever width the PC had. */
function printedEl(l: ReturnType<typeof lines>): HTMLElement {
  return h(
    `pre.printed${columns(l.map(lineText)) ? '.cols' : ''}`,
    { tabindex: 0 },
    ...l.map((runs) => {
      const el = h('div');
      let at = 0;
      for (const r of runs) {
        if (r.col > at) el.append(' '.repeat(r.col - at));
        const s = h('span');
        dress(s, r.style);
        let from = 0;
        for (const m of r.text.matchAll(URL_RE)) {
          s.append(r.text.slice(from, m.index), h('a', { href: m[0], 'data-url': m[0] }, m[0]));
          from = m.index + m[0].length;
        }
        s.append(r.text.slice(from));
        el.append(s);
        at = r.col + r.cells;
      }
      if (runs.length === 0) el.append(' ');
      return el;
    }),
  );
}
/** One command of a shell. `most`: the lines shown while it is folded, its last ones. */
export function commandEl(c: Command, o: { most: number; open: boolean; before: string | null; now: number; unfold: () => void; reuse: (line: string) => void; terminal: () => void }): HTMLElement {
  const end = endWords(c, o.now);
  const all = lines(c.rows, c.cols);
  // Folding two lines away would save nothing.
  const folded = !o.open && all.length > o.most + 2;
  const shown = folded ? all.slice(-o.most) : all;
  const line = again(c);
  const el = h(
    `section.cmdc.${end.state}`,
    { 'aria-label': `${c.line ?? 'A command'}${end.words ? `. ${end.words}` : ''}` },
    c.folder && c.folder !== o.before ? h('p.where', { title: c.folder }, `in ${folderName(c.folder)}`) : null,
    h('div.ch1', null, h('code', null, c.line ?? 'A command'), end.words ? h('span.cs1', null, end.words) : null),
  );
  if (c.screen) el.append(h('p.rsrc', null, c.ended === null ? 'It uses the whole screen.' : 'It used the whole screen.'), c.ended === null ? h('button.plain', { type: 'button', onclick: o.terminal }, 'Show the terminal') : '');
  if (folded) el.append(h('button.plain.unfold', { type: 'button', onclick: o.unfold }, `Show all ${all.length} lines`));
  else if (c.cut) el.append(h('p.rsrc', null, 'What came before is on the PC.'));
  if (shown.length > 0) el.append(printedEl(shown));
  const take = [all.length > 0 ? copyEl('.plain', 'Copy', () => all.map(lineText).join('\n')) : null, line && c.ended !== null ? h('button.plain', { type: 'button', 'aria-label': `Put ${line} in the box`, onclick: () => o.reuse(line) }, 'Use again') : null];
  if (c.ended !== null && take.some(Boolean)) el.append(h('div.cact', null, ...take));
  return el;
}
function box(text: string, width: number): HTMLElement {
  const b = h('span.x1', null, text);
  b.style.width = `${width.toFixed(2)}px`;
  return b;
}

// ---- text ----

function inlineEls(parts: Inline[]): Node[] {
  return parts.map((p) => (p.kind === 'code' ? h('code', null, p.text) : p.kind === 'bold' ? h('b', null, p.text) : p.kind === 'link' ? h('a', { href: p.url, 'data-url': p.url }, p.text) : document.createTextNode(p.text)));
}
/** Copies `text()` when tapped, and says so. */
export function copyEl(cls: string, words: string, text: () => string): HTMLElement {
  const label = h('span', null, words);
  const b = h(`button${cls}`, { type: 'button', 'aria-label': words || 'Copy' }, icon('copy'), words ? label : null);
  b.addEventListener('click', () => {
    const say = (w: string): void => {
      b.setAttribute('aria-label', w);
      b.classList.toggle('copied', w === 'Copied');
      if (words) label.textContent = w;
      setTimeout(() => (b.setAttribute('aria-label', words || 'Copy'), b.classList.remove('copied'), words && (label.textContent = words)), 1600);
    };
    void (navigator.clipboard?.writeText(text()) ?? Promise.reject(new Error('no clipboard'))).then(() => say('Copied'), () => say("Can't copy"));
  });
  return b;
}
export function answerEl(md: string): HTMLElement {
  const el = h('div.rans');
  for (const b of markdown(md)) {
    if (b.kind === 'pre') el.append(h(`div.code${b.text.trim().split('\n').length < 4 ? '.few' : ''}`, null, h('pre', { tabindex: 0 }, b.text), copyEl('.cp', '', () => b.text)));
    else if (b.kind === 'table') el.append(h('div.tbl', { tabindex: 0, role: 'group', 'aria-label': 'Table' }, h('table', null, h('thead', null, h('tr', null, ...b.head.map((c) => h('th', { scope: 'col' }, ...inlineEls(c))))), h('tbody', null, ...b.rows.map((r) => h('tr', null, ...r.map((c) => h('td', null, ...inlineEls(c)))))))));
    else if ('items' in b) el.append(h(b.kind, null, ...b.items.map((i) => h('li', null, ...inlineEls(i)))));
    else el.append(h(b.kind === 'heading' ? 'h3' : 'p', null, ...inlineEls(b.inline)));
  }
  return el;
}
/** Changed lines, what went and what came told apart; `@@`: another place in the file. */
export const diffEl = (path: string, lines: string[]): HTMLElement =>
  h('div.diff', { tabindex: 0, role: 'group', 'aria-label': `Changes to ${path}` }, ...lines.map((l) => (l === '@@' ? h('div.gap', null, '⋯') : h(`div${l.startsWith('+') ? '.p' : l.startsWith('-') ? '.m' : ''}`, null, h('span', null, l[0] ?? ' '), h('span', null, l.slice(1) || ' ')))));
export const linesEl = (added: number, removed: number): HTMLElement => h('span.dn', { 'aria-label': `${added} added, ${removed} removed` }, added > 0 || removed === 0 ? h('i.p', null, `+${added}`) : null, added > 0 && removed > 0 ? ' ' : null, removed > 0 ? h('i.m', null, `−${removed}`) : null);
/** What a call printed and changed, once its line is opened. `null`: the PC no longer has it. */
export function stepEl(s: Step | null | undefined, open: boolean): HTMLElement {
  if (s === undefined) return h('div.out', null, h('p.rsrc', null, 'Getting it from the PC…'));
  if (s === null) return h('div.out', null, h('p.rsrc', null, "The PC doesn't have this any more."));
  const el = h('div.out');
  for (const c of s.changes) {
    const lines = c.diff ? c.diff.split('\n') : [];
    const n = (m: string): number => lines.filter((l) => l.startsWith(m)).length;
    el.append(
      h('p.dfile', null, h('span', null, c.path), c.cut ? null : linesEl(n('+'), n('-'))),
      lines.length > 0
        ? diffEl(c.path, lines)
        : h('p.rsrc', null, 'Deleted, or nothing to show.'),
    );
    if (c.cut) el.append(h('p.rsrc', null, 'The rest is on the PC.'));
  }
  if (s.output) el.append(s.cut ? h('p.rsrc', null, 'Part of what it printed; all of it is on the PC.') : '', h('div.code', null, h('pre.printed', { tabindex: 0 }, s.output), copyEl('.cp', '', () => s.output)));
  else if (s.changes.length === 0) el.append(h('p.rsrc', null, open ? 'Nothing printed yet.' : 'It printed nothing.'));
  return el;
}
export const inlineText = (t: string): Node[] => inlineEls(inline(t));

/** A program's words around a question. Prose gets the reading face; anything set in columns keeps the grid's. */
export function wordsEl(text: string, cls = ''): HTMLElement {
  const columns = /\S {3,}\S|[─━│┌└├╭╰]/.test(text);
  if (columns) return h(`div.rtext${cls}`, null, ...hanging(text));
  // A bullet stands in a column of its own: in this face its width is not a whole number of cells.
  const lines = text.split('\n').map((l) => {
    const m = /^(\s*)([●•⎿└>$✻*-])\s+(.*)$/.exec(l);
    return m ? h('div.li', null, h('span', null, m[2]), h('span', null, m[3])) : h('div', null, l.trim() || ' ');
  });
  return h(`div.said${cls}`, null, ...lines);
}
/** What a question is about: a command, or a file's lines with what goes and comes told apart. */
export function codeEl(text: string): HTMLElement {
  const el = h('div.qcode', null, ...hanging(text));
  for (const d of el.children) {
    const m = /^\s*(?:\d+\s+)?([+-])(?=\s|\S)/.exec(d.textContent ?? '');
    if (m && /^\s*\d+\s/.test(d.textContent ?? '')) d.className = m[1] === '+' ? 'add' : 'del';
  }
  return el;
}

/** A screen's text, wrapped: each line keeps its indent and hangs under its bullet. */
export function hanging(t: string): HTMLElement[] {
  return t.split('\n').map((l) => {
    const m = /^(\s*)([●•⎿└>$✻*-]\s+)?/.exec(l)!;
    const k = (m[2] ?? '').length;
    const el = h('div', null, l.slice(m[1].length) || ' ');
    el.style.paddingLeft = `${m[1].length + k}ch`;
    el.style.textIndent = `-${k}ch`;
    return el;
  });
}
