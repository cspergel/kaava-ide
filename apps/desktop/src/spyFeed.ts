// The Spy into the store (the Spy plan, Task 5): each `spy` paced into the rail's state. In a chunk
// of its own, loaded with the first `spy` (main.ts), so the main bundle carries none of it (the
// binders plan made room for its glue this way, W11). spy.ts keeps the messages and the words.
// `run` is Preact's `batch`, handed in: a chunk that imports `@preact/signals` makes the build split
// Preact's hooks out of the main bundle.
import type { SessionId } from './protocol';
import type { ChildAgent, SpyLead, Store } from './state/store';
import { CHILD_WORD, toolWords, type SpyInfo } from './spy';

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
  return { ...(spy.lead.tool ? { tool: spy.lead.tool } : {}), tools: spy.lead.tools, done: finished, total, folded: spy.folded, ...(spy.plan ? { plan: spy.plan } : {}), ...(spy.lead.permission_mode ? { mode: spy.lead.permission_mode } : {}) };
}

/** Whether two leads say the same (so the card is not re-rendered for nothing). */
export function sameLead(a: SpyLead | undefined, b: SpyLead): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

/**
 * Whether `next` says something `prev` (the session's last `spy`) didn't that the rail must show at
 * once: a child come or gone, a child's state, place or name, the folded counts, the plan, what the
 * session waits for, the permission mode. A tool count, a child's last call or the lead's call now is not. The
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
    prev.lead.tool?.waiting !== next.lead.tool?.waiting ||
    prev.lead.permission_mode !== next.lead.permission_mode
  );
}

/** A significant change reaches the rail within this long of its last update. */
export const SPY_URGENT_MS = 250;
/**
 * Anything else (counts, last calls, the lead's call now) at most this often, every session's in one
 * update: each update re-lays out and repaints the rail, and the supervisor sends each session's
 * counts at most every 2 s (MINOR_EVERY), at its own moment, so a 250 ms pace repainted the rail about 4 times a second
 * under 8 working sessions (gate A1).
 */
export const SPY_MINOR_MS = 2000;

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
export function spyFeed(
  store: Pick<Store, 'children' | 'spy'>,
  live: (id: SessionId) => boolean,
  timers: SpyTimers = realTimers,
  run: (fn: () => void) => void = (fn) => fn(),
): (id: SessionId, spy: SpyInfo) => void {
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
    run(() => {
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

