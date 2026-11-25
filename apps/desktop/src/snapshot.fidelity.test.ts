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
    expect(differences(ref, parse(canonical(t)), true)).toEqual([]);
  });

  it("the engine's own grid equals the reference's newest lines", async () => {
    const ref = await reference(name);
    const engine = parse(readFileSync(vt(`${name}.grid`), 'utf8'));
    expect(engine.lines.length).toBeGreaterThanOrEqual(ROWS);
    expect(differences(ref, engine, false)).toEqual([]);
  });
});

/**
 * The view-only reset a restored screen is shown with (Phase 1 plan, Task 8, E6), read from the
 * supervisor's source (crates/kaava-supervisor/src/state/restore.rs `VIEW_RESET`), so this holds
 * the bytes it sends.
 */
function viewReset(): string {
  const src = readFileSync(fileURLToPath(new URL('../../../crates/kaava-supervisor/src/state/restore.rs', import.meta.url)), 'utf8');
  const m = /pub const VIEW_RESET: &\[u8\] = b"([^"]*)";/.exec(src);
  if (!m) throw new Error('VIEW_RESET not found in restore.rs');
  return m[1].replace(/\\x([0-9a-f]{2})/gi, (_, h: string) => String.fromCharCode(parseInt(h, 16)));
}

/** The modes line with the input modes the view reset turns off set to off. */
const inputModesOff = (modes: string): string =>
  modes.replace(/bracketedPaste=\d/, 'bracketedPaste=0').replace(/focus=\d/, 'focus=0').replace(/mouse=\S+/, 'mouse=none').replace(/mouseEncoding=\S+/, 'mouseEncoding=DEFAULT');

describe('a restored screen (the snapshot, then the view-only reset)', { timeout: 120_000 }, () => {
  it('shows the same rows, cursor and title as the snapshot, with only the input modes off', async () => {
    const reset = viewReset();
    let turnedOff = 0;
    for (const name of FIXTURES) {
      const snap = readFileSync(vt(`${name}.snap`));
      const live = makeTerminal(COLS, ROWS);
      await write(live, FULL_RESET);
      await write(live, snap);
      const restored = makeTerminal(COLS, ROWS);
      await write(restored, FULL_RESET);
      await write(restored, snap);
      await write(restored, reset);
      const [a, b] = [parse(canonical(live)), parse(canonical(restored))];
      live.dispose();
      restored.dispose();
      const modes = (d: Dump) => d.rest.find((l) => l.startsWith('modes '))!;
      const others = (d: Dump) => d.rest.filter((l) => !l.startsWith('modes '));
      expect(b.lines, `${name}: a cell changed`).toEqual(a.lines);
      expect(others(b), `${name}: the cursor, title or another state changed`).toEqual(others(a));
      expect(modes(b), `${name}: an input mode left on, or another mode changed`).toBe(inputModesOff(modes(a)));
      if (modes(a) !== modes(b)) turnedOff++;
    }
    // The fixtures turn on focus (flood-tail), and mouse, SGR and bracketed paste (torture).
    expect(turnedOff, 'no fixture had an input mode on: the check saw nothing').toBe(2);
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
