// The Build Map's summary on the phone (its own chunk; Task 8, changed 2026-11-27): per project
// with a plan, the phase now and its tasks done ("Phase 2/4 Reader · 1/3 done", the PC's header
// chip, plan.ts `chipFacts`), then the tasks that need you and those working, each with its
// owner's tab and that tab's state now. Read-only: the board, its timeline and its evidence stay
// on the PC. The plan is checked whole by the desktop's own `checkPlan` (state/buildmap.ts): one it
// can't read is said, never half-shown. Counts of real things only, never a percentage.
import type { PlanLine, PhoneSession, SessionId } from '../model';
import { chipFacts } from '../../../desktop/src/plan';
import { checkPlan, STATE_WORD, type Task } from '../../../desktop/src/state/buildmap';

/** The owner's tab on the phone ("S02 · Working"), when the plan names a tab of this project. */
function ownerWords(t: Task, project: string, sessions: ReadonlyMap<SessionId, PhoneSession>): string | null {
  if (!t.owner) return null;
  const tab = [...sessions.values()].find((s) => s.project === project && s.tab === t.owner);
  return tab ? `${t.owner} · ${tab.word}` : t.owner;
}

export function BuildPlans({ plans, sessions, clock }: { plans: PlanLine[]; sessions: ReadonlyMap<SessionId, PhoneSession>; clock: (at: number) => string }) {
  return (
    <section class="group plans" aria-labelledby="g-plans">
      <h2 id="g-plans">Build plans</h2>
      <ul class="plain">
        {plans.map((p) => {
          const plan = p.plan ? checkPlan(p.plan) : null;
          const facts = plan ? chipFacts(p.plan) : null;
          const open = plan ? plan.tasks.filter((t) => t.state === 'needs_you' || t.state === 'working' || t.state === 'failed') : [];
          const done = plan ? plan.tasks.filter((t) => t.state === 'done').length : 0;
          // A change request's `cancelled` tasks count in neither (the PC's own rule, state/buildmap.ts).
          const gone = plan ? plan.tasks.filter((t) => t.state === 'cancelled').length : 0;
          return (
            <li key={p.project} data-plan={p.project}>
              <p class="plan-head">
                <span class="pname">{p.name}</span>
                {plan?.title ? <span class="note"> · {plan.title}</span> : null}
              </p>
              {!p.plan ? (
                <p class="note">No build plan in this project.</p>
              ) : !plan ? (
                <p class="note">This plan could not be read.</p>
              ) : (
                <>
                  <p class="plan-facts">
                    {facts ? `Phase ${facts.phase}/${facts.phases}${facts.name ? ` ${facts.name}` : ''} · ${facts.done}/${facts.tasks} done` : 'No phases yet'}
                    <span class="note"> · all phases {done}/{plan.tasks.length - gone} done{gone ? ` · ${gone} cancelled` : ''}</span>
                  </p>
                  {open.length > 0 ? (
                    <ul class="plain plan-tasks">
                      {open.map((t) => {
                        const owner = ownerWords(t, p.project, sessions);
                        return (
                          <li key={t.id} data-task-state={t.state}>
                            <span class="tag">{STATE_WORD[t.state]}</span> {t.id} {t.name}
                            {owner ? <span class="note"> · {owner}</span> : null}
                          </li>
                        );
                      })}
                    </ul>
                  ) : null}
                </>
              )}
              {p.error ? <p class="note">The plan file can’t be read now{p.error.line !== undefined ? ` (line ${p.error.line})` : ''}: the last good plan is shown.</p> : null}
              {p.seenAt !== undefined ? <p class="note">Read at {clock(p.seenAt)}</p> : null}
            </li>
          );
        })}
      </ul>
    </section>
  );
}
