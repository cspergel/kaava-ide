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
// - **The lead link survives a supervisor restart** (the E2E fixes, B6): each lead tab is kept by
//   its session key too (stable across runs, unlike its id and chip), and found again by it; kept
//   in this browser as a convenience.
// - **A lead in its own worktree** (B2): a `cos` that says it was read in `root` tells `onRoot`, so
//   the project's plan is watched there too (state/plans.ts `redirect`).
import { batch, effect, signal, type ReadonlySignal, type Signal } from '@preact/signals';
import { folderKey, type ProjectKey } from './projects';

export const FEATURE_COS = 'cos';

/** A lead's tab, as the client knows it (`CosLeadTab`): its report state then follows the tab too. */
export interface CosLeadTab {
  lead: string;
  session_id: number;
  /** When the build prompt was filled for it (never sent): its "no reports yet" grace starts there. */
  since?: number;
  /** Its session's stable key (never sent): the link is found again by it after a restart. */
  key?: string;
  /** When a Resume of it came up (never sent): the agent files approved before then are loaded (E2E run 2). */
  loaded?: number;
  /** When the sheet picked it for its goal (never sent): only an Approve since is this goal's (E2E run 3). */
  picked?: number;
}

/** Where the lead links are kept in this browser (a convenience: none, and they are only lost). */
const LEADS_KEY = 'kaava.cos.leads';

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
  /** The build prompt was filled for `project`'s first lead at `at`: its grace starts (B9). */
  started(project: ProjectKey, at: number): void;
  /**
   * Tab `from` was resumed as session `to` (its key `key`): every lead link to it follows, marked
   * `loaded` (E2E run 2: a Resume took a new id and key, and the link was lost).
   */
  resumed(from: number, to: number, key?: string): void;
  /** Not now, or Never for this (`never`). */
  dismiss(project: ProjectKey, id: string, never: boolean): void;
  connect(send: ((m: CosClientMsg) => void) | null, features: readonly string[]): void;
  take(m: CosMsg): void;
}

export interface CosSources {
  /** The tabs, with their session keys: a lead link is found again by its key. */
  sessions?: ReadonlySignal<readonly { id: number; key?: string }[]>;
  /** A `cos` read in `root` (a lead's worktree; null: in the project itself). */
  onRoot?: (project: ProjectKey, root: string | null) => void;
  /** A lead of `project` was resumed: where it reads is re-read (E2E run 4). */
  onResumed?: (project: ProjectKey) => void;
}

export function createCos(clock: () => number = Date.now, src: CosSources = {}): Cos {
  const on = signal(false);
  const byProject = signal<ReadonlyMap<ProjectKey, Record<string, unknown>>>(new Map());
  const now = signal(clock());
  let send: ((m: CosClientMsg) => void) | null = null;
  /** Open views per project, and the folder each watches. */
  const views = new Map<ProjectKey, { n: number; folder: string }>();
  const leadTabs = new Map<ProjectKey, readonly CosLeadTab[]>();
  try {
    const kept = JSON.parse(localStorage.getItem(LEADS_KEY) ?? '{}') as Record<string, { lead: string; key: string }[]>;
    for (const [k, ls] of Object.entries(kept)) if (Array.isArray(ls)) leadTabs.set(k, ls.filter((l) => typeof l?.lead === 'string' && typeof l.key === 'string').map((l) => ({ lead: l.lead, key: l.key, session_id: 0 })));
  } catch {
    /* none kept */
  }
  const keep = (): void => {
    try {
      const out: Record<string, { lead: string; key: string }[]> = {};
      for (const [k, ls] of leadTabs) out[k] = ls.filter((l) => l.key).map((l) => ({ lead: l.lead, key: l.key! }));
      localStorage.setItem(LEADS_KEY, JSON.stringify(out));
    } catch {
      /* kept for this window only */
    }
  };
  const watch = (k: ProjectKey, folder: string): void => {
    const leads = (leadTabs.get(k) ?? []).filter((l) => l.session_id > 0);
    if (send && on.peek()) send({ type: 'watch_cos', project: folder, ...(leads.length ? { leads: leads.map(({ lead, session_id }) => ({ lead, session_id })) } : {}) });
  };
  // A lead link follows its session's key: after a supervisor restart its tab has another id.
  if (src.sessions)
    effect(() => {
      const ids = new Map(src.sessions!.value.filter((s) => s.key).map((s) => [s.key!, s.id]));
      for (const [k, ls] of leadTabs) {
        const moved = ls.map((l) => (l.key && ids.has(l.key) && ids.get(l.key) !== l.session_id ? { ...l, session_id: ids.get(l.key)! } : l));
        if (moved.some((l, i) => l !== ls[i])) {
          leadTabs.set(k, moved);
          const v = views.get(k);
          if (v) watch(k, v.folder);
        }
      }
    });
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
      keep();
      const v = views.get(project);
      if (v) watch(project, v.folder); // sent again, it replaces `leads`
    },
    // A link not found again yet (its key unseen since a restart) names no tab.
    leads: (project) => (leadTabs.get(project) ?? []).filter((l) => l.session_id > 0),
    started(project, at) {
      const ls = leadTabs.get(project);
      if (ls?.[0]) leadTabs.set(project, [{ ...ls[0], since: at }, ...ls.slice(1)]);
    },
    resumed(from, to, key) {
      for (const [k, ls] of leadTabs) {
        if (!ls.some((l) => l.session_id === from)) continue;
        src.onResumed?.(k);
        leadTabs.set(k, ls.map((l) => (l.session_id === from ? { ...l, session_id: to, loaded: clock(), ...(key ? { key } : {}) } : l)));
        const v = views.get(k);
        if (v) watch(k, v.folder);
      }
      keep();
    },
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
      src.onRoot?.(key, typeof m.cos.root === 'string' ? m.cos.root : null);
      batch(() => {
        byProject.value = new Map(byProject.peek()).set(key, m.cos);
        now.value = clock();
      });
    },
  };
}
