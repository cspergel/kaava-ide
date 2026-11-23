// The engine's resize is xterm.js 6.0.0's (docs/plans/2026-11-23-headless-vt.md, Task 6, G9).
// Each scenario in crates/kaava-supervisor/fixtures/reflow/ holds a reference xterm.js's state after
// every step (scripts/reflow-scenarios.mjs), which crates/kaava-supervisor/tests/reflow_fixtures.rs
// holds the engine to. Here:
// - every scenario is rerun in the installed xterm.js and must still give the recorded expectations
//   (an xterm.js upgrade that changes its resize fails here, and in Rust);
// - the engine's snapshot after the last step (`<name>.snap`, committed by reflow_fixtures.rs),
//   drawn into a fresh xterm.js at the final size, must equal the reference's buffer: the cold
//   history's equivalence (its lines are re-wrapped by xterm.js instead of being reflowed).
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { drawSnapshot, expectation, run, type Scenario } from '../scripts/reflow-scenarios.mjs';

const dir = fileURLToPath(new URL('../../../crates/kaava-supervisor/fixtures/reflow/', import.meta.url));
const scenarios = readdirSync(dir).filter((f: string) => f.endsWith('.json')).sort();

interface Fixture extends Scenario {
  expect: unknown[];
  known?: { step: number; why: string };
}

/** The final size after the steps (xterm.js's minimum is 2 x 1). */
function finalSize(s: Scenario): [number, number] {
  let size: [number, number] = [s.cols, s.rows];
  for (const step of s.steps) if ('resize' in step) size = step.resize;
  return [Math.max(size[0], 2), Math.max(size[1], 1)];
}

/**
 * Snapshots that do not yet draw as the reference's buffer, each with the reason (the snapshot
 * writer is engine/snapshot.rs). Any other difference, or one of these going away, fails.
 */
const SNAPSHOT_KNOWN: Record<string, string> = {
  background_only_trailing_cells: "null cells after a reflow, ending a wrapped row, are drawn with the row writer's erase background",
  combining_marks_across_a_wrap_point: 'a row ending in a combining mark at the last column, followed by a wrapped row, is drawn a row short',
  'recorded_flood-tail': 'the cold history drops lines when its line cap falls with the hot budget (hot_lines grows at a narrower width): 9 415 lines drawn, 10 020 in the reference',
  recorded_torture_flips: 'after the 2 <-> 200 column flips with a cold history, rows of the history are drawn out of order',
  'found-3': "the buffer's first line is wrapped (the line it continued was trimmed or scrolled off): a snapshot starts it unwrapped",
  'found-4': "the alternate screen's first line is wrapped: a snapshot starts it unwrapped",
  'found-6': "the alternate screen's first line is wrapped: a snapshot starts it unwrapped",
  'found-10': 'a null cell starting a wrapped row, with the pen (inverse), is drawn without its flags',
  'found-12': "the alternate screen's own history (it keeps lines up to the rows it had when last cleared) is not in the snapshot",
  'found-74': "the alternate screen's own history (it keeps lines up to the rows it had when last cleared) is not in the snapshot",
};

describe.each(scenarios)('%s', { timeout: 120_000 }, (file) => {
  const s: Fixture = JSON.parse(readFileSync(dir + file, 'utf8'));

  it('the installed xterm.js still gives the recorded expectations', async () => {
    const dumps = await run(s);
    expect(dumps.map(expectation)).toEqual(s.expect);
  });

  const snap = dir + file.replace(/\.json$/, '.snap');
  it.runIf(existsSync(snap) && !s.known)("the engine's snapshot draws as the reference's buffer", async () => {
    const dumps = await run(s);
    const [cols, rows] = finalSize(s);
    const drawn = await drawSnapshot(readFileSync(snap), cols, rows);
    const same = drawn === dumps[dumps.length - 1];
    expect(same ? undefined : 'differs').toBe(SNAPSHOT_KNOWN[s.name] ? 'differs' : undefined);
  });
});
