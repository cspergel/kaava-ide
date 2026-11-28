// Team Builder's per-agent models ("Decided 2026-11-28 (the user): per-individual-subagent models and
// effort"): each subagent's own pick goes with it when it is moved, re-parented or removed; an empty
// pick is no pick (the saved team stays as before without one); a team with agent files launches with
// `agent_files` on each step (its tabs start without CLAUDE_CODE_EFFORT_LEVEL) and tells the lead how
// to start its subagents.
import { describe, expect, it } from 'vitest';
import type { TeamSpec } from '../runs';
import { addSub, addTeam, interview, moveNode, opusPreset, pickOf, remove, reparent, setNode, setPick, toPlaybook } from './teams';

/** The preset's lead with A, B and C; a Backend lead in its own tab with D. */
function team(): TeamSpec {
  let s = opusPreset();
  s = addSub(addSub(addSub(s, -1, 'A'), -1, 'B'), -1, 'C');
  s = setNode(addSub(addTeam(s, 'Backend lead'), 0, 'D'), 0, { tab: true });
  return s;
}

describe('a subagent of its own model and effort', () => {
  it('is kept by index and goes with its subagent: Alt+↑/↓, a drag to another lead, a removal', () => {
    let s = setPick(team(), { t: -1, s: 1 }, { model: 'haiku', effort: 'low' });
    expect(s.lead.picks).toEqual([{}, { model: 'haiku', effort: 'low' }]);
    expect(pickOf(s.lead, 2)).toEqual({});
    // Alt+↑ on B: B and its pick before A.
    s = moveNode(s, { t: -1, s: 1 }, -1)!;
    expect([s.lead.subagents, s.lead.picks]).toEqual([['B', 'A', 'C'], [{ model: 'haiku', effort: 'low' }]]);
    // Dropped on the Backend lead: the pick leaves with it, the lead keeps none.
    s = reparent(s, { t: -1, s: 0 }, 0, 0)!;
    expect([s.lead.subagents, s.lead.picks, s.teams[0].subagents, s.teams[0].picks]).toEqual([['A', 'C'], undefined, ['B', 'D'], [{ model: 'haiku', effort: 'low' }]]);
    // D's own pick, then B removed: D's moves up to index 0.
    s = setPick(s, { t: 0, s: 1 }, { effort: 'xhigh' });
    s = remove(s, { t: 0, s: 0 });
    expect([s.teams[0].subagents, s.teams[0].picks]).toEqual([['D'], [{ effort: 'xhigh' }]]);
    // Back to the team's: no pick left, and no `picks` at all.
    s = setPick(s, { t: 0, s: 0 }, { effort: undefined });
    expect('picks' in s.teams[0]).toBe(false);
    expect(setPick(s, { t: 0, s: 5 }, { model: 'opus' }), 'no such subagent').toEqual(s);
  });

  it('launches with agent_files on every step and the lead told to start each by its kaava- name; without it, as before', () => {
    let s = setPick(team(), { t: -1, s: 0 }, { model: 'haiku', effort: 'low' });
    const before = toPlaybook(s, 'C:\\Work\\App') as { steps: Array<Record<string, unknown>> };
    expect(before.steps.every((st) => !('agent_files' in st))).toBe(true);
    expect(interview(s)).not.toContain('.claude/agents/kaava');
    s = { ...s, agent_files: true };
    const pb = toPlaybook(s, 'C:\\Work\\App') as { steps: Array<Record<string, unknown>>; team: TeamSpec };
    expect(pb.steps.map((st) => [st.id, st.agent_files])).toEqual([['lead', true], ['team1', true]]);
    expect(pb.team.lead.picks).toEqual([{ model: 'haiku', effort: 'low' }]);
    const words = interview(s);
    expect(words).toContain('A (Haiku at low effort), B, C');
    expect(words).toContain('has its own definition in .claude/agents/kaava/, named kaava-<its label>: start it by that name');
  });
});
