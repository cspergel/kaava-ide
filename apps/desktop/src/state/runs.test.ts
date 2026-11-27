// The `runs` chunk (state/runs.ts; the controller plan, M2.4): the supervisor's playbook and run
// messages read whole or not at all, from the shared fixture; a run that did not change keeps its
// object (the strip is not drawn again); Send ▸ fills the composer and sends nothing; a step to new
// tabs asks for them first and fills once they started; Run plan types nothing and fills step 1;
// and nothing here arms a timer.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import fixtures from '../../../../crates/kaava-ipc/fixtures/playbooks_msgs.json';
import { connectRuns, runsLink, type PlaybookInfo, type RunPlan, type RunView } from '../runs';
import { world as makeWorld } from '../testing/status-world';
import './composeLogic';
import { current, presetsFor, sendable, sendStep, start, startRun, stateWords, take, whenWords } from './runs';

const server = (name: string): Record<string, unknown> => fixtures.server.find((e) => e.name === name)!.json as Record<string, unknown>;
const RUN = server('run') as { type: 'run'; run: RunView };
const raw = (m: unknown): string => JSON.stringify(m);
/** A copy of the fixture's run, for project `folder`, with `edit` applied to it. */
function runOf(folder: string, edit: (r: RunView) => void = () => {}): { type: 'run'; run: RunView } {
  const r = structuredClone(RUN.run);
  r.project = folder;
  r.run_id = `id-${folder.length}-${folder.slice(-3)}`;
  edit(r);
  return { type: 'run', run: r };
}

/** The test world, its store's own publish timer let go: what is armed after this is ours. */
const world = (p: Record<string, number[]>): ReturnType<typeof makeWorld> => {
  const w = makeWorld(p);
  vi.clearAllTimers();
  return w;
};

let sent: Array<Record<string, unknown>>;
beforeEach(async () => {
  sent = [];
  connectRuns((m) => sent.push(m), ['playbooks', 'persist']);
  await vi.dynamicImportSettled(); // the chunk loads and starts
  vi.useFakeTimers();
  sent = [];
});
afterEach(() => {
  expect(vi.getTimerCount(), 'no timer armed').toBe(0);
  vi.useRealTimers();
  connectRuns(null, []);
});

describe('reading the messages', () => {
  it('watches the runs and asks for the playbooks once the chunk starts', () => {
    sent = [];
    start(runsLink);
    expect(sent).toEqual([{ type: 'watch_runs' }, { type: 'playbooks' }]);
  });

  it('keeps each project\'s run by its folder, and drops one that does not check whole', () => {
    expect(take(raw(runOf('C:\\Work\\App')))).toBe(true);
    expect([...runsLink.runs.value.keys()]).toEqual(['c:\\work\\app']);
    const before = runsLink.runs.value;
    // A step with a Mode this build doesn't know (it would fill the composer): the whole run dropped.
    const bad = runOf('C:\\Work\\Web', (r) => ((r.steps[1] as { mode: string }).mode = 'shout'));
    expect(take(raw(bad))).toBe(true);
    expect(runsLink.runs.value).toBe(before);
    // A state this build doesn't know reads `unknown`, never guessed.
    take(raw(runOf('C:\\Work\\Web', (r) => ((r.steps[0] as { state: string }).state = 'paused'))));
    expect(runsLink.runs.value.get('c:\\work\\web')!.steps[0].state).toBe('unknown');
    // Not ours: left to the others.
    expect(take(raw({ type: 'binders' }))).toBe(false);
    expect(take('not json')).toBe(false);
  });

  it('keeps the object of a run that did not change, and of the other projects\' runs when one does', () => {
    take(raw(runOf('C:\\Work\\App')));
    take(raw(runOf('C:\\Work\\Web')));
    const app = runsLink.runs.value.get('c:\\work\\app');
    const web = runsLink.runs.value.get('c:\\work\\web');
    take(raw(runOf('C:\\Work\\App'))); // the same again (a watch after a run_start's reply)
    expect(runsLink.runs.value.get('c:\\work\\app')).toBe(app);
    take(raw(runOf('C:\\Work\\App', (r) => (r.steps[1].state = 'sent'))));
    expect(runsLink.runs.value.get('c:\\work\\app')).not.toBe(app);
    expect(runsLink.runs.value.get('c:\\work\\web')).toBe(web);
  });

  it('ends a run on run_ended, and puts a refusal of one of its actions on it', () => {
    const r = runOf('C:\\Work\\App');
    take(raw(r));
    take(raw({ type: 'run_refused', reason: 'spawn_failed', run_id: r.run.run_id, step: 'review', detail: 'no git' }));
    expect(runsLink.runs.value.get('c:\\work\\app')!.note).toBe('The new tab could not start: no git');
    take(raw({ type: 'run_ended', run_id: r.run.run_id, reason: 'done' }));
    expect(runsLink.runs.value.size).toBe(0);
    // A refusal of no run is Studio's.
    take(raw(server('run_refused')));
    expect(runsLink.reply.value).toEqual({ type: 'run_refused', reason: 'one_active_run' });
  });

  it('takes the playbooks whole (never half a list), the dry run, a refusal with its line and a Describe reply', () => {
    take(raw(server('playbooks')));
    expect(runsLink.playbooks.value.map((p) => [p.id, p.project, p.steps[0].model])).toEqual([
      ['builtin:fix-issue', undefined, 'opus'],
      ['pb-0a1b2c3d4e5f', 'C:\\Work\\App', undefined],
    ]);
    const list = runsLink.playbooks.value;
    take(raw({ type: 'playbooks', list: [...(server('playbooks').list as unknown[]), { id: 'x' }] }));
    expect(runsLink.playbooks.value).toBe(list);
    take(raw(server('run_plan')));
    expect((runsLink.reply.value as RunPlan).plan_id).toBe('p0123456789ab');
    take(raw(server('playbook_refused')));
    expect(runsLink.reply.value).toMatchObject({ type: 'playbook_refused', line: 4 });
    take(raw(server('playbook_reply')));
    expect(runsLink.reply.value).toMatchObject({ type: 'playbook_reply', session_id: 3, line: 1, column: 31 });
    take(raw({ type: 'playbook_reply', session_id: 'three' }));
    expect(runsLink.reply.value, 'a malformed reply taken').toMatchObject({ session_id: 3 });
  });
});

describe('the words and the step the run is at', () => {
  it('is the first ready step, else the first not done; none once all are', () => {
    const r = structuredClone(RUN.run);
    expect(current(r)!.i).toBe(1); // finished, ready, waiting
    r.steps[1].state = 'skipped';
    expect(current(r)!.i, 'the first not done when none is ready').toBe(2);
    r.steps[2].state = 'refused';
    expect(current(r)).toBeNull();
    expect(whenWords('finished:b', ['a', 'b', 'c'])).toBe('after step 2 finishes');
    expect(whenWords('finished:a,b', ['a', 'b', 'c']), 'a join').toBe('after steps 1 and 2 finish');
    expect(whenWords('approved:b', ['a', 'b'])).toBe('after you approve step 2');
    expect(stateWords(RUN.run.steps[1], ['repro', 'fix', 'review'])).toBe('ready: S01 ended its turn; no subagents running');
    expect(stateWords({ ...RUN.run.steps[1], state: 'held' }, [])).toBe('held: Release on its tab first');
    expect(sendable({ ...RUN.run.steps[1], state: 'held' })).toBe(false);
    expect(sendable({ ...RUN.run.steps[2], state: 'waiting' }), 'a new tab step waiting: Send anyway').toBe(true);
    expect(sendable({ ...RUN.run.steps[0], state: 'sent' })).toBe(false);
  });

  it("lists a project's saved presets first (its own, or any project's), then the built-ins; another project's never", () => {
    const p = (id: string, builtin: boolean, project?: string): PlaybookInfo => ({ id, name: id, steps: [], builtin, updated: 0, ...(project ? { project } : {}) });
    const list = [p('b1', true), p('mine', false, 'C:/Work/App/'), p('theirs', false, 'C:\\Work\\Web'), p('any', false), p('b2', true)];
    expect(presetsFor(list, 'c:\\work\\app').map((x) => x.id)).toEqual(['mine', 'any', 'b1', 'b2']);
    expect(presetsFor(list, 'C:\\Work\\Web').map((x) => x.id)).toEqual(['theirs', 'any', 'b1', 'b2']);
  });
});

describe('Send ▸ and Run plan', () => {
  it('fills the composer with the step\'s To, Mode, text and compose id, and sends nothing; Enter sends it with that id', () => {
    const w = world({ App: [1, 2] });
    const compose: unknown[] = [];
    w.store.composer.connect((m) => compose.push(m), ['compose']);
    const r = runOf('C:\\Work\\App').run;
    sendStep(w.store, r, r.steps[1]);
    const c = w.store.composer;
    expect([c.open.value, c.to.value, c.mode.value, c.text.value]).toEqual([true, [1], 'ask', 'Fix it; show the test passing.']);
    expect(compose).toEqual([]);
    expect(sent).toEqual([]);
    expect(c.submit()).toBe(true);
    expect(compose).toEqual([{ type: 'compose', id: 'run-0123456789ab-fix', to: [1], text: 'Fix it; show the test passing.', hold: true }]);
    // The next message is a new one.
    c.text.value = 'hello';
    c.submit();
    expect((compose[1] as { id: string }).id).not.toMatch(/^run-/);
    // A held or sent step fills nothing.
    c.text.value = '';
    sendStep(w.store, r, { ...r.steps[1], state: 'held' });
    sendStep(w.store, r, { ...r.steps[0], state: 'sent' });
    expect(c.text.value).toBe('');
  });

  it("selects a placeholder left in the step (no goal typed), and the composer refuses Send until it is replaced", () => {
    const w = world({ App: [1] });
    const compose: unknown[] = [];
    w.store.composer.connect((m) => compose.push(m), ['compose']);
    const r = runOf('C:\\Work\\App', (x) => (x.steps[1].text = 'Fix ‹the goal›; show the test passing.')).run;
    sendStep(w.store, r, r.steps[1]);
    const c = w.store.composer;
    expect(c.caret.value).toEqual([4, 14]);
    expect(c.blocked.value).toBe('Replace ‹the goal› with your words first');
    expect(c.submit()).toBe(false);
    expect(compose).toEqual([]);
    c.text.value = 'Fix the crash; show the test passing.';
    expect(c.submit()).toBe(true);
    // No placeholder: the caret at the end.
    sendStep(w.store, r, { ...r.steps[1], text: 'Go.' });
    expect(c.caret.value).toEqual([3, 3]);
  });

  it('asks for a step\'s new tabs first, and fills the composer only once the run says they started', () => {
    const w = world({ App: [1] });
    const r = runOf('C:\\Work\\App', (x) => (x.steps[2].state = 'ready'));
    take(raw(r));
    sendStep(w.store, r.run, r.run.steps[2]);
    expect(sent).toEqual([{ type: 'run_spawn', run_id: r.run.run_id, step: 'review' }]);
    expect(w.store.composer.open.value).toBe(false);
    // Another step's change: nothing yet.
    take(raw(runOf('C:\\Work\\App', (x) => ((x.steps[2].state = 'ready'), (x.steps[1].state = 'sent')))));
    expect(w.store.composer.open.value).toBe(false);
    take(raw(runOf('C:\\Work\\App', (x) => ((x.steps[2].state = 'ready'), (x.steps[2].spawned = true), (x.steps[2].sessions = [7])))));
    expect([w.store.composer.open.value, w.store.composer.to.value, w.store.composer.next]).toEqual([true, [7], 'run-0123456789ab-review']);
  });

  it('starts the run on Run plan, typing nothing, and fills step 1 when the new run comes; a refusal fills nothing', () => {
    const w = world({ App: [1] });
    runsLink.studio.value = { project: w.key('App'), folder: 'C:\\Work\\App' };
    const plan = server('run_plan') as unknown as RunPlan;
    startRun(w.store, plan, ['review']);
    expect(sent).toEqual([{ type: 'run_start', plan_id: 'p0123456789ab', isolate_steps: ['review'] }]);
    expect(w.store.composer.open.value).toBe(false);
    take(raw(runOf('C:\\Work\\App', (x) => (x.steps[0].state = 'ready'))));
    expect([w.store.composer.open.value, w.store.composer.text.value, runsLink.studio.value]).toEqual([true, RUN.run.steps[0].text, null]);
    // Refused: nothing filled, the next run of the project fills nothing either.
    take(raw({ type: 'run_ended', run_id: runOf('C:\\Work\\App').run.run_id, reason: 'ended' }));
    expect(runsLink.runs.value.size).toBe(0);
    w.store.composer.close();
    w.store.composer.text.value = '';
    startRun(w.store, plan, []);
    take(raw(server('run_refused')));
    take(raw(runOf('C:\\Work\\App', (x) => (x.steps[0].state = 'ready')))); // another window's run: its step 1 ready
    expect(w.store.composer.text.value).toBe('');
  });
});
