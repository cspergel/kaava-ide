// The recovery brief (Phase 1 plan, Task 12): what an ended Claude tab's conversation was doing,
// from its transcript (capped, kept sealed), and what git says changed since the tab started. Each
// section is shown only when there is something in it: nothing is guessed. The last screen is the
// tab's own, behind the panel.
import type { ComponentChildren, JSX } from 'preact';
import type { BriefInfo } from '../protocol';
import type { Store } from '../state/store';

function Section({ title, children }: { title: string; children: ComponentChildren }): JSX.Element {
  return (
    <section>
      <h3>{title}</h3>
      {children}
    </section>
  );
}

const lines = (l: readonly string[]): JSX.Element => (
  <ul>
    {l.map((x, i) => (
      <li key={i}>{x}</li>
    ))}
  </ul>
);

export function BriefBody({ brief }: { brief: BriefInfo }): JSX.Element {
  const g = brief.git;
  return (
    <>
      {!brief.saved && <p class="note">No conversation was saved for this tab: only git and its last screen tell what happened.</p>}
      {brief.last_prompt && <Section title="Last prompt">{brief.last_prompt}</Section>}
      {brief.last_reply && <Section title="Last reply">{brief.last_reply}</Section>}
      {brief.in_flight && <Section title="In flight">{brief.in_flight}</Section>}
      {brief.files && brief.files.length > 0 && <Section title={brief.files_since ? `Files touched since ${brief.files_since}` : 'Files touched'}>{lines(brief.files)}</Section>}
      {brief.lost && brief.lost.length > 0 && <Section title="Background work lost">{lines(brief.lost)}</Section>}
      {brief.compacted && <Section title="Compaction">{brief.compacted}</Section>}
      {g && (
        <Section title="Git">
          <p>{g.branch_then && g.branch_then !== g.branch_now ? `Branch ${g.branch_then} at the start, ${g.branch_now ?? 'none'} now` : `Branch ${g.branch_now ?? 'none'}`}</p>
          {g.log && g.log.length > 0 ? lines(g.log) : <p class="note">No commit since the tab started.</p>}
          {g.diff_stat && g.diff_stat.length > 0 && lines(g.diff_stat)}
          {g.status && g.status.length > 0 && lines(g.status.filter((l) => !l.startsWith('#')))}
        </Section>
      )}
      {(brief.unreadable ?? 0) > 0 && <p class="note">{brief.unreadable} lines of the transcript could not be read.</p>}
      <p class="note">The tab's last screen is behind this panel.</p>
    </>
  );
}

/** The panel, while a brief is open. */
export function BriefPanel({ store }: { store: Store }): JSX.Element | null {
  const open = store.brief.value;
  if (!open) return null;
  return (
    <div class="brief" role="dialog" aria-label="Brief">
      <header>
        <h2>Brief</h2>
        <button type="button" class="btn btn-ghost" onClick={() => (store.brief.value = null)}>
          Close
        </button>
      </header>
      <BriefBody brief={open.brief} />
    </div>
  );
}
