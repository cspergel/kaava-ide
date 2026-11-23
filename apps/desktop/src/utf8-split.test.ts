import { describe, expect, it } from 'vitest';
import headless from '@xterm/headless';

// Why the supervisor never ends an output frame inside a UTF-8 sequence (session.rs, "Output
// frames end on whole characters"): xterm.js 6.0.0's `Utf8ToUtf32.decode` drops a character split
// across two writes after a continuation byte 0x80 (its interim loop stops at the byte's zero low
// bits), which is the middle byte of … – — • ‘ ’ “ ” and the ZWJ. If an upgrade fixes it, the first
// test fails: the carry stays harmless, and this note can go.
const { Terminal } = headless;

async function written(parts: Uint8Array[]): Promise<string> {
  const t = new Terminal({ cols: 40, rows: 2, allowProposedApi: true });
  for (const p of parts) await new Promise<void>((done) => t.write(p, done));
  const line = t.buffer.active.getLine(0)?.translateToString(true) ?? '';
  t.dispose();
  return line;
}

const bytes = (...b: number[]) => new Uint8Array(b);

describe("xterm.js's UTF-8 decoding of a character split between writes", () => {
  it('loses … when the split falls after E2 80 (the reason for the carry)', async () => {
    expect(await written([bytes(0x61, 0xe2, 0x80), bytes(0xa6, 0x62)])).toBe('ab');
  });

  it('keeps it when the character comes whole, as the supervisor now sends it', async () => {
    expect(await written([bytes(0x61), bytes(0xe2, 0x80, 0xa6, 0x62)])).toBe('a…b');
  });
});
