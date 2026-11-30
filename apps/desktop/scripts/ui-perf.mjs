// The UI perf harness's driver (scripts\ui-perf.ps1 runs it; the pure parts are ui-perf-lib.mjs).
// Node 22's built-in WebSocket and fetch, no dependency. It speaks to the supervisor (the load) and
// to the desktop's WebView2 over CDP (WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port).
//
//   node ui-perf.mjs load <statedir> <bindir> <spec> <cols>x<rows> <rundir>
//   node ui-perf.mjs setting <statedir> <key> <value>   a scratch supervisor's setting (-RestoreMode)
//       spawns one shell session per job of <spec> (ui-perf-lib parseLoadSpec) in the supervisor of
//       <statedir> and types its command; no client stays attached. Prints {pid, ids}.
//   node ui-perf.mjs drive <case> <out.json> --port N --state DIR --desktop PID --sessions N
//                          [--order A|B] [--seconds S] [--repo DIR] [--bin LABEL --round N]
//                          [--profile FILE]          whole, signals, typical: the page's CPU profile over the sample
//                          [--trace FILE]            the same cases: a CDP trace after the sample (trace(), with the
//                                                    supervisor's messages a second by type); the split cases also
//                                                    trace (and --profile profiles) their show, <run>.show.*
//                          [--layout focus|agents]   the preset to measure in, through the status
//                          bar's switcher (a build without one is measured as it is)
//       cases: g7 (K3, and K4 once projects exist), idle (K2), whole (K1, K8's supervisor),
//       signals (K1 under live signals: Claude sessions run by a stand-in), spy (the Spy's A1: signals'
//       load, each stand-in writing a Claude Code's transcripts), typical (K9), splitc,
//       splitf, split3c, split3f, split4c, split4f (two, three or four panes: SPLIT_CASES), shots (CDP screenshots of the page as it is, then after clicking each
//       project row in turn, into --shots DIR). Every case also counts the DOM (K6) and reads the
//       window's size.
//   node ui-perf.mjs bundle <distdir> [--out F --bin L --round N]   K7: the assets' sizes (raw, gzip)
//   node ui-perf.mjs echo <bench output> [--out F --bin L --round N] [--supervisor-log F]
//       K8: the echo bench's percentiles; with a --peek run, A8's frames a second per peek and (from
//       the scratch supervisor's stderr, KAAVA_PEEK_STATS=1) the frame under the session lock
//   node ui-perf.mjs guard <guard.tsv> --out F [--run run.json] [--max-front-ms 200] [--attempt N --retries N]
//       the foreground guard's verdict on one run (ui-perf-lib guardRun), written to F and into
//       run.json (when the driver wrote one) as `guard`; prints it with what to do next
//   node ui-perf.mjs plan <file>             the buildmap case's docs\BUILD-PLAN.json (4 phases of 10 tasks)
//   node ui-perf.mjs planversions <dir>      plantimeline's 50 plan versions, for plan_load.py to commit
//   node ui-perf.mjs cosfolder <project>     the Chief of Staff cases' docs\BUILD-PLAN.md (v2, 12 tickets, 3
//       leads) and the goal's folder (its spec, tickets and an empty reports\): ui-perf-lib cosPlanMd
//   node ui-perf.mjs cosleads <project> [--seconds N --every S]   cosrun's stand-in leads: each of
//       the 3 appends one report line (ui-perf-lib cosReportLine) every S s (60) for N s, no Claude
//   node ui-perf.mjs run <statedir> <project>  the playbook run stand-in (C13, C14): RUN_PLAYBOOK's
//       preview and start in <project>, nothing sent or typed; prints the run, or `unsupported`
//   node ui-perf.mjs threads <threads.jsonl> --merge <run.json>   -ProfiledPair: the run's CPU per
//       thread (ui-perf-lib threadCpu), added to the run as T.* measures
//   switches also takes --gate G (the measures' prefix), --merge 1 (into --out's run) and
//       --supervisor-log F --from MS --to MS (the git spawns in that window, KAAVA_GIT_STATS)
//   node ui-perf.mjs summary <outdir>          medians and ranges of every counted run in <outdir>,
//                                              and every run's foreground time and guard verdict
//   node ui-perf.mjs switches <switches.jsonl> --out F [--bin L --round N]
//       idlewake (Phase 1's E2): the supervisor's context switches a second (ui-perf-lib switchRate)
//       from ui-perf.ps1's samples of its threads' counters
//   drive's startup case (Phase 1's E4) takes --launched-at <Unix ms>: the launch, as ui-perf.ps1
//       timed it
import { spawn, spawnSync } from 'node:child_process';
import { appendFileSync, existsSync, mkdirSync, readFileSync, readdirSync, statSync, unlinkSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { gzipSync } from 'node:zlib';
import { COS_CASES, COS_GOAL, COS_LEADS, cmFolderFiles, cosFolderFiles, cosGraphMeasures, cosPlanMd, cosProbeLine, cosQuestionsText, cosReportLine, probeLead, G7_ORDERS, K4_LOAD, K4_ORDER, RUN_STRIP, SPY_CASES, W1_LOAD, gitSpawnsBetween, planVersions, runCheckMsg, statuslineInput, threadCpu, threadMeasures, w1RowNames, w1SaveBinders, w1Switches, buildPlanJson, cdpOwnedBy, claudeLikeText, countNodes, guardNext, guardRun, latencyFrom, metricDeltas, parseEcho, parseGuardLog, parseLoadSpec, parsePeek, parsePortOwners, probePair, probeRecord, startupMs, startupParts, summarize, supervisorOpenMs, switchMeasures, switchRate } from './ui-perf-lib.mjs';

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const [cmd, ...rest] = process.argv.slice(2);

function flags(args) {
  const out = { _: [] };
  for (let i = 0; i < args.length; i++) {
    if (args[i].startsWith('--')) out[args[i].slice(2)] = args[++i];
    else out._.push(args[i]);
  }
  return out;
}

// ---------------------------------------------------------------------------------------------
// The load, through the supervisor's own protocol.

async function supervisorSocket(state) {
  const ep = JSON.parse(readFileSync(path.join(state, 'supervisor.json'), 'utf8'));
  const ws = new WebSocket(`ws://127.0.0.1:${ep.port}`);
  const msgs = [];
  ws.addEventListener('message', (ev) => {
    if (typeof ev.data === 'string') msgs.push(JSON.parse(ev.data));
  });
  await new Promise((ok, fail) => {
    ws.addEventListener('open', ok);
    ws.addEventListener('error', fail);
  });
  const send = (m) => ws.send(JSON.stringify(m));
  const waitMsg = async (pred, ms = 20_000) => {
    const end = Date.now() + ms;
    while (Date.now() < end) {
      const i = msgs.findIndex(pred);
      if (i >= 0) return msgs.splice(i, 1)[0];
      await sleep(20);
    }
    throw new Error('no reply from the supervisor');
  };
  send({ type: 'hello', token: ep.token });
  const welcome = await waitMsg((m) => m.type === 'welcome');
  return { ep, ws, send, waitMsg, welcome };
}

async function load(state, bindir, spec, size, rundir) {
  const [cols, rows] = size.split('x').map(Number);
  const loadgen = path.join(bindir, 'kaava-loadgen.exe');
  const jobs = parseLoadSpec(spec);
  const command = (job) => {
    const { kind, seed } = job;
    if (kind === 'idle' || kind === 'claude-session') return null;
    if (kind === 'quiet4m') {
      const file = path.join(rundir, `quiet4m-${seed}.txt`);
      writeFileSync(file, claudeLikeText(4 * 1024 * 1024, seed));
      return `[Console]::OutputEncoding = [Text.UTF8Encoding]::new(); [Console]::Write([IO.File]::ReadAllText('${file}')); 'quiet now'`;
    }
    if (kind.startsWith('fill')) return `& '${loadgen}' flood --frames ${kind.slice(4)} --seed ${seed}; 'quiet now'`;
    if (kind.startsWith('burst')) return `& '${loadgen}' flood ${kind.slice(5)} --seed ${seed}; 'quiet now'`;
    return `& '${loadgen}' ${kind} 3600 --seed ${seed}`;
  };
  const { ep, ws, send, waitMsg } = await supervisorSocket(state);
  const ids = [];
  // UI_PERF_CWDS (`;`-separated): the folders sessions run in, one per session in turn (projects);
  // none: the profile folder.
  const cwds = (process.env.UI_PERF_CWDS ?? '').split(';').filter(Boolean);
  for (const [n, job] of jobs.entries()) {
    const cwd = cwds.length > 0 ? cwds[n % cwds.length] : null;
    send({ type: 'spawn', program: job.kind === 'claude-session' ? 'claude' : 'shell', cwd, cols, rows });
    const s = await waitMsg((m) => m.type === 'spawned' || m.type === 'error');
    if (s.type === 'error') throw new Error(s.message);
    ids.push(s.session.session_id);
    const c = command(job);
    if (c) {
      await sleep(800); // the shell's prompt first
      send({ type: 'input', session_id: s.session.session_id, data: c + '\r' });
    }
  }
  console.log(JSON.stringify({ pid: ep.pid, ids }));
  ws.close();
  await sleep(200);
}

// ---------------------------------------------------------------------------------------------
// CDP.

/**
 * Fails unless CDP port `port` is served by the desktop this run started (`desktopPid`): its
 * WebView2 browser process listens on it. Read-only (Get-NetTCPConnection, Win32_Process).
 */
function checkPortOwner(port, desktopPid) {
  const ps = `Get-NetTCPConnection -LocalPort ${Number(port)} -State Listen -ErrorAction SilentlyContinue | ForEach-Object { $p = Get-CimInstance Win32_Process -Filter "ProcessId=$($_.OwningProcess)"; "$($_.OwningProcess) $($p.ParentProcessId)" }`;
  const r = spawnSync('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', ps], { encoding: 'utf8', windowsHide: true });
  const owners = parsePortOwners(r.stdout ?? '');
  if (!cdpOwnedBy(owners, Number(desktopPid))) throw new Error(`CDP port ${port} is not this run's desktop (pid ${desktopPid}): listeners ${JSON.stringify(owners)}; not driven`);
}

async function cdp(port, desktopPid) {
  let target;
  for (let i = 0; i < 200 && !target; i++) {
    try {
      const list = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
      target = list.find((t) => t.type === 'page' && t.url.includes('tauri.localhost'));
    } catch {
      /* not up yet */
    }
    if (!target) await sleep(300);
  }
  if (!target) throw new Error(`no Kaava page on CDP port ${port}`);
  checkPortOwner(port, desktopPid);
  const ws = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((ok) => ws.addEventListener('open', ok));
  let id = 0;
  const pending = new Map();
  const listeners = new Map();
  ws.addEventListener('message', (ev) => {
    const m = JSON.parse(ev.data);
    if (pending.has(m.id)) {
      pending.get(m.id)(m);
      pending.delete(m.id);
    } else if (m.method) for (const fn of listeners.get(m.method) ?? []) fn(m.params);
  });
  const on = (method, fn) => listeners.set(method, [...(listeners.get(method) ?? []), fn]);
  const call = (method, params = {}) =>
    new Promise((ok, fail) => {
      const n = ++id;
      pending.set(n, (m) => (m.error ? fail(new Error(`${method}: ${m.error.message}`)) : ok(m.result)));
      ws.send(JSON.stringify({ id: n, method, params }));
    });
  const evaluate = async (expression) => {
    const r = await call('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
    if (r.exceptionDetails) throw new Error(`evaluate: ${r.exceptionDetails.exception?.description ?? r.exceptionDetails.text}`);
    return r.result.value;
  };
  return { call, evaluate, on, close: () => ws.close() };
}

/**
 * CPU time by WebView2 process type (browser, GPU, renderer, utility), from the browser's own CDP
 * endpoint (`SystemInfo.getProcessInfo`): a snapshot to subtract from a later one.
 */
async function processTimes(port) {
  const { webSocketDebuggerUrl } = await (await fetch(`http://127.0.0.1:${port}/json/version`)).json();
  const ws = new WebSocket(webSocketDebuggerUrl);
  await new Promise((ok) => ws.addEventListener('open', ok));
  const reply = await new Promise((ok) => {
    ws.addEventListener('message', (ev) => ok(JSON.parse(ev.data)));
    ws.send(JSON.stringify({ id: 1, method: 'SystemInfo.getProcessInfo' }));
  });
  ws.close();
  const byType = {};
  for (const p of reply.result?.processInfo ?? []) byType[p.type] = (byType[p.type] ?? 0) + p.cpuTime;
  return byType;
}

/** perf-sample.ps1 over `seconds` for exactly this desktop and supervisor; its JSON. */
function perfSample({ repo, state, desktop, seconds, out }) {
  return new Promise((ok, fail) => {
    const ps = path.join(repo, 'scripts', 'perf-sample.ps1');
    const args = ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', ps, '-App', 'kaava', '-StateDir', state, '-DesktopPid', String(desktop), '-Seconds', String(seconds), '-Interval', '5', '-Top', '8', '-OutJson', out];
    const p = spawn('powershell.exe', args, { stdio: ['ignore', 'pipe', 'pipe'] });
    let text = '';
    p.stdout.on('data', (d) => (text += d));
    p.stderr.on('data', (d) => (text += d));
    p.on('exit', (code) => {
      writeFileSync(out.replace(/\.json$/, '.txt'), text);
      if (code !== 0) return fail(new Error(`perf-sample.ps1 exited ${code}:\n${text}`));
      ok(JSON.parse(readFileSync(out, 'utf8').replace(/^﻿/, '')));
    });
  });
}

const group = (sample, name) => sample.groups.find((g) => g.group === name);
const MiB = (b) => +(b / 1048576).toFixed(1);

/** The page's facts every case records: window size, tabs, the shown terminal's size. */
const PAGE_FACTS = `(() => {
  const p = document.querySelector('.pane.active');
  const rows = p?.querySelector('.xterm-rows')?.children.length ?? null;
  return { inner: [innerWidth, innerHeight], dpr: devicePixelRatio, tabs: document.querySelectorAll('#tabs button.tab').length,
    focused: document.hasFocus(), visibility: document.visibilityState, pane: p ? [p.clientWidth, p.clientHeight] : null, rows };
})()`;

async function waitTabs(page, n, ms = 60_000) {
  const end = Date.now() + ms;
  while (Date.now() < end) {
    if ((await page.evaluate(`document.querySelectorAll('#tabs button.tab').length`)) >= n) return;
    await sleep(250);
  }
  throw new Error(`the page shows fewer than ${n} tabs after ${ms} ms`);
}

/** Polls `expr` in the page until `ok(value)`, at most `ms`; the last value (checked by the caller). */
async function waitFor(page, expr, ok, ms) {
  const end = Date.now() + ms;
  let v = await page.evaluate(expr);
  while (!ok(v) && Date.now() < end) {
    await sleep(500);
    v = await page.evaluate(expr);
  }
  return v;
}

/** What the Spy cases' loads put on screen (SPY_CASES). */
const SHOWN_FACTS = `(() => ({
  // Every strip up is a banner (a hidden pane's is drawn once shown: ui/collisionStrip.ts); drawn: on screen.
  banners: document.querySelectorAll('.collision-strip').length,
  bannersDrawn: document.querySelectorAll('.coll').length,
  collisionTabs: [...document.querySelectorAll('#tabs button.tab')].filter((b) => /Collision/.test(b.textContent)).length,
  usageMeter: document.querySelector('[data-opens="usage"] .t')?.textContent ?? null,
  tabStates: [...document.querySelectorAll('#tabs button.tab')].map((b) => b.dataset.state ?? ''),
}))()`;

async function domCount(page) {
  const { root } = await page.call('DOM.getDocument', { depth: -1, pierce: true });
  return { all: countNodes(root), chrome: countNodes(root, 'panes') };
}

const METRICS = ['RecalcStyleCount', 'LayoutCount', 'TaskDuration', 'ScriptDuration', 'LayoutDuration', 'RecalcStyleDuration'];

/** Counts animation frames the page asks for (every requestAnimationFrame call), from now. */
const RAF_COUNTER = `(() => {
  if (!window.__uiPerfRaf) {
    window.__uiPerfRaf = { n: 0 };
    const orig = window.requestAnimationFrame.bind(window);
    window.requestAnimationFrame = (cb) => { window.__uiPerfRaf.n++; return orig(cb); };
  }
  window.__uiPerfRaf.n = 0;
  return 0;
})()`;

/**
 * The split cases (the split gate of plan Task 15, and the multi-pane layouts), each on whole's
 * load (8 claude-like, then the flood, tab 9): the Split ▾ row picked, the tab shown first (its
 * index; the next tabs go into the other panes), and the arrangement that must then be on.
 * `c`: claude-like sessions only; `f`: the flood is the last pane's.
 */
const SPLIT_CASES = {
  splitc: { row: 'Side by side', first: 0, on: 'side' },
  splitf: { row: 'Side by side', first: 7, on: 'side' },
  split3c: { row: 'One + two', first: 0, on: 'main3' },
  split3f: { row: 'One + two', first: 6, on: 'main3' },
  split4c: { row: 'Grid', first: 0, on: 'grid' },
  split4f: { row: 'Grid', first: 5, on: 'grid' },
};

/**
 * Marks and measures by name since the page started, and the app's own counters (Task 5 on:
 * `window.kaavaCounters`, as kaava:fit and kaava:render; counters, not marks, which would pile up).
 */
const MARK_COUNTS = `(() => {
  const c = {};
  for (const e of performance.getEntries()) if (e.name.startsWith('kaava:')) c[e.name] = (c[e.name] ?? 0) + 1;
  const k = window.kaavaCounters;
  if (k) { c['kaava:fit'] = (c['kaava:fit'] ?? 0) + k.fit; c['kaava:render'] = (c['kaava:render'] ?? 0) + k.render; }
  return c;
})()`;

/** Counts the rail cards' size changes from now (their first observation not counted). */
const CARD_RESIZES = `(() => {
  const c = { n: 0, seen: new WeakSet() };
  window.__uiPerfCardResizes = c;
  const o = new ResizeObserver((es) => { for (const e of es) { if (c.seen.has(e.target)) c.n++; else c.seen.add(e.target); } });
  for (const el of document.querySelectorAll('.rail [data-session-card]')) o.observe(el);
  return 0;
})()`;

/** Counts the collision strips put up and taken down from now: each one refits a shown terminal. */
const STRIP_FLASHES = `(() => {
  const c = { up: 0, down: 0 };
  window.__uiPerfStrips = c;
  const strip = (n) => n.nodeType === 1 && n.classList.contains('collision-strip');
  new MutationObserver((ms) => { for (const m of ms) { for (const n of m.addedNodes) if (strip(n)) c.up++; for (const n of m.removedNodes) if (strip(n)) c.down++; } }).observe(document.body, { subtree: true, childList: true });
  return 0;
})()`;

/**
 * Opens the first rail card that offers its review (a Claude tab whose turn ended: "Review …"); the
 * card's session id, or null when none offers one yet (nothing clicked then).
 */
const OPEN_REVIEW = `(() => {
  const b = [...document.querySelectorAll('.rail .card-open[aria-expanded="false"]')].find((x) => (x.getAttribute('aria-label') ?? '').startsWith('Review '));
  if (!b) return null;
  b.click();
  return b.closest('[data-session-card]')?.getAttribute('data-session-card') ?? 'card';
})()`;

/**
 * Watches `expr` in the page: a frame after each change, the wall clock and the value (`{ t, v }`),
 * as the latency probes do. Returns `events()` and `until(t0, ok, ms)`: the ms from `t0` to the
 * first change at or after it that passes `ok` (latencyFrom), or null after `ms`.
 */
async function watchPage(page, expr, name) {
  await page.evaluate(`(() => {
    const w = { events: [], last: undefined };
    window[${JSON.stringify(name)}] = w;
    const look = () => { const v = ${expr}; if (v !== w.last) { w.last = v; requestAnimationFrame(() => w.events.push({ t: Date.now(), v })); } };
    look();
    new MutationObserver(look).observe(document.body, { subtree: true, childList: true, characterData: true, attributes: true });
    return 1;
  })()`);
  const events = () => page.evaluate(`window[${JSON.stringify(name)}].events`);
  const until = async (t0, ok, ms) => {
    for (const end = Date.now() + ms; Date.now() < end; await sleep(100)) {
      const lag = latencyFrom(await events(), t0, ok);
      if (lag !== null) return lag;
    }
    return null;
  };
  return { events, until };
}

/**
 * Counts the supervisor's `peek` frames to the page by session, from its WebSocket's frames (the
 * Network domain on only while counting, never over a CPU sample): `count(seconds)` →
 * `{ total, bySession: { id: frames } }`.
 */
function peekFrames(page) {
  let counts = null;
  page.on('Network.webSocketFrameReceived', (p) => {
    if (!counts || p.response.opcode !== 1 || !p.response.payloadData.startsWith('{"type":"peek"')) return;
    const id = /"session_id":(\d+)/.exec(p.response.payloadData)?.[1] ?? '?';
    counts[id] = (counts[id] ?? 0) + 1;
  });
  return async (seconds) => {
    await page.call('Network.enable');
    counts = {};
    await sleep(seconds * 1000);
    const bySession = counts;
    counts = null;
    await page.call('Network.disable');
    return { total: Object.values(bySession).reduce((a, n) => a + n, 0), bySession };
  };
}

/**
 * SM1's UI messages: the supervisor's text messages to the page over `seconds` (the Network domain
 * on only then, never over a CPU sample), by type; terminal output (binary frames) counted apart.
 * `{ perSecond, byType: { type: per second }, binaryPerSecond }`.
 */
async function pageMessages(page, seconds) {
  let counts = null;
  let binary = 0;
  page.on('Network.webSocketFrameReceived', (p) => {
    if (!counts) return;
    if (p.response.opcode !== 1) return void binary++;
    let type = 'text';
    try {
      type = JSON.parse(p.response.payloadData).type ?? 'text';
    } catch {
      /* not JSON: counted as text */
    }
    counts[type] = (counts[type] ?? 0) + 1;
  });
  await page.call('Network.enable');
  counts = {};
  await sleep(seconds * 1000);
  const got = counts;
  counts = null;
  await page.call('Network.disable');
  const per = (n) => +(n / seconds).toFixed(2);
  return { perSecond: per(Object.values(got).reduce((a, n) => a + n, 0)), byType: Object.fromEntries(Object.entries(got).map(([k, n]) => [k, per(n)])), binaryPerSecond: per(binary) };
}

/** SM1: the subagents' transcripts the stand-ins wrote (`projects\<folder>\<id>\subagents\agent-*.jsonl`). */
function countSubagents(projects) {
  let n = 0;
  for (const folder of existsSync(projects) ? readdirSync(projects) : []) {
    const dir = path.join(projects, folder);
    if (!statSync(dir).isDirectory()) continue;
    for (const id of readdirSync(dir)) {
      const subs = path.join(dir, id, 'subagents');
      if (existsSync(subs) && statSync(subs).isDirectory()) n += readdirSync(subs).filter((x) => /^agent-.*\.jsonl$/.test(x)).length;
    }
  }
  return n;
}

/** The scratch supervisor's stderr (its `git spawn` lines with KAAVA_GIT_STATS=1), or ''. */
function supervisorLog(state) {
  try {
    return readFileSync(path.join(state, 'supervisor.err'));
  } catch {
    return '';
  }
}

/**
 * Sends key `key` to the slider `sel` and times, in the page, from the keydown to `shown(slider)`
 * true with the slider's value changed (a frame after); `{ ms, now }`, ms null after 3 s.
 */
const SCRUB = (sel, key, shown) => `(async () => {
  const s = document.querySelector(${JSON.stringify(sel)});
  if (!s) return null;
  s.focus();
  const before = s.getAttribute('aria-valuenow');
  const done = () => s.isConnected && s.getAttribute('aria-valuenow') !== null && s.getAttribute('aria-valuenow') !== before && (${shown})(s);
  const t0 = performance.now();
  s.dispatchEvent(new KeyboardEvent('keydown', { key: ${JSON.stringify(key)}, bubbles: true, cancelable: true }));
  if (!done()) await new Promise((ok) => { const o = new MutationObserver(() => { if (done()) { o.disconnect(); ok(); } }); o.observe(document.body, { subtree: true, childList: true, characterData: true, attributes: true }); setTimeout(() => { o.disconnect(); ok(); }, 3000); });
  await new Promise((ok) => requestAnimationFrame(() => ok()));
  return { ms: done() ? +(performance.now() - t0).toFixed(1) : null, now: Number(s.getAttribute('aria-valuenow')), max: Number(s.getAttribute('aria-valuemax')) };
})()`;

/**
 * A scrub of `probes` steps across a slider (`sel`): End first, then one event at a time, left to
 * the start and back. Each step's `{ key, ms, now }`; the wall clock at its start and end, for
 * the git spawns in between.
 */
async function scrub(page, sel, shown, probes) {
  const steps = [];
  const from = Date.now();
  let dir = -1;
  let at = await page.evaluate(SCRUB(sel, 'End', shown));
  if (at) steps.push({ key: 'End', ...at });
  for (let k = 0; at && k < probes; k++) {
    if (at.now <= 0) dir = 1;
    if (at.now >= at.max) dir = -1;
    const key = dir < 0 ? 'ArrowLeft' : 'ArrowRight';
    at = await page.evaluate(SCRUB(sel, key, shown));
    if (at) steps.push({ key, ...at });
    await sleep(300);
  }
  await sleep(1000);
  return { steps, from, to: Date.now() };
}

async function window10s(page, seconds) {
  await page.evaluate(RAF_COUNTER);
  const marks0 = await page.evaluate(MARK_COUNTS);
  const m0 = await page.call('Performance.getMetrics');
  await sleep(seconds * 1000);
  const m1 = await page.call('Performance.getMetrics');
  const raf = await page.evaluate('window.__uiPerfRaf.n');
  const marks1 = await page.evaluate(MARK_COUNTS);
  const marks = {};
  for (const k of new Set([...Object.keys(marks0), ...Object.keys(marks1)])) marks[k] = (marks1[k] ?? 0) - (marks0[k] ?? 0);
  return { raf, marks, ...metricDeltas(m0, m1, METRICS) };
}

/**
 * --trace FILE: a CDP trace of the page over `seconds` (after the sample, so it never weighs on
 * it): the renderer's tasks, style, layout, paint and its invalidations with their JS stacks, the
 * compositor's and GPU's work (a .json for DevTools' Performance panel or a script). Also the
 * page's running CSS and Web animations then (document.getAnimations()), one per entry. With the
 * page's own measures (blink.user_timing: a show's kaava:switch) and the GPU process's pipeline
 * compiles (gpu.dawn: CreatePipelineAsyncEvent::InitializeImpl, labelled by what it draws).
 */
const TRACE_CATEGORIES = ['devtools.timeline', 'disabled-by-default-devtools.timeline', 'disabled-by-default-devtools.timeline.invalidationTracking', 'disabled-by-default-devtools.timeline.stack', 'blink', 'cc', 'gpu', 'viz', 'toplevel', 'v8.execute', 'blink.user_timing', 'gpu.dawn'];
const ANIMATIONS = `document.getAnimations().map((a) => ({ name: a.animationName ?? a.constructor.name, state: a.playState, iterations: a.effect?.getTiming().iterations ?? null, target: a.effect?.target ? (a.effect.target.id || a.effect.target.className || a.effect.target.tagName) + '' : null }))`;

async function trace(page, file, seconds) {
  const stop = await traceStart(page);
  await sleep(seconds * 1000);
  const { events, messages, bytes } = await stop();
  writeFileSync(file, JSON.stringify({ traceEvents: events }));
  const perSecond = (o, by = 1) => Object.fromEntries(Object.entries(o).map(([k, n]) => [k, +(n / by / seconds).toFixed(2)]));
  return { events: events.length, messagesPerSecond: perSecond(messages), messageKiBPerSecond: perSecond(bytes, 1024), animations: await page.evaluate(ANIMATIONS) };
}

/**
 * Starts a trace (and counts the supervisor's messages to the page and their bytes by type, from its
 * WebSocket's frames: `binary` for output, its base64 length); the function returned ends both and
 * hands back the events and counts.
 */
async function traceStart(page) {
  const events = [];
  const messages = {};
  const bytes = {};
  let counting = true;
  page.on('Tracing.dataCollected', (p) => events.push(...p.value));
  page.on('Network.webSocketFrameReceived', (p) => {
    if (!counting) return;
    let type = 'binary';
    if (p.response.opcode === 1) {
      try {
        type = JSON.parse(p.response.payloadData).type ?? 'text';
      } catch {
        type = 'text';
      }
    }
    messages[type] = (messages[type] ?? 0) + 1;
    bytes[type] = (bytes[type] ?? 0) + p.response.payloadData.length;
  });
  const done = new Promise((ok) => page.on('Tracing.tracingComplete', ok));
  await page.call('Network.enable');
  await page.call('Tracing.start', { transferMode: 'ReportEvents', traceConfig: { includedCategories: TRACE_CATEGORIES, recordMode: 'recordContinuously' } });
  return async () => {
    await page.call('Tracing.end');
    counting = false;
    await page.call('Network.disable');
    await done;
    return { events, messages, bytes };
  };
}

async function drive(kase, out, f) {
  if (!f.desktop) throw new Error('drive needs --desktop PID: the CDP port is checked to be that desktop\'s');
  const page = await cdp(Number(f.port), Number(f.desktop));
  const sessions = Number(f.sessions ?? 0);
  const seconds = Number(f.seconds ?? 60);
  const repo = f.repo ?? path.resolve(import.meta.dirname, '../../..');
  // windowInFront: whether the desktop's window was the foreground window (ui-perf.ps1 checks; it never brings it there).
  const base = { case: kase, bin: f.bin ?? 'bin', round: Number(f.round ?? 1), at: new Date().toISOString(), windowInFront: f.front === 'True' || f.front === 'true', ...(f['gpu-cache'] ? { gpuCache: f['gpu-cache'] } : {}) };
  const sample = (name, secs) => perfSample({ repo, state: f.state, desktop: f.desktop, seconds: secs, out: out.replace(/\.json$/, `.${name}.perf.json`) });
  await page.call('Performance.enable', { timeDomain: 'threadTicks' });
  if (sessions > 0) await waitTabs(page, sessions);
  // The preset (Task 8's switcher): clicked once, then a moment for the refit.
  if (f.layout) {
    base.layout = f.layout;
    base.layoutApplied = await page.evaluate(`(() => { const b = document.querySelector('[data-layout-option="${f.layout}"]'); if (!b) return false; b.click(); return document.querySelector('#app')?.dataset.layout === '${f.layout}'; })()`);
    await sleep(1000);
    // --layout-reload: the preset as the app starts with it (kaava.layout stored): the page is
    // reloaded, so the hidden tabs are drawn in the background at that preset's size, not reflowed
    // by the switch when first shown.
    if (base.layoutApplied && f['layout-reload']) {
      base.layoutReloaded = true;
      await page.evaluate('location.reload(); 1');
      await sleep(3000);
      await page.call('Performance.enable', { timeDomain: 'threadTicks' });
      if (sessions > 0) await waitTabs(page, sessions);
      await sleep(Number(f['layout-settle'] ?? 15) * 1000);
    }
  }
  const result = { ...base, page: await page.evaluate(PAGE_FACTS), measures: {} };
  // A hidden page (the window minimized, or covered with occlusion on) pauses the tab shown: nothing
  // measured then is what the gates mean.
  if (result.page.visibility !== 'visible') throw new Error(`the page is ${result.page.visibility}: the window is minimized or occluded`);
  const M = result.measures;

  if (kase === 'startup') {
    // The mark stays in the page's timeline: read it however late the driver connected.
    const READ = `(() => { const m = performance.getEntriesByName('kaava:first-output')[0]; return m ? { timeOrigin: performance.timeOrigin, markStartTime: m.startTime } : null; })()`;
    let mark = null;
    for (const end = Date.now() + 30_000; Date.now() < end && !(mark = await page.evaluate(READ)); ) await sleep(200);
    if (!mark) throw new Error('no kaava:first-output mark within 30 s: the build has no mark, or no tab drew output');
    result.firstOutput = { launchedAt: Number(f['launched-at']), ...mark };
    M['E4.startupMs'] = startupMs(result.firstOutput);
    const parts = startupParts(result.firstOutput);
    M['E4.preMs'] = parts.preMs;
    M['E4.pageMs'] = parts.pageMs;
    // The scratch supervisor's open line (ui-perf.ps1 keeps its output in the state folder).
    let supLog = '';
    try {
      supLog = readFileSync(path.join(f.state, 'supervisor.err'), 'utf8');
    } catch {
      /* an older harness or bin: no log */
    }
    const open = supervisorOpenMs(supLog);
    if (open !== null) M['E4.openMs'] = open;
  } else if (kase === 'g7') {
    const order = G7_ORDERS[f.order ?? 'A'];
    result.order = f.order ?? 'A';
    result.shows = [];
    let pendingCase = null;
    for (const step of order) {
      if ('click' in step) {
        await page.evaluate(`performance.clearMeasures('kaava:switch'); document.querySelectorAll('#tabs button.tab')[${step.click}].click(); 1`);
        pendingCase = step.case ?? null;
        continue;
      }
      await sleep(step.wait);
      if (!pendingCase) continue;
      const shows = await page.evaluate(`performance.getEntriesByName('kaava:switch').map((e) => ({ ms: +e.duration.toFixed(1), ...e.detail }))`);
      result.shows.push({ case: pendingCase, shows });
      // The first measure is this click's (a later one would be a resync while shown).
      const key = `K3.${pendingCase}`;
      (M[key] ??= []).push(shows.length > 0 ? shows[0].ms : Number.NaN);
      pendingCase = null;
    }
    // K4, once project rows exist (Task 5); none before.
    result.projects = await page.evaluate(`document.querySelectorAll('[data-project]').length`);
    if (result.projects < 2) result.k4 = 'skipped: fewer than two projects in the page';
  } else if (kase === 'projects') {
    // K4: a click on a project row, timed as kaava:project (from the click to its shown tab's
    // catch-up drawn), from and to projects whose shown tab floods (K4_LOAD, K4_ORDER).
    result.rows = await page.evaluate(`[...document.querySelectorAll('#sidebar [data-project]')].map((r) => r.querySelector('.name')?.textContent ?? '')`);
    for (const name of K4_LOAD.folders) if (!result.rows.includes(name)) throw new Error(`no project row ${name} (rows: ${result.rows.join(', ')})`);
    await sleep(3000);
    result.switches = [];
    for (const step of K4_ORDER) {
      await page.evaluate(`performance.clearMeasures('kaava:project'); [...document.querySelectorAll('#sidebar [data-project]')].find((r) => r.querySelector('.name')?.textContent === ${JSON.stringify(step.to)})?.click(); 1`);
      await sleep(3000);
      const shows = await page.evaluate(`performance.getEntriesByName('kaava:project').map((e) => ({ ms: +e.duration.toFixed(1), ...e.detail }))`);
      const current = await page.evaluate(`document.querySelector('#sidebar [data-project][aria-current="true"] .name, #sidebar [data-project].current .name')?.textContent ?? null`);
      result.switches.push({ ...step, current, shows });
      (M[`K4.${step.case}`] ??= []).push(shows.length > 0 ? shows[0].ms : Number.NaN);
    }
  } else if (kase === 'storm' || kase === 'stormheld' || kase === 'stormq') {
    // K5: 20 sessions in 10 projects. storm: Claude sessions changing state 10 times a second
    // (kaava-loadgen claude-storm), stormheld: each state held 332 ms (past the supervisor's 300 ms
    // settle), stormq: the same output with no signals (claude-like in shells). Over the sample:
    // the chrome's publishes and the terminal fits (kaava:render, kaava:fit), the state changes
    // the tab buttons showed, and the UI's CPU.
    result.rows = await page.evaluate(`document.querySelectorAll('#sidebar [data-project]').length`);
    await page.evaluate(`(() => { window.__uiPerfStates = 0; const o = new MutationObserver((ms) => { for (const m of ms) if (m.attributeName === 'data-state') window.__uiPerfStates++; }); o.observe(document.querySelector('#tabs'), { subtree: true, attributes: true, attributeFilter: ['data-state'] }); window.__uiPerfStateObs = o; return 1; })()`);
    const marks0 = await page.evaluate(MARK_COUNTS);
    if (f.profile) {
      await page.call('Profiler.enable');
      await page.call('Profiler.setSamplingInterval', { interval: 1000 });
      await page.call('Profiler.start');
    }
    const t0 = await processTimes(f.port).catch(() => null);
    const at0 = performance.now();
    // And over 10 s in its middle: animation frames, style recalcs, layouts, task time.
    const [s, mid] = await Promise.all([sample(kase, seconds), (async () => { await sleep(Math.max(0, (seconds - 10) / 2) * 1000); return window10s(page, 10); })()]);
    result.window = mid;
    for (const k of ['raf', 'RecalcStyleCount', 'LayoutCount', 'TaskDuration']) if (typeof mid[k] === 'number') M[`K5.${kase}.${k}`] = mid[k];
    const elapsed = (performance.now() - at0) / 1000;
    const t1 = await processTimes(f.port).catch(() => null);
    const marks1 = await page.evaluate(MARK_COUNTS);
    const states = await page.evaluate('window.__uiPerfStates');
    if (f.profile) writeFileSync(f.profile, JSON.stringify((await page.call('Profiler.stop')).profile));
    if (f.trace) result.trace = await trace(page, f.trace, Number(f['trace-seconds'] ?? 5));
    result.sample = s;
    if (t0 && t1) M[`K5.${kase}.uiCdp`] = +Object.keys(t1).reduce((a, k) => a + (100 * (t1[k] - (t0[k] ?? 0))) / elapsed, 0).toFixed(2);
    M[`K5.${kase}.ui`] = group(s, 'UI')?.cpuPct;
    M[`K5.${kase}.supervisor`] = group(s, 'Supervisor')?.cpuPct;
    M[`K5.${kase}.rendersPerSecond`] = +(((marks1['kaava:render'] ?? 0) - (marks0['kaava:render'] ?? 0)) / elapsed).toFixed(2);
    M[`K5.${kase}.fits`] = (marks1['kaava:fit'] ?? 0) - (marks0['kaava:fit'] ?? 0);
    M[`K5.${kase}.stateChangesPerSecond`] = +(states / elapsed).toFixed(2);
    M[`K5.${kase}.projects`] = result.rows;
    result.tabStates = await page.evaluate(`[...document.querySelectorAll('#tabs button.tab')].map((b) => b.dataset.state ?? '')`);
  } else if (kase === 'reviewlag') {
    // The review plan's V6, light: review's load (a turn ending every 60 s, each stand-in on files
    // of its own in the 2 worktrees). Each probe waits for a card that offers its review (a Done
    // Claude tab: "Review …"), clicks it, and times in the page from the click to the review's
    // sections drawn (a frame after); then closes it. The first opens the chunk (cold); a card
    // reviewed before is the cached path.
    const PROBE = `(async () => {
      const b = [...document.querySelectorAll('.rail .card-open[aria-expanded="false"]')].find((x) => (x.getAttribute('aria-label') ?? '').startsWith('Review '));
      if (!b) return null;
      const id = b.closest('[data-session-card]')?.getAttribute('data-session-card');
      const t0 = performance.now();
      b.click();
      const drawn = () => document.querySelector('.review .rv-sec[data-sec="changes"]') !== null;
      if (!drawn()) await new Promise((ok) => { const o = new MutationObserver(() => { if (drawn()) { o.disconnect(); ok(); } }); o.observe(document.body, { subtree: true, childList: true }); setTimeout(() => { o.disconnect(); ok(); }, 5000); });
      await new Promise((ok) => requestAnimationFrame(() => ok()));
      const ms = drawn() ? +(performance.now() - t0).toFixed(1) : null;
      document.querySelector('.rail .card-open[aria-expanded="true"]')?.click();
      return { id, ms };
    })()`;
    result.probes = [];
    const seen = new Set();
    const end = Date.now() + Number(f.seconds ?? 60) * 1000 + 90_000;
    while (result.probes.length < Number(f.probes ?? 5) && Date.now() < end) {
      const p = await page.evaluate(PROBE);
      if (!p) {
        await sleep(200);
        continue;
      }
      const kind = seen.has(p.id) ? 'cachedMs' : result.probes.length === 0 ? 'coldMs' : 'firstMs';
      seen.add(p.id);
      result.probes.push({ ...p, kind });
      (M[`V6.${kind}`] ??= []).push(p.ms ?? Number.NaN);
      await sleep(1500);
    }
    if (result.probes.length === 0) throw new Error('no card offered its review: no stand-in ended a turn');
  } else if (kase === 'buildmap') {
    // The controller plan's C6 and C7: one shell in a project whose docs\BUILD-PLAN.json has 4
    // phases of 10 tasks (buildPlanJson). C6: from the chip's click to the 40 cards drawn (a frame
    // after), the first open (its chunk loaded then) and again once closed; the sheet's DOM. C7:
    // the file saved with task 1.1's state flipped, to that card's state words changed (a frame
    // after), each probe.
    const file = f['plan-file'];
    if (!file) throw new Error('buildmap needs --plan-file');
    const cards = 40;
    const chip = await waitFor(page, `document.querySelector('[data-plan-chip=""]') !== null`, (v) => v, 30_000);
    if (!chip) throw new Error(`no plan chip: ${await page.evaluate(`document.querySelector('[data-plan-chip]')?.outerHTML ?? 'none'`)}`);
    const OPEN = `(async () => {
      const t0 = performance.now();
      document.querySelector('[data-plan-chip=""]').click();
      const drawn = () => document.querySelectorAll('.bm-card').length >= ${cards};
      if (!drawn()) await new Promise((ok) => { const o = new MutationObserver(() => { if (drawn()) { o.disconnect(); ok(); } }); o.observe(document.body, { subtree: true, childList: true }); });
      await new Promise((ok) => requestAnimationFrame(() => ok()));
      return +(performance.now() - t0).toFixed(1);
    })()`;
    const CLOSE = `(() => { document.querySelector('[aria-label="Close the Build Map"]')?.click(); return document.querySelectorAll('.bm-card').length; })()`;
    M['C6.firstOpenMs'] = await page.evaluate(OPEN);
    await page.evaluate(CLOSE);
    await sleep(1500);
    M['C6.openMs'] = await page.evaluate(OPEN);
    // The sheet's nodes: the page's with it, less the page's without it (named first, then read).
    const sheetId = await page.evaluate(`(() => { const s = document.querySelector('.bm-sheet'); if (s && !s.id) s.id = 'ui-perf-bm-sheet'; return s?.id ?? null; })()`);
    const { root } = await page.call('DOM.getDocument', { depth: -1, pierce: true });
    if (sheetId) M['C6.sheetNodes'] = countNodes(root) - countNodes(root, sheetId);
    const card = `document.querySelector('.bm-card[data-task="1.1"] .bm-state')?.textContent ?? null`;
    await page.evaluate(`(() => {
      const w = { events: [], last: undefined };
      window.__uiPerfWatch = w;
      const look = () => { const v = ${card}; if (v !== w.last) { w.last = v; requestAnimationFrame(() => w.events.push({ t: Date.now(), v })); } };
      look();
      new MutationObserver(look).observe(document.querySelector('.bm-sheet'), { subtree: true, childList: true, characterData: true });
      return 1;
    })()`);
    result.probes = [];
    for (let k = 1; k <= Number(f.probes ?? 5); k++) {
      const before = await page.evaluate(card);
      const t0 = Date.now();
      writeFileSync(file, buildPlanJson({ flip: k }));
      let ms = null;
      for (const end = Date.now() + 10_000; Date.now() < end && ms === null; await sleep(100)) ms = latencyFrom(await page.evaluate('window.__uiPerfWatch.events'), t0, (v) => v !== before);
      result.probes.push({ k, before, ms });
      (M['C7.savedToBoardMs'] ??= []).push(ms ?? Number.NaN);
      await sleep(2000);
    }
    result.cards = await page.evaluate(`document.querySelectorAll('.bm-card').length`);
  } else if (kase === 'radarlag' || kase === 'usagelag') {
    // The latency probes, on a load whose own lines change nothing watched (radarlag: edits' load,
    // each stand-in on files of its own, no banner; usagelag: spy's, no usage records). The harness
    // writes a line into a stand-in's lead transcript (probeRecord) and the page notes, a frame
    // after each change, the wall clock and what it watches (WATCH): the tabs saying Collision, or
    // the usage meter's words. ms from the write to the first change (latencyFrom), each probe.
    const claude = f['claude-dir'];
    if (!claude) throw new Error(`${kase} needs --claude-dir (the stand-ins' Claude folder)`);
    const projects = path.join(claude, 'projects');
    const listing = () => readdirSync(projects).map((name) => ({ name, files: readdirSync(path.join(projects, name)) }));
    let pair = null;
    for (const end = Date.now() + 60_000; Date.now() < end && !(pair = probePair(listing())); ) await sleep(1000);
    if (!pair) throw new Error(`no two stand-ins' transcripts in one folder of ${projects}`);
    const lead = (name) => path.join(projects, pair.folder, name);
    const first = (name) => JSON.parse(readFileSync(lead(name), 'utf8').split('\n')[0]);
    const [A, B] = [first(pair.a), first(pair.b)].map((r) => ({ conv: r.sessionId, cwd: r.cwd }));
    const watch = kase === 'radarlag' ? `document.querySelectorAll('#tabs button.tab[data-collision]').length` : `document.querySelector('[data-opens="usage"] .t')?.textContent ?? null`;
    await page.evaluate(`(() => {
      const w = { events: [], last: undefined };
      window.__uiPerfWatch = w;
      const look = () => { const v = ${watch}; if (v !== w.last) { w.last = v; requestAnimationFrame(() => w.events.push({ t: Date.now(), v })); } };
      look();
      new MutationObserver(look).observe(document.body, { subtree: true, childList: true, characterData: true, attributes: true, attributeFilter: ['data-collision'] });
      return 1;
    })()`);
    const events = () => page.evaluate('window.__uiPerfWatch.events');
    const until = async (t0, ok, ms) => {
      for (const end = Date.now() + ms; Date.now() < end; await sleep(100)) {
        const lag = latencyFrom(await events(), t0, ok);
        if (lag !== null) return lag;
      }
      return null;
    };
    const probes = Number(f.probes ?? 5);
    const tag = (k, n) => Number(f.round ?? 1) * 1000 + k * 10 + n;
    result.probes = [];
    await sleep(5000);
    if (kase === 'radarlag') {
      // X3: session A edits a new file of its worktree (written: an untracked file is dirty, so the
      // radar keeps it); 3 s later B edits it: from B's line to the tabs saying Collision. Then the
      // file goes (clean again): from its delete to the tabs no longer saying it.
      for (let k = 0; k < probes; k++) {
        const file = path.join(A.cwd, 'probe', `p${f.round ?? 1}-${k}.ts`);
        mkdirSync(path.dirname(file), { recursive: true });
        appendFileSync(lead(pair.a), probeRecord('edit', { ...A, file, tag: tag(k, 1) }) + '\n');
        writeFileSync(file, `// probe ${k}\n`);
        appendFileSync(lead(pair.a), probeRecord('result', { ...A, tag: tag(k, 1) }) + '\n');
        await sleep(3000);
        const before = (await page.evaluate(watch)) ?? 0;
        const t0 = Date.now();
        appendFileSync(lead(pair.b), probeRecord('edit', { ...B, file, tag: tag(k, 2) }) + '\n');
        appendFileSync(file, '// and B\n');
        appendFileSync(lead(pair.b), probeRecord('result', { ...B, tag: tag(k, 2) }) + '\n');
        const bannerMs = await until(t0, (v) => v > before, 10_000);
        await sleep(2000);
        const up = (await page.evaluate(watch)) ?? 0;
        const t1 = Date.now();
        unlinkSync(file);
        const clearMs = await until(t1, (v) => v < up, 15_000);
        result.probes.push({ file, before, up, bannerMs, clearMs });
        (M['X3.bannerMs'] ??= []).push(bannerMs ?? Number.NaN);
        (M['X3.clearMs'] ??= []).push(clearMs ?? Number.NaN);
        await sleep(3000);
      }
    } else {
      // U7: a usage line in a linked tab's transcript (the Spy's tail hands it over), then one in
      // another terminal's (the projects watch, 2 s coalescing): from the line to the meter's words
      // changing.
      const other = path.join(projects, 'C--other-probe');
      mkdirSync(other, { recursive: true });
      const otherFile = path.join(other, `00000000-0000-4000-8000-${String(Number(f.round ?? 1)).padStart(12, '0')}.jsonl`);
      for (let k = 0; k < probes; k++) {
        for (const [name, file, who] of [['linkedMs', lead(pair.a), A], ['otherMs', otherFile, { conv: '00000000-0000-4000-8000-0000000000ff', cwd: 'C:\\other\\probe' }]]) {
          const before = await page.evaluate(watch);
          const t0 = Date.now();
          appendFileSync(file, probeRecord('usage', { ...who, tag: tag(k, name === 'linkedMs' ? 1 : 2), tokens: 200_000 }) + '\n');
          const ms = await until(t0, (v) => v !== before, 10_000);
          result.probes.push({ name, before, ms });
          (M[`U7.${name}`] ??= []).push(ms ?? Number.NaN);
          await sleep(4000);
        }
      }
    }
    result.watched = await events();
  } else if (kase in COS_CASES) {
    // The Chief of Staff plan's CS5 (cosidle: a project whose plan has 12 tickets and 3 leads, none
    // reporting) and CS6 (cosrun: the same, its 3 stand-in leads appending a line a minute,
    // ui-perf.mjs cosleads). The Build Map opened on the plan chip shows the Graph view; its
    // kaava:cosgraph measures are CS8's first render and re-renders. cosidle: the page left
    // unfocused 10 s (frames, recalcs, layouts; 0 wanted), then ui-perf.ps1 counts the supervisor's
    // switches (Wake CS5). cosrun: the UI's and the supervisor's CPU with the board shown, then hidden;
    // cosbase, its baseline: the same with no lead reporting. cos60: CS8 at its 60 tickets, the
    // leads reporting every 10 s (each line a re-render). coslag: CS9's two probes (below). smart4,
    // smart40: SM1 (below).
    const gate = COS_CASES[kase];
    const chip = await waitFor(page, `document.querySelector('[data-plan-chip=""]') !== null`, (v) => v, 30_000);
    if (!chip) throw new Error(`no plan chip: ${await page.evaluate(`document.querySelector('[data-plan-chip]')?.outerHTML ?? 'none'`)}`);
    await page.evaluate(`(() => { document.querySelector('[data-plan-chip=""]').click(); return 1; })()`);
    result.graph = await waitFor(page, `document.querySelector('[data-graph]') !== null`, (v) => v, 30_000);
    if (!result.graph) throw new Error('no Graph view: the supervisor lists no cos feature, or the plan is not v2');
    await sleep(3000);
    const GRAPH = `performance.getEntriesByName('kaava:cosgraph').map((e) => ({ name: e.name, duration: e.duration, detail: e.detail }))`;
    const cg = cosGraphMeasures(await page.evaluate(GRAPH));
    if (cg) Object.assign(M, { 'CS8.firstMs': cg.firstMs, 'CS8.nodes': cg.nodes, 'CS8.tickets': cg.tickets });
    result.leads = await page.evaluate(`[...document.querySelectorAll('.cg-leads li[data-state]')].map((l) => l.dataset.state)`);
    if (kase === 'cosidle' || kase === 'cmidle') {
      await sleep(2000);
      const w = await window10s(page, 10);
      result.window = w;
      for (const k of ['raf', 'RecalcStyleCount', 'LayoutCount', 'TaskDuration']) if (typeof w[k] === 'number') M[`${gate}.ui.${k}`] = w[k];
      M[`${gate}.ui.renders`] = w.marks['kaava:render'] ?? 0;
      M[`${gate}.ui.graphRenders`] = w.marks['kaava:cosgraph'] ?? 0;
    } else if (kase === 'cos60') {
      // CS8 at its own size: the first render (above) of 60 tickets, then over `seconds` the
      // re-renders the leads' lines cause (one every 10 s each), every one's ms, and the graph's DOM.
      if (cg?.tickets != null && cg.tickets < 60) throw new Error(`the Graph view drew ${cg.tickets} tickets, not 60: the plan was not the 60-ticket one`);
      await sleep(seconds * 1000);
      const all = await page.evaluate(GRAPH);
      const again = cosGraphMeasures(all);
      if (again) Object.assign(M, { 'CS8.rerenders': again.rerenders, 'CS8.rerenderMaxMs': again.rerenderMaxMs });
      M['CS8.rerenderMs'] = all.slice(1).map((e) => +e.duration.toFixed(1));
      M['CS8.graphDom'] = await page.evaluate(`document.querySelector('[data-graph]')?.querySelectorAll('*').length ?? null`);
    } else if (kase === 'coslag') {
      // CS9, its two halves. The board: the harness appends a report line (cosProbeLine) to a lead's
      // report file, and the page notes, a frame after each change, the Graph view's text and its
      // kaava:cosgraph count: from the write to the board changed (≤ 1 s p95). The questions panel:
      // Mission Control's Chief of Staff… opens the sheet; the one stand-in (a turn ending every
      // 12 s) is picked as the lead and Fill the composer clicked (it fills Kaava's composer only:
      // nothing is sent or typed). Then, each probe, while the lead works, its transcript gets a reply
      // with a kaava-questions block (cosQuestionsText); from its turn end (the tab no longer
      // Working) to the panel showing that round (≤ 300 ms).
      const project = f['cos-project'];
      const claude = f['claude-dir'];
      if (!project || !claude) throw new Error('coslag needs --cos-project and --claude-dir');
      const probes = Number(f.probes ?? 5);
      const reports = path.join(project, ...COS_GOAL.split('/'), 'reports');
      const BOARD = `performance.getEntriesByName('kaava:cosgraph').length + '|' + (document.querySelector('[data-graph]')?.textContent ?? '')`;
      const board = await watchPage(page, BOARD, '__uiPerfBoard');
      await sleep(2000);
      result.board = [];
      for (let k = 0; k < probes; k++) {
        const lead = COS_LEADS[k % COS_LEADS.length];
        const before = await page.evaluate(BOARD);
        const t0 = Date.now();
        appendFileSync(path.join(reports, `${lead}.jsonl`), cosProbeLine(lead, k, t0));
        const ms = await board.until(t0, (v) => v !== before, 10_000);
        result.board.push({ lead, ms });
        (M['CS9.boardMs'] ??= []).push(ms ?? Number.NaN);
        await sleep(3000);
      }
      // The questions panel. The lead is the stand-in, never a new tab (that would start claude --worktree).
      if (!(await page.evaluate(`(() => { const b = document.querySelector('[data-mission]'); if (!b) return false; b.click(); return true; })()`))) throw new Error('no Mission Control button');
      const COS_BTN = `document.querySelector('button[title^="Chief of Staff:"]')`;
      if (!(await waitFor(page, `${COS_BTN} !== null`, (v) => v, 15_000))) throw new Error("no Chief of Staff… in Mission Control: the supervisor lists no cos feature, or the project's row is missing");
      await page.evaluate(`(() => { ${COS_BTN}.click(); return 1; })()`);
      if (!(await waitFor(page, `document.querySelector('.cos-sheet') !== null`, (v) => v, 15_000))) throw new Error('the Chief of Staff sheet did not open');
      const picked = await page.evaluate(`(() => {
        const s = document.querySelector('.cos-sheet');
        const goal = s.querySelector('input[aria-label="Goal"]');
        const lead = s.querySelector('select[aria-label="Lead"]');
        if (!goal || !lead) return { error: 'no Goal field or Lead picker' };
        goal.value = 'harness questions probe';
        goal.dispatchEvent(new Event('input', { bubbles: true }));
        const opt = [...lead.options].find((o) => o.value !== '0');
        if (!opt) return { error: 'no Claude tab offered as the lead' };
        lead.value = opt.value;
        lead.dispatchEvent(new Event('change', { bubbles: true }));
        return { lead: opt.value, words: opt.textContent };
      })()`);
      if (picked.error) throw new Error(`the Chief of Staff sheet: ${picked.error}`);
      result.lead = picked;
      await sleep(500);
      const filled = await page.evaluate(`(() => {
        const s = document.querySelector('.cos-sheet');
        if (s?.querySelector('select[aria-label="Lead"]')?.value !== ${JSON.stringify(picked.lead)}) return 'the lead pick did not hold';
        const b = [...s.querySelectorAll('button')].find((x) => x.textContent.trim() === 'Fill the composer');
        if (!b || b.disabled) return 'no Fill the composer button enabled';
        b.click();
        return 'ok';
      })()`);
      if (filled !== 'ok') throw new Error(`the Chief of Staff sheet: ${filled}`);
      const QUESTIONS = `document.querySelector('.cos-sheet section[aria-label="Questions"]')?.textContent ?? ''`;
      if (!(await waitFor(page, `document.querySelector('.cos-sheet section[aria-label="Questions"]') !== null`, (v) => v, 15_000))) throw new Error('no questions panel after Fill the composer');
      await sleep(1000);
      const projects = path.join(claude, 'projects');
      const listing = () => readdirSync(projects).map((name) => ({ name, files: readdirSync(path.join(projects, name)) }));
      let one = null;
      for (const end = Date.now() + 60_000; Date.now() < end && !(one = probeLead(listing())); ) await sleep(1000);
      if (!one) throw new Error(`no stand-in's transcript in ${projects}`);
      const file = path.join(projects, one.folder, one.a);
      const head = JSON.parse(readFileSync(file, 'utf8').split('\n')[0]);
      const who = { conv: head.sessionId, cwd: head.cwd };
      const TAB = `document.querySelector('#tabs button.tab')?.dataset.state ?? ''`;
      const tab = await watchPage(page, TAB, '__uiPerfLeadState');
      const panel = await watchPage(page, QUESTIONS, '__uiPerfPanel');
      result.panel = [];
      for (let k = 1; k <= probes; k++) {
        // While the lead works, so its next turn end comes after the block.
        if ((await waitFor(page, TAB, (v) => v === 'working', 30_000)) !== 'working') throw new Error('the lead never worked: its stand-in has no --turn-every');
        const t0 = Date.now();
        appendFileSync(file, probeRecord('questions', { ...who, tag: Number(f.round ?? 1) * 1000 + k, text: cosQuestionsText(k) }) + '\n');
        const endMs = await tab.until(t0, (v) => v !== 'working', 30_000);
        const shownMs = await panel.until(t0, (v) => v.includes(`Probe question ${k} of the harness`), 30_000);
        const ms = endMs !== null && shownMs !== null ? +(shownMs - endMs).toFixed(1) : null;
        result.panel.push({ k, endMs, shownMs, ms });
        (M['CS9.panelMs'] ??= []).push(ms ?? Number.NaN);
      }
    } else if (kase === 'smart4' || kase === 'smart40') {
      // SM1: 3 stand-in leads, each with 4 or 40 background subagents (kaava-loadgen --subagents: one
      // call a second among them, so only the count of spawns differs), each lead reporting a line a
      // minute that names its spawns in turn (cosleads --spawns). The Graph view shown: the UI's and
      // the supervisor's CPU over the sample (smart40 against smart4: the supervisor ≤ +0.05), then
      // the supervisor's messages to the page over 20 s (≤ 2 a second, terminal output aside);
      // ui-perf.ps1 then counts the supervisor's switches (Wake SM1).
      const s = await sample(kase, seconds);
      result.sample = s;
      M[`${gate}.ui`] = group(s, 'UI')?.cpuPct;
      M[`${gate}.supervisor`] = group(s, 'Supervisor')?.cpuPct;
      const msgs = await pageMessages(page, 20);
      result.messages = msgs;
      M[`${gate}.uiMsgsPerSec`] = msgs.perSecond;
      const claude = f['claude-dir'];
      if (claude) M[`${gate}.subagents`] = countSubagents(path.join(claude, 'projects'));
    } else {
      const half = Math.max(10, Math.round(seconds / 2));
      const shown = await sample(`${kase}-shown`, half);
      M[`${gate}.uiShown`] = group(shown, 'UI')?.cpuPct;
      M[`${gate}.supervisorShown`] = group(shown, 'Supervisor')?.cpuPct;
      const again = cosGraphMeasures(await page.evaluate(GRAPH));
      if (again) Object.assign(M, { 'CS8.rerenders': again.rerenders, 'CS8.rerenderMaxMs': again.rerenderMaxMs });
      await page.evaluate(`(() => { document.querySelector('[aria-label="Close the Build Map"]')?.click(); return 1; })()`);
      await sleep(2000);
      const hidden = await sample(`${kase}-hidden`, half);
      M[`${gate}.uiHidden`] = group(hidden, 'UI')?.cpuPct;
      M[`${gate}.supervisor`] = group(hidden, 'Supervisor')?.cpuPct;
      result.sample = { shown, hidden };
    }
  } else if (kase === 'acpidle') {
    // The ACP plan's AA2, its UI half: 8 fake ACP agents at Idle (ui-perf.mjs acp, before the desktop),
    // a shell shown; the page left unfocused 10 s (0 frames wanted). ui-perf.ps1 then counts the
    // supervisor's switches (Wake AA2).
    await sleep(5000);
    const w = await window10s(page, 10);
    result.window = w;
    for (const k of ['raf', 'RecalcStyleCount', 'LayoutCount', 'TaskDuration']) if (typeof w[k] === 'number') M[`AA2.ui.${k}`] = w[k];
    M['AA2.ui.renders'] = w.marks['kaava:render'] ?? 0;
  } else if (kase === 'runidle' || kase === 'idlebanner') {
    // The idle gates' UI half (K2's 0 frames): C13 (runidle: 8 stand-ins at their prompt, a playbook
    // run waiting at step 1 in the shown project, so its strip is shown) and X2 (idlebanner: the
    // same stand-ins after their colliding edits, a collision banner up and nothing changing). The
    // page left unfocused, as idle's second half: over 10 s, animation frames asked for, style
    // recalcs, layouts, task time, fits and renders. ui-perf.ps1 then counts the supervisor's
    // switches with no driver (switches --merge adds them to this run).
    const gate = kase === 'runidle' ? 'C13' : 'X2';
    if (kase === 'runidle') {
      result.runStrip = await waitFor(page, `document.querySelector('.run-strip') !== null`, (v) => v, 30_000);
      if (!result.runStrip) throw new Error('no run strip shown: the run stand-in did not start, so C13 measures nothing');
      result.runLine = await page.evaluate(`document.querySelector('.run-strip .rs-line')?.textContent ?? null`);
    } else {
      result.bannersDrawn = await waitFor(page, `document.querySelectorAll('.coll').length`, (n) => n > 0, 60_000);
      if (!result.bannersDrawn) throw new Error('no collision banner drawn: X2 measures nothing');
    }
    await sleep(5000);
    const w = await window10s(page, 10);
    result.window = w;
    for (const k of ['raf', 'RecalcStyleCount', 'LayoutCount', 'TaskDuration']) if (typeof w[k] === 'number') M[`${gate}.ui.${k}`] = w[k];
    M[`${gate}.ui.fits`] = w.marks['kaava:fit'] ?? 0;
    M[`${gate}.ui.renders`] = w.marks['kaava:render'] ?? 0;
    Object.assign(result, await page.evaluate(SHOWN_FACTS));
    M[`${gate}.banners`] = result.banners;
    M[`${gate}.working`] = result.tabStates.filter((s) => s === 'working').length;
  } else if (kase === 'reviewscrub') {
    // The review plan's V7: review's load (a turn ending every 60 s). A card that offers its review
    // is opened and its timeline strip read; then a scrub (End, then one event at a time with the
    // arrow keys, as the strip's slider takes them): from each keydown to the popover's step and
    // frame shown (its time the cursor's, its screen drawn or said to be missing, its git line not
    // "Reading…"), a frame after. With the supervisor's git spawns over the scrub (KAAVA_GIT_STATS).
    result.card = await waitFor(page, OPEN_REVIEW, (v) => v !== null, 150_000);
    if (!result.card) throw new Error('no card offered its review: no stand-in ended a turn');
    result.events = await waitFor(page, `Number(document.querySelector('.tl-strip')?.getAttribute('aria-valuemax') ?? -1) + 1`, (n) => n >= 3, 30_000);
    if (result.events < 3) throw new Error(`the timeline strip has ${result.events} events: nothing to scrub`);
    await sleep(2000);
    const shown = `(s) => { const pop = document.querySelector('.tl-pop'); if (!pop) return false; const word = pop.querySelector('.pk-head .word')?.textContent ?? '\\u0000'; return (s.getAttribute('aria-valuetext') ?? '').endsWith(word) && !pop.querySelector('[aria-label$="waiting for its screen"]') && !/Reading/.test(pop.querySelector('.tl-git')?.textContent ?? 'Reading'); }`;
    const sc = await scrub(page, '.tl-strip', shown, Number(f.probes ?? 20));
    result.scrub = sc.steps;
    M['V7.scrubMs'] = sc.steps.map((x) => x.ms ?? Number.NaN);
    const spawns = gitSpawnsBetween(supervisorLog(f.state), sc.from, sc.to);
    result.gitSpawns = spawns;
    M['V7.gitSpawns'] = spawns.n;
    M['V7.slots'] = await page.evaluate(`document.querySelectorAll('.tl-strip .tl-g').length`);
  } else if (kase === 'reviewbig') {
    // The review plan's V6 at its own fixture: one stand-in at its prompt (its one turn ended, so its
    // card offers its review and its transcript no longer grows), its transcript 64 MiB, its folder
    // review_load.py's large repository (50 000 files, 200 dirty). Each probe clicks the card, times
    // in the page from the click to the review's shell (`.review`) and to its sections drawn (a
    // frame after), then closes it; the first is cold, the rest the cached path. The git spawns of
    // each probe (KAAVA_GIT_STATS): the gate's "4 git spawns" cold, none cached.
    const PROBE = `(async () => {
      const b = [...document.querySelectorAll('.rail .card-open[aria-expanded="false"]')].find((x) => (x.getAttribute('aria-label') ?? '').startsWith('Review '));
      if (!b) return null;
      const t0 = performance.now();
      let shell = null;
      b.click();
      const drawn = () => { if (shell === null && document.querySelector('.review')) shell = +(performance.now() - t0).toFixed(1); return document.querySelector('.review .rv-sec[data-sec="changes"]') !== null; };
      if (!drawn()) await new Promise((ok) => { const o = new MutationObserver(() => { if (drawn()) { o.disconnect(); ok(); } }); o.observe(document.body, { subtree: true, childList: true }); setTimeout(() => { o.disconnect(); ok(); }, 15000); });
      await new Promise((ok) => requestAnimationFrame(() => ok()));
      const ms = drawn() ? +(performance.now() - t0).toFixed(1) : null;
      const files = document.querySelectorAll('.review .rv-sec[data-sec="changes"] li').length;
      document.querySelector('.rail .card-open[aria-expanded="true"]')?.click();
      return { ms, shell, files };
    })()`;
    // The load's tab 1 is a shell (its Spec 'idle,claude-session:1'), shown, so the stand-in's turn
    // end lands in a tab not shown: Done, not Idle (a turn end seen in the shown tab is seen), and
    // its card offers its review (ReviewSlot reviewable). Tab 1 clicked again, in case.
    await page.evaluate(`document.querySelectorAll('#tabs button.tab')[0]?.click(); 1`);
    const ready = await waitFor(page, `[...document.querySelectorAll('.rail .card-open[aria-expanded="false"]')].some((x) => (x.getAttribute('aria-label') ?? '').startsWith('Review '))`, (v) => v, 180_000);
    result.tabStates = await page.evaluate(`[...document.querySelectorAll('#tabs button.tab')].map((b) => b.dataset.state ?? '')`);
    if (!ready) throw new Error(`the stand-in's card never offered its review (tab states ${JSON.stringify(result.tabStates)})`);
    await sleep(3000);
    result.probes = [];
    for (let k = 0; k < Number(f.probes ?? 5); k++) {
      const t0 = Date.now();
      const p = await page.evaluate(PROBE);
      if (!p) throw new Error('the card no longer offers its review');
      await sleep(1500);
      const spawns = gitSpawnsBetween(supervisorLog(f.state), t0, Date.now());
      const kind = k === 0 ? 'cold' : 'cached';
      result.probes.push({ kind, ...p, gitSpawns: spawns });
      (M[`V6.${kind}Ms`] ??= []).push(p.ms ?? Number.NaN);
      (M[`V6.${kind}ShellMs`] ??= []).push(p.shell ?? Number.NaN);
      (M[`V6.${kind}GitSpawns`] ??= []).push(spawns.n);
      await sleep(1500);
    }
  } else if (kase === 'peekgrid') {
    // The Spy plan's A8, the grid's half: whole's load with the shown project's preview grid on (the
    // tab row's Previews: 3 tiles of its other terminals at 2 fps). The UI's CPU over the sample with
    // the grid open (compare with whole's K1.ui, the same load without it: ≤ +0.5), then each tile's
    // frames a second over 10 s (the Network domain on only then), then the grid closed and 10 s more
    // (0 frames).
    const on = await page.evaluate(`(() => { const b = document.querySelector('.previews-btn'); if (!b) return null; if (b.getAttribute('aria-pressed') !== 'true') b.click(); return true; })()`);
    if (!on) throw new Error('no Previews button: this build has no preview grid');
    result.tiles = await waitFor(page, `document.querySelectorAll('.pk-grid .pk-tile').length`, (n) => n >= 3, 20_000);
    if (result.tiles < 3) throw new Error(`the grid shows ${result.tiles} tiles, not 3`);
    await sleep(5000);
    const t0 = await processTimes(f.port).catch(() => null);
    const at0 = performance.now();
    const [s, mid] = await Promise.all([sample(kase, seconds), (async () => { await sleep(Math.max(0, (seconds - 10) / 2) * 1000); return window10s(page, 10); })()]);
    const t1 = await processTimes(f.port).catch(() => null);
    const elapsed = (performance.now() - at0) / 1000;
    result.sample = s;
    result.window = mid;
    M['A8g.ui'] = group(s, 'UI')?.cpuPct;
    M['A8g.supervisor'] = group(s, 'Supervisor')?.cpuPct;
    if (t0 && t1) {
      result.processCpuPct = Object.fromEntries(Object.keys(t1).map((k) => [k, +((100 * (t1[k] - (t0[k] ?? 0))) / elapsed).toFixed(2)]));
      M['A8g.uiCdp'] = +Object.values(result.processCpuPct).reduce((a, x) => a + x, 0).toFixed(2);
    }
    if (f.trace) result.trace = await trace(page, f.trace, Number(f['trace-seconds'] ?? 5));
    const count = peekFrames(page);
    const open = await count(10);
    result.tileIds = await page.evaluate(`[...document.querySelectorAll('.pk-grid .pk-tile')].map((t) => t.getAttribute('data-tile'))`);
    result.framesOpen = open;
    const fps = result.tileIds.map((id) => (open.bySession[id] ?? 0) / 10);
    M['A8g.tileFpsMax'] = fps.length > 0 ? Math.max(...fps) : Number.NaN;
    M['A8g.tileFpsMin'] = fps.length > 0 ? Math.min(...fps) : Number.NaN;
    M['A8g.tiles'] = result.tileIds.length;
    await page.evaluate(`document.querySelector('.previews-btn')?.click(); 1`);
    await sleep(2000);
    result.tilesAfterClose = await page.evaluate(`document.querySelectorAll('.pk-grid .pk-tile').length`);
    result.framesClosed = await count(10);
    M['A8g.framesAfterClose'] = result.framesClosed.total;
  } else if (kase === 'statuslag') {
    // The forecaster's U7, its status-line half: usagelag's load; each probe runs the bin's own
    // kaava-statusline.exe as Claude Code would run it (Claude's status-line JSON on stdin, made-up
    // values) with --dir the scratch supervisor's samples folder, the 5-hour window at a new percent
    // each time; from the command's start (its own run, U8's ≤ 15 ms, included) to the usage meter's
    // words changing (a frame after).
    const exe = path.join(f.bindir ?? '', 'kaava-statusline.exe');
    if (!f.bindir || !existsSync(exe)) throw new Error(`no kaava-statusline.exe in the bin (${f.bindir}): a build without the status-line half`);
    const dir = path.join(f.state, 'usage', 'statusline');
    const { events, until } = await watchPage(page, `document.querySelector('[data-opens="usage"] .t')?.textContent ?? null`, '__uiPerfStatus');
    await sleep(5000);
    result.probes = [];
    const session = `probe-statusline-${Number(f.round ?? 1)}`;
    const resetsAt = Math.floor(Date.now() / 1000) + 3 * 3600;
    for (let k = 0; k < Number(f.probes ?? 5); k++) {
      const before = await page.evaluate(`document.querySelector('[data-opens="usage"] .t')?.textContent ?? null`);
      const pct = 12 + 9 * k;
      const t0 = Date.now();
      const r = spawnSync(exe, ['--dir', dir], { input: statuslineInput({ session, pct, resetsAt }), windowsHide: true });
      const ms = await until(t0, (v) => v !== before, 10_000);
      result.probes.push({ pct, before, ms, exit: r.status });
      (M['U7.statuslineMs'] ??= []).push(ms ?? Number.NaN);
      await sleep(3000);
    }
    result.watched = await events();
  } else if (kase === 'plantimeline') {
    // The controller plan's C17: one shell in a project whose docs\BUILD-PLAN.json has 50 git versions
    // (plan_load.py). From the plan chip's click to the Build Map's timeline strip drawn with every
    // version (a frame after): the first open cold (the history read; the Build Map chunk loaded
    // then too), the next 4 cached. Then a scrub across the strip (End, then one event at a time):
    // from each keydown to the board of that point drawn (its 40 cards), with the supervisor's git
    // spawns over the scrub (KAAVA_GIT_STATS: 0 wanted) and the strip's glyphs (≤ 120 slots).
    const versions = Number(f.versions ?? 50);
    const chip = await waitFor(page, `document.querySelector('[data-plan-chip=""]') !== null`, (v) => v, 30_000);
    if (!chip) throw new Error(`no plan chip: ${await page.evaluate(`document.querySelector('[data-plan-chip]')?.outerHTML ?? 'none'`)}`);
    const OPEN = `(async () => {
      const t0 = performance.now();
      document.querySelector('[data-plan-chip=""]').click();
      const s = () => document.querySelector('.bm-tl-strip');
      const drawn = () => s() !== null && s().querySelectorAll('.bm-tl-g').length > 0 && Number(s().getAttribute('aria-valuemax')) + 1 >= ${versions};
      if (!drawn()) await new Promise((ok) => { const o = new MutationObserver(() => { if (drawn()) { o.disconnect(); ok(); } }); o.observe(document.body, { subtree: true, childList: true, attributes: true }); setTimeout(() => { o.disconnect(); ok(); }, 10000); });
      await new Promise((ok) => requestAnimationFrame(() => ok()));
      return drawn() ? +(performance.now() - t0).toFixed(1) : null;
    })()`;
    const CLOSE = `(() => { document.querySelector('[aria-label="Close the Build Map"]')?.click(); return document.querySelectorAll('.bm-card').length; })()`;
    M['C17.coldMs'] = (await page.evaluate(OPEN)) ?? Number.NaN;
    for (let k = 0; k < 4; k++) {
      await page.evaluate(CLOSE);
      await sleep(1500);
      (M['C17.cachedMs'] ??= []).push((await page.evaluate(OPEN)) ?? Number.NaN);
    }
    await sleep(1000);
    result.events = await page.evaluate(`Number(document.querySelector('.bm-tl-strip')?.getAttribute('aria-valuemax') ?? -1) + 1`);
    M['C17.events'] = result.events;
    M['C17.slots'] = await page.evaluate(`document.querySelectorAll('.bm-tl-strip .bm-tl-g').length`);
    const shown = `() => document.querySelectorAll('.bm-card').length >= 40`;
    const sc = await scrub(page, '.bm-tl-strip', shown, Number(f.probes ?? 20));
    result.scrub = sc.steps;
    M['C17.scrubMs'] = sc.steps.map((x) => x.ms ?? Number.NaN);
    const spawns = gitSpawnsBetween(supervisorLog(f.state), sc.from, sc.to);
    result.gitSpawns = spawns;
    M['C17.scrubGitSpawns'] = spawns.n;
  } else if (kase === 'idle') {
    // Focused: the window is never brought to the front (the user works in other windows on this
    // PC, and their keys would land in it); CDP's focus emulation makes the page focused instead,
    // and the shown terminal's textarea is focused, so its caret blinks as it would.
    await page.call('Emulation.setFocusEmulationEnabled', { enabled: true });
    await page.evaluate(`document.querySelector('.pane.active textarea')?.focus(); 1`);
    await sleep(5000);
    result.focusedPage = await page.evaluate(PAGE_FACTS);
    const [fs, fw] = await Promise.all([sample('focused', seconds), (async () => { await sleep(Math.max(0, (seconds - 10) / 2) * 1000); return window10s(page, 10); })()]);
    await page.call('Emulation.setFocusEmulationEnabled', { enabled: false });
    await page.evaluate(`document.activeElement?.blur?.(); 1`);
    await sleep(5000);
    result.unfocusedPage = await page.evaluate(PAGE_FACTS);
    const [us, uw] = await Promise.all([sample('unfocused', seconds), (async () => { await sleep(Math.max(0, (seconds - 10) / 2) * 1000); return window10s(page, 10); })()]);
    result.focused = { cpu: group(fs, 'UI')?.cpuPct, window: fw };
    result.unfocused = { cpu: group(us, 'UI')?.cpuPct, window: uw };
    M['K2.focused.ui'] = group(fs, 'UI')?.cpuPct;
    M['K2.unfocused.ui'] = group(us, 'UI')?.cpuPct;
    for (const [k, v] of Object.entries(fw)) if (typeof v === 'number') M[`K2.focused.${k}`] = v;
    for (const [k, v] of Object.entries(uw)) if (typeof v === 'number') M[`K2.unfocused.${k}`] = v;
    M['K2.unfocused.fits'] = uw.marks['kaava:fit'] ?? 0;
    M['K2.unfocused.renders'] = uw.marks['kaava:render'] ?? 0;
  } else if (kase === 'shots') {
    // The page as it starts (its first project current), then each project row clicked in turn
    // (from the last), each after the status view has settled.
    const dir = f.shots;
    if (!dir) throw new Error('shots needs --shots DIR');
    mkdirSync(dir, { recursive: true });
    await sleep(seconds * 1000);
    const shot = async (name) => {
      const { data } = await page.call('Page.captureScreenshot', { format: 'png' });
      writeFileSync(path.join(dir, `${name}.png`), Buffer.from(data, 'base64'));
      (result.shots ??= []).push(name);
    };
    await shot('1-start');
    const rows = await page.evaluate(`[...document.querySelectorAll('#sidebar [data-project]')].map((r) => r.querySelector('.name')?.textContent ?? '')`);
    for (let i = rows.length - 1; i >= 0; i--) {
      await page.evaluate(`document.querySelectorAll('#sidebar [data-project]')[${i}].click(); 1`);
      await sleep(1500);
      await shot(`${rows.length - i + 1}-project-${rows[i].replace(/[^\w-]+/g, '_')}`);
    }
    if (f['shots-queue']) {
      await page.evaluate(`document.querySelector('#topbar .bell')?.click(); 1`);
      await sleep(800);
      await shot(`${rows.length + 2}-queue`);
    }
    // --shots-look: Kaava's own title bar (cropped), the Customize menu, and the light theme (plan
    // Tasks 10 and 11). Esc closes a popover; the theme button flips the theme (stored only in the
    // run's own WebView2 profile).
    if (f['shots-look']) {
      const esc = `document.activeElement?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); 1`;
      await page.evaluate(esc);
      await sleep(400);
      const { data } = await page.call('Page.captureScreenshot', { format: 'png', clip: { x: 0, y: 0, width: result.page.inner[0], height: 48, scale: 1 } });
      writeFileSync(path.join(dir, 'look-titlebar.png'), Buffer.from(data, 'base64'));
      (result.shots ??= []).push('look-titlebar');
      await page.evaluate(`document.querySelector('#header [data-opens="customize"]')?.click(); 1`);
      await sleep(600);
      await shot('look-customize');
      await page.evaluate(esc);
      await sleep(300);
      await page.evaluate(`document.querySelector('#topbar [data-theme-toggle]')?.click(); 1`);
      await sleep(800);
      await shot('look-light');
      await page.evaluate(`document.querySelector('#header [data-opens="customize"]')?.click(); 1`);
      await sleep(600);
      await shot('look-light-customize');
    }
    result.rows = rows;
  } else if (kase === 'whole' || kase === 'typical' || kase === 'signals' || kase in SPY_CASES || kase in SPLIT_CASES || kase === 'floodone') {
    if (kase === 'floodone') {
      // The split gate's one-tab case for splitf's sessions: the flood shown alone.
      await page.evaluate(`document.querySelectorAll('#tabs button.tab')[8].click(); 1`);
      await sleep(Number(f['split-settle'] ?? 10) * 1000 + 6000);
    }
    if (kase in SPLIT_CASES) {
      // The split gate (plan Task 15, and the multi-pane layouts): the tab shown first, then the
      // arrangement from Split ▾: the next tabs go into the other panes, resumed, each show timed
      // as kaava:switch. The *f cases start where the flood is the last pane's. Then a settle, and
      // the sample as whole's.
      const { row, first, on } = SPLIT_CASES[kase];
      await page.evaluate(`document.querySelectorAll('#tabs button.tab')[${first}].click(); 1`);
      await sleep(3000);
      await page.evaluate(`performance.clearMeasures('kaava:switch'); 1`);
      // --trace and --profile: the show itself too (<run>.show.trace.json, <run>.show.cpuprofile).
      const showTrace = f.trace ? await traceStart(page) : null;
      if (f.profile) {
        await page.call('Profiler.enable');
        await page.call('Profiler.setSamplingInterval', { interval: 100 });
        await page.call('Profiler.start');
      }
      // The menu renders on the next frame: open it, then pick its row.
      await page.evaluate(`document.querySelector('#tab-actions .split-btn')?.click(); 1`);
      await sleep(500);
      await page.evaluate(`[...document.querySelectorAll('#overlays [role="menuitemradio"]')].find((b) => b.textContent.startsWith(${JSON.stringify(row)}))?.click(); 1`);
      await sleep(500);
      result.split = await page.evaluate(`({ on: document.querySelector('#panes')?.dataset.split ?? null, panes: [...document.querySelectorAll('#paneheads .cell')].map((c) => c.getAttribute('aria-label')) })`);
      if (result.split.on !== on) throw new Error(`the split did not open (${on}: ${result.split.on})`);
      await sleep(3000);
      if (f.profile) writeFileSync(f.profile.replace(/\.cpuprofile$/, '.show.cpuprofile'), JSON.stringify((await page.call('Profiler.stop')).profile));
      if (showTrace) writeFileSync(f.trace.replace(/\.trace\.json$/, '.show.trace.json'), JSON.stringify({ traceEvents: (await showTrace()).events }));
      const shows = await page.evaluate(`performance.getEntriesByName('kaava:switch').map((e) => ({ ms: +e.duration.toFixed(1), ...e.detail }))`);
      result.splitShows = shows;
      // With more than one pane resumed: the slowest of their shows.
      M[`K3.${kase}`] = shows.length > 0 ? Math.max(...shows.map((s) => s.ms)) : Number.NaN;
      await sleep(Number(f['split-settle'] ?? 10) * 1000);
    }
    // reviewcard (V1 with a card open): the first card that offers its review opened before the
    // sample, its review drawn, and kept open and live through it (its stand-in works on).
    if (kase === 'reviewcard') {
      result.card = await waitFor(page, OPEN_REVIEW, (v) => v !== null, 150_000);
      if (!result.card) throw new Error('no card offered its review: no stand-in ended a turn');
      result.reviewDrawn = await waitFor(page, `document.querySelector('.review .rv-sec[data-sec="changes"]') !== null`, (v) => v, 15_000);
      await sleep(5000);
    }
    // C14's cases: the run strip as the case needs it (RUN_STRIP: shown, hidden, or no run at all).
    if (kase in RUN_STRIP) {
      const want = RUN_STRIP[kase];
      result.runStrip = await waitFor(page, `document.querySelector('.run-strip') !== null`, (v) => want === null || v === want, want ? 30_000 : 5000);
      if (want !== null && result.runStrip !== want) throw new Error(`the run strip is ${result.runStrip ? 'shown' : 'not shown'}; ${kase} needs it ${want ? 'shown' : 'hidden'}`);
    }
    // collide: the banners up before the sample (the load's first pass makes them within seconds).
    if (kase === 'collide') result.bannersBefore = await waitFor(page, `document.querySelectorAll('.coll').length`, (n) => n > 0, 60_000);
    const marks0 = kase === 'signals' || kase in SPY_CASES ? await page.evaluate(MARK_COUNTS) : null;
    // The Spy's cases: how often a rail card changed its size over the sample (each change moves
    // every card under it, so the rail is laid out and repainted whole), from a ResizeObserver on the cards.
    if (kase in SPY_CASES) await page.evaluate(CARD_RESIZES);
    // And the collision strips that came and went over it (a banner that flashes is a refit each way).
    if (kase in SPY_CASES) await page.evaluate(STRIP_FLASHES);
    // --profile FILE: the page's JavaScript CPU profile over the sample (a .cpuprofile, for DevTools).
    if (f.profile) {
      await page.call('Profiler.enable');
      await page.call('Profiler.setSamplingInterval', { interval: 1000 });
      await page.call('Profiler.start');
    }
    // Over 10 s in the middle of the sample: animation frames, style recalcs, layouts, task time.
    // Not in typical (K9, the UI's memory): asking WebView2 for its process times
    // (SystemInfo.getProcessInfo) makes its GPU process take 60-80 MiB more for about 8 s, which
    // the sample's first snapshots counted as the UI's most memory (plan, Task 17's K9 follow-up).
    const probe = kase !== 'typical';
    const t0 = probe ? await processTimes(f.port).catch(() => null) : null;
    const at0 = performance.now();
    const [s, mid] = await Promise.all([sample(kase, seconds), (async () => { await sleep(Math.max(0, (seconds - 10) / 2) * 1000); return window10s(page, 10); })()]);
    const t1 = probe ? await processTimes(f.port).catch(() => null) : null;
    const elapsed = (performance.now() - at0) / 1000;
    result.window = mid;
    // % of one core by WebView2 process type, from WebView2's own CPU times over the same window (a
    // second view of the UI's CPU, beside perf-sample's sampled one: browser, GPU, renderer, utility).
    if (t0 && t1) {
      result.processCpuPct = Object.fromEntries(Object.keys(t1).map((k) => [k, +((100 * (t1[k] - (t0[k] ?? 0))) / elapsed).toFixed(2)]));
      const sum = +Object.values(result.processCpuPct).reduce((a, x) => a + x, 0).toFixed(2);
      if (kase === 'signals') M['K1s.uiCdp'] = sum;
      else if (kase in SPY_CASES) M[`${SPY_CASES[kase]}.uiCdp`] = sum;
      else if (kase === 'whole') M['K1.uiCdp'] = sum;
      else if (kase in SPLIT_CASES || kase === 'floodone') M[`${kase}.uiCdp`] = sum;
      else M['K9.uiCdp'] = sum;
    }
    if (f.profile) writeFileSync(f.profile, JSON.stringify((await page.call('Profiler.stop')).profile));
    if (f.trace) result.trace = await trace(page, f.trace, Number(f['trace-seconds'] ?? 5));
    const ui = group(s, 'UI');
    const sup = group(s, 'Supervisor');
    result.sample = s;
    if (kase === 'signals') {
      // K1 under live signals: 8 Claude sessions (the stand-in, kaava-loadgen claude-signals)
      // and the flood. The chrome's publishes over the sample, and the tabs it shows Working.
      const marks1 = await page.evaluate(MARK_COUNTS);
      M['K1s.ui'] = ui?.cpuPct;
      M['K1s.supervisor'] = sup?.cpuPct;
      M['K1s.overhead'] = (ui?.cpuPct ?? Number.NaN) + (sup?.cpuPct ?? Number.NaN);
      M['K1s.rendersPerSecond'] = +(((marks1['kaava:render'] ?? 0) - (marks0['kaava:render'] ?? 0)) / seconds).toFixed(2);
      result.working = await page.evaluate(`document.querySelectorAll('#tabs button.tab[data-state="working"]').length`);
      result.claudeTabs = await page.evaluate(`[...document.querySelectorAll('#tabs button.tab .label')].filter((l) => /Claude/.test(l.textContent)).length`);
    } else if (kase in SPY_CASES) {
      // The Spy's A1: signals' load with each stand-in writing a Claude Code's files, the supervisor
      // spying on all 8 (each with 2 subagents). Compare with signals' K1s, the same load unspied.
      // The same measures for the loads on top of it (SPY_CASES): the radar's (X1, and its
      // comparison X1e), the forecaster's (U1) and the review's (V1).
      const g = SPY_CASES[kase];
      const marks1 = await page.evaluate(MARK_COUNTS);
      M[`${g}.ui`] = ui?.cpuPct;
      M[`${g}.supervisor`] = sup?.cpuPct;
      M[`${g}.rendersPerSecond`] = +(((marks1['kaava:render'] ?? 0) - (marks0['kaava:render'] ?? 0)) / seconds).toFixed(2);
      result.children = await page.evaluate(`document.querySelectorAll('.kids li').length`);
      result.cardResizesPerSecond = +((await page.evaluate('window.__uiPerfCardResizes?.n ?? null')) / seconds).toFixed(2);
      // What the load put on screen: the collision banners (and the tabs that say Collision), the
      // usage meter's text, the tabs shown Working and idle.
      Object.assign(result, await page.evaluate(SHOWN_FACTS));
      M[`${g}.banners`] = result.banners;
      const strips = await page.evaluate('window.__uiPerfStrips ?? null');
      result.stripsUp = strips?.up ?? null;
      result.stripsDown = strips?.down ?? null;
      result.fits = (marks1['kaava:fit'] ?? 0) - (marks0['kaava:fit'] ?? 0);
      M[`${g}.stripsUp`] = result.stripsUp;
      M[`${g}.fits`] = result.fits;
      if (kase === 'reviewcard') {
        result.cardOpenAfter = await page.evaluate(`document.querySelector('.rail .card-open[aria-expanded="true"]') !== null`);
        result.timelineShown = await page.evaluate(`document.querySelector('.tl-strip') !== null`);
        M['V1c.cardOpen'] = result.cardOpenAfter ? 1 : 0;
      }
      if (kase in RUN_STRIP) M[`${g}.runStrip`] = (await page.evaluate(`document.querySelector('.run-strip') !== null`)) ? 1 : 0;
    } else if (kase in SPLIT_CASES || kase === 'floodone') {
      M[`${kase}.ui`] = ui?.cpuPct;
      M[`${kase}.supervisor`] = sup?.cpuPct;
    } else if (kase === 'whole') {
      M['K1.ui'] = ui?.cpuPct;
      M['K1.supervisor'] = sup?.cpuPct;
      M['K1.overhead'] = (ui?.cpuPct ?? Number.NaN) + (sup?.cpuPct ?? Number.NaN);
      M['K8.supervisor'] = sup?.cpuPct;
    } else {
      M['K9.uiPrivateMiB'] = ui ? MiB(ui.private) : Number.NaN;
      M['K9.uiPrivateMaxMiB'] = ui ? MiB(ui.privateMax) : Number.NaN;
      M['K9.ui'] = ui?.cpuPct;
    }
  } else if (kase === 'binders') {
    // Gate W1 (the binders plan): signals' load over 6 binders (W1_LOAD), the shown binder switched
    // every 10 s by a click on its row (a build before binders: its primary folder's row). The
    // UI's and the supervisor's CPU over the sample, and each switch's kaava:project.
    result.rows = await page.evaluate(`[...document.querySelectorAll('#sidebar [data-project]')].map((r) => r.querySelector('.name')?.textContent ?? '')`);
    const clicks = (async () => {
      const out = [];
      for (const to of w1Switches(seconds)) {
        await sleep(W1_LOAD.switchMs);
        const names = JSON.stringify(w1RowNames(to));
        const hit = await page.evaluate(`(() => { performance.clearMeasures('kaava:project'); const rows = [...document.querySelectorAll('#sidebar [data-project]')]; for (const n of ${names}) { const r = rows.find((x) => x.querySelector('.name')?.textContent === n); if (r) { r.click(); return n; } } return null; })()`);
        await sleep(500);
        const shows = await page.evaluate(`performance.getEntriesByName('kaava:project').map((e) => +e.duration.toFixed(1))`);
        out.push({ to, row: hit, ms: shows[0] ?? null });
      }
      return out;
    })();
    const [s, switches] = await Promise.all([sample(kase, seconds), clicks]);
    result.sample = s;
    result.switches = switches;
    M['W1.ui'] = group(s, 'UI')?.cpuPct;
    M['W1.supervisor'] = group(s, 'Supervisor')?.cpuPct;
    M['W1.switchesClicked'] = switches.filter((x) => x.row).length;
  } else {
    throw new Error(`unknown case ${kase}`);
  }

  result.pageAfter = await page.evaluate(PAGE_FACTS);
  if (result.pageAfter.visibility !== 'visible') throw new Error(`the page became ${result.pageAfter.visibility} during the run`);
  const dom = await domCount(page);
  result.dom = dom;
  M['K6.chromeNodes'] = dom.chrome;
  M['K6.allNodes'] = dom.all;
  page.close();
  writeFileSync(out, JSON.stringify(result, null, 2));
  console.log(JSON.stringify(M));
}

// ---------------------------------------------------------------------------------------------

function bundle(dist) {
  const dir = path.join(dist, 'assets');
  const files = readdirSync(dir).map((name) => {
    const buf = readFileSync(path.join(dir, name));
    return { name, bytes: statSync(path.join(dir, name)).size, gzip: gzipSync(buf, { level: 9 }).length };
  });
  const sum = (ext, k) => files.filter((x) => x.name.endsWith(ext)).reduce((a, x) => a + x[k], 0);
  return { files, measures: { 'K7.jsMinKB': +(sum('.js', 'bytes') / 1000).toFixed(1), 'K7.jsGzipKB': +(sum('.js', 'gzip') / 1000).toFixed(1), 'K7.cssKB': +(sum('.css', 'bytes') / 1000).toFixed(1) } };
}

function summary(dir) {
  const runs = [];
  for (const name of readdirSync(dir)) {
    if (!name.startsWith('run-') || !name.endsWith('.json') || name.includes('.perf.')) continue;
    const r = JSON.parse(readFileSync(path.join(dir, name), 'utf8').replace(/^﻿/, ''));
    if (r.bin && r.measures) runs.push(r);
  }
  // Every guard, counted or not, from its own file (a run the driver never finished has no run JSON).
  const guards = [];
  for (const name of readdirSync(dir)) if (name.endsWith('.guard.json')) guards.push({ name: name.replace(/\.guard\.json$/, ''), ...JSON.parse(readFileSync(path.join(dir, name), 'utf8')) });
  if (guards.length > 0) {
    guards.sort((a, b) => a.name.localeCompare(b.name, 'en', { numeric: true }));
    console.log('== foreground guard (ms the measured window was the foreground window, upper bound; inputs while measuring)');
    for (const g of guards) console.log(`  ${g.name.padEnd(48)} ${String(g.frontMs).padStart(7)} ms  ${String(g.incidents.length).padStart(2)} incident(s)  inputs ${String(g.inputs).padStart(3)}  on a monitor ${String(g.shownMs ?? 0).padStart(7)} ms  ${g.verdict} -> ${g.next}`);
    const total = guards.reduce((a, g) => a + g.frontMs, 0);
    console.log(`  total ${+total.toFixed(1)} ms over ${guards.length} runs; counted ${guards.filter((g) => g.verdict === 'ok').length}, retried or skipped ${guards.filter((g) => g.verdict.endsWith('user-active')).length}, failed ${guards.filter((g) => g.verdict === 'fail-foreground').length}`);
  }
  const s = summarize(runs);
  writeFileSync(path.join(dir, 'summary.json'), JSON.stringify({ runs: runs.length, counted: runs.filter((r) => !r.guard || r.guard.verdict === 'ok').length, guards, summary: s }, null, 2));
  for (const [bin, measures] of Object.entries(s)) {
    console.log(`== ${bin}`);
    for (const [name, v] of Object.entries(measures).sort(([a], [b]) => a.localeCompare(b, 'en', { numeric: true })))
      console.log(`  ${name.padEnd(34)} median ${String(+v.median.toFixed(2)).padStart(8)}   range ${+v.min.toFixed(2)} - ${+v.max.toFixed(2)}   n=${v.n}`);
  }
}

const f = flags(rest);
if (cmd === 'load') await load(...f._);
else if (cmd === 'setting') {
  // A setting of the scratch supervisor (ui-perf.ps1 -RestoreMode): set_setting, then a list as a
  // fence (the supervisor handles a connection's messages in order).
  const [state, key, value] = f._;
  const { ws, send, waitMsg } = await supervisorSocket(state);
  send({ type: 'set_setting', key, value });
  send({ type: 'list' });
  await waitMsg((m) => m.type === 'sessions' || m.type === 'error');
  ws.close();
}
else if (cmd === 'run') {
  // The playbook run stand-in (C13, C14; ui-perf.ps1 runs it once the load is up, before the
  // desktop): RUN_PLAYBOOK's preview in project folder `project`, then its start, which types
  // nothing; no step is ever sent. Prints the run's id and its steps' states, or why there is none
  // (a supervisor without playbooks: `unsupported`, accepted, so an older bin runs the same load).
  const [state, project] = f._;
  const { ws, send, waitMsg, welcome } = await supervisorSocket(state);
  let out;
  if (!(welcome.features ?? []).includes('playbooks')) out = { run: 'unsupported' };
  else {
    // The lead (the project's live Claude tab) may still be starting: the preview is asked again
    // while it says there is none, for up to 20 s.
    let plan = null;
    for (const end = Date.now() + 20_000; !plan && Date.now() < end; ) {
      send(runCheckMsg(project));
      const m = await waitMsg((x) => ['run_plan', 'run_refused', 'playbook_refused', 'error'].includes(x.type));
      if (m.type !== 'run_plan') throw new Error(`the run's preview was refused: ${JSON.stringify(m)}`);
      if (m.steps.some((s) => s.refused)) await sleep(1000);
      else plan = m;
    }
    if (!plan) throw new Error(`the run's preview kept a refused step: no lead in ${project}?`);
    send({ type: 'run_start', plan_id: plan.plan_id });
    const run = await waitMsg((x) => x.type === 'run' || x.type === 'run_refused' || x.type === 'error');
    if (run.type !== 'run') throw new Error(`the run did not start: ${JSON.stringify(run)}`);
    out = { run: run.run.run_id, project, steps: run.run.steps.map((s) => `${s.id} ${s.state}`) };
  }
  console.log(JSON.stringify(out));
  ws.close();
}
else if (cmd === 'acp') {
  // acpidle (AA2): one fake ACP agent (kaava-test-fake-acp as acp:opencode) in each folder given, its
  // script `initialize`, `session/new`, then nothing (it reads until its stdin closes). Waits until
  // every one is Idle. Prints their ids, or why not (a supervisor without ACP: unsupported).
  const [state, ...folders] = f._;
  const { ws, send, waitMsg, welcome } = await supervisorSocket(state);
  let out;
  if (!(welcome.features ?? []).includes('acp')) out = { acp: 'unsupported' };
  else {
    send({ type: 'client_features', features: ['acp'] });
    // Each session's changes come to a connection that asked for the list.
    send({ type: 'acp_sessions' });
    await waitMsg((x) => x.type === 'acp_sessions');
    const ids = [];
    const idleNow = new Set();
    for (const [k, folder] of folders.entries()) {
      mkdirSync(path.join(folder, '.kaava-fake-acp'), { recursive: true });
      writeFileSync(path.join(folder, '.kaava-fake-acp', 'script.json'), JSON.stringify([{ init: {} }, { new: `ses_idle_${k + 1}` }]));
      send({ type: 'acp_start', agent: 'acp:opencode', cwd: folder });
      // Its own reply: a session not seen yet (an earlier one's changes come to this connection too).
      let m;
      for (;;) {
        m = await waitMsg((x) => ['acp_session', 'acp_refused', 'error'].includes(x.type));
        if (m.type !== 'acp_session') throw new Error(`the fake ACP agent did not start: ${JSON.stringify(m)}`);
        if (m.info.state === 'idle') idleNow.add(m.info.id);
        if (!ids.includes(m.info.id)) break;
      }
      ids.push(m.info.id);
    }
    const idle = idleNow;
    for (const end = Date.now() + 30_000; idle.size < ids.length && Date.now() < end; ) {
      const m = await waitMsg((x) => x.type === 'acp_session', Math.max(1, end - Date.now())).catch(() => null);
      if (!m) break;
      if (m.info.state === 'idle') idle.add(m.info.id);
    }
    if (idle.size < ids.length) throw new Error(`${idle.size} of ${ids.length} fake ACP agents reached Idle`);
    out = { acp: ids, idle: idle.size };
  }
  console.log(JSON.stringify(out));
  ws.close();
}
else if (cmd === 'planversions') {
  // C17's plan versions (ui-perf-lib planVersions), one file each, for plan_load.py to commit in turn.
  mkdirSync(f._[0], { recursive: true });
  planVersions(Number(f.versions ?? 50)).forEach((text, k) => writeFileSync(path.join(f._[0], `v${String(k + 1).padStart(3, '0')}.json`), text));
}
else if (cmd === 'cosfolder') {
  // The Chief of Staff cases' project: its v2 plan, and the goal's folder with no report yet.
  const project = f._[0];
  const put = (rel, text) => {
    const file = path.join(project, ...rel.split('/'));
    mkdirSync(path.dirname(file), { recursive: true });
    writeFileSync(file, text);
  };
  // --tickets N: the plan's tickets (cos60: CS8's 60; 12 by default).
  const tickets = Number(f.tickets ?? 12);
  put('docs/BUILD-PLAN.md', cosPlanMd({ tickets }));
  for (const [rel, text] of Object.entries(cosFolderFiles({ tickets }))) put(rel, text);
  // --changes 1 (cmidle, CM5): a change applied, its mockups, shot, record and frozen spec in place.
  if (Number(f.changes ?? 0) > 0) for (const [rel, text] of Object.entries(cmFolderFiles())) put(rel, text);
  mkdirSync(path.join(project, ...COS_GOAL.split('/'), 'reports'), { recursive: true });
  console.log(JSON.stringify({ plan: 'docs/BUILD-PLAN.md', goal: COS_GOAL, leads: COS_LEADS, tickets }));
}
else if (cmd === 'cosleads') {
  // cosrun's stand-in leads (CS6): each appends one report line every --every s for --seconds s, to
  // its own reports\<lead>.jsonl, as a lead's brief says (§3.4). No Claude runs; nothing else is written.
  const dir = path.join(f._[0], ...COS_GOAL.split('/'), 'reports');
  mkdirSync(dir, { recursive: true });
  // --tickets N: the plan's (cos60); --spawns N: each lead's subagents, named in its lines' `spawned`
  // (smart4, smart40: SM1's Smart leads).
  const every = Number(f.every ?? 60) * 1000;
  const end = Date.now() + Number(f.seconds ?? 120) * 1000;
  const opts = { tickets: Number(f.tickets ?? 12), spawns: Number(f.spawns ?? 0) };
  for (let n = 0; Date.now() < end; n++) {
    for (const lead of COS_LEADS) appendFileSync(path.join(dir, `${lead}.jsonl`), cosReportLine(lead, n, Date.now(), opts));
    await sleep(Math.min(every, Math.max(0, end - Date.now())));
  }
}
else if (cmd === 'plan') {
  // The buildmap case's plan file (ui-perf-lib buildPlanJson), its folder made.
  mkdirSync(path.dirname(f._[0]), { recursive: true });
  writeFileSync(f._[0], buildPlanJson());
}
else if (cmd === 'binders') {
  // Gate W1's binders (ui-perf.ps1 -Case binders): one save_binder each (W1_LOAD), their roots under
  // the fixture `root`. A supervisor before binders answers each with an error, accepted: the same
  // load is then spread over the same folders, one project each (the baseline).
  const [state, root] = f._;
  const { ws, send, waitMsg } = await supervisorSocket(state);
  const answers = [];
  for (const m of w1SaveBinders(root)) {
    send(m);
    const a = await waitMsg((x) => x.type === 'binder_saved' || x.type === 'binder_refused' || x.type === 'error');
    answers.push(a.type === 'binder_saved' ? 'saved' : a.type === 'error' ? 'unsupported' : `refused ${a.reason}`);
  }
  console.log(JSON.stringify({ binders: answers }));
  ws.close();
}
else if (cmd === 'drive') await drive(f._[0], f._[1], f);
else if (cmd === 'bundle' || cmd === 'echo') {
  let r;
  if (cmd === 'bundle') r = bundle(f._[0]);
  else {
    // Windows PowerShell's `*>` writes the bench's output as UTF-16LE (ui-perf-lib textOf).
    const echo = parseEcho(readFileSync(f._[0]));
    const measures = {};
    for (const e of echo) for (const p of ['p50', 'p95', 'p99']) measures[`K8.echo.${e.name}.${p}`] = e[p];
    // --peek runs (the echopeek case): gate A8's frames a second per peek, and the frame under the
    // session lock from the scratch supervisor's stderr (--supervisor-log).
    const peek = parsePeek(readFileSync(f._[0]), f['supervisor-log'] && existsSync(f['supervisor-log']) ? readFileSync(f['supervisor-log']) : '');
    if (peek.client) measures['A8.peekFpsEach'] = peek.client.framesPerSecondEach;
    if (peek.lock) Object.assign(measures, { 'A8.lockP50Ms': peek.lock.p50Ms, 'A8.lockP99Ms': peek.lock.p99Ms, 'A8.lockMaxMs': peek.lock.maxMs });
    if (peek.copy) Object.assign(measures, { 'A8.copyP50Ms': peek.copy.p50Ms, 'A8.copyP99Ms': peek.copy.p99Ms, 'A8.copyMaxMs': peek.copy.maxMs });
    r = { echo, peek, measures };
  }
  const run = { case: cmd, bin: f.bin ?? 'bin', round: Number(f.round ?? 1), at: new Date().toISOString(), ...r };
  if (f.out) writeFileSync(f.out, JSON.stringify(run, null, 2));
  console.log(JSON.stringify(run.measures));
} else if (cmd === 'summary') summary(f._[0]);
else if (cmd === 'switches') {
  const samples = readFileSync(f._[0], 'utf8').replace(/^\uFEFF/, '').split(/\r?\n/).filter((l) => l.trim()).map((l) => JSON.parse(l));
  const rate = switchRate(samples);
  // --gate: the measures' prefix (E2 for idlewake; C13, X2 for the idle cases, whose driver has
  // already written the run: --merge adds these to its measures). --supervisor-log with --from and
  // --to (Unix ms): the git spawns over the count (KAAVA_GIT_STATS).
  const gate = f.gate ?? 'E2';
  const measures = switchMeasures(rate, gate);
  let spawns = null;
  if (f['supervisor-log'] && existsSync(f['supervisor-log'])) {
    spawns = gitSpawnsBetween(readFileSync(f['supervisor-log']), Number(f.from ?? 0), Number(f.to ?? Number.MAX_SAFE_INTEGER));
    measures[`${gate}.gitSpawns`] = spawns.n;
  }
  const base = f.merge && f.out && existsSync(f.out) ? JSON.parse(readFileSync(f.out, 'utf8')) : { case: 'idlewake', bin: f.bin ?? 'bin', round: Number(f.round ?? 1), at: new Date().toISOString() };
  const run = { ...base, switches: rate, gitSpawns: spawns, measures: { ...(base.measures ?? {}), ...measures } };
  if (f.out) writeFileSync(f.out, JSON.stringify(run, null, 2));
  // The total, then each thread name that switched (most first; xN: N threads of that name).
  console.log(JSON.stringify({ perSecond: rate.perSecond, byThread: rate.byThread.filter((g) => g.switches > 0).map((g) => `${g.name}${g.threads > 1 ? ` x${g.threads}` : ''} ${g.perSecond}`) }));
}
else if (cmd === 'threads') {
  // -ProfiledPair: the run's per-thread CPU (ui-perf-lib threadCpu) from ui-perf.ps1's samples of
  // its processes' threads, merged into the run's JSON (--merge FILE) as `threads` and T.* measures.
  const samples = readFileSync(f._[0], 'utf8').replace(/^﻿/, '').split(/\r?\n/).filter((l) => l.trim()).map((l) => JSON.parse(l));
  const cpu = threadCpu(samples);
  if (f.merge && existsSync(f.merge)) {
    const run = JSON.parse(readFileSync(f.merge, 'utf8'));
    run.threads = cpu;
    run.measures = { ...(run.measures ?? {}), ...threadMeasures(cpu) };
    writeFileSync(f.merge, JSON.stringify(run, null, 2));
  }
  console.log(JSON.stringify({ pct: cpu.pct, top: cpu.byThread.slice(0, 8).map((g) => `${g.name}${g.threads > 1 ? ` x${g.threads}` : ''} ${g.pct}`) }));
}
else if (cmd === 'guard') {
  const g = guardRun(parseGuardLog(readFileSync(f._[0], 'utf8')), { maxFrontMs: Number(f['max-front-ms'] ?? 200) });
  g.attempt = Number(f.attempt ?? 1);
  g.next = guardNext(g.verdict, g.attempt, Number(f.retries ?? 0));
  writeFileSync(f.out, JSON.stringify(g, null, 2));
  if (f.run && existsSync(f.run)) {
    const run = JSON.parse(readFileSync(f.run, 'utf8'));
    run.guard = g;
    writeFileSync(f.run, JSON.stringify(run, null, 2));
  }
  console.log(JSON.stringify({ verdict: g.verdict, next: g.next, frontMs: g.frontMs, incidents: g.incidents.length, inputs: g.inputs, shownMs: g.shownMs, shown: g.shown.length }));
}
else {
  console.error('usage: node ui-perf.mjs load|drive|bundle|echo|summary …');
  process.exit(2);
}
process.exit(0);
