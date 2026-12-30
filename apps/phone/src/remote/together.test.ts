import { describe, expect, it } from 'vitest';
import type { Chat, Tab } from './client';
import type { Item } from './talk';
import type { Task } from './tasks';
import { afterSend, current, lineOf, merged, newest, opensOn, pressing, type Line } from './together';

const you = (text: string, at?: number): Item => ({ kind: 'you', text, at });
const said = (text: string, at?: number): Item => ({ kind: 'said', text, at });
const did = (id: string, at?: number): Item => ({ kind: 'did', id, tool: 'Read', what: `${id}.ts`, at });
const chat = (items: Item[], more = false): Chat => ({ conv: 'k', to: 1, items, more });
const CLAUDE = 1;
const CODEX = 2;
const both = (a: Item[], b: Item[], rounds?: Parameters<typeof merged>[1]): Line[] => merged([{ tab: CLAUDE, chat: chat(a) }, { tab: CODEX, chat: chat(b) }], rounds);
/** "1:Fix it": who, and what. */
const told = (l: Line[]): string[] => l.map((x) => `${x.tab}:${x.kind === 'more' ? '…' : x.bit.kind === 'did' ? x.bit.calls.map((c) => c.id).join('+') : x.bit.text}`);
const to = (l: Line[], text: string): number[][] => l.flatMap((x) => (x.kind === 'bit' && x.bit.kind === 'you' && x.bit.text === text ? [x.to] : []));

describe('two chats as one', () => {
  it('goes by the time each thing was said or begun', () => {
    expect(told(both([you('a', 10), did('r', 20), said('b', 50)], [you('c', 15), said('d', 30), you('e', 60)]))).toEqual(['1:a', '2:c', '1:r', '2:d', '1:b', '2:e']);
  });
  it('gives the first chat the first place when the time is the same', () => {
    expect(told(both([said('a', 10)], [said('b', 10)]))).toEqual(['1:a', '2:b']);
  });
  it("never turns a chat's own order around, whatever its times say", () => {
    expect(told(both([you('a', 40), said('b', 5)], [said('c', 20), said('d', 45)]))).toEqual(['2:c', '1:a', '1:b', '2:d']);
  });
  it('puts what has no time with what came before it, and the first with the first that has one', () => {
    expect(told(both([said('a'), said('b', 30), did('r'), said('c')], [said('d', 20), said('e', 40)]))).toEqual(['2:d', '1:a', '1:b', '1:r', '1:c', '2:e']);
  });
  it('keeps a chat with no times whole, before the other', () => {
    expect(told(both([you('a', 1), said('b', 2)], [you('c'), said('d')]))).toEqual(['2:c', '2:d', '1:a', '1:b']);
  });
  it('names who speaks when that changes, and again after a message', () => {
    const l = both([you('a', 1), said('b', 2), did('r', 3), said('x', 9)], [said('c', 4), said('d', 5), you('e', 6), said('f', 7)]);
    expect(told(l.filter((x) => x.kind === 'bit' && x.named))).toEqual(['1:b', '2:c', '2:f', '1:x']);
  });
  it('says where a chat has more before it', () => {
    expect(told(merged([{ tab: 1, chat: chat([said('a', 20)], true) }, { tab: 2, chat: chat([said('b', 10)]) }]))).toEqual(['2:b', '1:…', '1:a']);
  });
});

describe('whom a message went to', () => {
  it('is its own chat, unless both have it at about the same time: then once, to both', () => {
    const l = both([you('only you', 1), you('Is it  clear?', 100_000), said('Mostly.', 103_000)], [you('Is it clear?', 101_000), said('I agree.', 104_000), you('and you', 200_000)]);
    expect(told(l)).toEqual(['1:only you', '1:Is it  clear?', '1:Mostly.', '2:I agree.', '2:and you']);
    expect([to(l, 'only you'), to(l, 'Is it  clear?'), to(l, 'and you')]).toEqual([[[1]], [[1, 2]], [[2]]]);
  });
  it('is shown at the earlier of the two', () => {
    expect(told(both([you('q', 20_000), said('a', 30_000)], [you('q', 10_000), said('b', 15_000)]))).toEqual(['2:q', '2:b', '1:a']);
  });
  it('the same words sent to each at another time are two messages', () => {
    const l = both([you('Continue', 0)], [you('Continue', 60_001)]);
    expect(to(l, 'Continue')).toEqual([[1], [2]]);
  });
  it('sent from here to both is one message however late the other took it up, and never an older one with the same words', () => {
    const rounds = [{ text: 'Continue', to: [1, 2], tabs: new Map([[1, 5_000], [2, 6_000]]) }];
    const l = both([you('Continue', 1_000), you('Continue', 10_000)], [you('Continue', 900_000)], rounds);
    expect(told(l)).toEqual(['1:Continue', '1:Continue']);
    expect(to(l, 'Continue')).toEqual([[1], [1, 2]]);
  });
  it('is both as soon as one of them has taken it up', () => {
    expect(to(both([you('q', 10)], [], [{ text: 'q', to: [1, 2], tabs: new Map([[1, 1], [2, 1]]) }]), 'q')).toEqual([[1, 2]]);
  });
  it('is only the one that got it, when the other did not', () => {
    expect(to(both([you('q', 10)], [], [{ text: 'q', to: [1, 2], tabs: new Map([[1, 1]]) }]), 'q')).toEqual([[1]]);
  });
});

describe('after a message to both', () => {
  const [a, b] = [{ tab: 1, name: 'Claude' }, { tab: 2, name: 'Codex' }];
  it('the box is empty when both have it', () => {
    expect(afterSend('hi', [{ ...a, how: 'has' }, { ...b, how: 'has' }])).toEqual({ draft: '', to: [], note: '' });
  });
  it('the text stays only for the one without it, which is named with why', () => {
    expect(afterSend('hi', [{ ...a, how: 'has' }, { ...b, how: 'asking' }])).toEqual({ draft: 'hi', to: [2], note: "Claude has it. Codex doesn't: it is asking something." });
    expect(afterSend('hi', [{ ...a, how: 'ended' }, { ...b, how: 'has' }])).toEqual({ draft: 'hi', to: [1], note: "Codex has it. Claude doesn't: it has ended." });
  });
  it('one that may have it is said to be in doubt', () => {
    expect(afterSend('hi', [{ ...a, how: 'has' }, { ...b, how: 'maybe' }]).note).toBe('Claude has it. Codex may have it: the connection dropped. Check before you send it again.');
  });
  it('neither: it stays for both', () => {
    expect(afterSend('hi', [{ ...a, how: 'asking' }, { ...b, how: 'ended' }])).toEqual({ draft: 'hi', to: [1, 2], note: "Claude didn't get it: it is asking something. Codex didn't get it: it has ended." });
    expect(afterSend('hi', [{ ...a, how: 'maybe' }, { ...b, how: 'maybe' }]).note).toMatch(/^The connection dropped.*Either may have it/);
  });
});

describe("a project's chats", () => {
  const tab = (id: number, o: Partial<Tab> = {}): Tab => ({ id, name: `t${id}`, project: 'Shop', color: null, kind: 'claude', state: 'idle', since: 0, alive: true, exitCode: null, label: null, mark: 'idle', unseen: false, helpers: 0, last: o.since ?? 0, gives: [], critic: null, gist: '', ...o });
  const ids = (l: Tab[]): number[] => l.map((t) => t.id);
  it('what asks comes first, the longest waiting; then failed, unread, at work, and the newest', () => {
    const l = [tab(1, { since: 9 }), tab(2, { mark: 'work' }), tab(3, { mark: 'done', unseen: true }), tab(4, { mark: 'fail', unseen: true }), tab(5, { mark: 'need', since: 8 }), tab(6, { mark: 'need', since: 3 }), tab(7, { since: 2 }), tab(8, { mark: 'done', since: 10 })];
    expect(ids(pressing(l))).toEqual([6, 5, 4, 3, 2, 8, 1, 7]);
  });
  it('the project worked on last comes first, by any of its chats; else the order they came in', () => {
    const p = (n: string, ...tabs: Tab[]) => ({ n, tabs });
    const l = [p('a', tab(1, { since: 5 })), p('none'), p('b', tab(2, { since: 1 }), tab(3, { since: 9 })), p('c', tab(4, { since: 5 })), p('d', tab(5, { since: 2, last: 7 }))];
    expect(newest(l, (x) => x.tabs).map((x) => x.n)).toEqual(['b', 'd', 'a', 'c', 'none']);
    expect(l[0].n, 'the list given is left as it is').toBe('a');
  });
  it('one whose helpers still work counts as at work, and says so', () => {
    const l = [tab(1, { since: 9, mark: 'done' }), tab(2, { mark: 'done', helpers: 2 })];
    expect(ids(pressing(l))).toEqual([2, 1]);
    expect([lineOf(l[1], null), lineOf(tab(3, { mark: 'done', helpers: 1, gist: 'Sent it out.' }), null)]).toEqual(['Claude: 2 helpers still working…', 'Claude: 1 helper still working…']);
  });
  it('a project opens on the two as one, on a third agent only when it alone has news', () => {
    expect(opensOn(['claude', 'codex', 'grok'], [])).toBe('both');
    expect(opensOn(['claude', 'codex', 'grok'], ['grok'])).toBe('grok');
    expect(opensOn(['claude', 'codex', 'grok'], ['codex', 'grok'])).toBe('both');
    expect(opensOn(['claude', 'grok'], ['grok'])).toBe('grok');
    expect(opensOn(['claude', 'grok'], [])).toBe('claude');
    expect(opensOn([], [])).toBeNull();
  });
  it('the current one is the one picked, unless another asks or answered as the project is opened', () => {
    const l = [tab(1), tab(2, { since: 5 }), tab(3, { mark: 'need', since: 1 }), tab(4, { kind: 'codex' })];
    expect(current(l, 'claude', [], 1)?.id).toBe(1);
    expect(current(l, 'claude', [], 1, true)?.id).toBe(3);
    expect(current(l.slice(0, 2), 'claude', [], 1, true)?.id).toBe(1);
    expect(current(l, 'codex', [], undefined, true)?.id).toBe(4);
    expect(current(l, 'shell', [])).toBeNull();
    const unread = [tab(1), tab(2, { mark: 'done', unseen: true })];
    expect([current(unread, 'claude', [], 1)?.id, current(unread, 'claude', [], 1, true)?.id]).toEqual([1, 2]);
    expect(current(unread, 'claude', [{ tab: 2 } as Task], 1, true)?.id, 'a task has its card').toBe(1);
  });
  it("a task's own chat is not it, while there is another", () => {
    const l = [tab(1), tab(2, { mark: 'work' })];
    expect(current(l, 'claude', [{ tab: 2 } as Task])?.id).toBe(1);
    expect(current([l[1]], 'claude', [{ tab: 2 } as Task])?.id).toBe(2);
  });
  it('its line on Home says what is most worth knowing', () => {
    const said = (o: Partial<Tab>, answered: boolean | null = null, more = 0): string => lineOf(tab(1, o), answered, more);
    expect(said({ mark: 'need', label: 'asks to run npm test' }, null, 1)).toBe('Claude asks to run npm test · 1 more');
    expect(said({ mark: 'fail', alive: false, exitCode: 3, kind: 'shell', name: 'dev server' })).toBe('dev server failed with code 3');
    expect(said({ mark: 'work', gist: 'old' })).toBe('Claude is working…');
    expect(said({ mark: 'done', unseen: true, gist: 'All pass.' })).toBe('Claude: All pass.');
    expect([said({}, false), said({}, null), said({ mark: 'done', unseen: true })]).toEqual(['New chat', 'Claude', 'Claude is done']);
  });
});
