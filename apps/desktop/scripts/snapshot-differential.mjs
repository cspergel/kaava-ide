// The reference side of the differential fuzz at a fixed size (docs/plans/2026-11-23-headless-vt.md,
// Task 5, G8): a stream fed to a reference xterm.js, and the engine's snapshot of it drawn into a
// fresh one (after FULL_RESET, as a tab is given it), both dumped canonically (xterm-dump.mjs).
// crates/kaava-supervisor/tests/snapshot_differential.rs commits seeded cases
// (fixtures/vt/differential.json, checked by src/snapshot.differential.test.ts) and runs the live
// fuzz through this script:
//
//   node scripts/snapshot-differential.mjs serve   one JSON request per stdin line, one reply per
//                                                  stdout line:
//       {"stream": <base64>, "snap": <base64>, "cols": C, "rows": R}
//         -> {"reference": <dump of the stream>, "drawn": <dump of FULL_RESET + the snapshot>}
import { createInterface } from 'node:readline';
import { pathToFileURL } from 'node:url';
import { canonical, feed, makeTerminal, write } from './xterm-dump.mjs';

/** src/session.ts FULL_RESET: what a tab is given before a snapshot. */
export const FULL_RESET = '\x1bc\x1b[?25h';

/** The canonical dump of a reference xterm.js fed `stream`. */
export async function reference(stream, cols, rows) {
  const t = makeTerminal(cols, rows);
  await feed(t, stream);
  const dump = canonical(t);
  t.dispose();
  return dump;
}

/** The canonical dump of a fresh xterm.js given FULL_RESET, then `snap`. */
export async function drawn(snap, cols, rows) {
  const t = makeTerminal(cols, rows);
  await write(t, FULL_RESET);
  await write(t, snap);
  const dump = canonical(t);
  t.dispose();
  return dump;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href && process.argv[2] === 'serve') {
  const lines = createInterface({ input: process.stdin });
  for await (const line of lines) {
    if (!line.trim()) continue;
    const req = JSON.parse(line);
    const stream = Buffer.from(req.stream, 'base64');
    const snap = Buffer.from(req.snap, 'base64');
    const reply = { reference: await reference(stream, req.cols, req.rows), drawn: await drawn(snap, req.cols, req.rows) };
    process.stdout.write(JSON.stringify(reply) + '\n');
  }
}
