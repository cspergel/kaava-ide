// Change requests during a Chief of Staff build (docs/plans/2026-11-29-change-requests-and-
// mockups.md, §2.2-§2.4, §3.1, §3.4, §4.2; the wire types in state/cosChangeTypes.ts): pure, and
// imported only by the lazy chunks (the Build Map's change parts, the Change or add… sheet, the
// change history). No signal, no protocol, no timer.
//
// - **The change-request prompt** (`changePrompt`, §4.2) only fills the composer: the user reads it,
//   edits it, and only the user's Enter sends it (R2). Its wait rule is the leeway level's (§2.4):
//   at Ask the `change_plan` always waits, at Plan, then go only when it cancels a ticket or reopens
//   a merged one, at Goal-level never. Look only asks for one design-pass ticket instead (§2.5).
// - **Checked whole** (`goalChanges`): the goal's `changes`, `spec_rev`, `dangling_changes` and
//   `look_history` (FEATURE_COS_CHANGES), each field of the wrong kind refusing the lot (nothing
//   half-shown); an enum word this build doesn't know is `unknown`, never guessed.
// - **The header chip** (`changeChip`, §2.4): "C1 sent · waiting for the lead" from the composer's
//   receipt, "C1 · re-planning" between `change_plan` and `change_applied`, then "Spec rev 2 · 2
//   reopened · 1 added · 1 cancelled" from the newest entry. Counts of real things only.
import type { Leeway } from '../runs';
import type { ChangeEntry, ChangeKind, ChangeState, LookHistory, SpecRev } from './cosChangeTypes';
import { CHANGE_KINDS, CHANGE_STATES, LOOK_VERDICTS, MISMATCH_KINDS, SCORE_AXES } from './cosChangeTypes';

type O = Record<string, unknown>;
const isObj = (v: unknown): v is O => typeof v === 'object' && v !== null && !Array.isArray(v);
const str = (v: unknown): v is string => typeof v === 'string';
const n = (v: unknown): v is number => typeof v === 'number' && Number.isSafeInteger(v) && v >= 0;
const opt = (v: unknown, f: (x: unknown) => boolean): boolean => v === undefined || f(v);
const strs = (v: unknown): v is string[] => Array.isArray(v) && v.every(str);
const optStrs = (v: unknown): boolean => v === undefined || strs(v);
const each = (v: unknown, f: (x: unknown) => boolean): boolean => v === undefined || (Array.isArray(v) && v.every(f));
const word = <T extends string>(v: unknown, names: readonly T[]): T => ((names as readonly string[]).includes(v as string) ? (v as T) : ('unknown' as T));

// ---- The goal's change fields, checked ----

export interface GoalChanges {
  changes: ChangeEntry[];
  spec_rev?: SpecRev;
  dangling: { task: string; change: string }[];
  look_history: LookHistory[];
}

const resplitOk = (r: unknown): boolean => isObj(r) && str(r.from) && optStrs(r.into);
const entryOk = (c: unknown): c is O =>
  isObj(c) && str(c.id) && ['at', 'kind', 'summary', 'state', 'record'].every((k) => opt(c[k], str)) && opt(c.rev, n) &&
  ['reopened', 'added', 'cancelled', 'mockups'].every((k) => optStrs(c[k])) && each(c.resplit, resplitOk) &&
  each(c.mismatches, (m) => isObj(m) && str(m.kind) && opt(m.list, str) && opt(m.said, n) && opt(m.found, n) && optStrs(m.ids));

/** A cos goal's change fields (raw, as sent), checked whole; null if one is of the wrong kind. */
export function goalChanges(goal: unknown): GoalChanges | null {
  if (!isObj(goal)) return null;
  const s = goal.spec_rev;
  const specOk = s === undefined || (isObj(s) && n(s.rev) && opt(s.at, str) && opt(s.change, str) && each(s.frozen, (f) => isObj(f) && n(f.rev) && str(f.path) && opt(f.edited, (e) => typeof e === 'boolean')) && each(s.gaps, n));
  const histOk = each(goal.look_history, (h) => isObj(h) && str(h.screen) && n(h.at) && opt(h.rev, n) && str(h.verdict) && n(h.notes) && each(h.scores, (x) => isObj(x) && str(x.axis) && n(x.total) && n(x.criteria)));
  if (!specOk || !each(goal.changes, entryOk) || !each(goal.dangling_changes, (d) => isObj(d) && str(d.task) && str(d.change)) || !histOk) return null;
  const changes = ((goal.changes ?? []) as O[]).map((c) => ({
    ...c, kind: word(c.kind ?? 'other', CHANGE_KINDS), state: word(c.state ?? 'replanning', CHANGE_STATES),
    ...(c.mismatches ? { mismatches: (c.mismatches as O[]).map((m) => ({ ...m, kind: word(m.kind, MISMATCH_KINDS) })) } : {}),
  })) as ChangeEntry[];
  const look_history = ((goal.look_history ?? []) as O[]).map((h) => ({
    ...h, verdict: word(h.verdict, LOOK_VERDICTS), ...(h.scores ? { scores: (h.scores as O[]).map((x) => ({ ...x, axis: word(x.axis, SCORE_AXES) })) } : {}),
  })) as LookHistory[];
  return { changes, ...(s ? { spec_rev: s as unknown as SpecRev } : {}), dangling: (goal.dangling_changes ?? []) as GoalChanges['dangling'], look_history };
}

// ---- Ids ----

const num = (id: string | undefined): number => {
  const m = /^C(\d+)$/.exec(id ?? '');
  return m ? Number(m[1]) : 0;
};

/** The change id Kaava proposes (§2.2 step 6): one past the highest in the plan's `changes` and the lead's lines. */
export function nextChangeId(ids: readonly (string | undefined)[]): string {
  return `C${Math.max(0, ...ids.map(num)) + 1}`;
}

// ---- The prompt (§4.2) ----

export type Kind = Exclude<ChangeKind, 'unknown'>;
export const KIND_WORD: Record<Kind, string> = { feature: 'New feature', design: 'Design change', scope_cut: 'Scope cut', other: 'Other' };

export { attachmentsText, FEASIBILITY, MOCKUPS_EXAMPLE, type Attachment } from './mockupText';
import { attachmentsText, FEASIBILITY, MOCKUPS_EXAMPLE, type Attachment } from './mockupText';

export interface ChangeAsk {
  /** The change id's number (`C<n>`). */
  n: number;
  kind: Kind;
  /** The goal's folder (`docs/cos/settings-page`). */
  folder: string;
  what: string;
  touched: readonly string[];
  attachments: readonly Attachment[];
  leeway: Leeway;
  /** The look only: one design-pass ticket for these screens (§2.5). */
  lookOnly?: readonly string[];
  /** The spec's current revision (none: 1). */
  rev?: number;
}

/** The `change_plan` line's own fields (§3.4), for change `id`: beside a report line's v, at and lead. */
export const changePlanExample = (id: string): string =>
  `{"kind": "change_plan", "id": "${id}", "change": "${id}", "rev": 2, "ack": true, "outcome": "…", "reopened": [], "added": [], "cancelled": [], "resplit": [{"from": "…", "into": []}], "unaffected": 0}`;

/** When the `change_plan` waits, by leeway (§2.4's table; question 4). */
const WAIT: Record<Leeway, (id: string) => string> = {
  ask: (id) => `wait for "ack ${id}" or "no ${id}: …" before going on`,
  plan: (id) => `"ack": true and wait for "ack ${id}" or "no ${id}: …" only if it cancels a ticket or reopens a merged one; else no "ack", go on`,
  goal: () => 'no "ack": go on',
};

const root = (folder: string): string => {
  const f = folder.replace(/\/+$/, '');
  const i = f.lastIndexOf('/');
  return i > 0 ? f.slice(0, i) : 'docs/cos';
};

/** §4.2: the change-request prompt, addressed to the goal's lead. Fills the composer only. */
export function changePrompt(a: ChangeAsk): string {
  const id = `C${a.n}`;
  const r = root(a.folder);
  const N = a.rev ?? 1;
  const att = a.attachments.length > 0;
  const head = [
    `Change ${id} (${KIND_WORD[a.kind].toLowerCase()}) to the goal in ${a.folder}, from me: "${a.what.trim()}".`,
    a.touched.length > 0 && `I think these tickets are touched: ${a.touched.join(', ')}.`,
    att && `Attachments ${attachmentsText(a.attachments)}.`,
    `Look nothing up outside this project${att ? ', except the attached files' : ''}.`,
  ].filter(Boolean).join(' ');
  const steps = [
    att ? `(1) copy the attachments into ${r}/mockups/ as YYYY-MM-DD-<screen>.<ext> and add them to its index.md (\`\`\`kaava-mockups: ${MOCKUPS_EXAMPLE}), a replaced one marked superseded_by, never removed` : '(1) nothing to copy',
    `(2) write ${a.folder}/changes/${id}.md (front matter id, at, kind, rev, state; Request, Attachments, Decision)`,
    `(3) decide what is affected and append one change_plan line to your report file (${changePlanExample(id)}); ${WAIT[a.leeway](id)}`,
    `(4) copy spec.md to spec-revs/rev-${N}.md unchanged, then write rev ${N + 1} with its Revisions line, never deleting superseded text`,
    a.lookOnly
      ? `(5) look only: add one ticket of kind design_pass, mockups [${a.lookOnly.join(', ')}], after the tickets that built them, its Goal "make ${a.lookOnly.join(', ')} match the mockups; no behaviour changes"; change no other ticket; add the plan's changes entry`
      : `(5) sort the tickets in docs/BUILD-PLAN.md: unaffected carry on; affected ones revised, reopened (with a "## Change ${id}" section) or cancelled with a why; re-splits with split_from and split_into; new ones with after edges; add the plan's changes entry`,
    '(6) through each team lead, stop the implementers of cancelled tickets; let reopened ones finish and re-brief them, or stop them if their work no longer applies; report change_notified',
    '(7) have the scouts refresh the touched pack sections (rescout)',
    '(8) append change_applied',
  ];
  return [`${head} Do this in order: ${steps.join('; ')}.`, ...(att ? [FEASIBILITY] : [])].join('\n\n');
}

// ---- The header chip and the history (§2.4) ----

/** The change ids the user sent, per project (the composer's receipt; this window): `C1` → when. */
const sentIds = new Map<string, Map<string, number>>();

/** Whether `text`, sent, is a change request: its id ("Change C3 (…"). */
export const sentChange = (text: string | undefined): string | null => /^Change (C\d+) \(/.exec(text?.trim() ?? '')?.[1] ?? null;

/** Notes the composer's last send (`sent`), once a receipt names it: the chip's "sent" state. */
export function noteSent(project: string, sent: { text?: string; receipts: ReadonlyMap<number, unknown> } | null, at: number): void {
  const id = sentChange(sent?.text);
  if (!id || !sent || sent.receipts.size === 0) return;
  const m = sentIds.get(project) ?? new Map<string, number>();
  if (!m.has(id)) m.set(id, at);
  sentIds.set(project, m);
}
export const sentOf = (project: string): ReadonlyMap<string, number> => sentIds.get(project) ?? new Map();

/** A report line's change fields, as the chip reads them (cosView's `ReportLine` keeps them). */
export interface ChangeLine {
  kind: string;
  id?: string;
  change?: string;
  at?: number;
}

const plural = (k: number, one: string): string => `${k} ${one}`;

/** "2 reopened · 1 added · 1 cancelled · 1 re-split" (none: "no tickets changed"). */
export function countsWords(c: Pick<ChangeEntry, 'reopened' | 'added' | 'cancelled' | 'resplit'>): string {
  const parts = [
    c.reopened?.length && plural(c.reopened.length, 'reopened'),
    c.added?.length && plural(c.added.length, 'added'),
    c.cancelled?.length && plural(c.cancelled.length, 'cancelled'),
    c.resplit?.length && plural(c.resplit.length, 're-split'),
  ].filter(Boolean);
  return parts.length ? parts.join(' · ') : 'no tickets changed';
}

/**
 * The chip beside the leeway chip: the newest change the user sent that the lead hasn't written
 * yet ("C2 sent · waiting for the lead"), else one between its change_plan and change_applied
 * ("C2 · re-planning"), else the newest entry ("Spec rev 2 · …"). Null: no change at all.
 */
export function changeChip(g: GoalChanges | null, lines: readonly ChangeLine[], sent: ReadonlyMap<string, number>): string | null {
  const entries = g?.changes ?? [];
  const planned = new Set(lines.filter((l) => l.kind === 'change_plan').map((l) => l.change ?? l.id));
  const applied = new Set(lines.filter((l) => l.kind === 'change_applied').map((l) => l.change ?? l.id));
  const known = new Set(entries.map((e) => e.id));
  const waiting = [...sent].filter(([id]) => !known.has(id) && !planned.has(id)).sort((a, b) => b[1] - a[1])[0];
  if (waiting) return `${waiting[0]} sent · waiting for the lead`;
  const replanning = [...planned, ...entries.filter((e) => e.state === 'replanning').map((e) => e.id)].filter((id): id is string => !!id && !applied.has(id) && entries.find((e) => e.id === id)?.state !== 'applied').sort((a, b) => num(b) - num(a))[0];
  if (replanning) return `${replanning} · re-planning`;
  const top = [...entries].sort((a, b) => num(b.id) - num(a.id))[0];
  if (!top) return null;
  const rev = top.rev ?? g?.spec_rev?.rev;
  return `${rev ? `Spec rev ${rev}` : top.id} · ${countsWords(top)}`;
}

export const STATE_WORD: Record<ChangeState, string> = { sent: 'sent', replanning: 're-planning', waiting: 'waiting for you', applied: 'applied', declined: 'declined', unknown: 'unknown' };

/** A change's mismatches in words (§2.4: shown, never fixed). */
export function mismatchWords(c: ChangeEntry): string[] {
  return (c.mismatches ?? []).map((m) =>
    m.kind === 'counts'
      ? `${c.id} says ${m.said ?? '?'} ${m.list ?? ''}; the plan has ${m.found ?? '?'}${m.ids?.length ? ` (${m.ids.join(', ')})` : ''}`
      : m.kind === 'no_ack'
        ? `${c.id}'s change_plan went ahead without your Acknowledge`
        : m.kind === 'spec_before_ack'
          ? `the spec was revised before ${c.id} was acknowledged`
          : `${c.id}: a mismatch this build can't name`,
  );
}

/** "themes: differs (5) → close (2) → matches · 3 reviews": a screen's look history, counts only. */
export function lookLine(screen: string, h: readonly LookHistory[]): string | null {
  const mine = h.filter((x) => x.screen === screen).sort((a, b) => a.at - b.at);
  if (mine.length === 0) return null;
  const steps = mine.map((x) => (x.verdict === 'matches' || x.notes === 0 ? x.verdict.replace('_', ' ') : `${x.verdict.replace('_', ' ')} (${x.notes})`));
  return `${screen}: ${steps.join(' → ')} · ${mine.length} review${mine.length === 1 ? '' : 's'}`;
}
