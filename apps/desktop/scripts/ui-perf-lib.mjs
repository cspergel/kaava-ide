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

const SIMPLE_KINDS = new Set(['claude-like', 'claude-signals', 'light', 'flood', 'idle', 'quiet4m', 'claude-session']);

/**
 * The load: comma-separated `kind[:count]`, one shell session each, in order, seeds from 1.
 * Kinds: claude-like, claude-signals (claude-like with Claude Code's title and cursor signals),
 * light, flood (kaava-loadgen), idle (a shell at its prompt), claude-session (a Claude session: whatever
 * the supervisor runs as Claude, a replayer under KAAVA_CLAUDE_PATH for screenshots), fill<N>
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

/**
 * K4 (project switch): 8 sessions in 4 folders (the load's sessions go to the folders in turn):
 * alpha and beta each a flood first (so it is the tab a click on the project shows) and a
 * claude-like session; gamma and delta two claude-like sessions each.
 */
export const K4_LOAD = { spec: 'flood,flood,claude-like:6', folders: ['alpha', 'beta', 'gamma', 'delta'] };
const K4_FLOODS = new Set(['alpha', 'beta']);

/** A project switch's case, by what the shown tab of each side does: floodToFlood, floodToClaude, claudeToFlood. */
export function k4Case(from, to) {
  if (from === to) throw new Error(`no switch: ${from} to itself`);
  const kind = (p) => (K4_FLOODS.has(p) ? 'flood' : 'claude');
  const [a, b] = [kind(from), kind(to)];
  return `${a}To${b[0].toUpperCase()}${b.slice(1)}`;
}

/** The project rows clicked in turn, from alpha (the first tab's project, current at start). */
export const K4_ORDER = ['beta', 'alpha', 'gamma', 'beta', 'delta', 'alpha', 'beta', 'alpha', 'delta', 'beta', 'gamma', 'alpha', 'beta', 'alpha'].map((to, i, all) => ({
  to,
  case: k4Case(i === 0 ? 'alpha' : all[i - 1], to),
}));

/** K5 (status storm): the 10 folders of its 20 sessions (two each, in turn). */
export const K5_FOLDERS = ['p01', 'p02', 'p03', 'p04', 'p05', 'p06', 'p07', 'p08', 'p09', 'p10'];

/** Folder names as paths under `root` (Windows separators), or as they are without one. */
export const loadFolders = (names, root = '') => names.map((n) => (root ? `${root}\\${n}` : n));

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

/**
 * A file's text, as a Buffer or string: UTF-16LE when it starts with its byte-order mark (Windows
 * PowerShell's `*>` writes the echo bench's output so), else UTF-8 (its BOM dropped).
 */
export function textOf(data) {
  if (typeof data === 'string') return data.replace(/^\uFEFF/, '');
  if (data.length >= 2 && data[0] === 0xff && data[1] === 0xfe) return data.subarray(2).toString('utf16le');
  return data.toString('utf8').replace(/^\uFEFF/, '');
}

/** The echo bench's scenario blocks: `[name] …` then `  echo n=… p50 x ms p95 x ms p99 x ms max x ms`. */
export function parseEcho(text) {
  text = textOf(text);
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
 * The cases on the Spy's load (8 Claude stand-ins, kaava-loadgen claude-transcripts, and the flood),
 * and the gate each one's measures are named for: the Spy's A1 (each stand-in on files of its own),
 * the radar's X1 (`collide`: the edits real, in 2 shared worktrees, stand-ins sharing a pool) and
 * its comparison X1e (`edits`: the same edits, none shared), the forecaster's U1 (`usage`) and the
 * review's V1 (`review`: a turn ending every 60 s; `reviewcard`, V1c: the same with one card open
 * and live), and the controller's C14 (spy's load in two project folders: `spyrun` with a playbook
 * run active in the project not shown, so its strip is hidden; `spyrunstrip`, C14s, the run in the
 * shown project, its strip shown; `spyrunoff`, C14o, no run: their comparison).
 */
export const SPY_CASES = { spy: 'A1', collide: 'X1', edits: 'X1e', usage: 'U1', review: 'V1', reviewcard: 'V1c', spyrun: 'C14', spyrunstrip: 'C14s', spyrunoff: 'C14o' };

/** What C14's cases need on screen: the run strip shown (`true`), hidden (`false`), or no run (`null`). */
export const RUN_STRIP = { spyrun: false, spyrunstrip: true, spyrunoff: null, runidle: true };

/**
 * The latency probes (radarlag: the radar's X3; usagelag: the forecaster's U7): the harness writes
 * a line into a stand-in's transcript at `t0` (wall clock, ms) and the page notes, a frame after
 * each change it watches, the wall clock and the watched value (`{ t, v }`, in order). The latency
 * is from `t0` to the first event at or after it whose value passes `ok`; `null` if none came.
 */
export function latencyFrom(events, t0, ok) {
  const e = events.find((x) => x.t >= t0 && ok(x.v));
  return e ? e.t - t0 : null;
}

/**
 * A Claude Code record the probes append to a stand-in's lead transcript: an Edit call of `file`
 * (`kind: 'edit'`), its result (`'result'`), or an assistant line with usage (`'usage'`, `tokens`
 * output tokens). `conv` and `cwd` are the transcript's own (its first line's `sessionId` and
 * `cwd`); `tag` makes the ids unique.
 */
export function probeRecord(kind, { conv, cwd, file = '', tag, tokens = 0, text = '', at = new Date().toISOString() }) {
  const base = { parentUuid: null, isSidechain: false, userType: 'external', entrypoint: 'cli', cwd, sessionId: conv, version: 'probe', timestamp: at, uuid: `00000000-0000-4000-8000-${String(tag).padStart(12, '0').slice(-12)}` };
  const tid = `toolu_probe_${tag}`;
  if (kind === 'edit') return JSON.stringify({ ...base, type: 'assistant', message: { role: 'assistant', content: [{ type: 'tool_use', id: tid, name: 'Edit', input: { file_path: file, old_string: 'a', new_string: 'b' } }], stop_reason: 'tool_use' } });
  if (kind === 'result') return JSON.stringify({ ...base, type: 'user', message: { role: 'user', content: [{ type: 'tool_result', tool_use_id: tid, is_error: false, content: 'probe' }] } });
  if (kind === 'usage')
    return JSON.stringify({ ...base, type: 'assistant', requestId: `req_probe_${tag}`, message: { id: `msg_probe_${tag}`, model: 'claude-opus-5-5', role: 'assistant', content: [{ type: 'text', text: 'probe' }], stop_reason: 'end_turn', usage: { input_tokens: 10, output_tokens: tokens, cache_creation_input_tokens: 0, cache_read_input_tokens: 0 } } });
  // CS9: the lead's reply, a `kaava-questions` block (cosQuestionsText) in its text.
  if (kind === 'questions') return JSON.stringify({ ...base, type: 'assistant', message: { role: 'assistant', content: [{ type: 'text', text }], stop_reason: 'end_turn' } });
  throw new Error(`no probe record ${kind}`);
}

/**
 * The probes' pair: two stand-ins' lead transcripts (`<uuid>.jsonl`, not a subagent's or the
 * plugin noise's `agent-*.jsonl`) in one project folder (one worktree). `folders` is
 * `[{ name, files: [names] }]`; the first folder with two, its first two in name order; or null.
 */
export function probePair(folders) {
  const lead = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\.jsonl$/;
  for (const f of [...folders].sort((a, b) => a.name.localeCompare(b.name))) {
    const leads = f.files.filter((n) => lead.test(n)).sort();
    if (leads.length >= 2) return { folder: f.name, a: leads[0], b: leads[1] };
  }
  return null;
}

/**
 * CS9's lead: the one stand-in's lead transcript (`<uuid>.jsonl`, as probePair) in the projects
 * folders listed (`[{ name, files }]`): the first folder with one, its first in name order; or null.
 */
export function probeLead(folders) {
  const lead = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\.jsonl$/;
  for (const f of [...folders].sort((a, b) => a.name.localeCompare(b.name))) {
    const leads = f.files.filter((n) => lead.test(n)).sort();
    if (leads.length >= 1) return { folder: f.name, a: leads[0] };
  }
  return null;
}

/**
 * The buildmap case's plan (the controller plan's C6: "4 phases, 40 tasks"): `docs/BUILD-PLAN.json`
 * in the Build Map's schema, tasks `<phase>.<n>`, the first phase's done, the second's first one
 * working, the rest not started; `flip` (a probe's number) turns task 1.1 not started on odd
 * flips, so each save changes one card's state.
 */
export function buildPlanJson({ phases = 4, perPhase = 10, flip = 0 } = {}) {
  const tasks = [];
  for (let p = 1; p <= phases; p++)
    for (let n = 1; n <= perPhase; n++) {
      let state = p === 1 ? 'done' : p === 2 && n === 1 ? 'working' : 'not_started';
      if (p === 1 && n === 1 && flip % 2 === 1) state = 'not_started';
      tasks.push({ id: `${p}.${n}`, phase: String(p), name: `Made-up task ${p}.${n}`, does: 'made up', state, ...(n > 1 ? { after: [`${p}.${n - 1}`] } : {}) });
    }
  return JSON.stringify({ schema: 'kaava.build-plan/1', phases: Array.from({ length: phases }, (_, i) => ({ id: String(i + 1), name: `Phase ${i + 1}` })), tasks }, null, 2);
}

/** Nearest-rank p95 of `values` (numbers; nulls, probes that never showed, count as Infinity). */
export function p95(values) {
  if (values.length === 0) throw new Error('p95 of no values');
  const v = values.map((x) => (x === null ? Infinity : x)).sort((a, b) => a - b);
  return v[Math.max(1, Math.ceil(0.95 * v.length)) - 1];
}

/**
 * Gate A8 (the Spy plan: Peek ≤ 4 frames a second, a frame built under the session lock in ≤ 0.5
 * ms) from the echo bench's `--peek` run: its `  peek     N peeks: F frames/s each (…)` line (the
 * frames the client received during the flood's window), and the scratch supervisor's stderr, where
 * with `KAAVA_PEEK_STATS=1` it says, when the last peek closes, `peek: N frames; a frame under the
 * session lock p50 X us, p99 Y us, max Z us (the last K)`, and the same for `its grid copied` (the
 * copy alone, without the engine's settle). The last of each; `null` for one missing.
 */
export function parsePeek(benchText, supervisorLog = '') {
  benchText = textOf(benchText);
  supervisorLog = textOf(supervisorLog);
  let client = null;
  for (const m of benchText.matchAll(/^\s*peek\s+(\d+) peeks: ([\d.]+) frames\/s each \((\d+) frames in ([\d.]+) s\)/gm)) client = { peeks: Number(m[1]), framesPerSecondEach: Number(m[2]), frames: Number(m[3]), seconds: Number(m[4]) };
  const last = (what) => {
    let r = null;
    for (const m of supervisorLog.matchAll(new RegExp(`^peek: (\\d+) frames; ${what} p50 ([\\d.]+) us, p99 ([\\d.]+) us, max ([\\d.]+) us \\(the last (\\d+)\\)`, 'gm')))
      r = { frames: Number(m[1]), p50Ms: Number(m[2]) / 1000, p99Ms: Number(m[3]) / 1000, maxMs: Number(m[4]) / 1000, kept: Number(m[5]) };
    return r;
  };
  // The whole hold of the lock (the engine settled with the output it had not parsed yet, then its
  // grid copied), and the copy alone.
  return { client, lock: last('a frame under the session lock'), copy: last('its grid copied') };
}

/**
 * Runs (`{ bin, round, measures: { name: number | number[] } }`) to, per bin and measure, the
 * median, range and count of every value (a measure with several values per run, such as two
 * flood-later shows, contributes each).
 */
export function summarize(runs) {
  const vals = {};
  for (const run of runs) {
    // A run the foreground guard did not pass (the user was active, or the window held the
    // foreground too long) is recorded, never counted. Older runs have no guard.
    if (run.guard && run.guard.verdict !== 'ok') continue;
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

// ---------------------------------------------------------------------------------------------
// The foreground guard. While a run is live, ui-perf.ps1 polls (every -GuardMs, 50 ms by default)
// which window is the foreground window and when the user last gave input (GetLastInputInfo), hands
// the foreground straight back whenever the measured window has it, and logs one line per poll:
// `t_ms <TAB> phase <TAB> front (0|1) <TAB> lastInputTick`. Phases: launch (until the window is
// off screen), settle, wait (for the user to be idle), drive (the driver measuring), stop.

const PHASES = new Set(['launch', 'settle', 'wait', 'drive', 'stop']);

/** The guard log's samples, `{ t, phase, front, tick }`; a malformed line is an error. */
export function parseGuardLog(text) {
  const out = [];
  text.split(/\r?\n/).forEach((line, i) => {
    if (line.trim() === '') return;
    const f = line.split('\t');
    const t = Number(f[0]);
    const tick = Number(f[3]);
    if ((f.length !== 4 && f.length !== 5) || f[0] === '' || !Number.isFinite(t) || !PHASES.has(f[1]) || (f[2] !== '0' && f[2] !== '1') || f[3] === '' || !Number.isInteger(tick) || (f.length === 5 && f[4] !== '0' && f[4] !== '1'))
      throw new Error(`guard log line ${i + 1} is malformed: ${JSON.stringify(line)}`);
    // The fifth field: a window of the run on a monitor (logs from before it have four fields).
    out.push({ t, phase: f[1], front: f[2] === '1', tick, ...(f.length === 5 ? { shown: f[4] === '1' } : {}) });
  });
  return out;
}

/**
 * One run's guard: how long the measured window held the foreground, whether the user gave input
 * while the driver measured, and the verdict.
 * - Each incident (consecutive samples with the window in front) is counted from the last sample
 *   before it to the first sample after it: the window may have taken the foreground just after
 *   the earlier poll and given it back just before the later one, so this is an upper bound.
 * - An input is a change of the last-input tick from one sample to the next, counted when the
 *   later sample is in the drive phase.
 * - Verdicts: `fail-foreground` (held it for more than `maxFrontMs` in total), else
 *   `skip-user-active` (it waited for the user and never reached the driver), else
 *   `retry-user-active` (input while the driver measured), else `ok`.
 */
export function guardRun(samples, { maxFrontMs = 200 } = {}) {
  if (samples.length === 0) throw new Error('an empty guard log: the run was not watched');
  // Each stretch of samples where `key` holds, from the sample before it to the sample after it.
  const stretches = (key) => {
    const out = [];
    for (let i = 0; i < samples.length; i++) {
      if (!samples[i][key]) continue;
      let j = i;
      while (j + 1 < samples.length && samples[j + 1][key]) j++;
      const from = i > 0 ? samples[i - 1].t : samples[i].t;
      const to = j + 1 < samples.length ? samples[j + 1].t : samples[j].t;
      out.push({ at: samples[i].t, ms: +(to - from).toFixed(1), phase: samples[i].phase });
      i = j;
    }
    return out;
  };
  const incidents = stretches('front');
  const frontMs = +incidents.reduce((a, x) => a + x.ms, 0).toFixed(1);
  // Recorded, not a verdict: when a window of the run was on a monitor, where the user could see or click it.
  const shown = stretches('shown');
  const shownMs = +shown.reduce((a, x) => a + x.ms, 0).toFixed(1);
  let inputs = 0;
  for (let i = 1; i < samples.length; i++) if (samples[i].phase === 'drive' && samples[i].tick !== samples[i - 1].tick) inputs++;
  const drove = samples.some((s) => s.phase === 'drive');
  const waited = samples.some((s) => s.phase === 'wait');
  const verdict = frontMs > maxFrontMs ? 'fail-foreground' : !drove && waited ? 'skip-user-active' : inputs > 0 ? 'retry-user-active' : 'ok';
  return { frontMs, incidents, inputs, verdict, maxFrontMs, shownMs, shown };
}

/**
 * The processes listening on the CDP port, as `<pid> <parent pid>` lines (ui-perf.mjs reads them
 * with Get-NetTCPConnection and Win32_Process); blank lines ignored, anything else an error.
 */
export function parsePortOwners(text) {
  return text
    .split(/\r?\n/)
    .filter((l) => l.trim() !== '')
    .map((l, i) => {
      const m = /^\s*(\d+)\s+(\d+)\s*$/.exec(l);
      if (!m) throw new Error(`port owner line ${i + 1} is malformed: ${JSON.stringify(l)}`);
      return { pid: Number(m[1]), parent: Number(m[2]) };
    });
}

/**
 * Whether the CDP port belongs to the desktop this run started: something listens on it, and
 * every listener is that desktop's WebView2 browser process (its child) or the desktop itself.
 * Another Kaava (the user's own, or their test copy) with the same port is never driven.
 */
export function cdpOwnedBy(owners, desktopPid) {
  return owners.length > 0 && owners.every((o) => o.parent === desktopPid || o.pid === desktopPid);
}

/**
 * What the harness does with a run after its guard: `count` it, `retry` it (the user was active;
 * `attempt` is 1 for the first try, so a run gets `retries` more tries), `skip` it once the
 * retries are spent, or `fail` it (it held the foreground too long: never retried).
 */
export function guardNext(verdict, attempt, retries) {
  if (verdict === 'ok') return 'count';
  if (verdict === 'fail-foreground') return 'fail';
  if (verdict === 'retry-user-active' || verdict === 'skip-user-active') return attempt <= retries ? 'retry' : 'skip';
  throw new Error(`unknown guard verdict ${verdict}`);
}

// ---------------------------------------------------------------------------------------------
// Phase 1's cases (docs/plans/2026-11-25-phase1-persistence-recovery.md, Task 0).

/**
 * The `startup` case: from the launch (`launchedAt`, the wall clock in Unix ms when ui-perf.ps1
 * started the desktop process) to the page's `kaava:first-output` mark (the first output a shown
 * tab drew), in ms. The mark's wall clock is the page's `performance.timeOrigin` plus its
 * `startTime`: the page's own clock starts at its navigation, after the window was made, so the
 * launch is the reference, never the page. A mark before the launch is an error (clocks mixed up).
 */
export function startupMs({ launchedAt, timeOrigin, markStartTime }) {
  for (const [k, v] of Object.entries({ launchedAt, timeOrigin, markStartTime })) {
    if (typeof v !== 'number' || !Number.isFinite(v)) throw new Error(`startup: ${k} is missing`);
  }
  const ms = timeOrigin + markStartTime - launchedAt;
  if (ms < 0) throw new Error(`startup: the mark (${timeOrigin + markStartTime}) is before the launch (${launchedAt})`);
  return +ms.toFixed(1);
}

/**
 * E4's two parts: from the launch to the page's start (the process, the window, WebView2: `preMs`)
 * and from there to the mark (the page, the supervisor's answers, the first output drawn: `pageMs`).
 * Checked as startupMs checks them.
 */
export function startupParts(o) {
  startupMs(o);
  return { preMs: +(o.timeOrigin - o.launchedAt).toFixed(1), pageMs: +o.markStartTime.toFixed(1) };
}

/**
 * E4's third part: how long the supervisor took to open its state (open, migrate, unwrap the keys),
 * from its log's open line (`state.db open: …, in N ms`); null when the log has no such line.
 */
export function supervisorOpenMs(log) {
  const m = /^state\.db open: [^\n]*, in ([0-9.]+) ms$/m.exec(log);
  return m ? Number(m[1]) : null;
}

/**
 * The `idlewake` case: the supervisor's context switches a second, from samples of Windows' own
 * per-thread counters (`\Thread(kaava-supervisor/N)\Context Switches/sec` read raw, a count, and
 * `ID Thread`), as `[{ t: seconds, threads: { [threadId]: rawCount }, names?: { [threadId]: name } }]`
 * in time order. Each thread's switches between two samples it is in are counted; a thread that
 * starts or ends between samples is counted while it is seen. A thread whose count goes backwards
 * (the counter was reset, or an id reused) is an error, never a negative rate.
 *
 * `byThread` is the same count per thread name (the name the supervisor gave it, from
 * `GetThreadDescription`, or what ui-perf.ps1 says of an unnamed one, `?<module>`): the threads of
 * one name summed (`threads`: how many ids had it), most switches first. A thread no sample names
 * is `tid <id>`; a thread's name is the one its latest sample gave.
 */
export function switchRate(samples) {
  if (!Array.isArray(samples) || samples.length < 2) throw new Error('idlewake: at least two samples are needed');
  let switches = 0;
  const perTid = new Map();
  const nameOf = new Map();
  for (const s of samples) for (const [tid, name] of Object.entries(s.names ?? {})) if (name) nameOf.set(tid, name);
  for (let i = 1; i < samples.length; i++) {
    const [a, b] = [samples[i - 1], samples[i]];
    if (!(b.t > a.t)) throw new Error(`idlewake: sample ${i} is not after the one before it`);
    for (const [tid, n] of Object.entries(b.threads)) {
      const before = a.threads[tid];
      if (before === undefined) continue; // a thread new since the last sample
      if (n < before) throw new Error(`idlewake: thread ${tid}'s count went backwards (${before} -> ${n}) between samples ${i - 1} and ${i}: reset, not a negative rate`);
      switches += n - before;
      perTid.set(tid, (perTid.get(tid) ?? 0) + n - before);
    }
  }
  const secs = samples[samples.length - 1].t - samples[0].t;
  const groups = new Map();
  for (const [tid, n] of perTid) {
    const name = nameOf.get(tid) ?? `tid ${tid}`;
    const g = groups.get(name) ?? { name, threads: 0, switches: 0 };
    g.threads += 1;
    g.switches += n;
    groups.set(name, g);
  }
  const byThread = [...groups.values()]
    .map((g) => ({ ...g, perSecond: +(g.switches / secs).toFixed(3) }))
    .sort((x, y) => y.switches - x.switches || x.name.localeCompare(y.name, 'en'));
  return { perSecond: +(switches / secs).toFixed(3), switches, seconds: secs, byThread };
}

/**
 * The `idlewake` run's measures: the total a second (E2's gate), and each thread name's own rate
 * (`E2.thread.<name>`), so the summary gives every thread's median over the rounds.
 */
export function switchMeasures(rate, gate = 'E2') {
  const measures = { [`${gate}.supervisorSwitchesPerSec`]: rate.perSecond };
  for (const g of rate.byThread ?? []) measures[`${gate}.thread.${g.name}`] = g.perSecond;
  return measures;
}

/**
 * Before the driver starts: `go` once the user has been idle for `needMs`, `wait` before that, and
 * `skip` once `maxWaitMs` has been spent waiting. ui-perf.ps1 applies the same rule each poll.
 */
export function idleGate(idleMs, waitedMs, { needMs, maxWaitMs }) {
  if (idleMs >= needMs) return 'go';
  return waitedMs >= maxWaitMs ? 'skip' : 'wait';
}

// ---- Project binders (docs/plans/2026-11-27-project-binders.md, Task 0: gate W1's load) ----

/**
 * W1's `binders` load: the signals load (8 Claude stand-ins, then the flood) spread over 6
 * binders, two of them of 3 roots, one root a repository with 4 linked worktrees (made by
 * scripts/repo-safety/binders_load.py with the harness's sandboxed git: one Claude-made, one
 * locked, one detached, one deleted by hand). `cwds`: each session's folder, in the spec's order
 * (relative to the fixture's root); `binders`: each binder's name and roots, the primary first;
 * `order`: the binders shown in turn, one every `switchMs`, from Shop (the first tab's).
 */
export const W1_LOAD = {
  spec: 'claude-session:8,flood',
  binders: [
    { name: 'Shop', roots: ['shop\\api', 'shop\\web', 'shop\\infra'] },
    { name: 'Mono', roots: ['mono\\core', 'mono\\ui', 'mono\\docs'] },
    { name: 'Notes', roots: ['notes'] },
    { name: 'Lab', roots: ['lab'] },
    { name: 'Site', roots: ['site'] },
    { name: 'Tools', roots: ['tools'] },
  ],
  cwds: ['shop\\api', 'shop\\api\\.claude\\worktrees\\kaava-w1', 'shop\\web', 'mono\\core', 'mono\\ui', 'notes', 'lab', 'site', 'tools'],
  worktrees: { repo: 'shop\\api', claude: ['kaava-w1'], linked: ['wt\\api-fix', 'wt\\api-old', 'wt\\api-gone'] },
  order: ['Mono', 'Notes', 'Lab', 'Site', 'Tools', 'Shop'],
  switchMs: 10_000,
};

/**
 * The rows to click for binder `name`, in the order to look for them: the binder's own row (a build
 * with binders), else its primary folder's (a build before them, which shows one row per folder).
 */
export function w1RowNames(name) {
  const b = W1_LOAD.binders.find((x) => x.name === name);
  if (!b) throw new Error(`no binder ${name} in W1's load`);
  const primary = b.roots[0].split('\\').pop();
  return primary === name ? [name] : [name, primary];
}

/** The binders shown over a sample of `seconds`, one every W1_LOAD.switchMs (the first after one wait). */
export function w1Switches(seconds) {
  const n = Math.floor((seconds * 1000) / W1_LOAD.switchMs);
  return Array.from({ length: Math.max(0, n) }, (_, i) => W1_LOAD.order[i % W1_LOAD.order.length]);
}

/** W1's `save_binder` messages, its roots under `root` (the fixture's). */
export function w1SaveBinders(root) {
  return W1_LOAD.binders.map((b) => ({ type: 'save_binder', name: b.name, roots: loadFolders(b.roots, root) }));
}

// ---- The cases added for the 2026-11-28 round's unmeasured gates ----

/**
 * The playbook run stand-in (the controller plan's C13 and C14): a playbook of two steps to the
 * project's lead, the first ready at once (`when: now`) and the second waiting on the first's turn
 * (`finished:first`). The harness starts it (`run_check`, then `run_start`) and never sends a step,
 * so the run waits at step 1 for the user's Send for as long as the case runs, and nothing is typed.
 */
export const RUN_PLAYBOOK = JSON.stringify({
  schema: 'kaava.playbook/1',
  name: 'Harness run',
  steps: [
    { id: 'first', to: 'lead', mode: 'plan', effort: 'low', when: 'now', text: 'Made-up first step for {goal}.' },
    { id: 'second', to: 'step:first', mode: 'delegate', effort: 'low', when: 'finished:first', text: 'Made-up second step.' },
  ],
});

/** The preview of the run stand-in in project folder `project` (answered by `run_plan`). */
export function runCheckMsg(project) {
  return { type: 'run_check', project, playbook: RUN_PLAYBOOK, goal: 'the harness' };
}

/**
 * Git processes the scratch supervisor started from `from` to `to` (Unix ms, `to` not included):
 * its stderr's `git spawn <ms> <call>` lines (`KAAVA_GIT_STATS=1`, crates/kaava-supervisor
 * git.rs `spawn_line`). `{ n, calls }`: the count, and the calls by name.
 */
export function gitSpawnsBetween(log, from, to) {
  const calls = {};
  let n = 0;
  for (const m of textOf(log).matchAll(/^git spawn (\d+) (\w+)\s*$/gm)) {
    const at = Number(m[1]);
    if (at < from || at >= to) continue;
    n++;
    calls[m[2]] = (calls[m[2]] ?? 0) + 1;
  }
  return { n, calls };
}

/**
 * U7's status-line half: what Claude Code gives a status-line command on stdin (the fields
 * kaava-statusline keeps; made-up values), for session `session` with the 5-hour window at `pct`
 * percent, resetting at `resetsAt` (Unix seconds), and the 7-day window at half that.
 */
export function statuslineInput({ session, pct, resetsAt }) {
  return JSON.stringify({
    session_id: session,
    model: { id: 'claude-opus-5-5', display_name: 'Opus' },
    rate_limits: { five_hour: { used_percentage: pct, resets_at: resetsAt }, seven_day: { used_percentage: pct / 2, resets_at: resetsAt + 6 * 86400 } },
    context_window: { used_percentage: 12, context_window_size: 200000 },
    cost: { total_cost_usd: 0.5 },
  });
}

/** C17's 50 plan versions (plan_load.py commits them in this order): version k flips task 1.1 k times. */
export function planVersions(n = 50) {
  return Array.from({ length: n }, (_, k) => buildPlanJson({ flip: k }));
}

/**
 * The profiled pair's per-thread CPU (ui-perf.ps1 -ProfiledPair): samples of every thread's CPU time
 * (100 ns ticks, Windows' Thread\% Processor Time read raw) of the run's processes, `{ t, threads:
 * { '<pid>:<tid>': ticks }, names: { '<pid>:<tid>': '<process>/<thread>' } }`, `t` in seconds. The
 * same arithmetic as switchRate (a thread counts between the samples it is in); in % of one core,
 * in all and per `<process>/<thread>` name, most first.
 */
export function threadCpu(samples) {
  const r = switchRate(samples);
  const pct = (ticksPerSecond) => +(ticksPerSecond / 1e5).toFixed(3);
  return {
    pct: pct(r.switches / r.seconds),
    seconds: r.seconds,
    byThread: r.byThread.map((g) => ({ name: g.name, threads: g.threads, pct: pct(g.switches / r.seconds) })),
  };
}

/**
 * The profiled pair's measures: `T.all` and `T.<process>/<thread>` (% of one core), and per
 * process kind (`T.<process>`: the threads before the `/` summed), so the summary gives each
 * median per bin.
 */
export function threadMeasures(cpu) {
  const m = { 'T.all': cpu.pct };
  const kinds = {};
  for (const g of cpu.byThread) {
    m[`T.${g.name}`] = g.pct;
    const kind = g.name.split('/')[0];
    kinds[kind] = +((kinds[kind] ?? 0) + g.pct).toFixed(3);
  }
  for (const [k, v] of Object.entries(kinds)) m[`T.${k}`] = v;
  return m;
}

/**
 * The kind of a WebView2 process from its command line (Chromium's `--type=`): `gpu`, `renderer`,
 * `utility` (the network and storage services among them), `crashpad`, or `browser` (none).
 */
export function webviewKind(commandLine) {
  const t = /--type=([\w-]+)/.exec(commandLine ?? '')?.[1];
  if (!t) return 'browser';
  if (t === 'gpu-process') return 'gpu';
  if (t === 'crashpad-handler') return 'crashpad';
  return t;
}

// ---- The Chief of Staff's cases (docs/plans/2026-11-28-chief-of-staff-teams.md, §6: CS5, CS6, CS8) ----

/**
 * The Chief of Staff cases and their gates: cosidle (CS5: 3 leads, none reporting), cosrun (CS6) and
 * its baseline cosbase (CS6: the same load, the leads off), cos60 (CS8 at its 60 tickets), coslag
 * (CS9: a report line to the board, a questions block to the panel) and Smart mode's smart4 and
 * smart40 (SM1: 3 leads with 4 and 40 stand-in subagents each, every lead reporting its spawns).
 */
export const COS_CASES = { cosidle: 'CS5', cosrun: 'CS6', cosbase: 'CS6', cos60: 'CS8', coslag: 'CS9', smart4: 'SM1', smart40: 'SM1', cmidle: 'CM5' };

/**
 * The change-requests plan's CM5 (cmidle): what the `cos` watch's four more folders hold once a
 * change has been applied (§3): `{root}/mockups/` (its index and two made-up mockups, one replaced),
 * `{root}/shots/` (a shot), and the goal's `changes/C1.md` and `spec-revs/rev-1.md`, nothing changing.
 * Paths relative to the project; the bytes made up (an image's are not a real image).
 */
export function cmFolderFiles() {
  const root = COS_GOAL.split('/').slice(0, -1).join('/');
  const index = { v: 1, mockups: [
    { screen: 'themes', file: 'mockups/2026-11-29-themes.png', added: '2026-11-29', change: 'C1', source: 'chatgpt', supersedes: 'mockups/2026-11-28-themes.png' },
    { screen: 'themes', file: 'mockups/2026-11-28-themes.png', added: '2026-11-28', superseded_by: 'mockups/2026-11-29-themes.png' },
  ] };
  return {
    [`${root}/mockups/index.md`]: `# Mockups (made up)\n\n\`\`\`kaava-mockups\n${JSON.stringify(index, null, 1)}\n\`\`\`\n`,
    [`${root}/mockups/2026-11-29-themes.png`]: 'made-up image bytes, new\n',
    [`${root}/mockups/2026-11-28-themes.png`]: 'made-up image bytes, old\n',
    [`${root}/shots/themes.T01.20261129-1200.png`]: 'made-up shot bytes\n',
    [`${COS_GOAL}/changes/C1.md`]: '---\nid: C1\nat: 2026-11-29T14:02:00Z\nkind: look\nrev: 2\nstate: applied\n---\n## Request\nMade up.\n',
    [`${COS_GOAL}/spec-revs/rev-1.md`]: '# Spec (made up, rev 1)\n',
  };
}

/** The stand-in leads (the plan's 3 leads), each owning a third of the tickets. */
export const COS_LEADS = ['kaava-supervisor-lead', 'kaava-desktop-lead', 'kaava-docs-lead'];

/** The goal's folder the cases' plan names (relative to the project, `/`-separated). */
export const COS_GOAL = 'docs/cos/harness-goal';

/**
 * The cases' plan, `docs/BUILD-PLAN.md` in schema v2 (§3.1): one spec phase of `tickets` tickets in
 * 3 areas, each owned by a lead in turn, a chain of 3 per area (`after`), the first area's first two
 * done, one working per lead, the rest not started; a `cos` block naming the goal's folder.
 */
export function cosPlanMd({ tickets = 12, leads = COS_LEADS } = {}) {
  const areas = ['supervisor', 'desktop', 'docs'];
  const tasks = [];
  for (let i = 0; i < tickets; i++) {
    const id = `T${String(i + 1).padStart(2, '0')}`;
    const k = i % leads.length;
    const before = i >= leads.length ? `T${String(i + 1 - leads.length).padStart(2, '0')}` : null;
    const state = i < 2 ? 'done' : i < 2 + leads.length ? 'working' : 'not_started';
    tasks.push({ id, phase: 'S1', name: `Made-up ticket ${i + 1}`, state, area: areas[k % areas.length], size: 'M', owner: leads[k], ...(before ? { after: [before] } : {}), ticket: `${COS_GOAL}/tickets/${id}.md` });
  }
  const plan = { schema: 'kaava.build-plan/2', title: 'Harness goal', cos: { folder: COS_GOAL, integration: 'cos/harness-goal' }, phases: [{ id: 'S1', name: 'Harness goal (spec)', spec: `${COS_GOAL}/spec.md` }], tasks };
  return `# Build plan (the harness's Chief of Staff cases)\n\n\`\`\`json\n${JSON.stringify(plan, null, 2)}\n\`\`\`\n`;
}

/** The goal folder's files for a plan of `tickets` tickets: its spec and one ticket file each (path → text). */
export function cosFolderFiles({ tickets = 12 } = {}) {
  const files = { [`${COS_GOAL}/spec.md`]: '# Spec (made up)\n' };
  for (let i = 0; i < tickets; i++) {
    const id = `T${String(i + 1).padStart(2, '0')}`;
    files[`${COS_GOAL}/tickets/${id}.md`] = `# ${id} (made up)\n\n## Goal\n\nMade up.\n`;
  }
  return files;
}

/**
 * Stand-in lead `lead`'s report line number `n` (§3.4) at `at` (Unix ms): its first `started`, then
 * a `done` every third line, else a heartbeat, each with its running count. One line, newline ended.
 * `tickets`: the plan's (cos60: 60). `spawns` (SM1's Smart leads): the lead's subagents, named in
 * turn in each line's `spawned` (cosSpawned), with its `spend`, so every spawn is reported.
 */
export function cosReportLine(lead, n, at, { tickets = 12, spawns = 0 } = {}) {
  const kind = n === 0 ? 'started' : n % 3 === 0 ? 'done' : 'heartbeat';
  const ticket = `T${String((n % tickets) + 1).padStart(2, '0')}`;
  const smart = spawns > 0 ? { spawned: cosSpawned(n, spawns, tickets), spend: { tokens: null, est: true } } : {};
  return `${JSON.stringify({ v: 1, at: new Date(at).toISOString(), lead, kind, ...(kind === 'heartbeat' ? {} : { ticket }), outcome: 'made up', running: 1 + (n % 2), out: 3, ...smart })}\n`;
}

/** The most `spawned` entries one report line carries (the supervisor keeps 16: reports.rs SPAWNED_MAX). */
export const COS_SPAWNED_PER_LINE = 16;

/**
 * Line `n`'s `spawned` (SM1): the next up to 16 of the lead's `spawns` subagents in turn (spawn k:
 * ticket T<k % tickets + 1>, a model of the ladder by k, its outcome and tokens made up), so every
 * spawn is named within ceil(spawns / 16) lines.
 */
export function cosSpawned(n, spawns, tickets = 12) {
  const per = Math.min(COS_SPAWNED_PER_LINE, spawns);
  const models = ['haiku', 'sonnet', 'opus'];
  return Array.from({ length: per }, (_, i) => {
    const k = (n * per + i) % spawns;
    const retried = k % 5 === 4;
    return { role: 'implementer', ticket: `T${String((k % tickets) + 1).padStart(2, '0')}`, model: models[k % 3], effort: 'medium', outcome: retried ? 'retried' : 'pass', tries: retried ? 2 : 1, tokens: 1000 + k };
  });
}

/**
 * CS9's board probe line number `k` for lead `lead` at `at`: a `started` of ticket T<k % 12 + 1>
 * whose outcome names the probe, so the board's lead line changes with it.
 */
export function cosProbeLine(lead, k, at) {
  return `${JSON.stringify({ v: 1, at: new Date(at).toISOString(), lead, kind: 'started', ticket: `T${String((k % 12) + 1).padStart(2, '0')}`, outcome: `probe ${k}`, running: 1, out: 3 })}\n`;
}

/**
 * CS9's questions probe `k`: a reply's text with one `kaava-questions` block (§3.3), round `k`, one
 * question whose words name the probe (`Probe question <k> of the harness`), so the panel showing it is that probe's.
 */
export function cosQuestionsText(k) {
  const block = { round: k, questions: [{ n: 1, q: `Probe question ${k} of the harness`, recommended: 'Yes', why: 'made up' }], done: false, summary: null };
  return `Round ${k}.\n\n\`\`\`kaava-questions\n${JSON.stringify(block)}\n\`\`\`\n`;
}

/** The `kaava:cosgraph` measures (CS8) as the page lists them: the first render's ms, then the re-renders'. */
export function cosGraphMeasures(entries) {
  const g = entries.filter((e) => e.name === 'kaava:cosgraph');
  if (g.length === 0) return null;
  const rest = g.slice(1).map((e) => e.duration);
  return { firstMs: +g[0].duration.toFixed(1), rerenders: rest.length, rerenderMaxMs: rest.length ? +Math.max(...rest).toFixed(1) : null, nodes: g[0].detail?.nodes ?? null, tickets: g[0].detail?.tickets ?? null };
}
