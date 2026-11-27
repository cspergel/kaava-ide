// The offline summary (the phone companion plan, CP12): the last workspace at Minimal level, so
// the app can show something while the PC sleeps or can't be reached. Minimal is the project's
// name, the tab's chip, its state and its time: never a title, a prompt, a review, a Peek frame, a
// path or the PC's name. Unpair (Task 9) erases it.
import type { SessionState } from './shared';
import type { WorkspaceView } from './model';

export const SUMMARY_KEY = 'kaava.phone.summary';

export interface SummaryRow {
  project: string;
  tab: string;
  state: SessionState;
  word: string;
  at?: number;
}

export interface Summary {
  v: 1;
  /** When the PC last spoke. */
  at: number;
  rows: SummaryRow[];
}

/** localStorage, or a stand-in in tests. */
export interface KeyValue {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
}

const ORDER: Record<SessionState, number> = { needsYou: 0, failed: 1, done: 2, working: 3, idle: 4, starting: 4, ended: 4 };

/** The view at Minimal level, in the workspace's order (Needs you, Failed, Done, Working, the rest). */
export function summarize(v: WorkspaceView): Summary {
  const g = v.groups;
  const rows = [...g.needsYou, ...g.failed, ...g.done, ...g.working, ...g.rest].map((s): SummaryRow => ({
    project: s.projectName, tab: s.tab, state: s.state, word: s.word, ...(s.at !== undefined ? { at: s.at } : {}),
  }));
  return { v: 1, at: v.lastAt ?? 0, rows };
}

/** Keeps the summary's text; storage that throws keeps nothing (the app works without it). */
export function saveSummary(storage: KeyValue, text: string): void {
  try {
    storage.setItem(SUMMARY_KEY, text);
  } catch {
    /* storage unavailable */
  }
}

const STATES: readonly string[] = ['starting', 'working', 'idle', 'needsYou', 'done', 'failed', 'ended'];
const isRow = (r: unknown): r is SummaryRow => {
  if (typeof r !== 'object' || r === null) return false;
  const o = r as Record<string, unknown>;
  return typeof o.project === 'string' && typeof o.tab === 'string' && /^S\d{2,}$/.test(o.tab) && typeof o.state === 'string' && STATES.includes(o.state) &&
    typeof o.word === 'string' && (o.at === undefined || Number.isSafeInteger(o.at)) && Object.keys(o).every((k) => ['project', 'tab', 'state', 'word', 'at'].includes(k));
};

/** The kept summary, or null (none, unreadable, or anything but exactly a summary). */
export function loadSummary(storage: KeyValue): Summary | null {
  try {
    const v: unknown = JSON.parse(storage.getItem(SUMMARY_KEY) ?? 'null');
    if (typeof v !== 'object' || v === null) return null;
    const s = v as Record<string, unknown>;
    if (s.v !== 1 || !Number.isSafeInteger(s.at) || !Array.isArray(s.rows) || !s.rows.every(isRow)) return null;
    const rows = [...(s.rows as SummaryRow[])].sort((a, b) => ORDER[a.state] - ORDER[b.state]);
    return { v: 1, at: s.at as number, rows };
  } catch {
    return null;
  }
}
