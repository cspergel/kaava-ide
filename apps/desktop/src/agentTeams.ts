// Claude Code's agent teams, when the user runs them (the controller plan, M3.1;
// crates/kaava-ipc/src/agent_teams.rs): all the main bundle keeps of them. The `agent_teams`
// messages are read, checked and watched by the lazy state/agentTeams.ts (the Build Map's team
// section and the composer's "via the lead" rows load it); the signal lives here because a lazy
// chunk never imports `@preact/signals` (K7). Kaava never turns agent teams on, and never types to a
// teammate: the user's message goes to the lead's tab.
import { signal, type Signal } from '@preact/signals';

/** In `welcome.features`: the supervisor watches the live agent teams, read-only. */
export const FEATURE_AGENT_TEAMS = 'agent_teams';

export const teamsLink: {
  /** The supervisor lists FEATURE_AGENT_TEAMS, and the link is open (set at each welcome). */
  on: boolean;
  /** Sends a message (set by main.ts at each welcome; null while closed). */
  send: ((m: { type: string }) => void) | null;
  /** The chunk's reader of `agent_teams` (main.ts's parser doesn't know it); null until it loads. */
  take: ((raw: string) => boolean) | null;
  /** The last `agent_teams` message, checked (state/agentTeams.ts `Team[]`); null: none yet. */
  teams: Signal<readonly unknown[] | null>;
  /** Bumped at each welcome: the chunk's watchers watch again. */
  epoch: Signal<number>;
} = { on: false, send: null, take: null, teams: signal(null), epoch: signal(0) };

/** main.ts, at each welcome (or close: `send` null). */
export function connectTeams(send: ((m: { type: string }) => void) | null, features: readonly string[]): void {
  teamsLink.send = send;
  teamsLink.on = send !== null && features.includes(FEATURE_AGENT_TEAMS);
  teamsLink.teams.value = null;
  teamsLink.epoch.value++;
}
