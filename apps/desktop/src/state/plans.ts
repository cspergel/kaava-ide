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
import { FEATURE_PLAN, FEATURE_PLAN_SURVEY, planMsg, type PlanClientMsg, type PlanFilesMsg, type PlanHistoryMsg, type PlanMsg, type PlanServerMsg, type PlanSurveyMsg } from '../plan';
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
  /** Older versions asked for (`plan_version`), by `${project}@${at}` (a git one: `#${rev}` after); null: not kept. */
  versions: Signal<ReadonlyMap<string, Record<string, unknown> | null>>;
  // ---- M2 (the controller plan, M2.6-M2.8): the timeline's history, a task's files, the source ----
  /** The supervisor's features (this connection's). */
  features: Signal<readonly string[]>;
  /** Each project's `plan_history`, once asked for. */
  histories: Signal<ReadonlyMap<ProjectKey, PlanHistoryMsg>>;
  /** Each task's `plan_task_files`, by `${project}@${task}`. */
  files: Signal<ReadonlyMap<string, PlanFilesMsg>>;
  /** Asks for a project's history once per `newest` seen version (a new version: asked again, the git part read once by the supervisor). */
  askHistory(project: ProjectKey, newest?: number): void;
  /** Asks for a task's files once per count of its commits (`n`). */
  askFiles(project: ProjectKey, task: string, n?: number): void;
  setSource(project: ProjectKey, source: 'build_plan' | 'kaava_plans'): void;
  /** Each project's `plan_survey` (its planning files; planning presets for an existing project). */
  surveys: Signal<ReadonlyMap<ProjectKey, PlanSurveyMsg>>;
  /** Asks for a watched project's survey: once per connection, and again after a board opens. */
  askSurvey(project: ProjectKey): void;
  connect(send: ((m: PlanClientMsg) => void) | null, features: readonly string[]): void;
  /** The shown projects now: each with a folder is watched, the others are let go. */
  sync(projects: readonly ProjectInfo[]): void;
  /**
   * More folders to watch beside the shown projects' (a project binder's other folders, the binders
   * plan PB13: Mission Control's sub-lines), each by its folder's key; binders/Binders.ts sets them.
   */
  more(folders: readonly ProjectInfo[]): void;
  /**
   * Mission Control's wider view (the controller plan, M3.3): the other projects Kaava has opened
   * (the recent folders), watched only while it is open; ui/MissionControl.tsx sets them, and [] on close.
   */
  wide(folders: readonly ProjectInfo[]): void;
  /**
   * Project `project`'s plan is read in `folder` from now on (null: its own folder again): a Chief
   * of Staff lead writes it in its own worktree (the E2E fixes, B2; state/cos.ts `onRoot`).
   */
  redirect(project: ProjectKey, folder: string | null): void;
  /**
   * A lead of `project` was resumed (E2E run 4): until where it reads is said again, a "no plan" keeps
   * the last plan, marked `rereading`, rather than flash "No plan" while the lead's root is re-read.
   */
  hold(project: ProjectKey): void;
  take(m: PlanServerMsg): void;
  /** Asks for version `at` of a project's plan (once; `rev`: a git version). */
  askVersion(project: ProjectKey, at: number, rev?: string): void;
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
  const features = signal<readonly string[]>([]);
  const histories = signal<ReadonlyMap<ProjectKey, PlanHistoryMsg>>(new Map());
  const files = signal<ReadonlyMap<string, PlanFilesMsg>>(new Map());
  const surveys = signal<ReadonlyMap<ProjectKey, PlanSurveyMsg>>(new Map());
  /** Asks `m` of folder `project`'s supervisor once per connection (`id`). */
  const once = (id: string, project: ProjectKey, m: (folder: string) => PlanClientMsg): void => {
    const folder = watched.get(project);
    if (!folder || !send || asked.has(id)) return;
    asked.add(id);
    send(m(folder));
  };
  let send: ((m: PlanClientMsg) => void) | null = null;
  /** Watched folders, by project. */
  const watched = new Map<ProjectKey, string>();
  let wanted: readonly ProjectInfo[] = [];
  let others: readonly ProjectInfo[] = [];
  let wider: readonly ProjectInfo[] = [];
  const asked = new Set<string>();
  /** Projects whose plan is read elsewhere (a lead's worktree), by project. */
  const redirects = new Map<ProjectKey, string>();
  /** Projects held by `hold`; true once where they read was said again (the next plan decides). */
  const held = new Map<ProjectKey, boolean>();
  /** A board opened surveys its projects again (a planning file made since is named). */
  const resurvey = (): void => {
    for (const id of [...asked]) if (id.startsWith('survey:')) asked.delete(id);
  };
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
    if (on.peek() && send) for (const p of [...wanted, ...others, ...wider]) if (p.folder) want.set(p.key, redirects.get(p.key) ?? p.folder);
    for (const [k, folder] of watched) {
      if (want.get(k) !== folder) {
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
    features,
    histories,
    files,
    surveys,
    connect(fn, feats) {
      send = fn;
      on.value = fn !== null && feats.includes(FEATURE_PLAN);
      // A new connection watches nothing yet, and has been asked nothing.
      watched.clear();
      asked.clear();
      batch(() => {
        features.value = fn ? feats : [];
        histories.value = new Map();
        files.value = new Map();
        surveys.value = new Map();
      });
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
    wide(folders) {
      wider = folders;
      apply();
    },
    hold(project) {
      held.set(project, false);
    },
    redirect(project, folder) {
      if (held.has(project)) held.set(project, true);
      if ((redirects.get(project) ?? null) === folder) return;
      if (folder) redirects.set(project, folder);
      else redirects.delete(project);
      apply();
    },
    take(m) {
      // The project watching that folder: a project binder's key is not its folder's (binders/model.ts).
      let key = folderKey(m.path);
      for (const [k, f] of watched) if (folderKey(f) === key) key = k;
      if (m.type === 'plan_version') {
        const v = new Map(versions.peek());
        const id = `${key}@${m.at}${m.rev ? `#${m.rev}` : ''}`;
        v.delete(id);
        v.set(id, m.plan ?? null);
        // A scrub keeps the versions it saw, 40 at most (one let go may be asked for again).
        for (const old of v.keys()) {
          if (v.size <= 40) break;
          v.delete(old);
          asked.delete(old);
        }
        versions.value = v;
        return;
      }
      if (m.type === 'plan_history') {
        if (watched.has(key)) histories.value = new Map(histories.peek()).set(key, m);
        return;
      }
      if (m.type === 'plan_task_files') {
        if (watched.has(key)) files.value = new Map(files.peek()).set(`${key}@${m.task}`, m);
        return;
      }
      if (m.type === 'plan_survey') {
        if (watched.has(key)) surveys.value = new Map(surveys.peek()).set(key, m);
        return;
      }
      if (!watched.has(key)) return; // a project let go meanwhile
      const b = new Map(byProject.peek());
      const was = b.get(key);
      const h = held.get(key);
      if (m.plan || h) held.delete(key);
      else if (h === false && !m.error && was?.plan) m = { ...was, rereading: true };
      b.set(key, m);
      // One event, one render.
      batch(() => {
        byProject.value = b;
        now.value = clock();
      });
    },
    askVersion(project, at, rev) {
      once(`${project}@${at}${rev ? `#${rev}` : ''}`, project, (f) => planMsg.version(f, at, rev));
    },
    askHistory(project, newest = 0) {
      once(`history:${project}#${newest}`, project, planMsg.history);
    },
    askFiles(project, task, n = 0) {
      once(`files:${project}@${task}#${n}`, project, (f) => planMsg.files(f, task));
    },
    setSource(project, source) {
      const folder = watched.get(project);
      if (!folder || !send) return;
      // The history and the files were of the other source: asked for again when shown.
      for (const id of [...asked]) if (id.startsWith(`history:${project}#`) || id.startsWith(`files:${project}@`)) asked.delete(id);
      histories.value = new Map([...histories.peek()].filter(([k]) => k !== project));
      send(planMsg.source(folder, source));
    },
    askSurvey(project) {
      if (features.peek().includes(FEATURE_PLAN_SURVEY)) once(`survey:${project}`, project, planMsg.survey);
    },
    openMap(project) {
      resurvey();
      batch(() => {
        now.value = clock();
        open.value = { view: 'map', project };
      });
    },
    openMission() {
      resurvey();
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
