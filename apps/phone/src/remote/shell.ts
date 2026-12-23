// A shell's commands as its cards show them (docs/design/phone-remote/DESIGN.md, "Shells as commands"),
// pure: the PC's answer in, commands and words out.
import { rowText, type Row, type Run, type Style } from './text';

export interface Command {
  n: number;
  /** Null: the PC has no name for it. */
  line: string | null;
  folder: string | null;
  at: number;
  ended: number | null;
  code: number | null;
  /** It took the whole screen. */
  screen: boolean;
  /** The rows are only its last. */
  cut: boolean;
  cols: number;
  rows: Row[];
  /** Rises each time the PC tells of it. */
  version: number;
}
export interface Shell {
  run: string;
  rev: number;
  commands: Command[];
}
/** The hook sends a line's first 200 characters: one that long may be a part. */
const LINE_MOST = 200;

const num = (v: unknown): v is number => typeof v === 'number' && Number.isFinite(v);
const str = (v: unknown): v is string => typeof v === 'string';

function command(v: unknown): Command | null {
  if (typeof v !== 'object' || v === null) return null;
  const o = v as Record<string, unknown>;
  if (!num(o.n) || !num(o.at) || !num(o.cols)) return null;
  const styles = (Array.isArray(o.styles) ? o.styles : []) as Style[];
  const rows = (Array.isArray(o.rows) ? (o.rows as Array<{ runs: Array<[number, number, number, string]>; wrapped?: boolean }>) : []).map(
    (r): Row => ({ wrapped: r.wrapped === true, runs: (r.runs ?? []).map(([col, cells, s, text]): Run => ({ col, cells, style: styles[s] ?? [null, null, 0], text })) }),
  );
  return { n: o.n, line: str(o.line) ? o.line : null, folder: str(o.folder) ? o.folder : null, at: o.at, ended: num(o.ended) ? o.ended : null, code: num(o.code) ? o.code : null, screen: o.screen === true, cut: o.cut === true, cols: o.cols, rows, version: 1 };
}

/** What the phone has, with the PC's answer in it. Another shell in the same place starts over. */
export function merge(had: Shell | null | undefined, v: unknown): Shell | null {
  if (typeof v !== 'object' || v === null) return null;
  const o = v as Record<string, unknown>;
  if (!str(o.run) || !num(o.rev) || !num(o.first)) return null;
  const by = new Map<number, Command>();
  if (had?.run === o.run) for (const c of had.commands) if (c.n >= o.first) by.set(c.n, c);
  for (const x of Array.isArray(o.commands) ? o.commands : []) {
    const c = command(x);
    if (c) by.set(c.n, { ...c, version: (by.get(c.n)?.version ?? 0) + 1 });
  }
  return { run: o.run, rev: o.rev, commands: [...by.values()].sort((a, b) => a.n - b.n) };
}

/** Rows as lines: what the terminal wrapped is one again. A run's `col` counts from its line's start. */
export function lines(rows: Row[], cols: number): Run[][] {
  const out: Run[][] = [];
  let at = 0;
  rows.forEach((r, i) => {
    const goes = i > 0 && rows[i - 1].wrapped;
    at = goes ? at + cols : 0;
    if (!goes) out.push([]);
    out[out.length - 1].push(...r.runs.map((x) => ({ ...x, col: x.col + at })));
  });
  return out;
}
export function lineText(l: Run[]): string {
  let t = '';
  let at = 0;
  for (const r of l) {
    t += ' '.repeat(Math.max(0, r.col - at)) + r.text;
    at = r.col + r.cells;
  }
  return t;
}
/** Set in columns (a listing, a table): wrapped, it could not be read, so it is moved sideways. */
export function columns(text: string[]): boolean {
  const gaps = text.filter((t) => /\S {2,}\S/.test(t.trim())).length;
  return gaps >= 2 && gaps * 2 >= text.filter((t) => t.trim()).length;
}

/** The line the cursor is on, whole when the terminal wrapped it. */
export function promptLine(s: { top: number; cursor: [number, number] | null; lines: Map<number, Row> } | null): string {
  if (!s?.cursor) return '';
  let from = s.top + s.cursor[1];
  let to = from;
  while (s.lines.get(from - 1)?.wrapped) from -= 1;
  while (s.lines.get(to)?.wrapped && s.lines.has(to + 1)) to += 1;
  let t = '';
  for (let at = from; at <= to; at += 1) t += s.lines.has(at) ? rowText(s.lines.get(at)!) : '';
  return t.trimEnd();
}

const span = (ms: number): string => {
  const s = Math.round(ms / 1000);
  return s < 60 ? `${s} s` : s < 3600 ? `${Math.floor(s / 60)} min${s % 60 ? ` ${s % 60} s` : ''}` : `${Math.floor(s / 3600)} h ${Math.floor((s % 3600) / 60)} min`;
};
/** How it went, in a word: nothing for one that ended well at once. `now` is the PC's clock, or near it. */
export function endWords(c: Command, now: number): { state: 'run' | 'fail' | 'ok'; words: string } {
  const took = (c.ended ?? now) - c.at;
  const time = took >= 2000 ? span(took) : '';
  if (c.ended === null) return { state: 'run', words: ['Running', time].filter(Boolean).join(' · ') };
  if (c.code !== null && c.code !== 0) return { state: 'fail', words: ['Failed', c.code !== 1 ? `code ${c.code}` : '', time].filter(Boolean).join(' · ') };
  return { state: 'ok', words: time };
}
/** The line can be put back in the box as it was. */
export const again = (c: Command): string | null => (c.line && c.line.length < LINE_MOST ? c.line : null);
export const folderName = (f: string): string => f.split(/[\\/]/).filter(Boolean).pop() ?? f;
