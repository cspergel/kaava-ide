// The Chief of Staff's state in the main bundle (docs/plans/2026-11-28-chief-of-staff-teams.md, §2.4,
// §5; FEATURE_COS; crates/kaava-ipc/src/cos.rs): each project's last `cos` as the supervisor sent it,
// and which projects are watched. Small on purpose (K7: the main bundle's share is ≤ 0.5 KB): the
// message is checked whole, and turned into views, by the lazy chunks (state/cosView.ts).
//
// - **Watched only while a view is open** (CS5): a view (the Graph view, the Log, the review's two
//   axes, the offers) calls `view(project, folder)` when it mounts and the returned release when it
//   unmounts. The first view of a project sends `watch_cos`, the last one gone `unwatch_cos`; no view,
//   no watch and no message. A reconnect watches again what is still open.
// - **No timer** (CS5, CS10): lateness is the supervisor's at `cos.at`, recomputed by a view against
//   the event clock when it renders (state/cosView.ts `leadNow`), never ticked.
// - **Kaava writes nothing in the folder** (R3): the only things sent are the watch, its end, and an
//   offer's dismissal (Not now, Never for this: a row in `state.db`).
import { batch, signal, type Signal } from '@preact/signals';
import { folderKey, type ProjectKey } from './projects';

export const FEATURE_COS = 'cos';

/** A lead's tab, as the client knows it (`CosLeadTab`): its report state then follows the tab too. */
export interface CosLeadTab {
  lead: string;
  session_id: number;
  /** When the client picked it (never sent): its "no reports yet" grace starts there. */
  since?: number;
}

export type CosClientMsg =
  | { type: 'watch_cos'; project: string; leads?: CosLeadTab[] }
  | { type: 'unwatch_cos'; project: string }
  | { type: 'offer_dismiss'; project: string; id: string; never?: boolean };

/** `cos`, its envelope checked here (the chunk checks `cos` whole: state/cosView.ts `checkCos`). */
export interface CosMsg {
  type: 'cos';
  cos: Record<string, unknown> & { project: string };
}

const isObj = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);

/** A `cos` whose envelope holds (null: not one). */
export const parseCosMsg = (m: Record<string, unknown>): CosMsg | null => (isObj(m.cos) && typeof m.cos.project === 'string' ? (m as unknown as CosMsg) : null);

export interface Cos {
  /** The supervisor lists FEATURE_COS, and the link is open. */
  on: Signal<boolean>;
  /** Each watched project's last `cos.cos` (unchecked), by project. */
  byProject: Signal<ReadonlyMap<ProjectKey, Record<string, unknown>>>;
  /** When the last `cos` came (the views' event clock, with the plans' own). */
  now: Signal<number>;
  /** A view of `project` (its folder `folder`) is open: watched until the returned release. */
  view(project: ProjectKey, folder: string): () => void;
  /** The leads' tabs the client knows for `project` (the Chief of Staff sheet's pick): sent with the watch. */
  setLeads(project: ProjectKey, leads: readonly CosLeadTab[]): void;
  leads(project: ProjectKey): readonly CosLeadTab[];
  /** Not now, or Never for this (`never`). */
  dismiss(project: ProjectKey, id: string, never: boolean): void;
  connect(send: ((m: CosClientMsg) => void) | null, features: readonly string[]): void;
  take(m: CosMsg): void;
}

export function createCos(clock: () => number = Date.now): Cos {
  const on = signal(false);
  const byProject = signal<ReadonlyMap<ProjectKey, Record<string, unknown>>>(new Map());
  const now = signal(clock());
  let send: ((m: CosClientMsg) => void) | null = null;
  /** Open views per project, and the folder each watches. */
  const views = new Map<ProjectKey, { n: number; folder: string }>();
  const leadTabs = new Map<ProjectKey, readonly CosLeadTab[]>();
  const watch = (k: ProjectKey, folder: string): void => {
    const leads = leadTabs.get(k) ?? [];
    if (send && on.peek()) send({ type: 'watch_cos', project: folder, ...(leads.length ? { leads: leads.map(({ lead, session_id }) => ({ lead, session_id })) } : {}) });
  };
  const forget = (k: ProjectKey): void => {
    if (!byProject.peek().has(k)) return;
    const b = new Map(byProject.peek());
    b.delete(k);
    byProject.value = b;
  };
  return {
    on,
    byProject,
    now,
    view(project, folder) {
      const v = views.get(project);
      if (v) v.n++;
      else {
        views.set(project, { n: 1, folder });
        watch(project, folder);
      }
      let done = false;
      return () => {
        const w = views.get(project);
        if (done || !w) return;
        done = true;
        if (--w.n > 0) return;
        views.delete(project);
        if (send && on.peek()) send({ type: 'unwatch_cos', project: w.folder });
        forget(project);
      };
    },
    setLeads(project, leads) {
      leadTabs.set(project, leads);
      const v = views.get(project);
      if (v) watch(project, v.folder); // sent again, it replaces `leads`
    },
    leads: (project) => leadTabs.get(project) ?? [],
    dismiss(project, id, never) {
      const v = views.get(project);
      if (send && on.peek() && v) send({ type: 'offer_dismiss', project: v.folder, id, ...(never ? { never } : {}) });
    },
    connect(fn, features) {
      send = fn;
      on.value = fn !== null && features.includes(FEATURE_COS);
      byProject.value = new Map();
      // A new connection watches nothing yet: what is still open is watched again.
      for (const [k, v] of views) watch(k, v.folder);
    },
    take(m) {
      let key = folderKey(m.cos.project);
      for (const [k, v] of views) if (folderKey(v.folder) === key) key = k;
      if (!views.has(key)) return; // its last view closed meanwhile
      batch(() => {
        byProject.value = new Map(byProject.peek()).set(key, m.cos);
        now.value = clock();
      });
    },
  };
}
