// The Spy on the wire and in words (the Spy plan, Tasks 4 and 5): what a linked Claude tab's
// agents are doing, as the supervisor reads it from Claude Code's own files, read-only.
//
// - `watch_spy` (only if `welcome.features` lists FEATURE_SPY; once per connection): from then on a
//   `spy` for every linked agent session, at once for each known and on each change (a state change
//   within 250 ms, counts and calls at most once a second per session), each carrying everything
//   known. The rail takes them through `spyFeed`: counts and calls once a second for all sessions.
// - `spy_detail` asks for one child's last 8 tool calls (its popover); answered by `spy_detail`.
// Honest only (DESIGN principle 9): counts of real things, never a percentage; a time is a clock
// time ("since 14:02"), never a ticking duration.
import { batch } from '@preact/signals';
import type { SessionId } from './protocol';
import type { ChildAgent, SpyLead, Store } from './state/store';

/** In `welcome.features`: the supervisor understands `watch_spy` and `spy_detail`. */
export const FEATURE_SPY = 'spy';

export interface ToolNow {
  name: string;
  target?: string;
  since: number;
  waiting?: string;
}

export type SpyChildState = 'working' | 'done' | 'failed' | 'lost' | 'unknown';
const CHILD_STATES: readonly string[] = ['working', 'done', 'failed', 'lost', 'unknown'];

export interface SpyChild {
  id: string;
  kind: 'subagent' | 'teammate';
  name: string;
  agent_type?: string;
  model?: string;
  state: SpyChildState;
  started_at: number;
  finished_at?: number;
  tools: number;
  last_tool?: ToolNow;
  depth: number;
  parent?: string;
  branch?: string;
}

export interface SpyInfo {
  lead: { tool?: ToolNow; tools: number };
  children: SpyChild[];
  folded: { done: number; failed: number; lost: number };
  plan?: { done: number; total: number };
}

export type SpyServerMsg = { type: 'spy'; session_id: SessionId; spy: SpyInfo } | { type: 'spy_detail'; session_id: SessionId; child: string; tools: ToolNow[] };
export type SpyClientMsg = { type: 'watch_spy' } | { type: 'spy_detail'; session_id: SessionId; child: string };

export const spyMsg = {
  watchSpy: (): SpyClientMsg => ({ type: 'watch_spy' }),
  spyDetail: (session_id: SessionId, child: string): SpyClientMsg => ({ type: 'spy_detail', session_id, child }),
};

type Obj = Record<string, unknown>;
const isObj = (v: unknown): v is Obj => typeof v === 'object' && v !== null && !Array.isArray(v);
const isU32 = (v: unknown): v is number => Number.isInteger(v) && (v as number) >= 0 && (v as number) <= 0xffff_ffff;
const isTime = (v: unknown): v is number => Number.isSafeInteger(v) && (v as number) >= 0;
const optText = (v: unknown): boolean => v === undefined || typeof v === 'string';
const isTool = (v: unknown): v is ToolNow => isObj(v) && typeof v.name === 'string' && optText(v.target) && isTime(v.since) && optText(v.waiting);
const isChild = (v: unknown): v is SpyChild =>
  isObj(v) && typeof v.id === 'string' && (v.kind === 'subagent' || v.kind === 'teammate') && typeof v.name === 'string' &&
  optText(v.agent_type) && optText(v.model) && typeof v.state === 'string' && CHILD_STATES.includes(v.state) &&
  isTime(v.started_at) && (v.finished_at === undefined || isTime(v.finished_at)) && isU32(v.tools) &&
  (v.last_tool === undefined || isTool(v.last_tool)) && Number.isInteger(v.depth) && (v.depth as number) >= 0 && (v.depth as number) <= 255 &&
  optText(v.parent) && optText(v.branch);
const isCounts = (v: unknown, keys: string[]): boolean => isObj(v) && keys.every((k) => isU32(v[k]));

/** A `spy` or `spy_detail` as the supervisor sends one, or null (never half-understood). */
export function parseSpy(m: Obj): SpyServerMsg | null {
  if (!isU32(m.session_id)) return null;
  if (m.type === 'spy_detail') return typeof m.child === 'string' && Array.isArray(m.tools) && m.tools.every(isTool) ? (m as SpyServerMsg) : null;
  const s = m.spy;
  return isObj(s) && isObj(s.lead) && (s.lead.tool === undefined || isTool(s.lead.tool)) && isU32(s.lead.tools) &&
    Array.isArray(s.children) && s.children.every(isChild) && isCounts(s.folded, ['done', 'failed', 'lost']) &&
    (s.plan === undefined || isCounts(s.plan, ['done', 'total']))
    ? (m as SpyServerMsg)
    : null;
}

const VERBS: Record<string, string> = {
  Bash: 'Running', PowerShell: 'Running', Read: 'Reading', Write: 'Writing', Edit: 'Editing', MultiEdit: 'Editing', NotebookEdit: 'Editing',
  Grep: 'Searching', Glob: 'Finding', WebFetch: 'Fetching', WebSearch: 'Searching the web for', Agent: 'Asking a subagent:', Task: 'Asking a subagent:',
};

/** A tool call in words: "Editing `src/reader/progress.ts`", "Running `cargo test`", "Using Skill". */
export function toolWords(t: ToolNow): string {
  const verb = VERBS[t.name];
  if (!verb) return t.target ? `${t.name} \`${t.target}\`` : `Using ${t.name}`;
  return t.target ? `${verb} \`${t.target}\`` : verb.replace(/:$/, '');
}

/** "14 tool calls", "1 tool call". */
export const callsWords = (n: number): string => `${n} tool call${n === 1 ? '' : 's'}`;

/** The rail's word for a child's state (DESIGN §7's vocabulary). */
export const CHILD_WORD: Record<SpyChildState, string> = { working: 'Working', done: 'Done', failed: 'Failed', lost: 'Lost', unknown: 'Unknown' };

/** A `spy`'s children as the rail keeps them; a child that did not change keeps its object (`prev`'s). */
export function childrenOf(spy: SpyInfo, prev: readonly ChildAgent[] = []): readonly ChildAgent[] {
  const before = new Map(prev.map((c) => [c.id, c]));
  const list = spy.children.map((c) => {
    const next: ChildAgent = {
      id: c.id, name: c.name, role: c.kind, word: CHILD_WORD[c.state], state: c.state, tools: c.tools, since: c.started_at, depth: c.depth,
      ...(c.last_tool ? { detail: toolWords(c.last_tool) } : {}),
      ...(c.agent_type ? { agentType: c.agent_type } : {}),
      ...(c.model ? { model: c.model } : {}),
      ...(c.branch ? { branch: c.branch } : {}),
      ...(c.finished_at !== undefined ? { finishedAt: c.finished_at } : {}),
    };
    const old = before.get(c.id);
    return old && sameChild(old, next) ? old : next;
  });
  // Nothing changed: the same list, so nothing that shows it renders again.
  return list.length === prev.length && list.every((c, i) => c === prev[i]) ? prev : list;
}

function sameChild(a: ChildAgent, b: ChildAgent): boolean {
  const ka = Object.keys(a);
  return ka.length === Object.keys(b).length && ka.every((k) => a[k as keyof ChildAgent] === b[k as keyof ChildAgent]);
}

/** A `spy`'s lead and counts as the terminal's card shows them. */
export function leadOf(spy: SpyInfo): SpyLead {
  const finished = spy.children.filter((c) => c.state === 'done').length + spy.folded.done;
  const total = spy.children.length + spy.folded.done + spy.folded.failed + spy.folded.lost;
  return { ...(spy.lead.tool ? { tool: spy.lead.tool } : {}), tools: spy.lead.tools, done: finished, total, folded: spy.folded, ...(spy.plan ? { plan: spy.plan } : {}) };
}

/** Whether two leads say the same (so the card is not re-rendered for nothing). */
export function sameLead(a: SpyLead | undefined, b: SpyLead): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

/**
 * Whether `next` says something `prev` (the session's last `spy`) didn't that the rail must show at
 * once: a child come or gone, a child's state, place or name, the folded counts, the plan, what the
 * session waits for. A tool count, a child's last call or the lead's call now is not. The
 * supervisor's own rule (spy_watch.rs `significant`), so both sides hurry for the same things.
 */
export function spySignificant(prev: SpyInfo | undefined, next: SpyInfo): boolean {
  if (!prev) return true;
  return (
    prev.children.length !== next.children.length ||
    prev.children.some((a, i) => {
      const b = next.children[i];
      return a.id !== b.id || a.state !== b.state || a.depth !== b.depth || a.parent !== b.parent || a.name !== b.name;
    }) ||
    prev.folded.done !== next.folded.done || prev.folded.failed !== next.folded.failed || prev.folded.lost !== next.folded.lost ||
    (prev.plan === undefined) !== (next.plan === undefined) || prev.plan?.done !== next.plan?.done || prev.plan?.total !== next.plan?.total ||
    prev.lead.tool?.waiting !== next.lead.tool?.waiting
  );
}

/** A significant change reaches the rail within this long of its last update. */
export const SPY_URGENT_MS = 250;
/**
 * Anything else (counts, last calls, the lead's call now) at most this often, every session's in one
 * update: each update re-lays out and repaints the rail, and the supervisor sends each session's
 * counts once a second, at its own moment, so a 250 ms pace repainted the rail about 4 times a second
 * under 8 working sessions (gate A1).
 */
export const SPY_MINOR_MS = 1000;

export interface SpyTimers {
  now(): number;
  set(fn: () => void, ms: number): unknown;
  clear(handle: unknown): void;
}

const realTimers: SpyTimers = {
  now: () => performance.now(),
  set: (fn, ms) => setTimeout(fn, ms),
  clear: (h) => clearTimeout(h as ReturnType<typeof setTimeout>),
};

/**
 * The Spy into the store (main.ts gives it every `spy`): the sessions' latest kept until the next
 * update, which writes `children` and `spy` in one batch. A significant change (spySignificant)
 * updates within SPY_URGENT_MS of the last update, anything else within SPY_MINOR_MS; the first
 * after a quiet spell at once. `live(id)`: the session's tab is still open (a closed one's agents go).
 */
export function spyFeed(store: Pick<Store, 'children' | 'spy'>, live: (id: SessionId) => boolean, timers: SpyTimers = realTimers): (id: SessionId, spy: SpyInfo) => void {
  const pending = new Map<SessionId, SpyInfo>();
  const seen = new Map<SessionId, SpyInfo>();
  let last = Number.NEGATIVE_INFINITY;
  let timer: unknown;
  let timerAt = Number.POSITIVE_INFINITY;
  const flush = (): void => {
    if (timer !== undefined) timers.clear(timer);
    timer = undefined;
    timerAt = Number.POSITIVE_INFINITY;
    last = timers.now();
    const kids = new Map(store.children.peek());
    const leads = new Map(store.spy.peek());
    for (const [id, spy] of pending) {
      if (!live(id)) continue;
      kids.set(id, childrenOf(spy, kids.get(id)));
      const lead = leadOf(spy);
      if (!sameLead(leads.get(id), lead)) leads.set(id, lead);
    }
    pending.clear();
    // Tabs closed since: their agents go with them.
    for (const id of [...kids.keys()]) if (!live(id)) kids.delete(id);
    for (const id of [...leads.keys()]) if (!live(id)) leads.delete(id);
    for (const id of [...seen.keys()]) if (!live(id)) seen.delete(id);
    // One batch: a card that reads both renders once.
    batch(() => {
      store.children.value = kids;
      store.spy.value = leads;
    });
  };
  return (id, spy) => {
    const urgent = spySignificant(seen.get(id), spy);
    seen.set(id, spy);
    pending.set(id, spy);
    const due = last + (urgent ? SPY_URGENT_MS : SPY_MINOR_MS);
    const now = timers.now();
    if (due <= now) return flush();
    if (due >= timerAt) return;
    if (timer !== undefined) timers.clear(timer);
    timerAt = due;
    timer = timers.set(flush, due - now);
  };
}

/** The card's line: its own tool now (or what it waits for, only while it says Needs you), and its subagents' count. */
export function leadLine(lead: SpyLead | undefined, needsYou: boolean): string | null {
  if (!lead) return null;
  const parts: string[] = [];
  if (lead.tool?.waiting && needsYou) parts.push(`Waiting: ${lead.tool.waiting}`);
  else if (lead.tool) parts.push(toolWords(lead.tool));
  if (lead.total > 0) parts.push(`Subagents ${lead.done} of ${lead.total} done`);
  if (lead.plan) parts.push(`Plan ${lead.plan.done} of ${lead.plan.total}`);
  return parts.length ? parts.join(' · ') : null;
}

/** Where a child's detail popover goes: beside its row, inside the rail (`rail`), never over the terminal. */
export function spyPlace(row: { top: number; bottom: number }, rail: { left: number; right: number; top: number; bottom: number }, width: number, height: number): { left: number; top: number; width: number } {
  const w = Math.min(width, Math.max(0, rail.right - rail.left - 16));
  const left = rail.left + 8;
  const top = Math.max(rail.top + 8, Math.min(row.bottom + 6, rail.bottom - height - 8));
  return { left, top, width: w };
}
