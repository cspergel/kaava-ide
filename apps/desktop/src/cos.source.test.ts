// The Chief of Staff's desktop views, by their source (the plan's CS1 and CS5; lane CS-C's files):
// - **CS1, never types without a click:** no file sends a message that types (`input`, `compose`,
//   a composer's `submit`, `sendNow`), and none says `/model` or `/effort`; a button fills the
//   composer (`play`), and the user's Enter sends it. The only messages sent are the watch, its end
//   and an offer's dismissal (state/cos.ts). One exception, the user's decision of 2026-11-30
//   ("Approve/Answer sends"): a question's or offer's Answer, Confirm, Acknowledge or Accept is the
//   user's send, through ui/cosAnswer.ts alone (the composer's `deliver`); everything else still
//   only fills (the last describe).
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
const LAZY = ['state/cosView.ts', 'state/frontier.ts', 'ui/cosFill.ts', 'ui/cosAnswer.ts', 'ui/cos-css.ts', 'ui/CosBoard.tsx', 'ui/BuildMapGraph.tsx', 'ui/GraphDetail.tsx', 'ui/CosLog.tsx', 'ui/Offers.tsx', 'ui/ReviewAxes.tsx'];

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

// Change requests and mockups (docs/plans/2026-11-29-change-requests-and-mockups.md, CM1, CM5): the
// sheets, the Build Map's change parts and their models type nothing (a button fills the composer);
// the only messages are the inbox's, an image read's and a capture's; no timer; the lazy rule.
const CHANGES = ['state/changes.ts', 'state/mockups.ts', 'state/mockupText.ts', 'ui/CosChange.tsx', 'ui/CosChanges.tsx', 'ui/MockupCompare.tsx', 'ui/GraphDetail.tsx', 'ui/briefTweak.ts'];

describe('CM1: change requests and mockups never type without a click', () => {
  it.each(CHANGES)('%s sends nothing that types, and never names /model or /effort', (f) => {
    const code = read(f);
    expect(code).not.toMatch(/type:\s*'(input|compose|send_held|send_input)'/);
    expect(code).not.toMatch(/\.(submit|sendNow|typeIn)\(|type_checked|send_input/);
    expect(code).not.toMatch(/\/model\b|\/effort\b/);
  });
  it('sends only the inbox, image and capture messages, from state/mockups.ts alone', () => {
    expect([...new Set([...read('state/mockups.ts').matchAll(/send\(\{ type: '(\w+)'/g)].map((m) => m[1]))].sort()).toEqual(['capture', 'capture_allow', 'capture_hand', 'image_read', 'inbox_remove', 'inbox_stage']);
    for (const f of CHANGES.filter((x) => x !== 'state/mockups.ts' && x !== 'ui/briefTweak.ts')) expect(read(f), f).not.toMatch(/\bsend\(|runsLink\.send/);
  });
  it.each(CHANGES)('%s arms no timer (CM5)', (f) => {
    expect(read(f)).not.toMatch(/setTimeout|setInterval|requestAnimationFrame|requestIdleCallback/);
  });
  it.each(CHANGES)('%s value-imports no signal, no protocol, not the main module', (f) => {
    const values = [...read(f).matchAll(/^import\s+(?!type\b)[^;]*?from\s+'([^']+)'/gm)].map((m) => m[1]);
    expect(values.filter((v) => /@preact\/signals|\/protocol$|\/main$|\/state\/cos$|^\.\/cos$/.test(v)), f).toEqual([]);
  });
  it('animates nothing in the mockups CSS', () => {
    expect(read('ui/lookcompare.css')).not.toMatch(/animation|transition|@keyframes/);
  });
});

// The user's decision, 2026-11-30: "Approve/Answer sends". The first greenfield run's Approve only
// filled a composer that was not shown, so nothing reached the lead. Only these answer buttons
// send, and only through ui/cosAnswer.ts; Decline…, Let it run…, goals, briefs and every other
// prompt still only fill (the CS1 and CM1 checks above, on every other file).
describe('Approve/Answer sends: only the answer buttons, only through ui/cosAnswer.ts', () => {
  const ALL = [...new Set([...STATE, ...LAZY, ...CHANGES, 'ui/Questions.tsx', 'ui/CosStart.tsx', 'ui/CosBuild.tsx', 'ui/CosSpend.tsx'])];
  it('only ui/cosAnswer.ts delivers, at one place', () => {
    for (const f of ALL.filter((x) => x !== 'ui/cosAnswer.ts')) expect(read(f), f).not.toMatch(/\.deliver\(/);
    expect(read('ui/cosAnswer.ts').match(/\.deliver\(/g)).toHaveLength(1);
  });
  it("the offers' cards send only Acknowledge and an offer's Accept; Decline… and Let it run… fill", () => {
    const offers = read('ui/Offers.tsx');
    expect([...offers.matchAll(/\b(send\w+)\(store/g)].map((m) => m[1]).sort()).toEqual(['sendAck', 'sendOffer']);
    expect(offers).not.toMatch(/answerLead/);
    expect(offers).toMatch(/fill\(store, say\.decline\(/);
    expect(offers).toMatch(/fill\(store, say\.allow\(/);
    const answers = read('ui/cosAnswer.ts');
    expect([...answers.matchAll(/text: say\.(\w+)/g)].map((m) => m[1]).sort(), 'the texts sent: an ack, an accepted offer').toEqual(['ack', 'offer']);
  });
  it('the questions panel sends only Answer and Confirm, through its `answer`', () => {
    const q = read('ui/Questions.tsx');
    expect(q).not.toMatch(/\bfill\b/);
    expect(q.match(/onClick=\{\(\) => send\(/g)).toHaveLength(2);
  });
});
