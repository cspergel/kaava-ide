// The review, read-only (its own chunk): the desktop's own card model (state/review.ts, the review
// cards plan §2.1), checked and worded there, so the phone says exactly what the PC's card says.
// Approve is Task 9's.
import { parseReview, reviewView, ROWS_SHOWN } from '../../../desktop/src/state/review';

export function ReviewPanel({ raw, name, chipOf, clock }: { raw: unknown; name: string; chipOf: (id: number) => number | undefined; clock: (at: number) => string }) {
  const r = parseReview(raw);
  if (!r) return <p class="note">This review could not be read.</p>;
  const v = reviewView(r, { name, chipOf, clock });
  return (
    <div class="rv">
      <p class="rv-window">{v.window}</p>
      <h4>Asked</h4>
      {'missing' in v.asked ? (
        <p class="note">{v.asked.missing}</p>
      ) : (
        <>
          {v.asked.first !== undefined ? <p class="quote">“{v.asked.first}”</p> : null}
          {v.asked.last !== undefined ? <p class="quote">… “{v.asked.last}”</p> : null}
          {v.asked.more ? <p class="note">{v.asked.more}</p> : null}
        </>
      )}
      <h4>Changes</h4>
      {v.changes.unknown ? <p class="note">{v.changes.unknown}</p> : <p>{v.changes.summary} · {v.changes.place}</p>}
      {v.changes.groups.map((g) => (
        <div key={g.label}>
          <p class="rv-group">
            {g.label}
            {g.note ? <span class="note"> ({g.note})</span> : null}
          </p>
          <ul class="plain files">
            {g.rows.slice(0, ROWS_SHOWN).map((f) => (
              <li key={f.path}>
                <span class="path">{f.path}</span> {f.counts ? <span class="counts">{f.counts}</span> : null}
                {f.chips.map((c) => (
                  <span key={c.kind} class="tag">
                    {c.text}
                    {c.chips?.length ? ` ${c.chips.map((n) => `S${String(n).padStart(2, '0')}`).join(', ')}` : ''}
                  </span>
                ))}
              </li>
            ))}
          </ul>
          {g.rows.length > ROWS_SHOWN ? <p class="note">+{g.rows.length - ROWS_SHOWN} more</p> : null}
        </div>
      ))}
      {v.changes.untracked ? <p class="note">{v.changes.untracked.text}</p> : null}
      {v.changes.commits ? <p class="note">{v.changes.commits}</p> : null}
      {v.changes.more ? <p class="note">{v.changes.more}</p> : null}
      <h4>Checks</h4>
      {v.checks ? (
        <ul class="plain">
          {v.checks.map((c) => (
            <li key={c.text + c.sub} data-check={c.state}>
              {c.text}
              <span class="note"> · {c.sub}</span>
              {c.stale ? <span class="note"> · {c.stale}</span> : null}
            </li>
          ))}
        </ul>
      ) : (
        <p class="note">No tests seen in this review</p>
      )}
      <h4>Risks</h4>
      {v.risks.length ? (
        <ul class="plain">
          {v.risks.map((k) => (
            <li key={k.text}>
              <span class={`g g-dot st-${k.glyph}`} aria-hidden="true" /> {k.text}
              <span class="note"> ({k.evidence})</span>
            </li>
          ))}
        </ul>
      ) : (
        <p class="note">None found. {v.risksChecked}.</p>
      )}
    </div>
  );
}
