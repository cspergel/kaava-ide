// The review card's **Review** section for a Chief of Staff lead (docs/plans/2026-11-28-chief-of-staff-
// teams.md, §2.6), in the review card's chunk: the two reviewers' files, **Standards | Spec, side by
// side, never merged or re-ranked** (each finding in its reviewer's order, with its file and line,
// and the axis's one-line summary), and one mechanical Standards item of Kaava's own, the pack-
// citation count ("Kaava's check"). **Fix the findings** fills the composer for the lead (R2: the
// user sends it); Approve and Open stay the card's own.
//
// Shown only on the lead's card: the tab the Chief of Staff sheet named, or the one on the plan's
// integration branch. Its folder is watched while it shows; no timer.
import type { JSX } from 'preact';
import { citeWords, cosOf, goalOf, say, type CosReview } from '../state/cosView';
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
