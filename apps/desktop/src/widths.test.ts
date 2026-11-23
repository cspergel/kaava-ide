import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';

// The supervisor's engine takes its char widths from this committed table (its build.rs turns it
// into Rust). It must be what the installed xterm.js + unicode11 addon compute, or a snapshot
// would shift the rest of a row: after an xterm.js upgrade, rerun `node scripts/dump-widths.mjs`
// (and the engine's fixtures, docs/plans/2026-11-23-headless-vt.md Risks 2).
const FIXTURE = fileURLToPath(new URL('../../../crates/kaava-supervisor/fixtures/unicode11-widths.txt', import.meta.url));
const SCRIPT = fileURLToPath(new URL('../scripts/dump-widths.mjs', import.meta.url));

describe('unicode11 width fixture', () => {
  it('equals what the installed addon computes', () => {
    const now = execFileSync(process.execPath, [SCRIPT, '--stdout'], {
      encoding: 'utf8',
      maxBuffer: 64 << 20,
    });
    const committed = readFileSync(FIXTURE, 'utf8');
    expect(now.split('\n').length).toBeGreaterThan(100);
    expect(committed).toBe(now);
  });

  it('records the widths that differ from unicode-width', () => {
    const ranges = readFileSync(FIXTURE, 'utf8')
      .split('\n')
      .filter((l) => l && !l.startsWith('#'))
      .map((l) => l.split(' '))
      .map(([a, b, w]) => [parseInt(a, 16), parseInt(b, 16), Number(w)] as const);
    const width = (cp: number) => ranges.find(([a, b]) => cp >= a && cp <= b)?.[2];
    expect(width(0x1fae0)).toBe(1); // 🫠, Unicode 14: unicode-width says 2
    expect(width(0xad)).toBe(1); // soft hyphen: unicode-width says 0
    expect(width(0x65e5)).toBe(2); // 日
    expect(width(0x301)).toBe(0); // combining acute
    expect(width(0x41)).toBe(1);
  });
});
