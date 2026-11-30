import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';
import {
  G7_ORDERS,
  W1_LOAD,
  w1RowNames,
  w1SaveBinders,
  w1Switches,
  K4_LOAD,
  K4_ORDER,
  K5_FOLDERS,
  SPY_CASES,
  RUN_PLAYBOOK,
  RUN_STRIP,
  gitSpawnsBetween,
  planVersions,
  runCheckMsg,
  statuslineInput,
  threadCpu,
  threadMeasures,
  webviewKind,
  buildPlanJson,
  claudeLikeText,
  k4Case,
  loadFolders,
  countNodes,
  g7Cases,
  guardNext,
  guardRun,
  idleGate,
  latencyFrom,
  p95,
  probePair,
  probeRecord,
  median,
  metricDeltas,
  parseEcho,
  parseGuardLog,
  parsePortOwners,
  cdpOwnedBy,
  parseLoadSpec,
  parsePeek,
  textOf,
  startupMs,
  startupParts,
  supervisorOpenMs,
  summarize,
  switchMeasures,
  switchRate,
  verdict,
  COS_CASES,
  COS_GOAL,
  COS_LEADS,
  cosFolderFiles,
  cosGraphMeasures,
  cosPlanMd,
  cosReportLine,
  cosSpawned,
  cosProbeLine,
  cosQuestionsText,
  COS_SPAWNED_PER_LINE,
  probeLead,
} from './ui-perf-lib.mjs';

/** Performance.getMetrics' reply shape. */
const metrics = (o) => ({ metrics: Object.entries(o).map(([name, value]) => ({ name, value })) });

describe('metricDeltas', () => {
  it('is after minus before, for each named counter', () => {
    const d = metricDeltas(metrics({ RecalcStyleCount: 10, LayoutCount: 4, TaskDuration: 1.25 }), metrics({ RecalcStyleCount: 13, LayoutCount: 4, TaskDuration: 1.5 }), [
      'RecalcStyleCount',
      'LayoutCount',
      'TaskDuration',
    ]);
    expect(d).toEqual({ RecalcStyleCount: 3, LayoutCount: 0, TaskDuration: 0.25 });
  });

  it('throws when a counter went backwards (a reload or another page), never a negative delta', () => {
    expect(() => metricDeltas(metrics({ LayoutCount: 9 }), metrics({ LayoutCount: 8 }), ['LayoutCount'])).toThrow(/LayoutCount went backwards/);
  });

  it('throws on a counter missing from either side', () => {
    expect(() => metricDeltas(metrics({}), metrics({ LayoutCount: 1 }), ['LayoutCount'])).toThrow(/LayoutCount/);
  });
});

describe('median', () => {
  it('is the middle of an odd count, unsorted input', () => {
    expect(median([5, 1, 3])).toBe(3);
  });
  it('is the mean of the two middle values of an even count', () => {
    expect(median([4, 1, 3, 2])).toBe(2.5);
    expect(median([6.6, 6.48, 6.63, 6.5])).toBeCloseTo(6.55, 10);
  });
  it('throws on no values, and does not sort its input in place', () => {
    expect(() => median([])).toThrow();
    const xs = [3, 1, 2];
    median(xs);
    expect(xs).toEqual([3, 1, 2]);
  });
});

describe('verdict', () => {
  it('passes at exactly the budget and fails one unit over', () => {
    expect(verdict(50, 50)).toBe('PASS');
    expect(verdict(51, 50)).toBe('FAIL');
    expect(verdict(49.9, 50)).toBe('PASS');
  });
  it('budgets relative to a baseline: baseline + allowance', () => {
    expect(verdict(7.1, { baseline: 6.6, plus: 0.5 })).toBe('PASS');
    expect(verdict(7.2, { baseline: 6.6, plus: 0.5 })).toBe('FAIL');
  });
  it('a missing value is not a pass', () => {
    expect(verdict(undefined, 50)).toBe('n/a');
    expect(verdict(Number.NaN, 50)).toBe('n/a');
  });
});

/** A CDP DOM.Node: element with id, children. */
let nextId = 1;
const el = (name, attrs = {}, children = []) => ({ nodeId: nextId++, nodeType: 1, nodeName: name, attributes: Object.entries(attrs).flat(), children });
const text = (s) => ({ nodeId: nextId++, nodeType: 3, nodeName: '#text', nodeValue: s });

describe('startupMs', () => {
  it('is from the launch to the mark, the mark read on the wall clock', () => {
    // The page's clock starts 400 ms after the launch (the window made, WebView2 started); the mark
    // comes 900 ms into the page: 1300 ms after the launch, not 900.
    expect(startupMs({ launchedAt: 1_764_000_000_000, timeOrigin: 1_764_000_000_400, markStartTime: 900 })).toBe(1300);
  });
  it('is a startup gate: passes at exactly baseline + 150 ms, fails one ms over (E4)', () => {
    const budget = { baseline: 1300, plus: 150 };
    expect(verdict(startupMs({ launchedAt: 0, timeOrigin: 400, markStartTime: 1050 }), budget)).toBe('PASS');
    expect(verdict(startupMs({ launchedAt: 0, timeOrigin: 400, markStartTime: 1051 }), budget)).toBe('FAIL');
  });
  it('throws on a missing value or a mark before the launch', () => {
    expect(() => startupMs({ launchedAt: 10, timeOrigin: 5, markStartTime: 1 })).toThrow(/before the launch/);
    expect(() => startupMs({ launchedAt: 10, timeOrigin: 5 })).toThrow(/markStartTime/);
    expect(() => startupMs({ launchedAt: Number.NaN, timeOrigin: 5, markStartTime: 1 })).toThrow(/launchedAt/);
  });
  it('splits it into the launch to the page (the window, WebView2) and the page to the mark, which add up to it', () => {
    const o = { launchedAt: 1_764_000_000_000, timeOrigin: 1_764_000_000_400.4, markStartTime: 900.26 };
    expect(startupParts(o)).toEqual({ preMs: 400.4, pageMs: 900.3 });
    const { preMs, pageMs } = startupParts(o);
    expect(+(preMs + pageMs).toFixed(1)).toBe(startupMs(o));
    expect(() => startupParts({ launchedAt: 10, timeOrigin: 5, markStartTime: 1 })).toThrow(/before the launch/);
  });
});

describe('supervisorOpenMs (E4: the supervisor opens its state, migrates and unwraps its keys in 20 ms)', () => {
  it('reads the time from the supervisor\'s open line, and nothing from a log without one', () => {
    expect(supervisorOpenMs('kaava-supervisor 0.0.1\nstate.db open: schema 1, checked after an unclean end, in 12.5 ms\nlistening')).toBe(12.5);
    expect(supervisorOpenMs('state.db open: schema 1, new, in 3 ms')).toBe(3);
    expect(supervisorOpenMs('state.db open: schema 1')).toBeNull();
    expect(supervisorOpenMs('state.db could not be opened (busy); running with nothing saved')).toBeNull();
    expect(supervisorOpenMs('')).toBeNull();
  });
});

describe('switchRate', () => {
  const s = (t, threads) => ({ t, threads });
  it('counts each thread between the samples it is in, a second', () => {
    const r = switchRate([s(0, { 10: 100, 11: 5 }), s(30, { 10: 130, 11: 5 }), s(60, { 10: 160, 11: 35 })]);
    expect({ perSecond: r.perSecond, switches: r.switches, seconds: r.seconds }).toEqual({ perSecond: 1.5, switches: 90, seconds: 60 });
  });
  it('splits the count by thread name, threads of one name summed, most first', () => {
    const n = (t, threads, names) => ({ t, threads, names });
    const names = { 10: 'pty-reader', 11: 'pty-reader', 12: 'usage', 13: 'radar' };
    const r = switchRate([n(0, { 10: 0, 11: 0, 12: 0, 13: 4 }, names), n(10, { 10: 3, 11: 2, 12: 20, 13: 4 }, names), n(20, { 10: 4, 11: 2, 12: 30, 13: 4 }, names)]);
    expect(r.switches).toBe(36);
    expect(r.byThread).toEqual([
      { name: 'usage', threads: 1, switches: 30, perSecond: 1.5 },
      { name: 'pty-reader', threads: 2, switches: 6, perSecond: 0.3 },
      { name: 'radar', threads: 1, switches: 0, perSecond: 0 },
    ]);
    // The per-thread rates add up to the total.
    expect(r.byThread.reduce((a, g) => a + g.switches, 0)).toBe(r.switches);
  });
  it('a thread no sample names is its id; a name seen in any sample is kept', () => {
    const r = switchRate([{ t: 0, threads: { 7: 0, 8: 0 } }, { t: 5, threads: { 7: 5, 8: 1 }, names: { 8: '?ntdll.dll' } }]);
    expect(r.byThread.map((g) => g.name)).toEqual(['tid 7', '?ntdll.dll']);
  });
  it("switchMeasures: the total and each thread name's rate, for the summary's medians", () => {
    const r = switchRate([{ t: 0, threads: { 1: 0, 2: 0 }, names: { 1: 'usage', 2: 'radar' } }, { t: 10, threads: { 1: 7, 2: 0 } }]);
    expect(switchMeasures(r)).toEqual({ 'E2.supervisorSwitchesPerSec': 0.7, 'E2.thread.usage': 0.7, 'E2.thread.radar': 0 });
  });
  it('a thread that starts or ends between samples counts while it is seen', () => {
    const r = switchRate([s(0, { 10: 100 }), s(10, { 10: 110, 12: 3 }), s(20, { 12: 8 })]);
    expect(r.switches).toBe(15);
    expect(r.perSecond).toBe(0.75);
  });
  it('an idle supervisor (no switches) is 0, not an error', () => {
    expect(switchRate([s(0, { 10: 7 }), s(60, { 10: 7 })]).perSecond).toBe(0);
  });
  it('a counter that resets mid-sample is an error, not a negative rate', () => {
    expect(() => switchRate([s(0, { 10: 100 }), s(30, { 10: 4 }), s(60, { 10: 50 })])).toThrow(/went backwards/);
  });
  it('needs two samples in time order', () => {
    expect(() => switchRate([s(0, { 10: 1 })])).toThrow(/two samples/);
    expect(() => switchRate([s(5, { 10: 1 }), s(5, { 10: 2 })])).toThrow(/not after/);
  });
});

describe('countNodes', () => {
  const doc = () => ({
    nodeId: 0,
    nodeType: 9,
    nodeName: '#document',
    children: [
      el('HTML', {}, [
        el('HEAD'),
        el('BODY', {}, [
          el('HEADER', { class: 'toolbar' }, [el('SPAN', {}, [text('Kaava')]), el('DIV', { id: 'tabs' }, [el('BUTTON'), el('BUTTON')])]),
          el('MAIN', { id: 'panes', class: 'panes' }, [el('DIV', { class: 'pane' }, [el('CANVAS'), el('DIV', {}, [text('x'), text('y')])])]),
          el('FOOTER', {}, [el('SPAN', { id: 'status' }, [text('ok')])]),
        ]),
      ]),
    ],
  });

  it('counts every node of the document (the document itself included)', () => {
    // #document, HTML, HEAD, BODY, HEADER, SPAN, #text, DIV#tabs, 2 BUTTON, MAIN, DIV.pane, CANVAS, DIV, 2 #text, FOOTER, SPAN, #text
    expect(countNodes(doc())).toBe(19);
  });

  it('leaves out the excluded element and its whole subtree', () => {
    // minus MAIN#panes and its 5 descendants
    expect(countNodes(doc(), 'panes')).toBe(13);
  });

  it('an id that matches nothing excludes nothing; a class is not an id', () => {
    expect(countNodes(doc(), 'nope')).toBe(19);
    expect(countNodes(doc(), 'pane')).toBe(19);
  });

  it('counts shadow roots, content documents and pseudo-elements too', () => {
    const host = el('DIV', {}, []);
    host.shadowRoots = [{ nodeId: nextId++, nodeType: 11, nodeName: '#document-fragment', children: [el('SPAN')] }];
    host.pseudoElements = [{ nodeId: nextId++, nodeType: 1, nodeName: '::after' }];
    expect(countNodes(host)).toBe(4);
  });
});

describe('parseLoadSpec', () => {
  it('expands kind:count in order, with a seed per session', () => {
    expect(parseLoadSpec('claude-like:2,flood,idle:1')).toEqual([
      { kind: 'claude-like', seed: 1 },
      { kind: 'claude-like', seed: 2 },
      { kind: 'flood', seed: 3 },
      { kind: 'idle', seed: 4 },
    ]);
  });
  it('takes claude-signals and claude-session', () => {
    expect(parseLoadSpec('claude-signals:2,claude-session').map((j) => j.kind)).toEqual(['claude-signals', 'claude-signals', 'claude-session']);
  });
  it('takes fill<N>, burst<secs> and quiet4m', () => {
    expect(parseLoadSpec('fill10000,burst2,quiet4m').map((j) => j.kind)).toEqual(['fill10000', 'burst2', 'quiet4m']);
  });
  it('rejects an unknown kind or a bad count', () => {
    expect(() => parseLoadSpec('claude:2')).toThrow(/unknown/);
    expect(() => parseLoadSpec('flood:x')).toThrow(/count/);
    expect(() => parseLoadSpec('flood:0')).toThrow(/count/);
  });
});

describe('G7', () => {
  it('both orders show each case, and every measured step names its case', () => {
    for (const order of Object.values(G7_ORDERS)) {
      const cases = g7Cases(order);
      expect(new Set(cases)).toEqual(new Set(['history-first', 'quiet4m-first', 'flood-first', 'flood-later', 'catch-up-10s']));
    }
  });
  it('the 10 s catch-up is the first tab shown after a 10 s wait on tab 1', () => {
    for (const order of Object.values(G7_ORDERS)) {
      const i = order.findIndex((s) => s.wait === 10_000);
      expect(order[i - 1]).toMatchObject({ click: 0 });
      expect(order[i + 1]).toMatchObject({ case: 'catch-up-10s' });
    }
  });
});

describe('K4 (project switch)', () => {
  it('the load puts a flood first in alpha and beta and only claude-like sessions in gamma and delta', () => {
    const jobs = parseLoadSpec(K4_LOAD.spec);
    const byFolder = {};
    jobs.forEach((j, n) => (byFolder[K4_LOAD.folders[n % K4_LOAD.folders.length]] ??= []).push(j.kind));
    expect(byFolder).toEqual({ alpha: ['flood', 'claude-like'], beta: ['flood', 'claude-like'], gamma: ['claude-like', 'claude-like'], delta: ['claude-like', 'claude-like'] });
  });
  it('a switch is named by what the shown tab of each side does', () => {
    expect(k4Case('alpha', 'beta')).toBe('floodToFlood');
    expect(k4Case('beta', 'gamma')).toBe('floodToClaude');
    expect(k4Case('delta', 'alpha')).toBe('claudeToFlood');
    expect(() => k4Case('alpha', 'alpha')).toThrow();
  });
  it('the order starts from alpha (the first tab), switches every time, and measures each case at least 4 times', () => {
    let at = 'alpha';
    const count = {};
    for (const step of K4_ORDER) {
      expect(step.to).not.toBe(at);
      expect(step.case).toBe(k4Case(at, step.to));
      count[step.case] = (count[step.case] ?? 0) + 1;
      at = step.to;
    }
    expect(count.floodToFlood).toBeGreaterThanOrEqual(4);
    expect(count.floodToClaude).toBeGreaterThanOrEqual(4);
    expect(count.claudeToFlood).toBeGreaterThanOrEqual(4);
  });
});

describe('K5 (status storm)', () => {
  it('20 sessions in 10 folders, two in each', () => {
    expect(K5_FOLDERS).toHaveLength(10);
    const per = {};
    for (let n = 0; n < 20; n++) per[loadFolders(K5_FOLDERS)[n % 10]] = (per[loadFolders(K5_FOLDERS)[n % 10]] ?? 0) + 1;
    expect(Object.values(per)).toEqual(Array(10).fill(2));
  });
  it('loadFolders joins folder paths under a root, in order', () => {
    expect(loadFolders(['a', 'b'], 'C:\\run')).toEqual(['C:\\run\\a', 'C:\\run\\b']);
    expect(loadFolders(['a'])).toEqual(['a']);
  });
});

describe('claudeLikeText', () => {
  it('is the asked size, the same for a seed, and different for another seed', () => {
    const a = claudeLikeText(65536, 1);
    expect(Buffer.byteLength(a, 'utf8')).toBe(65536);
    expect(claudeLikeText(65536, 1)).toBe(a);
    expect(claudeLikeText(65536, 2)).not.toBe(a);
  });
  it('has colour, cursor-up redraws and line ends, and never a cut character', () => {
    const s = claudeLikeText(200_000, 3);
    expect(s).toMatch(/\x1b\[38;5;\d+m/);
    expect(s).toMatch(/\x1b\[1A\x1b\[2K/);
    expect(s.split('\r\n').length).toBeGreaterThan(1000);
    expect(s).not.toMatch(/�/);
  });
});

describe('parseEcho', () => {
  it('reads each scenario block\'s echo percentiles in ms', () => {
    const out = [
      'kaava-echo-bench: supervisor pid 1 on port 2, state dir x',
      '[idle] visible session alone',
      '  echo     n=500  p50 0.31 ms  p95 0.52 ms  p99 0.90 ms  max 2.10 ms',
      '[flood] 8 claude-like + 1 flood hidden',
      '  echo     n=500  p50 1.20 ms  p95 6.00 ms  p99 14.50 ms  max 30.00 ms',
    ].join('\n');
    expect(parseEcho(out)).toEqual([
      { name: 'idle', n: 500, p50: 0.31, p95: 0.52, p99: 0.9, max: 2.1 },
      { name: 'flood', n: 500, p50: 1.2, p95: 6, p99: 14.5, max: 30 },
    ]);
  });
});

describe('the Spy cases and their loads (scripts/ui-perf.ps1)', () => {
  const ps1 = readFileSync(new URL('../../../scripts/ui-perf.ps1', import.meta.url), 'utf8').replace(/\r\n/g, '\n');
  const drv = readFileSync(new URL('./ui-perf.mjs', import.meta.url), 'utf8').replace(/\r\n/g, '\n');
  const load = (kase) => ps1.match(new RegExp(`^  ${kase} += @\\{([^\\n]*)\\}$`, 'm'))?.[1] ?? '';
  it('name each case on the Spy load for its gate, and every one is a case of the harness with the transcripts stand-in', () => {
    expect(SPY_CASES).toEqual({ spy: 'A1', collide: 'X1', edits: 'X1e', usage: 'U1', review: 'V1', reviewcard: 'V1c', spyrun: 'C14', spyrunstrip: 'C14s', spyrunoff: 'C14o' });
    const cases = ps1.match(/foreach \(\$c in \$Case\) \{ if \(@\(([^)]*)\)/)[1];
    for (const kase of Object.keys(SPY_CASES)) {
      expect([kase, cases.includes(`'${kase}'`)]).toEqual([kase, true]);
      expect([kase, load(kase)]).toEqual([kase, expect.stringContaining("Spec = 'claude-session:8,flood'; Sessions = 9;")]);
      expect([kase, load(kase)]).toEqual([kase, expect.stringContaining("StandIn = 'claude-transcripts'; ClaudeDir = $true")]);
    }
  });
  it("A1 (spy) gives its stand-ins no options: each edits files of its own, so no banner from the radar is in the Spy's cost", () => {
    expect(load('spy')).not.toContain('StandInArgs');
    expect(load('spy')).not.toContain('Worktrees');
  });
  it('collide shares the pool among -Collide stand-ins in the 2 worktrees; edits is the same load with none shared; usage and review their own options', () => {
    expect(load('collide')).toContain('Worktrees = $true; StandInArgs = "--collide $Collide"');
    expect(load('edits')).toContain("Worktrees = $true; StandInArgs = '--collide 0'");
    expect(load('usage')).toContain("Projects = $true; StandInArgs = '--usage'");
    expect(load('review')).toContain("Worktrees = $true; StandInArgs = '--collide 0 --turn-every 60'");
    expect(ps1).toContain('[ValidateRange(0, 8)][int]$Collide = 8');
  });
  it("writes the stand-in's <exe>.args for its case, or removes one an earlier case left, before the supervisor can start a stand-in", () => {
    const write = ps1.indexOf('if ($L.StandInArgs) { [IO.File]::WriteAllText($argsFile, $L.StandInArgs) } elseif (Test-Path -LiteralPath $argsFile) { Remove-Item -LiteralPath $argsFile }');
    expect(write).toBeGreaterThan(0);
    expect(ps1.indexOf('$argsFile = "$claude.args"')).toBeLessThan(write);
    expect(ps1.indexOf('$sup = Start-ScratchSupervisor $binDir $state $claude')).toBeGreaterThan(write);
  });
  it("makes the usage case's projects folder and the worktrees' repository before the supervisor and the load", () => {
    const projects = ps1.indexOf("if ($L.Projects) { New-Item -ItemType Directory -Force (Join-Path $claudeDir 'projects') | Out-Null }");
    const start = ps1.indexOf('$sup = Start-ScratchSupervisor $binDir $state $claude');
    expect([projects > 0, start > projects]).toEqual([true, true]);
    const cwds = ps1.indexOf("if ($L.Worktrees) { $env:UI_PERF_CWDS = (New-CollideRepo $run) -join ';' }");
    expect([cwds > 0, ps1.indexOf('$ids = node $driver load $state') > cwds]).toEqual([true, true]);
  });
  it("makes its scratch repository in the run's folder with its own identity and no hooks, and fails a run whose repository is not whole", () => {
    const fn = ps1.slice(ps1.indexOf('function New-CollideRepo('), ps1.indexOf('function Start-ScratchSupervisor('));
    expect(fn).toContain("$a = Join-Path $run 'repo'");
    expect(fn).toContain("$b = Join-Path $run 'repo-wt-b'");
    expect(fn).toContain("$git = 'git -c core.hooksPath=NUL -c core.autocrlf=false -c user.name=loadgen -c user.email=loadgen@example.invalid -c commit.gpgsign=false'");
    for (const op of fn.matchAll(/\$git -C `"(\$\w+)`"/g)) expect(op[1]).toBe('$a');
    expect(fn).not.toMatch(/git (config|push|remote)/);
    expect(fn).toMatch(/throw "the scratch repository was not made/);
    // 50 files: the loadgen's pool (src\file_<k>.ts), and the build storm's folders ignored.
    expect(fn).toContain('foreach ($k in 0..49)');
    expect(fn).toContain('"target/`nnode_modules/`n"');
  });
  it('the driver measures every Spy case alike, under its gate, and waits for collide\'s banners before the sample', () => {
    expect(drv).toContain("kase === 'signals' || kase in SPY_CASES || kase in SPLIT_CASES || kase === 'floodone'");
    expect(drv).toContain('M[`${g}.supervisor`] = sup?.cpuPct;');
    expect(drv).toContain("else if (kase in SPY_CASES) M[`${SPY_CASES[kase]}.uiCdp`] = sum;");
    const wait = drv.indexOf("if (kase === 'collide') result.bannersBefore = await waitFor(page");
    expect([wait > 0, drv.indexOf('const [s, mid] = await Promise.all([sample(kase, seconds)', wait) > wait]).toEqual([true, true]);
    for (const kase of Object.keys(SPY_CASES)) for (const sw of ['$Profile', '$Trace']) expect([kase, sw, new RegExp(`if \\(\\${sw} -and @\\([^)]*'${kase}'`).test(ps1)]).toEqual([kase, sw, true]);
  });
  it('echopeek: the scratch supervisor alone gets KAAVA_PEEK_STATS, the bench --peek, and the bench output is read after the supervisor stopped', () => {
    const fn = ps1.slice(ps1.indexOf('function Invoke-EchoRun('), ps1.indexOf('$labels = @{}'));
    const set = fn.indexOf("if ($peek) { $env:KAAVA_PEEK_STATS = '1' }");
    const start = fn.indexOf('$sup = Start-ScratchSupervisor $binDir $state');
    const unset = fn.indexOf('Remove-Item Env:KAAVA_PEEK_STATS -ErrorAction SilentlyContinue');
    expect([set > 0, start > set, unset > start]).toEqual([true, true, true]);
    expect(fn).toContain("if ($peek) { $modeArgs += @('--peek') }");
    const stop = fn.indexOf('Stop-ScratchSupervisor $binDir $state $sup');
    const parse = fn.indexOf("--supervisor-log (Join-Path $state 'supervisor.err')");
    expect([stop > 0, parse > stop]).toEqual([true, true]);
    expect(ps1).toContain("if ($kase -eq 'echo' -or $kase -eq 'echopeek') { Invoke-EchoRun $b $labels[$b] $r $kase }");
  });
});

describe('the latency probes (X3, U7)', () => {
  it('latencyFrom: from the write to the first change at or after it that passes, never an earlier one', () => {
    const ev = [{ t: 90, v: 1 }, { t: 120, v: 0 }, { t: 180, v: 2 }, { t: 250, v: 3 }];
    expect(latencyFrom(ev, 100, (v) => v > 0)).toBe(80);
    expect(latencyFrom(ev, 100, (v) => v === 0)).toBe(20);
    expect(latencyFrom(ev, 180, (v) => v > 1)).toBe(0);
    expect(latencyFrom(ev, 300, (v) => v > 0), 'none came: null, not 0').toBeNull();
    expect(latencyFrom([], 0, () => true)).toBeNull();
  });
  it('p95 is nearest-rank, and a probe that never showed counts as the slowest', () => {
    expect(p95([5, 1, 3, 2, 4])).toBe(5);
    expect(p95(Array.from({ length: 100 }, (_, i) => i + 1))).toBe(95);
    expect(p95([1, null, 2])).toBe(Infinity);
    expect(() => p95([])).toThrow();
  });
  it('probePair: two stand-ins\' lead transcripts in one folder, never a subagent\'s, the noise or a file of another folder', () => {
    const u = (n) => `${String(n).repeat(8)}-1111-4111-8111-111111111111.jsonl`;
    expect(probePair([{ name: 'C--b', files: [u(2), 'agent-0012abc.jsonl', u(1)] }, { name: 'C--a', files: [u(3), 'x.json'] }])).toEqual({ folder: 'C--b', a: u(1), b: u(2) });
    expect(probePair([{ name: 'C--a', files: [u(3), 'agent-0000001.jsonl'] }, { name: 'C--b', files: [u(4)] }])).toBeNull();
    expect(probePair([])).toBeNull();
  });
  it('probeRecord: an Edit call and its result share the tool id; a usage line has its ids and output tokens; the transcript\'s own conversation and folder', () => {
    const who = { conv: 'c0ffee00-0000-4000-8000-000000000001', cwd: 'C:\\fx\\repo', tag: 1002, at: '2026-11-27T00:00:00.000Z' };
    const edit = JSON.parse(probeRecord('edit', { ...who, file: 'C:\\fx\\repo\\probe\\p1-0.ts' }));
    const result = JSON.parse(probeRecord('result', who));
    expect(edit).toMatchObject({ type: 'assistant', sessionId: who.conv, cwd: who.cwd, isSidechain: false, message: { content: [{ type: 'tool_use', name: 'Edit', input: { file_path: 'C:\\fx\\repo\\probe\\p1-0.ts' } }] } });
    expect(result.message.content[0].tool_use_id).toBe(edit.message.content[0].id);
    expect(result).toMatchObject({ type: 'user', sessionId: who.conv });
    const usage = JSON.parse(probeRecord('usage', { ...who, tokens: 200_000 }));
    expect(usage).toMatchObject({ type: 'assistant', requestId: 'req_probe_1002', message: { id: 'msg_probe_1002', model: 'claude-opus-5-5', usage: { output_tokens: 200_000 } } });
    expect(edit.uuid).toMatch(/^00000000-0000-4000-8000-\d{12}$/);
    expect(() => probeRecord('nope', who)).toThrow();
  });
  it('the harness runs them on loads whose own lines change nothing watched, and hands the driver the Claude folder', () => {
    const ps1 = readFileSync(new URL('../../../scripts/ui-perf.ps1', import.meta.url), 'utf8').replace(/\r\n/g, '\n');
    expect(ps1).toContain("radarlag = @{ Spec = 'claude-session:8,flood'; Sessions = 9; Wait = 8; StandIn = 'claude-transcripts'; ClaudeDir = $true; Worktrees = $true; StandInArgs = '--collide 0' }");
    expect(ps1).toContain("usagelag = @{ Spec = 'claude-session:8,flood'; Sessions = 9; Wait = 5; StandIn = 'claude-transcripts'; ClaudeDir = $true; Projects = $true }");
    expect(ps1).toContain("if ($L.ClaudeDir) { $argv += @('--claude-dir', $claudeDir) }");
    const drv = readFileSync(new URL('./ui-perf.mjs', import.meta.url), 'utf8');
    expect(drv).toContain("} else if (kase === 'radarlag' || kase === 'usagelag') {");
    // Only the run's own scratch folder is written: the probes' files live under its projects and its worktree.
    const probe = drv.slice(drv.indexOf("} else if (kase === 'radarlag' || kase === 'usagelag') {"), drv.indexOf('} else if (kase in COS_CASES) {'));
    const writes = [...probe.matchAll(/(appendFileSync|writeFileSync|unlinkSync|mkdirSync)\((lead\(pair\.[ab]\)|path\.dirname\(file\)|[^,()]+)/g)].map((w) => w[2].trim());
    expect(writes.length).toBeGreaterThan(5);
    for (const w of writes) expect(['lead(pair.a)', 'lead(pair.b)', 'file', 'path.dirname(file)', 'other', 'otherFile'], w).toContain(w);
  });
});

describe('the buildmap case (C6, C7)', () => {
  it("the plan is C6's 4 phases of 10 tasks in the Build Map's schema, and each flip changes task 1.1's state alone", () => {
    const plan = JSON.parse(buildPlanJson());
    expect(plan.schema).toBe('kaava.build-plan/1');
    expect(plan.phases.map((p) => p.id)).toEqual(['1', '2', '3', '4']);
    expect(plan.tasks).toHaveLength(40);
    expect(new Set(plan.tasks.map((t) => t.id)).size).toBe(40);
    for (const t of plan.tasks) expect(['done', 'working', 'not_started']).toContain(t.state);
    for (const t of plan.tasks) expect(plan.phases.map((p) => p.id)).toContain(t.phase);
    const diff = (a, b) => JSON.parse(a).tasks.filter((t, i) => t.state !== JSON.parse(b).tasks[i].state).map((t) => t.id);
    expect(diff(buildPlanJson({ flip: 1 }), buildPlanJson({ flip: 2 }))).toEqual(['1.1']);
    expect(diff(buildPlanJson({ flip: 2 }), buildPlanJson({ flip: 3 }))).toEqual(['1.1']);
    expect(buildPlanJson({ flip: 2 })).toBe(buildPlanJson());
  });
  it("writes the plan into the case's project folder before the load, and hands the driver its path", () => {
    const ps1 = readFileSync(new URL('../../../scripts/ui-perf.ps1', import.meta.url), 'utf8').replace(/\r\n/g, '\n');
    expect(ps1).toContain("buildmap = @{ Spec = 'idle'; Sessions = 1; Wait = 3; Folders = @('plan'); Plan = $true }");
    const write = ps1.indexOf("if ($L.Plan) { $planFile = Join-Path $folders[0] 'docs\\BUILD-PLAN.json'; node $driver plan $planFile | Out-Null }");
    expect([write > 0, ps1.indexOf('$ids = node $driver load $state') > write]).toEqual([true, true]);
    expect(ps1).toContain("if ($L.Plan) { $argv += @('--plan-file', $planFile) }");
    const drv = readFileSync(new URL('./ui-perf.mjs', import.meta.url), 'utf8');
    expect(drv).toMatch(/^else if \(cmd === 'plan'\) \{$/m);
    const kase = drv.slice(drv.indexOf("} else if (kase === 'buildmap') {"), drv.indexOf("} else if (kase === 'radarlag' || kase === 'usagelag') {"));
    // It writes nothing but the plan file it was given.
    expect([...kase.matchAll(/(writeFileSync|appendFileSync|unlinkSync|mkdirSync)\(([^,]+),/g)].map((m) => m[2])).toEqual(['file']);
  });
});

describe('textOf (the bench output Windows PowerShell wrote)', () => {
  it('reads UTF-16LE with its byte-order mark, and UTF-8 with or without one, the same', () => {
    const text = '[idle] x\n  echo     n=3  p50 0.24 ms  p95 0.48 ms  p99 1.15 ms  max 4.12 ms\n';
    const utf16 = Buffer.concat([Buffer.from([0xff, 0xfe]), Buffer.from(text, 'utf16le')]);
    expect(textOf(utf16)).toBe(text);
    expect(textOf(Buffer.from(`\uFEFF${text}`, 'utf8'))).toBe(text);
    expect(textOf(Buffer.from(text, 'utf8'))).toBe(text);
    expect(textOf(text)).toBe(text);
    expect(parseEcho(utf16)).toEqual([{ name: 'idle', n: 3, p50: 0.24, p95: 0.48, p99: 1.15, max: 4.12 }]);
    expect(parsePeek(Buffer.concat([Buffer.from([0xff, 0xfe]), Buffer.from('  peek     1 peeks: 3.82 frames/s each (41 frames in 10.7 s)', 'utf16le')])).client).toEqual({ peeks: 1, framesPerSecondEach: 3.82, frames: 41, seconds: 10.7 });
  });
});

describe('parsePeek (gate A8)', () => {
  const bench = [
    '[flood] 1 visible + 8 claude-like + 1 flood hidden, each flood peeked at 4 fps, all on this connection',
    '  echo     n=500  p50 0.20 ms  p95 0.31 ms  p99 2.10 ms  max 5.00 ms',
    '  client   3% of one core over 30.2 s',
    '  peek     1 peeks: 3.97 frames/s each (120 frames in 30.2 s)',
  ].join('\r\n');
  const log = [
    'usage: a setting could not be saved (x)',
    'peek: 131 frames; a frame under the session lock p50 85.0 us, p99 412.5 us, max 610.0 us (the last 131), 131 sent in all',
    'peek: 131 frames; its grid copied p50 40.0 us, p99 90.0 us, max 120.0 us (the last 131), 131 sent in all',
  ].join('\n');
  it('reads the frames the client received and the time under the lock the supervisor reported, in ms', () => {
    expect(parsePeek(bench, log)).toEqual({
      client: { peeks: 1, framesPerSecondEach: 3.97, frames: 120, seconds: 30.2 },
      lock: { frames: 131, p50Ms: 0.085, p99Ms: 0.4125, maxMs: 0.61, kept: 131 },
      copy: { frames: 131, p50Ms: 0.04, p99Ms: 0.09, maxMs: 0.12, kept: 131 },
    });
  });
  it('a run without a peek, or a supervisor that reported nothing, is null for that part, not 0', () => {
    expect(parsePeek('[flood] x\n  echo     n=1  p50 1 ms  p95 1 ms  p99 1 ms  max 1 ms', '')).toEqual({ client: null, lock: null, copy: null });
    expect(parsePeek(bench).lock).toBeNull();
  });
  it('takes the last report when there are several (each close of the last peek writes one)', () => {
    const two = `${log}\npeek: 9 frames; a frame under the session lock p50 1.0 us, p99 2.0 us, max 3.0 us (the last 9), 140 sent in all`;
    expect(parsePeek(bench, two).lock).toEqual({ frames: 9, p50Ms: 0.001, p99Ms: 0.002, maxMs: 0.003, kept: 9 });
  });
});

describe('summarize', () => {
  it('gives each measure its median, range and rounds, by bin', () => {
    const runs = [
      { bin: 'a', round: 1, measures: { 'K1.overhead': 6, 'K3.flood-later': [30, 40] } },
      { bin: 'a', round: 2, measures: { 'K1.overhead': 7, 'K3.flood-later': [20] } },
      { bin: 'b', round: 1, measures: { 'K1.overhead': 7.5 } },
    ];
    const s = summarize(runs);
    expect(s.a['K1.overhead']).toEqual({ median: 6.5, min: 6, max: 7, n: 2 });
    expect(s.a['K3.flood-later']).toEqual({ median: 30, min: 20, max: 40, n: 3 });
    expect(s.b['K1.overhead']).toEqual({ median: 7.5, min: 7.5, max: 7.5, n: 1 });
  });
});

// ---------------------------------------------------------------------------------------------
// The foreground guard: ui-perf.ps1 polls the foreground window and the last input while a run is
// live and logs `t_ms phase front lastInputTick`; these turn the log into the run's verdict.

/** A guard log line per sample: [t, phase, front (bool), lastInputTick]. */
const glog = (rows) => rows.map(([t, ph, front, tick]) => `${t}\t${ph}\t${front ? 1 : 0}\t${tick}`).join('\r\n');

describe('parseGuardLog', () => {
  it('reads each sample, CRLF or LF, blank lines ignored', () => {
    expect(parseGuardLog('0.5\tlaunch\t0\t100\r\n\n51.0\tdrive\t1\t4294967295\n')).toEqual([
      { t: 0.5, phase: 'launch', front: false, tick: 100 },
      { t: 51, phase: 'drive', front: true, tick: 4294967295 },
    ]);
  });
  it('rejects a malformed line instead of skipping it', () => {
    expect(() => parseGuardLog('0\tdrive\t2\t5')).toThrow(/line 1/);
    expect(() => parseGuardLog('x\tdrive\t0\t5')).toThrow(/line 1/);
    expect(() => parseGuardLog('0\tdrive\t0\t5\t6')).toThrow(/line 1/);
    expect(() => parseGuardLog('0\tdrive\t0')).toThrow(/line 1/);
    expect(() => parseGuardLog('0\tdrive\t0\t5\t1\t1'), 'a sixth field').toThrow(/line 1/);
    expect(() => parseGuardLog('0\tdrive\t0\t5\t'), 'an empty fifth').toThrow(/line 1/);
  });
  it('reads the fifth field, a window of the run on a monitor, when there is one (older logs have four)', () => {
    expect(parseGuardLog('0.5\tlaunch\t0\t100\t1\n50\tsettle\t0\t100\t0')).toEqual([
      { t: 0.5, phase: 'launch', front: false, tick: 100, shown: true },
      { t: 50, phase: 'settle', front: false, tick: 100, shown: false },
    ]);
  });
});

describe('the CDP port is the run\'s own desktop', () => {
  it('reads the listeners and their parents', () => {
    expect(parsePortOwners('8812 4100\r\n\n 8813 4100 \n')).toEqual([{ pid: 8812, parent: 4100 }, { pid: 8813, parent: 4100 }]);
    expect(parsePortOwners('')).toEqual([]);
    expect(() => parsePortOwners('8812')).toThrow(/line 1/);
    expect(() => parsePortOwners('x 1')).toThrow(/line 1/);
  });
  it("drives only a port whose every listener is the run's desktop or its child", () => {
    expect(cdpOwnedBy([{ pid: 8812, parent: 4100 }], 4100)).toBe(true);
    expect(cdpOwnedBy([{ pid: 4100, parent: 1 }], 4100), 'the desktop itself').toBe(true);
    expect(cdpOwnedBy([], 4100), 'nothing listens').toBe(false);
    expect(cdpOwnedBy([{ pid: 9001, parent: 7000 }], 4100), "another Kaava's browser").toBe(false);
    expect(cdpOwnedBy([{ pid: 8812, parent: 4100 }, { pid: 9001, parent: 7000 }], 4100), 'shared with another').toBe(false);
  });
  it('the driver checks the port before it opens the page, and needs the desktop pid', () => {
    const drv = readFileSync(new URL('./ui-perf.mjs', import.meta.url), 'utf8');
    const cdpFn = drv.slice(drv.indexOf('async function cdp('), drv.indexOf('new WebSocket(target.webSocketDebuggerUrl)'));
    expect(cdpFn).toContain('checkPortOwner(port, desktopPid);');
    expect(drv).toContain('await cdp(Number(f.port), Number(f.desktop))');
  });
  it("counts every strip up as a banner (a hidden pane's is drawn only once shown), and the ones drawn apart", () => {
    const drv = readFileSync(new URL('./ui-perf.mjs', import.meta.url), 'utf8');
    const facts = drv.slice(drv.indexOf('const SHOWN_FACTS = '), drv.indexOf('async function domCount('));
    expect(facts).toContain("banners: document.querySelectorAll('.collision-strip').length,");
    expect(facts).toContain("bannersDrawn: document.querySelectorAll('.coll').length,");
  });
});

describe('the guard acts on its own window only (scripts/ui-perf.ps1)', () => {
  const ps1 = readFileSync(new URL('../../../scripts/ui-perf.ps1', import.meta.url), 'utf8').replace(/\r\n/g, '\n');
  const start = ps1.indexOf("-MemberDefinition @'");
  const end = ps1.indexOf("\n'@", start);
  const native = ps1.slice(start, end);
  const script = ps1.slice(0, start) + ps1.slice(end);
  it('never activates, raises or focuses another window, nor attaches to another thread, nor sends input', () => {
    expect(start).toBeGreaterThan(0);
    for (const call of ['SetForegroundWindow', 'SwitchToThisWindow', 'BringWindowToTop', 'AttachThreadInput', 'SetActiveWindow', 'SetFocus', 'AllowSetForegroundWindow', 'SendInput', 'keybd_event', 'mouse_event', 'PostMessage', 'SendMessage'])
      expect([call, ps1.includes(call)]).toEqual([call, false]);
  });
  it("changes windows only through helpers that first check the window is the run's own", () => {
    for (const raw of ['ShowWindow', 'SetWindowPos', 'SetWindowLongPtr']) {
      // Private to the native block: the script cannot call them.
      expect(native).toMatch(new RegExp(`\\] static extern [\\w.]+ ${raw}\\(`));
      expect([raw, script.includes(`${raw}(`)]).toEqual([raw, false]);
    }
    const fns = [...native.matchAll(/public static \w+ (\w+)\([^)]*\) \{\n([\s\S]*?)\n\}/g)];
    const changing = fns.filter(([, , body]) => /\b(ShowWindow|SetWindowPos|SetWindowLongPtr)\(/.test(body));
    expect(changing.map(([, name]) => name).sort()).toEqual(['Deactivate', 'MakeToolWindow', 'MoveAway']);
    for (const [, name, body] of changing) expect([name, body.trimStart().startsWith('if (!OwnedBy(ours, ourPid)) return')]).toEqual([name, true]);
  });
  it('deactivates by hiding (a minimized window can stay active), makes its windows unactivatable, and stops its own desktop if it stays in front', () => {
    const deactivate = native.slice(native.indexOf('public static int Deactivate('), native.indexOf('const int GWL_EXSTYLE'));
    expect(deactivate).toContain('ShowWindow(ours, 0); // SW_HIDE');
    expect(deactivate).not.toContain('ShowWindow(ours, 6)');
    expect(native).toMatch(/long want = \(ex \| WS_EX_TOOLWINDOW \| WS_EX_NOACTIVATE\) & ~WS_EX_APPWINDOW;/);
    const step = script.slice(script.indexOf('function Step-Guard'), script.indexOf('function Watch-Guard'));
    expect(step).toMatch(/if \(\$still\) \{[\s\S]*?Stop-Process -Id \$g\.Pid -Force/);
    expect(script.match(/Stop-Process -Id ([^ ]+)/g)?.every((m) => /\$(g\.Pid|p\.Id|sup\.Id|dp\.Id|leads\.Id)/.test(m)), 'only processes the run started').toBe(true);
  });
  it('stops checking a window once its desktop has exited or the window is no longer the run\'s (no reports about a dead window)', () => {
    const step = script.slice(script.indexOf('function Step-Guard'), script.indexOf('function Watch-Guard'));
    const recheck = step.slice(step.indexOf('} elseif ('));
    expect(recheck).toMatch(/^\} elseif \(-not \$g\.Gone -and /);
    const gone = recheck.indexOf('if ($g.P.HasExited -or -not [UiPerf.User32]::OwnedBy($g.Handle, $g.Pid)) {');
    expect(gone).toBeGreaterThan(0);
    expect(recheck.slice(gone)).toMatch(/^[^\n]*\{\n\s+\$g\.Gone = \$true/);
    // The moves and the style check come only after it, in its else.
    const otherwise = recheck.indexOf('} else {', gone);
    expect(otherwise).toBeGreaterThan(gone);
    for (const later of ['came back on screen', '::MoveAway(', '::MakeToolWindow(']) expect([later, recheck.indexOf(later) > otherwise]).toEqual([later, true]);
    expect(script).toMatch(/Killed = \$false\n\s+# [^\n]*\n\s+Gone = \$false/);
  });
  it('deactivating never shows a window that was hidden, and a window found in front is described (read-only) in the log', () => {
    const deactivate = native.slice(native.indexOf('public static int Deactivate('), native.indexOf('const int GWL_EXSTYLE'));
    expect(deactivate).toMatch(/bool wasShown = IsWindowVisible\(ours\);\n\s+ShowWindow\(ours, 0\);[^\n]*\n\s+if \(wasShown\) ShowWindow\(ours, 4\);/);
    const step = script.slice(script.indexOf('function Step-Guard'), script.indexOf('function Watch-Guard'));
    expect(step).toMatch(/if \(\$front\) \{\n\s+"  in front at [^\n]*\[UiPerf\.User32\]::Describe\(\$fg, \$g\.Handle\)/);
    const describe = native.slice(native.indexOf('public static string Describe('));
    expect(describe.slice(0, describe.indexOf('\n}'))).not.toMatch(/ShowWindow|SetWindowPos|SetWindowLongPtr/);
  });
  it('names each window of the run that comes onto a monitor, read-only, once per time it comes', () => {
    expect(native).toContain('public static bool OnAMonitor(uint pid) { return WindowOnAMonitor(pid) != System.IntPtr.Zero; }');
    const on = native.slice(native.indexOf('public static System.IntPtr WindowOnAMonitor('));
    expect(on.slice(0, on.indexOf('\n}'))).not.toMatch(/ShowWindow|SetWindowPos|SetWindowLongPtr/);
    const sample = script.slice(script.indexOf('function Add-GuardSample'), script.indexOf('function Step-Guard'));
    expect(sample).toMatch(/if \(\$shown -and -not \$g\.WasShown\) \{ "  on a monitor at [^\n]*::Describe\(\$on, \$g\.Handle\)/);
    expect(sample).toContain('$g.WasShown = $shown');
    // A layered window never given its attributes is never drawn (the single-instance plugin's
    // 18x18 helper, WS_VISIBLE | WS_EX_LAYERED): it is not on a monitor for anyone to see.
    expect(on).toMatch(/if \(\(GetWindowLongPtr\(h, GWL_EXSTYLE\)\.ToInt64\(\) & WS_EX_LAYERED\) != 0 && !GetLayeredWindowAttributes\(h, out key, out alpha, out flags\)\) return true;/);
    expect(sample).toMatch(/`t\$\(\[int\]\$shown\)"\)/);
  });
  it('keeps the scratch supervisor\'s output in its state folder (its open line is E4\'s), and sets -RestoreMode before the load', () => {
    expect(script).toMatch(/kaava-supervisor\.exe'\) -ArgumentList 'run' -PassThru -WindowStyle Hidden -RedirectStandardError \(Join-Path \$state 'supervisor\.err'\) -RedirectStandardOutput \(Join-Path \$state 'supervisor\.out'\)/);
    const set = script.indexOf("if ($mode) { node $driver setting $state restore_mode $mode | Out-Null }");
    // A bin folder's restore-mode.txt overrides it for that bin, so one series can alternate a bin
    // with itself in another mode (a copy of the folder, its own label).
    expect(script).toContain("$mode = $RestoreMode; $modeFile = Join-Path $binDir 'restore-mode.txt'; if (Test-Path $modeFile) { $mode = (Get-Content -LiteralPath $modeFile -Raw).Trim() }");
    const load = script.indexOf('$ids = node $driver load $state');
    expect([set > 0, load > set]).toEqual([true, true]);
    // The tour seen before the load unless -FirstLaunch (the head alone has a tour: K3's flood show).
    const tour = script.indexOf("if (-not $FirstLaunch) { node $driver setting $state tour_seen 1 | Out-Null }");
    expect([tour > 0, load > tour]).toEqual([true, true]);
    expect(script).toMatch(/\[switch\]\$FirstLaunch,/);
    expect(script).toMatch(/\[ValidateSet\('', 'nothing', 'tabs', 'tabs_and_screens'\)\]\[string\]\$RestoreMode = ''/);
  });
  it("starts each run with the bin's GPU caches (warm, the default) and keeps the run's for the next once its desktop is stopped; a bin's first run without them is a warm-up, never counted", () => {
    // A new profile compiles every Graphite pipeline in the run (a split's first show paid ~20 ms
    // for its dimmed panes' one, which an open tour's rise had compiled already: the tour's "speed-up").
    expect(script).toMatch(/\[ValidateSet\('warm', 'cold'\)\]\[string\]\$GpuCache = 'warm',/);
    const dirs = script.slice(script.indexOf('$GpuCacheDirs = '), script.indexOf('\n', script.indexOf('$GpuCacheDirs = ')));
    for (const d of ['EBWebView\\GPUPersistentCache', 'EBWebView\\ShaderCache', 'EBWebView\\Default\\GPUCache', 'EBWebView\\Default\\DawnGraphiteCache']) expect([d, dirs.includes(`'${d}'`)]).toEqual([d, true]);
    const run = script.slice(script.indexOf('function Invoke-UiRun('), script.indexOf('function Invoke-EchoRun('));
    const profile = run.indexOf("$env:WEBVIEW2_USER_DATA_FOLDER = Join-Path $run 'wv2'");
    const seed = run.indexOf("if ((Get-GpuCacheMode $binDir) -eq 'warm') { Copy-GpuCache (Join-Path $binDir 'gpu-cache') $env:WEBVIEW2_USER_DATA_FOLDER }");
    const launch = run.indexOf("$p = Start-Process -FilePath (Join-Path $binDir 'kaava-desktop.exe')");
    expect([profile > 0, seed > profile, launch > seed]).toEqual([true, true, true]);
    const finallyAt = run.indexOf('} finally {');
    const stopped = run.indexOf('Stop-ScratchSupervisor $binDir $state $sup', finallyAt);
    const keep = run.indexOf("if ((Get-GpuCacheMode $binDir) -eq 'warm' -and $p) {", stopped);
    const copy = run.indexOf("Copy-GpuCache $wv2 (Join-Path $binDir 'gpu-cache')", keep);
    expect([run.indexOf('Stop-Process -Id $p.Id -Force', finallyAt) > finallyAt, stopped > finallyAt, keep > stopped, copy > keep]).toEqual([true, true, true, true]);
    // Only once the run's own WebView2 processes (its profile on their command line) are gone: they hold the files.
    expect(run.slice(keep, copy)).toMatch(/Get-CimInstance Win32_Process -Filter "Name='msedgewebview2\.exe'" \| Where-Object \{ "\$\(\$_\.CommandLine\)"\.Contains\(\$wv2\) \}/);
    expect(script).toContain('Copy-Item -LiteralPath $src -Destination $dst -Recurse -Force -ErrorAction Stop');
    // The warm-up's files go under <out>\warmup, which the summary (the top folder's run-*.json) never reads.
    const loop = script.slice(script.indexOf('for ($r = 1; $r -le $Rounds; $r++) {'));
    const warm = loop.indexOf("if ((Get-GpuCacheMode $b) -eq 'warm' -and $kase -ne 'echo' -and -not (Test-Path (Join-Path $b 'gpu-cache'))) {");
    expect([warm > 0, warm < loop.indexOf('for ($attempt = 1; ; $attempt++) {')]).toEqual([true, true]);
    expect(loop.slice(warm, warm + 600)).toContain("$counted = $Out; $Out = Join-Path $counted 'warmup'");
    expect(loop.slice(warm, warm + 900)).toContain('finally { $Out = $counted }');
  });
  it('a bin folder spy-off.txt points that bin supervisor at an empty Claude folder (the Spy and the link see nothing), the stand-in still writing its own', () => {
    const at = script.indexOf('$env:KAAVA_CLAUDE_CONFIG_DIR = $claudeDir');
    const off = script.indexOf("if (Test-Path (Join-Path $binDir 'spy-off.txt')) { $empty = Join-Path $run 'claude-empty'; New-Item -ItemType Directory -Force $empty | Out-Null; $env:KAAVA_CLAUDE_CONFIG_DIR = $empty }");
    expect([at > 0, off > at, script.indexOf('$sup = Start-ScratchSupervisor') > off]).toEqual([true, true, true]);
  });
  it('launches the desktop with KAAVA_HARNESS_WINDOW (off every monitor), the name lib.rs reads, set only around the launch', () => {
    const lib = readFileSync(new URL('../src-tauri/src/lib.rs', import.meta.url), 'utf8');
    expect(lib).toContain('const HARNESS_WINDOW: &str = "KAAVA_HARNESS_WINDOW";');
    const set = script.indexOf('$env:KAAVA_HARNESS_WINDOW = "$(Get-AwayX),$(Get-AwayY)"');
    const launch = script.indexOf("$p = Start-Process -FilePath (Join-Path $binDir 'kaava-desktop.exe') -PassThru");
    const unset = script.indexOf('Remove-Item Env:WEBVIEW2_USER_DATA_FOLDER, Env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS, Env:KAAVA_HARNESS_WINDOW');
    expect([set > 0, launch > set, unset > launch]).toEqual([true, true, true]);
    expect(script.match(/\$env:KAAVA_HARNESS_WINDOW =/g)).toHaveLength(1);
  });
  it('each poll takes every new window of the run (hidden ones too) off the monitors and out of the taskbar, and logs whether one is on a monitor', () => {
    const step = script.slice(script.indexOf('function Step-Guard'), script.indexOf('function Watch-Guard'));
    expect(step).toContain('::TameNew($g.Pid, (Get-AwayX), (Get-AwayY))');
    expect(script).toMatch(/function Add-GuardSample[\s\S]*?OnAMonitor\(\$g\.Pid\)[\s\S]*?`t\$\(\[int\]\$shown\)"\)/);
    // Past every monitor: the virtual screen's left edge plus its width.
    expect(script).toContain('GetSystemMetrics(76) + [UiPerf.User32]::GetSystemMetrics(78)');
  });
});

describe('guardRun', () => {
  const quiet = (from, to, step, phase = 'drive', tick = 7) => {
    const rows = [];
    for (let t = from; t <= to; t += step) rows.push([t, phase, false, tick]);
    return rows;
  };

  it('a run where the window never held the foreground and nobody typed is ok, 0 ms', () => {
    const g = guardRun(parseGuardLog(glog([...quiet(0, 1000, 50, 'settle'), ...quiet(1050, 3000, 50)])));
    expect(g).toMatchObject({ frontMs: 0, incidents: [], inputs: 0, verdict: 'ok' });
  });

  it('holds from the last sample before it took the foreground to the first sample after it gave it back (an upper bound)', () => {
    // in front at 100 and 102 (the re-check right after a hand-back that failed), back at 103
    const rows = [[0, 'launch', false, 7], [50, 'launch', false, 7], [100, 'launch', true, 7], [102, 'launch', true, 7], [103, 'launch', false, 7], [150, 'settle', false, 7]];
    const g = guardRun(parseGuardLog(glog(rows)));
    expect(g.frontMs).toBe(53);
    expect(g.incidents).toEqual([{ at: 100, ms: 53, phase: 'launch' }]);
    expect(g.verdict).toBe('ok');
  });

  it('sums every incident of the run, and fails at more than 200 ms in total, not at exactly 200', () => {
    const at = (t0, ms) => [[t0, 'drive', false, 7], [t0 + 1, 'drive', true, 7], [t0 + ms, 'drive', false, 7]];
    const exactly = guardRun(parseGuardLog(glog([...at(0, 100), ...at(1000, 100)])));
    expect(exactly.frontMs).toBe(200);
    expect(exactly.incidents).toHaveLength(2);
    expect(exactly.verdict).toBe('ok');
    const over = guardRun(parseGuardLog(glog([...at(0, 100), ...at(1000, 101)])));
    expect(over.frontMs).toBe(201);
    expect(over.verdict).toBe('fail-foreground');
    expect(guardRun(parseGuardLog(glog([...at(0, 100), ...at(1000, 101)])), { maxFrontMs: 250 }).verdict).toBe('ok');
  });

  it('a window still in front at the last sample counts up to that sample; in front at the first, from it', () => {
    const g = guardRun(parseGuardLog(glog([[10, 'launch', true, 7], [60, 'launch', false, 7], [900, 'stop', false, 7], [950, 'stop', true, 7], [1000, 'stop', true, 7]])));
    expect(g.incidents).toEqual([{ at: 10, ms: 50, phase: 'launch' }, { at: 950, ms: 100, phase: 'stop' }]);
    expect(g.frontMs).toBe(150);
  });

  it('input while the driver measures means the user was active: the run is retried, not counted', () => {
    const rows = [...quiet(0, 500, 50, 'settle'), ...quiet(550, 1000, 50, 'drive'), [1050, 'drive', false, 9], ...quiet(1100, 2000, 50, 'drive', 9)];
    const g = guardRun(parseGuardLog(glog(rows)));
    expect(g.inputs).toBe(1);
    expect(g.verdict).toBe('retry-user-active');
  });

  it('input before the driver starts (launch, settle, wait) or after it (stop) does not count', () => {
    const rows = [[0, 'launch', false, 1], [50, 'settle', false, 2], [100, 'wait', false, 3], [150, 'drive', false, 3], [200, 'drive', false, 3], [250, 'stop', false, 4]];
    const g = guardRun(parseGuardLog(glog(rows)));
    expect(g.inputs).toBe(0);
    expect(g.verdict).toBe('ok');
  });

  it('the first drive sample is compared with the sample before it, so input between the two counts', () => {
    const g = guardRun(parseGuardLog(glog([[0, 'wait', false, 3], [50, 'drive', false, 4], [100, 'drive', false, 4]])));
    expect(g.inputs).toBe(1);
  });

  it('a run that waited for the user and never reached the driver is skipped', () => {
    const g = guardRun(parseGuardLog(glog([...quiet(0, 500, 50, 'settle'), ...quiet(550, 5000, 50, 'wait'), [5050, 'stop', false, 7]])));
    expect(g.verdict).toBe('skip-user-active');
  });

  it('the foreground failure wins over the user being active', () => {
    const rows = [[0, 'drive', false, 1], [1, 'drive', true, 2], [500, 'drive', false, 2]];
    expect(guardRun(parseGuardLog(glog(rows))).verdict).toBe('fail-foreground');
  });

  it('counts the time a window of the run was on a monitor (an upper bound), and older logs as none', () => {
    const rows = [[0, 'launch', 0, 7, 1], [50, 'launch', 0, 7, 1], [100, 'launch', 0, 7, 0], [5000, 'drive', 0, 7, 0], [5050, 'drive', 0, 7, 1], [5100, 'drive', 0, 7, 0]];
    const g = guardRun(parseGuardLog(rows.map((r) => r.join('\t')).join('\n')));
    expect([g.shownMs, g.shown]).toEqual([200, [{ at: 0, ms: 100, phase: 'launch' }, { at: 5050, ms: 100, phase: 'drive' }]]);
    expect(g.verdict, 'recorded, not a verdict').toBe('ok');
    expect(guardRun(parseGuardLog(glog([[0, 'drive', false, 7], [50, 'drive', false, 7]]))).shownMs).toBe(0);
  });

  it('an empty log is an error, not an ok run', () => {
    expect(() => guardRun([])).toThrow();
  });
});

describe('guardNext', () => {
  it('counts an ok run; retries a user-active run until the retries are spent, then skips it', () => {
    expect(guardNext('ok', 1, 2)).toBe('count');
    expect(guardNext('retry-user-active', 1, 2)).toBe('retry');
    expect(guardNext('retry-user-active', 2, 2)).toBe('retry');
    expect(guardNext('retry-user-active', 3, 2)).toBe('skip');
    expect(guardNext('skip-user-active', 1, 2)).toBe('retry');
    expect(guardNext('skip-user-active', 3, 2)).toBe('skip');
  });
  it('never retries a run that held the foreground too long: it failed', () => {
    expect(guardNext('fail-foreground', 1, 5)).toBe('fail');
  });
  it('an unknown verdict is an error', () => {
    expect(() => guardNext('maybe', 1, 2)).toThrow();
  });
});

describe('idleGate', () => {
  it('goes once the user has been idle for at least the time asked, waits before, skips once the wait is spent', () => {
    expect(idleGate(10_000, 0, { needMs: 10_000, maxWaitMs: 60_000 })).toBe('go');
    expect(idleGate(9_999, 0, { needMs: 10_000, maxWaitMs: 60_000 })).toBe('wait');
    expect(idleGate(9_999, 59_999, { needMs: 10_000, maxWaitMs: 60_000 })).toBe('wait');
    expect(idleGate(9_999, 60_000, { needMs: 10_000, maxWaitMs: 60_000 })).toBe('skip');
  });
});

describe('summarize and the guard', () => {
  it('leaves out runs whose guard did not pass; runs without a guard (older results) still count', () => {
    const runs = [
      { bin: 'a', round: 1, measures: { x: 1 }, guard: { verdict: 'ok', frontMs: 0 } },
      { bin: 'a', round: 1, measures: { x: 100 }, guard: { verdict: 'retry-user-active', frontMs: 0 } },
      { bin: 'a', round: 2, measures: { x: 100 }, guard: { verdict: 'fail-foreground', frontMs: 300 } },
      { bin: 'a', round: 3, measures: { x: 3 } },
    ];
    expect(summarize(runs).a.x).toEqual({ median: 2, min: 1, max: 3, n: 2 });
  });
});

describe('the driver commands', () => {
  const src = readFileSync(new URL('./ui-perf.mjs', import.meta.url), 'utf8').replace(/\r\n/g, '\n');
  it('are one chain: a command runs alone, then the script ends (a second `if` made `load` fall through to the usage and fail every run)', () => {
    expect(src.match(/^if \(cmd === /gm)).toHaveLength(1);
    for (const cmd of ['load', 'setting', 'drive', 'bundle']) expect([cmd, new RegExp(`^(if|else if) \\(cmd === '${cmd}'`, 'm').test(src)]).toEqual([cmd, true]);
  });
  it('an unknown command is the usage', () => {
    const r = spawnSync(process.execPath, [fileURLToPath(new URL('./ui-perf.mjs', import.meta.url)), 'nonsense'], { encoding: 'utf8', timeout: 20_000 });
    expect(r.stderr).toContain('usage:');
  });
});

// ---- Project binders (Task 0: gate W1's load) ----

describe('W1, the binders load', () => {
  it('spreads the signals load over 6 binders, two of 3 roots, every session in one of them', () => {
    expect(W1_LOAD.binders).toHaveLength(6);
    expect(W1_LOAD.binders.filter((b) => b.roots.length === 3)).toHaveLength(2);
    const jobs = parseLoadSpec(W1_LOAD.spec);
    expect(jobs).toHaveLength(9);
    expect(W1_LOAD.cwds).toHaveLength(jobs.length);
    const roots = W1_LOAD.binders.flatMap((b) => b.roots);
    const within = (cwd) => roots.filter((r) => cwd === r || cwd.startsWith(`${r}\\`)).length;
    for (const cwd of W1_LOAD.cwds) expect(within(cwd), cwd).toBeGreaterThan(0);
    // Each binder has a tab, so each switch has something to show.
    for (const b of W1_LOAD.binders) expect(W1_LOAD.cwds.some((c) => b.roots.some((r) => c === r || c.startsWith(`${r}\\`))), b.name).toBe(true);
    // The repository's 4 linked worktrees, one of them Claude Code's, with a tab in it.
    expect(W1_LOAD.worktrees.claude.length + W1_LOAD.worktrees.linked.length).toBe(4);
    expect(W1_LOAD.cwds).toContain(`${W1_LOAD.worktrees.repo}\\.claude\\worktrees\\${W1_LOAD.worktrees.claude[0]}`);
    // No root is another's: one folder, one binder.
    expect(new Set(roots.map((r) => r.toLowerCase())).size).toBe(roots.length);
  });

  it('switches every 10 s through every binder, ending where it started', () => {
    expect(w1Switches(0)).toEqual([]);
    expect(w1Switches(9.999)).toEqual([]);
    expect(w1Switches(10)).toEqual(['Mono']);
    expect(w1Switches(60)).toEqual(['Mono', 'Notes', 'Lab', 'Site', 'Tools', 'Shop']);
    expect(w1Switches(70)).toHaveLength(7);
    expect(new Set(W1_LOAD.order)).toEqual(new Set(W1_LOAD.binders.map((b) => b.name)));
  });

  it("clicks a binder's row, or its primary folder's on a build before binders", () => {
    expect(w1RowNames('Shop')).toEqual(['Shop', 'api']);
    expect(w1RowNames('Mono')).toEqual(['Mono', 'core']);
    expect(w1RowNames('Notes')).toEqual(['Notes', 'notes']);
    expect(() => w1RowNames('Nope')).toThrow(/no binder/);
  });

  it('saves each binder with its roots under the fixture, the primary first', () => {
    const m = w1SaveBinders('C:\\fx');
    expect(m).toHaveLength(6);
    expect(m[0]).toEqual({ type: 'save_binder', name: 'Shop', roots: ['C:\\fx\\shop\\api', 'C:\\fx\\shop\\web', 'C:\\fx\\shop\\infra'] });
  });
});

describe("the 2026-11-28 round's unmeasured gates (C13, C14, C17, V1c, V6, V7, X2, A8's grid, U7's status line)", () => {
  const ps1 = readFileSync(new URL('../../../scripts/ui-perf.ps1', import.meta.url), 'utf8').replace(/\r\n/g, '\n');
  const drv = readFileSync(new URL('./ui-perf.mjs', import.meta.url), 'utf8').replace(/\r\n/g, '\n');
  const load = (kase) => ps1.match(new RegExp(`^  ${kase} += @\\{([^\\n]*)\\}$`, 'm'))?.[1] ?? '';
  const NEW = ['runidle', 'spyrun', 'spyrunstrip', 'spyrunoff', 'reviewcard', 'reviewscrub', 'reviewbig', 'idlebanner', 'peekgrid', 'statuslag', 'plantimeline'];
  it('every new case is a case of the harness with a load, and a case of the driver', () => {
    const cases = ps1.match(/foreach \(\$c in \$Case\) \{ if \(@\(([^)]*)\)/)[1];
    for (const kase of NEW) {
      expect([kase, cases.includes(`'${kase}'`)]).toEqual([kase, true]);
      expect([kase, load(kase).length > 0]).toEqual([kase, true]);
      // The driver's own branch, or the Spy cases' (SPY_CASES).
      expect([kase, drv.includes(`'${kase}'`) || kase in SPY_CASES]).toEqual([kase, true]);
    }
  });
  it('the run stand-in: two steps to the lead, the first ready at once, the second on its turn; never a send', () => {
    const p = JSON.parse(RUN_PLAYBOOK);
    expect(p.schema).toBe('kaava.playbook/1');
    expect(p.steps.map((s) => [s.id, s.to, s.when])).toEqual([
      ['first', 'lead', 'now'],
      ['second', 'step:first', 'finished:first'],
    ]);
    expect(runCheckMsg('C:\\run\\p\\runp')).toEqual({ type: 'run_check', project: 'C:\\run\\p\\runp', playbook: RUN_PLAYBOOK, goal: 'the harness' });
    const run = drv.slice(drv.indexOf("else if (cmd === 'run')"), drv.indexOf("else if (cmd === 'plan')"));
    expect(run).toContain("type: 'run_start'");
    expect(run).not.toMatch(/'compose'|'input'|run_spawn/);
    expect(RUN_STRIP).toEqual({ spyrun: false, spyrunstrip: true, spyrunoff: null, runidle: true });
  });
  it("C14's three cases are spy's load in the same two folders, the run in the project not shown, the shown one, or none", () => {
    for (const kase of ['spyrun', 'spyrunstrip', 'spyrunoff']) expect([kase, load(kase)]).toEqual([kase, expect.stringContaining("Folders = @('runp', 'other')")]);
    expect(load('spyrun')).toContain("Run = 'other'");
    expect(load('spyrunstrip')).toContain("Run = 'runp'");
    expect(load('spyrunoff')).not.toContain('Run =');
    expect(load('spy')).not.toContain('Folders');
  });
  it('the idle cases (C13, X2) wait at their prompt (--idle-after), count the switches after the driver, and count git spawns', () => {
    expect(load('runidle')).toContain("Spec = 'claude-session:8'");
    expect(load('runidle')).toContain("StandInArgs = '--idle-after 5'");
    expect(load('runidle')).toContain("Wake = 'C13'");
    expect(load('idlebanner')).toContain("Spec = 'claude-session:8'");
    expect(load('idlebanner')).toContain('Worktrees = $true; StandInArgs = "--collide $Collide --idle-after 10"');
    expect(load('idlebanner')).toContain("Wake = 'X2'");
    for (const kase of ['idlebanner', 'reviewscrub', 'reviewbig', 'plantimeline', 'runidle']) expect([kase, load(kase)]).toEqual([kase, expect.stringContaining('GitStats = $true')]);
  });
  it("V6's own fixture: one stand-in, its transcript 64 MiB, at its prompt in review_load.py's large repository", () => {
    // A shell first (tab 1, shown), so the stand-in's turn end lands in a tab not shown: Done, reviewable.
    expect(load('reviewbig')).toContain("Spec = 'idle,claude-session:1'; Sessions = 2;");
    expect(load('reviewbig')).toContain("StandInArgs = '--prefill-mib 64 --idle-after 60'"); // 60 s: the turn must end after the desktop is up, or the tab stays Idle
    expect(load('reviewbig')).toContain('Large = $true');
  });
  it('gitSpawnsBetween: the lines in the window only, by call, from either encoding', () => {
    const log = ['peek: 3 frames', 'git spawn 1000 Status', 'git spawn 1500 Blobs', 'git spawn 2000 Status', 'git spawn 999 Head', 'git spawn x Status'].join('\r\n');
    expect(gitSpawnsBetween(log, 1000, 2000)).toEqual({ n: 2, calls: { Status: 1, Blobs: 1 } });
    expect(gitSpawnsBetween(log, 0, 1e13).n).toBe(4);
    expect(gitSpawnsBetween(Buffer.from('\ufeffgit spawn 5 Head\r\n', 'utf16le'), 0, 10)).toEqual({ n: 1, calls: { Head: 1 } });
    expect(gitSpawnsBetween('', 0, 10)).toEqual({ n: 0, calls: {} });
  });
  it("statuslineInput: the fields kaava-statusline keeps, the 5-hour window at the probe's percent", () => {
    const v = JSON.parse(statuslineInput({ session: 'abc-1', pct: 37, resetsAt: 1_800_000_000 }));
    expect(v.session_id).toBe('abc-1');
    expect(v.rate_limits.five_hour).toEqual({ used_percentage: 37, resets_at: 1_800_000_000 });
    expect(v.rate_limits.seven_day.used_percentage).toBe(18.5);
  });
  it("planVersions: 50 versions of the buildmap case's plan, task 1.1 flipping each version", () => {
    const v = planVersions();
    expect(v).toHaveLength(50);
    const state = (k) => JSON.parse(v[k]).tasks.find((t) => t.id === '1.1').state;
    expect([state(0), state(1), state(2), state(49)]).toEqual(['done', 'not_started', 'done', 'not_started']);
    expect(new Set(v).size).toBe(2);
  });
  it('threadCpu: % of a core from 100 ns ticks, per process and thread name; threadMeasures sums each process kind', () => {
    const names = { '1:10': 'gpu/CrGpuMain', '1:11': 'gpu/VizCompositorThread', '2:20': 'renderer/CrRendererMain' };
    const cpu = threadCpu([
      { t: 0, threads: { '1:10': 0, '1:11': 0, '2:20': 0 }, names },
      { t: 10, threads: { '1:10': 1e6, '1:11': 5e5, '2:20': 2e6 } },
    ]);
    expect(cpu.pct).toBe(3.5);
    expect(cpu.byThread).toEqual([
      { name: 'renderer/CrRendererMain', threads: 1, pct: 2 },
      { name: 'gpu/CrGpuMain', threads: 1, pct: 1 },
      { name: 'gpu/VizCompositorThread', threads: 1, pct: 0.5 },
    ]);
    expect(threadMeasures(cpu)).toEqual({ 'T.all': 3.5, 'T.renderer/CrRendererMain': 2, 'T.gpu/CrGpuMain': 1, 'T.gpu/VizCompositorThread': 0.5, 'T.renderer': 2, 'T.gpu': 1.5 });
  });
  it("webviewKind: Chromium's --type, the GPU process as gpu, none as the browser", () => {
    expect(webviewKind('"msedgewebview2.exe" --embedded-browser-webview=1 --user-data-dir=C:\\x')).toBe('browser');
    expect(webviewKind('msedgewebview2.exe --type=gpu-process --gpu-preferences=x')).toBe('gpu');
    expect(webviewKind('msedgewebview2.exe --type=renderer --x')).toBe('renderer');
    expect(webviewKind('msedgewebview2.exe --type=utility --utility-sub-type=network.mojom.NetworkService')).toBe('utility');
    expect(webviewKind('msedgewebview2.exe --type=crashpad-handler')).toBe('crashpad');
    expect(webviewKind(null)).toBe('browser');
  });
  it("switchMeasures names its measures for the case's gate (C13, X2), E2 by default", () => {
    const r = switchRate([{ t: 0, threads: { 1: 0 }, names: { 1: 'radar' } }, { t: 10, threads: { 1: 0 } }]);
    expect(switchMeasures(r, 'X2')).toEqual({ 'X2.supervisorSwitchesPerSec': 0, 'X2.thread.radar': 0 });
    expect(Object.keys(switchMeasures(r))).toEqual(['E2.supervisorSwitchesPerSec', 'E2.thread.radar']);
  });
  it('the measure lock is taken before anything is built or measured, and -ProfiledPair needs exactly two bins', () => {
    const lock = ps1.indexOf('$script:MeasureLock = Enter-MeasureLock');
    expect([lock > 0, lock < ps1.indexOf('if ($Bin.Count -eq 0) { $Bin = @(Build-Bin')]).toEqual([true, true]);
    expect(ps1).toMatch(/if \(\$ProfiledPair -and \$Bin\.Count -ne 2\) \{ throw/);
  });
});

describe("the Chief of Staff's cases (CS5, CS6, CS8)", () => {
  const ps1 = readFileSync(new URL('../../../scripts/ui-perf.ps1', import.meta.url), 'utf8').replace(/\r\n/g, '\n');
  const driver = readFileSync(new URL('./ui-perf.mjs', import.meta.url), 'utf8').replace(/\r\n/g, '\n');
  it('a v2 plan of 12 tickets, 3 leads owning them in turn, chained per area, one working per lead', () => {
    const md = cosPlanMd();
    const plan = JSON.parse(md.split('```json\n')[1].split('\n```')[0]);
    expect([plan.schema, plan.cos.folder, plan.phases[0].spec]).toEqual(['kaava.build-plan/2', COS_GOAL, `${COS_GOAL}/spec.md`]);
    expect(plan.tasks).toHaveLength(12);
    expect(new Set(plan.tasks.map((t) => t.owner))).toEqual(new Set(COS_LEADS));
    expect(plan.tasks.filter((t) => t.state === 'working').map((t) => t.owner).sort()).toEqual([...COS_LEADS].sort());
    for (const t of plan.tasks) for (const a of t.after ?? []) expect(plan.tasks.findIndex((x) => x.id === a)).toBeLessThan(plan.tasks.indexOf(t)); // no cycle
    expect(Object.keys(cosFolderFiles())).toEqual([`${COS_GOAL}/spec.md`, ...plan.tasks.map((t) => t.ticket)]);
  });
  it('a stand-in lead line is one strict report line: started, then heartbeats and a done every third', () => {
    const at = Date.UTC(2026, 10, 28, 14, 0);
    const lines = [0, 1, 2, 3].map((n) => cosReportLine('kaava-docs-lead', n, at + n * 60_000));
    for (const l of lines) expect(l.endsWith('\n') && l.split('\n').length === 2).toBe(true);
    const parsed = lines.map((l) => JSON.parse(l));
    expect(parsed.map((p) => p.kind)).toEqual(['started', 'heartbeat', 'heartbeat', 'done']);
    expect(parsed[3]).toMatchObject({ v: 1, lead: 'kaava-docs-lead', ticket: 'T04', at: '2026-11-28T14:03:00.000Z' });
    expect(parsed[1].ticket).toBeUndefined();
  });
  it('reads the kaava:cosgraph measures: the first render, then the slowest re-render', () => {
    expect(cosGraphMeasures([{ name: 'kaava:switch', duration: 5 }])).toBeNull();
    expect(cosGraphMeasures([{ name: 'kaava:cosgraph', duration: 31.24, detail: { nodes: 700, tickets: 60 } }, { name: 'kaava:cosgraph', duration: 4 }, { name: 'kaava:cosgraph', duration: 9.06 }])).toEqual({ firstMs: 31.2, rerenders: 2, rerenderMaxMs: 9.1, nodes: 700, tickets: 60 });
  });
  it('the cases are known to ui-perf.ps1 and the driver, with stand-in leads only (no real Claude)', () => {
    expect(COS_CASES).toEqual({ cosidle: 'CS5', cosrun: 'CS6', cosbase: 'CS6', cos60: 'CS8', coslag: 'CS9', smart4: 'SM1', smart40: 'SM1', cmidle: 'CM5' });
    for (const c of Object.keys(COS_CASES)) {
      expect(ps1).toMatch(new RegExp(`'${c}'[,)]`));
      expect(ps1).toMatch(new RegExp(`^  ${c} +=? ?@\\{[^\\n]*Cos = \\$true`, 'm'));
      expect(ps1).toContain(`'${c}'`);
    }
    expect(ps1).toMatch(/^  cosidle +=? ?@\{[^\n]*Wake = 'CS5'/m);
    expect(ps1).toMatch(/^  cosrun +=? ?@\{[^\n]*CosLeads = 60/m);
    expect(ps1).toContain('node $driver cosfolder');
    expect(driver).toMatch(/cmd === 'cosleads'/);
    expect(driver).toContain('kaava:cosgraph');
    expect(driver).toContain('} else if (kase in COS_CASES) {');
  });
});

describe("the overnight round's harness gaps (V6's fixture, CS6's baseline, CS8 at 60, CS9, SM1)", () => {
  const ps1 = readFileSync(new URL('../../../scripts/ui-perf.ps1', import.meta.url), 'utf8').replace(/\r\n/g, '\n');
  const driver = readFileSync(new URL('./ui-perf.mjs', import.meta.url), 'utf8').replace(/\r\n/g, '\n');
  const load = (kase) => ps1.match(new RegExp(`^  ${kase} += @\\{([^\\n]*)\\}$`, 'm'))?.[1] ?? '';
  const NEW = ['cosbase', 'cos60', 'coslag', 'smart4', 'smart40'];
  it('every new case is a case of the harness with a load, and a Chief of Staff case of the driver', () => {
    const cases = ps1.match(/foreach \(\$c in \$Case\) \{ if \(@\(([^)]*)\)/)[1];
    for (const kase of NEW) {
      expect([kase, cases.includes(`'${kase}'`)]).toEqual([kase, true]);
      expect([kase, load(kase).length > 0]).toEqual([kase, true]);
      expect([kase, kase in COS_CASES]).toEqual([kase, true]);
      // The harness header names it.
      expect([kase, new RegExp(`^    ${kase} +\\S`, 'm').test(ps1)]).toEqual([kase, true]);
    }
  });
  it("cosbase is cosrun's load with the leads off, and nothing else changed", () => {
    expect(load('cosbase')).toBe(load('cosrun').replace('; CosLeads = 60', ''));
    expect(load('cosbase')).not.toContain('CosLeads');
  });
  it('cos60: a 60-ticket plan and leads reporting every 10 s, both told the 60', () => {
    expect(load('cos60')).toContain('CosTickets = 60; CosLeads = 10');
    expect(ps1).toContain("$cosTickets = if ($L.CosTickets) { @('--tickets', \"$($L.CosTickets)\") } else { @() }");
    expect(ps1).toContain('node $driver cosfolder $folders[0] @cosTickets');
    expect(ps1).toContain("if ($L.CosTickets) { $leadsArgs += @('--tickets', \"$($L.CosTickets)\") }");
    const md = cosPlanMd({ tickets: 60 });
    const plan = JSON.parse(md.split('```json\n')[1].split('\n```')[0]);
    expect(plan.tasks).toHaveLength(60);
    expect(plan.tasks.at(-1).id).toBe('T60');
    expect(Object.keys(cosFolderFiles({ tickets: 60 }))).toHaveLength(61);
    // A line's ticket is one of the plan's.
    const tickets = new Set(plan.tasks.map((t) => t.id));
    for (let n = 0; n < 130; n++) {
      const l = JSON.parse(cosReportLine('kaava-docs-lead', n, Date.UTC(2026, 10, 29), { tickets: 60 }));
      if (l.ticket) expect(tickets.has(l.ticket)).toBe(true);
    }
    expect(JSON.parse(cosReportLine('kaava-docs-lead', 59, 0, { tickets: 60 })).ticket).toBeUndefined(); // a heartbeat
    expect(JSON.parse(cosReportLine('kaava-docs-lead', 57, 0, { tickets: 60 })).ticket).toBe('T58');
    expect(driver).toContain("} else if (kase === 'cos60') {");
    expect(driver).toContain("M['CS8.rerenderMs']");
  });
  it('coslag: one stand-in whose turns end, in the Chief of Staff project; the driver writes both probes', () => {
    expect(load('coslag')).toContain("Spec = 'claude-session:1'; Sessions = 1;");
    expect(load('coslag')).toContain("StandInArgs = '--turn-every 12'");
    expect(load('coslag')).toContain('ClaudeDir = $true');
    expect(load('coslag')).not.toContain('CosLeads');
    expect(ps1).toContain(`if ($L.Cos) { $argv += @('--cos-project', (Join-Path $run "p\\$($L.Folders[0])")) }`);
    const branch = driver.slice(driver.indexOf("} else if (kase === 'coslag') {"), driver.indexOf("} else if (kase === 'smart4' || kase === 'smart40') {"));
    expect(branch).toContain("M['CS9.boardMs']");
    expect(branch).toContain("M['CS9.panelMs']");
    // The lead is the stand-in, never a new tab (option 0: claude --worktree); Fill the composer types nothing.
    expect(branch).toContain(`.find((o) => o.value !== '0')`);
    expect(branch).not.toMatch(/'compose'|type: 'input'|send_input|run_start/);
    // Only the run's own scratch files are written: a lead's report file, the stand-in's transcript.
    const writes = [...branch.matchAll(/(appendFileSync|writeFileSync|unlinkSync|mkdirSync|rmSync)\(([^,]+),/g)].map((w) => w[2].trim());
    expect(writes).toEqual(['path.join(reports', 'file']);
  });
  it("CS9's probe lines: a board line naming its probe; a reply whose kaava-questions block is one round", () => {
    const at = Date.UTC(2026, 10, 29, 3, 0);
    const b = cosProbeLine('kaava-desktop-lead', 3, at);
    expect(b.endsWith('\n') && b.split('\n').length === 2).toBe(true);
    expect(JSON.parse(b)).toEqual({ v: 1, at: '2026-11-29T03:00:00.000Z', lead: 'kaava-desktop-lead', kind: 'started', ticket: 'T04', outcome: 'probe 3', running: 1, out: 3 });
    const text = cosQuestionsText(2);
    const block = JSON.parse(text.split('```kaava-questions\n')[1].split('\n```')[0]);
    expect(block).toEqual({ round: 2, questions: [{ n: 1, q: 'Probe question 2 of the harness', recommended: 'Yes', why: 'made up' }], done: false, summary: null });
    const r = JSON.parse(probeRecord('questions', { conv: 'c-1', cwd: 'C:\\p', tag: 1002, text, at: '2026-11-29T03:00:01.000Z' }));
    expect([r.type, r.isSidechain, r.sessionId, r.timestamp, r.message.content[0]]).toEqual(['assistant', false, 'c-1', '2026-11-29T03:00:01.000Z', { type: 'text', text }]);
  });
  it("probeLead: the one stand-in's lead transcript, not a subagent's or the plugin noise's", () => {
    const id = '0123abcd-0000-4000-8000-000000000001.jsonl';
    expect(probeLead([{ name: 'b', files: ['agent-00000aa.jsonl', id] }, { name: 'a', files: ['agent-1.jsonl'] }])).toEqual({ folder: 'b', a: id });
    expect(probeLead([{ name: 'a', files: ['agent-1.jsonl', '0123abcd-0000-4000-8000-000000000001'] }])).toBeNull();
  });
  it('SM1: smart4 and smart40 differ only in their spawns: the stand-ins\' subagents and the leads\' spawned', () => {
    expect(load('smart4')).toContain("StandInArgs = '--subagents 4'");
    expect(load('smart40')).toContain("StandInArgs = '--subagents 40'");
    expect(load('smart40')).toBe(load('smart4').replace("'--subagents 4'", "'--subagents 40'").replace('CosSpawns = 4;', 'CosSpawns = 40;'));
    expect(load('smart4')).toContain("CosLeads = 60; CosSpawns = 4; Wake = 'SM1'");
    expect(ps1).toContain("if ($L.CosSpawns) { $leadsArgs += @('--spawns', \"$($L.CosSpawns)\") }");
    expect(driver).toContain("M[`${gate}.uiMsgsPerSec`]");
  });
  it("a Smart lead's lines name every spawn in turn, 16 a line at most, with its spend", () => {
    expect(COS_SPAWNED_PER_LINE).toBe(16);
    const seen = new Set();
    for (let n = 0; n < 3; n++) {
      const l = JSON.parse(cosReportLine('kaava-supervisor-lead', n, 0, { spawns: 40 }));
      expect(l.spawned).toHaveLength(16);
      expect(l.spend).toEqual({ tokens: null, est: true });
      for (const sp of l.spawned) seen.add(sp.tokens);
    }
    expect(seen.size).toBe(40); // every spawn within ceil(40 / 16) lines
    expect(cosSpawned(0, 4)).toHaveLength(4);
    expect(cosSpawned(1, 4).map((x) => x.tokens)).toEqual([1000, 1001, 1002, 1003]);
    expect(cosSpawned(0, 40)[4]).toMatchObject({ outcome: 'retried', tries: 2, model: 'sonnet', ticket: 'T05' });
    expect(JSON.parse(cosReportLine('kaava-supervisor-lead', 1, 0)).spawned).toBeUndefined(); // cosrun's lines unchanged
  });
});
