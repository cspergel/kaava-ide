// The team, shaped from the task graph (docs/plans/2026-11-28-chief-of-staff-teams.md, §2.3b): pure,
// in a chunk of its own (`teamShape`, shared by the Chief of Staff sheet and Team Builder). It reads
// the plan as the supervisor sent it (schema v2's `area`, `size`, `after`, `state`; a v1 plan has
// one area) and proposes a Team Builder tree the user then edits: nothing is written or sent here.
//
// - **Team leads:** one per area with 3 or more open tickets, at most 6 (the larger first). With one
//   area, or 6 open tickets or fewer, the tree is flat: the lead starts the implementers itself.
// - **Implementer slots:** per area, its widest ready frontier (tickets at one depth of the graph,
//   over the open tickets; a cycle's tickets are never ready), capped by the area's share of the
//   parallel limit and by 8 a node. Flat, the lead's other roles take their places first (a scout
//   fewer if that leaves fewer than 3).
// - **Models (the Opus ladder):** the lead and team leads Opus high, implementers Opus medium, the
//   merger Opus low, reviewers Opus medium, scouts Sonnet low (the user's cheaper scouts), the
//   architect the user's pick (Opus at high by default).
// - **Caps:** total = tickets + scouts + architect + merger + 2 reviewers + team leads; parallel =
//   the widest frontier, at most what this PC runs comfortably beside the live tabs.
import type { ArchitectPick, CosRole, Leeway, SubagentPick, TeamNode, TeamSpec } from '../runs';

const MAX_LEADS = 6;
const MAX_SUBS = 8;
const MAX_LABEL = 40;
const MAX_AGENTS = 99;

const isObj = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const str = (v: unknown): string | undefined => (typeof v === 'string' ? v : undefined);

/** One open ticket, as the shaper reads it. */
interface Ticket {
  id: string;
  area: string;
  after: string[];
  size?: string;
}

export interface ShapeInput {
  /** The plan as sent (`plan.plan`), unchecked: read field by field, never invented. */
  plan: Record<string, unknown> | undefined;
  /** The goal's slug (the team's name, and its folder when the plan names none). */
  slug: string;
  /** The Chief of Staff's folder (`docs/cos`). */
  root: string;
  /** The integration branch (the lead's worktree branch), when known. */
  integration?: string;
  /** Live Claude tabs, and what this PC runs comfortably (Team Builder's facts). */
  live: number;
  cap: number;
  leeway: Leeway;
  architect?: ArchitectPick | null;
  heartbeat?: number;
}

export interface Shape {
  spec: TeamSpec;
  /** The plan phase shaped. */
  phase: string;
  tickets: number;
  widest: number;
  /** L-sized tickets (to split first), and tickets in a cycle (never ready): flagged, never fixed. */
  large: string[];
  cycles: string[];
  /** The areas its open tickets are in. */
  areas: number;
}

/**
 * A goal that looks small (the user's ask, 2026-11-28, E2E run 3's item 11): 2 open tickets or
 * fewer, all in one area. Then a single tab with `/goal` may be cheaper than a team: a hint only.
 */
export const looksSmall = (s: Pick<Shape, 'tickets' | 'areas'> | null): boolean => !!s && s.tickets > 0 && s.tickets <= 2 && s.areas === 1;

/** The phase a Chief of Staff run shapes: the newest with a `spec`, else the newest with open tickets. */
function phaseOf(plan: Record<string, unknown>, tasks: Record<string, unknown>[]): string | undefined {
  const phases = Array.isArray(plan.phases) ? plan.phases.filter(isObj) : [];
  const spec = [...phases].reverse().find((p) => str(p.spec) && str(p.id));
  if (spec) return str(spec.id);
  return [...tasks].reverse().find((t) => str(t.state) !== 'done' && str(t.phase))?.phase as string | undefined;
}

/** Each open ticket's depth over the open graph (0: ready now); a cycle's tickets get none. */
export function depths(open: readonly Ticket[]): { depth: Map<string, number>; cycles: string[] } {
  const by = new Map(open.map((t) => [t.id, t]));
  const depth = new Map<string, number>();
  const cyc = new Set<string>();
  const walking = new Set<string>();
  const visit = (id: string): number | null => {
    if (depth.has(id)) return depth.get(id)!;
    if (cyc.has(id)) return null;
    if (walking.has(id)) {
      cyc.add(id);
      return null;
    }
    walking.add(id);
    let d = 0;
    for (const a of by.get(id)!.after) {
      if (!by.has(a)) continue; // done, or not a ticket of this phase (the reader names it)
      const x = visit(a);
      if (x === null) {
        cyc.add(id);
        walking.delete(id);
        return null;
      }
      d = Math.max(d, x + 1);
    }
    walking.delete(id);
    depth.set(id, d);
    return d;
  };
  for (const t of open) visit(t.id);
  return { depth, cycles: open.filter((t) => cyc.has(t.id)).map((t) => t.id) };
}

/** The widest set of tickets at one depth. */
const widestOf = (ids: readonly string[], depth: ReadonlyMap<string, number>): number => {
  const at = new Map<number, number>();
  for (const id of ids) {
    const d = depth.get(id);
    if (d !== undefined) at.set(d, (at.get(d) ?? 0) + 1);
  }
  return Math.max(0, ...at.values());
};

/**
 * The widest ready frontier of a phase's tickets: the most open (not `done`) tickets at one depth
 * of the open graph, a repeated id once, a cycle's never. **The one number** the sheet, Team
 * Builder's Shape and the Build Map's Graph line all show (E2E run 2: the Graph said 1, the sheet 2).
 */
export function widestOpen(tasks: readonly { id: string; after?: readonly string[]; state?: string }[]): number {
  const seen = new Set<string>();
  const open: Ticket[] = [];
  for (const t of tasks) {
    if (seen.has(t.id)) continue;
    seen.add(t.id);
    if (t.state !== 'done') open.push({ id: t.id, area: '', after: [...(t.after ?? [])] });
  }
  return widestOf(open.map((t) => t.id), depths(open).depth);
}

const cut = (s: string): string => s.slice(0, MAX_LABEL).trim();
const cap1 = (s: string): string => s.charAt(0).toUpperCase() + s.slice(1);
const pick = (role: CosRole, model?: string, effort?: SubagentPick['effort']): SubagentPick => ({ ...(model ? { model } : {}), ...(effort ? { effort } : {}), role });

/** The proposed team (see the module notes); null when the plan has no open ticket to shape. */
export function shapeFromGraph(i: ShapeInput): Shape | null {
  const plan = i.plan;
  if (!plan || !Array.isArray(plan.tasks)) return null;
  const tasks = plan.tasks.filter(isObj);
  const phase = phaseOf(plan, tasks);
  if (!phase) return null;
  const seen = new Set<string>();
  const open: Ticket[] = [];
  for (const t of tasks) {
    const id = str(t.id);
    if (!id || seen.has(id) || t.phase !== phase) continue;
    seen.add(id);
    if (t.state === 'done') continue;
    open.push({ id, area: str(t.area)?.trim() || 'main', after: Array.isArray(t.after) ? t.after.filter((a): a is string => typeof a === 'string') : [], size: str(t.size) });
  }
  if (open.length === 0) return null;
  const { depth, cycles } = depths(open);
  const areas = new Map<string, string[]>();
  for (const t of open) areas.set(t.area, [...(areas.get(t.area) ?? []), t.id]);
  const widest = widestOf(open.map((t) => t.id), depth);
  const parallel = Math.max(1, Math.min(widest || 1, i.cap - i.live));
  const flat = areas.size <= 1 || open.length <= 6;
  const ranked = [...areas].sort((a, b) => b[1].length - a[1].length);
  const led = flat ? [] : ranked.filter(([, ids]) => ids.length >= 3).slice(0, MAX_LEADS);
  // An area whose tickets are all in a cycle has none ready, ever: no slot until the cycle is fixed.
  const slots = (ids: readonly string[]): number => {
    const w = widestOf(ids, depth);
    return w === 0 ? 0 : Math.max(1, Math.min(w, Math.ceil((parallel * ids.length) / open.length), MAX_SUBS));
  };
  const withArchitect = i.architect !== null;
  const own: string[] = [];
  const ownPicks: SubagentPick[] = [];
  const add = (label: string, p: SubagentPick): void => {
    own.push(cut(label));
    ownPicks.push(p);
  };
  if (withArchitect) add('Architect', pick('architect'));
  // The lead's own implementers: the areas without a team lead (all of them, flat).
  const mine = ranked.filter(([a]) => !led.some(([l]) => l === a));
  const want = mine.reduce((n, [, ids]) => n + slots(ids), 0);
  const fixed = (withArchitect ? 1 : 0) + 1 + 2;
  const scouts = MAX_SUBS - fixed - 2 >= Math.min(want, 3) ? 2 : 1;
  for (let k = 1; k <= scouts; k++) add(`Scout ${k}`, pick('scout', 'sonnet', 'low'));
  add('Merger', pick('merger', 'opus', 'low'));
  add('Reviewer standards', pick('reviewer_standards', 'opus', 'medium'));
  add('Reviewer spec', pick('reviewer_spec', 'opus', 'medium'));
  let room = MAX_SUBS - own.length;
  for (const [area, ids] of mine) {
    const n = Math.min(slots(ids), room);
    for (let k = 1; k <= n; k++) add(mine.length > 1 || !flat ? `${area} impl ${k}` : `impl ${k}`, pick('implementer'));
    room -= n;
  }
  const lead: TeamNode = { label: 'Chief of Staff', model: 'opus', effort: 'high', subagent_model: 'opus', subagent_effort: 'medium', subagents: own, picks: ownPicks, tab: true };
  const teams: TeamNode[] = led.map(([area, ids]) => {
    const n = slots(ids);
    const subs = Array.from({ length: n }, (_, k) => cut(`${area} impl ${k + 1}`));
    return { label: cut(`${cap1(area)} lead`), model: 'opus', effort: 'high', subagent_model: 'opus', subagent_effort: 'medium', subagents: subs, picks: subs.map(() => pick('implementer')), role: 'team_lead' };
  });
  const total = Math.min(MAX_AGENTS, open.length + scouts + (withArchitect ? 1 : 0) + 1 + 2 + teams.length);
  const folder = str(isObj(plan.cos) ? plan.cos.folder : undefined) ?? `${i.root}/${i.slug || 'goal'}`;
  const integration = i.integration ?? str(isObj(plan.cos) ? plan.cos.integration : undefined);
  const spec: TeamSpec = {
    name: `Chief of Staff · ${i.slug || 'goal'}`.slice(0, 80),
    lead,
    teams,
    limits: { total, parallel: Math.min(total, parallel) },
    agent_files: true,
    leeway: i.leeway,
    ...(withArchitect ? { architect: i.architect ?? { model: 'opus', effort: 'high' } } : {}),
    cos: { folder, ...(integration ? { integration } : {}), ...(i.heartbeat && i.heartbeat !== 10 ? { heartbeat_min: i.heartbeat } : {}) },
  };
  return { spec, phase, tickets: open.length, widest, areas: areas.size, large: open.filter((t) => t.size === 'L').map((t) => t.id), cycles };
}

// ---- Brief tweaks (the offer cards' Accept, lane CS-C) ----

/**
 * A brief tweak accepted (an offer's Accept, §2.7): `text` added to every node and subagent of role
 * `role`, as its role body's addendum. Nothing is written: the agent-files preview shows it, and
 * its Approve writes it, with Undo.
 */
export function withRoleNote(spec: TeamSpec, role: CosRole, text: string): TeamSpec {
  const t = text.trim();
  if (!t) return spec;
  const add = (n?: string): string => (n ? `${n}\n${t}` : t).slice(0, 600);
  const node = (n: TeamNode): TeamNode => ({
    ...n,
    ...(n.role === role ? { notes: add(n.notes) } : {}),
    ...(n.picks ? { picks: n.picks.map((p) => (p.role === role ? { ...p, notes: add(p.notes) } : p)) } : {}),
  });
  return { ...spec, lead: node(spec.lead), teams: spec.teams.map(node) };
}
