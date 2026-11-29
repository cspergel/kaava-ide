// The Chief of Staff's desktop views, by their source (the plan's CS1 and CS5; lane CS-C's files):
// - **CS1, never types without a click:** no file sends a message that types (`input`, `compose`,
//   a composer's `submit`, `sendNow`), and none says `/model` or `/effort`; a button fills the
//   composer (`play`), and the user's Enter sends it. The only messages sent are the watch, its end
//   and an offer's dismissal (state/cos.ts).
// - **CS5, idle costs nothing:** no timer, no animation frame, no interval anywhere in them (lateness
//   is computed when a view renders); their CSS animates nothing.
// - **The lazy rule (K7):** the chunks import no signal, no protocol and not the main module (types only).
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';

const src = path.dirname(fileURLToPath(import.meta.url));
const read = (f: string): string => readFileSync(path.join(src, f), 'utf8').replace(/\/\/.*$|\/\*[\s\S]*?\*\//gm, '');

const STATE = ['state/cos.ts'];
const LAZY = ['state/cosView.ts', 'state/frontier.ts', 'ui/cosFill.ts', 'ui/cos-css.ts', 'ui/CosBoard.tsx', 'ui/BuildMapGraph.tsx', 'ui/GraphDetail.tsx', 'ui/CosLog.tsx', 'ui/Offers.tsx', 'ui/ReviewAxes.tsx'];

describe('CS1: nothing types without the user', () => {
  it.each([...STATE, ...LAZY])('%s sends nothing that types, and never names /model or /effort', (f) => {
    const code = read(f);
    expect(code).not.toMatch(/type:\s*'(input|compose|send_held|send_input)'/);
    expect(code).not.toMatch(/\.(submit|sendNow|typeIn)\(|type_checked|send_input/);
    expect(code).not.toMatch(/\/model\b|\/effort\b/);
  });
  it('sends only the watch, its end and a dismissal', () => {
    expect([...new Set([...read('state/cos.ts').matchAll(/type: '(\w+)'/g)].map((m) => m[1]))].sort()).toEqual(['cos', 'offer_dismiss', 'unwatch_cos', 'watch_cos']);
    for (const f of LAZY) expect(read(f), f).not.toMatch(/\bsend\(/);
  });
});

describe('CS5: no timer', () => {
  it.each([...STATE, ...LAZY])('%s arms no timer', (f) => {
    expect(read(f)).not.toMatch(/setTimeout|setInterval|requestAnimationFrame|requestIdleCallback/);
  });
  it('animates nothing in its CSS', () => {
    expect(read('ui/cosgraph.css')).not.toMatch(/animation|transition|@keyframes/);
  });
});

describe('the lazy rule', () => {
  it.each(LAZY)('%s value-imports no signal, no protocol, not the main module', (f) => {
    const values = [...read(f).matchAll(/^import\s+(?!type\b)[^;]*?from\s+'([^']+)'/gm)].map((m) => m[1]);
    expect(values.filter((v) => /@preact\/signals|\/protocol$|\/main$|\/state\/cos$|^\.\/cos$/.test(v)), f).toEqual([]);
  });
});
