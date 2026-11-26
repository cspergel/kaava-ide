// The Build Map's messages (FEATURE_PLAN): the shared fixture both ways (crates/kaava-ipc/tests/
// plan_contract.rs checks the same file on the Rust side), bad envelopes refused, and the header
// chip's counts.
import { describe, expect, it } from 'vitest';
import fixtures from '../../../crates/kaava-ipc/fixtures/plan_msgs.json';
import { chipFacts, chipWords, parsePlanMsg, planMsg } from './plan';
import { parseServerMsg } from './protocol';

describe('the plan messages', () => {
  it('parses every server entry of the shared fixture, and builds every client entry', () => {
    for (const e of fixtures.server) expect(parseServerMsg(JSON.stringify(e.json)), e.name).toEqual(e.json);
    const built: Record<string, unknown> = { watch_plan: planMsg.watch('C:\\Work\\App'), unwatch_plan: planMsg.unwatch('C:\\Work\\App'), plan_version: planMsg.version('C:\\Work\\App', 1795700000000) };
    for (const e of fixtures.client) expect(built[e.name], e.name).toEqual(e.json);
  });

  it('refuses a bad envelope: no versions, a negative time, an error with no message, a plan not an object', () => {
    const ok = fixtures.server.find((e) => e.name === 'plan_none')!.json as Record<string, unknown>;
    expect(parsePlanMsg(ok)).not.toBeNull();
    expect(parsePlanMsg({ ...ok, versions: undefined })).toBeNull();
    expect(parsePlanMsg({ ...ok, versions: [-1] })).toBeNull();
    expect(parsePlanMsg({ ...ok, error: { line: 2 } })).toBeNull();
    expect(parsePlanMsg({ ...ok, plan: [1] })).toBeNull();
    expect(parsePlanMsg({ type: 'plan_version', path: 'C:\\a', at: 1.5 })).toBeNull();
    expect(parsePlanMsg({ type: 'plan_version', path: 'C:\\a', at: 0 })).not.toBeNull();
  });
});

describe('the header chip', () => {
  const plan = (states: string[][]) => ({
    phases: states.map((_, i) => ({ id: String(i + 1), name: `P${i + 1}` })),
    tasks: states.flatMap((ss, i) => ss.map((state, j) => ({ id: `${i + 1}.${j + 1}`, phase: String(i + 1), name: 'T', state }))),
  });

  it('is the first phase not all done, with its tasks done of its tasks: counts, never a percentage', () => {
    const f = chipFacts(plan([['done', 'done'], ['done', 'working', 'not_started'], ['not_started']]))!;
    expect(f).toEqual({ phase: 2, phases: 3, name: 'P2', done: 1, tasks: 3 });
    expect(chipWords(f)).toBe('Phase 2/3 · 1/3');
    expect(chipWords(f)).not.toMatch(/%/);
  });

  it('every phase done: the last, all done; a phase with no task is not done; no phase: no chip', () => {
    expect(chipFacts(plan([['done'], ['done']]))).toMatchObject({ phase: 2, done: 1, tasks: 1 });
    expect(chipFacts(plan([['done'], []]))).toMatchObject({ phase: 2, done: 0, tasks: 0 });
    expect(chipFacts({ phases: [], tasks: [] })).toBeNull();
    expect(chipFacts(undefined)).toBeNull();
  });
});
