// The review card's **Review** section for a Chief of Staff lead (docs/plans/2026-11-28-chief-of-staff-
// teams.md, §2.6), in the review card's chunk: the two reviewers' files, **Standards | Spec, side by
// side, never merged or re-ranked** (each finding in its reviewer's order, with its file and line,
// and the axis's one-line summary), and one mechanical Standards item of Kaava's own, the pack-
// citation count ("Kaava's check"). **Fix the findings** fills the composer for the lead (R2: the
// user sends it); Approve and Open stay the card's own.
//
// **The Look row** (docs/plans/2026-11-29-change-requests-and-mockups.md, §2.6, "Decided
// 2026-11-29"; task CM-B4): its own row under the two columns, never merged into either: each screen
// of the Spec review's `look` list with the mockup's and the shot's thumbnails (read when the row
// shows, once), the reviewer's verdict and notes count, and the judged scores, "Look 4.2 · Usability
// 3.8 · Feasibility 4.5 (judged)", each criterion's reason beside it. **Compare** opens the overlay
// (the `MockupCompare` chunk). Counts of real things and the reviewers' own 1-5, never a percentage.
//
// Shown only on the lead's card: the tab the Chief of Staff sheet named, or the one on the plan's
// integration branch. Its folder is watched while it shows; no timer.
import type { JSX } from 'preact';
import { useEffect, useState } from 'preact/hooks';
import { cosOf, goalOf, say, type CosGoal, type CosReview } from '../state/cosView';
import type { SessionFacts, Store } from '../state/store';
import { fill, useCosWatch } from './cosFill';

/** Whether session `facts` leads a Chief of Staff goal: its review card then has the two axes. */
export function isLead(store: Store, facts: SessionFacts): boolean {
  if (!store.cos.on.value || facts.program !== 'claude') return false;
  if (store.cos.leads(facts.project).some((l) => l.session_id === facts.id)) return true;
  const plan = store.plans.byProject.value.get(facts.project)?.plan as { cos?: { integration?: string } } | undefined;
  return plan?.cos?.integration !== undefined && facts.worktree === plan.cos.integration;
}

export function ReviewAxes({ store, facts }: { store: Store; facts: SessionFacts }): JSX.Element | null {
  const lead = isLead(store, facts);
  useCosWatch(store, facts.project, facts.folder, lead);
  if (!lead) return null;
  const cos = cosOf(store.cos.byProject.value.get(facts.project));
  const plan = store.plans.byProject.value.get(facts.project)?.plan as { cos?: { folder?: string } } | undefined;
  const g = cos ? goalOf(cos, plan?.cos?.folder) : undefined;
  if (!g) return null;
  const { standards, spec } = g.reviews;
  const cites = citeWords(g);
  const files = [standards, spec].filter((r): r is CosReview => r !== undefined && !r.error && r.findings.length > 0).map((r) => r.file);
  return (
    <div class="rv-sec" data-sec="axes" tabIndex={-1}>
      <h4>Review</h4>
      <div class="rv-axes">
        <Axis name="Standards" r={standards} kaava={cites} />
        <Axis name="Spec" r={spec} />
      </div>
      {files.length > 0 && (
        <button type="button" class="btn btn-ghost rv-more" onClick={() => fill(store, say.fix(files), facts.id)}>
          Fix the findings
        </button>
      )}
      <LookSlot store={store} facts={facts} cos={cos!} slug={g.slug} folder={plan?.cos?.folder ?? `${cos!.folder}/${g.slug}`} />
    </div>
  );
}

function Axis({ name, r, kaava }: { name: string; r: CosReview | undefined; kaava?: string | null }): JSX.Element {
  return (
    <section class="rv-axis" data-axis={name.toLowerCase()} aria-label={name}>
      <h5>{name}</h5>
      {!r ? (
        <p class="note">Not written yet</p>
      ) : r.error ? (
        <p class="note" title={r.file}>{`No review block read${r.error.line ? ` (line ${r.error.line})` : ''}: ${r.error.message}`}</p>
      ) : (
        <>
          {r.summary && <p class="rv-line">{r.summary}</p>}
          <ul class="rv-list">
            {r.findings.map((f, i) => (
              <li key={i} data-severity={f.severity}>
                {/* The list's first column (E2E run 3: a lone child took the 10px column, a letter a line). */}
                <span class="rv-sev" aria-hidden="true" />
                <span class="rv-what">
                  {f.severity} · {f.text}
                  {f.file && <span class="rv-sub">{f.line !== undefined ? `${f.file}:${f.line}` : f.file}</span>}
                </span>
              </li>
            ))}
          </ul>
          {r.more > 0 && <p class="rv-line">+{r.more} more in {r.file}</p>}
        </>
      )}
      {kaava && <p class="rv-line" data-kaava>Kaava's check: {kaava}</p>}
    </section>
  );
}

/** "5 of 6 reports cite the pack; T04 cites none" (Kaava's check: from the text, never inferred; §2.6). */
export function citeWords(g: CosGoal): string | null {
  const with_ = g.tickets.filter((t) => t.report);
  if (with_.length === 0) return null;
  const none = with_.filter((t) => t.cites.length === 0).map((t) => t.id ?? t.file.split('/').pop()!);
  const head = `${with_.length - none.length} of ${with_.length} report${with_.length === 1 ? '' : 's'} cite the pack`;
  return none.length ? `${head}; ${none.slice(0, 3).join(', ')}${none.length > 3 ? ` and ${none.length - 3} more` : ''} cite${none.length === 1 ? 's' : ''} none` : head;
}

let lookRow: typeof import('./MockupCompare') | undefined;

/** The Look row's chunk (ui/MockupCompare.tsx), loaded when the Spec review has a `look` list. */
function LookSlot(p: { store: Store; facts: SessionFacts; cos: NonNullable<ReturnType<typeof cosOf>>; slug: string; folder: string }): JSX.Element | null {
  const [, loaded] = useState(0);
  const goal = ((p.store.cos.byProject.value.get(p.facts.project)?.goals ?? []) as { slug?: string; reviews?: { look?: unknown[] } }[]).find((x) => x.slug === p.slug);
  const on = !!goal?.reviews?.look?.length;
  useEffect(() => void (on && !lookRow && import('./MockupCompare').then((m) => loaded(+!!(lookRow = m)))), [on]);
  const L = on ? lookRow : undefined;
  return L ? <L.Look {...p} /> : null;
}
