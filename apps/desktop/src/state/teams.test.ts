// Team Builder's model ("Decided 2026-11-27 (the user): Team Builder and the Opus team preset"): the
// Opus preset's defaults, the tree's edits (add, rename, remove, reorder and re-parent, by drag and
// by keyboard), the playbook it launches as (the shared fixture the supervisor's parser takes
// whole), the lead's interview prompt, and the read-only protection check at its boundaries.
import { describe, expect, it } from 'vitest';
import preset from '../../../../crates/kaava-ipc/fixtures/team_preset.json';
import type { TeamSpec } from '../runs';
import {
  addSub, addTeam, blocks, brief, check, defaultCap, dropTeam, interview, MAX_TEAM_LEADS, MAX_TEAM_SUBAGENTS, MAX_TEAM_TABS, moveNode, newTabs, opusPreset, pinned, remove, rename, reparent, setLimits,
  setNode, stepOf, toPlaybook, warningWords,
} from './teams';

/** A team: the preset's lead with subagents A and B, a Backend lead (own tab, C), a Planning lead (D). */
function team(): TeamSpec {
  let s = opusPreset();
  s = addSub(addSub(s, -1, 'A'), -1, 'B');
  s = addTeam(addTeam(s, 'Backend lead'), 'Planning lead');
  s = setNode(addSub(s, 0, 'C'), 0, { tab: true });
  return addSub(s, 1, 'D');
}

describe('the Opus preset', () => {
  it('starts the lead on Opus at high and its subagents on Opus at medium; the lead effort is then a hint', () => {
    const p = opusPreset();
    expect(p.lead).toMatchObject({ model: 'opus', effort: 'high', subagent_model: 'opus', subagent_effort: 'medium', tab: true });
    expect(p.teams).toEqual([]);
    expect(p.limits).toEqual({ total: 6, parallel: 3 });
    // high over medium: CLAUDE_CODE_EFFORT_LEVEL would put the subagents at high too (the docs' order).
    expect(pinned(p.lead)).toBe(false);
    expect(pinned({ ...p.lead, subagent_effort: 'high' })).toBe(true);
    expect(pinned({ ...p.lead, subagent_effort: undefined })).toBe(true);
  });

  it('launches as exactly the playbook in the shared fixture (the supervisor parses it whole)', () => {
    expect(toPlaybook(opusPreset(), undefined)).toEqual(preset);
    const withProject = toPlaybook(opusPreset(), 'C:\\Work\\App');
    expect(withProject.project).toBe('C:\\Work\\App');
  });
});

describe('the tree', () => {
  it('adds team leads on the lead\'s subagents\' model and effort, as subagents of the lead, up to the cap', () => {
    let s = opusPreset();
    s = addTeam(s, 'Backend lead');
    expect(s.teams[0]).toEqual({ label: 'Backend lead', model: 'opus', effort: 'medium', subagent_model: 'opus', subagent_effort: 'medium', subagents: [] });
    for (let i = 1; i < MAX_TEAM_LEADS; i++) s = addTeam(s);
    expect(s.teams).toHaveLength(MAX_TEAM_LEADS);
    expect(addTeam(s)).toBe(s);
    let n = s;
    for (let i = 0; i < MAX_TEAM_SUBAGENTS; i++) n = addSub(n, 2);
    expect(n.teams[2].subagents).toHaveLength(MAX_TEAM_SUBAGENTS);
    expect(addSub(n, 2)).toBe(n);
  });

  it('renames as typed (capped), removes a team lead with its subagents or one subagent, never the lead', () => {
    const s = team();
    expect(rename(s, { t: 0 }, 'API lead').teams[0].label).toBe('API lead');
    expect(rename(s, { t: -1, s: 1 }, 'Reviewer').lead.subagents).toEqual(['A', 'Reviewer']);
    expect(rename(s, { t: 1 }, 'x'.repeat(50)).teams[1].label).toHaveLength(40);
    expect(remove(s, { t: 0 }).teams.map((t) => t.label)).toEqual(['Planning lead']);
    expect(remove(s, { t: -1, s: 0 }).lead.subagents).toEqual(['B']);
    expect(remove(s, { t: -1 })).toBe(s);
  });

  it('moves by keyboard: team leads among themselves, a subagent among its siblings and past an end to the next node', () => {
    const s = team();
    expect(moveNode(s, { t: 1 }, -1)!.teams.map((t) => t.label)).toEqual(['Planning lead', 'Backend lead']);
    expect(moveNode(s, { t: 0 }, -1), 'the first team lead goes no higher').toBeNull();
    expect(moveNode(s, { t: -1 }, 1), 'the lead stays the root').toBeNull();
    expect(moveNode(s, { t: -1, s: 0 }, 1)!.lead.subagents).toEqual(['B', 'A']);
    // Past the last: to the top of the node below (re-parent); past the first: to the end of the node above.
    const down = moveNode(s, { t: -1, s: 1 }, 1)!;
    expect([down.lead.subagents, down.teams[0].subagents]).toEqual([['A'], ['B', 'C']]);
    const up = moveNode(s, { t: 0, s: 0 }, -1)!;
    expect([up.lead.subagents, up.teams[0].subagents]).toEqual([['A', 'B', 'C'], []]);
    expect(moveNode(s, { t: 1, s: 0 }, 1), 'nothing below the last team lead').toBeNull();
  });

  it('moves by drag: a subagent onto any node (last there), a team lead onto another (its place)', () => {
    const s = team();
    const r = reparent(s, { t: 1, s: 0 }, -1)!;
    expect([r.lead.subagents, r.teams[1].subagents]).toEqual([['A', 'B', 'D'], []]);
    expect(reparent(s, { t: 1, s: 0 }, 1), 'onto its own node').toBeNull();
    expect(reparent(s, { t: 1 }, 0), 'a team lead is no subagent').toBeNull();
    expect(dropTeam(s, 1, 0).teams.map((t) => t.label)).toEqual(['Planning lead', 'Backend lead']);
    let full = s;
    for (let i = 1; i < MAX_TEAM_SUBAGENTS; i++) full = addSub(full, 0);
    expect(reparent(full, { t: 1, s: 0 }, 0), 'a full node takes no more').toBeNull();
  });

  it("gives at most three team leads a tab; a worktree needs a tab, and loses it with the tab", () => {
    let s = team();
    for (let i = 0; i < 4; i++) s = addTeam(s);
    for (let t = 1; t < 5; t++) s = setNode(s, t, { tab: true });
    expect(s.teams.filter((t) => t.tab)).toHaveLength(MAX_TEAM_TABS);
    s = setNode(s, 0, { worktree: true });
    expect(s.teams[0].worktree).toBe(true);
    expect(setNode(s, 0, { tab: false }).teams[0]).toMatchObject({ tab: false, worktree: false });
    expect(stepOf(s, 0)).toBe('team1');
    expect(stepOf(s, 2)).toBe('team3');
    expect(stepOf(s, 4)).toBeUndefined();
  });

  it('keeps the limits whole: 1 <= parallel <= total <= 99', () => {
    const s = opusPreset();
    expect(setLimits(s, 8, 3).limits).toEqual({ total: 8, parallel: 3 });
    expect(setLimits(s, 2, 5).limits).toEqual({ total: 2, parallel: 2 });
    expect(setLimits(s, 0, 0).limits).toEqual({ total: 1, parallel: 1 });
    expect(setLimits(s, 500, 99).limits).toEqual({ total: 99, parallel: 99 });
  });
});

describe('the launch', () => {
  it('is the lead\'s new tab with the interview prompt, then each team lead with its own tab (isolated when chosen)', () => {
    let s = team();
    s = setNode(s, 0, { worktree: true, effort: 'xhigh', subagent_effort: 'low' });
    const p = toPlaybook(s, 'C:\\Work\\App', 'offline reading') as { team: TeamSpec; steps: Array<Record<string, unknown>> };
    expect(p.team).toEqual(s);
    expect(p.steps.map((x) => [x.id, x.to, x.mode, x.effort, x.model, x.subagent_model, x.subagent_effort, x.when])).toEqual([
      ['lead', 'new', 'ask', 'high', 'opus', 'opus', 'medium', 'now'],
      ['team1', 'new_isolated', 'ask', 'xhigh', 'opus', 'opus', 'low', 'now'],
    ]);
    expect(p.steps[1].text).toBe(brief(s, s.teams[0]));
  });

  it("puts the tree, its labels, models and limits in the lead's instructions, and asks it to ask first and wait", () => {
    const s = setLimits(team(), 8, 3);
    const t = interview(s, 'offline reading');
    for (const want of [
      '- You, the Lead: Opus at high effort. Your subagents: Opus at medium effort: A, B.',
      '- Backend lead, a team lead in its own Claude tab: Opus at medium effort. Its subagents: Opus at medium effort: C.',
      '- Planning lead, a team lead you start as a subagent, with Opus at medium effort. Its subagents: Opus at medium effort: D.',
      'Limits: send out at most 8 agents in all, and run at most 3 at once.',
      '1. Ask me what each team should do, and how many subagents each should use, within those limits.',
      '3. Wait for my go-ahead before you delegate, start a subagent or edit anything.',
      "write each one's task as a message I can send to it",
      'The goal, as I put it: offline reading',
    ]) expect(t).toContain(want);
    expect(interview(opusPreset())).not.toContain('The goal');
    expect(interview(opusPreset())).not.toContain('own tabs take their tasks');
    expect(t).not.toMatch(/\/effort|\/model/);
  });
});

describe('the protection check', () => {
  it('flags the tabs that would share the project\'s working tree, and not once each team lead has its own worktree', () => {
    const s = team();
    expect(check(s, { live: 0, cap: 99 })).toEqual([{ kind: 'shared_tree', labels: ['Lead', 'Backend lead'], teams: [0] }]);
    expect(warningWords(check(s, { live: 0, cap: 99 })[0])).toContain('Lead and Backend lead would work in one copy of the repository at once');
    expect(check(setNode(s, 0, { worktree: true }), { live: 0, cap: 99 })).toEqual([]);
    // Team leads that are the lead's subagents open no tab: no shared tab to flag.
    expect(check(setNode(s, 0, { tab: false }), { live: 0, cap: 99 })).toEqual([]);
  });

  it('warns once the live tabs, the new tabs and the parallel limit pass what the PC runs comfortably, and not at it', () => {
    const s = setNode(setLimits(team(), 8, 3), 0, { worktree: true });
    expect(newTabs(s)).toBe(2);
    // 3 live + 2 new + 3 at once = 8: at the cap, no warning; one more live tab is over it.
    expect(check(s, { live: 3, cap: 8 })).toEqual([]);
    const over = check(s, { live: 4, cap: 8 });
    expect(over).toEqual([{ kind: 'parallel', live: 4, tabs: 2, parallel: 3, cap: 8 }]);
    expect(warningWords(over[0])).toBe('4 live Claude tabs + 2 new + 3 agents at once = 9, above the 8 this PC runs comfortably. Lower the parallel limit, or raise the number if this PC copes.');
    expect(blocks(over), 'a warning, not a stop').toBe(false);
    expect(defaultCap(16)).toBe(8);
    expect(defaultCap(2)).toBe(2);
    expect(defaultCap(64)).toBe(16);
    expect(defaultCap(undefined)).toBe(2);
  });

  it('stops a launch only for what the supervisor would refuse: an empty label, or instructions over 4000 characters', () => {
    const s = setNode(team(), 0, { worktree: true });
    expect(blocks(check(rename(s, { t: 1 }, '  '), { live: 0, cap: 99 }))).toBe(true);
    expect(blocks(check(s, { live: 0, cap: 99 }))).toBe(false);
    // The boundary: a goal that brings the instructions to exactly 4000 characters goes; one more stops.
    const room = 4000 - interview(s, 'g').length + 1;
    expect(interview(s, 'g'.repeat(room))).toHaveLength(4000);
    expect(check(s, { live: 0, cap: 99 }, 'g'.repeat(room)).some((w) => w.kind === 'too_long')).toBe(false);
    expect(check(s, { live: 0, cap: 99 }, 'g'.repeat(room + 1))).toEqual([{ kind: 'too_long', chars: 4001 }]);
  });
});
