// The Build Map's state in the main bundle (the controller plan, M1.6 and M1.7): each project's
// plan as the supervisor last sent it, which board is open, and the event clock the board's stale
// marks are computed against. Pure but for its signals: no DOM, and no timer (DESIGN principle 9,
// the plan's board rules: the board is redrawn only on events, and a stale mark is computed when an
// event comes or the map opens, never ticked).
//
// - **Watched:** every shown project with a folder, while the supervisor lists FEATURE_PLAN (`sync`
//   after each projects change; `connect` at each welcome and close).
// - **The clock (`now`):** the time of the last event that can change a mark: a plan message, a
//   session's state turning, the map opening. Nothing moves it otherwise.
// - **`quiet`:** when each session last stopped working (or ended), at that event's time: MC10's
//   "idle since 14:02".
import { batch, effect, signal, type ReadonlySignal, type Signal } from '@preact/signals';
import { FEATURE_PLAN, planMsg, type PlanClientMsg, type PlanMsg, type PlanServerMsg } from '../plan';
import type { SessionId } from '../protocol';
import { folderKey, type ProjectInfo, type ProjectKey } from './projects';
import type { SessionView } from './status';

export type BoardOpen = { view: 'map'; project: ProjectKey } | { view: 'mission' };

export interface Plans {
  /** The supervisor lists FEATURE_PLAN, and the link is open. */
  on: Signal<boolean>;
  /** Each watched project's last `plan`. */
  byProject: Signal<ReadonlyMap<ProjectKey, PlanMsg>>;
  /** The open board (the Build Map of a project, or Mission Control), or none. */
  open: Signal<BoardOpen | null>;
  /** The event clock (see the module notes). */
  now: Signal<number>;
  /** When each session last stopped working, by the event clock. */
  quiet: Signal<ReadonlyMap<SessionId, number>>;
  /** Older versions asked for (`plan_version`), by `${project}@${at}`; null: not kept. */
  versions: Signal<ReadonlyMap<string, Record<string, unknown> | null>>;
  connect(send: ((m: PlanClientMsg) => void) | null, features: readonly string[]): void;
  /** The shown projects now: each with a folder is watched, the others are let go. */
  sync(projects: readonly ProjectInfo[]): void;
  /**
   * More folders to watch beside the shown projects' (a project binder's other folders, the binders
   * plan PB13: Mission Control's sub-lines), each by its folder's key; binders/Binders.ts sets them.
   */
  more(folders: readonly ProjectInfo[]): void;
  take(m: PlanServerMsg): void;
  /** Asks for version `at` of a project's plan (once). */
  askVersion(project: ProjectKey, at: number): void;
  openMap(project: ProjectKey): void;
  openMission(): void;
  close(): void;
}

interface Sources {
  states: ReadonlySignal<ReadonlyMap<SessionId, SessionView>>;
  clock?: () => number;
}

export function createPlans(src: Sources): Plans {
  const clock = src.clock ?? Date.now;
  const on = signal(false);
  const byProject = signal<ReadonlyMap<ProjectKey, PlanMsg>>(new Map());
  const open = signal<BoardOpen | null>(null);
  const now = signal(clock());
  const quiet = signal<ReadonlyMap<SessionId, number>>(new Map());
  const versions = signal<ReadonlyMap<string, Record<string, unknown> | null>>(new Map());
  let send: ((m: PlanClientMsg) => void) | null = null;
  /** Watched folders, by project. */
  const watched = new Map<ProjectKey, string>();
  let wanted: readonly ProjectInfo[] = [];
  let others: readonly ProjectInfo[] = [];
  const asked = new Set<string>();
  // The states as last seen: a turn from working (or a first sight not working) marks quiet.
  const last = new Map<SessionId, string>();
  effect(() => {
    const states = src.states.value;
    let changed = false;
    const q = new Map(quiet.peek());
    for (const [id, v] of states) {
      const was = last.get(id);
      if (was === v.state) continue;
      last.set(id, v.state);
      changed = true;
      if (v.state === 'working') q.delete(id);
      else if (was === 'working' || was === undefined) q.set(id, clock());
    }
    if (changed) {
      const t = clock();
      batch(() => {
        quiet.value = q;
        now.value = t;
      });
    }
  });
  const apply = (): void => {
    const want = new Map<ProjectKey, string>();
    if (on.peek() && send) for (const p of [...wanted, ...others]) if (p.folder) want.set(p.key, p.folder);
    for (const [k, folder] of watched) {
      if (!want.has(k)) {
        if (send && on.peek()) send(planMsg.unwatch(folder));
        watched.delete(k);
      }
    }
    for (const [k, folder] of want) {
      if (!watched.has(k)) {
        send!(planMsg.watch(folder));
        watched.set(k, folder);
      }
    }
  };
  return {
    on,
    byProject,
    open,
    now,
    quiet,
    versions,
    connect(fn, features) {
      send = fn;
      on.value = fn !== null && features.includes(FEATURE_PLAN);
      // A new connection watches nothing yet.
      watched.clear();
      asked.clear();
      if (!on.peek()) byProject.value = new Map();
      apply();
    },
    sync(projects) {
      wanted = projects;
      apply();
    },
    more(folders) {
      others = folders;
      apply();
    },
    take(m) {
      // The project watching that folder: a project binder's key is not its folder's (binders/model.ts).
      let key = folderKey(m.path);
      for (const [k, f] of watched) if (folderKey(f) === key) key = k;
      if (m.type === 'plan_version') {
        const v = new Map(versions.peek());
        v.set(`${key}@${m.at}`, m.plan ?? null);
        versions.value = v;
        return;
      }
      if (!watched.has(key)) return; // a project let go meanwhile
      const b = new Map(byProject.peek());
      b.set(key, m);
      // One event, one render.
      batch(() => {
        byProject.value = b;
        now.value = clock();
      });
    },
    askVersion(project, at) {
      const folder = watched.get(project);
      const id = `${project}@${at}`;
      if (!folder || !send || asked.has(id)) return;
      asked.add(id);
      send(planMsg.version(folder, at));
    },
    openMap(project) {
      batch(() => {
        now.value = clock();
        open.value = { view: 'map', project };
      });
    },
    openMission() {
      batch(() => {
        now.value = clock();
        open.value = { view: 'mission' };
      });
    },
    close() {
      open.value = null;
    },
  };
}
