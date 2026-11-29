// The Chief of Staff's prompts (docs/plans/2026-11-28-chief-of-staff-teams.md, §4.1, §4.2, §2.10,
// §2.11; CS-B1, CS-B6, CS13): each one only fills the composer; none names /model or /effort; each
// leeway level says exactly the kinds that wait, as the role bodies' fixture does.
import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';
import fixtures from '../../../../crates/kaava-ipc/fixtures/cos_msgs.json';
import type { Leeway, QuestionsReply, TeamSpec } from '../runs';
import { agentNames, answerText, buildPrompt, confirmText, folderOk, interviewPrompt, LEEWAY, LOOK_NOWHERE, LOOK_NOWHERE_ATTACHED, MOCKUPS_RULE, mockupsParagraph, planSkeleton, withMockups, QUESTIONS_EXAMPLE, REVIEW_EXAMPLE, rootOf, rootOfGoal, skillsFound, slugOf, specPhase, TICKET_TEMPLATE } from './cosPrompts';
import { shapeFromGraph } from './teamShape';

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

/** A 3-ticket plan (two ready, one after both), shaped as the sheet shapes it. */
const PLAN3 = {
  phases: [{ id: 'S1', name: 'x', spec: 'docs/cos/g/spec.md' }],
  tasks: [
    { id: 'T01', phase: 'S1', name: 'a', state: 'not_started', after: [], area: 'main', size: 'S' },
    { id: 'T02', phase: 'S1', name: 'b', state: 'not_started', after: [], area: 'main', size: 'S' },
    { id: 'T03', phase: 'S1', name: 'c', state: 'not_started', after: ['T01', 'T02'], area: 'main', size: 'S' },
  ],
};
const shaped = (): TeamSpec => shapeFromGraph({ plan: PLAN3, slug: 'g', root: 'docs/cos', live: 1, cap: 8, leeway: 'plan' })!.spec;

describe('the interview', () => {
  it("asks for rounds, recommendations a yes accepts, and one kaava-questions block in the reader's shape", () => {
    const t = interviewPrompt('  add offline reading with resume ');
    expect(t.startsWith('You are the Chief of Staff for this goal: add offline reading with resume.')).toBe(true);
    expect(t).toContain('```kaava-questions block in this shape: ' + QUESTIONS_EXAMPLE);
    expect(JSON.parse(QUESTIONS_EXAMPLE)).toEqual({ round: 1, questions: [{ n: 1, q: '…', recommended: '…', why: '…' }], done: false, summary: null });
    expect(t).toContain('"done": true');
    expect(t).toContain('Change no file until I confirm');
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
    expect(confirmText('d/x', ['to-spec', 'to-tickets', 'tdd'])).toContain('Use your to-spec and to-tickets skills');
    expect(skillsFound(['tdd', 'mattpocock:to-tickets', 'other', 'to-ticketsx'])).toEqual(['to-tickets', 'tdd']);
  });

  // The E2E run (2026-11-28): "schema kaava.build-plan/2" alone sent the lead searching the user's
  // home and Kaava's source. The Confirm carries every format inline, and says to look nowhere else.
  it('carries the v2 skeleton, the ticket template and the folder layout inline, and says to look nothing up outside', () => {
    const c = confirmText('docs/cos/offline-reading');
    for (const p of [c, interviewPrompt('x'), buildPrompt(team('plan'), 'S1')]) expect(p).toContain(LOOK_NOWHERE);
    // The skeleton parses, is v2, and has one phase with its spec and one task with the v2 fields.
    const json = c.split('in this shape: ')[1].split('. A task per ticket')[0];
    const plan = JSON.parse(json) as { schema: string; phases: Record<string, unknown>[]; tasks: Record<string, unknown>[] };
    expect(plan.schema).toBe('kaava.build-plan/2');
    expect(plan.phases).toEqual([{ id: 'S1', name: '… (spec)', spec: 'docs/cos/offline-reading/spec.md' }]);
    expect(Object.keys(plan.tasks[0])).toEqual(expect.arrayContaining(['ticket', 'after', 'area', 'size', 'state']));
    expect(planSkeleton('docs/cos/g')).toBe(JSON.stringify(JSON.parse(planSkeleton('docs/cos/g'))));
    // The ticket file's front matter and its four sections, and the folder's layout.
    expect(c).toContain(TICKET_TEMPLATE);
    for (const s of ['## Goal', '## Acceptance', '## Out of scope', '## Report', 'after: []', 'size: S']) expect(c).toContain(s);
    for (const f of ['docs/cos/offline-reading/spec.md', 'docs/cos/offline-reading/contracts.md', 'docs/cos/offline-reading/reports/', 'docs/cos/log/', 'docs/cos/context/']) expect(c).toContain(f);
    // Sane sizes: the Confirm stays a short message.
    expect(c.length).toBeLessThanOrEqual(2200);
    expect(interviewPrompt('a goal').length).toBeLessThanOrEqual(1400);
    expect(buildPrompt(team('plan'), 'S1').length).toBeLessThanOrEqual(4000);
  });

  it("stops for a review at Ask, once at Plan, then go, and not at Goal-level", () => {
    expect(confirmText('d/x', [], 'ask')).toContain('Then stop for my review');
    expect(confirmText('d/x')).toContain('Then stop for my review');
    expect(confirmText('d/x', [], 'plan')).toContain('stop once for my review');
    const g = confirmText('d/x', [], 'goal');
    expect(g).not.toMatch(/Then stop/);
    expect(g).toContain("Don't stop for a review");
  });

  it('has the scouts write the pack before the first implementer, and wait for them', () => {
    const t = buildPrompt(shaped(), 'S1');
    const scouts = t.indexOf('start the scouts (kaava-scout-1 and kaava-scout-2)');
    expect(scouts).toBeGreaterThan(0);
    expect(scouts).toBeLessThan(t.indexOf('start one per ready ticket'));
    expect(t).toContain('Start no implementer while a section its ticket names is missing');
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
    expect(t).toContain('within 12 agents out and 4 implementers at once');
    expect(t).toContain('docs/cos/offline-reading/reports/kaava-lead.jsonl');
    expect(t).toContain('at most every 10 minutes');
    expect(t).toContain('Never merge into main, never push');
    expect(t.length).toBeLessThanOrEqual(4000);
  });

  it("names the project's own Chief of Staff folder everywhere, never the default (a non-default folder works)", () => {
    const own = { ...team('plan'), cos: { folder: 'notes/chief/offline-reading' } };
    const t = buildPrompt(own, 'S1');
    expect(t).toContain('write notes/chief/context/ yourself');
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

// E2E run 2 (2026-11-28, the plan's "E2E run 2 fixes"): the prompts named agents that weren't
// files, never asked for the review, counted the cap so a normal run needed a budget ack, told the
// lead to write the pack the scouts write, and doubled a goal's period.
describe('E2E run 2: the prompts', () => {
  it("names each agent as the approved team's files are named (agent_files.rs render), never a constant", () => {
    // The Rust test's tree (agent_files.rs `a_name_is_kaava_and_a_slug_unique_in_the_team…`).
    const rust: TeamSpec = {
      name: 'Shop',
      lead: { label: 'Lead', subagents: ['API', 'api', '日本', '', 'A.P.I'], tab: true },
      teams: [{ label: 'Backend lead', subagents: ['API', 'Database'] }],
      limits: { total: 8, parallel: 3 },
    };
    expect(agentNames(rust).map((a) => a.name)).toEqual(['kaava-api', 'kaava-api-2', 'kaava-agent', 'kaava-agent-2', 'kaava-a-p-i', 'kaava-backend-lead', 'kaava-api-3', 'kaava-database']);
    const t = buildPrompt(shaped(), 'S1');
    for (const n of ['kaava-scout-1 and kaava-scout-2', 'have kaava-merger merge', 'Use kaava-architect only', 'kaava-impl-1 and kaava-impl-2', 'start kaava-reviewer-standards and kaava-reviewer-spec']) expect(t).toContain(n);
    expect(t).not.toMatch(/kaava-scout[^-]/);
    // The architect removed in Team Builder: never named.
    const s = shaped();
    const at = s.lead.subagents.indexOf('Architect');
    const none = { ...s, lead: { ...s.lead, subagents: s.lead.subagents.filter((_, i) => i !== at), picks: s.lead.picks!.filter((_, i) => i !== at) } };
    expect(buildPrompt(none, 'S1')).not.toContain('kaava-architect');
  });

  it('has the lead run the reviewers at the end, with the review block the reader takes', () => {
    const t = buildPrompt(shaped(), 'S1');
    expect(t.indexOf('At the end, once every ticket is merged')).toBeGreaterThan(t.indexOf('Then loop'));
    expect(t).toContain('```kaava-review block in this shape');
    expect(t).toContain(REVIEW_EXAMPLE);
    // crates/kaava-supervisor/src/cos/blocks.rs `RawReview`: axis, findings (severity, file, line, text), summary.
    const b = JSON.parse(REVIEW_EXAMPLE) as { axis: string; summary: string; findings: Record<string, unknown>[] };
    expect(Object.keys(b).sort()).toEqual(['axis', 'findings', 'summary']);
    expect(Object.keys(b.findings[0]).sort()).toEqual(['file', 'line', 'severity', 'text']);
    expect(b.summary).toMatch(/^<verdict first/);
    for (const k of ['reviewer_standards', 'reviewer_spec']) expect(section(k)).toMatch(/"summary" \(your verdict first[^)]*\) and "findings", each with "severity" \(high, medium or low\), "file", "line" and "text"/);
    expect(t.length).toBeLessThanOrEqual(4000);
  });

  it('counts agents out so a normal 3-ticket run fits the shaped total: no budget ack for it', () => {
    const s = shaped();
    const t = buildPrompt(s, 'S1');
    expect(t).toContain('the merger and each reviewer once however many merges');
    expect(t).toContain(`${s.limits.parallel} implementers at once`);
    // By the prompt's rule: 3 implementer runs, the scouts, the architect, the merger once, 2 reviewers.
    const roles = agentNames(s).map((a) => a.role);
    const count = (r: string): number => roles.filter((x) => x === r).length;
    expect(3 + count('scout') + count('architect') + 1 + 2).toBe(s.limits.total);
  });

  it("doesn't tell the lead to write the pack the scouts write", () => {
    const c = confirmText('docs/cos/g', [], 'plan');
    expect(c).toContain("leave it to the scouts, whom the build prompt starts; don't write it yourself");
    expect(confirmText('docs/cos/g', [], 'plan', false)).not.toContain('leave it to the scouts');
    expect(c.length).toBeLessThanOrEqual(2200);
  });

  it("keeps a goal's own end mark: no double period", () => {
    expect(interviewPrompt('run the tickets in parallel.')).toContain('this goal: run the tickets in parallel. You coordinate');
    expect(interviewPrompt('ship it!')).toContain('this goal: ship it! You coordinate');
    expect(interviewPrompt('ship it')).toContain('this goal: ship it. You coordinate');
    for (const p of [interviewPrompt('a.'), confirmText('docs/cos/g'), buildPrompt(shaped(), 'S1')]) expect(p).not.toMatch(/[^.]\.\.(?!\.)/);
  });

  // E2E run 3: an answered ack's card stayed (the lead's line didn't repeat the id), and a denied
  // tool (the merger's `git merge`) had no ack and no id, so no card showed.
  it('has the lead repeat the id in the line that answers an ack, and report a denied tool as a blocked ack', () => {
    const t = buildPrompt(shaped(), 'S1');
    expect(t).toContain('The line that answers it repeats the same "id", with no "ack".');
    expect(t).toContain('for a tool denied to you or a subagent (a "blocked" line naming the denied action), write the report line with "ack": true and an "id"');
    expect(t).toContain('"ack <id>", "<id>: …" or "no <id>: …"');
    expect(section('merger')).toContain('When a tool is denied');
    // E2E run 4: auto mode refused merges and the worktree guard compound commands; the lead retried.
    expect(t).toContain('Never re-run a refused command, or a way round it, without my answer.');
    for (const r of ['merger', 'implementer']) {
      expect(section(r)).toContain('no heredocs, no `&&` chains');
      expect(section(r).toLowerCase()).toContain("never run a refused command again, or a way round it, without the user's answer.");
    }
    expect(section('team_lead')).toContain('never re-run a refused command without it');
    expect(t.length).toBeLessThanOrEqual(4000);
  });

  // E2E run 3: Smart was unreachable for small runs (a flat tree has no team lead).
  it("gives a Smart lead of a flat tree its routing brief and its tier agents' names, exactly as render names them", () => {
    const s = shaped();
    const smart: TeamSpec = { ...s, lead: { ...s.lead, models: 'smart', allowed: ['haiku', 'sonnet'] } };
    const t = buildPrompt(smart, 'S1');
    expect(t).toContain('Models are Smart: choose each implementer');
    expect(t).toContain('using only haiku and sonnet');
    expect(t).toContain('start the tier agent by name: kaava-chief-of-staff-haiku-low (haiku, low), kaava-chief-of-staff-sonnet-medium (sonnet, medium)');
    expect(t).not.toMatch(/CLAUDE_CODE_EFFORT_LEVEL|availableModels|deniedModels/);
    expect(t.length).toBeLessThanOrEqual(4000);
    // E2E run 4: only the allowed tiers are named (an ambiguous ticket on the highest allowed).
    expect(t).not.toContain('opus');
    expect(t).toContain('public-interface ticket sonnet, high');
    const withOpus = buildPrompt({ ...s, lead: { ...s.lead, models: 'smart' } }, 'S1');
    expect(withOpus).toContain('public-interface ticket opus, medium to high');
    const upOnly = buildPrompt({ ...s, lead: { ...s.lead, models: 'smart', allowed: ['sonnet', 'opus'] } }, 'S1');
    expect(upOnly).toContain('reading and look-ups sonnet, low');
    expect(upOnly).not.toContain('haiku');
    // The tiers are no implementer of a ticket in the prompt's list, and Fixed has no brief.
    expect(t).not.toMatch(/your implementers[^;]*haiku-low/);
    expect(buildPrompt(s, 'S1')).not.toContain('Models are Smart');
    // The Rust test's flat tree (agent_files.rs `a_smart_main_lead_in_a_flat_tree…`): the same names.
    const rust: TeamSpec = { name: 'x', lead: { label: 'Chief of Staff', subagents: ['Architect', 'Scout 1', 'Merger', 'Reviewer standards', 'Reviewer spec', 'impl 1'], tab: true, models: 'smart', allowed: ['haiku', 'sonnet'] }, teams: [], limits: { total: 8, parallel: 2 }, cos: { folder: 'docs/cos/g' } };
    expect(agentNames(rust).filter((a) => a.tier).map((a) => a.name)).toEqual(['kaava-chief-of-staff-haiku-low', 'kaava-chief-of-staff-sonnet-medium']);
  });

  it('keeps the "look nothing up outside this project" line in every prompt', () => {
    for (const p of [interviewPrompt('x'), confirmText('docs/cos/g'), buildPrompt(shaped(), 'S1')]) expect(p).toContain(LOOK_NOWHERE);
  });
});

// ---- Mockups as the source of truth for the look (docs/plans/2026-11-29-change-requests-and-mockups.md, §4; CM-B2) ----

describe('the mockups in the briefs (§4)', () => {
  const ATT = [{ path: 'C:\\Kaava\\data\\inbox\\p-3f2a\\20261129-140200-a1b2c3d4.png', screen: 'settings', sha256: 'a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f90' }];

  it('the interview gains the Mockups paragraph and LOOK_NOWHERE its variant only when files are attached', () => {
    const t = interviewPrompt('add a settings page', [], 'docs/cos', ATT);
    expect(t).toContain(LOOK_NOWHERE_ATTACHED);
    expect(t).not.toContain(LOOK_NOWHERE);
    expect(t).toContain(mockupsParagraph(ATT, 'docs/cos'));
    expect(t).toContain("Don't redesign them, don't \"improve\" them, and don't ask Claude to make new ones.");
    expect(t).toContain('20261129-140200-a1b2c3d4.png (settings, sha256 a1b2c3d4e5f6…)');
    expect(t).toContain('at Confirm, copy them into docs/cos/mockups/ as `YYYY-MM-DD-<screen>.<ext>` and write docs/cos/mockups/index.md with a ```kaava-mockups block');
    expect(t).toContain('save a shot of each screen it touched into docs/cos/shots/ as `<screen>.<ticket>.<YYYYMMDD-HHMM>.png`');
    expect(interviewPrompt('add a settings page')).not.toContain('Mockups.');
  });

  it('the Confirm copies them, points the spec and the tickets at the screens, and asks for the feasibility first', () => {
    const c = confirmText('docs/cos/settings-page', [], 'plan', true, ATT);
    expect(c).toContain('The mockups (in C:\\Kaava\\data\\inbox\\p-3f2a\\: 20261129-140200-a1b2c3d4.png (settings, sha256 a1b2c3d4e5f6…)): copy them into docs/cos/mockups/');
    expect(c).toContain('The spec gets a ## Mockups section from index.md');
    expect(c).toContain('one `feasibility` line');
    expect(confirmText('docs/cos/settings-page')).not.toContain('mockups');
  });

  it('the build prompt says the mockup decides the look for a goal staged with mockups only, within its budget', () => {
    const t = team('plan');
    expect(buildPrompt(t, 'S1')).not.toContain('Mockups.');
    withMockups.add(t.cos!.folder);
    try {
      const b = buildPrompt(t, 'S1');
      expect(b).toContain(MOCKUPS_RULE('docs/cos'));
      expect(b).toContain('the Standards reviewer the usability scores');
      expect(b.length).toBeLessThanOrEqual(4700);
    } finally {
      withMockups.clear();
    }
  });

  it('every role line of §4.3 and the decided scores are in the role bodies, each still within 2 000 characters', () => {
    expect(section('architect')).toContain("never describe a look the mockups don't show; a contradiction between a mockup and the interview is a question for the lead, not your choice.");
    expect(section('architect')).toContain('judge its feasibility for the lead: effort, platform, states, assets and design_system, each 1-5 with a one-line reason, and the gaps.');
    expect(section('team_lead')).toContain('Pass each implementer its ticket\'s mockups by path. When it can\'t match one, write a `look_question` line with an "id" and "ack": true, and stop that ticket only.');
    expect(section('team_lead')).toContain('report `change_notified`');
    expect(section('implementer')).toContain("Your ticket's mockups decide the look. Match them; don't redesign.");
    expect(section('implementer')).toContain('never into mockups/. Before reporting, save a shot of each screen you touched');
    expect(section('reviewer_spec')).toContain('a "verdict" (matches, close, differs or no_shot) and at most 12 "notes"');
    expect(section('reviewer_spec')).toContain('Notes are what differs, not opinions on the design.');
    expect(section('reviewer_spec')).toContain('"axis": "look"');
    expect(section('reviewer_spec')).toContain('layout, colour, type, spacing and components');
    expect(section('reviewer_standards')).toContain('"axis": "usability"');
    expect(section('reviewer_standards')).toContain('labels, affordances, keyboard, contrast, states and feedback, each 1-5 with a one-line reason');
    for (const k of ['architect', 'team_lead', 'implementer', 'reviewer_spec', 'reviewer_standards']) expect(section(k).length, k).toBeLessThanOrEqual(2000);
    expect(section('scout')).not.toContain('mockup');
  });
});
