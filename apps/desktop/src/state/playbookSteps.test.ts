// Studio's step model (state/playbookSteps.ts; M2.5 and "Decided 2026-11-27"): the JSON it writes is
// the shared fixture the supervisor's parser takes whole; the tree's moves keep each step after
// what it names, refuse a loop, make a join on Shift-drop and in the Ready menu, and undo a join
// cleanly when a parent goes; Describe's request names the fence the reader looks for.
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import type { PlaybookStep } from '../runs';
import { addStep, depths, describeRequest, dropOn, fixRequest, fromJson, MAX_STEPS, moveStep, ordered, parents, removeStep, setStep, toChoices, toJson, whenChoices, type Draft } from './playbookSteps';
import { STUDIO_FIXTURE } from './playbookSteps.fixture';

const step = (id: string, when = 'now', to = 'lead'): PlaybookStep => ({ id, to, mode: 'ask', effort: 'low', when, text: id });
const d = (...steps: PlaybookStep[]): Draft => ({ name: 'P', steps });
const ids = (x: Draft): string[] => x.steps.map((s) => s.id);

describe('the JSON', () => {
  it('is the shared fixture the supervisor parses whole (format.rs `the_studio_s_json_parses_whole`)', () => {
    const fixture = readFileSync(fileURLToPath(new URL('../../../../crates/kaava-ipc/fixtures/playbook_studio.json', import.meta.url)), 'utf8');
    expect(toJson(STUDIO_FIXTURE) + '\n').toBe(fixture.replace(/\r\n/g, '\n'));
    // Read back, it is the same draft.
    const back = fromJson(fixture);
    expect('draft' in back && back.draft).toEqual(STUDIO_FIXTURE);
  });

  it('leaves out what is default (count 1, no model) and refuses a text it cannot show as steps', () => {
    const j = JSON.parse(toJson(d({ ...step('a', 'now', 'new'), count: 1 })));
    expect(Object.keys(j.steps[0])).toEqual(['id', 'to', 'mode', 'effort', 'when', 'text']);
    expect(fromJson('{')).toMatchObject({ error: expect.stringMatching(/^Not JSON/) });
    expect(fromJson('{"name": "x"}')).toMatchObject({ error: expect.stringContaining('"steps"') });
    expect(fromJson('{"name": "x", "steps": [{"id": "a"}]}')).toEqual({ error: 'Step 1 needs id, to, mode, effort, when and text' });
  });
});

describe('the tree', () => {
  it("reads a step's parents and depth: a join is one deeper than its deepest parent", () => {
    const x = d(step('a'), step('b', 'finished:a'), step('c', 'finished:a'), step('j', 'finished:b,c'), step('r', 'approved:a'));
    expect(x.steps.map(parents)).toEqual([[], ['a'], ['a'], ['b', 'c'], ['a']]);
    expect(depths(x.steps)).toEqual([0, 1, 1, 2, 1]);
  });

  it('reorders the list so each step follows what it names, stably, and refuses a loop', () => {
    const x = d(step('a'), step('b'), step('c'));
    // a after c: a moves after c, the rest keeps its order.
    expect(ids(setStep(x, 0, { when: 'finished:c' }))).toEqual(['b', 'c', 'a']);
    // Going to step c's tabs counts too.
    expect(ids(setStep(x, 0, { to: 'step:c' }))).toEqual(['b', 'c', 'a']);
    // A loop (b after a after b) is refused: the draft as it was.
    const y = d(step('a'), step('b', 'finished:a'));
    expect(setStep(y, 0, { when: 'finished:b' })).toBe(y);
    expect(ordered([step('a', 'finished:b'), step('b', 'finished:a')])).toBeNull();
    // A text edit keeps the order and the objects of the other steps.
    const z = setStep(y, 1, { text: 'new' });
    expect([ids(z), z.steps[0]]).toEqual([['a', 'b'], y.steps[0]]);
  });

  it('puts a dropped step after the one it lands on, beside its other parents with Shift, or at the start', () => {
    const x = d(step('a'), step('b'), step('c', 'finished:a'));
    const after = dropOn(x, 'b', 'a');
    expect(after.steps.find((s) => s.id === 'b')!.when).toBe('finished:a');
    const join = dropOn(x, 'c', 'b', true);
    expect(join.steps.find((s) => s.id === 'c')!.when).toBe('finished:a,b');
    expect(dropOn(join, 'c', 'b', true).steps.find((s) => s.id === 'c')!.when, 'a parent once').toBe('finished:a,b');
    expect(dropOn(x, 'c', null).steps.find((s) => s.id === 'c')!.when).toBe('now');
    // An approved: step joined by Shift-drop starts a new join (its approval is not a finish).
    const ap = d(step('a'), step('b'), step('c', 'approved:a'));
    expect(dropOn(ap, 'c', 'b', true).steps.find((s) => s.id === 'c')!.when).toBe('finished:b');
    expect(dropOn(x, 'a', 'a')).toBe(x);
    expect(dropOn(x, 'a', 'c'), 'a drop onto its own child: a loop, refused').toBe(x);
  });

  it("offers in the Ready menu every step not waiting on it, a join with each other, and never itself or its descendants", () => {
    const x = d(step('a'), step('b', 'finished:a'), step('c'), step('j', 'finished:b'));
    const menu = whenChoices(x, 1).map(([w]) => w);
    expect(menu).toEqual(['now', 'finished:a', 'finished:c', 'finished:a,c', 'approved:a', 'approved:c']);
    expect(menu.some((w) => w.includes('b')), 'itself').toBe(false);
    expect(menu.some((w) => w.includes('j')), 'its descendant (a loop)').toBe(false);
    expect(whenChoices(d(step('a'), step('b'), step('j', 'finished:a,b')), 2).find(([w]) => w === 'finished:a,b')).toEqual(['finished:a,b', 'after steps 1 and 2 finish']);
    expect(whenChoices(d(step('a', 'tasks:1.1')), 0).at(-1)).toEqual(['tasks:1.1', 'tasks:1.1']);
    expect(toChoices(x, 1).map(([t]) => t)).toEqual(['lead', 'pick', 'new', 'new_isolated', 'step:a', 'step:c']);
  });

  it('takes a parent out of a join when it goes, starts a lone child at once, and sends what went to its tabs to the lead', () => {
    const x = d(step('a'), step('b'), step('j', 'finished:a,b', 'step:a'), step('k', 'finished:a'));
    const r = removeStep(x, 0);
    expect(r.steps.map((s) => [s.id, s.when, s.to])).toEqual([['b', 'now', 'lead'], ['j', 'finished:b', 'lead'], ['k', 'now', 'lead']]);
    expect(removeStep(x, 9)).toBe(x);
  });

  it('moves a step with Alt+↑/↓ only past steps it does not need, and adds up to six steps, Opus first', () => {
    const x = d(step('a'), step('b', 'finished:a'), step('c'));
    expect(moveStep(x, 1, -1), 'before its parent').toBeNull();
    expect(ids(moveStep(x, 2, -1)!)).toEqual(['a', 'c', 'b']);
    expect(moveStep(x, 0, -1)).toBeNull();
    expect(moveStep(x, 2, 1)).toBeNull();
    let y: Draft = { name: 'P', steps: [] };
    for (let k = 0; k < MAX_STEPS + 1; k++) y = addStep(y);
    expect(y.steps.length).toBe(MAX_STEPS);
    expect(y.steps.map((s) => s.model)).toEqual(Array(MAX_STEPS).fill('opus'));
    expect(y.steps[1]).toMatchObject({ to: 'step:s1', when: 'finished:s1' });
  });
});

describe("Describe's requests", () => {
  it('ask for exactly one kaava-playbook block in the format, the words kept, and no other work', () => {
    const r = describeRequest('  plan, then two reviews  ');
    expect(r.split('\n')[0]).toBe('Draft a Kaava playbook (kaava.playbook/1) for this project: plan, then two reviews');
    expect(r).toContain('```kaava-playbook');
    expect(r).toMatch(/do no other work/);
    expect(r).toContain('finished:<id>,<id> (ready once all of them finished)');
    expect(r).not.toMatch(/\/effort|\/model/);
    expect(fixRequest('line 3, column 2: ', 'missing field `name`')).toContain('(line 3, column 2: missing field `name`)');
  });
});
