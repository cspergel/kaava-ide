import { describe, expect, it } from 'vitest';
import {
  G7_ORDERS,
  claudeLikeText,
  countNodes,
  g7Cases,
  median,
  metricDeltas,
  parseEcho,
  parseLoadSpec,
  summarize,
  verdict,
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
