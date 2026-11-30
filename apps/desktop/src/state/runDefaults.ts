// How a build runs (the two doors, the user's ask 2026-11-30: "2 entryways with customization
// after"): the defaults every run starts with (Smart, architect Opus, leeway Goal), their one line
// on the Go screen, the Customize… choices, and the short fill that changes them after the start
// (the Chief of Staff panel's "Change how it runs…"). Pure and small: New project's sheet, the
// walkthrough and the dock each take it without the prompts' chunk.
import type { Leeway } from '../runs';

/** The team: Smart (the default: the leads pick agents, models and effort), Team Builder, or one Claude. */
export type TeamChoice = 'smart' | 'pick' | 'solo';
export type Architect = 'opus' | 'fable';

export interface RunOpts {
  team: TeamChoice;
  architect: Architect;
  leeway: Leeway;
}

/** The defaults, applied with no question: Smart, architect Opus, leeway Goal. */
export const DEFAULTS: RunOpts = { team: 'smart', architect: 'opus', leeway: 'goal' };

/** Customize…'s teams, one line each. */
export const TEAMS: Record<TeamChoice, { label: string; line: string }> = {
  smart: { label: 'Smart', line: 'the leads pick agents, models and effort as they go: the cheapest that does each ticket' },
  pick: { label: 'Pick it myself', line: "Team Builder: leads, roles, models and effort, once the lead has written the tickets" },
  solo: { label: 'Solo', line: 'one Claude, no team: the fewest tokens' },
};

/** Customize…'s leeway, one line each (Goal first: the default). */
export const ASKS: Record<Leeway, { label: string; line: string }> = {
  goal: { label: 'Goal', line: 'autonomous: asks you only about real blockers, one at a time' },
  plan: { label: 'Plan', line: 'stops once for you to review the plan and tickets, then goes on' },
  ask: { label: 'Ask', line: 'asks you before anything beyond its tickets' },
};

export const ARCHITECT: Record<Architect, string> = { opus: 'Opus', fable: 'Fable' };

/** The Go screen's one line: "Smart mode · architect Opus · leeway Goal". */
export const defaultsLine = (o: RunOpts): string =>
  o.team === 'solo' ? `Solo · leeway ${ASKS[o.leeway].label}` : `${o.team === 'smart' ? 'Smart mode' : 'Team Builder'} · architect ${ARCHITECT[o.architect]} · leeway ${ASKS[o.leeway].label}`;

/** What the lead does at each leeway, as a change after the start tells it. */
const LEEWAY_NOW: Record<Leeway, string> = {
  goal: 'Goal: go on autonomously and ask me only about a real blocker, one question at a time',
  plan: 'Plan: stop once for my review of the plan and the tickets you have not started, then go on',
  ask: 'Ask: ask me before anything beyond your tickets',
};

/**
 * "Change how it runs…" (the Chief of Staff panel, after the start): the short fill for the lead's
 * composer. It takes effect at the lead's next turn; Kaava's leeway setting changes with it
 * (`set_cos_folder`). Only what changed is named.
 */
export function changeText(was: Partial<RunOpts>, now: RunOpts): string {
  const parts = [
    ...(was.leeway !== now.leeway ? [`leeway is now ${LEEWAY_NOW[now.leeway]}`] : []),
    ...(was.team !== now.team ? [now.team === 'smart' ? 'the team is Smart: you and the leads pick each agent, its model and effort per ticket' : now.team === 'solo' ? 'no more team: finish the open tickets yourself, one at a time' : "I shape the team in Kaava's Team Builder: start new work with the agents it writes"] : []),
    ...(was.architect !== now.architect && now.team !== 'solo' ? [`the architect runs on ${ARCHITECT[now.architect]}`] : []),
  ];
  return `Change of how you run, from your next turn: ${parts.length ? parts.join('; ') : `leeway ${LEEWAY_NOW[now.leeway]}`}. Keep going with the plan; report as before.`;
}
