// The pure parts of the UI perf harness (ui-perf.mjs, driven by scripts\ui-perf.ps1): metric
// deltas, medians, gate verdicts, DOM node counts, the load spec, the G7 click orders, the
// synthetic quiet Claude-like capture, the echo bench's output, and the summary of a set of runs.
// Tested by ui-perf-lib.test.mjs. No I/O here.

/**
 * `after - before` for each named counter of two `Performance.getMetrics` replies. A counter that
 * went backwards means the page was reloaded (or another target answered): an error, never a
 * negative delta that would hide work.
 */
export function metricDeltas(before, after, names) {
  const read = (reply, side) => {
    const m = new Map((reply?.metrics ?? []).map(({ name, value }) => [name, value]));
    return (name) => {
      if (!m.has(name)) throw new Error(`metric ${name} missing from the ${side} sample`);
      return m.get(name);
    };
  };
  const b = read(before, 'before');
  const a = read(after, 'after');
  const out = {};
  for (const name of names) {
    const d = a(name) - b(name);
    if (d < 0) throw new Error(`metric ${name} went backwards (${b(name)} -> ${a(name)}): the page was reloaded?`);
    out[name] = d;
  }
  return out;
}

/** The median; of an even count, the mean of the two middle values. Does not sort in place. */
export function median(values) {
  if (values.length === 0) throw new Error('median of no values');
  const s = [...values].sort((x, y) => x - y);
  const mid = s.length >> 1;
  return s.length % 2 === 1 ? s[mid] : (s[mid - 1] + s[mid]) / 2;
}

/**
 * A gate's verdict: PASS when `value` is at most the budget (exactly the budget passes), FAIL one
 * unit over, `n/a` with no value. The budget is a number, or `{ baseline, plus }` (baseline + an
 * allowance, as the plan's "≤ baseline + 0.5 points").
 */
export function verdict(value, budget) {
  if (typeof value !== 'number' || Number.isNaN(value)) return 'n/a';
  const limit = typeof budget === 'number' ? budget : budget.baseline + budget.plus;
  // A float sum such as 6.6 + 0.5 is 7.1000000000000005: compare to a micro-unit.
  return value <= limit + 1e-9 ? 'PASS' : 'FAIL';
}

const idOf = (node) => {
  const a = node.attributes ?? [];
  for (let i = 0; i + 1 < a.length; i += 2) if (a[i] === 'id') return a[i + 1];
  return undefined;
};

/**
 * Counts the nodes of a CDP `DOM.Node` tree (from `DOM.getDocument({ depth: -1, pierce: true })`):
 * children, shadow roots, content documents and pseudo-elements. With `excludeId`, the element of
 * that id and its whole subtree are left out (K6: the chrome is everything outside `#panes`).
 */
export function countNodes(root, excludeId) {
  let n = 0;
  const stack = [root];
  while (stack.length > 0) {
    const node = stack.pop();
    if (excludeId !== undefined && node.nodeType === 1 && idOf(node) === excludeId) continue;
    n++;
    for (const k of ['children', 'shadowRoots', 'pseudoElements']) if (node[k]) stack.push(...node[k]);
    if (node.contentDocument) stack.push(node.contentDocument);
  }
  return n;
}

const SIMPLE_KINDS = new Set(['claude-like', 'light', 'flood', 'idle', 'quiet4m']);

/**
 * The load: comma-separated `kind[:count]`, one shell session each, in order, seeds from 1.
 * Kinds: claude-like, light, flood (kaava-loadgen), idle (a shell at its prompt), fill<N>
 * (kaava-loadgen flood --frames N, then the prompt), burst<secs> (a flood for that long, then the
 * prompt), quiet4m (a 4 MiB Claude-like capture written once, then the prompt).
 */
export function parseLoadSpec(spec) {
  const jobs = [];
  let seed = 1;
  for (const part of spec.split(',').map((s) => s.trim()).filter(Boolean)) {
    const [kind, count = '1'] = part.split(':');
    if (!SIMPLE_KINDS.has(kind) && !/^fill\d+$/.test(kind) && !/^burst\d+$/.test(kind)) throw new Error(`unknown load kind ${kind}`);
    const n = Number(count);
    if (!Number.isInteger(n) || n < 1) throw new Error(`bad count ${count} for ${kind}`);
    for (let i = 0; i < n; i++) jobs.push({ kind, seed: seed++ });
  }
  return jobs;
}

/** The G7 load, by tab index: 0-7 claude-like, 8 the flood, 9 a 10 000-line history, 10 the quiet 4 MiB tab. */
export const G7_LOAD = 'claude-like:8,flood,fill10000,quiet4m';

const W = { wait: 2000 };
/**
 * The two click orders of the headless VT plan's Task 12 (A, B): each case's first show, the flood
 * shown again twice, then tab 1 for 10 s, and each tab again (the quiet ones as a catch-up).
 * A step with `case` is measured (its `kaava:switch` read after the wait that follows it).
 */
export const G7_ORDERS = {
  A: [
    { click: 9, case: 'history-first' }, W, { click: 10, case: 'quiet4m-first' }, W, { click: 8, case: 'flood-first' }, W,
    { click: 0 }, W, { click: 8, case: 'flood-later' }, W, { click: 0 }, W, { click: 8, case: 'flood-later' }, W,
    { click: 0 }, { wait: 10_000 }, { click: 9, case: 'catch-up-10s' }, W, { click: 10, case: 'catch-up-10s' }, W, { click: 8, case: 'flood-later' }, W,
  ],
  B: [
    { click: 8, case: 'flood-first' }, W, { click: 10, case: 'quiet4m-first' }, W, { click: 9, case: 'history-first' }, W,
    { click: 0 }, W, { click: 8, case: 'flood-later' }, W, { click: 0 }, W, { click: 8, case: 'flood-later' }, W,
    { click: 0 }, { wait: 10_000 }, { click: 9, case: 'catch-up-10s' }, W, { click: 10, case: 'catch-up-10s' }, W, { click: 8, case: 'flood-later' }, W,
  ],
};

/** The cases an order measures, in order. */
export const g7Cases = (order) => order.filter((s) => s.case).map((s) => s.case);

/** A small deterministic generator (an LCG), so a seed always gives the same capture. */
function rng(seed) {
  let x = (seed * 2654435761) >>> 0 || 1;
  return () => {
    x = (Math.imul(x, 1664525) + 1013904223) >>> 0;
    return x / 2 ** 32;
  };
}

const WORDS = ['the', 'session', 'reads', 'src/main.ts', 'and', 'updates', 'tests', 'for', 'each', 'tab', 'build', 'passes', 'fix', 'render', 'pane', 'snapshot', 'resize', 'focus', 'output', 'queue'];

/**
 * A synthetic Claude Code-like capture of exactly `bytes` UTF-8 bytes: coloured message lines,
 * boxes drawn with box-drawing characters, and spinner lines redrawn in place (cursor up, erase
 * line). It stands in for a real capture, which could hold private text and is not committed.
 * The end is padded with ASCII, so no character is ever cut.
 */
export function claudeLikeText(bytes, seed) {
  const r = rng(seed);
  const pick = (xs) => xs[Math.floor(r() * xs.length)];
  const words = (n) => Array.from({ length: n }, () => pick(WORDS)).join(' ');
  const parts = [];
  let size = 0;
  const push = (s) => {
    const b = Buffer.byteLength(s, 'utf8');
    if (size + b > bytes) return false;
    parts.push(s);
    size += b;
    return true;
  };
  for (let i = 0; ; i++) {
    const k = r();
    let piece;
    if (k < 0.5) piece = `\x1b[38;5;${16 + Math.floor(r() * 216)}m⏺\x1b[0m ${words(4 + Math.floor(r() * 10))}\r\n`;
    else if (k < 0.8) piece = `\x1b[1A\x1b[2K\x1b[38;5;174m✻ Thinking… (${i % 600}s · esc to interrupt)\x1b[0m\r\n`;
    else {
      const w = 30 + Math.floor(r() * 60);
      const body = words(3 + Math.floor(r() * 6)).slice(0, w - 4).padEnd(w - 4);
      piece = `\x1b[2m╭${'─'.repeat(w - 2)}╮\r\n│ ${body} │\r\n╰${'─'.repeat(w - 2)}╯\x1b[0m\r\n`;
    }
    if (!push(piece)) break;
  }
  parts.push('.'.repeat(bytes - size));
  return parts.join('');
}

/** The echo bench's scenario blocks: `[name] …` then `  echo n=… p50 x ms p95 x ms p99 x ms max x ms`. */
export function parseEcho(text) {
  const out = [];
  let name = null;
  for (const line of text.split(/\r?\n/)) {
    const h = /^\[([^\]]+)\]/.exec(line);
    if (h) {
      name = h[1];
      continue;
    }
    const e = /^\s*echo\s+n=(\d+)\s+p50 ([\d.]+) ms\s+p95 ([\d.]+) ms\s+p99 ([\d.]+) ms\s+max ([\d.]+) ms/.exec(line);
    if (e && name) out.push({ name, n: Number(e[1]), p50: Number(e[2]), p95: Number(e[3]), p99: Number(e[4]), max: Number(e[5]) });
  }
  return out;
}

/**
 * Runs (`{ bin, round, measures: { name: number | number[] } }`) to, per bin and measure, the
 * median, range and count of every value (a measure with several values per run, such as two
 * flood-later shows, contributes each).
 */
export function summarize(runs) {
  const vals = {};
  for (const run of runs) {
    const byBin = (vals[run.bin] ??= {});
    for (const [name, v] of Object.entries(run.measures)) {
      const xs = (byBin[name] ??= []);
      for (const x of Array.isArray(v) ? v : [v]) if (typeof x === 'number' && !Number.isNaN(x)) xs.push(x);
    }
  }
  const out = {};
  for (const [bin, measures] of Object.entries(vals)) {
    out[bin] = {};
    for (const [name, xs] of Object.entries(measures)) {
      if (xs.length === 0) continue;
      out[bin][name] = { median: median(xs), min: Math.min(...xs), max: Math.max(...xs), n: xs.length };
    }
  }
  return out;
}
