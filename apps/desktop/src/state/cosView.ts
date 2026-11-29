// The Chief of Staff's message, checked whole, and the words its views show (docs/plans/
// 2026-11-28-chief-of-staff-teams.md, §2.4-§2.7, §2.10; crates/kaava-ipc/src/cos.rs). Pure, and
// imported only by the lazy chunks (the Graph view, the Log, the offers, the review's two axes):
// no signal, no protocol, no timer.
//
// - **Checked whole** (`checkCos`): a field of the wrong kind refuses the message (the view keeps
//   what it showed). An enum's value this build doesn't know is kept as `unknown` (`other` for a
//   report's kind), never guessed; a leeway level it doesn't know refuses the message (it decides
//   what waits).
// - **Lateness is computed when a view renders** (`leadNow`, CS10): the supervisor's state at
//   `cos.at`, and "report late" once the event clock is twice the heartbeat past the newest line
//   while the lead has work running; never while nothing runs, never from a timer.
// - **Every button fills the composer only** (R2, CS1): the texts here are what a click puts there.

export type Leeway = 'ask' | 'plan' | 'goal';
export type ReportKind =
  | 'started' | 'done' | 'failed' | 'blocked' | 'retry' | 'needs_you' | 'heartbeat' | 'budget' | 'final'
  | 'replan' | 'scope' | 'reroute' | 'outside' | 'phase'
  // A change request's and the mockups' (docs/plans/2026-11-29-change-requests-and-mockups.md, §3.4).
  | 'change_plan' | 'change_notified' | 'rescout' | 'change_applied' | 'look_question' | 'feasibility' | 'other';
export type ReportState = 'fresh' | 'late' | 'none' | 'ended_no_final' | 'unknown';
export type Severity = 'high' | 'medium' | 'low' | 'unknown';
export type Freshness = 'fresh' | 'stale' | 'unchecked' | 'unknown';
export type OfferKind = 'brief_tweak' | 'environment' | 'convention' | 'unknown';

export interface ReportLine {
  at?: number;
  kind: ReportKind;
  ticket?: string;
  outcome?: string;
  decisions: string[];
  running?: number;
  out?: number;
  spawned: { role?: string; ticket?: string; model?: string; effort?: string; outcome?: string; tries?: number; tokens?: number }[];
  spend?: { tokens?: number; est: boolean };
  id?: string;
  ack: boolean;
  mismatch: boolean;
}
export interface LeadReport {
  lead: string;
  file?: string;
  last_at?: number;
  state: ReportState;
  running?: number;
  out?: number;
  final_seen: boolean;
  recent: ReportLine[];
  bad_lines: number;
}
export interface CosTicket {
  file: string;
  id?: string;
  issue?: string;
  report: boolean;
  cites: string[];
}
export interface Finding {
  severity: Severity;
  file?: string;
  line?: number;
  text: string;
}
export interface CosReview {
  file: string;
  at?: number;
  findings: Finding[];
  more: number;
  summary?: string;
  error?: { line?: number; message: string };
}
export interface CosGoal {
  slug: string;
  spec?: string;
  contracts: boolean;
  tickets: CosTicket[];
  missing: string[];
  reports: LeadReport[];
  reviews: { standards?: CosReview; spec?: CosReview };
}
export interface LogLint {
  index: boolean;
  pages: number;
  undated: number;
  orphans: number;
  dangling: number;
  unlinked_strikes: number;
  present_tense: number;
  retros: number;
}
export interface PackSection {
  name: string;
  rev?: string;
  at?: string;
  claims: number;
  cited: number;
  freshness: Freshness;
  stale_files: string[];
  stale: number;
}
export interface Offer {
  id: string;
  at?: string;
  kind: OfferKind;
  source: string;
  trigger?: string;
  role?: string;
  text: string;
  file?: string;
  /** A routing ledger's offer (Part S): its one lead, and the brief's line Accept adds. */
  lead?: string;
  note?: string;
}
export interface MergeCheck {
  task: string;
  branch: string;
  integration: string;
  ahead?: number;
}
export interface LeewayEffect {
  level: Leeway;
  runs: number;
  median_merge_ms?: number;
  tickets: number;
  tokens?: number;
  est: boolean;
  reworked: number;
  findings: number;
}
export interface CosState {
  project: string;
  folder: string;
  found: boolean;
  settings: { leeway?: Leeway; heartbeat_min: number };
  at: number;
  goals: CosGoal[];
  log: LogLint;
  pack: PackSection[];
  offers: Offer[];
  merges: MergeCheck[];
  effect: LeewayEffect[];
  /** Every goal Kaava has read in the project (its own record; E2E run 4), by folder name. */
  known_goals: string[];
}

type O = Record<string, unknown>;
const isObj = (v: unknown): v is O => typeof v === 'object' && v !== null && !Array.isArray(v);
const str = (v: unknown): v is string => typeof v === 'string';
const n = (v: unknown): v is number => typeof v === 'number' && Number.isSafeInteger(v) && v >= 0;
const opt = (v: unknown, f: (x: unknown) => boolean): boolean => v === undefined || f(v);
const optB = (v: unknown): boolean => v === undefined || typeof v === 'boolean';
const strs = (v: unknown): boolean => v === undefined || (Array.isArray(v) && v.every(str));
const list = <T,>(v: unknown, f: (x: unknown) => T | null): T[] | null => {
  if (v === undefined) return [];
  if (!Array.isArray(v)) return null;
  const out: T[] = [];
  for (const x of v) {
    const y = f(x);
    if (y === null) return null;
    out.push(y);
  }
  return out;
};
/** A forward-compatible enum: a string this build doesn't name is `fallback`. */
const known = <T extends string>(v: unknown, names: readonly T[], fallback: T): T | null => (str(v) ? ((names as readonly string[]).includes(v) ? (v as T) : fallback) : null);

const KINDS: readonly ReportKind[] = ['started', 'done', 'failed', 'blocked', 'retry', 'needs_you', 'heartbeat', 'budget', 'final', 'replan', 'scope', 'reroute', 'outside', 'phase', 'change_plan', 'change_notified', 'rescout', 'change_applied', 'look_question', 'feasibility', 'other'];
const LEEWAYS: readonly Leeway[] = ['ask', 'plan', 'goal'];

function line(v: unknown): ReportLine | null {
  if (!isObj(v) || !opt(v.at, n) || !opt(v.ticket, str) || !opt(v.outcome, str) || !strs(v.decisions) || !opt(v.running, n) || !opt(v.out, n) || !opt(v.id, str) || !optB(v.ack) || !optB(v.mismatch)) return null;
  const kind = known(v.kind, KINDS, 'other');
  const spawned = list(v.spawned, (s) => (isObj(s) && ['role', 'ticket', 'model', 'effort', 'outcome'].every((k) => opt(s[k], str)) && opt(s.tries, n) && opt(s.tokens, n) ? (s as ReportLine['spawned'][number]) : null));
  const sp = v.spend;
  if (!kind || !spawned || !(sp === undefined || (isObj(sp) && opt(sp.tokens, n) && optB(sp.est)))) return null;
  return {
    ...(v as O), kind, decisions: (v.decisions as string[] | undefined) ?? [], spawned, ack: v.ack === true, mismatch: v.mismatch === true,
    ...(isObj(sp) ? { spend: { ...(n(sp.tokens) ? { tokens: sp.tokens } : {}), est: sp.est === true } } : {}),
  } as ReportLine;
}
function report(v: unknown): LeadReport | null {
  if (!isObj(v) || !str(v.lead) || !opt(v.file, str) || !opt(v.last_at, n) || !opt(v.running, n) || !opt(v.out, n) || !optB(v.final_seen) || !opt(v.bad_lines, n)) return null;
  const state = known(v.state, ['fresh', 'late', 'none', 'ended_no_final', 'unknown'] as const, 'unknown');
  const recent = list(v.recent, line);
  return state && recent ? ({ ...(v as O), state, recent, final_seen: v.final_seen === true, bad_lines: (v.bad_lines as number | undefined) ?? 0 } as LeadReport) : null;
}
function review(v: unknown): CosReview | null {
  if (!isObj(v) || !str(v.file) || !opt(v.at, n) || !opt(v.more, n) || !opt(v.summary, str)) return null;
  const e = v.error;
  if (!(e === undefined || (isObj(e) && str(e.message) && opt(e.line, n)))) return null;
  const findings = list(v.findings, (f) => {
    const severity = isObj(f) ? known(f.severity, ['high', 'medium', 'low', 'unknown'] as const, 'unknown') : null;
    return isObj(f) && severity && str(f.text) && opt(f.file, str) && opt(f.line, n) ? ({ ...f, severity } as Finding) : null;
  });
  return findings ? ({ ...(v as O), findings, more: (v.more as number | undefined) ?? 0 } as CosReview) : null;
}
function goal(v: unknown): CosGoal | null {
  if (!isObj(v) || !str(v.slug) || !opt(v.spec, str) || !optB(v.contracts) || !strs(v.missing)) return null;
  const tickets = list(v.tickets, (t) => (isObj(t) && str(t.file) && opt(t.id, str) && opt(t.issue, str) && optB(t.report) && strs(t.cites) ? ({ ...t, report: t.report === true, cites: (t.cites as string[] | undefined) ?? [] } as CosTicket) : null));
  const reports = list(v.reports, report);
  const r = v.reviews ?? {};
  if (!tickets || !reports || !isObj(r)) return null;
  const standards = r.standards === undefined ? undefined : review(r.standards);
  const spec = r.spec === undefined ? undefined : review(r.spec);
  if (standards === null || spec === null) return null;
  return { ...(v as O), contracts: v.contracts === true, tickets, reports, missing: (v.missing as string[] | undefined) ?? [], reviews: { ...(standards ? { standards } : {}), ...(spec ? { spec } : {}) } } as CosGoal;
}
const LINT = ['pages', 'undated', 'orphans', 'dangling', 'unlinked_strikes', 'present_tense'] as const;

/** The supervisor's `cos.cos`, checked field by field; null if any is not what it says. */
export function checkCos(raw: unknown): CosState | null {
  if (!isObj(raw) || !str(raw.project) || !str(raw.folder) || !optB(raw.found) || !n(raw.at)) return null;
  const s = raw.settings;
  if (!isObj(s) || !n(s.heartbeat_min) || !(s.leeway === undefined || LEEWAYS.includes(s.leeway as Leeway))) return null;
  const log = raw.log ?? { pages: 0, undated: 0, orphans: 0, dangling: 0, unlinked_strikes: 0, present_tense: 0 };
  if (!isObj(log) || !LINT.every((k) => n(log[k])) || !optB(log.index) || !opt(log.retros, n)) return null;
  const p = raw.pack ?? {};
  if (!isObj(p)) return null;
  const pack = list(p.sections, (x) => {
    const freshness = isObj(x) ? known(x.freshness, ['fresh', 'stale', 'unchecked', 'unknown'] as const, 'unknown') : null;
    return isObj(x) && freshness && str(x.name) && opt(x.rev, str) && opt(x.at, str) && n(x.claims) && n(x.cited) && strs(x.stale_files) && opt(x.stale, n)
      ? ({ ...x, freshness, stale_files: (x.stale_files as string[] | undefined) ?? [], stale: (x.stale as number | undefined) ?? 0 } as PackSection)
      : null;
  });
  const goals = list(raw.goals, goal);
  const offers = list(raw.offers, (o) => {
    const kind = isObj(o) ? known(o.kind, ['brief_tweak', 'environment', 'convention', 'unknown'] as const, 'unknown') : null;
    return isObj(o) && kind && str(o.id) && str(o.text) && str(o.source) && opt(o.at, str) && opt(o.trigger, str) && opt(o.role, str) && opt(o.file, str) && opt(o.lead, str) && opt(o.note, str) ? ({ ...o, kind } as Offer) : null;
  });
  const merges = list(raw.merges, (m) => (isObj(m) && str(m.task) && str(m.branch) && str(m.integration) && opt(m.ahead, n) ? (m as unknown as MergeCheck) : null));
  const effect = list(raw.effect, (e) =>
    isObj(e) && LEEWAYS.includes(e.level as Leeway) && n(e.runs) && opt(e.median_merge_ms, n) && n(e.tickets) && opt(e.tokens, n) && optB(e.est) && n(e.reworked) && n(e.findings) ? ({ ...e, est: e.est === true } as unknown as LeewayEffect) : null,
  );
  if (!pack || !goals || !offers || !merges || !effect || !strs(raw.known_goals)) return null;
  return {
    project: raw.project, folder: raw.folder, found: raw.found === true, at: raw.at,
    settings: { heartbeat_min: s.heartbeat_min, ...(s.leeway ? { leeway: s.leeway as Leeway } : {}) },
    goals, log: { ...(log as unknown as LogLint), index: log.index === true, retros: (log.retros as number | undefined) ?? 0 }, pack, offers, merges, effect,
    known_goals: (raw.known_goals as string[] | undefined) ?? [],
  };
}

// ---- Lateness (§2.4, CS10) ----

const MIN = 60_000;

/**
 * A lead's report state as of `now` (the event clock, never a timer): the supervisor's, except a
 * fresh one goes late once `now` is twice the heartbeat past its newest line while `running` (its
 * tab Working, its tickets working, or its own line's count). Nothing running: never late.
 */
export function leadNow(r: LeadReport, now: number, heartbeatMin: number, running: boolean): ReportState {
  if (r.state !== 'fresh' || r.last_at === undefined || !running) return r.state;
  return now - r.last_at >= 2 * heartbeatMin * MIN ? 'late' : 'fresh';
}

/** The line under a lead (§2.4, "Stale or missing reports"). */
export function leadWords(r: LeadReport, state: ReportState, clock: (at: number) => string): string {
  if (state === 'late') return r.last_at !== undefined ? `report late (no line since ${clock(r.last_at)})` : 'report late';
  if (state === 'none') return 'no reports yet';
  if (state === 'ended_no_final') return 'ended without a final report';
  if (state === 'unknown') return 'report state unknown';
  return r.last_at !== undefined ? `last report ${clock(r.last_at)}` : 'nothing running';
}

/** The goal a plan's `cos.folder` names (its last segment), else the only one. */
export function goalOf(cos: CosState, folder?: string): CosGoal | undefined {
  const slug = folder?.replace(/[\\/]+$/, '').split(/[\\/]/).pop();
  return cos.goals.find((g) => g.slug === slug) ?? (cos.goals.length === 1 ? cos.goals[0] : undefined);
}

// ---- The pack (§2.5a) ----

export interface Scouted {
  state: 'scouted' | 'stale' | 'unscouted' | 'unchecked';
  words: string;
  /** The sections to re-scout (stale or missing). */
  sections: string[];
}

/** A ticket's `context` against the pack: scouted ✓, stale · N cited files changed since rev, or not scouted. */
export function scouted(context: readonly string[], pack: readonly PackSection[]): Scouted {
  const names = [...new Set(context.map((c) => c.split('#')[0]))];
  if (names.length === 0) return { state: 'unscouted', words: 'not scouted', sections: [] };
  const got = names.map((name) => ({ name, s: pack.find((p) => p.name === name) }));
  const missing = got.filter((g) => !g.s).map((g) => g.name);
  const stale = got.filter((g) => g.s?.freshness === 'stale');
  if (missing.length) return { state: 'unscouted', words: `not scouted · ${missing.join(', ')} missing`, sections: [...missing, ...stale.map((g) => g.name)] };
  if (stale.length) {
    const files = stale.reduce((k, g) => k + (g.s!.stale || g.s!.stale_files.length), 0);
    const revs = [...new Set(stale.map((g) => g.s!.rev).filter(Boolean))];
    return { state: 'stale', words: `stale · ${files} cited file${files === 1 ? '' : 's'} changed${revs.length ? ` since ${revs.join(', ')}` : ''}`, sections: stale.map((g) => g.name) };
  }
  if (got.some((g) => g.s!.freshness !== 'fresh')) return { state: 'unchecked', words: 'scouted · not checked', sections: [] };
  return { state: 'scouted', words: 'scouted ✓', sections: [] };
}

// ---- Leeway (§2.10) ----

export const LEEWAY_WORD: Record<Leeway, string> = { ask: 'Ask', plan: 'Plan, then go', goal: 'Goal-level' };

export interface AckCard {
  lead: string;
  id: string;
  kind: ReportKind;
  outcome: string;
  at?: number;
}

/**
 * The report kinds that wait for the user at each level (crates/kaava-ipc/src/cos.rs `Leeway::waiting`):
 * a change's `change_plan` at Ask (at Plan, then go only when it cancels a ticket or reopens a
 * merged one: `waitsLine`), and a `look_question` at every level (the change-requests plan, §2.4).
 */
export const WAITS: Record<Leeway, readonly ReportKind[]> = {
  ask: ['replan', 'scope', 'reroute', 'budget', 'outside', 'phase', 'change_plan', 'look_question'],
  plan: ['scope', 'budget', 'outside', 'look_question'],
  goal: ['budget', 'outside', 'look_question'],
};

/** A plan's task as `waitsLine` reads it (the raw `plan.tasks[]`: its id, state and merge commit). */
export interface WaitTask {
  id?: unknown;
  state?: unknown;
  merged?: unknown;
}

/**
 * Whether report line `l` waits for the user at level `level`, as the supervisor decides it
 * (crates/kaava-ipc/src/cos.rs `Leeway::waits_line`): by its kind (`WAITS`), and, for a
 * `change_plan` at Plan, then go, by what it says: it waits when it cancels a ticket, or reopens
 * one that is merged (`done` in the plan's `tasks`, or with a `merged` commit). With no plan, a
 * reopened ticket's state is not known, and only the cancellations decide.
 */
export function waitsLine(level: Leeway, l: { kind: ReportKind; cancelled?: unknown; reopened?: unknown }, tasks?: readonly WaitTask[]): boolean {
  if (WAITS[level].includes(l.kind)) return true;
  if (level !== 'plan' || l.kind !== 'change_plan') return false;
  if (Array.isArray(l.cancelled) && l.cancelled.length > 0) return true;
  const merged = (id: unknown): boolean => (tasks ?? []).some((t) => t.id === id && (t.state === 'done' || (typeof t.merged === 'string' && t.merged !== '')));
  return Array.isArray(l.reopened) && l.reopened.some(merged);
}

/**
 * The lines waiting for the user's Acknowledge (CS13): a line with an `id` that says `"ack": true`,
 * or whose kind waits at the level `level` (E2E run 2: a `budget` line, B01, had to be answered by
 * typing "ack B01" in the terminal), and not one a later line of its lead carries again without
 * `ack`. The mismatches: lines the level says wait and that went ahead (shown, never hidden).
 */
export function acks(g: CosGoal | undefined, level?: Leeway, tasks?: readonly WaitTask[]): { cards: AckCard[]; mismatches: AckCard[] } {
  const cards: AckCard[] = [];
  const mismatches: AckCard[] = [];
  for (const r of g?.reports ?? []) {
    r.recent.forEach((l, i) => {
      const c = { lead: r.lead, id: l.id ?? '', kind: l.kind, outcome: l.outcome ?? '', ...(l.at !== undefined ? { at: l.at } : {}) };
      if (l.mismatch) mismatches.push(c);
      const waits = level !== undefined && waitsLine(level, l as typeof l & { cancelled?: unknown; reopened?: unknown }, tasks);
      if ((l.ack || waits) && l.id && !r.recent.slice(i + 1).some((x) => x.id === l.id && !x.ack)) cards.push(c);
    });
  }
  return { cards, mismatches };
}

/**
 * Whether message `text`, sent, answers card `id` (E2E run 3: a card stayed after its answer,
 * because the lead's closing line didn't repeat the id): "ack A1", "no A1: …" or "A1: …", as the
 * card's own fills start, the user's edits after them kept.
 */
export function answers(text: string, id: string): boolean {
  const t = text.trim();
  const esc = id.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  return new RegExp(`^(?:(?:ack|no)\\s+${esc}(?![\\w-])|${esc}:)`, 'i').test(t);
}

/** The cards whose answer the user sent (this window; the lead's next line takes a card away for good). */
const answered = new Set<string>();

/** Whether card `c`'s answer went out: the composer's last send `sent` answers it, to the lead's tab `lead` (kept once seen). */
export function isAnswered(c: AckCard, sent: { text?: string; receipts: ReadonlyMap<number, unknown> } | null, lead?: number): boolean {
  const k = c.lead + c.id + c.at;
  if (sent?.text && answers(sent.text, c.id) && (lead === undefined || sent.receipts.has(lead))) answered.add(k);
  return answered.has(k);
}

/** "Plan, then go: median 38 min to merge · est. 140k tokens/ticket · rework 12 % (3 runs)"; null under 2 runs. */
export function effectWords(e: LeewayEffect): string | null {
  if (e.runs < 2 || e.tickets === 0) return null;
  const parts = [
    e.median_merge_ms !== undefined && `median ${Math.round(e.median_merge_ms / MIN)} min to merge`,
    e.tokens !== undefined && `${e.est ? 'est. ' : ''}${tokens(e.tokens / e.tickets)} tokens/ticket`,
    `rework ${Math.round((e.reworked / e.tickets) * 100)} %`,
  ].filter(Boolean);
  return `${LEEWAY_WORD[e.level]}: ${parts.join(' · ')} (${e.runs} runs)`;
}

/** 410000 → "410k", 2900000 → "2.9M". */
export function tokens(t: number): string {
  return t >= 1e6 ? `${(t / 1e6).toFixed(1).replace(/\.0$/, '')}M` : t >= 1e3 ? `${Math.round(t / 1e3)}k` : `${Math.round(t)}`;
}

// ---- What a click puts in the composer (R2: the user sends it) ----

const CARET = '▌';

/** A text whose `▌` marks the caret: the text without it, the caret there. */
export function fillAt(text: string): { text: string; caret: readonly [number, number] } {
  const at = text.indexOf(CARET);
  if (at < 0) return { text, caret: [text.length, text.length] };
  return { text: text.slice(0, at) + text.slice(at + 1), caret: [at, at] };
}

const and = (xs: readonly string[]): string => (xs.length <= 1 ? xs.join('') : `${xs.slice(0, -1).join(', ')} and ${xs[xs.length - 1]}`);

export const say = {
  nudge: (ready: readonly string[]): string => `${and(ready)} ${ready.length === 1 ? 'is' : 'are'} ready (${ready.length === 1 ? 'its' : 'their'} blockers merged). Start ${ready.length === 1 ? 'it' : 'them'} within the limits.`,
  /** To the lead itself, or (`via`) to the lead about one of its team leads. */
  status: (lead: string, via: boolean): string => (via ? `Ask ${lead} to report status for its tickets in its report file: ▌` : 'Report status for your tickets in your report file: ▌'),
  rescout: (folder: string, sections: readonly string[]): string => `Re-scout these context pack sections: ${sections.join(', ')}. Have the scouts refresh them in ${folder}/context/ at the integration tip.▌`,
  lint: (folder: string, words: readonly string[]): string => `Lint ${folder}/log/: ${words.join('; ')}. Fix each by a new dated line; mark superseded claims, never rewrite them.▌`,
  ack: (id: string): string => `ack ${id}`,
  /** A denied tool's blocked line (E2E run 3): the user lets the lead run it; Claude's permission mode is never changed. */
  allow: (id: string): string => `${id}: you may run the denied action yourself▌`,
  decline: (id: string): string => `no ${id}: ▌`,
  offer: (text: string): string => `Offer accepted: ${text} Make the change and log it.▌`,
  fix: (files: readonly string[]): string => `Fix the findings in ${files.join(' and ')} in one fresh implementer, as implement-spec does; then report.▌`,
};

const seen = new WeakMap<object, CosState | null>();
/** `checkCos`, once per message object (the views share it). */
export function cosOf(raw: Record<string, unknown> | undefined): CosState | null {
  if (!raw) return null;
  if (!seen.has(raw)) seen.set(raw, checkCos(raw));
  return seen.get(raw)!;
}
