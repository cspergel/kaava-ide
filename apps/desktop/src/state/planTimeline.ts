// The Build Map's timeline, pure (the controller plan, M2.6; MC18): the plan's history on real
// time, part of the Build Map's chunk. What the supervisor sends is checked here, whole or not at
// all, and the strip's events and the scrub's version are made from it.
//
// - **Events:** ◇ a plan version (seen by Kaava, or from the plan file's git history), ● a task's
//   completion (the first version in which it reads done), | a commit naming a task id, ○ a build
//   or test run the Spy saw, ✓ an owner tab's review approved. Folded into SLOTS on real time as
//   the session strip's are (state/timeline.ts `slots`).
// - **Scrubbing:** the version at or before the cursor's time; the board is that version's plan
//   with the evidence of before then (`pastCommits`). Nothing here asks for anything: the board
//   asks for a version once (plans.ts) and keeps it.
import type { TaskCommits } from './buildmap';

export type PKind = 'version' | 'done' | 'commit' | 'check' | 'review';

export interface PEvent {
  at: number;
  kind: PKind;
  /** The words of its glyph's title and the slider's value. */
  label: string;
}

export interface Version {
  at: number;
  source: 'seen' | 'git_history';
  rev?: string;
  done: string[];
}

export interface History {
  versions: Version[];
  skipped: number;
  more: boolean;
}

/** The most glyphs the strip draws (the plan: at most 120 slots on real time). */
export const SLOTS_MAX = 120;

export const P_GLYPH: Record<PKind, string> = { version: '◇', done: '●', commit: '|', check: '○', review: '✓' };
/** Which of two events' glyphs a crowded slot shows (the higher first). */
export const P_RANK: Record<PKind, number> = { done: 5, version: 4, review: 3, check: 2, commit: 1 };

type Obj = Record<string, unknown>;
const isObj = (v: unknown): v is Obj => typeof v === 'object' && v !== null && !Array.isArray(v);
const isTime = (v: unknown): v is number => Number.isSafeInteger(v) && (v as number) >= 0;

/** A `plan_history`'s versions, checked whole (null: any is not what it says). */
export function checkHistory(m: { versions: unknown[]; skipped?: unknown; more?: unknown }): History | null {
  const ok = (v: unknown): v is Version =>
    isObj(v) && isTime(v.at) && (v.source === 'seen' || v.source === 'git_history') && (v.rev === undefined || typeof v.rev === 'string') && (v.done === undefined || (Array.isArray(v.done) && v.done.every((d) => typeof d === 'string')));
  if (!m.versions.every(ok) || !(m.skipped === undefined || isTime(m.skipped)) || !(m.more === undefined || typeof m.more === 'boolean')) return null;
  return { versions: (m.versions as Version[]).map((v) => ({ ...v, done: v.done ?? [] })), skipped: (m.skipped as number | undefined) ?? 0, more: m.more === true };
}

/** `plan.changed`, checked (entries of the wrong kind left out). */
export function checkSince(raw: unknown): Map<string, number> {
  const out = new Map<string, number>();
  if (Array.isArray(raw)) for (const c of raw) if (isObj(c) && typeof c.task === 'string' && isTime(c.at)) out.set(c.task, c.at);
  return out;
}

export interface Sources {
  history: History | null;
  /** The versions seen now (`plan.versions`): those newer than the history are versions too. */
  seen: readonly number[];
  commits: readonly TaskCommits[];
  checks: readonly { at: number; label: string }[];
  reviews: readonly { at: number; label: string }[];
  clock: (at: number) => string;
}

/** The strip's events, oldest first. Only what was read: a commit with no time is no event. */
export function planEvents(s: Sources): PEvent[] {
  const out: PEvent[] = [];
  const versions = s.history?.versions ?? [];
  for (const v of versions) {
    out.push({ at: v.at, kind: 'version', label: `${v.source === 'git_history' ? 'Plan in git' : 'Plan version'} ${s.clock(v.at)}` });
    for (const id of v.done) out.push({ at: v.at, kind: 'done', label: `${id} done` });
  }
  const last = versions.length ? versions[versions.length - 1].at : -1;
  for (const at of s.seen) if (at > last) out.push({ at, kind: 'version', label: `Plan version ${s.clock(at)}` });
  const hashes = new Set<string>();
  for (const t of s.commits) {
    for (const c of t.commits) {
      if (c.at === undefined || hashes.has(c.hash)) continue;
      hashes.add(c.hash);
      out.push({ at: c.at, kind: 'commit', label: `Commit ${c.hash.slice(0, 7)} ${c.subject}` });
    }
  }
  for (const c of s.checks) out.push({ at: c.at, kind: 'check', label: c.label });
  for (const r of s.reviews) out.push({ at: r.at, kind: 'review', label: r.label });
  return out.sort((a, b) => a.at - b.at || P_RANK[b.kind] - P_RANK[a.kind]);
}

/** The version the board shows at time `at`: the newest at or before it (none before the first). */
export function versionAt(versions: readonly { at: number; rev?: string }[], at: number): { at: number; rev?: string } | null {
  let best: { at: number; rev?: string } | null = null;
  for (const v of versions) if (v.at <= at && (!best || v.at >= best.at)) best = v;
  return best;
}

/** The versions to scrub through: the history's, and the seen ones newer than it. */
export function allVersions(history: History | null, seen: readonly number[]): { at: number; rev?: string }[] {
  const vs: { at: number; rev?: string }[] = (history?.versions ?? []).map((v) => (v.rev ? { at: v.at, rev: v.rev } : { at: v.at }));
  const last = vs.length ? vs[vs.length - 1].at : -1;
  for (const at of seen) if (at > last) vs.push({ at });
  return vs;
}

/** The commit evidence as of time `at`: the commits made by then (one with no time is left out). */
export function pastCommits(commits: readonly TaskCommits[], at: number): TaskCommits[] {
  return commits
    .map((t) => {
      const kept = t.commits.filter((c) => c.at !== undefined && c.at <= at);
      return { task: t.task, commits: kept, more: 0 };
    })
    .filter((t) => t.commits.length > 0);
}

/** The index of the event nearest time `at` (the strip's pointer). */
export function nearestAt(list: readonly PEvent[], at: number): number {
  let best = 0;
  for (let i = 1; i < list.length; i++) if (Math.abs(list[i].at - at) < Math.abs(list[best].at - at)) best = i;
  return list.length ? best : -1;
}
