// A tab's tasks as the PC tells them (crates/kaava-ipc/src/remote.rs `RemoteTask`; `task.rs`), and their
// words. An agent works on each in its own copy of the project; the phone looks and gives, and only
// the PC brings anything in. No DOM here.
import type { Mark } from './client';

type Obj = Record<string, unknown>;
/** `rested`: this page's own, when the PC's window is closed and the agent has stopped since. */
export type Stage = 'making' | 'not_begun' | 'working' | 'needs_you' | 'counting' | 'nothing' | 'ready' | 'bringing' | 'brought_in' | 'conflict' | 'failed' | 'gone' | 'rested' | 'unknown';
export type Agent = 'claude' | 'codex' | 'grok';
/** Each agent's name. Another agent is one line here and in `Agent`, and its colour in `remote.css`. */
export const NAME: Record<Agent, string> = { claude: 'Claude', codex: 'Codex', grok: 'Grok' };
export const isAgent = (x: unknown): x is Agent => typeof x === 'string' && Object.hasOwn(NAME, x);

export interface Task {
  /** The PC's number for it. */
  id: number;
  /** Its agent's tab, and the one it was given from. */
  tab: number | null;
  lead: number | null;
  title: string;
  agent: Agent | null;
  stage: Stage;
  why: string | null;
  files: number;
  added: number;
  removed: number;
  /** Changes with what it changed, whatever the counts say; null: none told. */
  mark: string | null;
  /** Other tasks that changed files this one changed too. */
  same: Array<{ title: string; files: string[] }>;
}
export interface Changed {
  path: string;
  was: string | null;
  kind: 'changed' | 'new' | 'deleted' | 'renamed';
  /** Null for a file that is no text. */
  added: number | null;
  removed: number | null;
  /** Its lines, `@@` between places; null: not sent (no text, or past what a phone is sent). */
  diff: string[] | null;
}
/** What a task changed, read just now. */
export interface Seen {
  files: Changed[];
  /** Files past the ones named. */
  more: number;
  /** Some of the diff is only on the PC. */
  cut: boolean;
  why: string | null;
  gone: boolean;
}

/** The longest task, in UTF-16 units: `MAX_REVIEW_ASK` in crates/kaava-ipc/src/agents.rs. */
export const MAX_TASK = 14_000;

const STAGES: Stage[] = ['making', 'not_begun', 'working', 'needs_you', 'counting', 'nothing', 'ready', 'bringing', 'brought_in', 'conflict', 'failed', 'gone'];
const KINDS: Array<Changed['kind']> = ['changed', 'new', 'deleted', 'renamed'];
const count = (v: unknown): number => (typeof v === 'number' && Number.isFinite(v) && v > 0 ? v : 0);
const id = (v: unknown): number | null => (typeof v === 'number' && Number.isFinite(v) ? v : null);
const words = (v: unknown): string | null => (typeof v === 'string' && v ? v : null);
const list = (v: unknown): Obj[] => (Array.isArray(v) ? (v as unknown[]).filter((x): x is Obj => typeof x === 'object' && x !== null) : []);
export const agents = (v: unknown): Agent[] => (Array.isArray(v) ? v.filter(isAgent) : []);

export function tasks(v: unknown): Task[] {
  return list(v).flatMap((t) => {
    const n = id(t.id);
    if (n === null) return [];
    return {
      id: n,
      tab: id(t.session_id),
      lead: id(t.lead),
      title: words(t.title) ?? 'Task',
      agent: agents([t.agent])[0] ?? null,
      stage: STAGES.includes(t.stage as Stage) ? (t.stage as Stage) : 'unknown',
      why: words(t.why),
      files: count(t.files),
      added: count(t.added),
      removed: count(t.removed),
      mark: words(t.mark),
      same: list(t.same).map((s) => ({ title: words(s.title) ?? 'Another task', files: Array.isArray(s.files) ? s.files.filter((f): f is string => typeof f === 'string') : [] })),
    };
  });
}

export function seen(m: Obj): Seen {
  const c = (typeof m.changes === 'object' && m.changes !== null ? m.changes : null) as Obj | null;
  const diffs = byFile(words(c?.diff) ?? '');
  const files = list(c?.files).flatMap((f): Changed | [] => {
    const path = words(f.path);
    if (!path) return [];
    const text = f.added !== undefined || f.removed !== undefined;
    return { path, was: words(f.old_path), kind: KINDS.find((k) => k === f.kind) ?? 'changed', added: text ? count(f.added) : null, removed: text ? count(f.removed) : null, diff: diffs.get(path) ?? null };
  });
  return { files, more: count(c?.more), cut: c?.diff_cut === true, why: c ? null : (words(m.why) ?? "The PC couldn't read it"), gone: m.gone === true };
}

/** Git quotes a path with characters of its own: "a/caf\303\251.txt". */
function unquote(p: string): string {
  if (!p.startsWith('"') || !p.endsWith('"')) return p;
  const bytes: number[] = [];
  const s = p.slice(1, -1);
  for (let i = 0; i < s.length; i += 1) {
    if (s[i] !== '\\') {
      bytes.push(...new TextEncoder().encode(String.fromCodePoint(s.codePointAt(i)!)));
      if (s.codePointAt(i)! > 0xffff) i += 1;
      continue;
    }
    const oct = /^[0-7]{3}/.exec(s.slice(i + 1));
    if (oct) bytes.push(parseInt(oct[0], 8));
    else bytes.push(({ t: 9, n: 10, r: 13 } as Record<string, number>)[s[i + 1]] ?? s.charCodeAt(i + 1));
    i += oct ? 3 : 1;
  }
  return new TextDecoder().decode(new Uint8Array(bytes));
}

/** A unified diff's lines by file, each place it changed begun by `@@` but the first. */
export function byFile(diff: string): Map<string, string[]> {
  const out = new Map<string, string[]>();
  let from = '';
  let at: string[] | null = null;
  for (const l of diff.split('\n')) {
    if (l.startsWith('diff --git ')) {
      at = null;
      from = '';
    } else if (at === null && l.startsWith('--- ')) from = unquote(l.slice(4).replace(/\t$/, ''));
    else if (at === null && l.startsWith('+++ ')) {
      const to = unquote(l.slice(4).replace(/\t$/, ''));
      const path = (to === '/dev/null' ? from : to).replace(/^[ab]\//, '');
      out.set(path, (at = []));
    } else if (at && l.startsWith('@@')) at.length > 0 && at.push('@@');
    else if (at && /^[ +-]/.test(l)) at.push(l);
  }
  return out;
}

const WORDS: Record<Stage, string> = {
  making: 'Making its copy',
  not_begun: 'Not started',
  working: 'Working',
  needs_you: 'Needs you',
  counting: 'Reading its changes',
  nothing: 'Finished, nothing changed',
  ready: 'Ready to look at',
  bringing: 'Being brought in at the PC',
  brought_in: 'Brought in',
  conflict: "Couldn't be brought in",
  failed: 'Failed',
  gone: 'Its copy is gone',
  rested: 'Finished',
  unknown: 'Open it to see',
};
export const stageWords = (t: Task): string => WORDS[t.stage];
export const stageMark = (t: Task): Mark => {
  switch (t.stage) {
    case 'needs_you':
    case 'conflict':
      return 'need';
    case 'making':
    case 'working':
    case 'counting':
    case 'bringing':
      return 'work';
    case 'ready':
    case 'rested':
      return 'done';
    case 'failed':
    case 'gone':
      return 'fail';
    default:
      return 'idle';
  }
};
/** A task on its card in the chat: who, and how far. */
export function cardWords(t: Task): string {
  const who = t.agent ? NAME[t.agent] : 'Its agent';
  const files = t.files === 0 ? '' : ` · ${t.files === 1 ? '1 file' : `${t.files} files`}`;
  switch (t.stage) {
    case 'making':
      return `${who} is getting its own copy`;
    case 'working':
      return `${who} is working on it, in its own copy`;
    case 'needs_you':
      return `${who} needs you`;
    case 'ready':
    case 'rested':
      return `${who} finished${files}`;
    case 'nothing':
      return `${who} finished, nothing changed`;
    case 'failed':
      return `${who} failed`;
    default:
      return `${who} · ${WORDS[t.stage].replace(/^./, (x) => x.toLowerCase())}${files}`;
  }
}
/** More than its state says, in a sentence; '' when there is none. */
export function stageMore(t: Task): string {
  switch (t.stage) {
    case 'conflict':
      return 'Your project changed in the same places, so nothing of it was brought in. Look at it on the PC.';
    case 'failed':
      return t.why ? `${t.why}.` : '';
    case 'not_begun':
      return 'Its agent may be asking something first. Open its chat to see.';
    case 'gone':
      return 'The folder it worked in is no longer on the PC.';
    default:
      return '';
  }
}

const RANK: Mark[] = ['need', 'fail', 'done', 'work', 'idle'];
/** What waits for the user first; else as the PC lists them. */
export const inOrder = (all: Task[]): Task[] => [...all].sort((a, b) => RANK.indexOf(stageMark(a)) - RANK.indexOf(stageMark(b)));
/** "1 needs you · 2 ready · 1 working": what is worth knowing of all of them. */
export function summary(all: Task[]): string {
  const n = (...s: Stage[]): number => all.filter((t) => s.includes(t.stage)).length;
  const part = (k: number, one: string, many = one): string => (k === 0 ? '' : `${k} ${k === 1 ? one : many}`);
  return (
    [part(n('needs_you'), 'needs you', 'need you'), part(n('failed', 'gone'), 'failed'), part(n('conflict'), "couldn't be brought in"), part(n('ready'), 'ready'), part(n('making', 'working', 'counting', 'bringing'), 'working'), part(n('not_begun'), 'not started'), part(n('nothing', 'rested', 'brought_in', 'unknown'), 'finished')].filter(Boolean).join(' · ')
  );
}
/** Which other tasks changed which of the same files; '' for none. */
export function alsoWords(t: Task): string {
  const files = (all: string[]): string => {
    const n = all.map((f) => f.slice(f.lastIndexOf('/') + 1));
    if (n.length === 0) return 'some of the same files';
    if (n.length > 3) return `${n.slice(0, 2).join(', ')} and ${n.length - 2} more`;
    return n.length === 1 ? n[0] : `${n.slice(0, -1).join(', ')} and ${n[n.length - 1]}`;
  };
  return t.same.length === 0 ? '' : `${t.same.map((s) => `“${s.title}” also changed ${files(s.files)}.`).join(' ')} Whichever is brought in second may not fit.`;
}

/** Why `text` can't be a task, or null: the PC's own rule. */
export function notATask(text: string): string | null {
  if (text.trim().startsWith('-')) return 'Start with a word, not a dash.';
  return text.length > MAX_TASK ? 'That is too long for one task.' : null;
}
/** As it goes: no character that is not text. */
export const cleanTask = (text: string): string => text.replace(/[\0-\x08\x0b\x0c\x0e-\x1f\x7f-\x9f]/g, '').trim();
