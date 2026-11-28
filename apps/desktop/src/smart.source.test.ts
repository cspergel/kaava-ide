// Smart mode's desktop gates, by their source (the Chief of Staff plan, Part S, §S.6):
// - **SM1 / CS5:** no timer, interval or animation frame in Smart mode's files: the Spend view
//   renders on its signals only, and adds no read of its own (the leads' report files are the feed).
// - **SM3:** no file types: the only message sent is the drill-down's `spawn_facts` (a read, on the
//   click); Ask the lead to wrap up fills the composer (`fill`), never sends.
// - **SM4:** nothing names `CLAUDE_CODE_EFFORT_LEVEL`, `availableModels` or `deniedModels`.
// - **The lazy rule (K7):** the chunks value-import no signal, no protocol and not the main module.
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';

const src = path.dirname(fileURLToPath(import.meta.url));
const read = (f: string): string => readFileSync(path.join(src, f), 'utf8').replace(/\/\/.*$|\/\*[\s\S]*?\*\//gm, '');
const FILES = ['state/spend.ts', 'ui/CosSpend.tsx', 'ui/SmartLead.tsx'];

describe("Smart mode's files", () => {
  it.each(FILES)('%s arms no timer and types nothing', (f) => {
    const code = read(f);
    expect(code).not.toMatch(/setTimeout|setInterval|requestAnimationFrame|requestIdleCallback/);
    expect(code).not.toMatch(/type:\s*'(input|compose|send_held|send_input)'/);
    expect(code).not.toMatch(/\.(submit|sendNow|typeIn)\(|type_checked|send_input/);
    expect(code).not.toMatch(/\/model\b|\/effort\b/);
    expect(code).not.toMatch(/CLAUDE_CODE_EFFORT_LEVEL|availableModels|deniedModels/);
  });
  it('sends only spawn_facts, and only from the Spend view', () => {
    const sent = (f: string): string[] => [...read(f).matchAll(/type: '(\w+)'/g)].map((m) => m[1]);
    expect(sent('ui/CosSpend.tsx')).toEqual(['spawn_facts']);
    expect(sent('ui/SmartLead.tsx')).toEqual([]);
    expect(read('ui/SmartLead.tsx')).not.toMatch(/\bsend\b/);
    expect(read('ui/CosSpend.tsx')).toMatch(/fill\(store, wrapUp\(/);
  });
  it.each(FILES)('%s value-imports no signal, no protocol, not the main module', (f) => {
    const values = [...read(f).matchAll(/^import\s+(?!type\b)[^;]*?from\s+'([^']+)'/gm)].map((m) => m[1]);
    expect(values.filter((v) => /@preact\/signals|\/protocol$|\/main$|\/state\/cos$|^\.\/cos$/.test(v)), f).toEqual([]);
  });
  it('Team Builder and the Graph view load them lazily', () => {
    expect(read('ui/TeamBuilder.tsx')).toMatch(/import\('\.\/SmartLead'\)/);
    expect(read('ui/TeamBuilder.tsx')).not.toMatch(/^import\s+(?!type\b).*'\.\/SmartLead'/m);
    expect(read('ui/BuildMapGraph.tsx')).toMatch(/import\('\.\/CosSpend'\)/);
    expect(read('ui/BuildMapGraph.tsx')).not.toMatch(/^import\s+(?!type\b).*'\.\/CosSpend'/m);
  });
});
