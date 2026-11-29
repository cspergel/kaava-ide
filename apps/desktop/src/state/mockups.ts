// Mockups, shots and the inbox on the desktop (docs/plans/2026-11-29-change-requests-and-mockups.md,
// §3.3, §3.5-§3.7, §5; the wire types in state/cosChangeTypes.ts): pure checks and one small hub,
// imported only by the lazy chunks (the Change or add… sheet, the compare overlay, the review's Look
// row). No signal, no protocol, no timer: the runs chunk hands this hub the four replies
// (`runsLink.mockups`), and a view re-renders on `subscribe`.
//
// - **The inbox is Kaava's own folder, never the project** (R3, CM2): a dropped file goes as its
//   path (Tauri's drag-drop gives it), a picked or pasted one as its bytes; the supervisor stages it
//   and answers `inbox_staged`. Nothing here writes a file.
// - **Images are read on an open only** (`readImage`: the overlay, the Look row), each reply kept
//   for the window, never watched.
// - **Checked whole:** the cos message's `mockups`, `shots`, the review's `look` pairs and `scores`,
//   and the feasibility lines; a field of the wrong kind refuses its list (nothing half-shown), an
//   enum word this build doesn't know is `unknown`.
import { useEffect, useState } from 'preact/hooks';
import { runsLink } from '../runs';
import type { Criterion, LookPair, MockupEntry, MockupFileKind, MockupsServerMsg, ReviewScore, ShotEntry } from './cosChangeTypes';
import { LOOK_VERDICTS, MOCKUP_KINDS, SCORE_AXES } from './cosChangeTypes';

type O = Record<string, unknown>;
const isObj = (v: unknown): v is O => typeof v === 'object' && v !== null && !Array.isArray(v);
const str = (v: unknown): v is string => typeof v === 'string';
const n = (v: unknown): v is number => typeof v === 'number' && Number.isSafeInteger(v) && v >= 0;
const opt = (v: unknown, f: (x: unknown) => boolean): boolean => v === undefined || f(v);
const optB = (v: unknown): boolean => v === undefined || typeof v === 'boolean';
const word = <T extends string>(v: unknown, names: readonly T[]): T => ((names as readonly string[]).includes(v as string) ? (v as T) : ('unknown' as T));
/** A list checked whole: null if one entry is not what it says. */
const list = <T,>(v: unknown, f: (x: O) => boolean, map: (x: O) => T): T[] | null => (v === undefined ? [] : Array.isArray(v) && v.every((x) => isObj(x) && f(x)) ? (v as O[]).map(map) : null);

// ---- The cos message's mockups and shots (§3.3; FEATURE_MOCKUPS) ----

export function checkMockups(cos: unknown): { mockups: MockupEntry[]; shots: ShotEntry[]; error?: string } | null {
  if (!isObj(cos)) return null;
  const mockups = list(
    cos.mockups,
    (m) => str(m.screen) && str(m.file) && n(m.bytes) && ['added', 'change', 'source', 'superseded_by'].every((k) => opt(m[k], str)) && opt(m.w, n) && opt(m.h, n) && optB(m.current) && optB(m.missing),
    (m) => ({ ...m, kind: word(m.kind, MOCKUP_KINDS) }) as unknown as MockupEntry,
  );
  const shots = list(cos.shots, (s) => str(s.file) && opt(s.screen, str) && opt(s.ticket, str) && opt(s.at, n) && opt(s.w, n) && opt(s.h, n) && optB(s.before_mockup), (s) => s as unknown as ShotEntry);
  const e = cos.mockups_error;
  if (!mockups || !shots || !(e === undefined || (isObj(e) && str(e.message)))) return null;
  return { mockups, shots, ...(isObj(e) ? { error: `${e.line !== undefined ? `line ${e.line}: ` : ''}${e.message as string}` } : {}) };
}

/** Each screen's current mockup (its entry with no `superseded_by`), in the index's order. */
export const currentScreens = (m: readonly MockupEntry[]): string[] => [...new Set(m.filter((x) => x.current !== false && !x.superseded_by).map((x) => x.screen))];

// ---- The review's Look pairs and scores (§3.5, "Decided 2026-11-29") ----

const criterion = (c: O): boolean => str(c.name) && n(c.score) && c.score >= 1 && c.score <= 5 && opt(c.reason, str);
const criteria = (v: unknown): Criterion[] | null => list(v, criterion, (c) => c as unknown as Criterion);

export function checkLook(v: unknown): LookPair[] | null {
  return list(
    v,
    (p) => str(p.screen) && opt(p.mockup, str) && opt(p.shot, str) && typeof p.mockup_found === 'boolean' && typeof p.shot_found === 'boolean' && opt(p.more, n) &&
      list(p.notes, (x) => str(x.text) && opt(x.area, str) && opt(x.ticket, str), (x) => x) !== null,
    (p) => ({ ...p, verdict: word(p.verdict, LOOK_VERDICTS), notes: ((p.notes ?? []) as O[]).map((x) => ({ ...x, severity: word(x.severity, ['high', 'medium', 'low'] as const) })) }) as unknown as LookPair,
  );
}

export function checkScores(v: unknown): ReviewScore[] | null {
  return list(v, (s) => str(s.screen) && criteria(s.criteria) !== null, (s) => ({ ...s, axis: word(s.axis, SCORE_AXES), criteria: criteria(s.criteria)! }) as unknown as ReviewScore);
}

/** A screen's three judged scores, each the mean of its criteria (1 decimal), with every reason. */
export interface Judged {
  axis: 'look' | 'usability' | 'feasibility';
  score: string;
  criteria: Criterion[];
}

/** 4.2 from criteria 4, 5, 3, 4, 5. */
const mean = (c: readonly Criterion[]): string => (c.reduce((k, x) => k + x.score, 0) / c.length).toFixed(1);

/**
 * The judged scores of `screen`: Look (the Spec review's), Usability (the Standards review's) and
 * Feasibility (the lead's newest `feasibility` line for it). An axis with no criterion is left out:
 * no score is ever made up.
 */
export function judged(screen: string, scores: readonly ReviewScore[], feasibility: readonly { screen?: string; criteria?: Criterion[] }[]): Judged[] {
  const out: Judged[] = [];
  for (const axis of ['look', 'usability'] as const) {
    const c = scores.find((s) => s.axis === axis && s.screen === screen)?.criteria ?? [];
    if (c.length) out.push({ axis, score: mean(c), criteria: c });
  }
  const f = [...feasibility].reverse().find((l) => l.screen === screen && l.criteria?.length)?.criteria;
  if (f && criteria(f)) out.push({ axis: 'feasibility', score: mean(f), criteria: f });
  return out;
}

export const AXIS_WORD: Record<Judged['axis'], string> = { look: 'Look', usability: 'Usability', feasibility: 'Feasibility' };

/** "Look 4.2 · Usability 3.8 · Feasibility 4.5 (judged)": never without its label. */
export const judgedWords = (j: readonly Judged[]): string => (j.length ? `${j.map((x) => `${AXIS_WORD[x.axis]} ${x.score}`).join(' · ')} (judged)` : '');

// ---- Staging (§3.6) ----

/** The file types the inbox takes (§3.3), and its caps: 10 files a sheet, 20 MB each. */
export const TYPES = ['.png', '.jpg', '.jpeg', '.webp', '.gif', '.svg', '.html', '.htm'];
export const MAX_FILES = 10;
export const MAX_BYTES = 20_000_000;
/** A mockup over this is committed with the goal: said on its row before the send (Risks). */
export const LARGE = 5_000_000;

/** Why a file can't be staged (none: it can), as the zone says it. */
export function refusal(name: string, bytes: number | undefined, count: number): string | null {
  const ext = /\.[^.\\/]+$/.exec(name.toLowerCase())?.[0] ?? '';
  if (!TYPES.includes(ext)) return `${name}: only images and HTML (${TYPES.join(' ')})`;
  if (bytes !== undefined && bytes > MAX_BYTES) return `${name}: over 20 MB`;
  if (count >= MAX_FILES) return `${name}: 10 files at most`;
  return null;
}

/** The supervisor's own refusals in words. */
export const REFUSED: Record<string, string> = {
  too_large: 'over 20 MB', too_many: '10 files at most', wrong_type: 'only images and HTML', not_found: 'not found', unreadable: "can't be read",
};

/** A screen name from a file name: "Themes v2.PNG" → "themes-v2". */
export const screenOf = (name: string): string =>
  name.replace(/\.[^.]+$/, '').toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-+|-+$/g, '').slice(0, 40) || 'screen';

/** 1258291 → "1.3 MB", 38912 → "39 KB". */
export const sizeWords = (b: number): string => (b >= 1e6 ? `${(b / 1e6).toFixed(1)} MB` : `${Math.max(1, Math.round(b / 1e3))} KB`);

export interface Staged {
  /** The name it came with (in memory and in the prompt only, never in a path). */
  name: string;
  screen: string;
  replaces?: string;
  /** The supervisor's answer, once it came. */
  id?: string;
  path?: string;
  sha256?: string;
  bytes?: number;
  kind?: MockupFileKind;
  w?: number;
  h?: number;
  refused?: string;
}

/** Bytes as base64, in slices (a 20 MB picture's spread would overflow the stack). */
export function base64(buf: ArrayBuffer): string {
  const b = new Uint8Array(buf);
  let s = '';
  for (let i = 0; i < b.length; i += 0x8000) s += String.fromCharCode(...b.subarray(i, i + 0x8000));
  return btoa(s);
}

// ---- The hub ----

type Listener = () => void;
const listeners = new Set<Listener>();
/** The staged rows waiting for their answer, by project and name (oldest first). */
const waiting = new Map<string, Staged[]>();
/** Each project's inbox as the supervisor last said it (`inbox_state`). */
export const inbox = new Map<string, { id: string; name?: string; state: string; copied_to?: string }[]>();
/** Each image read, by `project\npath` (kept for the window). */
export const images = new Map<string, Extract<MockupsServerMsg, { type: 'image' }>>();
/** The last capture handed to the lead and staged (`capture_hand`'s `inbox_staged`), by project. */
export const handed = new Map<string, Extract<MockupsServerMsg, { type: 'inbox_staged' }>>();
/** The last capture's answer, by project. */
export const captures = new Map<string, Extract<MockupsServerMsg, { type: 'captured' }>>();

/** Calls `f` after each reply this hub takes; returns its removal. */
export function subscribe(f: Listener): () => void {
  listeners.add(f);
  return () => listeners.delete(f);
}

/** Re-renders the calling view on each inbox, image or capture reply. */
export function useMockups(): void {
  const [, tick] = useState(0);
  useEffect(() => subscribe(() => tick((k) => k + 1)), []);
}

/** One reply (the runs chunk's `take`): kept, then every view told. */
export function take(m: Record<string, unknown>): void {
  const p = str(m.project) ? m.project : '';
  if (m.type === 'inbox_staged' && str(m.name)) {
    const k = `${p}\n${m.name}`;
    const row = waiting.get(k)?.shift();
    if (row) Object.assign(row, m.refused ? { refused: REFUSED[m.refused as string] ?? String(m.refused) } : { id: m.id, path: m.path, sha256: m.sha256, bytes: m.bytes, kind: m.kind, w: m.w, h: m.h });
    // A capture handed to the lead (capture_hand): its unsealed copy, staged.
    else handed.set(p, m as Extract<MockupsServerMsg, { type: 'inbox_staged' }>);
  } else if (m.type === 'inbox_state') inbox.set(p, Array.isArray(m.entries) ? (m.entries as O[]).filter((e) => str(e.id) && str(e.state)).map((e) => e as { id: string; state: string }) : []);
  else if (m.type === 'image' && str(m.path)) images.set(`${p}\n${m.path}`, m as Extract<MockupsServerMsg, { type: 'image' }>);
  else if (m.type === 'captured') captures.set(p, m as Extract<MockupsServerMsg, { type: 'captured' }>);
  for (const f of listeners) f();
}

runsLink.mockups = take;

const send = (m: Record<string, unknown> & { type: string }): void => runsLink.send?.(m);

/** Stages `row` for `project`, from Tauri's dropped path or the page's bytes (§3.6). Writes nothing itself. */
export function stage(project: string, row: Staged, from: { path: string } | { bytes: string }): void {
  const k = `${project}\n${row.name}`;
  waiting.set(k, [...(waiting.get(k) ?? []), row]);
  send({ type: 'inbox_stage', project, from, name: row.name });
}

/** Remove: the staged copy deleted by the supervisor (§3.6). */
export const unstage = (row: Staged): void => void (row.id && send({ type: 'inbox_remove', id: row.id }));

/** An image's bytes, asked for once on an open (never watched); `undefined` until it comes. */
export function readImage(project: string, path: string): Extract<MockupsServerMsg, { type: 'image' }> | undefined {
  const k = `${project}\n${path}`;
  const got = images.get(k);
  if (!got && !asked.has(k)) {
    asked.add(k);
    send({ type: 'image_read', project, path });
  }
  return got;
}
const asked = new Set<string>();

/** Forgets every image read (a new connection, Clear all, the tests): the next open asks again. */
export function forgetImages(): void {
  images.clear();
  asked.clear();
}

/** A row's state from the inbox: "copied ✓ · mockups/…" once the lead's copy was seen (same hash). */
export function copiedTo(project: string, row: Staged): string | null {
  const e = row.id ? inbox.get(project)?.find((x) => x.id === row.id) : undefined;
  return e?.state === 'copied' ? (e.copied_to ?? 'copied') : null;
}

// ---- Capture (§3.7) ----

/** A target Kaava may capture: http(s) on this PC's loopback, or a file path (the supervisor checks it is under the project). */
export function captureTarget(typed: string): { url: string } | { file: string } | null {
  const t = typed.trim();
  if (/^[a-z]:[\\/]/i.test(t)) return { file: t };
  if (/^file:\/+[a-z]:\//i.test(t)) return { file: decodeURI(t.replace(/^file:\/+/i, '')) };
  try {
    const u = new URL(t);
    return /^https?:$/.test(u.protocol) && ['localhost', '127.0.0.1', '[::1]'].includes(u.hostname) ? { url: u.href } : null;
  } catch {
    return null;
  }
}

/** A URL's origin ("http://localhost:5173"), the per-project OK's key. */
export const originOf = (url: string): string => new URL(url).origin;

export function capture(project: string, target: { url: string } | { file: string }, w: number, h: number, screen?: string): void {
  captures.delete(project);
  send({ type: 'capture', project, target, w, h, ...(screen ? { screen } : {}) });
}
export const allowOrigin = (project: string, origin: string): void => send({ type: 'capture_allow', project, origin });
export const handCapture = (id: string): void => send({ type: 'capture_hand', id });
