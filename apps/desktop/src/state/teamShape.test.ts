// The team shaped from the graph (docs/plans/2026-11-28-chief-of-staff-teams.md, §2.3b; CS-B2): over
// the contract's v2 plan (crates/kaava-ipc/fixtures/cos_msgs.json `plan_v2`, which holds a cycle, a
// dangling `after`, a repeated id, an L ticket and an unknown state) and over synthetic graphs.
import { describe, expect, it } from 'vitest';
import fixtures from '../../../../crates/kaava-ipc/fixtures/cos_msgs.json';
import type { TeamSpec } from '../runs';
import { checkTeam } from './runs';
import { cosWarnings, hasRoles, moveNode, remove, roleOf, setArchitect, setPick } from './teams';
import { depths, looksSmall, shapeFromGraph, withRoleNote, type ShapeInput } from './teamShape';

const planV2 = (fixtures.server.find((e) => e.name === 'plan_v2')!.json as { plan: Record<string, unknown> }).plan;
const base: Omit<ShapeInput, 'plan'> = { slug: 'offline-reading', root: 'docs/cos', live: 1, cap: 8, leeway: 'ask' };
const roles = (spec: TeamSpec): string[] => [spec.lead, ...spec.teams].flatMap((n) => n.subagents.map((_, i) => roleOf(n, i) ?? '-'));

/** A synthetic plan: `areas` maps an area to its tickets' `after`s (by index in that area, or an id). */
function planOf(tasks: Array<{ id: string; area?: string; after?: string[]; state?: string; size?: string }>): Record<string, unknown> {
  return { schema: 'kaava.build-plan/2', phases: [{ id: 'S1', name: 'Spec', spec: 'docs/cos/g/spec.md' }], tasks: tasks.map((t) => ({ phase: 'S1', name: t.id, state: 'not_started', ...t })) };
}

describe('shapeFromGraph', () => {
  it("shapes the contract's v2 plan flat: its open tickets, the widest ready frontier, the cycle and the L flagged", () => {
    const s = shapeFromGraph({ ...base, plan: planV2 })!;
    expect(s.phase).toBe('S1');
    // T01 done; the supervisor dropped the repeated T03 and the unknown T07: 5 open, none invented.
    expect(s.tickets).toBe(5);
    expect(s.widest).toBe(2); // T02 and T03 (their blocker is done); T04 waits on T02
    expect(s.cycles).toEqual(['T05', 'T06']);
    expect(s.large).toEqual(['T04']);
    const spec = s.spec;
    expect(spec.teams).toEqual([]); // 5 open tickets: flat
    expect(spec.lead).toMatchObject({ label: 'Chief of Staff', model: 'opus', effort: 'high', subagent_model: 'opus', subagent_effort: 'medium', tab: true });
    expect(spec.lead.subagents.length).toBeLessThanOrEqual(8);
    expect(roles(spec)).toEqual(['architect', 'scout', 'scout', 'merger', 'reviewer_standards', 'reviewer_spec', 'implementer', 'implementer']);
    // The cycle's area (T05, T06: never ready) gets no implementer.
    expect(spec.lead.subagents.slice(6)).toEqual(['desktop impl 1', 'supervisor impl 1']);
    // The Opus ladder; scouts on Sonnet low (the user's cheaper scouts); the architect the user's pick.
    expect(spec.lead.picks![1]).toEqual({ model: 'sonnet', effort: 'low', role: 'scout' });
    expect(spec.lead.picks![3]).toEqual({ model: 'opus', effort: 'low', role: 'merger' });
    expect(spec.lead.picks![4]).toEqual({ model: 'opus', effort: 'medium', role: 'reviewer_standards' });
    expect(spec.architect).toEqual({ model: 'opus', effort: 'high' });
    // Caps: 5 tickets + 2 scouts + architect + merger + 2 reviewers; parallel = the widest frontier.
    expect(spec.limits).toEqual({ total: 11, parallel: 2 });
    expect(spec).toMatchObject({ agent_files: true, leeway: 'ask', cos: { folder: 'docs/cos/offline-reading', integration: 'cos/offline-reading' } });
    expect(cosWarnings(spec)).toEqual([]);
  });

  it('gives an area of 3 or more tickets its own team lead, and its implementers one per ready ticket, capped', () => {
    const tasks = [
      ...['a', 'b', 'c', 'd', 'e'].map((x) => ({ id: `S${x}`, area: 'supervisor' })),
      { id: 'D1', area: 'desktop' },
      { id: 'D2', area: 'desktop', after: ['D1'] },
      { id: 'D3', area: 'desktop', after: ['D2'] },
      { id: 'X1', area: 'docs' },
    ];
    const s = shapeFromGraph({ ...base, plan: planOf(tasks), live: 0, cap: 6 })!;
    expect(s.tickets).toBe(9);
    expect(s.widest).toBe(7); // 5 supervisor + D1 + X1 at depth 0
    expect(s.spec.limits.parallel).toBe(6); // this PC runs 6 comfortably
    expect(s.spec.teams.map((t) => t.label)).toEqual(['Supervisor lead', 'Desktop lead']);
    const [sup, desk] = s.spec.teams;
    expect(sup).toMatchObject({ role: 'team_lead', model: 'opus', effort: 'high', subagent_model: 'opus', subagent_effort: 'medium' });
    expect(sup.tab).toBeUndefined(); // a subagent of the lead by default
    // Supervisor: 5 ready, its share of 6 is ceil(6 * 5 / 9) = 4. Desktop: a chain, 1 at a time.
    expect(sup.subagents).toEqual(['supervisor impl 1', 'supervisor impl 2', 'supervisor impl 3', 'supervisor impl 4']);
    expect(desk.subagents).toEqual(['desktop impl 1']);
    expect([...sup.picks!, ...desk.picks!].every((p) => p.role === 'implementer')).toBe(true);
    // The docs ticket is the lead's own; two scouts fit beside it.
    expect(s.spec.lead.subagents).toEqual(['Architect', 'Scout 1', 'Scout 2', 'Merger', 'Reviewer standards', 'Reviewer spec', 'docs impl 1']);
    expect(s.spec.limits.total).toBe(9 + 2 + 1 + 1 + 2 + 2);
    expect(hasRoles(s.spec)).toBe(true);
  });

  it('keeps 6 team leads at most, 8 subagents a node, and 99 agents in all', () => {
    const tasks = Array.from({ length: 8 }, (_, a) => Array.from({ length: 12 }, (_, k) => ({ id: `A${a}T${k}`, area: `area${a}` }))).flat();
    const s = shapeFromGraph({ ...base, plan: planOf(tasks), live: 0, cap: 64 })!;
    expect(s.spec.teams.length).toBe(6);
    expect([s.spec.lead, ...s.spec.teams].every((n) => n.subagents.length <= 8 && n.subagents.every((l) => l.length <= 40))).toBe(true);
    expect(s.spec.limits.total).toBe(99);
    expect(s.spec.limits.parallel).toBeLessThanOrEqual(s.spec.limits.total);
  });

  it('shapes nothing from no plan, a plan with no open ticket, or no architect when the user leaves it out', () => {
    expect(shapeFromGraph({ ...base, plan: undefined })).toBeNull();
    expect(shapeFromGraph({ ...base, plan: planOf([{ id: 'T1', state: 'done' }]) })).toBeNull();
    const s = shapeFromGraph({ ...base, plan: planOf([{ id: 'T1' }, { id: 'T2', after: ['T1'] }]), architect: null })!;
    expect(s.spec.architect).toBeUndefined();
    expect(roles(s.spec)).not.toContain('architect');
    const f = shapeFromGraph({ ...base, plan: planOf([{ id: 'T1' }]), architect: { model: 'fable' }, leeway: 'plan', heartbeat: 15, integration: 'worktree-kaava-cos-g' })!;
    expect(f.spec).toMatchObject({ architect: { model: 'fable' }, leeway: 'plan', cos: { folder: 'docs/cos/offline-reading', integration: 'worktree-kaava-cos-g', heartbeat_min: 15 } });
  });

  it('never makes a cycle ready, however it is entered', () => {
    const { depth, cycles } = depths([
      { id: 'A', area: 'x', after: ['B'] },
      { id: 'B', area: 'x', after: ['C'] },
      { id: 'C', area: 'x', after: ['A'] },
      { id: 'D', area: 'x', after: ['C'] },
      { id: 'E', area: 'x', after: [] },
    ]);
    expect(cycles.sort()).toEqual(['A', 'B', 'C', 'D']);
    expect([...depth]).toEqual([['E', 0]]);
  });
});

describe('the protection check and the brief tweaks', () => {
  const shaped = (): TeamSpec => shapeFromGraph({ ...base, plan: planV2 })!.spec;
  it('flags roles without their agent files, and a team without exactly one merger', () => {
    expect(cosWarnings({ ...shaped(), agent_files: false })).toEqual([{ kind: 'cos_files' }]);
    const two = shaped();
    two.lead.picks![0] = { role: 'merger' };
    expect(cosWarnings(two)).toEqual([{ kind: 'mergers', n: 2 }]);
    const plain: TeamSpec = { name: 'T', lead: { label: 'Lead', subagents: ['A'], tab: true }, teams: [], limits: { total: 2, parallel: 1 } };
    expect(cosWarnings(plain)).toEqual([]);
  });

  it("adds an accepted tweak to every agent of the role, as its body's addendum", () => {
    const t = withRoleNote(shaped(), 'implementer', "Run the crate's tests, not the workspace's.");
    const notes = t.lead.picks!.map((p) => p.notes);
    expect(notes.filter(Boolean)).toHaveLength(2);
    expect(t.lead.picks!.filter((p) => p.role === 'implementer').every((p) => p.notes === "Run the crate's tests, not the workspace's.")).toBe(true);
    expect(withRoleNote(t, 'implementer', 'Keep commits small.').lead.picks![6].notes).toBe("Run the crate's tests, not the workspace's.\nKeep commits small.");
    expect(withRoleNote(t, 'scout', '  ')).toBe(t);
  });

  it("keeps each subagent's role and tweak through the tree's edits, and reads a team with roles back whole", () => {
    let t = setPick(shaped(), { t: -1, s: 6 }, { model: 'sonnet' });
    expect(t.lead.picks![6]).toEqual({ model: 'sonnet', role: 'implementer' });
    t = moveNode(t, { t: -1, s: 6 }, -1)!;
    expect(roleOf(t.lead, 5)).toBe('implementer');
    expect(roleOf(t.lead, 6)).toBe('reviewer_spec');
    t = remove(t, { t: -1, s: 0 });
    expect(roles(t).filter((r) => r === 'architect')).toEqual([]);
    expect(checkTeam(JSON.parse(JSON.stringify(shaped())))).not.toBeNull();
    expect(checkTeam({ ...shaped(), leeway: 'yolo' }), 'a level decides a brief: strict').toBeNull();
    expect(checkTeam({ ...shaped(), architect: { model: 'haiku' } })).toBeNull();
    expect(checkTeam({ ...shaped(), lead: { ...shaped().lead, picks: [{ role: 'boss' }] } })).toBeNull();
    expect(setArchitect(shaped(), 'opus:medium').architect, 'nothing below Opus at high').toEqual({ model: 'opus', effort: 'high' });
    expect(setArchitect(shaped(), 'opus:max').architect).toEqual({ model: 'opus', effort: 'max' });
  });
});

// The user's ask (2026-11-28, run 3's item 11): a small goal gets a quiet /goal hint.
describe('looksSmall', () => {
  const plan = (areas: string[]) => ({ phases: [{ id: 'S1', name: 'x', spec: 'docs/cos/g/spec.md' }], tasks: areas.map((area, i) => ({ id: `T0${i + 1}`, phase: 'S1', name: 'n', state: 'not_started', after: [], area, size: 'S' })) });
  const at = (areas: string[]) => looksSmall(shapeFromGraph({ plan: plan(areas), slug: 'g', root: 'docs/cos', live: 1, cap: 8, leeway: 'plan' }));
  it('is 2 open tickets or fewer, all in one area: the boundary', () => {
    expect(at(['ui', 'ui'])).toBe(true);
    expect(at(['ui'])).toBe(true);
    expect(at(['ui', 'ui', 'ui'])).toBe(false);
    expect(at(['ui', 'api'])).toBe(false);
    expect(looksSmall(null)).toBe(false);
  });
});
