// A project's chats on the phone (docs/design/phone-remote/DESIGN.md, 18c), pure: which one speaks for
// it on Home, which is its Claude and which its Codex, two of them told as one, and what came of a
// message sent to both.
import type { Chat, Kind, Refusal, Tab } from './client';
import { bits, type Bit } from './talk';
import { NAME, type Agent, type Task } from './tasks';

export const PROGRAM: Record<Kind, string> = { ...NAME, shell: 'Terminal' };
/** What a project is opened on: both its agents' chats as one, one agent's, or a terminal. */
export type Side = 'both' | Kind;
/** The two that "Together" shows as one conversation; another agent has a chat of its own beside it. */
export const PAIR: Agent[] = ['claude', 'codex'];

/**
 * What a project is opened on, of the agents with a chat in it (`has`) and those that ask or answered unread
 * (`news`): the two as one, unless only another agent has news. `null`: no agent has a chat.
 */
export function opensOn(has: Kind[], news: Kind[]): Side | null {
  const pair = PAIR.every((a) => has.includes(a));
  if (pair && (news.length === 0 || news.some((k) => (PAIR as Kind[]).includes(k)))) return 'both';
  return news[0] ?? has[0] ?? null;
}

// ---- which chat ----

const RANK = { need: 5, fail: 1, done: 0, work: 2, idle: 0 };
const rank = (t: Tab): number => (t.unseen ? (t.mark === 'fail' ? 4 : 3) : Math.max(RANK[t.mark], t.helpers > 0 ? RANK.work : 0));
/** The most pressing first: what asks (the longest waiting), failed, answered unread, at work; then the newest. */
export const pressing = (tabs: Tab[]): Tab[] => [...tabs].sort((a, b) => rank(b) - rank(a) || (a.mark === 'need' && b.mark === 'need' ? a.since - b.since : b.since - a.since));

/** When something last began, ended or was asked in any of them, by the PC's clock; 0: not known. */
export const lastOf = (tabs: Tab[]): number => Math.max(0, ...tabs.map((t) => t.last));
/** Those worked on last first; at the same time, in the order they came. */
export const newest = <T>(all: T[], tabs: (x: T) => Tab[]): T[] => [...all].sort((a, b) => lastOf(tabs(b)) - lastOf(tabs(a)));
/** "2 helpers still working"; none: "". */
export const helpersWords = (t: Tab): string => (t.helpers > 0 ? `${t.helpers} helper${t.helpers === 1 ? '' : 's'} still working` : '');

/**
 * The project's chat of one kind: the one picked, while it is there; else the most pressing that is not
 * a task's own (those have their cards). `opening` the project, one that asks, or answered unread, goes
 * before the one picked: it is what Home told of.
 */
export function current(tabs: Tab[], kind: Kind, tasks: Task[], picked?: number, opening = false): Tab | null {
  const all = pressing(tabs.filter((t) => t.kind === kind));
  const own = all.filter((t) => !tasks.some((x) => x.tab === t.id));
  const was = all.find((t) => t.id === picked);
  const first = all[0]?.mark === 'need' ? all[0] : own[0];
  if (opening && first && rank(first) >= 3 && (!was || rank(was) < rank(first))) return first;
  return was ?? own[0] ?? all[0] ?? null;
}

/** A project's line on Home: its most pressing chat's. `answered`: whether that one ever answered, as far as is known. */
export function lineOf(t: Tab, answered: boolean | null, more = 0): string {
  const who = t.kind === 'shell' ? t.name : PROGRAM[t.kind];
  if (t.mark === 'need') return `${who} ${t.label ?? 'is asking'}${more > 0 ? ` · ${more} more` : ''}`;
  if (t.mark === 'fail') return `${who} failed${t.exitCode ? ` with code ${t.exitCode}` : ''}`;
  if (t.mark === 'work') return `${who} is working…`;
  if (!t.alive) return `${who} has ended`;
  if (t.helpers > 0) return `${who}: ${helpersWords(t)}…`;
  if (t.kind === 'shell') return who;
  if (t.gist) return `${who}: ${t.gist}`;
  return t.unseen ? `${who} is done` : answered === false ? 'New chat' : who;
}

// ---- two chats as one ----

export interface One {
  tab: number;
  chat: Chat;
}
/** A message sent to several at once, and the last time each one's chat told then, by the PC's clock. */
export interface Round {
  text: string;
  /** Whom it was meant for; `tabs` are those that got it. */
  to: number[];
  tabs: Map<number, number>;
}
export type Line =
  | { kind: 'bit'; tab: number; bit: Bit; n: number; at: number | null; /** Whom it went to. */ to: number[]; /** Its speaker is new here, so it is named. */ named: boolean }
  /** What came before this is not here. */
  | { kind: 'more'; tab: number };

/** Two chats hold the same message this near each other: it went to both, whoever sent it. */
const SAME_MS = 60_000;
const flat = (s: string): string => s.replace(/\s+/g, ' ').trim();
/** The last time a chat tells. */
export const lastAt = (chat: Chat | null | undefined): number => Math.max(-1, ...(chat?.items ?? []).map((i) => ('at' in i && i.at) || -1));

/**
 * The chats in one line of time. Each keeps its own order: a bit is as late as what stands before it,
 * and one with no time of its own stands with what came before it (the first ones, with the first that
 * has one). At the same time the first chat goes first. A message both got is shown once, at the earlier.
 */
export function merged(ones: One[], rounds: Round[] = []): Line[] {
  type L = Extract<Line, { kind: 'bit' }> & { when: number; gone: boolean; met: boolean };
  const lists = ones.map((o): L[] => {
    const all = bits(o.chat.items);
    let when = all.find((b) => b.at !== null)?.at ?? 0;
    return all.map((bit, n) => ({ kind: 'bit', tab: o.tab, bit, n, at: bit.at, to: [o.tab], named: false, when: (when = Math.max(when, bit.at ?? when)), gone: false, met: false }));
  });
  const said = (l: L, text: string): boolean => !l.met && l.bit.kind === 'you' && flat(l.bit.text) === flat(text);
  const one = (hits: L[], to: number[]): void => {
    const first = hits.reduce((a, b) => (b.when < a.when ? b : a));
    for (const h of hits) Object.assign(h, { met: true, gone: h !== first });
    first.to = to;
  };
  const shown = ones.map((o) => o.tab);
  for (const r of rounds) {
    const to = shown.filter((t) => r.tabs.has(t));
    const hits = lists.flatMap((l, i) => (to.includes(shown[i]) ? (l.find((x) => said(x, r.text) && (x.at === null || x.at > r.tabs.get(shown[i])!)) ?? []) : []));
    if (hits.length > 0) one(hits, to);
  }
  for (const a of lists[0] ?? []) {
    if (a.bit.kind !== 'you' || a.met || a.at === null) continue;
    const b = lists.slice(1).flatMap((l) => l.find((x) => said(x, (a.bit as { text: string }).text) && x.at !== null && Math.abs(x.at - a.at!) <= SAME_MS) ?? []);
    if (b.length > 0) one([a, ...b], [a, ...b].map((x) => x.tab));
  }
  const out: Line[] = [];
  const at = lists.map(() => 0);
  let speaker: number | null = null;
  for (;;) {
    let i = -1;
    lists.forEach((l, k) => l[at[k]] && (i < 0 || l[at[k]].when < lists[i][at[i]].when) && (i = k));
    if (i < 0) return out;
    if (at[i] === 0 && ones[i].chat.more) out.push({ kind: 'more', tab: ones[i].tab });
    const { when: _w, gone, met: _m, ...l } = lists[i][at[i]];
    at[i] += 1;
    if (gone) continue;
    l.named = l.bit.kind !== 'you' && speaker !== l.tab;
    speaker = l.bit.kind === 'you' ? null : l.tab;
    out.push(l);
  }
}

// ---- a message to both ----

/** How a send went with one tab: it has it, it may have it, or why not. */
export type How = 'has' | 'maybe' | Refusal;
export interface Went {
  tab: number;
  /** Its agent. */
  name: string;
  how: How;
}
const WHY: Partial<Record<How, string>> = { asking: 'it is asking something', changed: 'its screen changed', ended: 'it has ended', no_session: 'its chat is gone', off: 'Kaava Remote is off on the PC', lines: 'it would run each line by itself, so send this in its own chat' };
/**
 * What the message box holds after a send. Whoever has the message is never sent it again: the text
 * stays only for the others, and the words say which.
 */
export function afterSend(text: string, went: Went[]): { draft: string; to: number[]; note: string } {
  const left = went.filter((w) => w.how !== 'has');
  if (left.length === 0) return { draft: '', to: [], note: '' };
  const has = went.filter((w) => w.how === 'has');
  const all = has.length === 0;
  const parts = left.map((w) => (w.how === 'maybe' ? `${w.name} may have it: the connection dropped. Check before you send it again.` : `${w.name} ${all ? "didn't get it" : "doesn't"}: ${WHY[w.how] ?? 'the PC refused it'}.`));
  if (all && left.length > 1 && left.every((w) => w.how === 'maybe')) parts.splice(0, 2, 'The connection dropped while this was being sent. Either may have it. Check before you send it again.');
  return { draft: text, to: left.map((w) => w.tab), note: [...has.map((w) => `${w.name} has it.`), ...parts].join(' ') };
}
