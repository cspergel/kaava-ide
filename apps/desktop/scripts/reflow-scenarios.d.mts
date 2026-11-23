// Types for reflow-scenarios.mjs (imported by src/reflow.fixtures.test.ts).

/** A reflow scenario: an initial size, then writes and resizes. */
export interface Scenario {
  name: string;
  cols: number;
  rows: number;
  steps: ({ write: string } | { file: string } | { resize: [number, number] })[];
}

/** The canonical dump after every step. */
export function run(scenario: Scenario): Promise<string[]>;
/** A dump as the expectations a scenario records. */
export function expectation(dump: string): unknown;
/** The dump of a fresh terminal given FULL_RESET and `snapshot` at `cols` x `rows`. */
export function drawSnapshot(snapshot: Uint8Array, cols: number, rows: number): Promise<string>;
