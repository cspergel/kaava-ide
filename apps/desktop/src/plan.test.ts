// The Build Map's messages (FEATURE_PLAN): the shared fixture both ways (crates/kaava-ipc/tests/
// plan_contract.rs checks the same file on the Rust side), bad envelopes refused, and the header
// chip's counts.
import { describe, expect, it } from 'vitest';
import fixtures from '../../../crates/kaava-ipc/fixtures/plan_msgs.json';
import m2 from '../../../crates/kaava-ipc/fixtures/plan_m2_msgs.json';
import survey from '../../../crates/kaava-ipc/fixtures/plan_survey_msgs.json';
import { parseSpy } from './spy';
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

// ---- M2 (the controller plan, M2.6-M2.9): crates/kaava-ipc/tests/plan_m2_contract.rs checks the same file ----
describe('the planning files survey (planning presets for an existing project)', () => {
  it('parses every server entry of the shared fixture, and builds every client entry', () => {
    for (const e of survey.server) expect(parseServerMsg(JSON.stringify(e.json)), e.name).toEqual(e.json);
    const built: Record<string, unknown> = { plan_survey: planMsg.survey('C:\\Work\\App') };
    for (const e of survey.client) expect(built[e.name], e.name).toEqual(e.json);
  });

  it('refuses a bad envelope: no existing flag, a file with no size or a negative one, files not a list', () => {
    const ok = survey.server.find((e) => e.name === 'plan_survey')!.json as Record<string, unknown>;
    expect(parsePlanMsg(ok)).not.toBeNull();
    expect(parsePlanMsg({ ...ok, existing: undefined })).toBeNull();
    expect(parsePlanMsg({ ...ok, files: {} })).toBeNull();
    expect(parsePlanMsg({ ...ok, files: [{ path: 'TODO.md' }] })).toBeNull();
    expect(parsePlanMsg({ ...ok, files: [{ path: 'TODO.md', bytes: -1 }] })).toBeNull();
    expect(parsePlanMsg({ ...ok, files: [{ path: 'TODO.md', bytes: 0 }] })).not.toBeNull();
    expect(parsePlanMsg({ ...ok, files: [{ path: 7, bytes: 0 }] })).toBeNull();
  });
});

describe('the M2 plan messages', () => {
  it('parses every server entry of the shared fixture, and builds every client entry', () => {
    for (const e of m2.server) expect(parseServerMsg(JSON.stringify(e.json)), e.name).toEqual(e.json);
    const P = 'C:\\Work\\App';
    const built: Record<string, unknown> = {
      plan_history: planMsg.history(P),
      plan_task_files: planMsg.files(P, '1.2'),
      set_plan_source: planMsg.source(P, 'kaava_plans'),
      set_plan_source_file: planMsg.source(P, 'build_plan'),
      plan_version_git: planMsg.version(P, 1795500000000, '9e6ccc40afb8c4db6689d563e9679e47f21c10cf'),
    };
    for (const e of m2.client) expect(built[e.name], e.name).toEqual(e.json);
    // An M1 version ask is unchanged: no `rev`.
    expect(planMsg.version(P, 5)).toEqual({ type: 'plan_version', path: P, at: 5 });
  });

  it('refuses a bad envelope: a history with no list, files with no commit count, a version whose rev is no text', () => {
    const h = m2.server.find((e) => e.name === 'plan_history')!.json as Record<string, unknown>;
    const f = m2.server.find((e) => e.name === 'plan_task_files')!.json as Record<string, unknown>;
    expect(parsePlanMsg({ ...h, versions: undefined })).toBeNull();
    expect(parsePlanMsg({ ...f, commits: -1 })).toBeNull();
    expect(parsePlanMsg({ ...f, task: 3 })).toBeNull();
    expect(parsePlanMsg({ type: 'plan_version', path: 'C:\\a', at: 1, rev: 7 })).toBeNull();
    expect(parsePlanMsg({ type: 'plan', path: 'C:\\a', versions: [], changed: {} })).toBeNull();
  });

  it("reads the Spy lead's permission mode (any word: a newer supervisor's is shown as another mode, not refused)", () => {
    for (const e of m2.spy_lead) {
      const m = { type: 'spy', session_id: 2, spy: { lead: e.json, children: [], folded: { done: 0, failed: 0, lost: 0 } } };
      expect(parseSpy(m), e.name).not.toBeNull();
    }
    expect(parseSpy({ type: 'spy', session_id: 2, spy: { lead: { tools: 0, permission_mode: 3 }, children: [], folded: { done: 0, failed: 0, lost: 0 } } })).toBeNull();
  });
});
