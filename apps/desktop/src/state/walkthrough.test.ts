// Run plan…'s model (state/walkthrough.ts): `plan_found` read as the contract's fixture says
// (crates/kaava-ipc/fixtures/plan_find_msgs.json), the survey's fallback, the plan preselected, the
// Team step's suggestion on a few fixtures (pure local rules: no tokens), and the brief each choice
// builds with the Chief of Staff's own prompts.
import { describe, expect, it } from 'vitest';
import fixtures from '../../../../crates/kaava-ipc/fixtures/plan_find_msgs.json';
import { interviewPrompt, LEEWAY } from './cosPrompts';
import { briefFor, countPlan, DEFAULTS, fromSurvey, parseFound, preselect, suggestTeam, summary, type Choices, type RepoShape } from './walkthrough';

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

describe("the Team step's suggestion (local rules, no tokens)", () => {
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

describe('the brief each choice builds', () => {
  it('defaults: the suggested team, Opus, Goal', () => {
    expect(DEFAULTS).toEqual({ team: 'recommended', architect: 'opus', leeway: 'goal' });
  });

  it('a team: the Chief of Staff interview prompt with the plan as its brief, then the team and the leeway', () => {
    const b = briefFor(base, big);
    expect(b.startsWith(interviewPrompt('build App as docs/plans/x.md describes', [], 'docs/cos', [], { plans: ['docs/plans/x.md'], mockups: false }))).toBe(true);
    expect(b).toContain('Team: Kaava suggests 3 leads (backend, UI, tests) + architect for this project');
    expect(b).toContain('the architect runs on Opus');
    expect(b).toContain(`How much to ask me: ${LEEWAY.goal.words}.`);
    expect(b).toContain('ask me only about real blockers');
  });

  it('Smart, Pick it myself and Solo each build their own; the architect and the leeway follow', () => {
    const smart = briefFor({ ...base, team: 'smart', architect: 'fable', leeway: 'plan' }, big);
    expect(smart).toContain('Team: Smart.');
    expect(smart).toContain('the architect runs on Fable');
    expect(smart).toContain('stop once for my review of the spec and the tickets');
    const pick = briefFor({ ...base, team: 'pick', leeway: 'ask' }, big);
    expect(pick).toContain("Team: I shape it myself in Kaava's Team Builder");
    expect(pick).toContain('Ask me about anything the plan leaves open.');
    const solo = briefFor({ ...base, team: 'solo' }, big);
    expect(solo.startsWith('Build this project as docs/plans/x.md describes: read it first. Work alone in this tab')).toBe(true);
    expect(solo).not.toContain('Chief of Staff');
    expect(solo).not.toContain('architect');
    expect(new Set([briefFor(base, big), smart, pick, solo]).size).toBe(4);
  });

  it('a typed goal and a picked file', () => {
    expect(briefFor({ ...base, plan: { kind: 'goal', text: 'add offline reading' } }, big)).toContain('You are the Chief of Staff for this goal: add offline reading.');
    const file = briefFor({ ...base, plan: { kind: 'file', name: 'brief.md', text: '# Brief\nDo X.' } }, big);
    expect(file).toContain('build App as brief.md describes');
    expect(file).toContain('The plan (brief.md, not in this folder):\n\n# Brief\nDo X.');
  });

  it('the summary names the four choices', () => {
    expect(summary(base, big)).toEqual(['Project: App', 'Plan: docs/plans/x.md', 'Team: 3 leads (backend, UI, tests) + architect · architect Opus', 'Asks: Goal']);
    expect(summary({ ...base, team: 'solo' }, big)[2]).toBe('Team: Solo');
  });
});
