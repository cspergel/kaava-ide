// The planning presets as data (the controller plan, "Decided 2026-11-27 (the user): planning
// presets for existing projects"): their order for an existing project and a new folder, what
// "Import my existing plan" names, the schema they ask for (the board's own check reads it whole;
// crates/kaava-supervisor/tests/plan_presets.rs reads it with the supervisor's reader), and that
// they are Opus hints and composer text only.
import { describe, expect, it } from 'vitest';
import { checkPlan } from './buildmap';
import { CARET, CREATE, EXAMPLE, fill, importFiles, planPresets, PLAYBOOKS, presetOf, startRows, type Found } from './playbooks';

const f = (path: string, extra: { section?: string } = {}): Found['files'][number] => ({ path, bytes: 100, ...extra });
const found = (files: Found['files'], more = 0, kaava_plans = false, existing = true): Found => ({ existing, files, more, kaava_plans });
const ids = (s?: Found): string[] => planPresets(s).map((p) => (p === CREATE ? 'create' : p.id));

describe('the planning presets', () => {
  it('an existing project: Map this project first and Create a build plan last; a new folder (or none surveyed) the other way', () => {
    expect(ids(found([f('TODO.md')]))).toEqual(['map', 'import', 'resume', 'next', 'stabilize', 'create']);
    expect(ids(found([], 0, false, true)), 'existing with nothing to import').toEqual(['map', 'resume', 'next', 'stabilize', 'create']);
    expect(ids(found([], 0, false, false))).toEqual(['create', 'map', 'resume', 'next', 'stabilize']);
    expect(ids(undefined), 'not surveyed: as the empty state always was').toEqual(['create', 'map', 'resume', 'next', 'stabilize']);
    expect(planPresets(undefined).map((p) => p.label)).toEqual(['Create a build plan', 'Map this project', 'Pick up where we left off', 'Plan the next milestone', 'Stabilize']);
    expect(CREATE.text, 'Create is Plan & delegate, word for word').toBe(PLAYBOOKS.find((p) => p.id === 'plan')!.text);
  });

  it('each has a Mode and an Opus effort hint, no caret mark, and asks to stop for review without sending itself', () => {
    const all = planPresets(found([f('ROADMAP.md')])).filter((p) => p !== CREATE);
    expect(all.map((p) => [p.label, p.mode, p.effort])).toEqual([
      ['Map this project', 'plan', 'high'],
      ['Import my existing plan', 'plan', 'medium'],
      ['Pick up where we left off', 'plan', 'medium'],
      ['Plan the next milestone', 'plan', 'high'],
      ['Stabilize', 'review', 'high'],
    ]);
    for (const p of all) {
      expect(p.text.includes(CARET), p.id).toBe(false);
      expect(fill(p), p.id).toEqual({ text: p.text, caret: [p.text.length, p.text.length] });
      expect(p.text, p.id).toMatch(/stop (once the plan is written so I can review it|for my review)/);
      expect(p.text, `${p.id}: Kaava never types /effort or /model`).not.toMatch(/\/effort|\/model/);
      expect(p.text.length, p.id).toBeLessThan(4000);
    }
    expect(presetOf('map').text).toMatch(/Change no code and no other file/);
    expect(presetOf('map').text, 'done only with evidence').toMatch(/`done` task only with evidence/);
  });

  it('the plans they write are asked for in the reader\'s exact shape: the example checks whole', () => {
    const plan = checkPlan(JSON.parse(EXAMPLE));
    expect(plan).not.toBeNull();
    expect([plan!.phases.length, plan!.tasks.length, plan!.revisions.length]).toEqual([1, 1, 1]);
    expect(JSON.parse(EXAMPLE).schema).toBe('kaava.build-plan/1');
    for (const id of ['map', 'import', 'next', 'stabilize'] as const) {
      expect(presetOf(id).text, id).toContain(EXAMPLE);
      expect(presetOf(id).text, id).toContain('not_started, working, needs_you, in_review, done or failed');
      expect(presetOf(id).text, id).toContain('first ```json block in `docs/BUILD-PLAN.md`');
    }
    // The check is a real one: the example with a task's phase missing does not check.
    const broken = JSON.parse(EXAMPLE);
    delete broken.tasks[0].phase;
    expect(checkPlan(broken)).toBeNull();
  });

  it('Import names the files found: the changelog\'s latest entries, a README\'s section, and the docs/plans past the cap', () => {
    const s = found([f('ROADMAP.md'), f('docs/plans/2026-a.md'), f('CHANGELOG.md'), f('README.md', { section: 'Roadmap' })], 3);
    expect(presetOf('import', s).text).toMatch(/^Import my existing plan from `ROADMAP\.md`, `docs\/plans\/2026-a\.md`, `CHANGELOG\.md` \(its latest entries only\), the “Roadmap” section of `README\.md` and 3 more in `docs\/plans\/` into `docs\/BUILD-PLAN\.md`\./);
    // A changelog alone is a history, not a plan: nothing to import.
    expect(importFiles(found([f('CHANGELOG.md')]))).toEqual([]);
    expect(ids(found([f('CHANGELOG.md')]))).not.toContain('import');
    // Kaava's own docs/plans are offered as the Build Map's source instead: not imported.
    const k = found([f('TODO.md'), f('docs/plans/2026-a.md')], 2, true);
    expect(importFiles(k).map((x) => x.path)).toEqual(['TODO.md']);
    expect(presetOf('import', k).text).toMatch(/^Import my existing plan from `TODO\.md` into/);
    expect(importFiles(found([f('docs/plans/2026-a.md')], 0, true))).toEqual([]);
    // Map and Pick up name the notes found, docs/plans as one.
    expect(presetOf('map', s).text).toContain('(Kaava found `ROADMAP.md`, `CHANGELOG.md` (its latest entries only), the “Roadmap” section of `README.md` and `docs/plans/` (4 files))');
    expect(presetOf('resume', found([f('docs/plans/a.md')])).text).toContain('(Kaava found `docs/plans/` (1 file))');
    expect(presetOf('map', found([])).text).toContain('the notes already here, without');
  });

  it("Start's rows: the presets but Create (it is Plan & delegate), first for an existing project, after the chips for a new one", () => {
    const old = startRows(found([f('TODO.md')]));
    expect(old.rows.map((p) => p.label)).toEqual(['Map this project', 'Import my existing plan', 'Pick up where we left off', 'Plan the next milestone', 'Stabilize', 'Build a feature', 'Fix an issue', 'Refactor', 'Plan & delegate', 'Review & QA']);
    expect(old.sep).toBe(5);
    const fresh = startRows(found([], 0, false, false));
    expect(fresh.rows.map((p) => p.id)).toEqual(['build', 'fix', 'refactor', 'plan', 'review', 'map', 'resume', 'next', 'stabilize']);
    expect(fresh.sep).toBe(5);
  });
});
