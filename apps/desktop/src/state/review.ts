// The review card's view (the review cards plan, Task 7, §2.1), pure: the protocol's `Review`
// (crates/kaava-ipc/src/review.rs) checked and turned into what the expanded card shows. Loaded with
// the card's own chunk (ui/ReviewCard.tsx), never in the main bundle.
//
// Honest only (DESIGN principle 9; the plan's hard rules):
// - counts of real things, with where each came from; no percentage anywhere;
// - "No tests seen in this review" when no run was seen: never "passed" without a run;
// - in a shared copy, "Edited by S02" (its edit calls) is apart from "Also changed in this folder"
//   (no edit call of this session named them): those are never claimed for the agent (RV3);
// - what is not known is said (`missing`, `unknown`), never guessed;
// - each risk keeps its evidence (the tooltip); none says "None found" and what was looked at.
import type { SessionId } from '../protocol';
import type { SessionState } from './status';

export type BaseKind = 'checkpoint' | 'spawn' | 'worktree_origin';
export type Place = 'shared' | 'own_copy';
export type CheckState = 'running' | 'passed' | 'failed' | 'finished';
export type RiskKind =
  | 'conflict' | 'operation' | 'background_lost' | 'tool_interrupted' | 'child_failed' | 'also_edited' | 'also_elsewhere'
  | 'edited_shared' | 'no_checks_after_edit' | 'checks_failed' | 'eol_only' | 'stash_changed' | 'uncommitted';
export type ReviewStateWord = 'done' | 'ended' | 'reviewed' | 'changes_asked';

export interface FileStat {
  path: string;
  old_path?: string;
  added?: number;
  removed?: number;
  binary?: boolean;
  eol_only?: boolean;
  also_by?: SessionId[];
  also_elsewhere?: SessionId[];
  new?: boolean;
  child?: string;
}

export interface ReviewCheck {
  state: CheckState;
  runner: string;
  command: string;
  passed?: number;
  failed?: number;
  total?: number;
  session_id: SessionId;
  at: number;
  stale: boolean;
  edits_after?: number;
}

export interface Risk {
  kind: RiskKind;
  text: string;
  evidence: string;
  files?: string[];
  sessions?: SessionId[];
}

export interface Review {
  window: { from_at?: number; to_at: number; base?: string; base_kind?: BaseKind };
  asked: { first?: string; last?: string; more?: number; missing?: 'not_linked' | 'transcript_removed' };
  changes: {
    place: Place;
    branch?: string;
    edited?: FileStat[];
    also?: FileStat[];
    untracked?: { path: string; bytes?: number }[];
    more?: number;
    commits?: number;
    unknown?: 'no_repository' | 'no_base' | 'git_failed';
  };
  checks?: ReviewCheck[];
  risks?: Risk[];
  state: ReviewStateWord;
}

// ---- Checking (the main bundle checks only the envelope: protocol.ts, review.ts) ----

type Obj = Record<string, unknown>;
const isObj = (v: unknown): v is Obj => typeof v === 'object' && v !== null && !Array.isArray(v);
const isU32 = (v: unknown): boolean => Number.isInteger(v) && (v as number) >= 0 && (v as number) <= 0xffff_ffff;
const isTime = (v: unknown): boolean => Number.isSafeInteger(v) && (v as number) >= 0;
const isText = (v: unknown): boolean => typeof v === 'string';
const opt = (v: unknown, ok: (x: unknown) => boolean): boolean => v === undefined || ok(v);
const oneOf = (list: readonly string[]) => (v: unknown): boolean => typeof v === 'string' && list.includes(v);
const listOf = (ok: (x: unknown) => boolean) => (v: unknown): boolean => Array.isArray(v) && v.every(ok);
const isBool = (v: unknown): boolean => typeof v === 'boolean';

const RISK_KINDS: readonly RiskKind[] = [
  'conflict', 'operation', 'background_lost', 'tool_interrupted', 'child_failed', 'also_edited', 'also_elsewhere',
  'edited_shared', 'no_checks_after_edit', 'checks_failed', 'eol_only', 'stash_changed', 'uncommitted',
];
const isFile = (v: unknown): boolean =>
  isObj(v) && isText(v.path) && opt(v.old_path, isText) && opt(v.added, isU32) && opt(v.removed, isU32) && opt(v.binary, isBool) &&
  opt(v.eol_only, isBool) && opt(v.also_by, listOf(isU32)) && opt(v.also_elsewhere, listOf(isU32)) && opt(v.new, isBool) && opt(v.child, isText);
const isCheck = (v: unknown): boolean =>
  isObj(v) && oneOf(['running', 'passed', 'failed', 'finished'])(v.state) && isText(v.runner) && isText(v.command) &&
  opt(v.passed, isU32) && opt(v.failed, isU32) && opt(v.total, isU32) && isU32(v.session_id) && isTime(v.at) && isBool(v.stale) && opt(v.edits_after, isU32);
const isRisk = (v: unknown): boolean =>
  isObj(v) && oneOf(RISK_KINDS)(v.kind) && isText(v.text) && isText(v.evidence) && opt(v.files, listOf(isText)) && opt(v.sessions, listOf(isU32));

/** A `review` body as the supervisor sends one, or null (the card then says it could not be read). */
export function parseReview(v: unknown): Review | null {
  if (!isObj(v)) return null;
  const w = v.window, a = v.asked, c = v.changes;
  const ok =
    isObj(w) && opt(w.from_at, isTime) && isTime(w.to_at) && opt(w.base, isText) && opt(w.base_kind, oneOf(['checkpoint', 'spawn', 'worktree_origin'])) &&
    isObj(a) && opt(a.first, isText) && opt(a.last, isText) && opt(a.more, isU32) && opt(a.missing, oneOf(['not_linked', 'transcript_removed'])) &&
    isObj(c) && oneOf(['shared', 'own_copy'])(c.place) && opt(c.branch, isText) && opt(c.edited, listOf(isFile)) && opt(c.also, listOf(isFile)) &&
    opt(c.untracked, listOf((u) => isObj(u) && isText(u.path) && opt(u.bytes, isTime))) && opt(c.more, isU32) && opt(c.commits, isU32) &&
    opt(c.unknown, oneOf(['no_repository', 'no_base', 'git_failed'])) &&
    opt(v.checks, listOf(isCheck)) && opt(v.risks, listOf(isRisk)) && oneOf(['done', 'ended', 'reviewed', 'changes_asked'])(v.state);
  return ok ? (v as unknown as Review) : null;
}

// ---- The view ----

/** Rows shown per group before "+N more" (§2.1: at most 8). */
export const ROWS_SHOWN = 8;

/** What the view needs to know beyond the review: names, chips and clock times. */
export interface ReviewContext {
  /** This session's short name ("S02"). */
  name: string;
  /** Another session's chip number in this project, if it has a tab here. */
  chipOf: (session: SessionId) => number | undefined;
  /** A clock time ("14:02"). */
  clock: (at: number) => string;
}

export interface FileChip {
  kind: 'eol' | 'also' | 'elsewhere' | 'new' | 'binary';
  text: string;
  /** For `also` and `elsewhere`: the other sessions' chips (or none when they have no tab here). */
  chips?: number[];
  title?: string;
}

export interface FileRow {
  /** `old → new` for a rename. */
  path: string;
  /** "+88 −20", or empty (binary, new: said by a chip). */
  counts: string;
  chips: FileChip[];
  /** The full path and who named it, for the tooltip. */
  title: string;
}

export interface FileGroup {
  label: string;
  /** The words under the label, if any ("not by S02's edit tools"). */
  note?: string;
  rows: FileRow[];
}

export interface CheckRow {
  state: CheckState;
  text: string;
  sub: string;
  stale?: string;
}

/** A risk's glyph, from the status vocabulary (DESIGN §7; the plan's §2.4). */
export type RiskGlyph = Extract<SessionState, 'needsYou' | 'failed' | 'ended' | 'idle'>;

export interface RiskRow {
  glyph: RiskGlyph;
  text: string;
  evidence: string;
}

export interface ReviewView {
  /** "Since your Approve at 14:00", "Since the conversation began". */
  window: string;
  /** Where the changes are counted from, for the tooltip. */
  base: string;
  asked: { first?: string; last?: string; more?: string } | { missing: string };
  changes: {
    /** "5 files · +142 −37", or null when git said nothing. */
    summary: string | null;
    place: string;
    unknown?: string;
    groups: FileGroup[];
    untracked?: { text: string; title: string };
    commits?: string;
    more?: string;
  };
  /** Null: no run seen. */
  checks: CheckRow[] | null;
  risks: RiskRow[];
  /** What "None found" looked at (its tooltip). */
  risksChecked: string;
}

const RISK_GLYPH: Record<RiskKind, RiskGlyph> = {
  conflict: 'needsYou', operation: 'needsYou', also_edited: 'needsYou', edited_shared: 'needsYou',
  checks_failed: 'failed', child_failed: 'failed',
  background_lost: 'ended', tool_interrupted: 'ended',
  also_elsewhere: 'idle', no_checks_after_edit: 'idle', eol_only: 'idle', stash_changed: 'idle', uncommitted: 'idle',
};

const plural = (n: number, one: string, many = `${one}s`): string => `${n} ${n === 1 ? one : many}`;

/** "4.2 KB", "812 B", "1.3 MB". */
export function sizeWords(bytes: number): string {
  if (bytes < 1000) return `${bytes} B`;
  if (bytes < 1_000_000) return `${(bytes / 1000).toFixed(1)} KB`;
  return `${(bytes / 1_000_000).toFixed(1)} MB`;
}

function counts(f: FileStat): string {
  if (f.binary || f.added === undefined || f.removed === undefined) return '';
  return `+${f.added} −${f.removed}`;
}

function fileRow(f: FileStat, ctx: ReviewContext, claimed: boolean): FileRow {
  const chips: FileChip[] = [];
  if (f.new) chips.push({ kind: 'new', text: 'new' });
  if (f.binary) chips.push({ kind: 'binary', text: 'binary' });
  if (f.eol_only) chips.push({ kind: 'eol', text: 'line endings only', title: 'Its whole change is line endings: flagged, never fixed' });
  const chipsOf = (ids: SessionId[]): number[] => ids.map(ctx.chipOf).filter((n): n is number => n !== undefined);
  if (f.also_by?.length) chips.push({ kind: 'also', text: 'also', chips: chipsOf(f.also_by), title: `Also edited by ${plural(f.also_by.length, 'other session')} in this folder` });
  if (f.also_elsewhere?.length) chips.push({ kind: 'elsewhere', text: 'also elsewhere', chips: chipsOf(f.also_elsewhere), title: `Also edited in ${plural(f.also_elsewhere.length, 'other copy', 'other copies')}: merging both may conflict` });
  const path = f.old_path ? `${f.old_path} → ${f.path}` : f.path;
  const by = claimed ? (f.child ? `named by ${ctx.name}'s subagent "${f.child}"` : `named by ${ctx.name}'s edit calls`) : `no edit call of ${ctx.name} named it`;
  return { path, counts: counts(f), chips, title: `${path}\n${by}` };
}

/** The protocol's review as the expanded card shows it. */
export function reviewView(r: Review, ctx: ReviewContext): ReviewView {
  const w = r.window;
  const window =
    w.base_kind === 'checkpoint' && w.from_at !== undefined ? `Since your Approve at ${ctx.clock(w.from_at)}` :
    w.from_at !== undefined ? `Since the conversation began at ${ctx.clock(w.from_at)}` : 'Since the conversation began';
  const baseFrom = w.base_kind === 'checkpoint' ? 'your last Approve' : w.base_kind === 'spawn' ? 'the tab\'s start' : w.base_kind === 'worktree_origin' ? 'where its own copy began' : null;
  const base = w.base ? `Changes counted from ${w.base.slice(0, 7)}${baseFrom ? `, ${baseFrom}` : ''}` : 'No commit to count changes from';

  const a = r.asked;
  const asked: ReviewView['asked'] = a.missing
    ? { missing: a.missing === 'not_linked' ? 'Not available: the tab is not linked to a conversation' : 'Not available (transcript removed)' }
    : {
        ...(a.first !== undefined ? { first: a.first } : {}),
        ...(a.last !== undefined && a.last !== a.first ? { last: a.last } : {}),
        ...(a.more ? { more: plural(a.more, 'more prompt') } : {}),
      };

  const c = r.changes;
  const own = c.place === 'own_copy';
  const edited = c.edited ?? [];
  const also = c.also ?? [];
  const untracked = c.untracked ?? [];
  const groups: FileGroup[] = [];
  if (edited.length) groups.push({ label: own ? 'In its own copy' : `Edited by ${ctx.name}`, rows: edited.map((f) => fileRow(f, ctx, true)) });
  if (also.length) groups.push({ label: 'Also changed in this folder', note: `not by ${ctx.name}'s edit tools`, rows: also.map((f) => fileRow(f, ctx, false)) });
  const listed = [...edited, ...also];
  const files = listed.length + untracked.length + (c.more ?? 0);
  const add = listed.reduce((n, f) => n + (f.binary ? 0 : (f.added ?? 0)), 0);
  const del = listed.reduce((n, f) => n + (f.binary ? 0 : (f.removed ?? 0)), 0);
  const UNKNOWN = { no_repository: 'Not in a git repository', no_base: 'Not known: no commit to count from yet (an Approve starts one)', git_failed: 'Not known: git could not be read' };
  const bytes = untracked.reduce((n, u) => n + (u.bytes ?? 0), 0);
  const changes: ReviewView['changes'] = {
    summary: c.unknown ? null : files === 0 ? 'No files changed' : `${plural(files, 'file')}${listed.length ? ` · +${add} −${del}` : ''}`,
    place: own ? `in its own copy${c.branch ? ` · ${c.branch}` : ''}` : 'in the shared copy',
    ...(c.unknown ? { unknown: UNKNOWN[c.unknown] } : {}),
    groups,
    ...(untracked.length
      ? { untracked: { text: `${plural(untracked.length, 'untracked file')}${bytes ? ` · ${sizeWords(bytes)}` : ''}${own ? '' : `, not named by ${ctx.name}`}`, title: untracked.map((u) => u.path).join('\n') } }
      : {}),
    ...(c.commits ? { commits: `${plural(c.commits, 'commit')} since the base` } : {}),
    ...(c.more ? { more: `${plural(c.more, 'more file')} not listed` } : {}),
  };

  const checks = (r.checks ?? []).map((k): CheckRow => {
    const word = { running: 'Running', passed: 'Passed', failed: 'Failed', finished: 'Finished, no result seen' }[k.state];
    const n: string[] = [];
    if (k.passed !== undefined) n.push(`${k.passed} passed`);
    if (k.failed !== undefined) n.push(`${k.failed} failed`);
    if (k.total !== undefined) n.push(`of ${k.total}`);
    const stale = k.edits_after ? `stale: ${plural(k.edits_after, 'edit')} after the run` : k.stale ? 'stale: the folder changed after the run' : undefined;
    return { state: k.state, text: `${k.runner}: ${n.length ? `${word} · ${n.join(' ')}` : word}`, sub: `${k.command} · ${ctx.clock(k.at)}`, ...(stale ? { stale } : {}) };
  });

  return {
    window,
    base,
    asked,
    changes,
    checks: checks.length ? checks : null,
    risks: (r.risks ?? []).map((k) => ({ glyph: RISK_GLYPH[k.kind], text: k.text, evidence: k.evidence })),
    risksChecked: 'Looked for: a conflict or an operation in progress, background work lost, files another session also touched, edits outside its own copy, the checks, line-ending-only changes, the shared stash, uncommitted work, failed subagents',
  };
}

/** A session's short name from the supervisor's title ("S02 · Claude" → "S02"). */
export const shortName = (title: string): string => title.split(' · ')[0] || title;
