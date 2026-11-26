import { describe, expect, it } from 'vitest';
import headless from '@xterm/headless';
import { SLICE_BYTES, sliceAtLineEnds } from './slices';

const { Terminal } = headless;
const enc = new TextEncoder();

/**
 * What a terminal holds after `parts` are written one by one: every row, wrapped or not, and the
 * cursor. Each part is a write of its own (xterm.js parses each on its own, in order); only the
 * last one is waited for, not each in turn: a wait per write is a timer turn per write, which a
 * loaded machine made take longer than the test's 5 s.
 */
async function drawn(parts: Uint8Array[]): Promise<string[]> {
  const t = new Terminal({ cols: 30, rows: 5, scrollback: 1000, allowProposedApi: true });
  await new Promise<void>((done) => {
    parts.forEach((p, i) => t.write(p, i === parts.length - 1 ? done : undefined));
    if (parts.length === 0) done();
  });
  const b = t.buffer.active;
  const rows: string[] = [];
  for (let y = 0; y < b.length; y++) {
    const line = b.getLine(y)!;
    rows.push(`${line.isWrapped ? '+' : ' '}${line.translateToString()}`);
  }
  rows.push(`cursor ${b.cursorX},${b.cursorY}`);
  t.dispose();
  return rows;
}

/** Lines with what a cut between two writes breaks: "…" (E2 80 A6), wide chars, a line that wraps. */
function stream(): Uint8Array {
  let s = '';
  for (let i = 0; i < 60; i++) s += `\x1b[3${i % 8}m${i}: a…b — “q” 日本語 ${'x'.repeat(i % 40)}\x1b[0m\r\n`;
  return enc.encode(s);
}

describe('sliceAtLineEnds: a frame written in slices parses as it does whole', () => {
  it('each slice but the last ends just after a line feed and holds at least the size; together they are the frame', () => {
    const data = stream();
    const slices = sliceAtLineEnds(data, 100);
    expect(slices.length).toBeGreaterThan(10);
    for (const s of slices.slice(0, -1)) {
      expect(s.length).toBeGreaterThanOrEqual(100);
      expect(s.at(-1)).toBe(0x0a);
      expect(s.indexOf(0x0a, 99)).toBe(s.length - 1); // at the first line feed that reaches the size
    }
    expect(slices.flatMap((sl) => [...sl])).toEqual([...data]);
  });

  it('draws what the whole frame draws, where cutting anywhere else does not', async () => {
    const data = stream();
    const whole = await drawn([data]);
    expect(await drawn(sliceAtLineEnds(data, 37))).toEqual(whole);
    // The control: fixed 37-byte cuts split characters, and xterm.js then draws something else.
    const cuts: Uint8Array[] = [];
    for (let i = 0; i < data.length; i += 37) cuts.push(data.subarray(i, i + 37));
    expect(await drawn(cuts)).not.toEqual(whole);
  });

  it('keeps a frame of at most the size, or one with no line feed past it, whole', () => {
    const short = enc.encode('a\nb\nc');
    expect(sliceAtLineEnds(short, 5)).toEqual([short]);
    const endless = enc.encode('x'.repeat(300) + '\ny');
    expect(sliceAtLineEnds(endless, 100).map((s) => s.length)).toEqual([301, 1]);
    const noLf = enc.encode('x'.repeat(300));
    expect(sliceAtLineEnds(noLf, 100)).toEqual([noLf]);
    expect(sliceAtLineEnds(new Uint8Array(0))).toEqual([new Uint8Array(0)]);
    expect(SLICE_BYTES).toBe(64 * 1024);
  });
});
