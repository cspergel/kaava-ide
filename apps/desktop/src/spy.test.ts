// The Spy on the wire and in words (the Spy plan, Tasks 4 and 5): the shared fixture's `spy`
// messages parse, a malformed one never does (no half-understood state), a call reads in words, a
// child that did not change keeps its object, and the card's line is honest.
import { describe, expect, it } from 'vitest';
import serverFixtures from '../../../crates/kaava-ipc/fixtures/server_msgs.json';
import { parseServerMsg } from './protocol';
import { CHILD_WORD, callsWords, childrenOf, leadLine, leadOf, parseSpy, toolWords, type SpyInfo } from './spy';

const fixture = (name: string) => serverFixtures.find((f) => f.name === name)!.json as Record<string, unknown>;

describe('spy messages', () => {
  it('parse as the supervisor sends them (shared fixture)', () => {
    for (const name of ['spy', 'spy_empty', 'spy_detail']) expect(parseServerMsg(JSON.stringify(fixture(name))), name).toEqual(fixture(name));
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
