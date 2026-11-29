// The Build Map's Graph view, pure (docs/plans/2026-11-28-chief-of-staff-teams.md, §2.4; CS8): a
// v2 plan, the supervisor's frontier and the Chief of Staff's folder in; five columns, the leads'
// lines and each ticket's evidence out. The view model only: **the frontier is the supervisor's**
// (`plan.frontier`, so every client agrees); nothing here decides what is Ready. Imported only by the
// Graph view's chunk (ui/BuildMapGraph.tsx).
//
// - **Columns** (never merged): Ready (the frontier's `ready`), Running (`working`, `needs_you`, and
//   `failed` with its red mark and tries), Blocked (the frontier's `blocked`, naming what each waits
//   on; a cycle's tickets are here, never Ready), In review (`in_review`), Merged (`done`, with its
//   merge commit). A state this build doesn't know shows in Blocked as unknown, never Ready.
// - **Evidence beside each ticket** (MC10, honest): its lead's last report about it, its merge
//   confirmed (`Call::Ahead`: 0 ahead), its pack sections, its tries. A disagreement is a stale mark.
// - **Lateness** comes from state/cosView.ts `leadNow`, against the event clock: no timer.
// - **Change requests** (docs/plans/2026-11-29-change-requests-and-mockups.md, §2.4, §3.1): a
//   `reopened` ticket sits in Ready or Blocked like a not-started one ("↺ reopened · C1"), never
//   Merged, its old merge kept as evidence; a `cancelled` one leaves the columns for the Cancelled
//   row, never Ready, never done (even if a frontier says so); a ticket after a cancelled one is
//   Blocked, "waits on cancelled T07"; a done ticket built on a since-reopened one keeps its column,
//   "built on T05 before C1"; a design pass shows its screens. Marks, never moves.
import type { Plan, Task } from './buildmap';
import { leadNow, leadWords, scouted, tokens, type CosGoal, type CosState, type LeadReport, type ReportState, type Scouted } from './cosView';
import { widestOpen } from './teamShape';

export interface V2Task extends Task {
  area?: string;
  size?: string;
  ticket?: string;
  branch?: string;
  context: string[];
  model?: string;
  effort?: string;
  tries?: number;
  merged?: string;
  // ---- A change request's fields (§3.1) ----
  rev?: number;
  changes?: string[];
  split_from?: string;
  split_into?: string[];
  mockups?: string[];
  kind?: string;
  why?: string;
}
export interface Frontier {
  ready: string[];
  blocked: { task: string; waits: string[] }[];
  cycles: string[][];
  dangling: { task: string; after: string }[];
  duplicates: string[];
  areas: { area?: string; tasks: number; widest: number }[];
  large: string[];
  /** The cancelled tickets, and who waits on one (§3.1; FEATURE_COS_CHANGES). */
  cancelled: string[];
  waits_on_cancelled: { id: string; on: string }[];
}

type O = Record<string, unknown>;
const isObj = (v: unknown): v is O => typeof v === 'object' && v !== null && !Array.isArray(v);
const str = (v: unknown): v is string => typeof v === 'string';
const opt = (v: unknown, f: (x: unknown) => boolean): boolean => v === undefined || f(v);
const n = (v: unknown): v is number => typeof v === 'number' && Number.isSafeInteger(v) && v >= 0;
const strs = (v: unknown): v is string[] => Array.isArray(v) && v.every(str);
const optStrs = (v: unknown): boolean => v === undefined || strs(v);

/** A checked plan's tasks with their v2 fields checked too; null if one is of the wrong kind. */
export function v2Tasks(plan: Plan): V2Task[] | null {
  const out: V2Task[] = [];
  for (const t of plan.tasks as (Task & O)[]) {
    if (!['area', 'size', 'ticket', 'branch', 'model', 'effort', 'merged', 'split_from', 'kind', 'why'].every((k) => opt(t[k], str)) || ![t.context, t.changes, t.split_into, t.mockups].every(optStrs) || !opt(t.tries, n) || !opt(t.rev, n)) return null;
    out.push({ ...(t as unknown as V2Task), context: (t.context as string[] | undefined) ?? [] });
  }
  return out;
}

/** `plan.frontier`, checked whole; null if it is missing or any part is not what it says. */
export function checkFrontier(raw: unknown): Frontier | null {
  if (!isObj(raw)) return null;
  const arr = (v: unknown, f: (x: unknown) => boolean): boolean => v === undefined || (Array.isArray(v) && v.every(f));
  const ok =
    optStrs(raw.ready) && optStrs(raw.duplicates) && optStrs(raw.large) && arr(raw.cycles, strs) &&
    arr(raw.blocked, (b) => isObj(b) && str(b.task) && strs(b.waits)) &&
    arr(raw.dangling, (d) => isObj(d) && str(d.task) && str(d.after)) &&
    arr(raw.areas, (a) => isObj(a) && opt(a.area, str) && n(a.tasks) && n(a.widest)) && optStrs(raw.cancelled) &&
    arr(raw.waits_on_cancelled, (w) => isObj(w) && str(w.id) && str(w.on));
  if (!ok) return null;
  const f = raw as Partial<Frontier>;
  return { ready: f.ready ?? [], blocked: f.blocked ?? [], cycles: f.cycles ?? [], dangling: f.dangling ?? [], duplicates: f.duplicates ?? [], areas: f.areas ?? [], large: f.large ?? [], cancelled: f.cancelled ?? [], waits_on_cancelled: f.waits_on_cancelled ?? [] };
}

export type ColumnId = 'ready' | 'running' | 'blocked' | 'review' | 'merged';
export const COLUMNS: readonly { id: ColumnId; name: string }[] = [
  { id: 'ready', name: 'Ready' },
  { id: 'running', name: 'Running' },
  { id: 'blocked', name: 'Blocked' },
  { id: 'review', name: 'In review' },
  { id: 'merged', name: 'Merged' },
];

export interface GraphCard {
  id: string;
  name: string;
  col: ColumnId;
  /** The glyph's state (the status vocabulary's). */
  glyph: 'idle' | 'working' | 'needsYou' | 'done' | 'failed';
  /** "← T02, T03" (Blocked), "· supervisor" (the area), the merge commit. */
  sub: string;
  /** "opus·medium · tries 1 · report 14:02". */
  meta: string;
  owner?: string;
  failed: boolean;
  scout: Scouted;
  /** MC10's mark: the plan and the evidence disagree. */
  stale?: string;
  evidence: string[];
  context: string[];
  /** A change's marks (§2.4): "↺ reopened · C1", "waits on cancelled T07", "built on T05 before C1", "look · themes". */
  marks: string[];
}

export interface LeadLine {
  lead: string;
  words: string;
  /** `starting`: no report file yet, within its first heartbeat (no Ask for a status yet). */
  state: ReportState | 'starting';
  /** "5 running · cap 4": past the team's cap (amber). */
  cap?: string;
  /** Asking for a status is offered (late, none, ended without a final report). */
  ask: boolean;
  file?: string;
}

export interface Graph {
  phase?: { id: string; name: string };
  /** The spec phases, for the picker. */
  phases: { id: string; name: string }[];
  columns: { id: ColumnId; name: string; cards: GraphCard[] }[];
  leads: LeadLine[];
  /** "Graph: 14 tickets, 3 areas, widest ready frontier 4; no cycles". */
  check: string;
  /** Flags: cycles, dangling `after`s, repeated ids, missing ticket files, L tickets. Never fixed. */
  flags: string[];
  /** "Scouts: pack 6/6 sections, 1 stale". */
  scouts: string | null;
  /** Implementers started (a ticket past Ready) with no pack section yet: the scouts were skipped. */
  noScouts: string | null;
  ready: string[];
  /** The phase's cancelled tickets (the collapsed Cancelled row): never in a column. */
  cancelled: { id: string; name: string; why: string }[];
}

export interface GraphCtx {
  cos: CosState | null;
  goal?: CosGoal;
  /** The event clock (the later of the plans' and the cos store's). */
  now: number;
  clock: (at: number) => string;
  /** The project's team limits (its saved team), when known. */
  caps?: { total: number; parallel: number };
  /** Whether lead `lead`'s tab is Working (its tab known to the client). */
  tabWorking?: (lead: string) => boolean;
  /** The phase picked (absent: the current spec phase). */
  phase?: string;
  /**
   * When lead `lead` started (the sheet's pick, else when the client first saw it): "no reports
   * yet" only N minutes after it (§2.4), "starting" before. Absent: the supervisor's state as sent.
   */
  since?: (lead: string) => number | undefined;
  /** The plan's `changes` ids (§3.1): a ticket's change no entry names is flagged as dangling. */
  changes?: readonly string[];
}

/** The six sections a full pack has (§2.5a). */
export const PACK_SECTIONS = 6;

const RUNNING = new Set(['working', 'needs_you', 'failed']);
const MIN = 60_000;

export function graphView(plan: Plan, tasks: V2Task[], fr: Frontier, ctx: GraphCtx): Graph {
  const specPhases = plan.phases.filter((p) => str((p as unknown as O).spec));
  const phases = (specPhases.length ? specPhases : plan.phases).map((p) => ({ id: p.id, name: p.name }));
  const of = (id: string): V2Task[] => tasks.filter((t) => t.phase === id);
  const current = phases.find((p) => of(p.id).some((t) => t.state !== 'done' && t.state !== 'cancelled')) ?? phases[phases.length - 1];
  const phase = phases.find((p) => p.id === ctx.phase) ?? current;
  const all = phase ? of(phase.id) : [];
  // Never Ready, never done: a cancelled ticket is the Cancelled row's, whatever else says so.
  const gone = new Set([...fr.cancelled, ...all.filter((t) => t.state === 'cancelled').map((t) => t.id)]);
  const mine = all.filter((t) => !gone.has(t.id));
  const byId = new Map(tasks.map((t) => [t.id, t]));
  const onGone = new Map(fr.waits_on_cancelled.map((w) => [w.id, w.on]));
  const lastC = (t?: V2Task): string => t?.changes?.[t.changes.length - 1] ?? 'the change';
  const ready = new Set(fr.ready);
  const blocked = new Map(fr.blocked.map((b) => [b.task, b.waits]));
  const merges = new Map((ctx.cos?.merges ?? []).map((m) => [m.task, m]));
  const pack = ctx.cos?.pack ?? [];
  const hb = ctx.cos?.settings.heartbeat_min ?? 10;
  const reports = ctx.goal?.reports ?? [];
  const working = (lead: string): boolean => tasks.some((t) => t.owner === lead && t.state === 'working');
  const states = new Map<string, ReportState>();
  for (const r of reports) states.set(r.lead, leadNow(r, ctx.now, hb, (r.running ?? 0) > 0 || working(r.lead) || ctx.tabWorking?.(r.lead) === true));
  /** A lead with no report file yet within its grace: when its first report is due (none: past it). */
  const due = (r: LeadReport): number | undefined => {
    const at = states.get(r.lead) === 'none' ? ctx.since?.(r.lead) : undefined;
    return at !== undefined && ctx.now - at < hb * MIN ? at + hb * MIN : undefined;
  };
  /** The newest line of a lead's report about ticket `id`. */
  const lastAbout = (id: string): { r: LeadReport; at?: number; kind: string } | undefined => {
    for (const r of reports)
      for (let i = r.recent.length - 1; i >= 0; i--) {
        const l = r.recent[i];
        if (l.ticket === id) return { r, at: l.at, kind: l.kind };
      }
    return undefined;
  };
  const card = (t: V2Task): GraphCard => {
    const about = lastAbout(t.id);
    // The E2E run (2026-11-28): a ticket whose lead's newest line about it says `blocked` is Blocked,
    // whatever state the plan still says (its lead may not have updated it yet): never Running.
    const reportBlocked = about?.kind === 'blocked' && t.state !== 'done' && t.state !== 'in_review';
    const col: ColumnId = t.state === 'done' ? 'merged' : t.state === 'in_review' ? 'review' : reportBlocked ? 'blocked' : RUNNING.has(t.state) ? 'running' : (t.state === 'not_started' || t.state === 'reopened') && ready.has(t.id) && !t.after.some((a) => gone.has(a)) ? 'ready' : 'blocked';
    const marks: string[] = [];
    if (t.state === 'reopened') marks.push(`↺ reopened · ${lastC(t)}`);
    for (const a of t.after) if (gone.has(a) || onGone.get(t.id) === a) marks.push(`waits on cancelled ${a}`);
    if (t.state === 'done') for (const a of t.after) if (byId.get(a)?.state === 'reopened') marks.push(`built on ${a} before ${lastC(byId.get(a))}`);
    if (t.kind === 'design_pass') marks.push(`look${t.mockups?.length ? ` · ${t.mockups.join(', ')}` : ''}`);
    const waits = blocked.get(t.id);
    const m = merges.get(t.id);
    const evidence: string[] = t.state === 'reopened' && t.merged ? [`merged ${t.merged} before ${lastC(t)}`] : [];
    let stale: string | undefined;
    if (about) evidence.push(`${about.r.lead}: ${about.kind}${about.at !== undefined ? ` ${ctx.clock(about.at)}` : ''}`);
    if (m?.ahead === 0) evidence.push('merged, confirmed');
    else if (m?.ahead !== undefined) evidence.push(`${m.branch}: ${m.ahead} commit${m.ahead === 1 ? '' : 's'} not in ${m.integration}`);
    if (t.state === 'done' && m?.ahead !== undefined && m.ahead > 0) stale = `Merged? · ${t.id}'s branch has ${m.ahead} commit${m.ahead === 1 ? '' : 's'} not in ${m.integration}`;
    else if (reportBlocked && t.state !== 'not_started') stale = `Blocked? · the report says blocked, the plan says ${t.state.replace('_', ' ')}`;
    else if (t.state === 'working' && t.owner && states.get(t.owner) === 'late') stale = 'Working? · report late';
    else if (about?.kind === 'done' && t.state !== 'done') stale = `Done? · the report says done, the plan says ${t.state.replace('_', ' ')}`;
    const sub =
      col === 'blocked' ? (waits ? `← ${waits.join(', ')}` : reportBlocked ? `blocked · ${about!.r.lead}'s report` : t.state === 'unknown' ? 'state unknown' : 'not in the frontier') : col === 'merged' ? (t.merged ?? '') : t.area ? `· ${t.area}` : '';
    const meta = [t.model && `${t.model}${t.effort ? `·${t.effort}` : ''}`, t.tries !== undefined && `tries ${t.tries}`, about?.at !== undefined && `report ${ctx.clock(about.at)}`].filter(Boolean).join(' · ');
    const glyph = t.state === 'failed' ? 'failed' : t.state === 'needs_you' ? 'needsYou' : col === 'running' ? 'working' : col === 'merged' || col === 'review' ? 'done' : 'idle';
    return { id: t.id, name: t.name, col, glyph, sub, meta, ...(t.owner ? { owner: t.owner } : {}), failed: t.state === 'failed', scout: scouted(t.context, pack), ...(stale ? { stale } : {}), evidence, context: t.context, marks };
  };
  const cards = mine.map(card);
  const columns = COLUMNS.map((c) => ({ ...c, cards: cards.filter((k) => k.col === c.id) }));
  const leads: LeadLine[] = reports.map((r) => {
    const first = due(r);
    const state: LeadLine['state'] = first !== undefined ? 'starting' : states.get(r.lead)!;
    const own = tasks.filter((t) => t.owner === r.lead);
    const parts = [first !== undefined ? `starting · the first report is due by ${ctx.clock(first)}` : leadWords(r, states.get(r.lead)!, ctx.clock)];
    if (state === 'fresh') {
      const rd = own.filter((t) => ready.has(t.id)).length;
      if (r.running !== undefined) parts.unshift(`${r.running} running${rd ? ` · ${rd} ready` : ''}`);
      const models = new Map<string, number>();
      for (const t of own) if (t.state === 'working' && t.model) models.set(t.model, (models.get(t.model) ?? 0) + 1);
      if (models.size) parts.push([...models].map(([k, v]) => `${k[0].toUpperCase()}${k.slice(1)} ${v}`).join(', '));
      const spend = [...r.recent].reverse().find((l) => l.spend)?.spend;
      if (spend?.tokens !== undefined) parts.push(`${spend.est ? 'est. ' : ''}${tokens(spend.tokens)} tokens`);
    }
    const over = ctx.caps && ((r.running ?? 0) > ctx.caps.parallel ? `${r.running} running · cap ${ctx.caps.parallel}` : (r.out ?? 0) > ctx.caps.total ? `${r.out} out · cap ${ctx.caps.total}` : undefined);
    return { lead: r.lead, words: parts.join(' · '), state, ...(over ? { cap: over } : {}), ask: state !== 'fresh' && state !== 'starting', ...(r.file ? { file: r.file } : {}) };
  });
  const flags = [
    ...fr.cycles.map((c) => `Cycle: ${[...c, c[0]].join(' → ')} (never Ready)`),
    ...fr.dangling.map((d) => `${d.task} is after ${d.after}, which is no ticket of the plan`),
    ...fr.duplicates.map((d) => `${d} is used twice`),
    ...(ctx.goal?.missing ?? []).map((t) => `${t}'s ticket file is missing`),
    ...fr.large.map((t) => `${t} is size L: to be split`),
    ...(ctx.changes ? tasks.flatMap((t) => (t.changes ?? []).filter((c) => !ctx.changes!.includes(c)).map((c) => `${t.id} names change ${c}, which the plan's changes don't list`)) : []),
  ];
  const areas = fr.areas.filter((a) => a.area !== undefined).length;
  // E2E run 2: the supervisor's per-area widths, maxed, said 1 where the sheet said 2 (two areas,
  // one ready ticket each). The one number: the phase's open graph, as the sheet shapes it.
  const widest = widestOpen(mine);
  const check = `Graph: ${tasks.length} ticket${tasks.length === 1 ? '' : 's'}, ${areas} area${areas === 1 ? '' : 's'}, widest ready frontier ${widest}; ${fr.cycles.length ? `${fr.cycles.length} cycle${fr.cycles.length === 1 ? '' : 's'}` : 'no cycles'}`;
  const staleN = pack.filter((p) => p.freshness === 'stale').length;
  const scouts = ctx.cos ? `Scouts: pack ${pack.length}/${PACK_SECTIONS} sections${staleN ? `, ${staleN} stale` : ''}` : null;
  // The E2E run (2026-11-28): the lead skipped the scouts. Said plainly, never fixed by Kaava.
  const started = cards.filter((c) => c.col === 'running' || c.col === 'review' || c.col === 'merged').length;
  const noScouts = ctx.cos && pack.length === 0 && started > 0 ? `Scouts haven't run yet: ${started} ticket${started === 1 ? '' : 's'} started with the context pack at 0/${PACK_SECTIONS}.` : null;
  const cancelled = all.filter((t) => gone.has(t.id)).map((t) => ({ id: t.id, name: t.name, why: t.why ?? (t.split_into?.length ? `split into ${t.split_into.join(', ')}` : '') }));
  return { ...(phase ? { phase } : {}), phases, columns, leads, check, flags, scouts, noScouts, ready: cards.filter((c) => c.col === 'ready').map((c) => c.id), cancelled };
}
