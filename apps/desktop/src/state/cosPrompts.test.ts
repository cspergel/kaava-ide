// The Chief of Staff's prompts (docs/plans/2026-11-28-chief-of-staff-teams.md, §4.1, §4.2, §2.10,
// §2.11; CS-B1, CS-B6, CS13): each one only fills the composer; none names /model or /effort; each
// leeway level says exactly the kinds that wait, as the role bodies' fixture does.
import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';
import fixtures from '../../../../crates/kaava-ipc/fixtures/cos_msgs.json';
import type { Leeway, QuestionsReply, TeamSpec } from '../runs';
import { answerText, buildPrompt, confirmText, folderOk, interviewPrompt, LEEWAY, QUESTIONS_EXAMPLE, rootOf, rootOfGoal, skillsFound, slugOf, specPhase } from './cosPrompts';

const roles = readFileSync('../../crates/kaava-ipc/fixtures/cos_roles.md', 'utf8').replace(/\r\n/g, '\n');
const section = (key: string): string => roles.split('\n## ').find((p) => p.startsWith(`${key}\n`))!.slice(key.length + 1).trim();
const block = (name: string): NonNullable<QuestionsReply['block']> => (fixtures.server.find((e) => e.name === name)!.json as unknown as QuestionsReply).block!;
const KINDS = ['replan', 'scope', 'reroute', 'budget', 'outside', 'phase'];

const team = (leeway?: Leeway): TeamSpec => ({
  name: 'Chief of Staff · offline-reading',
  lead: { label: 'Chief of Staff', subagents: [], tab: true },
  teams: [],
  limits: { total: 12, parallel: 4 },
  agent_files: true,
  ...(leeway ? { leeway } : {}),
  cos: { folder: 'docs/cos/offline-reading', integration: 'worktree-kaava-cos-offline-reading' },
});

describe('the interview', () => {
  it("asks for rounds, recommendations a yes accepts, and one kaava-questions block in the reader's shape", () => {
    const t = interviewPrompt('  add offline reading with resume ');
    expect(t.startsWith('You are the Chief of Staff for this goal: add offline reading with resume.')).toBe(true);
    expect(t).toContain('```kaava-questions block in this shape: ' + QUESTIONS_EXAMPLE);
    expect(JSON.parse(QUESTIONS_EXAMPLE)).toEqual({ round: 1, questions: [{ n: 1, q: '…', recommended: '…', why: '…' }], done: false, summary: null });
    expect(t).toContain('"done": true');
    expect(t).toContain('Change no file until I confirm.');
    expect(t).not.toContain('grilling');
    expect(interviewPrompt('x', ['grilling'])).toContain('Use your grilling skill for the rounds');
    for (const p of [t, confirmText('docs/cos/x'), buildPrompt(team('goal'), 'S1', { turns: 50 })]) expect(p).not.toMatch(/\/model|\/effort/);
  });

  it('answers in the block\'s order: "yes" for a Yes, the user\'s words for a No', () => {
    const b = block('questions_reply');
    expect(answerText(b, [])).toBe('1. yes\n2. yes');
    expect(answerText(b, [{ yes: true, text: '' }, { yes: false, text: ' keep it\nin memory ' }])).toBe('1. yes\n2. no: keep it in memory');
    expect(answerText(b, [{ yes: true, text: 'and log it' }, { yes: false, text: '' }])).toBe('1. yes: and log it\n2. no');
  });

  it('confirms with the spec, the tickets and the plan as the graph; Use them names the skills', () => {
    const c = confirmText('docs/cos/offline-reading');
    expect(c.startsWith('Confirmed. Write the spec and the tickets as agreed')).toBe(true);
    expect(c).toContain('docs/cos/offline-reading/tickets/');
    expect(c).toContain('kaava.build-plan/2');
    expect(confirmText('d', ['to-spec', 'to-tickets', 'tdd'])).toContain('Use your to-spec and to-tickets skills');
    expect(skillsFound(['tdd', 'mattpocock:to-tickets', 'other', 'to-ticketsx'])).toEqual(['to-tickets', 'tdd']);
  });

  it('slugs a goal as the supervisor slugs a label, and checks a folder as the team check does', () => {
    expect(slugOf('Add offline reading, with resume!')).toBe('add-offline-reading-with-resume');
    expect(slugOf('--API: v2--')).toBe('api-v2');
    expect(slugOf('日本')).toBe('');
    expect(slugOf('a'.repeat(60))).toBe('a'.repeat(40));
    expect(rootOf(' \\docs\\cos\\ ')).toBe('docs/cos');
    expect(['docs/cos', 'notes/c-o_s.1'].every(folderOk)).toBe(true);
    expect(['', 'docs/../x', 'docs/./x', 'C:/x', 'a b'].some(folderOk)).toBe(false);
  });
});

describe('the build prompt', () => {
  it('says the folder, the phase, the integration branch, the limits and the report file', () => {
    const t = buildPrompt(team('plan'), 'S1');
    expect(t).toContain('Build the spec in docs/cos/offline-reading through its tickets in docs/BUILD-PLAN.md (phase S1). Work on worktree-kaava-cos-offline-reading');
    expect(t).toContain('within 12 agents out and 4 at once');
    expect(t).toContain('docs/cos/offline-reading/reports/kaava-lead.jsonl');
    expect(t).toContain('at most every 10 minutes');
    expect(t).toContain('Never merge into main, never push');
    expect(t.length).toBeLessThanOrEqual(4000);
  });

  it("names the project's own Chief of Staff folder everywhere, never the default (a non-default folder works)", () => {
    const own = { ...team('plan'), cos: { folder: 'notes/chief/offline-reading' } };
    const t = buildPrompt(own, 'S1');
    expect(t).toContain('refresh notes/chief/context/');
    expect(t).toContain('Keep notes/chief/log/');
    expect(t).toContain('into notes/chief/log/retros/');
    expect(interviewPrompt('x', [], 'notes/chief')).toContain('Read notes/chief/log/index.md first');
    for (const p of [t, interviewPrompt('x', [], 'notes/chief')]) expect(p).not.toContain('docs/cos');
    expect([rootOfGoal('notes/chief/g/'), rootOfGoal('g')]).toEqual(['notes/chief', 'docs/cos']);
  });

  it('writes each leeway level\'s permissions and exactly its waiting kinds, as the role bodies do (CS13)', () => {
    for (const level of ['ask', 'plan', 'goal'] as const) {
      const t = buildPrompt(team(level), 'S1');
      const waits = t.split('For ')[1].split(', write the report line')[0];
      expect(KINDS.filter((k) => waits.includes(k)), level).toEqual([...LEEWAY[level].waits].sort((a, b) => KINDS.indexOf(a) - KINDS.indexOf(b)));
      // The fixture's level line names the same kinds.
      const fixture = section(`leeway: ${level}`).split('For a')[1].split('write the report line')[0];
      expect(KINDS.filter((k) => fixture.includes(k)), `${level}: the fixture`).toEqual(KINDS.filter((k) => waits.includes(k)));
      expect(t).toContain(`Leeway is ${LEEWAY[level].words}: ${LEEWAY[level].may}.`);
    }
    // No level set: Ask (a project's first run).
    expect(buildPrompt(team(), 'S1')).toContain('Leeway is Ask: do nothing beyond your tickets.');
  });

  it('starts with /goal only when the user ticked it, and never at Ask', () => {
    expect(buildPrompt(team('plan'), 'S1').startsWith('/goal')).toBe(false);
    const g = buildPrompt(team('plan'), 'S1', { turns: 80 });
    expect(g.startsWith("/goal every ticket of phase S1 in docs/BUILD-PLAN.md is done and the project's tests pass, or stop after 80 turns\n\nBuild the spec")).toBe(true);
    expect(buildPrompt(team('ask'), 'S1', { turns: 80 }).startsWith('/goal')).toBe(false);
  });

  it('reads the phase to build from the plan: the newest with a spec', () => {
    const plan = (fixtures.server.find((e) => e.name === 'plan_v2')!.json as { plan: Record<string, unknown> }).plan;
    expect(specPhase(plan)).toBe('S1');
    expect(specPhase({ phases: [{ id: '1' }, { id: 'S2', spec: 'x' }, { id: '3' }] })).toBe('S2');
    expect(specPhase({ phases: [{ id: '1' }, { id: '2' }] })).toBe('2');
    expect(specPhase(undefined)).toBeUndefined();
  });
});
