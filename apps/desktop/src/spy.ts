// The Spy on the wire and in words (the Spy plan, Tasks 4 and 5): what a linked Claude tab's
// agents are doing, as the supervisor reads it from Claude Code's own files, read-only.
//
// - `watch_spy` (only if `welcome.features` lists FEATURE_SPY; once per connection): from then on a
//   `spy` for every linked agent session, at once for each known and on each change, at most 4 a
//   second per session, each carrying everything known.
// - `spy_detail` asks for one child's last 8 tool calls (its popover); answered by `spy_detail`.
// Honest only (DESIGN principle 9): counts of real things, never a percentage; a time is a clock
// time ("since 14:02"), never a ticking duration.
import type { SessionId } from './protocol';
import type { ChildAgent, SpyLead } from './state/store';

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
