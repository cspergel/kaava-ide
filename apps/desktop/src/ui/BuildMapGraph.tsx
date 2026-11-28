// The Build Map's Graph view (docs/plans/2026-11-28-chief-of-staff-teams.md, §2.4, §2.5a; CS8), its
// own lazy chunk (`BuildMapGraph`, its styles with it through adopt-css), loaded the first time
// **Phases · Graph** turns to Graph. The current spec phase's tickets in five columns, Ready ·
// Running · Blocked · In review · Merged (state/frontier.ts; the frontier is the supervisor's), each
// with its evidence and stale mark; under them, each lead's line from its report file (the main
// status feed: "last report 14:02", "report late", "no reports yet") and the scouts' pack.
//
// Its buttons only fill the composer (R2, CS1): **Nudge the lead** (Ready tickets while the lead's tab
// is Idle), **Ask for a status** (a lead late, silent, or ended without a final report), **Re-scout**
// (a ticket's stale or missing pack sections). Kaava never starts an implementer: that's the lead's.
//
// Static (CS5): no timer; it renders on its signals only (a plan or cos message, a tab's state
// turning), and lateness is computed then against the event clock. A lazy chunk: types only from
// the main bundle, its words from state/cosView.ts.
import type { JSX } from 'preact';
import { useMemo, useState } from 'preact/hooks';
import type { RunsLink } from '../runs';
import type { Plan } from '../state/buildmap';
import { cosOf, goalOf, say } from '../state/cosView';
import { checkFrontier, graphView, v2Tasks, type GraphCard } from '../state/frontier';
import type { ProjectKey } from '../state/projects';
import type { Actions, Store } from '../state/store';
import { fill, leadTab, teamOf, useCosWatch } from './cosFill';
import { cosStyles } from './cos-css';
import { clockTime } from './names';
import { Glyph } from './StateBadge';

export interface GraphProps {
  store: Store;
  actions: Actions;
  project: ProjectKey;
  folder: string | null;
  plan: Plan;
  /** The raw plan (its v2 `cos`) and `plan.frontier`, as the supervisor sent them. */
  raw: Record<string, unknown>;
  frontier: unknown;
  /** The playbooks' link: the project's saved team gives the caps. */
  runs?: RunsLink;
}

/** How often it rendered (tests' counter: only its own signals render it). */
export const graphCounters = { graph: 0 };

export function GraphView(p: GraphProps): JSX.Element {
  cosStyles();
  graphCounters.graph++;
  const { store, actions, project, folder } = p;
  useCosWatch(store, project, folder);
  const [phase, setPhase] = useState<string | undefined>(undefined);
  const [sel, setSel] = useState<string | null>(null);
  const cos = cosOf(store.cos.byProject.value.get(project));
  const pc = (p.raw.cos ?? {}) as { folder?: string; integration?: string };
  const goal = cos ? goalOf(cos, pc.folder) : undefined;
  const now = Math.max(store.plans.now.value, store.cos.now.value);
  const states = store.status.value.sessions;
  const tabs = new Map(store.cos.leads(project).map((l) => [l.lead, l.session_id]));
  const caps = teamOf(p.runs, folder)?.spec.limits;
  const tasks = useMemo(() => v2Tasks(p.plan), [p.plan]);
  const fr = useMemo(() => checkFrontier(p.frontier), [p.frontier]);
  if (!tasks || !fr) return <p class="note">This plan's graph can't be read (a newer or damaged message). Nothing is shown rather than a guess.</p>;
  const g = graphView(p.plan, tasks, fr, {
    cos, ...(goal ? { goal } : {}), now, clock: clockTime, ...(caps ? { caps } : {}), ...(phase ? { phase } : {}),
    tabWorking: (lead) => states.get(tabs.get(lead) ?? -1)?.state === 'working',
  });
  const lead = leadTab(store, project, pc.integration);
  // Its state (the Nudge's "the lead is Idle"): that tab's, else the tab the composer would pick (the project's Claude tab with the lowest chip).
  const fallback = store.sessions.value.filter((s) => s.project === project && s.program === 'claude' && s.alive).sort((a, b) => a.chip - b.chip)[0]?.id;
  const leadState = states.get(lead ?? fallback ?? -1)?.state;
  const lane = cos?.folder ?? 'docs/cos';
  const picked = g.columns.flatMap((c) => c.cards).find((c) => c.id === sel);
  return (
    <div class="cg" data-graph>
      <p class="bm-src">
        {g.check}
        {g.phases.length > 1 && (
          <select aria-label="Spec phase" value={g.phase?.id} onChange={(e) => setPhase((e.currentTarget as HTMLSelectElement).value)}>
            {g.phases.map((ph) => (
              <option value={ph.id} key={ph.id}>
                {ph.name}
              </option>
            ))}
          </select>
        )}
      </p>
      {g.flags.length > 0 && (
        <ul class="cg-flags" aria-label="Graph flags">
          {g.flags.map((f) => (
            <li key={f}>{f}</li>
          ))}
        </ul>
      )}
      <div class="cg-board">
        {g.columns.map((col) => (
          <section class="cg-col" key={col.id} data-col={col.id} aria-label={`${col.name} (${col.cards.length})`}>
            <h3>
              {col.name} <span class="bm-count">({col.cards.length})</span>
            </h3>
            <ul>
              {col.cards.map((c) => (
                <li key={c.id}>
                  <TicketCard c={c} on={c.id === sel} onPick={() => setSel(c.id === sel ? null : c.id)} />
                </li>
              ))}
            </ul>
          </section>
        ))}
      </div>
      {g.ready.length > 0 && (leadState === 'idle' || leadState === 'done') && (
        <p class="cg-nudge">
          {`${g.ready.join(', ')} ready while the lead is idle.`}
          <button type="button" class="btn" onClick={() => fill(store, say.nudge(g.ready), lead)}>
            Nudge the lead
          </button>
        </p>
      )}
      <ul class="cg-leads" aria-label="Leads">
        {g.leads.map((l) => (
          <li key={l.lead} data-state={l.state}>
            <b>{l.lead}:</b> <span class={l.state === 'fresh' ? undefined : 'bm-stale'}>{l.words}</span>
            {l.cap && <span class="bm-stale"> · {l.cap}</span>}
            {l.ask && (
              <button type="button" class="btn btn-ghost" onClick={() => fill(store, say.status(l.lead, tabs.get(l.lead) === undefined), tabs.get(l.lead) ?? lead)}>
                Ask for a status
              </button>
            )}
          </li>
        ))}
        {g.leads.length === 0 && cos && <li class="bm-sub">No lead report files yet in {goal ? `${lane}/${goal.slug}/reports/` : `${lane}/`}</li>}
        {g.scouts && <li class="bm-sub">{g.scouts}</li>}
      </ul>
      {picked && (
        <aside class="bm-detail" aria-label={`Ticket ${picked.id}`}>
          <h3>
            {picked.id} {picked.name}
          </h3>
          {picked.stale && <p class="bm-stale">{picked.stale}</p>}
          <p class="bm-sub">Evidence: {picked.evidence.length ? picked.evidence.join(' · ') : 'none seen'}</p>
          <p class="bm-sub">
            Pack: {picked.scout.words}
            {picked.context.length > 0 && ` (${picked.context.join(', ')})`}
          </p>
          <div class="bm-acts">
            {picked.scout.sections.length > 0 && (
              <button type="button" class="btn" onClick={() => fill(store, say.rescout(lane, picked.scout.sections), lead)}>
                Re-scout stale sections
              </button>
            )}
            {lead !== undefined && (
              <button type="button" class="btn btn-ghost" onClick={() => actions.activate(lead)}>
                Jump to the lead
              </button>
            )}
          </div>
        </aside>
      )}
    </div>
  );
}

function TicketCard({ c, on, onPick }: { c: GraphCard; on: boolean; onPick: () => void }): JSX.Element {
  return (
    <button type="button" class="bm-card" data-task={c.id} data-failed={c.failed ? '' : undefined} aria-pressed={on} onClick={onPick}>
      <span class="bm-name">
        <Glyph state={c.glyph} /> <b>{c.id}</b> {c.name}
      </span>
      {(c.sub || c.owner) && <span class="bm-after">{[c.sub, c.owner].filter(Boolean).join(' · ')}</span>}
      {c.meta && <span class="bm-after">{c.meta}</span>}
      <span class={c.scout.state === 'stale' || c.scout.state === 'unscouted' ? 'bm-after cg-warn' : 'bm-after'}>{c.scout.words}</span>
      {c.stale && <span class="bm-stale">{c.stale}</span>}
    </button>
  );
}
