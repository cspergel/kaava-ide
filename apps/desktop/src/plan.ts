// The Build Map's messages (FEATURE_PLAN; crates/kaava-ipc/src/plan.rs, the controller plan's
// M1.5): the types, the envelope's parser, the builders, and the header chip's words. In a file of
// its own so the other lanes' protocol additions don't collide (as compose.ts).
//
// Rules (crates/kaava-supervisor/src/plan_watch.rs):
// - `watch_plan` (only if `welcome.features` lists FEATURE_PLAN) watches a project folder's plan
//   file (`docs/BUILD-PLAN.md`, else `docs/BUILD-PLAN.json`), read-only; `plan` comes once it is
//   read and again at each change. `plan.plan` is the last good plan: kept while `error` says why
//   the file can't be read now. `versions`: the times of the versions kept, oldest first.
// - `plan_version` asks for one of them; `plan_version` answers (no `plan`: not kept any more).
// - The plan itself is checked whole by the Build Map's chunk (state/buildmap.ts `checkPlan`); the
//   main bundle checks only the envelope, and reads the counts for the header chip.

export const FEATURE_PLAN = 'plan';

export type TaskState = 'not_started' | 'working' | 'needs_you' | 'in_review' | 'done' | 'failed' | 'unknown';

export interface PlanMsg {
  type: 'plan';
  path: string;
  file?: string;
  /** Unchecked: state/buildmap.ts `checkPlan` reads it whole or not at all. */
  plan?: Record<string, unknown>;
  error?: { line?: number; message: string };
  seen_at?: number;
  versions: number[];
  commits?: unknown[];
  /** M2 (unchecked here; the Build Map's chunk reads them): `source`, `changed`. */
  source?: string;
  changed?: unknown[];
  /** The Chief of Staff's v2 frontier (unchecked here; state/frontier.ts reads it). */
  frontier?: unknown;
  /** Client-only: the last plan kept while a resumed lead's folder is re-read (state/plans.ts `hold`). */
  rereading?: boolean;
}

export interface PlanVersionMsg {
  type: 'plan_version';
  path: string;
  at: number;
  plan?: Record<string, unknown>;
  rev?: string;
}

// ---- The Build Map's timeline, evidence and source (the controller plan, M2.6-M2.8) ----
export const FEATURE_PLAN_HISTORY = 'plan_history';
export const FEATURE_PLAN_FILES = 'plan_files';
export const FEATURE_PLAN_SOURCE = 'plan_source';
/** `plan_history`'s answer and `plan_task_files`'s: envelopes only (the chunk checks the rest). */
export type PlanHistoryMsg = { type: 'plan_history'; path: string; versions: unknown[]; skipped?: number; more?: boolean };
export type PlanFilesMsg = { type: 'plan_task_files'; path: string; task: string; files: unknown[]; commits: number; more?: number; unread?: number };

// ---- A project folder's planning files (planning presets for an existing project) ----
export const FEATURE_PLAN_SURVEY = 'plan_survey';
/** `plan_survey`'s answer: names and sizes only (a README's roadmap heading as `section`). */
export interface PlanSurveyMsg {
  type: 'plan_survey';
  path: string;
  existing: boolean;
  history: boolean;
  files: { path: string; bytes: number; section?: string }[];
  more?: number;
  kaava_plans?: boolean;
}

export type PlanServerMsg = PlanMsg | PlanVersionMsg | PlanHistoryMsg | PlanFilesMsg | PlanSurveyMsg;

export type PlanClientMsg =
  | { type: 'watch_plan'; path: string }
  | { type: 'unwatch_plan'; path: string }
  | { type: 'plan_version'; path: string; at: number; rev?: string }
  | { type: 'plan_history'; path: string }
  | { type: 'plan_task_files'; path: string; task: string }
  | { type: 'set_plan_source'; path: string; source: 'build_plan' | 'kaava_plans' }
  | { type: 'plan_survey'; path: string };

export const planMsg = {
  watch: (path: string): PlanClientMsg => ({ type: 'watch_plan', path }),
  unwatch: (path: string): PlanClientMsg => ({ type: 'unwatch_plan', path }),
  version: (path: string, at: number, rev?: string): PlanClientMsg => ({ type: 'plan_version', path, at, ...(rev ? { rev } : {}) }),
  history: (path: string): PlanClientMsg => ({ type: 'plan_history', path }),
  files: (path: string, task: string): PlanClientMsg => ({ type: 'plan_task_files', path, task }),
  source: (path: string, source: 'build_plan' | 'kaava_plans'): PlanClientMsg => ({ type: 'set_plan_source', path, source }),
  survey: (path: string): PlanClientMsg => ({ type: 'plan_survey', path }),
};

const isTime = (v: unknown): v is number => typeof v === 'number' && Number.isInteger(v) && v >= 0;
const isObj = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);

/** A `plan` or `plan_version`, its envelope checked (null: not exactly one). */
export function parsePlanMsg(m: Record<string, unknown>): PlanServerMsg | null {
  if (typeof m.path !== 'string' || (m.plan !== undefined && !isObj(m.plan))) return null;
  if (m.type === 'plan_version') return isTime(m.at) && (m.rev === undefined || typeof m.rev === 'string') ? (m as unknown as PlanVersionMsg) : null;
  if (m.type === 'plan_history') return Array.isArray(m.versions) ? (m as unknown as PlanHistoryMsg) : null;
  if (m.type === 'plan_survey')
    return typeof m.existing === 'boolean' && typeof m.history === 'boolean' && Array.isArray(m.files) && m.files.every((f) => isObj(f) && typeof f.path === 'string' && isTime(f.bytes)) ? (m as unknown as PlanSurveyMsg) : null;
  if (m.type === 'plan_task_files') return typeof m.task === 'string' && Array.isArray(m.files) && isTime(m.commits) ? (m as unknown as PlanFilesMsg) : null;
  const errorOk = m.error === undefined || (isObj(m.error) && typeof m.error.message === 'string' && (m.error.line === undefined || isTime(m.error.line)));
  return Array.isArray(m.versions) && m.versions.every(isTime) && errorOk && (m.file === undefined || typeof m.file === 'string') &&
    (m.seen_at === undefined || isTime(m.seen_at)) && (m.commits === undefined || Array.isArray(m.commits)) && (m.changed === undefined || Array.isArray(m.changed))
    ? (m as unknown as PlanMsg)
    : null;
}

/** The header chip's facts from a raw plan: the phase now (the first not all done) and its tasks. */
export interface ChipFacts {
  phase: number;
  phases: number;
  name: string;
  done: number;
  tasks: number;
}

/** Counts of real things only (DESIGN principle 9): none when the plan names no phase. */
export function chipFacts(plan: Record<string, unknown> | undefined): ChipFacts | null {
  const phases = Array.isArray(plan?.phases) ? (plan.phases as unknown[]).filter(isObj) : [];
  const tasks = Array.isArray(plan?.tasks) ? (plan.tasks as unknown[]).filter(isObj) : [];
  if (phases.length === 0) return null;
  // A cancelled task (a change request's) counts in neither the done nor the total.
  const of = (id: unknown) => tasks.filter((t) => t.phase === id && t.state !== 'cancelled');
  let at = phases.findIndex((p) => {
    const ts = of(p.id);
    return ts.length === 0 || ts.some((t) => t.state !== 'done');
  });
  if (at < 0) at = phases.length - 1;
  const ts = of(phases[at].id);
  return { phase: at + 1, phases: phases.length, name: typeof phases[at].name === 'string' ? (phases[at].name as string) : '', done: ts.filter((t) => t.state === 'done').length, tasks: ts.length };
}

/** "Phase 2/4 · 6/10" (short: the header chip). */
export const chipWords = (f: ChipFacts): string => `Phase ${f.phase}/${f.phases} · ${f.done}/${f.tasks}`;
