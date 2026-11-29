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
// **Drill-down, on demand only** (§2.4): a picked ticket's **Peek** opens its implementer's screen
// when that is a tab (the existing Peek), and **Show subagents** lists the lead tab's Spy children
// for it (the Spy's list, already kept; read on the click, never a feed).
//
// **CS8's mark:** each render is timed, from its start to its DOM committed, as the performance
// measure `kaava:cosgraph` (detail: its tickets and nodes, whether it was the first), for the
// harness's CDP read in the real app (scripts/ui-perf.ps1 cosidle, cosrun). No timer, no frame asked.
//
// Static (CS5): no timer; it renders on its signals only (a plan or cos message, a tab's state
// turning), and lateness is computed then against the event clock. A lazy chunk: types only from
// the main bundle, its words from state/cosView.ts.
import type { JSX } from 'preact';
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from 'preact/hooks';
import type { RunsLink } from '../runs';
import type { Plan } from '../state/buildmap';
import { cosOf, goalOf, say } from '../state/cosView';
import { checkFrontier, graphView, v2Tasks, type GraphCard } from '../state/frontier';
import type { ProjectKey } from '../state/projects';
import type { Actions, Store } from '../state/store';
import { approvedTeam, fill, leadTab, teamOf, useCosWatch } from './cosFill';
import { cosStyles } from './cos-css';
import { clockTime } from './names';
import { rectOf } from './Popover';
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

/** The most `kaava:cosgraph` measures kept: older ones are cleared (a long session's timeline stays small). */
const MARKS_KEPT = 200;

/** When the client first saw each lead (`project\nlead`): its "no reports yet" grace, lacking the sheet's pick. */
const seen = new Map<string, number>();

export function GraphView(p: GraphProps): JSX.Element {
  cosStyles();
  graphCounters.graph++;
  const t0 = performance.now();
  const box = useRef<HTMLDivElement>(null);
  const firstRender = useRef(true);
  // CS8: this render's time, once its DOM is committed (before the paint; nothing scheduled).
  useLayoutEffect(() => {
    if (performance.getEntriesByName('kaava:cosgraph').length >= MARKS_KEPT) performance.clearMeasures('kaava:cosgraph');
    performance.measure('kaava:cosgraph', { start: t0, end: performance.now(), detail: { first: firstRender.current, tickets: box.current?.querySelectorAll('[data-task]').length ?? 0, nodes: box.current?.querySelectorAll('*').length ?? 0 } });
    firstRender.current = false;
  });
  const { store, actions, project, folder } = p;
  useCosWatch(store, project, folder);
  const [phase, setPhase] = useState<string | undefined>(undefined);
  const [sel, setSel] = useState<string | null>(null);
  const [subs, setSubs] = useState(false);
  const cos = cosOf(store.cos.byProject.value.get(project));
  const pc = (p.raw.cos ?? {}) as { folder?: string; integration?: string };
  const goal = cos ? goalOf(cos, pc.folder) : undefined;
  const now = Math.max(store.plans.now.value, store.cos.now.value);
  const states = store.status.value.sessions;
  const tabs = new Map(store.cos.leads(project).map((l) => [l.lead, l.session_id]));
  const caps = teamOf(p.runs, folder)?.spec.limits;
  const tasks = useMemo(() => v2Tasks(p.plan), [p.plan]);
  const fr = useMemo(() => checkFrontier(p.frontier), [p.frontier]);
  // Smart mode's Spend view (Part S): its own chunk, once a lead reports spawns or a saved lead is Smart.
  const [Spend, setSpend] = useState<typeof import('./CosSpend').CosSpend | null>(null);
  const team = approvedTeam(p.runs, folder);
  const spends = !!goal?.reports.some((r) => 'spend' in r) || !!team && [team.lead, ...team.teams].some((n) => n.models === 'smart');
  useEffect(() => void (spends && !Spend && import('./CosSpend').then((m) => setSpend(() => m.CosSpend))), [spends]);
  if (!tasks || !fr) return <p class="note">This plan's graph can't be read (a newer or damaged message). Nothing is shown rather than a guess.</p>;
  const g = graphView(p.plan, tasks, fr, {
    cos, ...(goal ? { goal } : {}), now, clock: clockTime, ...(caps ? { caps } : {}), ...(phase ? { phase } : {}),
    tabWorking: (lead) => states.get(tabs.get(lead) ?? -1)?.state === 'working',
    since: (lead) => {
      const k = `${project}\n${lead}`;
      const at = store.cos.leads(project).find((l) => l.lead === lead)?.since ?? seen.get(k) ?? now;
      if (!seen.has(k)) seen.set(k, at);
      return at;
    },
  });
  const lead = leadTab(store, project, pc.integration);
  const named = store.cos.leads(project)[0];
  // Its state (the Nudge's "the lead is Idle"): that tab's, else the tab the composer would pick (the project's Claude tab with the lowest chip).
  const fallback = store.sessions.value.filter((s) => s.project === project && s.program === 'claude' && s.alive).sort((a, b) => a.chip - b.chip)[0]?.id;
  const leadState = states.get(lead ?? fallback ?? -1)?.state;
  const lane = cos?.folder ?? 'docs/cos';
  const picked = g.columns.flatMap((c) => c.cards).find((c) => c.id === sel);
  // Its implementer: the tab working on its branch (or naming it), and the lead tab's Spy children for it.
  const branch = cos?.merges.find((m) => m.task === sel)?.branch;
  const names = (t?: string): boolean => !!sel && !!t && t.toLowerCase().includes(sel.toLowerCase());
  const impl = picked && store.sessions.value.find((s) => s.project === project && s.alive && s.id !== lead && (s.worktree === branch || names(s.worktree)))?.id;
  const kids = subs && lead !== undefined ? (store.children.value.get(lead) ?? []) : [];
  const mine = kids.filter((k) => (branch && k.branch === branch) || names(k.name));
  return (
    <div class="cg" data-graph ref={box}>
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
                  <TicketCard c={c} on={c.id === sel} onPick={() => (setSel(c.id === sel ? null : c.id), setSubs(false))} />
                </li>
              ))}
            </ul>
          </section>
        ))}
      </div>
      {g.noScouts && (
        <p class="cg-nudge bm-stale" role="status">
          {g.noScouts}
          <button type="button" class="btn" onClick={() => fill(store, say.rescout(lane, ['modules', 'interfaces', 'conventions', 'rules', 'commands', 'pitfalls']), lead)}>
            Ask the lead to run the scouts
          </button>
        </p>
      )}
      {/* Nudge only once the build is under way: the named lead's grace starts at the build prompt (none before the team is approved). */}
      {g.ready.length > 0 && (leadState === 'idle' || leadState === 'done') && (named === undefined || named.since !== undefined) && (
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
      {Spend && goal && <Spend store={store} runs={p.runs} folder={folder} reports={goal.reports} tabs={tabs} lead={lead} />}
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
            {impl !== undefined && actions.peek && (
              <button type="button" class="btn btn-ghost" data-opens="peek" onClick={(e) => actions.peek!.show(impl, rectOf(e.currentTarget), 'card', false)}>
                Peek
              </button>
            )}
            {lead !== undefined && (
              <button type="button" class="btn btn-ghost" aria-pressed={subs} onClick={() => setSubs(!subs)}>
                Show subagents
              </button>
            )}
          </div>
          {subs && (
            <ul class="bm-sub" aria-label="Subagents">
              {(mine.length ? mine : kids).map((k) => (
                <li key={k.id}>{[k.name, k.agentType, k.model, k.word ?? k.state].filter(Boolean).join(' · ')}</li>
              ))}
              {kids.length === 0 ? <li>The lead's tab has no subagents now.</li> : mine.length === 0 && <li>{`None names ${picked.id}: all shown.`}</li>}
            </ul>
          )}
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
