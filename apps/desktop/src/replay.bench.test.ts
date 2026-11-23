// @vitest-environment jsdom
// Opt-in benchmark: how long a real xterm.js takes to parse what a tab switch sends it (plan Task 8,
// "pause and resume"). A resumed tab gets either a catch-up (only the output it missed while
// hidden) or, when the scrollback has wrapped past where it left off, the whole replay (up to
// 4 MiB). Off unless KAAVA_REPLAY_BENCH names a directory with `claude.bin` and `flood.bin`: real
// replays of `kaava-loadgen claude-like` and `flood` sessions, captured from a supervisor (so after
// OpenConsole's rendering). Prints the median of 5 runs per size, for a terminal opened in the DOM
// as main.ts opens it (jsdom: the DOM renderer measures nothing, so this is parsing, the bulk of
// it; the real WebView2 numbers are in the results doc).
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import type { Terminal } from '@xterm/xterm';
import { openTerminal } from './testing/dom-terminal';

const DIR = process.env.KAAVA_REPLAY_BENCH;

/** `n` bytes of `stream` repeated: a claude-like session's output is a steady stream of redraws. */
function repeated(stream: Uint8Array, n: number): Uint8Array {
  const out = new Uint8Array(n);
  for (let at = 0; at < n; at += stream.length) out.set(stream.subarray(0, Math.min(stream.length, n - at)), at);
  return out;
}

const parse = (term: Terminal, data: Uint8Array): Promise<number> =>
  new Promise((done) => {
    const t0 = performance.now();
    term.write(data, () => done(performance.now() - t0));
  });

describe.skipIf(!DIR)('replay parse cost in a real xterm.js', () => {
  it('for catch-ups and whole replays of Claude-like and flood output', async () => {
    const claude = readFileSync(path.join(DIR!, 'claude.bin'));
    const flood = readFileSync(path.join(DIR!, 'flood.bin'));
    const sizes: [string, Uint8Array][] = [
      ['claude-like 16 KiB (hidden ~15 s)', repeated(claude, 16 << 10)],
      ['claude-like 64 KiB (hidden ~1 min)', repeated(claude, 64 << 10)],
      ['claude-like 1 MiB', repeated(claude, 1 << 20)],
      ['claude-like 4 MiB (a whole replay)', repeated(claude, 4 << 20)],
      ['flood 1 MiB', flood.subarray(Math.max(0, flood.length - (1 << 20)))],
      ['flood 4 MiB (a whole replay)', flood],
    ];
    const lines: string[] = [];
    for (const [name, data] of sizes) {
      const runs: number[] = [];
      for (let i = 0; i < 5; i++) {
        const t = openTerminal({ cols: 120, rows: 30, scrollback: 10_000 });
        runs.push(await parse(t.term, data));
        t.dispose();
      }
      runs.sort((a, b) => a - b);
      lines.push(`${name}: median ${runs[2].toFixed(1)} ms (min ${runs[0].toFixed(1)}, max ${runs[4].toFixed(1)})`);
    }
    console.log(lines.join('\n'));
    expect(lines).toHaveLength(sizes.length);
  }, 600_000);
});
