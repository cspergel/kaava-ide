// The differential fuzz at a fixed size (docs/plans/2026-11-23-headless-vt.md, Task 5, G8), its
// committed half: crates/kaava-supervisor/tests/snapshot_differential.rs commits seeded random
// streams (and targeted ones, and those the live run found) with the engine's snapshot and its own
// grid (line hashes) in crates/kaava-supervisor/fixtures/vt/differential.json. Here each stream is
// fed to a reference xterm.js, and:
// - the engine's own grid must equal the reference's newest lines, cell for cell, with the state
//   (cursor, saved cursor, modes, title...), unless the case is in the pending list's `engine`
//   part: the engine's model differs there (the vendored crates' to fix, not the snapshot's);
// - where it does, the snapshot drawn into a fresh terminal (after FULL_RESET) must equal the
//   reference's whole buffer, unless the case is in the list's `snapshot` part, with its reason.
// Each part must be exact: a case that starts to match fails too, so the list shrinks as fixes
// land. `KAAVA_UPDATE_FIXTURES=1 pnpm test snapshot.differential` rewrites the `engine` and
// `reference` parts (the `snapshot` part is written by hand, with reasons).
import { createHash } from 'node:crypto';
import { readFileSync, writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import type { Terminal } from '@xterm/headless';
import { beforeAll, describe, expect, it } from 'vitest';
import { canonical, makeTerminal } from '../scripts/xterm-dump.mjs';
import { FULL_RESET } from './session';

const vt = (file: string) => fileURLToPath(new URL(`../../../crates/kaava-supervisor/fixtures/vt/${file}`, import.meta.url));

interface Case {
  name: string;
  cols: number;
  rows: number;
  stream: string;
  snap: string;
  /** The engine's own lines (hot history and screen), oldest first: `<isWrapped>:<hash of the cells>`. */
  lines: string[];
  state: string[];
  /** The engine holds cold history: its own lines are only the newest of the buffer. */
  cold: boolean;
}

interface Pending {
  /** The engine's own grid differs from the reference: the first difference. */
  engine: Record<string, string>;
  /** The snapshot does not draw as the reference, though the engine's grid is right: why. */
  snapshot: Record<string, string>;
  /** The reference xterm.js throws on the stream (its own bug): nothing to compare. */
  reference: Record<string, string>;
}

const cases: Case[] = JSON.parse(readFileSync(vt('differential.json'), 'utf8')).cases;
const pending: Pending = JSON.parse(readFileSync(vt('differential-pending.json'), 'utf8'));

const hash = (cells: string) => createHash('sha256').update(cells, 'utf8').digest('hex').slice(0, 8);

/**
 * Writes `data` in 4 KiB chunks, as the engine is fed, each parsed at once (the write buffer's
 * synchronous path): a stream that makes xterm.js throw does so here, where it can be caught.
 */
function writeChunks(t: Terminal, data: Uint8Array) {
  const buffer = (t as unknown as { _core: { _writeBuffer: { writeSync(d: Uint8Array): void } } })._core._writeBuffer;
  for (let at = 0; at < data.length; at += 4096) buffer.writeSync(data.subarray(at, at + 4096));
}

interface Digest {
  lines: string[];
  state: string[];
  text?: string[];
}

function digest(dump: string): Digest {
  // Not trimmed: the last line (`title `) ends in a space when the title is empty.
  const all = dump.split('\n').filter((l) => l !== '');
  const text = all.filter((l) => l.startsWith('line '));
  return { lines: text.map((l) => `${l[5]}:${hash(l.slice(7))}`), state: all.filter((l) => !l.startsWith('line ')), text };
}

/** The first difference, bottom-aligned over `other`'s lines (all of them when `whole`). */
function difference(ref: Digest, other: Digest, whole: boolean): string | undefined {
  if (whole && ref.lines.length !== other.lines.length) return `${ref.lines.length} lines in the reference, ${other.lines.length} here`;
  if (other.lines.length > ref.lines.length) return `${other.lines.length} lines, more than the reference's ${ref.lines.length}`;
  for (let k = 1; k <= other.lines.length; k++) {
    if (ref.lines[ref.lines.length - k] !== other.lines[other.lines.length - k]) {
      const here = other.text ? `; here ${other.text[other.text.length - k].slice(0, 100)}` : '';
      return `line -${k}: reference ${ref.text?.[ref.text.length - k].slice(0, 100)}${here}`;
    }
  }
  for (let i = 0; i < Math.max(ref.state.length, other.state.length); i++) {
    if (ref.state[i] !== other.state[i]) return `state: reference ${ref.state[i]}, here ${other.state[i]}`;
  }
  return undefined;
}

/** The bytes of a base64 string. */
const bytes = (b64: string) => Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));

const sorted = (r: Record<string, string>) => Object.fromEntries(Object.entries(r).sort(([a], [b]) => a.localeCompare(b)));

describe('the differential cases (fixtures/vt/differential.json)', () => {
  const engine: Record<string, string> = {};
  const snapshot: Record<string, string> = {};
  const reference: Record<string, string> = {};

  beforeAll(() => {
    for (const c of cases) {
      const ref = makeTerminal(c.cols, c.rows);
      try {
        writeChunks(ref, bytes(c.stream));
      } catch (e) {
        reference[c.name] = String(e).slice(0, 160);
        continue;
      }
      const want = digest(canonical(ref));
      ref.dispose();
      const grid = difference(want, c, !c.cold);
      if (grid) {
        engine[c.name] = grid;
        continue;
      }
      const t = makeTerminal(c.cols, c.rows);
      writeChunks(t, new TextEncoder().encode(FULL_RESET));
      writeChunks(t, bytes(c.snap));
      const drawn = difference(want, digest(canonical(t)), true);
      t.dispose();
      if (drawn) snapshot[c.name] = drawn;
    }
    if (process.env.KAAVA_UPDATE_FIXTURES === '1') {
      pending.engine = sorted(engine);
      pending.reference = sorted(reference);
      writeFileSync(vt('differential-pending.json'), JSON.stringify(pending, null, 2) + '\n');
    }
  }, 300_000);

  it('there are a few hundred, seeded and targeted', () => {
    expect(cases.length).toBeGreaterThan(300);
  });

  it('the reference throws on none but the listed streams', () => {
    expect(Object.keys(reference).sort()).toEqual(Object.keys(pending.reference).sort());
  });

  it("the engine's own grid equals the reference's, except where its model is pending a fix", () => {
    expect(Object.keys(engine).sort()).toEqual(Object.keys(pending.engine).sort());
  });

  it("the snapshot draws as the reference's buffer, except the explained cases", () => {
    // Each explained case still differs (else its entry goes), and nothing else does.
    expect(Object.keys(snapshot).sort()).toEqual(Object.keys(pending.snapshot).sort());
  });
});
