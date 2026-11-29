// A brief tweak's Accept (docs/plans/2026-11-28-chief-of-staff-teams.md, §2.7; Part S's ledger
// offers): the note added to the saved team's role and Team Builder's own save. Loaded on the click
// by ui/Offers.tsx, with the agent-files preview, so the Build Map's cards stay small.
import type { PlaybookInfo, TeamSpec } from '../runs';
import { savePreset } from '../state/runs';
import { agentName } from '../state/spend';

type Node = TeamSpec['lead'];
const join = (a: string | undefined, b: string): string => (a ? `${a}\n${b}` : b);

/**
 * The team with `text` added to the notes of every node and subagent pick of `role` (null: none has
 * it); with `lead` (a routing ledger's offer, Part S), only that team lead's own notes.
 */
export function withNote(spec: TeamSpec, role: string, text: string, lead?: string): TeamSpec | null {
  let hit = false;
  const add = (n: Node): Node => {
    if (lead) return agentName(n.label) === lead && n.role === role ? ((hit = true), { ...n, notes: join(n.notes, text) }) : n;
    const picks = n.picks?.map((p) => (p.role === role ? ((hit = true), { ...p, notes: join(p.notes, text) }) : p));
    const own = n.role === role;
    hit ||= own;
    return { ...n, ...(own ? { notes: join(n.notes, text) } : {}), ...(picks ? { picks } : {}) };
  };
  const out = { ...spec, agent_files: true, lead: add(spec.lead), teams: spec.teams.map(add) };
  return hit ? out : null;
}

/** The saved team `info` again with tree `spec` (its steps as saved): Team Builder's save, by its id. */
export function saveTeam(info: PlaybookInfo, spec: TeamSpec): void {
  savePreset(info.id, JSON.stringify({ schema: 'kaava.playbook/1', name: info.name, ...(info.project ? { project: info.project } : {}), team: spec, steps: info.steps }, null, 2));
}
