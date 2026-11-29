// The Spy on the wire and in words (the Spy plan, Tasks 4 and 5): the shared fixture's `spy`
// messages parse, a malformed one never does (no half-understood state), a call reads in words, a
// child that did not change keeps its object, and the card's line is honest.
import { batch, effect } from '@preact/signals';
import { describe, expect, it } from 'vitest';
import serverFixtures from '../../../crates/kaava-ipc/fixtures/server_msgs.json';
import { parseServerMsg } from './protocol';
import { createStore } from './state/store';
import { CHILD_WORD, callsWords, leadLine, parseSpy, toolWords, type SpyInfo } from './spy';
import { childrenOf, leadOf, SPY_MINOR_MS, spyFeed, spySignificant, type SpyTimers } from './spyFeed';

const fixture = (name: string) => serverFixtures.find((f) => f.name === name)!.json as Record<string, unknown>;

describe('spy messages', () => {
  it('parse as the supervisor sends them (shared fixture)', () => {
    for (const name of ['spy', 'spy_empty', 'spy_detail', 'spies']) expect(parseServerMsg(JSON.stringify(fixture(name))), name).toEqual(fixture(name));
  });

  it('are rejected when anything in them is not what the supervisor sends', () => {
    const good = fixture('spy') as { spy: SpyInfo };
    const bad = (f: (s: SpyInfo & Record<string, unknown>) => void): unknown => {
      const m = JSON.parse(JSON.stringify(good)) as { spy: SpyInfo & Record<string, unknown> };
      f(m.spy);
      return parseServerMsg(JSON.stringify(m));
    };
    expect(bad(() => {})).not.toBeNull();
    expect(bad((s) => ((s.children[0] as unknown as Record<string, unknown>).state = 'percent'))).toBeNull();
    expect(bad((s) => ((s.children[0] as unknown as Record<string, unknown>).tools = -1))).toBeNull();
    expect(bad((s) => ((s.children[0] as unknown as Record<string, unknown>).started_at = 1.5))).toBeNull();
    expect(bad((s) => ((s.children[0] as unknown as Record<string, unknown>).kind = 'robot'))).toBeNull();
    expect(bad((s) => ((s.lead as unknown as Record<string, unknown>).tools = '14'))).toBeNull();
    expect(bad((s) => delete (s as Record<string, unknown>).folded)).toBeNull();
    expect(bad((s) => ((s.plan as unknown as Record<string, unknown>).total = null))).toBeNull();
    expect(bad((s) => ((s.lead.tool as unknown as Record<string, unknown>).since = 'now'))).toBeNull();
    expect(parseServerMsg(JSON.stringify({ ...fixture('spy_detail'), tools: [{ name: 'Read' }] }))).toBeNull();
    expect(parseSpy({ type: 'spy', session_id: -1, spy: good.spy })).toBeNull();
    // `spies` (SM1): every state in it as a `spy` would be, or none of it.
    expect(parseSpy({ type: 'spies', spies: [{ session_id: 4, spy: good.spy }, { session_id: -1, spy: good.spy }] })).toBeNull();
    expect(parseSpy({ type: 'spies', spies: [{ session_id: 4, spy: { ...good.spy, folded: null } }] })).toBeNull();
    expect(parseSpy({ type: 'spies', spies: {} })).toBeNull();
  });
});

describe('the Spy in words', () => {
  it('says what a call does, with its command or path', () => {
    expect(toolWords({ name: 'Edit', target: 'src/reader/progress.ts', since: 0 })).toBe('Editing `src/reader/progress.ts`');
    expect(toolWords({ name: 'PowerShell', target: 'cargo test', since: 0 })).toBe('Running `cargo test`');
    expect(toolWords({ name: 'Bash', since: 0 })).toBe('Running');
    expect(toolWords({ name: 'Agent', target: 'Look around', since: 0 })).toBe('Asking a subagent: `Look around`');
    expect(toolWords({ name: 'Skill', since: 0 })).toBe('Using Skill');
    expect(toolWords({ name: 'mcp__x__y', target: 'q', since: 0 })).toBe('mcp__x__y `q`');
    expect([callsWords(0), callsWords(1), callsWords(14)]).toEqual(['0 tool calls', '1 tool call', '14 tool calls']);
    expect(Object.values(CHILD_WORD)).toEqual(['Working', 'Done', 'Failed', 'Lost', 'Unknown']);
  });

  it("keeps an unchanged child's object, and makes a new one for a changed child", () => {
    const spy = (fixture('spy') as { spy: SpyInfo }).spy;
    const first = childrenOf(spy);
    const again = childrenOf(JSON.parse(JSON.stringify(spy)) as SpyInfo, first);
    expect(again[0]).toBe(first[0]);
    expect(again[1]).toBe(first[1]);
    const changed = JSON.parse(JSON.stringify(spy)) as SpyInfo;
    changed.children[1].tools = 9;
    const third = childrenOf(changed, again);
    expect(third[0]).toBe(first[0]);
    expect(third[1]).not.toBe(first[1]);
    expect(third[1].tools).toBe(9);
    expect(first[0]).toMatchObject({ id: 'a8f8f27e2f359095d', role: 'subagent', state: 'working', word: 'Working', detail: 'Editing `src/reader/progress.ts`', tools: 3, depth: 1, agentType: 'general-purpose' });
    expect(first[1]).toMatchObject({ depth: 2, branch: 'worktree-agent-b1', finishedAt: 1795579560000 });
    // Nothing changed: the same list (so nothing that shows it renders again); one changed: a new one.
    expect(childrenOf(JSON.parse(JSON.stringify(spy)) as SpyInfo, first)).toBe(first);
    expect(third).not.toBe(again);
  });

  it("counts the card's subagents honestly (the folded ones included) and says Waiting only while it needs you", () => {
    const spy = (fixture('spy') as { spy: SpyInfo }).spy;
    const lead = leadOf(spy);
    // 2 listed (1 done) + folded 3 done, 2 lost: 4 of 7 done.
    expect([lead.done, lead.total]).toEqual([4, 7]);
    expect(leadLine(lead, false)).toBe('Running `pnpm test` · Subagents 4 of 7 done · Plan 3 of 7');
    expect(leadLine(lead, true)).toBe('Waiting: permission prompt · Subagents 4 of 7 done · Plan 3 of 7');
    expect(leadLine(leadOf((fixture('spy_empty') as { spy: SpyInfo }).spy), false)).toBeNull();
    expect(leadLine(undefined, true)).toBeNull();
    for (const t of [leadLine(lead, false), leadLine(lead, true)]) expect(t).not.toMatch(/%/);
  });
});

// Gate A1: each update of the store re-lays out and repaints the rail. The supervisor sends each
// working session's counts once a second at its own moment, so 8 sessions paced at 250 ms updated
// the rail about 4 times a second; counts and calls now go together, once a second, while a state
// change still shows within 250 ms.
describe('the Spy into the store (spyFeed)', () => {
  /** A clock of its own, and the store's updates counted. */
  function feedWorld() {
    let now = 0;
    const due: Array<{ at: number; fn: () => void; id: number }> = [];
    let ids = 0;
    const timers: SpyTimers = {
      now: () => now,
      set: (fn, ms) => {
        const id = ++ids;
        due.push({ at: now + ms, fn, id });
        return id;
      },
      clear: (h) => {
        const i = due.findIndex((d) => d.id === h);
        if (i >= 0) due.splice(i, 1);
      },
    };
    const store = createStore();
    const open = new Set<number>([1, 2, 3, 4, 5, 6, 7, 8]);
    const take = spyFeed(store, (id) => open.has(id), timers);
    let updates = 0;
    const stop = effect(() => {
      void store.children.value;
      updates++;
    });
    updates = 0;
    /** The clock moved on to `t`, each timer due by then run in order. */
    const to = (t: number): void => {
      for (;;) {
        due.sort((a, b) => a.at - b.at);
        const next = due[0];
        if (!next || next.at > t) break;
        due.shift();
        now = next.at;
        next.fn();
      }
      now = t;
    };
    return { store, take, to, open, updates: () => updates, stop };
  }

  const working = (tools: number): SpyInfo => ({
    lead: { tools, ...(tools % 2 === 0 ? { tool: { name: 'Bash', target: 'cargo test', since: tools } } : {}) },
    children: [
      { id: 'a', kind: 'subagent', name: 'Job a', state: 'working', started_at: 1, tools, depth: 1, last_tool: { name: 'Read', target: `f${tools}`, since: tools } },
      { id: 'b', kind: 'subagent', name: 'Job b', state: 'working', started_at: 1, tools, depth: 1 },
    ],
    folded: { done: 0, failed: 0, lost: 0 },
  });

  it("updates the store about once a second for 8 working sessions' counts, each sent at its own moment", () => {
    const w = feedWorld();
    // Each session's first spy, then one a second: session i at (i - 1) × 125 ms into each second.
    for (let s = 0; s < 10; s++)
      for (let i = 1; i <= 8; i++) {
        w.to(s * 1000 + (i - 1) * 125);
        w.take(i, working(s + 1));
      }
    w.to(11_000);
    // The 8 firsts are new (at once, then at 250 ms paces: 4 in their first second); then one a
    // second. A 250 ms pace for everything made about 40.
    expect(w.updates()).toBeLessThanOrEqual(14);
    expect(w.updates()).toBeGreaterThanOrEqual(9);
    // Nothing lost: every session's last counts are in the store.
    for (let i = 1; i <= 8; i++) expect(w.store.children.peek().get(i)?.[0].tools).toBe(10);
    w.stop();
  });

  it('shows a state change within 250 ms, counts within SPY_MINOR_MS, and the first after a quiet spell at once', () => {
    const M = SPY_MINOR_MS;
    const w = feedWorld();
    w.take(1, working(1));
    expect(w.updates()).toBe(1);
    w.to(100);
    w.take(1, working(2));
    // Counts wait for SPY_MINOR_MS.
    w.to(M - 1);
    expect(w.store.children.peek().get(1)?.[0].tools).toBe(1);
    w.to(M);
    expect(w.store.children.peek().get(1)?.[0].tools).toBe(2);
    // A child done: within 250 ms of the last update, not SPY_MINOR_MS.
    w.to(M + 100);
    const done = working(3);
    done.children[0].state = 'done';
    w.take(1, done);
    w.to(M + 249);
    expect(w.store.children.peek().get(1)?.[0].state).toBe('working');
    w.to(M + 250);
    expect(w.store.children.peek().get(1)?.[0].state).toBe('done');
    // Quiet for over SPY_MINOR_MS: the next goes at once.
    w.to(3 * M + 1000);
    w.take(1, { ...done, lead: { tools: 9 } });
    expect(w.store.spy.peek().get(1)?.tools).toBe(9);
    // A closed tab's agents go with it.
    w.open.delete(1);
    w.to(5 * M + 1000);
    w.take(2, working(1));
    expect(w.store.children.peek().has(1)).toBe(false);
    expect(w.store.spy.peek().has(1)).toBe(false);
    w.stop();
  });

  it('hurries for what the supervisor hurries for, and not for counts or calls', () => {
    const base = working(1);
    expect(spySignificant(undefined, base)).toBe(true);
    expect(spySignificant(base, working(2))).toBe(false);
    expect(spySignificant(base, working(3))).toBe(false);
    const change = (f: (s: SpyInfo) => void): boolean => {
      const s = JSON.parse(JSON.stringify(base)) as SpyInfo;
      f(s);
      return spySignificant(base, s);
    };
    expect(change((s) => (s.children[1].state = 'failed'))).toBe(true);
    expect(change((s) => s.children.pop())).toBe(true);
    expect(change((s) => (s.children[0].id = 'z'))).toBe(true);
    expect(change((s) => (s.children[0].depth = 2))).toBe(true);
    expect(change((s) => (s.children[0].parent = 'b'))).toBe(true);
    expect(change((s) => (s.children[0].name = 'Renamed'))).toBe(true);
    expect(change((s) => (s.folded.done = 1))).toBe(true);
    expect(change((s) => (s.plan = { done: 0, total: 3 }))).toBe(true);
    expect(change((s) => (s.lead.tool = { name: 'Bash', since: 1, waiting: 'permission prompt' }))).toBe(true);
    // The permission mode (the controller plan, M2.9): shown at once, as the supervisor sends it.
    expect(change((s) => (s.lead.permission_mode = 'plan'))).toBe(true);
    expect(leadOf({ ...base, lead: { ...base.lead, permission_mode: 'auto' } }).mode).toBe('auto');
    expect(leadOf(base).mode).toBeUndefined();
    expect(change((s) => (s.children[0].tools = 99))).toBe(false);
    expect(change((s) => (s.children[0].last_tool = { name: 'Edit', since: 5 }))).toBe(false);
  });
});

// The feed is a chunk of its own (spyFeed.ts) and takes Preact's `batch` from main.ts: the rail's
// children and leads are written in one batch, so a card that reads both renders once.
describe('spyFeed writes the children and the leads in one batch', () => {
  it('one update of a reader of both per flush; without the batch it would be two', () => {
    const store = createStore();
    const take = spyFeed(store, () => true, { now: () => 0, set: () => 0, clear: () => {} }, batch);
    let reads = 0;
    const stop = effect(() => {
      void store.children.value;
      void store.spy.value;
      reads++;
    });
    reads = 0;
    take(1, { lead: { tools: 1 }, children: [{ id: 'a', kind: 'subagent', name: 'Job a', state: 'working', started_at: 1, tools: 1, depth: 1 }], folded: { done: 0, failed: 0, lost: 0 } });
    expect(reads).toBe(1);
    stop();
  });
});
