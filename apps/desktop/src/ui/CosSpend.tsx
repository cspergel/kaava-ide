// Smart mode's Spend view on the Build Map (docs/plans/2026-11-28-chief-of-staff-teams.md, Part S,
// §S.3-§S.4), its own lazy chunk (`CosSpend`), loaded by the Graph view once a lead reports spawns
// or the saved team has a Smart lead. Per lead: "kaava-supervisor-lead: est. 410k tokens · 9 agents:
// 3 haiku / 4 sonnet / 2 opus · 2 retried", its budget chip (amber at 80 %, red at 100 %, "est."),
// and a model outside its allowlist flagged.
//
// - **The main feed is the leads' report files** (decided 2026-11-28), read by the supervisor as
//   they are appended: this view adds no read, no watch and no timer of its own (SM1).
// - **Ask the lead to wrap up** (at 100 %) fills the composer only; the user sends it (R2, SM3).
// - **Read its spawns** (the drill-down): one `spawn_facts` on the click, the lead tab's Agent calls
//   read once from its transcripts, shown with "seen sonnet · not reported" where they and the
//   reports disagree, honest both ways.
//
// Types only from the main bundle; its words from state/spend.ts.
import type { JSX } from 'preact';
import { useState } from 'preact/hooks';
import type { RunsLink } from '../runs';
import type { LeadReport } from '../state/cosView';
import type { Store } from '../state/store';
import { checkFacts, checkSpend, drift, factWords, nodeOf, spendLine, wrapUp, type LeadNode, type ModelCount } from '../state/spend';
import { approvedTeam, fill } from './cosFill';

export interface SpendProps {
  store: Store;
  runs?: RunsLink;
  folder: string | null;
  reports: readonly LeadReport[];
  /** Each lead's own tab, where the client knows it. */
  tabs: ReadonlyMap<string, number>;
  /** The lead's tab (the composer's target for a lead without one). */
  lead?: number;
}

/** How often it rendered (tests' counter: only its own signals render it). */
export const spendCounters = { renders: 0 };

export function CosSpend(p: SpendProps): JSX.Element | null {
  spendCounters.renders++;
  const { store, runs, reports, tabs } = p;
  const [asked, setAsked] = useState<number | null>(null);
  // The approved team (an Approve or Load with no Save since still counts: E2E run 4).
  const team = approvedTeam(runs, p.folder) as { lead: LeadNode; teams: LeadNode[] } | undefined;
  const sessions = store.usage.state.value?.sessions;
  const lines = reports.map((r) => {
    const spend = checkSpend((r as LeadReport & { spend?: unknown }).spend);
    const tab = tabs.get(r.lead);
    const usage = tab === undefined ? undefined : sessions?.find((s) => s.session_id === tab)?.tokens_window;
    return { r, spend, tab, line: spendLine(r.lead, spend, nodeOf(team, r.lead), usage) };
  });
  if (!lines.some((l) => l.spend || l.line.smart)) return null;
  const facts = asked !== null ? checkFacts(runs?.spawns.value) : null;
  const mine = facts && facts.session_id === asked ? facts : null;
  const reported: ModelCount[] = lines.flatMap((l) => l.spend?.models ?? []);
  const said = reports.flatMap((r) => r.recent.flatMap((l) => l.spawned));
  const target = asked ?? p.lead;
  return (
    <section class="cg-leads" aria-label="Spend" data-spend>
      <h3 class="bm-sub">Spend</h3>
      <ul>
        {lines.map(({ r, line, tab }) => (
          <li key={r.lead}>
            {line.words}
            {line.budget && (
              <span class="cos-chip" data-mark={line.budget.mark}>
                {` ${line.budget.words}`}
              </span>
            )}
            {line.budget?.mark === 'over' && (
              <button type="button" class="btn btn-ghost" onClick={() => fill(store, wrapUp(r.lead, line.budget!.words), tab ?? p.lead)}>
                Ask the lead to wrap up
              </button>
            )}
            {line.outside && <span class="bm-stale">{` · ${line.outside}`}</span>}
          </li>
        ))}
      </ul>
      {runs?.smartOn.value && target !== undefined && (
        <button
          type="button"
          class="btn btn-ghost"
          title="Reads the lead tab's Agent calls once from its transcripts (and its team leads'): nothing is watched"
          onClick={() => {
            setAsked(target);
            runs.spawns.value = null;
            runs.send?.({ type: 'spawn_facts', session_id: target });
          }}
        >
          Read its spawns
        </button>
      )}
      {asked !== null && !mine && <p class="bm-sub">Reading…</p>}
      {mine && (
        <ul class="bm-sub" aria-label="Spawns read">
          {!mine.found && <li>No transcript found for this tab.</li>}
          {mine.spawns.map((f) => (
            <li key={f.id}>{factWords(f, said)}</li>
          ))}
          {mine.more > 0 && <li>{`and ${mine.more} older`}</li>}
          {drift(reported, mine.spawns).map((d) => (
            <li class="bm-stale" key={d}>
              {d}
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
