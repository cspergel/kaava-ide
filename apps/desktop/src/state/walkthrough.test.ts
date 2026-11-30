// The two doors' model (state/walkthrough.ts): `plan_found` read as the contract's fixture says
// (crates/kaava-ipc/fixtures/plan_find_msgs.json), the survey's fallback, the plan preselected, the
// team suggestion on a few fixtures (pure local rules: no tokens; a hint in the Smart brief), and
// the brief each start builds: autonomous, no interview, blockers only, one at a time.
import { describe, expect, it } from 'vitest';
import fixtures from '../../../../crates/kaava-ipc/fixtures/plan_find_msgs.json';
import { LEEWAY } from './cosPrompts';
import { presetOf } from './playbooks';
import { changeText, defaultsLine } from './runDefaults';
import { BLOCKER_EXAMPLE, briefFor, countPlan, DEFAULTS, fromSurvey, parseFound, preselect, suggestTeam, type Choices, type RepoShape } from './walkthrough';

const server = (name: string): unknown => fixtures.server.find((e) => e.name === name)!.json;

describe('plan discovery', () => {
  it('reads the contract’s plan_found, newest first, and refuses anything else', () => {
    const f = parseFound(server('plan_found'))!;
    expect(f.files.map((x) => x.path)).toEqual(['docs/plans/2026-11-29-offline.md', 'PLAN.md']);
    expect(f.files[0]).toMatchObject({ title: 'Offline reading', phases: 3, tasks: 14 });
    expect(f.repo?.mockups).toBe(true);
    expect(preselect(f), 'the newest').toBe('docs/plans/2026-11-29-offline.md');
    expect(preselect(f, ['PLAN.md']), "New project's plan first").toBe('PLAN.md');
    expect(parseFound({ type: 'plan_found', path: 'C:\\a', files: [] }), 'no repo').toBeNull();
    expect(parseFound({ type: 'plan_found', path: 'C:\\a', files: [{ path: 1 }], repo: { files: 0 } })).toBeNull();
    expect(parseFound({ type: 'plan_survey' })).toBeNull();
  });

  it('finds none: an empty list, nothing preselected (the step offers pick or type)', () => {
    const f = parseFound(server('plan_found_none'))!;
    expect(f.files).toEqual([]);
    expect(preselect(f)).toBeNull();
  });

  it('falls back on the survey’s files: its plan files only', () => {
    const f = fromSurvey('C:\\Work\\App', [
      { path: 'ROADMAP.md', bytes: 1 },
      { path: 'PLAN.md', bytes: 2 },
      { path: 'docs/plans/2026-11-20-offline.md', bytes: 3 },
      { path: 'CHANGELOG.md', bytes: 4 },
      { path: 'docs/BUILD-PLAN.md', bytes: 5 },
    ]);
    expect(f.files.map((x) => x.path)).toEqual(['PLAN.md', 'docs/plans/2026-11-20-offline.md', 'docs/BUILD-PLAN.md']);
    expect(f.repo).toBeNull();
  });

  it('counts a picked plan’s phases and tasks as the supervisor does', () => {
    expect(countPlan('# P\n## Phase 1\n- [ ] a\n- [x] b\n```\n- [ ] no\n```\n## Phase 2\n### Task 3\n')).toEqual({ phases: 2, tasks: 3 });
    expect(countPlan('## A\n## B\n')).toEqual({ phases: 2, tasks: 0 });
  });
});

const repo = (files: number, exts: string[], top: string[] = [], mockups = false): RepoShape => ({ files, exts: exts.map((ext) => ({ ext, files: 10 })), top, mockups });

describe("the team suggestion (local rules, no tokens)", () => {
  it('a small single-file plan: Solo', () => {
    const s = suggestTeam({ phases: 0, tasks: 2, bytes: 900 }, repo(12, ['md', 'py']));
    expect([s.solo, s.text]).toEqual([true, 'Solo: one Claude']);
    expect(s.reason).toContain('2 tasks');
  });

  it('a modest plan: 1 lead, no architect', () => {
    const s = suggestTeam({ phases: 2, tasks: 6, bytes: 4000 }, repo(150, ['ts']));
    expect([s.solo, s.leads, s.architect, s.text]).toEqual([false, ['build'], false, '1 lead + implementers']);
  });

  it('a large plan with a UI and mockups: 3 leads (backend, UI, tests) + architect', () => {
    const s = suggestTeam({ phases: 4, tasks: 20, bytes: 30_000 }, repo(900, ['ts', 'tsx', 'rs'], ['apps', 'crates'], true));
    expect(s.text).toBe('3 leads (backend, UI, tests) + architect');
    expect(s.reason).toBe('A large job: 20 tasks in 4 phases, 900 files, a UI and mockups.');
  });

  it('a large plan with no UI: a core lead and tests; no plan counted in a large folder is still a team', () => {
    expect(suggestTeam({ phases: 3, tasks: 12 }, repo(50, ['go'])).text).toBe('2 leads (backend, tests) + architect');
    expect(suggestTeam(null, repo(1200, ['md'])).solo).toBe(false);
    expect(suggestTeam(null, null).solo, 'a typed goal in an empty folder').toBe(true);
  });
});

const base: Choices = { folder: 'C:\\Work\\App', name: 'App', plan: { kind: 'found', path: 'docs/plans/x.md' }, ...DEFAULTS };
const big = suggestTeam({ phases: 4, tasks: 20 }, repo(900, ['ts', 'tsx', 'rs'], [], true));
/** The interview's words (the old brief): none may come back. */
const INTERVIEW = [/interview me/i, /in rounds/i, /each round/i, /"done": true and a short summary/, /wait for my confirmation/];

describe('the defaults', () => {
  it('Smart, architect Opus, leeway Goal, shown in one line', () => {
    expect(DEFAULTS).toEqual({ team: 'smart', architect: 'opus', leeway: 'goal' });
    expect(defaultsLine(DEFAULTS)).toBe('Smart mode · architect Opus · leeway Goal');
    expect(defaultsLine({ ...DEFAULTS, team: 'pick', architect: 'fable', leeway: 'plan' })).toBe('Team Builder · architect Fable · leeway Plan');
    expect(defaultsLine({ ...DEFAULTS, team: 'solo' })).toBe('Solo · leeway Goal');
  });
});

describe('the brief: autonomous, no interview, blockers only', () => {
  it('a plan at the defaults: reads it, writes the plan, spins up a Smart team and builds, reports, asks only blockers one at a time', () => {
    const b = briefFor(base, big);
    for (const re of INTERVIEW) expect(b, String(re)).not.toMatch(re);
    expect(b).toContain('You are the Chief of Staff for this goal: build App as docs/plans/x.md describes.');
    expect(b).toContain('there is no design interview');
    expect(b).toContain('First: read the plan, docs/plans/x.md, whole.');
    expect(b).toContain('Never stop for a review');
    expect(b).toContain('The task graph: the first ```json block of docs/BUILD-PLAN.md');
    expect(b).toContain('kaava.build-plan/2');
    expect(b).toContain('Team: Smart. Spin the team up yourself');
    expect(b).toContain("Kaava's quick look suggests 3 leads (backend, UI, tests) + architect");
    expect(b).toContain('The architect runs on Opus');
    expect(b).toContain('Then build: compute the ready frontier');
    expect(b).toContain('Report: append a line to docs/cos/app/reports/kaava-lead.jsonl');
    expect(b).toContain(`Leeway is ${LEEWAY.goal.words}`);
    expect(b).toContain('Ask me only about a real blocker');
    expect(b).toContain('Ask one question at a time, in plain short words');
    expect(b).toContain('holding exactly one question');
    expect(b).toContain(BLOCKER_EXAMPLE);
    expect(b).toContain('never send "done": true, and never a numbered list of questions');
    expect(b).not.toContain('stop for my review');
  });

  it('door 1: the new project’s plans and mockups, no team hint without a look', () => {
    const b = briefFor({ ...base, plan: { kind: 'new', plans: ['docs/plans/plan.md'] }, mockups: true });
    expect(b).toContain('build App as docs/plans/plan.md describes');
    expect(b).toContain("First: read this new project's plan, docs/plans/plan.md, whole.");
    expect(b).toContain('The mockups are already in docs/cos/mockups/');
    expect(b).not.toContain('quick look');
  });

  it('Map it and Resume at Goal: the presets’ own texts first, then on into building (their stop for review dropped)', () => {
    const map = briefFor({ ...base, plan: { kind: 'map' } }, big);
    expect(map).toContain('First: Map this project as it stands into `docs/BUILD-PLAN.md`.');
    expect(map).toContain('Change no code while you map');
    expect(map).not.toContain('so I can review it');
    expect(map).not.toContain('stop for my review');
    expect(map).toContain('Then build: compute the ready frontier');
    expect(map).toContain('Never stop for a review');
    const resume = briefFor({ ...base, plan: { kind: 'resume' } }, big);
    expect(resume).toContain('First: Pick up where we left off.');
    expect(resume).toContain("the Chief of Staff's log (docs/cos/log/)");
    expect(resume).toContain("go on: don't stop for my review");
    expect(resume).not.toContain('and stop for my review');
    expect(resume).toContain('Then build: compute the ready frontier');
    for (const b of [map, resume]) for (const re of INTERVIEW) expect(b, String(re)).not.toMatch(re);
  });

  it('Map it at Plan or Ask (Customize): the preset keeps its stop for review', () => {
    expect(briefFor({ ...base, plan: { kind: 'map' }, leeway: 'plan' }, big)).toContain(presetOf('map').text);
    expect(briefFor({ ...base, plan: { kind: 'resume' }, leeway: 'ask' }, big)).toContain('stop for my review');
    expect(briefFor({ ...base, leeway: 'plan' }, big)).toContain('Stop once, when the plan and the tickets are written, for my review');
  });

  it('Customize: Team Builder, Fable, Solo and a picked file each build their own', () => {
    const pick = briefFor({ ...base, team: 'pick', architect: 'fable' }, big);
    expect(pick).toContain("Team: I shape it myself in Kaava's Team Builder");
    expect(pick).toContain('The architect runs on Fable');
    const solo = briefFor({ ...base, team: 'solo' }, big);
    expect(solo.startsWith('Build this project: build App as docs/plans/x.md describes. Work alone in this tab')).toBe(true);
    expect(solo).not.toContain('Chief of Staff');
    expect(solo).not.toContain('architect');
    expect(solo).toContain('one short question at a time');
    const file = briefFor({ ...base, plan: { kind: 'file', name: 'brief.md', text: '# Brief\nDo X.' } }, big);
    expect(file).toContain('build App as brief.md describes');
    expect(file).toContain('The plan (brief.md, not in this folder):\n\n# Brief\nDo X.');
    expect(new Set([briefFor(base, big), pick, solo, file]).size).toBe(4);
  });
});

describe('Change how it runs (after the start)', () => {
  it('names only what changed, and takes effect at the next turn', () => {
    expect(changeText(DEFAULTS, { ...DEFAULTS, leeway: 'plan' })).toBe('Change of how you run, from your next turn: leeway is now Plan: stop once for my review of the plan and the tickets you have not started, then go on. Keep going with the plan; report as before.');
    expect(changeText(DEFAULTS, { ...DEFAULTS, architect: 'fable' })).toContain('the architect runs on Fable');
    expect(changeText(DEFAULTS, { ...DEFAULTS, architect: 'fable' })).not.toContain('leeway');
  });
});
