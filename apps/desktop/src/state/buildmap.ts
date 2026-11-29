// The Build Map's board, pure (the controller plan, M1.6; DESIGN §7d, MC10): a checked plan, the
// project's sessions and their states, the commit evidence and the event clock in; the board's
// columns and cards out. Imported only by the Build Map's chunk (ui/BuildMap.tsx).
//
// - **Checked whole** (`checkPlan`): any field of the wrong kind refuses the plan; the board keeps
//   what it showed (C8's "never a half-parsed board", on this side too).
// - **Honest:** counts of real things, never a percentage or a bar; a task's state is the plan's,
//   with its evidence beside it (its owner tab's state, the commits naming it). Nothing is ever
//   called "verified": evidence is shown, not judged.
// - **Stale** (MC10, decided at 10 minutes): a task the plan says is Working whose owner tab has
//   been idle or ended for 10 minutes or more by the event clock, "Working? · S02 idle since
//   14:02". Computed here when the board is drawn (an event, or the map opening), never ticked.
import type { SessionId } from '../protocol';
import type { SessionFacts } from './store';
import type { SessionState, SessionView } from './status';

/** `reopened` and `cancelled`: a change request's (docs/plans/2026-11-29-change-requests-and-mockups.md, §3.1). */
export type TaskState = 'not_started' | 'working' | 'needs_you' | 'in_review' | 'done' | 'failed' | 'reopened' | 'cancelled' | 'unknown';
const STATES: readonly TaskState[] = ['not_started', 'working', 'needs_you', 'in_review', 'done', 'failed', 'reopened', 'cancelled', 'unknown'];

export interface Phase {
  id: string;
  name: string;
  goal?: string;
}
export interface Task {
  id: string;
  phase: string;
  name: string;
  does?: string;
  fits?: string;
  state: TaskState;
  owner?: string;
  after: string[];
}
export interface Revision {
  at?: string;
  by?: string;
  summary?: string;
  reason?: string;
}
export interface Plan {
  title?: string;
  phases: Phase[];
  tasks: Task[];
  revisions: Revision[];
  dropped: number;
}
export interface TaskCommits {
  task: string;
  /** `at`: the commit's time (M2.6), when the supervisor sends it. */
  commits: { hash: string; subject: string; at?: number }[];
  more: number;
}

/** MC10's stale line: an owner idle or ended this long. */
export const STALE_MS = 10 * 60 * 1000;

const isObj = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const str = (v: unknown): v is string => typeof v === 'string';
const optStr = (v: unknown): boolean => v === undefined || str(v);
const strList = (v: unknown): v is string[] => Array.isArray(v) && v.every(str);
const count = (v: unknown): boolean => v === undefined || (typeof v === 'number' && Number.isInteger(v) && v >= 0);

/** The supervisor's plan, checked field by field; null if any is not what it says. */
export function checkPlan(raw: unknown): Plan | null {
  if (!isObj(raw) || !optStr(raw.title) || !Array.isArray(raw.phases) || !Array.isArray(raw.tasks) || !(raw.revisions === undefined || Array.isArray(raw.revisions)) || !count(raw.dropped)) return null;
  const phaseOk = (p: unknown): p is Phase => isObj(p) && str(p.id) && str(p.name) && optStr(p.goal);
  const taskOk = (t: unknown): t is Task =>
    isObj(t) && str(t.id) && str(t.phase) && str(t.name) && optStr(t.does) && optStr(t.fits) && optStr(t.owner) && STATES.includes(t.state as TaskState) && (t.after === undefined || strList(t.after));
  const revOk = (r: unknown): r is Revision => isObj(r) && optStr(r.at) && optStr(r.by) && optStr(r.summary) && optStr(r.reason);
  const revisions = (raw.revisions ?? []) as unknown[];
  if (!raw.phases.every(phaseOk) || !raw.tasks.every(taskOk) || !revisions.every(revOk)) return null;
  return {
    ...(raw.title !== undefined ? { title: raw.title as string } : {}),
    phases: raw.phases,
    tasks: (raw.tasks as Task[]).map((t) => ({ ...t, after: t.after ?? [] })),
    revisions: revisions as Revision[],
    dropped: (raw.dropped as number | undefined) ?? 0,
  };
}

/** The commit evidence, checked (entries of the wrong kind left out). */
export function checkCommits(raw: unknown): TaskCommits[] {
  if (!Array.isArray(raw)) return [];
  return raw
    .filter((c): c is Record<string, unknown> => isObj(c) && str(c.task) && Array.isArray(c.commits) && count(c.more))
    .map((c) => ({ task: c.task as string, commits: (c.commits as unknown[]).filter((x): x is { hash: string; subject: string; at?: number } => isObj(x) && str(x.hash) && str(x.subject) && count(x.at)), more: (c.more as number | undefined) ?? 0 }));
}

export const STATE_WORD: Record<TaskState, string> = {
  not_started: 'Not started', working: 'Working', needs_you: 'Needs you', in_review: 'In review', done: 'Done', failed: 'Failed', reopened: 'Reopened', cancelled: 'Cancelled', unknown: 'unknown',
};
/** The status vocabulary's glyph for a task's state. */
export const STATE_GLYPH: Record<TaskState, SessionState> = {
  not_started: 'idle', working: 'working', needs_you: 'needsYou', in_review: 'done', done: 'done', failed: 'failed', reopened: 'idle', cancelled: 'idle', unknown: 'idle',
};

export interface Owner {
  /** As the plan names it ("S02", a subagent's name). */
  text: string;
  /** The tab it names in this project, if it is one. */
  session?: SessionId;
  chip?: number;
  /** That tab's state word now ("Idle", "Working"), or "ended". */
  now?: string;
}

export interface Card {
  id: string;
  name: string;
  state: TaskState;
  word: string;
  glyph: SessionState;
  does?: string;
  fits?: string;
  owner?: Owner;
  after: string[];
  /** The tasks that wait on this one. */
  unblocks: string[];
  /** The evidence beside the state: the owner's state, the commits naming it. */
  evidence: string[];
  commits: { hash: string; subject: string }[];
  moreCommits: number;
  /** MC10's mark, when the plan and the evidence disagree for long. */
  stale?: string;
}

export interface Column {
  id: string;
  name: string;
  goal?: string;
  when: 'done' | 'now' | 'next' | 'later';
  /** "Phase 2 · NOW · 6 of 10". */
  label: string;
  done: number;
  total: number;
  cards: Card[];
}

export interface Board {
  title?: string;
  /** "Phase 2 of 4 · Headless VT engine · Task 6 of 10 done" (none: no phase). */
  chip: string | null;
  columns: Column[];
  dropped: number;
  tasks: number;
}

export interface Ctx {
  /** The project's sessions (the owner names resolve to them). */
  sessions: readonly SessionFacts[];
  states: ReadonlyMap<SessionId, SessionView>;
  quiet: ReadonlyMap<SessionId, number>;
  commits: readonly TaskCommits[];
  /** The event clock (state/plans.ts). */
  now: number;
  clock: (at: number) => string;
  /** An owner tab's build and test runs seen, as evidence (state/buildmap-checks.ts). */
  checks?: (session: SessionId) => string[];
  // ---- M2.7 and M2.8 (the controller plan) ----
  /** Since when each task's state has been what it is (`plan.changed`). */
  since?: ReadonlyMap<string, number>;
  /** An owner tab's review mark (RV6). */
  mark?: (session: SessionId) => { reviewed_at?: number; unreviewed_since?: number } | undefined;
  /** An owner tab's permission mode in words (M2.9), if one is to be shown. */
  mode?: (session: SessionId) => string | null;
  /** The plan is Kaava's own plans (M2.8): a done task's only evidence is its As built note. */
  asBuilt?: boolean;
  /** The board as it stood at a past version (M2.6): no owner's state now, no checks, no stale mark. */
  past?: boolean;
}

/** The tab an owner names: "S02" (or "S2", "s02") is the project's terminal with chip 2. */
function ownerOf(text: string | undefined, ctx: Ctx): Owner | undefined {
  if (!text) return undefined;
  const m = /^S0*(\d+)$/i.exec(text.trim());
  const tab = m ? ctx.sessions.find((s) => s.chip === Number(m[1])) : undefined;
  if (!tab) return { text };
  const v = ctx.states.get(tab.id);
  return { text, session: tab.id, chip: tab.chip, now: !tab.alive ? 'ended' : (v?.word ?? 'unknown') };
}

export function boardView(plan: Plan, ctx: Ctx): Board {
  const commits = new Map(ctx.commits.map((c) => [c.task, c]));
  const unblocks = new Map<string, string[]>();
  for (const t of plan.tasks) for (const a of t.after) unblocks.set(a, [...(unblocks.get(a) ?? []), t.id]);
  const card = (t: Task): Card => {
    const owner = ownerOf(t.owner, ctx);
    const c = commits.get(t.id);
    const evidence: string[] = [];
    const tab = ctx.past ? undefined : owner?.session;
    if (tab !== undefined) {
      const pm = ctx.mode?.(tab);
      evidence.push(`S${String(owner!.chip).padStart(2, '0')} ${owner!.now}${pm ? ` · ${pm}` : ''}`);
    } else if (owner && owner.session === undefined) evidence.push(`${owner.text}: not a tab of this project`);
    if (tab !== undefined && ctx.checks) evidence.push(...ctx.checks(tab));
    if (ctx.asBuilt && t.state === 'done') evidence.push('As built note found');
    // RV6: the owner tab's Approve after the task's state last changed, and no work since.
    const m = tab !== undefined ? ctx.mark?.(tab) : undefined;
    const since = ctx.since?.get(t.id);
    if (m?.reviewed_at !== undefined && m.unreviewed_since === undefined && since !== undefined && m.reviewed_at > since) evidence.push('Reviewed in Kaava');
    if (c && c.commits.length > 0) evidence.push(`${c.commits.length + c.more} commit${c.commits.length + c.more === 1 ? '' : 's'} name it`);
    let stale: string | undefined;
    if (t.state === 'working' && tab !== undefined && owner?.session !== undefined) {
      const tab = ctx.sessions.find((s) => s.id === owner.session)!;
      const since = ctx.quiet.get(owner.session);
      const idle = !tab.alive || ctx.states.get(owner.session)?.state !== 'working';
      if (idle && since !== undefined && ctx.now - since >= STALE_MS) {
        stale = `Working? · S${String(owner.chip).padStart(2, '0')} ${tab.alive ? 'idle' : 'ended'} since ${ctx.clock(since)}`;
      }
    }
    return {
      id: t.id, name: t.name, state: t.state, word: STATE_WORD[t.state], glyph: STATE_GLYPH[t.state],
      ...(t.does ? { does: t.does } : {}), ...(t.fits ? { fits: t.fits } : {}), ...(owner ? { owner } : {}),
      after: t.after, unblocks: unblocks.get(t.id) ?? [], evidence, commits: c?.commits ?? [], moreCommits: c?.more ?? 0,
      ...(stale ? { stale } : {}),
    };
  };
  // The plan's phases in its order, then any phase its tasks name that it does not list.
  const phases: Phase[] = [...plan.phases];
  for (const t of plan.tasks) if (!phases.some((p) => p.id === t.phase)) phases.push({ id: t.phase, name: `Phase ${t.phase} (not in the plan's list)` });
  const groups = phases.map((p) => ({ p, tasks: plan.tasks.filter((t) => t.phase === p.id) }));
  // A cancelled task counts in neither a phase's done nor its total (§3.1: "6 of 9 · 1 cancelled").
  const live = (ts: Task[]): Task[] => ts.filter((t) => t.state !== 'cancelled');
  const allDone = (ts: Task[]): boolean => live(ts).length > 0 && live(ts).every((t) => t.state === 'done');
  let nowAt = groups.findIndex((g) => !allDone(g.tasks));
  if (nowAt < 0) nowAt = groups.length; // every phase done: none is now
  const columns: Column[] = groups.map((g, i) => {
    const done = g.tasks.filter((t) => t.state === 'done').length;
    const total = live(g.tasks).length;
    const gone = g.tasks.length - total;
    const when: Column['when'] = i < nowAt ? 'done' : i === nowAt ? 'now' : i === nowAt + 1 ? 'next' : 'later';
    const tag = { done: '✓', now: 'NOW', next: 'Next', later: 'Later' }[when];
    return { id: g.p.id, name: g.p.name, ...(g.p.goal ? { goal: g.p.goal } : {}), when, label: `Phase ${g.p.id} · ${tag} · ${done} of ${total}${gone ? ` · ${gone} cancelled` : ''}`, done, total, cards: g.tasks.map(card) };
  });
  const chipCol = columns[Math.min(nowAt, columns.length - 1)];
  const chip = chipCol ? `Phase ${Math.min(nowAt, columns.length - 1) + 1} of ${columns.length} · ${chipCol.name} · Task ${chipCol.done} of ${chipCol.total} done` : null;
  return { ...(plan.title ? { title: plan.title } : {}), chip, columns, dropped: plan.dropped, tasks: plan.tasks.length };
}

/** What changed between two versions of a plan: tasks added, removed, renamed, or moved on. */
export function planChanges(older: Plan, newer: Plan): string[] {
  const before = new Map(older.tasks.map((t) => [t.id, t]));
  const after = new Map(newer.tasks.map((t) => [t.id, t]));
  const out: string[] = [];
  for (const t of newer.tasks) {
    const o = before.get(t.id);
    if (!o) out.push(`${t.id} added: ${t.name}`);
    else {
      if (o.state !== t.state) out.push(`${t.id} ${STATE_WORD[o.state]} → ${STATE_WORD[t.state]}`);
      if (o.name !== t.name) out.push(`${t.id} renamed: ${t.name}`);
      if (o.phase !== t.phase) out.push(`${t.id} moved to phase ${t.phase}`);
    }
  }
  for (const t of older.tasks) if (!after.has(t.id)) out.push(`${t.id} removed: ${t.name}`);
  return out;
}

/** The cards that change between two boards (the one-time highlight on changed cards). */
export function changedCards(older: Plan | null, newer: Plan): Set<string> {
  if (!older) return new Set();
  const before = new Map(older.tasks.map((t) => [t.id, JSON.stringify(t)]));
  return new Set(newer.tasks.filter((t) => before.get(t.id) !== JSON.stringify(t)).map((t) => t.id));
}
