// Claude Code's agent teams, when the user runs them (the controller plan, M3.1): the `agent_teams`
// message checked, who watches, and what the Build Map and the composer show. Lazy: only the
// Build Map's team section (ui/TeamTasks.tsx) and the composer (ui/Composer.tsx) import it (K7).
//
// - **Read-only, a second source:** the team's task list is Claude's, not the lead's plan file; it
//   is shown apart, labelled "Agent team tasks · can lag" (Claude's own words). Its files' format is
//   assumed until a recording confirms it.
// - **Teammates via the lead (MC6):** a teammate is never a recipient. Picking one puts the lead's
//   tab in To and "Message @<name>: " before the words; the user's Enter sends it to the lead.
// - **Watched while shown:** `watch()` while a Build Map or the composer is open, `unwatch` at the
//   last close; again at each welcome and when a tab links (its team's lead may be it).
import { useEffect, useRef } from 'preact/hooks';
import { teamsLink } from '../agentTeams';

export type TeamStatus = 'pending' | 'in_progress' | 'completed' | 'unknown';

export interface TeamTask {
  id: string;
  subject?: string;
  status: TeamStatus;
  owner?: string;
  blocked_by: string[];
}

export interface Team {
  name: string;
  session_id?: number;
  members: { name: string; agent_type?: string }[];
  tasks: TeamTask[];
  dropped: number;
  bad: { file: string; why: string }[];
  read_at: number;
}

const isObj = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const str = (v: unknown): v is string => typeof v === 'string';
const optStr = (v: unknown): string | undefined => (str(v) ? v : undefined);
const arr = (v: unknown): unknown[] => (Array.isArray(v) ? v : []);
const STATUSES: readonly TeamStatus[] = ['pending', 'in_progress', 'completed'];

/** An `agent_teams` message's teams, checked (null: not one). A part it can't read is left out, never guessed. */
export function checkTeams(v: unknown): Team[] | null {
  if (!isObj(v) || v.type !== 'agent_teams') return null;
  const teams: Team[] = [];
  for (const t of arr(v.teams)) {
    if (!isObj(t) || !str(t.name)) continue;
    teams.push({
      name: t.name,
      session_id: typeof t.session_id === 'number' ? t.session_id : undefined,
      members: arr(t.members).filter((m): m is Record<string, unknown> => isObj(m) && str(m.name)).map((m) => ({ name: m.name as string, agent_type: optStr(m.agent_type) })),
      tasks: arr(t.tasks)
        .filter((x): x is Record<string, unknown> => isObj(x) && str(x.id))
        .map((x) => ({
          id: x.id as string,
          subject: optStr(x.subject),
          status: STATUSES.includes(x.status as TeamStatus) ? (x.status as TeamStatus) : 'unknown',
          owner: optStr(x.owner),
          blocked_by: arr(x.blocked_by).filter(str),
        })),
      dropped: typeof t.dropped === 'number' ? t.dropped : 0,
      bad: arr(t.bad).filter((b): b is { file: string; why: string } => isObj(b) && str(b.file) && str(b.why)),
      read_at: typeof t.read_at === 'number' ? t.read_at : 0,
    });
  }
  return teams;
}

// The reader, given to main.ts as this module is evaluated.
teamsLink.take = (raw: string): boolean => {
  let v: unknown;
  try {
    v = JSON.parse(raw);
  } catch {
    return false;
  }
  const teams = checkTeams(v);
  if (!teams) return false;
  teamsLink.teams.value = teams;
  return true;
};

let watchers = 0;

/** One more view shows the teams: the first sends `watch_agent_teams`. Returns its unwatch. */
export function watch(): () => void {
  watchers++;
  if (watchers === 1) again();
  let done = false;
  return () => {
    if (done) return;
    done = true;
    watchers--;
    if (watchers === 0 && teamsLink.on) teamsLink.send?.({ type: 'unwatch_agent_teams' });
  };
}

/** Watches again (a welcome, or a tab linked): the supervisor reads and matches the leads afresh. */
export function again(): void {
  if (watchers > 0 && teamsLink.on) teamsLink.send?.({ type: 'watch_agent_teams' });
}

/** The live teams (checked), none until the first message. */
export const teamsNow = (): readonly Team[] => (teamsLink.teams.value as Team[] | null) ?? [];

/** The teams whose lead is one of `tabs`. */
export const teamsOf = (teams: readonly Team[], tabs: readonly number[]): Team[] => teams.filter((t) => t.session_id !== undefined && tabs.includes(t.session_id));

/** "1 of 4 completed · 1 in progress · 2 pending": counts of real tasks, never a percentage. */
export function teamCounts(t: Team): string {
  const n = (s: TeamStatus): number => t.tasks.filter((x) => x.status === s).length;
  const parts = [`${n('completed')} of ${t.tasks.length} completed`];
  if (n('in_progress')) parts.push(`${n('in_progress')} in progress`);
  if (n('pending')) parts.push(`${n('pending')} pending`);
  if (n('unknown')) parts.push(`${n('unknown')} unknown`);
  return parts.join(' · ');
}

export const STATUS_WORD: Record<TeamStatus, string> = { pending: 'Pending', in_progress: 'In progress', completed: 'Completed', unknown: 'Unknown' };

/** The prefix a teammate's message carries to its lead (MC6). */
export const viaPrefix = (name: string): string => `Message @${name}: `;
const VIA = /^Message @[^\s:]{1,80}: /;

/** `text` with teammate `name`'s prefix: another teammate's replaced, the user's words kept. */
export const viaText = (text: string, name: string): string => viaPrefix(name) + text.replace(VIA, '');

/**
 * A view's teams while it is shown: watched from its first render to its last, watched again at
 * each welcome and when a Claude tab links (the lead a team names may be that tab).
 */
export function useTeams(store: { sessions: { value: readonly { id: number; program: string; link?: string }[] } }): readonly Team[] {
  const epoch = teamsLink.epoch.value;
  const linked = store.sessions.value
    .filter((f) => f.program === 'claude' && f.link === 'linked')
    .map((f) => f.id)
    .join(',');
  const first = useRef(true);
  useEffect(() => watch(), []);
  useEffect(() => {
    if (first.current) first.current = false;
    else again();
  }, [epoch, linked]);
  return teamsNow();
}
