// The supervisor's engine against a reference xterm.js (docs/plans/2026-11-23-headless-vt.md,
// Task 5, gate G8). For each recorded session (crates/kaava-supervisor/fixtures/vt/<name>.bin,
// 120x30, see tests/capture_fixtures.rs there) the engine's snapshot (`<name>.snap`) and its own
// grid (`<name>.grid`, canonical text) are committed by tests/snapshot_fixtures.rs. Here:
// - a reference terminal is fed the raw stream;
// - a fresh terminal is given FULL_RESET (as a tab is before a replay) and then the snapshot;
// - both are dumped canonically (scripts/xterm-dump.mjs) and must be equal, every cell strictly
//   (erased and written cells told apart), plus cursor, saved cursor, modes, title;
// - the engine's own grid must equal the reference's newest lines.
// No supervisor runs: the fixtures are committed.
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { canonical, feed, makeTerminal, write } from '../scripts/xterm-dump.mjs';
import { FULL_RESET } from './session';

const FIXTURES = ['claude-like', 'flood-tail', 'torture'];
const COLS = 120;
const ROWS = 30;
const vt = (file: string) => fileURLToPath(new URL(`../../../crates/kaava-supervisor/fixtures/vt/${file}`, import.meta.url));

interface Dump {
  lines: string[];
  rest: string[];
}

function parse(text: string): Dump {
  const all = text.trimEnd().split('\n');
  return { lines: all.filter((l) => l.startsWith('line ')), rest: all.filter((l) => !l.startsWith('line ')) };
}

/**
 * The one difference the engine still has, until Task 6: alacritty marks a wrapped line on the
 * row that continues below, xterm.js on the row that continues above; after the torture stream's
 * scroll region moves a wrapped line's rows apart, the two disagree about the row now below it
 * (the research measured exactly this one). P7 makes the engine keep xterm.js's flag: Task 6
 * deletes this entry. Any other difference, or this one going away, fails the test.
 */
const KNOWN: Record<string, string[]> = {
  torture: ['line -28: isWrapped 0 in the reference, 1 here'],
};

/** Every difference, bottom-aligned over `other`'s lines (all of them when `whole`). */
function differences(ref: Dump, other: Dump, whole: boolean): string[] {
  const found: string[] = [];
  if (whole && ref.lines.length !== other.lines.length) found.push(`${ref.lines.length} lines in the reference, ${other.lines.length} here`);
  if (other.lines.length > ref.lines.length) found.push(`${other.lines.length} lines, more than the reference's ${ref.lines.length}`);
  for (let k = 1; k <= Math.min(ref.lines.length, other.lines.length); k++) {
    const [a, b] = [ref.lines[ref.lines.length - k], other.lines[other.lines.length - k]];
    if (a === b) continue;
    // `line <isWrapped> <cells>`: the cells, then the flag.
    if (a.slice(7) !== b.slice(7)) found.push(`line -${k} differs:\n  reference: ${a}\n  this:      ${b}`);
    else found.push(`line -${k}: isWrapped ${a[5]} in the reference, ${b[5]} here`);
  }
  for (let i = 0; i < Math.max(ref.rest.length, other.rest.length); i++) {
    if (ref.rest[i] !== other.rest[i]) found.push(`state differs:\n  reference: ${ref.rest[i]}\n  this:      ${other.rest[i]}`);
  }
  return found;
}

async function reference(name: string): Promise<Dump> {
  const t = makeTerminal(COLS, ROWS);
  await feed(t, readFileSync(vt(`${name}.bin`)));
  return parse(canonical(t));
}

describe.each(FIXTURES)('%s', { timeout: 120_000 }, (name) => {
  it("a terminal given the engine's snapshot equals one given the raw stream", async () => {
    const ref = await reference(name);
    const t = makeTerminal(COLS, ROWS);
    await write(t, FULL_RESET);
    await write(t, readFileSync(vt(`${name}.snap`)));
    expect(differences(ref, parse(canonical(t)), true)).toEqual(KNOWN[name] ?? []);
  });

  it("the engine's own grid equals the reference's newest lines", async () => {
    const ref = await reference(name);
    const engine = parse(readFileSync(vt(`${name}.grid`), 'utf8'));
    expect(engine.lines.length).toBeGreaterThanOrEqual(ROWS);
    expect(differences(ref, engine, false)).toEqual(KNOWN[name] ?? []);
  });
});

describe('the reference is configured as Kaava is', () => {
  const main = readFileSync(fileURLToPath(new URL('./main.ts', import.meta.url)), 'utf8');

  it('main.ts sets no option that puts xterm.js on another resize or reflow path', () => {
    // The engine ports xterm.js 6.0.0's resize as Kaava runs it (Task 6): windowsPty and windowsMode
    // take another path, reflowCursorLine another reflow.
    expect(main).not.toMatch(/windowsPty|windowsMode|reflowCursorLine/);
  });

  it('main.ts uses the unicode11 widths the engine has', () => {
    expect(main).toMatch(/unicode\.activeVersion = '11'/);
    expect(main).toMatch(/scrollback: 10_000/);
  });
});
