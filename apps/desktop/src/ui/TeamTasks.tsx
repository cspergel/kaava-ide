// The Build Map's second source (the controller plan, M3.1): the task list of a Claude Code agent
// team whose lead is one of this project's tabs, when the user runs agent teams. Its own lazy chunk,
// loaded by the Build Map only while the supervisor lists `agent_teams`; it uses the Build Map's
// styles (its chunk has them on the page). Read-only, shown apart from the plan file's board and
// labelled "can lag" (Claude's words for its own task status): counts of real tasks, never a
// percentage. A file it couldn't read is named. Kaava never turns agent teams on.
import type { JSX } from 'preact';
import { STATUS_WORD, teamCounts, teamsOf, useTeams } from '../state/agentTeams';
import type { Store } from '../state/store';
import { Chip } from './Chip';
import { clockTime } from './names';

const TITLE = "Claude Code's agent-team task list, read-only. Its status can lag. Its file format is not yet confirmed by a recording.";

/** How often it rendered (tests: never without the feature). */
export const teamTasksCounters = { renders: 0 };

export function TeamTasks({ store, project }: { store: Store; project: string }): JSX.Element | null {
  teamTasksCounters.renders++;
  const all = useTeams(store);
  const tabs = store.sessions.value.filter((f) => f.program === 'claude' && f.project === project);
  const teams = teamsOf(all, tabs.map((f) => f.id));
  if (teams.length === 0) return null;
  return (
    <>
      {teams.map((t) => {
        const lead = tabs.find((f) => f.id === t.session_id)!;
        return (
          <section class="bm-team" aria-label={`Agent team ${t.name}`} key={t.name} data-team={t.name}>
            <p class="bm-src" title={TITLE}>
              Agent team tasks · {t.name} · led by <Chip n={lead.chip} /> {lead.title} · read-only · can lag · {teamCounts(t)}
              {t.read_at > 0 && ` · seen ${clockTime(t.read_at)}`}
              {t.dropped > 0 && ` · ${t.dropped} left out`}
              {t.members.length > 0 && ` · teammates via the lead: ${t.members.map((m) => `@${m.name}`).join(', ')}`}
            </p>
            {t.tasks.length > 0 && (
              <ul class="bm-team-tasks">
                {t.tasks.map((x) => (
                  <li key={x.id} data-status={x.status}>
                    {`#${x.id} ${x.subject ?? '(no subject)'} · ${STATUS_WORD[x.status]}`}
                    {x.owner && ` · @${x.owner}`}
                    {x.blocked_by.length > 0 && <span class="bm-after">{` · after ${x.blocked_by.join(', ')}`}</span>}
                  </li>
                ))}
              </ul>
            )}
            {t.bad.map((b) => (
              <p class="bm-err" key={b.file}>
                {`${b.file} can't be read: ${b.why}`}
              </p>
            ))}
          </section>
        );
      })}
    </>
  );
}
