// A picked ticket's detail on the Build Map's Graph view (docs/plans/2026-11-28-chief-of-staff-
// teams.md, §2.4's drill-down), its own lazy chunk (`GraphDetail`), loaded by ui/BuildMapGraph.tsx
// the first time a ticket is picked (task CM-B0 of docs/plans/2026-11-29-change-requests-and-
// mockups.md: the Graph chunk's room for the change marks). Its evidence, its pack, and its buttons:
// **Re-scout stale sections** fills the composer (R2, CS1); **Jump to the lead**, **Peek** of its
// implementer's tab, and **Show subagents** of the lead tab's Spy children for it (read on the
// click, never a feed). No timer. A lazy chunk: types only from the main bundle.
import type { JSX } from 'preact';
import { useState } from 'preact/hooks';
import { say } from '../state/cosView';
import type { GraphCard } from '../state/frontier';
import type { ProjectKey } from '../state/projects';
import type { Actions, Store } from '../state/store';
import { fill } from './cosFill';
import { rectOf } from './Popover';

export interface DetailProps {
  store: Store;
  actions: Actions;
  project: ProjectKey;
  picked: GraphCard;
  /** Its merge's branch (the cos message's merges), when known. */
  branch?: string;
  /** The lead's tab, and the Chief of Staff folder (the Re-scout's). */
  lead?: number;
  lane: string;
}

export function GraphDetail({ store, actions, project, picked, branch, lead, lane }: DetailProps): JSX.Element {
  const [subs, setSubs] = useState(false);
  const sel = picked.id.toLowerCase();
  const names = (t?: string): boolean => !!t && t.toLowerCase().includes(sel);
  // Its implementer: the tab working on its branch (or naming it), and the lead tab's Spy children for it.
  const impl = store.sessions.value.find((s) => s.project === project && s.alive && s.id !== lead && (s.worktree === branch || names(s.worktree)))?.id;
  const kids = subs && lead !== undefined ? (store.children.value.get(lead) ?? []) : [];
  const mine = kids.filter((k) => (branch && k.branch === branch) || names(k.name));
  return (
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
  );
}
